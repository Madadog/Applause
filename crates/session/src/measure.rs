//! **Timing the way there and back**: from what the program plays to the same
//! sound coming in again.
//!
//! How late a recording arrives can only be guessed at from here. The sound
//! system has buffers of its own that it may or may not own up to, and the
//! converters and whatever wireless thing is in between say nothing at all. So
//! it is measured: a short burst of noise goes out, through a cable or past a
//! microphone, and where it comes back in is the answer, for everything on the
//! way at once.
//!
//! Noise, because no stretch of it looks like another. What comes in is
//! compared with what went out at every delay there could be, and one delay
//! stands out, however faint it is, whatever the room did to it, and whichever
//! way round the cable is. If none does, nothing came back, and the answer is
//! that rather than a number.
//!
//! The burst takes the place of the song in the device's callback, the one
//! place where sound goes out and comes in on the same clock; the engine knows
//! nothing of it. Everything it needs is made when the device is opened.

use std::sync::atomic::{AtomicU32, AtomicU8, AtomicUsize, Ordering::*};

use applause_dsp::fft::Fft;

/// Samples of noise. The longer it is the fainter it may be.
const BURST: usize = 4096;
/// How loud it is at its peaks: quiet enough for headphones that are still on.
const LEVEL: f32 = 0.1;
/// The longest way there and back that is found, in seconds.
const LONGEST: f32 = 0.6;
/// How far one delay has to stand out from the rest, as a multiple of their
/// average size. Unrelated noise stays below five.
const CLEAR: f32 = 9.0;

const IDLE: u8 = 0;
const ASKED: u8 = 1;
const RUNNING: u8 = 2;
const DONE: u8 = 3;

/// One measurement, shared by the callback that takes it and the session that
/// asks for it. Never dropped by the callback: the device holds it too.
pub(crate) struct Measure {
    state: AtomicU8,
    at: AtomicUsize,
    burst: Box<[f32]>,
    /// What came in, as bits, since both sides hold it.
    heard: Box<[AtomicU32]>,
}

impl Measure {
    pub fn new(sample_rate: f32) -> Self {
        let mut seed = 0x9e37_79b9u32;
        let noise = || {
            // Xorshift. The same burst every time, which is as good as another.
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let window = BURST + (sample_rate * LONGEST) as usize;
        Self {
            state: AtomicU8::new(IDLE),
            at: AtomicUsize::new(0),
            burst: std::iter::repeat_with(noise)
                .take(BURST)
                .map(|s| s * LEVEL)
                .collect(),
            heard: (0..window).map(|_| AtomicU32::new(0)).collect(),
        }
    }

    /// Begin one at the next callback.
    pub fn ask(&self) {
        self.state.store(ASKED, Release);
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state.load(Acquire), ASKED | RUNNING)
    }

    /// In the callback, with what came in and what is about to go out, both
    /// interleaved and equally many frames long. Two loads when there is
    /// nothing to do; never allocates or waits.
    #[inline]
    pub fn run(&self, heard: &[f32], ins: usize, out: &mut [f32], outs: usize) {
        match self.state.load(Acquire) {
            IDLE | DONE => return,
            ASKED => {
                self.at.store(0, Relaxed);
                self.state.store(RUNNING, Relaxed);
            }
            _ => {}
        }
        let at = self.at.load(Relaxed);
        let frames = out.len() / outs.max(1);
        for f in 0..frames {
            let s = self.burst.get(at + f).copied().unwrap_or(0.0);
            // The front pair: a cable may be in either.
            for (c, o) in out[f * outs..(f + 1) * outs].iter_mut().enumerate() {
                *o = if c < 2 { s } else { 0.0 };
            }
            if let Some(to) = self.heard.get(at + f) {
                // Whichever input it comes back to.
                let frame = heard.get(f * ins..(f + 1) * ins).unwrap_or(&[]);
                to.store(frame.iter().sum::<f32>().to_bits(), Relaxed);
            }
        }
        self.at.store(at + frames, Relaxed);
        if at + frames >= self.heard.len() {
            self.state.store(DONE, Release);
        }
    }

    /// Something got in the way of a callback, so what went out and what came
    /// in no longer match: from the beginning again.
    pub fn interrupted(&self) {
        let _ = self
            .state
            .compare_exchange(RUNNING, ASKED, Relaxed, Relaxed);
    }

    /// What came of it, once: how many samples late the burst came back, or
    /// `None` if it did not. Takes some milliseconds.
    pub fn result(&self) -> Option<Option<u32>> {
        if self
            .state
            .compare_exchange(DONE, IDLE, Acquire, Relaxed)
            .is_err()
        {
            return None;
        }
        let heard: Vec<f32> = self
            .heard
            .iter()
            .map(|s| f32::from_bits(s.load(Relaxed)))
            .collect();
        Some(delay_of(&self.burst, &heard))
    }
}

/// How far into `heard` there is something like `burst`, either way up.
fn delay_of(burst: &[f32], heard: &[f32]) -> Option<u32> {
    // Compared at every delay at once, by way of their spectra. Two real
    // signals are one complex one, and the second of them is left out of the
    // rounding by being no longer than it has to be.
    let n = (heard.len() + burst.len()).next_power_of_two();
    let mut fft = Fft::new(n);
    let mut spectrum = |x: &[f32]| {
        let mut re = x.to_vec();
        re.resize(n, 0.0);
        let mut im = vec![0.0; n];
        fft.forward(&mut re, &mut im);
        (re, im)
    };
    let (ar, ai) = spectrum(heard);
    let (br, bi) = spectrum(burst);
    // Heard times the mirror image of the burst; and the inverse transform is
    // the forward one of the conjugate, whose real part is the same.
    let mut re: Vec<f32> = (0..n).map(|k| ar[k] * br[k] + ai[k] * bi[k]).collect();
    let mut im: Vec<f32> = (0..n).map(|k| ar[k] * bi[k] - ai[k] * br[k]).collect();
    fft.forward(&mut re, &mut im);
    let likeness = &re[..heard.len() - burst.len() + 1];
    let (at, peak) = likeness
        .iter()
        .map(|x| x.abs())
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let power: f32 = likeness.iter().map(|x| x * x).sum::<f32>() / likeness.len() as f32;
    // Digital silence has no likeness to anything, and neither has a burst too
    // faint for its sum to be told from the rounding.
    (peak > 1e-6 && peak > CLEAR * power.sqrt()).then_some(at as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run a whole one, `wire` being given what goes out and giving what comes
    /// in, a sample at a time.
    fn through(block: usize, rate: f32, mut wire: impl FnMut(f32) -> f32) -> Option<u32> {
        let m = Measure::new(rate);
        let mut back = vec![0.0; block];
        m.ask();
        while m.is_running() {
            let mut out = vec![9.0; block * 2];
            m.run(&back, 1, &mut out, 2);
            assert!(out.iter().all(|s| s.abs() <= LEVEL), "no song under it");
            back = out.chunks(2).map(|f| wire(f[0])).collect();
        }
        m.result().expect("it is over")
    }

    fn delayed(by: usize) -> impl FnMut(f32) -> f32 {
        let mut line = std::collections::VecDeque::from(vec![0.0; by]);
        move |s| {
            line.push_back(s);
            line.pop_front().unwrap()
        }
    }

    #[test]
    fn the_way_round_is_found_to_the_sample() {
        for (block, by) in [(64, 0), (256, 777), (1024, 3_000), (100, 25_000)] {
            let found = through(block, 48_000.0, delayed(by));
            assert_eq!(found, Some((by + block) as u32), "blocks of {block}");
        }
        assert_eq!(through(512, 192_000.0, delayed(90_000)), Some(90_512));
    }

    #[test]
    fn faint_upside_down_and_in_a_noisy_room_it_is_still_found() {
        let (mut line, mut echo) = (delayed(2_000), delayed(2_900));
        let mut seed = 1u32;
        let found = through(256, 48_000.0, |s| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let room = (seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
            // The noise is twice as loud as what is listened for.
            -0.05 * line(s) + 0.03 * echo(s) + 0.01 * room
        });
        assert_eq!(found, Some(2_256));
    }

    #[test]
    fn nothing_coming_back_is_not_a_number() {
        assert_eq!(through(256, 48_000.0, |_| 0.0), None, "no cable");
        let mut seed = 1u32;
        let hiss = |_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32 - 0.5
        };
        assert_eq!(through(256, 48_000.0, hiss), None, "only a noisy input");
        let mut t = 0.0f32;
        let hum = |_| {
            t += 50.0 / 48_000.0;
            (t * std::f32::consts::TAU).sin() * 0.3
        };
        assert_eq!(through(256, 48_000.0, hum), None, "nor hum");
    }

    #[test]
    fn one_that_was_interrupted_begins_again() {
        let m = Measure::new(48_000.0);
        let mut wire = delayed(500);
        let mut back = vec![0.0; 256];
        m.ask();
        let mut blocks = 0;
        while m.is_running() {
            let mut out = vec![0.0; 256];
            m.run(&back, 1, &mut out, 1);
            back = out.iter().map(|s| wire(*s)).collect();
            blocks += 1;
            if blocks == 20 {
                // Some of what was on its way is lost.
                wire = delayed(500);
                m.interrupted();
            }
        }
        assert_eq!(m.result(), Some(Some(756)));
        assert_eq!(m.result(), None, "told once");
    }
}
