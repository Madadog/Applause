//! **A song sung by a voice from a file**, rendered: whatever has to be worked
//! out for it is waited for, also where nothing has been played yet, as on the
//! command line. With a stand-in made here.

#[path = "../../voices/src/kit/statistics.rs"]
mod statistics;

use applause_session_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::speech::params::param as p;
use applause_session::speech::script::Script;
use applause_session::speech::throat::FROM_FILE;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

/// The resonances of the five Japanese vowels.
const VOWELS: [[f32; 3]; 5] = [
    [800.0, 1250.0, 2600.0],
    [300.0, 2300.0, 3000.0],
    [340.0, 1150.0, 2300.0],
    [480.0, 1950.0, 2600.0],
    [480.0, 820.0, 2500.0],
];

const T: TrackId = TrackId(1);
const SLOT: PluginSlot = PluginSlot::Instrument;

/// "See", "knee" and "tee" on the second beat and after, two beats each.
fn song(script: &Script, sings: f64) -> Session {
    let mut s = Session::new(Config::default());
    let beat = MusicalTime::BEAT;
    let clip = ClipId(10);
    s.edit_all([
        TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "Choir".into(),
        }
        .into(),
        PluginCommand::Insert {
            track: T,
            slot: SLOT,
            id: ProcessorId(5),
            plugin: PluginRef::Builtin(BuiltinId::Speech),
        }
        .into(),
        PluginCommand::SetPatch {
            track: T,
            slot: SLOT,
            patch: Patch {
                params: vec![(p::MODE, sings), (p::GENERATOR, FROM_FILE as f64)],
                state: Some(script.to_bytes().into()),
                ..Default::default()
            },
        }
        .into(),
        ClipCommand::AddMidi {
            track: T,
            clip,
            start: MusicalTime::ZERO,
            len: beat * 8,
        }
        .into(),
    ]);
    for k in 0..3 {
        s.edit(NoteCommand::Add {
            track: T,
            clip,
            note: NoteId(20 + k as u64),
            pitch: 57 + 2 * k as u8,
            start: beat * (1 + 2 * k),
            len: beat * 2,
            velocity: 0.8,
        });
    }
    s
}

/// How loud each of the notes is in its middle.
fn sung(s: &mut Session) -> [f64; 3] {
    let (y, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 8);
    let at = |t: f64| (t * f64::from(Config::default().sample_rate)) as usize;
    [1.0, 2.0, 3.0].map(|from| {
        let y = &y[at(from)..at(from + 0.3)];
        let sum: f64 = y.iter().map(|v| f64::from(*v).powi(2)).sum();
        (sum / y.len() as f64).sqrt()
    })
}

#[test]
fn a_song_that_a_file_sings_is_all_there_in_the_first_render() {
    is_all_there("small.flitevox", &statistics::flite(true));
    is_all_there("small.htsvoice", &statistics::hts(false));
}

fn is_all_there(name: &str, voice: &[u8]) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(name);
    std::fs::write(&file, voice).unwrap();
    let mut script = Script::default();
    script.voice = Some(file.clone());
    script.words = "see knee tee".into();

    // As it is made, and as it is opened again.
    let mut made = song(&script, 1.0);
    let project = folder.path().join("song.json");
    made.save(&project).unwrap();
    let levels = sung(&mut made);
    assert!(
        levels.iter().all(|l| *l > 0.003),
        "{name}, made: {levels:?}"
    );
    let mut opened = Session::new(Config::default());
    opened.open(&project, folder.path()).unwrap();
    let levels = sung(&mut opened);
    assert!(
        levels.iter().all(|l| *l > 0.003),
        "{name}, opened: {levels:?}"
    );

    // And where it has been told to sing only since the last one.
    let mut told = song(&script, 0.0);
    sung(&mut told);
    told.edit(PluginCommand::SetParam {
        track: T,
        slot: SLOT,
        param: p::MODE,
        value: 1.0,
    });
    let levels = sung(&mut told);
    assert!(
        levels.iter().all(|l| *l > 0.003),
        "{name}, told: {levels:?}"
    );
}
