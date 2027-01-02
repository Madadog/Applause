//! **Make a song of a loop**: a window with the parts of the song along the top,
//! the tracks down the side, and a square for each of them in each.
//!
//! A press on a square goes round plays, comes in half way and is silent, and a
//! press drawn along gives what it made of the first to the rest. What there is
//! to begin from and how the song is put together is [`applause_edit::ops::form`].

use egui::{pos2, vec2, Align2, CornerRadius, FontId, Rect, RichText, Sense, Ui};

use applause_edit::ops::form::{self, End, Part, Plays, Role, FORMS};
use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_time::MusicalTime;

use crate::theme;

/// How wide the names of the tracks are, and a part.
const NAMES: f32 = 130.0;
const PART: f32 = 88.0;
const ROW: f32 = 24.0;
/// More parts than this nobody needs, and they are not to be seen at once.
const MOST: usize = 32;

/// What was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Nothing,
    Make {
        span: (MusicalTime, MusicalTime),
        parts: Vec<Part>,
        /// The tracks that stop or play a fill at the end of a part.
        drums: Vec<TrackId>,
    },
}

/// The window's own state.
#[derive(Clone, Debug, Default)]
pub struct Window {
    pub open: bool,
    /// Which of [`FORMS`] it began from.
    form: usize,
    parts: Vec<Part>,
    tracks: Vec<TrackId>,
    roles: Vec<Role>,
    /// What a press drawn over the squares leaves behind it.
    drawing: Option<Plays>,
}

impl Window {
    /// Open it on the tracks of what there is to make a song of, or close it. The
    /// parts are as they were left, so that a song can be undone and made again
    /// with something in it changed.
    pub fn toggle(&mut self, doc: &Document, chosen: Option<(MusicalTime, MusicalTime)>) {
        self.open = !self.open;
        if self.open {
            let was = std::mem::take(&mut self.tracks);
            self.look(doc, form::stretch(doc, chosen));
            if self.parts.is_empty() || self.tracks != was {
                self.begin();
            }
        }
    }

    fn look(&mut self, doc: &Document, span: Option<(MusicalTime, MusicalTime)>) {
        self.tracks = span.map(|s| form::tracks(doc, s)).unwrap_or_default();
        self.roles = form::roles(doc, &self.tracks);
    }

    fn begin(&mut self) {
        self.parts = FORMS[self.form.min(FORMS.len() - 1)].parts(&self.roles);
    }

    /// The song may change under it: what was said of a track stays said of it,
    /// and a new one plays wherever the most of them do.
    fn keep_up(&mut self, doc: &Document, span: Option<(MusicalTime, MusicalTime)>) {
        let now = span.map(|s| form::tracks(doc, s)).unwrap_or_default();
        if now == self.tracks {
            return;
        }
        let was = std::mem::take(&mut self.tracks);
        self.look(doc, span);
        for part in &mut self.parts {
            let plays = |id: &TrackId| {
                let i = was.iter().position(|t| t == id)?;
                part.plays.get(i).copied()
            };
            part.plays = now.iter().map(|id| plays(id).unwrap_or(Plays::Yes)).collect();
        }
    }

    pub fn show(
        &mut self,
        ui: &Ui,
        doc: &Document,
        chosen: Option<(MusicalTime, MusicalTime)>,
    ) -> Asked {
        if !self.open {
            return Asked::Nothing;
        }
        let span = form::stretch(doc, chosen);
        self.keep_up(doc, span);
        let (mut open, mut asked) = (true, Asked::Nothing);
        let screen = ui.ctx().content_rect();
        let wide = NAMES + PART * self.parts.len() as f32 + 40.0;
        egui::Window::new("Make a Song of a Loop")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                ui.set_width(wide.clamp(420.0, (screen.width() - 60.0).max(420.0)));
                asked = self.body(ui, doc, span, chosen.is_some());
            });
        // The button that closes it may have been pressed.
        self.open &= open && asked == Asked::Nothing;
        asked
    }

    fn body(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        span: Option<(MusicalTime, MusicalTime)>,
        chosen: bool,
    ) -> Asked {
        let Some(span) = span else {
            ui.label("There is nothing to make a song of yet: put some clips in first.");
            if ui.button("Close").clicked() {
                self.open = false;
            }
            return Asked::Nothing;
        };
        let dim = |text: String| RichText::new(text).color(theme::text_dim());
        ui.horizontal(|ui| {
            ui.label("Begin from");
            let now = &FORMS[self.form.min(FORMS.len() - 1)];
            let mut pick = None;
            egui::ComboBox::from_id_salt("song-form")
                .selected_text(now.name)
                .width(130.0)
                .show_ui(ui, |ui| {
                    for (i, f) in FORMS.iter().enumerate() {
                        if ui.selectable_label(i == self.form, f.name).on_hover_text(f.says).clicked() {
                            pick = Some(i);
                        }
                    }
                })
                .response
                .on_hover_text("Lays the parts out anew, by what each track does");
            if let Some(i) = pick {
                self.form = i;
                self.begin();
            }
            ui.label(dim(FORMS[self.form.min(FORMS.len() - 1)].says.into()));
        });
        let bar = |t| doc.tempo.bar_beat_at(t).bar;
        let what = match (chosen, doc.loop_region.is_some()) {
            (true, _) => "the selected time",
            (_, true) => "the loop",
            _ => "everything there is",
        };
        let (first, last) = (bar(span.0), bar(span.1 - MusicalTime(1)));
        let from = match first == last {
            true => format!("Made from bar {first}, {what}"),
            false => format!("Made from bars {first} to {last}, {what}"),
        };
        ui.label(dim(from)).on_hover_text(
            "These bars are played over and over, and the song takes their place. To choose \
             others, set the loop or select some time",
        );
        ui.add_space(4.0);
        egui::ScrollArea::both()
            .max_height((ui.ctx().content_rect().height() - 240.0).max(120.0))
            .show(ui, |ui| self.grid(ui, doc));
        ui.add_space(4.0);

        let bars: u32 = self.parts.iter().map(|p| p.bars).sum();
        ui.horizontal(|ui| {
            let make = ui.add_enabled(bars > 0, egui::Button::new("Make the Song"));
            let mut asked = Asked::Nothing;
            if make.clicked() {
                let drums = self.tracks.iter().zip(&self.roles);
                let drums = drums.filter(|(_, r)| **r == Role::Drums).map(|(t, _)| *t);
                asked = Asked::Make { span, parts: self.parts.clone(), drums: drums.collect() };
            }
            if ui.button("Cancel").clicked() {
                self.open = false;
            }
            ui.label(dim(format!("{bars} bars, {}", clock(seconds(doc, span, &self.parts)))));
            asked
        })
        .inner
    }

    fn grid(&mut self, ui: &mut Ui, doc: &Document) {
        let drums = self.roles.contains(&Role::Drums);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut change = None;
        ui.horizontal_top(|ui| {
            ui.add_space(NAMES);
            let many = self.parts.len();
            for (i, part) in self.parts.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    if let Some(c) = head(ui, part, (i, many), drums) {
                        change = Some((i, c));
                    }
                });
            }
        });
        ui.add_space(4.0);
        for (t, id) in self.tracks.iter().enumerate() {
            let name = doc.track(*id).map(|t| t.name.to_string()).unwrap_or_default();
            let colour = crate::visualiser::colour_of(doc, *id);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(NAMES, ROW), Sense::hover());
                let p = ui.painter().with_clip_rect(rect.shrink2(vec2(4.0, 0.0)));
                let font = egui::TextStyle::Body.resolve(ui.style());
                p.text(rect.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &name, font, theme::text());
                for (i, part) in self.parts.iter_mut().enumerate() {
                    let said = format!("{name} in {}", part.name);
                    let Some(plays) = part.plays.get_mut(t) else {
                        continue;
                    };
                    square(ui, (t, i), plays, colour, &said, &mut self.drawing);
                }
            });
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.drawing = None;
        }
        match change {
            Some((i, Change::Again)) if self.parts.len() < MOST => {
                let part = self.parts[i].clone();
                self.parts.insert(i + 1, part);
            }
            Some((i, Change::Away)) if self.parts.len() > 1 => {
                self.parts.remove(i);
            }
            Some((i, Change::Earlier)) if i > 0 => self.parts.swap(i, i - 1),
            Some((i, Change::Later)) if i + 1 < self.parts.len() => self.parts.swap(i, i + 1),
            _ => {}
        }
    }
}

/// What the menu of a part does with it.
#[derive(Clone, Copy)]
enum Change {
    Again,
    Away,
    Earlier,
    Later,
}

/// The name of a part, how long it is, and what the drums do at its end.
fn head(ui: &mut Ui, part: &mut Part, (i, many): (usize, usize), drums: bool) -> Option<Change> {
    let mut change = None;
    ui.allocate_ui(vec2(PART, 74.0), |ui| {
        ui.set_width(PART);
        ui.vertical(|ui| {
            let (strip, _) = ui.allocate_exact_size(vec2(PART, 4.0), Sense::hover());
            let colour = crate::sections_lane::tint(&part.name);
            ui.painter().rect_filled(strip.shrink2(vec2(2.0, 0.0)), 1.0, colour);
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                let name = egui::TextEdit::singleline(&mut part.name).desired_width(PART - 12.0);
                ui.add(name).on_hover_text("What the part is called");
            });
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                let bars = egui::DragValue::new(&mut part.bars).range(1..=64).speed(0.1);
                ui.add(bars.custom_formatter(|n, _| match n as u32 {
                    1 => "1 bar".into(),
                    n => format!("{n} bars"),
                }))
                .on_hover_text("How long it is: drag, or press and type");
                ui.add_space(3.0);
                ui.menu_button("…", |ui| {
                    let mut row = |on, name, c| {
                        if ui.add_enabled(on, egui::Button::new(name)).clicked() {
                            change = Some(c);
                            ui.close();
                        }
                    };
                    row(many < MOST, "Once More After It", Change::Again);
                    row(i > 0, "Move Earlier", Change::Earlier);
                    row(i + 1 < many, "Move Later", Change::Later);
                    row(many > 1, "Remove", Change::Away);
                })
                .response
                .on_hover_text("Copy it, move it or take it out");
            });
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.spacing_mut().item_spacing.x = 3.0;
                let name = |end| match end {
                    End::On => "No change",
                    End::Stop => "Drum stop",
                    End::Fill => "Drum fill",
                };
                ui.add_enabled_ui(drums, |ui| {
                    ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
                    egui::ComboBox::from_id_salt("end")
                        .selected_text(name(part.end))
                        .width(PART - 8.0)
                        .show_ui(ui, |ui| {
                            for (end, says) in [
                                (End::On, "The drums go on as they are"),
                                (End::Stop, "The drums are silent for its last half bar, so that what comes next lands"),
                                (End::Fill, "A fill in its last bar, also where the drums are silent till then. Played by the loop's own drummer, or else by the one in the library most like it. Drums that are not one kit in notes stop instead"),
                            ] {
                                ui.selectable_value(&mut part.end, end, name(end)).on_hover_text(says);
                            }
                        })
                        .response
                        .on_hover_text("What the drums do at its end, to lead into what comes next");
                });
            });
        });
    });
    change
}

/// Whether a track plays in a part: full, its second half, or empty.
fn square(
    ui: &mut Ui,
    (row, column): (usize, usize),
    plays: &mut Plays,
    colour: egui::Color32,
    said: &str,
    drawing: &mut Option<Plays>,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(PART, ROW), Sense::hover());
    let resp = ui.interact(rect, ui.id().with(("square", row, column)), Sense::click_and_drag());
    let pointer = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.interact_pos()));
    let over = pointer.1.is_some_and(|p| rect.contains(p));
    if pointer.0 && resp.contains_pointer() {
        *plays = plays.next();
        *drawing = Some(*plays);
    } else if let (Some(now), true) = (*drawing, over) {
        *plays = now;
    } else if resp.clicked() && !pointer.0 && drawing.is_none() && !over {
        // By the keyboard, or by what reads the screen out.
        *plays = plays.next();
    }
    let what = match plays {
        Plays::Yes => "plays",
        Plays::Late => "comes in half way",
        Plays::No => "silent",
    };
    let label = format!("{said}: {what}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let r = rect.shrink2(vec2(2.0, 2.0));
    let p = ui.painter();
    p.rect_filled(r, 3.0, theme::slot());
    let full = match plays {
        Plays::Yes => Some(r),
        Plays::Late => Some(Rect::from_min_max(pos2(r.center().x, r.top()), r.max)),
        Plays::No => None,
    };
    if let Some(full) = full {
        p.rect_filled(full, CornerRadius::same(3), colour);
        if *plays == Plays::Late {
            let at = pos2(r.left() + r.width() * 0.25, r.center().y);
            p.text(at, Align2::CENTER_CENTER, "later", FontId::proportional(10.0), theme::text_dim());
        }
    }
    if resp.hovered() || resp.has_focus() {
        p.rect_stroke(r, 3.0, egui::Stroke::new(1.0, theme::text()), egui::StrokeKind::Inside);
    }
    resp.on_hover_text(label);
}

/// How long the song is, going as fast as the bars it is made of.
fn seconds(doc: &Document, (from, to): (MusicalTime, MusicalTime), parts: &[Part]) -> f64 {
    let once = doc.tempo.seconds_at(to) - doc.tempo.seconds_at(from);
    once * form::length(doc, from, parts).beats() / (to - from).beats()
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
