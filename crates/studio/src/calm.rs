//! **Where the pointer can move and nothing comes of it.**
//!
//! egui draws a frame for every move of the mouse, because it cannot know what a
//! move will change until it has drawn one. Most change nothing: the pointer
//! crosses an empty row, or a panel between two buttons, and the same picture is
//! drawn again as often as the screen can show it. At 180 Hz that was most of
//! what Applause cost while somebody used it.
//!
//! So a frame says as it is drawn where the pointer is of no interest to it
//! ([`here`]), and the event loop asks before it passes a move on ([`same`]).
//! There are two halves to the answer:
//!
//! - **egui's widgets** light up, open and show tooltips by which of them are
//!   under the pointer. Their places are known from the last frame, so that half
//!   is looked up, for every widget, and nobody has to say anything.
//! - **What a surface works out for itself** from the pointer's position (the
//!   knife's line, the handle at the end of a clip) is known to nobody else. So a
//!   move is passed on unless the surface has said that it is calm.
//!
//! Silence therefore costs a frame and never a stale picture. The other way to be
//! wrong, calling calm a place that is not, is what `tests/calm.rs` looks for: it
//! moves the pointer about every surface and compares the pictures.
//!
//! Only with no button down, and only over the main window.

use egui::{Context, Id, Order, Pos2, Rect, Ui, ViewportId, WidgetRect, WidgetRects};

fn key() -> Id {
    Id::new("calm")
}

/// Forget what the last frame said. First thing in a frame.
pub fn begin(ctx: &Context) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Rect>>(key()).clear());
}

/// Within `rect` the surface draws the same wherever the pointer is, but for
/// the widgets egui knows of.
pub fn here(ui: &Ui, rect: Rect) {
    if ui.ctx().viewport_id() == ViewportId::ROOT && rect.is_positive() {
        ui.ctx()
            .data_mut(|d| d.get_temp_mut_or_default::<Vec<Rect>>(key()).push(rect));
    }
}

/// Whether the main window would look the same with the pointer at `to` as it
/// does with it where the last frame saw it.
pub fn same(ctx: &Context, to: Pos2) -> bool {
    let from = ctx.viewport_for(ViewportId::ROOT, |v| {
        let p = &v.input.pointer;
        p.hover_pos().filter(|_| !p.any_down())
    });
    let Some(from) = from else { return false };
    let calm = ctx.data(|d| {
        d.get_temp::<Vec<Rect>>(key())
            .is_some_and(|all| all.iter().any(|r| r.contains(from) && r.contains(to)))
    });
    // A window, a menu or a tooltip over the surface has said nothing.
    let bare = |p| (ctx.layer_id_at(p)).is_none_or(|l| l.order == Order::Background);
    if !calm || !bare(from) || !bare(to) {
        return false;
    }
    let reach = ctx.global_style().interaction.interact_radius;
    ctx.viewport_for(ViewportId::ROOT, |v| {
        let widgets = &v.prev_pass.widgets;
        let mut all = widgets.layers().flat_map(|(_, w)| w);
        let alike = |w: &WidgetRect| w.interact_rect.contains(from) == w.interact_rect.contains(to);
        let near = |p| near(widgets, p, reach);
        all.all(alike) && near(to).is_some_and(|it| near(from) == Some(it))
    })
}

/// Which widgets egui takes a pointer at `p` to mean without its being on them:
/// the closest within `reach` that can be pressed, dragged, or either. Not on top
/// of one that can be pressed, which is then what is meant.
///
/// That is `egui::hit_test`, which is its own business, as far as it matters to
/// whether two places are the same. `None` is a widget of a window close by, and
/// no telling.
fn near(widgets: &WidgetRects, p: Pos2, reach: f32) -> Option<[Option<Id>; 3]> {
    let mut closest = [(reach, None); 3];
    for (layer, all) in widgets.layers() {
        for w in all {
            let far = w.interact_rect.distance_to_pos(p);
            if far > reach || far.is_nan() || w.interact_rect.is_negative() {
                continue;
            }
            if layer.order != Order::Background {
                return None;
            }
            let click = w.enabled && w.sense.senses_click();
            let drag = w.enabled && w.sense.senses_drag();
            if far == 0.0 {
                match click {
                    true => return Some([None; 3]),
                    // Being on it has been compared.
                    false => continue,
                }
            }
            for (best, is) in closest.iter_mut().zip([click, drag, click || drag]) {
                // The last of two as close is the one on top.
                if is && far <= best.0 {
                    *best = (far, Some(w.id));
                }
            }
        }
    }
    Some(closest.map(|(_, id)| id))
}

/// The part of `rect` around `x` in which no line of `cuts` is crossed: what a
/// surface whose pointer only matters at certain places along the timeline has
/// to say. `None` on top of one.
pub fn between(rect: Rect, x: f32, cuts: impl IntoIterator<Item = f32>) -> Option<Rect> {
    /// Nothing is decided to the last bit of a float.
    const SLACK: f32 = 0.5;
    let (mut lo, mut hi) = (rect.min.x, rect.max.x);
    for cut in cuts {
        match cut <= x {
            true => lo = lo.max(cut + SLACK),
            false => hi = hi.min(cut - SLACK),
        }
    }
    (lo <= x && x <= hi).then(|| Rect::from_x_y_ranges(lo..=hi, rect.y_range()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn the_calm_around_a_point_ends_at_the_nearest_cuts() {
        let rect = Rect::from_min_max(pos2(0.0, 10.0), pos2(100.0, 20.0));
        let around = |x| between(rect, x, [70.0, 30.0, 40.0]).map(|r| (r.min.x, r.max.x));
        assert_eq!(around(50.0), Some((40.5, 69.5)));
        assert_eq!(around(10.0), Some((0.0, 29.5)));
        assert_eq!(around(90.0), Some((70.5, 100.0)));
        assert_eq!(around(40.2), None, "on one");
    }
}
