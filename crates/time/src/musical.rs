//! **Musical position as an integer** — the unit clips, notes, automation
//! points and markers are placed at.
//!
//! Not a fix for drift — `f64` beats do not visibly drift. It is three
//! properties that `f64` cannot have, and that a document format needs:
//!
//! * **Exact grid math.** A bar of 4/4 is `4 * PPQN` ticks, and sixteen
//!   sixteenth-notes land on it exactly. In `f64` beats, "quantize to the grid
//!   then check it is on the grid" is a question about epsilons.
//! * **Stable sort keys and equality.** `Ord` and `Eq`, not `PartialOrd` and
//!   `total_cmp`. Deduplicating automation points at the same position becomes
//!   `==` rather than a tolerance nobody agrees on.
//! * **Round-trip identity.** Save, load, compare — an integer survives JSON
//!   unchanged, and two projects that should be identical are.
//!
//! # Why 1920
//!
//! Ardour's resolution, chosen so musical positions map 1:1 in any future
//! interchange rather than through a lossy rescale. `1920 = 2^7 × 3 × 5`, so
//! every note value down to a 128th, every triplet, and every quintuplet is an
//! exact integer. Septuplets are not (1920/7 is not whole) — the same
//! compromise every fixed-PPQN sequencer makes, and the reason the arithmetic
//! here saturates rather than pretending.
//!
//! # What stays `f64`
//!
//! *Continuous values*: dB, pan, tempo, plugin parameters, automation
//! **values**. Only *positions and durations* become ticks. A gain of −6.02 dB
//! has no natural quantum; a sixteenth-note does.

use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

use serde::{Deserialize, Serialize};

/// Ticks per quarter-note beat.
///
/// See the module docs for why this number. Changing it changes every saved
/// project, so it is a format constant, not a tuning knob.
pub const PPQN: i64 = 1920;

/// A musical position or duration, in integer ticks at [`PPQN`].
///
/// Signed, because a *duration* can be negative (a nudge left, a delta between
/// two positions) even though a *position* should not be. Code that needs a
/// position clamps with [`MusicalTime::max`] at its edge rather than the type
/// forbidding it everywhere and forcing conversions in the middle of a
/// calculation.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
#[serde(from = "i64", into = "i64")]
pub struct MusicalTime(pub i64);

/// As far as a file, or a number of beats, can get: thousands of years, and near
/// enough that any two can be added.
const FAR: i64 = 1 << 50;

impl From<i64> for MusicalTime {
    /// So many ticks, as a file has them.
    fn from(ticks: i64) -> Self {
        MusicalTime(ticks.clamp(-FAR, FAR))
    }
}

impl From<MusicalTime> for i64 {
    fn from(it: MusicalTime) -> i64 {
        it.0
    }
}

impl MusicalTime {
    pub const ZERO: MusicalTime = MusicalTime(0);
    /// One quarter-note.
    pub const BEAT: MusicalTime = MusicalTime(PPQN);

    /// The duration of a `1/denominator` note — `note(4)` is a quarter,
    /// `note(16)` a sixteenth, `note(1)` a whole note.
    ///
    /// A denominator that doesn't divide `4 * PPQN` exactly is rounded to the
    /// nearest tick, which is the honest answer for a fixed-resolution grid.
    pub const fn note(denominator: u32) -> MusicalTime {
        if denominator == 0 {
            return MusicalTime(PPQN);
        }
        let whole = 4 * PPQN;
        let d = denominator as i64;
        MusicalTime((whole + d / 2) / d)
    }

    /// The triplet form of a note value: three in the space of two.
    pub const fn triplet(denominator: u32) -> MusicalTime {
        let straight = MusicalTime::note(denominator).0;
        MusicalTime((straight * 2 + 1) / 3)
    }

    /// The dotted form: one and a half times the note value.
    pub const fn dotted(denominator: u32) -> MusicalTime {
        MusicalTime(MusicalTime::note(denominator).0 * 3 / 2)
    }

    /// From a beat count. **Lossy on purpose** — this is the boundary where
    /// `f64` musical time is allowed to exist, and the only place it should
    /// appear in new code is an importer or a UI that reads a number out of a
    /// text box.
    pub fn from_beats(beats: f64) -> MusicalTime {
        if !beats.is_finite() {
            return MusicalTime::ZERO;
        }
        MusicalTime::from((beats * PPQN as f64).round() as i64)
    }

    /// As a beat count, for the tempo integrals and for display.
    pub fn beats(self) -> f64 {
        self.0 as f64 / PPQN as f64
    }

    pub fn ticks(self) -> i64 {
        self.0
    }

    /// Round to the nearest multiple of `grid`.
    ///
    /// Halfway goes **up** — toward `+∞`, not away from zero. That keeps the
    /// rule uniform: shifting a position by whole grid steps shifts where it
    /// snaps by exactly the same amount, on both sides of the origin.
    ///
    /// A zero or negative grid is "no grid" and returns the position
    /// unchanged, so a caller can pass whatever the snap setting says without
    /// checking it first.
    pub fn quantize(self, grid: MusicalTime) -> MusicalTime {
        if grid.0 <= 0 {
            return self;
        }
        let g = grid.0;
        // `div_euclid`/`rem_euclid` so negative positions round the same way as
        // positive ones instead of toward zero.
        let rem = self.0.rem_euclid(g);
        if rem * 2 >= g {
            MusicalTime(self.0 - rem + g)
        } else {
            MusicalTime(self.0 - rem)
        }
    }

    /// Round down to a multiple of `grid` — the left-hand grid line.
    pub fn floor_to(self, grid: MusicalTime) -> MusicalTime {
        if grid.0 <= 0 {
            return self;
        }
        MusicalTime(self.0 - self.0.rem_euclid(grid.0))
    }

    /// Round up to a multiple of `grid` — the right-hand grid line.
    pub fn ceil_to(self, grid: MusicalTime) -> MusicalTime {
        if grid.0 <= 0 {
            return self;
        }
        let rem = self.0.rem_euclid(grid.0);
        if rem == 0 {
            self
        } else {
            MusicalTime(self.0 - rem + grid.0)
        }
    }

    /// Whether this sits exactly on a `grid` line. The question that is
    /// meaningless in `f64`.
    pub fn is_on(self, grid: MusicalTime) -> bool {
        grid.0 > 0 && self.0.rem_euclid(grid.0) == 0
    }

    /// Clamp to zero — for the many places a position must not go negative.
    pub fn at_least_zero(self) -> MusicalTime {
        MusicalTime(self.0.max(0))
    }
}

impl Add for MusicalTime {
    type Output = MusicalTime;
    fn add(self, other: MusicalTime) -> MusicalTime {
        MusicalTime(self.0.saturating_add(other.0))
    }
}

impl Sub for MusicalTime {
    type Output = MusicalTime;
    fn sub(self, other: MusicalTime) -> MusicalTime {
        MusicalTime(self.0.saturating_sub(other.0))
    }
}

impl Neg for MusicalTime {
    type Output = MusicalTime;
    fn neg(self) -> MusicalTime {
        MusicalTime(-self.0)
    }
}

impl Mul<i64> for MusicalTime {
    type Output = MusicalTime;
    fn mul(self, by: i64) -> MusicalTime {
        MusicalTime(self.0.saturating_mul(by))
    }
}

impl Div<i64> for MusicalTime {
    type Output = MusicalTime;
    /// Truncating division — `BEAT / 3` is 640 ticks exactly, and `BEAT / 7`
    /// loses a tick. That is the same arithmetic a grid does, so the loss is
    /// where a musician would expect it. Dividing by zero yields
    /// [`ZERO`](MusicalTime::ZERO) rather than panicking: a zero grid is a UI
    /// slip, not a reason to take the session down.
    fn div(self, by: i64) -> MusicalTime {
        if by == 0 {
            MusicalTime::ZERO
        } else {
            MusicalTime(self.0 / by)
        }
    }
}

impl fmt::Display for MusicalTime {
    /// In **beats**, which is how a position is read aloud — `4`, `4.5`,
    /// `0.0193`. Whole beats print without a decimal point; anything else is
    /// rounded for legibility, so this is for humans (an error message, a log)
    /// and `Debug` is for exactness.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 % PPQN == 0 {
            return write!(f, "{}", self.0 / PPQN);
        }
        let s = format!("{:.4}", self.beats());
        f.write_str(s.trim_end_matches('0').trim_end_matches('.'))
    }
}

impl AddAssign for MusicalTime {
    fn add_assign(&mut self, other: MusicalTime) {
        *self = *self + other;
    }
}

impl SubAssign for MusicalTime {
    fn sub_assign(&mut self, other: MusicalTime) {
        *self = *self - other;
    }
}

/// A position expressed the way a transport bar shows it.
///
/// Bar and beat are **1-based** (musicians count from one); `tick` is the
/// remainder within the beat, 0..[`PPQN`]. The arithmetic lives next to the
/// tempo map that defines the meter, not in a frontend.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BarBeat {
    pub bar: u32,
    pub beat: u32,
    pub tick: u32,
}

impl fmt::Display for BarBeat {
    /// `bar|beat|tick`, zero-padded the way Ardour's clock reads.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:03}|{}|{:04}", self.bar, self.beat, self.tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_of_four_four_divides_exactly_into_every_common_note_value() {
        let bar = MusicalTime::note(4) * 4;
        for denom in [1, 2, 4, 8, 16, 32, 64, 128] {
            let n = MusicalTime::note(denom);
            assert_eq!(
                bar.0 % n.0,
                0,
                "a 1/{denom} note ({} ticks) must tile a bar exactly",
                n.0
            );
        }
        // The property f64 beats cannot state: sixteen sixteenths ARE a bar.
        assert_eq!(MusicalTime::note(16) * 16, bar);
    }

    #[test]
    fn triplets_are_exact_and_three_of_them_fill_two_straight_notes() {
        assert_eq!(MusicalTime::triplet(4) * 3, MusicalTime::note(4) * 2);
        assert_eq!(MusicalTime::triplet(8) * 3, MusicalTime::note(8) * 2);
        assert_eq!(MusicalTime::dotted(4), MusicalTime(PPQN * 3 / 2));
    }

    #[test]
    fn quantize_rounds_to_the_nearest_line_with_halfway_going_up() {
        let grid = MusicalTime::note(16); // 480 ticks
        assert_eq!(MusicalTime(0).quantize(grid), MusicalTime(0));
        assert_eq!(MusicalTime(239).quantize(grid), MusicalTime(0));
        assert_eq!(
            MusicalTime(240).quantize(grid),
            MusicalTime(480),
            "halfway goes up"
        );
        assert_eq!(MusicalTime(481).quantize(grid), MusicalTime(480));
        // A quantized position is on the grid — the check that is a question
        // about epsilons in f64 and a fact here.
        for t in [0, 1, 77, 479, 480, 1919, 100_000] {
            assert!(MusicalTime(t).quantize(grid).is_on(grid));
        }
    }

    #[test]
    fn negative_positions_round_the_same_way_as_positive_ones() {
        // `%` in Rust truncates toward zero, which would make a nudge left of
        // the origin snap differently from one to the right. `rem_euclid` is
        // what keeps the grid uniform across zero.
        let grid = MusicalTime::note(4);
        assert_eq!(
            MusicalTime(-PPQN - 1).floor_to(grid),
            MusicalTime(-2 * PPQN)
        );
        assert_eq!(MusicalTime(-PPQN - 1).ceil_to(grid), MusicalTime(-PPQN));
        assert_eq!(MusicalTime(-1).quantize(grid), MusicalTime(0));

        // Far enough below a line that the answer differs: −300 is 180 above
        // the line at −480 and 300 below the one at 0, so it snaps down.
        // Truncating remainder would send it to 0 — the same input snapping
        // one way on the right of the origin and the other way on the left.
        let sixteenth = MusicalTime::note(16); // 480 ticks
        assert_eq!(MusicalTime(-300).quantize(sixteenth), MusicalTime(-480));
        assert_eq!(MusicalTime(300).quantize(sixteenth), MusicalTime(480));

        // The property stated properly: quantizing commutes with moving by
        // whole grid steps. *Not* odd symmetry about zero — "halfway rounds
        // up" means up toward +infinity everywhere, so 240 goes to 480 and
        // −240 goes to 0. That is the uniform rule; rounding away from zero
        // instead would make the grid behave differently on each side of the
        // origin, which is the thing being avoided.
        for t in [1, 179, 240, 300, 479, 961, 5000] {
            let p = MusicalTime(t);
            for steps in [-3i64, -1, 0, 2] {
                let shift = sixteenth * steps;
                assert_eq!(
                    (p + shift).quantize(sixteenth),
                    p.quantize(sixteenth) + shift,
                    "shifting {t} by {steps} grid steps changed where it snapped"
                );
            }
        }
    }

    /// Most note values tile [`PPQN`] exactly, which is the point of 1920 — but
    /// not all denominators do, and the ones that don't must round rather than
    /// truncate. Truncating would shorten every such value by up to a tick
    /// *systematically*, so a run of them would drift in one direction instead
    /// of averaging out.
    #[test]
    fn a_note_value_that_does_not_divide_evenly_rounds_rather_than_truncating() {
        // 4 * 1920 = 7680; 7680 / 13 = 590.77.
        assert_eq!(MusicalTime::note(13), MusicalTime(591));
        assert_eq!(
            MusicalTime::note(0),
            MusicalTime::BEAT,
            "a nonsense denominator is a beat"
        );
        // And the ones that do divide are still exact.
        assert_eq!(MusicalTime::note(4), MusicalTime(1920));
        assert_eq!(MusicalTime::note(5), MusicalTime(1536));
        assert_eq!(MusicalTime::note(128), MusicalTime(60));
    }

    #[test]
    fn floor_and_ceil_bracket_a_position_and_agree_when_it_is_on_the_grid() {
        let grid = MusicalTime::note(8);
        for t in [0, 1, 239, 960, 961, 5000] {
            let p = MusicalTime(t);
            assert!(p.floor_to(grid) <= p && p <= p.ceil_to(grid));
            if p.is_on(grid) {
                assert_eq!(p.floor_to(grid), p.ceil_to(grid));
            }
        }
    }

    #[test]
    fn no_grid_is_no_op_rather_than_a_divide_by_zero() {
        let p = MusicalTime(12_345);
        for grid in [MusicalTime::ZERO, MusicalTime(-7)] {
            assert_eq!(p.quantize(grid), p);
            assert_eq!(p.floor_to(grid), p);
            assert_eq!(p.ceil_to(grid), p);
            assert!(!p.is_on(grid));
        }
    }

    #[test]
    fn beats_round_trip_through_ticks_at_musical_resolutions() {
        for beats in [0.0, 0.25, 0.5, 1.0, 1.5, 3.75, 128.0] {
            assert_eq!(MusicalTime::from_beats(beats).beats(), beats);
        }
        assert_eq!(MusicalTime::from_beats(f64::NAN), MusicalTime::ZERO);
    }

    #[test]
    fn arithmetic_saturates_rather_than_wrapping_into_the_past() {
        // A nonsense value from a corrupt file must not turn a position at the
        // end of time into one before the start of it.
        assert_eq!(
            MusicalTime(i64::MAX) + MusicalTime::BEAT,
            MusicalTime(i64::MAX)
        );
        assert_eq!(
            MusicalTime(i64::MIN) - MusicalTime::BEAT,
            MusicalTime(i64::MIN)
        );
        assert_eq!(MusicalTime(i64::MAX) * 2, MusicalTime(i64::MAX));
    }

    #[test]
    fn dividing_is_exact_at_musical_ratios_and_safe_at_zero() {
        // The common subdivisions are exact; a septuplet is not, and truncates
        // rather than pretending — the fixed-PPQN compromise, made visible.
        assert_eq!(MusicalTime::BEAT / 2, MusicalTime::note(8));
        assert_eq!(MusicalTime::BEAT / 4, MusicalTime::note(16));
        assert_eq!((MusicalTime::BEAT / 7) * 7, MusicalTime(1918));
        assert_eq!(MusicalTime::BEAT / 0, MusicalTime::ZERO);
    }

    #[test]
    fn display_reads_as_beats_and_debug_stays_exact() {
        // The split matters: a rejection message a user sees should say "beat
        // 4.5", while a failing assertion should say which tick.
        assert_eq!(MusicalTime::ZERO.to_string(), "0");
        assert_eq!((MusicalTime::BEAT * 4).to_string(), "4");
        assert_eq!(
            (MusicalTime::BEAT * 4 + MusicalTime::note(8)).to_string(),
            "4.5"
        );
        assert_eq!(MusicalTime(37).to_string(), "0.0193");
        assert_eq!(format!("{:?}", MusicalTime(37)), "MusicalTime(37)");
    }

    #[test]
    fn ordering_is_total_so_positions_are_sortable_and_comparable() {
        let mut v = vec![MusicalTime(30), MusicalTime(10), MusicalTime(20)];
        v.sort();
        assert_eq!(v, vec![MusicalTime(10), MusicalTime(20), MusicalTime(30)]);
        // `Eq`, not "within epsilon" — which is what lets a dedup be a dedup.
        v.dedup();
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn a_position_serializes_as_a_plain_integer() {
        // Transparent, so a saved project reads as `"start": 1920` rather than
        // `"start": {"0": 1920}` — and an integer survives JSON exactly, which
        // is half the reason for the type.
        let json = serde_json::to_string(&MusicalTime(1920)).unwrap();
        assert_eq!(json, "1920");
        assert_eq!(
            serde_json::from_str::<MusicalTime>("1920").unwrap(),
            MusicalTime(1920)
        );
    }

    #[test]
    fn bar_beat_prints_the_way_a_transport_clock_reads() {
        assert_eq!(
            BarBeat {
                bar: 1,
                beat: 1,
                tick: 0
            }
            .to_string(),
            "001|1|0000"
        );
        assert_eq!(
            BarBeat {
                bar: 12,
                beat: 3,
                tick: 960
            }
            .to_string(),
            "012|3|0960"
        );
    }
}
