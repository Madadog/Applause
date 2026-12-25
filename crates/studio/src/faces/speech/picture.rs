//! **What is said, drawn**: the resonances of the mouth as ribbons, brighter
//! where the voice is louder, and what hisses as a paler one; under them the
//! melody, and under that the names of the sounds.
//!
//! A phrase is worked out from its text ([`glimpse`]) and kept until that
//! changes, so one that stands still costs nothing to draw. A song cannot be
//! known from the window, so what the synth says it is doing goes by instead.

use std::sync::Arc;

use applause_session::speech::glimpse::{glimpse, Moment};
use applause_session::speech::script::Script;
use applause_session::speech::{say, told, Line, Phoneme};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Shape, Stroke, Ui, Vec2};

use super::{accent, State};
use crate::faces::desk::Desk;
use crate::faces::plot;
use crate::faces::signal::Live;
use crate::theme;

/// How many moments there are from one side to the other.
pub const ACROSS: usize = 320;
/// What it goes from and to, in hertz.
const SPAN: (f32, f32) = (200.0, 8000.0);

/// The picture as it was last worked out, and of what.
#[derive(Default)]
pub struct Drawn {
    of: Option<(String, Rect, theme::Theme)>,
    line: Line,
    moments: Vec<Moment>,
    mesh: Arc<Mesh>,
    /// Where each sound that there is room for has its name.
    names: Vec<(f32, &'static str)>,
}

struct Places {
    sound: Rect,
    tune: Rect,
    names: f32,
}

impl Places {
    fn of(rect: Rect) -> Places {
        let inner = rect.shrink2(vec2(8.0, 5.0));
        let names = inner.max.y - 5.0;
        let part =
            |from: f32, to: f32| Rect::from_min_max(pos2(inner.min.x, from), pos2(inner.max.x, to));
        Places {
            sound: part(inner.min.y, names - 30.0),
            tune: part(names - 26.0, names - 9.0),
            names,
        }
    }

    fn x(&self, k: f32) -> f32 {
        self.sound.min.x + k / ACROSS as f32 * self.sound.width()
    }

    fn y(&self, hz: f32) -> f32 {
        let up = (hz.max(1.0) / SPAN.0).ln() / (SPAN.1 / SPAN.0).ln();
        self.sound.max.y - up.clamp(0.0, 1.0) * self.sound.height()
    }
}

/// Draw it, and say how the mouth is at the moment worth looking at: the one
/// that is heard, or the one under the pointer.
pub fn show(
    b: &Desk<'_, '_>,
    ui: &mut Ui,
    size: Vec2,
    script: &Script,
    live: &Live,
    state: &mut State,
    sings: bool,
) -> Moment {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let resp = ui.interact(rect, b.id_of("picture"), Sense::hover());
    plot::sink(ui.painter(), rect);
    let at = Places::of(rect);
    let last = live.told.last();
    let sounding = last.filter(|t| t[told::VOICES] >= 1.0);

    for hz in [500.0, 1000.0, 2000.0, 4000.0] {
        let y = at.y(hz);
        let line = [pos2(at.sound.min.x, y), pos2(at.sound.max.x, y)];
        ui.painter().line_segment(line, plot::rule());
    }
    let mut now = sounding.map(told::mouth);
    let goes_by = sings && live.told.back(ACROSS).any(|t| t[told::VOICES] >= 1.0);
    if goes_by {
        passing(ui, &at, live, &mut state.drawn);
        resp.widget_info(|| named("What is sung"));
    } else {
        let mut line = None;
        if let (Some(t), false) = (last, sings) {
            if let Some((k, place)) = super::saying(t, script) {
                state.shown = k;
                line = Some(place);
            }
        }
        state.shown = state.shown.min(script.phrases.len().saturating_sub(1));
        let text = match sings {
            true => script.words.as_str(),
            false => (script.phrases.get(state.shown)).map_or("", |p| p.text.as_str()),
        };
        let drawn = &mut state.drawn;
        still(drawn, text, rect, &at);
        ui.painter().add(Shape::mesh(drawn.mesh.clone()));
        tune(ui, &at, &drawn.moments);
        for (x, name) in &drawn.names {
            write(ui, *x, at.names, name);
        }
        if let Some(place) = line {
            let x = at.x(ACROSS as f32 * through(&drawn.line, place));
            let pen = Stroke::new(1.0, theme::text());
            let line = [pos2(x, rect.min.y + 1.0), pos2(x, rect.max.y - 1.0)];
            ui.painter().line_segment(line, pen);
        } else if let Some(p) = resp.hover_pos().filter(|_| now.is_none()) {
            let k = (p.x - at.sound.min.x) / at.sound.width() * ACROSS as f32;
            let k = (k.max(0.0) as usize).min(ACROSS - 1);
            now = drawn.moments.get(k).copied();
            let pen = Stroke::new(1.0, theme::text_dim());
            let line = [pos2(p.x, at.sound.min.y), pos2(p.x, at.tune.max.y)];
            ui.painter().line_segment(line, pen);
        }
        resp.widget_info(|| named(&format!("How it sounds: {}", drawn.line.spelled())));
    }
    plot::rim(ui.painter(), rect);
    now.unwrap_or_else(Moment::rest)
}

fn named(what: &str) -> egui::WidgetInfo {
    egui::WidgetInfo::labeled(egui::WidgetType::Image, true, what)
}

/// How far through a line the middle of its fourth sound is, for 3.5.
fn through(line: &Line, place: f32) -> f32 {
    let at = (place.max(0.0) as usize).min(line.phones.len().saturating_sub(1));
    let before: f32 = line.phones[..at].iter().map(|p| p.long).sum();
    let here = line.phones.get(at).map_or(0.0, |p| p.long);
    ((before + (place - at as f32).clamp(0.0, 1.0) * here) / line.seconds().max(1e-3)).min(1.0)
}

/// Work a phrase out, if it is another than the last.
fn still(drawn: &mut Drawn, text: &str, rect: Rect, at: &Places) {
    let theme = theme::current();
    let same = |(t, r, th): &(String, Rect, theme::Theme)| t == text && *r == rect && *th == theme;
    if drawn.of.as_ref().is_some_and(same) {
        return;
    }
    if drawn.of.as_ref().is_none_or(|(t, ..)| t != text) {
        drawn.line = say(text);
        drawn.moments = glimpse(&drawn.line, ACROSS);
    }
    drawn.of = Some((text.to_string(), rect, theme));
    let mut mesh = Mesh::default();
    for (k, m) in drawn.moments.iter().enumerate() {
        column(&mut mesh, at, k, m, k + 1 < drawn.moments.len());
    }
    drawn.mesh = Arc::new(mesh);
    let total = drawn.line.seconds().max(1e-3);
    let mut t = 0.0;
    let mut free = f32::MIN;
    drawn.names.clear();
    for p in &drawn.line.phones {
        let x = at.x((t + 0.5 * p.long) / total * ACROSS as f32);
        t += p.long;
        if p.what.is_pause() {
            continue;
        }
        let name = p.what.name();
        let half = 3.0 * name.len() as f32 + 1.0;
        if x - half >= free {
            drawn.names.push((x, name));
            free = x + half;
        }
    }
}

/// What has been sung lately, from the right.
fn passing(ui: &mut Ui, at: &Places, live: &Live, drawn: &mut Drawn) {
    drawn.of = None;
    let rows = live.told.back(ACROSS);
    let from = ACROSS - rows.len();
    let mesh = Arc::make_mut(&mut drawn.mesh);
    mesh.clear();
    // As high as it is sung, and seven semitones at least.
    let hz = live.told.back(ACROSS).map(|t| t[told::HZ]);
    let (low, high) = hz
        .filter(|hz| *hz > 0.0)
        .map(f32::log2)
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let spare = (0.5 * (7.0 / 12.0 - (high - low))).max(0.0);
    let (low, high) = (low - spare, high + spare);
    let mut last = -1.0;
    let mut free = f32::MIN;
    let mut pitch: Vec<egui::Pos2> = Vec::with_capacity(ACROSS);
    let painter = ui.painter();
    for (k, t) in rows.enumerate() {
        let k = k + from;
        let on = t[told::VOICES] >= 1.0 && t[told::SOUND] >= 0.0;
        let mut m = told::mouth(t);
        if !on {
            (m.voice, m.breath, m.hiss) = (0.0, 0.0, 0.0);
        }
        column(mesh, at, k, &m, k + 1 < ACROSS);
        let x = at.x(k as f32 + 0.5);
        if on && t[told::HZ] > 0.0 {
            let up = (t[told::HZ].log2() - low) / (high - low);
            let y = at.tune.max.y - up.clamp(0.0, 1.0) * at.tune.height();
            pitch.push(pos2(x, y));
        } else if !pitch.is_empty() {
            painter.add(Shape::line(std::mem::take(&mut pitch), pen()));
        }
        let sound = t[told::SOUND];
        // Nobody said which when it is played by hand.
        let name = (Phoneme::at(sound as usize)).filter(|p| *p != Phoneme::SIL);
        if let Some(name) = name.filter(|_| on && sound != last) {
            let name = name.name();
            if x >= free && x + 8.0 < at.sound.max.x {
                write(ui, x + 5.0, at.names, name);
                free = x + 7.0 * name.len() as f32 + 3.0;
            }
        }
        last = sound;
    }
    painter.add(Shape::line(pitch, pen()));
    painter.add(Shape::mesh(drawn.mesh.clone()));
}

fn pen() -> Stroke {
    Stroke::new(1.2, theme::text().gamma_multiply(0.75))
}

fn write(ui: &Ui, x: f32, y: f32, name: &str) {
    let font = FontId::proportional(9.0);
    let p = ui.painter();
    p.text(
        pos2(x, y),
        Align2::CENTER_CENTER,
        name,
        font,
        theme::text_dim(),
    );
}

/// The melody of a phrase: an octave from top to bottom, where there is a voice
/// to have one.
fn tune(ui: &Ui, at: &Places, moments: &[Moment]) {
    let mut line = Vec::new();
    let middle = at.tune.center().y;
    for (k, m) in moments.iter().enumerate() {
        if m.voice > 0.05 {
            let y = middle - (m.tune / 6.0).clamp(-1.0, 1.0) * 0.5 * at.tune.height();
            line.push(pos2(at.x(k as f32 + 0.5), y));
        } else if !line.is_empty() {
            ui.painter()
                .add(Shape::line(std::mem::take(&mut line), pen()));
        }
    }
    ui.painter().add(Shape::line(line, pen()));
}

/// One moment: three ribbons and a fourth of what hisses, each three corners
/// high and joined up with the moment after it.
fn column(mesh: &mut Mesh, at: &Places, k: usize, m: &Moment, goes_on: bool) {
    let x = at.x(k as f32 + 0.5);
    let (voiced, hissing) = (accent(), theme::text());
    let begin = mesh.vertices.len() as u32;
    let mut put = |hz: f32, high: f32, bright: f32, colour: Color32| {
        let y = at.y(hz);
        for (dy, a) in [(-high, 0.0), (0.0, bright), (high, 0.0)] {
            mesh.vertices.push(Vertex {
                pos: pos2(x, (y + dy).clamp(at.sound.min.y, at.sound.max.y)),
                uv: WHITE_UV,
                color: colour.gamma_multiply(a),
            });
        }
    };
    let voice = (m.voice + 0.35 * m.breath).min(1.0).sqrt();
    for (f, less) in m.f.iter().zip([1.0, 0.85, 0.6]) {
        put(*f, 5.5, voice * less, voiced);
    }
    let hiss = if m.hiss_hz > 0.0 { m.hiss_hz } else { m.f[2] };
    put(hiss, 17.0, 0.6 * m.hiss.min(1.0).sqrt(), hissing);
    if goes_on {
        for ribbon in 0..4 {
            for half in 0..2 {
                let a = begin + 3 * ribbon + half;
                let next = a + 12;
                mesh.indices.extend([a, a + 1, next, a + 1, next + 1, next]);
            }
        }
    }
}
