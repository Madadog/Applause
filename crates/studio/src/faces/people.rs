//! **Who sits where**, as they are heard: from the left to the right, and the
//! ones at the back further up, round whoever conducts them. Whoever plays is
//! lit, as loud as it is.
//!
//! A small ring is somebody who is made of what the one beside them plays, a
//! little later and with a vibrato of their own.

use applause_session::strings::Sits;
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::plot;
use crate::{a11y, theme};

const HEIGHT: f32 = 214.0;
/// How far from somebody the mouse still means them.
const NEAR: f32 = 16.0;

/// A note that somebody plays.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plays {
    pub who: usize,
    pub pitch: f32,
    /// From 0, where it is not to be seen any more, to 1.
    pub loud: f32,
}

/// The part of the picture they sit in.
fn stage(rect: Rect) -> Rect {
    Rect::from_min_max(rect.min + vec2(40.0, 30.0), rect.max - vec2(40.0, 18.0))
}

/// Where in the picture somebody is.
pub fn place(rect: Rect, s: &Sits) -> Pos2 {
    let stage = stage(rect);
    let from = pos2(stage.center().x, stage.max.y);
    // In a half circle, flattened to fit: those at its ends are at the front.
    let round = (1.0 - (0.88 * s.across).powi(2)).sqrt();
    // However far back somebody is, there is room for them.
    let back = s.back / (s.back + 4.0);
    let up = stage.height() * (0.28 + back) * round;
    let aside = 0.5 * stage.width() * s.across * (0.9 + 0.1 * back);
    from + vec2(aside, -up)
}

/// What somebody has in their hands, loudest first.
fn plays(on: &[Plays], who: usize) -> Vec<Plays> {
    let mut on: Vec<Plays> = on.iter().filter(|s| s.who == who).copied().collect();
    on.sort_by(|a, b| b.loud.total_cmp(&a.loud));
    on
}

/// Everybody, `wide`, and what they play.
pub fn show(ui: &mut Ui, wide: f32, all: &[Sits], on: &[Plays], colour: Color32) {
    let (rect, resp) = ui.allocate_exact_size(vec2(wide, HEIGHT), Sense::hover());
    a11y::button(&resp, "Who sits where");
    if !on.is_empty() {
        crate::calm::here(ui, rect);
        crate::pace::next(ui.ctx(), 60.0);
    }
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    floor(&painter, rect);
    names(&painter, rect, all);
    let size = if all.len() > 20 { 6.5 } else { 8.5 };
    for s in all.iter().rev() {
        let loud = plays(on, s.who).first().map_or(0.0, |s| s.loud);
        one(&painter, place(rect, s), s.made, size, loud, colour);
    }
    plot::rim(&painter, rect);
    let under = resp.hover_pos().and_then(|at| {
        let far = |s: &Sits| place(rect, s).distance(at);
        let near = all.iter().min_by(|a, b| far(a).total_cmp(&far(b)))?;
        (far(near) < NEAR).then_some(near)
    });
    if let Some(s) = under {
        let said = says(s, &plays(on, s.who), all.len());
        resp.on_hover_text_at_pointer(said);
    }
}

fn says(s: &Sits, on: &[Plays], all: usize) -> String {
    let who = match (all, s.made) {
        (1, _) => "One player".into(),
        (_, false) => format!("{}, number {}", s.part, s.nth + 1),
        (_, true) => format!("Made of {}, number {}", s.part.to_lowercase(), s.nth + 1),
    };
    let name = |s: &Plays| applause_edit::ops::notes::pitch_name(s.pitch.round() as u8);
    let notes: Vec<String> = on.iter().take(4).map(name).collect();
    match notes.is_empty() {
        true => who,
        false => format!("{who}: {}", notes.join(" ")),
    }
}

/// How far back it goes, and where it is listened to from.
fn floor(painter: &Painter, rect: Rect) {
    for back in [0.0, 2.0, 5.0, 10.0] {
        let on = |k: i32| {
            let across = k as f32 / 24.0;
            place(
                rect,
                &Sits {
                    who: 0,
                    made: false,
                    part: "",
                    nth: 0,
                    across,
                    back,
                },
            )
        };
        plot::line(painter, (-24..=24).map(on).collect(), plot::rule());
    }
    let (stage, dim) = (stage(rect), theme::text_dim());
    let y = stage.max.y + 9.0;
    for (x, align, text) in [
        (stage.min.x, Align2::LEFT_CENTER, "left"),
        (stage.center().x, Align2::CENTER_CENTER, "heard from here"),
        (stage.max.x, Align2::RIGHT_CENTER, "right"),
    ] {
        small(painter, pos2(x, y), align, text, dim);
    }
}

/// What each part is called, over the middle of it, if there are several.
fn names(painter: &Painter, rect: Rect, all: &[Sits]) {
    let one = |s: &&Sits| !s.made && s.nth == 0;
    if all.iter().filter(one).count() < 2 {
        return;
    }
    for first in all.iter().filter(one) {
        let part = all.iter().filter(|s| s.part == first.part);
        let at: Vec<Pos2> = part.map(|s| place(rect, s)).collect();
        let x = at.iter().map(|p| p.x).sum::<f32>() / at.len() as f32;
        let top = at.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let over = pos2(x, top - 18.0);
        small(
            painter,
            over,
            Align2::CENTER_CENTER,
            first.part,
            theme::text_dim(),
        );
    }
}

fn one(painter: &Painter, at: Pos2, made: bool, size: f32, loud: f32, colour: Color32) {
    let lit = theme::text_dim()
        .gamma_multiply(0.55)
        .lerp_to_gamma(colour, loud.sqrt());
    if made {
        painter.circle_stroke(at, 0.55 * size, Stroke::new(1.5, lit));
        return;
    }
    if loud > 0.0 {
        painter.circle_filled(at, size + 7.0 * loud, colour.gamma_multiply(0.22));
    }
    painter.circle_filled(at, size, lit);
}
