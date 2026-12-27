//! **The effects at the end**, a panel for each, standing in the order the sound
//! goes through them: left to right, and then the next row. The arrows beside a
//! name move it one place. One that is off is its name and no more.

use applause_session::wavetable::rack::{self, UNITS};
use egui::{pos2, vec2, Align, Align2, Rect, Sense, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::places::{knobs, list, panel, title, Knob, GAP};
use super::super::wires::Wires;
use crate::{a11y, theme};

/// How a number of an effect is written.
fn unit_of(name: &str, max: f32) -> Unit {
    match name {
        "Only above" | "Low cut" | "High cut" | "Low" | "Middle" | "High" if max > 200.0 => {
            Unit::Hz
        }
        "Rate" => Unit::Hz,
        "Threshold" | "Low gain" | "Middle gain" | "High gain" | "Make up" => Unit::Db,
        "Duck" => Unit::Span,
        "Ratio" => Unit::Ratio,
        "Attack" | "Release" | "Pre-delay" | "Delay" => Unit::Ms,
        "Time" | "Decay" => Unit::Seconds,
        "Drive" => Unit::Times,
        "Voices" | "Middle width" => Unit::Plain,
        _ if max == 100.0 => Unit::Share,
        _ if max <= 2.0 => Unit::Percent,
        _ => Unit::Plain,
    }
}

/// The effects in the order they are in: by their places, and those that say
/// the same place as they are numbered.
fn order(desk: &Desk<'_, '_>) -> [usize; UNITS] {
    let mut all: [usize; UNITS] = std::array::from_fn(|n| n);
    all.sort_by_key(|n| desk.value(rack::unit(*n) + rack::PLACE) as i32);
    all
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, wires: &Wires<'_>) {
    const ROWS: usize = UNITS / 2;
    let each = vec2(
        (rect.width() - GAP) * 0.5,
        (rect.height() - GAP * (ROWS - 1) as f32) / ROWS as f32,
    );
    let order = order(desk);
    for (place, n) in order.into_iter().enumerate() {
        let (across, down) = ((place % 2) as f32, (place / 2) as f32);
        let at = pos2(
            rect.min.x + across * (each.x + GAP),
            rect.min.y + down * (each.y + GAP),
        );
        one(
            desk,
            ui,
            Rect::from_min_size(at, each),
            n,
            place,
            &order,
            wires,
        );
    }
}

fn one(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    place: usize,
    order: &[usize; UNITS],
    wires: &Wires<'_>,
) {
    let name = rack::names()[n];
    let inner = panel(ui, rect, "");
    title(ui, rect, Align::Min, |ui| {
        desk.switch(ui, rack::unit(n) + rack::ON, name);
    });
    title(ui, rect, Align::Max, |ui| {
        for (text, by, said) in [(">", 1i32, "later"), ("<", -1, "sooner")] {
            if by < 0 {
                stands(desk, ui, rack::unit(n) + rack::PLACE, place);
            }
            let to = place as i32 + by;
            let id = desk.id_of(("move", n, by));
            let said = format!("{name} {said}");
            let there = (0..UNITS as i32).contains(&to);
            if desk.press(ui, id, text, &said, false).clicked() && there {
                let mut new = *order;
                new.swap(place, to as usize);
                // All of them, since two may have said the same place.
                let all: Vec<(u32, f32)> = new
                    .iter()
                    .enumerate()
                    .map(|(k, n)| (rack::unit(*n) + rack::PLACE, k as f32 + 1.0))
                    .collect();
                desk.set(&all);
            }
        }
    });
    if !desk.is_on(rack::unit(n) + rack::ON) {
        return;
    }
    // What is picked or switched stands beside the name, and the knobs have the
    // row under it to themselves.
    let called = |id: u32| {
        let name = &desk.info(id).name;
        let what = name.split_once(": ").map_or(name.as_str(), |n| n.1);
        what.to_owned()
    };
    let all: Vec<(u32, String)> = rack::knobs(n).map(|id| (id, called(id))).collect();
    let (lists, turned): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(id, _)| !desk.info(*id).choices.is_empty());
    let after = rect.min.x + 104.0;
    title(ui, rect.with_min_x(after), Align::Min, |ui| {
        for (id, name) in &lists {
            let choices = &desk.info(*id).choices;
            let name = name.to_lowercase();
            match choices.len() == 2 && choices[0].1 == "Off" {
                true => drop(desk.switch(ui, *id, &name)),
                false => list(desk, ui, *id, &name, 74.0),
            };
        }
    });
    let turned: Vec<(u32, String, Unit)> = turned
        .into_iter()
        .map(|(id, name)| {
            let unit = unit_of(&name, desk.info(id).max);
            (id, shorter(&name), unit)
        })
        .collect();
    let all: Vec<Knob<'_>> = turned
        .iter()
        .map(|(id, name, unit)| (*id, name.as_str(), *unit, ""))
        .collect();
    // Not spread over the whole width where there are only a few.
    let wide = (all.len() as f32 * 60.0).min(inner.width());
    let inner = Rect::from_min_max(inner.min, pos2(inner.min.x + wide, inner.max.y - 5.0));
    knobs(desk, ui, inner, &all, wires);
}

/// Which place it is in, between the arrows, with the menu every knob has.
fn stands(desk: &mut Desk<'_, '_>, ui: &mut Ui, param: u32, place: usize) {
    let (rect, resp) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::click());
    a11y::slider(&resp, &desk.info(param).name, place as f64 + 1.0);
    let text = format!("{}", place + 1);
    let ink = theme::text_dim();
    small(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        &text,
        ink,
    );
    desk.menu(&resp, param, Unit::Plain);
}

/// A name as it stands over a knob.
fn shorter(name: &str) -> String {
    name.to_lowercase().replace("middle ", "mid ")
}
