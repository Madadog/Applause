//! **The page of the amplifier**: the pedals on the floor, the amplifier with
//! its knobs, and the loudspeaker with a microphone before it, in the order the
//! sound goes through them.
//!
//! A pedal has a lamp, which is lit while it does something, and a switch for a
//! foot; the knobs in it are what it sets. The cabinet is drawn twice, from in
//! front, to see what it is, and from above, to put the microphone where it is to
//! stand: the two ways that can be dragged are the two knobs beside it.

use applause_session::strings::params::{param as p, Values};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Margin, Rect, Sense, Stroke, StrokeKind, Ui,
};

use super::Knob;
use crate::faces::controls::small;
use crate::faces::desk::{Desk, Unit};
use crate::{a11y, theme};

/// A pedal: what is written on it, its colour, what turns it on and where its
/// foot puts that.
struct Pedal {
    name: &'static str,
    colour: Color32,
    main: u32,
    on: f32,
}

const GATE: Pedal = Pedal {
    name: "Gate",
    colour: Color32::from_rgb(0x8a, 0x93, 0xa6),
    main: p::GATE,
    on: 45.0,
};
const BOOST: Pedal = Pedal {
    name: "Boost",
    colour: Color32::from_rgb(0x4f, 0xa8, 0x5a),
    main: p::BOOST,
    on: 40.0,
};
const DIRT: Pedal = Pedal {
    name: "Distortion",
    colour: Color32::from_rgb(0xd9, 0x7a, 0x2b),
    main: p::DIRT,
    on: 1.0,
};
const UNDER: Pedal = Pedal {
    name: "Octave",
    colour: Color32::from_rgb(0x4b, 0x7f, 0xc9),
    main: p::UNDER,
    on: 50.0,
};
const WAH: Pedal = Pedal {
    name: "Wah",
    colour: Color32::from_rgb(0xa6, 0x5a, 0xb8),
    main: p::WAH,
    on: 1.0,
};

/// How high what is in a pedal is, so that they stand level.
const INSIDE: f32 = 108.0;
const CAB: f32 = 128.0;

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    ui.horizontal_top(|ui| {
        pedal(desk, ui, v, &GATE, |desk, ui| {
            desk.knobs(
                ui,
                &[
                    (p::GATE, "gate", Unit::Share),
                    (p::SHUTS, "shuts in", Unit::Ms),
                ],
            );
        });
        pedal(desk, ui, v, &BOOST, |desk, ui| {
            desk.knobs(
                ui,
                &[
                    (p::BOOST, "boost", Unit::Share),
                    (p::TIGHT, "tight", Unit::Share),
                ],
            );
        });
        pedal(desk, ui, v, &DIRT, |desk, ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    desk.dim = v.get(p::DIRT) < 0.5;
                    desk.knobs(
                        ui,
                        &[
                            (p::DIRT_MUCH, "how much", Unit::Share),
                            (p::DIRT_TONE, "tone", Unit::Share),
                        ],
                    );
                    desk.dim = false;
                });
                desk.choice(ui, p::DIRT, "which", 112.0);
            });
        });
        pedal(desk, ui, v, &UNDER, |desk, ui| {
            desk.knobs(ui, &[(p::UNDER, "below", Unit::Share)]);
        });
        pedal(desk, ui, v, &WAH, |desk, ui| {
            ui.vertical(|ui| {
                desk.knobs(ui, &[(p::TREADLE, "treadle", Unit::Share)]);
                desk.choice(ui, p::WAH, "goes", 112.0);
            });
        });
    });
    head(desk, ui, v);
    ui.horizontal_top(|ui| cabinet(desk, ui, v));
}

/// One of them: its lamp and its name at the top, what it sets, and its switch.
fn pedal(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    v: &Values,
    which: &Pedal,
    inside: impl FnOnce(&mut Desk<'_, '_>, &mut Ui),
) {
    let on = v.get(which.main) > 0.5;
    let paint = theme::row_alt().lerp_to_gamma(which.colour, if on { 0.30 } else { 0.14 });
    egui::Frame::new()
        .fill(paint)
        .stroke(Stroke::new(
            1.0,
            theme::grid().lerp_to_gamma(which.colour, 0.55),
        ))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
                let top = ui.cursor().min;
                let shown = ui.allocate_ui(vec2(0.0, INSIDE + 14.0), |ui| {
                    ui.set_min_height(INSIDE + 14.0);
                    ui.add_space(14.0);
                    ui.horizontal_top(|ui| inside(desk, ui));
                });
                let wide = shown.response.rect.width().max(70.0);
                let painter = ui.painter();
                lamp(painter, top + vec2(5.0, 6.0), which.colour, on);
                small(
                    painter,
                    top + vec2(14.0, 6.0),
                    Align2::LEFT_CENTER,
                    which.name,
                    theme::text(),
                );
                foot(desk, ui, which, on, wide);
            });
        });
}

/// A lamp, lit or not.
fn lamp(painter: &egui::Painter, at: egui::Pos2, colour: Color32, on: bool) {
    let lit = colour.lerp_to_gamma(Color32::WHITE, 0.45);
    if on {
        painter.circle_filled(at, 6.0, lit.gamma_multiply(0.30));
    }
    let fill = if on { lit } else { theme::void() };
    painter.circle(at, 3.2, fill, Stroke::new(1.0, theme::grid_bar()));
}

/// The switch at the bottom of a pedal.
fn foot(desk: &mut Desk<'_, '_>, ui: &mut Ui, which: &Pedal, on: bool, wide: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(wide, 18.0), Sense::hover());
    let id = desk.id_of(("foot", which.main));
    let resp = ui.interact(
        Rect::from_center_size(rect.center(), vec2(34.0, 18.0)),
        id,
        Sense::click(),
    );
    a11y::toggle(&resp, format!("{} pedal", which.name), on);
    let ring = if resp.hovered() {
        theme::text()
    } else {
        theme::text_dim()
    };
    let painter = ui.painter();
    painter.circle(rect.center(), 8.0, theme::slot(), Stroke::new(1.5, ring));
    painter.circle_stroke(
        rect.center(),
        4.5,
        Stroke::new(1.0, ring.gamma_multiply(0.6)),
    );
    if resp.clicked() {
        desk.set(&[(which.main, if on { 0.0 } else { which.on })]);
    }
}

const TONE: [Knob; 7] = [
    (p::BASS, "bass", Unit::Share),
    (p::MIDDLE, "middle", Unit::Share),
    (p::TREBLE, "treble", Unit::Share),
    (p::PRESENCE, "presence", Unit::Share),
    (p::AMP_DEPTH, "depth", Unit::Share),
    (p::MASTER, "master", Unit::Share),
    (p::SAG, "sag", Unit::Share),
];

/// The amplifier: its cloth, and under it the plate with the knobs.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let valves = v.get(p::AMP) > 0.5;
    let on = valves || v.get(p::DRIVE) > 0.0;
    egui::Frame::new()
        .fill(theme::void())
        .stroke(Stroke::new(1.0, theme::grid_bar()))
        .corner_radius(6)
        .inner_margin(Margin::same(6))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 5.0);
                let (cloth, _) =
                    ui.allocate_exact_size(vec2(super::WIDTH - 32.0, 18.0), Sense::hover());
                let painter = ui.painter_at(cloth);
                weave(&painter, cloth);
                lamp(&painter, cloth.right_center() - vec2(14.0, 0.0), LIT, on);
                egui::Frame::new()
                    .fill(theme::row_alt())
                    .corner_radius(3)
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(cloth.width() - 16.0);
                        ui.horizontal_top(|ui| {
                            desk.choice(ui, p::AMP, "amplifier", 138.0);
                            desk.knobs(ui, &[(p::DRIVE, "gain", Unit::Share)]);
                            desk.dim = !valves;
                            desk.knobs(ui, &TONE);
                            desk.dim = false;
                            desk.knobs(ui, &[(p::CLEAN, "clean below", Unit::Hz)]);
                        });
                    });
            });
        });
}

/// The colour of a lamp in an amplifier.
const LIT: Color32 = Color32::from_rgb(0xe0, 0x4a, 0x32);

/// Cloth: two lots of threads.
fn weave(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, CornerRadius::same(3), theme::row_alt());
    let thread = Stroke::new(1.0, theme::grid());
    let mut x = rect.min.x - rect.height();
    while x < rect.max.x {
        painter.line_segment(
            [pos2(x, rect.max.y), pos2(x + rect.height(), rect.min.y)],
            thread,
        );
        painter.line_segment(
            [pos2(x, rect.min.y), pos2(x + rect.height(), rect.max.y)],
            thread,
        );
        x += 6.0;
    }
}

/// What a cabinet looks like: how many loudspeakers side by side and one over
/// the other, how big they are in it, and whether its back is open.
fn built(cabinet: usize) -> (usize, usize, f32, bool) {
    match cabinet {
        1 => (1, 1, 0.80, true),
        3 => (1, 1, 0.92, false),
        2 | 4 | 5 => (2, 2, 0.88, false),
        6 => (2, 1, 0.88, true),
        7 => (1, 1, 0.66, false),
        8 => (2, 4, 0.86, false),
        9 => (1, 1, 0.94, false),
        _ => (0, 0, 0.0, false),
    }
}

fn cabinet(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let which = v.get(p::CABINET) as usize;
    let (across, up, size, open) = built(which);
    let (front, _) = ui.allocate_exact_size(vec2(CAB, CAB), Sense::hover());
    let painter = ui.painter_at(front);
    let edge = Stroke::new(1.0, theme::grid_bar());
    if across == 0 {
        painter.rect(front, 6.0, theme::row_alt(), edge, StrokeKind::Inside);
        small(
            &painter,
            front.center(),
            Align2::CENTER_CENTER,
            "No cabinet",
            theme::text_dim(),
        );
    } else {
        // As wide and as high as what is in it, the box being as deep as high.
        let cell = (CAB / across.max(up) as f32).min(CAB);
        let box_ =
            Rect::from_center_size(front.center(), vec2(cell * across as f32, cell * up as f32));
        painter.rect(box_, 6.0, theme::void(), edge, StrokeKind::Inside);
        for k in 0..across * up {
            let (i, j) = (k % across, k / across);
            let at = box_.min + vec2((i as f32 + 0.5) * cell, (j as f32 + 0.5) * cell);
            // The microphone is before the first of them.
            speaker(&painter, at, 0.5 * size * (cell - 8.0), k == 0);
        }
        if open {
            let said = "open back";
            small(
                &painter,
                box_.center_bottom() - vec2(0.0, 8.0),
                Align2::CENTER_CENTER,
                said,
                theme::text_dim(),
            );
        }
    }
    desk.dim = across == 0;
    above(desk, ui, v);
    desk.dim = false;
    desk.section(ui, "Cabinet and microphone", |desk, ui| {
        desk.choice(ui, p::CABINET, "cabinet", 138.0);
        desk.dim = across == 0;
        desk.knobs(
            ui,
            &[
                (p::MIC_EDGE, "off middle", Unit::Share),
                (p::MIC_FAR, "further off", Unit::Share),
                (p::MIC_OTHER, "ribbon", Unit::Share),
            ],
        );
        desk.dim = false;
    });
}

/// One loudspeaker from in front.
fn speaker(painter: &egui::Painter, at: egui::Pos2, radius: f32, heard: bool) {
    let line = match heard {
        true => super::accent().gamma_multiply(0.8),
        false => theme::grid_bar(),
    };
    painter.circle(at, radius, theme::row_alt(), Stroke::new(1.5, line));
    painter.circle_stroke(at, 0.82 * radius, Stroke::new(1.0, theme::grid()));
    painter.circle_filled(at, 0.30 * radius, theme::slot());
}

/// Seen from above: the paper of the loudspeaker, and the microphone before it.
fn above(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let (rect, _) = ui.allocate_exact_size(vec2(210.0, CAB), Sense::hover());
    let painter = ui.painter_at(rect);
    let edge = Stroke::new(1.0, theme::grid());
    painter.rect(rect, 5.0, crate::faces::well(), edge, StrokeKind::Inside);
    let faint = if desk.dim { 0.4 } else { 1.0 };
    let paper = Stroke::new(2.0, theme::text_dim().gamma_multiply(faint));
    // The paper goes back to the middle, and the box is behind it.
    let (middle, half) = (rect.center().x - 40.0, 56.0);
    let top = rect.min.y + 26.0;
    let dome = 14.0;
    painter.line_segment(
        [pos2(rect.min.x + 4.0, top), pos2(middle - half, top)],
        paper,
    );
    painter.line_segment(
        [pos2(middle + half, top), pos2(rect.max.x - 4.0, top)],
        paper,
    );
    for side in [-1.0, 1.0] {
        painter.line_segment(
            [
                pos2(middle + side * half, top),
                pos2(middle + side * dome, top - 14.0),
            ],
            paper,
        );
    }
    painter.line_segment(
        [
            pos2(middle - dome, top - 14.0),
            pos2(middle + dome, top - 14.0),
        ],
        paper,
    );
    let corner = rect.right_bottom() - vec2(6.0, 9.0);
    small(
        &painter,
        corner,
        Align2::RIGHT_CENTER,
        "from above",
        theme::text_dim(),
    );
    // From the middle to the edge, and from the cloth to as far as it goes.
    let reach = rect.max.y - 12.0 - (top + 8.0);
    let at = pos2(
        middle + half * 0.01 * v.get(p::MIC_EDGE),
        top + 8.0 + reach * 0.01 * v.get(p::MIC_FAR),
    );
    if desk.dim {
        return;
    }
    let stand = Stroke::new(3.0, theme::text_dim());
    painter.line_segment([at, at + vec2(0.0, 22.0)], stand);
    let id = desk.id_of("microphone");
    let (resp, to) = desk.handle(ui, &painter, "Microphone", at, id);
    if let Some(to) = to {
        let edge = 100.0 * (to.x - middle) / half;
        let far = 100.0 * (to.y - top - 8.0) / reach;
        let moved = [
            (p::MIC_EDGE, edge.clamp(0.0, 100.0)),
            (p::MIC_FAR, far.clamp(0.0, 100.0)),
        ];
        desk.drag(ui, &resp, id, &moved);
    }
}
