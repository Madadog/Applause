//! **A line of sound, written once and read anywhere** between its samples, by as
//! many as like and at whatever speed: delays that move, choruses, flangers,
//! grains, tapes.
//!
//! A reading between samples has two things to do: keep out what was not there,
//! and not dull what was. With four samples to do both in, it does neither:
//! the cubic through them is 1.7 dB down at 15 kHz when it reads half way
//! between two samples and not at all when it reads on one, so that what moves
//! also flutters, and what goes round is dulled again every time.
//!
//! So here the two are parted. **The reading only keeps out** ([`weights`]). It is
//! dull, by 1 dB at 5 kHz and 16 at 18, but by the same wherever it reads. **What
//! it takes off is put on beforehand** ([`Lift`]), once, as the sound is written.
//! Together they are flat within 0.02 dB to 18 kHz at 44.1 kHz while they move,
//! and within 0.2 wherever they stand, for as much work a reading as the cubic
//! is; and what was not there is 38 dB down at 15 kHz where the cubic leaves
//! 15.
//!
//! **A line may be fed back to itself** if at least a hundredth is lost each
//! time round: nothing comes out more than that much louder than it went in,
//! at any frequency.
//!
//! What is written can be read [`LATE`] samples later. Nothing nearer than
//! that can be asked for: a flanger that closes up to nothing has to read the
//! last few samples some other way.
//!
//! The same is done for pictures (P. Thévenaz, T. Blu and M. Unser,
//! "Interpolation revisited", 2000), and for sound recorded at twice the rate by
//! O. Niemitalo ("Polynomial interpolators for high-quality resampling of
//! oversampled audio", 2001). The numbers here are for sound at its own rate: see
//! `notes/reading.md`.

/// How many samples it takes for what is written to be there to be read.
pub const LATE: usize = 8;

/// The filter from its middle outwards: one over what [`weights`] let through, up
/// to 0.408 of the rate, and nothing in particular above. It comes to one.
const LIFT: [f32; LATE + 1] = [
    3.507_652_6,
    -1.931_794_4,
    1.044_772_9,
    -0.565_104_2,
    0.299_317_9,
    -0.150_962_0,
    0.069_795_0,
    -0.027_668_1,
    0.007_816_7,
];

/// What [`weights`] are in powers of how far a place is from half way: the first
/// and third that make them, and the second and fourth. They are the same from
/// either side.
pub(crate) const EVEN: [[f32; 4]; 2] = [
    [0.064_384_15, 0.435_615_85, 0.435_615_85, 0.064_384_15],
    [0.215_526_29, -0.215_526_29, -0.215_526_29, 0.215_526_29],
];
pub(crate) const ODD: [[f32; 4]; 2] = [
    [-0.217_093_14, -0.355_512_47, 0.355_512_47, 0.217_093_14],
    [-0.046_488_2, 0.194_991_99, -0.194_991_99, 0.046_488_2],
];

/// The most frames lifted at once.
const RUN: usize = 32;

/// What is about to be written, its top lifted by what reading takes off it.
/// `N` channels of it.
#[derive(Clone, Debug)]
pub struct Lift<const N: usize> {
    /// The last that came, the oldest first.
    last: [[f32; N]; 2 * LATE],
}

impl<const N: usize> Lift<N> {
    pub fn new() -> Self {
        Self {
            last: [[0.0; N]; 2 * LATE],
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// The frame that came [`LATE`] before `x`, lifted.
    #[inline]
    pub fn next(&mut self, x: [f32; N]) -> [f32; N] {
        let out = std::array::from_fn(|c| {
            let mut sum = LIFT[0] * self.last[LATE][c];
            for k in 1..LATE {
                sum += LIFT[k] * (self.last[LATE - k][c] + self.last[LATE + k][c]);
            }
            sum + LIFT[LATE] * (self.last[0][c] + x[c])
        });
        self.last.copy_within(1.., 0);
        self.last[2 * LATE - 1] = x;
        out
    }

    /// Put in the place of each frame the one that came [`LATE`] before it,
    /// lifted. Sixteen at once cost little more than one by itself.
    pub fn run(&mut self, x: &mut [[f32; N]]) {
        if let [x] = x {
            *x = self.next(*x);
            return;
        }
        for x in x.chunks_mut(RUN) {
            let n = x.len();
            let mut all = [[0.0; N]; 2 * LATE + RUN];
            all[..2 * LATE].copy_from_slice(&self.last);
            all[2 * LATE..][..n].copy_from_slice(x);
            self.last.copy_from_slice(&all[n..][..2 * LATE]);

            let from = |k: usize| all[k..][..n].as_flattened();
            let to = x.as_flattened_mut();
            for (to, x) in to.iter_mut().zip(from(LATE)) {
                *to = LIFT[0] * x;
            }
            for (k, by) in LIFT.iter().enumerate().skip(1) {
                let either = from(LATE - k).iter().zip(from(LATE + k));
                for (to, (a, b)) in to.iter_mut().zip(either) {
                    *to += by * (a + b);
                }
            }
        }
    }
}

impl<const N: usize> Default for Lift<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// What each of the four frames round a place counts for, `f` of the way from the
/// second to the third. They are fitted so that the worst of what was not there
/// is as far down as it can be, held against how much of it music has; and they
/// come to one, so that what is steady stays steady.
#[inline(always)]
pub fn weights(f: f32) -> [f32; 4] {
    let x = f - 0.5;
    let x2 = x * x;
    std::array::from_fn(|k| (EVEN[0][k] + EVEN[1][k] * x2) + x * (ODD[0][k] + ODD[1][k] * x2))
}

/// The last of a sound, `N` channels of it, to be read late.
#[derive(Clone, Debug, Default)]
pub struct Line<const N: usize> {
    /// Some power of two of frames.
    ring: Vec<[f32; N]>,
    /// Where the next goes.
    next: usize,
    lift: Lift<N>,
}

impl<const N: usize> Line<N> {
    /// The nearest there is to be read, in samples behind the last frame pushed.
    pub const NEAREST: f32 = LATE as f32 + 1.0;

    /// Empty, for reading up to `furthest` samples behind. Allocates.
    pub fn prepare(&mut self, furthest: usize) {
        self.ring = vec![[0.0; N]; (furthest + 4).next_power_of_two()];
        self.clear();
    }

    pub fn clear(&mut self) {
        self.ring.fill([0.0; N]);
        self.next = 0;
        self.lift.clear();
    }

    /// The next frames of it, which are changed on their way.
    #[inline]
    pub fn push(&mut self, x: &mut [[f32; N]]) {
        let mask = self.ring.len() - 1;
        self.lift.run(x);
        for x in x {
            self.ring[self.next & mask] = *x;
            self.next = self.next.wrapping_add(1);
        }
    }

    /// Each channel as it was so many samples before the last frame pushed, from
    /// [`Self::NEAREST`] to as many as there is room for.
    #[inline]
    pub fn read(&self, late: [f32; N]) -> [f32; N] {
        self.read_before(0, late)
    }

    /// The same as it was when the last `since` frames had not been pushed yet,
    /// for those who push some at once and then read as many.
    #[inline]
    pub fn read_before(&self, since: usize, late: [f32; N]) -> [f32; N] {
        let mask = self.ring.len() - 1;
        std::array::from_fn(|c| {
            debug_assert!(late[c] >= Self::NEAREST);
            let whole = late[c] as usize;
            let w = weights(late[c] - whole as f32);
            // The one after it, and then further and further back.
            let first = self.next.wrapping_add(LATE).wrapping_sub(whole + since);
            let at = |k: usize| self.ring[first.wrapping_sub(k) & mask][c];
            (at(0) * w[0] + at(2) * w[2]) + (at(1) * w[1] + at(3) * w[3])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(turns: f64, at: f64) -> f32 {
        (TAU * turns * at).sin() as f32
    }

    /// A tone of `turns` a sample, `late` behind; and what it should be.
    fn read(turns: f64, late: f32) -> Vec<(f32, f32)> {
        let mut line = Line::<1>::default();
        line.prepare(100);
        let go = |i: usize| {
            line.push(&mut [[tone(turns, i as f64)]]);
            (
                line.read([late])[0],
                tone(turns, i as f64 - f64::from(late)),
            )
        };
        (0..2_000).map(go).skip(200).collect()
    }

    fn rms(x: impl Iterator<Item = f32>) -> f32 {
        let (n, sum) = x.fold((0, 0.0), |(n, sum), x| (n + 1, sum + x * x));
        (sum / n as f32).sqrt()
    }

    #[test]
    fn it_is_as_loud_and_as_late_as_it_should_be_wherever_it_is_read() {
        for (turns, off) in [
            (0.0, 1e-6),
            (0.005, 1e-3),
            (0.1, 4e-3),
            (0.2, 8e-3),
            (0.3, 0.02),
            (0.408, 0.04),
        ] {
            for late in [9.0, 9.25, 12.5, 40.7, 77.999] {
                let all = read(turns, late);
                let far = rms(all.iter().map(|(is, to_be)| is - to_be));
                assert!(far < off, "{turns} a sample, {late} late: {far}");
            }
        }
        let mut line = Line::<1>::default();
        line.prepare(64);
        line.push(&mut [[0.5]; 200]);
        for k in 0..100 {
            let is = line.read([9.0 + k as f32 * 0.37])[0];
            assert!((is - 0.5).abs() < 1e-5, "{k}: {is}");
        }
    }

    #[test]
    fn it_is_the_same_however_many_come_at_once() {
        let x: Vec<[f32; 2]> = (0..200)
            .map(|i| [tone(0.1, f64::from(i)), tone(0.37, f64::from(i))])
            .collect();
        let go = |sizes: &[usize]| {
            let (mut line, mut x) = (Line::<2>::default(), x.clone());
            line.prepare(100 + 200);
            let (mut rest, mut sizes) = (&mut x[..], sizes.iter().cycle());
            let mut out = Vec::new();
            while !rest.is_empty() {
                let n = rest.len().min(*sizes.next().unwrap());
                let (now, then) = rest.split_at_mut(n);
                line.push(now);
                for since in (0..n).rev() {
                    let sway = out.len() as f32 * 0.31;
                    out.push(line.read_before(since, [9.0 + sway, 90.0 - sway]));
                }
                rest = then;
            }
            out
        };
        assert_eq!(go(&[1]), go(&[200]));
        assert_eq!(go(&[1]), go(&[3, 40, 17]));
    }

    #[test]
    fn round_and_round_nothing_grows_and_the_top_stays() {
        // Noise, and then only what comes round, sixty times, less a hundredth
        // each time.
        for late in [31.5f32, 30.2] {
            let mut line = Line::<1>::default();
            line.prepare(64);
            let mut seed = 1u32;
            let (mut before, mut after) = (vec![], vec![]);
            for i in 0..32 * 64 {
                let mut x = 0.0;
                if i < 32 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    x = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
                }
                let y = 0.99 * line.read([late])[0] + x;
                line.push(&mut [[y]]);
                match i {
                    0..32 => before.push(y),
                    1_900.. => after.push(y),
                    _ => {}
                }
            }
            let (a, b) = (rms(before.into_iter()), rms(after.into_iter()));
            assert!(b < 0.7 * a && b > 0.35 * a, "{late}: {a} and then {b}");
        }
    }

    #[test]
    fn what_a_reading_takes_off_is_what_was_put_on() {
        // Both together, over every place between two samples.
        for k in 0..=400 {
            let turns = f64::from(k) / 800.0;
            let lift: f64 = (1..=LATE)
                .map(|k| 2.0 * f64::from(LIFT[k]) * (TAU * turns * k as f64).cos())
                .sum::<f64>()
                + f64::from(LIFT[0]);
            let n = 512;
            let through: f64 = (0..n)
                .map(|p| {
                    let f = (p as f64 + 0.5) / f64::from(n);
                    let each = weights(f as f32).into_iter().enumerate();
                    let far = |j: usize| j as f64 - 1.0 - f;
                    each.map(|(j, w)| f64::from(w) * (TAU * turns * far(j)).cos())
                        .sum::<f64>()
                })
                .sum::<f64>()
                / f64::from(n);
            let both = lift * through;
            assert!(both < 1.0 + 1e-4, "{turns}: {both}");
            if turns < 0.408 {
                assert!(both > 0.996, "{turns}: {both}");
            }
        }
    }
}
