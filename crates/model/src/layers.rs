//! **Layers** — recordings that sound together with what is there, and those
//! that go in place of it.
//!
//! Notes go into the clips they were played over ([`Track::join`]): a part
//! played in three goes is one part, in one clip. A clip of sound has the one
//! recording, so another beside it needs a track of its own, and
//! [`Track::beside`] is what that track is like.
//!
//! Takes, the third thing a recording can become, are in [`crate::lay`].

use std::collections::HashMap;
use std::sync::Arc;

use applause_time::MusicalTime;

use crate::automation::AutomationTarget;
use crate::clip::Clip;
use crate::ids::{ClipId, IdAlloc, ProcessorId};
use crate::list::List;
use crate::note::Note;
use crate::track::Track;

/// A note struck this little before a clip begins was meant to begin with it,
/// and one let go this little after it ends was meant to end with it.
pub const NEAR: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 8);

/// Less than this over an edge is not over it: a pass begins and ends where the
/// samples fell.
const SLACK: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 32);

fn end(c: &Clip) -> MusicalTime {
    c.start + c.len
}

impl Track {
    /// Have the notes of the clip `clip`, which is on the timeline, go into the
    /// clips they were played over.
    ///
    /// One played past the end of a clip makes it longer, to the bar line
    /// `next_bar` says comes next or to the clip after it. What was played
    /// ahead of the first of them stays in `clip`, up to where that one begins;
    /// with nothing ahead `clip` is gone, and with nothing under it it stays as
    /// it is. With `instead`, what those clips had where something was played
    /// goes.
    pub fn join(
        &mut self,
        clip: ClipId,
        instead: bool,
        next_bar: &dyn Fn(MusicalTime) -> MusicalTime,
    ) {
        let Some(i) = self.clips.iter().position(|c| c.id == clip) else {
            return;
        };
        let mut new = Arc::unwrap_or_clone(self.clips.remove(i));
        let over = |c: &Clip| end(c).min(end(&new)) - c.start.max(new.start) > SLACK;
        let under: Vec<ClipId> = (self.clips.iter())
            .filter(|c| !c.muted && over(c))
            .map(|c| c.id)
            .collect();
        let first = self.clips.iter().filter(|c| under.contains(&c.id));
        let Some(first) = first.map(|c| c.start).min() else {
            self.clips.insert(i, new);
            return;
        };
        if instead {
            clear(&mut self.clips, &under, &new);
        }
        let mut ahead = Vec::new();
        for n in std::mem::take(&mut new.notes) {
            let at = new.start + n.start;
            match home(&self.clips, &under, at) {
                Some(into) => put(&mut self.clips, into, at, n, next_bar),
                None => ahead.push(n),
            }
        }
        if !ahead.is_empty() {
            new.len = first - new.start;
            new.notes = ahead;
            self.clips.insert(i.min(self.clips.len()), new);
        }
    }

    /// This track with nothing on its timeline: its sound and its routing.
    pub fn bare(&self) -> Track {
        Track {
            clips: List::default(),
            audio_clips: List::default(),
            takes: List::default(),
            midi_takes: List::default(),
            drums: None,
            loops: Vec::new(),
            versions: Vec::new(),
            version: None,
            ..self.clone()
        }
    }

    /// A track to go beside this one with another recording on it: the same
    /// sound, routing and automation, all under numbers of its own, and
    /// nothing on its timeline. Not armed.
    pub fn beside(&self, name: String, ids: &mut IdAlloc) -> Track {
        let mut t = Track {
            id: ids.track(),
            name,
            arm: false,
            ..self.bare()
        };
        t.own_plugins(ids);
        for lane in &mut t.lanes {
            lane.id = ids.lane();
            lane.clips.iter_mut().for_each(|c| c.id = ids.clip());
        }
        t
    }

    /// Give its plugins numbers of their own, and have its automation follow.
    pub fn own_plugins(&mut self, ids: &mut IdAlloc) {
        let mut fresh: HashMap<ProcessorId, ProcessorId> = HashMap::new();
        for p in self.instrument.iter_mut().chain(&mut self.fx) {
            let id = ids.processor();
            fresh.insert(p.id, id);
            p.id = id;
        }
        for w in self.fx.iter_mut().filter_map(|p| p.within.as_mut()) {
            w.split = fresh.get(&w.split).copied().unwrap_or(w.split);
        }
        let parked = self.versions.iter_mut().flat_map(|v| &mut v.lanes);
        for lane in self.lanes.iter_mut().chain(parked) {
            if let AutomationTarget::PluginParam { processor, .. }
            | AutomationTarget::PluginBypass { processor } = &mut lane.target
            {
                if let Some(id) = fresh.get(processor) {
                    *processor = *id;
                }
            }
        }
    }
}

/// Which of the clips `under` a note struck at `at` goes into: the one that is
/// heard there, the one about to begin, or the last to have ended.
fn home(clips: &List<Clip>, under: &[ClipId], at: MusicalTime) -> Option<ClipId> {
    let among = || clips.iter().filter(|c| under.contains(&c.id));
    let there = among().filter(|c| c.start <= at && at < end(c)).last();
    let soon = || among().filter(|c| c.start > at && c.start <= at + NEAR).min_by_key(|c| c.start);
    let before = || among().filter(|c| end(c) <= at).max_by_key(|c| end(c));
    there.or_else(soon).or_else(before).map(|c| c.id)
}

/// Put `note`, struck at `at`, in the clip `into`, and make that long enough
/// for it.
fn put(
    clips: &mut List<Clip>,
    into: ClipId,
    at: MusicalTime,
    mut note: Note,
    next_bar: &dyn Fn(MusicalTime) -> MusicalTime,
) {
    let Some(i) = clips.iter().position(|c| c.id == into) else {
        return;
    };
    let from = clips[i].start;
    let after = clips.iter().filter(|c| !c.muted && c.start > from).map(|c| c.start).min();
    let Some(c) = clips.get_mut(i) else {
        return;
    };
    note.start = (at - from).at_least_zero();
    let until = note.start + note.len;
    if note.start >= c.len || until > c.len + NEAR {
        let bar = next_bar(from + until - MusicalTime(1));
        c.len = c.len.max(after.map_or(bar, |after| after.min(bar)) - from);
    }
    c.notes.push(note);
}

/// Take out of the clips `under` what they have where something was played in
/// `new`: from its first note to the end of its last. One that began before is
/// heard up to there.
fn clear(clips: &mut List<Clip>, under: &[ClipId], new: &Clip) {
    let begins = |n: &Note| new.start + n.start;
    let Some(first) = new.notes.iter().map(begins).min() else {
        return;
    };
    // Nobody plays to the tick: what was on the first beat goes though the
    // first note came a little after it, and what is on the beat after the last
    // stays though that was held a little into it.
    let ends = |n: &Note| begins(n) + (n.len - NEAR).max(NEAR);
    let last = new.notes.iter().map(ends).max().unwrap_or(first);
    let played = |at: MusicalTime| first - NEAR <= at && at < last;
    for c in clips.filter_mut(|c| under.contains(&c.id)) {
        let from = c.start;
        c.notes.retain(|n| !played(from + n.start));
        for n in &mut c.notes {
            let at = from + n.start;
            if at < first && at + n.len > first {
                n.len = first - at;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::AutomationLane;
    use crate::ids::TrackId;
    use crate::plugin::{BuiltinId, PluginInstance, PluginRef};
    use crate::track::TrackKind;

    const B: MusicalTime = MusicalTime::BEAT;
    const T: MusicalTime = MusicalTime(1);

    /// Four to the bar.
    fn bar(at: MusicalTime) -> MusicalTime {
        B * 4 * (at.0 / (B * 4).0 + 1)
    }

    struct Rig {
        track: Track,
        ids: IdAlloc,
    }

    impl Rig {
        fn new() -> Self {
            let track = Track::new(TrackId(1), TrackKind::Midi, "t".into());
            Self { track, ids: IdAlloc::new() }
        }

        /// A clip from beat `from` to beat `to`, with a note of a pitch, at a
        /// place in the song and for a time.
        fn clip(&mut self, from: i64, to: i64, notes: &[(u8, MusicalTime, MusicalTime)]) -> ClipId {
            let mut c = Clip::new(self.ids.clip(), B * from, B * (to - from));
            for &(pitch, at, len) in notes {
                c.notes.push(Note::plain(self.ids.note(), pitch, at - c.start, len, 0.8));
            }
            let id = c.id;
            self.track.clips.push(c);
            id
        }

        fn play(&mut self, from: i64, to: i64, notes: &[(u8, MusicalTime, MusicalTime)]) {
            let id = self.clip(from, to, notes);
            self.track.join(id, false, &bar);
        }

        fn replace(&mut self, from: i64, to: i64, notes: &[(u8, MusicalTime, MusicalTime)]) {
            let id = self.clip(from, to, notes);
            self.track.join(id, true, &bar);
        }

        /// The clips in the order of the song: from and to in beats, and the
        /// pitches in them.
        fn clips(&self) -> Vec<(i64, i64, Vec<u8>)> {
            let mut out: Vec<_> = (self.track.clips.iter())
                .map(|c| {
                    let mut pitches: Vec<u8> = c.notes.iter().map(|n| n.pitch).collect();
                    pitches.sort();
                    (c.start.0 / B.0, end(c).0 / B.0, pitches)
                })
                .collect();
            out.sort();
            out
        }

        /// Where the note of a pitch is in the song.
        fn at(&self, pitch: u8) -> MusicalTime {
            let mut all = self.track.clips.iter().flat_map(|c| c.notes.iter().map(move |n| (c, n)));
            let (c, n) = all.find(|(_, n)| n.pitch == pitch).unwrap();
            c.start + n.start
        }
    }

    #[test]
    fn notes_played_over_a_clip_go_into_it() {
        let mut r = Rig::new();
        let old = r.clip(4, 8, &[(60, B * 4, B)]);
        r.play(0, 16, &[(64, B * 5, B), (67, B * 7, B)]);
        assert_eq!(r.clips(), [(4, 8, vec![60, 64, 67])]);
        assert_eq!(r.track.clips[0].id, old);
        assert_eq!((r.at(64), r.at(67)), (B * 5, B * 7));
        assert!(r.track.midi_takes.is_empty());
    }

    #[test]
    fn a_clip_grows_to_hold_what_is_played_past_its_end() {
        let mut r = Rig::new();
        r.clip(0, 4, &[(60, B * 0, B)]);
        r.play(0, 12, &[(62, B * 3, B * 3)]);
        assert_eq!(r.clips(), [(0, 8, vec![60, 62])], "held over the end, to the next bar");
        r.play(4, 16, &[(64, B * 10, B)]);
        assert_eq!(r.clips(), [(0, 12, vec![60, 62, 64])]);
        // As far as the clip after it, and no further.
        r.clip(14, 16, &[]);
        r.play(8, 14, &[(65, B * 13, B * 2)]);
        assert_eq!(r.clips(), [(0, 14, vec![60, 62, 64, 65]), (14, 16, vec![])]);
    }

    #[test]
    fn a_note_let_go_a_little_late_does_not_make_the_clip_longer() {
        let mut r = Rig::new();
        r.clip(0, 4, &[]);
        r.play(0, 5, &[(60, B * 3, B + NEAR - T)]);
        assert_eq!(r.clips(), [(0, 4, vec![60])]);
    }

    #[test]
    fn a_note_a_little_before_a_clip_begins_with_it() {
        let mut r = Rig::new();
        r.clip(4, 8, &[]);
        r.play(2, 8, &[(60, B * 4 - NEAR + T, B)]);
        assert_eq!(r.clips(), [(4, 8, vec![60])]);
        assert_eq!(r.at(60), B * 4);
    }

    #[test]
    fn what_is_played_before_a_clip_is_a_clip_up_to_it() {
        let mut r = Rig::new();
        r.clip(4, 8, &[(60, B * 4, B)]);
        r.play(1, 8, &[(62, B * 2, B), (64, B * 6, B)]);
        assert_eq!(r.clips(), [(1, 4, vec![62]), (4, 8, vec![60, 64])]);
        assert_eq!((r.at(62), r.at(64)), (B * 2, B * 6));
    }

    #[test]
    fn what_is_played_where_nothing_is_heard_is_a_clip_of_its_own() {
        let mut r = Rig::new();
        r.clip(0, 4, &[]);
        let muted = r.clip(8, 12, &[]);
        r.track.clips.find_mut(|c| c.id == muted).unwrap().muted = true;
        r.play(4, 8, &[(60, B * 5, B)]);
        r.play(8, 12, &[(62, B * 9, B)]);
        assert_eq!(
            r.clips(),
            [(0, 4, vec![]), (4, 8, vec![60]), (8, 12, vec![]), (8, 12, vec![62])]
        );
    }

    #[test]
    fn replacing_takes_out_what_was_there_where_something_was_played() {
        let mut r = Rig::new();
        let notes: Vec<_> = (0..8).map(|k| (60 + k as u8, B * k, B)).collect();
        r.clip(0, 8, &notes);
        // From a little after the third beat to a little into the sixth.
        r.replace(0, 8, &[(80, B * 2 + T * 90, B), (81, B * 3, B * 2 + T * 90)]);
        assert_eq!(r.clips(), [(0, 8, vec![60, 61, 65, 66, 67, 80, 81])]);
        // Nothing played is nothing replaced.
        r.replace(0, 8, &[]);
        assert_eq!(r.clips()[0].2.len(), 7);
    }

    #[test]
    fn a_note_held_into_what_is_replaced_ends_there() {
        let mut r = Rig::new();
        r.clip(0, 8, &[(60, B * 0, B * 8)]);
        r.replace(0, 8, &[(72, B * 4, B)]);
        let held = r.track.clips[0].notes.iter().find(|n| n.pitch == 60).unwrap();
        assert_eq!(held.len, B * 4);
    }

    #[test]
    fn a_track_beside_another_sounds_as_it_does_and_shares_no_number_with_it() {
        let mut ids = IdAlloc::new();
        let mut t = Track::new(ids.track(), TrackKind::Audio, "Voice".into());
        t.arm = true;
        t.gain_db = -3.0;
        t.fx.push(PluginInstance::new(
            ids.processor(),
            PluginRef::Builtin(BuiltinId::Gain),
        ));
        let target = AutomationTarget::PluginParam { processor: t.fx[0].id, param: 0 };
        t.lanes.push(AutomationLane::new(ids.lane(), target, 0.5));
        t.clips.push(Clip::new(ids.clip(), B, B));
        let two = t.beside("Voice 2".into(), &mut ids);
        assert_eq!((two.name.as_str(), two.arm, two.gain_db), ("Voice 2", false, -3.0));
        assert!(two.clips.is_empty());
        assert_ne!(two.id, t.id);
        assert_ne!(two.fx[0].id, t.fx[0].id);
        assert_ne!(two.lanes[0].id, t.lanes[0].id);
        let of = |t: &Track| match t.lanes[0].target {
            AutomationTarget::PluginParam { processor, .. } => processor,
            _ => unreachable!(),
        };
        assert_eq!((of(&t), of(&two)), (t.fx[0].id, two.fx[0].id));
    }
}
