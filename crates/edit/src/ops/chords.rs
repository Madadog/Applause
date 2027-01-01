//! **Chords among the selected notes**: found, named, turned over, spread
//! out, strummed and broken into a pattern.
//!
//! A chord here is what a hand would call one: notes that begin together, or
//! so nearly that they were strummed, and sound together. It is found among
//! the notes each time, never stored.

use applause_model::document::Command;
use applause_model::ids::{ClipId, IdAlloc, NoteId};
use applause_model::note::{Expression, Note, NoteCommand};
use applause_time::{MusicalTime, PPQN};
use serde::{Deserialize, Serialize};

use super::notes::Group;
use super::tonal::Voicing;
use crate::harmony::{Chord, Key};

/// Notes whose starts are each no further than this from the one before are
/// struck together: a sixty-fourth, which is wider than a strum across six
/// strings is between two of them, and narrower than a fast run.
pub const TOGETHER: MusicalTime = MusicalTime(PPQN / 16);

/// The chords of a group: each a list of indices into its notes, from the
/// lowest pitch up, and the chords in order of time. A note by itself is a
/// chord of one.
pub fn chords(g: &Group) -> Vec<Vec<usize>> {
    among(&g.notes)
}

/// The same, of any notes of one clip.
pub fn among(notes: &[Note]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&i| (notes[i].start, notes[i].id));
    let mut out: Vec<Vec<usize>> = Vec::new();
    // The last start in the chord being gathered, and where its first note
    // to stop does.
    let mut open: Option<(MusicalTime, MusicalTime)> = None;
    for i in order {
        let n = &notes[i];
        let end = n.start + n.len;
        match open {
            Some((last, until)) if n.start - last <= TOGETHER && n.start < until => {
                open = Some((n.start, until.min(end)));
                if let Some(chord) = out.last_mut() {
                    chord.push(i);
                }
            }
            _ => {
                open = Some((n.start, end));
                out.push(vec![i]);
            }
        }
    }
    for chord in &mut out {
        chord.sort_by_key(|&i| (notes[i].pitch, notes[i].id));
    }
    out
}

/// What the notes make if they are one chord, by name: "Dm7", "C/E". `None`
/// for notes that are not all sounding at once, and for a handful there is
/// no name for.
pub fn name(groups: &[Group], key: Option<Key>) -> Option<String> {
    let notes: Vec<&Note> = groups.iter().flat_map(|g| &g.notes).collect();
    if notes.len() < 2 {
        return None;
    }
    // Clip-local times are comparable only within one clip.
    if groups.iter().filter(|g| !g.notes.is_empty()).count() != 1 {
        return None;
    }
    let from = notes.iter().map(|n| n.start).max()?;
    let to = notes.iter().map(|n| n.start + n.len).min()?;
    if from >= to {
        return None;
    }
    let pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    Chord::of(&pitches).map(|c| c.name(key))
}

fn moved(g: &Group, n: &Note, pitch: u8, start: MusicalTime) -> Command {
    NoteCommand::Move {
        track: g.track,
        clip: g.clip,
        note: n.id,
        pitch,
        start: MusicalTime(start.0.max(0)),
    }
    .into()
}

fn resized(g: &Group, n: &Note, len: MusicalTime) -> Command {
    NoteCommand::Resize {
        track: g.track,
        clip: g.clip,
        note: n.id,
        len,
    }
    .into()
}

/// Give each chord's notes new pitches, the lowest note the lowest of them:
/// `new` is handed a chord's pitches from the bottom up and answers with as
/// many. A chord it answers otherwise for is left alone.
fn repitch(groups: &[Group], new: impl Fn(&[u8]) -> Vec<u8>) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        for chord in chords(g).into_iter().filter(|c| c.len() >= 2) {
            let was: Vec<u8> = chord.iter().map(|&i| g.notes[i].pitch).collect();
            let now = new(&was);
            if now.len() != was.len() {
                continue;
            }
            for (&i, pitch) in chord.iter().zip(now) {
                let n = &g.notes[i];
                if n.pitch != pitch {
                    cmds.push(moved(g, n, pitch, n.start));
                }
            }
        }
    }
    cmds
}

/// Turn every chord over once: its bottom note to the top, an octave up, or
/// with `up` false its top note to the bottom. Single notes stay.
pub fn invert(groups: &[Group], up: bool) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        for chord in chords(g).into_iter().filter(|c| c.len() >= 2) {
            let (Some(&low), Some(&high)) = (chord.first(), chord.last()) else {
                continue;
            };
            let (bottom, top) = (g.notes[low].pitch as i32, g.notes[high].pitch as i32);
            // The one note that moves goes just past the other end, by
            // octaves; a chord at the end of the keyboard stays as it is.
            let octaves = 12 * ((top - bottom) / 12 + 1);
            let (note, pitch) = match up {
                true => (&g.notes[low], bottom + octaves),
                false => (&g.notes[high], top - octaves),
            };
            if (0..=127).contains(&pitch) {
                cmds.push(moved(g, note, pitch as u8, note.start));
            }
        }
    }
    cmds
}

/// A chord's notes in close position over its own bottom note: each other
/// note brought into the octave above it.
fn close(was: &[u8]) -> Vec<u8> {
    let Some(&bass) = was.first() else {
        return Vec::new();
    };
    let mut out: Vec<u8> = was.iter().map(|p| bass + (p - bass) % 12).collect();
    out.sort_unstable();
    out
}

/// Spread every chord out another way over the bass note it has. Only the
/// voicings that keep a chord's notes: one that adds a note or leaves one out
/// is for a chord being made, not one that is there.
pub fn revoice(groups: &[Group], voicing: Voicing) -> Vec<Command> {
    repitch(groups, |was| {
        let close = close(was);
        let mut unique = close.clone();
        unique.dedup();
        if unique.len() != was.len() {
            return was.to_vec();
        }
        match voicing {
            Voicing::Shell | Voicing::Bass => close,
            v => v.spread(&close),
        }
    })
}

/// Strum every chord: each note `by` later than the one before, from the
/// bottom up, or with `by` negative from the top down. A note keeps where it
/// ended, so the chord still stops together, unless that would leave it
/// shorter than `min`.
pub fn strum(groups: &[Group], by: MusicalTime, min: MusicalTime) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        for chord in chords(g).into_iter().filter(|c| c.len() >= 2) {
            let first = chord.iter().map(|&i| g.notes[i].start).min();
            let first = first.unwrap_or_default();
            let n = chord.len() as i64;
            for (k, &i) in chord.iter().enumerate() {
                let note = &g.notes[i];
                let nth = match by.0 >= 0 {
                    true => k as i64,
                    false => n - 1 - k as i64,
                };
                let start = first + MusicalTime(nth * by.0.abs());
                let end = note.start + note.len;
                let len = MusicalTime((end - start).0.max(min.0.max(1)));
                if start != note.start {
                    cmds.push(moved(g, note, note.pitch, start));
                }
                if len != note.len {
                    cmds.push(resized(g, note, len));
                }
            }
        }
    }
    cmds
}

/// The order an arpeggio goes through a chord's notes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Up,
    Down,
    /// Up and back down, the ends played once.
    UpDown,
    DownUp,
    /// The bottom note between each of the others.
    Pedal,
    /// Any, by the seed.
    Random,
}

impl Order {
    pub const ALL: [Order; 6] = [
        Order::Up,
        Order::Down,
        Order::UpDown,
        Order::DownUp,
        Order::Pedal,
        Order::Random,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Order::Up => "Up",
            Order::Down => "Down",
            Order::UpDown => "Up and down",
            Order::DownUp => "Down and up",
            Order::Pedal => "Over the bottom note",
            Order::Random => "Random",
        }
    }

    /// Which of `n` notes, from the bottom, step `k` plays.
    fn at(self, k: usize, n: usize, seed: u64) -> usize {
        if n <= 1 {
            return 0;
        }
        let round = 2 * n - 2;
        match self {
            Order::Up => k % n,
            Order::Down => n - 1 - k % n,
            Order::UpDown => {
                let i = k % round;
                if i < n {
                    i
                } else {
                    round - i
                }
            }
            Order::DownUp => {
                let i = k % round;
                n - 1 - if i < n { i } else { round - i }
            }
            Order::Pedal => match k % 2 {
                0 => 0,
                _ => 1 + (k / 2) % (n - 1),
            },
            Order::Random => {
                let mut z = (seed ^ (k as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
                    .wrapping_add(0x9e37_79b9_7f4a_7c15);
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                ((z ^ (z >> 31)) % n as u64) as usize
            }
        }
    }
}

/// How a held chord is broken into a pattern.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Arp {
    pub order: Order,
    /// From one note to the next.
    pub rate: MusicalTime,
    /// How much of a step each note sounds for, `0..=1` and a little over for
    /// notes that run into each other.
    pub gate: f32,
    /// How many octaves the chord is carried up through.
    pub octaves: u8,
    pub seed: u64,
}

impl Default for Arp {
    fn default() -> Self {
        Self {
            order: Order::Up,
            rate: MusicalTime::note(16),
            gate: 0.9,
            octaves: 1,
            seed: 1,
        }
    }
}

/// Break every chord into a pattern over the time it was held: its notes go,
/// and one note at a time comes in their place, as loud as the note it is
/// taken from. Returns the notes made. A single note is a chord of one, and
/// becomes a run of itself (through the octaves, if more than one is asked).
pub fn arpeggiate(
    groups: &[Group],
    arp: Arp,
    min: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let rate = arp.rate.0.max(min.0).max(1);
    let len =
        MusicalTime(((rate as f64 * arp.gate.clamp(0.05, 2.0) as f64) as i64).max(min.0.max(1)));
    let mut cmds = Vec::new();
    let mut fresh = Vec::new();
    for g in groups {
        for chord in chords(g) {
            let from = chord
                .iter()
                .map(|&i| g.notes[i].start)
                .min()
                .unwrap_or_default();
            let to = chord
                .iter()
                .map(|&i| g.notes[i].start + g.notes[i].len)
                .max();
            let to = to.unwrap_or(from);
            // The chord's notes, then the same again an octave up, and so on,
            // as far as the keyboard goes.
            let mut steps: Vec<(u8, f32, &Expression)> = Vec::new();
            for octave in 0..arp.octaves.clamp(1, 4) as i32 {
                for &i in &chord {
                    let p = g.notes[i].pitch as i32 + 12 * octave;
                    if p <= 127 {
                        steps.push((p as u8, g.notes[i].velocity, &g.notes[i].expression));
                    }
                }
            }
            steps.dedup_by_key(|s| s.0);
            let count = ((to - from).0 + rate - 1) / rate;
            if steps.is_empty() || count <= 0 || (steps.len() == 1 && count == 1) {
                continue;
            }
            for &i in &chord {
                cmds.push(
                    NoteCommand::Remove {
                        track: g.track,
                        clip: g.clip,
                        note: g.notes[i].id,
                    }
                    .into(),
                );
            }
            // No more notes than a clip could want, whatever was asked.
            for k in 0..count.min(4096) as usize {
                let (pitch, velocity, was) = steps[arp.order.at(k, steps.len(), arp.seed)];
                let start = from + MusicalTime(k as i64 * rate);
                let note = ids.note();
                fresh.push((g.clip, note));
                cmds.push(
                    NoteCommand::Add {
                        track: g.track,
                        clip: g.clip,
                        note,
                        pitch,
                        start,
                        // The last one stops where the chord did.
                        len: MusicalTime(len.0.min((to - start).0.max(min.0.max(1)))),
                        velocity,
                    }
                    .into(),
                );
                cmds.extend(super::notes::on_channel(g, note, was.channel));
                cmds.extend(super::notes::off_key(g, note, was.tune));
            }
        }
    }
    (cmds, fresh)
}

/// The top note of every chord, or the bottom: the line a part is heard by.
/// A note by itself is both.
pub fn line(groups: &[Group], top: bool) -> Vec<(ClipId, NoteId)> {
    let mut out = Vec::new();
    for g in groups {
        for chord in chords(g) {
            let pick = match top {
                true => chord.last(),
                false => chord.first(),
            };
            if let Some(&i) = pick {
                out.push((g.clip, g.notes[i].id));
            }
        }
    }
    out
}

/// Which voice each note is: 0 for the top note of its chord, 1 for the one
/// under it, and so on down. What a roll colours a part by to show its lines.
pub fn voices(notes: &[Note]) -> Vec<(NoteId, u8)> {
    let mut out = Vec::with_capacity(notes.len());
    for chord in among(notes) {
        for (down, &i) in chord.iter().rev().enumerate() {
            out.push((notes[i].id, down.min(255) as u8));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::TrackId;

    const BEAT: i64 = PPQN;

    fn note(id: u64, pitch: u8, start: i64, len: i64) -> Note {
        Note::plain(
            NoteId(id),
            pitch,
            MusicalTime(start),
            MusicalTime(len),
            0.5 + id as f32 * 0.1,
        )
    }

    fn group(notes: Vec<Note>) -> Vec<Group> {
        vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes,
        }]
    }

    /// C major on beat 0 for two beats, then a lone D, then F major strummed.
    fn passage() -> Vec<Group> {
        group(vec![
            note(1, 60, 0, 2 * BEAT),
            note(2, 64, 0, 2 * BEAT),
            note(3, 67, 0, 2 * BEAT),
            note(4, 62, 2 * BEAT, BEAT),
            note(5, 65, 4 * BEAT, BEAT),
            note(6, 69, 4 * BEAT + 60, BEAT),
            note(7, 72, 4 * BEAT + 120, BEAT),
        ])
    }

    fn pitches(cmds: &[Command]) -> Vec<(u64, u8)> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Move { note, pitch, .. }) => Some((note.0, *pitch)),
                _ => None,
            })
            .collect()
    }

    fn starts(cmds: &[Command]) -> Vec<(u64, i64)> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Move { note, start, .. }) => Some((note.0, start.0)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn notes_struck_together_are_a_chord_and_a_run_is_not() {
        let g = &passage()[0];
        assert_eq!(chords(g), [vec![0, 1, 2], vec![3], vec![4, 5, 6]]);
        // Thirty-seconds one after another are a run, not a chord, even
        // though each sounds into the next.
        let run = group(vec![
            note(1, 60, 0, BEAT),
            note(2, 62, BEAT / 8, BEAT),
            note(3, 64, BEAT / 4, BEAT),
        ]);
        assert_eq!(chords(&run[0]).len(), 3);
        // And a note that begins as the one before it stops is the next note.
        let after = group(vec![note(1, 60, 0, 60), note(2, 64, 60, 60)]);
        assert_eq!(chords(&after[0]).len(), 2);
        assert!(chords(&group(vec![])[0]).is_empty());
    }

    #[test]
    fn a_chord_is_named_only_while_all_of_it_sounds() {
        let g = passage();
        let only = |ids: &[u64]| {
            group(
                g[0].notes
                    .iter()
                    .filter(|n| ids.contains(&n.id.0))
                    .cloned()
                    .collect(),
            )
        };
        assert_eq!(name(&only(&[1, 2, 3]), None).as_deref(), Some("C"));
        assert_eq!(name(&only(&[5, 6, 7]), None).as_deref(), Some("F"));
        assert_eq!(name(&only(&[1, 4]), None), None, "one after the other");
        assert_eq!(name(&only(&[1]), None), None);
        assert_eq!(name(&g, None), None);
    }

    #[test]
    fn turning_a_chord_over_moves_one_note_an_octave() {
        let g = passage();
        assert_eq!(
            pitches(&invert(&g, true)),
            [(1, 72), (5, 77)],
            "the lone D stays"
        );
        assert_eq!(pitches(&invert(&g, false)), [(3, 55), (7, 60)]);
        // Up and then down is where it began.
        let mut once = g.clone();
        for (id, p) in pitches(&invert(&g, true)) {
            once[0]
                .notes
                .iter_mut()
                .find(|n| n.id.0 == id)
                .unwrap()
                .pitch = p;
        }
        let back = pitches(&invert(&once, false));
        assert_eq!(back, [(1, 60), (5, 65)]);
    }

    #[test]
    fn a_chord_is_spread_over_its_own_bass_note() {
        // C E G C' E', wide: closed up it is C E G with two notes doubled, so
        // it is left alone rather than losing two.
        let doubled = group(vec![
            note(1, 48, 0, BEAT),
            note(2, 52, 0, BEAT),
            note(3, 60, 0, BEAT),
        ]);
        assert!(revoice(&doubled, Voicing::Open).is_empty());
        let wide = group(vec![
            note(1, 48, 0, BEAT),
            note(2, 67, 0, BEAT),
            note(3, 76, 0, BEAT),
            note(4, 82, 0, BEAT),
        ]);
        let closed = revoice(&wide, Voicing::Close);
        assert_eq!(pitches(&closed), [(2, 52), (3, 55), (4, 58)], "C7 over C3");
        let open = revoice(&wide, Voicing::Open);
        assert_eq!(pitches(&open), [(2, 55), (3, 64), (4, 70)]);
    }

    #[test]
    fn a_strum_staggers_the_starts_and_the_chord_still_stops_together() {
        let g = passage();
        let up = strum(&g, MusicalTime(100), MusicalTime(60));
        assert_eq!(
            starts(&up),
            [(2, 100), (3, 200), (6, 4 * BEAT + 100), (7, 4 * BEAT + 200)]
        );
        let ends: Vec<i64> = up
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Resize { note, len, .. }) if note.0 <= 3 => Some(len.0),
                _ => None,
            })
            .collect();
        assert_eq!(ends, [2 * BEAT - 100, 2 * BEAT - 200]);
        let down = strum(&g, MusicalTime(-100), MusicalTime(60));
        assert_eq!(starts(&down)[..2], [(1, 200), (2, 100)], "from the top");
        // A strum of nothing squares a strummed chord up.
        let flat = strum(&g, MusicalTime::ZERO, MusicalTime(60));
        assert_eq!(starts(&flat), [(6, 4 * BEAT), (7, 4 * BEAT)]);
        // Wider than the notes are long: nothing ends up with no length.
        let wide = strum(&g, MusicalTime(4 * BEAT), MusicalTime(60));
        for c in &wide {
            if let Command::Note(NoteCommand::Resize { len, .. }) = c {
                assert!(len.0 >= 60);
            }
        }
    }

    #[test]
    fn an_arpeggio_fills_the_time_the_chord_was_held() {
        let g = group(passage()[0].notes[..3].to_vec());
        let mut ids = IdAlloc::new();
        let arp = Arp {
            rate: MusicalTime(BEAT / 2),
            gate: 1.0,
            ..Arp::default()
        };
        let (cmds, fresh) = arpeggiate(&g, arp, MusicalTime(60), &mut ids);
        let added: Vec<(u8, i64, i64)> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Add {
                    pitch, start, len, ..
                }) => Some((*pitch, start.0, len.0)),
                _ => None,
            })
            .collect();
        assert_eq!(
            added,
            [
                (60, 0, BEAT / 2),
                (64, BEAT / 2, BEAT / 2),
                (67, BEAT, BEAT / 2),
                (60, 3 * BEAT / 2, BEAT / 2)
            ]
        );
        assert_eq!(fresh.len(), 4);
        let removed = cmds
            .iter()
            .filter(|c| matches!(c, Command::Note(NoteCommand::Remove { .. })))
            .count();
        assert_eq!(removed, 3);
        // Every order stays inside the chord, whatever the step.
        for order in Order::ALL {
            for n in 1..6 {
                for k in 0..40 {
                    assert!(order.at(k, n, 7) < n, "{order:?} {k} of {n}");
                }
            }
        }
        assert_eq!(
            (0..6)
                .map(|k| Order::UpDown.at(k, 3, 0))
                .collect::<Vec<_>>(),
            [0, 1, 2, 1, 0, 1]
        );
        assert_eq!(
            (0..6).map(|k| Order::Pedal.at(k, 3, 0)).collect::<Vec<_>>(),
            [0, 1, 0, 2, 0, 1]
        );
        // A rate of nothing is not a division by it.
        let zero = Arp {
            rate: MusicalTime::ZERO,
            ..Arp::default()
        };
        let (cmds, _) = arpeggiate(&g, zero, MusicalTime(60), &mut ids);
        assert!(!cmds.is_empty());
    }

    #[test]
    fn the_top_line_is_the_highest_note_of_each_chord() {
        let g = passage();
        let ids = |v: Vec<(ClipId, NoteId)>| v.into_iter().map(|(_, n)| n.0).collect::<Vec<_>>();
        assert_eq!(ids(line(&g, true)), [3, 4, 7]);
        assert_eq!(ids(line(&g, false)), [1, 4, 5]);
        let v = voices(&g[0].notes);
        assert_eq!(v.iter().find(|(n, _)| n.0 == 3).unwrap().1, 0);
        assert_eq!(v.iter().find(|(n, _)| n.0 == 1).unwrap().1, 2);
        assert_eq!(v.iter().find(|(n, _)| n.0 == 4).unwrap().1, 0);
    }
}
