//! **A device that goes away in the middle of a take.** The soundcard here is
//! turned by hand, and stops being turned.

use applause_session_shared as _;

use std::time::Duration;

use applause_engine::Config;
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::{Player, Session, STALL};
use applause_time::MusicalTime;

const VOX: TrackId = TrackId(1);
const BLOCK: usize = 256;

fn cfg() -> Config {
    Config {
        max_in_channels: 1,
        ..Config::default()
    }
}

fn rig() -> (Session, Player, rtrb::Producer<f32>) {
    let mut s = Session::new(cfg());
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: VOX,
            kind: TrackKind::Audio,
            name: "vox".into(),
        }),
        TrackCommand::SetArm { id: VOX, arm: true }.into(),
    ]);
    s.set_inputs(vec![0]);
    let (player, input) = s.open_device_by_hand(cfg());
    (s, player, input)
}

fn run(s: &mut Session, player: &mut Player, input: &mut rtrb::Producer<f32>, blocks: usize) {
    for _ in 0..blocks {
        for _ in 0..BLOCK {
            let _ = input.push(0.25);
        }
        let mut out = [0.0f32; BLOCK * 2];
        player.play(&mut out, 2, 48_000.0);
        s.poll();
    }
}

#[test]
fn a_take_being_recorded_when_the_device_goes_is_kept() {
    let (mut s, mut player, mut input) = rig();
    s.device_mut().unwrap().watch();
    run(&mut s, &mut player, &mut input, 4);
    s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    s.transport(TransientCommand::SetRecording { recording: true });
    s.transport(TransientCommand::Play);
    // A second of singing.
    run(&mut s, &mut player, &mut input, 48_000 / BLOCK);
    assert_eq!(s.device_fault(), None, "it is running");
    assert!(s.document().track(VOX).unwrap().audio_clips.is_empty());

    // And the cable comes out: nobody asks for sound any more.
    std::thread::sleep(STALL + Duration::from_millis(100));
    let why = s.device_fault().expect("it stopped, and nobody noticed");
    s.lose_device(&why);

    assert!(s.device().is_none());
    assert!(!s.transient().playing && !s.transient().recording);
    let lost = s.lost().expect("what was open is remembered");
    assert!(lost.recording);
    assert_eq!(lost.name, "by hand");
    let clips = &s.document().track(VOX).unwrap().audio_clips;
    assert_eq!(clips.len(), 1, "the take went with the device");
    let beats = clips[0].len.beats();
    // A second at 120 is two beats; the last buffers were on their way.
    assert!((1.8..=2.1).contains(&beats), "{beats}");
    assert!(player.closed());
    assert_eq!(s.device_fault(), None, "and it is not lost twice");

    // Back again, and nothing is lost any more.
    let (mut player, mut input) = s.open_device_by_hand(cfg());
    assert!(s.lost().is_none());
    run(&mut s, &mut player, &mut input, 4);
    assert_eq!(s.document().track(VOX).unwrap().audio_clips.len(), 1);
}

#[test]
fn a_device_nobody_watches_or_that_never_ran_is_not_said_to_have_gone() {
    // Turned by hand and not watched: a test that stops stepping has not
    // unplugged anything.
    let (mut s, mut player, mut input) = rig();
    run(&mut s, &mut player, &mut input, 4);
    std::thread::sleep(STALL + Duration::from_millis(100));
    assert_eq!(s.device_fault(), None);

    // Watched, and never once asked for sound: a server with nothing to drive
    // it. There is nothing to go back to, so it is left open.
    let (mut s, _player, _input) = rig();
    s.device_mut().unwrap().watch();
    std::thread::sleep(STALL + Duration::from_millis(100));
    assert_eq!(s.device_fault(), None);

    // Stopped on purpose is not lost either.
    s.close_device();
    assert!(s.lost().is_none());
    s.lose_device("nothing is open");
    assert!(s.lost().is_none());
}
