//! **What a speaking voice is**: the seam between what is said and how it
//! sounds.
//!
//! Everything above this line is words, syllables and time, and is the same for
//! every voice. Everything below it is one way of making a sound. There are two
//! kinds, and an instrument treats them alike:
//!
//! * A voice that makes its sound **as it goes** ([`Speaks`]): a model of a
//!   throat, a chip, or pieces of recordings joined up as they are needed. It is
//!   asked for a few milliseconds at a time, on the audio thread, and told at
//!   each where in the line it is and how high and how loud to be.
//! * A voice that has to be **worked out beforehand** ([`Renders`]): a neural
//!   one. It turns a whole [`Line`] into a [`Take`] on another thread, and
//!   something that [`Speaks`] plays the take back, following the note.
//!
//! [`Bank`] is how either comes in from outside: it is opened off the audio
//! thread, told what is going to be said, and asked for as many [`Speaks`] as
//! there are to be voices at once.
//!
//! # Time
//!
//! A voice works at whatever rate it likes ([`Speaks::rate`]) and never learns
//! the soundcard's: what comes out of it is put on the soundcard's clock
//! afterwards, the same way for every voice. So the machine of 1978 that made
//! eight thousand samples a second does so here, and sounds the same on every
//! system.
//!
//! The instrument keeps the time. When a singer holds a note the vowel is held
//! by whoever calls: `into` goes on counting and `left` is
//! [`f32::INFINITY`] until the end is known.

use crate::line::{Bend, Line, Phone};

/// How many settings of its own a voice can have.
pub const OWN: usize = 16;

/// Who is speaking: the things about a throat that are not about the words. The
/// same for every kind of voice, which does with them what it can.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Body {
    /// How long the throat is against a man's: 1 is seventeen and a half
    /// centimetres, a woman's 0.86, a child's 0.72. Every resonance goes down
    /// as it goes up.
    pub size: f32,
    /// Breath mixed into the voice, 0 to 1.
    pub breath: f32,
    /// Nothing but breath: a whisper.
    pub whisper: f32,
    /// How unsteady the voice is from one cycle to the next, 0 to 1.
    pub rough: f32,
    /// How hard the voice is pressed, -1 (soft and round) to 1 (bright and
    /// tense).
    pub press: f32,
    /// How far open the mouth is compared with what is usual, in semitones of
    /// the first resonance.
    pub open: f32,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            size: 1.0,
            breath: 0.0,
            whisper: 0.0,
            rough: 0.0,
            press: 0.0,
            open: 0.0,
        }
    }
}

/// Where a voice has got to, for the next few milliseconds.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    /// Everything there is to say, and the tune: so a voice can see what is
    /// coming. The lengths are as they were planned.
    pub phones: &'a [Phone],
    pub melody: &'a [Bend],
    /// [`Line::key`] of them, for a voice that was told beforehand.
    pub key: u64,
    /// Which of them is sounding.
    pub at: usize,
    /// Seconds since it began, and until it ends: [`f32::INFINITY`] while it is
    /// being held for nobody knows how long.
    pub into: f32,
    pub left: f32,
    /// The pitch now, and when these samples end. Straight between.
    pub hz: [f32; 2],
    /// How loud, 0 to 1, the same way. Already in the sound that is asked for:
    /// a voice that can only be quieter by being softer may use it; the rest
    /// multiply.
    pub loud: [f32; 2],
    /// This line came straight out of the one before it, with no silence
    /// between: a syllable sung on from another. [`Speaks::begin`] was not
    /// called.
    pub joined: bool,
    /// The lengths are nobody's wish, only what is usual when somebody talks: a
    /// voice that knows better may share the same time out otherwise. When not,
    /// each sound belongs where `at`, `into` and `left` have it.
    pub free: bool,
    pub body: Body,
    /// The voice's own settings, whatever they mean to it.
    pub own: &'a [f32; OWN],
}

impl<'a> Now<'a> {
    pub fn phone(&self) -> &'a Phone {
        &self.phones[self.at]
    }

    /// The sound before this one, and the one after.
    pub fn before(&self) -> Option<&'a Phone> {
        self.at.checked_sub(1).map(|k| &self.phones[k])
    }

    pub fn after(&self) -> Option<&'a Phone> {
        self.phones.get(self.at + 1)
    }

    /// 0 to 1 through this sound; a held one never gets past the middle.
    pub fn through(&self) -> f32 {
        match self.left.is_finite() {
            true => self.into / (self.into + self.left).max(1e-6),
            false => (self.into / self.phone().long.max(1e-3)).min(0.5),
        }
    }
}

/// One voice, making its sound as it goes. Made off the audio thread and
/// everything after that on it: **no allocating, no locking, no freeing** in any
/// of these.
pub trait Speaks: Send {
    /// The samples a second it works at. May change while it speaks (a clock
    /// that is turned), and is asked before every [`speak`](Self::speak).
    fn rate(&self, body: &Body, own: &[f32; OWN]) -> f32;

    /// Something new is about to be said, out of silence: forget the last.
    fn begin(&mut self);

    /// The next samples. `out` holds no more than [`MOST`] and is overwritten;
    /// one that is full is at about 1, loudest vowel and all.
    ///
    /// The sound may change in the middle of `out` as far as `now` goes: the
    /// caller does not stop at every edge, it only keeps the pieces short (two
    /// and a half milliseconds or so).
    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]);

    /// What an editor could draw of it at this moment, written over `to`; how
    /// many numbers that was. Only asked while somebody is looking.
    fn show(&self, _to: &mut [f32]) -> usize {
        0
    }
}

/// The most samples [`Speaks::speak`] is asked for at once.
pub const MOST: usize = 256;

/// A line worked out beforehand.
#[derive(Clone, Debug, Default)]
pub struct Take {
    pub rate: f32,
    pub samples: Vec<f32>,
    /// Where each sound of the line begins, in samples, and where the last one
    /// ends: one more than there are sounds, and never going back.
    pub starts: Vec<u32>,
    /// Where each cycle of the voice begins, for changing the pitch and not the
    /// throat. Empty where nobody looked.
    pub pulses: Vec<u32>,
}

/// A voice that works a whole line out at once, however long that takes. Never
/// on the audio thread.
pub trait Renders: Send {
    fn render(&mut self, line: &Line, body: &Body, own: &[f32; OWN]) -> Take;
}

/// A line that is going to be said, and how it stands to the one before it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Coming {
    pub line: Line,
    /// The pitch its melody is counted from.
    pub hz: f32,
    /// Seconds of silence before it. None: it is sung on from the last.
    pub gap: f32,
    /// As [`Now::free`].
    pub free: bool,
}

/// One setting a bank has of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    pub name: &'static str,
    pub least: f32,
    pub most: f32,
    /// Where it stands until it is turned.
    pub usual: f32,
    /// What the whole numbers from `least` up are called, if it is a choice.
    pub names: &'static [&'static str],
}

/// A voice that comes from outside: files, opened.
///
/// None of this is called on the audio thread, and none of it may keep the
/// caller waiting: what takes time is done on a thread of the bank's own.
pub trait Bank: Send + Sync {
    /// What to call it on the screen.
    fn name(&self) -> &str;

    /// One more of it, to speak at the same time as the others.
    fn speaker(&self) -> Box<dyn Speaks>;

    /// These are going to be said, by this body with these settings, in this
    /// order, and nothing that was expected before. A voice that makes its sound
    /// as it goes has nothing to do here.
    fn expect(&self, _lines: &[Coming], _body: &Body, _own: &[f32; OWN]) {}

    /// How many of what was [expected](Self::expect) are still being worked
    /// out, for the screen.
    fn waiting(&self) -> usize {
        0
    }

    /// The pitch it is at home at, in hertz: where it speaks when nobody asks
    /// for another.
    fn pitch(&self) -> Option<f32> {
        None
    }

    /// What the numbers in `own` mean to it, from the first on. They arrive in
    /// each setting's own units. No more than [`OWN`].
    fn settings(&self) -> &'static [Setting] {
        &[]
    }

    /// Who is in the file, if there is more than one. `own[0]` is which.
    fn speakers(&self) -> &[String] {
        &[]
    }
}
