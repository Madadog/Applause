//! **What pushes itself**, or pushes what pushes it: worked out a sample at a
//! time, because each has to wait for the one before.
//!
//! All eight copies of an oscillator are done together, so that seven are no
//! dearer than two, and one is done alone. What comes round is the mean of the
//! last two samples: with only the last one a strong push whistles at half the
//! sample rate.

use super::super::osc::{mixed, plain, Ramp, FASTEST, PLAIN, TICK};
use super::super::wave::{self, Again, TURN};
use super::super::UNISON;
use super::quick::MAKERS;
use super::{exp2, Block};
use crate::parts::wide::{on_path, Eight, EightWhole, Path};

const _: () = assert!(UNISON == 8);
pub(super) type Copies = [f32; UNISON];

/// Something on its way, and what pushes it: that which is known already, and
/// how far each maker does of those that go round.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    pub(super) flat: Block,
    pub(super) round: Option<[Ramp; MAKERS]>,
}

impl Reach {
    /// At sample `k`, the makers being at `now`.
    #[inline(always)]
    fn at(&self, k: usize, now: &[f32; MAKERS]) -> f32 {
        let mut x = self.flat[k];
        if let Some(round) = &self.round {
            for (by, now) in round.iter().zip(now) {
                x += by.at(k) * now;
            }
        }
        x
    }
}

/// How many times as fast something goes that is so many semitones higher.
#[inline(always)]
fn faster(semis: &Option<Reach>, k: usize, now: &[f32; MAKERS]) -> f32 {
    match semis {
        Some(semis) => exp2(semis.at(k, now) * (1.0 / 12.0)),
        None => 1.0,
    }
}

/// One of those that go round, and what moves it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Maker {
    pub(super) place: Reach,
    pub(super) width: Reach,
    /// Its own pitch, over everybody's.
    pub(super) semis: Option<Reach>,
    pub(super) ahead: Option<Reach>,
    /// How far each copy goes in a steady sample, in smallest steps, and how
    /// much of it there is in what pushes others.
    pub(super) steps: Copies,
    pub(super) each: Copies,
    /// Turns in a steady sample, of the note.
    pub(super) by: f32,
    /// Where each copy is; and was a sample ago, pushes and all, if it was
    /// anywhere.
    pub(super) phase: [u32; UNISON],
    pub(super) was: Option<[u32; UNISON]>,
    /// How far behind its first saw was.
    pub(super) behind: f32,
    /// Its last two samples.
    pub(super) ends: [f32; 2],
    /// Every copy, sample by sample.
    pub(super) made: [Copies; TICK],
}

/// How the second oscillator pushes the first, copy by copy.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cross {
    pub(super) amount: Reach,
    /// See [`Voice::render`](super::Voice::render).
    pub(super) room: f32,
    /// Which copy of the second is each of the first's.
    pub(super) whose: [usize; UNISON],
    /// The second's, if it does not go round itself.
    pub(super) made: [Copies; TICK],
}

/// What the second oscillator begins again with.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lead {
    /// Each copy's own: where that is, and how far it goes in a steady sample.
    pub(super) at: [u32; UNISON],
    pub(super) steps: Copies,
}

/// Those that go round.
pub(super) struct Round {
    pub(super) from: usize,
    pub(super) all: [Option<Maker>; MAKERS],
    /// Everybody's pitch.
    pub(super) semis: Option<Reach>,
    pub(super) cross: Option<Cross>,
    pub(super) lead: Option<Lead>,
}

impl Round {
    /// Sixteen samples, `alone` if nothing in it has more than one copy.
    pub(super) fn go(&mut self, path: Path, alone: bool) {
        match alone {
            true => go::<f32>(self),
            false => {
                let all = self;
                on_path!(path, go(all: &mut Round));
            }
        }
    }
}

#[inline(always)]
fn go<E: Eight>(round: &mut Round) {
    // The second first: it is what pushes the other as a rule.
    let mut all = [1, 0, 2];
    let mut many = 0;
    for n in [1, 0, 2] {
        all[many] = n;
        many += usize::from(round.all[n].is_some());
    }
    let all = &all[..many];
    let mut now = [0.0; MAKERS];
    for k in round.from..TICK {
        for n in all {
            if let Some(m) = &round.all[*n] {
                now[*n] = 0.5 * (m.ends[0] + m.ends[1]);
            }
        }
        let everybody = faster(&round.semis, k, &now);
        for n in all.iter().copied() {
            let two = round.all[1].as_ref().map(|two| two.made[k]);
            let Some(m) = &mut round.all[n] else { continue };
            let times = everybody * faster(&m.semis, k, &now);
            let ahead = m.ahead.as_ref().map_or(0.0, |a| a.at(k, &now));
            let x = match (n, &mut round.lead, &round.cross) {
                (1, Some(lead), _) => {
                    let most = E::all(FASTEST * TURN);
                    let by = (E::of(&lead.steps) * E::all(everybody)).least(most);
                    let at = E::Whole::of(&lead.at);
                    (at + by.whole()).put(&mut lead.at);
                    m.synced::<E>(k, &now, times, ahead, at, by)
                }
                (0, _, Some(cross)) => {
                    let two = two.unwrap_or(cross.made[k]);
                    let by = std::array::from_fn(|c| two[cross.whose[c]]);
                    let x = cross.amount.at(k, &now).clamp(0.0, 1.0);
                    let x = (0.8 * x * x).min(cross.room);
                    m.pushed::<E>(k, &now, times, E::all(ahead) + E::of(&by) * E::all(x))
                }
                _ => m.pushed::<E>(k, &now, times, E::all(ahead)),
            };
            now[n] = x;
        }
        for n in all {
            if let Some(m) = &mut round.all[*n] {
                m.ends = [now[*n], m.ends[0]];
            }
        }
    }
}

impl Maker {
    /// Where every copy is, and a sample on; and how far that is.
    #[inline(always)]
    fn step<E: Eight>(&mut self, times: f32) -> (E::Whole, E) {
        let by = (E::of(&self.steps) * E::all(times)).least(E::all(FASTEST * TURN));
        let at = E::Whole::of(&self.phase);
        (at + by.whole()).put(&mut self.phase);
        (at, by)
    }

    /// Keep what every copy comes to, and say what they are together.
    #[inline(always)]
    fn keep<E: Eight>(&mut self, k: usize, x: E) -> f32 {
        x.put(&mut self.made[k]);
        (x * E::of(&self.each)).each()[..E::MANY].iter().sum()
    }

    /// How much there is of each wave at sample `k`, and how far behind the
    /// first saw is.
    #[inline(always)]
    fn mixed(&self, k: usize, now: &[f32; MAKERS]) -> ([f32; 4], f32) {
        let place = self.place.at(k, now).clamp(0.0, 4.0);
        mixed(place, self.width.at(k, now).clamp(0.05, 0.95))
    }

    /// Sample `k`, going `times` as fast and pushed ahead by `push` turns.
    #[inline(always)]
    fn pushed<E: Eight>(&mut self, k: usize, now: &[f32; MAKERS], times: f32, push: E) -> f32 {
        let (at, by) = self.step::<E>(times);
        let at = at + wave::turned(push);
        let by = match &self.was {
            Some(was) => (at - E::Whole::of(was)).real(),
            None => by,
        };
        let mut was = [0; UNISON];
        at.put(&mut was);
        self.was = Some(was);
        // Standing still, a jump has no samples to be spread over.
        let per = |by: E| E::all(TURN) / by.abs().most(E::all(1_000.0));

        let (gains, behind) = self.mixed(k, now);
        let more = behind - std::mem::replace(&mut self.behind, behind);
        let [a, b, c, d] = gains.map(E::all);
        let mut x = a * wave::sine(at);
        if gains[1] != 0.0 {
            x = x + b * wave::triangle(at, per(by));
        }
        if gains[2] != 0.0 {
            let part = at - E::all(behind * TURN).whole();
            x = x + c * wave::saw(part, per(by - E::all(more * TURN)));
        }
        if gains[3] != 0.0 {
            x = x + d * wave::saw(at + E::Whole::all(1 << 31), per(by));
        }
        let plain = plain(self.by);
        if plain > 0.0 {
            x = x + (E::all(PLAIN) * wave::sine(at) - x) * E::all(plain);
        }
        self.keep(k, x)
    }

    /// Sample `k`, begun again with what is at `lead` and goes `by` smallest
    /// steps.
    #[inline(always)]
    fn synced<E: Eight>(
        &mut self,
        k: usize,
        now: &[f32; MAKERS],
        times: f32,
        ahead: f32,
        lead: E::Whole,
        by: E,
    ) -> f32 {
        let (_, own) = self.step::<E>(times);
        let by = by.most(E::all(1_000.0));
        let ahead = E::all(ahead.clamp(-2.0, 2.0));
        let w = Again::new(lead, E::all(TURN) / by, own / by, ahead);
        let (gains, behind) = self.mixed(k, now);
        let [a, b, c, d] = gains.map(E::all);
        let mut x = E::all(0.0);
        if gains[0] != 0.0 {
            x = x + a * w.sine();
        }
        if gains[1] != 0.0 {
            x = x + b * w.triangle();
        }
        if gains[2] != 0.0 {
            x = x + c * w.saw(E::all(0.5 + behind));
        }
        if gains[3] != 0.0 {
            x = x + d * w.saw(E::all(0.0));
        }
        self.keep(k, x)
    }
}
