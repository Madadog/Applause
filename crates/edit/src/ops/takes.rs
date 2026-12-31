//! **Takes** — choosing one, throwing one away, and cutting a clip that has
//! others. What each does to the timeline is [`applause_model::lay`]'s to say.

use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_model::lay::{AnyClip, Put};
use applause_model::takes::TakeCommand;
use applause_model::track::Track;
use applause_time::MusicalTime;

use super::clips::{Kind, Ref};

/// `track` changed by `change`, as commands.
fn changed(
    doc: &Document,
    track: TrackId,
    ids: &mut IdAlloc,
    rate: u32,
    change: impl FnOnce(&mut Track, &mut IdAlloc, &dyn Fn(MusicalTime) -> u64),
) -> Vec<Command> {
    let Some(was) = doc.track(track) else {
        return Vec::new();
    };
    let mut now = was.clone();
    change(&mut now, ids, &|t| doc.tempo.ticks_to_samples(t, rate));
    now.replacing(was).map(Command::from).into_iter().collect()
}

/// Hear the stashed take `take`, over its own length: what is heard there now is
/// cut at its edges and becomes the alternate.
pub fn choose(
    doc: &Document,
    track: TrackId,
    take: ClipId,
    ids: &mut IdAlloc,
    rate: u32,
) -> Vec<Command> {
    let mut swaps = None;
    let cmds = changed(doc, track, ids, rate, |t, ids, samples| {
        swaps = t.choose(take, ids, samples);
    });
    match swaps {
        Some(comp) => vec![TakeCommand::Select { track, comp, take }.into()],
        None => cmds,
    }
}

/// Hear what is between `from` and `to` of the stashed takes `takes`, which are
/// one after another: the best of several takes, a phrase at a time.
pub fn choose_part(
    doc: &Document,
    track: TrackId,
    takes: &[ClipId],
    span: (MusicalTime, MusicalTime),
    ids: &mut IdAlloc,
    rate: u32,
) -> Vec<Command> {
    changed(doc, track, ids, rate, |t, ids, samples| {
        // The last first: the left of what is cut is what keeps its id.
        for take in takes.iter().rev() {
            t.choose_part(*take, span, ids, samples);
        }
    })
}

/// Throw away the take that is heard, and hear what was under it.
pub fn discard(
    doc: &Document,
    track: TrackId,
    clip: ClipId,
    ids: &mut IdAlloc,
    rate: u32,
) -> Vec<Command> {
    changed(doc, track, ids, rate, |t, ids, _| t.unlay(clip, ids))
}

/// Cut a clip in two, and its other takes with it, so that each side has a
/// choice of its own. The right side is `right`. As
/// [`clips::split`](super::clips::split) for one with none.
pub fn split(
    doc: &Document,
    clip: ClipId,
    at: MusicalTime,
    right: ClipId,
    ids: &mut IdAlloc,
    samples: impl Fn(MusicalTime) -> u64,
) -> Vec<Command> {
    let Some(r) = super::clips::find(doc, clip) else {
        return Vec::new();
    };
    if comp(&r).is_none() {
        return super::clips::split(doc, clip, at, right, samples);
    }
    let Some(was) = doc.track(r.track) else {
        return Vec::new();
    };
    let mut now = was.clone();
    now.cut((clip, right), at, ids, &samples);
    now.replacing(was).map(Command::from).into_iter().collect()
}

pub fn comp(r: &Ref) -> Option<applause_model::ids::CompId> {
    match &r.kind {
        Kind::Midi(c) => c.comp,
        Kind::Audio(c) => c.comp,
    }
}

/// Give `copy`, a copy of `r` on `track` that begins `by` later, copies of the
/// other takes of `r`.
pub fn along(
    doc: &Document,
    r: &Ref,
    (track, copy): (TrackId, ClipId),
    by: MusicalTime,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let (Some(group), Some(from)) = (comp(r), doc.track(r.track)) else {
        return Vec::new();
    };
    let start = |at: MusicalTime| (at + by).max(MusicalTime::ZERO);
    let mut put = Vec::new();
    for c in from.midi_takes.iter().filter(|c| c.comp == Some(group)) {
        let mut c = c.clone();
        (c.id, c.start, c.comp) = (ids.clip(), start(c.start), None);
        c.notes.iter_mut().for_each(|n| n.id = ids.note());
        put.push(AnyClip::Midi(Box::new(c)));
    }
    for c in from.takes.iter().filter(|c| c.comp == Some(group)) {
        let mut c = c.clone();
        (c.id, c.start, c.comp) = (ids.clip(), start(c.start), None);
        put.push(AnyClip::Audio(Box::new(c)));
    }
    if put.is_empty() {
        return Vec::new();
    }
    let comp = ids.comp();
    let stashed: Vec<ClipId> = put.iter().map(|c| c.id()).collect();
    let put = put.into_iter().map(|clip| Put { clip, live: true }).collect();
    let gone = Vec::new();
    let mut cmds: Vec<Command> = vec![TakeCommand::Replace { track, gone, put }.into()];
    cmds.extend(stashed.into_iter().map(|stash| {
        TakeCommand::Stash {
            track,
            comp,
            stash,
            active: copy,
        }
        .into()
    }));
    cmds
}

/// Have the other takes of a clip move `by`, as it is about to.
pub fn follow(r: &Ref, by: MusicalTime) -> Option<Command> {
    let comp = comp(r).filter(|_| by != MusicalTime::ZERO)?;
    let track = r.track;
    Some(TakeCommand::Shift { track, comp, by }.into())
}
