//! **One operator**, picked by its number over it: its wave, its envelope, what
//! it is tuned to, how loud it is and what a key makes of all that.

use applause_session::fm::kernel::Mode;
use applause_session::fm::params::{self, knob, op, OPS};
use applause_session::fm::{dest, source, told};
use applause_session::parts::env::knob as env;
use applause_session::parts::tables;
use egui::{
    pos2, vec2, Align2, CornerRadius, CursorIcon, FontId, Mesh, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder,
};

use super::super::controls::{small, NAME, VALUE};
use super::super::desk::{hz, Desk, Unit};
use super::super::wires::{self, Wires};
use super::super::{envelopes, families, plot};
use super::{cell, envelope_of, in_title, State, CELL, EDGE};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// What an operator is tuned to, in a word: `× 3.5`, or a frequency.
pub fn tuned(desk: &Desk<'_, '_>, n: usize) -> String {
    let at = |what: u32| desk.value(op(n, what));
    match at(knob::FIXED) >= 0.5 {
        true => hz(at(knob::HZ)),
        false => {
            let ratio = params::ratio(at(knob::COARSE), at(knob::FINE));
            let text = format!("{ratio:.2}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            format!("× {text}")
        }
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let tabs = Rect::from_min_size(rect.min, vec2(rect.width(), 34.0));
    pick(desk, ui, tabs, now, state, wires);
    let body = Rect::from_min_max(pos2(rect.min.x, tabs.max.y + 4.0), rect.max);
    let n = state.op;
    let inner = super::panel(ui, body, &format!("Operator {}", n + 1));
    in_title(ui, body, |ui| {
        debug_assert_eq!(Mode::NAMES.len(), 4);
        desk.pills(
            ui,
            op(n, knob::MODE),
            &["Phase", "Frequency", "Level", "Ring"],
        );
        ui.label(
            RichText::new("modulated in")
                .size(NAME)
                .color(theme::text_dim()),
        );
        ui.add_space(6.0);
        desk.switch(ui, op(n, knob::FREE), "Free")
            .on_hover_text("Begins anywhere in its cycle, and not always in the same place");
        desk.pills(ui, op(n, knob::FIXED), &["Ratio", "Hz"]);
        desk.switch(ui, op(n, knob::ON), "On");
    });
    // One that moves something is there whether it is on or not, and a chip that is
    // let go of on one that is not turns it on.
    let there = desk.is_on(op(n, knob::ON)) || wires.uses(source::OP + n);
    desk.dim = !there && wires.carried(desk, ui).is_none();

    let bottom = Rect::from_min_max(pos2(inner.min.x, inner.max.y - CELL.y), inner.max);
    let top = Rect::from_min_max(
        inner.min + vec2(0.0, 3.0),
        pos2(inner.max.x, bottom.min.y - 3.0),
    );
    let left = Rect::from_min_size(top.min, vec2(162.0, top.height()));
    let right = Rect::from_min_max(pos2(left.max.x + EDGE, top.min.y), top.max);
    wave(desk, ui, left, n, now, wires);

    let picture = Rect::from_min_max(right.min, right.max - vec2(0.0, CELL.y + 3.0));
    let named = format!("Operator {}", n + 1);
    let others = (0..OPS).filter(|k| *k != n && takes_part(desk, *k, wires));
    let others: Vec<u32> = others.map(envelope_of).collect();
    let at = now.map(|r| [told::STAGE, told::PART, told::ENV].map(|k| r[k + n]));
    let first = envelope_of(n);
    envelopes::show(desk, ui, picture, (first, &named), others.into_iter(), at);
    nine(desk, ui, right, first, wires);
    tuning(desk, ui, bottom, n, wires);
    desk.dim = false;
}

/// Whether anything of an operator is heard, or it pushes anybody or moves
/// anything.
pub fn takes_part(desk: &Desk<'_, '_>, n: usize, wires: &Wires<'_>) -> bool {
    let sent = |to: usize| desk.value(params::cell(to, n)) != 0.0;
    wires.uses(source::OP + n)
        || desk.is_on(op(n, knob::ON))
            && (desk.value(op(n, knob::OUTPUT)) > 0.0 || (0..OPS).any(sent))
}

/// Take a chip that is let go of over operator `n`, wherever that is drawn:
/// another operator is to modulate it, and anything else to move its level.
pub fn catch(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &Response,
    ring: Option<(Pos2, f32)>,
    n: usize,
    wires: &Wires<'_>,
) {
    if let Some(from) = wires.caught(desk, ui, resp, ring) {
        match from.checked_sub(source::OP).filter(|by| *by < OPS) {
            Some(by) => modulate(desk, by, n),
            None => wires.connect(desk, from, dest::op(dest::LEVEL, n)),
        }
    }
}

/// Have an operator push another, or itself, if it does not yet, and both be on
/// for that.
fn modulate(desk: &mut Desk<'_, '_>, from: usize, to: usize) {
    /// How far to begin with, and how far itself.
    const FIRST: f32 = 0.35;
    const FEEDBACK: f32 = 0.2;
    let param = params::cell(to, from);
    if desk.value(param) == 0.0 {
        let mut all = vec![(param, if from == to { FEEDBACK } else { FIRST })];
        let switches = [from, to].map(|n| op(n, knob::ON));
        all.extend(
            switches
                .into_iter()
                .filter(|id| !desk.is_on(*id))
                .map(|id| (id, 1.0)),
        );
        desk.set(&all);
    }
}

/// The nine knobs of an envelope, across the bottom of `rect`.
pub fn nine(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, first: u32, wires: &Wires<'_>) {
    let all = [
        (
            env::DELAY,
            "delay",
            Unit::Length,
            "How long before it begins",
        ),
        (
            env::ATTACK,
            "attack",
            Unit::Seconds,
            "How long it takes to the top",
        ),
        (
            env::DECAY,
            "decay",
            Unit::Seconds,
            "And from there to the middle",
        ),
        (
            env::MIDDLE,
            "middle",
            Unit::Percent,
            "Where the fast fall turns into the slow one",
        ),
        (
            env::FALL,
            "fall",
            Unit::Seconds,
            "How long the slow one takes",
        ),
        (
            env::SUSTAIN,
            "sustain",
            Unit::Percent,
            "Where it stays while the key is down",
        ),
        (
            env::RELEASE,
            "release",
            Unit::Seconds,
            "How long it takes to nothing, let go",
        ),
        (
            env::RISES,
            "bend ↗",
            Unit::Percent,
            "How bent the attack is: up, and most of it is done at once",
        ),
        (
            env::FALLS,
            "bend ↘",
            Unit::Percent,
            "How bent everything that falls is",
        ),
    ];
    for (k, (what, name, unit, about)) in all.into_iter().enumerate() {
        let at = cell(rect, k, all.len());
        wires
            .knob(desk, ui, at, first + what, name, unit)
            .on_hover_text(about);
    }
}

/// The eight, each with what it is tuned to and how loud it is now. They are the
/// chips of the operators as well.
fn pick(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let wide = (rect.width() - 7.0 * 4.0) / OPS as f32;
    // The eight little bars are one shape.
    let mut bars = Mesh::default();
    for n in 0..OPS {
        let left = rect.min + vec2(n as f32 * (wide + 4.0), 0.0);
        let tab = Rect::from_min_size(left, vec2(wide, rect.height()));
        let resp = ui.interact(tab, desk.id_of(("operator", n)), Sense::click_and_drag());
        let on = state.op == n;
        a11y::toggle(&resp, format!("Operator {}", n + 1), on);
        if resp.clicked() {
            state.op = n;
        }
        let there = takes_part(desk, n, wires);
        let p = ui.painter();
        let fill = match () {
            () if on => theme::row_alt().lerp_to_gamma(desk.accent, 0.22),
            () if resp.hovered() => theme::row_focus(),
            () => theme::row_alt(),
        };
        let edge = if on { desk.accent } else { theme::grid() };
        let line = Stroke::new(1.0, edge);
        p.rect(tab, CornerRadius::same(4), fill, line, StrokeKind::Inside);
        let ink = match there || on {
            true => theme::text(),
            false => theme::text_dim().gamma_multiply(0.7),
        };
        let at = tab.min + vec2(7.0, 4.0);
        let number = format!("{}", n + 1);
        p.text(
            at,
            Align2::LEFT_TOP,
            number,
            FontId::proportional(13.0),
            ink,
        );
        let dim = if there { theme::text_dim() } else { ink };
        let at = pos2(tab.max.x - 6.0, tab.min.y + 6.0);
        small(p, at, Align2::RIGHT_TOP, &tuned(desk, n), dim);
        // How loud it is, for those it modulates and, in colour, for the ear.
        let well = Rect::from_min_max(
            pos2(tab.min.x + 6.0, tab.max.y - 9.0),
            pos2(tab.max.x - 6.0, tab.max.y - 5.0),
        );
        bars.add_colored_rect(well, theme::slot());
        let loud = now
            .map_or(0.0, |r| r[told::LEVEL + n].clamp(0.0, 1.0))
            .sqrt();
        if loud > 0.004 && there {
            let heard = desk.is_on(op(n, knob::ON)) && desk.value(op(n, knob::OUTPUT)) > 0.0;
            let tint = if heard {
                desk.accent
            } else {
                theme::text_dim()
            };
            let mut bar = well;
            bar.max.x = well.min.x + well.width() * loud;
            bars.add_colored_rect(bar, tint);
        }
        if wires.uses(source::OP + n) {
            // The dot its tags have.
            let at = tab.min + vec2(20.0, 11.5);
            p.circle_filled(at, 2.5, wires::colour(source::OP + n));
        }
        wires.carry(desk, &resp, source::OP + n);
        if wires.carried(desk, ui) != Some(source::OP + n) {
            catch(desk, ui, &resp, None, n, wires);
        }
        resp.on_hover_text(
            "Click to set it. Drag it on to another to modulate that, or on to any knob for it to move that",
        );
    }
    ui.painter().add(Shape::mesh(bars));
}

/// Two turns of a wave, as a line.
fn wave_line(rect: Rect, table: usize, place: f32) -> Vec<Pos2> {
    const TURNS: f32 = 2.0;
    let bank = tables::bank(table);
    let n = rect.width().max(1.0) as usize;
    let at = |k: usize| bank.drawn(place, TURNS * k as f32 / n as f32);
    let heights: Vec<f32> = (0..=n).map(at).collect();
    let most = heights.iter().fold(1.0f32, |m, h| m.max(h.abs()));
    let up = (rect.height() * 0.5 - 4.0) / most;
    let each = heights.iter().enumerate();
    each.map(|(k, h)| pos2(rect.min.x + k as f32, rect.center().y - h * up))
        .collect()
}

/// Its wave as it is, dragged along to go through the table; which table; and
/// what moves it.
fn wave(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    now: Option<&[f32]>,
    wires: &Wires<'_>,
) {
    let picture = Rect::from_min_max(rect.min, rect.max - vec2(0.0, CELL.y + 28.0));
    let (table, place) = (op(n, knob::WAVE), op(n, knob::PLACE));
    let which = tables::at(desk.value(table));
    let still = tables::bank(which).frames() < 2;
    let set = desk.value(place);
    let resp = ui.interact(picture, desk.id_of(("wave", n)), Sense::click_and_drag());
    a11y::slider(&resp, format!("Operator {} wave", n + 1), set.into());
    let well = ui.painter_at(picture);
    plot::sink(&well, picture);
    well.hline(picture.x_range(), picture.center().y, plot::rule());
    let accent = if desk.dim {
        desk.accent.gamma_multiply(0.4)
    } else {
        desk.accent
    };
    let is = now.map(|r| r[told::PLACE + n]);
    let is = is.filter(|p| (p - set).abs() > 0.005 && !still);
    let line = Rect::from_min_max(picture.min, picture.max - vec2(0.0, 8.0));
    match is {
        Some(is) => {
            let faint = Stroke::new(1.0, accent.gamma_multiply(0.35));
            plot::fine_line(&well, wave_line(line, which, set), faint);
            let bold = Stroke::new(1.8, accent);
            plot::fine_line(&well, wave_line(line, which, is), bold);
        }
        None => {
            let bold = Stroke::new(1.8, accent);
            plot::fine_line(&well, wave_line(line, which, set), bold);
        }
    }
    if !still {
        // How far through it, along the bottom.
        let x = |place: f32| picture.min.x + 6.0 + place.clamp(0.0, 1.0) * (picture.width() - 12.0);
        let y = picture.max.y - 6.0;
        well.hline(x(0.0)..=x(1.0), y, Stroke::new(1.5, theme::grid_bar()));
        for (k, wire) in wires.on(dest::op(dest::PLACE, n)).enumerate() {
            let back = if wires.both_ways(wire.from) {
                -wire.by
            } else {
                0.0
            };
            let (a, b) = (x(set + back), x(set + wire.by));
            let tint = Stroke::new(1.8, wires::colour(wire.from));
            well.hline(a.min(b)..=a.max(b), y - 3.0 - 2.6 * k as f32, tint);
        }
        well.circle_filled(pos2(x(set), y), 3.0, accent);
        if let Some(is) = is {
            well.circle_filled(pos2(x(is), y), 2.4, theme::text());
        }
    }
    plot::rim(&well, picture);
    if !desk.dim {
        desk.menu(&resp, place, Unit::Percent);
        let id = desk.id(place);
        if resp.twice() {
            desk.reset(ui, place);
        } else if resp.dragged() {
            let fine = ui.input(|i| i.modifiers.shift);
            let slow = if fine { 0.15 } else { 1.0 };
            let by = resp.drag_delta().x / (picture.width() - 12.0) * slow;
            let held = id.with("along");
            let was = match resp.drag_started() {
                true => set,
                false => ui.data(|d| d.get_temp(held)).unwrap_or(set),
            };
            let to = (was + by).clamp(0.0, 1.0);
            ui.data_mut(|d| d.insert_temp(held, to));
            desk.drag(ui, &resp, id, &[(place, to)]);
        } else if resp.drag_stopped() {
            intent::end_drag(ui, id);
        }
        wires.catch(desk, ui, &resp, None, dest::op(dest::PLACE, n));
    }
    let about = tables::LIST[which].about;
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text(format!("{about}. Drag it along to go through it."));

    let row = Rect::from_min_size(
        pos2(rect.min.x, picture.max.y + 4.0),
        vec2(rect.width(), 20.0),
    );
    list(desk, ui, row, n, which);
    let dim = desk.dim;
    desk.dim |= still;
    wires
        .knob(desk, ui, cell(rect, 0, 3), place, "position", Unit::Percent)
        .on_hover_text("How far through its table it is");
    desk.knob_at(
        ui,
        cell(rect, 1, 3),
        op(n, knob::PLACE_ENV),
        "envelope",
        Unit::Percent,
    )
    .on_hover_text("How far its own envelope takes it through the table");
    desk.knob_at(
        ui,
        cell(rect, 2, 3),
        op(n, knob::PLACE_LFO),
        "LFO 1",
        Unit::Percent,
    )
    .on_hover_text("And the first LFO");
    desk.dim = dim;
}

/// Which wave it has: the one before, the one after, and all of them.
fn list(desk: &mut Desk<'_, '_>, ui: &mut Ui, row: Rect, n: usize, which: usize) {
    let param = op(n, knob::WAVE);
    let all = tables::LIST;
    let mut to = None;
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut row;
    ui.spacing_mut().item_spacing.x = 3.0;
    if desk.dim {
        ui.disable();
    }
    let last = desk.id_of("last wave");
    if desk.press(ui, last, "<", "Last wave", false).clicked() {
        to = Some((which + all.len() - 1) % all.len());
    }
    let name = all[which].name;
    let list = egui::ComboBox::from_id_salt(desk.id_of(("waves", n)))
        .selected_text(RichText::new(name).size(VALUE))
        .width(112.0)
        .height(420.0)
        .show_ui(ui, |ui| {
            let names: Vec<_> = all.iter().map(|t| (t.family, t.name)).collect();
            to = families::pick(ui, 14, &tables::FAMILIES, &names, Some(which)).or(to);
        });
    super::super::retro::named(&list.response, &desk.info(param).name, name);
    let next = desk.id_of("next wave");
    if desk.press(ui, next, ">", "Next wave", false).clicked() {
        to = Some((which + 1) % all.len());
    }
    if let Some(to) = to.filter(|_| !desk.dim) {
        desk.set(&[(param, to as f32)]);
    }
}

/// What it is tuned to, how loud it is, and what a key makes of it.
fn tuning(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, wires: &Wires<'_>) {
    let fixed = desk.is_on(op(n, knob::FIXED));
    let ratio: [(u32, &str, Unit, &str); 2] = match fixed {
        true => [
            (knob::HZ, "frequency", Unit::Hz, "The same whatever the key"),
            (knob::FINE, "fine", Unit::Plain, "Only for a ratio"),
        ],
        false => [
            (
                knob::COARSE,
                "ratio",
                Unit::Plain,
                "How many times the note's pitch",
            ),
            (knob::FINE, "fine", Unit::Plain, "And how much of one more"),
        ],
    };
    let rest = [
        (knob::DETUNE, "detune", Unit::Cents, ""),
        (knob::PHASE, "phase", Unit::Percent, "Where in its cycle a note begins"),
        (knob::LEVEL, "level", Unit::Percent, "For those it modulates, and for the ear"),
        (knob::OUTPUT, "heard", Unit::Percent, "How much of it goes to the mix"),
        (knob::PAN, "pan", Unit::Percent, "Where it is heard, from left to right"),
        (knob::VELOCITY, "velocity", Unit::Percent, "How much softer a soft note is; under nothing, a hard one"),
        (knob::KEY_BELOW, "low keys", Unit::Db, "Louder or softer, for each octave down from the middle key"),
        (knob::KEY_ABOVE, "high keys", Unit::Db, "And for each octave up"),
        (knob::KEY_TIME, "quicker", Unit::Percent, "How much quicker the envelope is for higher notes: at 100 %, twice as quick for each octave"),
    ];
    let dim = desk.dim;
    for (k, (what, name, unit, about)) in ratio.into_iter().chain(rest).enumerate() {
        desk.dim = dim || (fixed && what == knob::FINE);
        let at = cell(rect, k, ratio.len() + rest.len());
        let resp = wires.knob(desk, ui, at, op(n, what), name, unit);
        if !about.is_empty() {
            resp.on_hover_text(about);
        }
    }
    desk.dim = dim;
}
