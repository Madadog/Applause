//! **A song that is compiled over and over is the same song**, whatever was
//! kept from the time before — and what an edit did not touch is not worked out
//! again.

use applause_session_shared as _;

use std::collections::BTreeSet;
use std::sync::Arc;

use applause_engine::{NodePlan, Program, Source, StretchAlgo};
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::{Command, Document, Event};
use applause_model::ids::{ClipId, LaneId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::History;
use applause_plugin::BuiltinId;
use applause_session::{compile, compile_again, Compile, Kept, RecordPlan, Resources, Warped};
use applause_time::MusicalTime;

const B: MusicalTime = MusicalTime::BEAT;

/// Audio that turns up, goes, and is stretched in its own time.
#[derive(Default)]
struct Park {
    edition: u64,
    takes: BTreeSet<u64>,
    /// Whether what is stretched has been.
    stretched: bool,
}

impl Resources for Park {
    fn source(&self, source: &AudioSource) -> Option<Arc<Source>> {
        match source {
            AudioSource::Take(n) if self.takes.contains(n) => {
                Some(Source::mono(vec![*n as f32; 4]))
            }
            _ => None,
        }
    }

    fn warped(&self, _: &Warped<'_>) -> Option<(Arc<Source>, i64)> {
        self.stretched.then(|| (Source::mono(vec![0.5; 3]), 0))
    }

    fn edition(&self) -> Option<u64> {
        Some(self.edition)
    }
}

/// What the song is compiled with, beside the song.
#[derive(Default)]
struct Desk {
    park: Park,
    record: RecordPlan,
    writing: BTreeSet<LaneId>,
    kept: Kept,
}

impl Desk {
    fn again(&mut self, doc: &Document, rate: u32) -> Arc<Program> {
        let ctx = Compile {
            record: &self.record,
            writing: &self.writing,
            ..Compile::new(rate, 1, &self.park)
        };
        let again = compile_again(doc, &ctx, &mut self.kept).unwrap();
        let fresh = compile(doc, &ctx).unwrap();
        let (again_says, fresh_says) = (format!("{again:?}"), format!("{fresh:?}"));
        assert!(
            again_says == fresh_says,
            "{again:#?}\n\nis not\n\n{fresh:#?}"
        );
        again
    }
}

/// Numbers that are the same ones every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize]
    }
}

const LANES: [AutomationTarget; 9] = [
    AutomationTarget::TrackGain,
    AutomationTarget::TrackPan,
    AutomationTarget::TrackMute,
    AutomationTarget::MidiCc { controller: 1 },
    AutomationTarget::PitchBend,
    AutomationTarget::Aftertouch,
    AutomationTarget::TrackWidth,
    AutomationTarget::TrackShelf { shelf: applause_model::track::Shelf::High },
    AutomationTarget::ShelfFrequency { shelf: applause_model::track::Shelf::High },
];

/// An edit of any kind that has to do with what is compiled, of one of four
/// tracks. Many are refused, for there being nothing of the name.
fn any(dice: &mut Dice, next: &mut u64) -> Command {
    *next += 1;
    let t = 1 + dice.below(4);
    let track = TrackId(t);
    // Few enough numbers that a clip is mostly there: some of them notes, the
    // rest recordings.
    let (notes, sound) = (
        ClipId(t * 100 + dice.below(4)),
        ClipId(t * 100 + 50 + dice.below(4)),
    );
    let clip = dice.one(&[notes, sound]);
    let lane = LaneId(t * 10 + dice.below(6));
    let (at, len) = (B * dice.below(16) as i64, B * dice.below(9) as i64);
    let note = NoteId(dice.below(*next));
    let value = dice.below(100) as f64 / 50.0 - 1.0;
    match dice.below(32) {
        0 | 1 => ClipCommand::AddMidi {
            track,
            clip: notes,
            start: at,
            len,
        }
        .into(),
        2 | 3 => {
            let (source, offset_samples) = (AudioSource::Take(dice.below(4)), dice.below(3) as i64);
            ClipCommand::AddAudio {
                track,
                clip: sound,
                source,
                start: at,
                len,
                offset_samples,
            }
            .into()
        }
        4..=8 => {
            let (pitch, note) = (40 + dice.below(40) as u8, NoteId(*next));
            NoteCommand::Add {
                track,
                clip: notes,
                note,
                pitch,
                start: at,
                len,
                velocity: 0.8,
            }
            .into()
        }
        9 => NoteCommand::SetVelocity {
            track,
            clip: notes,
            note,
            velocity: 0.4,
        }
        .into(),
        10 => ClipCommand::Move {
            track,
            clip,
            start: at,
        }
        .into(),
        11 => ClipCommand::Resize { track, clip, len }.into(),
        12 => ClipCommand::SetMuted {
            track,
            clip,
            muted: dice.below(2) == 0,
        }
        .into(),
        13 => ClipCommand::Remove { track, clip }.into(),
        14 => {
            let (stretch, pitch_semitones) = (dice.one(&[0.5, 1.0, 2.0]), dice.one(&[0.0, 3.0]));
            ClipCommand::SetAudioWarp {
                track,
                clip: sound,
                stretch,
                pitch_semitones,
            }
            .into()
        }
        15 => {
            let algo = dice.one(&[
                StretchAlgo::Resample,
                StretchAlgo::Wsola,
                StretchAlgo::Spectral,
            ]);
            ClipCommand::SetAudioStretchAlgo {
                track,
                clip: sound,
                algo,
            }
            .into()
        }
        16 => {
            let (gain_db, fade_in, fade_out) = (value as f32, B, B * 2);
            ClipCommand::SetAudioMix {
                track,
                clip: sound,
                gain_db,
                fade_in,
                fade_out,
            }
            .into()
        }
        17 | 18 => {
            let target = LANES[(lane.0 % 10) as usize];
            AutomationCommand::AddLane {
                track,
                lane,
                target,
                default: 0.0,
                scale: None,
            }
            .into()
        }
        19..=22 => {
            let (interp, tension) = (
                dice.one(&[Interp::Linear, Interp::Hold]),
                dice.one(&[0.0, 0.4]),
            );
            AutomationCommand::SetPoint {
                track,
                lane,
                at,
                value,
                interp,
                tension,
            }
            .into()
        }
        23 => AutomationCommand::SetLaneBypass {
            track,
            lane,
            bypass: dice.below(2) == 0,
        }
        .into(),
        24 => AutomationCommand::RemoveLane { track, lane }.into(),
        25 => TrackCommand::SetGain {
            id: track,
            db: value as f32,
        }
        .into(),
        26 => TrackCommand::Reorder {
            id: track,
            to: dice.below(4) as usize,
        }
        .into(),
        27 if dice.below(4) == 0 => TrackCommand::Remove { id: track }.into(),
        27 => TrackCommand::SetMute {
            id: track,
            mute: dice.below(2) == 0,
        }
        .into(),
        28 | 29 => {
            let (kind, name) = (TrackKind::Midi, "t".into());
            TrackCommand::Add {
                id: track,
                kind,
                name,
            }
            .into()
        }
        30 => {
            // One that reads what is written on the notes, and one that does not.
            let plugin = PluginRef::Builtin(dice.one(&[BuiltinId::Strings, BuiltinId::PolySynth]));
            let (slot, id) = (PluginSlot::Instrument, ProcessorId(*next));
            PluginCommand::Insert {
                track,
                slot,
                id,
                plugin,
            }
            .into()
        }
        _ => TempoCommand::Set {
            bpm: dice.one(&[90.0, 120.0, 140.0]),
        }
        .into(),
    }
}

#[test]
fn whatever_is_done_to_a_song_it_is_compiled_as_if_for_the_first_time() {
    let mut taken = 0;
    for seed in 0..12 {
        let (mut dice, mut next) = (Dice(seed), 1000);
        let (mut desk, mut h) = (Desk::default(), History::new(Document::default()));
        if seed % 2 == 0 {
            // Its places in recordings are counted at one rate, whatever it is
            // played at.
            h.state_rate(48_000);
        }
        let mut rate = 48_000;
        for _ in 0..800 {
            match dice.below(20) {
                0 | 1 => drop(h.undo()),
                2 | 3 => drop(h.redo()),
                4 => {
                    // A recording arrives, or is let go of.
                    let take = dice.below(4);
                    if !desk.park.takes.remove(&take) {
                        desk.park.takes.insert(take);
                    }
                    desk.park.edition += 1;
                }
                5 => {
                    desk.park.stretched ^= true;
                    desk.park.edition += 1;
                }
                6 => {
                    // A lane is written by hand, or let go.
                    let lane = LaneId((1 + dice.below(4)) * 10 + dice.below(6));
                    if !desk.writing.remove(&lane) {
                        desk.writing.insert(lane);
                    }
                }
                7 if dice.below(4) == 0 => rate = 92_100 - rate,
                _ => {
                    let events = h.edit(any(&mut dice, &mut next));
                    taken += usize::from(!events.iter().any(Event::is_rejection));
                }
            }
            desk.again(h.document(), rate);
        }
    }
    assert!(taken > 2000, "only {taken} of the edits did anything");
}

/// Two tracks with something of each kind on them.
fn song() -> (Desk, History) {
    let mut h = History::new(Document::default());
    let mut run = |cmd: Command| {
        let events = h.edit(cmd);
        assert!(!events.iter().any(Event::is_rejection), "{events:?}");
    };
    for t in 1..=2 {
        let track = TrackId(t);
        let (kind, name) = (TrackKind::Midi, "t".into());
        run(TrackCommand::Add {
            id: track,
            kind,
            name,
        }
        .into());
        let (clip, sound) = (ClipId(t * 100), ClipId(t * 100 + 50));
        run(ClipCommand::AddMidi {
            track,
            clip,
            start: B,
            len: B * 4,
        }
        .into());
        let (note, start) = (NoteId(t), MusicalTime::ZERO);
        run(NoteCommand::Add {
            track,
            clip,
            note,
            pitch: 60,
            start,
            len: B,
            velocity: 0.8,
        }
        .into());
        let (source, offset_samples) = (AudioSource::Take(1), 0);
        run(ClipCommand::AddAudio {
            track,
            clip: sound,
            source,
            start: B,
            len: B,
            offset_samples,
        }
        .into());
        for (i, target) in [LANES[0], LANES[1], LANES[3]].into_iter().enumerate() {
            let lane = LaneId(t * 10 + i as u64);
            run(AutomationCommand::AddLane {
                track,
                lane,
                target,
                default: 0.0,
                scale: None,
            }
            .into());
            run(point(track, lane, 0.0));
            run(AutomationCommand::SetPoint {
                track,
                lane,
                at: B * 3,
                value: 1.0,
                interp: Interp::Linear,
                tension: 0.0,
            }
            .into());
        }
    }
    let mut desk = Desk::default();
    desk.park.takes.insert(1);
    (desk, h)
}

fn point(track: TrackId, lane: LaneId, value: f64) -> Command {
    let (at, interp, tension) = (B, Interp::Linear, 0.0);
    AutomationCommand::SetPoint {
        track,
        lane,
        at,
        value,
        interp,
        tension,
    }
    .into()
}

/// What of a node was worked out anew.
fn anew(a: &NodePlan, b: &NodePlan) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !Arc::ptr_eq(&a.events, &b.events) {
        out.push("events");
    }
    if !Arc::ptr_eq(&a.spans, &b.spans) {
        out.push("clips");
    }
    let lanes = a.automation.iter().zip(&b.automation);
    if lanes
        .clone()
        .any(|(a, b)| !Arc::ptr_eq(&a.points, &b.points))
    {
        out.push("a lane");
    }
    out
}

#[test]
fn only_what_an_edit_is_about_is_worked_out_again() {
    let (track, lane) = (TrackId(2), LaneId(20));
    let edits: [(Command, &[&str]); 7] = [
        (
            TrackCommand::SetGain {
                id: track,
                db: -3.0,
            }
            .into(),
            &[],
        ),
        (
            TrackCommand::SetMute {
                id: track,
                mute: true,
            }
            .into(),
            &[],
        ),
        (
            TrackCommand::Rename {
                id: track,
                name: "x".into(),
            }
            .into(),
            &[],
        ),
        (
            ClipCommand::Move {
                track,
                clip: ClipId(200),
                start: B * 7,
            }
            .into(),
            &["events"],
        ),
        (
            ClipCommand::Move {
                track,
                clip: ClipId(250),
                start: B * 7,
            }
            .into(),
            &["clips"],
        ),
        (point(track, lane, 0.5), &["a lane"]),
        // This one is a wheel: it is played with the notes.
        (point(track, LaneId(22), 0.5), &["events"]),
    ];
    for (edit, want) in edits {
        let (mut desk, mut h) = song();
        let was = desk.again(h.document(), 48_000);
        h.edit(edit.clone());
        let now = desk.again(h.document(), 48_000);
        assert!(
            anew(&was.nodes()[0], &now.nodes()[0]).is_empty(),
            "the other track: {edit:?}"
        );
        assert_eq!(anew(&was.nodes()[1], &now.nodes()[1]), want, "{edit:?}");
    }
}

#[test]
fn a_hand_that_is_still_dragging_works_nothing_out_again() {
    let (mut desk, mut h) = song();
    let was = desk.again(h.document(), 48_000);
    h.edit(TrackCommand::SetGain {
        id: TrackId(2),
        db: -1.0,
    });
    for i in 0..20 {
        let db = -(i as f32);
        h.edit_all_continuing([TrackCommand::SetGain { id: TrackId(2), db }.into()]);
        let now = desk.again(h.document(), 48_000);
        for (a, b) in was.nodes().iter().zip(now.nodes()) {
            assert!(anew(a, b).is_empty(), "step {i}");
        }
    }
}
