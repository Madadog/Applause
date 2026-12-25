//! **How a piano is strung**: what every key's strings and its hammer are,
//! from one end of the keyboard to the other.
//!
//! A guitar has six strings and a slider for each thing about them does. A
//! piano has more than two hundred, and none of what matters about them goes
//! evenly up the keyboard: the bass strings are wound and far too short for
//! their notes, the lowest keys have one string, the next two and the rest
//! three, the hammers get lighter as the strings get lighter much faster. A
//! slider and a tilt cannot say that. So an instrument may be *strung as* one
//! of the pianos here, and then the sliders say what middle C is like and this
//! says how the other keys differ from it.
//!
//! Where the numbers are from:
//!
//! * **Stiffness.** Fletcher's `B` over the keyboard is two straight lines on
//!   paper with a logarithmic side, one for the plain strings and one for the
//!   wound (Rigaud, David and Daudet, *A parametric model and estimation
//!   techniques for the inharmonicity and tuning of the piano*, JASA 2013);
//!   theirs are the two for a grand, and a shorter piano has a higher line for
//!   its bass. A grand measured here string by string lies within a sixth of
//!   them from A1 to C7.
//! * **Tuning.** A tuner makes octaves that do not beat, and the partials of
//!   stiff strings are sharp, so the top is tuned sharp and the bottom flat
//!   (Railsback 1938). Worked out from the same two lines: the treble by
//!   octaves of 2 to 1, the bass by 6 to 3.
//! * **Two decays.** What the strings of a key have in common the bridge takes
//!   quickly, and the rest stays (Weinreich 1977). How quickly, and how slowly,
//!   is as measured on that grand at six dynamics and thirty keys, and within
//!   what Cheng, Dixon and Mauch (2015) drew for another.
//! * **Hammers.** Their weight beside the strings', how long they touch and
//!   how much harder the felt is when it is hit harder: Chaigne and Askenfelt
//!   (1994), who measured three keys of a grand, with a line through them.
//!
//! No two strings of a real unison are in tune, and no two keys are out of
//! tune alike. How far apart each key's are is drawn here by lot, the same for
//! a key every time: some keys beat slowly, a few hardly at all, as on a piano
//! that was tuned last week.

/// What an instrument may be strung as.
pub const STRUNG: &[&str] = &[
    "as the sliders say",
    "a concert grand",
    "a small grand",
    "an upright",
];

/// One kind of piano.
struct Piano {
    /// `ln B` of its wound strings at key 0, and how it falls a key.
    wound: (f32, f32),
    /// The first key with two strings, and with three.
    two: f32,
    three: f32,
    /// Times as long as a concert grand rings, in the bass and in the middle.
    lasts: (f32, f32),
    /// Times as fast the bridge takes what the strings have in common.
    takes: f32,
}

/// `ln B` of the plain strings of any of them, and how it grows a key.
const PLAIN: (f32, f32) = (-13.64, 0.0926);

const PIANOS: [Piano; 3] = [
    Piano {
        wound: (-6.87, -0.0847),
        two: 35.0,
        three: 41.0,
        lasts: (1.0, 1.0),
        takes: 1.0,
    },
    Piano {
        wound: (-6.05, -0.0847),
        two: 35.0,
        three: 44.0,
        lasts: (0.75, 0.9),
        takes: 1.1,
    },
    Piano {
        wound: (-5.35, -0.088),
        two: 34.0,
        three: 47.0,
        lasts: (0.55, 0.75),
        takes: 1.3,
    },
];

/// What one key is, beside middle C.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Keyed {
    /// How many strings it has, and how many waves that is: a string by
    /// itself swings two ways, up and down and from side to side, and the
    /// bridge takes the one and hardly the other, as it does with what two
    /// strings have in common and what they do not.
    pub strings: usize,
    pub waves: usize,
    /// Times what middle C has of each of these.
    pub stiff: f32,
    pub ring: f32,
    pub high: f32,
    pub weight: f32,
    pub contact: f32,
    pub place: f32,
    /// dB a second that what its strings have in common loses to the bridge,
    /// more than each loses by itself.
    pub prompt: f32,
    /// How much harder the felt gets as it is pressed: the power.
    pub power: f32,
    /// How far each of its strings is from the note, the furthest of any key
    /// being 1, and how much of the hammer each gets.
    pub off: [f32; 3],
    pub share: [f32; 3],
}

/// Chance for string `n` of `key`, -1 to 1, and the same every time.
fn lot(key: u32, n: u32) -> f32 {
    let mut x = key.wrapping_mul(0x9E37_79B9) ^ n.wrapping_mul(0x85EB_CA6B) ^ 0x2545_F491;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

fn piano(strung: usize) -> Option<&'static Piano> {
    PIANOS.get(strung.checked_sub(1)?)
}

/// Fletcher's `B` of `key`.
fn stiff(p: &Piano, key: f32) -> f32 {
    (PLAIN.0 + PLAIN.1 * key).exp() + (p.wound.0 + p.wound.1 * key).exp()
}

/// dB a second one string of a concert grand loses by itself.
fn slow(key: f32) -> f32 {
    let over = |at: f32, wide: f32| 1.0 / (1.0 + (-(key - at) / wide).exp());
    0.6 + 0.2 * over(52.0, 5.0) + 8.0 * over(92.0, 6.0)
}

/// dB a second more that what the strings of a key of a concert grand have in
/// common loses, which is what the bridge takes.
fn prompt(key: f32) -> f32 {
    match key - 60.0 {
        // In the top two octaves the bridge takes what three strings do
        // together in a tenth of a second, and the note is what is left: a
        // tick, and a thin ringing a long way under it.
        // And least of all an octave and a half above the middle, where a
        // piano sings (Cheng, Dixon and Mauch).
        up if up >= 0.0 => {
            let sings = 7.0 * (-((key - 82.0) / 9.0).powi(2)).exp();
            (21.0 - sings) * (1.0 + 1.2 / (1.0 + (-(key - 95.0) / 3.5).exp()))
        }
        // Half as much an octave down, and from there half as much again every
        // six keys: the bass bridge is at the edge of the board, where it
        // gives least.
        down => (21.0 * 2f32.powf(down.max(-12.0) / 14.0 + (down + 12.0).min(0.0) / 6.0)).max(2.5),
    }
}

/// What `key` of a piano strung as `strung` is; `None` for the sliders' own.
pub fn keyed(strung: usize, key: f32) -> Option<Keyed> {
    let p = piano(strung)?;
    let key = key.clamp(0.0, 127.0);
    let up = (key - 60.0) / 12.0;
    let strings = match key {
        k if k < p.two => 1,
        k if k < p.three => 2,
        _ => 3,
    };
    // A shorter piano rings less long where its strings are shorter than they
    // should be, which is at the bottom.
    let low = ((60.0 - key) / 30.0).clamp(0.0, 1.0);
    let lasts = p.lasts.1 + (p.lasts.0 - p.lasts.1) * low;
    let k = key.round() as u32;
    let waves = strings.max(2);
    // No key's strings are alike, and no two keys' are unlike in the same way:
    // one of three is left where it was, the two others taken away from it by
    // different amounts, and which one and how far is the key's own.
    let far = 0.55 + 0.45 * lot(k, 0).abs();
    let turn = (lot(k, 1) + 1.0) * 1.5;
    let mut off = match waves {
        2 => [-0.5 * far, 0.5 * far, 0.0],
        _ => {
            let apart = [-far, 0.3 * far * (1.0 + lot(k, 2)), far * 0.7];
            std::array::from_fn(|n| apart[(n + turn as usize) % 3])
        }
    };
    if lot(k, 3) < 0.0 {
        off = off.map(|o| -o);
    }
    let mean = off[..waves].iter().sum::<f32>() / waves as f32;
    // Tuners hear beats, and a beat a second is a quarter of a cent at the top
    // and four cents at the bottom.
    let wide = match up {
        up if up > 0.0 => 0.95 + 0.85 * (up - 2.0).max(0.0),
        _ => 0.95 * 2f32.powf(-0.4 * up).min(3.0),
    };
    for o in &mut off[..waves] {
        *o = wide * (*o - mean);
    }
    Some(Keyed {
        strings,
        waves,
        stiff: stiff(p, key) / stiff(p, 60.0),
        ring: lasts * slow(60.0) / slow(key),
        high: lasts * 2f32.powf(-up / 2.0).min(2.0),
        // Bass hammers are heavier, but nothing like as much heavier as the
        // strings are: three octaves up the hammer weighs more than its strings,
        // and at the bottom a twentieth of them.
        weight: 2f32.powf(up * if up < 0.0 { 0.15 } else { 0.88 }),
        contact: 2f32.powf(-up * if up < 0.0 { 0.62 } else { 0.5 }),
        place: 1.0 - 0.42 * ((key - 64.0) / 44.0).clamp(0.0, 1.0).powf(1.5),
        prompt: p.takes * prompt(key),
        power: (2.3 + 0.7 * (key - 36.0) / 60.0).clamp(2.2, 3.1),
        off,
        share: std::array::from_fn(|n| 1.0 + 0.07 * lot(k, n as u32 + 8)),
    })
}

/// Keys the corrections of [`revoiced`] are given at, and from one to the
/// next they go evenly.
const AT: [f32; 8] = [24.0, 48.0, 60.0, 72.0, 78.0, 84.0, 90.0, 108.0];

fn between(table: &[f32; 8], key: f32) -> f32 {
    let n = AT.iter().rposition(|at| *at <= key).unwrap_or(0).min(AT.len() - 2);
    let x = ((key - AT[n]) / (AT[n + 1] - AT[n])).clamp(0.0, 1.0);
    table[n] + (table[n + 1] - table[n]) * x
}

/// Times as fast the bridge takes what a key's strings have in common:
/// from an octave over middle C a recorded grand is 20 dB down in a third of
/// a second to two thirds and a recorded upright in a quarter, and these keys
/// took two to three times as long. (Not as much faster as that: what is
/// left then rings on in a real piano, and here there is less of it left.)
const PROMPT: [f32; 8] = [1.0, 1.0, 1.0, 1.05, 1.25, 1.5, 1.3, 1.0];
/// Times as long the felt is on the string: the second to fourth partials of
/// those keys were 9 dB over a recorded grand's, at every loudness.
const CONTACT: [f32; 8] = [1.0, 1.0, 1.0, 1.12, 1.32, 1.38, 1.1, 1.0];

/// A key **voiced again**, against two recorded pianos note by note: what
/// [`keyed`] says with the two octaves from C5 put nearer to them. Beside a
/// recorded grand, soft, middling and loud, the keys from C5 to A6 were 2.0,
/// 2.6 and 2.7 times as long getting 20 dB down, and are 1.1, 1.4 and 2.5;
/// and their second to fourth partials were 8.7, 8.7 and 9.5 dB over its, and
/// are 3.5, 3.2 and 7.9. (The instrument has its board ring 70 % as long
/// with it: under C3 a note was 53 ms getting to its loudest, a recorded one
/// 31, and is 38.)
pub fn revoiced(k: Keyed, key: f32) -> Keyed {
    Keyed {
        prompt: k.prompt * between(&PROMPT, key),
        contact: k.contact * between(&CONTACT, key),
        ..k
    }
}

/// Cents `key` is tuned away from where twelve equal steps would put it.
pub fn tuned(strung: usize, key: f32) -> f32 {
    let Some(p) = piano(strung) else { return 0.0 };
    let plain = |k: f32| (PLAIN.0 + PLAIN.1 * k).exp();
    let wound = |k: f32| (p.wound.0 + p.wound.1 * k).exp();
    // An octave of 2 to 1 is 2600 B cents too wide, and B is nearly twice as
    // much by the top of it; one of 6 to 3 is 31 000 B, and every octave below
    // adds a third as much again.
    1270.0 * (plain(key) - plain(69.0)) - 39_100.0 * (wound(key) - wound(69.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rigaud, David and Daudet's figure 4, and the grand measured here.
    #[test]
    fn a_grand_is_as_stiff_as_grands_are() {
        let p = piano(1).unwrap();
        for (key, least, most) in [
            (21.0, 1.2e-4, 4e-4),
            (33.0, 6e-5, 1.6e-4),
            (45.0, 6e-5, 1.2e-4),
            (60.0, 2.5e-4, 3.7e-4),
            (72.0, 7e-4, 1.1e-3),
            (84.0, 2.1e-3, 3.2e-3),
            (96.0, 6.5e-3, 1.1e-2),
        ] {
            let b = stiff(p, key);
            assert!((least..most).contains(&b), "{key}: {b:.2e}");
        }
        // And the shorter the piano, the stiffer its bass.
        assert!(stiff(piano(3).unwrap(), 21.0) > 2.5 * stiff(p, 21.0));
    }

    /// Railsback's curve: a few cents either way over the middle four octaves,
    /// 20 to 40 sharp at the top, flat at the bottom and the more so the
    /// shorter the piano.
    #[test]
    fn a_piano_is_tuned_as_tuners_tune() {
        for strung in 1..=3 {
            assert!(tuned(strung, 69.0).abs() < 1e-3);
            for key in 48..=84 {
                let t = tuned(strung, key as f32);
                assert!(t.abs() < 5.0, "{strung} {key}: {t}");
            }
            let top = tuned(strung, 108.0);
            assert!((20.0..40.0).contains(&top), "{strung}: {top}");
            for key in 21..108 {
                assert!(tuned(strung, key as f32 + 1.0) > tuned(strung, key as f32));
            }
        }
        let low: Vec<f32> = (1..=3).map(|s| tuned(s, 21.0)).collect();
        assert!((-14.0..-4.0).contains(&low[0]), "{low:?}");
        assert!((-40.0..-18.0).contains(&low[2]), "{low:?}");
        assert!(low[1] < low[0] && low[2] < low[1]);
    }

    #[test]
    fn every_key_is_a_key_and_the_same_every_time() {
        for strung in 1..=3 {
            for key in 0..128 {
                let k = keyed(strung, key as f32).unwrap();
                assert_eq!(Some(k), keyed(strung, key as f32));
                let all = [
                    k.stiff, k.ring, k.high, k.weight, k.contact, k.place, k.prompt,
                ];
                assert!(
                    all.iter().all(|x| x.is_finite() && *x > 0.0),
                    "{key}: {k:?}"
                );
                assert!((1..=3).contains(&k.strings));
                assert!(k.waves >= 2 && k.waves >= k.strings);
                let sum: f32 = k.off[..k.waves].iter().sum();
                assert!(sum.abs() < 1e-4 && k.off.iter().all(|o| o.abs() <= 9.0));
            }
            let c = keyed(strung, 60.0).unwrap();
            assert!((c.stiff - 1.0).abs() < 1e-6 && (c.weight - 1.0).abs() < 1e-6);
        }
        assert_eq!(keyed(0, 60.0), None);
        assert_eq!(keyed(9, 60.0), None);
        // No two keys are out of tune alike.
        let a = keyed(1, 60.0).unwrap().off;
        let b = keyed(1, 61.0).unwrap().off;
        assert_ne!(a, b);
    }
}
