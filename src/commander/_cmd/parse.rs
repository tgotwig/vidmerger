//! Parsers for FFmpeg and ffprobe output. Pure logic, no IO.
use super::MediaStream;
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
  })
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
          sample_rate: None,
          channels: None,
          attached_pic: false,
        },
        MediaStream {
          kind: "audio".into(),
          codec: "aac".into(),
          sample_rate: Some(44100),
          channels: Some(1),
          attached_pic: false,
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
