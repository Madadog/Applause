//! **Feedback**: a string in front of a loudspeaker that plays it.
//!
//! What comes out of the amplifier shakes the string, and is loudest for the
//! partial that the room and the distance favour. The amplifier has no more to
//! give however hard the string swings, so it pushes as hard whether that
//! partial is there yet or not: it grows evenly, while the rest of the note dies
//! away as it always did, and after a second or two it is the note. There it
//! stays: the push gets weaker as the string nears the swing it is to have, and
//! holds it back beyond that.

/// How sharply it keeps to its partial.
const SHARP: f32 = 5.0;

#[derive(Clone, Copy, Default, Debug)]
pub struct Howl {
    /// Which partial; 0 when there is none of it.
    pub partial: f32,
    /// How far that partial may swing.
    pub most: f32,
    f: f32,
    low: f32,
    band: f32,
}

impl Howl {
    pub fn on(&self) -> bool {
        self.partial > 0.0
    }

    /// The string sounds at so many turns a sample.
    pub fn tune(&mut self, turns: f32) {
        let turns = (turns * self.partial).min(0.15);
        self.f = 2.0 * (std::f32::consts::PI * turns).sin();
    }

    /// Push the string, which would move at `v`, by `size` at the most.
    #[inline]
    pub fn push(&mut self, v: f32, size: f32) -> f32 {
        self.low += self.f * self.band;
        let high = v - self.low - self.band / SHARP;
        self.band += self.f * high;
        let (x, y) = (self.band / SHARP, self.low / SHARP);
        let full = (x * x + y * y) / (self.most * self.most);
        size * x / (size + x.abs()) * (1.0 - full).max(-1.0)
    }
}
