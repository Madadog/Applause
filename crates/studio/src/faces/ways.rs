//! **The ways of playing in a window**: said in a line, and side by side to
//! choose from. What the instrument's window tells the keyboard about its key
//! switches is its own.

use egui::{vec2, Align2, CornerRadius, FontId, Sense, Stroke, StrokeKind, Ui};

use super::controls::small;
use super::desk::Desk;
use super::ink;
use crate::{a11y, theme};

/// A way of playing: its number, the word for it, and what that means.
pub type Way = (usize, &'static str, &'static str);

/// Say in a line, `wide`, how it is played now, and whether there are keys that
/// choose: `on` if they are to be there, `any` if there was room.
pub fn said(ui: &mut Ui, wide: f32, now: Option<Way>, on: bool, any: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(wide, 13.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let dim = theme::text_dim();
    if let Some((_, word, says)) = now {
        let at = rect.left_center() + vec2(2.0, 0.0);
        let word = small(&painter, at, Align2::LEFT_CENTER, word, theme::text());
        let at = word.right_center() + vec2(8.0, 0.0);
        small(&painter, at, Align2::LEFT_CENTER, says, dim);
    }
    let hint = match (on, any) {
        (true, true) => "The coloured keys choose how it is played",
        (true, false) => {
            "There is no room under its lowest note for keys that choose how it is played"
        }
        _ => "",
    };
    let at = rect.right_center() - vec2(2.0, 0.0);
    small(&painter, at, Align2::RIGHT_CENTER, hint, dim);
}

/// Every way there is of playing this instrument, side by side: the one that
/// is lit is how it is played when nothing else is said, and a press chooses
/// another for `param`. What a key or a note has asked for in the meantime has
/// a ring round it.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    wide: f32,
    param: u32,
    all: impl Iterator<Item = Way>,
    now: usize,
) {
    let usual = desk.value(param) as usize;
    let font = FontId::proportional(10.5);
    let colour = desk.accent;
    let mut to = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        ui.set_max_width(wide);
        for (n, word, says) in all {
            let galley = (ui.painter()).layout_no_wrap(word.into(), font.clone(), theme::text());
            let size = vec2(galley.size().x + 10.0, 16.0);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let resp = ui.interact(rect, desk.id_of(("way", n)), Sense::click());
            let on = n == usual;
            a11y::toggle(&resp, format!("Played: {word}"), on);
            let fill = match (on, resp.hovered()) {
                (true, _) => colour,
                (_, true) => theme::row_focus(),
                _ => theme::slot(),
            };
            let ring = match n == now && !on {
                true => Stroke::new(1.5, colour),
                false => Stroke::new(1.0, theme::grid_bar().gamma_multiply(0.6)),
            };
            let p = ui.painter();
            p.rect(rect, CornerRadius::same(3), fill, ring, StrokeKind::Inside);
            let text = if on { ink(colour) } else { theme::text() };
            p.galley_with_override_text_color(rect.center() - galley.size() * 0.5, galley, text);
            if resp.clicked() {
                to = Some(n);
            }
            resp.on_hover_text(format!("{word}: {says}"));
        }
    });
    if let Some(n) = to {
        desk.set(&[(param, n as f32)]);
    }
}
