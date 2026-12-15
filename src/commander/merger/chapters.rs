//! Chapter titles and boundaries, from the input file names, durations and own chapters.
use crate::commander::_cmd::InputChapter;

/// One chapter of the merged output. Times are in milliseconds from the start of the output.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Chapter {
  pub start_ms: i64,
  pub end_ms: i64,
  pub title: String,
}

/// Returns the chapters of the merged output. Every input gets one chapter with its
/// `file_titles` entry, from its start to its end. An input's own chapters are kept as they are,
/// moved to where the input starts in the output, so two chapters can start at the same time.
/// They are cut at the end of the input, and chapters that start after it are dropped.
pub fn plan_chapters(
  file_titles: &[String],
  durations: &[f64],
  input_chapters: &[Vec<InputChapter>],
) -> Vec<Chapter> {
  let bounds = chapter_bounds_ms(durations);
  let mut chapters = Vec::new();
  for (index, (input_start_ms, input_end_ms)) in bounds.into_iter().enumerate() {
    chapters.push(Chapter {
      start_ms: input_start_ms,
      end_ms: input_end_ms,
      title: file_titles[index].clone(),
    });
    let mut own: Vec<Chapter> = input_chapters
      .get(index)
      .map(|list| list.as_slice())
      .unwrap_or_default()
      .iter()
      .map(|chapter| {
        let shift = |seconds: f64| input_start_ms + (seconds * 1000.0).round() as i64;
        Chapter {
          start_ms: shift(chapter.start_seconds).max(input_start_ms),
          end_ms: shift(chapter.end_seconds).min(input_end_ms),
          title: chapter.title.clone(),
        }
      })
      .filter(|chapter| chapter.start_ms < input_end_ms)
      .collect();
    own.sort_by_key(|chapter| chapter.start_ms);
    chapters.extend(own);
  }
  chapters
}

/// True when the output format keeps each chapter's end time, so chapters can overlap. Only
/// Matroska does. MP4 and MOV store only start times, and FFmpeg writes a broken chapter track
/// for overlapping chapters when the file also has a cover image.
pub fn keeps_chapter_ends(file_format: &str) -> bool {
  matches!(file_format, "mkv" | "mka" | "webm")
}

/// Sorts the chapters by start time and lets each one end where the next one starts. The last
/// one keeps its end. Chapters with the same start stay in their order.
pub fn end_at_next_start(mut chapters: Vec<Chapter>) -> Vec<Chapter> {
  chapters.sort_by_key(|chapter| chapter.start_ms);
  let starts: Vec<i64> = chapters.iter().map(|chapter| chapter.start_ms).collect();
  for (position, chapter) in chapters.iter_mut().enumerate() {
    if let Some(next_start) = starts.get(position + 1) {
      chapter.end_ms = *next_start;
    }
  }
  chapters
}

/// Returns the FFmpeg metadata file (FFMETADATA1) that holds `chapters`.
pub fn ffmetadata(chapters: &[Chapter]) -> String {
  let mut text = String::from(";FFMETADATA1\n");
  for chapter in chapters {
    text.push_str(&format!(
      "\n[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n",
      chapter.start_ms,
      chapter.end_ms,
      escape_ffmetadata(&chapter.title)
    ));
  }
  text
}

/// Escapes the characters that have a meaning in an FFmetadata file: `=`, `;`, `#`, `\`
/// and line breaks. A `\r\n` or a lone `\r` is written as one `\n`. FFmpeg reads an escaped
/// `\` at the end of a line as a line break, so a title that ends with `\` gets a space after it.
fn escape_ffmetadata(value: &str) -> String {
  let value = value.replace("\r\n", "\n").replace('\r', "\n");
  let mut text = String::with_capacity(value.len());
  for c in value.chars() {
    if matches!(c, '=' | ';' | '#' | '\\' | '\n') {
      text.push('\\');
    }
    text.push(c);
  }
  if text.ends_with('\\') {
    text.push(' ');
  }
  text
}

/// Returns the `(start_ms, end_ms)` of each chapter, given each clip's duration in seconds.
/// The running total is kept unrounded and rounded once per boundary, so the error
/// does not grow with the number of clips.
fn chapter_bounds_ms(durations: &[f64]) -> Vec<(i64, i64)> {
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
  // `file_name` knows the separators of the system, e.g. `\` and `/` on Windows.
  let file_name = std::path::Path::new(path)
    .file_name()
    .and_then(|name| name.to_str())
    .unwrap_or("");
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
mod test_plan_chapters {
  use super::{plan_chapters, Chapter, InputChapter};

  fn titles(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
  }

  fn own(start_seconds: f64, end_seconds: f64, title: &str) -> InputChapter {
    InputChapter {
      start_seconds,
      end_seconds,
      title: title.into(),
    }
  }

  fn chapter(start_ms: i64, end_ms: i64, title: &str) -> Chapter {
    Chapter {
      start_ms,
      end_ms,
      title: title.into(),
    }
  }

  #[test]
  fn inputs_without_chapters_get_one_chapter_each() {
    assert_eq!(
      plan_chapters(&titles(&["A", "B"]), &[2.0, 3.0], &[vec![], vec![]]),
      vec![chapter(0, 2000, "A"), chapter(2000, 5000, "B")]
    );
  }

  #[test]
  fn an_input_keeps_its_own_chapters_next_to_its_file_chapter() {
    let input_chapters = vec![
      vec![],
      vec![own(60.0, 180.0, "test-1"), own(180.0, 240.0, "test-2")],
    ];
    assert_eq!(
      plan_chapters(&titles(&["A", "B"]), &[10.0, 1200.0], &input_chapters),
      vec![
        chapter(0, 10_000, "A"),
        chapter(10_000, 1_210_000, "B"),
        chapter(70_000, 190_000, "test-1"),
        chapter(190_000, 250_000, "test-2"),
      ]
    );
  }

  #[test]
  fn an_own_chapter_can_start_with_the_file_chapter() {
    let input_chapters = vec![vec![own(0.0, 1.0, "Intro")]];
    assert_eq!(
      plan_chapters(&titles(&["A"]), &[2.0], &input_chapters),
      vec![chapter(0, 2000, "A"), chapter(0, 1000, "Intro")]
    );
  }

  #[test]
  fn own_chapters_are_cut_at_the_end_of_their_input() {
    let input_chapters = vec![vec![own(1.0, 5.0, "Long"), own(5.0, 6.0, "Late")], vec![]];
    assert_eq!(
      plan_chapters(&titles(&["A", "B"]), &[2.0, 1.0], &input_chapters),
      vec![
        chapter(0, 2000, "A"),
        chapter(1000, 2000, "Long"),
        chapter(2000, 3000, "B"),
      ]
    );
  }
}

#[cfg(test)]
mod test_end_at_next_start {
  use super::{end_at_next_start, keeps_chapter_ends, Chapter};

  fn chapter(start_ms: i64, end_ms: i64, title: &str) -> Chapter {
    Chapter {
      start_ms,
      end_ms,
      title: title.into(),
    }
  }

  #[test]
  fn overlapping_chapters_end_where_the_next_one_starts() {
    let chapters = vec![
      chapter(0, 1200, "Herz"),
      chapter(60, 180, "test-1"),
      chapter(180, 240, "test-2"),
      chapter(1200, 2400, "Pegasus"),
    ];
    assert_eq!(
      end_at_next_start(chapters),
      vec![
        chapter(0, 60, "Herz"),
        chapter(60, 180, "test-1"),
        chapter(180, 1200, "test-2"),
        chapter(1200, 2400, "Pegasus"),
      ]
    );
  }

  #[test]
  fn chapters_with_the_same_start_stay_in_their_order() {
    let chapters = vec![chapter(0, 2000, "A"), chapter(0, 1000, "Intro")];
    assert_eq!(
      end_at_next_start(chapters),
      vec![chapter(0, 0, "A"), chapter(0, 1000, "Intro")]
    );
  }

  #[test]
  fn only_matroska_keeps_chapter_ends() {
    assert!(keeps_chapter_ends("mkv"));
    assert!(!keeps_chapter_ends("mp4"));
    assert!(!keeps_chapter_ends("mov"));
  }
}

#[cfg(test)]
mod test_ffmetadata {
  use super::{ffmetadata, Chapter};

  #[test]
  fn writes_one_section_per_chapter() {
    let chapters = vec![Chapter {
      start_ms: 0,
      end_ms: 1400,
      title: "Intro".into(),
    }];
    assert_eq!(
      ffmetadata(&chapters),
      ";FFMETADATA1\n\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1400\ntitle=Intro\n"
    );
  }

  #[test]
  fn escapes_special_characters_in_titles() {
    let chapters = vec![Chapter {
      start_ms: 0,
      end_ms: 1,
      title: "a=b;c#d\\e\r\nf".into(),
    }];
    assert!(ffmetadata(&chapters).ends_with("title=a\\=b\\;c\\#d\\\\e\\\nf\n"));
  }

  #[test]
  fn adds_a_space_after_a_title_that_ends_with_a_backslash() {
    let chapters = vec![Chapter {
      start_ms: 0,
      end_ms: 1,
      title: "ends\\".into(),
    }];
    assert!(ffmetadata(&chapters).ends_with("title=ends\\\\ \n"));
  }

  #[test]
  fn writes_a_lone_carriage_return_as_a_line_break() {
    let chapters = vec![Chapter {
      start_ms: 0,
      end_ms: 1,
      title: "A\rB".into(),
    }];
    assert!(ffmetadata(&chapters).ends_with("title=A\\\nB\n"));
  }
}

/// Integration tests: FFmpeg reads the written chapters file back.
#[cfg(test)]
mod test_ffmetadata_integration {
  use super::{ffmetadata, Chapter};
  use crate::commander::_cmd::probe_chapters;
  use std::fs;
  use std::process::Command;

  #[test]
  fn ffmpeg_reads_back_every_title_as_written() {
    let dir = std::env::temp_dir().join(format!("vidmerger-ffmetadata-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let titles = ["ends\\", "A\nB", "C\rD", "a=b;c#d\\e"];
    let chapters: Vec<Chapter> = titles
      .iter()
      .enumerate()
      .map(|(index, title)| Chapter {
        start_ms: index as i64 * 500,
        end_ms: (index as i64 + 1) * 500,
        title: title.to_string(),
      })
      .collect();
    let metadata = dir.join("chapters.txt");
    fs::write(&metadata, ffmetadata(&chapters)).unwrap();
    let output = dir.join("out.mp4");
    let status = Command::new("ffmpeg")
      .args([
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "color=s=64x36:d=2",
      ])
      .arg("-i")
      .arg(&metadata)
      .args(["-map", "0", "-map_chapters", "1", "-c:v", "libx264"])
      .arg(&output)
      .status()
      .expect("ffmpeg must be installed");
    assert!(status.success(), "failed to write the chapters");

    let read: Vec<String> = probe_chapters(output.to_str().unwrap())
      .unwrap()
      .into_iter()
      .map(|chapter| chapter.title)
      .collect();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(read, ["ends\\ ", "A\nB", "C\nD", "a=b;c#d\\e"]);
  }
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

  #[cfg(windows)]
  #[test]
  fn test_extract_title_with_a_windows_path() {
    let path = r"C:\Temp\vidmerger-run-ab12cd34\cropper\1 - Clip A.mp4";
    assert_eq!(extract_title(path, "mp4"), "Clip A");
  }

  #[test]
  fn test_extract_title_with_nested_path() {
    let path = "path/to/some/other/folder/video-Title.mp4";
    assert_eq!(extract_title(path, "mp4"), "Title");
  }
}
