//! **The keys that choose how it is played**, which are on the keyboard every
//! instrument's window has: what each is for, which was pressed last, and which
//! notes there are to play above them.

use applause_session::strings::params::{param as p, Hands, Values};
use applause_session::strings::ways::{kinds, switches, WAYS};
use egui::{vec2, Align2, CornerRadius, FontId, Sense, Stroke, StrokeKind, Ui};

use super::picture::Moving;
use super::{accent, WIDTH};
use crate::clavier::{self, Legend, Means};
use crate::faces::controls::small;
use crate::faces::desk::Desk;
use crate::faces::ink;
use crate::{a11y, theme};

/// The lowest and the highest note there are on it.
fn range(v: &Values) -> (u8, u8) {
    match v.hands() {
        Hands::Neck => {
            let top = v.strings().played().iter().fold(0.0f32, |a, b| a.max(*b));
            (v.lowest(), (top + v.get(p::FRETS)).min(127.0) as u8)
        }
        _ => (v.get(p::LOWEST) as u8, v.get(p::HIGHEST) as u8),
    }
}

fn chosen(v: &Values, moving: &Moving) -> usize {
    moving.way.unwrap_or(v.get(p::WAY) as usize)
}

/// Tell the keyboard what its keys mean.
pub fn tell(desk: &Desk<'_, '_>, ui: &Ui, v: &Values, moving: &Moving) {
    let chosen = chosen(v, moving);
    let mut keys: Vec<Means> = switches(v)
        .map(|(key, n, way)| Means {
            key,
            word: way.word,
            says: way.says,
            on: n == chosen,
        })
        .collect();
    // The keys that are strokes of the hand that strums, if it is played so.
    if v.get(p::HAND) > 2.5 && super::strum::can(v) {
        let from = v.get(p::HAND_KEYS) as u8;
        let strokes = applause_session::strings::strum::KEYS.iter();
        keys.extend(strokes.filter(|k| from.checked_add(k.0).is_some_and(|k| k < 128)).map(
            |k| Means {
                key: from + k.0,
                word: k.2,
                says: k.3,
                on: false,
            },
        ));
    }
    let legend = Legend {
        keys,
        range: range(v),
        colour: accent(),
    };
    clavier::explain(ui.ctx(), desk.instance.id, legend);
}

/// Say in a line how it is played now.
pub fn show(ui: &mut Ui, v: &Values, moving: &Moving) {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH - 16.0, 13.0), Sense::hover());
    let painter = ui.painter_at(rect);
    if let Some(way) = WAYS.get(chosen(v, moving)) {
        let at = rect.left_center() + vec2(2.0, 0.0);
        let word = small(&painter, at, Align2::LEFT_CENTER, way.word, theme::text());
        let says = word.right_center() + vec2(8.0, 0.0);
        small(
            &painter,
            says,
            Align2::LEFT_CENTER,
            way.says,
            theme::text_dim(),
        );
    }
    let hint = match (v.get(p::SWITCHES) > 0.5, switches(v).next().is_none()) {
        (true, false) => "The coloured keys choose how it is played",
        (true, true) => {
            "There is no room under its lowest note for keys that choose how it is played"
        }
        _ => "",
    };
    let at = rect.right_center() - vec2(2.0, 0.0);
    small(&painter, at, Align2::RIGHT_CENTER, hint, theme::text_dim());
}

/// Every way there is of playing this instrument, side by side: the one that
/// is lit is how it is played when nothing else is said, and a press chooses
/// another. What a key or a note has asked for in the meantime has a ring
/// round it.
pub fn ways(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, moving: &Moving) {
    let (usual, now) = (v.get(p::WAY) as usize, chosen(v, moving));
    let kinds = kinds(v);
    let font = FontId::proportional(10.5);
    let colour = accent();
    let mut to = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        ui.set_max_width(WIDTH - 20.0);
        for (n, way) in WAYS.iter().enumerate() {
            if !way.kinds.meets(kinds) {
                continue;
            }
            let galley =
                (ui.painter()).layout_no_wrap(way.word.into(), font.clone(), theme::text());
            let size = vec2(galley.size().x + 10.0, 16.0);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let resp = ui.interact(rect, desk.id_of(("way", n)), Sense::click());
            let on = n == usual;
            a11y::toggle(&resp, format!("Played: {}", way.word), on);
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
            resp.on_hover_text(format!("{}: {}", way.word, way.says));
        }
    });
    if let Some(n) = to {
        desk.set(&[(p::WAY, n as f32)]);
    }
}
