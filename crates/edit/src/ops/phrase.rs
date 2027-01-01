//! **A phrase reshaped**: timing pulled toward the grid by some amount and
//! swung, loosened, made to join up, given a crescendo, strummed, broken into
//! a pattern, or bent and swelled ([`gestures`]).
//!
//! Each of these has amounts to set by ear, so each is a function from the
//! notes as they *were* and the amounts to the notes as they would be. A
//! panel calls [`shaped`] again from the same beginning every time a slider
//! moves and sends the document the difference, [`diff`], from what it sent
//! last; nothing is ever shaped twice over.

use applause_model::document::Command;
use applause_model::ids::{IdAlloc, NoteId};
use applause_model::note::{Note, NoteCommand};
use applause_model::tuning::Tuning;
use applause_time::{MusicalTime, TempoMap, PPQN};

use super::chords::{self, Arp};
use super::gestures::{self, Ends, Slides, Swell, Vibrato};
use super::groove::{self, Put};
use super::notes::{self, Group};

/// One way of reshaping, with its amounts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Quantize(Quantize),
    Humanize(Humanize),
    Lengths(Lengths),
    Velocity(Velocity),
    /// Ticks from each note of a chord to the next: negative from the top.
    Strum(i64),
    Arpeggio(Arp),
    Slides(Slides),
    Ends(Ends),
    Vibrato(Vibrato),
    Swell(Swell),
    /// Played as another part is: see [`super::groove`].
    Groove(Put),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Quantize {
    pub grid: MusicalTime,
    /// How far toward the grid: 0 leaves a note where it is, 1 puts it on.
    pub strength: f32,
    /// How late every second grid line is, as a share of the grid: 0 is
    /// straight, a third is triplet swing.
    pub swing: f32,
    /// The ends too, by as much.
    pub ends: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Humanize {
    /// The most a start moves, either way.
    pub time: MusicalTime,
    /// The most a velocity moves, either way, of the whole range.
    pub velocity: f32,
    pub seed: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lengths {
    /// Each note reaches to the next one that starts after it, less `gap`.
    pub legato: bool,
    /// Ticks of silence before the next note; negative, of overlap.
    pub gap: i64,
    /// Otherwise each note is this many times as long as it was.
    pub scale: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Velocity {
    /// The first note's velocity and the last's, of a line drawn across the
    /// phrase; `0..=1`.
    pub from: f32,
    pub to: f32,
    /// How the line bends: 0 straight, positive late, negative early.
    pub curve: f32,
    /// How far each note goes toward the line: 0 leaves the phrase's own
    /// dynamics, 1 replaces them.
    pub mix: f32,
    /// Added to every note after.
    pub add: f32,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Quantize(_) => "Quantize",
            Shape::Humanize(_) => "Humanize",
            Shape::Lengths(_) => "Lengths",
            Shape::Velocity(_) => "Velocities",
            Shape::Strum(_) => "Strum",
            Shape::Arpeggio(_) => "Arpeggiate",
            Shape::Slides(_) => "Slides",
            Shape::Ends(_) => "Scoops and falls",
            Shape::Vibrato(_) => "Vibrato",
            Shape::Swell(_) => "Modulation",
            Shape::Groove(_) => "Groove",
        }
    }
}

impl Quantize {
    pub fn to(grid: MusicalTime) -> Self {
        Self {
            grid,
            strength: 1.0,
            swing: 0.0,
            ends: false,
        }
    }

    /// Where the grid would have `t`, a place in the song: the nearest line,
    /// and every second line late by the swing.
    fn line(self, t: i64) -> i64 {
        let grid = self.grid.0.max(1);
        let k = (t + grid / 2).div_euclid(grid);
        let late = match k.rem_euclid(2) {
            1 => (grid as f64 * self.swing.clamp(0.0, 0.9) as f64) as i64,
            _ => 0,
        };
        k * grid + late
    }

    fn pull(self, t: i64) -> i64 {
        let to = self.line(t);
        t + ((to - t) as f64 * self.strength.clamp(0.0, 1.0) as f64).round() as i64
    }
}

impl Default for Humanize {
    fn default() -> Self {
        Self {
            time: MusicalTime(PPQN / 48),
            velocity: 0.06,
            seed: 1,
        }
    }
}

impl Default for Lengths {
    fn default() -> Self {
        Self {
            legato: true,
            gap: 0,
            scale: 1.0,
        }
    }
}

impl Default for Velocity {
    fn default() -> Self {
        Self {
            from: 0.35,
            to: 1.0,
            curve: 0.0,
            mix: 1.0,
            add: 0.0,
        }
    }
}

/// A number in `-1..1` for note `id` under `seed`, and another for `salt`:
/// the same every time it is asked, so a slider moved back gives back what
/// was heard before.
fn noise(seed: u64, id: NoteId, salt: u64) -> f64 {
    let mut z = seed
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(id.0.wrapping_mul(0xbf58_476d_1ce4_e5b9))
        .wrapping_add(salt.wrapping_mul(0x94d0_49bb_1331_11eb));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// A note is never quieter than this: at nothing it does not sound.
const QUIETEST: f32 = 1.0 / 127.0;

/// The notes as `shape` leaves them. `min` is the shortest a note may come
/// out. Only an arpeggio makes notes, and those take their ids from `ids`.
///
/// Pulled to the grid, a note may want to begin before its clip does, and says
/// so with a start below zero: see [`super::notes::room_before`].
///
/// A slide between two notes is as far as it is between what they sound, which
/// `tuning` says. Where the bars of the song are is what `tempo` is asked.
pub fn shaped(
    base: &[Group],
    shape: Shape,
    min: MusicalTime,
    tempo: &TempoMap,
    tuning: Option<&Tuning>,
    ids: &mut IdAlloc,
) -> Vec<Group> {
    let min = min.0.max(1);
    match shape {
        Shape::Quantize(q) => each(base, |g, n| {
            let pull = |t: MusicalTime| q.pull((g.start + t).0) - g.start.0;
            let start = pull(n.start);
            let len = match q.ends {
                true => (pull(n.start + n.len) - start).max(min),
                false => n.len.0,
            };
            (n.start, n.len) = (MusicalTime(start), MusicalTime(len));
        }),
        Shape::Humanize(h) => each(base, |_, n| {
            let dt = (noise(h.seed, n.id, 1) * h.time.0 as f64).round() as i64;
            let dv = noise(h.seed, n.id, 2) as f32 * h.velocity;
            n.start = MusicalTime((n.start.0 + dt).max(0));
            n.velocity = (n.velocity + dv).clamp(QUIETEST, 1.0);
        }),
        Shape::Lengths(l) => base
            .iter()
            .map(|g| {
                let mut out = g.clone();
                // The starts there are, in order, to find each note's next.
                let mut starts: Vec<i64> = g.notes.iter().map(|n| n.start.0).collect();
                starts.sort_unstable();
                starts.dedup();
                for n in &mut out.notes {
                    let next = starts.partition_point(|s| *s <= n.start.0);
                    let len = match (l.legato, starts.get(next)) {
                        (true, Some(next)) => next - n.start.0 - l.gap,
                        // The last note has nothing to reach for.
                        (true, None) => n.len.0,
                        (false, _) => (n.len.0 as f64 * l.scale.clamp(0.01, 16.0) as f64) as i64,
                    };
                    // Never to nothing; but a note that was shorter than
                    // the least is not made longer by being shortened.
                    n.len = MusicalTime(len.max(min.min(n.len.0)));
                }
                out
            })
            .collect(),
        Shape::Velocity(v) => {
            let all = base.iter().flat_map(|g| &g.notes);
            let (first, last) = all.fold((i64::MAX, i64::MIN), |(a, b), n| {
                (a.min(n.start.0), b.max(n.start.0))
            });
            let span = (last - first).max(1) as f64;
            each(base, |_, n| {
                let x = ((n.start.0 - first) as f64 / span).clamp(0.0, 1.0);
                // A power either side of straight: 4 at the ends of the dial.
                let bent = x.powf(4f64.powf(v.curve.clamp(-1.0, 1.0) as f64));
                let line = v.from + (v.to - v.from) * bent as f32;
                let mixed = n.velocity + (line - n.velocity) * v.mix.clamp(0.0, 1.0);
                n.velocity = (mixed + v.add).clamp(QUIETEST, 1.0);
            })
        }
        Shape::Strum(by) => base
            .iter()
            .map(|g| {
                let mut out = g.clone();
                for chord in chords::chords(g).into_iter().filter(|c| c.len() >= 2) {
                    let first = chord.iter().map(|&i| g.notes[i].start.0).min().unwrap_or(0);
                    let count = chord.len() as i64;
                    for (k, &i) in chord.iter().enumerate() {
                        let nth = if by >= 0 {
                            k as i64
                        } else {
                            count - 1 - k as i64
                        };
                        let n = &mut out.notes[i];
                        let end = n.start.0 + n.len.0;
                        n.start = MusicalTime(first + nth * by.abs());
                        n.len = MusicalTime((end - n.start.0).max(min));
                    }
                }
                out
            })
            .collect(),
        Shape::Arpeggio(arp) => base
            .iter()
            .map(|g| {
                let one = std::slice::from_ref(g);
                let (cmds, _) = chords::arpeggiate(one, arp, MusicalTime(min), ids);
                // The same op the menu's verb runs, read back as notes.
                let mut out = g.clone();
                for c in cmds {
                    match c {
                        Command::Note(NoteCommand::Remove { note, .. }) => {
                            out.notes.retain(|n| n.id != note);
                        }
                        Command::Note(NoteCommand::Add {
                            note,
                            pitch,
                            start,
                            len,
                            velocity,
                            ..
                        }) => out
                            .notes
                            .push(Note::plain(note, pitch, start, len, velocity)),
                        Command::Note(NoteCommand::SetChannel { note, channel, .. }) => {
                            let made = out.notes.iter_mut().find(|n| n.id == note);
                            made.into_iter().for_each(|n| n.expression.channel = channel);
                        }
                        Command::Note(NoteCommand::SetTune { note, cents, .. }) => {
                            let made = out.notes.iter_mut().find(|n| n.id == note);
                            made.into_iter().for_each(|n| n.expression.tune = cents);
                        }
                        _ => {}
                    }
                }
                out
            })
            .collect(),
        Shape::Slides(s) => base
            .iter()
            .map(|g| Group {
                notes: gestures::slides(&g.notes, s, tuning),
                ..g.clone()
            })
            .collect(),
        Shape::Groove(how) => groove::put(tempo, base, how),
        Shape::Ends(e) => each(base, |_, n| gestures::ends(n, e)),
        Shape::Vibrato(v) => each(base, |_, n| gestures::vibrato(n, v)),
        Shape::Swell(s) => {
            let all = base.iter().flat_map(|g| g.notes.iter().map(move |n| (g, n)));
            let (first, last) = all.fold((i64::MAX, i64::MIN), |(a, b), (g, n)| {
                let start = (g.start + n.start).0;
                (a.min(start), b.max(start + n.len.0))
            });
            each(base, |g, n| gestures::swell(n, s, (first - g.start.0, last - g.start.0)))
        }
    }
}

fn each(base: &[Group], mut f: impl FnMut(&Group, &mut Note)) -> Vec<Group> {
    let mut out = base.to_vec();
    for (g, was) in out.iter_mut().zip(base) {
        for n in &mut g.notes {
            f(was, n);
        }
    }
    out
}

/// The commands that turn the notes `now` into the notes `next`: the same
/// clips, each note found by its id. Nothing for a note that is the same in
/// both, so a slider moved a little costs what it changed.
pub fn diff(now: &[Group], next: &[Group]) -> Vec<Command> {
    let mut cmds = Vec::new();
    for to in next {
        let from = now.iter().find(|g| g.clip == to.clip);
        let (track, clip) = (to.track, to.clip);
        let was: std::collections::HashMap<NoteId, &Note> = from
            .map(|g| g.notes.iter().map(|n| (n.id, n)).collect())
            .unwrap_or_default();
        let mut kept = std::collections::HashSet::new();
        for n in &to.notes {
            let Some(old) = was.get(&n.id) else {
                cmds.push(
                    NoteCommand::Add {
                        track,
                        clip,
                        note: n.id,
                        pitch: n.pitch,
                        start: n.start,
                        len: n.len,
                        velocity: n.velocity,
                    }
                    .into(),
                );
                cmds.extend(n.expression.commands(track, clip, n.id));
                continue;
            };
            kept.insert(n.id);
            if (old.pitch, old.start) != (n.pitch, n.start) {
                cmds.push(
                    NoteCommand::Move {
                        track,
                        clip,
                        note: n.id,
                        pitch: n.pitch,
                        start: n.start,
                    }
                    .into(),
                );
            }
            if old.len != n.len {
                let (note, len) = (n.id, n.len);
                cmds.push(
                    NoteCommand::Resize {
                        track,
                        clip,
                        note,
                        len,
                    }
                    .into(),
                );
            }
            if old.velocity != n.velocity {
                let (note, velocity) = (n.id, n.velocity);
                cmds.push(
                    NoteCommand::SetVelocity {
                        track,
                        clip,
                        note,
                        velocity,
                    }
                    .into(),
                );
            }
            cmds.extend(notes::express(to, old, &n.expression));
        }
        for n in from.map(|g| g.notes.as_slice()).unwrap_or_default() {
            if !kept.contains(&n.id) {
                let note = n.id;
                cmds.push(NoteCommand::Remove { track, clip, note }.into());
            }
        }
    }
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::{ClipId, TrackId};

    const MIN: MusicalTime = MusicalTime(PPQN / 8);

    fn note(id: u64, pitch: u8, start: i64, len: i64, velocity: f32) -> Note {
        Note::plain(
            NoteId(id),
            pitch,
            MusicalTime(start),
            MusicalTime(len),
            velocity,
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

    #[test]
    fn an_arpeggio_of_notes_off_their_keys_is_as_far_off_them() {
        let note = |id, pitch, tune: f32| {
            let mut n = Note::plain(NoteId(id), pitch, MusicalTime::ZERO, MusicalTime::BEAT, 0.8);
            n.expression.tune = tune;
            n
        };
        let out = run(&group(vec![note(1, 60, 0.0), note(2, 64, -14.0)]), Shape::Arpeggio(Arp::default()));
        assert!(out.len() > 1);
        for n in out {
            assert_eq!(n.expression.tune, if n.pitch == 64 { -14.0 } else { 0.0 });
        }
    }

    fn run(base: &[Group], shape: Shape) -> Vec<Note> {
        shaped(base, shape, MIN, &TempoMap::default(), None, &mut IdAlloc::new())[0]
            .notes
            .clone()
    }

    #[test]
    fn quantize_goes_part_of_the_way_and_swings_the_off_beats() {
        let g = group(vec![
            note(1, 60, 40, 400, 0.8),
            note(2, 60, 470, 400, 0.8),
            note(3, 60, 1000, 400, 0.8),
        ]);
        let grid = MusicalTime(480);
        let all = run(&g, Shape::Quantize(Quantize::to(grid)));
        assert_eq!(
            all.iter().map(|n| n.start.0).collect::<Vec<_>>(),
            [0, 480, 960]
        );
        let half = Quantize {
            strength: 0.5,
            ..Quantize::to(grid)
        };
        let half = run(&g, Shape::Quantize(half));
        assert_eq!(
            half.iter().map(|n| n.start.0).collect::<Vec<_>>(),
            [20, 475, 980]
        );
        let none = Quantize {
            strength: 0.0,
            ..Quantize::to(grid)
        };
        assert_eq!(
            run(&g, Shape::Quantize(none)),
            g[0].notes,
            "at nothing, nothing"
        );
        let swung = Quantize {
            swing: 0.25,
            ..Quantize::to(grid)
        };
        let swung = run(&g, Shape::Quantize(swung));
        assert_eq!(
            swung.iter().map(|n| n.start.0).collect::<Vec<_>>(),
            [0, 600, 960]
        );
        let ends = Quantize {
            ends: true,
            ..Quantize::to(grid)
        };
        let ends = run(&g, Shape::Quantize(ends));
        assert_eq!(
            ends.iter().map(|n| n.len.0).collect::<Vec<_>>(),
            [480, 480, 480]
        );
        // A grid of nothing is not a division by it.
        run(&g, Shape::Quantize(Quantize::to(MusicalTime::ZERO)));
    }

    #[test]
    fn the_grid_and_its_swing_are_the_songs_and_not_the_clips() {
        // The clip begins 50 ticks before the second eighth, which is a late one.
        let mut g = group(vec![note(1, 60, 30, 100, 0.8), note(2, 60, 500, 100, 0.8)]);
        g[0].start = MusicalTime(910);
        let swung = Quantize {
            swing: 0.25,
            ..Quantize::to(MusicalTime(960))
        };
        let starts = |notes: Vec<Note>| notes.iter().map(|n| 910 + n.start.0).collect::<Vec<_>>();
        assert_eq!(starts(run(&g, Shape::Quantize(swung))), [1200, 1200]);
        // A line before the clip is before it.
        let quarters = Quantize::to(MusicalTime(480));
        g[0].start = MusicalTime(1000);
        let notes = run(&g, Shape::Quantize(quarters));
        assert_eq!(notes[0].start.0, 960 - 1000);
    }

    #[test]
    fn humanize_is_the_same_for_the_same_seed_and_bounded() {
        let g = group(
            (0..50)
                .map(|i| note(i, 60, i as i64 * 480, 240, 0.5))
                .collect(),
        );
        let h = Humanize {
            time: MusicalTime(30),
            velocity: 0.1,
            seed: 7,
        };
        let a = run(&g, Shape::Humanize(h));
        assert_eq!(
            a,
            run(&g, Shape::Humanize(h)),
            "a slider moved back gives it back"
        );
        let other = Humanize { seed: 8, ..h };
        assert_ne!(a, run(&g, Shape::Humanize(other)));
        let mut moved = 0;
        for (n, was) in a.iter().zip(&g[0].notes) {
            assert!((n.start.0 - was.start.0).abs() <= 30);
            assert!((n.velocity - was.velocity).abs() <= 0.1001);
            assert!(n.start.0 >= 0);
            moved += (n.start != was.start) as i32;
        }
        assert!(moved > 25, "most of them moved");
    }

    #[test]
    fn legato_reaches_the_next_note_and_a_chord_reaches_it_together() {
        let g = group(vec![
            note(1, 60, 0, 100, 0.8),
            note(2, 64, 0, 200, 0.8),
            note(3, 62, 480, 100, 0.8),
            note(4, 65, 1440, 100, 0.8),
        ]);
        let lens = |l: Lengths| {
            let out = run(&g, Shape::Lengths(l));
            out.iter().map(|n| n.len.0).collect::<Vec<_>>()
        };
        assert_eq!(lens(Lengths::default()), [480, 480, 960, 100]);
        let gap = Lengths {
            gap: 60,
            ..Lengths::default()
        };
        assert_eq!(lens(gap), [420, 420, 900, 100]);
        let over = Lengths {
            gap: -60,
            ..Lengths::default()
        };
        assert_eq!(lens(over), [540, 540, 1020, 100]);
        let huge = Lengths {
            gap: 100_000,
            ..Lengths::default()
        };
        assert_eq!(
            lens(huge)[..3],
            [100, 200, 100],
            "never to less than it was, or nothing"
        );
        let half = Lengths {
            legato: false,
            scale: 0.5,
            gap: 0,
        };
        assert_eq!(lens(half), [100, 200, 100, 100], "nor these, short already");
        let long = group(vec![note(1, 60, 0, 1000, 0.8)]);
        let out = run(&long, Shape::Lengths(half));
        assert_eq!(out[0].len.0, 500);
    }

    #[test]
    fn a_crescendo_is_a_line_across_the_phrase() {
        let g = group(
            (0..5)
                .map(|i| note(i, 60, i as i64 * 480, 240, 0.5))
                .collect(),
        );
        let v = Velocity {
            from: 0.2,
            to: 1.0,
            ..Velocity::default()
        };
        let out = run(&g, Shape::Velocity(v));
        let got: Vec<i32> = out
            .iter()
            .map(|n| (n.velocity * 100.0).round() as i32)
            .collect();
        assert_eq!(got, [20, 40, 60, 80, 100]);
        let half = run(&g, Shape::Velocity(Velocity { mix: 0.5, ..v }));
        assert_eq!((half[0].velocity * 100.0).round() as i32, 35);
        let late = run(&g, Shape::Velocity(Velocity { curve: 1.0, ..v }));
        assert!(late[2].velocity < out[2].velocity, "bent: it comes late");
        assert_eq!(late[4].velocity, 1.0);
        // One note has no span to draw a line across; it is the line's start.
        let one = group(vec![note(1, 60, 0, 240, 0.5)]);
        assert!((run(&one, Shape::Velocity(v))[0].velocity - 0.2).abs() < 1e-6);
        let quiet = run(&g, Shape::Velocity(Velocity { add: -5.0, ..v }));
        assert!(quiet.iter().all(|n| n.velocity > 0.0));
    }

    #[test]
    fn the_difference_is_only_what_changed_and_undoes_an_arpeggio() {
        let g = group(vec![
            note(1, 60, 0, 2 * PPQN, 0.8),
            note(2, 64, 0, 2 * PPQN, 0.8),
            note(3, 67, 0, 2 * PPQN, 0.8),
            note(4, 72, 4 * PPQN, PPQN, 0.8),
        ]);
        assert!(diff(&g, &g).is_empty());
        let strummed = shaped(&g, Shape::Strum(60), MIN, &TempoMap::default(), None, &mut IdAlloc::new());
        // Two notes moved and were shortened to stop where they did.
        assert_eq!(diff(&g, &strummed).len(), 4);
        let mut ids = IdAlloc::new();
        for _ in 0..10 {
            ids.note();
        }
        let arp = shaped(&g, Shape::Arpeggio(Arp::default()), MIN, &TempoMap::default(), None, &mut ids);
        let there = diff(&g, &arp);
        let adds = there
            .iter()
            .filter(|c| matches!(c, Command::Note(NoteCommand::Add { .. })));
        assert_eq!(adds.count(), 8 + 4, "two beats and one beat of sixteenths");
        let back = diff(&arp, &g);
        let adds = back
            .iter()
            .filter(|c| matches!(c, Command::Note(NoteCommand::Add { .. })));
        assert_eq!(adds.count(), 4, "the notes it took away, put back");
        assert_eq!(back.len(), 4 + 12);
    }
}
