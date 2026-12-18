//! Microphone in, processed microphone out. On Linux we publish that microphone
//! ourselves through PipeWire. Windows and macOS only let a driver do that, so
//! there the result is played into a virtual cable the user has installed.

#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(target_os = "linux")]
pub use pipewire::Engine;

#[cfg(not(target_os = "linux"))]
mod cable;
#[cfg(not(target_os = "linux"))]
pub use cable::{Engine, CABLE};

#[cfg(any(test, not(target_os = "linux")))]
mod resample;

use ringbuf::traits::{Consumer, Observer};
use ringbuf::HeapCons;

const RING_SAMPLES: usize = 32_768;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub description: String,
}

/// Reads the ring at the output's own pace. The microphone and the output need not
/// move in equal blocks: a game can have the headphones asking for 256 samples at
/// a time while the microphone still delivers 1024. So one microphone block is
/// kept in hand, and only what piles up well beyond that counts as delay.
#[derive(Default)]
pub(crate) struct Playout {
    primed: bool,
}

impl Playout {
    pub(crate) fn read(&mut self, cons: &mut HeapCons<f32>, capture_block: usize, out: &mut [f32]) {
        let frames = out.len();
        let cushion = capture_block + frames;
        if !self.primed && cons.occupied_len() < cushion {
            out.fill(0.0);
            return;
        }
        self.primed = true;

        // Nobody was recording from us for a while; keeping it all would turn
        // into permanent delay.
        if cons.occupied_len() > cushion + 2 * capture_block.max(frames) {
            cons.skip(cons.occupied_len() - cushion);
        }

        let got = cons.pop_slice(out);
        if got < frames {
            out[got..].fill(0.0);
            self.primed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use ringbuf::traits::{Producer, Split};
    use ringbuf::HeapRb;

    use super::*;

    /// Ten seconds of a steady signal, with the microphone and the output each
    /// moving in their own block size. Returns how many samples came out silent.
    fn silent_samples(capture: usize, output: usize) -> usize {
        let (mut prod, mut cons) = HeapRb::<f32>::new(RING_SAMPLES).split();
        let mut playout = Playout::default();
        let (mut captured, mut played, mut silent) = (0, 0, 0);
        let mut out = vec![0.0; output];
        while played < 480_000 {
            if captured <= played {
                prod.push_slice(&vec![1.0; capture]);
                captured += capture;
            } else {
                playout.read(&mut cons, capture, &mut out);
                played += output;
                silent += out.iter().filter(|s| **s == 0.0).count();
            }
        }
        silent
    }

    #[test]
    fn block_sizes_do_not_have_to_match() {
        // 1024 in, 256 out is what a game does to the headphones.
        for (capture, output) in [(1024, 256), (1024, 1024), (1024, 2048), (256, 1024), (1024, 64), (480, 441)] {
            let silent = silent_samples(capture, output);
            let start_up = 2 * (capture + output);
            assert!(silent <= start_up, "{capture} in, {output} out: {silent} silent samples");
        }
    }

    #[test]
    fn a_backlog_is_not_kept_as_delay() {
        let (mut prod, mut cons) = HeapRb::<f32>::new(RING_SAMPLES).split();
        prod.push_slice(&vec![1.0; RING_SAMPLES]);
        Playout::default().read(&mut cons, 1024, &mut [0.0; 256]);
        assert!(cons.occupied_len() <= 1024 + 256, "{} samples of delay left", cons.occupied_len());
    }

    #[test]
    fn running_dry_gives_silence() {
        let (_prod, mut cons) = HeapRb::<f32>::new(RING_SAMPLES).split();
        let mut out = [1.0; 64];
        Playout::default().read(&mut cons, 1024, &mut out);
        assert_eq!(out, [0.0; 64]);
    }
}
