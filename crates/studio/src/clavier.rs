//! **The keyboard under an instrument**: which keys it is being played, and a
//! way to play it.
//!
//! Every instrument's window has one. Its keys light with whatever the
//! instrument is handed, by anybody: the timeline, a keyboard plugged in, a
//! note being drawn, a preview going through the track. The light comes from
//! the audio thread ([`Session::note_key`]) and not from the document, so it is
//! what is played and not what is written; and it is held back by as much as
//! the mix is running late, so that it comes with the sound.
//!
//! # A note shorter than a frame
//!
//! The engine counts how often a key was struck, so one that went down and up
//! between two looks is still seen. It is shown for [`FLASH`] at the least, and
//! every key fades after it is let go: a light that lasted one frame would be
//! there and not be seen.
//!
//! # Playing it
//!
//! A press sounds the key, harder the nearer to its front end it lands, and
//! dragging slides from key to key. It is the same [`Intent::Audition`] as a
//! roll's keyboard: a level, said every frame, so nothing can be left hanging.
//!
//! # Keys that do something else
//!
//! An instrument may have keys under its range that choose how it is played
//! instead of sounding. Its face says which while it is drawn ([`explain`]):
//! they are coloured, the one that was chosen more than the others, and say
//! what they do when the mouse is on them; and the keys that are no note of the
//! instrument are darker.
//!
//! # Drums
//!
//! A track that plays a kit has no use for a keyboard: which key is the snare
//! is the one thing it does not say. It gets a pad for each drum, with the
//! names of the track's own map ([`applause_edit::drums`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Ui};

use applause_edit::drums::Kit;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::track::Track;
use applause_session::{Audition, Key, Session};

use crate::intent::Intent;
use crate::pitch::{is_black, is_c};
use crate::theme;

/// The shortest a struck key is lit, in seconds.
pub const FLASH: f64 = 0.07;
/// How long a key let go takes to go dark.
pub const FADE: f64 = 0.2;
/// The height of the row of keys.
pub const KEYS_H: f32 = 46.0;
/// How wide a white key is.
const WHITE: (f32, f32) = (11.0, 18.0);
/// White keys there are, C-1 to G9.
const WHITES: f32 = 75.0;
const BLACK_H: f32 = 0.6;
const PAD_H: f32 = 21.0;
const PAD_W: f32 = 58.0;
const PAD_GAP: f32 = 2.0;
/// The most rows of pads.
const PAD_ROWS: usize = 3;
/// The view follows the notes out of itself once nothing inside it has been
/// struck for this long, so that a bass line and a tune do not tug at it.
const SETTLE: f64 = 1.0;

/// How one key looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lamp {
    held: bool,
    velocity: u8,
    struck: f64,
    let_go: f64,
}

impl Lamp {
    /// How much of its light is left: 1 while held, then down to 0.
    fn glow(&self, now: f64) -> f32 {
        match (self.velocity, self.held) {
            (0, _) => 0.0,
            (_, true) => 1.0,
            _ => {
                let since = now - self.let_go.max(self.struck + FLASH);
                (1.0 - since / FADE).clamp(0.0, 1.0) as f32
            }
        }
    }

    /// How brightly to draw it: how hard it was struck, and how long ago.
    fn light(&self, now: f64) -> f32 {
        self.glow(now) * (0.35 + 0.65 * f32::from(self.velocity) / 127.0)
    }
}

/// What a key does that is not a note.
#[derive(Clone, PartialEq, Debug)]
pub struct Means {
    pub key: u8,
    pub word: &'static str,
    pub says: &'static str,
    /// It is the one that counts now.
    pub on: bool,
}

/// What an instrument's keys are for.
#[derive(Clone, PartialEq, Debug)]
pub struct Legend {
    pub keys: Vec<Means>,
    /// The lowest and the highest note it has.
    pub range: (u8, u8),
    pub colour: Color32,
}

impl Legend {
    pub(crate) fn of(&self, key: u8) -> Option<&Means> {
        self.keys.iter().find(|m| m.key == key)
    }

    /// The colour of a key at rest.
    pub(crate) fn tint(&self, key: u8, rest: Color32) -> Color32 {
        match self.of(key) {
            Some(m) if m.on => rest.lerp_to_gamma(self.colour, 0.95),
            Some(_) => rest.lerp_to_gamma(self.colour, 0.42),
            None if key < self.range.0 || key > self.range.1 => {
                rest.lerp_to_gamma(theme::void(), 0.45)
            }
            None => rest,
        }
    }
}

fn legend_id(processor: ProcessorId) -> egui::Id {
    egui::Id::new(("what the keys are for", processor.get()))
}

/// What the keys of `processor` are for, until the next frame: said every frame
/// by the face over them.
pub fn explain(ctx: &egui::Context, processor: ProcessorId, legend: Legend) {
    let said = (ctx.cumulative_frame_nr(), Arc::new(legend));
    ctx.data_mut(|d| d.insert_temp(legend_id(processor), said));
}

fn explained(ctx: &egui::Context, processor: ProcessorId) -> Option<Arc<Legend>> {
    let said: Option<(u64, Arc<Legend>)> = ctx.data(|d| d.get_temp(legend_id(processor)));
    let now = ctx.cumulative_frame_nr();
    said.filter(|(at, _)| now - at <= 1).map(|(_, l)| l)
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Struck(u8),
    LetGo,
}

/// Where a keyboard is drawn. An instrument can have both its own editor and
/// the parameters open, and each is as wide as its window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Window,
    Strip,
}

/// Which keys of it are in view in one place.
#[derive(Clone, Copy, Debug)]
struct View {
    /// The leftmost white key, and where that is going.
    left: f32,
    to: f32,
    /// How many there are, as last drawn.
    across: f32,
    /// When something in view was last struck.
    inside: f64,
}

/// The keys of one instrument.
pub struct Board {
    /// What was read last, and whether anything was.
    read: Box<[Key; 128]>,
    stirred: Option<u32>,
    /// What has been played and is not heard yet, with when it will be.
    coming: VecDeque<(f64, u8, Change)>,
    lamps: Box<[Lamp; 128]>,
    /// Not listened to, because too many others are.
    deaf: bool,
    /// One for each [`Place`].
    views: [View; 2],
    moving: bool,
}

/// The white keys below a pitch, counting from C-1.
fn whites_below(pitch: u8) -> f32 {
    const IN: [f32; 12] = [0., 1., 1., 2., 2., 3., 4., 4., 5., 5., 6., 6.];
    f32::from(pitch / 12) * 7.0 + IN[(pitch % 12) as usize]
}

/// The white key this many from C-1.
fn white(n: i32) -> u8 {
    const AT: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    (n.div_euclid(7) * 12 + AT[n.rem_euclid(7) as usize]).clamp(0, 127) as u8
}

/// The pitch in the middle of what a track plays, or middle C.
fn middle(t: &Track) -> u8 {
    let notes = t.clips.iter().flat_map(|c| &c.notes).map(|n| n.pitch);
    let (lo, hi) = notes.fold((127, 0), |(lo, hi), p| (lo.min(p), hi.max(p)));
    match lo <= hi {
        true => ((u16::from(lo) + u16::from(hi)) / 2) as u8,
        false => 60,
    }
}

impl View {
    /// `pitch` was struck: go there if there is nothing going on here.
    fn struck(&mut self, pitch: u8, now: f64) {
        let at = whites_below(pitch);
        if at >= self.to - 0.5 && at + 1.0 <= self.to + self.across + 0.5 {
            self.inside = now;
        } else if now - self.inside > SETTLE {
            // With a little more than the note itself on its far side.
            let to = match at < self.to {
                true => at - 2.0,
                false => at + 3.0 - self.across,
            };
            self.look_at(to.round());
            self.inside = now;
        }
    }

    fn look_at(&mut self, left: f32) {
        self.to = left.clamp(0.0, (WHITES - self.across).max(0.0));
    }

    /// Some of the way there.
    fn glide(&mut self, dt: f32) {
        let step = self.to - self.left;
        self.left = match step.abs() < 0.02 {
            true => self.to,
            false => self.left + step * (1.0 - (-dt * 14.0).exp()),
        };
    }
}

impl Board {
    /// One for an instrument on `t`, open where its notes are.
    fn new(t: &Track) -> Self {
        // As wide as a small window's, until it is drawn and known.
        let across = 23.0;
        let left = (whites_below(middle(t)) - across / 2.0).clamp(0.0, WHITES - across);
        Self {
            read: Box::new([Key::default(); 128]),
            stirred: None,
            coming: VecDeque::new(),
            lamps: Box::new([Lamp::default(); 128]),
            deaf: false,
            views: [View {
                left: left.round(),
                to: left.round(),
                across,
                inside: f64::NEG_INFINITY,
            }; 2],
            moving: false,
        }
    }

    /// Take in what `session` says of `processor`'s keys, and show what has
    /// been heard by `now`.
    fn update(&mut self, session: &Session, processor: ProcessorId, now: f64, dt: f32) {
        self.deaf = !session.watches_notes(processor);
        let stirred = session.notes_stirred(processor);
        if self.stirred != Some(stirred) {
            let late = session.notes_late();
            for pitch in 0..128u8 {
                let key = session.note_key(processor, pitch);
                let was = std::mem::replace(&mut self.read[pitch as usize], key);
                // What went on before this window was open is not news, but what
                // is held is.
                let first = self.stirred.is_none();
                let struck = match first {
                    true => key.held,
                    false => key.strikes != was.strikes,
                };
                if struck {
                    self.coming
                        .push_back((now + late, pitch, Change::Struck(key.velocity)));
                }
                if !key.held && (struck || was.held) {
                    self.coming.push_back((now + late, pitch, Change::LetGo));
                }
            }
            self.stirred = Some(stirred);
        }
        while let Some((due, pitch, change)) = self.coming.front().copied() {
            if due > now {
                break;
            }
            self.coming.pop_front();
            self.change(pitch, change, now);
        }
        self.views.iter_mut().for_each(|v| v.glide(dt));
        self.moving = self.views.iter().any(|v| v.left != v.to)
            || !self.coming.is_empty()
            || self.lamps.iter().any(|l| !l.held && l.glow(now) > 0.0);
    }

    fn change(&mut self, pitch: u8, change: Change, now: f64) {
        let lamp = &mut self.lamps[pitch as usize];
        match change {
            Change::LetGo => {
                lamp.held = false;
                lamp.let_go = now;
            }
            Change::Struck(velocity) => {
                *lamp = Lamp {
                    held: true,
                    velocity: velocity.max(1),
                    struck: now,
                    let_go: now,
                };
                self.views.iter_mut().for_each(|v| v.struck(pitch, now));
            }
        }
    }

    /// The keys that are lit, for a test or a screen reader.
    fn lit(&self, now: f64) -> Vec<u8> {
        (0..128u8)
            .filter(|p| self.lamps[*p as usize].glow(now) > 0.0)
            .collect()
    }
}

/// The keyboards of every open window. View state: filled in once a frame by
/// [`App::listen`](crate::App).
#[derive(Default)]
pub struct Boards {
    open: BTreeMap<ProcessorId, Board>,
    last: Option<f64>,
}

impl Boards {
    /// These are the instruments whose windows are open: watch them and no
    /// others, and bring their keys up to `now`.
    pub fn keep(&mut self, session: &mut Session, open: &[ProcessorId], now: f64) {
        session.watch_notes(open);
        let dt = (self.last).map_or(0.0, |last| (now - last).clamp(0.0, 0.25) as f32);
        self.last = Some(now);
        self.open.retain(|p, _| open.contains(p));
        for p in open {
            if !self.open.contains_key(p) {
                let mut tracks = session.document().tracks.iter();
                let on = tracks.find(|t| t.instrument.as_ref().is_some_and(|i| i.id == *p));
                if let Some(t) = on {
                    self.open.insert(*p, Board::new(t));
                }
            }
        }
        for (p, board) in &mut self.open {
            board.update(session, *p, now, dt);
        }
    }

    /// Whether any is on the move: a key going dark, or a note not heard yet. A
    /// key that is simply held is not.
    pub fn moving(&self) -> bool {
        self.open.values().any(|b| b.moving)
    }

    /// The keys of `processor` that are lit.
    pub fn lit(&self, processor: ProcessorId) -> Vec<u8> {
        let now = self.last.unwrap_or(0.0);
        self.open
            .get(&processor)
            .map_or_else(Vec::new, |b| b.lit(now))
    }

    /// How brightly each key of `processor` is lit, for a keyboard that is
    /// somebody else's to draw. `None` if it is not being listened to.
    pub fn lights(&self, processor: ProcessorId) -> Option<[f32; 128]> {
        let now = self.last.unwrap_or(0.0);
        let board = self.open.get(&processor).filter(|b| !b.deaf)?;
        Some(std::array::from_fn(|p| board.lamps[p].light(now)))
    }

    /// Whether any keyboard is being kept.
    pub fn any(&self) -> bool {
        !self.open.is_empty()
    }

    /// The same of one instrument, and everything else that changes how its keys
    /// look: which are held.
    pub fn look(&self, processor: ProcessorId) -> (bool, u128) {
        self.open.get(&processor).map_or((false, 0), |b| {
            let held = (0..128).filter(|p| b.lamps[*p].held);
            (b.moving, held.fold(0, |all, p| all | 1 << p))
        })
    }

    /// Draw the keys or the pads of `processor`, as wide as there is room, and
    /// sound what is pressed. Nothing for what is not an instrument.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        place: Place,
        processor: ProcessorId,
        track: TrackId,
        kit: Option<&Kit>,
    ) -> Vec<Intent> {
        let now = self.last.unwrap_or(0.0);
        let Some(board) = self.open.get_mut(&processor) else {
            return Vec::new();
        };
        let pads: Vec<Pad> = kit
            .iter()
            .flat_map(|k| &k.lanes)
            .filter(|l| l.track == track && l.shows(false))
            .map(|l| (l.note, l.name.as_str()))
            .collect();
        let pressed = match pads.is_empty() {
            true => {
                let legend = explained(ui.ctx(), processor);
                keys(ui, board, place, now, legend.as_deref())
            }
            false => drums(ui, board, &pads, now),
        };
        let sound = |(pitch, velocity)| Audition {
            track,
            pitch,
            velocity,
            channel: 0,
        };
        pressed
            .map(|p| Intent::Audition(sound(p)))
            .into_iter()
            .collect()
    }
}

/// How high [`Boards::show`] is in `width`: for a window that has to know
/// before it is drawn.
pub fn height(track: TrackId, kit: Option<&Kit>, width: f32) -> f32 {
    let pads = kit.map_or(0, |k| {
        let mine = k.lanes.iter().filter(|l| l.track == track);
        mine.filter(|l| l.shows(false)).count()
    });
    match pads {
        0 => KEYS_H,
        n => {
            let (_, rows) = grid(n, width);
            rows as f32 * (PAD_H + PAD_GAP) - PAD_GAP
        }
    }
}

type Pad<'a> = (u8, &'a str);

/// Where a press is, if this is being pressed.
fn pressed(ui: &Ui, resp: &egui::Response) -> Option<Pos2> {
    let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    down.then(|| resp.interact_pointer_pos()).flatten()
}

/// How hard a press this far down something strikes it.
fn touch(at: f32) -> f32 {
    0.3 + 0.7 * at.clamp(0.0, 1.0)
}

/// What a screen reader, a test and a script know it by.
fn name(resp: &egui::Response, what: &str, board: &Board, now: f64) {
    resp.widget_info(|| {
        let names = board.lit(now).into_iter().map(note_name);
        let lit = names.collect::<Vec<_>>().join(" ");
        let label = match (board.deaf, lit.is_empty()) {
            (true, _) => format!("{what}, not listening"),
            (false, true) => what.into(),
            (false, false) => format!("{what}, playing {lit}"),
        };
        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, label)
    });
}

fn note_name(pitch: u8) -> String {
    applause_edit::ops::notes::pitch_name(pitch)
}

const DEAF: &str = "Its keys do not light: too many other instruments are being watched";

fn keys(
    ui: &mut Ui,
    board: &mut Board,
    place: Place,
    now: f64,
    legend: Option<&Legend>,
) -> Option<(u8, f32)> {
    let room = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(room, KEYS_H), Sense::click_and_drag());
    // A whole number of them, as near to a seventy-fifth of the row as can be
    // played.
    let across = (room / (room / WHITES).clamp(WHITE.0, WHITE.1))
        .floor()
        .clamp(1.0, WHITES);
    let w = (room / across).min(WHITE.1);
    name(&resp, "Keyboard", board, now);
    let view = &mut board.views[place as usize];
    if across != view.across {
        // About the same middle.
        let middle = view.to + view.across / 2.0;
        view.across = across;
        view.look_at((middle - across / 2.0).round());
        view.left = view.to;
    }
    if resp.hovered() && across < WHITES {
        let wheel = ui.input(|i| i.smooth_scroll_delta());
        let by = match wheel.x.abs() > wheel.y.abs() {
            true => wheel.x,
            false => wheel.y,
        };
        if by != 0.0 {
            view.look_at(view.to - by / w);
            view.left = view.to;
        }
    }
    let view = *view;
    let origin = rect.min.x - view.left * w;
    let black = |pitch: u8| {
        let x = origin + whites_below(pitch) * w;
        let half = w * 0.3;
        Rect::from_min_max(
            pos2(x - half, rect.min.y),
            pos2(x + half, rect.min.y + KEYS_H * BLACK_H),
        )
    };
    let here = pressed(ui, &resp).filter(|at| rect.expand(6.0).contains(*at));
    let under = |at: Pos2| {
        let near = white(((at.x - origin) / w).floor() as i32);
        let sharps = [near.saturating_sub(1), (near + 1).min(127)];
        let mut sharps = sharps.into_iter().filter(|p| is_black(*p));
        match sharps.find(|p| black(*p).contains(at)) {
            Some(p) => (p, touch((at.y - rect.min.y) / (KEYS_H * BLACK_H))),
            None => (near, touch((at.y - rect.min.y) / KEYS_H)),
        }
    };
    let struck = here.map(under);
    let tint = |key: u8, rest: Color32| legend.map_or(rest, |l| l.tint(key, rest));

    let p = ui.painter_at(rect);
    let glow = |pitch: u8| match board.deaf {
        true => 0.0,
        false => board.lamps[pitch as usize].light(now),
    };
    p.rect_filled(rect, 2.0, theme::void());
    let first = view.left.floor() as i32;
    let last = (view.left + across).ceil() as i32;
    for n in first..=last.min(WHITES as i32 - 1) {
        let pitch = white(n);
        let x = origin + n as f32 * w;
        let key = Rect::from_min_max(pos2(x + 0.5, rect.min.y), pos2(x + w - 0.5, rect.max.y));
        p.rect_filled(key, 1.0, lit(tint(pitch, theme::key_white()), glow(pitch)));
        if is_c(pitch) {
            let at = pos2(key.center().x, rect.max.y - 2.0);
            let ink = theme::key_black();
            p.text(
                at,
                Align2::CENTER_BOTTOM,
                note_name(pitch),
                FontId::proportional(7.5),
                ink,
            );
        }
    }
    let from = white(first.max(0)).saturating_sub(1);
    let to = white(last.min(WHITES as i32 - 1))
        .saturating_add(1)
        .min(127);
    for pitch in (from..=to).filter(|p| is_black(*p)) {
        p.rect_filled(
            black(pitch),
            1.0,
            lit(tint(pitch, theme::key_black()), glow(pitch)),
        );
    }
    let over = resp.hover_pos().filter(|at| rect.contains(*at)).map(under);
    let means = over.and_then(|(key, _)| legend.and_then(|l| l.of(key)));
    if !board.deaf {
        ends(&p, rect, board, view, now);
    }
    if let Some(m) = means {
        resp.on_hover_text(format!("{}: {}", m.word, m.says));
    } else if board.deaf {
        resp.on_hover_text(DEAF);
    }
    struck
}

/// A mark at either end for what is being played past it.
fn ends(p: &Painter, rect: Rect, board: &Board, view: View, now: f64) {
    let (mut low, mut high) = (0.0f32, 0.0f32);
    for pitch in 0..128u8 {
        let light = board.lamps[pitch as usize].light(now);
        if light > 0.0 {
            let at = whites_below(pitch);
            if at + 0.5 < view.left {
                low = low.max(light);
            } else if at + 0.5 > view.left + view.across {
                high = high.max(light);
            }
        }
    }
    let (y, half) = (rect.center().y, 7.0);
    for (light, x, into) in [(low, rect.min.x, 7.0), (high, rect.max.x, -7.0)] {
        if light > 0.0 {
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(x, y),
                    pos2(x + into, y - half),
                    pos2(x + into, y + half),
                ],
                theme::selected().gamma_multiply(0.4 + 0.6 * light),
                egui::Stroke::NONE,
            ));
        }
    }
}

/// A key's colour with this much light on it.
pub(crate) fn lit(dark: Color32, light: f32) -> Color32 {
    match light > 0.0 {
        true => dark.lerp_to_gamma(theme::selected(), light),
        false => dark,
    }
}

/// Columns and rows for `n` pads in `width`.
fn grid(n: usize, width: f32) -> (usize, usize) {
    let fit = ((width + PAD_GAP) / (PAD_W + PAD_GAP)).floor().max(1.0) as usize;
    // Even rows look better than a full one and a stub.
    let rows = n.div_ceil(fit).clamp(1, PAD_ROWS);
    (n.div_ceil(rows), rows)
}

fn drums(ui: &mut Ui, board: &Board, pads: &[Pad], now: f64) -> Option<(u8, f32)> {
    let room = ui.available_width();
    let (columns, rows) = grid(pads.len(), room);
    let high = rows as f32 * (PAD_H + PAD_GAP) - PAD_GAP;
    let (rect, resp) = ui.allocate_exact_size(vec2(room, high), Sense::click_and_drag());
    name(&resp, "Pads", board, now);
    let w = ((room + PAD_GAP) / columns as f32).min(PAD_W * 2.0);
    let place = |i: usize| {
        // The first of the map, which is the kick of most, at the bottom left,
        // as on a pad controller.
        let (row, column) = (rows - 1 - i / columns, i % columns);
        Rect::from_min_size(
            rect.min + vec2(column as f32 * w, row as f32 * (PAD_H + PAD_GAP)),
            vec2(w - PAD_GAP, PAD_H),
        )
    };
    let here = pressed(ui, &resp);
    let struck = here.and_then(|at| {
        let i = (0..pads.len()).find(|i| place(*i).expand(PAD_GAP / 2.0).contains(at))?;
        Some((pads[i].0, touch((at.y - place(i).min.y) / PAD_H)))
    });
    let p = ui.painter_at(rect);
    for (i, (note, word)) in pads.iter().enumerate() {
        let pad = place(i);
        let light = match board.deaf {
            true => 0.0,
            false => board.lamps[*note as usize & 127].light(now),
        };
        p.rect_filled(pad, 3.0, lit(theme::row_alt(), light));
        p.rect_stroke(
            pad,
            3.0,
            egui::Stroke::new(1.0, theme::grid_bar()),
            egui::StrokeKind::Inside,
        );
        let ink = match light > 0.5 {
            true => theme::note_ink(),
            false => theme::text(),
        };
        let inside = pad.shrink2(vec2(3.0, 0.0));
        let galley = egui::WidgetText::from(egui::RichText::new(*word).size(9.5).color(ink));
        let galley = galley.into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            inside.width(),
            FontId::proportional(9.5),
        );
        let at = inside.center() - galley.size() / 2.0;
        p.galley(at, galley, ink);
    }
    if board.deaf {
        resp.on_hover_text(DEAF);
    }
    struck
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_white_key_is_where_it_is_counted_to_be() {
        let mut n = 0;
        for pitch in 0..128u8 {
            if !is_black(pitch) {
                assert_eq!(whites_below(pitch), n as f32, "{pitch}");
                assert_eq!(white(n), pitch);
                n += 1;
            }
        }
        assert_eq!(n as f32, WHITES);
        // A black one is on the line between its neighbours.
        assert_eq!(whites_below(61), whites_below(62));
    }

    fn board() -> Board {
        let track = Track::new(
            TrackId(1),
            applause_model::track::TrackKind::Midi,
            "t".into(),
        );
        Board::new(&track)
    }

    #[test]
    fn a_key_let_go_at_once_is_lit_long_enough_to_be_seen() {
        let mut b = board();
        b.change(60, Change::Struck(100), 1.0);
        b.change(60, Change::LetGo, 1.0);
        assert_eq!(b.lamps[60].glow(1.0 + FLASH), 1.0);
        assert!(b.lamps[60].glow(1.0 + FLASH + FADE / 2.0) > 0.4);
        assert_eq!(b.lamps[60].glow(1.01 + FLASH + FADE), 0.0);
        // Harder is brighter.
        b.change(61, Change::Struck(20), 1.0);
        assert!(b.lamps[61].light(1.0) < b.lamps[60].light(1.0));
    }

    #[test]
    fn it_follows_the_notes_but_not_back_and_forth() {
        let mut b = board();
        assert!(
            b.views[0].to < whites_below(60)
                && whites_below(60) < b.views[0].to + b.views[0].across
        );
        b.change(60, Change::Struck(100), 1.0);
        let here = b.views[0].to;
        // A bass note under a tune that is in view.
        b.change(24, Change::Struck(100), 1.5);
        assert_eq!(b.views[0].to, here);
        // With nothing else going on it is gone to.
        b.change(24, Change::Struck(100), 4.0);
        assert!(b.views[0].to <= whites_below(24) && b.views[0].to < here);
        b.change(127, Change::Struck(100), 8.0);
        assert_eq!(b.views[0].to, WHITES - b.views[0].across);
    }

    #[test]
    fn pads_fill_at_most_three_rows_and_are_even() {
        assert_eq!(grid(1, 260.0), (1, 1));
        assert_eq!(grid(8, 260.0), (4, 2));
        assert_eq!(grid(40, 260.0), (14, 3));
        assert_eq!(grid(19, 1100.0), (10, 2));
    }
}
