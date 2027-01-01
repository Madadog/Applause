//! **The visualiser's window, and what its verbs do** — see
//! [`crate::visualiser`] for what is in it.

use std::path::Path;

use applause_model::routing::Route;
use applause_session::{Point, Sampled};
use egui::Ui;

use super::{App, APP_ID};
use crate::intent::Intent;
use crate::visualiser::{self, Live, Scene};

/// The window the visualiser pops out into. Fixed, like the mixer's.
pub const VISUALISER_VIEWPORT: &str = "applause-visualiser";

impl App {
    /// The visualiser, if it is open, over the arrangement or in a window of
    /// its own. Closed, nothing is listened to.
    pub(super) fn visualiser_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if !self.visualising.open {
            self.visualiser.rest();
            return Vec::new();
        }
        self.visualiser.tick(&self.visualising);
        let ctx = ui.ctx().clone();
        if self.visualising.detached {
            let builder = egui::ViewportBuilder::default()
                .with_app_id(APP_ID)
                .with_title("Visualiser")
                .with_inner_size([960.0, 600.0])
                .with_window_level(self.window_level());
            return ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(VISUALISER_VIEWPORT),
                builder,
                |ui, class| {
                    if ui.input(|i| i.viewport().close_requested()) {
                        self.visualising.open = false;
                    }
                    let mut out = self.own_keyboard(ui, class);
                    let drawn = egui::CentralPanel::default().show(ui, |ui| self.visualise(ui));
                    out.extend(drawn.inner);
                    out
                },
            );
        }
        let mut open = true;
        let screen = ctx.viewport_rect();
        let room = screen.size() - egui::vec2(40.0, 90.0);
        let shown = egui::Window::new("Visualiser")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(egui::vec2(920.0, 560.0).min(room))
            .min_size(egui::vec2(380.0, 260.0))
            .max_size(screen.size() - egui::vec2(16.0, 40.0))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(&ctx, |ui| self.visualise(ui));
        if !open {
            self.visualising.open = false;
        }
        shown.and_then(|s| s.inner).unwrap_or_default()
    }

    fn visualise(&mut self, ui: &mut Ui) -> Vec<Intent> {
        let live = Live {
            doc: self.session.document(),
            sounding: self.session.device().is_some(),
        };
        self.visualiser.show(&mut self.visualising, ui, &live)
    }

    /// The first of the selected tracks, or the master channel if that is what
    /// is picked.
    pub(super) fn strip_to_see(&self) -> Option<Route> {
        let sel = &self.driver.edit.selection;
        let track = sel.tracks().sorted().next().map(Route::Track);
        track.or_else(|| sel.strip().map(|_| Route::Master))
    }

    /// Perform one of the visualiser's verbs. Returns whether it was one.
    pub(super) fn perform_visualiser(&mut self, id: &str) -> bool {
        match id {
            "view.toggle-visualiser" => self.visualising.open = !self.visualising.open,
            // Asked for while it is closed, it opens there.
            "view.detach-visualiser" => {
                let w = &mut self.visualising;
                w.detached = !(w.open && w.detached);
                w.open = true;
            }
            "visualiser.track" => match self.strip_to_see() {
                Some(route) => {
                    self.visualising.open = true;
                    self.visualiser.look_at(Scene::Chain(route));
                }
                None => self.status = "Select a track to see its chain".into(),
            },
            "visualiser.freeze" => self.visualiser.frozen = !self.visualiser.frozen,
            "visualiser.render" => {
                self.visualising.open = true;
                self.status = match self.visualiser.render(&mut self.session) {
                    Ok(said) => said,
                    Err(why) => format!("Not rendered: {why}"),
                };
            }
            "visualiser.sample" => {
                if self.hold_sample() {
                    if let Some((p, audio)) = self.visualiser.held.take() {
                        self.keep_sample(p, audio);
                    }
                }
            }
            "visualiser.sample-loop" => self.sample_stretch(),
            _ => return false,
        }
        true
    }

    /// Take the last seconds at the point being looked at, now, before they
    /// are scrolled away by whatever is asked next. Says why if there are
    /// none.
    pub(super) fn hold_sample(&mut self) -> bool {
        self.visualiser.held = None;
        if !self.visualising.open {
            self.status = "Open the visualiser and play something to sample it".into();
            return false;
        }
        self.visualiser.held = self.visualiser.grab(self.visualising.grab);
        if self.visualiser.held.is_none() {
            self.status =
                "Nothing has been heard there yet: play it first, or sample the loop".into();
        }
        self.visualiser.held.is_some()
    }

    /// Write the sample held by [`hold_sample`](Self::hold_sample).
    pub(super) fn save_point(&mut self, path: &Path) {
        // Given a path outright, by a script or a test, nothing is held yet.
        if self.visualiser.held.is_none() && !self.hold_sample() {
            return;
        }
        let Some((_, audio)) = self.visualiser.held.take() else {
            return;
        };
        let seconds = audio.l.len() as f32 / self.session.config().sample_rate;
        self.status = match self.session.write_sample(&audio, path) {
            Ok(()) => format!("Wrote {seconds:.1} s to {}", path.display()),
            Err(e) => format!("Could not write {}: {e}", path.display()),
        };
    }

    /// The loop, or the song, rendered at the point being looked at and put
    /// on a track.
    fn sample_stretch(&mut self) {
        self.visualiser.settle(self.session.document());
        let Some(p) = self.visualiser.point() else {
            return;
        };
        let (from, until, what) = visualiser::stretch(&self.session);
        if let Err(why) = visualiser::renderable(&self.session, from, until, what) {
            self.status = format!("Not sampled: {why}");
            return;
        }
        let audio = self.session.render_points(&[p], from, until).pop();
        if let Some(audio) = audio {
            self.keep_sample(p, audio);
        }
    }

    fn keep_sample(&mut self, p: Point, audio: Sampled) {
        let name = self.visualiser.name_for(self.session.document(), p);
        let seconds = audio.l.len() as f32 / self.session.config().sample_rate;
        self.status = match self.session.place_sample(audio, &name, p.track()) {
            Ok(_) => format!(
                "{seconds:.1} s onto a new track, \"{name}\". It is muted: what is on it is \
                 already in the mix"
            ),
            Err(why) => format!("Not sampled: {why}"),
        };
    }
}
