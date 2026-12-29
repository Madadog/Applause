//! **Gluing in a song that is played at another rate than it was made at**: its
//! clips begin where they did in their recordings.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::Session;
use applause_time::MusicalTime;

const VOX: TrackId = TrackId(1);
const BEAT: MusicalTime = MusicalTime(applause_time::PPQN);

#[test]
fn a_clip_glued_at_another_rate_sounds_as_it_did() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("rising.wav");
    // Louder and louder, so that how loud it is says where in it one is.
    let rising = (0..3 * 44_100).map(|i| {
        let t = i as f32 / 44_100.0;
        (t * 220.0 * std::f32::consts::TAU).sin() * t / 4.0
    });
    applause_audio_file::write(&path, &rising.collect::<Vec<_>>(), 44_100).expect("write");
    let mut s = Session::new(Config {
        sample_rate: 44_100.0,
        ..Config::default()
    });
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: VOX,
            kind: TrackKind::Audio,
            name: "Vox".into(),
        }),
        ClipCommand::AddAudio {
            track: VOX,
            clip: ClipId(10),
            source: AudioSource::File(path),
            start: BEAT,
            len: BEAT,
            offset_samples: 2 * 44_100,
        }
        .into(),
    ]);
    s.set_sample_rate(48_000);
    let was = s.bounce(BEAT, BEAT + BEAT).0;
    assert!(was.iter().any(|x| x.abs() > 0.2), "it is heard");
    let glued = s.glued(VOX, &[ClipId(10)], ClipId(11)).expect("it can be");
    s.edit_all(glued);
    let is = s.bounce(BEAT, BEAT + BEAT).0;
    let furthest = was.iter().zip(&is).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(furthest < 1e-3, "{furthest}");
}
