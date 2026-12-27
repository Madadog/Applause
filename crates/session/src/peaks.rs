//! **What a recording looks like**, summarised once so a timeline can draw it.
//!
//! An audio clip drawn as a plain block is a clip you cannot edit: where the
//! drum hit is, where the singer breathes and where the take goes quiet are the
//! entire content of an audio edit, and none of them are in a rectangle.
//!
//! # Why the summary lives here and not in the frontend
//!
//! Samples are an engine type ([`applause_engine::Source`]) and a frontend may
//! not name one (boundary law 2). What crosses is this: a `bucket` count and a
//! list of (min, max) pairs — plain numbers, computed once when the audio
//! arrives, shared by every surface that draws that source.
//!
//! # Two resolutions, and nobody chooses between them
//!
//! A frontend asks for the extremes over a *frame span* — one pixel column's
//! worth — and this answers from a fixed bucket size. [`BUCKET`] is 64 frames,
//! which is about 1.3 ms at 48 kHz: finer than one pixel at any zoom this
//! program offers, so a column always covers at least one bucket, and coarse
//! enough that a five-minute stereo take costs under two megabytes.
//!
//! With a whole song on the screen a column is hundreds of buckets, and there
//! are thousands of columns. So the extremes of every [`GROUP`] buckets are kept
//! as well, and a span takes the groups that lie wholly inside it from there and
//! the rest from the buckets. The lowest of the lowest is the lowest, so it is
//! the same answer to the bit, and a caller never hears of it.

use applause_engine::Source;

/// Frames per summarised bucket. The one in which the engine draws a recording
/// that is still being made, so that the two look alike.
pub const BUCKET: u32 = applause_engine::SKETCH as u32;

/// Buckets to a group.
const GROUP: usize = 16;

/// The lowest and highest of these and of what there was already.
fn extremes(of: &[(f32, f32)], among: (f32, f32)) -> (f32, f32) {
    of.iter().fold(among, |(lo, hi), &(l, h)| {
        (if l < lo { l } else { lo }, if h > hi { h } else { hi })
    })
}

/// What there is before anything has been looked at.
const NONE: (f32, f32) = (f32::MAX, f32::MIN);

/// The shape of a source: the lowest and highest sample in each bucket, across
/// every channel.
///
/// Across channels rather than per channel because a timeline draws one
/// waveform per clip: what a user is looking for is *where the sound is*, and
/// two overlaid envelopes answer that no better than their union.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peaks {
    pub(crate) frames: u64,
    pub(crate) pairs: Vec<(f32, f32)>,
    /// The same for every whole [`GROUP`] of those.
    groups: Vec<(f32, f32)>,
}

impl Peaks {
    /// Summarise a source. One pass, `frames / BUCKET` pairs out.
    pub(crate) fn of(source: &Source) -> Self {
        let frames = source.frames();
        // Nothing to summarise. Also what makes the fold below safe to leave
        // unguarded: past this line every bucket spans at least one frame, and
        // a `Source` pads its channels to a common length, so every channel
        // has that frame.
        if frames == 0 {
            return Self::default();
        }
        let buckets = frames.div_ceil(BUCKET as usize);
        let mut pairs = Vec::with_capacity(buckets);
        for b in 0..buckets {
            let from = b * BUCKET as usize;
            let to = (from + BUCKET as usize).min(frames);
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for c in 0..source.channels() {
                for &s in &source.channel(c)[from..to] {
                    lo = lo.min(s);
                    hi = hi.max(s);
                }
            }
            pairs.push((lo, hi));
        }
        let mut peaks = Self {
            frames: frames as u64,
            pairs,
            groups: Vec::new(),
        };
        peaks.group();
        peaks
    }

    /// Take in the groups that have filled up since this was last called: after
    /// any buckets have been added to `pairs`. Never the last bucket, which is
    /// not full yet while a recording is being made.
    pub(crate) fn group(&mut self) {
        let full = self.pairs.len().saturating_sub(1) / GROUP;
        self.groups.truncate(full);
        let new = &self.pairs[self.groups.len() * GROUP..full * GROUP];
        let new = new.as_chunks::<GROUP>().0.iter();
        self.groups.extend(new.map(|g| extremes(g, NONE)));
    }

    /// How much audio this summarises.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Whether there is anything to draw.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The lowest and highest sample in `[from, to)` frames.
    ///
    /// Clamped rather than refused: a clip whose read offset runs past the end
    /// of its source is legal — trimming the front of a take and then dragging
    /// its right edge out makes one — and it draws as silence, which is what it
    /// sounds like.
    ///
    /// A span shorter than one bucket answers from the bucket it falls in, so
    /// zooming in past the summary's resolution flattens the waveform instead
    /// of emptying it.
    pub fn span(&self, from: u64, to: u64) -> (f32, f32) {
        if self.pairs.is_empty() || from >= self.frames {
            return (0.0, 0.0);
        }
        let first = (from / BUCKET as u64) as usize;
        let last = (to.max(from + 1).min(self.frames) - 1) / BUCKET as u64;
        let last = (last as usize).min(self.pairs.len() - 1);
        // The groups that lie wholly inside, and the buckets at either end.
        let a = first.div_ceil(GROUP);
        let b = ((last + 1) / GROUP).min(self.groups.len());
        if a >= b {
            return extremes(&self.pairs[first..=last], NONE);
        }
        let ends = extremes(&self.pairs[first..a * GROUP], NONE);
        let ends = extremes(&self.pairs[b * GROUP..=last], ends);
        extremes(&self.groups[a..b], ends)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source whose sample `i` is `i as f32`, so a bucket's extremes are its
    /// own end points and every assertion below is arithmetic rather than a
    /// remembered number.
    fn ramp(frames: usize) -> std::sync::Arc<Source> {
        Source::mono((0..frames).map(|i| i as f32).collect())
    }

    #[test]
    fn a_bucket_holds_the_extremes_of_its_own_frames() {
        let p = Peaks::of(&ramp(BUCKET as usize * 3));
        assert_eq!(p.pairs.len(), 3);
        assert_eq!(p.pairs[0], (0.0, BUCKET as f32 - 1.0));
        assert_eq!(p.pairs[1], (BUCKET as f32, BUCKET as f32 * 2.0 - 1.0));
    }

    /// The tail is not dropped and not padded: a source that ends mid-bucket
    /// summarises what it has.
    #[test]
    fn a_part_bucket_at_the_end_is_kept() {
        let p = Peaks::of(&ramp(BUCKET as usize + 5));
        assert_eq!(p.pairs.len(), 2);
        assert_eq!(p.pairs[1], (BUCKET as f32, BUCKET as f32 + 4.0));
        assert_eq!(p.frames(), BUCKET as u64 + 5);
    }

    #[test]
    fn a_span_covers_every_bucket_it_touches() {
        let p = Peaks::of(&ramp(BUCKET as usize * 4));
        let n = BUCKET as u64;
        assert_eq!(p.span(0, n * 4), (0.0, n as f32 * 4.0 - 1.0));
        assert_eq!(p.span(n, n * 2), (n as f32, n as f32 * 2.0 - 1.0));
        // Straddling two buckets takes both.
        assert_eq!(p.span(n - 1, n + 1), (0.0, n as f32 * 2.0 - 1.0));
    }

    /// Whatever a span takes from the groups, it is what its buckets say.
    #[test]
    fn a_span_of_many_buckets_is_what_they_all_say_wherever_it_begins_and_ends() {
        let n = BUCKET as usize * (GROUP * 3 + 10) + 7;
        let noise = |i: usize| ((i * i % 1013) as f32 / 1013.0 - 0.5) * (i as f32 * 1e-4).cos();
        let mut whole = Peaks::of(&Source::mono((0..n).map(noise).collect()));
        let every = |p: &Peaks| {
            for from in (0..n as u64).step_by(177) {
                for to in (from + 1..=n as u64).step_by(199) {
                    let first = (from / BUCKET as u64) as usize;
                    let last = ((to - 1) / BUCKET as u64) as usize;
                    let all = p.pairs[first..=last].iter();
                    let want = all.fold(NONE, |a, b| (a.0.min(b.0), a.1.max(b.1)));
                    assert_eq!(p.span(from, to), want, "{from} to {to}");
                }
            }
        };
        every(&whole);
        assert_eq!(whole.groups.len(), 3);
        // Nor does it matter when the buckets came, with the last of them not
        // full yet each time.
        let all = std::mem::take(&mut whole.pairs);
        whole.groups.clear();
        for k in 1..=all.len() {
            whole.pairs.truncate(k - 1);
            whole.pairs.extend([all[k - 1], (0.0, 0.0)]);
            whole.group();
        }
        whole.pairs.pop();
        every(&whole);
    }

    /// The zoomed-in case: a column narrower than a bucket still has something
    /// to draw.
    #[test]
    fn a_span_inside_one_bucket_answers_from_that_bucket() {
        let p = Peaks::of(&ramp(BUCKET as usize * 2));
        assert_eq!(p.span(1, 2), (0.0, BUCKET as f32 - 1.0));
        assert_eq!(
            p.span(BUCKET as u64 + 1, BUCKET as u64 + 2),
            p.span(BUCKET as u64, BUCKET as u64 * 2)
        );
    }

    /// An empty span is not a panic and not a full-height block.
    #[test]
    fn a_span_past_the_end_is_silence() {
        let p = Peaks::of(&ramp(BUCKET as usize));
        assert_eq!(p.span(BUCKET as u64, BUCKET as u64 * 9), (0.0, 0.0));
        assert_eq!(
            p.span(5, 5),
            p.span(5, 6),
            "a zero-width span reads the bucket it is in"
        );
    }

    #[test]
    fn both_channels_are_in_the_one_envelope() {
        let left = vec![0.0; BUCKET as usize];
        let mut right = vec![0.0; BUCKET as usize];
        right[7] = -0.8;
        right[9] = 0.4;
        let p = Peaks::of(&Source::stereo(left, right));
        assert_eq!(p.span(0, BUCKET as u64), (-0.8, 0.4));
    }

    /// Both shapes of nothing: no frames, and no channels to have frames in.
    /// The second is what makes the per-bucket fold safe to leave unguarded —
    /// every bucket it builds has at least one sample in it.
    #[test]
    fn nothing_at_all_summarises_to_nothing() {
        for source in [Source::silence(2, 0), Source::new(Vec::new())] {
            let p = Peaks::of(&source);
            assert!(p.is_empty());
            assert_eq!(p.frames(), 0);
            assert_eq!(p.span(0, 100), (0.0, 0.0));
        }
    }
}
