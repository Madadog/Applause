//! Note editing: the piano roll's gestures, without the piano roll. See [the
//! module above](super) for the conventions.

use crate::snap::SHORTEST;
use std::collections::BTreeMap;

use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_model::note::{own_phrases, since, until, Expr, ExprPoint, Expression, Note, NoteCommand};
use applause_time::{MusicalTime, TempoMap, PPQN};

use crate::clipboard::CopiedNote;
use crate::selection::Selection;

/// The largest legal MIDI pitch; every transpose clamps here.
pub const MAX_PITCH: i32 = 127;

/// The selected notes of one clip.
///
/// One group per clip, because a note's position is relative to its clip and
/// the commands that move it name that clip — see the [module note](super).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub track: TrackId,
    pub clip: ClipId,
    /// Where the clip begins in the song, which is what the grid is counted
    /// from.
    pub start: MusicalTime,
    /// In start order, then id order — deterministic, so an emitted batch is
    /// stable enough to assert on.
    pub notes: Vec<Note>,
}

impl Group {
    /// Earliest start in the group.
    pub fn first(&self) -> MusicalTime {
        self.notes
            .iter()
            .map(|n| n.start)
            .min()
            .unwrap_or(MusicalTime::ZERO)
    }

    /// Latest end in the group.
    pub fn last(&self) -> MusicalTime {
        self.notes
            .iter()
            .map(|n| n.start + n.len)
            .max()
            .unwrap_or(MusicalTime::ZERO)
    }

    /// The group's extent: the default duplicate offset, so a copy lands
    /// immediately after the original.
    pub fn span(&self) -> MusicalTime {
        match self.notes.is_empty() {
            true => MusicalTime::ZERO,
            false => self.last() - self.first(),
        }
    }
}

/// Resolve the note selection against the document.
///
/// The one place these ops read the model. Everything below takes the result,
/// which is why every op tests without a document.
pub fn of(doc: &Document, sel: &Selection) -> Vec<Group> {
    let mut out = Vec::new();
    for (clip_id, ids) in sel.notes_by_clip() {
        let Some((track, clip)) = doc
            .tracks
            .iter()
            .find_map(|t| t.clips.iter().find(|c| c.id == clip_id).map(|c| (t.id, c)))
        else {
            continue;
        };
        let mut notes: Vec<Note> = clip
            .notes
            .iter()
            .filter(|n| ids.contains(n.id))
            .cloned()
            .collect();
        notes.sort_by_key(|n| (n.start, n.id));
        if !notes.is_empty() {
            out.push(Group {
                track,
                clip: clip_id,
                start: clip.start,
                notes,
            });
        }
    }
    out
}

/// Every note of one clip, for a "select all" or a whole-clip transform.
pub fn all_in(doc: &Document, track: TrackId, clip: ClipId) -> Option<Group> {
    let c = doc.track(track)?.clips.iter().find(|c| c.id == clip)?;
    let mut notes = c.notes.clone();
    notes.sort_by_key(|n| (n.start, n.id));
    Some(Group {
        track,
        clip,
        start: c.start,
        notes,
    })
}

fn pitch(p: i32) -> u8 {
    p.clamp(0, MAX_PITCH) as u8
}

fn at_least_zero(t: MusicalTime) -> MusicalTime {
    MusicalTime(t.0.max(0))
}

/// Move a note, which in this vocabulary always carries pitch and start
/// together — dragging a note in a roll changes both at once and it is one undo
/// step.
pub(super) fn moved(g: &Group, n: &Note, to_pitch: u8, to_start: MusicalTime) -> Command {
    NoteCommand::Move {
        track: g.track,
        clip: g.clip,
        note: n.id,
        pitch: to_pitch,
        start: at_least_zero(to_start),
    }
    .into()
}

fn resized(g: &Group, n: &Note, len: MusicalTime) -> Command {
    NoteCommand::Resize {
        track: g.track,
        clip: g.clip,
        note: n.id,
        len,
    }
    .into()
}

fn revelocity(g: &Group, n: &Note, velocity: f32) -> Command {
    NoteCommand::SetVelocity {
        track: g.track,
        clip: g.clip,
        note: n.id,
        velocity: velocity.clamp(0.0, 1.0),
    }
    .into()
}

/// Transpose by `semitones`. Notes that would leave `0..=127` are **clamped,
/// never dropped**, so a chord that hits the ceiling collapses rather than
/// vanishing.
pub fn transpose(groups: &[Group], semitones: i32) -> Vec<Command> {
    transpose_each(groups, |_| semitones)
}

/// The same by as many keys as each group is to go: an octave is not as many in
/// every tuning.
pub fn transpose_each(groups: &[Group], keys: impl Fn(&Group) -> i32) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let semitones = keys(g);
        for n in &g.notes {
            cmds.push(moved(g, n, pitch(n.pitch as i32 + semitones), n.start));
        }
    }
    cmds
}

/// How far of `dt` all the notes can go together: none begins before its clip.
pub fn travel(groups: &[Group], dt: MusicalTime) -> MusicalTime {
    let first = groups.iter().flat_map(|g| &g.notes).map(|n| n.start).min();
    dt.max(MusicalTime::ZERO - first.unwrap_or(MusicalTime::ZERO))
}

/// `cmds`, and what lengthens a clip whose notes they move or stretch out past
/// its end. One that was past it already is left there.
pub fn with_room(doc: &Document, mut cmds: Vec<Command>) -> Vec<Command> {
    use applause_model::clip::ClipCommand;
    use std::collections::BTreeMap;
    let mut ends: BTreeMap<(TrackId, ClipId), MusicalTime> = BTreeMap::new();
    let mut now: BTreeMap<NoteId, (MusicalTime, MusicalTime)> = BTreeMap::new();
    for c in &cmds {
        let (track, clip, note, start, len) = match c {
            Command::Note(NoteCommand::Move { track, clip, note, start, .. }) => {
                (*track, *clip, *note, Some(*start), None)
            }
            Command::Note(NoteCommand::Resize { track, clip, note, len }) => {
                (*track, *clip, *note, None, Some(*len))
            }
            // It has seen to it itself.
            Command::Clip(ClipCommand::Resize { .. }) => return cmds,
            _ => continue,
        };
        let there = doc.track(track).and_then(|t| t.clips.iter().find(|c| c.id == clip));
        let Some(was) = there.and_then(|c| c.notes.iter().find(|n| n.id == note).filter(|n| n.start < c.len))
        else {
            continue;
        };
        let at = now.entry(note).or_insert((was.start, was.len));
        *at = (start.unwrap_or(at.0), len.unwrap_or(at.1));
        let end = at.0 + at.1;
        if end > was.start + was.len {
            let far = ends.entry((track, clip)).or_insert(end);
            *far = end.max(*far);
        }
    }
    let longer = ends.into_iter().filter_map(|((track, clip), end)| grow(doc, track, clip, end));
    let longer: Vec<Command> = longer.collect();
    cmds.extend(longer);
    cmds
}

/// Move horizontally by `delta`. Starts clamp at zero.
pub fn nudge(groups: &[Group], delta: MusicalTime) -> Vec<Command> {
    move_by(groups, 0, delta)
}

/// The notes a whole bar later or earlier, or `None` if there is not a bar to go
/// back: going some of the way would put them somewhere else in their bar.
///
/// A bar is as long as the one the first of them is in; going back, as the one
/// before it, so that there and back is where they were.
pub fn by_bar(tempo: &TempoMap, groups: &[Group], later: bool) -> Option<Vec<Command>> {
    let first = (groups.iter())
        .filter_map(|g| Some(g.start + g.notes.iter().map(|n| n.start).min()?))
        .min()?;
    let dt = match later {
        true => tempo.ticks_per_bar(first),
        false => {
            let bar = tempo.start_of_bar(tempo.bar_beat_at(first).bar);
            let before = MusicalTime((bar.0 - 1).max(0));
            MusicalTime::ZERO - tempo.ticks_per_bar(before)
        }
    };
    (travel(groups, dt) == dt).then(|| nudge(groups, dt))
}

/// The commit of a multi-note drag: a pitch delta and a time delta in one
/// batch, since one move carries both axes.
///
/// They all go as far as the first of them can, so that what is moved against
/// the start of a clip keeps its rhythm.
pub fn move_by(groups: &[Group], dpitch: i32, dt: MusicalTime) -> Vec<Command> {
    let dt = travel(groups, dt);
    let mut cmds = Vec::new();
    for g in groups {
        for n in &g.notes {
            cmds.push(moved(g, n, pitch(n.pitch as i32 + dpitch), n.start + dt));
        }
    }
    cmds
}

/// Resize by `dlen`, floored at `min` so a note never collapses to nothing. One
/// that is shorter than that already stays as it is when it is shortened.
///
/// `from_left` is an edge drag on the **left**: the right edge stays put and
/// the start moves with the length. If the start would go negative the note is
/// pinned at zero and keeps whatever length that leaves.
pub fn resize_by(
    groups: &[Group],
    dlen: MusicalTime,
    min: MusicalTime,
    from_left: bool,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        for n in &g.notes {
            let floor = min.min(n.len).max(MusicalTime(1));
            let want = (n.len + dlen).max(floor);
            if !from_left {
                cmds.push(resized(g, n, want));
                continue;
            }
            let right = n.start + n.len;
            let start = at_least_zero(right - want);
            let len = MusicalTime((right - start).0.max(floor.0));
            cmds.push(moved(g, n, n.pitch, start));
            cmds.push(resized(g, n, len));
        }
    }
    cmds
}

/// Every note of the selected clips, each clip's a group.
pub fn all_of(doc: &Document, sel: &Selection) -> Vec<Group> {
    let clips = doc.tracks.iter().flat_map(|t| t.clips.iter().map(|c| (t.id, c)));
    let picked = clips.filter(|(_, c)| sel.clips().contains(c.id) && !c.notes.is_empty());
    picked
        .map(|(track, c)| {
            let mut notes = c.notes.clone();
            notes.sort_by_key(|n| (n.start, n.id));
            Group { track, clip: c.id, start: c.start, notes }
        })
        .collect()
}

/// How many of these begin beside a `grid` line of the song.
pub fn off_grid(groups: &[Group], grid: MusicalTime) -> usize {
    let starts = groups.iter().flat_map(|g| g.notes.iter().map(move |n| g.start + n.start));
    starts.filter(|at| at.quantize(grid) != *at).count()
}

/// Snap starts to the nearest `grid` line of the song, and lengths too when
/// `lengths` is set — FL/Live's "quantize start" against "quantize start +
/// duration". A quantized length never goes below one grid step. A clip begins
/// earlier where the line is before it: see [`room_before`].
pub fn quantize(doc: &Document, groups: &[Group], grid: MusicalTime, lengths: bool) -> Vec<Command> {
    let g_ticks = grid.0.max(1);
    let round = |t: MusicalTime| MusicalTime((t.0 + g_ticks / 2).div_euclid(g_ticks) * g_ticks);
    let mut to = groups.to_vec();
    for g in &mut to {
        let start = g.start;
        g.notes.iter_mut().for_each(|n| n.start = round(start + n.start) - start);
    }
    let mut cmds = room_before(doc, &mut to, |_, _| {});
    for g in &to {
        for n in &g.notes {
            cmds.push(moved(g, n, n.pitch, n.start));
            if lengths {
                cmds.push(resized(g, n, MusicalTime(round(n.len).0.max(g_ticks))));
            }
        }
    }
    cmds
}

/// The notes of `clip` counted from `by` earlier, which is where it begins now.
pub fn later(groups: &mut [Group], clip: ClipId, by: MusicalTime) {
    for g in groups.iter_mut().filter(|g| g.clip == clip) {
        g.start -= by;
        g.notes.iter_mut().for_each(|n| n.start += by);
    }
}

/// Set every selected note's velocity (clamped to `[0, 1]`).
pub fn set_velocity(groups: &[Group], velocity: f32) -> Vec<Command> {
    groups
        .iter()
        .flat_map(|g| g.notes.iter().map(move |n| revelocity(g, n, velocity)))
        .collect()
}

/// Delete every selected note.
pub fn delete(groups: &[Group]) -> Vec<Command> {
    groups
        .iter()
        .flat_map(|g| {
            g.notes.iter().map(move |n| {
                NoteCommand::Remove {
                    track: g.track,
                    clip: g.clip,
                    note: n.id,
                }
                .into()
            })
        })
        .collect()
}

/// Copy: re-anchor every note to the **earliest selected start across the whole
/// selection**, so a cross-clip copy keeps the clips' relative offsets and a
/// paste re-lays the group at one position.
///
/// Note that this is the one place where clips *are* compared to each other —
/// and it uses clip-local starts, which is right only because a paste puts them
/// back relative to a single anchor too. Copying notes from clips at different
/// timeline positions and pasting them into one clip flattens them together;
/// that is what "paste at the cursor" means.
pub fn copy(groups: &[Group]) -> Vec<CopiedNote> {
    let anchor = groups
        .iter()
        .map(Group::first)
        .min()
        .unwrap_or(MusicalTime::ZERO);
    groups
        .iter()
        .flat_map(|g| &g.notes)
        .map(|n| CopiedNote {
            pitch: n.pitch,
            at: at_least_zero(n.start - anchor),
            len: n.len,
            velocity: n.velocity,
            expression: n.expression.clone(),
        })
        .collect()
}

/// Paste at `at`, minting a fresh id per note. The group's leftmost note lands
/// exactly on `at`.
pub fn paste(
    track: TrackId,
    clip: ClipId,
    clipboard: &[CopiedNote],
    at: MusicalTime,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let at = at_least_zero(at);
    let mut out = Vec::new();
    for c in clipboard {
        let note = ids.note();
        out.push(
            NoteCommand::Add {
                track,
                clip,
                note,
                pitch: c.pitch,
                start: at + c.at,
                len: c.len,
                velocity: c.velocity,
            }
            .into(),
        );
        out.extend(c.expression.commands(track, clip, note));
    }
    own_phrases(&mut out, ids);
    out
}

/// Cut every note into `n` equal notes end to end: a ratchet, a roll, a
/// held note turned into repeated ones. The first keeps the note's id and
/// anything written on it; the rest are new, in its phrase if it is in one, and
/// returned. A note too short
/// to make `n` of at least `min` makes as many as fit.
pub fn divide(
    groups: &[Group],
    n: u32,
    min: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let mut cmds = Vec::new();
    let mut fresh = Vec::new();
    let min = min.0.max(1);
    for g in groups {
        for note in &g.notes {
            let parts = (n.clamp(1, 64) as i64).min(note.len.0 / min);
            if parts < 2 {
                continue;
            }
            // Whole ticks: the last part takes up what the division left.
            let each = note.len.0 / parts;
            cmds.push(resized(g, note, MusicalTime(each)));
            for k in 1..parts {
                let id = ids.note();
                fresh.push((g.clip, id));
                let start = note.start + MusicalTime(k * each);
                let len = match k == parts - 1 {
                    true => note.len.0 - k * each,
                    false => each,
                };
                cmds.push(
                    NoteCommand::Add {
                        track: g.track,
                        clip: g.clip,
                        note: id,
                        pitch: note.pitch,
                        start,
                        len: MusicalTime(len),
                        velocity: note.velocity,
                    }
                    .into(),
                );
                if let phrase @ Some(_) = note.expression.phrase {
                    let (track, clip) = (g.track, g.clip);
                    cmds.push(NoteCommand::SetPhrase { track, clip, note: id, phrase }.into());
                }
                cmds.extend(on_channel(g, id, note.expression.channel));
                cmds.extend(off_key(g, id, note.expression.tune));
            }
        }
    }
    (cmds, fresh)
}

/// What puts a note just written on a channel: nothing, for the first.
pub(crate) fn on_channel(g: &Group, note: NoteId, channel: u8) -> Vec<Command> {
    let own = Expression {
        channel,
        ..Expression::default()
    };
    own.commands(g.track, g.clip, note).collect()
}

/// What puts a note just written so many cents off its key: nothing, for none.
pub(crate) fn off_key(g: &Group, note: NoteId, tune: f32) -> Vec<Command> {
    let own = Expression {
        tune,
        ..Expression::default()
    };
    own.commands(g.track, g.clip, note).collect()
}

/// Cut every selected note that the clip-local position `at(group)` falls
/// inside, there: the note ends at the cut, and a new note of the same pitch
/// and velocity carries on to where it used to end. Returns the new notes.
pub fn split_at(
    groups: &[Group],
    at: impl Fn(&Group) -> MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let mut cmds = Vec::new();
    let mut fresh = Vec::new();
    for g in groups {
        let cut = at(g);
        for n in &g.notes {
            let end = n.start + n.len;
            if !(n.start < cut && cut < end) {
                continue;
            }
            cmds.push(resized(g, n, cut - n.start));
            let id = ids.note();
            fresh.push((g.clip, id));
            cmds.push(
                NoteCommand::Add {
                    track: g.track,
                    clip: g.clip,
                    note: id,
                    pitch: n.pitch,
                    start: cut,
                    len: end - cut,
                    velocity: n.velocity,
                }
                .into(),
            );
            // The second half goes on bending where the whole note was.
            cmds.extend(
                n.expression
                    .shifted(cut - n.start)
                    .commands(g.track, g.clip, id)
                    .collect::<Vec<_>>(),
            );
        }
    }
    (cmds, fresh)
}

/// The command that lengthens `clip` to hold notes up to `end` — clip-local —
/// out to the next bar line, or nothing when it already holds them.
///
/// For the verbs that put notes after what is there: a note past a clip's end
/// is neither drawn nor heard, so a duplicate of a clip's last bar that did
/// not grow the clip would look like a duplicate that did nothing.
pub fn grow(doc: &Document, track: TrackId, clip: ClipId, end: MusicalTime) -> Option<Command> {
    let c = doc.track(track)?.clips.iter().find(|c| c.id == clip)?;
    if end <= c.len {
        return None;
    }
    let last = c.start + end - MusicalTime(1);
    let len = doc.tempo.next_bar(last) - c.start;
    Some(applause_model::clip::ClipCommand::Resize { track, clip, len }.into())
}

/// Room before the clips whose first note now wants to begin before they do:
/// what has each begin as much earlier, with its notes where they are in the
/// song, up to the clip before it on its track and no further.
///
/// A note of `groups` that wants to begin before its clip has a start below
/// zero. They come back counted from where the clip begins now, and none is
/// before that; `earlier` is told which clips it was, and by how much.
pub fn room_before(
    doc: &Document,
    groups: &mut [Group],
    mut earlier: impl FnMut(ClipId, MusicalTime),
) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let on = doc.track(g.track).map(|t| &t.clips);
        if let Some(c) = on.and_then(|clips| clips.iter().find(|c| c.id == g.clip)) {
            let ends = on.into_iter().flatten().map(|o| o.start + o.len);
            let free = ends.filter(|end| *end <= c.start).max().unwrap_or(MusicalTime::ZERO);
            let by = (MusicalTime::ZERO - g.first()).min(c.start - free);
            if by > MusicalTime::ZERO {
                cmds.extend(super::clips::slide_start(g.track, c, c.start - by));
                later(std::slice::from_mut(g), c.id, by);
                earlier(c.id, by);
            }
        }
        g.notes.iter_mut().for_each(|n| n.start = at_least_zero(n.start));
    }
    cmds
}

/// A copy of the selection, `dpitch` semitones and `dt` away — a drag that
/// copies instead of moving. Pitches clamp as a move's do; the originals stay.
/// Returns the new ids, so the caller can select the copy.
pub fn copy_by(
    groups: &[Group],
    dpitch: i32,
    dt: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let mut cmds = Vec::new();
    let mut fresh = Vec::new();
    for g in groups {
        for n in &g.notes {
            let id = ids.note();
            fresh.push((g.clip, id));
            cmds.push(
                NoteCommand::Add {
                    track: g.track,
                    clip: g.clip,
                    note: id,
                    pitch: pitch(n.pitch as i32 + dpitch),
                    start: at_least_zero(n.start + dt),
                    len: n.len,
                    velocity: n.velocity,
                }
                .into(),
            );
            cmds.extend(n.expression.commands(g.track, g.clip, id));
        }
    }
    own_phrases(&mut cmds, ids);
    (cmds, fresh)
}

/// Duplicate in place, offset by `offset` — typically the selection's own span,
/// so the copy sits immediately after. Returns the new ids so the caller can
/// select the copy, which is what makes repeated duplicates chain.
pub fn duplicate(
    groups: &[Group],
    offset: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let mut cmds = Vec::new();
    let mut fresh = Vec::new();
    for g in groups {
        for n in &g.notes {
            let id = ids.note();
            fresh.push((g.clip, id));
            cmds.push(
                NoteCommand::Add {
                    track: g.track,
                    clip: g.clip,
                    note: id,
                    pitch: n.pitch,
                    start: at_least_zero(n.start + offset),
                    len: n.len,
                    velocity: n.velocity,
                }
                .into(),
            );
            cmds.extend(n.expression.commands(g.track, g.clip, id));
        }
    }
    own_phrases(&mut cmds, ids);
    (cmds, fresh)
}

/// How far apart, in seconds, the notes of a rolled chord may be struck, and
/// how long the whole of it may take.
const ROLLED: (f64, f64) = (0.12, 0.6);
/// As many as are ever heard at once.
const MOST_LED: usize = 10;

/// What is heard of many notes as they are moved: **the first of them, with the
/// chord it is in**, and never the lot. Each with where it is in the song, in
/// order of start and then of pitch; there are ten at most.
///
/// A chord may be rolled. One note after another belongs to it while each comes
/// within an eighth of a second of the one before and *all are still held* a
/// good way into it: the notes of a quick run are close together as well, but
/// let go of each other.
pub fn lead(
    notes: impl Iterator<Item = (MusicalTime, Note)> + Clone,
    tempo: &TempoMap,
) -> Vec<(MusicalTime, Note)> {
    let Some(first) = notes.clone().map(|n| n.0).min() else {
        return Vec::new();
    };
    let began = tempo.seconds_at(first);
    // By the clock only for the few that could be in it.
    let near = first + MusicalTime(PPQN * 16);
    let mut near: Vec<_> = notes
        .filter(|(at, _)| *at == first || *at < near && tempo.seconds_at(*at) - began <= ROLLED.1)
        .collect();
    near.sort_by_key(|(at, n)| (*at, n.pitch, n.id));
    let mut out: Vec<(MusicalTime, Note)> = Vec::new();
    for (at, n) in near {
        let joins = out.last().is_none_or(|(last, _)| {
            let held = |(from, o): &(MusicalTime, Note)| {
                (*from + o.len).0 >= at.0 + o.len.0.min(n.len.0) / 2
            };
            at == first
                || tempo.seconds_at(at) - tempo.seconds_at(*last) <= ROLLED.0 && out.iter().all(held)
        });
        if !joins || out.len() == MOST_LED {
            break;
        }
        out.push((at, n));
    }
    out
}

/// The most copies one pull makes.
pub const MOST_REPEATS: i64 = 512;

/// The notes over again every `every`, as far as `until` says each clip's go:
/// a note that would begin there or later is left out, and one that would go on
/// past it is cut short. Returns the new ids.
pub fn repeats(
    groups: &[Group],
    every: MusicalTime,
    until: impl Fn(&Group) -> MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let (mut cmds, mut fresh) = (Vec::new(), Vec::new());
    if every < SHORTEST {
        return (cmds, fresh);
    }
    for k in 1..=MOST_REPEATS {
        let by = every * k;
        let mut turn = groups.to_vec();
        for g in &mut turn {
            let end = until(g) - by;
            g.notes.retain(|n| n.start < end);
            for n in &mut g.notes {
                n.len = n.len.min((end - n.start).max(SHORTEST));
            }
        }
        turn.retain(|g| !g.notes.is_empty());
        if turn.is_empty() {
            break;
        }
        let (batch, made) = duplicate(&turn, by, ids);
        cmds.extend(batch);
        fresh.extend(made);
    }
    (cmds, fresh)
}

/// The whole selection's extent, across clips.
pub fn span(groups: &[Group]) -> MusicalTime {
    let lo = groups.iter().map(Group::first).min();
    let hi = groups.iter().map(Group::last).max();
    match (lo, hi) {
        (Some(lo), Some(hi)) => MusicalTime((hi - lo).0.max(0)),
        _ => MusicalTime::ZERO,
    }
}

/// **Retrograde**: mirror the group in time within its own span, so the order
/// of the notes reverses while lengths and pitches stay put. A note that *ended*
/// at the span's right edge now *begins* at its left.
pub fn reverse(groups: &[Group]) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        if g.notes.is_empty() {
            continue;
        }
        let (lo, hi) = (g.first(), g.last());
        for n in &g.notes {
            cmds.push(moved(g, n, n.pitch, lo + hi - (n.start + n.len)));
        }
    }
    cmds
}

/// **Invert** pitches about the group's own axis, so the lowest note becomes
/// the highest. The axis is the selection's range rather than a fixed pitch,
/// which is what makes inverting twice the identity.
pub fn invert_pitch(groups: &[Group]) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let lo = g.notes.iter().map(|n| n.pitch as i32).min().unwrap_or(0);
        let hi = g.notes.iter().map(|n| n.pitch as i32).max().unwrap_or(0);
        for n in &g.notes {
            cmds.push(moved(g, n, pitch(lo + hi - n.pitch as i32), n.start));
        }
    }
    cmds
}

/// **Stretch** in time by `factor`, anchored at the group's earliest start:
/// distance from the anchor and length both scale. Lengths floor at `min`.
pub fn stretch(groups: &[Group], factor: f64, min: MusicalTime) -> Vec<Command> {
    let f = factor.max(1e-6);
    let floor = MusicalTime(min.0.max(1));
    let scale = |t: i64| (t as f64 * f).round() as i64;
    let mut cmds = Vec::new();
    for g in groups {
        if g.notes.is_empty() {
            continue;
        }
        let anchor = g.first();
        for n in &g.notes {
            let start = MusicalTime(anchor.0 + scale((n.start - anchor).0));
            cmds.push(moved(g, n, n.pitch, start));
            cmds.push(resized(g, n, MusicalTime(scale(n.len.0).max(floor.0))));
            cmds.extend(stretched_lines(g, n, scale));
        }
    }
    cmds
}

/// Stretch in time **about a point**: the notes of each group as they are
/// when the stretch `old` long, of which `anchor(group)` is the end that
/// stays put, has become `new` long. What a handle dragged on the side of a
/// selection does: the other side does not move.
///
/// Positions scale from the anchor and lengths by the same; a length floors
/// at `min`, and nothing starts before its clip does.
pub fn stretch_about(
    groups: &[Group],
    anchor: impl Fn(&Group) -> MusicalTime,
    (old, new): (MusicalTime, MusicalTime),
    min: MusicalTime,
) -> Vec<Command> {
    if old.0 <= 0 || new.0 <= 0 || old == new {
        return Vec::new();
    }
    let scale = |t: i64| (t as i128 * new.0 as i128 / old.0 as i128) as i64;
    let floor = min.0.max(1);
    let mut cmds = Vec::new();
    for g in groups {
        let about = anchor(g);
        for n in &g.notes {
            let start = MusicalTime((about.0 + scale((n.start - about).0)).max(0));
            let len = MusicalTime(scale(n.len.0).max(floor));
            if start != n.start {
                cmds.push(moved(g, n, n.pitch, start));
            }
            if len != n.len {
                cmds.push(resized(g, n, len));
            }
            cmds.extend(stretched_lines(g, n, scale));
        }
    }
    cmds
}

/// The bend and the modulation of a note that is stretched: a slide into the
/// next note is still into it.
fn stretched_lines(g: &Group, n: &Note, scale: impl Fn(i64) -> i64) -> Vec<Command> {
    let mut to = n.expression.clone();
    for which in Expr::ALL {
        for p in to.get_mut(which) {
            p.at = MusicalTime(scale(p.at.0));
        }
    }
    express(g, n, &to)
}

/// **Legato**: extend each note so it runs up to the next chord.
///
/// Notes that start on the same tick form one chord; every note in a chord is
/// resized to meet the next chord's start. The last chord has no successor and
/// is left alone, and a resize is emitted only where the length actually
/// changes — so an already-legato passage produces nothing.
pub fn legato(groups: &[Group]) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        // On ticks, "the same start" is the same number.
        let mut starts: Vec<MusicalTime> = g.notes.iter().map(|n| n.start).collect();
        starts.sort_unstable();
        for n in &g.notes {
            let Some(&next) = starts.iter().find(|s| **s > n.start) else {
                continue;
            };
            let len = next - n.start;
            if len != n.len {
                cmds.push(resized(g, n, len));
            }
        }
    }
    cmds
}

/// Indices of a group's notes by channel and pitch, each run in start order — the spine of
/// [`remove_overlaps`] and [`glue`], which both walk same-pitch runs in time. On
/// another channel it is another part's.
fn by_pitch(g: &Group) -> BTreeMap<(u8, u8), Vec<usize>> {
    let mut out: BTreeMap<(u8, u8), Vec<usize>> = BTreeMap::new();
    for (i, n) in g.notes.iter().enumerate() {
        out.entry((n.expression.channel, n.pitch)).or_default().push(i);
    }
    for run in out.values_mut() {
        run.sort_by_key(|&i| (g.notes[i].start, g.notes[i].id));
    }
    out
}

/// **Remove overlaps**: within each pitch, trim a note that runs into the next
/// same-pitch note so it stops where that one starts. Same-pitch only, so a
/// chord's stacked pitches do not shorten each other.
///
/// The "does this pair even overlap?" check is not redundant with the "did the
/// length change?" one below it: a pair of *abutting* notes shorter than `min`
/// would otherwise be **lengthened** to the floor, which is the opposite of
/// removing an overlap.
pub fn remove_overlaps(groups: &[Group], min: MusicalTime) -> Vec<Command> {
    let floor = MusicalTime(min.0.max(1));
    let mut cmds = Vec::new();
    for g in groups {
        for run in by_pitch(g).values() {
            for w in run.windows(2) {
                let (cur, next) = (&g.notes[w[0]], &g.notes[w[1]]);
                if cur.start + cur.len <= next.start {
                    continue;
                }
                let len = MusicalTime((next.start - cur.start).0.max(floor.0));
                if len != cur.len {
                    cmds.push(resized(g, cur, len));
                }
            }
        }
    }
    cmds
}

/// **Glue**: make one note of each run of notes at one pitch that has no more
/// than `gap` between any of them and the next. Where all of a clip's are at one
/// pitch they are one run, whatever is between them.
///
/// A run collapses to its **earliest** note, resized to the union's extent,
/// with the others removed. The kept note keeps its own velocity; the others'
/// are discarded. It bends where each of them did, and says what they said.
pub fn glue(groups: &[Group], gap: MusicalTime) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let pitches = by_pitch(g);
        let gap = match pitches.len() {
            1 => MusicalTime(i64::MAX / 2),
            _ => gap,
        };
        for run in pitches.values() {
            let run: Vec<&Note> = run.iter().map(|&i| &g.notes[i]).collect();
            let mut rest = &run[..];
            while let Some(first) = rest.first() {
                let mut end = first.start + first.len;
                let mut many = 1;
                while let Some(next) = rest.get(many).filter(|n| n.start - end <= gap) {
                    end = end.max(next.start + next.len);
                    many += 1;
                }
                let (one, after) = rest.split_at(many);
                rest = after;
                if many < 2 {
                    continue;
                }
                let len = end - first.start;
                if len != first.len {
                    cmds.push(resized(g, first, len));
                }
                cmds.extend(express(g, first, &joined(one, &sounds)));
                for n in &one[1..] {
                    cmds.push(
                        NoteCommand::Remove {
                            track: g.track,
                            clip: g.clip,
                            note: n.id,
                        }
                        .into(),
                    );
                }
            }
        }
    }
    cmds
}

/// What a note sounds in twelve equal steps, its line aside.
fn sounds(n: &Note) -> f32 {
    f32::from(n.pitch) + n.expression.tune / 100.0
}

/// What makes `n`'s expression `to`, and nothing of what it is already.
pub(crate) fn express(g: &Group, n: &Note, to: &Expression) -> Vec<Command> {
    let (track, clip, note) = (g.track, g.clip, n.id);
    let mut cmds: Vec<Command> = Vec::new();
    for which in Expr::ALL {
        if n.expression.get(which) != to.get(which) {
            let points = to.get(which).to_vec();
            cmds.push(
                NoteCommand::SetExpression {
                    track,
                    clip,
                    note,
                    which,
                    points,
                }
                .into(),
            );
        }
    }
    if n.expression.mark != to.mark {
        let mark = to.mark.clone();
        cmds.push(NoteCommand::SetMark { track, clip, note, mark }.into());
    }
    if n.expression.phrase != to.phrase {
        let phrase = to.phrase;
        cmds.push(NoteCommand::SetPhrase { track, clip, note, phrase }.into());
    }
    if n.expression.muted != to.muted {
        let muted = to.muted;
        cmds.push(NoteCommand::SetMuted { track, clip, note, muted }.into());
    }
    if n.expression.channel != to.channel {
        let channel = to.channel;
        cmds.push(NoteCommand::SetChannel { track, clip, note, channel }.into());
    }
    if n.expression.tune != to.tune {
        let cents = to.tune;
        cmds.push(NoteCommand::SetTune { track, clip, note, cents }.into());
    }
    if n.expression.string != to.string {
        let string = to.string;
        cmds.push(NoteCommand::SetString { track, clip, note, string }.into());
    }
    if n.expression.release != to.release {
        let release = to.release;
        cmds.push(NoteCommand::SetRelease { track, clip, note, release }.into());
    }
    cmds
}

/// The expression of one note made of `run`, which come one after another and
/// may overlap: each says what it said until the next begins, and at the pitch
/// it said it, which is to be within reach of the first. It is muted if they
/// all are, on the first's channel, let go of as the last is, and in a phrase if
/// one of them is.
pub(super) fn joined(run: &[&Note], sounds: &dyn Fn(&Note) -> f32) -> Expression {
    let mut out = Expression {
        muted: run.iter().all(|n| n.expression.muted),
        phrase: run.iter().find_map(|n| n.expression.phrase),
        channel: run.first().map_or(0, |n| n.expression.channel),
        tune: run.first().map_or(0.0, |n| n.expression.tune),
        string: run.first().and_then(|n| n.expression.string),
        release: run.last().map_or(0.0, |n| n.expression.release),
        ..Expression::default()
    };
    for n in run {
        out.mark = super::marks::joined(&out.mark, &n.expression.mark);
    }
    let Some((from, pitch)) = run.first().map(|n| (n.start, sounds(n))) else {
        return out;
    };
    for which in Expr::ALL {
        let off = |n: &Note| match which {
            Expr::Pitch => sounds(n) - pitch,
            Expr::Modulation | Expr::Pressure => 0.0,
        };
        let plain = |n: &&Note| n.expression.get(which).is_empty() && off(n) == 0.0;
        if run.iter().all(plain) {
            continue;
        }
        let mut points: Vec<ExprPoint> = Vec::new();
        for (k, n) in run.iter().enumerate() {
            let len = match run.get(k + 1) {
                Some(next) => n.len.min(next.start - n.start),
                None => n.len,
            };
            let line = n.expression.get(which);
            let mut own = until(&since(line, MusicalTime::ZERO), len);
            if own.is_empty() {
                let level = |at| ExprPoint::new(at, which.rest());
                own = vec![level(MusicalTime::ZERO), level(len)];
            }
            let placed = |p: ExprPoint| ExprPoint {
                at: n.start - from + p.at,
                value: p.value + off(n),
                ..p
            };
            points.extend(own.into_iter().map(placed));
        }
        *out.get_mut(which) = needed(points);
    }
    out
}

/// `points` without those the line between their neighbours goes through.
fn needed(points: Vec<ExprPoint>) -> Vec<ExprPoint> {
    let mut out: Vec<ExprPoint> = Vec::with_capacity(points.len());
    for p in points {
        while let [.., a, b] = out[..] {
            let line = applause_model::note::value_at(&[a, p], b.at);
            let curved = !a.join.is_straight() || !b.join.is_straight();
            if curved || a.at == p.at || line.is_none_or(|v| (v - b.value).abs() > 1e-4) {
                break;
            }
            out.pop();
        }
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

/// **Velocity ramp**: lerp velocities by start position, `from` at the earliest
/// start to `to` at the latest. A group whose notes share a start flattens to
/// `from` rather than dividing by zero.
pub fn velocity_ramp(groups: &[Group], from: f32, to: f32) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        let lo = g
            .notes
            .iter()
            .map(|n| n.start)
            .min()
            .unwrap_or(MusicalTime::ZERO);
        let hi = g
            .notes
            .iter()
            .map(|n| n.start)
            .max()
            .unwrap_or(MusicalTime::ZERO);
        let span = (hi - lo).0;
        for n in &g.notes {
            let t = match span > 0 {
                true => (n.start - lo).0 as f32 / span as f32,
                false => 0.0,
            };
            cmds.push(revelocity(g, n, from + (to - from) * t));
        }
    }
    cmds
}

/// **Humanize**: jitter each start by up to `±time` ticks and each velocity by
/// up to `±vel`, for a hand-played feel.
///
/// Randomness is *injected* — `rand()` yields a value in `[0, 1)` — so the op
/// stays pure and a test passes a fixed sequence. Two draws per note, in order:
/// time first, then velocity.
pub fn humanize(
    groups: &[Group],
    time: MusicalTime,
    vel: f32,
    mut rand: impl FnMut() -> f64,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    for g in groups {
        for n in &g.notes {
            let dt = ((rand() * 2.0 - 1.0) * time.0 as f64).round() as i64;
            let dv = (rand() * 2.0 - 1.0) as f32 * vel;
            cmds.push(moved(g, n, n.pitch, n.start + MusicalTime(dt)));
            cmds.push(revelocity(g, n, n.velocity + dv));
        }
    }
    cmds
}

/// A pitch's name and octave, scientific-pitch style: `60 -> "C4"`.
pub fn pitch_name(p: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[(p % 12) as usize], p as i32 / 12 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    const BEAT: i64 = PPQN;

    fn note(id: u64, pitch: u8, start: i64, len: i64, velocity: f32) -> Note {
        Note {
            expression: Default::default(),
            id: NoteId(id),
            pitch,
            start: MusicalTime(start),
            len: MusicalTime(len),
            velocity,
        }
    }

    /// C4@0 len 1, E4@1 len 1, G4@2 len 2, in beats.
    fn chord() -> Vec<Group> {
        vec![Group {
            track: TrackId(7),
            clip: ClipId(9),
            start: MusicalTime::ZERO,
            notes: vec![
                note(1, 60, 0, BEAT, 0.8),
                note(2, 64, BEAT, BEAT, 0.5),
                note(3, 67, 2 * BEAT, 2 * BEAT, 1.0),
            ],
        }]
    }

    #[test]
    fn the_lead_is_the_first_chord_rolled_or_not_and_no_more_of_a_large_selection() {
        let tempo = TempoMap::default();
        let led = |notes: &[(u8, i64, i64)]| -> Vec<u8> {
            let all = (1..).zip(notes).map(|(i, &(p, at, len))| (MusicalTime(at), note(i, p, 0, len, 0.8)));
            let all: Vec<_> = all.collect();
            lead(all.into_iter(), &tempo).iter().map(|(_, n)| n.pitch).collect()
        };
        let b = BEAT;
        assert!(led(&[]).is_empty());
        assert_eq!(led(&[(72, 4 * b, b), (60, 0, b), (64, 0, b)]), [60, 64], "struck together");
        // A 32nd apart and all held.
        let r = b / 8;
        let rolled = [(48, 0, 4 * b), (55, r, 4 * b - r), (64, 2 * r, 4 * b - 2 * r), (72, 4 * b, b)];
        assert_eq!(led(&rolled), [48, 55, 64]);
        // As quick, and each let go as the next is struck: a run.
        assert_eq!(led(&[(60, 0, r), (62, r, r), (64, 2 * r, r)]), [60]);
        // Overlapping a little, as legato is, is a run still.
        assert_eq!(led(&[(60, 0, r + r / 4), (62, r, r + r / 4), (64, 2 * r, r)]), [60]);
        // Held, and too slow for one hand's roll.
        assert_eq!(led(&[(60, 0, 4 * b), (64, b / 2, 4 * b), (67, b, 4 * b)]), [60]);
        // A cluster of all there is stops at ten.
        let cluster: Vec<_> = (0..40).map(|i| (40 + i as u8, 0, b)).collect();
        assert_eq!(led(&cluster).len(), 10);
    }

    #[test]
    fn repeats_go_as_far_as_they_are_pulled_and_the_last_is_cut_short() {
        let added = |until: i64| -> Vec<(i64, i64)> {
            let mut ids = IdAlloc::new();
            let end = MusicalTime(until);
            let (cmds, fresh) = repeats(&chord(), MusicalTime(4 * BEAT), |_| end, &mut ids);
            let all: Vec<_> = cmds
                .iter()
                .filter_map(|c| match c {
                    Command::Note(NoteCommand::Add { start, len, .. }) => Some((start.0, len.0)),
                    _ => None,
                })
                .collect();
            assert_eq!(all.len(), fresh.len());
            all
        };
        assert!(added(4 * BEAT).is_empty());
        assert!(added(-BEAT).is_empty(), "pulled back there are none");
        let b = BEAT;
        assert_eq!(
            added(11 * b),
            [(4 * b, b), (5 * b, b), (6 * b, 2 * b), (8 * b, b), (9 * b, b), (10 * b, b)]
        );
    }

    fn starts(cmds: &[Command]) -> Vec<i64> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Move { start, .. }) => Some(start.0),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_bar_is_as_long_as_the_one_it_goes_over_and_there_and_back_is_home() {
        use applause_model::tempo::TempoCommand;
        let mut doc = Document::default();
        // Four beats, and from the second bar on three.
        doc.apply(TempoCommand::SetTimeSignature {
            at: MusicalTime(4 * BEAT),
            numer: 3,
            denom: 4,
        });
        let mut notes = chord();
        let mut go = |later| {
            let cmds = by_bar(&doc.tempo, &notes, later)?;
            let to = starts(&cmds);
            for (n, at) in notes[0].notes.iter_mut().zip(&to) {
                n.start = MusicalTime(*at);
            }
            Some(to[0] / BEAT)
        };
        assert_eq!(go(true), Some(4));
        assert_eq!(go(true), Some(7));
        assert_eq!(go(false), Some(4));
        assert_eq!(go(false), Some(0));
        assert_eq!(go(false), None, "and not some of the way");
    }

    fn lens(cmds: &[Command]) -> Vec<i64> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Resize { len, .. }) => Some(len.0),
                _ => None,
            })
            .collect()
    }

    fn pitches(cmds: &[Command]) -> Vec<u8> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Move { pitch, .. }) => Some(*pitch),
                _ => None,
            })
            .collect()
    }

    fn velocities(cmds: &[Command]) -> Vec<f32> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::SetVelocity { velocity, .. }) => Some(*velocity),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn transpose_clamps_rather_than_dropping() {
        assert_eq!(pitches(&transpose(&chord(), 12)), [72, 76, 79]);
        // A chord that hits the ceiling collapses onto it — it does not vanish,
        // which is what dropping out-of-range notes would look like to a user.
        let high = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 120, 0, BEAT, 0.8), note(2, 127, 0, BEAT, 0.8)],
        }];
        assert_eq!(pitches(&transpose(&high, 24)), [127, 127]);
        assert_eq!(pitches(&transpose(&high, -200)), [0, 0]);
    }

    #[test]
    fn a_move_never_pushes_a_note_before_the_clip_start() {
        let cmds = move_by(&chord(), -3, MusicalTime(-10 * BEAT));
        assert_eq!(starts(&cmds), [0, BEAT, 2 * BEAT], "as far as the first can go, together");
        assert_eq!(pitches(&cmds), [57, 61, 64]);
    }

    #[test]
    fn a_left_edge_drag_keeps_the_right_edge_still() {
        // G4 runs 2..4. Dragging its left edge right by one beat should leave
        // it ending at 4 and one beat long.
        let g = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(3, 67, 2 * BEAT, 2 * BEAT, 1.0)],
        }];
        let cmds = resize_by(&g, MusicalTime(-BEAT), MusicalTime(BEAT / 4), true);
        assert_eq!(starts(&cmds), [3 * BEAT]);
        assert_eq!(lens(&cmds), [BEAT]);

        // Dragging further left than the clip start pins at zero and keeps
        // whatever length that leaves, rather than emitting a negative start.
        let cmds = resize_by(&g, MusicalTime(10 * BEAT), MusicalTime(BEAT / 4), true);
        assert_eq!(starts(&cmds), [0]);
        assert_eq!(lens(&cmds), [4 * BEAT], "the right edge is still at beat 4");
    }

    #[test]
    fn quantize_snaps_starts_and_optionally_lengths() {
        let g = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 60, BEAT + 40, BEAT + 700, 0.8)],
        }];
        let (doc, grid) = (Document::default(), MusicalTime(BEAT / 2));
        assert_eq!(starts(&quantize(&doc, &g, grid, false)), [BEAT]);
        assert!(lens(&quantize(&doc, &g, grid, false)).is_empty(), "starts only");
        assert_eq!(lens(&quantize(&doc, &g, grid, true)), [BEAT + BEAT / 2]);
        // A note shorter than the grid never quantizes to nothing.
        let tiny = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 60, 0, 10, 0.8)],
        }];
        assert_eq!(lens(&quantize(&doc, &tiny, grid, true)), [BEAT / 2]);
    }

    #[test]
    fn copy_then_paste_reproduces_the_layout_somewhere_else() {
        // The chord is deliberately not at zero: a copy that forgot to
        // re-anchor would still round-trip a selection that starts at the top
        // of the timeline, and then fail the first time someone copies a
        // phrase from bar nine.
        let late = vec![Group {
            track: TrackId(7),
            clip: ClipId(9),
            start: MusicalTime::ZERO,
            notes: chord()[0]
                .notes
                .iter()
                .map(|n| {
                    let mut n = n.clone();
                    n.start += MusicalTime(32 * BEAT);
                    n
                })
                .collect(),
        }];
        let cb = copy(&late);
        assert_eq!(
            cb.iter().map(|n| n.at.0).collect::<Vec<_>>(),
            [0, BEAT, 2 * BEAT]
        );
        let mut ids = IdAlloc::new();
        let cmds = paste(TrackId(2), ClipId(3), &cb, MusicalTime(4 * BEAT), &mut ids);
        let placed: Vec<(u8, i64, i64)> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Add {
                    pitch, start, len, ..
                }) => Some((*pitch, start.0, len.0)),
                _ => None,
            })
            .collect();
        assert_eq!(
            placed,
            [
                (60, 4 * BEAT, BEAT),
                (64, 5 * BEAT, BEAT),
                (67, 6 * BEAT, 2 * BEAT)
            ]
        );
    }

    #[test]
    fn a_selection_stretched_from_one_side_leaves_the_other_where_it_is() {
        // C at 0 (a beat), E at 1 (a beat), G at 2 (two beats): four beats.
        let g = chord();
        let read = |cmds: &[Command]| {
            let mut notes: Vec<(i64, i64)> = g[0].notes.iter().map(|n| (n.start.0, n.len.0)).collect();
            for c in cmds {
                match c {
                    Command::Note(NoteCommand::Move { note, start, .. }) => {
                        let i = g[0].notes.iter().position(|n| n.id == *note).unwrap();
                        notes[i].0 = start.0;
                    }
                    Command::Note(NoteCommand::Resize { note, len, .. }) => {
                        let i = g[0].notes.iter().position(|n| n.id == *note).unwrap();
                        notes[i].1 = len.0;
                    }
                    _ => {}
                }
            }
            notes
        };
        let (first, last) = (g[0].first(), g[0].last());
        let whole = last - first;
        // The right side pulled out to twice as long: the left stays.
        let out = stretch_about(&g, |_| first, (whole, whole * 2), MusicalTime(1));
        let now = read(&out);
        assert_eq!(now[0], (first.0, 2 * BEAT));
        assert_eq!(now[2], (first.0 + 4 * BEAT, 4 * BEAT));
        // The left side pushed in to half: the right stays where it ended.
        let out = stretch_about(&g, |_| last, (whole, MusicalTime(whole.0 / 2)), MusicalTime(1));
        let now = read(&out);
        let end = now.iter().map(|(s, l)| s + l).max().unwrap();
        assert_eq!(end, last.0);
        assert_eq!(now[0].0, last.0 - whole.0 / 2);
        // Nothing to do is nothing.
        assert!(stretch_about(&g, |_| first, (whole, whole), MusicalTime(1)).is_empty());
    }

    #[test]
    fn a_notes_own_bend_goes_wherever_the_note_is_copied_and_a_split_bends_on() {
        use applause_model::note::{Expr, ExprPoint};
        let mut g = chord();
        let bend = vec![
            ExprPoint::new(MusicalTime::ZERO, 0.0),
            ExprPoint::new(MusicalTime(2 * BEAT), 2.0),
        ];
        g[0].notes[2].expression.pitch = bend.clone();
        let curves = |cmds: &[Command]| -> Vec<Vec<ExprPoint>> {
            cmds.iter()
                .filter_map(|c| match c {
                    Command::Note(NoteCommand::SetExpression {
                        which: Expr::Pitch,
                        points,
                        ..
                    }) => Some(points.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut ids = IdAlloc::new();
        assert_eq!(
            curves(&duplicate(&g, MusicalTime(4 * BEAT), &mut ids).0),
            std::slice::from_ref(&bend)
        );
        assert_eq!(
            curves(&copy_by(&g, 1, MusicalTime(BEAT), &mut ids).0),
            std::slice::from_ref(&bend)
        );
        let pasted = paste(
            TrackId(7),
            ClipId(9),
            &copy(&g),
            MusicalTime(8 * BEAT),
            &mut ids,
        );
        assert_eq!(curves(&pasted), std::slice::from_ref(&bend));
        // Split G4 (2..4) at 3: the tail starts one beat into the bend.
        let (cmds, _) = split_at(&g, |_| MusicalTime(3 * BEAT), &mut ids);
        assert_eq!(
            curves(&cmds),
            [vec![
                ExprPoint::new(MusicalTime::ZERO, 1.0),
                ExprPoint::new(MusicalTime(BEAT), 2.0),
            ]]
        );
    }

    #[test]
    fn retrograde_is_its_own_inverse() {
        // The property that says the mirror is a mirror: reversing the result
        // of a reverse puts every note back.
        let g = chord();
        let once = reverse(&g);
        assert_eq!(
            starts(&once),
            [3 * BEAT, 2 * BEAT, 0],
            "G4 now begins where C4 did"
        );

        let mut moved = g[0].clone();
        for (n, s) in moved.notes.iter_mut().zip(starts(&once)) {
            n.start = MusicalTime(s);
        }
        moved.notes.sort_by_key(|n| (n.start, n.id));
        let twice = reverse(&[moved]);
        let mut back: Vec<i64> = starts(&twice);
        back.sort_unstable();
        assert_eq!(back, [0, BEAT, 2 * BEAT]);
    }

    #[test]
    fn inversion_is_its_own_inverse() {
        let once = invert_pitch(&chord());
        assert_eq!(pitches(&once), [67, 63, 60], "the lowest and highest swap");
        let mut g = chord()[0].clone();
        for (n, p) in g.notes.iter_mut().zip(pitches(&once)) {
            n.pitch = p;
        }
        assert_eq!(pitches(&invert_pitch(&[g])), [60, 64, 67]);
    }

    #[test]
    fn legato_closes_gaps_and_leaves_a_closed_passage_alone() {
        // C4 0..1, E4 1..2, G4 2..4: already legato, so nothing is emitted for
        // the first two and the last has no successor.
        assert!(
            legato(&chord()).is_empty(),
            "an already-legato passage is a no-op"
        );

        let gapped = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![
                note(1, 60, 0, BEAT / 4, 0.8),
                note(2, 64, BEAT, BEAT / 4, 0.8),
                note(3, 67, 2 * BEAT, BEAT / 4, 0.8),
            ],
        }];
        assert_eq!(lens(&legato(&gapped)), [BEAT, BEAT]);
    }

    #[test]
    fn a_chord_extends_as_one_and_stacked_pitches_do_not_trim_each_other() {
        // Two notes starting on the same tick are one chord: both extend to the
        // next chord, and neither shortens the other (that is same-pitch work).
        let g = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![
                note(1, 60, 0, BEAT / 4, 0.8),
                note(2, 64, 0, BEAT / 4, 0.8),
                note(3, 67, 2 * BEAT, BEAT, 0.8),
            ],
        }];
        assert_eq!(lens(&legato(&g)), [2 * BEAT, 2 * BEAT]);
        assert!(
            remove_overlaps(&g, MusicalTime(1)).is_empty(),
            "different pitches"
        );
    }

    #[test]
    fn overlaps_are_trimmed_exactly_where_the_next_note_starts() {
        let g = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 60, 0, 3 * BEAT, 0.8), note(2, 60, BEAT, BEAT, 0.8)],
        }];
        assert_eq!(lens(&remove_overlaps(&g, MusicalTime(1))), [BEAT]);
        // Exactly abutting is not overlapping.
        let abut = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 60, 0, BEAT, 0.8), note(2, 60, BEAT, BEAT, 0.8)],
        }];
        assert!(remove_overlaps(&abut, MusicalTime(1)).is_empty());

        // And abutting notes *shorter than the floor* are still left alone. A
        // de-overlap that lengthens notes is not a de-overlap.
        let short = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 60, 0, 30, 0.8), note(2, 60, 30, 30, 0.8)],
        }];
        assert!(remove_overlaps(&short, MusicalTime(BEAT)).is_empty());
    }

    #[test]
    fn notes_on_another_channel_are_neither_glued_nor_trimmed() {
        let mut g = chord();
        g[0].notes = vec![
            note(1, 60, 0, 2 * BEAT, 0.8),
            note(2, 60, BEAT, 2 * BEAT, 0.5),
        ];
        g[0].notes[1].expression.channel = 9;
        assert_eq!(glue(&g, MusicalTime(BEAT)), []);
        assert_eq!(remove_overlaps(&g, MusicalTime(1)), []);
        g[0].notes[0].expression.channel = 9;
        assert_eq!(glue(&g, MusicalTime(BEAT)).len(), 2, "one longer, one gone");
    }

    #[test]
    fn glue_merges_a_run_into_its_earliest_note() {
        let g = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![
                note(1, 60, 0, BEAT, 0.8),
                note(2, 60, BEAT, BEAT, 0.2),
                note(3, 60, 3 * BEAT, BEAT, 0.4),
                note(4, 64, 0, BEAT, 0.8),
            ],
        }];
        let cmds = glue(&g, MusicalTime::ZERO);
        assert_eq!(lens(&cmds), [2 * BEAT], "the first two abut and merge");
        let removed: Vec<u64> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Remove { note, .. }) => Some(note.0),
                _ => None,
            })
            .collect();
        assert_eq!(removed, [2], "the third stands alone and survives");
    }

    #[test]
    fn a_velocity_ramp_spreads_across_the_selection() {
        let v = velocity_ramp(&chord(), 0.0, 1.0);
        assert_eq!(velocities(&v), [0.0, 0.5, 1.0]);
        // Every note on the same tick: no span to divide by, so everyone gets
        // the start value instead of a NaN.
        let stacked = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: vec![note(1, 60, 0, BEAT, 0.1), note(2, 64, 0, BEAT, 0.1)],
        }];
        assert_eq!(
            velocities(&velocity_ramp(&stacked, 0.25, 1.0)),
            [0.25, 0.25]
        );
    }

    #[test]
    fn humanize_draws_time_then_velocity_and_stays_in_range() {
        // A fixed sequence, so the op is a function. The order matters: a
        // caller reproducing a "feel" from a seed depends on it.
        let draws = [0.0, 1.0, 1.0, 0.0];
        let mut i = 0;
        let two = vec![Group {
            track: TrackId(1),
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            notes: chord()[0].notes[..2].to_vec(),
        }];
        let cmds = humanize(&two, MusicalTime(BEAT), 1.0, || {
            i += 1;
            draws[i - 1]
        });
        // note 1: t = -1 beat (clamped to 0), v = 0.8 + 1.0 -> 1.0
        // note 2: t = +1 beat -> beat 2,      v = 0.5 - 1.0 -> 0.0
        assert_eq!(starts(&cmds), [0, 2 * BEAT]);
        assert_eq!(velocities(&cmds), [1.0, 0.0]);
    }

    #[test]
    fn stretch_scales_from_the_anchor() {
        let cmds = stretch(&chord(), 2.0, MusicalTime(1));
        assert_eq!(starts(&cmds), [0, 2 * BEAT, 4 * BEAT]);
        assert_eq!(lens(&cmds), [2 * BEAT, 2 * BEAT, 4 * BEAT]);
        // Squeezing to nothing still leaves playable notes.
        let cmds = stretch(&chord(), 0.0, MusicalTime(BEAT / 8));
        assert_eq!(starts(&cmds), [0, 0, 0]);
        assert_eq!(lens(&cmds), [BEAT / 8; 3]);
    }

    #[test]
    fn a_selection_across_clips_is_transformed_clip_by_clip() {
        // The consequence of the command vocabulary: a note cannot move to
        // another clip, so each clip's part reverses within itself.
        let groups = vec![
            Group {
                track: TrackId(1),
                clip: ClipId(1),
                start: MusicalTime::ZERO,
                notes: vec![note(1, 60, 0, BEAT, 0.8), note(2, 62, BEAT, BEAT, 0.8)],
            },
            Group {
                track: TrackId(2),
                clip: ClipId(2),
                start: MusicalTime::ZERO,
                notes: vec![note(3, 64, 0, BEAT, 0.8), note(4, 65, 3 * BEAT, BEAT, 0.8)],
            },
        ];
        let cmds = reverse(&groups);
        assert_eq!(starts(&cmds), [BEAT, 0, 3 * BEAT, 0]);
        let clips: Vec<u64> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Move { clip, .. }) => Some(clip.0),
                _ => None,
            })
            .collect();
        assert_eq!(clips, [1, 1, 2, 2], "each command names its own clip");
    }

    #[test]
    fn pitch_names_are_scientific() {
        assert_eq!(pitch_name(60), "C4");
        assert_eq!(pitch_name(61), "C#4");
        assert_eq!(pitch_name(36), "C2");
        assert_eq!(pitch_name(0), "C-1");
        assert_eq!(pitch_name(127), "G9");
    }
}
