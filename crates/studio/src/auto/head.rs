//! **A lane's header, and the search for something to automate.**
//!
//! The header is the lane's name and what it reads now, and under them its
//! chips: the mode, whether it drives anything, another lane, and the rest.
//! The value is a field as well as a readout — click it and type.

use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Response, Sense, Ui};

use applause_edit::ops;
use applause_model::automation::{
    AutoMode, AutomationCommand, AutomationLane, AutomationTarget, Scale, Message,
};
use applause_model::document::Document;
use applause_model::ids::{IdAlloc, TrackId};

use super::{label, mode_chip, readout, State, LANE_H, LANE_SPAN};
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::theme;

/// How tall a header has to be before its chips get a row of their own.
const TWO_ROWS: f32 = 36.0;

/// How wide the rail down a lane's edge is: the track header's colour bar.
const RAIL_W: f32 = 3.0;

/// One lane's header, ready to draw.
pub struct Head<'a> {
    pub track: TrackId,
    pub lane: &'a AutomationLane,
    /// What the lane reads at the playhead.
    pub value: f64,
    /// The lane's track is selected.
    pub selected: bool,
    /// A live pass is recording this lane.
    pub recording: bool,
    /// What the thing it drives is called, where the document cannot say: a
    /// plugin's parameter, the track a send goes to, a controller.
    pub name: Option<&'a str>,
    /// The track it belongs to: its colour if it has one, and its name.
    pub owner: (Option<Color32>, &'a str),
}

/// A small lettered button.
fn chip(ui: &Ui, rect: Rect, id: egui::Id, text: &str, fill: Color32, ink: Color32) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let fill = match resp.hovered() && fill == theme::row() {
        true => theme::row_focus(),
        false => fill,
    };
    let p = ui.painter();
    p.rect_filled(rect, 2.0, fill);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::monospace(9.0),
        ink,
    );
    resp
}

/// A lane's name, value and chips, drawn in the header column. Returns what
/// its chips ask for.
pub fn header(ui: &Ui, rect: Rect, h: Head<'_>, state: &mut State) -> Vec<Intent> {
    let mut out = Vec::new();
    let (track, lane) = (h.track, h.lane);
    let key = |what: &str| ui.id().with((what, track.get(), lane.id.get()));
    let p = ui.painter_at(rect);
    p.rect_filled(
        rect,
        2.0,
        match h.selected {
            true => theme::lane_focus(),
            false => theme::lane(),
        },
    );
    // Whose it is: the track's own colour carried down the edge of every
    // lane under it, so that with several tracks' lanes open one can be told
    // from the next without reading upwards. A track of no colour has a
    // plain rail, which still stops where its lanes do.
    let rail = Rect::from_min_size(rect.min, vec2(RAIL_W, rect.height()));
    p.rect_filled(
        rail,
        1.0,
        h.owner.0.unwrap_or_else(|| theme::text_dim().gamma_multiply(0.35)),
    );
    let two = rect.height() >= TWO_ROWS;
    let dim = match lane.bypass {
        true => theme::text_dim().gamma_multiply(0.6),
        false => theme::text_dim(),
    };

    // -- the value: a readout, and a field ---------------------------------
    let says = readout(lane, h.value);
    let font = FontId::monospace(9.5);
    let value_w = says.chars().count() as f32 * 5.8 + 8.0;
    let right = match two {
        true => rect.max.x - 4.0,
        false => rect.max.x - 26.0,
    };
    let field = Rect::from_min_max(
        pos2((right - value_w).max(rect.min.x + 18.0), rect.min.y + 2.0),
        pos2(right, rect.min.y + 16.0),
    );
    let resp = ui
        .interact(field, key("lane-value"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::Text)
        .on_hover_text(
            format!(
                "{} of {}. What the lane reads at the playhead. Click to type a value: for \
                 the stretch or the points picked out, else for the control itself while \
                 the lane is empty, else as a point at the playhead",
                label(lane.target, h.name),
                h.owner.1
            ),
        );
    crate::a11y::button(&resp, format!("{} value", label(lane.target, h.name)));
    if resp.hovered() {
        p.rect_filled(field, 2.0, theme::row_focus());
    }
    p.text(
        pos2(field.max.x - 3.0, field.center().y),
        Align2::RIGHT_CENTER,
        &says,
        font,
        match resp.hovered() {
            true => theme::text(),
            false => dim,
        },
    );
    if resp.clicked() {
        state.type_into(track, lane.id, says.clone(), field.left_top());
    }

    // -- the name ------------------------------------------------------------
    // Indented, so a lane reads as belonging to the track above it rather
    // than as another track.
    let room = ((field.min.x - rect.min.x - 22.0) / 5.6).max(3.0) as usize;
    p.text(
        rect.min + vec2(18.0, 3.0),
        Align2::LEFT_TOP,
        theme::elide(&label(lane.target, h.name), room),
        FontId::proportional(10.5),
        match h.selected {
            true => theme::text(),
            false => dim,
        },
    );

    // -- the chips ---------------------------------------------------------
    let (glyph, armed) = mode_chip(lane.mode);
    let row = match two {
        true => rect.min.y + 19.0,
        false => rect.min.y + 2.0,
    };
    let size = vec2(20.0, 14.0);
    let mode_at = match two {
        true => pos2(rect.min.x + 18.0, row),
        false => pos2(rect.max.x - 22.0, row),
    };
    let fill = match (armed, h.recording) {
        (_, true) => theme::arm_on(),
        (true, _) => theme::mode_armed(),
        _ => theme::row(),
    };
    let ink = match armed || h.recording {
        true => Color32::BLACK,
        false => theme::text_dim(),
    };
    let mode = chip(ui, Rect::from_min_size(mode_at, size), key("lane-mode"), glyph, fill, ink);
    crate::a11y::button(&mode, format!("{} mode", label(lane.target, h.name)));
    let set_mode = |mode: AutoMode| {
        Intent::Command(vec![AutomationCommand::SetLaneMode {
            track,
            lane: lane.id,
            mode,
        }
        .into()])
    };
    if mode.clicked() {
        out.push(set_mode(lane.mode.next()));
    }
    mode.context_menu(|ui| {
        for m in [AutoMode::Read, AutoMode::Touch, AutoMode::Latch, AutoMode::Write] {
            let tip = crate::abbrev::mode(m);
            if ui
                .selectable_label(lane.mode == m, format!("{} — {}", tip.name, tip.does))
                .clicked()
            {
                out.push(set_mode(m));
                ui.close();
            }
        }
    });
    mode.on_hover_text(
        crate::abbrev::mode(lane.mode).with("Click: Read → Touch → Latch → Write. Right-click to pick"),
    );
    if !two {
        return out;
    }

    let next = |n: f32, w: f32| Rect::from_min_size(pos2(rect.min.x + 18.0 + n, row), vec2(w, 14.0));
    let (text, fill, ink) = match lane.bypass {
        true => ("off", theme::row(), theme::text_dim()),
        false => ("on", theme::row(), theme::lane_curve()),
    };
    let power = chip(ui, next(23.0, 24.0), key("lane-bypass"), text, fill, ink);
    crate::a11y::toggle(&power, format!("{} on", label(lane.target, h.name)), !lane.bypass);
    if power
        .on_hover_text("Whether the lane drives its control. Off, the curve is kept and the control is yours")
        .clicked()
    {
        out.push(Intent::Command(vec![AutomationCommand::SetLaneBypass {
            track,
            lane: lane.id,
            bypass: !lane.bypass,
        }
        .into()]));
    }

    let add = chip(ui, next(50.0, 18.0), key("lane-add"), "+", theme::row(), theme::text_dim());
    crate::a11y::button(&add, "Automate something else");
    if add
        .on_hover_text("Automate something else on this track…")
        .clicked()
    {
        state.picker = Some(Picker::new(track, pos2(rect.min.x + 40.0, rect.min.y + 34.0)));
    }

    let more = chip(ui, next(71.0, 18.0), key("lane-more"), "▾", theme::row(), theme::text_dim());
    crate::a11y::button(&more, format!("{} lane menu", label(lane.target, h.name)));
    egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(170.0);
        let any = !lane.curve.points().is_empty();
        if ui.add_enabled(any, egui::Button::new("Select All Points")).clicked() {
            let mut sel = applause_edit::Selection::new();
            sel.select_track(track);
            for bp in lane.curve.points() {
                sel.add_point(lane.id, bp.at);
            }
            out.push(Intent::cursor(applause_edit::Edit::Selection(sel)));
            ui.close();
        }
        if ops::follow::can_follow(lane.target) && ui.button("Follow a Sound…").clicked() {
            out.push(Intent::Follow(track, lane.target));
            ui.close();
        }
        if ui.add_enabled(any, egui::Button::new("Clear Lane")).clicked() {
            let whole = applause_edit::LaneRange::new(
                track,
                lane.id,
                applause_time::MusicalTime::ZERO,
                applause_time::MusicalTime(i64::MAX / 4),
            );
            out.push(Intent::Command(vec![
                ops::points::clear(whole).command(track, lane.id)
            ]));
            ui.close();
        }
        ui.separator();
        ui.menu_button("Height", |ui| {
            for (name, h) in [("Small", LANE_SPAN.0 + 6.0), ("Medium", LANE_H), ("Large", 110.0), ("Huge", 200.0)] {
                if ui.selectable_label((state.height(lane.id) - h).abs() < 0.5, name).clicked() {
                    state.heights.insert(lane.id, h);
                    ui.close();
                }
            }
        });
        ui.separator();
        if ui.button("Remove Lane").clicked() {
            out.push(Intent::Command(vec![AutomationCommand::RemoveLane {
                track,
                lane: lane.id,
            }
            .into()]));
            ui.close();
        }
    });

    // -- its height ----------------------------------------------------------
    let edge = Rect::from_min_max(pos2(rect.min.x, rect.max.y - 3.0), rect.max);
    let grip = ui
        .interact(edge, key("lane-height"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if grip.dragged() {
        if let Some(pos) = grip.interact_pointer_pos() {
            let h = (pos.y - rect.min.y).clamp(LANE_SPAN.0, LANE_SPAN.1);
            state.heights.insert(lane.id, h);
        }
    }
    if grip.twice() {
        state.heights.remove(&lane.id);
    }
    if grip.hovered() || grip.dragged() {
        ui.painter().rect_filled(edge, 0.0, theme::selected().gamma_multiply(0.6));
    }
    out
}

/// The lane tools, as a strip of little pictures: what the pointer does on a
/// lane, and — for the Shape tool — which shape and how often. Drawn above
/// the track headers while any lanes are showing, and beside the lane at the
/// foot of a piano roll: `whose` tells the two strips apart, since a split
/// window shows both.
pub fn tools(ui: &Ui, rect: Rect, state: &mut State, whose: impl std::hash::Hash + std::fmt::Debug + Copy) {
    use super::{Rate, Tool};
    use applause_edit::ops::shapes::Shape;
    if rect.width() < 60.0 || rect.height() < 14.0 {
        return;
    }
    let h = rect.height().min(18.0);
    let w = ((rect.width() - 4.0) / Tool::ALL.len() as f32).min(22.0);
    let y = rect.center().y - h * 0.5;
    for (i, tool) in Tool::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.min.x + i as f32 * w, y), vec2(w - 2.0, h));
        let resp = ui.interact(r, crate::pane::id(("lane-tool", whose, i)), Sense::click());
        let on = state.tool == tool;
        crate::a11y::toggle(&resp, format!("Lane tool {}", tool.name()), on);
        let p = ui.painter();
        let (fill, ink) = match (on, resp.hovered()) {
            (true, _) => (theme::lane_curve(), theme::void()),
            (false, true) => (theme::row_focus(), theme::text()),
            (false, false) => (theme::row(), theme::text_dim()),
        };
        p.rect_filled(r, 2.0, fill);
        icon(p, r.shrink2(vec2(4.0, 4.0)), tool, state.shape, ink);
        if resp.clicked() {
            state.tool = tool;
        }
        if tool == Tool::Shape {
            // Its shape and its rate are a right-click away, or a click on it
            // while it is already in hand.
            let pick = |ui: &mut Ui, state: &mut State| {
                for shape in Shape::ALL {
                    if ui.selectable_label(state.shape == shape, shape.name()).clicked() {
                        state.shape = shape;
                        state.tool = Tool::Shape;
                        ui.close();
                    }
                }
                ui.separator();
                ui.menu_button(format!("Every: {}", state.rate.name()), |ui| {
                    for (rate, name) in Rate::all() {
                        if ui.selectable_label(state.rate == rate, name).clicked() {
                            state.rate = rate;
                            ui.close();
                        }
                    }
                });
            };
            resp.context_menu(|ui| pick(ui, state));
        }
        resp.on_hover_text(format!(
            "{} ({})\n{}{}",
            tool.name(),
            i + 1,
            tool.tip(),
            match tool {
                Tool::Shape => format!(
                    "\nNow: {}, every {}. Right-click to choose",
                    state.shape.name(),
                    state.rate.name()
                ),
                _ => String::new(),
            }
        ));
    }
}

/// A tool's picture, drawn rather than typed: no font has all five.
fn icon(p: &egui::Painter, r: Rect, tool: super::Tool, shape: applause_edit::ops::shapes::Shape, ink: Color32) {
    use super::Tool;
    use applause_edit::ops::shapes::Shape;
    let s = egui::Stroke::new(1.4, ink);
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    let line = |pts: &[(f32, f32)]| {
        let pts: Vec<Pos2> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
        p.add(egui::Shape::line(pts, s));
    };
    match tool {
        // An arrow.
        Tool::Pointer => {
            let pts = [(0.2, 0.0), (0.2, 0.95), (0.42, 0.7), (0.62, 1.05), (0.76, 0.95), (0.58, 0.62), (0.88, 0.6)];
            let pts: Vec<Pos2> = pts.iter().map(|(x, y)| at(*x, *y)).collect();
            p.add(egui::Shape::closed_line(pts, s));
        }
        // A pencil: a shaft, and the mark it leaves.
        Tool::Pencil => {
            line(&[(0.0, 1.0), (0.18, 0.62), (0.72, 0.0), (1.0, 0.28), (0.4, 0.86), (0.0, 1.0)]);
            line(&[(0.18, 0.62), (0.4, 0.86)]);
        }
        Tool::Line => {
            line(&[(0.0, 0.95), (1.0, 0.05)]);
            p.circle_filled(at(0.0, 0.95), 1.8, ink);
            p.circle_filled(at(1.0, 0.05), 1.8, ink);
        }
        Tool::Steps => line(&[
            (0.0, 0.9),
            (0.33, 0.9),
            (0.33, 0.5),
            (0.66, 0.5),
            (0.66, 0.1),
            (1.0, 0.1),
        ]),
        // The shape that would be stamped.
        Tool::Shape => match shape {
            Shape::Sine | Shape::Drift => {
                let pts: Vec<(f32, f32)> = (0..=16)
                    .map(|i| {
                        let x = i as f32 / 16.0;
                        (x, 0.5 - 0.45 * (x * std::f32::consts::TAU).sin())
                    })
                    .collect();
                line(&pts);
            }
            Shape::Triangle => line(&[(0.0, 0.5), (0.25, 0.05), (0.75, 0.95), (1.0, 0.5)]),
            Shape::Saw => line(&[(0.0, 0.95), (0.5, 0.05), (0.5, 0.95), (1.0, 0.05)]),
            Shape::Square | Shape::Random => line(&[
                (0.0, 0.9),
                (0.0, 0.1),
                (0.5, 0.1),
                (0.5, 0.9),
                (1.0, 0.9),
                (1.0, 0.1),
            ]),
            Shape::Duck => line(&[
                (0.0, 0.95),
                (0.15, 0.4),
                (0.5, 0.05),
                (0.5, 0.95),
                (0.65, 0.4),
                (1.0, 0.05),
            ]),
        },
    }
}

/// Read a typed value in the lane's own units: `-6`, `-6 dB`, `L30`, `C`,
/// `on`, `muted`, `50%` (of the lane's travel).
pub fn parse(lane: &AutomationLane, text: &str) -> Option<f64> {
    let s = text.trim().to_ascii_lowercase().replace('−', "-");
    if s.is_empty() {
        return None;
    }
    let number = |s: &str| {
        let s = s.trim().trim_end_matches("db").trim_end_matches("hz").trim();
        s.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    // A width is said in per cent, of what came in and not of its travel.
    if lane.target == AutomationTarget::TrackWidth {
        let value = match s.as_str() {
            "mono" => Some(0.0),
            _ => number(s.trim_end_matches('%')).map(|v| v / 100.0),
        };
        return value.map(|v| lane.clamp(v));
    }
    if let Some(pct) = s.strip_suffix('%') {
        let t = pct.trim().parse::<f64>().ok()? / 100.0;
        return Some(lane.value(t.clamp(0.0, 1.0)));
    }
    let value = match lane.target {
        AutomationTarget::TrackPan => match s.as_str() {
            "c" | "centre" | "center" => Some(0.0),
            "l" | "left" => Some(-1.0),
            "r" | "right" => Some(1.0),
            _ => match (s.strip_prefix('l'), s.strip_prefix('r')) {
                (Some(n), _) => number(n).map(|v| -v / 100.0),
                (_, Some(n)) => number(n).map(|v| v / 100.0),
                // A bare number is the lane's own −1…1 when it is that small,
                // and a percentage when it is not.
                _ => number(&s).map(|v| if v.abs() > 1.0 { v / 100.0 } else { v }),
            },
        },
        AutomationTarget::TrackMute => match s.as_str() {
            "on" | "unmuted" | "off" | "0" | "no" => Some(0.0),
            "muted" | "mute" | "m" | "1" | "yes" => Some(1.0),
            _ => None,
        },
        AutomationTarget::PluginBypass { .. } => match s.as_str() {
            "in" | "on" | "0" | "no" => Some(0.0),
            "out" | "off" | "bypassed" | "bypass" | "1" | "yes" => Some(1.0),
            _ => None,
        },
        AutomationTarget::TrackGain | AutomationTarget::SendLevel { .. } => match s.as_str() {
            "-inf" | "inf" | "off" | "-∞" => Some(lane.range().0),
            _ => number(&s),
        },
        // Programs are counted from one, wherever people read them.
        AutomationTarget::OnChannel {
            message: Message::Program,
            ..
        } => number(s.split_whitespace().next().unwrap_or_default()).map(|v| v - 1.0),
        _ => number(&s),
    }?;
    Some(lane.clamp(value))
}

/// Something that can be automated on a track, as the search lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Where it belongs: "Track", "Sends", a plugin's name, "MIDI".
    pub group: String,
    pub name: String,
    pub target: AutomationTarget,
    /// A plugin parameter's own span.
    pub scale: Option<Scale>,
}

/// The search box for something to automate on a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub track: TrackId,
    pub text: String,
    /// Where on the screen it opens.
    pub at: Pos2,
    /// The row the arrow keys are on.
    row: usize,
    focused: bool,
}

impl Picker {
    pub fn new(track: TrackId, at: Pos2) -> Self {
        Self {
            track,
            text: String::new(),
            at,
            row: 0,
            focused: false,
        }
    }
}

/// Whether every word typed is somewhere in the entry's group or name.
fn matches(e: &Entry, text: &str) -> bool {
    let hay = format!("{} {}", e.group, e.name).to_lowercase();
    text.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

/// The entries a search leaves, best first: a name that starts with what was
/// typed before one that only holds it.
pub fn found<'a>(entries: &'a [Entry], text: &str) -> Vec<&'a Entry> {
    let mut hits: Vec<&Entry> = entries.iter().filter(|e| matches(e, text)).collect();
    let first = text.split_whitespace().next().unwrap_or("").to_lowercase();
    if !first.is_empty() {
        // Stable, so the order the entries came in survives within each half.
        hits.sort_by_key(|e| !e.name.to_lowercase().starts_with(&first));
    }
    hits
}

/// Draw the search box if it is open. Returns the commands that make the lane
/// chosen (none if the track already has it) and what was chosen, on which
/// track, whose lanes should now be shown.
pub fn picker(
    ctx: &egui::Context,
    state: &mut State,
    doc: &Document,
    entries: &[Entry],
    ids: &mut IdAlloc,
) -> (Vec<Intent>, Option<(TrackId, AutomationTarget)>) {
    let Some(mut pick) = state.picker.clone() else {
        return (Vec::new(), None);
    };
    let Some(t) = doc.track(pick.track) else {
        state.picker = None;
        return (Vec::new(), None);
    };
    let hits = found(entries, &pick.text);
    pick.row = pick.row.min(hits.len().saturating_sub(1));
    let screen = ctx.content_rect();
    let at = pos2(
        pick.at.x.min(screen.max.x - 270.0).max(screen.min.x),
        pick.at.y.min(screen.max.y - 330.0).max(screen.min.y),
    );
    let mut chosen: Option<Entry> = None;
    let mut open = true;
    let area = egui::Area::new(crate::pane::id("lane-picker"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(250.0);
                ui.label(
                    egui::RichText::new(format!("Automate on {}", t.name))
                        .small()
                        .color(theme::text_dim()),
                );
                let field = egui::TextEdit::singleline(&mut pick.text)
                    .hint_text("volume, a send, a knob's name, cc 74…")
                    .desired_width(f32::INFINITY)
                    .show(ui);
                let resp = field.response;
                crate::a11y::text(&resp, "Automate".into(), &pick.text);
                if !pick.focused {
                    pick.focused = true;
                    resp.request_focus();
                }
                let (up, down, enter, escape) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::Enter),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if resp.changed() {
                    pick.row = 0;
                }
                if down {
                    pick.row = (pick.row + 1).min(hits.len().saturating_sub(1));
                }
                if up {
                    pick.row = pick.row.saturating_sub(1);
                }
                if escape {
                    open = false;
                }
                if enter {
                    chosen = hits.get(pick.row).map(|e| (*e).clone());
                    open = false;
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(250.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if hits.is_empty() {
                        ui.label(
                            egui::RichText::new("nothing on this track is called that")
                                .small()
                                .color(theme::text_dim()),
                        );
                    }
                    let mut group = "";
                    for (i, e) in hits.iter().enumerate() {
                        if e.group != group {
                            group = &e.group;
                            ui.label(
                                egui::RichText::new(group).small().color(theme::text_dim()),
                            );
                        }
                        let has = ops::lanes::on(doc, pick.track, e.target).is_some();
                        let text = match has {
                            true => format!("  {}  · shown", e.name),
                            false => format!("  {}", e.name),
                        };
                        let row = ui.selectable_label(i == pick.row, text);
                        if (up || down) && i == pick.row {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() {
                            chosen = Some((*e).clone());
                            open = false;
                        }
                    }
                });
            });
        });
    if area.response.clicked_elsewhere() && pick.focused && chosen.is_none() {
        // The click that opened it is elsewhere too: only a later one closes.
        let opened_now = state.picker.as_ref().is_some_and(|p| !p.focused);
        if !opened_now {
            open = false;
        }
    }
    let track = pick.track;
    state.picker = open.then_some(pick);
    let Some(e) = chosen else {
        return (Vec::new(), None);
    };
    let cmds = match ops::lanes::on(doc, track, e.target) {
        Some(_) => Vec::new(),
        None => ops::lanes::add(doc, track, ids.lane(), e.target, e.scale),
    };
    let out = match cmds.is_empty() {
        true => Vec::new(),
        false => vec![Intent::Command(cmds)],
    };
    (out, Some((track, e.target)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::LaneId;

    fn lane(target: AutomationTarget) -> AutomationLane {
        AutomationLane::new(LaneId(1), target, 0.0)
    }

    #[test]
    fn a_typed_value_is_read_in_the_lanes_own_words() {
        let gain = lane(AutomationTarget::TrackGain);
        assert_eq!(parse(&gain, "-6"), Some(-6.0));
        assert_eq!(parse(&gain, " −6.5 dB "), Some(-6.5));
        assert_eq!(parse(&gain, "+3db"), Some(3.0));
        assert_eq!(parse(&gain, "40"), Some(6.0), "no further than the lane goes");
        assert_eq!(parse(&gain, "-inf"), Some(applause_model::automation::GAIN_OFF));
        assert_eq!(parse(&gain, "loud"), None);
        assert_eq!(parse(&gain, ""), None);
        assert_eq!(parse(&gain, "nan"), None);

        let pan = lane(AutomationTarget::TrackPan);
        assert_eq!(parse(&pan, "L30"), Some(-0.3));
        assert_eq!(parse(&pan, "r100"), Some(1.0));
        assert_eq!(parse(&pan, "C"), Some(0.0));
        assert_eq!(parse(&pan, "-0.5"), Some(-0.5));
        assert_eq!(parse(&pan, "50"), Some(0.5));

        let mute = lane(AutomationTarget::TrackMute);
        assert_eq!(parse(&mute, "muted"), Some(1.0));
        assert_eq!(parse(&mute, "on"), Some(0.0));
        assert_eq!(parse(&mute, "perhaps"), None);

        let cc = lane(AutomationTarget::MidiCc { controller: 1 });
        assert_eq!(parse(&cc, "64"), Some(64.0));
        assert_eq!(parse(&cc, "300"), Some(127.0));
        assert_eq!(parse(&cc, "50%"), Some(cc.value(0.5)));
    }

    #[test]
    fn what_a_lane_reads_can_be_typed_back() {
        for (l, values) in [
            (lane(AutomationTarget::TrackGain), vec![-60.0, -6.5, 0.0, 6.0]),
            (lane(AutomationTarget::TrackPan), vec![-1.0, -0.3, 0.0, 0.25]),
            (lane(AutomationTarget::TrackWidth), vec![0.0, 0.35, 1.0, 2.0]),
            (
                lane(AutomationTarget::TrackShelf {
                    shelf: applause_model::track::Shelf::Low,
                }),
                vec![-12.0, -4.5, 0.0, 12.0],
            ),
            (
                lane(AutomationTarget::ShelfFrequency {
                    shelf: applause_model::track::Shelf::High,
                }),
                vec![500.0, 6_000.0, 20_000.0],
            ),
            (lane(AutomationTarget::TrackMute), vec![0.0, 1.0]),
            (lane(AutomationTarget::PitchBend), vec![-8192.0, 0.0, 4000.0]),
        ] {
            for v in values {
                let back = parse(&l, &readout(&l, v)).unwrap();
                assert!((back - v).abs() < 0.051, "{:?}: {v} → {back}", l.target);
            }
        }
    }

    #[test]
    fn a_search_finds_by_any_word_and_puts_names_that_start_with_it_first() {
        let e = |group: &str, name: &str| Entry {
            group: group.into(),
            name: name.into(),
            target: AutomationTarget::TrackGain,
            scale: None,
        };
        let all = [
            e("Track", "Volume"),
            e("Track", "Pan"),
            e("Sends", "Reverb"),
            e("Filter", "Cutoff"),
            e("Reverb", "Size"),
            e("Reverb", "Reverse"),
        ];
        let names = |text: &str| -> Vec<String> {
            found(&all, text).iter().map(|e| e.name.clone()).collect()
        };
        assert_eq!(names("").len(), 6, "nothing typed: everything");
        assert_eq!(names("CUT"), ["Cutoff"]);
        assert_eq!(names("rev"), ["Reverb", "Reverse", "Size"]);
        assert_eq!(names("reverb si"), ["Size"]);
        assert!(names("xylophone").is_empty());
    }
}
