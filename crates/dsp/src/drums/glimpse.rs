//! **One hit by itself**, for whoever draws it: the drum as it is set, with no
//! room, no microphones and no other drum, always the same for the same knobs.
//!
//! A struck drum takes some milliseconds to work out, which is too long for a
//! frame. So it is made a little at a time ([`Glimpse::go_on`]).

use applause_plugin::{NoteEvent, Plugin, MAX_BLOCK};

use super::{param, DrumMachine, Slot};

pub struct Glimpse {
    drum: DrumMachine,
    slot: Slot,
    /// Both sides together.
    out: Vec<f32>,
    len: usize,
}

impl Glimpse {
    /// A hit of `slot` with the knobs where `params` has them, `seconds` of it.
    pub fn new(params: &[(u32, f32)], slot: Slot, rate: f32, seconds: f32) -> Self {
        let mut drum = DrumMachine::new();
        drum.prepare(rate, MAX_BLOCK);
        for &(id, v) in params {
            drum.set_param(id, v);
        }
        for (id, v) in [
            (param::VOLUME, 0.0),
            (param::GLUE, -100.0),
            (param::ROOM, -100.0),
            (param::OVERHEADS, -100.0),
            (param::BUZZ, -100.0),
            (param::HUMANISE, 0.0),
            // The picture is of the drum, not of how loud it is in the mix.
            (param::of(slot, param::LEVEL), 0.0),
            (param::of(slot, param::PAN), 0.0),
            (param::of(slot, param::MUTE), 0.0),
            (param::of(slot, param::SOLO), 1.0),
        ] {
            drum.set_param(id, v);
        }
        let len = (rate * seconds) as usize;
        let out = Vec::with_capacity(len + MAX_BLOCK);
        Self {
            drum,
            slot,
            out,
            len,
        }
    }

    /// Make some more of it: about `samples`. Whether that is all there is,
    /// which is when it has died away if that is sooner.
    pub fn go_on(&mut self, samples: usize) -> bool {
        let (mut l, mut r) = ([0.0f32; MAX_BLOCK], [0.0f32; MAX_BLOCK]);
        let until = (self.out.len() + samples).min(self.len);
        while self.out.len() < until {
            let hit = NoteEvent::On {
                frame: 0,
                pitch: self.slot.note().0,
                velocity: 1.0,
                channel: 0,
            };
            let first = self.out.is_empty();
            let events = if first { &[hit][..] } else { &[] };
            self.drum.process(&mut l, &mut r, events);
            let both = l.iter().zip(&r).map(|(l, r)| (l + r) * 0.5);
            self.out.extend(both);
            if !self.drum.sounding() {
                self.len = self.out.len().min(self.len);
                return true;
            }
        }
        self.out.len() >= self.len
    }

    /// What there is of it.
    pub fn heard(&self) -> &[f32] {
        &self.out[..self.out.len().min(self.len)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drums::{acoustic, SLOTS};

    #[test]
    fn a_hit_is_the_same_however_it_is_cut_and_every_drum_has_one() {
        for info in &crate::drums::INFO {
            for model in [1, acoustic::machines(info.slot) + 1] {
                if model as usize >= info.models.len() {
                    continue;
                }
                let set = [(param::of(info.slot, param::MODEL), model as f32)];
                let all = |step: usize| {
                    let mut g = Glimpse::new(&set, info.slot, 24_000.0, 0.3);
                    while !g.go_on(step) {}
                    g.heard().to_vec()
                };
                let once = all(usize::MAX / 2);
                assert_eq!(once, all(700), "{}", info.name);
                let most = once.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(most > 0.05, "{} {model}: {most}", info.name);
            }
        }
    }

    #[test]
    fn a_slot_is_muted_and_soloed_and_says_how_loud_it_is() {
        let mut d = DrumMachine::new();
        let watch = d.watch().unwrap();
        watch.look(true, 0);
        let play = |d: &mut DrumMachine, sets: &[(Slot, u32, f32)]| {
            for &(slot, knob, v) in sets {
                d.set_param(param::of(slot, knob), v);
            }
            d.prepare(48_000.0, MAX_BLOCK);
            let mut seen = watch.written();
            let hits = [Slot::Kick, Slot::Snare].map(|s| NoteEvent::On {
                frame: 0,
                pitch: s.note().0,
                velocity: 1.0,
                channel: 0,
            });
            let (mut l, mut r) = ([0.0; MAX_BLOCK], [0.0; MAX_BLOCK]);
            d.process(&mut l, &mut r, &hits);
            let mut told = [0.0f32; SLOTS];
            watch.read(&mut seen, |r| told.copy_from_slice(r));
            (told[Slot::Kick as usize], told[Slot::Snare as usize])
        };
        let (kick, snare) = play(&mut d, &[]);
        assert!(kick > 0.3 && snare > 0.3, "{kick} {snare}");
        let (kick, snare) = play(&mut d, &[(Slot::Kick, param::SOLO, 1.0)]);
        assert!(kick > 0.3 && snare == 0.0);
        let (kick, _) = play(&mut d, &[(Slot::Kick, param::MUTE, 1.0)]);
        assert_eq!(kick, 0.0, "a mute is a mute");
        let back = [
            (Slot::Kick, param::SOLO, 0.0),
            (Slot::Kick, param::MUTE, 0.0),
        ];
        assert!(play(&mut d, &back).1 > 0.3);
    }

    #[test]
    fn a_muted_drum_is_not_in_the_room_or_the_overheads_either() {
        let mut d = DrumMachine::new();
        d.set_param(param::KIT, 20.0);
        d.set_param(param::ROOM, 100.0);
        d.set_param(param::OVERHEADS, 100.0);
        d.set_param(param::BUZZ, 100.0);
        d.set_param(param::of(Slot::Crash, param::SOLO), 1.0);
        d.prepare(48_000.0, MAX_BLOCK);
        let hits = [Slot::Kick, Slot::Snare, Slot::ClosedHat].map(|s| NoteEvent::On {
            frame: 0,
            pitch: s.note().0,
            velocity: 1.0,
            channel: 0,
        });
        let mut most = 0.0f32;
        for block in 0..100 {
            let (mut l, mut r) = ([0.0; MAX_BLOCK], [0.0; MAX_BLOCK]);
            let events = if block == 0 { &hits[..] } else { &[] };
            d.process(&mut l, &mut r, events);
            most = l.iter().chain(&r).fold(most, |m, x| m.max(x.abs()));
        }
        assert!(most < 1e-4, "{most}");
    }

    /// For whoever changes what the strike knob does.
    #[test]
    fn a_stick_goes_from_the_middle_to_the_edge_where_there_is_a_place_to_hit() {
        use Slot::*;
        for slot in [Snare, Snare2, LowTom, MidTom, HighTom, Hands] {
            let model = acoustic::machines(slot) + 1;
            let at = [-1.0, -0.5, 0.0, 0.5, 1.0].map(|to| {
                let at = acoustic::falls(slot, model, to);
                at.expect("it has a head")
            });
            // A snare rests in the middle already, with only one way to go.
            assert!(at.windows(2).all(|w| w[0] <= w[1]), "{slot:?}: {at:?}");
            assert!(at[0] == 0.0 && at[2] < at[3], "{slot:?}: {at:?}");
            assert!(at[4] > 0.9, "{slot:?}: {at:?}");
            assert_eq!(acoustic::falls(slot, 1, 0.0), None, "a machine has none");
        }
    }
}
