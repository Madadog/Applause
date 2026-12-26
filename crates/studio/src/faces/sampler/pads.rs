//! **Sixteen pads**, a bank of keys at a time, the lowest at the bottom left as
//! drum machines have them. A press plays one and picks it; a file let go over
//! one is put on it.

use applause_session::sampler::map::Zone;
use applause_session::sampler::names::FIRST_PAD;
use applause_session::Audition;
use egui::{pos2, vec2, Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};

use super::{wave, State, GAP, INNER};
use crate::faces::controls::small;
use crate::faces::desk::{Desk, Unit};
use crate::intent::Intent;
use crate::{a11y, theme};

const HIGH: f32 = 186.0;
const WIDE: f32 = 372.0;
const BETWEEN: f32 = 4.0;
/// The banks: from the lowest key there is, so that one of them begins at the
/// first pad.
const BANKS: usize = 8;
const FIRST_BANK: usize = FIRST_PAD as usize / 16;
const LOWEST: usize = FIRST_PAD as usize - 16 * FIRST_BANK;

/// The key of pad `n`, if there are that many keys.
fn key(bank: usize, n: usize) -> Option<u8> {
    let key = LOWEST + 16 * bank + n;
    (key < 128).then_some(key as u8)
}

fn pad(rect: Rect, n: usize) -> Rect {
    let size = (rect.size() - vec2(3.0, 3.0) * BETWEEN) / 4.0;
    let (across, up) = ((n % 4) as f32, (n / 4) as f32);
    let low = rect.left_bottom() + vec2(across * (size.x + BETWEEN), -up * (size.y + BETWEEN));
    Rect::from_min_size(low - vec2(0.0, size.y), size)
}

/// Which bank is shown at first.
pub fn first() -> usize {
    FIRST_BANK
}

/// The key whose pad is at `at`.
pub fn key_at(state: &State, at: Pos2) -> Option<u8> {
    let on = |n: &usize| pad(state.pads, *n).contains(at);
    (0..16).find(on).and_then(|n| key(state.bank, n))
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, now: Option<&[f32]>) {
    let (whole, _) = ui.allocate_exact_size(vec2(INNER, HIGH), Sense::hover());
    let left = Rect::from_min_size(whole.min, vec2(WIDE, HIGH));
    let right = Rect::from_min_max(pos2(left.max.x + GAP, whole.min.y), whole.max);
    let rows = Rect::from_min_max(left.min, left.max - vec2(0.0, 24.0));
    state.pads = rows;
    let down = super::keys(now);
    for n in 0..16 {
        let Some(key) = key(state.bank, n) else {
            continue;
        };
        one(desk, ui, state, pad(rows, n), key, down >> key & 1 == 1);
    }
    banks(desk, ui, state, left);
    // Beside them what is on the one that is picked.
    let id = desk.id_of("wave");
    match state.zone().cloned() {
        Some(zone) => {
            let picture = wave::draw(desk, ui, right, state, &zone, id);
            wave::marks(desk, ui, state, &picture, &zone);
            wave::heads(ui, &picture.axis, now, |z| z == zone.id);
            wave::title(ui, &picture, "");
            crate::faces::plot::rim(&ui.painter_at(right), right);
        }
        None => super::empty(ui, right, "Hit a pad to see what is on it"),
    }
}

fn banks(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, left: Rect) {
    let row = Rect::from_min_max(pos2(left.min.x, left.max.y - 20.0), left.max);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(row));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for bank in 0..BANKS {
            let first = key(bank, 0).unwrap_or(0);
            let name = super::said(first);
            let id = desk.id_of(("bank", bank));
            let on = bank == state.bank;
            let said = format!("Pads from {name}");
            if desk.press(ui, id, &name, &said, on).clicked() {
                state.bank = bank;
            }
        }
    });
}

fn one(desk: &mut Desk<'_, '_>, ui: &Ui, state: &mut State, rect: Rect, key: u8, down: bool) {
    let zones: Vec<Zone> = {
        let over = |z: &&Zone| z.low <= key && key <= z.high;
        state.book.map.zones.iter().filter(over).cloned().collect()
    };
    let name = zones.first().map(|z| state.book.info(z.sound).name);
    let resp = ui.interact(rect, desk.id_of(("pad", key)), Sense::click_and_drag());
    let known = super::said(key);
    a11y::button(
        &resp,
        format!("Pad {known} {}", name.clone().unwrap_or_default()),
    );
    let mine = zones.iter().any(|z| state.picked.contains(&z.id));
    let p = ui.painter_at(rect);
    let fill = match (down, zones.is_empty()) {
        (true, _) => desk.accent,
        (_, true) => crate::faces::well(),
        (_, false) if resp.hovered() => theme::row_focus(),
        (_, false) => theme::slot().lerp_to_gamma(desk.accent, 0.12),
    };
    let edge = match mine {
        true => Stroke::new(1.5, desk.accent),
        false => Stroke::new(1.0, theme::grid_bar()),
    };
    p.rect(rect, CornerRadius::same(4), fill, edge, StrokeKind::Inside);
    let (ink, quiet) = match down {
        true => (
            crate::faces::ink(desk.accent),
            crate::faces::ink(desk.accent),
        ),
        false => (theme::text(), theme::text_dim()),
    };
    let corner = rect.left_top() + vec2(5.0, 3.0);
    small(&p, corner, Align2::LEFT_TOP, &known, quiet);
    if let Some(name) = name {
        let more = match zones.len() {
            1 => String::new(),
            n => format!(" +{}", n - 1),
        };
        let at = rect.left_bottom() + vec2(5.0, -4.0);
        small(&p, at, Align2::LEFT_BOTTOM, &format!("{name}{more}"), ink);
    }
    if resp.is_pointer_button_down_on() {
        if !mine || ui.input(|i| i.pointer.any_pressed()) {
            state.picked = zones.iter().map(|z| z.id).collect();
        }
        // Harder nearer the middle.
        let at = resp.interact_pointer_pos().unwrap_or(rect.center());
        let off = (at - rect.center()) / rect.size();
        let velocity = (1.0 - 1.2 * off.length()).clamp(0.25, 1.0);
        desk.out.push(Intent::Audition(Audition {
            track: desk.track,
            pitch: key,
            velocity,
        }));
    }
}

/// The key it is called by.
pub fn name(key: u8) -> String {
    let info = applause_session::ParamInfo::new(0, "", 0.0, 127.0, 0.0);
    match key {
        0 => "C-1".into(),
        key => Unit::Key.say(&info, key.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bank_begins_at_the_first_pad_and_all_keys_are_in_one() {
        assert_eq!(key(first(), 0), Some(FIRST_PAD as u8));
        let all: Vec<u8> = (0..BANKS)
            .flat_map(|b| (0..16).filter_map(move |n| key(b, n)))
            .collect();
        assert_eq!(all.first(), Some(&(LOWEST as u8)));
        assert_eq!(all.last(), Some(&127));
        assert!(all.windows(2).all(|w| w[1] == w[0] + 1));
    }
}
