//! **The instrument in hand**: the one whose window was pressed last. Its track
//! is selected and has the keyboard, so that what is being looked at is what is
//! played.
//!
//! It stays in hand while its window is open and its track selected. Arming a
//! track says the keyboard is meant for that one, and takes it back; so does
//! recording, which the session sees to
//! ([`compile::in_hand`](applause_session::compile::in_hand)).

use std::collections::BTreeSet;

use super::{listening::instrument_of, App};
use applause_edit::Selection;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::track::TrackKind;

/// The instrument that has the keyboard.
pub(super) struct InHand {
    processor: ProcessorId,
    track: TrackId,
    /// The MIDI tracks that were armed when it was picked up.
    armed: BTreeSet<TrackId>,
}

impl App {
    /// Take in hand what `processor` is, if it is a track's instrument: an
    /// effect has no keys. What is selected on that track already stays so.
    pub(super) fn pick_up(&mut self, processor: ProcessorId) {
        let Some(track) = instrument_of(self.session.document(), processor) else {
            return;
        };
        if self.driver.edit.selection.tracks().lead() != Some(track) {
            let mut selection = Selection::new();
            selection.select_track(track);
            self.driver.edit.selection = selection;
        }
        let armed = self.armed_for_midi();
        self.in_hand = Some(InHand {
            processor,
            track,
            armed,
        });
    }

    /// Put it down when it is over, and tell the session where the keyboard
    /// goes. Once a frame rather than everywhere any of it changes: the session
    /// ignores a track it has been told already.
    pub(super) fn aim_keyboard(&mut self) {
        let lead = self.driver.edit.selection.tracks().lead();
        if self.in_hand.as_ref().is_some_and(|i| !self.still_in_hand(i, lead)) {
            self.in_hand = None;
        }
        self.session.set_midi_target(lead);
        self.session.set_midi_in_hand(self.in_hand.as_ref().map(|i| i.track));
    }

    fn still_in_hand(&self, held: &InHand, lead: Option<TrackId>) -> bool {
        lead == Some(held.track)
            && self.showing_editors().contains(&held.processor)
            && instrument_of(self.session.document(), held.processor) == Some(held.track)
            && self.armed_for_midi().is_subset(&held.armed)
    }

    fn armed_for_midi(&self) -> BTreeSet<TrackId> {
        let tracks = self.session.document().tracks.iter();
        tracks.filter(|t| t.arm && t.kind == TrackKind::Midi).map(|t| t.id).collect()
    }
}
