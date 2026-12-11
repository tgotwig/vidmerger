//! Picks the video encoder: a GPU or VideoToolbox encoder when one works, the CPU encoder otherwise.
use std::{process::Command, sync::OnceLock};

/// GPU H.264 encoders for Linux and Windows, in order of preference.
pub const GPU_H264_ENCODERS: [&str; 3] = ["h264_nvenc", "h264_qsv", "h264_amf"];

/// GPU HEVC encoders for Linux and Windows, in order of preference.
pub const GPU_HEVC_ENCODERS: [&str; 3] = ["hevc_nvenc", "hevc_qsv", "hevc_amf"];

/// Returns the first candidate for which `works` is true, or `fallback` if none is.
/// Stops at the first success, so later candidates are not tested.
pub fn pick_encoder(
  candidates: &[&'static str],
  fallback: &'static str,
  works: impl Fn(&str) -> bool,
) -> &'static str {
  candidates
    .iter()
    .copied()
    .find(|encoder| works(encoder))
    .unwrap_or(fallback)
}

/// Returns true if FFmpeg can encode one test frame with `encoder`.
/// FFmpeg can list a GPU encoder even when no GPU is present, so a real test encode is used.
fn encoder_works(encoder: &str) -> bool {
  Command::new("ffmpeg")
    .args([
      "-v",
      "error",
      "-f",
      "lavfi",
      "-i",
      "nullsrc=s=256x256",
      "-frames:v",
      "1",
      "-c:v",
      encoder,
      "-f",
      "null",
      "-",
    ])
    .output()
    .map(|output| output.status.success())
    .unwrap_or(false)
}

/// Returns the H.264 encoder to use. The result is found once per run.
/// macOS tries VideoToolbox. Linux and Windows try the GPU encoders (NVIDIA, Intel or AMD).
/// Each candidate is tested first. If none works, `libx264` (CPU) is used.
pub fn h264_encoder() -> &'static str {
  static ENCODER: OnceLock<&'static str> = OnceLock::new();
  ENCODER.get_or_init(|| {
    let candidates: &[&'static str] = if cfg!(target_os = "macos") {
      &["h264_videotoolbox"]
    } else {
      &GPU_H264_ENCODERS
    };
    pick_encoder(candidates, "libx264", encoder_works)
  })
}

/// Returns the HEVC encoder for HEVC input that is cropped. The result is found once per run.
/// macOS uses VideoToolbox. Linux and Windows try the GPU encoders, then the CPU encoder
/// `libx265`. Keeping HEVC lets cropped and uncropped HEVC files share one video codec in the merge.
pub fn hevc_encoder() -> &'static str {
  static ENCODER: OnceLock<&'static str> = OnceLock::new();
  ENCODER.get_or_init(|| {
    if cfg!(target_os = "macos") {
      "hevc_videotoolbox"
    } else {
      pick_encoder(&GPU_HEVC_ENCODERS, "libx265", encoder_works)
    }
  })
}

/// Runs `convert` with `encoder`. If that fails and `encoder` is not `libx264`, runs it again
/// with `libx264`. A GPU encoder can pass the test frame but still fail on a real input.
pub fn convert_with_cpu_fallback<T>(
  encoder: &str,
  succeeded: impl Fn(&T) -> bool,
  convert: impl Fn(&str) -> T,
) -> T {
  let result = convert(encoder);
  if succeeded(&result) || encoder == "libx264" {
    return result;
  }
  println!("⚠️  {encoder} failed, retrying with libx264");
  convert("libx264")
}

#[cfg(test)]
mod test_h264_encoder {
  use super::{convert_with_cpu_fallback, pick_encoder, GPU_H264_ENCODERS, GPU_HEVC_ENCODERS};
  use std::cell::RefCell;

  #[test]
  fn fallback_keeps_result_when_encoder_succeeds() {
    let calls = RefCell::new(Vec::new());
    let ok = convert_with_cpu_fallback(
      "h264_nvenc",
      |ok: &bool| *ok,
      |encoder| {
        calls.borrow_mut().push(encoder.to_string());
        true
      },
    );
    assert!(ok);
    assert_eq!(*calls.borrow(), vec!["h264_nvenc"]);
  }

  #[test]
  fn fallback_retries_gpu_failure_with_libx264() {
    let calls = RefCell::new(Vec::new());
    let ok = convert_with_cpu_fallback(
      "h264_nvenc",
      |ok: &bool| *ok,
      |encoder| {
        calls.borrow_mut().push(encoder.to_string());
        encoder == "libx264"
      },
    );
    assert!(ok);
    assert_eq!(*calls.borrow(), vec!["h264_nvenc", "libx264"]);
  }

  #[test]
  fn fallback_does_not_retry_when_libx264_fails() {
    let calls = RefCell::new(Vec::new());
    let ok = convert_with_cpu_fallback(
      "libx264",
      |ok: &bool| *ok,
      |encoder| {
        calls.borrow_mut().push(encoder.to_string());
        false
      },
    );
    assert!(!ok);
    assert_eq!(*calls.borrow(), vec!["libx264"]);
  }

  #[test]
  fn picks_nvenc_first_and_stops_testing() {
    let tested = std::cell::RefCell::new(Vec::new());
    let picked = pick_encoder(&GPU_H264_ENCODERS, "libx264", |encoder| {
      tested.borrow_mut().push(encoder.to_string());
      true
    });
    assert_eq!(picked, "h264_nvenc");
    assert_eq!(*tested.borrow(), vec!["h264_nvenc"]);
  }

  #[test]
  fn picks_qsv_when_only_qsv_works() {
    let picked = pick_encoder(&GPU_H264_ENCODERS, "libx264", |e| e == "h264_qsv");
    assert_eq!(picked, "h264_qsv");
  }

  #[test]
  fn hevc_falls_back_to_libx265_without_gpu_encoder() {
    assert_eq!(
      pick_encoder(&GPU_HEVC_ENCODERS, "libx265", |_| false),
      "libx265"
    );
  }

  #[test]
  fn falls_back_to_libx264_without_gpu_encoder() {
    assert_eq!(
      pick_encoder(&GPU_H264_ENCODERS, "libx264", |_| false),
      "libx264"
    );
  }
}

/// Integration test: this runs real ffmpeg to test each H.264 encoder.
#[cfg(test)]
mod test_h264_encoder_integration {
  use super::{h264_encoder, hevc_encoder};

  #[test]
  fn hevc_encoder_is_a_known_hevc_encoder() {
    let encoder = hevc_encoder();
    let allowed: &[&str] = if cfg!(target_os = "macos") {
      &["hevc_videotoolbox"]
    } else {
      &["hevc_nvenc", "hevc_qsv", "hevc_amf", "libx265"]
    };
    assert!(allowed.contains(&encoder), "unexpected encoder: {encoder}");
  }

  #[test]
  fn uses_videotoolbox_on_macos_and_a_known_encoder_elsewhere() {
    // The probe can fail on a supported system, so the CPU fallback is also valid.
    let encoder = h264_encoder();
    let allowed: &[&str] = if cfg!(target_os = "macos") {
      &["h264_videotoolbox", "libx264"]
    } else {
      &["h264_nvenc", "h264_qsv", "h264_amf", "libx264"]
    };
    assert!(allowed.contains(&encoder), "unexpected encoder: {encoder}");
  }

  #[test]
  fn ffmpeg_is_installed() {
    assert!(
      which::which("ffmpeg").is_ok(),
      "ffmpeg wasn't found on the PATH"
    );
  }
}
