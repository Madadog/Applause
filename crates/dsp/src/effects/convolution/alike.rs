//! **Sines and powers that come out the same on every machine.**
//!
//! `f32::sin` and its like are the system's, and systems do not agree on the
//! last bit: a newer C library rounds more of them correctly than an older one.
//! A response is made of a million of these, so the same spring was not quite
//! the same on two machines. Nobody could hear it, but the picture of it was two
//! pixels off.
//!
//! These are worked out in 64 bits and rounded once. Systems differ in the last
//! of the 64, if anywhere, which is far below what is kept. They take a little
//! longer, and so are for what is worked out off the audio thread.
//! `tests/convolution_alike.rs` holds the places to it.

/// A function of one number.
macro_rules! rounded {
    ($($name:ident),*) => {$(
        #[inline]
        pub fn $name(x: f32) -> f32 {
            f64::from(x).$name() as f32
        }
    )*};
}
rounded!(sin, cos, asin, exp, log2);

/// `x` to the power of `y`.
#[inline]
pub fn powf(x: f32, y: f32) -> f32 {
    f64::from(x).powf(f64::from(y)) as f32
}
