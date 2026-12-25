//! **The SID's waves added together**, which are nothing of the kind.
//!
//! Choose two of its waves at once and their twelve wires are joined: a wire
//! either wave holds down is down. That much is an AND, and it is most of the
//! sound: thin, nasal, full of holes. In the real chip the wires also pull on
//! their neighbours, so a lone bit standing among bits that are down goes down
//! too, differently in each chip ever made. That part is *approximated* here,
//! by a pull that halves with each place along; the character is right and the
//! exact levels are no particular chip's.

use std::sync::OnceLock;

use super::tone::Table;

/// The three that are not simply a wave: triangle and saw, and what becomes of
/// the triangle, and of both, when the pulse joins in and is high.
pub struct Joined {
    pub tri_saw: Table,
    pub pulse_tri: Table,
    pub pulse_saw: Table,
    pub all: Table,
}

const BITS: usize = 12;
const STEPS: usize = 1 << BITS;

impl Joined {
    /// Ask off the audio thread the first time.
    pub fn get() -> &'static Joined {
        static JOINED: OnceLock<Joined> = OnceLock::new();
        JOINED.get_or_init(|| Joined {
            tri_saw: table(|n| tri(n) & n, 0.52, 0.62),
            pulse_tri: table(tri, 0.46, 0.55),
            pulse_saw: table(|n| n, 0.5, 0.6),
            all: table(|n| tri(n) & n, 0.55, 0.7),
        })
    }
}

/// The triangle's wires: the counter's, one place up, turned over in the second
/// half.
fn tri(n: usize) -> usize {
    let n = if n & (STEPS / 2) == 0 { n } else { !n };
    (n << 1) & (STEPS - 1)
}

/// A bit stays up if enough of what is around it is, the nearest counting most.
/// `far` is how much less each place along counts.
fn table(wires: impl Fn(usize) -> usize, far: f32, enough: f32) -> Table {
    let level = |n: usize| {
        let bits = wires(n);
        let mut out = 0usize;
        for i in (0..BITS).filter(|i| bits >> i & 1 == 1) {
            let (mut up, mut all) = (0.0, 0.0);
            for j in 0..BITS {
                let w = far.powi(i.abs_diff(j) as i32);
                all += w;
                if bits >> j & 1 == 1 {
                    up += w;
                }
            }
            if up > enough * all {
                out |= 1 << i;
            }
        }
        out as f32 * 2.0 / (STEPS - 1) as f32 - 1.0
    };
    let levels: Vec<f32> = (0..STEPS).map(level).collect();
    Table::of(&levels, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_waves_are_thinner_than_either_and_not_silent() {
        let j = Joined::get();
        for (name, t) in [
            ("triangle and saw", &j.tri_saw),
            ("pulse and triangle", &j.pulse_tri),
            ("pulse and saw", &j.pulse_saw),
            ("all", &j.all),
        ] {
            let y = t.levels();
            let mean = y.iter().sum::<f32>() / y.len() as f32;
            let top = y.iter().copied().fold(-1.0, f32::max);
            assert!(mean < -0.05, "{name}: {mean}");
            assert!(top > -0.01, "{name}: {top}");
        }
        // What was down on both is down on the one.
        assert_eq!(tri(0), 0);
        assert_eq!(tri(STEPS - 1), 0);
        assert_eq!(tri(STEPS / 2 - 1), STEPS - 2);
    }
}
