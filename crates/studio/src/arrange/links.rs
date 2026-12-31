//! **Linked clips and repeats**, as the timeline shows them: a chain on every
//! clip whose notes are another's too, the others lit when one is selected, and
//! the row of copies being pulled out of a clip's end.

use std::collections::BTreeMap;

use egui::{pos2, vec2, Color32, Rect, Stroke};

use applause_edit::{ops, Selection};
use applause_model::clip::{AudioClip, Clip};
use applause_model::document::Document;
use applause_model::ids::{ClipId, LinkId};
use applause_time::MusicalTime;

use super::{body_rect, Arrange, Columns};
use crate::rows::{Row, Rows};
use crate::theme;
use crate::view::Ticks;

/// The links there are two or more clips of, and whether one of those is
/// selected.
#[derive(Clone, Default)]
pub struct Links(BTreeMap<LinkId, (usize, bool)>);

impl Links {
    pub(super) fn of(doc: &Document, sel: &Selection) -> Self {
        let mut all: BTreeMap<LinkId, (usize, bool)> = BTreeMap::new();
        for c in doc.tracks.iter().flat_map(|t| &t.clips) {
            if let Some(link) = c.link {
                let (n, on) = all.entry(link).or_default();
                *n += 1;
                *on |= sel.clips().contains(c.id);
            }
        }
        all.retain(|_, (n, _)| *n > 1);
        Self(all)
    }

    /// The chain at the foot of a linked clip, and a line round it while another
    /// of them is selected: what is about to be changed with that one.
    pub(super) fn paint(&self, p: &egui::Painter, r: Rect, c: &Clip) {
        let Some((_, on)) = c.link.and_then(|l| self.0.get(&l)) else {
            return;
        };
        if *on {
            let line = Stroke::new(1.0, theme::selected().gamma_multiply(0.75));
            p.rect_stroke(r.shrink(2.0), 1.0, line, egui::StrokeKind::Inside);
        }
        if r.width() < 22.0 || r.height() < 16.0 {
            return;
        }
        let ink = if *on { theme::selected() } else { theme::text() };
        chain(p, pos2(r.max.x - 11.0, r.max.y - 8.0), ink);
    }
}

/// Two links of a chain, on a dark plate.
fn chain(p: &egui::Painter, at: egui::Pos2, ink: Color32) {
    p.rect_filled(Rect::from_center_size(at, vec2(17.0, 9.0)), 2.0, theme::void().gamma_multiply(0.7));
    for by in [-3.0, 3.0] {
        let ring = Rect::from_center_size(at + vec2(by, 0.0), vec2(8.0, 5.0));
        p.rect_stroke(ring, 2.5, Stroke::new(1.2, ink), egui::StrokeKind::Inside);
    }
}

impl Arrange<'_> {
    /// What repeats when the end of `clip` is pulled with Ctrl to `to`: the
    /// selection if it is in it, and how far past its end that is.
    pub(super) fn repeated(&self, clip: ClipId, to: MusicalTime) -> (Vec<ops::clips::Ref>, MusicalTime) {
        let sel = match self.sel.clips().contains(clip) {
            true => ops::clips::of(self.doc, self.sel),
            false => ops::clips::find(self.doc, clip).into_iter().collect(),
        };
        let end = sel.iter().map(|r| r.end()).max().unwrap_or(to);
        (sel, to - end)
    }

    pub(super) fn paint_repeats(
        &self,
        p: &egui::Painter,
        columns: &Columns<'_>,
        vis: &Ticks,
        rows: &Rows,
        clip: ClipId,
        to: MusicalTime,
    ) {
        let (sel, by) = self.repeated(clip, to);
        let span = ops::clips::span(&sel);
        if by <= MusicalTime::ZERO || span <= MusicalTime::ZERO {
            return;
        }
        let canvas = columns.canvas;
        let times = ((by.0 + span.0 - 1) / span.0).min(ops::links::MOST);
        for r in &sel {
            let row = self.doc.tracks.iter().position(|t| t.id == r.track);
            let Some(band) = row.and_then(|i| rows.find(Row::Track(i))) else {
                continue;
            };
            let t = self.strip(band.row);
            let body = body_rect(canvas, band);
            for k in 1..=times {
                let start = r.start + span * k;
                let len = r.len.min(to - start);
                if len <= MusicalTime::ZERO || !self.view.spans(vis, start, len) {
                    continue;
                }
                match &r.kind {
                    ops::clips::Kind::Midi(c) => {
                        self.paint_midi(p, canvas, body, t, &Clip { start, len, ..c.clone() })
                    }
                    ops::clips::Kind::Audio(c) => {
                        let c = AudioClip { start, len, ..c.clone() };
                        self.paint_audio(p, columns, body, t, &c, None)
                    }
                }
            }
        }
    }
}
