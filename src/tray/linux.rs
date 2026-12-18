//! Status-notifier tray icon. It only flips atomics; the GTK timer in `ui` picks
//! the changes up on the main thread, so no widget is ever touched from here.

use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use ksni::blocking::TrayMethods;

use super::{Requests, APP_ID};
use crate::params::{Atomizable, Params};

const ICON: &str = "co.dumitres.Vocalis-symbolic";

pub struct VocalisTray {
    params: Arc<Params>,
    requests: Arc<Requests>,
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
    shown: Cell<(bool, bool)>,
}

impl Handle {
    /// The menu is only rebuilt when asked to, so its ticks would otherwise miss
    /// whatever is switched in the window.
    pub fn sync(&self) {
        let now = ticks(&self.params);
        if self.shown.replace(now) != now {
            self.tray.update(|_| {});
        }
    }
}

fn ticks(params: &Params) -> (bool, bool) {
    (<bool as Atomizable>::get(&params.enabled), <bool as Atomizable>::get(&params.monitor_on))
}

/// Returns the tray handle; dropping it removes the icon, so keep it alive.
pub fn spawn(params: Arc<Params>, requests: Arc<Requests>) -> Option<Handle> {
    let tray = VocalisTray { params: params.clone(), requests };
    match tray.disable_dbus_name(in_flatpak()).spawn() {
        Ok(tray) => Some(Handle { tray, shown: Cell::new(ticks(&params)), params }),
        Err(e) => {
            eprintln!("vocalis: no system tray available: {e}");
            None
        }
    }
}
