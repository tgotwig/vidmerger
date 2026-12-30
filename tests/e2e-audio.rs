mod e2e_audio {
  use assert_cmd::Command;
  use std::fs;

  static BIN: &str = "vidmerger";

  #[test]
  fn call_merger_on_flac_files() {
    let dir = prep("call_merger_on_flac_files");
    for name in ["1 - first.flac", "2 - second.flac"] {
      make_tone(&format!("{dir}/{name}"), "flac", 48_000);
    }

    Command::cargo_bin(BIN)
      .unwrap()
      .args(["-y", "--skip-fps-changer", "--skip-cropper", "-f", "flac"])
      .arg(&dir)
      .assert()
      .success();

    assert_eq!(probe(&format!("{dir}/output.flac")), "flac,48000 2.000000");
  }

  #[test]
  fn call_merger_on_audio_files_with_different_sample_rates() {
    let dir = prep("call_merger_on_audio_files_with_different_sample_rates");
    // The format, its FFmpeg encoder, and the codec that the output must have.
    let formats = [
      ("ac3", "ac3", "ac3"),
      ("flac", "flac", "flac"),
      ("mp2", "mp2", "mp2"),
      ("mp3", "libmp3lame", "mp3"),
      ("wav", "pcm_s16le", "pcm_s16le"),
    ];
    for (format, encoder, _) in formats {
      make_tone(&format!("{dir}/1 - first.{format}"), encoder, 48_000);
      make_tone(&format!("{dir}/2 - second.{format}"), encoder, 44_100);
    }

    // One run merges every format on its own.
    Command::cargo_bin(BIN)
      .unwrap()
      .arg("-y")
      .arg(&dir)
      .assert()
      .success();

    for (format, _, codec) in formats {
      let output = probe(&format!("{dir}/output.{format}"));
      let (stream, seconds) = output.split_once(' ').unwrap();
      assert_eq!(stream, format!("{codec},48000"), "{format}");
      let seconds: f64 = seconds.parse().unwrap();
      assert!((seconds - 2.0).abs() < 0.2, "{format} has {seconds}s");
    }
  }

  /// Creates an empty test folder, so files from an earlier run cannot be merged again.
  fn prep(test_name: &str) -> String {
    let dir = format!("data/{test_name}");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
  }

  /// Creates a 1-second tone.
  fn make_tone(path: &str, encoder: &str, sample_rate: u32) {
    Command::new("ffmpeg")
      .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
      .arg(format!("sine=f=440:r={sample_rate}:d=1"))
      .args(["-c:a", encoder, path])
      .assert()
      .success();
  }

  /// Returns the codec, the sample rate and the length of a file, e.g. `flac,48000 2.000000`.
  fn probe(path: &str) -> String {
    let output = Command::new("ffprobe")
      .args(["-v", "error", "-show_entries"])
      .args(["stream=codec_name,sample_rate:format=duration"])
      .args(["-of", "csv=p=0", path])
      .output()
      .unwrap();
    // Windows ends the lines with `\r\n`.
    String::from_utf8_lossy(&output.stdout)
      .split_whitespace()
      .collect::<Vec<_>>()
      .join(" ")
  }
}
