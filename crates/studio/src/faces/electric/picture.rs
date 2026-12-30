//! **What is struck, from the side**, as large as life where it matters: a
//! millimetre between what swings and its pickup is the same on the screen
//! whichever way it is, and is the one the sound is made with.
//!
//! What swings is seen to, some hundred times slower than it does, as far as
//! the pickup sees it go. The pickup is taken hold of: nearer barks, and to one
//! side is the note where straight in front is its octave. A reed swings in a
//! slot, which is made wider and moved; and over a string the pickup is moved
//! along it.
//!
//! Under that is every key's, from the front, with those that ring moving:
//! press one and it is played.

mod hands;
mod parts;

use applause_session::keys::electric::make::{bent, struck};
use applause_session::keys::electric::params::param as p;
use applause_session::keys::electric::pickup::{Field, Kind};
use applause_session::keys::electric::watch;
use applause_session::keys::knobs::Values;
use applause_session::Audition;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui,
};

use self::hands::{at_the_hammer, at_the_slot, at_the_string, at_the_tine};
use self::parts::{bar, coil, damper, frame, hammer, pickups, slot};
use super::{accent, kind};
use crate::faces::controls::small;
use crate::faces::desk::Desk;
use crate::faces::signal::Live;
use crate::faces::{plot, well};
use crate::intent::Intent;
use crate::visualiser::plot::ribbon;
use crate::{a11y, theme};

/// Points to a millimetre.
const MM: f32 = 21.0;
/// No further than this is anything seen to swing, in points.
const FURTHEST: f32 = 50.0;
/// The row of every key's.
const ROW: f32 = 46.0;
/// The keys there are in it: those of the longest keyboard.
const LOWEST: u8 = 21;
const KEYS: usize = 88;
/// How long the hammer takes to be back, in seconds.
const FALLS: f32 = 0.22;
/// Pieces what swings is drawn in.
const PIECES: usize = 28;

/// What moves between one frame and the next.
pub struct Moving {
    /// The key struck last, if it rings, and how far it goes, all of it and in
    /// pieces, in mm.
    pub key: u8,
    pub swing: f32,
    pub pieces: f32,
    pub hard: f32,
    /// Whether the damper is off it.
    free: bool,
    /// How loud the tremolo has either side.
    pub sides: [f32; 2],
    /// Everything that rings, and how far it goes.
    keys: Vec<(u8, f32)>,
    /// How far round it is as it is drawn, in turns.
    round: f32,
    /// How long ago it was struck, in seconds.
    since: f32,
    at: f64,
}

impl Default for Moving {
    fn default() -> Self {
        Moving {
            key: 60,
            swing: 0.0,
            pieces: 0.0,
            hard: 0.0,
            free: false,
            sides: [1.0; 2],
            keys: Vec::new(),
            round: 0.25,
            since: f32::MAX,
            at: 0.0,
        }
    }
}

impl Moving {
    /// Take in the last thing that was said.
    pub fn follow(&mut self, live: &Live, now: f64) {
        let dt = ((now - self.at) as f32).clamp(0.0, 0.1);
        self.at = now;
        self.since += dt;
        self.keys.clear();
        let Some(row) = live.told.last().filter(|r| r.len() >= watch::WIDTH) else {
            (self.swing, self.pieces, self.free) = (0.0, 0.0, false);
            self.sides = [1.0; 2];
            return;
        };
        let key = row[watch::KEY].clamp(0.0, 127.0) as u8;
        let swing = row[watch::SWING];
        let new = swing > 1.3 * self.swing + 0.002 || key != self.key && swing > 0.0;
        if new {
            (self.since, self.round) = (0.0, 0.25);
        }
        self.key = key;
        self.swing = swing;
        self.pieces = row[watch::PIECES];
        self.hard = row[watch::HARD];
        self.free = row[watch::FREE] > 0.5;
        self.sides = [row[watch::LEFT], row[watch::RIGHT]];
        for two in row[watch::KEYS..].as_chunks::<2>().0 {
            if two[1] > 0.0 {
                self.keys.push((two[0] as u8, two[1]));
            }
        }
        // Low ones swing slowly and high ones fast, so far as an eye can tell.
        let speed = 5.0 * ((f32::from(key) - 60.0) / 30.0).exp2();
        self.round = (self.round + dt * speed.clamp(2.0, 11.0)).fract();
    }

    fn moves(&self) -> bool {
        self.swing > 1e-3 || self.since < FALLS || !self.keys.is_empty()
    }

    /// Where it is now, from one side to the other, and its pieces.
    fn now(&self) -> (f32, f32) {
        let turn = |x: f32| (x * std::f32::consts::TAU).sin();
        (turn(self.round), turn(self.round * 6.0))
    }

    /// How far from what it strikes the hammer is, out of one.
    fn off(&self) -> f32 {
        let part = (self.since / FALLS).min(1.0);
        1.0 - (1.0 - part).powi(3)
    }
}

/// What it is drawn with.
struct Inks {
    metal: Color32,
    dull: Color32,
    faint: Color32,
    wood: Color32,
    felt: Color32,
}

impl Inks {
    fn new() -> Self {
        let on = |c: Color32, part: f32| well().lerp_to_gamma(c, part);
        Inks {
            metal: on(theme::text(), 0.75),
            dull: on(theme::text_dim(), 0.62),
            faint: on(theme::text_dim(), 0.3),
            wood: on(Color32::from_rgb(0xa8, 0x7b, 0x4c), 0.72),
            felt: on(Color32::from_rgb(0xb0, 0x4a, 0x42), 0.72),
        }
    }
}

/// Where everything is, seen from the side.
struct Lay<'v> {
    v: &'v Values,
    kind: Kind,
    field: Field,
    /// How high what swings rests, where it is held, and where it ends.
    axis: f32,
    root: f32,
    tip: f32,
    inks: Inks,
}

impl<'v> Lay<'v> {
    fn new(v: &'v Values, rect: Rect) -> Self {
        let kind = kind(v);
        let (down, root, tip) = match kind {
            Kind::Tine => (84.0, 60.0, 352.0),
            Kind::Reed => (84.0, 60.0, 352.0),
            Kind::String => (126.0, 84.0, 508.0),
        };
        Lay {
            v,
            kind,
            field: Field::new(kind, v.part(p::POSITION), v.get(p::DISTANCE)),
            axis: rect.min.y + down,
            root: rect.min.x + root,
            tip: rect.min.x + tip,
            inks: Inks::new(),
        }
    }

    fn x(&self, part: f32) -> f32 {
        self.root + part * (self.tip - self.root)
    }

    /// How far out it is at `part` of the way along, for a tip that is `whole`
    /// points out, and in pieces `small`.
    fn shape(&self, part: f32, whole: f32, small: f32) -> f32 {
        let x = f64::from(part);
        match self.kind {
            Kind::String => {
                let sin = |n: f32| (n * std::f32::consts::PI * part).sin();
                whole * (sin(1.0) + 0.25 * sin(3.0)) + small * sin(5.0)
            }
            _ => whole * bent(0, x) as f32 + small * bent(1, x) as f32,
        }
    }

    /// Where the hammer lands.
    fn strikes(&self) -> f32 {
        match self.kind {
            Kind::String => self.root,
            _ => self.x(struck(self.v.part(p::STRIKE)) as f32),
        }
    }
}

/// All of it, and what can be done to it with a mouse.
pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, v: &Values, moving: &Moving) {
    // Only which key the mouse is over is anything the picture asks about.
    crate::calm::here(ui, rect.with_max_y(rect.max.y - ROW));
    if moving.moves() {
        crate::pace::next(ui.ctx(), 60.0);
    }
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    let lay = Lay::new(v, rect);
    match lay.kind {
        Kind::Tine => {
            bar(&painter, &lay, moving);
            coil(&painter, &lay);
        }
        Kind::Reed => slot(&painter, &lay),
        Kind::String => {
            frame(&painter, &lay);
            pickups(&painter, &lay);
        }
    }
    damper(&painter, &lay, moving);
    hammer(&painter, &lay, moving);
    swings(&painter, &lay, moving);
    match lay.kind {
        Kind::Tine => at_the_tine(desk, ui, &painter, &lay),
        Kind::Reed => at_the_slot(desk, ui, &painter, &lay),
        Kind::String => at_the_string(desk, ui, &painter, &lay),
    }
    if lay.kind != Kind::String {
        at_the_hammer(desk, ui, &painter, &lay);
    }
    said(&painter, rect, &lay, moving);
    every(desk, ui, &painter, rect, moving);
    plot::rim(&painter, rect);
}

/// What swings: how far it goes as a shade, and where it is as a line.
fn swings(painter: &Painter, lay: &Lay<'_>, moving: &Moving) {
    let far = (moving.swing * MM).min(FURTHEST);
    let small = (moving.pieces * MM).min(8.0);
    let (whole, pieces) = moving.now();
    let along = |k: usize| k as f32 / PIECES as f32;
    if far > 0.3 {
        let mut shade = Mesh::default();
        let sides = (0..=PIECES).map(|k| {
            let out = lay.shape(along(k), far, small).abs();
            (lay.x(along(k)), lay.axis - out, lay.axis + out)
        });
        ribbon(&mut shade, sides, accent().gamma_multiply(0.22));
        painter.add(Shape::mesh(shade));
    }
    let out = |part: f32| lay.shape(part, far * whole, small * pieces);
    let points: Vec<Pos2> = (0..=PIECES)
        .map(|k| pos2(lay.x(along(k)), lay.axis - out(along(k))))
        .collect();
    let lit = (moving.swing / 0.25).sqrt().min(1.0);
    let colour = lay.inks.metal.lerp_to_gamma(accent(), 0.8 * lit);
    let tip = pos2(lay.tip, lay.axis - out(1.0));
    match lay.kind {
        Kind::Tine => {
            plot::line(painter, points, Stroke::new(3.0, colour));
            // The spring it is tuned with.
            let at = pos2(lay.x(0.86), lay.axis - out(0.86));
            for k in -3..=3 {
                let x = at.x + 3.0 * k as f32;
                let y = at.y - (k as f32 * 3.0) * out(1.0) / (lay.tip - lay.root);
                painter.vline(x, y - 5.0..=y + 5.0, Stroke::new(1.5, colour));
            }
        }
        Kind::Reed => {
            // Thin where it bends and heavy with solder at the end.
            let mut reed = Mesh::default();
            let sides = points.iter().zip(0..).map(|(at, k)| {
                let along = along(k);
                let thick = match along > 0.82 {
                    true => 1.5 + 6.0 * ((along - 0.82) / 0.1).min(1.0),
                    false => 1.5,
                };
                (at.x, at.y - thick, at.y + 1.5)
            });
            ribbon(&mut reed, sides, colour);
            painter.add(Shape::mesh(reed));
        }
        Kind::String => {
            plot::line(painter, points, Stroke::new(2.0, colour));
        }
    }
    if lay.kind != Kind::String {
        painter.circle_filled(tip, 1.8, colour);
    }
}

/// In the corner: what sounds.
fn said(painter: &Painter, rect: Rect, lay: &Lay<'_>, moving: &Moving) {
    let what = match lay.kind {
        Kind::Tine => "a tine and its tone bar",
        Kind::Reed => "a reed in its slot",
        Kind::String => "a string on its anvil",
    };
    let (text, colour) = match moving.swing > 1e-3 {
        true => {
            let name = applause_edit::ops::notes::pitch_name(moving.key);
            let text = format!("{name}, {what}, {:.2} mm", moving.swing);
            (text, theme::text())
        }
        false => (what.into(), theme::text_dim()),
    };
    let at = rect.min + vec2(10.0, 7.0);
    small(painter, at, Align2::LEFT_TOP, &text, colour);
}

/// Every key's, from the front.
fn every(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, rect: Rect, moving: &Moving) {
    let strip = Rect::from_min_max(
        pos2(rect.min.x + 8.0, rect.max.y - ROW),
        rect.max - vec2(8.0, 0.0),
    );
    let step = strip.width() / KEYS as f32;
    let resp = ui.interact(strip, desk.id_of("every key"), Sense::click_and_drag());
    a11y::button(&resp, "Every key");
    let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    let at = resp.interact_pointer_pos();
    let key = |x: f32| {
        let k = ((x - strip.min.x) / step).clamp(0.0, KEYS as f32 - 1.0);
        LOWEST + k as u8
    };
    if let Some(at) = at.filter(|_| down || resp.clicked()) {
        desk.out.push(Intent::Audition(Audition {
            track: desk.track,
            pitch: key(at.x),
            velocity: 1.0 - 0.8 * ((at.y - strip.min.y) / strip.height()).clamp(0.0, 1.0),
            channel: 0,
        }));
    }
    let over = resp.hover_pos().map(|at| key(at.x));
    painter.hline(
        rect.x_range(),
        strip.min.y,
        Stroke::new(1.0, theme::grid().gamma_multiply(0.8)),
    );
    let middle = strip.min.y + 17.0;
    let mut still = Mesh::default();
    for k in 0..KEYS {
        let x = strip.min.x + (k as f32 + 0.5) * step;
        let name = LOWEST + k as u8;
        let black = matches!(name % 12, 1 | 3 | 6 | 8 | 10);
        let (tall, part) = if black { (2.0, 0.35) } else { (3.5, 0.6) };
        let colour = match over == Some(name) {
            true => theme::text(),
            false => well().lerp_to_gamma(theme::text_dim(), part),
        };
        let bar = Rect::from_center_size(pos2(x, middle), vec2(step - 2.4, 2.0 * tall));
        still.add_colored_rect(bar, colour);
        if name.is_multiple_of(12) {
            let at = pos2(x, strip.max.y - 2.0);
            let text = format!("C{}", i32::from(name / 12) - 1);
            small(painter, at, Align2::CENTER_BOTTOM, &text, theme::text_dim());
        }
    }
    painter.add(Shape::mesh(still));
    for &(key, swing) in &moving.keys {
        let k = f32::from(key) - f32::from(LOWEST);
        if !(0.0..KEYS as f32).contains(&k) {
            continue;
        }
        // The root of it, so that the last of a note is seen too.
        let tall = (13.0 * (swing / 0.8).sqrt()).clamp(1.0, 15.0);
        let x = strip.min.x + (k + 0.5) * step;
        let bar = Rect::from_center_size(pos2(x, middle), vec2(step - 1.4, 2.0 * tall));
        painter.rect_filled(bar, CornerRadius::same(1), accent());
    }
}
