//! **The sounds that come with it**: a few for each chip to begin from.
//!
//! A sound is a chip, the parameters that are not the chip's, and what is
//! drawn. They are named for what they are. None is a copy of a sound from any
//! game: they are what each chip's ordinary techniques come to.

use super::chips::Chip;
use super::draw::{sine, triangle, Drawing, Lane, Sequence, Wave};
use super::params::{param as p, wave as w};

/// One sound.
pub struct Sound {
    /// Its chip's name.
    pub chip: &'static str,
    pub name: &'static str,
    /// On top of the chip's own.
    pub sets: &'static [(u32, f32)],
    pub draw: fn(&mut Drawing),
}

impl Sound {
    /// Every parameter it sets, the chip's first.
    pub fn params(&self) -> Vec<(u32, f32)> {
        let mut out: Vec<(u32, f32)> = Vec::new();
        let chip = Chip::named(self.chip).map_or(&[][..], |c| c.sets);
        for &(id, v) in chip.iter().chain(self.sets) {
            match out.iter_mut().find(|(i, _)| *i == id) {
                Some(had) => had.1 = v,
                None => out.push((id, v)),
            }
        }
        out
    }

    pub fn drawing(&self) -> Drawing {
        let mut d = Drawing::default();
        (self.draw)(&mut d);
        d.tidy();
        d
    }

    pub fn named(name: &str) -> Option<&'static Sound> {
        SOUNDS.iter().find(|s| s.name == name)
    }
}

const A: u32 = p::OSC_A;
const B: u32 = p::OSC_B;
const L1: u32 = p::LFO_1;
const L2: u32 = p::LFO_2;
const AW: u32 = A + p::WAVE;
const BW: u32 = B + p::WAVE;
const PULSE: f32 = w::PULSE as f32;
const TRI: f32 = w::TRIANGLE as f32;
const SAW: f32 = w::SAW as f32;
const DRAWN: f32 = w::DRAWN as f32;
const OFF: f32 = w::OFF as f32;
/// A vibrato's depth: about a third of a semitone.
const VIB: f32 = 17.0;

/// A sequence of volumes out of fifteen, as trackers write them.
fn vol(steps: &[u8]) -> Sequence {
    let steps: Vec<i8> = steps
        .iter()
        .map(|v| ((u16::from(*v) * 64 + 7) / 15) as i8)
        .collect();
    Sequence::of(&steps)
}

fn none(_: &mut Drawing) {}

fn set(d: &mut Drawing, lane: Lane, s: Sequence) {
    *d.lane_mut(lane) = s;
}

/// Every wave the one, at the size it is given.
fn only(d: &mut Drawing, wave: Wave) {
    d.waves = vec![wave];
}

/// A chord as a table: over and over, a note a step.
fn chord(d: &mut Drawing, notes: &[i8]) {
    set(d, Lane::Arpeggio, Sequence::of(notes).repeat(0));
}

pub static SOUNDS: &[Sound] = &[
    // --- 2A03 ---------------------------------------------------------------
    Sound {
        chip: "2A03",
        name: "NES lead 25%",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::RELEASE, 0.06),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.3),
        ],
        draw: |d| set(d, Lane::Volume, vol(&[15, 14, 13, 12, 12, 11])),
    },
    Sound {
        chip: "2A03",
        name: "NES lead 50%",
        sets: &[
            (p::RELEASE, 0.08),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.25),
        ],
        draw: |d| set(d, Lane::Volume, vol(&[10, 13, 15, 14, 13, 12])),
    },
    Sound {
        chip: "2A03",
        name: "NES pluck 12.5%",
        sets: &[
            (A + p::DUTY, 12.5),
            (p::DECAY, 0.55),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.15),
        ],
        draw: |d| set(d, Lane::Wave, Sequence::of(&[7, 3, 1])),
    },
    Sound {
        chip: "2A03",
        name: "NES echo lead",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::PLAY, 1.0),
            (p::ECHO, 12.0),
            (p::ECHO_LEVEL, 45.0),
            (p::ECHOES, 2.0),
            (p::RELEASE, 0.03),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.3),
        ],
        draw: |d| set(d, Lane::Volume, vol(&[15, 13, 12, 11, 10])),
    },
    Sound {
        chip: "2A03",
        name: "NES minor chord",
        sets: &[
            (A + p::DUTY, 50.0),
            (p::DECAY, 1.2),
            (p::SUSTAIN, 30.0),
            (p::RELEASE, 0.1),
        ],
        draw: |d| chord(d, &[0, 3, 7]),
    },
    Sound {
        chip: "2A03",
        name: "NES major chord",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::DECAY, 1.2),
            (p::SUSTAIN, 30.0),
            (p::RELEASE, 0.1),
        ],
        draw: |d| chord(d, &[0, 4, 7]),
    },
    Sound {
        chip: "2A03",
        name: "NES held-chord arpeggio",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::PLAY, 2.0),
            (p::ARP_TICKS, 2.0),
            (p::RELEASE, 0.08),
        ],
        draw: |d| {
            set(
                d,
                Lane::Wave,
                Sequence::of(&[1, 3, 7, 3]).repeat(0).speed(8),
            )
        },
    },
    Sound {
        chip: "2A03",
        name: "NES triangle bass",
        sets: &[
            (AW, TRI),
            (A + p::CLOCKS, 32.0),
            (A + p::LEVEL, 100.0),
            (p::LEVELS, 2.0),
            (p::VELOCITY, 0.0),
            (p::PLAY, 1.0),
        ],
        draw: none,
    },
    Sound {
        chip: "2A03",
        name: "NES triangle kick",
        sets: &[
            (AW, TRI),
            (A + p::CLOCKS, 32.0),
            (A + p::LEVEL, 100.0),
            (p::NOISE, 1.0),
            (p::NOISE_LEVEL, 35.0),
            (p::NOISE_RATE, 14_000.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.5),
        ],
        draw: |d| {
            let drop = Sequence::of(&[12, 2, -6, -12, -17, -20, -22, -24]).other();
            set(d, Lane::Arpeggio, drop);
            set(
                d,
                Lane::Volume,
                vol(&[15, 15, 15, 15, 14, 12, 8, 4, 0]).release(8),
            );
            set(d, Lane::Mix, Sequence::of(&[5, 1]));
        },
    },
    Sound {
        chip: "2A03",
        name: "NES snare",
        sets: &[
            (AW, TRI),
            (A + p::CLOCKS, 32.0),
            (A + p::LEVEL, 90.0),
            (p::NOISE, 1.0),
            (p::NOISE_LEVEL, 70.0),
            (p::NOISE_RATE, 14_000.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.5),
        ],
        draw: |d| {
            set(d, Lane::Arpeggio, Sequence::of(&[0, -5, -9]).other());
            set(
                d,
                Lane::Volume,
                vol(&[15, 13, 11, 9, 7, 6, 4, 3, 2, 1, 0]).release(10),
            );
            set(d, Lane::Mix, Sequence::of(&[5, 5, 4]));
            set(d, Lane::Noise, Sequence::of(&[-3, 0, 1, 2]));
        },
    },
    Sound {
        chip: "2A03",
        name: "NES hi-hat",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_LEVEL, 45.0),
            (p::NOISE_RATE, 112_000.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.2),
        ],
        draw: |d| set(d, Lane::Volume, vol(&[12, 7, 4, 2, 1, 0]).release(5)),
    },
    Sound {
        chip: "2A03",
        name: "NES metal (93-step noise)",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_LEVEL, 50.0),
            (p::NOISE_TAPS, 65.0),
            (p::NOISE_FOLLOW, 2.0),
            (p::DECAY, 0.8),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.2),
        ],
        draw: none,
    },
    Sound {
        chip: "2A03",
        name: "NES sweep laser",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::SWEEP, -4.0),
            (p::SWEEP_RATE, 120.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.2),
        ],
        draw: none,
    },
    Sound {
        chip: "2A07",
        name: "PAL NES lead",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::RELEASE, 0.06),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.3),
        ],
        draw: |d| {
            set(d, Lane::Volume, vol(&[15, 14, 13, 12, 12, 11]));
            set(d, Lane::Arpeggio, Sequence::of(&[12, 0]));
        },
    },
    // --- the Famicom's cartridges -------------------------------------------
    Sound {
        chip: "VRC6",
        name: "VRC6 saw bass",
        sets: &[
            (AW, w::ADDED as f32),
            (A + p::CLOCKS, 14.0),
            (A + p::LEVEL, 80.0),
            (p::DECAY, 1.5),
            (p::SUSTAIN, 55.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.04),
        ],
        draw: none,
    },
    Sound {
        chip: "VRC6",
        name: "VRC6 saw and pulse",
        sets: &[
            (AW, w::ADDED as f32),
            (A + p::CLOCKS, 14.0),
            (BW, PULSE),
            (B + p::CLOCKS, 16.0),
            (B + p::DUTY, 31.25),
            (B + p::FINE, 7.0),
            (B + p::LEVEL, 40.0),
            (p::ATTACK, 0.04),
            (p::RELEASE, 0.12),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.4),
        ],
        draw: none,
    },
    Sound {
        chip: "VRC6",
        name: "VRC6 saw, too loud",
        sets: &[
            (AW, w::ADDED as f32),
            (A + p::CLOCKS, 14.0),
            (A + p::DUTY, 68.75),
            (p::DECAY, 1.0),
            (p::SUSTAIN, 40.0),
            (p::RELEASE, 0.05),
        ],
        draw: none,
    },
    Sound {
        chip: "VRC6",
        name: "VRC6 thin pulse",
        sets: &[
            (A + p::DUTY, 6.25),
            (p::RELEASE, 0.08),
            (L1 + p::DEPTH, VIB),
        ],
        draw: |d| set(d, Lane::Wave, Sequence::of(&[7, 5, 3, 2, 1, 0]).speed(2)),
    },
    Sound {
        chip: "N163",
        name: "N163 organ",
        sets: &[(AW, DRAWN), (p::RELEASE, 0.05), (L1 + p::DEPTH, 12.0)],
        draw: |d| {
            only(
                d,
                Wave::of(32, 4, |x| {
                    0.5 * sine(x) + 0.3 * sine(2.0 * x) + 0.25 * sine(4.0 * x)
                }),
            )
        },
    },
    Sound {
        chip: "N163",
        name: "N163 plucked wave",
        sets: &[
            (AW, DRAWN),
            (p::DECAY, 0.9),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.2),
        ],
        draw: |d| {
            // Six waves, each duller than the last, stepped through as it fades.
            d.waves = (0..6)
                .map(|n| {
                    let keep = 8 >> n.min(3);
                    Wave::of(16, 4, |x| {
                        let y: f32 = (1..=keep.max(1))
                            .map(|h| sine(h as f32 * x) / h as f32)
                            .sum();
                        y * 0.55
                    })
                })
                .collect();
            set(d, Lane::Wave, Sequence::of(&[0, 1, 2, 3, 4, 5]).speed(4));
        },
    },
    Sound {
        chip: "2C33",
        name: "Disk System flute",
        sets: &[
            (AW, DRAWN),
            (p::ATTACK, 0.06),
            (p::RELEASE, 0.12),
            (L1 + p::DEPTH, 20.0),
            (L1 + p::WAIT, 0.35),
            (L1 + p::FADE, 0.3),
        ],
        draw: |d| {
            only(
                d,
                Wave::of(64, 6, |x| 0.85 * sine(x) + 0.15 * sine(2.0 * x)),
            )
        },
    },
    Sound {
        chip: "2C33",
        name: "Disk System bell",
        sets: &[
            (AW, DRAWN),
            (p::DECAY, 2.5),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.6),
        ],
        draw: |d| {
            only(
                d,
                Wave::of(64, 6, |x| {
                    0.5 * sine(x) + 0.3 * sine(4.0 * x) + 0.2 * sine(11.0 * x)
                }),
            )
        },
    },
    // --- Game Boy -----------------------------------------------------------
    Sound {
        chip: "Game Boy",
        name: "Game Boy wave bass",
        sets: &[
            (AW, DRAWN),
            (A + p::CLOCKS, 64.0),
            (A + p::LEVEL, 90.0),
            (p::LEVELS, 5.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.02),
        ],
        draw: |d| only(d, Wave::hex("02468ACEFFFEEDDCCBA9876544332211")),
    },
    Sound {
        chip: "Game Boy",
        name: "Game Boy pluck",
        sets: &[
            (A + p::DUTY, 25.0),
            (p::DECAY, 0.7),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.2),
        ],
        draw: none,
    },
    Sound {
        chip: "Game Boy",
        name: "Game Boy lead",
        sets: &[
            (A + p::DUTY, 12.5),
            (p::DECAY, 3.0),
            (p::SUSTAIN, 60.0),
            (p::RELEASE, 0.1),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.25),
            (p::GLIDE, 0.04),
            (p::PLAY, 1.0),
            (p::LEGATO, 1.0),
        ],
        draw: |d| set(d, Lane::Wave, Sequence::of(&[7, 3, 1])),
    },
    Sound {
        chip: "Game Boy",
        name: "Game Boy wide chord",
        sets: &[
            (A + p::DUTY, 50.0),
            (p::STEREO, 3.0),
            (p::WIDTH, 100.0),
            (p::DECAY, 2.0),
            (p::SUSTAIN, 20.0),
            (p::RELEASE, 0.2),
        ],
        draw: |d| chord(d, &[0, 4, 7, 12]),
    },
    Sound {
        chip: "Game Boy",
        name: "Game Boy 7-bit noise",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_BITS, 7.0),
            (p::NOISE_FOLLOW, 2.0),
            (p::NOISE_LEVEL, 55.0),
            (p::DECAY, 0.6),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.1),
        ],
        draw: none,
    },
    Sound {
        chip: "Game Boy",
        name: "Game Boy snare",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_RATE, 32_768.0),
            (p::NOISE_LEVEL, 70.0),
            (p::DECAY, 0.24),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.24),
            (p::PLAY, 1.0),
        ],
        draw: |d| set(d, Lane::Noise, Sequence::of(&[-6, 0, 3])),
    },
    // --- SID ----------------------------------------------------------------
    Sound {
        chip: "SID",
        name: "SID pulse lead",
        sets: &[
            (A + p::DUTY, 35.0),
            (p::PLAY, 1.0),
            (p::LEGATO, 1.0),
            (p::GLIDE, 0.06),
            (p::ATTACK, 0.008),
            (p::DECAY, 0.75),
            (p::SUSTAIN, 60.0),
            (p::RELEASE, 0.3),
            (L1 + p::DEPTH, 18.0),
            (L1 + p::WAIT, 0.35),
            (L2 + p::DEPTH, 50.0),
            (L2 + p::RATE, 0.5),
            (p::FILTER, 1.0),
            (p::CUTOFF, 3_800.0),
        ],
        draw: none,
    },
    Sound {
        chip: "SID",
        name: "SID arpeggio",
        sets: &[
            (A + p::DUTY, 45.0),
            (p::ATTACK, 0.002),
            (p::DECAY, 1.5),
            (p::SUSTAIN, 45.0),
            (p::RELEASE, 0.4),
            (L2 + p::DEPTH, 60.0),
            (L2 + p::RATE, 0.4),
        ],
        draw: |d| chord(d, &[0, 3, 7, 12]),
    },
    Sound {
        chip: "SID",
        name: "SID filter bass",
        sets: &[
            (AW, SAW),
            (BW, PULSE),
            (B + p::COARSE, -12.0),
            (B + p::DUTY, 40.0),
            (p::PLAY, 1.0),
            (p::DECAY, 0.75),
            (p::SUSTAIN, 20.0),
            (p::RELEASE, 0.1),
            (p::FILTER, 1.0),
            (p::CUTOFF, 220.0),
            (p::RESONANCE, 45.0),
            (p::FILTER_ENV, 45.0),
        ],
        draw: none,
    },
    Sound {
        chip: "SID",
        name: "SID hard sync",
        sets: &[
            (AW, SAW),
            (A + p::COARSE, 7.0),
            (BW, SAW),
            (B + p::LEVEL, 0.0),
            (p::SYNC, 1.0),
            (p::PLAY, 1.0),
            (p::DECAY, 2.4),
            (p::SUSTAIN, 50.0),
            (p::RELEASE, 0.2),
            (L1 + p::MOVES, 6.0),
            (L1 + p::DEPTH, 55.0),
            (L1 + p::RATE, 0.7),
            (p::MOTION, 1.0),
        ],
        draw: none,
    },
    Sound {
        chip: "SID",
        name: "SID ring bell",
        sets: &[
            (AW, TRI),
            (A + p::COARSE, 12.0),
            (BW, TRI),
            (B + p::COARSE, 19.0),
            (B + p::FINE, 2.0),
            (B + p::LEVEL, 0.0),
            (p::LINK, 1.0),
            (p::DECAY, 2.4),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.75),
        ],
        draw: none,
    },
    Sound {
        chip: "SID",
        name: "SID joined waves bass",
        sets: &[
            (AW, w::PULSE_TRI as f32),
            (A + p::DUTY, 55.0),
            (A + p::LEVEL, 90.0),
            (p::PLAY, 1.0),
            (p::DECAY, 0.9),
            (p::SUSTAIN, 50.0),
            (p::RELEASE, 0.1),
            (L2 + p::DEPTH, 30.0),
            (L2 + p::RATE, 0.8),
        ],
        draw: none,
    },
    Sound {
        chip: "SID",
        name: "SID pulse pad",
        sets: &[
            (A + p::DUTY, 50.0),
            (p::UNISON, 3.0),
            (p::DETUNE, 9.0),
            (p::WIDTH, 60.0),
            (p::ATTACK, 0.25),
            (p::SUSTAIN, 80.0),
            (p::RELEASE, 1.5),
            (p::MOTION, 1.0),
            (L2 + p::DEPTH, 70.0),
            (L2 + p::RATE, 0.25),
            (p::FILTER, 1.0),
            (p::CUTOFF, 2_200.0),
        ],
        draw: none,
    },
    Sound {
        chip: "SID",
        name: "SID snare",
        sets: &[
            (A + p::DUTY, 50.0),
            (p::NOISE, 2.0),
            (p::NOISE_LEVEL, 75.0),
            (p::NOISE_RATE, 45_000.0),
            (p::PLAY, 1.0),
            (p::DECAY, 0.3),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.3),
        ],
        draw: |d| {
            // One channel taking turns: noise, two ticks of a falling pulse,
            // and noise again.
            set(d, Lane::Mix, Sequence::of(&[4, 1, 1, 4]));
            set(d, Lane::Arpeggio, Sequence::of(&[0, -5, -12]).other());
            set(d, Lane::Noise, Sequence::of(&[0, 0, 0, -7, -5, -3]));
        },
    },
    Sound {
        chip: "SID",
        name: "SID kick",
        sets: &[
            (AW, TRI),
            (A + p::LEVEL, 100.0),
            (p::NOISE, 2.0),
            (p::NOISE_LEVEL, 50.0),
            (p::NOISE_RATE, 30_000.0),
            (p::PLAY, 1.0),
            (p::DECAY, 0.45),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.45),
        ],
        draw: |d| {
            set(d, Lane::Mix, Sequence::of(&[4, 1]));
            let drop = Sequence::of(&[0, 0, -10, -16, -20, -23, -25, -26]).other();
            set(d, Lane::Arpeggio, drop);
        },
    },
    // --- AY and YM ----------------------------------------------------------
    Sound {
        chip: "AY-3-8910",
        name: "AY buzz bass",
        sets: &[
            (A + p::LEVEL, 90.0),
            (BW, w::RAMP as f32),
            (B + p::LEVEL, 0.0),
            (p::LINK, 2.0),
            (p::PLAY, 1.0),
            (p::VELOCITY, 0.0),
        ],
        draw: none,
    },
    Sound {
        chip: "AY-3-8910",
        name: "AY lead",
        sets: &[
            (p::DECAY, 1.6),
            (p::SUSTAIN, 70.0),
            (p::RELEASE, 0.3),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.2),
        ],
        draw: none,
    },
    Sound {
        chip: "AY-3-8910",
        name: "AY chord",
        sets: &[
            (p::STEREO, 2.0),
            (p::WIDTH, 70.0),
            (p::DECAY, 1.4),
            (p::SUSTAIN, 40.0),
            (p::RELEASE, 0.4),
        ],
        draw: |d| chord(d, &[0, 3, 7]),
    },
    Sound {
        chip: "AY-3-8910",
        name: "AY noise drum",
        sets: &[
            (p::NOISE, 1.0),
            (p::NOISE_LEVEL, 80.0),
            (p::NOISE_RATE, 9_000.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.5),
        ],
        draw: |d| {
            set(d, Lane::Mix, Sequence::of(&[5, 5, 4]));
            set(d, Lane::Arpeggio, Sequence::of(&[0, -7, -12]).other());
            set(
                d,
                Lane::Volume,
                vol(&[15, 14, 13, 11, 10, 8, 6, 4, 2, 0]).release(9),
            );
        },
    },
    Sound {
        chip: "YM2149",
        name: "ST buzz lead",
        sets: &[
            (BW, w::PEAK as f32),
            (B + p::CLOCKS, 512.0),
            (B + p::LEVEL, 0.0),
            (B + p::FINE, 5.0),
            (p::LINK, 2.0),
            (p::PLAY, 1.0),
            (p::LEGATO, 1.0),
            (p::GLIDE, 0.05),
            (p::RELEASE, 0.03),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.3),
        ],
        draw: none,
    },
    // --- SN76489 ------------------------------------------------------------
    Sound {
        chip: "SN76489",
        name: "Master System lead",
        sets: &[
            (A + p::LEVEL, 45.0),
            (p::DECAY, 1.5),
            (p::SUSTAIN, 65.0),
            (p::RELEASE, 0.3),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.25),
            (BW, PULSE),
            (B + p::LEVEL, 30.0),
            (B + p::FINE, 9.0),
        ],
        draw: none,
    },
    Sound {
        chip: "SN76489",
        name: "SN periodic bass",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_TAPS, 1.0),
            (p::NOISE_FOLLOW, 2.0),
            (p::NOISE_TABLE, 7.0),
            (p::NOISE_LEVEL, 100.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.05),
        ],
        draw: none,
    },
    Sound {
        chip: "SN76489",
        name: "SN cymbal",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_RATE, 7_000.0),
            (p::NOISE_LEVEL, 60.0),
            (p::DECAY, 0.8),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 0.8),
        ],
        draw: none,
    },
    // --- PC Engine ----------------------------------------------------------
    Sound {
        chip: "HuC6280",
        name: "PC Engine lead",
        sets: &[
            (AW, DRAWN),
            (p::DECAY, 2.0),
            (p::SUSTAIN, 75.0),
            (p::RELEASE, 0.3),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.3),
        ],
        draw: |d| {
            only(
                d,
                Wave::of(32, 5, |x| {
                    if x < 0.3 {
                        0.9
                    } else {
                        -0.5 + 0.4 * sine(x * 2.0)
                    }
                }),
            )
        },
    },
    Sound {
        chip: "HuC6280",
        name: "PC Engine strings",
        sets: &[
            (AW, DRAWN),
            (BW, DRAWN),
            (B + p::FINE, 11.0),
            (A + p::LEVEL, 50.0),
            (B + p::LEVEL, 50.0),
            (p::STEREO, 3.0),
            (p::WIDTH, 40.0),
            (p::ATTACK, 0.12),
            (p::RELEASE, 0.6),
        ],
        draw: |d| only(d, Wave::of(32, 5, |x| 1.0 - 2.0 * x)),
    },
    Sound {
        chip: "HuC6280",
        name: "PC Engine slap bass",
        sets: &[
            (AW, DRAWN),
            (A + p::LEVEL, 90.0),
            (p::PLAY, 1.0),
            (p::DECAY, 1.0),
            (p::SUSTAIN, 25.0),
            (p::RELEASE, 0.1),
        ],
        draw: |d| {
            let body = |x: f32, edge: f32| 0.8 * triangle(x) + edge * sine(x * 5.0);
            d.waves = vec![
                Wave::of(32, 5, |x| if x < 0.2 { 1.0 } else { -0.8 }),
                Wave::of(32, 5, |x| body(x, 0.45)),
                Wave::of(32, 5, |x| body(x, 0.2)),
                Wave::of(32, 5, |x| body(x, 0.0)),
            ];
            set(d, Lane::Wave, Sequence::of(&[0, 0, 1, 1, 1, 2, 2, 2, 2, 3]));
        },
    },
    // --- SCC, Namco ---------------------------------------------------------
    Sound {
        chip: "SCC",
        name: "SCC lead",
        sets: &[
            (AW, DRAWN),
            (p::DECAY, 2.5),
            (p::SUSTAIN, 70.0),
            (p::RELEASE, 0.25),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.25),
            (p::ECHO, 9.0),
            (p::ECHO_LEVEL, 35.0),
        ],
        draw: |d| {
            only(
                d,
                Wave::of(32, 8, |x| {
                    0.6 * sine(x) + 0.35 * sine(3.0 * x) - 0.3 * sine(4.0 * x) + 0.2 * sine(7.0 * x)
                }),
            )
        },
    },
    Sound {
        chip: "SCC",
        name: "SCC bass",
        sets: &[
            (AW, DRAWN),
            (A + p::LEVEL, 95.0),
            (p::PLAY, 1.0),
            (p::DECAY, 0.8),
            (p::SUSTAIN, 35.0),
            (p::RELEASE, 0.08),
        ],
        draw: |d| {
            only(
                d,
                Wave::of(32, 8, |x| {
                    0.75 * sine(x) + 0.4 * sine(2.0 * x) + 0.2 * sine(5.0 * x)
                }),
            )
        },
    },
    Sound {
        chip: "Namco WSG",
        name: "Namco arcade lead",
        sets: &[
            (AW, DRAWN),
            (p::DECAY, 0.9),
            (p::SUSTAIN, 40.0),
            (p::RELEASE, 0.1),
        ],
        draw: |d| only(d, Wave::hex("7ACDEEDCA7532123579BDEFEDB975312")),
    },
    Sound {
        chip: "Namco WSG",
        name: "Namco siren",
        sets: &[
            (AW, DRAWN),
            (L1 + p::DEPTH, 60.0),
            (L1 + p::RATE, 2.2),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.02),
        ],
        draw: |d| {
            d.shapes[0] = (0..16)
                .map(|k| if k < 8 { k * 16 - 64 } else { 176 - k * 16 })
                .map(|y: i32| y.clamp(-64, 64) as i8)
                .collect();
            only(d, Wave::of(32, 4, sine));
        },
    },
    // --- Paula --------------------------------------------------------------
    Sound {
        chip: "Paula",
        name: "Paula pad",
        sets: &[
            (AW, DRAWN),
            (BW, DRAWN),
            (B + p::FINE, -9.0),
            (B + p::DRAWN, 2.0),
            (p::STEREO, 1.0),
            (p::WIDTH, 70.0),
            (p::ATTACK, 0.3),
            (p::RELEASE, 1.2),
            (p::CURVE, 1.0),
            (L2 + p::DEPTH, 0.0),
        ],
        draw: |d| {
            d.waves = vec![
                Wave::of(128, 8, |x| 0.7 * (1.0 - 2.0 * x) + 0.3 * sine(2.0 * x)),
                Wave::of(128, 8, |x| {
                    0.6 * sine(x) + 0.25 * sine(3.0 * x) + 0.15 * sine(6.0 * x)
                }),
            ];
        },
    },
    Sound {
        chip: "Paula",
        name: "Paula chip lead",
        sets: &[
            (AW, DRAWN),
            (p::STEREO, 1.0),
            (p::WIDTH, 60.0),
            (p::DECAY, 1.2),
            (p::SUSTAIN, 60.0),
            (p::RELEASE, 0.2),
            (L1 + p::DEPTH, VIB),
            (L1 + p::WAIT, 0.2),
            (p::HIGH_CUT, 12_000.0),
        ],
        draw: |d| only(d, Wave::of(32, 8, |x| if x < 0.25 { 1.0 } else { -1.0 })),
    },
    Sound {
        chip: "Paula",
        name: "Paula wave sequence",
        sets: &[
            (AW, DRAWN),
            (p::STEREO, 1.0),
            (p::WIDTH, 60.0),
            (p::DECAY, 2.0),
            (p::SUSTAIN, 50.0),
            (p::RELEASE, 0.3),
        ],
        draw: |d| {
            // A filter closing, drawn eight times: how a tracker had one.
            d.waves = (0..8)
                .map(|n| {
                    let top = 16 >> (n / 2);
                    Wave::of(64, 8, |x| {
                        let y: f32 = (1..=top).map(|h| sine(h as f32 * x) / h as f32).sum();
                        y * 0.55
                    })
                })
                .collect();
            set(
                d,
                Lane::Wave,
                Sequence::of(&[0, 1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2, 1])
                    .repeat(0)
                    .speed(3),
            );
        },
    },
    // --- Atari --------------------------------------------------------------
    Sound {
        chip: "POKEY",
        name: "POKEY lead",
        sets: &[
            (p::DECAY, 0.9),
            (p::SUSTAIN, 50.0),
            (p::RELEASE, 0.1),
            (BW, PULSE),
            (B + p::COARSE, 12.0),
            (B + p::LEVEL, 30.0),
        ],
        draw: none,
    },
    Sound {
        chip: "POKEY",
        name: "POKEY buzz bass",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_BITS, 4.0),
            (p::NOISE_TAPS, 3.0),
            (p::NOISE_FOLLOW, 2.0),
            (p::NOISE_LEVEL, 80.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.05),
        ],
        draw: none,
    },
    Sound {
        chip: "POKEY",
        name: "POKEY explosion",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_RATE, 6_000.0),
            (p::NOISE_LEVEL, 100.0),
            (p::DECAY, 1.6),
            (p::SUSTAIN, 0.0),
            (p::RELEASE, 1.6),
            (p::PLAY, 1.0),
        ],
        draw: |d| {
            set(
                d,
                Lane::Noise,
                Sequence::of(&[12, 0, -5, -10, -14, -18, -22, -26]).speed(6),
            )
        },
    },
    Sound {
        chip: "TIA",
        name: "TIA square",
        sets: &[(p::DECAY, 0.8), (p::SUSTAIN, 60.0), (p::RELEASE, 0.05)],
        draw: none,
    },
    Sound {
        chip: "TIA",
        name: "TIA buzz",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_BITS, 4.0),
            (p::NOISE_TAPS, 3.0),
            (p::NOISE_FOLLOW, 2.0),
            (p::NOISE_LEVEL, 80.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.03),
        ],
        draw: none,
    },
    Sound {
        chip: "TIA",
        name: "TIA engine",
        sets: &[
            (AW, OFF),
            (p::NOISE, 1.0),
            (p::NOISE_BITS, 4.0),
            (p::NOISE_TAPS, 3.0),
            (p::NOISE_GATE, 1.0),
            (p::NOISE_FOLLOW, 1.0),
            (p::NOISE_LEVEL, 80.0),
            (p::PLAY, 1.0),
            (p::RELEASE, 0.03),
        ],
        draw: none,
    },
    // --- one wire, and none -------------------------------------------------
    Sound {
        chip: "Beeper",
        name: "Beeper lead",
        sets: &[(A + p::DUTY, 10.0), (p::PLAY, 1.0), (p::RELEASE, 0.01)],
        draw: |d| set(d, Lane::Wave, Sequence::of(&[7, 3, 1, 0])),
    },
    Sound {
        chip: "Beeper",
        name: "Beeper chords",
        sets: &[(p::PLAY, 2.0), (p::ARP_TICKS, 1.0), (p::RELEASE, 0.01)],
        draw: none,
    },
    Sound {
        chip: "No chip",
        name: "Drawn wave, in tune",
        sets: &[
            (AW, DRAWN),
            (p::DECAY, 3.0),
            (p::SUSTAIN, 60.0),
            (p::RELEASE, 0.4),
            (p::MOTION, 1.0),
        ],
        draw: none,
    },
    Sound {
        chip: "No chip",
        name: "Wide saws",
        sets: &[
            (AW, SAW),
            (p::UNISON, 7.0),
            (p::DETUNE, 22.0),
            (p::WIDTH, 80.0),
            (p::ATTACK, 0.02),
            (p::RELEASE, 0.5),
            (p::FILTER, 1.0),
            (p::CUTOFF, 6_000.0),
            (p::MOTION, 1.0),
        ],
        draw: none,
    },
    Sound {
        chip: "No chip",
        name: "Sample and hold",
        sets: &[
            (AW, OFF),
            (p::NOISE, 3.0),
            (p::NOISE_FOLLOW, 1.0),
            (p::NOISE_TUNE, -24.0),
            (p::NOISE_LEVEL, 100.0),
            (p::DECAY, 2.0),
            (p::RELEASE, 0.4),
            (p::MOTION, 1.0),
            (p::FILTER, 1.0),
            (p::CUTOFF, 1_500.0),
            (p::RESONANCE, 60.0),
            (p::FILTER_KEY, 100.0),
        ],
        draw: none,
    },
];
