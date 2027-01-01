//! **A double put together with the lead**: the built-in singer sings a line twice, the
//! second time higher and not in time with the first.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::ops::tighten::heard_at;
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const LEAD: (TrackId, ClipId) = (TrackId(900), ClipId(901));
const DOUBLE: (TrackId, ClipId) = (TrackId(902), ClipId(903));
const OTHER: TrackId = TrackId(904);

/// What is sung, each with how long it is in beats and how far off the double is, in
/// seconds.
const LINE: [(&str, f64, f64); 12] = [
    ("twin", 1.0, 0.03),
    ("kle", 1.0, 0.09),
    ("twin", 1.0, -0.05),
    ("kle", 1.0, 0.06),
    ("lit", 0.5, 0.02),
    ("tle", 0.5, -0.04),
    ("star", 2.0, 0.07),
    ("how", 1.0, -0.06),
    ("I", 0.5, 0.05),
    ("won", 1.0, 0.1),
    ("der", 0.5, 0.0),
    ("what", 1.5, 0.08),
];

/// The line sung by itself, and when each syllable of it is, in seconds.
fn sung(up: u8, off: bool) -> (Vec<f32>, Vec<f64>) {
    let mut s = Session::new(Config::default());
    let (track, clip) = (TrackId(1), ClipId(10));
    s.edit_all([
        TrackCommand::Add { id: track, kind: TrackKind::Midi, name: "Singer".into() }.into(),
        PluginCommand::Insert {
            track,
            slot: PluginSlot::Instrument,
            id: ProcessorId(5),
            plugin: PluginRef::Builtin(BuiltinId::Speech),
        }
        .into(),
        ClipCommand::AddMidi { track, clip, start: MusicalTime::ZERO, len: MusicalTime::BEAT * 16 }
            .into(),
    ]);
    let mut beat = 1.0;
    let mut at: Vec<f64> = Vec::new();
    for (_, long, late) in LINE {
        // Half a second to the beat.
        at.push(beat * 0.5 + if off { late } else { 0.0 });
        beat += long;
    }
    for (k, (mark, ..)) in LINE.iter().enumerate() {
        let note = NoteId(20 + k as u64);
        let end = at.get(k + 1).copied().unwrap_or(at[k] + 0.7);
        let (start, end) = (at[k] * 2.0, end * 2.0);
        s.edit(NoteCommand::Add {
            track,
            clip,
            note,
            pitch: 57 + up + [0, 0, 7, 7, 9, 9, 7, 5, 5, 4, 4, 2][k],
            start: MusicalTime::from_beats(start),
            len: MusicalTime::from_beats(end - start - 0.04),
            velocity: 0.8,
        });
        s.edit(NoteCommand::SetMark { track, clip, note, mark: (*mark).into() });
    }
    (s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 16).0, at)
}

#[test]
fn a_harmony_is_sung_when_the_lead_is() {
    let ((lead, want), (double, sung_at)) = (sung(0, false), sung(4, true));
    let mut s = Session::new(Config::default());
    let all = [(LEAD, "Lead", lead, 1.0), (DOUBLE, "Double", double, 0.3)];
    for (k, ((track, clip), name, sound, loud)) in all.into_iter().enumerate() {
        let take = 41 + k as u64;
        s.adopt_take(take, vec![sound.iter().map(|x| x * loud).collect()]);
        s.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: name.into() });
        s.edit(ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::Take(take),
            start: MusicalTime::BEAT * 2,
            len: MusicalTime::BEAT * 16,
            offset_samples: 0,
        });
    }
    s.edit(TrackCommand::Add { id: OTHER, kind: TrackKind::Audio, name: "Guitar".into() });
    let mut d = Driver::new();
    let mut sel = Selection::new();
    sel.add_clip(DOUBLE.0, DOUBLE.1);
    d.apply(&mut s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });

    let steps = s.history().depth().0;
    let none = d.run(&mut s, "clip.line-up", Some(Value::Text("Guitar".into())));
    let why = none.and_then(|d| d.status).unwrap_or_default();
    assert!(why.contains("no other track of that name"), "{why}");

    let done = d.run(&mut s, "clip.line-up", Some(Value::Text("lead".into()))).unwrap();
    let said = done.status.unwrap_or_default();
    assert!(done.unavailable.is_empty() && said.contains("together with Lead now"), "{said}");
    assert_eq!(s.history().depth().0, steps + 1);
    let doc = s.document();
    let clip = &doc.track(DOUBLE.0).unwrap().audio_clips[0];
    // The clip begins a second into the song.
    let now = |at: f64| heard_at(doc, 48_000, clip, at) - 1.0;
    let off: Vec<f64> = sung_at.iter().zip(&want).map(|(at, to)| now(*at) - to).collect();
    println!("{said}\n{off:.3?}");
    // They were 55 ms apart on average and 100 at most. What is left is mostly that a
    // syllable begins before its note, by more or less as there is room for it.
    let mean = off.iter().map(|o| o.abs()).sum::<f64>() / off.len() as f64;
    assert!(mean < 0.02 && off.iter().all(|o| o.abs() < 0.05), "{off:.3?}");
    assert!(doc.track(LEAD.0).unwrap().audio_clips[0].timing.in_time(), "the lead stays");
}
