//! **What a recording sounds like**, in few enough numbers to compare thousands of them: how
//! alike two are, and what key one is in.
//!
//! [`Like`] is how much there is in each part of the range, low to high, at the moment it is
//! struck, soon after, later and on the whole; and how it begins and how long it lasts. So a
//! kick is near other kicks, and nearest to those as deep and as short. How loud it is and
//! what silence it begins with make no difference.
//!
//! [`key`] adds up how much of each of the twelve notes there is, in every octave, and sees
//! which key's that is most like: C. Krumhansl and E. Kessler's ratings of how well each note
//! fits one (*Psychological Review* 89, 1982), as in Krumhansl's own way of finding keys.

use crate::fft::Real;

/// The parts of the range, as many to an octave as tell a tom from a kick.
const BANDS: usize = 20;
const LOWEST: f32 = 35.0;
const HIGHEST: f32 = 16_000.0;
/// From when to when after it begins, in seconds; and then the whole.
const TIMES: [(f32, f32); 4] = [(0.0, 0.04), (0.04, 0.14), (0.14, 0.5), (0.5, 2.0)];
/// What is this far under the loudest is not there, in decibels.
const FLOOR: f32 = -60.0;
/// How much of it is listened to, in seconds.
pub const ENOUGH: f32 = 12.0;

const SIZE: usize = BANDS * (TIMES.len() + 1) + 4;

/// What one sounds like.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Like([u8; SIZE]);

impl Like {
    /// As it is written down, and read again.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Some(Self(bytes.try_into().ok()?))
    }

    /// Of `x`, at so many samples a second, or nothing of silence.
    pub fn of(x: &[f32], rate: f32) -> Option<Self> {
        let x = begun(x, rate)?;
        let size = ((rate * 0.03) as usize).next_power_of_two().max(64);
        let hop = size / 4;
        let mut fft = Real::new(size);
        let window: Vec<f32> = (0..size).map(|k| hann(k, size)).collect();
        let (mut re, mut im) = (vec![0.0; size / 2 + 1], vec![0.0; size / 2 + 1]);
        let octaves = (HIGHEST / LOWEST).log2();
        let place = |hz: f32| (hz / LOWEST).log2() / octaves * BANDS as f32 - 0.5;
        // Where each frequency belongs: between two parts, to both of them.
        let belongs: Vec<Option<(usize, f32)>> = (0..=size / 2)
            .map(|k| {
                let at = place((k as f32 * rate / size as f32).max(LOWEST));
                (at < BANDS as f32).then(|| (at.max(0.0) as usize, at.max(0.0).fract()))
            })
            .collect();
        let mut frames: Vec<[f32; BANDS]> = Vec::new();
        let mut piece = vec![0.0; size];
        for from in (0..x.len()).step_by(hop) {
            for (k, (p, w)) in piece.iter_mut().zip(&window).enumerate() {
                // The first is centred on where it begins.
                let at = (from + k).checked_sub(size / 2);
                *p = at.and_then(|at| x.get(at)).copied().unwrap_or(0.0) * w;
            }
            fft.forward(&piece, &mut re, &mut im);
            let mut bands = [0.0f32; BANDS];
            for (k, to) in belongs.iter().enumerate() {
                if let Some((band, over)) = *to {
                    let power = re[k] * re[k] + im[k] * im[k];
                    bands[band] += power * (1.0 - over);
                    bands[(band + 1).min(BANDS - 1)] += power * over;
                }
            }
            frames.push(bands);
        }
        let second = hop as f32 / rate;
        let all: Vec<f32> = frames.iter().map(|f| f.iter().sum()).collect();
        let loudest = all.iter().fold(0.0f32, |m, x| m.max(*x));
        if loudest <= 0.0 {
            return None;
        }

        let mut out = [0u8; SIZE];
        let whole = (0.0, x.len() as f32 / rate);
        for ((from, to), out) in TIMES.into_iter().chain([whole]).zip(out.chunks_exact_mut(BANDS)) {
            let from = (from / second) as usize;
            let to = ((to / second) as usize).max(from + 1).min(frames.len().max(from + 1));
            let some = frames.get(from..to.min(frames.len())).unwrap_or_default();
            let mut mean = [0.0f32; BANDS];
            for f in some {
                mean.iter_mut().zip(f).for_each(|(m, f)| *m += f / (to - from) as f32);
            }
            for (out, m) in out.iter_mut().zip(mean) {
                let db = 10.0 * (m / loudest).max(1e-9).log10();
                *out = ((1.0 - db / FLOOR).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }

        // How long it takes to be loud, how long until it is a hundredth of that, how long it
        // lasts at all, and how often it begins again.
        let first = all.iter().position(|x| *x > loudest * 0.5).unwrap_or(0);
        let last = all.iter().rposition(|x| *x > loudest * 0.01).unwrap_or(0);
        let again = all.windows(3).filter(|w| w[2] > w[0] * 4.0 && w[2] > loudest * 0.02).count();
        let long = |frames: usize, most: f32| {
            (1.0 + frames as f32 * second / 0.02).log2() / (1.0 + most / 0.02).log2()
        };
        let often = again as f32 / (all.len() as f32 * second).max(0.5);
        let shape = [
            long(first, 2.0),
            long(last, ENOUGH),
            long(all.len(), ENOUGH),
            (often / 10.0).sqrt(),
        ];
        for (out, x) in out[BANDS * (TIMES.len() + 1)..].iter_mut().zip(shape) {
            *out = (x.clamp(0.0, 1.0) * 255.0) as u8;
        }
        Some(Self(out))
    }

    /// How unlike two are: 0 is the same, and much over 1 nothing like it.
    pub fn from(&self, other: &Self) -> f32 {
        let times = TIMES.len() + 1;
        let bands = |k: usize| k * BANDS..(k + 1) * BANDS;
        let mut sum = 0.0;
        for (k, much) in [1.5, 1.2, 1.0, 0.6, 1.0].into_iter().enumerate() {
            let apart = self.0[bands(k)].iter().zip(&other.0[bands(k)]);
            let apart = apart.map(|(a, b)| f32::from(a.abs_diff(*b)) / 255.0);
            sum += much * apart.map(|d| d * d).sum::<f32>() / BANDS as f32;
        }
        for (k, much) in [0.5, 1.0, 0.5, 0.8].into_iter().enumerate() {
            let at = times * BANDS + k;
            let d = f32::from(self.0[at].abs_diff(other.0[at])) / 255.0;
            sum += much * d * d;
        }
        sum.sqrt() * 2.0
    }
}

fn hann(k: usize, n: usize) -> f32 {
    0.5 - 0.5 * (std::f32::consts::TAU * k as f32 / n as f32).cos()
}

/// From where something is to be heard, for as long as is listened.
fn begun(x: &[f32], rate: f32) -> Option<&[f32]> {
    let most = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if !(most > 1e-5 && most.is_finite() && rate.is_finite() && rate >= 4_000.0) {
        return None;
    }
    let from = x.iter().position(|x| x.abs() > most * 0.02)?;
    let x = &x[from.saturating_sub((rate * 0.001) as usize)..];
    Some(&x[..x.len().min((rate * ENOUGH) as usize)])
}

/// A key: its first note, from C, and whether it is a minor one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Key {
    pub root: u8,
    pub minor: bool,
}

impl Key {
    /// Its seven notes, a bit each from C up. Of a minor one those of the major key
    /// that has the same.
    pub fn notes(self) -> u16 {
        let major = 0b1010_1011_0101u16;
        let root = (u32::from(self.root) + if self.minor { 3 } else { 0 }) % 12;
        (major << root | major >> (12 - root)) & 0xFFF
    }

    /// How many notes one has that the other has not: none for a key and its
    /// relative, one for its neighbours.
    pub fn apart(self, other: Key) -> u32 {
        (self.notes() & !other.notes()).count_ones()
    }
}

const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
/// How like a key it has to be.
const SURE: f32 = 0.6;

/// How strong a part of a tone over its first may be, as far as it goes here.
const PART: f32 = 1.0;

/// How much there is of each of the twelve notes in `x`, from C, in shares of all of them:
/// nothing of drums, nor of noise.
pub fn notes(x: &[f32], rate: f32) -> Option<[f32; 12]> {
    let x = begun(x, rate)?;
    let size = ((rate * 0.16) as usize).next_power_of_two();
    if x.len() < size / 2 {
        return None;
    }
    let mut fft = Real::new(size);
    let window: Vec<f32> = (0..size).map(|k| hann(k, size)).collect();
    let (mut re, mut im) = (vec![0.0; size / 2 + 1], vec![0.0; size / 2 + 1]);
    let mut piece = vec![0.0; size];
    let mut much = [0.0f32; 12];
    let mut tones: Vec<(f32, f32)> = Vec::new();
    let mut peaks = 0.0f32;
    let mut rest = 0.0f32;
    for from in (0..x.len()).step_by(size / 2) {
        for (k, (p, w)) in piece.iter_mut().zip(&window).enumerate() {
            *p = x.get(from + k).copied().unwrap_or(0.0) * w;
        }
        fft.forward(&piece, &mut re, &mut im);
        let mut size_of: Vec<f32> = re.iter().zip(&im).map(|(r, i)| (r * r + i * i).sqrt()).collect();
        // A tone stands out of what is round it, and noise does not.
        let hz = rate / size as f32;
        let (low, high) = ((60.0 / hz) as usize, ((2_000.0 / hz) as usize).min(size_of.len() - 3));
        size_of.iter_mut().for_each(|x| *x = x.sqrt());
        tones.clear();
        for k in low.max(3)..high {
            let [a, b, c] = [size_of[k - 1], size_of[k], size_of[k + 1]];
            rest += b;
            if b <= a || b < c {
                continue;
            }
            let round = (size_of[k - 3] + size_of[k - 2] + size_of[k + 2] + size_of[k + 3]) / 4.0;
            if b < 1.6 * round {
                continue;
            }
            let over = 0.5 * (a - c) / (a - 2.0 * b + c);
            tones.push((k as f32 + over, b));
            peaks += a + b + c;
        }
        for (i, &(at, b)) in tones.iter().enumerate() {
            // What is over a lower tone is likely to be a part of that, and only what it has
            // more than such a part would is a note of its own.
            let part = |&(low, of): &(f32, f32)| {
                let times = at / low;
                let whole = times.round();
                let is = whole >= 2.0 && whole <= 12.0 && (times / whole - 1.0).abs() < 0.012;
                is.then_some(of * PART)
            };
            let b = b - tones[..i].iter().filter_map(part).fold(0.0, f32::max);
            if b <= 0.0 {
                continue;
            }
            let note = 69.0 + 12.0 * (at * hz / 440.0).log2();
            // Halfway between two it is nobody's.
            let off = (note - note.round()).abs();
            much[note.round() as usize % 12] += b * (1.0 - 1.5 * off).max(0.0);
        }
    }
    let all: f32 = much.iter().sum();
    (peaks >= 0.25 * rest && all > 0.0).then(|| much.map(|x| x / all))
}

/// The key of `x`, if what there is in it is a key's.
pub fn key(x: &[f32], rate: f32) -> Option<Key> {
    let much = notes(x, rate)?;
    let alike = |of: &[f32; 12], root: usize| {
        let mean = much.iter().sum::<f32>() / 12.0;
        let usual = of.iter().sum::<f32>() / 12.0;
        let (mut both, mut a, mut b) = (0.0, 1e-9, 0.0);
        for k in 0..12 {
            let (x, y) = (much[(k + root) % 12] - mean, of[k] - usual);
            (both, a, b) = (both + x * y, a + x * x, b + y * y);
        }
        both / f32::sqrt(a * b)
    };
    let all = (0..24).map(|k| (alike([&MAJOR, &MINOR][k / 12], k % 12), k));
    let (sure, k) = all.max_by(|a, b| a.0.total_cmp(&b.0))?;
    (sure > SURE).then_some(Key { root: (k % 12) as u8, minor: k >= 12 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: f32 = 44_100.0;

    struct Chance(u32);

    impl Chance {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
        }
    }

    /// A tone that falls from `from` to `to` in a moment, and dies away in `lasts`.
    fn kick(from: f32, to: f32, lasts: f32) -> Vec<f32> {
        let mut turn = 0.0;
        let one = |k: usize| {
            let t = k as f32 / RATE;
            turn += TAU * (to + (from - to) * (-t / 0.02).exp()) / RATE;
            turn.sin() * (-t * 5.0 / lasts).exp()
        };
        (0..(RATE * lasts) as usize).map(one).collect()
    }

    /// Noise above about `hz`, with `tone` in it.
    fn hit(hz: f32, tone: f32, lasts: f32, seed: u32) -> Vec<f32> {
        let (mut noise, mut low) = (Chance(seed), 0.0);
        let one = |k: usize| {
            let t = k as f32 / RATE;
            let x = noise.next();
            low += (x - low) * (TAU * hz / RATE).min(0.9);
            ((x - low) + tone * (TAU * 190.0 * t).sin()) * (-t * 5.0 / lasts).exp()
        };
        (0..(RATE * lasts) as usize).map(one).collect()
    }

    fn of(x: &[f32]) -> Like {
        Like::of(x, RATE).unwrap()
    }

    #[test]
    fn a_kick_is_nearest_to_kicks_a_snare_to_snares_and_a_hat_to_hats() {
        let mut all: Vec<(&str, Like)> = Vec::new();
        for k in 0..6 {
            let f = k as f32 / 5.0;
            all.push(("kick", of(&kick(150.0 + 200.0 * f, 45.0 + 15.0 * f, 0.25 + 0.3 * f))));
            all.push(("snare", of(&hit(500.0 + 900.0 * f, 0.5 + 0.4 * f, 0.15 + 0.15 * f, k + 1))));
            all.push(("hat", of(&hit(7_000.0 + 2_000.0 * f, 0.0, 0.05 + 0.05 * f, k + 9))));
        }
        for (i, (what, like)) in all.iter().enumerate() {
            let mut near: Vec<(f32, &str)> = (all.iter().enumerate())
                .filter(|(k, _)| *k != i)
                .map(|(_, (other, l))| (like.from(l), *other))
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(near[..4].iter().all(|n| n.1 == *what), "{i} {what}: {near:?}");
        }
    }

    #[test]
    fn neither_how_loud_it_is_nor_silence_before_it_nor_the_rate_makes_it_another() {
        let x = kick(250.0, 50.0, 0.4);
        let quiet: Vec<f32> = vec![0.0; 9_000].into_iter().chain(x.iter().map(|x| x * 0.05)).collect();
        let half: Vec<f32> = x.chunks(2).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
        let other = of(&hit(1_000.0, 0.5, 0.2, 3));
        let like = of(&x);
        assert!(like.from(&of(&quiet)) < 0.04, "{}", like.from(&of(&quiet)));
        let slow = Like::of(&half, RATE / 2.0).unwrap();
        assert!(like.from(&slow) < 0.12, "{}", like.from(&slow));
        assert!(like.from(&other) > 0.5, "{}", like.from(&other));
        assert_eq!(Like::from_bytes(like.bytes()), Some(like));
    }

    /// Chords of notes with a few overtones.
    fn chords(all: &[&[u8]]) -> Vec<f32> {
        let mut out = Vec::new();
        for chord in all {
            for k in 0..(RATE * 0.5) as usize {
                let t = k as f32 / RATE;
                let note = |n: &u8| {
                    let hz = 440.0 * ((f32::from(*n) - 69.0) / 12.0).exp2();
                    (1..6).map(|h| (TAU * hz * h as f32 * t).sin() / (h * h) as f32).sum::<f32>()
                };
                out.push(chord.iter().map(note).sum::<f32>() * 0.1 * (-t * 2.0).exp());
            }
        }
        out
    }

    #[test]
    fn chords_are_in_the_key_they_are_in() {
        let (major, minor) = (
            [&[48u8, 60, 64, 67][..], &[53, 60, 65, 69], &[55, 59, 62, 67], &[48, 60, 64, 67]],
            [&[45u8, 57, 60, 64][..], &[50, 57, 62, 65], &[52, 56, 59, 64], &[45, 57, 60, 64]],
        );
        for up in 0..12 {
            for (all, root, is_minor) in [(major, 0, false), (minor, 9, true)] {
                let all = all.map(|c| c.iter().map(|n| n + up).collect::<Vec<u8>>());
                let all: Vec<&[u8]> = all.iter().map(|c| &c[..]).collect();
                let want = Key { root: (root + up) % 12, minor: is_minor };
                assert_eq!(key(&chords(&all), RATE), Some(want), "{up}");
            }
        }
    }

    #[test]
    fn drums_noise_and_silence_have_none() {
        let mut beat = vec![0.0f32; (RATE * 2.0) as usize];
        for k in 0..8 {
            let x = if k % 2 == 0 { kick(300.0, 50.0, 0.3) } else { hit(900.0, 0.4, 0.2, k) };
            let at = (RATE * 0.25) as usize * k as usize;
            beat[at..].iter_mut().zip(x).for_each(|(b, x)| *b += x);
        }
        assert_eq!(key(&beat, RATE), None);
        assert_eq!(key(&hit(20.0, 0.0, 2.0, 5), RATE), None);
        assert_eq!(key(&[0.0; 50_000], RATE), None);
        assert_eq!(Like::of(&[0.0; 50_000], RATE), None);
        assert_eq!(Like::of(&[], RATE), None);
    }

    #[test]
    fn relatives_have_the_same_notes_and_neighbours_all_but_one() {
        let (c, am) = (Key { root: 0, minor: false }, Key { root: 9, minor: true });
        assert_eq!(c.notes(), 0b1010_1011_0101);
        assert_eq!(c.apart(am), 0);
        assert_eq!(c.apart(Key { root: 7, minor: false }), 1);
        assert_eq!(c.apart(Key { root: 6, minor: false }), 5);
    }
}
