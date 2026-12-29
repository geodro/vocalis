//! The command line. Besides starting the app, it can tell the copy that is
//! already running what to do, so keys can be bound to it.

use std::path::Path;

use crate::config::preset_over;
use crate::params::{Atomizable, Params};
use crate::user_presets;

pub const USAGE: &str = "\
Usage: vocalis [OPTION]

  --hidden          start in the tray, without a window
  --toggle          switch processing on or off
  --toggle-monitor  switch 'Hear myself' on or off
  --preset NAME     load a preset
  --help            show this help

The toggles and --preset act on the Vocalis that is already running.";

/// Something for the running copy to do.
#[derive(Debug, PartialEq)]
pub enum Command {
    Toggle,
    ToggleMonitor,
    Preset(String),
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Start { hidden: bool },
    Send(Command),
    Help,
}

/// Arguments that do not start with a dash are left alone, as are the ones
/// macOS adds by itself.
pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Action, String> {
    let mut hidden = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--hidden" => hidden = true,
            "--help" | "-h" => return Ok(Action::Help),
            "--toggle" => return Ok(Action::Send(Command::Toggle)),
            "--toggle-monitor" => return Ok(Action::Send(Command::ToggleMonitor)),
            "--preset" => {
                let name = args.next().ok_or("--preset needs a name")?;
                return Ok(Action::Send(Command::Preset(name)));
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            _ => {}
        }
    }

    Ok(Action::Start { hidden })
}

impl Command {
    /// The line that carries it to the running copy.
    pub fn to_line(&self) -> String {
        match self {
            Command::Toggle => "toggle".into(),
            Command::ToggleMonitor => "toggle-monitor".into(),
            Command::Preset(name) => format!("preset {name}"),
        }
    }

    pub fn from_line(line: &str) -> Option<Self> {
        match line {
            "toggle" => Some(Command::Toggle),
            "toggle-monitor" => Some(Command::ToggleMonitor),
            _ => line.strip_prefix("preset ").map(|name| Command::Preset(name.into())),
        }
    }

    /// Why it cannot work, found out here where there is a terminal to tell.
    pub fn check(&self, presets_dir: &Path) -> Result<(), String> {
        let Command::Preset(name) = self else { return Ok(()) };
        if user_presets::find(presets_dir, name).is_some() {
            return Ok(());
        }
        let known: Vec<String> = user_presets::all(presets_dir).into_iter().map(|p| p.name).collect();
        Err(format!("no preset called '{name}'. There are: {}", known.join(", ")))
    }

    pub fn run(&self, params: &Params, presets_dir: &Path) {
        let flip = |slot| <bool as Atomizable>::set(slot, !<bool as Atomizable>::get(slot));
        match self {
            Command::Toggle => flip(&params.enabled),
            Command::ToggleMonitor => flip(&params.monitor_on),
            Command::Preset(name) => {
                if let Some(preset) = user_presets::find(presets_dir, name) {
                    params.apply(&preset_over(&params.snapshot(), &preset.settings));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // `use super::*` could bring in gpui's `test`, so name the built-in one.
    use core::prelude::v1::test;

    use super::*;
    use crate::params::Settings;

    fn parsed(args: &[&str]) -> Result<Action, String> {
        parse(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn reads_the_options() {
        assert_eq!(parsed(&[]), Ok(Action::Start { hidden: false }));
        assert_eq!(parsed(&["--hidden"]), Ok(Action::Start { hidden: true }));
        assert_eq!(parsed(&["--preset", "Noisy room"]), Ok(Action::Send(Command::Preset("Noisy room".into()))));
        assert!(parsed(&["--preset"]).is_err());
        assert!(parsed(&["--togle"]).is_err());
    }

    #[test]
    fn a_command_survives_the_trip_and_acts() {
        let params = Params::new(&Settings::default());
        let nowhere = Path::new("/nonexistent");

        for command in [Command::Toggle, Command::ToggleMonitor, Command::Preset("noisy room".into())] {
            let received = Command::from_line(&command.to_line()).unwrap();
            assert_eq!(received, command);
            received.run(&params, nowhere);
        }

        let now = params.snapshot();
        assert!(!now.enabled && now.monitor_on && now.noise_on);
        assert!(Command::Preset("gone".into()).check(nowhere).is_err());
    }
}
