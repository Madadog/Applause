//! **An automation lane** — a curve, the points on it, and the hand.
//!
//! One lane of one track, drawn in a band under that track's row and sharing
//! the arrangement's time axis; the piano roll draws the same thing along its
//! foot. The whole surface is a function of [`AutomationLane`] plus a
//! rectangle, so one piece of code draws a gain lane, a mute lane, a send and
//! a plugin's cutoff: what changes is the lane's range and what its values
//! are called.
//!
//! # A lane is one curve
//!
//! There is nothing to lay down before a point can be put on it. A lane with
//! no points reads where its control rests and drives nothing; the first
//! point takes the control over, and from then on the lane reads its curve
//! everywhere — flat before the first point and after the last.
//!
//! # What the hand can do
//!
//! Five tools, [`Tool`], kept in [`State`] beside the rest of what a window
//! remembers about its lanes:
//!
//! - **Pointer** moves points (both axes at once), lifts the line between two
//!   of them, bends it with Alt, and drags out a *stretch* of the lane — a
//!   [`LaneRange`]. A stretch is lifted by dragging anywhere inside it, with
//!   ramps made at its edges; its top corners tilt it and the grip between
//!   them squeezes it about its own middle.
//! - **Pencil** draws by hand, and what is kept is the few points that follow
//!   the stroke.
//! - **Line** is a ramp from the press to the release.
//! - **Steps** holds one value in each grid cell the pointer passes over.
//! - **Shape** stamps a wave — [`Shape`] — over what is dragged across, a
//!   cycle every [`Rate`].
//!
//! Every one of them is previewed while the button is down and committed as
//! one batch when it comes up, so each is one step of undo. The preview is
//! the commit's own commands, tried on a copy of the curve
//! ([`ops::points::preview`]): what is drawn under the pointer is what lands.
//!
//! # Culling
//!
//! A long recorded pass can put tens of thousands of points on one lane. The
//! points drawn are bracketed by binary search, so what is drawn is a
//! screenful whatever the lane holds; `tests/perf.rs` holds it to that.

use std::collections::BTreeMap;

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke, Ui};

use applause_edit::action::{Edit, Value};
use applause_edit::actions::automation::ramp_for;
use applause_edit::ops::points::Shaping;
use applause_edit::ops::shapes::{self, Shape};
use applause_edit::{ops, LaneRange, Selection, Snap};
use applause_model::automation::{AutoMode, AutomationCommand, AutomationLane, AutomationTarget, Message};
use applause_model::track::Shelf;
use applause_model::curve::{tension_for_midpoint, Breakpoint, BreakpointCurve, Interp};
use applause_model::document::{Command, Document};
use applause_model::fit::Sight;
use applause_model::ids::{LaneId, TrackId};
use applause_session::moved::Moving;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::hold::{self, Held, Key, FREE};
use crate::intent::Intent;
use crate::theme;
use crate::view::{Ticks, View};

mod head;
pub mod messages;
pub use head::{found, header, parse, picker, tools, Entry, Head, Picker};

/// How tall an automation lane is drawn until it is dragged taller: shorter
/// than a track, so a stack of lanes still leaves the arrangement legible.
pub const LANE_H: f32 = 54.0;
/// The least and the most a lane can be dragged to.
pub const LANE_SPAN: (f32, f32) = (26.0, 320.0);

/// Vertical breathing room, so a point at the top or bottom of the range is
/// drawn whole rather than half outside its band.
const PAD: f32 = 5.0;
/// How close to a point counts as grabbing it.
const GRAB: f32 = 6.0;
/// How close to the line counts as grabbing the line.
const NEAR: f32 = 5.0;
/// A point's drawn radius.
const DOT: f32 = 2.75;
/// How far the pointer moves to double a squeeze, in points.
const SQUEEZE: f32 = 60.0;
/// The side of a stretch's grips.
const GRIP: f32 = 9.0;

/// What the pointer does on a lane.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Tool {
    #[default]
    Pointer,
    Pencil,
    Line,
    Steps,
    Shape,
}

impl Tool {
    pub const ALL: [Tool; 5] = [
        Tool::Pointer,
        Tool::Pencil,
        Tool::Line,
        Tool::Steps,
        Tool::Shape,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Pointer => "Pointer",
            Tool::Pencil => "Pencil",
            Tool::Line => "Line",
            Tool::Steps => "Steps",
            Tool::Shape => "Shape",
        }
    }

    /// What it is for, in a line: its tooltip.
    pub fn tip(self) -> &'static str {
        match self {
            Tool::Pointer => {
                "Move points, lift or bend (Alt) the line, drag out a stretch and lift it"
            }
            Tool::Pencil => "Draw by hand; a few points are kept that follow the stroke",
            Tool::Line => "Drag a ramp from one value to another",
            Tool::Steps => "Hold one value in each grid cell dragged over",
            Tool::Shape => "Drag a wave over a stretch: from the value pressed to the value let go",
        }
    }

    /// The verb that picks it, for menus and keys.
    pub fn verb(self) -> &'static str {
        match self {
            Tool::Pointer => "automation.tool-pointer",
            Tool::Pencil => "automation.tool-pencil",
            Tool::Line => "automation.tool-line",
            Tool::Steps => "automation.tool-steps",
            Tool::Shape => "automation.tool-shape",
        }
    }
}

/// How long one cycle of a stamped shape is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Rate {
    /// The snap grid's own step.
    Grid,
    /// So many bars, at the meter where the shape starts.
    Bars(u8),
    /// So many ticks: a note length.
    Ticks(i64),
}

impl Default for Rate {
    /// A beat: slow enough to see what a shape is, and what a pumping
    /// sidechain or a tremolo most often wants.
    fn default() -> Self {
        Rate::Ticks(MusicalTime::BEAT.0)
    }
}

impl Rate {
    /// Every rate the menu offers, with its name.
    pub fn all() -> Vec<(Rate, &'static str)> {
        let n = |d: u32| MusicalTime::note(d).0;
        vec![
            (Rate::Grid, "Grid"),
            (Rate::Bars(4), "4 bars"),
            (Rate::Bars(2), "2 bars"),
            (Rate::Bars(1), "1 bar"),
            (Rate::Ticks(n(2)), "1/2"),
            (Rate::Ticks(n(4)), "1/4"),
            (Rate::Ticks(n(8)), "1/8"),
            (Rate::Ticks(n(16)), "1/16"),
            (Rate::Ticks(n(32)), "1/32"),
            (Rate::Ticks(n(64)), "1/64"),
            (Rate::Ticks(n(128)), "1/128"),
            (Rate::Ticks(n(4) * 3 / 2), "1/4 dotted"),
            (Rate::Ticks(n(8) * 3 / 2), "1/8 dotted"),
            (Rate::Ticks(n(16) * 3 / 2), "1/16 dotted"),
            (Rate::Ticks(n(4) * 2 / 3), "1/4 triplet"),
            (Rate::Ticks(n(8) * 2 / 3), "1/8 triplet"),
            (Rate::Ticks(n(16) * 2 / 3), "1/16 triplet"),
            (Rate::Ticks(n(32) * 2 / 3), "1/32 triplet"),
            (Rate::Ticks(n(64) * 2 / 3), "1/64 triplet"),
        ]
    }

    pub fn name(self) -> &'static str {
        Rate::all()
            .into_iter()
            .find(|(r, _)| *r == self)
            .map_or("Grid", |(_, n)| n)
    }

    /// One cycle in ticks, for a shape starting at `at`.
    pub fn ticks(self, doc: &Document, snap: Snap, at: MusicalTime) -> MusicalTime {
        let t = match self {
            // With the grid off there is no step to follow: a beat.
            Rate::Grid if snap.on => snap.grid,
            Rate::Grid => MusicalTime::BEAT,
            Rate::Bars(n) => doc.tempo.ticks_per_bar(at) * i64::from(n.max(1)),
            Rate::Ticks(t) => MusicalTime(t),
        };
        MusicalTime(t.0.max(1))
    }
}

/// What a window remembers about its lanes: the tool in hand, how tall each
/// lane has been dragged, and whatever gesture is under way.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub tool: Tool,
    pub shape: Shape,
    pub rate: Rate,
    /// Lanes dragged to a height of their own.
    pub heights: BTreeMap<LaneId, f32>,
    /// A lane to be brought into view the next time the arrangement is drawn.
    pub sought: Option<LaneId>,
    /// A track likewise: one that was picked in the mixer.
    pub sought_track: Option<TrackId>,
    /// What would be cut out of the clips at the level that is being typed.
    pub quiet: Vec<(TrackId, applause_time::MusicalTime, applause_time::MusicalTime)>,
    /// The search box for something to automate, if it is open.
    pub picker: Option<Picker>,
    /// Whether the project's automation follows its clips, told by the app
    /// every frame, and what the lanes would become if the clips being
    /// dragged this frame were let go of: shown instead of what they hold.
    pub follow: bool,
    pub carried: Vec<applause_model::document::Command>,
    /// Whether there is copied automation to paste, told likewise.
    pub can_paste: bool,
    /// The track the pointer was last over in the arrangement, and when: what
    /// a key pressed with no track selected is taken to mean, for a moment.
    pub under: Option<(TrackId, f64)>,
    /// The lane the pointer went down on, and what it took hold of.
    grab: Option<(LaneId, Grab)>,
    /// A pencil stroke or a row of steps being drawn, in time order: positions
    /// and travels (0 at the foot of the lane, 1 at the top).
    stroke: Vec<(MusicalTime, f64)>,
    /// What the context menu that is open was opened on.
    menu: Option<(LaneId, Hit, At)>,
    /// A value being typed.
    typing: Option<Typing>,
    /// Picks the values of the random shapes; moves on after each stamp so two
    /// stamps are not the same.
    seed: u64,
}

impl State {
    /// How tall `lane` is drawn.
    pub fn height(&self, lane: LaneId) -> f32 {
        self.heights
            .get(&lane)
            .copied()
            .unwrap_or(LANE_H)
            .clamp(LANE_SPAN.0, LANE_SPAN.1)
    }

    /// Whether the pointer has hold of something on a lane.
    pub fn busy(&self) -> bool {
        self.grab.is_some()
    }

    /// Open the field a value is typed into, for a lane's header.
    pub fn type_into(&mut self, track: TrackId, lane: LaneId, text: String, at: Pos2) {
        self.typing = Some(Typing {
            track,
            lane,
            what: Typed::Header,
            text,
            at,
            focused: false,
        });
    }
}

/// A value being typed in a little field: for the selected points, or for
/// whatever a lane's header means by its value.
#[derive(Clone, Debug, PartialEq)]
struct Typing {
    track: TrackId,
    lane: LaneId,
    what: Typed,
    text: String,
    at: Pos2,
    focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typed {
    /// The selected points take the value.
    Points,
    /// The header's value: the stretch if one is picked out, else the
    /// selected points, else the control itself while the lane is empty, else
    /// a point at the playhead.
    Header,
}

/// One lane, ready to draw.
pub struct Lane<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    pub snap: Snap,
    pub view: &'a View,
    pub track: TrackId,
    pub lane: &'a AutomationLane,
    /// What a live pass has taken down on this lane so far, if one is
    /// recording it: `(position, value)` as played.
    pub recording: Option<&'a [(MusicalTime, f64)]>,
    /// Where the transport is, for the dot that says what the lane reads now.
    pub playhead: MusicalTime,
    pub state: &'a mut State,
}

/// What the pointer went down on, and where.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    /// The selected points, by the one at `at` whose value was `value`.
    Points { at: MusicalTime, value: f64, press: At },
    /// The line between two points (either may be missing at an end of the
    /// curve): both ends go up and down together.
    Segment {
        a: Option<MusicalTime>,
        b: Option<MusicalTime>,
        press: At,
    },
    /// The line from the point at `a` to the next, being bent.
    Bend { a: MusicalTime },
    /// A stretch being dragged out from `anchor`.
    Range { anchor: MusicalTime },
    /// A stretch being lifted, tilted from one end, or squeezed.
    Lift { range: LaneRange, press: At },
    Tilt {
        range: LaneRange,
        left: bool,
        press: At,
    },
    Squeeze {
        range: LaneRange,
        about: f64,
        press: At,
    },
    /// A pencil stroke or a row of steps: the samples are in [`State::stroke`].
    Stroke { last: MusicalTime },
    Steps { last: MusicalTime },
    /// A ramp or a stamped shape, from where the pointer went down.
    Line { press: At },
    Stamp { press: At },
}

impl Grab {
    /// What can be held while it is dragged. (Alt on the line between two
    /// points is asked for by the press, and bends it.)
    fn holds(self) -> &'static [Held] {
        match self {
            Grab::Points { .. } => &[
                FREE,
                (Key::Shift, "keep the time"),
                (Key::Ctrl, "keep the value"),
            ],
            Grab::Range { .. } | Grab::Line { .. } | Grab::Stamp { .. } => &[FREE],
            _ => &[],
        }
    }
}

/// What is under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Point(MusicalTime),
    /// The line, between the points at these two positions.
    Line(Option<MusicalTime>, Option<MusicalTime>),
    /// Inside the stretch that is picked out, or on one of its grips.
    Lift(LaneRange),
    Tilt(LaneRange, bool),
    Squeeze(LaneRange),
    Empty,
}

/// A position in a lane: where in time, and what value.
#[derive(Clone, Copy, PartialEq, Debug)]
struct At {
    /// Snapped to the grid — where a point would land.
    tick: MusicalTime,
    /// The pointer's own position.
    raw: MusicalTime,
    value: f64,
    y: f32,
}

/// An edit under the pointer: what it would do, and how to draw it.
#[derive(Default)]
struct Proposal {
    cmds: Vec<Command>,
    /// The selection once it has landed.
    sel: Option<Selection>,
    /// The stretch as it is being dragged out.
    range: Option<LaneRange>,
    /// What to say beside the pointer.
    says: Option<String>,
}

impl Lane<'_> {
    /// Draw the lane into `band`, whose x range is the arrangement's canvas.
    pub fn show(mut self, ui: &mut Ui, band: Rect, vis: &Ticks) -> Vec<Intent> {
        let mut out = Vec::new();
        if band.width() < 1.0 || band.height() < 4.0 {
            return out;
        }
        let id = ui.id().with(("lane", self.track.get(), self.lane.id.get()));
        let resp = ui.interact(band, id, Sense::click_and_drag());
        crate::a11y::button(&resp, format!("{} lane", label(self.lane.target, None)));

        let proposal = self.gestures(ui, &resp, band, &mut out);
        let hover = resp
            .hover_pos()
            .filter(|_| self.state.grab.is_none())
            .map(|p| self.hit(band, p));
        // An edit in flight moves the curve itself, so it is asked before the
        // curve is drawn.
        let seen = proposal
            .as_ref()
            .filter(|p| !p.cmds.is_empty())
            .and_then(|p| ops::points::preview(self.doc, self.lane.id, &p.cmds))
            .or_else(|| match self.state.carried.is_empty() {
                true => None,
                false => ops::points::preview(self.doc, self.lane.id, &self.state.carried),
            });
        let moved = proposal.as_ref().and_then(|p| p.sel.as_ref());
        self.paint(ui, band, vis, seen.as_ref(), moved, &proposal, hover);
        if let (Some(p), Some(pos)) = (&proposal, resp.interact_pointer_pos()) {
            if let Some(says) = &p.says {
                readout_at(ui, band, pos, says);
            }
        }
        self.menu(&resp, band, &mut out);
        self.typing(ui, &mut out);
        out
    }

    // -- geometry ----------------------------------------------------------

    fn y_of(&self, band: Rect, value: f64) -> f32 {
        y_of(self.lane, band, value)
    }

    fn value_at(&self, band: Rect, y: f32) -> f64 {
        value_at(self.lane, band, y)
    }

    fn x_of(&self, band: Rect, at: MusicalTime) -> f32 {
        band.min.x + self.view.x_of(at)
    }

    fn at(&self, band: Rect, pos: Pos2) -> At {
        let raw = MusicalTime(self.view.tick_at(pos.x - band.min.x).0.max(0));
        At {
            tick: MusicalTime(self.snap.nearest(raw).0.max(0)),
            raw,
            value: self.value_at(band, pos.y),
            y: pos.y,
        }
    }

    /// What the lane reads at a position: its curve, or where its control
    /// rests while it has no points.
    fn reads(&self, at: MusicalTime) -> f64 {
        self.lane.value_at(at).unwrap_or_else(|| self.rest())
    }

    fn rest(&self) -> f64 {
        self.doc
            .track(self.track)
            .map_or(self.lane.default, |t| t.rest(self.lane))
    }

    /// The stretch picked out on this lane, if there is one.
    fn range(&self) -> Option<LaneRange> {
        self.sel.range_on(self.lane.id).filter(|r| !r.is_empty())
    }

    /// The stretch's three grips: tilt from the left, squeeze, tilt from the
    /// right. Nothing on a stretch too narrow to hold them apart.
    fn grips(&self, band: Rect, range: LaneRange) -> Option<[Rect; 3]> {
        let (x0, x1) = (self.x_of(band, range.from), self.x_of(band, range.to));
        if x1 - x0 < GRIP * 5.0 || band.height() < GRIP * 3.0 {
            return None;
        }
        let at = |x: f32| Rect::from_min_size(pos2(x, band.min.y + 1.0), vec2(GRIP, GRIP));
        Some([at(x0 + 1.0), at((x0 + x1 - GRIP) * 0.5), at(x1 - GRIP - 1.0)])
    }

    /// The points either side of a position: the ends of the line there.
    fn ends(&self, at: MusicalTime) -> (Option<Breakpoint>, Option<Breakpoint>) {
        let pts = self.lane.curve.points();
        let i = pts.partition_point(|p| p.at <= at);
        (
            i.checked_sub(1).and_then(|i| pts.get(i)).copied(),
            pts.get(i).copied(),
        )
    }

    /// The nearest point within reach of the pointer.
    fn point_at(&self, band: Rect, pos: Pos2) -> Option<Breakpoint> {
        let pts = self.lane.curve.points();
        let tick = |dx: f32| self.view.tick_at(pos.x - band.min.x + dx).0;
        let (from, to) = (tick(-GRAB - 1.0) - 1, tick(GRAB + 1.0) + 1);
        let lo = pts.partition_point(|p| p.at.0 < from);
        let hi = pts.partition_point(|p| p.at.0 <= to);
        let mut best: Option<(f32, Breakpoint)> = None;
        for bp in &pts[lo..hi.max(lo)] {
            let p = pos2(self.x_of(band, bp.at), self.y_of(band, bp.value));
            let d = (p - pos).length();
            if d <= GRAB && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, *bp));
            }
        }
        best.map(|(_, bp)| bp)
    }

    fn hit(&self, band: Rect, pos: Pos2) -> Hit {
        if let Some(bp) = self.point_at(band, pos) {
            return Hit::Point(bp.at);
        }
        let at = self.at(band, pos);
        if let Some(range) = self.range() {
            if let Some([left, mid, right]) = self.grips(band, range) {
                let grown = |r: Rect| r.expand(2.0).contains(pos);
                if grown(left) {
                    return Hit::Tilt(range, true);
                }
                if grown(right) {
                    return Hit::Tilt(range, false);
                }
                if grown(mid) {
                    return Hit::Squeeze(range);
                }
            }
            if range.contains(at.raw) {
                return Hit::Lift(range);
            }
        }
        if !self.lane.curve.points().is_empty() {
            let line = self.y_of(band, self.reads(at.raw));
            if (line - pos.y).abs() <= NEAR {
                let (a, b) = self.ends(at.raw);
                return Hit::Line(a.map(|p| p.at), b.map(|p| p.at));
            }
        }
        Hit::Empty
    }

    /// This lane's selected points.
    fn mine(&self) -> Vec<ops::points::Ref> {
        ops::points::of(self.doc, self.sel)
            .into_iter()
            .filter(|p| p.lane == self.lane.id)
            .collect()
    }

    fn reference(&self, at: MusicalTime) -> Option<ops::points::Ref> {
        ops::points::all_on(self.doc, self.lane.id)
            .into_iter()
            .find(|p| p.at == at)
    }

    /// A selection of nothing but this lane's track.
    fn fresh(&self) -> Selection {
        let mut sel = Selection::new();
        sel.select_track(self.track);
        sel
    }

    // -- gestures ----------------------------------------------------------

    fn gestures(
        &mut self,
        ui: &Ui,
        resp: &Response,
        band: Rect,
        out: &mut Vec<Intent>,
    ) -> Option<Proposal> {
        let tool = self.state.tool;
        let mods = ui.input(|i| i.modifiers);
        let held = matches!(self.state.grab, Some((id, _)) if id == self.lane.id);

        if let Some(p) = resp.hover_pos().filter(|_| !held) {
            self.hover(ui, band, p, tool, mods.alt);
        }

        // A point is selected the moment it is pressed — Ctrl or Shift adds it
        // — so the one about to be dragged is already lit.
        let (pressed, pos) =
            ui.input(|i| (i.pointer.primary_pressed(), i.pointer.interact_pos()));
        let fresh_key = resp.id.with("fresh");
        if let Some(p) = pos.filter(|_| pressed && resp.hovered() && tool == Tool::Pointer) {
            ui.data_mut(|d| d.remove_temp::<MusicalTime>(fresh_key));
            if let Some(bp) = self.point_at(band, p) {
                if !self.sel.has_point(self.lane.id, bp.at) {
                    let mut sel = match mods.command || mods.shift {
                        true => self.sel.clone(),
                        false => self.fresh(),
                    };
                    sel.select_track(self.track);
                    sel.add_point(self.lane.id, bp.at);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                    ui.data_mut(|d| d.insert_temp(fresh_key, bp.at));
                }
            }
        }

        if resp.drag_started_by(egui::PointerButton::Primary) {
            // `press_origin`, not the current position: egui declares a drag
            // started only after the pointer has moved past a threshold.
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let press = self.at(band, p);
                let grab = self.take_hold(band, p, press, tool, mods.alt, out);
                self.state.stroke.clear();
                if let Grab::Stroke { .. } = grab {
                    // It begins where the button went down.
                    let travel = self.lane.travel(self.lane.clamp(press.value));
                    self.state.stroke.push((press.raw, travel));
                }
                self.state.grab = Some((self.lane.id, grab));
            }
        }

        let grab = match self.state.grab {
            Some((id, grab)) if id == self.lane.id => grab,
            _ => {
                self.clicks(ui, resp, band, out);
                return None;
            }
        };
        let Some(p) = resp.interact_pointer_pos() else {
            self.state.grab = None;
            return None;
        };
        let now = self.at(band, p);
        let grab = self.follow(grab, now);
        let proposal = self.propose(band, grab, now, mods);
        hold::say(ui, band, grab.holds());
        ui.ctx().set_cursor_icon(match grab {
            Grab::Points { .. } => CursorIcon::Grabbing,
            Grab::Range { .. } => CursorIcon::Text,
            Grab::Stroke { .. } | Grab::Steps { .. } | Grab::Line { .. } | Grab::Stamp { .. } => {
                CursorIcon::Crosshair
            }
            _ => CursorIcon::ResizeVertical,
        });

        if resp.drag_stopped() || !resp.is_pointer_button_down_on() {
            self.state.grab = None;
            self.state.stroke.clear();
            if matches!(grab, Grab::Stamp { .. }) {
                self.state.seed = self.state.seed.wrapping_add(1);
            }
            if crate::keys::abandoned(ui.ctx()) {
                return None;
            }
            let Proposal { cmds, sel, .. } = proposal;
            if !cmds.is_empty() {
                out.push(Intent::Command(cmds));
            }
            if let Some(sel) = sel {
                out.push(Intent::cursor(Edit::Selection(sel)));
            }
            return None;
        }
        Some(proposal)
    }

    /// The cursor and the readout for what the pointer is over.
    fn hover(&self, ui: &Ui, band: Rect, p: Pos2, tool: Tool, alt: bool) {
        if tool != Tool::Pointer {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            let at = self.at(band, p);
            readout_at(ui, band, p, &readout(self.lane, self.lane.clamp(at.value)));
            return;
        }
        match self.hit(band, p) {
            Hit::Point(at) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                if let Some(bp) = self.lane.curve.point_at(at) {
                    let dot = pos2(self.x_of(band, at), self.y_of(band, bp.value));
                    readout_at(ui, band, dot, &readout(self.lane, bp.value));
                }
            }
            Hit::Line(..) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                let at = self.at(band, p);
                let says = match alt {
                    true => "bend".to_string(),
                    false => readout(self.lane, self.reads(at.raw)),
                };
                readout_at(ui, band, p, &says);
            }
            Hit::Lift(_) | Hit::Tilt(..) | Hit::Squeeze(_) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            Hit::Empty => ui.ctx().set_cursor_icon(CursorIcon::Text),
        }
    }

    /// What a drag that starts here has hold of.
    fn take_hold(
        &mut self,
        band: Rect,
        p: Pos2,
        press: At,
        tool: Tool,
        alt: bool,
        out: &mut Vec<Intent>,
    ) -> Grab {
        match tool {
            Tool::Pencil => return Grab::Stroke { last: press.raw },
            Tool::Steps => return Grab::Steps { last: press.raw },
            Tool::Line => return Grab::Line { press },
            Tool::Shape => return Grab::Stamp { press },
            Tool::Pointer => {}
        }
        match self.hit(band, p) {
            Hit::Point(at) => {
                let value = self.lane.curve.point_at(at).map_or(press.value, |bp| bp.value);
                // Grabbing an unselected point selects it, so a drag always
                // moves what is under the pointer.
                if !self.sel.has_point(self.lane.id, at) {
                    let mut sel = self.fresh();
                    sel.select_point(self.lane.id, at);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
                Grab::Points { at, value, press }
            }
            Hit::Line(Some(a), Some(_)) if alt => Grab::Bend { a },
            Hit::Line(a, b) => Grab::Segment { a, b, press },
            Hit::Lift(range) => Grab::Lift { range, press },
            Hit::Tilt(range, left) => Grab::Tilt { range, left, press },
            Hit::Squeeze(range) => {
                let about = ops::points::middle(self.doc, range).unwrap_or(press.value);
                Grab::Squeeze {
                    range,
                    about,
                    press,
                }
            }
            Hit::Empty => Grab::Range { anchor: press.raw },
        }
    }

    /// Take in where the pointer is now, for the tools that draw as they go.
    fn follow(&mut self, grab: Grab, now: At) -> Grab {
        let travel = self.lane.travel(self.lane.clamp(now.value));
        let next = match grab {
            Grab::Stroke { last } => {
                draw_on(&mut self.state.stroke, last, (now.raw, travel));
                Grab::Stroke { last: now.raw }
            }
            Grab::Steps { last } => {
                let step = self.cell();
                let cell = |t: MusicalTime| MusicalTime(t.0.div_euclid(step.0) * step.0);
                let (lo, hi) = (cell(last.min(now.raw)), cell(last.max(now.raw)));
                let stroke = &mut self.state.stroke;
                stroke.retain(|s| s.0 < lo || s.0 > hi);
                let mut t = lo;
                // Few enough: a drag across a screen at the finest grid.
                for _ in 0..4096 {
                    if t > hi {
                        break;
                    }
                    let i = stroke.partition_point(|s| s.0 < t);
                    stroke.insert(i, (t, travel));
                    t = t + step;
                }
                Grab::Steps { last: now.raw }
            }
            other => other,
        };
        self.state.grab = Some((self.lane.id, next));
        next
    }

    /// A step's length: the grid's, or a sixteenth with the grid off. Alt does
    /// not let go of it, since steps are what is being drawn.
    fn cell(&self) -> MusicalTime {
        let step = match self.snap.on {
            true => self.snap.grid,
            false => MusicalTime::note(16),
        };
        MusicalTime(step.0.max(1))
    }

    /// What the gesture would do if the button came up now.
    fn propose(&self, band: Rect, grab: Grab, now: At, mods: egui::Modifiers) -> Proposal {
        let (track, lane) = (self.track, self.lane.id);
        let says = |v: f64| Some(readout(self.lane, self.lane.clamp(v)));
        let by = |dv: f64| Some(delta(self.lane, dv));
        let replace = |edit: Option<ops::points::Rewrite>| {
            edit.map(|e| vec![e.command(track, lane)]).unwrap_or_default()
        };
        match grab {
            Grab::Points { at, value, press } => {
                let mine = self.mine();
                // The point in hand lands on the grid, and the rest keep
                // their places about it. Shift holds the time, Ctrl the value.
                let to = self.snap.nearest(MusicalTime(at.0 + now.raw.0 - press.raw.0));
                let dt = match mods.shift {
                    true => MusicalTime::ZERO,
                    false => MusicalTime(to.0 - at.0),
                };
                let y = self.y_of(band, value) + now.y - press.y;
                let dv = match mods.command {
                    true => 0.0,
                    false => self.value_at(band, y) - value,
                };
                let (cmds, landed) = ops::points::drag(&mine, dt, dv, self.lane.range());
                let mut sel = self.sel.clone();
                sel.reseat_points(lane, landed.iter().map(|(_, at)| *at));
                Proposal {
                    cmds,
                    sel: Some(sel),
                    says: says(value + dv),
                    ..Proposal::default()
                }
            }
            Grab::Segment { a, b, press } => {
                let ends: Vec<_> = [a, b]
                    .into_iter()
                    .flatten()
                    .filter_map(|at| self.reference(at))
                    .collect();
                let dv = now.value - press.value;
                let (cmds, _) =
                    ops::points::drag(&ends, MusicalTime::ZERO, dv, self.lane.range());
                Proposal {
                    cmds,
                    says: by(dv),
                    ..Proposal::default()
                }
            }
            Grab::Bend { a } => {
                let (Some(from), (_, Some(to))) = (self.reference(a), self.ends(a)) else {
                    return Proposal::default();
                };
                let span = to.value - from.value;
                if span.abs() < 1e-9 {
                    return Proposal {
                        says: Some("flat: nothing to bend".into()),
                        ..Proposal::default()
                    };
                }
                // The line goes through the pointer half way along.
                let mid = ((now.value - from.value) / span).clamp(0.02, 0.98);
                let tension = (tension_for_midpoint(mid) * 100.0).round() / 100.0;
                let interp = match from.interp {
                    Interp::Hold => Interp::Linear,
                    other => other,
                };
                Proposal {
                    cmds: vec![from.set(from.at, from.value, interp, tension)],
                    says: Some(format!("bend {:+.0}", tension * 100.0)),
                    ..Proposal::default()
                }
            }
            Grab::Range { anchor } => {
                let from = MusicalTime(self.snap.nearest(anchor).0.max(0));
                let range = LaneRange::new(track, lane, from, now.tick);
                let mut sel = self.fresh();
                if !range.is_empty() {
                    sel.select_range(self.doc, range);
                }
                Proposal {
                    sel: Some(sel),
                    range: Some(range),
                    says: Some({
                        let at = |t| {
                            let b = self.doc.tempo.bar_beat_at(t);
                            format!("{}.{}", b.bar, b.beat)
                        };
                        format!("{} – {}", at(range.from), at(range.to))
                    }),
                    ..Proposal::default()
                }
            }
            Grab::Lift { range, press } => {
                let dv = now.value - press.value;
                let how = Shaping::Offset {
                    left: dv,
                    right: dv,
                };
                Proposal {
                    cmds: replace(ops::points::reshape(self.doc, range, ramp_for(range), how)),
                    says: by(dv),
                    ..Proposal::default()
                }
            }
            Grab::Tilt { range, left, press } => {
                let dv = now.value - press.value;
                let how = match left {
                    true => Shaping::Offset {
                        left: dv,
                        right: 0.0,
                    },
                    false => Shaping::Offset {
                        left: 0.0,
                        right: dv,
                    },
                };
                Proposal {
                    cmds: replace(ops::points::reshape(self.doc, range, ramp_for(range), how)),
                    says: by(dv),
                    ..Proposal::default()
                }
            }
            Grab::Squeeze {
                range,
                about,
                press,
            } => {
                let by = f64::from(((press.y - now.y) / SQUEEZE).clamp(-4.0, 3.0)).exp2();
                let how = Shaping::Scale { about, by };
                Proposal {
                    cmds: replace(ops::points::reshape(self.doc, range, ramp_for(range), how)),
                    says: Some(format!("×{by:.2}")),
                    ..Proposal::default()
                }
            }
            Grab::Stroke { .. } => {
                let stroke = &self.state.stroke;
                let (Some(first), Some(last)) = (stroke.first(), stroke.last()) else {
                    return Proposal::default();
                };
                let range = LaneRange::new(track, lane, first.0, last.0);
                let sight = Sight {
                    beat: self.view.beat_at(first.0),
                    height: f64::from(band.height() - 2.0 * PAD),
                };
                let points = shapes::freehand(stroke, sight, self.lane);
                Proposal {
                    cmds: ops::points::draw(self.doc, range, points).into_iter().collect(),
                    says: says(now.value),
                    ..Proposal::default()
                }
            }
            Grab::Steps { .. } => {
                let stroke = &self.state.stroke;
                let (Some(first), Some(last)) = (stroke.first(), stroke.last()) else {
                    return Proposal::default();
                };
                // Up to the tick before the cell after the last: what follows
                // reads as it did.
                let end = MusicalTime(last.0 .0 + self.cell().0 - 1);
                let range = LaneRange::new(track, lane, first.0, end);
                let cells: Vec<_> = stroke.iter().map(|(at, t)| (*at, self.lane.value(*t))).collect();
                Proposal {
                    cmds: ops::points::write(self.doc, range, shapes::steps(&cells))
                        .into_iter()
                        .collect(),
                    says: says(now.value),
                    ..Proposal::default()
                }
            }
            Grab::Line { press } => {
                let range = LaneRange::new(track, lane, press.tick, now.tick);
                let (a, b) = match press.tick <= now.tick {
                    true => (press.value, now.value),
                    false => (now.value, press.value),
                };
                let points = vec![
                    Breakpoint::new(range.from, a, Interp::Linear),
                    Breakpoint::new(range.to, b, Interp::Linear),
                ];
                Proposal {
                    cmds: ops::points::draw(self.doc, range, points).into_iter().collect(),
                    says: says(now.value),
                    ..Proposal::default()
                }
            }
            Grab::Stamp { press } => {
                let range = LaneRange::new(track, lane, press.tick, now.tick);
                let cycle = self.state.rate.ticks(self.doc, self.snap, range.from);
                let (a, b) = (self.lane.clamp(press.value), self.lane.clamp(now.value));
                let wave = shapes::wave(
                    self.state.shape,
                    range.from,
                    range.to,
                    cycle,
                    a,
                    b,
                    self.state.seed,
                );
                Proposal {
                    cmds: ops::points::write(self.doc, range, wave).into_iter().collect(),
                    says: Some(format!(
                        "{} {} → {}",
                        self.state.shape.name(),
                        readout(self.lane, a),
                        readout(self.lane, b)
                    )),
                    ..Proposal::default()
                }
            }
        }
    }

    /// The presses: add a point, take one out, select one, let go of a
    /// stretch.
    fn clicks(&mut self, ui: &Ui, resp: &Response, band: Rect, out: &mut Vec<Intent>) {
        let (track, lane) = (self.track, self.lane.id);
        let Some(p) = resp.interact_pointer_pos() else {
            return;
        };
        let at = self.at(band, p);
        let tool = self.state.tool;

        if resp.secondary_clicked() {
            // The menu is about what was under the pointer when it opened.
            let hit = self.hit(band, p);
            self.state.menu = Some((lane, hit, at));
            if let Hit::Point(point) = hit {
                if !self.sel.has_point(lane, point) {
                    let mut sel = self.fresh();
                    sel.select_point(lane, point);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
            }
            return;
        }

        if resp.twice() && tool == Tool::Pointer {
            match self.point_at(band, p) {
                // Twice on a point takes it out.
                Some(bp) => out.push(Intent::Command(vec![AutomationCommand::RemovePoint {
                    track,
                    lane,
                    at: bp.at,
                }
                .into()])),
                None => out.extend(self.add_point(band, p)),
            }
            return;
        }

        if !resp.clicked() {
            return;
        }
        match tool {
            Tool::Pointer => {}
            // A click with a drawing tool is the shortest stroke there is.
            Tool::Pencil | Tool::Line => {
                out.extend(self.add_point(band, p));
                return;
            }
            Tool::Steps => {
                let step = self.cell();
                let from = MusicalTime(at.raw.0.div_euclid(step.0) * step.0);
                let range = LaneRange::new(track, lane, from, MusicalTime(from.0 + step.0 - 1));
                let value = self.lane.clamp(at.value);
                let points = shapes::steps(&[(from, value)]);
                out.extend(ops::points::write(self.doc, range, points).map(|c| Intent::Command(vec![c])));
                return;
            }
            Tool::Shape => return,
        }

        let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        let fresh_key = resp.id.with("fresh");
        let fresh = ui.data_mut(|d| d.remove_temp::<MusicalTime>(fresh_key));
        let mut sel = self.sel.clone();
        match self.point_at(band, p) {
            // Selected by the press already.
            Some(bp) if fresh == Some(bp.at) => return,
            Some(bp) if additive => sel.toggle_point(lane, bp.at),
            Some(bp) => {
                sel = self.fresh();
                sel.select_point(lane, bp.at);
            }
            // A click on the lane's background lets go of its points and its
            // stretch and selects its track, the same as a click on the empty
            // part of a track row.
            None if !additive => sel = self.fresh(),
            None => return,
        }
        out.push(Intent::cursor(Edit::Selection(sel)));
    }

    /// Put a point where the pointer is — on the line, if the pointer is on
    /// the line, so that adding one does not move the curve.
    fn add_point(&self, band: Rect, p: Pos2) -> Vec<Intent> {
        let at = self.at(band, p);
        let on_line = self.y_of(band, self.reads(at.tick));
        let value = match (on_line - p.y).abs() <= NEAR && self.lane.drives() {
            true => self.reads(at.tick),
            false => self.lane.clamp(at.value),
        };
        // It takes the shape of the line it lands on, so a point put on a
        // step stays a step.
        let interp = match self.ends(at.tick).0 {
            Some(before) if before.interp == Interp::Hold => Interp::Hold,
            // There is nothing between one sound and another.
            _ if matches!(self.lane.target.midi(), Some((Message::Program, _))) => Interp::Hold,
            _ => Interp::Linear,
        };
        let mut sel = self.fresh();
        sel.select_point(self.lane.id, at.tick);
        vec![
            Intent::Command(vec![AutomationCommand::SetPoint {
                track: self.track,
                lane: self.lane.id,
                at: at.tick,
                value,
                interp,
                tension: 0.0,
            }
            .into()]),
            Intent::cursor(Edit::Selection(sel)),
        ]
    }

    // -- the menu ----------------------------------------------------------

    fn menu(&mut self, resp: &Response, band: Rect, out: &mut Vec<Intent>) {
        let (track, lane) = (self.track, self.lane.id);
        let Some((_, hit, at)) = self.state.menu.filter(|(id, ..)| *id == lane) else {
            return;
        };
        let mut shown = false;
        resp.context_menu(|ui| {
            shown = true;
            ui.set_min_width(190.0);
            let act = |out: &mut Vec<Intent>, id: &str| out.push(Intent::act(id));
            if let Hit::Point(point) = hit {
                if ui.button("Value…").clicked() {
                    let value = self.lane.curve.point_at(point).map_or(at.value, |p| p.value);
                    let pos = pos2(self.x_of(band, point), self.y_of(band, value));
                    self.state.typing = Some(Typing {
                        track,
                        lane,
                        what: Typed::Points,
                        text: readout(self.lane, value),
                        at: pos,
                        focused: false,
                    });
                    ui.close();
                }
                ui.separator();
                let shape = self.lane.curve.point_at(point);
                for (name, verb, interp) in [
                    ("Line to the Next", "automation.shape-line", Interp::Linear),
                    ("Curve to the Next", "automation.shape-smooth", Interp::Smooth),
                    ("Step: Hold to the Next", "automation.shape-hold", Interp::Hold),
                ] {
                    let on = shape.is_some_and(|p| p.interp == interp);
                    if ui.selectable_label(on, name).clicked() {
                        act(out, verb);
                        ui.close();
                    }
                }
                let bent = shape.is_some_and(|p| p.tension != 0.0);
                if ui.add_enabled(bent, egui::Button::new("Straighten")).clicked() {
                    out.push(Intent::act_with("automation.bend-points", Value::Number(0.0)));
                    ui.close();
                }
                ui.separator();
                if ui.button("Delete").clicked() {
                    act(out, "automation.delete-points");
                    ui.close();
                }
                ui.separator();
            } else if ui.button("Add Point Here").clicked() {
                let p = pos2(self.x_of(band, at.raw), at.y);
                out.extend(self.add_point(band, p));
                ui.close();
            }

            if let Some(range) = self.range() {
                ui.menu_button("Fill Stretch With", |ui| {
                    for shape in Shape::ALL {
                        if ui.button(shape.name()).clicked() {
                            self.state.shape = shape;
                            out.push(Intent::act_with(
                                "automation.fill-shape",
                                Value::Text(self.fill(shape, range)),
                            ));
                            ui.close();
                        }
                    }
                });
                if ui.button("Flatten to a Value…").clicked() {
                    let value = self.reads(range.from);
                    self.state.type_into(track, lane, readout(self.lane, value), pos2(self.x_of(band, range.from), band.min.y));
                    ui.close();
                }
                if ui.button("Duplicate Stretch").clicked() {
                    act(out, "automation.duplicate");
                    ui.close();
                }
                if ui.button("Clear Stretch").clicked() {
                    act(out, "automation.delete-points");
                    ui.close();
                }
            }
            if self.sel.point_count() > 0 || self.range().is_some() {
                if ui.button("Copy").clicked() {
                    act(out, "automation.copy-points");
                    ui.close();
                }
                if ui.button("Simplify").clicked() {
                    act(out, "automation.thin-points");
                    ui.close();
                }
            }
            let paste = ui
                .add_enabled(self.state.can_paste, egui::Button::new("Paste Here"))
                .on_disabled_hover_text("No automation has been copied");
            if paste.clicked() {
                // The paste goes where a stretch starts: one of no length,
                // where the pointer was.
                let mut sel = self.fresh();
                sel.set_range(Some(LaneRange::new(track, lane, at.tick, at.tick)));
                out.push(Intent::cursor(Edit::Selection(sel)));
                act(out, "automation.paste-points");
                ui.close();
            }
            let any = !self.lane.curve.points().is_empty();
            if ui.add_enabled(any, egui::Button::new("Select All on Lane")).clicked() {
                let mut sel = self.fresh();
                for p in self.lane.curve.points() {
                    sel.add_point(lane, p.at);
                }
                out.push(Intent::cursor(Edit::Selection(sel)));
                ui.close();
            }
            out.extend(crate::modulation::menu(ui, self.doc, track, self.lane.target));
            if applause_edit::ops::follow::can_follow(self.lane.target)
                && ui.button("Follow a Sound…").clicked()
            {
                out.push(Intent::Follow(track, self.lane.target));
                ui.close();
            }
            ui.separator();
            ui.menu_button("Tool", |ui| {
                for tool in Tool::ALL {
                    let on = self.state.tool == tool;
                    if ui.selectable_label(on, tool.name()).on_hover_text(tool.tip()).clicked() {
                        self.state.tool = tool;
                        ui.close();
                    }
                }
                ui.separator();
                ui.menu_button(format!("Shape: {}", self.state.shape.name()), |ui| {
                    for shape in Shape::ALL {
                        if ui.selectable_label(self.state.shape == shape, shape.name()).clicked() {
                            self.state.shape = shape;
                            self.state.tool = Tool::Shape;
                            ui.close();
                        }
                    }
                });
                ui.menu_button(format!("Every: {}", self.state.rate.name()), |ui| {
                    for (rate, name) in Rate::all() {
                        if ui.selectable_label(self.state.rate == rate, name).clicked() {
                            self.state.rate = rate;
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            let bypass = match self.lane.bypass {
                true => "Turn Lane On",
                false => "Bypass Lane",
            };
            if ui.button(bypass).clicked() {
                out.push(Intent::Command(vec![AutomationCommand::SetLaneBypass {
                    track,
                    lane,
                    bypass: !self.lane.bypass,
                }
                .into()]));
                ui.close();
            }
            if ui.add_enabled(any, egui::Button::new("Clear Lane")).clicked() {
                let whole = LaneRange::new(track, lane, MusicalTime::ZERO, MusicalTime(i64::MAX / 4));
                out.push(Intent::Command(vec![ops::points::clear(whole).command(track, lane)]));
                ui.close();
            }
            if ui.button("Remove Lane").clicked() {
                out.push(Intent::Command(vec![
                    AutomationCommand::RemoveLane { track, lane }.into()
                ]));
                ui.close();
            }
        });
        if !shown && !resp.secondary_clicked() {
            self.state.menu = None;
        }
    }

    /// What `automation.fill-shape` is told, to fill the stretch between the
    /// lowest and highest of what it reads now — or the whole lane's height
    /// if it reads one value.
    fn fill(&self, shape: Shape, range: LaneRange) -> String {
        let rate = self.state.rate.ticks(self.doc, self.snap, range.from);
        format!("{} {}", shape.id(), rate.0)
    }

    /// The field a value is being typed into, if it is this lane's.
    fn typing(&mut self, ui: &Ui, out: &mut Vec<Intent>) {
        let Some(mut typing) = self.state.typing.clone().filter(|t| t.lane == self.lane.id) else {
            return;
        };
        let mut open = true;
        let mut entered = None;
        egui::Area::new(crate::pane::id(("lane-typing", self.lane.id.get())))
            .order(egui::Order::Foreground)
            .fixed_pos(typing.at + vec2(8.0, -10.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let field = egui::TextEdit::singleline(&mut typing.text)
                        .desired_width(64.0)
                        .show(ui);
                    let resp = field.response;
                    crate::a11y::text(&resp, "Automation value".into(), &typing.text);
                    if !typing.focused {
                        typing.focused = true;
                        resp.request_focus();
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(typing.text.chars().count()),
                        );
                        let mut state = field.state;
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), resp.id);
                    }
                    if resp.lost_focus() {
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            entered = parse(self.lane, &typing.text);
                        }
                        open = false;
                    }
                });
            });
        self.state.typing = open.then_some(typing.clone());
        let Some(value) = entered else {
            return;
        };
        let value = self.lane.clamp(value);
        let (track, lane) = (typing.track, typing.lane);
        let number = Value::Number(value);
        match typing.what {
            Typed::Points => out.push(Intent::act_with("automation.set-point-value", number)),
            Typed::Header if self.range().is_some() => {
                out.push(Intent::act_with("automation.set-stretch-value", number));
            }
            Typed::Header if !self.mine().is_empty() => {
                out.push(Intent::act_with("automation.set-point-value", number));
            }
            // Nothing on the lane: the value is the control's own.
            Typed::Header if !self.lane.drives() && self.lane.curve.points().is_empty() => {
                let cmd = applause_edit::pass::move_to(self.doc, track, self.lane.target, value);
                out.extend(cmd.map(|c| Intent::Command(vec![c])));
            }
            Typed::Header => {
                let at = MusicalTime(self.snap.nearest(self.playhead).0.max(0));
                out.push(Intent::Command(vec![AutomationCommand::SetPoint {
                    track,
                    lane,
                    at,
                    value,
                    interp: Interp::Linear,
                    tension: 0.0,
                }
                .into()]));
            }
        }
    }

    // -- painting ----------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        ui: &Ui,
        band: Rect,
        vis: &Ticks,
        seen: Option<&BreakpointCurve>,
        moved: Option<&Selection>,
        proposal: &Option<Proposal>,
        hover: Option<Hit>,
    ) {
        // With the start of the song at the lane's left edge, a point and
        // the transport's ring there are drawn whole: half of each is over
        // the edge, where nothing else of the lane can be.
        let at_start = self.x_of(band, MusicalTime::ZERO) >= band.min.x - 0.5;
        let clip = match at_start {
            true => Rect::from_min_max(band.min - vec2(5.0, 0.0), band.max),
            false => band,
        };
        let p = ui.painter_at(clip);
        // A hairline, so a stack of lanes reads as a stack rather than as one
        // tall dark band with curves in it.
        p.line_segment(
            [band.left_top(), band.right_top()],
            Stroke::new(1.0, theme::void()),
        );
        let named = self.paint_scale(&p, band);

        let curve = seen.unwrap_or(&self.lane.curve);
        let sel = moved.unwrap_or(self.sel);
        let range = proposal
            .as_ref()
            .and_then(|p| p.range)
            .or_else(|| sel.range_on(self.lane.id))
            .filter(|r| !r.is_empty());
        if let Some(range) = range {
            self.paint_range(&p, band, range, hover);
        }

        let live = !self.lane.bypass;
        let ink = match live {
            true => theme::lane_curve(),
            false => theme::text_dim().gamma_multiply(0.7),
        };
        if curve.points().is_empty() {
            // Nothing on it: the lane reads where the control rests.
            let y = self.y_of(band, self.rest());
            dashed(&p, band.min.x, band.max.x, y, theme::lane_rest());
            if band.width() > 260.0
                && band.height() >= 24.0
                && self.state.grab.is_none()
                && !self.lane.is_moved()
            {
                // Clear of the line it is about: under it, or over it where
                // the control rests low.
                let (at, anchor) = match y > band.center().y + 4.0 {
                    true => (y - 5.0, Align2::CENTER_BOTTOM),
                    false => (y + 5.0, Align2::CENTER_TOP),
                };
                p.text(
                    pos2(band.center().x, at),
                    anchor,
                    match self.state.tool {
                        Tool::Pointer => "double-click for a point  ·  drag to pick a stretch  ·  right-click for more",
                        Tool::Pencil => "drag to draw",
                        Tool::Line => "drag a ramp",
                        Tool::Steps => "drag to draw steps on the grid",
                        Tool::Shape => "drag from one value to another to stamp the shape",
                    },
                    FontId::proportional(10.0),
                    theme::text_dim().gamma_multiply(0.75),
                );
            }
        } else {
            self.paint_curve(&p, band, vis, curve, sel, ink, live, hover);
        }

        // And where the LFOs and macros take it from there.
        let moving = (self.lane.is_moved() && self.recording.is_none())
            .then(|| self.doc.track(self.track).map(|t| (Moving::of(self.doc), t)))
            .flatten();
        if let Some((moving, t)) = &moving {
            // Three to a point across, so that a fast one is a band and not a beat
            // between it and the screen.
            let n = (band.width() * 3.0) as i64;
            let span = vis.end - vis.start;
            let at = |k: i64| MusicalTime(vis.start.0 + span.0 * k / n.max(1));
            let line = (0..=n).map(at).filter(|at| at.0 >= 0);
            let line = line.map(|at| pos2(self.x_of(band, at), self.y_of(band, moving.value(t, self.lane, at))));
            p.add(egui::Shape::line(line.collect(), Stroke::new(1.0, theme::clip_midi())));
        }

        // What the lane reads where the transport is.
        let x = self.x_of(band, self.playhead);
        // (A lane being ridden reads the hand, which the ride's own end shows.)
        if x >= band.min.x && x <= band.max.x && self.recording.is_none_or(|take| take.is_empty()) {
            let v = match (&moving, curve.points().is_empty()) {
                (Some((moving, t)), _) => moving.value(t, self.lane, self.playhead),
                (None, true) => self.rest(),
                (None, false) => curve.value_at(self.playhead),
            };
            p.circle_stroke(pos2(x, self.y_of(band, v)), 3.5, Stroke::new(1.2, theme::playhead()));
        }

        if let Some(take) = self.recording {
            p.rect_stroke(
                band,
                0.0,
                Stroke::new(1.5, theme::arm_on()),
                egui::StrokeKind::Inside,
            );
            // The ride as it is being made, over what it will replace.
            let lo = take.partition_point(|s| s.0 < vis.start).saturating_sub(1);
            let hi = (take.partition_point(|s| s.0 <= vis.end) + 1).min(take.len());
            let shown: Vec<Breakpoint> = take[lo..hi.max(lo)]
                .iter()
                .map(|(at, value)| Breakpoint::new(*at, *value, Interp::Linear))
                .collect();
            let shown = match shown.len() as f32 > band.width().max(1.0) * 2.0 {
                true => columns(&shown, |at| self.x_of(band, at)),
                false => shown,
            };
            let line: Vec<Pos2> = shown
                .iter()
                .map(|b| pos2(self.x_of(band, b.at), self.y_of(band, b.value)))
                .collect();
            if let Some(now) = line.last().copied() {
                p.add(egui::Shape::line(line, Stroke::new(2.0, theme::arm_on())));
                p.circle_filled(now, 3.0, theme::arm_on());
            }
        }
        self.paint_names(&p, band, named);
    }

    /// The value axis: a few lines at round values, each named in the lane's
    /// own units.
    ///
    /// The lines now, and the names handed back to be drawn last
    /// ([`paint_names`](Self::paint_names)): they sit at the lane's right
    /// edge, clear of where a song's curve begins, on a plate of their own so
    /// a curve passing under one does not tangle with it.
    fn paint_scale(&self, p: &egui::Painter, band: Rect) -> Vec<(f32, String)> {
        let mut named = Vec::new();
        if band.height() < 30.0 {
            return named;
        }
        // The marks that matter most first, then whichever of the rest have
        // room.
        let mut marks = marks(self.lane);
        marks.sort_by_key(|m| !m.2);
        let mut taken: Vec<f32> = Vec::with_capacity(marks.len());
        let font = FontId::monospace(8.5);
        for (value, name, strong) in marks {
            let y = self.y_of(band, value);
            if taken.iter().any(|t| (t - y).abs() < 12.0) {
                continue;
            }
            taken.push(y);
            let ink = theme::grid().gamma_multiply(if strong { 1.0 } else { 0.55 });
            p.line_segment(
                [pos2(band.min.x, y), pos2(band.max.x, y)],
                Stroke::new(1.0, ink),
            );
            named.push((y, name));
        }
        let _ = font;
        named
    }

    /// The scale's names, over everything else in the lane.
    fn paint_names(&self, p: &egui::Painter, band: Rect, named: Vec<(f32, String)>) {
        let font = FontId::monospace(8.5);
        for (y, name) in named {
            let at = pos2(band.max.x - 3.0, y.clamp(band.min.y + 5.0, band.max.y - 5.0));
            let g = p.layout_no_wrap(name, font.clone(), theme::text_dim().gamma_multiply(0.9));
            let r = Align2::RIGHT_CENTER.anchor_size(at, g.size());
            p.rect_filled(r.expand2(vec2(2.0, 0.0)), 2.0, theme::lane().gamma_multiply(0.85));
            p.galley(r.min, g, theme::text_dim());
        }
    }

    fn paint_range(&self, p: &egui::Painter, band: Rect, range: LaneRange, hover: Option<Hit>) {
        let (x0, x1) = (self.x_of(band, range.from), self.x_of(band, range.to));
        let r = Rect::from_min_max(pos2(x0, band.min.y), pos2(x1, band.max.y));
        let gold = theme::selected();
        p.rect_filled(r, 0.0, gold.gamma_multiply(0.13));
        for x in [x0, x1] {
            p.line_segment(
                [pos2(x, band.min.y), pos2(x, band.max.y)],
                Stroke::new(1.0, gold.gamma_multiply(0.8)),
            );
        }
        let Some([left, mid, right]) = self.grips(band, range) else {
            return;
        };
        let lit = |on: bool| match on {
            true => gold,
            false => gold.gamma_multiply(0.6),
        };
        // The corners tilt: each a wedge pointing at its own edge.
        let wedge = |r: Rect, left: bool, on: bool| {
            let pts = match left {
                true => vec![r.left_top(), r.right_top(), r.left_bottom()],
                false => vec![r.left_top(), r.right_top(), r.right_bottom()],
            };
            p.add(egui::Shape::convex_polygon(pts, lit(on), Stroke::NONE));
        };
        wedge(left, true, hover == Some(Hit::Tilt(range, true)));
        wedge(right, false, hover == Some(Hit::Tilt(range, false)));
        // The middle squeezes: two bars closing on each other.
        let on = hover == Some(Hit::Squeeze(range));
        for dy in [1.5, 5.5] {
            let bar = Rect::from_min_size(mid.min + vec2(0.0, dy), vec2(GRIP, 2.0));
            p.rect_filled(bar, 0.0, lit(on));
        }
    }

    /// The curve and its points over what is on screen.
    #[allow(clippy::too_many_arguments)]
    fn paint_curve(
        &self,
        p: &egui::Painter,
        band: Rect,
        vis: &Ticks,
        curve: &BreakpointCurve,
        sel: &Selection,
        ink: Color32,
        live: bool,
        hover: Option<Hit>,
    ) {
        let pts = curve.points();
        // One point either side of the screen, so the lines that cross its
        // edges are drawn.
        let lo = pts.partition_point(|b| b.at < vis.start).saturating_sub(1);
        let hi = (pts.partition_point(|b| b.at <= vis.end) + 1).min(pts.len());
        let shown = &pts[lo..hi];
        // Many points to a pixel — a long take seen whole — are drawn as
        // what a pixel can show of them.
        let fewer = (shown.len() as f32 > band.width().max(1.0) * 2.0)
            .then(|| columns(shown, |at| self.x_of(band, at)));
        let shown = fewer.as_deref().unwrap_or(shown);
        let (left, right) = (band.min.x - 2.0, band.max.x + 2.0);
        let y = |v: f64| self.y_of(band, v);

        let mut line: Vec<Pos2> = Vec::with_capacity(shown.len() * 2 + 4);
        let Some(first) = shown.first() else {
            return;
        };
        if lo == 0 {
            line.push(pos2(left, y(first.value)));
        }
        for pair in shown.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (xa, xb) = (self.x_of(band, a.at), self.x_of(band, b.at));
            line.push(pos2(xa, y(a.value)));
            if a.interp == Interp::Hold {
                line.push(pos2(xb, y(a.value)));
                continue;
            }
            // A straight line in the lane's values is not straight on the
            // screen where the lane's travel is not (decibels, a cutoff), and
            // a bent one is not straight anywhere, nor is one that a change of
            // tempo is on the way of, where the timeline is even in seconds: all
            // are drawn in pieces, only where they are on screen.
            let even = self.view.is_even(a.at, b.at);
            let straight = even && a.interp == Interp::Linear && a.tension == 0.0 && {
                let mid = self.lane.travel((a.value + b.value) * 0.5);
                let chord = (self.lane.travel(a.value) + self.lane.travel(b.value)) * 0.5;
                (mid - chord).abs() < 0.004
            };
            let (from, to) = (xa.max(left), xb.min(right));
            if straight || to - from < 6.0 || xb <= xa {
                continue;
            }
            let pieces = (((to - from) / 5.0) as usize).clamp(2, 160);
            for k in 1..pieces {
                let x = from + (to - from) * k as f32 / pieces as f32;
                let u = match even {
                    true => f64::from((x - xa) / (xb - xa)),
                    false => {
                        let at = self.view.tick_at(x - band.min.x);
                        (at - a.at).0 as f64 / (b.at - a.at).0 as f64
                    }
                };
                line.push(pos2(x, y(a.toward(&b, u))));
            }
        }
        let last = shown[shown.len() - 1];
        line.push(pos2(self.x_of(band, last.at), y(last.value)));
        if hi == pts.len() {
            line.push(pos2(right, y(last.value)));
        }

        if live && band.height() >= 20.0 {
            // A wash under the curve, so a lane is read as a level at a
            // glance: how much, not only what shape.
            let wash = ink.gamma_multiply(0.11);
            let mut mesh = egui::Mesh::default();
            let foot = band.max.y;
            for (i, q) in line.iter().enumerate() {
                mesh.colored_vertex(*q, wash);
                mesh.colored_vertex(pos2(q.x, foot), wash);
                if i > 0 {
                    let n = (i * 2) as u32;
                    mesh.add_triangle(n - 2, n - 1, n);
                    mesh.add_triangle(n - 1, n, n + 1);
                }
            }
            p.add(egui::Shape::mesh(mesh));
        }
        p.add(egui::Shape::line(line, Stroke::new(1.6, ink)));

        // The points themselves, each as large as its neighbours leave room
        // for: a recorded ride or a stamped wave is read as a line with a
        // little bead where it turns, and where they are packed tighter than
        // that, as a line alone.
        let hot = match hover {
            Some(Hit::Point(at)) => Some(at),
            _ => None,
        };
        let edge = Stroke::new(1.0, theme::void());
        let xs: Vec<f32> = shown.iter().map(|b| self.x_of(band, b.at)).collect();
        for (i, bp) in shown.iter().enumerate() {
            let c = pos2(xs[i], y(bp.value));
            if c.x < band.min.x - DOT || c.x > band.max.x + DOT {
                continue;
            }
            let chosen = sel.has_point(self.lane.id, bp.at);
            let hovered = hot == Some(bp.at);
            let before = i.checked_sub(1).map_or(f32::INFINITY, |j| c.x - xs[j]);
            let after = xs.get(i + 1).map_or(f32::INFINITY, |x| x - c.x);
            let room = before.min(after);
            let fill = match chosen {
                true => theme::selected(),
                false => theme::lane_point(),
            };
            if !chosen && !hovered && room < ROOMY {
                if room >= BEAD {
                    p.circle_filled(c, 1.6, fill);
                }
                continue;
            }
            let r = match hovered {
                true => DOT + 1.5,
                false => DOT,
            };
            match bp.interp {
                // A step is square, as what it draws is.
                Interp::Hold => {
                    let sq = Rect::from_center_size(c, vec2(r * 2.0, r * 2.0));
                    p.rect_filled(sq, 0.0, fill);
                    p.rect_stroke(sq, 0.0, edge, egui::StrokeKind::Outside);
                }
                _ => {
                    p.circle(c, r + 0.25, fill, edge);
                }
            }
        }
    }
}

/// Points that come many to a pixel column, as the few each column needs:
/// the one the line comes into it by, the highest and the lowest there, and
/// the one it leaves by. Drawn, it is the same line; it is no longer as long
/// as the take, and nothing has been worked out for the points left out.
fn columns(points: &[Breakpoint], x: impl Fn(MusicalTime) -> f32) -> Vec<Breakpoint> {
    let mut out: Vec<Breakpoint> = Vec::with_capacity(points.len().min(8_192));
    let mut i = 0;
    while i < points.len() {
        let column = x(points[i].at).floor();
        let (mut low, mut high, mut j) = (i, i, i + 1);
        while j < points.len() && x(points[j].at).floor() == column {
            if points[j].value < points[low].value {
                low = j;
            }
            if points[j].value > points[high].value {
                high = j;
            }
            j += 1;
        }
        // In the order the line passes through them.
        let mut kept = [i, low.min(high), low.max(high), j - 1];
        kept.sort_unstable();
        for (n, k) in kept.iter().enumerate() {
            if n == 0 || *k != kept[n - 1] {
                out.push(points[*k]);
            }
        }
        i = j;
    }
    out
}

/// Points with this much room on screen to either side are drawn whole.
const ROOMY: f32 = 11.0;
/// And with this much, as a bead on the line; closer than it, not at all.
const BEAD: f32 = 5.0;

/// A dashed level line, as **one** shape: egui's own dashes are a shape
/// each, which across a wide lane is a hundred of them for one line.
fn dashed(p: &egui::Painter, x0: f32, x1: f32, y: f32, ink: Color32) {
    const DASH: f32 = 6.0;
    const GAP: f32 = 4.0;
    if !(x1 > x0) || !y.is_finite() {
        return;
    }
    let mut mesh = egui::Mesh::default();
    let (top, bottom) = (y - 0.6, y + 0.6);
    let mut x = x0;
    // Few enough: a lane is as wide as a screen.
    while x < x1 && mesh.vertices.len() < 4_000 {
        let to = (x + DASH).min(x1);
        mesh.add_colored_rect(Rect::from_min_max(pos2(x, top), pos2(to, bottom)), ink);
        x += DASH + GAP;
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Where the transport is this frame, for a control that shows what its lane
/// reads there: told once a frame by the app ([`set_now`]), so a knob deep in
/// a plugin's window need not be handed it through every surface between.
pub fn now(ctx: &egui::Context) -> applause_time::MusicalTime {
    ctx.data(|d| d.get_temp::<i64>(crate::pane::id("transport-now")))
        .map_or(applause_time::MusicalTime::ZERO, applause_time::MusicalTime)
}

/// See [`now`].
pub fn set_now(ctx: &egui::Context, at: applause_time::MusicalTime) {
    ctx.data_mut(|d| d.insert_temp(crate::pane::id("transport-now"), at.0));
}

/// The round values a lane's scale is drawn at, each with its name and
/// whether it is the one that matters most (unity, the centre).
fn marks(lane: &AutomationLane) -> Vec<(f64, String, bool)> {
    let plain = |v: f64, strong: bool| (v, readout(lane, v), strong);
    match lane.target {
        AutomationTarget::TrackGain | AutomationTarget::SendLevel { .. } => {
            let foot = lane.range().0;
            [(6.0, false), (0.0, true), (-6.0, false), (-12.0, false), (-24.0, false), (-48.0, false), (foot, false)]
                .into_iter()
                .map(|(v, strong)| match v {
                    v if v == 0.0 => (v, "0".to_string(), strong),
                    v if v == foot => (v, "−∞".to_string(), strong),
                    _ => (v, format!("{v:+.0}"), strong),
                })
                .collect()
        }
        AutomationTarget::TrackPan => vec![
            (1.0, "R".into(), false),
            (0.0, "C".into(), true),
            (-1.0, "L".into(), false),
        ],
        AutomationTarget::TrackShelf { .. } => [12.0, 6.0, 0.0, -6.0, -12.0]
            .into_iter()
            .map(|v| (v, if v == 0.0 { "0".into() } else { format!("{v:+.0}") }, v == 0.0))
            .collect(),
        AutomationTarget::ShelfFrequency { shelf } => {
            let (rest, others) = match shelf {
                Shelf::Low => (150.0, [2_000.0, 500.0, 50.0, 20.0]),
                Shelf::High => (6_000.0, [20_000.0, 2_000.0, 1_000.0, 500.0]),
            };
            (others.into_iter().map(|v| (v, false)).chain([(rest, true)]))
                .map(|(v, strong)| (v, crate::strip::hz_text(v as f32), strong))
                .collect()
        }
        AutomationTarget::TrackWidth => vec![
            (2.0, "200".into(), false),
            (1.0, "100".into(), true),
            (0.0, "mono".into(), false),
        ],
        AutomationTarget::TrackMute => vec![(1.0, "muted".into(), false), (0.0, "on".into(), false)],
        AutomationTarget::PluginBypass { .. } => {
            vec![(1.0, "out".into(), false), (0.0, "in".into(), false)]
        }
        AutomationTarget::OnChannel {
            message: Message::Program,
            ..
        } => [127.0, 63.0, 0.0].map(|v| (v, format!("{}", v + 1.0), v == 63.0)).into(),
        _ => {
            let (lo, hi) = lane.range();
            vec![plain(hi, false), plain(lane.value(0.5), true), plain(lo, false)]
        }
    }
}

/// Take a stroke on from `last`, where the hand was, to `now`. Whatever it
/// passes over again is drawn over, so a stroke stays one value at each
/// position, whichever way the pointer goes.
pub fn draw_on(stroke: &mut Vec<(MusicalTime, f64)>, last: MusicalTime, now: (MusicalTime, f64)) {
    let (lo, hi) = (last.min(now.0), last.max(now.0));
    stroke.retain(|s| s.0 < lo || s.0 > hi || (s.0 == last && last != now.0));
    let i = stroke.partition_point(|s| s.0 < now.0);
    stroke.insert(i, now);
}

/// A value written beside a point — its readout — in a small box kept inside
/// the band, on the foreground layer so a neighbouring lane does not draw
/// over it.
pub fn readout_at(ui: &Ui, band: Rect, at: Pos2, text: &str) {
    let p = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("lane-readout"),
    ));
    let g = p.layout_no_wrap(text.to_string(), FontId::monospace(10.0), theme::text());
    let size = g.size() + vec2(6.0, 2.0);
    let mut r = Rect::from_min_size(pos2(at.x + 7.0, at.y - size.y - 3.0), size);
    if r.max.x > band.max.x {
        r = r.translate(vec2(-(size.x + 14.0), 0.0));
    }
    if r.min.y < band.min.y - size.y {
        r = r.translate(vec2(0.0, size.y + 6.0));
    }
    p.rect_filled(r, 2.0, theme::void().gamma_multiply(0.9));
    p.galley(r.min + vec2(3.0, 1.0), g, theme::text());
}

/// The value axis: the top of the band is the top of the lane's range.
///
/// It takes the **lane** and not its target because a plugin parameter's span
/// is on the lane. A free function so a test needs no drawable lane.
pub fn y_of(lane: &AutomationLane, band: Rect, value: f64) -> f32 {
    band.max.y - PAD - lane.travel(value) as f32 * (band.height() - 2.0 * PAD).max(1.0)
}

/// And back, clamped at both ends: a drag that leaves the band means "as far
/// as it goes".
pub fn value_at(lane: &AutomationLane, band: Rect, y: f32) -> f64 {
    let t = (band.max.y - PAD - y) / (band.height() - 2.0 * PAD).max(1.0);
    lane.value(f64::from(t).clamp(0.0, 1.0))
}

/// What a lane is called, for its header row. Short, because the chips have
/// to fit beside it.
///
/// `name` is the plugin's own word for the parameter when there is one, or
/// the track a send goes to. The fallback names the processor and the index,
/// which is all a document alone can say about a plugin that did not load.
pub fn label(target: AutomationTarget, name: Option<&str>) -> String {
    match target {
        AutomationTarget::TrackGain => "Volume".into(),
        AutomationTarget::TrackPan => "Pan".into(),
        AutomationTarget::TrackWidth => "Width".into(),
        AutomationTarget::TrackShelf { shelf: Shelf::Low } => "Low shelf".into(),
        AutomationTarget::TrackShelf { shelf: Shelf::High } => "High shelf".into(),
        AutomationTarget::ShelfFrequency { shelf: Shelf::Low } => "Low shelf freq".into(),
        AutomationTarget::ShelfFrequency { shelf: Shelf::High } => "High shelf freq".into(),
        AutomationTarget::TrackMute => "Mute".into(),
        AutomationTarget::SendLevel { dest } => match name {
            Some(n) => format!("Send → {n}"),
            None => format!("Send → {}", dest.get()),
        },
        AutomationTarget::MidiCc { controller } => match name {
            Some(n) => n.to_string(),
            None => format!("CC {controller}"),
        },
        AutomationTarget::OnChannel { .. } => messages::lane(target).unwrap_or_default(),
        AutomationTarget::PitchBend => "Pitch Bend".into(),
        AutomationTarget::Aftertouch => "Aftertouch".into(),
        AutomationTarget::PluginParam { processor, param } => match name {
            Some(n) => n.to_string(),
            None => format!("P{}·{param}", processor.get()),
        },
        AutomationTarget::PluginBypass { processor } => match name {
            Some(n) => format!("{n} bypass"),
            None => format!("P{} bypass", processor.get()),
        },
        AutomationTarget::Mover { mover } => match name {
            Some(n) => n.to_string(),
            None => format!("LFO or macro {}", mover.get()),
        },
    }
}

pub use messages::CONTROLLERS;

/// What a lane of MIDI messages is called where there is room for all of it.
pub fn message_lane(target: AutomationTarget) -> String {
    match target {
        AutomationTarget::MidiCc { .. } => messages::lane(target).unwrap_or_default(),
        _ => label(target, None),
    }
}

/// What the thing a lane drives is called, where its target alone cannot
/// say: the track a send goes to, a plugin's own word for a parameter (from
/// `params`, which only a session can fill in), a controller with a name.
pub fn name_of(
    doc: &Document,
    lane: &AutomationLane,
    params: &BTreeMap<LaneId, String>,
) -> Option<String> {
    match lane.target {
        AutomationTarget::SendLevel { dest } => doc.track(dest).map(|t| t.name.clone()),
        AutomationTarget::PluginParam { .. } => params.get(&lane.id).cloned(),
        AutomationTarget::PluginBypass { processor } => {
            doc.processor(processor).map(crate::rack::name)
        }
        AutomationTarget::MidiCc { .. } => messages::lane(lane.target),
        AutomationTarget::Mover { mover } => doc.mover(mover).map(|m| m.name.clone()),
        _ => None,
    }
}

thread_local! {
    /// What each parameter lane's numbers are numbers of — see [`set_units`].
    static UNITS: std::cell::RefCell<BTreeMap<LaneId, (crate::faces::desk::Unit, applause_session::ParamInfo)>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

/// Tell the lanes what their plugins' parameters are, once a frame: a header
/// that says `1.20 kHz` or `Notch` and not `1200` or `2`. Only a session can
/// say, and a readout is asked for in a dozen places that have none.
pub fn set_units(units: BTreeMap<LaneId, (crate::faces::desk::Unit, applause_session::ParamInfo)>) {
    UNITS.with(|u| *u.borrow_mut() = units);
}

/// What a parameter is measured in, as far as its name and span say. A
/// plugin gives no unit apart from them: the built-ins end a name with one
/// (`attack ms`, `gain dB`), and a span of 20 to 20 000 that travels
/// logarithmically is a frequency whatever it is called.
pub fn unit_of(info: &applause_session::ParamInfo) -> crate::faces::desk::Unit {
    use crate::faces::desk::Unit;
    let name = info.name.to_lowercase();
    let ends = |with: &str| name.ends_with(with);
    match () {
        _ if !info.choices.is_empty() || info.stepped => Unit::Plain,
        _ if ends(" db") || ends("(db)") => Unit::Db,
        _ if ends(" ms") || ends("(ms)") => Unit::Ms,
        _ if ends(" hz") || ends("(hz)") => Unit::Hz,
        _ if ends(" octaves") => Unit::Octaves,
        _ if ends("ratio") => Unit::Ratio,
        _ if info.logarithmic && info.min >= 10.0 && info.max >= 500.0 => Unit::Hz,
        _ if info.min == 0.0 && info.max == 1.0 => Unit::Percent,
        _ => Unit::Plain,
    }
}

/// A plugin parameter's value as its lane says it: in its unit, or by the
/// name of the choice it is.
fn said(lane: &AutomationLane, value: f64) -> String {
    UNITS.with(|u| match u.borrow().get(&lane.id) {
        Some((unit, info)) => unit.say(info, value as f32),
        None => crate::inspector::sig3(value),
    })
}

/// A value in the units the lane's target is measured in.
pub fn readout(lane: &AutomationLane, value: f64) -> String {
    match lane.target {
        AutomationTarget::TrackGain | AutomationTarget::SendLevel { .. } => {
            match value <= lane.range().0 + 0.05 {
                // The foot of the lane: a fader that is off, a send that is shut.
                true => "−∞ dB".into(),
                false => format!("{value:+.1} dB"),
            }
        }
        AutomationTarget::TrackPan => match value {
            v if v < -0.005 => format!("L{:.0}", -v * 100.0),
            v if v > 0.005 => format!("R{:.0}", v * 100.0),
            _ => "C".into(),
        },
        AutomationTarget::TrackWidth => crate::strip::width_text(value as f32),
        AutomationTarget::TrackShelf { .. } => format!("{value:+.1} dB"),
        AutomationTarget::ShelfFrequency { .. } => format!("{value:.0} Hz"),
        AutomationTarget::TrackMute => match value >= 0.5 {
            true => "muted".into(),
            false => "on".into(),
        },
        AutomationTarget::PluginBypass { .. } => match value >= 0.5 {
            true => "bypassed".into(),
            false => "in".into(),
        },
        AutomationTarget::OnChannel {
            message: Message::Program,
            channel,
        } => messages::program(value, Some(channel)),
        AutomationTarget::MidiCc { .. } | AutomationTarget::Aftertouch => format!("{value:.0}"),
        // Signed, because the centre is "not bent", and an unsigned "0" would
        // look like the bottom of the range.
        AutomationTarget::PitchBend
        | AutomationTarget::OnChannel {
            message: Message::PitchBend,
            ..
        } => format!("{value:+.0}"),
        AutomationTarget::OnChannel { .. } => format!("{value:.0}"),
        // The parameter editor's format, so the lane and the slider agree: a
        // cutoff lane reads "12360", not "12360.00".
        AutomationTarget::PluginParam { .. } => said(lane, value),
        AutomationTarget::Mover { .. } => format!("{:.0} %", value * 100.0),
    }
}

/// How far something has been moved, in the lane's units.
pub fn delta(lane: &AutomationLane, by: f64) -> String {
    match lane.target {
        AutomationTarget::TrackGain | AutomationTarget::SendLevel { .. } => format!("{by:+.1} dB"),
        AutomationTarget::TrackPan => format!("{:+.0}", by * 100.0),
        AutomationTarget::TrackWidth => format!("{:+.0}%", by * 100.0),
        AutomationTarget::Mover { .. } => format!("{:+.0} %", by * 100.0),
        AutomationTarget::TrackShelf { .. } => format!("{by:+.1} dB"),
        AutomationTarget::ShelfFrequency { .. } => format!("{by:+.0} Hz"),
        AutomationTarget::TrackMute | AutomationTarget::PluginBypass { .. } => {
            readout(lane, by.max(0.0))
        }
        AutomationTarget::MidiCc { .. }
        | AutomationTarget::Aftertouch
        | AutomationTarget::PitchBend
        | AutomationTarget::OnChannel { .. } => format!("{by:+.0}"),
        AutomationTarget::PluginParam { .. } => match by >= 0.0 {
            true => format!("+{}", crate::inspector::sig3(by)),
            false => crate::inspector::sig3(by),
        },
    }
}

/// The one-letter chip for a lane's automation mode, and whether it is armed.
pub fn mode_chip(mode: AutoMode) -> (&'static str, bool) {
    match mode {
        AutoMode::Read => ("R", false),
        AutoMode::Touch => ("T", true),
        AutoMode::Latch => ("L", true),
        AutoMode::Write => ("W", true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::Scale;
    use applause_model::ids::ProcessorId;

    #[test]
    fn a_parameters_lane_says_what_its_numbers_are_numbers_of() {
        use crate::faces::desk::Unit;
        use applause_session::ParamInfo;
        let mut cutoff = ParamInfo::new(1, "cutoff", 20.0, 20_000.0, 1_000.0);
        cutoff.logarithmic = true;
        let attack = ParamInfo::new(2, "attack ms", 0.1, 200.0, 10.0);
        let gain = ParamInfo::new(3, "gain dB", -24.0, 24.0, 0.0);
        let mix = ParamInfo::new(4, "mix", 0.0, 1.0, 0.5);
        let q = ParamInfo::new(5, "Q", 0.1, 18.0, 0.7);
        let shape = ParamInfo::choice(6, "shape", &["Bell", "Notch"], 0.0);
        assert_eq!(unit_of(&cutoff), Unit::Hz);
        assert_eq!(unit_of(&attack), Unit::Ms);
        assert_eq!(unit_of(&gain), Unit::Db);
        assert_eq!(unit_of(&mix), Unit::Percent);
        assert_eq!(unit_of(&q), Unit::Plain);
        assert_eq!(unit_of(&shape), Unit::Plain);

        let lane = |id: u64, info: &ParamInfo| {
            AutomationLane::new(
                LaneId(id),
                AutomationTarget::PluginParam { processor: applause_model::ids::ProcessorId(1), param: info.id },
                0.0,
            )
        };
        // Unknown to the app (the plugin is not loaded): a bare number.
        assert_eq!(readout(&lane(1, &cutoff), 1_200.0), "1200");
        set_units(
            [(1, &cutoff), (2, &attack), (3, &gain), (4, &mix), (6, &shape)]
                .into_iter()
                .map(|(id, info)| (LaneId(id), (unit_of(info), info.clone())))
                .collect(),
        );
        assert_eq!(readout(&lane(1, &cutoff), 1_200.0), "1.20 kHz");
        assert_eq!(readout(&lane(2, &attack), 35.0), "35.0 ms");
        assert_eq!(readout(&lane(3, &gain), -6.0), "-6.0 dB");
        assert_eq!(readout(&lane(4, &mix), 0.4), "40 %");
        assert_eq!(readout(&lane(6, &shape), 1.0), "Notch");
        set_units(BTreeMap::new());
    }

    #[test]
    fn points_that_come_many_to_a_pixel_are_drawn_as_what_a_pixel_shows() {
        // A tick is a tenth of a pixel. Three columns: a zig-zag in the
        // first, one point in the second, a fall in the third.
        let x = |at: MusicalTime| at.0 as f32 * 0.1;
        let bp = |at: i64, value: f64| Breakpoint::new(MusicalTime(at), value, Interp::Linear);
        let line = [
            bp(101, 5.0),
            bp(103, 9.0),
            bp(105, 1.0),
            bp(107, 4.0),
            bp(109, 6.0),
            bp(115, 6.0),
            bp(120, 2.0),
            bp(122, 3.0),
            bp(129, 8.0),
        ];
        let kept: Vec<(i64, f64)> = columns(&line, x).iter().map(|p| (p.at.0, p.value)).collect();
        assert_eq!(
            kept,
            vec![(101, 5.0), (103, 9.0), (105, 1.0), (109, 6.0), (115, 6.0), (120, 2.0), (129, 8.0)],
            "in, highest, lowest and out of each column, in the order they come"
        );
        assert!(columns(&[], x).is_empty());
        assert_eq!(columns(&line[..1], x), vec![line[0]]);
        // However many there are, no more than four to a column.
        let dense: Vec<Breakpoint> = (0..10_000).map(|i| bp(i, ((i * 7919) % 100) as f64)).collect();
        assert!(columns(&dense, x).len() <= 1_000 * 4);
        assert!(columns(&dense, |at| at.0 as f32 * 0.001).len() <= 10 * 4);
    }

    fn param_target() -> AutomationTarget {
        AutomationTarget::PluginParam {
            processor: ProcessorId(3),
            param: 1,
        }
    }

    fn lane_on(target: AutomationTarget, scale: Option<Scale>) -> AutomationLane {
        let lane = AutomationLane::new(LaneId(1), target, 0.0);
        match scale {
            Some(s) => lane.scaled(s),
            None => lane,
        }
    }

    #[test]
    fn a_value_put_back_where_it_was_reads_the_same_number() {
        let band = Rect::from_min_size(pos2(0.0, 100.0), vec2(400.0, LANE_H));
        let cutoff = Scale::new(20.0, 20_000.0).logarithmic();
        for (lane, values) in [
            (
                lane_on(AutomationTarget::TrackGain, None),
                vec![-60.0, -24.0, -6.0, 0.0, 6.0],
            ),
            (
                lane_on(AutomationTarget::TrackPan, None),
                vec![-1.0, -0.25, 0.0, 1.0],
            ),
            (lane_on(AutomationTarget::TrackWidth, None), vec![0.0, 0.5, 1.0, 2.0]),
            (
                lane_on(AutomationTarget::TrackShelf { shelf: Shelf::Low }, None),
                vec![-12.0, 0.0, 4.5],
            ),
            (
                lane_on(AutomationTarget::ShelfFrequency { shelf: Shelf::Low }, None),
                vec![20.0, 150.0, 2_000.0],
            ),
            (lane_on(AutomationTarget::TrackMute, None), vec![0.0, 1.0]),
            (
                lane_on(param_target(), Some(cutoff)),
                vec![20.0, 440.0, 20_000.0],
            ),
        ] {
            for v in values {
                let back = value_at(&lane, band, y_of(&lane, band, v));
                let (lo, hi) = lane.range();
                assert!(
                    (back - v).abs() <= (hi - lo).abs() * 1e-3,
                    "{:?}: {v} came back as {back}",
                    lane.target
                );
            }
        }
    }

    #[test]
    fn the_top_of_the_band_is_the_top_of_the_range() {
        let band = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, LANE_H));
        for lane in [
            lane_on(AutomationTarget::TrackGain, None),
            lane_on(AutomationTarget::TrackPan, None),
            lane_on(AutomationTarget::MidiCc { controller: 1 }, None),
            lane_on(
                AutomationTarget::SendLevel {
                    dest: TrackId(9),
                },
                None,
            ),
            lane_on(param_target(), Some(Scale::new(0.0, 10.0))),
        ] {
            let (lo, hi) = lane.range();
            assert!(y_of(&lane, band, hi) < y_of(&lane, band, lo));
            // And a pointer far outside the band means "as far as it goes",
            // never a value outside the range.
            assert_eq!(value_at(&lane, band, -500.0), hi);
            assert_eq!(value_at(&lane, band, 5000.0), lo);
        }
    }

    #[test]
    fn a_band_of_no_height_still_has_a_value_axis() {
        // A lane squeezed to nothing must not divide by its height.
        let lane = lane_on(AutomationTarget::TrackGain, None);
        for h in [0.0, 1.0, 2.0 * PAD, 3.0] {
            let band = Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, h));
            assert!(y_of(&lane, band, 0.0).is_finite());
            assert!(value_at(&lane, band, 1.0).is_finite());
        }
    }

    #[test]
    fn a_gain_lane_and_a_fader_put_the_same_decibel_in_the_same_place() {
        let lane = lane_on(AutomationTarget::TrackGain, None);
        let band = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 100.0 + 2.0 * PAD));
        for db in [-60.0, -30.0, -12.0, 0.0, 6.0] {
            let t = (band.max.y - PAD - y_of(&lane, band, db)) / 100.0;
            assert!(
                (f64::from(t) - AutomationTarget::TrackGain.travel(db)).abs() < 1e-4,
                "{db} dB"
            );
        }
    }

    #[test]
    fn every_lane_kind_says_what_it_is_and_what_it_reads() {
        let gain = lane_on(AutomationTarget::TrackGain, None);
        assert_eq!(label(gain.target, None), "Volume");
        assert_eq!(readout(&gain, -6.0), "-6.0 dB");
        assert_eq!(delta(&gain, 2.5), "+2.5 dB");
        let pan = lane_on(AutomationTarget::TrackPan, None);
        assert_eq!(readout(&pan, -0.5), "L50");
        assert_eq!(readout(&pan, 0.0), "C");
        let mute = lane_on(AutomationTarget::TrackMute, None);
        assert_eq!((readout(&mute, 1.0), readout(&mute, 0.0)), ("muted".into(), "on".into()));
        let send = AutomationTarget::SendLevel { dest: TrackId(4) };
        assert_eq!(label(send, Some("Reverb")), "Send → Reverb");
        let cc = lane_on(AutomationTarget::MidiCc { controller: 74 }, None);
        assert_eq!(label(cc.target, None), "CC 74");
        assert_eq!(readout(&cc, 64.0), "64");
        let p = lane_on(param_target(), Some(Scale::new(20.0, 20_000.0)));
        assert_eq!(label(p.target, Some("Cutoff")), "Cutoff");
        assert_eq!(label(p.target, None), "P3·1");
        assert_eq!(readout(&p, 12_360.0), "12360");
    }

    #[test]
    fn the_scale_names_round_values_inside_the_range() {
        for lane in [
            lane_on(AutomationTarget::TrackGain, None),
            lane_on(AutomationTarget::TrackPan, None),
            lane_on(AutomationTarget::TrackWidth, None),
            lane_on(AutomationTarget::TrackShelf { shelf: Shelf::High }, None),
            lane_on(AutomationTarget::ShelfFrequency { shelf: Shelf::Low }, None),
            lane_on(AutomationTarget::ShelfFrequency { shelf: Shelf::High }, None),
            lane_on(AutomationTarget::TrackMute, None),
            lane_on(AutomationTarget::PitchBend, None),
            lane_on(param_target(), Some(Scale::new(20.0, 20_000.0).logarithmic())),
        ] {
            let (lo, hi) = lane.range();
            let marks = marks(&lane);
            assert!(marks.len() >= 2, "{:?}", lane.target);
            for (v, name, _) in marks {
                assert!(v >= lo.min(hi) && v <= lo.max(hi), "{:?}: {v}", lane.target);
                assert!(!name.is_empty());
            }
        }
    }

    #[test]
    fn the_mode_chip_says_which_modes_record() {
        assert_eq!(mode_chip(AutoMode::Read), ("R", false));
        assert_eq!(mode_chip(AutoMode::Touch), ("T", true));
        assert_eq!(mode_chip(AutoMode::Latch), ("L", true));
        assert_eq!(mode_chip(AutoMode::Write), ("W", true));
    }

    #[test]
    fn every_rate_is_a_length_and_has_a_name() {
        let doc = Document::default();
        let snap = Snap::default();
        for (rate, name) in Rate::all() {
            assert!(rate.ticks(&doc, snap, MusicalTime::ZERO).0 > 0, "{name}");
            assert_eq!(rate.name(), name);
        }
        assert_eq!(
            Rate::Bars(2).ticks(&doc, snap, MusicalTime::ZERO),
            MusicalTime::BEAT * 8
        );
    }

    #[test]
    fn a_lane_keeps_the_height_it_was_dragged_to_within_reason() {
        let mut s = State::default();
        assert_eq!(s.height(LaneId(1)), LANE_H);
        s.heights.insert(LaneId(1), 5000.0);
        s.heights.insert(LaneId(2), -3.0);
        assert_eq!(s.height(LaneId(1)), LANE_SPAN.1);
        assert_eq!(s.height(LaneId(2)), LANE_SPAN.0);
    }
}
