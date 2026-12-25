//! **Only a hand on a knob glides.** Every other way a parameter is moved is
//! part of the project and lands at once, as it always did: an edit, a preset,
//! what a bound controller does, an undo and a redo. And a bounce or a freeze
//! begins where the knobs are, not on their way there.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::Session;
use applause_time::MusicalTime;

const BLOCK: usize = 256;

fn insert(slot: PluginSlot, id: u64, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track: TrackId(1),
        slot,
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

/// The decibels of the gain. (Its one parameter that there always was.)
fn to(db: f64) -> [Command; 1] {
    [PluginCommand::SetParam {
        track: TrackId(1),
        slot: PluginSlot::Fx(0),
        param: 0,
        value: db,
    }
    .into()]
}

/// A held note, and the same one through a gain: what comes out of the second
/// over what comes out of the first is the gain, sample by sample.
struct Pair {
    dry: Session,
    wet: Session,
}

impl Pair {
    fn new() -> Self {
        let held = || {
            let mut s = Session::new(Config::default());
            s.edit_all([
                Command::from(TrackCommand::Add {
                    id: TrackId(1),
                    kind: TrackKind::Midi,
                    name: "synth".into(),
                }),
                insert(PluginSlot::Instrument, 1, BuiltinId::PolySynth),
                ClipCommand::AddMidi {
                    track: TrackId(1),
                    clip: ClipId(10),
                    start: MusicalTime::ZERO,
                    len: MusicalTime::BEAT * 4,
                }
                .into(),
                NoteCommand::Add {
                    track: TrackId(1),
                    clip: ClipId(10),
                    note: NoteId(11),
                    pitch: 48,
                    start: MusicalTime::ZERO,
                    len: MusicalTime::BEAT * 4,
                    velocity: 1.0,
                }
                .into(),
            ]);
            s
        };
        let (dry, mut wet) = (held(), held());
        wet.edit(insert(PluginSlot::Fx(0), 2, BuiltinId::Gain));
        let mut pair = Self { dry, wet };
        for s in [&mut pair.dry, &mut pair.wet] {
            s.transport(TransientCommand::Play);
        }
        for _ in 0..40 {
            pair.block();
        }
        pair
    }

    /// The gain, in decibels, at the first and the last sample of the next
    /// block at which there is anything to measure it by.
    fn block(&mut self) -> (f32, f32) {
        let [dry, wet] = [&mut self.dry, &mut self.wet].map(|s| {
            let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
            s.render(&mut l, &mut r);
            l
        });
        ends(&dry, &wet)
    }

    fn bounced(&mut self) -> (f32, f32) {
        let [dry, wet] = [&mut self.dry, &mut self.wet]
            .map(|s| s.bounce(MusicalTime::ZERO, MusicalTime::BEAT).0);
        ends(&dry, &wet)
    }
}

fn ends(dry: &[f32], wet: &[f32]) -> (f32, f32) {
    let gains: Vec<f32> = (dry.iter().zip(wet))
        .filter(|(d, _)| d.abs() > 1e-3)
        .map(|(d, w)| 20.0 * (w / d).log10())
        .collect();
    (gains[0], gains[gains.len() - 1])
}

#[track_caller]
fn lands(p: &mut Pair, db: f32) {
    let (first, last) = p.block();
    assert!((first - db).abs() < 0.01, "{first} and not {db} at once");
    assert!((last - db).abs() < 0.01, "{last} and not {db}");
}

#[test]
fn an_edit_a_preset_a_controller_an_undo_and_a_redo_all_land_at_once() {
    let mut p = Pair::new();
    lands(&mut p, 0.0);
    p.wet.edit_all(to(-12.0));
    lands(&mut p, -12.0);
    // What a controller does after its first tick.
    p.wet.edit_all_continuing(to(-3.0));
    lands(&mut p, -3.0);
    p.wet.undo();
    lands(&mut p, 0.0);
    p.wet.redo();
    lands(&mut p, -3.0);
}

#[test]
fn a_hand_glides_and_what_comes_after_it_does_not() {
    let mut p = Pair::new();
    p.wet.edit_all_by_hand(to(-12.0));
    let (first, last) = p.block();
    assert!(first > -0.2, "it leaves from where it was: {first}");
    assert!(
        last < first - 1.0 && last > -11.0,
        "and is on its way: {last}"
    );
    for _ in 0..4 {
        p.block();
    }
    lands(&mut p, -12.0);
    p.wet.edit_all(to(6.0));
    lands(&mut p, 6.0);
}

#[test]
fn a_bounce_and_a_freeze_begin_where_a_hand_left_the_knob() {
    let mut p = Pair::new();
    p.wet.edit_all_by_hand(to(-12.0));
    let (first, last) = p.bounced();
    assert!((first + 12.0).abs() < 0.01 && (last + 12.0).abs() < 0.01);

    let mut p = Pair::new();
    p.wet.edit_all_by_hand(to(-12.0));
    p.wet.freeze(TrackId(1)).expect("it can be frozen");
    let (first, last) = p.bounced();
    assert!(
        (first + 12.0).abs() < 0.1 && (last + 12.0).abs() < 0.1,
        "{first} {last}"
    );
}
