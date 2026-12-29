//! The tray icon. It only flips atomics; the loop in `main` picks the changes up
//! on the UI thread.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::spawn;

#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(not(target_os = "linux"))]
pub use native::spawn;

use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::matches_preset;
use crate::params::Params;
use crate::user_presets::UserPreset;

pub const APP_ID: &str = "co.dumitres.Vocalis";

/// How many syncs, 50ms apart, between looks at the preset folder.
const RELOAD_EVERY: u32 = 20;

/// The preset menu as it should read: names in order, the one in use ticked.
fn preset_entries(presets: &[UserPreset], params: &Params) -> Vec<(String, bool)> {
    let now = params.snapshot();
    let active = presets.iter().position(|preset| matches_preset(&now, &preset.settings));
    presets
        .iter()
        .enumerate()
        .map(|(index, preset)| (preset.name.clone(), active == Some(index)))
        .collect()
}

/// Set by the tray, consumed by the loop in `main`.
#[derive(Debug, Default)]
pub struct Requests {
    pub show: AtomicBool,
    pub quit: AtomicBool,
}

impl Requests {
    pub fn take_show(&self) -> bool {
        self.show.swap(false, Ordering::Relaxed)
    }
    pub fn take_quit(&self) -> bool {
        self.quit.swap(false, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    // `use super::*` could bring in gpui's `test`, so name the built-in one.
    use core::prelude::v1::test;

    use super::*;
    use crate::params::Settings;
    use crate::user_presets;

    #[test]
    fn only_the_preset_in_use_is_ticked() {
        let presets = user_presets::all(std::path::Path::new("/nonexistent"));
        let entries = preset_entries(&presets, &Params::new(&Settings::default()));
        let ticked: Vec<_> = entries.iter().filter(|(_, on)| *on).map(|(name, _)| name.as_str()).collect();
        assert_eq!(ticked, ["Broadcast"]);
        assert_eq!(entries[0].0, "Flat");
    }
}
