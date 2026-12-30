//! **A picture of a sound**, for an editor: one note of it, played here and now
//! by the synth itself, so that what is drawn is what will be heard, filters,
//! sequences, noise and all.

use applause_plugin::{NoteEvent, Plugin};

use super::draw::Drawing;
use super::ChipSynth;

/// Played at this, whatever the project is at.
pub const RATE: f32 = 48_000.0;
/// How long the key is down, and how long it is listened to, in seconds.
pub const HELD: f32 = 1.0;
pub const SECONDS: f32 = 1.5;
/// Pieces the outline is in.
const PIECES: usize = 300;

/// One note of a sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glimpse {
    /// Three cycles from where it is loudest.
    pub cycles: Vec<f32>,
    /// The lowest and highest of each piece of the whole note, in order.
    pub outline: Vec<(f32, f32)>,
    /// The highest of it all, to draw the rest by.
    pub peak: f32,
}

/// Play `pitch` on a synth set to `params`, with `drawing`.
pub fn glimpse(params: &[(u32, f32)], drawing: &Drawing, pitch: u8) -> Glimpse {
    let mut s = ChipSynth::new();
    s.load(params, drawing);
    s.prepare(RATE, 512);
    let n = (RATE * SECONDS) as usize;
    let off = (RATE * HELD) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for (b, (l, r)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
        let now = b * 512;
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.8,
            channel: 0,
        };
        let up = NoteEvent::Off {
            frame: (off - off.min(now)) as u32,
            pitch,
            channel: 0,
        };
        let due: &[NoteEvent] = match now {
            0 => &[on],
            _ if (now..now + l.len()).contains(&off) => &[up],
            _ => &[],
        };
        s.process(l, r, due);
    }
    // A sound at one side is as good as one in the middle.
    let y: Vec<f32> = l.iter().zip(&r).map(|(l, r)| (l + r) * 0.5).collect();
    let outline: Vec<(f32, f32)> = y
        .chunks(n / PIECES)
        .map(|c| c.iter().fold((0.0, 0.0), |(a, b), y| (y.min(a), y.max(b))))
        .collect();
    let peak = outline.iter().fold(0.0f32, |m, (a, b)| m.max(-a).max(*b));
    // Where it is loudest, but past the click at the front of it.
    let loudest = (2..PIECES * 2 / 3)
        .max_by(|a, b| {
            let size = |n: &usize| outline[*n].1 - outline[*n].0;
            size(a).total_cmp(&size(b)).then(b.cmp(a))
        })
        .unwrap_or(0);
    let hz = 440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0);
    let long = (3.0 * RATE / hz) as usize;
    let from = (loudest * n / PIECES).min(n - 2 * long - 1);
    // Beginning where it comes up through the middle, as a scope does.
    let up = (from..from + long).find(|&k| y[k] <= 0.0 && y[k + 1] > 0.0);
    let from = up.unwrap_or(from);
    Glimpse {
        cycles: y[from..from + long].to_vec(),
        outline,
        peak,
    }
}

#[cfg(test)]
mod tests {
    use super::super::presets::Sound;
    use super::*;

    #[test]
    fn a_picture_shows_the_note_and_where_it_ends() {
        let s = Sound::named("NES lead 50%").unwrap();
        let g = glimpse(&s.params(), &s.drawing(), 60);
        assert!(g.peak > 0.05);
        assert!((g.cycles.len() as f32 - 3.0 * RATE / 261.63).abs() < 2.0);
        let tall = |t: f32| {
            let (a, b) = g.outline[(t / SECONDS * g.outline.len() as f32) as usize];
            b - a
        };
        assert!(tall(0.5) > g.peak && tall(1.4) < 0.1 * g.peak);
        // A square, sagging between its edges as the machine's output let it.
        let most = g.cycles.iter().fold(0.0f32, |m, y| m.max(y.abs()));
        let ends = g.cycles.iter().filter(|y| y.abs() > 0.5 * most).count();
        assert!(ends > g.cycles.len() / 2, "{ends}");
    }
}
