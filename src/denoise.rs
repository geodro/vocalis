//! Noise suppression with RNNoise (the nnnoiseless port). The model only takes
//! 480-sample frames at 48 kHz; the chain runs on whatever rate and block size
//! the device has. So samples cross into a 48 kHz "island", are cut into frames
//! there, and come back a fixed delay later.

use std::collections::VecDeque;

use nnnoiseless::DenoiseState;

use crate::resample::Resampler;

const RATE: u32 = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE;
/// RNNoise works on 16-bit sample values.
const SCALE: f32 = 32_768.0;

/// Cuts any stream into 48 kHz frames for `process` and puts it back together.
pub struct Framed {
    up: Resampler,
    down: Resampler,
    input: VecDeque<f32>,
    island: VecDeque<f32>,
    frame: [f32; FRAME],
}

impl Framed {
    pub fn new(rate: f32) -> Self {
        let rate = rate as u32;
        let mut island = VecDeque::with_capacity(16 * FRAME);
        // Output is only possible once a whole frame has gone through, so the
        // island starts one frame (plus the resamplers' slack) ahead.
        island.extend(std::iter::repeat_n(0.0, FRAME + 4));
        Self {
            up: Resampler::new(rate, RATE),
            down: Resampler::new(RATE, rate),
            input: VecDeque::with_capacity(16 * FRAME),
            island,
            frame: [0.0; FRAME],
        }
    }

    pub fn run(&mut self, buf: &mut [f32], mut process: impl FnMut(&mut [f32; FRAME])) {
        self.input.extend(buf.iter());
        while self.input.len() >= self.up.needed(FRAME) {
            let input = &mut self.input;
            self.up.fill(&mut self.frame, |taken| {
                let count = taken.len();
                for (slot, sample) in taken.iter_mut().zip(input.drain(..count)) {
                    *slot = sample;
                }
            });
            process(&mut self.frame);
            self.island.extend(self.frame);
        }
        let island = &mut self.island;
        self.down.fill(buf, |taken| {
            for slot in taken {
                *slot = island.pop_front().unwrap_or(0.0);
            }
        });
    }
}

pub struct Denoiser {
    framed: Framed,
    state: Box<DenoiseState<'static>>,
    clean: [f32; FRAME],
    /// RNNoise hands back each frame one frame late; the untouched signal it is
    /// mixed with has to wait as long, or the two comb-filter each other.
    dry: [f32; FRAME],
}

impl Denoiser {
    pub fn new(rate: f32) -> Self {
        let state = DenoiseState::new();
        Self { framed: Framed::new(rate), state, clean: [0.0; FRAME], dry: [0.0; FRAME] }
    }

    /// `amount` from 0 (untouched) to 1 (all RNNoise removes).
    pub fn run(&mut self, buf: &mut [f32], amount: f32) {
        let (state, clean, dry) = (&mut self.state, &mut self.clean, &mut self.dry);
        self.framed.run(buf, |frame| {
            for sample in frame.iter_mut() {
                *sample *= SCALE;
            }
            state.process_frame(clean, frame);
            for ((sample, clean), dry) in frame.iter_mut().zip(clean.iter()).zip(dry.iter_mut()) {
                let late = std::mem::replace(dry, *sample);
                *sample = (late + (clean - late) * amount) / SCALE;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: f32, seconds: f32) -> Vec<f32> {
        (0..(rate * seconds) as usize)
            .map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / rate).sin())
            .collect()
    }

    /// Runs `input` through in blocks of uneven sizes, as devices deliver them.
    fn blocks(input: &[f32], mut run: impl FnMut(&mut [f32])) -> Vec<f32> {
        let mut out = input.to_vec();
        let mut start = 0;
        for size in [64, 1024, 256, 441, 128, 960].iter().cycle() {
            let end = (start + size).min(out.len());
            run(&mut out[start..end]);
            start = end;
            if start == out.len() {
                break;
            }
        }
        out
    }

    #[test]
    fn at_48k_the_stream_only_gains_a_fixed_delay() {
        let input = sine(48_000.0, 1.0);
        let mut framed = Framed::new(48_000.0);
        let out = blocks(&input, |b| framed.run(b, |_| {}));
        let delay = out.iter().position(|s| *s != 0.0).unwrap() - 1;
        for (i, sample) in out.iter().enumerate().skip(delay + 1) {
            assert!((sample - input[i - delay]).abs() < 1e-3, "sample {i}, delay {delay}");
        }
        assert!(delay <= FRAME + 8, "delay {delay}");
    }

    /// What is not removed must line up with what is, or mixing the two at any
    /// amount in between would comb-filter the voice.
    #[test]
    fn the_untouched_part_keeps_in_step_with_rnnoise() {
        let input = sine(48_000.0, 0.5);
        let mut plain = Framed::new(48_000.0);
        let framed_only = blocks(&input, |b| plain.run(b, |_| {}));
        let mut denoiser = Denoiser::new(48_000.0);
        let untouched = blocks(&input, |b| denoiser.run(b, 0.0));
        // RNNoise answers one frame late.
        for i in FRAME..input.len() {
            assert!((untouched[i] - framed_only[i - FRAME]).abs() < 1e-4, "sample {i}");
        }
    }

    #[test]
    fn other_rates_come_back_without_gaps() {
        for rate in [44_100.0, 16_000.0, 96_000.0] {
            let input = sine(rate, 1.0);
            let mut framed = Framed::new(rate);
            let out = blocks(&input, |b| framed.run(b, |_| {}));
            // A gap would show as a jump far bigger than a 440 Hz sine makes.
            let warm = &out[(rate * 0.05) as usize..];
            let max_step = std::f32::consts::TAU * 440.0 / rate * 0.5 * 1.1;
            let worst = warm.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(worst <= max_step, "{rate}: step {worst} > {max_step}");
            let peak = warm.iter().fold(0.0f32, |p, s| p.max(s.abs()));
            assert!(peak > 0.45, "{rate}: peak {peak}");
        }
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// A fan: steady noise, darker than white. What the issue asked to remove.
    fn fan(rate: f32, seconds: f32) -> Vec<f32> {
        let (mut seed, mut low) = (1u32, 0.0f32);
        (0..(rate * seconds) as usize)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let white = (seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0;
                low += (white - low) * 0.05;
                low * 0.12
            })
            .collect()
    }

    #[test]
    fn fan_noise_is_removed_by_as_much_as_asked() {
        for rate in [48_000.0, 44_100.0] {
            let input = fan(rate, 2.0);
            let tail = |out: &[f32]| rms(&out[out.len() / 2..]);
            let before = tail(&input);

            let mut full = Denoiser::new(rate);
            let after_full = tail(&blocks(&input, |b| full.run(b, 1.0)));
            let mut none = Denoiser::new(rate);
            let after_none = tail(&blocks(&input, |b| none.run(b, 0.0)));

            assert!(after_full < before * 0.05, "{rate}: {after_full} of {before}");
            assert!((after_none / before - 1.0).abs() < 0.05, "{rate}: {after_none} of {before}");
        }
    }
}
