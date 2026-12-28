//! **What a recording becomes over what is there**: a layer that sounds with
//! it, or what is there from now on. Takes, the third answer, are in
//! `session.rs`.
//!
//! A pass is told from another by what is sung in it: a level that never moves,
//! so what is heard at any moment is the sum of the passes that are playing.

use applause_session_shared as _;

use std::time::Duration;

use applause_engine::{Config, PanLaw};
use applause_midi::RawMidi;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::takes::TakeCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_model::{Command, Passes, PrefsCommand, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::Session;
use applause_time::MusicalTime;

const BLOCK: usize = 64;
const VOICE: TrackId = TrackId(1);
const KEYS: TrackId = TrackId(2);
const BEAT: MusicalTime = MusicalTime::BEAT;

/// Samples in a beat, at 120 to the minute and 48 kHz.
const SAMPLES: u64 = 24_000;

fn session(passes: Passes) -> Session {
    let mut s = Session::new(Config::default());
    let add = |id, kind, name: &str| TrackCommand::Add { id, kind, name: name.into() };
    s.edit_all([
        Command::from(add(VOICE, TrackKind::Audio, "Voice")),
        add(KEYS, TrackKind::Midi, "Keys").into(),
        PluginCommand::Insert {
            track: KEYS,
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into(),
        RoutingCommand::SetPanLaw { law: PanLaw::ZeroDb }.into(),
    ]);
    s.set_inputs(vec![0]);
    s.prefer(PrefsCommand::SetPasses { passes });
    s
}

fn arm(s: &mut Session, id: TrackId) {
    s.edit(TrackCommand::SetArm { id, arm: true });
}

/// A loop from the beginning for `beats`.
fn looped(s: &mut Session, beats: i64) {
    s.edit(TransportCommand::SetLoop { start: MusicalTime::ZERO, end: BEAT * beats });
}

/// Record from beat `from`, and have what is on its way to the engine arrive.
fn roll(s: &mut Session, from: i64) {
    s.transport(TransientCommand::Locate { at: BEAT * from });
    s.transport(TransientCommand::SetRecording { recording: true });
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    for _ in 0..8 {
        s.render(&mut l, &mut r);
    }
    s.transport(TransientCommand::Play);
}

/// Play on for `beats`, singing at `level`, and give back what is heard: where
/// in the song, and how loud. The clock runs as well as it has to for the
/// threads that help.
fn sing(s: &mut Session, beats: f64, level: f32) -> Vec<(u64, f32)> {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let input = vec![level; BLOCK];
    let mut heard = Vec::new();
    for _ in 0..(beats * SAMPLES as f64 / BLOCK as f64).round() as usize {
        let at = s.engine_playhead();
        s.write_input(&input, 1);
        s.render(&mut l, &mut r);
        s.poll();
        heard.push((at, l.iter().fold(0.0f32, |a, x| a.max(x.abs()))));
        std::thread::sleep(Duration::from_micros(500));
    }
    heard
}

/// Stop, and wait for what was recorded.
fn stop(s: &mut Session) {
    s.finish_recording();
    s.poll();
}

fn play(s: &mut Session, data: [u8; 3]) {
    s.write_midi(RawMidi { frame: 0, data, len: 3 });
}

/// Hold a key for so many beats, and let the song go on for so many more.
fn key(s: &mut Session, pitch: u8, held: f64, rest: f64) {
    play(s, [0x90, pitch, 100]);
    sing(s, held, 0.0);
    play(s, [0x80, pitch, 0]);
    sing(s, rest, 0.0);
}

/// The names of the tracks with sound on them, and how many clips.
fn voices(s: &Session) -> Vec<(String, usize)> {
    let tracks = s.document().tracks.iter().filter(|t| t.kind == TrackKind::Audio);
    tracks.map(|t| (t.name.clone(), t.audio_clips.len())).collect()
}

fn pitches(s: &Session) -> Vec<Vec<u8>> {
    let of = |c: &applause_model::clip::Clip| {
        let mut all: Vec<u8> = c.notes.iter().map(|n| n.pitch).collect();
        all.sort();
        all
    };
    s.document().track(KEYS).unwrap().clips.iter().map(of).collect()
}

/// A clip on the keys from beat `from` to beat `to`, with a note on each of its
/// beats.
fn written(s: &mut Session, id: u64, from: i64, to: i64, pitch: u8) {
    let (track, clip) = (KEYS, ClipId(id));
    let start = BEAT * from;
    s.edit_all([Command::from(ClipCommand::AddMidi { track, clip, start, len: BEAT * (to - from) })]);
    s.edit_all((0..to - from).map(|k| {
        Command::from(NoteCommand::Add {
            track,
            clip,
            note: NoteId(id * 100 + k as u64),
            pitch: pitch + k as u8,
            start: BEAT * k,
            len: BEAT / 2,
            velocity: 0.8,
        })
    }));
}

#[test]
fn a_chorale_sung_round_a_loop_is_a_track_for_each_part() {
    let mut s = session(Passes::Layers);
    arm(&mut s, VOICE);
    looped(&mut s, 1);
    roll(&mut s, 0);
    let one = sing(&mut s, 1.0, 0.1);
    let two = sing(&mut s, 1.0, 0.2);
    let three = sing(&mut s, 1.0, 0.4);
    // Hardly round again: where somebody reached for Stop.
    sing(&mut s, 0.2, 0.05);
    stop(&mut s);

    let names = voices(&s);
    let part = |n: &str| (n.to_string(), 1);
    assert_eq!(names[..3], [part("Voice"), part("Voice 2"), part("Voice 3")]);
    assert_eq!(names.len(), 3);
    let armed: Vec<_> = s.document().tracks.iter().filter(|t| t.arm).map(|t| t.id).collect();
    assert_eq!(armed, [VOICE]);

    // The parts before are heard under the next from its first beat to its last,
    // but for the few milliseconds they come and go in.
    let whole = |at: u64| at % SAMPLES >= 192 && at % SAMPLES + 256 <= SAMPLES;
    let near = |heard: &[(u64, f32)], level: f32| {
        let off = |(_, x): &&(u64, f32)| (x - level).abs() > 0.01;
        let off: Vec<_> = heard.iter().filter(|h| whole(h.0)).filter(off).collect();
        assert!(off.is_empty(), "{level} all the way: {off:?}");
    };
    near(&one, 0.0);
    near(&two, 0.1);
    near(&three, 0.3);

    // Each is one step to take back, track and all.
    s.undo();
    s.undo();
    assert_eq!(voices(&s), [part("Voice"), part("Voice 2")]);
    s.undo();
    assert_eq!(voices(&s), [part("Voice")]);
}

#[test]
fn a_layer_goes_where_there_is_room_for_it() {
    let mut s = session(Passes::Layers);
    arm(&mut s, VOICE);
    // Two parts of a verse, then two of a chorus: two tracks.
    for from in [0, 0, 4, 4] {
        roll(&mut s, from);
        sing(&mut s, 0.5, 0.1);
        stop(&mut s);
    }
    assert_eq!(voices(&s), [("Voice".to_string(), 2), ("Voice 2".to_string(), 2)]);
    // One that is armed itself is not one to put another's layer on.
    let two = s.document().tracks[1].id;
    arm(&mut s, two);
    s.edit(TrackCommand::SetArm { id: VOICE, arm: false });
    roll(&mut s, 0);
    sing(&mut s, 0.5, 0.1);
    stop(&mut s);
    assert_eq!(s.document().tracks[2].name, "Voice 2 (2)");
}

#[test]
fn a_layer_sounds_as_the_track_it_is_beside() {
    let mut s = session(Passes::Layers);
    arm(&mut s, VOICE);
    s.edit(TrackCommand::SetGain { id: VOICE, db: -6.0 });
    s.edit(PluginCommand::Insert {
        track: VOICE,
        slot: PluginSlot::Fx(0),
        id: ProcessorId(9),
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    for _ in 0..2 {
        roll(&mut s, 0);
        sing(&mut s, 0.5, 0.1);
        stop(&mut s);
    }
    let layer = &s.document().tracks[1];
    assert_eq!((layer.name.as_str(), layer.gain_db, layer.fx.len()), ("Voice 2", -6.0, 1));
    assert_ne!(layer.fx[0].id, ProcessorId(9));
}

#[test]
fn notes_played_round_a_loop_build_up_in_one_clip() {
    let mut s = session(Passes::Layers);
    arm(&mut s, KEYS);
    looped(&mut s, 1);
    roll(&mut s, 0);
    key(&mut s, 60, 0.5, 0.5);
    // Nothing is held down, and the note of the last time round is heard, from
    // where it begins.
    let heard = sing(&mut s, 0.25, 0.0);
    assert!(heard[4].1 > 0.001, "{:?}", &heard[..8]);
    key(&mut s, 64, 0.5, 0.25);
    key(&mut s, 67, 0.5, 0.5);
    sing(&mut s, 0.1, 0.0);
    stop(&mut s);
    assert_eq!(pitches(&s), [vec![60, 64, 67]]);
    assert!(s.document().track(KEYS).unwrap().midi_takes.is_empty());
    s.undo();
    assert_eq!(pitches(&s), [vec![60, 64]]);
    s.undo();
    s.undo();
    assert!(pitches(&s).is_empty());
}

#[test]
fn notes_played_over_a_clip_go_into_it() {
    let mut s = session(Passes::Layers);
    arm(&mut s, KEYS);
    written(&mut s, 50, 0, 4, 40);
    roll(&mut s, 2);
    key(&mut s, 60, 0.5, 0.5);
    // Past the end of it, which makes it longer.
    sing(&mut s, 1.5, 0.0);
    key(&mut s, 62, 0.25, 0.1);
    stop(&mut s);
    assert_eq!(pitches(&s), [vec![40, 41, 42, 43, 60, 62]]);
    let clip = &s.document().track(KEYS).unwrap().clips[0];
    assert_eq!((clip.id, clip.len), (ClipId(50), BEAT * 8));
    s.undo();
    assert_eq!(pitches(&s), [vec![40, 41, 42, 43]]);
    assert_eq!(s.document().track(KEYS).unwrap().clips[0].len, BEAT * 4);
}

#[test]
fn notes_can_take_the_place_of_those_they_are_played_over() {
    let mut s = session(Passes::Replace);
    arm(&mut s, KEYS);
    written(&mut s, 50, 0, 4, 40);
    // From the beginning, and nothing played until the third beat.
    roll(&mut s, 0);
    sing(&mut s, 2.0, 0.0);
    key(&mut s, 60, 0.5, 1.0);
    stop(&mut s);
    assert_eq!(pitches(&s), [vec![40, 41, 43, 60]]);
}

#[test]
fn sound_can_take_the_place_of_what_it_is_sung_over() {
    let mut s = session(Passes::Replace);
    arm(&mut s, VOICE);
    roll(&mut s, 0);
    sing(&mut s, 2.0, 0.1);
    stop(&mut s);
    roll(&mut s, 1);
    sing(&mut s, 0.5, 0.4);
    stop(&mut s);
    let voice = s.document().track(VOICE).unwrap();
    assert_eq!((voice.audio_clips.len(), voice.takes.len()), (3, 0));
    assert_eq!(voices(&s).len(), 1);
}

/// The last pass round a loop, given up soon after it began, is not what the
/// loop is meant to begin with from then on.
#[test]
fn a_pass_broken_off_is_kept_and_not_heard() {
    let mut s = session(Passes::Takes);
    arm(&mut s, VOICE);
    looped(&mut s, 1);
    roll(&mut s, 0);
    sing(&mut s, 1.0, 0.1);
    sing(&mut s, 1.0, 0.2);
    sing(&mut s, 0.25, 0.4);
    stop(&mut s);
    s.transport(TransientCommand::SetRecording { recording: false });
    assert_eq!(s.document().track(VOICE).unwrap().takes.iter().filter(|c| c.start == MusicalTime::ZERO).count(), 2);
    s.transport(TransientCommand::Locate { at: MusicalTime::ZERO });
    s.transport(TransientCommand::Play);
    let heard = sing(&mut s, 0.9, 0.0);
    assert!(heard[8..].iter().all(|(_, x)| (x - 0.2).abs() < 0.01), "{heard:?}");

    // By itself, a short one is what was wanted.
    s.transport(TransientCommand::Stop);
    roll(&mut s, 0);
    sing(&mut s, 0.25, 0.3);
    stop(&mut s);
    s.transport(TransientCommand::SetRecording { recording: false });
    s.transport(TransientCommand::Locate { at: MusicalTime::ZERO });
    s.transport(TransientCommand::Play);
    let heard = sing(&mut s, 0.2, 0.0);
    assert!((heard[20].1 - 0.3).abs() < 0.01, "{heard:?}");
}

/// The notes of every pass, and where in it they begin in hundredths of a beat.
fn struck(s: &Session) -> Vec<Vec<(u8, i64)>> {
    let keys = s.document().track(KEYS).unwrap();
    let mut passes: Vec<_> = keys.clips.iter().chain(&keys.midi_takes).collect();
    passes.sort_by_key(|c| c.id);
    let of = |c: &applause_model::clip::Clip| {
        let of = |n: &applause_model::note::Note| (n.pitch, n.start.0 * 100 / BEAT.0);
        c.notes.iter().map(of).collect()
    };
    passes.into_iter().map(of).collect()
}

/// Nobody comes in to the sample. What is struck a little before the count is
/// over, or before the loop comes round, is meant for what follows.
#[test]
fn a_first_note_a_little_early_is_on_the_first_beat() {
    let mut s = session(Passes::Takes);
    arm(&mut s, KEYS);
    s.prefer(PrefsCommand::SetCountIn { bars: 1 });
    looped(&mut s, 2);
    roll(&mut s, 0);
    sing(&mut s, 3.94, 0.0);
    key(&mut s, 60, 0.5, 1.46);
    // A last note, over before the end, and the first of the next time round.
    key(&mut s, 62, 0.02, 0.02);
    key(&mut s, 64, 0.5, 1.6);
    stop(&mut s);
    assert_eq!(struck(&s), [vec![(60, 0), (62, 190)], vec![(64, 0)]]);
}

/// Put on the grid as they are recorded, notes are as long as they were. One
/// struck just before the loop comes round and let go again was meant for its
/// beginning, and is put there.
#[test]
fn notes_are_put_on_the_grid_as_they_are_recorded() {
    let mut s = session(Passes::Takes);
    arm(&mut s, KEYS);
    s.prefer(PrefsCommand::SetQuantizeRecorded { on: true });
    s.prefer(PrefsCommand::SetQuantize { grid: MusicalTime::BEAT / 2 });
    looped(&mut s, 2);
    roll(&mut s, 0);
    sing(&mut s, 0.42, 0.0);
    key(&mut s, 60, 0.2, 0.5);
    key(&mut s, 62, 0.3, 0.52);
    key(&mut s, 64, 0.03, 0.1);
    stop(&mut s);
    assert_eq!(struck(&s), [vec![(64, 0), (60, 50), (62, 100)]]);
    let keys = s.document().track(KEYS).unwrap();
    let long: Vec<_> = keys.clips[0].notes.iter().map(|n| n.len.beats()).collect();
    assert!((long[1] - 0.2).abs() < 0.01 && (long[2] - 0.3).abs() < 0.01, "{long:?}");
}

/// The song from the beginning for `beats`, sample by sample.
fn listen(s: &mut Session, beats: f64) -> Vec<f32> {
    s.transport(TransientCommand::SetRecording { recording: false });
    s.edit(TrackCommand::SetArm { id: VOICE, arm: false });
    s.transport(TransientCommand::Locate { at: MusicalTime::ZERO });
    s.transport(TransientCommand::Play);
    let mut heard = Vec::new();
    while heard.len() < (beats * SAMPLES as f64) as usize {
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        s.render(&mut l, &mut r);
        heard.extend(l);
    }
    s.transport(TransientCommand::Stop);
    heard
}

/// A bar punched into a held note begins and ends in the middle of it, and no
/// sample is far from the one before. The old one chosen again goes on from what
/// is either side of it as if it had never been cut.
#[test]
fn where_a_punch_cuts_a_sound_it_does_not_click() {
    let mut s = session(Passes::Takes);
    arm(&mut s, VOICE);
    roll(&mut s, 0);
    sing(&mut s, 2.0, 0.5);
    stop(&mut s);
    s.set_punch(Some((BEAT / 2, BEAT)));
    roll(&mut s, 0);
    sing(&mut s, 1.5, 0.2);
    stop(&mut s);
    let heard = listen(&mut s, 1.9);
    let step = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.01, "a jump of {step}");
    let at = |beat: f64| heard[(beat * SAMPLES as f64) as usize];
    assert_eq!([at(0.25), at(0.75), at(1.25)].map(|x| (x * 10.0).round()), [5.0, 2.0, 5.0]);

    let old = &s.document().track(VOICE).unwrap().takes[0];
    let (comp, take) = (old.comp.unwrap(), old.id);
    s.edit(TakeCommand::Select { track: VOICE, comp, take });
    let heard = listen(&mut s, 1.9);
    let least = heard[1_000..].iter().fold(1.0f32, |a, x| a.min(*x));
    assert!(least > 0.499, "down to {least} where it is joined again");
}
