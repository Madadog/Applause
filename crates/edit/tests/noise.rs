//! **The noise taken out of a recording**: learned from the recording itself, and the
//! effect put where it belongs.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::effects::denoise::{Noise, NoiseRemover};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(900);
const CLIP: ClipId = ClipId(901);
const RATE: usize = 48_000;

/// Hiss all the time, and a note from the second second to the fourth, if there is one.
fn hissing(note: bool) -> Vec<f32> {
    let mut seed = 1u32;
    let one = |k: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
        let t = k as f32 / RATE as f32;
        let note = if note && (1.0..3.0).contains(&t) { 0.3 * (1_382.3 * t).sin() } else { 0.0 };
        0.01 * hiss + note
    };
    (0..RATE * 5).map(one).collect()
}

fn song(sound: Vec<f32>) -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    s.adopt_take(41, vec![sound]);
    s.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "Voice".into() });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: CLIP,
        source: AudioSource::Take(41),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 10,
        offset_samples: 0,
    });
    s.edit(PluginCommand::Insert {
        track: TRACK,
        slot: PluginSlot::Fx(0),
        id: ProcessorId(902),
        plugin: PluginRef::Builtin(BuiltinId::Compressor),
    });
    let mut d = Driver::new();
    let mut sel = Selection::new();
    sel.add_clip(TRACK, CLIP);
    d.apply(&mut s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });
    (s, d)
}

fn rms(x: &[f32]) -> f32 {
    20.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt().log10()
}

#[test]
fn a_recording_is_rid_of_its_noise_in_one_step() {
    let (mut s, mut d) = song(hissing(true));
    let doc = s.document().clone();
    s.ids().observe(&doc);
    let steps = s.history().depth().0;
    let heard = |s: &mut Session| {
        let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 10);
        // Where there is the note, and where there is nothing but hiss.
        [rms(&l[RATE * 3 / 2..RATE * 5 / 2]), rms(&l[RATE * 7 / 2..RATE * 9 / 2])]
    };
    let was = heard(&mut s);
    let done = d.run(&mut s, "clip.remove-noise", None).unwrap();
    let said = done.status.unwrap_or_default();
    // Hiss that is even between a hundredth up and down is 4.8 dB under that; the middle of
    // the track is as loud on each side as it is.
    assert!(said.starts_with("The noise is at -4") && said.contains("on Voice"), "{said}");
    assert_eq!(s.history().depth().0, steps + 1);
    let fx = |s: &Session| s.document().track(TRACK).unwrap().fx.clone();
    let now = fx(&s);
    let plugin = PluginRef::Builtin(BuiltinId::NoiseRemover);
    assert!(now.len() == 2 && now[0].plugin == plugin, "before what would bring it up");
    let learned = Noise::from_bytes(now[0].state.as_ref().unwrap()).unwrap();

    let is = heard(&mut s);
    assert!((is[0] - was[0]).abs() < 0.3, "the note: {was:?} {is:?}");
    assert!((-15.5..-12.0).contains(&(is[1] - was[1])), "the hiss: {was:?} {is:?}");

    // Once more, from its window: the one there is learns again, and is set as it was.
    let (track, slot) = (TRACK, PluginSlot::Fx(0));
    let (param, value) = (NoiseRemover::AMOUNT, 30.0);
    s.edit(PluginCommand::SetParam { track, slot, param, value });
    d.run(&mut s, "clip.remove-noise", Some(Value::Number(TRACK.0 as f64))).unwrap();
    let again = fx(&s);
    assert_eq!(again.len(), 2);
    assert!(again[0].params.iter().any(|(p, v)| (*p, *v) == (param, value)));
    assert_eq!(Noise::from_bytes(again[0].state.as_ref().unwrap()), Some(learned));
    s.undo();
    s.undo();
    s.undo();
    assert_eq!(fx(&s).len(), 1);
}

#[test]
fn where_there_is_no_quiet_it_says_so_and_does_nothing() {
    for (sound, why) in [
        (hissing(false), "Nowhere on Voice is there only noise"),
        (vec![0.0; RATE], "Nowhere on Voice is there only noise"),
    ] {
        let (mut s, mut d) = song(sound);
        let steps = s.history().depth().0;
        let done = d.run(&mut s, "clip.remove-noise", None);
        let said = done.and_then(|d| d.status).unwrap_or_default();
        assert!(said.contains(why), "{said}");
        assert_eq!(s.history().depth().0, steps);
    }
}
