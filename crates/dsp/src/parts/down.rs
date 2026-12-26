//! **From a rate two or four times too high to the one wanted**, in stereo.
//!
//! Half of the spectrum has to go before every other sample can. The filter is
//! the cheapest there is for that: two chains of all-pass filters, one for the
//! even samples and one for the odd, whose sum is flat below a quarter of the
//! rate and nothing above it because there the two are half a turn apart
//! (R. A. Valenzuela and A. G. Constantinides, "Digital signal processing
//! schemes for efficient interpolation and decimation", 1983). The last halving
//! is flat to 20 kHz and 103 dB down from 24.1 kHz on at 44.1 kHz, so what folds
//! back lands over 20 kHz; the one before it, which only has to keep clear of
//! what the last will take away, is shorter and 116 dB down. Eight and four
//! multiplications a sample for each side.
//!
//! It is not linear in phase, which nobody hears in a sound that is made here,
//! and so it is hardly late: under two samples in the middle of the keyboard.

/// The even samples' chain and the odd ones', turn and turn about.
const LAST: [f32; 8] = [
    0.037_588_613,
    0.140_128_19,
    0.282_692_25,
    0.437_978_72,
    0.586_234_5,
    0.718_596_8,
    0.835_636_7,
    0.944_698_5,
];
const FIRST: [f32; 4] = [0.042_454_71, 0.170_739_85, 0.393_319_9, 0.745_713_6];

/// Left and right, even and odd: `[left even, left odd, right even, right odd]`.
type Four = [f32; 4];

/// `S` pairs of all-passes.
#[derive(Clone, Copy, Debug)]
struct Half<const S: usize> {
    by: [Four; S],
    /// What went into each pair last, and what came out of the last.
    was: [Four; S],
    out: Four,
}

impl<const S: usize> Half<S> {
    fn new(each: &[f32]) -> Self {
        Self {
            by: std::array::from_fn(|s| {
                let (even, odd) = (each[2 * s], each[2 * s + 1]);
                [even, odd, even, odd]
            }),
            was: [[0.0; 4]; S],
            out: [0.0; 4],
        }
    }

    /// The two samples there are of each side, as one.
    #[inline(always)]
    fn step(&mut self, l: [f32; 2], r: [f32; 2]) -> [f32; 2] {
        let mut x = [l[1], l[0], r[1], r[0]];
        for s in 0..S {
            let before = match s + 1 < S {
                true => self.was[s + 1],
                false => self.out,
            };
            let mut y = [0.0; 4];
            for k in 0..4 {
                y[k] = self.by[s][k] * (x[k] - before[k]) + self.was[s][k];
            }
            self.was[s] = x;
            x = y;
        }
        self.out = x;
        [0.5 * (x[0] + x[1]), 0.5 * (x[2] + x[3])]
    }

    fn clear(&mut self) {
        (self.was, self.out) = ([[0.0; 4]; S], [0.0; 4]);
    }

    /// Let go of what is too little to hear, so that it is not carried on for
    /// ever as numbers too small to be quick with.
    fn settle(&mut self) {
        for x in self.was.iter_mut().chain([&mut self.out]).flatten() {
            if x.abs() < 1e-15 {
                *x = 0.0;
            }
        }
    }
}

/// The way down. It goes on from where it was, however little it is given at
/// once.
#[derive(Clone, Copy, Debug)]
pub struct Down {
    first: Half<2>,
    last: Half<4>,
}

impl Default for Down {
    fn default() -> Self {
        Self {
            first: Half::new(&FIRST),
            last: Half::new(&LAST),
        }
    }
}

impl Down {
    pub fn clear(&mut self) {
        self.first.clear();
        self.last.clear();
    }

    /// Fill `l` and `r` from `times` as many samples of each: one, two or four
    /// times.
    pub fn run(&mut self, times: usize, from: [&[f32]; 2], l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let [a, b] = from.map(|x| &x[..n * times]);
        let r = &mut r[..n];
        match times {
            1 => {
                l.copy_from_slice(a);
                r.copy_from_slice(b);
            }
            2 => {
                let (a, b) = (a.as_chunks::<2>().0, b.as_chunks::<2>().0);
                for k in 0..n {
                    [l[k], r[k]] = self.last.step(a[k], b[k]);
                }
            }
            _ => {
                let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
                for k in 0..n {
                    let (a, b) = (a[k], b[k]);
                    let one = self.first.step([a[0], a[1]], [b[0], b[1]]);
                    let two = self.first.step([a[2], a[3]], [b[2], b[3]]);
                    [l[k], r[k]] = self.last.step([one[0], two[0]], [one[1], two[1]]);
                }
            }
        }
        self.first.settle();
        self.last.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a sine of `hz` comes out, in dB, at 44.1 kHz.
    fn heard(times: usize, hz: f64) -> f64 {
        const N: usize = 8_192;
        let rate = 44_100.0 * times as f64;
        // As many whole turns as fit in what is looked at.
        let turn = 44_100.0 / (N / 2) as f64;
        let hz = (hz / turn).round() * turn;
        let wave = |k: usize| (std::f64::consts::TAU * hz * k as f64 / rate).sin() as f32;
        let x: Vec<f32> = (0..N * times).map(wave).collect();
        let (mut l, mut r) = (vec![0.0; N], vec![0.0; N]);
        let mut down = Down::default();
        // In pieces that are no power of two.
        let mut at = 0;
        while at < N {
            let to = (at + 137).min(N);
            let from = &x[at * times..to * times];
            down.run(times, [from, from], &mut l[at..to], &mut r[at..to]);
            at = to;
        }
        assert_eq!(l, r);
        let late = &l[N / 2..];
        let power = late.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / late.len() as f64;
        10.0 * (2.0 * power).max(1e-30).log10()
    }

    #[test]
    fn what_can_be_heard_is_kept_and_what_would_fold_on_to_it_is_not() {
        for times in [2, 4] {
            for hz in [50.0, 1_000.0, 12_000.0, 20_000.0] {
                let db = heard(times, hz);
                assert!(db.abs() < 0.01, "{times}: {hz} Hz at {db:.3} dB");
            }
            // Everything that would land under 20 kHz.
            for k in 0..60 {
                let hz = 24_150.0 + k as f64 * 330.0;
                let db = heard(times, hz);
                assert!(db < -100.0, "{times}: {hz} Hz at {db:.1} dB");
            }
        }
        for hz in [68_500.0, 80_000.0, 87_000.0] {
            assert!(heard(4, hz) < -100.0, "{hz}");
        }
    }

    #[test]
    fn it_falls_silent() {
        let mut down = Down::default();
        let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
        down.run(4, [&[1.0; 256], &[-1.0; 256]], &mut l, &mut r);
        for _ in 0..200 {
            down.run(4, [&[0.0; 256], &[0.0; 256]], &mut l, &mut r);
        }
        assert_eq!((l, r), ([0.0; 64], [0.0; 64]));
        assert_eq!(down.last.out, [0.0; 4]);
    }
}
