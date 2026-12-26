//! **The effects at the end**, a panel for each, standing in the order the sound
//! goes through them: left to right, and then the next row. The arrows beside a
//! name move it one place.

use applause_session::wavetable::rack::{self, UNITS};
use egui::{pos2, vec2, Align, Rect, Ui};

use super::super::desk::{Desk, Unit};
use super::super::wires::Wires;
use super::places::{items, panel, title, Item, GAP};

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
        desk.switch(
            ui,
            rack::unit(n) + rack::ON,
            &format!("{}  {name}", place + 1),
        );
    });
    title(ui, rect, Align::Max, |ui| {
        for (text, by, said) in [(">", 1i32, "later"), ("<", -1, "sooner")] {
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
    let was = desk.dim;
    desk.dim = !desk.is_on(rack::unit(n) + rack::ON);
    let mut names: Vec<(u32, String, Unit, bool, bool)> = Vec::new();
    for id in rack::knobs(n) {
        let info = desk.info(id);
        let what = info
            .name
            .split_once(": ")
            .map_or(info.name.as_str(), |n| n.1);
        let unit = unit_of(what, info.max);
        let two = info.choices.len() == 2 && info.choices[0].1 == "Off";
        names.push((id, what.to_lowercase(), unit, !info.choices.is_empty(), two));
    }
    let all: Vec<(f32, Item<'_>)> = names
        .iter()
        .map(|(id, name, unit, list, two)| match (list, two) {
            (_, true) => (1.0, Item::Switch(*id, name.as_str())),
            (true, _) => (1.5, Item::List(*id, name.as_str())),
            _ => (1.0, Item::Knob((*id, name.as_str(), *unit, ""))),
        })
        .collect();
    let whole: f32 = all.iter().map(|a| a.0).sum();
    // Not spread over the whole width where there are only a few.
    let wide = (whole * 52.0).min(inner.width());
    items(desk, ui, inner.with_max_x(inner.min.x + wide), &all, wires);
    desk.dim = was;
}
