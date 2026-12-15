#![deny(warnings)]
mod cli;
mod commander;
mod helper;
use crate::commander::cropper::crop_black_bars;
use crate::commander::fps_changer::change_fps;
use crate::commander::selector::select;
use crate::helper::str_helper::blue;
use crate::helper::str_helper::create_order_of_merging;
use clap::ArgMatches;
use cli::Cli;
use helper::io_helper::ask_enter_or_esc;
use helper::io_helper::create;
use helper::io_helper::create_tmp_dir;
use helper::io_helper::exit_when_ffmpeg_not_available;
use helper::io_helper::is_interactive;
use helper::io_helper::output_is_ready;
use helper::io_helper::remove_file;
use helper::io_helper::shutdown;
use helper::io_helper::wait_for_enter_or_esc_key;
use helper::scan_helper::{clean_report, find_tmp_dirs, scan_report};
use helper::str_helper::split;
use lazy_static::lazy_static;
use path_slash::PathExt;
use std::env;
use std::fs;
use std::io::Error;
use std::path::Path;
use std::process;

lazy_static! {
  static ref MATCHES: ArgMatches = Cli::init().get_matches();
  static ref VERBOSE: bool = MATCHES.get_flag("verbose");
}

/// The question after `--scan` lists temporary folders.
const SCAN_CLEAN_QUESTION: &str = "⚠️  Do not delete them while another merge runs.\n🧹 Press ENTER to delete them or ESC to keep them...";

fn main() -> Result<(), Error> {
  let matches = Cli::init().get_matches();
  // The scan only touches the temp folder, so it needs neither ffmpeg nor a target folder.
  if matches.get_flag("scan") {
    let base = env::temp_dir();
    // One list for the report and the removal, like `--clean`.
    let dirs = find_tmp_dirs(&base)?;
    let report = scan_report(&base, &dirs);
    print!("{}", report.text);
    // Offer the cleanup only to a person: scripts and pipes get the list alone and never wait.
    // With `-y` it deletes without asking, also in scripts, like `--clean -y`.
    let delete = !dirs.is_empty()
      && (matches.get_flag("yes") || (is_interactive() && ask_enter_or_esc(SCAN_CLEAN_QUESTION)));
    if delete {
      let cleaned = clean_report(&base, &dirs);
      print!("{}", cleaned.text);
      if !cleaned.complete {
        process::exit(1);
      }
      return Ok(());
    }
    // Like `du`: show what could be measured, but fail when some files could not be read.
    if !report.complete {
      process::exit(1);
    }
    return Ok(());
  }
  // Like the scan, the cleanup only touches the temp folder. It lists what it will delete first.
  if matches.get_flag("clean") {
    let base = env::temp_dir();
    // One list for both the confirmation and the removal, so a folder that appears while the
    // question is open is not deleted unseen.
    let dirs = find_tmp_dirs(&base)?;
    if !matches.get_flag("yes") && !dirs.is_empty() {
      print!("{}", scan_report(&base, &dirs).text);
      wait_for_enter_or_esc_key();
    }
    let report = clean_report(&base, &dirs);
    print!("{}", report.text);
    if !report.complete {
      process::exit(1);
    }
    return Ok(());
  }
  exit_when_ffmpeg_not_available();

  let target_dir = Path::new(
    matches
      .get_one::<String>("TARGET_DIR")
      .expect("TARGET_DIR is required"),
  );
  let formats = matches
        .get_one::<String>("format")
        .map(|s| s.as_str())
        .unwrap_or("3g2,3gp,aac,ac3,alac,amr,ape,au,avi,awb,dts,f4a,f4b,f4p,f4v,flac,flv,m4a,m4b,m4p,m4r,m4v,mkv,mov,mp2,mp3,mp4,mpeg,mpg,oga,ogg,ogm,ogv,ogx,opus,pcm,spx,wav,webm,wma,wmv")
        .to_string();
  let should_shutdown = matches.get_flag("shutdown");
  let skip_fps_changer = matches.get_flag("skip-fps-changer");
  let skip_cropper = matches.get_flag("skip-cropper");
  let skip_cleanup = matches.get_flag("skip-cleanup");
  let yes = matches.get_flag("yes");
  let fps_from_cli = matches
    .get_one::<String>("fps")
    .map(|s| s.as_str())
    .unwrap_or("0")
    .parse::<f32>()
    .unwrap();

  for file_format in split(formats) {
    let ffmpeg_output_file = target_dir.join(format!("output.{file_format}"));

    remove_file(&ffmpeg_output_file)?;

    let (files_to_merge, mut files_to_merge_as_strings, mut ffmpeg_input_content) =
      select(&file_format);

    if !ffmpeg_input_content.is_empty() {
      print!("\n📜 Order of merging:\n");
      println!("{}", create_order_of_merging(&ffmpeg_input_content));
      if !yes {
        wait_for_enter_or_esc_key();
      }

      let tmp_dir = create_tmp_dir();
      println!(
        "🗂️  Temporary files go to: {}",
        blue(tmp_dir.to_slash().unwrap())
      );

      // Read the chapters now: the FPS changer and the cropper write new files without them.
      let input_chapters = commander::merger::probe_input_chapters(&files_to_merge_as_strings);

      if !skip_fps_changer {
        (_, files_to_merge_as_strings, ffmpeg_input_content) =
          change_fps(files_to_merge, &tmp_dir, fps_from_cli);
      }

      // Which inputs the cropper wrote. Those are already in the merge format (see `merge`).
      let mut cropped_inputs = vec![false; files_to_merge_as_strings.len()];
      if !skip_cropper {
        if let Some((cropped_files, cropped_content, cropped)) =
          crop_black_bars(&files_to_merge_as_strings, &tmp_dir)
        {
          files_to_merge_as_strings = cropped_files;
          ffmpeg_input_content = cropped_content;
          cropped_inputs = cropped;
        }
      }

      let ffmpeg_input_file = tmp_dir.join("ffmpeg_input_file.txt");
      create(&ffmpeg_input_file, ffmpeg_input_content);
      println!(
        "🐣 Generated: {} (contains merge order)",
        blue(ffmpeg_input_file.to_slash().unwrap())
      );

      // `merge` takes the folder by value, so keep its path for the cleanup below.
      let run_folder = tmp_dir.clone();
      commander::merger::merge(
        ffmpeg_input_file.to_slash().unwrap().into_owned(),
        ffmpeg_output_file.to_slash().unwrap().to_string(),
        files_to_merge_as_strings,
        input_chapters,
        cropped_inputs,
        &file_format,
        tmp_dir,
      );

      // Clean up only after the output file exists. `merge` panics on failure, so a failed run
      // never reaches this point and keeps its files for inspection.
      if !skip_cleanup && output_is_ready(&ffmpeg_output_file) {
        if let Err(error) = fs::remove_dir_all(&run_folder) {
          println!("⚠️  Could not remove temporary files: {error}");
        } else {
          println!(
            "🧹 Removed temporary files: {}",
            blue(run_folder.to_slash().unwrap())
          );
        }
      }
    }
  }

  if should_shutdown {
    match shutdown() {
      Ok(_) => Ok(()),
      Err(error) => Err(error),
    }
  } else {
    Ok(())
  }
}
