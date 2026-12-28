//! **A tempo changed under a song that is playing.**
//!
//! The engine counts samples, and a change of tempo puts every note of the song
//! on another one. The transport goes with them: it stands where the same place
//! in the music is by the new map ([`SongMap::sample_from`](crate::SongMap::sample_from)),
//! so nothing jumps, and what an instrument is sounding goes on sounding.
//!
//! A recording has a speed of its own. Eight beats into a clip is another place
//! in its sound at another tempo, and going there at once would click. So the
//! song as it was plays on for a moment, on its way out, under the song as it is
//! on its way in.

use std::sync::Arc;

use crate::program::{NodePlan, Program};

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

/// A node's recordings from `playhead` on, added to `out`: each sample times
/// what `gain` says of it, or left out where that says nothing.
///
/// The compiler flattened the stack into sorted, non-overlapping spans, so
/// "which clip is heard here?" was answered once at edit time. Binary search
/// rather than a carried cursor: a span is *sampled*, not consumed, so there is
/// no state to keep and a locate costs nothing.
#[inline]
pub(crate) fn play_clips(
    plan: &NodePlan,
    playhead: u64,
    (l, r): (&mut [f32], &mut [f32]),
    gain: impl Fn(usize) -> Option<f32>,
) {
    let block_end = playhead + l.len() as u64;
    let mut k = plan.spans.partition_point(|s| s.end() <= playhead);
    while k < plan.spans.len() && plan.spans[k].at < block_end {
        let span = plan.spans[k];
        let clip = &plan.clips[span.clip as usize];
        for t in span.at.max(playhead)..span.end().min(block_end) {
            let j = (t - playhead) as usize;
            let Some(level) = gain(j) else {
                continue;
            };
            // Position within the *whole* clip, so a fade stays where the user
            // put it even when another clip covers the rest.
            let rel = span.rel + (t - span.at);
            let g = clip.envelope(rel);
            // Distance into the source region, counted from the far end when
            // the clip plays backwards so the same span reads in reverse.
            let d = if clip.reversed {
                clip.len.saturating_sub(1).saturating_sub(rel)
            } else {
                rel
            };
            let (sl, sr) = if clip.unity {
                match usize::try_from(clip.offset.saturating_add_unsigned(d)) {
                    Ok(at) => clip.source.frame(at),
                    // Before the source begins.
                    Err(_) => (0.0, 0.0),
                }
            } else {
                clip.source
                    .frame_lerp(clip.offset as f64 + d as f64 * clip.rate)
            };
            let g = g * level;
            l[j] += sl * g;
            r[j] += sr * g;
        }
        k += 1;
    }
}
