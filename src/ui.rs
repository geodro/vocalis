//! The window. Every control writes straight into the atomic `Params` the audio
//! thread reads, so moving a slider is audible on the next block. Changes made
//! elsewhere (a preset, the tray) come back the same way: `refresh` compares the
//! sliders with `Params` and moves the ones that drifted.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, IndexPath, Sizable as _, Theme, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::audio::DeviceInfo;
use crate::config::{active_preset, matches_preset, preset_over, presets, Preset, DEFAULT_PRESET};
use crate::desktop_colors::DesktopColors;
use crate::layout::{knobs, peak_to_fill, Knob, Row, Section, CHAIN, INPUT, MONITOR};
use crate::font_size::{scaled, Change, FontSize};
use crate::params::{Atomizable, Params};
use crate::themes::{Look, Selected, CHOICES};
use crate::tray::APP_ID;
use crate::update::{self, State};
use crate::{autostart, Shared};

/// For desktops that do not report an accent colour.
const FALLBACK_ACCENT: u32 = 0x2ea043;
const CONTROL_WIDTH: Pixels = px(240.);
/// The scrollbar thumb while pointed at or dragged; at rest it keeps the
/// library's 6px.
const SCROLLBAR_WIDE: Pixels = px(12.);
/// How long the thumb takes to widen or narrow; the library's own is 300ms.
const SCROLLBAR_EXPAND: Duration = Duration::from_millis(100);

/// A single row framed like the sections below it.
fn group(row: AnyElement, cx: &App) -> AnyElement {
    div()
        .rounded_xl()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().group_box)
        .child(row)
        .into_any_element()
}

/// Always visible, so there is something to aim at before scrolling.
fn scrollbar(handle: &ScrollHandle) -> Scrollbar {
    Scrollbar::vertical(handle)
        .mode(ScrollbarMode::Always)
        .viewport_from_layout()
        // No inset: a pointer pushed against the window edge must hit the thumb.
        .styles(|styles| {
            styles
                .thumb(|thumb| thumb.inset(px(0.)))
                .thumb_hover(|thumb| thumb.width(SCROLLBAR_WIDE).inset(px(0.)))
                .thumb_active(|thumb| thumb.width(SCROLLBAR_WIDE).inset(px(0.)))
        })
}

/// The room on the primary display, without panels and taskbars.
fn screen_space(cx: &App) -> Option<Size<Pixels>> {
    cx.primary_display().map(|display| display.visible_bounds().size)
}

/// The full chain fits at 860 tall, but a laptop or a small Windows screen has
/// less; centred anyway, the titlebar would then sit above the top edge where
/// the window can no longer be moved or closed.
fn initial_size(screen: Option<Size<Pixels>>) -> Size<Pixels> {
    // Room for a titlebar the system adds outside our content.
    const FRAME: Pixels = px(48.);
    let wanted = size(px(720.), px(860.));
    let Some(screen) = screen else { return wanted };
    size(wanted.width.min(screen.width), wanted.height.min(screen.height - FRAME))
}

/// Brings the window up, opening it if it was closed.
pub fn show(shared: &Rc<Shared>, cx: &mut App) {
    if let Some(window) = cx.windows().first() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, initial_size(screen_space(cx)), cx)),
        window_min_size: Some(size(px(520.), px(400.))),
        // The desktop's own frame: its buttons, its corners, its theme. Where there
        // is none to be had (GNOME), `header` draws one.
        window_decorations: Some(WindowDecorations::Server),
        titlebar: Some(TitlebarOptions { title: Some("Vocalis".into()), ..Default::default() }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    };
    let shared = shared.clone();
    open_window(options, cx, move |window, cx| {
        cx.new(|cx| VocalisView::new(shared, window, cx))
    })
    .detach_and_log_err(cx);
}

fn apply_theme(window: &mut Window, cx: &mut App) {
    let selected = cx.try_global::<Selected>().copied().unwrap_or(Selected::named(None));
    let look = &selected.0.look;
    match look.mode() {
        Some(mode) => Theme::change(mode, Some(window), cx),
        None => Theme::sync_system_appearance(Some(window), cx),
    }
    let desktop = cx.try_global::<DesktopColors>().copied().unwrap_or_default();
    let font_size = cx.try_global::<FontSize>().copied().unwrap_or(FontSize::new(None));
    Theme::update(cx, |theme| {
        theme.font_size = font_size.pixels();
        // A palette brings all its own colours; the desktop's stay out of it.
        if let Look::Palette(palette) = look {
            palette.paint(theme);
            return;
        }
        let dark = theme.is_dark();
        let colors = &mut theme.colors;
        let accent = desktop.accent.unwrap_or(rgb(FALLBACK_ACCENT).into());
        colors.primary = accent;
        colors.slider_bar = accent;
        colors.slider_thumb = white();
        colors.switch_thumb = white();

        // The desktop's colour scheme is only part of following the desktop.
        if let Some(kde) = desktop.kde.filter(|_| *look == Look::System) {
            colors.background = kde.window;
            // The toolbar continues KWin's title bar, so it fades with it.
            colors.title_bar =
                if window.is_window_active() { kde.titlebar } else { kde.titlebar_inactive };
            colors.group_box = kde.view;
            colors.popover = kde.window;
            colors.foreground = kde.text;
            colors.popover_foreground = kde.text;
            colors.muted_foreground = kde.dim_text;
            colors.border = kde.text.opacity(0.15);
            colors.muted = kde.text.opacity(0.2);
            colors.switch = kde.text.opacity(0.3);
        } else if dark {
            // The stock dark theme is near-black, which loses the cards.
            colors.background = rgb(0x222226).into();
            colors.title_bar = rgb(0x222226).into();
            colors.group_box = rgb(0x343437).into();
            colors.popover = rgb(0x36363a).into();
            colors.border = rgb(0x464649).into();
            colors.muted = rgb(0x505053).into();
            colors.switch = rgb(0x5e5e62).into();
        }
    });

    // Only the Base layer holds the scrollbar's timing, and `Theme::update`
    // rebuilds it, so this has to come after.
    let base = gpui_kit::base::Theme::global_mut(cx);
    let motion = base.scrollbar.motion().with_expand(SCROLLBAR_EXPAND);
    base.scrollbar = base.scrollbar.clone().with_motion(motion);
}

/// An entry of the microphone picker; no name means "whatever the system uses".
#[derive(Clone)]
struct Microphone {
    name: Option<String>,
    label: SharedString,
}

impl SelectItem for Microphone {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.name
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().w_full().cursor_pointer().child(self.label.clone())
    }
}

fn microphones(devices: &[DeviceInfo]) -> Vec<Microphone> {
    let default = Microphone { name: None, label: "System default".into() };
    let found = devices
        .iter()
        .map(|d| Microphone { name: Some(d.name.clone()), label: d.description.clone().into() });
    std::iter::once(default).chain(found).collect()
}

struct VocalisView {
    shared: Rc<Shared>,
    /// In the order `layout::knobs` yields them.
    sliders: Vec<(&'static Knob, Entity<SliderState>)>,
    microphone: Entity<SelectState<Vec<Microphone>>>,
    devices: Vec<DeviceInfo>,
    autostart: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl VocalisView {
    fn new(shared: Rc<Shared>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(FontSize::new(shared.config.borrow().font_size));
        cx.set_global(Selected::named(shared.config.borrow().theme.as_deref()));
        apply_theme(window, cx);
        let mut subscriptions = vec![
            cx.observe_window_appearance(window, |_, window, cx| apply_theme(window, cx)),
            cx.observe_window_activation(window, |_, window, cx| apply_theme(window, cx)),
            cx.observe_global_in::<DesktopColors>(window, |_, window, cx| apply_theme(window, cx)),
            cx.observe_keystrokes(|view, event, window, cx| {
                let keystroke = &event.keystroke;
                if !keystroke.modifiers.secondary(cx) {
                    return;
                }
                if let Some(change) = Change::from_key(&keystroke.key) {
                    view.change_font_size(change, window, cx);
                }
            }),
        ];

        let mut sliders = Vec::new();
        for knob in knobs() {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(knob.min)
                    .max(knob.max)
                    .step(knob.step)
                    .default_value(knob_value(knob, &shared.params))
            });
            subscriptions.push(cx.subscribe(&slider, |view, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    <f32 as Atomizable>::set((knob.slot)(&view.shared.params), value.end());
                    cx.notify();
                }
            }));
            sliders.push((knob, slider));
        }

        let devices = shared.engine.devices();
        let items = microphones(&devices);
        let selected = {
            let target = &shared.config.borrow().capture_target;
            items.iter().position(|m| &m.name == target)
        };
        let microphone = cx.new(|cx| {
            SelectState::new(items, selected.map(|row| IndexPath::default().row(row)), window, cx)
        });
        subscriptions.push(cx.subscribe(&microphone, |view, _, event, _| {
            let SelectEvent::Confirm(Some(target)) = event else { return };
            view.pick_microphone(target.clone());
        }));

        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                // Fails once the window is gone, which is when to stop.
                if view.update_in(cx, |view, window, cx| view.refresh(window, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();

        Self {
            shared,
            sliders,
            microphone,
            devices,
            autostart: autostart::is_enabled(),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (knob, slider) in &self.sliders {
            let value = knob_value(knob, &self.shared.params);
            if slider.read(cx).value().end() != value {
                slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
            }
        }

        let devices = self.shared.engine.devices();
        if devices != self.devices {
            let target = self.shared.config.borrow().capture_target.clone();
            self.microphone.update(cx, |select, cx| {
                select.set_items(microphones(&devices), window, cx);
                // An unplugged microphone selects nothing and shows the placeholder.
                select.set_selected_value(&target, window, cx);
            });
            self.devices = devices;
        }
        cx.notify();
    }

    fn pick_microphone(&self, target: Option<String>) {
        if self.shared.config.borrow().capture_target == target {
            return;
        }
        self.shared.config.borrow_mut().capture_target = target.clone();
        self.shared.engine.set_capture_target(target);
    }

    fn set_autostart(&mut self, wanted: bool, cx: &mut Context<Self>) {
        self.autostart = wanted;
        cx.notify();
        cx.spawn(async move |view, cx| {
            // Never lie about it: the switch ends up where the system really is.
            let actual = match autostart::set(wanted).await {
                Ok(actual) => actual,
                Err(e) => {
                    eprintln!("vocalis: cannot change the autostart entry: {e:#}");
                    autostart::is_enabled()
                }
            };
            let _ = view.update(cx, |view, cx| {
                view.autostart = actual;
                cx.notify();
            });
        })
        .detach();
    }

    fn param_switch(
        &self,
        id: &'static str,
        slot: fn(&Params) -> &std::sync::atomic::AtomicBool,
        cx: &mut Context<Self>,
    ) -> Switch {
        Switch::new(id)
            .with_size(cx.global::<FontSize>().switch_size())
            .accessibility_label(id)
            .cursor_pointer()
            .checked(<bool as Atomizable>::get(slot(&self.shared.params)))
            .on_change(cx.listener(move |view, on: &bool, _, cx| {
                <bool as Atomizable>::set(slot(&view.shared.params), *on);
                cx.notify();
            }))
    }

    fn set_theme(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        cx.set_global(Selected::named(Some(name)));
        self.shared.config.borrow_mut().theme = Some(name.to_string());
        apply_theme(window, cx);
        cx.notify();
    }

    fn theme_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();

        Button::new("theme")
            .cursor_pointer()
            .ghost()
            .label("Theme")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| {
                let zoomed = |length| scaled(length).to_pixels(window.rem_size());
                let current = cx.global::<Selected>().0.name;
                let menu = menu.min_w(zoomed(px(200.))).max_h(zoomed(px(360.))).scrollable(true);

                CHOICES.iter().fold(menu, |menu, choice| {
                    let view = view.clone();
                    let item = PopupMenuItem::element(|_, _| {
                        div().w_full().cursor_pointer().child(choice.name)
                    })
                        .checked(choice.name == current)
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |view, cx| view.set_theme(choice.name, window, cx));
                        });
                    menu.item(item)
                })
            })
    }

    fn change_font_size(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let size = cx.global::<FontSize>().changed(change);
        cx.set_global(size);
        self.shared.config.borrow_mut().font_size = Some(size.0);
        apply_theme(window, cx);
        cx.notify();
    }

    fn font_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, label: &'static str, tooltip: &'static str, change| {
            Button::new(id)
                .cursor_pointer()
                .ghost()
                .label(label)
                .tooltip(tooltip)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.change_font_size(change, window, cx);
                }))
        };

        h_flex()
            .mr_3()
            .child(button("font-smaller", "A\u{2212}", "Smaller text (Ctrl -)", Change::Smaller))
            .child(button("font-bigger", "A+", "Bigger text (Ctrl +)", Change::Bigger))
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let current = active_preset(&self.shared.params.snapshot()).unwrap_or("Custom");
        let shared = self.shared.clone();
        let presets = Button::new("presets")
            .cursor_pointer()
            .label(current)
            .dropdown_caret(true)
            .tooltip("Presets")
            .dropdown_menu(move |menu, window, _| {
                let width = scaled(px(300.)).to_pixels(window.rem_size());
                preset_menu(menu, width, &shared)
            });
        let presets = h_flex()
            .flex_wrap()
            .gap_2()
            .child(presets)
            .child(self.theme_button(cx));
        let processing = h_flex()
            .gap_2()
            .child(self.font_buttons(cx))
            .child(div().text_sm().child("Processing"))
            .child(self.param_switch("Processing", |p| &p.enabled, cx));

        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        // Zoomed in or narrow, the controls no longer fit in the title bar.
        let roomy = window.viewport_size().width >= scaled(px(680.)).to_pixels(window.rem_size());
        let title = || div().font_weight(FontWeight::BOLD).child("Vocalis");

        if client && roomy {
            return TitleBar::new()
                .h(scaled(px(48.)))
                .child(presets)
                .child(title())
                .child(processing.pr_3())
                .into_any_element();
        }

        let toolbar = h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .justify_between()
            .px_4()
            .py_2()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(presets)
            .child(processing);

        if client {
            return v_flex()
                .flex_shrink_0()
                .child(TitleBar::new().h(scaled(px(48.))).child(title()))
                .child(toolbar)
                .into_any_element();
        }
        toolbar.into_any_element()
    }

    fn section(
        &self,
        section: &'static Section,
        description: Option<&'static str>,
        extra_rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let switch = section.switch.map(|slot| self.param_switch(section.title, slot, cx));
        let mut rows = extra_rows;
        rows.extend(section.rows.iter().map(|r| self.row(r, cx)));

        let border = cx.theme().border;
        let card = v_flex()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(cx.theme().group_box)
            .children(rows.into_iter().enumerate().map(|(index, content)| {
                div().when(index > 0, |row| row.border_t_1().border_color(border)).child(content)
            }));

        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(div().font_weight(FontWeight::BOLD).child(section.title))
                    .children(switch),
            )
            .children(description.map(|text| {
                div().text_sm().text_color(cx.theme().muted_foreground).child(text)
            }))
            .child(card)
    }

    fn row(&self, row: &'static Row, cx: &mut Context<Self>) -> AnyElement {
        match row {
            Row::Knob(knob) => self.knob_row(knob, cx),
            Row::Level(title, peak) => {
                let fill = peak_to_fill(peak(&self.shared.meters));
                let bar = div()
                    .w(scaled(CONTROL_WIDTH))
                    .max_w_full()
                    .h_2()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(cx.theme().muted)
                    .child(div().h_full().w(relative(fill)).rounded_full().bg(cx.theme().primary));
                labelled(title, None, bar, cx)
            }
            Row::GainReduction(reduction) => {
                let text = format!("{:.1} dB", reduction(&self.shared.meters));
                labelled("Gain reduction", None, value_label(text, cx), cx)
            }
        }
    }

    fn knob_row(&self, knob: &'static Knob, cx: &App) -> AnyElement {
        let (_, slider) = self
            .sliders
            .iter()
            .find(|(candidate, _)| std::ptr::eq(*candidate, knob))
            .expect("every knob in the layout gets a slider");
        let track = div()
            .w(scaled(CONTROL_WIDTH))
            .min_w_0()
            .cursor_pointer()
            .debug_selector(|| knob.title.into())
            .child(Slider::new(slider).accessibility_label(knob.title));
        let control = h_flex()
            .max_w_full()
            .gap_2()
            .child(track)
            .child(value_label(knob.format(knob_value(knob, &self.shared.params)), cx));
        labelled(knob.title, None, control, cx)
    }

    /// Tells the user which microphone to pick elsewhere, or what is still missing.
    fn published_row(&self, cx: &App) -> AnyElement {
        let row = match self.shared.engine.published_as() {
            Some(name) => {
                let name = div().text_color(cx.theme().muted_foreground).child(name);
                labelled("In your other apps, pick", None, name, cx)
            }
            #[cfg(not(target_os = "linux"))]
            None => missing_cable_row(cx),
            // Linux publishes the microphone itself, so nothing can be missing.
            #[cfg(target_os = "linux")]
            None => return div().into_any_element(),
        };
        group(row, cx)
    }

    fn update_row(&self, cx: &App) -> Option<AnyElement> {
        let state = self.shared.update.lock().ok()?.clone();
        let row = match state {
            State::Available(release) => {
                let shared = self.shared.clone();
                let button = Button::new("update")
                    .cursor_pointer()
                    .primary()
                    .label("Update and restart")
                    .on_click(move |_, _, _| update::install(&shared.update));
                labelled(&format!("Vocalis {} is available", release.version), None, button, cx)
            }
            State::Installing(release) => {
                labelled(&format!("Installing Vocalis {}\u{2026}", release.version), None, div(), cx)
            }
            State::Failed(release, error) => {
                let shared = self.shared.clone();
                let button = Button::new("update")
                    .cursor_pointer()
                    .label("Try again")
                    .on_click(move |_, _, _| update::install(&shared.update));
                let title = format!("Vocalis {} could not be installed", release.version);
                labelled(&title, Some(&error), button, cx)
            }
            State::UpToDate | State::Done => return None,
        };
        Some(group(row, cx))
    }

    fn input_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let picker = div().w(scaled(px(300.))).max_w_full().cursor_pointer().child(
            Select::new(&self.microphone)
                .accessibility_label("Microphone")
                .placeholder("Not connected"),
        );
        let startup = Switch::new("autostart")
            .with_size(cx.global::<FontSize>().switch_size())
            .accessibility_label("Start with the system")
            .cursor_pointer()
            .checked(self.autostart)
            .on_change(cx.listener(|view, on: &bool, _, cx| view.set_autostart(*on, cx)));
        vec![
            labelled("Microphone", Some("Raw device Vocalis listens to"), picker, cx),
            labelled("Start with the system", Some("Runs hidden in the tray at login"), startup, cx),
        ]
    }
}

impl Render for VocalisView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_rows = self.input_rows(cx);
        let hear_myself = self.param_switch("Hear myself", |p| &p.monitor_on, cx);
        let hear_myself = labelled("Hear myself", None, hear_myself, cx);

        let mut sections = vec![
            self.section(&INPUT, None, input_rows, cx).into_any_element(),
            self.section(
                &MONITOR,
                Some("Hear the processed signal on your speakers or headphones while you tweak"),
                vec![hear_myself],
                cx,
            )
            .into_any_element(),
        ];
        for section in CHAIN {
            sections.push(self.section(section, None, Vec::new(), cx).into_any_element());
        }
        sections.insert(0, self.published_row(cx));
        if let Some(row) = self.update_row(cx) {
            sections.insert(0, row);
        }

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.header(window, cx))
            .child(
                // The scrollbar lies over the scroll area, not inside it, or it
                // would scroll away with the content.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("sections")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(v_flex().w_full().max_w(scaled(px(640.))).mx_auto().p_6().gap_6().children(sections)),
                    )
                    .child(div().absolute().inset_0().child(scrollbar(&self.scroll))),
            )
    }
}

#[cfg(not(target_os = "linux"))]
fn missing_cable_row(cx: &App) -> AnyElement {
    use crate::audio::CABLE;
    let button = Button::new("get-cable")
        .cursor_pointer()
        .label(format!("Get {}", CABLE.product))
        .on_click(|_, _, cx| cx.open_url(CABLE.url));
    labelled(
        "Other apps cannot hear Vocalis yet",
        Some("Install this free virtual cable once; Vocalis finds it by itself"),
        button,
        cx,
    )
}

fn knob_value(knob: &Knob, params: &Params) -> f32 {
    <f32 as Atomizable>::get((knob.slot)(params))
}

fn value_label(text: String, cx: &App) -> Div {
    h_flex()
        // Grows with the text: 72px at the default size.
        .w(rems(4.5))
        .justify_end()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

fn labelled(
    title: &str,
    subtitle: Option<&str>,
    control: impl IntoElement,
    cx: &App,
) -> AnyElement {
    h_flex()
        .min_h(scaled(px(52.)))
        // Zoomed in, the control moves under its title rather than off the edge.
        .flex_wrap()
        .px_4()
        .py_2()
        .gap_4()
        .justify_between()
        .child(v_flex().child(title.to_string()).children(subtitle.map(|text| {
            div().text_xs().text_color(cx.theme().muted_foreground).child(text.to_string())
        })))
        .child(control)
        .into_any_element()
}

fn preset_menu(menu: PopupMenu, width: Pixels, shared: &Rc<Shared>) -> PopupMenu {
    let current = shared.params.snapshot();
    presets().into_iter().fold(menu.min_w(width), |menu, preset| {
        let Preset { name, description, settings } = preset;
        let active = matches_preset(&current, &settings);
        let shared = shared.clone();
        let item = PopupMenuItem::element(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            v_flex()
                .w_full()
                .cursor_pointer()
                .py_1()
                .child(h_flex().gap_2().child(name).when(name == DEFAULT_PRESET, |row| {
                    row.child(div().text_xs().text_color(muted).child("Default"))
                }))
                .child(div().text_xs().text_color(muted).child(description))
        })
        .checked(active)
        .on_click(move |_, _, _| {
            shared.params.apply(&preset_over(&shared.params.snapshot(), &settings));
        });
        menu.item(item)
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_fits_a_small_screen_with_its_titlebar() {
        // 1811x1019 at 125%, less the taskbar: the Windows test machine.
        let small = super::initial_size(Some(size(px(1449.), px(777.))));
        assert!(small.height + px(48.) <= px(777.), "{small:?}");
        let large = super::initial_size(Some(size(px(2560.), px(1400.))));
        assert_eq!(large, size(px(720.), px(860.)));
    }

    use std::cell::RefCell;
    use std::sync::Arc;

    // `super::*` brings in gpui's `test`, which expands to a bare `#[test]`.
    use core::prelude::v1::test;
    use gpui_kit::test::TestWindowExt;

    use super::*;
    use crate::audio::Engine;
    use crate::config::Config;
    use crate::params::{Meters, Settings};

    fn device(name: &str) -> DeviceInfo {
        DeviceInfo { name: name.into(), description: format!("{name} microphone") }
    }

    fn open(config: Config, cx: &mut TestAppContext) -> (Rc<Shared>, Entity<VocalisView>, AnyWindowHandle) {
        let shared = Rc::new(Shared {
            params: Arc::new(Params::new(&config.settings)),
            meters: Arc::new(Meters::default()),
            engine: Engine::disconnected(vec![device("a"), device("b")]),
            config: RefCell::new(config),
            update: Default::default(),
        });
        cx.update(gpui_kit::init);
        let opened = cx.update(|cx| {
            let shared = shared.clone();
            open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| VocalisView::new(shared, window, cx))
            })
        });
        cx.run_until_parked();
        let (window, view) = cx.foreground_executor().block_test(opened).unwrap();
        (shared, view, window)
    }

    #[gpui_kit::test]
    fn the_update_button_starts_the_install(cx: &mut TestAppContext) {
        let (shared, _, window) = open(Config::default(), cx);
        *shared.update.lock().unwrap() = State::Available(update::Release::unreachable("9.9.9"));
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                window.click("update", cx);
            })
            .unwrap();
        let state = shared.update.lock().unwrap().clone();
        assert!(matches!(state, State::Installing(_) | State::Failed(..)), "{state:?}");
    }

    #[gpui_kit::test]
    fn a_switch_turns_its_stage_off(cx: &mut TestAppContext) {
        let (shared, _, window) = open(Config::default(), cx);
        window
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                window.click("High-pass filter", cx);
            })
            .unwrap();
        let expected = Settings { hpf_on: false, ..Settings::default() };
        assert_eq!(shared.params.snapshot(), expected);
    }

    #[gpui_kit::test]
    fn the_preset_menu_loads_what_you_click(cx: &mut TestAppContext) {
        let (shared, _, window) = open(Config::default(), cx);
        let mut window = VisualTestContext::from_window(window, cx);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("presets", cx);
        });
        window.run_until_parked();
        // First entry of the menu: "Flat".
        window.simulate_keystrokes("down enter");
        window.run_until_parked();
        assert_eq!(active_preset(&shared.params.snapshot()), Some("Flat"));
    }

    #[gpui_kit::test]
    fn loading_a_preset_moves_the_sliders(cx: &mut TestAppContext) {
        let (shared, view, window) = open(Config::default(), cx);
        let podcast = presets().into_iter().find(|p| p.name == "Podcast (warm)").unwrap();
        shared.params.apply(&podcast.settings);
        window
            .update(cx, |_, window, cx| view.update(cx, |view, cx| view.refresh(window, cx)))
            .unwrap();
        view.read_with(cx, |view, cx| {
            for (knob, slider) in &view.sliders {
                assert_eq!(slider.read(cx).value().end(), knob_value(knob, &shared.params), "{}", knob.title);
            }
        });
        assert_eq!(shared.params.snapshot(), podcast.settings, "syncing must not write back");
    }

    #[gpui_kit::test]
    fn moving_a_slider_reaches_the_audio_thread(cx: &mut TestAppContext) {
        let (shared, view, _) = open(Config::default(), cx);
        let slider = view.read_with(cx, |view, _| {
            view.sliders.iter().find(|(knob, _)| knob.title == "Cutoff").unwrap().1.clone()
        });
        slider.update(cx, |_, cx| cx.emit(SliderEvent::Change(120.0.into())));
        cx.run_until_parked();
        assert_eq!(shared.params.snapshot().hpf_freq, 120.0);
    }

    #[gpui_kit::test]
    fn the_text_size_follows_the_buttons_and_shortcuts(cx: &mut TestAppContext) {
        let (shared, _, window) = open(Config::default(), cx);
        let mut window = VisualTestContext::from_window(window, cx);
        let size = |window: &mut VisualTestContext| {
            window.run_until_parked();
            window.update(|window, cx| {
                window.render_frame(cx);
                window.rem_size()
            })
        };
        assert_eq!(size(&mut window), px(16.));

        window.update(|window, cx| window.click("font-bigger", cx));
        assert_eq!(size(&mut window), px(18.));
        assert_eq!(shared.config.borrow().font_size, Some(18.));

        window.simulate_keystrokes("secondary-- secondary--");
        assert_eq!(size(&mut window), px(14.));

        window.simulate_keystrokes("secondary-0");
        assert_eq!(size(&mut window), px(16.));
    }

    #[gpui_kit::test]
    fn the_saved_text_size_is_restored(cx: &mut TestAppContext) {
        let config = Config { font_size: Some(20.), ..Config::default() };
        let (_, _, window) = open(config, cx);
        let size = window.update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.rem_size()
        });
        assert_eq!(size.unwrap(), px(20.));
    }

    #[gpui_kit::test]
    fn at_the_largest_size_nothing_leaves_a_narrow_window(cx: &mut TestAppContext) {
        let config = Config { font_size: Some(32.), ..Config::default() };
        let (_, _, window) = open(config, cx);
        let mut window = VisualTestContext::from_window(window, cx);
        // The smallest width the window allows.
        let width = px(520.);
        window.simulate_resize(size(width, px(860.)));
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));

        for knob in knobs() {
            let bounds = window.debug_bounds(knob.title).unwrap();
            assert!(bounds.size.width > px(0.), "{} vanished", knob.title);
            assert!(bounds.right() <= width, "{}: {bounds:?}", knob.title);
        }
        for id in ["High-pass filter", "Hear myself", "autostart", "Processing", "font-bigger"] {
            let bounds = window.update(|window, _| window.find(id).bounds());
            assert!(bounds.left() >= px(0.) && bounds.right() <= width, "{id}: {bounds:?}");
        }
    }

    #[gpui_kit::test]
    fn a_theme_picked_from_the_menu_is_applied_and_remembered(cx: &mut TestAppContext) {
        let (shared, _, window) = open(Config::default(), cx);
        let mut window = VisualTestContext::from_window(window, cx);
        window.update(|window, cx| {
            window.render_frame(cx);
            window.click("theme", cx);
        });
        window.run_until_parked();
        // The third entry of the menu: "Dark".
        window.simulate_keystrokes("down down down enter");
        window.run_until_parked();

        assert_eq!(shared.config.borrow().theme.as_deref(), Some("Dark"));
        assert!(window.update(|_, cx| cx.theme().is_dark()));
    }

    #[gpui_kit::test]
    fn the_saved_theme_is_restored_and_can_be_left(cx: &mut TestAppContext) {
        let config = Config { theme: Some("Gruvbox Dark".into()), ..Config::default() };
        let (_, view, window) = open(config, cx);
        let background = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().background);
        assert_eq!(background(cx), rgb(0x282828).into());

        window
            .update(cx, |_, window, cx| view.update(cx, |view, cx| view.set_theme("Light", window, cx)))
            .unwrap();
        assert_ne!(background(cx), rgb(0x282828).into(), "the palette stayed behind");
        assert!(!cx.update(|cx| cx.theme().is_dark()));
    }

    #[gpui_kit::test]
    fn picking_a_microphone_is_remembered(cx: &mut TestAppContext) {
        let (shared, view, _) = open(Config::default(), cx);
        let picker = view.read_with(cx, |view, _| view.microphone.clone());
        picker.update(cx, |_, cx| cx.emit(SelectEvent::Confirm(Some(Some("b".to_string())))));
        cx.run_until_parked();
        assert_eq!(shared.config.borrow().capture_target.as_deref(), Some("b"));
    }

    #[gpui_kit::test]
    fn an_unplugged_microphone_is_not_forgotten(cx: &mut TestAppContext) {
        let config = Config { capture_target: Some("gone".into()), ..Config::default() };
        let (shared, view, _) = open(config, cx);
        let picker = view.read_with(cx, |view, _| view.microphone.clone());
        assert!(picker.read_with(cx, |picker, _| picker.selected_value().is_none()));
        assert_eq!(shared.config.borrow().capture_target.as_deref(), Some("gone"));
    }
}
