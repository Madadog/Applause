//! **The same sound, but another**: what a synthesiser's knobs are turned to by
//! chance, for whoever is looking for something near what they have. Which knobs,
//! and how far, each of them says for itself.

use applause_plugin::ParamInfo;

use super::graph::{Kind, Shape, FX};
use crate::synth::fast::chance;

/// The knobs that are turned.
pub(crate) struct Turned<'a> {
    /// What a knob is, and where it is.
    pub info: fn(u32) -> Option<&'static ParamInfo>,
    pub at: &'a dyn Fn(u32) -> f32,
    /// How far they may go, 0 to 1.
    pub much: f32,
    /// Another is another sound.
    pub seed: u32,
    pub sets: Vec<(u32, f32)>,
}

impl<'a> Turned<'a> {
    pub fn new(
        info: fn(u32) -> Option<&'static ParamInfo>,
        at: &'a dyn Fn(u32) -> f32,
        much: f32,
        seed: u32,
    ) -> Self {
        Self {
            info,
            at,
            much: much.clamp(0.0, 1.0),
            seed,
            sets: Vec::new(),
        }
    }

    /// −1 to 1, and more often near nothing.
    fn draw(&self, id: u32) -> f32 {
        let one = |k: u32| chance(self.seed.wrapping_mul(0x2545_f491) ^ (id << 1 | k));
        0.5 * (one(0) + one(1))
    }

    /// Turn it by up to `far` of the way it goes.
    pub fn turn(&mut self, id: u32, far: f32) {
        let Some(info) = (self.info)(id) else { return };
        let now = info.travel((self.at)(id));
        let by = self.much * far * self.draw(id);
        self.put(id, info.at((now + by).clamp(0.0, 1.0)));
    }

    /// The same, if it is not at nothing: what is off stays off.
    pub fn turn_on(&mut self, id: u32, far: f32) {
        if (self.at)(id) != 0.0 {
            self.turn(id, far);
        }
    }

    /// Up to so many octaves more or less of it: for what is counted in seconds or
    /// in turns a second.
    pub fn stretch(&mut self, id: u32, octaves: f32) {
        let by = self.much * octaves * self.draw(id);
        self.put(id, (self.at)(id) * by.exp2());
    }

    /// Further or less far by up to `far` of what it is, and never the other way.
    pub fn scale(&mut self, id: u32, far: f32) {
        let by = 1.0 + self.much * far * self.draw(id);
        self.put(id, (self.at)(id) * by);
    }

    /// Leave it as it is after all.
    pub fn keep(&mut self, id: u32) {
        self.sets.retain(|s| s.0 != id);
    }

    fn put(&mut self, id: u32, value: f32) {
        self.keep(id);
        if let Some(info) = (self.info)(id) {
            self.sets.push((id, value.clamp(info.min, info.max)));
        }
    }

    /// The effects inside a note, but for what tunes them.
    pub fn effects(&mut self, shape: &Shape) {
        for n in 0..FX {
            let own: &[usize] = match Kind::at((self.at)(shape.fx_kind(n))) {
                Kind::None => continue,
                Kind::Ring => &[2],
                Kind::Comb => &[1, 2],
                _ => &[0, 1, 2],
            };
            for k in own {
                self.turn(shape.fx_knob(n, *k), 0.4);
            }
            self.turn(shape.fx_knob(n, 3), 0.3);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What every synthesiser's `vary` has to be, for a sound of it.
    pub fn is_sound(
        name: &str,
        info: &dyn Fn(u32) -> ParamInfo,
        at: &dyn Fn(u32) -> f32,
        vary: &dyn Fn(&dyn Fn(u32) -> f32, f32, u32) -> Vec<(u32, f32)>,
    ) {
        let [a, b] = [1, 2].map(|seed| vary(at, 0.5, seed));
        assert!(a.len() > 5 && a != b, "{name}");
        assert_eq!(a, vary(at, 0.5, 1), "{name}");
        for (id, v) in &a {
            let info = info(*id);
            let there = (info.min..=info.max).contains(v);
            assert!(there && !info.stepped, "{name}: {}", info.name);
        }
        // And not at all is not at all.
        for (id, v) in vary(at, 0.0, 3) {
            let info = info(id);
            let off = (v - at(id)).abs();
            assert!(off < 1e-3 * (info.max - info.min), "{name}: {}", info.name);
        }
    }
}
