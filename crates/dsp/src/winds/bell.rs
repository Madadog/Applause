//! **What the sound goes through on its way out**: the parts of it that are
//! louder whatever the note, a mute or a hand in the bell, and a membrane that
//! buzzes along.
//!
//! An oboe is told from an English horn by where it is loud, and that stays
//! where it is while the notes go up and down (Meyer 2009 has it for every
//! instrument of the orchestra). Some of that comes of the tube
//! ([`tube`](super::tube)); the rest is three hills here.
//!
//! A mute is a filter, and what kind is known: a straight one takes the lows
//! away and rings about 2 kHz, a cup is a band about 900 Hz, a Harmon hardly
//! lets anything out but what its own small hole sings, a bucket takes the edge
//! off (Ancell 1960; Backus 1976). The hand over a plunger or over a Harmon's
//! stem goes between shut and open, which is what *wah* is.

use super::air::{bent, Two};

/// A hill: about where, how narrow, and how much louder in dB.
pub type Hill = (f32, f32, f32);

/// What can be put into a bell.
pub struct Mute {
    pub name: &'static str,
    /// Hz: nothing below, and nothing above. 0 is no such thing.
    over: f32,
    under: f32,
    hills: [Hill; 2],
    db: f32,
    /// A hand goes over it, and it can be shut and open.
    pub hand: bool,
}

const FLAT: Hill = (1000.0, 1.0, 0.0);

/// **Permanent order.**
pub const MUTES: [Mute; 11] = [
    Mute {
        name: "None",
        over: 0.0,
        under: 0.0,
        hills: [FLAT, FLAT],
        db: 0.0,
        hand: false,
    },
    Mute {
        name: "Straight",
        over: 1100.0,
        under: 0.0,
        hills: [(1900.0, 1.6, 9.0), (3600.0, 1.4, 6.0)],
        db: 0.0,
        hand: false,
    },
    Mute {
        name: "Cup",
        over: 520.0,
        under: 2600.0,
        hills: [(900.0, 1.3, 8.0), (2100.0, 2.0, 2.0)],
        db: -2.0,
        hand: false,
    },
    Mute {
        name: "Harmon, no stem",
        over: 1200.0,
        under: 6500.0,
        hills: [(1700.0, 3.5, 13.0), (3300.0, 3.0, 9.0)],
        db: -4.0,
        hand: false,
    },
    Mute {
        name: "Harmon, stem and hand",
        over: 700.0,
        under: 5500.0,
        hills: [(1300.0, 3.0, 12.0), (2900.0, 3.0, 8.0)],
        db: -3.0,
        hand: true,
    },
    Mute {
        name: "Bucket",
        over: 0.0,
        under: 1300.0,
        hills: [(450.0, 0.9, 3.0), FLAT],
        db: -1.0,
        hand: false,
    },
    Mute {
        name: "Plunger",
        over: 0.0,
        under: 9000.0,
        hills: [(1500.0, 1.6, 8.0), FLAT],
        db: 0.0,
        hand: true,
    },
    Mute {
        name: "Hat",
        over: 0.0,
        under: 3000.0,
        hills: [(700.0, 1.0, 2.0), FLAT],
        db: -2.0,
        hand: false,
    },
    Mute {
        name: "Hand, stopped",
        over: 900.0,
        under: 0.0,
        hills: [(3000.0, 1.5, 12.0), (1250.0, 2.5, 4.0)],
        db: 0.0,
        hand: false,
    },
    Mute {
        name: "Practice",
        over: 900.0,
        under: 4500.0,
        hills: [(1300.0, 3.0, 8.0), FLAT],
        db: -10.0,
        hand: false,
    },
    Mute {
        name: "Solotone",
        over: 800.0,
        under: 4000.0,
        hills: [(1100.0, 4.0, 11.0), (2200.0, 4.0, 8.0)],
        db: -4.0,
        hand: false,
    },
];

/// Which of them is a hand in a horn, a plunger, and a Harmon with its stem out
/// and in.
pub const STOPPED: usize = 8;
pub const PLUNGER: usize = 6;
pub const HARMON: usize = 3;
pub const STEM: usize = 4;

/// How it all stands.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub hills: [Hill; 3],
    /// dB more of what is over 2 kHz.
    pub tone: f32,
    /// How much a membrane over a hole buzzes, from 0 to 1.
    pub buzz: f32,
    pub mute: usize,
    /// From 0, a hand shut over it, to 1.
    pub hand: f32,
}

/// See the [module](self).
#[derive(Clone, Debug)]
pub struct Bell {
    rate: f32,
    is: Option<Shape>,
    hills: [Two; 3],
    on: [bool; 3],
    tone: Two,
    muted: [Two; 4],
    mutes: [bool; 4],
    gain: f32,
    to: f32,
    buzz: Two,
    /// How loud it is, for the membrane.
    loud: f32,
}

impl Bell {
    pub fn new(rate: f32) -> Self {
        Bell {
            rate,
            is: None,
            hills: [Two::OPEN; 3],
            on: [false; 3],
            tone: Two::OPEN,
            muted: [Two::OPEN; 4],
            mutes: [false; 4],
            gain: 1.0,
            to: 1.0,
            buzz: Two::OPEN,
            loud: 0.0,
        }
    }

    pub fn clear(&mut self) {
        let all = self.hills.iter_mut().chain(&mut self.muted);
        all.chain([&mut self.tone, &mut self.buzz])
            .for_each(Two::clear);
        self.loud = 0.0;
        self.gain = self.to;
    }

    /// Be like `s` from here on.
    pub fn set(&mut self, s: Shape) {
        if self.is == Some(s) {
            return;
        }
        let was = self.is.replace(s);
        let same = |f: fn(&Shape) -> f32| was.is_some_and(|w| f(&w) == f(&s));
        if was.is_none_or(|w| w.hills != s.hills) {
            for ((f, on), (hz, q, db)) in self.hills.iter_mut().zip(&mut self.on).zip(s.hills) {
                *on = db.abs() > 0.05;
                f.hill(hz, q, db, self.rate);
            }
        }
        if !same(|s| s.tone) {
            self.tone.shelf(2000.0, s.tone, self.rate);
        }
        if !same(|s| s.buzz) {
            self.buzz.high(2600.0, 0.8, self.rate);
        }
        if !same(|s| s.mute as f32) || !same(|s| s.hand) {
            self.put_in(s.mute, s.hand);
        }
    }

    fn put_in(&mut self, mute: usize, hand: f32) {
        let m = &MUTES[mute.min(MUTES.len() - 1)];
        // A hand that is shut leaves a small hole: lower, and darker.
        let open = if m.hand { hand.clamp(0.0, 1.0) } else { 1.0 };
        let down = 0.38f32.powf(1.0 - open);
        let rate = self.rate;
        let [over, one, other, under] = &mut self.muted;
        over.high((m.over * down).max(10.0), 0.7, rate);
        for (f, (hz, q, db)) in [one, other].into_iter().zip(m.hills) {
            // An open plunger is hardly there.
            let much = if mute == PLUNGER {
                1.0 - 0.75 * open
            } else {
                1.0
            };
            f.hill(hz * down, q, db * much, rate);
        }
        under.low((m.under * down * down).max(300.0), 0.7, rate);
        self.mutes = [
            m.over > 0.0,
            m.hills[0].2 != 0.0,
            m.hills[1].2 != 0.0,
            m.under > 0.0,
        ];
        self.to = crate::db2lin(m.db - if m.hand { 5.0 * (1.0 - open) } else { 0.0 });
    }

    pub fn run(&mut self, x: &mut [f32]) {
        let Some(s) = self.is else { return };
        let hills = self.hills.iter_mut().zip(self.on);
        let tone = std::iter::once((&mut self.tone, s.tone.abs() > 0.05));
        let rest = tone.chain(self.muted.iter_mut().zip(self.mutes));
        let on = |(f, on)| if on { Some(f) } else { None };
        if s.buzz > 0.0 {
            Two::chain(hills.filter_map(on), x);
            // It is slapped to and fro once a turn, whatever the turn is like.
            let slow = 1.0 - (-1.0 / (0.02 * self.rate)).exp();
            for x in x.iter_mut() {
                self.loud += slow * (x.abs() - self.loud);
                let slap = bent(12.0 * (*x / (self.loud + 1e-5) - 1.2));
                *x += 0.8 * s.buzz * self.loud * self.buzz.run(slap);
            }
            Two::chain(rest.filter_map(on), x);
        } else {
            Two::chain(hills.chain(rest).filter_map(on), x);
        }
        if self.gain != self.to || self.to != 1.0 {
            let near = 1.0 - (-1.0 / (0.004 * self.rate)).exp();
            for x in x.iter_mut() {
                self.gain += near * (self.to - self.gain);
                if (self.gain - self.to).abs() < 1e-5 {
                    self.gain = self.to;
                }
                *x *= self.gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loud(s: Shape, hz: f32) -> f32 {
        let rate = 48_000.0;
        let mut b = Bell::new(rate);
        b.set(s);
        let mut x: Vec<f32> = (0..24_000)
            .map(|k| (std::f32::consts::TAU * hz * k as f32 / rate).sin())
            .collect();
        b.run(&mut x);
        let end = &x[12_000..];
        10.0 * (2.0 * end.iter().map(|x| x * x).sum::<f32>() / end.len() as f32).log10()
    }

    const OPEN: Shape = Shape {
        hills: [FLAT; 3],
        tone: 0.0,
        buzz: 0.0,
        mute: 0,
        hand: 1.0,
    };

    #[test]
    fn with_nothing_in_it_a_bell_is_not_there() {
        for hz in [100.0, 1000.0, 8000.0] {
            assert!(loud(OPEN, hz).abs() < 0.05);
        }
    }

    #[test]
    fn a_mute_takes_the_lows_or_the_highs_and_a_hand_shuts() {
        let of = |name: &str| MUTES.iter().position(|m| m.name == name).unwrap();
        let with = |mute, hand| Shape { mute, hand, ..OPEN };
        let straight = with(of("Straight"), 1.0);
        assert!(loud(straight, 250.0) < -20.0 && loud(straight, 2000.0) > 3.0);
        let bucket = with(of("Bucket"), 1.0);
        assert!(loud(bucket, 5000.0) < -15.0 && loud(bucket, 300.0) > -2.0);
        assert_eq!(of("Plunger"), PLUNGER);
        assert_eq!(of("Hand, stopped"), STOPPED);
        let shut = loud(with(PLUNGER, 0.0), 3000.0);
        assert!(shut < loud(with(PLUNGER, 1.0), 3000.0) - 12.0, "{shut}");
    }
}
