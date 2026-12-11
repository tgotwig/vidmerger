//! Chapter titles and boundaries, from the input file names and durations.

/// Returns the `(start_ms, end_ms)` of each chapter, given each clip's duration in seconds.
/// The running total is kept unrounded and rounded once per boundary, so the error
/// does not grow with the number of clips.
pub fn chapter_bounds_ms(durations: &[f64]) -> Vec<(i64, i64)> {
  let mut elapsed_seconds: f64 = 0.0;
  durations
    .iter()
    .map(|duration| {
      let start_ms = (elapsed_seconds * 1000.0).round() as i64;
      elapsed_seconds += duration;
      let end_ms = (elapsed_seconds * 1000.0).round() as i64;
      (start_ms, end_ms)
    })
    .collect()
}

/// Returns the chapter title from a file name: the text after the first `-`, up to the extension.
/// Returns an empty string when the name has no `-`. If the extension is missing, the rest of
/// the name is returned.
pub fn extract_title(path: &str, file_format: &str) -> String {
  let file_name = path.split('/').next_back().unwrap_or("");
  let mut parts = file_name.splitn(2, '-');
  parts.next(); // Skip the part before the first '-'
  let content_with_extension = parts.next().unwrap_or("").trim();

  let format_str = format!(".{file_format}");
  content_with_extension
    .split(&format_str)
    .next()
    .unwrap_or("")
    .trim()
    .to_string()
}

#[cfg(test)]
mod test_chapter_bounds_ms {
  use super::chapter_bounds_ms;

  #[test]
  fn test_chapter_bounds_with_fractional_durations() {
    let durations = [1.40, 2.64, 1.96, 3.32];
    assert_eq!(
      chapter_bounds_ms(&durations),
      vec![(0, 1400), (1400, 4040), (4040, 6000), (6000, 9320)]
    );
  }

  #[test]
  fn test_chapter_bounds_do_not_drift_over_many_clips() {
    let durations = [1.0003; 100];
    let bounds = chapter_bounds_ms(&durations);
    assert_eq!(bounds.last(), Some(&(99_030, 100_030)));
  }

  #[test]
  fn test_chapter_bounds_empty() {
    assert!(chapter_bounds_ms(&[]).is_empty());
  }
}

#[cfg(test)]
mod test_extract_title {
  use super::extract_title;

  #[test]
  fn test_extract_title() {
    let path = "path/to/video-Title of Video.mp4";
    assert_eq!(extract_title(path, "mp4"), "Title of Video");
  }

  #[test]
  fn test_extract_title_with_dot() {
    let path = "path/to/video-[1.0] Title of Video.mp4";
    assert_eq!(extract_title(path, "mp4"), "[1.0] Title of Video");
  }

  #[test]
  fn test_extract_title_with_no_dash() {
    let path = "path/to/videoTitle of Video.mp4";
    assert_eq!(extract_title(path, "mp4"), "");
  }

  #[test]
  fn test_extract_title_with_no_extension() {
    let path = "path/to/video-Title of Video";
    assert_eq!(extract_title(path, "mp4"), "Title of Video");
  }

  #[test]
  fn test_extract_title_with_multiple_dashes() {
    let path = "path/to/video-Title-of-Video.mp4";
    assert_eq!(extract_title(path, "mp4"), "Title-of-Video");
  }

  #[test]
  fn test_extract_title_with_empty_path() {
    let path = "";
    assert_eq!(extract_title(path, "mp4"), "");
  }

  // FAIL
  #[test]
  fn test_extract_title_with_only_dashes() {
    let path = "---";
    assert_eq!(extract_title(path, "mp4"), "--");
  }

  #[test]
  fn test_extract_title_with_special_characters() {
    let path = "path/to/video-Title_@_of_Video.mp4";
    assert_eq!(extract_title(path, "mp4"), "Title_@_of_Video");
  }

  #[test]
  fn test_extract_title_with_different_format() {
    let path = "path/to/video-Title of Video.avi";
    assert_eq!(extract_title(path, "mp4"), "Title of Video.avi");
  }

  #[test]
  fn test_extract_title_with_nested_path() {
    let path = "path/to/some/other/folder/video-Title.mp4";
    assert_eq!(extract_title(path, "mp4"), "Title");
  }
}
