//! **A string that breaks.**
//!
//! Not a way of plucking it: the string is played as it would have been, and a
//! moment later it is in two pieces. Four things are heard of that. The crack
//! as it parts, which is a high ping from plain steel and a dull pop from gut
//! or nylon. The note itself going down and out, since what has no pull on it
//! any more has no pitch either. The loose end, which comes down on the frets,
//! the fingerboard, the pickups or the strings next to it a few times before it
//! lies still; a thick wound one takes longer over that, and thuds. And the
//! box, which was holding against the pull of that string and is let go of all
//! at once.
//!
//! It is one of the noises, like the edge of a pick down the windings: nothing
//! is left of it afterwards, and the string is whole for the next note. It is
//! not the *snap*, where a string is pulled until it hits the fingerboard and
//! goes on sounding.

use super::super::course::Damp;
use super::super::params::Hands;
use super::super::ways::Tool;
use super::{loudness, Player};

/// Semitones the note goes down by as the pull leaves the string.
const FALLS: f32 = 19.0;

/// Seconds a string is heard for before it breaks: long enough to hear which
/// note it was to be.
pub(super) fn holds(tool: Tool) -> f32 {
    match tool {
        Tool::Bow | Tool::Magnet => 0.2,
        Tool::Hammer | Tool::Tangent => 0.05,
        _ => 0.075,
    }
}

/// How thick and slow a string is, from one that is open at middle C or over
/// to one two octaves under it.
fn heavy(open: f32) -> f32 {
    ((60.0 - open) / 24.0).clamp(0.0, 1.0)
}

/// Semitones the note has gone down, so long after its string broke.
pub(super) fn fallen(broke: Option<f32>, open: f32) -> f32 {
    match broke {
        Some(t) if t >= 0.0 => FALLS * (1.0 - (-t / (0.05 + 0.05 * heavy(open))).exp()),
        _ => 0.0,
    }
}

impl Player {
    /// String `i` parts.
    pub(super) fn snap_in_two(&mut self, i: usize) {
        let h = self.hands[i];
        let heavy = heavy(h.open);
        // Steel, or something softer: how long its highs last says which.
        let steel = ((self.s.highs / 0.3).log2() / 3.0).clamp(0.0, 1.0);
        let (electric, keys) = (self.s.electric, self.s.hands != Hands::Neck);
        // A hammer's note is small beside what it was struck with, and what a
        // breaking string lets go of is as large as its note.
        let size = loudness(h.velocity.max(0.3), self.s.dynamics)
            * self.w.louder
            * match self.tool(&h.m) {
                Tool::Hammer | Tool::Tangent => 0.22 + 0.6 * heavy,
                Tool::Bow => 1.6,
                _ if electric || keys => 1.5,
                _ => 1.0,
            };
        let mut some = |by: f32| 1.0 + by * self.dice.draw();

        // The crack, and what is left of the string between where it parted
        // and the bridge, which is short and rings for a moment.
        let bright = (2200.0 + 5000.0 * steel) * (1.0 - 0.45 * heavy);
        let crack = bright * some(0.1);
        let long = 0.006 + 0.012 * heavy;
        let ping = (2600.0 + 2400.0 * steel * (1.0 - heavy)) * some(0.12);
        let rings = steel * (1.0 - 0.7 * heavy);
        let pop = 520.0 * (1.0 - 0.4 * heavy) * some(0.1);
        let snap = (700.0 + 500.0 * steel) * (1.0 - 0.4 * heavy) * some(0.1);
        // The box, let go of.
        let (thump, lets) = match (electric, keys) {
            (true, _) => (85.0, 0.7),
            (_, true) => (64.0, 1.6),
            _ => (230.0 - 130.0 * heavy, 1.0),
        };
        // The loose end, each time it comes down.
        let times = 2 + (3.4 * heavy) as usize + (some(1.0) > 1.0) as usize;
        let mut flaps = [(0.0f32, 0.0f32); 6];
        let mut t = 0.0;
        for (k, f) in flaps.iter_mut().enumerate().take(times) {
            t += (0.018 + 0.02 * heavy) * (1.0 + 0.35 * k as f32) * some(0.35);
            *f = (t, 0.62f32.powi(k as i32) * some(0.3));
        }
        let lands = (1500.0 + 2500.0 * steel) * some(0.15);
        let wire = 1300.0 * some(0.3);

        let c = &mut self.cracks;
        // (As much more of the crack as it is high: what a string this
        // bright had at 48 kHz from a filter that was past what it could do,
        // which was the sound of it, and now has at every rate. See
        // `rub::EDGE`.)
        let sharp = 1.0 + 2.0 * (bright / 7200.0).powi(4);
        c.add(4.5 * size * sharp, crack, 0.55 * crack, 0.7, long);
        c.thud(1.3 * size * rings, ping, 0.93 * ping, 22.0, 0.07);
        c.thud(1.6 * size * (1.0 - steel), pop, 0.6 * pop, 2.5, 0.035);
        // What the top of the box makes of a blow that short.
        c.thud(2.6 * size, snap, 0.6 * snap, 1.2, 0.02);
        let pull = 0.5 + 0.5 * heavy;
        c.thud(2.2 * size * lets * pull, thump, 0.7 * thump, 1.8, 0.11);
        for &(t, fade) in &flaps[..times] {
            let size = size * fade;
            match keys {
                // On the strings beside it and on the frame.
                true => {
                    c.later(t, 0.8 * size, wire, 1.6 * wire, 9.0, 0.05, true);
                    self.lifts
                        .later(t, 0.6 * size, 900.0, 2600.0, 0.5, 0.012, false);
                }
                // On frets and fingerboard, and thick ones on the wood under them.
                false => {
                    c.later(t, 0.8 * size, lands, 0.7 * lands, 1.5, 0.006, false);
                    c.later(t, size * (0.3 + 0.9 * heavy), 260.0, 170.0, 2.0, 0.03, true);
                }
            }
        }
        if electric {
            // And past the magnets, which hear nothing else as loud as that.
            let (t, fade) = flaps[0];
            c.later(t + 0.003, 2.4 * size * fade, 120.0, 70.0, 1.2, 0.04, true);
        }
        // Every other string hears it through the bridge.
        self.lifts.add(0.9 * size, 500.0, 2400.0, 0.4, 0.02);

        // Nothing holds it any more, and nothing plays it.
        self.courses[i].lift_bow();
        self.unmagnet(i);
        let c = &mut self.courses[i];
        c.lift_node();
        let was = c.damped();
        let slack = Damp {
            ring: was.ring.min(0.22 + 0.2 * heavy),
            high: was.high.min(0.06),
        };
        c.damp(slack, 0.012);
        let h = &mut self.hands[i];
        (h.on, h.kept, h.caught, h.gone) = (false, false, false, 0.0);
        (h.draw, h.glide) = (None, None);
        self.walls(i);
    }
}
