//! **The node graph's window, and what its verbs do** — see [`crate::graph`]
//! for what is in it.

use applause_model::ids::TrackId;
use applause_model::routing::Route;
use egui::Ui;

use super::{App, APP_ID};
use crate::graph::{Live, Scene};
use crate::intent::Intent;

/// The window the graph pops out into. Fixed, like the mixer's.
pub const GRAPH_VIEWPORT: &str = "applause-graph";

impl App {
    /// The graph, if it is open, over the arrangement or in a window of its own.
    pub(super) fn graph_window(&mut self, ui: &mut Ui, marks: &crate::apart::Marks) -> Vec<Intent> {
        if !self.graphing.open {
            return Vec::new();
        }
        let ctx = ui.ctx().clone();
        if self.graphing.detached {
            let builder = egui::ViewportBuilder::default()
                .with_app_id(APP_ID)
                .with_title("Node Graph")
                .with_inner_size([1000.0, 560.0])
                .with_window_level(self.window_level());
            return ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(GRAPH_VIEWPORT),
                builder,
                |ui, class| {
                    if ui.input(|i| i.viewport().close_requested()) {
                        self.graphing.open = false;
                    }
                    self.feel(ui);
                    let mut out = self.own_keyboard(ui, class);
                    let drawn = egui::CentralPanel::default().show(ui, |ui| self.graph(ui, marks));
                    out.extend(drawn.inner);
                    out.extend(self.prompts_over(ui));
                    out
                },
            );
        }
        let mut open = true;
        let screen = ctx.viewport_rect();
        let room = screen.size() - egui::vec2(40.0, 90.0);
        let shown = egui::Window::new("Node Graph")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(egui::vec2(1080.0, 500.0).min(room))
            .min_size(egui::vec2(300.0, 200.0))
            .max_size(screen.size() - egui::vec2(16.0, 40.0))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(&ctx, |ui| self.graph(ui, marks));
        if !open {
            self.graphing.open = false;
        }
        shown.and_then(|s| s.inner).unwrap_or_default()
    }

    fn graph(&mut self, ui: &mut Ui, marks: &crate::apart::Marks) -> Vec<Intent> {
        let live = Live {
            doc: self.session.document(),
            sel: &self.driver.edit.selection,
            marks,
            open: &self.editors,
            presets: self.presets.as_ref(),
            playhead: self.session.transient().playhead,
        };
        let asked = self.graph.show(ui, &live);
        let mut out = asked.intents;
        if let Some(carry) = asked.carry {
            out.extend(self.carry_processor(carry));
        }
        out
    }

    /// Perform one of the graph's verbs. Returns whether it was one.
    pub(super) fn perform_graph(&mut self, id: &str) -> bool {
        match id {
            "view.toggle-graph" => self.graphing.open = !self.graphing.open,
            // Asked for while it is closed, it opens there.
            "view.detach-graph" => {
                let w = &mut self.graphing;
                w.detached = !(w.open && w.detached);
                w.open = true;
            }
            "graph.track" => match self.strip_to_see() {
                Some(route) => {
                    let id = match route {
                        Route::Master => TrackId::MASTER,
                        Route::Track(id) => id,
                    };
                    self.graphing.open = true;
                    self.graph.look_at(Scene::Channel(id));
                }
                None => self.status = "Select a track to see its graph".into(),
            },
            _ => return false,
        }
        true
    }
}
