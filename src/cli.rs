use clap::{Arg, ArgAction, ArgMatches, Command};

pub struct Cli {
  matches: ArgMatches,
}

impl Cli {
  pub fn init() -> Self {
    let matches = command().get_matches();

    Cli { matches }
  }

  pub fn get_matches(self) -> ArgMatches {
    self.matches
  }
}

pub fn command() -> Command {
  Command::new("vidmerger")
        .version("0.4.5")
        .author("Thomas Gotwig")
        // A flag given twice (`-y -y`, e.g. from a wrapper script that adds its own) is fine.
        .args_override_self(true)
        .about("A wrapper around ffmpeg which simplifies merging multiple videos 🎞  Everything in between the first `-` till the fill extension of the input files will be used as chapter titles 📖.")
        .after_help(concat!(
            "Workflow:\n",
            "  Video A ─┐\n",
            "           ├─> Vidmerger ─┬─ no FPS mismatch ─────────────┐\n",
            "  Video B ─┘              └─ FPS mismatch -> FPS changer ─┤\n",
            "                                                          ↓\n",
            "                                                    (( A+B_SAME_FPS ))\n",
            "                                                          ├─ black bars detected ─> Cropper ─┐\n",
            "                                                          └─ no black bars detected ─────────┤\n",
            "                                                                                             ↓\n",
            "                                                                                          Merger\n",
            "                                                                                             ↓\n",
            "                                                                                  A+B+Chapters\n",
        ))
        .arg(Arg::new("TARGET_DIR")
            .help("Sets the input file to use")
            .required_unless_present_any(["scan", "clean"])
            .index(1)
        )
        .arg(Arg::new("format")
            .short('f')
            .long("format")
            .help("Specifies which formats should be merged individually, the default is 👉 3g2,3gp,aac,ac3,alac,amr,ape,au,avi,awb,dts,f4a,f4b,f4p,f4v,flac,flv,m4a,m4b,m4p,m4r,m4v,mkv,mov,mp2,mp3,mp4,mpeg,mpg,oga,ogg,ogm,ogv,ogx,opus,pcm,spx,wav,webm,wma,wmv")
            .num_args(1)
        )
        .arg(Arg::new("fps")
            .long("fps")
            .help("Generates videos inside a temporary folder with this fps value and merges them")
            .num_args(1)
        )
        .arg(Arg::new("shutdown")
            .long("shutdown")
            .help("For doing a shutdown at the end (needs sudo)")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("skip-fps-changer")
            .long("skip-fps-changer")
            .help("Skips the fps changer")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("skip-cropper")
            .long("skip-cropper")
            .help("Skips the cropper that removes black bars")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("skip-cleanup")
            .long("skip-cleanup")
            .help("Keeps the temporary files after the merge")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("scan")
            .long("scan")
            .help("Lists the temporary folders of Vidmerger and their disk usage, then offers to delete them. Do not delete them while another merge runs")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("clean")
            .long("clean")
            .help("Deletes the temporary folders that --scan lists, then exits. Do not use it while another merge runs")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("yes")
            .long("yes")
            .short('y')
            .help("Skips the confirmation of the merge order, of --scan and of --clean")
            .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("verbose")
            .long("verbose")
            .help("Prints detailed logs")
            .action(ArgAction::SetTrue)
        )
        .arg_required_else_help(true)
}

#[cfg(test)]
mod tests {
  use super::command;

  #[test]
  fn help_includes_workflow_diagram() {
    let help = command().render_help().to_string();

    assert!(help.contains("Workflow:"));
    assert!(help.contains("no FPS mismatch"));
    assert!(help.contains("FPS mismatch -> FPS changer"));
    assert!(help.contains("A+B_SAME_FPS"));
    assert!(help.contains("A+B+Chapters"));
  }

  #[test]
  fn accepts_a_flag_given_twice() {
    let matches = command()
      .try_get_matches_from(["vidmerger", "--scan", "--yes", "-y"])
      .unwrap();

    assert!(matches.get_flag("scan"));
    assert!(matches.get_flag("yes"));
  }
}
