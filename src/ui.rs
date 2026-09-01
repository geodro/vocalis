//! The window. Every control writes straight into the atomic `Params` the audio
//! thread reads, so moving a slider is audible on the next block.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use crate::audio::Engine;
use crate::autostart;
use crate::config::{presets, Config, Preset};
use crate::params::{Atomizable, Meters, Params, Settings};
use crate::tray::Requests;

/// Callbacks that push a `Settings` value back into the widgets after a preset load.
type Refreshers = Vec<Box<dyn Fn(&Settings)>>;

fn scale_row(
    group: &adw::PreferencesGroup,
    title: &str,
    min: f64,
    max: f64,
    step: f64,
    unit: &str,
    digits: usize,
    value: f64,
    on_change: impl Fn(f64) + 'static,
) -> gtk::Scale {
    let row = adw::ActionRow::builder().title(title).build();

    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    scale.set_width_request(240);
    scale.set_draw_value(false);
    scale.set_valign(gtk::Align::Center);
    scale.set_value(value);

    let label = gtk::Label::new(None);
    label.set_width_chars(10);
    label.set_xalign(1.0);
    label.add_css_class("dim-label");
    label.add_css_class("numeric");

    let unit = unit.to_string();
    let fmt = move |v: f64| format!("{v:.digits$} {unit}");
    label.set_label(&fmt(value));

    scale.connect_value_changed({
        let label = label.clone();
        move |s| {
            let v = s.value();
            label.set_label(&fmt(v));
            on_change(v);
        }
    });

    row.add_suffix(&scale);
    row.add_suffix(&label);
    group.add(&row);
    scale
}

fn meter_row(group: &adw::PreferencesGroup, title: &str) -> gtk::LevelBar {
    let row = adw::ActionRow::builder().title(title).build();
    let bar = gtk::LevelBar::new();
    bar.set_width_request(240);
    bar.set_valign(gtk::Align::Center);
    row.add_suffix(&bar);
    group.add(&row);
    bar
}

fn gr_label(group: &adw::PreferencesGroup, title: &str) -> gtk::Label {
    let row = adw::ActionRow::builder().title(title).build();
    let label = gtk::Label::new(Some("0.0 dB"));
    label.add_css_class("dim-label");
    label.add_css_class("numeric");
    row.add_suffix(&label);
    group.add(&row);
    label
}

/// dBFS peak -> 0..1 bar fill, with a -60 dB floor.
fn peak_to_fill(peak: f32) -> f64 {
    let db = 20.0 * (peak + 1.0e-9).log10();
    (((db + 60.0) / 60.0) as f64).clamp(0.0, 1.0)
}

macro_rules! section {
    ($refresh:expr, $page:expr, $params:expr, $field:ident, $title:literal) => {{
        let group = adw::PreferencesGroup::builder().title($title).build();
        let sw = gtk::Switch::builder()
            .valign(gtk::Align::Center)
            .active(<bool as Atomizable>::get(&$params.$field))
            .build();
        let p = $params.clone();
        sw.connect_active_notify(move |s| <bool as Atomizable>::set(&p.$field, s.is_active()));
        group.set_header_suffix(Some(&sw));
        $page.add(&group);
        $refresh.push(Box::new(move |s: &Settings| sw.set_active(s.$field)));
        group
    }};
}

macro_rules! knob {
    ($refresh:expr, $group:expr, $params:expr, $field:ident, $title:literal,
     $min:expr, $max:expr, $step:expr, $unit:literal, $digits:expr) => {{
        let p = $params.clone();
        let scale = scale_row(
            &$group,
            $title,
            $min,
            $max,
            $step,
            $unit,
            $digits,
            <f32 as Atomizable>::get(&$params.$field) as f64,
            move |v| <f32 as Atomizable>::set(&p.$field, v as f32),
        );
        $refresh.push(Box::new(move |s: &Settings| scale.set_value(s.$field as f64)));
    }};
}

pub fn build_window(
    app: &adw::Application,
    params: Arc<Params>,
    meters: Arc<Meters>,
    engine: Rc<Engine>,
    config: Rc<RefCell<Config>>,
    requests: Arc<Requests>,
) -> adw::ApplicationWindow {
    let mut refresh: Refreshers = Vec::new();
    let page = adw::PreferencesPage::new();

    // --- Input ---------------------------------------------------------------
    let input = adw::PreferencesGroup::builder().title("Input").build();
    page.add(&input);

    let device_row = adw::ComboRow::builder()
        .title("Microphone")
        .subtitle("Raw device Vocalis listens to")
        .build();
    let device_model = gtk::StringList::new(&[]);
    device_row.set_model(Some(&device_model));
    input.add(&device_row);

    let in_meter = meter_row(&input, "Input level");
    knob!(refresh, input, params, input_gain_db, "Input gain", -24.0, 24.0, 0.5, "dB", 1);

    let startup_row = adw::SwitchRow::builder()
        .title("Start with the system")
        .subtitle("Runs hidden in the tray at login")
        .active(autostart::is_enabled())
        .build();
    // Putting the switch back after a refusal flips `active` again, and without
    // this guard that second notify would fire a second portal request.
    let syncing = Rc::new(Cell::new(false));
    startup_row.connect_active_notify(move |row| {
        if syncing.get() {
            return;
        }
        let wanted = row.is_active();
        let row = row.clone();
        let syncing = syncing.clone();
        glib::spawn_future_local(async move {
            // Never lie about it: the switch ends up where the system really is.
            let actual = match autostart::set(wanted).await {
                Ok(actual) => actual,
                Err(e) => {
                    eprintln!("vocalis: cannot change the autostart entry: {e:#}");
                    autostart::is_enabled()
                }
            };
            if actual != wanted {
                syncing.set(true);
                row.set_active(actual);
                syncing.set(false);
            }
        });
    });
    input.add(&startup_row);

    // --- Monitor -------------------------------------------------------------
    let monitor = adw::PreferencesGroup::builder()
        .title("Monitor")
        .description("Hear the processed signal on your speakers or headphones while you tweak")
        .build();
    page.add(&monitor);

    let monitor_row = adw::SwitchRow::builder()
        .title("Hear myself")
        .active(<bool as Atomizable>::get(&params.monitor_on))
        .build();
    {
        let p = params.clone();
        let engine = engine.clone();
        monitor_row.connect_active_notify(move |r| {
            <bool as Atomizable>::set(&p.monitor_on, r.is_active());
            engine.set_monitor(r.is_active());
        });
    }
    monitor.add(&monitor_row);
    {
        let row = monitor_row.clone();
        refresh.push(Box::new(move |s: &Settings| row.set_active(s.monitor_on)));
    }
    knob!(refresh, monitor, params, monitor_gain_db, "Monitor level", -40.0, 6.0, 0.5, "dB", 1);

    // --- Chain ---------------------------------------------------------------
    let hpf = section!(refresh, page, params, hpf_on, "High-pass filter");
    knob!(refresh, hpf, params, hpf_freq, "Cutoff", 20.0, 300.0, 1.0, "Hz", 0);

    let gate = section!(refresh, page, params, gate_on, "Noise gate");
    knob!(refresh, gate, params, gate_threshold_db, "Threshold", -80.0, 0.0, 0.5, "dB", 1);
    knob!(refresh, gate, params, gate_range_db, "Range", -90.0, 0.0, 1.0, "dB", 0);
    knob!(refresh, gate, params, gate_attack_ms, "Attack", 0.1, 50.0, 0.1, "ms", 1);
    knob!(refresh, gate, params, gate_hold_ms, "Hold", 0.0, 500.0, 5.0, "ms", 0);
    knob!(refresh, gate, params, gate_release_ms, "Release", 5.0, 1000.0, 5.0, "ms", 0);
    let gate_gr = gr_label(&gate, "Gain reduction");

    let comp = section!(refresh, page, params, comp_on, "Compressor");
    knob!(refresh, comp, params, comp_threshold_db, "Threshold", -60.0, 0.0, 0.5, "dB", 1);
    knob!(refresh, comp, params, comp_ratio, "Ratio", 1.0, 20.0, 0.1, ": 1", 1);
    knob!(refresh, comp, params, comp_knee_db, "Knee", 0.0, 24.0, 0.5, "dB", 1);
    knob!(refresh, comp, params, comp_attack_ms, "Attack", 0.5, 100.0, 0.5, "ms", 1);
    knob!(refresh, comp, params, comp_release_ms, "Release", 10.0, 1000.0, 5.0, "ms", 0);
    knob!(refresh, comp, params, comp_makeup_db, "Make-up gain", 0.0, 24.0, 0.5, "dB", 1);
    let comp_gr = gr_label(&comp, "Gain reduction");

    let deess = section!(refresh, page, params, deess_on, "De-esser");
    knob!(refresh, deess, params, deess_freq, "Frequency", 2000.0, 12000.0, 100.0, "Hz", 0);
    knob!(refresh, deess, params, deess_threshold_db, "Threshold", -60.0, 0.0, 0.5, "dB", 1);
    knob!(refresh, deess, params, deess_amount, "Max reduction", 0.0, 24.0, 0.5, "dB", 1);
    let deess_gr = gr_label(&deess, "Gain reduction");

    let eq = section!(refresh, page, params, eq_on, "Equaliser");
    knob!(refresh, eq, params, eq_low_freq, "Low shelf frequency", 40.0, 500.0, 5.0, "Hz", 0);
    knob!(refresh, eq, params, eq_low_gain_db, "Low shelf gain", -18.0, 18.0, 0.5, "dB", 1);
    knob!(refresh, eq, params, eq_mid_freq, "Mid frequency", 200.0, 8000.0, 50.0, "Hz", 0);
    knob!(refresh, eq, params, eq_mid_gain_db, "Mid gain", -18.0, 18.0, 0.5, "dB", 1);
    knob!(refresh, eq, params, eq_mid_q, "Mid width (Q)", 0.2, 8.0, 0.1, "", 2);
    knob!(refresh, eq, params, eq_high_freq, "High shelf frequency", 2000.0, 16000.0, 100.0, "Hz", 0);
    knob!(refresh, eq, params, eq_high_gain_db, "High shelf gain", -18.0, 18.0, 0.5, "dB", 1);

    let limit = section!(refresh, page, params, limit_on, "Limiter");
    knob!(refresh, limit, params, limit_ceiling_db, "Ceiling", -24.0, 0.0, 0.1, "dB", 1);

    let output = adw::PreferencesGroup::builder().title("Output").build();
    page.add(&output);
    knob!(refresh, output, params, output_gain_db, "Output gain", -24.0, 24.0, 0.5, "dB", 1);
    let out_meter = meter_row(&output, "Output level");

    let refresh = Rc::new(refresh);

    // --- Header --------------------------------------------------------------
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new("Vocalis", SUBTITLE)));

    let preset_button = gtk::MenuButton::builder()
        .label(DEFAULT_PRESET)
        .tooltip_text("Presets")
        .build();
    preset_button.set_popover(Some(&preset_popover(&params, &refresh)));
    header.pack_start(&preset_button);

    let bypass = gtk::Switch::builder()
        .valign(gtk::Align::Center)
        .tooltip_text("Processing on/off")
        .active(<bool as Atomizable>::get(&params.enabled))
        .build();
    {
        let p = params.clone();
        bypass.connect_active_notify(move |s| <bool as Atomizable>::set(&p.enabled, s.is_active()));
    }
    header.pack_end(&bypass);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&page));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Vocalis")
        .default_width(720)
        .default_height(860)
        .content(&toolbar)
        .build();
    // Closing the window leaves the microphone processing running; the tray icon
    // is how you get it back or shut it down.
    window.set_hide_on_close(true);

    // --- Live meters ---------------------------------------------------------
    glib::timeout_add_local(Duration::from_millis(50), {
        let meters = meters.clone();
        let params = params.clone();
        let window = window.clone();
        let config = config.clone();
        let requests = requests.clone();
        let bypass = bypass.clone();
        let monitor_row = monitor_row.clone();
        let preset_button = preset_button.clone();
        let last_snapshot: RefCell<Option<Settings>> = RefCell::new(None);
        move || {
            // Meters only matter while somebody is looking at them.
            if window.is_visible() {
                in_meter.set_value(peak_to_fill(meters.in_peak()));
                out_meter.set_value(peak_to_fill(meters.out_peak()));
                gate_gr.set_label(&format!("{:.1} dB", meters.gate_gr_db()));
                comp_gr.set_label(&format!("{:.1} dB", meters.comp_gr_db()));
                deess_gr.set_label(&format!("{:.1} dB", meters.deess_gr_db()));
            }
            // Matching against every preset is only worth doing when a knob
            // actually moved, not twenty times a second.
            if window.is_visible() {
                let current = params.snapshot();
                if last_snapshot.borrow().as_ref() != Some(&current) {
                    preset_button.set_label(active_preset(&current).unwrap_or("Custom"));
                    *last_snapshot.borrow_mut() = Some(current);
                }
            }

            // The tray writes straight into `params`, so mirror it back here.
            let enabled = <bool as Atomizable>::get(&params.enabled);
            if bypass.is_active() != enabled {
                bypass.set_active(enabled);
            }
            let monitor_on = <bool as Atomizable>::get(&params.monitor_on);
            if monitor_row.is_active() != monitor_on {
                monitor_row.set_active(monitor_on);
            }

            if requests.take_show() {
                window.present();
            }
            if requests.take_quit() {
                config.borrow_mut().settings = params.snapshot();
                config.borrow().save();
                if let Some(app) = window.application() {
                    app.quit();
                }
            }
            glib::ControlFlow::Continue
        }
    });

    // --- Device picker -------------------------------------------------------
    let known_devices: Rc<RefCell<Vec<crate::audio::DeviceInfo>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let engine = engine.clone();
        let config = config.clone();
        let known_devices = known_devices.clone();
        let device_row = device_row.clone();
        device_row.connect_selected_notify(move |row| {
            // Index 0 is "System default", which means "no explicit target".
            let target = match row.selected() as usize {
                0 => None,
                idx => known_devices.borrow().get(idx - 1).map(|d| d.name.clone()),
            };
            if config.borrow().capture_target == target {
                return;
            }
            config.borrow_mut().capture_target = target.clone();
            engine.set_capture_target(target);
        });
    }

    glib::timeout_add_local(Duration::from_millis(1000), {
        let engine = engine.clone();
        let config = config.clone();
        let known_devices = known_devices.clone();
        let device_row = device_row.clone();
        move || {
            let fresh = engine.devices();
            if fresh != *known_devices.borrow() {
                let selected = config.borrow().capture_target.clone();
                device_model.splice(0, device_model.n_items(), &[]);
                device_model.append("System default");
                for dev in &fresh {
                    device_model.append(&dev.description);
                }
                *known_devices.borrow_mut() = fresh.clone();
                let index = selected
                    .and_then(|name| fresh.iter().position(|d| d.name == name))
                    .map_or(0, |pos| pos + 1);
                device_row.set_selected(index as u32);
            }
            glib::ControlFlow::Continue
        }
    });

    // --- Persist on close ----------------------------------------------------
    window.connect_close_request({
        let params = params.clone();
        let config = config.clone();
        move |_| {
            config.borrow_mut().settings = params.snapshot();
            config.borrow().save();
            glib::Propagation::Proceed
        }
    });

    window
}

const SUBTITLE: &str = "Broadcast voice chain for PipeWire";

/// The preset a fresh install starts from.
pub const DEFAULT_PRESET: &str = "Broadcast";

/// A preset describes the voice, not the rig. Monitoring, the master switch and
/// the input/output gains belong to your setup -- how far away the microphone
/// sits, how hot the interface runs -- so loading a preset must not reset them,
/// and touching them must not make the preset read as "Custom". Both rules come
/// from this one function.
fn preset_over(current: &Settings, preset: &Settings) -> Settings {
    Settings {
        enabled: current.enabled,
        monitor_on: current.monitor_on,
        monitor_gain_db: current.monitor_gain_db,
        input_gain_db: current.input_gain_db,
        output_gain_db: current.output_gain_db,
        ..preset.clone()
    }
}

fn matches_preset(current: &Settings, preset: &Settings) -> bool {
    &preset_over(current, preset) == current
}

fn active_preset(current: &Settings) -> Option<&'static str> {
    presets()
        .into_iter()
        .find(|preset| matches_preset(current, &preset.settings))
        .map(|preset| preset.name)
}

fn preset_row(preset: &Preset, active: bool) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);

    let check = gtk::Image::from_icon_name("object-select-symbolic");
    check.set_opacity(if active { 1.0 } else { 0.0 });
    check.set_valign(gtk::Align::Center);
    row.append(&check);

    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);

    let title = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let name = gtk::Label::new(Some(preset.name));
    name.set_xalign(0.0);
    title.append(&name);
    if preset.name == DEFAULT_PRESET {
        let badge = gtk::Label::new(Some("Default"));
        badge.add_css_class("dim-label");
        badge.add_css_class("caption");
        badge.set_valign(gtk::Align::Baseline);
        title.append(&badge);
    }
    text.append(&title);

    let description = gtk::Label::new(Some(preset.description));
    description.set_xalign(0.0);
    description.set_wrap(true);
    description.set_max_width_chars(34);
    description.add_css_class("dim-label");
    description.add_css_class("caption");
    text.append(&description);

    row.append(&text);
    row
}

fn preset_popover(params: &Arc<Params>, refresh: &Rc<Refreshers>) -> gtk::Popover {
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_selection_mode(gtk::SelectionMode::None);

    let popover = gtk::Popover::new();
    popover.set_child(Some(&list));

    for preset in presets() {
        let button = gtk::Button::builder().has_frame(false).build();
        button.set_child(Some(&preset_row(&preset, false)));

        let params = params.clone();
        let refresh = refresh.clone();
        let popover_ref = popover.clone();
        button.connect_clicked(move |_| {
            let applied = preset_over(&params.snapshot(), &preset.settings);
            params.apply(&applied);
            for update in refresh.iter() {
                update(&applied);
            }
            popover_ref.popdown();
        });
        list.append(&button);
    }

    // The tick has to be recomputed every time: knobs move between openings.
    popover.connect_visible_notify({
        let params = params.clone();
        move |popover| {
            if !popover.is_visible() {
                return;
            }
            let current = params.snapshot();
            for (index, preset) in presets().iter().enumerate() {
                let Some(row) = list.row_at_index(index as i32) else { continue };
                let Some(button) = row.child().and_downcast::<gtk::Button>() else { continue };
                let active = matches_preset(&current, &preset.settings);
                button.set_child(Some(&preset_row(preset, active)));
            }
        }
    });

    popover
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::presets;

    #[test]
    fn loading_a_preset_leaves_the_session_alone() {
        let listening = Settings {
            monitor_on: true,
            monitor_gain_db: -3.0,
            enabled: true,
            input_gain_db: 8.0,
            output_gain_db: -2.5,
            ..Settings::default()
        };
        for preset in presets() {
            let name = preset.name;
            let preset = preset.settings;
            let applied = preset_over(&listening, &preset);
            assert!(applied.monitor_on, "{name} switched monitoring off");
            assert_eq!(applied.monitor_gain_db, -3.0, "{name} moved the monitor level");
            assert!(applied.enabled, "{name} bypassed processing");
            assert_eq!(applied.input_gain_db, 8.0, "{name} reset the input gain");
            assert_eq!(applied.output_gain_db, -2.5, "{name} reset the output gain");
            assert_eq!(applied.comp_ratio, preset.comp_ratio, "{name} did not load");
            assert!(matches_preset(&applied, &preset), "{name} reads as Custom right after loading");
        }
    }
}
