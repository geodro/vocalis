//! Read through the settings portal because it answers the same way inside the
//! Flatpak sandbox and outside it.

use ashpd::desktop::settings::Settings;
use futures_util::StreamExt;
use gpui_kit::{App, Hsla, Rgba};

use super::{DesktopColors, KdeColors};

/// Keeps the `DesktopColors` global current for as long as the app runs.
pub fn watch(cx: &mut App) {
    cx.set_global(DesktopColors::default());
    cx.spawn(async move |cx| {
        if let Err(e) = follow(cx).await {
            eprintln!("vocalis: using built-in colours, the desktop does not share its own: {e}");
        }
    })
    .detach();
}

async fn follow(cx: &mut gpui_kit::AsyncApp) -> ashpd::Result<()> {
    let settings = Settings::new().await?;
    // Subscribed before the first read, so a change in between is not missed.
    let mut changes = std::pin::pin!(settings.receive_setting_changed().await?);
    loop {
        let colors = read(&settings).await;
        cx.update(|cx| {
            if *cx.global::<DesktopColors>() != colors {
                cx.set_global(colors);
            }
        });
        if changes.next().await.is_none() {
            return Ok(());
        }
    }
}

async fn read(settings: &Settings) -> DesktopColors {
    let accent = settings.accent_color().await.ok().and_then(|c| {
        let channels = [c.red(), c.green(), c.blue()];
        // The portal's way of saying "no accent chosen" is an out-of-range colour.
        channels.iter().all(|v| (0.0..=1.0).contains(v)).then(|| opaque(channels.map(|v| v as f32)))
    });
    DesktopColors { accent, kde: read_kde(settings).await }
}

async fn read_kde(settings: &Settings) -> Option<KdeColors> {
    let color = async |group: &str, key: &str| {
        let namespace = format!("org.kde.kdeglobals.{group}");
        let value: String = settings.read(&namespace, key).await.ok()?;
        parse_rgb(&value)
    };
    Some(KdeColors {
        window: color("Colors:Window", "BackgroundNormal").await?,
        view: color("Colors:View", "BackgroundNormal").await?,
        titlebar: color("WM", "activeBackground").await?,
        titlebar_inactive: color("WM", "inactiveBackground").await?,
        text: color("Colors:Window", "ForegroundNormal").await?,
        dim_text: color("Colors:Window", "ForegroundInactive").await?,
    })
}

/// KDE writes colours as `r,g,b` with 0-255 channels, sometimes with an alpha.
fn parse_rgb(value: &str) -> Option<Hsla> {
    let channels: Vec<u8> = value.split(',').map(|c| c.trim().parse().ok()).collect::<Option<_>>()?;
    let [r, g, b, ..] = channels[..] else { return None };
    Some(opaque([r, g, b].map(|c| c as f32 / 255.0)))
}

fn opaque([r, g, b]: [f32; 3]) -> Hsla {
    Rgba { r, g, b, a: 1.0 }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_kde_colours() {
        assert_eq!(parse_rgb("255,0,0"), Some(opaque([1.0, 0.0, 0.0])));
        assert_eq!(parse_rgb("0, 255, 0, 128"), Some(opaque([0.0, 1.0, 0.0])));
    }

    #[test]
    fn rejects_anything_else() {
        for bad in ["", "1,2", "red", "1,2,x", "256,0,0"] {
            assert_eq!(parse_rgb(bad), None, "{bad:?}");
        }
    }
}
