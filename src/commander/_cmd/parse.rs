//! Parsers for FFmpeg and ffprobe output. Pure logic, no IO.
use super::{InputChapter, MediaStream};
use std::collections::BTreeMap;

/// Reads ffprobe's `codec_name` output. ffprobe can print a trailing comma (e.g. "hevc,"), so
/// only the first field is the codec.
pub fn is_hevc_codec_output(text: &str) -> bool {
  text
    .trim()
    .split(',')
    .next()
    .is_some_and(|codec| codec == "hevc")
}

#[cfg(test)]
mod test_is_hevc_codec_output {
  use super::is_hevc_codec_output;

  #[test]
  fn accepts_plain_hevc() {
    assert!(is_hevc_codec_output("hevc\n"));
  }

  #[test]
  fn accepts_hevc_with_trailing_comma() {
    assert!(is_hevc_codec_output("hevc,\n"));
  }

  #[test]
  fn rejects_other_codecs() {
    assert!(!is_hevc_codec_output("h264,\n"));
    assert!(!is_hevc_codec_output(""));
  }
}

/// Reads ffprobe's bitrate output. ffprobe can print a trailing comma (e.g. "12345,"), so only
/// the first field is the bitrate. A zero or missing value is `None`.
pub fn parse_bit_rate(text: &str) -> Option<u64> {
  text
    .trim()
    .split(',')
    .next()
    .and_then(|field| field.parse::<u64>().ok())
    .filter(|bit_rate| *bit_rate > 0)
}

#[cfg(test)]
mod test_parse_bit_rate {
  use super::parse_bit_rate;

  #[test]
  fn reads_a_plain_bitrate() {
    assert_eq!(parse_bit_rate("12345\n"), Some(12345));
  }

  #[test]
  fn reads_a_bitrate_with_a_trailing_comma() {
    assert_eq!(parse_bit_rate("12345,\n"), Some(12345));
  }

  #[test]
  fn ignores_missing_or_zero_bitrate() {
    assert_eq!(parse_bit_rate(""), None);
    assert_eq!(parse_bit_rate("N/A\n"), None);
    assert_eq!(parse_bit_rate("0\n"), None);
  }
}

/// Reads the `out_time_us=` value from FFmpeg's `-progress` output, in microseconds.
/// Returns `None` for other lines and for `N/A` values.
pub fn parse_out_time_us(line: &str) -> Option<i64> {
  line
    .strip_prefix("out_time_us=")?
    .trim()
    .parse::<i64>()
    .ok()
}

/// Reads the `frame=` value from FFmpeg's `-progress` output, the number of video frames done.
/// Returns `None` for other lines and for values that are not numbers.
pub fn parse_frame(line: &str) -> Option<u64> {
  line.strip_prefix("frame=")?.trim().parse::<u64>().ok()
}

/// Parses ffprobe `-of flat` output, e.g. `streams.stream.1.codec_type="audio"`.
/// Fields are grouped by stream index. ffprobe leaves out fields a stream does not have.
pub fn parse_flat_streams(text: &str) -> Result<Vec<MediaStream>, String> {
  let mut streams: BTreeMap<usize, BTreeMap<&str, &str>> = BTreeMap::new();
  for line in text.lines() {
    let Some((key, value)) = line.split_once('=') else {
      continue;
    };
    // Keys look like `streams.stream.N.field`, or `streams.stream.N.disposition.flag` for the
    // disposition flags. The flag is stored under its own name, e.g. `attached_pic`.
    let parts: Vec<&str> = key.split('.').collect();
    let (index, field) = match parts.as_slice() {
      ["streams", "stream", index, field] => (index, *field),
      ["streams", "stream", index, "disposition", flag] => (index, *flag),
      _ => continue,
    };
    let Ok(index) = index.parse::<usize>() else {
      continue;
    };
    streams
      .entry(index)
      .or_default()
      .insert(field, value.trim_matches('"'));
  }
  streams.values().map(stream_from_fields).collect()
}

/// Reads the gain and the channel layout from the headers of Opus audio. `text` is the `-of flat`
/// output of ffprobe with a hex dump per audio stream, and the result has one entry for each. It is
/// `None` for the usual header of mono and stereo without a gain. Both fields are in the second line
/// of the dump. The first line (16 bytes) also differs between files, but does not change the sound.
pub fn parse_opus_headers(text: &str) -> Vec<Option<String>> {
  text
    .lines()
    .filter(|line| line.contains(".extradata="))
    .map(|line| {
      let (_, header) = line.split_once("00000010: ")?;
      (!header.starts_with("0000 00 ")).then(|| header.to_string())
    })
    .collect()
}

/// Builds one `MediaStream` from its ffprobe fields. Audio needs a sample rate and channels.
fn stream_from_fields(fields: &BTreeMap<&str, &str>) -> Result<MediaStream, String> {
  let kind = fields.get("codec_type").copied().unwrap_or("unknown");
  let codec = fields.get("codec_name").copied().unwrap_or("");
  let (sample_rate, channels) = if kind == "audio" {
    let sample_rate = fields
      .get("sample_rate")
      .and_then(|v| v.parse::<u32>().ok());
    let channels = fields.get("channels").and_then(|v| v.parse::<u32>().ok());
    match (sample_rate, channels) {
      (Some(rate), Some(count)) => (Some(rate), Some(count)),
      _ => {
        return Err(format!(
          "audio stream without sample rate or channels: {fields:?}"
        ))
      }
    }
  } else {
    (None, None)
  };
  let attached_pic = fields.get("attached_pic").copied() == Some("1");
  Ok(MediaStream {
    kind: kind.to_string(),
    codec: codec.to_string(),
    sample_rate,
    channels,
    attached_pic,
    // `N/A` for codecs without a bit depth, so it is not a number then.
    bits: fields
      .get("bits_per_raw_sample")
      .and_then(|v| v.parse::<u32>().ok()),
    header: fields.get("extradata_hash").map(|hash| hash.to_string()),
  })
}

/// Parses ffprobe `-of flat` chapter output, e.g. `chapters.chapter.0.start_time="1.000000"`
/// and `chapters.chapter.0.tags.title="Intro"`. Times are in seconds. A chapter without a start
/// or end time is skipped. A chapter without a title gets an empty one.
pub fn parse_flat_chapters(text: &str) -> Vec<InputChapter> {
  let mut chapters: BTreeMap<usize, BTreeMap<&str, String>> = BTreeMap::new();
  for line in text.lines() {
    let Some((key, value)) = line.split_once('=') else {
      continue;
    };
    let parts: Vec<&str> = key.split('.').collect();
    let (index, field) = match parts.as_slice() {
      ["chapters", "chapter", index, field] => (index, *field),
      // MKV files can name the tag `TITLE`.
      ["chapters", "chapter", index, "tags", tag] if tag.eq_ignore_ascii_case("title") => {
        (index, "title")
      }
      _ => continue,
    };
    let Ok(index) = index.parse::<usize>() else {
      continue;
    };
    chapters
      .entry(index)
      .or_default()
      .insert(field, unquote_flat_value(value));
  }
  chapters
    .values()
    .filter_map(|fields| {
      Some(InputChapter {
        start_seconds: fields.get("start_time")?.parse().ok()?,
        end_seconds: fields.get("end_time")?.parse().ok()?,
        title: fields.get("title").cloned().unwrap_or_default(),
      })
    })
    .collect()
}

/// Removes the quotes around a flat value and its backslash escapes (`\"`, `\\`, `\$`, ...).
/// `\n` and `\r` stand for line breaks.
fn unquote_flat_value(value: &str) -> String {
  let inner = value
    .strip_prefix('"')
    .and_then(|v| v.strip_suffix('"'))
    .unwrap_or(value);
  let mut text = String::with_capacity(inner.len());
  let mut chars = inner.chars();
  while let Some(c) = chars.next() {
    if c == '\\' {
      match chars.next() {
        Some('n') => text.push('\n'),
        Some('r') => text.push('\r'),
        Some(next) => text.push(next),
        None => {}
      }
    } else {
      text.push(c);
    }
  }
  text
}

#[cfg(test)]
mod test_parse_flat_chapters {
  use super::{parse_flat_chapters, InputChapter};

  #[test]
  fn parses_chapters_with_titles_in_index_order() {
    let text = "chapters.chapter.1.start_time=\"1.000000\"\n\
                chapters.chapter.1.end_time=\"3.000000\"\n\
                chapters.chapter.1.tags.title=\"Main\"\n\
                chapters.chapter.0.start_time=\"0.000000\"\n\
                chapters.chapter.0.end_time=\"1.000000\"\n\
                chapters.chapter.0.tags.title=\"Intro\"\n";
    assert_eq!(
      parse_flat_chapters(text),
      vec![
        InputChapter {
          start_seconds: 0.0,
          end_seconds: 1.0,
          title: "Intro".into(),
        },
        InputChapter {
          start_seconds: 1.0,
          end_seconds: 3.0,
          title: "Main".into(),
        },
      ]
    );
  }

  #[test]
  fn removes_the_escapes_of_ffprobe_from_titles() {
    let text = "chapters.chapter.0.start_time=\"0.000000\"\n\
                chapters.chapter.0.end_time=\"3.000000\"\n\
                chapters.chapter.0.tags.title=\"a\\\\b \\$x \\\"q\\\" #c;d\"\n";
    assert_eq!(parse_flat_chapters(text)[0].title, "a\\b $x \"q\" #c;d");
  }

  #[test]
  fn turns_escaped_line_breaks_into_real_ones() {
    let text = "chapters.chapter.0.start_time=\"0.000000\"\n\
                chapters.chapter.0.end_time=\"3.000000\"\n\
                chapters.chapter.0.tags.title=\"A\\nB \\\\n\"\n";
    assert_eq!(parse_flat_chapters(text)[0].title, "A\nB \\n");
  }

  #[test]
  fn reads_an_uppercase_title_tag() {
    let text = "chapters.chapter.0.start_time=\"0.000000\"\n\
                chapters.chapter.0.end_time=\"3.000000\"\n\
                chapters.chapter.0.tags.TITLE=\"Intro\"\n";
    assert_eq!(parse_flat_chapters(text)[0].title, "Intro");
  }

  #[test]
  fn gives_a_chapter_without_a_title_an_empty_one() {
    let text = "chapters.chapter.0.start_time=\"0.000000\"\n\
                chapters.chapter.0.end_time=\"2.500000\"\n";
    assert_eq!(
      parse_flat_chapters(text),
      vec![InputChapter {
        start_seconds: 0.0,
        end_seconds: 2.5,
        title: String::new(),
      }]
    );
  }

  #[test]
  fn returns_nothing_for_a_file_without_chapters() {
    assert!(parse_flat_chapters("").is_empty());
  }
}

#[cfg(test)]
mod test_parse_frame {
  use super::parse_frame;

  #[test]
  fn reads_the_frame_count_from_a_progress_line() {
    assert_eq!(parse_frame("frame=1957"), Some(1957));
  }

  #[test]
  fn ignores_other_progress_lines() {
    assert_eq!(parse_frame("out_time_us=230038666"), None);
    assert_eq!(parse_frame("frame=N/A"), None);
  }
}

#[cfg(test)]
mod test_parse_opus_headers {
  use super::parse_opus_headers;

  /// The output of ffprobe for one audio stream with these two lines of header bytes.
  fn dump(index: usize, line_1: &str, line_2: &str) -> String {
    format!(
      "streams.stream.{index}.extradata=\"\\n00000000: 4f70 7573 4865 6164 {line_1}  OpusHead........\\n\
       00000010: {line_2:<39}  ...\\n\"\n"
    )
  }

  #[test]
  fn ignores_headers_that_do_not_change_the_sound() {
    // Another number of skipped samples and another sample rate of the original.
    let text =
      dump(0, "0102 3801 80bb 0000", "0000 00") + &dump(1, "0102 000f 44ac 0000", "0000 00");
    assert_eq!(parse_opus_headers(&text), [None, None]);
  }

  #[test]
  fn reads_the_gain() {
    let line_1 = "0102 3801 80bb 0000";
    let text =
      dump(0, line_1, "0000 00") + &dump(1, line_1, "0006 00") + &dump(2, line_1, "00fa 00");
    let headers = parse_opus_headers(&text);
    assert_eq!(headers[0], None);
    assert!(headers[1].is_some() && headers[2].is_some());
    assert_ne!(headers[1], headers[2]);
  }

  #[test]
  fn reads_the_channel_layout_of_surround_sound() {
    let text = dump(0, "0106 3801 80bb 0000", "0000 0104 0200 0401 0203 05");
    assert!(parse_opus_headers(&text)[0].is_some());
  }

  #[test]
  fn returns_nothing_for_audio_without_an_opus_header() {
    let text = "streams.stream.0.extradata=\"\\n\"\n".to_string()
      + &dump(1, "0102 3801 80bb 0000", "0006 00");
    let headers = parse_opus_headers(&text);
    assert_eq!(headers[0], None);
    assert!(headers[1].is_some());
  }
}

#[cfg(test)]
mod test_parse_flat_streams {
  use super::{parse_flat_streams, MediaStream};

  #[test]
  fn parses_audio_and_video_streams_in_index_order() {
    let text = "streams.stream.0.codec_name=\"h264\"\n\
                streams.stream.0.codec_type=\"video\"\n\
                streams.stream.1.codec_name=\"aac\"\n\
                streams.stream.1.codec_type=\"audio\"\n\
                streams.stream.1.sample_rate=\"44100\"\n\
                streams.stream.1.channels=1\n";
    assert_eq!(
      parse_flat_streams(text),
      Ok(vec![
        MediaStream {
          kind: "video".into(),
          codec: "h264".into(),
          ..Default::default()
        },
        MediaStream {
          kind: "audio".into(),
          codec: "aac".into(),
          sample_rate: Some(44100),
          channels: Some(1),
          ..Default::default()
        },
      ])
    );
  }

  #[test]
  fn reads_the_attached_picture_disposition() {
    let text = "streams.stream.0.codec_name=\"h264\"\n\
                streams.stream.0.codec_type=\"video\"\n\
                streams.stream.0.disposition.attached_pic=0\n\
                streams.stream.1.codec_name=\"mjpeg\"\n\
                streams.stream.1.codec_type=\"video\"\n\
                streams.stream.1.disposition.attached_pic=1\n";
    let streams = parse_flat_streams(text).unwrap();
    assert!(!streams[0].attached_pic);
    assert!(streams[1].attached_pic);
  }

  #[test]
  fn reads_the_bit_depth_and_the_header_hash() {
    let text = "streams.stream.0.codec_name=\"flac\"\n\
                streams.stream.0.codec_type=\"audio\"\n\
                streams.stream.0.sample_rate=\"48000\"\n\
                streams.stream.0.channels=2\n\
                streams.stream.0.bits_per_raw_sample=\"24\"\n\
                streams.stream.0.extradata_hash=\"MD5:11b30828\"\n";
    let streams = parse_flat_streams(text).unwrap();
    assert_eq!(streams[0].bits, Some(24));
    assert_eq!(streams[0].header.as_deref(), Some("MD5:11b30828"));
  }

  #[test]
  fn reads_no_bit_depth_from_a_lossy_codec() {
    let text = "streams.stream.0.codec_name=\"mp3\"\n\
                streams.stream.0.codec_type=\"audio\"\n\
                streams.stream.0.sample_rate=\"48000\"\n\
                streams.stream.0.channels=2\n\
                streams.stream.0.bits_per_raw_sample=\"N/A\"\n";
    let streams = parse_flat_streams(text).unwrap();
    assert_eq!((streams[0].bits, streams[0].header.as_ref()), (None, None));
  }

  #[test]
  fn parses_data_stream_without_audio_fields() {
    let text = "streams.stream.0.codec_name=\"tmcd\"\nstreams.stream.0.codec_type=\"data\"\n";
    let streams = parse_flat_streams(text).unwrap();
    assert_eq!(streams[0].codec, "tmcd");
    assert_eq!((streams[0].sample_rate, streams[0].channels), (None, None));
  }

  #[test]
  fn rejects_audio_stream_without_numbers() {
    let text = "streams.stream.0.codec_name=\"aac\"\nstreams.stream.0.codec_type=\"audio\"\n";
    assert!(parse_flat_streams(text).is_err());
  }
}

#[cfg(test)]
mod tests {
  use super::parse_out_time_us;

  #[test]
  fn parses_out_time_us_line() {
    assert_eq!(parse_out_time_us("out_time_us=1500000"), Some(1_500_000));
  }

  #[test]
  fn ignores_other_progress_lines() {
    assert_eq!(parse_out_time_us("out_time=00:00:01.500000"), None);
    assert_eq!(parse_out_time_us("out_time_us=N/A"), None);
    assert_eq!(parse_out_time_us("progress=continue"), None);
  }
}
