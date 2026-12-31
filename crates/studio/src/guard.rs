//! **The question before the work disappears** — save, discard or come back.
//!
//! Three gestures throw away whatever is in the session: New, Open, and closing
//! the window. With unsaved changes, each asks first.
//!
//! # Asking is the frontend's job, not the edit layer's
//!
//! [`applause_edit`] performs `Request::New` the moment it is asked, and that is
//! correct: a client with no screen — the CLI, a test — was told to do
//! something and must do it. What the edit layer contributes is the *fact*:
//! [`Action::discards`](applause_edit::action::Action::discards) marks the
//! verbs that replace the document, so this window knows which ones to ask
//! about without keeping its own list of ids that would go stale.
//!
//! # Save is not one step
//!
//! "Save, then close" is two dialogs when the project has never been saved:
//! the guard runs Save, Save finds no path, a file browser opens, and *then*
//! the thing the user originally asked for happens. [`Pending`] is that second
//! half, carried through however many windows it takes.

use egui::{RichText, Ui};

use applause_edit::action::Value;

use crate::tabs::TabId;
use crate::theme;

/// Something the app will do once the current project has been dealt with.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    /// Run this action, with the value it was already given. Not resolved yet:
    /// the guard may end in a save, and the document it runs against must be
    /// the one that exists when it finally runs.
    Act(String, Option<Value>),
    /// Close this tab — which is in front while the question is up.
    CloseTab(TabId),
    /// Close the window. Asked once for each project with unsaved work.
    Quit,
}

impl Pending {
    /// What the guard says is about to happen, in the user's words.
    pub fn what(&self) -> &str {
        match self {
            Pending::Quit => "closing",
            Pending::CloseTab(_) => "closing this tab",
            Pending::Act(id, _) if id.starts_with("project.new") => "starting a new project",
            Pending::Act(_, _) => "opening another project",
        }
    }
}

/// What the guard decided this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Still asking.
    Waiting,
    /// Save first, then go on.
    Save,
    /// Go on and lose the changes.
    Discard,
    /// Never mind.
    Cancel,
}

/// Draw the question. Modal in the only sense egui has one: nothing else is
/// drawn under it that can be clicked, because the caller stops drawing.
pub fn show(ui: &mut Ui, project: &str, pending: &Pending) -> Answer {
    let mut answer = Answer::Waiting;
    let screen = ui.ctx().viewport_rect();

    egui::Window::new("Unsaved changes")
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .show(ui.ctx(), |ui| {
            ui.label(RichText::new(format!(
                "{project} has changes you have not saved."
            )));
            ui.label(
                RichText::new(format!("They will be lost by {}.", pending.what()))
                    .small()
                    .color(theme::text_dim()),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    answer = Answer::Save;
                }
                if ui.button("Cancel").clicked() {
                    answer = Answer::Cancel;
                }
                // Last, and separated: the button that loses work should not be
                // the one under the pointer when the window opens.
                ui.add_space(24.0);
                if ui
                    .button(RichText::new("Discard").color(theme::meter_clip()))
                    .on_hover_text("lose the changes and carry on")
                    .clicked()
                {
                    answer = Answer::Discard;
                }
            });

            // Escape is Cancel — the safe answer, and the one a stray keypress
            // should mean. There is deliberately no key for Discard.
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                answer = Answer::Cancel;
            }
        });
    answer
}

/// Say that something waits for the project to be saved. Whether the person
/// would rather it did not happen: the save goes on all the same.
pub fn wait(ui: &mut Ui, project: &str, pending: &Pending) -> bool {
    let mut cancel = false;
    let screen = ui.ctx().viewport_rect();
    egui::Window::new("Saving")
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .show(ui.ctx(), |ui| {
            ui.label(format!("Writing {project} before {}…", pending.what()));
            ui.add_space(8.0);
            cancel = ui.button("Cancel").clicked();
        });
    cancel || ui.input(|i| i.key_pressed(egui::Key::Escape))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_what_is_about_to_happen() {
        // The answer depends on whether the window is closing or a different
        // project is opening.
        assert_eq!(Pending::Quit.what(), "closing");
        assert_eq!(
            Pending::Act("project.new".into(), None).what(),
            "starting a new project"
        );
        assert_eq!(
            Pending::Act("project.open".into(), Some(Value::Text("/x".into()))).what(),
            "opening another project"
        );
    }
}
