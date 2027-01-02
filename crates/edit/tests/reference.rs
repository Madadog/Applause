//! **A finished song to compare this one with**: it is heard in place of the mix, as loud as
//! the mix is, and is in nothing that leaves the program.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::routing::RoutingCommand;
use applause_model::transport::TransientCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;
const SONG: TrackId = TrackId(900);
const LONG: MusicalTime = MusicalTime(MusicalTime::BEAT.0 * 8);

/// The song is the lower of the two, and ten times as loud.
const LOW: f32 = 440.0;
const HIGH: f32 = 1100.0;

fn tone(hz: f32, level: f32, seconds: usize) -> Vec<f32> {
    let at = |k: usize| (std::f64::consts::TAU * f64::from(hz) * k as f64 / f64::from(RATE)).sin();
    (0..seconds * RATE as usize).map(|k| at(k) as f32 * level).collect()
}

fn desk() -> (Session, Driver) {
    let mut s = Session::new(Config { sample_rate: RATE, ..Config::default() });
    s.adopt_take(41, vec![tone(LOW, 0.5, 4)]);
    s.edit(TrackCommand::Add { id: SONG, kind: TrackKind::Audio, name: "Song".into() });
    s.edit(ClipCommand::AddAudio {
        track: SONG,
        clip: ClipId(901),
        source: AudioSource::Take(41),
        start: MusicalTime::ZERO,
        len: LONG,
        offset_samples: 0,
    });
    (s, Driver::new())
}

fn run(s: &mut Session, d: &mut Driver, id: &str) -> String {
    let done = d.run(s, id, None).expect(id);
    assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
    done.status.unwrap_or_default()
}

/// One side, as 32-bit floats.
fn wav(sound: &[f32]) -> Vec<u8> {
    let (rate, size) = (RATE as u32, sound.len() as u32 * 4);
    let mut w = Vec::new();
    w.extend(b"RIFF");
    w.extend((36 + size).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    [3u16, 1].iter().for_each(|x| w.extend(x.to_le_bytes()));
    [rate, rate * 4].iter().for_each(|x| w.extend(x.to_le_bytes()));
    [4u16, 32].iter().for_each(|x| w.extend(x.to_le_bytes()));
    w.extend(b"data");
    w.extend(size.to_le_bytes());
    sound.iter().for_each(|x| w.extend(x.to_le_bytes()));
    w
}

/// A song of seven seconds, three longer than the one being made.
fn add(s: &mut Session, d: &mut Driver) -> TrackId {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("A Hit.wav");
    std::fs::write(&path, wav(&tone(HIGH, 0.05, 7))).unwrap();
    let path = Value::Text(path.to_string_lossy().into_owned());
    d.run(s, "reference.add", Some(path)).expect("it is added");
    let t = s.document().tracks.last().unwrap();
    assert!(t.reference && t.name == "A Hit" && t.audio_clips.len() == 1, "{t:?}");
    t.id
}

/// How much of each of the two there is in what is played in the next second.
fn playing(s: &mut Session) -> [f32; 2] {
    let (mut left, mut l, mut r) = (Vec::new(), [0.0; 512], [0.0; 512]);
    while left.len() < RATE as usize {
        s.render(&mut l, &mut r);
        left.extend(l);
    }
    s.poll();
    // What the switch itself does is over after a moment.
    let heard = &left[4800..];
    [LOW, HIGH].map(|hz| {
        let turn = |k: usize| std::f32::consts::TAU * (hz * k as f32 / RATE).fract();
        let (mut a, mut b) = (0.0, 0.0);
        for (k, x) in heard.iter().enumerate() {
            a += x * turn(k).sin();
            b += x * turn(k).cos();
        }
        a.hypot(b) * 2.0 / heard.len() as f32
    })
}

#[test]
fn it_is_heard_instead_of_the_song_and_as_loud() {
    let (mut s, mut d) = desk();
    let id = add(&mut s, &mut d);
    let gain = |s: &Session| s.document().track(id).unwrap().audio_clips[0].gain_db;
    assert_eq!(gain(&s), 0.0, "there was nothing yet to go by");
    assert!(d.run(&mut s, "reference.match", None).unwrap().status.unwrap_or_default().contains("Play some"), "nor when asked");

    s.transport(TransientCommand::Play);
    let [song, other] = playing(&mut s);
    assert!(song > 0.1 && other < song / 1000.0, "only the song: {song} and {other}");
    run(&mut s, &mut d, "reference.match");
    assert!((gain(&s) - 20.0).abs() < 1.5, "the two are ten times apart: {}", gain(&s));

    run(&mut s, &mut d, "reference.toggle");
    let [low, high] = playing(&mut s);
    assert!(low < high / 1000.0, "only the other: {low} and {high}");
    assert!((high / song).log10().abs() < 0.05, "as loud: {high} and {song}");
    // A solo is about the mix.
    s.edit(TrackCommand::SetSolo { id: SONG, solo: true });
    let [low, high] = playing(&mut s);
    assert!(low < high / 1000.0, "still the other: {low} and {high}");

    run(&mut s, &mut d, "reference.toggle");
    let [low, high] = playing(&mut s);
    assert!(high < low / 1000.0, "and back: {low} and {high}");
}

#[test]
fn it_is_in_nothing_that_is_exported() {
    let (mut s, mut d) = desk();
    let bus = TrackId(950);
    s.edit(TrackCommand::Add { id: bus, kind: TrackKind::Bus, name: "Echo".into() });
    let (end, alone) = (s.end(), s.bounce(MusicalTime::ZERO, LONG));
    let id = add(&mut s, &mut d);
    s.edit(RoutingCommand::AddSend { id, dest: bus, level_db: 0.0, pre: true });
    run(&mut s, &mut d, "reference.toggle");
    assert_eq!(s.end(), end, "the song is no longer for it");
    assert!(s.bounce(MusicalTime::ZERO, LONG) == alone, "nor is there any of it in the song");
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(s.export_stems(dir.path(), MusicalTime::ZERO, LONG).unwrap().len(), 2);

    // Put back into the song, it is a track like the others.
    let mut sel = Selection::new();
    sel.select_track(id);
    d.apply(&mut s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });
    run(&mut s, &mut d, "reference.track");
    assert!(s.end() > end && s.bounce(MusicalTime::ZERO, LONG) != alone);
    s.undo();
    assert!(s.document().track(id).unwrap().reference);
}

/// A song that comes as a folder of recordings: each is a track, and all begin together. It
/// is how an empty project is begun, too.
#[test]
fn recordings_are_imported_into_an_empty_project_a_track_to_each() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["Kick.wav", "Bass.wav"].map(|n| dir.path().join(n));
    for f in &files {
        std::fs::write(f, wav(&tone(HIGH, 0.05, 2))).unwrap();
    }
    let lines = |files: &[std::path::PathBuf]| {
        let all: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
        Some(Value::Text(all.join("\n")))
    };
    let (mut s, mut d) = (Session::new(Config { sample_rate: RATE, ..Config::default() }), Driver::new());
    let done = d.run(&mut s, "clip.import-wav", lines(&files)).unwrap();
    assert_eq!(done.status.as_deref(), Some("Imported 2 files"));
    let named = |s: &Session| s.document().tracks.iter().map(|t| (t.name.clone(), t.audio_clips.len())).collect::<Vec<_>>();
    assert_eq!(named(&s), [("Kick".into(), 1), ("Bass".into(), 1)]);
    assert!(s.document().tracks.iter().all(|t| t.audio_clips[0].start == MusicalTime::ZERO));

    // One goes on the selected track, where nothing is there yet.
    d.edit.selection.select_track(s.document().tracks[1].id);
    d.run(&mut s, "clip.import-wav", lines(&files[..1])).unwrap();
    assert_eq!(named(&s).len(), 3, "it would have been over the other");
    s.transport(TransientCommand::Locate { at: LONG });
    d.run(&mut s, "clip.import-wav", lines(&files[..1])).unwrap();
    assert_eq!(named(&s)[1], ("Bass".into(), 2));
}
