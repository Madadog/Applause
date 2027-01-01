//! **LFOs and macros, all of them next to each other**: the panel under the
//! arrangement, and the rows for them in the menu of whatever can be moved.
//!
//! A card for each: what it is like on the left, what it moves on the right. Giving
//! it something is the other way round, a right-click on the knob that is to move
//! ("Move With", [`menu`]), or a button here for the last control touched.
//!
//! What they do is [`applause_model::movers`].

use std::collections::BTreeMap;

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};

use applause_edit::ops::movers;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::document::{Command, Document};
use applause_model::ids::{LaneId, MoverId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::movers::{Lfo, LfoShape, Mover, MoverCommand, MoverKind, Turn, HZ};
use applause_session::moved::Moving;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::faces::controls::{angle, arc, dial};
use crate::intent::{self, Intent};
use crate::theme;

/// How tall the panel is when it is first opened, and the least it is of use.
pub const PANEL_H: f32 = 186.0;
pub const MIN_PANEL_H: f32 = 120.0;

const CARD_H: f32 = 150.0;
/// How much of a card says what it is like, of an LFO and of a macro, and how much
/// what it moves.
const LEFT_W: (f32, f32) = (196.0, 124.0);
const RIGHT_W: f32 = 208.0;
const KNOB: egui::Vec2 = vec2(56.0, 60.0);
/// How far the pointer travels from one end of a knob to the other, and how much
/// slower with Shift.
const TURN: f32 = 170.0;
const FINE: f32 = 0.12;

/// What moves a control: one there is, or a new one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    Old(MoverId),
    Lfo,
    Macro,
}

/// The rows of a control's menu that have an LFO or a macro move it.
pub fn menu(ui: &mut Ui, doc: &Document, track: TrackId, target: AutomationTarget) -> Option<Intent> {
    let lane = doc.track(track).and_then(|t| t.lanes.iter().find(|l| l.target == target));
    let on = |m: &Mover| lane.is_some_and(|l| l.moves.iter().any(|own| own.by == m.id));
    let mut out = None;
    ui.menu_button("Move With", |ui| {
        for m in doc.movers().iter().filter(|m| movers::can(m, target)) {
            if ui.selectable_label(on(m), &m.name).clicked() {
                out = Some(match lane.filter(|_| on(m)) {
                    Some(lane) => Intent::Command(vec![movers::take(track, lane, m.id)]),
                    None => Intent::Move(track, target, By::Old(m.id)),
                });
                ui.close();
            }
        }
        if !doc.movers().is_empty() {
            ui.separator();
        }
        for (name, by) in [("New LFO", By::Lfo), ("New Macro Knob", By::Macro)] {
            if ui.button(name).clicked() {
                out = Some(Intent::Move(track, target, by));
                ui.close();
            }
        }
    });
    out
}

/// Everything the panel draws from.
pub struct Live<'a> {
    pub doc: &'a Document,
    /// What the parameters that have lanes are called.
    pub names: &'a BTreeMap<LaneId, String>,
    /// The control that was touched last, and its name.
    pub touched: Option<(TrackId, AutomationTarget, String)>,
    pub playhead: MusicalTime,
}

/// The name that is being typed, and whether its field has been drawn.
#[derive(Clone)]
struct Typing(MoverId, String, bool);

fn typing() -> egui::Id {
    egui::Id::new("naming a mover")
}

impl Live<'_> {
    pub fn show(&self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        let moving = Moving::of(self.doc);
        egui::ScrollArea::both()
            .id_salt("modulation")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for m in self.doc.movers() {
                        self.card(ui, &moving, m, &mut out);
                    }
                    self.more(ui, &mut out);
                });
            });
        out
    }

    /// The buttons after the last card, and with none what this is for.
    fn more(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        ui.vertical(|ui| {
            ui.add_space(6.0);
            for (name, verb, tip) in [
                ("+ LFO", "modulation.add-lfo", "A shape that goes round and round, in time with the song or at its own speed"),
                ("+ Macro", "modulation.add-macro", "One knob for as many others as you like"),
            ] {
                let button = egui::Button::new(name).min_size(vec2(82.0, 24.0));
                if ui.add(button).on_hover_text(tip).clicked() {
                    out.push(Intent::act(verb));
                }
            }
            if self.doc.movers().is_empty() {
                ui.add_space(6.0);
                let text = "An LFO or a macro moves any fader, send or plugin knob in the project, and as many at once as you like. \
                            Right-click a knob and choose Move With, or add one here and give it the control you touched last.";
                let text = RichText::new(text).color(theme::text_dim());
                ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Wrap));
            }
        });
    }

    fn card(&self, ui: &mut Ui, moving: &Moving<'_>, m: &Mover, out: &mut Vec<Intent>) {
        let left_w = match m.kind {
            MoverKind::Lfo(_) => LEFT_W.0,
            MoverKind::Macro => LEFT_W.1,
        };
        let (rect, _) = ui.allocate_exact_size(vec2(left_w + RIGHT_W, CARD_H), Sense::hover());
        let p = ui.painter();
        p.rect(rect, 4.0, theme::slot(), Stroke::new(1.0, theme::grid_bar()), StrokeKind::Inside);
        let inner = rect.shrink(8.0);
        let (left, right) = inner.split_left_right_at_x(inner.min.x + left_w);
        let id = egui::Id::new(("mover", m.id));
        let part = |ui: &mut Ui, rect: Rect, what: &str| {
            let down = egui::Layout::top_down(egui::Align::Min);
            ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id.with(what)).layout(down))
        };
        self.head(&mut part(ui, left.with_max_y(left.min.y + 20.0), "head"), m, out);
        let x = match m.kind {
            MoverKind::Lfo(_) => left.max.x - KNOB.x - 6.0,
            MoverKind::Macro => left.center().x - KNOB.x * 0.5 - 4.0,
        };
        let knob = Rect::from_min_size(pos2(x, left.min.y + 24.0), KNOB);
        self.knob(ui, knob, id.with("value"), moving, m, out);
        if let MoverKind::Lfo(lfo) = &m.kind {
            let picture = Rect::from_min_max(pos2(left.min.x, knob.min.y + 4.0), pos2(knob.min.x - 6.0, knob.max.y - 4.0));
            self.picture(ui, picture, moving, m, lfo);
            let below = left.with_min_y(knob.max.y + 6.0);
            self.shape(&mut part(ui, below, "shape"), m, *lfo, out);
        }
        let p = ui.painter();
        p.vline(right.min.x, right.y_range(), Stroke::new(1.0, theme::grid_bar()));
        let right = right.with_min_x(right.min.x + 8.0);
        self.moved(&mut part(ui, right, "moved"), m, out);
    }

    // --- what it is like --------------------------------------------------------

    fn head(&self, ui: &mut Ui, m: &Mover, out: &mut Vec<Intent>) {
        let rename = |ui: &Ui| ui.data_mut(|d| d.insert_temp(typing(), Typing(m.id, m.name.clone(), false)));
        ui.horizontal_centered(|ui| {
            let now = ui.data(|d| d.get_temp::<Typing>(typing())).filter(|t| t.0 == m.id);
            if let Some(Typing(id, mut text, seen)) = now {
                let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(112.0));
                if !seen {
                    field.request_focus();
                }
                let left = seen && field.lost_focus();
                let kept = !ui.input(|i| i.key_pressed(egui::Key::Escape));
                ui.data_mut(|d| match left {
                    true => d.remove::<Typing>(typing()),
                    false => {
                        d.insert_temp(typing(), Typing(id, text.clone(), true));
                    }
                });
                let name = text.trim();
                if left && kept && !name.is_empty() && name != m.name {
                    out.push(Intent::Command(vec![MoverCommand::Rename { id, name: name.into() }.into()]));
                }
            } else {
                let name = RichText::new(theme::elide(&m.name, 20)).strong();
                let name = ui.add(egui::Label::new(name).selectable(false).sense(Sense::click()));
                if name.on_hover_text("Double-click to rename").twice() {
                    rename(ui);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let menu = ui.menu_button("…", |ui| {
                    if ui.button("Rename").clicked() {
                        rename(ui);
                        ui.close();
                    }
                    self.value_rows(ui, m, out);
                    ui.separator();
                    if ui.button("Remove").clicked() {
                        out.push(Intent::Command(movers::remove(self.doc, m.id)));
                        ui.close();
                    }
                });
                crate::a11y::button(&menu.response, format!("{} menu", m.name));
            });
        });
    }

    /// The menu of a mover's own number, which is a control like any other.
    fn value_rows(&self, ui: &mut Ui, m: &Mover, out: &mut Vec<Intent>) {
        let (track, target) = (TrackId::MASTER, AutomationTarget::Mover { mover: m.id });
        let automate = match applause_edit::ops::lanes::on(self.doc, track, target) {
            Some(_) => "Show Automation",
            None => "Automate",
        };
        if ui.button(automate).clicked() {
            out.push(Intent::Automate(track, target));
            ui.close();
        }
        out.extend(menu(ui, self.doc, track, target));
        if ui.button("Learn MIDI CC").clicked() {
            out.push(Intent::Learn(Some(applause_edit::learn::Arm::on(track, target))));
            ui.close();
        }
        let bound = self.doc.cc_bindings.iter().find(|b| b.target == target);
        if let Some(cc) = bound.map(|b| b.cc) {
            if ui.button(format!("Forget CC {cc}")).clicked() {
                out.push(Intent::Command(vec![LearnCommand::ClearCcBinding { cc }.into()]));
                ui.close();
            }
        }
    }

    fn knob(&self, ui: &mut Ui, rect: Rect, id: egui::Id, moving: &Moving<'_>, m: &Mover, out: &mut Vec<Intent>) {
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let (name, rest) = match m.kind {
            MoverKind::Macro => ("Value", 0.0),
            MoverKind::Lfo(_) => ("Amount", 1.0),
        };
        let target = AutomationTarget::Mover { mover: m.id };
        let (value, driven) = crate::strip::reads(&self.doc.master.strip, target, self.playhead);
        let value = f64::from(value);
        crate::a11y::slider(&resp, format!("{name} {}", m.name), value);
        let set = |value: f64| -> Command { MoverCommand::SetValue { id: m.id, value: value.clamp(0.0, 1.0) }.into() };

        resp.context_menu(|ui| {
            if ui.button(format!("Reset to {:.0} %", rest * 100.0)).clicked() {
                out.push(Intent::Command(vec![set(rest)]));
                ui.close();
            }
            ui.separator();
            self.value_rows(ui, m, out);
        });
        let began = id.with("began");
        if resp.twice() {
            out.push(Intent::Command(vec![set(rest)]));
            intent::end_drag(ui, id);
        } else {
            if resp.drag_started() {
                ui.data_mut(|d| d.insert_temp(began, value));
            }
            if resp.dragged() {
                let (by, fine) = ui.input(|i| (i.pointer.delta(), i.modifiers.shift));
                let speed = if fine { FINE } else { 1.0 };
                let was: f64 = ui.data(|d| d.get_temp(began)).unwrap_or(value);
                let now = (was + f64::from((by.x - by.y) / TURN * speed)).clamp(0.0, 1.0);
                ui.data_mut(|d| d.insert_temp(began, now));
                out.extend(intent::drag(ui, &resp, id, |_| set(now)));
            } else {
                out.extend(intent::drag(ui, &resp, id, |_| set(value)));
            }
        }

        let p = ui.painter();
        p.text(rect.center_top(), Align2::CENTER_TOP, name, FontId::proportional(10.0), theme::text_dim());
        let (centre, radius) = dial(rect);
        let accent = match driven {
            true => theme::lane_curve(),
            false => theme::clip_midi(),
        };
        let at = angle(value as f32);
        p.add(arc(centre, radius, angle(0.0), angle(1.0), Stroke::new(3.0, theme::grid_bar())));
        if value > 0.0 {
            p.add(arc(centre, radius, angle(0.0), at, Stroke::new(3.0, accent)));
        }
        let face = match resp.hovered() || resp.dragged() {
            true => theme::row_focus(),
            false => theme::void(),
        };
        p.circle(centre, radius - 4.0, face, Stroke::new(1.0, theme::grid_bar()));
        let hand = vec2(at.sin(), -at.cos());
        p.line_segment([centre + hand * 4.5, centre + hand * (radius - 5.0)], Stroke::new(2.0, theme::text()));
        // Where something else has moved it to.
        let stands = moving.stands(m, self.playhead) as f32;
        if (f64::from(stands) - value).abs() > 1e-3 {
            let to = angle(stands);
            p.circle_filled(centre + vec2(to.sin(), -to.cos()) * radius, 3.0, theme::lane_curve());
        }
        let text = format!("{:.0} %", value * 100.0);
        p.text(rect.center_bottom(), Align2::CENTER_BOTTOM, text, FontId::proportional(10.5), theme::text());
        resp.on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text("Drag, slower with Shift; double-click to reset; right-click to automate it or learn a knob for it");
    }

    /// A turn of it, as high as there is of it, and where it is now.
    fn picture(&self, ui: &Ui, rect: Rect, moving: &Moving<'_>, m: &Mover, lfo: &Lfo) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, theme::void());
        let mid = rect.center().y;
        p.hline(rect.x_range(), mid, Stroke::new(1.0, theme::grid_bar()));
        let turns = moving.turns(lfo, self.playhead);
        // The random ones are another shape each time round.
        let (from, amount) = (turns.floor(), moving.stands(m, self.playhead));
        let high = (rect.height() * 0.5 - 5.0) * amount as f32;
        let y = |turn: f64| mid - lfo.at(turn, m.id.get()) as f32 * high;
        let n = rect.width() as usize;
        let at = |u: f64| pos2(rect.min.x + rect.width() * u as f32, y(from + u));
        // Just short of the end, where the next turn has not begun.
        let line = (0..=n).map(|k| at((k as f64 / n as f64).min(0.9999))).collect();
        p.add(egui::Shape::line(line, Stroke::new(1.5, theme::clip_midi())));
        p.circle_filled(at(turns - from), 3.5, theme::playhead());
    }

    fn shape(&self, ui: &mut Ui, m: &Mover, lfo: Lfo, out: &mut Vec<Intent>) {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let set = |lfo: Lfo| -> Command { MoverCommand::SetKind { id: m.id, kind: MoverKind::Lfo(lfo) }.into() };
        let bar = self.doc.tempo.ticks_per_bar(MusicalTime::ZERO);
        ui.horizontal(|ui| {
            let menu = ui.menu_button(lfo.shape.name(), |ui| {
                for shape in LfoShape::ALL {
                    if ui.selectable_label(shape == lfo.shape, shape.name()).clicked() {
                        out.push(Intent::Command(vec![set(Lfo { shape, ..lfo })]));
                        ui.close();
                    }
                }
            });
            menu.response.on_hover_text("The shape of it");
            let menu = ui.menu_button(said(lfo.turn, bar), |ui| {
                for (name, len) in lengths(bar) {
                    let turn = Turn::Beats(len);
                    if ui.selectable_label(turn == lfo.turn, name).clicked() {
                        out.push(Intent::Command(vec![set(Lfo { turn, ..lfo })]));
                        ui.close();
                    }
                }
                ui.separator();
                let free = matches!(lfo.turn, Turn::Hz(_));
                if ui.selectable_label(free, "At Its Own Speed").clicked() {
                    // As fast as it is now.
                    let turn = match lfo.turn {
                        Turn::Hz(hz) => hz,
                        Turn::Beats(len) => {
                            let bpm = self.doc.tempo.bpm_at_tick(self.playhead);
                            bpm / 60.0 * MusicalTime::BEAT.0 as f64 / len.0 as f64
                        }
                    };
                    out.push(Intent::Command(vec![set(Lfo { turn: Turn::Hz(turn), ..lfo })]));
                    ui.close();
                }
            });
            menu.response.on_hover_text("How long a turn of it takes");
            if let Turn::Hz(was) = lfo.turn {
                let mut hz = was;
                let field = egui::DragValue::new(&mut hz)
                    .range(HZ.0..=HZ.1)
                    .speed(was * 0.02)
                    .max_decimals(2)
                    .suffix(" Hz")
                    .update_while_editing(false);
                let field = ui.add(field);
                turned(ui, &field, hz != was, set(Lfo { turn: Turn::Hz(hz), ..lfo }), out);
            }
        });
        ui.horizontal(|ui| {
            let was = (lfo.phase * 100.0).round();
            let mut phase = was;
            let field = egui::DragValue::new(&mut phase)
                .range(0.0..=99.0)
                .speed(0.5)
                .max_decimals(0)
                .prefix("Start ")
                .suffix(" %")
                .update_while_editing(false);
            let field = ui.add(field).on_hover_text("How far into its turn it is where the song begins");
            let to = Lfo { phase: phase / 100.0, ..lfo };
            turned(ui, &field, phase != was, set(to), out);
            let both = ui.selectable_label(lfo.one_way, "One Way");
            crate::a11y::toggle(&both, format!("One Way {}", m.name), lfo.one_way);
            if both.on_hover_text("Only go up from where a control is, and not to both sides of it").clicked() {
                out.push(Intent::Command(vec![set(Lfo { one_way: !lfo.one_way, ..lfo })]));
            }
        });
    }

    // --- what it moves ----------------------------------------------------------

    fn moved(&self, ui: &mut Ui, m: &Mover, out: &mut Vec<Intent>) {
        ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
        let touched = self.touched.as_ref().filter(|(track, target, _)| {
            let t = self.doc.track(*track);
            let lane = t.and_then(|t| t.lanes.iter().find(|l| l.target == *target));
            t.is_some() && movers::can(m, *target) && lane.is_none_or(|l| l.moves.iter().all(|own| own.by != m.id))
        });
        if let Some((track, target, name)) = touched {
            let button = ui.button(format!("+ {}", theme::elide(name, 24)));
            if button.on_hover_text("Have it move the control that was touched last").clicked() {
                out.push(Intent::Move(*track, *target, By::Old(m.id)));
            }
        }
        egui::ScrollArea::vertical().id_salt("moved").auto_shrink(false).show(ui, |ui| {
            let mut any = false;
            for (t, lane, depth) in movers::moved_by(self.doc, m.id) {
                any = true;
                let own = crate::auto::name_of(self.doc, lane, self.names);
                let name = crate::auto::label(lane.target, own.as_deref());
                let whole = match lane.target {
                    AutomationTarget::Mover { .. } => name,
                    _ => format!("{}: {name}", t.name),
                };
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(4.0, 14.0), Sense::hover());
                    let colour = t.colour.map_or(Color32::TRANSPARENT, theme::rgb);
                    ui.painter().rect_filled(dot, 1.0, colour);
                    let text = RichText::new(theme::elide(&whole, 20)).size(11.0);
                    let label = ui.add(egui::Label::new(text).selectable(false).sense(Sense::click()));
                    if label.on_hover_text(format!("{whole}\nClick to see it on its lane")).clicked() {
                        out.push(Intent::Automate(t.id, lane.target));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let gone = ui.small_button("×").on_hover_text("No longer move it");
                        crate::a11y::button(&gone, format!("No longer move {whole}"));
                        if gone.clicked() {
                            out.push(Intent::Command(vec![movers::take(t.id, lane, m.id)]));
                        }
                        self.depth(ui, (t.id, lane.id), m.id, depth, out);
                    });
                });
            }
            if !any {
                let text = match touched {
                    Some(_) => "Moves nothing yet",
                    None => "Moves nothing yet. Right-click a knob or a fader and choose Move With.",
                };
                ui.label(RichText::new(text).size(11.0).color(theme::text_dim()));
            }
        });
    }

    fn depth(&self, ui: &mut Ui, (track, lane): (TrackId, LaneId), by: MoverId, depth: f64, out: &mut Vec<Intent>) {
        let was = (depth * 1000.0).round() / 10.0;
        let mut now = was;
        let field = egui::DragValue::new(&mut now)
            .range(-100.0..=100.0)
            .speed(0.5)
            .max_decimals(1)
            .custom_formatter(|v, _| format!("{v:+.0}"))
            .suffix(" %")
            .update_while_editing(false);
        let field = ui.add(field);
        let depth = Some(now / 100.0);
        let set = AutomationCommand::SetMove { track, lane, by, depth };
        turned(ui, &field, now != was, set.into(), out);
        field.on_hover_text("How much of the control's whole travel it moves it by. Less than nothing goes the other way.");
    }
}

/// What a number that is dragged or typed asks for: one step of undo for a whole drag.
fn turned(ui: &Ui, field: &Response, changed: bool, cmd: Command, out: &mut Vec<Intent>) {
    if field.dragged() || field.drag_stopped() {
        out.extend(intent::drag(ui, field, field.id, |_| cmd).filter(|_| changed));
    } else if changed {
        out.push(Intent::Command(vec![cmd]));
    }
}

/// How long a turn can be told to take, with its name.
fn lengths(bar: MusicalTime) -> Vec<(String, MusicalTime)> {
    let whole = MusicalTime::BEAT * 4;
    let bars = [8, 4, 2, 1].map(|n| match n {
        1 => ("1 bar".to_string(), bar),
        n => (format!("{n} bars"), bar * n),
    });
    let notes = [2, 4, 8, 16, 32].into_iter().flat_map(|n| {
        let len = whole / n;
        let dotted = (format!("1/{n} dotted"), len * 3 / 2);
        let triplet = (format!("1/{n} triplet"), len * 2 / 3);
        [dotted, (format!("1/{n}"), len), triplet]
    });
    bars.into_iter().chain(notes).collect()
}

fn said(turn: Turn, bar: MusicalTime) -> String {
    match turn {
        Turn::Hz(_) => "Own speed".into(),
        Turn::Beats(len) => {
            let named = lengths(bar).into_iter().find(|(_, l)| *l == len);
            named.map_or_else(|| format!("{:.2} beats", len.0 as f64 / MusicalTime::BEAT.0 as f64), |(n, _)| n)
        }
    }
}
