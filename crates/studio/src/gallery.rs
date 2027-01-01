//! **A list of things that can be heard**, as rows of text or as tiles with
//! pictures — the body of every browser in the sidebar.
//!
//! It knows nothing about files. Whoever draws one says how many things there
//! are and describes the ones on screen, a [`Cell`] each, and is told what was
//! [`Asked`] of them by number. So a folder of five thousand samples costs a
//! frame what thirty do, and a list of loops that are not files at all is the
//! same widget.
//!
//! # Hearing one
//!
//! - **A click** plays it, and a click on the one playing stops it.
//! - **With autoplay on**, resting the pointer on one plays it, and moving off
//!   stops it. It has to rest a moment ([`DWELL`]): crossing a list on the way
//!   to something else should not be noisy. Clicking one that is playing
//!   because the pointer is there keeps it playing after the pointer leaves.
//! - **A double-click** uses it — opens the project, puts the sample on the
//!   selected track — and **a drag** carries it.
//!
//! # With the keyboard
//!
//! A list that was clicked has the keyboard until something else is: the
//! arrows move through it (and play, with autoplay on), Enter uses the one
//! that is marked, Shift+Enter plays or stops it, Escape hands the keyboard
//! back. **Space is still the transport**, because hearing a loop against the
//! song is half of what this is for, and that takes a song that is playing.

use std::borrow::Cow;
use std::sync::Arc;

use applause_session::thumbs::Picture;
use applause_session::{Previewing, Sound, Stage};
use egui::{pos2, vec2, Align2, FontId, Id, Key, Modifiers, Rect, RichText, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::clicks::Twice as _;
use crate::sidebar::Dragged;
use crate::{theme, thumb};

/// How long the pointer rests on something before autoplay plays it, in
/// seconds.
pub const DWELL: f64 = 0.18;
/// A row of the text view.
const ROW: f32 = 19.0;
/// The name under a tile's picture.
const CAPTION: f32 = 17.0;
/// Kept clear on the right for the scroll bar, which floats over the list.
const BAR: f32 = 8.0;
/// The room for what kind of file a row is, after how long it is, so that both
/// are in columns.
const KIND: f32 = 27.0;
/// Between tiles.
const GAP: f32 = 6.0;
/// The picture that pops up beside a row.
const POPUP: egui::Vec2 = vec2(300.0, 96.0);

/// How the things are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    /// A line of text each, with a picture beside the one under the pointer.
    #[default]
    Rows,
    /// A picture each, two or three across.
    Tiles,
    /// The same, as wide as the list.
    Large,
}

impl View {
    /// The next one round, which is what the button does.
    pub fn next(self) -> Self {
        match self {
            View::Rows => View::Tiles,
            View::Tiles => View::Large,
            View::Large => View::Rows,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            View::Rows => "List",
            View::Tiles => "Tiles",
            View::Large => "Large",
        }
    }

    /// How many across, and how big each is, in a list `w` wide.
    fn grid(self, w: f32) -> (usize, egui::Vec2) {
        let least = match self {
            View::Rows => return (1, vec2(w, ROW)),
            View::Tiles => 96.0,
            View::Large => 190.0,
        };
        let across = (((w + GAP) / (least + GAP)) as usize).max(1);
        let wide = (w - GAP * (across - 1) as f32) / across as f32;
        (across, vec2(wide, (wide * 0.5).min(120.0) + CAPTION))
    }
}

/// One thing in the list.
#[derive(Clone, Debug)]
pub struct Cell {
    /// Which it is, whatever its place in the list.
    pub id: Id,
    pub name: String,
    /// Something dim on the right: how long it is, when it was made.
    pub note: String,
    /// What kind of file it is, in a few capitals, or nothing where that goes
    /// without saying. Of a recording in a SoundFont, its key.
    pub kind: Cow<'static, str>,
    /// What else there is to say, under the larger picture.
    pub more: String,
    /// A place to go into, rather than a thing to use.
    pub folder: bool,
    /// Something to play notes on, which a picture of a few keys tells from a
    /// recording.
    pub is_instrument: bool,
    /// What a click plays. `None` for what has no sound.
    pub sound: Option<Sound>,
    /// What a drag carries.
    pub drag: Option<Dragged>,
    /// Whether it is one of the starred. `None` for what cannot be.
    pub star: Option<bool>,
    /// `None` while it is being made.
    pub picture: Option<Arc<Picture>>,
}

impl Cell {
    /// A folder called `name`.
    pub fn folder(id: Id, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            note: String::new(),
            kind: "".into(),
            more: String::new(),
            folder: true,
            is_instrument: false,
            sound: None,
            drag: None,
            star: None,
            picture: None,
        }
    }
}

/// How this frame's list is to be.
pub struct Look<'a> {
    pub view: View,
    /// Play what the pointer rests on, and what the arrows reach.
    pub autoplay: bool,
    /// Play what the arrow keys come to, whatever Autoplay says.
    pub steps: bool,
    /// What is being heard, from [`applause_session::Session::previewing`].
    pub now: Option<&'a Previewing>,
    /// What to say if there is nothing in it.
    pub empty: &'a str,
    /// The rows of the menu that a right click opens, or none for no menu.
    pub verbs: &'a dyn Fn(usize) -> &'static [&'static str],
    /// What is open in a window beside the list. Pointing at it does not bring
    /// up the larger picture, which would only cover a better one.
    pub open: Option<Id>,
}

/// What was asked of something in the list.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// Use it: what dropping it on the selected track would do. For a folder,
    /// go into it.
    Use(usize),
    /// Let it be heard, instead of whatever is.
    Play(Sound),
    /// Stop whatever is.
    Stop,
    /// Star it, or take its star away.
    Star(usize),
    /// Which of [`Look::verbs`] was chosen from its menu.
    Verb(usize, usize),
}

/// What a list remembers between frames.
#[derive(Clone, Debug, Default)]
pub struct Gallery {
    /// The one that is marked: the last clicked, or where the arrows got to.
    pub at: Option<usize>,
    /// Whether the arrows and Enter are this list's.
    pub keys: bool,
    /// Keys pressed since it was last drawn.
    pressed: Vec<(Key, bool)>,
    /// What the pointer is resting on, and since when.
    over: Option<(Id, f64)>,
    /// What is playing only because the pointer is on it.
    by_hover: Option<(Id, Sound)>,
    /// What was stopped with the pointer still on it, so that resting there is
    /// not asking again.
    hushed: Option<Id>,
    /// Bring the marked one into view.
    reveal: bool,
    /// Go to the top, whatever is marked.
    to_top: bool,
}

impl Gallery {
    /// The list is another list now.
    pub fn reset(&mut self) {
        *self = Self {
            keys: self.keys,
            ..Self::default()
        };
    }

    /// Go to the top of the list.
    pub fn top(&mut self) {
        self.to_top = true;
    }

    /// Whether what is heard is so only because the pointer rests on it.
    pub fn by_hover(&self) -> bool {
        self.by_hover.is_some()
    }

    /// What the pointer was resting on in the last frame.
    pub fn pointed(&self) -> Option<Id> {
        self.over.map(|(id, _)| id)
    }

    /// Take the keys that are this list's out of `ctx`, before anything else
    /// sees them. To be called ahead of the shortcuts, and only when nothing
    /// is being typed into.
    pub fn take_keys(&mut self, ctx: &egui::Context) {
        if !self.keys {
            return;
        }
        const MOVES: [Key; 8] = [
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
        ];
        ctx.input_mut(|i| {
            for key in MOVES {
                for _ in 0..i.count_and_consume_key(Modifiers::NONE, key) {
                    self.pressed.push((key, false));
                }
            }
            // Shifted first: an unshifted match ignores extra modifiers.
            for (mods, shift) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
                if i.consume_key(mods, Key::Enter) {
                    self.pressed.push((Key::Enter, shift));
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                self.keys = false;
            }
        });
    }

    /// Draw it, filling what is left of `ui`. `cell` describes the thing of a
    /// given number, and is asked only about those on screen and the one the
    /// keyboard reaches.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        salt: &str,
        look: Look<'_>,
        count: usize,
        cell: &mut dyn FnMut(usize) -> Cell,
    ) -> Vec<Asked> {
        let mut out = Vec::new();
        if count == 0 {
            ui.label(RichText::new(look.empty).color(theme::text_dim()));
        }
        self.at = self.at.filter(|&i| i < count);
        let area = ui.available_rect_before_wrap();
        // A click anywhere else takes the keyboard with it.
        let pressed_at = ui.input(|i| match i.pointer.any_pressed() {
            true => i.pointer.interact_pos(),
            false => None,
        });
        if pressed_at.is_some_and(|p| !area.contains(p)) {
            self.keys = false;
        }

        let mut hovered = None;
        egui::ScrollArea::vertical()
            .id_salt(("gallery", salt))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, seen| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let (across, size) = look.view.grid(ui.available_width() - BAR);
                let pitch = match look.view {
                    View::Rows => size,
                    _ => size + vec2(GAP, GAP),
                };
                let rows = count.div_ceil(across);
                let origin = ui.max_rect().min;
                ui.set_height(rows as f32 * pitch.y);
                let place = |i: usize| {
                    let at = vec2((i % across) as f32 * pitch.x, (i / across) as f32 * pitch.y);
                    Rect::from_min_size(origin + at, size)
                };

                self.steer(
                    &look,
                    across,
                    (seen.height() / pitch.y) as usize,
                    count,
                    cell,
                    &mut out,
                );
                if std::mem::take(&mut self.to_top) {
                    ui.scroll_to_rect(Rect::from_min_size(origin, size), Some(egui::Align::TOP));
                }
                if std::mem::take(&mut self.reveal) {
                    if let Some(i) = self.at {
                        ui.scroll_to_rect(place(i), None);
                    }
                }

                let first = (seen.min.y / pitch.y).floor().max(0.0) as usize;
                let last = (seen.max.y / pitch.y).ceil().max(0.0) as usize;
                for i in first * across..(last * across).min(count) {
                    let c = cell(i);
                    let resp = self.one(ui, &look, place(i), i, &c, &mut out);
                    if resp.hovered() && !resp.dragged() {
                        let rect = resp.rect;
                        if look.view != View::Rows && !c.folder {
                            // Its picture is there already, and its name may
                            // be cut short.
                            resp.on_hover_text(format!("{}\n{}", c.name, facts(&c)));
                        }
                        hovered = Some((c, rect));
                    }
                }
            });
        self.listen(ui, &look, hovered.as_ref().map(|(c, _)| c), &mut out);
        if let (Some((c, row)), View::Rows) = (&hovered, look.view) {
            if !c.folder && look.open != Some(c.id) && !ui.input(|i| i.pointer.any_down()) {
                beside(ui, &look, c, pos2(area.right(), row.center().y));
            }
        }
        out
    }

    /// Do what the keys pressed since the last frame say.
    fn steer(
        &mut self,
        look: &Look<'_>,
        across: usize,
        page: usize,
        count: usize,
        cell: &mut dyn FnMut(usize) -> Cell,
        out: &mut Vec<Asked>,
    ) {
        for (key, shift) in std::mem::take(&mut self.pressed) {
            if count == 0 {
                continue;
            }
            let was = self.at;
            let last = count - 1;
            let to = match (key, was) {
                (Key::Enter, _) => {
                    let Some(i) = was else { continue };
                    let c = cell(i);
                    match (shift, &c.sound) {
                        (false, _) => out.push(Asked::Use(i)),
                        (true, Some(s)) if heard(look.now, s) => out.push(Asked::Stop),
                        (true, Some(s)) => out.push(Asked::Play(s.clone())),
                        (true, None) => {}
                    }
                    continue;
                }
                (Key::Home, _) => 0,
                (Key::End, _) => last,
                // From nowhere, every arrow arrives at the top.
                (_, None) => 0,
                (Key::ArrowUp, Some(i)) => i.saturating_sub(across),
                (Key::ArrowDown, Some(i)) => i + across,
                (Key::ArrowLeft, Some(i)) if across > 1 => i.saturating_sub(1),
                (Key::ArrowRight, Some(i)) if across > 1 => i + 1,
                (Key::PageUp, Some(i)) => i.saturating_sub(across * page.max(1)),
                (Key::PageDown, Some(i)) => i + across * page.max(1),
                (_, Some(i)) => i,
            }
            .min(last);
            if was == Some(to) {
                continue;
            }
            (self.at, self.reveal) = (Some(to), true);
            if look.autoplay || look.steps {
                self.by_hover = None;
                match cell(to).sound {
                    Some(s) => out.push(Asked::Play(s)),
                    None => out.push(Asked::Stop),
                }
            }
        }
    }

    /// Autoplay: what the pointer being where it is means.
    fn listen(&mut self, ui: &Ui, look: &Look<'_>, hovered: Option<&Cell>, out: &mut Vec<Asked>) {
        let now = ui.input(|i| i.time);
        let on = hovered.map(|c| c.id);
        if self.hushed.is_some() && self.hushed != on {
            self.hushed = None;
        }
        // Left — or autoplay was turned off with something playing.
        if let Some((id, sound)) = &self.by_hover {
            if Some(*id) != on || !look.autoplay {
                if heard(look.now, sound) {
                    out.push(Asked::Stop);
                }
                self.by_hover = None;
            }
        }
        let Some(c) = hovered else {
            self.over = None;
            return;
        };
        if self.over.is_none_or(|(id, _)| id != c.id) {
            self.over = Some((c.id, now));
        }
        let Some(sound) = &c.sound else { return };
        let waiting = look.autoplay
            && self.hushed != Some(c.id)
            && self.by_hover.is_none()
            && !heard(look.now, sound)
            && !ui.input(|i| i.pointer.any_down());
        if !waiting {
            return;
        }
        let rested = now - self.over.map_or(now, |(_, t)| t);
        if rested >= DWELL {
            self.by_hover = Some((c.id, sound.clone()));
            // Played out, it is not played again until the pointer comes back.
            self.hushed = Some(c.id);
            out.push(Asked::Play(sound.clone()));
        } else {
            let left = std::time::Duration::from_secs_f64(DWELL - rested);
            ui.ctx().request_repaint_after(left);
        }
    }

    /// One thing: its drawing, and what is done to it.
    fn one(
        &mut self,
        ui: &mut Ui,
        look: &Look<'_>,
        rect: Rect,
        i: usize,
        c: &Cell,
        out: &mut Vec<Asked>,
    ) -> egui::Response {
        let sense = match c.drag {
            Some(_) => Sense::click_and_drag(),
            None => Sense::click(),
        };
        let resp = ui.interact(rect, c.id, sense);
        let label = match (&c.drag, c.folder) {
            (_, true) => format!("{}/", c.name),
            (Some(d), _) => format!("Browse {}", d.name()),
            (None, _) => format!("Browse {}", c.name),
        };
        crate::a11y::button(&resp, label);

        let playing = c.sound.as_ref().and_then(|s| progress(look.now, s));
        let marked = self.at == Some(i);
        let p = ui.painter();
        let back = match (marked, resp.hovered() || resp.dragged()) {
            (true, _) => Some(if self.keys { 0.32 } else { 0.18 }),
            (false, true) => Some(0.10),
            (false, false) => None,
        };
        if let Some(strength) = back {
            p.rect_filled(rect, 2.0, theme::selected().gamma_multiply(strength));
        }
        match look.view {
            View::Rows => row(ui, rect, c, playing),
            _ => tile(ui, rect, c, playing),
        }
        let star = star_place(look.view, rect);
        let on_star = c.star.is_some() && resp.hover_pos().is_some_and(|p| star.contains(p));
        match c.star {
            Some(true) => draw_star(p, star, theme::marker(), true),
            Some(false) if resp.hovered() => draw_star(p, star, theme::text_dim(), on_star),
            // A folder's is always there, faintly: it is where to click to have
            // the folder at hand, and nobody looks for what they cannot see.
            Some(false) if c.folder => {
                draw_star(p, star, theme::text_dim().gamma_multiply(0.45), false)
            }
            _ => {}
        }
        if marked && self.keys {
            let edge = Stroke::new(1.0, theme::selected());
            p.rect_stroke(rect, 2.0, edge, egui::StrokeKind::Inside);
        }

        let verbs = (look.verbs)(i);
        if !verbs.is_empty() {
            resp.context_menu(|ui| {
                for (n, verb) in verbs.iter().enumerate() {
                    if ui.button(*verb).clicked() {
                        self.at = Some(i);
                        out.push(Asked::Verb(i, n));
                        ui.close();
                    }
                }
            });
        }
        if resp.clicked() && on_star {
            out.push(Asked::Star(i));
        } else if resp.clicked() {
            (self.at, self.keys) = (Some(i), true);
            match &c.sound {
                _ if c.folder => out.push(Asked::Use(i)),
                // The second of a double-click: it is being used, not heard.
                _ if resp.twice() => {
                    self.by_hover = None;
                    self.hushed = Some(c.id);
                    out.push(Asked::Stop);
                    out.push(Asked::Use(i));
                }
                // Playing because the pointer is here: now it is meant.
                Some(s) if heard(look.now, s) && self.by_hover.is_some() => self.by_hover = None,
                Some(s) if heard(look.now, s) => {
                    self.hushed = Some(c.id);
                    out.push(Asked::Stop);
                }
                Some(s) => {
                    self.hushed = Some(c.id);
                    out.push(Asked::Play(s.clone()));
                }
                None => {}
            }
        }
        if let Some(drag) = &c.drag {
            resp.dnd_set_drag_payload(drag.clone());
            if resp.dragged() {
                crate::sidebar::carry(ui, c.id, &drag.name());
            }
        }
        resp
    }
}

/// Where the star of something at `rect` is.
fn star_place(view: View, rect: Rect) -> Rect {
    let side = match view {
        View::Rows => rect.height(),
        _ => CAPTION,
    };
    let at = match view {
        View::Rows => pos2(rect.right() - side, rect.top()),
        _ => pos2(rect.right() - side, rect.bottom() - side),
    };
    Rect::from_min_size(at, egui::Vec2::splat(side))
}

/// A star, or the outline of one.
pub(crate) fn draw_star(p: &egui::Painter, rect: Rect, colour: egui::Color32, full: bool) {
    let r = rect.width().min(rect.height()) * 0.32;
    let at = |i: usize| {
        let turn = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
        let r = if i.is_multiple_of(2) { r } else { r * 0.45 };
        rect.center() + vec2(turn.cos(), turn.sin()) * r
    };
    let points: Vec<egui::Pos2> = (0..10).map(at).collect();
    if full {
        // Not convex: five points around a middle that is.
        for i in (0..10).step_by(2) {
            let tip = vec![points[(i + 9) % 10], points[i], points[(i + 1) % 10]];
            p.add(egui::Shape::convex_polygon(tip, colour, Stroke::NONE));
        }
        let middle = (1..10).step_by(2).map(|i| points[i]).collect();
        p.add(egui::Shape::convex_polygon(middle, colour, Stroke::NONE));
    } else {
        p.add(egui::Shape::closed_line(points, Stroke::new(1.0, colour)));
    }
}

/// Whether `sound` is being heard, or about to be.
fn heard(now: Option<&Previewing>, sound: &Sound) -> bool {
    progress(now, sound).is_some()
}

/// How far through `sound` the preview is, if that is what is playing: 0 while
/// it is being read or waits for its bar.
fn progress(now: Option<&Previewing>, sound: &Sound) -> Option<f32> {
    let now = now.filter(|n| n.sound == *sound)?;
    match now.stage {
        Stage::Failed(_) => None,
        Stage::Loading | Stage::Waiting => Some(0.0),
        Stage::Playing => Some(now.position),
    }
}

/// One line of text, cut short to fit, at the left of `rect`. Returns its
/// width.
fn text(ui: &Ui, rect: Rect, what: &str, size: f32, colour: egui::Color32, right: bool) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(
        what.to_owned(),
        FontId::proportional(size),
        colour,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(0.0));
    let galley = ui.painter().layout_job(job);
    let w = galley.size().x;
    let at = match right {
        true => Align2::RIGHT_CENTER.align_size_within_rect(galley.size(), rect),
        false => Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect),
    };
    ui.painter().galley(at.min, galley, colour);
    w
}

fn row(ui: &Ui, rect: Rect, c: &Cell, playing: Option<f32>) {
    let inner = rect.shrink2(vec2(4.0, 0.0));
    let mark = Rect::from_center_size(
        pos2(inner.left() + 5.0, inner.center().y),
        egui::Vec2::splat(9.0),
    );
    if c.folder {
        folder(ui, mark);
    } else if playing.is_some() {
        speaker(ui, mark);
    } else if c.is_instrument {
        keyboard(ui, mark);
    }
    let mut rest = Rect::from_min_max(pos2(mark.right() + 5.0, inner.top()), inner.max);
    if c.star.is_some() {
        rest.max.x -= rect.height() - 4.0;
    }
    if !c.kind.is_empty() {
        let kind = rest.with_min_x(rest.right() - KIND);
        text(ui, kind, &c.kind, 9.0, theme::text_dim(), false);
        rest.max.x = kind.left() - 6.0;
    }
    // The note gets what it needs up to half, and the name what is left.
    let half = Rect::from_min_max(pos2(rest.center().x, rest.top()), rest.max);
    let note = match c.note.is_empty() {
        true => 0.0,
        false => text(ui, half, &c.note, 10.5, theme::text_dim(), true) + 6.0,
    };
    let name = Rect::from_min_max(rest.min, pos2(rest.right() - note, rest.bottom()));
    text(ui, name, &c.name, 12.5, theme::text(), false);
    if let Some(at) = playing {
        let y = rect.bottom() - 1.0;
        let x = rect.left() + rect.width() * at.clamp(0.0, 1.0);
        ui.painter().line_segment(
            [pos2(rect.left(), y), pos2(x, y)],
            Stroke::new(1.5, theme::playhead()),
        );
    }
}

fn tile(ui: &Ui, rect: Rect, c: &Cell, playing: Option<f32>) {
    let split = rect.bottom() - CAPTION;
    let above = Rect::from_min_max(rect.min, pos2(rect.right(), split));
    let p = ui.painter();
    match &c.picture {
        _ if c.folder => {
            p.rect_filled(above, 3.0, theme::void());
            let size = egui::Vec2::splat(above.height() * 0.5);
            folder(ui, Rect::from_center_size(above.center(), size));
        }
        Some(picture) => thumb::paint(p, above, picture, playing),
        None => {
            p.rect_filled(above, 3.0, theme::void());
        }
    }
    if !c.kind.is_empty() {
        label(p, above, &c.kind);
    }
    let mut below = Rect::from_min_max(pos2(rect.left(), split), rect.max).shrink2(vec2(2.0, 0.0));
    if c.star.is_some() {
        below.max.x -= CAPTION - 2.0;
    }
    let note = match c.note.is_empty() || rect.width() < 150.0 {
        true => 0.0,
        false => {
            let half = Rect::from_min_max(pos2(below.center().x, below.top()), below.max);
            text(ui, half, &c.note, 10.0, theme::text_dim(), true) + 6.0
        }
    };
    let name = Rect::from_min_max(below.min, pos2(below.right() - note, below.bottom()));
    text(ui, name, &c.name, 11.0, theme::text(), false);
}

/// What kind of file it is, in the corner of its picture, on enough of a
/// background to be read over whatever is drawn there.
fn label(p: &egui::Painter, picture: Rect, kind: &str) {
    let font = FontId::proportional(8.5);
    let text = p.layout_no_wrap(kind.to_owned(), font, theme::text_dim());
    let size = text.size() + vec2(6.0, 1.0);
    let at = pos2(picture.right() - size.x - 1.0, picture.top() + 1.0);
    let back = Rect::from_min_size(at, size);
    p.rect_filled(back, 2.0, theme::void().gamma_multiply(0.8));
    p.galley(at + vec2(3.0, 0.5), text, theme::text_dim());
}

/// The larger picture, to the right of the list, level with the row.
fn beside(ui: &Ui, look: &Look<'_>, c: &Cell, at: egui::Pos2) {
    let screen = ui.ctx().content_rect().shrink(4.0);
    let size = vec2(POPUP.x + 12.0, POPUP.y + 12.0 + 34.0);
    let left = (at.x + 14.0).min(screen.right() - size.x);
    let top =
        (at.y - size.y * 0.5).clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));
    let rect = Rect::from_min_size(pos2(left, top), size);
    // Painted on a layer of its own rather than put in a popup: there is
    // nothing in it to click, and a popup has to be laid out once before it
    // knows where it goes.
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::new("gallery-beside"));
    let painter = ui.ctx().layer_painter(layer);
    painter.rect_filled(rect, 5.0, theme::row_focus());
    let edge = Stroke::new(1.0, theme::grid_bar());
    painter.rect_stroke(rect, 5.0, edge, egui::StrokeKind::Inside);
    let inner = rect.shrink(6.0);
    let picture = Rect::from_min_size(inner.min, POPUP);
    let playing = c.sound.as_ref().and_then(|s| progress(look.now, s));
    match &c.picture {
        Some(p) => thumb::paint(&painter, picture, p, playing),
        None => drop(painter.rect_filled(picture, 3.0, theme::void())),
    }
    let line = |y: f32, what: &str, size: f32, colour| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            what.to_owned(),
            FontId::proportional(size),
            colour,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(inner.width());
        let galley = painter.layout_job(job);
        painter.galley(pos2(inner.left(), y), galley, colour);
    };
    line(picture.bottom() + 3.0, &c.name, 12.5, theme::text());
    line(picture.bottom() + 19.0, &facts(c), 10.5, theme::text_dim());
}

/// What is known of it: how long, what kind of file and how good, and where it
/// is.
fn facts(c: &Cell) -> String {
    let facts = c.picture.as_ref().map_or_else(String::new, |p| p.facts());
    match (facts.is_empty(), c.more.is_empty()) {
        (_, true) => facts,
        (true, _) => c.more.clone(),
        _ => format!("{facts}, {}", c.more),
    }
}

/// A folder, drawn: the fonts have no picture of one.
fn folder(ui: &Ui, r: Rect) {
    draw_folder(ui.painter(), r, theme::text_dim());
}

/// The same, in any colour.
pub(crate) fn draw_folder(p: &egui::Painter, r: Rect, colour: egui::Color32) {
    let tab = Rect::from_min_max(
        pos2(r.left(), r.top() + r.height() * 0.12),
        pos2(r.left() + r.width() * 0.45, r.top() + r.height() * 0.4),
    );
    let body = Rect::from_min_max(
        pos2(r.left(), r.top() + r.height() * 0.26),
        r.right_bottom(),
    );
    let body = body.with_max_y(r.bottom() - r.height() * 0.08);
    p.rect_filled(tab, r.height() * 0.08, colour);
    p.rect_filled(body, r.height() * 0.08, colour);
}

/// An instrument: three white keys with two black ones between them.
fn keyboard(ui: &Ui, r: Rect) {
    let p = ui.painter();
    p.rect_filled(r, 1.0, theme::text_dim());
    for third in [1.0, 2.0] {
        let x = r.left() + r.width() * third / 3.0;
        let low = pos2(x + 1.0, r.top() + r.height() * 0.6);
        let black = Rect::from_min_max(pos2(x - 1.0, r.top()), low);
        p.rect_filled(black, 0.0, theme::void());
    }
}

/// Something playing: three bars.
fn speaker(ui: &Ui, r: Rect) {
    let w = r.width() / 5.0;
    for (i, h) in [0.5, 1.0, 0.7].into_iter().enumerate() {
        let x = r.left() + (i as f32 * 2.0) * w;
        let bar = Rect::from_min_max(
            pos2(x, r.bottom() - r.height() * h),
            pos2(x + w, r.bottom()),
        );
        ui.painter().rect_filled(bar, 0.0, theme::playhead());
    }
}
