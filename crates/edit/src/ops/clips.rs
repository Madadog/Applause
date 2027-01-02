//! Clip editing: the arrangement's gestures — delete, move, split, merge,
//! copy/cut/paste, duplicate.
//!
//! The unit is a whole clip rather than a note, and unlike notes a clip *does*
//! carry an absolute position, so these ops compare clips to each other
//! freely.
//!
//! # Kinds
//!
//! A clip is MIDI or audio, and the kind-agnostic verbs (move, mute, rename,
//! delete) are why one selection can hold both. Where the kinds genuinely
//! differ — what an `Add` needs, what a split has to carry over — [`Kind`]
//! says which, and every op that has to branch branches once. (Automation is
//! not in clips: a lane is one curve, edited by [`super::points`].)

use applause_model::clip::{AudioClip, AudioSource, Clip, ClipCommand, StretchAlgo};
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::recipe::Made;
use applause_model::track::Track;
use applause_session::compile::{heard, Phrases};
use applause_time::{MusicalTime, TempoMap};

use crate::clipboard::{CopiedClip, CopiedContent, CopiedNote};
use crate::selection::Selection;

/// What a selected clip holds — the axis the kind-agnostic verbs do *not* need
/// and the rest do.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Midi(Clip),
    Audio(AudioClip),
}

/// A selected clip resolved against the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Ref {
    pub track: TrackId,
    pub id: ClipId,
    pub start: MusicalTime,
    pub len: MusicalTime,
    pub muted: bool,
    pub name: Option<String>,
    pub kind: Kind,
}

impl Ref {
    pub fn end(&self) -> MusicalTime {
        self.start + self.len
    }

    pub fn is_midi(&self) -> bool {
        matches!(self.kind, Kind::Midi(_))
    }
}

/// Resolve the clip selection against the document, in timeline order (then by
/// id, so the batch is deterministic).
pub fn of(doc: &Document, sel: &Selection) -> Vec<Ref> {
    let mut out = Vec::new();
    for id in sel.clips().sorted() {
        if let Some(r) = find(doc, id) {
            out.push(r);
        }
    }
    out.sort_by_key(|r| (r.start, r.id));
    out
}

fn of_midi(track: TrackId, c: &Clip) -> Ref {
    Ref {
        track,
        id: c.id,
        start: c.start,
        len: c.len,
        muted: c.muted,
        name: c.name.clone(),
        kind: Kind::Midi(c.clone()),
    }
}

fn of_audio(track: TrackId, c: &AudioClip) -> Ref {
    Ref {
        track,
        id: c.id,
        start: c.start,
        len: c.len,
        muted: c.muted,
        name: c.name.clone(),
        kind: Kind::Audio(c.clone()),
    }
}

/// One clip, whatever kind it is and wherever it lives.
pub fn find(doc: &Document, id: ClipId) -> Option<Ref> {
    doc.tracks.iter().find_map(|t| {
        let midi = t.clips.iter().find(|c| c.id == id);
        let audio = t.audio_clips.iter().find(|c| c.id == id);
        (midi.map(|c| of_midi(t.id, c))).or_else(|| audio.map(|c| of_audio(t.id, c)))
    })
}

/// The selection's extent — the default duplicate offset, so the copy lands
/// immediately after rather than on top.
pub fn span(sel: &[Ref]) -> MusicalTime {
    let lo = sel.iter().map(|c| c.start).min();
    let hi = sel.iter().map(Ref::end).max();
    match (lo, hi) {
        (Some(lo), Some(hi)) => MusicalTime((hi - lo).0.max(0)),
        _ => MusicalTime::ZERO,
    }
}

/// Delete every selected clip.
pub fn delete(sel: &[Ref]) -> Vec<Command> {
    sel.iter()
        .map(|c| {
            ClipCommand::Remove {
                track: c.track,
                clip: c.id,
            }
            .into()
        })
        .collect()
}

/// Move the whole selection by `delta` — the commit of a group body-drag. Every
/// clip shifts by the same amount, so the layout is preserved; starts clamp at
/// zero. The other takes of a clip go with it.
pub fn move_by(sel: &[Ref], delta: MusicalTime) -> Vec<Command> {
    sel.iter()
        .flat_map(|c| {
            let start = MusicalTime((c.start + delta).0.max(0));
            let moved = ClipCommand::Move {
                track: c.track,
                clip: c.id,
                start,
            };
            [Some(moved.into()), super::takes::follow(c, start - c.start)]
        })
        .flatten()
        .collect()
}

/// How far `delta` really takes the earliest of them: not past the start of
/// the song.
pub fn travel(sel: &[Ref], delta: MusicalTime) -> MusicalTime {
    let first = sel.iter().map(|c| c.start.0).min().unwrap_or(0);
    MusicalTime(delta.0.max(-first))
}

/// Move a MIDI clip's start to `start`, keeping its end and leaving every note
/// where it is in the song — the clip's left side dragged.
///
/// Dragged in, the notes that start before the new start are **dropped**, as
/// "Trim Clip Start" drops them: a note is clip-local and the document keeps
/// it at a non-negative offset, so there is nowhere to hide one. (Undo brings
/// them back.) Dragged out, every note stays put and the clip gains room in
/// front of them.
///
/// Nothing when `start` is not strictly before the clip's end.
pub fn slide_start(track: TrackId, clip: &Clip, start: MusicalTime) -> Vec<Command> {
    let start = MusicalTime(start.0.max(0));
    let end = clip.start + clip.len;
    if start >= end || start == clip.start {
        return Vec::new();
    }
    let d = start - clip.start;
    let mut cmds: Vec<Command> = vec![
        ClipCommand::Move {
            track,
            clip: clip.id,
            start,
        }
        .into(),
        ClipCommand::Resize {
            track,
            clip: clip.id,
            len: end - start,
        }
        .into(),
    ];
    cmds.extend(clip.notes.iter().map(|n| {
        match n.start < d {
            true => NoteCommand::Remove {
                track,
                clip: clip.id,
                note: n.id,
            }
            .into(),
            false => NoteCommand::Move {
                track,
                clip: clip.id,
                note: n.id,
                pitch: n.pitch,
                start: n.start - d,
            }
            .into(),
        }
    }));
    cmds
}

/// Where a clip is with one of its sides dragged: its start, its length and,
/// for audio, where in the recording it now begins to read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sized {
    pub start: MusicalTime,
    pub len: MusicalTime,
    pub offset: i64,
}

/// A clip from `start` for `len` with its left or right side moved by `delta`:
/// not past the start of the song, and no shorter than `least` (or than it is,
/// if it is shorter already).
fn side(
    (start, len): (MusicalTime, MusicalTime),
    left: bool,
    delta: MusicalTime,
    least: MusicalTime,
) -> (MusicalTime, MusicalTime) {
    let least = least.min(len);
    let end = start + len;
    match left {
        true => {
            let to = MusicalTime((start + delta).0.min((end - least).0).max(0));
            (to, end - to)
        }
        false => (start, (len + delta).max(least)),
    }
}

/// [`side`] for a MIDI clip.
pub fn midi_side(clip: &Clip, left: bool, delta: MusicalTime, least: MusicalTime) -> Sized {
    let (start, len) = side((clip.start, clip.len), left, delta, least);
    Sized {
        start,
        len,
        offset: 0,
    }
}

/// [`side`] for an audio clip, whose sound stays where it is in the song while
/// its side goes over it. A side that goes past the beginning of the recording
/// has nothing to uncover, and what it takes in is silence, as it is on the
/// other side past the end of it.
pub fn audio_side(
    clip: &AudioClip,
    left: bool,
    delta: MusicalTime,
    least: MusicalTime,
    tempo: &TempoMap,
    rate: u32,
) -> Sized {
    let samples = |t| tempo.ticks_to_samples(t, rate);
    let (start, len) = side((clip.start, clip.len), left, delta, least);
    let (end, was) = (start + len, clip.start + clip.len);
    // How much of the song the side nearer the beginning of the recording (the
    // left one, or the right one of a clip read backwards) takes in.
    let grown = match (left, clip.reversed) {
        (true, false) => samples(clip.start) as i64 - samples(start) as i64,
        (false, true) => samples(end) as i64 - samples(was) as i64,
        // The far side of what is read: the beginning of it is where it was.
        _ => 0,
    };
    let read = (grown as f64 * clip.read_rate()).round() as i64;
    Sized {
        start,
        len,
        offset: clip.offset_samples - read,
    }
}

/// Drag one side of every clip of `sel` by `delta`: the commit of a drag of a
/// clip's edge, as one batch. MIDI notes and sound stay where they are in the
/// song; see [`slide_start`] for the notes a left side goes past.
pub fn drag_side(
    sel: &[Ref],
    left: bool,
    delta: MusicalTime,
    least: MusicalTime,
    tempo: &TempoMap,
    rate: u32,
) -> Vec<Command> {
    let mut cmds = Vec::new();
    for r in sel {
        let (track, clip) = (r.track, r.id);
        match &r.kind {
            Kind::Midi(c) => {
                let to = midi_side(c, left, delta, least);
                if left {
                    cmds.extend(slide_start(track, c, to.start));
                } else if to.len != c.len {
                    cmds.push(
                        ClipCommand::Resize {
                            track,
                            clip,
                            len: to.len,
                        }
                        .into(),
                    );
                }
            }
            Kind::Audio(c) => {
                let to = audio_side(c, left, delta, least, tempo, rate);
                if to.start != c.start {
                    cmds.push(
                        ClipCommand::Move {
                            track,
                            clip,
                            start: to.start,
                        }
                        .into(),
                    );
                }
                if to.len != c.len {
                    cmds.push(
                        ClipCommand::Resize {
                            track,
                            clip,
                            len: to.len,
                        }
                        .into(),
                    );
                }
                if to.offset != c.offset_samples {
                    let offset_samples = to.offset;
                    cmds.push(
                        ClipCommand::SetAudioOffset {
                            track,
                            clip,
                            offset_samples,
                        }
                        .into(),
                    );
                }
            }
        }
    }
    cmds
}

/// Move the selection by `delta` in time and `shift` tracks down the list
/// (negative is up): the commit of a body-drag that left its row.
///
/// `None` unless **every** clip can land: a MIDI clip only on a MIDI track
/// and an audio clip only on an audio track. The gesture then stays on its
/// own rows rather than splitting the selection.
///
/// A clip's place in the document is under its track, so a clip that changes
/// track is re-created there — with fresh ids, as a paste would — and the
/// original removed, in one batch. Returns where each one went, for the
/// selection.
pub fn move_across(
    doc: &Document,
    sel: &[Ref],
    delta: MusicalTime,
    shift: isize,
    ids: &mut IdAlloc,
) -> Option<(Vec<Command>, Landed)> {
    let to: Vec<TrackId> = sel
        .iter()
        .map(|r| landing(doc, r, shift))
        .collect::<Option<_>>()?;
    let mut cb = copy(sel);
    for (c, t) in cb.iter_mut().zip(&to) {
        c.track = *t;
    }
    let anchor = sel.iter().map(|c| c.start).min()?;
    let (mut cmds, created) = paste(doc, &cb, anchor + delta, ids);
    for ((r, t), id) in sel.iter().zip(&to).zip(&created) {
        let by = (anchor + delta).max(MusicalTime::ZERO) - anchor;
        cmds.extend(super::takes::along(doc, r, (*t, *id), by, ids));
    }
    cmds.extend(delete(sel));
    Some((cmds, to.into_iter().zip(created).collect()))
}

/// Where each clip a cross-track move re-created went: its new track and id.
pub type Landed = Vec<(TrackId, ClipId)>;

/// The track `shift` rows from `r`'s that it may be moved onto, if any.
pub fn landing(doc: &Document, r: &Ref, shift: isize) -> Option<TrackId> {
    let from = doc.tracks.iter().position(|t| t.id == r.track)?;
    let to = doc
        .tracks
        .get(usize::try_from(from as isize + shift).ok()?)?;
    let _ = r;
    (to.kind == doc.tracks[from].kind).then_some(to.id)
}

/// Mute or unmute every selected clip.
pub fn set_muted(sel: &[Ref], muted: bool) -> Vec<Command> {
    sel.iter()
        .map(|c| {
            ClipCommand::SetMuted {
                track: c.track,
                clip: c.id,
                muted,
            }
            .into()
        })
        .collect()
}

/// Carry a fresh clip's kind-agnostic metadata over from the clip it derives
/// from, so a split or a paste produces a copy rather than a stripped one.
/// Emitted only when non-default, to keep a batch readable.
fn meta(cmds: &mut Vec<Command>, track: TrackId, clip: ClipId, muted: bool, name: &Option<String>) {
    if muted {
        cmds.push(
            ClipCommand::SetMuted {
                track,
                clip,
                muted: true,
            }
            .into(),
        );
    }
    if name.is_some() {
        cmds.push(
            ClipCommand::SetName {
                track,
                clip,
                name: name.clone(),
            }
            .into(),
        );
    }
}

/// Say what a fresh clip's notes were made from, if the clip it derives from
/// knew.
fn recipe(cmds: &mut Vec<Command>, track: TrackId, clip: ClipId, made: Option<Box<Made>>) {
    if made.is_some() {
        cmds.push(ClipCommand::SetRecipe { track, clip, made }.into());
    }
}

/// Whether a sound can be put on `track` at `at` without being over another there, when
/// nobody pointed at the place.
pub fn takes_sound(doc: &Document, track: TrackId, at: MusicalTime) -> bool {
    let over = |c: &AudioClip| c.start <= at && at < c.start + c.len;
    doc.track(track)
        .is_some_and(|t| t.kind == applause_model::track::TrackKind::Audio && !t.audio_clips.iter().any(over))
}

/// Split a MIDI clip at absolute position `at` into the original (shortened to
/// the cut) and a new clip carrying the tail.
///
/// A note goes to the half containing its **start**: notes before the cut stay
/// (one straddling it keeps its start in the first half and is clipped on
/// playback), notes at or after it move across, shifted back by the cut offset.
/// Their ids are *reused* — they are removed from the original first, so there
/// is no ambiguity and a split does not renumber a piece.
///
/// Nothing is emitted when the cut is not strictly inside the clip; you cannot
/// make a zero-length clip.
pub fn split_midi(track: TrackId, clip: &Clip, at: MusicalTime, new_id: ClipId) -> Vec<Command> {
    let head = at - clip.start;
    if head.0 <= 0 || head >= clip.len {
        return Vec::new();
    }
    let mut cmds: Vec<Command> = vec![
        ClipCommand::Resize {
            track,
            clip: clip.id,
            len: head,
        }
        .into(),
        ClipCommand::AddMidi {
            track,
            clip: new_id,
            start: at,
            len: clip.len - head,
        }
        .into(),
    ];
    meta(&mut cmds, track, new_id, clip.muted, &clip.name);
    for n in &clip.notes {
        if n.start < head {
            continue;
        }
        cmds.push(
            NoteCommand::Remove {
                track,
                clip: clip.id,
                note: n.id,
            }
            .into(),
        );
        cmds.push(
            NoteCommand::Add {
                track,
                clip: new_id,
                note: n.id,
                pitch: n.pitch,
                start: n.start - head,
                len: n.len,
                velocity: n.velocity,
            }
            .into(),
        );
        cmds.extend(n.expression.commands(track, new_id, n.id));
    }
    if let Some(made) = &clip.made {
        // Each half knows which bars of it they are.
        let (first, mut rest): (Vec<Note>, Vec<Note>) =
            (clip.notes.iter().cloned()).partition(|n| n.start < head);
        rest.iter_mut().for_each(|n| n.start -= head);
        for (id, by, notes) in [(clip.id, MusicalTime::ZERO, first), (new_id, head, rest)] {
            let made = Some(Box::new(made.part(clip, by, &notes)));
            recipe(&mut cmds, track, id, made);
        }
    }
    cmds
}

/// Split an audio clip at `at`: the original is shortened and a new clip reads
/// on from where it stopped.
///
/// `source_samples` is where a place in the song is, in samples (the session's
/// tempo map). Which half begins where in the recording is
/// [`AudioClip::offset_of`]'s to say: the two halves join seamlessly on a clip
/// that is stretched, pitched or reversed.
///
/// The cut edge loses its fade: the original drops its fade-out and the new
/// clip has no fade-in, because a fade at a splice is a gap. Gain, warp,
/// reverse and algorithm carry over so both halves play identically.
pub fn split_audio(
    track: TrackId,
    clip: &AudioClip,
    at: MusicalTime,
    new_id: ClipId,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let head = at - clip.start;
    if head.0 <= 0 || head >= clip.len {
        return Vec::new();
    }
    let offset_samples = clip.offset_of(at, clip.start + clip.len, &source_samples);
    let mut cmds: Vec<Command> = vec![
        ClipCommand::Resize {
            track,
            clip: clip.id,
            len: head,
        }
        .into(),
        ClipCommand::SetAudioMix {
            track,
            clip: clip.id,
            gain_db: clip.gain_db,
            fade_in: clip.fade_in,
            fade_out: MusicalTime::ZERO,
        }
        .into(),
        ClipCommand::AddAudio {
            track,
            clip: new_id,
            source: clip.source.clone(),
            start: at,
            len: clip.len - head,
            offset_samples,
        }
        .into(),
        ClipCommand::SetAudioMix {
            track,
            clip: new_id,
            gain_db: clip.gain_db,
            fade_in: MusicalTime::ZERO,
            fade_out: clip.fade_out,
        }
        .into(),
        ClipCommand::SetAudioWarp {
            track,
            clip: new_id,
            stretch: clip.stretch,
            pitch_semitones: clip.pitch_semitones,
        }
        .into(),
        ClipCommand::SetAudioReverse {
            track,
            clip: new_id,
            reversed: clip.reversed,
        }
        .into(),
        ClipCommand::SetAudioSoft { track, clip: new_id, soft: clip.soft }.into(),
        ClipCommand::SetAudioStretchAlgo {
            track,
            clip: new_id,
            algo: clip.algo,
        }
        .into(),
        ClipCommand::SetAudioResampling {
            track,
            clip: new_id,
            care: clip.resampling,
        }
        .into(),
        ClipCommand::SetAudioTiming {
            track,
            clip: new_id,
            timing: clip.timing.clone(),
        }
        .into(),
        ClipCommand::SetAudioLevels {
            track,
            clip: new_id,
            levels: clip.levels.clone(),
        }
        .into(),
    ];
    // Backwards, it is the first half that begins further into the recording.
    let offset_samples = clip.offset_of(clip.start, at, &source_samples);
    if offset_samples != clip.offset_samples {
        cmds.push(
            ClipCommand::SetAudioOffset {
                track,
                clip: clip.id,
                offset_samples,
            }
            .into(),
        );
    }
    meta(&mut cmds, track, new_id, clip.muted, &clip.name);
    cmds
}

/// Split whichever kind `id` is, at `at`. The dispatch a knife tool wants.
pub fn split(
    doc: &Document,
    id: ClipId,
    at: MusicalTime,
    new_id: ClipId,
    source_samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let Some(r) = find(doc, id) else {
        return Vec::new();
    };
    match &r.kind {
        Kind::Midi(c) => split_midi(r.track, c, at, new_id),
        Kind::Audio(c) => split_audio(r.track, c, at, new_id, source_samples),
    }
}

/// What `clips` have to be glued with for the song to go on sounding as it
/// does: a run for each track that has two or more of them, in the order they
/// lie, the top one last. In it are the clips, and whatever is heard between the
/// first of them and the last, since one made of them lies over all of that.
///
/// Notes and audio on one track hide nothing of each other, and are a run each.
/// Muted clips hide nothing either, so of those only the ones in `clips` are
/// taken; and an audio clip that is muted has no place in a recording of what is
/// heard, and is left as it is.
pub fn runs(doc: &Document, clips: &[Ref]) -> Vec<Vec<Ref>> {
    let of = |t: &Track| {
        let midi = t.clips.iter().map(|c| of_midi(t.id, c)).collect();
        [midi, t.audio_clips.iter().map(|c| of_audio(t.id, c)).collect()]
    };
    let runs = doc.tracks.iter().flat_map(of);
    runs.filter_map(|all| run(all, clips)).collect()
}

/// Which of `all` the clips of one kind on one track, are glued if `chosen` are.
fn run(mut all: Vec<Ref>, chosen: &[Ref]) -> Option<Vec<Ref>> {
    let mut taken: Vec<&Ref> = (all.iter())
        .filter(|c| chosen.iter().any(|r| r.id == c.id))
        .collect();
    let sounds = taken.iter().any(|c| !c.muted);
    taken.retain(|c| c.is_midi() || !c.muted || !sounds);
    if taken.len() < 2 {
        return None;
    }
    let mut from = taken.iter().map(|c| c.start).min()?;
    let mut to = taken.iter().map(|c| c.end()).max()?;
    let mut taken: Vec<ClipId> = taken.iter().map(|c| c.id).collect();
    // One that goes on past the last takes in what lies over the rest of it.
    while let Some(c) = all.iter().find(|c| {
        sounds && !c.muted && c.start < to && from < c.end() && !taken.contains(&c.id)
    }) {
        (from, to) = (from.min(c.start), to.max(c.end()));
        taken.push(c.id);
    }
    all.retain(|c| taken.contains(&c.id));
    Some(all)
}

/// **Merge** two or more MIDI clips on one track into a single clip spanning
/// their full extent — the inverse of [`split_midi`]. They come in the order
/// they lie, the top one last.
///
/// Every source clip is removed (which drops its notes) and one new clip is
/// created with what the sequencer plays of them, where it plays it: a note
/// that another of the clips lies over ends where that one begins, and one that
/// goes on after it is struck again there. Note ids are freshly minted: the
/// originals vanish with their clips, so reusing them would be ambiguous. Gaps
/// become empty time. What is muted is not heard and hides nothing: it is
/// there, muted. The clip has the name of the first that has one.
pub fn merge_midi(
    track: TrackId,
    clips: &[Ref],
    new_id: ClipId,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    if clips.len() < 2 {
        return Vec::new();
    }
    let start = clips
        .iter()
        .map(|c| c.start)
        .min()
        .unwrap_or(MusicalTime::ZERO);
    let end = clips
        .iter()
        .map(Ref::end)
        .max()
        .unwrap_or(MusicalTime::ZERO);
    if end <= start {
        return Vec::new();
    }
    let mut cmds: Vec<Command> = clips
        .iter()
        .map(|c| ClipCommand::Remove { track, clip: c.id }.into())
        .collect();
    cmds.push(
        ClipCommand::AddMidi {
            track,
            clip: new_id,
            start,
            len: end - start,
        }
        .into(),
    );
    let midi: Vec<&Clip> = (clips.iter())
        .filter_map(|c| match &c.kind {
            Kind::Midi(m) => Some(m),
            Kind::Audio(_) => None,
        })
        .collect();
    // All of them muted, the clip is; some of them, their notes are.
    let all = midi.iter().all(|m| m.muted);
    let named = clips.iter().filter(|c| c.name.is_some());
    let name = named.min_by_key(|c| c.start).and_then(|c| c.name.clone());
    meta(&mut cmds, track, new_id, all, &name);
    let mut round = 0;
    let mut phrases = Phrases::default();
    let mut put = |clips: Vec<Clip>, muted: bool| {
        round += 1;
        for h in heard(&clips.into(), &Default::default()) {
            let note = ids.note();
            cmds.push(
                NoteCommand::Add {
                    track,
                    clip: new_id,
                    note,
                    pitch: h.pitch,
                    start: h.start - start,
                    len: h.end - h.start,
                    velocity: h.velocity,
                }
                .into(),
            );
            let mut expression = match h.start > h.from {
                true => h.expression.shifted(h.start - h.from),
                false => h.expression.clone(),
            };
            expression.muted = muted;
            expression.phrase = phrases.own((round, h.window), expression.phrase, ids);
            cmds.extend(expression.commands(track, new_id, note));
        }
    };
    // A clip with only its muted notes, or only the others, and not muted.
    let only = |m: &Clip, muted: Option<bool>| {
        let mut clip = Clip { muted: false, ..m.clone() };
        clip.notes.retain(|n| muted.is_none_or(|muted| n.expression.muted == muted));
        clip.notes.iter_mut().for_each(|n| n.expression.muted = false);
        clip
    };
    let (still, live): (Vec<&Clip>, Vec<&Clip>) = midi.iter().partition(|m| m.muted && !all);
    for muted in [false, true] {
        put(live.iter().map(|m| only(m, Some(muted))).collect(), muted);
    }
    for m in still {
        put(vec![only(m, None)], true);
    }
    cmds
}

/// Audio clips that only a recording can make one of: which, where, and the
/// clip it is to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Recorded {
    pub track: TrackId,
    pub clips: Vec<ClipId>,
    pub into: ClipId,
}

/// What a merge consumed and what it produced, so the caller can move the
/// selection onto the result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    pub commands: Vec<Command>,
    pub consumed: Vec<ClipId>,
    /// Each clip made, and the track it is on.
    pub created: Vec<(TrackId, ClipId)>,
    /// The ones of them that are still to be recorded.
    pub record: Vec<Recorded>,
}

/// Glue each of the [`runs`]: notes into one clip, neighbouring pieces of one
/// recording into the clip they were cut from. Any other audio clips are left to
/// be recorded. `samples` is where a place in the song is, in samples.
pub fn merge(
    runs: &[Vec<Ref>],
    ids: &mut IdAlloc,
    samples: impl Fn(MusicalTime) -> u64,
) -> Merged {
    let mut out = Merged::default();
    for run in runs {
        let [first, _, ..] = &run[..] else { continue };
        let track = first.track;
        let pieces: Vec<&AudioClip> = (run.iter())
            .filter_map(|r| match &r.kind {
                Kind::Audio(c) => Some(c),
                Kind::Midi(_) => None,
            })
            .collect();
        let clips = run.iter().map(|c| c.id);
        out.consumed.extend(clips.clone());
        let into = if pieces.is_empty() {
            let into = ids.clip();
            out.commands.extend(merge_midi(track, run, into, ids));
            into
        } else if let Some((into, cmds)) = whole(track, &pieces, &samples) {
            out.commands.extend(cmds);
            out.consumed.retain(|c| *c != into);
            into
        } else {
            let into = ids.clip();
            let clips = clips.collect();
            out.record.push(Recorded { track, clips, into });
            into
        };
        out.created.push((track, into));
    }
    out
}

/// `pieces` as the one clip they are pieces of, if they are: of one recording,
/// each going on where the one before it stops, and all played alike. The first
/// becomes it.
fn whole(
    track: TrackId,
    pieces: &[&AudioClip],
    samples: impl Fn(MusicalTime) -> u64,
) -> Option<(ClipId, Vec<Command>)> {
    let mut pieces = pieces.to_vec();
    pieces.sort_by_key(|c| c.start);
    let (first, last) = (*pieces.first()?, *pieces.last()?);
    let one = AudioClip {
        len: last.start + last.len - first.start,
        // Backwards, it is the last that is nearest to where the recording
        // begins.
        offset_samples: match first.reversed {
            true => last.offset_samples,
            false => first.offset_samples,
        },
        fade_out: last.fade_out,
        ..first.clone()
    };
    let alike = |c: &AudioClip| {
        c.source == one.source
            && c.gain_db == one.gain_db
            && c.stretch == one.stretch
            && c.pitch_semitones == one.pitch_semitones
            && c.algo == one.algo
            && c.reversed == one.reversed
            && c.soft == one.soft
            && c.resampling == one.resampling
            && c.timing == one.timing
            && c.levels == one.levels
            && c.muted == one.muted
    };
    // A place in the song is a whole tick and one in the recording a whole
    // sample, so a cut made of a cut may be a sample or two out.
    let near = 2 + one.read_rate().ceil() as u64;
    let follows = |c: &AudioClip| {
        let there = one.offset_of(c.start, c.start + c.len, &samples);
        there.abs_diff(c.offset_samples) <= near
    };
    let joined = pieces.windows(2).all(|w| {
        w[0].start + w[0].len == w[1].start
            && w[0].fade_out == MusicalTime::ZERO
            && w[1].fade_in == MusicalTime::ZERO
    });
    if !joined || !pieces.iter().all(|c| alike(c) && follows(c)) {
        return None;
    }
    let clip = first.id;
    let gone = pieces[1..].iter().map(|c| ClipCommand::Remove { track, clip: c.id });
    let mut cmds: Vec<Command> = gone.map(Command::from).collect();
    cmds.push(ClipCommand::Resize { track, clip, len: one.len }.into());
    let offset_samples = one.offset_samples;
    if offset_samples != first.offset_samples {
        cmds.push(ClipCommand::SetAudioOffset { track, clip, offset_samples }.into());
    }
    if one.fade_out != first.fade_out {
        cmds.push(
            ClipCommand::SetAudioMix {
                track,
                clip,
                gain_db: one.gain_db,
                fade_in: one.fade_in,
                fade_out: one.fade_out,
            }
            .into(),
        );
    }
    Some((clip, cmds))
}

/// Copy: re-anchor each clip to the earliest selected start, keeping its track.
pub fn copy(sel: &[Ref]) -> Vec<CopiedClip> {
    let anchor = sel
        .iter()
        .map(|c| c.start)
        .min()
        .unwrap_or(MusicalTime::ZERO);
    sel.iter()
        .map(|c| CopiedClip {
            track: c.track,
            start: c.start,
            at: MusicalTime((c.start - anchor).0.max(0)),
            len: c.len,
            muted: c.muted,
            name: c.name.clone(),
            made: match &c.kind {
                Kind::Midi(m) => m.made.clone(),
                _ => None,
            },
            content: match &c.kind {
                Kind::Midi(m) => CopiedContent::Midi {
                    notes: m
                        .notes
                        .iter()
                        .map(|n| CopiedNote {
                            pitch: n.pitch,
                            at: n.start,
                            len: n.len,
                            velocity: n.velocity,
                            expression: n.expression.clone(),
                        })
                        .collect(),
                },
                Kind::Audio(a) => CopiedContent::Audio {
                    source: a.source.clone(),
                    offset_samples: a.offset_samples,
                    gain_db: a.gain_db,
                    fade_in: a.fade_in,
                    fade_out: a.fade_out,
                    stretch: a.stretch,
                    pitch_semitones: a.pitch_semitones,
                    reversed: a.reversed,
                    algo: a.algo,
                    soft: a.soft,
                    resampling: a.resampling,
                    timing: a.timing.clone(),
                    levels: a.levels.clone(),
                },
            },
        })
        .collect()
}

/// Paste at `at`, onto each clip's original track, minting fresh ids.
///
/// Returns the new clip ids so the caller can select the paste.
pub fn paste(
    _doc: &Document,
    clipboard: &[CopiedClip],
    at: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<ClipId>) {
    let at = MusicalTime(at.0.max(0));
    let mut cmds = Vec::new();
    let mut created = Vec::new();

    for cb in clipboard {
        let clip = ids.clip();
        created.push(clip);
        let start = MusicalTime((at + cb.at).0.max(0));
        match &cb.content {
            CopiedContent::Midi { notes } => {
                cmds.push(
                    ClipCommand::AddMidi {
                        track: cb.track,
                        clip,
                        start,
                        len: cb.len,
                    }
                    .into(),
                );
                for n in notes {
                    let note = ids.note();
                    cmds.push(
                        NoteCommand::Add {
                            track: cb.track,
                            clip,
                            note,
                            pitch: n.pitch,
                            start: n.at,
                            len: n.len,
                            velocity: n.velocity,
                        }
                        .into(),
                    );
                    cmds.extend(n.expression.commands(cb.track, clip, note));
                }
                meta(&mut cmds, cb.track, clip, cb.muted, &cb.name);
                recipe(&mut cmds, cb.track, clip, cb.made.clone());
            }
            CopiedContent::Audio {
                source,
                offset_samples,
                gain_db,
                fade_in,
                fade_out,
                stretch,
                pitch_semitones,
                reversed,
                algo,
                soft,
                resampling,
                timing,
                levels,
            } => {
                cmds.push(
                    ClipCommand::AddAudio {
                        track: cb.track,
                        clip,
                        source: source.clone(),
                        start,
                        len: cb.len,
                        offset_samples: *offset_samples,
                    }
                    .into(),
                );
                push_audio_mix(
                    &mut cmds,
                    cb.track,
                    clip,
                    *gain_db,
                    *fade_in,
                    *fade_out,
                    *stretch,
                    *pitch_semitones,
                    *reversed,
                    *algo,
                );
                if *soft {
                    cmds.push(ClipCommand::SetAudioSoft { track: cb.track, clip, soft: true }.into());
                }
                if let Some(care) = *resampling {
                    let (track, care) = (cb.track, Some(care));
                    cmds.push(ClipCommand::SetAudioResampling { track, clip, care }.into());
                }
                if !timing.is_empty() {
                    let (track, timing) = (cb.track, timing.clone());
                    cmds.push(ClipCommand::SetAudioTiming { track, clip, timing }.into());
                }
                if !levels.is_empty() {
                    let (track, levels) = (cb.track, levels.clone());
                    cmds.push(ClipCommand::SetAudioLevels { track, clip, levels }.into());
                }
                meta(&mut cmds, cb.track, clip, cb.muted, &cb.name);
            }
        }
    }
    (cmds, created)
}

/// A pasted audio clip is a copy, so everything that is not part of `AddAudio`
/// has to follow it. Only non-default values are emitted, so an ordinary clip
/// pastes as one command.
#[allow(clippy::too_many_arguments)]
fn push_audio_mix(
    cmds: &mut Vec<Command>,
    track: TrackId,
    clip: ClipId,
    gain_db: f32,
    fade_in: MusicalTime,
    fade_out: MusicalTime,
    stretch: f64,
    pitch_semitones: f64,
    reversed: bool,
    algo: StretchAlgo,
) {
    if gain_db != 0.0 || fade_in.0 != 0 || fade_out.0 != 0 {
        cmds.push(
            ClipCommand::SetAudioMix {
                track,
                clip,
                gain_db,
                fade_in,
                fade_out,
            }
            .into(),
        );
    }
    if stretch != 1.0 || pitch_semitones != 0.0 {
        cmds.push(
            ClipCommand::SetAudioWarp {
                track,
                clip,
                stretch,
                pitch_semitones,
            }
            .into(),
        );
        cmds.push(ClipCommand::SetAudioStretchAlgo { track, clip, algo }.into());
    }
    if reversed {
        cmds.push(
            ClipCommand::SetAudioReverse {
                track,
                clip,
                reversed,
            }
            .into(),
        );
    }
}

/// Duplicate the selection offset by `offset` — copy and paste in one call.
pub fn duplicate(
    doc: &Document,
    sel: &[Ref],
    offset: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, Vec<ClipId>) {
    let anchor = sel
        .iter()
        .map(|c| c.start)
        .min()
        .unwrap_or(MusicalTime::ZERO);
    let cb = copy(sel);
    paste(doc, &cb, anchor + offset, ids)
}

/// Import an audio file as a clip on `track` at `at`. Kept here rather than in
/// a frontend because "how long is this clip" is the tempo map's answer, not a
/// widget's, and every surface that can drop a file needs the same one.
pub fn import_audio(
    track: TrackId,
    clip: ClipId,
    path: impl Into<std::path::PathBuf>,
    at: MusicalTime,
    len: MusicalTime,
) -> Vec<Command> {
    vec![ClipCommand::AddAudio {
        track,
        clip,
        source: AudioSource::File(path.into()),
        start: at,
        len,
        offset_samples: 0,
    }
    .into()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::NoteId;
    use applause_time::PPQN;

    const BEAT: i64 = PPQN;

    fn midi_clip(id: u64, start: i64, len: i64, notes: &[(u64, u8, i64, i64)]) -> Clip {
        Clip {
            id: ClipId(id),
            start: MusicalTime(start),
            len: MusicalTime(len),
            notes: notes
                .iter()
                .map(|&(nid, pitch, s, l)| Note {
                    expression: Default::default(),
                    id: NoteId(nid),
                    pitch,
                    start: MusicalTime(s),
                    len: MusicalTime(l),
                    velocity: 0.8,
                })
                .collect(),
            comp: None,
            muted: false,
            name: None,
            made: None,
            link: None,
        }
    }

    fn r_midi(track: u64, c: Clip) -> Ref {
        Ref {
            track: TrackId(track),
            id: c.id,
            start: c.start,
            len: c.len,
            muted: c.muted,
            name: c.name.clone(),
            kind: Kind::Midi(c),
        }
    }

    fn audio_clip(id: u64, start: i64, len: i64) -> AudioClip {
        AudioClip {
            id: ClipId(id),
            source: AudioSource::Take(1),
            start: MusicalTime(start),
            len: MusicalTime(len),
            offset_samples: 0,
            gain_db: 0.0,
            fade_in: MusicalTime(240),
            fade_out: MusicalTime(240),
            stretch: 1.0,
            pitch_semitones: 0.0,
            reversed: false,
            algo: StretchAlgo::default(),
            soft: false,
            resampling: None,
            timing: Default::default(),
            levels: Default::default(),
            comp: None,
            muted: false,
            name: None,
        }
    }

    const RATE: u32 = 48_000;

    fn dragged(c: &AudioClip, left: bool, beats: i64) -> Sized {
        let by = MusicalTime(beats * MusicalTime::BEAT.0);
        audio_side(c, left, by, MusicalTime::BEAT, &TempoMap::default(), RATE)
    }

    #[test]
    fn a_left_side_dragged_leaves_the_sound_where_it_is() {
        let beat = MusicalTime::BEAT.0;
        let frames = TempoMap::default().ticks_to_samples(MusicalTime::BEAT, RATE) as i64;
        let mut c = audio_clip(1, 8 * beat, 4 * beat);
        c.offset_samples = 2 * frames;

        let shorter = dragged(&c, true, 1);
        assert_eq!((shorter.start.0, shorter.len.0), (9 * beat, 3 * beat));
        assert_eq!(shorter.offset, 3 * frames);
        let longer = dragged(&c, true, -1);
        assert_eq!((longer.start.0, longer.len.0), (7 * beat, 5 * beat));
        assert_eq!(longer.offset, frames);
        // Two beats of it are hidden, and before those there is silence: the
        // sound stays where it was.
        let most = dragged(&c, true, -6);
        assert_eq!(
            (most.start.0, most.len.0, most.offset),
            (2 * beat, 10 * beat, -4 * frames)
        );
        // Not past its other side either.
        assert_eq!(dragged(&c, true, 50).len.0, beat);

        // Twice as slow, a beat of the song is half a beat of the recording.
        c.stretch = 2.0;
        assert_eq!(dragged(&c, true, 1).offset, 2 * frames + frames / 2);
        assert_eq!(dragged(&c, true, -6).offset, -frames);
    }

    #[test]
    fn a_clip_read_backwards_is_hidden_from_its_other_side() {
        let beat = MusicalTime::BEAT.0;
        let frames = TempoMap::default().ticks_to_samples(MusicalTime::BEAT, RATE) as i64;
        let mut c = audio_clip(1, 8 * beat, 4 * beat);
        c.offset_samples = frames;
        c.reversed = true;
        assert_eq!(dragged(&c, true, 1).offset, frames, "its end is what goes");
        assert_eq!(dragged(&c, false, -1).offset, 2 * frames);
        let most = dragged(&c, false, 5);
        assert_eq!((most.len.0, most.offset), (9 * beat, -4 * frames));
    }

    #[test]
    fn a_side_is_dragged_on_every_clip_there_is() {
        let beat = MusicalTime::BEAT.0;
        let clips = [
            midi_clip(1, 0, 4 * beat, &[(1, 60, 0, beat), (2, 62, 2 * beat, beat)]),
            midi_clip(2, 8 * beat, beat, &[]),
        ];
        let sel: Vec<Ref> = (clips.iter())
            .map(|c| Ref {
                track: TrackId(1),
                id: c.id,
                start: c.start,
                len: c.len,
                muted: false,
                name: None,
                kind: Kind::Midi(c.clone()),
            })
            .collect();
        let tempo = TempoMap::default();
        let by = |left, n: i64| {
            let step = MusicalTime(n * beat);
            drag_side(&sel, left, step, MusicalTime::BEAT, &tempo, RATE)
        };
        let lens = |cmds: &[Command]| -> Vec<(u64, i64)> {
            (cmds.iter())
                .filter_map(|c| match c {
                    Command::Clip(ClipCommand::Resize { clip, len, .. }) => Some((clip.0, len.0)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(lens(&by(false, 1)), [(1, 5 * beat), (2, 2 * beat)]);
        // The short one is as short as it gets, and is left alone.
        assert_eq!(lens(&by(false, -2)), [(1, 2 * beat)]);
        let cut = by(true, 1);
        assert_eq!(lens(&cut), [(1, 3 * beat)]);
        let gone = |c: &Command| matches!(c, Command::Note(NoteCommand::Remove { note, .. }) if note.0 == 1);
        assert_eq!(cut.iter().filter(|c| gone(c)).count(), 1);
        assert!(by(false, 0).is_empty() && by(true, 0).is_empty());
    }

    #[test]
    fn a_split_hands_each_note_to_the_half_its_start_is_in() {
        // Notes at 0, 1, 2 beats in a 4-beat clip cut at beat 2: the first two
        // stay, the third crosses and is re-anchored to the new clip's start.
        let clip = midi_clip(
            10,
            0,
            4 * BEAT,
            &[
                (1, 60, 0, BEAT),
                (2, 62, BEAT, BEAT),
                (3, 64, 2 * BEAT, BEAT),
            ],
        );
        let cmds = split_midi(TrackId(1), &clip, MusicalTime(2 * BEAT), ClipId(99));

        assert!(
            matches!(cmds[0], Command::Clip(ClipCommand::Resize { len, .. }) if len.0 == 2 * BEAT)
        );
        assert!(matches!(
            cmds[1],
            Command::Clip(ClipCommand::AddMidi { clip: ClipId(99), start, len, .. })
                if start.0 == 2 * BEAT && len.0 == 2 * BEAT
        ));
        let moved: Vec<(u64, u64, i64)> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Add {
                    clip, note, start, ..
                }) => Some((clip.0, note.0, start.0)),
                _ => None,
            })
            .collect();
        assert_eq!(
            moved,
            [(99, 3, 0)],
            "only the third crosses, re-anchored to zero"
        );
        // Its id came with it: a split does not renumber a piece.
        assert!(cmds.iter().any(|c| matches!(
            c,
            Command::Note(NoteCommand::Remove {
                clip: ClipId(10),
                note: NoteId(3),
                ..
            })
        )));
    }

    #[test]
    fn a_cut_on_an_edge_is_not_a_split() {
        let clip = midi_clip(10, BEAT, 4 * BEAT, &[]);
        for at in [BEAT, 5 * BEAT, 0, 9 * BEAT] {
            assert!(
                split_midi(TrackId(1), &clip, MusicalTime(at), ClipId(99)).is_empty(),
                "a cut at {at} would make a zero-length clip"
            );
        }
        assert_eq!(
            split_midi(TrackId(1), &clip, MusicalTime(BEAT + 1), ClipId(99)).len(),
            2
        );
    }

    #[test]
    fn an_audio_split_advances_the_read_offset_by_the_varispeed_rate() {
        // Half speed: the second half starts half as far into the material as
        // the elapsed musical time would suggest, because that is the rate the
        // engine reads at.
        let mut clip = audio_clip(10, 0, 4 * BEAT);
        clip.stretch = 2.0;
        let cmds = split_audio(TrackId(1), &clip, MusicalTime(2 * BEAT), ClipId(99), |t| {
            (t.0 * 100 / BEAT) as u64
        });
        let offset = cmds.iter().find_map(|c| match c {
            Command::Clip(ClipCommand::AddAudio { offset_samples, .. }) => Some(*offset_samples),
            _ => None,
        });
        assert_eq!(offset, Some(100), "200 samples of material at half rate");

        // The splice loses its fades: no fade-out on the head, no fade-in on
        // the tail. A fade at a splice is an audible gap.
        let fades: Vec<(i64, i64)> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Clip(ClipCommand::SetAudioMix {
                    fade_in, fade_out, ..
                }) => Some((fade_in.0, fade_out.0)),
                _ => None,
            })
            .collect();
        assert_eq!(fades, [(240, 0), (0, 240)]);
    }

    #[test]
    fn a_merge_is_the_inverse_of_a_split() {
        // Split a clip, then merge the halves: the notes come back where they
        // started. (Their ids do not — a merge removes the source clips, so
        // reusing note ids would be ambiguous. That is asserted too.)
        let original = midi_clip(
            10,
            0,
            4 * BEAT,
            &[(1, 60, 0, BEAT), (2, 62, 2 * BEAT + 120, BEAT)],
        );
        let head = midi_clip(10, 0, 2 * BEAT, &[(1, 60, 0, BEAT)]);
        let tail = midi_clip(99, 2 * BEAT, 2 * BEAT, &[(2, 62, 120, BEAT)]);

        let mut ids = IdAlloc::new();
        let cmds = merge_midi(
            TrackId(1),
            &[r_midi(1, head), r_midi(1, tail)],
            ClipId(200),
            &mut ids,
        );
        let placed: Vec<(u8, i64, i64)> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Add {
                    pitch, start, len, ..
                }) => Some((*pitch, start.0, len.0)),
                _ => None,
            })
            .collect();
        let expect: Vec<(u8, i64, i64)> = original
            .notes
            .iter()
            .map(|n| (n.pitch, n.start.0, n.len.0))
            .collect();
        assert_eq!(placed, expect, "back at their original absolute positions");
        assert!(cmds.iter().any(|c| matches!(
            c,
            Command::Clip(ClipCommand::AddMidi { clip: ClipId(200), start, len, .. })
                if start.0 == 0 && len.0 == 4 * BEAT
        )));
    }

    #[test]
    fn merge_leaves_lone_clips_and_other_kinds_alone() {
        let a = r_midi(1, midi_clip(1, 0, BEAT, &[]));
        let b = r_midi(1, midi_clip(2, BEAT, BEAT, &[]));
        let lone = r_midi(2, midi_clip(3, 0, BEAT, &[]));
        let audio = Ref {
            track: TrackId(1),
            id: ClipId(4),
            start: MusicalTime::ZERO,
            len: MusicalTime(BEAT),
            muted: false,
            name: None,
            kind: Kind::Audio(audio_clip(4, 0, BEAT)),
        };
        let mut ids = IdAlloc::new();
        let chosen = [a.clone(), b.clone(), lone.clone(), audio.clone()];
        let run = |all: &[&Ref]| run(all.iter().copied().cloned().collect(), &chosen);
        assert_eq!((run(&[&lone]), run(&[&audio])), (None, None));
        let out = merge(&[run(&[&a, &b]).unwrap()], &mut ids, |_| 0);
        assert_eq!(out.created.len(), 1, "one group merged");
        assert_eq!(out.consumed, [ClipId(1), ClipId(2)]);
        assert!(!out.commands.is_empty());
    }

    #[test]
    fn copy_anchors_on_the_earliest_start_and_paste_puts_it_back() {
        let sel = vec![
            r_midi(1, midi_clip(1, 4 * BEAT, BEAT, &[])),
            r_midi(2, midi_clip(2, 2 * BEAT, BEAT, &[])),
        ];
        let cb = copy(&sel);
        assert_eq!(cb.iter().map(|c| c.at.0).collect::<Vec<_>>(), [2 * BEAT, 0]);

        let mut ids = IdAlloc::new();
        let (cmds, _) = paste(&Document::default(), &cb, MusicalTime(8 * BEAT), &mut ids);
        let placed: Vec<(u64, i64)> = cmds
            .iter()
            .filter_map(|cmd| match cmd {
                Command::Clip(ClipCommand::AddMidi { track, start, .. }) => {
                    Some((track.0, start.0))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            placed,
            [(1, 10 * BEAT), (2, 8 * BEAT)],
            "same tracks, layout preserved"
        );
    }

    #[test]
    fn a_moved_group_keeps_its_shape_and_stops_at_zero() {
        let sel = vec![
            r_midi(1, midi_clip(1, BEAT, BEAT, &[])),
            r_midi(1, midi_clip(2, 4 * BEAT, BEAT, &[])),
        ];
        let starts: Vec<i64> = move_by(&sel, MusicalTime(-10 * BEAT))
            .iter()
            .filter_map(|c| match c {
                Command::Clip(ClipCommand::Move { start, .. }) => Some(start.0),
                _ => None,
            })
            .collect();
        // Each clip is clamped independently: the group compresses against the
        // start of the timeline rather than refusing to move.
        assert_eq!(starts, [0, 0]);
        assert_eq!(span(&sel).0, 4 * BEAT);
    }

    #[test]
    fn an_audio_paste_carries_everything_that_is_not_the_add() {
        let mut a = audio_clip(1, 0, BEAT);
        a.gain_db = -3.0;
        a.stretch = 1.5;
        a.reversed = true;
        let sel = vec![Ref {
            track: TrackId(1),
            id: ClipId(1),
            start: MusicalTime::ZERO,
            len: MusicalTime(BEAT),
            muted: true,
            name: Some("kick".into()),
            kind: Kind::Audio(a),
        }];
        let mut ids = IdAlloc::new();
        let (cmds, _) = paste(
            &Document::default(),
            &copy(&sel),
            MusicalTime::ZERO,
            &mut ids,
        );
        let kinds: Vec<&str> = cmds
            .iter()
            .map(|c| match c {
                Command::Clip(ClipCommand::AddAudio { .. }) => "add",
                Command::Clip(ClipCommand::SetAudioMix { .. }) => "mix",
                Command::Clip(ClipCommand::SetAudioWarp { .. }) => "warp",
                Command::Clip(ClipCommand::SetAudioStretchAlgo { .. }) => "algo",
                Command::Clip(ClipCommand::SetAudioReverse { .. }) => "reverse",
                Command::Clip(ClipCommand::SetMuted { .. }) => "mute",
                Command::Clip(ClipCommand::SetName { .. }) => "name",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            ["add", "mix", "warp", "algo", "reverse", "mute", "name"]
        );

        // A plain clip pastes as one command — the metadata rides along only
        // when there is any.
        let plain = vec![Ref {
            track: TrackId(1),
            id: ClipId(2),
            start: MusicalTime::ZERO,
            len: MusicalTime(BEAT),
            muted: false,
            name: None,
            kind: Kind::Audio({
                let mut c = audio_clip(2, 0, BEAT);
                c.fade_in = MusicalTime::ZERO;
                c.fade_out = MusicalTime::ZERO;
                c
            }),
        }];
        let (cmds, _) = paste(
            &Document::default(),
            &copy(&plain),
            MusicalTime::ZERO,
            &mut ids,
        );
        assert_eq!(cmds.len(), 1);
    }

    #[test]
    fn a_merge_keeps_hidden_notes_hidden_and_muted_clips_muted() {
        // The first clip was trimmed to one beat; its second note is past the end.
        let mut a = midi_clip(1, 0, BEAT, &[(1, 60, 0, BEAT), (2, 62, 2 * BEAT, BEAT)]);
        let mut b = midi_clip(2, BEAT, 4 * BEAT, &[(3, 64, 0, BEAT)]);
        (a.muted, b.muted) = (true, true);
        let mut ids = IdAlloc::new();
        let cmds = merge_midi(TrackId(1), &[r_midi(1, a), r_midi(1, b)], ClipId(200), &mut ids);
        let pitches: Vec<u8> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Note(NoteCommand::Add { pitch, .. }) => Some(*pitch),
                _ => None,
            })
            .collect();
        assert_eq!(pitches, [60, 64], "a trimmed-off note came back");
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                Command::Clip(ClipCommand::SetMuted { clip: ClipId(200), muted: true, .. })
            )),
            "two muted clips glued are heard"
        );
    }
}
