//! **The sounds of a kit on tracks of their own**, as a menu says and does it: in an
//! instrument's window, and on a right-click on its track. What is done is the edit
//! layer's ([`applause_edit::ops::outs`]).

use egui::{RichText, Ui};

use applause_edit::action::{Edit, Value};
use applause_edit::ops::outs;
use applause_edit::Selection;
use applause_model::track::Track;
use applause_model::Document;

use crate::intent::Intent;

/// Whether there is anything to have apart in what plays this track.
pub fn any(t: &Track) -> bool {
    t.instrument.as_ref().is_some_and(|i| !outs::offered(i).is_empty())
}

/// The rows: everything it plays at once, and each by itself with a tick if it has a track.
pub fn rows(ui: &mut Ui, doc: &Document, t: &Track) -> Vec<Intent> {
    let mut out = Vec::new();
    let all = "track.sounds-apart";
    let left = outs::played(t).iter().any(|o| outs::on(doc, t.id, o.id).is_none());
    let why = match outs::played(t).is_empty() {
        true => "Nothing is played on it yet",
        false => "Each of them has one already",
    };
    if crate::offer::row_if(ui, left, "Each Sound It Plays", all, why) {
        out = on(t, Intent::act(all));
    }
    ui.separator();
    let offered = t.instrument.as_ref().map(outs::offered).unwrap_or_default();
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        for o in offered {
            let mut there = outs::on(doc, t.id, o.id).is_some();
            let tip = match there {
                true => "Take its track away, and hear it with the rest again",
                false => "Give it a track of its own",
            };
            if ui.checkbox(&mut there, &o.name).on_hover_text(tip).clicked() {
                out = on(t, Intent::act_with("track.sound-apart", Value::Text(o.name.as_str().into())));
                ui.close();
            }
        }
    });
    out
}

/// It is about this track, whatever is selected.
fn on(t: &Track, intent: Intent) -> Vec<Intent> {
    let mut sel = Selection::new();
    sel.select_track(t.id);
    vec![Intent::cursor(Edit::Selection(sel)), intent]
}

/// The same under a button, in the instrument's own window.
pub fn button(ui: &mut Ui, doc: &Document, t: &Track) -> Vec<Intent> {
    let n = doc.hearing(t.id).count();
    let says = match n {
        0 => "outputs".to_string(),
        n => format!("outputs: {n}"),
    };
    let menu = ui.menu_button(RichText::new(says).small(), |ui| rows(ui, doc, t));
    menu.response.on_hover_text("Give what it plays tracks of their own, for effects and a fader each");
    menu.inner.unwrap_or_default()
}

/// What a bus hears of an instrument elsewhere, in a few words.
pub fn heard(doc: &Document, t: &Track) -> Option<String> {
    let of = t.hears?;
    let from = doc.track(of.track)?;
    let all = from.instrument.as_ref().map(outs::offered).unwrap_or_default();
    Some(match all.into_iter().find(|o| o.id == of.out) {
        Some(o) => format!("{} of {}", o.name, from.name),
        // Another instrument than it was given by.
        None => format!("nothing of {}", from.name),
    })
}
