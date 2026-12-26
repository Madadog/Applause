//! **A render waits for the convolution reverb**, which works its responses out
//! on a thread of its own: also in the middle of the song, where a lane turns
//! its decay. A render that did not would be another one each time.

use applause_session_shared as _;

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::effects::convolution::params::{param as p, Values};
use applause_session::effects::convolution::spaces;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const SLOT: PluginSlot = PluginSlot::Fx(0);
const REVERB: ProcessorId = ProcessorId(5);

/// A click every beat into a cathedral, whose decay goes up and down again in
/// steps if `turned`.
fn song(click: &std::path::Path, turned: bool) -> Session {
    let mut s = Session::new(Config::default());
    let beat = MusicalTime::BEAT;
    s.edit(TrackCommand::Add {
        id: T,
        kind: TrackKind::Audio,
        name: "clicks".into(),
    });
    for k in 0..6 {
        s.edit(ClipCommand::AddAudio {
            track: T,
            clip: ClipId(10 + k),
            source: AudioSource::File(click.into()),
            start: beat * k as i64,
            len: beat,
            offset_samples: 0,
        });
    }
    s.edit(PluginCommand::Insert {
        track: T,
        slot: SLOT,
        id: REVERB,
        plugin: PluginRef::Builtin(BuiltinId::Convolution),
    });
    let church = spaces::called("Church").unwrap().number;
    for (param, value) in [(p::SPACE, f64::from(church)), (p::MIX, 1.0)] {
        s.edit(PluginCommand::SetParam {
            track: T,
            slot: SLOT,
            param,
            value,
        });
    }
    if turned {
        let infos = Values::default().infos();
        let decay = infos.iter().find(|info| info.id == p::DECAY);
        s.edit(AutomationCommand::AddLane {
            track: T,
            lane: LaneId(3),
            target: AutomationTarget::PluginParam {
                processor: REVERB,
                param: p::DECAY,
            },
            default: 1.0,
            scale: decay.map(|info| info.scale()),
        });
        for (k, value) in [1.0, 0.3, 1.8, 0.5].into_iter().enumerate() {
            s.edit(AutomationCommand::SetPoint {
                track: T,
                lane: LaneId(3),
                at: beat * k as i64,
                value,
                interp: Interp::Hold,
                tension: 0.0,
            });
        }
    }
    s
}

#[test]
fn a_lane_on_what_takes_time_to_work_out_lands_where_it_did_before() {
    let folder = tempfile::tempdir().unwrap();
    let click = folder.path().join("click.wav");
    let mut x = vec![0.0f32; 24_000];
    x[..200].fill(0.5);
    applause_audio_file::write(&click, &x, 48_000).unwrap();
    let until = MusicalTime::BEAT * 8;
    let render = |turned| song(&click, turned).bounce(MusicalTime::ZERO, until);
    let (one, two, still) = (render(true), render(true), render(false));
    assert!(one.0.iter().any(|x| x.abs() > 1e-3), "it is heard");
    let first = (0..one.0.len()).find(|k| one.0[*k] != two.0[*k]);
    assert_eq!(first, None, "two renders are the same");
    let apart = (0..one.0.len()).find(|k| (one.0[*k] - still.0[*k]).abs() > 1e-4);
    let beat = Config::default().sample_rate as usize / 2;
    let apart = apart.expect("the lane does something");
    assert!((beat..beat + 4_800).contains(&apart), "from {apart} on");
}
