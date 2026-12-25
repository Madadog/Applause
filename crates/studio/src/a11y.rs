//! **Names for painted controls.**
//!
//! A control drawn with a painter and given a hit area with `ui.interact` is,
//! to the accessibility tree, a rectangle with no name: a screen reader cannot
//! announce it, and a test or a QA script (see [`crate::qa`]) cannot find it by
//! what it says. These give one its name, its kind and, for a switch or a
//! slider, its state.
//!
//! A name says whose control it is — "Mute Keys 1", not "M" — because a
//! window has a column of M buttons, and a name that does not tell them apart
//! names none of them.

use egui::{Response, WidgetInfo, WidgetType};

/// A push button.
pub fn button(resp: &Response, label: impl ToString) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label.to_string()));
}

/// A switch, with whether it is on.
pub fn toggle(resp: &Response, label: impl ToString, on: bool) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label.to_string()));
}

/// Something to type in, with what is in it.
pub fn text(resp: &Response, label: String, text: &str) {
    let enabled = resp.enabled();
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::TextEdit, enabled, label.clone());
        info.current_text_value = Some(text.into());
        info
    });
}

/// A slider, with its value.
pub fn slider(resp: &Response, label: impl ToString, value: f64) {
    let enabled = resp.enabled();
    resp.widget_info(|| WidgetInfo::slider(enabled, value, label.to_string()));
}
