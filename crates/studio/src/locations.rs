//! **Locations** — the loop, every marker and every mixer scene, listed.
//!
//! The ruler shows markers where they are; this lists them all by name and
//! position, the ones scrolled off screen included, and it is the only surface
//! mixer scenes have. Each row is ordinary commands: going somewhere is a
//! locate, renaming is typed in place, and the rest are the registry's verbs.
//!
//! Rows, not an `egui::Grid`: a grid inside a window is invisible to the
//! accessibility tree the tests read.

use egui::{RichText, Ui};

use applause_edit::action::Edit;
use applause_edit::Selection;
use applause_model::document::Document;
use applause_model::ids::MarkerId;
use applause_model::marker::MarkerCommand;
use applause_model::routing::RoutingCommand;
use applause_model::transport::TransientCommand;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::theme;

/// Everything the window reads.
pub struct Locations<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    pub playhead: MusicalTime,
}

/// Which row's name is being typed.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Named {
    Marker(MarkerId),
    Scene(usize),
}

/// A name being typed in place, held in egui's temp store while its field is
/// open.
#[derive(Clone, Debug)]
struct Naming {
    what: Named,
    text: String,
    focused: bool,
}

impl Locations<'_> {
    pub fn show(self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        egui::ScrollArea::vertical().show(ui, |ui| {
            self.looping(ui, &mut out);
            ui.separator();
            self.markers(ui, &mut out);
            ui.separator();
            self.scenes(ui, &mut out);
        });
        out
    }

    fn heading(ui: &mut Ui, text: &str) {
        ui.label(RichText::new(text).strong());
    }

    fn clock(&self, at: MusicalTime) -> RichText {
        RichText::new(self.doc.tempo.bar_beat_at(at).to_string()).monospace()
    }

    fn looping(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        Self::heading(ui, "Loop");
        let Some((from, to)) = self.doc.loop_region else {
            ui.label(
                RichText::new("None set — alt-drag on the ruler, or loop the selection")
                    .color(theme::text_dim()),
            );
            return;
        };
        ui.horizontal(|ui| {
            if ui
                .button(self.clock(from))
                .on_hover_text("Go to the start of the loop")
                .clicked()
            {
                out.push(Intent::Live(TransientCommand::Locate { at: from }));
            }
            ui.label("to");
            if ui
                .button(self.clock(to))
                .on_hover_text("Go to the end of the loop")
                .clicked()
            {
                out.push(Intent::Live(TransientCommand::Locate { at: to }));
            }
            if ui.button("Clear Loop").clicked() {
                out.push(Intent::act("transport.clear-loop"));
            }
        });
    }

    fn markers(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        Self::heading(ui, "Markers");
        let mut markers: Vec<_> = self.doc.markers.iter().collect();
        markers.sort_by_key(|m| m.at);
        if markers.is_empty() {
            ui.label(RichText::new("None yet").color(theme::text_dim()));
        }
        for m in markers {
            let picked = self.sel.markers().contains(m.id);
            let mut select = self.sel.clone();
            select.select_marker(m.id);
            ui.horizontal(|ui| {
                // The position is the button that goes there, and selects the
                // marker so the menu bar's marker verbs mean this one.
                if ui
                    .selectable_label(picked, self.clock(m.at))
                    .on_hover_text("Go here")
                    .clicked()
                {
                    out.push(Intent::cursor(Edit::Selection(select.clone())));
                    out.push(Intent::Live(TransientCommand::Locate { at: m.at }));
                }
                if let Some(name) = name_field(ui, Named::Marker(m.id), &m.name) {
                    out.push(Intent::Command(vec![MarkerCommand::Rename {
                        id: m.id,
                        name,
                    }
                    .into()]));
                }
                if ui
                    .small_button("Move to Playhead")
                    .on_hover_text("Put this marker where the playhead is")
                    .clicked()
                {
                    out.push(Intent::Command(vec![MarkerCommand::Move {
                        id: m.id,
                        at: self.playhead,
                    }
                    .into()]));
                }
                if ui.small_button("Remove").clicked() {
                    out.push(Intent::Command(vec![
                        MarkerCommand::Remove { id: m.id }.into()
                    ]));
                }
            });
        }
        if ui.button("Add Marker at Playhead…").clicked() {
            out.push(Intent::act("marker.add-at-playhead"));
        }
    }

    fn scenes(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        Self::heading(ui, "Two Mixes");
        ui.horizontal(|ui| match &self.doc.other_mix {
            None => {
                let begin = egui::Button::new("Compare Two Mixes");
                let tip = "Keep the mix as it is now as A, and go on as B. Then hear one or the \
                           other, at a click, each with its own faders, effects and settings";
                if ui.add_enabled(!self.doc.tracks.is_empty(), begin).on_hover_text(tip).clicked() {
                    out.push(Intent::act("scene.compare"));
                }
            }
            Some(other) => {
                for (name, b) in [("A", false), ("B", true)] {
                    let heard = other.hears_b == b;
                    if ui.selectable_label(heard, name).clicked() && !heard {
                        out.push(Intent::act("scene.compare"));
                    }
                }
                let tip = "Turn the master up or down until the one that is heard is as loud as \
                           the other: what is louder sounds better";
                if ui.button("As Loud as the Other").on_hover_text(tip).clicked() {
                    out.push(Intent::act("scene.compare-even"));
                }
                let tip = "Go on with the one that is heard, and let go of the other";
                if ui.button("Keep This One").on_hover_text(tip).clicked() {
                    out.push(Intent::act("scene.compare-end"));
                }
            }
        });
        ui.separator();
        Self::heading(ui, "Mixer Scenes");
        if self.doc.scenes.is_empty() {
            ui.label(
                RichText::new("None yet — a scene keeps every fader and effect as it is set")
                    .color(theme::text_dim()),
            );
        }
        for (index, scene) in self.doc.scenes.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .button("Recall")
                    .on_hover_text("Put the mixer back the way this scene has it")
                    .clicked()
                {
                    out.push(Intent::Command(vec![
                        RoutingCommand::RecallScene { index }.into()
                    ]));
                }
                if let Some(name) = name_field(ui, Named::Scene(index), &scene.name) {
                    out.push(Intent::Command(vec![RoutingCommand::RenameScene {
                        index,
                        name,
                    }
                    .into()]));
                }
                if ui.small_button("Delete").clicked() {
                    out.push(Intent::Command(vec![
                        RoutingCommand::DeleteScene { index }.into()
                    ]));
                }
            });
        }
        if ui
            .add_enabled(
                !self.doc.tracks.is_empty(),
                egui::Button::new("Save Scene…"),
            )
            .on_hover_text("Keep the mixer as it is now, by name")
            .clicked()
        {
            out.push(Intent::act("scene.save"));
        }
    }
}

/// A row's name: a label that becomes a field on double-click. Returns the new
/// name when Enter commits one that differs; Escape, or clicking away, puts
/// the field away unchanged.
fn name_field(ui: &mut Ui, what: Named, current: &str) -> Option<String> {
    // One for the window, not one per row: a second rename put away the first.
    let key = egui::Id::new("locations-naming");
    let naming = ui
        .data(|d| d.get_temp::<Naming>(key))
        .filter(|n| n.what == what);
    let Some(mut naming) = naming else {
        let label = ui
            .add(egui::Label::new(current).sense(egui::Sense::click()))
            .on_hover_text("Double-click to rename");
        if label.twice() {
            ui.data_mut(|d| {
                d.insert_temp(
                    key,
                    Naming {
                        what,
                        text: current.to_string(),
                        focused: false,
                    },
                )
            });
        }
        return None;
    };
    let field = egui::TextEdit::singleline(&mut naming.text)
        .desired_width(140.0)
        .show(ui);
    let resp = field.response;
    if !naming.focused {
        naming.focused = true;
        resp.request_focus();
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(naming.text.chars().count()),
        );
        let mut state = field.state;
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), resp.id);
    }
    if !resp.lost_focus() {
        ui.data_mut(|d| d.insert_temp(key, naming));
        return None;
    }
    ui.data_mut(|d| d.remove::<Naming>(key));
    let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let name = naming.text.trim().to_string();
    (entered && !name.is_empty() && name != current).then_some(name)
}
