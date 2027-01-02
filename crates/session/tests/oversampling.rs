//! **A plugin run faster than the project**, always or only where the song is
//! written to a file: in time with everything else, the same however it is
//! rendered, and as it was when an export is over.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{Oversampling, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_model::Command;
use applause_plugin::BuiltinId;
use applause_session::effects::convolution::{params::param as p, spaces};
use applause_session::{Export, HowLoud, Session, SoundFormat};
use applause_time::MusicalTime;

const FX: PluginSlot = PluginSlot::Fx(0);

fn insert(track: u64, slot: PluginSlot, id: u64, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track: TrackId(track),
        slot,
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

fn over(slot: PluginSlot, times: u8, only_exporting: bool) -> Command {
    PluginCommand::SetOversampling {
        track: TrackId(1),
        slot,
        times,
        only_exporting,
    }
    .into()
}

/// Two synths that play a note each, the first through `effect`.
fn song(effect: BuiltinId) -> Session {
    let mut s = Session::new(Config::default());
    for track in [1, 2] {
        let (id, clip) = (TrackId(track), ClipId(10 * track));
        s.edit_all([
            Command::from(TrackCommand::Add {
                id,
                kind: TrackKind::Midi,
                name: format!("part {track}"),
            }),
            insert(track, PluginSlot::Instrument, track, BuiltinId::PolySynth),
            ClipCommand::AddMidi {
                track: id,
                clip,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
            }
            .into(),
            NoteCommand::Add {
                track: id,
                clip,
                note: NoteId(100 * track),
                pitch: 45 + 7 * track as u8,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
                velocity: 0.7,
            }
            .into(),
        ]);
    }
    s.edit(insert(1, FX, 3, effect));
    s
}

fn bounce(s: &mut Session) -> Vec<f32> {
    let (mut l, r) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
    l.extend(r);
    assert!(
        l.iter().any(|x| x.abs() > 0.05),
        "there is something to hear"
    );
    l
}

/// What is heard when it is played from the beginning.
fn play(s: &mut Session) -> Vec<f32> {
    s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    s.transport(TransientCommand::Play);
    let mut all = Vec::new();
    for _ in 0..60 {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        all.extend(l);
    }
    s.transport(TransientCommand::Stop);
    let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
    s.render(&mut l, &mut r);
    all
}

fn furthest(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

#[test]
fn an_oversampled_plugin_is_in_time_with_the_rest() {
    let plain = bounce(&mut song(BuiltinId::Gain));
    for times in [2, 4, 8] {
        let mut s = song(BuiltinId::Gain);
        s.edit(over(FX, times, false));
        assert!(s.troubles().is_empty());
        let off = furthest(&plain, &bounce(&mut s));
        assert!(off > 0.0 && off < 2e-3, "{times}: {off}");
    }
}

#[test]
fn a_synth_can_be_and_a_step_back_undoes_it() {
    let mut s = song(BuiltinId::Gain);
    let plain = bounce(&mut s);
    s.edit(over(PluginSlot::Instrument, 4, false));
    assert_ne!(bounce(&mut s), plain);
    s.undo();
    assert!(bounce(&mut s) == plain, "as it was, to the bit");
}

#[test]
fn only_in_an_export_it_is_plain_when_played_and_the_same_in_every_file() {
    let mut s = song(BuiltinId::Saturator);
    s.edit(PluginCommand::SetParam {
        track: TrackId(1),
        slot: FX,
        param: 0,
        value: 20.0,
    });
    let plain = bounce(&mut s);
    // How a synth stands when it is played again is not how it began.
    let played = play(&mut s);
    let again = play(&mut s);
    bounce(&mut s);
    s.edit(over(FX, 4, false));
    let always = bounce(&mut s);
    assert_ne!(always, plain);

    s.edit(over(FX, 4, true));
    assert!(play(&mut s) == played, "nothing to wait for");
    for _ in 0..2 {
        assert!(bounce(&mut s) == always, "the same as if it always were");
        assert!(play(&mut s) == played, "and after it as before");
    }

    // On a thread of its own, once to the end and once called off.
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.wav");
    let export = || Export {
        from: MusicalTime::ZERO,
        until: MusicalTime::BEAT,
        to: to.clone(),
        each_track: false,
        sections: Vec::new(),
        sounds: Vec::new(),
        format: SoundFormat::WavFloat,
        rate: None,
        level: HowLoud::AsItIs,
        level_each: false,
        mono: false,
        ring_out: false,
        about: Default::default(),
    };
    s.begin_export(export()).unwrap();
    s.finish_export().unwrap().unwrap();
    let (sides, _) = applause_audio_file::read_channels(&to).unwrap();
    assert!(sides.concat() == always);
    assert!(play(&mut s) == played);
    s.begin_export(export()).unwrap();
    s.cancel_export();
    // Started over or not, by whether it had begun; the effect has been, and has
    // to find its feet.
    let after = play(&mut s);
    let off = [&played, &again].map(|p| furthest(&after[1024..], &p[1024..]));
    assert!(off[0].min(off[1]) < 1e-4, "{off:?}");

    // A knob turned afterwards is heard by the one that is played, and an edit
    // while it is written calls it off.
    s.begin_export(export()).unwrap();
    let edit = PluginCommand::SetParam {
        track: TrackId(1),
        slot: FX,
        param: 0,
        value: 3.0,
    };
    s.edit(edit);
    assert!(s.exporting().is_none());
    bounce(&mut s);
    let less = play(&mut s);
    assert!(less != played);
    let mut fresh = song(BuiltinId::Saturator);
    fresh.edit(PluginCommand::SetParam {
        track: TrackId(1),
        slot: FX,
        param: 0,
        value: 3.0,
    });
    bounce(&mut fresh);
    assert!(play(&mut fresh) == less);
}

#[test]
fn a_frozen_track_begins_where_it_did() {
    let mut s = song(BuiltinId::Gain);
    let plain = bounce(&mut s);
    s.edit(over(FX, 4, true));
    s.freeze(TrackId(1)).unwrap();
    let off = furthest(&plain, &bounce(&mut s));
    assert!(off < 2e-3, "{off}");
}

#[test]
fn it_is_saved_and_what_makes_no_sense_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.applause");
    let mut s = song(BuiltinId::Gain);
    s.edit(over(FX, 8, true));
    s.save(&path).unwrap();
    let mut other = Session::new(Config::default());
    other.open(&path, dir.path()).unwrap();
    let kept = other.document().tracks[0].fx[0].oversampling;
    let set = Oversampling {
        times: 8,
        only_exporting: true,
    };
    assert_eq!(kept, set);

    assert!(s.edit(over(FX, 3, false)).iter().all(|e| e.is_rejection()));
    let arp = BuiltinId::Shaper(applause_plugin::ShaperId::Arpeggiator);
    s.edit(insert(1, FX, 9, arp));
    assert!(s.edit(over(FX, 2, false)).iter().all(|e| e.is_rejection()));
}

/// A room measured in a file is as long as it was, not a quarter.
#[test]
fn a_recording_of_its_own_is_played_at_its_own_speed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("late.wav");
    let mut echo = vec![0.0f32; 6_000];
    echo[4_800] = 0.9;
    applause_audio_file::write_stereo_f32(&path, &echo, &echo, 48_000).unwrap();
    let rung = |times: u8| {
        let mut s = song(BuiltinId::Convolution);
        s.edit(PluginCommand::SetPatch {
            track: TrackId(1),
            slot: FX,
            patch: Patch {
                params: vec![
                    (p::SPACE, f64::from(spaces::OWN)),
                    (p::MIX, 1.0),
                    (p::TRIM, 0.0),
                ],
                state: None,
                sounds: vec![AudioSource::File(path.clone())],
            },
        });
        s.edit(over(FX, times, false));
        assert!(s.troubles().is_empty());
        bounce(&mut s)
    };
    let (plain, fast) = (rung(1), rung(2));
    let loud = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>().sqrt();
    let off: Vec<f32> = plain.iter().zip(&fast).map(|(a, b)| a - b).collect();
    assert!(
        loud(&off) < 0.1 * loud(&plain),
        "{} of {}",
        loud(&off),
        loud(&plain)
    );
}
