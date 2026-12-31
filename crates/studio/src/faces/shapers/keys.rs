//! The keyboard over an effect for notes: which keys are held, and which are
//! played instead.

use applause_session::shapers::told;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui};

use super::super::controls::small;
use super::super::desk::Desk;
use super::super::signal::Live;
use super::super::well;
use crate::{a11y, theme};

/// The keys of a piano.
const FIRST: u8 = 21;
const LAST: u8 = 108;

pub const HEIGHT: f32 = 62.0;
/// What is over the keys: the ones that are held.
const OVER: f32 = 14.0;

/// How a key is to look, besides what is played on it.
#[derive(Clone, Copy, Default)]
pub struct Look {
    /// It does not get through.
    pub shut: bool,
    /// It is one of a scale; and it is the one the scale is called after.
    pub of: bool,
    pub root: bool,
}

fn black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// White keys from the first up to `key`.
fn whites(key: u8) -> usize {
    (FIRST..key).filter(|k| !black(*k)).count()
}

pub struct Keys {
    rect: Rect,
    wide: f32,
}

impl Keys {
    pub fn new(whole: Rect) -> Self {
        let rect = Rect::from_min_max(whole.min + vec2(0.0, OVER), whole.max);
        let wide = rect.width() / whites(LAST + 1) as f32;
        Self { rect, wide }
    }

    pub fn key(&self, key: u8) -> Rect {
        let key = key.clamp(FIRST, LAST);
        let x = self.rect.min.x + whites(key) as f32 * self.wide;
        match black(key) {
            true => {
                let size = vec2(self.wide * 0.66, self.rect.height() * 0.6);
                Rect::from_min_size(pos2(x - size.x * 0.5, self.rect.min.y), size)
            }
            false => Rect::from_min_size(
                pos2(x, self.rect.min.y),
                vec2(self.wide, self.rect.height()),
            ),
        }
    }

    pub fn at(&self, at: egui::Pos2) -> u8 {
        let keys = || FIRST..=LAST;
        let y = at.y.clamp(self.rect.min.y, self.rect.max.y - 1.0);
        let x = at.x.clamp(self.rect.min.x, self.rect.max.x - 1.0);
        let on = |k: &u8| self.key(*k).contains(pos2(x, y));
        let over = keys().filter(|k| black(*k)).find(on);
        over.or_else(|| keys().filter(|k| !black(*k)).find(on))
            .unwrap_or(LAST)
    }
}

/// Draw them, and hand back where they are and what the mouse does there.
pub fn show(
    desk: &Desk<'_, '_>,
    ui: &mut Ui,
    live: &Live,
    look: impl Fn(u8) -> Look,
) -> (Keys, egui::Response) {
    let size = vec2(ui.available_width(), HEIGHT);
    let (whole, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    a11y::button(&resp, "What is held and what is played");
    let keys = Keys::new(whole);
    // A key that was down for less than a frame was down.
    let lately = || live.told.back(8).filter(|r| r.len() == told::WIDTH);
    let has = |from: usize, key: u8| lately().any(|r| told::has(r, from, key));
    let p = ui.painter_at(whole);
    p.rect_filled(whole, CornerRadius::same(3), well());
    let all = || FIRST..=LAST;
    for key in all()
        .filter(|k| !black(*k))
        .chain(all().filter(|k| black(*k)))
    {
        let (rect, look) = (keys.key(key), look(key));
        let ivory = match black(key) {
            true => theme::key_black(),
            false => theme::key_white(),
        };
        let fill = match (has(told::PLAYED, key), look.shut) {
            (true, _) => desk.accent,
            (_, true) => ivory.lerp_to_gamma(well(), 0.72),
            _ => ivory,
        };
        let round = CornerRadius {
            sw: 2,
            se: 2,
            ..CornerRadius::ZERO
        };
        p.rect(
            rect,
            round,
            fill,
            Stroke::new(0.75, well()),
            StrokeKind::Inside,
        );
        let foot = pos2(rect.center().x, rect.max.y - 5.0);
        if look.of {
            let much = if look.root { 1.0 } else { 0.5 };
            let ink = ivory.lerp_to_gamma(desk.accent, much);
            p.circle_filled(foot, if look.root { 3.0 } else { 2.0 }, ink);
        } else if key % 12 == 0 && !look.shut {
            let name = format!("C{}", i32::from(key) / 12 - 1);
            let at = foot + vec2(0.0, 4.0);
            small(
                &p,
                at,
                Align2::CENTER_BOTTOM,
                &name,
                Color32::from_gray(0x60),
            );
        }
        if has(told::HELD, key) {
            let at = pos2(rect.center().x, whole.min.y + OVER * 0.5);
            p.circle_filled(at, 3.5, theme::text());
        }
    }
    (keys, resp)
}
