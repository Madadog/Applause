//! **The drawbars**, as they are on the thing itself: pulled out, towards who
//! plays, each brings in one of the pitches a note is made of. Brown are the
//! two under the note, white is the note and its octaves, and black are its
//! fifths and its third.
//!
//! A bar stops at every whole number, and with Shift between them. Over each
//! nine is what they are written as, which can be typed: `88 8000 000`.

use applause_session::keys::knobs::Values;
use applause_session::keys::organ::params::{param as p, FEET};
use applause_session::keys::organ::registration;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Painter, Rect, Sense, Stroke,
    StrokeKind, TextEdit, Ui,
};

use super::accent;
use crate::faces::controls::{small, wheel, NAME};
use crate::faces::desk::{Desk, Unit};
use crate::faces::{ink, plot, well};
use crate::{a11y, intent, theme};

/// How wide a bar is, how far one of its steps, and how big what it is held by.
const WIDE: f32 = 26.5;
const STEP: f32 = 13.5;
const GRIP: f32 = 27.0;
/// Where the bars come out, and where what is written under them is, from the
/// top.
const OUT: f32 = 46.0;
const FOOT: f32 = 205.0;

const BROWN: Color32 = Color32::from_rgb(0x7d, 0x4b, 0x2a);
const WHITE: Color32 = Color32::from_rgb(0xec, 0xe8, 0xdc);
const BLACK: Color32 = Color32::from_rgb(0x25, 0x27, 0x2d);

/// The colour of each of the nine.
const COLOURS: [Color32; 9] = [
    BROWN, BROWN, WHITE, WHITE, BLACK, WHITE, BLACK, BLACK, WHITE,
];

/// Bars side by side.
struct Group {
    name: &'static str,
    first: u32,
    count: usize,
    x: f32,
}

const GROUPS: [Group; 3] = [
    Group {
        name: "Upper",
        first: p::UPPER,
        count: 9,
        x: 10.0,
    },
    Group {
        name: "Lower",
        first: p::LOWER,
        count: 9,
        x: 10.0 + 9.0 * WIDE + 11.0,
    },
    Group {
        name: "Pedals",
        first: p::PEDALS,
        count: 2,
        x: 10.0 + 18.0 * WIDE + 22.0,
    },
];

/// Whether any key works the upper drawbars, the lower and the pedals'.
pub fn used(v: &Values) -> [bool; 3] {
    let manual = v.pick(p::MANUAL);
    [
        matches!(manual, 0 | 2),
        matches!(manual, 1 | 2) || v.on(p::LOWER_BELOW),
        manual == 3 || v.on(p::PEDALS_BELOW),
    ]
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    v: &Values,
    typed: &mut [Option<String>; 2],
) {
    crate::calm::here(ui, rect);
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    // What they come out of.
    let console = rect.with_max_y(rect.min.y + OUT);
    painter.rect_filled(console, CornerRadius::same(4), theme::row_alt());
    painter.hline(
        rect.x_range(),
        console.max.y,
        Stroke::new(1.0, theme::grid_bar()),
    );
    let used = used(v);
    for (n, group) in GROUPS.iter().enumerate() {
        let x = rect.min.x + group.x;
        let end = x + group.count as f32 * WIDE;
        let name = match used[n] {
            true => theme::text(),
            false => theme::text_dim(),
        };
        let at = pos2(x + 2.0, rect.min.y + 13.0);
        let said = small(&painter, at, Align2::LEFT_CENTER, group.name, name);
        if n < 2 {
            write(desk, ui, group, pos2(end, at.y), v, &mut typed[n]);
            if !used[n] {
                let at = pos2(said.max.x + 6.0, at.y);
                let none = "no key";
                small(&painter, at, Align2::LEFT_CENTER, none, theme::text_dim());
            }
        }
        for k in 0..group.count {
            let bar = Rect::from_min_max(
                pos2(x + k as f32 * WIDE, console.max.y - 16.0),
                pos2(x + (k + 1) as f32 * WIDE, rect.max.y),
            );
            // Percussion is made from the last of the upper ones' contacts.
            let taken = n == 0 && k == 8 && v.on(p::PERCUSSION) && v.on(p::TAKES);
            one(desk, ui, &painter, bar, group, k, used[n] && !taken);
        }
    }
    plot::rim(&painter, rect);
}

/// One of them, `at` from the first of its group; `lit` is whether it does
/// anything as things are.
fn one(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    painter: &Painter,
    rect: Rect,
    group: &Group,
    at: usize,
    lit: bool,
) {
    let param = group.first + at as u32;
    let id = desk.id(param);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let (value, driven) = desk.reads(param);
    a11y::slider(&resp, &desk.info(param).name, value.into());
    let shown = pull(desk, ui, &resp, param, value, rect.min.y + 16.0);
    desk.menu(&resp, param, Unit::Plain);

    // The pedals' two are the first and the third of nine.
    let which = if group.count == 2 { 2 * at } else { at };
    let colour = if group.count == 2 {
        BROWN
    } else {
        COLOURS[which]
    };
    let faint = |c: Color32| match lit {
        true => c,
        false => well().lerp_to_gamma(c, 0.45),
    };
    let x = rect.center().x;
    let slot = rect.min.y + 16.0;
    small(
        painter,
        pos2(x, slot - 5.0),
        Align2::CENTER_BOTTOM,
        FEET[which],
        theme::text_dim(),
    );
    // The rod, with a number at every step: the one at the edge says how far it
    // is out.
    let end = slot + shown * STEP;
    let rod = Rect::from_min_max(pos2(x - 7.0, slot), pos2(x + 7.0, end + 2.0));
    painter.rect_filled(
        rod,
        0.0,
        faint(well().lerp_to_gamma(theme::text_dim(), 0.32)),
    );
    for n in 1..=8 {
        let y = slot + (shown - n as f32 + 0.5) * STEP;
        if y < slot + 0.3 * STEP {
            break;
        }
        let number = ["1", "2", "3", "4", "5", "6", "7", "8"][n - 1];
        let near = y < slot + STEP;
        let dim = if near {
            theme::text()
        } else {
            theme::text_dim()
        };
        small(
            painter,
            pos2(x, y),
            Align2::CENTER_CENTER,
            number,
            faint(dim),
        );
    }
    let grip = Rect::from_min_size(pos2(x - 11.0, end), vec2(22.0, GRIP));
    let held = resp.hovered() || resp.dragged();
    let edge = match (held, driven) {
        (true, _) => Stroke::new(1.5, accent()),
        (_, true) => Stroke::new(1.5, theme::lane_curve()),
        _ => Stroke::new(1.0, well().lerp_to_gamma(theme::text_dim(), 0.7)),
    };
    painter.rect(
        grip,
        CornerRadius {
            nw: 2,
            ne: 2,
            sw: 7,
            se: 7,
        },
        faint(colour),
        edge,
        StrokeKind::Inside,
    );
    // Where a finger goes.
    let light = ink(colour).gamma_multiply(0.28);
    for k in 0..3 {
        let y = grip.min.y + 8.0 + 4.0 * k as f32;
        painter.hline(x - 6.0..=x + 6.0, y, Stroke::new(1.0, faint(light)));
    }
    let foot = pos2(x, rect.min.y + 16.0 + FOOT - OUT);
    let said = match (shown - shown.round()).abs() < 0.05 {
        true => format!("{shown:.0}"),
        false => format!("{shown:.1}"),
    };
    let dim = match shown > 0.05 && lit {
        true => theme::text(),
        false => theme::text_dim(),
    };
    small(painter, foot, Align2::CENTER_CENTER, &said, dim);
    resp.on_hover_cursor(CursorIcon::ResizeVertical);
}

/// What the mouse does to one: pulls it, puts it where it is pressed, or moves
/// it by a step. Where it is then.
fn pull(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &egui::Response,
    param: u32,
    value: f32,
    slot: f32,
) -> f32 {
    let id = desk.id(param);
    let fine = ui.input(|i| i.modifiers.shift);
    let stops = |v: f32| {
        let v = v.clamp(0.0, 8.0);
        if fine {
            v
        } else {
            v.round()
        }
    };
    let held = id.with("pulled");
    if resp.drag_started() {
        // How far the mouse went before it was a drag is part of it: a bar is
        // under the finger that has it.
        let (from, to) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
        let gone = from.zip(to).map_or(0.0, |(from, to)| to.y - from.y);
        let gone = (gone - resp.drag_delta().y) / STEP;
        ui.data_mut(|d| d.insert_temp(held, value + gone));
    }
    if resp.dragged() {
        let was: f32 = ui.data(|d| d.get_temp(held)).unwrap_or(value);
        let now = (was + resp.drag_delta().y / STEP).clamp(0.0, 8.0);
        ui.data_mut(|d| d.insert_temp(held, now));
        let to = stops(now);
        desk.drag(ui, resp, id, &[(param, to)]);
        return to;
    }
    if resp.drag_stopped() {
        intent::end_drag(ui, id);
    }
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
        // By the middle of what it is held by.
        let to = stops((at.y - slot - 0.5 * GRIP) / STEP);
        if to != value {
            desk.set(&[(param, to)]);
        }
        return to;
    }
    if resp.hovered() {
        // A step for a notch, however many frames it is spread over.
        let left = id.with("notches");
        let (notches, _) = wheel(ui);
        let sum = notches + ui.data(|d| d.get_temp(left)).unwrap_or(0.0);
        // Down is out.
        let steps = -sum.round();
        ui.data_mut(|d| d.insert_temp(left, sum + steps));
        let to = stops(value + steps);
        if steps != 0.0 && to != value {
            desk.nudge(ui, id, &[(param, to)]);
            return to;
        }
    }
    value
}

/// What nine of them are written as, to be typed over.
fn write(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    group: &Group,
    end: egui::Pos2,
    v: &Values,
    typed: &mut Option<String>,
) {
    let mut bars = [0.0; 9];
    for (k, bar) in bars.iter_mut().enumerate() {
        *bar = v.get(group.first + k as u32);
    }
    let is = registration::write(&bars);
    let mut text = typed.clone().unwrap_or_else(|| is.clone());
    let means = registration::read(&text);
    let id = desk.id_of(("registration", group.name));
    let rect = Rect::from_min_max(end + vec2(-86.0, -9.0), end + vec2(-2.0, 9.0));
    let colour = match means {
        Some(_) => theme::text(),
        None => theme::meter_clip(),
    };
    let field = TextEdit::singleline(&mut text)
        .id(id)
        .font(egui::FontId::monospace(NAME + 0.5))
        .text_color(colour)
        .margin(vec2(5.0, 2.0))
        .desired_width(rect.width());
    let resp = ui.put(rect, field);
    a11y::text(&resp, format!("{} drawbars", group.name), &text);
    if resp.changed() {
        *typed = Some(text);
    }
    if resp.lost_focus() {
        let left = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let means = typed.take().and_then(|t| registration::read(&t));
        if let Some(to) = means.filter(|to| !left && *to != bars) {
            let ids = group.first..;
            let all: Vec<(u32, f32)> = ids.zip(to).collect();
            desk.set(&all);
        }
    }
    resp.on_hover_text("All nine as they are written: type 88 8000 000 and press Enter");
}
