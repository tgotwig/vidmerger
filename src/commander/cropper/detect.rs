//! Finds black bars in a file with FFmpeg's `cropdetect` and ffprobe.
use super::bars::{
  is_full_frame, majority_crop, parse_crop_values, parse_frame_size, quick_check_is_clean,
  seek_times, seek_times_for, PRE_CHECK_POINTS,
};
use crate::commander::_cmd::{get_media_seconds, probe_streams};
use std::process::Command;

/// Returns the crop value (`w:h:x:y`) and the file's duration for a file that has black bars,
/// or `None` when it has no video, has no bars, or the detection fails. The cover image of a music
/// file is not a video. The duration is returned so the encode step can reuse it instead of probing
/// the file again.
pub fn detect_black_bars(file: &str) -> Option<(String, f64)> {
  let streams = probe_streams(file).ok()?;
  if !streams
    .iter()
    .any(|stream| stream.kind == "video" && !stream.attached_pic)
  {
    return None;
  }
  let (width, height) = frame_size(file)?;

  let duration = get_media_seconds(file).ok()?;
  // A few spread-out samples first. If every one is the full frame, the file almost certainly
  // has no bars, so the full check (about 66 seeks, several seconds per file) is skipped.
  let quick: Vec<Vec<String>> = seek_times_for(duration, PRE_CHECK_POINTS)
    .into_iter()
    .map(|time| sample_crops(file, &[time]))
    .collect::<Option<_>>()?;
  if quick_check_is_clean(&quick, width, height) {
    return None;
  }
  let crops = sample_crops(file, &seek_times(duration))?;
  let crop = majority_crop(&crops, width, height)?;

  if is_full_frame(&crop, width, height) {
    None
  } else {
    Some((crop, duration))
  }
}

/// Returns the width and height of the first video stream, as FFmpeg sees the frames.
/// A stream rotated by a quarter turn (90 or 270 degrees) is swapped, because `cropdetect`
/// works on the rotated frames.
pub fn frame_size(file: &str) -> Option<(u32, u32)> {
  let output = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=width,height:stream_side_data=rotation",
      "-of",
      "csv=p=0",
      file,
    ])
    .output()
    .ok()?;
  parse_frame_size(&String::from_utf8_lossy(&output.stdout))
}

/// Number of frames read at each seek point. Two frames avoid relying on a single frame.
const FRAMES_PER_SEEK: u32 = 2;

/// Runs `cropdetect` at each seek time and returns every crop value it reports. Seeking jumps
/// straight to each point, so the whole file is not decoded. `round=2` keeps the exact bar size.
/// `skip=0` checks every sampled frame. Returns `None` if FFmpeg cannot be run.
pub fn sample_crops(file: &str, times: &[f64]) -> Option<Vec<String>> {
  let mut crops = Vec::new();
  for time in times {
    let output = Command::new("ffmpeg")
      .args(["-v", "info", "-ss", &format!("{time:.3}"), "-i", file])
      .args(["-frames:v", &FRAMES_PER_SEEK.to_string()])
      .args(["-vf", "cropdetect=round=2:skip=0", "-an", "-f", "null", "-"])
      .output()
      .ok()?;
    crops.extend(parse_crop_values(&String::from_utf8_lossy(&output.stderr)));
  }
  Some(crops)
}
