//! **The drum machine's pictures**: the kit as it stands, one drum to take hold
//! of, one hit of it, and what comes out.
//!
//! A drum that is an object is drawn as one ([`hold`]): where it is touched is
//! where the stick falls, its edge is pulled to make it bigger, and what is
//! under it is its other head. A circuit has nowhere to be hit, so it gets a
//! field with the two knobs that are its own across and up.

use std::f32::consts::TAU;

use applause_session::drums::param::{self as p, of};
use applause_session::drums::{acoustic, mics, Slot};
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Painter, Pos2, Rect, Response, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2,
};

use super::shot::Hit;
use super::{pressed, Drum};
use crate::clicks::Twice as _;
use crate::faces::controls::small;
use crate::faces::desk::{Desk, Unit};
use crate::faces::plot::{self, Levels, Pitches};
use crate::faces::signal::{Heard, Live};
use crate::faces::spectra;
use crate::visualiser::plot::ribbon;
use crate::{a11y, intent, theme};

/// What stands in one place: the drums that are it, how far it is from its
/// middle to its edge in metres, and what is written on it.
struct Stand(&'static [Slot], f32, &'static str);

impl Stand {
    /// Where it is in metres, across and towards the audience. The small ones
    /// are put a little aside from what hangs over them, so as to be seen.
    fn at(&self) -> Vec2 {
        let [x, y, _] = mics::stands(self.0[0]);
        let aside = match self.0[0] {
            Slot::Bells => vec2(0.03, 0.12),
            Slot::Latin => vec2(0.13, -0.08),
            Slot::Hands => vec2(0.12, 0.08),
            _ => Vec2::ZERO,
        };
        vec2(x, y) + aside
    }
}

/// From the floor up.
const STANDS: [Stand; 13] = {
    use Slot::*;
    [
        Stand(&[Kick, Kick2], 0.27, "Kick"),
        Stand(&[Snare, Snare2, Rim], 0.18, "Snare"),
        Stand(&[LowTom], 0.21, "Low"),
        Stand(&[Hands], 0.13, "Hands"),
        Stand(&[MidTom], 0.16, "Mid"),
        Stand(&[HighTom], 0.145, "High"),
        Stand(&[Bells], 0.07, "Bells"),
        Stand(&[ClosedHat, OpenHat], 0.18, "Hat"),
        Stand(&[Latin], 0.09, "Latin"),
        Stand(&[Clap], 0.08, "Clap"),
        Stand(&[Shakers], 0.09, "Shakers"),
        Stand(&[Ride], 0.25, "Ride"),
        Stand(&[Crash, Splash], 0.2, "Crash"),
    ]
};

/// The kit from over the drummer's head, who sits at the top of the picture.
/// What is pressed in it, and how hard.
pub fn stage(
    desk: &Desk<'_, '_>,
    ui: &Ui,
    rect: Rect,
    loud: &[f32],
    chosen: usize,
) -> Option<(Slot, f32)> {
    let resp = ui.interact(rect, desk.id_of("stage"), Sense::click_and_drag());
    a11y::button(&resp, "The kit");
    let painter = ui.painter_at(rect);
    plot::sink(&painter, rect);
    // Metres: across from −1 to 1, and from behind the snare to in front of
    // the kick.
    let scale = (rect.height() / 1.12).min(rect.width() / 2.1);
    let middle = rect.center() - vec2(0.0, 0.22 * scale);
    let place = |s: &Stand| (middle + s.at() * scale, s.1 * scale);
    let under = |at: Pos2| {
        let near = |s: &Stand| {
            let (middle, r) = place(s);
            (at - middle).length() / r
        };
        // What is nearest for its size: a cymbal does not hide a drum whose
        // middle is pointed at.
        let each = STANDS.iter().map(|s| (near(s), s));
        let each = each.filter(|(near, _)| *near < 1.0);
        each.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, s)| s)
    };
    let over = resp.hover_pos().and_then(under);
    for s in &STANDS {
        let (at, r) = place(s);
        let light = s.0.iter().fold(0.0f32, |m, s| m.max(loud[*s as usize]));
        let on = s.0.iter().any(|s| *s as usize == chosen);
        let metal = matches!(s.0[0], Slot::ClosedHat | Slot::Ride | Slot::Crash);
        let body = match metal {
            true => brass(),
            false => theme::slot(),
        };
        let fill = body.lerp_to_gamma(desk.accent, 0.75 * light);
        let pointed = over.is_some_and(|o| std::ptr::eq(o, s));
        let edge = match (on, pointed) {
            (true, _) => Stroke::new(1.8, desk.accent),
            (_, true) => Stroke::new(1.2, theme::text()),
            _ => Stroke::new(1.0, theme::text_dim().gamma_multiply(0.55)),
        };
        if s.0[0] == Slot::Kick {
            let size = vec2(2.0 * r, 1.9 * r);
            let shell = Rect::from_center_size(at, size);
            painter.rect(shell, CornerRadius::same(4), fill, edge, StrokeKind::Middle);
        } else {
            painter.circle(
                at,
                r,
                fill.gamma_multiply(if metal { 0.86 } else { 1.0 }),
                edge,
            );
            if metal {
                painter.circle_filled(at, 0.2 * r, edge.color.gamma_multiply(0.6));
            }
        }
        let name = match on {
            true => theme::text(),
            false => theme::text_dim().lerp_to_gamma(theme::text(), light),
        };
        let at = if s.0[0] == Slot::Kick {
            at + vec2(-0.35 * r, 0.78 * r)
        } else {
            at
        };
        small(&painter, at, Align2::CENTER_CENTER, s.2, name);
    }
    plot::rim(&painter, rect);
    if over.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    pressed(ui, &resp, rect)?;
    let at = resp.interact_pointer_pos()?;
    let stand = under(at)?;
    // Pressed again, it is still the one of them that was chosen.
    let same = stand.0.iter().find(|s| **s as usize == chosen);
    let (middle, r) = place(stand);
    let how = 1.0 - 0.5 * ((at - middle).length() / r).min(1.0);
    Some((*same.unwrap_or(&stand.0[0]), how))
}

/// The bow of a ride, as far out as this: nearer the middle is its bell, and
/// further is its edge.
const BOW: f32 = 0.55;
/// How much bigger or smaller the size knob draws it.
const GROWS: f32 = 0.24;

/// One drum, to be hit where the pointer is. Whether it is.
pub fn hold(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    rect: Rect,
    drum: &Drum,
    light: f32,
    aim: &mut f32,
) -> bool {
    use Slot::*;
    let id = desk.id_of("drum");
    let hand = Hand::new(ui, rect, id);
    let name = drum.slot.info().name;
    a11y::button(&hand.drag, format!("{name} to hit"));
    let painter = ui.painter_at(rect);
    plot::sink(&painter, rect);
    match (drum.struck, drum.slot) {
        (true, ClosedHat | OpenHat) => hat(desk, ui, &painter, rect, drum, light, &hand),
        (true, Crash | Ride | Splash) => {
            cymbal(desk, ui, &painter, rect, drum, light, &hand, aim);
        }
        (true, Kick | Kick2 | Snare | Snare2 | LowTom | MidTom | HighTom | Hands) => {
            head(desk, ui, &painter, rect, drum, light, &hand, aim);
        }
        _ => field(desk, ui, &painter, rect, drum, light, &hand),
    }
    plot::rim(&painter, rect);
    if hand.drag.drag_stopped() {
        intent::end_drag(ui, id);
    }
    hand.at(ui).is_some()
}

/// The pointer on a drum. Two widgets in one place: one knows of a press at
/// once, before it is clear whether it is a click, and the other of a click,
/// for the menu and for a tap that was over within a frame.
struct Hand {
    drag: Response,
    click: Response,
}

impl Hand {
    fn new(ui: &Ui, rect: Rect, id: egui::Id) -> Self {
        // The one for clicks over the one for drags: egui gives neither to
        // what is under something that can be dragged.
        let drag = ui.interact(rect, id, Sense::drag());
        let click = ui.interact(rect, id.with("click"), Sense::click());
        Self { drag, click }
    }

    /// Where it is while it presses.
    fn at(&self, ui: &Ui) -> Option<Pos2> {
        let tap = || ui.input(|i| i.pointer.primary_pressed()) && self.click.clicked();
        match self.drag.dragged() {
            true => self.drag.interact_pointer_pos(),
            false => self.click.interact_pointer_pos().filter(|_| tap()),
        }
    }

    /// Set these to where it is.
    fn put(&self, desk: &mut Desk<'_, '_>, ui: &Ui, values: &[(u32, f32)]) {
        match self.drag.dragged() {
            true => desk.drag(ui, &self.drag, self.drag.id, values),
            false => desk.set(values),
        }
    }

    fn says(&self, text: impl Into<egui::WidgetText>) {
        self.click.clone().on_hover_text(text);
    }
}

/// What cymbals are made of.
fn brass() -> Color32 {
    theme::slot().lerp_to_gamma(theme::mute_on(), 0.28)
}

/// Dragging it up and down turns `knob`, `reach` from the middle to either end.
/// Only to press it changes nothing.
fn lift(desk: &mut Desk<'_, '_>, ui: &Ui, resp: &Response, drum: &Drum, knob: u32, reach: f32) {
    let from = resp.id.with("from");
    if resp.drag_started() {
        let now = drum.at(desk, knob);
        ui.data_mut(|d| d.insert_temp(from, now));
    }
    let far = resp.total_drag_delta().map_or(0.0, |d| -d.y);
    let was: Option<f32> = ui.data(|d| d.get_temp(from));
    let Some(was) = was.filter(|_| resp.dragged()) else {
        return;
    };
    let to = drum.knob(knob, (was + far / reach).clamp(-1.0, 1.0));
    if to.1 != desk.value(to.0).round() {
        desk.drag(ui, resp, resp.id, &[to]);
    }
}

/// From the middle of a drum to its edge, that is `base` at the size it was
/// made.
fn grown(desk: &Desk<'_, '_>, drum: &Drum, base: f32) -> f32 {
    base * (1.0 + GROWS * drum.at(desk, p::SIZE))
}

/// A handle on the edge of something, pulled to make it bigger.
fn size(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    drum: &Drum,
    middle: Pos2,
    base: f32,
    flat: bool,
) {
    if drum.name(p::SIZE).is_empty() {
        return;
    }
    let r = grown(desk, drum, base);
    let id = desk.id(of(drum.slot, p::SIZE)).with("edge");
    let way = match flat {
        true => vec2(1.0, 0.0),
        false => Vec2::angled(-TAU / 8.0),
    };
    let (resp, to) = desk.handle(ui, painter, "drum size", middle + way * r, id);
    if let Some(to) = to {
        let big = ((to - middle).dot(way) / base - 1.0) / GROWS;
        let set = drum.knob(p::SIZE, big.clamp(-1.0, 1.0));
        desk.drag(ui, &resp, id, &[set]);
    }
    resp.on_hover_text("Pull it to make the drum bigger");
}

/// Where the stick is: a tip and a shadow of its shaft.
fn stick(painter: &Painter, at: Pos2, from: Vec2, colour: Color32) {
    let shaft = Stroke::new(2.0, colour.gamma_multiply(0.45));
    painter.line_segment([at, at + from * 34.0], shaft);
    painter.circle(at, 4.0, colour, Stroke::new(1.0, theme::void()));
}

/// A drum with a head, or two.
#[allow(clippy::too_many_arguments)]
fn head(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    drum: &Drum,
    light: f32,
    hand: &Hand,
    aim: &mut f32,
) {
    let base = rect.width() * 0.335;
    let middle = rect.center() - vec2(0.0, 8.0);
    let kick = matches!(drum.slot, Slot::Kick | Slot::Kick2);
    let r = grown(desk, drum, base);
    let rim = Stroke::new(1.2, theme::text_dim());

    // The other head is under it, further down the looser it is.
    let two = !drum.name(p::HEAD).is_empty();
    let other = |desk: &Desk<'_, '_>| 13.0 - 7.0 * drum.at(desk, p::HEAD);
    if two {
        let down = middle + vec2(0.0, other(desk));
        let shell = theme::slot().lerp_to_gamma(theme::text_dim(), 0.25);
        painter.circle(down, r, shell, rim);
    }
    let skin = theme::slot().lerp_to_gamma(desk.accent, 0.6 * light);
    painter.circle(middle, r, skin, rim);
    painter.circle_stroke(middle, r * 0.93, Stroke::new(1.0, theme::grid_bar()));

    let wired = matches!(drum.slot, Slot::Snare | Slot::Snare2);
    if wired {
        // Let off, they are not there.
        let wires = drum.at(desk, p::X);
        let much = ((wires + 1.0) * 0.5).sqrt() * 0.8;
        let line = Stroke::new(1.0, theme::text_dim().gamma_multiply(much));
        let mut mesh = Mesh::default();
        for k in -4..=4 {
            let y = k as f32 * r * 0.055;
            let half = (r * r - y * y).sqrt() * 0.9;
            let from = middle + vec2(-half, y - 0.4);
            let wire = Rect::from_min_size(from, vec2(2.0 * half, 0.9));
            mesh.add_colored_rect(wire, line.color);
        }
        painter.add(Shape::mesh(mesh));
    }

    let strike = of(drum.slot, p::STRIKE);
    if kick {
        // A beater does not move about: it is soft and wide, or hard and small.
        let hard = drum.at(desk, p::STRIKE);
        let wide = r * (0.28 - 0.12 * hard);
        let felt = theme::text_dim().lerp_to_gamma(theme::text(), 0.5 + 0.5 * hard);
        for (k, a) in [(1.35, 0.12), (1.15, 0.2), (1.0, 0.9)] {
            let soft = if k > 1.0 { 0.5 - 0.5 * hard } else { 1.0 };
            let ring = felt.gamma_multiply(a * soft);
            painter.circle_filled(middle, wide * k, ring);
        }
        lift(desk, ui, &hand.drag, drum, p::STRIKE, 0.8 * base);
    } else {
        let to = drum.at(desk, p::STRIKE);
        let at = acoustic::falls(drum.slot, drum.cell.model, to).unwrap_or(0.0);
        let rest = acoustic::falls(drum.slot, drum.cell.model, 0.0).unwrap_or(0.0);
        if let Some(to) = hand.at(ui) {
            let off = to - middle;
            if off.length() > 4.0 {
                *aim = off.angle();
            }
            let want = (off.length() / r).min(1.0) * 0.92;
            let want = match want < rest {
                true => want / rest - 1.0,
                false => (want - rest) / (0.92 - rest),
            };
            hand.put(desk, ui, &[drum.knob(p::STRIKE, want)]);
        }
        let way = Vec2::angled(*aim);
        let path = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.35));
        if at > 0.04 {
            painter.circle_stroke(middle, at / 0.92 * r * 0.98, path);
        }
        let tip = middle + way * (at / 0.92 * r * 0.98);
        stick(painter, tip, vec2(0.75, 0.66), theme::text());
    }
    desk.menu(&hand.click, strike, Unit::Share);

    size(desk, ui, painter, drum, middle, base, false);
    if two {
        let id = desk.id(of(drum.slot, p::HEAD)).with("under");
        let at = middle + vec2(0.0, r + other(desk));
        let (resp, _) = desk.handle(ui, painter, "other head", at, id);
        // There is little room under a drum, so it goes slower than the hand.
        lift(desk, ui, &resp, drum, p::HEAD, 40.0);
        resp.on_hover_text("The other head: up is tighter, down is looser");
    }
    let hint = match kick {
        true => "Hit it; drag up for a harder beater",
        false => "Hit it where you like: the middle thumps, the edge rings",
    };
    hand.says(hint);
}

/// A cymbal from above: its bell, its bow and its edge.
#[allow(clippy::too_many_arguments)]
fn cymbal(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    drum: &Drum,
    light: f32,
    hand: &Hand,
    aim: &mut f32,
) {
    let base = rect.width() * 0.37;
    let middle = rect.center();
    let r = grown(desk, drum, base);
    let metal = brass().lerp_to_gamma(desk.accent, 0.6 * light);
    painter.circle(middle, r, metal, Stroke::new(1.2, theme::text_dim()));
    let groove = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.22));
    for k in 4..12 {
        painter.circle_stroke(middle, r * k as f32 / 12.0, groove);
    }
    painter.circle(
        middle,
        r * 0.2,
        metal.lerp_to_gamma(theme::text(), 0.12),
        groove,
    );
    painter.circle_filled(middle, 2.0, theme::text_dim());

    if drum.slot == Slot::Ride {
        let (bell, edge) = (drum.at(desk, p::Y), drum.at(desk, p::STRIKE));
        if let Some(to) = hand.at(ui) {
            let off = to - middle;
            if off.length() > 4.0 {
                *aim = off.angle();
            }
            let at = (off.length() / r).min(1.0);
            let sets = [
                drum.knob(p::Y, (1.0 - at / BOW).max(0.0)),
                drum.knob(p::STRIKE, ((at - BOW) / (1.0 - BOW)).max(0.0)),
            ];
            hand.put(desk, ui, &sets);
        }
        let at = match edge > 0.0 {
            true => BOW + edge * (1.0 - BOW),
            false => BOW * (1.0 - bell.max(0.0)),
        };
        let tip = middle + Vec2::angled(*aim) * at * r;
        stick(painter, tip, vec2(0.75, 0.66), theme::text());
        desk.menu(&hand.click, of(drum.slot, p::STRIKE), Unit::Share);
        hand.says("Hit it where you like: the bell in the middle, the edge to crash it");
    } else {
        hand.says("Hit it");
    }
    size(desk, ui, painter, drum, middle, base, false);
}

/// Two cymbals from the side, as far apart as the foot lets them be.
fn hat(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    drum: &Drum,
    light: f32,
    hand: &Hand,
) {
    let (base, far) = (rect.width() * 0.37, rect.height() * 0.15);
    let middle = rect.center();
    let open = drum.at(desk, p::STRIKE);
    lift(desk, ui, &hand.drag, drum, p::STRIKE, 2.0 * far);
    let gap = 2.0 + far * (1.0 + open) * 0.5;
    let r = grown(desk, drum, base);
    let metal = brass().lerp_to_gamma(desk.accent, 0.6 * light);
    let edge = Stroke::new(1.2, theme::text_dim());
    let rod = Stroke::new(2.0, theme::text_dim().gamma_multiply(0.6));
    painter.vline(middle.x, rect.y_range().shrink(10.0), rod);
    let bow = |up: f32| -> Vec<Pos2> {
        let base = middle.y - up * gap;
        (-16..=16)
            .map(|k| {
                let x = k as f32 / 16.0;
                let cup = 7.0 * (1.0 - (x * 5.0).powi(2)).max(0.0).sqrt();
                let rise = 11.0 * (1.0 - x * x) + cup;
                pos2(middle.x + x * r, base - up * rise)
            })
            .collect()
    };
    for up in [-1.0, 1.0] {
        let line = bow(up);
        let floor = middle.y - up * gap;
        let mut mesh = Mesh::default();
        let each = line.iter();
        ribbon(
            &mut mesh,
            each.map(|at| (at.x, at.y.min(floor), at.y.max(floor))),
            metal,
        );
        painter.add(Shape::mesh(mesh));
        painter.hline(middle.x - r..=middle.x + r, floor, edge);
        painter.add(Shape::line(line, edge));
    }
    let said = match open {
        o if o <= -0.6 => "shut tight",
        o if o < 0.35 => "as it comes",
        o if o < 0.75 => "half open",
        _ => "open",
    };
    let under = pos2(rect.center().x, rect.max.y - 6.0);
    let dim = theme::text_dim();
    small(painter, under, Align2::CENTER_BOTTOM, said, dim);
    desk.menu(&hand.click, of(drum.slot, p::STRIKE), Unit::Share);
    let on_top = middle - vec2(0.0, gap);
    size(desk, ui, painter, drum, on_top, base, true);
    hand.says("Hit it; drag up to open it, down to shut it");
}

/// A circuit: the two knobs that are its own, across and up.
fn field(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    drum: &Drum,
    light: f32,
    hand: &Hand,
) {
    let second = match drum.name(p::Y).is_empty() {
        true => p::SNAP,
        false => p::Y,
    };
    let knobs = [p::X, second];
    let inner = rect.shrink2(vec2(14.0, 18.0));
    if let Some(at) = hand.at(ui) {
        let x = (at.x - inner.center().x) / (inner.width() * 0.5);
        let y = (inner.center().y - at.y) / (inner.height() * 0.5);
        // The knobs' own travel, with no regard to the kit's: the middle is
        // where it was made.
        let sets = [(knobs[0], x), (knobs[1], y)].map(|(k, v)| {
            let v = if v.abs() < 0.05 { 0.0 } else { v };
            (of(drum.slot, k), (v.clamp(-1.0, 1.0) * 100.0).round())
        });
        hand.put(desk, ui, &sets);
    }
    let [x, y] = knobs.map(|k| desk.value(of(drum.slot, k)) / 100.0);
    let at = inner.center() + vec2(x * inner.width() * 0.5, -y * inner.height() * 0.5);
    painter.hline(inner.x_range(), inner.center().y, plot::rule());
    painter.vline(inner.center().x, inner.y_range(), plot::rule());
    // Rings where it is, wider the louder.
    let glow = desk.accent;
    for k in 1..=3 {
        let much = light * (0.4 - 0.1 * k as f32);
        if much > 0.01 {
            let wide = 7.0 + 13.0 * k as f32 * light;
            painter.circle_filled(at, wide, glow.gamma_multiply(much));
        }
    }
    let across = Stroke::new(1.0, glow.gamma_multiply(0.35));
    painter.hline(inner.x_range(), at.y, across);
    painter.vline(at.x, inner.y_range(), across);
    let lit = hand.drag.hovered() || hand.drag.dragged();
    painter.circle(
        at,
        if lit { 7.0 } else { 6.0 },
        glow,
        Stroke::new(1.5, theme::text()),
    );
    let dim = theme::text_dim();
    let [x, y] = knobs.map(|k| drum.name(k));
    let foot = pos2(rect.max.x - 6.0, rect.max.y - 3.0);
    small(painter, foot, Align2::RIGHT_BOTTOM, &format!("{x} →"), dim);
    let top = rect.min + vec2(6.0, 3.0);
    small(painter, top, Align2::LEFT_TOP, &format!("{y} ↑"), dim);
    desk.menu(&hand.click, of(drum.slot, p::X), Unit::Share);
    hand.says(format!("Hit it: {x} from left to right, {y} up"));
}

/// Dragging a picture sideways turns a knob, by as much as `by` says of so many
/// points. A double click puts it back.
fn slide(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &Response,
    param: u32,
    unit: Unit,
    by: impl Fn(f32, f32) -> f32,
) {
    let info = desk.info(param);
    let held = resp.id.with("held");
    if resp.twice() {
        desk.reset(ui, param);
        intent::end_drag(ui, resp.id);
    } else if resp.dragged() {
        let was = match resp.drag_started() {
            true => desk.value(param),
            false => ui
                .data(|d| d.get_temp(held))
                .unwrap_or_else(|| desk.value(param)),
        };
        let fine = ui.input(|i| i.modifiers.shift);
        let far = resp.drag_delta().x * if fine { 0.15 } else { 1.0 };
        let to = by(was, far).clamp(info.min, info.max);
        ui.data_mut(|d| d.insert_temp(held, to));
        desk.drag(ui, resp, resp.id, &[(param, to)]);
    } else if resp.drag_stopped() {
        intent::end_drag(ui, resp.id);
    }
    desk.menu(resp, param, unit);
}

/// One hit, from its first moment until it has died away.
pub fn wave(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, drum: &Drum, hit: Option<&Hit>) {
    let param = of(drum.slot, p::SLOT_DECAY);
    let resp = ui.interact(rect, desk.id(param).with("wave"), Sense::click_and_drag());
    a11y::button(&resp, "One hit");
    slide(desk, ui, &resp, param, Unit::Share, |was, dx| {
        was * 2f32.powf(dx / 70.0)
    });
    let painter = ui.painter_at(rect);
    plot::sink(&painter, rect);
    let inner = Rect::from_min_max(rect.min, rect.max - vec2(0.0, 13.0));
    let y = inner.center().y;
    painter.hline(inner.x_range(), y, plot::rule());
    if let Some(hit) = hit {
        let left = inner.min.x + 4.0;
        let wide = inner.width() - 8.0;
        for (secs, name) in ticks(hit.seconds) {
            let x = left + secs / hit.seconds * wide;
            painter.vline(x, inner.y_range(), plot::rule());
            let at = pos2(x + 2.0, rect.max.y - 1.0);
            small(&painter, at, Align2::LEFT_BOTTOM, &name, theme::text_dim());
        }
        let half = inner.height() * 0.5 - 5.0;
        let step = wide / (hit.heights.len() - 1) as f32;
        // Drawn a little taller than it is where it is quiet, so that the tail
        // can be seen.
        let each = hit.heights.iter().enumerate().map(|(k, h)| {
            let up = (h.powf(0.62) * half).max(0.4);
            (left + k as f32 * step, y - up, y + up)
        });
        let mut mesh = Mesh::default();
        ribbon(&mut mesh, each, desk.accent.gamma_multiply(0.85));
        painter.add(Shape::mesh(mesh));
    }
    plot::rim(&painter, rect);
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("One hit. Drag it longer or shorter");
}

/// Two to five round times inside `seconds`, and how they are written.
fn ticks(seconds: f32) -> impl Iterator<Item = (f32, String)> {
    const STEPS: [f32; 8] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0];
    let step = STEPS.into_iter().find(|s| seconds / s < 5.0).unwrap_or(2.0);
    (1..)
        .map(move |k| k as f32 * step)
        .take_while(move |at| *at < seconds * 0.95)
        .map(move |at| {
            let said = match step < 0.1 {
                true => format!("{:.0} ms", at * 1000.0),
                false => format!("{at:.1} s"),
            };
            (at, said)
        })
}

/// What one hit is made of, over everything that comes out.
pub fn colours(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    whole: Rect,
    drum: &Drum,
    hit: Option<&Hit>,
    live: &Live,
    top: &spectra::Top,
) {
    let param = of(drum.slot, p::SLOT_TUNE);
    let resp = ui.interact(
        whole,
        desk.id(param).with("colours"),
        Sense::click_and_drag(),
    );
    a11y::button(&resp, "What it is made of");
    let octaves = (crate::visualiser::analyst::HIGHEST / crate::visualiser::analyst::LOWEST).log2();
    let wide = whole.width();
    slide(desk, ui, &resp, param, Unit::Tune, |was, dx| {
        was + dx / wide * octaves * 12.0
    });
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let painter = ui.painter_at(rect);
    let across = Pitches { rect };
    across.grid(&painter);
    across.names(&well);
    spectra::draw(&painter, live, &across, &top.levels(&across));
    if let Some(hit) = hit {
        let lean = |c: usize| plot::LEAN * (Pitches::column_hz(c) / 1_000.0).log2();
        let each = hit.power.iter().enumerate();
        let db = applause_session::spectrum::db;
        let loudest = each.fold(-120.0f32, |m, (c, x)| m.max(db(*x) + lean(c)));
        let levels = Levels {
            rect,
            top: loudest + 3.0,
            bottom: loudest - 57.0,
        };
        let line = plot::spectrum(&across, &levels, &hit.power, 0.0);
        let under = desk.accent.gamma_multiply(0.14);
        plot::area(&painter, &line, rect.max.y, under);
        plot::fine_line(&painter, line, Stroke::new(1.8, desk.accent));
    }
    plot::rim(&well, whole);
    resp.on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("What one hit is made of, over the whole kit. Drag it to tune it");
}

/// The last two seconds of everything.
pub fn out(ui: &Ui, rect: Rect, live: &Live, heard: &Heard) {
    const SECONDS: f32 = 2.0;
    let painter = ui.painter_at(rect);
    plot::sink(&painter, rect);
    let y = rect.center().y;
    painter.hline(rect.x_range(), y, plot::rule());
    let trail = live.after.and_then(|at| heard.get(at));
    if let Some(trail) = trail.filter(|t| t.there()) {
        let columns = ((rect.width() / 2.0) as u64).max(1);
        let step = ((SECONDS * heard.rate()) as u64 / columns).max(1);
        // Columns that stay with the sound they are of, so that it slides and
        // does not shimmer.
        let last = trail.end() / step;
        let half = rect.height() * 0.5 - 3.0;
        let each = (0..columns).map(|k| {
            let at = (last + k).saturating_sub(columns) * step;
            let (low, high) = trail.extent(at, at + step);
            let x = rect.min.x + (k as f32 + 0.5) * 2.0;
            let up = |v: f32| y - v.clamp(-1.0, 1.0) * half;
            (x, up(high).min(y - 0.4), up(low).max(y + 0.4))
        });
        let mut mesh = Mesh::default();
        ribbon(&mut mesh, each, theme::text_dim().gamma_multiply(0.8));
        painter.add(Shape::mesh(mesh));
    }
    plot::rim(&painter, rect);
}
