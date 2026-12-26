//! **The convolution reverb's face**: what a click becomes in the place that is
//! picked.
//!
//! The picture on the left is that click dying away, time to the right and pitch
//! upwards, with how loud the middle of it is drawn over it: see [`pictures`]. The
//! one on the right is how long each pitch lasts. What is dragged in them is
//! what the knobs under them turn. The place is picked in the row on top, by
//! family, and a file of one's own is loaded there, or dropped on the pictures
//! out of the browser.

mod pictures;

use std::path::Path;
use std::sync::Arc;

use applause_model::clip::AudioSource;
use applause_session::effects::convolution::params::{param as p, ALL_OF_IT};
use applause_session::effects::convolution::spaces::{self, FAMILIES, OWN};
use applause_session::effects::convolution::{Desk as Works, Shown};
use applause_session::TakesState;
use egui::{vec2, Align, Layout, RichText, Sense, Ui};

use super::controls::{small, KNOB, NAME};
use super::desk::{Desk, Unit};
use super::plot;
use super::signal::{Heard, Live};
use super::{Head, GAP};
use crate::intent::Intent;
use crate::sidebar::{Dragged, FileKind};
use crate::theme;

pub const WIDTH: f32 = 764.0;
const HEIGHT: f32 = 190.0;
/// How much of that the picture on the right has.
const PITCHES: f32 = 250.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

#[derive(Default)]
pub struct State {
    /// The reverb's own desk, which has the response that is played.
    pub(super) works: Option<Arc<dyn TakesState>>,
    pictures: pictures::State,
}

impl State {
    fn works(&self) -> Option<&Works> {
        self.works.as_ref()?.any()?.downcast_ref()
    }
}

/// The file it has, if it has one: its name, whether it is played or not.
fn file_of(desk: &Desk<'_, '_>) -> Option<String> {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    };
    Some(match desk.instance.sounds.first()? {
        AudioSource::File(path) => name(path),
        _ => "a recording".into(),
    })
}

/// Which place it is, the one before, the one after, all of them in a list, and
/// a file instead.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, _: &mut super::State) {
    let file = file_of(desk);
    let at = desk.value(p::SPACE);
    let all: Vec<(u32, &str)> = (spaces::all().iter())
        .map(|s| (s.number, s.name))
        .chain([(OWN, file.as_deref().unwrap_or("A file…"))])
        .collect();
    let families: Vec<&str> = FAMILIES.iter().map(|f| f.1).collect();
    let listed: Vec<(&str, &str)> = all.iter().map(|(n, name)| (family(*n), *name)).collect();
    let now = all.iter().rposition(|s| s.0 as f32 <= at).unwrap_or(0);
    let count = all.len();
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let mut to = None;
        let id = desk.id_of("place before");
        if desk.press(ui, id, "<", "Last place", false).clicked() {
            to = Some((now + count - 1) % count);
        }
        let id = desk.id_of("place");
        let list = egui::ComboBox::from_id_salt(id)
            .selected_text(RichText::new(all[now].1).size(NAME + 0.5))
            .width(190.0)
            .height(520.0)
            .show_ui(ui, |ui| {
                to = super::families::pick(ui, 18, &families, &listed, Some(now)).or(to);
            });
        super::retro::named(&list.response, "Which place", all[now].1);
        if let Some(space) = spaces::at(at) {
            list.response.on_hover_text(space.about);
        }
        let id = desk.id_of("place after");
        if desk.press(ui, id, ">", "Next place", false).clicked() {
            to = Some((now + 1) % count);
        }
        let id = desk.id_of("load");
        let load = desk.press(ui, id, "Load…", "Load an impulse response", false);
        let load = load.on_hover_text(
            "A recording of a click somewhere, as a WAV: of one channel or two, or of four \
             for left to left, left to right, right to left and right to right",
        );
        // Somebody who picks their own file and has none is asked for it.
        let none = to == Some(count - 1) && file.is_none();
        if load.clicked() || none {
            desk.out.push(Intent::LoadSound(desk.instance.id, None));
        } else if let Some(to) = to {
            desk.set(&[(p::SPACE, all[to].0 as f32)]);
        }
    });
}

/// The heading a place is under.
fn family(number: u32) -> &'static str {
    let begins = FAMILIES.iter().rfind(|f| f.0 <= number);
    begins.map_or("", |f| f.1)
}

/// Whatever is dragged out of the browser over `resp`, if it can be played; and
/// what to do if it is let go of there.
fn dropped(desk: &mut Desk<'_, '_>, resp: &egui::Response) -> bool {
    let playable = |what: &Dragged| match what {
        Dragged::File { path, kind } => {
            let wav = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
            (*kind == FileKind::Audio && wav).then(|| path.clone())
        }
        _ => None,
    };
    let over = resp.dnd_hover_payload::<Dragged>();
    let Some(path) = over.and_then(|what| playable(&what)) else {
        return false;
    };
    if resp.dnd_release_payload::<Dragged>().is_some() {
        let load = Intent::LoadSound(desk.instance.id, Some(path));
        desk.out.push(load);
    }
    true
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.convolution;
    let shown: Option<Shown> = state.works().and_then(Works::shown);
    let shown = shown.filter(|s| s.seconds > 0.0);
    if state.works().is_some_and(|w| w.waiting() > 0) {
        // It comes from another thread, which nobody hears finish.
        let soon = std::time::Duration::from_millis(30);
        ui.ctx().request_repaint_after(soon);
    }
    let own = desk.value(p::SPACE) >= OWN as f32;
    let has_file = state.works().is_none_or(Works::has_file);

    let size = vec2(ui.available_width(), HEIGHT);
    let (whole, resp) = ui.allocate_exact_size(size, Sense::hover());
    let (mut left, mut right) = (whole, whole);
    right.min.x = (whole.max.x - PITCHES).max(whole.min.x);
    left.max.x = (right.min.x - GAP).max(whole.min.x);
    let state = &mut state.pictures;
    pictures::fading(desk, ui, live, state, shown.as_ref(), left);
    pictures::lasting(desk, ui, shown.as_ref(), right);

    let missing = match file_of(desk) {
        _ if !own => None,
        None => Some("No file yet: load one, or drag one here from the sidebar".to_string()),
        Some(name) if !has_file => Some(format!("{name} is missing: load it from where it is")),
        Some(_) => None,
    };
    let over = dropped(desk, &resp);
    let said = match over {
        true => Some("Let go to play this file".to_string()),
        false => missing,
    };
    if let Some(said) = said {
        let at = left.center();
        let font = egui::FontId::proportional(13.0);
        let p = ui.painter_at(left);
        let text = p.layout_no_wrap(said, font, theme::text());
        let back = egui::Rect::from_center_size(at, text.size() + vec2(20.0, 12.0));
        p.rect_filled(back, 5.0, theme::row_alt());
        p.galley(back.center() - text.size() * 0.5, text, theme::text());
    }
    if over {
        let edge = egui::Stroke::new(2.0, desk.accent);
        let p = ui.painter_at(whole);
        p.rect_stroke(whole, 4.0, edge, egui::StrokeKind::Inside);
    }

    ui.add_space(GAP);
    controls(desk, ui, own);
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui, own: bool) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Response", |desk, ui| {
            ui.vertical(|ui| {
                ui.add_space(8.0);
                desk.switch(ui, p::REVERSE, "Reverse");
                desk.dim = !own;
                desk.switch(ui, p::TRIM, "Trim start")
                    .on_hover_text("Leave out the silence a file of your own begins with");
                desk.dim = false;
            });
            desk.knob(ui, p::SIZE, "size", Unit::Times)
                .on_hover_text("The same place, larger or smaller: slower is longer, and lower");
            desk.knob(ui, p::START, "start", Unit::Ms)
                .on_hover_text("How much of the beginning is left out");
            desk.knob(ui, p::FADE_IN, "fade in", Unit::Ms);
            let info = desk.info(p::LENGTH);
            let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
            let say = |v: f32| match v >= ALL_OF_IT * 0.999 {
                true => "all of it".to_string(),
                false => Unit::Seconds.say(info, v),
            };
            desk.knob_saying(ui, rect, p::LENGTH, "length", Unit::Seconds, &say)
                .on_hover_text("Where it is cut off");
            desk.knob(ui, p::EARLY, "early, late", Unit::Percent)
                .on_hover_text("The first echoes against the tail: half way is all of both");
        });
        desk.section(ui, "Decay", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, p::DECAY, "decay", Unit::Times)
                .on_hover_text("How long it lasts, against how long it would");
            desk.knob(ui, p::LOW, "low", Unit::Times)
                .on_hover_text("How long the bottom lasts, against the rest");
            desk.knob(ui, p::LOW_AT, "under", Unit::Hz);
            desk.knob(ui, p::HIGH, "high", Unit::Times)
                .on_hover_text("How long the top lasts, against the rest");
            desk.knob(ui, p::HIGH_AT, "over", Unit::Hz);
        });
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Input", |desk, ui| {
            let synced = desk.is_on(p::SYNC);
            desk.dim = synced;
            desk.knob(ui, p::PRE_DELAY, "pre-delay", Unit::Ms)
                .on_hover_text("How long before it begins");
            desk.dim = !synced;
            desk.choice(ui, p::DIVISION, "note", 74.0);
            desk.dim = false;
            ui.vertical(|ui| {
                ui.add_space(8.0);
                desk.switch(ui, p::SYNC, "Sync")
                    .on_hover_text("Wait for as long as a note is, at the song's tempo");
                desk.pills(ui, p::FEED, &["Stereo", "Mono"]);
            });
        });
        desk.section(ui, "Output", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, p::LOW_CUT, "low cut", Unit::Hz);
            desk.knob(ui, p::HIGH_CUT, "high cut", Unit::Hz);
            desk.knob(ui, p::WIDTH, "width", Unit::Percent);
            desk.knob(ui, p::SWAY, "sway", Unit::Percent)
                .on_hover_text("How far the tail wanders, so that no pitch rings on");
            desk.knob(ui, p::DUCK, "duck", Unit::Span)
                .on_hover_text("How far it makes way for the sound it is made of");
            desk.knob(ui, p::MIX, "mix", Unit::Percent);
            desk.knob(ui, p::OUTPUT, "output", Unit::Db);
        });
    });
}

/// Say `text` in the corner of a picture.
fn corner(p: &egui::Painter, rect: egui::Rect, text: &str) {
    let at = egui::pos2(rect.max.x - 6.0, rect.min.y + 4.0);
    small(p, at, egui::Align2::RIGHT_TOP, text, theme::text_dim());
}

/// A well with nothing in it yet.
fn empty(ui: &Ui, whole: egui::Rect) {
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    plot::rim(&well, whole);
}
