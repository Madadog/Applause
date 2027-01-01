//! **Two mixes held against each other**, as they sound, and as they are saved.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::Session;
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime(applause_time::PPQN);
const T: TrackId = TrackId(1);

fn song() -> Session {
    let mut s = Session::new(Config { sample_rate: 8_000.0, max_block: 256, ..Config::default() });
    let click: Vec<f32> = (0..16_000).map(|i| if i % 2_000 < 40 { 0.5 } else { 0.0 }).collect();
    s.adopt_take(1, vec![click]);
    s.edit_all([
        Command::from(TrackCommand::Add { id: T, kind: TrackKind::Audio, name: "Clicks".into() }),
        ClipCommand::AddAudio {
            track: T,
            clip: ClipId(10),
            source: AudioSource::Take(1),
            start: MusicalTime::ZERO,
            len: BEAT * 4,
            offset_samples: 0,
        }
        .into(),
    ]);
    s
}

fn sound(s: &mut Session) -> Vec<f32> {
    let (l, r) = s.bounce(MusicalTime::ZERO, BEAT * 5);
    [l, r].concat()
}

#[test]
fn each_mix_sounds_as_it_did() {
    let mut s = song();
    let a = sound(&mut s);
    s.edit(RoutingCommand::SwapMix);
    assert!(sound(&mut s) == a, "it begins as a copy");
    let (slot, plugin) = (PluginSlot::Fx(0), PluginRef::Builtin(BuiltinId::Reverb));
    s.edit(PluginCommand::Insert { track: T, slot, id: ProcessorId(5), plugin });
    s.edit(TrackCommand::SetGain { id: T, db: -6.0 });
    let b = sound(&mut s);
    assert!(a != b);
    for (mix, name) in [(&a, "A"), (&b, "B"), (&a, "A again")] {
        s.edit(RoutingCommand::SwapMix);
        assert!(&sound(&mut s) == mix, "{name}");
    }
    s.undo();
    assert!(sound(&mut s) == b, "going over is a step to undo");
}

/// The room of a reverb that only the mix not heard has is in the file all the same.
#[test]
fn what_only_the_other_mix_plays_is_saved() {
    let dir = tempfile::tempdir().expect("a folder");
    let room = dir.path().join("room.wav");
    let sound = (0..800).map(|i| 0.9f32.powi(i) * 0.5).collect::<Vec<_>>();
    applause_audio_file::write(&room, &sound, 8_000).expect("write");
    let mut s = song();
    s.edit(RoutingCommand::SwapMix);
    let (slot, plugin) = (PluginSlot::Fx(0), PluginRef::Builtin(BuiltinId::Reverb));
    s.edit(PluginCommand::Insert { track: T, slot, id: ProcessorId(5), plugin });
    let patch = Patch { sounds: vec![AudioSource::File(room.clone())], ..Patch::default() };
    s.edit(PluginCommand::SetPatch { track: T, slot, patch });
    s.edit(RoutingCommand::SwapMix);
    s.edit(PluginCommand::Remove { track: T, slot });
    let to = dir.path().join("song");
    std::fs::create_dir(&to).expect("a folder for it");
    s.save(&to).expect("saved");
    std::fs::remove_file(&room).expect("gone from where it was");
    let back = applause_model::package::open_folder(&to).expect("opens").document;
    let there: Vec<_> = back.audio_sources().collect();
    assert_eq!(there.len(), 2, "the clicks and the room");
    for source in there {
        let AudioSource::File(path) = source else { panic!("{source:?} has no file") };
        assert!(path.exists(), "{}", path.display());
    }
}

#[test]
fn both_are_listened_to_and_nothing_is_changed_by_it() {
    let mut s = song();
    assert!(s.both_mixes().is_err(), "there is only one");
    s.edit(RoutingCommand::SwapMix);
    s.edit(TrackCommand::SetGain { id: T, db: -6.0 });
    let (slot, plugin) = (PluginSlot::Fx(0), PluginRef::Builtin(BuiltinId::Eq));
    s.edit(PluginCommand::Insert { track: T, slot, id: ProcessorId(5), plugin });
    let (was, sounds) = (s.document().clone(), sound(&mut s));
    let (now, other) = s.both_mixes().expect("both are heard");
    assert!((other - now - 6.0).abs() < 0.05, "{now} and {other}");
    assert_eq!(*s.document(), was);
    assert!(sound(&mut s) == sounds);
}
