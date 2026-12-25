//! **The sidebar's own tabs, on one line at any width.**
//!
//! Their names, for as long as those fit: smaller if need be, down to what can
//! still be read. Below that a picture each, and the name of the one that is
//! open; the rest are named when pointed at, and to a screen reader always.

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, Ui};

use crate::sidebar::Tab;

/// The sizes of type to try, largest first.
const SIZES: [f32; 5] = [13.0, 12.5, 12.0, 11.5, 11.0];
/// The least room to leave on each side of a name.
const PAD: f32 = 2.0;
const HEIGHT: f32 = 20.0;
const GAP: f32 = 1.0;

/// Draw them, and say which was clicked.
pub fn strip(ui: &mut Ui, tabs: &[(Tab, &'static str)], open: Tab) -> Option<Tab> {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let wide = |size: f32, name: &str| {
        let font = FontId::proportional(size);
        ui.painter()
            .layout_no_wrap(name.to_string(), font, Color32::WHITE)
            .size()
            .x
    };
    let gaps = GAP * (tabs.len().saturating_sub(1)) as f32;
    let fits = SIZES.into_iter().find_map(|size| {
        let names: Vec<f32> = tabs.iter().map(|(_, n)| wide(size, n)).collect();
        let free = line.width() - gaps - names.iter().sum::<f32>();
        let pad = free / tabs.len() as f32;
        (pad >= PAD * 2.0).then_some((size, names, pad.min(10.0)))
    });
    let named = |tab| fits.is_some() || tab == open;
    let widths: Vec<f32> = match &fits {
        Some((_, names, pad)) => names.iter().map(|n| n + pad).collect(),
        None => {
            let own = |t: &(Tab, &str)| wide(11.0, t.1) + PAD * 2.0;
            let mine: f32 = tabs.iter().filter(|t| t.0 == open).map(own).sum();
            let rest = (line.width() - gaps - mine) / (tabs.len() - 1).max(1) as f32;
            (tabs.iter())
                .map(|t| {
                    if t.0 == open {
                        mine
                    } else {
                        rest.clamp(12.0, 26.0)
                    }
                })
                .collect()
        }
    };
    let size = fits.as_ref().map_or(11.0, |f| f.0);
    let mut clicked = None;
    let mut x = line.left();
    for ((tab, name), w) in tabs.iter().zip(widths) {
        let r = Rect::from_min_size(pos2(x, line.top()), vec2(w, HEIGHT));
        x += w + GAP;
        let resp = ui.interact(r, ui.id().with(("tab", name)), Sense::click());
        crate::a11y::toggle(&resp, name, *tab == open);
        let visuals = match *tab == open {
            true => ui.visuals().widgets.open,
            false => *ui.style().interact(&resp),
        };
        let fill = match (*tab == open, resp.hovered()) {
            (true, _) => ui.visuals().selection.bg_fill,
            (false, true) => visuals.weak_bg_fill,
            (false, false) => Color32::TRANSPARENT,
        };
        let ink = match *tab == open {
            true => ui.visuals().selection.stroke.color,
            false => visuals.text_color(),
        };
        let p = ui.painter();
        p.rect_filled(r, 3.0, fill);
        if named(*tab) {
            let font = FontId::proportional(size);
            p.text(r.center(), Align2::CENTER_CENTER, name, font, ink);
        } else {
            icon(
                p,
                Rect::from_center_size(r.center(), vec2(13.0, 11.0)),
                *tab,
                ink,
            );
        }
        if !named(*tab) {
            resp.clone().on_hover_text(*name);
        }
        if resp.clicked() {
            clicked = Some(*tab);
        }
    }
    clicked
}

/// What a tab is of, in a few lines.
fn icon(p: &Painter, r: Rect, tab: Tab, ink: Color32) {
    let line = Stroke::new(1.2, ink);
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let bar = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_filled(Rect::from_min_max(at(x, y), at(x + w, y + h)), 0.5, ink);
    };
    match tab {
        // An arrangement.
        Tab::Projects => {
            bar(0.0, 0.05, 0.6, 0.2);
            bar(0.3, 0.4, 0.7, 0.2);
            bar(0.1, 0.75, 0.5, 0.2);
        }
        // A waveform.
        Tab::Samples => {
            for (i, h) in [0.25f32, 0.7, 1.0, 0.5, 0.8, 0.3].into_iter().enumerate() {
                let x = 0.08 + i as f32 * 0.168;
                p.line_segment([at(x, 0.5 - h / 2.0), at(x, 0.5 + h / 2.0)], line);
            }
        }
        // A roll.
        Tab::Midi => {
            bar(0.0, 0.7, 0.35, 0.2);
            bar(0.33, 0.4, 0.3, 0.2);
            bar(0.62, 0.1, 0.38, 0.2);
        }
        // Round and round.
        Tab::Loops => {
            let c = r.center();
            let radius = r.height() * 0.46;
            let on = |a: f32| c + radius * vec2(a.cos(), a.sin());
            let arc = (0..=14).map(|i| on(-0.9 + i as f32 * 5.2 / 14.0)).collect();
            p.add(egui::Shape::line(arc, line));
            let tip = on(-0.9);
            p.line_segment([tip, tip + vec2(-4.0, -0.4)], line);
            p.line_segment([tip, tip + vec2(0.6, -3.8)], line);
        }
        Tab::Files => crate::gallery::draw_folder(p, r, ink),
        // A plug.
        Tab::Plugins => {
            bar(0.25, 0.35, 0.5, 0.35);
            for x in [0.36, 0.64] {
                p.line_segment([at(x, 0.0), at(x, 0.35)], line);
            }
            p.line_segment([at(0.5, 0.7), at(0.5, 1.0)], line);
        }
    }
}
