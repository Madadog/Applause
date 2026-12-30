//! **Saves that go on while the window does** — taking note of how they went,
//! and what waits for them.
//!
//! The writing is on a thread of its own ([`Session::begin_save`]), so Save
//! returns before anything is on the disk. Nothing that would lose the project
//! may happen until it is: "save, then close" puts the closing in
//! [`App::held`], with a small window to say so, and it goes on from there. If
//! the save fails it does not, and the status line says why.
//!
//! [`Session::begin_save`]: applause_session::Session::begin_save

use std::time::Duration;

use egui::Ui;

use applause_edit::drive::complaint;
use applause_session::{Saved, Session};

use super::App;
use crate::guard::{self, Pending};
use crate::intent::Intent;

/// How soon a window with nothing else to draw looks again.
const AGAIN: Duration = Duration::from_millis(30);

/// Something that waits until what is being written is.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub then: Pending,
    /// The person has agreed to lose what is not saved, so there is nothing
    /// more to ask.
    pub agreed: bool,
}

impl App {
    /// Whether a project `pending` would take away is still being written.
    fn in_the_way(&self, held: &Held) -> bool {
        // Of what is to be thrown away, an autosave is in the way as well: it
        // would have to be waited for.
        let busy = |s: &Session| match held.agreed {
            true => s.writes_pending(),
            false => s.saving_to().is_some(),
        };
        match held.then {
            Pending::Quit => self
                .tabs()
                .iter()
                .any(|t| self.session_of(t.id).is_some_and(busy)),
            Pending::CloseTab(id) => self.session_of(id).is_some_and(busy),
            Pending::Act(..) => busy(&self.session),
        }
    }

    /// Have `then` wait, if it has to for something that is being written.
    /// Returns whether it does; if not, it is for the caller to go on with.
    pub(super) fn hold(&mut self, then: Pending, agreed: bool) -> bool {
        let held = Held { then, agreed };
        let wait = self.in_the_way(&held);
        if wait {
            self.held = Some(held);
        }
        wait
    }

    /// Once a frame: say how the saves of the project in front went, and go on
    /// with what waited for them.
    pub(super) fn tend_saves(&mut self, ui: &mut Ui) {
        for saved in self.session.take_saved() {
            self.heed(saved, None);
        }
        if let Some(held) = self.held.clone() {
            if self.in_the_way(&held) {
                let name = match held.then {
                    Pending::CloseTab(id) => self.tab_name(id),
                    _ => self.project_name(),
                };
                if guard::wait(ui, &name, &held.then) {
                    self.held = None;
                    self.stay();
                    self.status = "cancelled".into();
                }
            } else {
                self.held = None;
                self.go_on(held, ui.ctx());
            }
        }
        let tabs = self.tabs();
        let writing = |s: &Session| s.writes_pending();
        if tabs
            .iter()
            .any(|t| self.session_of(t.id).is_some_and(writing))
        {
            ui.ctx().request_repaint_after(AGAIN);
        }
    }

    /// Do what waited. Something may have been done since the save was begun,
    /// and that is asked about like anything else.
    fn go_on(&mut self, held: Held, ctx: &egui::Context) {
        match held.then {
            then if held.agreed => self.perform(then, ctx),
            Pending::Quit => self.perform(Pending::Quit, ctx),
            Pending::CloseTab(id) => self.close_tab(id),
            Pending::Act(id, value) => self.dispatch(vec![Intent::Action(id, value)]),
        }
    }

    /// Say how a save went: of the project in front, or of the one with this
    /// name.
    pub(super) fn heed(&mut self, saved: Saved, of: Option<String>) {
        if saved.result.is_err() {
            // The work is still here, which is the whole point of having
            // waited.
            self.held = None;
            self.stay();
        }
        let file = saved.path.file_name().unwrap_or_default().to_string_lossy();
        match complaint(&saved) {
            Some(why) => {
                self.status = match of {
                    Some(name) => format!("{name}: {why}"),
                    None => why,
                }
            }
            // Unless something else has been said meanwhile.
            None if self.status == format!("Saving {file}…") => {
                self.status = format!("Saved {file}");
            }
            None => {}
        }
        // There may be a file in the folder it is looking at that was not.
        self.sidebar.refresh();
    }

    fn tab_name(&self, id: crate::tabs::TabId) -> String {
        let tabs = self.tabs();
        let tab = tabs.into_iter().find(|t| t.id == id);
        tab.map_or_else(|| self.project_name(), |t| t.name)
    }

    /// Wait for everything that is being written, on the way out: the program
    /// ends without taking its projects apart.
    #[cfg_attr(target_os = "emscripten", allow(dead_code))] // a page has no end to hear of
    pub(super) fn finish_saves(&mut self) {
        let parked = self.tabs.sessions();
        for session in std::iter::once(&mut self.session).chain(parked) {
            session.call_off_autosave();
            session.finish_writing();
            for saved in session.take_saved() {
                if let Some(why) = complaint(&saved) {
                    eprintln!("{why}");
                }
            }
        }
    }
}
