//! **Finished songs put one after another**, as they are on a record: what is silent before
//! and after each is cut off, and it is a section with its name, so that it can be written to
//! a file of its own ([`Export::sections`](super::Export)).

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, TrackId};
use applause_model::marker::MarkerCommand;
use applause_model::Command;
use applause_time::MusicalTime;

use super::Session;

/// What is under this all the way to an end of a song is no part of it, in dB.
const SILENT: f32 = -66.0;
/// A marker this near to where a song begins is its own, in seconds.
const ITS_OWN: f64 = 0.05;

impl Session {
    /// What puts these clips one after another, each a song, with `gap` seconds between them,
    /// and how long all of it is then, in seconds. They stay on their tracks and in the order
    /// they begin in, or where they begin together, in that of their tracks. A track's name is
    /// the song's where it has the track to itself.
    pub fn in_a_row(&mut self, clips: &[(TrackId, ClipId)], gap: f64) -> Result<(Vec<Command>, f64), String> {
        let mut songs = Vec::new();
        for (row, t) in self.history.document().tracks.iter().enumerate() {
            let its = t.audio_clips.iter().filter(|c| clips.contains(&(t.id, c.id)));
            let alone = t.audio_clips.len() == 1;
            for c in its {
                let name = match &c.name {
                    Some(name) if !alone => name.clone(),
                    _ => t.name.to_string(),
                };
                songs.push((c.start, row, t.clone(), c.clone(), name));
            }
        }
        songs.sort_by_key(|(start, row, ..)| (*start, *row));
        let Some(first) = songs.first().map(|s| s.0) else {
            return Err("there are no songs there".into());
        };
        let tempo = self.history.document().tempo.clone();
        let mut markers = self.history.document().markers.clone();
        let begins = tempo.seconds_at(first);
        let (mut cmds, mut at) = (Vec::new(), begins);
        for (n, (start, _, track, clip, name)) in songs.iter().enumerate() {
            let heard = self.loudness_of(track.id, clip.id)?;
            let (mut from, mut to) = (*start, *start + clip.len);
            for (a, b) in self.quiet_in(&heard, SILENT) {
                match (a <= from, b >= to) {
                    (true, true) => return Err(format!("{name} is silent from end to end")),
                    (true, _) => from = b,
                    (_, true) => to = a,
                    _ => {}
                }
            }
            if (from, to) != (*start, *start + clip.len) {
                self.cut_audio(track, clip, &[(from, to)], (&[], &[]), &mut cmds);
            }
            if n > 0 {
                at += gap;
            }
            let there = |seconds: f64| MusicalTime::from_beats(tempo.beat_at_seconds(seconds));
            let long = tempo.seconds_at(to) - tempo.seconds_at(from);
            let (track, clip, start) = (track.id, clip.id, there(at));
            cmds.push(ClipCommand::Move { track, clip, start }.into());
            // As long in time, which at another tempo is another number of beats.
            let len = there(at + long) - start;
            if (len - (to - from)).0.abs() > 1 {
                cmds.push(ClipCommand::Resize { track, clip, len }.into());
            }
            let old = tempo.seconds_at(songs[n].0);
            let own = (markers.iter()).position(|m| (tempo.seconds_at(m.at) - old).abs() < ITS_OWN);
            cmds.push(match own {
                Some(i) => MarkerCommand::Move { id: markers.remove(i).id, at: start }.into(),
                None => MarkerCommand::Add { id: self.ids.marker(), at: start, name: name.clone() }.into(),
            });
            at += long;
        }
        Ok((cmds, at - begins))
    }
}
