//! The crop math: reading `cropdetect` and ffprobe output and deciding on one crop value.
//! Pure logic, no IO.

/// True only when there is at least one reading and every reading is the full frame. An empty
/// list is not evidence of "no bars", so it returns false and the full check still runs.
pub fn all_full_frame(crops: &[String], width: u32, height: u32) -> bool {
  !crops.is_empty() && crops.iter().all(|crop| is_full_frame(crop, width, height))
}

/// True when there is at least one quick seek and every seek is clean (see `all_full_frame`).
/// A seek with no readings proves nothing, so one empty seek keeps the file for the full check.
pub fn quick_check_is_clean(seeks: &[Vec<String>], width: u32, height: u32) -> bool {
  !seeks.is_empty()
    && seeks
      .iter()
      .all(|readings| all_full_frame(readings, width, height))
}

/// True when `crop` (`w:h:x:y`) is the whole frame, allowing one pixel of rounding per side.
/// `cropdetect` rounds to even sizes, so a bar-free 321x181 frame can report 320:180:0:0.
pub fn is_full_frame(crop: &str, width: u32, height: u32) -> bool {
  let parts: Vec<i64> = crop.split(':').filter_map(|p| p.parse().ok()).collect();
  if parts.len() != 4 {
    return false;
  }
  let (w, h, x, y) = (parts[0], parts[1], parts[2], parts[3]);
  let (width, height) = (i64::from(width), i64::from(height));
  (width - w) <= 1 && (height - h) <= 1 && x <= 1 && y <= 1
}

/// Reads ffprobe's csv output: `width,height[,rotation]`. Rotation is only printed for rotated
/// streams, which leaves a trailing comma (e.g. "320,180,-90"). Empty fields are skipped.
pub fn parse_frame_size(text: &str) -> Option<(u32, u32)> {
  let mut fields = text.trim().split(',').filter(|field| !field.is_empty());
  let width: u32 = fields.next()?.parse().ok()?;
  let height: u32 = fields.next()?.parse().ok()?;
  let quarter_turn = fields
    .next()
    .and_then(|angle| angle.parse::<f64>().ok())
    .is_some_and(|angle| (angle.abs() % 180.0 - 90.0).abs() < 1.0);
  Some(if quarter_turn {
    (height, width)
  } else {
    (width, height)
  })
}

/// Number of frames to sample across the whole clip. Sampling the full length means a black
/// opening (or any black section) cannot hide the bars.
pub const SAMPLES_PER_CLIP: f64 = 66.0;

/// Number of seek points in the quick check that decides whether a file can be skipped.
pub const PRE_CHECK_POINTS: u32 = 5;

/// Returns `SAMPLES_PER_CLIP` evenly spaced times (in seconds) across `duration_seconds`.
/// Each time is a seek point, so FFmpeg jumps there instead of decoding the whole file.
pub fn seek_times(duration_seconds: f64) -> Vec<f64> {
  seek_times_for(duration_seconds, SAMPLES_PER_CLIP as u32)
}

/// Returns `points` evenly spaced times (in seconds) across `duration_seconds`.
pub fn seek_times_for(duration_seconds: f64, points: u32) -> Vec<f64> {
  (0..points)
    .map(|index| duration_seconds * (f64::from(index) + 0.5) / f64::from(points))
    .collect()
}

/// True for a `w:h:x:y` value with a positive width and height. Black frames can make
/// `cropdetect` report negative sizes (e.g. `-318:-238:320:240`), which FFmpeg cannot crop with.
pub fn is_valid_crop(value: &str) -> bool {
  let parts: Vec<i64> = value.split(':').filter_map(|p| p.parse().ok()).collect();
  parts.len() == 4 && parts[0] > 0 && parts[1] > 0 && parts[2] >= 0 && parts[3] >= 0
}

/// Returns every `w:h:x:y` value from FFmpeg's `cropdetect` log lines, in order.
pub fn parse_crop_values(log: &str) -> Vec<String> {
  log
    .split("crop=")
    .skip(1)
    .filter_map(|rest| rest.split_whitespace().next())
    .filter(|value| is_valid_crop(value))
    .map(String::from)
    .collect()
}

/// Share of sampled frames that must agree on the same bars before the video is cropped.
/// Most of a film can be letterboxed while a few scenes are full frame, so requiring every frame
/// to agree would skip the whole film. The few full-frame scenes are the minority and are not
/// the majority value, so they are not what decides the crop.
pub const MIN_AGREEING_SHARE: f64 = 0.5;

/// How far (as a share of the frame width or height) an edge of a reading may be from the chosen
/// crop and still agree with it. `cropdetect` reads the same bars a few pixels apart from scene to
/// scene, e.g. `3840:1648:0:256` and `3840:1644:0:258` in a 4K film, because dark picture edges look
/// like bars. 1% is about 22 px of a 2160 px height.
pub const EDGE_TOLERANCE_SHARE: f64 = 0.01;

/// The `(left, top, right, bottom)` edges of a `w:h:x:y` crop value.
fn crop_edges(value: &str) -> Option<(i64, i64, i64, i64)> {
  let parts: Vec<i64> = value.split(':').filter_map(|p| p.parse().ok()).collect();
  let [w, h, x, y] = parts[..] else {
    return None;
  };
  Some((x, y, x + w, y + h))
}

/// True when every edge of `a` is within the tolerance of the same edge of `b`.
fn crops_agree(a: &str, b: &str, width: u32, height: u32) -> bool {
  let (Some(a), Some(b)) = (crop_edges(a), crop_edges(b)) else {
    return false;
  };
  let horizontal = (f64::from(width) * EDGE_TOLERANCE_SHARE) as i64;
  let vertical = (f64::from(height) * EDGE_TOLERANCE_SHARE) as i64;
  (a.0 - b.0).abs() <= horizontal
    && (a.1 - b.1).abs() <= vertical
    && (a.2 - b.2).abs() <= horizontal
    && (a.3 - b.3).abs() <= vertical
}

/// Returns the most common crop value of a `width` x `height` video, when at least
/// `MIN_AGREEING_SHARE` of the sampled frames agree with it. A frame agrees when each of its edges
/// is within `EDGE_TOLERANCE_SHARE` of the frame size. Returns `None` when no value is that common
/// (e.g. a clip with an even mix of framings), or when another framing has as many agreeing frames.
pub fn majority_crop(values: &[String], width: u32, height: u32) -> Option<String> {
  if values.is_empty() {
    return None;
  }
  let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
  for value in values {
    *counts.entry(value.as_str()).or_default() += 1;
  }
  let top_count = counts.values().copied().max()?;
  // A tie between two different framings is not a majority, so no crop is chosen. A tie between
  // two readings of the same bars (a few pixels apart) is fine: the first one is taken.
  let leaders: Vec<&str> = counts
    .iter()
    .filter(|(_, count)| **count == top_count)
    .map(|(crop, _)| *crop)
    .collect();
  let crop = leaders[0];
  if leaders
    .iter()
    .any(|other| !crops_agree(crop, other, width, height))
  {
    return None;
  }
  let support = |candidate: &str| {
    values
      .iter()
      .filter(|value| crops_agree(candidate, value, width, height))
      .count()
  };
  let agreeing = support(crop);
  // Another framing that as many readings agree with is a tie too (e.g. bars read a few pixels
  // apart against full-frame readings a few pixels apart), so no crop is chosen.
  if counts
    .keys()
    .any(|other| !crops_agree(crop, other, width, height) && support(other) >= agreeing)
  {
    return None;
  }
  let share = agreeing as f64 / values.len() as f64;
  (share >= MIN_AGREEING_SHARE).then(|| crop.to_string())
}

#[cfg(test)]
mod test_all_full_frame {
  use super::all_full_frame;

  #[test]
  fn empty_readings_do_not_count_as_no_bars() {
    assert!(!all_full_frame(&[], 320, 240));
  }

  #[test]
  fn every_full_frame_reading_skips_the_file() {
    let readings = vec!["320:240:0:0".to_string(); 5];
    assert!(all_full_frame(&readings, 320, 240));
  }

  #[test]
  fn one_bar_reading_keeps_the_file_for_the_full_check() {
    let readings = vec!["320:240:0:0".to_string(), "320:180:0:30".to_string()];
    assert!(!all_full_frame(&readings, 320, 240));
  }
}

#[cfg(test)]
mod test_quick_check_is_clean {
  use super::quick_check_is_clean;

  #[test]
  fn a_seek_without_readings_keeps_the_file_for_the_full_check() {
    let seeks = vec![vec!["320:240:0:0".to_string()], vec![]];
    assert!(!quick_check_is_clean(&seeks, 320, 240));
  }

  #[test]
  fn every_seek_full_frame_skips_the_file() {
    let seeks = vec![
      vec!["320:240:0:0".to_string()],
      vec!["320:240:0:0".to_string()],
    ];
    assert!(quick_check_is_clean(&seeks, 320, 240));
  }
}

#[cfg(test)]
mod test_is_full_frame {
  use super::is_full_frame;

  #[test]
  fn rounding_to_even_size_is_full_frame() {
    // A bar-free 321x181 frame can be reported as 320:180:0:0.
    assert!(is_full_frame("320:180:0:0", 321, 181));
  }

  #[test]
  fn exact_full_frame_is_full_frame() {
    assert!(is_full_frame("320:240:0:0", 320, 240));
  }

  #[test]
  fn real_bars_are_not_full_frame() {
    assert!(!is_full_frame("320:180:0:30", 320, 240));
  }

  #[test]
  fn garbage_is_not_full_frame() {
    assert!(!is_full_frame("not-a-crop", 320, 240));
  }
}

#[cfg(test)]
mod test_frame_size_fields {
  use super::parse_frame_size;

  #[test]
  fn reads_plain_size() {
    assert_eq!(parse_frame_size("320,240\n"), Some((320, 240)));
  }

  #[test]
  fn reads_size_with_trailing_comma_from_rotation() {
    assert_eq!(parse_frame_size("320,180,\n"), Some((320, 180)));
  }

  #[test]
  fn swaps_size_for_a_quarter_turn() {
    assert_eq!(parse_frame_size("320,180,-90\n"), Some((180, 320)));
    assert_eq!(parse_frame_size("320,180,90\n"), Some((180, 320)));
  }

  #[test]
  fn keeps_size_for_a_half_turn() {
    assert_eq!(parse_frame_size("320,180,180\n"), Some((320, 180)));
  }
}

#[cfg(test)]
mod test_parse_crop_values {
  use super::{is_valid_crop, parse_crop_values, seek_times};

  #[test]
  fn ignores_negative_sizes_from_black_frames() {
    let log = "crop=-318:-238:320:240 pts:0\ncrop=320:180:0:30 pts:1";
    assert_eq!(parse_crop_values(log), vec!["320:180:0:30"]);
  }

  #[test]
  fn valid_crop_needs_positive_width_and_height() {
    assert!(is_valid_crop("320:180:0:30"));
    assert!(!is_valid_crop("-318:-238:320:240"));
    assert!(!is_valid_crop("0:180:0:0"));
  }

  #[test]
  fn seek_times_are_spread_across_the_whole_clip() {
    let times = seek_times(100.0);
    assert_eq!(times.len(), 66);
    assert!(
      times.first().unwrap() < &1.0,
      "first sample is near the start"
    );
    assert!(times.last().unwrap() > &99.0, "last sample is near the end");
  }

  #[test]
  fn seek_times_stay_inside_the_clip() {
    assert!(seek_times(8552.32).iter().all(|t| *t > 0.0 && *t < 8552.32));
  }

  #[test]
  fn reads_every_crop_line() {
    let log = "[Parsed_cropdetect_1 @ 0x1] x1:0 x2:1919 y1:0 y2:695 w:1920 h:696 x:0 y:0 pts:0 t:0.0 crop=1920:696:0:0\n\
               [Parsed_cropdetect_1 @ 0x1] crop=1920:688:0:16 pts:1 t:1.0";
    assert_eq!(
      parse_crop_values(log),
      vec!["1920:696:0:0", "1920:688:0:16"]
    );
  }

  #[test]
  fn ignores_log_without_crop() {
    assert!(parse_crop_values("frame=  10 fps=0.0 size=N/A").is_empty());
  }
}

#[cfg(test)]
mod test_majority_crop {
  use super::majority_crop;

  /// The frame size of the 4K films the readings below come from.
  const W: u32 = 3840;
  const H: u32 = 2160;

  #[test]
  fn returns_the_crop_when_every_frame_agrees() {
    let values: Vec<String> = ["320:180:0:30", "320:180:0:30"].map(String::from).to_vec();
    assert_eq!(
      majority_crop(&values, 320, 240),
      Some("320:180:0:30".to_string())
    );
  }

  #[test]
  fn letterboxed_film_with_a_few_full_frame_scenes_is_cropped() {
    // 9 letterboxed samples and 1 full-frame sample: 90% agree, so the bars are cropped.
    let mut values: Vec<String> = vec!["3840:1608:0:276".to_string(); 9];
    values.push("3840:2160:0:0".to_string());
    assert_eq!(
      majority_crop(&values, W, H),
      Some("3840:1608:0:276".to_string())
    );
  }

  #[test]
  fn a_letterboxed_film_with_many_offset_frames_is_still_cropped() {
    // Measured on a 2h22m film: 136 of 198 readings were the letterbox (about 69%).
    let mut values: Vec<String> = vec!["3840:1608:0:276".to_string(); 136];
    values.extend(vec!["3828:1608:12:276".to_string(); 62]);
    assert_eq!(
      majority_crop(&values, W, H),
      Some("3840:1608:0:276".to_string())
    );
  }

  #[test]
  fn a_film_with_bars_in_only_58_percent_of_readings_is_cropped() {
    // Measured on a 2h24m film: 114 of 198 readings were the letterbox (about 58%).
    let mut values: Vec<String> = vec!["3840:1608:0:276".to_string(); 114];
    values.extend(vec!["3418:1608:0:276".to_string(); 84]);
    assert_eq!(
      majority_crop(&values, W, H),
      Some("3840:1608:0:276".to_string())
    );
  }

  #[test]
  fn an_exact_tie_between_two_crops_is_not_cropped() {
    // Both crops appear 50 times, so neither is the agreed crop.
    let mut values: Vec<String> = vec!["3840:1608:0:276".to_string(); 50];
    values.extend(vec!["3418:1608:0:276".to_string(); 50]);
    assert_eq!(majority_crop(&values, W, H), None);
  }

  #[test]
  fn an_even_three_way_mix_is_not_cropped() {
    let values: Vec<String> = ["320:180:0:30", "320:240:0:0", "300:180:10:30"]
      .map(String::from)
      .to_vec();
    assert_eq!(majority_crop(&values, 320, 240), None);
  }

  #[test]
  fn bars_read_a_few_pixels_apart_are_cropped() {
    // Measured on a 2h9m 4K video: the most common reading is only 45 of 192 (23%), but 136
    // readings are within 1% of it, so the bars are cropped.
    let mut values = Vec::new();
    for (crop, count) in [
      ("3840:1648:0:256", 45),
      ("3840:1646:0:256", 23),
      ("3840:1646:0:258", 17),
      ("3840:1644:0:258", 15),
      ("3840:1642:0:256", 12),
      ("3840:1636:0:262", 6),
      ("3840:1616:0:280", 6),
      ("3840:1612:0:280", 6),
      ("3840:1672:0:244", 3),
      ("3840:1650:0:256", 3),
      ("3840:1620:0:278", 3),
      ("3832:1648:8:256", 3),
      ("3812:1646:0:258", 3),
      ("3812:1644:28:258", 3),
      ("3634:1646:206:256", 3),
      ("3618:1646:0:256", 3),
      ("3510:1646:0:256", 3),
      ("3214:1646:26:258", 3),
      ("3152:1646:688:258", 3),
    ] {
      values.extend(vec![crop.to_string(); count]);
    }
    assert_eq!(
      majority_crop(&values, W, H),
      Some("3840:1648:0:256".to_string())
    );
  }

  #[test]
  fn a_tie_between_two_readings_of_the_same_bars_is_cropped() {
    let mut values: Vec<String> = vec!["3840:1648:0:256".to_string(); 50];
    values.extend(vec!["3840:1646:0:256".to_string(); 50]);
    assert!(majority_crop(&values, W, H).is_some());
  }

  #[test]
  fn a_tie_between_bars_and_full_frame_read_a_few_pixels_apart_is_not_cropped() {
    // The bars have 52 + 14 = 66 agreeing readings, and the full frame 40 + 26 = 66 too.
    let mut values = Vec::new();
    for (crop, count) in [
      ("3840:1648:0:256", 52),
      ("3840:1646:0:258", 14),
      ("3840:2160:0:0", 40),
      ("3838:2160:2:0", 26),
    ] {
      values.extend(vec![crop.to_string(); count]);
    }
    assert_eq!(majority_crop(&values, W, H), None);
  }

  #[test]
  fn readings_farther_apart_than_the_tolerance_do_not_agree() {
    // 30 px is more than 1% of 2160 px, so these are two framings and neither is the majority.
    let mut values: Vec<String> = vec!["3840:1600:0:280".to_string(); 40];
    values.extend(vec!["3840:1660:0:250".to_string(); 30]);
    values.extend(vec!["3840:2160:0:0".to_string(); 30]);
    assert_eq!(majority_crop(&values, W, H), None);
  }

  #[test]
  fn returns_none_for_no_values() {
    assert_eq!(majority_crop(&[], W, H), None);
  }
}
