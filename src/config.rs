//! Persistence: the current knob positions plus the chosen microphone, and the
//! handful of built-in presets.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::params::Settings;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub capture_target: Option<String>,
    /// Text size in pixels; `None` is the default.
    pub font_size: Option<f32>,
    /// The chosen theme by name; `None` follows the desktop.
    pub theme: Option<String>,
}

/// Our own directory: settings, plus the files that keep us a single instance.
pub fn dir() -> PathBuf {
    base_dir().unwrap_or_else(|| PathBuf::from(".")).join("vocalis")
}

#[cfg(target_os = "windows")]
fn base_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

#[cfg(target_os = "macos")]
fn base_dir() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join("Library/Application Support"))
}

#[cfg(target_os = "linux")]
fn base_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

fn config_path() -> PathBuf {
    dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(config_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(e) = write(&config_path(), &self.to_json()) {
            report(&e);
        }
    }

    fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

fn report(e: &std::io::Error) {
    eprintln!("vocalis: cannot save the settings: {e}");
}

/// Replaces the file in one step, so that a crash halfway cannot leave half of
/// it. A symlink, say into a dotfiles folder, stays one.
fn write(path: &Path, contents: &str) -> std::io::Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let unfinished = path.with_extension("json.tmp");

    // On the disk before the rename, or a power cut could leave the file empty.
    let mut file = std::fs::File::create(&unfinished)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    drop(file);

    std::fs::rename(unfinished, path)
}

/// Saves the settings whenever they differ from what was last written.
pub struct Autosave {
    written: String,
    /// The last try did not get through, and has been reported.
    failing: bool,
}

impl Autosave {
    /// `loaded` is what the file holds already.
    pub fn new(loaded: &Config) -> Self {
        Self { written: loaded.to_json(), failing: false }
    }

    pub fn check(&mut self, config: &Config) {
        let now = config.to_json();
        if now == self.written {
            return;
        }

        // Left unwritten on failure, so that the next check tries again.
        match write(&config_path(), &now) {
            Ok(()) => {
                self.written = now;
                self.failing = false;
            }
            Err(e) => {
                if !self.failing {
                    report(&e);
                }
                self.failing = true;
            }
        }
    }
}

/// A named starting point, with the one line that says when to reach for it.
pub struct Preset {
    pub name: &'static str,
    pub description: &'static str,
    pub settings: Settings,
}

pub fn presets() -> Vec<Preset> {
    let flat = Settings {
        gate_on: false,
        comp_on: false,
        deess_on: false,
        eq_on: false,
        hpf_on: false,
        comp_makeup_db: 0.0,
        ..Settings::default()
    };

    vec![
        Preset {
            name: "Flat",
            description: "Your raw microphone \u{2014} the A/B reference",
            settings: flat,
        },
        Preset {
            name: "Broadcast",
            description: "Balanced. Meetings, calls, Discord",
            settings: Settings::default(),
        },
        Preset {
            name: "Podcast (warm)",
            description: "Fuller and closer. Recording with the mic a hand\u{2019}s width away",
            settings: Settings {
                hpf_freq: 70.0,
                gate_threshold_db: -48.0,
                comp_threshold_db: -20.0,
                comp_ratio: 4.0,
                comp_makeup_db: 8.0,
                eq_low_gain_db: 3.0,
                eq_mid_freq: 400.0,
                eq_mid_gain_db: -2.0,
                eq_high_gain_db: 1.5,
                deess_threshold_db: -32.0,
                ..Settings::default()
            },
        },
        Preset {
            name: "Streaming (bright)",
            description: "Cuts through compressed audio and game sound",
            settings: Settings {
                hpf_freq: 100.0,
                gate_threshold_db: -40.0,
                gate_range_db: -60.0,
                comp_threshold_db: -22.0,
                comp_ratio: 5.0,
                comp_attack_ms: 5.0,
                comp_makeup_db: 10.0,
                eq_low_freq: 120.0,
                eq_low_gain_db: -2.0,
                eq_mid_freq: 2500.0,
                eq_mid_gain_db: 2.0,
                eq_high_gain_db: 4.0,
                deess_threshold_db: -34.0,
                deess_amount: 10.0,
                ..Settings::default()
            },
        },
        Preset {
            name: "Noisy room",
            description: "Fans, keyboards, traffic \u{2014} suppressed while you talk, gated between words",
            settings: Settings {
                hpf_freq: 120.0,
                noise_on: true,
                gate_threshold_db: -34.0,
                gate_range_db: -70.0,
                gate_hold_ms: 200.0,
                gate_release_ms: 300.0,
                comp_threshold_db: -16.0,
                comp_ratio: 3.5,
                comp_makeup_db: 6.0,
                ..Settings::default()
            },
        },
    ]
}

/// The preset a fresh install starts from.
pub const DEFAULT_PRESET: &str = "Broadcast";

/// A preset describes the voice, not the rig. Monitoring, the master switch and
/// the input/output gains belong to your setup -- how far away the microphone
/// sits, how hot the interface runs -- so loading a preset must not reset them,
/// and touching them must not make the preset read as "Custom". Both rules come
/// from this one function.
pub fn preset_over(current: &Settings, preset: &Settings) -> Settings {
    Settings {
        enabled: current.enabled,
        monitor_on: current.monitor_on,
        monitor_gain_db: current.monitor_gain_db,
        input_gain_db: current.input_gain_db,
        output_gain_db: current.output_gain_db,
        ..preset.clone()
    }
}

pub fn matches_preset(current: &Settings, preset: &Settings) -> bool {
    &preset_over(current, preset) == current
}

pub fn active_preset(current: &Settings) -> Option<&'static str> {
    presets()
        .into_iter()
        .find(|preset| matches_preset(current, &preset.settings))
        .map(|preset| preset.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn writing_keeps_a_symlinked_file_a_symlink() {
        let dir = std::env::temp_dir().join(format!("vocalis-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (real, link) = (dir.join("real.json"), dir.join("config.json"));
        std::fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        write(&link, "new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_noisy_room_preset_suppresses_noise() {
        let noisy = presets().into_iter().find(|p| p.name == "Noisy room").unwrap();
        assert!(noisy.settings.noise_on);
    }

    #[test]
    fn loading_a_preset_leaves_the_session_alone() {
        let listening = Settings {
            monitor_on: true,
            monitor_gain_db: -3.0,
            enabled: true,
            input_gain_db: 8.0,
            output_gain_db: -2.5,
            ..Settings::default()
        };
        for preset in presets() {
            let name = preset.name;
            let preset = preset.settings;
            let applied = preset_over(&listening, &preset);
            assert!(applied.monitor_on, "{name} switched monitoring off");
            assert_eq!(applied.monitor_gain_db, -3.0, "{name} moved the monitor level");
            assert!(applied.enabled, "{name} bypassed processing");
            assert_eq!(applied.input_gain_db, 8.0, "{name} reset the input gain");
            assert_eq!(applied.output_gain_db, -2.5, "{name} reset the output gain");
            assert_eq!(applied.comp_ratio, preset.comp_ratio, "{name} did not load");
            assert!(matches_preset(&applied, &preset), "{name} reads as Custom right after loading");
        }
    }
}
