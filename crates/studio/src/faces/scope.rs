//! **The last moment of what came out**, standing still if it can: a picture for
//! any instrument's window.
//!
//! It shows a few turns of the note, if the instrument says which note, and
//! begins each time where the wave looks most as it did the last time.

use egui::{pos2, Painter, Rect, Stroke};

use super::plot;
use super::signal::{Heard, Live};
use crate::theme;

/// How many places across the picture are remembered to compare with.
const LOOKS: usize = 64;

#[derive(Default)]
pub struct Scope {
    l: Vec<f32>,
    r: Vec<f32>,
    /// What was drawn last, thinned.
    last: Vec<f32>,
}

impl Scope {
    /// Draw it in `rect`: about three turns of a note at `hz`, or a hundredth of
    /// a second or so if that is not known.
    pub fn show(&mut self, p: &Painter, rect: Rect, live: &Live, heard: &Heard, hz: Option<f32>) {
        plot::sink(p, rect);
        p.hline(rect.x_range(), rect.center().y, plot::rule());
        if let Some(line) = self.line(rect, live, heard, hz) {
            plot::fine_line(p, line, Stroke::new(1.3, theme::text_dim()));
        }
        plot::rim(p, rect);
    }

    fn line(
        &mut self,
        rect: Rect,
        live: &Live,
        heard: &Heard,
        hz: Option<f32>,
    ) -> Option<Vec<egui::Pos2>> {
        let turn = 1.0 / hz.unwrap_or(180.0).clamp(30.0, 2_000.0);
        let seconds = (3.0 * turn).clamp(0.004, 0.04);
        let n = ((seconds * heard.rate()) as usize).max(2);
        // And as much again to look for the place in.
        let spare = ((turn * 1.05 * heard.rate()) as usize).max(1);
        let trail = live
            .after
            .and_then(|at| heard.get(at))
            .filter(|t| t.there())?;
        trail.window(trail.end(), n + spare, &mut self.l, &mut self.r);
        if self.l.len() < n + spare || self.r.len() < n + spare || rect.width() < 8.0 {
            return None;
        }
        let mono: Vec<f32> = self
            .l
            .iter()
            .zip(&self.r)
            .map(|(l, r)| 0.5 * (l + r))
            .collect();
        let most = mono.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        if most <= 1e-4 {
            self.last.clear();
            return None;
        }
        let look = |from: usize, k: usize| mono[from + k * (n - 1) / (LOOKS - 1)];
        let alike = |from: usize| -> f32 {
            let last = self.last.iter().enumerate();
            last.map(|(k, x)| x * look(from, k)).sum()
        };
        // Where it goes up through the middle, if there is nothing to go by.
        let rises = |k: &usize| mono[*k] <= 0.0 && mono[*k + 1] > 0.0;
        let from = match self.last.is_empty() {
            true => (0..spare).find(rises).unwrap_or(0),
            false => (0..spare)
                .max_by(|a, b| alike(*a).total_cmp(&alike(*b)))
                .unwrap_or(0),
        };
        self.last = (0..LOOKS).map(|k| look(from, k) / most).collect();
        // As tall as there is room for, so that a quiet note is seen too.
        let up = (rect.height() * 0.5 - 4.0) / most.max(0.05);
        let wide = rect.width() - 4.0;
        let line = (0..=(wide as usize * 2)).map(|k| {
            let x = k as f32 * 0.5;
            let at = from + ((x / wide * (n - 1) as f32) as usize).min(n - 1);
            pos2(rect.min.x + 2.0 + x, rect.center().y - mono[at] * up)
        });
        Some(line.collect())
    }
}
