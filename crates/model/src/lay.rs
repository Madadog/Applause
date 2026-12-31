//! **Laying one take over another** — what a recording, or choosing a take,
//! does to what is on the timeline already.
//!
//! One rule: *a take is heard over its own length*. Whatever it lies over is cut
//! at its edges; the piece under it is kept as an alternate of it, and the
//! pieces either side go on being heard. So a bar punched into a long take
//! leaves the rest of the take playing, and choosing the old one again over that
//! bar puts back that bar.
//!
//! A clip that is cut takes its other takes with it: they are cut at the same
//! place, and each side has its own group. Everything that can be chosen over a
//! stretch is therefore as long as the stretch, or inside it.
//!
//! These work on a [`Track`], and [`Track::replacing`] says what changed as one
//! [`TakeCommand::Replace`].

use std::sync::Arc;

use applause_time::MusicalTime;
use serde::{Deserialize, Serialize};

use crate::clip::{AudioClip, Clip, ClipCommon};
use crate::ids::{ClipId, CompId, IdAlloc, TrackId};
use crate::list::List;
use crate::note::Note;
use crate::takes::TakeCommand;
use crate::track::Track;

/// Less than this over an edge is not over it. Passes round a loop begin and end
/// where the samples fell, a tick or two apart, and nobody wants the difference.
const SLACK: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 32);

/// Where a place in the song is, in samples of the project's rate.
pub type Samples<'a> = &'a dyn Fn(MusicalTime) -> u64;

/// A clip of either kind, for a command that takes both.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum AnyClip {
    Midi(Box<Clip>),
    Audio(Box<AudioClip>),
}

impl AnyClip {
    pub fn id(&self) -> ClipId {
        match self {
            AnyClip::Midi(c) => c.id,
            AnyClip::Audio(c) => c.id,
        }
    }
}

/// A clip, and whether it is on the timeline or an alternate of one that is.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Put {
    pub clip: AnyClip,
    pub live: bool,
}

trait Piece: ClipCommon + Clone + PartialEq {
    fn span(&self) -> (MusicalTime, MusicalTime);
    /// Cut it at `at`, which is inside it: this is the left of it, and what
    /// comes back the right.
    fn cut(&mut self, at: MusicalTime, id: ClipId, samples: Samples) -> Self;
    fn any(&self) -> AnyClip;
}

impl Piece for Clip {
    fn span(&self) -> (MusicalTime, MusicalTime) {
        (self.start, self.start + self.len)
    }

    fn cut(&mut self, at: MusicalTime, id: ClipId, _: Samples) -> Self {
        let head = at - self.start;
        // By where they begin: one held over the cut ends with the left side.
        let (first, mut rest): (Vec<Note>, Vec<Note>) =
            (self.notes.iter().cloned()).partition(|n| n.start < head);
        rest.iter_mut().for_each(|n| n.start -= head);
        let part = |by, notes: &[Note]| (self.made.as_ref()).map(|m| Box::new(m.part(self, by, notes)));
        let (left, made) = (part(MusicalTime::ZERO, &first), part(head, &rest));
        // Each side has other notes than those it had them in common with.
        self.link = None;
        let right = Clip {
            id,
            start: at,
            len: self.len - head,
            notes: rest,
            made,
            ..self.clone()
        };
        (self.len, self.notes, self.made) = (head, first, left);
        right
    }

    fn any(&self) -> AnyClip {
        AnyClip::Midi(Box::new(self.clone()))
    }
}

impl Piece for AudioClip {
    fn span(&self) -> (MusicalTime, MusicalTime) {
        (self.start, self.start + self.len)
    }

    fn cut(&mut self, at: MusicalTime, id: ClipId, samples: Samples) -> Self {
        let (from, to) = self.span();
        let right = AudioClip {
            id,
            start: at,
            len: to - at,
            offset_samples: self.offset_of(at, to, samples),
            // A fade where they join would be a gap.
            fade_in: MusicalTime::ZERO,
            ..self.clone()
        };
        self.offset_samples = self.offset_of(from, at, samples);
        self.len = at - from;
        self.fade_out = MusicalTime::ZERO;
        right
    }

    fn any(&self) -> AnyClip {
        AnyClip::Audio(Box::new(self.clone()))
    }
}

/// Whether `c` goes on for more than `slack` on both sides of `at`.
fn astride<T: Piece>(c: &T, at: MusicalTime, slack: MusicalTime) -> bool {
    let (from, to) = c.span();
    from + slack < at && at + slack < to
}

fn overlap<T: Piece>(c: &T, (from, to): (MusicalTime, MusicalTime)) -> MusicalTime {
    let (a, b) = c.span();
    b.min(to) - a.max(from)
}

/// Cut the live clip `clip` at `at`, and its alternates with it. The right side
/// of it is `right`.
fn cut_group<T: Piece>(
    live: &mut List<T>,
    stash: &mut List<T>,
    (clip, right): (ClipId, ClipId),
    at: MusicalTime,
    slack: MusicalTime,
    ids: &mut IdAlloc,
    samples: Samples,
) {
    let Some(i) = live.iter().position(|c| c.id() == clip) else {
        return;
    };
    let mut tail = live[i].cut(at, right, samples);
    if let Some(group) = live[i].comp() {
        let other = ids.comp();
        let mut tails = Vec::new();
        for c in stash.filter_mut(|c| c.comp() == Some(group)) {
            let (from, to) = c.span();
            if astride(c, at, slack) {
                let mut t = c.cut(at, ids.clip(), samples);
                t.set_comp(Some(other));
                tails.push(t);
            } else if at - from <= to - at {
                c.set_comp(Some(other));
            }
        }
        stash.extend(tails);
        let mates = |g: CompId| stash.iter().any(|c| c.comp() == Some(g)).then_some(g);
        live[i].set_comp(mates(group));
        tail.set_comp(mates(other));
    }
    live.insert(i + 1, tail);
}

/// Have the live clip `clip` heard over its own length. What was heard there is
/// one more take of it, or with `instead` gone.
fn lay_in<T: Piece>(
    live: &mut List<T>,
    stash: &mut List<T>,
    clip: ClipId,
    instead: bool,
    ids: &mut IdAlloc,
    samples: Samples,
) {
    let Some(i) = live.iter().position(|c| c.id() == clip) else {
        return;
    };
    let mut new = Arc::unwrap_or_clone(live.remove(i));
    // Its group is that of what it is put over, which may be cut from the one it
    // was in.
    new.set_comp(None);
    let span = new.span();
    for at in [span.0, span.1] {
        let over: Vec<ClipId> = (live.iter())
            .filter(|c| overlap(*c, span) > SLACK && astride(*c, at, SLACK))
            .map(|c| c.id())
            .collect();
        for id in over {
            let right = ids.clip();
            cut_group(live, stash, (id, right), at, SLACK, ids, samples);
        }
    }
    let (under, rest) = std::mem::take(live).parted(|c| overlap(c, span) > SLACK);
    *live = rest;
    if !under.is_empty() {
        // One group of all there is here. The one already there, so that a third
        // pass joins the first two.
        let had = under.iter().rev().find_map(|c| c.comp());
        let group = had.unwrap_or_else(|| ids.comp());
        for mut c in under {
            c.unlink();
            if let Some(was) = c.comp() {
                let mates = stash.filter_mut(|c| c.comp() == Some(was));
                mates.for_each(|c| c.set_comp(Some(group)));
            }
            c.set_comp(Some(group));
            if !instead {
                stash.push(c);
            }
        }
        // By itself, where all there was has gone.
        let mates = stash.iter().any(|c| c.comp() == Some(group));
        new.set_comp(mates.then_some(group));
    }
    live.push(new);
}

/// Throw the live clip `clip` away, and have what was under it heard again: the
/// alternates of it, from the one after it, that do not lie over one another.
fn unlay_in<T: Piece>(live: &mut List<T>, stash: &mut List<T>, clip: ClipId, ids: &mut IdAlloc) {
    let Some(i) = live.iter().position(|c| c.id() == clip) else {
        return;
    };
    let Some(group) = live[i].comp() else {
        return;
    };
    live.remove(i);
    let (mates, others) = std::mem::take(stash).parted(|c| c.comp() == Some(group));
    *stash = others;
    let mut mates: Vec<T> = mates.into_iter().collect();
    mates.sort_by_key(|c| (c.id() < clip, c.id()));
    let mut back: Vec<T> = Vec::new();
    let mut left: Vec<T> = Vec::new();
    for mut c in mates {
        match back.iter().any(|b| overlap(b, c.span()) > SLACK) {
            true => left.push(c),
            false => {
                c.set_comp(None);
                back.push(c);
            }
        }
    }
    for mut c in left {
        // Of whichever it lies over most.
        let span = c.span();
        let Some(over) = back.iter_mut().max_by_key(|b| overlap(*b, span)) else {
            continue;
        };
        let g = over.comp().unwrap_or_else(|| ids.comp());
        over.set_comp(Some(g));
        c.set_comp(Some(g));
        stash.push(c);
    }
    for (k, c) in back.into_iter().enumerate() {
        live.insert((i + k).min(live.len()), c);
    }
}

/// What makes `was` into `now`, of one kind of clip.
fn changes<T: Piece>(was: [&List<T>; 2], now: [&List<T>; 2], gone: &mut Vec<ClipId>, put: &mut Vec<Put>) {
    let still = |id| now.iter().flat_map(|l| l.iter()).any(|c| c.id() == id);
    let all = was.iter().flat_map(|l| l.iter());
    gone.extend(all.map(|c| c.id()).filter(|id| !still(*id)));
    for (k, live) in [(0, true), (1, false)] {
        for c in now[k] {
            if !was[k].iter().any(|w| w == c) {
                put.push(Put { clip: c.any(), live });
            }
        }
    }
}

/// `c` where it belongs: in place of the one with its id, or at the end.
fn put_in<T: Piece>(to: &mut List<T>, from: &mut List<T>, c: &T) {
    from.retain(|o| o.id() != c.id());
    match to.iter().position(|o| o.id() == c.id()) {
        Some(i) => drop(to.replace(i, c.clone())),
        None => to.push(c.clone()),
    }
}

impl Track {
    /// Have the clip `clip`, which is on the timeline, heard over its own
    /// length, as the module says.
    pub fn lay(&mut self, clip: ClipId, ids: &mut IdAlloc, samples: Samples) {
        lay_in(&mut self.clips, &mut self.midi_takes, clip, false, ids, samples);
        lay_in(&mut self.audio_clips, &mut self.takes, clip, false, ids, samples);
    }

    /// The same, and what was heard there is taken away. The other takes of it
    /// are not: they are takes of this one now.
    pub fn lay_instead(&mut self, clip: ClipId, ids: &mut IdAlloc, samples: Samples) {
        lay_in(&mut self.clips, &mut self.midi_takes, clip, true, ids, samples);
        lay_in(&mut self.audio_clips, &mut self.takes, clip, true, ids, samples);
    }

    /// Have the clip `clip`, which is on the timeline, be one more take of what
    /// is there, which goes on being heard. Where nothing is there for all its
    /// length it is [laid](Self::lay) over it.
    pub fn lay_aside(&mut self, clip: ClipId, ids: &mut IdAlloc, samples: Samples) {
        fn aside<T: Piece>(live: &mut List<T>, stash: &mut List<T>, clip: ClipId, ids: &mut IdAlloc) {
            let Some(i) = live.iter().position(|c| c.id() == clip) else {
                return;
            };
            let (from, to) = live[i].span();
            let holds = |c: &T| c.id() != clip && overlap(c, (from, to)) + SLACK >= to - from;
            let Some(over) = live.find_mut(holds) else {
                return;
            };
            let group = over.comp().unwrap_or_else(|| ids.comp());
            over.set_comp(Some(group));
            let mut new = Arc::unwrap_or_clone(live.remove(i));
            new.set_comp(Some(group));
            stash.push(new);
        }
        aside(&mut self.clips, &mut self.midi_takes, clip, ids);
        aside(&mut self.audio_clips, &mut self.takes, clip, ids);
        self.lay(clip, ids, samples);
    }

    /// Cut a clip on the timeline in two, with every other take of it: each side
    /// can then be chosen by itself. The right side of it is `right`.
    pub fn cut(
        &mut self,
        (clip, right): (ClipId, ClipId),
        at: MusicalTime,
        ids: &mut IdAlloc,
        samples: Samples,
    ) {
        let none = MusicalTime::ZERO;
        let inside = |(from, to)| from < at && at < to;
        if (self.clips.iter()).any(|c| c.id == clip && inside(c.span())) {
            let (live, stash) = (&mut self.clips, &mut self.midi_takes);
            cut_group(live, stash, (clip, right), at, none, ids, samples);
        }
        if (self.audio_clips.iter()).any(|c| c.id == clip && inside(c.span())) {
            let (live, stash) = (&mut self.audio_clips, &mut self.takes);
            cut_group(live, stash, (clip, right), at, none, ids, samples);
        }
    }

    /// Hear the alternate `take` over its own length. If it is as long as the one
    /// that is heard it only changes places with it, and this says in which
    /// group, for a [`TakeCommand::Select`]; otherwise the track is changed.
    pub fn choose(&mut self, take: ClipId, ids: &mut IdAlloc, samples: Samples) -> Option<CompId> {
        fn of<T: Piece>(live: &mut List<T>, stash: &mut List<T>, take: ClipId) -> Chosen {
            let Some(i) = stash.iter().position(|c| c.id() == take) else {
                return Chosen::No;
            };
            let Some(group) = stash[i].comp() else {
                return Chosen::No;
            };
            let (from, to) = stash[i].span();
            let same = |a: MusicalTime, b: MusicalTime| a - b <= SLACK && b - a <= SLACK;
            let swaps = live.iter().any(|c| {
                let (a, b) = c.span();
                c.comp() == Some(group)
                    && (overlap(c, (from, to)) <= SLACK || same(a, from) && same(b, to))
            });
            if swaps {
                return Chosen::Swaps(group);
            }
            live.push(stash.remove(i));
            Chosen::Lies
        }
        let mut chosen = of(&mut self.clips, &mut self.midi_takes, take);
        if matches!(chosen, Chosen::No) {
            chosen = of(&mut self.audio_clips, &mut self.takes, take);
        }
        match chosen {
            Chosen::Swaps(group) => return Some(group),
            Chosen::Lies => self.lay(take, ids, samples),
            Chosen::No => {}
        }
        None
    }

    /// Hear only what is between `from` and `to` of the alternate `take`. The
    /// rest of it goes on being one, and so does what was heard there.
    pub fn choose_part(
        &mut self,
        take: ClipId,
        (from, to): (MusicalTime, MusicalTime),
        ids: &mut IdAlloc,
        samples: Samples,
    ) {
        /// Put that part of it on the timeline, by itself.
        fn of<T: Piece>(
            live: &mut List<T>,
            stash: &mut List<T>,
            take: ClipId,
            (from, to): (MusicalTime, MusicalTime),
            ids: &mut IdAlloc,
            samples: Samples,
        ) -> Option<ClipId> {
            let i = stash.iter().position(|c| c.id() == take)?;
            stash[i].comp()?;
            if overlap(&stash[i], (from, to)) <= SLACK {
                return None;
            }
            let mut part = Arc::unwrap_or_clone(stash.remove(i));
            if astride(&part, from, SLACK) {
                let right = part.cut(from, ids.clip(), samples);
                stash.push(std::mem::replace(&mut part, right));
            }
            if astride(&part, to, SLACK) {
                stash.push(part.cut(to, ids.clip(), samples));
            }
            let id = part.id();
            live.push(part);
            Some(id)
        }
        let span = (from, to);
        let midi = of(&mut self.clips, &mut self.midi_takes, take, span, ids, samples);
        let audio = || of(&mut self.audio_clips, &mut self.takes, take, span, ids, samples);
        if let Some(part) = midi.or_else(audio) {
            self.lay(part, ids, samples);
        }
    }

    /// Throw away the take that is heard, and hear what was under it.
    pub fn unlay(&mut self, clip: ClipId, ids: &mut IdAlloc) {
        unlay_in(&mut self.clips, &mut self.midi_takes, clip, ids);
        unlay_in(&mut self.audio_clips, &mut self.takes, clip, ids);
    }

    /// The command that makes the clips and takes of `was` into this track's.
    /// `None` if they are the same.
    pub fn replacing(&self, was: &Track) -> Option<TakeCommand> {
        let (mut gone, mut put) = (Vec::new(), Vec::new());
        changes(
            [&was.clips, &was.midi_takes],
            [&self.clips, &self.midi_takes],
            &mut gone,
            &mut put,
        );
        changes(
            [&was.audio_clips, &was.takes],
            [&self.audio_clips, &self.takes],
            &mut gone,
            &mut put,
        );
        let track: TrackId = self.id;
        let any = !(gone.is_empty() && put.is_empty());
        any.then_some(TakeCommand::Replace { track, gone, put })
    }

    /// Shared by `apply` and `fold` of [`TakeCommand::Replace`].
    pub(crate) fn replace(&mut self, gone: &[ClipId], put: &[Put]) {
        let stays = |id: &ClipId| !gone.contains(id);
        self.clips.retain(|c| stays(&c.id));
        self.midi_takes.retain(|c| stays(&c.id));
        self.audio_clips.retain(|c| stays(&c.id));
        self.takes.retain(|c| stays(&c.id));
        for p in put {
            match (&p.clip, p.live) {
                (AnyClip::Midi(c), true) => put_in(&mut self.clips, &mut self.midi_takes, &**c),
                (AnyClip::Midi(c), false) => put_in(&mut self.midi_takes, &mut self.clips, &**c),
                (AnyClip::Audio(c), true) => put_in(&mut self.audio_clips, &mut self.takes, &**c),
                (AnyClip::Audio(c), false) => put_in(&mut self.takes, &mut self.audio_clips, &**c),
            }
        }
    }
}

enum Chosen {
    /// There is no such take.
    No,
    /// It changes places with the one heard.
    Swaps(CompId),
    /// It is on the timeline now, over whatever is there.
    Lies,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::AudioSource;
    use crate::document::Document;
    use crate::track::{TrackCommand, TrackKind};

    const B: MusicalTime = MusicalTime::BEAT;

    fn at(t: MusicalTime) -> u64 {
        t.0 as u64
    }

    fn audio(id: u64, from: i64, to: i64) -> AudioClip {
        AudioClip::new(ClipId(id), AudioSource::Take(id), B * from, B * (to - from), 0)
    }

    struct Rig {
        doc: Document,
        ids: IdAlloc,
    }

    impl Rig {
        fn new() -> Self {
            let mut doc = Document::default();
            let (id, kind) = (TrackId(1), TrackKind::Audio);
            doc.apply(TrackCommand::Add { id, kind, name: "t".into() });
            let mut ids = IdAlloc::new();
            // Out of the way of the numbers the tests give.
            for _ in 0..100 {
                ids.clip();
            }
            Self { doc, ids }
        }

        fn track(&self) -> &Track {
            &self.doc.tracks[0]
        }

        /// Change the track, by the command that says how, and hold that and
        /// its events to the same.
        fn with(&mut self, change: impl FnOnce(&mut Track, &mut IdAlloc)) {
            let was = self.doc.clone();
            let mut now = was.tracks[0].clone();
            change(&mut now, &mut self.ids);
            let Some(cmd) = now.replacing(&was.tracks[0]) else {
                assert_eq!(now, was.tracks[0]);
                return;
            };
            let events = self.doc.apply(cmd);
            let mut folded = was;
            events.iter().for_each(|e| folded.fold(e));
            assert_eq!(folded, self.doc);
            let sorted = |t: &Track| {
                let mut t = t.clone();
                t.audio_clips.sort_by_key(|c| c.id);
                t.takes.sort_by_key(|c| c.id);
                t
            };
            assert_eq!(sorted(self.track()), sorted(&now));
            // Nothing has a group to itself, and no group is without one heard.
            let t = self.track();
            for c in &t.takes {
                assert_eq!(t.audio_clips.iter().filter(|l| l.comp == c.comp).count(), 1, "{t:#?}");
            }
            for c in t.audio_clips.iter().filter(|c| c.comp.is_some()) {
                assert!(t.takes.iter().any(|s| s.comp == c.comp), "{t:#?}");
            }
        }

        fn record(&mut self, id: u64, from: i64, to: i64) {
            self.with(|t, ids| {
                t.audio_clips.push(audio(id, from, to));
                t.lay(ClipId(id), ids, &at);
            });
        }

        fn choose(&mut self, take: ClipId) {
            let mut swaps = None;
            self.with(|t, ids| swaps = t.choose(take, ids, &at));
            if let Some(comp) = swaps {
                let track = TrackId(1);
                self.doc.apply(TakeCommand::Select { track, comp, take });
            }
        }

        /// What is heard: which recording, and which beats of it, from where.
        fn heard(&self) -> Vec<(u64, i64, i64)> {
            heard(&self.track().audio_clips)
        }

        fn stashed(&self) -> Vec<(u64, i64, i64)> {
            heard(&self.track().takes)
        }
    }

    fn heard(clips: &List<AudioClip>) -> Vec<(u64, i64, i64)> {
        let mut out: Vec<_> = clips
            .iter()
            .map(|c| {
                let AudioSource::Take(n) = c.source else { unreachable!() };
                // Whatever was cut off it, it plays the same of its recording at
                // the same place: these were all recorded from their beginning.
                (n, c.start.0 / B.0, (c.start + c.len).0 / B.0)
            })
            .collect();
        out.sort_by_key(|c| (c.1, c.0));
        out
    }

    #[test]
    fn a_punch_leaves_the_rest_of_the_take_under_it_playing() {
        let mut r = Rig::new();
        r.record(1, 0, 8);
        r.record(2, 4, 6);
        assert_eq!(r.heard(), [(1, 0, 4), (2, 4, 6), (1, 6, 8)]);
        assert_eq!(r.stashed(), [(1, 4, 6)], "and what it was put over can be chosen again");
        let last = r.track().audio_clips.iter().find(|c| c.start == B * 6).unwrap();
        assert_eq!(last.offset_samples, at(B * 6) as i64, "from as far into the recording");
        let old = r.track().takes[0].id;
        r.choose(old);
        assert_eq!(r.heard(), [(1, 0, 4), (1, 4, 6), (1, 6, 8)]);
        assert_eq!(r.stashed(), [(2, 4, 6)]);
    }

    #[test]
    fn passes_round_a_loop_are_takes_of_one_stretch() {
        let mut r = Rig::new();
        for id in 1..=3 {
            r.record(id, 0, 4);
        }
        // A few ticks out, as they are when a beat is not a whole number of
        // samples.
        r.with(|t, ids| {
            let mut c = audio(4, 0, 4);
            (c.start, c.len) = (MusicalTime(2), c.len - MusicalTime(5));
            t.audio_clips.push(c);
            t.lay(ClipId(4), ids, &at);
        });
        assert_eq!(r.track().audio_clips.len(), 1);
        assert_eq!(r.track().takes.len(), 3);
        // The last is stopped half way: the one before it plays on.
        r.record(5, 0, 2);
        assert_eq!(r.track().audio_clips.len(), 2);
        assert_eq!(r.stashed().iter().filter(|c| c.1 == 0).count(), 4);
        assert_eq!(r.stashed().iter().filter(|c| c.1 == 2).count(), 3);
    }

    #[test]
    fn a_punch_that_replaces_leaves_the_rest_and_the_other_takes() {
        let mut r = Rig::new();
        r.record(1, 0, 8);
        r.record(2, 0, 8);
        r.with(|t, ids| {
            t.audio_clips.push(audio(3, 4, 6));
            t.lay_instead(ClipId(3), ids, &at);
        });
        assert_eq!(r.heard(), [(2, 0, 4), (3, 4, 6), (2, 6, 8)]);
        assert_eq!(r.stashed(), [(1, 0, 4), (1, 4, 6), (1, 6, 8)]);
        // Over what has no other takes, there is nothing to choose from after.
        let mut r = Rig::new();
        r.record(1, 0, 8);
        r.with(|t, ids| {
            t.audio_clips.push(audio(2, 4, 6));
            t.lay_instead(ClipId(2), ids, &at);
        });
        assert_eq!(r.heard(), [(1, 0, 4), (2, 4, 6), (1, 6, 8)]);
        assert!(r.stashed().is_empty());
    }

    #[test]
    fn a_take_laid_aside_can_be_chosen_and_is_not_heard() {
        let mut r = Rig::new();
        r.record(1, 0, 4);
        r.record(2, 0, 4);
        r.with(|t, ids| {
            t.audio_clips.push(audio(3, 0, 1));
            t.lay_aside(ClipId(3), ids, &at);
        });
        assert_eq!(r.heard(), [(2, 0, 4)]);
        assert!(r.stashed().contains(&(3, 0, 1)));
        r.choose(ClipId(3));
        assert_eq!(r.heard(), [(3, 0, 1), (2, 1, 4)]);
    }

    #[test]
    fn a_take_over_several_clips_can_be_swapped_for_any_of_them() {
        let mut r = Rig::new();
        r.record(1, 0, 2);
        r.record(2, 3, 6);
        r.record(3, 0, 8);
        assert_eq!(r.heard(), [(3, 0, 8)]);
        assert_eq!(r.stashed(), [(1, 0, 2), (2, 3, 6)]);
        r.choose(ClipId(2));
        assert_eq!(r.heard(), [(3, 0, 3), (2, 3, 6), (3, 6, 8)]);
        assert_eq!(r.stashed(), [(1, 0, 2), (3, 3, 6)]);
        r.choose(ClipId(1));
        assert_eq!(r.heard(), [(1, 0, 2), (3, 2, 3), (2, 3, 6), (3, 6, 8)]);
    }

    #[test]
    fn a_take_thrown_away_gives_back_all_it_was_over() {
        let mut r = Rig::new();
        r.record(1, 0, 2);
        r.record(2, 3, 6);
        r.record(3, 0, 8);
        r.with(|t, ids| t.unlay(ClipId(3), ids));
        assert_eq!(r.heard(), [(1, 0, 2), (2, 3, 6)]);
        assert!(r.stashed().is_empty());
    }

    #[test]
    fn a_clip_cut_in_two_has_its_takes_on_both_sides() {
        let mut r = Rig::new();
        r.record(1, 0, 4);
        r.record(2, 0, 4);
        r.with(|t, ids| {
            let right = ids.clip();
            t.cut((ClipId(2), right), B, ids, &at);
        });
        assert_eq!(r.heard(), [(2, 0, 1), (2, 1, 4)]);
        assert_eq!(r.stashed(), [(1, 0, 1), (1, 1, 4)]);
        let right = r.track().takes.iter().find(|c| c.start == B).unwrap().id;
        r.choose(right);
        assert_eq!(r.heard(), [(2, 0, 1), (1, 1, 4)]);
    }

    #[test]
    fn notes_are_cut_by_where_they_begin() {
        let mut t = Track::new(TrackId(1), TrackKind::Midi, "t".into());
        let mut ids = IdAlloc::new();
        let mut old = Clip::new(ids.clip(), MusicalTime::ZERO, B * 8);
        for k in 0..8 {
            old.notes.push(Note {
                expression: Default::default(),
                id: ids.note(),
                pitch: 60 + k as u8,
                start: B * k,
                len: B * 2,
                velocity: 0.8,
            });
        }
        t.clips.push(old);
        let new = Clip::new(ids.clip(), B * 2, B * 2);
        let id = new.id;
        t.clips.push(new);
        t.lay(id, &mut ids, &at);
        let of = |start: MusicalTime| {
            let c = t.clips.iter().find(|c| c.start == start).unwrap();
            c.notes.iter().map(|n| (n.pitch, n.start.0 / B.0)).collect::<Vec<_>>()
        };
        assert_eq!(of(MusicalTime::ZERO), [(60, 0), (61, 1)]);
        assert_eq!(of(B * 4), [(64, 0), (65, 1), (66, 2), (67, 3)]);
        assert_eq!(t.midi_takes[0].notes.len(), 2);
    }

    #[test]
    fn a_part_of_a_take_is_heard_and_the_rest_of_it_is_still_a_take() {
        let mut rig = Rig::new();
        // Three passes over the same eight beats; the last is heard.
        for id in [1, 2, 3] {
            rig.record(id, 0, 8);
        }
        rig.with(|t, ids| t.choose_part(ClipId(1), (B * 2, B * 4), ids, &at));
        let heard = |rig: &Rig| {
            let clips = rig.track().audio_clips.iter();
            let mut v: Vec<_> = clips.map(|c| (c.start.0 / B.0, c.len.0 / B.0, c.source.clone())).collect();
            v.sort_by_key(|(at, ..)| *at);
            v
        };
        let take = AudioSource::Take;
        assert_eq!(heard(&rig), [(0, 2, take(3)), (2, 2, take(1)), (4, 4, take(3))]);
        // Two others over each of the three.
        assert_eq!(rig.track().takes.len(), 6);
        for c in &rig.track().audio_clips {
            let there = rig.track().takes.iter().filter(|s| s.comp == c.comp);
            assert!(there.clone().count() == 2 && there.clone().all(|s| (s.start, s.len) == (c.start, c.len)));
        }
        // And it plays what it did there.
        let part = rig.track().audio_clips.iter().find(|c| c.source == take(1)).unwrap();
        assert_eq!(part.offset_samples as i64, (B * 2).0);
        // Outside of it there is nothing to choose.
        let was = rig.track().clone();
        let id = was.takes[0].id;
        let end = was.takes[0].start + was.takes[0].len;
        rig.with(|t, ids| t.choose_part(id, (end, end + B), ids, &at));
        assert_eq!(*rig.track(), was);
    }
}
