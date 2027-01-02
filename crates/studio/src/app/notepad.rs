//! **The panel of the notepad in this window**. What is in it is [`crate::notepad`].

use applause_edit::prompt;
use applause_model::words::WordsCommand;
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
            song: self.session.identity(),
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

    /// What is done with the words as they are sung.
    pub(super) fn perform_lyrics(&mut self, id: &str) {
        if id == "view.toggle-prompter" {
            let on = self.notepad.open && self.notepad.prompter.on;
            self.notepad.prompter.on = !on;
            self.notepad.open |= !on;
            return;
        }
        let doc = self.session.document();
        let spoken = crate::notepad::spoken(&doc.words, &doc.tempo);
        let lines = prompt::of(doc, &spoken);
        let now = self.session.transient().playhead;
        let (text, said) = match id {
            "lyrics.line-now" => {
                let Some(line) = prompt::next(&lines, now).map(|i| &lines[i]) else {
                    self.status = match lines.iter().any(|l| !l.text.is_empty()) {
                        true => "There are no words for this part of the song in the notepad".into(),
                        false if doc.words.trim().is_empty() => "There are no words in the notepad yet".into(),
                        false => "Nothing in the notepad is under the name of a section".into(),
                    };
                    return;
                };
                let text = prompt::placed(doc, &spoken, line, now);
                (text, format!("\"{}\" begins here", line.text))
            }
            _ => (prompt::cleared(&doc.words, &spoken), "The lines share their parts out evenly again".into()),
        };
        if text != doc.words {
            self.dispatch(vec![Intent::Command(vec![WordsCommand::Set { text }.into()])]);
        }
        self.status = said;
    }
}
