//! **The sounds it comes with**, each nothing but the knobs it moves from where
//! they rest, and what was drawn for it if anything was.
//!
//! They are written in the words of [`words`]. Each begins with its volume,
//! which is what makes it as loud as the next: `print_the_levels` in
//! `tests/wavetable_presets.rs` works that out again after a sound has been
//! changed.

mod held;
mod low;
mod struck;
mod within;
mod words;

use std::sync::LazyLock;

use crate::shelf::Preset;
use words::Sound;

/// The families, in the order they are listed.
pub const FAMILIES: [&str; 11] = [
    "Basses",
    "Growls and voices",
    "Leads",
    "Keys",
    "Plucks",
    "Bells",
    "For arpeggios",
    "Strings and brass",
    "Pads",
    "Drones and textures",
    "Effects",
];

/// What writes a sound down: its family, its name, its volume and the rest.
type Add<'a> = &'a mut dyn FnMut(usize, &'static str, f32, fn(&mut Sound));

pub fn presets() -> &'static [Preset] {
    static ALL: LazyLock<Vec<Preset>> = LazyLock::new(made);
    &ALL
}

fn made() -> Vec<Preset> {
    let mut all: Vec<(usize, Preset)> = Vec::new();
    let mut add = |family: usize, name: &'static str, volume: f32, write: fn(&mut Sound)| {
        let mut sound = Sound::new(volume);
        write(&mut sound);
        let preset = Preset {
            name,
            family: FAMILIES[family],
            state: sound.state(),
            sets: sound.sets,
        };
        all.push((family, preset));
    };
    low::write(&mut add);
    struck::write(&mut add);
    held::write(&mut add);
    within::write(&mut add);
    all.sort_by_key(|(family, _)| *family);
    all.into_iter().map(|(_, p)| p).collect()
}
