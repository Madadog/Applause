//! **Plugins in processes of their own, where they are seen**: what is wrong with
//! one, the way to start it again, and the switch that puts it there.
//!
//! The switch is offered where it is wanted: in the menu of a plugin's slot, and
//! in the window of one whose own editor was too dangerous to open in here. For
//! every plugin at once it is in the Preferences ([`crate::prefs_ui`]).
//!
//! A slot that is not playing is drawn red whatever the reason, since the first
//! thing to know is that it is silent. The reason is in the hover text, in the
//! slot's menu above the button that starts it again, in its window, and once, as
//! it happens, on the status line.

use egui::Ui;

use applause_edit::action::{Edit, Value};
use applause_edit::Selection;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginInstance, PluginRef, PluginSlot};
use applause_session::apart::{hosted, Apart, Trouble};
use applause_session::{Offers, Session};

use crate::intent::Intent;
use crate::theme;

const RUN: &str = "Run in a process of its own";

/// What a surface that draws slots has to know about them, read once a frame.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    troubles: Vec<Trouble>,
    every: bool,
    chosen: Vec<PluginRef>,
    /// The outputs instruments from elsewhere have besides their first.
    pub offers: Offers,
    /// The song's tracks by name: what an effect could listen to.
    pub tracks: Vec<(applause_model::ids::TrackId, String)>,
}

impl Marks {
    pub fn of(session: &Session) -> Self {
        Self {
            troubles: session.troubles(),
            every: session.apart().every(),
            chosen: session.apart().chosen().to_vec(),
            offers: session.offers().clone(),
            tracks: session.document().tracks.iter().map(|t| (t.id, t.name.clone())).collect(),
        }
    }

    /// What is wrong with `processor`, if anything is.
    pub fn trouble(&self, processor: ProcessorId) -> Option<&Trouble> {
        self.troubles.iter().find(|t| t.processor == processor)
    }

    /// Those whose process has ended.
    pub fn ended(&self) -> impl Iterator<Item = &Trouble> {
        self.troubles.iter().filter(|t| t.ended)
    }
}

/// What is wrong, after the plugin's name.
pub fn said(t: &Trouble) -> String {
    match t.ended {
        true => format!("stopped: {}", t.why),
        false => format!("could not be loaded: {}", t.why),
    }
}

fn act(id: &str, slot: PluginSlot) -> Intent {
    Intent::act_with(id, Value::Text(slot.to_string()))
}

/// The top of a slot's menu: what is wrong with it, and Restart. Nothing for one
/// that plays.
pub fn trouble_rows(
    ui: &mut Ui,
    marks: &Marks,
    i: &PluginInstance,
    slot: PluginSlot,
) -> Vec<Intent> {
    let Some(t) = marks.trouble(i.id) else {
        return Vec::new();
    };
    let why = format!("{} {}", crate::rack::name(i), said(t));
    ui.set_max_width(260.0);
    // A menu stretches its rows, and a paragraph does not bear it.
    ui.vertical(|ui| ui.colored_label(theme::meter_clip(), why));
    let mut out = Vec::new();
    if t.restart && restart(ui) {
        out.push(act("plugin.restart", slot));
        ui.close();
    }
    ui.separator();
    out
}

/// The button, and whether it was pressed.
fn restart(ui: &mut Ui) -> bool {
    let button = ui.button("Restart");
    let button = button.on_hover_text(
        "Start its process again, for every copy of it, with the knobs as they are \
         here and the rest as it was last known to be",
    );
    button.clicked()
}

/// The switch, in a slot's menu. Nothing for one of Applause's own.
pub fn switch_row(ui: &mut Ui, marks: &Marks, i: &PluginInstance, slot: PluginSlot) -> Vec<Intent> {
    if !hosted(&i.plugin) {
        return Vec::new();
    }
    let chosen = marks.chosen.contains(&i.plugin);
    let mut on = marks.every || chosen;
    let switch = ui.add_enabled(!marks.every, egui::Checkbox::new(&mut on, RUN));
    let switch = switch.on_hover_text(
        "If it crashes or hangs, the project plays on and its slot has a Restart. \
         For every copy of this plugin, on this machine. It takes a little more of \
         the processor, and some memory",
    );
    let switch =
        switch.on_disabled_hover_text("Every plugin does: that is chosen in the Preferences");
    if !switch.clicked() {
        return Vec::new();
    }
    ui.close();
    vec![act("plugin.run-apart", slot)]
}

/// The same two things in a plugin's window, over its knobs. `refused` is why its
/// own editor was not opened. Returns whether there is a plugin to show knobs of.
pub fn notice(
    ui: &mut Ui,
    marks: &Marks,
    refused: Option<&str>,
    (track, slot, i): (TrackId, PluginSlot, &PluginInstance),
    out: &mut Vec<Intent>,
) -> bool {
    // The verbs name a slot of the selected track.
    let mut ask = |id: &str| {
        let mut sel = Selection::default();
        sel.select_track(track);
        out.push(Intent::cursor(Edit::Selection(sel)));
        out.push(act(id, slot));
    };
    if let Some(t) = marks.trouble(i.id) {
        ui.horizontal_wrapped(|ui| {
            if t.restart && restart(ui) {
                ask("plugin.restart");
            }
            let mut why = said(t);
            why[..1].make_ascii_uppercase();
            ui.colored_label(theme::meter_clip(), why);
        });
        return t.ended;
    }
    if refused.is_some() && hosted(&i.plugin) {
        ui.horizontal_wrapped(|ui| {
            let run = ui.button(RUN).on_hover_text(
                "Then its own editor can be opened: if that crashes, the project plays \
                 on. For every copy of this plugin, on this machine",
            );
            if run.clicked() {
                ask("plugin.run-apart");
            }
            let why = "Its own editor crashed or hung when it was tried out";
            ui.label(egui::RichText::new(why).color(theme::text_dim()));
        });
    }
    true
}

/// What the Preferences decided about it.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// Every plugin, or only those chosen.
    Every(bool),
    /// Not this one any more.
    Drop(PluginRef),
}

/// The choice in the Preferences, and the plugins chosen so far.
pub fn preference(ui: &mut Ui, apart: &Apart) -> Option<Choice> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.label("Run in processes of their own").on_hover_text(
            "A plugin in a process of its own cannot take the project with it when it \
                 crashes or hangs. Every copy of a plugin shares one. It is not a guard \
                 against a plugin that means harm",
        );
        for (every, text) in [(false, "Only the plugins I choose"), (true, "Every plugin")] {
            let choice = ui.radio(apart.every() == every, text);
            if choice.clicked() && apart.every() != every {
                out = Some(Choice::Every(every));
            }
        }
    });
    if apart.every() {
        return out;
    }
    if apart.chosen().is_empty() {
        let how = "None yet. Right-click a plugin in the mixer to choose it";
        ui.label(egui::RichText::new(how).color(theme::text_dim()));
        return out;
    }
    ui.horizontal_wrapped(|ui| {
        for plugin in apart.chosen() {
            let name = crate::rack::plugin_name(plugin);
            let drop = ui.button(format!("{name}  ×"));
            if drop.on_hover_text("Run it in Applause again").clicked() {
                out = Some(Choice::Drop(plugin.clone()));
            }
        }
    });
    out
}
