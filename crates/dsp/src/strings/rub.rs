//! **The noises that are not notes**: a finger along a wound string, a key
//! coming up, a pick's click on its way. Short bursts of hiss with a pitch of
//! their own, sent to the body like anything else that shakes it. And the
//! thuds, which are the same without the hiss: one knock, and what is knocked
//! ringing for a moment at its own pitch.

use super::touch::Hiss;

#[derive(Clone, Copy, Debug)]
struct Rub {
    /// Samples until it begins.
    wait: u32,
    left: u32,
    over: u32,
    size: f32,
    /// Hertz at the beginning and at the end, and how narrow.
    from: f32,
    to: f32,
    q: f32,
    state: [f32; 2],
    /// One knock and no hiss.
    thud: bool,
    /// Its filter takes two steps a sample: see [`EDGE`].
    twice: bool,
}

/// The filter is Chamberlin's, which is cheap and rings where it is told to
/// while that is far under the sample rate, and is no filter at all near it:
/// with `f = 2 sin(pi hz / rate)` and `d = 1 / q` its two poles are inside the
/// circle only while `f * f + 2 * f * d < 4`, and as that is approached one of
/// them goes to -1, so that it rings at half the sample rate instead, louder
/// and louder, and past it grows by itself. The crack of a breaking steel
/// string (7.2 kHz and a tenth either way, `q` 0.7) was at 3.4 to 3.8 of the
/// 4 at 48 kHz and at up to 4.2 at 44.1 kHz, where it grew by a sixth every
/// sample until the pitch had fallen far enough: 107 times full scale, from
/// the *highs* turned up on a harpsichord. What comes to more than this takes
/// two steps a sample at the `f` of twice the rate, which is the same filter
/// there and comes to 3.8 at the very most of what [`Rubs::put`] lets through
/// (a fifth of the rate, `q` 0.36); what does not is what it was, bit for
/// bit.
const EDGE: f32 = 2.0;

/// `2 sin(pi hz / rate)`, and the most of the 4 it and `q` come to.
fn edge(hz: f32, q: f32, rate: f32) -> f32 {
    let f = 2.0 * (std::f32::consts::PI * hz / rate).sin();
    f * f + 2.0 * f / q
}

pub struct Rubs<const N: usize = 8> {
    rubs: [Option<Rub>; N],
    noise: Hiss,
    next: usize,
    rate: f32,
    /// Every one of them takes two steps a sample, and not only those that
    /// must.
    exact: bool,
}

impl<const N: usize> Rubs<N> {
    pub fn new(rate: f32) -> Self {
        Rubs {
            rubs: [None; N],
            noise: Hiss(0x0BAD_5EED),
            next: 0,
            rate,
            exact: false,
        }
    }

    /// The same, with every filter in it at twice the rate: what is asked for
    /// is then what is heard whatever the sound card's rate is, and its hiss
    /// as loud, where those of [`new`](Self::new) are a little brighter and
    /// louder at 44.1 kHz than at 96 and stay as they were made.
    pub fn exact(rate: f32) -> Self {
        Rubs {
            exact: true,
            ..Self::new(rate)
        }
    }

    /// A burst of hiss around `from` hertz, going to `to`, for `seconds`.
    pub fn add(&mut self, size: f32, from: f32, to: f32, q: f32, seconds: f32) {
        self.put(size, from, to, q, seconds, false);
    }

    /// A thud at `from` hertz, sagging to `to`, gone in `seconds`.
    pub fn thud(&mut self, size: f32, from: f32, to: f32, q: f32, seconds: f32) {
        self.put(size, from, to, q, seconds, true);
    }

    /// Either of them, `after` seconds from now.
    #[allow(clippy::too_many_arguments)]
    pub fn later(
        &mut self,
        after: f32,
        size: f32,
        from: f32,
        to: f32,
        q: f32,
        seconds: f32,
        thud: bool,
    ) {
        self.put(size, from, to, q, seconds, thud);
        let last = (self.next + self.rubs.len() - 1) % self.rubs.len();
        if let (Some(b), true) = (&mut self.rubs[last], size >= 1e-5) {
            b.wait = (after.clamp(0.0, 10.0) * self.rate) as u32;
        }
    }

    fn put(&mut self, size: f32, from: f32, to: f32, q: f32, seconds: f32, thud: bool) {
        if size < 1e-5 {
            return;
        }
        let over = (seconds * self.rate).max(8.0) as u32;
        let most = 0.2 * self.rate;
        // Nothing here asks for one as dull as this, and one that did would
        // be no filter at twice the rate either.
        let q = q.max(0.36);
        let top = from.max(to).clamp(0.0, most);
        // Hiss that is a number a sample has as much in it over the whole of
        // what the rate can carry, and so less in any one part of it the
        // higher the rate is.
        let size = match self.exact && !thud {
            true => size * (self.rate / 48_000.0).sqrt(),
            false => size,
        };
        self.rubs[self.next] = Some(Rub {
            wait: 0,
            left: over,
            over,
            size,
            from: from.min(most),
            to: to.min(most),
            q,
            state: [0.0; 2],
            thud,
            twice: self.exact || edge(top, q, self.rate) > EDGE,
        });
        self.next = (self.next + 1) % self.rubs.len();
    }

    pub fn clear(&mut self) {
        self.rubs = [None; N];
    }

    pub fn on(&self) -> bool {
        self.rubs.iter().any(Option::is_some)
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        for slot in &mut self.rubs {
            let Some(b) = slot else { continue };
            let t = 1.0 - b.left as f32 / b.over as f32;
            let hz = (b.from + (b.to - b.from) * t).max(0.0);
            // Chamberlin's filter, its band: steady this far down.
            let rate = if b.twice { 2.0 * self.rate } else { self.rate };
            let f = 2.0 * (std::f32::consts::PI * hz / rate).sin();
            let skip = (b.wait as usize).min(l.len());
            b.wait -= skip as u32;
            for (l, r) in l[skip..].iter_mut().zip(r[skip..].iter_mut()) {
                if b.left == 0 {
                    break;
                }
                let t = 1.0 - b.left as f32 / b.over as f32;
                // Quickly there and slowly gone.
                let e = (t * 8.0).min(1.0) * (1.0 - t) * (1.0 - t);
                b.state[0] += f * b.state[1];
                let x = match b.thud {
                    false => self.noise.draw(),
                    // One push as long as half a turn of what it rings at: a
                    // blow that short has nothing in it that clicks.
                    true => {
                        let push = 0.5 * self.rate / b.from.max(1.0);
                        let at = (b.over - b.left) as f32 / push;
                        match at < 1.0 {
                            true => (std::f32::consts::PI * at).sin().powi(2),
                            false => 0.0,
                        }
                    }
                };
                let high = x - b.state[0] - b.state[1] / b.q;
                b.state[1] += f * high;
                if b.twice {
                    b.state[0] += f * b.state[1];
                    let high = x - b.state[0] - b.state[1] / b.q;
                    b.state[1] += f * high;
                }
                let y = b.state[1] * e * b.size;
                *l += y;
                *r += y;
                b.left -= 1;
            }
            if b.left == 0 {
                *slot = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loudest sample of one burst.
    fn most(mut rubs: Rubs, thud: bool, hz: f32, to: f32, q: f32) -> f32 {
        rubs.put(1.0, hz, to, q, 0.02, thud);
        let mut most = 0.0f32;
        // In pieces as short as the player's, so that the pitch moves.
        for _ in 0..200 {
            let (mut l, mut r) = ([0.0f32; 32], [0.0f32; 32]);
            rubs.run(&mut l, &mut r);
            most = l.iter().fold(most, |m, x| m.max(x.abs()));
            assert!(l.iter().all(|x| x.is_finite()));
        }
        assert!(!rubs.on(), "{hz} Hz, q {q}: it never ended");
        most
    }

    /// Whatever pitch and width are asked for at whatever rate, what comes out
    /// is hiss through a filter and no louder than such a filter makes it: the
    /// crack of a steel string at 44.1 kHz came to 100 times that.
    #[test]
    fn no_pitch_and_no_width_makes_the_filter_ring_by_itself() {
        for rate in [22_050.0f32, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for q in [0.01f32, 0.2, 0.4, 0.7, 1.2, 3.0, 22.0, 100.0] {
                for n in 0..60 {
                    let hz = 30.0 * 1.13f32.powi(n);
                    for thud in [false, true] {
                        for exact in [false, true] {
                            let rubs = match exact {
                                true => Rubs::<8>::exact(rate),
                                false => Rubs::<8>::new(rate),
                            };
                            let most = most(rubs, thud, hz, 0.55 * hz, q);
                            // (Hiss is made as much louder as the rate is
                            // higher, where it is to be heard the same.)
                            let most = match exact && !thud {
                                true => most / (rate / 48_000.0).sqrt(),
                                false => most,
                            };
                            assert!(
                                most < 1.5 * q.max(1.0),
                                "{hz} Hz, q {q} at {rate}, thud {thud}, exact {exact}: {most}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The crack that did it, as it was asked for: 7.9 kHz, `q` 0.7, at 44.1
    /// kHz. And the same burst is as loud at every rate, within a decibel.
    #[test]
    fn a_crack_is_as_loud_at_every_rate() {
        let at = |rate: f32| most(Rubs::<8>::exact(rate), false, 7_900.0, 4_345.0, 0.7);
        let usual = at(48_000.0);
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            let has = at(rate);
            assert!(
                (has / usual).log10().abs() * 20.0 < 2.0,
                "{has} at {rate}, {usual} at 48 kHz"
            );
        }
    }

    /// What was far from the edge is what it was to the bit: one step a
    /// sample.
    #[test]
    fn what_was_sound_is_left_alone() {
        let mut rubs = Rubs::<8>::new(48_000.0);
        rubs.add(1.0, 5_200.0, 4_160.0, 1.2, 0.006);
        rubs.add(1.0, 600.0, 250.0, 0.6, 0.1);
        rubs.thud(1.0, 125.0, 85.0, 3.0, 0.09);
        rubs.add(1.0, 500.0, 2_400.0, 0.4, 0.02);
        assert!(rubs.rubs.iter().flatten().all(|b| !b.twice));
        rubs.add(1.0, 7_900.0, 4_345.0, 0.7, 0.006);
        assert!(rubs.rubs.iter().flatten().any(|b| b.twice));
    }
}
