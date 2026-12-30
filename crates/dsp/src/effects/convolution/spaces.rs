//! **The places it comes with**, worked out rather than recorded: nobody stood
//! in any of these with a microphone.
//!
//! How each kind of them is made is in [`makers`](super::makers).
//! All are made at 48 kHz when they are first asked for, off the audio thread,
//! and are the same every time.

use super::super::common::ease;
use super::alike;
use super::makers::*;
use super::shape::{close, Dice, Sound, Times};
use super::speakers::{self, Speaker};

/// What they are made at.
pub const RATE: f32 = 48_000.0;

/// The longest response there can be, in seconds.
pub const LONGEST: f32 = 10.0;

/// One of them.
pub struct Space {
    /// The value of the parameter that picks it. For ever.
    pub number: u32,
    pub name: &'static str,
    /// What it is, for whoever is choosing.
    pub about: &'static str,
    make: Make,
}

/// The headings they are under, and the number each begins with. There is room
/// for more under every one.
pub const FAMILIES: [(u32, &str); 9] = [
    (0, "Rooms"),
    (20, "Halls"),
    (40, "Churches"),
    (60, "Plates and Springs"),
    (80, "Odd Places"),
    (100, "Outdoors"),
    (120, "Unreal"),
    (140, "Speakers"),
    (OWN, "Your Own"),
];

/// What plays the file it is given.
pub const OWN: u32 = 200;

enum Make {
    Room(Room),
    Plate {
        times: Times,
        /// Seconds the middle of the keyboard takes to cross it.
        across: f32,
    },
    Spring {
        seconds: f32,
        /// How long once there and back takes in each, in milliseconds.
        turns: [f32; 3],
        /// Where nothing gets through it any more, in Hz.
        top: f32,
    },
    Trees,
    Slaps(&'static [(f32, f32, f32)]),
    /// Noise under a curve.
    Shape {
        times: Times,
        curve: fn(f32) -> f32,
        seconds: f32,
    },
    /// Noise with only the notes of the keyboard left in it.
    Strings,
    /// The higher, the later and the longer.
    Glass,
    Speaker(&'static Speaker),
}

/// A decay of so many seconds at 1 kHz, which is `low` times that at the bottom
/// and `high` times that at the top.
pub(super) fn times(middle: f32, low: f32, high: f32) -> Times {
    std::array::from_fn(|b| {
        let octaves = b as f32 - 4.0;
        let by = if octaves < 0.0 { low } else { high };
        middle * alike::powf(by, alike::powf(octaves.abs() / 4.0, 1.25))
    })
}

/// Every one, in the order it is listed.
pub fn all() -> &'static [Space] {
    static ALL: std::sync::LazyLock<Vec<Space>> = std::sync::LazyLock::new(list);
    &ALL
}

/// The one a parameter at `value` picks: it, or the nearest below. None for the
/// file of one's own.
pub fn at(value: f32) -> Option<&'static Space> {
    let number = value.max(0.0) as u32;
    let below = |s: &&Space| s.number <= number;
    (number < OWN).then(|| all().iter().rfind(below).unwrap_or(&all()[0]))
}

/// The one called `name`.
pub fn called(name: &str) -> Option<&'static Space> {
    all().iter().find(|s| s.name == name)
}

fn list() -> Vec<Space> {
    let space = |number, name, about, make| Space {
        number,
        name,
        about,
        make,
    };
    let room = |size, times, from, ears, rough| {
        Make::Room(Room {
            size,
            times,
            from,
            ears,
            rough,
            open: false,
        })
    };
    let mut all = vec![
        space(
            0,
            "Small Room",
            "A modelled room, 3 by 4 metres, with a carpet and a sofa",
            room(
                [3.4, 4.3, 2.5],
                times(0.32, 1.7, 0.6),
                [0.6, 1.0, 1.2],
                [0.4, 3.0, 1.3],
                0.6,
            ),
        ),
        space(
            1,
            "Wooden Room",
            "A modelled room, 5 by 7 metres, all boards",
            room(
                [5.0, 7.0, 2.9],
                times(0.55, 0.8, 0.65),
                [0.8, 1.6, 1.2],
                [0.5, 4.6, 1.5],
                0.4,
            ),
        ),
        space(
            2,
            "Live Room",
            "A modelled recording room, 8 by 11 metres, made to be even",
            room(
                [8.0, 11.0, 4.5],
                times(0.75, 1.15, 0.6),
                [1.0, 3.0, 1.3],
                [0.7, 7.0, 2.2],
                0.7,
            ),
        ),
        space(
            3,
            "Drum Room",
            "A modelled stone room, 6 by 7 metres, hard and bright",
            room(
                [5.6, 6.8, 3.4],
                times(1.0, 1.1, 0.75),
                [0.6, 1.8, 0.8],
                [1.4, 5.4, 2.0],
                0.35,
            ),
        ),
        space(
            4,
            "Echo Chamber",
            "A modelled plastered cellar, 4 by 6 metres, with a loudspeaker in it",
            room(
                [4.1, 6.3, 2.9],
                times(1.9, 1.2, 0.5),
                [1.0, 0.8, 0.6],
                [1.2, 5.2, 2.0],
                0.3,
            ),
        ),
        space(
            5,
            "Vocal Booth",
            "A modelled booth, 2 metres each way, nearly dead",
            room(
                [1.9, 2.3, 2.3],
                times(0.14, 2.2, 0.6),
                [0.3, 0.6, 1.5],
                [0.25, 1.5, 1.5],
                0.8,
            ),
        ),
        space(
            20,
            "Small Hall",
            "A modelled hall for chamber music, 12 by 20 metres",
            room(
                [12.0, 20.0, 8.0],
                times(1.3, 1.15, 0.45),
                [1.5, 3.0, 1.4],
                [0.8, 10.0, 2.4],
                0.5,
            ),
        ),
        space(
            21,
            "Medium Hall",
            "A modelled hall, 18 by 32 metres",
            room(
                [18.0, 32.0, 12.0],
                times(1.8, 1.2, 0.4),
                [2.5, 4.5, 1.5],
                [1.0, 14.0, 3.4],
                0.5,
            ),
        ),
        space(
            22,
            "Large Hall",
            "A modelled concert hall, 24 by 46 metres, full of people",
            room(
                [24.0, 46.0, 18.0],
                times(2.4, 1.25, 0.33),
                [4.0, 6.0, 1.6],
                [1.5, 20.0, 5.0],
                0.55,
            ),
        ),
        space(
            23,
            "Theatre",
            "A modelled theatre, wide and dry",
            room(
                [26.0, 24.0, 13.0],
                times(1.05, 1.3, 0.45),
                [3.0, 3.5, 1.6],
                [1.2, 14.0, 2.6],
                0.75,
            ),
        ),
        space(
            24,
            "Bright Hall",
            "A modelled hall with bare walls, 16 by 30 metres",
            room(
                [16.0, 30.0, 11.0],
                times(2.1, 0.8, 0.62),
                [2.5, 4.0, 1.5],
                [1.2, 12.0, 3.0],
                0.35,
            ),
        ),
        space(
            40,
            "Chapel",
            "A modelled stone chapel, 8 by 17 metres",
            room(
                [8.0, 17.0, 9.0],
                times(2.4, 1.1, 0.42),
                [1.2, 3.0, 1.5],
                [0.7, 9.0, 2.2],
                0.4,
            ),
        ),
        space(
            41,
            "Church",
            "A modelled church, 14 by 36 metres",
            room(
                [14.0, 36.0, 15.0],
                times(3.6, 1.15, 0.3),
                [2.0, 6.0, 1.6],
                [1.0, 17.0, 3.5],
                0.5,
            ),
        ),
        space(
            42,
            "Cathedral",
            "A modelled cathedral, 28 by 110 metres and 30 high",
            room(
                [28.0, 110.0, 30.0],
                times(6.8, 1.2, 0.2),
                [4.0, 22.0, 1.8],
                [1.5, 44.0, 4.0],
                0.6,
            ),
        ),
        space(
            43,
            "Crypt",
            "A modelled vault under a church, 9 by 18 metres and low",
            room(
                [9.0, 18.0, 3.1],
                times(2.8, 1.3, 0.35),
                [1.2, 4.0, 1.3],
                [0.8, 11.0, 1.7],
                0.45,
            ),
        ),
        space(
            60,
            "Bright Plate",
            "A modelled sheet of steel, let ring",
            Make::Plate {
                times: times(2.6, 1.5, 0.5),
                across: 0.005,
            },
        ),
        space(
            61,
            "Dark Plate",
            "A modelled sheet of steel, longer at the bottom",
            Make::Plate {
                times: times(3.6, 1.6, 0.22),
                across: 0.007,
            },
        ),
        space(
            62,
            "Short Plate",
            "A modelled sheet of steel with the damper close to it",
            Make::Plate {
                times: times(1.1, 1.6, 0.6),
                across: 0.005,
            },
        ),
        space(
            63,
            "Gold Foil",
            "A modelled sheet of foil: small, dense and smooth",
            Make::Plate {
                times: times(1.7, 1.0, 0.75),
                across: 0.0015,
            },
        ),
        space(
            64,
            "Spring Tank",
            "Three modelled springs, as in an amplifier",
            Make::Spring {
                seconds: 2.6,
                turns: [66.0, 74.0, 82.0],
                top: 4_300.0,
            },
        ),
        space(
            65,
            "Short Spring",
            "Three modelled springs, short and quick",
            Make::Spring {
                seconds: 1.4,
                turns: [41.0, 47.0, 58.0],
                top: 5_600.0,
            },
        ),
        space(
            80,
            "Tiled Bathroom",
            "A modelled bathroom, 2 by 3 metres, tiled all over",
            room(
                [2.1, 2.9, 2.5],
                times(0.95, 0.75, 0.75),
                [0.35, 0.7, 1.4],
                [0.3, 2.0, 1.5],
                0.15,
            ),
        ),
        space(
            81,
            "Stairwell",
            "A modelled stairwell, 3 by 6 metres and 17 up",
            room(
                [3.2, 6.2, 17.0],
                times(2.3, 1.0, 0.5),
                [0.5, 1.4, 1.5],
                [0.6, 4.0, 5.5],
                0.3,
            ),
        ),
        space(
            82,
            "Tunnel",
            "A modelled road tunnel, 7 metres wide and very long",
            room(
                [7.0, 160.0, 5.2],
                times(3.4, 1.3, 0.25),
                [1.0, 60.0, 1.5],
                [0.8, 84.0, 1.7],
                0.25,
            ),
        ),
        space(
            83,
            "Car",
            "A modelled car with the windows up",
            room(
                [1.4, 2.3, 1.15],
                times(0.085, 2.6, 0.7),
                [0.5, 0.35, 0.5],
                [0.2, 1.1, 0.9],
                0.7,
            ),
        ),
        space(
            84,
            "Water Tank",
            "A modelled steel tank, 3 metres across and 6 high",
            room(
                [3.0, 3.1, 6.0],
                times(5.2, 1.3, 0.3),
                [0.3, 0.8, 0.6],
                [0.4, 2.3, 4.6],
                0.2,
            ),
        ),
        space(
            85,
            "Wardrobe",
            "A modelled wardrobe with coats in it",
            room(
                [0.62, 1.5, 1.9],
                times(0.07, 3.0, 0.5),
                [0.1, 0.3, 1.5],
                [0.09, 1.1, 1.4],
                0.8,
            ),
        ),
        space(
            100,
            "Forest",
            "Modelled tree trunks, and nothing else to come back from",
            Make::Trees,
        ),
        space(
            101,
            "Canyon",
            "Four modelled rock faces, the nearest 60 metres off",
            Make::Slaps(&[
                (0.35, 1.0, 0.03),
                (0.62, 0.62, 0.05),
                (0.98, 0.4, 0.08),
                (1.55, 0.2, 0.14),
            ]),
        ),
        space(
            102,
            "Slapback",
            "One modelled wall, 20 metres off",
            Make::Slaps(&[(0.118, 1.0, 0.012), (0.236, 0.18, 0.03)]),
        ),
        space(
            103,
            "Courtyard",
            "A modelled yard, 14 by 22 metres, open to the sky",
            Make::Room(Room {
                size: [14.0, 22.0, 9.0],
                times: times(1.5, 0.9, 0.4),
                from: [1.0, 5.0, 1.5],
                ears: [0.6, 12.0, 1.7],
                rough: 0.3,
                open: true,
            }),
        ),
        space(
            120,
            "Gated",
            "Noise that stops: a quarter of a second, and no more",
            Make::Shape {
                times: times(1.6, 1.0, 0.7),
                curve: gate,
                seconds: 0.30,
            },
        ),
        space(
            121,
            "Big Gate",
            "Noise that swells a little before it stops",
            Make::Shape {
                times: times(4.0, 1.0, 0.6),
                curve: big_gate,
                seconds: 0.55,
            },
        ),
        space(
            122,
            "Reverse",
            "Noise that grows for half a second",
            Make::Shape {
                times: times(20.0, 1.0, 0.5),
                curve: rise_short,
                seconds: 0.55,
            },
        ),
        space(
            123,
            "Long Reverse",
            "Noise that grows for two seconds",
            Make::Shape {
                times: times(40.0, 1.0, 0.5),
                curve: rise_long,
                seconds: 2.0,
            },
        ),
        space(
            124,
            "Cloud",
            "Noise that takes a second to come and eight to go",
            Make::Shape {
                times: times(7.5, 0.9, 0.4),
                curve: swell,
                seconds: 10.0,
            },
        ),
        space(
            125,
            "Glass",
            "The higher it is, the later it comes and the longer it stays",
            Make::Glass,
        ),
        space(
            126,
            "Open Strings",
            "Every note of a keyboard with nobody damping it",
            Make::Strings,
        ),
    ];
    all.extend(
        speakers::all()
            .iter()
            .map(|s| space(140 + s.number, s.name, s.about, Make::Speaker(s))),
    );
    all
}

fn gate(t: f32) -> f32 {
    ease((t / 0.004).min(1.0)) * ease(((0.27 - t) / 0.03).clamp(0.0, 1.0))
}

fn big_gate(t: f32) -> f32 {
    (0.45 + 0.55 * ease((t / 0.35).min(1.0))) * ease(((0.5 - t) / 0.05).clamp(0.0, 1.0))
}

fn rise_short(t: f32) -> f32 {
    alike::powf(10.0, 2.2 * (t - 0.5) / 0.5) * ease(((0.505 - t) / 0.006).clamp(0.0, 1.0))
}

fn rise_long(t: f32) -> f32 {
    alike::powf(10.0, 2.4 * (t - 1.9) / 1.9) * ease(((1.91 - t) / 0.012).clamp(0.0, 1.0))
}

fn swell(t: f32) -> f32 {
    ease((t / 1.3).min(1.0))
}

impl Space {
    /// How long each band takes to be 60 dB down; none for what is not made to
    /// die away in any.
    pub fn times(&self) -> Option<&Times> {
        match &self.make {
            Make::Room(room) => Some(&room.times),
            Make::Plate { times, .. } => Some(times),
            _ => None,
        }
    }

    pub fn is_speaker(&self) -> bool {
        matches!(self.make, Make::Speaker(_))
    }

    /// The heading it is under.
    pub fn family(&self) -> &'static str {
        let begins = |f: &&(u32, &str)| f.0 <= self.number;
        FAMILIES.iter().rfind(begins).expect("the first is at 0").1
    }

    /// Make it. Takes some hundredths of a second to a few tenths.
    pub fn make(&self) -> Sound {
        let mut dice = Dice::new(1 + self.number);
        let mut sides = match &self.make {
            Make::Room(room) => make_room(room, &mut dice),
            Make::Plate { times, across } => plate(times, *across, &mut dice),
            Make::Spring {
                seconds,
                turns,
                top,
            } => spring(*seconds, *turns, *top, &mut dice),
            Make::Trees => trees(&mut dice),
            Make::Slaps(slaps) => slaps_of(slaps, &mut dice),
            Make::Shape {
                times,
                curve,
                seconds,
            } => {
                let mut sides = noise(samples(*seconds), 90.0, &mut dice);
                for side in &mut sides {
                    for (k, x) in side.iter_mut().enumerate() {
                        *x *= curve(k as f32 / RATE);
                    }
                }
                die_away(&mut sides, times);
                sides
            }
            Make::Strings => strings(&mut dice),
            Make::Glass => glass(&mut dice),
            Make::Speaker(speaker) => vec![speaker.click()],
        };
        if !self.is_speaker() {
            for side in &mut sides {
                close(side, 480);
            }
        }
        Sound { sides, rate: RATE }
    }
}
