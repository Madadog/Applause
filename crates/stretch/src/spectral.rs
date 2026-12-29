//! [`Spectral`]: [`applause_dsp::parts::stretch`] for the length, and a read at another
//! speed for the pitch.

use applause_dsp::parts::care::Care;
use applause_dsp::parts::stretch::{stretched, Heard};

use crate::{at_speed, TimeStretcher, Warp};

/// Pitch-preserving time-stretch in which hits stay sharp and in place, chords steady
/// and stereo as wide as it was, plus a windowed-sinc resample for pitch.
///
/// Its output is exactly `stretch` times as long as what goes in, to the nearest
/// sample.
#[derive(Default)]
pub struct Spectral {
    /// How carefully it is read at another speed, for its pitch.
    pub care: Care,
    /// Whether the throat of a voice stays as it is when the pitch moves.
    pub voice: bool,
}

impl TimeStretcher for Spectral {
    fn name(&self) -> &'static str {
        match self.voice {
            true => "Voice",
            false => "Spectral",
        }
    }

    fn render(&self, src: &[f32], warp: Warp, sr: f32) -> Vec<f32> {
        self.render_all(&[src], warp, sr).remove(0)
    }

    fn render_all(&self, channels: &[&[f32]], warp: Warp, sr: f32) -> Vec<Vec<f32>> {
        let warp = warp.sanitized();
        let had = channels.iter().map(|c| c.len()).max().unwrap_or(0) as f64;
        let long = (had * warp.stretch).round() as usize;
        // To raise the pitch is to read faster, of something that has been made longer by
        // as much. Which of the two is first does not matter to the ear; it is done in
        // the order that leaves the fewest samples to stretch.
        let speed = 2f64.powf(warp.pitch_semitones / 12.0);
        let read = |c: &[f32], long: usize| at_speed(c, speed, long, self.care);
        if speed == 1.0 {
            stretched(channels, sr, long)
        } else if self.voice {
            // The recording itself has to be seen, all of it: what is read first has no more
            // of the top than there is room for, and that is wanted further down.
            let made = Heard::new(channels, sr)
                .to_be_read((long as f64 * speed).round() as usize, speed as f32);
            made.iter().map(|c| read(c, long)).collect()
        } else if speed > 1.0 {
            let short = (had / speed).round() as usize;
            let read: Vec<Vec<f32>> = channels.iter().map(|c| read(c, short)).collect();
            stretched(&slices(&read), sr, long)
        } else {
            let made = stretched(channels, sr, (long as f64 * speed).round() as usize);
            made.iter().map(|c| read(c, long)).collect()
        }
    }
}

fn slices(channels: &[Vec<f32>]) -> Vec<&[f32]> {
    channels.iter().map(|c| &c[..]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: f32 = 48_000.0;

    fn sine(hz: f64, long: usize) -> Vec<f32> {
        (0..long)
            .map(|i| 0.5 * (TAU * hz * i as f64 / f64::from(RATE)).sin() as f32)
            .collect()
    }

    /// How loud a sine at `hz` is in the middle of `x`.
    fn level(x: &[f32], hz: f64) -> f64 {
        const N: usize = 8192;
        let x = &x[x.len() / 2 - N / 2..][..N];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, x) in x.iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * i as f64 / N as f64).cos();
            let turn = TAU * hz * i as f64 / f64::from(RATE);
            re += window * f64::from(*x) * turn.cos();
            im += window * f64::from(*x) * turn.sin();
        }
        re.hypot(im) * 4.0 / N as f64
    }

    fn warp(stretch: f64, pitch_semitones: f64) -> Warp {
        Warp {
            stretch,
            pitch_semitones,
        }
    }

    #[test]
    fn a_warp_that_does_nothing_changes_nothing() {
        let x = sine(440.0, 9_600);
        assert_eq!(Spectral::default().render(&x, Warp::IDENTITY, RATE), x);
    }

    #[test]
    fn length_and_pitch_go_their_own_ways() {
        let x = sine(440.0, 48_000);
        for (stretch, pitch) in [
            (1.0, 12.0),
            (1.0, -12.0),
            (1.5, 0.0),
            (2.0, 7.0),
            (0.6, -5.0),
            (0.5, 12.0),
            (1.0, 0.1),
        ] {
            let out = Spectral::default().render(&x, warp(stretch, pitch), RATE);
            assert_eq!(out.len(), (48_000.0 * stretch).round() as usize);
            let hz = 440.0 * 2f64.powf(pitch / 12.0);
            let off = 20.0 * (level(&out, hz) / 0.5).log10();
            assert!(off.abs() < 0.2, "{stretch}, {pitch}: {off} dB at {hz} Hz");
        }
    }

    /// What a throat like a man's at an "ah" makes of a pulse at `hz`: how loud each of
    /// its partials is.
    fn ah(hz: f64) -> f64 {
        let peaks = [
            (730.0, 120.0, 1.0),
            (1_090.0, 140.0, 0.6),
            (2_440.0, 200.0, 0.3),
        ];
        let one = |(at, wide, much): (f64, f64, f64)| much / (1.0 + ((hz - at) / wide).powi(2));
        0.1 * peaks.map(one).iter().sum::<f64>()
    }

    #[test]
    fn a_voice_that_is_moved_keeps_its_throat() {
        const HZ: f64 = 130.0;
        let mut x = vec![0.0f32; 96_000];
        for k in 1..60 {
            let hz = HZ * f64::from(k);
            for (x, s) in x.iter_mut().zip(sine(hz, 96_000)) {
                *x += (2.0 * ah(hz)) as f32 * s;
            }
        }
        // How far each partial up to 3 kHz is from what the throat would have made of it.
        let off = |voice: bool, pitch: f64| {
            let of = Spectral {
                voice,
                ..Spectral::default()
            };
            let out = of.render(&x, warp(1.0, pitch), RATE);
            assert_eq!(out.len(), x.len());
            let hz = HZ * 2f64.powf(pitch / 12.0);
            let many = (3_000.0 / hz) as i32;
            let one = |k: i32| {
                let hz = hz * f64::from(k);
                20.0 * (level(&out, hz) / ah(hz)).log10().abs()
            };
            (1..=many).map(one).sum::<f64>() / f64::from(many)
        };
        for pitch in [-5.0, 4.0, 7.0] {
            let (moved, kept) = (off(false, pitch), off(true, pitch));
            assert!(
                kept < 3.0 && kept < 0.5 * moved,
                "{pitch}: {kept} for {moved} dB"
            );
        }
    }

    #[test]
    fn what_is_no_voice_is_about_as_loud_when_its_throat_is_kept() {
        let mut seed = 1u32;
        let mut rough = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        };
        let noise: Vec<f32> = (0..96_000).map(|_| 0.2 * rough()).collect();
        let chord = [196.0, 247.0, 294.0, 988.0].map(|hz| sine(hz, 96_000));
        let chord: Vec<f32> = (0..96_000)
            .map(|i| chord.iter().map(|s| 0.4 * s[i]).sum())
            .collect();
        let loud = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32;
        for x in [noise, chord, vec![0.0; 96_000]] {
            for pitch in [-12.0, -3.0, 5.0, 12.0] {
                let of = |voice| {
                    let way = Spectral {
                        voice,
                        ..Spectral::default()
                    };
                    loud(&way.render(&x, warp(1.0, pitch), RATE))
                };
                let more = 10.0 * ((of(true) + 1e-12) / (of(false) + 1e-12)).log10();
                assert!(more.abs() < 6.0, "{pitch}: {more} dB");
            }
        }
    }

    #[test]
    fn what_there_is_no_room_for_any_more_is_not_folded_back() {
        // 15 kHz an octave up would be 30 kHz, which at this rate would be heard at 18.
        let out = Spectral::default().render(&sine(15_000.0, 48_000), warp(1.0, 12.0), RATE);
        let loudest = out[4_000..44_000]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(loudest < 5e-4, "{loudest}");
    }

    #[test]
    fn channels_are_rendered_together() {
        let l = sine(330.0, 30_000);
        let r: Vec<f32> = l.iter().map(|x| -0.5 * x).collect();
        for warp in [warp(1.3, 0.0), warp(1.0, 4.0), warp(0.8, -4.0)] {
            let out = Spectral::default().render_all(&[&l, &r], warp, RATE);
            assert_eq!(out.len(), 2);
            for (l, r) in out[0].iter().zip(&out[1]) {
                assert!((r + 0.5 * l).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn nothing_and_next_to_nothing_can_be_warped() {
        for long in [0, 1, 2, 100] {
            for warp in [warp(10.0, 24.0), warp(0.1, -24.0), warp(3.0, -24.0)] {
                let out = Spectral::default().render(&vec![0.5; long], warp, RATE);
                assert_eq!(out.len(), (long as f64 * warp.stretch).round() as usize);
                assert!(out.iter().all(|x| x.abs() < 1.0));
            }
        }
    }
}
