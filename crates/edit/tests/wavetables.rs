//! **A wavetable of one's own from a file and into one**, as requests: what the
//! wavetable synth's window asks for.

use applause_edit_shared as _;

use applause_edit::action::{Outcome, Request};
use applause_edit::Driver;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::wavetable::own::recording::How;
use applause_session::wavetable::own::{waves, Own, Table, Wave};
use applause_session::wavetable::params::{knob, osc, Module};
use applause_session::wavetable::tables;
use applause_session::wavetables::{from_file, to_file};
use applause_session::{Config, Session};

const T: TrackId = TrackId(1);
const SYNTH: ProcessorId = ProcessorId(5);

fn with(plugin: BuiltinId) -> (Driver, Session) {
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: T,
        kind: TrackKind::Midi,
        name: "synth".into(),
    });
    s.edit(PluginCommand::Insert {
        track: T,
        slot: PluginSlot::Instrument,
        id: SYNTH,
        plugin: PluginRef::Builtin(plugin),
    });
    (Driver::new(), s)
}

fn ask(driver: &mut Driver, s: &mut Session, request: Request) -> Option<String> {
    driver.apply(s, Outcome::request(request)).status
}

#[test]
fn a_table_is_loaded_into_one_oscillator_saved_and_undone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Three.wav");
    let all = (0..3).map(|k| Wave::of(&waves::plain(k)));
    to_file(&path, &Table::new("Three", all.collect())).unwrap();
    let (mut driver, mut s) = with(BuiltinId::Wavetable);
    let load = |which| Request::LoadTable {
        processor: SYNTH,
        which,
        how: How::Best,
        path: path.clone(),
    };
    ask(&mut driver, &mut s, load(2));
    let synth = s.document().processor(SYNTH).unwrap().clone();
    let at = |what: u32| {
        let mut all = synth.params.iter();
        all.find(|(id, _)| *id == osc(2, what)).map(|(_, v)| *v)
    };
    assert_eq!(at(knob::ON), Some(1.0));
    assert_eq!(at(knob::MODULE), Some(Module::Table as usize as f64));
    assert_eq!(at(knob::TABLE), Some(tables::OWN as f64));
    let own = Own::of(synth.state.as_deref());
    let table = own.tables[2].as_ref().unwrap();
    assert_eq!((table.name.as_str(), table.long), ("Three", 3));

    // Out again, and one of those it comes with as well.
    let out = dir.path().join("out.wav");
    let save = |which| Request::SaveTable {
        processor: SYNTH,
        which,
        path: out.clone(),
    };
    ask(&mut driver, &mut s, save(2));
    assert_eq!(from_file(&out, How::Best).unwrap().keys, table.keys);
    ask(&mut driver, &mut s, save(0));
    let built = tables::bank(tables::FIRST).unwrap();
    assert_eq!(from_file(&out, How::Best).unwrap().long, built.frames());

    s.undo();
    let synth = s.document().processor(SYNTH).unwrap();
    assert!(synth.params.is_empty() && synth.state.is_none());
}

#[test]
fn what_is_no_table_is_said_to_be_none_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("words.wav");
    std::fs::write(&path, "nothing to be heard").unwrap();
    for plugin in [BuiltinId::Wavetable, BuiltinId::Fm] {
        let (mut driver, mut s) = with(plugin);
        let before = s.document().clone();
        let load = Request::LoadTable {
            processor: SYNTH,
            which: 0,
            how: How::Best,
            path: path.clone(),
        };
        assert!(ask(&mut driver, &mut s, load).is_some(), "it says why not");
        assert_eq!(*s.document(), before);
    }
}
