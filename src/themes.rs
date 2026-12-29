//! The themes on offer: the desktop's own look, plain light and dark, and a set
//! of palettes familiar from code editors.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{rgb, Global, Hsla};

/// The colours that make a palette; everything else is derived from these.
#[derive(Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Behind everything, the header included.
    background: u32,
    /// The cards and menus.
    surface: u32,
    text: u32,
    dim_text: u32,
    /// Outlines, meter tracks and switches that are off.
    border: u32,
    /// Sliders, meters and switches that are on.
    accent: u32,
}

#[derive(Debug, PartialEq)]
pub enum Look {
    /// Whatever the desktop uses.
    System,
    Light,
    Dark,
    Palette(Palette),
}

#[derive(Debug, PartialEq)]
pub struct Choice {
    pub name: &'static str,
    pub look: Look,
}

macro_rules! palette {
    ($name:literal, $dark:literal, $background:literal, $surface:literal, $text:literal,
     $dim_text:literal, $border:literal, $accent:literal) => {
        Choice {
            name: $name,
            look: Look::Palette(Palette {
                dark: $dark,
                background: $background,
                surface: $surface,
                text: $text,
                dim_text: $dim_text,
                border: $border,
                accent: $accent,
            }),
        }
    };
}

/// In the order the menu lists them; the first is the default.
pub static CHOICES: &[Choice] = &[
    Choice { name: "System", look: Look::System },
    Choice { name: "Light", look: Look::Light },
    Choice { name: "Dark", look: Look::Dark },
    //       name, dark, background, surface, text, dim text, border, accent
    palette!("Catppuccin Mocha", true, 0x1e1e2e, 0x313244, 0xcdd6f4, 0xa6adc8, 0x45475a, 0xcba6f7),
    palette!("Dracula", true, 0x282a36, 0x343746, 0xf8f8f2, 0xa9b1d0, 0x44475a, 0xbd93f9),
    palette!("Gruvbox Dark", true, 0x282828, 0x32302f, 0xebdbb2, 0xa89984, 0x504945, 0xfabd2f),
    palette!("Gruvbox Light", false, 0xfbf1c7, 0xf2e5bc, 0x3c3836, 0x665c54, 0xd5c4a1, 0xaf3a03),
    palette!("Monokai", true, 0x272822, 0x32332b, 0xf8f8f2, 0xa59f85, 0x49483e, 0xa6e22e),
    palette!("Nord", true, 0x2e3440, 0x3b4252, 0xeceff4, 0xb4bccd, 0x4c566a, 0x88c0d0),
    palette!("Solarized Dark", true, 0x002b36, 0x073642, 0x93a1a1, 0x839496, 0x25505b, 0x268bd2),
    palette!("Solarized Light", false, 0xfdf6e3, 0xeee8d5, 0x586e75, 0x657b83, 0xd3cbb7, 0x268bd2),
    palette!("Tokyo Night", true, 0x1a1b26, 0x24283b, 0xc0caf5, 0x9aa5ce, 0x3b4261, 0x7aa2f7),
];

/// The theme in use, for whatever repaints the window.
#[derive(Clone, Copy)]
pub struct Selected(pub &'static Choice);

impl Global for Selected {}

impl Selected {
    /// From the saved name; one that is missing or unknown means the default.
    pub fn named(saved: Option<&str>) -> Self {
        let found = CHOICES.iter().find(|choice| Some(choice.name) == saved);
        Self(found.unwrap_or(&CHOICES[0]))
    }
}

impl Look {
    /// `None` leaves light or dark to the desktop.
    pub fn mode(&self) -> Option<ThemeMode> {
        let dark = match self {
            Look::System => return None,
            Look::Light => false,
            Look::Dark => true,
            Look::Palette(palette) => palette.dark,
        };
        Some(if dark { ThemeMode::Dark } else { ThemeMode::Light })
    }
}

impl Palette {
    pub fn paint(&self, theme: &mut Theme) {
        let color = |hex: u32| -> Hsla { rgb(hex).into() };
        let colors = &mut theme.colors;

        colors.background = color(self.background);
        colors.title_bar = color(self.background);
        colors.title_bar_border = color(self.border);
        colors.group_box = color(self.surface);
        colors.popover = color(self.surface);

        colors.foreground = color(self.text);
        colors.popover_foreground = color(self.text);
        colors.secondary_foreground = color(self.text);
        colors.muted_foreground = color(self.dim_text);

        colors.border = color(self.border);
        colors.input = color(self.border);
        colors.muted = color(self.border);
        colors.switch = color(self.border);
        colors.secondary = color(self.surface);
        // What a menu entry or a quiet button turns while pointed at.
        colors.accent = color(self.border);
        colors.accent_foreground = color(self.text);
        colors.secondary_hover = color(self.border);
        colors.secondary_active = color(self.border);

        colors.button = color(self.surface);
        colors.button_hover = color(self.border);
        colors.button_active = color(self.border);
        colors.button_foreground = color(self.text);
        colors.button_secondary = color(self.surface);
        colors.button_secondary_hover = color(self.border);
        colors.button_secondary_active = color(self.border);
        colors.button_secondary_foreground = color(self.text);
        colors.button_primary = color(self.accent);
        colors.button_primary_hover = color(self.accent).opacity(0.9);
        colors.button_primary_active = color(self.accent).opacity(0.8);
        colors.button_primary_foreground = color(self.background);

        colors.primary = color(self.accent);
        colors.primary_hover = color(self.accent).opacity(0.9);
        colors.primary_active = color(self.accent).opacity(0.8);
        colors.primary_foreground = color(self.background);
        colors.slider_bar = color(self.accent);
        colors.ring = color(self.accent);
        // On a dark palette the text colour, on a light one the background:
        // either way a pale dot that stands out on the accent.
        let thumb = color(if self.dark { self.text } else { self.background });
        colors.slider_thumb = thumb;
        colors.switch_thumb = thumb;
    }
}

#[cfg(test)]
mod tests {
    // `use super::*` could bring in gpui's `test`, so name the built-in one.
    use core::prelude::v1::test;

    use super::*;

    /// The WCAG contrast ratio between two colours.
    fn contrast(a: u32, b: u32) -> f32 {
        let luminance = |hex: u32| {
            let channel = |shift: u32| {
                let value = ((hex >> shift) & 0xff) as f32 / 255.;
                if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_palette_is_readable() {
        for choice in CHOICES {
            let Look::Palette(palette) = &choice.look else { continue };
            for under in [palette.background, palette.surface] {
                assert!(contrast(palette.text, under) >= 4., "{}: text", choice.name);
                assert!(contrast(palette.dim_text, under) >= 3., "{}: dim text", choice.name);
            }
        }
    }

    #[test]
    fn an_unknown_name_falls_back_to_the_system_theme() {
        assert_eq!(Selected::named(Some("Gone")).0.name, "System");
        assert_eq!(Selected::named(None).0.name, "System");
        assert_eq!(Selected::named(Some("Nord")).0.name, "Nord");
    }
}
