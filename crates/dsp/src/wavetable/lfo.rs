//! **LFOs that are drawn**: points, and how the line between each two bends.
//!
//! What is drawn is kept as it was drawn ([`Drawn`]) with the rest of what the
//! synthesiser remembers, and read from a table of it ([`Curve`]) that is worked
//! out off the audio thread. Between two points the line is straight, or leans
//! towards one end by as much as is wanted, or does not move until the next
//! point (a step).
//!
//! Six waves nobody has to draw are there as well ([`Wave`]), and two that go
//! somewhere else each time round.

use crate::effects::lfo::Shape;
use crate::parts::env::bend;

/// The most points a drawing has.
pub const POINTS: usize = 64;

/// One point of a drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// How far round it is, 0 to 1.
    pub x: f32,
    /// How high, 0 to 1.
    pub y: f32,
    /// How the line from here to the next bends, −1 to 1; at 0 it is straight.
    pub bend: f32,
    /// Whether it stays here until the next.
    pub step: bool,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            bend: 0.0,
            step: false,
        }
    }
    pub const fn bent(x: f32, y: f32, bend: f32) -> Self {
        Self {
            x,
            y,
            bend,
            step: false,
        }
    }
    pub const fn stay(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            bend: 0.0,
            step: true,
        }
    }
}

/// A shape as it was drawn: its points in order, the first at 0 and the last at
/// 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub points: Vec<Point>,
}

impl Default for Drawn {
    /// Up and down again, as a thing to begin with.
    fn default() -> Self {
        Self::of(&[
            Point::new(0.0, 0.0),
            Point::new(0.5, 1.0),
            Point::new(1.0, 0.0),
        ])
    }
}

impl Drawn {
    pub fn of(points: &[Point]) -> Self {
        let mut new = Self {
            points: points.to_vec(),
        };
        new.mend();
        new
    }

    /// Put what is out of place where it can be: in order, between the ends,
    /// one at each end.
    pub fn mend(&mut self) {
        let sound = |x: f32, low: f32| {
            if x.is_finite() {
                x.clamp(low, 1.0)
            } else {
                0.0
            }
        };
        for p in &mut self.points {
            (p.x, p.y, p.bend) = (sound(p.x, 0.0), sound(p.y, 0.0), sound(p.bend, -1.0));
        }
        self.points.truncate(POINTS);
        self.points.sort_by(|a, b| a.x.total_cmp(&b.x));
        while self.points.len() < 2 {
            let x = self.points.len() as f32;
            self.points.push(Point::new(x, 0.5));
        }
        self.points[0].x = 0.0;
        let last = self.points.len() - 1;
        self.points[last].x = 1.0;
    }

    /// How high it is at `x`, 0 to 1.
    pub fn at(&self, x: f32) -> f32 {
        let after = self.points.iter().position(|p| p.x > x);
        let k = after.unwrap_or(self.points.len() - 1).max(1);
        let (a, b) = (self.points[k - 1], self.points[k]);
        if a.step && x < b.x {
            return a.y;
        }
        let long = b.x - a.x;
        let part = if long > 0.0 {
            ((x - a.x) / long).clamp(0.0, 1.0)
        } else {
            1.0
        };
        a.y + (b.y - a.y)
            * if a.bend == 0.0 {
                part
            } else {
                bend(part, a.bend)
            }
    }
}

/// How many pieces a turn of a [`Curve`] is in.
const PIECES: usize = 512;

/// A drawing, or the curve for the keys, ready to be read on the audio thread.
#[derive(Clone)]
pub struct Curve {
    /// How high it is at the beginning of each piece and at its end, which are
    /// not the same where it jumps.
    pieces: Box<[[f32; 2]; PIECES]>,
}

impl Curve {
    pub fn new(of: &Drawn) -> Self {
        let long = 1.0 / PIECES as f32;
        let mut pieces = Box::new([[0.0; 2]; PIECES]);
        for (k, p) in pieces.iter_mut().enumerate() {
            let x = k as f32 * long;
            *p = [of.at(x), of.at(x + long * 0.999)];
        }
        Self { pieces }
    }

    /// `x` from 0 to 1.
    #[inline]
    pub fn at(&self, x: f32) -> f32 {
        let x = (x * PIECES as f32).clamp(0.0, PIECES as f32 - 0.001);
        let k = x as usize;
        let [a, b] = self.pieces[k.min(PIECES - 1)];
        a + (b - a) * (x - k as f32)
    }
}

/// What an LFO goes along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wave {
    /// What was drawn for it.
    Drawn,
    #[default]
    Sine,
    Triangle,
    Rise,
    Fall,
    Square,
    /// Somewhere else each time round, and the same with the way there made
    /// smooth.
    Chance,
    Wander,
}

impl Wave {
    pub const ALL: [Self; 8] = [
        Self::Drawn,
        Self::Sine,
        Self::Triangle,
        Self::Rise,
        Self::Fall,
        Self::Square,
        Self::Chance,
        Self::Wander,
    ];
    pub const NAMES: [&'static str; 8] = [
        "Drawn", "Sine", "Triangle", "Rise", "Fall", "Square", "Chance", "Wander",
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(7)]
    }

    /// Whether where it is depends on how often it has been round.
    pub fn is_chance(self) -> bool {
        matches!(self, Self::Chance | Self::Wander)
    }

    /// Where it is, −1 to 1, after going round `turns` times and a part.
    pub fn after(self, turns: f64, drawn: &Curve) -> f32 {
        let part = (turns - turns.floor()) as f32;
        match self {
            Self::Drawn => 2.0 * drawn.at(part) - 1.0,
            Self::Sine => crate::synth::fast::sin_pi(2.0 * part - 1.0) * -1.0,
            Self::Triangle => Shape::Triangle.after(turns),
            Self::Rise => 2.0 * part - 1.0,
            Self::Fall => 1.0 - 2.0 * part,
            Self::Square => Shape::Square.after(turns),
            Self::Chance => Shape::Chance.after(turns),
            Self::Wander => {
                let (a, b) = (Shape::Chance.after(turns), Shape::Chance.after(turns + 1.0));
                a + (b - a) * part * part * (3.0 - 2.0 * part)
            }
        }
    }
}

/// Shapes to begin a drawing with, by name.
pub fn shapes() -> Vec<(&'static str, Drawn)> {
    let p = Point::new;
    let b = Point::bent;
    let s = Point::stay;
    let even = |all: &[f32], step: bool| {
        let n = all.len();
        let mut points: Vec<Point> = (0..n)
            .map(|k| Point {
                step,
                ..p(k as f32 / n as f32, all[k])
            })
            .collect();
        points.push(p(1.0, all[if step { n - 1 } else { 0 }]));
        Drawn::of(&points)
    };
    vec![
        ("Up and down", Drawn::default()),
        ("Fall", Drawn::of(&[p(0.0, 1.0), p(1.0, 0.0)])),
        ("Quick fall", Drawn::of(&[b(0.0, 1.0, 0.8), p(1.0, 0.0)])),
        ("Late rise", Drawn::of(&[b(0.0, 0.0, -0.8), p(1.0, 1.0)])),
        (
            "Pluck",
            Drawn::of(&[p(0.0, 0.0), b(0.03, 1.0, 0.7), p(1.0, 0.0)]),
        ),
        (
            "Duck",
            Drawn::of(&[b(0.0, 0.0, -0.35), p(0.55, 1.0), p(1.0, 1.0)]),
        ),
        ("Gate", Drawn::of(&[s(0.0, 1.0), s(0.5, 0.0), p(1.0, 0.0)])),
        (
            "Three and one",
            Drawn::of(&[
                b(0.0, 1.0, 0.6),
                p(0.249, 0.0),
                b(0.25, 0.7, 0.6),
                p(0.499, 0.0),
                b(0.5, 0.7, 0.6),
                p(0.749, 0.0),
                p(1.0, 0.0),
            ]),
        ),
        (
            "Eight steps",
            even(&[1.0, 0.3, 0.6, 0.15, 0.85, 0.45, 0.7, 0.0], true),
        ),
        ("Stairs", even(&[0.0, 0.25, 0.5, 0.75, 1.0], true)),
        (
            "Wobble",
            even(&[0.0, 1.0, 0.1, 0.8, 0.2, 0.65, 0.3, 0.5], false),
        ),
        (
            "Heartbeat",
            Drawn::of(&[
                p(0.0, 0.0),
                b(0.05, 1.0, 0.5),
                p(0.2, 0.0),
                p(0.25, 0.0),
                b(0.3, 0.7, 0.5),
                p(0.5, 0.0),
                p(1.0, 0.0),
            ]),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_goes_through_its_points_and_jumps_where_it_is_told_to() {
        let d = Drawn::of(&[
            Point::new(0.0, 0.2),
            Point::stay(0.25, 1.0),
            Point::bent(0.5, 0.0, 0.9),
            Point::new(1.0, 1.0),
        ]);
        let c = Curve::new(&d);
        for (x, y) in [
            (0.0, 0.2),
            (0.125, 0.6),
            (0.3, 1.0),
            (0.499, 1.0),
            (0.501, 0.02),
        ] {
            assert!((d.at(x) - y).abs() < 0.02, "{x}: {}", d.at(x));
            assert!((c.at(x) - y).abs() < 0.03, "{x}: {}", c.at(x));
        }
        assert!(d.at(0.6) > 0.6, "it is bent towards its end: {}", d.at(0.6));
        assert_eq!(d.at(1.0), 1.0);
    }

    #[test]
    fn a_broken_drawing_is_mended() {
        let mut d = Drawn {
            points: vec![
                Point::bent(f32::NAN, 7.0, -9.0),
                Point::new(-3.0, f32::INFINITY),
            ],
        };
        d.mend();
        assert_eq!((d.points[0].x, d.points[1].x), (0.0, 1.0));
        assert!((0..=100).all(|k| (0.0..=1.0).contains(&d.at(k as f32 / 100.0))));
        let mut none = Drawn { points: Vec::new() };
        none.mend();
        assert_eq!(none.at(0.3), 0.5);
        let many = vec![Point::new(0.5, 0.5); 900];
        assert_eq!(Drawn::of(&many).points.len(), POINTS);
        for (name, d) in shapes() {
            let mut same = d.clone();
            same.mend();
            assert_eq!(same, d, "{name}");
        }
    }

    #[test]
    fn every_wave_stays_between_its_ends() {
        let c = Curve::new(&Drawn::default());
        for w in Wave::ALL {
            let all: Vec<f32> = (0..4_000).map(|k| w.after(k as f64 * 0.013, &c)).collect();
            assert!(all.iter().all(|x| (-1.0..=1.0).contains(x)), "{w:?}");
            let high = all.iter().fold(-1.0f32, |m, x| m.max(*x));
            let low = all.iter().fold(1.0f32, |m, x| m.min(*x));
            assert!(high > 0.9 && low < -0.9, "{w:?}: {low} to {high}");
        }
    }
}
