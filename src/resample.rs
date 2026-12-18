//! Microphone, cable and headphones each run at their own sample rate, and forcing
//! one on them would change it for every other app too; RNNoise only knows
//! 48 kHz. Linear interpolation is plenty for a voice at these rates.

pub struct Resampler {
    from: u64,
    to: u64,
    /// How far we are between `previous` and `current`, in units of `1 / to`.
    position: u64,
    previous: f32,
    current: f32,
    input: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            position: 0,
            previous: 0.0,
            current: 0.0,
            input: Vec::with_capacity(8192),
        }
    }

    /// How much input the next `fill` of `out` samples will read.
    pub fn needed(&self, out: usize) -> usize {
        ((self.position + self.from * out as u64) / self.to) as usize
    }

    /// Fills `out`, calling `read` once with a buffer of exactly the input it takes.
    pub fn fill(&mut self, out: &mut [f32], read: impl FnOnce(&mut [f32])) {
        let needed = self.needed(out.len());
        self.input.clear();
        self.input.resize(needed, 0.0);
        read(&mut self.input);

        let mut input = self.input.iter();
        for sample in out {
            let between = self.position as f32 / self.to as f32;
            *sample = self.previous + (self.current - self.previous) * between;
            self.position += self.from;
            while self.position >= self.to {
                self.position -= self.to;
                self.previous = self.current;
                self.current = *input.next().expect("`needed` counts every step");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of a sine through `from` -> `to`, in uneven blocks.
    fn convert(from: u32, to: u32, hz: f32) -> Vec<f32> {
        let mut resampler = Resampler::new(from, to);
        let mut read = 0u32;
        let mut out = vec![0.0; to as usize];
        for block in out.chunks_mut(441) {
            resampler.fill(block, |input| {
                for sample in input {
                    *sample = (std::f32::consts::TAU * hz * read as f32 / from as f32).sin();
                    read += 1;
                }
            });
        }
        assert!(read.abs_diff(from) <= 1, "{from}->{to} read {read} samples for one second");
        out
    }

    #[test]
    fn equal_rates_change_nothing() {
        let out = convert(48_000, 48_000, 440.0);
        // Two samples of delay is all there may be.
        for (i, sample) in out.iter().enumerate().skip(2) {
            let expected = (std::f32::consts::TAU * 440.0 * (i - 2) as f32 / 48_000.0).sin();
            assert!((sample - expected).abs() < 1e-3, "sample {i}");
        }
    }

    #[test]
    fn pitch_survives_a_rate_change() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (16_000, 48_000), (48_000, 96_000)] {
            let out = convert(from, to, 440.0);
            let cycles = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((438..=441).contains(&cycles), "{from}->{to}: {cycles} Hz");
            let peak = out.iter().fold(0.0f32, |p, s| p.max(s.abs()));
            assert!((0.98..=1.0).contains(&peak), "{from}->{to}: peak {peak}");
        }
    }
}
