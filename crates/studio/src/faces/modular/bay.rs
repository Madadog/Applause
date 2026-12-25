//! **The jack field**: every module's sockets in a box of its own, inputs on
//! the left of it and outputs on the dark plate on its right, as on the
//! instruments it is after. The sound goes along the top row; what moves it is
//! the row under.
//!
//! A cable hangs between two sockets in a colour of its own, sagging as far as
//! it is long, and fainter as less of it arrives. Drag from a socket to another
//! to patch them; drag a plug off an input to move it, or into nothing to pull
//! it out. Click a cable, or the input it is in, to see where it goes and how
//! much of it arrives (the knob at the side), and to pull it out (the button,
//! or Delete).
//!
//! What an input hears while nothing is plugged into it (its normal) is a faint
//! line from where that comes from, brighter while the pointer is on either
//! end. A cable into an input takes the normal's place.
//!
//! The cables are parameters, three each (see `applause_dsp::modular`), so a
//! cable is undone, saved and loaded with a preset like any knob.

use std::sync::OnceLock;

use applause_session::modular::jacks::{self, inp, out, Cable, Normal, CABLES, INS, OUTS};
use applause_session::modular::params as p;
use egui::epaint::CubicBezierShape;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2,
};

use super::super::controls::NAME;
use super::super::desk::{Desk, Unit};
use super::super::signal::Live;
use crate::{a11y, theme};

/// A socket: an output or an input, and which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Socket {
    pub out: bool,
    pub jack: u8,
}

impl Socket {
    pub fn input(jack: u8) -> Self {
        Self { out: false, jack }
    }

    pub fn output(jack: u8) -> Self {
        Self { out: true, jack }
    }

    fn jack(self) -> jacks::Jack {
        match self.out {
            true => OUTS[self.jack as usize],
            false => INS[self.jack as usize],
        }
    }

    /// What it is called for whoever cannot see it, and in a test: "VCO 1 Saw
    /// output".
    pub fn name(self) -> String {
        let j = self.jack();
        let side = if self.out { "output" } else { "input" };
        format!("{} {} {side}", j.module, j.name)
    }
}

#[derive(Default)]
pub struct State {
    /// The cable last clicked, by number.
    pub picked: Option<usize>,
    carrying: Option<Carry>,
}

/// What is in the hand.
#[derive(Clone, Copy, Debug)]
enum Carry {
    /// A new cable, plugged in at one end.
    New(Socket),
    /// Cable `n`, its plug taken off its input.
    Moving(usize),
}

/// The modules, in the order they stand: the row the sound goes along, then
/// the row of what moves it.
const ROWS: [&[&str]; 2] = [
    &[
        "VCO 1", "VCO 2", "Ring", "Mixer", "Folder", "Filter", "VCA", "Effects",
    ],
    &[
        "Keys", "LFO 1", "LFO 2", "Env 1", "Env 2", "Function", "Noise", "S&H", "Slew", "Utility",
    ],
];

/// A socket and its name under it.
const CELL: Vec2 = vec2(42.0, 28.0);
/// Sockets in a column.
const TALL: usize = 5;
const PAD: f32 = 5.0;
const TITLE: f32 = 15.0;
const APART: f32 = 6.0;
/// The column at the side, for the cable that is picked.
const SIDE: f32 = 150.0;
/// Room under the field for what sags out of it.
const SAG: f32 = 14.0;
const HOLE: f32 = 6.5;
/// How near a socket's middle is on it.
const REACH: f32 = 11.0;
/// How near a cable is on it.
const NEAR: f32 = 5.0;

struct Panel {
    rect: Rect,
    name: &'static str,
    /// The dark plate the outputs are on.
    plate: Option<Rect>,
}

/// Where everything is, from the corner of the field.
struct Places {
    outs: Vec<Pos2>,
    ins: Vec<Pos2>,
    panels: Vec<Panel>,
    size: Vec2,
}

fn places() -> &'static Places {
    static PLACES: OnceLock<Places> = OnceLock::new();
    PLACES.get_or_init(|| {
        let mut outs = vec![Pos2::ZERO; out::COUNT];
        let mut ins = vec![Pos2::ZERO; inp::COUNT];
        let mut panels = Vec::new();
        let high = TITLE + TALL as f32 * CELL.y + PAD;
        let mut wide: f32 = 0.0;
        for (r, row) in ROWS.iter().enumerate() {
            let y = r as f32 * (high + APART);
            let mut x = 0.0;
            for &name in *row {
                let on = |module: &str| module == name;
                let these_in: Vec<usize> = (1..inp::COUNT).filter(|&k| on(INS[k].module)).collect();
                let these_out: Vec<usize> =
                    (1..out::COUNT).filter(|&k| on(OUTS[k].module)).collect();
                let left = x + PAD;
                let at = |col: usize, row: usize| {
                    let row = row as f32 * CELL.y;
                    pos2(left + (col as f32 + 0.5) * CELL.x, y + TITLE + row + 9.0)
                };
                let cell = |at: Pos2| {
                    Rect::from_min_max(
                        at - vec2(0.5 * CELL.x - 3.0, 10.5),
                        at + vec2(0.5 * CELL.x - 3.0, 17.5),
                    )
                };
                let (spots, columns): (Vec<Pos2>, usize) =
                    if these_in.len() + these_out.len() <= TALL {
                        let all = these_in.len() + these_out.len();
                        ((0..all).map(|k| at(0, k)).collect(), 1)
                    } else {
                        let first = these_in.len().div_ceil(TALL);
                        let inside = (0..these_in.len()).map(|k| at(k / TALL, k % TALL));
                        let outside = (0..these_out.len()).map(|k| at(first + k / TALL, k % TALL));
                        let then = these_out.len().div_ceil(TALL);
                        (inside.chain(outside).collect(), first + then)
                    };
                for (k, jack) in these_in.iter().enumerate() {
                    ins[*jack] = spots[k];
                }
                let mut plate: Option<Rect> = None;
                for (k, jack) in these_out.iter().enumerate() {
                    let at = spots[these_in.len() + k];
                    outs[*jack] = at;
                    plate = Some(plate.map_or(cell(at), |p| p.union(cell(at))));
                }
                let w = 2.0 * PAD + columns as f32 * CELL.x;
                let rect = Rect::from_min_size(pos2(x, y), vec2(w, high));
                panels.push(Panel { rect, name, plate });
                x += w + APART;
            }
            wide = wide.max(x - APART);
        }
        let size = vec2(wide, 2.0 * high + APART);
        Places {
            outs,
            ins,
            panels,
            size,
        }
    })
}

/// How a cable from `a` to `b` hangs: the four points of its curve.
pub fn hang(a: Pos2, b: Pos2) -> [Pos2; 4] {
    let d = b - a;
    let drop = 10.0 + 0.3 * d.length();
    [a, a + vec2(0.3 * d.x, drop), b + vec2(-0.3 * d.x, drop), b]
}

fn curve(points: [Pos2; 4], stroke: Stroke) -> CubicBezierShape {
    CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke)
}

/// How far `at` is from the curve.
fn off(points: [Pos2; 4], at: Pos2) -> f32 {
    let line = curve(points, Stroke::NONE).flatten(Some(0.5));
    line.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let t = ((at - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            at.distance(a + t * ab)
        })
        .fold(f32::INFINITY, f32::min)
}

pub fn colour(cable: usize) -> Color32 {
    crate::visualiser::tint(cable)
}

fn read(desk: &Desk<'_, '_>, c: usize) -> Cable {
    Cable {
        from: desk.value(p::cable_from(c)).round() as u8,
        to: desk.value(p::cable_to(c)).round() as u8,
        amount: desk.value(p::cable_amount(c)),
    }
}

fn pull(desk: &mut Desk<'_, '_>, c: usize) {
    desk.set(&[
        (p::cable_from(c), 0.0),
        (p::cable_to(c), 0.0),
        (p::cable_amount(c), 1.0),
    ]);
}

/// The output an input hears while nothing is plugged into it, if it is one.
fn normal_from(desk: &Desk<'_, '_>, input: u8) -> Option<u8> {
    let wave = |n: usize| desk.value(p::vco(n, p::WAVE)).round() as u8;
    match jacks::normal(input) {
        Normal::Jack(o) => Some(o),
        Normal::Main(n) => Some([out::VCO1, out::VCO2][n as usize] + wave(n as usize)),
        Normal::Reset => Some(out::VCO1),
        Normal::One | Normal::Nothing => None,
    }
}

/// What the pointer over an input is told.
fn about(desk: &Desk<'_, '_>, s: Socket) -> String {
    let name = s.name();
    if s.out {
        return format!("{name}: drag to an input to patch it");
    }
    let hears = match jacks::normal(s.jack) {
        Normal::One => "a steady one".to_string(),
        Normal::Nothing => "nothing".to_string(),
        Normal::Reset => "the reset of VCO 1".to_string(),
        _ => normal_from(desk, s.jack).map_or("nothing".into(), |o| Socket::output(o).name()),
    };
    format!("{name}: hears {hears} while nothing is plugged in")
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live, state: &mut State) {
    let places = places();
    let full = vec2(super::WIDTH - 16.0, places.size.y + SAG);
    let (rect, _) = ui.allocate_exact_size(full, Sense::hover());
    let corner = rect.min.to_vec2();
    let field = Rect::from_min_size(rect.min, places.size + vec2(0.0, SAG));
    let out_at = |o: u8| places.outs[o as usize] + corner;
    let in_at = |i: u8| places.ins[i as usize] + corner;
    let at = |s: Socket| if s.out { out_at(s.jack) } else { in_at(s.jack) };

    let cables: Vec<(usize, Cable)> = (0..CABLES)
        .map(|c| (c, read(desk, c)))
        .filter(|(_, c)| c.plugged())
        .collect();
    if state
        .picked
        .is_some_and(|c| !cables.iter().any(|(k, _)| *k == c))
    {
        state.picked = None;
    }
    let hangs = |c: &Cable| hang(out_at(c.from), in_at(c.to));

    // The field itself: a click on it picks the cable under the pointer, and
    // Delete pulls that out.
    let id = desk.id_of("jack field");
    let back = ui.interact(field, id, Sense::click());
    a11y::button(&back, "Jack field");
    live.keyboard = Some(id);
    if live.deleted() {
        if let Some(c) = state.picked.take() {
            pull(desk, c);
        }
    }
    if back.clicked() {
        let pointer = back.interact_pointer_pos();
        let under = pointer.and_then(|at| {
            let near = cables.iter().map(|(k, c)| (*k, off(hangs(c), at)));
            near.filter(|(_, d)| *d <= NEAR)
                .min_by(|a, b| a.1.total_cmp(&b.1))
        });
        state.picked = under.map(|(k, _)| k);
        back.request_focus();
    }

    let paint = ui.painter_at(rect.expand(2.0));
    for panel in &places.panels {
        let r = panel.rect.translate(corner);
        let stroke = Stroke::new(1.0, theme::grid());
        paint.rect(
            r,
            CornerRadius::same(4),
            theme::row_alt(),
            stroke,
            StrokeKind::Inside,
        );
        if let Some(plate) = panel.plate {
            paint.rect_filled(
                plate.translate(corner),
                CornerRadius::same(3),
                super::super::well(),
            );
        }
        let title = r.left_top() + vec2(PAD + 1.0, 3.0);
        let font = FontId::proportional(NAME);
        paint.text(title, Align2::LEFT_TOP, panel.name, font, theme::text_dim());
    }

    let pointer = ui.ctx().pointer_latest_pos();
    let over = pointer
        .filter(|p| field.contains(*p))
        .and_then(|p| socket_at(p - corner));
    // What is normalled, faint, unless a cable has taken its place.
    let patched = |i: u8| cables.iter().any(|(_, c)| c.to == i);
    for i in 1..inp::COUNT as u8 {
        if patched(i) {
            continue;
        }
        let Some(from) = normal_from(desk, i) else {
            continue;
        };
        let near = over.is_some_and(|s| s == Socket::input(i) || s == Socket::output(from));
        let alpha = if near { 0.75 } else { 0.22 };
        let ink = theme::text_dim().gamma_multiply(alpha);
        let (a, b) = (out_at(from), in_at(i));
        let d = b - a;
        let points = [a, a + vec2(0.3 * d.x, 6.0), b + vec2(-0.3 * d.x, 6.0), b];
        paint.add(curve(points, Stroke::new(1.0, ink)));
    }

    // The sockets, each a widget of its own.
    let sockets = (1..inp::COUNT as u8)
        .map(Socket::input)
        .chain((1..out::COUNT as u8).map(Socket::output));
    let mut dropped: Option<Carry> = None;
    let font = FontId::proportional(NAME - 1.0);
    let carrying = state.carrying;
    for s in sockets {
        let centre = at(s);
        let reach = Rect::from_center_size(centre, Vec2::splat(2.0 * REACH));
        let resp = ui.interact(reach, id.with((s.out, s.jack)), Sense::click_and_drag());
        a11y::button(&resp, s.name());
        if resp.drag_started() {
            let newest = cables.iter().rev().find(|(_, c)| !s.out && c.to == s.jack);
            state.carrying = Some(match newest {
                Some((k, _)) => Carry::Moving(*k),
                None => Carry::New(s),
            });
        }
        if resp.drag_stopped() {
            dropped = state.carrying.take();
        }
        if resp.clicked() {
            let newest = cables
                .iter()
                .rev()
                .find(|(_, c)| (!s.out && c.to == s.jack) || (s.out && c.from == s.jack));
            state.picked = newest.map(|(k, _)| *k);
            back.request_focus();
        }
        // A socket that would take what is carried is lit.
        let takes = match carrying {
            Some(Carry::New(from)) => from.out != s.out,
            Some(Carry::Moving(_)) => !s.out,
            None => false,
        };
        let lit = resp.hovered() || takes;
        let ring = match lit {
            true => desk.accent,
            false => theme::grid_bar(),
        };
        paint.circle(centre, HOLE, theme::slot(), Stroke::new(1.5, ring));
        paint.circle_filled(centre, 2.6, super::super::well());
        let name = s.jack().name;
        let ink = if s.out {
            theme::text()
        } else {
            theme::text_dim()
        };
        paint.text(
            centre + vec2(0.0, 8.0),
            Align2::CENTER_TOP,
            name,
            font.clone(),
            ink,
        );
        if resp.hovered() && carrying.is_none() {
            resp.on_hover_text(about(desk, s));
        }
    }

    // The cables, over everything.
    let shadow = super::super::well();
    let plug = |centre: Pos2, colour: Color32| {
        paint.circle(centre, 4.5, colour, Stroke::new(1.0, shadow));
        paint.circle_filled(centre, 1.6, shadow);
    };
    let moving = match carrying {
        Some(Carry::Moving(k)) => Some(k),
        _ => None,
    };
    for (k, c) in &cables {
        if moving == Some(*k) {
            continue;
        }
        let picked = state.picked == Some(*k);
        let colour = colour(*k).gamma_multiply(0.45 + 0.55 * c.amount.abs().min(1.0));
        let edge = match picked {
            true => Stroke::new(6.0, theme::text()),
            false => Stroke::new(4.5, shadow),
        };
        let points = hangs(c);
        paint.add(curve(points, edge));
        paint.add(curve(points, Stroke::new(2.8, colour)));
        plug(points[0], colour);
        plug(points[3], colour);
    }

    // What is in the hand follows the pointer.
    if let (Some(carry), Some(to)) = (carrying, pointer) {
        let (from, colour) = match carry {
            Carry::New(s) => (at(s), colour(free(&cables).unwrap_or(0))),
            Carry::Moving(k) => {
                let c = cables.iter().find(|(n, _)| *n == k).map(|(_, c)| *c);
                (c.map_or(to, |c| out_at(c.from)), colour(k))
            }
        };
        let points = hang(from, to);
        paint.add(curve(points, Stroke::new(4.5, shadow)));
        paint.add(curve(points, Stroke::new(2.8, colour)));
        plug(from, colour);
        plug(to, colour);
    }

    // Let go of it: where it is now says what happens.
    if let Some(carry) = dropped {
        let under = pointer.and_then(|p| socket_at(p - corner));
        match (carry, under) {
            (Carry::New(a), Some(b)) if a.out != b.out => {
                let (from, to) = if a.out { (a, b) } else { (b, a) };
                if let Some(k) = free(&cables) {
                    desk.set(&[
                        (p::cable_from(k), from.jack as f32),
                        (p::cable_to(k), to.jack as f32),
                        (p::cable_amount(k), 1.0),
                    ]);
                    state.picked = Some(k);
                }
            }
            (Carry::Moving(k), Some(b)) if !b.out => {
                desk.set(&[(p::cable_to(k), b.jack as f32)]);
                state.picked = Some(k);
            }
            (Carry::Moving(k), None) => pull(desk, k),
            _ => {}
        }
    }

    let side = Rect::from_min_max(pos2(field.right() + 12.0, rect.top()), rect.right_bottom());
    let side = side.intersect(Rect::from_min_size(side.min, vec2(SIDE, side.height())));
    ui.scope_builder(UiBuilder::new().max_rect(side), |ui| {
        picked(desk, ui, state, &cables);
    });
}

/// The first cable that is not plugged in.
fn free(cables: &[(usize, Cable)]) -> Option<usize> {
    (0..CABLES).find(|k| !cables.iter().any(|(n, _)| n == k))
}

/// The socket at `at`, from the corner of the field.
fn socket_at(at: Pos2) -> Option<Socket> {
    let places = places();
    let ins = (1..inp::COUNT).map(|k| (Socket::input(k as u8), places.ins[k]));
    let outs = (1..out::COUNT).map(|k| (Socket::output(k as u8), places.outs[k]));
    ins.chain(outs)
        .map(|(s, p)| (s, p.distance(at)))
        .filter(|(_, d)| *d <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s)
}

/// The column at the side: the cable that is picked, or how to patch.
fn picked(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, cables: &[(usize, Cable)]) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let dim = |text: &str| {
        egui::RichText::new(text)
            .size(NAME)
            .color(theme::text_dim())
    };
    let Some((k, c)) = state
        .picked
        .and_then(|k| cables.iter().find(|(n, _)| *n == k))
    else {
        ui.add(egui::Label::new(dim(
            "Drag from one socket to another to patch them. Drag a plug off an \
             input to move it, or into nothing to pull it out. Click a cable for \
             how much of it arrives.",
        )));
        if !cables.is_empty() {
            ui.label(dim(&format!("{} of {CABLES} cables in", cables.len())));
        }
        return;
    };
    let (k, c) = (*k, *c);
    ui.horizontal(|ui| {
        let (swatch, _) = ui.allocate_exact_size(vec2(14.0, 10.0), Sense::hover());
        ui.painter()
            .rect_filled(swatch, CornerRadius::same(2), colour(k));
        let title = egui::RichText::new(format!("Cable {}", k + 1)).size(NAME + 1.0);
        ui.label(title.color(theme::text()).strong());
    });
    ui.label(dim(&format!("from {}", Socket::output(c.from).name())));
    ui.label(dim(&format!("to {}", Socket::input(c.to).name())));
    ui.horizontal(|ui| {
        desk.knob(ui, p::cable_amount(k), "amount", Unit::Percent);
        ui.vertical(|ui| {
            ui.add_space(22.0);
            let id = desk.id_of(("pull out", k));
            if desk
                .press(ui, id, "Pull out", "Pull out the cable", false)
                .clicked()
            {
                pull(desk, k);
                state.picked = None;
            }
        });
    });
}
