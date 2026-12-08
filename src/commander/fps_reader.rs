use std::process::Command;

/// Returns the nominal frame rate of the first video stream, truncated to hundredths as the old
/// CLI display did.
pub fn get_fps(media_path: &str) -> Result<f64, String> {
  let output = Command::new("ffprobe")
    .args([
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=avg_frame_rate,r_frame_rate",
      "-of",
      "default=noprint_wrappers=1",
      media_path,
    ])
    .output()
    .map_err(|err| err.to_string())?;
  if !output.status.success() {
    return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
  }
  let stdout = String::from_utf8_lossy(&output.stdout);
  let real = field_rate(&stdout, "r_frame_rate");
  let average = field_rate(&stdout, "avg_frame_rate");
  real
    .or(average)
    .map(|rate| (rate * 100.0).floor() / 100.0)
    .ok_or_else(|| format!("video stream without a usable frame rate: {stdout:?}"))
}

/// Parses an ffprobe rate such as `30000/1001` or `25/1`.
fn parse_rate(value: &str) -> Option<f64> {
  let (numerator, denominator) = value.split_once('/')?;
  let numerator = numerator.parse::<f64>().ok()?;
  let denominator = denominator.parse::<f64>().ok()?;
  (numerator > 0.0 && denominator > 0.0).then_some(numerator / denominator)
}

/// Reads a frame-rate field from ffprobe's default output.
fn field_rate(output: &str, name: &str) -> Option<f64> {
  output
    .lines()
    .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    .and_then(parse_rate)
}

/// Integration tests: these call real ffmpeg on a generated clip.
#[cfg(test)]
mod test_fps_integration {
  use super::get_fps;
  use std::path::PathBuf;
  use std::process::Command;

  /// Creates a 1-second video at `fps` frames per second. The file is removed when dropped.
  struct Clip(PathBuf);

  impl Clip {
    fn new(name: &str, fps: u32) -> Self {
      let path =
        std::env::temp_dir().join(format!("vidmerger-fps-{name}-{}.mp4", std::process::id()));
      let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc=d=1:s=160x120:r={fps}"))
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&path)
        .status()
        .expect("ffmpeg must be installed");
      assert!(status.success(), "failed to create test clip");
      Clip(path)
    }
  }

  impl Drop for Clip {
    fn drop(&mut self) {
      let _ = std::fs::remove_file(&self.0);
    }
  }

  #[test]
  fn get_fps_reads_25_fps_from_a_real_clip() {
    let clip = Clip::new("25", 25);
    assert_eq!(get_fps(clip.0.to_str().unwrap()).unwrap(), 25.0);
  }

  #[test]
  fn get_fps_reads_30_fps_from_a_real_clip() {
    let clip = Clip::new("30", 30);
    assert_eq!(get_fps(clip.0.to_str().unwrap()).unwrap(), 30.0);
  }
}

#[cfg(test)]
mod tests {
  use super::{field_rate, parse_rate};

  #[test]
  fn parse_rate_reads_fractional_fps() {
    let rate = parse_rate("30000/1001").unwrap();
    assert!((rate - 29.970_029_97).abs() < 0.000_001);
  }

  #[test]
  fn field_rate_reads_the_requested_field() {
    let output = "r_frame_rate=30/1\navg_frame_rate=25/1\n";
    assert_eq!(field_rate(output, "r_frame_rate"), Some(30.0));
  }
}
