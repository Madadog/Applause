//! **Effects for notes**: what stands before an instrument and changes what it
//! is told to play.
//!
//! | | |
//! |---|---|
//! | [`arpeggiator`] | a chord held, played a note at a time |
//! | [`each`] | the ones that make so many notes of every note: chord, scale, echo, velocity, key range |
//! | [`clock`] | where the song is, or how long a key has been held while it stands still |
//! | [`made`] | what has been made and has not ended, and what is still to come |
//!
//! They know nothing of the instrument, so any of them goes with any: a built-in
//! one, a SoundFont, a hosted plugin. Several in a row are handed what the one
//! before made. Each has its settings in one place, numbered from 0 up
//! ([`Values`]), and says what goes in and what comes out as keys ([`told`]).
//!
//! What they do by chance falls by where the song is, and not by when it was
//! asked for. So a bounce plays what was heard, and going back to a bar plays
//! that bar again.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, ShaperId, SongPosition, Watch};

use self::clock::Clock;
use self::made::Made;

pub mod arpeggiator;
mod clock;
pub mod each;
mod made;
mod presets;

pub use presets::presets;

/// What there is to be told about one of them, a reading a block.
pub mod told {
    /// The keys held, sixteen to a number, lowest first; and those it plays.
    pub const HELD: usize = 0;
    pub const PLAYED: usize = 8;
    /// Which step an arpeggiator is at, or less than nothing.
    pub const STEP: usize = 16;
    /// How hard the last note was struck, and how hard the last one it made is.
    pub const STRUCK: usize = 17;
    pub const MADE: usize = 18;
    /// Another number whenever anything happens.
    pub const STIR: usize = 19;
    pub const WIDTH: usize = 20;

    /// Whether `key` is among those that begin at `from`.
    pub fn has(reading: &[f32], from: usize, key: u8) -> bool {
        let word = reading.get(from + key as usize / 16).copied();
        word.unwrap_or(0.0) as u32 >> (key % 16) & 1 == 1
    }
}

/// How long a note is, and what that is in quarter notes.
pub const RATES: [(&str, f64); 14] = [
    ("1 bar", 4.0),
    ("1/2", 2.0),
    ("1/4 dotted", 1.5),
    ("1/4", 1.0),
    ("1/4 triplet", 2.0 / 3.0),
    ("1/8 dotted", 0.75),
    ("1/8", 0.5),
    ("1/8 triplet", 1.0 / 3.0),
    ("1/16 dotted", 0.375),
    ("1/16", 0.25),
    ("1/16 triplet", 1.0 / 6.0),
    ("1/32", 0.125),
    ("1/32 triplet", 1.0 / 12.0),
    ("1/64", 0.0625),
];

/// Where 1/8 and 1/16 are among them.
pub const EIGHTH: usize = 6;
pub const SIXTEENTH: usize = 9;

/// The twelve keys there are, as they are called.
pub const KEYS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn rate_names() -> Vec<&'static str> {
    RATES.iter().map(|r| r.0).collect()
}

fn scale_names() -> Vec<&'static str> {
    crate::tune::scale::SCALES.iter().map(|s| s.0).collect()
}

pub fn make(id: ShaperId) -> Box<dyn Plugin> {
    match id {
        ShaperId::Arpeggiator => Shaper::boxed(id, arpeggiator::Arpeggiator::new()),
        _ => Shaper::boxed(id, each::Each::new(id)),
    }
}

/// The settings of one: the number of each is where it is.
pub(crate) struct Values {
    infos: Vec<ParamInfo>,
    now: Vec<f32>,
}

impl Values {
    fn new(infos: Vec<ParamInfo>) -> Self {
        debug_assert!(infos.iter().enumerate().all(|(k, p)| p.id as usize == k));
        let now = infos.iter().map(|p| p.value).collect();
        Self { infos, now }
    }

    fn set(&mut self, id: u32, value: f32) {
        let Some(info) = self.infos.get(id as usize).filter(|_| value.is_finite()) else {
            return;
        };
        let value = value.clamp(info.min, info.max);
        self.now[id as usize] = if info.stepped { value.round() } else { value };
    }

    pub(crate) fn get(&self, id: u32) -> f32 {
        self.now[id as usize]
    }

    pub(crate) fn at(&self, id: u32) -> usize {
        self.get(id).max(0.0) as usize
    }

    pub(crate) fn on(&self, id: u32) -> bool {
        self.get(id) >= 0.5
    }
}

/// What makes one of them the one it is.
pub(crate) trait Style: Send {
    fn values(&mut self) -> &mut Values;
    fn values_ref(&self) -> &Values;
    /// Hear a block's notes, and put what comes of them into `made`.
    fn run(&mut self, notes: &[NoteEvent], clock: &Clock, made: &mut Made);
    /// Forget every key that is down.
    fn clear(&mut self);
    /// A setting was changed.
    fn turned(&mut self, _made: &mut Made) {}
    /// Which step it is at, for the ones that have any.
    fn step(&self) -> Option<usize> {
        None
    }
}

struct Shaper<S> {
    id: ShaperId,
    style: S,
    clock: Clock,
    made: Made,
    /// It has let go of everything since it was switched out.
    out: bool,
    watch: Arc<Watch>,
}

impl<S: Style + 'static> Shaper<S> {
    fn boxed(id: ShaperId, style: S) -> Box<dyn Plugin> {
        Box::new(Self {
            id,
            style,
            clock: Clock::new(48_000.0),
            made: Made::new(),
            out: false,
            watch: Watch::new(told::WIDTH),
        })
    }

    fn tell(&self) {
        if !self.watch.on() {
            return;
        }
        let mut reading = [0.0; told::WIDTH];
        self.made.tell(&mut reading);
        reading[told::STEP] = self.style.step().map_or(-1.0, |s| s as f32);
        self.watch.tell(&reading);
    }
}

impl<S: Style + 'static> Plugin for Shaper<S> {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        self.id.name()
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.clock = Clock::new(sample_rate);
        self.all_notes_off();
        self.made.forget_what_was_struck();
        self.out = false;
    }

    /// The sound is not its business.
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _notes: &[NoteEvent]) {}

    fn params(&self) -> Vec<ParamInfo> {
        self.style.values_ref().infos.clone()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.style.values().set(id, value);
        self.style.turned(&mut self.made);
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.clock.told(song);
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn shapes_notes(&self) -> bool {
        true
    }

    fn shape(
        &mut self,
        notes: &[NoteEvent],
        out: &mut Vec<NoteEvent>,
        frames: u32,
        bypassed: bool,
    ) {
        self.clock.begin(frames);
        self.made.hear(notes);
        if bypassed {
            if !self.out {
                self.style.clear();
                self.out = self.made.let_go(out);
            }
            let room = out.capacity() - out.len();
            out.extend_from_slice(&notes[..notes.len().min(room)]);
        } else {
            self.out = false;
            self.style.run(notes, &self.clock, &mut self.made);
            self.made.play(out, frames);
        }
        self.clock.end();
        self.tell();
    }

    fn all_notes_off(&mut self) {
        self.style.clear();
        self.made.clear();
        self.clock.still();
    }
}

/// A number from 0 up to 1 that falls by `at` (where the song is) and `which`.
pub(crate) fn chance(at: f64, which: u32) -> f32 {
    let mut x = ((at * 1920.0).round() as i64 as u64) ^ (u64::from(which) << 40) ^ 0x9e37_79b9;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}
