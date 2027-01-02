//! What a short label is short for.
//!
//! A strip or a header has room for "M", not "Mute", so every abbreviated
//! control says on hover what it is in full and, in a few words, what it
//! does. One table, so the arrangement's M and the mixer's M say the same
//! thing.

use applause_model::automation::AutoMode;
use applause_model::track::TrackKind;

/// A short label's full name and what it does, for its hover text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tip {
    pub name: &'static str,
    pub does: &'static str,
}

impl Tip {
    const fn new(name: &'static str, does: &'static str) -> Self {
        Self { name, does }
    }

    /// The hover text: the name, then what it does on the line under it.
    pub fn text(self) -> String {
        format!("{}\n{}", self.name, self.does)
    }

    /// The same, with a line about a modifier or a second gesture.
    pub fn with(self, more: &str) -> String {
        format!("{}\n{}\n{more}", self.name, self.does)
    }
}

pub const MUTE: Tip = Tip::new("Mute", "Silences this track's output");
pub const SOLO: Tip = Tip::new("Solo", "Hear only soloed tracks");
pub const ARM: Tip = Tip::new("Record arm", "Records onto this track");
pub const AUTOMATION: Tip = Tip::new("Automation", "Shows this track's automation lanes");
pub const NOTES: Tip = Tip::new("Notes", "Opens this track's notes here");
pub const TAKES: Tip = Tip::new("Takes", "Shows this track's recorded takes");
pub const POLARITY: Tip = Tip::new("Polarity invert", "Flips the waveform upside down");
pub const PRE: Tip = Tip::new("Pre-fader send", "Ignores this track's fader");
pub const POST: Tip = Tip::new("Post-fader send", "Follows this track's fader");
pub const LUFS: Tip = Tip::new("Loudness (LUFS)", "How loud the mix sounds");
pub const VELOCITY: Tip = Tip::new("Velocity", "How hard each note plays");
pub const REFERENCE: Tip =
    Tip::new("Reference", "Not in the song: heard instead of it with Ctrl+R, to compare");
pub const QUANTIZE: Tip = Tip::new("Quantize", "What Quantize rounds notes to");

/// The track kinds' short labels (see [`crate::arrange::kind_label`]).
pub fn kind(kind: TrackKind) -> Tip {
    match kind {
        TrackKind::Midi => Tip::new("MIDI track", "Plays notes through an instrument"),
        TrackKind::Audio => Tip::new("Audio track", "Plays and records sound"),
        TrackKind::Bus => Tip::new("Bus", "Mixes other tracks together"),
    }
}

/// An automation lane's mode chip (see [`crate::auto::mode_chip`]).
pub fn mode(mode: AutoMode) -> Tip {
    match mode {
        AutoMode::Read => Tip::new("Read", "Plays the lane's curve back"),
        AutoMode::Touch => Tip::new("Touch", "Records while a control is held"),
        AutoMode::Latch => Tip::new("Latch", "Records from the first touch"),
        AutoMode::Write => Tip::new("Write", "Records over everything while playing"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_description_is_brief() {
        let mut all = vec![
            MUTE, SOLO, ARM, AUTOMATION, NOTES, TAKES, POLARITY, PRE, POST, LUFS, VELOCITY, QUANTIZE,
        ];
        all.extend([TrackKind::Midi, TrackKind::Audio, TrackKind::Bus].map(kind));
        all.extend(
            [
                AutoMode::Read,
                AutoMode::Touch,
                AutoMode::Latch,
                AutoMode::Write,
            ]
            .map(mode),
        );
        for t in all {
            let words = t.does.split_whitespace().count();
            assert!(
                (3..=6).contains(&words),
                "{}: \"{}\" is {words} words",
                t.name,
                t.does
            );
            assert!(t.text().starts_with(t.name));
        }
    }
}
