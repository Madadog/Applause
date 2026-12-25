//! Chords: pianos, guitars, organs, pads and the machines that chop them.
//!
//! The same shape as [`bass`](crate::bass): [`presets`] to list,
//! [`Preset::play`] to hear, knobs as data. What is different is that a chord
//! has to be laid out before it can be played. The `voicing` module does that, each one
//! as close to the last as it can be, and for a guitar where fingers reach.

mod engines;
mod presets;
pub(crate) mod voicing;

pub use engines::ENGINES;
pub use presets::PRESETS;

use crate::pattern::PatternNote;
use crate::player::{after, Ctx, Ev, Preset, What, STEP};
use applause_time::MusicalTime;
use voicing::Voicing;

/// Every comping preset.
pub fn presets() -> &'static [Preset] {
    PRESETS
}

/// The comping preset with this id.
pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// Turns events into notes against each chord's voicing.
pub(crate) fn resolve(events: &[Ev], ctx: &Ctx) -> Vec<PatternNote> {
    let voicings = voicing::lead(ctx);
    let spread = ctx.knobs.or("strum", 0.0) as i64;
    let mut out = Vec::new();
    for (e, next) in after(events) {
        let seg = if e.what == What::Next {
            ctx.coming(e.at)
        } else {
            ctx.harmony.index_at(e.heard)
        };
        let v = &voicings[seg];
        let room = next.unwrap_or(ctx.len) - e.at;
        let len = if e.slide { room } else { e.len };
        let mut play = |at: i64, pitch: i32, len: i64, level: f32| {
            let mut pitch = pitch + 12 * e.oct;
            while pitch > ctx.range.1 && e.oct > 0 {
                pitch -= 12;
            }
            // A string struck after the end of the pattern is not struck.
            if at < ctx.len {
                out.push(PatternNote {
                    at: MusicalTime(at),
                    len: MusicalTime(len.clamp(1, ctx.len - at)),
                    pitch: pitch.clamp(0, 127) as u8,
                    velocity: level.clamp(0.05, 1.0),
                });
            }
        };
        let strum = |notes: &[i32],
                     up: bool,
                     len: i64,
                     level: f32,
                     play: &mut dyn FnMut(i64, i32, i64, f32)| {
            let n = notes.len();
            for i in 0..n {
                let pitch = if up { notes[n - 1 - i] } else { notes[i] };
                let late = i as i64 * spread;
                play(
                    e.at + late,
                    pitch,
                    len - late,
                    level * (1.0 - 0.025 * i as f32),
                );
            }
        };
        match e.what {
            What::Chord | What::Next => strum(&v.notes, false, len, e.level, &mut play),
            What::Down => strum(&v.notes, false, len, e.level, &mut play),
            What::Up => {
                // The pick comes back over the thin strings only.
                let from = v.notes.len().saturating_sub(4);
                strum(&v.notes[from..], true, len, e.level * 0.92, &mut play);
            }
            What::Chuck => {
                let from = v.notes.len().saturating_sub(4);
                strum(&v.notes[from..], false, STEP / 4, e.level, &mut play);
            }
            What::Top(n) => {
                let from = v.notes.len().saturating_sub(n as usize);
                strum(&v.notes[from..], false, len, e.level, &mut play);
            }
            What::FromBottom(n) => play(e.at, v.climb(n as i32), len, e.level),
            What::FromTop(n) => play(
                e.at,
                v.climb(v.notes.len() as i32 - 1 - n as i32),
                len,
                e.level,
            ),
            What::Bass => play(e.at, v.bass, len, e.level),
            What::BassFifth => play(e.at, v.other, len, e.level),
            What::Dead => play(e.at, v.notes[0], STEP / 4, e.level),
            // A tone asked for by name is found among the notes held.
            _ => play(e.at, v.notes[0], len, e.level),
        }
    }
    out
}

impl Voicing {
    /// The `n`th note from the bottom, going on into the next octave when the
    /// chord runs out, and into the one below for a negative one.
    fn climb(&self, n: i32) -> i32 {
        let len = self.notes.len() as i32;
        self.notes[n.rem_euclid(len) as usize] + 12 * n.div_euclid(len)
    }
}
