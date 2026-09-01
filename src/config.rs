//! Persistence: the current knob positions plus the chosen microphone, and the
//! handful of built-in presets.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::params::Settings;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub capture_target: Option<String>,
}

fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("vocalis").join("config.json")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(config_path())
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(dir) = path.parent() {
            if std::fs::create_dir_all(dir).is_err() {
                return;
            }
        }
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, raw);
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
            description: "Fans, keyboards, traffic \u{2014} the gate does the work",
            settings: Settings {
                hpf_freq: 120.0,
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
