//! The operators held against the plain ones of [`super::plain`], by every path
//! there is, in sound and in time.

use super::kernel::*;
use super::params::*;
use super::plain;
use super::plan::Plan;
use crate::parts::tables;
use crate::parts::wide::Path;

const N: usize = 32;

struct Chance(u64);

impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn part(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Some notes, and what is to be done with them.
struct Patch {
    plan: Plan,
    common: Common,
    notes: Vec<Note>,
    states: Vec<[State; UNISON]>,
    strands: Vec<Strand>,
}

/// `loops` is whether an operator may be pushed by itself or by a later one.
fn patch(c: &mut Chance, notes: usize, copies: usize, loops: bool, tables: bool) -> Patch {
    let mut into = [0u8; OPS];
    let mut cells = [0.0; OPS * OPS];
    for to in 0..OPS {
        for from in 0..OPS {
            if (loops || from > to) && c.part() < 0.25 {
                into[to] |= 1 << from;
                // A loop pushed harder than this is chaos, where a rounding is
                // a different sound a moment later.
                let most = if loops { 0.12 } else { 0.6 };
                cells[to * OPS + from] = (c.part() - 0.5) * most;
            }
        }
    }
    let plan = Plan::new(into, 0xff, c.next() as u8 | 1);
    let common = Common {
        modes: std::array::from_fn(|_| match c.part() {
            x if x < 0.6 => Mode::Phase,
            _ => Mode::at(c.part() * 4.0),
        }),
        banks: std::array::from_fn(|_| {
            let n = c.next() as usize % tables::LIST.len();
            (tables && c.part() < 0.6).then(|| tables::bank(n))
        }),
        wide: c.part() < 0.5,
    };
    let note = |c: &mut Chance| {
        let base = 0.0005 + 0.004 * c.part();
        let mut note = Note {
            step: std::array::from_fn(|_| base * (1.0 + (c.part() * 5.0).floor())),
            apart: std::array::from_fn(|_| 1.0 + 0.01 * c.part()),
            ..Note::default()
        };
        note.cells.stand(cells);
        note.level.stand(std::array::from_fn(|_| c.part()));
        note.place.stand(std::array::from_fn(|_| c.part()));
        note.sides.iter_mut().for_each(|s| s.stand([c.part(); OPS]));
        note
    };
    let strand = |note: usize, copy: usize| Strand {
        note: note as u8,
        copy: copy as u8,
        into: 0,
    };
    let strands = (0..notes).flat_map(|n| (0..copies).map(move |k| strand(n, k)));
    Patch {
        plan,
        common,
        strands: strands.collect(),
        notes: (0..notes).map(|_| note(c)).collect(),
        states: vec![[State::default(); UNISON]; notes],
    }
}

impl Patch {
    /// Everything that can move goes somewhere else by the end of the next
    /// tick; in the tables, up to half of `slides` of the way through.
    fn stir(&mut self, c: &mut Chance, slides: f32) {
        for note in &mut self.notes {
            let near = |x: f32, c: &mut Chance| (x + 0.1 * (c.part() - 0.5)).clamp(0.0, 1.0);
            note.level.go(note.level.to.map(|x| near(x, c)));
            note.place.go(note
                .place
                .to
                .map(|x| (x + slides * (c.part() - 0.5)).clamp(0.0, 1.0)));
            let by = 1.0 + 0.1 * (c.part() - 0.5);
            note.cells.go(note.cells.to.map(|x| x * by));
            note.sides[0].go(note.sides[0].to);
            note.sides[1].go(note.sides[1].to.map(|x| near(x, c)));
        }
    }

    fn run(&mut self, path: Option<Path>, desk: &mut Desk, sum: &mut [[Line; 2]]) {
        let (plan, common) = (&self.plan, &self.common);
        let (notes, states) = (&mut self.notes[..], &mut self.states[..]);
        match path {
            Some(path) => work(
                path,
                plan,
                common,
                notes,
                states,
                &self.strands,
                N,
                desk,
                sum,
            ),
            None => {
                let speeds: Vec<_> = notes.iter().map(|n| n.fastest).collect();
                plain::work(plan, common, notes, states, &self.strands, N, &speeds, sum);
            }
        }
    }

    /// Three hundred ticks, the first of which begins late.
    fn sound(mut self, path: Option<Path>, c: u64) -> Vec<f32> {
        let mut out = Vec::new();
        let mut c = Chance(c);
        let mut desk = Box::<Desk>::default();
        for tick in 0..100 {
            let start = if tick == 0 { 13 } else { 0 };
            self.notes.iter_mut().for_each(|n| n.start = start);
            let mut sum = [[[0.0; LONGEST]; 2]];
            self.run(path, &mut desk, &mut sum);
            out.extend(sum[0].iter().flat_map(|side| &side[..N]));
            self.stir(&mut c, 0.1);
        }
        out
    }
}

fn copied(p: &Patch) -> Patch {
    Patch {
        plan: p.plan,
        common: p.common,
        notes: p.notes.clone(),
        states: p.states.clone(),
        strands: p.strands.clone(),
    }
}

#[test]
fn every_path_gives_the_same_bits_whatever_the_patch() {
    let mut c = Chance(77);
    for k in 0..120 {
        let notes = 1 + k % 11;
        let p = patch(&mut c, notes, 1 + k % 3, true, k % 2 == 0);
        let runs = Path::all().into_iter().map(|path| {
            let out = copied(&p).sound(Some(path), 5);
            out.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        });
        let runs: Vec<_> = runs.collect();
        assert!(runs.windows(2).all(|w| w[0] == w[1]), "patch {k}");
        assert!(runs[0].iter().all(|x| f32::from_bits(*x).is_finite()));
    }
}

/// How far below the sound the difference between two is, in dB.
fn apart(a: &[f32], b: &[f32]) -> f64 {
    let power = |x: &mut dyn Iterator<Item = f64>| x.map(|x| x * x).sum::<f64>();
    let off = power(&mut a.iter().zip(b).map(|(a, b)| f64::from(a - b)));
    let all = power(&mut b.iter().map(|b| f64::from(*b)));
    10.0 * (off.max(1e-30) / all.max(1e-12)).log10()
}

#[test]
fn it_is_the_same_sound_as_the_operators_written_down_plainly() {
    let mut c = Chance(3);
    let mut worst = [-200.0f64; 3];
    let mut desk = Box::<Desk>::default();
    for k in 0..200 {
        let (loops, tables) = (k % 2 == 1, k % 4 >= 2);
        let mut fast = patch(&mut c, 1 + k % 5, 1, loops, tables);
        let mut slow = copied(&fast);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for tick in 0..20 {
            let start = if tick == 0 { 13 } else { 0 };
            let mut sums = [[[0.0; LONGEST]; 2]; 2];
            let (one, two) = sums.split_at_mut(1);
            for p in [&mut fast, &mut slow] {
                p.notes.iter_mut().for_each(|n| n.start = start);
            }
            // Those in a loop go by how fast they went before this tick.
            let mut speeds: Vec<_> = fast.notes.iter().map(|n| n.fastest).collect();
            fast.run(Some(Path::best()), &mut desk, one);
            for (speeds, now) in speeds.iter_mut().zip(&fast.notes) {
                for op in (0..OPS).filter(|op| fast.plan.around[*op] == 0) {
                    speeds[op] = now.fastest[op];
                }
            }
            let Patch {
                plan,
                common,
                notes,
                states,
                strands,
            } = &mut slow;
            plain::work(plan, common, notes, states, strands, N, &speeds, two);
            a.extend(one[0].iter().flat_map(|side| &side[..N]));
            b.extend(two[0].iter().flat_map(|side| &side[..N]));
            let to = c.next();
            // Eight samples are read from the two frames the first of them is
            // between, so where the place in a table moves the two differ.
            let slides = if k % 8 >= 4 { 0.02 } else { 0.0 };
            fast.stir(&mut Chance(to), slides);
            slow.stir(&mut Chance(to), slides);
        }
        let db = apart(&a, &b);
        let (which, most) = match (tables, k % 8 >= 4) {
            (false, _) => (0, -75.0),
            (true, false) => (1, -85.0),
            (true, true) => (2, -50.0),
        };
        worst[which] = worst[which].max(db);
        assert!(db < most, "patch {k}: {db:.1} dB");
    }
    println!("sines, tables, tables on the move: {worst:.1?} dB");
}

/// Nanoseconds for a sample of an operator.
fn time(mut p: Patch, path: Option<Path>) -> f64 {
    let mut desk = Box::<Desk>::default();
    let mut sum = [[[0.0; LONGEST]; 2]];
    let mut best = f64::MAX;
    let ops = p.plan.used.count_ones() as usize * p.strands.len();
    for _ in 0..40 {
        let began = std::time::Instant::now();
        for _ in 0..200 {
            p.run(path, &mut desk, &mut sum);
        }
        let ns = began.elapsed().as_nanos() as f64;
        best = best.min(ns / (200 * N * ops) as f64);
    }
    std::hint::black_box(&sum);
    best
}

#[test]
#[ignore = "a measurement"]
fn what_an_operator_costs() {
    let cells = |all: &[(usize, usize)]| {
        let mut into = [0u8; OPS];
        let mut cells = [0.0; OPS * OPS];
        for (from, to) in all {
            into[to - 1] |= 1 << (from - 1);
            cells[(to - 1) * OPS + from - 1] = 0.2;
        }
        (into, cells)
    };
    let stacks = [(2, 1), (4, 3), (6, 5), (8, 7)];
    let fed: Vec<_> = stacks
        .iter()
        .copied()
        .chain((1..=8).map(|n| (n, n)))
        .collect();
    let ring: Vec<_> = (1..=8).map(|n| (n, n % 8 + 1)).collect();
    let full: Vec<_> = (0..64).map(|k| (k / 8 + 1, k % 8 + 1)).collect();
    println!("nanoseconds for an operator's sample: 1 note, 8 notes");
    for (name, all) in [
        ("eight alone", &[][..]),
        ("four pairs", &stacks[..]),
        ("four pairs, all fed back", &fed),
        ("a ring of eight", &ring),
        ("everybody pushes everybody", &full),
    ] {
        for table in [None, Some(2usize)] {
            for path in [None].into_iter().chain(Path::all().into_iter().map(Some)) {
                let each = [1, 8].map(|notes| {
                    let mut c = Chance(5);
                    let mut p = patch(&mut c, notes, 1, false, false);
                    let (into, cells) = cells(all);
                    let heard = if all.len() == 4 || all.len() == 12 {
                        0b0101_0101
                    } else {
                        0xff
                    };
                    p.plan = Plan::new(into, 0xff, heard);
                    p.common.modes = [Mode::Phase; OPS];
                    p.common.wide = false;
                    p.common.banks = [table.map(tables::bank); OPS];
                    p.notes.iter_mut().for_each(|n| n.cells.stand(cells));
                    time(p, path)
                });
                let table = if table.is_some() { "tables" } else { "sines" };
                let path = path.map_or("plain".into(), |p| format!("{p:?}"));
                println!("{name:28}{table:8}{path:8}{:7.2}{:7.2}", each[0], each[1]);
            }
        }
    }
}
