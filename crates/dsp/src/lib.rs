//! **Audio building blocks and a shelf of ready processors.**
//!
//! Two layers, both usable on their own:
//!
//! * **Primitives** — [`pitch_to_freq`], pan laws ([`pan_gains`]) and an
//!   ITU-R BS.1770 / EBU R128 [`LoudnessMeter`]. Plain functions and structs;
//!   take them without buying into anything else. (The RBJ biquads, LFO and
//!   Schroeder comb/allpass sections the processors are built from are
//!   internal.)
//! * **Processors** — a 16-voice synthesizer, [`PolySynth`] ([`synth`]), a
//!   [`DrumMachine`](drums::DrumMachine), a synthesiser of
//!   [sound chips](retro::ChipSynth), one of [speech](speech::SpeechSynth), an
//!   instrument of modelled [strings](strings::StringPlayer), one of modelled
//!   [winds](winds::WindPlayer), one of [machinery](machinery::Machinery), and a composable stock-effects shelf
//!   ([`Gain`], [`Filter`], [`Equalizer`], [`Compressor`], [`Gate`],
//!   [`Reverb`], [`Saturator`], [`Chorus`], [`Flanger`], [`Delay`],
//!   [`StereoUtil`]) with the effects of the instruments beside it
//!   ([`effects::machine`], [`effects::amp`], [`effects::places`]), each implementing [`applause_plugin::Plugin`] so a host
//!   runs them by exactly the same path it runs a CLAP or VST3 plugin.
//!
//! Everything here is **allocation-free after `prepare`** — voices, delay
//! lines, filter state and meter histograms are all sized up front, so
//! `process` is safe to call from a realtime audio callback.
//!
//! [`make`] resolves a [`BuiltinId`] to a boxed processor: the one place that
//! maps the stable saved-project key onto an implementation.
//!
//! One instrument is not on that shelf: the [`soundfont::SoundFontPlayer`],
//! which needs a file before it can be anything and so is built from a path
//! (`PluginRef::SoundFont`) rather than from a `BuiltinId`.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod analog;
pub mod another;
pub mod beat;
pub mod crowd;
pub mod drums;
pub mod effects;
pub mod external;
pub mod fft;
pub mod fm;
pub mod likeness;
pub mod line_up;
pub mod follow;
pub mod keys;
pub mod machinery;
pub mod modular;
pub mod oversampled;
pub mod parts;
pub mod retro;
pub mod sampler;
pub mod shapers;
pub mod shelf;
pub mod shelves;
pub mod soundfont;
pub mod spectral;
pub mod spectrum;
pub mod speech;
pub mod strings;
pub mod synth;
pub mod tune;
pub mod unmix;
pub mod wavetable;
pub mod winds;
pub mod even;
pub mod tone;
pub mod written;

use std::f32::consts::PI;

use applause_plugin::{BuiltinId, Plugin};

pub use applause_plugin::MAX_BLOCK;

pub use effects::{
    Chorus, Compressor, Delay, Equalizer, Filter, Flanger, Gain, Gate, LowPass, Reverb, Saturator,
    StereoUtil,
};

pub use synth::{param as synth_param, PolySynth};

use effects::common::*;

/// What a new instance of `id` is told as it is put into a project, where
/// that is more than nothing: see [`strings::fresh`].
pub fn fresh(id: BuiltinId) -> Vec<(u32, f32)> {
    match id {
        BuiltinId::Strings => strings::fresh(),
        BuiltinId::Winds => winds::fresh(),
        BuiltinId::PolySynth => synth::fresh(),
        _ => Vec::new(),
    }
}

/// Instantiate a built-in processor (off the audio thread; the caller
/// [`prepare`](Plugin::prepare)s it before use). The inverse of the stable
/// `BuiltinId` key a saved project stores.
pub fn make(id: BuiltinId) -> Box<dyn Plugin> {
    match id {
        BuiltinId::PolySynth => Box::new(PolySynth::new()),
        BuiltinId::Gain => Box::new(Gain::new()),
        BuiltinId::LowPass => Box::new(LowPass::new()),
        BuiltinId::Delay => Box::new(Delay::new()),
        BuiltinId::Filter => Box::new(Filter::new()),
        BuiltinId::Eq => Box::new(Equalizer::new()),
        BuiltinId::Compressor => Box::new(Compressor::new()),
        BuiltinId::Gate => Box::new(Gate::new()),
        BuiltinId::Reverb => Box::new(Reverb::new()),
        BuiltinId::Saturator => Box::new(Saturator::new()),
        BuiltinId::Chorus => Box::new(Chorus::new()),
        BuiltinId::Flanger => Box::new(Flanger::new()),
        BuiltinId::StereoUtil => Box::new(StereoUtil::new()),
        BuiltinId::DrumMachine => Box::new(drums::DrumMachine::new()),
        BuiltinId::Retro => Box::new(retro::ChipSynth::new()),
        BuiltinId::Speech => Box::new(speech::SpeechSynth::new()),
        BuiltinId::Strings => Box::new(strings::StringPlayer::new()),
        BuiltinId::Winds => Box::new(winds::WindPlayer::new()),
        BuiltinId::Modular => Box::new(modular::Modular::new()),
        BuiltinId::Spectral => Box::new(spectral::SpectralSynth::new()),
        BuiltinId::Machine(m) => Box::new(effects::Machine::new(m)),
        BuiltinId::GuitarAmp => Box::new(effects::GuitarAmp::new()),
        BuiltinId::Room => Box::new(effects::Room::new()),
        BuiltinId::DrumBus => Box::new(effects::DrumBus::new()),
        BuiltinId::Section => Box::new(effects::Section::new()),
        BuiltinId::Fm => fm::make(),
        BuiltinId::Wavetable => wavetable::make(),
        BuiltinId::Sampler => sampler::make(),
        BuiltinId::ElectricPiano => keys::electric::make(),
        BuiltinId::Organ => keys::organ::make(),
        BuiltinId::Limiter => effects::limiter::make(),
        BuiltinId::Multiband => effects::multiband::make(),
        BuiltinId::Split => effects::split::make(),
        BuiltinId::Transient => effects::transient::make(),
        BuiltinId::Convolution => effects::convolution::make(),
        BuiltinId::Granular => effects::granular::make(),
        BuiltinId::Glitch => effects::glitch::make(),
        BuiltinId::VocalTune => tune::make(),
        BuiltinId::Vocoder => tune::vocoder::make(),
        BuiltinId::Machinery => machinery::make(),
        BuiltinId::Shaper(s) => shapers::make(s),
        BuiltinId::External => external::make(),
        BuiltinId::DeEsser => effects::deesser::make(),
        BuiltinId::NoiseRemover => effects::denoise::make(),
    }
}

/// The frequency of a note number, A4 being 440 Hz.
pub fn pitch_to_freq(pitch: f32) -> f32 {
    440.0 * 2f32.powf((pitch - 69.0) / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::{NoteEvent, NoteExpr, PluginKind};
    use std::f32::consts::TAU;

    fn run(p: &mut dyn Plugin, notes: &[NoteEvent], blocks: usize) -> f32 {
        p.prepare(48_000.0, 512);
        let mut peak = 0.0f32;
        for b in 0..blocks {
            let mut l = [0.0f32; 512];
            let mut r = [0.0f32; 512];
            let ns: &[NoteEvent] = if b == 0 { notes } else { &[] };
            p.process(&mut l, &mut r, ns);
            for s in l.iter().chain(r.iter()) {
                peak = peak.max(s.abs());
            }
        }
        peak
    }

    #[test]
    fn synth_is_silent_without_notes_and_audible_with_one() {
        let mut s = PolySynth::new();
        assert!(run(&mut s, &[], 4) < 1e-6, "silent with no notes");
        let mut s = PolySynth::new();
        let peak = run(
            &mut s,
            &[NoteEvent::On {
                frame: 0,
                pitch: 69,
                velocity: 1.0,
                channel: 0,
            }],
            8,
        );
        assert!(peak > 0.05, "a held note should be audible, peak={peak}");
    }

    #[test]
    fn note_off_lets_the_voice_release_to_silence() {
        let mut s = PolySynth::new();
        s.prepare(48_000.0, 512);
        s.set_param(synth_param::RELEASE, 0.01);
        let mut l = [0.0f32; 512];
        let mut r = [0.0f32; 512];
        s.process(
            &mut l,
            &mut r,
            &[NoteEvent::On {
                frame: 0,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            }],
        );
        s.process(
            &mut l,
            &mut r,
            &[NoteEvent::Off {
                frame: 0,
                pitch: 60,
                channel: 0,
            }],
        );
        // after a generous release window, output collapses
        let mut tail = 0.0f32;
        for _ in 0..200 {
            s.process(&mut l, &mut r, &[]);
            tail = l.iter().fold(0.0, |a, b| a.max(b.abs()));
        }
        assert!(tail < 1e-3, "voice should have released, tail={tail}");
    }

    #[test]
    fn gain_scales_and_lowpass_attenuates_highs() {
        let mut g = Gain::new();
        g.prepare(48_000.0, 4);
        g.set_param(Gain::DB, -6.0);
        let mut l = [1.0f32; 4];
        let mut r = [1.0f32; 4];
        g.process(&mut l, &mut r, &[]);
        assert!((l[0] - 0.501).abs() < 0.01, "-6 dB ~= 0.501, got {}", l[0]);

        // a low-pass should shrink an alternating (near-Nyquist) signal
        let mut lp = LowPass::new();
        lp.prepare(48_000.0, 64);
        lp.set_param(LowPass::CUTOFF, 500.0);
        let mut l: Vec<f32> = (0..64)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let mut r = l.clone();
        for _ in 0..8 {
            lp.process(&mut l, &mut r, &[]);
        }
        let peak = l.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            peak < 0.5,
            "nyquist content should be attenuated, peak={peak}"
        );
    }

    #[test]
    fn delay_produces_an_echo_after_the_delay_time() {
        let mut d = Delay::new();
        d.prepare(48_000.0, 512);
        d.set_param(Delay::TIME, 0.01); // 480 samples
        d.set_param(Delay::MIX, 0.5);
        d.set_param(Delay::FEEDBACK, 0.0);
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r, &[]);
        // echo lands ~480 samples later
        let echo = l[480];
        assert!(echo > 0.3, "expected an echo near sample 480, got {echo}");
    }

    // --- composable effects shelf -----------------------------------------

    const SR: f32 = 48_000.0;
    const MAX_BLOCK: usize = 512; // mirror the engine's activation block for chunked tests

    fn sine(freq: f32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect()
    }
    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
    }
    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }
    /// Run an effect over a copy of `input` (both channels) and return (L, R).
    fn fx(p: &mut dyn Plugin, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        p.prepare(SR, input.len().clamp(1, MAX_BLOCK));
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        // process in MAX_BLOCK chunks so block-bounded effects behave realistically.
        let mut i = 0;
        while i < l.len() {
            let end = (i + MAX_BLOCK).min(l.len());
            // split_at_mut to get disjoint chunk slices
            let (lc, rc) = (&mut l[i..end], &mut r[i..end]);
            p.process(lc, rc, &[]);
            i = end;
        }
        (l, r)
    }

    /// Every built-in instantiates, prepares, and processes to finite output —
    /// instruments fed a note, effects fed white-ish noise.
    #[test]
    fn all_builtins_process_to_finite_output() {
        let noise: Vec<f32> = (0..2048u32)
            .map(|i| {
                let x = i.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((x >> 16) & 0x7fff) as f32 / 16_384.0 - 1.0
            })
            .collect();
        for id in BuiltinId::ALL {
            let mut p = make(id);
            p.prepare(SR, MAX_BLOCK);
            let (mut l, mut r) = (noise.clone(), noise.clone());
            let notes = if p.kind() == PluginKind::Instrument {
                vec![NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 1.0,
                    channel: 0,
                }]
            } else {
                vec![]
            };
            for chunk in (0..l.len()).step_by(MAX_BLOCK) {
                let end = (chunk + MAX_BLOCK).min(l.len());
                let ns: &[NoteEvent] = if chunk == 0 { &notes } else { &[] };
                p.process(&mut l[chunk..end], &mut r[chunk..end], ns);
            }
            assert!(
                l.iter().chain(r.iter()).all(|x| x.is_finite()),
                "{} produced non-finite output",
                id.display_name()
            );
            // params/set_param round-trip without panic, default in range.
            for pi in p.params() {
                assert!(
                    pi.default >= pi.min && pi.default <= pi.max,
                    "{} param {} default out of range",
                    id.display_name(),
                    pi.name
                );
                p.set_param(pi.id, pi.default);
            }
        }
    }

    #[test]
    fn filter_lowpass_cuts_highs_highpass_cuts_lows() {
        let high = sine(12_000.0, 4096, 0.8);
        let low = sine(80.0, 4096, 0.8);

        let mut lp = Filter::new();
        lp.set_param(Filter::MODE, 0.0); // low-pass
        lp.set_param(Filter::CUTOFF, 500.0);
        let (out, _) = fx(&mut lp, &high);
        assert!(
            rms(&out[2048..]) < rms(&high[2048..]) * 0.5,
            "low-pass should cut 12 kHz"
        );

        let mut hp = Filter::new();
        hp.set_param(Filter::MODE, 1.0); // high-pass
        hp.set_param(Filter::CUTOFF, 1_000.0);
        let (out, _) = fx(&mut hp, &low);
        assert!(
            rms(&out[2048..]) < rms(&low[2048..]) * 0.5,
            "high-pass should cut 80 Hz"
        );
    }

    #[test]
    fn eq_flat_passes_through_and_a_boost_raises_the_band() {
        let tone = sine(120.0, 8192, 0.4);
        // flat EQ (all gains 0) ~= unity.
        let mut flat = Equalizer::new();
        let (out, _) = fx(&mut flat, &tone);
        assert!(
            (rms(&out[4096..]) - rms(&tone[4096..])).abs() < 0.02,
            "flat EQ ~ passthrough"
        );

        // boost the low shelf at the tone's frequency.
        let mut boost = Equalizer::new();
        boost.set_param(Equalizer::LOW_FREQ, 200.0);
        boost.set_param(Equalizer::LOW_GAIN, 12.0);
        let (out, _) = fx(&mut boost, &tone);
        assert!(
            rms(&out[4096..]) > rms(&tone[4096..]) * 1.5,
            "+12 dB low shelf lifts a 120 Hz tone"
        );
    }

    #[test]
    fn compressor_reduces_loud_but_leaves_quiet() {
        let loud = sine(200.0, 48_000, 1.0); // ~0 dBFS, above the -18 threshold
        let mut c = Compressor::new();
        let (out, _) = fx(&mut c, &loud);
        assert!(
            peak(&out[24_000..]) < 0.6,
            "a loud signal is compressed, peak={}",
            peak(&out[24_000..])
        );

        let quiet = sine(200.0, 48_000, 0.05); // ~-26 dBFS, below threshold
        let mut c2 = Compressor::new();
        let (out, _) = fx(&mut c2, &quiet);
        assert!(
            (peak(&out[24_000..]) - 0.05).abs() < 0.01,
            "a quiet signal passes ~unchanged"
        );
    }

    #[test]
    fn gate_closes_on_quiet_and_opens_on_loud() {
        let quiet = sine(200.0, 48_000, 0.002); // -54 dBFS, below the -40 threshold
        let mut g = Gate::new();
        let (out, _) = fx(&mut g, &quiet);
        assert!(
            peak(&out[24_000..]) < 0.0005,
            "gate closes on a quiet signal"
        );

        let loud = sine(200.0, 48_000, 0.5); // -6 dBFS, above threshold
        let mut g2 = Gate::new();
        let (out, _) = fx(&mut g2, &loud);
        assert!(
            peak(&out[24_000..]) > 0.4,
            "gate stays open on a loud signal"
        );
    }

    #[test]
    fn reverb_adds_a_tail_after_the_input_stops() {
        let mut sig = sine(440.0, 4096, 0.6);
        sig.extend(std::iter::repeat_n(0.0, 24_000)); // 0.5 s of silence after
        let mut rv = Reverb::new();
        rv.set_param(Reverb::MIX, 1.0);
        rv.set_param(Reverb::ROOM, 0.9);
        let (out, _) = fx(&mut rv, &sig);
        // well into the silent region the reverb is still ringing.
        assert!(
            peak(&out[8_000..20_000]) > 1e-3,
            "reverb tail persists after input stops"
        );
        // a fully dry reverb leaves the silence silent.
        let mut dry = Reverb::new();
        dry.set_param(Reverb::MIX, 0.0);
        let (out, _) = fx(&mut dry, &sig);
        assert!(
            peak(&out[8_000..]) < 1e-4,
            "mix=0 reverb is dry (silent tail)"
        );
    }

    #[test]
    fn saturator_is_bounded_and_changes_the_signal() {
        let sig = sine(200.0, 4096, 1.0);
        let mut s = Saturator::new();
        s.set_param(Saturator::DRIVE, 8.0);
        s.set_param(Saturator::MIX, 1.0);
        let (out, _) = fx(&mut s, &sig);
        assert!(peak(&out) <= 1.0001, "tanh saturation is bounded by 1.0");
        // it actually changed the waveform (harmonics): RMS differs from the input.
        assert!(
            (rms(&out) - rms(&sig)).abs() > 0.05,
            "saturation reshapes the signal"
        );
    }

    #[test]
    fn chorus_and_flanger_are_wet_and_dry_passes_through() {
        let sig = sine(330.0, 8192, 0.5);
        let effects: [(&str, Box<dyn Plugin>); 2] = [
            ("chorus", Box::new(Chorus::new())),
            ("flanger", Box::new(Flanger::new())),
        ];
        for (name, mut p) in effects {
            let (out, _) = fx(&mut *p, &sig);
            assert!(
                out.iter().all(|x| x.is_finite()) && peak(&out) > 0.1,
                "{name} produces wet output"
            );
        }
        // mix=0 passes the input through unchanged.
        let mut ch = Chorus::new();
        ch.set_param(Chorus::MIX, 0.0);
        let (out, _) = fx(&mut ch, &sig);
        assert!((rms(&out) - rms(&sig)).abs() < 1e-4, "chorus mix=0 is dry");
    }

    #[test]
    fn stereo_util_width_zero_and_mono_collapse_to_center() {
        // distinct L/R: a sine on L, silence on R.
        let l_in = sine(200.0, 1024, 0.8);
        let r_in = vec![0.0f32; 1024];
        let mut su = StereoUtil::new();
        su.set_param(StereoUtil::WIDTH, 0.0);
        let (mut l, mut r) = (l_in.clone(), r_in.clone());
        su.process(&mut l, &mut r, &[]);
        assert!(
            l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6),
            "width=0 collapses to mono (L==R)"
        );

        let mut mono = StereoUtil::new();
        mono.set_param(StereoUtil::MONO, 1.0);
        let (mut l, mut r) = (l_in.clone(), r_in.clone());
        mono.process(&mut l, &mut r, &[]);
        assert!(
            l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-6),
            "mono flag collapses to L==R"
        );
    }

    // --- controller events (T1.8) -----------------------------------------

    /// Render the PolySynth over `n` samples, delivering `events` on the first
    /// block only; returns the left channel.
    fn render_synth(events: &[NoteEvent], n: usize) -> Vec<f32> {
        let mut s = PolySynth::new();
        s.prepare(SR, MAX_BLOCK);
        let mut out = vec![0.0f32; n];
        let mut i = 0;
        let mut first = true;
        while i < n {
            let end = (i + MAX_BLOCK).min(n);
            let mut r = vec![0.0f32; end - i];
            let ns: &[NoteEvent] = if first { events } else { &[] };
            s.process(&mut out[i..end], &mut r, ns);
            first = false;
            i = end;
        }
        out
    }
    fn zero_crossings(s: &[f32]) -> usize {
        s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    /// Render the synth over `events` after applying `cfg` (params/wave), holding
    /// a steady note. `cfg` runs before any note plays.
    fn render_synth_cfg(
        events: &[NoteEvent],
        n: usize,
        cfg: impl FnOnce(&mut PolySynth),
    ) -> Vec<f32> {
        let mut s = PolySynth::new();
        s.prepare(SR, MAX_BLOCK);
        cfg(&mut s);
        let mut out = vec![0.0f32; n];
        let mut r = vec![0.0f32; MAX_BLOCK];
        let mut i = 0;
        let mut first = true;
        while i < n {
            let end = (i + MAX_BLOCK).min(n);
            let ns: &[NoteEvent] = if first { events } else { &[] };
            s.process(&mut out[i..end], &mut r[..end - i], ns);
            first = false;
            i = end;
        }
        out
    }

    /// Single-bin DFT magnitude (Goertzel-ish) of `s` at `freq` Hz — a cheap,
    /// deterministic spectral probe for the synth tests.
    fn bin_mag(s: &[f32], freq: f32) -> f32 {
        let w = TAU * freq / SR;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, &x) in s.iter().enumerate() {
            re += x * (w * i as f32).cos();
            im += x * (w * i as f32).sin();
        }
        (re * re + im * im).sqrt() / s.len() as f32
    }

    /// Summed |bin| energy over `[lo, hi)` Hz (a deterministic band probe).
    fn band_energy(s: &[f32], lo: f32, hi: f32) -> f32 {
        let mut e = 0.0f32;
        let mut f = lo;
        while f < hi {
            e += bin_mag(s, f);
            f += 200.0;
        }
        e
    }

    /// Energy in the upper third of the spectrum (a robust "how aliased / how
    /// bright" proxy): sum of |bin| from ~8 kHz up to just under Nyquist.
    fn high_energy(s: &[f32]) -> f32 {
        band_energy(s, 8_000.0, SR * 0.49)
    }

    #[test]
    fn a_notes_own_bend_moves_only_that_note() {
        let on = |pitch| NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 1.0,
            channel: 0,
        };
        let up = |pitch| NoteEvent::Expression {
            frame: 0,
            pitch,
            which: NoteExpr::Tuning,
            value: 12.0,
        };
        let a = zero_crossings(&render_synth(&[on(57)], 12288)[4096..]);
        let a_up = zero_crossings(&render_synth(&[on(57), up(57)], 12288)[4096..]);
        let ratio = a_up as f32 / a as f32;
        assert!((ratio - 2.0).abs() < 0.1, "an octave: {a_up} vs {a}");
        // Aimed at a key nobody is holding, it does nothing.
        let stray = zero_crossings(&render_synth(&[on(57), up(60)], 12288)[4096..]);
        assert_eq!(stray, a);
    }

    #[test]
    fn a_notes_own_modulation_is_the_wheels_vibrato_on_that_note() {
        let on = NoteEvent::On {
            frame: 0,
            pitch: 69,
            velocity: 1.0,
            channel: 0,
        };
        let m = NoteEvent::Expression {
            frame: 0,
            pitch: 69,
            which: NoteExpr::Modulation,
            value: 1.0,
        };
        // Pitch wander: the longest period over the shortest, from upward
        // crossings found to a fraction of a sample.
        let spread = |x: Vec<f32>| {
            let ups: Vec<f32> = x[4096..]
                .windows(2)
                .enumerate()
                .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
                .map(|(i, w)| i as f32 + w[0] / (w[0] - w[1]))
                .collect();
            let periods: Vec<f32> = ups.windows(2).map(|w| w[1] - w[0]).collect();
            let (lo, hi) = periods
                .iter()
                .fold((f32::MAX, 0.0f32), |(lo, hi), &p| (lo.min(p), hi.max(p)));
            hi / lo
        };
        let still = spread(render_synth(&[on], 48_000));
        assert!(still < 1.01, "{still}");
        let moving = spread(render_synth(&[on, m], 48_000));
        assert!(moving > 1.04, "{moving}");
        let wheel = NoteEvent::Cc {
            frame: 0,
            controller: 1,
            value: 127,
            channel: 0,
        };
        let wheeled = spread(render_synth(&[on, wheel], 48_000));
        assert!(wheeled > 1.04, "and the wheel does the same: {wheeled}");
    }

    #[test]
    fn pitch_bend_raises_pitch() {
        let on = NoteEvent::On {
            frame: 0,
            pitch: 69,
            velocity: 1.0,
            channel: 0,
        };
        let unbent = zero_crossings(&render_synth(&[on], 6144)[1024..]);
        let bent = zero_crossings(
            &render_synth(
                &[
                    on,
                    NoteEvent::PitchBend {
                        frame: 0,
                        value: 8191,
                        channel: 0,
                    },
                ],
                6144,
            )[1024..],
        );
        assert!(
            bent > unbent + 2,
            "pitch bend up raises frequency: bent={bent} unbent={unbent}"
        );
    }

    #[test]
    fn pitch_bend_center_is_unity() {
        let on = NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 1.0,
            channel: 0,
        };
        let plain = render_synth(&[on], 2048);
        let centered = render_synth(&[on, NoteEvent::PitchBend { frame: 0, value: 0, channel: 0 }], 2048);
        assert!(
            plain
                .iter()
                .zip(&centered)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "a centre pitch-bend leaves the signal unchanged"
        );
    }

    #[test]
    fn sustain_pedal_holds_note_past_note_off() {
        let mut s = PolySynth::new();
        s.prepare(SR, MAX_BLOCK);
        s.set_param(synth_param::RELEASE, 0.01);
        let mut l = [0.0f32; MAX_BLOCK];
        let mut r = [0.0f32; MAX_BLOCK];
        // key down, pedal down, then key up — the pedal should keep it sounding.
        s.process(
            &mut l,
            &mut r,
            &[
                NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 1.0,
                    channel: 0,
                },
                NoteEvent::Cc {
                    frame: 0,
                    controller: 64,
                    value: 127,
                    channel: 0,
                },
            ],
        );
        s.process(
            &mut l,
            &mut r,
            &[NoteEvent::Off {
                frame: 0,
                pitch: 60,
                channel: 0,
            }],
        );
        let mut held_tail = 0.0f32;
        for _ in 0..200 {
            s.process(&mut l, &mut r, &[]);
            held_tail = l.iter().fold(0.0, |a, b| a.max(b.abs()));
        }
        assert!(
            held_tail > 1e-3,
            "sustain pedal holds the note past note-off, tail={held_tail}"
        );
        // pedal up -> it now releases to silence.
        s.process(
            &mut l,
            &mut r,
            &[NoteEvent::Cc {
                frame: 0,
                controller: 64,
                value: 0,
                channel: 0,
            }],
        );
        let mut released = 0.0f32;
        for _ in 0..200 {
            s.process(&mut l, &mut r, &[]);
            released = l.iter().fold(0.0, |a, b| a.max(b.abs()));
        }
        assert!(
            released < 1e-3,
            "pedal-up lets the held note release, tail={released}"
        );
    }

    /// One that looks ahead is late by as much, and says so: its own tests hold
    /// it to the number. Every other one is on time.
    #[test]
    fn builtins_report_zero_latency() {
        let looks_ahead = [BuiltinId::Limiter];
        for id in BuiltinId::ALL {
            if looks_ahead.contains(&id) {
                continue;
            }
            let mut p = make(id);
            p.prepare(SR, MAX_BLOCK);
            // It has to have heard a cycle or two before it knows the pitch.
            let late = match id {
                BuiltinId::VocalTune => 1_280,
                // And this one a piece of it to look at.
                BuiltinId::NoiseRemover => 2_048,
                _ => 0,
            };
            assert_eq!(
                p.latency(),
                late,
                "{} must report no other latency",
                id.display_name()
            );
        }
    }

    #[test]
    fn effects_ignore_controller_events() {
        let sig = sine(220.0, 1024, 0.5);
        let ctrl = [
            NoteEvent::Cc {
                frame: 0,
                controller: 64,
                value: 127,
                channel: 0,
            },
            NoteEvent::PitchBend {
                frame: 0,
                value: 4096,
                channel: 0,
            },
        ];
        let mut a = Gain::new();
        a.prepare(SR, MAX_BLOCK);
        let (mut la, mut ra) = (sig.clone(), sig.clone());
        a.process(&mut la, &mut ra, &ctrl);
        let mut b = Gain::new();
        b.prepare(SR, MAX_BLOCK);
        let (mut lb, mut rb) = (sig.clone(), sig.clone());
        b.process(&mut lb, &mut rb, &[]);
        assert_eq!(la, lb, "an effect is inert to controller events");
    }

    // --- new synth DSP coverage: PolyBLEP, resonance, filter env -----------

    /// A high-pitched PolyBLEP saw carries far less near-Nyquist energy than a
    /// *naive* `2·phase−1` saw at the same frequency. The naive reference is built
    /// here so the test pins the anti-aliasing win without external fixtures.
    #[test]
    fn polyblep_saw_aliases_less_than_naive() {
        let pitch = 100u8; // ~2637 Hz — high enough that naive saw aliases hard
        let freq = pitch_to_freq(pitch as f32);
        // Render the synth saw with the filter wide open so we measure the
        // oscillator, not the low-pass.
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 1.0,
            channel: 0,
        };
        let blep = render_synth_cfg(&[on], 8192, |s| {
            s.set_param(synth_param::WAVE, 1.0); // saw
            s.set_param(synth_param::CUTOFF, 18_000.0);
            s.set_param(synth_param::RESONANCE, 0.5);
            s.set_param(synth_param::ENV_AMOUNT, 0.0);
            s.set_param(synth_param::ATTACK, 0.001);
            s.set_param(synth_param::SUSTAIN, 1.0);
        });
        // A naive saw at the same freq/amplitude (the synth scales by level*0.3).
        let mut naive = vec![0.0f32; 8192];
        let mut ph = 0.0f32;
        let dt = freq / SR;
        for x in naive.iter_mut() {
            *x = (2.0 * ph - 1.0) * 0.5 * 0.3;
            ph += dt;
            if ph >= 1.0 {
                ph -= 1.0;
            }
        }
        // measure on the steady tail (past the attack/decay transient)
        let tail = 2048;
        let blep_hf = high_energy(&blep[tail..]);
        let naive_hf = high_energy(&naive[tail..]);
        assert!(
            blep_hf < naive_hf * 0.6,
            "PolyBLEP saw should have much less near-Nyquist energy: blep={blep_hf} naive={naive_hf}"
        );
        // sanity: the fundamental survived (we didn't filter away the note)
        assert!(
            bin_mag(&blep[tail..], freq) > 0.01,
            "fundamental should be present"
        );
    }

    /// The band-limited pulse is DC-free at *any* duty cycle: an off-centre PWM
    /// must not leak a `2·duty−1` DC pedestal (a per-note thump and lost
    /// headroom). The waveform's mean over a full period must be ~0 for every
    /// duty, not just 0.5.
    #[test]
    fn pulse_is_dc_free_at_any_duty() {
        let dt = 440.0 / SR; // a normal mid note
        let steps = 200_000u32;
        for &duty in &[0.1f32, 0.2, 0.5, 0.8, 0.95] {
            let mean: f64 = (0..steps)
                .map(|k| square_blep(k as f32 / steps as f32, dt, duty) as f64)
                .sum::<f64>()
                / steps as f64;
            assert!(
                mean.abs() < 1e-3,
                "duty {duty}: DC mean {mean} should be ~0 (was 2·duty−1)"
            );
        }
    }

    /// Raising resonance produces a cutoff-frequency peak: a sine swept *at* the
    /// cutoff comes out louder than with a flat (low-Q) filter.
    #[test]
    fn resonance_creates_a_cutoff_peak() {
        // Note whose fundamental sits right at the filter cutoff.
        let cutoff = pitch_to_freq(69.0); // 440 Hz
        let on = NoteEvent::On {
            frame: 0,
            pitch: 69,
            velocity: 1.0,
            channel: 0,
        };
        let cfg = |q: f32| {
            move |s: &mut PolySynth| {
                s.set_param(synth_param::WAVE, 0.0); // sine → energy concentrated at the cutoff
                s.set_param(synth_param::CUTOFF, cutoff);
                s.set_param(synth_param::RESONANCE, q);
                s.set_param(synth_param::ENV_AMOUNT, 0.0);
                s.set_param(synth_param::ATTACK, 0.001);
                s.set_param(synth_param::SUSTAIN, 1.0);
            }
        };
        let flat = render_synth_cfg(&[on], 8192, cfg(0.5));
        let reso = render_synth_cfg(&[on], 8192, cfg(12.0));
        let flat_e = bin_mag(&flat[2048..], cutoff);
        let reso_e = bin_mag(&reso[2048..], cutoff);
        assert!(
            reso_e > flat_e * 1.5,
            "high resonance should boost energy at the cutoff: flat={flat_e} resonant={reso_e}"
        );
    }

    /// With ENV_AMOUNT > 0 the filter opens on attack then closes as its envelope
    /// decays, so a band well above the (low) base cutoff is bright early and dim
    /// once the env has decayed; with amount 0 it stays constant. We probe a
    /// 1.5–5 kHz band that the sweep moves through (base cutoff is only 300 Hz, so
    /// this band is only audible while the filter env holds the cutoff open).
    #[test]
    fn filter_envelope_changes_brightness_over_time() {
        let on = NoteEvent::On {
            frame: 0,
            pitch: 45,
            velocity: 1.0,
            channel: 0,
        }; // ~110 Hz, rich saw
           // env: snappy open, decay over ~0.1 s to a closed sustain.
        let with_env = render_synth_cfg(&[on], 16384, |s| {
            s.set_param(synth_param::WAVE, 1.0); // saw
            s.set_param(synth_param::CUTOFF, 300.0); // low base → env sweep is audible
            s.set_param(synth_param::RESONANCE, 2.0);
            s.set_param(synth_param::ENV_AMOUNT, 5.0); // open ~5 octaves at peak
            s.set_param(synth_param::FENV_ATTACK, 0.001);
            s.set_param(synth_param::FENV_DECAY, 0.1);
            s.set_param(synth_param::FENV_SUSTAIN, 0.0); // close back down
            s.set_param(synth_param::ATTACK, 0.001);
            s.set_param(synth_param::SUSTAIN, 1.0);
        });
        // early window: env still open. late window: env long decayed (>0.12 s in).
        let early = band_energy(&with_env[256..2304], 1_500.0, 5_000.0);
        let late = band_energy(&with_env[6_000..8_048], 1_500.0, 5_000.0);
        assert!(
            early > late * 3.0,
            "filter-env decay should dim the swept band over time: early={early} late={late}"
        );

        // With amount 0 the brightness is essentially constant across the note.
        let flat = render_synth_cfg(&[on], 16384, |s| {
            s.set_param(synth_param::WAVE, 1.0);
            s.set_param(synth_param::CUTOFF, 300.0);
            s.set_param(synth_param::RESONANCE, 2.0);
            s.set_param(synth_param::ENV_AMOUNT, 0.0);
            s.set_param(synth_param::ATTACK, 0.001);
            s.set_param(synth_param::SUSTAIN, 1.0);
        });
        let fe = band_energy(&flat[256..2304], 1_500.0, 5_000.0);
        let fl = band_energy(&flat[6_000..8_048], 1_500.0, 5_000.0);
        assert!(
            (fe - fl).abs() < fe.max(fl) * 0.4 + 1e-6,
            "with no filter env, brightness should stay roughly constant: early={fe} late={fl}"
        );
    }

    /// Every waveform under extreme params renders finite (no NaN/inf) and doesn't
    /// panic — exercises cutoff at both rails, max resonance, and degenerate
    /// envelopes across the whole pitch range.
    #[test]
    fn synth_stays_finite_across_waves_and_extreme_params() {
        for wave in 0..=4 {
            for &(cutoff, res) in &[(20.0f32, 18.0f32), (20_000.0, 18.0), (50.0, 0.5)] {
                for &(atk, rel) in &[(0.001f32, 0.001f32), (2.0, 3.0)] {
                    let on = NoteEvent::On {
                        frame: 0,
                        pitch: 108,
                        velocity: 1.0,
                        channel: 0,
                    }; // very high note
                    let out = render_synth_cfg(&[on], 4096, |s| {
                        s.set_param(synth_param::WAVE, wave as f32);
                        s.set_param(synth_param::CUTOFF, cutoff);
                        s.set_param(synth_param::RESONANCE, res);
                        s.set_param(synth_param::ENV_AMOUNT, 6.0);
                        s.set_param(synth_param::VEL_FILTER, 4.0);
                        s.set_param(synth_param::PWM, 0.95);
                        s.set_param(synth_param::LFO_RATE, 20.0);
                        s.set_param(synth_param::LFO_PITCH, 1.0);
                        s.set_param(synth_param::LFO_CUTOFF, 2.0);
                        s.set_param(synth_param::ATTACK, atk);
                        s.set_param(synth_param::RELEASE, rel);
                    });
                    assert!(
                        out.iter().all(|x| x.is_finite()),
                        "wave={wave} cutoff={cutoff} res={res} produced non-finite output"
                    );
                    // and it should never explode past a sane ceiling
                    assert!(
                        peak(&out) < 8.0,
                        "wave={wave} output blew up: peak={}",
                        peak(&out)
                    );
                }
            }
        }
    }

    /// New params round-trip through set/get and a re-`prepare` clears all the new
    /// per-voice state (no carried-over ringing / stuck filter envelope).
    #[test]
    fn synth_new_params_and_state_reset() {
        let mut s = PolySynth::new();
        s.prepare(SR, MAX_BLOCK);
        // play a loud note, then re-prepare → must return to silence immediately.
        let mut l = [0.0f32; MAX_BLOCK];
        let mut r = [0.0f32; MAX_BLOCK];
        s.set_param(synth_param::RESONANCE, 18.0);
        s.set_param(synth_param::ENV_AMOUNT, 6.0);
        s.process(
            &mut l,
            &mut r,
            &[NoteEvent::On {
                frame: 0,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            }],
        );
        assert!(peak(&l) > 1e-3, "note should sound");
        s.prepare(SR, MAX_BLOCK); // reset
        s.process(&mut l, &mut r, &[]);
        assert!(
            peak(&l) < 1e-9,
            "prepare() must clear all voice/filter state to silence"
        );
        // every advertised param accepts its full range without panic.
        for pi in s.params() {
            s.set_param(pi.id, pi.min);
            s.set_param(pi.id, pi.max);
            s.set_param(pi.id, pi.default);
        }
    }
}

// ---------------------------------------------------------------------------
// Mixer math: gain, pan laws, loudness
// ---------------------------------------------------------------------------

/// Decibels -> linear amplitude.
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// How much a pan control attenuates the centre. All laws agree at the hard
/// extremes (one side unity, the other silent); they differ only in the middle,
/// which is why a project must record the one it was mixed under.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum PanLaw {
    /// Balance: centre is unity on both sides (no centre dip).
    ZeroDb,
    /// Equal power: centre is −3 dB per side (the default).
    #[default]
    Minus3dB,
    /// −4.5 dB at centre (geometric mean of the −3 and −6 laws).
    Minus4_5dB,
    /// Linear / constant-voltage: centre is −6 dB per side.
    Minus6dB,
}

/// Equal-power pan: `pan` in [-1, 1] -> (left, right) gains (the −3 dB law).
pub fn equal_power_pan(pan: f32) -> (f32, f32) {
    let theta = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
    (theta.cos(), theta.sin())
}

/// Pan `pan` in [-1, 1] -> (left, right) gains under the given [`PanLaw`]. All
/// laws agree at the hard extremes (one side unity, the other silent); they
/// differ only in how much the centre is attenuated.
pub fn pan_gains(pan: f32, law: PanLaw) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    let a = (p + 1.0) * 0.5; // 0 = hard left, 1 = hard right
    match law {
        // Balance: the near side stays at unity, the far side fades out.
        PanLaw::ZeroDb => ((2.0 * (1.0 - a)).min(1.0), (2.0 * a).min(1.0)),
        // Equal power: −3 dB at centre.
        PanLaw::Minus3dB => equal_power_pan(p),
        // −4.5 dB: geometric mean of the −3 and −6 laws.
        PanLaw::Minus4_5dB => {
            let (e_l, e_r) = equal_power_pan(p);
            (
                (((1.0 - a) * e_l).max(0.0)).sqrt(),
                ((a * e_r).max(0.0)).sqrt(),
            )
        }
        // Linear / constant-voltage: −6 dB at centre.
        PanLaw::Minus6dB => (1.0 - a, a),
    }
}

/// ITU-R BS.1770 / EBU R128 loudness meter for the stereo master bus.
///
/// Each channel is K-weighted by a two-stage IIR (a high-shelf "pre" filter then
/// an RLB high-pass) and the K-weighted power `kL² + kR²` is fed to three readings:
/// **momentary** (400 ms sliding mean), **short-term** (3 s sliding mean), and
/// **integrated** — gated per BS.1770: every 100 ms a 400 ms gating block is binned
/// into a fixed loudness histogram, then the integrated value applies the absolute
/// (−70 LUFS) and relative (−10 LU below the ungated mean) gates. All buffers are
/// pre-sized in [`prepare`](Self::prepare) (off the audio thread), so
/// [`push`](Self::push) is allocation- and lock-free — RT-safe. Loudness is
/// `-0.691 + 10·log10(mean power)` (G_L = G_R = 1).
pub struct LoudnessMeter {
    s1: [f64; 5], // pre-filter: b0,b1,b2,a1,a2
    s2: [f64; 5], // RLB high-pass: b0,b1,b2,a1,a2
    /// Per-channel, per-stage Direct-Form-I state `[x1,x2,y1,y2]`: `[ch][stage]`.
    st: [[[f64; 4]; 2]; 2],
    ring: Vec<f32>, // momentary (400 ms) window of K-weighted power
    pos: usize,
    filled: usize,
    sum: f64,
    ring_st: Vec<f32>, // short-term (3 s) window
    pos_st: usize,
    filled_st: usize,
    sum_st: f64,
    /// Integrated gating: a 400 ms gating block is emitted every `hop` samples.
    hop: usize,
    hop_count: usize,
    /// Per-bin **count** of gating blocks (the histogram is only the device for
    /// finding the relative-gate threshold in the loudness domain).
    hist: Vec<u32>,
    /// Per-bin **exact summed power** of those blocks, so the gated mean is computed
    /// from true block powers (no bin-center reconstruction error).
    bin_power: Vec<f64>,
    /// Cached integrated loudness, recomputed each gating block (off the per-sample
    /// hot path enough — once per 100 ms).
    integrated: f32,
}

/// Histogram bin geometry for integrated loudness (0.1 LU steps over [-70, +24]):
/// −70 is the absolute gate; the +24 ceiling never clamps any real master's loudness.
const LUFS_HIST_MIN: f64 = -70.0;
const LUFS_HIST_STEP: f64 = 0.1;
const LUFS_HIST_BINS: usize = 941; // ((24 - (-70)) / 0.1) + 1

impl Default for LoudnessMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl LoudnessMeter {
    pub fn new() -> Self {
        let mut m = LoudnessMeter {
            s1: [0.0; 5],
            s2: [0.0; 5],
            st: [[[0.0; 4]; 2]; 2],
            ring: Vec::new(),
            pos: 0,
            filled: 0,
            sum: 0.0,
            ring_st: Vec::new(),
            pos_st: 0,
            filled_st: 0,
            sum_st: 0.0,
            hop: 4800,
            hop_count: 0,
            hist: vec![0; LUFS_HIST_BINS],
            bin_power: vec![0.0; LUFS_HIST_BINS],
            integrated: -70.0,
        };
        m.prepare(48_000.0);
        m
    }

    /// Recompute the K-weighting coefficients for `sr` and (re)size the windows.
    /// Off the audio thread (`set_sample_rate`).
    pub fn prepare(&mut self, sr: f32) {
        let sr = sr.max(1.0) as f64;
        // Stage 1 — high-shelf "pre" filter (BS.1770 / libebur128 constants).
        let f0 = 1681.974450955533;
        let g = 3.999843853973347;
        let q = 0.7071752369554196;
        let k = (std::f64::consts::PI * f0 / sr).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        self.s1 = [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
            2.0 * (k * k - 1.0) / a0,
            (1.0 - k / q + k * k) / a0,
        ];
        // Stage 2 — RLB high-pass (numerator is exactly 1, -2, 1).
        let f0 = 38.13547087602444;
        let q = 0.5003270373238773;
        let k = (std::f64::consts::PI * f0 / sr).tan();
        let den = 1.0 + k / q + k * k;
        self.s2 = [
            1.0,
            -2.0,
            1.0,
            2.0 * (k * k - 1.0) / den,
            (1.0 - k / q + k * k) / den,
        ];
        self.ring = vec![0.0; ((0.4 * sr) as usize).max(1)];
        self.ring_st = vec![0.0; ((3.0 * sr) as usize).max(1)];
        self.hop = ((0.1 * sr) as usize).max(1);
        self.reset();
    }

    /// Clear all running state (a fresh measurement — e.g. `Cmd::ResetLoudness`).
    pub fn reset(&mut self) {
        self.st = [[[0.0; 4]; 2]; 2];
        // What is left in the rings is not looked at before it is written over:
        // clearing three seconds of them would be felt on the audio thread.
        self.pos = 0;
        self.filled = 0;
        self.sum = 0.0;
        self.pos_st = 0;
        self.filled_st = 0;
        self.sum_st = 0.0;
        self.hop_count = 0;
        self.hist.iter_mut().for_each(|c| *c = 0);
        self.bin_power.iter_mut().for_each(|p| *p = 0.0);
        self.integrated = -70.0;
    }

    /// One K-weighting biquad stage (Direct Form I) for channel `ch`, stage `si`.
    #[inline]
    fn biquad(&mut self, ch: usize, si: usize, x: f64) -> f64 {
        let c = if si == 0 { self.s1 } else { self.s2 };
        let s = &mut self.st[ch][si];
        let y = c[0] * x + c[1] * s[0] + c[2] * s[1] - c[3] * s[2] - c[4] * s[3];
        // Flush the silent-decay tail to zero BEFORE it sinks into the denormal range:
        // this recurrence runs per master sample on the audio thread, and denormal f64
        // ops incur a large microcode penalty on x86 (1e-30 is ~-600 dBFS — far below any
        // real signal, so the meter is unaffected). No global FTZ/DAZ is set.
        let y = if y.abs() < 1e-30 { 0.0 } else { y };
        s[1] = s[0];
        s[0] = x;
        s[3] = s[2];
        s[2] = y;
        y
    }

    /// Loudness of a window mean power (LUFS), floored at -70 for near-silence.
    #[inline]
    fn loudness_of(mean: f64) -> f32 {
        if mean <= 1e-10 {
            return -70.0;
        }
        (-0.691 + 10.0 * mean.log10()).max(-70.0) as f32
    }

    /// Feed one stereo sample; advances both windows and the gating histogram. RT-safe.
    #[inline]
    pub fn push(&mut self, l: f32, r: f32) {
        let l0 = self.biquad(0, 0, l as f64);
        let kl = self.biquad(0, 1, l0);
        let r0 = self.biquad(1, 0, r as f64);
        let kr = self.biquad(1, 1, r0);
        let p = (kl * kl + kr * kr) as f32;
        // Momentary (400 ms) window.
        let len = self.ring.len();
        if len == 0 {
            return;
        }
        if self.filled == len {
            self.sum -= self.ring[self.pos] as f64;
        }
        self.ring[self.pos] = p;
        self.sum += p as f64;
        self.pos = (self.pos + 1) % len;
        if self.filled < len {
            self.filled += 1;
        }
        // Short-term (3 s) window.
        let len_st = self.ring_st.len();
        if len_st > 0 {
            if self.filled_st == len_st {
                self.sum_st -= self.ring_st[self.pos_st] as f64;
            }
            self.ring_st[self.pos_st] = p;
            self.sum_st += p as f64;
            self.pos_st = (self.pos_st + 1) % len_st;
            if self.filled_st < len_st {
                self.filled_st += 1;
            }
        }
        // Integrated: every `hop` samples, bin a full 400 ms gating block. The
        // absolute gate (−70 LUFS) uses the block's *raw* loudness (no −70 floor),
        // so silent / sub-(−70) blocks are excluded — not collapsed onto bin 0 where
        // they would drag down the ungated mean.
        self.hop_count += 1;
        if self.hop_count >= self.hop {
            self.hop_count = 0;
            if self.filled == len {
                let mean = self.sum / len as f64;
                if mean > 0.0 {
                    let lb = -0.691 + 10.0 * mean.log10();
                    if lb >= LUFS_HIST_MIN {
                        let bin = (((lb - LUFS_HIST_MIN) / LUFS_HIST_STEP).round() as usize)
                            .min(LUFS_HIST_BINS - 1);
                        self.hist[bin] = self.hist[bin].saturating_add(1);
                        self.bin_power[bin] += mean; // exact power, no bin-center rounding
                        self.integrated = self.compute_integrated();
                    }
                }
            }
        }
    }

    /// Recompute gated integrated loudness: the ungated mean (over true block powers)
    /// sets the relative gate (−10 LU); the mean of blocks at or above it is the
    /// result. The histogram only locates each block's loudness for the gate test;
    /// the means use the exact accumulated powers, so there's no quantization error.
    fn compute_integrated(&self) -> f32 {
        // Pass 1: ungated mean (every binned block already passed the −70 absolute gate).
        let mut sum_p = 0.0;
        let mut n = 0u64;
        for (bin, &c) in self.hist.iter().enumerate() {
            if c > 0 {
                sum_p += self.bin_power[bin];
                n += c as u64;
            }
        }
        if n == 0 {
            return -70.0;
        }
        let l1 = -0.691 + 10.0 * (sum_p / n as f64).log10();
        // Pass 2: keep only bins whose loudness is at or above the relative gate.
        let thresh = l1 - 10.0;
        let mut sum_p2 = 0.0;
        let mut n2 = 0u64;
        for (bin, &c) in self.hist.iter().enumerate() {
            if c > 0 && LUFS_HIST_MIN + bin as f64 * LUFS_HIST_STEP >= thresh {
                sum_p2 += self.bin_power[bin];
                n2 += c as u64;
            }
        }
        if n2 == 0 {
            return -70.0;
        }
        ((-0.691 + 10.0 * (sum_p2 / n2 as f64).log10()).max(-70.0)) as f32
    }

    /// Momentary loudness (400 ms), LUFS.
    pub fn lufs(&self) -> f32 {
        Self::loudness_of(self.sum / self.filled.max(1) as f64)
    }

    /// Short-term loudness (3 s), LUFS.
    pub fn lufs_short(&self) -> f32 {
        Self::loudness_of(self.sum_st / self.filled_st.max(1) as f64)
    }

    /// Gated integrated loudness (LUFS) over the measurement so far.
    pub fn lufs_integrated(&self) -> f32 {
        self.integrated
    }
}

#[cfg(test)]
mod mixer_math_tests {
    use super::*;

    #[test]
    fn pan_law_centre_attenuation_and_extremes() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
        // Centre attenuation per side matches each law's namesake dB value.
        for (law, c) in [
            (PanLaw::ZeroDb, 1.0f32),
            (PanLaw::Minus3dB, std::f32::consts::FRAC_1_SQRT_2), // −3 dB ≈ 0.7071
            (PanLaw::Minus4_5dB, 0.5946), // geometric mean of −3/−6 ≈ −4.50 dB
            (PanLaw::Minus6dB, 0.5),
        ] {
            let (l, r) = pan_gains(0.0, law);
            assert!(
                close(l, c) && close(r, c),
                "{law:?} centre = ({l}, {r}), want {c}"
            );
        }
        // All laws agree at the hard extremes: one side unity, the other silent.
        for law in [
            PanLaw::ZeroDb,
            PanLaw::Minus3dB,
            PanLaw::Minus4_5dB,
            PanLaw::Minus6dB,
        ] {
            let (ll, lr) = pan_gains(-1.0, law);
            assert!(
                close(ll, 1.0) && close(lr, 0.0),
                "{law:?} hard-left = ({ll}, {lr})"
            );
            let (rl, rr) = pan_gains(1.0, law);
            assert!(
                close(rl, 0.0) && close(rr, 1.0),
                "{law:?} hard-right = ({rl}, {rr})"
            );
        }
    }

    #[test]
    fn loudness_meter_bs1770_calibration() {
        use std::f32::consts::PI;
        let sr = 48_000.0f32;
        let f = 1000.0f32;
        let measure = |amp: f32| {
            let mut m = LoudnessMeter::new();
            m.prepare(sr);
            for i in 0..48_000 {
                let s = amp * (2.0 * PI * f * i as f32 / sr).sin();
                m.push(s, s);
            }
            m.lufs()
        };
        // A both-channel full-scale 1 kHz sine is ≈ 0 LUFS, so -6 dBFS ≈ -6 LUFS.
        let l6 = measure(0.5);
        assert!((l6 + 6.0).abs() < 1.5, "expected ~-6 LUFS, got {l6}");
        // Halving the amplitude drops loudness ~6 LU (verifies the level math).
        let l12 = measure(0.25);
        assert!(
            (l6 - l12 - 6.0).abs() < 0.5,
            "−6 dB should drop ~6 LU: {l6} -> {l12}"
        );
        // Silence floors at -70 LUFS.
        let mut sil = LoudnessMeter::new();
        for _ in 0..48_000 {
            sil.push(0.0, 0.0);
        }
        assert!(
            sil.lufs() <= -70.0 + 1e-3,
            "silence floors at -70, got {}",
            sil.lufs()
        );
    }

    #[test]
    fn loudness_short_term_and_integrated_gating() {
        use std::f32::consts::PI;
        let sr = 48_000.0f32;
        let f = 1000.0f32;
        let mut m = LoudnessMeter::new();
        m.prepare(sr);
        // 4 s of a steady −6 dBFS tone → momentary, short-term, integrated all ≈ −6 LUFS.
        let secs = |s: f32| (s * sr) as usize;
        for i in 0..secs(4.0) {
            let v = 0.5 * (2.0 * PI * f * i as f32 / sr).sin();
            m.push(v, v);
        }
        assert!((m.lufs() + 6.0).abs() < 1.5, "momentary {}", m.lufs());
        assert!(
            (m.lufs_short() + 6.0).abs() < 1.5,
            "short-term {}",
            m.lufs_short()
        );
        assert!(
            (m.lufs_integrated() + 6.0).abs() < 1.5,
            "integrated {}",
            m.lufs_integrated()
        );

        // then 4 s of silence: momentary collapses, but integrated stays ≈ −6 LUFS
        // because the silent gating blocks fall below the relative (−10 LU) gate.
        for _ in 0..secs(4.0) {
            m.push(0.0, 0.0);
        }
        assert!(
            m.lufs() <= -60.0,
            "momentary collapses in silence: {}",
            m.lufs()
        );
        assert!(
            (m.lufs_integrated() + 6.0).abs() < 1.5,
            "integrated gates out silence: {}",
            m.lufs_integrated()
        );

        // reset returns a fresh (empty) measurement.
        m.reset();
        assert!(
            m.lufs_integrated() <= -70.0 + 1e-3,
            "reset clears integrated: {}",
            m.lufs_integrated()
        );
    }
}
