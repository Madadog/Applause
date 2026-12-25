//! **A phrase as a network reads it**, letter by letter, and how many frames of
//! sound each letter is to have.

use super::Phrase;

/// A vowel is worked out no more than this much longer than the network would
/// have said it, and drawn out for the rest. These networks have heard people
/// talk, and nobody talks with vowels of a second: given frames enough for one
/// they say the vowel and then nothing.
const LONGER: f32 = 1.25;
/// But no shorter than this, in seconds, if the note is not.
const LEAST_VOWEL: f32 = 0.12;

/// Frames for every letter, whole ones, and the frame each sound begins at and
/// the last one ends. `natural` is what the network would have given them.
pub(crate) fn lay_out(
    spelled: &Spelled,
    natural: &[f32],
    phrase: &Phrase,
    per_second: f32,
) -> (Vec<f32>, Vec<usize>) {
    let n = phrase.phones.len();
    let mut own = vec![0.0f32; n];
    for (i, &of) in spelled.of.iter().enumerate() {
        if let Some(own) = own.get_mut(of) {
            *own += natural[i].max(0.1);
        }
    }
    // How long each sound is to be, in frames.
    let wanted: Vec<f32> = phrase
        .phones
        .iter()
        .map(|p| p.long.clamp(0.0, 30.0) * per_second)
        .collect();
    let target: Vec<f32> = match phrase.free {
        true => {
            let by = wanted.iter().sum::<f32>() / own.iter().sum::<f32>().max(1.0);
            own.iter().map(|o| o * by).collect()
        }
        false => {
            let most = |own: f32| (own * LONGER).max(LEAST_VOWEL * per_second);
            let vowel = |i: usize| phrase.phones[i].what.is_vowel();
            let short = |i: usize| {
                if vowel(i) {
                    wanted[i].min(most(own[i]))
                } else {
                    wanted[i]
                }
            };
            (0..n).map(short).collect()
        }
    };
    let mut out = vec![0.0; spelled.ids.len()];
    let mut starts = vec![usize::MAX; n + 1];
    // Counted from the beginning every time, so that what is lost by rounding
    // one letter is made up by the next.
    let (mut due, mut given) = (0.0f32, 0.0f32);
    for (i, &of) in spelled.of.iter().enumerate() {
        if let Some(start) = starts.get_mut(of).filter(|s| **s == usize::MAX) {
            *start = given as usize;
        }
        due += match own.get(of) {
            Some(own) => target[of] * natural[i].max(0.1) / own,
            // The silence round it: a moment, for the first sound to come out
            // of and the last to go into.
            None => natural[i].clamp(1.0, (BESIDE * per_second).max(1.0)),
        };
        out[i] = (due - given).round().max(0.0);
        given += out[i];
        if of < n {
            starts[n] = given as usize;
        }
    }
    // One that has no letters is over when it begins.
    for k in (0..=n).rev().filter(|&k| k < n) {
        if starts[k] == usize::MAX {
            starts[k] = starts[k + 1];
        }
    }
    starts[n] = starts[n].min(given as usize);
    (out, starts)
}

/// The most silence that is worked out before the first sound and after the
/// last, in seconds. Kokoro says its first words under its breath unless it has
/// the third of a second it would take itself.
const BESIDE: f32 = 0.4;

/// Of no sound: before the first, and after the last.
pub(crate) const BEFORE: usize = usize::MAX;
pub(crate) const AFTER: usize = usize::MAX - 1;

/// A phrase as a network reads it.
#[derive(Default)]
pub(crate) struct Spelled {
    pub ids: Vec<i32>,
    /// Which sound each is part of.
    pub of: Vec<usize>,
}
