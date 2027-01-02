//! Drawing the page: staves, what is on them, and what stands round them.

use applause_edit::score::clef::Clef;
use applause_edit::score::engrave::{HeadAt, Ink, Mark, Of};
use applause_edit::score::{clip_of, note_of, Bar, NoteRef};
use applause_model::ids::TrackId;
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Stroke, Ui};

use super::font::Pen;
use super::plan::{Group, Line, HALF_HEAD, LETTERS};
use super::{Page, Spot, State};
use crate::theme;

/// How big the numbers of a tablature are, and the room the names of its
/// strings take, in staff spaces.
const NUMBERS: f32 = 1.75;
const NAMES_W: f32 = 1.9;

/// The colours of a page, from the theme's.
pub(super) struct Inks {
    ink: Color32,
    staff: Color32,
    /// What belongs to clips that are not being edited.
    faint: Color32,
}

pub(super) fn inks() -> Inks {
    let (ink, paper) = (theme::text(), theme::roll_white());
    Inks {
        ink,
        staff: paper.lerp_to_gamma(ink, 0.38),
        faint: paper.lerp_to_gamma(ink, 0.42),
    }
}

impl Page<'_> {
    pub(super) fn selected(&self, n: NoteRef) -> bool {
        (self.sel.notes(clip_of(n))).is_some_and(|s| s.contains(note_of(n)))
    }

    /// Whether a note is one of those being edited. All of a whole score is.
    pub(super) fn live(&self, n: NoteRef) -> bool {
        self.whole || self.open.contains(&clip_of(n))
    }

    /// The stretches of a track the open clips cover.
    fn covered(&self, track: TrackId) -> Vec<(i64, i64)> {
        let clips = self.doc.track(track).into_iter().flat_map(|t| &t.clips);
        (clips.filter(|c| self.open.contains(&c.id)))
            .map(|c| (c.start.0, (c.start + c.len).0))
            .collect()
    }

    pub(super) fn paint(&self, ui: &Ui, spot: &Spot, state: &State, bar: Rect) {
        let c = inks();
        let bars = spot.score.bars();
        let base = ui.painter_at(self.body);
        base.rect_filled(self.body, 0.0, theme::roll_white());
        for line in &spot.lines {
            self.shade(ui, spot, line);
        }

        let mut pen = Pen::new(ui.painter_at(spot.canvas), spot.sp);
        for line in &spot.lines {
            self.staves(&mut pen, spot, line, &c);
            self.bar_lines(&mut pen, spot, line, &c);
            self.music(&mut pen, spot, line, &c);
            self.words(&mut pen, spot, line, &c);
            self.signs(&mut pen, spot, line, &c);
            self.strings(&mut pen, spot, line, &c);
            if self.pages {
                self.heads(&mut pen, spot, line, &c, spot.canvas.min.x + line.x);
                let x = spot.canvas.min.x + line.x;
                let names = Rect::from_min_max(
                    pos2(spot.canvas.min.x + 10.0, spot.canvas.min.y),
                    pos2(x - 14.0, spot.canvas.max.y),
                );
                if spot.frame.groups.len() > 1 {
                    self.names(&mut pen, spot, line, names);
                }
            }
        }
        pen.flush();
        if self.pages {
            let mut pen = Pen::new(ui.painter_at(spot.canvas), spot.sp);
            for line in &spot.lines {
                let top = spot.canvas.min.y + line.y;
                self.landmarks(&mut pen, spot, line, top + 9.0, false);
                self.chords(&mut pen, spot, line, top + 25.0);
            }
        } else if let Some(line) = spot.lines.first() {
            self.margin(ui, spot, line, &c);
            let mut pen = Pen::new(ui.painter_at(self.chords), spot.sp);
            self.chords(&mut pen, spot, line, self.chords.center().y);
            drop(pen);
            self.ruler(ui, spot, line);
        }
        self.caret(ui, spot, state);
        for line in &spot.lines {
            self.playhead(ui, spot, line, bars);
        }
        self.scroll_bar(ui, spot, bar);
    }

    /// Where nothing is open the paper is darker, as the roll's is.
    fn shade(&self, ui: &Ui, spot: &Spot, line: &Line) {
        if self.whole || self.pages && line.bars.is_empty() {
            return;
        }
        let p = ui.painter_at(spot.canvas);
        let (left, right) = (spot.canvas.min.x, spot.canvas.min.x + line.end(spot.sp));
        let bars = spot.score.bars();
        let (Some(a), Some(z)) = (line.bars.first(), line.bars.last()) else {
            return;
        };
        let (from, to) = (bars[a.bar].at, bars[z.bar].end());
        // The edge of a clip on a bar line is that line.
        let edge = |at: i64| match line.bars.iter().find(|p| bars[p.bar].at == at) {
            Some(p) => left + p.x,
            None => line
                .x_of(at, bars, spot.sp)
                .map_or(right, |x| left + x - 2.0),
        };
        for g in &spot.frame.groups {
            let band = self.band(spot, line, g);
            let mut at = from;
            let mut covered = self.covered(g.track);
            covered.sort_unstable();
            for (a, b) in covered.into_iter().chain([(to, to)]) {
                let (a, b) = (a.clamp(from, to), b.clamp(from, to));
                if a > at {
                    let x = (edge(at), if a == to { right } else { edge(a) });
                    let r = Rect::from_x_y_ranges(x.0..=x.1, band.0..=band.1);
                    p.rect_filled(r, 0.0, theme::outside().gamma_multiply(0.55));
                }
                at = at.max(b);
            }
        }
    }

    /// How far down a line of music one track's staves reach, halfway to its
    /// neighbours' on either side.
    fn band(&self, spot: &Spot, line: &Line, g: &Group) -> (f32, f32) {
        let f = &spot.frame;
        let four = spot.sp * 4.0;
        let ends = |staff: usize| match f.groups.iter().find(|g| g.staves.end == staff + 1) {
            Some(g) => spot.foot(line, g),
            None => spot.top(line, staff) + four,
        };
        let mid = |a: usize| (ends(a) + spot.top(line, a + 1)) * 0.5;
        let (first, last) = (g.staves.start, g.staves.end - 1);
        let top = match first {
            0 if self.pages => spot.top(line, 0) - spot.sp * 2.0,
            0 => spot.canvas.min.y,
            n => mid(n - 1),
        };
        let bottom = match last + 1 < f.staves.len() {
            true => mid(last),
            false if self.pages => ends(last) + spot.sp * 2.0,
            false => spot.canvas.max.y,
        };
        (top, bottom)
    }

    pub(super) fn staves(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks) {
        let (a, z) = (line.x, line.end(spot.sp));
        let left = spot.canvas.min.x;
        for s in 0..spot.frame.staves.len() {
            lines(pen, left + a, left + z, spot.top(line, s), c.staff);
        }
    }

    pub(super) fn bar_lines(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks) {
        let sp = spot.sp;
        let left = spot.canvas.min.x;
        let last = spot.score.music();
        let thin = (sp * 0.16).max(1.0);
        for g in &spot.frame.groups {
            let top = spot.top(line, g.staves.start);
            let staff = spot.top(line, g.staves.end - 1) + sp * 4.0;
            // Through the tablature too, unless there are words between.
            let whole = [(top, spot.foot(line, g)); 1];
            let parted = [(top, staff), (spot.string(line, g, usize::MAX), spot.foot(line, g))];
            let spans = match g.tab.is_some() && g.words.is_some() {
                true => &parted[..],
                false => &whole[..],
            };
            for (p, (top, bottom)) in line.bars.iter().flat_map(|p| spans.iter().map(move |s| (p, *s))) {
                let x = spot.snap(left + p.x + p.laid.w * sp);
                let at = |x: f32| [pos2(x, top), pos2(x, bottom)];
                if p.bar + p.bars() == last {
                    // The end: a thin line and a thick one.
                    let [a, b] = at(x - sp * 0.7);
                    pen.line(a, b, thin, c.ink);
                    let r = Rect::from_min_max(pos2(x - sp * 0.45, top), pos2(x, bottom));
                    pen.shape(egui::Shape::rect_filled(r, 0.0, c.ink));
                } else {
                    let [a, b] = at(x);
                    pen.line(a, b, thin, c.staff.lerp_to_gamma(c.ink, 0.45));
                }
            }
        }
        let tabs = spot.frame.groups.iter().any(|g| g.tab.is_some());
        if let (true, Some(last)) = (self.pages && (tabs || spot.frame.staves.len() > 1), spot.frame.groups.last()) {
            let x = spot.snap(left + line.x);
            let (top, bottom) = (spot.top(line, 0), spot.foot(line, last));
            pen.line(pos2(x, top), pos2(x, bottom), thin, c.ink);
        }
    }

    /// Notes, rests, beams and everything else inside the bars.
    pub(super) fn music(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks) {
        let sp = spot.sp;
        let seen = spot.canvas.expand(sp * 6.0);
        let bars = spot.score.bars();
        for (s, staff) in spot.frame.staves.iter().enumerate() {
            let top = spot.top(line, s);
            if top + sp * 12.0 < seen.min.y || top - sp * 12.0 > seen.max.y {
                continue;
            }
            let covered = match self.whole {
                true => vec![(0, i64::MAX)],
                false => self.covered(staff.track),
            };
            for p in &line.bars {
                let Some(ink) = p.laid.staves.get(s) else {
                    continue;
                };
                let b = &bars[p.bar];
                let within = covered.iter().any(|(x, z)| *x < b.end() && b.at < *z);
                let other = if within { c.ink } else { c.faint };
                let at = pos2(spot.canvas.min.x + p.x, top);
                pen.marks(&ink.marks, at, |m: &Mark| match m.of {
                    Of::Music => other,
                    Of::Note(n) | Of::Aside(n) if self.selected(n) => theme::note_selected(),
                    Of::Note(n) | Of::Aside(n) if !self.live(n) => c.faint,
                    Of::Note(_) => c.ink,
                    Of::Aside(_) => c.staff.lerp_to_gamma(c.ink, 0.5),
                });
            }
        }
    }

    /// What is written on the notes, in a line under the staves of each track
    /// and each under its note.
    pub(super) fn words(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks) {
        let sp = spot.sp;
        let seen = spot.canvas.expand(sp * 2.0).y_range();
        for (i, g) in spot.frame.groups.iter().enumerate() {
            let Some(y) = g.words.map(|y| spot.canvas.min.y + line.y + y * sp) else {
                continue;
            };
            if !seen.contains(y) {
                continue;
            }
            let here = line.bars.iter().flat_map(|p| {
                let words = p.laid.words().iter().filter(|w| w.group == i);
                words.map(move |w| (spot.canvas.min.x + p.x + p.laid.x_of(w.at) * sp, w))
            });
            // From where the last word ended.
            let mut free = f32::MIN;
            for (x, w) in here {
                let ink = if w.notes.iter().any(|n| self.selected(*n)) {
                    theme::note_selected()
                } else if w.notes.iter().any(|n| self.live(*n)) {
                    c.ink
                } else {
                    c.faint
                };
                let font = FontId::proportional(sp * LETTERS);
                let galley = (pen.painter()).layout_no_wrap(w.text.clone(), font, ink);
                let size = galley.size();
                let left = (x - size.x * 0.5).max(free);
                free = left + size.x + sp * 0.25;
                let at = pos2(left, y - size.y * 0.5);
                pen.shape(egui::Shape::galley(at, galley, ink));
            }
        }
    }

    /// How loud each track is, and its slurs.
    pub(super) fn signs(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks) {
        let bars = spot.score.bars();
        let (Some(a), Some(z)) = (line.bars.first(), line.bars.last()) else {
            return;
        };
        let (from, to) = (bars[a.bar].at, bars[z.bar].end());
        let left = spot.canvas.min.x;
        let begins = left + a.x + a.laid.x_of(0) * spot.sp - spot.sp * 1.5;
        let ends = left + line.end(spot.sp) - spot.sp * 0.5;
        let seen = spot.canvas.expand(spot.sp * 6.0).y_range();
        for g in &spot.frame.groups {
            let Some(signs) = spot.score.signs(g.track) else {
                continue;
            };
            let y = g.loud.map(|y| spot.canvas.min.y + line.y + y * spot.sp);
            if let Some(y) = y.filter(|y| seen.contains(*y)) {
                let at = |t: i64| line.x_of(t, bars, spot.sp).map(|x| left + x);
                let level = |t: i64| signs.levels.iter().find(|l| l.0 == t).map(|l| l.1.sign());
                for (x, l) in signs.levels.iter().filter_map(|(t, l)| Some((at(*t)?, l))) {
                    let (code, a, b) = l.sign();
                    let x = x - (a + b) * 0.5 * spot.sp;
                    pen.sign(code, pos2(x, y + spot.sp * 0.4), 1.0, c.ink);
                }
                for h in signs.hairpins.iter().filter(|h| h.from < to && h.to >= from) {
                    // Clear of the levels at either end.
                    let room = |t| level(t).map_or(0.0, |(_, a, b)| ((b - a) * 0.5 + 0.5) * spot.sp);
                    let x0 = at(h.from).map_or(begins, |x| x + room(h.from));
                    let x1 = at(h.to).map_or(ends, |x| x - room(h.to));
                    if x1 - x0 < spot.sp {
                        continue;
                    }
                    // On a second line it has come some of the way already.
                    let part = |t: i64| (t - h.from) as f32 / (h.to - h.from).max(1) as f32;
                    let (p0, p1) = (part(h.from.max(from)), part(h.to.min(to)));
                    let wide = |p: f32| spot.sp * 0.6 * if h.louder { p } else { 1.0 - p };
                    for side in [-1.0, 1.0] {
                        let a = pos2(x0, y + side * wide(p0));
                        pen.line(a, pos2(x1, y + side * wide(p1)), (spot.sp * 0.13).max(1.0), c.ink);
                    }
                }
            }
            for s in signs.slurs.iter().filter(|s| s.from < to && s.to >= from) {
                self.slur(pen, spot, line, g, s, (begins, ends), c);
            }
        }
    }

    /// One slur, over its notes or under them: on the side the stems are not.
    #[allow(clippy::too_many_arguments)]
    fn slur(
        &self,
        pen: &mut Pen,
        spot: &Spot,
        line: &Line,
        g: &super::plan::Group,
        s: &applause_edit::score::loudness::Slur,
        (begins, ends): (f32, f32),
        c: &Inks,
    ) {
        let sp = spot.sp;
        let of: std::collections::BTreeSet<NoteRef> = s.notes.iter().copied().collect();
        let mut heads: Vec<(Pos2, &HeadAt)> = Vec::new();
        for p in &line.bars {
            for k in g.staves.clone() {
                let top = spot.top(line, k);
                let at = |h: &HeadAt| pos2(spot.canvas.min.x + p.x + h.x * sp, top + h.y * sp);
                let own = p.laid.staves[k].heads.iter().filter(|h| of.contains(&h.id));
                heads.extend(own.map(|h| (at(h), h)));
            }
        }
        heads.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let (Some(first), Some(last)) = (heads.first(), heads.last()) else {
            return;
        };
        let high = heads.iter().map(|h| h.1.pos as f32).sum::<f32>() / heads.len() as f32 >= 4.0;
        let side = if high { -1.0 } else { 1.0 };
        let off = vec2(0.0, side * sp * 0.95);
        let starts = s.notes.first() == Some(&first.1.id) && !first.1.tied_in;
        let a = match starts {
            true => first.0 + off,
            false => pos2(begins.min(first.0.x), first.0.y) + off,
        };
        let stops = s.notes.last() == Some(&last.1.id);
        let b = match stops {
            true => last.0 + off,
            false => pos2(ends, last.0.y) + off,
        };
        if b.x - a.x < sp {
            return;
        }
        // Past what stands out between its ends. The middle of such a curve is three
        // quarters as far out as it is bowed.
        let mut bow = (0.7 + (b.x - a.x) / sp * 0.04).min(2.2);
        for (at, _) in &heads {
            let t = ((at.x - a.x) / (b.x - a.x)).clamp(0.0, 1.0);
            let round = 3.0 * t * (1.0 - t);
            if round > 0.3 {
                let straight = a.y + (b.y - a.y) * t;
                let out = ((at.y + off.y) - straight) * side / sp;
                bow = bow.max(out / round);
            }
        }
        let live = heads.iter().any(|h| self.live(h.1.id));
        let ink = if live { c.ink } else { c.faint };
        let ink_of = Ink::Tie { a: [0.0, 0.0], b: [(b.x - a.x) / sp, (b.y - a.y) / sp], bow: side * bow };
        pen.mark(&ink_of, a, ink);
    }

    /// The tablature: a line for each string, and on it the fret of each note.
    pub(super) fn strings(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks) {
        let sp = spot.sp;
        let left = spot.canvas.min.x;
        let (from, to) = (left + line.x, left + line.end(sp));
        let mut numbers: Vec<_> = spot.numbers(line).collect();
        numbers.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        for g in &spot.frame.groups {
            let Some(tab) = &g.tab else {
                continue;
            };
            // The strings' names stand in the line, as the numbers do.
            let begins = if self.pages { from + NAMES_W * sp } else { from };
            let mut free = vec![begins; tab.names.len()];
            let w = if pen.paper { sp * 0.1 } else { 1.0 };
            for n in numbers.iter().filter(|n| std::ptr::eq(n.group, g)) {
                let ink = match n.head.id {
                    id if self.selected(id) => theme::note_selected(),
                    id if self.live(id) => c.ink,
                    _ => c.faint,
                };
                let size = if n.head.len > 0 { NUMBERS } else { NUMBERS * 0.75 };
                let font = FontId::proportional(sp * size);
                let galley = (pen.painter()).layout_no_wrap(n.place.fret.to_string(), font, ink);
                let size = galley.size();
                let y = spot.string(line, g, n.place.string as usize);
                let half = size.x * 0.5 + sp * 0.12;
                let free = &mut free[n.place.string as usize];
                if n.at.x - half > *free {
                    pen.line(pos2(*free, y), pos2(n.at.x - half, y), w, c.staff);
                }
                *free = free.max(n.at.x + half);
                let at = pos2(n.at.x, y) - size * 0.5;
                pen.shape(egui::Shape::galley(at, galley, ink));
            }
            for (s, free) in free.iter().enumerate() {
                let y = spot.string(line, g, s);
                pen.line(pos2(*free, y), pos2(to, y), w, c.staff);
            }
        }
    }

    /// What each string is tuned to, where its line begins.
    fn tunings(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks, x: f32) {
        let sp = spot.sp;
        for g in &spot.frame.groups {
            let Some(tab) = &g.tab else {
                continue;
            };
            let font = FontId::proportional(sp * NUMBERS * 0.85);
            for (s, name) in tab.names.iter().enumerate() {
                let galley = (pen.painter()).layout_no_wrap(name.to_string(), font.clone(), c.ink);
                let at = pos2(x + NAMES_W * sp * 0.5, spot.string(line, g, s)) - galley.size() * 0.5;
                pen.shape(egui::Shape::galley(at, galley, c.ink));
            }
            if tab.capo > 0 {
                let says = format!("Capo {}", tab.capo);
                let galley = (pen.painter()).layout_no_wrap(says, font, c.ink);
                let y = spot.string(line, g, usize::MAX) - sp * 0.6 - galley.size().y;
                pen.shape(egui::Shape::galley(pos2(x + sp * 0.3, y), galley, c.ink));
            }
        }
    }

    /// The clefs and key signatures at the start of a line, at `x` on the
    /// screen.
    pub(super) fn heads(&self, pen: &mut Pen, spot: &Spot, line: &Line, c: &Inks, x: f32) {
        let Some(first) = line.bars.first() else {
            return;
        };
        let fifths = spot.score.bars()[first.bar].fifths;
        for s in 0..spot.frame.staves.len() {
            let marks = spot.frame.signature(s, fifths);
            pen.marks(&marks, pos2(x, spot.top(line, s)), |_| c.ink);
        }
        self.tunings(pen, spot, line, c, x);
        for g in &spot.frame.groups {
            if g.staves.len() > 1 {
                let top = spot.top(line, g.staves.start);
                let bottom = spot.top(line, g.staves.end - 1) + spot.sp * 4.0;
                brace(pen, x - spot.sp * 0.5, top, bottom, c.ink);
            }
        }
    }

    /// Track names, each beside its staves, to the right edge of `area`.
    pub(super) fn names(&self, pen: &mut Pen, spot: &Spot, line: &Line, area: Rect) {
        for g in &spot.frame.groups {
            let top = spot.top(line, g.staves.start);
            let bottom = spot.foot(line, g);
            let mid = (top + bottom) * 0.5;
            let mut job = egui::text::LayoutJob::simple_singleline(
                g.name.clone(),
                FontId::proportional(12.5),
                theme::text(),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(area.width().max(8.0));
            let galley = pen.painter().ctx().fonts_mut(|f| f.layout_job(job));
            let at = match self.pages {
                true => pos2(area.max.x - galley.size().x, mid - galley.size().y * 0.5),
                false => pos2(area.min.x, mid - galley.size().y * 0.5),
            };
            pen.shape(egui::Shape::galley(at, galley, theme::text()));
            if let Some(colour) = g.colour {
                let x = if self.pages {
                    area.max.x + 4.0
                } else {
                    area.min.x - 8.0
                };
                let r = Rect::from_min_max(pos2(x, top), pos2(x + 3.0, bottom));
                pen.shape(egui::Shape::rect_filled(r, 1.0, colour));
            }
        }
    }

    /// What stays put to the left of a running line: names, clefs, and the key
    /// where the line starts.
    fn margin(&self, ui: &Ui, spot: &Spot, line: &Line, c: &Inks) {
        let p = ui.painter_at(self.gutter);
        p.rect_filled(self.gutter, 0.0, theme::row());
        let Some(first) = line.bars.first() else {
            return;
        };
        let fifths = spot.score.bars()[first.bar].fifths;
        let wide = spot.frame.head(fifths) * spot.sp;
        let x = self.gutter.max.x - wide;
        let paper = Rect::from_min_max(pos2(x - spot.sp * 0.8, spot.canvas.min.y), self.gutter.max);
        let clip = Rect::from_min_max(pos2(self.gutter.min.x, spot.canvas.min.y), self.gutter.max);
        let mut pen = Pen::new(ui.painter_at(clip), spot.sp);
        pen.shape(egui::Shape::rect_filled(paper, 0.0, theme::roll_white()));
        for s in 0..spot.frame.staves.len() {
            lines(&mut pen, x, self.gutter.max.x, spot.top(line, s), c.staff);
        }
        for g in &spot.frame.groups {
            let strings = g.tab.as_ref().map_or(0, |t| t.names.len());
            for y in (0..strings).map(|s| spot.string(line, g, s)) {
                let (a, b) = (pos2(x + NAMES_W * spot.sp, y), pos2(self.gutter.max.x, y));
                pen.line(a, b, 1.0, c.staff);
            }
        }
        self.heads(&mut pen, spot, line, c, x);
        let names = Rect::from_min_max(
            pos2(self.gutter.min.x + 12.0, spot.canvas.min.y),
            pos2(x - spot.sp * 2.2, spot.canvas.max.y),
        );
        self.names(&mut pen, spot, line, names);
        pen.line(
            pos2(self.gutter.max.x, spot.canvas.min.y),
            pos2(self.gutter.max.x, self.gutter.max.y),
            1.0,
            theme::grid(),
        );
        drop(pen);
        // The key in words, as beside the roll's chords.
        let at = applause_time::MusicalTime(spot.score.bars()[first.bar].at);
        if let Some(k) = self.heard.key_at(at) {
            p.text(
                pos2(self.gutter.max.x - 6.0, self.chords.center().y),
                Align2::RIGHT_CENTER,
                k.key.name(),
                FontId::proportional(11.0),
                theme::text_dim(),
            );
        }
    }

    /// Chord names over a line, centred on `y`.
    pub(super) fn chords(&self, pen: &mut Pen, spot: &Spot, line: &Line, y: f32) {
        let bars = spot.score.bars();
        let (Some(a), Some(z)) = (line.bars.first(), line.bars.last()) else {
            return;
        };
        let (from, to) = (bars[a.bar].at, bars[z.bar + z.bars() - 1].end());
        let chords = &self.heard.chords;
        let first = chords.partition_point(|c| (c.at + c.len).0 <= from);
        let left = spot.canvas.min.x;
        let mut free = f32::MIN;
        for c in chords[first..].iter().take_while(|c| c.at.0 < to) {
            // One that began on the line before is named again on this one.
            let mut at = c.at.0.max(from);
            // And nobody needs one while they rest, but for the one they come
            // back to.
            let rest = line.bars.iter().filter(|p| p.bars() > 1).find(|p| {
                let over = bars[p.bar].at..bars[p.bar + p.bars() - 1].end();
                over.contains(&at)
            });
            if let Some(p) = rest {
                at = bars[p.bar + p.bars() - 1].end();
                if at >= (c.at + c.len).0 {
                    continue;
                }
            }
            let Some(x) = line.x_of(at, bars, spot.sp) else {
                continue;
            };
            let x = (left + x - HALF_HEAD * spot.sp).max(match self.pages {
                true => left,
                false => spot.canvas.min.x + 2.0,
            });
            let key = self.heard.key_at(c.at).map(|k| k.key);
            let font = FontId::proportional(12.5);
            let p = pen.painter();
            let mut galley = p.layout_no_wrap(c.chord.name(key), font.clone(), theme::text());
            let next = chords_next(chords, c, line, bars, spot.sp).map_or(f32::MAX, |n| left + n);
            if x + galley.size().x > next {
                let short = c.chord.root_name(key).to_string();
                galley = p.layout_no_wrap(short, font, theme::text());
            }
            if x < free {
                continue;
            }
            free = x + galley.size().x + 5.0;
            let at = pos2(x, y - galley.size().y * 0.5);
            pen.shape(egui::Shape::galley(at, galley, theme::text()));
        }
    }

    /// Markers, tempo changes and bar numbers over a line, centred on `y`.
    /// Every bar is numbered on a ruler; a line of a page numbers its first.
    pub(super) fn landmarks(&self, pen: &mut Pen, spot: &Spot, line: &Line, y: f32, every: bool) {
        let bars = spot.score.bars();
        let left = spot.canvas.min.x;
        let mut free = f32::MIN;
        let mut says: Vec<(f32, String, Color32, bool)> = Vec::new();
        for p in &line.bars {
            let b = &bars[p.bar];
            let x = left + p.x;
            for m in &self.doc.markers {
                if (b.at..b.end()).contains(&m.at.0) {
                    let x = match m.at.0 == b.at {
                        true => x,
                        false => line.x_of(m.at.0, bars, spot.sp).map_or(x, |x| left + x),
                    };
                    says.push((x, m.name.clone(), theme::marker(), true));
                }
            }
            if p.bar == 0 || bars[p.bar - 1].bpm != b.bpm {
                let bpm = (b.bpm * 10.0).round() / 10.0;
                says.push((x, format!("{bpm} bpm"), theme::tempo(), false));
                if let Some(s) = spot.score.swing().filter(|_| p.bar == 0) {
                    let what = if s.unit < 960 { "16ths" } else { "8ths" };
                    says.push((x, format!("swung {what}"), theme::tempo(), false));
                }
            }
            // Along a page, over the clef of every line but the first.
            let opens = p.x == line.bars[0].x;
            if every || opens && p.bar > 0 {
                let x = if every { x } else { left + line.x - 3.0 };
                says.push((x, b.n.to_string(), theme::text_dim(), false));
            }
        }
        // What a person named goes first, then what is worked out.
        says.sort_by_key(|s| !s.3);
        let mut taken: Vec<(f32, f32)> = Vec::new();
        for (x, text, colour, strong) in says {
            let font = match strong {
                true => FontId::proportional(12.0),
                false => FontId::proportional(10.5),
            };
            let galley = pen.painter().layout_no_wrap(text, font, colour);
            let w = galley.size().x + 8.0;
            let mut x = x + 3.0;
            for (a, b) in &taken {
                // Beside what is there already, if that is close.
                if x < *b && x + w > *a && b - x < 160.0 && !every {
                    x = *b;
                }
            }
            if taken.iter().any(|(a, b)| x < *b && x + w > *a) {
                let fits = colour == theme::tempo();
                let Some((_, b)) = taken.iter().find(|(a, b)| x < *b && x + w > *a) else {
                    continue;
                };
                if !fits {
                    continue;
                }
                x = *b;
            }
            taken.push((x, x + w));
            free = free.max(x + w);
            let at = pos2(x, y - galley.size().y * 0.5);
            pen.shape(egui::Shape::galley(at, galley, colour));
        }
    }

    /// Bar numbers, markers and the loop over a running line.
    fn ruler(&self, ui: &Ui, spot: &Spot, line: &Line) {
        let p = ui.painter_at(self.ruler);
        p.rect_filled(self.ruler, 0.0, theme::row_alt());
        let bars = spot.score.bars();
        let left = spot.canvas.min.x;
        if let (Some((a, b)), Some(first)) = (self.doc.loop_region, line.bars.first()) {
            let start = bars[first.bar].at;
            let x = |t: i64| match t <= start {
                true => left,
                false => (line.x_of(t, bars, spot.sp)).map_or(self.ruler.max.x, |x| left + x),
            };
            let band = Rect::from_min_max(
                pos2(x(a.0), self.ruler.min.y),
                pos2(x(b.0), self.ruler.min.y + 3.0),
            );
            p.rect_filled(band, 0.0, theme::loop_bar());
        }
        for b in &line.bars {
            let x = (left + b.x).round();
            p.line_segment(
                [pos2(x, self.ruler.max.y - 6.0), pos2(x, self.ruler.max.y)],
                Stroke::new(1.0, theme::grid_bar()),
            );
        }
        let mut pen = Pen::new(p, spot.sp);
        self.landmarks(&mut pen, spot, line, self.ruler.center().y, true);
    }

    fn playhead(&self, ui: &Ui, spot: &Spot, line: &Line, bars: &[Bar]) {
        let Some(x) = line.x_of(self.playhead, bars, spot.sp) else {
            return;
        };
        let x = spot.canvas.min.x + x;
        if !spot.canvas.x_range().contains(x) {
            return;
        }
        let (top, bottom) = match self.pages {
            true => {
                let sp = spot.sp;
                let foot = (spot.frame.groups.last()).map_or(0.0, |g| spot.foot(line, g));
                (spot.top(line, 0) - sp * 2.0, foot + sp * 2.0)
            }
            false => (self.ruler.min.y, self.body.max.y),
        };
        ui.painter_at(self.body).line_segment(
            [pos2(x, top), pos2(x, bottom)],
            Stroke::new(1.5, theme::playhead()),
        );
    }

    /// Where the next letter will be written.
    fn caret(&self, ui: &Ui, spot: &Spot, state: &State) {
        let (Some(at), true) = (state.caret, state.writing) else {
            return;
        };
        let Some(g) = (spot.frame.groups.iter()).find(|g| g.track == at.track) else {
            return;
        };
        for line in &spot.lines {
            let Some(x) = line.x_of(at.at, spot.score.bars(), spot.sp) else {
                continue;
            };
            let sp = spot.sp;
            let r = Rect::from_min_max(
                pos2(
                    spot.canvas.min.x + x - sp,
                    spot.top(line, g.staves.start) - sp * 1.5,
                ),
                pos2(
                    spot.canvas.min.x + x + sp,
                    spot.top(line, g.staves.end - 1) + sp * 5.5,
                ),
            );
            let p = ui.painter_at(spot.canvas);
            p.rect_filled(r, 2.0, theme::selected().gamma_multiply(0.22));
            let edge = Stroke::new(1.5, theme::selected());
            p.line_segment([r.left_top(), r.left_bottom()], edge);
        }
    }

    fn scroll_bar(&self, ui: &Ui, spot: &Spot, bar: Rect) {
        let p = ui.painter_at(bar);
        p.rect_filled(bar, 0.0, theme::void());
        let (h, all) = (spot.canvas.height(), spot.tall.max(1.0));
        if all <= h {
            return;
        }
        let y = bar.min.y + spot.scroll / all * bar.height();
        let thumb = Rect::from_min_size(
            pos2(bar.min.x + 2.0, y),
            vec2(bar.width() - 4.0, (h / all * bar.height()).max(12.0)),
        );
        let live = (ui.ctx())
            .read_response(crate::pane::id(("sheet-scroll", self.whole)))
            .is_some_and(|r| r.hovered() || r.dragged());
        let fill = match live {
            true => theme::lane_rest(),
            false => theme::grid_bar(),
        };
        p.rect_filled(thumb, 3.0, fill);
    }
}

/// Where the chord after `c` is written, if that is on this line.
fn chords_next(
    chords: &[applause_edit::harmony::ChordSpan],
    c: &applause_edit::harmony::ChordSpan,
    line: &Line,
    bars: &[Bar],
    sp: f32,
) -> Option<f32> {
    let i = chords.partition_point(|x| x.at <= c.at);
    let x = line.x_of(chords.get(i)?.at.0, bars, sp)?;
    Some(x - (HALF_HEAD + 0.6) * sp)
}

/// The five lines of a staff.
fn lines(pen: &mut Pen, a: f32, b: f32, top: f32, colour: Color32) {
    // A pixel, or what engravers print.
    let w = if pen.paper { pen.sp * 0.13 } else { 1.0 };
    for i in 0..5 {
        let y = top + i as f32 * pen.sp;
        pen.line(pos2(a, y), pos2(b, y), w, colour);
    }
}

/// A brace that joins two staves, its point at the middle, its right side
/// at `x`.
fn brace(pen: &mut Pen, x: f32, top: f32, bottom: f32, colour: Color32) {
    use egui::epaint::CubicBezierShape;
    let mid = (top + bottom) * 0.5;
    let sp = pen.sp;
    for (end, way) in [(top, 1.0f32), (bottom, -1.0)] {
        let h = (mid - end).abs() * way;
        for i in 0..5 {
            // Thicker in the middle of each half: a few curves side by side.
            let fat = i as f32 / 4.0 * sp * 0.42;
            let points = [
                pos2(x, end),
                pos2(x - sp * 1.15 - fat, end + h * 0.25),
                pos2(x + sp * 0.25 - fat, end + h * 0.75),
                pos2(x - sp * 0.95, mid),
            ];
            let s = Stroke::new(1.0, colour);
            let curve =
                CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, s);
            pen.shape(curve);
        }
    }
}

/// A note that is not there: being dragged, or about to be written.
pub(super) fn ghost(pen: &mut Pen, at: Pos2, pos: i16, top: f32, h: Option<&HeadAt>, clef: Clef) {
    let sp = pen.sp;
    let colour = theme::selected();
    let wide = h.map_or(1.18, |h| h.w) * 0.5 * sp;
    let (a, b) = (at.x - wide - sp * 0.35, at.x + wide + sp * 0.35);
    let beyond = (10..=pos)
        .step_by(2)
        .chain((pos..=-2).filter(|p| p % 2 == 0));
    for p in beyond {
        let y = top + (8 - p) as f32 * 0.5 * sp;
        pen.line(pos2(a, y), pos2(b, y), 1.0, colour);
    }
    let code = match clef {
        Clef::Percussion if pos >= 8 => '\u{E0A9}',
        _ => '\u{E0A4}',
    };
    pen.sign(code, pos2(at.x - wide, at.y), 1.0, colour);
}
