use crate::helper::str_helper::blue;
use path_slash::PathExt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Start of the name of every temporary folder of a run, followed by `RUN_ID_LENGTH` id characters.
pub const RUN_DIR_PREFIX: &str = "vidmerger-run-";
/// Length of the random id at the end of a temporary folder name.
pub const RUN_ID_LENGTH: usize = 8;

/// Files and folders that a run writes into its temporary folder. Before 0.4.5 the folder name was
/// only the random id, so these are how such older folders are recognized.
const LEGACY_MARKERS: [&str; 3] = ["ffmpeg_input_file.txt", "fps_changer", "cropper"];

/// Whether `name` is the name of a temporary folder of a run: `vidmerger-run-` and an 8 character id.
pub fn is_run_dir_name(name: &str) -> bool {
  name.strip_prefix(RUN_DIR_PREFIX).is_some_and(is_run_id)
}

/// Whether `name` looks like a temporary folder from before 0.4.5: only an 8 character id.
/// Other programs can use such names too, so `find_tmp_dirs` also checks the folder content.
pub fn is_legacy_run_dir_name(name: &str) -> bool {
  is_run_id(name)
}

/// Whether `id` has the length and the characters of a nanoid run id (`A-Z a-z 0-9 _ -`).
fn is_run_id(id: &str) -> bool {
  id.len() == RUN_ID_LENGTH
    && id
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Returns the temporary folders of Vidmerger runs directly inside `base`, sorted by path.
/// Older folders (only an id as name) count only when they hold a file or folder a run writes.
/// Returns `Err` if `base` cannot be read.
pub fn find_tmp_dirs(base: &Path) -> io::Result<Vec<PathBuf>> {
  let mut dirs: Vec<PathBuf> = fs::read_dir(base)?
    .filter_map(|entry| entry.ok())
    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
    .map(|entry| entry.path())
    .filter(|path| {
      let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
      is_run_dir_name(name) || (is_legacy_run_dir_name(name) && has_legacy_marker(path))
    })
    .collect();
  dirs.sort();
  Ok(dirs)
}

fn has_legacy_marker(dir: &Path) -> bool {
  LEGACY_MARKERS
    .iter()
    .any(|marker| dir.join(marker).exists())
}

/// The size of a folder, and whether every file in it could be read.
#[derive(Debug, PartialEq)]
pub struct DirSize {
  /// Bytes of all files that could be read.
  pub bytes: u64,
  /// False when a folder or entry could not be read, so `bytes` is only a lower bound.
  pub complete: bool,
}

/// Returns the size of all files inside `path`, including subfolders.
/// Links are counted by their own size and not followed. Folders and entries that cannot be read
/// are skipped, and then `complete` is false.
pub fn dir_size(path: &Path) -> DirSize {
  let mut size = DirSize {
    bytes: 0,
    complete: true,
  };
  let mut pending = vec![path.to_path_buf()];
  while let Some(dir) = pending.pop() {
    let Ok(entries) = fs::read_dir(&dir) else {
      size.complete = false;
      continue;
    };
    for entry in entries {
      let Ok(entry_path) = entry.map(|entry| entry.path()) else {
        size.complete = false;
        continue;
      };
      let Ok(metadata) = fs::symlink_metadata(&entry_path) else {
        size.complete = false;
        continue;
      };
      if metadata.is_dir() {
        pending.push(entry_path);
      } else {
        size.bytes += metadata.len();
      }
    }
  }
  size
}

/// Formats `bytes` for people, with 1000 as step like macOS and most file managers: `512 B`, `1.5 MB`.
pub fn format_size(bytes: u64) -> String {
  const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
  if bytes < 1000 {
    return format!("{bytes} B");
  }
  let mut value = bytes as f64 / 1000.0;
  let mut unit = 0;
  while value >= 999.95 && unit < UNITS.len() - 1 {
    value /= 1000.0;
    unit += 1;
  }
  format!("{value:.1} {}", UNITS[unit])
}

/// The `--scan` report and whether every size in it is complete.
pub struct ScanReport {
  pub text: String,
  /// False when some files could not be read, so the marked sizes and the total are too small.
  pub complete: bool,
}

/// Builds the `--scan` report for `dirs`, the temporary folders inside `base` (see
/// `find_tmp_dirs`): each folder with its size, then the total. A size that misses unreadable
/// files is shown as `at least` with a ⚠️.
pub fn scan_report(base: &Path, dirs: &[PathBuf]) -> ScanReport {
  let base_shown = blue(base.to_slash_lossy());
  if dirs.is_empty() {
    return ScanReport {
      text: format!("✨ No Vidmerger temporary files in {base_shown}\n"),
      complete: true,
    };
  }

  let sizes: Vec<DirSize> = dirs.iter().map(|dir| dir_size(dir)).collect();
  let complete = sizes.iter().all(|size| size.complete);
  let mut text = format!("🕵️  Vidmerger temporary files in {base_shown}:\n");
  for (dir, size) in dirs.iter().zip(&sizes) {
    let note = if size.complete {
      ""
    } else {
      "  ⚠️ at least, some files could not be read"
    };
    text += &format!(
      "  {:>9}  {}{note}\n",
      format_size(size.bytes),
      blue(dir.to_slash_lossy())
    );
  }
  let folders = if dirs.len() == 1 { "folder" } else { "folders" };
  let at_least = if complete { "" } else { "at least " };
  text += &format!(
    "💾 Total: {at_least}{} in {} {folders}\n",
    format_size(sizes.iter().map(|size| size.bytes).sum()),
    dirs.len()
  );
  ScanReport { text, complete }
}

/// Deletes `dirs`, the temporary folders inside `base` (see `find_tmp_dirs`), and builds the
/// `--clean` report: each removed folder with its size, then the space freed. Only the given
/// folders are deleted, so a confirmed list cannot grow. `complete` is false when a folder could
/// not be removed, or its size could not be fully measured.
pub fn clean_report(base: &Path, dirs: &[PathBuf]) -> ScanReport {
  let base_shown = blue(base.to_slash_lossy());
  if dirs.is_empty() {
    return ScanReport {
      text: format!("✨ No Vidmerger temporary files in {base_shown}\n"),
      complete: true,
    };
  }

  let mut text = format!("🧹 Removing Vidmerger temporary files in {base_shown}:\n");
  let mut freed = 0;
  let mut removed = 0;
  let mut complete = true;
  for dir in dirs {
    // Measured before the removal, because afterwards there is nothing left to measure.
    let size = dir_size(dir);
    match fs::remove_dir_all(dir) {
      Ok(()) => {
        removed += 1;
        freed += size.bytes;
        complete &= size.complete;
        let at_least = if size.complete { "" } else { "≥" };
        text += &format!(
          "  {:>9}  {}\n",
          format!("{at_least}{}", format_size(size.bytes)),
          blue(dir.to_slash_lossy())
        );
      }
      Err(err) => {
        complete = false;
        text += &format!(
          "  ❌ Could not remove {}: {err}\n",
          blue(dir.to_slash_lossy())
        );
      }
    }
  }
  let folders = if removed == 1 { "folder" } else { "folders" };
  let at_least = if complete { "" } else { "at least " };
  text += &format!(
    "💾 Freed: {at_least}{} in {removed} {folders}\n",
    format_size(freed)
  );
  ScanReport { text, complete }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn is_run_dir_name_accepts_the_prefix_with_an_8_character_id() {
    assert!(is_run_dir_name("vidmerger-run-AbC_1-9z"));
  }

  #[test]
  fn is_run_dir_name_rejects_other_names() {
    assert!(!is_run_dir_name("vidmerger-run-short"));
    assert!(!is_run_dir_name("vidmerger-run-toolong12"));
    assert!(!is_run_dir_name("vidmerger-run-abc.efgh"));
    assert!(!is_run_dir_name("vidmerger-io-create-1234"));
    assert!(!is_run_dir_name("AbC_1-9z"));
  }

  #[test]
  fn is_legacy_run_dir_name_accepts_only_an_8_character_id() {
    assert!(is_legacy_run_dir_name("AbC_1-9z"));
    assert!(!is_legacy_run_dir_name("AbC_1-9"));
    assert!(!is_legacy_run_dir_name("AbC.1-9z"));
    assert!(!is_legacy_run_dir_name("vidmerger-run-AbC_1-9z"));
  }

  #[test]
  fn format_size_shows_bytes_below_1000() {
    assert_eq!(format_size(0), "0 B");
    assert_eq!(format_size(999), "999 B");
  }

  #[test]
  fn format_size_uses_1000_as_step() {
    assert_eq!(format_size(1000), "1.0 KB");
    assert_eq!(format_size(1_500_000), "1.5 MB");
    assert_eq!(format_size(2_340_000_000), "2.3 GB");
    assert_eq!(format_size(999_960), "1.0 MB");
  }
}

/// Integration tests: these use the real file system in a temp folder.
#[cfg(test)]
mod test_scan_integration {
  use super::*;
  use std::{env::temp_dir, process};

  /// A temp folder that is removed when the test ends, even if an assert fails.
  struct TempDir(PathBuf);

  impl TempDir {
    fn new(name: &str) -> Self {
      let dir = temp_dir().join(format!("vidmerger-scan-{name}-{}", process::id()));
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

  #[test]
  fn find_tmp_dirs_returns_run_folders_and_marked_legacy_folders() {
    let base = TempDir::new("find");
    fs::create_dir(base.0.join("vidmerger-run-bbbbbbbb")).unwrap();
    fs::create_dir(base.0.join("vidmerger-run-aaaaaaaa")).unwrap();
    fs::create_dir_all(base.0.join("legacy01").join("cropper")).unwrap();
    fs::create_dir(base.0.join("legacy02")).unwrap();
    fs::write(base.0.join("legacy02").join("ffmpeg_input_file.txt"), "").unwrap();
    // Same name form as an old run, but without anything a run writes: belongs to another program.
    fs::create_dir(base.0.join("other123")).unwrap();
    fs::create_dir(base.0.join("vidmerger-io-x-1234")).unwrap();
    fs::write(
      base.0.join("vidmerger-run-cccccccc"),
      "a file, not a folder",
    )
    .unwrap();

    let names: Vec<String> = find_tmp_dirs(&base.0)
      .unwrap()
      .iter()
      .map(|dir| dir.file_name().unwrap().to_string_lossy().into_owned())
      .collect();

    assert_eq!(
      names,
      [
        "legacy01",
        "legacy02",
        "vidmerger-run-aaaaaaaa",
        "vidmerger-run-bbbbbbbb"
      ]
    );
  }

  #[test]
  fn find_tmp_dirs_fails_for_a_missing_folder() {
    let base = TempDir::new("missing");
    assert!(find_tmp_dirs(&base.0.join("nothing")).is_err());
  }

  #[test]
  fn dir_size_adds_up_files_in_subfolders() {
    let dir = TempDir::new("size");
    fs::write(dir.0.join("a.mp4"), vec![0u8; 300]).unwrap();
    fs::create_dir(dir.0.join("cropper")).unwrap();
    fs::write(dir.0.join("cropper").join("b.mp4"), vec![0u8; 200]).unwrap();
    assert_eq!(
      dir_size(&dir.0),
      DirSize {
        bytes: 500,
        complete: true
      }
    );
  }

  #[test]
  fn dir_size_is_incomplete_for_a_missing_folder() {
    let dir = TempDir::new("size-missing");
    assert_eq!(
      dir_size(&dir.0.join("nothing")),
      DirSize {
        bytes: 0,
        complete: false
      }
    );
  }

  #[cfg(unix)]
  #[test]
  fn scan_report_marks_sizes_with_unreadable_folders() {
    use std::os::unix::fs::PermissionsExt;
    let base = TempDir::new("unreadable");
    let run = base.0.join("vidmerger-run-aaaaaaaa");
    let locked = run.join("cropper");
    fs::create_dir_all(&locked).unwrap();
    fs::write(run.join("ffmpeg_input_file.txt"), vec![0u8; 100]).unwrap();
    fs::write(locked.join("clip.mp4"), vec![0u8; 900]).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // root can read the folder anyway, then there is nothing to test.
    let readable_anyway = fs::read_dir(&locked).is_ok();

    let report = scan_report(&base.0, &find_tmp_dirs(&base.0).unwrap());
    // Unlock first, so the folder can be removed even if an assert fails.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if readable_anyway {
      return;
    }

    assert!(!report.complete);
    assert!(report.text.contains("100 B"), "{}", report.text);
    assert!(
      report
        .text
        .contains("⚠️ at least, some files could not be read"),
      "{}",
      report.text
    );
    assert!(
      report
        .text
        .ends_with("💾 Total: at least 100 B in 1 folder\n"),
      "{}",
      report.text
    );
  }

  #[test]
  fn scan_report_lists_each_folder_with_its_size_and_the_total() {
    let base = TempDir::new("report");
    let run = base.0.join("vidmerger-run-aaaaaaaa");
    fs::create_dir(&run).unwrap();
    fs::write(run.join("converted_0.mp4"), vec![0u8; 1500]).unwrap();

    let report = scan_report(&base.0, &find_tmp_dirs(&base.0).unwrap());

    assert!(report.complete);
    assert!(report.text.contains("Vidmerger temporary files in"));
    assert!(report
      .text
      .contains(&format!("   1.5 KB  {}\n", run.to_slash_lossy())));
    assert!(report.text.ends_with("💾 Total: 1.5 KB in 1 folder\n"));
  }

  #[test]
  fn clean_report_removes_only_vidmerger_folders_and_adds_up_the_freed_space() {
    let base = TempDir::new("clean");
    let run = base.0.join("vidmerger-run-aaaaaaaa");
    fs::create_dir_all(run.join("cropper")).unwrap();
    fs::write(run.join("cropper").join("clip.mp4"), vec![0u8; 1500]).unwrap();
    fs::create_dir_all(base.0.join("legacy01").join("fps_changer")).unwrap();
    fs::write(
      base.0.join("legacy01").join("ffmpeg_input_file.txt"),
      vec![0u8; 500],
    )
    .unwrap();
    fs::create_dir(base.0.join("other123")).unwrap();

    let report = clean_report(&base.0, &find_tmp_dirs(&base.0).unwrap());

    assert!(report.complete);
    assert!(!run.exists());
    assert!(!base.0.join("legacy01").exists());
    assert!(
      base.0.join("other123").exists(),
      "a folder of another program was removed"
    );
    assert!(
      report.text.contains("vidmerger-run-aaaaaaaa"),
      "{}",
      report.text
    );
    assert!(
      report.text.ends_with("💾 Freed: 2.0 KB in 2 folders\n"),
      "{}",
      report.text
    );
  }

  #[test]
  fn clean_report_removes_only_the_given_folders() {
    // A folder that appears after the list was made (e.g. while the question is open) stays.
    let base = TempDir::new("clean-given");
    let listed = base.0.join("vidmerger-run-aaaaaaaa");
    fs::create_dir(&listed).unwrap();
    let dirs = find_tmp_dirs(&base.0).unwrap();
    let later = base.0.join("vidmerger-run-bbbbbbbb");
    fs::create_dir(&later).unwrap();

    clean_report(&base.0, &dirs);

    assert!(!listed.exists());
    assert!(later.exists(), "a folder that was not listed was removed");
  }

  #[test]
  fn clean_report_says_when_there_is_nothing() {
    let base = TempDir::new("clean-empty");
    let report = clean_report(&base.0, &find_tmp_dirs(&base.0).unwrap());
    assert!(report.complete);
    assert!(
      report
        .text
        .starts_with("✨ No Vidmerger temporary files in"),
      "{}",
      report.text
    );
  }

  #[test]
  fn scan_report_says_when_there_is_nothing() {
    let base = TempDir::new("empty");
    let report = scan_report(&base.0, &find_tmp_dirs(&base.0).unwrap());
    assert!(report.complete);
    assert!(report
      .text
      .starts_with("✨ No Vidmerger temporary files in"));
  }
}
