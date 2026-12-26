//! **Sources** — the sampled audio a clip plays from.
//!
//! A source is **channel-counted** — mono is the one-channel case rather than
//! the only case, so nothing downstream has to be taught about stereo later.
//!
//! # Deinterleaved, and why
//!
//! Channels are separate `Vec`s rather than interleaved frames. The playback
//! loop reads one channel at a time in order, so separate vectors give it two
//! sequential streams instead of one strided one — and a mono source needs no
//! stride arithmetic at all. Capture is the other way round (a take arrives as
//! one interleaved stream from the device), so [`Source::from_interleaved`]
//! deinterleaves once, off the audio thread, at the end of a take.
//!
//! # Shared, never copied
//!
//! A clip holds `Arc<Source>` directly rather than an id into a table. There is
//! no lookup on the read path, no table to keep in sync, and no way to express
//! a dangling reference — the compiler is handed the buffer, so a clip whose
//! source went missing is not a state that exists. Recompiling a program costs
//! one `Arc` clone per clip; the samples never move.

use std::sync::Arc;

use applause_stretch::{stretcher_for, StretchAlgo, Warp};

/// Sampled audio: `channels` deinterleaved streams of equal length.
#[derive(Debug, Default)]
pub struct Source {
    channels: Vec<Vec<f32>>,
    frames: usize,
}

impl Source {
    /// A one-channel source. Played to both sides of the stereo bus, which is
    /// what "a mono recording" has always meant.
    pub fn mono(samples: Vec<f32>) -> Arc<Source> {
        Source::new(vec![samples])
    }

    /// A two-channel source, played straight through.
    pub fn stereo(l: Vec<f32>, r: Vec<f32>) -> Arc<Source> {
        Source::new(vec![l, r])
    }

    /// Any number of channels. Shorter channels are padded so every channel has
    /// the same length — the read path indexes them together, and a ragged
    /// source would otherwise need a per-channel bounds check per sample.
    pub fn new(mut channels: Vec<Vec<f32>>) -> Arc<Source> {
        let frames = channels.iter().map(|c| c.len()).max().unwrap_or(0);
        for c in channels.iter_mut() {
            c.resize(frames, 0.0);
        }
        Arc::new(Source { channels, frames })
    }

    /// Split an interleaved capture into channels — how a finished take becomes
    /// a source. `channels` of 0 yields an empty source rather than dividing by
    /// zero.
    pub fn from_interleaved(samples: &[f32], channels: usize) -> Arc<Source> {
        if channels == 0 {
            return Source::new(Vec::new());
        }
        let frames = samples.len() / channels;
        let mut out = vec![Vec::with_capacity(frames); channels];
        for f in 0..frames {
            for (c, ch) in out.iter_mut().enumerate() {
                ch.push(samples[f * channels + c]);
            }
        }
        Source::new(out)
    }

    /// `frames` of silence, `channels` wide. Useful as a placeholder while a
    /// real source is still loading, so the graph shape doesn't depend on I/O.
    pub fn silence(channels: usize, frames: usize) -> Arc<Source> {
        Source::new(vec![vec![0.0; frames]; channels.max(1)])
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    pub fn channel(&self, c: usize) -> &[f32] {
        self.channels.get(c).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// The stereo frame at `i`, or silence past the end.
    ///
    /// Mono duplicates; two or more channels take the first two. Anything
    /// beyond that is carried for the session's benefit (a four-mic take is a
    /// real thing to record) but is not folded down here — deciding *which*
    /// channels reach the bus is a routing question, and the engine's answer is
    /// "the first two" until there is a mixer surface asking for another.
    #[inline]
    pub fn frame(&self, i: usize) -> (f32, f32) {
        if i >= self.frames {
            return (0.0, 0.0);
        }
        match self.channels.len() {
            0 => (0.0, 0.0),
            1 => {
                let s = self.channels[0][i];
                (s, s)
            }
            _ => (self.channels[0][i], self.channels[1][i]),
        }
    }

    /// The stereo frame at a **fractional** position, linearly interpolated —
    /// the varispeed read.
    ///
    /// Linear interpolation, deliberately: it matches 1.0's varispeed read,
    /// which is what lets the render corpus compare a resampled clip against
    /// 1.0's bounce.
    #[inline]
    pub fn frame_lerp(&self, pos: f64) -> (f32, f32) {
        if pos < 0.0 {
            return (0.0, 0.0);
        }
        let i = pos as usize;
        let frac = (pos - i as f64) as f32;
        let (al, ar) = self.frame(i);
        let (bl, br) = self.frame(i + 1);
        (al + (bl - al) * frac, ar + (br - ar) * frac)
    }

    /// Render this source warped, one channel at a time.
    ///
    /// **Off the audio thread** — it allocates and runs a stretch, which is the
    /// whole reason the result is a source rather than something the engine
    /// computes. The finished buffer is simply a source in the next program,
    /// so there is nothing to drain on the audio thread: see
    /// [`ClipSpec::rate`](crate::ClipSpec::rate) for the handoff.
    pub fn warped(&self, warp: Warp, algo: StretchAlgo, sample_rate: f32) -> Arc<Source> {
        let stretcher = stretcher_for(algo);
        Source::new(
            self.channels
                .iter()
                .map(|c| stretcher.render(c, warp, sample_rate))
                .collect(),
        )
    }
}

/// What a plugin that plays recordings is handed is the very buffer a clip of
/// the same file would play.
impl applause_plugin::Recording for Source {
    fn channels(&self) -> usize {
        self.channels()
    }

    fn frames(&self) -> usize {
        self.frames()
    }

    fn channel(&self, c: usize) -> &[f32] {
        self.channel(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mono_source_plays_to_both_sides() {
        let s = Source::mono(vec![0.5, -0.25]);
        assert_eq!(s.frame(0), (0.5, 0.5));
        assert_eq!(s.frame(1), (-0.25, -0.25));
    }

    #[test]
    fn a_stereo_source_keeps_its_sides_apart() {
        let s = Source::stereo(vec![1.0], vec![-1.0]);
        assert_eq!(s.frame(0), (1.0, -1.0));
    }

    #[test]
    fn reading_past_the_end_is_silence_not_a_panic() {
        let s = Source::mono(vec![1.0]);
        assert_eq!(s.frame(99), (0.0, 0.0));
        assert_eq!(s.frame_lerp(99.5), (0.0, 0.0));
        assert_eq!(s.frame_lerp(-1.0), (0.0, 0.0));
    }

    #[test]
    fn ragged_channels_are_padded_so_the_read_path_needs_no_per_channel_check() {
        let s = Source::new(vec![vec![1.0, 2.0, 3.0], vec![1.0]]);
        assert_eq!(s.frames(), 3);
        assert_eq!(s.frame(2), (3.0, 0.0));
    }

    #[test]
    fn a_take_deinterleaves_into_the_channels_it_was_captured_with() {
        // Two channels, three frames: L=1,2,3  R=-1,-2,-3
        let s = Source::from_interleaved(&[1.0, -1.0, 2.0, -2.0, 3.0, -3.0], 2);
        assert_eq!(s.channels(), 2);
        assert_eq!(s.frames(), 3);
        assert_eq!(s.channel(0), &[1.0, 2.0, 3.0]);
        assert_eq!(s.channel(1), &[-1.0, -2.0, -3.0]);
    }

    #[test]
    fn interpolation_walks_between_neighbouring_frames() {
        let s = Source::mono(vec![0.0, 1.0]);
        assert!((s.frame_lerp(0.25).0 - 0.25).abs() < 1e-6);
        assert!((s.frame_lerp(0.75).0 - 0.75).abs() < 1e-6);
    }

    #[test]
    fn a_warp_renders_every_channel_and_they_stay_the_same_length() {
        let src = Source::stereo(vec![0.5; 1000], vec![-0.5; 1000]);
        let w = src.warped(
            Warp {
                stretch: 2.0,
                pitch_semitones: 0.0,
            },
            StretchAlgo::Wsola,
            48_000.0,
        );
        assert_eq!(w.channels(), 2);
        assert_eq!(
            w.channel(0).len(),
            w.channel(1).len(),
            "channels must stay aligned"
        );
        assert!(
            w.frames() > 1500,
            "a 2x stretch should roughly double the length"
        );
    }
}
