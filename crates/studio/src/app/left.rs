//! **The window as it was left**: which panels were open and how large, kept
//! with this machine's settings and put back at the next launch.
//!
//! Which editor is open is not among them: that is about the project in front,
//! and a new one begins with the arrangement.

use super::App;
use crate::settings::Window;

impl App {
    /// Open what was open.
    pub(super) fn open_as_left(&mut self) {
        let was = &self.settings.window;
        self.sidebar.open = was.browser;
        self.sidebar.tab = was.tab;
        self.mixer = was.mixer;
        self.looper.open = was.looper;
        self.modulation = was.modulation;
        self.notepad.open = was.notepad;
        self.notepad.prompter.on = was.prompter;
        self.notepad.prompter.size = was.prompter_size;
    }

    /// Note what is open, to be written down when the button is let go.
    pub(super) fn note_as_left(&mut self) {
        let now = Window {
            browser: self.sidebar.open,
            tab: self.sidebar.tab,
            mixer: self.mixer,
            looper: self.looper.open,
            modulation: self.modulation,
            notepad: self.notepad.open,
            prompter: self.notepad.prompter.on,
            prompter_size: self.notepad.prompter.size,
            ..self.settings.window.clone()
        };
        if now != self.settings.window {
            self.settings.window = now;
            self.browsers_changed = true;
        }
    }

    /// Note how large a panel has been dragged. A window made smaller makes its
    /// panels smaller as well, and that is not somebody's choice of a size.
    pub(super) fn note_size(
        &mut self,
        ctx: &egui::Context,
        panel: egui::Id,
        size: f32,
        of: impl FnOnce(&mut Window) -> &mut Option<f32>,
    ) {
        let edge = ctx.read_response(panel.with("__resize"));
        if edge.is_some_and(|r| r.dragged() || r.drag_stopped()) {
            *of(&mut self.settings.window) = Some(size.round());
            self.browsers_changed = true;
        }
    }
}
