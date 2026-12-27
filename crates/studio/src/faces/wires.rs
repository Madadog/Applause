//! **What moves what, for any synthesiser** whose slots are a
//! [`Board`](applause_session::parts::routes::Board).
//!
//! Everything that can move something has a chip in a row along the bottom of
//! the window, which fills as it moves. Drag a chip on to a knob, or click it and
//! pick from the list, and there is a wire between them: an arc round the knob in
//! the chip's colour as far as it reaches, a dot on it where the note now
//! sounding is, and a tag under the chips to turn it up or down with and to pull
//! it out.
//!
//! What is set somewhere in the window itself, an envelope or an LFO, can have
//! its chip there, as the tab that opens it ([`Wires::tabs`]). It is on the page
//! once: what is dragged is what is clicked.
//!
//! A face reads the slots once a frame ([`Wires::read`]), draws those of its
//! knobs that can be moved with [`Wires::knob`] or, where they are small numbers,
//! [`Wires::field`], lets pictures be dropped on with [`Wires::catch`], and ends
//! with [`Wires::strip`]. Which parameter is which destination is in the board,
//! so a face says neither.

use applause_model::ids::ProcessorId;
use applause_session::parts::routes::{Board, Dest};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, DragAndDrop, FontId, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui,
};

use super::controls::{angle, arc, dial, small, VALUE};
use super::desk::{Desk, Unit};
use crate::{a11y, theme};

/// A chip that is being carried about, and whose: two windows may be open.
#[derive(Clone, Copy, PartialEq)]
struct Carried {
    whose: ProcessorId,
    from: usize,
}

/// One thing moving another, `by` so much in the other's own measure (see
/// [`Dest::reach`]).
#[derive(Clone, Copy, Debug)]
pub struct Wire {
    /// The slot it is in, unless it is a knob of its own.
    pub slot: Option<u32>,
    pub from: usize,
    pub to: usize,
    pub by: f32,
}

/// All of them, and where what they come from is now.
pub struct Wires<'b> {
    board: &'b Board,
    all: Vec<Wire>,
    /// By source, while a note is sounding; short, or nothing, where it is not
    /// known.
    now: Vec<Option<f32>>,
    /// The slot of the one the pointer is on the tag of.
    lit: Option<u32>,
}

/// The colour of a source: its chip's, and that of all it is wired to.
pub fn colour(from: usize) -> Color32 {
    /// The colour of the windows of synthesisers, which is for what a hand has
    /// turned.
    const TAKEN: usize = 5;
    let k = from.saturating_sub(1);
    let hue = k % 11;
    let hue = if hue >= TAKEN { hue + 1 } else { hue };
    crate::visualiser::tint(hue + 12 * (k / 11))
}

const CHIP: f32 = 18.0;
/// How much higher [`Wires::strip`] is than [`Wires::strip_beside`], for its
/// chips.
pub const CHIPS: f32 = CHIP + 5.0;
/// How high a row of tags is.
pub const ROW: f32 = 21.0;
const APART: f32 = 4.0;

impl<'b> Wires<'b> {
    pub fn read(
        desk: &Desk<'_, '_>,
        board: &'b Board,
        now: Vec<Option<f32>>,
        lit: Option<u32>,
    ) -> Self {
        let mut all = Vec::new();
        for n in 0..board.slots {
            let from = board.source_at(desk.value(board.source(n)));
            if from != 0 {
                let to = board.dest_at(desk.value(board.dest(n)));
                let by = board.dests[to].reach(desk.value(board.amount(n)));
                let slot = Some(n);
                all.push(Wire { slot, from, to, by });
            }
        }
        Self {
            board,
            all,
            now,
            lit,
        }
    }

    /// One that is a knob of its own and in no slot: an arc like the others,
    /// and no tag.
    pub fn own(&mut self, from: usize, to: usize, by: f32) {
        if by != 0.0 {
            let slot = None;
            self.all.push(Wire { slot, from, to, by });
        }
    }

    pub fn on(&self, to: usize) -> impl Iterator<Item = &Wire> {
        self.all.iter().filter(move |c| c.to == to)
    }

    pub fn lit(&self, wire: &Wire) -> bool {
        wire.slot.is_some() && wire.slot == self.lit
    }

    pub fn both_ways(&self, from: usize) -> bool {
        self.board.sources[from].both_ways
    }

    fn at(&self, from: usize) -> Option<f32> {
        self.now.get(from).copied().flatten()
    }

    /// How far everything together has moved it, if anything does and that is
    /// known.
    pub fn moved(&self, to: usize) -> Option<f32> {
        let mut any = None;
        for c in self.on(to) {
            *any.get_or_insert(0.0) += c.by * self.at(c.from)?;
        }
        any
    }

    fn dest(&self, to: usize) -> &'b Dest {
        &self.board.dests[to]
    }

    /// A knob that other things can move: what they make of it is drawn round
    /// it. One that nothing can is a knob like any other.
    pub fn knob(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        rect: Rect,
        param: u32,
        name: &str,
        unit: Unit,
    ) -> Response {
        let resp = desk.knob_at(ui, rect, param, name, unit);
        let Some(to) = self.board.moves(param).filter(|_| !desk.dim) else {
            return resp;
        };
        let (info, value) = (desk.info(param), desk.value(param));
        let dest = self.dest(to);
        let round = |by: f32| angle(dest.moved(info, value, by));
        let (centre, radius) = dial(rect);
        let mut out = radius + 3.5;
        for c in self.on(to) {
            let far = round(c.by);
            let near = round(if self.both_ways(c.from) { -c.by } else { 0.0 });
            let wide = if self.lit(c) { 3.0 } else { 1.8 };
            let line = Stroke::new(wide, colour(c.from));
            let (a, b) = (near.min(far), near.max(far));
            ui.painter().add(arc(centre, out, a, b, line));
            out += 2.6;
        }
        if let Some(by) = self.moved(to) {
            let at = round(by);
            let dot = centre + (radius + 3.5) * vec2(at.sin(), -at.cos());
            ui.painter().circle_filled(dot, 2.2, theme::text());
        }
        self.catch(desk, ui, &resp, Some((centre, radius + 5.0)), to);
        resp
    }

    /// A small number that other things can move: a line under it for each, in
    /// its colour.
    #[allow(clippy::too_many_arguments)]
    pub fn field(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        rect: Rect,
        param: u32,
        name: &str,
        unit: Unit,
    ) -> Response {
        let resp = desk.field_at(ui, rect, param, name, &|i, v| unit.say(i, v), unit);
        let Some(to) = self.board.moves(param).filter(|_| !desk.dim) else {
            return resp;
        };
        let mut y = rect.max.y + 1.0;
        for c in self.on(to) {
            let wide = if self.lit(c) { 3.0 } else { 1.8 };
            let line = Stroke::new(wide, colour(c.from));
            ui.painter().hline(rect.x_range(), y, line);
            y += 2.4;
        }
        self.catch(desk, ui, &resp, None, to);
        resp
    }

    /// Whether anything moves what `param` is the knob of.
    pub fn moves(&self, param: u32) -> bool {
        let to = self.board.moves(param);
        to.is_some_and(|to| self.on(to).next().is_some())
    }

    /// Let a chip be dropped on a picture of what `param` is the knob of.
    pub fn catch_for(&self, desk: &mut Desk<'_, '_>, ui: &Ui, resp: &Response, param: u32) {
        if let Some(to) = self.board.moves(param) {
            self.catch(desk, ui, resp, None, to);
        }
    }

    /// The chip of this window's that is being dragged about, if one is.
    pub fn carried(&self, desk: &Desk<'_, '_>, ui: &Ui) -> Option<usize> {
        let whose = desk.instance.id;
        let chip = DragAndDrop::payload::<Carried>(ui.ctx())?;
        (chip.whose == whose).then_some(chip.from)
    }

    /// Take a chip that is let go of over `resp`, and show that it could be.
    pub fn catch(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &Ui,
        resp: &Response,
        ring: Option<(Pos2, f32)>,
        to: usize,
    ) {
        let Some(from) = self.carried(desk, ui) else {
            return;
        };
        let over = resp.dnd_hover_payload::<Carried>().is_some();
        let line = Stroke::new(
            if over { 2.5 } else { 1.0 },
            colour(from).gamma_multiply(if over { 1.0 } else { 0.5 }),
        );
        let p = ui.painter();
        match ring {
            Some((centre, radius)) => {
                p.circle_stroke(centre, radius, line);
            }
            None => {
                p.rect_stroke(resp.rect, 4.0, line, StrokeKind::Inside);
            }
        }
        if resp.dnd_release_payload::<Carried>().is_some() {
            self.connect(desk, from, to);
        }
    }

    /// Put a wire between two things, in the first free slot.
    pub fn connect(&self, desk: &mut Desk<'_, '_>, from: usize, to: usize) {
        let b = self.board;
        let had = |c: &Wire| c.slot.is_some() && c.from == from && c.to == to;
        if self.all.iter().any(had) {
            return;
        }
        let free = |n: &u32| b.source_at(desk.value(b.source(*n))) == 0;
        if let Some(n) = (0..b.slots).find(free) {
            let dest = self.dest(to);
            let mut all = b.nothing(n);
            all[..3].copy_from_slice(&[
                (b.source(n), from as f32),
                (b.dest(n), to as f32),
                (b.amount(n), dest.amount(dest.usual)),
            ]);
            desk.set(&all);
        }
    }

    /// Everything there is to move, to be ticked: what is under a heading is in
    /// a list of its own.
    fn list(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui, from: usize) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut headings: Vec<&str> = Vec::new();
        for d in &self.board.dests {
            if !headings.contains(&d.under.as_str()) {
                headings.push(&d.under);
            }
        }
        for heading in headings {
            let mut rows = |ui: &mut Ui| {
                let all = self.board.dests.iter().enumerate();
                for (to, dest) in all.filter(|(_, d)| d.under == heading) {
                    let had = |c: &Wire| c.slot.is_some() && c.from == from;
                    let on = self.on(to).any(had);
                    let name = dest.name.strip_prefix(heading).unwrap_or(&dest.name);
                    let name = name.trim_start_matches([':', ' ']);
                    if ui.selectable_label(on, name).clicked() {
                        self.connect(desk, from, to);
                        ui.close();
                    }
                }
            };
            match heading.is_empty() {
                true => rows(ui),
                false => {
                    ui.menu_button(heading, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        // Sixty-four of them are not a list to be read down.
                        egui::ScrollArea::vertical()
                            .max_height(300.0)
                            .show(ui, |ui| rows(ui));
                    });
                }
            }
        }
    }

    /// The chips of `made` side by side across `row`, as the tabs of what each is
    /// set with. Returns which of them is open: `open`, until another is clicked.
    pub fn tabs(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        row: Rect,
        made: &[usize],
        open: usize,
    ) -> usize {
        let mut to = open;
        for (k, chip) in side_by_side(row, made.len()).enumerate() {
            let from = made[k];
            let name = &self.board.sources[from].name;
            let resp = self.chip(desk, ui, chip, from, k == open);
            a11y::toggle(&resp, name, k == open);
            if resp.clicked() {
                to = k;
            }
            resp.on_hover_text(format!(
                "{name}: click to set it, or drag it on to a knob for it to move that"
            ));
        }
        to
    }

    /// The chips of `from` side by side across `row`, a click on each having the
    /// list of what it can move.
    pub fn chips(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui, row: Rect, from: &[usize]) {
        for (k, chip) in side_by_side(row, from.len()).enumerate() {
            let from = from[k];
            let name = &self.board.sources[from].name;
            let resp = self.chip(desk, ui, chip, from, false);
            a11y::button(&resp, format!("{name} moves"));
            egui::Popup::menu(&resp).show(|ui| self.list(desk, ui, from));
            resp.on_hover_text(format!(
                "{name}: drag it on to a knob for it to move that, or click for the list"
            ));
        }
    }

    /// A button with that list, for the tab that is open.
    pub fn adder(&self, desk: &mut Desk<'_, '_>, ui: &mut Ui, from: usize) {
        let id = desk.id_of("connect");
        let resp = desk.lamp(ui, id, "Connect to…", false);
        a11y::button(&resp, format!("{} moves", self.board.sources[from].name));
        egui::Popup::menu(&resp).show(|ui| self.list(desk, ui, from));
        resp.on_hover_text("What this moves: pick it here, or drag the tab on to its knob");
    }

    /// The row of chips, for the sources in `chips`, and the tags under it, in
    /// at least `rows` rows. Returns the slot whose tag the pointer is on, for
    /// the arc to light up in the next frame.
    pub fn strip(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        width: f32,
        chips: &[usize],
        rows: usize,
    ) -> Option<u32> {
        self.strip_within(desk, ui, width, chips, rows..=usize::MAX)
    }

    /// The same in so many rows and no more, for a window that has the slots as
    /// a list too: what there is no room for is only counted.
    pub fn strip_within(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        width: f32,
        chips: &[usize],
        rows: std::ops::RangeInclusive<usize>,
    ) -> Option<u32> {
        let row = Rect::from_min_size(ui.cursor().min, vec2(width, CHIP));
        self.chips(desk, ui, row, chips);
        let from = row.min + vec2(0.0, CHIPS);
        let hint = "Drag one of these on to a knob, and it moves it.";
        self.tags(desk, ui, width, (from, from.x), hint, rows, CHIPS)
    }

    /// The chips, each so wide, and the tags after them in the same row and as
    /// many more under it as `rows` says: for a window that has most of what
    /// moves things as [`tabs`](Self::tabs), and few left for here.
    pub fn strip_beside(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        width: f32,
        (chips, each): (&[usize], f32),
        rows: std::ops::RangeInclusive<usize>,
    ) -> Option<u32> {
        let from = ui.cursor().min;
        let wide = chips.len() as f32 * (each + APART) - APART;
        self.chips(desk, ui, Rect::from_min_size(from, vec2(wide, CHIP)), chips);
        let after = from + vec2(wide + 8.0, 0.0);
        let hint = "Drag one of these, or a tab, on to a knob for it to move that.";
        self.tags(desk, ui, width, (after, from.x), hint, rows, 0.0)
    }

    /// A tag for every slot in use, the first at `from` and each row after it
    /// from `left`, and under `high` that is there already.
    #[allow(clippy::too_many_arguments)]
    fn tags(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        width: f32,
        (from, left): (Pos2, f32),
        hint: &str,
        rows: std::ops::RangeInclusive<usize>,
        high: f32,
    ) -> Option<u32> {
        self.hand(desk, ui);
        let mut lit = None;
        let mut room = Room {
            at: from,
            across: left..=left + width,
            rows: 1,
            most: *rows.end(),
            left_out: 0,
        };
        let tags: Vec<&Wire> = self.all.iter().filter(|c| c.slot.is_some()).collect();
        for c in &tags {
            lit = self.tag(desk, ui, &mut room, c).or(lit);
        }
        let at = room.at;
        if room.left_out > 0 {
            let text = format!("and {} more", room.left_out);
            let at = pos2(left + width - 2.0, at.y + 0.5 * CHIP);
            let ink = theme::text_dim();
            small(ui.painter(), at, Align2::RIGHT_CENTER, &text, ink);
        }
        if tags.is_empty() {
            let text = format!("{hint} Up to {} at once.", self.board.slots);
            let at = pos2(from.x + 2.0, at.y + 9.0);
            small(
                ui.painter(),
                at,
                Align2::LEFT_CENTER,
                &text,
                theme::text_dim(),
            );
        }
        let high = high + ROW * room.rows.max(*rows.start()) as f32;
        ui.allocate_exact_size(vec2(width, high), Sense::hover());
        lit
    }

    /// Something that can be dragged on to a knob, filled as far as it is up.
    /// `open` is that it is the tab of what is shown.
    fn chip(
        &self,
        desk: &Desk<'_, '_>,
        ui: &mut Ui,
        chip: Rect,
        from: usize,
        open: bool,
    ) -> Response {
        let source = &self.board.sources[from];
        let id = desk.id_of(("chip", from));
        let resp = ui.interact(chip, id, Sense::click_and_drag());
        let (tint, p) = (colour(from), ui.painter());
        let lit = open || resp.hovered() || resp.dragged();
        let edge = tint.gamma_multiply(if lit { 1.0 } else { 0.6 });
        let fill = match lit {
            true => theme::row_focus(),
            false => theme::slot(),
        };
        let round = CornerRadius::same(4);
        let line = Stroke::new(if open { 1.8 } else { 1.0 }, edge);
        p.rect(chip, round, fill, line, StrokeKind::Inside);
        // As much of it filled as the thing is up, from the middle if it goes
        // down as well.
        if let Some(v) = self.at(from).filter(|v| v.abs() > 0.01) {
            let well = chip.shrink(1.0);
            let part = |v: f32| well.min.x + well.width() * v.clamp(0.0, 1.0);
            let (a, b) = match source.both_ways {
                true => (part(0.5), part(0.5 + 0.5 * v)),
                false => (well.min.x, part(v)),
            };
            let fill = Rect::from_x_y_ranges(a.min(b)..=a.max(b), well.y_range());
            p.rect_filled(fill, CornerRadius::same(2), tint.gamma_multiply(0.35));
        }
        let middle = chip.center();
        let ink = theme::text();
        small(p, middle, Align2::CENTER_CENTER, &source.short, ink);
        if resp.drag_started() {
            let whose = desk.instance.id;
            resp.dnd_set_drag_payload(Carried { whose, from });
        }
        resp
    }

    /// The chip that is being carried, under the pointer.
    fn hand(&self, desk: &Desk<'_, '_>, ui: &Ui) {
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let (Some(from), Some(at)) = (self.carried(desk, ui), pointer) else {
            return;
        };
        let over = egui::LayerId::new(egui::Order::Tooltip, desk.id_of("carried"));
        let p = ui.ctx().layer_painter(over);
        let tint = colour(from);
        p.circle(at, 6.0, tint.gamma_multiply(0.6), Stroke::new(1.5, tint));
        let text = &self.board.sources[from].short;
        let at = at + vec2(10.0, 0.0);
        small(&p, at, Align2::LEFT_CENTER, text, theme::text());
    }

    /// One wire's tag, in the row there is or the next, if there is room. The slot, if the pointer is on
    /// it.
    fn tag(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        room: &mut Room,
        wire: &Wire,
    ) -> Option<u32> {
        let n = wire.slot?;
        let (b, dest) = (self.board, self.dest(wire.to));
        let source = &b.sources[wire.from].short;
        let font = FontId::proportional(VALUE);
        let lay = |text: String, colour| ui.painter().layout_no_wrap(text, font.clone(), colour);
        let text = lay(format!("{source} → {}", brief(dest)), theme::text());
        // Room for the longest there is, so that nothing moves as it is turned.
        let wide = 12.0 + text.size().x + 8.0 + 46.0 + 16.0;
        let tag = room.take(wide)?;
        let knob = b.amount(n);
        let hand = Rect::from_min_max(tag.min, tag.max - vec2(16.0, 0.0));
        let resp = ui.interact(hand, desk.id(knob), Sense::click_and_drag());
        let value = desk.value(knob);
        a11y::slider(&resp, &desk.info(knob).name, value.into());
        let shown = desk.turn(ui, &resp, knob, value);
        desk.menu(&resp, knob, Unit::Percent);
        let over = resp.hovered() || resp.dragged();
        let fill = if over {
            theme::row_focus()
        } else {
            theme::slot()
        };
        let p = ui.painter();
        let line = Stroke::new(1.0, theme::grid_bar());
        p.rect(tag, CornerRadius::same(4), fill, line, StrokeKind::Inside);
        p.circle_filled(tag.left_center() + vec2(7.0, 0.0), 2.5, colour(wire.from));
        let mid = |g: &egui::Galley| tag.center().y - g.size().y * 0.5;
        p.galley(pos2(tag.min.x + 12.0, mid(&text)), text, theme::text());
        let said = dest.say(dest.reach(shown));
        let amount = p.layout_no_wrap(said, font.clone(), desk.accent);
        let left = hand.max.x - amount.size().x - 2.0;
        p.galley(pos2(left, mid(&amount)), amount, desk.accent);

        let out = Rect::from_min_max(pos2(hand.max.x, tag.min.y), tag.max);
        let away = ui.interact(out, desk.id_of(("unplug", n)), Sense::click());
        let name = &b.sources[wire.from].name;
        a11y::button(&away, format!("Disconnect {name} from {}", dest.name));
        let ink = match away.hovered() {
            true => theme::text(),
            false => theme::text_dim(),
        };
        small(ui.painter(), out.center(), Align2::CENTER_CENTER, "×", ink);
        if away.clicked() {
            desk.set(&b.nothing(n));
        }
        resp.on_hover_text("How far: drag it up or down");
        over.then_some(n)
    }
}

/// `n` chips across a row, as wide as there is room for.
fn side_by_side(row: Rect, n: usize) -> impl Iterator<Item = Rect> {
    let gaps = APART * n.saturating_sub(1) as f32;
    let wide = (row.width() - gaps) / n.max(1) as f32;
    (0..n).map(move |k| {
        let left = row.min + vec2(k as f32 * (wide + APART), 0.0);
        Rect::from_min_size(left, vec2(wide, row.height()))
    })
}

/// Where the next tag goes.
struct Room {
    at: Pos2,
    across: std::ops::RangeInclusive<f32>,
    rows: usize,
    most: usize,
    /// How many there was no room for.
    left_out: usize,
}

impl Room {
    fn take(&mut self, wide: f32) -> Option<Rect> {
        /// What the count of those left out needs at the end of the last row.
        const COUNT: f32 = 64.0;
        let last = self.rows == self.most;
        let end = self.across.end() - if last { COUNT } else { 0.0 };
        let left = *self.across.start();
        if self.at.x + wide > end && self.at.x > left {
            if last {
                self.left_out += 1;
                return None;
            }
            self.at = pos2(left, self.at.y + ROW);
            self.rows += 1;
        }
        let tag = Rect::from_min_size(self.at, vec2(wide, CHIP));
        self.at.x += wide + APART;
        Some(tag)
    }
}

/// What a tag calls something: `Op 3 level` for `Operator 3: Level`, and `7 on 4`
/// for `7 → 4`, since a tag has an arrow of its own.
fn brief(dest: &Dest) -> String {
    match dest.name.split_once(": ") {
        Some((what, which)) => {
            let what = what.replace("Operator", "Op").replace("Oscillator", "Osc");
            format!("{what} {}", which.to_lowercase())
        }
        None => dest.name.replace(" → ", " on "),
    }
}
