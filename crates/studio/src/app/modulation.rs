//! **The panel of LFOs and macros in this window**, and giving a control to one.
//!
//! What the panel looks like is [`crate::modulation`].

use egui::Ui;

use applause_edit::ops::{lanes, movers};
use applause_model::automation::AutomationTarget;
use applause_model::ids::TrackId;
use applause_model::movers::MoverKind;

use super::App;
use crate::intent::Intent;
use crate::modulation::{self, By, Live};

impl App {
    /// The panel, under the arrangement.
    pub(super) fn modulation_panel(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if !self.modulation {
            return Vec::new();
        }
        let names = self.param_names();
        let touched = self.driver.to_move.map(|(track, target)| (track, target, self.called(track, target)));
        let live = Live {
            doc: self.session.document(),
            names: &names,
            touched,
            playhead: self.session.transient().playhead,
        };
        let panel = egui::Panel::bottom("modulation")
            .resizable(true)
            .min_size(modulation::MIN_PANEL_H)
            .default_size(self.settings.window.modulation_height.unwrap_or(modulation::PANEL_H))
            .show(ui, |ui| live.show(ui));
        crate::calm::here(ui, panel.response.rect);
        let size = panel.response.rect.height();
        self.note_size(ui.ctx(), "modulation".into(), size, |w| &mut w.modulation_height);
        panel.inner
    }

    /// A control's name, as the search for something to automate has it.
    fn called(&self, track: TrackId, target: AutomationTarget) -> String {
        let entry = self.automatable(track).into_iter().find(|e| e.target == target);
        entry.map_or_else(|| crate::auto::label(target, None), |e| e.name)
    }

    /// Have an LFO or a macro move `target` on `track`, and show the panel, where how
    /// far it goes is set. One step of undo, with the lane and the mover it makes.
    pub(super) fn move_with(&mut self, track: TrackId, target: AutomationTarget, by: By) {
        let doc = self.session.document();
        if doc.track(track).is_none() {
            self.status = "that control's track is gone".into();
            return;
        }
        let entry = self.automatable(track).into_iter().find(|e| e.target == target);
        let scale = entry.and_then(|e| e.scale);
        if target.needs_scale() && scale.is_none() && lanes::on(doc, track, target).is_none() {
            self.status = "that plugin is not loaded, so its knob has no range to move in".into();
            return;
        }
        let ids = self.session.ids();
        let (lane, fresh) = (ids.lane(), ids.mover());
        let doc = self.session.document();
        let (id, kind) = match by {
            By::Old(id) => match doc.mover(id) {
                Some(m) => (id, m.kind),
                None => return,
            },
            By::Lfo => (fresh, movers::lfo()),
            By::Macro => (fresh, MoverKind::Macro),
        };
        let mut cmds = match by {
            By::Old(_) => Vec::new(),
            _ => vec![movers::add(doc, id, kind)],
        };
        cmds.extend(movers::give(doc, lane, (track, target, scale), (id, &kind)));
        self.dispatch(vec![Intent::Command(cmds)]);
        self.modulation = true;
        let doc = self.session.document();
        let by = doc.mover(id).map_or("", |m| &m.name);
        self.status = format!("{by} moves {} on {}", self.called(track, target), doc.track(track).map_or("", |t| &t.name));
    }

    /// The last control anything moved, with an LFO of its own.
    pub(super) fn move_touched(&mut self) {
        match self.driver.to_move {
            Some((track, target)) => self.move_with(track, target, By::Lfo),
            None => self.status = "move a fader or a knob first, then ask again".into(),
        }
    }
}
