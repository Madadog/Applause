//! **A table from a recording**: either one that is a table already, cycle
//! after cycle of a fixed length, as other programs save them; or any sound
//! with a pitch, of which a cycle is taken out at so many places along it.
//!
//! # Cycles by pitch
//!
//! The pitch of the whole is found first ([`crate::sampler::pitch`]). Then, at
//! each place, how long a cycle is *there* is looked for near that: the lag at
//! which the sound is most like itself, in A. de Cheveigné and H. Kawahara's
//! sense (*JASA* 111, 2002), and between two samples by a parabola. So a note
//! that slides or wavers is followed.
//!
//! A cycle cut straight out of a recording does not end where it began, and
//! would click once in every turn. So two are taken, one fading in and the next
//! out, and laid over one another: what is the same in both, which is the note,
//! is as it was, and the ends meet.
//!
//! Every cycle is then turned so that its first harmonic begins at nought
//! ([`waves::align`]), or two that are the same but for where they were cut
//! would put one another out half way between them.

use super::{waves, Between, Table, Wave, FRAMES, LONG};
use crate::sampler::pitch;

/// How many cycles are taken from a sound, if nobody says otherwise.
pub const TAKEN: usize = 64;

/// How a recording is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// As it says itself, or as a table of 2048 samples to a frame if it is as
    /// long as one, or by its pitch.
    Best,
    /// So many samples to a frame.
    Fixed(usize),
    /// So many cycles, by the pitch.
    Pitch(usize),
}

/// The shortest and the longest frame of a file that is a table.
const SIZES: std::ops::RangeInclusive<usize> = 16..=16_384;

/// What is no higher than this is nothing: a silent file of sixteen bits may
/// have a little noise in it on purpose.
const SILENT: f32 = 2e-4;

/// The table a recording makes: what is in its channels together, at `rate`.
/// `says` is the length of a frame if the file has one written in it. `None` if
/// there is nothing in it.
pub fn table(name: &str, sound: &[f32], rate: f32, says: Option<usize>, how: How) -> Option<Table> {
    let clean: Vec<f32>;
    let sound = match sound.iter().all(|x| x.is_finite()) {
        true => sound,
        false => {
            clean = sound
                .iter()
                .map(|x| if x.is_finite() { *x } else { 0.0 })
                .collect();
            &clean
        }
    };
    if sound.len() < 2 || waves::highest(sound) < SILENT {
        return None;
    }
    let says = says.filter(|n| SIZES.contains(n));
    let whole = sound.len() % LONG == 0 && sound.len() / LONG <= FRAMES;
    let frames = match (how, says) {
        (How::Fixed(n), _) => fixed(sound, n.clamp(*SIZES.start(), *SIZES.end())),
        (How::Pitch(many), _) => by_pitch(sound, rate, many),
        (How::Best, Some(n)) => fixed(sound, n),
        (How::Best, None) if whole => fixed(sound, LONG),
        (How::Best, None) => by_pitch(sound, rate, TAKEN),
    };
    let mut frames = frames;
    // One loudness for all of them, so that what gets softer still does.
    let most = frames.iter().map(|f| waves::highest(f)).fold(0.0, f32::max);
    if most < 1e-6 {
        return None;
    }
    let loud = matches!(how, How::Pitch(_)) || most > 1.0;
    for f in frames.iter_mut().filter(|_| loud) {
        f.iter_mut().for_each(|x| *x /= most);
    }
    let mut new = Table::new(name, frames.iter().map(|f| Wave::of(f)).collect());
    new.between = Between::Fade;
    Some(new)
}

/// The sound cut every `size` samples. What is left over at the end is a frame
/// too if it is most of one. Of more than there is room for, as many as there
/// is, from all along it.
fn fixed(sound: &[f32], size: usize) -> Vec<Vec<f32>> {
    let mut pieces: Vec<Vec<f32>> = sound.chunks_exact(size).map(<[f32]>::to_vec).collect();
    let rest = sound.chunks_exact(size).remainder();
    if rest.len() * 2 > size || pieces.is_empty() {
        let mut last = rest.to_vec();
        last.resize(size, 0.0);
        pieces.push(last);
    }
    let many = pieces.len();
    let taken = many.min(FRAMES);
    let at = |k: usize| {
        if taken > 1 {
            k * (many - 1) / (taken - 1)
        } else {
            0
        }
    };
    (0..taken)
        .map(|k| waves::stretched(&pieces[at(k)]))
        .collect()
}

fn by_pitch(sound: &[f32], rate: f32, many: usize) -> Vec<Vec<f32>> {
    let sound = sounding(sound);
    // A sound without a pitch is cut as if it had a low one.
    let period = pitch::guess(sound, rate).map_or(LONG as f32, |hz| rate / hz);
    let known = pitch::guess(sound, rate).is_some();
    let period = f64::from(period).clamp(4.0, sound.len() as f64 / 2.0);
    // One place for each cycle at most: the same one twice is no use.
    let there = ((sound.len() as f64 / period) as usize)
        .saturating_sub(1)
        .max(1);
    let many = many.clamp(1, FRAMES).min(there);
    let room = (sound.len() as f64 - 2.0 * period).max(0.0);
    let mut long = period;
    let cycle = |k: usize| {
        let at = if many > 1 {
            room * k as f64 / (many - 1) as f64
        } else {
            0.0
        };
        if known {
            long = near(sound, at, period, long);
        }
        let mut wave = one(sound, at, long);
        waves::centre(&mut wave);
        waves::align(&mut wave);
        wave
    };
    (0..many).map(cycle).collect()
}

/// The part of a recording that is not the silence before or after it.
fn sounding(sound: &[f32]) -> &[f32] {
    let least = waves::highest(sound) * 0.01;
    let first = sound.iter().position(|x| x.abs() > least).unwrap_or(0);
    let last = sound.iter().rposition(|x| x.abs() > least).unwrap_or(0);
    let sounding = &sound[first..=last.max(first)];
    if sounding.len() < 64 {
        sound
    } else {
        sounding
    }
}

/// How long a cycle is at `at`, looked for about `period` and, if it is as good
/// there, about what it was a moment ago.
fn near(sound: &[f32], at: f64, period: f64, was: f64) -> f64 {
    let x = |k: usize| sound.get(k).copied().unwrap_or(0.0);
    let from = at as usize;
    let long = (period * 1.5).ceil() as usize;
    let (low, high) = (
        (period * 0.84) as usize,
        (period * 1.19).ceil() as usize + 1,
    );
    // Every sample of a short one, and enough of a long one.
    let step = (long / 512).max(1);
    let off = |lag: usize| {
        let (mut off, mut all) = (0.0f64, 1e-12f64);
        for k in (0..long).step_by(step) {
            let (a, b) = (f64::from(x(from + k)), f64::from(x(from + k + lag)));
            off += (a - b) * (a - b);
            all += a * a + b * b;
        }
        let away = (lag as f64 / was).ln().abs();
        off / all + 0.02 * away
    };
    let all: Vec<f64> = (low.max(2)..=high).map(off).collect();
    let best = (0..all.len())
        .min_by(|a, b| all[*a].total_cmp(&all[*b]))
        .unwrap_or(0);
    let lag = (low.max(2) + best) as f64;
    if best == 0 || best + 1 >= all.len() || all[best] > 0.6 {
        return was;
    }
    let (a, b, c) = (all[best - 1], all[best], all[best + 1]);
    let bend = a - 2.0 * b + c;
    lag + if bend > 1e-12 {
        (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

/// Two cycles from `at`, the first fading in and the second out, as one of
/// [`LONG`] samples.
fn one(sound: &[f32], at: f64, period: f64) -> Vec<f32> {
    let step = period / LONG as f64;
    let sample = |k: isize| {
        let k = usize::try_from(k).ok();
        k.and_then(|k| sound.get(k)).copied().unwrap_or(0.0)
    };
    let read = |k: usize| waves::between(sample, at + k as f64 * step, step);
    (0..LONG)
        .map(|k| {
            let part = k as f32 / LONG as f32;
            let fade = 0.5 - 0.5 * (std::f32::consts::PI * part).cos();
            read(k) * fade + read(k + LONG) * (1.0 - fade)
        })
        .collect()
}

/// How long a frame is, if the file says: a `clm ` chunk with `<!>2048 …` in
/// it, which is what several programs write.
pub fn frame_in(file: &[u8]) -> Option<usize> {
    let mut rest = file.get(12..).filter(|_| file.starts_with(b"RIFF"))?;
    while rest.len() >= 8 {
        let long = u32::from_le_bytes(rest[4..8].try_into().ok()?) as usize;
        let inside = &rest[8..];
        if &rest[..4] == b"clm " {
            let inside = inside.get(..long.min(inside.len()))?;
            let number = inside.strip_prefix(b"<!>")?;
            let digits = number.iter().take_while(|c| c.is_ascii_digit());
            let digits: String = digits.take(6).map(|c| char::from(*c)).collect();
            return digits.parse().ok().filter(|n| SIZES.contains(n));
        }
        // A chunk of an odd length has a byte after it.
        rest = inside.get(long.checked_add(long % 2)?..)?;
    }
    None
}

/// A table as a WAV with 2048 samples to a frame, all its frames there, and a
/// `clm ` chunk that says so. In numbers of 32 bits, since what comes between
/// two frames can be higher than either.
pub fn wav(table: &Table) -> Vec<u8> {
    let note = b"<!>2048 10000000 wavetable";
    let data = 4 * LONG * table.long;
    let mut out = Vec::with_capacity(data + 128);
    let chunk = |out: &mut Vec<u8>, name: &[u8; 4], long: usize| {
        out.extend(name);
        out.extend((long as u32).to_le_bytes());
    };
    chunk(&mut out, b"RIFF", 4 + 24 + 8 + note.len() + 8 + data);
    out.extend(b"WAVE");
    chunk(&mut out, b"fmt ", 16);
    let rate = 44_100u32;
    out.extend([3u16, 1].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([rate, 4 * rate].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([4u16, 32].iter().flat_map(|x| x.to_le_bytes()));
    chunk(&mut out, b"clm ", note.len());
    out.extend(note);
    chunk(&mut out, b"data", data);
    for at in 0..table.long {
        out.extend(table.wave(at).iter().flat_map(|x| x.to_le_bytes()));
    }
    out
}
