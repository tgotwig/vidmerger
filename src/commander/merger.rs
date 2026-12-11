mod chapters;
mod plan;
mod run;

use crate::commander::_cmd::{self, MediaStream};
use crate::commander::cropper;
use crate::helper::str_helper::blue;
use chapters::{chapter_bounds_ms, extract_title};
use plan::plan_merge;
use run::run_plan;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

/// Merges the inputs into `output`. Inputs are assumed to share one video codec (all H.264 or
/// all HEVC), so only audio and stream differences cause a conversion.
pub fn merge(
  input: String,
  output: String,
  files_to_merge_as_strings: Vec<String>,
  cropped: Vec<bool>,
  file_format: &str,
  tmp_dir: PathBuf,
) {
  // Probe every input once. The plan decides which inputs can be copied as they are.
  let probes: Vec<Vec<MediaStream>> = files_to_merge_as_strings
    .iter()
    .map(|path| {
      _cmd::probe_streams(path).unwrap_or_else(|err| panic!("❌ Probing {path} failed: {err}"))
    })
    .collect();

  // Untruncated total length, used as the progress bar denominator.
  let durations: Vec<f64> = files_to_merge_as_strings
    .iter()
    .map(|path| _cmd::get_media_seconds(path).unwrap())
    .collect();
  let total_seconds: f64 = durations.iter().sum();
  // Each input's path with its duration, read once above. Conversions reuse these durations.
  let inputs_with_durations: Vec<(String, f64)> = files_to_merge_as_strings
    .iter()
    .cloned()
    .zip(durations.iter().copied())
    .collect();
  let bounds = chapter_bounds_ms(&durations);

  let mut metadata_string = String::from(";FFMETADATA1\n");
  for (path, (start_ms, end_ms)) in files_to_merge_as_strings.iter().zip(bounds) {
    let title = extract_title(path, file_format);
    metadata_string.push_str(&format!(
      "\n[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n",
      start_ms, end_ms, title
    ));
  }
  let mut file_path = tmp_dir.clone();
  file_path.push("chapters.txt");
  println!("📖 Chapters file: {}", blue(file_path.to_string_lossy()));
  let mut file = File::create(&file_path).expect("Failed to create file");
  file
    .write_all(metadata_string.as_bytes())
    .expect("Failed to write to file");

  // ========== Merge with chapters ========== //

  let output_str = output.clone();
  let chapters = file_path.to_string_lossy().to_string();
  // Each input's video size. Inputs of another size are converted and scaled to the common one.
  let sizes: Vec<Option<(u32, u32)>> = files_to_merge_as_strings
    .iter()
    .map(|path| cropper::frame_size(path))
    .collect();
  // First try: copy inputs that already fit and convert the rest.
  let plan = plan_merge(&probes, &sizes, &cropped, file_format, false);
  let mut res = run_plan(
    &plan,
    &inputs_with_durations,
    &tmp_dir,
    &input,
    &output,
    &chapters,
    total_seconds,
  );

  // Fallback for issue #53: an input has a stream MP4 cannot hold (e.g. a `tmcd` data
  // stream in a .mov). Convert every input to the shared profile and merge once more.
  if !res.status.success() && is_unsupported_stream_error(&res.stderr) {
    println!("⚠️  Unsupported stream found, converting every input and retrying the merge");
    let plan = plan_merge(&probes, &sizes, &cropped, file_format, true);
    res = run_plan(
      &plan,
      &inputs_with_durations,
      &tmp_dir,
      &input,
      &output,
      &chapters,
      total_seconds,
    );
  }

  if res.status.success() {
    println!("🐣 Generated: {}", blue(&output_str));
  } else {
    panic!(
      "❌ Something went wrong (exit code: {:?}):{}",
      res.status.code(),
      String::from_utf8_lossy(&res.stderr)
    );
  }
}

/// True when FFmpeg failed because an input stream has a type the output cannot hold.
fn is_unsupported_stream_error(stderr: &[u8]) -> bool {
  String::from_utf8_lossy(stderr).contains("unsupported type")
}
