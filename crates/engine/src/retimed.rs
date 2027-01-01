//! **A tempo, or a recording, changed under a song that is playing.**
//!
//! The engine counts samples, and a change of tempo puts every note of the song
//! on another one. The transport goes with them: it stands where the same place
//! in the music is by the new map ([`SongMap::sample_from`](crate::SongMap::sample_from)),
//! so nothing jumps, and what an instrument is sounding goes on sounding.
//!
//! A recording has a speed of its own. Eight beats into a clip is another place
//! in its sound at another tempo, and going there at once would click. So the
//! song as it was plays on for a moment, on its way out, under the song as it is
//! on its way in. It is the same for a clip that is changed while it is heard: one
//! that is cut, moved or stretched under the transport is in another place of its
//! sound from one sample to the next, and for one that is read more carefully than it
//! was, or less, what is between its samples is no longer quite the same.

use std::sync::Arc;

use applause_dsp::parts::read::SPAN;

use crate::program::{ClipPlan, NodePlan, Program, Span};

/// How long that moment is, in samples: about five milliseconds.
const FADE: usize = 256;

/// The song as it was, and where in it the transport would be.
pub(crate) struct Before {
    pub program: Arc<Program>,
    playhead: u64,
    /// Samples it is still heard for.
    left: usize,
}

impl Before {
    pub fn new(program: Arc<Program>, playhead: u64) -> Self {
        Self {
            program,
            playhead,
            left: FADE,
        }
    }

    pub fn is_over(&self) -> bool {
        self.left == 0
    }

    /// The transport rolled on by `n` samples.
    pub fn rolled(&mut self, n: usize) {
        self.playhead += n as u64;
        self.left = self.left.saturating_sub(n);
    }

    /// How much of it is heard `j` samples into the block. The rest is the song
    /// as it is.
    pub fn share(&self, j: usize) -> f32 {
        self.left.saturating_sub(j) as f32 / (FADE + 1) as f32
    }

    /// What the recordings of `node` play of it, at `gain` a sample.
    pub fn play(
        &self,
        node: &NodePlan,
        out: (&mut [f32], &mut [f32]),
        gain: impl Fn(usize) -> Option<f32>,
    ) {
        let Some(i) = self.program.node_index(node.id) else {
            return;
        };
        let gain = |j| Some(gain(j)? * self.share(j));
        play_clips(&self.program.nodes()[i], self.playhead, out, gain);
    }
}

/// Whether some node plays another recording at `playhead` in `is` than in `was`, or
/// the same one from another place or at another level: what would be heard as a click.
pub(crate) fn jumps(was: &Program, is: &Program, playhead: u64) -> bool {
    is.nodes().iter().any(|node| {
        let Some(old) = was.node_index(node.id).map(|i| &was.nodes()[i]) else {
            return false;
        };
        let untouched =
            Arc::ptr_eq(&old.clips, &node.clips) && Arc::ptr_eq(&old.spans, &node.spans);
        let other = |was: &[Span], is: &[Span]| match (
            sounding(old, was, playhead),
            sounding(node, is, playhead),
        ) {
            (Some(a), Some(b)) => !goes_on(a, b),
            (None, None) => false,
            _ => true,
        };
        !untouched && (other(&old.spans, &node.spans) || other(&old.under, &node.under))
    })
}

/// The clip that `spans` have at `playhead`, and how far into it that is.
fn sounding<'a>(plan: &'a NodePlan, spans: &[Span], playhead: u64) -> Option<(&'a ClipPlan, u64)> {
    let span = spans.get(spans.partition_point(|s| s.end() <= playhead))?;
    let into = playhead.checked_sub(span.at)?;
    Some((&plan.clips[span.clip as usize], span.rel + into))
}

/// Whether the second goes on with what the first was playing.
fn goes_on((a, at): (&ClipPlan, u64), (b, now): (&ClipPlan, u64)) -> bool {
    let care = |c: &ClipPlan| c.varispeed.map(|v| v.care());
    let loud = |c: &ClipPlan, rel| {
        let mut g = [c.envelope(rel)];
        c.ride(rel, &mut g);
        g
    };
    let reads = |c: &ClipPlan, rel| (c.reads(rel), c.rate, c.reversed, loud(c, rel));
    let the_same = reads(a, at) == reads(b, now) && care(a) == care(b);
    Arc::ptr_eq(&a.source, &b.source) && the_same
}

/// A node's recordings from `playhead` on, added to `out`: each sample times
/// what `gain` says of it, or left out where that says nothing.
///
/// The compiler flattened the stack into sorted, non-overlapping spans, so
/// "which clip is heard here?" was answered once at edit time. Binary search
/// rather than a carried cursor: a span is *sampled*, not consumed, so there is
/// no state to keep and a locate costs nothing.
#[inline]
pub(crate) fn play_clips<'a>(
    plan: &'a NodePlan,
    playhead: u64,
    (l, r): (&mut [f32], &mut [f32]),
    gain: impl Fn(usize) -> Option<f32>,
) {
    let block_end = playhead + l.len() as u64;
    let mut sound = [[0.0; SPAN]; 2];
    let here = |spans: &'a [Span]| {
        let first = spans.partition_point(|s| s.end() <= playhead);
        spans[first..].iter().take_while(move |s| s.at < block_end)
    };
    for span in here(&plan.spans).chain(here(&plan.under)) {
        let clip = &plan.clips[span.clip as usize];
        let (first, end) = (span.at.max(playhead), span.end().min(block_end));
        for from in (first..end).step_by(SPAN) {
            let n = (end - from).min(SPAN as u64) as usize;
            // Position within the *whole* clip, so a fade stays where the user
            // put it even when another clip covers the rest.
            let rel = span.rel + (from - span.at);
            clip.sound(rel, n, &mut sound);
            let j = (from - playhead) as usize;
            let mut shape = [0.0; SPAN];
            for (k, g) in shape[..n].iter_mut().enumerate() {
                *g = clip.envelope(rel + k as u64);
            }
            clip.ride(rel, &mut shape[..n]);
            for k in 0..n {
                let Some(level) = gain(j + k) else {
                    continue;
                };
                let g = shape[k] * level;
                l[j + k] += sound[0][k] * g;
                r[j + k] += sound[1][k] * g;
            }
        }
    }
}
