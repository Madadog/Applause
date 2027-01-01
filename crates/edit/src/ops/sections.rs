//! **Sections** — the parts a song is made of, and putting them in another
//! order.
//!
//! A section is what is between a marker and the next one: the marker is its
//! start and its name. There is nothing more to a section than that, so a song
//! with markers in it has them already, and a marker that is moved moves where
//! two of them meet. What is before the first marker is one without a name, and
//! the last goes on to the end of the bar the song ends in.
//!
//! Moving one past others is two stretches of the song changing places, and
//! everything in each goes with it: clips, automation, markers, chords and keys
//! set by hand, and the tempo and the meter it is in. A clip that goes over
//! where they meet is cut there. A gradual change of tempo goes on to whatever
//! tempo now follows it.

use applause_model::automation::AutomationCommand;
use applause_model::clip::ClipCommand;
use applause_model::curve::{Breakpoint, BreakpointCurve, Interp};
use applause_model::document::{Command, Document};
use applause_model::harmony::{ChordPin, KeySpan};
use applause_model::ids::{IdAlloc, MarkerId, TrackId};
use applause_model::marker::MarkerCommand;
use applause_model::tempo::TempoCommand;
use applause_model::transport::TransportCommand;
use applause_time::{MusicalTime, TempoMap, TempoSegment};

use super::time::{self, Batch};

const TICK: MusicalTime = MusicalTime(1);
const FOREVER: MusicalTime = MusicalTime(i64::MAX);

/// One section of the song.
#[derive(Clone, PartialEq, Debug)]
pub struct Section {
    /// The marker it begins at; none for what is before the first.
    pub marker: Option<MarkerId>,
    pub name: String,
    pub start: MusicalTime,
    pub end: MusicalTime,
}

impl Section {
    pub fn len(&self) -> MusicalTime {
        self.end - self.start
    }

    /// Whether there is any time in it, which there is in all of [`sections`].
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn contains(&self, at: MusicalTime) -> bool {
        self.start <= at && at < self.end
    }
}

/// The sections of the song, in order, end to end. None without a marker.
pub fn sections(doc: &Document) -> Vec<Section> {
    let Some(first) = doc.markers.first() else {
        return Vec::new();
    };
    let song = song_end(doc);
    let mut out = Vec::new();
    if first.at > MusicalTime::ZERO {
        out.push(Section {
            marker: None,
            name: String::new(),
            start: MusicalTime::ZERO,
            end: first.at,
        });
    }
    let ends = doc.markers.iter().skip(1).map(|m| m.at).chain([song]);
    for (m, end) in doc.markers.iter().zip(ends) {
        // Of two in one place, the later has the time after it; one after the
        // last of the song has none.
        if end > m.at {
            out.push(Section {
                marker: Some(m.id),
                name: m.name.clone(),
                start: m.at,
                end,
            });
        }
    }
    out
}

/// The end of the bar the last clip ends in.
fn song_end(doc: &Document) -> MusicalTime {
    let midi = doc.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.start + c.len));
    let of_it = doc.tracks.iter().filter(|t| !t.reference);
    let audio = of_it.flat_map(|t| t.audio_clips.iter().map(|c| c.start + c.len));
    let end = midi.chain(audio).max().unwrap_or(MusicalTime::ZERO);
    match end > MusicalTime::ZERO {
        true => doc.tempo.next_bar(end - TICK),
        false => end,
    }
}

/// Move the stretch from `from` to `to` so that it is where `before` is now:
/// at or before `from`, or at or after `to`. What is between moves up or down to
/// make room, and the song is as long as it was.
pub fn rearrange(
    doc: &Document,
    (from, to): (MusicalTime, MusicalTime),
    before: MusicalTime,
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    match before {
        b if to <= from || b < MusicalTime::ZERO => Vec::new(),
        b if b < from => swap(doc, (b, from, to), ids, source_samples),
        b if b > to => swap(doc, (from, to, b), ids, source_samples),
        _ => Vec::new(),
    }
}

/// Have the stretch from `a` to `m` and the one from `m` to `z` change places.
fn swap(
    doc: &Document,
    (a, m, z): (MusicalTime, MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let (first, second) = (m - a, z - m);
    let mut b = Batch::new(doc);
    // The curves as they read before any of it moves.
    let lanes = b.lanes();
    for at in [a, m, z] {
        b.split_at(at, ids, &source_samples);
    }
    for (track, clip, start, _) in b.clips() {
        if start < a || start >= z {
            continue;
        }
        let by = match start < m {
            true => second,
            false => MusicalTime::ZERO - first,
        };
        b.push(ClipCommand::Move { track, clip, start: start + by });
        b.takes_follow(clip, by);
    }
    for (track, lane, curve) in lanes {
        if flat(&curve) {
            continue;
        }
        let mut points = stretch(&curve, (m, z), a);
        points.extend(stretch(&curve, (a, m), a + second));
        lay(&mut b, (track, lane), &curve, (a, z), points);
    }
    for mark in doc.markers.iter().filter(|k| k.at >= a && k.at < z) {
        let by = match mark.at < m {
            true => second,
            false => MusicalTime::ZERO - first,
        };
        b.push(MarkerCommand::Move { id: mark.id, at: mark.at + by });
    }
    let map = &doc.tempo;
    let mut changes = tempos(map, (m, z), a);
    changes.extend(tempos(map, (a, m), a + second));
    retime(&mut b, map, (a, z), changes);

    let cut = |x: MusicalTime, len: MusicalTime| {
        let pieces = [
            (MusicalTime::ZERO, a, MusicalTime::ZERO),
            (a, m, second),
            (m, z, MusicalTime::ZERO - first),
            (z, FOREVER, MusicalTime::ZERO),
        ];
        pieces.into_iter().filter_map(move |(from, to, by)| {
            let (s, e) = (x.max(from), (x + len).min(to));
            (e > s).then(|| (s + by, e - s))
        })
    };
    let chords = (doc.harmony.chords.iter())
        .flat_map(|p| cut(p.at, p.len).map(|(at, len)| ChordPin { at, len, ..*p }))
        .collect();
    let keys = (doc.harmony.keys.iter())
        .flat_map(|p| cut(p.at, p.len).map(|(at, len)| KeySpan { at, len, ..*p }))
        .collect();
    pins(&mut b, chords, keys);

    // A loop or a punch in one of the two goes with it. One over both is about
    // where it is and not what is there.
    let goes = |(s, e): (MusicalTime, MusicalTime)| match () {
        _ if s >= a && e <= m => Some((s + second, e + second)),
        _ if s >= m && e <= z => Some((s - first, e - first)),
        _ => None,
    };
    if let Some((start, end)) = doc.loop_region.and_then(goes) {
        b.push(TransportCommand::SetLoop { start, end });
    }
    if let Some((start, end)) = doc.punch.and_then(goes) {
        b.push(TransportCommand::SetPunch { start, end });
    }
    b.cmds
}

/// Put a copy of the stretch from `from` to `to` in at `at`, which is not
/// inside it, and move on what is there and after. Everything in it is in the
/// copy, its markers too.
///
/// Returns the batch, and the marker the copy begins at if the stretch does at
/// one.
pub fn copy(
    doc: &Document,
    (from, to): (MusicalTime, MusicalTime),
    at: MusicalTime,
    ids: &mut IdAlloc,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> (Vec<Command>, Option<MarkerId>) {
    let len = to - from;
    if len <= MusicalTime::ZERO || (at > from && at < to) || at < MusicalTime::ZERO {
        return (Vec::new(), None);
    }
    let mut b = Batch::new(doc);
    let lanes = b.lanes();
    b.extend(time::insert(doc, at, len, ids, &source_samples));
    // A loop that ends where the copy goes in is still that loop.
    if let Some((s, e)) = doc.loop_region.filter(|(s, e)| *e == at && s < e) {
        b.push(TransportCommand::SetLoop { start: s, end: e });
    }
    if let Some((s, e)) = doc.punch.filter(|(s, e)| *e == at && s < e) {
        b.push(TransportCommand::SetPunch { start: s, end: e });
    }
    // Where the original is now.
    let now = if at <= from { from + len } else { from };
    b.split_at(now, ids, &source_samples);
    b.split_at(now + len, ids, &source_samples);
    let inside: Vec<_> = (b.clips().into_iter())
        .filter(|(_, _, start, end)| *start >= now && *end <= now + len)
        .filter_map(|(_, id, _, _)| super::clips::find(&b.scratch, id))
        .collect();
    let mut tracks: Vec<TrackId> = inside.iter().map(|r| r.track).collect();
    tracks.sort();
    tracks.dedup();
    // One track at a time: a paste is laid out from the earliest it is given.
    for track in tracks {
        let own: Vec<_> = inside.iter().filter(|r| r.track == track).cloned().collect();
        let (cmds, _) = super::clips::duplicate(&b.scratch, &own, at - now, ids);
        b.extend(cmds);
    }
    for (track, lane, curve) in lanes {
        if flat(&curve) {
            continue;
        }
        let points = stretch(&curve, (from, to), at);
        // What it read before the copy went in, it reads after it.
        let mut open = curve.clone();
        for p in open_at(&mut open, at, len) {
            b.push(AutomationCommand::Replace {
                track,
                lane,
                from: p.at,
                to: p.at,
                points: vec![p],
            });
        }
        lay(&mut b, (track, lane), &curve, (at, at + len), points);
    }
    let mut begins = None;
    for mark in doc.markers.iter().filter(|k| k.at >= from && k.at < to) {
        let id = ids.marker();
        // Of two in one place the later is the section's.
        if mark.at == from {
            begins = Some(id);
        }
        let name = mark.name.clone();
        b.push(MarkerCommand::Add { id, at: mark.at - from + at, name });
    }
    let map = &doc.tempo;
    if map.segments().len() > 1 {
        let mut changes = tempos(map, (from, to), at);
        changes.push(TempoSegment {
            start_beat: (at + len).beats(),
            ..in_force(map, at)
        });
        retime(&mut b, map, (at, at + len + TICK), changes);
    }
    let end = at + len;
    // Out of what the insertion left held through the copy, and then its own.
    let around = |x: MusicalTime, len: MusicalTime| {
        [(MusicalTime::ZERO, at), (end, FOREVER)].into_iter().filter_map(move |(f, t)| {
            let (s, e) = (x.max(f), (x + len).min(t));
            (e > s).then(|| (s, e - s))
        })
    };
    let within = |x: MusicalTime, len: MusicalTime| {
        let (s, e) = (x.max(from), (x + len).min(to));
        (e > s).then(|| (s - from + at, e - s))
    };
    let held = b.scratch.harmony.clone();
    let chords = (held.chords.iter())
        .flat_map(|p| around(p.at, p.len).map(|(at, len)| ChordPin { at, len, ..*p }))
        .chain((doc.harmony.chords.iter()).filter_map(|p| {
            within(p.at, p.len).map(|(at, len)| ChordPin { at, len, ..*p })
        }))
        .collect();
    let keys = (held.keys.iter())
        .flat_map(|p| around(p.at, p.len).map(|(at, len)| KeySpan { at, len, ..*p }))
        .chain((doc.harmony.keys.iter()).filter_map(|p| {
            within(p.at, p.len).map(|(at, len)| KeySpan { at, len, ..*p })
        }))
        .collect();
    pins(&mut b, chords, keys);
    (b.cmds, begins)
}

/// The chords and keys, in order, and a key that goes on as one.
fn pins(b: &mut Batch, mut chords: Vec<ChordPin>, mut keys: Vec<KeySpan>) {
    chords.sort_by_key(|p| p.at);
    keys.sort_by_key(|p| p.at);
    keys.dedup_by(|next, last| {
        let same = last.key == next.key && last.at + last.len == next.at;
        if same {
            last.len = last.len + next.len;
        }
        same
    });
    b.pins(chords, keys);
}

/// Whether a curve reads the same everywhere, so that nothing moves in it.
fn flat(curve: &BreakpointCurve) -> bool {
    let points = curve.points();
    points.iter().all(|p| p.value == points[0].value)
}

/// What a curve does from `from` to `to`, as points from `at` on: it begins
/// and ends, a tick before the end, with what it reads there.
fn stretch(
    curve: &BreakpointCurve,
    (from, to): (MusicalTime, MusicalTime),
    at: MusicalTime,
) -> Vec<Breakpoint> {
    let mut curve = curve.clone();
    let last = to - TICK;
    curve.pin(from);
    curve.pin(last);
    let mut points: Vec<_> = (curve.between(from, last).iter())
        .map(|p| Breakpoint { at: p.at - from + at, ..*p })
        .collect();
    if let Some(p) = points.last_mut() {
        *p = Breakpoint::new(p.at, p.value, Interp::Hold);
    }
    points
}

/// What a curve reads from `at` on, moved on by `len`, if it has no point there
/// already.
fn open_at(curve: &mut BreakpointCurve, at: MusicalTime, len: MusicalTime) -> Vec<Breakpoint> {
    curve.pin(at);
    let there = curve.point_at(at);
    there.map(|p| Breakpoint { at: at + len, ..p }).into_iter().collect()
}

/// Write `points` over `from..to` of a lane that read `was`, leaving what it
/// read before and what it reads from `to` on.
fn lay(
    b: &mut Batch,
    (track, lane): (TrackId, applause_model::ids::LaneId),
    was: &BreakpointCurve,
    (from, to): (MusicalTime, MusicalTime),
    points: Vec<Breakpoint>,
) {
    let mut all = Vec::new();
    let mut begin = from;
    if from > MusicalTime::ZERO {
        let mut was = was.clone();
        begin = from - TICK;
        was.pin(begin);
        let p = was.point_at(begin);
        all.extend(p.map(|p| Breakpoint::new(begin, p.value, Interp::Hold)));
    }
    all.extend(points);
    // From its end on it is what it is now, which may be on the way from a
    // point that is about to go.
    let now = (b.lanes().into_iter()).find(|(_, l, _)| *l == lane).map(|(_, _, c)| c);
    if let Some(mut now) = now {
        now.pin(to);
        all.extend(now.point_at(to));
    }
    b.push(AutomationCommand::Replace { track, lane, from: begin, to, points: all });
}

/// The tempo, the meter and whether it is on its way, at `at`.
fn in_force(map: &TempoMap, at: MusicalTime) -> TempoSegment {
    let segments = map.segments();
    let i = segments.iter().take_while(|s| MusicalTime::from_beats(s.start_beat) <= at).count();
    TempoSegment {
        start_beat: at.beats(),
        bpm: map.bpm_at_tick(at),
        ..segments[i.saturating_sub(1)]
    }
}

/// The tempos of a stretch, from the one in force where it begins, as they are
/// when it begins at `at`.
fn tempos(
    map: &TempoMap,
    (from, to): (MusicalTime, MusicalTime),
    at: MusicalTime,
) -> Vec<TempoSegment> {
    let moved = |s: &TempoSegment| TempoSegment {
        start_beat: (MusicalTime::from_beats(s.start_beat) - from + at).beats(),
        ..*s
    };
    let inside = map.segments().iter().filter(|s| {
        let start = MusicalTime::from_beats(s.start_beat);
        start > from && start < to
    });
    let first = in_force(map, from);
    [moved(&first)].into_iter().chain(inside.map(moved)).collect()
}

/// Have the song in `a..z` go by `changes`, and what is after by what it went
/// by. A change to what is so already is left out.
fn retime(b: &mut Batch, map: &TempoMap, (a, z): (MusicalTime, MusicalTime), mut changes: Vec<TempoSegment>) {
    if map.segments().len() < 2 {
        return;
    }
    let starts = |map: &TempoMap| -> Vec<MusicalTime> {
        map.segments().iter().map(|s| MusicalTime::from_beats(s.start_beat)).collect()
    };
    let now = b.scratch.tempo.clone();
    if !changes.iter().any(|s| MusicalTime::from_beats(s.start_beat) >= z) && !starts(&now).contains(&z) {
        changes.push(in_force(&now, z));
    }
    for at in starts(&now) {
        if at >= a && at < z && at > MusicalTime::ZERO {
            b.push(TempoCommand::RemoveSegment { at });
        }
    }
    for s in changes {
        let at = MusicalTime::from_beats(s.start_beat);
        let was = in_force(&b.scratch.tempo, at);
        let says = |s: &TempoSegment| (s.bpm, s.numer, s.denom, s.ramp);
        let is_there = starts(&b.scratch.tempo).contains(&at);
        if says(&was) == says(&s) && !s.ramp && !is_there {
            continue;
        }
        for cmd in super::tempo::put(map, &s, at) {
            b.push(cmd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::AutomationTarget;
    use applause_model::document::Event;
    use applause_model::ids::LaneId;
    use applause_model::track::{TrackCommand, TrackKind};

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    fn bar(n: i64) -> MusicalTime {
        BAR * (n - 1)
    }

    fn run(doc: &Document, cmds: Vec<Command>) -> Document {
        let mut d = doc.clone();
        for c in cmds {
            let ev = d.apply(c);
            assert!(!matches!(ev.as_slice(), [Event::Rejected { .. }]), "{ev:?}");
        }
        d
    }

    /// Verse on bars 1 and 2, Chorus on 3, End on 4: a clip on each bar but
    /// the first two, which have one, and one over where Chorus and End meet.
    fn song(ids: &mut IdAlloc) -> (Document, LaneId) {
        let mut d = Document::default();
        let (track, lane) = (ids.track(), ids.lane());
        d.apply(TrackCommand::Add { id: track, kind: TrackKind::Midi, name: "keys".into() });
        for (start, len) in [(bar(1), BAR * 2), (bar(3), BAR * 2)] {
            let clip = ids.clip();
            d.apply(ClipCommand::AddMidi { track, clip, start, len });
        }
        for (at, name) in [(bar(1), "Verse"), (bar(3), "Chorus"), (bar(4), "End")] {
            d.apply(MarkerCommand::Add { id: ids.marker(), at, name: name.into() });
        }
        d.apply(AutomationCommand::AddLane {
            track,
            lane,
            target: AutomationTarget::TrackGain,
            default: 1.0,
            scale: None,
        });
        for (at, value) in [(bar(1), 0.0), (bar(3), 1.0), (bar(5), 0.5)] {
            let interp = Interp::Linear;
            d.apply(AutomationCommand::SetPoint { track, lane, at, value, interp, tension: 0.0 });
        }
        (d, lane)
    }

    fn names(d: &Document) -> Vec<(String, i64)> {
        sections(d).into_iter().map(|s| (s.name, s.start.0 / BAR.0 + 1)).collect()
    }

    fn reads(d: &Document, lane: LaneId, at: MusicalTime) -> f64 {
        d.tracks[0].lane(lane).expect("the lane").curve.value_at(at)
    }

    fn spans(d: &Document) -> Vec<(i64, i64)> {
        let clips = d.tracks[0].clips.iter();
        let mut v: Vec<_> = clips.map(|c| (c.start.0 / BAR.0 + 1, c.len.0 / BAR.0)).collect();
        v.sort();
        v
    }

    fn named(all: &[(&str, i64)]) -> Vec<(String, i64)> {
        all.iter().map(|(n, b)| (n.to_string(), *b)).collect()
    }

    #[test]
    fn a_section_is_from_a_marker_to_the_next_and_the_last_to_the_end_of_the_song() {
        let mut ids = IdAlloc::new();
        let (doc, _) = song(&mut ids);
        assert_eq!(names(&doc), named(&[("Verse", 1), ("Chorus", 3), ("End", 4)]));
        assert_eq!(sections(&doc)[2].end, bar(5));
        assert!(sections(&Document::default()).is_empty());
    }

    #[test]
    fn a_section_moved_takes_everything_in_it_along_and_the_song_stays_as_long() {
        let mut ids = IdAlloc::new();
        let (doc, lane) = song(&mut ids);
        let chorus = (bar(3), bar(4));
        let after = run(&doc, rearrange(&doc, chorus, bar(1), &mut ids, |_| 0));
        assert_eq!(names(&after), named(&[("Chorus", 1), ("Verse", 2), ("End", 4)]));
        assert_eq!(spans(&after), [(1, 1), (2, 2), (4, 1)]);
        let half = MusicalTime(BAR.0 / 2);
        for (new, old) in [(bar(1), bar(3)), (bar(2), bar(1)), (bar(3), bar(2)), (bar(4), bar(4))] {
            for by in [MusicalTime::ZERO, half, BAR - TICK] {
                let (now, was) = (reads(&after, lane, new + by), reads(&doc, lane, old + by));
                assert!((now - was).abs() < 1e-6, "{new:?}+{by:?}: {now} and not {was}");
            }
        }
        // And back again.
        let back = run(&after, rearrange(&after, (bar(1), bar(2)), bar(4), &mut ids, |_| 0));
        assert_eq!(names(&back), names(&doc));
        // To where it is already is no change.
        assert!(rearrange(&doc, chorus, bar(3), &mut ids, |_| 0).is_empty());
        assert!(rearrange(&doc, chorus, bar(4), &mut ids, |_| 0).is_empty());
    }

    #[test]
    fn each_keeps_its_own_tempo_and_meter() {
        let mut ids = IdAlloc::new();
        let (mut doc, _) = song(&mut ids);
        doc.apply(TempoCommand::SetSegment { at: bar(3), bpm: 90.0 });
        let first = doc.tempo.bpm_at_tick(bar(1));
        let bpms = |d: &Document| (1..=5).map(|n| d.tempo.bpm_at_tick(bar(n))).collect::<Vec<_>>();
        assert_eq!(bpms(&doc), [first, first, 90.0, 90.0, 90.0]);
        let after = run(&doc, rearrange(&doc, (bar(3), bar(4)), bar(1), &mut ids, |_| 0));
        assert_eq!(bpms(&after), [90.0, first, first, 90.0, 90.0]);
        assert_eq!(after.tempo.segments().len(), 3);
        let (cmds, _) = copy(&doc, (bar(3), bar(4)), bar(1), &mut ids, |_| 0);
        let after = run(&doc, cmds);
        assert_eq!(bpms(&after), [90.0, first, first, 90.0, 90.0]);
    }

    #[test]
    fn a_copy_goes_in_and_moves_on_what_is_after() {
        let mut ids = IdAlloc::new();
        let (doc, lane) = song(&mut ids);
        for (at, want, spans_now, copied, end_at) in [
            (bar(4), named(&[("Verse", 1), ("Chorus", 3), ("Chorus", 4), ("End", 5)]), vec![(1, 2), (3, 1), (4, 1), (5, 1)], bar(4), bar(5)),
            (bar(1), named(&[("Chorus", 1), ("Verse", 2), ("Chorus", 4), ("End", 5)]), vec![(1, 1), (2, 2), (4, 1), (5, 1)], bar(1), bar(5)),
        ] {
            let (cmds, begins) = copy(&doc, (bar(3), bar(4)), at, &mut ids, |_| 0);
            let after = run(&doc, cmds);
            assert_eq!(names(&after), want);
            assert_eq!(spans(&after), spans_now);
            let marker = after.markers.iter().find(|m| Some(m.id) == begins).expect("a new marker");
            assert_eq!(marker.at, copied);
            let half = MusicalTime(BAR.0 / 2);
            for by in [MusicalTime::ZERO, half, BAR - TICK] {
                assert!((reads(&after, lane, copied + by) - reads(&doc, lane, bar(3) + by)).abs() < 1e-6);
                assert!((reads(&after, lane, end_at + by) - reads(&doc, lane, bar(4) + by)).abs() < 1e-6);
            }
        }
    }
}
