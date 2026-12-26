//! **Where a slice begins, how long it is and what is done to it**, from where
//! the song is and nothing else.
//!
//! A slice begins at a place in the bar if the place is a whole number of
//! slices from the beginning of the bar *at the length a slice has there*. That
//! is a rule about places, not about what came before them. So a render that
//! starts in the middle of the song cuts it where one from the beginning does;
//! a chop that is swept through its lengths, by hand or by a curve, cuts at
//! once and never leaves the beat; and every bar starts together again however
//! odd the length.
//!
//! Every length there is is a whole number of 1/192ths of a beat, so those are
//! the places asked about.
//!
//! Chance is asked the same way: the answer is made from the place and the
//! seed ([`chance`]).

use super::beat::Beats;
use super::board::Board;
use super::moves::{chance, Dest, Moves};
use super::params::{param as p, step_beats, AGAINS, ALIGNS, CHOPS};
use super::pattern::{Pattern, STEPS};
use super::treat::Kind;

/// Places to a beat.
const FINE: f64 = 192.0;

/// The questions chance is asked about one place.
mod ask {
    pub const WHETHER: u64 = 0;
    pub const WHICH: u64 = 1;
    pub const AMOUNT: u64 = 2;
    pub const SIDE: u64 = 3;
    /// And one for each of what chance can move.
    pub const MOVES: u64 = 16;
}

/// How long a slice is at `chop`, in quarter notes: a bar at 0, and half as
/// long for every one more. With all the feels together, dotted ones and
/// triplets come between.
pub fn chop_beats(chop: f32, feel: usize, bar: f64) -> f64 {
    let half = |n: i32| 4.0 * 0.5f64.powi(n);
    let near = chop.clamp(0.0, CHOPS).round() as i32;
    match feel {
        1 if near > 0 => half(near) * 2.0 / 3.0,
        2 if near > 0 => half(near) * 1.5,
        3 => {
            let third = (chop.clamp(0.0, CHOPS) * 3.0).round() as i32;
            let (whole, part) = (third / 3, third % 3);
            match (whole, part) {
                (0, 0) => bar,
                (n, 0) => half(n),
                (n, 1) => half(n) * 0.75,
                (n, _) => half(n) * 2.0 / 3.0,
            }
        }
        _ if near == 0 => bar,
        _ => half(near),
    }
}

/// The name of that length.
pub fn chop_name(chop: f32, feel: usize) -> String {
    let near = chop.clamp(0.0, CHOPS).round() as i32;
    let of = |n: i32| 1 << n;
    match feel {
        3 => {
            let third = (chop.clamp(0.0, CHOPS) * 3.0).round() as i32;
            let (whole, part) = (third / 3, third % 3);
            match part {
                0 if whole == 0 => "1 bar".into(),
                0 => format!("1/{}", of(whole)),
                1 => format!("1/{}.", of(whole + 1)),
                _ => format!("1/{}T", of(whole)),
            }
        }
        _ if near == 0 => "1 bar".into(),
        1 => format!("1/{}T", of(near)),
        2 => format!("1/{}.", of(near)),
        _ => format!("1/{}", of(near)),
    }
}

/// A place in the song: so many 1/192ths of a beat, straight, into a stretch of
/// bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    anchor: f64,
    k: i64,
}

/// A slice, before there is anything in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Slice {
    /// When it begins, and for how long it is, in quarter notes.
    pub beat: f64,
    pub beats: f64,
    pub kind: Kind,
    pub amount: f32,
    /// Its place, for chance.
    pub key: i64,
}

/// Everything the grid is made from.
pub(super) struct Grid<'a> {
    pub board: &'a Board,
    pub beats: &'a Beats,
    pub moves: &'a Moves,
    pub pattern: &'a Pattern,
    /// Now, by the processor's count of samples.
    pub now: i64,
    pub rate: f64,
    /// The longest slice there is room for, in samples.
    pub longest: f64,
}

impl Grid<'_> {
    fn drawn(&self) -> bool {
        self.board.is(p::MODE)
    }

    /// How long the grid runs before it starts over, in beats.
    fn long(&self, beat: f64) -> f64 {
        let bars = ALIGNS[self.board.pick(p::ALIGN).min(ALIGNS.len() - 1)];
        self.beats.bar_at(beat).long * bars as f64
    }

    /// Where the last place at or before `beat` is.
    pub fn place(&self, beat: f64) -> Place {
        let bars = ALIGNS[self.board.pick(p::ALIGN).min(ALIGNS.len() - 1)];
        let anchor = self.beats.stretch(beat, bars);
        let k = (self.straight(beat - anchor) * FINE + 1e-4).floor() as i64;
        Place { anchor, k }
    }

    /// When a place comes, in beats of the song.
    pub fn beat(&self, at: Place) -> f64 {
        at.anchor + self.swung(at.k as f64 / FINE)
    }

    pub fn after(&self, at: Place) -> Place {
        let long = self.long(at.anchor);
        match (at.k + 1) as f64 / FINE > long - 1e-6 {
            true => Place {
                anchor: at.anchor + long,
                k: 0,
            },
            false => Place { k: at.k + 1, ..at },
        }
    }

    fn before(&self, at: Place) -> Place {
        match at.k {
            0 => {
                let long = self.long(at.anchor - 1e-3);
                Place {
                    anchor: at.anchor - long,
                    k: ((long * FINE).round() as i64 - 1).max(0),
                }
            }
            k => Place { k: k - 1, ..at },
        }
    }

    /// The pair of steps that swing, in beats, and where the second begins.
    fn swing(&self) -> Option<(f64, f64)> {
        let swing = f64::from(self.board.get(p::SWING));
        let pair = [0.5, 1.0][self.board.pick(p::SWING_OF).min(1)];
        (swing > 0.0).then_some((pair, 0.5 + 0.25 * swing))
    }

    fn swung(&self, x: f64) -> f64 {
        let Some((pair, half)) = self.swing() else {
            return x;
        };
        let whole = (x / pair + 1e-9).floor();
        let part = x / pair - whole;
        let bent = match part < 0.5 {
            true => part * 2.0 * half,
            false => half + (part - 0.5) * 2.0 * (1.0 - half),
        };
        (whole + bent) * pair
    }

    fn straight(&self, y: f64) -> f64 {
        let Some((pair, half)) = self.swing() else {
            return y;
        };
        let whole = (y / pair + 1e-9).floor();
        let part = y / pair - whole;
        let bent = match part < half {
            true => part * 0.5 / half,
            false => 0.5 + (part - half) * 0.5 / (1.0 - half),
        };
        (whole + bent) * pair
    }

    fn ahead(&self, beat: f64) -> f64 {
        self.beats.samples(beat - self.beats.beat_at(self.now)) / self.rate
    }

    fn moved(&self, to: Dest, beat: f64, key: i64) -> f32 {
        if !self.moves.any(to) {
            return 0.0;
        }
        let (seed, what) = (self.seed(), ask::MOVES + to as u64);
        (self.moves).moved(to, beat, self.ahead(beat), || chance(seed, key, what))
    }

    fn seed(&self) -> u64 {
        self.board.get(p::SEED) as u64
    }

    /// What chance knows a place by. Counted from the beginning of the song,
    /// or of so many bars of it.
    fn key(&self, at: Place) -> i64 {
        let straight = at.anchor + at.k as f64 / FINE;
        let bars = AGAINS[self.board.pick(p::AGAIN).min(AGAINS.len() - 1)];
        let from = match bars {
            0 => 0.0,
            // A hair in, so that the first of the bars is not the last of the
            // ones before.
            n => self.beats.stretch(straight + 1e-6, n),
        };
        ((straight - from) * FINE).round() as i64
    }

    /// How long a slice is at a place, in beats.
    pub fn division(&self, at: Place) -> f64 {
        let beat = self.beat(at);
        let chop = self.board.get(p::CHOP) + self.moved(Dest::Chop, beat, self.key(at));
        let bar = self.beats.bar_at(beat).long;
        let mut d = chop_beats(chop, self.board.pick(p::FEEL), bar);
        while self.beats.samples(d) > self.longest {
            d *= 0.5;
        }
        d
    }

    /// The step of the pattern a place is in, and when, in straight beats, the
    /// first of the steps it is tied to began.
    fn step(&self, at: Place) -> (usize, f64) {
        let straight = at.anchor + at.k as f64 / FINE;
        let long = step_beats(self.board.get(p::STEP));
        let count = self.board.pick(p::STEPS).clamp(1, STEPS);
        let whole = (straight / long + 1e-6).floor();
        let n = (whole as i64).rem_euclid(count as i64) as usize;
        let head = self.pattern.head(n, count);
        (head, (whole - (n - head) as f64) * long)
    }

    /// The step of the pattern `beat` is in.
    pub fn step_at(&self, beat: f64) -> usize {
        let count = self.board.pick(p::STEPS).clamp(1, STEPS) as i64;
        let place = self.place(beat);
        let straight = place.anchor + place.k as f64 / FINE;
        let whole = straight / step_beats(self.board.get(p::STEP)) + 1e-6;
        (whole.floor() as i64).rem_euclid(count) as usize
    }

    /// Whether a slice begins here.
    pub fn begins(&self, at: Place) -> bool {
        let whole = |x: f64| (x - x.round()).abs() < 1e-5;
        if !self.drawn() {
            return at.k == 0 || whole(at.k as f64 / FINE / self.division(at));
        }
        let (_, from) = self.step(at);
        let into = at.anchor + at.k as f64 / FINE - from;
        whole(into / self.division(at))
    }

    /// Where the slice that `beat` is in began.
    pub fn slice_at(&self, beat: f64) -> Place {
        let mut at = self.place(beat);
        // No slice is longer than a bar, and a bar no longer than this.
        for _ in 0..64 * 192 {
            if self.begins(at) {
                break;
            }
            at = self.before(at);
        }
        at
    }

    /// Where the next one after `at` begins, as things are set now.
    pub fn next(&self, at: Place) -> Place {
        let mut to = self.after(at);
        for _ in 0..64 * 192 {
            if self.begins(to) {
                break;
            }
            to = self.after(to);
        }
        to
    }

    /// The slice that begins at `at`.
    pub fn slice(&self, at: Place) -> Slice {
        let beat = self.beat(at);
        let key = self.key(at);
        let (kind, amount) = match self.drawn() {
            true => self.drawn_at(at, beat, key),
            false => self.drawn_by_lot(beat, key),
        };
        Slice {
            beat,
            beats: (self.beat(self.next(at)) - beat).max(1e-6),
            kind,
            amount,
            key,
        }
    }

    fn drawn_at(&self, at: Place, beat: f64, key: i64) -> (Kind, f32) {
        let step = self.pattern.steps[self.step(at).0];
        let kept = self.board.get(p::KEPT);
        if chance(self.seed(), key, ask::WHETHER) >= kept {
            return (Kind::Nothing, 0.0);
        }
        let by = self.moved(Dest::Amount, beat, key);
        (step.kind, (step.amount + by).clamp(0.0, 1.0))
    }

    fn drawn_by_lot(&self, beat: f64, key: i64) -> (Kind, f32) {
        let ask = |what: u64| chance(self.seed(), key, what);
        let density = self.board.get(p::DENSITY) + self.moved(Dest::Density, beat, key);
        let weight = |k: Kind| match k {
            Kind::Nothing => 0.0,
            k => self.board.get(p::weight(k)),
        };
        let sum: f32 = Kind::ALL.into_iter().map(weight).sum();
        if ask(ask::WHETHER) >= density || sum <= 0.0 {
            return (Kind::Nothing, 0.0);
        }
        let mut left = ask(ask::WHICH) * sum;
        let mut kind = Kind::Nothing;
        for k in Kind::ALL {
            let w = weight(k);
            if w > 0.0 {
                kind = k;
                left -= w;
            }
            if left < 0.0 {
                break;
            }
        }
        let vary = self.board.get(p::VARY) * (2.0 * ask(ask::AMOUNT) - 1.0);
        let by = self.board.get(p::AMOUNT) + self.moved(Dest::Amount, beat, key) + vary;
        let by = by.clamp(0.0, 1.0);
        let amount = match (kind.both_ways(), ask(ask::SIDE) < 0.5) {
            (true, true) => 0.5 - 0.5 * by,
            (true, false) => 0.5 + 0.5 * by,
            _ => by,
        };
        (kind, amount)
    }

    /// How far something is moved for a slice.
    pub fn moved_for(&self, to: Dest, slice: &Slice) -> f32 {
        self.moved(to, slice.beat, slice.key)
    }
}

#[cfg(test)]
mod tests {
    use super::super::params::infos;
    use super::*;
    use applause_plugin::SongPosition;

    struct Rig {
        board: Board,
        beats: Beats,
        moves: Moves,
        pattern: Pattern,
    }

    fn rig(sets: &[(u32, f32)], meter: (u16, u16)) -> Rig {
        let mut board = Board::new(infos());
        for &(id, v) in sets {
            board.set(id, v);
        }
        let mut moves = Moves::new();
        moves.set(&board, 48_000.0, 32.0);
        let mut beats = Beats::new(48_000.0);
        beats.hear(
            0,
            &SongPosition {
                frame: 0,
                playing: true,
                recording: false,
                sample: 0,
                beat: 0.0,
                tempo: 120.0,
                meter,
                bar: 0,
                bar_start: 0.0,
                looping: None,
            },
        );
        Rig {
            board,
            beats,
            moves,
            pattern: Pattern::empty(),
        }
    }

    impl Rig {
        fn grid(&self) -> Grid<'_> {
            Grid {
                board: &self.board,
                beats: &self.beats,
                moves: &self.moves,
                pattern: &self.pattern,
                now: 0,
                rate: 48_000.0,
                longest: 200_000.0,
            }
        }

        /// The first beats slices begin on.
        fn first(&self, n: usize) -> Vec<f64> {
            let g = self.grid();
            let mut at = g.slice_at(0.0);
            (0..n)
                .map(|_| {
                    let beat = g.beat(at);
                    at = g.next(at);
                    (beat * 1e6).round() / 1e6
                })
                .collect()
        }
    }

    #[test]
    fn a_length_that_does_not_fit_the_bar_starts_over_with_it() {
        let r = rig(&[(p::CHOP, 2.0), (p::FEEL, 2.0)], (4, 4));
        assert_eq!(r.first(6), [0.0, 1.5, 3.0, 4.0, 5.5, 7.0]);
        let r = rig(&[(p::CHOP, 2.0), (p::FEEL, 2.0), (p::ALIGN, 1.0)], (4, 4));
        assert_eq!(r.first(7), [0.0, 1.5, 3.0, 4.5, 6.0, 7.5, 8.0]);
        let r = rig(&[(p::CHOP, 0.0)], (7, 8));
        assert_eq!(r.first(3), [0.0, 3.5, 7.0]);
    }

    #[test]
    fn swing_puts_every_second_one_late_and_leaves_the_beat() {
        let r = rig(&[(p::CHOP, 4.0), (p::SWING, 1.0)], (4, 4));
        assert_eq!(r.first(5), [0.0, 0.375, 0.5, 0.875, 1.0]);
        let r = rig(
            &[(p::CHOP, 3.0), (p::SWING, 0.5), (p::SWING_OF, 1.0)],
            (4, 4),
        );
        assert_eq!(r.first(4), [0.0, 0.625, 1.0, 1.625]);
        // And a place is found again from its beat.
        let g = r.grid();
        for k in 0..700 {
            let at = Place { anchor: 4.0, k };
            assert_eq!(g.place(g.beat(at)), at);
        }
    }

    #[test]
    fn a_swept_chop_cuts_where_each_length_would_have() {
        // An LFO falling over a bar, from slices of a half to ones of a 1/32.
        let sets = [
            (p::CHOP, 3.0),
            (p::LFO_SHAPE, 2.0),
            (p::LFO_ROUND, 8.0),
            (p::source(0), 1.0),
            (p::dest(0), 0.0),
            (p::amount(0), 2.0 / 7.0),
        ];
        let r = rig(&sets, (4, 4));
        let at = r.first(40);
        let gaps: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
        let n = at.iter().position(|b| *b == 4.0).expect("the bar line");
        assert!(gaps[0] > 0.9, "{gaps:?}");
        assert!(gaps[n - 1] < 0.13, "{gaps:?}");
        assert!(
            gaps[..n].windows(2).all(|w| w[1] <= w[0] + 1e-9),
            "{gaps:?}"
        );
        // The next bar is the same, and so is it reached from anywhere.
        assert_eq!(at[n + 1], 4.0 + at[1]);
        let g = r.grid();
        for k in 0..400 {
            let beat = 4.0 + k as f64 * 0.01;
            let from = g.beat(g.slice_at(beat));
            let last = at.iter().rev().find(|b| **b <= beat + 1e-6).unwrap();
            assert!((from - last).abs() < 1e-5, "{beat}: {from} and {last}");
        }
    }

    #[test]
    fn steps_that_are_tied_are_one_slice_and_chop_cuts_it() {
        let mut r = rig(&[(p::MODE, 1.0), (p::CHOP, 0.0), (p::STEPS, 8.0)], (4, 4));
        for n in [1, 2, 3, 6] {
            r.pattern.steps[n].tied = true;
        }
        assert_eq!(r.first(5), [0.0, 1.0, 1.25, 1.75, 2.0]);
        r.board.set(p::CHOP, 3.0);
        assert_eq!(r.first(5), [0.0, 0.5, 1.0, 1.25, 1.75]);
    }

    #[test]
    fn what_is_done_comes_out_as_often_as_it_is_set() {
        let sets = [
            (p::DENSITY, 0.6),
            (p::weight(Kind::Reverse), 1.0),
            (p::weight(Kind::Repeat), 0.5),
            (p::weight(Kind::Shuffle), 0.0),
            (p::weight(Kind::Crush), 0.25),
            (p::weight(Kind::Pan), 0.25),
        ];
        let r = rig(&sets, (4, 4));
        let g = r.grid();
        let mut count = [0usize; 16];
        let mut at = g.slice_at(0.0);
        let n = 20_000;
        for _ in 0..n {
            count[g.slice(at).kind as usize] += 1;
            at = g.next(at);
        }
        let part = |k: Kind| count[k as usize] as f32 / n as f32;
        for (kind, want) in [
            (Kind::Nothing, 0.4),
            (Kind::Reverse, 0.3),
            (Kind::Repeat, 0.15),
            (Kind::Shuffle, 0.0),
            (Kind::Crush, 0.075),
            (Kind::Pan, 0.075),
            (Kind::Silence, 0.0),
        ] {
            let got = part(kind);
            assert!((got - want).abs() < 0.012, "{kind:?}: {got} for {want}");
        }
    }

    #[test]
    fn chance_can_come_round_again() {
        let r = rig(&[(p::AGAIN, 2.0), (p::CHOP, 4.0)], (4, 4));
        let g = r.grid();
        let kind = |beat: f64| {
            let s = g.slice(g.slice_at(beat));
            (s.kind, s.amount)
        };
        let bar = |b: usize| (0..16).map(move |k| b as f64 * 4.0 + k as f64 * 0.25);
        let of = |b: usize| bar(b).map(kind).collect::<Vec<_>>();
        assert_eq!(of(0), of(2));
        assert_eq!(of(1), of(5));
        assert_ne!(of(0), of(1));
    }

    #[test]
    fn a_length_is_called_what_it_is() {
        for feel in 0..4 {
            for third in 0..=21 {
                let chop = third as f32 / 3.0;
                let name = chop_name(chop, feel);
                let beats = chop_beats(chop, feel, 4.0);
                let bare = name.trim_end_matches(['T', '.']);
                let said = match bare {
                    "1 bar" => 4.0,
                    n => 4.0 / n[2..].parse::<f64>().unwrap(),
                };
                let said = match name.chars().last() {
                    Some('T') => said * 2.0 / 3.0,
                    Some('.') => said * 1.5,
                    _ => said,
                };
                assert!((said - beats).abs() < 1e-9, "{name}: {beats}");
                let fine = beats * FINE;
                assert!((fine - fine.round()).abs() < 1e-9, "{name} is off the grid");
            }
        }
    }
}
