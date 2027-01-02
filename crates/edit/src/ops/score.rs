//! What an edit on a staff comes to: the same note commands as anywhere else,
//! worked out from where a note is *written*.
//!
//! Two rules keep a performance a performance. A change of **pitch** leaves a
//! note's timing alone. A change of **length or place** gives that one note a
//! clean one, where the score already said it was, and no other note any.

use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_music::detect::Analysis;
use applause_music::notation::spell::{in_key, pitch_of, signed, step_by};
use applause_music::notation::{kit, KitMap, Value, WHOLE};
use applause_music::theory::{Chord, Key};
use applause_time::MusicalTime;

use super::notes::{grow, Group};
use crate::score::{kit_of, name_of, Score};

/// The key signature, key and chord a note at `at` is written in.
pub fn harmony_at(heard: &Analysis, at: MusicalTime) -> (i8, Option<Key>, Option<Chord>) {
    // The same choice the score's bars make: the last key that has begun, or
    // the first one before that.
    let key = (heard.keys.iter().rev().find(|k| k.at <= at))
        .or(heard.keys.first())
        .map(|k| k.key);
    let chord = heard.chord_at(at).map(|c| c.chord);
    (key.map_or(0, |k| k.fifths() as i8), key, chord)
}

fn start_of(doc: &Document, g: &Group) -> MusicalTime {
    doc.track(g.track)
        .and_then(|t| t.clips.iter().find(|c| c.id == g.clip))
        .map_or(MusicalTime::ZERO, |c| c.start)
}

/// What a note at `at` becomes `n` lines-and-spaces up the staff: what the key
/// has there, or on a drum track the drum that is written there.
pub fn stepped(heard: &Analysis, kit: Option<&KitMap>, at: MusicalTime, pitch: u8, n: i32) -> u8 {
    match kit {
        Some(kit) => kit::step(kit, pitch, n),
        None => {
            let (fifths, key, chord) = harmony_at(heard, at);
            step_by(pitch, n, fifths, key, chord)
        }
    }
}

/// Move notes `n` lines-and-spaces up the staff.
pub fn step(doc: &Document, groups: &[Group], n: i32, heard: &Analysis) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let from = start_of(doc, g);
        let kit = kit_of(doc, heard, g.track);
        for note in &g.notes {
            let pitch = stepped(heard, kit.as_ref(), from + note.start, note.pitch, n);
            if pitch != note.pitch {
                cmds.push(moved(g, note, pitch, note.start));
            }
        }
    }
    cmds
}

fn moved(g: &Group, n: &Note, pitch: u8, start: MusicalTime) -> Command {
    NoteCommand::Move {
        track: g.track,
        clip: g.clip,
        note: n.id,
        pitch,
        start,
    }
    .into()
}

/// A written length: a value, and whether three of it go in the time of two.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Length {
    pub value: Value,
    pub triplet: bool,
}

impl Default for Length {
    fn default() -> Self {
        Self {
            value: Value::QUARTER,
            triplet: false,
        }
    }
}

impl Length {
    pub fn ticks(self) -> i64 {
        let t = self.value.ticks();
        if self.triplet {
            t * 2 / 3
        } else {
            t
        }
    }

    /// "1/4", "1/8.", "1/8t".
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (text, triplet) = match text.strip_suffix(['t', 'T']) {
            Some(rest) => (rest, true),
            None => (text, false),
        };
        let plain = text.trim_end_matches('.');
        let dots = (text.len() - plain.len()) as u8;
        let n: u32 = plain.strip_prefix("1/").unwrap_or(plain).parse().ok()?;
        (n.is_power_of_two() && n <= 64 && dots <= 1).then(|| Self {
            value: Value {
                log: n.trailing_zeros() as u8,
                dots,
            },
            triplet,
        })
    }

    pub fn name(self) -> String {
        format!(
            "{}{}",
            self.value.name(),
            if self.triplet { "t" } else { "" }
        )
    }

    /// The grid a note this long is put down on: its own length, but never
    /// coarser than a beat, and for a dotted note the dot's.
    pub fn grid(self) -> i64 {
        let base = (WHOLE >> self.value.log) >> self.value.dots;
        let base = if self.triplet { base * 2 / 3 } else { base };
        base.min(WHOLE / 4)
    }
}

/// Give each note a clean place and length: where it is written, and `len` of
/// what it is written as.
fn rewrite(
    groups: &[Group],
    doc: &Document,
    score: &mut Score,
    len: impl Fn(MusicalTime) -> MusicalTime,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let from = start_of(doc, g);
        let mut end = MusicalTime::ZERO;
        for n in &g.notes {
            let Some((at, was)) = score.written(g.track, name_of(g.clip, n.id)) else {
                continue;
            };
            // What is written before the clip begins still begins with it.
            let at = (at - from).max(MusicalTime::ZERO);
            let len = len(was).max(MusicalTime(WHOLE / 128));
            if at != n.start {
                cmds.push(moved(g, n, n.pitch, at));
            }
            if len != n.len {
                cmds.push(
                    NoteCommand::Resize {
                        track: g.track,
                        clip: g.clip,
                        note: n.id,
                        len,
                    }
                    .into(),
                );
            }
            end = end.max(at + len);
        }
        cmds.extend(grow(doc, g.track, g.clip, end));
    }
    cmds
}

/// Make notes last `len`, from where each is written.
pub fn write_as(doc: &Document, groups: &[Group], score: &mut Score, len: Length) -> Vec<Command> {
    rewrite(groups, doc, score, |_| MusicalTime(len.ticks()))
}

/// Play notes as they are written: start and length.
pub fn as_written(doc: &Document, groups: &[Group], score: &mut Score) -> Vec<Command> {
    rewrite(groups, doc, score, |was| was)
}

/// Tie each note to another `by` long, which here is only a longer note.
pub fn tie(doc: &Document, groups: &[Group], score: &mut Score, by: MusicalTime) -> Vec<Command> {
    rewrite(groups, doc, score, |was| was + by)
}

/// Dot what is plain and take the dot off what is dotted.
pub fn dot(doc: &Document, groups: &[Group], score: &mut Score) -> Vec<Command> {
    rewrite(groups, doc, score, |was| {
        let plain = (0..=6).map(Value::plain).find(|v| v.ticks() == was.0);
        let dotted = (0..=6).map(Value::dotted).find(|v| v.ticks() == was.0);
        match (plain, dotted) {
            (Some(v), _) => MusicalTime(Value::dotted(v.log).ticks()),
            (_, Some(v)) => MusicalTime(Value::plain(v.log).ticks()),
            _ => was,
        }
    })
}

/// A note to put on a staff.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct New {
    pub track: TrackId,
    /// Where in the song.
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub pitch: u8,
    pub velocity: f32,
}

/// Write a note: into the clip that is there, one of `open` by preference, and
/// where there is none into a new clip, as many whole bars long as the note
/// needs. Returns the commands, and the clip and note to select.
pub fn add(
    doc: &Document,
    open: &[ClipId],
    new: New,
    ids: &mut IdAlloc,
) -> Option<(Vec<Command>, (ClipId, NoteId))> {
    let t = doc.track(new.track)?;
    let here = |c: &&applause_model::clip::Clip| c.start <= new.at && new.at < c.start + c.len;
    let found =
        (t.clips.iter().filter(here)).max_by_key(|c| (open.contains(&c.id), !c.muted, c.start));
    // Writing on past the end of a clip goes on in it, rather than in one for each bar.
    let bar = doc.tempo.start_of_bar(doc.tempo.bar_beat_at(new.at).bar);
    let found = found.or_else(|| {
        let goes_on = |c: &&applause_model::clip::Clip| c.start + c.len == bar && !c.muted && c.link.is_none();
        t.clips.iter().find(goes_on)
    });
    let mut cmds: Vec<Command> = Vec::new();
    let note = ids.note();
    let (clip, start) = match found {
        Some(c) => (c.id, c.start),
        None => {
            let clip = ids.clip();
            let start = bar;
            let last = new.at + new.len - MusicalTime(1);
            let mut end = doc.tempo.next_bar(last.max(new.at));
            // Not over the clips on either side.
            let before = (t.clips.iter())
                .map(|c| c.start + c.len)
                .filter(|e| *e <= new.at)
                .max();
            let start = before.map_or(start, |b| b.max(start));
            if let Some(next) = t
                .clips
                .iter()
                .map(|c| c.start)
                .filter(|s| *s > new.at)
                .min()
            {
                end = end.min(next);
            }
            cmds.push(
                ClipCommand::AddMidi {
                    track: new.track,
                    clip,
                    start,
                    len: end - start,
                }
                .into(),
            );
            (clip, start)
        }
    };
    let at = new.at - start;
    cmds.push(
        NoteCommand::Add {
            track: new.track,
            clip,
            note,
            pitch: new.pitch.min(127),
            start: at,
            len: new.len,
            velocity: new.velocity,
        }
        .into(),
    );
    if found.is_some() {
        cmds.extend(grow(doc, new.track, clip, at + new.len));
    }
    Some((cmds, (clip, note)))
}

/// The pitch of a letter (C is 0, B is 6) nearest to `near`, as the key has it.
pub fn letter(letter: i16, near: u8, fifths: i8) -> u8 {
    let octave = near as i16 / 12;
    (octave - 1..=octave + 1)
        .map(|o| in_key(o * 7 + letter, fifths))
        .filter(|p| (0..=127).contains(p))
        .min_by_key(|p| (p - near as i32).abs())
        .unwrap_or(near as i32) as u8
}

/// What is on a staff step in this key, bent by `alter` semitones.
pub fn on_step(step: i16, alter: i8, fifths: i8) -> u8 {
    let bend = signed(step, fifths) + alter;
    pitch_of(step, bend).clamp(0, 127) as u8
}
