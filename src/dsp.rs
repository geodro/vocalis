//! The whole voice chain lives in this one file on purpose: HPF, gate, compressor,
//! de-esser, EQ and limiter only ever change together, and reading them in signal
//! order beats hopping across six modules.

use crate::denoise::Denoiser;
use crate::params::{Meters, Settings};

const EPS: f32 = 1.0e-9;

pub fn db_to_lin(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

fn lin_to_db(lin: f32) -> f32 {
    20.0 * (lin + EPS).log10()
}

/// One-pole smoothing coefficient for a given time constant.
fn time_coef(ms: f32, rate: f32) -> f32 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1000.0 / (ms * rate)).exp()
    }
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn bypass() -> Self {
        Self { b0: 1.0, ..Default::default() }
    }

    fn set(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    fn highpass(&mut self, freq: f32, q: f32, rate: f32) {
        let w0 = std::f32::consts::TAU * freq.clamp(10.0, rate * 0.45) / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        self.set(
            (1.0 + cos) / 2.0,
            -(1.0 + cos),
            (1.0 + cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        );
    }

    fn peaking(&mut self, freq: f32, q: f32, gain_db: f32, rate: f32) {
        let a = db_to_lin(gain_db / 2.0);
        let w0 = std::f32::consts::TAU * freq.clamp(10.0, rate * 0.45) / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        self.set(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        );
    }

    fn lowshelf(&mut self, freq: f32, gain_db: f32, rate: f32) {
        let a = db_to_lin(gain_db / 2.0);
        let w0 = std::f32::consts::TAU * freq.clamp(10.0, rate * 0.45) / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / 2.0 * std::f32::consts::SQRT_2;
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        self.set(
            a * ((a + 1.0) - (a - 1.0) * cos + two_sqrt_a_alpha),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - two_sqrt_a_alpha),
            (a + 1.0) + (a - 1.0) * cos + two_sqrt_a_alpha,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - two_sqrt_a_alpha,
        );
    }

    fn highshelf(&mut self, freq: f32, gain_db: f32, rate: f32) {
        let a = db_to_lin(gain_db / 2.0);
        let w0 = std::f32::consts::TAU * freq.clamp(10.0, rate * 0.45) / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / 2.0 * std::f32::consts::SQRT_2;
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        self.set(
            a * ((a + 1.0) + (a - 1.0) * cos + two_sqrt_a_alpha),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - two_sqrt_a_alpha),
            (a + 1.0) - (a - 1.0) * cos + two_sqrt_a_alpha,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - two_sqrt_a_alpha,
        );
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        // Transposed direct form II: fewer state updates, no denormal build-up
        // once the tiny offset below flushes the tail.
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2 + 1.0e-25;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    #[cfg(target_os = "linux")]
    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Coefficients derived from `Settings` once per block instead of per sample.
struct Coefs {
    input_gain: f32,
    output_gain: f32,

    gate_thresh_db: f32,
    gate_floor: f32,
    gate_attack: f32,
    gate_release: f32,
    gate_hold_samples: u32,
    gate_detect_release: f32,

    comp_thresh_db: f32,
    comp_ratio: f32,
    comp_knee_db: f32,
    comp_attack: f32,
    comp_release: f32,
    comp_makeup: f32,

    deess_thresh_db: f32,
    deess_amount: f32,
    deess_attack: f32,
    deess_release: f32,

    limit_ceiling: f32,
    limit_attack: f32,
    limit_release: f32,
}

impl Coefs {
    fn from(s: &Settings, rate: f32) -> Self {
        Self {
            input_gain: db_to_lin(s.input_gain_db),
            output_gain: db_to_lin(s.output_gain_db),

            gate_thresh_db: s.gate_threshold_db,
            gate_floor: db_to_lin(s.gate_range_db),
            gate_attack: time_coef(s.gate_attack_ms, rate),
            gate_release: time_coef(s.gate_release_ms, rate),
            gate_hold_samples: (s.gate_hold_ms * 0.001 * rate) as u32,
            gate_detect_release: time_coef(20.0, rate),

            comp_thresh_db: s.comp_threshold_db,
            comp_ratio: s.comp_ratio.max(1.0),
            comp_knee_db: s.comp_knee_db.max(0.1),
            comp_attack: time_coef(s.comp_attack_ms, rate),
            comp_release: time_coef(s.comp_release_ms, rate),
            comp_makeup: db_to_lin(s.comp_makeup_db),

            deess_thresh_db: s.deess_threshold_db,
            deess_amount: s.deess_amount.max(0.0),
            deess_attack: time_coef(1.0, rate),
            deess_release: time_coef(40.0, rate),

            limit_ceiling: db_to_lin(s.limit_ceiling_db),
            limit_attack: time_coef(0.3, rate),
            limit_release: time_coef(60.0, rate),
        }
    }
}

pub struct Chain {
    rate: f32,
    cached: Option<Settings>,
    coefs: Coefs,

    hpf: Biquad,
    eq_low: Biquad,
    eq_mid: Biquad,
    eq_high: Biquad,
    deess_split: Biquad,

    gate_env: f32,
    gate_gain: f32,
    gate_hold: u32,

    comp_env: f32,
    comp_gain_db: f32,

    deess_env: f32,
    deess_gain_db: f32,

    limit_env: f32,
    limit_gain: f32,

    denoiser: Denoiser,
}

impl Chain {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            cached: None,
            coefs: Coefs::from(&Settings::default(), rate),
            hpf: Biquad::bypass(),
            eq_low: Biquad::bypass(),
            eq_mid: Biquad::bypass(),
            eq_high: Biquad::bypass(),
            deess_split: Biquad::bypass(),
            gate_env: 0.0,
            gate_gain: 1.0,
            gate_hold: 0,
            comp_env: 0.0,
            comp_gain_db: 0.0,
            deess_env: 0.0,
            deess_gain_db: 0.0,
            limit_env: 0.0,
            limit_gain: 1.0,
            denoiser: Denoiser::new(rate),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn set_rate(&mut self, rate: f32) {
        if (rate - self.rate).abs() < 0.5 {
            return;
        }
        self.rate = rate;
        self.cached = None;
        self.denoiser = Denoiser::new(rate);
        for f in [
            &mut self.hpf,
            &mut self.eq_low,
            &mut self.eq_mid,
            &mut self.eq_high,
            &mut self.deess_split,
        ] {
            f.reset();
        }
    }

    fn retune(&mut self, s: &Settings) {
        let rate = self.rate;
        self.coefs = Coefs::from(s, rate);
        self.hpf.highpass(s.hpf_freq, std::f32::consts::FRAC_1_SQRT_2, rate);
        self.eq_low.lowshelf(s.eq_low_freq, s.eq_low_gain_db, rate);
        self.eq_mid.peaking(s.eq_mid_freq, s.eq_mid_q.max(0.1), s.eq_mid_gain_db, rate);
        self.eq_high.highshelf(s.eq_high_freq, s.eq_high_gain_db, rate);
        self.deess_split.highpass(s.deess_freq, 0.7, rate);
        self.cached = Some(s.clone());
    }

    /// Processes one mono block in place.
    pub fn process(&mut self, buf: &mut [f32], s: &Settings, meters: &Meters) {
        if self.cached.as_ref() != Some(s) {
            self.retune(s);
        }

        let in_peak = buf.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        let mut out_peak = 0.0f32;
        let mut gate_gr = 0.0f32;
        let mut comp_gr = 0.0f32;
        let mut deess_gr = 0.0f32;

        if !s.enabled {
            out_peak = in_peak;
        } else {
            for sample in buf.iter_mut() {
                let x = *sample * self.coefs.input_gain;
                *sample = if s.hpf_on { self.hpf.run(x) } else { x };
            }
            // RNNoise needs whole frames, so it cannot sit in the per-sample loop.
            if s.noise_on {
                self.denoiser.run(buf, s.noise_amount / 100.0);
            }

            for sample in buf.iter_mut() {
                let mut x = *sample;
                if s.gate_on {
                    x = self.gate(x);
                    gate_gr = gate_gr.min(lin_to_db(self.gate_gain));
                }
                if s.comp_on {
                    x = self.compress(x);
                    comp_gr = comp_gr.min(self.comp_gain_db);
                }
                if s.deess_on {
                    x = self.deess(x);
                    deess_gr = deess_gr.min(self.deess_gain_db);
                }
                if s.eq_on {
                    x = self.eq_high.run(self.eq_mid.run(self.eq_low.run(x)));
                }

                x *= self.coefs.output_gain;

                if s.limit_on {
                    x = self.limit(x);
                }

                out_peak = out_peak.max(x.abs());
                *sample = x;
            }
        }

        meters.set_in_peak(in_peak);
        meters.set_out_peak(out_peak);
        meters.set_gate_gr_db(gate_gr);
        meters.set_comp_gr_db(comp_gr);
        meters.set_deess_gr_db(deess_gr);
    }

    #[inline]
    fn gate(&mut self, x: f32) -> f32 {
        let c = &self.coefs;
        let level = x.abs();
        self.gate_env = if level > self.gate_env {
            level
        } else {
            level + (self.gate_env - level) * c.gate_detect_release
        };

        let open = lin_to_db(self.gate_env) > c.gate_thresh_db;
        let target = if open {
            self.gate_hold = c.gate_hold_samples;
            1.0
        } else if self.gate_hold > 0 {
            self.gate_hold -= 1;
            1.0
        } else {
            c.gate_floor
        };

        let coef = if target > self.gate_gain { c.gate_attack } else { c.gate_release };
        self.gate_gain = target + (self.gate_gain - target) * coef;
        x * self.gate_gain
    }

    #[inline]
    fn compress(&mut self, x: f32) -> f32 {
        let c = &self.coefs;
        let level = x.abs();
        let coef = if level > self.comp_env { c.comp_attack } else { c.comp_release };
        self.comp_env = level + (self.comp_env - level) * coef;

        let over = lin_to_db(self.comp_env) - c.comp_thresh_db;
        let slope = 1.0 / c.comp_ratio - 1.0;
        let knee = c.comp_knee_db;
        self.comp_gain_db = if over <= -knee / 2.0 {
            0.0
        } else if over < knee / 2.0 {
            slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
        } else {
            slope * over
        };

        x * db_to_lin(self.comp_gain_db) * c.comp_makeup
    }

    #[inline]
    fn deess(&mut self, x: f32) -> f32 {
        let c = &self.coefs;
        // Perfect reconstruction: whatever the split filter does, low + high == x,
        // so at 0 dB reduction the de-esser is audibly transparent.
        let high = self.deess_split.run(x);
        let low = x - high;

        let level = high.abs();
        let coef = if level > self.deess_env { c.deess_attack } else { c.deess_release };
        self.deess_env = level + (self.deess_env - level) * coef;

        let over = lin_to_db(self.deess_env) - c.deess_thresh_db;
        self.deess_gain_db = if over > 0.0 {
            -(over * 0.75).min(c.deess_amount)
        } else {
            0.0
        };

        low + high * db_to_lin(self.deess_gain_db)
    }

    #[inline]
    fn limit(&mut self, x: f32) -> f32 {
        let c = &self.coefs;
        let level = x.abs();
        self.limit_env = if level > self.limit_env {
            level
        } else {
            level + (self.limit_env - level) * c.limit_release
        };

        let target = if self.limit_env > c.limit_ceiling {
            c.limit_ceiling / self.limit_env
        } else {
            1.0
        };
        let coef = if target < self.limit_gain { c.limit_attack } else { c.limit_release };
        self.limit_gain = target + (self.limit_gain - target) * coef;

        (x * self.limit_gain).clamp(-c.limit_ceiling, c.limit_ceiling)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silence_stays_silent(mut s: Settings) {
        s.comp_makeup_db = 0.0;
        let mut chain = Chain::new(48_000.0);
        let meters = Meters::default();
        let mut buf = vec![0.0f32; 4096];
        chain.process(&mut buf, &s, &meters);
        assert!(buf.iter().all(|v| v.abs() < 1.0e-6), "silence produced noise");
    }

    #[test]
    fn silence_in_silence_out() {
        silence_stays_silent(Settings::default());
    }

    #[test]
    fn flat_chain_is_near_transparent() {
        let s = Settings {
            gate_on: false,
            comp_on: false,
            deess_on: false,
            hpf_on: false,
            eq_on: false,
            limit_on: false,
            ..Settings::default()
        };
        let mut chain = Chain::new(48_000.0);
        let meters = Meters::default();
        let input: Vec<f32> = (0..1024)
            .map(|i| (i as f32 * 0.05).sin() * 0.3)
            .collect();
        let mut buf = input.clone();
        chain.process(&mut buf, &s, &meters);
        for (a, b) in input.iter().zip(buf.iter()) {
            assert!((a - b).abs() < 1.0e-5, "{a} != {b}");
        }
    }

    #[test]
    fn limiter_holds_the_ceiling() {
        let s = Settings { limit_ceiling_db: -1.0, ..Settings::default() };
        let mut chain = Chain::new(48_000.0);
        let meters = Meters::default();
        let mut buf: Vec<f32> = (0..48_000)
            .map(|i| (i as f32 * 0.02).sin() * 4.0)
            .collect();
        chain.process(&mut buf, &s, &meters);
        let ceiling = db_to_lin(-1.0) + 1.0e-4;
        assert!(buf.iter().all(|v| v.abs() <= ceiling), "limiter overshoot");
    }

    #[test]
    fn gate_closes_on_quiet_input() {
        let s = Settings { gate_threshold_db: -40.0, ..Settings::default() };
        let mut chain = Chain::new(48_000.0);
        let meters = Meters::default();
        let mut buf: Vec<f32> = (0..48_000)
            .map(|i| (i as f32 * 0.02).sin() * 0.0001)
            .collect();
        chain.process(&mut buf, &s, &meters);
        assert!(meters.gate_gr_db() < -20.0, "gate stayed open: {}", meters.gate_gr_db());
    }
}
