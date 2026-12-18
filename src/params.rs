//! Shared parameter state: a plain `Settings` struct for the UI and disk, mirrored
//! by an atomic `Params` the realtime thread can read without locking.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const ORD: Ordering = Ordering::Relaxed;

/// Types that can live in a lock-free parameter slot.
pub trait Atomizable: Copy {
    type Atom;
    fn atom(v: Self) -> Self::Atom;
    fn get(a: &Self::Atom) -> Self;
    fn set(a: &Self::Atom, v: Self);
}

impl Atomizable for f32 {
    type Atom = AtomicU32;
    fn atom(v: Self) -> Self::Atom {
        AtomicU32::new(v.to_bits())
    }
    fn get(a: &Self::Atom) -> Self {
        f32::from_bits(a.load(ORD))
    }
    fn set(a: &Self::Atom, v: Self) {
        a.store(v.to_bits(), ORD)
    }
}

impl Atomizable for bool {
    type Atom = AtomicBool;
    fn atom(v: Self) -> Self::Atom {
        AtomicBool::new(v)
    }
    fn get(a: &Self::Atom) -> Self {
        a.load(ORD)
    }
    fn set(a: &Self::Atom, v: Self) {
        a.store(v, ORD)
    }
}

/// Declaring the list once keeps `Settings`, `Params` and the two conversions
/// from drifting apart -- they are the same 30 knobs written four ways.
macro_rules! declare_params {
    ($($name:ident : $ty:ty = $default:expr),* $(,)?) => {
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(default)]
        pub struct Settings { $(pub $name: $ty,)* }

        impl Default for Settings {
            fn default() -> Self { Self { $($name: $default,)* } }
        }

        #[derive(Debug)]
        pub struct Params { $(pub $name: <$ty as Atomizable>::Atom,)* }

        impl Params {
            pub fn new(s: &Settings) -> Self {
                Self { $($name: <$ty as Atomizable>::atom(s.$name),)* }
            }
            pub fn snapshot(&self) -> Settings {
                Settings { $($name: <$ty as Atomizable>::get(&self.$name),)* }
            }
            pub fn apply(&self, s: &Settings) {
                $(<$ty as Atomizable>::set(&self.$name, s.$name);)*
            }
        }
    };
}

declare_params! {
    enabled: bool = true,
    input_gain_db: f32 = 0.0,

    hpf_on: bool = true,
    hpf_freq: f32 = 80.0,

    // Off by default: it changes how a voice sounds, so it is the user's call.
    noise_on: bool = false,
    noise_amount: f32 = 100.0,

    gate_on: bool = true,
    gate_threshold_db: f32 = -45.0,
    gate_range_db: f32 = -50.0,
    gate_attack_ms: f32 = 2.0,
    gate_hold_ms: f32 = 150.0,
    gate_release_ms: f32 = 250.0,

    comp_on: bool = true,
    comp_threshold_db: f32 = -18.0,
    comp_ratio: f32 = 3.0,
    comp_knee_db: f32 = 6.0,
    comp_attack_ms: f32 = 10.0,
    comp_release_ms: f32 = 120.0,
    comp_makeup_db: f32 = 6.0,

    deess_on: bool = true,
    deess_freq: f32 = 6000.0,
    deess_threshold_db: f32 = -30.0,
    deess_amount: f32 = 8.0,

    eq_on: bool = true,
    eq_low_freq: f32 = 150.0,
    eq_low_gain_db: f32 = 0.0,
    eq_mid_freq: f32 = 1800.0,
    eq_mid_gain_db: f32 = 0.0,
    eq_mid_q: f32 = 1.0,
    eq_high_freq: f32 = 6000.0,
    eq_high_gain_db: f32 = 0.0,

    limit_on: bool = true,
    limit_ceiling_db: f32 = -1.0,

    output_gain_db: f32 = 0.0,

    monitor_on: bool = false,
    monitor_gain_db: f32 = -6.0,
}

/// Realtime -> UI feedback. Written by the audio thread, polled by the GUI.
#[derive(Debug, Default)]
pub struct Meters {
    in_peak: AtomicU32,
    out_peak: AtomicU32,
    gate_gr_db: AtomicU32,
    comp_gr_db: AtomicU32,
    deess_gr_db: AtomicU32,
}

macro_rules! meter_accessors {
    ($($field:ident : $get:ident / $set:ident),* $(,)?) => {
        impl Meters {
            $(
                pub fn $get(&self) -> f32 { f32::from_bits(self.$field.load(ORD)) }
                pub fn $set(&self, v: f32) { self.$field.store(v.to_bits(), ORD) }
            )*
        }
    };
}

meter_accessors! {
    in_peak: in_peak / set_in_peak,
    out_peak: out_peak / set_out_peak,
    gate_gr_db: gate_gr_db / set_gate_gr_db,
    comp_gr_db: comp_gr_db / set_comp_gr_db,
    deess_gr_db: deess_gr_db / set_deess_gr_db,
}
