//! **What a recording plays, written down as notes** on a track of their own, right under
//! it: a melody on a synthesiser, drums on the drum machine. What was heard is
//! [`applause_session::Session::melody_of`]'s and [`drums_of`]'s.
//!
//! The notes are where they were played and not on a grid, for whoever wants them there
//! to put them there. The recording is left as it is.
//!
//! [`drums_of`]: applause_session::Session::drums_of

use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Hit, Melody};
use applause_time::MusicalTime;

/// How long a drum's note is, in seconds. It sounds as long as it does.
const STRUCK: f64 = 0.08;

/// A note that was heard, in seconds from where its clip begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub from: f64,
    pub to: f64,
    pub key: u8,
    pub velocity: f32,
}

/// How hard a note is played that is so many dB under the loudest.
fn velocity(level: f32) -> f32 {
    (0.9 * 10f32.powf(level / 40.0)).clamp(0.1, 1.0)
}

pub fn of_melody(melody: &Melody) -> Vec<Heard> {
    let one = |n: &applause_session::Sung| Heard {
        from: n.from,
        to: n.to,
        key: n.key,
        velocity: velocity(n.level),
    };
    melody.notes.iter().map(one).collect()
}

/// Each drum as long as it is struck again at the soonest.
pub fn of_drums(hits: &[Hit]) -> Vec<Heard> {
    let one = |(k, n): (usize, &Hit)| {
        let again = hits[k + 1..].iter().find(|h| h.drum == n.drum);
        Heard {
            from: n.at,
            to: again.map_or(n.at + STRUCK, |h| h.at.min(n.at + STRUCK)),
            key: n.drum.key(),
            velocity: velocity(n.level),
        }
    };
    hits.iter().enumerate().map(one).collect()
}

/// What to say about it. A voice that is `sharp` by a good part of a semitone may want to
/// know.
pub fn said(many: usize, drums: bool, sharp: f32) -> String {
    let what = match (drums, many) {
        (true, 1) => "1 drum hit".to_string(),
        (true, n) => format!("{n} drum hits"),
        (false, 1) => "1 note".to_string(),
        (false, n) => format!("{n} notes"),
    };
    let cents = (sharp * 100.0).round();
    let tune = match drums || cents.abs() < 15.0 {
        true => String::new(),
        false if cents > 0.0 => format!(". The recording is about {cents} cents sharp"),
        false => format!(". The recording is about {} cents flat", -cents),
    };
    format!("Wrote down {what} on a new track{tune}")
}

/// What puts the notes that were `heard` of each clip on a new track under the first of
/// them, in clips as long as theirs.
pub fn down(
    doc: &Document,
    heard: &[((TrackId, ClipId), Vec<Heard>)],
    drums: bool,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let place = |at: TrackId| doc.tracks.iter().position(|t| t.id == at);
    let Some(under) = heard.iter().filter_map(|((t, _), _)| place(*t)).min() else {
        return Vec::new();
    };
    let track = ids.track();
    let (what, plugin) = match drums {
        true => ("drums", BuiltinId::DrumMachine),
        false => ("melody", BuiltinId::PolySynth),
    };
    let name = format!("{} {what}", doc.tracks[under].name);
    let id = ids.processor();
    let slot = PluginSlot::Instrument;
    let plugin = PluginRef::Builtin(plugin);
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add { id: track, kind: TrackKind::Midi, name }.into(),
        PluginCommand::Insert { track, slot, id, plugin }.into(),
        TrackCommand::Reorder { id: track, to: under + 1 }.into(),
    ];
    let tempo = &doc.tempo;
    for ((from, clip), notes) in heard {
        let of = doc.track(*from);
        let Some(was) = of.and_then(|t| t.audio_clips.iter().find(|c| c.id == *clip)) else {
            continue;
        };
        if notes.is_empty() {
            continue;
        }
        let clip = ids.clip();
        let (start, len) = (was.start, was.len);
        cmds.push(ClipCommand::AddMidi { track, clip, start, len }.into());
        if was.name.is_some() {
            cmds.push(ClipCommand::SetName { track, clip, name: was.name.clone() }.into());
        }
        let begins = tempo.seconds_at(start);
        let at = |seconds: f64| {
            let at = MusicalTime::from_beats(tempo.beat_at_seconds(begins + seconds));
            (at - start).max(MusicalTime::ZERO).min(len)
        };
        for n in notes {
            let (start, to) = (at(n.from), at(n.to));
            if start >= len {
                continue;
            }
            let add = NoteCommand::Add {
                track,
                clip,
                note: ids.note(),
                pitch: n.key,
                start,
                len: (to - start).max(MusicalTime(1)),
                velocity: n.velocity,
            };
            cmds.push(add.into());
        }
    }
    cmds
}
