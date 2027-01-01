//! **The de-esser's face**: how sharp the voice was over the last few seconds, and what
//! was taken.
//!
//! The line across is where a sound begins to be too sharp, and is dragged up or down.
//! What goes over it is turned down by what hangs from the top.

use applause_session::effects::deesser::{DeEsser as D, DULL, FLOOR, MOST, READINGS};
use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels};
use super::signal::{Heard, Live};
use super::strip::{tag, Strip};
use super::{Head, GAP};
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 190.0;
/// How sharp the picture goes, either way, in dB of the high over the low.
const TOP: f32 = 24.0;
const BOTTOM: f32 = -48.0;
/// How far back it goes, in seconds.
const BACK: f32 = 4.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    _: &mut super::State,
    _: &Heard,
) {
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);
    plot::sink(&p, whole);
    picture(desk, ui, live, whole);
    plot::rim(&p, whole);
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Too sharp", |desk, ui| {
            desk.knob(ui, D::SPLIT, "from", Unit::Hz)
                .on_hover_text("What is over this is what an \"s\" is made of");
            desk.knob(ui, D::FROM, "sharper than", Unit::Db).on_hover_text(
                "How much more there may be over that frequency than under it. It does not \
                 go by how loud the voice is",
            );
        });
        desk.section(ui, "Turned down", |desk, ui| {
            desk.knob(ui, D::MOST, "at most", Unit::Span);
            desk.knob(ui, D::RELEASE, "lets go", Unit::Ms);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.pills(ui, D::TURNS, &["What is high", "All of it"]);
            });
        });
        desk.section(ui, "Hear", |desk, ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, D::LISTEN, "What is taken")
                    .on_hover_text("There should be an \"s\" in it here and there, and no words");
            });
        });
    });
}

/// What of a reading is drawn: how sharp, how loud, and how far it was turned down.
const SHARP: usize = 0;
const LOUD: usize = 1;
const TURNED: usize = 2;

fn picture(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live, whole: Rect) {
    let p = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let up = Levels { rect, top: TOP, bottom: BOTTOM };
    up.grid(&p, 12.0);
    up.names(&p, 12.0, true);
    let strip = Strip { rect, seconds: BACK, readings: READINGS };
    strip.times(&p);
    live.settles = strip.settles();
    let moments = strip.moments(&live.told, [DULL, FLOOR, 0.0], |m, row| {
        for (m, x) in m.iter_mut().zip(row) {
            *m = m.max(*x);
        }
    });
    let from = desk.value(D::FROM);
    let grey = theme::text_dim();
    // How loud, along the foot and quiet: which word it was.
    let tall = |db: f32| rect.height() * 0.34 * 10f32.powf(db.min(0.0) / 40.0);
    moments.fill(&p, grey.gamma_multiply(0.22), |m| {
        (rect.max.y - if m[LOUD] > FLOOR { tall(m[LOUD]) } else { 0.0 }, rect.max.y)
    });
    let sharp = moments.line(|m| up.y(m[SHARP].clamp(BOTTOM, TOP)));
    if !sharp.is_empty() {
        plot::line(&p, sharp, Stroke::new(1.4, grey));
    }
    let line = up.y(from);
    moments.fill(&p, desk.accent.gamma_multiply(0.45), |m| (up.y(m[SHARP].min(TOP)).min(line), line));
    // What is taken hangs from the top, all of the picture being the most there can be.
    let hangs = |m: &[f32; 3]| rect.min.y + m[TURNED] / MOST * rect.height();
    moments.fill(&p, desk.accent.gamma_multiply(0.30), |m| (rect.min.y, hangs(m)));
    let taken = moments.line(hangs);
    if !taken.is_empty() {
        plot::line(&p, taken, Stroke::new(1.6, desk.accent));
    }

    p.hline(rect.x_range(), line, Stroke::new(1.2, theme::text()));
    let at = pos2(rect.max.x - 10.0, line);
    let (resp, to) = desk.handle(ui, &p, "sharper than handle", at, desk.id(D::FROM).with("line"));
    if let Some(to) = to {
        desk.drag(ui, &resp, resp.id, &[(D::FROM, up.db(to.y).clamp(-30.0, 20.0))]);
    }
    if resp.twice() {
        desk.reset(ui, D::FROM);
    }
    tag(&p, pos2(rect.min.x + 6.0, line - 2.0), Align2::LEFT_BOTTOM, "too sharp", theme::text());
    small(&p, rect.min + vec2(6.0, 4.0), Align2::LEFT_TOP, "turned down", desk.accent);
}
