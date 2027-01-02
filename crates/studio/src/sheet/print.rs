//! The score on paper: the same page as on the screen, in lines of music that
//! fit a sheet of A4 or Letter, under a title.
//!
//! The pages are drawn into an egui context nobody sees, so that the letters
//! are measured as they are on the screen, and [`crate::pdf`] writes down what
//! was drawn. Lengths here are in the page's own unit, of which seven are a
//! staff space: the chords' and the names' letters have a size in those, and a
//! score for many players is the whole page made smaller.

use std::sync::Arc;

use applause_edit::harmony::Analysis;
use applause_edit::score::{Score, Want};
use applause_edit::{Focus, Selection};
use applause_model::document::Document;
use egui::{pos2, vec2, Color32, FontId, Painter, Rect};

use super::font::Pen;
use super::plan::{Frame, Plan};
use super::{paint, Page, Spot, State, OVER_H};
use crate::pdf::{Paper, Pdf};

/// A staff space.
const SP: f32 = 7.0;
/// Round the page, in points: about 15 mm.
const MARGIN: f32 = 42.0;
/// What the title takes, and the line over the pages after the first.
const TITLE_H: f32 = 64.0;
const HEAD_H: f32 = 26.0;
/// The widest a track's name may be before it is cut.
const NAME_W: f32 = 130.0;

/// How far apart a staff's lines are, in points, for so many staves. A part on
/// its own has the size orchestras ask for, and a big score about half of it.
fn size(staves: usize) -> f32 {
    match staves {
        0..=2 => 5.0,
        3..=5 => 4.2,
        6..=10 => 3.6,
        _ => 3.0,
    }
}

/// The tracks there is anything to write of, out of those asked for.
pub fn players(doc: &Document, want: Vec<Want>) -> Vec<Want> {
    let plays = |w: &Want| {
        let clips = doc.track(w.track).into_iter().flat_map(|t| &t.clips);
        clips.filter(|c| !c.muted).any(|c| c.notes.iter().any(|n| n.start < c.len))
    };
    want.into_iter().filter(plays).collect()
}

/// These tracks as a PDF. `part` is what stands over the left of the first
/// page: whose music this is, if it is one player's.
pub fn pdf(
    doc: &Document,
    heard: &Arc<Analysis>,
    state: &State,
    want: &[Want],
    title: &str,
    part: Option<&str>,
) -> Vec<u8> {
    let fonts = crate::theme::fonts();
    let ctx = egui::Context::default();
    ctx.set_fonts(fonts.clone());
    let mut file = Pdf::new(state.paper, &fonts);

    let mut score = Score::default();
    score.look(doc, (0, 0), heard, want, &[], state.look);
    let mut frame = Frame::new(&mut score, want, doc, OVER_H / SP);
    for g in &mut frame.groups {
        g.colour = None;
    }
    let mut plan = Plan::default();
    plan.on(&frame);
    if part.is_some() {
        let markers: Vec<i64> = doc.markers.iter().map(|m| m.at.0).collect();
        plan.gather(&mut score, &frame, &markers);
    }

    let paper = state.paper.size();
    let each = frame.height * SP;
    // One system has to fit a page, under the title too.
    let most = (paper.y - MARGIN * 2.0) / (each + TITLE_H + HEAD_H);
    let k = (size(frame.staves.len()) / SP).min(most);
    let (w, h, margin) = (paper.x / k, paper.y / k, MARGIN / k);

    let mut spot = Spot {
        canvas: Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)),
        sp: SP,
        paper: true,
        ..Spot::default()
    };
    let sel = Selection::default();
    let page = Page {
        doc,
        heard,
        sel: &sel,
        focus: Focus::Arrange,
        playhead: 0,
        playing: false,
        whole: true,
        pages: true,
        open: &[],
        gutter: Rect::NOTHING,
        ruler: Rect::NOTHING,
        chords: Rect::NOTHING,
        body: spot.canvas,
    };

    let mut names = 0.0;
    if frame.groups.len() > 1 {
        draw(&ctx, spot.canvas, |p| {
            for g in &frame.groups {
                let name = p.layout_no_wrap(g.name.clone(), FontId::proportional(12.5), INK);
                names = name.size().x.clamp(names, NAME_W) + 1.0;
            }
        });
    }
    // The staves begin after the names, or after the brace.
    let x = margin + if names > 0.0 { names + 14.0 } else { 10.0 };
    let room = ((w - x - margin) / SP).max(20.0);
    let lines = plan.lines(&mut score, &frame, room, 0).len();

    let pages = share(lines, each, h - margin * 2.0 - TITLE_H, h - margin * 2.0 - HEAD_H);
    spot.frame = frame;
    spot.score = score;
    let mut from = 0;
    for (i, (count, gap)) in pages.iter().enumerate() {
        let top = margin + if i == 0 { TITLE_H } else { HEAD_H };
        spot.lines = (0..*count)
            .map(|n| {
                let y = top + (each + gap) * n as f32;
                plan.line(&mut spot.score, &spot.frame, from + n, (x, y), SP)
            })
            .collect();
        from += count;
        let shapes = draw(&ctx, spot.canvas, |p| {
            let label = part.map_or(title.to_string(), |part| format!("{title}, {part}"));
            if i == 0 {
                let middle = pos2(w * 0.5, margin);
                p.text(middle, egui::Align2::CENTER_TOP, title, FontId::proportional(26.0), INK);
                if let Some(part) = part {
                    let left = pos2(margin, margin + 30.0);
                    p.text(left, egui::Align2::LEFT_TOP, part, FontId::proportional(15.0), INK);
                }
            } else {
                let small = FontId::proportional(11.0);
                let (left, right) = (pos2(margin, margin), pos2(w - margin, margin));
                p.text(left, egui::Align2::LEFT_TOP, label, small.clone(), INK);
                p.text(right, egui::Align2::RIGHT_TOP, i + 1, small, INK);
            }
            page.print(p, &spot, x - 14.0 - names);
        });
        file.page(shapes, k);
    }
    file.finish(&part.map_or(title.to_string(), |part| format!("{title}, {part}")))
}

const INK: Color32 = Color32::BLACK;

/// What is drawn on a page of this size, as shapes.
pub(crate) fn draw(ctx: &egui::Context, area: Rect, mut with: impl FnMut(&Painter)) -> Vec<egui::Shape> {
    let mut input = egui::RawInput {
        screen_rect: Some(area),
        ..egui::RawInput::default()
    };
    // Letters are measured to a fraction of a pixel, and a page has none.
    if let Some(v) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        v.native_pixels_per_point = Some(4.0);
    }
    ctx.begin_pass(input);
    with(&ctx.layer_painter(egui::LayerId::background()).with_clip_rect(area));
    let shapes = ctx.end_pass().shapes;
    shapes.into_iter().map(|s| s.shape).collect()
}

/// How many systems go on each page, and the room between them: a full page is
/// filled to the foot, and the last is spaced as the one before it.
fn share(lines: usize, each: f32, first: f32, rest: f32) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    let mut left = lines;
    // A little air, where there is room for it, if there is only one page.
    let mut before = each * 0.2;
    while left > 0 {
        let tall = if out.is_empty() { first } else { rest };
        let most = ((tall / each + 0.001).floor() as usize).max(1);
        let n = most.min(left);
        let over = (tall - each * n as f32).max(0.0) / (n.max(2) - 1) as f32;
        let gap = match left > n {
            // Never so far apart that they stop being one piece.
            true => over.min(each * 0.35),
            false => over.min(before),
        };
        out.push((n, gap));
        before = gap;
        left -= n;
    }
    out
}

impl Page<'_> {
    /// The lines of music of one page, and the names before them from `names`.
    fn print(&self, p: &Painter, spot: &Spot, names: f32) {
        let c = paint::inks();
        let mut pen = Pen::new(p.clone(), spot.sp);
        pen.paper = true;
        for line in &spot.lines {
            self.staves(&mut pen, spot, line, &c);
            self.bar_lines(&mut pen, spot, line, &c);
            self.music(&mut pen, spot, line, &c);
            self.words(&mut pen, spot, line, &c);
            self.signs(&mut pen, spot, line, &c);
            self.strings(&mut pen, spot, line, &c);
            self.heads(&mut pen, spot, line, &c, line.x);
            if spot.frame.groups.len() > 1 {
                let area = Rect::from_min_max(pos2(names, 0.0), pos2(line.x - 14.0, 1.0));
                self.names(&mut pen, spot, line, area);
            }
            self.landmarks(&mut pen, spot, line, line.y + 9.0, false);
            self.chords(&mut pen, spot, line, line.y + 25.0);
        }
    }
}

/// The settings' paper, for the strip over the sheet to choose.
pub(super) fn papers(ui: &mut egui::Ui, paper: &mut Paper) {
    for p in Paper::ALL {
        ui.radio_value(paper, p, p.name());
    }
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn systems_fill_their_pages_and_none_is_left_out() {
        let p = share(11, 100.0, 420.0, 560.0);
        assert_eq!(p.iter().map(|p| p.0).collect::<Vec<_>>(), [4, 5, 2]);
        assert!((p[1].1 - 15.0).abs() < 0.01, "down to the foot: {p:?}");
        assert_eq!(p[2].1, p[1].1, "the last as the one before");
        assert_eq!(share(2, 900.0, 800.0, 850.0).len(), 2, "one to a page at least");
    }
}
