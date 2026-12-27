//! **One slot**: the loop in it, drawn once round from left to right, and what
//! it is doing.
//!
//! Its layers are drawn one over the other, the oldest at the top, so that what
//! was just added can be seen to be there; past [`BANDS`] of them the oldest
//! share the first. What is being recorded is drawn as it comes in, from what
//! the session has of it so far. What waits for a line says so by counting down
//! to it, in figures that can be read from where a guitarist stands.

use std::sync::Arc;

use egui::{pos2, vec2, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Response, Shape};
use egui::{Stroke, StrokeKind, Ui};

use applause_edit::ops::notes::pitch_name;
use applause_model::ids::LoopId;
use applause_model::looper::{Layer, Loop, LoopCommand, Material};
use applause_model::track::{Track, TrackKind};
use applause_session::{DeckNext, DeckState, LoopAsk, LoopNow, LoopTake, Tweak};
use applause_time::MusicalTime;

use super::{carry, length, Live};
use crate::intent::Intent;
use crate::theme;

/// How many layers are drawn each on its own.
pub const BANDS: usize = 4;
/// Where the writing ends and the picture begins.
const TITLE_H: f32 = 19.0;

/// How far apart the points of a waveform are.
const COLUMN: f32 = 1.5;

/// The colour of something in this state.
pub fn tint(state: DeckState, muted: bool) -> Color32 {
    match state {
        DeckState::Idle => theme::text_dim(),
        DeckState::Waiting | DeckState::Recording => theme::arm_on(),
        DeckState::Dubbing => theme::selected(),
        DeckState::Playing if muted => theme::text_dim(),
        DeckState::Playing => theme::meter(),
    }
}

/// The shape of a state: a square, a disc (a ring while it waits), a triangle,
/// and a ring with a cross in it.
pub fn sign(p: &Painter, c: Pos2, r: f32, state: DeckState, color: Color32) {
    let line = Stroke::new((r * 0.3).max(1.2), color);
    match state {
        DeckState::Idle => {
            p.rect_filled(Rect::from_center_size(c, vec2(r, r) * 1.6), 1.0, color);
        }
        DeckState::Waiting => {
            p.circle_stroke(c, r * 0.85, line);
        }
        DeckState::Recording => {
            p.circle_filled(c, r, color);
        }
        DeckState::Playing => {
            let points = vec![
                c + vec2(-r * 0.75, -r),
                c + vec2(r, 0.0),
                c + vec2(-r * 0.75, r),
            ];
            p.add(Shape::convex_polygon(points, color, Stroke::NONE));
        }
        DeckState::Dubbing => {
            p.circle_stroke(c, r, line);
            p.line_segment([c - vec2(r * 0.5, 0.0), c + vec2(r * 0.5, 0.0)], line);
            p.line_segment([c - vec2(0.0, r * 0.5), c + vec2(0.0, r * 0.5)], line);
        }
    }
}

/// What a picture that is kept was drawn from. The layers are the song's, so
/// they are as they were while [`Live::song`] is.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    song: (u64, u64, u64),
    rect: Rect,
    lap: f64,
    unit: f64,
    bands: usize,
    lit: (bool, bool),
    theme: theme::Theme,
}

/// The picture of a slot, divided into `n`.
struct Bands {
    r: Rect,
    n: usize,
}

impl Bands {
    fn at(&self, band: usize) -> Rect {
        let each = self.r.height() / self.n as f32;
        let top = pos2(self.r.min.x, self.r.min.y + each * band as f32);
        Rect::from_min_size(top, vec2(self.r.width(), each)).shrink2(vec2(0.0, 1.0))
    }
}

/// What a slot is about to do.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Soon {
    /// What it will be doing then.
    then: DeckState,
    /// In how many beats.
    due: f64,
    says: &'static str,
}

/// A slot, as it is now.
pub struct Cell<'a> {
    live: &'a Live<'a>,
    track: &'a Track,
    slot: usize,
    item: Option<&'a Loop>,
    state: DeckState,
    soon: Option<Soon>,
    /// How far round it is, and how long a lap is, in beats.
    beat: f64,
    len: f64,
    muted: bool,
    take: Option<&'a LoopTake<'a>>,
}

impl<'a> Cell<'a> {
    pub fn of(live: &'a Live<'a>, track: &'a Track, slot: usize, now: LoopNow) -> Self {
        let here = now.slot == Some(slot) && now.state != DeckState::Idle;
        let next = now.next_slot == Some(slot);
        let soon = |then, says| {
            Some(Soon {
                then,
                due: now.due,
                says,
            })
        };
        let soon = match now.next {
            DeckNext::Launch if next => soon(DeckState::Playing, "Plays in"),
            DeckNext::Begin if next => soon(DeckState::Recording, "Records in"),
            DeckNext::Stop if here => soon(DeckState::Idle, "Stops in"),
            DeckNext::Close if here => soon(DeckState::Playing, "Closes in"),
            // Another of the track's is taking its place.
            DeckNext::Launch if here => soon(DeckState::Idle, "Stops in"),
            _ => None,
        };
        Self {
            live,
            track,
            slot,
            item: track.loop_in(slot),
            state: if here { now.state } else { DeckState::Idle },
            soon,
            beat: if here { now.beat } else { 0.0 },
            len: if here { now.len } else { 0.0 },
            muted: here && now.muted,
            take: live.takes.get(&track.id).filter(|t| t.slot == slot),
        }
    }

    fn empty(&self) -> bool {
        self.item.is_none() && self.take.is_none() && self.state == DeckState::Idle
    }

    fn beats(&self, beats: f64) -> u32 {
        (beats / self.live.clock.unit.max(0.01)).ceil().max(0.0) as u32
    }

    /// It in words, for whoever cannot see it.
    pub fn says(&self) -> String {
        let state = match self.state {
            DeckState::Idle if self.item.is_none() => "empty",
            DeckState::Idle => "stopped",
            DeckState::Waiting => "about to record",
            DeckState::Recording => "recording",
            DeckState::Playing if self.muted => "playing, muted",
            DeckState::Playing => "playing",
            DeckState::Dubbing => "overdubbing",
        };
        match (self.item, &self.soon) {
            (_, Some(s)) => {
                let says = s.says.to_lowercase();
                format!("{state}, {says} {} beats", self.beats(s.due))
            }
            (Some(l), None) => format!("{}, {state}", l.label()),
            (None, None) => state.into(),
        }
    }

    /// `cursor` is whether the keyboard's verbs mean this one, and whether the
    /// keyboard is the looper's now.
    pub fn draw(&self, ui: &Ui, r: Rect, resp: &Response, cursor: Option<bool>) {
        let p = ui.painter_at(r);
        let on = self.state != DeckState::Idle;
        let color = tint(self.state, self.muted);
        let base = if on { theme::row_focus() } else { theme::row() };
        p.rect_filled(r, 4.0, if self.empty() { theme::void() } else { base });
        if on {
            p.rect_filled(r, 4.0, color.gamma_multiply(0.14));
        }
        if resp.hovered() {
            p.rect_filled(r, 4.0, theme::text().gamma_multiply(0.05));
        }
        match self.empty() && self.soon.is_none() {
            true => self.draw_empty(&p, r, resp.hovered()),
            false => {
                let pic = Rect::from_min_max(r.min + vec2(5.0, TITLE_H), r.max - vec2(5.0, 5.0));
                self.picture(&p, pic);
                self.title(&p, r);
                self.countdown(&p, pic);
            }
        }
        let edge = match on {
            true => Stroke::new(2.0, color),
            false if self.empty() => Stroke::NONE,
            false => Stroke::new(1.0, theme::grid_bar()),
        };
        p.rect_stroke(r, 4.0, edge, StrokeKind::Inside);
        if let Some(focused) = cursor {
            let color = match focused {
                true => theme::text(),
                false => theme::text().gamma_multiply(0.4),
            };
            let inner = r.shrink(if on { 3.0 } else { 1.0 });
            p.rect_stroke(inner, 3.0, Stroke::new(1.5, color), StrokeKind::Inside);
        }
    }

    fn draw_empty(&self, p: &Painter, r: Rect, hovered: bool) {
        let color = match hovered {
            true => theme::arm_on(),
            false => theme::text_dim().gamma_multiply(0.45),
        };
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        let dashes = corners.map(|c| c + (r.center() - c).normalized() * 1.5);
        p.extend(Shape::dashed_line(
            &dashes,
            Stroke::new(1.0, color),
            4.0,
            4.0,
        ));
        let state = match hovered {
            true => DeckState::Recording,
            false => DeckState::Waiting,
        };
        sign(p, r.center(), 7.0, state, color);
    }

    fn title(&self, p: &Painter, r: Rect) {
        let color = tint(self.state, self.muted);
        sign(p, r.min + vec2(12.0, 11.0), 5.0, self.state, color);
        let font = FontId::proportional(11.5);
        let long = match self.item {
            Some(l) => length(l.len.beats(), self.live.bar()),
            None if self.len > 0.0 => length(self.len, self.live.bar()),
            // Nobody knows yet: the bar it is in.
            None if self.state == DeckState::Recording => {
                format!("bar {}", (self.beat / self.live.bar()) as u32 + 1)
            }
            None => String::new(),
        };
        let dim = theme::text_dim();
        let at = r.right_top() + vec2(-7.0, 11.0);
        let right = p.text(at, Align2::RIGHT_CENTER, long, font.clone(), dim);
        let name = match self.item {
            Some(l) => l.label(),
            None => format!("Loop {}", self.slot + 1),
        };
        let left = r.min.x + 22.0;
        // A letter of it is six points wide, about.
        let room = ((right.min.x - left - 8.0) / 6.2).max(0.0) as usize;
        let name = theme::elide(&name, room.max(3));
        let at = pos2(left, r.min.y + 11.0);
        p.text(at, Align2::LEFT_CENTER, name, font, theme::text());
    }

    /// How long a lap is drawn, in beats: the loop's, or as many bars as what is
    /// being recorded has needed so far.
    fn lap(&self) -> f64 {
        if let Some(l) = self.item {
            return l.len.beats();
        }
        if self.len > 0.0 {
            return self.len;
        }
        let bars = (self.beat / self.live.bar()).ceil().max(1.0) as u64;
        bars.next_power_of_two() as f64 * self.live.bar()
    }

    /// The layers that are drawn, and which band each is in.
    fn bands(&self) -> (Vec<(&'a Layer, usize)>, usize) {
        let layers = self.item.map_or(&[][..], |l| l.kept());
        let new = usize::from(self.take.is_some());
        let all = (layers.len() + new).max(1);
        let bands = all.min(BANDS);
        let band = |i: usize| (i + bands).saturating_sub(all);
        let each = layers.iter().enumerate().map(|(i, l)| (l, band(i)));
        (each.collect(), bands)
    }

    /// Which layer is drawn at `y` of a slot drawn at `r`.
    pub fn layer_at(&self, r: Rect, y: f32) -> Option<usize> {
        let (layers, bands) = self.bands();
        let into = (y - r.min.y - TITLE_H) / (r.height() - TITLE_H - 5.0) * bands as f32;
        let band = (into.max(0.0) as usize).min(bands - 1);
        layers.iter().rposition(|(_, b)| *b == band)
    }

    fn picture(&self, p: &Painter, r: Rect) {
        let lap = self.lap();
        let (layers, bands) = self.bands();
        let all = Bands { r, n: bands };
        // What does not move is the same from one frame to the next.
        let key = Drawn {
            song: self.live.song,
            rect: r,
            lap,
            unit: self.live.clock.unit,
            bands,
            lit: (self.state != DeckState::Idle, self.muted),
            theme: theme::current(),
        };
        let at = egui::Id::new(("looper-picture", self.track.id.get(), self.slot));
        let kept: Option<(Drawn, Arc<Mesh>)> = p.ctx().data(|d| d.get_temp(at));
        let mesh = match kept.filter(|k| k.0 == key) {
            Some((_, mesh)) => mesh,
            None => {
                let mesh = Arc::new(self.still(&all, &layers, lap));
                let keep = (key, mesh.clone());
                p.ctx().data_mut(|d| d.insert_temp(at, keep));
                mesh
            }
        };
        p.add(Shape::Mesh(mesh));
        if let Some(take) = self.take {
            let color = tint(self.state, false);
            let mut mesh = Mesh::default();
            let reach = reach(&layers);
            self.taking(&mut mesh, all.at(bands - 1), take, lap, reach, color);
            p.add(Shape::mesh(mesh));
        }

        if self.state != DeckState::Idle && self.state != DeckState::Waiting {
            let at = r.min.x + (self.beat.rem_euclid(lap) / lap) as f32 * r.width();
            let heard = Rect::from_min_max(r.min, pos2(at, r.max.y));
            let color = tint(self.state, self.muted);
            p.rect_filled(heard, 2.0, color.gamma_multiply(0.10));
            let line = Stroke::new(2.0, theme::playhead());
            p.line_segment([pos2(at, r.min.y - 2.0), pos2(at, r.max.y + 2.0)], line);
        }
    }

    /// The colour its layers are drawn in: the track's, whichever way of it
    /// stands out from the ground of the theme.
    fn ink(&self) -> Color32 {
        let pale = theme::wave_for(self.track.colour);
        let audio = self.track.kind == TrackKind::Audio;
        let deep = theme::clip_body(self.track.colour, audio, false);
        let far = |c: Color32| (c.intensity() - theme::void().intensity()).abs();
        match far(pale) >= far(deep) {
            true => pale,
            false => deep,
        }
    }

    /// The grid, and the layers over it.
    fn still(&self, all: &Bands, layers: &[(&Layer, usize)], lap: f64) -> Mesh {
        let r = all.r;
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(r, theme::void().gamma_multiply(0.8));
        let mut lines = |every: f64, color: Color32| {
            let n = (lap / every - 0.01).floor().max(0.0) as usize;
            if r.width() / (n as f32 + 1.0) < 5.0 {
                return;
            }
            for i in 1..=n {
                let x = r.min.x + (i as f64 * every / lap) as f32 * r.width();
                let line = Rect::from_min_max(pos2(x - 0.5, r.min.y), pos2(x + 0.5, r.max.y));
                mesh.add_colored_rect(line, color);
            }
        };
        lines(self.live.clock.unit.max(0.25), theme::grid());
        lines(self.live.bar(), theme::grid_bar());

        let heard = self.item.map(|l| l.heard()).unwrap_or_default();
        let wave = self.ink();
        let reach = reach(layers);
        for (i, (layer, band)) in layers.iter().enumerate() {
            let gain = heard.iter().find(|h| h.0 == i).map(|h| h.1);
            let color = match gain {
                // Its own level shows in its height; one that is silenced is
                // there, and grey.
                Some(_) if !self.muted => wave,
                _ => theme::clip_muted(),
            };
            let color = match self.state {
                DeckState::Idle => color.gamma_multiply(0.75),
                _ => color,
            };
            let r = all.at(*band);
            match &layer.material {
                Material::Audio { .. } => {
                    self.wave(&mut mesh, r, layer, gain.unwrap_or(1.0), color)
                }
                Material::Notes(_) => {
                    let notes = layer.notes();
                    let notes = notes
                        .iter()
                        .map(|n| (n.start.beats(), n.len.beats(), n.pitch));
                    let round = layer.len.beats();
                    roll(&mut mesh, r, notes, (lap, round), reach, color);
                }
            }
        }
        mesh
    }

    /// A layer of audio, as often as it goes into the loop.
    fn wave(&self, mesh: &mut Mesh, r: Rect, layer: &Layer, gain: f32, color: Color32) {
        let Material::Audio {
            source,
            offset_samples,
            bpm,
        } = &layer.material
        else {
            return;
        };
        let Some(peaks) = self.live.waves.of(source) else {
            return;
        };
        let offset = self.live.doc.offset_at(self.live.rate as u32, *offset_samples as i64);
        let offset = offset.max(0) as u64;
        let lap = self.lap();
        let round = layer.len.beats().max(0.01);
        // Samples to a beat of the layer as it is now.
        let per_beat = layer.speed * 60.0 / bpm * f64::from(self.live.rate);
        let columns = (r.width() / COLUMN).floor().max(1.0) as usize;
        let step = lap / columns as f64;
        let at = |beat: f64| {
            let beat = match layer.reversed {
                true => round - beat,
                false => beat,
            };
            offset + (beat.max(0.0) * per_beat) as u64
        };
        let tall = r.height() * 0.5;
        let y = |v: f32| r.center().y - (v * gain * 1.2).clamp(-1.0, 1.0) * tall;
        let edges = (0..columns).map(|i| {
            let beat = (i as f64 * step) % round;
            let (a, b) = (at(beat), at((beat + step).min(round)));
            let (lo, hi) = peaks.span(a.min(b), a.max(b).max(a.min(b) + 1));
            (y(hi.max(0.0)) - 0.5, y(lo.min(0.0)) + 0.5)
        });
        ribbon(mesh, r.min.x, edges, color);
    }

    /// What is being recorded, as far as it has got.
    fn taking(
        &self,
        mesh: &mut Mesh,
        r: Rect,
        take: &LoopTake<'_>,
        lap: f64,
        reach: (u8, u8),
        color: Color32,
    ) {
        if self.track.kind != TrackKind::Audio {
            let pitches = take.notes.iter().map(|n| n.2);
            let reach = pitches.fold(reach, |(lo, hi), p| (lo.min(p), hi.max(p)));
            roll(
                mesh,
                r,
                take.notes.iter().copied(),
                (lap, lap),
                reach,
                color,
            );
            return;
        }
        let columns = (r.width() / COLUMN).floor().max(1.0) as usize;
        let per = lap / columns as f64 / take.step.max(1e-9);
        let edges = (0..columns).map_while(|i| {
            let from = (i as f64 * per) as usize;
            let to = ((i + 1) as f64 * per).ceil() as usize;
            let some = take.peaks.get(from..to.min(take.peaks.len()))?;
            let loud = some.iter().copied().fold(0.0, f32::max);
            let tall = (loud * 1.2).min(1.0) * r.height() * 0.5 + 0.5;
            Some((r.center().y - tall, r.center().y + tall))
        });
        ribbon(mesh, r.min.x, edges, color);
    }

    /// How long until what comes next, as large as there is room for.
    fn countdown(&self, p: &Painter, r: Rect) {
        let Some(soon) = self.soon else { return };
        let color = tint(soon.then, false);
        let size = (r.height() * 0.85).clamp(22.0, 44.0);
        let text = format!("{}", self.beats(soon.due).max(1));
        let font = FontId::proportional(size);
        let galley = p.layout_no_wrap(text, font, color);
        let box_ = vec2(
            galley.size().x.max(size * 0.6) + size * 0.75 + 12.0,
            r.height(),
        );
        let back = Rect::from_center_size(r.center(), box_);
        p.rect_filled(back, 4.0, theme::void().gamma_multiply(0.85));
        let at = pos2(back.min.x + 8.0 + size * 0.25, back.center().y);
        sign(p, at, size * 0.25, soon.then, color);
        let at = pos2(at.x + size * 0.45, back.center().y - galley.size().y * 0.5);
        p.galley(at, galley, color);
    }
}

/// What lies between two edges, given every [`COLUMN`] from `x` on.
fn ribbon(mesh: &mut Mesh, x: f32, edges: impl Iterator<Item = (f32, f32)>, color: Color32) {
    for (i, (top, bottom)) in edges.enumerate() {
        let (x, n) = (x + i as f32 * COLUMN, mesh.vertices.len() as u32);
        mesh.colored_vertex(pos2(x, top), color);
        mesh.colored_vertex(pos2(x, bottom), color);
        if i > 0 {
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
}

/// The lowest and the highest note of a loop.
fn reach(layers: &[(&Layer, usize)]) -> (u8, u8) {
    let mut out = (127, 0);
    for (layer, _) in layers {
        if let Material::Notes(notes) = &layer.material {
            for n in notes {
                out = (out.0.min(n.pitch), out.1.max(n.pitch));
            }
        }
    }
    out
}

/// Notes, each a beat, a length and a pitch, in a lap of `lap` beats that they
/// go round every `round` of.
fn roll(
    mesh: &mut Mesh,
    r: Rect,
    notes: impl Iterator<Item = (f64, f64, u8)>,
    (lap, round): (f64, f64),
    (lo, hi): (u8, u8),
    color: Color32,
) {
    let rows = f32::from(hi.saturating_sub(lo)).max(11.0) + 1.0;
    let row = r.height() / rows;
    let thick = row.clamp(2.0, 6.0);
    let x = |beat: f64| r.min.x + (beat / lap) as f32 * r.width();
    for (start, len, pitch) in notes {
        let y = r.max.y - (f32::from(pitch.saturating_sub(lo)) + 0.5) * row;
        let y = y.clamp(
            r.min.y + thick * 0.5,
            (r.max.y - thick * 0.5).max(r.min.y + thick * 0.5),
        );
        let mut draw = |from: f64, to: f64| {
            let right = x(to.min(lap)) - 0.5;
            let note = Rect::from_min_max(
                pos2(x(from), y - thick * 0.5),
                pos2(right.max(x(from) + 1.5), y + thick * 0.5),
            );
            mesh.add_colored_rect(note, color);
        };
        let mut from = start;
        while from < lap - 1e-6 {
            draw(from, from + len.min(round));
            // One held over the seam is heard at the top of the next lap.
            let over = from + len.min(round) - lap;
            if over > 0.0 {
                draw(0.0, over);
            }
            from += round.max(0.05);
        }
    }
}

/// What can be done to a slot.
pub fn menu(live: &Live, ui: &mut Ui, t: &Track, slot: usize, now: LoopNow, out: &mut Vec<Intent>) {
    let track = t.id;
    let item = t.loop_in(slot);
    let here = now.slot == Some(slot) && now.state != DeckState::Idle;
    let mut row = |ui: &mut Ui, on: bool, label: &str, ask: LoopAsk| {
        if ui.add_enabled(on, egui::Button::new(label)).clicked() {
            out.push(ask.into());
            ui.close();
        }
    };
    let press = match (item.is_some(), here, now.state) {
        (_, true, DeckState::Recording) => "Close and Play",
        (_, true, DeckState::Dubbing) => "Stop Overdubbing",
        (_, true, DeckState::Waiting) => "Never Mind",
        (_, true, _) => "Overdub",
        (true, false, _) => "Play",
        (false, false, _) => "Record",
    };
    row(ui, true, press, LoopAsk::Press { track, slot });
    let launch = LoopAsk::Launch { track, slot };
    row(ui, item.is_some(), "Play from the Top", launch);
    row(ui, here, "Stop", LoopAsk::Stop(Some(track)));
    row(ui, here, "Fade Out", LoopAsk::Fade(Some(track)));
    ui.separator();
    let tweak = |how| LoopAsk::Tweak { track, slot, how };
    let dubbing = here && now.state != DeckState::Playing;
    let back = dubbing || item.is_some_and(|l| l.kept().len() > 1);
    row(ui, back, "Take Back the Last Layer", tweak(Tweak::StepBack));
    let forward = item.is_some_and(|l| l.undone > 0);
    row(ui, forward, "Put the Layer Back", tweak(Tweak::StepForward));
    if let Some(item) = item {
        ui.separator();
        ui.horizontal(|ui| {
            for (label, how) in [
                ("Half as Long", Tweak::HalfLength),
                ("Twice as Long", Tweak::DoubleLength),
            ] {
                row(ui, true, label, tweak(how));
            }
        });
        ui.horizontal(|ui| {
            for (label, how) in [
                ("Half Speed", Tweak::HalfSpeed),
                ("Double Speed", Tweak::DoubleSpeed),
            ] {
                row(ui, true, label, tweak(how));
            }
        });
        row(ui, true, "Backwards", tweak(Tweak::Reverse));
        ui.separator();
        ui.horizontal(|ui| {
            super::boxed(ui);
            ui.label("To the timeline");
            let at = live.playhead;
            for laps in [1, 2, 4, 8] {
                let put = LoopAsk::Put {
                    track,
                    slot,
                    layer: None,
                    onto: None,
                    at,
                    laps,
                };
                row(ui, true, &format!("x{laps}"), put);
            }
        })
        .response
        .on_hover_text(
            "So many laps of it, as a clip on this track, from the playhead. Or drag it there.",
        );
        name(ui, t, item, out);
        level(ui, t, item, out);
        layers(live, ui, t, item, out);
        ui.separator();
        let clear = LoopAsk::Tweak {
            track,
            slot,
            how: Tweak::Clear,
        };
        if ui.button("Clear").clicked() {
            out.push(clear.into());
            ui.close();
        }
    }
}

/// A level in a menu: one step to take back, however long it is dragged.
fn db(ui: &mut Ui, value: f32, what: &str) -> (Option<f32>, bool) {
    let mut to = value;
    let field = egui::DragValue::new(&mut to)
        .range(-60.0..=24.0)
        .speed(0.1)
        .max_decimals(1)
        .suffix(" dB");
    let resp = ui.add(field).on_hover_text(what);
    (
        resp.changed().then_some(to),
        !resp.dragged() || resp.drag_started(),
    )
}

fn send(out: &mut Vec<Intent>, cmd: LoopCommand, first: bool) {
    let cmds = vec![cmd.into()];
    out.push(match first {
        true => Intent::Command(cmds),
        false => Intent::Amend(cmds),
    });
}

/// What it is called. All that is typed in one go is one step to take back.
fn name(ui: &mut Ui, t: &Track, item: &Loop, out: &mut Vec<Intent>) {
    ui.horizontal(|ui| {
        ui.label("Name");
        let mut text = item.name.clone().unwrap_or_default();
        let plain = format!("Loop {}", item.slot + 1);
        let field = egui::TextEdit::singleline(&mut text).hint_text(plain);
        let resp = ui.add(field.desired_width(130.0));
        let begun = resp.id.with("begun");
        if resp.gained_focus() {
            ui.data_mut(|d| d.remove::<bool>(begun));
        }
        if resp.changed() {
            let first = ui.data(|d| d.get_temp::<bool>(begun)).is_none();
            ui.data_mut(|d| d.insert_temp(begun, true));
            let mut item = Box::new(item.clone());
            item.name = Some(text).filter(|t| !t.is_empty());
            send(out, LoopCommand::Put { track: t.id, item }, first);
        }
    });
}

fn level(ui: &mut Ui, t: &Track, item: &Loop, out: &mut Vec<Intent>) {
    ui.horizontal(|ui| {
        super::boxed(ui);
        ui.label("Level");
        let (to, first) = db(
            ui,
            item.gain_db,
            "How loud this loop is, before the track's effects",
        );
        if let Some(db) = to {
            let (track, id): (_, LoopId) = (t.id, item.id);
            send(out, LoopCommand::SetGain { track, id, db }, first);
        }
    });
}

/// A row for each layer: what it is, whether it is heard, how loud, and a way
/// to have it by itself on the timeline.
fn layers(live: &Live, ui: &mut Ui, t: &Track, item: &Loop, out: &mut Vec<Intent>) {
    let kept = item.kept().len();
    if kept < 2 {
        return;
    }
    ui.separator();
    ui.label(egui::RichText::new("Layers").color(theme::text_dim()));
    egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
        for i in 0..kept {
            ui.horizontal(|ui| {
                let layer = &item.layers[i];
                let mut change = |first: bool, f: &dyn Fn(&mut Layer)| {
                    let mut item = Box::new(item.clone());
                    f(&mut item.layers[i]);
                    send(out, LoopCommand::Put { track: t.id, item }, first);
                };
                let mut on = !layer.muted;
                let what = match &layer.material {
                    Material::Audio { .. } => format!("{}", i + 1),
                    Material::Notes(n) => match (n.len(), n.first()) {
                        (1, Some(one)) => format!("{}: {}", i + 1, pitch_name(one.pitch)),
                        (n, _) => format!("{}: {n} notes", i + 1),
                    },
                };
                if ui.checkbox(&mut on, what).on_hover_text("Whether this layer is heard").changed() {
                    change(true, &|l| l.muted = !on);
                }
                let (to, first) = db(ui, layer.gain_db, "How loud this layer is");
                if let Some(db) = to {
                    change(first, &|l| l.gain_db = db);
                }
                let tip = "Put this layer by itself on the timeline, at the playhead. Or drag it there with Alt held.";
                if ui.small_button("To the timeline").on_hover_text(tip).clicked() {
                    let put = LoopAsk::Put {
                        track: t.id,
                        slot: item.slot,
                        layer: Some(i),
                        onto: None,
                        at: live.playhead,
                        laps: 1,
                    };
                    out.push(put.into());
                    ui.close();
                }
            });
        }
    });
}

/// What is picked up by a drag that began at `at` on a slot drawn at `r`.
pub fn lift(cell: &Cell, r: Rect, at: Pos2, alone: bool) -> Option<carry::Carried> {
    let item = cell.item?;
    let layer = alone.then(|| cell.layer_at(r, at.y)).flatten();
    let name = match layer {
        Some(i) => format!("{}, layer {}", item.label(), i + 1),
        None => item.label(),
    };
    Some(carry::Carried {
        track: cell.track.id,
        slot: cell.slot,
        layer,
        audio: cell.track.kind == TrackKind::Audio,
        len: match layer {
            Some(i) => item.layers[i].len,
            None => item.len,
        }
        .max(MusicalTime(1)),
        name,
    })
}
