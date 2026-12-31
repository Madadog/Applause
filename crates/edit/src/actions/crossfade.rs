//! **One recording into the next.** Of two clips that overlap, the one on top is
//! the one that is heard; where the first goes out over just the stretch they
//! share while the second comes in over it, the engine plays both. So a
//! crossfade is two fades and nothing else, and is taken apart by dragging
//! either.
//!
//! Clips that only meet are given something to share: each is drawn a little way
//! over the edge between them, into what its recording has there.

use std::collections::BTreeMap;

use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::ids::TrackId;
use applause_model::Command;
use applause_time::MusicalTime;

use crate::action::{Ctx, Outcome};
use crate::ops::clips::{self, Kind};

/// How far each of two clips that meet is drawn over the edge, in seconds.
const REACH: f64 = 0.025;
/// Clips no further apart than this meet: a tick or two is a rounding.
const MEET: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 32);

/// The selected audio clips, by track, in the order they are heard in.
fn rows(c: &Ctx) -> Vec<(TrackId, Vec<AudioClip>)> {
    let mut rows: BTreeMap<TrackId, Vec<AudioClip>> = BTreeMap::new();
    for r in clips::of(c.doc, &c.edit.selection) {
        if let Kind::Audio(a) = &r.kind {
            if !a.muted && a.len > MusicalTime::ZERO {
                rows.entry(r.track).or_default().push((*a).clone());
            }
        }
    }
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.iter_mut()
        .for_each(|(_, row)| row.sort_by_key(|a| a.start));
    rows
}

fn end(a: &AudioClip) -> MusicalTime {
    a.start + a.len
}

/// Whether the second begins in the first or where it ends, and goes on past it.
fn follows(a: &AudioClip, b: &AudioClip) -> bool {
    a.start < b.start && end(a) < end(b) && b.start <= end(a) + MEET
}

pub fn can(c: &Ctx) -> bool {
    rows(c)
        .iter()
        .any(|(_, row)| row.windows(2).any(|w| follows(&w[0], &w[1])))
}

pub fn cross(c: &mut Ctx) -> Outcome {
    let (mut cmds, mut n, mut short) = (Vec::new(), 0, 0);
    for (track, was) in rows(c) {
        let mut now = was.clone();
        for i in 1..now.len() {
            let (first, rest) = now.split_at_mut(i);
            let (a, b) = (first.last_mut().expect("one before"), &mut rest[0]);
            if !follows(a, b) {
                continue;
            }
            let (mut x, mut y) = (a.clone(), b.clone());
            if end(&x) - y.start <= MEET {
                reach(c, &mut x, &mut y);
            }
            let shared = end(&x) - y.start;
            (x.fade_out, y.fade_in) = (shared, shared);
            // What comes in and goes out has to have come in first.
            if x.fade_in + shared > x.len || shared + y.fade_out > y.len {
                short += 1;
                continue;
            }
            (*a, *b) = (x, y);
            n += 1;
        }
        for (was, now) in was.iter().zip(&now) {
            changes(track, was, now, &mut cmds);
        }
    }
    match (n, short) {
        (0, 0) => Outcome::refused("select two audio clips that meet or overlap on a track"),
        (0, _) => Outcome::refused("a clip is too short for the fades it would have"),
        (1, _) => Outcome::commands(cmds).saying("Crossfaded the two clips"),
        (n, _) => Outcome::commands(cmds).saying(format!("{n} crossfades")),
    }
}

/// Draw `a` on and `b` back over the edge between them.
fn reach(c: &Ctx, a: &mut AudioClip, b: &mut AudioClip) {
    let rate = c.sample_rate;
    let edge = c.samples(b.start);
    let by = ((REACH * f64::from(rate)) as u64).min(edge);
    let at = |samples| c.doc.tempo.samples_to_ticks(samples, rate);
    let (from, to) = (at(edge - by), at(edge + by));
    let read = |clip: &AudioClip, a: MusicalTime, b: MusicalTime| {
        let samples = c.samples(b).saturating_sub(c.samples(a));
        (samples as f64 * clip.read_rate()).round() as i64
    };
    // Read backwards, a clip begins to be read at its end.
    if a.reversed {
        a.offset_samples -= read(a, end(a), to);
    }
    a.len = to - a.start;
    if !b.reversed {
        b.offset_samples -= read(b, from, b.start);
    }
    b.len = end(b) - from;
    b.start = from;
}

fn changes(track: TrackId, was: &AudioClip, now: &AudioClip, out: &mut Vec<Command>) {
    let clip = was.id;
    if was.start != now.start {
        let start = now.start;
        out.push(ClipCommand::Move { track, clip, start }.into());
    }
    if was.len != now.len {
        let len = now.len;
        out.push(ClipCommand::Resize { track, clip, len }.into());
    }
    if was.offset_samples != now.offset_samples {
        let offset_samples = now.offset_samples;
        out.push(
            ClipCommand::SetAudioOffset {
                track,
                clip,
                offset_samples,
            }
            .into(),
        );
    }
    if (was.fade_in, was.fade_out) != (now.fade_in, now.fade_out) {
        let (fade_in, fade_out) = (now.fade_in, now.fade_out);
        let gain_db = now.gain_db;
        out.push(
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
}
