//! **Ninety-one wheels on one shaft**, each with teeth that go past a magnet.
//!
//! One motor turns them all at twenty turns a second, through twelve pairs of
//! gears for the twelve notes of an octave; and what makes the octaves is how many
//! teeth a wheel has. Gears have whole numbers of teeth, so no note but A is
//! exactly where a piano's is: the worst is seven tenths of a cent out, and of the
//! last seven two. And because they are all on one shaft they never move against
//! each other: every key ever pressed cuts a piece out of the same ninety-one
//! endless tones.
//!
//! So there is one number for the whole of it, how far the shaft has turned, and
//! every wheel is worked out from that ([`Shaft`]). Nothing is added up from one
//! sample to the next that could drift, a wheel that nobody hears costs nothing,
//! and any stretch of a song can be made without what came before it.

/// How many there are.
pub const WHEELS: usize = 91;
/// And in eights.
pub const LANES: usize = WHEELS.div_ceil(8);

/// Turns a second of the motor's shaft.
pub const SHAFT: f64 = 20.0;

/// Teeth on the gear that drives and on the gear that is driven, for each note
/// from C.
pub const GEARS: [(u32, u32); 12] = [
    (85, 104),
    (71, 82),
    (67, 73),
    (105, 108),
    (103, 100),
    (84, 77),
    (74, 64),
    (98, 80),
    (96, 74),
    (88, 64),
    (67, 46),
    (108, 70),
];

/// The gears of wheel `w`, from 0, and how many teeth the wheel has. The last
/// seven would have 256; there was no room for so many, and they have 192 and
/// the gears of the note a fourth above.
pub fn built(w: usize) -> ((u32, u32), u32) {
    match w {
        84.. => (GEARS[(w - 84 + 5) % 12], 192),
        _ => (GEARS[w % 12], 2 << (w / 12)),
    }
}

/// How many hertz wheel `w` is at with the motor at its speed.
pub fn hertz(w: usize) -> f64 {
    let ((a, b), teeth) = built(w);
    SHAFT * f64::from(a) / f64::from(b) * f64::from(teeth)
}

/// The key a wheel would be on a piano: the first is the C three octaves under
/// the middle one.
pub const fn key(w: usize) -> i32 {
    w as i32 + 24
}

/// How far wheel `w` is from the piano's note, in cents.
pub fn cents(w: usize) -> f64 {
    let piano = 440.0 * (f64::from(key(w) - 69) / 12.0).exp2();
    1200.0 * (hertz(w) / piano).log2()
}

/// The wheel nearest `w` that there is, whole octaves away.
pub fn folded(w: i32, lowest: i32) -> usize {
    let mut w = w;
    while w < lowest {
        w += 12;
    }
    while w >= WHEELS as i32 {
        w -= 12;
    }
    w as usize
}

/// How far the shaft has turned, in samples at the speed it is built for: whole
/// ones, and a part of one in 2^32nds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shaft {
    whole: u64,
    part: u32,
}

impl Shaft {
    /// Where it is after so many samples at its own speed.
    pub fn after(samples: u64) -> Self {
        Shaft {
            whole: samples,
            part: 0,
        }
    }

    /// On by `n` samples at `speed` times its own, which is a whole number of
    /// 2^32nds a sample.
    pub fn turn(&mut self, n: u64, speed: u64) {
        let on = (u128::from(self.whole) << 32) + u128::from(self.part);
        let on = on + u128::from(n) * u128::from(speed);
        self.whole = (on >> 32) as u64;
        self.part = on as u32;
    }

    /// How far round something is that goes round `step` 2^64ths of a turn a
    /// sample: in 2^32nds of a turn.
    #[inline(always)]
    fn round(self, step: u64) -> u32 {
        let part = ((u128::from(step) * u128::from(self.part)) >> 32) as u64;
        (step.wrapping_mul(self.whole).wrapping_add(part) >> 32) as u32
    }

    /// The same for anything slower that hangs on it, in turns.
    pub fn turns(self, step: u64) -> f32 {
        self.round(step) as f32 * (1.0 / 4_294_967_296.0)
    }
}

/// `speed` as [`Shaft::turn`] is told it.
pub fn paced(speed: f64) -> u64 {
    (speed * 4_294_967_296.0).round() as u64
}

/// How far something at `hz` goes round in a sample at `rate`, in 2^64ths.
pub fn step(hz: f64, rate: f64) -> u64 {
    (hz / rate * 18_446_744_073_709_551_616.0) as u64
}

/// How loud the second and the third harmonic of a wheel are against it. The low
/// ones are cut squarer, for the pedals, and have nothing after them to take it
/// off; from the fifth octave up each has a filter.
fn harmonics(w: usize) -> (f32, f32) {
    match w {
        0..12 => (0.04, 0.19),
        12..48 => (0.022, 0.026),
        _ => (0.008, 0.005),
    }
}

/// A stretch of the sums of them: into the vibrato, past it, and to the
/// percussion.
pub const BUSES: usize = 3;

/// How loud each wheel is in one bus, and how much that changes a sample.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct Level {
    pub now: [[f32; 8]; LANES],
    pub by: [[f32; 8]; LANES],
}

impl Default for Level {
    fn default() -> Self {
        Level {
            now: [[0.0; 8]; LANES],
            by: [[0.0; 8]; LANES],
        }
    }
}

/// The wheels as they are at one moment, and where they are going.
#[derive(Clone, Debug)]
pub struct Wheels {
    steps: [u64; WHEELS],
    /// Where each is, and how far it goes in a sample, in 2^32nds of a turn.
    at: [[i32; 8]; LANES],
    on: [[i32; 8]; LANES],
    second: [[f32; 8]; LANES],
    third: [[f32; 8]; LANES],
    pub levels: [Level; BUSES],
}

impl Wheels {
    pub fn new(rate: f64) -> Self {
        let mut wheels = Wheels {
            steps: std::array::from_fn(|w| step(hertz(w), rate)),
            at: [[0; 8]; LANES],
            on: [[0; 8]; LANES],
            second: [[0.0; 8]; LANES],
            third: [[0.0; 8]; LANES],
            levels: [Level::default(); BUSES],
        };
        wheels.dirty(1.0);
        wheels
    }

    /// How far from pure they are, 1 being as they were built.
    pub fn dirty(&mut self, much: f32) {
        for w in 0..WHEELS {
            let (second, third) = harmonics(w);
            self.second[w / 8][w % 8] = second * much;
            self.third[w / 8][w % 8] = third * much;
        }
    }

    /// Put them where the shaft has them, going at `speed`.
    pub fn place(&mut self, shaft: Shaft, speed: u64) {
        for w in 0..WHEELS {
            let step = self.steps[w];
            self.at[w / 8][w % 8] = shaft.round(step) as i32;
            // Of 2^64ths a sample at its own speed, 2^32nds at this one.
            let on = (u128::from(step) * u128::from(speed)) >> 64;
            self.on[w / 8][w % 8] = on as u32 as i32;
        }
    }

    /// Eight nobody has a key down for: they turn, and that is all.
    fn skip(&mut self, lane: usize, n: usize) {
        for (at, on) in self.at[lane].iter_mut().zip(&self.on[lane]) {
            *at = at.wrapping_add(on.wrapping_mul(n as i32));
        }
    }

    /// The next `n` samples of every bus, into `out`; of the last only if
    /// `three`.
    pub fn play(&mut self, out: &mut [[f32; SPAN]; BUSES], n: usize, three: bool, wide: bool) {
        #[cfg(target_arch = "x86_64")]
        if wide {
            // SAFETY: only where the processor said it has them.
            return unsafe { by_eight(self, out, n, three) };
        }
        let _ = wide;
        turn(self, out, n, three);
    }
}

/// The most samples at once.
pub const SPAN: usize = 32;

/// The sine of so many 2^32nds of a turn, and its cosine without which side of
/// nothing it is on: from the middle of the half turn it is in, by its series.
#[inline(always)]
fn sine(at: i32) -> f32 {
    // From −1 to 1, which is half a turn either way.
    let x = at as f32 * (1.0 / 2_147_483_648.0);
    let z = x.abs() - 0.5;
    let q = z * z;
    let [a, b, c, d, e, f] = SINE;
    (a + q * (b + q * (c + q * (d + q * (e - q * f))))).copysign(x)
}

const SINE: [f32; 6] = [
    1.0,
    -4.934_802,
    4.058_712,
    -1.335_262_8,
    0.235_330_6,
    0.025_806_9,
];

#[inline(always)]
fn turn(wheels: &mut Wheels, out: &mut [[f32; SPAN]; BUSES], n: usize, three: bool) {
    let mut sums = [[[0.0f32; 8]; SPAN]; BUSES];
    const QUARTER: i32 = 1 << 30;
    let buses = if three { BUSES } else { BUSES - 1 };
    for lane in 0..LANES {
        let (mut at, on) = (wheels.at[lane], wheels.on[lane]);
        let (second, third) = (wheels.second[lane], wheels.third[lane]);
        let mut now: [[f32; 8]; BUSES] = std::array::from_fn(|b| wheels.levels[b].now[lane]);
        let by: [[f32; 8]; BUSES] = std::array::from_fn(|b| wheels.levels[b].by[lane]);
        let silent = (0..buses).all(|b| now[b] == [0.0; 8] && by[b] == [0.0; 8]);
        if silent {
            wheels.skip(lane, n);
            continue;
        }
        #[allow(clippy::needless_range_loop)]
        for i in 0..n {
            let mut y = [0.0f32; 8];
            for k in 0..8 {
                at[k] = at[k].wrapping_add(on[k]);
                let s = sine(at[k]);
                let c = sine(at[k].wrapping_add(QUARTER));
                // Twice and three times round, out of once.
                y[k] = s + second[k] * (2.0 * s * c) + third[k] * (s * (3.0 - 4.0 * s * s));
            }
            for b in 0..buses {
                for k in 0..8 {
                    now[b][k] += by[b][k];
                    sums[b][i][k] += now[b][k] * y[k];
                }
            }
        }
        wheels.at[lane] = at;
        for b in 0..buses {
            wheels.levels[b].now[lane] = now[b];
        }
    }
    add_up(&sums, out, n, buses);
}

/// Always in this order, so that it is the same to the last bit however many
/// are done at once.
#[inline(always)]
fn add_up(
    sums: &[[[f32; 8]; SPAN]; BUSES],
    out: &mut [[f32; SPAN]; BUSES],
    n: usize,
    buses: usize,
) {
    for (sums, out) in sums.iter().zip(out).take(buses) {
        for (x, out) in sums.iter().zip(out).take(n) {
            let four = [x[0] + x[4], x[1] + x[5], x[2] + x[6], x[3] + x[7]];
            *out = (four[0] + four[2]) + (four[1] + four[3]);
        }
    }
}

/// The same sums as [`turn`], in the same order, a lane at once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn by_eight(wheels: &mut Wheels, out: &mut [[f32; SPAN]; BUSES], n: usize, three: bool) {
    use std::arch::x86_64::*;
    #[repr(C, align(32))]
    struct Sums([[[f32; 8]; SPAN]; BUSES]);
    let mut sums = Sums([[[0.0; 8]; SPAN]; BUSES]);
    let all = |x: f32| _mm256_set1_ps(x);
    let load = |x: &[f32; 8]| _mm256_loadu_ps(x.as_ptr());
    let sign = all(-0.0);
    let sine = |at: __m256i| -> __m256 {
        let x = _mm256_mul_ps(_mm256_cvtepi32_ps(at), all(1.0 / 2_147_483_648.0));
        let z = _mm256_sub_ps(_mm256_andnot_ps(sign, x), all(0.5));
        let q = _mm256_mul_ps(z, z);
        let mut c = _mm256_sub_ps(all(SINE[4]), _mm256_mul_ps(q, all(SINE[5])));
        for k in (0..4).rev() {
            c = _mm256_add_ps(all(SINE[k]), _mm256_mul_ps(q, c));
        }
        _mm256_or_ps(_mm256_andnot_ps(sign, c), _mm256_and_ps(sign, x))
    };
    let buses = if three { BUSES } else { BUSES - 1 };
    let quarter = _mm256_set1_epi32(1 << 30);
    for lane in 0..LANES {
        let silent = (0..buses).all(|b| {
            let level = &wheels.levels[b];
            level.now[lane] == [0.0; 8] && level.by[lane] == [0.0; 8]
        });
        if silent {
            wheels.skip(lane, n);
            continue;
        }
        let mut at = _mm256_loadu_si256(wheels.at[lane].as_ptr().cast());
        let on = _mm256_loadu_si256(wheels.on[lane].as_ptr().cast());
        let (second, third) = (load(&wheels.second[lane]), load(&wheels.third[lane]));
        let mut now: [__m256; BUSES] = std::array::from_fn(|b| load(&wheels.levels[b].now[lane]));
        let by: [__m256; BUSES] = std::array::from_fn(|b| load(&wheels.levels[b].by[lane]));
        #[allow(clippy::needless_range_loop)]
        for i in 0..n {
            at = _mm256_add_epi32(at, on);
            let s = sine(at);
            let c = sine(_mm256_add_epi32(at, quarter));
            let two = _mm256_mul_ps(_mm256_mul_ps(all(2.0), s), c);
            let three = _mm256_mul_ps(_mm256_mul_ps(all(4.0), s), s);
            let three = _mm256_mul_ps(s, _mm256_sub_ps(all(3.0), three));
            let y = _mm256_add_ps(s, _mm256_mul_ps(second, two));
            let y = _mm256_add_ps(y, _mm256_mul_ps(third, three));
            for b in 0..buses {
                now[b] = _mm256_add_ps(now[b], by[b]);
                let sum = &mut sums.0[b][i];
                let more = _mm256_add_ps(load(sum), _mm256_mul_ps(now[b], y));
                _mm256_storeu_ps(sum.as_mut_ptr(), more);
            }
        }
        _mm256_storeu_si256(wheels.at[lane].as_mut_ptr().cast(), at);
        for b in 0..buses {
            _mm256_storeu_ps(wheels.levels[b].now[lane].as_mut_ptr(), now[b]);
        }
    }
    add_up(&sums.0, out, n, buses);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::wide::Path;

    #[test]
    fn the_wheels_are_where_the_gears_put_them() {
        // The ends, and the one that is exact.
        assert!((hertz(0) - 32.692).abs() < 1e-3);
        assert_eq!(hertz(45), 440.0);
        assert!((hertz(90) - 5924.571).abs() < 1e-3);
        for w in 0..WHEELS {
            let most = if w < 84 { 0.75 } else { 2.05 };
            assert!(cents(w).abs() < most, "{w}: {}", cents(w));
        }
        // A gear is shared by the octaves.
        for w in 12..84 {
            assert!((hertz(w) / hertz(w - 12) - 2.0).abs() < 1e-12);
        }
    }

    #[test]
    fn what_is_past_the_last_wheel_is_an_octave_or_two_down() {
        assert_eq!(folded(90, 0), 90);
        assert_eq!(folded(91, 0), 79);
        assert_eq!(folded(103, 0), 79);
        assert_eq!(folded(5, 12), 17);
        assert_eq!(folded(-30, 12), 18);
    }

    #[test]
    fn the_shaft_is_where_it_would_be_however_it_got_there() {
        let mut a = Shaft::default();
        for n in [1u64, 100, 7, 892] {
            a.turn(n, paced(1.0));
        }
        assert_eq!(a, Shaft::after(1000));
        // And at any speed a wheel is where a single sum says it is.
        let (hz, rate, speed) = (hertz(45), 48_000.0, 1.0594);
        let mut b = Shaft::default();
        for _ in 0..3_000 {
            b.turn(16, paced(speed));
        }
        let turns = hz / rate * speed * 48_000.0;
        let off = (f64::from(b.turns(step(hz, rate))) - turns.fract()).abs();
        assert!(off < 1e-5 || off > 1.0 - 1e-5, "{off}");
    }

    #[test]
    fn eight_at_a_time_and_four_are_the_same_to_the_bit() {
        if Path::best() != Path::Avx2 {
            return;
        }
        let mut a = Wheels::new(48_000.0);
        for (b, l) in a.levels.iter_mut().enumerate() {
            for (n, x) in l.now.as_flattened_mut().iter_mut().enumerate() {
                *x = ((n * 7 + b) % 9) as f32 * 0.1;
            }
            l.by.as_flattened_mut().fill(0.001);
        }
        a.place(Shaft::after(12_345), paced(1.01));
        let mut b = a.clone();
        let (mut x, mut y) = ([[0.0; SPAN]; BUSES], [[0.0; SPAN]; BUSES]);
        for n in [SPAN, 1, 13] {
            a.play(&mut x, n, true, false);
            b.play(&mut y, n, true, true);
            assert_eq!(x, y);
        }
    }
}
