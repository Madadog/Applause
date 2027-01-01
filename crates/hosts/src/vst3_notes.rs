//! **What is said of one note to a VST3 plugin**: its own bend, and its own modulation.
//!
//! VST3 says it of a number the note was given as it began, so every note gets one. It is
//! the same for two strikes of a key that is still down, since letting go of either has to
//! find what it ends, and another once the key has been up: what fades out of an old note
//! is not to be bent with a new one.
//!
//! A plugin says which of these it knows, and is told no others.

use applause_plugin::{key_of, NoteExpr, KEYS};
use vst3::Steinberg::kResultOk;
use vst3::Steinberg::Vst::{
    IEditController, INoteExpressionController, INoteExpressionControllerTrait,
    NoteExpressionTypeID, NoteExpressionTypeIDs_, NoteExpressionTypeInfo,
};
use vst3::ComPtr;

/// How far VST3's whole range of tuning is, in semitones either way.
const TUNING: f64 = 120.0;

/// The numbers of the notes, and what of them the plugin listens to.
pub(crate) struct Numbered {
    /// How often each key is down, and how often it has been up.
    keys: Vec<(u8, u16)>,
    pub(crate) tunes: bool,
    pub(crate) brightens: bool,
}

impl Numbered {
    pub(crate) fn of(controller: Option<&ComPtr<IEditController>>) -> Self {
        let mut all = Self { keys: vec![(0, 0); KEYS], tunes: false, brightens: false };
        let Some(c) = controller.and_then(|c| c.cast::<INoteExpressionController>()) else {
            return all;
        };
        // SAFETY: an interface of a plugin that is alive, asked on the thread that made it,
        // and a struct of numbers and text for it to fill in.
        unsafe {
            for k in 0..c.getNoteExpressionCount(0, 0).clamp(0, 256) {
                let mut info: NoteExpressionTypeInfo = std::mem::zeroed();
                if c.getNoteExpressionInfo(0, 0, k, &mut info) == kResultOk {
                    all.tunes |= info.typeId == NoteExpressionTypeIDs_::kTuningTypeID as u32;
                    all.brightens |= info.typeId == NoteExpressionTypeIDs_::kBrightnessTypeID as u32;
                }
            }
        }
        all
    }

    /// The number of the note that begins.
    pub(crate) fn on(&mut self, channel: u8, pitch: u8) -> i32 {
        let key = &mut self.keys[key_of(channel, pitch)];
        key.0 = key.0.saturating_add(1);
        self.number(channel, pitch)
    }

    /// The number of the note that ends.
    pub(crate) fn off(&mut self, channel: u8, pitch: u8) -> i32 {
        let number = self.number(channel, pitch);
        let key = &mut self.keys[key_of(channel, pitch)];
        key.0 = key.0.saturating_sub(1);
        if key.0 == 0 {
            key.1 = (key.1 + 1) % 1000;
        }
        number
    }

    /// The number of the note that is down.
    pub(crate) fn number(&self, channel: u8, pitch: u8) -> i32 {
        let key = key_of(channel, pitch);
        (key + KEYS * usize::from(self.keys[key].1)) as i32
    }

    /// What the plugin calls `which` and where `value` is in its range, if it knows it.
    pub(crate) fn told(&self, which: NoteExpr, value: f32) -> Option<(NoteExpressionTypeID, f64)> {
        let value = f64::from(value);
        let (known, id, to) = match which {
            NoteExpr::Tuning => {
                (self.tunes, NoteExpressionTypeIDs_::kTuningTypeID, 0.5 + value / TUNING / 2.0)
            }
            NoteExpr::Modulation => {
                (self.brightens, NoteExpressionTypeIDs_::kBrightnessTypeID, value)
            }
            NoteExpr::Pressure => return None,
        };
        known.then_some((id as u32, to.clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_has_one_number_from_its_beginning_to_its_end() {
        let mut n = Numbered::of(None);
        let first = n.on(0, 60);
        assert_eq!((n.number(0, 60), n.on(0, 60)), (first, first), "struck again while down");
        assert_ne!(n.on(1, 60), first);
        assert_eq!((n.off(0, 60), n.off(0, 60)), (first, first));
        assert_ne!(n.on(0, 60), first, "what is left of the old one is not this one");
        for _ in 0..70_000 {
            assert!(n.off(0, 60) >= 0);
            n.on(0, 60);
        }
    }

    #[test]
    fn a_plugin_is_told_what_it_knows_in_its_own_measure() {
        let mut n = Numbered::of(None);
        assert_eq!(n.told(NoteExpr::Tuning, 1.0), None);
        (n.tunes, n.brightens) = (true, true);
        let (_, octave) = n.told(NoteExpr::Tuning, 12.0).unwrap();
        assert!((octave - 0.55).abs() < 1e-9);
        assert_eq!(n.told(NoteExpr::Tuning, 0.0).unwrap().1, 0.5);
        assert_eq!(n.told(NoteExpr::Modulation, 0.25).unwrap().1, 0.25);
        assert_eq!(n.told(NoteExpr::Pressure, 0.25), None, "that has an event of its own");
    }
}
