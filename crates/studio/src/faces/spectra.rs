//! **What goes in and what comes out**, as spectra: the sound under a curve.
//! What comes out is filled and what went in is a line over it, so what a
//! processor has added stands clear of the line and what it has taken away is
//! the gap under it.

use egui::{Pos2, Stroke};

use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use crate::theme;
use applause_session::spectrum;

/// How deep the picture is, in dB.
pub const DEPTH: f32 = 78.0;

/// The level at the top of the picture: over the loudest there is, and moved in
/// steps, so that it does not breathe with the music.
#[derive(Default)]
pub struct Top(Option<f32>);

impl Top {
    pub fn follow(&mut self, live: &Live) {
        let Some((mean, _)) = live.after.and_then(|p| live.spectrum(p)) else {
            return;
        };
        let lean = |c: usize| plot::LEAN * (Pitches::column_hz(c) / 1_000.0).log2();
        let each = mean.iter().enumerate();
        let loudest = each.fold(-120.0f32, |m, (c, x)| m.max(spectrum::db(*x) + lean(c)));
        if loudest <= -90.0 {
            return;
        }
        let want = ((loudest + 14.0) / 6.0).ceil() * 6.0;
        let top = self.0.get_or_insert(want);
        if loudest + 6.0 > *top || want < *top - 12.0 {
            *top = want;
        }
    }

    pub fn levels(&self, across: &Pitches) -> Levels {
        let top = self.0.unwrap_or(0.0);
        Levels {
            rect: across.rect,
            top,
            bottom: top - DEPTH,
        }
    }
}

/// Read the spectra of both sides, and whatever else was asked for.
pub fn listen(live: &mut Live, heard: &Heard, tau: f32) {
    live.settles = 4;
    let points: Vec<_> = live
        .before
        .into_iter()
        .chain(live.after)
        .chain(live.extra.iter().copied())
        .collect();
    live.spectra(heard, &points, tau);
}

/// Draw both, and say where the line of what comes out went.
pub fn draw(
    p: &egui::Painter,
    live: &Live,
    across: &Pitches,
    levels: &Levels,
) -> Option<Vec<Pos2>> {
    let grey = theme::text_dim();
    let after = live
        .after
        .and_then(|at| live.spectrum(at))
        .map(|(mean, _)| {
            let line = plot::spectrum(across, levels, mean, 0.0);
            plot::area(p, &line, across.rect.max.y, grey.gamma_multiply(0.26));
            plot::line(p, line.clone(), Stroke::new(1.0, grey.gamma_multiply(0.55)));
            line
        });
    if let Some((mean, _)) = live.before.and_then(|at| live.spectrum(at)) {
        let line = plot::spectrum(across, levels, mean, 0.0);
        plot::line(p, line, Stroke::new(1.0, grey));
    }
    after
}
