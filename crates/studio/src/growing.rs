//! **A clip while it is being recorded**: red, as long as it is by now, with
//! the sound or the notes that have arrived in it.
//!
//! It is not in the document yet (see `Session::growing`), so it cannot be
//! selected, moved or cut, and it is drawn over whatever it will join as another
//! take. What is in it is drawn as it is in any other clip, so when the pass ends
//! only the colour changes.

use applause_model::clip::Clip;
use applause_model::ids::TrackId;
use applause_model::track::Track;
use applause_session::{Growing, Part};
use applause_time::TempoMap;
use egui::{pos2, Color32, Painter, Rect, Stroke};

use crate::arrange::{label, paint_notes, paint_wave};
use crate::theme;
use crate::view::View;

/// As narrow as one is drawn: it is there from the first moment.
const NARROWEST: f32 = 3.0;

/// What is being recorded, and what it takes to draw it.
#[derive(Clone, Copy)]
pub struct Recordings<'a> {
    pub all: &'a [Growing],
    pub tempo: &'a TempoMap,
    pub rate: u32,
}

impl Recordings<'_> {
    pub fn on(&self, track: &Track) -> bool {
        self.all.iter().any(|g| g.track == track.id)
    }

    /// Those of `track`, in its row `body`.
    pub fn paint(&self, p: &Painter, canvas: Rect, body: Rect, track: &Track, view: &View) {
        for g in self.all.iter().filter(|g| g.track == track.id) {
            let x0 = canvas.min.x + view.x_of(g.start());
            let x1 = canvas.min.x + view.x_of(g.start() + g.len());
            if x1 < canvas.min.x || x0 > canvas.max.x {
                continue;
            }
            let r = Rect::from_min_max(
                pos2(x0.max(canvas.min.x - 1.0), body.min.y),
                pos2(x1.min(canvas.max.x + 1.0).max(x0 + NARROWEST), body.max.y),
            );
            let hot = theme::arm_on();
            p.rect_filled(r, 2.0, fill());
            match &g.part {
                Part::Audio(clip, peaks) => paint_wave(
                    p,
                    r,
                    canvas,
                    clip,
                    0,
                    peaks,
                    self.tempo,
                    self.rate,
                    view,
                    wave(),
                ),
                Part::Midi(clip) if !clip.notes.is_empty() => paint_notes(p, r, canvas, clip, view),
                Part::Midi(_) => {}
            }
            p.rect_stroke(r, 2.0, Stroke::new(1.5, hot), egui::StrokeKind::Inside);
            label(p, r, &self.says(g), 0.0);
        }
    }

    /// "Recording 0:07".
    fn says(&self, g: &Growing) -> String {
        let at = |t| self.tempo.ticks_to_samples(t, self.rate);
        let seconds =
            at(g.start() + g.len()).saturating_sub(at(g.start())) / self.rate.max(1) as u64;
        format!("Recording {}:{:02}", seconds / 60, seconds % 60)
    }
}

/// The clips of notes being played into `track` right now, for its roll.
pub fn notes(all: &[Growing], track: TrackId) -> impl Iterator<Item = &Clip> {
    all.iter()
        .filter(move |g| g.track == track)
        .filter_map(|g| match &g.part {
            Part::Midi(clip) => Some(clip),
            Part::Audio(..) => None,
        })
}

/// Its body: opaque, for what is under it is another take.
fn fill() -> Color32 {
    theme::void().lerp_to_gamma(theme::arm_on(), 0.38)
}

fn wave() -> Color32 {
    theme::arm_on().lerp_to_gamma(Color32::WHITE, 0.6)
}

/// A header whose track is being recorded, in place of its usual colour.
pub fn header(usual: Color32) -> Color32 {
    usual.lerp_to_gamma(theme::arm_on(), 0.3)
}
