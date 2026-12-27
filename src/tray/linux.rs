//! Status-notifier tray icon. It only flips atomics; the GTK timer in `ui` picks
//! the changes up on the main thread, so no widget is ever touched from here.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use ksni::blocking::TrayMethods;

use super::{preset_entries, Requests, APP_ID, RELOAD_EVERY};
use crate::cli::Command;
use crate::params::{Atomizable, Params};
use crate::user_presets::{self, UserPreset};

const ICON: &str = "co.dumitres.Vocalis-symbolic";

pub struct VocalisTray {
    params: Arc<Params>,
    requests: Arc<Requests>,
    presets_dir: PathBuf,
}

impl VocalisTray {
    fn preset_menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;

        preset_entries(&user_presets::all(&self.presets_dir), &self.params)
            .into_iter()
            .map(|(name, checked)| {
                CheckmarkItem {
                    // A single underscore would mark an access key.
                    label: name.replace('_', "__"),
                    checked,
                    activate: Box::new(move |this: &mut Self| {
                        Command::Preset(name.clone()).run(&this.params, &this.presets_dir);
                    }),
                    ..Default::default()
                }
                .into()
            })
            .collect()
    }
}

impl ksni::Tray for VocalisTray {
    fn id(&self) -> String {
        APP_ID.into()
    }

    fn title(&self) -> String {
        "Vocalis".into()
    }

    fn icon_name(&self) -> String {
        ICON.into()
    }

    /// Monochrome by design: the icon ships as a symbolic asset and the tray
    /// recolours it to match the panel.
    fn icon_theme_path(&self) -> String {
        icon_theme_path()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.requests.show.store(true, Ordering::Relaxed);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;

        vec![
            StandardItem {
                label: "Show Vocalis".into(),
                activate: Box::new(|this: &mut Self| this.requests.show.store(true, Ordering::Relaxed)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: "Processing".into(),
                checked: <bool as Atomizable>::get(&self.params.enabled),
                activate: Box::new(|this: &mut Self| {
                    let now = <bool as Atomizable>::get(&this.params.enabled);
                    <bool as Atomizable>::set(&this.params.enabled, !now);
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Hear myself".into(),
                checked: <bool as Atomizable>::get(&self.params.monitor_on),
                activate: Box::new(|this: &mut Self| {
                    let now = <bool as Atomizable>::get(&this.params.monitor_on);
                    <bool as Atomizable>::set(&this.params.monitor_on, !now);
                }),
                ..Default::default()
            }
            .into(),
            SubMenu { label: "Presets".into(), submenu: self.preset_menu(), ..Default::default() }.into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit-symbolic".into(),
                activate: Box::new(|this: &mut Self| this.requests.quit.store(true, Ordering::Relaxed)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn in_flatpak() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
}

/// Where the tray host should look for the symbolic icon. Installed apps get it
/// from the theme; a `cargo run` from the checkout gets it from `data/icons`.
fn icon_theme_path() -> String {
    if in_flatpak() {
        return "/app/share/icons".into();
    }
    let source_icons = concat!(env!("CARGO_MANIFEST_DIR"), "/data/icons");
    if std::path::Path::new(source_icons).is_dir() {
        return source_icons.into();
    }
    String::new()
}

/// Dropping it removes the icon, so the caller must keep it alive.
pub struct Handle {
    tray: ksni::blocking::Handle<VocalisTray>,
    params: Arc<Params>,
    presets_dir: PathBuf,
    presets: RefCell<Vec<UserPreset>>,
    syncs: Cell<u32>,
    shown: RefCell<Shown>,
}

/// Everything in the menu that can change.
#[derive(PartialEq)]
struct Shown {
    enabled: bool,
    monitor_on: bool,
    presets: Vec<(String, bool)>,
}

fn shown(params: &Params, presets: &[UserPreset]) -> Shown {
    Shown {
        enabled: <bool as Atomizable>::get(&params.enabled),
        monitor_on: <bool as Atomizable>::get(&params.monitor_on),
        presets: preset_entries(presets, params),
    }
}

impl Handle {
    /// The menu is only rebuilt when asked to, so it would otherwise miss
    /// whatever is changed in the window or the preset folder.
    pub fn sync(&self) {
        self.syncs.set(self.syncs.get().wrapping_add(1));
        if self.syncs.get() % RELOAD_EVERY == 0 {
            self.presets.replace(user_presets::all(&self.presets_dir));
        }

        let now = shown(&self.params, &self.presets.borrow());
        if *self.shown.borrow() != now {
            self.shown.replace(now);
            self.tray.update(|_| {});
        }
    }
}

/// Returns the tray handle; dropping it removes the icon, so keep it alive.
pub fn spawn(params: Arc<Params>, requests: Arc<Requests>, presets_dir: PathBuf) -> Option<Handle> {
    let tray = VocalisTray { params: params.clone(), requests, presets_dir: presets_dir.clone() };
    match tray.disable_dbus_name(in_flatpak()).spawn() {
        Ok(tray) => {
            let presets = user_presets::all(&presets_dir);
            let shown = RefCell::new(shown(&params, &presets));
            Some(Handle {
                tray,
                params,
                presets_dir,
                presets: RefCell::new(presets),
                syncs: Cell::new(0),
                shown,
            })
        }
        Err(e) => {
            eprintln!("vocalis: no system tray available: {e}");
            None
        }
    }
}
