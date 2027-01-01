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

use applause_dsp::parts::care::Care;
use applause_dsp::parts::read::{place, read_at, Kernel, Sound, SPAN};
use applause_dsp::parts::wide::Path;
use applause_stretch::{stretcher_for, StretchAlgo, Warp};

/// Samples that are somebody else's to keep: in a file that is mapped, say, for a recording
/// too long to hold. They are read as any others are, on the audio thread too, so whoever
/// lends them sees to it that they are at hand by then.
pub trait Lent: Send + Sync {
    fn samples(&self) -> &[f32];
}

enum Channel {
    Held(Vec<f32>),
    Lent(Box<dyn Lent>),
}

impl Channel {
    #[inline]
    fn samples(&self) -> &[f32] {
        match self {
            Channel::Held(samples) => samples,
            Channel::Lent(lent) => lent.samples(),
        }
    }
}

/// Sampled audio: `channels` deinterleaved streams of equal length.
#[derive(Default)]
pub struct Source {
    channels: Vec<Channel>,
    frames: usize,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Source({} channels of {} frames)", self.channels.len(), self.frames)
    }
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
        let channels = channels.into_iter().map(Channel::Held).collect();
        Arc::new(Source { channels, frames })
    }

    /// One whose samples are kept elsewhere, as many on every channel as on the shortest.
    pub fn lent(channels: Vec<Box<dyn Lent>>) -> Arc<Source> {
        let frames = channels.iter().map(|c| c.samples().len()).min().unwrap_or(0);
        let channels = channels.into_iter().map(Channel::Lent).collect();
        Arc::new(Source { channels, frames })
    }

    /// Whether its samples are kept elsewhere.
    pub fn is_lent(&self) -> bool {
        self.channels.iter().any(|c| matches!(c, Channel::Lent(_)))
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
        self.channels.get(c).map_or(&[], |c| &c.samples()[..self.frames])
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
                let s = self.channels[0].samples()[i];
                (s, s)
            }
            _ => (self.channels[0].samples()[i], self.channels[1].samples()[i]),
        }
    }

    /// Render this source warped, all channels together.
    ///
    /// **Off the audio thread** — it allocates and runs a stretch, which is the
    /// whole reason the result is a source rather than something the engine
    /// computes. The finished buffer is simply a source in the next program,
    /// so there is nothing to drain on the audio thread: see
    /// [`ClipSpec::rate`](crate::ClipSpec::rate) for the handoff.
    ///
    /// What is moved to another pitch as well is read as carefully as `care`.
    pub fn warped(
        &self,
        warp: Warp,
        (algo, care): (StretchAlgo, Care),
        sample_rate: f32,
    ) -> Arc<Source> {
        let channels: Vec<&[f32]> = (0..self.channels()).map(|c| self.channel(c)).collect();
        Source::new(stretcher_for(algo, care).render_all(&channels, warp, sample_rate))
    }
}

/// How a source is read at a speed that is not its own: what lies between its
/// frames is what was between them when they were recorded, and what goes past
/// too fast to be heard is left out rather than folded back down.
#[derive(Clone, Copy, Debug)]
pub struct Varispeed {
    care: Care,
    kernel: &'static Kernel,
    path: Path,
}

impl Varispeed {
    /// For `rate` source frames a sample, read as carefully as `care`. Off the
    /// audio thread: the first for any speed takes a while to work out.
    pub fn new(rate: f64, care: Care) -> Self {
        Self {
            care,
            kernel: care.kernel(rate),
            path: Path::best(),
        }
    }

    pub(crate) fn care(&self) -> Care {
        self.care
    }

    /// The stereo frames of `source` at each of `n` fractional places, no more
    /// than [`SPAN`] of them and all in one direction. Before the source and
    /// after it is silence; mono duplicates.
    ///
    /// What begins at once has a little of itself ahead of its first frame, were
    /// it read there. It is not: a clip whose edge is dragged out over nothing
    /// sounds as it did.
    #[inline]
    pub fn frames(
        &self,
        source: &Source,
        n: usize,
        at: impl Fn(usize) -> f64,
        out: &mut [[f32; SPAN]; 2],
    ) {
        let mut places = [0i64; SPAN];
        for (k, p) in places[..n].iter_mut().enumerate() {
            *p = place(at(k));
        }
        let stereo = source.channels() > 1;
        let sound = Sound {
            channels: [source.channel(0), source.channel(1)],
            stereo,
        };
        read_at(self.kernel, sound, &places[..n], out, self.path);
        for (k, _) in places[..n].iter().enumerate().filter(|(_, p)| **p < 0) {
            (out[0][k], out[1][k]) = (0.0, 0.0);
        }
        if !stereo {
            out[1] = out[0];
        }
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

    /// The frame at `at` of what is read at `rate`.
    fn at(s: &Source, rate: f64, at: f64) -> (f32, f32) {
        let mut out = [[0.0; SPAN]; 2];
        Varispeed::new(rate, Care::Best).frames(s, 1, |_| at, &mut out);
        (out[0][0], out[1][0])
    }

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
        for far in [1e6, -1e6] {
            assert_eq!(at(&s, 1.3, far), (0.0, 0.0));
        }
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
    fn between_two_frames_is_what_was_there_when_they_were_recorded() {
        let tone = |turns: f64| move |at: f64| (std::f64::consts::TAU * turns * at).sin() as f32;
        // Up to 18.7 kHz of 44.1.
        for turns in [0.01, 0.2, 0.4, 0.424] {
            let tone = tone(turns);
            let s = Source::mono((0..400).map(|i| tone(f64::from(i))).collect());
            for at_ in [200.25, 211.5, 187.9] {
                let (l, r) = at(&s, 0.9, at_);
                assert!((l - tone(at_)).abs() < 2e-3, "{turns} at {at_}: {l}");
                assert_eq!(l, r);
            }
        }
        // Twice as fast there is no room for the upper half of it.
        let s = Source::mono((0..400).map(|i| tone(0.4)(f64::from(i))).collect());
        assert!(at(&s, 2.0, 200.3).0.abs() < 1e-4);
    }

    #[test]
    fn a_warp_renders_every_channel_and_they_stay_the_same_length() {
        let src = Source::stereo(vec![0.5; 1000], vec![-0.5; 1000]);
        let w = src.warped(
            Warp {
                stretch: 2.0,
                pitch_semitones: 0.0,
            },
            (StretchAlgo::Wsola, Care::Best),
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
