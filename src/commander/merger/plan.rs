//! Decides how each input is merged: copied as it is or converted, and with which streams.
//! Pure logic on ffprobe results, no IO.
use crate::commander::_cmd::{AudioProfile, MediaStream};

/// What happens to one input before the merge.
#[derive(Debug, PartialEq, Eq)]
pub enum InputAction {
  /// Use the file as it is (stream copy).
  Copy,
  /// Re-encode the file to the shared profile. `silent_audio` adds silence when the file has no audio.
  Convert { silent_audio: bool },
}

/// The shared audio profile, the one video codec used for every converted input, and one action
/// per input (same order as the inputs).
#[derive(Debug, PartialEq, Eq)]
pub struct MergePlan {
  pub profile: Option<AudioProfile>,
  /// `true` when every input is HEVC and the OS has a hardware HEVC encoder. Otherwise H.264.
  pub hevc: bool,
  pub actions: Vec<InputAction>,
  /// The `(width, height)` each input's video is scaled to when converted. `None` for inputs
  /// without video.
  pub video_size: Vec<Option<(u32, u32)>>,
  /// Secondary video streams (index among video streams, from 1) kept in converted inputs. Kept
  /// only when every input has the same secondary video codecs in the same order, and the MP4
  /// format can hold each codec. Index 1 is the cover image.
  pub keep_video_streams: Vec<usize>,
  /// Output video indices (from 1) of the kept streams that are attached pictures (covers). The
  /// final merge must flag each again, because concatenation drops that flag.
  pub attached_covers: Vec<usize>,
  /// How many audio tracks each input has, in input order.
  pub audio_tracks: Vec<usize>,
  /// How many audio tracks every converted input gets. Inputs with fewer get silent tracks.
  pub target_audio_tracks: usize,
}

/// The audio settings of the first audio stream found in any input, or `None` if no input has audio.
fn audio_profile(probes: &[Vec<MediaStream>]) -> Option<AudioProfile> {
  let stream = probes
    .iter()
    .flatten()
    .find(|stream| stream.kind == "audio")?;
  Some(AudioProfile {
    sample_rate: stream.sample_rate?,
    channels: stream.channels?,
  })
}

/// The audio codec an input must have to be copied into the output format.
/// Converted inputs are always AAC, so MP3 output needs MP3 audio.
fn copyable_audio_codec(file_format: &str) -> &'static str {
  if file_format == "mp3" {
    "mp3"
  } else {
    "aac"
  }
}

/// Returns the `(width, height)` that most inputs share, or `None` if no input has video. When
/// two sizes are equally common, the one that appears first wins.
pub fn most_common_size(sizes: &[Option<(u32, u32)>]) -> Option<(u32, u32)> {
  let mut best: Option<((u32, u32), usize)> = None;
  for size in sizes.iter().flatten() {
    let count = sizes
      .iter()
      .flatten()
      .filter(|other| *other == size)
      .count();
    best = match best {
      Some((_, best_count)) if best_count >= count => best,
      _ => Some((*size, count)),
    };
  }
  best.map(|(size, _)| size)
}

/// True when the MP4 format can hold a secondary video stream with this codec and attached-picture
/// status. Converting keeps a stream only when this is true, because FFmpeg fails on other codecs.
/// BMP is accepted only as an attached cover: ordinary BMP video is not kept.
fn mp4_can_hold_codec(codec: &str, attached_pic: bool) -> bool {
  match codec {
    "bmp" => attached_pic,
    "png" | "mjpeg" | "h264" | "hevc" | "mpeg2video" | "mpeg4" | "av1" | "vp9" => true,
    _ => false,
  }
}

/// The secondary video streams of an input (every video stream after the first), in order, as
/// `(codec, attached_pic)`. An attached picture is a cover image (album art), which is ffprobe's
/// `attached_pic` disposition. Other secondary video is ordinary extra video.
fn secondary_video(streams: &[MediaStream]) -> Vec<(String, bool)> {
  streams
    .iter()
    .filter(|s| s.kind == "video")
    .skip(1)
    .map(|s| (s.codec.clone(), s.attached_pic))
    .collect()
}

/// Decides how each input is merged. An input is copied only when its audio has the codec the
/// output format needs, the shared profile, its streams (data streams like `tmcd` included, unless
/// they come last) match the first input's, it has no other extra streams (e.g. attachments), and
/// its video has the most common size (`sizes`). Other inputs are converted and scaled to that size.
/// With `force_convert`, every input is converted.
pub fn plan_merge(
  probes: &[Vec<MediaStream>],
  sizes: &[Option<(u32, u32)>],
  cropped: &[bool],
  file_format: &str,
  force_convert: bool,
) -> MergePlan {
  let target_size = most_common_size(sizes);
  let profile = audio_profile(probes);
  // Converted inputs all get the most audio tracks any input has. At least one track is needed
  // when there is audio, so an input without audio can get silence.
  let audio_tracks: Vec<usize> = probes
    .iter()
    .map(|streams| streams.iter().filter(|s| s.kind == "audio").count())
    .collect();
  let target_audio_tracks = audio_tracks
    .iter()
    .copied()
    .max()
    .unwrap_or(0)
    .max(usize::from(profile.is_some()));
  // Secondary video (covers and extra video) is kept only when every input has the same ones, in
  // the same order, with the same attached-picture status. Covers and extra video use this same
  // layout rule, so one check covers both.
  let secondary: Vec<Vec<(String, bool)>> = probes.iter().map(|s| secondary_video(s)).collect();
  // Inputs share a layout when every one matches the first. An empty layout (no secondary video)
  // is shared too, but nothing needs keeping then.
  let layouts_match = secondary
    .iter()
    .all(|layout| Some(layout) == secondary.first());
  let shared_secondary = if layouts_match {
    secondary.first().cloned().unwrap_or_default()
  } else {
    Vec::new()
  };
  // Only the streams the MP4 format can hold are kept (e.g. a `gif` cover is not). The index is the
  // stream's position among the video streams, starting at 1 (0 is the picture).
  let kept: Vec<(usize, bool)> = shared_secondary
    .iter()
    .enumerate()
    .filter(|(_, (codec, attached))| mp4_can_hold_codec(codec, *attached))
    .map(|(position, (_, attached))| (position + 1, *attached))
    .collect();
  let keep_video_streams: Vec<usize> = kept.iter().map(|(index, _)| *index).collect();
  // The copied streams keep their order, so a kept stream's output index is its place in the
  // kept list (starting at 1, since 0 is the picture). Record the output index of each cover.
  let attached_covers: Vec<usize> = kept
    .iter()
    .enumerate()
    .filter(|(_, (_, attached))| *attached)
    .map(|(output_position, _)| output_position + 1)
    .collect();
  // Secondary video is dropped from every input unless the layouts match and all of it is kept.
  // A mismatch is never treated as keeping everything, even though the kept list is empty.
  let keeps_all_secondary = layouts_match && keep_video_streams.len() == shared_secondary.len();
  let codec = copyable_audio_codec(file_format);
  let matches_profile = |stream: &MediaStream| {
    stream.codec == codec
      && profile.is_some_and(|p| {
        Some(p.sample_rate) == stream.sample_rate && Some(p.channels) == stream.channels
      })
  };
  // The ordered video, audio, subtitle and data streams (kind and codec) of an input. For `-c copy`
  // concatenation every input must have the same streams in the same order, because the concat
  // demuxer matches streams by their index. An input that differs must be converted. The merge
  // drops data streams (e.g. the chapter track FFmpeg writes into MP4 files, or `tmcd`). Data
  // streams after the last video, audio or subtitle stream move no other stream, so they are left
  // out, and inputs with and without chapters are still copied. A data stream between other
  // streams counts. Data streams of cropped inputs are always left out: the cropper writes only
  // video, audio and subtitles, and the data streams its muxer adds come last.
  let stream_layout = |streams: &[MediaStream], is_cropped: bool| -> Vec<(String, String)> {
    let is_media = |s: &MediaStream| matches!(s.kind.as_str(), "video" | "audio" | "subtitle");
    let media_end = streams
      .iter()
      .rposition(is_media)
      .map_or(0, |last| last + 1);
    streams[..media_end]
      .iter()
      .filter(|s| is_media(s) || (s.kind == "data" && !is_cropped))
      .map(|s| (s.kind.clone(), s.codec.clone()))
      .collect()
  };
  let reference_layout = probes
    .first()
    .zip(cropped.first())
    .map(|(streams, &is_cropped)| stream_layout(streams, is_cropped));
  // Per input: (needs conversion, silent audio needed).
  let decisions: Vec<(bool, bool)> = probes
    .iter()
    .zip(sizes)
    .zip(&audio_tracks)
    .zip(cropped)
    .map(|(((streams, size), own_audio_tracks), &is_cropped)| {
      let has_audio = streams.iter().any(|s| s.kind == "audio");
      let has_video = streams.iter().any(|s| s.kind == "video");
      // Other streams (e.g. attachments) cannot be copied into the output, so they force a
      // conversion. Data streams are handled by the layout check below.
      let has_extra = streams
        .iter()
        .any(|s| !matches!(s.kind.as_str(), "audio" | "video" | "subtitle" | "data"));
      let audio_fits = streams
        .iter()
        .filter(|s| s.kind == "audio")
        .all(matches_profile);
      let layout_differs = reference_layout.as_ref() != Some(&stream_layout(streams, is_cropped));
      let own_secondary = secondary_video(streams);
      // Frames of different sizes cannot be stream-copied together, so they are converted.
      let size_differs = target_size.is_some() && size.is_some() && *size != target_size;
      // Silent tracks fill the gap up to the target track count. Inputs with neither audio nor
      // video get none, because `-shortest` would end the output with them.
      let silent_audio =
        profile.is_some() && *own_audio_tracks < target_audio_tracks && (has_video || has_audio);
      (
        // Secondary video that is dropped must not stay in an input that is copied.
        has_extra
          || !audio_fits
          || layout_differs
          || size_differs
          || silent_audio
          || (!own_secondary.is_empty() && !keeps_all_secondary),
        silent_audio,
      )
    })
    .collect();
  // Converted inputs always get H.264 video, so copied inputs could have a different video
  // codec and break `-c copy`. If any input is converted, convert all of them.
  let convert_all = force_convert || decisions.iter().any(|(convert, _)| *convert);
  let actions = decisions
    .into_iter()
    .map(|(_, silent_audio)| {
      if convert_all {
        InputAction::Convert { silent_audio }
      } else {
        InputAction::Copy
      }
    })
    .collect();
  // One video codec for the whole merge. HEVC only when every input is HEVC and the OS has a
  // hardware HEVC encoder, so mixed inputs all become H.264 and the concat step sees one codec.
  let hevc = cfg!(target_os = "macos")
    && !probes.is_empty()
    && probes.iter().all(|streams| {
      streams
        .iter()
        .any(|s| s.kind == "video" && s.codec == "hevc")
    });
  MergePlan {
    profile,
    hevc,
    actions,
    video_size: sizes.iter().map(|size| size.and(target_size)).collect(),
    attached_covers,
    keep_video_streams,
    audio_tracks,
    target_audio_tracks,
  }
}

#[cfg(test)]
mod test_plan_merge {
  use super::{InputAction, MergePlan};
  use crate::commander::_cmd::{AudioProfile, MediaStream};

  /// Plans for an MP4 output, the common case. The inputs have no known video size.
  fn plan_merge(probes: &[Vec<MediaStream>], force_convert: bool) -> MergePlan {
    let sizes = vec![None; probes.len()];
    let cropped = vec![false; probes.len()];
    super::plan_merge(probes, &sizes, &cropped, "mp4", force_convert)
  }

  fn video() -> MediaStream {
    stream("video", "h264")
  }

  fn stream(kind: &str, codec: &str) -> MediaStream {
    MediaStream {
      kind: kind.into(),
      codec: codec.into(),
      sample_rate: None,
      channels: None,
      attached_pic: false,
    }
  }

  /// A cover image stored as a video stream (ffprobe's `attached_pic` disposition).
  fn attached_cover(codec: &str) -> MediaStream {
    MediaStream {
      attached_pic: true,
      ..stream("video", codec)
    }
  }

  fn audio(codec: &str, sample_rate: u32, channels: u32) -> MediaStream {
    MediaStream {
      kind: "audio".into(),
      codec: codec.into(),
      sample_rate: Some(sample_rate),
      channels: Some(channels),
      attached_pic: false,
    }
  }

  fn aac_stereo_48k() -> MediaStream {
    audio("aac", 48_000, 2)
  }

  const STEREO_48K: AudioProfile = AudioProfile {
    sample_rate: 48_000,
    channels: 2,
  };

  #[test]
  fn copies_inputs_that_already_match() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, false),
      MergePlan {
        profile: Some(STEREO_48K),
        hevc: false,
        actions: vec![InputAction::Copy, InputAction::Copy],
        video_size: vec![None, None],
        keep_video_streams: vec![],
        attached_covers: vec![],
        audio_tracks: vec![1, 1],
        target_audio_tracks: 1,
      }
    );
  }

  #[test]
  fn converts_all_inputs_when_one_needs_conversion() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), audio("pcm_alaw", 8_000, 1)],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        }
      ]
    );
  }

  #[test]
  fn converts_all_inputs_when_sample_rate_differs() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), audio("aac", 44_100, 2)],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        }
      ]
    );
  }

  #[test]
  fn copies_inputs_when_only_one_has_a_data_stream_at_the_end() {
    // A chapter track comes last, so it moves no other stream. The merge drops it.
    let probes = vec![
      vec![video(), aac_stereo_48k(), stream("data", "bin_data")],
      vec![video(), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![InputAction::Copy, InputAction::Copy]
    );
  }

  #[test]
  fn converts_all_inputs_when_a_data_stream_sits_between_other_streams() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), stream("data", "tmcd"), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        }
      ]
    );
  }

  #[test]
  fn copies_a_single_input_with_a_chapter_track() {
    // FFmpeg writes chapters into MP4 files as a text track, which ffprobe reports as `bin_data`.
    let probes = vec![vec![video(), aac_stereo_48k(), stream("data", "bin_data")]];
    assert_eq!(plan_merge(&probes, false).actions, vec![InputAction::Copy]);
  }

  #[test]
  fn copies_inputs_with_the_same_data_streams() {
    let probes = vec![
      vec![video(), aac_stereo_48k(), stream("data", "bin_data")],
      vec![video(), aac_stereo_48k(), stream("data", "bin_data")],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![InputAction::Copy, InputAction::Copy]
    );
  }

  #[test]
  fn copies_inputs_whose_data_streams_at_the_end_differ() {
    let probes = vec![
      vec![video(), aac_stereo_48k(), stream("data", "bin_data")],
      vec![video(), aac_stereo_48k(), stream("data", "tmcd")],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![InputAction::Copy, InputAction::Copy]
    );
  }

  #[test]
  fn converts_an_input_with_an_attachment() {
    let probes = vec![vec![video(), aac_stereo_48k(), stream("attachment", "ttf")]];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![InputAction::Convert {
        silent_audio: false
      }]
    );
  }

  #[test]
  fn adds_silence_to_video_input_without_audio() {
    let probes = vec![vec![video(), aac_stereo_48k()], vec![video()]];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert { silent_audio: true }
      ]
    );
  }

  #[test]
  fn does_not_add_silence_without_video() {
    let probes = vec![
      vec![stream("data", "tmcd")],
      vec![video(), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        }
      ]
    );
  }

  #[test]
  fn copies_everything_when_no_input_has_audio() {
    let probes = vec![vec![video()], vec![video()]];
    assert_eq!(
      plan_merge(&probes, false),
      MergePlan {
        profile: None,
        hevc: false,
        actions: vec![InputAction::Copy, InputAction::Copy],
        video_size: vec![None, None],
        keep_video_streams: vec![],
        attached_covers: vec![],
        audio_tracks: vec![0, 0],
        target_audio_tracks: 0,
      }
    );
  }

  fn hevc_video() -> MediaStream {
    stream("video", "hevc")
  }

  #[test]
  fn one_codec_for_mixed_hevc_and_h264_inputs() {
    // A mix must not split the merge: every input uses H.264 (never HEVC for only some inputs).
    let probes = vec![
      vec![hevc_video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    assert!(!plan_merge(&probes, false).hevc);
  }

  #[test]
  fn mixed_video_codecs_are_converted_not_copied() {
    // Matching AAC audio would normally allow a copy. The video codecs differ, so `-c copy`
    // concatenation would mix them. Both inputs must be converted.
    let probes = vec![
      vec![hevc_video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert!(!plan.hevc);
    assert_eq!(
      plan.actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
  }

  #[test]
  fn matching_secondary_video_streams_are_copied() {
    // Both inputs have the same video streams in the same order (H.264 then HEVC), so they can
    // be copied. Converting would drop the second video stream, since only the first is mapped.
    let probes = vec![
      vec![video(), hevc_video(), aac_stereo_48k()],
      vec![video(), hevc_video(), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![InputAction::Copy, InputAction::Copy]
    );
  }

  #[test]
  fn keeps_matching_secondary_video_streams_when_conversion_is_forced_by_audio() {
    // The second input's PCM audio forces a conversion. Both inputs share a `hevc` secondary video
    // stream, so it must be kept in the converted files instead of being dropped.
    let probes = vec![
      vec![video(), hevc_video(), aac_stereo_48k()],
      vec![video(), hevc_video(), audio("pcm_alaw", 8_000, 1)],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1]);
    assert!(plan
      .actions
      .iter()
      .all(|action| matches!(action, InputAction::Convert { .. })));
  }

  #[test]
  fn keeps_shared_vp9_secondary_stream_alongside_h264() {
    // Both inputs have a `vp9` secondary stream, which MP4 can hold. Audio differences force
    // conversion, so both kept streams (indices 1 and 2) must be listed.
    let probes = vec![
      vec![
        video(),
        stream("video", "h264"),
        stream("video", "vp9"),
        aac_stereo_48k(),
      ],
      vec![
        video(),
        stream("video", "h264"),
        stream("video", "vp9"),
        audio("pcm_alaw", 8_000, 1),
      ],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1, 2]);
  }

  #[test]
  fn keeps_attached_cover_and_ordinary_secondary_video_together() {
    // An attached cover (index 1) and an ordinary extra video stream (index 2) are both kept
    // when every input has the same two streams in the same order.
    let probes = vec![
      vec![
        video(),
        attached_cover("png"),
        stream("video", "h264"),
        aac_stereo_48k(),
      ],
      vec![
        video(),
        attached_cover("png"),
        stream("video", "h264"),
        audio("pcm_alaw", 8_000, 1),
      ],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1, 2]);
  }

  #[test]
  fn drops_cover_when_one_input_marks_the_same_codec_as_ordinary_video() {
    // Same codec, but only the first input's second stream is an attached picture. The layouts
    // differ, so neither is kept and both inputs are converted without it.
    let probes = vec![
      vec![video(), attached_cover("png"), aac_stereo_48k()],
      vec![video(), stream("video", "png"), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert!(plan.keep_video_streams.is_empty());
    assert_eq!(
      plan.actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
  }

  #[test]
  fn keeps_matching_mpeg2_secondary_video_without_conversion() {
    // MP4 holds MPEG-2 video (verified with ffmpeg copy). Matching MPEG-2 secondary streams in
    // two inputs must be kept without forcing a conversion.
    let probes = vec![
      vec![video(), stream("video", "mpeg2video"), aac_stereo_48k()],
      vec![video(), stream("video", "mpeg2video"), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1]);
    assert_eq!(plan.actions, vec![InputAction::Copy, InputAction::Copy]);
  }

  #[test]
  fn keeps_matching_bmp_attached_covers() {
    // BMP is kept when it is an attached cover, since MP4 holds BMP covers.
    let probes = vec![
      vec![video(), attached_cover("bmp"), aac_stereo_48k()],
      vec![video(), attached_cover("bmp"), audio("pcm_alaw", 8_000, 1)],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1]);
    assert_eq!(plan.attached_covers, vec![1]);
  }

  #[test]
  fn drops_ordinary_bmp_video_even_when_both_inputs_have_it() {
    // Ordinary BMP video is not an attached cover, so MP4 is not assumed to hold it.
    let probes = vec![
      vec![video(), stream("video", "bmp"), aac_stereo_48k()],
      vec![video(), stream("video", "bmp"), audio("pcm_alaw", 8_000, 1)],
    ];
    let plan = plan_merge(&probes, false);
    assert!(plan.keep_video_streams.is_empty());
  }

  #[test]
  fn records_the_output_index_of_a_cover_after_an_ordinary_stream() {
    // Both inputs have an ordinary H.264 stream at index 1 and an attached cover at index 2. The
    // cover's output index is 2, so the merge must flag output video 2, not index 1.
    let probes = vec![
      vec![
        video(),
        stream("video", "h264"),
        attached_cover("mjpeg"),
        aac_stereo_48k(),
      ],
      vec![
        video(),
        stream("video", "h264"),
        attached_cover("mjpeg"),
        audio("pcm_alaw", 8_000, 1),
      ],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1, 2]);
    assert_eq!(plan.attached_covers, vec![2]);
  }

  #[test]
  fn drops_secondary_video_streams_when_inputs_have_mismatched_layouts() {
    // The first input has an extra secondary stream the second does not. Neither is kept, so
    // the converted outputs have one layout.
    let probes = vec![
      vec![video(), hevc_video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert!(plan.keep_video_streams.is_empty());
    assert_eq!(
      plan.actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
  }

  #[test]
  fn keeps_covers_when_every_input_has_the_same_cover_codec() {
    let probes = vec![
      vec![video(), attached_cover("png"), aac_stereo_48k()],
      vec![video(), attached_cover("png"), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(plan.keep_video_streams, vec![1]);
    assert_eq!(plan.actions, vec![InputAction::Copy, InputAction::Copy]);
  }

  #[test]
  fn drops_covers_and_converts_when_only_one_input_has_a_cover() {
    let probes = vec![
      vec![video(), attached_cover("png"), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert!(plan.keep_video_streams.is_empty());
    assert_eq!(
      plan.actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
  }

  #[test]
  fn converted_inputs_drop_a_cover_codec_the_mp4_format_cannot_hold() {
    // The inputs share a `gif` cover, which MP4 cannot hold. The second input's PCM audio forces
    // a conversion, so the cover must not be copied into the converted files.
    let probes = vec![
      vec![video(), attached_cover("gif"), aac_stereo_48k()],
      vec![video(), attached_cover("gif"), audio("pcm_alaw", 8_000, 1)],
    ];
    let plan = plan_merge(&probes, false);
    assert!(plan.keep_video_streams.is_empty());
  }

  #[test]
  fn a_cropped_input_with_an_extra_stream_is_copied() {
    // The cropper writes only video, audio and subtitles, so the extra stream only appears in
    // the merge's own muxing. A cropped input is copied, so the merge does not convert it again.
    let probes = vec![
      vec![video(), aac_stereo_48k(), stream("data", "tmcd")],
      vec![video(), aac_stereo_48k()],
    ];
    let sizes = [None, None];
    let cropped = [true, false];
    let plan = super::plan_merge(&probes, &sizes, &cropped, "mp4", false);
    assert_eq!(plan.actions[0], InputAction::Copy);
  }

  #[test]
  fn an_uncropped_input_with_a_data_stream_between_other_streams_is_still_converted() {
    let probes = vec![
      vec![video(), stream("data", "tmcd"), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let sizes = [None, None];
    let cropped = [false, false];
    let plan = super::plan_merge(&probes, &sizes, &cropped, "mp4", false);
    assert_eq!(
      plan.actions[0],
      InputAction::Convert {
        silent_audio: false
      }
    );
  }

  #[test]
  fn copies_inputs_with_matching_subtitles() {
    // Subtitles are copied with the other streams, so matching ones do not force a conversion.
    let probes = vec![
      vec![video(), aac_stereo_48k(), stream("subtitle", "mov_text")],
      vec![video(), aac_stereo_48k(), stream("subtitle", "mov_text")],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![InputAction::Copy, InputAction::Copy]
    );
  }

  #[test]
  fn converts_when_audio_track_counts_differ() {
    // Both inputs have matching AAC audio, but the second has one track fewer. `-c copy`
    // concatenation would then mix up the audio streams, so both inputs must be converted, and
    // the second gets one silent track to reach two.
    let probes = vec![
      vec![video(), aac_stereo_48k(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let plan = plan_merge(&probes, false);
    assert_eq!(
      plan.actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert { silent_audio: true },
      ]
    );
    assert_eq!(plan.target_audio_tracks, 2);
  }

  #[test]
  fn converts_when_only_one_input_has_subtitles() {
    let probes = vec![
      vec![video(), aac_stereo_48k(), stream("subtitle", "mov_text")],
      vec![video(), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, false).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
  }

  #[test]
  fn all_hevc_inputs_share_one_hevc_codec() {
    let probes = vec![
      vec![hevc_video(), aac_stereo_48k()],
      vec![hevc_video(), aac_stereo_48k()],
    ];
    // Only on macOS, where the hardware HEVC encoder exists.
    assert_eq!(plan_merge(&probes, false).hevc, cfg!(target_os = "macos"));
  }

  #[test]
  fn force_convert_converts_every_input() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    assert_eq!(
      plan_merge(&probes, true).actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
  }

  #[test]
  fn most_common_size_picks_the_size_most_inputs_share() {
    let sizes = [Some((3840, 2160)), Some((3840, 1608)), Some((3840, 2160))];
    assert_eq!(super::most_common_size(&sizes), Some((3840, 2160)));
  }

  #[test]
  fn most_common_size_breaks_a_tie_with_the_first_size() {
    let sizes = [Some((3840, 1608)), Some((3840, 2160))];
    assert_eq!(super::most_common_size(&sizes), Some((3840, 1608)));
  }

  #[test]
  fn most_common_size_is_none_without_video() {
    assert_eq!(super::most_common_size(&[None, None]), None);
  }

  #[test]
  fn converts_and_scales_an_input_of_another_size() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let sizes = [Some((3840, 2160)), Some((3840, 1608))];
    let cropped = [false, false];
    let plan = super::plan_merge(&probes, &sizes, &cropped, "mp4", false);
    assert_eq!(
      plan.actions,
      vec![
        InputAction::Convert {
          silent_audio: false
        },
        InputAction::Convert {
          silent_audio: false
        },
      ]
    );
    assert_eq!(
      plan.video_size,
      vec![Some((3840, 2160)), Some((3840, 2160))]
    );
  }

  #[test]
  fn copies_inputs_of_the_same_size() {
    let probes = vec![
      vec![video(), aac_stereo_48k()],
      vec![video(), aac_stereo_48k()],
    ];
    let sizes = [Some((3840, 2160)), Some((3840, 2160))];
    let cropped = [false, false];
    let plan = super::plan_merge(&probes, &sizes, &cropped, "mp4", false);
    assert_eq!(plan.actions, vec![InputAction::Copy, InputAction::Copy]);
  }
}
