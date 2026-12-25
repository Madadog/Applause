//! **The snap grid** — and the fact that on ticks it is exact.
//!
//! At 1920 PPQN a grid line is integer arithmetic, so [`Snap::nearest`] is a
//! rounded integer division and two positions on the same line are `==`.
//!
//! `1920 = 2^7 · 3 · 5`, which covers every division a session normally asks
//! for: halves down to a 1/128 note, triplets, quintuplets, and their
//! combinations. **Septuplets are the exception** — 7 does not divide 1920, so
//! a 1/7-of-a-beat grid rounds. That is the price of the resolution (Ardour's
//! 1920, so musical positions map 1:1 in any future interchange) and of
//! exactness everywhere else.

use applause_time::{MusicalTime, PPQN};

/// The grid, and the two ways it can be off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snap {
    /// The spacing between grid lines.
    pub grid: MusicalTime,
    /// The master toggle: the word "Snap" in the toolbar.
    pub on: bool,
    /// Momentary bypass — the modifier held during a drag. Separate from `on`
    /// so releasing the key restores whatever the toolbar said, which a single
    /// flag cannot do.
    pub suspended: bool,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            grid: MusicalTime(PPQN),
            on: true,
            suspended: false,
        }
    }
}

/// The grid sizes [`Snap::cycle`] walks, coarse to fine: a bar of 4/4, then a
/// beat down to a thirty-second note. Each divides `PPQN` exactly.
pub const CYCLE: &[MusicalTime] = &[
    MusicalTime(PPQN * 4),
    MusicalTime(PPQN),
    MusicalTime(PPQN / 2),
    MusicalTime(PPQN / 4),
    MusicalTime(PPQN / 8),
];

impl Snap {
    /// Whether snapping applies right now.
    pub fn active(self) -> bool {
        self.on && !self.suspended && self.grid.0 > 0
    }

    /// Round to the *nearest* grid line — dragging an existing thing to the
    /// closest one.
    ///
    /// Rounds half away from zero, so a position exactly between two lines goes
    /// forward rather than depending on the sign of the tick count.
    pub fn nearest(self, at: MusicalTime) -> MusicalTime {
        if !self.active() {
            return at;
        }
        let g = self.grid.0;
        let (t, half) = (at.0, g / 2);
        let rounded = match t >= 0 {
            true => (t + half) / g,
            false => (t - half) / g,
        };
        MusicalTime(rounded * g)
    }

    /// Round *down* to the line at or before `at` — the cell the cursor is in,
    /// which is what placing a new thing wants. Rounding to nearest would put a
    /// click just before a line onto the line, and the new clip would start
    /// ahead of the pointer.
    pub fn floor(self, at: MusicalTime) -> MusicalTime {
        if !self.active() {
            return at;
        }
        let g = self.grid.0;
        MusicalTime(at.0.div_euclid(g) * g)
    }

    /// Round *up* to the line at or after `at` — the far edge of the cell,
    /// which is what a "extend to the next line" gesture wants.
    pub fn ceil(self, at: MusicalTime) -> MusicalTime {
        if !self.active() {
            return at;
        }
        let g = self.grid.0;
        MusicalTime(-((-at.0).div_euclid(g)) * g)
    }

    /// The step a nudge or an arrow key moves by: the grid when snapping is on,
    /// a whole beat when it is off — a musical grid with no subdivisions rather
    /// than no grid at all.
    pub fn step(self) -> MusicalTime {
        match self.active() {
            true => self.grid,
            false => MusicalTime(PPQN),
        }
    }

    /// Step through [`CYCLE`], wrapping. A grid that is not in the list (set
    /// numerically, or a triplet) starts the cycle over.
    ///
    /// Both directions, because one is not enough: five sizes means walking
    /// past the one you wanted costs four more presses, and a musician
    /// tightening a part changes the grid more often than almost anything
    /// else. `g` goes finer, `alt+g` goes back.
    pub fn cycle(&mut self, dir: Step) {
        self.grid = step(self.grid, dir);
    }

    /// A human label for the current grid: "1 bar", "1/4", "3 ticks".
    pub fn label(self) -> String {
        label(self.grid)
    }
}

/// Which way [`Snap::cycle`] walks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Toward smaller divisions.
    Finer,
    /// Toward larger ones.
    Coarser,
}

/// The next size along [`CYCLE`] from `grid`, wrapping.
///
/// A free function rather than a method, because the quantize size is walked by
/// the same list and is not a [`Snap`] — it has no on/off and nothing to
/// suspend, it is only a number.
pub fn step(grid: MusicalTime, dir: Step) -> MusicalTime {
    let Some(at) = CYCLE.iter().position(|g| *g == grid) else {
        // A triplet or a dotted grid walks the same sizes in its own feel:
        // finer from eighth triplets is sixteenth triplets, not a bar.
        let feel = Feel::of(grid);
        let straight = feel.straight(grid);
        if feel != Feel::Straight && CYCLE[1..].contains(&straight) {
            let next = step(straight, dir);
            // The bar stays a bar; there is no such thing as a triplet one
            // here.
            return match next == CYCLE[0] {
                true => next,
                false => feel.of_straight(next),
            };
        }
        // Not in the list. Rather than getting stuck, start over — at the end
        // the user was heading toward.
        return match dir {
            Step::Finer => CYCLE[0],
            Step::Coarser => CYCLE[CYCLE.len() - 1],
        };
    };
    let n = CYCLE.len();
    CYCLE[match dir {
        Step::Finer => (at + 1) % n,
        Step::Coarser => (at + n - 1) % n,
    }]
}

/// Whether a grid's steps are plain note values, triplets of them, or dotted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Feel {
    Straight,
    /// Three in the time of two: two thirds of the note value.
    Triplet,
    /// Half as long again.
    Dotted,
}

impl Feel {
    /// A whole note divided by a power of two, down to a 1/128.
    fn is_plain(grid: MusicalTime) -> bool {
        let whole = PPQN * 4;
        grid.0 > 0 && whole % grid.0 == 0 && (whole / grid.0 as i64).count_ones() == 1 && whole / grid.0 <= 128
    }

    pub fn of(grid: MusicalTime) -> Feel {
        let t = grid.0;
        if Self::is_plain(grid) || t <= 0 {
            Feel::Straight
        } else if t % 2 == 0 && Self::is_plain(MusicalTime(t / 2 * 3)) {
            Feel::Triplet
        } else if t % 3 == 0 && Self::is_plain(MusicalTime(t / 3 * 2)) {
            Feel::Dotted
        } else {
            Feel::Straight
        }
    }

    /// The plain note value a grid of this feel is made from.
    pub fn straight(self, grid: MusicalTime) -> MusicalTime {
        match self {
            Feel::Straight => grid,
            Feel::Triplet => MusicalTime(grid.0 / 2 * 3),
            Feel::Dotted => MusicalTime(grid.0 / 3 * 2),
        }
    }

    /// A plain note value in this feel. One too fine to be divided so in
    /// whole ticks is left plain.
    pub fn of_straight(self, plain: MusicalTime) -> MusicalTime {
        match self {
            Feel::Straight => plain,
            Feel::Triplet if plain.0 % 3 == 0 => MusicalTime(plain.0 / 3 * 2),
            Feel::Dotted if plain.0 % 2 == 0 => MusicalTime(plain.0 / 2 * 3),
            _ => plain,
        }
    }

    /// The grid with this feel switched: on if it had another, and back to
    /// plain if it had this one. What one key press does.
    pub fn toggled(self, grid: MusicalTime) -> MusicalTime {
        let has = Feel::of(grid);
        let plain = has.straight(grid);
        match has == self {
            true => plain,
            false => self.of_straight(plain),
        }
    }
}

/// A human label for a grid size: "1 bar", "1/4", "1/8t", "3 ticks".
///
/// Free, because the quantize dropdown labels sizes it does not own — and two
/// copies of this would be two vocabularies for one set of numbers.
pub fn label(grid: MusicalTime) -> String {
    let t = grid.0;
    if t <= 0 {
        return "off".into();
    }
    if t % (PPQN * 4) == 0 {
        let bars = t / (PPQN * 4);
        return match bars {
            1 => "1 bar".into(),
            n => format!("{n} bars"),
        };
    }
    // Named note values, asked of the constructors that build them rather than
    // re-derived here. Two formulas for one set of numbers is how an eighth
    // triplet comes out as "1/12" — arithmetically true, and not what anybody
    // calls it.
    for n in [2u32, 4, 8, 16, 32, 64, 128] {
        if grid == MusicalTime::note(n) {
            return format!("1/{n}");
        }
        if grid == MusicalTime::triplet(n) {
            return format!("1/{n}t");
        }
        if grid == MusicalTime::dotted(n) {
            return format!("1/{n}.");
        }
    }
    if t % PPQN == 0 {
        // A beat is a quarter note, and that is what a DAW's grid menu calls
        // it — "1 beats" would be the only entry not written as a note value.
        return match t / PPQN {
            1 => "1/4".into(),
            n => format!("{n} beats"),
        };
    }
    if PPQN % t == 0 {
        return format!("1/{}", 4 * (PPQN / t));
    }
    format!("{t} ticks")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEAT: MusicalTime = MusicalTime(PPQN);

    #[test]
    fn snapping_is_exact_where_1_0_needed_an_epsilon() {
        // A 1/32 grid: every line is an integer, and the third of a beat
        // divides too — the grid a triplet wants.
        for div in [2, 3, 4, 5, 6, 8, 10, 12, 15, 16, 32] {
            let snap = Snap {
                grid: MusicalTime(PPQN / div),
                on: true,
                suspended: false,
            };
            assert_eq!(
                PPQN % div,
                0,
                "1/{div} of a beat is a whole number of ticks"
            );
            for line in 0..=div * 4 {
                let exact = MusicalTime(line * (PPQN / div));
                assert_eq!(snap.nearest(exact), exact, "a grid line snaps to itself");
                assert_eq!(snap.floor(exact), exact);
                assert_eq!(snap.ceil(exact), exact);
            }
        }
    }

    #[test]
    fn nearest_rounds_and_floor_does_not() {
        let snap = Snap {
            grid: BEAT,
            on: true,
            suspended: false,
        };
        // Just short of beat 3: nearest pulls it up, floor leaves it in beat 2.
        let almost = MusicalTime(3 * PPQN - 1);
        assert_eq!(snap.nearest(almost), MusicalTime(3 * PPQN));
        assert_eq!(snap.floor(almost), MusicalTime(2 * PPQN));
        assert_eq!(snap.ceil(almost), MusicalTime(3 * PPQN));
        // Exactly halfway goes forward.
        assert_eq!(snap.nearest(MusicalTime(PPQN / 2)), BEAT);
        // Negative positions floor away from zero rather than truncating
        // toward it — a bar line before zero is still a bar line.
        assert_eq!(snap.floor(MusicalTime(-1)), MusicalTime(-PPQN));
        assert_eq!(snap.ceil(MusicalTime(-1)), MusicalTime(0));
        assert_eq!(snap.nearest(MusicalTime(-PPQN / 2)), MusicalTime(-PPQN));
    }

    #[test]
    fn both_ways_of_being_off_are_separate() {
        let mut snap = Snap::default();
        let odd = MusicalTime(1234);
        assert_ne!(snap.nearest(odd), odd);

        snap.suspended = true;
        assert_eq!(snap.nearest(odd), odd, "the held modifier bypasses");
        assert_eq!(snap.floor(odd), odd);
        assert_eq!(snap.step(), BEAT, "but a nudge still has a musical size");

        // Releasing the modifier restores the toolbar's setting rather than
        // turning snapping on — which is why these are two flags.
        snap.on = false;
        snap.suspended = false;
        assert_eq!(snap.nearest(odd), odd);
        snap.on = true;
        assert_eq!(
            snap.nearest(odd),
            BEAT,
            "1234 ticks is nearer beat 1 than beat 0"
        );
    }

    #[test]
    fn a_septuplet_is_the_one_grid_that_rounds() {
        // 1920 = 2^7 · 3 · 5, so a seventh of a beat is 274.28… ticks. Stated
        // as a test because it is the single exception to "the grid is exact",
        // and a reader who finds it by surprise will assume it is a bug.
        assert_ne!(PPQN % 7, 0);
        let snap = Snap {
            grid: MusicalTime(PPQN / 7),
            on: true,
            suspended: false,
        };
        let seventh = MusicalTime(PPQN / 7);
        assert_eq!(
            snap.nearest(seventh * 7),
            MusicalTime(1918),
            "not quite the beat"
        );
        assert!(
            (BEAT - snap.nearest(seventh * 7)).0.abs() <= 2,
            "but within two ticks of it"
        );
    }

    #[test]
    fn the_cycle_wraps_and_labels_itself() {
        let mut snap = Snap {
            grid: CYCLE[0],
            on: true,
            suspended: false,
        };
        let seen: Vec<String> = (0..CYCLE.len() + 1)
            .map(|_| {
                let l = snap.label();
                snap.cycle(Step::Finer);
                l
            })
            .collect();
        assert_eq!(seen, ["1 bar", "1/4", "1/8", "1/16", "1/32", "1 bar"]);

        // And back the way it came, which is the whole reason there are two
        // directions: walking past the size you wanted must not cost four more
        // presses.
        let mut back = Snap {
            grid: CYCLE[0],
            on: true,
            suspended: false,
        };
        back.cycle(Step::Coarser);
        assert_eq!(
            back.label(),
            "1/32",
            "coarser from the coarsest wraps to the finest"
        );
        back.cycle(Step::Finer);
        assert_eq!(back.grid, CYCLE[0], "and finer brings it straight back");

        // A triplet grid walks the same sizes as triplets.
        snap.grid = MusicalTime(PPQN / 3);
        assert_eq!(
            snap.label(),
            "1/8t",
            "a third of a beat is an eighth triplet"
        );
        snap.cycle(Step::Finer);
        assert_eq!(snap.label(), "1/16t", "finer, and still triplets");
        snap.cycle(Step::Coarser);
        snap.cycle(Step::Coarser);
        assert_eq!(snap.label(), "1/4t");
        snap.cycle(Step::Coarser);
        assert_eq!(snap.grid, CYCLE[0], "the bar is a bar");

        // A grid set numerically (a script, a preset) to something that is
        // no note value is not in the list; the cycle restarts rather than
        // getting stuck.
        snap.grid = MusicalTime(77);
        snap.cycle(Step::Finer);
        assert_eq!(snap.grid, CYCLE[0]);
    }

    #[test]
    fn triplets_and_dots_are_one_press_from_any_grid_and_one_back() {
        let sixteenth = MusicalTime(PPQN / 4);
        let t = Feel::Triplet.toggled(sixteenth);
        assert_eq!(label(t), "1/16t");
        assert_eq!(Feel::of(t), Feel::Triplet);
        assert_eq!(Feel::Triplet.toggled(t), sixteenth, "and back");
        let d = Feel::Dotted.toggled(t);
        assert_eq!(d, MusicalTime(PPQN / 4 * 3 / 2), "from triplets straight to dotted");
        assert_eq!(Feel::of(d), Feel::Dotted);
        assert_eq!(Feel::Dotted.toggled(d), sixteenth);
        // Every size of the cycle survives the round trip, and nothing here
        // divides by a grid of nothing.
        for g in CYCLE {
            for f in [Feel::Triplet, Feel::Dotted] {
                assert_eq!(f.toggled(f.toggled(*g)), *g);
            }
        }
        assert_eq!(Feel::of(MusicalTime::ZERO), Feel::Straight);
        assert_eq!(Feel::Triplet.toggled(MusicalTime::ZERO), MusicalTime::ZERO);
        assert_eq!(Feel::of(MusicalTime(1)), Feel::Straight);
    }
}
