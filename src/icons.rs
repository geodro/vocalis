//! The icon files built into the app.
//!
//! The component library brings only the icons its own widgets draw. Any other
//! icon has to be listed here, or it shows as an empty space.

use std::borrow::Cow;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};

icon_assets!(Ours, [
    ArrowDownToLine,
    ArrowUpFromLine,
    AudioLines,
    Check,
    Copy,
    DoorOpen,
    Download,
    Fan,
    FoldVertical,
    Headphones,
    Info,
    Mic,
    Palette,
    Save,
    Settings2,
    SlidersHorizontal,
    SlidersVertical,
    Trash,
    Volume2,
    ZoomIn,
    ZoomOut,
]);

/// Ours first, then the ones the widgets need.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Ours.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(Ours.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::layout::{CHAIN, INPUT, MONITOR};

    #[test]
    fn every_icon_has_a_file() {
        let sections = [&INPUT, &MONITOR].into_iter().chain(CHAIN);
        for section in sections {
            let path = section.icon.path();
            assert!(Icons.load(&path).unwrap().is_some(), "{} has no icon", section.title);
        }

        // Every icon the interface names, read from its source.
        let source = include_str!("ui.rs");
        for name in source.split("Lucide::").skip(1) {
            let name: String = name.chars().take_while(char::is_ascii_alphanumeric).collect();
            // By line, as a checkout on Windows ends lines with CRLF.
            let entry = format!("{name},");
            let listed = include_str!("icons.rs").lines().any(|line| line.trim() == entry);
            assert!(listed, "add {name} to the list in icons.rs");
        }
    }
}
