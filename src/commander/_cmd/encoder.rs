//! Picks the encoders. For video: a GPU or VideoToolbox encoder when one works, the CPU encoder
//! otherwise. For audio: the encoder of the codec that the merge needs.
use super::AudioProfile;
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

/// The block size of converted FLAC files, in samples. It is the largest one that the streamable
/// subset of FLAC allows for every sample rate.
const FLAC_BLOCK_SIZE: &str = "4608";

/// The FFmpeg arguments that encode audio to the shared `profile`, so all inputs can be joined.
/// Without a profile (no input has audio) the codec is AAC.
pub fn audio_encode_args(profile: Option<AudioProfile>) -> Vec<String> {
  let Some(profile) = profile else {
    return ["-c:a", "aac"].map(String::from).to_vec();
  };
  let encoder = match profile.codec {
    "mp3" => "libmp3lame",
    // FFmpeg also has its own encoders with these names, but they are experimental.
    "opus" => "libopus",
    "vorbis" => "libvorbis",
    // FFmpeg finds the encoder of all other codecs by the name of the codec.
    codec => codec,
  };
  let mut args: Vec<String> = ["-c:a", encoder].map(String::from).to_vec();
  args.extend(["-ar".to_string(), profile.sample_rate.to_string()]);
  args.extend(["-ac".to_string(), profile.channels.to_string()]);
  if profile.codec == "flac" {
    // FLAC files can only be joined when they share the block size and the bit depth. FFmpeg
    // would take both from each input. After a change it drops the audio and reports no failure.
    let bits = profile.bits.unwrap_or(16);
    args.extend(["-frame_size", FLAC_BLOCK_SIZE, "-sample_fmt"].map(String::from));
    args.push(if bits > 16 { "s32" } else { "s16" }.to_string());
    args.extend(["-bits_per_raw_sample".to_string(), bits.to_string()]);
  }
  if matches!(profile.codec, "dts" | "flac") {
    // FFmpeg counts its DTS encoder and FLAC with 32 bits as experimental.
    args.extend(["-strict", "experimental"].map(String::from));
  }
  args
}

#[cfg(test)]
mod test_audio_encode_args {
  use super::{audio_encode_args, AudioProfile};

  fn args_for(codec: &'static str, bits: Option<u32>) -> String {
    let profile = AudioProfile {
      codec,
      sample_rate: 48_000,
      channels: 2,
      bits,
    };
    audio_encode_args(Some(profile)).join(" ")
  }

  #[test]
  fn encodes_aac_with_the_shared_sample_rate_and_channels() {
    assert_eq!(args_for("aac", None), "-c:a aac -ar 48000 -ac 2");
  }

  #[test]
  fn encodes_aac_when_no_input_has_audio() {
    assert_eq!(audio_encode_args(None), ["-c:a", "aac"]);
  }

  #[test]
  fn uses_the_libraries_for_codecs_whose_ffmpeg_encoder_is_experimental() {
    assert!(args_for("opus", None).starts_with("-c:a libopus "));
    assert!(args_for("vorbis", None).starts_with("-c:a libvorbis "));
  }

  #[test]
  fn gives_every_flac_file_the_same_block_size_and_bit_depth() {
    assert_eq!(
      args_for("flac", Some(16)),
      "-c:a flac -ar 48000 -ac 2 -frame_size 4608 -sample_fmt s16 -bits_per_raw_sample 16 \
       -strict experimental"
    );
  }

  #[test]
  fn keeps_flac_with_more_than_16_bits() {
    let args = args_for("flac", Some(24));
    assert!(
      args.contains("-sample_fmt s32 -bits_per_raw_sample 24"),
      "{args}"
    );
  }

  #[test]
  fn allows_the_experimental_dts_encoder() {
    assert_eq!(
      args_for("dts", None),
      "-c:a dts -ar 48000 -ac 2 -strict experimental"
    );
  }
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
