//! **Copies of clips**: linked ones, whose notes go on being the same (see
//! [`applause_model::links`]), and a row of them pulled out of a clip's end.

use std::collections::BTreeMap;

use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_time::MusicalTime;

use super::clips::{self, Kind, Ref};
use crate::snap::SHORTEST;

/// The most repeats one pull lays.
pub const MOST: i64 = 512;

/// Copies of `sel`, `offset` later and `shift` tracks down: each MIDI clip linked to the one it is a copy
/// of. A recording has no notes to have in common, and its copy is a copy.
///
/// Returns the batch and the copies, in the order of `sel`.
pub fn duplicate(
    doc: &Document,
    sel: &[Ref],
    (offset, shift): (MusicalTime, isize),
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(TrackId, ClipId)>) {
    let mut batch = Copies::of(doc, true);
    let made = batch.lay(sel, (offset, shift), None, ids);
    (batch.cmds, made)
}

/// `sel` over again and again from where it ends, for `by`: as many times as
/// begin before that, the last cut short where it is reached. Linked to what they
/// are copies of, or not.
pub fn repeats(
    doc: &Document,
    sel: &[Ref],
    by: MusicalTime,
    linked: bool,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(TrackId, ClipId)>) {
    let (span, mut made) = (clips::span(sel), Vec::new());
    let mut batch = Copies::of(doc, linked);
    if span < SHORTEST {
        return (Vec::new(), made);
    }
    let first = sel.iter().map(|r| r.start).min().unwrap_or_default();
    let until = first + span + by;
    let times = (by.0 + span.0 - 1).div_euclid(span.0).min(MOST);
    for k in 1..=times {
        made.extend(batch.lay(sel, (span * k, 0), Some(until), ids));
    }
    (batch.cmds, made)
}

/// Take `sel` out of what they are linked to. The notes stay.
pub fn unlink(doc: &Document, sel: &[Ref]) -> Vec<Command> {
    let linked = sel.iter().filter(|r| !doc.linked(r.id).is_empty());
    linked.map(|r| ClipCommand::SetLink { track: r.track, clip: r.id, link: None }.into()).collect()
}

struct Copies<'a> {
    doc: &'a Document,
    linked: bool,
    /// What each clip that had no link is given.
    links: BTreeMap<ClipId, applause_model::ids::LinkId>,
    cmds: Vec<Command>,
}

impl<'a> Copies<'a> {
    fn of(doc: &'a Document, linked: bool) -> Self {
        Self { doc, linked, links: BTreeMap::new(), cmds: Vec::new() }
    }

    fn lay(
        &mut self,
        sel: &[Ref],
        (offset, shift): (MusicalTime, isize),
        until: Option<MusicalTime>,
        ids: &mut IdAlloc,
    ) -> Vec<(TrackId, ClipId)> {
        let mut made = Vec::new();
        for r in sel {
            let start = (r.start + offset).max(MusicalTime::ZERO);
            let len = until.map_or(r.len, |to| r.len.min(to - start));
            if len < SHORTEST.min(r.len) {
                continue;
            }
            let Some(track) = clips::landing(self.doc, r, shift) else {
                continue;
            };
            let at = self.cmds.len();
            match (&r.kind, self.linked) {
                (Kind::Midi(c), true) => {
                    let clip = ids.clip();
                    self.cmds.push(ClipCommand::AddMidi { track, clip, start, len }.into());
                    let link = c.link.or_else(|| self.links.get(&r.id).copied());
                    let link = link.unwrap_or_else(|| {
                        let link = ids.link();
                        self.links.insert(r.id, link);
                        self.cmds.push(
                            ClipCommand::SetLink { track: r.track, clip: r.id, link: Some(link) }
                                .into(),
                        );
                        link
                    });
                    self.cmds.push(ClipCommand::SetLink { track, clip, link: Some(link) }.into());
                    if c.muted {
                        self.cmds.push(ClipCommand::SetMuted { track, clip, muted: true }.into());
                    }
                    if let Some(name) = c.name.clone() {
                        self.cmds.push(ClipCommand::SetName { track, clip, name: Some(name) }.into());
                    }
                    made.push((track, clip));
                }
                _ => {
                    let mut one = clips::copy(std::slice::from_ref(r));
                    one.iter_mut().for_each(|c| c.track = track);
                    let (cmds, created) = clips::paste(self.doc, &one, start, ids);
                    self.cmds.extend(cmds);
                    made.extend(created.into_iter().map(|id| (track, id)));
                }
            }
            for c in &mut self.cmds[at..] {
                if let Command::Clip(ClipCommand::AddMidi { len: l, .. } | ClipCommand::AddAudio { len: l, .. }) = c {
                    *l = len;
                }
            }
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::history::History;
    use applause_model::note::NoteCommand;
    use applause_model::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);
    const BEAT: MusicalTime = MusicalTime::BEAT;

    fn song(ids: &mut IdAlloc) -> (History, ClipId) {
        let mut h = History::new(Document::default());
        let (track, clip, note) = (ids.track(), ids.clip(), ids.note());
        assert_eq!(track, T);
        h.edit_all([
            TrackCommand::Add { id: T, kind: TrackKind::Midi, name: "bass".into() }.into(),
            ClipCommand::AddMidi { track, clip, start: BEAT * 4, len: BEAT * 4 }.into(),
            NoteCommand::Add { track, clip, note, pitch: 40, start: BEAT, len: BEAT, velocity: 0.8 }.into(),
        ]);
        (h, clip)
    }

    fn spans(h: &History) -> Vec<(i64, i64, usize)> {
        let beat = |t: MusicalTime| t.0 / BEAT.0;
        (h.document().tracks[0].clips.iter())
            .map(|c| (beat(c.start), beat(c.len), c.notes.len()))
            .collect()
    }

    #[test]
    fn repeats_fill_the_stretch_and_the_last_is_cut_short() {
        for linked in [false, true] {
            let mut ids = IdAlloc::new();
            let (mut h, clip) = song(&mut ids);
            let sel = vec![clips::find(h.document(), clip).unwrap()];
            let (cmds, made) = repeats(h.document(), &sel, BEAT * 10, linked, &mut ids);
            h.edit_all(cmds);
            assert_eq!(made.len(), 3);
            assert_eq!(spans(&h), [(4, 4, 1), (8, 4, 1), (12, 4, 1), (16, 2, 1)]);
            assert_eq!(h.document().linked(clip).len(), if linked { 4 } else { 0 });
        }
    }

    #[test]
    fn pulled_back_or_not_at_all_there_are_none() {
        let mut ids = IdAlloc::new();
        let (h, clip) = song(&mut ids);
        let sel = vec![clips::find(h.document(), clip).unwrap()];
        for by in [BEAT * -3, MusicalTime::ZERO] {
            assert!(repeats(h.document(), &sel, by, false, &mut ids).0.is_empty());
        }
    }

    #[test]
    fn a_linked_copy_of_a_copy_is_linked_to_all_of_them_until_it_is_let_go() {
        let mut ids = IdAlloc::new();
        let (mut h, clip) = song(&mut ids);
        let mut last = clip;
        for _ in 0..2 {
            let sel = vec![clips::find(h.document(), last).unwrap()];
            let (cmds, made) = duplicate(h.document(), &sel, (BEAT * 4, 0), &mut ids);
            h.edit_all(cmds);
            last = made[0].1;
        }
        assert_eq!(h.document().linked(clip).len(), 3);
        let sel = vec![clips::find(h.document(), last).unwrap()];
        h.edit_all(unlink(h.document(), &sel));
        assert_eq!(h.document().linked(clip).len(), 2);
        let note = h.document().tracks[0].clips[0].notes[0].id;
        h.edit(NoteCommand::Remove { track: T, clip, note });
        assert_eq!(spans(&h).iter().map(|s| s.2).collect::<Vec<_>>(), [0, 0, 1]);
    }
}
