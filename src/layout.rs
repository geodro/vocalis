//! What the window contains, as data: the sections in signal order and the knobs
//! in each. `ui` only knows how to draw these.

use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui_kit::assets::IconName;

use crate::params::{Meters, Params};

pub struct Section {
    pub title: &'static str,
    pub icon: IconName,
    /// What the stage is for; empty where the title says it all.
    pub help: &'static str,
    /// The stage's on/off switch; input, monitor and output have none.
    pub switch: Option<fn(&Params) -> &AtomicBool>,
    pub rows: &'static [Row],
}

pub enum Row {
    Knob(Knob),
    Level(&'static str, fn(&Meters) -> f32),
    GainReduction(fn(&Meters) -> f32),
}

pub struct Knob {
    pub title: &'static str,
    /// What it does, in everyday words.
    pub help: &'static str,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub unit: &'static str,
    pub digits: usize,
    pub slot: fn(&Params) -> &AtomicU32,
}

impl Knob {
    pub fn format(&self, value: f32) -> String {
        format!("{value:.*} {}", self.digits, self.unit)
    }
}

macro_rules! knob {
    ($field:ident, $title:literal, $min:literal .. $max:literal, $step:literal, $unit:literal, $digits:literal, $help:literal) => {
        Row::Knob(Knob {
            title: $title,
            help: $help,
            min: $min,
            max: $max,
            step: $step,
            unit: $unit,
            digits: $digits,
            slot: |p| &p.$field,
        })
    };
}

pub static INPUT: Section = Section {
    title: "Input",
    icon: IconName::Mic,
    help: "",
    switch: None,
    rows: &[
        Row::Level("Input level", Meters::in_peak),
        knob!(input_gain_db, "Input gain", -24.0..24.0, 0.5, "dB", 1, "How much your microphone is turned up or down before anything else"),
    ],
};

pub static MONITOR: Section = Section {
    title: "Monitor",
    icon: IconName::Headphones,
    help: "",
    switch: None,
    rows: &[knob!(monitor_gain_db, "Monitor level", -40.0..6.0, 0.5, "dB", 1, "How loud you hear yourself. Other apps are not affected")],
};

/// The processing chain in signal order, ending with the output.
pub static CHAIN: &[Section] = &[
    Section {
        title: "High-pass filter",
        icon: IconName::ArrowUpFromLine,
        help: "Cuts low noise from desks, fans and air conditioning",
        switch: Some(|p| &p.hpf_on),
        rows: &[knob!(hpf_freq, "Cutoff", 20.0..300.0, 1.0, "Hz", 0, "Removes sound below this pitch, such as rumble and thumps")],
    },
    Section {
        title: "Noise suppression",
        icon: IconName::Fan,
        help: "Removes steady background noise while you talk",
        switch: Some(|p| &p.noise_on),
        rows: &[knob!(noise_amount, "Amount", 0.0..100.0, 1.0, "%", 0, "How much of the steady noise is removed. Lower it if your voice sounds watery")],
    },
    Section {
        title: "Noise gate",
        icon: IconName::DoorOpen,
        help: "Turns the microphone down while you are not speaking",
        switch: Some(|p| &p.gate_on),
        rows: &[
            knob!(gate_threshold_db, "Threshold", -80.0..0.0, 0.5, "dB", 1, "Quieter than this counts as silence and is turned down"),
            knob!(gate_range_db, "Range", -90.0..0.0, 1.0, "dB", 0, "How much silence is turned down"),
            knob!(gate_attack_ms, "Attack", 0.1..50.0, 0.1, "ms", 1, "How fast the gate opens when you start to speak"),
            knob!(gate_hold_ms, "Hold", 0.0..500.0, 5.0, "ms", 0, "How long the gate stays open after you stop. Raise it if word endings get cut"),
            knob!(gate_release_ms, "Release", 5.0..1000.0, 5.0, "ms", 0, "How gently the gate closes"),
            Row::GainReduction(Meters::gate_gr_db),
        ],
    },
    Section {
        title: "Compressor",
        icon: IconName::FoldVertical,
        help: "Makes quiet and loud parts closer, so your voice sounds nearer",
        switch: Some(|p| &p.comp_on),
        rows: &[
            knob!(comp_threshold_db, "Threshold", -60.0..0.0, 0.5, "dB", 1, "Sound louder than this gets evened out"),
            knob!(comp_ratio, "Ratio", 1.0..20.0, 0.1, ": 1", 1, "How strongly loud parts are held back. Higher sounds more even"),
            knob!(comp_knee_db, "Knee", 0.0..24.0, 0.5, "dB", 1, "How gradually the compressor starts around the threshold. Higher is softer"),
            knob!(comp_attack_ms, "Attack", 0.5..100.0, 0.5, "ms", 1, "How fast it reacts to a loud sound"),
            knob!(comp_release_ms, "Release", 10.0..1000.0, 5.0, "ms", 0, "How fast it lets go once you are quieter"),
            knob!(comp_makeup_db, "Make-up gain", 0.0..24.0, 0.5, "dB", 1, "Turns your voice back up after compressing"),
            Row::GainReduction(Meters::comp_gr_db),
        ],
    },
    Section {
        title: "De-esser",
        icon: IconName::AudioLines,
        help: "Softens harsh \u{201c}s\u{201d} sounds",
        switch: Some(|p| &p.deess_on),
        rows: &[
            knob!(deess_freq, "Frequency", 2000.0..12000.0, 100.0, "Hz", 0, "The pitch of your sharp \u{201c}s\u{201d} sounds"),
            knob!(deess_threshold_db, "Threshold", -60.0..0.0, 0.5, "dB", 1, "\u{201c}s\u{201d} sounds louder than this are softened"),
            knob!(deess_amount, "Max reduction", 0.0..24.0, 0.5, "dB", 1, "The most an \u{201c}s\u{201d} is turned down"),
            Row::GainReduction(Meters::deess_gr_db),
        ],
    },
    Section {
        title: "Equaliser",
        icon: IconName::SlidersVertical,
        help: "Changes the tone: low, middle and high",
        switch: Some(|p| &p.eq_on),
        rows: &[
            knob!(eq_low_freq, "Low shelf frequency", 40.0..500.0, 5.0, "Hz", 0, "Below this pitch is the low part of your voice"),
            knob!(eq_low_gain_db, "Low shelf gain", -18.0..18.0, 0.5, "dB", 1, "More or less body and warmth"),
            knob!(eq_mid_freq, "Mid frequency", 200.0..8000.0, 50.0, "Hz", 0, "The pitch that Mid gain changes"),
            knob!(eq_mid_gain_db, "Mid gain", -18.0..18.0, 0.5, "dB", 1, "Raise for presence, lower if you sound boxy"),
            knob!(eq_mid_q, "Mid width (Q)", 0.2..8.0, 0.1, "", 2, "How narrow the mid change is. Higher is narrower"),
            knob!(eq_high_freq, "High shelf frequency", 2000.0..16000.0, 100.0, "Hz", 0, "Above this pitch is the high part of your voice"),
            knob!(eq_high_gain_db, "High shelf gain", -18.0..18.0, 0.5, "dB", 1, "More or less brightness and air"),
        ],
    },
    Section {
        title: "Limiter",
        icon: IconName::ArrowDownToLine,
        help: "Stops sudden loud sounds from distorting",
        switch: Some(|p| &p.limit_on),
        rows: &[knob!(limit_ceiling_db, "Ceiling", -24.0..0.0, 0.1, "dB", 1, "The loudest your voice can ever get")],
    },
    Section {
        title: "Output",
        icon: IconName::Volume2,
        help: "",
        switch: None,
        rows: &[
            knob!(output_gain_db, "Output gain", -24.0..24.0, 0.5, "dB", 1, "Final volume of what other apps receive"),
            Row::Level("Output level", Meters::out_peak),
        ],
    },
];

pub fn knobs() -> impl Iterator<Item = &'static Knob> {
    [&INPUT, &MONITOR]
        .into_iter()
        .chain(CHAIN)
        .flat_map(|section| section.rows)
        .filter_map(|row| match row {
            Row::Knob(knob) => Some(knob),
            _ => None,
        })
}

/// dBFS peak -> 0..1 bar fill, with a -60 dB floor.
pub fn peak_to_fill(peak: f32) -> f32 {
    let db = 20.0 * (peak + 1.0e-9).log10();
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::presets;
    use crate::params::Atomizable;

    #[test]
    fn every_preset_fits_on_its_sliders() {
        for preset in presets() {
            let params = Params::new(&preset.settings);
            for knob in knobs() {
                let value = <f32 as Atomizable>::get((knob.slot)(&params));
                assert!(
                    (knob.min..=knob.max).contains(&value),
                    "{}: {} = {value} is off the slider",
                    preset.name,
                    knob.title
                );
            }
        }
    }

    #[test]
    fn no_two_knobs_share_a_parameter() {
        let params = Params::new(&Default::default());
        let mut slots: Vec<_> = knobs().map(|k| (k.slot)(&params) as *const AtomicU32).collect();
        let total = slots.len();
        slots.sort();
        slots.dedup();
        assert_eq!(slots.len(), total);
    }

    #[test]
    fn every_knob_and_stage_is_explained() {
        for knob in knobs() {
            assert!(!knob.help.is_empty(), "{}", knob.title);
        }
        for section in CHAIN.iter().filter(|section| section.switch.is_some()) {
            assert!(!section.help.is_empty(), "{}", section.title);
        }
    }

    #[test]
    fn meter_covers_sixty_decibels() {
        assert_eq!(peak_to_fill(0.0), 0.0);
        assert!((peak_to_fill(0.031_622_8) - 0.5).abs() < 0.001);
        assert_eq!(peak_to_fill(4.0), 1.0);
    }
}
