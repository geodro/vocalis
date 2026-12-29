//! Windows notification area and macOS menu bar.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::{preset_entries, Requests, RELOAD_EVERY};
use crate::cli::Command;
use crate::params::{Atomizable, Params};
use crate::user_presets::{self, UserPreset};

/// Marks the menu ids that stand for a preset.
const PRESET_ID: &str = "preset:";

/// Raw RGBA, so no image decoder is needed for one picture. The macOS one is a
/// black template the system recolours; the Windows tray does no such thing.
#[cfg(target_os = "macos")]
const ICON: &[u8] = include_bytes!("../../data/icons/tray-macos-64.rgba");
#[cfg(not(target_os = "macos"))]
const ICON: &[u8] = include_bytes!("../../data/icons/tray-windows-64.rgba");
const ICON_SIZE: u32 = 64;

/// Dropping it removes the icon, so the caller must keep it alive.
pub struct Handle {
    _icon: TrayIcon,
    params: Arc<Params>,
    processing: CheckMenuItem,
    monitor: CheckMenuItem,
    presets_dir: PathBuf,
    presets: RefCell<Vec<UserPreset>>,
    preset_menu: Submenu,
    preset_items: RefCell<Vec<(String, CheckMenuItem)>>,
    syncs: Cell<u32>,
}

impl Handle {
    /// The ticks do not follow the window by themselves.
    pub fn sync(&self) {
        let enabled = <bool as Atomizable>::get(&self.params.enabled);
        if self.processing.is_checked() != enabled {
            self.processing.set_checked(enabled);
        }
        let monitor_on = <bool as Atomizable>::get(&self.params.monitor_on);
        if self.monitor.is_checked() != monitor_on {
            self.monitor.set_checked(monitor_on);
        }
        self.sync_presets();
    }

    fn sync_presets(&self) {
        self.syncs.set(self.syncs.get().wrapping_add(1));
        if self.syncs.get() % RELOAD_EVERY == 0 {
            self.presets.replace(user_presets::all(&self.presets_dir));
        }

        let wanted = preset_entries(&self.presets.borrow(), &self.params);
        let mut items = self.preset_items.borrow_mut();

        if !items.iter().map(|(name, _)| name).eq(wanted.iter().map(|(name, _)| name)) {
            while self.preset_menu.remove_at(0).is_some() {}
            items.clear();

            for (name, checked) in &wanted {
                let id = format!("{PRESET_ID}{name}");
                // A single ampersand would mark an access key.
                let label = name.replace('&', "&&");
                let item = CheckMenuItem::with_id(id, label, true, *checked, None);
                if let Err(e) = self.preset_menu.append(&item) {
                    eprintln!("vocalis: cannot list the preset {name}: {e}");
                }
                items.push((name.clone(), item));
            }
        }

        for ((_, item), (_, checked)) in items.iter().zip(&wanted) {
            if item.is_checked() != *checked {
                item.set_checked(*checked);
            }
        }
    }
}

/// Must run on the main thread once the event loop is up.
pub fn spawn(params: Arc<Params>, requests: Arc<Requests>, presets_dir: PathBuf) -> Option<Handle> {
    match build(params, requests, presets_dir) {
        Ok(handle) => Some(handle),
        Err(e) => {
            eprintln!("vocalis: no system tray available: {e:#}");
            None
        }
    }
}

fn build(params: Arc<Params>, requests: Arc<Requests>, presets_dir: PathBuf) -> anyhow::Result<Handle> {
    let show = MenuItem::new("Show Vocalis", true, None);
    let processing = CheckMenuItem::new("Processing", true, <bool as Atomizable>::get(&params.enabled), None);
    let monitor = CheckMenuItem::new("Hear myself", true, <bool as Atomizable>::get(&params.monitor_on), None);
    // Filled in by the first `sync`.
    let preset_menu = Submenu::new("Presets", true);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::with_items(&[
        &show,
        &PredefinedMenuItem::separator(),
        &processing,
        &monitor,
        &preset_menu,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;

    let picture = Icon::from_rgba(ICON.to_vec(), ICON_SIZE, ICON_SIZE)?;
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        // Windows opens the app on a left click; a macOS menu bar item is its menu.
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .with_tooltip("Vocalis");
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(picture);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(picture);
    let icon = builder.build()?;

    let ids = [&show, &quit].map(|item| item.id().clone());
    let toggles = [&processing, &monitor].map(|item| item.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new({
        let (params, requests) = (params.clone(), requests.clone());
        let presets_dir = presets_dir.clone();
        move |event: MenuEvent| {
            if let Some(name) = event.id.0.strip_prefix(PRESET_ID) {
                Command::Preset(name.into()).run(&params, &presets_dir);
                return;
            }
            let toggle = |slot| <bool as Atomizable>::set(slot, !<bool as Atomizable>::get(slot));
            match &event.id {
                id if *id == ids[0] => requests.show.store(true, Ordering::Relaxed),
                id if *id == ids[1] => requests.quit.store(true, Ordering::Relaxed),
                id if *id == toggles[0] => toggle(&params.enabled),
                id if *id == toggles[1] => toggle(&params.monitor_on),
                _ => {}
            }
        }
    })));
    #[cfg(target_os = "windows")]
    open_on_left_click(requests);

    let presets = user_presets::all(&presets_dir);
    Ok(Handle {
        _icon: icon,
        params,
        processing,
        monitor,
        presets_dir,
        presets: RefCell::new(presets),
        preset_menu,
        preset_items: RefCell::default(),
        syncs: Cell::new(0),
    })
}

#[cfg(target_os = "windows")]
fn open_on_left_click(requests: Arc<Requests>) {
    use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left, button_state: MouseButtonState::Up, ..
        } = event
        {
            requests.show.store(true, Ordering::Relaxed);
        }
    }));
}
