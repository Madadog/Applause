//! **Eight numbers at once**, on whatever the machine has for it.
//!
//! A sum that is written once over [`Eight`] is compiled three times: for AVX2
//! (one register of eight), for SSE2 (two of four, on every x86-64) and as
//! plain loops, for any other machine. Which of them runs is found out once,
//! when a processor is prepared ([`Path::best`]), and does not change what
//! comes out: every operation here is one IEEE rounding, done in the order it
//! is written, whichever way it is carried out. That is why nothing here
//! multiplies and adds in one step (FMA rounds once where two steps round
//! twice), and why the two roundings that differ between machines are pinned
//! down: [`Eight::least`] and [`Eight::most`] give their second operand when
//! the first is not a number, and [`Eight::whole`] may only be asked for what
//! fits.
//!
//! How to use it: write `#[inline(always)] fn work<E: Eight>(…)`, and call it
//! through [`on_path!`](crate::parts::wide::on_path), which has the compiler
//! make the AVX2 copy with AVX2 allowed in all of it. Loops over `[f32; 8]` in
//! such a function come out eight abreast too; the operations here are for
//! where the compiler has to be told.
//!
//! A closure is not `#[inline(always)]`, and one that the compiler leaves by itself
//! is compiled without AVX2: each of its operations is then a call. Anything over
//! [`Eight`] that is more than a step or two, and `map` on an array of them, is
//! better a function or a loop. It is ten times quicker.

use std::num::Wrapping;
use std::ops::{Add, Div, Mul, Sub};

/// Which of the three runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Avx2,
    Sse2,
    Plain,
}

impl Path {
    /// The quickest this machine has.
    pub fn best() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            if std::arch::is_x86_feature_detected!("avx2") {
                return Self::Avx2;
            }
            Self::Sse2
        }
        #[cfg(not(target_arch = "x86_64"))]
        Self::Plain
    }

    /// All that can run here, for a test to hold against one another.
    pub fn all() -> Vec<Self> {
        let mut all = vec![Self::Plain];
        if cfg!(target_arch = "x86_64") {
            all.push(Self::Sse2);
        }
        if Self::best() == Self::Avx2 {
            all.push(Self::Avx2);
        }
        all
    }
}

/// Run `$work::<E>(args)` with `E` for the path, the AVX2 one compiled with
/// AVX2 allowed throughout.
macro_rules! on_path {
    ($path:expr, $work:ident($($arg:ident: $ty:ty),* $(,)?)) => {{
        #[cfg(target_arch = "x86_64")]
        #[target_feature(enable = "avx2")]
        fn avx2($($arg: $ty),*) {
            $work::<$crate::parts::wide::Avx>($($arg),*)
        }
        match $path {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: this path is only chosen where the machine says it has
            // AVX2.
            $crate::parts::wide::Path::Avx2 => unsafe { avx2($($arg),*) },
            #[cfg(target_arch = "x86_64")]
            $crate::parts::wide::Path::Sse2 => {
                $work::<$crate::parts::wide::Sse>($($arg),*)
            }
            // Such a machine always has something better, so that the plain
            // one is there only for the tests to hold the others against.
            #[cfg(all(target_arch = "x86_64", not(test)))]
            $crate::parts::wide::Path::Plain => {
                $work::<$crate::parts::wide::Sse>($($arg),*)
            }
            #[cfg(not(all(target_arch = "x86_64", not(test))))]
            _ => $work::<$crate::parts::wide::Loops>($($arg),*),
        }
    }};
}
pub(crate) use on_path;

/// Run `$work::<$E>(args)`, inside what is compiled for `$E` already, as a function
/// by itself. Without this everything ends up in the one function that
/// [`on_path!`] makes, once for every place it is used from; and what a compiler
/// needs for a function grows much faster than the function does. It costs a call,
/// so it is for what does a lot at a time.
macro_rules! apart {
    ($E:ty, $work:ident($($arg:ident: $ty:ty),* $(,)?)) => {{
        #[cfg(target_arch = "x86_64")]
        #[target_feature(enable = "avx2")]
        #[inline(never)]
        fn avx2($($arg: $ty),*) {
            $work::<$crate::parts::wide::Avx>($($arg),*)
        }
        #[inline(never)]
        fn other<E: $crate::parts::wide::Eight>($($arg: $ty),*) {
            $work::<E>($($arg),*)
        }
        if <$E as $crate::parts::wide::Eight>::AVX2 {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: there are eight of this kind only where the machine says it
            // has AVX2.
            unsafe {
                avx2($($arg),*)
            }
        } else {
            other::<$E>($($arg),*)
        }
    }};
}
pub(crate) use apart;

/// Eight `f32`s.
pub trait Eight:
    Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self>
{
    /// Eight whole numbers of 32 bits, which wrap.
    type Whole: EightWhole<Real = Self>;
    /// Whether these are the ones that need AVX2.
    const AVX2: bool = false;

    fn all(x: f32) -> Self;
    fn of(x: &[f32; 8]) -> Self;
    fn put(self, to: &mut [f32; 8]);

    /// The four numbers at each of eight places, the first of each together,
    /// and so on.
    ///
    /// # Safety
    ///
    /// There must be four at every one of them.
    unsafe fn rows(at: &[*const f32; 8]) -> [Self; 4];
    /// The same from between the four at one place and the four at another, for each
    /// of eight: at `along` 0 from the first and at 1 from the second. It is mixed
    /// before it is turned on its side where that is quicker, which comes to the same.
    ///
    /// # Safety
    ///
    /// There must be four at every one of them.
    #[inline(always)]
    unsafe fn between(a: &[*const f32; 8], b: &[*const f32; 8], along: Self) -> [Self; 4] {
        // SAFETY: the caller's.
        let (mut a, b) = unsafe { (Self::rows(a), Self::rows(b)) };
        for (a, b) in a.iter_mut().zip(b) {
            *a = *a + along * (b - *a);
        }
        a
    }
    /// Eight rows of eight, turned on their side: the first of each together,
    /// and so on.
    fn turned(rows: [Self; 8]) -> [Self; 8];

    /// The lesser, and `o` where `self` is not a number.
    fn least(self, o: Self) -> Self;
    /// The greater, likewise.
    fn most(self, o: Self) -> Self;
    fn abs(self) -> Self;
    fn sqrt(self) -> Self;
    /// This, with the sign of `o`.
    fn signed(self, o: Self) -> Self;
    /// This where `a < b`, and nothing where not.
    fn where_less(self, a: Self, b: Self) -> Self;
    /// This where `a < b`, and `o` where not.
    fn or(self, o: Self, a: Self, b: Self) -> Self;
    /// Without its fraction. Only for what fits in 32 bits, which
    /// [`within`](Self::within) sees to.
    fn whole(self) -> Self::Whole;
    /// Whether any of them is less than the one it is held against.
    fn any_less(self, o: Self) -> bool;

    /// The greatest of the eight.
    #[inline(always)]
    fn top(self) -> f32 {
        let x = self.each();
        let of = |a: f32, b: f32| if a > b { a } else { b };
        let [a, b, c, d] = [0, 1, 2, 3].map(|k| of(x[k], x[k + 4]));
        of(of(a, b), of(c, d))
    }

    #[inline(always)]
    fn within(self, low: f32, high: f32) -> Self {
        self.least(Self::all(high)).most(Self::all(low))
    }

    /// Without its whole part, for anything from −1 up that fits in 31 bits: 0
    /// to just under 1.
    #[inline(always)]
    fn part(self) -> Self {
        let up = self + Self::all(1.0);
        (up - up.whole().real()).within(0.0, JUST_UNDER)
    }

    #[inline(always)]
    fn each(self) -> [f32; 8] {
        let mut out = [0.0; 8];
        self.put(&mut out);
        out
    }

    /// What each of four comes to when all of it is added up: its second half to
    /// its first, then every other one of the four that leaves, then those two.
    #[inline(always)]
    fn sums(of: [Self; 4]) -> [f32; 4] {
        of.map(|x| {
            let x = x.each();
            let four = [0, 1, 2, 3].map(|k| x[k] + x[k + 4]);
            (four[0] + four[2]) + (four[1] + four[3])
        })
    }

    /// Eight times four numbers: the first of each together, and so on.
    #[inline(always)]
    fn fours(of: [&[f32; 4]; 8]) -> [Self; 4] {
        // SAFETY: each of them is four.
        unsafe { Self::rows(&of.map(|x| x.as_ptr())) }
    }

    /// How many of the eight there are: only the first, for an `f32`.
    const MANY: usize = 8;
}

/// The greatest number under 1.
pub const JUST_UNDER: f32 = 1.0 - f32::EPSILON / 2.0;

/// Eight whole numbers of 32 bits, with or without a sign as they are used.
pub trait EightWhole: Copy + std::fmt::Debug + Add<Output = Self> + Sub<Output = Self> {
    type Real: Eight;

    fn all(x: u32) -> Self;
    fn of(x: &[u32; 8]) -> Self;
    fn put(self, to: &mut [u32; 8]);
    /// Read as having a sign.
    fn real(self) -> Self::Real;
    /// The same bits, read as an `f32`.
    fn bits(self) -> Self::Real;
    /// `n` bits up or down, nothing coming in; `n` under 32.
    fn up(self, n: u32) -> Self;
    fn down(self, n: u32) -> Self;
    /// The bits in which the two differ.
    fn differ(self, o: Self) -> Self;

    #[inline(always)]
    fn each(self) -> [u32; 8] {
        let mut out = [0; 8];
        self.put(&mut out);
        out
    }
}

// -- as loops --

/// Eight in an array.
#[derive(Clone, Copy, Debug)]
#[repr(align(32))]
pub struct Loops([f32; 8]);
#[derive(Clone, Copy, Debug)]
#[repr(align(32))]
pub struct LoopsWhole([u32; 8]);

macro_rules! in_loops {
    ($($op:ident $f:ident $s:tt),*) => {$(
        impl $op for Loops {
            type Output = Self;
            #[inline(always)]
            fn $f(self, o: Self) -> Self {
                Self(std::array::from_fn(|k| self.0[k] $s o.0[k]))
            }
        }
    )*};
}
in_loops!(Add add +, Sub sub -, Mul mul *, Div div /);

impl Loops {
    #[inline(always)]
    fn with(self, o: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        Self(std::array::from_fn(|k| f(self.0[k], o.0[k])))
    }
}

impl Eight for Loops {
    type Whole = LoopsWhole;

    #[inline(always)]
    fn all(x: f32) -> Self {
        Self([x; 8])
    }
    #[inline(always)]
    fn of(x: &[f32; 8]) -> Self {
        Self(*x)
    }
    #[inline(always)]
    fn put(self, to: &mut [f32; 8]) {
        *to = self.0;
    }
    #[inline(always)]
    unsafe fn rows(at: &[*const f32; 8]) -> [Self; 4] {
        // SAFETY: the caller's.
        let rows = at.map(|p| unsafe { p.cast::<[f32; 4]>().read_unaligned() });
        std::array::from_fn(|n| Self(std::array::from_fn(|k| rows[k][n])))
    }
    #[inline(always)]
    fn turned(rows: [Self; 8]) -> [Self; 8] {
        std::array::from_fn(|n| Self(std::array::from_fn(|k| rows[k].0[n])))
    }
    #[inline(always)]
    fn least(self, o: Self) -> Self {
        self.with(o, |a, b| if a < b { a } else { b })
    }
    #[inline(always)]
    fn most(self, o: Self) -> Self {
        self.with(o, |a, b| if a > b { a } else { b })
    }
    #[inline(always)]
    fn abs(self) -> Self {
        Self(self.0.map(f32::abs))
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        Self(self.0.map(f32::sqrt))
    }
    #[inline(always)]
    fn signed(self, o: Self) -> Self {
        self.with(o, |a, b| a.abs().copysign(b))
    }
    #[inline(always)]
    fn where_less(self, a: Self, b: Self) -> Self {
        Self(std::array::from_fn(|k| {
            if a.0[k] < b.0[k] {
                self.0[k]
            } else {
                0.0
            }
        }))
    }
    #[inline(always)]
    fn or(self, o: Self, a: Self, b: Self) -> Self {
        Self(std::array::from_fn(|k| match a.0[k] < b.0[k] {
            true => self.0[k],
            false => o.0[k],
        }))
    }
    #[inline(always)]
    fn whole(self) -> LoopsWhole {
        LoopsWhole(self.0.map(|x| x as i32 as u32))
    }
    #[inline(always)]
    fn any_less(self, o: Self) -> bool {
        self.0.iter().zip(&o.0).any(|(a, b)| a < b)
    }
}

impl Add for LoopsWhole {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k].wrapping_add(o.0[k])))
    }
}

impl Sub for LoopsWhole {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k].wrapping_sub(o.0[k])))
    }
}

impl EightWhole for LoopsWhole {
    type Real = Loops;

    #[inline(always)]
    fn all(x: u32) -> Self {
        Self([x; 8])
    }
    #[inline(always)]
    fn of(x: &[u32; 8]) -> Self {
        Self(*x)
    }
    #[inline(always)]
    fn put(self, to: &mut [u32; 8]) {
        *to = self.0;
    }
    #[inline(always)]
    fn real(self) -> Loops {
        Loops(self.0.map(|x| x as i32 as f32))
    }
    #[inline(always)]
    fn bits(self) -> Loops {
        Loops(self.0.map(f32::from_bits))
    }
    #[inline(always)]
    fn up(self, n: u32) -> Self {
        Self(self.0.map(|x| x << n))
    }
    #[inline(always)]
    fn down(self, n: u32) -> Self {
        Self(self.0.map(|x| x >> n))
    }
    #[inline(always)]
    fn differ(self, o: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] ^ o.0[k]))
    }
}

#[cfg(target_arch = "x86_64")]
pub use x86::{Avx, Sse};

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::{Eight, EightWhole};
    use std::arch::x86_64::*;
    use std::mem::transmute;
    use std::ops::{Add, Div, Mul, Sub};

    /// Eight in two registers of SSE2's.
    #[derive(Clone, Copy, Debug)]
    pub struct Sse(__m128, __m128);
    #[derive(Clone, Copy, Debug)]
    pub struct SseWhole(__m128i, __m128i);

    /// Eight in one of AVX2's. Made only in code that is reached through
    /// [`on_path!`](super::on_path), where the machine has said it has them.
    #[derive(Clone, Copy, Debug)]
    pub struct Avx(__m256);
    #[derive(Clone, Copy, Debug)]
    pub struct AvxWhole(__m256i);

    // SAFETY, for every `unsafe` in this module that says no more: these are
    // sums on values, with no pointers in them, or an array taken for a
    // register of its size and the other way about (which is what a load and a
    // store are, and what the ones in the library are too, after they have
    // looked in a debug build whether the two overlap). They need the instructions they
    // are named for: SSE2 is part of x86-64 itself, and an `Avx` is only ever
    // made where there is AVX2.
    macro_rules! both {
        ($($op:ident $f:ident $sse:ident $avx:ident),*) => {$(
            impl $op for Sse {
                type Output = Self;
                #[inline(always)]
                fn $f(self, o: Self) -> Self {
                    unsafe { Self($sse(self.0, o.0), $sse(self.1, o.1)) }
                }
            }
            impl $op for Avx {
                type Output = Self;
                #[inline(always)]
                fn $f(self, o: Self) -> Self {
                    unsafe { Self($avx(self.0, o.0)) }
                }
            }
        )*};
    }
    both!(
        Add add _mm_add_ps _mm256_add_ps,
        Sub sub _mm_sub_ps _mm256_sub_ps,
        Mul mul _mm_mul_ps _mm256_mul_ps,
        Div div _mm_div_ps _mm256_div_ps
    );

    macro_rules! both_whole {
        ($($op:ident $f:ident $sse:ident $avx:ident),*) => {$(
            impl $op for SseWhole {
                type Output = Self;
                #[inline(always)]
                fn $f(self, o: Self) -> Self {
                    unsafe { Self($sse(self.0, o.0), $sse(self.1, o.1)) }
                }
            }
            impl $op for AvxWhole {
                type Output = Self;
                #[inline(always)]
                fn $f(self, o: Self) -> Self {
                    unsafe { Self($avx(self.0, o.0)) }
                }
            }
        )*};
    }
    both_whole!(
        Add add _mm_add_epi32 _mm256_add_epi32,
        Sub sub _mm_sub_epi32 _mm256_sub_epi32
    );

    impl Sse {
        #[inline(always)]
        fn each_half(self, f: impl Fn(__m128) -> __m128) -> Self {
            Self(f(self.0), f(self.1))
        }
        #[inline(always)]
        fn with(self, o: Self, f: impl Fn(__m128, __m128) -> __m128) -> Self {
            Self(f(self.0, o.0), f(self.1, o.1))
        }
    }

    /// The four numbers from `at` on.
    ///
    /// # Safety
    ///
    /// There must be four there.
    #[inline(always)]
    unsafe fn four(at: *const f32) -> __m128 {
        // SAFETY: the caller's.
        unsafe { transmute::<[f32; 4], __m128>(*at.cast::<[f32; 4]>()) }
    }

    /// Four rows of four, turned on their side.
    #[inline(always)]
    fn turned([a, b, c, d]: [__m128; 4]) -> [__m128; 4] {
        unsafe {
            let (t0, t1) = (_mm_unpacklo_ps(a, b), _mm_unpackhi_ps(a, b));
            let (t2, t3) = (_mm_unpacklo_ps(c, d), _mm_unpackhi_ps(c, d));
            [
                _mm_movelh_ps(t0, t2),
                _mm_movehl_ps(t2, t0),
                _mm_movelh_ps(t1, t3),
                _mm_movehl_ps(t3, t1),
            ]
        }
    }

    /// What each of four fours comes to, every other one of it first.
    #[inline(always)]
    fn sums(of: [__m128; 4]) -> [f32; 4] {
        let [a, b, c, d] = turned(of);
        unsafe {
            let all = _mm_add_ps(_mm_add_ps(a, c), _mm_add_ps(b, d));
            transmute::<__m128, [f32; 4]>(all)
        }
    }

    impl Eight for Sse {
        type Whole = SseWhole;

        #[inline(always)]
        fn sums(of: [Self; 4]) -> [f32; 4] {
            sums(of.map(|x| unsafe { _mm_add_ps(x.0, x.1) }))
        }

        #[inline(always)]
        fn all(x: f32) -> Self {
            unsafe { Self(_mm_set1_ps(x), _mm_set1_ps(x)) }
        }
        #[inline(always)]
        fn of(x: &[f32; 8]) -> Self {
            let [a, b] = unsafe { transmute::<[f32; 8], [__m128; 2]>(*x) };
            Self(a, b)
        }
        #[inline(always)]
        fn put(self, to: &mut [f32; 8]) {
            *to = unsafe { transmute::<[__m128; 2], [f32; 8]>([self.0, self.1]) };
        }
        #[inline(always)]
        unsafe fn rows(at: &[*const f32; 8]) -> [Self; 4] {
            // SAFETY: the caller's.
            let at = |k: usize| unsafe { four(at[k]) };
            let a = turned([at(0), at(1), at(2), at(3)]);
            let b = turned([at(4), at(5), at(6), at(7)]);
            [
                Self(a[0], b[0]),
                Self(a[1], b[1]),
                Self(a[2], b[2]),
                Self(a[3], b[3]),
            ]
        }
        #[inline(always)]
        fn turned(r: [Self; 8]) -> [Self; 8] {
            let a = turned([r[0].0, r[1].0, r[2].0, r[3].0]);
            let b = turned([r[4].0, r[5].0, r[6].0, r[7].0]);
            let c = turned([r[0].1, r[1].1, r[2].1, r[3].1]);
            let d = turned([r[4].1, r[5].1, r[6].1, r[7].1]);
            [
                Self(a[0], b[0]),
                Self(a[1], b[1]),
                Self(a[2], b[2]),
                Self(a[3], b[3]),
                Self(c[0], d[0]),
                Self(c[1], d[1]),
                Self(c[2], d[2]),
                Self(c[3], d[3]),
            ]
        }
        #[inline(always)]
        fn least(self, o: Self) -> Self {
            self.with(o, |a, b| unsafe { _mm_min_ps(a, b) })
        }
        #[inline(always)]
        fn most(self, o: Self) -> Self {
            self.with(o, |a, b| unsafe { _mm_max_ps(a, b) })
        }
        #[inline(always)]
        fn abs(self) -> Self {
            self.each_half(|x| unsafe { _mm_andnot_ps(_mm_set1_ps(-0.0), x) })
        }
        #[inline(always)]
        fn sqrt(self) -> Self {
            self.each_half(|x| unsafe { _mm_sqrt_ps(x) })
        }
        #[inline(always)]
        fn signed(self, o: Self) -> Self {
            self.with(o, |a, b| unsafe {
                let sign = _mm_set1_ps(-0.0);
                _mm_or_ps(_mm_andnot_ps(sign, a), _mm_and_ps(sign, b))
            })
        }
        #[inline(always)]
        fn where_less(self, a: Self, b: Self) -> Self {
            unsafe {
                Self(
                    _mm_and_ps(self.0, _mm_cmplt_ps(a.0, b.0)),
                    _mm_and_ps(self.1, _mm_cmplt_ps(a.1, b.1)),
                )
            }
        }
        #[inline(always)]
        fn or(self, o: Self, a: Self, b: Self) -> Self {
            #[inline(always)]
            fn half(x: __m128, o: __m128, a: __m128, b: __m128) -> __m128 {
                unsafe {
                    let mask = _mm_cmplt_ps(a, b);
                    _mm_or_ps(_mm_and_ps(mask, x), _mm_andnot_ps(mask, o))
                }
            }
            Self(half(self.0, o.0, a.0, b.0), half(self.1, o.1, a.1, b.1))
        }
        #[inline(always)]
        fn whole(self) -> SseWhole {
            unsafe { SseWhole(_mm_cvttps_epi32(self.0), _mm_cvttps_epi32(self.1)) }
        }
        #[inline(always)]
        fn any_less(self, o: Self) -> bool {
            unsafe {
                let (a, b) = (_mm_cmplt_ps(self.0, o.0), _mm_cmplt_ps(self.1, o.1));
                _mm_movemask_ps(_mm_or_ps(a, b)) != 0
            }
        }
    }

    impl EightWhole for SseWhole {
        type Real = Sse;

        #[inline(always)]
        fn all(x: u32) -> Self {
            unsafe { Self(_mm_set1_epi32(x as i32), _mm_set1_epi32(x as i32)) }
        }
        #[inline(always)]
        fn of(x: &[u32; 8]) -> Self {
            let [a, b] = unsafe { transmute::<[u32; 8], [__m128i; 2]>(*x) };
            Self(a, b)
        }
        #[inline(always)]
        fn put(self, to: &mut [u32; 8]) {
            *to = unsafe { transmute::<[__m128i; 2], [u32; 8]>([self.0, self.1]) };
        }
        #[inline(always)]
        fn real(self) -> Sse {
            unsafe { Sse(_mm_cvtepi32_ps(self.0), _mm_cvtepi32_ps(self.1)) }
        }
        #[inline(always)]
        fn bits(self) -> Sse {
            unsafe { Sse(_mm_castsi128_ps(self.0), _mm_castsi128_ps(self.1)) }
        }
        #[inline(always)]
        fn up(self, n: u32) -> Self {
            unsafe {
                let n = _mm_cvtsi32_si128(n as i32);
                Self(_mm_sll_epi32(self.0, n), _mm_sll_epi32(self.1, n))
            }
        }
        #[inline(always)]
        fn down(self, n: u32) -> Self {
            unsafe {
                let n = _mm_cvtsi32_si128(n as i32);
                Self(_mm_srl_epi32(self.0, n), _mm_srl_epi32(self.1, n))
            }
        }
        #[inline(always)]
        fn differ(self, o: Self) -> Self {
            unsafe { Self(_mm_xor_si128(self.0, o.0), _mm_xor_si128(self.1, o.1)) }
        }
    }

    /// The four numbers at the `k`th of eight places, and those at the fourth after it.
    ///
    /// # Safety
    ///
    /// There must be four at both.
    #[inline(always)]
    unsafe fn two(at: &[*const f32; 8], k: usize) -> __m256 {
        // SAFETY: the caller's.
        unsafe {
            let low = _mm256_castps128_ps256(four(at[k]));
            _mm256_insertf128_ps::<1>(low, four(at[k + 4]))
        }
    }

    /// Four times two fours, turned on their side.
    #[inline(always)]
    fn fours([a, b, c, d]: [__m256; 4]) -> [Avx; 4] {
        unsafe {
            let (t0, t1) = (_mm256_unpacklo_ps(a, b), _mm256_unpackhi_ps(a, b));
            let (t2, t3) = (_mm256_unpacklo_ps(c, d), _mm256_unpackhi_ps(c, d));
            [
                Avx(_mm256_shuffle_ps::<0x44>(t0, t2)),
                Avx(_mm256_shuffle_ps::<0xEE>(t0, t2)),
                Avx(_mm256_shuffle_ps::<0x44>(t1, t3)),
                Avx(_mm256_shuffle_ps::<0xEE>(t1, t3)),
            ]
        }
    }

    impl Eight for Avx {
        type Whole = AvxWhole;
        const AVX2: bool = true;

        #[inline(always)]
        fn sums(of: [Self; 4]) -> [f32; 4] {
            sums(of.map(|x| unsafe {
                _mm_add_ps(_mm256_castps256_ps128(x.0), _mm256_extractf128_ps::<1>(x.0))
            }))
        }

        #[inline(always)]
        fn all(x: f32) -> Self {
            unsafe { Self(_mm256_set1_ps(x)) }
        }
        #[inline(always)]
        fn of(x: &[f32; 8]) -> Self {
            Self(unsafe { transmute::<[f32; 8], __m256>(*x) })
        }
        #[inline(always)]
        fn put(self, to: &mut [f32; 8]) {
            *to = unsafe { transmute::<__m256, [f32; 8]>(self.0) };
        }
        #[inline(always)]
        unsafe fn rows(at: &[*const f32; 8]) -> [Self; 4] {
            // SAFETY: the caller's.
            unsafe { fours([two(at, 0), two(at, 1), two(at, 2), two(at, 3)]) }
        }
        #[inline(always)]
        unsafe fn between(a: &[*const f32; 8], b: &[*const f32; 8], along: Self) -> [Self; 4] {
            // SAFETY: the caller's.
            unsafe {
                let along = [
                    _mm256_permute_ps::<0x00>(along.0),
                    _mm256_permute_ps::<0x55>(along.0),
                    _mm256_permute_ps::<0xAA>(along.0),
                    _mm256_permute_ps::<0xFF>(along.0),
                ];
                let mut all = along;
                for k in 0..4 {
                    let (a, b) = (Self(two(a, k)), Self(two(b, k)));
                    all[k] = (a + Self(along[k]) * (b - a)).0;
                }
                fours(all)
            }
        }
        #[inline(always)]
        fn turned(r: [Self; 8]) -> [Self; 8] {
            /// Four rows of eight, each half turned on its side.
            #[inline(always)]
            fn halves(a: Avx, b: Avx, c: Avx, d: Avx) -> [__m256; 4] {
                unsafe {
                    let (t0, t1) = (_mm256_unpacklo_ps(a.0, b.0), _mm256_unpackhi_ps(a.0, b.0));
                    let (t2, t3) = (_mm256_unpacklo_ps(c.0, d.0), _mm256_unpackhi_ps(c.0, d.0));
                    [
                        _mm256_shuffle_ps::<0x44>(t0, t2),
                        _mm256_shuffle_ps::<0xEE>(t0, t2),
                        _mm256_shuffle_ps::<0x44>(t1, t3),
                        _mm256_shuffle_ps::<0xEE>(t1, t3),
                    ]
                }
            }
            let a = halves(r[0], r[1], r[2], r[3]);
            let b = halves(r[4], r[5], r[6], r[7]);
            let low = |k: usize| unsafe { Self(_mm256_permute2f128_ps::<0x20>(a[k], b[k])) };
            let high = |k: usize| unsafe { Self(_mm256_permute2f128_ps::<0x31>(a[k], b[k])) };
            [
                low(0),
                low(1),
                low(2),
                low(3),
                high(0),
                high(1),
                high(2),
                high(3),
            ]
        }
        #[inline(always)]
        fn least(self, o: Self) -> Self {
            unsafe { Self(_mm256_min_ps(self.0, o.0)) }
        }
        #[inline(always)]
        fn most(self, o: Self) -> Self {
            unsafe { Self(_mm256_max_ps(self.0, o.0)) }
        }
        #[inline(always)]
        fn abs(self) -> Self {
            unsafe { Self(_mm256_andnot_ps(_mm256_set1_ps(-0.0), self.0)) }
        }
        #[inline(always)]
        fn sqrt(self) -> Self {
            unsafe { Self(_mm256_sqrt_ps(self.0)) }
        }
        #[inline(always)]
        fn signed(self, o: Self) -> Self {
            unsafe {
                let sign = _mm256_set1_ps(-0.0);
                let size = _mm256_andnot_ps(sign, self.0);
                Self(_mm256_or_ps(size, _mm256_and_ps(sign, o.0)))
            }
        }
        #[inline(always)]
        fn where_less(self, a: Self, b: Self) -> Self {
            unsafe {
                let mask = _mm256_cmp_ps::<_CMP_LT_OQ>(a.0, b.0);
                Self(_mm256_and_ps(self.0, mask))
            }
        }
        #[inline(always)]
        fn or(self, o: Self, a: Self, b: Self) -> Self {
            unsafe {
                let mask = _mm256_cmp_ps::<_CMP_LT_OQ>(a.0, b.0);
                Self(_mm256_blendv_ps(o.0, self.0, mask))
            }
        }
        #[inline(always)]
        fn whole(self) -> AvxWhole {
            unsafe { AvxWhole(_mm256_cvttps_epi32(self.0)) }
        }
        #[inline(always)]
        fn any_less(self, o: Self) -> bool {
            unsafe { _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LT_OQ>(self.0, o.0)) != 0 }
        }
    }

    impl EightWhole for AvxWhole {
        type Real = Avx;

        #[inline(always)]
        fn all(x: u32) -> Self {
            unsafe { Self(_mm256_set1_epi32(x as i32)) }
        }
        #[inline(always)]
        fn of(x: &[u32; 8]) -> Self {
            Self(unsafe { transmute::<[u32; 8], __m256i>(*x) })
        }
        #[inline(always)]
        fn put(self, to: &mut [u32; 8]) {
            *to = unsafe { transmute::<__m256i, [u32; 8]>(self.0) };
        }
        #[inline(always)]
        fn real(self) -> Avx {
            unsafe { Avx(_mm256_cvtepi32_ps(self.0)) }
        }
        #[inline(always)]
        fn bits(self) -> Avx {
            unsafe { Avx(_mm256_castsi256_ps(self.0)) }
        }
        #[inline(always)]
        fn up(self, n: u32) -> Self {
            unsafe { Self(_mm256_sll_epi32(self.0, _mm_cvtsi32_si128(n as i32))) }
        }
        #[inline(always)]
        fn down(self, n: u32) -> Self {
            unsafe { Self(_mm256_srl_epi32(self.0, _mm_cvtsi32_si128(n as i32))) }
        }
        #[inline(always)]
        fn differ(self, o: Self) -> Self {
            unsafe { Self(_mm256_xor_si256(self.0, o.0)) }
        }
    }
}

// -- sums made of those --

/// The sine of `x` half turns, `x` from −1 to 1, to two parts in ten million.
///
/// The best polynomial of its length for the cosine of a quarter turn either
/// way of the top, in the square of how far from it. Its terms are added in
/// pairs, not one after the other: a loop that feeds itself waits for this.
#[inline(always)]
pub fn sine<E: Eight>(x: E) -> E {
    let z = x.abs() - E::all(0.5);
    let q = z * z;
    let low = E::all(0.999_999_95) - E::all(4.934_793) * q;
    let high = E::all(4.058_412) - E::all(1.331_880_2) * q;
    let top = E::all(0.219_696_8);
    let q2 = q * q;
    (low + q2 * (high + q2 * top)).signed(x)
}

/// How much is left of a sine, any sine, on the average over a stretch in which it
/// goes round by `turns`, either way: that is the sine in the middle of it, times
/// the sine of half as many turns over how long that is on a circle. One that goes
/// all the way round is not there, and neither is one that goes further. To a
/// hundred thousandth.
#[inline(always)]
pub fn left_of_sine<E: Eight>(turns: E) -> E {
    let q = (turns * turns).least(E::all(1.0));
    let q2 = q * q;
    let low = E::all(0.999_997_3) - E::all(1.644_784) * q;
    let high = E::all(0.810_428_3) - E::all(0.186_741_7) * q;
    low + q2 * (high + q2 * E::all(0.021_110_8))
}

/// Two to the `x`, to three parts in a million, for anything between −100 and
/// 100.
#[inline(always)]
pub fn exp2<E: Eight>(x: E) -> E {
    let x = x.within(-100.0, 100.0);
    // Over nothing, so that dropping the fraction is rounding down.
    let whole = (x + E::all(127.5)).whole();
    let part = x - (whole.real() - E::all(127.0));
    let p2 = part * part;
    let low = E::all(1.0) + E::all(std::f32::consts::LN_2) * part;
    let mid = E::all(0.240_226_5) + E::all(0.055_504_1) * part;
    let high = E::all(0.009_618) + E::all(0.001_333) * part;
    let y = low + p2 * (mid + p2 * high);
    y * whole.up(23).bits()
}

// -- as one --

/// `x` without its fraction, or the nearest there is to it in 31 bits. `as i32`
/// says what comes of any number at all, and that the compiler does not do
/// several at a time.
#[inline(always)]
pub(crate) fn whole(x: f32) -> i32 {
    const MOST: f32 = 2_147_483_520.0;
    let x = if x < MOST { x } else { MOST };
    let x = if x > -MOST { x } else { -MOST };
    // SAFETY: that is a number an `i32` holds, whatever `x` was.
    unsafe { x.to_int_unchecked() }
}

/// The first of the eight and none of the others, for a sum that is written for
/// eight and has one to do: that is quicker without the seven. What is asked for
/// all of the eight gives nothing for those.
impl Eight for f32 {
    type Whole = Wrapping<u32>;
    const MANY: usize = 1;

    #[inline(always)]
    fn all(x: f32) -> Self {
        x
    }
    #[inline(always)]
    fn of(x: &[f32; 8]) -> Self {
        x[0]
    }
    #[inline(always)]
    fn put(self, to: &mut [f32; 8]) {
        *to = [self, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    }
    #[inline(always)]
    unsafe fn rows(at: &[*const f32; 8]) -> [Self; 4] {
        // SAFETY: the caller's.
        unsafe { at[0].cast::<[f32; 4]>().read_unaligned() }
    }
    #[inline(always)]
    fn turned(rows: [Self; 8]) -> [Self; 8] {
        [rows[0], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
    }
    #[inline(always)]
    fn least(self, o: Self) -> Self {
        if self < o {
            self
        } else {
            o
        }
    }
    #[inline(always)]
    fn most(self, o: Self) -> Self {
        if self > o {
            self
        } else {
            o
        }
    }
    #[inline(always)]
    fn abs(self) -> Self {
        f32::abs(self)
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        f32::sqrt(self)
    }
    #[inline(always)]
    fn signed(self, o: Self) -> Self {
        self.copysign(o)
    }
    #[inline(always)]
    fn where_less(self, a: Self, b: Self) -> Self {
        self.or(0.0, a, b)
    }
    #[inline(always)]
    fn or(self, o: Self, a: Self, b: Self) -> Self {
        if a < b {
            self
        } else {
            o
        }
    }
    #[inline(always)]
    fn whole(self) -> Wrapping<u32> {
        Wrapping(whole(self) as u32)
    }
    #[inline(always)]
    fn any_less(self, o: Self) -> bool {
        self < o
    }
}

impl EightWhole for Wrapping<u32> {
    type Real = f32;

    #[inline(always)]
    fn all(x: u32) -> Self {
        Self(x)
    }
    #[inline(always)]
    fn of(x: &[u32; 8]) -> Self {
        Self(x[0])
    }
    #[inline(always)]
    fn put(self, to: &mut [u32; 8]) {
        *to = [self.0, 0, 0, 0, 0, 0, 0, 0];
    }
    #[inline(always)]
    fn real(self) -> f32 {
        self.0 as i32 as f32
    }
    #[inline(always)]
    fn bits(self) -> f32 {
        f32::from_bits(self.0)
    }
    #[inline(always)]
    fn up(self, n: u32) -> Self {
        Self(self.0 << n)
    }
    #[inline(always)]
    fn down(self, n: u32) -> Self {
        Self(self.0 >> n)
    }
    #[inline(always)]
    fn differ(self, o: Self) -> Self {
        self ^ o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_that_goes_all_the_way_round_is_not_there() {
        for k in -200..=200 {
            let turns = f64::from(k) / 100.0;
            let x = std::f64::consts::PI * turns;
            let to_be = match turns.abs() {
                0.0 => 1.0,
                t if t < 1.0 => x.sin() / x,
                _ => 0.0,
            };
            let is = f64::from(left_of_sine(Loops::all(turns as f32)).each()[0]);
            assert!((is - to_be).abs() < 2e-5, "{turns}: {is} and not {to_be}");
        }
    }

    /// Everything there is to do to `a` and `b`, one after another.
    #[inline(always)]
    fn everything<E: Eight>(a: &[f32; 8], b: &[f32; 8], out: &mut Vec<u32>) {
        let (x, y) = (E::of(a), E::of(b));
        let say = &mut |x: E| out.extend(x.each().map(f32::to_bits));
        say(x + y);
        say(x - y);
        say(x * y);
        say(x.least(y));
        say(x.most(y));
        say(x.abs().sqrt());
        say(x.signed(y));
        say(x.where_less(x, y));
        say(x.or(y, x, y));
        say(x / (y.abs() + E::all(0.25)));
        say(E::all(f32::from(u8::from(x.any_less(y)))));
        say(x.within(-1.0, 1e6).part());
        E::turned([x, y, x + y, x - y, x * y, y + y, x + x, x * x])
            .into_iter()
            .for_each(&mut *say);
        let whole = x.within(-1e9, 1e9).whole();
        say(whole.real());
        say((whole + E::Whole::all(77)).up(3).down(5).real());
        say(whole.differ(whole.down(7)).real());
        say((whole - E::of(b).within(-9.0, 9.0).whole()).real());
        say(sine(x.within(-1.0, 1.0)));
        say(exp2(y));
        let [p, q, r, s] = E::sums([x, y, x * y, x - y]);
        say(E::of(&[p, q, r, s, 0.0, 0.0, 0.0, 0.0]));
        let long: [f32; 40] = std::array::from_fn(|k| k as f32 * 0.37);
        let at = std::array::from_fn(|k| long[(k * 5) % 36..].as_ptr());
        // SAFETY: the furthest starts four from the end.
        unsafe { E::rows(&at) }.into_iter().for_each(say);
    }

    #[test]
    fn every_path_gives_the_same_bits() {
        let mut seed = 1u32;
        let mut some = |size: f32| -> [f32; 8] {
            std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed as i32 as f32 / 2f32.powi(31)) * size
            })
        };
        for k in 0..2_000 {
            let mut a = some([1.0, 40.0, 1e-3, 1e8][k % 4]);
            let mut b = some([1.0, 90.0, 1e-30, 1e-3][(k / 4) % 4]);
            if k % 50 == 7 {
                (a[3], b[3], b[5]) = (f32::NAN, 0.25, -0.0);
            }
            let runs: Vec<Vec<u32>> = Path::all()
                .into_iter()
                .map(|path| {
                    let mut out = Vec::new();
                    let to = &mut out;
                    let (a, b) = (&a, &b);
                    on_path!(
                        path,
                        everything(a: &[f32; 8], b: &[f32; 8], to: &mut Vec<u32>)
                    );
                    // Which not-a-number it is may differ, and is never heard.
                    let nan = |x: u32| f32::from_bits(x).is_nan();
                    out.iter().map(|x| if nan(*x) { 1 } else { *x }).collect()
                })
                .collect();
            assert!(runs.windows(2).all(|w| w[0] == w[1]), "{a:?} and {b:?}");
        }
    }

    #[test]
    fn the_sine_and_the_power_are_near_enough() {
        for k in -2_000..2_000 {
            let x = k as f32 / 2_000.0;
            let is = sine(Loops::all(x)).each()[0];
            let to_be = (f64::from(x) * std::f64::consts::PI).sin();
            assert!((f64::from(is) - to_be).abs() < 2.5e-7, "sin {x}: {is}");
            let x = k as f32 * 0.021;
            let is = exp2(Loops::all(x)).each()[0];
            let to_be = f64::from(x).exp2();
            assert!((f64::from(is) / to_be - 1.0).abs() < 4e-6, "2^{x}: {is}");
        }
    }
}
