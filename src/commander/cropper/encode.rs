//! Crops a file with FFmpeg, with a CPU encoder as fallback.
use crate::commander::_cmd::{
  describe, h264_encoder, hevc_encoder, is_hevc, keep_source_bit_rate, run_with_frame_progress,
  run_with_progress, video_frame_count, PROGRESS_ARGS,
};
use crate::helper::io_helper::verbose;
use crate::helper::str_helper::blue;
use std::{path::Path, process::Command};

/// What `encode_args` needs to know about the input and this machine. `crop_with_cpu_fallback`
/// finds it once with ffprobe and test encodes, so `encode_args` itself runs nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeFacts {
  /// The H.264 encoder (see `h264_encoder`), or `None` when the output container cannot hold
  /// H.264 (e.g. WebM).
  pub h264_encoder: Option<&'static str>,
  /// The HEVC encoder (see `hevc_encoder`) when the input is HEVC and the output container can
  /// hold it, otherwise `None`.
  pub hevc_encoder: Option<&'static str>,
  /// The source's video bitrate to keep (see `keep_source_bit_rate`), or `None`.
  pub bit_rate: Option<u64>,
}

/// Crops `input` with the normal encoder. If that fails (e.g. a hardware encoder rejects the
/// input), crops again with the CPU encoder: `libx265` for HEVC input, otherwise `libx264`. The
/// CPU encoder keeps the codec the same, so the crop step does not panic on a hardware error.
pub fn crop_with_cpu_fallback(
  input: &str,
  crop: &str,
  output: &str,
  duration_seconds: f64,
) -> std::process::Output {
  let total_frames = video_frame_count(input);
  let input_is_hevc = is_hevc(input);
  let holds_h264 = container_holds_h264(output);
  let facts = EncodeFacts {
    h264_encoder: holds_h264.then(h264_encoder),
    hevc_encoder: (holds_h264 && input_is_hevc).then(hevc_encoder),
    bit_rate: keep_source_bit_rate(input, duration_seconds),
  };
  let run = |encoder_override: Option<&str>| {
    let mut args = encode_args(input, crop, output, encoder_override, facts);
    // The output path is always the last argument. The progress flags go before it.
    let output_arg = args
      .pop()
      .expect("encode_args always ends with the output path");
    // Print the command without the progress flags, so the log line stays short.
    let shown: Vec<&str> = args
      .iter()
      .map(String::as_str)
      .chain([output_arg.as_str()])
      .collect();
    println!("🔪 Cropping, calling: {}", blue(describe("ffmpeg", &shown)));
    if !verbose() {
      args.extend(PROGRESS_ARGS.map(String::from));
    }
    args.push(output_arg);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if verbose() {
      Command::new("ffmpeg").args(&refs).output().unwrap()
    } else {
      // Progress is counted in frames, because copied subtitles make FFmpeg's time jump to the end
      // at once. Falls back to time when the frame count is unknown.
      match total_frames {
        Some(frames) => run_with_frame_progress(&refs, "Removing black bars", frames),
        None => run_with_progress(&refs, "Removing black bars", duration_seconds),
      }
    }
  };
  let res = run(None);
  if res.status.success() {
    return res;
  }
  let cpu_encoder = if input_is_hevc { "libx265" } else { "libx264" };
  println!("⚠️  Cropping with the default encoder failed, retrying with {cpu_encoder}");
  run(Some(cpu_encoder))
}

/// The FFmpeg arguments that crop `input` to `crop` and write `output`.
/// Video, audio and subtitles are mapped. Data streams such as `tmcd` are dropped.
/// Chapters and metadata are copied from the input by FFmpeg's defaults.
pub fn encode_args(
  input: &str,
  crop: &str,
  output: &str,
  encoder_override: Option<&str>,
  facts: EncodeFacts,
) -> Vec<String> {
  let mut args: Vec<String> = ["-y", "-v", "error"].map(String::from).to_vec();
  // On macOS, VideoToolbox decodes the input, so the media engine does the work instead of the
  // CPU. A retry passes `encoder_override` (the CPU encoder), so it decodes on the CPU too. If
  // VideoToolbox is what failed, the retry does not hit the same decoder again.
  if cfg!(target_os = "macos") && encoder_override.is_none() {
    args.extend(["-hwaccel", "videotoolbox"].map(String::from));
  }
  // The picture is video stream 0. A cover image (e.g. PNG) is video stream 1, and it is copied
  // as it is. WebM cannot hold PNG, so the cover is dropped there.
  let encoder = encoder_override.or(facts.h264_encoder);
  let keeps_cover = encoder.is_some();
  args.extend(["-i", input, "-map", "0:v:0", "-map", "0:a?", "-map", "0:s?"].map(String::from));
  if keeps_cover {
    args.extend(["-map", "0:v:1?"].map(String::from));
  }
  // Subtitles are copied unchanged, so they are kept as they are.
  args.extend(["-c:s", "copy", "-filter:v:0"].map(String::from));
  args.push(format!("crop={crop}"));
  if let Some(encoder) = encoder {
    // Keep HEVC input as HEVC on every OS, instead of re-encoding it to H.264. Otherwise the
    // cropped file would not share a video codec with the other inputs. A retry passes
    // `encoder_override`, which replaces this choice.
    let encoder = match (encoder_override, facts.hevc_encoder) {
      (None, Some(hevc)) => hevc,
      _ => encoder,
    };
    args.extend(["-c:v:0".to_string(), encoder.to_string()]);
    if encoder.starts_with("hevc") || encoder == "libx265" {
      args.extend(["-tag:v:0", "hvc1"].map(String::from));
    }
    // Keep the source's video bitrate on long inputs (see `keep_source_bit_rate`).
    if let Some(bit_rate) = facts.bit_rate {
      args.extend(["-b:v:0".to_string(), bit_rate.to_string()]);
    }
    if keeps_cover {
      args.extend(["-c:v:1", "copy"].map(String::from));
    }
  }
  // The chapters are added by the merge, like for converted inputs.
  args.extend(["-map_chapters", "-1"].map(String::from));
  args.push(output.to_string());
  args
}

/// True for containers that can hold H.264. Other containers (e.g. WebM) keep FFmpeg's default
/// video codec, because H.264 cannot be stored in them.
pub fn container_holds_h264(output: &str) -> bool {
  Path::new(output)
    .extension()
    .and_then(|extension| extension.to_str())
    .is_some_and(|extension| {
      matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4" | "m4v" | "mov" | "mkv"
      )
    })
}

#[cfg(test)]
mod test_encode_args {
  use super::{container_holds_h264, encode_args, EncodeFacts};

  /// An H.264 input written to MP4, on a machine whose H.264 encoder is `libx264`.
  const MP4: EncodeFacts = EncodeFacts {
    h264_encoder: Some("libx264"),
    hevc_encoder: None,
    bit_rate: None,
  };

  /// An input written to WebM, which cannot hold H.264.
  const WEBM: EncodeFacts = EncodeFacts {
    h264_encoder: None,
    hevc_encoder: None,
    bit_rate: None,
  };

  #[test]
  fn decodes_with_videotoolbox_only_on_macos() {
    let args = encode_args("in.mp4", "1920:688:0:16", "out.mp4", None, MP4);
    let has_flag = args
      .windows(2)
      .any(|pair| pair == ["-hwaccel", "videotoolbox"]);
    assert_eq!(has_flag, cfg!(target_os = "macos"));
  }

  #[test]
  fn cpu_retry_does_not_decode_with_videotoolbox() {
    let args = encode_args("in.mp4", "1920:688:0:16", "out.mp4", Some("libx264"), MP4);
    assert!(!args
      .windows(2)
      .any(|pair| pair == ["-hwaccel", "videotoolbox"]));
  }

  #[test]
  fn keeps_extension_without_h264_for_webm() {
    assert!(!container_holds_h264("clip.webm"));
    assert!(container_holds_h264("clip.MP4"));
  }

  #[test]
  fn crops_and_keeps_video_audio_and_subtitles() {
    let args = encode_args("in.webm", "1920:688:0:16", "out.webm", None, WEBM);
    assert!(args
      .windows(2)
      .any(|pair| pair == ["-filter:v:0", "crop=1920:688:0:16"]));
    assert!(args.windows(2).any(|pair| pair == ["-map", "0:v:0"]));
    assert!(args.windows(2).any(|pair| pair == ["-map", "0:s?"]));
    assert!(args.windows(2).any(|pair| pair == ["-c:s", "copy"]));
    assert!(!args.contains(&"-c:v:0".to_string()));
  }

  #[test]
  fn drops_the_chapters_of_the_input() {
    let args = encode_args("in.mp4", "1920:688:0:16", "out.mp4", None, MP4);
    assert!(args.windows(2).any(|pair| pair == ["-map_chapters", "-1"]));
    assert_eq!(args.last().map(String::as_str), Some("out.mp4"));
  }

  #[test]
  fn keeps_a_cover_image_as_a_copied_second_video_stream() {
    let args = encode_args("in.mp4", "1920:688:0:16", "out.mp4", None, MP4);
    assert!(args.windows(2).any(|pair| pair == ["-map", "0:v:1?"]));
    assert!(args.windows(2).any(|pair| pair == ["-c:v:1", "copy"]));
  }

  #[test]
  fn drops_the_cover_image_for_webm_output() {
    let args = encode_args("in.webm", "1920:688:0:16", "out.webm", None, WEBM);
    assert!(!args.contains(&"0:v:1?".to_string()));
  }

  #[test]
  fn keeps_hevc_input_as_hevc_unless_the_cpu_retry_overrides_it() {
    let hevc = EncodeFacts {
      hevc_encoder: Some("libx265"),
      ..MP4
    };
    let args = encode_args("in.mp4", "1920:688:0:16", "out.mp4", None, hevc);
    assert!(args.windows(2).any(|pair| pair == ["-c:v:0", "libx265"]));
    assert!(args.windows(2).any(|pair| pair == ["-tag:v:0", "hvc1"]));

    let retry = encode_args("in.mp4", "1920:688:0:16", "out.mp4", Some("libx264"), hevc);
    assert!(retry.windows(2).any(|pair| pair == ["-c:v:0", "libx264"]));
  }

  #[test]
  fn keeps_the_source_bit_rate_when_one_is_given() {
    let facts = EncodeFacts {
      bit_rate: Some(8_000_000),
      ..MP4
    };
    let args = encode_args("in.mp4", "1920:688:0:16", "out.mp4", None, facts);
    assert!(args.windows(2).any(|pair| pair == ["-b:v:0", "8000000"]));
  }
}
