use std::{
  borrow::Cow,
  ffi::OsString,
  fmt::{Display, Write as FmtWrite},
  io::{stdout, IsTerminal},
};

/// Returns `text` in blue when stdout is a terminal that can show colors, otherwise as it is.
/// Under `cargo test` it is always plain, so tests can compare strings. `NO_COLOR` turns it off.
pub fn blue(text: impl Display) -> String {
  paint_blue(
    text,
    !cfg!(test) && !no_color(std::env::var_os("NO_COLOR")) && stdout_shows_colors(),
  )
}

/// Returns `text` in blue when `colored` is true, otherwise as it is.
/// The ANSI codes are written here directly: crossterm's styling would leave `\x1b[m` codes when
/// `NO_COLOR` is set, and on a Windows console without ANSI support it would return no text.
pub fn paint_blue(text: impl Display, colored: bool) -> String {
  if colored {
    // Bright blue (256-color palette, color 12) on, then only the text color is reset.
    format!("\x1b[38;5;12m{text}\x1b[39m")
  } else {
    text.to_string()
  }
}

/// True when the value of `NO_COLOR` asks for no colors: it is set and not empty
/// (see https://no-color.org).
pub fn no_color(value: Option<OsString>) -> bool {
  value.is_some_and(|value| !value.is_empty())
}

/// True when stdout is a terminal. On Windows, the console must also accept ANSI color codes.
fn stdout_shows_colors() -> bool {
  #[cfg(windows)]
  let ansi = crossterm::ansi_support::supports_ansi();
  #[cfg(not(windows))]
  let ansi = true;
  ansi && stdout().is_terminal()
}

pub fn split(string: String) -> Vec<String> {
  string.split(',').map(|s| s.to_string()).collect()
}

pub fn gen_input_file_content_for_ffmpeg(files_to_merge: &Vec<String>) -> String {
  let mut ffmpeg_input_content = String::new();

  for file_to_merge in files_to_merge {
    if file_to_merge.trim().is_empty() {
      continue;
    }
    // The concat list quotes each path with single quotes, so a single quote
    // inside the name must be written as '\'' (close quote, escaped quote, reopen).
    let escaped = file_to_merge.replace('\'', r"'\''");
    writeln!(ffmpeg_input_content, "file '{escaped}'").unwrap();
  }
  ffmpeg_input_content
}

pub fn extract_fps_from_ffmpeg_output(str: Cow<str>) -> f32 {
  let split = str.split(" fps,").collect::<Vec<&str>>();
  let split_from_split = split[0].split(' ').collect::<Vec<&str>>();
  let fps = String::from(split_from_split[split_from_split.len() - 1]);
  fps.parse::<f32>().unwrap_or_default()
}

pub fn create_order_of_merging(ffmpeg_input_content: &str) -> String {
  ffmpeg_input_content
    .lines()
    .map(|line| {
      // Undo the quoting of `gen_input_file_content_for_ffmpeg` before taking the file name,
      // because the `\` of an escaped quote (`'\''`) would look like a path separator.
      let path = line
        .strip_prefix("file '")
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap_or(line)
        .replace(r"'\''", "'");
      let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
      format!("  {}", blue(name))
    })
    .collect::<Vec<String>>()
    .join("\n")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_split() {
    let string = String::from("mp4,mkv,avi");
    let file_formats = split(string);
    assert_eq!(file_formats, vec!["mp4", "mkv", "avi"]);
  }

  #[test]
  fn test_split_with_space() {
    let string = String::from("mp4,mkv, avi");
    let file_formats = split(string);
    assert_eq!(file_formats, vec!["mp4", "mkv", " avi"]);
  }

  #[test]
  fn test_split_with_empty_input() {
    let string = String::from("");
    let file_formats = split(string);
    assert_eq!(file_formats, vec![""]);
  }

  #[test]
  fn test_gen_file_to_merge_with_one_input() {
    let files_to_merge = vec![String::from("/1.mp4")];
    let ffmpeg_input_content = gen_input_file_content_for_ffmpeg(&files_to_merge);
    assert_eq!(ffmpeg_input_content, "file '/1.mp4'\n")
  }

  #[test]
  fn test_gen_file_to_merge_with_multiple_inputs() {
    let files_to_merge = vec![
      String::from("/1.mp4"),
      String::from("/2.mp4"),
      String::from("/3.mp4"),
    ];
    let ffmpeg_input_content = gen_input_file_content_for_ffmpeg(&files_to_merge);
    assert_eq!(
      ffmpeg_input_content,
      "file '/1.mp4'\nfile '/2.mp4'\nfile '/3.mp4'\n"
    )
  }

  #[test]
  fn test_gen_file_to_merge_with_empty_input() {
    let files_to_merge = vec![];
    let ffmpeg_input_content = gen_input_file_content_for_ffmpeg(&files_to_merge);
    assert_eq!(ffmpeg_input_content, "")
  }

  #[test]
  fn test_gen_file_to_merge_with_empty_string_input() {
    let files_to_merge = vec![String::from("")];
    let ffmpeg_input_content = gen_input_file_content_for_ffmpeg(&files_to_merge);
    assert_eq!(ffmpeg_input_content, "")
  }

  #[test]
  fn test_gen_file_to_merge_escapes_single_quote() {
    let files_to_merge = vec![String::from("/Bob's video.mp4")];
    let ffmpeg_input_content = gen_input_file_content_for_ffmpeg(&files_to_merge);
    assert_eq!(ffmpeg_input_content, "file '/Bob'\\''s video.mp4'\n")
  }

  #[test]
  fn extract_fps_from_ffmpeg_output_with_30_fps() {
    let fps = extract_fps_from_ffmpeg_output(Cow::from("Stream #0:0(und): Video: h264 (Main) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1280x720 [SAR 1:1 DAR 16:9], 201 kb/s, 30 fps, 30 tbr, 90k tbn"));
    assert_eq!(fps, 30.);
  }

  #[test]
  fn extract_fps_from_ffmpeg_output_with_28_fps() {
    let fps = extract_fps_from_ffmpeg_output(Cow::from("Stream #0:0(und): Video: h264 (Main) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1280x720 [SAR 1:1 DAR 16:9], 201 kb/s, 28 fps, 30 tbr, 90k tbn"));
    assert_eq!(fps, 28.);
  }

  #[test]
  fn test_create_order_of_merging_with_slashes() {
    assert_eq!(
      create_order_of_merging("/target_dir/1.mp4\n/target_dir/2.mp4"),
      "  1.mp4\n  2.mp4"
    );
  }

  #[test]
  fn test_create_order_of_merging_with_backslashes() {
    assert_eq!(
      create_order_of_merging("C:\\target_dir\\1.mp4\nC:\\target_dir\\2.mp4"),
      "  1.mp4\n  2.mp4"
    );
  }

  #[test]
  fn test_create_order_of_merging_with_escaped_single_quotes() {
    let content = concat!(
      "file '/target_dir/14-geass-hunt.mp4'\n",
      "file '/target_dir/15-the-cs'\\''-world.mp4'\n",
      "file '/target_dir/23-schneizel'\\''s-guise.mp4'\n",
    );
    assert_eq!(
      create_order_of_merging(content),
      "  14-geass-hunt.mp4\n  15-the-cs'-world.mp4\n  23-schneizel's-guise.mp4"
    );
  }

  #[test]
  fn test_create_order_of_merging_with_escaped_single_quotes_and_backslashes() {
    assert_eq!(
      create_order_of_merging("file 'C:\\target_dir\\23-schneizel'\\''s-guise.mp4'\n"),
      "  23-schneizel's-guise.mp4"
    );
  }

  #[test]
  fn paint_blue_returns_plain_text_when_not_colored() {
    assert_eq!(paint_blue("1.mp4", false), "1.mp4");
  }

  #[test]
  fn paint_blue_wraps_text_in_color_codes_when_colored() {
    assert_eq!(paint_blue("1.mp4", true), "\x1b[38;5;12m1.mp4\x1b[39m");
  }

  #[test]
  fn no_color_is_true_for_a_non_empty_value() {
    assert!(no_color(Some("1".into())));
  }

  #[test]
  fn no_color_is_false_for_an_empty_or_missing_value() {
    assert!(!no_color(Some("".into())));
    assert!(!no_color(None));
  }

  #[test]
  fn blue_is_plain_under_cargo_test() {
    assert_eq!(blue("1.mp4"), "1.mp4");
  }
}
