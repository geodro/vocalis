//! Presets the user saved: one JSON file each, named after the preset, so they
//! can be backed up, shared or edited by hand.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::config::presets;
use crate::layout::knobs;
use crate::params::{Atomizable, Params, Settings};

/// What `config::preset_over` leaves alone: it describes the setup rather than
/// the voice, so it has no place in a preset file.
const NOT_SAVED: [&str; 5] = ["enabled", "monitor_on", "monitor_gain_db", "input_gain_db", "output_gain_db"];
const LONGEST_NAME: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct UserPreset {
    pub name: String,
    pub settings: Settings,
}

fn path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

/// The folder is read every second, so each complaint is only made once.
fn report(problem: String) {
    static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

    if SAID.lock().is_ok_and(|mut said| said.insert(problem.clone())) {
        eprintln!("vocalis: {problem}");
    }
}

/// Every readable preset in `dir`, by name. A broken file is reported and
/// skipped, so that one typo does not hide the others.
pub fn load(dir: &Path) -> Vec<UserPreset> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };

    let mut found: Vec<UserPreset> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "json" {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_string();

            match read(&path) {
                Ok(settings) => Some(UserPreset { name, settings }),
                Err(e) => {
                    report(format!("skipping preset {}: {e}", path.display()));
                    None
                }
            }
        })
        .collect();

    found.sort_by_key(|preset| preset.name.to_lowercase());
    found
}

/// The built-in presets followed by the user's own.
pub fn all(dir: &Path) -> Vec<UserPreset> {
    let built_in = presets()
        .into_iter()
        .map(|preset| UserPreset { name: preset.name.into(), settings: preset.settings });
    built_in.chain(load(dir)).collect()
}

/// The preset called `name`, however it is capitalised. Files copied in by
/// hand can differ in capitals alone, so an exact match wins.
pub fn find(dir: &Path, name: &str) -> Option<UserPreset> {
    let mut presets = all(dir);
    let index = presets
        .iter()
        .position(|preset| preset.name == name)
        .or_else(|| presets.iter().position(|preset| same_name(&preset.name, name)))?;
    Some(presets.swap_remove(index))
}

/// A setting the file leaves out keeps its default, and one beyond its slider
/// is pulled back onto it.
fn read(path: &Path) -> io::Result<Settings> {
    let settings: Settings = serde_json::from_str(&fs::read_to_string(path)?)?;
    let params = Params::new(&settings);

    for knob in knobs() {
        let slot = (knob.slot)(&params);
        let value = <f32 as Atomizable>::get(slot);
        <f32 as Atomizable>::set(slot, value.clamp(knob.min, knob.max));
    }

    Ok(params.snapshot())
}

/// Why `name` cannot be used for a preset, if it cannot.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("Give the preset a name")
    } else if name.chars().count() > LONGEST_NAME {
        Some("That name is too long")
    } else if name.starts_with('.') || name.contains(|c: char| c.is_control() || r#"/\<>:"|?*"#.contains(c)) {
        Some(r#"A name cannot start with a dot or contain / \ < > : " | ? *"#)
    } else if presets().iter().any(|preset| preset.name.eq_ignore_ascii_case(name)) {
        Some("A built-in preset already has that name")
    } else {
        None
    }
}

/// Whether two names are one preset. Windows and macOS would give both the same
/// file, so capitals do not count anywhere.
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Writes the voice settings to `name`'s file, replacing what was there.
pub fn save(dir: &Path, name: &str, settings: &Settings) -> io::Result<()> {
    let mut value = json!(settings);
    if let Value::Object(map) = &mut value {
        map.retain(|key, _| !NOT_SAVED.contains(&key.as_str()));
    }

    fs::create_dir_all(dir)?;
    let unfinished = dir.join(format!("{name}.tmp"));
    fs::write(&unfinished, serde_json::to_string_pretty(&value)? + "\n")?;

    // The same name in other capitals is replaced too, not kept beside it.
    for old in load(dir) {
        if old.name != name && same_name(&old.name, name) {
            delete(dir, &old.name)?;
        }
    }

    fs::rename(unfinished, path(dir, name))
}

pub fn delete(dir: &Path, name: &str) -> io::Result<()> {
    fs::remove_file(path(dir, name))
}

#[cfg(test)]
mod tests {
    // `use super::*` could bring in gpui's `test`, so name the built-in one.
    use core::prelude::v1::test;

    use super::*;
    use crate::config::{matches_preset, preset_over};

    /// An empty directory of this test's own.
    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vocalis-presets-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_saved_preset_comes_back_without_the_setup() {
        let dir = scratch("round-trip");
        let settings = Settings { comp_ratio: 7.5, input_gain_db: 9.0, monitor_on: true, ..Settings::default() };
        save(&dir, "Mine", &settings).unwrap();

        let raw = fs::read_to_string(path(&dir, "Mine")).unwrap();
        for key in NOT_SAVED {
            assert!(!raw.contains(&format!("\"{key}\"")), "{key} was saved");
        }

        let loaded = load(&dir);
        assert_eq!(loaded[0].name, "Mine");
        assert!(matches_preset(&preset_over(&settings, &loaded[0].settings), &loaded[0].settings));
        assert_eq!(loaded[0].settings.comp_ratio, 7.5);

        delete(&dir, "Mine").unwrap();
        assert_eq!(load(&dir), []);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_in_other_capitals_replaces_the_preset() {
        let dir = scratch("capitals");
        save(&dir, "Desk", &Settings::default()).unwrap();
        save(&dir, "desk", &Settings::default()).unwrap();

        let names: Vec<String> = load(&dir).into_iter().map(|preset| preset.name).collect();
        assert_eq!(names, ["desk"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hand_written_files_are_tolerated() {
        let dir = scratch("by-hand");
        fs::create_dir_all(&dir).unwrap();
        fs::write(path(&dir, "partial"), r#"{ "comp_ratio": 500 }"#).unwrap();
        fs::write(path(&dir, "broken"), "{ nope").unwrap();
        fs::write(dir.join("notes.txt"), "not a preset").unwrap();

        let loaded = load(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].settings.comp_ratio, 20.0);
        assert_eq!(loaded[0].settings.hpf_freq, Settings::default().hpf_freq);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_that_would_escape_or_shadow_are_refused() {
        for bad in ["", "../up", "a/b", ".hidden", "flat", "what?"] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        assert_eq!(name_problem("My voice (desk)"), None);
    }
}
