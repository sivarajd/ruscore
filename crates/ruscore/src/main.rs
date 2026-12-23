// Without this, Windows opens a console window behind the released app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use ruscore_ui::RuScoreApp;

const USAGE: &str = "\
Usage: ruscore [OPTIONS] [SCORE]

Arguments:
  [SCORE]  Score file to open at startup (.mscz or .mscx)

Options:
  -h, --help     Print this help and exit
  -V, --version  Print the version and exit";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Cli {
    /// Start the editor, optionally opening a score.
    Run(Option<PathBuf>),
    Help,
    Version,
}

/// Parse the arguments after the program name.
fn parse_cli(args: &[String]) -> Result<Cli, String> {
    let mut score: Option<PathBuf> = None;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Cli::Help),
            "-V" | "--version" => return Ok(Cli::Version),
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option '{flag}'"));
            }
            path => {
                if score.is_some() {
                    return Err("only one score can be opened".to_string());
                }
                score = Some(PathBuf::from(path));
            }
        }
    }
    Ok(Cli::Run(score))
}

/// The icon in the title bar and taskbar; `examples/app_icon.rs` draws it.
fn app_icon() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .expect("the bundled icon is a valid PNG")
}

/// Let a released Windows app, which has no console of its own, print to the terminal it was
/// started from. Does nothing when there is none.
#[cfg(windows)]
fn use_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: the call takes no pointers, and failing only means there is no console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    use_parent_console();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let score = match parse_cli(&args) {
        Ok(Cli::Help) => {
            println!("{USAGE}");
            return Ok(());
        }
        Ok(Cli::Version) => {
            println!("ruscore {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Ok(Cli::Run(score)) => score,
        Err(message) => {
            eprintln!("ruscore: {message}\n\n{USAGE}");
            std::process::exit(2);
        }
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([960.0, 620.0])
            // The size above is what leaving full view goes back to.
            .with_maximized(true)
            // Linux desktops find the name and icon in `ruscore.desktop` by this.
            .with_app_id("ruscore")
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "RuScore",
        options,
        Box::new(move |cc| {
            let mut app = RuScoreApp::new(cc);
            if let Some(path) = &score {
                // The start page shows the message too.
                if let Err(message) = app.open_at_startup(path) {
                    eprintln!("ruscore: could not open {}: {message}", path.display());
                }
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_bundled_icon_loads() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
    }

    #[test]
    fn no_arguments_starts_the_editor_without_a_score() {
        assert_eq!(parse_cli(&args(&[])), Ok(Cli::Run(None)));
    }

    #[test]
    fn a_path_is_the_score_to_open() {
        assert_eq!(
            parse_cli(&args(&["songs/test.mscz"])),
            Ok(Cli::Run(Some(PathBuf::from("songs/test.mscz"))))
        );
    }

    #[test]
    fn help_and_version_flags() {
        assert_eq!(parse_cli(&args(&["--help"])), Ok(Cli::Help));
        assert_eq!(parse_cli(&args(&["-h"])), Ok(Cli::Help));
        assert_eq!(parse_cli(&args(&["-V"])), Ok(Cli::Version));
        assert_eq!(parse_cli(&args(&["--version"])), Ok(Cli::Version));
    }

    #[test]
    fn unknown_flags_and_extra_paths_are_errors() {
        assert!(parse_cli(&args(&["--nope"])).unwrap_err().contains("--nope"));
        assert!(parse_cli(&args(&["a.mscz", "b.mscz"])).is_err());
    }
}
