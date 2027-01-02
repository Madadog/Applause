//! **The sounds a project is made of**, for a file from each.
//!
//! Somebody who makes sounds for a game or a film has many short ones in one project, one after
//! another, each of one clip or of several on tracks above each other. Clips that are heard at
//! the same time are one sound. One that begins where another ends is the next.

use applause_model::document::Document;
use applause_model::ids::ClipId;
use applause_model::track::Track;
use applause_session::OneSound;
use applause_time::MusicalTime;

use crate::id_set::IdSet;

/// A clip, as far as this asks.
struct Piece<'a> {
    id: ClipId,
    from: MusicalTime,
    until: MusicalTime,
    /// How far down its track is, and what it is called.
    row: usize,
    name: &'a str,
}

/// What is heard of this track, if it is part of the mix.
fn pieces(row: usize, t: &Track) -> Vec<Piece<'_>> {
    if t.mute || !t.in_song() {
        return Vec::new();
    }
    let notes = t.clips.iter().filter(|c| !c.muted && !c.notes.is_empty());
    let notes = notes.map(|c| (c.id, c.start, c.len, c.name.as_deref()));
    let audio = t.audio_clips.iter().filter(|c| !c.muted);
    let audio = audio.map(|c| (c.id, c.start, c.len, c.name.as_deref()));
    notes
        .chain(audio)
        .filter(|(_, _, len, _)| *len > MusicalTime::ZERO)
        .map(|(id, from, len, name)| Piece {
            id,
            from,
            until: from + len,
            row,
            name: name.filter(|n| !n.trim().is_empty()).unwrap_or(&t.name),
        })
        .collect()
}

/// The sounds in the order they come, those that begin from `from` until `until`. With `only`,
/// those that one of these clips is in. Each is called what its topmost clip is, and the first
/// of several there. A clip of no name has its track's.
pub fn sounds(
    doc: &Document,
    (from, until): (MusicalTime, MusicalTime),
    only: Option<&IdSet<ClipId>>,
) -> Vec<OneSound> {
    let mut all: Vec<Piece> = (doc.tracks.iter().enumerate()).flat_map(|(row, t)| pieces(row, t)).collect();
    all.sort_by_key(|p| (p.from, p.row));
    let mut heard: Vec<Vec<Piece>> = Vec::new();
    let mut end = MusicalTime::ZERO;
    for piece in all {
        let along = piece.from < end;
        end = if along { end.max(piece.until) } else { piece.until };
        match heard.last_mut() {
            Some(last) if along => last.push(piece),
            _ => heard.push(vec![piece]),
        }
    }
    let begins: Vec<MusicalTime> = heard.iter().map(|s| s[0].from).collect();
    let sounds = heard.into_iter().enumerate().filter_map(|(i, s)| {
        let asked = match only {
            Some(only) => s.iter().any(|p| only.contains(p.id)),
            None => from <= s[0].from && s[0].from < until,
        };
        let top = s.iter().min_by_key(|p| (p.row, p.from))?;
        asked.then(|| OneSound {
            name: top.name.trim().into(),
            from: s[0].from,
            until: s.iter().map(|p| p.until).max().unwrap_or(s[0].until),
            next: begins.get(i + 1).copied(),
        })
    });
    sounds.collect()
}

/// From where the first of these clips begins to where the last ends.
pub fn extent(doc: &Document, clips: &IdSet<ClipId>) -> Option<(MusicalTime, MusicalTime)> {
    let notes = doc.tracks.iter().flat_map(|t| &t.clips).map(|c| (c.id, c.start, c.len));
    let audio = doc.tracks.iter().flat_map(|t| &t.audio_clips).map(|c| (c.id, c.start, c.len));
    let these = notes.chain(audio).filter(|(id, ..)| clips.contains(*id));
    these.map(|(_, from, len)| (from, from + len)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::{AudioClip, AudioSource};
    use applause_model::ids::TrackId;
    use applause_model::track::TrackKind;

    fn clip(id: u64, at: i64, len: i64, name: Option<&str>) -> AudioClip {
        let beat = MusicalTime::BEAT;
        let source = AudioSource::File("a.wav".into());
        let mut c = AudioClip::new(ClipId(id), source, beat * at, beat * len, 0);
        c.name = name.map(Into::into);
        c
    }

    fn song() -> Document {
        let mut doc = Document::default();
        for (id, name) in [(1, "Body"), (2, "Click")] {
            doc.tracks.push(Track::new(TrackId(id), TrackKind::Audio, name.into()));
        }
        doc.tracks[0].audio_clips = vec![clip(1, 0, 2, Some("Door")), clip(2, 2, 2, Some("Step")), clip(3, 8, 1, None)].into();
        doc.tracks[1].audio_clips = vec![clip(4, 2, 1, Some("Heel")), clip(5, 3, 3, Some("Dust"))].into();
        doc
    }

    #[test]
    fn what_is_heard_together_is_one_sound() {
        let doc = song();
        let beat = MusicalTime::BEAT;
        let all = sounds(&doc, (MusicalTime::ZERO, beat * 100), None);
        let said: Vec<_> = all.iter().map(|s| (&*s.name, s.from, s.until, s.next)).collect();
        assert_eq!(
            said,
            [
                ("Door", beat * 0, beat * 2, Some(beat * 2)),
                ("Step", beat * 2, beat * 6, Some(beat * 8)),
                ("Body", beat * 8, beat * 9, None),
            ]
        );
    }

    #[test]
    fn one_layer_stands_for_the_sound_it_is_in() {
        let mut doc = song();
        let only = IdSet::only(ClipId(5));
        let all = |doc: &Document| sounds(doc, (MusicalTime::ZERO, MusicalTime::ZERO), Some(&only));
        assert_eq!(all(&doc).len(), 1);
        assert_eq!(all(&doc)[0].name, "Step");
        // What is silent is in none.
        doc.tracks[1].mute = true;
        assert!(all(&doc).is_empty());
    }
}
