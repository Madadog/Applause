//! **The pictures**: a mix and a chain, each as a spectrum, as waves or as a
//! spectrogram. The shapes are painted by [`plot`], [`waves`] and
//! [`heat`](super::heat); what goes in them and what is said about the place
//! under the pointer is decided here.

use applause_model::document::Document;
use applause_model::routing::Route;
use applause_session::spectrum::db;
use applause_session::Point;
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Sense, Stroke, Ui};

use super::chain::Did;
use super::plot::{self, Axes};
use super::trail::{Extent, Trails};
use super::waves::{self, Across};
use super::window::{LIST_FROM, READOUT_H};
use super::{chain, colour_of, parts, Live, Part, Picture, Style, Visualiser, Window};
use crate::theme;

/// How high the strip that says who is loudest is.
const STRIP_H: f32 = 9.0;

impl Visualiser {
    /// What a destination is made of.
    pub(super) fn mix(&mut self, win: &mut Window, ui: &mut Ui, live: &Live<'_>, to: Route) {
        let parts = parts(live.doc, to);
        let room = ui.available_rect_before_wrap();
        ui.allocate_rect(room, Sense::hover());
        let listed = room.width() >= LIST_FROM;
        let list_w = match listed {
            true => (room.width() * 0.2).clamp(150.0, 210.0),
            false => 0.0,
        };
        let list = Rect::from_min_size(room.min, vec2(list_w, room.height()));
        let gap = if listed { 8.0 } else { 0.0 };
        let body = Rect::from_min_max(pos2(list.max.x + gap, room.min.y), room.max);
        let body = Rect::from_min_max(body.min, body.max - vec2(0.0, READOUT_H));
        if listed {
            self.list(ui, list, &parts, to);
        }
        if body.width() < 40.0 || body.height() < 40.0 {
            return;
        }
        let resp = ui.interact(body, ui.id().with("visualiser-mix"), Sense::click());
        let sum = self.sum_of(to);
        let said = match win.picture {
            Picture::Spectrum => self.mix_spectrum(win, ui, body, &parts, sum, &resp),
            Picture::Waves => {
                let mut lanes: Vec<Lane> = parts
                    .iter()
                    .map(|p| Lane {
                        point: p.point,
                        name: p.name.clone(),
                        colour: self.shade(p),
                    })
                    .collect();
                lanes.push(Lane {
                    point: sum,
                    name: "Sum".into(),
                    colour: theme::text_dim(),
                });
                self.waves(win, ui, body, live.doc, &lanes, &resp).0
            }
            Picture::Spectrogram => self.heat.paint(ui, body, &self.analyst, &resp),
        };
        self.readout(ui, body, live, said, sum);
    }

    /// A part's colour, greyed while another is lit.
    pub(super) fn shade(&self, p: &Part) -> Color32 {
        match self.lit.is_none_or(|lit| lit == p.point) {
            true => p.colour,
            false => p.colour.lerp_to_gamma(theme::row(), 0.78),
        }
    }

    fn mix_spectrum(
        &mut self,
        win: &Window,
        ui: &Ui,
        body: Rect,
        parts: &[Part],
        sum: Point,
        resp: &egui::Response,
    ) -> Option<String> {
        let rect = Rect::from_min_max(body.min, body.max - vec2(0.0, STRIP_H + 3.0));
        let strip = Rect::from_min_max(pos2(body.min.x, rect.max.y + 3.0), body.max);
        self.settle_top(win.tilt, &[sum]);
        let axes = Axes {
            rect,
            scale: self.analyst.scale(),
            top: self.top.unwrap_or(0.0),
            range: 84.0,
            tilt: win.tilt,
        };
        let p = ui.painter_at(body);
        axes.paint(&p);
        let seen = |x: &[f32]| match win.style {
            Style::Shares => plot::smooth(x),
            Style::Curves => x.to_vec(),
        };
        let total = self.analyst.spectrum(sum).map(seen);
        let mut read: Vec<(&Part, Vec<f32>)> = parts
            .iter()
            .filter_map(|part| Some((part, seen(self.analyst.spectrum(part.point)?))))
            .collect();
        // The lit one at the bottom, where the thickness of its band is its
        // height.
        read.sort_by_key(|(part, _)| self.lit != Some(part.point));
        if let Some(total) = &total {
            match win.style {
                Style::Shares => {
                    let bands: Vec<(Color32, &[f32])> = read
                        .iter()
                        .map(|(part, x)| (self.shade(part).gamma_multiply(0.85), x.as_slice()))
                        .collect();
                    axes.shares(&p, total, &bands);
                }
                Style::Curves => {
                    // A fill each is mud once there are more than a few.
                    let fill = match read.len() {
                        0..=4 => 0.22,
                        5..=8 => 0.12,
                        _ => 0.0,
                    };
                    for (part, x) in &read {
                        if fill > 0.0 {
                            axes.fill(&p, x, self.shade(part).gamma_multiply(fill));
                        }
                    }
                    for (part, x) in &read {
                        axes.line(&p, x, Stroke::new(1.2, self.shade(part)));
                    }
                }
            }
            if win.peaks {
                if let Some(r) = self.analyst.get(sum) {
                    let faint = theme::text_dim().gamma_multiply(0.55);
                    axes.line(&p, &seen(r.spectrum.peak()), Stroke::new(1.0, faint));
                }
            }
            axes.line(&p, total, Stroke::new(1.4, theme::text()));
            if let Some((part, x)) = read.iter().find(|(part, _)| self.lit == Some(part.point)) {
                axes.line(&p, x, Stroke::new(2.0, part.colour));
            }
            let each: Vec<&[f32]> = read.iter().map(|(_, x)| x.as_slice()).collect();
            let colours: Vec<Color32> = read.iter().map(|(part, _)| self.shade(part)).collect();
            let who = plot::loudest(total, &each);
            plot::strip(&p, &axes, strip, &who, &colours);
        }
        // Over the fills, which would hide them.
        axes.paint_names(&p);

        let at = resp.hover_pos()?;
        let c = axes.column(at.x);
        crosshair(&p, rect, at);
        let hz = axes.scale.hz(c as f32);
        let mut said = format!("{}   {:.1} dB", pitch(hz), axes.db_at(c, at.y));
        let mut here: Vec<(&Part, f32)> = read.iter().map(|(part, x)| (*part, x[c])).collect();
        here.sort_by(|a, b| b.1.total_cmp(&a.1));
        let whole: f32 = here.iter().map(|(_, x)| x).sum();
        for (part, x) in here.iter().take(3).filter(|(_, x)| *x > 1e-9) {
            said += &format!(
                "   {} {:.1} dB, {:.0}%",
                part.name,
                db(*x),
                100.0 * x / whole.max(1e-12)
            );
        }
        // The band under the pointer, or whoever is loudest there.
        if resp.clicked() {
            let under = match win.style {
                Style::Shares => total.as_ref().and_then(|total| {
                    let height = rect.max.y - axes.y(c, total[c]);
                    let mut up = rect.max.y - at.y;
                    read.iter().find_map(|(part, x)| {
                        up -= height * x[c] / whole.max(1e-12);
                        (up <= 0.0).then_some(part.point)
                    })
                }),
                Style::Curves => here.first().map(|(part, _)| part.point),
            };
            self.light(under);
        }
        Some(said)
    }

    /// Look at one part on its own; the same one again, or none, is all of
    /// them.
    pub fn light(&mut self, p: Option<Point>) {
        self.lit = p.filter(|p| self.lit != Some(*p));
        self.heat.clear();
    }

    /// One track's chain, and what one stage of it does.
    pub(super) fn chain(&mut self, win: &mut Window, ui: &mut Ui, live: &Live<'_>, of: Route) {
        let stages = chain::stages(live.doc, of);
        let colour = chain::track_of(of).map_or(theme::lane_curve(), |t| colour_of(live.doc, t));
        let before = self.before(&stages);
        let did = chain::cards(
            ui,
            &stages,
            &self.analyst,
            colour,
            (self.after, before),
            win.picture == Picture::Spectrum,
        );
        let room = ui.available_rect_before_wrap();
        ui.allocate_rect(room, Sense::hover());
        let body = Rect::from_min_max(room.min, room.max - vec2(0.0, READOUT_H));
        if body.width() >= 40.0 && body.height() >= 40.0 {
            let resp = ui.interact(body, ui.id().with("visualiser-chain"), Sense::click());
            let named = |p: Option<Point>| {
                let stage = stages.iter().find(|s| Some(s.point) == p)?;
                Some((stage.point, stage.name.clone()))
            };
            let (a, b) = (named(before), named(self.after));
            let said = match win.picture {
                Picture::Spectrum => self.chain_spectrum(win, ui, body, colour, &a, &b, &resp),
                Picture::Waves => {
                    let lane = |of: &(Point, String), tag: &str, colour| Lane {
                        point: of.0,
                        name: format!("{tag}  {}", of.1),
                        colour,
                    };
                    let grey = theme::text_dim();
                    let a = a.iter().map(|of| lane(of, "A", grey));
                    let lanes: Vec<Lane> =
                        a.chain(b.iter().map(|of| lane(of, "B", colour))).collect();
                    // What was done to its level, under the two of them.
                    let split = lanes.len() == 2 && body.height() > 150.0;
                    let cut = match split {
                        true => body.min.y + body.height() * 0.72,
                        false => body.max.y,
                    };
                    let upper = Rect::from_min_max(body.min, pos2(body.max.x, cut));
                    let under = Rect::from_min_max(pos2(body.min.x, cut + 5.0), body.max);
                    let (said, across) = self.waves(win, ui, upper, live.doc, &lanes, &resp);
                    match split {
                        true => {
                            let both = [lanes[0].point, lanes[1].point];
                            let reach = &mut self.reach;
                            gains(ui, under, &across, &self.trails, both, reach, &resp).or(said)
                        }
                        false => said,
                    }
                }
                Picture::Spectrogram => self.heat.paint(ui, body, &self.analyst, &resp),
            };
            if let Some((p, _)) = b {
                self.readout(ui, body, live, said, p);
            }
        }
        match did {
            Some(Did::Look(p)) => {
                (self.after, self.against) = (Some(p), None);
                self.heat.clear();
            }
            Some(Did::Against(p)) => self.against = Some(p),
            None => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn chain_spectrum(
        &mut self,
        win: &Window,
        ui: &Ui,
        body: Rect,
        colour: Color32,
        before: &Option<(Point, String)>,
        after: &Option<(Point, String)>,
        resp: &egui::Response,
    ) -> Option<String> {
        let (b, b_name) = after.as_ref()?;
        // The difference under the two, when there are two and there is room.
        let split = before.is_some() && body.height() > 150.0;
        let cut = match split {
            true => body.min.y + body.height() * 0.62,
            false => body.max.y,
        };
        let rect = Rect::from_min_max(body.min, pos2(body.max.x, cut));
        let under = Rect::from_min_max(pos2(body.min.x, cut + 5.0), body.max);
        let both: Vec<Point> = before.iter().map(|(p, _)| *p).chain([*b]).collect();
        self.settle_top(win.tilt, &both);
        let axes = Axes {
            rect,
            scale: self.analyst.scale(),
            top: self.top.unwrap_or(0.0),
            range: 84.0,
            tilt: win.tilt,
        };
        let p = ui.painter_at(body);
        axes.paint(&p);
        let y = self.analyst.spectrum(*b);
        let x = before.as_ref().and_then(|(a, _)| self.analyst.spectrum(*a));
        if let Some(y) = y {
            axes.fill(&p, y, colour.gamma_multiply(0.3));
        }
        if let Some(x) = x {
            axes.line(&p, x, Stroke::new(1.3, theme::text_dim()));
        }
        if let Some(y) = y {
            if win.peaks {
                if let Some(r) = self.analyst.get(*b) {
                    let faint = colour.gamma_multiply(0.45);
                    axes.line(&p, r.spectrum.peak(), Stroke::new(1.0, faint));
                }
            }
            axes.line(&p, y, Stroke::new(1.6, colour));
        }
        axes.paint_names(&p);
        let diff = match (x, y) {
            (Some(x), Some(y)) => plot::difference(x, y),
            _ => Vec::new(),
        };
        if split {
            self.reach = plot::reach(&diff, self.reach);
            plot::paint_under(&p, &axes, under);
            let x = |c: usize| axes.x(c as f32);
            plot::paint_difference(&p, under, &diff, x, self.reach, theme::selected());
            let names = [
                (rect, "B", b_name.as_str(), colour),
                (
                    rect,
                    "A",
                    before.as_ref().map_or("", |(_, n)| n),
                    theme::text_dim(),
                ),
            ];
            let mut right = rect.max.x - 6.0;
            for (r, tag, name, colour) in names {
                let at = pos2(right, r.min.y + 4.0);
                let font = FontId::proportional(10.0);
                let text = format!("{tag}  {}", theme::elide(name, 20));
                right = p.text(at, Align2::RIGHT_TOP, text, font, colour).min.x - 12.0;
            }
            p.text(
                pos2(under.max.x - 6.0, under.min.y + 3.0),
                Align2::RIGHT_TOP,
                "B over A, in dB",
                FontId::proportional(10.0),
                theme::text_dim(),
            );
        }
        let at = resp.hover_pos()?;
        let c = axes.column(at.x);
        crosshair(&p, body, at);
        let mut said = pitch(axes.scale.hz(c as f32));
        if rect.contains(at) {
            said += &format!("   {:.1} dB", axes.db_at(c, at.y));
        }
        if let (Some(x), Some(y)) = (x, y) {
            said += &format!("   A {:.1} dB   B {:.1} dB", db(x[c]), db(y[c]));
        }
        if let Some(Some(d)) = diff.get(c) {
            said += &format!("   {d:+.1} dB");
        }
        Some(said)
    }

    /// Waveforms, a lane each or over one another, the last of them the one
    /// the others are read against.
    fn waves(
        &self,
        win: &Window,
        ui: &Ui,
        body: Rect,
        doc: &Document,
        lanes: &[Lane],
        resp: &egui::Response,
    ) -> (Option<String>, Across) {
        let p = ui.painter_at(body);
        p.rect_filled(body, 0.0, theme::row());
        let points: Vec<Point> = lanes.iter().map(|l| l.point).collect();
        // What fits: a lane too thin to see is no lane. The last one always.
        let room = ((body.height() / 18.0) as usize).max(1);
        let hidden = match win.overlaid {
            true => 0,
            false => lanes.len().saturating_sub(room),
        };
        let shown: Vec<&Lane> = lanes
            .iter()
            .enumerate()
            .filter(|(k, _)| *k + 1 == lanes.len() || *k + 1 + hidden < lanes.len())
            .map(|(_, l)| l)
            .collect();
        let across = Across::new(
            body,
            &waves::Asked {
                doc,
                trails: &self.trails,
                now: self.trails.now(&points),
                span: win.span,
                sync: win.sync,
                by: points.last().and_then(|p| self.trails.get(*p)),
                step: if shown.len() > 12 { 2.0 } else { 1.0 },
            },
        );
        across.paint(&p, body, true);
        let trail = |l: &Lane| self.trails.get(l.point);
        let read = |l: &&Lane| trail(l).map(|t| across.extents(t));
        let extents: Vec<Option<Vec<Extent>>> = shown.iter().map(read).collect();
        let most = extents.iter().flatten().map(|of| waves::most(of));
        let gain = waves::gain_for(most.fold(0.0, f32::max));
        // Under the names of the bars.
        let body = Rect::from_min_max(body.min + vec2(0.0, 12.0), body.max);
        let lane_h = body.height() / shown.len().max(1) as f32;
        let place = |k: usize| match win.overlaid {
            true => body,
            false => Rect::from_min_size(
                body.min + vec2(0.0, k as f32 * lane_h),
                vec2(body.width(), lane_h),
            ),
        };
        let small = FontId::proportional(10.0);
        // The sum first when they share a lane: it is the widest, and the rest
        // are read against it.
        let order: Vec<usize> = match win.overlaid {
            true => (0..shown.len()).rev().collect(),
            false => (0..shown.len()).collect(),
        };
        for k in order {
            let (lane, at) = (shown[k], place(k));
            if !win.overlaid && k > 0 {
                p.hline(at.x_range(), at.min.y, Stroke::new(1.0, theme::grid_bar()));
            }
            if let Some((t, of)) = trail(lane).zip(extents[k].as_ref()) {
                let colour = match win.overlaid {
                    true => lane.colour.gamma_multiply(0.6),
                    false => lane.colour,
                };
                across.wave(&p, at.shrink2(vec2(0.0, 1.0)), t, of, gain, colour);
            }
            if !win.overlaid && lane_h >= 18.0 {
                plate(&p, at.min + vec2(4.0, 2.0), &lane.name, small.clone());
            }
        }
        if let Some(x) = across.head {
            p.vline(x, body.y_range(), Stroke::new(1.0, theme::playhead()));
        }
        let mut corner = Vec::new();
        if gain > 1.0 {
            corner.push(format!("drawn {gain:.0} times as tall"));
        }
        if hidden > 0 {
            corner.push(format!("{hidden} more tracks: make the window taller"));
        }
        if !corner.is_empty() {
            let at = body.right_bottom() - vec2(4.0, 2.0);
            let text = corner.join(", ");
            p.text(
                at,
                Align2::RIGHT_BOTTOM,
                text,
                FontId::proportional(9.0),
                theme::text_dim(),
            );
        }

        let there = |at: &egui::Pos2| body.contains(*at) && !shown.is_empty();
        let Some(at) = resp.hover_pos().filter(there) else {
            return (None, across);
        };
        crosshair(&p, body, at);
        let k = match win.overlaid {
            true => shown.len() - 1,
            false => (((at.y - body.min.y) / lane_h).max(0.0) as usize).min(shown.len() - 1),
        };
        let mut said = String::new();
        let slice = across.slice_at(at.x);
        let rate = self.trails.rate().max(1.0);
        if let Some((song, rolling)) = slice.and_then(|s| self.trails.position(s.from)) {
            if rolling {
                let tempo = &doc.tempo;
                said = tempo
                    .bar_beat_at(tempo.samples_to_ticks(song, rate as u32))
                    .to_string();
                said += &format!("   {:.3} s   ", song as f32 / rate);
            }
        }
        let place = place(k);
        let level = ((at.y - place.center().y) / (place.height() * 0.5)).abs() / gain;
        said += &format!("{}   {:.1} dB", shown[k].name, db(level * level));
        if let Some((lo, hi)) = slice
            .zip(trail(shown[k]))
            .map(|(s, t)| t.extent(s.from, s.until))
        {
            said += &format!("   peak {:.1} dB", db(hi.max(-lo).powi(2)));
        }
        (Some(said), across)
    }

    /// Keep the loudest of `of` under the top of the picture: up at once, and
    /// down only when there has been room to spare for a while.
    fn settle_top(&mut self, tilt: f32, of: &[Point]) {
        const STEP: f32 = 6.0;
        const SPARE: f32 = 14.0;
        let scale = self.analyst.scale();
        let mut most = f32::MIN;
        for x in of.iter().filter_map(|p| self.analyst.spectrum(*p)) {
            for (x, octaves) in x.iter().zip(scale.octaves()) {
                if *x > 1e-9 {
                    most = most.max(db(*x) + tilt * octaves);
                }
            }
        }
        if most == f32::MIN {
            return;
        }
        let want = (((most + 3.0) / STEP).ceil() * STEP).clamp(-48.0, 36.0);
        let now = self.trails.now(of);
        let top = self.top.unwrap_or(want);
        let spare = top - most > SPARE;
        let since = *self.low_since.get_or_insert(now);
        if !spare {
            self.low_since = None;
        }
        let waited = now.saturating_sub(since) as f32 > 3.0 * self.trails.rate();
        self.top = Some(
            match want > top || (spare && waited) || self.top.is_none() {
                true => want,
                false => top,
            },
        );
    }
}

/// How much louder the second of two points is than the first, as it goes.
fn gains(
    ui: &Ui,
    rect: Rect,
    across: &Across,
    trails: &Trails,
    [a, b]: [Point; 2],
    reach: &mut f32,
    resp: &egui::Response,
) -> Option<String> {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, theme::row());
    across.paint(&p, rect, false);
    let (a, b) = (trails.get(a)?, trails.get(b)?);
    let db = across.gains(a, b, trails.rate());
    *reach = plot::reach(&db, *reach);
    let x = |c: usize| across.x(c);
    plot::paint_difference(&p, rect, &db, x, *reach, theme::selected());
    let what = match db.iter().any(Option::is_some) {
        true => "B over A, in dB",
        false => "B over A, in dB, needs half a second or more across",
    };
    let at = pos2(rect.max.x - 6.0, rect.min.y + 3.0);
    let font = FontId::proportional(10.0);
    p.text(at, Align2::RIGHT_TOP, what, font, theme::text_dim());
    let at = resp.hover_pos().filter(|at| rect.contains(*at))?;
    crosshair(&p, rect, at);
    let d = (*db.get(across.column(at.x))?)?;
    Some(format!("B is {d:+.1} dB on A"))
}

/// One waveform.
struct Lane {
    point: Point,
    name: String,
    colour: Color32,
}

/// A name over a picture, on a patch of its background so it can be read.
fn plate(p: &Painter, at: egui::Pos2, name: &str, font: FontId) {
    let text = p.layout_no_wrap(theme::elide(name, 28), font, theme::text());
    let rect = Rect::from_min_size(at, text.size()).expand2(vec2(3.0, 0.0));
    p.rect_filled(rect, 2.0, theme::row().gamma_multiply(0.8));
    p.galley(at, text, theme::text());
}

pub(super) fn crosshair(p: &Painter, rect: Rect, at: egui::Pos2) {
    let faint = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.6));
    p.vline(at.x, rect.y_range(), faint);
    p.hline(rect.x_range(), at.y, faint);
}

/// A frequency, and the note it is nearest: `1.24 kHz  D#6 +12`.
pub fn pitch(hz: f32) -> String {
    let number = match hz {
        h if h >= 10_000.0 => format!("{:.1} kHz", h / 1e3),
        h if h >= 1_000.0 => format!("{:.2} kHz", h / 1e3),
        h => format!("{h:.0} Hz"),
    };
    let note = 69.0 + 12.0 * (hz / 440.0).log2();
    let nearest = note.round().clamp(0.0, 127.0);
    let cents = ((note - nearest) * 100.0).round();
    if note > 127.5 {
        return number;
    }
    let name = applause_edit::ops::notes::pitch_name(nearest as u8);
    format!("{number}  {name} {cents:+.0}")
}
