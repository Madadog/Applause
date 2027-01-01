//! **The panel of the notepad in this window**. What is in it is [`crate::notepad`].

use egui::Ui;

use super::App;
use crate::intent::Intent;
use crate::notepad::{Live, MIN_WIDTH, WIDTH};

impl App {
    /// The panel, at the right of the arrangement and the roll.
    pub(super) fn notepad_panel(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if !self.notepad.open {
            return Vec::new();
        }
        let now = self.session.transient();
        let live = Live {
            doc: self.session.document(),
            playing: now.playing,
            playhead: now.playhead,
            revision: self.session.history().revision(),
            song: self.session.documents(),
        };
        let pad = &mut self.notepad;
        let panel = egui::Panel::right("notepad")
            .resizable(true)
            .min_size(MIN_WIDTH)
            .default_size(self.settings.window.notepad_width.unwrap_or(WIDTH))
            .show(ui, |ui| pad.show(ui, live));
        crate::calm::here(ui, panel.response.rect);
        let size = panel.response.rect.width();
        self.note_size(ui.ctx(), "notepad".into(), size, |w| &mut w.notepad_width);
        panel.inner
    }
}
