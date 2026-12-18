//! What the window contains, as data: the sections in signal order and the knobs
//! in each. `ui` only knows how to draw these.

use std::sync::atomic::{AtomicBool, AtomicU32};

use crate::params::{Meters, Params};

pub struct Section {
    pub title: &'static str,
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
    ($field:ident, $title:literal, $min:literal .. $max:literal, $step:literal, $unit:literal, $digits:literal) => {
        Row::Knob(Knob {
            title: $title,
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
    switch: None,
    rows: &[
        Row::Level("Input level", Meters::in_peak),
        knob!(input_gain_db, "Input gain", -24.0..24.0, 0.5, "dB", 1),
    ],
};

pub static MONITOR: Section = Section {
    title: "Monitor",
    switch: None,
    rows: &[knob!(monitor_gain_db, "Monitor level", -40.0..6.0, 0.5, "dB", 1)],
};

/// The processing chain in signal order, ending with the output.
pub static CHAIN: &[Section] = &[
    Section {
        title: "High-pass filter",
        switch: Some(|p| &p.hpf_on),
        rows: &[knob!(hpf_freq, "Cutoff", 20.0..300.0, 1.0, "Hz", 0)],
    },
    Section {
        title: "Noise suppression",
        switch: Some(|p| &p.noise_on),
        rows: &[knob!(noise_amount, "Amount", 0.0..100.0, 1.0, "%", 0)],
    },
    Section {
        title: "Noise gate",
        switch: Some(|p| &p.gate_on),
        rows: &[
            knob!(gate_threshold_db, "Threshold", -80.0..0.0, 0.5, "dB", 1),
            knob!(gate_range_db, "Range", -90.0..0.0, 1.0, "dB", 0),
            knob!(gate_attack_ms, "Attack", 0.1..50.0, 0.1, "ms", 1),
            knob!(gate_hold_ms, "Hold", 0.0..500.0, 5.0, "ms", 0),
            knob!(gate_release_ms, "Release", 5.0..1000.0, 5.0, "ms", 0),
            Row::GainReduction(Meters::gate_gr_db),
        ],
    },
    Section {
        title: "Compressor",
        switch: Some(|p| &p.comp_on),
        rows: &[
            knob!(comp_threshold_db, "Threshold", -60.0..0.0, 0.5, "dB", 1),
            knob!(comp_ratio, "Ratio", 1.0..20.0, 0.1, ": 1", 1),
            knob!(comp_knee_db, "Knee", 0.0..24.0, 0.5, "dB", 1),
            knob!(comp_attack_ms, "Attack", 0.5..100.0, 0.5, "ms", 1),
            knob!(comp_release_ms, "Release", 10.0..1000.0, 5.0, "ms", 0),
            knob!(comp_makeup_db, "Make-up gain", 0.0..24.0, 0.5, "dB", 1),
            Row::GainReduction(Meters::comp_gr_db),
        ],
    },
    Section {
        title: "De-esser",
        switch: Some(|p| &p.deess_on),
        rows: &[
            knob!(deess_freq, "Frequency", 2000.0..12000.0, 100.0, "Hz", 0),
            knob!(deess_threshold_db, "Threshold", -60.0..0.0, 0.5, "dB", 1),
            knob!(deess_amount, "Max reduction", 0.0..24.0, 0.5, "dB", 1),
            Row::GainReduction(Meters::deess_gr_db),
        ],
    },
    Section {
        title: "Equaliser",
        switch: Some(|p| &p.eq_on),
        rows: &[
            knob!(eq_low_freq, "Low shelf frequency", 40.0..500.0, 5.0, "Hz", 0),
            knob!(eq_low_gain_db, "Low shelf gain", -18.0..18.0, 0.5, "dB", 1),
            knob!(eq_mid_freq, "Mid frequency", 200.0..8000.0, 50.0, "Hz", 0),
            knob!(eq_mid_gain_db, "Mid gain", -18.0..18.0, 0.5, "dB", 1),
            knob!(eq_mid_q, "Mid width (Q)", 0.2..8.0, 0.1, "", 2),
            knob!(eq_high_freq, "High shelf frequency", 2000.0..16000.0, 100.0, "Hz", 0),
            knob!(eq_high_gain_db, "High shelf gain", -18.0..18.0, 0.5, "dB", 1),
        ],
    },
    Section {
        title: "Limiter",
        switch: Some(|p| &p.limit_on),
        rows: &[knob!(limit_ceiling_db, "Ceiling", -24.0..0.0, 0.1, "dB", 1)],
    },
    Section {
        title: "Output",
        switch: None,
        rows: &[
            knob!(output_gain_db, "Output gain", -24.0..24.0, 0.5, "dB", 1),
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
    fn meter_covers_sixty_decibels() {
        assert_eq!(peak_to_fill(0.0), 0.0);
        assert!((peak_to_fill(0.031_622_8) - 0.5).abs() < 0.001);
        assert_eq!(peak_to_fill(4.0), 1.0);
    }
}
