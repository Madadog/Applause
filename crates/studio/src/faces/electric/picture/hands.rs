//! **What is taken hold of in it**: the pickup and the hammer, each of which is
//! two parameters at once.

use applause_session::keys::electric::make::{along, struck};
use applause_session::keys::electric::params::param as p;
use applause_session::keys::electric::pickup::{Field, Kind};
use egui::{pos2, vec2, Painter, Pos2, Ui};

use super::parts::{jaws, magnet, over_the_string, tip};
use super::{Lay, MM};
use crate::clicks::Twice as _;
use crate::faces::desk::{Desk, Unit};

/// One thing in the picture to take hold of, that is two parameters at once.
struct Held<'t> {
    name: &'t str,
    at: Pos2,
    /// What it says when the mouse is on it.
    says: String,
}

/// Take hold of it. `means` is what the parameters are for where it is put.
fn hold(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    held: Held<'_>,
    params: &[u32],
    means: impl Fn(Pos2) -> Vec<(u32, f32)>,
) {
    let id = desk.id_of(held.name);
    let (resp, to) = desk.handle(ui, painter, held.name, held.at, id);
    if let Some(to) = to {
        desk.drag(ui, &resp, id, &means(to));
    }
    if resp.twice() {
        let rest = params.iter().map(|&id| (id, desk.info(id).default));
        let rest: Vec<(u32, f32)> = rest.collect();
        desk.set(&rest);
        crate::intent::end_drag(ui, id);
    }
    desk.menu(&resp, params[0], Unit::Plain);
    resp.on_hover_text(held.says);
}

const FROM_THE_MAGNET: f32 = 43.0;

pub fn at_the_tine(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>) {
    let (distance, position) = (lay.v.get(p::DISTANCE), lay.v.get(p::POSITION));
    let near = desk.info(p::DISTANCE).clone();
    let axis = lay.axis;
    let tip = lay.tip;
    // What it is aside at one end of the position's travel.
    let most = Field::new(Kind::Tine, 1.0, distance).aside * MM;
    hold(
        desk,
        ui,
        painter,
        Held {
            name: "The pickup",
            at: magnet(lay) + vec2(FROM_THE_MAGNET, 0.0),
            says: format!(
                "The pickup is {distance:.2} mm from the tine: nearer barks. It is {position:.0} % \
                 to the side: straight in front the octave is heard, and further off the note"
            ),
        },
        &[p::DISTANCE, p::POSITION],
        |to| {
            let far = (to.x - FROM_THE_MAGNET - tip) / MM;
            let aside = 100.0 * (to.y - axis) / most;
            vec![
                (p::DISTANCE, far.clamp(near.min, near.max)),
                (p::POSITION, aside.clamp(0.0, 100.0)),
            ]
        },
    );
}

pub fn at_the_slot(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>) {
    let (distance, position) = (lay.v.get(p::DISTANCE), lay.v.get(p::POSITION));
    let near = desk.info(p::DISTANCE).clone();
    let axis = lay.axis;
    let (over, under) = jaws(lay);
    let middle = 0.5 * (over + under);
    // How wide it is for a distance is a straight line: two of its points.
    let wide = |mm: f32| Field::new(Kind::Reed, 0.0, mm).wide * MM;
    let (closest, grows) = (wide(1.0), wide(2.0) - wide(1.0));
    hold(
        desk,
        ui,
        painter,
        Held {
            name: "The edge of the slot",
            at: pos2(lay.tip - 19.0, over - 8.0),
            says: format!("The slot is {distance:.2} mm wide each side: nearer barks"),
        },
        &[p::DISTANCE],
        |to| {
            let mm = 1.0 + (middle - (to.y + 8.0) - closest) / grows;
            vec![(p::DISTANCE, mm.clamp(near.min, near.max))]
        },
    );
    let most = Field::new(Kind::Reed, 1.0, distance).aside * MM;
    hold(
        desk,
        ui,
        painter,
        Held {
            name: "The pickup",
            at: pos2(lay.tip + 17.0, middle),
            says: format!(
                "The reed is {position:.0} % to the side of the slot: in the middle the octave is \
                 heard, and near an edge the note"
            ),
        },
        &[p::POSITION],
        |to| {
            let aside = 100.0 * (to.y - axis) / most;
            vec![(p::POSITION, aside.clamp(0.0, 100.0))]
        },
    );
}

pub fn at_the_string(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>) {
    let (distance, position) = (lay.v.get(p::DISTANCE), lay.v.get(p::POSITION));
    let near = desk.info(p::DISTANCE).clone();
    let axis = lay.axis;
    let (first, _) = over_the_string(lay);
    let (from, to) = (lay.x(along(0.0) as f32), lay.x(along(1.0) as f32));
    const UP: f32 = -15.0;
    hold(
        desk,
        ui,
        painter,
        Held {
            name: "The pickup",
            at: first + vec2(0.0, UP),
            says: format!(
                "The pickup is {position:.0} % of its way along: nearer the end is thinner. It is \
                 {distance:.2} mm from the string: nearer barks"
            ),
        },
        &[p::POSITION, p::DISTANCE],
        |at| {
            let far = (axis - 3.0 - (at.y - UP)) / (0.9 * MM);
            let along = 100.0 * (at.x - from) / (to - from);
            vec![
                (p::POSITION, along.clamp(0.0, 100.0)),
                (p::DISTANCE, far.clamp(near.min, near.max)),
            ]
        },
    );
}

pub fn at_the_hammer(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>) {
    let hard = lay.v.get(p::HARDNESS);
    let at = lay.v.get(p::STRIKE);
    let (from, to) = (lay.x(struck(0.0) as f32), lay.x(struck(1.0) as f32));
    let rests = tip(lay, 1.0);
    // Up and down is how hard it is.
    const TALL: f32 = 0.24;
    let home = rests.y + 17.0;
    hold(
        desk,
        ui,
        painter,
        Held {
            name: "The hammer",
            at: pos2(rests.x, home + TALL * (50.0 - hard)),
            says: format!(
                "The hammer strikes {at:.0} % of its way along, and is {hard:.0} % hard: up is \
                 harder, and brighter"
            ),
        },
        &[p::STRIKE, p::HARDNESS],
        |put| {
            let along = 100.0 * (put.x - from) / (to - from);
            let hard = 50.0 + (home - put.y) / TALL;
            vec![
                (p::STRIKE, along.clamp(0.0, 100.0)),
                (p::HARDNESS, hard.clamp(0.0, 100.0)),
            ]
        },
    );
}
