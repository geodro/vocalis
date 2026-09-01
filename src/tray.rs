//! Status-notifier tray icon. It only flips atomics; the GTK timer in `ui` picks
//! the changes up on the main thread, so no widget is ever touched from here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ksni::blocking::TrayMethods;

use crate::params::{Atomizable, Params};

pub const APP_ID: &str = "co.dumitres.Vocalis";
const ICON: &str = "co.dumitres.Vocalis-symbolic";

/// Set by the tray thread, consumed by the UI timer.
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

/// Dropping the handle removes the icon, so the caller must keep it alive.
pub type Handle = ksni::blocking::Handle<VocalisTray>;

/// Returns the tray handle; dropping it removes the icon, so keep it alive.
pub fn spawn(params: Arc<Params>, requests: Arc<Requests>) -> Option<Handle> {
    let tray = VocalisTray { params, requests };
    match tray.disable_dbus_name(in_flatpak()).spawn() {
        Ok(handle) => Some(handle),
        Err(e) => {
            eprintln!("vocalis: no system tray available: {e}");
            None
        }
    }
}
