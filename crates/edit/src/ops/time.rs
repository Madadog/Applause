//! **Time** — putting a stretch of silence into the song, taking one out, or
//! playing one twice.
//!
//! Everything at or after the cut moves: clips, automation, markers, tempo and
//! meter changes, chords and keys set by hand, and the loop. A clip that
//! straddles a cut is split there, so
//! its two halves go where their own time goes. Taking a stretch out also
//! removes whatever was inside it, and keeps the tempo and meter that were in
//! force at its end.
//!
//! A tempo on its way to the next holds through a silence that is put in, and
//! goes on after it. One that has a stretch taken out of it goes the rest of the
//! way evenly.
//!
//! The batch is worked out against a scratch copy of the document, one command
//! at a time, because the steps depend on each other — a split makes the clip
//! the next step moves — and a command written against the original would name
//! a clip that is not there yet.
//!
//! The other takes of a clip are cut where it is and move as it does.

use applause_model::automation::AutomationCommand;
use applause_model::clip::ClipCommand;
use applause_model::curve::{Breakpoint, BreakpointCurve, Interp};
use applause_model::document::{Command, Document, Event};
use applause_model::harmony::{ChordPin, HarmonyCommand, KeySpan};
use applause_model::ids::{ClipId, IdAlloc, LaneId, TrackId};
use applause_model::marker::MarkerCommand;
use applause_model::tempo::TempoCommand;
use applause_model::transport::TransportCommand;
use applause_time::{MusicalTime, TempoSegment};

/// A batch built against a scratch document: each command is applied as it is
/// added, so the next one is worked out from what is now there.
pub(super) struct Batch {
    pub(super) scratch: Document,
    pub(super) cmds: Vec<Command>,
}

impl Batch {
    pub(super) fn new(doc: &Document) -> Self {
        Self {
            scratch: doc.clone(),
            cmds: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, cmd: impl Into<Command>) {
        let cmd = cmd.into();
        let events = self.scratch.apply(cmd.clone());
        // Every command here is worked out from the scratch document, so a
        // refusal is a bug in this file; leaving it out keeps the batch whole.
        debug_assert!(
            !matches!(events.as_slice(), [Event::Rejected { .. }]),
            "{cmd:?}: {events:?}"
        );
        if !matches!(events.as_slice(), [Event::Rejected { .. }]) {
            self.cmds.push(cmd);
        }
    }

    pub(super) fn extend(&mut self, cmds: Vec<Command>) {
        for c in cmds {
            self.push(c);
        }
    }

    /// Every MIDI and audio clip as `(track, clip, start, end)`.
    pub(super) fn clips(&self) -> Vec<(TrackId, ClipId, MusicalTime, MusicalTime)> {
        let mut out = Vec::new();
        for t in &self.scratch.tracks {
            for c in &t.clips {
                out.push((t.id, c.id, c.start, c.start + c.len));
            }
            for c in &t.audio_clips {
                out.push((t.id, c.id, c.start, c.start + c.len));
            }
        }
        out
    }

    /// Every lane with points on it, and its curve.
    pub(super) fn lanes(&self) -> Vec<(TrackId, LaneId, BreakpointCurve)> {
        let mut out = Vec::new();
        for t in self.scratch.strips() {
            for l in t.lanes.iter().filter(|l| !l.curve.points().is_empty()) {
                out.push((t.id, l.id, l.curve.clone()));
            }
        }
        out
    }

    pub(super) fn takes_follow(&mut self, clip: ClipId, by: MusicalTime) {
        let follow = super::clips::find(&self.scratch, clip);
        let follow = follow.and_then(|r| super::takes::follow(&r, by));
        self.extend(follow.into_iter().collect());
    }

    /// Split every MIDI and audio clip that straddles `at` there.
    pub(super) fn split_at(
        &mut self,
        at: MusicalTime,
        ids: &mut IdAlloc,
        source_samples: &impl Fn(MusicalTime) -> u64,
    ) {
        self.split_on(at, |_| true, ids, source_samples);
    }

    /// The same on the tracks `on` says.
    fn split_on(
        &mut self,
        at: MusicalTime,
        on: impl Fn(TrackId) -> bool,
        ids: &mut IdAlloc,
        source_samples: &impl Fn(MusicalTime) -> u64,
    ) {
        for (track, id, start, end) in self.clips() {
            if on(track) && start < at && at < end {
                let batch = {
                    let right = ids.clip();
                    super::takes::split(&self.scratch, id, at, right, ids, source_samples)
                };
                self.extend(batch);
            }
        }
    }

    /// What `len` taken out at `at` does to the lanes of the tracks `on` says.
    fn close_lanes(&mut self, at: MusicalTime, len: MusicalTime, on: impl Fn(TrackId) -> bool) {
        let end = at + len;
        for (track, lane, mut curve) in self.lanes().into_iter().filter(|(t, ..)| on(*t)) {
            let (Some(first), Some(last)) = (curve.points().first(), curve.points().last()) else {
                continue;
            };
            let (first, last) = (first.at, last.at);
            if last < at {
                continue;
            }
            // What the lane read just before the stretch it keeps reading there,
            // and what it read at the stretch's end it reads where the end now
            // is: a point a tick before the cut says the first, since the two
            // cannot share a position.
            let before = MusicalTime(at.0 - 1);
            let mut from = at;
            let mut points = Vec::new();
            if first < before && at.0 > 0 {
                curve.pin(before);
                if let Some(p) = curve.point_at(before) {
                    points.push(Breakpoint::new(before, p.value, Interp::Linear));
                    from = before;
                }
            }
            if first < end {
                curve.pin(end);
            }
            // Past the last point if that is in what is cut: the pin is all there
            // is then to say what the rest of the song reads.
            let after = curve.between(end, last.max(end)).iter();
            points.extend(after.map(|p| Breakpoint {
                at: p.at - len,
                ..*p
            }));
            self.push(AutomationCommand::Replace {
                track,
                lane,
                from,
                to: last,
                points,
            });
        }
    }

    /// Move every tempo segment in `segs` (by start) to `to(start)`, keeping
    /// its tempo and meter, in the order given.
    fn move_segments(&mut self, segs: Vec<MusicalTime>, to: impl Fn(MusicalTime) -> MusicalTime) {
        for from in segs {
            let Some(s) = self
                .scratch
                .tempo
                .segments()
                .iter()
                .find(|s| MusicalTime::from_beats(s.start_beat) == from)
                .copied()
            else {
                continue;
            };
            let put = super::tempo::put(&self.scratch.tempo, &s, to(from));
            self.push(TempoCommand::RemoveSegment { at: from });
            for cmd in put {
                self.push(cmd);
            }
        }
    }

    /// Whether the tempo is on its way to the next as `at` is reached. The song
    /// begins with it wherever it goes from there.
    fn on_its_way(&self, at: MusicalTime) -> bool {
        let segments = self.scratch.tempo.segments();
        let before = |s: &TempoSegment| MusicalTime::from_beats(s.start_beat) < at;
        let i = segments.iter().take_while(|s| before(s)).count();
        segments[i.saturating_sub(1)].ramp && i.max(1) < segments.len()
    }

    /// Put the chords and keys set by hand where the cut leaves them: all
    /// taken out and put back, because any of them may land on another.
    pub(super) fn pins(&mut self, chords: Vec<ChordPin>, keys: Vec<KeySpan>) {
        let was = self.scratch.harmony.clone();
        if chords != was.chords {
            if let (Some(a), Some(z)) = (was.chords.first(), was.chords.last()) {
                let (at, len) = (a.at, z.at + z.len - a.at);
                self.push(HarmonyCommand::UnpinChords { at, len });
            }
            for ChordPin { at, len, chord } in chords {
                self.push(HarmonyCommand::PinChord { at, len, chord });
            }
        }
        if keys != was.keys {
            if let (Some(a), Some(z)) = (was.keys.first(), was.keys.last()) {
                let (at, len) = (a.at, z.at + z.len - a.at);
                self.push(HarmonyCommand::UnpinKeys { at, len });
            }
            for KeySpan { at, len, key } in keys {
                self.push(HarmonyCommand::PinKey { at, len, key });
            }
        }
    }

    fn segment_starts(&self) -> Vec<MusicalTime> {
        self.scratch
            .tempo
            .segments()
            .iter()
            .map(|s| MusicalTime::from_beats(s.start_beat))
            .collect()
    }
}

/// Put `len` of empty time into the song at `at`.
pub fn insert(
    doc: &Document,
    at: MusicalTime,
    len: MusicalTime,
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    if len <= MusicalTime::ZERO {
        return Vec::new();
    }
    let mut b = Batch::new(doc);
    b.split_at(at, ids, &source_samples);
    for (track, clip, start, _) in b.clips() {
        if start >= at {
            b.push(ClipCommand::Move {
                track,
                clip,
                start: start + len,
            });
            b.takes_follow(clip, len);
        }
    }
    for (track, lane, mut curve) in b.lanes() {
        let (Some(first), Some(last)) = (curve.points().first(), curve.points().last()) else {
            continue;
        };
        let (first, last) = (first.at, last.at);
        if last < at {
            continue;
        }
        // A lane that was on its way somewhere across the cut stops where it
        // had got to, waits out the new silence, and goes on from there.
        let mut points = Vec::new();
        if first < at {
            curve.pin(at);
            if let Some(p) = curve.point_at(at) {
                points.push(Breakpoint::new(at, p.value, Interp::Hold));
            }
        }
        let after = curve.between(at, last).iter();
        points.extend(after.map(|p| Breakpoint {
            at: p.at + len,
            ..*p
        }));
        b.push(AutomationCommand::Replace {
            track,
            lane,
            from: at,
            to: last + len,
            points,
        });
    }
    for m in doc.markers.iter().filter(|m| m.at >= at) {
        b.push(MarkerCommand::Move {
            id: m.id,
            at: m.at + len,
        });
    }
    // A tempo that is on its way at the cut has a change there, which goes on
    // from after the silence and leaves one that holds.
    let going = b.on_its_way(at);
    let bpm = b.scratch.tempo.bpm_at_tick(at);
    if going {
        b.push(TempoCommand::SetSegment { at, bpm });
    }
    // The latest first, for the same reason as the points.
    let segs: Vec<_> = b
        .segment_starts()
        .into_iter()
        .filter(|s| *s >= at && *s > MusicalTime::ZERO)
        .rev()
        .collect();
    b.move_segments(segs, |s| s + len);
    if going {
        b.push(TempoCommand::SetSegment { at, bpm });
        b.push(TempoCommand::SetRamp { at, on: false });
    }
    // The one at the start of the song stays there, so another goes on from it.
    if going && at == MusicalTime::ZERO {
        b.push(TempoCommand::SetSegment { at: len, bpm });
        b.push(TempoCommand::SetRamp { at: len, on: true });
    }
    if let Some((s, e)) = doc.loop_region {
        let shift = |x: MusicalTime| if x >= at { x + len } else { x };
        if (shift(s), shift(e)) != (s, e) {
            b.push(TransportCommand::SetLoop {
                start: shift(s),
                end: shift(e),
            });
        }
    }
    if let Some((s, e)) = doc.punch {
        let shift = |x: MusicalTime| if x >= at { x + len } else { x };
        if (shift(s), shift(e)) != (s, e) {
            b.push(TransportCommand::SetPunch {
                start: shift(s),
                end: shift(e),
            });
        }
    }
    // A chord is split like the clip that plays it; a key goes on holding.
    let chords = (doc.harmony.chords.iter()).flat_map(|p| {
        let end = p.at + p.len;
        let before = (p.at < at).then(|| ChordPin {
            len: end.min(at) - p.at,
            ..*p
        });
        let after = (end > at).then(|| ChordPin {
            at: p.at.max(at) + len,
            len: end - p.at.max(at),
            ..*p
        });
        before.into_iter().chain(after)
    });
    let keys = doc.harmony.keys.iter().map(|p| KeySpan {
        at: if p.at >= at { p.at + len } else { p.at },
        len: match p.at < at && p.at + p.len > at {
            true => p.len + len,
            false => p.len,
        },
        ..*p
    });
    b.pins(chords.collect(), keys.collect());
    b.cmds
}

/// Take `len` of the song out at `at`: what is inside goes, what is after
/// closes up.
pub fn delete(
    doc: &Document,
    at: MusicalTime,
    len: MusicalTime,
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    if len <= MusicalTime::ZERO {
        return Vec::new();
    }
    let end = at + len;
    let mut b = Batch::new(doc);
    b.split_at(at, ids, &source_samples);
    b.split_at(end, ids, &source_samples);
    for (track, clip, start, _) in b.clips() {
        if start >= at && start < end {
            b.push(ClipCommand::Remove { track, clip });
        } else if start >= end {
            b.push(ClipCommand::Move {
                track,
                clip,
                start: start - len,
            });
            b.takes_follow(clip, MusicalTime::ZERO - len);
        }
    }
    b.close_lanes(at, len, |_| true);
    for m in &doc.markers {
        if m.at >= at && m.at < end {
            b.push(MarkerCommand::Remove { id: m.id });
        } else if m.at >= end {
            b.push(MarkerCommand::Move {
                id: m.id,
                at: m.at - len,
            });
        }
    }
    // The change in force at the end of the stretch survives it, at its
    // start: what comes after is still in that tempo and meter.
    let starts = b.segment_starts();
    let inside: Vec<_> = starts
        .iter()
        .copied()
        .filter(|s| *s >= at && *s < end && *s > MusicalTime::ZERO)
        .collect();
    let keep = match starts.contains(&end) {
        true => None,
        false => inside.last().copied(),
    };
    for s in &inside {
        if Some(*s) != keep {
            b.push(TempoCommand::RemoveSegment { at: *s });
        }
    }
    if let Some(s) = keep {
        b.move_segments(vec![s], |_| at);
    }
    let after: Vec<_> = starts.into_iter().filter(|s| *s >= end).collect();
    b.move_segments(after, |s| s - len);
    // One that was on its way goes on from where it had got to.
    let bpm = doc.tempo.bpm_at_tick(end);
    let begins = keep.is_some() || at == MusicalTime::ZERO;
    if begins && b.scratch.tempo.bpm_at_tick(at) != bpm {
        b.push(TempoCommand::SetSegment { at, bpm });
    }
    let close = |x: MusicalTime| {
        if x >= end {
            x - len
        } else if x > at {
            at
        } else {
            x
        }
    };
    let chords = (doc.harmony.chords.iter()).map(|p| ChordPin {
        at: close(p.at),
        len: close(p.at + p.len) - close(p.at),
        ..*p
    });
    let keys = doc.harmony.keys.iter().map(|p| KeySpan {
        at: close(p.at),
        len: close(p.at + p.len) - close(p.at),
        ..*p
    });
    b.pins(
        chords.filter(|p| p.len > MusicalTime::ZERO).collect(),
        keys.filter(|p| p.len > MusicalTime::ZERO).collect(),
    );
    if let Some((s, e)) = doc.loop_region {
        let (s2, e2) = (close(s), close(e));
        if e2 <= s2 {
            b.push(TransportCommand::ClearLoop);
        } else if (s2, e2) != (s, e) {
            b.push(TransportCommand::SetLoop { start: s2, end: e2 });
        }
    }
    if let Some((s, e)) = doc.punch {
        let (s2, e2) = (close(s), close(e));
        if e2 <= s2 {
            b.push(TransportCommand::ClearPunch);
        } else if (s2, e2) != (s, e) {
            b.push(TransportCommand::SetPunch { start: s2, end: e2 });
        }
    }
    b.cmds
}

/// Take these stretches out of some of the tracks: what is inside them goes, and with
/// `close` what is after them on those tracks closes up, clips and automation. The rest of
/// the song, its tempo and its markers stay where they are, as does music under speech.
pub fn take_out(
    doc: &Document,
    tracks: &[TrackId],
    stretches: &[(MusicalTime, MusicalTime)],
    close: bool,
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let on = |t: TrackId| tracks.contains(&t);
    let mut stretches: Vec<_> = stretches.iter().copied().filter(|(a, b)| b > a).collect();
    // From the last, so that the others are still where they were.
    stretches.sort_by(|a, b| b.cmp(a));
    let mut b = Batch::new(doc);
    for (at, end) in stretches {
        b.split_on(at, on, ids, &source_samples);
        b.split_on(end, on, ids, &source_samples);
        for (track, clip, start, _) in b.clips() {
            if !on(track) || start < at {
                continue;
            }
            if start < end {
                b.push(ClipCommand::Remove { track, clip });
            } else if close {
                let start = start - (end - at);
                b.push(ClipCommand::Move { track, clip, start });
                b.takes_follow(clip, at - end);
            }
        }
        if close {
            b.close_lanes(at, end - at, on);
        }
    }
    b.cmds
}

/// What is in this stretch on some of the tracks, its clips cut at the two ends, to be
/// copied.
pub fn inside(
    doc: &Document,
    tracks: &[TrackId],
    (at, end): (MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<crate::clipboard::CopiedClip> {
    let on = |t: TrackId| tracks.contains(&t);
    let mut b = Batch::new(doc);
    b.split_on(at, on, ids, &source_samples);
    b.split_on(end, on, ids, &source_samples);
    let within = b.clips().into_iter().filter(|(t, _, a, z)| on(*t) && *a >= at && *z <= end);
    let found: Vec<_> = within.filter_map(|(_, clip, ..)| super::clips::find(&b.scratch, clip)).collect();
    super::clips::copy(&found)
}

/// Play the stretch from `at` for `len` twice: room is made after it, as
/// [`insert`] makes it, and what is in the stretch — clips cut at its two ends,
/// and each lane's curve — is put there again. Markers, tempo changes and
/// chords set by hand are not said twice.
///
/// Returns the batch and the clips that are the second time round.
pub fn repeat(
    doc: &Document,
    at: MusicalTime,
    len: MusicalTime,
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> (Vec<Command>, Vec<(TrackId, ClipId)>) {
    if len <= MusicalTime::ZERO {
        return (Vec::new(), Vec::new());
    }
    let end = at + len;
    let mut b = Batch::new(doc);
    // The curves as they read before any of it moves.
    let lanes = b.lanes();
    b.extend(insert(doc, end, len, ids, &source_samples));
    // A loop that ends where the stretch does goes on being that loop: it is
    // often the stretch itself, and the second time is not in it.
    if let Some((s, e)) = doc.loop_region.filter(|(s, e)| *e == end && s < e) {
        b.push(TransportCommand::SetLoop { start: s, end: e });
    }
    if let Some((s, e)) = doc.punch.filter(|(s, e)| *e == end && s < e) {
        b.push(TransportCommand::SetPunch { start: s, end: e });
    }
    b.split_at(at, ids, &source_samples);
    let inside: Vec<super::clips::Ref> = (b.clips().into_iter())
        .filter(|(_, _, start, to)| *start >= at && *to <= end)
        .filter_map(|(_, id, _, _)| super::clips::find(&b.scratch, id))
        .collect();
    let mut made = Vec::new();
    // One track at a time: a paste is laid out from the earliest clip it is
    // given, and each track's earliest is its own.
    let mut tracks: Vec<TrackId> = inside.iter().map(|r| r.track).collect();
    tracks.dedup();
    tracks.sort();
    tracks.dedup();
    for track in tracks {
        let own: Vec<_> = inside.iter().filter(|r| r.track == track).cloned().collect();
        let (cmds, created) = super::clips::duplicate(&b.scratch, &own, len, ids);
        b.extend(cmds);
        made.extend(created.into_iter().map(|id| (track, id)));
    }
    for (track, lane, mut curve) in lanes {
        let (Some(first), Some(last)) = (curve.points().first(), curve.points().last()) else {
            continue;
        };
        // A lane that says nothing in the stretch has nothing to say twice.
        if last.at <= at || first.at >= end {
            continue;
        }
        // What it read at each end of the stretch, held: the second time
        // begins as the first did, and the first ends as it did.
        let before = MusicalTime(end.0 - 1);
        curve.pin(at);
        curve.pin(before);
        let mut points = Vec::new();
        if let Some(p) = curve.point_at(before) {
            points.push(Breakpoint::new(before, p.value, Interp::Linear));
        }
        points.extend(curve.between(at, before).iter().map(|p| Breakpoint {
            at: p.at + len,
            ..*p
        }));
        b.push(AutomationCommand::Replace {
            track,
            lane,
            from: before,
            to: MusicalTime(end.0 + len.0 - 1),
            points,
        });
    }
    (b.cmds, made)
}

/// Cut every clip of `tracks` that crosses either end of the stretch, there.
/// Returns the batch and every clip of those tracks that is then wholly
/// inside it.
pub fn split_span(
    doc: &Document,
    tracks: &[TrackId],
    (from, to): (MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> (Vec<Command>, Vec<(TrackId, ClipId)>) {
    let mut b = Batch::new(doc);
    for at in [from, to] {
        for (track, id, start, end) in b.clips() {
            if tracks.contains(&track) && start < at && at < end {
                let batch = {
                    let right = ids.clip();
                    super::takes::split(&b.scratch, id, at, right, ids, &source_samples)
                };
                b.extend(batch);
            }
        }
    }
    let inside = (b.clips().into_iter())
        .filter(|(t, _, start, end)| tracks.contains(t) && *start >= from && *end <= to)
        .map(|(t, id, _, _)| (t, id))
        .collect();
    (b.cmds, inside)
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::track::{TrackCommand, TrackKind};

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    fn bar(n: i64) -> MusicalTime {
        BAR * (n - 1)
    }

    /// One MIDI track with a clip on bars 1–2 and another on bar 4, a marker
    /// on bar 5, a tempo change at bar 3, and a loop over bars 4–6.
    fn song(ids: &mut IdAlloc) -> Document {
        let mut d = Document::default();
        let track = ids.track();
        d.apply(TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "keys".into(),
        });
        for (start, len) in [(bar(1), BAR * 2), (bar(4), BAR)] {
            d.apply(ClipCommand::AddMidi {
                track,
                clip: ids.clip(),
                start,
                len,
            });
        }
        d.apply(MarkerCommand::Add {
            id: ids.marker(),
            at: bar(5),
            name: "chorus".into(),
        });
        d.apply(TempoCommand::SetSegment {
            at: bar(3),
            bpm: 90.0,
        });
        d.apply(TransportCommand::SetLoop {
            start: bar(4),
            end: bar(6),
        });
        d
    }

    fn run(doc: &Document, cmds: Vec<Command>) -> Document {
        let mut d = doc.clone();
        for c in cmds {
            let ev = d.apply(c);
            assert!(!matches!(ev.as_slice(), [Event::Rejected { .. }]), "{ev:?}");
        }
        d
    }

    fn spans(d: &Document) -> Vec<(MusicalTime, MusicalTime)> {
        let mut v: Vec<_> = d.tracks[0]
            .clips
            .iter()
            .map(|c| (c.start, c.start + c.len))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn inserting_bars_splits_what_straddles_and_moves_everything_after() {
        let mut ids = IdAlloc::new();
        let doc = song(&mut ids);
        let after = run(&doc, insert(&doc, bar(2), BAR * 2, &mut ids, |_| 0));
        assert_eq!(
            spans(&after),
            [(bar(1), bar(2)), (bar(4), bar(5)), (bar(6), bar(7))],
            "the first clip split at bar 2, its second half and the next clip two bars on"
        );
        assert_eq!(after.markers[0].at, bar(7));
        assert_eq!(
            after.tempo.bpm_at_tick(bar(4)),
            120.0,
            "the old tempo carries on"
        );
        assert_eq!(
            after.tempo.bpm_at_tick(bar(5)),
            90.0,
            "the change moved to bar 5"
        );
        assert_eq!(after.loop_region, Some((bar(6), bar(8))));
    }

    #[test]
    fn deleting_bars_removes_what_is_inside_and_closes_up() {
        let mut ids = IdAlloc::new();
        let doc = song(&mut ids);
        // Bars 2 and 3 out: half the first clip, the tempo change's bar.
        let after = run(&doc, delete(&doc, bar(2), BAR * 2, &mut ids, |_| 0));
        assert_eq!(
            spans(&after),
            [(bar(1), bar(2)), (bar(2), bar(3))],
            "the first clip loses its second bar; the bar-4 clip closes up to bar 2"
        );
        assert_eq!(after.markers[0].at, bar(3));
        assert_eq!(
            after.tempo.bpm_at_tick(bar(2)),
            90.0,
            "what was in force at the end of the stretch is in force after it"
        );
        assert_eq!(after.loop_region, Some((bar(2), bar(4))));
    }

    #[test]
    fn the_punch_goes_where_the_loop_does() {
        let mut ids = IdAlloc::new();
        let mut doc = song(&mut ids);
        doc.apply(TransportCommand::SetPunch {
            start: bar(4),
            end: bar(6),
        });
        let with = |cmds| run(&doc, cmds).punch;
        let put_in = insert(&doc, bar(2), BAR * 2, &mut ids, |_| 0);
        assert_eq!(with(put_in), Some((bar(6), bar(8))));
        let within = insert(&doc, bar(5), BAR, &mut ids, |_| 0);
        assert_eq!(with(within), Some((bar(4), bar(7))));
        let before = delete(&doc, bar(2), BAR * 2, &mut ids, |_| 0);
        assert_eq!(with(before), Some((bar(2), bar(4))));
        let all_of_it = delete(&doc, bar(4), BAR * 2, &mut ids, |_| 0);
        assert_eq!(with(all_of_it), None);
    }

    /// From 60 at bar 1 to 140 at bar 9 and 100 at bar 11: ten a bar, and then
    /// twenty.
    fn ramped() -> Document {
        let mut d = Document::default();
        for (at, bpm) in [(bar(1), 60.0), (bar(9), 140.0), (bar(11), 100.0)] {
            d.apply(TempoCommand::SetSegment { at, bpm });
        }
        for at in [bar(1), bar(9)] {
            d.apply(TempoCommand::SetRamp { at, on: true });
        }
        d
    }

    fn tempos(d: &Document) -> Vec<(i64, f64, bool)> {
        let bar = |s: &TempoSegment| MusicalTime::from_beats(s.start_beat).0 / BAR.0 + 1;
        let all = d.tempo.segments().iter();
        all.map(|s| (bar(s), s.bpm, s.ramp)).collect()
    }

    #[test]
    fn a_ramp_waits_through_a_silence_that_is_put_into_it() {
        let doc = ramped();
        let put = |at| {
            let mut ids = IdAlloc::new();
            tempos(&run(&doc, insert(&doc, at, BAR * 2, &mut ids, |_| 0)))
        };
        let end = [(11, 140.0, true), (13, 100.0, false)];
        let into = [(1, 60.0, true), (4, 90.0, false), (6, 90.0, true)];
        assert_eq!(put(bar(4)), [&into[..], &end].concat());
        let start = [(1, 60.0, false), (3, 60.0, true)];
        assert_eq!(put(bar(1)), [&start[..], &end].concat());
        // Where one ends and the next begins, and after the last.
        let between = [(1, 60.0, true), (9, 140.0, false)];
        assert_eq!(put(bar(9)), [&between[..], &end].concat());
        assert_eq!(put(bar(12)), tempos(&doc));
    }

    #[test]
    fn a_ramp_goes_evenly_over_what_is_left_of_it() {
        let doc = ramped();
        let cut = |at| {
            let mut ids = IdAlloc::new();
            tempos(&run(&doc, delete(&doc, at, BAR * 2, &mut ids, |_| 0)))
        };
        let end = [(7, 140.0, true), (9, 100.0, false)];
        assert_eq!(cut(bar(4)), [&[(1, 60.0, true)][..], &end].concat());
        assert_eq!(cut(bar(1)), [&[(1, 80.0, true)][..], &end].concat());
        // From the way up to half the way down.
        let over = [(1, 60.0, true), (8, 120.0, true), (9, 100.0, false)];
        assert_eq!(cut(bar(8)), over);
    }

    #[test]
    fn chords_and_keys_set_by_hand_go_with_their_bars() {
        use applause_model::harmony::{Chord, Key};
        use applause_music::{Mode, PitchClass};
        let mut ids = IdAlloc::new();
        let mut d = song(&mut ids);
        for (at, len, name) in [(bar(1), BAR * 4, "C"), (bar(6), BAR, "F")] {
            d.apply(HarmonyCommand::PinChord {
                at,
                len,
                chord: Chord::parse(name),
            });
        }
        d.apply(HarmonyCommand::PinKey {
            at: bar(1),
            len: BAR * 8,
            key: Key::new(PitchClass(0), Mode::Major),
        });
        let chords = |d: &Document| -> Vec<(i64, i64)> {
            (d.harmony.chords.iter())
                .map(|p| (p.at.0 / BAR.0 + 1, p.len.0 / BAR.0))
                .collect()
        };
        let key = |d: &Document| d.harmony.keys[0].len.0 / BAR.0;

        // Two bars in at bar 3: the first chord is split, the key goes on.
        let cmds = insert(&d, bar(3), BAR * 2, &mut ids, |_| 0);
        let longer = run(&d, cmds);
        assert_eq!(chords(&longer), [(1, 2), (5, 2), (8, 1)]);
        assert_eq!(key(&longer), 10);

        // Bars 4 to 6 out: the end of one chord, all of the other.
        let cmds = delete(&d, bar(4), BAR * 3, &mut ids, |_| 0);
        let shorter = run(&d, cmds);
        assert_eq!(chords(&shorter), [(1, 3)]);
        assert_eq!(key(&shorter), 5);

        // An edit after the last of them leaves them be.
        let cmds = insert(&d, bar(20), BAR, &mut ids, |_| 0);
        assert!(!cmds.iter().any(|c| matches!(c, Command::Harmony(_))));
    }

    #[test]
    fn a_stretch_said_twice_is_there_twice_and_the_rest_moves_on() {
        let mut ids = IdAlloc::new();
        let doc = song(&mut ids);
        // Bar 2 again: half of the first clip.
        let (cmds, made) = repeat(&doc, bar(2), BAR, &mut ids, |_| 0);
        let after = run(&doc, cmds);
        assert_eq!(
            spans(&after),
            [
                (bar(1), bar(2)),
                (bar(2), bar(3)),
                (bar(3), bar(4)),
                (bar(5), bar(6))
            ],
            "the first clip cut at bars 2 and 3, bar 2 again at bar 3, the last clip a bar on"
        );
        assert_eq!(made.len(), 1);
        let copy = after.tracks[0].clips.iter().find(|c| c.id == made[0].1);
        assert_eq!(copy.map(|c| c.start), Some(bar(3)));
        assert_eq!(after.markers[0].at, bar(6), "the marker after it a bar on");
        assert_eq!(after.loop_region, Some((bar(5), bar(7))));
    }

    #[test]
    fn the_loop_that_is_the_stretch_stays_on_the_first_time() {
        let mut ids = IdAlloc::new();
        let doc = song(&mut ids);
        // The loop is bars 4 and 5.
        let (cmds, made) = repeat(&doc, bar(4), BAR * 2, &mut ids, |_| 0);
        let after = run(&doc, cmds);
        assert_eq!(after.loop_region, doc.loop_region);
        assert_eq!(made.len(), 1);
        assert!(spans(&after).contains(&(bar(6), bar(7))));
    }

    #[test]
    fn a_lane_says_the_stretch_twice() {
        use applause_model::automation::AutomationTarget;
        let mut ids = IdAlloc::new();
        let mut d = song(&mut ids);
        let (track, lane) = (d.tracks[0].id, ids.lane());
        d.apply(AutomationCommand::AddLane {
            track,
            lane,
            target: AutomationTarget::TrackGain,
            default: 0.0,
            scale: None,
        });
        // Up over bar 2, then down to where it began by bar 4.
        for (at, value) in [(bar(2), 0.0), (bar(3), 1.0), (bar(4), 0.0)] {
            d.apply(AutomationCommand::SetPoint {
                track,
                lane,
                at,
                value,
                interp: Interp::Linear,
                tension: 0.0,
            });
        }
        let (cmds, _) = repeat(&d, bar(2), BAR, &mut ids, |_| 0);
        let after = run(&d, cmds);
        let curve = &after.tracks[0].lanes[0].curve;
        let half = BAR / 2;
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        assert!(near(curve.value_at(bar(2) + half), 0.5), "the first time up");
        assert!(near(curve.value_at(bar(3)), 0.0), "it begins again");
        assert!(near(curve.value_at(bar(3) + half), 0.5), "the second time up");
        assert!(near(curve.value_at(bar(4)), 1.0), "the top, a bar later than it was");
        assert!(near(curve.value_at(bar(5)), 0.0), "and down, a bar later");
    }

    #[test]
    fn a_stretch_is_cut_out_of_the_clips_that_cross_its_ends() {
        let mut ids = IdAlloc::new();
        let doc = song(&mut ids);
        let track = doc.tracks[0].id;
        // From the middle of bar 1 to the middle of bar 4.
        let half = BAR / 2;
        let (cmds, inside) =
            split_span(&doc, &[track], (bar(1) + half, bar(4) + half), &mut ids, |_| 0);
        let after = run(&doc, cmds);
        assert_eq!(
            spans(&after),
            [
                (bar(1), bar(1) + half),
                (bar(1) + half, bar(3)),
                (bar(4), bar(4) + half),
                (bar(4) + half, bar(5))
            ]
        );
        assert_eq!(inside.len(), 2, "the two pieces inside the stretch");
        // Another track's clips are let be.
        let (cmds, inside) = split_span(&doc, &[], (bar(1) + half, bar(4)), &mut ids, |_| 0);
        assert!(cmds.is_empty() && inside.is_empty());
    }

    #[test]
    fn a_lane_that_ends_inside_what_is_cut_goes_on_reading_its_last_value() {
        use applause_model::automation::AutomationTarget;
        let mut ids = IdAlloc::new();
        let mut d = song(&mut ids);
        let (track, lane) = (d.tracks[0].id, ids.lane());
        d.apply(AutomationCommand::AddLane {
            track,
            lane,
            target: AutomationTarget::TrackGain,
            default: 0.0,
            scale: None,
        });
        for (at, value) in [(bar(1), -12.0), (bar(3), -3.0)] {
            d.apply(AutomationCommand::SetPoint {
                track,
                lane,
                at,
                value,
                interp: Interp::Linear,
                tension: 0.0,
            });
        }
        let after = run(&d, delete(&d, bar(2), BAR * 2, &mut ids, |_| 0));
        let curve = &after.tracks[0].lanes[0].curve;
        assert!((curve.value_at(bar(2)) + 3.0).abs() < 0.01, "{}", curve.value_at(bar(2)));
        assert!((curve.value_at(bar(6)) + 3.0).abs() < 0.01, "{}", curve.value_at(bar(6)));
    }
}
