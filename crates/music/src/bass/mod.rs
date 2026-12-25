//! Bass lines: a large set of presets over a score of engines.
//!
//! [`presets`] is the list to show somebody; [`Preset::play`] is the line. The
//! knobs are the same data a groove's are, so "loosen up that two-beat" or
//! "the stride, in octaves" is one of them turned.

mod engines;
mod presets;

pub use engines::ENGINES;
pub use presets::PRESETS;

use crate::dice::roll;
use crate::harmony::{above, fits, full_key, nearest, neighbour, Harmony};
use crate::pattern::PatternNote;
use crate::player::{after, Ctx, Ev, Preset, What, STEP};
use crate::theory::PitchClass;
use applause_time::{MusicalTime, PPQN};

/// Every bass preset.
pub fn presets() -> &'static [Preset] {
    PRESETS
}

/// The bass preset with this id.
pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// Where the root of each chord goes: close to the one before it, and not far
/// from the bottom of the range, which is where basses live.
pub(crate) fn roots(harmony: &Harmony, range: (i32, i32)) -> Vec<i32> {
    let (low, high) = range;
    let home = low + (high - low).min(24) * 2 / 5;
    let mut last = home;
    let mut out = Vec::new();
    for s in harmony.segments() {
        let pc = s.chord.lowest();
        let first = nearest(pc, low, low, high);
        let root = (0..4)
            .map(|n| first + 12 * n)
            .filter(|p| *p <= high)
            .min_by_key(|p| 2 * (p - last).abs() + (p - home).abs())
            .unwrap_or(first);
        out.push(root);
        last = root;
    }
    out
}

/// A note of the chord or the key, as semitones above the bass note.
fn interval(ctx: &Ctx, seg: usize, what: What) -> i32 {
    let chord = ctx.harmony.segments()[seg].chord;
    let key = ctx.harmony.key;
    // Over a slash chord the intervals are still the chord's; only the bottom
    // note is not its root.
    let slash = chord.root.above(chord.lowest()) as i32;
    let of_root = |i: i32| {
        if slash == 0 {
            i
        } else {
            (i + slash).rem_euclid(12)
        }
    };
    match what {
        What::Second => of_root(above::second(chord, key)),
        What::Third => of_root(above::third(chord, key)),
        What::MinorThird => of_root(3),
        What::MajorThird => of_root(4),
        What::Fourth => of_root(above::fourth(chord, key)),
        What::FlatFifth => of_root(6),
        What::Fifth => {
            // The chord's root is the nearest thing a slash bass has to a
            // fifth that fits.
            if slash == 0 {
                above::fifth(chord)
            } else {
                slash
            }
        }
        What::FifthBelow => {
            let up = if slash == 0 {
                above::fifth(chord)
            } else {
                slash
            };
            up - 12
        }
        What::Sixth => of_root(above::sixth(chord, key)),
        What::Seventh => of_root(above::seventh(chord, key)),
        _ => 0,
    }
}

/// Turns events into notes: one line, in range, led from chord to chord.
pub(crate) fn resolve(events: &[Ev], ctx: &Ctx) -> Vec<PatternNote> {
    let (low, high) = ctx.range;
    let roots = roots(&ctx.harmony, ctx.range);
    let key = ctx.harmony.key;
    let fold = |mut p: i32| {
        while p > high {
            p -= 12;
        }
        while p < low {
            p += 12;
        }
        // A range narrower than an octave cannot always be kept to.
        p.clamp(0, 127)
    };
    // First whatever can be looked up where it stands…
    let mut pitches: Vec<Option<i32>> = Vec::with_capacity(events.len());
    for e in events {
        let seg = ctx.harmony.index_at(e.heard);
        let s = &ctx.harmony.segments()[seg];
        let root = roots[seg];
        let pitch = match e.what {
            What::Lead | What::Dead => None,
            What::Pitch(p) => Some(fold(p)),
            What::Next | What::Run(_) => {
                let target = fold(roots[ctx.coming(e.at)]);
                match e.what {
                    What::Run(n) => {
                        // A run with no room under its target comes from above,
                        // all of it, rather than breaking in two.
                        let n = n as i32;
                        let room = steps_from(ctx, target, -4) >= low;
                        let n = if n < 0 && !room { -n } else { n };
                        let p = fold(steps_from(ctx, target, n));
                        // A step that is slow enough to be heard with the chord
                        // is not the note just under one of the chord's.
                        let grates = e.len >= PPQN && !fits(s.chord, p) && fits(s.chord, p + 1);
                        Some(fold(p + grates as i32))
                    }
                    _ => Some(target + 12 * e.oct),
                }
            }
            What::Scale(n) => Some(fold(steps_from(ctx, root, n as i32))),
            _ => Some(fold(root + interval(ctx, seg, e.what) + 12 * e.oct)),
        };
        // A new chord and a new bar are told by a note that belongs to them.
        let first = e.heard == s.at || e.heard % ctx.bar == 0;
        let grounded = pitch.map(|p| if first && !fits(s.chord, p) { root } else { p });
        pitches.push(grounded);
    }
    // …then what depends on its neighbours, from the end so that a lead into
    // a lead knows where it is going.
    let mut ahead = fold(roots[0]);
    for i in (0..events.len()).rev() {
        let e = &events[i];
        match e.what {
            What::Lead => {
                let before = pitches[..i].iter().rev().flatten().next().copied();
                let from = before.unwrap_or(ahead);
                let up = match from.cmp(&ahead) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Greater => 1,
                    _ if roll(ctx.seed, "side", e.at, 0) < 0.5 => -1,
                    _ => 1,
                };
                let chromatic = roll(ctx.seed, "chromatic", e.at, 0) < 0.5;
                let step = |dir: i32| {
                    if chromatic {
                        ahead + dir
                    } else {
                        neighbour(key, ahead, dir)
                    }
                };
                let mut p = step(up);
                if p == from || p < low || p > high {
                    p = step(-up);
                }
                // At the bottom of the range the only way in is from above.
                pitches[i] = Some(if p < low { step(1) } else { p });
                ahead = pitches[i].unwrap_or(ahead);
            }
            What::Dead => {}
            _ => ahead = pitches[i].unwrap_or(ahead),
        }
    }
    let mut last = roots[0];
    after(events)
        .into_iter()
        .zip(pitches)
        .map(|((e, next), p)| {
            // A dead note is struck where the hand is, but nobody reaches up
            // to the octave for one.
            let pitch = p.unwrap_or_else(|| {
                let root = roots[ctx.harmony.index_at(e.heard)];
                if last - root >= 12 {
                    root
                } else {
                    last
                }
            });
            last = pitch;
            let room = next.unwrap_or(ctx.len) - e.at;
            let len = if e.what.is_dead() {
                e.len.min(STEP / 2)
            } else if e.slide {
                room + STEP / 4
            } else {
                e.len.min(room)
            };
            PatternNote {
                at: MusicalTime(e.at),
                len: MusicalTime(len),
                pitch: pitch.clamp(0, 127) as u8,
                velocity: e.level,
            }
        })
        .collect()
}

/// So many notes of the key from a pitch, which need not be one of them.
pub(crate) fn steps_from(ctx: &Ctx, pitch: i32, n: i32) -> i32 {
    let mut p = pitch;
    for _ in 0..n.abs() {
        p = neighbour(ctx.harmony.key, p, n.signum());
    }
    p
}

/// Whether a pitch is one of the key's seven.
pub(crate) fn in_key(ctx: &Ctx, pitch: i32) -> bool {
    full_key(ctx.harmony.key).contains(PitchClass::new(pitch))
}
