//! **Notes by ear and not by key**: at exact ratios to one another, whatever the
//! song is tuned to, and off their keys by so many cents.
//!
//! An interval is counted from a note as it *sounds*: its key in the song's tuning
//! and what it is off that. Where the answer is no key's pitch it is the nearest
//! key's that is free, and a little off. So a fifth of 3/2 over C is a G that is two
//! cents sharp, and it goes on being a fifth when the two are moved together.

use applause_model::document::Command;
use applause_model::ids::{ClipId, IdAlloc, NoteId};
use applause_model::note::{Expression, Note, NoteCommand, MOST_TUNE};
use applause_model::tuning::{self, place, Spot, Tuning};
use applause_model::Document;
use applause_music::tuning::{by_odd_limit, Ratio};
/// For saying what a note sounds.
pub use applause_music::tuning::{cents_said, hz_of, name_of};
use applause_time::MusicalTime;

use super::notes::{express, moved, Group};

/// The odd limits there are to choose from, and what each adds to the one before.
pub const LIMITS: [(u32, &str); 6] = [
    (5, "thirds, fourths, fifths, sixths"),
    (7, "and the seventh harmonic"),
    (9, "and whole tones"),
    (11, "and the eleventh harmonic"),
    (13, "and the thirteenth"),
    (15, "and semitones"),
];

/// How far from a key a note may be written, in semitones.
const REACH: f64 = MOST_TUNE as f64 / 100.0;

/// The note others are measured from at `at`: the lowest that sounds then, or where
/// nothing does, the lowest of those that ended last. Not one of `but`.
pub fn lowest<'a>(
    notes: impl Iterator<Item = &'a Note> + Clone,
    tuning: Option<&Tuning>,
    at: MusicalTime,
    but: &[NoteId],
) -> Option<(&'a Note, f64)> {
    let heard = notes
        .filter(|n| n.start <= at && !but.contains(&n.id) && !n.expression.muted)
        .filter_map(|n| Some((n, tuning::pitch(tuning, n)?)));
    let end = |n: &Note| n.start + n.len;
    let low = |a: &(&Note, f64), b: &(&Note, f64)| a.1.total_cmp(&b.1);
    if let Some(now) = heard.clone().filter(|(n, _)| end(n) > at).min_by(low) {
        return Some(now);
    }
    let last = heard.clone().map(|(n, _)| end(n)).max()?;
    heard.filter(|(n, _)| end(n) == last).min_by(low)
}

/// An exact interval, and where it puts a note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exact {
    pub ratio: Ratio,
    pub pitch: f64,
}

/// The ratio nearest to what `pitch` is from `from`, of those no odd number of
/// which is over `limit`, in any octave.
pub fn nearest(from: f64, pitch: f64, limit: u32) -> Option<Exact> {
    let cents = (pitch - from) * 100.0;
    let octave = (cents / 1200.0).floor() as i32;
    let all = by_odd_limit(limit);
    let near = (octave..=octave + 1).flat_map(|o| {
        let ratios = all.iter().filter_map(move |r| r.octaves(o));
        ratios.map(|ratio| (ratio, ratio.cents()))
    });
    let (ratio, at) = near.min_by(|a, b| (a.1 - cents).abs().total_cmp(&(b.1 - cents).abs()))?;
    Some(Exact {
        ratio,
        pitch: from + at / 100.0,
    })
}

/// Every one of those between two pitches, from the lowest up.
pub fn between(from: f64, (low, high): (f64, f64), limit: u32) -> Vec<Exact> {
    let octave = |p: f64| ((p - from) / 12.0).floor() as i32;
    let all = by_odd_limit(limit);
    (octave(low)..=octave(high))
        .flat_map(|o| all.iter().filter_map(move |r| r.octaves(o)))
        .map(|ratio| Exact {
            ratio,
            pitch: from + ratio.cents() / 100.0,
        })
        .filter(|e| (low..=high).contains(&e.pitch))
        .collect()
}

/// Where to write `pitch`: on `own`, if it is no more than a semitone off that,
/// and else on the nearest key that is free.
pub fn spot(tuning: Option<&Tuning>, pitch: f64, own: Option<u8>, taken: &[u8]) -> Option<Spot> {
    let here = own.filter(|k| !taken.contains(k)).and_then(|key| {
        let off = (pitch - tuning::sounds(tuning, key)?) * 100.0;
        (off.abs() <= 100.0).then(|| Spot {
            key,
            cents: if off.abs() < 1e-3 { 0.0 } else { off as f32 },
        })
    });
    here.or_else(|| place(tuning, pitch, taken, REACH))
}

/// The keys that have a note at some time in a stretch, on a channel.
pub fn taken<'a>(
    notes: impl Iterator<Item = &'a Note>,
    (from, to): (MusicalTime, MusicalTime),
    channel: u8,
    but: &[NoteId],
) -> Vec<u8> {
    let there = notes.filter(|n| {
        let meets = n.start < to && n.start + n.len > from;
        meets && n.expression.channel == channel && !but.contains(&n.id)
    });
    there.map(|n| n.pitch).collect()
}

fn clip_notes<'a>(doc: &'a Document, g: &Group) -> &'a [Note] {
    let clip = doc.track(g.track).and_then(|t| t.clips.iter().find(|c| c.id == g.clip));
    clip.map_or(&[], |c| &c.notes)
}

/// **Notes at ratios**: for each of these a note at each interval from it, in
/// cents, as long and as loud. One that is there already is not put there again.
pub fn add(
    doc: &Document,
    groups: &[Group],
    intervals: &[f64],
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let (mut cmds, mut fresh) = (Vec::new(), Vec::new());
    for g in groups {
        let tuning = doc.tuning_of(g.track);
        let mut all: Vec<Note> = clip_notes(doc, g).to_vec();
        for n in &g.notes {
            let Some(from) = tuning::pitch(tuning, n) else {
                continue;
            };
            let over = (n.start, n.start + n.len);
            for cents in intervals {
                let pitch = from + cents / 100.0;
                let same = |m: &&Note| {
                    let close = |p: f64| (p - pitch).abs() < 0.005;
                    m.start == n.start && tuning::pitch(tuning, m).is_some_and(close)
                };
                if all.iter().find(same).is_some() {
                    continue;
                }
                let taken = taken(all.iter(), over, n.expression.channel, &[]);
                let Some(spot) = spot(tuning, pitch, None, &taken) else {
                    continue;
                };
                let id = ids.note();
                let note = Note {
                    id,
                    pitch: spot.key,
                    expression: Expression {
                        tune: spot.cents,
                        channel: n.expression.channel,
                        ..Expression::default()
                    },
                    ..n.clone()
                };
                cmds.push(
                    NoteCommand::Add {
                        track: g.track,
                        clip: g.clip,
                        note: id,
                        pitch: note.pitch,
                        start: note.start,
                        len: note.len,
                        velocity: note.velocity,
                    }
                    .into(),
                );
                cmds.extend(note.expression.commands(g.track, g.clip, id));
                fresh.push((g.clip, id));
                all.push(note);
            }
        }
    }
    (cmds, fresh)
}

/// **Chords made exact**: in each chord the lowest note stays, and each of the
/// others goes to the nearest ratio from it. A note by itself is left alone.
pub fn to_ratios(doc: &Document, groups: &[Group], limit: u32) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let tuning = doc.tuning_of(g.track);
        for chord in super::chords::among(&g.notes) {
            let mut all: Vec<(&Note, f64)> = (chord.iter())
                .filter_map(|i| Some((&g.notes[*i], tuning::pitch(tuning, &g.notes[*i])?)))
                .collect();
            all.sort_by(|a, b| a.1.total_cmp(&b.1));
            let Some(((_, from), rest)) = all.split_first() else {
                continue;
            };
            for (n, pitch) in rest {
                if let Some(exact) = nearest(*from, *pitch, limit) {
                    cmds.extend(sounding(doc, g, n, exact.pitch));
                }
            }
        }
    }
    cmds
}

/// What makes `n` sound `pitch`, where it is.
pub fn sounding(doc: &Document, g: &Group, n: &Note, pitch: f64) -> Vec<Command> {
    let over = (n.start, n.start + n.len);
    let taken = taken(clip_notes(doc, g).iter(), over, n.expression.channel, &[n.id]);
    let Some(spot) = spot(doc.tuning_of(g.track), pitch, Some(n.pitch), &taken) else {
        return Vec::new();
    };
    let mut cmds = Vec::new();
    if spot.key != n.pitch {
        cmds.push(moved(g, n, spot.key, n.start));
    }
    cmds.extend(tuned(g, n, spot.cents));
    cmds
}

/// What puts `n` so many cents off its key.
pub fn tuned(g: &Group, n: &Note, cents: f32) -> Vec<Command> {
    let to = Expression {
        tune: cents.clamp(-MOST_TUNE, MOST_TUNE),
        ..n.expression.clone()
    };
    express(g, n, &to)
}

/// **An octave up or down**: as many keys as it is until the track's scale begins
/// again, which in twelve steps is twelve.
pub fn octave(doc: &Document, g: &Group) -> i32 {
    doc.tuning_of(g.track).map_or(12, |t| t.keys_round().clamp(1, 127) as i32)
}

/// What a note is from the lowest of the chord it is in, if it is not that one.
pub fn from_lowest<'a>(
    notes: impl Iterator<Item = &'a Note> + Clone,
    tuning: Option<&Tuning>,
    n: &Note,
) -> Option<f64> {
    let (low, from) = lowest(notes, tuning, n.start, &[])?;
    let sounds = low.start + low.len > n.start;
    (low.id != n.id && sounds).then_some((tuning::pitch(tuning, n)? - from) * 100.0)
}
