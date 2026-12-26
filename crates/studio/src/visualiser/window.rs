//! **The window around the picture**: what is being looked at and how, the list
//! of what a mix is made of, and the line that says what is under the pointer.

use applause_model::routing::Route;
use applause_session::spectrum::db;
use applause_session::Point;
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, RichText, Sense, Stroke, Ui};

use super::analyst::Analyst;
use super::waves::{Span, Sync};
use super::{chain, feeds, name_of, Live, Part, Picture, Scene, Style, Visualiser, Window};
use super::{GRABS, SPEEDS, TILTS};
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::theme;

/// Narrower than this, the list of parts is left out: the picture is worth
/// more, and pointing at it names them.
pub(super) const LIST_FROM: f32 = 560.0;
/// The line under the picture that says what is under the pointer.
pub(super) const READOUT_H: f32 = 18.0;

impl Visualiser {
    /// The whole window's inside.
    pub fn show(&mut self, win: &mut Window, ui: &mut Ui, live: &Live<'_>) -> Vec<Intent> {
        self.settle(live.doc);
        let mut out = Vec::new();
        ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
        ui.horizontal_wrapped(|ui| out.extend(self.bar(win, ui, live)));
        ui.horizontal_wrapped(|ui| self.options(win, ui));
        match self.scene {
            Scene::Mix(to) => self.mix(win, ui, live, to),
            Scene::Chain(of) => self.chain(win, ui, live, of),
        }
        out
    }

    /// What is being looked at, how, and what to do with it.
    fn bar(&mut self, win: &mut Window, ui: &mut Ui, live: &Live<'_>) -> Vec<Intent> {
        let mut out = Vec::new();
        let doc = live.doc;
        let (mixing, on) = match self.scene {
            Scene::Mix(r) => (true, r),
            Scene::Chain(r) => (false, r),
        };
        if ui
            .selectable_label(mixing, "Mix")
            .on_hover_text("What a bus or the master is made of")
            .clicked()
            && !mixing
        {
            // Where the track being looked at ends up.
            let to = chain::track_of(on).and_then(|t| doc.track(t));
            self.look_at(Scene::Mix(to.map_or(Route::Master, |t| t.route)));
        }
        if ui
            .selectable_label(!mixing, "Chain")
            .on_hover_text("What each plugin of a track does to it")
            .clicked()
            && mixing
        {
            let lit = self.lit.and_then(Point::track);
            let first = feeds(doc, on).next().map(|(t, _)| t);
            let track = lit.or(chain::track_of(on)).or(first);
            self.look_at(Scene::Chain(track.map_or(Route::Master, Route::Track)));
        }
        let mut choice = on;
        egui::ComboBox::from_id_salt("visualiser-on")
            .width(120.0)
            .selected_text(theme::elide(&name_of(doc, on), 18))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choice, Route::Master, "Master");
                for t in &doc.tracks {
                    let r = Route::Track(t.id);
                    // A mix is of something that is fed.
                    if !mixing || r == on || feeds(doc, r).next().is_some() {
                        ui.selectable_value(&mut choice, r, &t.name);
                    }
                }
            });
        if choice != on {
            self.look_at(match mixing {
                true => Scene::Mix(choice),
                false => Scene::Chain(choice),
            });
        }
        ui.separator();
        for (picture, name, tip) in [
            (Picture::Spectrum, "Spectrum", "Level by frequency"),
            (Picture::Waves, "Waves", "The sound over time"),
            (
                Picture::Spectrogram,
                "Spectrogram",
                "Level by frequency over time, of one point",
            ),
        ] {
            if ui
                .selectable_label(win.picture == picture, name)
                .on_hover_text(tip)
                .clicked()
            {
                win.picture = picture;
            }
        }
        ui.separator();
        if ui
            .selectable_label(self.frozen, "Freeze")
            .on_hover_text("Hold the picture, to read it")
            .clicked()
        {
            out.push(Intent::act("visualiser.freeze"));
        }
        let rendered = self.rendered.is_some();
        let what = match doc.loop_region.is_some() {
            true => "Render loop",
            false => "Render song",
        };
        if ui
            .selectable_label(rendered, what)
            .on_hover_text(
                "Work the picture out from a render instead of from playing: exact, and \
                 averaged over all of it. Again to go back to what is playing",
            )
            .clicked()
        {
            match rendered {
                true => self.live_again(),
                false => out.push(Intent::act("visualiser.render")),
            }
        }
        ui.menu_button("Sample", |ui| out.extend(self.sample_menu(win, ui, live)));
        let (name, tip) = match win.detached {
            true => ("Pop in", "Back over the arrangement"),
            false => ("Pop out", "Into a window of its own"),
        };
        if ui.button(name).on_hover_text(tip).clicked() {
            out.push(Intent::act("view.detach-visualiser"));
        }
        out
    }

    fn sample_menu(&self, win: &mut Window, ui: &mut Ui, live: &Live<'_>) -> Vec<Intent> {
        let mut out = Vec::new();
        let Some(p) = self.point() else {
            return out;
        };
        let name = self.name_for(live.doc, p);
        ui.label(RichText::new(format!("{name}, onto a new track")).color(theme::text_dim()));
        for seconds in GRABS {
            if ui.button(format!("The last {seconds:.0} s")).clicked() {
                win.grab = seconds;
                out.push(Intent::act("visualiser.sample"));
                ui.close();
            }
        }
        let what = match live.doc.loop_region.is_some() {
            true => "The loop, rendered",
            false => "The song, rendered",
        };
        if ui.button(what).clicked() {
            out.push(Intent::act("visualiser.sample-loop"));
            ui.close();
        }
        ui.separator();
        if ui
            .button(format!("Save the last {:.0} s as WAV…", win.grab))
            .clicked()
        {
            out.push(Intent::act(crate::verbs::SAVE_POINT));
            ui.close();
        }
        out
    }

    /// What can be chosen about the picture there is.
    fn options(&mut self, win: &mut Window, ui: &mut Ui) {
        let dim = |text: &str| RichText::new(text).size(10.5).color(theme::text_dim());
        match win.picture {
            Picture::Spectrum => {
                if matches!(self.scene, Scene::Mix(_)) {
                    for (style, name, tip) in [
                        (
                            Style::Shares,
                            "Shares",
                            "The sum, divided by who it is made of: the thicker a band, \
                             the more of the sound there is that track's",
                        ),
                        (Style::Curves, "Curves", "Every track at its own level"),
                    ] {
                        if ui
                            .selectable_label(win.style == style, name)
                            .on_hover_text(tip)
                            .clicked()
                        {
                            win.style = style;
                        }
                    }
                    ui.separator();
                }
                ui.label(dim("Average"));
                for (k, (name, _)) in SPEEDS.iter().enumerate() {
                    ui.selectable_value(&mut win.speed, k, *name);
                }
                ui.separator();
                ui.label(dim("Tilt"));
                for (name, tilt) in TILTS {
                    ui.selectable_value(&mut win.tilt, tilt, name)
                        .on_hover_text("dB an octave added going up, so that music is drawn level");
                }
                ui.separator();
                ui.toggle_value(&mut win.peaks, "Peaks")
                    .on_hover_text("A line where it has lately been loudest");
            }
            Picture::Waves => {
                egui::ComboBox::from_id_salt("visualiser-span")
                    .width(70.0)
                    .selected_text(win.span.name())
                    .show_ui(ui, |ui| {
                        for span in Span::ALL {
                            if ui.selectable_label(win.span == span, span.name()).clicked() {
                                win.span = span;
                                // What holds a picture that long still.
                                win.sync = match (span, win.sync) {
                                    (_, Sync::Scroll) => Sync::Scroll,
                                    (Span::Ms(..=100), _) => Sync::Trigger,
                                    _ => Sync::Bars,
                                };
                            }
                        }
                    });
                for (sync, name, tip) in [
                    (
                        Sync::Bars,
                        "Bars",
                        "The song stands still and is drawn along",
                    ),
                    (
                        Sync::Scroll,
                        "Scroll",
                        "The newest at the right, moving left",
                    ),
                    (
                        Sync::Trigger,
                        "Trigger",
                        "Starting where the wave rises through zero, so a steady tone stands still",
                    ),
                ] {
                    ui.selectable_value(&mut win.sync, sync, name)
                        .on_hover_text(tip);
                }
                ui.separator();
                for (over, name) in [(false, "Lanes"), (true, "Overlaid")] {
                    ui.selectable_value(&mut win.overlaid, over, name);
                }
            }
            Picture::Spectrogram => {
                let of = match self.scene {
                    Scene::Mix(_) if self.lit.is_none() => {
                        "The sum. Click a track to see it alone."
                    }
                    Scene::Mix(_) => "The lit track.",
                    Scene::Chain(_) => "The stage marked B.",
                };
                ui.label(dim(of));
            }
        }
    }

    /// The parts, named, with how loud each is.
    pub(super) fn list(&mut self, ui: &mut Ui, rect: Rect, parts: &[Part], to: Route) {
        const ROW_H: f32 = 24.0;
        let mut dive = None;
        let mut light = None;
        let level = |a: &Analyst, p: Point| a.get(p).map(|r| db(r.level.power));
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let ui = &mut inside;
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.y = 1.0;
        let (all, resp) = ui.allocate_exact_size(vec2(rect.width(), ROW_H), Sense::click());
        crate::a11y::toggle(&resp, "Part Sum", self.lit.is_none());
        let sum = level(&self.analyst, self.sum_of(to));
        row(
            ui,
            all,
            &resp,
            "Sum",
            theme::text_dim(),
            sum,
            self.lit.is_none(),
            false,
            self.deaf(self.sum_of(to)),
        );
        if resp.on_hover_text("Everything together").clicked() {
            light = Some(None);
        }
        egui::ScrollArea::vertical()
            .id_salt("visualiser-parts")
            .auto_shrink(false)
            .show_rows(ui, ROW_H, parts.len(), |ui, rows| {
                for part in &parts[rows] {
                    let size = vec2(ui.available_width(), ROW_H);
                    let (at, resp) = ui.allocate_exact_size(size, Sense::click());
                    let lit = self.lit == Some(part.point);
                    crate::a11y::toggle(&resp, format!("Part {}", part.name), lit);
                    let colour = self.shade(part);
                    let db = level(&self.analyst, part.point);
                    let deaf = self.deaf(part.point);
                    row(ui, at, &resp, &part.name, colour, db, lit, true, deaf);
                    // The end of the row goes on into the track.
                    let end = Rect::from_min_max(pos2(at.max.x - 16.0, at.min.y), at.max);
                    let into = ui.interact(end, ui.id().with(("into", part.point)), Sense::click());
                    crate::a11y::button(&into, format!("Chain of {}", part.name));
                    arrow(ui.painter(), end, into.hovered());
                    if into.on_hover_text("This track's chain").clicked() || resp.twice() {
                        dive = Some(part.track);
                    } else if resp
                        .on_hover_text(match deaf {
                            true => DEAF,
                            false => "Click to see it against the rest, double-click for its chain",
                        })
                        .clicked()
                    {
                        light = Some(Some(part.point));
                    }
                }
            });
        if parts.is_empty() {
            ui.label(RichText::new("Nothing is routed here.").color(theme::text_dim()));
        }
        if let Some(p) = light {
            self.light(p);
        }
        if let Some(t) = dive {
            self.look_at(Scene::Chain(Route::Track(t)));
        }
    }

    /// The line under the picture: what is under the pointer, or else how loud
    /// the whole of it is.
    pub(super) fn readout(
        &self,
        ui: &Ui,
        body: Rect,
        live: &Live<'_>,
        said: Option<String>,
        of: Point,
    ) {
        let rect = Rect::from_min_size(
            pos2(body.min.x, body.max.y + 2.0),
            vec2(body.width(), READOUT_H - 2.0),
        );
        let p = ui.painter_at(rect);
        let font = FontId::proportional(11.0);
        let lost = self.trails.missed().filter(|_| self.moving());
        let state = match (self.rendered, self.frozen) {
            (Some((from, until)), _) => {
                let bar = |t| live.doc.tempo.bar_beat_at(t);
                Some(format!("Rendered from {} to {}", bar(from), bar(until)))
            }
            (None, true) => Some("Frozen".to_string()),
            _ => lost.map(|s| format!("{:.0} ms were missed", s * 1e3)),
        };
        let mut right = rect.max.x;
        if let Some(state) = state {
            // Clear of the corner the window is resized by.
            let at = pos2(rect.max.x - 12.0, rect.center().y);
            let colour = theme::marker();
            right = p
                .text(at, Align2::RIGHT_CENTER, state, font.clone(), colour)
                .min
                .x
                - 10.0;
        }
        let text = said.unwrap_or_else(|| match self.analyst.get(of) {
            Some(r) if r.level.power > 1e-10 => format!(
                "{:.1} dB, peak {:.1} dB, correlation {:+.2}",
                db(r.level.power),
                db(r.level.peak.powi(2)),
                r.level.correlation
            ),
            _ if self.deaf(of) => DEAF.to_string(),
            _ if !live.sounding => {
                "No audio device is open. Render loop works without one.".to_string()
            }
            _ => "Silent. Press play, or a key on an armed track.".to_string(),
        });
        let clip = Rect::from_min_max(rect.min, pos2(right, rect.max.y));
        p.with_clip_rect(clip).text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            text,
            font,
            theme::text(),
        );
    }
}

/// What is said of a point there was no room to listen to.
const DEAF: &str = "Not listened to: only so much can be heard at once, and the windows of \
                    plugins come first";

/// A row of the list of parts.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &Ui,
    at: Rect,
    resp: &egui::Response,
    name: &str,
    colour: Color32,
    level: Option<f32>,
    lit: bool,
    arrowed: bool,
    deaf: bool,
) {
    let p = ui.painter_at(at);
    if lit || resp.hovered() {
        p.rect_filled(at, 3.0, theme::row_focus());
    }
    let swatch = Rect::from_min_size(at.min + vec2(4.0, 5.0), vec2(8.0, 8.0));
    p.rect_filled(swatch, 2.0, colour);
    let right = at.max.x - if arrowed { 18.0 } else { 6.0 };
    let level = level.filter(|l| *l > -90.0);
    let text = match level {
        _ if deaf => "not heard".to_string(),
        Some(l) => format!("{l:.1}"),
        None => "–".to_string(),
    };
    let small = FontId::proportional(10.0);
    let number = pos2(right, at.min.y + 9.0);
    let said = p.text(number, Align2::RIGHT_CENTER, text, small, theme::text_dim());
    let name_at = Rect::from_min_max(
        pos2(at.min.x + 17.0, at.min.y),
        pos2(said.min.x - 4.0, at.max.y),
    );
    p.with_clip_rect(name_at.intersect(p.clip_rect())).text(
        pos2(name_at.min.x, at.min.y + 9.0),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(11.0),
        theme::text(),
    );
    // A level bar under the name, over 60 dB.
    let bar = Rect::from_min_max(
        pos2(at.min.x + 17.0, at.max.y - 6.0),
        pos2(right, at.max.y - 3.0),
    );
    p.rect_filled(bar, 1.0, theme::void());
    if let Some(l) = level {
        let along = ((l + 60.0) / 60.0).clamp(0.0, 1.0);
        let full = Rect::from_min_size(bar.min, vec2(bar.width() * along, bar.height()));
        p.rect_filled(full, 1.0, colour);
    }
}

/// A small triangle pointing on.
fn arrow(p: &Painter, rect: Rect, hovered: bool) {
    let c = rect.center();
    let colour = match hovered {
        true => theme::text(),
        false => theme::text_dim(),
    };
    p.add(egui::Shape::convex_polygon(
        vec![
            c + vec2(-2.5, -4.0),
            c + vec2(3.0, 0.0),
            c + vec2(-2.5, 4.0),
        ],
        colour,
        Stroke::NONE,
    ));
}
