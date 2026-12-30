mod encoder;
mod parse;

pub use encoder::{h264_encoder, hevc_encoder};
pub use parse::parse_frame;

use crate::cli::Cli;
use crate::helper::io_helper::verbose;
use crate::helper::progress_helper::ProgressBar;
use crate::helper::str_helper::blue;
use clap::ArgMatches;
use encoder::{audio_encode_args, convert_with_cpu_fallback};
use lazy_static::lazy_static;
use parse::{
  is_hevc_codec_output, parse_bit_rate, parse_flat_chapters, parse_flat_streams,
  parse_opus_headers, parse_out_time_us,
};
use path_slash::PathBufExt;
use std::{
  io::{BufRead, BufReader, Error, Read},
  path::PathBuf,
  process::{Child, Command, Output, Stdio},
};

lazy_static! {
  static ref MATCHES: ArgMatches = Cli::init().get_matches();
  static ref VERBOSE: bool = MATCHES.get_flag("verbose");
}

/// FFmpeg flags that make it write progress lines (`out_time_us=...`) to stdout
/// and keep stderr short. Used when not in verbose mode.
pub const PROGRESS_ARGS: [&str; 5] = ["-progress", "pipe:1", "-nostats", "-loglevel", "error"];

/// Which streams the merge keeps, and how it writes them. The default copies all of them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MergeTarget {
  /// Output video indices that are flagged as an attached picture again, because the concat step
  /// drops that flag even though the cover itself is kept.
  pub attached_covers: Vec<usize>,
  /// Leaves out every video stream. For music files whose covers cannot be kept.
  pub drop_video: bool,
  /// Encodes the audio to FLAC instead of copying it, which loses no quality. A FLAC header holds
  /// the length and the checksum of the audio, and a copy would keep those of the first input.
  pub encode_flac: bool,
}

/// Merges the files with stream copy and shows a 0–100% progress bar.
/// `total_seconds` is the combined length of all input files. `target` holds the exceptions from
/// copying every stream as it is.
pub fn merge(
  input: String,
  output: &str,
  chapters: &str,
  total_seconds: f64,
  target: &MergeTarget,
) -> Output {
  let mut args: Vec<&str> = vec![
    "-y",
    "-f",
    "concat",
    "-safe",
    "0",
    "-i",
    input.as_str(),
    "-i",
    chapters,
    "-map",
    "0",
    "-map",
    "-0:d",
    "-map_metadata",
    "1",
    "-map_chapters",
    "1",
    "-c",
    "copy",
    // Data streams are dropped (`-map -0:d`): the chapters come from the `chapters` file, and the
    // MP4 muxer writes its own chapter track. Streams of unknown type (e.g. a `tmcd` track after
    // the concat demuxer) are dropped too, because no output format can hold them. `-write_tmcd 0` stops the MP4/MOV muxer from adding a `tmcd`
    // track again, like the conversion does. Chapters come from the `chapters` file.
    "-ignore_unknown",
    "-write_tmcd",
    "0",
  ];
  if target.drop_video {
    args.extend(["-map", "-0:v"]);
  }
  if target.encode_flac {
    // Without `-strict experimental`, FFmpeg lowers FLAC with 32 bits to 24 bits.
    args.extend(["-c:a", "flac", "-strict", "experimental"]);
  }
  let cover_flags: Vec<String> = target
    .attached_covers
    .iter()
    .map(|index| format!("-disposition:v:{index}"))
    .collect();
  for flag in &cover_flags {
    args.extend([flag.as_str(), "attached_pic"]);
  }
  if !verbose() {
    args.extend(PROGRESS_ARGS);
  }
  args.push(output);

  println!(
    "🚀 Run Merger, calling: {}",
    blue(describe("ffmpeg", &args))
  );

  if verbose() {
    return spawn_command("ffmpeg", &args, false)
      .unwrap()
      .wait_with_output()
      .unwrap();
  }

  run_with_progress(&args, "Merging videos", total_seconds)
}

/// The video settings of one converted input: whether it has a picture to encode, the
/// `(width, height)` the picture is scaled to (if any), and which other video streams are copied
/// (their index among the video streams). The picture is video stream 0. Music files have no
/// picture, so there a cover image can be video stream 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoTarget {
  pub has_picture: bool,
  pub size: Option<(u32, u32)>,
  pub keep_video_streams: Vec<usize>,
}

/// Converts one input to a file that is safe to merge. The extension of `output` sets its format.
/// Only video and audio streams are mapped, so data streams (e.g. `tmcd`) are dropped.
/// Video is re-encoded to H.264. Audio is encoded to the codec of the shared `profile`.
/// `silent_tracks` silent audio tracks are added after the input's own audio, so the output has
/// the track count the merge needs. Each silent track lasts as long as the input. Chapters are dropped, the merge adds them. `-write_tmcd 0` stops the MP4/MOV muxer from
/// adding a `tmcd` track again. If `video.size` is set, the video is scaled to fit and padded with
/// black bars to that `(width, height)`, so it can be concatenated with the other inputs.
pub fn convert_for_merge(
  input: &str,
  output: &str,
  profile: Option<AudioProfile>,
  silent_tracks: usize,
  hevc: bool,
  duration_seconds: f64,
  video: VideoTarget,
) -> Output {
  // Without a picture there is no video encoder to choose, and none to replace after a failure.
  if !video.has_picture {
    return run_convert(
      input,
      output,
      profile,
      silent_tracks,
      None,
      duration_seconds,
      video,
    );
  }
  // The merge chooses one video codec for every input (see `plan_merge`), so the converter does
  // not pick its own. HEVC uses the hardware HEVC encoder, H.264 uses the H.264 encoder.
  let encoder = if hevc {
    "hevc_videotoolbox"
  } else {
    h264_encoder()
  };
  convert_with_cpu_fallback(
    encoder,
    |result: &Output| result.status.success(),
    |encoder| {
      run_convert(
        input,
        output,
        profile,
        silent_tracks,
        Some(encoder),
        duration_seconds,
        video.clone(),
      )
    },
  )
}

/// True when the input's first video stream is HEVC (H.265).
pub fn is_hevc(input: &str) -> bool {
  Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=codec_name",
      "-of",
      "csv=p=0",
      input,
    ])
    .output()
    .map(|output| is_hevc_codec_output(&String::from_utf8_lossy(&output.stdout)))
    .unwrap_or(false)
}

/// Inputs shorter than this keep the encoder's own bitrate. Forcing a bitrate on very short clips
/// is not needed to control the size of a long film, and it changed the length of short clips.
const MIN_SECONDS_FOR_SOURCE_BIT_RATE: f64 = 60.0;

/// The bitrate to pass to the encoder for `input`, or `None` to let the encoder choose. Only
/// long inputs get the source bitrate, which is what keeps a film's output size close to its source.
pub fn keep_source_bit_rate(input: &str, duration_seconds: f64) -> Option<u64> {
  if duration_seconds >= MIN_SECONDS_FOR_SOURCE_BIT_RATE {
    video_bit_rate(input)
  } else {
    None
  }
}

/// Returns the video stream's bitrate in bits per second, or `None` when the file does not
/// report one (e.g. some containers only report the format bitrate).
pub fn video_bit_rate(input: &str) -> Option<u64> {
  let output = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=bit_rate",
      "-of",
      "csv=p=0",
      input,
    ])
    .output()
    .ok()?;
  parse_bit_rate(&String::from_utf8_lossy(&output.stdout))
}

/// Runs one conversion with the given video `encoder`, or without a picture when there is none.
/// See `convert_for_merge`.
fn run_convert(
  input: &str,
  output: &str,
  profile: Option<AudioProfile>,
  silent_tracks: usize,
  encoder: Option<&str>,
  duration_seconds: f64,
  video: VideoTarget,
) -> Output {
  let mut args: Vec<String> = ["-y", "-i", input].map(String::from).to_vec();
  // Each silent track gets its own silent source (input 1, 2, ...). The input's own audio
  // tracks come first, then the silent ones.
  let mut audio_maps: Vec<String> = ["-map", "0:a?"].map(String::from).to_vec();
  if silent_tracks > 0 {
    let profile = profile.expect("silent audio needs an audio profile");
    for track in 0..silent_tracks {
      // `-t` cuts the silence to the input's length, so the output ends with the video.
      args.extend(["-f", "lavfi", "-t"].map(String::from));
      args.push(duration_seconds.to_string());
      args.extend(["-i"].map(String::from));
      args.push(format!("anullsrc=r={}", profile.sample_rate));
      audio_maps.extend(["-map".to_string(), format!("{}:a", track + 1)]);
    }
  }
  // The picture is video stream 0, which is re-encoded. A cover image (e.g. PNG) is video stream 1,
  // which is copied as it is. Video is mapped first, then the audio tracks.
  if encoder.is_some() {
    args.extend(["-map", "0:v:0?"].map(String::from));
  }
  for index in &video.keep_video_streams {
    args.extend(["-map".to_string(), format!("0:v:{index}?")]);
  }
  args.extend(audio_maps);
  // Scale to fit inside the target size, then pad with black bars to the exact size.
  if let Some((width, height)) = video.size {
    args.extend([
      "-filter:v:0".to_string(),
      format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2"
      ),
    ]);
  }
  if let Some(encoder) = encoder {
    args.push("-c:v:0".to_string());
    args.push(encoder.to_string());
    // Apple players only open HEVC in MP4 when it is tagged `hvc1`.
    if encoder.starts_with("hevc") {
      args.extend(["-tag:v:0", "hvc1"].map(String::from));
    }
    // Keep the source's video bitrate on long inputs (see `keep_source_bit_rate`).
    if let Some(bit_rate) = keep_source_bit_rate(input, duration_seconds) {
      args.extend(["-b:v:0".to_string(), bit_rate.to_string()]);
    }
  }
  // Output video streams: 0 is the re-encoded picture, so the kept streams are 1, 2, ...
  // Without a picture they start at 0.
  let first_kept = usize::from(encoder.is_some());
  for output_index in first_kept..first_kept + video.keep_video_streams.len() {
    args.extend([format!("-c:v:{output_index}"), "copy".to_string()]);
  }
  args.extend(audio_encode_args(profile));
  // The chapters are added by the merge. Kept here, they would add a chapter track that only
  // some inputs have, and the concat demuxer would mix up the stream indexes.
  args.extend(["-map_chapters", "-1", "-write_tmcd", "0"].map(String::from));
  args.push(output.to_string());

  let shown: Vec<&str> = args.iter().map(String::as_str).collect();
  println!(
    "🔁 Converting for merge, calling: {}",
    blue(describe("ffmpeg", &shown))
  );

  // `output()` captures stderr too, so a failure message can be shown.
  Command::new("ffmpeg").args(&args).output().unwrap()
}

/// Runs FFmpeg by the time it has written (`out_time_us`). Use it when there are no subtitle
/// streams, because copied subtitles make FFmpeg report the end of the file at once.
/// `total_seconds` is the length of the input. If it is 0, the bar only jumps to 100% at the end.
pub fn run_with_progress(args: &[&str], label: &str, total_seconds: f64) -> Output {
  run_with_progress_by(args, label, |line| {
    if total_seconds <= 0.0 {
      return None;
    }
    parse_out_time_us(line).map(|micros| micros as f64 / 1_000_000.0 / total_seconds)
  })
}

/// Runs FFmpeg by its video frame count (`frame=`), out of `total_frames`. Use it when subtitles
/// are copied, because the time reported by FFmpeg then jumps to the end of the file at once.
pub fn run_with_frame_progress(args: &[&str], label: &str, total_frames: u64) -> Output {
  run_with_progress_by(args, label, |line| {
    if total_frames == 0 {
      return None;
    }
    parse_frame(line).map(|frame| frame as f64 / total_frames as f64)
  })
}

/// Runs FFmpeg (with `PROGRESS_ARGS` set) and shows a 0–100% bar. `fraction_of` turns each
/// progress line into a fraction of the job (0.0 to 1.0), or `None` to ignore the line.
/// Returns FFmpeg's status and stderr. The stdout in the result is empty.
fn run_with_progress_by(
  args: &[&str],
  label: &str,
  fraction_of: impl Fn(&str) -> Option<f64>,
) -> Output {
  let mut child = Command::new("ffmpeg")
    .args(args)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  // Drain stderr on its own thread, so FFmpeg never blocks on a full stderr pipe.
  let stderr_reader = child.stderr.take().map(|mut stderr| {
    std::thread::spawn(move || {
      let mut buf = Vec::new();
      let _ = stderr.read_to_end(&mut buf);
      buf
    })
  });
  let mut bar = ProgressBar::start(label);
  if let Some(stdout) = child.stdout.take() {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
      if let Some(fraction) = fraction_of(&line) {
        bar.set(fraction);
      }
    }
  }
  let status = child.wait().unwrap();
  let stderr = stderr_reader
    .and_then(|handle| handle.join().ok())
    .unwrap_or_default();
  bar.finish(status.success());
  // stdout is consumed above for progress, so the returned Output has it empty.
  Output {
    status,
    stdout: Vec::new(),
    stderr,
  }
}

/// Returns the number of frames in the first video stream, from ffprobe's `nb_frames`.
/// Returns `None` if ffprobe cannot be run or the container does not store a frame count.
pub fn video_frame_count(file: &str) -> Option<u64> {
  let output = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=nb_frames",
      "-of",
      "default=noprint_wrappers=1:nokey=1",
      file,
    ])
    .output()
    .ok()?;
  String::from_utf8_lossy(&output.stdout)
    .trim()
    .parse::<u64>()
    .ok()
}

/// Runs `ffmpeg -i <file>` and returns its output. FFmpeg prints stream info to stderr.
/// Returns `Err` if FFmpeg cannot be started. Panics if the path is not valid UTF-8.
pub fn run_ffmpeg_info_command(file_to_merge: &PathBuf) -> Result<Output, Error> {
  Command::new("ffmpeg")
    .args(["-i", &file_to_merge.to_slash().unwrap()])
    .output()
}

/// Changes the frame rate of `file_to_merge` to `fps_goal` and writes the result to
/// `new_file_location`. Returns the new file's path. In normal (non-verbose) mode it panics if
/// FFmpeg fails. In verbose mode it prints FFmpeg's result and returns the path even on failure.
pub fn adjust_fps_by_ffmpeg(
  file_to_merge: PathBuf,
  fps_goal: &f32,
  new_file_location: PathBuf,
) -> PathBuf {
  let input = file_to_merge.to_str().unwrap();
  let fps = fps_goal.to_string();
  let output = new_file_location.to_str().unwrap();
  let mut args = vec!["-i", input, "-r", fps.as_str()];

  // Print the command without the progress flags, so the log line stays short.
  let shown: Vec<&str> = args.iter().copied().chain([output]).collect();
  println!(
    "🚀 Start FPS Changer, calling: {}",
    blue(describe("ffmpeg", &shown))
  );

  if verbose() {
    args.push(output);
    let res = spawn_command("ffmpeg", &args, false)
      .unwrap()
      .wait_with_output()
      .unwrap();
    println!("{res:?}");
  } else {
    args.extend(PROGRESS_ARGS);
    args.push(output);
    let total_seconds = get_media_seconds(input).unwrap_or(0.0);
    let res = run_with_progress(&args, "Changing FPS", total_seconds);
    if !res.status.success() {
      panic!(
        "❌ FPS change failed (exit code: {:?}):{}",
        res.status.code(),
        String::from_utf8_lossy(&res.stderr)
      );
    }
  }
  new_file_location
}

/// One stream reported by ffprobe. `sample_rate` and `channels` are only set for audio.
/// `attached_pic` is true for a cover image stored as a video stream (ffprobe's `attached_pic`
/// disposition), such as album art. `bits` is the bit depth of lossless audio. `header` is a hash
/// of the codec's header (FFmpeg's extradata), if it has one. For Opus it is only the part that
/// changes the sound (see `parse_opus_headers`).
#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct MediaStream {
  pub kind: String,
  pub codec: String,
  pub sample_rate: Option<u32>,
  pub channels: Option<u32>,
  pub attached_pic: bool,
  pub bits: Option<u32>,
  pub header: Option<String>,
}

/// Audio settings that all merged inputs share: the codec (ffprobe's name for it), the sample rate
/// in Hz, the channel count, and the bit depth if the codec is lossless.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct AudioProfile {
  pub codec: &'static str,
  pub sample_rate: u32,
  pub channels: u32,
  pub bits: Option<u32>,
}

/// Runs ffprobe on a media file and returns its output. `args` say what it shows.
fn run_ffprobe(args: &[&str], media_path: &str) -> Result<String, String> {
  let output = Command::new("ffprobe")
    .args(["-v", "error", "-of", "flat"])
    .args(args)
    .arg(media_path)
    .output()
    .map_err(|err| err.to_string())?;
  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
  }
  Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Lists the streams of a media file with one ffprobe call, or with two if it has Opus audio.
/// Returns `Err` if ffprobe fails or an audio stream lacks its sample rate or channels.
pub fn probe_streams(media_path: &str) -> Result<Vec<MediaStream>, String> {
  let entries = "stream=codec_type,codec_name,sample_rate,channels,bits_per_raw_sample,\
                 extradata_hash:stream_disposition=attached_pic";
  let args = ["-show_data_hash", "md5", "-show_entries", entries];
  let mut streams = parse_flat_streams(&run_ffprobe(&args, media_path)?)?;
  // Opus headers also differ in fields that do not change the sound, so a hash of them is no help.
  // Only audio is dumped, because the dump of an attached font would hold the whole font file.
  if streams.iter().any(|stream| stream.codec == "opus") {
    let entries = "stream=extradata";
    let args = [
      "-select_streams",
      "a",
      "-show_data",
      "-show_entries",
      entries,
    ];
    let headers = parse_opus_headers(&run_ffprobe(&args, media_path)?);
    let audio = streams.iter_mut().filter(|stream| stream.kind == "audio");
    for (stream, header) in audio.zip(headers) {
      if stream.codec == "opus" {
        stream.header = header;
      }
    }
  }
  Ok(streams)
}

/// One chapter stored in an input file. Times are in seconds from the start of that file.
#[derive(Debug, PartialEq, Clone)]
pub struct InputChapter {
  pub start_seconds: f64,
  pub end_seconds: f64,
  pub title: String,
}

/// Lists the chapters stored in a media file with one ffprobe call.
/// Returns `Err` if ffprobe fails. A file without chapters gives an empty list.
pub fn probe_chapters(media_path: &str) -> Result<Vec<InputChapter>, String> {
  let args = [
    "-show_entries",
    "chapter=start_time,end_time:chapter_tags=title",
  ];
  Ok(parse_flat_chapters(&run_ffprobe(&args, media_path)?))
}

/// Returns the length of a media file in seconds, read with ffprobe.
/// Returns `Err` if ffprobe cannot be started or waited on, if its output is not valid UTF-8,
/// or if its output is not a number.
pub fn get_media_seconds(media_path: &str) -> Result<f64, Box<dyn std::error::Error>> {
  let args = [
    "-v",
    "error",
    "-show_entries",
    "format=duration",
    "-of",
    "default=noprint_wrappers=1:nokey=1",
    media_path,
  ];

  if verbose() {
    println!(
      "📖 Getting media seconds, calling: {}",
      blue(describe("ffprobe", &args))
    );
  }
  let output = spawn_command("ffprobe", &args, false)?.wait_with_output()?;
  let output = String::from_utf8(output.stdout)?;
  Ok(output.trim().parse::<f64>()?)
}

/// Starts a program with each argument passed separately (no shell).
/// This keeps file names with quotes, spaces or `$` from being split or
/// interpreted by a shell.
fn spawn_command(program: &str, args: &[&str], silent: bool) -> Result<Child, std::io::Error> {
  let mut command = Command::new(program);
  command.args(args);
  if silent {
    command.stdout(Stdio::null()).stderr(Stdio::null());
  } else {
    command.stdout(Stdio::piped());
  }
  command.spawn()
}

/// Builds a printable version of the command for log output only.
/// It is never executed.
pub fn describe(program: &str, args: &[&str]) -> String {
  std::iter::once(program)
    .chain(args.iter().copied())
    .map(|arg| format!("'{arg}'"))
    .collect::<Vec<_>>()
    .join(" ")
}

/// Integration tests: these call real ffmpeg and ffprobe on generated media files.
#[cfg(test)]
mod test_ffmpeg_integration {
  use super::AudioProfile;
  use super::MergeTarget;
  use super::VideoTarget;
  use super::{
    adjust_fps_by_ffmpeg, convert_for_merge, get_media_seconds, merge, probe_chapters,
    probe_streams, run_ffmpeg_info_command, video_frame_count, InputChapter,
  };
  use std::path::{Path, PathBuf};
  use std::process::Command;

  /// A temp folder that is removed when the test ends, even if an assert fails.
  struct TempDir(PathBuf);

  impl TempDir {
    fn new(name: &str) -> Self {
      let dir = std::env::temp_dir().join(format!("vidmerger-{name}-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&dir);
      std::fs::create_dir_all(&dir).unwrap();
      TempDir(dir)
    }

    fn path(&self, file: &str) -> PathBuf {
      self.0.join(file)
    }
  }

  impl Drop for TempDir {
    fn drop(&mut self) {
      let _ = std::fs::remove_dir_all(&self.0);
    }
  }

  /// Creates a 1-second MP4 with a video stream, and an audio stream when `audio` is true.
  fn make_clip(path: &Path, audio: bool) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
      "-v",
      "error",
      "-y",
      "-f",
      "lavfi",
      "-i",
      "testsrc=d=1:s=160x120:r=25",
    ]);
    if audio {
      cmd.args(["-f", "lavfi", "-i", "sine=f=440:d=1"]);
    }
    cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p"]);
    if audio {
      cmd.args(["-c:a", "aac", "-shortest"]);
    }
    let status = cmd.arg(path).status().expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create test clip");
  }

  #[test]
  fn run_ffmpeg_info_command_reports_stream_info() {
    let dir = TempDir::new("info");
    let clip = dir.path("clip.mp4");
    make_clip(&clip, false);

    let output = run_ffmpeg_info_command(&clip).unwrap();
    let info = String::from_utf8_lossy(&output.stderr);
    assert!(info.contains("Video:"), "no video stream in: {info}");
    assert!(info.contains("25 fps"), "wrong fps in: {info}");
  }

  #[test]
  fn probe_streams_lists_video_and_audio() {
    let dir = TempDir::new("probe");
    let clip = dir.path("clip.mp4");
    make_clip(&clip, true);

    let streams = probe_streams(clip.to_str().unwrap()).unwrap();
    let kinds: Vec<&str> = streams.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds, ["video", "audio"]);
    let audio = &streams[1];
    assert_eq!(audio.codec, "aac");
    assert_eq!(audio.sample_rate, Some(44100));
    assert_eq!(audio.channels, Some(1));
  }

  #[test]
  fn probe_streams_reads_the_gain_of_opus_files() {
    let dir = TempDir::new("opus-gain");
    // The gain is a number in the header that tells players to make the file louder or quieter.
    let header = |name: &str, gain: &str| {
      let path = dir.path(name);
      let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=d=1"])
        .args(["-c:a", "libopus", "-bsf:a"])
        .arg(format!("opus_metadata=gain={gain}"))
        .arg(&path)
        .status()
        .expect("ffmpeg must be installed");
      assert!(status.success(), "failed to create the Opus test file");
      let streams = probe_streams(path.to_str().unwrap()).unwrap();
      streams[0].header.clone()
    };
    assert_eq!(header("normal.opus", "0"), None);
    let louder = header("louder.opus", "1536");
    assert!(louder.is_some());
    assert_ne!(louder, header("quieter.opus", "-1536"));
  }

  #[test]
  fn probe_streams_fails_on_missing_file() {
    let dir = TempDir::new("probe-missing");
    let missing = dir.path("nope.mp4");
    assert!(probe_streams(missing.to_str().unwrap()).is_err());
  }

  #[test]
  fn get_media_seconds_returns_clip_length() {
    let dir = TempDir::new("seconds");
    let clip = dir.path("clip.mp4");
    make_clip(&clip, false);

    let seconds = get_media_seconds(clip.to_str().unwrap()).unwrap();
    assert!(
      (seconds - 1.0).abs() < 0.1,
      "expected about 1s, got {seconds}"
    );
  }

  /// Copies `input` to `output` and gives it the chapters `(start_ms, end_ms, title)`.
  fn add_chapters(dir: &TempDir, input: &Path, output: &Path, chapters: &[(i64, i64, &str)]) {
    let mut metadata = String::from(";FFMETADATA1\n");
    for (start_ms, end_ms, title) in chapters {
      metadata.push_str(&format!(
        "[CHAPTER]\nTIMEBASE=1/1000\nSTART={start_ms}\nEND={end_ms}\ntitle={title}\n"
      ));
    }
    let metadata_path = dir.path("input-chapters.txt");
    std::fs::write(&metadata_path, metadata).unwrap();
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-i"])
      .arg(input)
      .arg("-i")
      .arg(&metadata_path)
      .args(["-map", "0", "-map_chapters", "1", "-c", "copy"])
      .arg(output)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to add chapters");
  }

  #[test]
  fn probe_chapters_reads_the_chapters_of_a_clip() {
    let dir = TempDir::new("probe-chapters");
    let plain = dir.path("plain.mp4");
    let input = dir.path("input.mkv");
    make_clip(&plain, false);
    add_chapters(
      &dir,
      &plain,
      &input,
      &[(0, 400, "Intro"), (400, 1000, "Main")],
    );

    assert_eq!(
      probe_chapters(input.to_str().unwrap()).unwrap(),
      vec![
        InputChapter {
          start_seconds: 0.0,
          end_seconds: 0.4,
          title: "Intro".into(),
        },
        InputChapter {
          start_seconds: 0.4,
          end_seconds: 1.0,
          title: "Main".into(),
        },
      ]
    );
  }

  #[test]
  fn probe_chapters_returns_nothing_for_a_clip_without_chapters() {
    let dir = TempDir::new("probe-no-chapters");
    let input = dir.path("input.mp4");
    make_clip(&input, false);
    assert_eq!(probe_chapters(input.to_str().unwrap()), Ok(vec![]));
  }

  #[test]
  fn probe_chapters_fails_on_missing_file() {
    assert!(probe_chapters("does-not-exist.mp4").is_err());
  }

  #[test]
  fn convert_for_merge_drops_the_chapters_of_the_input() {
    let dir = TempDir::new("convert-chapters");
    let plain = dir.path("plain.mp4");
    let input = dir.path("input.mp4");
    let output = dir.path("converted.mp4");
    make_clip(&plain, true);
    add_chapters(&dir, &plain, &input, &[(0, 1000, "Intro")]);

    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      None,
      0,
      false,
      1.0,
      VideoTarget {
        has_picture: true,
        size: None,
        keep_video_streams: vec![],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    assert_eq!(probe_chapters(output.to_str().unwrap()), Ok(vec![]));
    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    assert!(streams.iter().all(|s| s.kind != "data"));
  }

  #[test]
  fn convert_for_merge_writes_mp4_with_aac_audio() {
    let dir = TempDir::new("convert");
    let input = dir.path("input.mp4");
    let output = dir.path("converted.mp4");
    make_clip(&input, true);

    let profile = AudioProfile {
      codec: "aac",
      sample_rate: 48_000,
      channels: 2,
      bits: None,
    };
    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      Some(profile),
      0,
      false,
      1.0,
      VideoTarget {
        has_picture: true,
        size: None,
        keep_video_streams: vec![],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    let audio = streams.iter().find(|s| s.kind == "audio").unwrap();
    assert_eq!(audio.codec, "aac");
    assert_eq!(audio.sample_rate, Some(48_000));
    assert_eq!(audio.channels, Some(2));
  }

  #[test]
  fn convert_for_merge_writes_music_in_the_codec_of_the_profile() {
    let dir = TempDir::new("convert-music");
    let input = dir.path("input.wav");
    let output = dir.path("converted.wav");
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
      .args(["sine=f=440:r=44100:d=1", "-c:a", "pcm_s16le"])
      .arg(&input)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create the test file");

    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      Some(AudioProfile {
        codec: "pcm_s24le",
        sample_rate: 48_000,
        channels: 2,
        bits: Some(24),
      }),
      0,
      false,
      1.0,
      VideoTarget {
        has_picture: false,
        size: None,
        keep_video_streams: vec![],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0].codec, "pcm_s24le");
    assert_eq!(streams[0].sample_rate, Some(48_000));
    assert_eq!(streams[0].channels, Some(2));
  }

  #[test]
  fn convert_for_merge_scales_and_pads_to_the_target_size() {
    let dir = TempDir::new("scale-target");
    let input = dir.path("input.mp4");
    let output = dir.path("scaled.mp4");
    make_clip(&input, false);

    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      None,
      0,
      false,
      1.0,
      VideoTarget {
        has_picture: true,
        size: Some((160, 240)),
        keep_video_streams: vec![],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let size = crate::commander::cropper::frame_size(output.to_str().unwrap());
    assert_eq!(size, Some((160, 240)));
  }

  #[test]
  fn video_frame_count_reads_the_frames_of_a_real_clip() {
    let dir = TempDir::new("frames");
    let clip = dir.path("clip.mp4");
    make_clip(&clip, false);

    // `make_clip` makes 1 second at 25 frames per second.
    assert_eq!(video_frame_count(clip.to_str().unwrap()), Some(25));
  }

  #[test]
  fn convert_for_merge_keeps_a_cover_image_as_a_second_video_stream() {
    let dir = TempDir::new("cover");
    let input = dir.path("with-cover.mp4");
    let output = dir.path("converted.mp4");
    // A 1-second video with a single-frame PNG cover as its second video stream.
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
      .arg("testsrc=d=1:s=160x120:r=25")
      .args(["-f", "lavfi", "-i", "color=c=red:s=64x64:d=1"])
      .args([
        "-map", "0:v", "-map", "1:v", "-c:v:0", "libx264", "-pix_fmt", "yuv420p",
      ])
      .args(["-c:v:1", "png", "-frames:v:1", "1"])
      .arg(&input)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create the cover test clip");

    let profile = AudioProfile {
      codec: "aac",
      sample_rate: 48_000,
      channels: 2,
      bits: None,
    };
    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      Some(profile),
      0,
      false,
      1.0,
      VideoTarget {
        has_picture: true,
        size: None,
        keep_video_streams: vec![1],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    let video_codecs: Vec<&str> = streams
      .iter()
      .filter(|s| s.kind == "video")
      .map(|s| s.codec.as_str())
      .collect();
    assert_eq!(video_codecs, vec!["h264", "png"]);
  }

  #[test]
  fn convert_for_merge_keeps_a_bmp_attached_cover_as_an_attached_picture() {
    let dir = TempDir::new("bmp-cover");
    let input = dir.path("with-bmp-cover.mp4");
    let output = dir.path("converted.mp4");
    // A 1-second video with a single-frame BMP cover, flagged as an attached picture.
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
      .arg("testsrc=d=1:s=160x120:r=25")
      .args(["-f", "lavfi", "-i", "color=c=red:s=64x64:d=1"])
      .args([
        "-map", "0:v", "-map", "1:v", "-c:v:0", "libx264", "-pix_fmt", "yuv420p",
      ])
      .args([
        "-c:v:1",
        "bmp",
        "-disposition:v:1",
        "attached_pic",
        "-frames:v:1",
        "1",
      ])
      .arg(&input)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create the BMP cover test clip");

    let profile = AudioProfile {
      codec: "aac",
      sample_rate: 48_000,
      channels: 2,
      bits: None,
    };
    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      Some(profile),
      0,
      false,
      1.0,
      VideoTarget {
        has_picture: true,
        size: None,
        keep_video_streams: vec![1],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    let cover = streams
      .iter()
      .filter(|s| s.kind == "video")
      .nth(1)
      .expect("the BMP cover was not kept");
    assert_eq!(cover.codec, "bmp");
    assert!(
      cover.attached_pic,
      "the BMP cover lost its attached_pic flag"
    );
  }

  /// Creates a 1-second 160x120 video at `fps` frames per second, without audio.
  fn make_clip_with_fps(path: &Path, fps: u32) {
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
      .arg(format!("testsrc=d=1:s=160x120:r={fps}"))
      .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
      .arg(path)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create test clip");
  }

  #[test]
  fn merge_joins_two_clips_into_one_file() {
    let dir = TempDir::new("merge");
    let first = dir.path("1 - first.mp4");
    let second = dir.path("2 - second.mp4");
    make_clip(&first, false);
    make_clip(&second, false);

    // The concat list and the chapter file that `merge` reads.
    let list = dir.path("list.txt");
    std::fs::write(
      &list,
      format!(
        "file '{}'\nfile '{}'\n",
        first.to_str().unwrap(),
        second.to_str().unwrap()
      ),
    )
    .unwrap();
    let chapters = dir.path("chapters.txt");
    std::fs::write(&chapters, ";FFMETADATA1\n").unwrap();
    let output = dir.path("merged.mp4");

    let result = merge(
      list.to_str().unwrap().to_string(),
      output.to_str().unwrap(),
      chapters.to_str().unwrap(),
      2.0,
      &MergeTarget::default(),
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let seconds = get_media_seconds(output.to_str().unwrap()).unwrap();
    assert!(
      (seconds - 2.0).abs() < 0.2,
      "expected about 2s, got {seconds}"
    );
  }

  #[test]
  fn merge_takes_the_chapters_only_from_the_chapters_file() {
    let dir = TempDir::new("merge-chapters");
    let plain = dir.path("plain.mp4");
    let first = dir.path("1 - first.mp4");
    let second = dir.path("2 - second.mp4");
    make_clip(&plain, false);
    add_chapters(
      &dir,
      &plain,
      &first,
      &[(0, 500, "Old"), (500, 1000, "Older")],
    );
    make_clip(&second, false);

    let list = dir.path("list.txt");
    std::fs::write(
      &list,
      format!(
        "file '{}'\nfile '{}'\n",
        first.to_str().unwrap(),
        second.to_str().unwrap()
      ),
    )
    .unwrap();
    let chapters = dir.path("chapters.txt");
    std::fs::write(
      &chapters,
      ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=2000\ntitle=New\n",
    )
    .unwrap();
    let output = dir.path("merged.mp4");

    let result = merge(
      list.to_str().unwrap().to_string(),
      output.to_str().unwrap(),
      chapters.to_str().unwrap(),
      2.0,
      &MergeTarget::default(),
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let titles: Vec<String> = probe_chapters(output.to_str().unwrap())
      .unwrap()
      .into_iter()
      .map(|chapter| chapter.title)
      .collect();
    assert_eq!(titles, ["New"]);
    // The output has one chapter track, not a second one from the input.
    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    assert_eq!(streams.iter().filter(|s| s.kind == "data").count(), 1);
  }

  #[test]
  fn adjust_fps_by_ffmpeg_changes_the_frame_rate() {
    let dir = TempDir::new("fps");
    let input = dir.path("30fps.mp4");
    let output = dir.path("25fps.mp4");
    make_clip_with_fps(&input, 30);

    let written = adjust_fps_by_ffmpeg(input.clone(), &25.0, output.clone());
    assert_eq!(written, output);

    let info = run_ffmpeg_info_command(&output).unwrap();
    let text = String::from_utf8_lossy(&info.stderr);
    assert!(text.contains("25 fps"), "expected 25 fps in: {text}");
  }

  #[test]
  fn convert_for_merge_adds_silence_when_input_has_no_audio() {
    let dir = TempDir::new("silent");
    let input = dir.path("video-only.mp4");
    let output = dir.path("with-silence.mp4");
    make_clip(&input, false);

    let profile = AudioProfile {
      codec: "aac",
      sample_rate: 44_100,
      channels: 1,
      bits: None,
    };
    let result = convert_for_merge(
      input.to_str().unwrap(),
      output.to_str().unwrap(),
      Some(profile),
      1,
      false,
      1.0,
      VideoTarget {
        has_picture: true,
        size: None,
        keep_video_streams: vec![],
      },
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    assert!(
      streams.iter().any(|s| s.kind == "audio"),
      "no silent audio added"
    );
    // The clip is 1 second, so the silence must stop there instead of running on.
    let seconds = get_media_seconds(output.to_str().unwrap()).unwrap();
    assert!(
      (seconds - 1.0).abs() < 0.3,
      "expected about 1s, got {seconds}"
    );
  }
}
