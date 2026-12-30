mod bars;
mod detect;
mod encode;

pub use detect::frame_size;

use crate::helper::str_helper::blue;
use crate::helper::str_helper::gen_input_file_content_for_ffmpeg;
use detect::detect_black_bars;
use encode::crop_with_cpu_fallback;
use std::{fs, path::Path};

/// Removes black bars from the video inputs before the merge.
/// Returns `None` and does nothing when no input has black bars.
/// Otherwise a cropped file is written to `tmp_dir/cropper` with the same file name, so the
/// chapter titles (taken from the file names) stay the same. Inputs without bars are used as
/// they are. Returns the new input paths and the concat list for them.
pub fn crop_black_bars(
  files: &[String],
  tmp_dir: &Path,
) -> Option<(Vec<String>, String, Vec<bool>)> {
  // Each file's duration is read once here, and reused for the sampling and for the encode.
  let detected: Vec<Option<(String, f64)>> =
    files.iter().map(|file| detect_black_bars(file)).collect();
  if detected.iter().all(Option::is_none) {
    return None;
  }
  let crops: Vec<Option<(String, f64)>> = detected;

  let dir = tmp_dir.join("cropper");
  fs::create_dir_all(&dir).expect("Failed to create the cropper folder");

  // Each entry is (new path, was cropped). A cropped file is written by this step, so it is
  // already in the merge format. An input without bars keeps its path and is not cropped.
  let outputs: Vec<(String, bool)> = files
    .iter()
    .zip(crops)
    .map(|(file, detected)| {
      let Some((crop, duration)) = detected else {
        return (file.clone(), false);
      };
      let file_name = Path::new(file).file_name().unwrap().to_string_lossy();
      let output = dir.join(file_name.as_ref()).to_string_lossy().to_string();
      println!("✂️  Removing black bars from {file}, calling: crop={crop}");
      println!("💾 Will create: {}", blue(&output));

      let res = crop_with_cpu_fallback(file, &crop, &output, duration);
      if !res.status.success() {
        panic!(
          "❌ Cropping {} failed (exit code: {:?}):{}",
          file,
          res.status.code(),
          String::from_utf8_lossy(&res.stderr)
        );
      }
      println!("🔪 Cropped: {}", blue(&output));
      (output, true)
    })
    .collect();

  let cropped: Vec<bool> = outputs
    .iter()
    .map(|(_, was_cropped)| *was_cropped)
    .collect();
  let inputs: Vec<String> = outputs.into_iter().map(|(path, _)| path).collect();
  let content = gen_input_file_content_for_ffmpeg(&inputs);
  Some((inputs, content, cropped))
}

/// Integration tests: these call real ffmpeg and ffprobe on generated clips.
#[cfg(test)]
mod test_cropper_integration {
  use super::crop_black_bars;
  use super::detect::{detect_black_bars, frame_size, sample_crops};
  use std::path::PathBuf;
  use std::process::Command;

  /// A generated clip that is removed when dropped.
  struct Clip(PathBuf);

  impl Clip {
    /// Creates a 2-second 320x240 clip. With `bars`, a white 320x180 picture sits between
    /// 30 px black bars at the top and bottom. Without it, the picture fills the frame.
    fn new(name: &str, bars: bool) -> Self {
      let path =
        std::env::temp_dir().join(format!("vidmerger-crop-{name}-{}.mp4", std::process::id()));
      let mut cmd = Command::new("ffmpeg");
      cmd.args(["-v", "error", "-y", "-f", "lavfi", "-i"]);
      if bars {
        cmd.arg("color=c=white:s=320x180:d=2:r=25");
        cmd.args(["-vf", "pad=320:240:0:30:black"]);
      } else {
        cmd.arg("color=c=white:s=320x240:d=2:r=25");
      }
      let status = cmd
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-an"])
        .arg(&path)
        .status()
        .expect("ffmpeg must be installed");
      assert!(status.success(), "failed to create test clip");
      Clip(path)
    }

    fn path(&self) -> &str {
      self.0.to_str().unwrap()
    }
  }

  impl Drop for Clip {
    fn drop(&mut self) {
      let _ = std::fs::remove_file(&self.0);
    }
  }

  #[test]
  fn sample_crops_reads_the_bars_from_a_real_clip() {
    let clip = Clip::new("sample-bars", true);
    let crops = sample_crops(clip.path(), &[0.5, 1.0]).expect("ffmpeg must run");
    assert!(!crops.is_empty(), "expected crop readings from the clip");
    assert!(crops.iter().all(|crop| crop == "320:180:0:30"), "{crops:?}");
  }

  #[test]
  fn sample_crops_reads_only_full_frames_from_a_clean_clip() {
    let clip = Clip::new("sample-clean", false);
    let crops = sample_crops(clip.path(), &[0.5, 1.0]).expect("ffmpeg must run");
    assert!(!crops.is_empty(), "expected crop readings from the clip");
    assert!(crops.iter().all(|crop| crop == "320:240:0:0"), "{crops:?}");
  }

  #[test]
  fn frame_size_reads_the_real_clip_size() {
    let clip = Clip::new("size", false);
    assert_eq!(frame_size(clip.path()), Some((320, 240)));
  }

  #[test]
  fn detect_black_bars_finds_the_bars_on_a_real_clip() {
    let clip = Clip::new("bars", true);
    // The 320x180 picture between the bars is cropped out of 320x240.
    let (crop, duration) = detect_black_bars(clip.path()).expect("bars should be found");
    assert_eq!(crop, "320:180:0:30");
    // The test clip is 2 seconds long.
    assert!((duration - 2.0).abs() < 0.5, "duration was {duration}");
  }

  #[test]
  fn detect_black_bars_returns_none_for_a_full_frame_clip() {
    let clip = Clip::new("full", false);
    assert_eq!(detect_black_bars(clip.path()), None);
  }

  #[test]
  fn detect_black_bars_ignores_the_cover_of_a_music_file() {
    let clip =
      Clip(std::env::temp_dir().join(format!("vidmerger-crop-cover-{}.flac", std::process::id())));
    // A white 320x180 picture between black bars, stored as the cover image.
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=d=2"])
      .args(["-f", "lavfi", "-i", "color=c=white:s=320x180:d=1"])
      .args(["-map", "0", "-map", "1", "-vf", "pad=320:240:0:30:black"])
      .args(["-c:a", "flac", "-c:v", "mjpeg", "-frames:v", "1"])
      .args(["-disposition:v", "attached_pic"])
      .arg(clip.path())
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create the music test file");
    assert_eq!(detect_black_bars(clip.path()), None);
  }

  #[test]
  fn crop_black_bars_writes_cropped_file_and_returns_new_paths() {
    let barred = Clip::new("crop-barred", true);
    let full = Clip::new("crop-full", false);
    // The guard removes the folder when the test ends, even if an assert fails.
    let tmp = TempFolder::new("crop-run");

    let files = vec![barred.path().to_string(), full.path().to_string()];
    let (new_files, content, cropped) =
      crop_black_bars(&files, &tmp.0).expect("bars should be found");
    assert_eq!(cropped, vec![true, false]);

    // The barred clip is cropped into tmp/cropper. The full-frame clip is used as it is.
    assert!(
      new_files[0].contains("cropper"),
      "not cropped: {}",
      new_files[0]
    );
    assert_eq!(new_files[1], files[1]);
    assert!(std::path::Path::new(&new_files[0]).exists());
    assert!(content.contains("file '"), "no concat list: {content}");
  }

  #[test]
  fn crop_black_bars_keeps_a_hevc_input_as_hevc() {
    // A barred HEVC clip, made with the CPU HEVC encoder so the test does not need a GPU.
    let path = std::env::temp_dir().join(format!("vidmerger-crop-hevc-{}.mp4", std::process::id()));
    let clip = Clip(path);
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
      .arg("color=c=white:s=320x180:d=2:r=25")
      .args([
        "-vf",
        "pad=320:240:0:30:black",
        "-c:v",
        "libx265",
        "-tag:v",
        "hvc1",
      ])
      .args(["-pix_fmt", "yuv420p", "-an"])
      .arg(clip.path())
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create HEVC test clip");
    let tmp = TempFolder::new("crop-hevc");

    let files = vec![clip.path().to_string()];
    let (new_files, _, _) = crop_black_bars(&files, &tmp.0).expect("bars should be found");

    let probe = Command::new("ffprobe")
      .args(["-v", "error", "-select_streams", "v:0"])
      .args(["-show_entries", "stream=codec_name", "-of", "csv=p=0"])
      .arg(&new_files[0])
      .output()
      .expect("ffprobe must be installed");
    assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "hevc");
  }

  /// A temp folder that is removed when dropped.
  struct TempFolder(PathBuf);

  impl TempFolder {
    fn new(name: &str) -> Self {
      let dir = std::env::temp_dir().join(format!("vidmerger-{name}-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&dir);
      std::fs::create_dir_all(&dir).unwrap();
      TempFolder(dir)
    }
  }

  impl Drop for TempFolder {
    fn drop(&mut self) {
      let _ = std::fs::remove_dir_all(&self.0);
    }
  }
}
