//! **Linked clips** — MIDI clips that have the same notes, and go on having
//! them: a bass line laid over eight bars as eight clips is written once, and a
//! note moved in one of them is moved in all.
//!
//! The clips that share a [`LinkId`](crate::ids::LinkId) are linked. Each has a
//! place, a length, a name and a mute of its own; the notes are in common, and
//! are kept in every one of them, so that whatever reads a clip reads its notes
//! and knows nothing of this. A note has the same number in all of them: a note
//! is looked for in a clip, and never by its number alone.
//!
//! # Where it is seen to
//!
//! In one place, under every way there is to edit ([`Document::keep_links`],
//! called by [`History`](crate::history::History) when a batch is through): a
//! drag, a panel, a recording and a paste all end there, and none has to know.
//!
//! # What takes a clip out
//!
//! Whatever moves its notes about because its *edges* went over them: cutting it
//! in two, or trimming its beginning. It has other notes than the others then,
//! and not because anybody wrote any.

use std::collections::BTreeSet;

use crate::clip::{Clip, ClipEvent};
use crate::document::{Document, Event};
use crate::ids::{ClipId, LinkId, TrackId};
use crate::lay::AnyClip;
use crate::note::NoteEvent;
use crate::takes::TakeEvent;

impl NoteEvent {
    /// The clip whose note it is about.
    pub fn clip(&self) -> ClipId {
        use NoteEvent as E;
        match self {
            E::Added { clip, .. }
            | E::Removed { clip, .. }
            | E::Moved { clip, .. }
            | E::Resized { clip, .. }
            | E::VelocityChanged { clip, .. }
            | E::ExpressionChanged { clip, .. }
            | E::MarkChanged { clip, .. }
            | E::MutedChanged { clip, .. }
            | E::PhraseChanged { clip, .. }
            | E::ChannelChanged { clip, .. }
            | E::ReleaseChanged { clip, .. }
            | E::StringChanged { clip, .. }
            | E::TuneChanged { clip, .. } => *clip,
        }
    }
}

impl Document {
    /// The clips linked to `clip`, itself among them, in the order of the
    /// tracks. Empty for one that is linked to none that is there.
    pub fn linked(&self, clip: ClipId) -> Vec<(TrackId, ClipId)> {
        let all = || self.tracks.iter().flat_map(|t| t.clips.iter().map(move |c| (t.id, c)));
        let Some(link) = all().find(|(_, c)| c.id == clip).and_then(|(_, c)| c.link) else {
            return Vec::new();
        };
        let mates: Vec<_> = all().filter(|(_, c)| c.link == Some(link)).map(|(t, c)| (t, c.id)).collect();
        match mates.len() {
            0 | 1 => Vec::new(),
            _ => mates,
        }
    }

    /// After a batch that did `events`: have the clips linked to those whose
    /// notes were changed have the same notes, and let go of those whose edges
    /// went over their own. What it did is added to `events`.
    pub(crate) fn keep_links(&mut self, events: &mut Vec<Event>) {
        if !self.tracks.iter().any(|t| t.clips.iter().any(|c| c.link.is_some())) {
            return;
        }
        let mut written = BTreeSet::new();
        let mut joined = BTreeSet::new();
        let mut trimmed = BTreeSet::new();
        for e in events.iter() {
            match e {
                Event::Note(e) => drop(written.insert(e.clip())),
                Event::Take(TakeEvent::Replaced { put, .. }) => {
                    written.extend(put.iter().filter(|p| p.live).filter_map(|p| match &p.clip {
                        AnyClip::Midi(c) => Some(c.id),
                        AnyClip::Audio(_) => None,
                    }))
                }
                // It has been out of sight, and the others have gone on.
                Event::Take(TakeEvent::Selected { now_active, .. }) => {
                    written.insert(*now_active);
                    trimmed.insert(*now_active);
                }
                Event::Clip(ClipEvent::LinkChanged { clip, link: Some(_), .. }) => {
                    joined.insert(*clip);
                }
                Event::Clip(ClipEvent::Moved { clip, .. }) => drop(trimmed.insert(*clip)),
                _ => {}
            }
        }
        // A clip that ends before notes it had and now has not is the left side
        // of one that was cut. One made longer or shorter keeps all of its notes.
        let cut = |c: &Clip| {
            events.iter().any(|e| matches!(e, Event::Clip(ClipEvent::Resized { clip, .. }) if *clip == c.id))
                && events.iter().any(|e| {
                    matches!(e, Event::Note(NoteEvent::Removed { clip, .. }) if *clip == c.id)
                })
        };
        let mut loose: Vec<(TrackId, ClipId)> = Vec::new();
        let mut from: Vec<(LinkId, ClipId)> = Vec::new();
        for (t, c) in self.tracks.iter().flat_map(|t| t.clips.iter().map(move |c| (t.id, c))) {
            let Some(link) = c.link else { continue };
            let edited = written.contains(&c.id);
            if edited && !joined.contains(&c.id) && (trimmed.contains(&c.id) || cut(c)) {
                loose.push((t, c.id));
            } else if edited && !joined.contains(&c.id) && !from.iter().any(|(l, _)| *l == link) {
                from.push((link, c.id));
            }
        }
        for (track, clip) in loose {
            self.and(events, ClipEvent::LinkChanged { track, clip, link: None }.into());
        }
        // One that has just joined has the notes of those that were there, and
        // of two that have found each other the first with any is copied.
        for id in &joined {
            let Some(link) = self.midi(*id).and_then(|(_, c)| c.link) else { continue };
            if from.iter().any(|(l, _)| *l == link) {
                continue;
            }
            let mates = || (self.tracks.iter().flat_map(|t| &t.clips)).filter(|c| c.link == Some(link));
            let was = mates().find(|c| !joined.contains(&c.id));
            let was = was.or_else(|| mates().find(|c| !c.notes.is_empty()));
            from.extend(was.map(|c| (link, c.id)));
        }
        for (link, source) in from {
            let Some((_, source)) = self.midi(source) else { continue };
            let (source, notes) = (source.id, source.notes.clone());
            let mates: Vec<(TrackId, Clip)> = (self.tracks.iter())
                .flat_map(|t| t.clips.iter().map(move |c| (t.id, c)))
                .filter(|(_, c)| c.link == Some(link) && c.id != source && c.notes != notes)
                .map(|(t, c)| (t, Clip { notes: notes.clone(), ..Clip::new(c.id, c.start, c.len) }))
                .collect();
            for (track, to) in mates {
                crate::note::diff_notes(events, self, track, &to);
            }
        }
    }

    fn midi(&self, clip: ClipId) -> Option<(TrackId, &Clip)> {
        (self.tracks.iter()).find_map(|t| Some((t.id, t.clips.iter().find(|c| c.id == clip)?)))
    }

    fn and(&mut self, events: &mut Vec<Event>, e: Event) {
        self.fold(&e);
        events.push(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::ClipCommand;
    use crate::diff::diff;
    use crate::history::History;
    use crate::ids::NoteId;
    use crate::note::{Note, NoteCommand};
    use crate::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    const T: TrackId = TrackId(1);
    const A: ClipId = ClipId(10);
    const B: ClipId = ClipId(11);
    const L: LinkId = LinkId(90);
    const BEAT: MusicalTime = MusicalTime::BEAT;

    fn note(clip: ClipId, note: u64, pitch: u8, start: MusicalTime) -> crate::document::Command {
        let note = NoteId(note);
        NoteCommand::Add { track: T, clip, note, pitch, start, len: BEAT, velocity: 0.8 }.into()
    }

    /// A clip with two notes, and another linked to it a bar later.
    fn song() -> History {
        let mut h = History::new(Document::default());
        h.edit_all([
            TrackCommand::Add { id: T, kind: TrackKind::Midi, name: "bass".into() }.into(),
            ClipCommand::AddMidi { track: T, clip: A, start: MusicalTime::ZERO, len: BEAT * 4 }.into(),
            note(A, 20, 60, MusicalTime::ZERO),
            note(A, 21, 62, BEAT * 2),
        ]);
        h.edit_all([
            ClipCommand::AddMidi { track: T, clip: B, start: BEAT * 4, len: BEAT * 4 }.into(),
            ClipCommand::SetLink { track: T, clip: A, link: Some(L) }.into(),
            ClipCommand::SetLink { track: T, clip: B, link: Some(L) }.into(),
        ]);
        h
    }

    fn notes(h: &History, clip: ClipId) -> Vec<Note> {
        h.document().midi(clip).expect("the clip").1.notes.clone()
    }

    fn sorted(mut v: Vec<Note>) -> Vec<Note> {
        v.sort_by_key(|n| n.id);
        v
    }

    #[test]
    fn a_clip_that_is_linked_has_the_notes_of_the_one_it_is_linked_to() {
        let h = song();
        assert_eq!(notes(&h, A).len(), 2);
        assert_eq!(sorted(notes(&h, B)), sorted(notes(&h, A)));
        assert_eq!(h.document().linked(B), [(T, A), (T, B)]);
    }

    #[test]
    fn what_is_done_to_the_notes_of_either_is_done_to_both_and_undone_with_it() {
        let mut h = song();
        let before = h.document().clone();
        let was = h.document().clone();
        let mv = NoteCommand::Move { track: T, clip: B, note: NoteId(20), pitch: 67, start: BEAT };
        let events = h.edit_all([mv.into(), note(B, 30, 72, BEAT * 3)]);
        assert_eq!(notes(&h, A).len(), 3);
        assert_eq!(sorted(notes(&h, A)), sorted(notes(&h, B)));
        assert!(notes(&h, A).iter().any(|n| n.pitch == 67 && n.start == BEAT));
        // A view that folds what it is told ends up with the same song.
        let mut folded = was;
        events.iter().for_each(|e| folded.fold(e));
        assert_eq!(&folded, h.document());
        h.undo();
        assert_eq!(h.document(), &before);
    }

    #[test]
    fn a_place_a_length_and_a_name_are_each_clips_own() {
        let mut h = song();
        h.edit_all([
            ClipCommand::Resize { track: T, clip: B, len: BEAT * 2 }.into(),
            ClipCommand::Move { track: T, clip: B, start: BEAT * 8 }.into(),
        ]);
        let (_, a) = h.document().midi(A).unwrap();
        assert_eq!((a.start, a.len), (MusicalTime::ZERO, BEAT * 4));
        assert_eq!(notes(&h, B).len(), 2, "shorter, with its notes all there");
        assert_eq!(h.document().linked(A).len(), 2);
    }

    #[test]
    fn a_clip_whose_beginning_is_trimmed_goes_its_own_way() {
        let mut h = song();
        h.edit_all([
            ClipCommand::Move { track: T, clip: B, start: BEAT * 5 }.into(),
            ClipCommand::Resize { track: T, clip: B, len: BEAT * 3 }.into(),
            NoteCommand::Remove { track: T, clip: B, note: NoteId(20) }.into(),
            NoteCommand::Move { track: T, clip: B, note: NoteId(21), pitch: 62, start: BEAT }.into(),
        ]);
        assert_eq!(notes(&h, A).len(), 2, "the other keeps what it had");
        assert!(h.document().linked(A).is_empty());
        assert_eq!(h.document().midi(B).unwrap().1.link, None);
    }

    #[test]
    fn a_link_is_saved_and_a_clip_without_one_says_nothing_of_it() {
        let h = song();
        let text = serde_json::to_string(h.document()).unwrap();
        assert!(text.contains(r#""link":90"#));
        let back: Document = serde_json::from_str(&text).unwrap();
        assert_eq!(&back, h.document());
        let mut plain = h.document().clone();
        plain.apply(ClipCommand::SetLink { track: T, clip: A, link: None });
        plain.apply(ClipCommand::SetLink { track: T, clip: B, link: None });
        assert!(!serde_json::to_string(&plain).unwrap().contains("link"));
        let mut made = h.document().clone();
        diff(h.document(), &plain).iter().for_each(|e| made.fold(e));
        assert_eq!(made, plain);
    }
}
