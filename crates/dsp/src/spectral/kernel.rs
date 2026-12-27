//! **One frame of sound out of one inverse transform**, however many partials
//! are in it.
//!
//! The method is X. Rodet and P. Depalle's ("Spectral envelopes and inverse FFT
//! synthesis", 93rd AES Convention, 1992; and with A. Freed, "Synthesis of
//! hundreds of sinusoidal partials on a desktop computer without custom
//! hardware", ICSPAT 1993). A sine under a window has, as its spectrum, the
//! window's own spectrum moved to the sine's frequency, turned to its phase and
//! scaled to its amplitude. A Blackman-Harris window's spectrum is almost all
//! within a few bins of its middle (outside them it is 67 or 92 dB down), so a
//! partial is written into a frame as those few numbers, looked up in a table
//! ([`Kernel`]), and then one inverse transform makes every partial at once. A
//! frame costs the transform plus eight bins a partial, where an oscillator
//! costs a sine a sample.
//!
//! What comes out is the sum of the sines *under the window*. Dividing by the
//! window gives the sines themselves, steady across the frame, and that is what
//! a frame keeps ([`Frame`](super::engine)): the voice crossfades from one frame
//! to the next itself, and may read a frame faster or slower than it was made
//! (see [`super::engine`]). Dividing by a window is only safe where it is not
//! small, so the transform is four hops long and only its middle half and a
//! little more is ever read, where the four-term window is at least a fiftieth
//! of its height.
//!
//! The window here is centred on the first sample (zero phase), so the kernel
//! is real and the same for every bin. A partial near nothing spills over into
//! negative frequencies; those are folded back as the complex conjugates they
//! stand for ([`Spectrum::finish`]), so a bass note's lowest partials are as
//! exact as its highest.
//!
//! Two channels go through one complex transform: left as the real part and
//! right as the imaginary, each a real signal, so stereo partials cost one
//! transform.

use std::f64::consts::PI;

use super::quality::Setup;
use super::rough::{cos_turns, floor, sin_turns};
use crate::fft::Fft;
use crate::parts::wide::{on_path, Eight, Path};

/// Rows of the kernel table to a bin. Between two rows is a straight line, out
/// by a few parts in a hundred million.
const ROWS: usize = 256;

/// The window's spectrum near its middle, at every fraction of a bin a partial
/// can sit at.
pub struct Kernel {
    /// Bins a partial touches: twice the reach.
    width: usize,
    /// `ROWS + 1` rows of `width`: row `j` is for a partial `j / ROWS` of a bin
    /// above a whole bin `k`, and holds the window's spectrum at bins
    /// `k − reach + 1 ..= k + reach`.
    table: Vec<f32>,
}

/// What a frame's samples are once the window is divided out: centred, `edge`
/// either side.
pub struct Inverse {
    pub edge: usize,
    /// `1 / (size · window)` at each sample from `−edge` to `edge`.
    pub times: Vec<f32>,
}

impl Kernel {
    /// The kernel of a window of these cosine terms over `size` points.
    pub fn new(size: usize, terms: &[f64], reach: usize) -> Kernel {
        let n = size as f64;
        // Σ cos(2π x t / n) for t from −(n/2 − 1) to n/2 − 1: the window's last
        // sample is left out (it is 6e-5 of its height) so the sum is even.
        let dirichlet = |x: f64| {
            let a = PI * x / n;
            match a.abs() < 1e-12 {
                true => n - 1.0,
                false => ((n - 1.0) * a).sin() / a.sin(),
            }
        };
        let spectrum = |nu: f64| -> f64 {
            terms
                .iter()
                .enumerate()
                .map(|(m, a)| match m {
                    0 => a * dirichlet(nu),
                    _ => 0.5 * a * (dirichlet(nu - m as f64) + dirichlet(nu + m as f64)),
                })
                .sum()
        };
        let width = 2 * reach;
        let mut table = Vec::with_capacity((ROWS + 1) * width);
        for j in 0..=ROWS {
            let frac = j as f64 / ROWS as f64;
            for i in 0..width {
                table.push(spectrum(i as f64 + 1.0 - reach as f64 - frac) as f32);
            }
        }
        Kernel { width, table }
    }

    /// The window at sample `t` from its middle.
    pub fn window(terms: &[f64], size: usize, t: isize) -> f64 {
        let x = 2.0 * PI * t as f64 / size as f64;
        terms
            .iter()
            .enumerate()
            .map(|(m, a)| a * (m as f64 * x).cos())
            .sum()
    }

    pub fn width(&self) -> usize {
        self.width
    }
}

impl Inverse {
    pub fn new(setup: &Setup) -> Inverse {
        let edge = edge(setup);
        let times = (-(edge as isize)..=edge as isize)
            .map(|t| {
                (1.0 / (setup.size as f64 * Kernel::window(setup.window, setup.size, t))) as f32
            })
            .collect();
        Inverse { edge, times }
    }
}

/// How far either side of its middle a frame is kept: its hop, half a hop more
/// for a voice whose pitch rises while it is read, and the points the reading
/// between samples looks at.
pub fn edge(setup: &Setup) -> usize {
    setup.hop + setup.hop / 2 + setup.taps / 2 + 2
}

/// The half spectra of the two channels, being written: for each bin the left
/// channel's real and imaginary parts and the right's, side by side, so that
/// adding a partial to a bin is one operation on four lanes. Kept `reach`
/// bins wider than it is at both ends, for what spills over and is folded back.
pub struct Spectrum {
    reach: usize,
    half: usize,
    bins: Vec<Bin>,
}

/// One bin of both channels: left real, left imaginary, right real, right
/// imaginary. Aligned so that it is one load.
#[derive(Clone, Copy, Default)]
#[repr(C, align(16))]
pub struct Bin([f32; 4]);

impl Spectrum {
    /// Room for a transform of `size` points and a kernel of `reach`.
    pub fn new(size: usize, reach: usize) -> Spectrum {
        Spectrum {
            reach,
            half: size / 2,
            bins: vec![Bin::default(); size / 2 + 1 + 2 * reach],
        }
    }

    /// Empty, for a transform of `size` points and a kernel of `reach`, no
    /// larger than it was made for.
    pub fn clear(&mut self, size: usize, reach: usize) {
        self.reach = reach;
        self.half = size / 2;
        let len = self.half + 1 + 2 * reach;
        self.bins[..len].fill(Bin::default());
    }

    /// One partial `bin` bins up (from nothing to the last bin but its
    /// reach), at the phase whose cosine and sine are `turn`, `left` and
    /// `right` loud.
    #[inline]
    pub fn add(&mut self, kernel: &Kernel, bin: f32, turn: [f32; 2], left: f32, right: f32) {
        match kernel.width {
            6 => self.add_n::<6>(kernel, bin, turn, left, right),
            8 => self.add_n::<8>(kernel, bin, turn, left, right),
            _ => unreachable!("a kernel of {} bins", kernel.width),
        }
    }

    #[inline]
    fn add_n<const W: usize>(
        &mut self,
        kernel: &Kernel,
        bin: f32,
        turn: [f32; 2],
        left: f32,
        right: f32,
    ) {
        let whole = floor(bin);
        let x = (bin - whole) * ROWS as f32;
        let row = (x as i32).clamp(0, ROWS as i32 - 1) as usize;
        let a = x - row as f32;
        let rows = &kernel.table[row * W..][..2 * W];
        let r0: &[f32; W] = rows[..W].try_into().unwrap();
        let r1: &[f32; W] = rows[W..].try_into().unwrap();
        // Bin `whole − reach + 1` is at `whole + 1` here.
        let at = whole as i32 as usize + 1;
        let bins: &mut [Bin; W] = (&mut self.bins[at..at + W]).try_into().unwrap();
        // Half the amplitude goes to the positive frequency, half to the
        // negative one, which the transform's symmetry gives for nothing.
        let (cr, ci) = (0.5 * turn[0], 0.5 * turn[1]);
        let c = [left * cr, left * ci, right * cr, right * ci];
        let mut v = [0.0f32; W];
        for i in 0..W {
            v[i] = r0[i] + a * (r1[i] - r0[i]);
        }
        lanes::scatter(bins, c, &v);
    }

    /// Every partial in `ready`.
    pub fn add_ready(&mut self, kernel: &Kernel, ready: &Ready) {
        match kernel.width {
            6 => self.add_ready_n::<6>(kernel, ready),
            8 => self.add_ready_n::<8>(kernel, ready),
            _ => unreachable!("a kernel of {} bins", kernel.width),
        }
    }

    fn add_ready_n<const W: usize>(&mut self, kernel: &Kernel, ready: &Ready) {
        let n = ready.count;
        let (at, row, a, c) = (
            &ready.at[..n],
            &ready.row[..n],
            &ready.a[..n],
            &ready.c[..n],
        );
        for k in 0..n {
            let rows = &kernel.table[row[k] as usize * W..][..2 * W];
            let r0: &[f32; W] = rows[..W].try_into().unwrap();
            let r1: &[f32; W] = rows[W..].try_into().unwrap();
            let at = at[k] as usize;
            let bins: &mut [Bin; W] = (&mut self.bins[at..at + W]).try_into().unwrap();
            let mut v = [0.0f32; W];
            for i in 0..W {
                v[i] = r0[i] + a[k] * (r1[i] - r0[i]);
            }
            lanes::scatter(bins, c[k].0, &v);
        }
    }

    /// Fold back what spilled past nothing and past the top, and put both
    /// channels into one complex spectrum of `2 · half` points, ready for the
    /// transform.
    pub fn finish(&mut self, zr: &mut [f32], zi: &mut [f32]) {
        let (k, half) = (self.reach, self.half);
        let b = &mut self.bins;
        // A bin below nothing is the conjugate of the one as far above it.
        let conj = |x: Bin| [x.0[0], -x.0[1], x.0[2], -x.0[3]];
        let add = |a: &mut Bin, x: [f32; 4]| {
            for i in 0..4 {
                a.0[i] += x[i];
            }
        };
        for j in 1..=k {
            let below = conj(b[k - j]);
            add(&mut b[k + j], below);
            let over = conj(b[k + half + j]);
            add(&mut b[k + half - j], over);
        }
        for at in [k, k + half] {
            b[at] = Bin([2.0 * b[at].0[0], 0.0, 2.0 * b[at].0[2], 0.0]);
        }
        let n = 2 * half;
        let b = &self.bins[k..k + half + 1];
        zr[0] = b[0].0[0];
        zi[0] = b[0].0[2];
        zr[half] = b[half].0[0];
        zi[half] = b[half].0[2];
        for j in 1..half {
            let Bin([lr, li, rr, ri]) = b[j];
            zr[j] = lr - ri;
            zi[j] = li + rr;
            zr[n - j] = lr + ri;
            zi[n - j] = rr - li;
        }
    }
}

/// Partials worked out ready to be added: where each goes, which rows of the
/// kernel, and what it is multiplied by. Done for all of them together first,
/// because that goes four at a time and adding them to their bins does not.
pub struct Ready {
    path: Path,
    count: usize,
    at: Vec<u32>,
    row: Vec<u32>,
    a: Vec<f32>,
    c: Vec<Bin>,
}

impl Ready {
    pub fn new(most: usize) -> Ready {
        Ready {
            path: Path::best(),
            count: 0,
            at: vec![0; most],
            row: vec![0; most],
            a: vec![0.0; most],
            c: vec![Bin::default(); most],
        }
    }

    /// The first `bin.len()` of these: each `bin` bins up, at `middle` turns,
    /// `left` and `right` loud.
    pub fn fill(&mut self, bin: &[f32], middle: &[f32], left: &[f32], right: &[f32]) {
        self.count = bin.len();
        let ready = self;
        on_path!(
            ready.path,
            fill(ready: &mut Ready, bin: &[f32], middle: &[f32], left: &[f32], right: &[f32])
        );
    }
}

#[inline(always)]
fn fill<E: Eight>(ready: &mut Ready, bin: &[f32], middle: &[f32], left: &[f32], right: &[f32]) {
    let n = bin.len();
    let (middle, left, right) = (&middle[..n], &left[..n], &right[..n]);
    let (at, row, a) = (&mut ready.at[..n], &mut ready.row[..n], &mut ready.a[..n]);
    for k in 0..n {
        let whole = floor(bin[k]);
        let x = (bin[k] - whole) * ROWS as f32;
        let r = (x as i32).clamp(0, ROWS as i32 - 1);
        row[k] = r as u32;
        a[k] = x - r as f32;
        // Bin `whole − reach + 1` is at `whole + 1` here.
        at[k] = whole as i32 as u32 + 1;
    }
    let half = E::all(0.5);
    for (from, c) in (0..n).step_by(8).zip(ready.c[..n].chunks_mut(8)) {
        let (mut l, mut r) = ([0.0f32; 8], [0.0f32; 8]);
        let (mut cos, mut sin) = ([0.0f32; 8], [0.0f32; 8]);
        l[..c.len()].copy_from_slice(&left[from..from + c.len()]);
        r[..c.len()].copy_from_slice(&right[from..from + c.len()]);
        let mut turns = [0.0f32; 8];
        turns[..c.len()].copy_from_slice(&middle[from..from + c.len()]);
        for k in 0..8 {
            cos[k] = cos_turns(turns[k]);
            sin[k] = sin_turns(turns[k]);
        }
        // Half the amplitude goes to the positive frequency, half to the
        // negative one, which the transform's symmetry gives for nothing.
        let (cr, ci) = (half * E::of(&cos), half * E::of(&sin));
        let (l, r) = (E::of(&l), E::of(&r));
        let mut all = [[0.0f32; 8]; 4];
        (l * cr).put(&mut all[0]);
        (l * ci).put(&mut all[1]);
        (r * cr).put(&mut all[2]);
        (r * ci).put(&mut all[3]);
        for (k, c) in c.iter_mut().enumerate() {
            *c = Bin([all[0][k], all[1][k], all[2][k], all[3][k]]);
        }
    }
}

/// Adding a partial into its bins, four lanes at a time.
mod lanes {
    use super::Bin;

    /// `bins[i] += c · v[i]`, for every `i`.
    #[cfg(target_arch = "x86_64")]
    #[inline]
    pub fn scatter<const W: usize>(bins: &mut [Bin; W], c: [f32; 4], v: &[f32; W]) {
        use std::arch::x86_64::*;
        // SAFETY: every x86-64 has SSE2, and each `Bin` is sixteen bytes on a
        // sixteen-byte boundary, which is what the aligned load and store ask.
        unsafe {
            let c = _mm_loadu_ps(c.as_ptr());
            for i in 0..W {
                let at = bins[i].0.as_mut_ptr();
                let sum = _mm_add_ps(_mm_load_ps(at), _mm_mul_ps(c, _mm_set1_ps(v[i])));
                _mm_store_ps(at, sum);
            }
        }
    }

    #[cfg(not(target_arch = "x86_64"))]
    #[inline]
    pub fn scatter<const W: usize>(bins: &mut [Bin; W], c: [f32; 4], v: &[f32; W]) {
        for i in 0..W {
            for k in 0..4 {
                bins[i].0[k] += c[k] * v[i];
            }
        }
    }
}

/// Copy the samples of a frame from `−edge` to `edge` around its middle out
/// of the transform's `zr` and `zi` (where they wrap round its end), with the
/// window divided out, into `l` and `r`.
pub fn unwrap(inverse: &Inverse, zr: &[f32], zi: &[f32], l: &mut [f32], r: &mut [f32]) {
    let (e, n) = (inverse.edge, zr.len());
    let times = &inverse.times[..2 * e + 1];
    // Before the middle: the end of the transform.
    let (before, after) = times.split_at(e);
    for (k, t) in before.iter().enumerate() {
        l[k] = zr[n - e + k] * t;
        r[k] = zi[n - e + k] * t;
    }
    for (k, t) in after.iter().enumerate() {
        l[e + k] = zr[k] * t;
        r[e + k] = zi[k] * t;
    }
}

/// Turn a complex spectrum of both channels into their samples, in place: the
/// left channel comes back in `zr` and the right in `zi`, each times the size.
pub fn inverse(fft: &mut Fft, zr: &mut [f32], zi: &mut [f32]) {
    // The transform the other way is the same transform with the real and
    // imaginary parts swapped on the way in and on the way out.
    fft.forward(zi, zr);
}

#[cfg(test)]
mod tests {
    use super::super::quality::{Quality, Setup};
    use super::*;

    /// Sines, made the slow way, under the window and divided by it again.
    #[test]
    fn a_frame_of_partials_is_the_partials() {
        for quality in Quality::ALL {
            let setup = Setup::of(quality, 48_000.0);
            let n = setup.size;
            let kernel = Kernel::new(n, setup.window, setup.reach);
            let inv = Inverse::new(&setup);
            let mut fft = Fft::new(n);
            let mut s = Spectrum::new(n, setup.reach);
            s.clear(n, setup.reach);
            // Low ones that spill past nothing, ordinary ones, and one near
            // the top.
            let partials = [
                (0.37f32, 0.5f32, 0.3f32, 0.9f32),
                (1.9, 0.25, 1.0, 0.2),
                (7.25, 0.125, 2.0, 0.5),
                (40.6, 0.3, 4.0, 0.5),
                (n as f32 * 0.47, 0.1, 5.0, 0.3),
            ];
            for &(bin, amp, phase, pan) in &partials {
                let turn = [phase.cos(), phase.sin()];
                s.add(&kernel, bin, turn, amp * (1.0 - pan), amp * pan);
            }
            let (mut zr, mut zi) = (vec![0.0; n], vec![0.0; n]);
            s.finish(&mut zr, &mut zi);
            inverse(&mut fft, &mut zr, &mut zi);
            let mut worst = 0.0f64;
            let e = setup.hop as isize;
            for t in -e..e {
                let at = (t + n as isize) as usize % n;
                let k = (t + inv.edge as isize) as usize;
                let (l, r) = (zr[at] * inv.times[k], zi[at] * inv.times[k]);
                let (mut wl, mut wr) = (0.0f64, 0.0f64);
                for &(bin, amp, phase, pan) in &partials {
                    let x = 2.0 * PI * f64::from(bin) * t as f64 / n as f64 + f64::from(phase);
                    wl += f64::from(amp * (1.0 - pan)) * x.cos();
                    wr += f64::from(amp * pan) * x.cos();
                }
                worst = worst.max((f64::from(l) - wl).abs().max((f64::from(r) - wr).abs()));
            }
            let db = 20.0 * worst.log10();
            let most = match quality {
                Quality::Eco => -62.0,
                _ => -84.0,
            };
            assert!(db < most, "{quality:?}: out by {db:.1} dB");
        }
    }
}

#[cfg(test)]
mod cost {
    use super::super::quality::{Quality, Setup};
    use super::*;

    #[test]
    #[ignore = "a measurement"]
    fn what_a_partial_and_a_transform_cost() {
        let setup = Setup::of(Quality::Good, 48_000.0);
        let n = setup.size;
        let kernel = Kernel::new(n, setup.window, setup.reach);
        let mut s = Spectrum::new(n, setup.reach);
        let mut fft = Fft::new(n);
        let (mut zr, mut zi) = (vec![0.0; n], vec![0.0; n]);
        let bins: Vec<f32> = (0..1000).map(|k| 1.0 + k as f32 * 0.2137).collect();
        let began = std::time::Instant::now();
        for _ in 0..1000 {
            s.clear(n, setup.reach);
            for &b in &bins {
                s.add(&kernel, std::hint::black_box(b), [0.6, 0.8], 0.3, 0.2);
            }
        }
        println!(
            "a partial: {:.1} ns",
            began.elapsed().as_nanos() as f64 / 1e6
        );
        // The same, each partial in bins of its own.
        let apart: Vec<f32> = (0..1000)
            .map(|k| 1.0 + (k * 8 % 240) as f32 + 0.37)
            .collect();
        let began = std::time::Instant::now();
        for _ in 0..1000 {
            s.clear(n, setup.reach);
            for &b in &apart {
                s.add(&kernel, std::hint::black_box(b), [0.6, 0.8], 0.3, 0.2);
            }
        }
        println!(
            "a partial, apart: {:.1} ns",
            began.elapsed().as_nanos() as f64 / 1e6
        );
        let began = std::time::Instant::now();
        for _ in 0..1000 {
            s.finish(&mut zr, &mut zi);
        }
        println!(
            "finishing: {:.0} ns",
            began.elapsed().as_nanos() as f64 / 1e3
        );
        let began = std::time::Instant::now();
        for _ in 0..1000 {
            inverse(&mut fft, &mut zr, &mut zi);
        }
        println!(
            "a transform of {n}: {:.0} ns",
            began.elapsed().as_nanos() as f64 / 1e3
        );
    }
}
