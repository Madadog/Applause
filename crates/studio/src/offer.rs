//! **A row of a right-click menu**, with the key that does the same beside it.
//!
//! The menu bar and the palette say a verb's key because they are drawn with
//! the keymap in hand. A menu that opens on a clip, a marker or a track is
//! drawn by a surface that knows nothing of keys, so the app says once a frame
//! what they are ([`set_keys`]) and a row looks its own up.

use std::sync::Arc;

use applause_edit::{Focus, Keymap};
use egui::{Context, Id, Ui, WidgetInfo, WidgetType};

fn id() -> Id {
    Id::new("offer-keys")
}

/// What the keys are. Once a frame, and kept only when they have changed.
pub fn set_keys(ctx: &Context, keymap: &Keymap, focus: Focus) {
    let had: Option<Arc<Keymap>> = ctx.data(|d| d.get_temp(id()));
    if had.is_none_or(|had| *had != *keymap) {
        ctx.data_mut(|d| d.insert_temp(id(), Arc::new(keymap.clone())));
    }
    ctx.data_mut(|d| d.insert_temp(id(), focus));
}

/// Verbs that cannot be done where things stand, and why where there is
/// something to say about it.
pub type Refused = std::collections::HashMap<&'static str, Option<&'static str>>;

/// What cannot be done. Once a frame, while a menu is open.
pub fn set_refused(ctx: &Context, refused: Refused) {
    ctx.data_mut(|d| d.insert_temp(id(), Arc::new(refused)));
}

/// The switches there are, and which way each is.
pub type Thrown = std::collections::HashMap<&'static str, bool>;

/// Which way the switches are. Once a frame, while a menu is open.
pub fn set_thrown(ctx: &Context, thrown: Thrown) {
    ctx.data_mut(|d| d.insert_temp(id(), Arc::new(thrown)));
}

/// A switch in a menu, ticked while it is on. Whether it was clicked, in which
/// case the verb is to be run and the menu is closed.
///
/// A setting is on the menu of the thing it is about as well as where all the
/// settings are: nobody looks for the ruler's under Transport.
pub fn tick(ui: &mut Ui, label: &str, verb: &str) -> bool {
    let clicked = ticked(ui, label, verb);
    if clicked {
        ui.close();
    }
    clicked
}

fn ticked(ui: &mut Ui, label: &str, verb: &str) -> bool {
    let thrown: Option<Arc<Thrown>> = ui.ctx().data(|d| d.get_temp(id()));
    let mut on = thrown.and_then(|t| t.get(verb).copied()).unwrap_or(false);
    let focus: Focus = ui.ctx().data(|d| d.get_temp(id())).unwrap_or_default();
    let resp = ui.checkbox(&mut on, label);
    let clicked = resp.clicked();
    if let Some(key) = key_in(ui.ctx(), verb, focus) {
        resp.on_hover_text(key);
    }
    clicked
}

/// What the timeline shows besides its tracks, to tick, a few at a time. What was
/// ticked.
pub fn shows(ui: &mut Ui) -> Vec<&'static str> {
    let all = crate::transport::SHOWS.iter();
    all.filter(|(verb, label)| ticked(ui, label, verb)).map(|(verb, _)| *verb).collect()
}

/// [`row`], greyed with the reason on it when the verb cannot be done to what
/// is selected. For a menu on something the right-click has selected.
pub fn row_on(ui: &mut Ui, label: &str, verb: &str) -> bool {
    let refused: Option<Arc<Refused>> = ui.ctx().data(|d| d.get_temp(id()));
    let why = refused.and_then(|r| r.get(verb).copied());
    let not = "Not possible with what is selected";
    offered(ui, why.is_none(), label, verb, why.flatten().unwrap_or(not))
}

/// A row that says `label` and stands for `verb`. Whether it was clicked, in
/// which case the menu is closed.
///
/// It is named by its label alone, for a screen reader and a script: the key
/// is another way to the same thing and not part of what it is called.
pub fn row(ui: &mut Ui, label: &str, verb: &str) -> bool {
    offered(ui, true, label, verb, "")
}

/// [`row`], greyed when it is not `ok`, with `why` said over it.
pub fn row_if(ui: &mut Ui, ok: bool, label: &str, verb: &str, why: &str) -> bool {
    offered(ui, ok, label, verb, why)
}

/// The key of a verb where `focus` has the keyboard, for what says a key without
/// being a row of a menu.
pub fn key_in(ctx: &Context, verb: &str, focus: Focus) -> Option<String> {
    let keys: Arc<Keymap> = ctx.data(|d| d.get_temp(id()))?;
    keys.chord_for_in(verb, focus).map(|chord| crate::keys::label(&chord))
}

fn offered(ui: &mut Ui, ok: bool, label: &str, verb: &str, why: &str) -> bool {
    let keys: Option<Arc<Keymap>> = ui.ctx().data(|d| d.get_temp(id()));
    let focus: Focus = ui.ctx().data(|d| d.get_temp(id())).unwrap_or_default();
    let chord = keys.and_then(|k| k.chord_for_in(verb, focus));
    let mut button = egui::Button::new(label);
    if let Some(chord) = chord {
        button = button.shortcut_text(crate::keys::label(&chord));
    }
    let resp = ui.add_enabled(ok, button).on_disabled_hover_text(why);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ok, label));
    let clicked = resp.clicked();
    if clicked {
        ui.close();
    }
    clicked
}
