//! **Playing a marked recording at another pitch, another length or out of
//! another throat**: pitch-synchronous overlap-add, after E. Moulines and
//! F. Charpentier, "Pitch-synchronous waveform processing techniques for
//! text-to-speech synthesis using diphones" (1990).
//!
//! Every cycle of the recording is cut out with a window two cycles wide, and
//! laid down again as often as the note wants one. The wave inside a cycle is
//! the ringing of the throat after one beat of the vocal folds, and that is not
//! touched, so the voice stays the same person at another pitch. Which cycle is
//! taken is a separate question from how often, which is how the length is
//! changed, and reading the cycle itself faster or slower makes the throat
//! shorter or longer.
//!
//! Several recordings can sound at once. Their cycles are laid down on the same
//! beats, so going from one to the next is a crossfade between two waves that
//! are in step, whatever pitch either was recorded at.
//!
//! Laying a window down needs room before its middle. So what is asked for now
//! comes out [`AHEAD`] later, and whoever calls asks that much early.

use std::f32::consts::{PI, TAU};

use applause_speech::Body;

use crate::sound::Sound;

/// Seconds between asking for a moment of the recording and its middle coming
/// out; also the widest a window can be to either side.
pub(crate) const AHEAD: f32 = 0.012;

const RING: usize = 4096;
/// The highest rate a recording may have.
pub(crate) const FASTEST: f32 = 96_000.0;

/// One recording sounding: where in it, in samples, and how loud, at the
/// beginning of a piece and at its end.
#[derive(Clone, Copy)]
pub(crate) struct Layer<'a> {
    pub sound: &'a Sound,
    pub at: [f32; 2],
    pub gain: [f32; 2],
}

pub(crate) struct Grains {
    ring: Box<[f32; RING]>,
    head: usize,
    /// Samples until the next beat of the voice, the next piece of what has no
    /// voice, and the next splash of breath.
    beat: f32,
    quiet: f32,
    splash: f32,
    /// How far this beat was pushed off its place, to be made up at the next.
    late: f32,
    seed: u32,
    /// What is low in the sound, for tilting it.
    low: f32,
}

impl Default for Grains {
    fn default() -> Self {
        Self {
            ring: Box::new([0.0; RING]),
            head: 0,
            beat: 0.0,
            quiet: 0.0,
            splash: 0.0,
            late: 0.0,
            seed: 0x2545_f491,
            low: 0.0,
        }
    }
}

impl Grains {
    pub fn clear(&mut self) {
        self.ring.fill(0.0);
        (self.beat, self.quiet, self.splash) = (0.0, 0.0, 0.0);
        (self.late, self.low) = (0.0, 0.0);
    }

    fn dice(&mut self) -> f32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x as f32 / u32::MAX as f32
    }

    /// The next of the sound, over `out`. `rate` is what `out` is at, and every
    /// layer's recording too.
    pub fn run(
        &mut self,
        layers: &[Option<Layer<'_>>],
        rate: f32,
        hz: [f32; 2],
        body: &Body,
        out: &mut [f32],
    ) {
        let n = out.len() as f32;
        let quiet_step = 0.004 * rate;
        let noise = body.whisper.max(body.breath * 0.6).clamp(0.0, 1.0);
        let voice = 1.0 - body.whisper.clamp(0.0, 1.0);
        // How much faster a cycle is read: a short throat rings higher.
        let read = 1.0 / body.size.clamp(0.5, 2.0);
        let rough = body.rough.clamp(0.0, 1.0);

        while self.beat < n {
            let t = self.beat.max(0.0);
            let f = t / n;
            let period = rate / (hz[0] + (hz[1] - hz[0]) * f).clamp(20.0, 2000.0);
            let shake = 1.0 - rough * 0.5 * self.dice();
            for layer in layers.iter().flatten() {
                let (at, gain) = (lerp(layer.at, f), lerp(layer.gain, f));
                let m = self.cycle(layer, at);
                let Some((own, voiced)) = own_period(layer.sound, m) else {
                    continue;
                };
                if voiced && gain > 0.0 {
                    let even = (period / own).sqrt().min(2.0);
                    self.lay(
                        layer.sound,
                        m,
                        t,
                        read,
                        rate,
                        gain * even * voice.sqrt() * shake,
                    );
                }
            }
            let push = rough * 0.06 * period * (self.dice() - 0.5);
            self.beat += (period + push - self.late).max(period * 0.5);
            self.late = push;
        }
        self.beat -= n;

        while self.quiet < n {
            let t = self.quiet.max(0.0);
            let f = t / n;
            for layer in layers.iter().flatten() {
                let (mut at, gain) = (lerp(layer.at, f), lerp(layer.gain, f));
                let m = layer.sound.nearest(at);
                if gain > 0.0 && layer.sound.marks.get(m).is_some_and(|m| !m.voiced()) {
                    // The same few milliseconds over and over are a tone: when
                    // the recording hardly moves, look for them round about.
                    if (layer.at[1] - layer.at[0]).abs() < 0.6 * n {
                        at += (self.dice() - 0.5) * 2.0 * quiet_step;
                    }
                    self.window(layer.sound, at, [quiet_step; 2], t, read, rate, gain);
                }
            }
            self.quiet += quiet_step;
        }
        self.quiet -= n;

        // Breath: the same cycles thrown down anyhow, which has the ringing of
        // the throat and no pitch at all.
        if noise > 0.0 {
            while self.splash < n {
                let t = self.splash.max(0.0);
                let f = t / n;
                let gap = rate * 0.0012 * (0.3 + 1.4 * self.dice());
                for layer in layers.iter().flatten() {
                    let (at, gain) = (lerp(layer.at, f), lerp(layer.gain, f));
                    let m = layer.sound.nearest(at);
                    let Some((own, true)) = own_period(layer.sound, m) else {
                        continue;
                    };
                    let sign = if self.dice() < 0.5 { -1.0 } else { 1.0 };
                    let even = (rate * 0.0012 / own).sqrt() * sign * noise.sqrt();
                    self.lay(layer.sound, m, t, read, rate, gain * even);
                }
                self.splash += gap;
            }
            self.splash -= n;
        }

        // Pressed or soft: the high part of it against the low.
        let press = 10f32.powf(body.press.clamp(-1.0, 1.0) * 0.45);
        let pole = 1.0 - (-TAU * 1200.0 / rate).exp();
        for s in out.iter_mut() {
            let x = std::mem::take(&mut self.ring[self.head]);
            self.head = (self.head + 1) % RING;
            self.low += pole * (x - self.low);
            *s = self.low + (x - self.low) * press;
        }
    }

    /// Which cycle to take for a place in the recording. A vowel held on one
    /// cycle is a machine, so one that hardly moves takes them from round about.
    fn cycle(&mut self, layer: &Layer<'_>, at: f32) -> usize {
        let m = layer.sound.nearest(at);
        let marks = &layer.sound.marks;
        if (layer.at[1] - layer.at[0]).abs() > 0.3 || marks.is_empty() {
            return m;
        }
        let aside = (self.dice() * 5.0) as usize;
        let to = (m + aside).saturating_sub(2).min(marks.len() - 1);
        match marks[to].voiced() {
            true => to,
            false => m,
        }
    }

    /// One cycle, with the windows its neighbours give it.
    fn lay(&mut self, sound: &Sound, m: usize, t: f32, read: f32, rate: f32, gain: f32) {
        let marks = &sound.marks;
        let at = marks[m].at();
        let after = marks.get(m + 1).map(|n| n.at() - at);
        let before = m.checked_sub(1).map(|b| at - marks[b].at());
        let right = after.or(before).unwrap_or(1).max(1) as f32;
        let left = before.or(after).unwrap_or(1).max(1) as f32;
        self.window(sound, at as f32, [left, right], t, read, rate, gain);
    }

    /// The recording round `at`, under a window with sides this wide, with its
    /// middle `t` samples from now and [`AHEAD`].
    #[allow(clippy::too_many_arguments)]
    fn window(
        &mut self,
        sound: &Sound,
        at: f32,
        sides: [f32; 2],
        t: f32,
        read: f32,
        rate: f32,
        gain: f32,
    ) {
        let ahead = (AHEAD * rate).min(RING as f32 / 3.0);
        let middle = t + ahead;
        let gain = gain * sound.gain / 32_768.0;
        for (side, width) in sides.into_iter().enumerate() {
            let width = (width / read).min(ahead - 1.0);
            let (from, to) = match side {
                0 => ((middle - width).ceil(), middle.ceil()),
                _ => (middle.ceil(), (middle + width).ceil()),
            };
            if to <= from {
                continue;
            }
            // A raised cosine, by turning a wheel.
            let turn = PI / width;
            let (sin, cos) = turn.sin_cos();
            let (mut y, mut x) = ((from - middle) * turn).sin_cos();
            let mut place = at + (from - middle) * read;
            let mut to_ring = (self.head + from as usize) % RING;
            for _ in 0..(to - from) as usize {
                let weight = 0.5 + 0.5 * x;
                self.ring[to_ring] += gain * weight * between(&sound.samples, place);
                to_ring = (to_ring + 1) % RING;
                place += read;
                (x, y) = (x * cos - y * sin, y * cos + x * sin);
            }
        }
    }
}

#[inline]
fn lerp(v: [f32; 2], f: f32) -> f32 {
    v[0] + (v[1] - v[0]) * f
}

/// The length of the cycle at a mark, and whether it is one.
#[inline]
fn own_period(sound: &Sound, m: usize) -> Option<(f32, bool)> {
    let mark = sound.marks.get(m)?;
    let next = sound.marks.get(m + 1);
    let other = match next {
        Some(n) => n.at() - mark.at(),
        None => mark.at() - sound.marks.get(m.checked_sub(1)?)?.at(),
    };
    Some((other.max(1) as f32, mark.voiced()))
}

/// A sample from between the samples: a cubic through the four nearest.
#[inline]
fn between(samples: &[i16], at: f32) -> f32 {
    let i = at.floor();
    let f = at - i;
    let i = i as isize - 1;
    let s = match usize::try_from(i).ok().and_then(|i| samples.get(i..i + 4)) {
        Some(s) => [s[0], s[1], s[2], s[3]].map(f32::from),
        None => [0, 1, 2, 3].map(|k| {
            let at = usize::try_from(i + k).ok();
            at.and_then(|i| samples.get(i))
                .map_or(0.0, |&s| f32::from(s))
        }),
    };
    let a = 0.5 * (s[2] - s[0]);
    let b = 0.5 * (s[3] - s[1]);
    let d = s[1] - s[2];
    s[1] + f * (a + f * (-3.0 * d - 2.0 * a - b + f * (2.0 * d + a + b)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{pitch, tests::voice};

    fn play(sound: &Sound, seconds: f32, speed: f32, hz: f32, body: &Body) -> Vec<f32> {
        let mut grains = Grains::default();
        let rate = sound.rate;
        let mut out = vec![0.0; (rate * seconds) as usize];
        let mut at = rate * 0.1;
        for piece in out.chunks_mut(100) {
            let to = at + piece.len() as f32 * speed;
            let layer = Layer {
                sound,
                at: [at, to],
                gain: [1.0; 2],
            };
            grains.run(&[Some(layer)], rate, [hz; 2], body, piece);
            at = to;
        }
        out
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|s| s * s).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn a_recording_is_sung_at_any_pitch_in_tune_and_no_louder() {
        let (samples, _) = voice(44_100.0, 1.0, |_| 200.0);
        let sound = Sound::new(&samples, 44_100.0, None);
        for hz in [100.0, 180.0, 200.0, 260.0, 400.0, 620.0] {
            let out = play(&sound, 0.6, 1.0, hz, &Body::default());
            let found = pitch(&out, 44_100.0);
            let mut middle: Vec<f32> = found[20..found.len() - 20].to_vec();
            middle.sort_by(f32::total_cmp);
            let cents = 1200.0 * (middle[middle.len() / 2] / hz).log2();
            assert!(cents.abs() < 8.0, "{cents} cents off at {hz}");
            let level = rms(&out[4410..]) / crate::sound::LEVEL;
            assert!((0.6..1.5).contains(&level), "{level} at {hz}");
        }
    }

    #[test]
    fn played_as_it_was_recorded_it_is_what_was_recorded() {
        let (samples, _) = voice(44_100.0, 1.0, |_| 210.0);
        let sound = Sound::new(&samples, 44_100.0, None);
        let out = play(&sound, 0.5, 1.0, 210.0, &Body::default());
        // The beats may stand a little to one side of where they were.
        let part = &out[8000..12_000];
        let best = (0..400)
            .map(|d| {
                let from = 4410 + 8000 - 800 + d;
                let was = &samples[from..from + part.len()];
                let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
                dot(part, was) / (dot(part, part) * dot(was, was)).sqrt()
            })
            .fold(0.0, f32::max);
        assert!(best > 0.985, "{best}");
    }

    #[test]
    fn held_still_it_goes_on_and_a_whisper_has_no_pitch() {
        let (samples, _) = voice(22_050.0, 0.6, |_| 150.0);
        let sound = Sound::new(&samples, 22_050.0, None);
        let held = play(&sound, 1.0, 0.0, 150.0, &Body::default());
        for piece in held[2205..].chunks(2205) {
            assert!(rms(piece) > 0.1, "{}", rms(piece));
        }
        let whisper = Body {
            whisper: 1.0,
            ..Body::default()
        };
        let out = play(&sound, 1.0, 0.2, 150.0, &whisper);
        assert!((0.08..0.4).contains(&rms(&out[2205..])), "{}", rms(&out));
        let voiced = pitch(&out, 22_050.0).iter().filter(|&&h| h > 0.0).count();
        assert!(voiced < 30, "{voiced}");
    }
}
