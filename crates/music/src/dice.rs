//! Chance that can be played back.
//!
//! A roll is a function of *where* it is made, not of how many came before it.
//! Turning a density dial from 40 to 50 then adds notes to what was there
//! instead of dealing a new hand, and bar 7 sounds the same whether or not
//! anybody asked for bars 1 to 6.

/// `0.0..1.0`, always the same for the same arguments. `salt` names the
/// question, so two questions about one place get unrelated answers.
pub(crate) fn roll(seed: u64, salt: &str, a: i64, b: i64) -> f32 {
    (mix(seed, salt, a, b) >> 40) as f32 / (1u64 << 24) as f32
}

/// `0..n`.
pub(crate) fn pick(seed: u64, salt: &str, a: i64, b: i64, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (mix(seed, salt, a, b) >> 16) as usize % n
}

/// Around zero, `-1.0..1.0`, more often near the middle: the shape of a human
/// being's error.
pub(crate) fn wobble(seed: u64, salt: &str, a: i64, b: i64) -> f32 {
    roll(seed, salt, a, b) - roll(seed ^ 0x5bd1, salt, b, a)
}

fn mix(seed: u64, salt: &str, a: i64, b: i64) -> u64 {
    // FNV over the salt: short strings, and [`finish`] does the scattering.
    let salt = salt.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| {
        (h ^ c as u64).wrapping_mul(0x0100_0000_01b3)
    });
    let h = finish(seed ^ salt);
    let h = finish(h ^ a as u64);
    finish(h ^ (b as u64).rotate_left(32))
}

/// SplitMix64's output step.
fn finish(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_are_even_repeatable_and_unrelated() {
        let many: Vec<f32> = (0..4000).map(|i| roll(7, "x", i, 0)).collect();
        let mean = many.iter().sum::<f32>() / many.len() as f32;
        assert!((mean - 0.5).abs() < 0.02, "{mean}");
        assert!(many.iter().all(|r| (0.0..1.0).contains(r)));
        assert_eq!(roll(7, "x", 3, 0), many[3]);
        assert_ne!(roll(8, "x", 3, 0), many[3]);
        assert_ne!(roll(7, "y", 3, 0), many[3]);
        assert!((0..100).all(|i| wobble(1, "w", i, 2).abs() < 1.0));
        assert!((0..100).all(|i| pick(1, "p", i, 2, 5) < 5));
    }
}
