//! **Sounds that come with it**, though no recording does: each is worked out
//! from sums when the first sampler is made, and is then a recording like any
//! other. They are what it plays while it has none of its own.
//!
//! Between them they are every way it can be used: pads that go round in loops
//! with no seam (every partial fits the loop a whole number of times, after P.
//! Nasca's PADsynth), bars struck softly and hard, strings plucked in turn, a
//! bass whose loop is a single wave, a kit with one drum to a key, and two bars
//! of that kit cut into slices. The drums are the drum machine's own.

use std::f64::consts::TAU;
use std::sync::{Arc, LazyLock};

use super::levels::Owned;
use super::map::{Group, Info, Looped, Map, Shape, Shown, Zone, MADE};
use super::play::{made_ready, Built};
use crate::drums::{glimpse::Glimpse, param as drum, Slot};
use crate::fft::Fft;

pub const NAMES: [&str; 9] = [
    "None",
    "Glass",
    "Choir",
    "Strings",
    "Mallet",
    "Pluck",
    "Round Bass",
    "Kit",
    "Sliced Beat",
];

const RATE: f64 = 48_000.0;

/// Everything made: the sounds, and a map of them for each of [`NAMES`].
struct Made {
    sounds: Vec<(String, Arc<Owned>)>,
    maps: Vec<Map>,
}

static MADE_ALL: LazyLock<Made> = LazyLock::new(|| {
    let mut m = Making::default();
    let maps = vec![
        Map::default(),
        m.glass(),
        m.choir(),
        m.strings(),
        m.mallet(),
        m.pluck(),
        m.bass(),
        m.kit(),
        m.beat(),
    ];
    Made {
        sounds: m.sounds,
        maps,
    }
});

/// The maps, made ready: once, and shared by every sampler there is.
static READY: LazyLock<Vec<Built>> =
    LazyLock::new(|| MADE_ALL.maps.iter().map(made_ready).collect());

/// Make them now, where there is time to, and say how each is played.
pub(super) fn ready() -> &'static [Built] {
    &READY
}

/// The sound `n` in the list of those made.
pub fn sound(n: usize) -> Option<Arc<Owned>> {
    MADE_ALL.sounds.get(n).map(|s| s.1.clone())
}

/// What it is called.
pub fn name(n: usize) -> Option<&'static str> {
    MADE_ALL.sounds.get(n).map(|s| s.0.as_str())
}

/// What is known of the sound that a zone calls `sound`.
pub fn info(sound: u16) -> Option<Info> {
    let n = usize::from(sound.checked_sub(MADE)?);
    let (name, sound) = MADE_ALL.sounds.get(n)?;
    Some(Info {
        name: name.clone(),
        rate: sound.rate as u32,
        frames: sound.channels.first().map_or(0, Vec::len) as u64,
    })
}

/// The keys and the zones of one of [`NAMES`].
pub fn map(which: usize) -> Option<&'static Map> {
    MADE_ALL.maps.get(which)
}

#[derive(Default)]
struct Making {
    sounds: Vec<(String, Arc<Owned>)>,
    seed: u32,
    fft: Option<Fft>,
}

fn hz(key: f64) -> f64 {
    440.0 * ((key - 69.0) / 12.0).exp2()
}

/// Turn everything up or down so that its loudest sample is `peak`.
fn to_peak(channels: &mut [Vec<f32>], peak: f32) {
    let top = channels
        .iter()
        .flatten()
        .fold(0.0f32, |a, x| a.max(x.abs()));
    if top > 0.0 {
        channels.iter_mut().flatten().for_each(|x| *x *= peak / top);
    }
}

/// As loud on the whole as noise of `rms`.
fn to_loudness(channels: &mut [Vec<f32>], rms: f32) {
    let n: usize = channels.iter().map(Vec::len).sum();
    let power = channels.iter().flatten().map(|x| x * x).sum::<f32>() / n.max(1) as f32;
    if power > 0.0 {
        let gain = rms / power.sqrt();
        channels.iter_mut().flatten().for_each(|x| *x *= gain);
    }
}

/// Partials that ring and die: each `(Hz, level, seconds to fall by 60 dB)`.
fn struck(partials: &[(f64, f64, f64)], seconds: f64) -> Vec<f32> {
    let mut out = vec![0.0f64; (RATE * seconds) as usize];
    for (k, &(hz, level, dies)) in partials.iter().enumerate() {
        if hz > RATE * 0.45 {
            continue;
        }
        // A turn and a shrinking at each sample, begun somewhere of its own.
        let (w, r) = (TAU * hz / RATE, (-6.907_755 / (dies * RATE)).exp());
        let (turn_s, turn_c) = (w.sin() * r, w.cos() * r);
        let phase = k as f64 * 2.4;
        let (mut s, mut c) = (phase.sin() * level, phase.cos() * level);
        let long = ((dies * 1.6 * RATE) as usize).min(out.len());
        for x in &mut out[..long] {
            *x += s;
            (s, c) = (s * turn_c + c * turn_s, c * turn_c - s * turn_s);
        }
    }
    let n = out.len();
    let ease = |i: usize| {
        let begin = (i as f64 / 24.0).min(1.0);
        begin * ((n - i) as f64 / 960.0).min(1.0)
    };
    out.iter()
        .enumerate()
        .map(|(i, x)| (x * ease(i)) as f32)
        .collect()
}

/// The zones over `roots`, each from half way down to the last to half way up
/// to the next.
fn spread(roots: &[u8]) -> Vec<(u8, u8, u8)> {
    let each = |n: usize| {
        let low = match n {
            0 => 0,
            n => (u16::from(roots[n - 1]) + u16::from(roots[n])).div_ceil(2) as u8,
        };
        let high = match roots.get(n + 1) {
            Some(next) => (u16::from(roots[n]) + u16::from(*next)).div_ceil(2) as u8 - 1,
            None => 127,
        };
        (roots[n], low, high)
    };
    (0..roots.len()).map(each).collect()
}

impl Making {
    fn chance(&mut self) -> f64 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        f64::from(self.seed >> 8) / f64::from(1u32 << 24)
    }

    fn keep(&mut self, name: String, channels: Vec<Vec<f32>>) -> u16 {
        let owned = Owned {
            channels,
            rate: RATE as f32,
        };
        self.sounds.push((name, Arc::new(owned)));
        MADE + self.sounds.len() as u16 - 1
    }

    /// A pad: partials `(times the note, level, cents wide)`, each a small
    /// crowd of steady tones that all fit the loop, set off anyhow, and
    /// differently on either side.
    fn pad(&mut self, root: f64, partials: &[(f64, f64, f64)], loud: f32) -> Vec<Vec<f32>> {
        const N: usize = 1 << 16;
        let half = N / 2;
        let mut level = vec![0.0f64; half];
        for &(times, amount, cents) in partials {
            let middle = hz(root) * times / RATE * N as f64;
            let wide = (middle * ((cents / 1200.0).exp2() - 1.0)).max(0.35);
            let reach = (4.0 * wide).ceil();
            let from = (middle - reach).max(1.0) as usize;
            let to = ((middle + reach) as usize).min(half * 9 / 10);
            for (bin, l) in level.iter_mut().enumerate().take(to + 1).skip(from) {
                let off = (bin as f64 - middle) / wide;
                *l += amount * (-0.5 * off * off).exp() / wide.sqrt();
            }
        }
        // Left as the real part and right as the other.
        let (mut re, mut im) = (vec![0.0f32; N], vec![0.0f32; N]);
        for (bin, level) in level.iter().enumerate().skip(1).filter(|(_, l)| **l > 1e-7) {
            let side = |turn: f64| (level * (TAU * turn).cos(), level * (TAU * turn).sin());
            let (l, r) = (side(self.chance()), side(self.chance()));
            re[bin] = (l.0 - r.1) as f32;
            im[bin] = (l.1 + r.0) as f32;
            re[N - bin] = (l.0 + r.1) as f32;
            im[N - bin] = (r.0 - l.1) as f32;
        }
        self.fft
            .get_or_insert_with(|| Fft::new(N))
            .forward(&mut re, &mut im);
        let mut both = vec![re, im];
        to_loudness(&mut both, loud);
        both
    }

    /// Pads on `roots`, going round for ever.
    fn pads(
        &mut self,
        name: &str,
        roots: &[u8],
        partials: impl Fn(f64) -> Vec<(f64, f64, f64)>,
    ) -> Map {
        let mut map = Map {
            shown: Shown::Zones,
            ..Map::default()
        };
        for (root, low, high) in spread(roots) {
            let all = partials(hz(root.into()));
            let both = self.pad(root.into(), &all, 0.11);
            let sound = self.keep(format!("{name} {root}"), both);
            map.add(Zone {
                sound,
                root,
                low,
                high,
                looped: Looped::Forward,
                ..Zone::default()
            });
        }
        map
    }

    fn glass(&mut self) -> Map {
        // A bowl's partials, a little blurred.
        const BOWL: [(f64, f64, f64); 8] = [
            (1.0, 1.0, 6.0),
            (2.0, 0.35, 5.0),
            (2.71, 0.28, 4.0),
            (4.0, 0.12, 5.0),
            (5.2, 0.16, 4.0),
            (8.44, 0.07, 4.0),
            (12.2, 0.035, 5.0),
            (16.6, 0.02, 6.0),
        ];
        self.pads("Glass", &[36, 48, 60, 72, 84, 96], |hz| {
            let dim = |x: f64| (-(x * hz) / 9_000.0).exp();
            BOWL.map(|(x, l, w)| (x, l * dim(x), w)).to_vec()
        })
    }

    fn choir(&mut self) -> Map {
        // An "ah", which stays where it is whatever is sung: so there are more
        // of these than of anything else.
        const AH: [(f64, f64, f64); 5] = [
            (720.0, 130.0, 1.0),
            (1_150.0, 150.0, 0.6),
            (2_750.0, 260.0, 0.22),
            (3_400.0, 300.0, 0.16),
            (4_600.0, 600.0, 0.05),
        ];
        self.pads("Choir", &[42, 49, 56, 63, 70, 77, 84], |hz| {
            let mouth = |f: f64| -> f64 {
                let each = AH.iter().map(|(at, wide, l)| {
                    let off = (f - at) / wide;
                    l / (1.0 + off * off)
                });
                0.03 + each.sum::<f64>()
            };
            (1..=60)
                .map(f64::from)
                .take_while(|k| k * hz < 9_000.0)
                .map(|k| (k, mouth(k * hz) / k.powf(0.7), 22.0))
                .collect()
        })
    }

    fn strings(&mut self) -> Map {
        self.pads("Strings", &[36, 46, 56, 66, 76, 88], |hz| {
            let body = |f: f64| 1.0 + 0.8 * (-((f - 450.0) / 260.0).powi(2)).exp();
            (1..=90)
                .map(f64::from)
                .take_while(|k| k * hz < 14_000.0)
                .map(|k| {
                    let f = k * hz;
                    let level = body(f) / k / (1.0 + (f / 5_500.0).powi(2));
                    (k, level, 14.0)
                })
                .collect()
        })
    }

    fn mallet(&mut self) -> Map {
        let mut map = Map {
            shown: Shown::Zones,
            ..Map::default()
        };
        for (root, low, high) in spread(&[36, 48, 60, 72, 84]) {
            let f = hz(root.into());
            for hard in [false, true] {
                // A bar cut to ring at two octaves and three and a third; the
                // harder it is struck, the more of the upper two and of the
                // stick.
                let top = if hard { 1.0 } else { 0.35 };
                let long = 2.2 * (220.0 / f).powf(0.45);
                let all = [
                    (f, 1.0, long),
                    (f * 3.93, 0.32 * top, long * 0.35),
                    (f * 9.24, 0.16 * top, long * 0.14),
                    (f * 1.003, 0.25, long * 0.8),
                    (1_730.0, 0.06 * top, 0.03),
                    (2_910.0, 0.05 * top, 0.02),
                ];
                let mut bar = vec![struck(&all, (long * 1.4).min(2.3))];
                to_peak(&mut bar, if hard { 0.5 } else { 0.42 });
                let how = if hard { "hard" } else { "soft" };
                let sound = self.keep(format!("Mallet {root} {how}"), bar);
                let zone = match hard {
                    true => (70, 127, [30, 0]),
                    false => (0, 100, [0, 30]),
                };
                map.add(Zone {
                    sound,
                    root,
                    low,
                    high,
                    soft: zone.0,
                    hard: zone.1,
                    vel_fade: zone.2,
                    whole: false,
                    ..Zone::default()
                });
            }
        }
        map
    }

    fn pluck(&mut self) -> Map {
        let mut map = Map {
            shown: Shown::Zones,
            ..Map::default()
        };
        for (root, low, high) in spread(&[36, 46, 56, 66, 76, 86]) {
            let f = hz(root.into());
            for take in 0..2u8 {
                // Picked at a fifth and a seventh of the string, in turn.
                let at = [0.19, 0.145][usize::from(take)];
                let long = 3.2 * (110.0 / f).powf(0.4);
                let all: Vec<_> = (1..=48)
                    .map(f64::from)
                    .map(|k| {
                        let stiff = (1.0 + 0.000_12 * k * k).sqrt();
                        let level = (std::f64::consts::PI * k * at).sin().abs() / k;
                        (
                            f * k * stiff,
                            level,
                            long / (1.0 + 0.11 * k + 0.006 * k * k),
                        )
                    })
                    .collect();
                let mut string = vec![struck(&all, (long * 1.2).min(2.3))];
                to_peak(&mut string, 0.5);
                let sound = self.keep(
                    format!("Pluck {root} {}", ["a", "b"][usize::from(take)]),
                    string,
                );
                map.add(Zone {
                    sound,
                    root,
                    low,
                    high,
                    turn: [take + 1, 2],
                    ..Zone::default()
                });
            }
        }
        map
    }

    fn bass(&mut self) -> Map {
        // A wave of a whole number of samples: the loop is one of them.
        let long = 734usize;
        let turns = RATE / long as f64;
        let mut out = vec![0.0f64; long * 40];
        for k in 1..=24 {
            let k = f64::from(k);
            let rest = 0.9 / k.powf(2.2);
            let begin = 1.0 / k.powf(1.1);
            for (i, x) in out.iter_mut().enumerate() {
                let t = i as f64 / RATE;
                let dies = (-t * (3.0 + 2.0 * k)).exp() * (1.0 - t / 0.56).max(0.0);
                *x += (rest + (begin - rest) * dies) * (TAU * turns * k * t).sin();
            }
        }
        let mut wave = vec![out.iter().map(|x| *x as f32).collect::<Vec<_>>()];
        to_peak(&mut wave, 0.42);
        let end = wave[0].len() as u64;
        let sound = self.keep("Round Bass".into(), wave);
        let mut map = Map::default();
        map.add(Zone {
            sound,
            root: 36,
            tune: (1200.0 * (hz(36.0) / turns).log2()) as f32,
            looped: Looped::Forward,
            loop_start: end - long as u64,
            loop_end: end,
            ..Zone::default()
        });
        map
    }

    /// One hit of the drum machine's.
    fn drum(slot: Slot, kit: f32, seconds: f32, peak: f32) -> Vec<f32> {
        let mut hit = Glimpse::new(&[(drum::KIT, kit)], slot, RATE as f32, seconds);
        while !hit.go_on(4_800) {}
        let mut one = vec![hit.heard().to_vec()];
        let n = one[0].len();
        for (i, x) in one[0].iter_mut().rev().enumerate().take(n.min(960)) {
            *x *= i as f32 / 960.0;
        }
        to_peak(&mut one, peak);
        one.remove(0)
    }

    const KIT: [(u8, Slot, f32, f32, f32); 14] = [
        (36, Slot::Kick, 0.6, 0.6, 0.0),
        (37, Slot::Rim, 0.3, 0.3, 0.15),
        (38, Slot::Snare, 0.5, 0.5, 0.0),
        (39, Slot::Clap, 0.5, 0.38, -0.1),
        (40, Slot::Snare2, 0.5, 0.48, 0.0),
        (41, Slot::LowTom, 0.8, 0.48, -0.4),
        (42, Slot::ClosedHat, 0.15, 0.2, 0.25),
        (43, Slot::MidTom, 0.7, 0.46, -0.1),
        (45, Slot::HighTom, 0.6, 0.44, 0.2),
        (46, Slot::OpenHat, 0.7, 0.22, 0.25),
        (49, Slot::Crash, 1.6, 0.3, -0.35),
        (51, Slot::Ride, 1.4, 0.22, 0.4),
        (56, Slot::Bells, 0.4, 0.26, 0.3),
        (70, Slot::Shakers, 0.2, 0.18, -0.3),
    ];

    fn kit(&mut self) -> Map {
        let mut map = Map {
            shown: Shown::Pads,
            groups: vec![
                Group {
                    name: "drums".into(),
                    ..Group::default()
                },
                Group {
                    name: "hats".into(),
                    choke: 1,
                    choked_by: 1,
                    ..Group::default()
                },
            ],
            ..Map::default()
        };
        for (key, slot, seconds, peak, pan) in Self::KIT {
            let sound = self.keep(
                slot.info().name.into(),
                vec![Self::drum(slot, 0.0, seconds, peak)],
            );
            map.add(Zone {
                sound,
                group: u8::from(matches!(slot, Slot::ClosedHat | Slot::OpenHat)),
                root: key,
                low: key,
                high: key,
                follow: 0.0,
                pan,
                whole: true,
                ..Zone::default()
            });
        }
        map
    }

    /// Two bars at 100 beats a minute, bounced and cut into eighths.
    fn beat(&mut self) -> Map {
        let eighth = (RATE * 60.0 / 100.0 / 2.0) as usize;
        let mut both = vec![vec![0.0f32; eighth * 16]; 2];
        let kit = self.sounds.len() - Self::KIT.len();
        // Sixteenths, a little late on every second one.
        const TUNE: [(usize, &str); 7] = [
            (0, "x.....x...x.....x..x..x...x....."),
            (2, "....x.......x.......x.......x..x"),
            (3, "............................x..."),
            (4, ".......x.........x.........x...."),
            (6, "x.xxx.x.x.xxx.xxx.xxx.x.x.xxx.x."),
            (9, "..............x...............x."),
            (13, ".x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x"),
        ];
        for (drum, line) in TUNE {
            let (_, _, _, _, pan) = Self::KIT[drum];
            let hit = self.sounds[kit + drum].1.clone();
            for (n, _) in line.bytes().enumerate().filter(|(_, b)| *b == b'x') {
                let late = if n % 2 == 1 { eighth / 9 } else { 0 };
                let at = n * eighth / 2 + late;
                let loud = [1.0, 0.55, 0.8, 0.5][n % 4];
                for (c, out) in both.iter_mut().enumerate() {
                    let side = [1.0 - pan.max(0.0), 1.0 + pan.min(0.0)][c];
                    let long = out.len();
                    for (i, x) in hit.channels[0].iter().enumerate() {
                        // Round again, as a loop that is played is.
                        out[(at + i) % long] += x * loud * side;
                    }
                }
            }
        }
        to_peak(&mut both, 0.7);
        let sound = self.keep("Beat".into(), both);
        let mut map = Map {
            shown: Shown::Slices,
            groups: vec![Group {
                name: "slices".into(),
                choke: 1,
                choked_by: 1,
                shape: Some(Shape::default()),
                ..Group::default()
            }],
            ..Map::default()
        };
        for n in 0..16u8 {
            map.add(Zone {
                sound,
                root: 36 + n,
                low: 36 + n,
                high: 36 + n,
                follow: 0.0,
                start: (usize::from(n) * eighth) as u64,
                end: ((usize::from(n) + 1) * eighth) as u64,
                whole: true,
                ..Zone::default()
            });
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::Recording;

    #[test]
    fn every_name_has_a_map_and_every_map_its_sounds() {
        assert_eq!(MADE_ALL.maps.len(), NAMES.len());
        let bytes: usize = MADE_ALL
            .sounds
            .iter()
            .map(|(_, s)| s.channels.iter().map(|c| c.len() * 4).sum::<usize>())
            .sum();
        assert!(bytes < 23_000_000, "{bytes} bytes");
        for (n, map) in MADE_ALL.maps.iter().enumerate().skip(1) {
            assert_eq!(ready()[n].zones.len(), map.zones.len(), "{}", NAMES[n]);
            for z in &map.zones {
                let s = sound((z.sound - MADE).into()).unwrap();
                assert!(s.frames() > 1_000);
                assert!(s
                    .channels
                    .iter()
                    .flatten()
                    .all(|x| x.is_finite() && x.abs() < 1.0));
            }
            let covers = |key: u8| map.zones.iter().any(|z| z.at(key, 90) > 0.0);
            assert!(covers(36) && covers(38), "{}", NAMES[n]);
        }
    }

    #[test]
    fn a_pad_goes_round_with_no_seam() {
        for z in &map(1).unwrap().zones {
            let s = sound((z.sound - MADE).into()).unwrap();
            for c in &s.channels {
                let n = c.len();
                // The step over the end is like any other step.
                let step = |i: usize| (c[(i + 1) % n] - c[i % n]).abs();
                let most = (0..n - 1).map(step).fold(0.0, f32::max);
                assert!(step(n - 1) <= most);
            }
        }
    }
}
