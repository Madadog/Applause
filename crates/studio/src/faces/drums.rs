//! **The drum machine's window**: the kit to look at and to hit, and the drum
//! that was hit last to work on.
//!
//! | row | |
//! |---|---|
//! | 1 | the kit from above, as it stands in front of its microphones; a pad for each of the eighteen drums, with its level, mute and solo |
//! | 2 | one drum: something to hit it on ([`pictures::hold`]), the sound of one hit of it ([`shot`]), and every knob that does anything on the model it is |
//! | 3 | what the whole kit goes through, and what comes out |
//!
//! A pad lights as loud as its drum is, which the machine says itself
//! ([`applause_session::Watch`]). To press a pad, a drum in the kit or the drum
//! below is to play it, as on the keyboard under the window, and to choose it.

mod pictures;
mod shot;

use applause_session::drums::kits::{kit_at, Cell};
use applause_session::drums::param::{self as p, of};
use applause_session::drums::{acoustic, in_force, Slot, INFO, SLOTS};
use applause_session::Audition;
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Layout, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, UiBuilder,
};

use super::controls::{small, NAME};
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::{ink, spectra};
use crate::intent::Intent;
use crate::{a11y, theme};

/// How wide it all is.
pub const WIDTH: f32 = 876.0;
const GAP: f32 = 6.0;
const CELL: egui::Vec2 = vec2(46.0, 60.0);
/// The edge of a panel, and the row its name is in.
const EDGE: f32 = 8.0;
const TITLE: f32 = 20.0;
/// The pads: so many to a row, so high, so far apart.
const ACROSS: usize = 6;
const PAD_H: f32 = 52.0;
const PAD_GAP: f32 = 4.0;

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    /// The drum that is being worked on, as its place among the slots.
    pub slot: usize,
    /// Which way from the middle of the drum it was hit last, in radians.
    aim: f32,
    /// It was touched, and is to be heard.
    due: bool,
    lamps: Lamps,
    shot: shot::Shot,
    top: spectra::Top,
}

/// One drum as it is now, its kit's numbers and its own together.
#[derive(Clone, Copy)]
struct Drum {
    slot: Slot,
    cell: Cell,
    /// Its model is an object and not a circuit: it can be hit in a place.
    struck: bool,
}

impl Drum {
    fn read(desk: &Desk<'_, '_>, slot: Slot) -> Self {
        let cell = in_force(desk.value(p::KIT), desk.value(of(slot, p::MODEL)), slot);
        Self {
            slot,
            cell,
            struck: cell.model > acoustic::machines(slot),
        }
    }

    /// What the kit adds to the knob.
    fn kit(&self, knob: u32) -> f32 {
        match knob {
            p::X => self.cell.x,
            p::Y => self.cell.y,
            p::SNAP => self.cell.snap,
            p::STRIKE => self.cell.strike,
            p::SIZE => self.cell.size,
            _ => 0.0,
        }
    }

    /// One of the knobs that are from −100 to 100, with what the kit adds to
    /// it: from −1 to 1. Nothing for one that it has not got.
    fn at(&self, desk: &Desk<'_, '_>, knob: u32) -> f32 {
        if self.name(knob).is_empty() {
            return 0.0;
        }
        let own = desk.value(of(self.slot, knob)) / 100.0;
        (own + self.kit(knob)).clamp(-1.0, 1.0)
    }

    /// Where that knob has to be for the two together to be `to`.
    fn knob(&self, knob: u32, to: f32) -> (u32, f32) {
        let own = (to - self.kit(knob)) * 100.0;
        (of(self.slot, knob), own.clamp(-100.0, 100.0).round())
    }

    /// What is written on a knob. Nothing on one that this drum has not got,
    /// or that does nothing on the model it is.
    fn name(&self, knob: u32) -> &'static str {
        let info = self.slot.info();
        let strung = |name: &'static str| if self.struck { name } else { "" };
        match knob {
            p::LEVEL => "level",
            p::PAN => "pan",
            p::SLOT_TUNE => "tune",
            p::SLOT_DECAY => "decay",
            p::TONE => "tone",
            p::SNAP => info.snap,
            p::SLOT_DRIVE => "drive",
            p::X => info.x,
            p::Y => info.y,
            p::STRIKE => strung(info.strike),
            p::SIZE => strung(info.size),
            p::HEAD => strung(info.head),
            _ => "",
        }
    }

    fn model(&self) -> &'static str {
        let models = self.slot.info().models;
        models.get(usize::from(self.cell.model)).unwrap_or(&"")
    }
}

/// How bright each drum is: as loud as it is, and then dark again over
/// [`FADE`](Lamps::FADE), because a hat is over in a frame or two.
#[derive(Default)]
struct Lamps {
    bright: [f32; SLOTS],
    at: f64,
    seen: u64,
}

impl Lamps {
    /// Seconds from as bright as there is to dark.
    const FADE: f32 = 0.3;

    /// Take in what has been said since the last frame. Whether any is lit.
    fn follow(&mut self, live: &Live, now: f64) -> bool {
        let fall = (now - self.at) as f32 / Self::FADE;
        self.at = now;
        self.bright
            .iter_mut()
            .for_each(|b| *b = (*b - fall).max(0.0));
        let counted = live.told.counted();
        let new = counted.saturating_sub(self.seen).min(256) as usize;
        self.seen = counted;
        for row in live.told.back(new).filter(|r| r.len() == SLOTS) {
            for (b, loud) in self.bright.iter_mut().zip(row) {
                *b = b.max(loud.clamp(0.0, 1.0).sqrt());
            }
        }
        self.bright.iter().any(|b| *b > 0.0)
    }
}

/// Sound `slot` for as long as it is said.
fn play(desk: &mut Desk<'_, '_>, slot: Slot, velocity: f32) {
    desk.out.push(Intent::Audition(Audition {
        track: desk.track,
        pitch: slot.note().0,
        velocity,
        channel: 0,
    }));
}

/// The row over it all: which kit this is, the one before and the one after.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, _: &mut super::State) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(2.0);
        let dim = |text: &str| RichText::new(text).size(NAME).color(theme::text_dim());
        ui.label(dim("Kit"));
        let info = desk.info(p::KIT);
        let now = desk.value(p::KIT);
        let all = &info.choices;
        let at = all.iter().rposition(|(v, _)| *v <= now + 0.5).unwrap_or(0);
        let mut to = None;
        let last = desk.id_of("last");
        if desk.press(ui, last, "<", "Last kit", false).clicked() {
            to = Some((at + all.len() - 1) % all.len());
        }
        let list = egui::ComboBox::from_id_salt(desk.id_of("kit"))
            .selected_text(RichText::new(&all[at].1).size(NAME + 0.5))
            .width(180.0)
            .height(460.0)
            .show_ui(ui, |ui| {
                let mut above = None;
                for (k, (v, name)) in all.iter().enumerate() {
                    let group = info.group_of(*v);
                    if above != Some(group) {
                        above = Some(group);
                        ui.label(dim(group.map_or("", |g| &info.groups[g].1)));
                    }
                    if ui.selectable_label(at == k, name).clicked() {
                        to = Some(k);
                    }
                }
            });
        super::retro::named(&list.response, "Which kit", &all[at].1);
        let next = desk.id_of("next");
        if desk.press(ui, next, ">", "Next kit", false).clicked() {
            to = Some((at + 1) % all.len());
        }
        if let Some(k) = to {
            desk.set(&[(p::KIT, all[k].0)]);
        }
    });
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.drums;
    desk.many = true;
    state.slot = state.slot.min(SLOTS - 1);
    spectra::listen(live, heard, 0.12);
    live.settles = 8;
    state.top.follow(live);
    let lit = state.lamps.follow(live, ui.input(|i| i.time));
    let making = state.shot.follow(desk, INFO[state.slot].slot);
    if lit || making {
        crate::pace::next(ui.ctx(), 0.0);
    }
    let loud = state.lamps.bright;
    let wide = WIDTH - 16.0;
    let row = |ui: &mut Ui, height: f32| {
        let (rect, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
        rect
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let first = row(ui, TITLE + 3.0 * PAD_H + 2.0 * PAD_GAP + EDGE - 2.0);
        let [stage, pads] = split(first, [352.0, 0.0]);
        let inner = panel(ui, stage, "The kit from above");
        if let Some((slot, how)) = pictures::stage(desk, ui, inner, &loud, state.slot) {
            state.slot = slot as usize;
            play(desk, slot, how);
        }
        let inner = panel(ui, pads, "Drums");
        self::pads(desk, ui, inner, &loud, state);
        let second = row(ui, 204.0);
        one(desk, ui, second, live, state, &loud);
        let third = row(ui, TITLE + CELL.y + 12.0);
        all(desk, ui, third, live, heard);
    });
}

/// A box with a name, and what is left of it under the name.
fn panel(ui: &Ui, rect: Rect, title: &str) -> Rect {
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(5),
        theme::row_alt(),
        Stroke::new(1.0, theme::grid()),
        StrokeKind::Inside,
    );
    p.text(
        pos2(rect.min.x + EDGE, rect.min.y + TITLE * 0.5),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(NAME + 0.5),
        theme::text(),
    );
    Rect::from_min_max(
        rect.min + vec2(EDGE, TITLE),
        rect.max - vec2(EDGE, EDGE - 2.0),
    )
}

/// `n` panels side by side in `rect`, so wide; the last has what is left.
fn split<const N: usize>(rect: Rect, widths: [f32; N]) -> [Rect; N] {
    let mut x = rect.min.x;
    let mut at = 0;
    widths.map(|w| {
        at += 1;
        let to = if at == N { rect.max.x } else { x + w };
        let one = Rect::from_x_y_ranges(x..=to, rect.y_range());
        x = to + GAP;
        one
    })
}

/// Where the `k`th knob along the bottom of what is in a panel goes.
fn cell(inner: Rect, k: usize) -> Rect {
    let left = pos2(inner.min.x + k as f32 * CELL.x, inner.max.y - CELL.y);
    Rect::from_min_size(left, CELL)
}

/// Whether anything is heard alone, so that the rest is not.
fn alone(desk: &Desk<'_, '_>) -> bool {
    INFO.iter().any(|i| desk.is_on(of(i.slot, p::SOLO)))
}

/// The eighteen: each lights as loud as it is, and is played where it is
/// pressed, harder the further down.
fn pads(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, loud: &[f32], state: &mut State) {
    let alone = alone(desk);
    let w = (rect.width() - (ACROSS - 1) as f32 * PAD_GAP) / ACROSS as f32;
    for (k, info) in INFO.iter().enumerate() {
        let (x, y) = ((k % ACROSS) as f32, (k / ACROSS) as f32);
        let at = rect.min + vec2(x * (w + PAD_GAP), y * (PAD_H + PAD_GAP));
        let pad = Rect::from_min_size(at, vec2(w, PAD_H));
        let resp = ui.interact(pad, desk.id_of(("pad", k)), Sense::click_and_drag());
        let chosen = state.slot == k;
        a11y::toggle(&resp, format!("{} pad", info.name), chosen);
        if let Some(how) = pressed(ui, &resp, pad) {
            state.slot = k;
            play(desk, info.slot, how);
        }
        let drum = Drum::read(desk, info.slot);
        let (mute, solo) = (of(info.slot, p::MUTE), of(info.slot, p::SOLO));
        let heard = match alone {
            true => desk.is_on(solo) && !desk.is_on(mute),
            false => !desk.is_on(mute),
        };
        let level = of(info.slot, p::LEVEL);
        let heard = heard && desk.value(level) > desk.info(level).min;

        let light = if heard { loud[k] } else { 0.0 };
        let rest = match resp.hovered() {
            true => theme::row_focus(),
            false => theme::slot(),
        };
        let painter = ui.painter();
        painter.rect(
            pad,
            CornerRadius::same(4),
            rest.lerp_to_gamma(desk.accent, 0.6 * light),
            match chosen {
                true => Stroke::new(1.5, desk.accent),
                false => Stroke::new(1.0, theme::grid_bar()),
            },
            StrokeKind::Inside,
        );
        let faint = if heard { 1.0 } else { 0.45 };
        let name = theme::text().gamma_multiply(faint);
        painter.text(
            pad.min + vec2(5.0, 3.0),
            Align2::LEFT_TOP,
            info.name,
            FontId::proportional(NAME + 0.5),
            name,
        );
        let model = theme::elide(drum.model(), 13);
        let under = pad.min + vec2(5.0, 17.0);
        let dim = theme::text_dim().lerp_to_gamma(theme::text(), light);
        let dim = dim.gamma_multiply(faint);
        small(painter, under, Align2::LEFT_TOP, &model, dim);

        let key = |n: f32| {
            let left = pos2(pad.min.x + 4.0 + n * 15.0, pad.max.y - 16.0);
            Rect::from_min_size(left, vec2(14.0, 13.0))
        };
        let full = |what: &str| format!("{what} {}", info.name);
        key_at(
            desk,
            ui,
            key(0.0),
            mute,
            "M",
            &full("Mute"),
            theme::mute_on(),
        );
        key_at(
            desk,
            ui,
            key(1.0),
            solo,
            "S",
            &full("Solo"),
            theme::solo_on(),
        );
        let strip = Rect::from_min_max(
            pos2(pad.min.x + 38.0, pad.max.y - 16.0),
            pos2(pad.max.x - 5.0, pad.max.y - 3.0),
        );
        fader(desk, ui, strip, level, &format!("{} pad level", info.name));
    }
}

/// How hard `resp` is being pressed, if it is: harder the further down. A tap
/// that was over before it was drawn is a press as well.
fn pressed(ui: &Ui, resp: &Response, rect: Rect) -> Option<f32> {
    let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    let at = resp.interact_pointer_pos();
    let at = at.filter(|_| down || resp.clicked())?;
    Some(0.4 + 0.6 * ((at.y - rect.min.y) / rect.height()).clamp(0.0, 1.0))
}

/// A switch the size of its letter.
fn key_at(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    rect: Rect,
    param: u32,
    letter: &str,
    name: &str,
    lit: egui::Color32,
) {
    let on = desk.is_on(param);
    let resp = ui.interact(rect, desk.id(param), Sense::click());
    a11y::toggle(&resp, name, on);
    let (fill, text) = match (on, resp.hovered()) {
        (true, _) => (lit, ink(lit)),
        (_, true) => (theme::row_focus(), theme::text()),
        _ => (theme::row_alt(), theme::text_dim()),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), fill);
    small(p, rect.center(), Align2::CENTER_CENTER, letter, text);
    desk.menu(&resp, param, Unit::Plain);
    if resp.clicked() {
        let solo = param % p::BLOCK == p::SOLO;
        let mut sets = vec![(param, !on as u8 as f32)];
        // Only this one, as on a track.
        if solo && ui.input(|i| i.modifiers.command) {
            let others = INFO.iter().map(|i| of(i.slot, p::SOLO));
            let others = others.filter(|id| desk.is_on(*id) && *id != param);
            sets = vec![(param, 1.0)];
            sets.extend(others.map(|id| (id, 0.0)));
        }
        desk.set(&sets);
    }
    resp.on_hover_text(name);
}

/// A level as a bar, dragged as a knob is.
fn fader(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, param: u32, name: &str) {
    let was = desk.twice;
    desk.twice = true;
    let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
    let value = desk.value(param);
    a11y::slider(&resp, name, value.into());
    let shown = desk.turn(ui, &resp, param, value);
    let info = desk.info(param);
    let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
    let p = ui.painter();
    p.rect_filled(bar, CornerRadius::same(2), theme::grid_bar());
    let x = bar.min.x + info.travel(shown) * bar.width();
    let lit = Rect::from_min_max(bar.min, pos2(x, bar.max.y));
    p.rect_filled(lit, CornerRadius::same(2), desk.accent.gamma_multiply(0.7));
    let wide = if resp.hovered() || resp.dragged() {
        4.0
    } else {
        3.0
    };
    let thumb = Rect::from_center_size(pos2(x, bar.center().y), vec2(wide, 10.0));
    p.rect_filled(thumb, CornerRadius::same(1), theme::text());
    desk.menu(&resp, param, Unit::Db);
    let said = match shown <= info.min {
        true => "off".into(),
        false => Unit::Db.say(info, shown),
    };
    resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text(said);
    desk.twice = was;
}

/// The second row: the drum that was chosen.
fn one(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    state: &mut State,
    loud: &[f32],
) {
    let info = &INFO[state.slot];
    let drum = Drum::read(desk, info.slot);
    let inner = panel(ui, rect, info.name);
    let row = Rect::from_min_max(
        rect.min + vec2(inner.height() + EDGE + 10.0, 0.0),
        pos2(rect.max.x - EDGE + 3.0, rect.min.y + TITLE + 1.0),
    );
    let layout = Layout::left_to_right(Align::Center);
    let mut title = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    models(desk, &mut title, &drum);

    let square = Rect::from_min_size(inner.min, vec2(inner.height(), inner.height()));
    // Where it was hit has to be there before the hit is, so that comes a
    // frame later.
    if std::mem::take(&mut state.due) {
        play(desk, info.slot, 1.0);
    }
    state.due = pictures::hold(desk, ui, square, &drum, loud[state.slot], &mut state.aim);
    if state.due {
        ui.ctx().request_repaint();
    }
    let rest = Rect::from_min_max(pos2(square.max.x + 10.0, inner.min.y), inner.max);
    let pictures = Rect::from_min_max(
        rest.min + vec2(0.0, 3.0),
        rest.max - vec2(0.0, CELL.y + 4.0),
    );
    let [wave, colours] = split(pictures, [pictures.width() * 0.47, 0.0]);
    pictures::wave(desk, ui, wave, &drum, state.shot.hit());
    pictures::colours(desk, ui, colours, &drum, state.shot.hit(), live, &state.top);

    // What only an object has comes first: it is what makes it one.
    let order = [
        p::STRIKE,
        p::SIZE,
        p::HEAD,
        p::LEVEL,
        p::PAN,
        p::SLOT_TUNE,
        p::SLOT_DECAY,
        p::TONE,
        p::SNAP,
        p::SLOT_DRIVE,
        p::X,
        p::Y,
    ];
    let has = order.iter().filter(|knob| !drum.name(**knob).is_empty());
    for (k, &knob) in has.enumerate() {
        let unit = match knob {
            p::LEVEL => Unit::Db,
            p::PAN => Unit::Side,
            p::SLOT_TUNE => Unit::Tune,
            _ => Unit::Share,
        };
        let name = drum.name(knob);
        desk.knob_at(ui, cell(rest, k), of(info.slot, knob), name, unit);
    }
}

/// What plays it: the kit's own choice, or any model there is for it. And a
/// way back for everything that was done to it.
fn models(desk: &mut Desk<'_, '_>, ui: &mut Ui, drum: &Drum) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let param = of(drum.slot, p::MODEL);
    let all = drum.slot.info().models;
    let now = desk.value(param).round() as usize;
    let dim = |text: &str| RichText::new(text).size(NAME).color(theme::text_dim());
    let mut to = None;
    let label = ui.add(egui::Label::new(dim("Model")).sense(Sense::click()));
    desk.menu(&label, param, Unit::Plain);
    let last = desk.id_of("last model");
    if desk.press(ui, last, "<", "Last model", false).clicked() {
        to = Some((now + all.len() - 1) % all.len());
    }
    let kits = Drum {
        cell: in_force(desk.value(p::KIT), 0.0, drum.slot),
        ..*drum
    };
    let kits = format!("{}, the kit's", kits.model());
    let text = if now == 0 { &kits } else { all[now] };
    let list = egui::ComboBox::from_id_salt(desk.id_of("model"))
        .selected_text(RichText::new(text).size(NAME + 0.5))
        .width(150.0)
        .height(460.0)
        .show_ui(ui, |ui| {
            let machines = usize::from(acoustic::machines(drum.slot));
            for (k, name) in all.iter().enumerate() {
                if k == 1 {
                    ui.label(dim("Machines"));
                } else if k == machines + 1 {
                    ui.label(dim("Struck"));
                }
                let name = if k == 0 { &kits } else { *name };
                if ui.selectable_label(now == k, name).clicked() {
                    to = Some(k);
                }
            }
        });
    super::retro::named(&list.response, "Which model", text);
    let next = desk.id_of("next model");
    if desk.press(ui, next, ">", "Next model", false).clicked() {
        to = Some((now + 1) % all.len());
    }
    if let Some(k) = to {
        desk.set(&[(param, k as f32)]);
    }
    // Those of the models it is not as well.
    let whole = Drum {
        struck: true,
        ..*drum
    };
    let moved: Vec<(u32, f32)> = (0..p::KNOBS)
        .filter(|k| *k == p::MODEL || !whole.name(*k).is_empty())
        .map(|k| of(drum.slot, k))
        .filter(|id| desk.value(*id) != desk.info(*id).default)
        .map(|id| (id, desk.info(id).default))
        .collect();
    if !moved.is_empty() {
        let id = desk.id_of("as the kit has it");
        let back = desk.press(ui, id, "As the kit has it", "As the kit has it", false);
        if back
            .on_hover_text("Everything that was done to this drum, undone")
            .clicked()
        {
            desk.set(&moved);
        }
    }
}

/// The third row: every drum at once.
fn all(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, live: &Live, heard: &Heard) {
    let wide = |knobs: f32| knobs * CELL.x + 2.0 * EDGE;
    let [kit, room, out] = split(rect, [wide(7.0), wide(4.0), 0.0]);
    let inner = panel(ui, kit, "Every drum");
    let at = |k| cell(inner, k);
    desk.knob_at(ui, at(0), p::VOLUME, "volume", Unit::Db);
    desk.knob_at(ui, at(1), p::TUNE, "tune", Unit::Tune);
    desk.knob_at(ui, at(2), p::DECAY, "decay", Unit::Share);
    desk.knob_at(ui, at(3), p::DRIVE, "drive", Unit::Share);
    desk.knob_at(ui, at(4), p::GLUE, "glue", Unit::Share)
        .on_hover_text("One compressor over all of them: they breathe together");
    desk.knob_at(ui, at(5), p::VELOCITY, "velocity", Unit::Share)
        .on_hover_text("How much softer a soft note is");
    desk.knob_at(ui, at(6), p::HUMANISE, "humanise", Unit::Share)
        .on_hover_text("No two hits quite alike");
    let inner = panel(ui, room, "Room and microphones");
    let at = |k| cell(inner, k);
    desk.knob_at(ui, at(0), p::ROOM, "room", Unit::Share);
    desk.knob_at(ui, at(1), p::ROOM_SIZE, "size", Unit::Share);
    // The machines' kits stand in a booth, with no microphone over them.
    desk.dim = kit_at(desk.value(p::KIT)).mics.is_none();
    desk.knob_at(ui, at(2), p::OVERHEADS, "overheads", Unit::Share)
        .on_hover_text("The two microphones over the kit, which hear all of it");
    desk.knob_at(ui, at(3), p::BUZZ, "buzz", Unit::Share)
        .on_hover_text("How much the snare's wires rattle when another drum is hit");
    desk.dim = false;
    let inner = panel(ui, out, "What comes out");
    pictures::out(ui, inner, live, heard);
}
