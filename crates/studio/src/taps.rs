//! **A tempo tapped**: how fast the music in somebody's head, or in a
//! recording, goes, by a key or a button struck in time with it.
//!
//! The first tap begins and the second says something, and every one after makes
//! it surer: it is the average from the first to the last, so what one finger is
//! early by counts for less and less. A pause ends it, and the next tap begins
//! again; so does a tap that is far from where the others were going, which is a
//! change of mind and not a clumsy beat.

use applause_edit::actions::tempo::{FASTEST, SLOWEST};

/// Longer than this between two, in seconds, and the later one begins again:
/// slower than anybody taps.
const PAUSE: f64 = 2.5;

/// Sooner than this is one finger twice, or a key held down.
const BOUNCE: f64 = 0.12;

/// How far from the others a beat may be, as a part of them.
const ASTRAY: f64 = 0.35;

/// How many are gone by: a long run of them forgets how it began.
const MOST: usize = 16;

/// The taps so far.
#[derive(Clone, Debug, Default)]
pub struct Taps {
    at: Vec<f64>,
    /// The song as the last of them left it, if one of them has changed it: the
    /// next is part of the same step of the history.
    pub left: Option<u64>,
}

impl Taps {
    /// One at `now`, in seconds: the tempo they make, once there are two.
    pub fn tap(&mut self, now: f64) -> Option<f64> {
        if let Some(last) = self.at.last() {
            let since = now - last;
            if (0.0..BOUNCE).contains(&since) {
                return None;
            }
            let beat = self.beat();
            if !(0.0..=PAUSE).contains(&since) {
                self.begin_again(None);
            } else if beat.is_some_and(|beat| (since / beat - 1.0).abs() > ASTRAY) {
                self.begin_again(Some(*last));
            }
        }
        self.at.push(now);
        if self.at.len() > MOST {
            self.at.remove(0);
        }
        // Whole ones, which is what songs are written in: a finger is no surer.
        self.beat()
            .map(|beat| (60.0 / beat).round().clamp(SLOWEST, FASTEST))
    }

    pub fn count(&self) -> usize {
        self.at.len()
    }

    fn begin_again(&mut self, from: Option<f64>) {
        self.at = from.into_iter().collect();
        self.left = None;
    }

    /// Seconds from one to the next.
    fn beat(&self) -> Option<f64> {
        let (first, last) = (self.at.first()?, self.at.last()?);
        (self.at.len() > 1).then(|| (last - first) / (self.at.len() - 1) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taps(at: &[f64]) -> (Taps, Option<f64>) {
        let mut taps = Taps::default();
        let last = at.iter().map(|t| taps.tap(*t)).last().flatten();
        (taps, last)
    }

    #[test]
    fn unsteady_fingers_come_to_the_tempo_they_mean() {
        assert_eq!(taps(&[3.0]).1, None);
        assert_eq!(taps(&[3.0, 3.5]).1, Some(120.0));
        assert_eq!(taps(&[0.0, 0.52, 0.98, 1.51, 2.0, 2.49, 3.0]).1, Some(120.0));
    }

    #[test]
    fn a_pause_begins_again_and_so_does_another_speed() {
        assert_eq!(taps(&[0.0, 0.5, 1.0, 9.0]).1, None);
        let (taps, bpm) = taps(&[0.0, 0.5, 1.0, 2.0, 3.0]);
        assert_eq!((bpm, taps.count()), (Some(60.0), 3));
    }

    #[test]
    fn a_key_held_down_is_one_tap() {
        let (taps, bpm) = taps(&[0.0, 0.03, 0.06, 0.09, 0.5]);
        assert_eq!((bpm, taps.count()), (Some(120.0), 2));
    }
}
