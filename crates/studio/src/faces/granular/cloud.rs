//! **The tape, and the grains cut from it.** Now is at the right, and what was
//! played runs away to the left. Every grain is where on the tape it is
//! reading, as high as it is transposed, a little up for the left side and down
//! for the right, and as big as it is loud. The box is where grains may be cut
//! and how they may be transposed: take hold of its two rings.

use applause_session::effects::granular::params::{length_beats, param as p, LENGTHS};
use applause_session::effects::granular::{told, Seen};
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui,
};

use super::super::controls::small;
use super::super::desk::Desk;
use super::super::plot;
use super::super::signal::{Heard, Live};
use crate::visualiser::plot::ribbon;
use crate::visualiser::tint;
use crate::{a11y, theme};

const HEIGHT: f32 = 200.0;
/// Semitones from the middle to the top.
const REACH: f32 = 26.0;
/// Readings there are in a second, about.
const READINGS: f32 = 125.0;
/// How many seconds it is wide: one of a few, so that it does not stretch
/// under a hand.
const SPANS: [f32; 7] = [0.5, 1.0, 1.5, 2.5, 4.0, 6.0, 9.0];

#[derive(Default)]
pub struct State {
    span: f32,
    held: bool,
}

/// Where everything on it is.
struct Place {
    rect: Rect,
    /// Now, and a second.
    now: f32,
    second: f32,
}

impl Place {
    fn x(&self, lag: f32) -> f32 {
        self.now - lag * self.second
    }

    fn y(&self, pitch: f32) -> f32 {
        let half = self.rect.height() * 0.5 - 8.0;
        self.rect.center().y - (pitch / REACH).clamp(-1.0, 1.0) * half
    }

    fn lag(&self, x: f32) -> f32 {
        (self.now - x) / self.second
    }

    fn pitch(&self, y: f32) -> f32 {
        let half = self.rect.height() * 0.5 - 8.0;
        (self.rect.center().y - y) / half * REACH
    }
}

/// How high a level stands, from 0 to 1.
fn height(level: f32) -> f32 {
    const LEAST: f32 = -42.0;
    (1.0 - 20.0 * level.max(1e-6).log10() / LEAST).clamp(0.0, 1.0)
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut State,
    heard: &Heard,
) {
    let tempo = desk.doc().tempo.bpm_at(0.0);
    let seconds = |v: f32| (length_beats(v) * 60.0 / tempo) as f32;
    let synced = desk.is_on(p::SYNC);
    let lag = match synced {
        true => {
            let mut lag = seconds(desk.value(p::BEHIND));
            while lag > 6.0 {
                lag *= 0.5;
            }
            lag
        }
        false => desk.value(p::POSITION),
    };
    let spray = desk.value(p::SPRAY);
    if !state.held || state.span == 0.0 {
        let want = (lag * (1.0 + desk.value(p::TO_POSITION).abs()) + spray) * 1.12;
        let fits = SPANS.into_iter().find(|s| *s >= want);
        state.span = fits.unwrap_or(SPANS[SPANS.len() - 1]);
    }
    let size = vec2(ui.available_width(), HEIGHT);
    let (whole, resp) = ui.allocate_exact_size(size, Sense::hover());
    a11y::button(&resp, "The tape");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(
        whole.min + vec2(plot::GUTTER.x, 0.0),
        whole.max - vec2(0.0, plot::GUTTER.y),
    );
    let place = Place {
        rect,
        now: rect.max.x - 12.0,
        second: (rect.width() - 12.0) / state.span,
    };
    live.settles = (state.span * READINGS) as usize + 16;
    let q = ui.painter_at(rect);

    let last = live.told.last().filter(|r| r.len() == told::WIDTH);
    let frozen = last.is_some_and(|r| r[told::FROZEN] > 0.5);
    ruler(&q, &well, &place, state.span);
    tape(&q, live, heard, &place, frozen, desk.accent);
    if let Some(r) = last {
        grains(&q, &place, r, desk.accent);
    }
    let moved = last.map(|r| r[told::LAG]);
    let moved = moved.filter(|now| (now - lag).abs() > 0.004 && !state.held);
    if let Some(now) = moved {
        // Where the LFO has it, if that is somewhere else.
        let x = place.x(now + spray)..=place.x(now);
        let there = Rect::from_x_y_ranges(x, rect.y_range());
        q.rect_filled(there, 0.0, desk.accent.gamma_multiply(0.06));
        let line = Stroke::new(1.0, desk.accent.gamma_multiply(0.5));
        q.vline(there.max.x, rect.y_range(), line);
    }
    state.held = reach(desk, ui, &q, &place, lag, spray, &seconds);
    let count = last.map_or(0.0, |r| r[told::COUNT]);
    if count > 0.0 {
        let many = if count == 1.0 { "grain" } else { "grains" };
        let at = whole.left_top() + vec2(plot::GUTTER.x + 6.0, 4.0);
        let text = format!("{count:.0} {many}");
        small(&well, at, Align2::LEFT_TOP, &text, theme::text_dim());
    }
    if frozen {
        let at = pos2(place.now - 6.0, whole.min.y + 4.0);
        small(&well, at, Align2::RIGHT_TOP, "held", desk.accent);
    }
    plot::rim(&well, whole);
}

/// Seconds along the bottom, octaves up the side.
fn ruler(q: &Painter, well: &Painter, place: &Place, span: f32) {
    let dim = theme::text_dim();
    let step = [0.1, 0.25, 0.5, 1.0].into_iter().find(|s| span / s <= 9.0);
    let step = step.unwrap_or(1.0);
    for k in 1..=(span / step) as usize {
        let at = k as f32 * step;
        q.vline(place.x(at), place.rect.y_range(), plot::rule());
        let name = match at < 1.0 {
            true => format!("{:.0} ms", at * 1_000.0),
            false => format!("{at} s"),
        };
        let under = pos2(place.x(at), place.rect.max.y + 1.0);
        if under.x > place.rect.min.x + 14.0 {
            small(well, under, Align2::CENTER_TOP, &name, dim);
        }
    }
    let under = pos2(place.now, place.rect.max.y + 1.0);
    small(well, under, Align2::CENTER_TOP, "now", dim);
    let line = Stroke::new(1.0, dim.gamma_multiply(0.6));
    q.vline(place.now, place.rect.y_range(), line);
    for pitch in [-24.0, -12.0, 0.0, 12.0, 24.0] {
        let y = place.y(pitch);
        let line = match pitch == 0.0 {
            true => Stroke::new(1.0, theme::grid_bar()),
            false => plot::rule(),
        };
        q.hline(place.rect.x_range(), y, line);
        let at = pos2(place.rect.min.x - 4.0, y);
        let name = if pitch == 0.0 {
            "0".into()
        } else {
            format!("{pitch:+.0}")
        };
        small(well, at, Align2::RIGHT_CENTER, &name, dim);
    }
}

/// What is on the tape. Held, it stands still: what has been played since is
/// not on it.
fn tape(q: &Painter, live: &Live, heard: &Heard, place: &Place, frozen: bool, accent: Color32) {
    let rows: Vec<&[f32]> = live.told.back(1_500).collect();
    let since = match frozen {
        true => {
            let held = |r: &&&[f32]| r[told::FROZEN] > 0.5;
            rows.iter().rev().take_while(held).count()
        }
        false => 0,
    };
    let rate = heard.rate();
    let each = ((rate / READINGS) as i64 / 32 * 32).max(32) as f32 / rate;
    let (middle, half) = (place.rect.center().y, place.rect.height() * 0.5 - 8.0);
    let columns = rows
        .iter()
        .rev()
        .skip(since)
        .enumerate()
        .map_while(|(k, r)| {
            let x = place.x((k as f32 + 0.5) * each);
            let tall = height(r[told::IN]) * half;
            (x > place.rect.min.x - 2.0).then_some((x, middle - tall, middle + tall))
        });
    let colour = match frozen {
        true => accent.gamma_multiply(0.22),
        false => theme::text_dim().gamma_multiply(0.24),
    };
    let mut mesh = Mesh::default();
    ribbon(&mut mesh, columns, colour);
    q.add(Shape::mesh(mesh));
}

fn grains(q: &Painter, place: &Place, r: &[f32], accent: Color32) {
    let turned = tint(3);
    for seen in r[told::GRAINS..].chunks_exact(2).filter_map(Seen::unpack) {
        let at = pos2(place.x(seen.lag), place.y(seen.pitch) + 9.0 * seen.side);
        let colour = if seen.reversed { turned } else { accent };
        // It is told by its square root, and drawn by its decibels.
        let loud = height(seen.level * seen.level);
        q.circle_filled(at, 4.0 + 12.0 * loud, colour.gamma_multiply(0.28));
        q.circle_filled(at, 2.0 + 2.0 * loud, colour);
        // What of the tape it has been over: behind it, whichever way it goes.
        let over = seen.along * r[told::SIZE] * 0.001 * (seen.pitch / 12.0).exp2();
        let way = if seen.reversed { 1.0 } else { -1.0 };
        let tail = pos2(at.x + way * (over * place.second).clamp(4.0, 80.0), at.y);
        q.line_segment([tail, at], Stroke::new(2.0, colour.gamma_multiply(0.6)));
    }
}

/// Where grains may be cut and how they may be transposed, with a ring at
/// either corner. Whether one is held.
fn reach(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    q: &Painter,
    place: &Place,
    lag: f32,
    spray: f32,
    seconds: &impl Fn(f32) -> f32,
) -> bool {
    let (pitch, spread) = (desk.value(p::PITCH), desk.value(p::SPREAD));
    let far = Rect::from_two_pos(
        pos2(place.x(lag + spray), place.y(pitch + spread)),
        pos2(place.x(lag), place.y(pitch - spread)),
    );
    let shown = far.expand2(vec2(1.0, 3.0));
    let line = Stroke::new(1.0, desk.accent.gamma_multiply(0.7));
    let corner = CornerRadius::same(3);
    q.rect(
        shown,
        corner,
        desk.accent.gamma_multiply(0.08),
        line,
        StrokeKind::Outside,
    );

    let here = pos2(place.x(lag), place.y(pitch));
    let id = desk.id(p::POSITION).with("ring");
    let (resp, to) = desk.handle(ui, q, "position and pitch", here, id);
    let mut held = resp.dragged();
    if let Some(to) = to {
        let want = place.lag(to.x).max(0.002);
        let to_pitch = snap(place.pitch(to.y)).clamp(-24.0, 24.0);
        let where_to = match desk.is_on(p::SYNC) {
            true => {
                let off = |k: usize| (seconds(k as f32) / want).ln().abs();
                let near = (0..LENGTHS.len()).min_by(|a, b| off(*a).total_cmp(&off(*b)));
                (p::BEHIND, near.unwrap_or(0) as f32)
            }
            false => (p::POSITION, want.min(desk.info(p::POSITION).max)),
        };
        desk.drag(ui, &resp, id, &[where_to, (p::PITCH, to_pitch)]);
        let v = desk_words(&where_to, to_pitch);
        note(q, place, here, &v);
    }
    resp.on_hover_text("Drag along for how far back, up and down for the pitch");

    let there = pos2(place.x(lag + spray), place.y(pitch + spread));
    let id = desk.id(p::SPRAY).with("ring");
    let (resp, to) = desk.handle(ui, q, "spray and spread", apart(here, there), id);
    held |= resp.dragged();
    if let Some(to) = to {
        let to = to - (apart(here, there) - there);
        let spray = (place.lag(to.x) - lag).clamp(0.0, desk.info(p::SPRAY).max);
        let spread = snap(place.pitch(to.y) - pitch).clamp(0.0, 24.0);
        desk.drag(ui, &resp, id, &[(p::SPRAY, spray), (p::SPREAD, spread)]);
        let text = format!("{:.0} ms, ±{spread:.1}", spray * 1_000.0);
        note(q, place, there, &text);
    }
    resp.on_hover_text("Drag away for grains from further apart, up for pitches further apart");
    held
}

/// The second ring, never on top of the first.
fn apart(here: Pos2, there: Pos2) -> Pos2 {
    match (here - there).length() < 16.0 {
        true => here + vec2(-16.0, -10.0),
        false => there,
    }
}

/// Whole semitones are easy to come to.
fn snap(pitch: f32) -> f32 {
    match (pitch - pitch.round()).abs() < 0.3 {
        true => pitch.round(),
        false => pitch,
    }
}

fn desk_words(at: &(u32, f32), pitch: f32) -> String {
    let when = match at.0 {
        p::BEHIND => LENGTHS[(at.1 as usize).min(LENGTHS.len() - 1)].0.into(),
        _ => format!("{:.0} ms", at.1 * 1_000.0),
    };
    format!("{when}, {pitch:+.1}")
}

/// What a ring that is held says, beside it.
fn note(q: &Painter, place: &Place, at: Pos2, text: &str) {
    let font = FontId::proportional(11.0);
    let galley = q.layout_no_wrap(text.into(), font, theme::text());
    let mut from = at + vec2(12.0, -20.0);
    from.x = from.x.min(place.rect.max.x - galley.size().x - 6.0);
    from.y = from.y.max(place.rect.min.y + 4.0);
    let back = Rect::from_min_size(from, galley.size()).expand(3.0);
    q.rect_filled(back, 3.0, super::super::well().gamma_multiply(0.85));
    q.galley(from, galley, theme::text());
}
