//! **The song in another key**: what goes along, what stays, and a part of it alone.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::{Driver, Selection};
use applause_edit::action::{Edit, Outcome};
use applause_model::clip::{AudioSource, ClipCommand, StretchAlgo};
use applause_model::document::Command;
use applause_model::harmony::HarmonyCommand;
use applause_model::ids::{ClipId, LinkId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_music::theory::Chord;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;
const KEYS: TrackId = TrackId(1);
const DRUMS: TrackId = TrackId(2);
const SUNG: TrackId = TrackId(3);

fn bar(n: i64) -> MusicalTime {
    MusicalTime::from_beats((n - 1) as f64 * 4.0)
}

/// C, F, G and C again, as sines with a few parts to them.
fn tune() -> Vec<f32> {
    let hz = |key: f32| 440.0 * 2f32.powf((key - 69.0) / 12.0);
    let notes = [60.0, 64.0, 67.0, 65.0, 69.0, 72.0, 67.0, 71.0, 62.0, 60.0, 64.0, 60.0];
    let one = (RATE * 0.6) as usize;
    let wave = |f: f32, k: usize| {
        let at = |n: f32| (std::f32::consts::TAU * (f * n * k as f32 / RATE).fract()).sin() / n;
        (at(1.0) + at(2.0) + at(3.0)) * 0.2
    };
    notes.iter().flat_map(|n| (0..one).map(move |k| wave(hz(*n), k))).collect()
}

/// Bursts of noise that die away.
fn drums() -> Vec<f32> {
    let mut x = 7u32;
    let mut noise = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / 8_388_608.0 - 1.0
    };
    let beat = (RATE * 0.5) as usize;
    (0..beat * 16).map(|k| noise() * (-((k % beat) as f32) / 2_000.0).exp()).collect()
}

/// Two bars of a chord, linked to the same two bars later; a kit; a tune and some drums
/// that were recorded.
fn song() -> (Session, Driver) {
    let mut s = Session::new(Config { sample_rate: RATE, ..Config::default() });
    s.adopt_take(41, vec![tune()]);
    s.adopt_take(42, vec![drums()]);
    let track = |id, kind, name: &str| Command::from(TrackCommand::Add { id, kind, name: name.into() });
    let midi = |track, clip, at| Command::from(ClipCommand::AddMidi { track, clip: ClipId(clip), start: bar(at), len: bar(3) });
    let audio = |take, clip| {
        let (clip, source) = (ClipId(clip), AudioSource::Take(take));
        Command::from(ClipCommand::AddAudio { track: SUNG, clip, source, start: bar(1), len: bar(5), offset_samples: 0 })
    };
    let link = |clip| Command::from(ClipCommand::SetLink { track: KEYS, clip: ClipId(clip), link: Some(LinkId(5)) });
    let note = |track, clip, n, pitch, at| {
        let (clip, note) = (ClipId(clip), NoteId(n));
        Command::from(NoteCommand::Add { track, clip, note, pitch, start: bar(at), len: bar(2), velocity: 0.8 })
    };
    let kit = PluginCommand::Insert {
        track: DRUMS,
        slot: PluginSlot::Instrument,
        id: ProcessorId(77),
        plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
    };
    s.edit_all([
        track(KEYS, TrackKind::Midi, "Keys"),
        track(DRUMS, TrackKind::Midi, "Beat"),
        track(SUNG, TrackKind::Audio, "Sung"),
        kit.into(),
        midi(KEYS, 10, 1),
        midi(KEYS, 11, 3),
        midi(DRUMS, 12, 1),
        note(KEYS, 10, 100, 60, 1),
        note(KEYS, 10, 101, 64, 1),
        note(KEYS, 10, 102, 67, 2),
        note(KEYS, 11, 103, 60, 1),
        note(KEYS, 11, 104, 64, 1),
        note(KEYS, 11, 105, 67, 2),
        note(DRUMS, 12, 106, 36, 1),
        link(10),
        link(11),
        audio(41, 20),
        audio(42, 21),
        HarmonyCommand::PinChord { at: bar(1), len: bar(5), chord: Chord::parse("C/E") }.into(),
    ]);
    (s, Driver::new())
}

fn change(s: &mut Session, d: &mut Driver, to: &str) -> String {
    let done = d.run(s, "harmony.change-key", Some(Value::Text(to.into()))).expect("it is there");
    assert!(done.rejected().is_empty(), "{:?}", done.rejected());
    done.status.unwrap_or_default()
}

fn pitches(s: &Session, track: TrackId) -> Vec<Vec<u8>> {
    let clips = s.document().track(track).unwrap().clips.iter();
    clips.map(|c| c.notes.iter().map(|n| n.pitch).collect()).collect()
}

fn recorded(s: &Session) -> Vec<(i64, AudioSource, f64, StretchAlgo)> {
    let t = s.document().track(SUNG).unwrap();
    let mut all: Vec<_> =
        t.audio_clips.iter().map(|c| (c.start.0, c.source.clone(), c.pitch_semitones, c.algo)).collect();
    all.sort_by_key(|c| (c.0, format!("{:?}", c.1)));
    all
}

fn chords(s: &Session) -> Vec<String> {
    s.document().harmony.chords.iter().map(|p| p.chord.unwrap().name(None)).collect()
}

#[test]
fn what_has_a_pitch_goes_along_and_the_drums_stay() {
    let (mut s, mut d) = song();
    let was = s.document().clone();
    let said = change(&mut s, &mut d, "D");
    assert!(said.starts_with("2 semitones up, from C major to D major: the whole song. Left as recorded"), "{said}");
    assert_eq!(pitches(&s, KEYS), [[62, 66, 69], [62, 66, 69]]);
    assert_eq!(pitches(&s, DRUMS), [[36]]);
    assert_eq!(chords(&s), ["D/F#"]);
    let heard: Vec<f64> = recorded(&s).iter().map(|c| c.2).collect();
    assert_eq!(heard, [2.0, 0.0]);
    // As long as it was, which a tape would not be.
    let sung = &s.document().track(SUNG).unwrap().audio_clips;
    assert!(sung.iter().all(|c| (c.read_rate() - 1.0).abs() < 1e-9));
    assert!(s.document().linked(ClipId(10)).len() == 2, "they have the same notes still");
    s.undo();
    assert_eq!(*s.document(), was, "all of it is one step");

    // A way down that is shorter is the way taken.
    assert!(change(&mut s, &mut d, "A major").starts_with("3 semitones down"));
    assert!(change(&mut s, &mut d, "-2").starts_with("2 semitones down"));
    assert_eq!(pitches(&s, KEYS)[0], [55, 59, 62]);
}

#[test]
fn a_part_of_the_song_goes_up_by_itself() {
    let (mut s, mut d) = song();
    let was = s.document().clone();
    let mut part = Selection::new();
    part.set_span(Some((bar(3), bar(5))));
    d.apply(&mut s, Outcome::edit(Edit::Selection(part)));
    let said = change(&mut s, &mut d, "1");
    assert!(said.starts_with("1 semitone up, from C major to Db major: bar 3 to bar 5"), "{said}");
    assert_eq!(pitches(&s, KEYS), [[60, 64, 67], [61, 65, 68]]);
    assert!(s.document().linked(ClipId(10)).is_empty());
    assert_eq!(chords(&s), ["C/E", "C#/E#"]);
    // The recordings are cut where it begins, and the sung one is higher from there.
    let heard: Vec<(i64, f64)> = recorded(&s).iter().map(|c| (c.0, c.2)).collect();
    let [one, three] = [bar(1).0, bar(3).0];
    assert_eq!(heard, [(one, 0.0), (one, 0.0), (three, 1.0), (three, 0.0)]);
    s.undo();
    assert_eq!(*s.document(), was);
}

#[test]
fn somebody_who_says_so_has_a_recording_go_along_or_stay() {
    use applause_model::harmony::Use;
    for (usage, both) in [(Use::Always, 2.0), (Use::Never, 0.0)] {
        let (mut s, mut d) = song();
        s.edit(TrackCommand::SetHarmonyUse { id: SUNG, usage });
        change(&mut s, &mut d, "2");
        assert!(recorded(&s).iter().all(|c| c.2 == both));
    }
}

#[test]
fn a_plugin_that_was_told_the_key_is_told_the_new_one() {
    let (mut s, mut d) = song();
    s.edit_all([
        PluginCommand::Insert { track: SUNG, slot: PluginSlot::Fx(0), id: ProcessorId(78), plugin: PluginRef::Builtin(BuiltinId::VocalTune) }.into(),
        // In C, and the D passed over.
        PluginCommand::SetParam { track: SUNG, slot: PluginSlot::Fx(0), param: 32, value: 2.0 }.into(),
    ]);
    change(&mut s, &mut d, "3");
    let set = &s.document().track(SUNG).unwrap().fx[0].params;
    let of = |id| set.iter().find(|p| p.0 == id).map(|p| p.1);
    assert_eq!((of(20), of(32), of(35)), (Some(3.0), Some(0.0), Some(2.0)));
}

#[test]
fn what_cannot_be_is_said() {
    let (mut s, mut d) = song();
    for (typed, why) in [("C", "the key it is in"), ("0", "the key it is in"), ("40", "octave"), ("H", "neither a key")] {
        let done = d.run(&mut s, "harmony.change-key", Some(Value::Text(typed.into()))).unwrap();
        let said = format!("{:?} {:?}", done.status, done.rejected());
        assert!(said.contains(why), "{typed}: {said}");
    }
}
