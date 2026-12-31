//! **The plate on a plugin's window**: what every one of them has above its
//! controls, whatever the controls are.
//!
//! How loud it is, at the top right where a mixer's strip has its meter: what
//! comes out, and for an effect what goes in beside it, so that a gain or a
//! compressor can be matched by eye. Then the switches: bypass, and the presets
//! saved for this plugin.
//!
//! Each piece is a function of its own, because the strip over a plugin's own
//! editor ([`crate::native`]) is made of the same ones.

use egui::{vec2, Align, Align2, FontId, Layout, Sense, Ui};

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{Oversampling, PluginCommand, PluginInstance, PluginSlot};

use crate::gauges::Gauges;
use crate::intent::Intent;
use crate::meter::{self, Ballistics};
use crate::mixer::db_to_travel;
use crate::strip::Along;
use crate::theme;

/// The height of a lying meter: two bars and the space between them.
const METER_H: f32 = 9.0;
/// The widest one is drawn, and the narrowest that can be read.
const METER_W: (f32, f32) = (44.0, 110.0);
/// Room for a reading such as "-12.3".
const READING_W: f32 = 34.0;
/// Room for "out", and for "in".
const WORD_W: f32 = 18.0;
/// What is left for the name of the track beside them.
const PLACE_W: f32 = 74.0;

/// With this much left of its row, the oversampling is called by its name.
const OVERSAMPLE_FROM: f32 = 280.0;

/// What a window needs from the app besides its processor.
pub struct Trim<'a> {
    pub gauges: &'a mut Gauges,
    pub presets: Option<&'a crate::presets::Library>,
    /// The keyboard under it, if it is to have one.
    pub boards: Option<&'a mut crate::clavier::Boards>,
    /// The kit its track plays, if that is what it does.
    pub kit: Option<std::rc::Rc<applause_edit::drums::Kit>>,
}

/// How wide the meters of `processor` are drawn in `room`: each meter's bar.
fn bar_width(room: f32, meters: usize) -> f32 {
    let words = READING_W + meters as f32 * (WORD_W + 8.0);
    ((room - words) / meters.max(1) as f32).clamp(METER_W.0, METER_W.1)
}

/// The meters, in about `room`, laid from the right. A click puts the maximum back.
pub fn meters(ui: &mut Ui, gauges: &mut Gauges, processor: ProcessorId, room: f32) {
    let mut shown: Vec<Ballistics> = gauges.of(processor).to_vec();
    // What comes out, where there is not room for both.
    if shown.len() == 2 && room < READING_W + 2.0 * (METER_W.0 + WORD_W + 8.0) {
        shown.remove(0);
    }
    let Some(out) = shown.last() else {
        return;
    };
    let bar = bar_width(room, shown.len());
    let wide = READING_W + shown.len() as f32 * (bar + WORD_W + 8.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(wide, 18.0), Sense::click());
    let deaf = gauges.deaf(processor);
    crate::a11y::button(
        &resp,
        match (deaf, shown.len()) {
            (true, _) => "Level, not heard".into(),
            (false, 1) => format!("Level out {}", out.max_label()),
            (false, _) => format!("Level in {} out {}", shown[0].max_label(), out.max_label()),
        },
    );
    if resp.clicked() {
        gauges.reset(processor);
    }
    let resp = resp.on_hover_text(match (deaf, shown.len()) {
        (true, _) => "Too much is being listened to at once for this one to be heard",
        (false, 1) => "What this instrument puts out, before the rest of the chain. The number is the loudest it has been: click to start again",
        (false, _) => "What goes into this effect and what comes out. The number is the loudest it has put out: click to start again",
    });
    let p = ui.painter();
    let dim = theme::text_dim();
    let small = FontId::proportional(9.5);
    let mut x = rect.min.x;
    for (i, b) in shown.iter().enumerate() {
        let word = match i + 1 == shown.len() {
            true => "out",
            false => "in",
        };
        x += WORD_W;
        let at = egui::pos2(x - 3.0, rect.center().y);
        p.text(at, Align2::RIGHT_CENTER, word, small.clone(), dim);
        let bars = egui::Rect::from_min_size(
            egui::pos2(x, rect.center().y - METER_H / 2.0),
            vec2(bar, METER_H),
        );
        match deaf {
            true => {
                p.rect_filled(bars, 1.0, theme::void());
            }
            false => meter::draw_slim(p, bars, b, Along::Right, db_to_travel),
        }
        x += bar + 8.0;
    }
    let (reading, colour) = match (deaf, out.clipped()) {
        (true, _) => ("?".to_string(), dim),
        (false, true) => (out.max_label(), theme::meter_clip()),
        (false, false) => (out.max_label(), dim),
    };
    p.text(
        egui::pos2(rect.max.x, rect.center().y),
        Align2::RIGHT_CENTER,
        reading,
        FontId::monospace(10.0),
        colour,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// The first row: where this processor is, and how loud.
pub fn title(ui: &mut Ui, gauges: &mut Gauges, processor: ProcessorId, place: &str) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let room = ui.available_width() - PLACE_W;
            meters(ui, gauges, processor, room);
            self::place(ui, place);
        });
    });
}

/// Where a processor is, in what is left of a row. The same one to egui whether
/// or not its meters are there yet.
pub fn place(ui: &mut Ui, place: &str) {
    let left = egui::UiBuilder::new()
        .id(ui.unique_id().with("place"))
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(left, |ui| {
        let place = egui::RichText::new(place).small().color(theme::text_dim());
        ui.add(egui::Label::new(place).truncate());
    });
}

/// The switch that takes it out of the chain, lit while it is.
pub fn bypass(
    ui: &mut Ui,
    track: TrackId,
    slot: PluginSlot,
    instance: &PluginInstance,
) -> Option<Intent> {
    let clicked = ui.selectable_label(instance.bypass, "bypass").clicked();
    clicked.then(|| {
        Intent::Command(vec![PluginCommand::SetBypass {
            track,
            slot,
            bypass: !instance.bypass,
        }
        .into()])
    })
}

/// How it is oversampled, in a word or two: "4×", and "4× export" where that is
/// the only time it is.
pub fn oversampled(instance: &PluginInstance) -> Option<String> {
    let over = instance.oversampling;
    over.is_on().then(|| match over.only_exporting {
        true => format!("{}× export", over.times),
        false => format!("{}×", over.times),
    })
}

/// How many times faster it runs, to choose from, and when. For a menu.
pub fn oversampling_rows(
    ui: &mut Ui,
    track: TrackId,
    slot: PluginSlot,
    instance: &PluginInstance,
) -> Option<Intent> {
    let was = instance.oversampling;
    let mut now = was;
    for times in Oversampling::TIMES {
        let name = match times {
            1 => "Off".to_string(),
            2 => "2×: fewer false tones".into(),
            4 => "4×: fewer still".into(),
            _ => format!("{times}×: the fewest"),
        };
        if ui.radio(was.times == times, name).clicked() {
            now.times = times;
        }
    }
    ui.separator();
    let only = egui::Checkbox::new(&mut now.only_exporting, "Only When Exporting");
    ui.add_enabled(was.is_on(), only)
        .on_hover_text("Costs nothing while you work, and playing a keyboard stays as quick as it was")
        .on_disabled_hover_text("For a plugin that is oversampled: choose how much first");
    (now != was).then(|| {
        ui.close();
        Intent::Command(vec![PluginCommand::SetOversampling {
            track,
            slot,
            times: now.times,
            only_exporting: now.only_exporting,
        }
        .into()])
    })
}

/// The button that has [`oversampling_rows`] behind it.
pub fn oversampling(
    ui: &mut Ui,
    track: TrackId,
    slot: PluginSlot,
    instance: &PluginInstance,
) -> Option<Intent> {
    let set = oversampled(instance);
    let ink = match set {
        Some(_) => theme::text(),
        None => theme::text_dim(),
    };
    // A small plugin's window has a column of sliders and no more.
    let said = match (ui.available_width() > OVERSAMPLE_FROM, set) {
        (true, set) => format!("oversample: {}", set.as_deref().unwrap_or("off")),
        (false, set) => set.unwrap_or_else(|| "1×".into()),
    };
    let said = egui::RichText::new(said).small().color(ink);
    let shown = ui.menu_button(said, |ui| oversampling_rows(ui, track, slot, instance));
    crate::a11y::button(&shown.response, "Oversampling".to_string());
    shown.response.on_hover_text(
        "Oversampling: run this plugin faster than the project, so that what it distorts\n\
         does not fold back as harsh false tones. It takes as many times the processor,\n\
         and makes the sound 1.6 ms late, which the other tracks wait for",
    );
    shown.inner.flatten()
}
