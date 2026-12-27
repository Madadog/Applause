//! **The selection** — one value, all kinds at once.
//!
//! There is one [`Selection`], it holds every kind simultaneously, its
//! fields are private so nothing can grow a mirror of them, and everything that
//! removes something from the document ends at one [`Selection::prune`].
//!
//! # Notes and points hang off their clip
//!
//! A [`NoteId`] is unique across the project, so `notes` could have been a flat
//! set — but every note gesture needs the clip anyway (positions are
//! clip-local, and the commands name the track and clip), and grouping means
//! "the notes selected in *this* clip" is a lookup rather than a filter.
//!
//! Automation breakpoints have no identity in the model at all: a point *is* a
//! position on a curve ([`applause_model::curve::BreakpointCurve`]). So a
//! selected point is `(lane, tick)`, and moving one is remove-then-set — which
//! is what the commands already do. The consequence to know about: a point's
//! identity changes when it moves, so a gesture that moves points re-selects
//! them at their new positions rather than carrying ids through.
//!
//! # A stretch of a lane
//!
//! Beside its points a lane can have a **stretch of time** selected
//! ([`LaneRange`]): what is dragged out over empty lane, and what lifting a
//! phrase, tilting it, filling it with a shape or copying it works on. There is
//! one at a time, and the points inside it are selected with it.
//!
//! # A stretch of the song
//!
//! The arrangement can have a **stretch of time** selected too ([`Selection::span`]):
//! what a rubber band over the tracks leaves behind, beside the clips it
//! caught. It belongs to the selected tracks — or to the whole song, for the
//! verbs that move time itself — and it is what "loop this", "repeat this" and
//! "cut this out of the song" mean when there is one. Picking a clip by itself
//! puts it away.
//!
//! # The master channel
//!
//! It can be picked, by itself: picking it lets go of the tracks, and picking a
//! track of it. It is **not** among [`Selection::tracks`], nor is it
//! [`Selection::track`], because nearly every verb that asks for those means a
//! row of the arrangement, with clips and a place among the others, and to all
//! of them the master picked is no track picked. The verbs that are about what a
//! strip *holds* (its chain, its lanes) ask for [`Selection::strip`].

use std::collections::{BTreeMap, BTreeSet};

use applause_model::document::Document;
use applause_model::ids::{ClipId, LaneId, MarkerId, NoteId, TrackId};
use applause_time::MusicalTime;

use crate::id_set::IdSet;

/// One selected automation breakpoint: which lane, and where on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PointRef {
    pub track: TrackId,
    pub lane: LaneId,
    pub at: MusicalTime,
}

/// A stretch of one lane: `from` up to `to`, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneRange {
    pub track: TrackId,
    pub lane: LaneId,
    pub from: MusicalTime,
    pub to: MusicalTime,
}

impl LaneRange {
    /// From whichever end is earlier to whichever is later.
    pub fn new(track: TrackId, lane: LaneId, a: MusicalTime, b: MusicalTime) -> Self {
        Self {
            track,
            lane,
            from: a.min(b),
            to: a.max(b),
        }
    }

    pub fn len(&self) -> MusicalTime {
        self.to - self.from
    }

    pub fn is_empty(&self) -> bool {
        self.to <= self.from
    }

    pub fn contains(&self, at: MusicalTime) -> bool {
        self.from <= at && at <= self.to
    }
}

/// What is selected, across every surface at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    tracks: IdSet<TrackId>,
    /// The master channel is picked, and so no track is.
    master: bool,
    clips: IdSet<ClipId>,
    /// Per clip, because a note gesture needs its clip regardless.
    notes: BTreeMap<ClipId, IdSet<NoteId>>,
    /// Per lane, by position — breakpoints have no ids.
    points: BTreeMap<LaneId, BTreeSet<MusicalTime>>,
    /// The stretch of a lane that is selected, if one is.
    range: Option<LaneRange>,
    /// The stretch of the song that is selected, if one is: from, to.
    span: Option<(MusicalTime, MusicalTime)>,
    markers: IdSet<MarkerId>,
    /// Whether a track was the last thing picked, for itself and not for a
    /// clip on it — see [`Self::track_was_last`].
    track_last: bool,
    /// The same of a marker.
    marker_last: bool,
    /// What a run of tracks or of clips is counted from: the last one picked
    /// by itself — see [`crate::ops::reach`].
    from: (Option<TrackId>, Option<ClipId>),
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    // -- reads ------------------------------------------------------------
    //
    // Accessors, not fields: an action asks the selection a question and never
    // holds a copy of the answer. That is the rule `arrange_selection_size`
    // broke.

    pub fn tracks(&self) -> &IdSet<TrackId> {
        &self.tracks
    }

    pub fn clips(&self) -> &IdSet<ClipId> {
        &self.clips
    }

    pub fn markers(&self) -> &IdSet<MarkerId> {
        &self.markers
    }

    /// The notes selected in one clip.
    pub fn notes(&self, clip: ClipId) -> Option<&IdSet<NoteId>> {
        self.notes.get(&clip)
    }

    /// Every selected note, clip by clip.
    pub fn notes_by_clip(&self) -> impl Iterator<Item = (ClipId, &IdSet<NoteId>)> {
        self.notes.iter().map(|(c, n)| (*c, n))
    }

    pub fn note_count(&self) -> usize {
        self.notes.values().map(IdSet::len).sum()
    }

    /// The breakpoints selected on one lane, in time order.
    pub fn points(&self, lane: LaneId) -> impl Iterator<Item = MusicalTime> + '_ {
        self.points
            .get(&lane)
            .into_iter()
            .flat_map(|set| set.iter().copied())
    }

    pub fn points_by_lane(&self) -> impl Iterator<Item = (LaneId, &BTreeSet<MusicalTime>)> {
        self.points.iter().map(|(l, p)| (*l, p))
    }

    pub fn has_point(&self, lane: LaneId, at: MusicalTime) -> bool {
        self.points.get(&lane).is_some_and(|set| set.contains(&at))
    }

    pub fn point_count(&self) -> usize {
        self.points.values().map(BTreeSet::len).sum()
    }

    /// The stretch of a lane that is selected.
    pub fn range(&self) -> Option<LaneRange> {
        self.range
    }

    /// The stretch selected on `lane`, if it is on that one.
    pub fn range_on(&self, lane: LaneId) -> Option<LaneRange> {
        self.range.filter(|r| r.lane == lane)
    }

    /// The stretch of the song that is selected: where it begins and ends.
    /// Never empty and never backwards.
    pub fn span(&self) -> Option<(MusicalTime, MusicalTime)> {
        self.span
    }

    /// Nothing at all is selected.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
            && !self.master
            && self.clips.is_empty()
            && self.markers.is_empty()
            && self.notes.is_empty()
            && self.points.is_empty()
            && self.range.is_none()
            && self.span.is_none()
    }

    /// The track most actions mean by "the selected track": the last one
    /// touched.
    pub fn track(&self) -> Option<TrackId> {
        self.tracks.lead()
    }

    /// The strip most actions about a chain or a lane mean: the track, or the
    /// master channel when that is what is picked.
    pub fn strip(&self) -> Option<TrackId> {
        match self.master {
            true => Some(TrackId::MASTER),
            false => self.track(),
        }
    }

    /// Whether this strip is picked, be it a track or the master channel.
    pub fn has_strip(&self, id: TrackId) -> bool {
        match id.is_master() {
            true => self.master,
            false => self.tracks.contains(id),
        }
    }

    /// Whether a strip was picked since any clip or point was.
    ///
    /// Clicking a track's header leaves the clips selected, so the piano roll
    /// stays on what it was showing. But the header is what was clicked, and a
    /// Copy straight after it means the track.
    pub fn track_was_last(&self) -> bool {
        self.track_last && self.strip().is_some()
    }

    /// Whether a marker was the last thing picked: a Delete straight after it
    /// means the marker, though the clips are still selected.
    pub fn marker_was_last(&self) -> bool {
        self.marker_last && !self.markers.is_empty()
    }

    /// The clip most actions mean by "the selected clip".
    pub fn clip(&self) -> Option<ClipId> {
        self.clips.lead()
    }

    pub(crate) fn clip_run_from(&self) -> Option<ClipId> {
        self.from.1
    }

    // -- writes -----------------------------------------------------------

    /// One strip and no other: a track, or the master channel.
    pub fn select_track(&mut self, id: TrackId) {
        self.track_last = true;
        self.marker_last = false;
        self.master = id.is_master();
        match self.master {
            true => {
                self.tracks.clear();
                self.from.0 = None;
            }
            false => {
                self.tracks.set_only(id);
                self.from.0 = Some(id);
            }
        }
    }

    /// The tracks of `order` from where a run began up to `to`, which leads,
    /// instead of the ones selected or, with `keep`, besides them.
    pub(crate) fn run_of_tracks(&mut self, order: &[TrackId], to: TrackId, keep: bool) {
        let place = |id: TrackId| order.iter().position(|t| *t == id);
        let Some(end) = place(to) else { return };
        let from = self.from.0.and_then(place).unwrap_or(end);
        self.from.0 = Some(order[from]);
        if !keep {
            self.tracks.clear();
        }
        match from <= end {
            true => order[from..=end].iter().for_each(|t| self.add_track(*t)),
            false => (order[end..=from].iter().rev()).for_each(|t| self.add_track(*t)),
        }
        self.track_last = true;
        self.marker_last = false;
    }

    /// A run of clips and the tracks it goes over, ending with `to`, which
    /// leads.
    pub(crate) fn run_of_clips(
        &mut self,
        tracks: impl Iterator<Item = TrackId>,
        clips: impl Iterator<Item = (TrackId, ClipId)>,
        to: (TrackId, ClipId),
        keep: bool,
    ) {
        let from = self.from;
        if !keep {
            self.clips.clear();
            self.tracks.clear();
        }
        tracks.for_each(|t| self.add_track(t));
        clips.for_each(|(t, c)| self.add_clip(t, c));
        self.add_clip(to.0, to.1);
        let held = &self.clips;
        self.notes.retain(|clip, _| held.contains(*clip));
        self.from = from;
    }

    /// Another track, without saying that tracks are what is being picked: a
    /// rubber band adds the rows it crosses along with their clips.
    pub fn add_track(&mut self, id: TrackId) {
        if id.is_master() {
            return self.select_track(id);
        }
        self.master = false;
        self.tracks.insert(id);
    }

    pub fn toggle_track(&mut self, id: TrackId) {
        // There is no picking it along with others, and so none out of them.
        if id.is_master() {
            return match self.master {
                true => self.master = false,
                false => self.select_track(id),
            };
        }
        self.master = false;
        self.tracks.toggle(id);
        self.track_last = true;
        self.marker_last = false;
        self.from.0 = Some(id);
    }

    /// Select one clip and, because every clip belongs to a track, that track
    /// with it.
    pub fn select_clip(&mut self, track: TrackId, id: ClipId) {
        self.span = None;
        self.clips.set_only(id);
        // Of a clip let go of, nobody can see which notes were picked.
        self.notes.retain(|clip, _| *clip == id);
        self.master = false;
        self.tracks.set_only(track);
        self.track_last = false;
        self.marker_last = false;
        self.from = (Some(track), Some(id));
    }

    pub fn add_clip(&mut self, track: TrackId, id: ClipId) {
        self.clips.insert(id);
        self.add_track(track);
        self.track_last = false;
        self.marker_last = false;
        self.from = (Some(track), Some(id));
    }

    /// Take one clip, and its notes, out of the selection.
    pub fn drop_clip(&mut self, id: ClipId) {
        self.clips.remove(id);
        self.notes.remove(&id);
    }

    pub fn toggle_clip(&mut self, track: TrackId, id: ClipId) {
        self.track_last = false;
        self.marker_last = false;
        self.from = (Some(track), Some(id));
        match self.clips.toggle(id) {
            true => self.add_track(track),
            false => {
                self.notes.remove(&id);
            }
        }
    }

    pub fn select_note(&mut self, clip: ClipId, id: NoteId) {
        self.notes.clear();
        self.notes.entry(clip).or_default().insert(id);
    }

    pub fn add_note(&mut self, clip: ClipId, id: NoteId) {
        self.notes.entry(clip).or_default().insert(id);
    }

    pub fn toggle_note(&mut self, clip: ClipId, id: NoteId) {
        let set = self.notes.entry(clip).or_default();
        set.toggle(id);
        if set.is_empty() {
            self.notes.remove(&clip);
        }
    }

    pub fn clear_notes(&mut self) {
        self.notes.clear();
    }

    /// Drop the note selection for one clip only — what a piano-roll instance
    /// does when its own gesture starts, leaving other clips' selections alone.
    pub fn clear_notes_in(&mut self, clip: ClipId) {
        self.notes.remove(&clip);
    }

    pub fn select_point(&mut self, lane: LaneId, at: MusicalTime) {
        self.track_last = false;
        self.marker_last = false;
        self.points.clear();
        self.range = None;
        self.points.entry(lane).or_default().insert(at);
    }

    pub fn add_point(&mut self, lane: LaneId, at: MusicalTime) {
        self.track_last = false;
        self.marker_last = false;
        self.points.entry(lane).or_default().insert(at);
    }

    pub fn toggle_point(&mut self, lane: LaneId, at: MusicalTime) {
        self.track_last = false;
        self.marker_last = false;
        let set = self.points.entry(lane).or_default();
        if !set.insert(at) {
            set.remove(&at);
        }
        if set.is_empty() {
            self.points.remove(&lane);
        }
    }

    /// Let go of every point, and of the stretch they may have come with.
    pub fn clear_points(&mut self) {
        self.points.clear();
        self.range = None;
    }

    /// Re-seat a lane's point selection at new positions — what a move gesture
    /// does, since a moved breakpoint is a different breakpoint (see the module
    /// note).
    pub fn reseat_points(&mut self, lane: LaneId, at: impl IntoIterator<Item = MusicalTime>) {
        let set: BTreeSet<MusicalTime> = at.into_iter().collect();
        match set.is_empty() {
            true => {
                self.points.remove(&lane);
            }
            false => {
                self.points.insert(lane, set);
            }
        }
    }

    /// Select a stretch of a lane, and the points of `doc` inside it, instead
    /// of whatever points were selected.
    pub fn select_range(&mut self, doc: &Document, range: LaneRange) {
        self.track_last = false;
        self.marker_last = false;
        self.points.clear();
        self.range = Some(range);
        let lane = doc.track(range.track).and_then(|t| t.lane(range.lane));
        let inside: BTreeSet<MusicalTime> = lane
            .map(|l| l.curve.between(range.from, range.to))
            .unwrap_or_default()
            .iter()
            .map(|p| p.at)
            .collect();
        if !inside.is_empty() {
            self.points.insert(range.lane, inside);
        }
    }

    /// Put the stretch somewhere else without touching the points: for an
    /// edit that has moved what was in it.
    pub fn set_range(&mut self, range: Option<LaneRange>) {
        self.range = range;
    }

    /// Select a stretch of the song, from whichever end is earlier, or none.
    /// A stretch of no length is none.
    pub fn set_span(&mut self, span: Option<(MusicalTime, MusicalTime)>) {
        self.span = span
            .map(|(a, b)| (a.min(b).max(MusicalTime::ZERO), a.max(b)))
            .filter(|(a, b)| b > a);
    }

    /// The stretch goes along with clips that were moved by `delta`.
    pub fn carry_span(&mut self, delta: MusicalTime) {
        self.set_span(self.span.map(|(a, b)| (a + delta, b + delta)));
    }

    pub fn select_marker(&mut self, id: MarkerId) {
        self.markers.set_only(id);
        self.marker_last = true;
    }

    pub fn add_marker(&mut self, id: MarkerId) {
        self.markers.insert(id);
    }

    pub fn toggle_marker(&mut self, id: MarkerId) {
        self.markers.toggle(id);
        self.marker_last = true;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    // -- pruning ----------------------------------------------------------

    /// Drop everything the document no longer contains.
    ///
    /// **The one cleanup.** Every delete, every undo, every project load ends
    /// here; no panel keeps its own list to tidy. It is written against the
    /// document rather than against a delete *event* on purpose — an event
    /// subscriber has to enumerate the removal kinds, and the failure mode of
    /// missing one is a stale id that resolves to nothing and makes an action
    /// silently do nothing. Checking against what is actually there cannot miss
    /// a kind, and it is idempotent.
    ///
    /// Returns whether anything left.
    pub fn prune(&mut self, doc: &Document) -> bool {
        let mut changed = false;

        changed |= self.tracks.retain(|id| doc.track(id).is_some());

        // A clip id is unique across MIDI and audio clips, so one pass over
        // the document builds the whole live set.
        let live_clips: BTreeSet<ClipId> = doc
            .tracks
            .iter()
            .flat_map(|t| {
                let midi = t.clips.iter().map(|c| c.id);
                let audio = t.audio_clips.iter().map(|c| c.id);
                midi.chain(audio)
            })
            .collect();
        changed |= self.clips.retain(|id| live_clips.contains(&id));

        // Notes: the clip must still exist *and* still hold the note. A clip
        // that survives an undo with different contents is the case a
        // "was the clip deleted?" check would miss.
        let mut empty: Vec<ClipId> = Vec::new();
        for (clip, notes) in &mut self.notes {
            let live: BTreeSet<NoteId> = doc
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .find(|c| c.id == *clip)
                .map(|c| c.notes.iter().map(|n| n.id).collect())
                .unwrap_or_default();
            changed |= notes.retain(|id| live.contains(&id));
            if notes.is_empty() {
                empty.push(*clip);
            }
        }
        for clip in empty {
            self.notes.remove(&clip);
            changed = true;
        }

        let lane_of = |id: LaneId| doc.strips().flat_map(|t| &t.lanes).find(|l| l.id == id);
        let before = self.point_count();
        self.points.retain(|lane, points| {
            match lane_of(*lane) {
                Some(l) => points.retain(|at| l.curve.has_point(*at)),
                None => points.clear(),
            }
            !points.is_empty()
        });
        changed |= self.point_count() != before;
        if let Some(r) = self.range {
            let there = doc.track(r.track).is_some_and(|t| t.lane(r.lane).is_some());
            if !there {
                self.range = None;
                changed = true;
            }
        }

        changed |= self
            .markers
            .retain(|id| doc.markers.iter().any(|m| m.id == id));

        changed
    }

    /// Nothing selected names anything the document does not have. The
    /// post-condition of [`prune`](Self::prune), asserted directly by the
    /// property tests so a future edit to `prune` cannot quietly weaken it.
    pub fn dangling(&self, doc: &Document) -> Vec<String> {
        let mut bad = Vec::new();
        for id in self.tracks.iter() {
            if doc.track(id).is_none() {
                bad.push(format!("track {id}"));
            }
        }
        for id in self.clips.iter() {
            let found = doc.tracks.iter().any(|t| {
                t.clips.iter().any(|c| c.id == id) || t.audio_clips.iter().any(|c| c.id == id)
            });
            if !found {
                bad.push(format!("clip {id}"));
            }
        }
        for (clip, notes) in &self.notes {
            if notes.is_empty() {
                bad.push(format!("empty note set for clip {clip}"));
            }
            for id in notes.iter() {
                let found = doc
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter())
                    .any(|c| c.id == *clip && c.notes.iter().any(|n| n.id == id));
                if !found {
                    bad.push(format!("note {id} in clip {clip}"));
                }
            }
        }
        for (lane, points) in &self.points {
            if points.is_empty() {
                bad.push(format!("empty point set for lane {lane}"));
            }
            for at in points {
                let found = doc
                    .strips()
                    .flat_map(|t| t.lanes.iter())
                    .any(|l| l.id == *lane && l.curve.has_point(*at));
                if !found {
                    bad.push(format!("point at {at} on lane {lane}"));
                }
            }
        }
        if let Some(r) = self.range {
            if !doc.track(r.track).is_some_and(|t| t.lane(r.lane).is_some()) {
                bad.push(format!("a stretch of lane {}", r.lane));
            }
        }
        for id in self.markers.iter() {
            if !doc.markers.iter().any(|m| m.id == id) {
                bad.push(format!("marker {id}"));
            }
        }
        bad
    }
}
