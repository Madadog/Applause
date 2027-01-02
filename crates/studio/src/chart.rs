//! **The chord sheet in a window, and on paper.** What is on it is
//! [`applause_edit::chart`]; here it is laid out on pages of A4 or Letter, and the
//! same page is painted in the window and into the PDF.
//!
//! Lengths are in points, as the paper's are.

use std::sync::Arc;

use applause_edit::chart::{self, Bar, Chart, Part, Writing};
use applause_edit::harmony::Analysis;
use applause_model::document::Document;
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, Ui};

use crate::notepad;
use crate::pdf::{Paper, Pdf};

const MARGIN: f32 = 48.0;
/// The bars of a row, and how high it is.
const ROW: usize = 4;
const ROW_H: f32 = 27.0;
const CHORD: f32 = 15.0;
const WORDS: f32 = 11.5;
const INK: Color32 = Color32::BLACK;
const PALE: Color32 = Color32::from_gray(0x60);

/// A piece of the page that is not broken.
enum Piece {
    /// The name of a part, and what is to be known of it.
    Head(String, String),
    /// Bars, and whether they are the first and the last of what is repeated, and
    /// how often.
    Row(Vec<Bar>, bool, bool, u32),
    Words(Arc<egui::Galley>),
    /// Room, which is not wanted at the top of a page.
    Gap(f32),
}

impl Piece {
    fn height(&self) -> f32 {
        match self {
            Piece::Head(..) => 21.0,
            Piece::Row(bars, ..) => ROW_H + 4.0 + over(bars),
            Piece::Words(g) => g.size().y,
            Piece::Gap(h) => *h,
        }
    }
}

/// The pages: what is on each, and how far down.
struct Laid {
    title: String,
    about: String,
    pages: Vec<Vec<(f32, Piece)>>,
}

fn lay(p: &Painter, chart: &Chart, title: &str, paper: Paper) -> Laid {
    let size = paper.size();
    let (foot, wide) = (size.y - MARGIN, size.x - MARGIN * 2.0);
    let mut pages = vec![Vec::new()];
    let mut y = MARGIN + 56.0;
    for part in &chart.parts {
        let pieces = pieces(p, part, wide);
        let heights: Vec<f32> = pieces.iter().map(Piece::height).collect();
        for (i, piece) in pieces.into_iter().enumerate() {
            let high = heights[i];
            // A name is not left at the foot of a page without its bars.
            let next = match piece {
                Piece::Head(..) => heights.get(i + 1).copied().unwrap_or(0.0),
                _ => 0.0,
            };
            if y + high + next > foot && !matches!(piece, Piece::Gap(_)) {
                pages.push(Vec::new());
                y = MARGIN + 22.0;
            }
            match (piece, pages.last_mut()) {
                (Piece::Gap(_), Some(page)) if page.is_empty() => continue,
                (Piece::Gap(_), _) | (_, None) => {}
                (piece, Some(page)) => page.push((y, piece)),
            }
            y += high;
        }
    }
    Laid { title: title.into(), about: chart.about.clone(), pages }
}

/// What a row has over it for the keys that begin in it.
fn over(bars: &[Bar]) -> f32 {
    if bars.iter().any(|b| b.key.is_some()) { 10.0 } else { 0.0 }
}

fn pieces(p: &Painter, part: &Part, wide: f32) -> Vec<Piece> {
    let bars = match part.long {
        1 => "1 bar".to_string(),
        n => format!("{n} bars"),
    };
    let mut out = vec![Piece::Head(part.name.clone(), format!("{bars}, from bar {}", part.from))];
    let rows = part.bars.chunks(ROW);
    let last = rows.len().saturating_sub(1);
    for (i, row) in rows.enumerate() {
        out.push(Piece::Row(row.to_vec(), i == 0, i == last, part.times));
    }
    if !part.words.is_empty() {
        out.push(Piece::Gap(3.0));
        for line in &part.words {
            let said = if line.is_empty() { " " } else { line };
            let font = FontId::proportional(WORDS);
            out.push(Piece::Words(p.layout(said.into(), font, INK, wide)));
        }
    }
    out.push(Piece::Gap(14.0));
    out
}

impl Laid {
    /// A page with its corner at `at`, this many times as large as on paper.
    fn paint(&self, p: &Painter, n: usize, at: Pos2, paper: Paper, k: f32) {
        let size = paper.size();
        let to = |x: f32, y: f32| at + vec2(x, y) * k;
        let font = |size: f32| FontId::proportional(size * k);
        let (left, right) = (MARGIN, size.x - MARGIN);
        if n == 0 {
            p.text(to(size.x * 0.5, MARGIN - 8.0), Align2::CENTER_TOP, &self.title, font(24.0), INK);
            p.text(to(size.x * 0.5, MARGIN + 24.0), Align2::CENTER_TOP, &self.about, font(11.0), PALE);
        } else {
            p.text(to(left, MARGIN - 6.0), Align2::LEFT_TOP, &self.title, font(10.0), PALE);
            p.text(to(right, MARGIN - 6.0), Align2::RIGHT_TOP, n + 1, font(10.0), PALE);
        }
        for (y, piece) in self.pages.get(n).into_iter().flatten() {
            match piece {
                Piece::Head(name, about) => {
                    let name = p.text(to(left, *y), Align2::LEFT_TOP, name, font(14.0), INK);
                    let gap = if name.width() > 1.0 { 8.0 } else { 0.0 };
                    let from = pos2(name.right() + gap * k, to(0.0, y + 4.0).y);
                    p.text(from, Align2::LEFT_TOP, about, font(9.5), PALE);
                }
                Piece::Row(bars, first, last, times) => {
                    row(p, bars, (*first, *last, *times), to(left, *y), (right - left) * k, k);
                }
                Piece::Words(g) => {
                    // Laid out for the paper: the breaks are those, whatever the size.
                    for line in &g.rows {
                        let y = y + line.pos.y;
                        p.text(to(left, y), Align2::LEFT_TOP, line.text(), font(WORDS), INK);
                    }
                }
                Piece::Gap(_) => {}
            }
        }
    }
}

/// Bars with their lines and their chords, and what is round those that repeat.
fn row(p: &Painter, bars: &[Bar], (first, last, times): (bool, bool, u32), at: Pos2, wide: f32, k: f32) {
    let each = wide / ROW as f32;
    let at = at + vec2(0.0, over(bars) * k);
    let (top, foot) = (at.y + 2.0 * k, at.y + ROW_H * k);
    let line = |x: f32, w: f32| {
        p.line_segment([pos2(x, top), pos2(x, foot)], Stroke::new(w * k, INK));
    };
    let dots = |x: f32| {
        for up in [-3.5, 3.5] {
            p.circle_filled(pos2(x, (top + foot) * 0.5 + up * k), 1.3 * k, INK);
        }
    };
    let again = times > 1;
    for (i, bar) in bars.iter().enumerate() {
        let x = at.x + each * i as f32;
        let repeats = i == 0 && first && again;
        if !repeats {
            line(x, 0.8);
        }
        if let Some(key) = &bar.key {
            p.text(pos2(x, top - 1.0 * k), Align2::LEFT_BOTTOM, key, FontId::proportional(9.0 * k), INK);
        }
        let mut begin = x + 7.0 * k;
        if repeats {
            line(x + 1.0 * k, 2.0);
            line(x + 4.0 * k, 0.8);
            dots(x + 8.0 * k);
            begin += 7.0 * k;
        }
        if let Some((n, d)) = bar.meter {
            for (up, n) in [(-6.5, n), (6.5, d)] {
                let at = pos2(begin + 4.0 * k, (top + foot) * 0.5 + up * k);
                p.text(at, Align2::CENTER_CENTER, n, FontId::proportional(11.0 * k), INK);
            }
            begin += 13.0 * k;
        }
        // Each where it comes, or after the one before it; smaller if there is no
        // room for all of them.
        let end = x + each - if again && last && i + 1 == bars.len() { 12.0 } else { 3.0 } * k;
        let mut size = CHORD * k;
        loop {
            let mut after = begin;
            let mut put = Vec::new();
            for (place, name) in &bar.chords {
                let g = p.layout_no_wrap(name.clone(), FontId::proportional(size), INK);
                let x = (begin + (end - begin) * place).max(after);
                after = x + g.size().x + size * 0.3;
                put.push((x, g));
            }
            if after - size * 0.3 <= end || size < 7.0 * k {
                for (x, g) in put {
                    p.galley(pos2(x, (top + foot) * 0.5 - g.size().y * 0.5), g, INK);
                }
                break;
            }
            size *= 0.92;
        }
    }
    let x = at.x + each * bars.len() as f32;
    if !(last && again) {
        line(x, 0.8);
    } else {
        line(x - 1.0 * k, 2.0);
        line(x - 4.0 * k, 0.8);
        dots(x - 8.0 * k);
        let (said, font) = (format!("{times} times"), FontId::proportional(10.0 * k));
        // At the end of a full row there is room for it only over the line.
        match bars.len() < ROW {
            true => p.text(pos2(x + 6.0 * k, (top + foot) * 0.5), Align2::LEFT_CENTER, said, font, INK),
            false => p.text(pos2(x, at.y + 1.0 * k), Align2::RIGHT_BOTTOM, said, font, INK),
        };
    }
}

/// The chord sheet of a song, out of its notepad too.
pub fn of(doc: &Document, heard: &Analysis, how: &Writing) -> Chart {
    chart::of(doc, heard, how, &notepad::spoken(&doc.words, &doc.tempo))
}

/// It as a PDF.
pub fn pdf(chart: &Chart, title: &str, paper: Paper) -> Vec<u8> {
    let fonts = crate::theme::fonts();
    let ctx = egui::Context::default();
    ctx.set_fonts(fonts.clone());
    let area = Rect::from_min_size(Pos2::ZERO, paper.size());
    let mut laid = None;
    crate::sheet::print::draw(&ctx, area, |p| laid = Some(lay(p, chart, title, paper)));
    let mut file = Pdf::new(paper, &fonts);
    if let Some(laid) = laid {
        for n in 0..laid.pages.len() {
            let paint = |p: &Painter| laid.paint(p, n, Pos2::ZERO, paper, 1.0);
            file.page(crate::sheet::print::draw(&ctx, area, paint), 1.0);
        }
    }
    file.finish(title)
}

/// What was asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asked {
    Nothing,
    Pdf,
    Copy,
}

/// The window's own state, and how the chords are written.
#[derive(Clone, Debug, Default)]
pub struct Window {
    pub open: bool,
    pub how: Writing,
}

impl Window {
    pub fn show(&mut self, ui: &Ui, doc: &Document, heard: &Analysis, title: &str, paper: Paper) -> Asked {
        if !self.open {
            return Asked::Nothing;
        }
        let (mut open, mut asked) = (true, Asked::Nothing);
        let screen = ui.ctx().content_rect();
        egui::Window::new("Chord Sheet")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(560.0, (screen.height() - 150.0).max(240.0)))
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| asked = self.body(ui, doc, heard, title, paper));
        self.open = open;
        asked
    }

    fn body(&mut self, ui: &mut Ui, doc: &Document, heard: &Analysis, title: &str, paper: Paper) -> Asked {
        let mut asked = Asked::Nothing;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("capo")
                .selected_text(match self.how.capo {
                    0 => "No capo".into(),
                    n => format!("Capo {n}"),
                })
                .width(80.0)
                .show_ui(ui, |ui| {
                    for n in 0..=9 {
                        let name = if n == 0 { "No capo".into() } else { format!("Capo {n}") };
                        ui.selectable_value(&mut self.how.capo, n, name);
                    }
                })
                .response
                .on_hover_text("The chords to play with a capo at that fret. The song stays in its key");
            ui.add_enabled_ui(!heard.keys.is_empty(), |ui| {
                ui.toggle_value(&mut self.how.numbers, "Numbers")
                    .on_hover_text("The step of the key each chord is on, as in Nashville: 1, 4, 6m. Of use in any key");
            });
            ui.toggle_value(&mut self.how.words, "Words").on_hover_text(
                "The notepad's, under the part they belong to: write the name of the part on a \
                 line of its own, or a place such as \u{201c}bar 9\u{201d} at the start of one",
            );
            ui.separator();
            if ui.button("Export PDF…").clicked() {
                asked = Asked::Pdf;
            }
            if ui.button("Copy as Text").clicked() {
                asked = Asked::Copy;
            }
        });
        ui.separator();
        let chart = of(doc, heard, &self.how);
        if chart.parts.is_empty() {
            ui.label("The song is empty.");
            return asked;
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let size = paper.size();
            let wide = (ui.available_width() - 4.0).max(200.0);
            let k = wide / size.x;
            let laid = lay(ui.painter(), &chart, title, paper);
            for n in 0..laid.pages.len() {
                let (rect, resp) = ui.allocate_exact_size(size * k, egui::Sense::hover());
                let label = format!("Page {} of the chord sheet", n + 1);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &label));
                if ui.is_rect_visible(rect) {
                    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    p.rect_filled(rect, 2.0, Color32::from_gray(0xfa));
                    laid.paint(&p, n, rect.min, paper, k);
                }
                ui.add_space(8.0);
            }
        });
        asked
    }
}
