//! **The parts of a recording on tracks of their own**, once it was
//! [taken apart](applause_session::Session::begin_unmix).
//!
//! Each has the clips as they were, cut and faded and stretched, on a track like the one they
//! are on, with its fader and its effects. Together they sound as that did. The clips stay
//! where they are, muted.

use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::track::{Colour, TrackCommand};
use applause_session::{Unmixed, SONG_PARTS};

use super::tracks;

/// What puts them there, and the tracks they are on. `colours` are for the parts in turn.
pub fn laid_out(doc: &Document, made: &Unmixed, colours: &[Option<Colour>], ids: &mut IdAlloc) -> (Vec<Command>, Vec<TrackId>) {
    let (mut cmds, mut new) = (Vec::new(), Vec::new());
    let asked = |t: TrackId, c| made.clips.contains(&(t, c));
    let whose = |t: &applause_model::track::Track| t.audio_clips.iter().any(|c| asked(t.id, c.id));
    // From the last of them, so that the places of the others are still right.
    for (row, t) in doc.tracks.iter().enumerate().filter(|(_, t)| whose(t)).rev() {
        let mut plain = t.clone();
        plain.audio_clips = t.audio_clips.iter().filter(|c| asked(t.id, c.id)).cloned().collect();
        plain.takes = Default::default();
        plain.loops.clear();
        plain.versions.clear();
        (plain.version, plain.solo, plain.mute, plain.colour) = (None, false, false, None);
        for (i, (name, part)) in SONG_PARTS.iter().zip(&made.parts).enumerate() {
            plain.audio_clips = plain.audio_clips.iter().cloned().map(|mut c| {
                (c.source, c.comp) = (part.clone(), None);
                c
            }).collect();
            let mut track = tracks::duplicate(&plain, ids);
            track.name = name.to_string();
            new.push(track.id);
            track.colour = colours.get(i).copied().flatten();
            cmds.push(TrackCommand::Insert { track: Box::new(track), index: row + 1 + i }.into());
        }
        let loud = t.audio_clips.iter().filter(|c| asked(t.id, c.id) && !c.muted);
        cmds.extend(loud.map(|c| ClipCommand::SetMuted { track: t.id, clip: c.id, muted: true }.into()));
    }
    (cmds, new)
}
