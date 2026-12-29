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
//!
//! There are two grids, each where it acts: the timeline's, for clips and
//! markers and the points of a lane, and the notes'. See [`GridOf`].

use applause_time::{MusicalTime, PPQN};

/// Which of a song's two grids.
///
/// Arranging on the bar while writing a run of thirty-seconds is the ordinary
/// case, so each place keeps its own. What a note does on its own grid it does
/// throughout: where it is drawn, moved and nudged, and what it is rounded to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GridOf {
    /// Clips, markers, the loop, and the points of automation.
    Timeline,
    /// Notes, and a drum roll's hits.
    Notes,
}

impl GridOf {
    /// The grid of the place the keys go to.
    pub fn at(focus: crate::Focus) -> Self {
        match focus {
            crate::Focus::Piano(_) => GridOf::Notes,
            _ => GridOf::Timeline,
        }
    }

    pub fn other(self) -> Self {
        match self {
            GridOf::Timeline => GridOf::Notes,
            GridOf::Notes => GridOf::Timeline,
        }
    }
}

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

/// The shortest a note is written, drawn or cut to: one of 1/128 triplets.
///
/// A note played or rounded shorter than this is left as short as it is.
pub const SHORTEST: MusicalTime = MusicalTime(PPQN / 48);

/// The plain grid sizes, coarse to fine: bars of 4/4, then a half note down to
/// a 1/128. Each divides `PPQN` exactly, and so do the triplets and the dotted
/// notes of every one under a bar.
pub const SIZES: &[MusicalTime] = &[
    MusicalTime(PPQN * 16),
    MusicalTime(PPQN * 8),
    BAR,
    MusicalTime(PPQN * 2),
    MusicalTime(PPQN),
    MusicalTime(PPQN / 2),
    MusicalTime(PPQN / 4),
    MusicalTime(PPQN / 8),
    MusicalTime(PPQN / 16),
    FINEST,
];

/// The last of them, a 1/128.
const FINEST: MusicalTime = MusicalTime(PPQN / 32);

/// From here up a size is so many bars, and has no triplets and no dots.
const BAR: MusicalTime = MusicalTime(PPQN * 4);

/// How far apart on the screen two lines are, in points, for the pointer to be
/// put on one and not the next without trying.
const AIMED_AT: f64 = 20.0;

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

    /// The shortest a hand can make a note on this grid: one step of it, though
    /// on a coarse grid a 1/32 still, and anything there is off the grid.
    pub fn shortest(self) -> MusicalTime {
        match self.active() {
            true => MusicalTime(self.grid.0.clamp(SHORTEST.0, MusicalTime::note(32).0)),
            false => SHORTEST,
        }
    }

    /// The next size finer or coarser, see [`step`].
    pub fn walk(&mut self, dir: Step) {
        self.grid = step(self.grid, dir);
    }

    /// A human label for the current grid: "1 bar", "1/4", "3 ticks".
    pub fn label(self) -> String {
        label(self.grid)
    }
}

/// Which way [`step`] goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Toward smaller divisions.
    Finer,
    /// Toward larger ones.
    Coarser,
}

/// The next size along [`SIZES`] from `grid`, and `grid` itself where that is
/// the last there is: a key held down comes to an end and not round to the
/// other one.
///
/// Triplets and dotted sizes go along the same list in their own feel: finer
/// than eighth triplets is sixteenth triplets. A bar has neither, so what is
/// coarser than half-note triplets is a plain bar. A size that is not in the
/// list at all goes to the nearest one that way.
pub fn step(grid: MusicalTime, dir: Step) -> MusicalTime {
    let feel = Feel::of(grid);
    let plain = feel.straight(grid);
    let next = match dir {
        Step::Finer => SIZES.iter().find(|s| **s < plain),
        Step::Coarser => SIZES.iter().rev().find(|s| **s > plain),
    };
    next.map_or(grid, |next| feel.of_straight(*next))
}

/// The finest size of this feel whose lines can still be aimed at, where a
/// tick is this many points of the screen: what a grid that follows the zoom
/// is. A bar divides into no triplets, so out there the feel is left.
pub fn aimed_at(points_per_tick: f64, feel: Feel) -> MusicalTime {
    let sizes = SIZES.iter().rev().map(|s| feel.of_straight(*s));
    let fits = |s: &MusicalTime| s.0 as f64 * points_per_tick >= AIMED_AT;
    sizes.clone().find(fits).unwrap_or(SIZES[0])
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
        grid <= BAR && SIZES.contains(&grid)
    }

    pub const ALL: [Feel; 3] = [Feel::Straight, Feel::Triplet, Feel::Dotted];

    pub fn name(self) -> &'static str {
        match self {
            Feel::Straight => "Straight",
            Feel::Triplet => "Triplet",
            Feel::Dotted => "Dotted",
        }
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

    /// A plain note value in this feel. Bars are left plain, and so is what is
    /// too fine to be divided so in whole ticks.
    pub fn of_straight(self, plain: MusicalTime) -> MusicalTime {
        match self {
            _ if plain >= BAR => plain,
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
    fn the_sizes_go_from_four_bars_to_a_128th_and_stop_at_both_ends() {
        let mut snap = Snap {
            grid: SIZES[0],
            ..Snap::default()
        };
        let mut seen = vec![snap.label()];
        for _ in 1..SIZES.len() {
            snap.walk(Step::Finer);
            seen.push(snap.label());
        }
        let all = "4 bars, 2 bars, 1 bar, 1/2, 1/4, 1/8, 1/16, 1/32, 1/64, 1/128";
        assert_eq!(seen.join(", "), all);
        snap.walk(Step::Finer);
        assert_eq!(snap.grid, FINEST, "nothing is finer, and it does not go round");

        for _ in 0..SIZES.len() + 3 {
            snap.walk(Step::Coarser);
        }
        assert_eq!(snap.grid, SIZES[0], "nor coarser");
    }

    #[test]
    fn triplets_and_dotted_sizes_are_walked_in_their_own_feel() {
        let mut at = MusicalTime::triplet(8);
        let mut walk = |dir| {
            at = step(at, dir);
            label(at)
        };
        assert_eq!(walk(Step::Finer), "1/16t");
        assert_eq!(walk(Step::Finer), "1/32t");
        assert_eq!(walk(Step::Finer), "1/64t");
        assert_eq!(walk(Step::Finer), "1/128t");
        assert_eq!(walk(Step::Finer), "1/128t", "the end");
        for _ in 0..6 {
            walk(Step::Coarser);
        }
        assert_eq!(walk(Step::Coarser), "1 bar", "a bar has no triplets");
        assert_eq!(label(step(MusicalTime::dotted(64), Step::Finer)), "1/128.");
        assert_eq!(label(step(MusicalTime::dotted(2), Step::Coarser)), "1 bar");
    }

    #[test]
    fn a_size_of_nobodys_goes_to_the_nearest_that_way() {
        let odd = MusicalTime(77);
        assert_eq!(label(step(odd, Step::Finer)), "1/128");
        assert_eq!(label(step(odd, Step::Coarser)), "1/64");
        let six_bars = MusicalTime(PPQN * 24);
        assert_eq!(label(step(six_bars, Step::Finer)), "4 bars");
        assert_eq!(step(six_bars, Step::Coarser), six_bars);
        assert_eq!(step(MusicalTime(7), Step::Finer), MusicalTime(7));
    }

    #[test]
    fn the_shortest_sizes_are_whole_ticks_in_every_feel() {
        let ticks = Feel::ALL.map(|f| f.of_straight(FINEST).0);
        assert_eq!(ticks, [60, 40, 90]);
        assert_eq!(SHORTEST.0, 40, "a note can be as short as any grid's step");
        for size in SIZES.iter().filter(|s| **s < BAR) {
            for feel in Feel::ALL {
                let grid = feel.of_straight(*size);
                assert_eq!(Feel::of(grid), feel, "{grid:?}");
                assert_eq!(feel.straight(grid), *size);
            }
        }
    }

    #[test]
    fn a_grid_that_follows_the_zoom_is_as_fine_as_can_be_aimed_at() {
        let at = |points_per_beat: f64, feel| label(aimed_at(points_per_beat / PPQN as f64, feel));
        assert_eq!(at(150.0, Feel::Straight), "1/16");
        assert_eq!(at(150.0, Feel::Triplet), "1/16t");
        assert_eq!(at(640.0, Feel::Straight), "1/128");
        assert_eq!(at(100_000.0, Feel::Straight), "1/128", "and no finer");
        assert_eq!(at(8.0, Feel::Dotted), "1/2.");
        assert_eq!(at(6.0, Feel::Dotted), "1 bar", "which is never dotted");
        assert_eq!(at(0.01, Feel::Straight), "4 bars");
        // Never so fine that two lines are closer than can be told apart, and
        // never coarser than it has to be.
        for zoom in 1..2000 {
            let per_tick = zoom as f64 / PPQN as f64;
            let grid = aimed_at(per_tick, Feel::Straight);
            let wide = grid.0 as f64 * per_tick;
            assert!(wide >= AIMED_AT || grid == SIZES[0], "{zoom}: {wide}");
            assert!(wide < 2.0 * AIMED_AT || grid == FINEST, "{zoom}: {wide}");
        }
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
        for g in SIZES {
            for f in Feel::ALL {
                assert_eq!(f.toggled(f.toggled(*g)), *g);
            }
        }
        assert_eq!(Feel::of(MusicalTime::ZERO), Feel::Straight);
        assert_eq!(Feel::Triplet.toggled(MusicalTime::ZERO), MusicalTime::ZERO);
        assert_eq!(Feel::of(MusicalTime(1)), Feel::Straight);
    }
}
