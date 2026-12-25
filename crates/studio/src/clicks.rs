//! **Telling two clicks from three.**
//!
//! egui takes a click for the third of three when it comes soon after the one
//! before it, in the same place, and not long after the one before *that*,
//! wherever that was. So a click on a tab and then a quick double-click on a
//! row under it are a triple click on the row, and
//! [`Response::double_clicked`] says no. Whoever works fast sees a double-click
//! that does nothing.
//!
//! [`Twice::twice`] is what this program asks instead, everywhere: it remembers
//! which double-click it has already said yes to, and a third click that none
//! came before is the second of two.

use egui::{Id, PointerButton, Pos2, Response};

pub trait Twice {
    /// Whether this was just double-clicked. Once for a real triple click, at
    /// its second.
    fn twice(&self) -> bool;
}

/// The last double-click on a widget: when and where.
#[derive(Clone, Copy)]
struct Last(f64, Pos2);

impl Twice for Response {
    fn twice(&self) -> bool {
        let third = self.triple_clicked_by(PointerButton::Primary);
        if !(third || self.double_clicked()) {
            return false;
        }
        let Some(at) = self.interact_pointer_pos() else {
            return !third;
        };
        let id = Id::new(("double-clicked", self.id));
        let o = self.ctx.options(|o| o.input_options);
        let (soon, near) = (2.0 * o.max_double_click_delay, o.max_click_dist);
        let now = self.ctx.input(|i| i.time);
        let last: Option<Last> = self.ctx.data(|d| d.get_temp(id));
        let part_of_it = |Last(when, pos): Last| {
            // Asked twice in one frame, the answer is the same.
            when < now && now - when < soon && pos.distance(at) < near
        };
        if third && last.is_some_and(part_of_it) {
            return false;
        }
        self.ctx.data_mut(|d| d.insert_temp(id, Last(now, at)));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Event, Modifiers, Rect, Sense};

    /// What two widgets say when there is a click at each of `clicks`, with its
    /// time.
    fn said(clicks: &[(f64, f32)]) -> [u32; 2] {
        let ctx = egui::Context::default();
        let mut said = [0, 0];
        let mut frame = |time: f64, events: Vec<Event>| {
            let input = egui::RawInput {
                time: Some(time),
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0))),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                for (n, said) in said.iter_mut().enumerate() {
                    let r = Rect::from_min_size(pos2(100.0 * n as f32, 0.0), vec2(100.0, 100.0));
                    let resp = ui.interact(r, Id::new(n), Sense::click());
                    // Whoever asks again hears the same.
                    let twice = resp.twice();
                    assert_eq!(twice, resp.twice());
                    *said += u32::from(twice);
                }
            });
        };
        frame(0.0, Vec::new());
        for &(time, x) in clicks {
            let pos = pos2(x, 50.0);
            frame(time, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                let click = Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                frame(time + if pressed { 0.01 } else { 0.05 }, vec![click]);
            }
        }
        said
    }

    #[test]
    fn a_click_somewhere_else_just_before_does_not_spoil_a_double_click() {
        assert_eq!(said(&[(1.0, 150.0), (1.15, 150.0)]), [0, 1]);
        // First the one, then quickly the other twice.
        assert_eq!(said(&[(1.0, 50.0), (1.2, 150.0), (1.35, 150.0)]), [0, 1]);
        // Two of them, one right after the other, on the same widget too.
        let both = [(1.0, 50.0), (1.1, 50.0), (1.25, 150.0), (1.35, 150.0)];
        assert_eq!(said(&both), [1, 1]);
        let one = [(1.0, 20.0), (1.1, 20.0), (1.25, 80.0), (1.35, 80.0)];
        assert_eq!(said(&one), [2, 0]);
    }

    #[test]
    fn three_clicks_are_one_double_click_and_two_slow_ones_are_none() {
        assert_eq!(said(&[(1.0, 50.0), (1.15, 50.0), (1.3, 50.0)]), [1, 0]);
        assert_eq!(said(&[(1.0, 50.0), (1.6, 50.0)]), [0, 0]);
        // Chosen, looked at, and then opened.
        assert_eq!(said(&[(1.0, 50.0), (1.4, 50.0), (1.55, 50.0)]), [1, 0]);
    }

    /// Nothing in the window asks egui itself.
    #[test]
    fn every_double_click_is_asked_about_here() {
        fn look(dir: &std::path::Path, found: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    look(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    if text.contains("double_clicked()") && !path.ends_with("clicks.rs") {
                        found.push(path.display().to_string());
                    }
                }
            }
        }
        let mut found = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        look(&src, &mut found);
        assert!(found.is_empty(), "use `clicks::Twice` in {found:?}");
    }
}
