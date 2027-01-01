//! **Loose playing pulled onto the beat**: every hit of a recording moved to the line of
//! the grid it was meant for, and what lies between two of them stretched to fit
//! ([`applause_model::timing`]).
//!
//! What is struck is heard by listening to the clips as they are now
//! ([`applause_session::Session::hits_of`]), all of them together: those of several tracks
//! are several microphones at one playing, and the same is done to each, so that they stay
//! in step. Clips that read on from one another are one recording here, and get the same
//! timing, which keeps the cut between them from being heard.

use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, TrackId};
use applause_model::timing::{Held, Timing};
use applause_session::compile::reads_on;
use applause_time::{MusicalTime, TempoMap};

use super::stretch::{Placed, Together};

/// A hit this much of the way from one line of the grid to the next, and not nearer to
/// either, was meant for neither: it goes along with those about it.
const MEANT: f64 = 0.4;
/// The edge of a clip stays where it is unless a hit is as near to it as this, in seconds.
const EDGE: f64 = 0.06;

/// What was done, for the status line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Did {
    /// How many hits are on the grid now, and how many were between its lines.
    pub on: usize,
    pub between: usize,
    /// How far those on it were moved, on average and at most, in seconds.
    pub mean: f64,
    pub most: f64,
}

/// The line of a `grid` that is nearest to `at`, its bars beginning where the song's do.
fn line(tempo: &TempoMap, at: MusicalTime, grid: MusicalTime) -> MusicalTime {
    let bar = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
    (bar + (at - bar).quantize(grid)).min(tempo.next_bar(at))
}

/// Where each of `hits` is to go, both in seconds of the song; one that was meant for no
/// line is left out.
pub fn targets(tempo: &TempoMap, hits: &[f64], grid: MusicalTime) -> (Vec<(f64, f64)>, Did) {
    targets_by(tempo, hits, grid, |line| line)
}

/// Likewise, what is meant for a line of the grid going to where `put` has that line.
pub fn targets_by(
    tempo: &TempoMap,
    hits: &[f64],
    grid: MusicalTime,
    put: impl Fn(MusicalTime) -> MusicalTime,
) -> (Vec<(f64, f64)>, Did) {
    let mut did = Did::default();
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &hit in hits {
        let at = MusicalTime::from_beats(tempo.beat_at_seconds(hit));
        let to = line(tempo, at, grid);
        if (at - to).0.abs() as f64 > MEANT * grid.0 as f64 {
            did.between += 1;
            continue;
        }
        let to = tempo.seconds_at(put(to));
        // Of two that are meant for one line it is the nearer.
        match out.last_mut().filter(|last| (last.1 - to).abs() < 1e-6) {
            Some(last) => {
                did.between += 1;
                if (hit - to).abs() < (last.0 - to).abs() {
                    *last = (hit, to);
                }
            }
            None => out.push((hit, to)),
        }
    }
    let off = |(hit, to): &(f64, f64)| (hit - to).abs();
    did.on = out.len();
    did.mean = out.iter().map(off).sum::<f64>() / out.len().max(1) as f64;
    did.most = out.iter().map(off).fold(0.0, f64::max);
    (out, did)
}

/// The tracks with a recording at the same time as `clips` that these can be put together
/// with, the nearest first and of two as near the one above: a lead is mostly over its
/// doubles.
pub fn leads(doc: &Document, clips: &[Placed]) -> Vec<TrackId> {
    let place = |id| doc.tracks.iter().position(|t| t.id == id);
    let own: Vec<usize> = clips.iter().filter_map(|(t, _)| place(*t)).collect();
    let (Some(&first), Some(&last)) = (own.iter().min(), own.iter().max()) else {
        return Vec::new();
    };
    let meets = |a: &AudioClip| {
        let with = |b: &AudioClip| a.start < b.start + b.len && b.start < a.start + a.len;
        !a.muted && clips.iter().any(|(_, b)| with(b))
    };
    let all = doc.tracks.iter().enumerate();
    let others = all.filter(|(k, t)| !own.contains(k) && t.audio_clips.iter().any(meets));
    let mut found: Vec<(usize, bool, TrackId)> = others
        .map(|(k, t)| match k < last {
            true => (first.abs_diff(k), false, t.id),
            false => (k - last, true, t.id),
        })
        .collect();
    found.sort_by_key(|(far, below, _)| (*far, *below));
    found.into_iter().map(|(.., id)| id).collect()
}

/// Clips that read on from one another, in order.
fn runs(clips: &[Placed], samples: impl Fn(MusicalTime) -> u64) -> Vec<(TrackId, Vec<AudioClip>)> {
    let mut clips = clips.to_vec();
    clips.sort_by_key(|(track, c)| (*track, c.start));
    let mut runs: Vec<(TrackId, Vec<AudioClip>)> = Vec::new();
    for (track, clip) in clips {
        match runs.last_mut().filter(|(t, run)| {
            let last = &run[run.len() - 1];
            *t == track && last.start + last.len == clip.start && reads_on(last, &clip, &samples)
        }) {
            Some((_, run)) => run.push(clip),
            None => runs.push((track, vec![clip])),
        }
    }
    runs
}

/// Which second of what a clip reads from is heard at a second of the song, with `rate`
/// how many samples of it there are to a second.
fn read(tempo: &TempoMap, clip: &AudioClip, rate: f64, at: f64) -> f64 {
    let since = match clip.reversed {
        true => tempo.seconds_at(clip.start + clip.len) - at,
        false => at - tempo.seconds_at(clip.start),
    };
    clip.offset_samples as f64 / rate + since * clip.read_rate()
}

/// Move what is heard in `all` at the first of each of `moves` to the second, in seconds
/// of the song.
pub fn moved(doc: &Document, rate: u32, all: &Together, moves: &[(f64, f64)]) -> Vec<Command> {
    let tempo = &doc.tempo;
    let counted = doc.rate(rate);
    let samples = |at| tempo.ticks_to_samples(at, counted);
    let mut cmds = Vec::new();
    for (track, run) in runs(all.clips(), samples) {
        let (first, last) = (&run[0], &run[run.len() - 1]);
        let timing = &first.timing;
        let span = [tempo.seconds_at(first.start), tempo.seconds_at(last.start + last.len)];
        let under = |at: f64| {
            let inside = |c: &&AudioClip| at < tempo.seconds_at(c.start + c.len);
            read(tempo, run.iter().find(inside).unwrap_or(last), f64::from(counted), at)
        };
        let inside = |at: f64| at > span[0] && at < span[1];
        let here: Vec<(f64, f64)> =
            moves.iter().copied().filter(|m| inside(m.0) && inside(m.1)).collect();
        if here.is_empty() {
            continue;
        }
        let ends = span.map(under);
        let (low, high) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let outside = |h: &&Held| h.to < low - 1e-6 || h.to > high + 1e-6;
        let mut held: Vec<Held> = timing.held().iter().filter(outside).copied().collect();
        for edge in span {
            if here.iter().all(|m| (m.0 - edge).abs() > EDGE && (m.1 - edge).abs() > EDGE) {
                let to = under(edge);
                held.push(Held { at: timing.played(to), to });
            }
        }
        let hit = |&(at, to): &(f64, f64)| Held { at: timing.played(under(at)), to: under(to) };
        held.extend(here.iter().map(hit));
        cmds.extend(set(track, &run, timing.holding(held)));
    }
    cmds
}

/// When the moment `at` of its recording is heard in `clip`, in seconds of the song, the
/// clip being played at `rate`.
pub fn heard_at(doc: &Document, rate: u32, clip: &AudioClip, at: f64) -> f64 {
    let under = clip.timing.heard(at) - clip.offset_samples as f64 / f64::from(doc.rate(rate));
    let since = under / clip.read_rate();
    match clip.reversed {
        true => doc.tempo.seconds_at(clip.start + clip.len) - since,
        false => doc.tempo.seconds_at(clip.start) + since,
    }
}

/// Which moment of its recording is heard in `clip` at a second of the song.
pub fn moment_at(doc: &Document, rate: u32, clip: &AudioClip, heard: f64) -> f64 {
    clip.timing.played(read(&doc.tempo, clip, f64::from(doc.rate(rate)), heard))
}

/// The nearest two hits are brought to one another by hand, in seconds.
const CLOSE: f64 = 0.01;

/// Where what is heard at `from` can go if `about` stay where they are.
pub fn between(to: f64, about: (f64, f64)) -> f64 {
    let (low, high) = (about.0 + CLOSE, about.1 - CLOSE);
    match low < high {
        true => to.clamp(low, high),
        false => (about.0 + about.1) * 0.5,
    }
}

/// Have what is heard at `from` in these clips be heard at `to`, in seconds of the song,
/// and hold it there. What is heard at either of `about` stays, and so does all that is
/// not between them. Each clip's timing as it is then, where it is another.
pub fn carried(
    doc: &Document,
    rate: u32,
    clips: &[Placed],
    (from, to): (f64, f64),
    about: (f64, f64),
) -> Vec<(TrackId, ClipId, Timing)> {
    let tempo = &doc.tempo;
    let counted = doc.rate(rate);
    let samples = |at| tempo.ticks_to_samples(at, counted);
    let mut out = Vec::new();
    for (track, run) in runs(clips, samples) {
        let (first, last) = (&run[0], &run[run.len() - 1]);
        let timing = &first.timing;
        let under = |at: f64| {
            let inside = |c: &&AudioClip| at < tempo.seconds_at(c.start + c.len);
            read(tempo, run.iter().find(inside).unwrap_or(last), f64::from(counted), at)
        };
        let (begins, ends) =
            (tempo.seconds_at(first.start), tempo.seconds_at(last.start + last.len));
        if from < begins || from > ends {
            continue;
        }
        let sides = [about.0.max(begins), about.1.min(ends)].map(under);
        let (low, high) = (sides[0].min(sides[1]), sides[0].max(sides[1]));
        let outside = |h: &&Held| h.to < low - 1e-6 || h.to > high + 1e-6;
        let mut held: Vec<Held> = timing.held().iter().filter(outside).copied().collect();
        held.extend([low, high].map(|to| Held { at: timing.played(to), to }));
        held.push(Held { at: timing.played(under(from)), to: under(to) });
        let timing = timing.holding(held);
        out.extend(run.iter().map(|c| (track, c.id, timing.clone())));
    }
    out
}

/// The clips of `clip`'s track that are one recording with it, and it itself.
pub fn with_its_run(doc: &Document, rate: u32, track: TrackId, clip: ClipId) -> Vec<Placed> {
    let Some(t) = doc.track(track) else {
        return Vec::new();
    };
    let counted = doc.rate(rate);
    let all: Vec<Placed> = t.audio_clips.iter().map(|c| (track, c.clone())).collect();
    let runs = runs(&all, |at| doc.tempo.ticks_to_samples(at, counted));
    let its = runs.into_iter().find(|(_, run)| run.iter().any(|c| c.id == clip));
    its.map_or(Vec::new(), |(_, run)| run.into_iter().map(|c| (track, c)).collect())
}

/// Hold what is heard at the moment `at` of a recording where it is.
pub fn held_at(timing: &Timing, at: f64) -> Timing {
    let mut held = timing.held().to_vec();
    held.push(Held { at, to: timing.heard(at) });
    timing.holding(held)
}

/// Let go of what is held at the moment `at` of a clip's recording: it is where those
/// about it have it then.
pub fn let_go(timing: &Timing, at: f64) -> Timing {
    let others = timing.held().iter().filter(|h| (h.at - at).abs() > 1e-6);
    timing.holding(others.copied().collect())
}

/// Have what was moved in these clips go only `by` so much of the way: at nought it is as
/// it was played.
pub fn loosened(all: &Together, by: f64) -> Vec<Command> {
    let one = |(track, c): &Placed| {
        let held = c.timing.held().iter().map(|h| Held { at: h.at, to: h.at + (h.to - h.at) * by });
        let timing = match by <= 0.0 {
            true => c.timing.holding(Vec::new()),
            false => c.timing.holding(held.collect()),
        };
        set(*track, std::slice::from_ref(c), timing)
    };
    all.clips().iter().flat_map(one).collect()
}

fn set(track: TrackId, run: &[AudioClip], timing: Timing) -> Vec<Command> {
    let other = run.iter().filter(|c| c.timing != timing);
    let to = |c: &AudioClip| {
        let (clip, timing) = (c.id, timing.clone());
        ClipCommand::SetAudioTiming { track, clip, timing }.into()
    };
    other.map(to).collect()
}
