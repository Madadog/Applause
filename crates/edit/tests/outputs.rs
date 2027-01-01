//! **A mix for headphones**: it comes out of other outputs of the sound card, what is done at
//! the faders does not change it, and it is in nothing that leaves the program.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::Driver;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::prefs::PrefsCommand;
use applause_model::routing::RoutingCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Config, Player, Session};
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;
const SONG: TrackId = TrackId(900);
const LONG: MusicalTime = MusicalTime(MusicalTime::BEAT.0 * 8);
/// The made-up card has this many outputs.
const WIDE: usize = 4;

fn desk() -> (Session, Driver, Player) {
    let cfg = Config { sample_rate: RATE, ..Config::default() };
    let mut s = Session::new(cfg);
    let tone: Vec<f32> = (0..4 * RATE as usize).map(|k| (k as f32 * 0.06).sin() * 0.5).collect();
    s.adopt_take(41, vec![tone]);
    s.edit(TrackCommand::Add { id: SONG, kind: TrackKind::Audio, name: "Song".into() });
    s.edit(ClipCommand::AddAudio {
        track: SONG,
        clip: ClipId(901),
        source: AudioSource::Take(41),
        start: MusicalTime::ZERO,
        len: LONG,
        offset_samples: 0,
    });
    let doc = s.document().clone();
    s.ids().observe(&doc);
    let player = s.open_device_by_hand(cfg).0;
    (s, Driver::new(), player)
}

fn run(s: &mut Session, d: &mut Driver, id: &str, value: Option<Value>) {
    let done = d.run(s, id, value).expect(id);
    assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
}

/// The loudest that comes out of each output in the next half second, after what
/// changed has settled.
fn playing(s: &mut Session, player: &mut Player) -> [f32; WIDE] {
    let (mut peaks, mut out) = ([0.0f32; WIDE], [0.0f32; 512 * WIDE]);
    for block in 0..60 {
        player.play(&mut out, WIDE, RATE);
        s.poll();
        for (k, x) in out.iter().enumerate().filter(|_| block >= 10) {
            peaks[k % WIDE] = peaks[k % WIDE].max(x.abs());
        }
    }
    peaks
}

fn phones(s: &Session) -> TrackId {
    let mut those = s.document().tracks.iter().filter(|t| t.outputs == Some(1));
    those.next().expect("there is a mix for headphones").id
}

#[test]
fn it_is_heard_on_other_outputs_whatever_the_faders_do() {
    let (mut s, mut d, mut player) = desk();
    s.edit(TrackCommand::SetGain { id: SONG, db: -6.0 });
    s.transport(TransientCommand::Play);
    let [main, _, third, fourth] = playing(&mut s, &mut player);
    assert!(main > 0.1 && third == 0.0 && fourth == 0.0, "{main} {third} {fourth}");

    run(&mut s, &mut d, "outputs.add-headphones", None);
    let first = playing(&mut s, &mut player);
    assert!((first[0] - main).abs() < 0.01, "the song is as it was: {first:?} and {main}");
    assert!((first[2] - main).abs() < 0.01 && first[3] > 0.1, "and in the headphones: {first:?}");

    s.edit(TrackCommand::SetGain { id: SONG, db: -60.0 });
    let faded = playing(&mut s, &mut player);
    assert!(faded[0] < 0.01 && (faded[2] - first[2]).abs() < 0.01, "{faded:?}");

    // Louder for the singer alone, and then as it is at the desk again.
    s.edit(TrackCommand::SetGain { id: SONG, db: -6.0 });
    let dest = phones(&s);
    s.edit(RoutingCommand::SetSendLevel { id: SONG, dest, level_db: 0.0 });
    let loud = playing(&mut s, &mut player);
    assert!(loud[2] > first[2] * 1.8 && (loud[0] - main).abs() < 0.01, "{loud:?}");
    run(&mut s, &mut d, "outputs.as-the-song", None);
    assert!((playing(&mut s, &mut player)[2] - first[2]).abs() < 0.01);
}

#[test]
fn the_click_can_be_in_the_headphones_alone() {
    let (mut s, mut d, mut player) = desk();
    run(&mut s, &mut d, "outputs.add-headphones", None);
    s.edit(TrackCommand::SetMute { id: SONG, mute: true });
    s.prefer(PrefsCommand::SetMetronome { on: true });
    s.transport(TransientCommand::Play);
    let both = playing(&mut s, &mut player);
    assert!(both.iter().all(|x| *x > 0.05), "it is in both: {both:?}");
    run(&mut s, &mut d, "outputs.click", None);
    // The next beat is further off than `playing` listens for.
    playing(&mut s, &mut player);
    let [left, right, third, fourth] = playing(&mut s, &mut player);
    assert!(left == 0.0 && right == 0.0, "not in the speakers: {left} {right}");
    assert!(third > 0.05 && fourth > 0.05, "{third} {fourth}");
}

#[test]
fn it_is_in_nothing_that_is_exported() {
    let (mut s, mut d, _player) = desk();
    let (end, alone) = (s.end(), s.bounce(MusicalTime::ZERO, LONG));
    run(&mut s, &mut d, "outputs.add-headphones", None);
    assert_eq!(s.end(), end);
    assert!(s.bounce(MusicalTime::ZERO, LONG) == alone, "the song is the same");
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(s.export_stems(dir.path(), MusicalTime::ZERO, LONG).unwrap().len(), 1);

    // Its outputs are changed by number, and 1 is the song.
    run(&mut s, &mut d, "outputs.set", Some(Value::Number(5.0)));
    assert!(s.document().tracks.iter().any(|t| t.outputs == Some(2)));
    run(&mut s, &mut d, "outputs.set", Some(Value::Number(1.0)));
    assert!(s.document().tracks.iter().all(|t| t.in_song()));
    assert!(s.bounce(MusicalTime::ZERO, LONG) != alone, "a bus like any other");
}
