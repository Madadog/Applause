//! **A track that makes room for another**, heard: a held note under a drum kit is
//! turned down by the kick, and hardly by what else the kit plays.

use applause_edit_shared as _;

use applause_edit::ops::duck;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const KIT: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);
const BEAT: i64 = MusicalTime::BEAT.0;
const END: MusicalTime = MusicalTime(BEAT * 4);

fn song(bass: f32) -> Session {
    let mut s = Session::new(Config::default());
    let tone = |i: usize| (i as f32 / 48_000.0 * 110.0 * std::f32::consts::TAU).sin() * bass;
    s.adopt_take(1, vec![(0..96_000).map(tone).collect()]);
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add { id: KIT, kind: TrackKind::Midi, name: "Kit".into() }.into(),
        TrackCommand::Add { id: BASS, kind: TrackKind::Audio, name: "Bass".into() }.into(),
        PluginCommand::Insert {
            track: KIT,
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
        }
        .into(),
        ClipCommand::AddMidi { track: KIT, clip: ClipId(1), start: MusicalTime::ZERO, len: END }.into(),
        ClipCommand::AddAudio {
            track: BASS,
            clip: ClipId(2),
            source: AudioSource::Take(1),
            start: MusicalTime::ZERO,
            len: END,
            offset_samples: 0,
        }
        .into(),
    ];
    // Kick, snare, kick, hat.
    for (k, pitch) in [36, 38, 36, 42].into_iter().enumerate() {
        cmds.push(
            NoteCommand::Add {
                track: KIT,
                clip: ClipId(1),
                note: NoteId(k as u64 + 1),
                pitch,
                start: MusicalTime(BEAT * k as i64),
                len: MusicalTime(BEAT / 4),
                velocity: 0.9,
            }
            .into(),
        );
    }
    s.edit_all(cmds);
    s
}

/// How loud the bass is, in decibels, a twentieth of a second after each beat.
fn bass(ducked: bool) -> Vec<f32> {
    let bounce = |level: f32| {
        let mut s = song(level);
        if ducked {
            let mut ids = s.ids().clone();
            ids.observe(s.document());
            let cmds = duck::under(s.document(), &mut ids, BASS, KIT);
            s.edit_all(cmds);
            assert_eq!(duck::made(s.document().track(BASS).unwrap(), KIT), Some(0));
            assert!(duck::under(s.document(), &mut ids, BASS, KIT).is_empty(), "once is enough");
        }
        s.bounce(MusicalTime::ZERO, END).0
    };
    // The drums by themselves taken out again.
    let (with, without) = (bounce(0.3), bounce(0.0));
    let only: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a - b).collect();
    let after = (0..4).map(|k| k * 24_000 + 2_400);
    after
        .map(|at| {
            let some = &only[at..at + 2_400];
            10.0 * (some.iter().map(|x| x * x).sum::<f32>() / some.len() as f32).log10()
        })
        .collect()
}

#[test]
fn a_bass_under_a_kit_makes_room_for_its_kick_and_little_else() {
    let down: Vec<f32> = bass(true).iter().zip(bass(false)).map(|(is, was)| is - was).collect();
    assert!(down[0] < -8.0 && down[2] < -8.0, "under the kick: {down:?}");
    assert!(down[1] > -4.0 && down[3] > -1.0, "under the snare and the hat: {down:?}");
}
