//! Zoom, by way of the size of the text: whatever is measured in rems grows and
//! shrinks along with it.

use gpui_kit::component::Size;
use gpui_kit::{px, rems, Global, Pixels, Rems};

const DEFAULT: f32 = 16.;
const SMALLEST: f32 = 12.;
/// Twice the default.
const LARGEST: f32 = 32.;
const STEP: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Smaller,
    Bigger,
    Reset,
}

impl Change {
    /// The shortcut for this key, pressed with Ctrl (Cmd on macOS).
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "-" => Some(Self::Smaller),
            "=" | "+" => Some(Self::Bigger),
            "0" => Some(Self::Reset),
            _ => None,
        }
    }
}

/// A length given as it looks at the default size, made to follow the zoom.
pub fn scaled(length: Pixels) -> Rems {
    rems(f32::from(length) / DEFAULT)
}

/// The size in use, for whatever repaints the theme.
#[derive(Clone, Copy)]
pub struct FontSize(pub f32);

impl Global for FontSize {}

impl FontSize {
    /// From the saved value, which may be missing or edited by hand.
    pub fn new(saved: Option<f32>) -> Self {
        Self(saved.unwrap_or(DEFAULT).clamp(SMALLEST, LARGEST))
    }

    pub fn changed(self, change: Change) -> Self {
        let size = match change {
            Change::Smaller => self.0 - STEP,
            Change::Bigger => self.0 + STEP,
            Change::Reset => DEFAULT,
        };
        Self::new(Some(size))
    }

    pub fn pixels(self) -> Pixels {
        px(self.0)
    }

    /// Switches are drawn in pixels and come in three sizes only, so this is
    /// as close as they follow.
    pub fn switch_size(self) -> Size {
        match self.0 {
            size if size < DEFAULT => Size::Small,
            size if size < 22. => Size::Medium,
            _ => Size::Large,
        }
    }
}

#[cfg(test)]
mod tests {
    // `use super::*` could bring in gpui's `test`, so name the built-in one.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn stays_within_readable_sizes() {
        let mut size = FontSize::new(None);
        for _ in 0..10 {
            size = size.changed(Change::Bigger);
        }
        assert_eq!(size.0, LARGEST);

        for _ in 0..10 {
            size = size.changed(Change::Smaller);
        }
        assert_eq!(size.0, SMALLEST);

        assert_eq!(size.changed(Change::Reset).0, DEFAULT);
        assert_eq!(FontSize::new(Some(400.)).0, LARGEST);
    }
}
