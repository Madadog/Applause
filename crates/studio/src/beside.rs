//! **What a drag has come to**, in words beside the pointer: the same plate for
//! a clip, a track and a strip.

use egui::{pos2, vec2, FontId, Rect, Ui};

use crate::theme;

/// What a drag has come to, on a plate beside the pointer.
pub fn show(ui: &Ui, canvas: Rect, at: egui::Pos2, words: &str) {
    let p = ui.painter_at(canvas);
    let g = p.layout_no_wrap(words.into(), FontId::proportional(11.0), theme::text());
    let size = g.size();
    let far = canvas.max - size - vec2(6.0, 4.0);
    let x = (at.x + 14.0).min(far.x).max(canvas.min.x + 6.0);
    // Over the pointer, or under it where there is no room.
    let y = match at.y - size.y - 12.0 {
        y if y > canvas.min.y + 4.0 => y,
        _ => at.y + 20.0,
    };
    let r = Rect::from_min_size(pos2(x, y.min(far.y)), size);
    p.rect_filled(r.expand2(vec2(5.0, 3.0)), 3.0, theme::void());
    p.galley(r.min, g, theme::text());
}
