//! **An oscillator, looked at from above and a little to one side**: the waves
//! it goes through one behind another, and in the window's colour the one that
//! is heard, with whatever warps it.
//!
//! For a wavetable they are its frames. For any other module they are what one
//! of its knobs ([`front`]) makes of it from one end to the other, so that a picture means
//! the same whatever is in it: up and down is that knob, and it can be
//! dragged.
//!
//! The waves behind are one shape however many there are. They are worked out
//! again when they are others, and not in every frame.

use std::sync::Arc;

use applause_session::wavetable::params::{self, knob, osc, Module, OSCS, X};
use applause_session::wavetable::shown::{self, Table, POINTS};
use applause_session::wavetable::{dest, own::Own, told};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Color32, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui};

use super::super::desk::{Desk, Unit};
use super::super::places::{faded, moved};
use super::super::plot;
use super::super::wires::{self, Wires};
use crate::{a11y, theme};

/// The knob the waves behind one another differ in, by its place among those
/// that move.
fn front(m: Module) -> usize {
    match m {
        // The first is where its formant is, and it may have none.
        Module::Harmonics => 1,
        _ => 0,
    }
}

/// How many waves are drawn at most, and every how many points of one.
const WAVES: usize = 11;
const EVERY: usize = 2;

/// What the waves of a picture were made from.
#[derive(Clone)]
enum From {
    Table(Table),
    /// A module, and where its knobs are.
    Module(Module, Vec<f32>),
}

impl PartialEq for From {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Table(Table::Built(a)), Self::Table(Table::Built(b))) => std::ptr::eq(*a, *b),
            (Self::Table(Table::Own(a)), Self::Table(Table::Own(b))) => Arc::ptr_eq(a, b),
            (Self::Module(m, a), Self::Module(n, b)) => m == n && a == b,
            _ => false,
        }
    }
}

/// The waves of one picture, each with how far back it is, 0 to 1.
#[derive(Default)]
pub struct Waves {
    from: Option<From>,
    all: Vec<(f32, Vec<f32>)>,
}

impl Waves {
    /// Those of a table.
    pub fn of_table(&mut self, table: &Table) {
        self.see(From::Table(table.clone()), || {
            let frames = table.frames();
            let last = frames - 1;
            let shown = frames.min(WAVES);
            let at = |k: usize| k * last / (shown - 1).max(1);
            let one = |k: usize| {
                let place = at(k) as f32 / last.max(1) as f32;
                (place, thin(&table.frame(at(k))))
            };
            (0..shown).map(one).collect()
        });
    }

    fn of_module(&mut self, m: Module, x: [f32; X], at: &dyn Fn(u32) -> f32, table: &Table) {
        // All but the one they differ in.
        let front = front(m);
        let which = params::moving_of(m)[front];
        let others = params::knobs_of(m).iter().filter(|k| **k != which);
        let set = others.map(|k| at(*k)).collect();
        self.see(From::Module(m, set), || {
            let one = |k: usize| {
                let place = k as f32 / (WAVES - 1) as f32;
                let mut x = x;
                x[front] = place;
                (place, thin(&shown::turn(m, &x, at, table)))
            };
            (0..WAVES).map(one).collect()
        });
    }

    fn see(&mut self, from: From, make: impl FnOnce() -> Vec<(f32, Vec<f32>)>) {
        if self.from.as_ref() != Some(&from) {
            self.all = make();
            self.from = Some(from);
        }
    }
}

fn thin(wave: &[f32]) -> Vec<f32> {
    wave.iter().step_by(EVERY).copied().collect()
}

/// How the waves stand in a picture.
#[derive(Clone, Copy)]
pub struct Tilt {
    rect: Rect,
    /// How far the last is to the right of the first, and over it.
    back: egui::Vec2,
    /// How high a wave goes.
    high: f32,
}

impl Tilt {
    pub fn new(rect: Rect) -> Self {
        let rect = rect.shrink2(vec2(9.0, 5.0));
        let high = 0.21 * rect.height();
        Self {
            rect,
            back: vec2(0.16 * rect.width(), rect.height() - 2.0 * high),
            high,
        }
    }

    /// Where the wave `back` of the way from the first to the last is at `x`,
    /// 0 to 1, being as high as `y`.
    fn at(&self, back: f32, x: f32, y: f32) -> Pos2 {
        let wide = self.rect.width() - self.back.x;
        pos2(
            self.rect.min.x + back * self.back.x + x * wide,
            self.rect.max.y - self.high - back * self.back.y - y.clamp(-1.2, 1.2) * self.high,
        )
    }

    pub fn line(&self, back: f32, wave: &[f32]) -> Vec<Pos2> {
        let far = (wave.len() - 1).max(1) as f32;
        let each = wave.iter().enumerate();
        each.map(|(k, y)| self.at(back, k as f32 / far, *y))
            .collect()
    }

    /// How far back what is at a place in the picture is.
    pub fn back(&self, at: Pos2) -> f32 {
        ((self.rect.max.y - self.high - at.y) / self.back.y.max(1.0)).clamp(0.0, 1.0)
    }

    /// The waves one behind another, the first in front.
    pub fn draw(&self, p: &egui::Painter, waves: &Waves, ink: Color32) {
        let mut mesh = Mesh::default();
        let ground = super::super::well().gamma_multiply(0.88);
        for (back, wave) in waves.all.iter().rev() {
            let line = self.line(*back, wave);
            let floor = self.at(*back, 0.0, -1.2).y;
            let under = line.iter().map(|at| (at.x, at.y, floor.max(at.y)));
            crate::visualiser::plot::ribbon(&mut mesh, under, ground);
            thread(&mut mesh, &line, 0.9, ink.gamma_multiply(0.8 - 0.55 * back));
        }
        p.add(Shape::mesh(mesh));
    }
}

/// A line put into a mesh, with soft edges.
pub fn thread(mesh: &mut Mesh, line: &[Pos2], wide: f32, colour: Color32) {
    const SOFT: f32 = 0.8;
    let half = wide * 0.5;
    for (k, at) in line.iter().enumerate() {
        let before = line[k.saturating_sub(1)];
        let after = line[(k + 1).min(line.len() - 1)];
        let along = (after - before).normalized();
        let side = vec2(-along.y, along.x);
        let n = mesh.vertices.len() as u32;
        let offsets = [
            (-half - SOFT, Color32::TRANSPARENT),
            (-half, colour),
            (half, colour),
            (half + SOFT, Color32::TRANSPARENT),
        ];
        mesh.vertices.extend(offsets.map(|(by, color)| Vertex {
            pos: *at + side * by,
            uv: WHITE_UV,
            color,
        }));
        if k > 0 {
            for e in 0..3 {
                let (a, b) = (n - 4 + e, n + e);
                mesh.indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }
}

/// Where the knobs of oscillator `n` that move are: as they are set, or, while a
/// note sounds, as they are.
fn moving(desk: &Desk<'_, '_>, n: usize, m: Module, now: Option<&[f32]>) -> [f32; X] {
    let mut x = [0.0; X];
    for (k, what) in params::moving_of(m).iter().enumerate() {
        x[k] = match now {
            Some(r) => r[told::OWN + X * n + k],
            None => desk.value(osc(n, *what)),
        };
    }
    x
}

/// What the pictures of the three have.
#[derive(Default)]
pub struct Pictures {
    waves: [Waves; OSCS],
}

/// Oscillator `n` in `rect`.
#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    now: Option<&[f32]>,
    own: &Own,
    pictures: &mut Pictures,
    wires: &Wires<'_>,
) {
    let m = Module::at(desk.value(osc(n, knob::MODULE)));
    let front = front(m);
    let first = osc(n, params::moving_of(m)[front]);
    let table = Table::of(own, n, desk.value(osc(n, knob::TABLE)));
    let set = moving(desk, n, m, None);
    let waves = &mut pictures.waves[n];
    let is = {
        let at = |what: u32| desk.value(osc(n, what));
        match m {
            Module::Table => waves.of_table(&table),
            _ => waves.of_module(m, set, &at, &table),
        }
        let is = now.map(|_| moving(desk, n, m, now)).unwrap_or(set);
        (is, shown::turn(m, &is, &at, &table))
    };
    let (is, wave) = is;

    let info = desk.info(first);
    let resp = ui.interact(rect, desk.id_of(("picture", n)), Sense::click_and_drag());
    a11y::slider(
        &resp,
        format!("Oscillator {} picture", n + 1),
        set[front].into(),
    );
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let tilt = Tilt::new(rect);
    tilt.draw(&well, waves, faded(theme::text_dim(), desk.dim));
    let accent = faded(desk.accent, desk.dim);
    let deep = |x: f32| info.travel(x);
    if let Some(is) = moved(Some(deep(is[front])), deep(set[front])) {
        // Where the knob is, and where it has been taken to.
        let ends = [tilt.at(deep(set[front]), 0.0, 0.0), tilt.at(is, 0.0, 0.0)];
        well.line_segment(ends, Stroke::new(1.5, accent.gamma_multiply(0.5)));
        well.circle_filled(ends[0], 2.0, accent.gamma_multiply(0.7));
    }
    let line = tilt.line(deep(is[front]), &wave[..POINTS]);
    let dot = line[0];
    plot::fine_line(&well, line, Stroke::new(1.8, accent));
    well.circle_filled(dot, 2.6, accent);
    for (k, wire) in wires.on(board_of(first)).enumerate() {
        let from = deep(set[front]);
        let far = from + wire.by;
        let x = rect.min.x + 4.0 + 2.5 * k as f32;
        let y = |v: f32| tilt.at(v.clamp(0.0, 1.0), 0.0, 0.0).y;
        let near = if wires.both_ways(wire.from) {
            from - wire.by
        } else {
            from
        };
        let (a, b) = (y(near), y(far));
        well.vline(
            x,
            a.min(b)..=a.max(b),
            Stroke::new(1.8, wires::colour(wire.from)),
        );
    }
    plot::rim(&well, rect);
    // What of it a chip can be let go on that has no knob here.
    let named = info
        .name
        .split_once(": ")
        .map_or("", |n| n.1)
        .to_lowercase();
    let push = |what: usize| dest::push(n, what);
    let places = [
        (board_of(first), named.as_str()),
        (push(dest::TURNS), "phase"),
        (push(dest::FREQUENCY), "frequency"),
        (push(dest::RING), "ring"),
    ];
    wires.places(desk, ui, rect, &places);
    if desk.dim {
        if resp.clicked() {
            desk.set(&[(osc(n, knob::ON), 1.0)]);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Click to turn it on");
        return;
    }
    // It turns as its knob does.
    desk.twice = true;
    desk.turn(ui, &resp, first, set[front]);
    desk.twice = false;
    desk.menu(&resp, first, Unit::Percent);
    let about = match m {
        Module::Table => "Drag it up and down to go through the table",
        Module::Harmonics => "Drag it up and down for its tilt",
        _ => "Drag it up and down to turn its first knob",
    };
    resp.on_hover_cursor(CursorIcon::ResizeVertical)
        .on_hover_text(about);
}

/// What moves a knob, as a destination.
fn board_of(param: u32) -> usize {
    let board = applause_session::wavetable::board();
    board.moves(param).unwrap_or(usize::MAX)
}
