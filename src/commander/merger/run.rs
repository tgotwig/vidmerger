//! Runs a merge plan: converts the inputs that need it and merges them with FFmpeg.
use super::plan::{InputAction, MergePlan};
use crate::commander::_cmd::{self, MergeTarget, VideoTarget};
use crate::helper::str_helper::gen_input_file_content_for_ffmpeg;
use std::fs;
use std::path::Path;
use std::process::Output;

/// Converts the inputs as `plan` says, rewrites the concat list to use them, and runs the merge.
pub fn run_plan(
  plan: &MergePlan,
  inputs_with_durations: &[(String, f64)],
  tmp_dir: &Path,
  concat_list: &str,
  output: &str,
  chapters: &str,
  total_seconds: f64,
) -> Output {
  let inputs = convert_inputs(inputs_with_durations, plan, tmp_dir);
  // If a HEVC conversion fell back to H.264 (libx264), the converted inputs no longer share one
  // codec. Redo every conversion with H.264, so the concat step sees a single codec.
  // Only converted outputs can fall back. Copied inputs keep their own streams, so they are not
  // checked. Skip the check entirely when nothing was converted.
  let converted_outputs = plan
    .actions
    .iter()
    .zip(&inputs)
    .filter(|(action, _)| matches!(action, InputAction::Convert { .. }))
    .map(|(_, path)| path);
  let fell_back = plan.hevc && converted_outputs.clone().any(|path| !is_hevc_file(path));
  let inputs = if fell_back {
    println!("⚠️  A HEVC conversion fell back to H.264, converting every input to H.264");
    let h264_plan = MergePlan {
      profile: plan.profile,
      audio_only: plan.audio_only,
      hevc: false,
      converted_format: plan.converted_format.clone(),
      video_size: plan.video_size.clone(),
      keep_video_streams: plan.keep_video_streams.clone(),
      attached_covers: plan.attached_covers.clone(),
      audio_tracks: plan.audio_tracks.clone(),
      target_audio_tracks: plan.target_audio_tracks,
      actions: plan
        .actions
        .iter()
        .map(|action| match action {
          InputAction::Copy => InputAction::Convert {
            silent_audio: false,
          },
          InputAction::Convert { silent_audio } => InputAction::Convert {
            silent_audio: *silent_audio,
          },
        })
        .collect(),
    };
    convert_inputs(inputs_with_durations, &h264_plan, tmp_dir)
  } else {
    inputs
  };
  fs::write(concat_list, gen_input_file_content_for_ffmpeg(&inputs))
    .expect("Failed to write the concat list");
  _cmd::merge(
    concat_list.to_string(),
    output,
    chapters,
    total_seconds,
    &MergeTarget {
      attached_covers: plan.attached_covers.clone(),
      drop_video: plan.audio_only && plan.keep_video_streams.is_empty(),
      encode_flac: plan.profile.is_some_and(|p| p.codec == "flac"),
    },
  )
}

/// True when the file's first video stream is HEVC. A file that cannot be probed is not HEVC.
fn is_hevc_file(path: &str) -> bool {
  _cmd::is_hevc(path)
}

/// Returns the path to merge for each input, in the same order as the inputs. Copied inputs
/// keep their path. Converted inputs are written to `tmp_dir`, in the format the plan says.
pub fn convert_inputs(
  inputs_with_durations: &[(String, f64)],
  plan: &MergePlan,
  tmp_dir: &Path,
) -> Vec<String> {
  inputs_with_durations
    .iter()
    .zip(&plan.actions)
    .enumerate()
    .map(|(index, ((input, duration), action))| match action {
      InputAction::Copy => input.clone(),
      InputAction::Convert { silent_audio } => {
        let output = tmp_dir.join(format!("converted_{index}.{}", plan.converted_format));
        let output = output.to_string_lossy().to_string();
        let res = _cmd::convert_for_merge(
          input,
          &output,
          plan.profile,
          // Silent tracks fill the gap up to the target track count.
          if *silent_audio {
            plan
              .target_audio_tracks
              .saturating_sub(plan.audio_tracks[index])
          } else {
            0
          },
          plan.hevc,
          *duration,
          VideoTarget {
            has_picture: !plan.audio_only,
            size: plan.video_size[index],
            keep_video_streams: plan.keep_video_streams.clone(),
          },
        );
        if !res.status.success() {
          panic!(
            "❌ Converting {} failed (exit code: {:?}):{}",
            input,
            res.status.code(),
            String::from_utf8_lossy(&res.stderr)
          );
        }
        output
      }
    })
    .collect()
}

/// Integration tests: these run real ffmpeg and ffprobe on generated clips.
#[cfg(test)]
mod test_merge_integration {
  use super::super::plan::plan_merge;
  use super::{convert_inputs, run_plan, InputAction, MergePlan};
  use crate::commander::_cmd::{get_media_seconds, probe_streams, AudioProfile, MediaStream};
  use std::fs;
  use std::path::{Path, PathBuf};
  use std::process::Command;

  /// A temp folder that is removed when the test ends, even if an assert fails.
  struct TempDir(PathBuf);

  impl TempDir {
    fn new(name: &str) -> Self {
      let dir = std::env::temp_dir().join(format!("vidmerger-merge-{name}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      TempDir(dir)
    }
  }

  impl Drop for TempDir {
    fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
    }
  }

  /// Creates a 1-second video. With `audio`, it also has a 440 Hz tone.
  fn make_clip(path: &Path, audio: bool) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-y", "-f", "lavfi", "-i"]);
    cmd.arg("testsrc=d=1:s=160x120:r=25");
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
  fn convert_inputs_turns_a_silent_clip_into_a_clip_with_audio() {
    let dir = TempDir::new("convert");
    let input = dir.0.join("silent.mp4");
    make_clip(&input, false);

    let profile = AudioProfile {
      codec: "aac",
      sample_rate: 48_000,
      channels: 2,
      bits: None,
    };
    let plan = MergePlan {
      profile: Some(profile),
      audio_only: false,
      hevc: false,
      converted_format: "mp4".into(),
      actions: vec![InputAction::Convert { silent_audio: true }],
      video_size: vec![None],
      keep_video_streams: vec![],
      attached_covers: vec![],
      audio_tracks: vec![0],
      target_audio_tracks: 1,
    };
    let files = [input.to_str().unwrap().to_string()];

    let inputs_with_durations = vec![(files[0].clone(), 1.0)];
    let converted = convert_inputs(&inputs_with_durations, &plan, &dir.0);

    assert_eq!(converted.len(), 1);
    assert!(
      converted[0].ends_with("converted_0.mp4"),
      "{}",
      converted[0]
    );
    let streams = probe_streams(&converted[0]).unwrap();
    let audio = streams
      .iter()
      .find(|s| s.kind == "audio")
      .expect("no audio");
    assert_eq!(audio.codec, "aac");
    assert_eq!(audio.sample_rate, Some(48_000));
    assert_eq!(audio.channels, Some(2));
  }

  #[test]
  fn run_plan_merges_two_clips_into_one_output() {
    let dir = TempDir::new("plan");
    let first = dir.0.join("1 - first.mp4");
    let second = dir.0.join("2 - second.mp4");
    make_clip(&first, false);
    make_clip(&second, false);

    let plan = MergePlan {
      profile: Some(AudioProfile {
        codec: "aac",
        sample_rate: 44_100,
        channels: 1,
        bits: None,
      }),
      audio_only: false,
      hevc: false,
      converted_format: "mp4".into(),
      actions: vec![
        InputAction::Convert { silent_audio: true },
        InputAction::Convert { silent_audio: true },
      ],
      video_size: vec![None, None],
      keep_video_streams: vec![],
      attached_covers: vec![],
      audio_tracks: vec![0, 0],
      target_audio_tracks: 1,
    };
    let files = [
      first.to_str().unwrap().to_string(),
      second.to_str().unwrap().to_string(),
    ];

    let concat_list = dir.0.join("list.txt");
    let chapters = dir.0.join("chapters.txt");
    fs::write(&chapters, ";FFMETADATA1\n").unwrap();
    let output = dir.0.join("merged.mp4");

    let inputs_with_durations: Vec<(String, f64)> =
      files.iter().map(|file| (file.clone(), 1.0)).collect();
    let result = run_plan(
      &plan,
      &inputs_with_durations,
      &dir.0,
      concat_list.to_str().unwrap(),
      output.to_str().unwrap(),
      chapters.to_str().unwrap(),
      2.0,
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let seconds = get_media_seconds(output.to_str().unwrap()).unwrap();
    assert!(
      (seconds - 2.0).abs() < 0.3,
      "expected about 2s, got {seconds}"
    );
  }

  /// Creates a 1-second video with an attached PNG cover as its second video stream, and an
  /// audio stream at `sample_rate` Hz (mono AAC).
  fn make_clip_with_cover(path: &Path, sample_rate: u32) {
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y"])
      .args(["-f", "lavfi", "-i", "testsrc=d=1:s=160x120:r=25"])
      .args(["-f", "lavfi", "-i", "color=c=red:s=64x64:d=1"])
      .args(["-f", "lavfi", "-i"])
      .arg(format!("sine=f=440:d=1:sample_rate={sample_rate}"))
      .args(["-map", "0:v", "-map", "1:v", "-map", "2:a"])
      .args(["-c:v:0", "libx264", "-pix_fmt", "yuv420p"])
      .args(["-c:v:1", "mjpeg", "-disposition:v:1", "attached_pic"])
      .args(["-c:a", "aac", "-shortest"])
      .arg(path)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create the cover test clip");
  }

  #[test]
  fn merge_keeps_an_attached_cover_when_audio_forces_conversion() {
    // Both inputs have an attached cover. The second input's audio rate differs, which forces
    // a conversion. The cover must survive the conversion and the concat must succeed.
    let dir = TempDir::new("cover-merge");
    let first = dir.0.join("1 - first.mp4");
    let second = dir.0.join("2 - second.mp4");
    make_clip_with_cover(&first, 48_000);
    make_clip_with_cover(&second, 44_100);

    let files = [
      first.to_str().unwrap().to_string(),
      second.to_str().unwrap().to_string(),
    ];
    let probes: Vec<Vec<MediaStream>> = files
      .iter()
      .map(|path| probe_streams(path).unwrap())
      .collect();
    let sizes = vec![None, None];
    let cropped = vec![false, false];
    let plan = plan_merge(&probes, &sizes, &cropped, "mp4", false);
    assert_eq!(plan.keep_video_streams, vec![1]);
    assert!(plan
      .actions
      .iter()
      .all(|action| matches!(action, InputAction::Convert { .. })));

    let concat_list = dir.0.join("list.txt");
    let chapters = dir.0.join("chapters.txt");
    fs::write(&chapters, ";FFMETADATA1\n").unwrap();
    let output = dir.0.join("merged.mp4");
    let inputs_with_durations: Vec<(String, f64)> =
      files.iter().map(|file| (file.clone(), 1.0)).collect();
    let result = run_plan(
      &plan,
      &inputs_with_durations,
      &dir.0,
      concat_list.to_str().unwrap(),
      output.to_str().unwrap(),
      chapters.to_str().unwrap(),
      2.0,
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    // The merged output keeps the picture and the cover, and both clips are joined.
    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    let video_codecs: Vec<&str> = streams
      .iter()
      .filter(|s| s.kind == "video")
      .map(|s| s.codec.as_str())
      .collect();
    assert_eq!(video_codecs, vec!["h264", "mjpeg"]);
    let cover = streams
      .iter()
      .find(|s| s.kind == "video" && s.codec == "mjpeg")
      .expect("the merged output has no MJPEG stream");
    assert!(
      cover.attached_pic,
      "the merged MJPEG stream lost its attached_pic disposition"
    );
    let seconds = get_media_seconds(output.to_str().unwrap()).unwrap();
    assert!(
      (seconds - 2.0).abs() < 0.3,
      "expected about 2s, got {seconds}"
    );
  }

  /// Creates a 1-second video with two audio tracks (440 Hz and 880 Hz).
  fn make_clip_with_two_audio_tracks(path: &Path) {
    let status = Command::new("ffmpeg")
      .args(["-v", "error", "-y"])
      .args(["-f", "lavfi", "-i", "testsrc=d=1:s=160x120:r=25"])
      .args(["-f", "lavfi", "-i", "sine=f=440:d=1"])
      .args(["-f", "lavfi", "-i", "sine=f=880:d=1"])
      .args(["-map", "0:v", "-map", "1:a", "-map", "2:a"])
      .args([
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
      ])
      .arg(path)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to create two-track test clip");
  }

  #[test]
  fn run_plan_gives_the_output_every_audio_track_when_the_shorter_input_is_first() {
    let dir = TempDir::new("plan-tracks");
    let one_track = dir.0.join("1 - one track.mp4");
    let two_tracks = dir.0.join("2 - two tracks.mp4");
    make_clip(&one_track, true);
    make_clip_with_two_audio_tracks(&two_tracks);

    let profile = AudioProfile {
      codec: "aac",
      sample_rate: 48_000,
      channels: 2,
      bits: None,
    };
    // The input with fewer tracks comes first. It gets one silent track to match the other.
    let plan = MergePlan {
      profile: Some(profile),
      audio_only: false,
      hevc: false,
      converted_format: "mp4".into(),
      actions: vec![
        InputAction::Convert { silent_audio: true },
        InputAction::Convert {
          silent_audio: false,
        },
      ],
      video_size: vec![None, None],
      keep_video_streams: vec![],
      attached_covers: vec![],
      audio_tracks: vec![1, 2],
      target_audio_tracks: 2,
    };
    let files = [
      one_track.to_str().unwrap().to_string(),
      two_tracks.to_str().unwrap().to_string(),
    ];
    let inputs_with_durations: Vec<(String, f64)> =
      files.iter().map(|file| (file.clone(), 1.0)).collect();

    let concat_list = dir.0.join("list.txt");
    let chapters = dir.0.join("chapters.txt");
    fs::write(&chapters, ";FFMETADATA1\n").unwrap();
    let output = dir.0.join("merged.mp4");

    let result = run_plan(
      &plan,
      &inputs_with_durations,
      &dir.0,
      concat_list.to_str().unwrap(),
      output.to_str().unwrap(),
      chapters.to_str().unwrap(),
      2.0,
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );

    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    let audio_tracks = streams.iter().filter(|s| s.kind == "audio").count();
    assert_eq!(audio_tracks, 2, "expected two audio tracks in {streams:?}");
  }

  /// Plans and runs the merge of `files` into `merged.<file_format>` in `dir`. Returns the plan and
  /// the output path after asserting that the merge succeeded.
  fn plan_and_merge(dir: &Path, files: &[String], file_format: &str) -> (MergePlan, PathBuf) {
    let probes: Vec<Vec<MediaStream>> = files
      .iter()
      .map(|path| probe_streams(path).unwrap())
      .collect();
    let sizes = vec![None; files.len()];
    let cropped = vec![false; files.len()];
    let plan = plan_merge(&probes, &sizes, &cropped, file_format, false);
    let concat_list = dir.join("list.txt");
    let chapters = dir.join("chapters.txt");
    fs::write(&chapters, ";FFMETADATA1\n").unwrap();
    let output = dir.join(format!("merged.{file_format}"));
    let inputs_with_durations: Vec<(String, f64)> =
      files.iter().map(|file| (file.clone(), 1.0)).collect();
    let result = run_plan(
      &plan,
      &inputs_with_durations,
      dir,
      concat_list.to_str().unwrap(),
      output.to_str().unwrap(),
      chapters.to_str().unwrap(),
      files.len() as f64,
    );
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    (plan, output)
  }

  #[test]
  fn merge_copies_clips_with_a_chapter_track_and_a_cover() {
    // FFmpeg writes chapters into MP4 files as a text track (a `bin_data` data stream), placed
    // before the cover. Such clips are copied, not converted, and the cover stays.
    let dir = TempDir::new("chapter-track");
    let meta = dir.0.join("meta.txt");
    fs::write(
      &meta,
      ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\ntitle=A\n",
    )
    .unwrap();
    let with_cover = dir.0.join("with-cover.mp4");
    make_clip_with_cover(&with_cover, 48_000);
    let files: Vec<String> = ["1 - first.mp4", "2 - second.mp4"]
      .iter()
      .map(|name| {
        let path = dir.0.join(name);
        let status = Command::new("ffmpeg")
          .args(["-v", "error", "-y", "-i"])
          .arg(&with_cover)
          .arg("-i")
          .arg(&meta)
          .args(["-map", "0", "-map_metadata", "1", "-c", "copy"])
          .arg(&path)
          .status()
          .expect("ffmpeg must be installed");
        assert!(status.success(), "failed to add the chapter track");
        path.to_str().unwrap().to_string()
      })
      .collect();
    let kinds: Vec<String> = probe_streams(&files[0])
      .unwrap()
      .iter()
      .map(|s| s.kind.clone())
      .collect();
    assert_eq!(kinds, ["video", "audio", "data", "video"]);

    let (plan, output) = plan_and_merge(&dir.0, &files, "mp4");
    assert_eq!(plan.actions, vec![InputAction::Copy, InputAction::Copy]);
    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    assert!(
      streams.iter().any(|s| s.kind == "video" && s.attached_pic),
      "expected the cover in {streams:?}"
    );
  }

  #[test]
  fn merge_copies_mov_clips_with_a_timecode_track() {
    // A `tmcd` track turns into a stream of unknown type in the concat demuxer, which no output
    // format can hold. The merge drops it, so such clips are copied too.
    let dir = TempDir::new("timecode-track");
    let files: Vec<String> = ["1 - first.mov", "2 - second.mov"]
      .iter()
      .map(|name| {
        let path = dir.0.join(name);
        let status = Command::new("ffmpeg")
          .args(["-v", "error", "-y"])
          .args(["-f", "lavfi", "-i", "testsrc=d=1:s=160x120:r=25"])
          .args(["-f", "lavfi", "-i", "sine=f=440:d=1"])
          .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
          .args(["-timecode", "01:00:00:00", "-shortest"])
          .arg(&path)
          .status()
          .expect("ffmpeg must be installed");
        assert!(status.success(), "failed to create the timecode test clip");
        path.to_str().unwrap().to_string()
      })
      .collect();
    assert!(probe_streams(&files[0])
      .unwrap()
      .iter()
      .any(|s| s.kind == "data"));

    let (plan, output) = plan_and_merge(&dir.0, &files, "mp4");
    assert_eq!(plan.actions, vec![InputAction::Copy, InputAction::Copy]);
    let seconds = get_media_seconds(output.to_str().unwrap()).unwrap();
    assert!(
      (seconds - 2.0).abs() < 0.3,
      "expected about 2s, got {seconds}"
    );
  }

  /// Decodes the audio of `files` one after the other.
  fn decode(files: &[&str]) -> Vec<u8> {
    files
      .iter()
      .flat_map(|file| {
        let output = Command::new("ffmpeg")
          .args(["-v", "error", "-i", file, "-f", "s32le", "-"])
          .output()
          .expect("ffmpeg must be installed");
        output.stdout
      })
      .collect()
  }

  #[test]
  fn merge_keeps_every_sample_of_flac_files_with_other_block_sizes() {
    // FFmpeg drops the audio of a FLAC file when its blocks are larger than those of the first
    // file, and still reports success. A copy would also keep the length of the first file.
    let dir = TempDir::new("flac-blocks");
    let files: Vec<String> = [("1 - first.flac", "1152"), ("2 - second.flac", "4608")]
      .iter()
      .map(|(name, block_size)| {
        let path = dir.0.join(name);
        let status = Command::new("ffmpeg")
          .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
          .args(["sine=f=440:r=48000:d=1", "-c:a", "flac"])
          .args(["-frame_size", block_size])
          .args(["-sample_fmt", "s32", "-bits_per_raw_sample", "24"])
          .arg(&path)
          .status()
          .expect("ffmpeg must be installed");
        assert!(status.success(), "failed to create the FLAC test file");
        path.to_str().unwrap().to_string()
      })
      .collect();

    let (_, output) = plan_and_merge(&dir.0, &files, "flac");
    let output = output.to_str().unwrap();
    assert_eq!(get_media_seconds(output).unwrap(), 2.0);
    assert_eq!(probe_streams(output).unwrap()[0].bits, Some(24));
    assert!(
      decode(&[output]) == decode(&[&files[0], &files[1]]),
      "the merged audio differs from the inputs"
    );
  }

  #[test]
  fn merge_flags_the_cover_of_music_files_again() {
    let dir = TempDir::new("music-cover");
    let files: Vec<String> = ["1 - first.flac", "2 - second.flac"]
      .iter()
      .map(|name| {
        let path = dir.0.join(name);
        let status = Command::new("ffmpeg")
          .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=d=1"])
          .args(["-f", "lavfi", "-i", "color=c=red:s=64x64:d=1"])
          .args(["-map", "0", "-map", "1", "-c:a", "flac", "-c:v", "mjpeg"])
          .args(["-frames:v", "1", "-disposition:v", "attached_pic"])
          .arg(&path)
          .status()
          .expect("ffmpeg must be installed");
        assert!(status.success(), "failed to create the cover test file");
        path.to_str().unwrap().to_string()
      })
      .collect();

    let (_, output) = plan_and_merge(&dir.0, &files, "flac");
    let streams = probe_streams(output.to_str().unwrap()).unwrap();
    let kinds: Vec<(&str, bool)> = streams
      .iter()
      .map(|s| (s.codec.as_str(), s.attached_pic))
      .collect();
    assert_eq!(kinds, [("flac", false), ("mjpeg", true)]);
  }
}
