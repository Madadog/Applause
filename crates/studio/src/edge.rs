//! **A drag that reaches the edge scrolls**: where to is wherever the hand is
//! going, which is as often as not off the screen.
//!
//! The strip along each side of a canvas pushes, harder the further into it
//! the pointer is, and harder again outside. A drag that *starts* in the strip
//! does not push until it is out of the canvas, or taking hold of a clip that
//! happens to be there would send it off at once.

use egui::{vec2, Pos2, Rect, Ui, Vec2};

/// How wide the strip is, in points.
const ZONE: f32 = 28.0;
/// Points a second at the canvas's very edge, and how many times that a
/// pointer far outside can ask for.
const SPEED: f32 = 500.0;
const MOST: f32 = 3.0;

/// How far to scroll this frame, in points along and down, for the drag that
/// is under way over `area`.
pub fn push(ui: &Ui, area: Rect) -> Vec2 {
    let (at, from, dt) = ui.input(|i| {
        let p = &i.pointer;
        (p.latest_pos(), p.press_origin(), i.stable_dt.min(0.05))
    });
    match at.zip(from) {
        Some((at, from)) => pull(area, from, at) * SPEED * dt,
        None => Vec2::ZERO,
    }
}

/// How hard, on each axis: 0 in the middle, 1 on the edge.
fn pull(area: Rect, from: Pos2, at: Pos2) -> Vec2 {
    let axis = |from: f32, at: f32, lo: f32, hi: f32| {
        let zone = ZONE.min((hi - lo) * 0.2).max(1.0);
        let deep = |v: f32| ((v - (hi - zone)).max(0.0) - ((lo + zone) - v).max(0.0)) / zone;
        let (was, is) = (deep(from), deep(at));
        match was * is > 0.0 && is.abs() <= 1.0 {
            true => 0.0,
            false => is.clamp(-MOST, MOST),
        }
    };
    let (lo, hi) = (area.min, area.max);
    vec2(
        axis(from.x, at.x, lo.x, hi.x),
        axis(from.y, at.y, lo.y, hi.y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn the_middle_is_still_and_the_edges_push() {
        let area = Rect::from_min_max(pos2(100.0, 100.0), pos2(1100.0, 600.0));
        let mid = pos2(500.0, 300.0);
        assert_eq!(pull(area, mid, pos2(600.0, 350.0)), Vec2::ZERO);
        assert_eq!(pull(area, mid, pos2(1100.0, 300.0)), vec2(1.0, 0.0));
        assert_eq!(pull(area, mid, pos2(100.0, 600.0)), vec2(-1.0, 1.0));
        assert_eq!(pull(area, mid, pos2(9000.0, 300.0)), vec2(MOST, 0.0));
    }

    #[test]
    fn a_drag_that_starts_at_the_edge_does_not_run_away() {
        let area = Rect::from_min_max(pos2(100.0, 100.0), pos2(1100.0, 600.0));
        let there = pos2(105.0, 300.0);
        assert_eq!(pull(area, there, pos2(102.0, 300.0)), Vec2::ZERO);
        // Taken out of the canvas it is meant, and so is the other side.
        assert!(pull(area, there, pos2(60.0, 300.0)).x < -1.0);
        assert!(pull(area, there, pos2(1095.0, 300.0)).x > 0.0);
    }
}
