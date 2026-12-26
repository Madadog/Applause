//! **The keys and the velocities, and the zones over them.** The keyboard along
//! the bottom, soft to hard going up. A zone is dragged about by its middle and
//! made larger by its edges; several that are picked go together.
//!
//! Every frame of a drag starts from the map as it was when it began, so a hand
//! that goes past an end and comes back finds everything as it was.

use std::sync::Arc;

use applause_session::sampler::map::{Map, Zone};
use applause_session::Audition;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};

use super::{book, State, GAP, INNER};
use crate::faces::controls::{small, NAME};
use crate::faces::desk::Desk;
use crate::faces::plot;
use crate::faces::signal::Live;
use crate::intent::{self, Intent};
use crate::{a11y, theme};

/// How high the map is, and the keyboard under it.
pub const HIGH: f32 = 176.0;
const KEYS: f32 = 26.0;
/// How near an edge is taken hold of.
const NEAR: f32 = 4.0;
/// More zones than this and none has its name written on it.
const NAMED: usize = 300;

/// Which part of a zone is held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Body,
    Low,
    High,
    Soft,
    Hard,
}

/// What a hand has hold of.
pub enum Grab {
    /// A zone, and everything as it was.
    Zone(Part, Arc<Map>),
    /// Nothing: a box is drawn round what is to be picked.
    Box(Pos2),
}

/// The picture's two axes.
#[derive(Clone, Copy)]
struct Field {
    rect: Rect,
}

impl Field {
    fn x(&self, key: f32) -> f32 {
        self.rect.min.x + key / 128.0 * self.rect.width()
    }

    fn y(&self, velocity: f32) -> f32 {
        self.rect.max.y - velocity / 128.0 * self.rect.height()
    }

    fn key(&self, x: f32) -> f32 {
        (x - self.rect.min.x) / self.rect.width().max(1.0) * 128.0
    }

    fn velocity(&self, y: f32) -> f32 {
        (self.rect.max.y - y) / self.rect.height().max(1.0) * 128.0
    }

    fn of(&self, z: &Zone) -> Rect {
        Rect::from_min_max(
            pos2(self.x(z.low.into()), self.y(f32::from(z.hard) + 1.0)),
            pos2(self.x(f32::from(z.high) + 1.0), self.y(z.soft.into())),
        )
    }

    /// Which part of `z` is at `p`.
    fn part(&self, z: &Zone, p: Pos2) -> Option<Part> {
        let r = self.of(z);
        // A zone of one key is narrow: its edges are over its neighbours'.
        let room = vec2(
            NEAR.min(r.width() * 0.3 + 1.0),
            NEAR.min(r.height() * 0.3 + 1.0),
        );
        if !r.expand2(room * 0.5).contains(p) {
            return None;
        }
        Some(if p.x < r.min.x + room.x {
            Part::Low
        } else if p.x > r.max.x - room.x {
            Part::High
        } else if p.y < r.min.y + room.y {
            Part::Hard
        } else if p.y > r.max.y - room.y {
            Part::Soft
        } else {
            Part::Body
        })
    }
}

/// `by`, or as much of it as leaves every one of `all` within 0 to 127.
fn room(all: impl Iterator<Item = (u8, u8)>, by: i32) -> i32 {
    all.fold(by, |by, (low, high)| {
        by.max(-i32::from(low)).min(127 - i32::from(high))
    })
}

/// The zones in `picked` moved by so many keys and velocities, or their edges.
pub fn moved(from: &Map, picked: &[u16], part: Part, keys: i32, velocities: i32) -> Map {
    let mut map = from.clone();
    let mine = |z: &&Zone| picked.contains(&z.id);
    let to = |at: u8, by: i32, low: u8, high: u8| {
        (i32::from(at) + by).clamp(low.into(), high.into()) as u8
    };
    let along = room(
        from.zones.iter().filter(mine).map(|z| (z.low, z.high)),
        keys,
    );
    let up = room(
        from.zones.iter().filter(mine).map(|z| (z.soft, z.hard)),
        velocities,
    );
    for z in map.zones.iter_mut().filter(|z| picked.contains(&z.id)) {
        match part {
            Part::Body => {
                // What does not follow the key, or is on one alone, sounds as it
                // did wherever it is put; what is a tune stays in tune.
                if z.follow == 0.0 || z.low == z.high {
                    z.root = to(z.root, along, 0, 127);
                }
                z.low = to(z.low, along, 0, 127);
                z.high = to(z.high, along, 0, 127);
                z.soft = to(z.soft, up, 0, 127);
                z.hard = to(z.hard, up, 0, 127);
            }
            Part::Low => z.low = to(z.low, keys, 0, z.high),
            Part::High => z.high = to(z.high, keys, z.low, 127),
            Part::Soft => z.soft = to(z.soft, velocities, 0, z.hard),
            Part::Hard => z.hard = to(z.hard, velocities, z.soft, 127),
        }
    }
    map
}

/// Let every two of `picked` that lie over each other at an edge go over into
/// one another there: in key, or in velocity. How many there were.
pub fn blend(map: &mut Map, picked: &[u16]) -> usize {
    let all: Vec<Zone> = map.zones.clone();
    let mine = |z: &&Zone| picked.contains(&z.id);
    let shares = |a: (u8, u8), b: (u8, u8)| a.0 <= b.1 && b.0 <= a.1;
    // How far `a` reaches into `b`, which goes on beyond it.
    let over =
        |a: (u8, u8), b: (u8, u8)| (a.0 < b.0 && a.1 >= b.0 && a.1 < b.1).then(|| a.1 - b.0 + 1);
    let mut count = 0;
    let mut fade = |a: u16, b: u16, by: u8, keys: bool| {
        count += 1;
        for (id, end) in [(a, 1), (b, 0)] {
            let z = map.zone_mut(id).expect("it was in the map");
            let fade = if keys { &mut z.fade } else { &mut z.vel_fade };
            // From nothing just outside to all of it just past the last shared.
            fade[end] = by.min(64);
        }
    };
    for a in all.iter().filter(mine) {
        for b in all.iter().filter(mine) {
            // Two that take turns are never heard together.
            if a.turn != b.turn || a.on_release != b.on_release {
                continue;
            }
            let (ka, kb) = ((a.low, a.high), (b.low, b.high));
            let (va, vb) = ((a.soft, a.hard), (b.soft, b.hard));
            if let Some(by) = over(ka, kb).filter(|_| shares(va, vb)) {
                fade(a.id, b.id, by, true);
            }
            if let Some(by) = over(va, vb).filter(|_| shares(ka, kb)) {
                fade(a.id, b.id, by, false);
            }
        }
    }
    count
}

/// What is to be written on a zone: where, its name, its key where there is no
/// room for that, and in which colour.
struct Named {
    rect: Rect,
    name: String,
    key: String,
    ink: Color32,
}

/// Each name as far as the next zone that lies over it, so that no two are
/// written over each other.
fn name_them(p: &Painter, all: &[Named]) {
    for one in all {
        let r = one.rect;
        let beside = |o: &&Named| {
            let o = o.rect;
            o.min.x > r.min.x + 1.0 && o.min.y < r.max.y && r.min.y < o.max.y
        };
        let next = all.iter().filter(beside).map(|o| o.rect.min.x);
        let room = next.fold(r.max.x, f32::min) - r.min.x - 7.0;
        let font = FontId::proportional(NAME);
        let fits = [&one.name, &one.key]
            .map(|text| p.layout_no_wrap(text.clone(), font.clone(), one.ink))
            .into_iter()
            .find(|galley| galley.size().x <= room);
        if let Some(galley) = fits {
            p.galley(r.min + vec2(4.0, 3.0), galley, one.ink);
        }
    }
}

/// The whole picture.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut State,
    now: Option<&[f32]>,
) {
    let (whole, _) = ui.allocate_exact_size(vec2(INNER, HIGH), Sense::hover());
    let field = Field {
        rect: Rect::from_min_max(whole.min, whole.max - vec2(0.0, KEYS)),
    };
    let id = desk.id_of("zones");
    let resp = ui.interact(field.rect, id, Sense::click_and_drag());
    a11y::button(&resp, "The zones");
    let p = ui.painter_at(whole);
    plot::sink(&p, whole);
    let down = super::keys(now);
    ruled(&p, &field, down, desk.accent);
    let map = state.book.map.clone();
    let mut wants = Vec::new();
    for z in &map.zones {
        if !state.picked.contains(&z.id) {
            zone(&p, &field, desk, state, z, false, &mut wants);
        }
    }
    for z in &map.zones {
        if state.picked.contains(&z.id) {
            zone(&p, &field, desk, state, z, true, &mut wants);
        }
    }
    if map.zones.len() <= NAMED {
        name_them(&p, &wants);
    }
    hand(desk, ui, &resp, &field, state, &map);
    if let Some(Grab::Box(from)) = &state.grab {
        if let Some(to) = resp.interact_pointer_pos() {
            let r = Rect::from_two_pos(*from, to);
            let line = Stroke::new(1.0, theme::text());
            p.rect(
                r,
                0.0,
                theme::text().gamma_multiply(0.1),
                line,
                StrokeKind::Inside,
            );
        }
    }
    live.keyboard = Some(id);
    if live.deleted() {
        delete(desk, state);
    }
    let strip = Rect::from_min_max(pos2(whole.min.x, whole.max.y - KEYS), whole.max);
    keyboard(desk, ui, &p, strip, state, down);
    plot::rim(&p, whole);
}

/// Take away what is picked.
pub fn delete(desk: &mut Desk<'_, '_>, state: &mut State) {
    if state.picked.is_empty() {
        return;
    }
    let map = state
        .book
        .with(|m| m.zones.retain(|z| !state.picked.contains(&z.id)));
    state.picked.clear();
    let (map, sounds) = super::let_go(desk, map);
    super::replace(desk, map, sounds);
}

/// The octaves, some velocities, and the keys that are down.
fn ruled(p: &Painter, field: &Field, down: u128, accent: Color32) {
    for octave in 1..11 {
        p.vline(
            field.x(12.0 * octave as f32),
            field.rect.y_range(),
            plot::rule(),
        );
    }
    for v in [32.0, 64.0, 96.0] {
        p.hline(field.rect.x_range(), field.y(v), plot::rule());
    }
    let mut lit = Mesh::default();
    for key in (0..128).filter(|k| down >> k & 1 == 1) {
        let x = field.x(key as f32)..=field.x(key as f32 + 1.0);
        let column = Rect::from_x_y_ranges(x, field.rect.y_range());
        lit.add_colored_rect(column, accent.gamma_multiply(0.25));
    }
    p.add(lit);
}

fn zone(
    p: &Painter,
    field: &Field,
    desk: &Desk<'_, '_>,
    state: &State,
    z: &Zone,
    picked: bool,
    names: &mut Vec<Named>,
) {
    let r = field.of(z).shrink(0.5);
    let gone = !state.is_there(z.sound);
    let colour = match gone {
        true => theme::text_dim(),
        false => desk.accent,
    };
    let fill = colour.gamma_multiply(if picked { 0.45 } else { 0.18 });
    p.rect_filled(r, 2.0, fill);
    // Where it comes in, it is dark again.
    let shade = crate::faces::well().gamma_multiply(0.45);
    let mut fades = Mesh::default();
    let mut slope = |near: [Pos2; 2], far: [Pos2; 2]| {
        let n = fades.vertices.len() as u32;
        for (at, c) in near
            .into_iter()
            .map(|p| (p, shade))
            .chain(far.map(|p| (p, Color32::TRANSPARENT)))
        {
            fades.colored_vertex(at, c);
        }
        fades.add_triangle(n, n + 1, n + 2);
        fades.add_triangle(n + 1, n + 2, n + 3);
    };
    let (key, vel) = (field.rect.width() / 128.0, field.rect.height() / 128.0);
    let into = |by: u8, each: f32, most: f32| (f32::from(by) * each).min(most);
    if z.fade[0] > 0 {
        let x = r.min.x + into(z.fade[0], key, r.width());
        slope(
            [r.left_top(), r.left_bottom()],
            [pos2(x, r.min.y), pos2(x, r.max.y)],
        );
    }
    if z.fade[1] > 0 {
        let x = r.max.x - into(z.fade[1], key, r.width());
        slope(
            [r.right_top(), r.right_bottom()],
            [pos2(x, r.min.y), pos2(x, r.max.y)],
        );
    }
    if z.vel_fade[0] > 0 {
        let y = r.max.y - into(z.vel_fade[0], vel, r.height());
        slope(
            [r.left_bottom(), r.right_bottom()],
            [pos2(r.min.x, y), pos2(r.max.x, y)],
        );
    }
    if z.vel_fade[1] > 0 {
        let y = r.min.y + into(z.vel_fade[1], vel, r.height());
        slope(
            [r.left_top(), r.right_top()],
            [pos2(r.min.x, y), pos2(r.max.x, y)],
        );
    }
    p.add(fades);
    let edge = match picked {
        true => Stroke::new(1.5, theme::text()),
        false => Stroke::new(1.0, colour.gamma_multiply(0.8)),
    };
    p.rect_stroke(r, 2.0, edge, StrokeKind::Inside);
    if r.height() > 14.0 {
        let ink = if picked {
            theme::text()
        } else {
            theme::text_dim()
        };
        names.push(Named {
            rect: r,
            name: state.book.info(z.sound).name,
            key: super::said(z.root),
            ink,
        });
    }
}

/// Everything a hand does to the zones.
fn hand(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &Response,
    field: &Field,
    state: &mut State,
    map: &Arc<Map>,
) {
    let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
    // Of several over each other the one that is picked, or the last; and one it
    // is on before one whose edge it is only next to.
    let under = |at: Pos2, picked: &[u16]| -> Vec<(u16, Part)> {
        let hit = |z: &Zone| {
            field
                .part(z, at)
                .map(|p| (z.id, p, field.of(z).contains(at)))
        };
        let mut all: Vec<_> = map.zones.iter().rev().filter_map(hit).collect();
        all.sort_by_key(|(id, _, on)| (!picked.contains(id), !on));
        all.into_iter().map(|(id, part, _)| (id, part)).collect()
    };
    if let Some(at) = resp.hover_pos().filter(|_| state.grab.is_none()) {
        if let Some((_, part)) = under(at, &state.picked).first() {
            ui.ctx().set_cursor_icon(match part {
                Part::Body => CursorIcon::Grab,
                Part::Low | Part::High => CursorIcon::ResizeHorizontal,
                Part::Soft | Part::Hard => CursorIcon::ResizeVertical,
            });
        }
    }
    if resp.clicked() {
        resp.request_focus();
        let at = resp.interact_pointer_pos().unwrap_or(field.rect.center());
        let here = under(at, &state.picked);
        pick(&mut state.picked, &here, more);
    }
    if resp.drag_started() {
        resp.request_focus();
        let at = ui.input(|i| i.pointer.press_origin());
        let at = at.unwrap_or(field.rect.center());
        state.grab = Some(match under(at, &state.picked).first() {
            Some((id, part)) => {
                if !state.picked.contains(id) {
                    if !more {
                        state.picked.clear();
                    }
                    state.picked.push(*id);
                }
                Grab::Zone(*part, map.clone())
            }
            None => Grab::Box(at),
        });
    }
    let (Some(grab), Some(at)) = (&state.grab, resp.interact_pointer_pos()) else {
        state.grab = None;
        return;
    };
    let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
    let id = resp.id.with("move");
    match grab {
        Grab::Zone(part, from) if resp.dragged() => {
            let keys = field.key(at.x) - field.key(origin.x);
            let up = field.velocity(at.y) - field.velocity(origin.y);
            // One way at a time, until it has gone some way in the other.
            let up = if up.abs() < 6.0 && *part == Part::Body {
                0.0
            } else {
                up
            };
            let to = moved(
                from,
                &state.picked,
                *part,
                keys.round() as i32,
                up.round() as i32,
            );
            book::drag(desk, ui, resp, id, &to);
        }
        Grab::Box(from) if resp.drag_stopped() => {
            let r = Rect::from_two_pos(*from, at);
            if !more {
                state.picked.clear();
            }
            for z in map.zones.iter().filter(|z| field.of(z).intersects(r)) {
                if !state.picked.contains(&z.id) {
                    state.picked.push(z.id);
                }
            }
        }
        _ => {}
    }
    if resp.drag_stopped() {
        intent::end_drag(ui, id);
        state.grab = None;
    }
}

/// What a click on `here` picks: with `more`, one besides, or one fewer; without,
/// the next of those that lie over each other.
fn pick(picked: &mut Vec<u16>, here: &[(u16, Part)], more: bool) {
    let Some((first, _)) = here.first() else {
        if !more {
            picked.clear();
        }
        return;
    };
    if more {
        match picked.contains(first) {
            true => picked.retain(|p| p != first),
            false => picked.push(*first),
        }
        return;
    }
    let alone = picked.len() == 1 && picked[0] == *first;
    let next = if alone {
        here.last().unwrap_or(&here[0]).0
    } else {
        *first
    };
    *picked = vec![next];
}

/// The keys along the bottom, to be played, with those that are down lit.
fn keyboard(desk: &mut Desk<'_, '_>, ui: &Ui, p: &Painter, strip: Rect, state: &State, down: u128) {
    let each = strip.width() / 128.0;
    let key = |k: usize| strip.min.x + k as f32 * each;
    let well = crate::faces::well();
    let mut keys = Mesh::default();
    for k in 0..128usize {
        let black = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
        let over = state.book.over(k as u8).is_some();
        let colour = match (down >> k & 1 == 1, black) {
            (true, _) => desk.accent,
            (_, true) => well,
            (_, false) => well.lerp_to_gamma(theme::text_dim(), if over { 0.6 } else { 0.3 }),
        };
        let r = Rect::from_min_max(
            pos2(key(k), strip.min.y + 1.0),
            pos2(key(k + 1) - 0.6, strip.max.y),
        );
        keys.add_colored_rect(r, colour);
    }
    p.add(keys);
    for octave in 0..10 {
        let x = key(12 * (octave + 1)) + 1.5;
        let name = format!("C{octave}");
        small(
            p,
            pos2(x, strip.max.y - 1.0),
            Align2::LEFT_BOTTOM,
            &name,
            theme::text(),
        );
    }
    if let Some(z) = state.zone() {
        let x = key(z.root.into()) + 0.5 * each;
        p.circle(
            pos2(x, strip.min.y + 6.0),
            3.0,
            desk.accent,
            Stroke::new(1.0, theme::text()),
        );
    }
    let resp = ui.interact(strip, desk.id_of("keyboard"), Sense::click_and_drag());
    a11y::button(&resp, "Keyboard");
    let held = resp.is_pointer_button_down_on();
    if let Some(at) = resp.interact_pointer_pos().filter(|_| held) {
        let pitch = ((at.x - strip.min.x) / each).clamp(0.0, 127.0) as u8;
        // Harder further down a key, as on the real ones.
        let velocity = ((at.y - strip.min.y) / strip.height()).clamp(0.2, 1.0);
        desk.out.push(Intent::Audition(Audition {
            track: desk.track,
            pitch,
            velocity,
        }));
    }
}

/// Which key is at `at`, if the keyboard or the map is.
pub fn key_at(whole: Rect, at: Pos2) -> Option<u8> {
    let field = Field { rect: whole };
    let on = at.x >= whole.min.x && at.x < whole.max.x && at.y > whole.max.y - KEYS;
    on.then(|| field.key(at.x).clamp(0.0, 127.0) as u8)
}

/// What can be done to all that is picked at once.
pub fn buttons(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    ui.spacing_mut().item_spacing.x = GAP * 0.5;
    desk.dim = state.picked.len() < 2;
    let id = desk.id_of("blend");
    let said = "Crossfade the picked zones where they lie over each other";
    if desk
        .press(ui, id, "Blend overlaps", said, false)
        .on_hover_text(said)
        .clicked()
    {
        let mut map = Map::clone(&state.book.map);
        if blend(&mut map, &state.picked) > 0 {
            book::put(desk, &map);
        }
    }
    desk.dim = state.picked.is_empty();
    let id = desk.id_of("copy");
    if desk
        .press(ui, id, "Copy", "Put a copy over each picked zone", false)
        .clicked()
    {
        let mut new = Vec::new();
        let map = state.book.with(|m| {
            for id in &state.picked {
                let copy = m.zone(*id).cloned();
                new.extend(copy.and_then(|z| m.add(z)));
            }
        });
        book::put(desk, &map);
        state.picked = new;
    }
    let id = desk.id_of("delete");
    if desk
        .press(ui, id, "Delete", "Delete the picked zones", false)
        .clicked()
    {
        delete(desk, state);
    }
    desk.dim = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(zones: &[Zone]) -> Map {
        let mut m = Map::default();
        zones.iter().for_each(|z| {
            m.add(z.clone());
        });
        m
    }

    #[test]
    fn zones_that_are_moved_together_stay_as_far_apart_at_the_end_of_the_keys() {
        let z = |low, high| Zone {
            low,
            high,
            soft: 10,
            hard: 100,
            ..Zone::default()
        };
        let m = map(&[z(20, 30), z(40, 50), z(60, 70)]);
        let to = moved(&m, &[0, 1], Part::Body, -50, 500);
        assert_eq!((to.zones[0].low, to.zones[0].high), (0, 10));
        assert_eq!((to.zones[1].low, to.zones[1].high), (20, 30));
        assert_eq!((to.zones[1].soft, to.zones[1].hard), (37, 127));
        assert_eq!(to.zones[2], m.zones[2]);
        // A tune stays in tune; a drum goes with its key.
        assert_eq!(to.zones[0].root, 60);
        let drum = Zone {
            low: 36,
            high: 36,
            root: 36,
            follow: 0.0,
            ..Zone::default()
        };
        assert_eq!(
            moved(&map(&[drum]), &[0], Part::Body, 2, 0).zones[0].root,
            38
        );
    }

    #[test]
    fn an_edge_stops_at_the_other() {
        let m = map(&[Zone {
            low: 40,
            high: 50,
            ..Zone::default()
        }]);
        assert_eq!(moved(&m, &[0], Part::Low, 90, 0).zones[0].low, 50);
        assert_eq!(moved(&m, &[0], Part::High, -90, 0).zones[0].high, 40);
        assert_eq!(moved(&m, &[0], Part::Hard, 0, -900).zones[0].hard, 0);
    }

    #[test]
    fn two_that_lie_over_each_other_are_together_as_loud_as_one() {
        let mut m = map(&[
            Zone {
                high: 63,
                ..Zone::default()
            },
            Zone {
                low: 52,
                ..Zone::default()
            },
        ]);
        assert_eq!(blend(&mut m, &[0, 1]), 1);
        for key in 40..80u8 {
            let loud: f32 = m.zones.iter().map(|z| z.at(key, 100).powi(2)).sum();
            assert!((loud - 1.0).abs() < 1e-3, "{key}: {loud}");
        }
        // In velocity too, and those that take turns are left alone.
        let mut m = map(&[
            Zone {
                hard: 80,
                ..Zone::default()
            },
            Zone {
                soft: 61,
                ..Zone::default()
            },
            Zone {
                soft: 61,
                turn: [1, 2],
                ..Zone::default()
            },
        ]);
        assert_eq!(blend(&mut m, &[0, 1, 2]), 1);
        for v in 1..=127u8 {
            let loud: f32 = m.zones[..2].iter().map(|z| z.at(60, v).powi(2)).sum();
            assert!((loud - 1.0).abs() < 1e-3, "{v}: {loud}");
        }
    }

    #[test]
    fn a_second_click_picks_what_is_under_the_first() {
        let here = [(3, Part::Body), (1, Part::Body)];
        let mut picked = Vec::new();
        pick(&mut picked, &here, false);
        assert_eq!(picked, [3]);
        pick(&mut picked, &here, false);
        assert_eq!(picked, [1]);
        pick(&mut picked, &[(1, Part::Low), (3, Part::Low)], true);
        assert!(picked.is_empty());
    }
}
