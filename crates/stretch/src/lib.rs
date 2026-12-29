//! Pluggable audio **time-stretch / pitch-shift**.
//!
//! A clip's [`Warp`] (time ratio + pitch shift) is realised by a [`TimeStretcher`]
//! — an offline algorithm that renders a source buffer into a warped one. Three are
//! provided and the set is open: pick the algorithm per clip via [`StretchAlgo`],
//! and add new variants without touching callers.
//!
//! - [`Resample`] — varispeed (tape): the recording at another rate ([`rate`]),
//!   which couples time and pitch into a single read rate (no independent pitch).
//! - [`Wsola`] — waveform-similarity overlap-add: pitch-preserving time-stretch,
//!   then a resample pass for the (independent) pitch shift.
//! - [`Spectral`] — the same two steps, each done with more care: the stretch is
//!   [`applause_dsp::parts::stretch`], which keeps what is struck sharp and in place,
//!   chords steady and stereo as wide as it was. All channels are rendered together.
//!   As [`StretchAlgo::Voice`] it leaves a voice its throat when the pitch moves.
//!
//! Rendering is **offline** (allocates), done off the audio thread; the engine
//! plays the resulting buffer back at unity, so the realtime path stays simple.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use applause_audio_file::rate;
use applause_dsp::parts::care::Care;
use applause_dsp::parts::read::{read, Sound, Way, SPAN};
use applause_dsp::parts::wide::Path;

/// A time/pitch warp for a clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warp {
    /// Time ratio = output duration / source duration. `1.0` = unchanged, `2.0` =
    /// twice as long (half speed), `0.5` = half as long (double speed).
    pub stretch: f64,
    /// Pitch shift in semitones (`0.0` = unchanged). Honoured independently of
    /// `stretch` only by algorithms that support it (e.g. [`Wsola`]).
    pub pitch_semitones: f64,
}

impl Warp {
    pub const IDENTITY: Warp = Warp {
        stretch: 1.0,
        pitch_semitones: 0.0,
    };

    /// Whether this warp is a no-op (within tight tolerance), so callers can skip
    /// rendering entirely and play the source as-is.
    pub fn is_identity(&self) -> bool {
        (self.stretch - 1.0).abs() < 1e-9 && self.pitch_semitones.abs() < 1e-9
    }

    /// Clamp to sane bounds (avoids absurd buffer sizes / division blow-ups).
    pub fn sanitized(&self) -> Warp {
        Warp {
            stretch: self.stretch.clamp(0.1, 10.0),
            pitch_semitones: self.pitch_semitones.clamp(-24.0, 24.0),
        }
    }
}

mod spectral;
pub use spectral::Spectral;

/// Which time-stretch algorithm a clip uses. Open set — add variants freely; the
/// engine dispatches via [`stretcher_for`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum StretchAlgo {
    /// Varispeed resampling (couples time + pitch). The default — cheap and exact.
    #[default]
    Resample,
    /// Pitch-preserving WSOLA time-stretch + resample for pitch (independent).
    Wsola,
    /// Pitch-preserving stretch of the spectrum, hits kept whole + a windowed-sinc
    /// resample for pitch (independent).
    Spectral,
    /// [`Spectral`](Self::Spectral), and at another pitch the throat of a voice stays as
    /// it was: the same singer, higher or lower. At its own pitch it is the same.
    Voice,
}

/// The boxed [`TimeStretcher`] for an algorithm, which reads as carefully as `care`
/// what it has to read at another speed. Allocates — call off the audio thread.
pub fn stretcher_for(algo: StretchAlgo, care: Care) -> Box<dyn TimeStretcher> {
    match algo {
        StretchAlgo::Resample => Box::new(Resample { care }),
        StretchAlgo::Wsola => Box::new(Wsola {
            care,
            ..Wsola::default()
        }),
        StretchAlgo::Spectral => Box::new(Spectral { care, voice: false }),
        StretchAlgo::Voice => Box::new(Spectral { care, voice: true }),
    }
}

/// An offline mono time-stretch / pitch-shift algorithm.
pub trait TimeStretcher: Send {
    fn name(&self) -> &'static str;
    /// Render all channels of one recording. An algorithm that does not treat them
    /// alike when it is given them one at a time renders them together here.
    fn render_all(&self, channels: &[&[f32]], warp: Warp, sr: f32) -> Vec<Vec<f32>> {
        channels.iter().map(|c| self.render(c, warp, sr)).collect()
    }
    /// Render `src` (mono) warped by `warp` at sample rate `sr` into a fresh buffer.
    fn render(&self, src: &[f32], warp: Warp, sr: f32) -> Vec<f32>;
}

/// Resample `src` so the output is `src.len() / rate` samples long, reading the
/// source at `rate` per output sample. `rate > 1` shortens (and, used for pitch,
/// raises); `rate < 1` lengthens.
fn resample(src: &[f32], rate: f64, care: Care) -> Vec<f32> {
    if src.is_empty() || rate <= 0.0 {
        return Vec::new();
    }
    let long = ((src.len() as f64) / rate).round().max(0.0) as usize;
    at_speed(src, rate, long, care)
}

/// `long` samples, each `speed` samples of `src` on from the one before, read as
/// carefully as `care`. There is time here for more than what is played as it is
/// read can have, and the best is twice as long as it is there.
fn at_speed(src: &[f32], speed: f64, long: usize, care: Care) -> Vec<f32> {
    if care == Care::Best {
        return rate::at_speed(src, speed, long);
    }
    let kernel = care.kernel(speed);
    let mut all = Vec::with_capacity(long + SPAN);
    let mut out = [[0.0; SPAN]; 2];
    while all.len() < long {
        let mut way = Way {
            at: all.len() as f64 * speed,
            step: speed,
            more: 0.0,
        };
        read(
            kernel,
            Sound::one(src),
            &mut way,
            SPAN,
            &mut out,
            Path::best(),
        );
        all.extend_from_slice(&out[0]);
    }
    all.truncate(long);
    all
}

/// Varispeed (tape) resampling. Time and pitch combine into a single read rate
/// `rate = 2^(semitones/12) / stretch`, so a +12 st / 2× stretch cancels out.
#[derive(Default)]
pub struct Resample {
    pub care: Care,
}

impl TimeStretcher for Resample {
    fn name(&self) -> &'static str {
        "Resample"
    }
    fn render(&self, src: &[f32], warp: Warp, _sr: f32) -> Vec<f32> {
        let w = warp.sanitized();
        if w.is_identity() {
            return src.to_vec();
        }
        let rate = 2f64.powf(w.pitch_semitones / 12.0) / w.stretch;
        resample(src, rate, self.care)
    }
}

/// WSOLA time-stretch (pitch-preserving) plus a resample pass for pitch.
///
/// Overlap-add of overlapping source windows at a synthesis hop of `analysis_hop ×
/// time_ratio`; before each add the source window is nudged within `±search` to
/// best match the running output tail (waveform-similarity), which preserves
/// periodicity (hence pitch) far better than plain OLA.
pub struct Wsola {
    pub window: usize,
    pub analysis_hop: usize,
    pub search: usize,
    /// How carefully it is read at another speed, for its pitch.
    pub care: Care,
}

impl Default for Wsola {
    fn default() -> Self {
        // ~21 ms window / ~5 ms hop at 48 kHz — a reasonable general default.
        Wsola {
            window: 1024,
            analysis_hop: 256,
            search: 128,
            care: Care::Best,
        }
    }
}

impl Wsola {
    /// Pitch-preserving time-stretch of `src` to `time_ratio × src.len()`.
    fn time_stretch(&self, src: &[f32], time_ratio: f64) -> Vec<f32> {
        let n = src.len();
        let win = self.window.min(n.max(1));
        if n < win + self.search + 2 || (time_ratio - 1.0).abs() < 1e-9 {
            // Too short to stretch meaningfully, or a no-op: resample to length.
            return resample(src, 1.0 / time_ratio.max(1e-9), Care::Best);
        }
        // Triangular (Bartlett) window for constant overlap-add at 50–75% overlap.
        let w: Vec<f32> = (0..win)
            .map(|i| {
                let x = i as f32 / (win - 1) as f32;
                1.0 - (2.0 * x - 1.0).abs()
            })
            .collect();
        let syn_hop = ((self.analysis_hop as f64) * time_ratio).round().max(1.0) as usize;
        let out_len = ((n as f64) * time_ratio).round().max(1.0) as usize;
        // Headroom of one window so the final overlap-add can't write past the end.
        let mut out = vec![0.0f32; out_len + win];
        let mut norm = vec![0.0f32; out_len + win];
        let mut out_pos = 0usize;
        let mut ana = 0f64; // fractional analysis position (samples)
        let max_base = n.saturating_sub(win); // last in-range window start
                                              // Tail of the previously written window, for similarity search.
        let mut prev_tail = vec![0.0f32; win];
        let mut first = true;
        // Drive by SYNTHESIS coverage so the whole `out_len` is filled — the analysis
        // position is clamped at the source end (the last window keeps covering the
        // tail), which prevents the trailing-silence gap a stretch > 1 would leave.
        while out_pos < out_len {
            let base = (ana.round() as isize).clamp(0, max_base as isize);
            // Pick the offset in [-search, search] whose window best matches the
            // expected continuation, by **normalised** cross-correlation (raw dot
            // product would just prefer the loudest window, not the best-aligned).
            let mut best = 0isize;
            if !first {
                let tail_norm = prev_tail
                    .iter()
                    .map(|x| x * x)
                    .sum::<f32>()
                    .sqrt()
                    .max(1e-9);
                let mut best_score = f32::NEG_INFINITY;
                let mut d = -(self.search as isize);
                while d <= self.search as isize {
                    let start = base + d;
                    if start >= 0 && (start as usize) + win <= n {
                        let s = start as usize;
                        let mut dot = 0.0f32;
                        let mut energy = 0.0f32;
                        for k in 0..win {
                            dot += src[s + k] * prev_tail[k];
                            energy += src[s + k] * src[s + k];
                        }
                        let score = dot / (energy.sqrt().max(1e-9) * tail_norm);
                        if score > best_score {
                            best_score = score;
                            best = d;
                        }
                    }
                    d += 1;
                }
            }
            // Clamp the chosen window fully in range — at the tail this repeats the
            // last window (covering the output) instead of dropping out to silence.
            let start = ((base + best).max(0) as usize).min(max_base);
            for k in 0..win {
                out[out_pos + k] += src[start + k] * w[k];
                norm[out_pos + k] += w[k];
            }
            // The next window should continue where this one's analysis hop lands.
            for k in 0..win {
                prev_tail[k] = src[(start + syn_hop + k).min(n - 1)];
            }
            first = false;
            out_pos += syn_hop;
            ana += self.analysis_hop as f64;
        }
        // Normalise the overlap-add (avoid amplitude ripple where windows sum != 1).
        for i in 0..out.len() {
            if norm[i] > 1e-6 {
                out[i] /= norm[i];
            }
        }
        out.truncate(out_len);
        out
    }
}

impl TimeStretcher for Wsola {
    fn name(&self) -> &'static str {
        "WSOLA"
    }
    fn render(&self, src: &[f32], warp: Warp, _sr: f32) -> Vec<f32> {
        let w = warp.sanitized();
        if w.is_identity() {
            return src.to_vec();
        }
        let p = 2f64.powf(w.pitch_semitones / 12.0);
        // Pitch shift = time-stretch by p (longer/pitch-preserving), then resample
        // by p (shorter, raises pitch) → net duration unchanged, pitch ×p. Combine
        // with the requested stretch S: time-stretch to S·p, resample by p → net S.
        let stretched = self.time_stretch(src, w.stretch * p);
        if (p - 1.0).abs() < 1e-9 {
            stretched
        } else {
            resample(&stretched, p, self.care)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, len: usize, sr: f32) -> Vec<f32> {
        (0..len)
            .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sr).sin())
            .collect()
    }

    /// Zero-crossing count — a cheap proxy for pitch (∝ frequency).
    fn zero_crossings(s: &[f32]) -> usize {
        s.windows(2)
            .filter(|w| (w[0] <= 0.0) != (w[1] <= 0.0))
            .count()
    }

    #[test]
    fn warp_identity_skips() {
        assert!(Warp::IDENTITY.is_identity());
        let src = sine(440.0, 1000, 48_000.0);
        assert_eq!(
            Resample::default().render(&src, Warp::IDENTITY, 48_000.0),
            src
        );
        assert_eq!(Wsola::default().render(&src, Warp::IDENTITY, 48_000.0), src);
    }

    #[test]
    fn resample_stretches_length_and_couples_pitch() {
        let sr = 48_000.0;
        let src = sine(440.0, 4800, sr);
        // 2× stretch (half speed) → ~2× length, and pitch drops ~1 octave (ZCR ~halves).
        let out = Resample::default().render(
            &src,
            Warp {
                stretch: 2.0,
                pitch_semitones: 0.0,
            },
            sr,
        );
        assert!((out.len() as i64 - 9600).abs() < 4, "len {}", out.len());
        let zr_src = zero_crossings(&src) as f64;
        let zr_out = zero_crossings(&out) as f64;
        // same total cycles spread over 2× samples → ZCR density halves; absolute
        // count stays ~equal (same number of cycles), confirming varispeed.
        assert!(
            (zr_out - zr_src).abs() < zr_src * 0.1,
            "src {zr_src} out {zr_out}"
        );
    }

    #[test]
    fn wsola_time_stretch_preserves_pitch() {
        let sr = 48_000.0;
        let src = sine(440.0, 9600, sr);
        // 2× time-stretch, no pitch change: ~2× length, pitch (ZCR density) preserved.
        let out = Wsola::default().render(
            &src,
            Warp {
                stretch: 2.0,
                pitch_semitones: 0.0,
            },
            sr,
        );
        assert!(
            out.len() as f64 > src.len() as f64 * 1.7,
            "stretched length {}",
            out.len()
        );
        let dens_src = zero_crossings(&src) as f64 / src.len() as f64;
        let dens_out = zero_crossings(&out) as f64 / out.len() as f64;
        // Pitch preserved → per-sample zero-crossing density stays close.
        assert!(
            (dens_out - dens_src).abs() < dens_src * 0.2,
            "density src {dens_src} out {dens_out}"
        );
    }

    #[test]
    fn wsola_pitch_shift_preserves_length() {
        let sr = 48_000.0;
        let src = sine(440.0, 9600, sr);
        // +12 semitones, no time change: length preserved, pitch ~doubles (ZCR density ~2×).
        let out = Wsola::default().render(
            &src,
            Warp {
                stretch: 1.0,
                pitch_semitones: 12.0,
            },
            sr,
        );
        assert!(
            (out.len() as f64 - src.len() as f64).abs() < src.len() as f64 * 0.1,
            "len {}",
            out.len()
        );
        let dens_src = zero_crossings(&src) as f64 / src.len() as f64;
        let dens_out = zero_crossings(&out) as f64 / out.len() as f64;
        assert!(
            dens_out > dens_src * 1.6,
            "pitch up: density src {dens_src} out {dens_out}"
        );
    }

    #[test]
    fn wsola_fills_the_tail_no_silent_gap() {
        let sr = 48_000.0;
        let src = sine(440.0, 9600, sr);
        let w = Wsola::default();
        let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
        // A stretch > 1 must cover the whole output — no trailing-silence gap.
        for ratio in [2.0, 10.0] {
            let out = w.render(
                &src,
                Warp {
                    stretch: ratio,
                    pitch_semitones: 0.0,
                },
                sr,
            );
            let tail = &out[out.len() - w.window..];
            assert!(
                rms(tail) > rms(&out) * 0.3,
                "ratio {ratio}: silent tail {} vs {}",
                rms(tail),
                rms(&out)
            );
        }
    }

    #[test]
    fn algo_selector_returns_named_impls() {
        let name = |algo| stretcher_for(algo, Care::Best).name();
        assert_eq!(name(StretchAlgo::Resample), "Resample");
        assert_eq!(name(StretchAlgo::Wsola), "WSOLA");
        assert_eq!(name(StretchAlgo::Spectral), "Spectral");
        assert_eq!(name(StretchAlgo::Voice), "Voice");
    }

    const ALGOS: [StretchAlgo; 4] = [
        StretchAlgo::Resample,
        StretchAlgo::Wsola,
        StretchAlgo::Spectral,
        StretchAlgo::Voice,
    ];

    #[test]
    fn at_another_pitch_every_way_of_reading_is_as_long_and_as_high_and_not_the_same() {
        let src = sine(700.0, 24_000, 48_000.0);
        for algo in ALGOS {
            for pitch_semitones in [-5.0, 7.0, 15.0] {
                let warp = Warp {
                    stretch: 1.3,
                    pitch_semitones,
                };
                let all = Care::ALL.map(|c| stretcher_for(algo, c).render(&src, warp, 48_000.0));
                let best = &all[Care::Best as usize];
                let ups = zero_crossings(best) as f64;
                for (care, one) in Care::ALL.iter().zip(&all) {
                    assert_eq!(one.len(), best.len(), "{algo:?} {care:?}");
                    let off = zero_crossings(one) as f64 / ups - 1.0;
                    assert!(off.abs() < 0.02, "{algo:?} {care:?}: {off}");
                    assert_eq!(one == best, *care == Care::Best, "{algo:?} {care:?}");
                }
            }
        }
    }

    #[test]
    fn at_its_own_pitch_how_it_is_read_does_not_matter() {
        let src = sine(700.0, 24_000, 48_000.0);
        let warp = Warp {
            stretch: 1.3,
            pitch_semitones: 0.0,
        };
        for algo in [
            StretchAlgo::Wsola,
            StretchAlgo::Spectral,
            StretchAlgo::Voice,
        ] {
            let all = Care::ALL.map(|c| stretcher_for(algo, c).render(&src, warp, 48_000.0));
            assert!(all.iter().all(|one| *one == all[0]), "{algo:?}");
        }
    }
}
