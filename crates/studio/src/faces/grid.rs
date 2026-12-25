//! **A grid that is drawn on with the mouse**: so many steps, each at one of so
//! many levels. A wave, the shape of an LFO and a sequence are each one of
//! these, on whichever face has one.
//!
//! Press and the step under the pointer goes to where it is; drag and every
//! step passed over follows the line; with Shift the line is straight from
//! where the button went down.
//!
//! [`Grid::show`] draws it and says what the mouse made of it. It keeps nothing
//! and changes nothing: the caller turns the new steps into an intent, and
//! makes a stroke one thing to undo by passing the response to
//! [`intent::drag`](crate::intent::drag) with the same `id`.

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, Response, Sense, Stroke, Ui};

use super::well;
use crate::{a11y, theme};

/// Steps with a level each: whole numbers between two others, and the one that
/// the bars stand on.
pub struct Grid<'a> {
    pub name: &'a str,
    pub steps: &'a [i32],
    pub low: i32,
    pub high: i32,
    pub zero: i32,
    /// A line across at every this many levels, if there is room.
    pub lines: i32,
    /// The face's one colour: [`accent`](super::accent), or a desk's.
    pub accent: Color32,
    /// The step that is sounding now, if it is told.
    pub playing: Option<usize>,
}

impl Grid<'_> {
    /// Draw it in `rect`, and take what the mouse does to it. The new steps,
    /// on a frame that changes them.
    pub fn show(&self, ui: &Ui, rect: Rect, id: egui::Id) -> (Response, Option<Vec<i32>>) {
        let resp = ui.interact(rect, id, Sense::drag());
        a11y::button(&resp, self.name);
        let inner = rect.shrink2(vec2(2.0, 3.0));
        let n = self.steps.len().max(1);
        let levels = (self.high - self.low + 1) as f32;
        let wide = inner.width() / n as f32;
        let tall = inner.height() / levels;
        let cell = |at: egui::Pos2| {
            let k = ((at.x - inner.min.x) / wide).floor();
            let y = ((inner.max.y - at.y) / tall).floor();
            (
                k.clamp(0.0, n as f32 - 1.0) as usize,
                (y as i32 + self.low).clamp(self.low, self.high),
            )
        };

        let mut new = None;
        if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            let straight = ui.input(|i| i.modifiers.shift);
            let pressed = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
            let was: egui::Pos2 = match resp.drag_started() {
                true => at,
                false => ui.data(|d| d.get_temp(id)).unwrap_or(at),
            };
            let from = cell(if straight { pressed } else { was });
            let to = cell(at);
            ui.data_mut(|d| d.insert_temp(id, at));
            let mut steps = self.steps.to_vec();
            line(&mut steps, from, to);
            if steps != self.steps {
                new = Some(steps);
            }
        }

        let p = ui.painter_at(rect);
        let shown = new.as_deref().unwrap_or(self.steps);
        let y_of = |level: i32| inner.max.y - (level - self.low) as f32 * tall;
        // Every fourth step a little lighter, as a tracker has its rows.
        for k in (0..n).step_by(8) {
            let x = inner.min.x + k as f32 * wide;
            let four = Rect::from_min_size(pos2(x, inner.min.y), vec2(wide * 4.0, inner.height()));
            p.rect_filled(
                four.intersect(inner),
                0.0,
                theme::grid().gamma_multiply(0.35),
            );
        }
        if self.lines > 0 && self.lines as f32 * tall > 6.0 {
            let first = self.low + (self.zero - self.low).rem_euclid(self.lines);
            for level in (first..=self.high).step_by(self.lines as usize) {
                let y = y_of(level) - tall * 0.5;
                let stroke = Stroke::new(1.0, theme::grid());
                p.line_segment([pos2(inner.min.x, y), pos2(inner.max.x, y)], stroke);
            }
        }
        let hover = resp.hover_pos().map(cell);
        let gap = if wide > 5.0 { 1.0 } else { 0.0 };
        for (k, &v) in shown.iter().enumerate() {
            let x = inner.min.x + k as f32 * wide;
            let (a, b) = (v.min(self.zero), v.max(self.zero));
            let bar = Rect::from_min_max(
                pos2(x, y_of(b) - tall),
                pos2(x + (wide - gap).max(1.0), y_of(a)),
            );
            let lit = hover.is_some_and(|(h, _)| h == k);
            let colour = well().lerp_to_gamma(self.accent, if lit { 0.65 } else { 0.4 });
            p.rect_filled(bar, 0.0, colour);
            // The level itself: the bar is only to see it by.
            let top = match v >= self.zero {
                true => Rect::from_min_size(bar.min, vec2(bar.width(), tall.clamp(2.0, 4.0))),
                false => {
                    let h = tall.clamp(2.0, 4.0);
                    Rect::from_min_size(pos2(bar.min.x, bar.max.y - h), vec2(bar.width(), h))
                }
            };
            p.rect_filled(top, 0.0, self.accent);
        }
        if let Some(k) = self.playing.filter(|k| *k < n) {
            let x = inner.min.x + k as f32 * wide;
            let step = Rect::from_min_size(pos2(x, inner.min.y), vec2(wide, inner.height()));
            p.rect_filled(step, 0.0, theme::playhead().gamma_multiply(0.22));
            let top = Rect::from_min_size(step.min, vec2(wide, 2.0));
            p.rect_filled(top, 0.0, theme::playhead());
        }
        if let (Some((k, level)), false) = (hover, resp.dragged()) {
            let text = format!("{k}: {} > {level}", shown.get(k).copied().unwrap_or(0));
            note(&p, rect, &text);
        } else if resp.dragged() {
            if let Some((k, _)) = resp.interact_pointer_pos().map(cell) {
                note(&p, rect, &format!("{k}: {}", shown[k]));
            }
        }
        (resp.on_hover_cursor(CursorIcon::Crosshair), new)
    }
}

/// A word in the corner of a picture.
fn note(p: &egui::Painter, rect: Rect, text: &str) {
    let font = FontId::monospace(10.0);
    let galley = p.layout_no_wrap(text.into(), font, theme::text());
    let at = Align2::RIGHT_TOP.anchor_size(rect.right_top() + vec2(-5.0, 4.0), galley.size());
    p.rect_filled(at.expand(2.0), 2.0, well().gamma_multiply(0.8));
    p.galley(at.min, galley, theme::text());
}

/// Every step from one cell to another, along the line between them.
fn line(steps: &mut [i32], from: (usize, i32), to: (usize, i32)) {
    let (a, b) = if from.0 <= to.0 {
        (from, to)
    } else {
        (to, from)
    };
    let far = (b.0 - a.0).max(1) as f32;
    for k in a.0..=b.0.min(steps.len().saturating_sub(1)) {
        let t = (k - a.0) as f32 / far;
        steps[k] = (a.1 as f32 + (b.1 - a.1) as f32 * t).round() as i32;
    }
    // A press, or a stroke straight up: where the pointer is now.
    if let Some(s) = steps.get_mut(to.0) {
        *s = to.1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_leaves_no_step_out_whichever_way_it_goes() {
        let mut y = [0; 8];
        line(&mut y, (1, 0), (5, 8));
        assert_eq!(y, [0, 0, 2, 4, 6, 8, 0, 0]);
        line(&mut y, (6, 3), (2, 7));
        assert_eq!(y, [0, 0, 7, 6, 5, 4, 3, 0]);
        line(&mut y, (4, 5), (4, 1));
        assert_eq!(y[4], 1);
    }
}
