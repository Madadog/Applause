//! **Reading a recording between its samples**, at any speed.
//!
//! What lies between two samples is a sum over those around it, each times a
//! point of a [`Kernel`]. The points are worked out once for [`PLACES`] places
//! between two samples, and a place between those is a straight line between the
//! two nearest, which is out by less than -94 dB at the very top of the band.
//!
//! **What a kernel lets through** is given outright, as how much of each of a few
//! frequencies: the kernel is the few cosines that say that and nothing else
//! (L. R. Rabiner, B. Gold and C. A. McGonegal, "An approach to the approximation
//! problem for nonrecursive digital filters", 1970). Those in the middle of the
//! slope are fitted so that the worst of what should not be there is as far
//! down as it can be; a sinc under a window spends half of its length on being
//! flat to a ten-thousandth of a decibel, which nobody asked for. Twenty-four
//! samples do what a Kaiser window needs thirty-two for. See
//! `notes/reading.md`. Which kernels somebody can choose from is
//! [`care`](super::care)'s to say.
//!
//! **Read faster than it was recorded**, a sound has harmonics there is no room
//! for, and they would fold back down as other notes. So there the kernel is
//! that much longer, and lets through that much less ([`Kernel::new`]'s `up`).
//! Past an octave it is cheaper to read a copy at half the rate.
//!
//! **Places are counted in whole numbers** of a sample's 2³²th ([`place`]), so
//! the next is one addition from the last, which a processor does in one step
//! where it takes four over a fraction. That is why reading more carefully costs
//! so little here: the sums are eight at a time, and most of what a sample
//! cost was finding out where to read it.
//!
//! What a sound pushes its own pitch with ([`read_itself`]) has to wait for each
//! sample before it knows where the next is.

use std::f64::consts::TAU;

use super::wide::{exp2, on_path, Eight, Loops, Path};

/// The places between two samples a kernel is worked out for.
pub const PLACES: usize = 256;

/// The most samples read at once.
pub const SPAN: usize = 32;

/// What sixteen samples let through at each sixteenth of the rate: flat to 0.395
/// of it within 0.14 dB (17.4 kHz at 44.1 kHz) and what is false 68 dB down.
pub const SHORT: ([f64; 11], usize) = (
    [
        1.0,
        1.010001783,
        1.013220688,
        1.000225549,
        1.015954398,
        1.000523683,
        1.015926503,
        0.830344523,
        0.331239117,
        0.034930122,
        -0.000315045,
    ],
    16,
);

/// Twenty-four: flat to 0.41 (18.1 kHz) within 0.03 dB, and what is false 81 dB
/// down, and more than 90 for most of it.
pub const MIDDLING: ([f64; 15], usize) = (
    [
        1.0,
        1.003103841,
        1.000928253,
        1.001611014,
        1.002451301,
        1.000408539,
        1.003223132,
        1.000029842,
        1.003346992,
        1.000196170,
        0.993240926,
        0.787020092,
        0.343015443,
        0.054540596,
        0.000704048,
    ],
    24,
);

/// Thirty-two: flat to 0.425 (18.7 kHz) within 0.02 dB, and what is false 95 dB
/// down.
pub const LONG: ([f64; 20], usize) = (
    [
        1.0,
        1.001929270,
        1.000163614,
        1.001602190,
        1.000609067,
        1.001093160,
        1.001144075,
        1.000575538,
        1.001596403,
        1.000220276,
        1.001838872,
        1.000102528,
        1.001802699,
        1.000726256,
        0.980574228,
        0.746524299,
        0.316042820,
        0.052235497,
        0.001253031,
        0.000015798,
    ],
    32,
);

/// Eight, that let through less the higher it is: 1.4 dB less at an eighth of the
/// rate, 5 at a quarter and 12 at three eighths. What is false is 54 dB under what
/// it is made of, and further than that under 18 kHz.
pub const SOFT: ([f64; 6], usize) = ([1.0, 0.847338, 0.572419, 0.242808, 0.027212, -0.000202], 8);

/// What each of the samples around a place counts for, at each of the places
/// between two samples.
pub struct Kernel {
    /// Rows of so many eights.
    eights: usize,
    rows: Vec<[f32; 8]>,
}

impl Kernel {
    /// One that lets through `passes[k]` of the `k`th of `taps` equal parts of the
    /// rate, for what is read up to `up` samples at a time. Allocates.
    pub fn new((passes, taps): (&[f64], usize), up: f64) -> Self {
        let up = up.max(1.0);
        let wide = taps as f64 * up;
        let eights = (wide / 8.0 - 1e-9).ceil() as usize;
        // The cosines of once round, twice round and so on, each from the two
        // after it (Clenshaw's sum).
        let at = |x: f64| -> f64 {
            let turn = (TAU * x / wide).cos();
            let (mut next, mut after) = (0.0, 0.0);
            for h in passes[1..].iter().rev() {
                (next, after) = (h + 2.0 * turn * next - after, next);
            }
            passes[0] + 2.0 * (turn * next - after)
        };
        Self::of(eights, |x| match x.abs() < wide / 2.0 {
            true => at(x),
            false => 0.0,
        })
    }

    /// A straight line from each sample to the next, and for what is read up to
    /// `up` samples at a time one that is that much longer. Allocates.
    pub fn lines(up: f64) -> Self {
        let up = up.max(1.0);
        let eights = (up / 4.0 - 1e-9).ceil() as usize;
        Self::of(eights, |x| (1.0 - x.abs() / up).max(0.0))
    }

    /// Rows of so many eights, of what `at` says a sample counts for that far off.
    fn of(eights: usize, at: impl Fn(f64) -> f64) -> Self {
        let half = (eights * 4) as f64;
        let mut rows = Vec::with_capacity((PLACES + 1) * eights);
        let mut row = vec![0.0f64; 8 * eights];
        for place in 0..=PLACES {
            let between = place as f64 / PLACES as f64;
            for (k, r) in row.iter_mut().enumerate() {
                *r = at(k as f64 - (half - 1.0) - between);
            }
            // As loud at every place between two samples: what is steady stays
            // steady.
            let sum: f64 = row.iter().sum();
            let row = row.as_chunks::<8>().0.iter();
            rows.extend(row.map(|r| r.map(|r| (r / sum) as f32)));
        }
        Self { eights, rows }
    }

    /// Whichever sample was last: what the first samplers did.
    pub fn held() -> Self {
        let mut row = [0.0; 8];
        row[3] = 1.0;
        Self {
            eights: 1,
            rows: vec![row; PLACES + 1],
        }
    }

    /// How many samples it looks at.
    pub fn taps(&self) -> usize {
        8 * self.eights
    }
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Kernel of {}", self.taps())
    }
}

/// Where to read from, and how fast.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// In samples from the beginning of what is read.
    pub at: f64,
    pub step: f64,
    /// How much longer each step is than the one before.
    pub more: f64,
}

/// A sample, as places are counted.
const SAMPLE: f64 = 4_294_967_296.0;

/// A place, as places are counted: whole numbers of a sample's 2³²th, which is
/// room for twelve hours at 48 kHz.
#[inline(always)]
pub fn place(at: f64) -> i64 {
    (at * SAMPLE) as i64
}

/// What is read: one or two channels. Before and after what there is, is
/// silence.
#[derive(Clone, Copy)]
pub struct Sound<'a> {
    pub channels: [&'a [f32]; 2],
    /// Whether there are two; if not, nothing is said of the second.
    pub stereo: bool,
}

impl<'a> Sound<'a> {
    pub fn one(x: &'a [f32]) -> Self {
        Self {
            channels: [x, &[]],
            stereo: false,
        }
    }

    /// The samples there are to read.
    #[inline(always)]
    fn length(&self) -> usize {
        match self.stereo {
            true => self.channels[0].len().min(self.channels[1].len()),
            false => self.channels[0].len(),
        }
    }

    fn sides(&self) -> usize {
        1 + usize::from(self.stereo)
    }
}

/// Read `n` samples (at most [`SPAN`]) along `way`, and leave it at the next.
pub fn read(
    kernel: &Kernel,
    from: Sound,
    way: &mut Way,
    n: usize,
    out: &mut [[f32; SPAN]; 2],
    path: Path,
) {
    let steps = n as f64;
    // As it was recorded, on its samples: nothing to work out.
    if way.step == 1.0 && way.more == 0.0 && way.at == way.at.floor() {
        let first = way.at as i64;
        if first >= 0 && first as usize + n <= from.length() {
            let first = first as usize;
            for c in 0..from.sides() {
                out[c][..n].copy_from_slice(&from.channels[c][first..first + n]);
            }
            way.at += steps;
            return;
        }
    }
    let mut places = [0i64; SPAN];
    let (mut at, mut step, more) = (place(way.at), place(way.step), place(way.more));
    for p in &mut places[..n] {
        *p = at;
        at += step;
        step += more;
    }
    way.at += steps * way.step + way.more * (0.5 * steps * (steps - 1.0));
    way.step += steps * way.more;
    read_at(kernel, from, &places[..n], out, path);
}

/// Read a sample for each of `steps`, from `at` on; each says how far on the next
/// is, in the recording's own samples, of which there are `one` to a sample of what is
/// read. Gives how far on it is after the last.
pub fn read_along(
    kernel: &Kernel,
    from: Sound,
    (at, one): (f64, f64),
    steps: &[f32],
    out: &mut [[f32; SPAN]; 2],
    path: Path,
) -> f64 {
    let mut places = [0i64; SPAN];
    let by = 1.0 / one;
    let mut gone = 0.0;
    for (p, step) in places.iter_mut().zip(steps) {
        *p = place(at + gone * by);
        gone += f64::from(*step);
    }
    let n = steps.len().min(SPAN);
    read_at(kernel, from, &places[..n], out, path);
    gone
}

/// Read at each of `places` (at most [`SPAN`]), of which either none is further
/// back than the one before, or none further on.
pub fn read_at(
    kernel: &Kernel,
    from: Sound,
    places: &[i64],
    out: &mut [[f32; SPAN]; 2],
    path: Path,
) {
    debug_assert!(places.len() <= SPAN);
    let ends = [places.first(), places.last()];
    let inside = ends.iter().flatten().all(|p| inside(kernel, &from, **p));
    if inside {
        on_path!(
            path,
            sums(kernel: &Kernel, from: Sound, places: &[i64], out: &mut [[f32; SPAN]; 2])
        );
    } else {
        at_an_end(kernel, from, places, out);
    }
}

/// How a recording pushes its own pitch.
pub struct Itself<'a> {
    /// How far on the next sample would be from each if it did not.
    pub steps: &'a [f32],
    /// How many octaves faster one of it makes that, at each.
    pub far: &'a [f32],
    /// The most a step comes to.
    pub top: f32,
    /// What it came to at the sample before.
    pub last: f32,
}

/// The same for a recording that pushes its own pitch, both sides' mean: how far
/// on from each sample the next is waits for what the one before it was. So there
/// are two samples being worked out at any time, and not one.
pub fn read_itself(
    kernel: &Kernel,
    from: Sound,
    (at, one): (f64, f64),
    push: &mut Itself,
    out: &mut [[f32; SPAN]; 2],
    path: Path,
) -> f64 {
    let fine = (SAMPLE / one) as f32;
    let begun = place(at);
    let mut at = begun;
    let gone = &mut at;
    on_path!(
        path,
        itself(
            kernel: &Kernel,
            from: Sound,
            gone: &mut i64,
            fine: f32,
            push: &mut Itself,
            out: &mut [[f32; SPAN]; 2],
        )
    );
    (at - begun) as f64 / SAMPLE * one
}

#[inline(always)]
fn itself<E: Eight>(
    kernel: &Kernel,
    from: Sound,
    at: &mut i64,
    fine: f32,
    push: &mut Itself,
    out: &mut [[f32; SPAN]; 2],
) {
    let [left, right] = out;
    let sides = left.iter_mut().zip(right);
    for ((l, r), (step, far)) in sides.zip(push.steps.iter().zip(push.far)) {
        let [x, y] = match inside(kernel, &from, *at) {
            true => around::<E, true>(kernel, from, *at),
            false => around::<E, false>(kernel, from, *at),
        };
        [*l, *r, _, _] = E::sums([x, y, x, y]);
        let step = (step * exp2(far * push.last)).min(push.top);
        *at += (step * fine) as i64;
        push.last = if from.stereo { 0.5 * (*l + *r) } else { *l };
    }
}

/// Whether all that `kernel` reads at a place is there.
#[inline(always)]
fn inside(kernel: &Kernel, from: &Sound, place: i64) -> bool {
    let (whole, half) = (place >> 32, 4 * kernel.eights as i64);
    whole - half + 1 >= 0 && whole + half < from.length() as i64
}

#[inline(always)]
fn sums<E: Eight>(kernel: &Kernel, from: Sound, places: &[i64], out: &mut [[f32; SPAN]; 2]) {
    // The two are made apart, so that neither asks which it is for every sum.
    match from.stereo {
        true => {
            let stereo = true;
            fours::<E, true>(kernel, Sound { stereo, ..from }, places, out);
        }
        false => {
            let stereo = false;
            fours::<E, true>(kernel, Sound { stereo, ..from }, places, out);
        }
    }
}

/// One place at an end, or past it, or all of them: what there is of it.
#[cold]
fn at_an_end(kernel: &Kernel, from: Sound, places: &[i64], out: &mut [[f32; SPAN]; 2]) {
    fours::<Loops, false>(kernel, from, places, out);
}

/// Four places at a time, whose sums are added up together.
#[inline(always)]
fn fours<E: Eight, const IN: bool>(
    kernel: &Kernel,
    from: Sound,
    places: &[i64],
    out: &mut [[f32; SPAN]; 2],
) {
    let [left, right] = out;
    let to = left.chunks_mut(4).zip(right.chunks_mut(4));
    for (places, (l, r)) in places.chunks(4).zip(to) {
        let mut both = [[E::all(0.0); 4]; 2];
        for (k, place) in places.iter().enumerate() {
            [both[0][k], both[1][k]] = around::<E, IN>(kernel, from, *place);
        }
        let n = places.len();
        l[..n].copy_from_slice(&E::sums(both[0])[..n]);
        r[..n].copy_from_slice(&E::sums(both[1])[..n]);
    }
}

/// What is around a place on both sides, each times what it counts for, in eight
/// columns still to be added up. The second is nothing where there is one side.
/// `IN` promises that all of it is there.
#[inline(always)]
fn around<E: Eight, const IN: bool>(kernel: &Kernel, from: Sound, place: i64) -> [E; 2] {
    let eights = kernel.eights;
    let row = (place >> 24) as usize % PLACES;
    let part = E::all((place & 0xff_ffff) as i32 as f32 * (1.0 / 16_777_216.0));
    let first = (place >> 32) - 4 * eights as i64 + 1;
    let (a, b) = kernel.rows[row * eights..(row + 2) * eights].split_at(eights);
    let mut both = [E::all(0.0); 2];
    match IN {
        true => {
            let l = &from.channels[0][first as usize..][..8 * eights];
            let r = match from.stereo {
                true => &from.channels[1][first as usize..][..8 * eights],
                false => l,
            };
            let near = l.as_chunks::<8>().0.iter().zip(r.as_chunks::<8>().0);
            for ((a, b), (l, r)) in a.iter().zip(b).zip(near) {
                let a = E::of(a);
                let c = a + part * (E::of(b) - a);
                both[0] = both[0] + c * E::of(l);
                if from.stereo {
                    both[1] = both[1] + c * E::of(r);
                }
            }
        }
        false => {
            for (k, (a, b)) in a.iter().zip(b).enumerate() {
                let a = E::of(a);
                let c = a + part * (E::of(b) - a);
                let at = first + 8 * k as i64;
                for (sum, x) in both.iter_mut().zip(from.channels).take(from.sides()) {
                    *sum = *sum + c * E::of(&there(&x[..from.length()], at));
                }
            }
        }
    }
    both
}

/// Eight samples of `x` from `at` on, and nothing where there are none.
#[inline(always)]
fn there(x: &[f32], at: i64) -> [f32; 8] {
    std::array::from_fn(|t| {
        let i = usize::try_from(at + t as i64).ok();
        i.and_then(|i| x.get(i)).copied().unwrap_or(0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kernels() -> Vec<Kernel> {
        let mut all = vec![Kernel::held()];
        for up in [1.0, 1.3, 2.0, 5.1] {
            all.push(Kernel::new((&SHORT.0, SHORT.1), up));
            all.push(Kernel::new((&MIDDLING.0, MIDDLING.1), up));
            all.push(Kernel::new((&LONG.0, LONG.1), up));
            all.push(Kernel::new((&SOFT.0, SOFT.1), up));
            all.push(Kernel::lines(up));
        }
        all
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut seed = 0x9e37_79b9u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        (0..n).map(|_| next()).collect()
    }

    #[test]
    fn at_its_own_speed_a_recording_comes_out_bit_for_bit() {
        let x = noise(500);
        let from = Sound {
            channels: [&x, &x],
            stereo: true,
        };
        for kernel in kernels() {
            let mut way = Way {
                at: 40.0,
                step: 1.0,
                more: 0.0,
            };
            let mut out = [[0.0; SPAN]; 2];
            read(&kernel, from, &mut way, 32, &mut out, Path::best());
            assert_eq!(out[0], x[40..72]);
            assert_eq!(out[1], x[40..72]);
            assert_eq!(way.at, 72.0);
        }
    }

    #[test]
    fn every_way_of_adding_up_gives_the_same_bits() {
        let (l, r) = (noise(4_000), noise(4_001)[1..].to_vec());
        for (k, kernel) in kernels().iter().enumerate() {
            for (stereo, n) in [(false, 32), (true, 32), (true, 13)] {
                let go = |path: Path| {
                    let from = Sound {
                        channels: [&l, &r],
                        stereo,
                    };
                    let mut way = Way {
                        at: 200.3 + k as f64,
                        step: 0.37 + 0.13 * k as f64,
                        more: 1e-5,
                    };
                    let mut out = [[0.0; SPAN]; 2];
                    read(kernel, from, &mut way, n, &mut out, path);
                    let steps = [0.7; SPAN];
                    let mut push = Itself {
                        steps: &steps,
                        far: &[0.5; SPAN],
                        top: 4.0,
                        last: 0.1,
                    };
                    let mut itself = [[0.0; SPAN]; 2];
                    let gone =
                        read_itself(kernel, from, (300.6, 1.0), &mut push, &mut itself, path);
                    let bits = |x: [[f32; SPAN]; 2]| x.map(|c| c.map(f32::to_bits));
                    (bits(out), bits(itself), gone.to_bits())
                };
                let plain = go(Path::Plain);
                for path in Path::all() {
                    assert!(go(path) == plain, "{k} {path:?}");
                }
            }
        }
    }

    #[test]
    fn past_either_end_is_silence_and_the_middle_does_not_know() {
        let x = noise(100);
        let kernel = Kernel::new((&LONG.0, LONG.1), 1.5);
        let mut padded = vec![0.0; 300];
        padded[100..200].copy_from_slice(&x);
        for step in [0.77, -1.2] {
            for at in [-80.0, -40.0, -3.7, 20.2, 70.9, 99.5, 130.0, 170.0] {
                let go = |x: &[f32], at: f64, path: Path| {
                    let mut out = [[0.0; SPAN]; 2];
                    let mut way = Way {
                        at,
                        step,
                        more: 0.0,
                    };
                    read(&kernel, Sound::one(x), &mut way, 9, &mut out, path);
                    out[0]
                };
                let (a, b) = (
                    go(&x, at, Path::best()),
                    go(&padded, at + 100.0, Path::best()),
                );
                for (a, b) in a.iter().zip(b) {
                    assert!((a - b).abs() < 1e-5, "{at}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_way_goes_as_far_as_its_steps_come_to() {
        let x = noise(200);
        let kernel = Kernel::held();
        let mut way = Way {
            at: 50.0,
            step: 0.5,
            more: 0.25,
        };
        let mut out = [[0.0; SPAN]; 2];
        read(&kernel, Sound::one(&x), &mut way, 5, &mut out, Path::best());
        let at = [50.0, 50.5, 51.25, 52.25, 53.5];
        assert_eq!(out[0][..5], at.map(|at: f64| x[at as usize]));
        assert_eq!((way.at, way.step), (55.0, 1.75));
    }

    #[test]
    fn what_is_let_through_is_flat_and_the_rest_is_as_far_down_as_it_says() {
        // The kernel at every place is one long one, looked at at any frequency.
        let through = |kernel: &Kernel, hz: f64| {
            let (mut re, mut taps) = (0.0, kernel.taps());
            for place in 0..PLACES {
                let row = kernel.rows[place * kernel.eights..][..kernel.eights].iter();
                for (k, r) in row.flatten().enumerate() {
                    let x = k as f64 - (taps / 2 - 1) as f64 - place as f64 / PLACES as f64;
                    re += f64::from(*r) * (TAU * hz * x).cos();
                }
            }
            taps = PLACES;
            20.0 * (re / taps as f64).abs().max(1e-9).log10()
        };
        let all = [
            (&SHORT.0[..], SHORT.1, 0.395, 0.15, -67.0),
            (&MIDDLING.0[..], MIDDLING.1, 0.41, 0.04, -81.0),
            (&LONG.0[..], LONG.1, 0.425, 0.02, -95.0),
        ];
        for (passes, taps, top, flat, down) in all {
            for up in [1.0, 1.5, 2.0] {
                let kernel = Kernel::new((passes, taps), up);
                for k in 0..=20 {
                    let hz = top * f64::from(k) / 20.0;
                    let db = through(&kernel, hz / up);
                    assert!(db.abs() < flat, "{taps}, {up}: {db} dB at {hz}");
                }
                for k in 0..200 {
                    let hz = 1.0 - top + 0.01 * f64::from(k);
                    let db = through(&kernel, hz / up);
                    assert!(db < down, "{taps}, {up}: {db} dB at {hz}");
                }
            }
        }
    }
}
