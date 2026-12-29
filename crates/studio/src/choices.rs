//! **A choice with a price**: a list of names, each with a few quiet words beside
//! it on what it is like.
//!
//! Three takes of a name do not say which is the best for somebody; the words do.
//! Everywhere that one of these is chosen draws it here, so that it is the same list
//! wherever it is met: in the Preferences, on a clip, in an instrument's window.

use applause_edit::ops::stretch::keeps_pitch;
use applause_model::clip::{AudioClip, Care};
use egui::{vec2, Align2, Atom, AtomExt as _, Button, RichText, TextStyle, TextWrapMode, Ui};

use crate::theme;

/// The column the names are in, so that the words begin under one another.
const NAME_W: f32 = 58.0;

/// One of the list, which is the one that is chosen if it is `on`. Whether it was
/// clicked, in which case the menu it is in is closed.
pub fn row(ui: &mut Ui, on: bool, name: &str, line: &str) -> bool {
    let button = match line.is_empty() {
        true => Button::selectable(on, name),
        false => {
            let text = egui::WidgetText::from(name);
            let extend = Some(TextWrapMode::Extend);
            let size = text
                .into_galley(ui, extend, f32::INFINITY, TextStyle::Button)
                .size();
            let name = name.atom_size(vec2(size.x.max(NAME_W), size.y));
            // On the colour of what is chosen, dim letters are hard to read.
            let ink = if on { theme::text() } else { theme::text_dim() };
            let line = RichText::new(line).small().color(ink);
            let name = name.atom_align(Align2::LEFT_CENTER);
            Button::selectable(on, (name, Atom::from(line), Atom::grow()))
        }
    };
    let resp = ui.add(button.wrap_mode(TextWrapMode::Extend));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, name));
    if resp.clicked() {
        ui.close();
    }
    resp.clicked()
}

/// The ways of reading a recording between its samples, with the one that is `now`
/// marked. The one that was clicked.
pub fn cares(ui: &mut Ui, now: Option<Care>) -> Option<Care> {
    let mut chosen = None;
    for care in Care::LISTED {
        if row(ui, now == Some(care), care.name(), care.line()) {
            chosen = Some(care);
        }
    }
    chosen
}

/// What a right-click on an audio clip offers of it, where the project's others are
/// read as `project`: the verb for the one that was chosen. `keep` is whether one that
/// has never been stretched is to keep its pitch when it is.
pub fn of_clip(ui: &mut Ui, clip: &AudioClip, (project, keep): (Care, bool)) -> Option<&'static str> {
    let mut chosen = None;
    ui.menu_button("Resampling", |ui| {
        if row(
            ui,
            clip.resampling.is_none(),
            "As the project",
            project.name(),
        ) {
            chosen = Some("clip.resample-project");
        }
        ui.separator();
        if let Some(care) = cares(ui, clip.resampling) {
            chosen = Some(verb(care));
        }
        if !clip.is_resampled() {
            ui.separator();
            let why = match keeps_pitch(clip, keep) {
                true => "The same until its pitch is changed",
                false => "The same until its length or pitch is changed",
            };
            ui.label(RichText::new(why).small().color(theme::text_dim()));
        }
    });
    chosen
}

/// What gives a clip a way of its own.
fn verb(care: Care) -> &'static str {
    match care {
        Care::Vintage => "clip.resample-vintage",
        Care::LoFi => "clip.resample-lo-fi",
        Care::Dull => "clip.resample-dull",
        Care::Eco => "clip.resample-eco",
        Care::Good => "clip.resample-good",
        Care::Best => "clip.resample-best",
    }
}
