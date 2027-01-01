//! **The tone of the song brought to that of its reference**, by an equalizer on the
//! master.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::ops::tone::made;
use applause_edit::Driver;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::tone::{between, THIRDS};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const SONG: TrackId = TrackId(900);
const REFERENCE: TrackId = TrackId(910);

/// Hiss, and how much of what is over about 800 Hz is left in it.
fn hiss(seed: u32, over: f32) -> Vec<f32> {
    let (mut seed, mut low) = (seed, 0.0);
    let one = |_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = 0.1 * ((seed >> 8) as f32 / (1 << 23) as f32 - 1.0);
        low += 0.1 * (x - low);
        low + over * (x - low)
    };
    (0..48_000 * 6).map(one).collect()
}

fn song() -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    for (track, take, sound) in [(SONG, 41, hiss(1, 1.0)), (REFERENCE, 42, hiss(5, 0.5))] {
        s.adopt_take(take, vec![sound]);
        s.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "Mix".into() });
        s.edit(ClipCommand::AddAudio {
            track,
            clip: ClipId(track.0 + 1),
            source: AudioSource::Take(take),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 12,
            offset_samples: 0,
        });
    }
    // Whatever is on the master already comes after it.
    s.edit(PluginCommand::Insert {
        track: TrackId::MASTER,
        slot: PluginSlot::Fx(0),
        id: ProcessorId(950),
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    let doc = s.document().clone();
    s.ids().observe(&doc);
    (s, Driver::new())
}

fn refer(s: &mut Session) {
    s.edit(TrackCommand::SetReference { id: REFERENCE, on: true });
}

/// How far the song is from the reference, in dB at the worst.
fn off(s: &mut Session) -> f32 {
    let (ours, theirs) = s.tones().unwrap();
    between(&ours, &theirs)[..THIRDS - 1].iter().fold(0.0, |m, x| m.max(x.abs()))
}

#[test]
fn the_song_gets_the_tone_of_its_reference_and_only_once() {
    let (mut s, mut d) = song();
    let mut run = |s: &mut Session, part: f64| {
        let done = d.run(s, "reference.match-tone", Some(Value::Number(part))).unwrap();
        done.status.unwrap_or_default()
    };
    refer(&mut s);
    let was = off(&mut s);
    assert!(was > 3.0, "{was}");
    let steps = s.history().depth().0;

    let said = run(&mut s, 100.0);
    assert!(said.contains("100 % of the way"), "{said}");
    assert_eq!(s.history().depth().0, steps + 1, "one step");
    let fx = &s.document().master.strip.fx;
    assert!(fx.len() == 2 && fx[0].plugin == PluginRef::Builtin(BuiltinId::Eq));
    let (_, all) = made(s.document()).unwrap();
    let is = off(&mut s);
    assert!(is < 0.8, "{was} {is}");

    // Its own work is not in the way the next time, whatever is asked for.
    let said = run(&mut s, 100.0);
    assert!(said.contains("as like"), "{said}");
    assert_eq!(s.history().depth().0, steps + 1);
    run(&mut s, 50.0);
    let (_, half) = made(s.document()).unwrap();
    assert_eq!(s.document().master.strip.fx.len(), 2);
    for (a, h) in all.bands.iter().zip(&half.bands) {
        assert!((a.gain / 2.0 - h.gain).abs() < 0.35, "{} {}", a.gain, h.gain);
    }
    s.undo();
    s.undo();
    assert_eq!(s.document().master.strip.fx.len(), 1);
}

#[test]
fn without_something_to_hear_it_says_so() {
    let (mut s, mut d) = song();
    refer(&mut s);
    s.edit(ClipCommand::Remove { track: SONG, clip: ClipId(SONG.0 + 1) });
    let done = d.run(&mut s, "reference.match-tone", Some(Value::Number(50.0)));
    let said = done.and_then(|d| d.status).unwrap_or_default();
    assert!(said.contains("nothing to hear in the song"), "{said}");
}
