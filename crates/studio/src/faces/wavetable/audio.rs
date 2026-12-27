//! **What pushes what at the speed of sound**: a table with a column for each
//! thing that pushes and a row for each that is pushed. Drag a cell up or down;
//! double-click it for nothing. Which of an oscillator it pushes, its phase or
//! its level or something else, is written in the cell, and picked beside the
//! table for the one that was touched last.
//!
//! The table is one shape and its words, whatever is in it.

use applause_session::wavetable::params::{
    self, cell, knob, osc, way, Module, Way, OSCS, PUSHED, PUSHERS, PUSHER_NAMES,
};
use applause_session::wavetable::told;
use egui::{pos2, vec2, Align, Align2, CursorIcon, FontId, Mesh, Rect, Sense, Shape, Stroke};
use egui::{StrokeKind, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::places::{panel, row, split};
use super::super::plot;
use super::super::wires::{self, Wires};
use super::{cell_of, State};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// Room for the names beside and over it.
const LEFT: f32 = 92.0;
const OVER: f32 = 22.0;
/// What is beside the table.
const BESIDE: f32 = 268.0;

const SHORT: [&str; PUSHERS] = [
    "Osc 1", "Osc 2", "Osc 3", "Sub", "Noise", "Filter 1", "Filter 2",
];

fn row_name(to: usize) -> String {
    match to {
        t if t < OSCS => PUSHER_NAMES[t].to_owned(),
        t => format!("Filter {} cutoff", t - OSCS + 1),
    }
}

/// The cell beside the table: the one that was touched last, or the first with
/// anything in it.
fn picked(desk: &Desk<'_, '_>, state: &State) -> (usize, usize) {
    let all = (0..PUSHED).flat_map(|to| (0..PUSHERS).map(move |from| (to, from)));
    let first = || {
        let mut used = all.filter(|(to, from)| desk.value(cell(*to, *from)) != 0.0);
        used.next().unwrap_or((0, 1))
    };
    state.picked.unwrap_or_else(first)
}

/// Whether it is something pushing itself.
fn itself(to: usize, from: usize) -> bool {
    match to < OSCS {
        true => from == to,
        // The filters are the last of what pushes.
        false => from + PUSHED == to + PUSHERS,
    }
}

/// Where a cell is.
fn place(rect: Rect, to: usize, from: usize) -> Rect {
    let wide = (rect.width() - LEFT) / PUSHERS as f32;
    // The filters are a little apart from the oscillators.
    let high = (rect.height() - OVER - 8.0) / PUSHED as f32;
    let apart = if to >= OSCS { 8.0 } else { 0.0 };
    let at = vec2(LEFT + from as f32 * wide, OVER + to as f32 * high + apart);
    Rect::from_min_size(rect.min + at, vec2(wide, high)).shrink(1.5)
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let [left, right] = split(rect, [rect.width() - BESIDE - 6.0, 0.0]);
    let inner = panel(
        ui,
        left,
        "What each of these does to the ones on the left, at the speed of sound: drag one up or down",
    );
    table(desk, ui, inner, now, state, wires);
    let inner = panel(ui, right, "");
    beside(desk, ui, inner, state);
}

fn table(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let picked = picked(desk, state);
    let mut fills = Mesh::default();
    let mut words = Vec::new();
    let mut dropped = None;
    for to in 0..PUSHED {
        for from in 0..PUSHERS {
            let rect = place(rect, to, from);
            let param = cell(to, from);
            let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
            let value = desk.value(param);
            a11y::slider(&resp, &desk.info(param).name, value.into());
            let shown = match resp.twice() {
                true => {
                    desk.set(&[(param, 0.0)]);
                    intent::end_drag(ui, desk.id(param));
                    0.0
                }
                false => desk.turn(ui, &resp, param, value),
            };
            desk.menu(&resp, param, Unit::Percent);
            if resp.is_pointer_button_down_on() || resp.dragged() {
                state.picked = Some((to, from));
            }
            let hot = resp.hovered() || picked == (to, from);
            let ground = theme::slot();
            let ground = if itself(to, from) {
                ground.lerp_to_gamma(theme::text_dim(), 0.14)
            } else {
                ground
            };
            let ground = if hot {
                ground.lerp_to_gamma(theme::text(), 0.06)
            } else {
                ground
            };
            fills.add_colored_rect(rect, ground);
            // From the bottom for as much as it is over nothing, and from the
            // top, in another colour, for as much as it is under.
            let is = now.map_or(shown, |r| r[told::CELLS + PUSHERS * to + from]);
            let tint = match shown < 0.0 {
                true => crate::visualiser::tint(6),
                false => desk.accent,
            };
            for (v, much) in [(shown, 0.34), (is, 0.3)] {
                if v == 0.0 {
                    continue;
                }
                let well = rect.shrink(1.0);
                let high = well.height() * v.abs().min(1.0);
                let y = match v < 0.0 {
                    true => well.min.y..=well.min.y + high,
                    false => well.max.y - high..=well.max.y,
                };
                fills.add_colored_rect(
                    Rect::from_x_y_ranges(well.x_range(), y),
                    tint.gamma_multiply(much),
                );
            }
            let quiet = theme::text_dim();
            if shown != 0.0 {
                let how = match to < OSCS {
                    true => way_name(desk, to, Way::at(desk.value(way(to, from)))),
                    false => "cutoff".into(),
                };
                words.push((
                    rect.center() - vec2(0.0, 7.0),
                    format!("{:.0}", shown * 100.0),
                    theme::text(),
                    13.0,
                ));
                words.push((rect.center() + vec2(0.0, 9.0), how, quiet, 10.0));
            } else if itself(to, from) {
                words.push((
                    rect.center(),
                    "itself".into(),
                    quiet.gamma_multiply(0.7),
                    10.0,
                ));
            }
            for (k, wire) in wires.on(cell_of(to, from)).enumerate() {
                let r = if wires.lit(wire) { 3.0 } else { 2.0 };
                let at = pos2(rect.max.x - 5.0 - 6.0 * k as f32, rect.max.y - 5.0);
                let dot = Rect::from_center_size(at, vec2(2.0 * r, 2.0 * r));
                fills.add_colored_rect(dot, wires::colour(wire.from));
            }
            if desk.automated(param) {
                let at = Rect::from_min_size(rect.min + vec2(3.0, 3.0), vec2(3.0, 3.0));
                fills.add_colored_rect(at, theme::lane_curve());
            }
            // A chip is caught once everything is drawn, or its ring is under it.
            if resp.contains_pointer() {
                dropped = Some((resp.clone(), cell_of(to, from)));
            }
            resp.on_hover_cursor(CursorIcon::ResizeVertical);
        }
    }
    let p = ui.painter();
    p.add(Shape::mesh(fills));
    let chosen = place(rect, picked.0, picked.1);
    p.rect_stroke(
        chosen,
        2.0,
        Stroke::new(1.0, theme::text_dim()),
        StrokeKind::Outside,
    );
    for (at, text, ink, size) in words {
        p.text(
            at,
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(size),
            ink,
        );
    }
    for (from, name) in SHORT.into_iter().enumerate() {
        let cell = place(rect, 0, from);
        let ink = if picked.1 == from {
            theme::text()
        } else {
            theme::text_dim()
        };
        let at = pos2(cell.center().x, rect.min.y + OVER * 0.5);
        small(p, at, Align2::CENTER_CENTER, name, ink);
    }
    for to in 0..PUSHED {
        let cell = place(rect, to, 0);
        let ink = if picked.0 == to {
            theme::text()
        } else {
            theme::text_dim()
        };
        let at = pos2(rect.min.x + 2.0, cell.center().y);
        small(p, at, Align2::LEFT_CENTER, &row_name(to), ink);
    }
    if let Some((resp, to)) = dropped {
        wires.catch(desk, ui, &resp, None, to);
    }
}

/// What a way is called for an oscillator: the first and the second knob of its
/// module by their names.
fn way_name(desk: &Desk<'_, '_>, to: usize, w: Way) -> String {
    let m = Module::at(desk.value(osc(to, knob::MODULE)));
    let moving = params::moving_of(m);
    let called = |k: usize| {
        moving.get(k).map(|what| {
            let name = &desk.info(osc(to, *what)).name;
            name.split_once(": ")
                .map_or(name.as_str(), |n| n.1)
                .to_lowercase()
        })
    };
    let own = match w {
        Way::Shape => called(0),
        Way::Second => called(1),
        _ => None,
    };
    own.unwrap_or_else(|| Way::NAMES[w as usize].to_lowercase())
}

fn about(w: Way) -> &'static str {
    match w {
        Way::Phase => "Forwards and back in its turn, up to twice round: what an FM synthesiser does. The pitch stays.",
        Way::Frequency => "Faster and slower, through nothing and out the other side. A slow one is heard as a vibrato.",
        Way::Level => "Louder and softer.",
        Way::Ring => "Multiplied by it: at the top the note is gone, and what is left is the sums and the differences.",
        Way::Shape => "The first knob of what it is made of: for a table, the place in it.",
        Way::Second => "And the second: for a table, how much of the first warp.",
    }
}

/// The cell that was touched last, and all there is to say about it.
fn beside(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &State) {
    let (to, from) = picked(desk, state);
    let line = |y: f32, high: f32| {
        Rect::from_min_size(
            pos2(rect.min.x, rect.min.y - 14.0 + y),
            vec2(rect.width(), high),
        )
    };
    let p = ui.painter();
    let title = match itself(to, from) {
        true => format!("{} on itself", PUSHER_NAMES[from]),
        false => format!("{} on {}", PUSHER_NAMES[from], row_name(to).to_lowercase()),
    };
    p.text(
        line(0.0, 16.0).left_center(),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.5),
        theme::text(),
    );
    let amount = desk.value(cell(to, from));
    let mut words = String::new();
    let mut y = 24.0;
    if to < OSCS {
        let param = way(to, from);
        let now = Way::at(desk.value(param));
        for w in Way::ALL {
            let name = way_name(desk, to, w);
            let mut capital = name.chars();
            let name: String = capital
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(capital)
                .collect();
            row(ui, line(y, 22.0), Align::Min, |ui| {
                let id = desk.id(param).with(w as u8);
                let said = format!("{}: {}", desk.info(param).name, Way::NAMES[w as usize]);
                let resp = desk.press(ui, id, &name, &said, now == w);
                desk.menu(&resp, param, Unit::Plain);
                if resp.clicked() {
                    desk.set(&[(param, w as u8 as f32)]);
                }
            });
            y += 24.0;
        }
        words = about(now).into();
        if now == Way::Phase && amount != 0.0 {
            let index = params::MOST_TURNS * amount * amount.abs() * std::f32::consts::TAU;
            words += &format!(
                "\n\nPushed by a sine as loud as it goes, that is an index of {:.2}.",
                index.abs()
            );
        }
    } else {
        words += "The cutoff goes up and down with it.";
        let far = params::MOST_OCTAVES * amount * amount.abs();
        words += &format!(
            "\n\nPushed by a sine as loud as it goes, that is {:.2} octaves either way.",
            far.abs()
        );
    }
    if from > OSCS + 1 {
        words += "\n\nWhat a filter lets out gets here a third of a thousandth of a second late.";
    }
    let from_off = from < OSCS && !super::takes_part(desk, from);
    if from_off {
        words += &format!("\n\n{} is off, and what is off pushes nothing. To push and not be heard, turn it on with its level at nothing.", PUSHER_NAMES[from]);
    }
    let galley = ui.painter().layout(
        words,
        FontId::proportional(11.0),
        theme::text_dim(),
        rect.width(),
    );
    let high = galley.size().y;
    ui.painter()
        .galley(line(y + 6.0, 10.0).min, galley, theme::text_dim());
    let top = line(y + 6.0, 0.0).min.y + high + 12.0;
    let picture = Rect::from_min_max(pos2(rect.min.x, top), rect.max);
    if picture.height() > 40.0 && to < OSCS {
        sidebands(
            desk,
            ui,
            picture,
            amount,
            Way::at(desk.value(way(to, from))),
        );
    }
}

/// What it makes of a plain sine pushed by another, five times slower: the
/// waves of theory, and only a picture.
fn sidebands(desk: &Desk<'_, '_>, ui: &Ui, rect: Rect, amount: f32, w: Way) {
    use std::f32::consts::TAU;
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    well.hline(rect.x_range(), rect.center().y, plot::rule());
    let much = amount * amount.abs();
    let push = |x: f32| (TAU * x).sin();
    let at = |x: f32| {
        let turn = 6.0 * x;
        let sine = |t: f32| (TAU * t).sin();
        match w {
            Way::Phase => sine(turn + params::MOST_TURNS * much * push(x)),
            Way::Frequency => sine(turn - 6.0 * params::MOST_TURNS * much * (TAU * x).cos() / TAU),
            Way::Level => sine(turn) * (1.0 + amount * push(x)) * 0.5,
            Way::Ring => sine(turn) * (1.0 - amount.abs() + amount * push(x)),
            Way::Shape | Way::Second => {
                let y = sine(turn);
                let lean = 0.5 + 0.5 * amount * push(x);
                y * (1.0 - lean) + lean * y.signum() * 0.8
            }
        }
    };
    let many = rect.width() as usize * 2;
    let line = (0..=many).map(|k| {
        let x = k as f32 / many as f32;
        let y = rect.center().y - 0.4 * rect.height() * at(x);
        pos2(rect.min.x + x * rect.width(), y)
    });
    let line = line.collect();
    plot::fine_line(&well, line, Stroke::new(1.4, desk.accent));
    let at = rect.left_bottom() + vec2(5.0, -7.0);
    small(
        &well,
        at,
        Align2::LEFT_CENTER,
        "a sine pushed by one six times slower",
        theme::text_dim(),
    );
    plot::rim(&well, rect);
}
