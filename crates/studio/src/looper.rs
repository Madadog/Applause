//! **The looper**: a row for every track that can have loops, and a place for
//! a loop in each of its slots.
//!
//! It is played while it is looked at, often from further away than a mouse,
//! so what matters is large: what each loop is doing, where in it it is, and
//! how long until whatever comes next. State is told by shape as well as by
//! colour — a disc records, a triangle plays, a ring with a cross in it is an
//! overdub, a square is stopped.
//!
//! # One button
//!
//! A click on a slot is [`LoopAsk::Press`]: it records in an empty one, closes
//! the recording and plays it, records on top, and plays again. So is Enter, a
//! number key, and any key, pad or foot switch that has been taught to do it
//! (right-click, "Teach a Pad…"). Everything else is in the slot's menu.
//!
//! # Both ways
//!
//! A loop is dragged to a track and is clips there; clips are dragged to a slot
//! and are a loop there ([`carry`]). Files and the library's loops go into a
//! slot as they go onto a track.
//!
//! # What is drawn
//!
//! Everything from a snapshot ([`Live`]), like every other surface. Only the
//! position moves, so only that asks for frames: see [`speed`].

use std::collections::BTreeMap;

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui};
use serde::{Deserialize, Serialize};

use applause_edit::action::{Edit, Registry};
use applause_edit::focus::LOOPER;
use applause_edit::snap::{label, Feel, SIZES};
use applause_edit::{Focus, Selection};
use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::looper::{LaunchOn, LooperPrefs};
use applause_model::prefs::PrefsCommand;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_session::session::Waveforms;
use applause_session::{DeckState, LoopAsk, LoopClock, LoopNow, LoopTake, Trigger};
use applause_time::MusicalTime;

use crate::intent::Intent;
use crate::strip::{Along, Controls};
use crate::theme;

pub mod carry;
pub mod cell;

/// How tall the panel is when it is first opened, and the least it is of use.
pub const PANEL_H: f32 = 278.0;
pub const MIN_PANEL_H: f32 = 120.0;

const HEADER_H: f32 = 34.0;
const SCENE_H: f32 = 18.0;
const HEAD_W: f32 = 168.0;
const GAP: f32 = 4.0;
/// How many slots there are to see, if no more are in use.
const SLOTS_SHOWN: usize = 4;
const CELL_W: std::ops::RangeInclusive<f32> = 112.0..=300.0;
const CELL_H: std::ops::RangeInclusive<f32> = 58.0..=130.0;

/// What a key, a pad or a foot switch does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Does {
    /// The one button of a place in the grid: the track so far down and the
    /// slot so far along, whatever the song.
    Slot(usize, usize),
    Scene(usize),
    /// To the section of the song so far along, when the one that plays ends.
    Section(usize),
    /// Any action there is, by its id.
    Action(String),
}

/// Something to press, as it is kept in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Press {
    Note(u8),
    Cc(u8),
}

impl From<Trigger> for Press {
    fn from(t: Trigger) -> Self {
        match t {
            Trigger::Note(n) => Press::Note(n),
            Trigger::Cc(n) => Press::Cc(n),
        }
    }
}

impl From<Press> for Trigger {
    fn from(p: Press) -> Self {
        match p {
            Press::Note(n) => Trigger::Note(n),
            Press::Cc(n) => Trigger::Cc(n),
        }
    }
}

impl std::fmt::Display for Press {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Press::Note(n) => write!(f, "{}", applause_edit::ops::notes::pitch_name(*n)),
            Press::Cc(n) => write!(f, "CC {n}"),
        }
    }
}

/// A key, a pad or a foot switch that has been taught to do something. This
/// machine's: it is about what is plugged in, not about the song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pad {
    pub press: Press,
    pub does: Does,
}

/// What is offered to be taught, besides the slots and the scenes, which are
/// taught by right-clicking them. Any action can be, in the settings' file.
const TAUGHT: &[(&str, &str)] = &[
    ("looper.press", "Record, Play, Overdub"),
    ("looper.overdub", "Overdub"),
    ("looper.stop", "Stop the Track"),
    ("looper.stop-all", "Stop Everything"),
    ("looper.mute", "Mute the Track's Loop"),
    ("looper.step-back", "Take Back the Last Layer"),
    ("looper.clear", "Clear the Slot"),
    ("looper.next-slot", "Next Slot"),
    ("track.select-next", "Next Track"),
    ("transport.play-stop", "Play or Stop the Song"),
];

/// What the panel can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Do(LoopAsk),
    /// Wait for something to be pressed, and have it do this; or stop waiting.
    Teach(Option<Does>),
    /// Have nothing do this any more.
    Unteach(Does),
    /// How late a recording arrives.
    Delay(crate::delay::Ask),
}

/// Ask for something to be pressed that does this from now on.
pub fn teach(does: Does) -> Intent {
    Intent::Looper(Ask::Teach(Some(does)))
}

pub const TEACH: &str = "Then press a key, a pad or a foot switch, and it will do this from now on";

/// The row of a right-click menu that teaches a pad the thing it is on.
pub fn teach_row(ui: &mut Ui, label: &str, verb: &str) -> Option<Intent> {
    let clicked = ui.button(label).on_hover_text(TEACH).clicked();
    if clicked {
        ui.close();
    }
    clicked.then(|| teach(Does::Action(verb.into())))
}

impl From<LoopAsk> for Intent {
    fn from(ask: LoopAsk) -> Self {
        Intent::Looper(Ask::Do(ask))
    }
}

/// The window's own half of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub open: bool,
    pub detached: bool,
    /// What the next thing pressed will do.
    pub teaching: Option<Does>,
}

/// Everything the panel draws from.
pub struct Live<'a> {
    pub doc: &'a Document,
    pub registry: &'a Registry,
    pub sel: &'a Selection,
    /// The slot the cursor is on, and whether the panel has the keyboard.
    pub slot: usize,
    pub focused: bool,
    pub prefs: LooperPrefs,
    pub clock: LoopClock,
    pub now: BTreeMap<TrackId, LoopNow>,
    pub takes: BTreeMap<TrackId, LoopTake<'a>>,
    pub waves: Waveforms<'a>,
    pub rate: f32,
    /// Whether there is a performance to capture.
    pub played: bool,
    /// Whether a loop recorded now sets the tempo.
    pub sets_tempo: bool,
    pub pads: &'a [Pad],
    pub teaching: Option<&'a Does>,
    pub delay: crate::delay::Delay,
    pub detached: bool,
    pub playhead: MusicalTime,
    /// Which project this is, and how many times it has changed.
    pub song: (u64, u64, u64),
}

/// How fast the quickest loop is crossing its slot, in points a second.
pub fn speed(now: &BTreeMap<TrackId, LoopNow>, bpm: f64) -> f64 {
    let laps = now.values().filter(|n| n.len > 0.0).map(|n| 1.0 / n.len);
    laps.fold(0.0, f64::max) * f64::from(*CELL_W.end()) * bpm / 60.0
}

impl Live<'_> {
    pub fn show(&self, ui: &mut Ui, meters: &crate::meter::Meters) -> Vec<Intent> {
        let mut out = Vec::new();
        self.header(ui, &mut out);
        let tracks: Vec<(usize, &Track)> = self.rows().collect();
        if tracks.is_empty() {
            self.nothing(ui, &mut out);
            return out;
        }
        let used = tracks.iter().flat_map(|(_, t)| &t.loops);
        let last = used.map(|l| l.slot + 2).max().unwrap_or(0);
        let making = self.now.values().filter_map(|n| n.slot.max(n.next_slot));
        let most = last.max(making.map(|s| s + 2).max().unwrap_or(0));
        let slots = most.clamp(SLOTS_SHOWN, applause_model::looper::SLOTS);

        egui::ScrollArea::both()
            .id_salt("looper-grid")
            .auto_shrink(false)
            .show(ui, |ui| {
                let room = ui.available_size();
                let across = (room.x - HEAD_W - 12.0) / slots as f32 - GAP;
                let w = across.clamp(*CELL_W.start(), *CELL_W.end());
                // As tall as there is room for, so a few tracks are large.
                let down = (room.y - SCENE_H - 34.0) / tracks.len() as f32 - GAP;
                let h = down.clamp(*CELL_H.start(), *CELL_H.end());
                let size = vec2(w, h);
                self.scenes(ui, slots, w, &mut out);
                for (row, t) in &tracks {
                    self.row(ui, *row, t, slots, size, meters, &mut out);
                }
                self.more(ui, &mut out);
            });
        out
    }

    /// The tracks that can have loops, each with how far down it is.
    fn rows(&self) -> impl Iterator<Item = (usize, &Track)> {
        let all = self.doc.tracks.iter();
        all.filter(|t| t.kind != TrackKind::Bus).enumerate()
    }

    // --- the bar along the top ------------------------------------------------

    fn header(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let size = vec2(ui.available_width(), HEADER_H);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let ui = &mut right;
        let (label, tip) = match self.detached {
            true => ("Dock", "Put the looper back under the arrangement"),
            false => ("Pop Out", "Move the looper into a window of its own"),
        };
        if ui.small_button(label).on_hover_text(tip).clicked() {
            out.push(Intent::act("view.detach-looper"));
        }
        ui.separator();
        let mut verb = |ui: &mut Ui, label: &str, on: bool, tip: &str, ask: LoopAsk| {
            let button = ui.add_enabled(on, egui::Button::new(label));
            if button.on_hover_text(tip).clicked() {
                out.push(ask.into());
            }
        };
        let busy = self.clock.running;
        let tip = "Stop every loop on the next line";
        verb(ui, "Stop All", busy, tip, LoopAsk::Stop(None));
        let tip = "Let everything die away";
        verb(ui, "Fade", busy, tip, LoopAsk::Fade(None));
        let tip = "Write what is playing on the timeline, at the playhead: one lap of the longest loop, and the others as often as they go into it";
        verb(ui, "Put at Playhead", busy, tip, LoopAsk::PutPlaying);
        let tip = "Write everything the looper did while the song was rolling on the timeline, where it did it. Only the timeline is in a bounce.";
        let capture = egui::Button::new("Capture").fill(match self.played {
            true => theme::arm_on().gamma_multiply(0.55),
            false => ui.visuals().widgets.inactive.weak_bg_fill,
        });
        let capture = ui.add_enabled(self.played, capture);
        if capture.on_hover_text(tip).clicked() {
            out.push(LoopAsk::Capture.into());
        }

        let mut left = right.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let ui = &mut left;
        self.clock(ui, rect.height());
        ui.add_space(6.0);
        self.settings(ui, out);
    }

    /// What beat of the bar it is, to be read from across a room.
    fn clock(&self, ui: &mut Ui, h: f32) {
        let (clock, beats) = (
            &self.clock,
            (self.clock.bar / self.clock.unit.max(0.01)).round(),
        );
        let lamps = (beats as usize).clamp(1, 12);
        let pitch = (64.0 / lamps as f32).min(15.0);
        let (rect, resp) =
            ui.allocate_exact_size(vec2(pitch * lamps as f32 + 34.0, h), Sense::hover());
        let into = (clock.beat - clock.line) / clock.unit.max(0.01);
        let at = (into.max(0.0) as usize).min(lamps - 1);
        let p = ui.painter();
        for i in 0..lamps {
            let c = pos2(rect.min.x + pitch * (i as f32 + 0.5), rect.center().y);
            let r = pitch * 0.36;
            match clock.running && i == at {
                true if i == 0 => p.circle_filled(c, r + 1.0, theme::playhead()),
                true => p.circle_filled(c, r, theme::text()),
                false => p.circle_stroke(c, r, Stroke::new(1.0, theme::text_dim())),
            };
        }
        let text = match (clock.running, clock.counting) {
            (false, _) => "-".to_string(),
            (true, true) => format!("{}", lamps - at),
            (true, false) => format!("{}", at + 1),
        };
        let color = match (clock.running, clock.counting) {
            (_, true) => theme::arm_on(),
            (true, _) => theme::text(),
            _ => theme::text_dim(),
        };
        let font = FontId::proportional(26.0);
        p.text(
            rect.right_center() - vec2(4.0, 0.0),
            Align2::RIGHT_CENTER,
            &text,
            font,
            color,
        );
        resp.on_hover_text("The beat of the bar the loops are on");
    }

    fn settings(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let mut prefs = self.prefs;
        let dim = |s: &str| egui::RichText::new(s).color(theme::text_dim());
        ui.label(dim("Start on"));
        for (on, label, tip) in [
            (
                LaunchOn::Bar,
                "Bar",
                "Everything asked for waits for the next bar line",
            ),
            (
                LaunchOn::Beat,
                "Beat",
                "Everything asked for waits for the next beat",
            ),
            (LaunchOn::Now, "Now", "Everything happens at once"),
        ] {
            let picked = ui.selectable_label(prefs.launch == on, label);
            if picked.on_hover_text(tip).clicked() {
                prefs.launch = on;
            }
        }
        ui.add_space(6.0);
        ui.label(dim("Length"));
        let length = |bars: u32| match bars {
            0 if self.sets_tempo => "Sets the Tempo".to_string(),
            0 => "Until Pressed".to_string(),
            1 => "1 Bar".to_string(),
            n => format!("{n} Bars"),
        };
        egui::ComboBox::from_id_salt("looper-length")
            .selected_text(length(prefs.bars))
            .width(104.0)
            .show_ui(ui, |ui| {
                for bars in [0, 1, 2, 4, 8, 16] {
                    ui.selectable_value(&mut prefs.bars, bars, length(bars));
                }
            })
            .response
            .on_hover_text(match self.sets_tempo {
                true => "The song is empty, so the first loop says how fast it is and is as long as it was played. Choose a length to play to the tempo there is instead.",
                false => "How long a new loop is: until the button is pressed again, to the next line, or so many bars and then it plays by itself",
            });
        ui.add_space(6.0);
        let menu = egui::containers::menu::MenuConfig::default()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::new("Set Up")
            .config(menu)
            .ui(ui, |ui| self.more_settings(ui, &mut prefs, out));
        if prefs != self.prefs {
            let looper = prefs;
            out.push(Intent::Prefs(PrefsCommand::SetLooper { looper }));
        }
    }

    fn more_settings(&self, ui: &mut Ui, prefs: &mut LooperPrefs, out: &mut Vec<Intent>) {
        ui.set_min_width(290.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        boxed(ui);
        ui.checkbox(
            &mut prefs.then_overdub,
            "Go on to overdub when a loop closes",
        );
        ui.checkbox(&mut prefs.run_on, "Loops go on when the song stops");
        ui.checkbox(&mut prefs.monitor, "Hear the input while recording");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Put notes on the grid");
            let named = |grid: Option<MusicalTime>| grid.map_or("As Played".into(), label);
            let beat = SIZES.iter().filter(|s| **s <= MusicalTime::BEAT);
            let grids = beat.flat_map(|s| [Feel::Straight, Feel::Triplet].map(|f| f.of_straight(*s)));
            egui::ComboBox::from_id_salt("looper-grid-size")
                .selected_text(named(prefs.quantize))
                .show_ui(ui, |ui| {
                    for grid in std::iter::once(None).chain(grids.map(Some)) {
                        ui.selectable_value(&mut prefs.quantize, grid, named(grid));
                    }
                });
        });
        ui.horizontal(|ui| {
            let mut kept = prefs.feedback * 100.0;
            ui.label("Older layers keep");
            let field = egui::DragValue::new(&mut kept).range(0.0..=100.0).suffix(" %");
            let tip = "How much of what is there already is left after a lap of overdubbing. At less than all of it old layers die away as new ones are played.";
            if ui.add(field).on_hover_text(tip).changed() {
                prefs.feedback = kept / 100.0;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Fade over");
            ui.add(
                egui::DragValue::new(&mut prefs.fade_beats)
                    .range(1..=64)
                    .suffix(" beats"),
            );
        });
        ui.separator();
        ui.label("Recordings arrive late by");
        let figure = self.delay.figure(ui);
        let notes = self.delay.notes(ui);
        let asked = figure.into_iter().chain(notes);
        out.extend(asked.map(|a| Intent::Looper(Ask::Delay(a))));
        if !self.pads.is_empty() {
            ui.separator();
            ui.label(egui::RichText::new("Keys, pads and foot switches").color(theme::text_dim()));
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .show(ui, |ui| {
                    for pad in self.pads {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}: {}", pad.press, self.called(&pad.does)));
                            if ui.small_button("Forget").clicked() {
                                out.push(Intent::Looper(Ask::Unteach(pad.does.clone())));
                            }
                        });
                    }
                });
        }
        ui.separator();
        ui.label(egui::RichText::new("Teach a pad or a foot switch").color(theme::text_dim()));
        for (id, title) in TAUGHT {
            let does = Does::Action(id.to_string());
            let waiting = self.teaching == Some(&does);
            if ui.selectable_label(waiting, *title).clicked() {
                out.push(Intent::Looper(Ask::Teach((!waiting).then_some(does))));
            }
        }
    }

    /// A bar of the meter the loops are in, in beats.
    fn bar(&self) -> f64 {
        self.clock.bar.max(0.25)
    }

    /// What a pad does, in words.
    fn called(&self, does: &Does) -> String {
        called(does, self.doc, self.registry)
    }

    // --- the grid -------------------------------------------------------------

    fn nothing(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            let text = "A loop belongs to a track, and goes through its instrument, its effects and its fader.";
            ui.label(egui::RichText::new(text).color(theme::text_dim()));
        });
        self.more(ui, out);
    }

    fn more(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            for (label, id, tip) in [
                (
                    "+ Audio Track",
                    "track.add-audio",
                    "Another track to record loops on, from an input",
                ),
                (
                    "+ MIDI Track",
                    "track.add-midi",
                    "Another track to play loops on, from the keys",
                ),
            ] {
                if ui.button(label).on_hover_text(tip).clicked() {
                    out.push(Intent::act(id));
                }
            }
        });
    }

    /// The buttons that start a row of slots together, one over each column.
    fn scenes(&self, ui: &mut Ui, slots: usize, w: f32, out: &mut Vec<Intent>) {
        let size = vec2(HEAD_W + (w + GAP) * slots as f32, SCENE_H);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        for slot in 0..slots {
            let x = rect.min.x + HEAD_W + (w + GAP) * slot as f32;
            let r = Rect::from_min_size(pos2(x, rect.min.y), vec2(w, SCENE_H - 2.0));
            let any = self.rows().any(|(_, t)| t.loop_in(slot).is_some());
            let sense = if any { Sense::click() } else { Sense::hover() };
            let resp = ui.interact(r, scene_id(slot), sense);
            let label = format!("Scene {}", slot + 1);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, any, format!("Play {label}"))
            });
            let color = match (any, resp.hovered()) {
                (true, true) => theme::text(),
                (true, false) => theme::text().gamma_multiply(0.8),
                _ => theme::text_dim().gamma_multiply(0.6),
            };
            let p = ui.painter();
            if any {
                p.rect_filled(r, 2.0, ui.visuals().widgets.inactive.weak_bg_fill);
                cell::sign(
                    p,
                    r.left_center() + vec2(10.0, 0.0),
                    4.5,
                    DeckState::Playing,
                    color,
                );
            }
            let font = FontId::proportional(11.5);
            p.text(
                r.left_center() + vec2(20.0, 0.0),
                Align2::LEFT_CENTER,
                &label,
                font,
                color,
            );
            let does = Does::Scene(slot);
            if resp.clicked() {
                match ui.input(|i| i.modifiers.command) {
                    true => out.push(Intent::Looper(Ask::Teach(Some(does.clone())))),
                    false => out.push(LoopAsk::Scene(slot).into()),
                }
            }
            resp.on_hover_text(
                "Play every loop in this column together, and stop the tracks that have none in it",
            )
            .context_menu(|ui| self.teach(ui, does, out));
        }
    }

    /// The row in a menu that binds a pad to something, and the one that lets
    /// it go.
    fn teach(&self, ui: &mut Ui, does: Does, out: &mut Vec<Intent>) {
        if ui.button("Teach a Pad…").on_hover_text(TEACH).clicked() {
            out.push(Intent::Looper(Ask::Teach(Some(does.clone()))));
            ui.close();
        }
        let mut pads = self.pads.iter().filter(|p| p.does == does);
        if let Some(pad) = pads.next() {
            if ui.button(format!("Forget {}", pad.press)).clicked() {
                out.push(Intent::Looper(Ask::Unteach(does)));
                ui.close();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        ui: &mut Ui,
        row: usize,
        t: &Track,
        slots: usize,
        size: egui::Vec2,
        meters: &crate::meter::Meters,
        out: &mut Vec<Intent>,
    ) {
        let all = vec2(HEAD_W + (size.x + GAP) * slots as f32, size.y);
        let (rect, _) = ui.allocate_exact_size(all, Sense::hover());
        ui.add_space(GAP - ui.spacing().item_spacing.y);
        // A song of fifty tracks is not drawn down to the last of them.
        if !ui.is_rect_visible(rect) {
            return;
        }
        let head = Rect::from_min_size(rect.min, vec2(HEAD_W - 6.0, size.y));
        self.head(ui, t, head, meters, out);
        for slot in 0..slots {
            let x = rect.min.x + HEAD_W + (size.x + GAP) * slot as f32;
            let r = Rect::from_min_size(pos2(x, rect.min.y), size);
            if ui.is_rect_visible(r) {
                self.cell(ui, (row, slot), t, r, out);
            }
        }
    }

    /// A track's name, and what is about the whole of it.
    fn head(
        &self,
        ui: &mut Ui,
        t: &Track,
        r: Rect,
        meters: &crate::meter::Meters,
        out: &mut Vec<Intent>,
    ) {
        let now = self.now.get(&t.id).copied().unwrap_or_default();
        let lead = self.sel.track() == Some(t.id);
        let resp = ui.interact(
            r,
            egui::Id::new(("looper-head", t.id.get())),
            Sense::click(),
        );
        if resp.clicked() {
            out.extend(self.look(t.id, None));
        }
        let p = ui.painter();
        p.rect_filled(
            r,
            3.0,
            if lead {
                theme::row_focus()
            } else {
                theme::row()
            },
        );
        let strip = Rect::from_min_size(r.min, vec2(4.0, r.height()));
        let own = theme::clip_body(t.colour, t.kind == TrackKind::Audio, false);
        p.rect_filled(strip, 2.0, own);
        let color = cell::tint(now.state, now.muted);
        let on = now.state != DeckState::Idle;
        let sign = r.min + vec2(17.0, 14.0);
        cell::sign(
            p,
            sign,
            6.0,
            now.state,
            if on { color } else { theme::text_dim() },
        );
        p.text(
            r.min + vec2(30.0, 14.0),
            Align2::LEFT_CENTER,
            theme::elide(&t.name, 17),
            FontId::proportional(13.5),
            theme::text(),
        );

        // The buttons: the loop's, and then the track's.
        let button = |i: f32, w: f32| {
            let at = pos2(r.min.x + 10.0 + i, r.min.y + 26.0);
            Rect::from_min_size(at, vec2(w, 18.0))
        };
        let chip = |ui: &Ui, rect: Rect, called: &str, label: &str, on: Option<Color32>| {
            let id = egui::Id::new(("looper-chip", t.id.get(), called.to_string()));
            let resp = ui.interact(rect, id, Sense::click());
            let name = format!("{called} {}", t.name);
            resp.widget_info(|| {
                let kind = egui::WidgetType::Button;
                egui::WidgetInfo::selected(kind, true, on.is_some(), &name)
            });
            let p = ui.painter();
            let rest = match resp.hovered() {
                true => ui.visuals().widgets.hovered.weak_bg_fill,
                false => ui.visuals().widgets.inactive.weak_bg_fill,
            };
            p.rect_filled(rect, 3.0, on.unwrap_or(rest));
            let ink = if on.is_some() {
                theme::void()
            } else {
                theme::text()
            };
            match label {
                "" => cell::sign(p, rect.center(), 4.5, DeckState::Idle, ink),
                "+" => cell::sign(p, rect.center(), 6.0, DeckState::Dubbing, ink),
                _ => {
                    let font = FontId::proportional(11.5);
                    p.text(rect.center(), Align2::CENTER_CENTER, label, font, ink);
                }
            }
            resp
        };
        let stop = chip(ui, button(0.0, 24.0), "Stop the loop on", "", None);
        if stop
            .on_hover_text("Stop this track's loop on the next line")
            .clicked()
        {
            out.push(LoopAsk::Stop(Some(t.id)).into());
        }
        let dubbing = (now.state == DeckState::Dubbing).then(|| cell::tint(now.state, false));
        let dub = chip(ui, button(27.0, 24.0), "Overdub", "+", dubbing);
        if dub
            .on_hover_text("Record on top of what is playing, or stop recording")
            .clicked()
        {
            out.push(LoopAsk::Overdub(t.id).into());
        }
        let muted = now.muted.then(theme::mute_on);
        let mute = chip(ui, button(54.0, 40.0), "Mute the loop on", "Mute", muted);
        let tip = "Silence the loop and let it go on round. The track itself is not muted.";
        if mute.on_hover_text(tip).clicked() {
            out.push(LoopAsk::Mute(t.id).into());
        }
        let solo = chip(
            ui,
            button(97.0, 22.0),
            "Solo",
            "S",
            t.solo.then(theme::solo_on),
        );
        if solo.on_hover_text("Hear only this track").clicked() {
            let (id, solo) = (t.id, !t.solo);
            out.push(Intent::Command(vec![
                TrackCommand::SetSolo { id, solo }.into()
            ]));
        }
        // Its fader, with its meter under it.
        let controls = Controls {
            doc: self.doc,
            sel: self.sel,
            playhead: self.playhead,
            shown: None,
        };
        let bar = Rect::from_min_size(pos2(r.min.x + 10.0, r.max.y - 12.0), vec2(142.0, 6.0));
        let id = egui::Id::new(("looper-gain", t.id.get()));
        out.extend(controls.gain(ui, t, bar, id, Along::Right, "Looper gain", None));
        if let Some(b) = meters.get(t.id).filter(|_| r.height() > 64.0) {
            let slim = bar.translate(vec2(0.0, -8.0));
            let travel = crate::mixer::db_to_travel;
            crate::meter::draw_slim(ui.painter(), slim, b, Along::Right, travel);
        }
    }

    /// Turn the cursor to a track, and a slot of it.
    fn look(&self, track: TrackId, slot: Option<usize>) -> Vec<Intent> {
        let mut edits = Vec::new();
        if !self.focused {
            edits.push(Edit::Focus(Focus::Panel(LOOPER)));
        }
        if self.sel.track() != Some(track) {
            let mut sel = self.sel.clone();
            sel.select_track(track);
            edits.push(Edit::Selection(sel));
        }
        edits.extend(slot.filter(|s| *s != self.slot).map(Edit::Slot));
        match edits.is_empty() {
            true => Vec::new(),
            false => vec![Intent::Cursor(edits)],
        }
    }

    /// A slot: what is in it, what it is doing, and what can be done to it.
    fn cell(
        &self,
        ui: &mut Ui,
        (row, slot): (usize, usize),
        t: &Track,
        r: Rect,
        out: &mut Vec<Intent>,
    ) {
        let track = t.id;
        let resp = ui.interact(r, cell_id(track, slot), Sense::click_and_drag());
        let item = t.loop_in(slot);
        let now = self.now.get(&track).copied().unwrap_or_default();
        let cell = cell::Cell::of(self, t, slot, now);
        resp.widget_info(|| {
            let name = format!("Slot {} of {}: {}", slot + 1, t.name, cell.says());
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name)
        });
        carry::remember(ui, r, track, slot);
        let cursor = self.sel.track() == Some(track) && self.slot == slot;
        cell.draw(ui, r, &resp, cursor.then_some(self.focused));

        let does = Does::Slot(row, slot);
        if self.teaching == Some(&does) {
            let pulse = Stroke::new(2.0, theme::selected());
            ui.painter()
                .rect_stroke(r.shrink(1.0), 4.0, pulse, StrokeKind::Inside);
        }
        // What can be picked up has to wait for the button to come up again; an
        // empty slot need not, and its time is the one that matters.
        let pressed = match item {
            Some(_) => resp.clicked(),
            None => {
                let down = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
                down && resp.contains_pointer()
            }
        };
        if pressed {
            out.extend(self.look(track, Some(slot)));
            out.push(LoopAsk::Press { track, slot }.into());
        }
        if resp.secondary_clicked() {
            out.extend(self.look(track, Some(slot)));
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|i| (i.pointer.press_origin(), i.modifiers.alt));
            let lifted = from.0.and_then(|p| cell::lift(&cell, r, p, from.1));
            if let Some(it) = lifted {
                egui::DragAndDrop::set_payload(ui.ctx(), it);
            }
        }
        if let Some(it) = carry::dragging(ui.ctx()).filter(|_| resp.dragged()) {
            crate::sidebar::carry(ui, resp.id, &it.name);
        }
        out.extend(carry::onto_slot(ui, r, t, slot));
        self.cell_menu(&resp, t, slot, now, does, out);
    }

    fn cell_menu(
        &self,
        resp: &Response,
        t: &Track,
        slot: usize,
        now: LoopNow,
        does: Does,
        out: &mut Vec<Intent>,
    ) {
        let stay = egui::PopupCloseBehavior::CloseOnClickOutside;
        let popup = egui::Popup::context_menu(resp).close_behavior(stay);
        popup.show(|ui| {
            ui.set_min_width(210.0);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            cell::menu(self, ui, t, slot, now, out);
            ui.separator();
            self.teach(ui, does, out);
        });
    }
}

/// In a menu a button is a bare word, and a number to drag would be taken for
/// one: give them back their boxes.
fn boxed(ui: &mut Ui) {
    let quiet = &mut ui.visuals_mut().widgets.inactive;
    quiet.weak_bg_fill = theme::grid_bar();
}

/// What a pad does, in words.
pub fn called(does: &Does, doc: &Document, registry: &Registry) -> String {
    match does {
        Does::Slot(row, slot) => {
            let mut rows = doc.tracks.iter().filter(|t| t.kind != TrackKind::Bus);
            match rows.nth(*row) {
                Some(t) => format!("slot {} of {}", slot + 1, t.name),
                None => format!("slot {} of track {}", slot + 1, row + 1),
            }
        }
        Does::Scene(slot) => format!("scene {}", slot + 1),
        Does::Section(i) => match applause_edit::ops::sections::sections(doc).get(*i) {
            Some(s) if !s.name.is_empty() => format!("section {}, {}", i + 1, s.name),
            _ => format!("section {}", i + 1),
        },
        Does::Action(id) => match TAUGHT.iter().find(|t| t.0 == id) {
            Some((_, title)) => title.to_string(),
            None => registry.get(id).map_or(id.clone(), |a| a.title.trim_end_matches('…').to_string()),
        },
    }
}

/// So many beats, in the bars of the song if they are whole ones.
pub fn length(beats: f64, bar: f64) -> String {
    let bars = beats / bar.max(0.01);
    let plural = |n: f64, one: &str| match (n - 1.0).abs() < 1e-6 {
        true => format!("1 {one}"),
        false => format!("{} {one}s", n),
    };
    match (bars - bars.round()).abs() < 1e-6 && bars >= 1.0 {
        true => plural(bars.round(), "bar"),
        false => plural((beats * 100.0).round() / 100.0, "beat"),
    }
}

// Widget ids, absolute, so a test can find a control by asking where it is.

pub fn cell_id(track: TrackId, slot: usize) -> egui::Id {
    egui::Id::new(("looper-cell", track.get(), slot))
}

pub fn scene_id(slot: usize) -> egui::Id {
    egui::Id::new(("looper-scene", slot))
}
