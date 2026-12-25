//! **What the window costs**, a line a second on stderr (`--costs`).
//!
//! The harness's `time` step measures [`crate::App::frame`], which is about half
//! of a frame: turning shapes into triangles, handing them to the GPU and
//! presenting them is eframe's, and only a real window does any of it. How many
//! frames there are matters as much as how long one takes, and only the event
//! loop knows that. So it is counted there, around everything:
//!
//! ```text
//! costs: 181 turns, 60 frames, ui 1.21 ms, frame 2.84 ms, input to frame 3.1 ms (95% 5.2)
//! ```
//!
//! The times are medians, and of the clock rather than of the processor. *Input
//! to frame* runs from the first event a frame had not seen until that frame has
//! been handed over, which is the app's whole share of how late it feels.

use std::time::{Duration, Instant};

/// How often it says so.
const EVERY: Duration = Duration::from_secs(1);

/// A second's worth of counting.
pub struct Costs {
    since: Instant,
    turns: u32,
    ui: Vec<f32>,
    frame: Vec<f32>,
    late: Vec<f32>,
    /// The first event that no frame has seen.
    waiting: Option<Instant>,
}

impl Costs {
    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            turns: 0,
            ui: Vec::new(),
            frame: Vec::new(),
            late: Vec::new(),
            waiting: None,
        }
    }

    /// The loop has turned. Returns the line, when it is time for one; a
    /// second in which nothing was drawn and hardly anything happened says
    /// nothing, and is counted into the next.
    pub fn turn(&mut self, now: Instant) -> Option<String> {
        self.turns += 1;
        if now - self.since < EVERY {
            return None;
        }
        let seconds = (now - self.since).as_secs_f32();
        let rate = |n: usize| (n as f32 / seconds).round();
        let line = format!(
            "costs: {} turns, {} frames, ui {:.2} ms, frame {:.2} ms, \
             input to frame {:.1} ms (95% {:.1})",
            rate(self.turns as usize),
            rate(self.frame.len()),
            at(&mut self.ui, 0.5),
            at(&mut self.frame, 0.5),
            at(&mut self.late, 0.5),
            at(&mut self.late, 0.95),
        );
        let waiting = self.waiting;
        *self = Self::new(now);
        self.waiting = waiting;
        Some(line)
    }

    /// The person did something.
    pub fn input(&mut self, now: Instant) {
        self.waiting.get_or_insert(now);
    }

    /// A frame was drawn and handed over, `ui` of it in the app's own code.
    pub fn frame(&mut self, began: Instant, ui: Duration, now: Instant) {
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        self.ui.push(ms(ui));
        self.frame.push(ms(now - began));
        if let Some(first) = self.waiting.take() {
            self.late.push(ms(now - first));
        }
    }
}

/// The value `q` of the way up, or nought when there are none.
fn at(all: &mut [f32], q: f32) -> f32 {
    all.sort_by(f32::total_cmp);
    let last = all.len().saturating_sub(1) as f32;
    all.get((last * q).round() as usize).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_as_late_as_the_first_event_it_shows() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut costs = Costs::new(start);
        for ms in [10, 12, 14] {
            costs.input(at(ms));
            assert_eq!(costs.turn(at(ms)), None);
        }
        costs.frame(at(15), Duration::from_millis(1), at(18));
        // Nobody did anything before this one.
        costs.frame(at(30), Duration::from_millis(1), at(33));
        assert_eq!(costs.late, [8.0]);
        let line = costs.turn(at(1000)).expect("a second is up");
        assert_eq!(
            line,
            "costs: 4 turns, 2 frames, ui 1.00 ms, frame 3.00 ms, \
             input to frame 8.0 ms (95% 8.0)"
        );
        assert_eq!(costs.turn(at(1001)), None);
    }
}
