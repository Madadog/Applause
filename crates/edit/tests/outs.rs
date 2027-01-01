//! **The drums of a kit, and the pads of a sampler, on tracks of their own.**

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::{Driver, Selection};
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{OutOf, Route, RoutingCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::drums::param;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const KIT: TrackId = TrackId(900);
const BEAT: MusicalTime = MusicalTime::BEAT;

/// A kit that plays a bass drum, a snare and two hats, and a track below it.
fn kit() -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    let add = |id, name: &str| TrackCommand::Add { id, kind: TrackKind::Midi, name: name.into() };
    s.edit(add(KIT, "Drums"));
    s.edit(add(TrackId(901), "Bass"));
    s.edit(PluginCommand::Insert {
        track: KIT,
        slot: PluginSlot::Instrument,
        id: ProcessorId(50),
        plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
    });
    let clip = ClipId(7);
    s.edit(ClipCommand::AddMidi { track: KIT, clip, start: MusicalTime::ZERO, len: BEAT * 4 });
    for (k, pitch) in [36u8, 42, 38, 46].into_iter().enumerate() {
        let (note, start) = (NoteId(k as u64 + 1), BEAT * k as i64);
        s.edit(NoteCommand::Add { track: KIT, clip, note, pitch, start, len: BEAT, velocity: 0.8 });
    }
    let mut selection = Selection::new();
    selection.select_track(KIT);
    let mut d = Driver::new();
    let edits = vec![Edit::Selection(selection)];
    d.apply(&mut s, Outcome { edits, ..Outcome::nothing() });
    (s, d)
}

fn names(s: &Session) -> Vec<&str> {
    s.document().tracks.iter().map(|t| t.name.as_str()).collect()
}

/// A bar of the song, as it is mixed.
fn song(s: &mut Session) -> Vec<f32> {
    s.bounce(MusicalTime::ZERO, BEAT * 4).0
}

#[test]
fn what_is_played_gets_tracks_below_the_kit_and_the_song_sounds_the_same() {
    let (mut s, mut d) = kit();
    s.edit(TrackCommand::SetGain { id: KIT, db: -5.0 });
    s.edit(TrackCommand::SetPan { id: KIT, pan: 0.3 });
    // Neither driven nor glued, which is done to a kit as a whole.
    for param in [param::DRIVE, param::GLUE] {
        let slot = PluginSlot::Instrument;
        s.edit(PluginCommand::SetParam { track: KIT, slot, param, value: -100.0 });
    }
    let before = song(&mut s);
    let depth = s.history().depth().0;
    d.run(&mut s, "track.sounds-apart", None).unwrap();
    assert_eq!(names(&s), ["Drums", "Kick", "Snare", "Closed Hat", "Open Hat", "Bass"]);
    assert_eq!(s.history().depth().0, depth + 1, "one step");
    let snare = s.document().tracks[2].clone();
    assert_eq!(snare.kind, TrackKind::Bus);
    assert_eq!(snare.hears, Some(OutOf { track: KIT, out: 2 }));
    assert_eq!((snare.gain_db, snare.pan, snare.route), (-5.0, 0.3, Route::Master));
    let after = song(&mut s);
    let loud = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>().sqrt();
    let off: Vec<f32> = before.iter().zip(&after).map(|(a, b)| a - b).collect();
    assert!(loud(&before) > 1.0);
    assert!(loud(&off) < 0.02 * loud(&before), "{} of {}", loud(&off), loud(&before));

    // Without the snare's track the snare is gone; without the kit, everything is.
    let id = snare.id;
    s.edit(TrackCommand::SetMute { id, mute: true });
    let quiet = song(&mut s);
    let at = |x: &[f32], beat: usize| loud(&x[beat * 24_000..beat * 24_000 + 6_000]);
    assert!(at(&quiet, 2) < 0.3 * at(&after, 2), "{} {}", at(&quiet, 2), at(&after, 2));
    assert!((at(&quiet, 0) - at(&after, 0)).abs() < 1e-3);
    s.edit(TrackCommand::SetMute { id: KIT, mute: true });
    assert!(loud(&song(&mut s)) < 1e-4);
}

#[test]
fn one_by_its_name_and_the_same_again_puts_it_back() {
    let (mut s, mut d) = kit();
    let snare = || Some(Value::Text("snare".into()));
    d.run(&mut s, "track.sound-apart", snare()).unwrap();
    assert_eq!(names(&s), ["Drums", "Snare", "Bass"]);
    let mut sel = Selection::new();
    sel.select_track(KIT);
    let edits = vec![Edit::Selection(sel)];
    d.apply(&mut s, Outcome { edits, ..Outcome::nothing() });
    // The rest go below it.
    d.run(&mut s, "track.sounds-apart", None).unwrap();
    assert_eq!(names(&s), ["Drums", "Snare", "Kick", "Closed Hat", "Open Hat", "Bass"]);
    let mut sel = Selection::new();
    sel.select_track(KIT);
    let edits = vec![Edit::Selection(sel)];
    d.apply(&mut s, Outcome { edits, ..Outcome::nothing() });
    d.run(&mut s, "track.sound-apart", snare()).unwrap();
    assert_eq!(names(&s), ["Drums", "Kick", "Closed Hat", "Open Hat", "Bass"]);
    // And they are ordinary tracks: one is removed, and it is in the kit again.
    let kick = s.document().tracks[1].id;
    s.edit(TrackCommand::Remove { id: kick });
    assert!(s.document().tracks.iter().all(|t| t.hears.is_none_or(|of| of.out != 0)));
}

#[test]
fn it_cannot_go_round_and_the_kit_gone_leaves_empty_buses() {
    let (mut s, mut d) = kit();
    d.run(&mut s, "track.sounds-apart", None).unwrap();
    let kick = s.document().tracks[1].id;
    let round = s.edit(RoutingCommand::SetRoute { id: kick, route: Route::Track(KIT) });
    assert!(round.iter().all(|e| e.is_rejection()), "{round:?}");
    s.edit(TrackCommand::Remove { id: KIT });
    assert!(s.document().tracks.iter().all(|t| t.hears.is_none()));
    s.undo();
    assert_eq!(s.document().track(kick).unwrap().hears, Some(OutOf { track: KIT, out: 0 }));
}

#[test]
fn a_kit_that_is_apart_is_not_frozen_and_a_muted_note_is_not_played() {
    let (mut s, mut d) = kit();
    let (track, clip) = (KIT, ClipId(7));
    s.edit(NoteCommand::SetMuted { track, clip, note: NoteId(1), muted: true });
    d.run(&mut s, "track.sounds-apart", None).unwrap();
    assert_eq!(names(&s), ["Drums", "Snare", "Closed Hat", "Open Hat", "Bass"]);
    let why = s.freeze(KIT).unwrap_err();
    assert!(why.contains("tracks of their own"), "{why}");
}

#[test]
fn a_soundfonts_kit_comes_apart_and_its_piano_does_not() {
    for (preset, tracks) in [(128.0 * 128.0, 6), (0.0, 2)] {
        let (mut s, mut d) = kit();
        let slot = PluginSlot::Instrument;
        s.edit(PluginCommand::Remove { track: KIT, slot });
        let plugin = PluginRef::soundfont("/no/such/bank.sf2");
        s.edit(PluginCommand::Insert { track: KIT, slot, id: ProcessorId(51), plugin });
        s.edit(PluginCommand::SetParam { track: KIT, slot, param: 0, value: preset });
        let _ = d.run(&mut s, "track.sounds-apart", None);
        let names = names(&s);
        assert_eq!(names.len(), tracks, "{names:?}");
        if tracks == 6 {
            assert_eq!(s.document().tracks[2].hears, Some(OutOf { track: KIT, out: 38 }));
        }
    }
}
