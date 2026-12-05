//! ExoPen: draw on top of your desktop.
//!
//! A transparent, always-on-top overlay with hand-drawn shapes, freehand ink,
//! text, screenshots and a click-through cursor mode.

// Release builds are a GUI app: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("ExoPen currently supports Windows only.");

mod app;
mod brand;
mod canvas;
mod freehand;
mod hotkeys;
mod model;
mod platform;
mod render;
mod rough;
mod screenshot;
mod script;
mod settings;
mod theme;
mod tray;
mod ui;
mod watch;

use eframe::egui;
use std::path::PathBuf;

const USAGE: &str = "\
ExoPen - draw on top of your desktop

Usage: exopen [options]

Options:
  --display <n>     Start on display n (1 = first). Default: the primary display.
  --config <file>   Use this settings file instead of the per-user one.
  --script <file>   Run scripted input (for automated checks) and exit.
  -h, --help        Show this help.
  -V, --version     Show the version.
";

fn parse_args(args: impl Iterator<Item = String>) -> Result<app::Options, String> {
    let mut options = app::Options::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--display" => {
                let n: usize = value("--display")?.parse().map_err(|_| "--display needs a number".to_owned())?;
                if n == 0 {
                    return Err("--display starts at 1".into());
                }
                options.display = Some(n);
            }
            "--config" => options.config = Some(PathBuf::from(value("--config")?)),
            "--script" => {
                let path = value("--script")?;
                let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
                options.script = Some(script::parse(&text)?);
            }
            "-h" | "--help" => return Err(USAGE.into()),
            "-V" | "--version" => return Err(format!("exopen {}", env!("CARGO_PKG_VERSION"))),
            other => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
        }
    }
    Ok(options)
}

fn main() -> eframe::Result {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(message) => {
            // Release builds have no console of their own; this still reaches a parent terminal's pipe.
            println!("{message}");
            return Ok(());
        }
    };

    // Scripted runs are independent of the user's running instance.
    let lock_name = if options.script.is_some() { "ExoPen.Script" } else { "ExoPen.SingleInstance" };
    let Some(_instance) = platform::SingleInstance::acquire(lock_name) else {
        println!("ExoPen is already running.");
        return Ok(());
    };

    // Whatever has the keyboard now gets it back whenever the overlay is done with it.
    platform::note_foreground();
    let logo = brand::logo(64);
    let icon = egui::IconData { rgba: logo.rgba, width: logo.size, height: logo.size };
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ExoPen")
            .with_icon(icon)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            // Do not steal keyboard focus from whatever the user is working in.
            .with_active(false)
            .with_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("ExoPen", native, Box::new(move |cc| Ok(Box::new(app::App::new(cc, options)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> impl Iterator<Item = String> {
        list.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter()
    }

    #[test]
    fn no_arguments_gives_defaults() {
        let o = parse_args(args(&[])).unwrap();
        assert!(o.display.is_none() && o.config.is_none() && o.script.is_none());
    }

    #[test]
    fn display_and_config_are_parsed() {
        let o = parse_args(args(&["--display", "2", "--config", "C:\\x\\s.json"])).unwrap();
        assert_eq!(o.display, Some(2));
        assert_eq!(o.config, Some(PathBuf::from("C:\\x\\s.json")));
    }

    #[test]
    fn bad_arguments_are_reported() {
        assert!(parse_args(args(&["--display"])).is_err());
        assert!(parse_args(args(&["--display", "0"])).is_err());
        assert!(parse_args(args(&["--display", "two"])).is_err());
        assert!(parse_args(args(&["--frobnicate"])).unwrap_err().contains("unknown option"));
        assert!(parse_args(args(&["--help"])).unwrap_err().contains("Usage"));
    }
}
