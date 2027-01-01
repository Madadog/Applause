//! **Tuning** — which pitch the keys of the song sound.
//!
//! The song has one or none. None is twelve equal steps to the octave, which is
//! how every project was before there was a choice, and is not written down. What a
//! tuning is, and what a Scala file says of one, is [`applause_music::tuning`]'s.
//!
//! Each track goes by it or does not ([`Track::tuned`]): left to itself one does
//! unless it is known to be drums, whose keys are not pitches. A single note can be
//! off its key besides ([`Expression::tune`]), and that is counted from wherever
//! the key is then, so a third that was made exact goes along when its chord is
//! moved.
//!
//! [`Expression::tune`]: crate::note::Expression::tune

use serde::{Deserialize, Serialize};

pub use applause_music::tuning::{
    library, named, place, sounds, Keys, Preset, Scale, Spot, Step, Tuning, MIDDLE_C,
};

use crate::command::Commands;
use crate::diff::emit;
use crate::document::{reject, Document, Event};
use crate::harmony::Use;
use crate::ids::TrackId;
use crate::note::Note;
use crate::track::Track;

/// Tuning the song.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "tuning", category = Marker)]
pub enum TuningCommand {
    /// Tune the song, or with `None` go back to twelve equal steps.
    Set { tuning: Option<Tuning> },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum TuningEvent {
    Changed { tuning: Option<Tuning> },
}

impl Track {
    /// Whether it goes by the song's tuning.
    pub fn is_tuned(&self) -> bool {
        match self.tuned {
            Use::Auto => !self.is_kit(),
            Use::Always => true,
            Use::Never => false,
        }
    }
}

impl Document {
    /// The tuning a track goes by: the song's, if it has one and the track goes by
    /// it.
    pub fn tuning_of(&self, track: TrackId) -> Option<&Tuning> {
        let tuning = self.tuning.as_ref()?;
        self.track(track).is_none_or(Track::is_tuned).then_some(tuning)
    }

    pub(crate) fn apply_tuning(&mut self, cmd: TuningCommand) -> Vec<Event> {
        let TuningCommand::Set { tuning } = cmd;
        if let Some(why) = tuning.as_ref().and_then(Tuning::trouble) {
            return reject(why);
        }
        self.tuning.clone_from(&tuning);
        vec![TuningEvent::Changed { tuning }.into()]
    }

    pub(crate) fn fold_tuning(&mut self, ev: &TuningEvent) {
        let TuningEvent::Changed { tuning } = ev;
        self.tuning.clone_from(tuning);
    }
}

/// The pitch a note sounds where it is not bent: its key's, and what it is off it.
/// `None` on a key that sounds nothing.
pub fn pitch(tuning: Option<&Tuning>, note: &Note) -> Option<f64> {
    Some(sounds(tuning, note.pitch)? + f64::from(note.expression.tune) / 100.0)
}

pub(crate) fn diff_tuning(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.tuning != new.tuning {
        let tuning = new.tuning.clone();
        emit(events, work, TuningEvent::Changed { tuning }.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ProcessorId;
    use crate::plugin::{PluginCommand, PluginRef, PluginSlot};
    use crate::track::{TrackCommand, TrackKind};
    use applause_plugin::BuiltinId;

    #[test]
    fn a_song_in_twelve_equal_steps_says_nothing_of_it() {
        let mut d = Document::default();
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains("tuning"), "{json}");
        let t = Tuning::new(named("partch").unwrap());
        d.apply(TuningCommand::Set { tuning: Some(t) });
        let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(back, d);
        assert_eq!(back.tuning.unwrap().scale.len(), 43);
    }

    #[test]
    fn what_cannot_be_played_is_refused() {
        let mut d = Document::default();
        let mut t = Tuning::new(named("19").unwrap());
        t.keys.hz = 0.0;
        assert!(d.apply(TuningCommand::Set { tuning: Some(t) })[0].is_rejection());
        assert_eq!(d.tuning, None);
    }

    #[test]
    fn drums_are_left_alone_unless_it_is_said() {
        let mut d = Document::default();
        let id = TrackId(1);
        d.apply(TrackCommand::Add { id, kind: TrackKind::Midi, name: "beat".into() });
        let tuning = Some(Tuning::new(named("19").unwrap()));
        d.apply(TuningCommand::Set { tuning });
        assert!(d.tuning_of(id).is_some());
        d.apply(PluginCommand::Insert {
            track: id,
            slot: PluginSlot::Instrument,
            id: ProcessorId(2),
            plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
        });
        assert!(d.tuning_of(id).is_none());
        d.apply(TrackCommand::SetTuned { id, usage: Use::Always });
        assert!(d.tuning_of(id).is_some());
    }
}
