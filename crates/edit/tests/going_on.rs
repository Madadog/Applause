//! **Another section when this one ends**: asked for while the song plays, and
//! done on the sample it was to be done at.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::Driver;
use applause_model::ids::{ClipId, MarkerId, TrackId};
use applause_model::clip::ClipCommand;
use applause_model::marker::MarkerCommand;
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::{TransientCommand, TransportCommand};
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

/// A beat at 120 to the minute.
const BEAT: u64 = 24_000;

fn beats(n: i64) -> MusicalTime {
    MusicalTime::BEAT * n
}

/// Verse for two bars, Chorus for two, Outro for one.
fn song() -> (Session, Driver) {
    let mut s = Session::new(Config { sample_rate: 48_000.0, ..Config::default() });
    let mut all: Vec<Command> = vec![
        TrackCommand::Add { id: TrackId(1), kind: TrackKind::Midi, name: "Keys".into() }.into(),
        ClipCommand::AddMidi { track: TrackId(1), clip: ClipId(2), start: MusicalTime::ZERO, len: beats(20) }.into(),
    ];
    for (id, name, at) in [(1, "Verse", 0), (2, "Chorus", 8), (3, "Outro", 16)] {
        all.push(MarkerCommand::Add { id: MarkerId(id), at: beats(at), name: name.into() }.into());
    }
    s.edit_all(all);
    (s, Driver::default())
}

/// Play so many samples, in blocks that fit no beat.
fn play(s: &mut Session, mut n: u64) {
    while n > 0 {
        let len = n.min(700) as usize;
        let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
        s.render(&mut l, &mut r);
        n -= len as u64;
    }
    s.poll();
}

fn act(s: &mut Session, d: &mut Driver, id: &str) -> String {
    d.run(s, id, None).expect("registered").status.unwrap_or_default()
}

#[test]
fn another_section_begins_when_the_one_that_plays_ends() {
    let (mut s, mut d) = song();
    s.transport(TransientCommand::Play);
    play(&mut s, BEAT * 3);
    assert_eq!(act(&mut s, &mut d, "section.go-next"), "Chorus when Verse ends");
    assert_eq!(act(&mut s, &mut d, "section.go-next"), "Outro when Verse ends", "twice is the one after");
    play(&mut s, BEAT * 5 - 1);
    assert_eq!(s.engine_playhead(), BEAT * 8 - 1);
    assert!(s.going().is_some());
    play(&mut s, 101);
    assert_eq!(s.engine_playhead(), BEAT * 16 + 100, "on the sample");
    assert_eq!(s.going(), None, "and only once");
    // Back, at the next bar.
    act(&mut s, &mut d, "section.leave-at-bar");
    let to = d.run(&mut s, "section.go-to", Some(Value::Number(1.0))).unwrap();
    assert_eq!(to.status.as_deref(), Some("Verse when Outro ends"), "its end is the next bar");
    play(&mut s, BEAT * 4);
    assert_eq!(s.engine_playhead(), 100);
    act(&mut s, &mut d, "section.go-next");
    play(&mut s, BEAT * 4);
    assert_eq!(s.engine_playhead(), BEAT * 8 + 100, "a bar early");
}

#[test]
fn a_section_goes_round_until_it_is_told_to_go_on_and_the_song_can_stop_after_one() {
    let (mut s, mut d) = song();
    act(&mut s, &mut d, "section.stay");
    assert_eq!(s.going(), None, "nothing plays");
    s.transport(TransientCommand::Play);
    play(&mut s, BEAT);
    act(&mut s, &mut d, "section.stay");
    play(&mut s, BEAT * 8 * 3);
    assert_eq!(s.engine_playhead(), BEAT, "three times round");
    act(&mut s, &mut d, "section.go-next");
    play(&mut s, BEAT * 8);
    assert_eq!(s.engine_playhead(), BEAT * 9);
    play(&mut s, BEAT * 8);
    assert_eq!(s.engine_playhead(), BEAT * 17, "and it does not stay in the next");

    s.transport(TransientCommand::Locate { at: beats(1) });
    s.transport(TransientCommand::SetRecording { recording: true });
    act(&mut s, &mut d, "section.stop-after");
    play(&mut s, BEAT * 10);
    assert!(!s.transient().playing && !s.transient().recording);
    assert_eq!((s.transient().playhead, s.engine_playhead()), (beats(8), BEAT * 8), "ready for the next");
    assert_eq!(act(&mut s, &mut d, "section.go-previous"), "Verse");
    assert_eq!(s.transient().playhead, MusicalTime::ZERO, "stopped, it goes there at once");
}

#[test]
fn a_change_of_the_song_moves_it_and_the_transport_ends_it() {
    let (mut s, mut d) = song();
    s.transport(TransientCommand::Play);
    play(&mut s, BEAT * 2);
    act(&mut s, &mut d, "section.stay");
    s.edit_all([TempoCommand::Set { bpm: 60.0 }.into()]);
    play(&mut s, 700);
    let here = s.engine_playhead();
    play(&mut s, BEAT * 2 * 8);
    assert_eq!(s.engine_playhead(), here, "once round at half the tempo");
    s.transport(TransientCommand::Locate { at: beats(9) });
    assert_eq!(s.going(), None);
    // The loop of the song ends before the section does.
    s.edit_all([TransportCommand::SetLoop { start: beats(8), end: beats(12) }.into()]);
    act(&mut s, &mut d, "section.go-next");
    play(&mut s, BEAT * 2 * 4);
    assert_eq!(s.transient().playhead, beats(17));
}
