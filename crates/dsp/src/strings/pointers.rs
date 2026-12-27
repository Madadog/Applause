//! **Pointers that turn and shrink**, eight side by side: the modes of a body,
//! and the partials of the high strings that ring [along](super::along).

use crate::parts::wide::{self, on_path, Path};

/// Eight modes side by side, each a pointer that turns and shrinks.
#[derive(Clone, Copy, Default)]
pub(super) struct Eight {
    pub c: [f32; 8],
    pub s: [f32; 8],
    /// How much each side hears.
    pub l: [f32; 8],
    pub r: [f32; 8],
    pub re: [f32; 8],
    pub im: [f32; 8],
}

/// Eight of them where the processor keeps them while they turn.
struct Turning<E> {
    c: E,
    s: E,
    re: E,
    im: E,
}

impl<E: wide::Eight> Turning<E> {
    #[inline(always)]
    fn of(m: &Eight) -> Self {
        Turning {
            c: E::of(&m.c),
            s: E::of(&m.s),
            re: E::of(&m.re),
            im: E::of(&m.im),
        }
    }

    /// One sample on: each turned and shrunk, and shaken with `x`.
    #[inline(always)]
    fn turn(&mut self, x: E) {
        let (re, im) = (self.re, self.im);
        self.re = self.c * re - self.s * im + x;
        self.im = self.s * re + self.c * im;
    }

    /// Back where they are kept. The quick ones are gone long before the slow
    /// ones are, and numbers smaller than a processor likes are slow.
    #[inline(always)]
    fn rest(self, m: &mut Eight) {
        let size = self.re.abs() + self.im.abs();
        let there = E::all(1.0).where_less(E::all(1e-15), size);
        (self.re * there).put(&mut m.re);
        (self.im * there).put(&mut m.im);
    }
}

/// Shake all of `eights` with `x`, and add what each of the eight does to what
/// each of them has done: to be added up once, when all there are have been, for
/// a sum over a few that stand side by side is what takes the time. With `r` for
/// both sides, or `l` for what is between them.
///
/// Three eights go together: each sample waits for the one before it, and there
/// is time for two more in between.
#[inline(always)]
pub(super) fn run_apart<E: wide::Eight>(
    eights: &mut [Eight],
    x: &[f32],
    l: &mut [[f32; 8]],
    mut r: Option<&mut [[f32; 8]]>,
) {
    let (threes, rest) = eights.as_chunks_mut();
    for some in threes {
        apart::<E, 3>(some, x, l, r.as_deref_mut());
    }
    let (twos, rest) = rest.as_chunks_mut();
    for some in twos {
        apart::<E, 2>(some, x, l, r.as_deref_mut());
    }
    for some in rest.as_chunks_mut().0 {
        apart::<E, 1>(some, x, l, r.as_deref_mut());
    }
}

#[inline(always)]
fn apart<E: wide::Eight, const N: usize>(
    eights: &mut [Eight; N],
    x: &[f32],
    l: &mut [[f32; 8]],
    r: Option<&mut [[f32; 8]]>,
) {
    let mut all = eights.each_ref().map(Turning::<E>::of);
    let heard = eights.each_ref().map(|m| [E::of(&m.l), E::of(&m.r)]);
    match r {
        Some(r) => {
            for ((x, l), r) in x.iter().zip(l).zip(r) {
                let (mut a, mut b) = (E::of(l), E::of(r));
                for (m, [ml, mr]) in all.iter_mut().zip(heard) {
                    m.turn(E::all(*x));
                    (a, b) = (a + ml * m.re, b + mr * m.re);
                }
                a.put(l);
                b.put(r);
            }
        }
        None => {
            let both = heard.map(|[l, r]| E::all(0.5) * (l + r));
            for (x, l) in x.iter().zip(l) {
                let mut a = E::of(l);
                for (m, both) in all.iter_mut().zip(both) {
                    m.turn(E::all(*x));
                    a = a + both * m.re;
                }
                a.put(l);
            }
        }
    }
    for (m, to) in all.into_iter().zip(eights) {
        m.rest(to);
    }
}

/// Shake `eights` with `x`, each with so much of it as `fed` says, and add what
/// they all do to either side.
pub(super) fn some(
    path: Path,
    eights: &mut [Eight],
    fed: &[[f32; 8]],
    x: &[f32],
    [l, r]: [&mut [f32]; 2],
) {
    on_path!(
        path,
        run_some(eights: &mut [Eight], fed: &[[f32; 8]], x: &[f32], l: &mut [f32], r: &mut [f32])
    );
}

#[inline(always)]
fn run_some<E: wide::Eight>(
    eights: &mut [Eight],
    fed: &[[f32; 8]],
    x: &[f32],
    l: &mut [f32],
    r: &mut [f32],
) {
    let (threes, rest) = eights.as_chunks_mut();
    let (feds, fed) = fed.as_chunks();
    for (some, fed) in threes.iter_mut().zip(feds) {
        added::<E, 3>(some, fed, x, l, r);
    }
    for (some, fed) in rest.as_chunks_mut().0.iter_mut().zip(fed.as_chunks().0) {
        added::<E, 1>(some, fed, x, l, r);
    }
}

#[inline(always)]
fn added<E: wide::Eight, const N: usize>(
    eights: &mut [Eight; N],
    fed: &[[f32; 8]; N],
    x: &[f32],
    l: &mut [f32],
    r: &mut [f32],
) {
    let mut all = eights.each_ref().map(Turning::<E>::of);
    let heard = eights.each_ref().map(|m| [E::of(&m.l), E::of(&m.r)]);
    let fed = fed.each_ref().map(E::of);
    let nothing = E::all(0.0);
    for ((x, l), r) in x.chunks(8).zip(l.chunks_mut(8)).zip(r.chunks_mut(8)) {
        // What each does at each of eight samples, and then those turned on
        // their side: eight sums are had in the time of one.
        let mut parts = [[[nothing; 8]; 2]; N];
        for (j, x) in x.iter().enumerate() {
            for (n, m) in all.iter_mut().enumerate() {
                m.turn(fed[n] * E::all(*x));
                for (part, heard) in parts[n].iter_mut().zip(heard[n]) {
                    part[j] = heard * m.re;
                }
            }
        }
        for [a, b] in parts {
            for (part, out) in [(a, &mut *l), (b, &mut *r)] {
                let sum = E::turned(part).into_iter().fold(nothing, |a, x| a + x);
                for (out, y) in out.iter_mut().zip(sum.each()) {
                    *out += y;
                }
            }
        }
    }
    for (m, to) in all.into_iter().zip(eights) {
        m.rest(to);
    }
}

#[cfg(test)]
mod tests {
    use super::super::touch::Hiss;
    use super::*;

    /// One after another, one sample at a time.
    fn one_by_one(m: &mut Eight, fed: &[f32; 8], x: &[f32]) -> Vec<[f32; 8]> {
        let mut out = Vec::new();
        for x in x {
            for i in 0..8 {
                let re = m.c[i] * m.re[i] - m.s[i] * m.im[i] + fed[i] * x;
                m.im[i] = m.s[i] * m.re[i] + m.c[i] * m.im[i];
                m.re[i] = re;
            }
            out.push(m.re);
        }
        for i in 0..8 {
            let there = m.re[i].abs() + m.im[i].abs() > 1e-15;
            m.re[i] *= f32::from(u8::from(there));
            m.im[i] *= f32::from(u8::from(there));
        }
        out
    }

    fn bits(x: &[f32]) -> Vec<u32> {
        x.iter().map(|x| x.to_bits()).collect()
    }

    /// Whatever they are and however little is left of them.
    #[test]
    fn many_at_a_time_is_one_after_another_on_every_path() {
        let mut dice = Hiss(0x1234_5677);
        for round in 0..40 {
            let many = 1 + round % 7;
            let mut eights = vec![Eight::default(); many];
            for (n, e) in eights.iter_mut().enumerate() {
                for i in 0..8 {
                    let w = 0.02 + 1.5 * dice.draw().abs();
                    let shrink = 1.0 - 0.02 * dice.draw().abs();
                    (e.c[i], e.s[i]) = (shrink * w.cos(), shrink * w.sin());
                    (e.l[i], e.r[i]) = (dice.draw(), dice.draw());
                    // Some of them all but gone, and some gone.
                    let size = [1.0, 1e-14, 1e-16, 0.0][(round + i + n) % 4];
                    (e.re[i], e.im[i]) = (size * dice.draw(), size * dice.draw());
                }
            }
            let x: Vec<f32> = (0..37)
                .map(|n| if n < 20 { dice.draw() } else { 0.0 })
                .collect();
            let hears = |n: usize, i: usize| f32::from(u8::from((round >> ((i + n) % 5)) & 1 == 0));
            let fed: Vec<[f32; 8]> = (0..many)
                .map(|n| std::array::from_fn(|i| hears(n, i)))
                .collect();
            for path in Path::all() {
                let (mut is, mut was) = (eights.clone(), eights.clone());
                let (mut l, mut r) = (vec![[0.25f32; 8]; x.len()], vec![[0.5f32; 8]; x.len()]);
                let (mut wl, mut wr) = (l.clone(), r.clone());
                for m in &mut was {
                    let all = one_by_one(m, &[1.0; 8], &x);
                    for (re, (l, r)) in all.iter().zip(wl.iter_mut().zip(&mut wr)) {
                        for i in 0..8 {
                            l[i] += m.l[i] * re[i];
                            r[i] += m.r[i] * re[i];
                        }
                    }
                }
                let (e, xs, a, b) = (&mut is[..], &x[..], &mut l[..], Some(&mut r[..]));
                on_path!(
                    path,
                    run_apart(
                        e: &mut [Eight],
                        xs: &[f32],
                        a: &mut [[f32; 8]],
                        b: Option<&mut [[f32; 8]]>,
                    )
                );
                assert_eq!(bits(l.as_flattened()), bits(wl.as_flattened()), "{path:?}");
                assert_eq!(bits(r.as_flattened()), bits(wr.as_flattened()), "{path:?}");
                for (is, was) in is.iter().zip(&was) {
                    assert_eq!((bits(&is.re), bits(&is.im)), (bits(&was.re), bits(&was.im)));
                }

                let (mut is, mut was) = (eights.clone(), eights.clone());
                let (mut l, mut r) = (vec![0.25f32; x.len()], vec![0.5f32; x.len()]);
                let (mut wl, mut wr) = (l.clone(), r.clone());
                for (m, fed) in was.iter_mut().zip(&fed) {
                    let all = one_by_one(m, fed, &x);
                    for (re, (l, r)) in all.iter().zip(wl.iter_mut().zip(&mut wr)) {
                        *l += (0..8).fold(0.0, |a, i| a + m.l[i] * re[i]);
                        *r += (0..8).fold(0.0, |a, i| a + m.r[i] * re[i]);
                    }
                }
                some(path, &mut is, &fed, &x, [&mut l, &mut r]);
                assert_eq!((bits(&l), bits(&r)), (bits(&wl), bits(&wr)), "{path:?}");
                for (is, was) in is.iter().zip(&was) {
                    assert_eq!((bits(&is.re), bits(&is.im)), (bits(&was.re), bits(&was.im)));
                }
            }
        }
    }
}
