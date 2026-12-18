//! The colours the desktop is using. Every Linux desktop reports an accent and KDE
//! also publishes its whole colour scheme; elsewhere the built-in ones stand.

#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
pub use portal::watch;

use gpui_kit::{Global, Hsla};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DesktopColors {
    pub accent: Option<Hsla>,
    pub kde: Option<KdeColors>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KdeColors {
    pub window: Hsla,
    pub view: Hsla,
    /// What KWin paints the title bar with, focused and unfocused.
    pub titlebar: Hsla,
    pub titlebar_inactive: Hsla,
    pub text: Hsla,
    pub dim_text: Hsla,
}

impl Global for DesktopColors {}

#[cfg(not(target_os = "linux"))]
pub fn watch(cx: &mut gpui_kit::App) {
    cx.set_global(DesktopColors::default());
}
