//! **Renaming a track where its name is**, on a double-click.
//!
//! One module because it is one gesture on two surfaces: the arrangement's
//! header and the mixer's strip show the same name of the same track.
//!
//! # Why the in-progress name lives on the app
//!
//! It must survive the frame, and only *one* name may be edited at a time:
//! two fields both believing they have focus is how a rename ends up on the
//! wrong track. One `Option` on the app answers both.
//!
//! # And why it also records *which surface*
//!
//! The mixer and the arrangement are usually both on screen. If both drew a
//! `TextEdit` with the same [`field_id`], each would receive every keystroke —
//! egui gates text events on `memory.has_focus(id)`, and
//! `InputState::filtered_events` clones the event list rather than draining it
//! — and every letter would arrive twice. So only the surface the
//! double-click landed on draws the field.
//!
//! The keymap does not fight the field: while it is open the keymap stands
//! down entirely (`App::keys_held`), so `m` types an m rather than muting,
//! Backspace takes back a letter rather than deleting the selected clip, and
//! Escape closes the field and nothing else.

use egui::{Rect, Sense, Ui};

use applause_model::ids::TrackId;
use applause_model::track::TrackCommand;

use crate::intent::Intent;

/// Which surface is drawing the field.
///
/// A name appears in two places at once and only one of them may be a live
/// widget. Whichever surface the double-click landed on owns the edit until it
/// ends; the other keeps painting the name as text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The arrangement's track header column.
    Arrange,
    /// A mixer strip.
    Mixer,
}

/// The name being typed, if one is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Renaming {
    /// Whose name, where it is being edited, and what has been typed so far.
    editing: Option<(TrackId, Surface, String)>,
    /// The field has not been drawn yet, so its text still wants selecting.
    fresh: bool,
}

impl Renaming {
    /// Whether `track`'s name is being edited **on this surface**. Both
    /// arguments matter: see the module docs.
    pub fn is(&self, track: TrackId, on: Surface) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|(id, at, _)| *id == track && *at == on)
    }

    /// Whether `track`'s name is being edited anywhere.
    ///
    /// For the surface that is *not* editing: it must still know to leave the
    /// name alone rather than draw a hit area over a field on top of it.
    pub fn any(&self, track: TrackId) -> bool {
        self.editing.as_ref().is_some_and(|(id, _, _)| *id == track)
    }

    /// Begin editing, seeded with the name as it stands.
    pub fn begin(&mut self, track: TrackId, on: Surface, name: &str) {
        self.editing = Some((track, on, name.to_string()));
        self.fresh = true;
    }

    pub fn cancel(&mut self) {
        self.editing = None;
    }

    /// End the edit and keep what was typed, as clicking away does — for a
    /// project that is leaving the screen with its field still open.
    pub fn finish(&mut self) -> Vec<Intent> {
        let Some((id, _, text)) = self.editing.take() else {
            return Vec::new();
        };
        let name = text.trim().to_string();
        if name.is_empty() {
            return Vec::new();
        }
        vec![Intent::Command(vec![
            TrackCommand::Rename { id, name }.into()
        ])]
    }

    /// Draw the field over `rect`, and return what it decided.
    ///
    /// Returns the commands for a finished rename — never a partial one: one
    /// undo entry, committed on Enter or on the field losing focus.
    ///
    /// An empty name is a **cancel** rather than an edit: a nameless track is
    /// unusable in every list that names one.
    pub fn field(&mut self, ui: &mut Ui, rect: Rect, track: TrackId, on: Surface) -> Vec<Intent> {
        let Some((editing, at, text)) = self.editing.as_mut() else {
            return Vec::new();
        };
        // Only on the surface that owns the edit (see the module docs).
        if *editing != track || *at != on {
            return Vec::new();
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let out = egui::TextEdit::singleline(text)
            .id(field_id(track))
            .margin(egui::Margin::symmetric(2, 0))
            .font(egui::TextStyle::Small)
            .desired_width(rect.width())
            .show(&mut child);
        let field = out.response;
        field.request_focus();

        // **Seeded and selected**: the field opens holding the name it is
        // replacing, and typing replaces it.
        if std::mem::take(&mut self.fresh) {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            );
            let mut state = out.state;
            state.cursor.set_char_range(Some(all));
            state.store(child.ctx(), field_id(track));
        }

        let (enter, escape) = child.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            self.cancel();
            return Vec::new();
        }
        // `lost_focus` as well as Enter: clicking away keeps the new name.
        if !enter && !field.lost_focus() {
            return Vec::new();
        }
        self.finish()
    }
}

/// The text field's own id, so focus survives the frame and a test can find it.
pub fn field_id(track: TrackId) -> egui::Id {
    crate::pane::id(("rename-track", track.get()))
}

/// The click target over a name, registered by both surfaces. Returned whole
/// rather than as a `bool`: a double click opens the field, and a *single* one
/// still selects the track.
///
/// **Register it after whatever else covers these pixels.** egui resolves an
/// overlap in favour of the widget declared last, and a header's own row-wide
/// interact sits under the whole name.
pub fn hit(ui: &Ui, rect: Rect, track: TrackId) -> egui::Response {
    ui.interact(rect, hit_id(track), Sense::click())
}

/// The hit area's id — absolute, so a test can find the name in the composed
/// window.
pub fn hit_id(track: TrackId) -> egui::Id {
    crate::pane::id(("rename-hit", track.get()))
}
