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

/// A row that says `label` and stands for `verb`. Whether it was clicked, in
/// which case the menu is closed.
///
/// It is named by its label alone, for a screen reader and a script: the key
/// is another way to the same thing and not part of what it is called.
pub fn row(ui: &mut Ui, label: &str, verb: &str) -> bool {
    row_if(ui, true, label, verb)
}

/// [`row`], greyed when it is not `ok`.
pub fn row_if(ui: &mut Ui, ok: bool, label: &str, verb: &str) -> bool {
    let keys: Option<Arc<Keymap>> = ui.ctx().data(|d| d.get_temp(id()));
    let focus: Focus = ui.ctx().data(|d| d.get_temp(id())).unwrap_or_default();
    let chord = keys.and_then(|k| k.chord_for_in(verb, focus));
    let mut button = egui::Button::new(label);
    if let Some(chord) = chord {
        button = button.shortcut_text(crate::keys::label(&chord));
    }
    let resp = ui.add_enabled(ok, button);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ok, label));
    let clicked = resp.clicked();
    if clicked {
        ui.close();
    }
    clicked
}
