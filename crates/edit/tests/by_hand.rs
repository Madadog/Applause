//! **A pointer's drag is a hand on the knob, a bound controller is not**: the
//! first may glide, and the second lands where a lane written from it will.

use applause_edit_shared as _;

use applause_edit::action::Outcome;
use applause_edit::Driver;
use applause_model::automation::AutomationTarget;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::{Config, RawMidi, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const CC: u8 = 74;

fn insert(slot: PluginSlot, id: u64, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track: TRACK,
        slot,
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

fn to(db: f64) -> Vec<Command> {
    vec![PluginCommand::SetParam {
        track: TRACK,
        slot: PluginSlot::Fx(0),
        param: 0,
        value: db,
    }
    .into()]
}

/// A held note through a gain, playing, with a controller bound to the gain.
fn playing() -> Session {
    let mut s = Session::new(Config::default());
    s.edit_all([
        TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Midi,
            name: "synth".into(),
        }
        .into(),
        insert(PluginSlot::Instrument, 1, BuiltinId::PolySynth),
        insert(PluginSlot::Fx(0), 2, BuiltinId::Gain),
        ClipCommand::AddMidi {
            track: TRACK,
            clip: ClipId(10),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 8,
        }
        .into(),
        NoteCommand::Add {
            track: TRACK,
            clip: ClipId(10),
            note: NoteId(11),
            pitch: 48,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 8,
            velocity: 1.0,
        }
        .into(),
        LearnCommand::SetCcBinding {
            cc: CC,
            track: TRACK,
            target: AutomationTarget::PluginParam {
                processor: ProcessorId(2),
                param: 0,
            },
            min: -24.0,
            max: 0.0,
        }
        .into(),
    ]);
    // The first message there is opens the input, which lets go of every note.
    turn(&mut s, CC + 1, 0);
    s.transport(TransientCommand::Play);
    for _ in 0..40 {
        block(&mut s);
    }
    s
}

fn turn(s: &mut Session, cc: u8, value: u8) {
    s.write_midi(RawMidi {
        frame: 0,
        data: [0xB0, cc, value],
        len: 3,
    });
}

fn block(s: &mut Session) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    s.render(&mut l, &mut r);
    l
}

#[test]
fn a_drag_glides() {
    let (mut hand, mut edit, mut driver) = (playing(), playing(), Driver::new());
    driver.drag(&mut hand, Outcome::commands(to(-12.0)));
    edit.edit_all(to(-12.0));
    assert!(block(&mut hand) != block(&mut edit));
    for _ in 0..6 {
        block(&mut hand);
        block(&mut edit);
    }
    assert!(block(&mut hand) == block(&mut edit), "and then it is there");
}

#[test]
fn a_bound_controller_lands() {
    let (mut knob, mut edit, mut driver) = (playing(), playing(), Driver::new());
    // Twice: the first tick opens the gesture and the next ones go on with it.
    for value in [20, 100, 60] {
        turn(&mut knob, CC, value);
        block(&mut knob);
        block(&mut edit);
        driver.cc_tick(&mut knob);
        let moved = knob.document().processor(ProcessorId(2)).unwrap().params[0].1;
        assert_ne!(moved, 0.0, "the controller is bound to it");
        edit.edit_all(to(moved));
        assert!(block(&mut knob) == block(&mut edit), "{value}");
    }
}
