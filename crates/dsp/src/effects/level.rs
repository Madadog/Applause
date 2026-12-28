//! **Levels, by the handful**: what the limiter, the multiband compressor and
//! the transient shaper share. Decibels both ways as a few multiplications each,
//! so that the compiler does four or eight at once; the curve of a soft clip;
//! and the last of a signal kept in one piece.
//!
//! Inside them a level is held in *octaves*, the base-two logarithm of an
//! amplitude, because that is what a float has in it already. One is 6.02 dB
//! ([`DB`]).
//!
//! Everything here is plain sums in a fixed order, so it gives the same bits
//! whatever the machine can do at once.

/// Decibels in an octave of level.
pub(crate) const DB: f32 = 6.020_6;

/// The logarithm of `x` to the base two, to about two parts in ten million of
/// an octave either side of one: under a hundred-thousandth of a decibel.
/// Nothing, and anything that is not a number, is a very low level.
#[inline]
pub(crate) fn log2(x: f32) -> f32 {
    // Either way round, so that what is not a number loses.
    let x = if x > 1e-30 { x } else { 1e-30 };
    let bits = x.to_bits();
    // The exponent, of a mantissa from √½ to √2.
    let whole = (bits.wrapping_sub(0x3f35_04f3) as i32) >> 23;
    let part = f32::from_bits(bits.wrapping_sub((whole << 23) as u32));
    let t = (part - 1.0) / (part + 1.0);
    let q = t * t;
    whole as f32 + t * (2.885_39 + q * (0.961_796_7 + q * (0.577_078 + q * 0.412_198_6)))
}

/// Two to the `x`, to about three parts in a million, for anything between
/// −100 and 100. The synthesizer's own asks for a whole number by a cast, which
/// a compiler does one at a time because of what a cast has to do with what is
/// not a number; here adding a large one leaves it in the last bits.
#[inline]
pub(crate) fn exp2(x: f32) -> f32 {
    const LARGE: f32 = 12_582_912.0;
    let x = if x > -100.0 { x } else { -100.0 };
    let x = if x < 100.0 { x } else { 100.0 };
    let held = x + LARGE;
    let part = x - (held - LARGE);
    let y = 1.0
        + part
            * (std::f32::consts::LN_2
                + part
                    * (0.240_226_5 + part * (0.055_504_1 + part * (0.009_618 + part * 0.001_333))));
    y * f32::from_bits((held.to_bits() << 23).wrapping_add(127 << 23))
}

/// An amplitude in decibels.
#[inline]
pub(crate) fn db(x: f32) -> f32 {
    DB * log2(x)
}

/// Decibels as an amplitude.
#[inline]
pub(crate) fn lin(db: f32) -> f32 {
    exp2(db * (1.0 / DB))
}

/// How round a soft clip is: it gives way from this much under its top, as a
/// share of it.
pub(crate) const ROUND: f32 = crate::parts::curve::ROUND;

/// What a soft clip at `top` adds to `x`: exactly nothing until it is within
/// [`ROUND`] of it, and from there the parabola that is level where it gets to
/// the top.
#[inline]
pub(crate) fn clipped(x: f32, top: f32) -> f32 {
    let over = x.abs() - top * (1.0 - ROUND);
    let bent = if over > 0.0 { over } else { 0.0 };
    let wide = 2.0 * ROUND * top;
    let part = if bent < wide { bent } else { wide };
    let off = part * part / (2.0 * wide) + (bent - part);
    -off.copysign(x)
}

/// The highest that each of `N` signals has been of late: for at least three
/// times [`Highest::each`] samples and never for more than four. A note that
/// has a peak in every three of them is one level, and one that dies away goes
/// down in steps and never up, which something that lets go a while after the
/// last peak does not manage.
#[derive(Clone, Copy)]
pub(crate) struct Highest<const N: usize> {
    /// The highest in each of the last four stretches, the newest last.
    of: [[f32; N]; 4],
    left: [f32; N],
    pub(crate) each: [f32; N],
}

impl<const N: usize> Highest<N> {
    pub(crate) const fn new() -> Self {
        Self {
            of: [[0.0; N]; 4],
            left: [0.0; N],
            each: [1.0; N],
        }
    }

    /// As if they had been at `x` for a while.
    pub(crate) fn fill(&mut self, x: [f32; N]) {
        self.of = [x; 4];
        self.left = [0.0; N];
    }

    #[inline(always)]
    pub(crate) fn step(&mut self, x: &[f32; N]) -> [f32; N] {
        let most = |a: f32, b: f32| if a > b { a } else { b };
        let mut out = [0.0; N];
        let [a, b, c, d] = &mut self.of;
        for i in 0..N {
            let x = x[i].abs();
            let left = self.left[i] - 1.0;
            let next = left < 0.0;
            a[i] = if next { b[i] } else { a[i] };
            b[i] = if next { c[i] } else { b[i] };
            c[i] = if next { d[i] } else { c[i] };
            d[i] = if next { x } else { most(d[i], x) };
            self.left[i] = if next { self.each[i] - 1.0 } else { left };
            out[i] = most(most(a[i], b[i]), most(c[i], d[i]));
        }
        out
    }
}

/// The last `keep` samples of a signal, always in one piece, with room for
/// another chunk after them.
pub(crate) struct Line {
    buf: Vec<f32>,
    keep: usize,
    end: usize,
}

/// Samples past the end that may be looked at (and mean nothing), so that
/// eight at a time can run over it.
pub(crate) const PAD: usize = 8;

impl Line {
    pub(crate) fn new(keep: usize) -> Self {
        let room = 512;
        Self {
            buf: vec![0.0; keep + room + PAD],
            keep,
            end: keep,
        }
    }

    /// As if it had been `x` for ever.
    pub(crate) fn fill(&mut self, x: f32) {
        self.buf.fill(x);
        self.end = self.keep;
    }

    /// Room for `n` more, to be filled in.
    #[inline]
    pub(crate) fn more(&mut self, n: usize) -> &mut [f32] {
        if self.end + n + PAD > self.buf.len() {
            let from = self.end - self.keep;
            self.buf.copy_within(from..self.end, 0);
            self.end = self.keep;
        }
        self.end += n;
        &mut self.buf[self.end - n..self.end]
    }

    /// From `ago` samples before the end to the end, and [`PAD`] after it.
    #[inline]
    pub(crate) fn since(&self, ago: usize) -> &[f32] {
        &self.buf[self.end - ago..self.end + PAD]
    }
}

/// The largest there is in `x`, either way.
#[inline]
pub(crate) fn peak(x: &[f32]) -> f32 {
    let mut most = [0.0f32; 8];
    let (eights, rest) = x.as_chunks::<8>();
    for eight in eights {
        for (m, x) in most.iter_mut().zip(eight) {
            let x = x.abs();
            *m = if x > *m { x } else { *m };
        }
    }
    let rest = rest.iter();
    rest.fold(most.into_iter().fold(0.0, f32::max), |m, x| m.max(x.abs()))
}

/// How many samples there are before either side says anything.
pub(crate) fn silent(l: &[f32], r: &[f32]) -> usize {
    let says = |(l, r): (&f32, &f32)| *l != 0.0 || *r != 0.0;
    let first = l.iter().zip(r).position(says);
    first.unwrap_or(l.len().min(r.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_are_right_to_a_thousandth() {
        for k in -1_200..=400 {
            let want = k as f32 * 0.1;
            let x = 10f64.powf(f64::from(want) / 20.0) as f32;
            assert!((db(x) - want).abs() < 1e-4, "{want}: {}", db(x));
            let back = f64::from(lin(want));
            let off = 20.0 * (back / 10f64.powf(f64::from(want) / 20.0)).log10();
            assert!(off.abs() < 1e-4, "{want}: {off}");
        }
        assert_eq!(lin(0.0), 1.0);
        assert_eq!(db(1.0), 0.0);
        assert!(db(0.0) < -500.0 && db(f32::NAN) < -500.0);
    }

    #[test]
    fn a_soft_clip_is_a_line_and_then_a_level_with_no_corner() {
        let top = 0.8;
        let y = |x: f32| x + clipped(x, top);
        assert_eq!(clipped(0.559, top), 0.0);
        let mut last = 0.0;
        for k in 0..3_000 {
            let x = k as f32 * 0.001;
            let now = y(x);
            assert!(now >= last - 1e-6 && now <= top + 1e-6, "{x}: {now}");
            assert_eq!(y(-x), -now);
            last = now;
        }
        assert!((y(5.0) - top).abs() < 1e-5);
        let slope = |x: f32| (y(x + 1e-3) - y(x - 1e-3)) / 2e-3;
        assert!((slope(0.56) - 1.0).abs() < 0.01 && slope(1.04).abs() < 0.01);
    }

    #[test]
    fn a_steady_note_is_one_level_and_a_dying_one_only_goes_down() {
        let mut high = Highest::<2>::new();
        high.each = [170.0, 170.0];
        let mut last = [2.0f32; 2];
        for k in 0..96_000 {
            let t = k as f32 / 48_000.0;
            let x = (std::f32::consts::TAU * 50.0 * t).cos();
            let is = high.step(&[x, x * (-t * 3.0).exp()]);
            if k > 1_000 {
                assert!((is[0] - 1.0).abs() < 1e-3, "{k}: {}", is[0]);
                assert!(is[1] <= last[1] + 1e-6, "{k}: {} after {}", is[1], last[1]);
            }
            last = is;
        }
    }

    #[test]
    fn a_line_keeps_what_it_was_given() {
        let mut line = Line::new(100);
        let mut at = 0;
        for n in [1usize, 64, 13, 64, 64, 7].iter().cycle().take(200) {
            for x in line.more(*n) {
                *x = at as f32;
                at += 1;
            }
            let last = &line.since(100)[..100];
            let from = at - 100;
            for (k, x) in last.iter().enumerate() {
                assert_eq!(*x, (from + k as i32).max(0) as f32);
            }
        }
    }
}
