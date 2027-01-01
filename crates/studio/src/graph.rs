//! **The node graph**: a channel's chain, or the whole project's routing, as
//! boxes and wires.
//!
//! It is a second view of what the mixer has and not another thing to keep: the
//! boxes are worked out from the document every time ([`plan`]), and what is
//! done to one is the same edit as in the strip's processor box
//! ([`crate::rack`]). A simple chain stays a simple list there, and one with
//! splits, sends and side-chains can be looked at here.
//!
//! # A channel
//!
//! From what arrives on the left to where it goes on the right, with each part
//! of a [split](applause_model::split) as a line of its own. A click opens a
//! plugin, its dot switches it off, a right-click is the slot's own menu, and a
//! box is dragged to any gap in the chain. The same thing is carried as between
//! the boxes of the mixer, so it can go from one to the other as well.
//!
//! # The project
//!
//! Where every channel goes: outputs, sends and side-chains. Each box has two
//! dots on its right, one to drag its output from and one to drag a new send
//! from, and a wire that is there can be taken hold of anywhere and dropped on
//! another box. Where one can't go is what the [matrix](crate::matrix) greys. A
//! double-click opens a channel's own graph.

pub mod plan;

use applause_edit::ops;
use applause_edit::Selection;
use applause_model::document::{Command, Document};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::Track;
use egui::{pos2, vec2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use self::plan::{Carries, Gap, Node, Plan, What, Wire};
use crate::apart::Marks;
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::rack::{Asked, Carried, Carry, Slots};
use crate::theme;

/// How far it can be zoomed.
const ZOOM: std::ops::RangeInclusive<f32> = 0.25..=2.0;
/// The smallest it is made by itself: under this the names can't be read, and
/// it is better to begin at the left and scroll.
const READABLE: f32 = 0.7;
/// Round what is drawn.
const MARGIN: f32 = 28.0;
/// How near a gap something carried has to be to go there.
const NEAR: f32 = 60.0;
/// The most sends that all say their levels at once.
const SAID: usize = 16;
/// How far a send is pulled off before letting it go removes it, in points.
const OFF: f32 = 40.0;

/// What the graph is of.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scene {
    #[default]
    Project,
    /// A track or a bus, or [`TrackId::MASTER`].
    Channel(TrackId),
}

/// Where in the drawing the window looks.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Look {
    /// At all of it, or as much as can be read.
    #[default]
    Itself,
    /// At all of it, however small.
    Whole,
    /// Where it was moved to: the scale, and what of the drawing is in the
    /// corner of the window.
    There(f32, Pos2),
}

/// A wire of the project's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cord {
    Output(TrackId),
    Send { from: TrackId, to: TrackId },
}

/// A wire on the end of the pointer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pull {
    /// One that is there, going somewhere else.
    Cord(Cord),
    /// A new one.
    Send(TrackId),
}

impl Cord {
    fn of(w: &Wire) -> Option<Cord> {
        let (from, to) = w.ends.filter(|_| !w.shared)?;
        match w.carries {
            Carries::Sound => Some(Cord::Output(from)),
            Carries::Send => Some(Cord::Send { from, to }),
            _ => None,
        }
    }
}

impl Pull {
    fn from(self) -> TrackId {
        match self {
            Pull::Cord(Cord::Output(from) | Cord::Send { from, .. }) | Pull::Send(from) => from,
        }
    }

    /// What letting it go on the channel `onto` does, or why it can't.
    fn onto(self, doc: &Document, onto: TrackId) -> Result<Vec<Command>, &'static str> {
        let id = self.from();
        let to = match onto {
            TrackId::MASTER => Route::Master,
            onto => Route::Track(onto),
        };
        if onto == id {
            return Err("A channel cannot go into itself");
        }
        if !crate::matrix::possible(doc, id, to) {
            return Err("That would feed back: the sound already comes from there");
        }
        if let Pull::Cord(Cord::Output(_)) = self {
            let Some(t) = doc.track(id) else { return Ok(Vec::new()) };
            let there = t.route == to && t.in_song();
            return Ok(if there { Vec::new() } else { crate::mixer::into_song(t, to) });
        }
        if onto == TrackId::MASTER {
            return Err("Sends go to other channels, and only an output to the master");
        }
        if let Pull::Cord(Cord::Send { to, .. }) = self {
            if to == onto {
                return Ok(Vec::new());
            }
        }
        if doc.track(id).is_some_and(|t| t.sends.iter().any(|s| s.dest == onto)) {
            return Err("There is a send to it already");
        }
        Ok(match self {
            Pull::Cord(Cord::Send { from, to }) => ops::sends::point_at(doc, from, to, onto),
            _ => vec![RoutingCommand::AddSend { id, dest: onto, level_db: 0.0, pre: false }.into()],
        })
    }
}

/// A project's side of the window.
#[derive(Default)]
pub struct Graph {
    scene: Scene,
    look: Look,
    pull: Option<Pull>,
    /// Where that was taken hold of.
    held: Pos2,
    /// The wire that was right-clicked.
    asked: Option<Cord>,
}

/// Whether the window is there: the same whichever project is in front.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Window {
    pub open: bool,
    pub detached: bool,
}

/// What it needs of the app to draw.
pub struct Live<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    pub marks: &'a Marks,
    /// Processors with an editor open, drawn lit.
    pub open: &'a [ProcessorId],
    pub presets: Option<&'a crate::presets::Library>,
    pub playhead: applause_time::MusicalTime,
}

/// The drawing on the window.
#[derive(Clone, Copy)]
struct Onto {
    zoom: f32,
    /// Where the drawing's own origin is on the screen.
    origin: Vec2,
}

impl Onto {
    fn at(self, p: Pos2) -> Pos2 {
        (p.to_vec2() * self.zoom + self.origin).to_pos2()
    }

    fn rect(self, r: Rect) -> Rect {
        Rect::from_min_max(self.at(r.min), self.at(r.max))
    }

    fn font(self, size: f32) -> FontId {
        FontId::proportional(size * self.zoom)
    }
}

/// The box of a plugin or a channel, by what it is of.
pub fn node_id(what: What) -> egui::Id {
    egui::Id::new(("graph-node", what))
}

/// A gap of a channel's chain, in the order of the drawing.
pub fn gap_id(n: usize) -> egui::Id {
    egui::Id::new(("graph-gap", n))
}

impl Graph {
    pub fn scene(&self) -> Scene {
        self.scene
    }

    pub fn look_at(&mut self, scene: Scene) {
        if self.scene != scene {
            *self = Graph { scene, ..Graph::default() };
        }
    }

    pub fn show(&mut self, ui: &mut Ui, live: &Live) -> Asked {
        if let Scene::Channel(t) = self.scene {
            if live.doc.track(t).is_none() {
                self.look_at(Scene::Project);
            }
        }
        self.bar(ui, live.doc);
        let plan = match self.scene {
            Scene::Project => plan::project(live.doc),
            Scene::Channel(t) => plan::channel(live.doc, t),
        };
        let room = ui.available_size().max(vec2(60.0, 60.0));
        let (canvas, _) = ui.allocate_exact_size(room, Sense::hover());
        let ground = ui.interact(canvas, egui::Id::new("graph-ground"), Sense::click_and_drag());
        let onto = self.place(ui, canvas, &plan, &ground);

        let mut out = Asked::default();
        ui.scope_builder(egui::UiBuilder::new().max_rect(canvas), |ui| {
            ui.set_clip_rect(canvas.intersect(ui.clip_rect()));
            ui.painter().rect_filled(canvas, 3.0, theme::void());
            match self.scene {
                Scene::Project => self.project(ui, live, &plan, onto, &ground, &mut out),
                Scene::Channel(t) => {
                    if let Some(t) = live.doc.track(t) {
                        self.channel(ui, live, t, &plan, onto, &mut out);
                    }
                }
            }
        });
        out
    }

    /// What it is of, and what the lines mean.
    fn bar(&mut self, ui: &mut Ui, doc: &Document) {
        ui.horizontal_wrapped(|ui| {
            let whole = self.scene == Scene::Project;
            let tip = "Every channel, and where it goes";
            if ui.selectable_label(whole, "Project").on_hover_text(tip).clicked() {
                self.look_at(Scene::Project);
            }
            let name = match self.scene {
                Scene::Project => "Channel…",
                Scene::Channel(t) => doc.track(t).map_or("?", |t| t.name.as_str()),
            };
            egui::ComboBox::from_id_salt("graph-channel")
                .width(130.0)
                .selected_text(theme::elide(name, 22))
                .show_ui(ui, |ui| {
                    for t in doc.strips() {
                        let scene = Scene::Channel(t.id);
                        if ui.selectable_label(self.scene == scene, &t.name).clicked() {
                            self.look_at(scene);
                        }
                    }
                });
            let tip = "All of it in the window.\nCtrl+wheel zooms, and dragging the empty part moves it";
            if ui.button("Fit").on_hover_text(tip).clicked() {
                self.look = Look::Whole;
            }
            ui.separator();
            for (carries, says) in [
                (Carries::Sound, "output"),
                (Carries::Send, "send"),
                (Carries::Key, "side-chain"),
                (Carries::Notes, "notes"),
            ] {
                if whole && carries == Carries::Notes {
                    continue;
                }
                let says = match (whole, carries) {
                    (false, Carries::Sound) => "sound",
                    _ => says,
                };
                let (at, _) = ui.allocate_exact_size(vec2(24.0, 12.0), Sense::hover());
                let line = [at.left_center(), at.right_center()];
                line_of(ui.painter(), &line, carries, theme::text_dim(), 1.0);
                ui.label(egui::RichText::new(says).size(10.0).color(theme::text_dim()));
            }
        });
    }

    /// Move and zoom by the hand, and say where the drawing is then.
    fn place(&mut self, ui: &Ui, canvas: Rect, plan: &Plan, ground: &egui::Response) -> Onto {
        let drawn = plan.bounds();
        let drawn = match drawn.is_positive() {
            true => drawn.expand(MARGIN),
            false => Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0)),
        };
        let fit = (canvas.size() / drawn.size()).min_elem();
        let least = match self.look {
            Look::Whole => *ZOOM.start(),
            _ => READABLE,
        };
        let (mut zoom, mut corner) = match self.look {
            Look::There(zoom, corner) => (zoom, corner),
            _ => {
                let zoom = fit.clamp(least, 1.0);
                // In the middle where there is room, and else from the left,
                // and from the top.
                let spare = (canvas.size() / zoom - drawn.size()).max(Vec2::ZERO);
                (zoom, drawn.min - spare * 0.5)
            }
        };
        let mut moved = false;
        // A drag that began on a wire is the wire's, and the ground stays.
        if ground.drag_started_by(egui::PointerButton::Primary) && self.scene == Scene::Project {
            let origin = canvas.min.to_vec2() - corner.to_vec2() * zoom;
            let began = ui.input(|i| i.pointer.press_origin());
            let cord = began.and_then(|at| cord_at(plan, Onto { zoom, origin }, at));
            self.pull = cord.map(Pull::Cord);
            self.held = began.unwrap_or_default();
        }
        if ground.dragged() && self.pull.is_none() {
            corner -= ground.drag_delta() / zoom;
            moved = ground.drag_delta() != Vec2::ZERO;
        }
        // What lies over the canvas, a menu or another window, has its own wheel.
        let at = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas.contains(*p));
        let at = at.filter(|p| ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        if let Some(at) = at {
            let (scroll, pinch, held) =
                ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers));
            let factor = match (pinch != 1.0, held.command) {
                (true, _) => pinch,
                (_, true) => 1.0015f32.powf(scroll.y),
                _ => 1.0,
            };
            if factor != 1.0 {
                let under = corner + (at - canvas.min) / zoom;
                zoom = (zoom * factor).clamp(*ZOOM.start(), *ZOOM.end());
                corner = under - (at - canvas.min) / zoom;
                moved = true;
            } else if scroll != Vec2::ZERO && !held.command {
                corner -= scroll / zoom;
                moved = true;
            }
        }
        if moved {
            // Some of it stays in sight.
            let keep = Vec2::splat(MARGIN * 2.0);
            let lowest = drawn.min + keep - canvas.size() / zoom;
            let highest = drawn.max - keep;
            corner = corner.max(lowest).min(highest.max(lowest));
            self.look = Look::There(zoom, corner);
        }
        Onto { zoom, origin: canvas.min.to_vec2() - corner.to_vec2() * zoom }
    }

    // -- one channel ---------------------------------------------------------

    fn channel(&mut self, ui: &mut Ui, live: &Live, t: &Track, plan: &Plan, onto: Onto, out: &mut Asked) {
        for w in &plan.wires {
            wire(ui, w, onto, 1.0);
        }
        self.gaps(ui, t, plan, onto, out);
        let slots = Slots { marks: live.marks, open: live.open, presets: live.presets };
        for node in &plan.nodes {
            let rect = onto.rect(node.rect);
            if !ui.is_rect_visible(rect) {
                continue;
            }
            match node.what {
                What::Plugin(slot) => plugin(ui, live, slots, t, slot, node, onto, out),
                What::From { track, .. } | What::Key { track, .. } => {
                    self.other(ui, live, track, node, onto);
                }
                What::Send(track) | What::To(Route::Track(track)) => {
                    self.other(ui, live, track, node, onto);
                }
                What::To(Route::Master) => self.other(ui, live, TrackId::MASTER, node, onto),
                _ => plain(ui, node, onto),
            }
        }
        out.carry = carried(ui, live, t, plan, onto);
    }

    /// Another channel this one has to do with: a click goes there.
    fn other(&mut self, ui: &Ui, live: &Live, track: TrackId, node: &Node, onto: Onto) {
        let rect = onto.rect(node.rect);
        let resp = ui.interact(rect, node_id(node.what), Sense::click());
        let name = live.doc.track(track).map_or("?", |t| t.name.as_str());
        let says = match node.what {
            What::From { send: true, .. } => format!("{name} sends to this channel"),
            What::From { .. } => format!("{name} goes through this channel"),
            What::Key { .. } => format!("{name} works this plugin, and is not heard through it"),
            What::Send(_) => format!("A copy goes to {name}"),
            _ => format!("This channel goes to {name}"),
        };
        crate::a11y::button(&resp, &says);
        boxed(ui, node, onto, fill_of(node), resp.hovered());
        if resp.clicked() {
            self.look_at(Scene::Channel(track));
        }
        resp.on_hover_text(format!("{says}\nClick for its graph"));
    }

    /// Where an effect can be added: a plus on the wire, there at the end of a
    /// chain and elsewhere when the pointer is near.
    fn gaps(&self, ui: &Ui, t: &Track, plan: &Plan, onto: Onto, out: &mut Asked) {
        if egui::DragAndDrop::has_payload_of_type::<Carried>(ui.ctx()) {
            return;
        }
        for (n, gap) in plan.gaps.iter().enumerate() {
            let at = onto.at(gap.at);
            let reach = Rect::from_center_size(at, vec2(24.0, 24.0) * onto.zoom);
            if !ui.is_rect_visible(reach) {
                continue;
            }
            let resp = ui.interact(reach, gap_id(n), Sense::click());
            let what = if gap.notes { "effect for notes" } else { "effect" };
            crate::a11y::button(&resp, format!("Add an {what} at {}", n + 1));
            let p = ui.painter();
            let (radius, ink) = match (resp.hovered(), gap.last && !gap.notes) {
                (true, _) => (8.0, theme::text()),
                (_, true) => (7.0, theme::text_dim()),
                _ => (2.0, theme::text_dim()),
            };
            let radius = radius * onto.zoom;
            if resp.hovered() || (gap.last && !gap.notes) {
                p.circle(at, radius, theme::slot(), Stroke::new(1.0, ink));
                let arm = radius * 0.5;
                let line = Stroke::new(1.2, ink);
                p.line_segment([at - vec2(arm, 0.0), at + vec2(arm, 0.0)], line);
                p.line_segment([at - vec2(0.0, arm), at + vec2(0.0, arm)], line);
            } else {
                p.circle_filled(at, radius, ink);
            }
            if resp.clicked() {
                out.intents.push(match gap.notes {
                    true => Intent::FillNotes(t.id),
                    false => Intent::FillAt(t.id, gap.within, gap.nth),
                });
            }
            resp.on_hover_text(format!("Click to add an {what} here"));
        }
    }

    // -- the project ---------------------------------------------------------

    fn project(&mut self, ui: &mut Ui, live: &Live, plan: &Plan, onto: Onto, ground: &egui::Response, out: &mut Asked) {
        // The channel under the pointer, or else those selected, stand out with
        // all that goes to them and from them.
        let mut lit: Vec<TrackId> = Vec::new();
        let mut boxes = Vec::new();
        for node in &plan.nodes {
            let (What::Channel(id), rect) = (node.what, onto.rect(node.rect)) else {
                continue;
            };
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let resp = ui.interact(rect, node_id(node.what), Sense::click());
            if resp.hovered() {
                lit = vec![id];
            }
            boxes.push((node, id, resp));
        }
        if lit.is_empty() {
            lit = (plan.nodes.iter())
                .filter_map(|n| match n.what {
                    What::Channel(id) if live.sel.has_strip(id) => Some(id),
                    _ => None,
                })
                .collect();
        }
        let of = |w: &Wire| w.ends.is_some_and(|(a, b)| lit.contains(&a) || lit.contains(&b));
        let (over, under): (Vec<&Wire>, Vec<&Wire>) = plan.wires.iter().partition(|w| of(w));
        let few = plan.wires.iter().filter(|w| w.carries == Carries::Send).count() <= SAID;
        for w in under {
            wire(ui, w, onto, if lit.is_empty() { 1.0 } else { 0.4 });
        }
        for w in &over {
            wire(ui, w, onto, 1.0);
        }
        if self.pull.is_none() {
            self.cords(ui, live.doc, plan, onto, ground, out);
        }
        for w in &plan.wires {
            if w.carries == Carries::Send && (few || of(w)) {
                label(ui, live.doc, w, onto, out);
            }
        }

        let slots = Slots { marks: live.marks, open: live.open, presets: live.presets };
        let controls = crate::strip::Controls {
            doc: live.doc,
            sel: live.sel,
            playhead: live.playhead,
            shown: None,
        };
        for (node, id, resp) in boxes {
            let Some(t) = live.doc.track(id) else { continue };
            let chosen = live.sel.has_strip(id);
            crate::a11y::toggle(&resp, format!("Channel {}", t.name), chosen);
            boxed(ui, node, onto, fill_of(node), resp.hovered());
            if chosen {
                let line = Stroke::new(1.5, theme::selected());
                let (rect, round) = (onto.rect(node.rect), 4.0 * onto.zoom);
                ui.painter().rect_stroke(rect, round, line, egui::StrokeKind::Outside);
            }
            if resp.twice() {
                self.look_at(Scene::Channel(id));
            } else if resp.clicked() {
                out.intents.push(controls.picked(ui, t));
            }
            resp.context_menu(|ui| {
                if ui.button("Open Its Graph").clicked() {
                    self.look_at(Scene::Channel(id));
                    ui.close();
                }
                let plugins = match t.instrument.is_some() {
                    true => "Instrument and Effects",
                    false => "Effects",
                };
                ui.menu_button(plugins, |ui| {
                    out.intents.extend(slots.rows(ui, t, live.sel));
                });
            });
            resp.on_hover_text(about(live.doc, t));
            self.ports(ui, t, node, onto);
        }
        self.pulled(ui, live.doc, plan, onto, out);
    }

    /// The dots a channel's output and a new send are dragged from.
    fn ports(&mut self, ui: &Ui, t: &Track, node: &Node, onto: Onto) {
        if t.id == TrackId::MASTER {
            return;
        }
        let all = [
            (Pull::Cord(Cord::Output(t.id)), "Output", "Drag to where this channel is to go"),
            (Pull::Send(t.id), "New send", "Drag to another channel to send it a copy as well"),
        ];
        for ((pull, called, says), at) in all.into_iter().zip(plan::ports(node.rect)) {
            let at = onto.at(at);
            let reach = Rect::from_center_size(at, vec2(16.0, 13.0) * onto.zoom);
            let resp = ui.interact(reach, port_id(t.id, called == "Output"), Sense::drag());
            crate::a11y::button(&resp, format!("{called} of {}", t.name));
            if resp.drag_started_by(egui::PointerButton::Primary) {
                self.pull = Some(pull);
            }
            let lit = resp.hovered() || self.pull == Some(pull);
            let ink = node.colour.filter(|_| node.on).unwrap_or(theme::text_dim());
            let (fill, edge) = match (pull, lit) {
                (_, true) => (theme::text(), theme::text()),
                (Pull::Send(_), _) => (theme::void(), ink),
                _ => (ink, ink),
            };
            let radius = if lit { 5.0 } else { 3.5 } * onto.zoom;
            ui.painter().circle(at, radius, fill, Stroke::new(1.2, edge));
            resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(says);
        }
    }

    /// The wire under the pointer, lit, with what can be done to it.
    fn cords(
        &mut self,
        ui: &Ui,
        doc: &Document,
        plan: &Plan,
        onto: Onto,
        ground: &egui::Response,
        out: &mut Asked,
    ) {
        let name = |id: TrackId| doc.track(id).map_or("?", |t| t.name.as_str());
        let at = ground.hover_pos().and_then(|at| cord_at(plan, onto, at));
        if ground.secondary_clicked() {
            self.asked = at;
        }
        if let Some(cord) = at {
            for w in plan.wires.iter().filter(|w| Cord::of(w) == Some(cord)) {
                let all: Vec<Pos2> = w.via.iter().map(|p| onto.at(*p)).collect();
                line_of(ui.painter(), &path(&all), w.carries, theme::text(), onto.zoom * 1.3);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let menu = self.asked;
        if let Some(cord) = menu {
            ground.context_menu(|ui| out.intents.extend(cord_rows(ui, doc, cord)));
        }
        if let Some(cord) = at {
            let says = match cord {
                Cord::Output(from) => {
                    let to = match doc.track(from).map(|t| t.route) {
                        Some(Route::Track(to)) => name(to),
                        _ => "Master",
                    };
                    format!("{} goes to {to}\nDrag it to another channel", name(from))
                }
                Cord::Send { from, to } => format!(
                    "{} sends to {}\nDrag it to another channel, or off it to remove the send. \
                     Right-click for more",
                    name(from),
                    name(to)
                ),
            };
            ground.clone().on_hover_text_at_pointer(says);
        }
    }

    /// The wire that is being dragged, where it would go, and on release that.
    fn pulled(&mut self, ui: &Ui, doc: &Document, plan: &Plan, onto: Onto, out: &mut Asked) {
        let Some(pull) = self.pull else { return };
        let (at, down, over, stop) = ui.input(|i| {
            let p = &i.pointer;
            let stop = i.key_pressed(egui::Key::Escape);
            (p.latest_pos(), p.primary_down(), p.any_released(), stop)
        });
        let from = plan.node(What::Channel(pull.from()));
        let (Some(at), Some(from), false) = (at, from, stop) else {
            self.pull = None;
            return;
        };
        let here = ui.clip_rect().contains(at);
        let mut under = None;
        for node in plan.nodes.iter().filter(|_| here) {
            let What::Channel(id) = node.what else { continue };
            let rect = onto.rect(node.rect);
            let can = pull.onto(doc, id);
            if can.is_err() {
                ui.painter().rect_filled(rect, 4.0 * onto.zoom, theme::void().gamma_multiply(0.6));
            }
            if rect.expand(4.0).contains(at) {
                under = Some((rect, can));
            }
        }
        let [output, send] = plan::ports(from.rect);
        let (start, carries) = match pull {
            Pull::Cord(Cord::Output(_)) => (output, Carries::Sound),
            _ => (send, Carries::Send),
        };
        let start = onto.at(start);
        let gone = under.is_none() && here && at.distance(self.held) > OFF && matches!(pull, Pull::Cord(Cord::Send { .. }));
        let ink = match (&under, gone) {
            (Some((_, Err(_))), _) | (_, true) => theme::text_dim(),
            _ => theme::slot_drop(),
        };
        line_of(ui.painter(), &path(&[start, start, at, at]), carries, ink, onto.zoom * 1.3);
        let says = match &under {
            Some((rect, Ok(_))) => {
                let line = Stroke::new(2.0, theme::slot_drop());
                let round = 4.0 * onto.zoom;
                ui.painter().rect_stroke(*rect, round, line, egui::StrokeKind::Outside);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                None
            }
            Some((_, Err(why))) => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
                Some(*why)
            }
            None => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                gone.then_some("Let go to remove the send")
            }
        };
        if let Some(says) = says {
            crate::beside::show(ui, ui.clip_rect(), at, says);
        }
        if down && !over {
            return;
        }
        self.pull = None;
        let cmds = match (under, pull) {
            (Some((_, can)), _) => can.unwrap_or_default(),
            (None, Pull::Cord(Cord::Send { from, to })) if gone => {
                vec![RoutingCommand::RemoveSend { id: from, dest: to }.into()]
            }
            _ => Vec::new(),
        };
        if !cmds.is_empty() {
            out.intents.push(Intent::Command(cmds));
        }
    }
}

/// A dot a wire is dragged from: a channel's output, or else its next send.
pub fn port_id(track: TrackId, output: bool) -> egui::Id {
    egui::Id::new(("graph-port", track, output))
}

/// The level on a send's wire, to drag.
pub fn level_id(from: TrackId, to: TrackId) -> egui::Id {
    egui::Id::new(("graph-level", from, to))
}

/// The wire of a channel nearest `at`, if it is near.
fn cord_at(plan: &Plan, onto: Onto, at: Pos2) -> Option<Cord> {
    let mut best = (6.0f32, None);
    for w in &plan.wires {
        let Some(cord) = Cord::of(w) else { continue };
        let all: Vec<Pos2> = w.via.iter().map(|p| onto.at(*p)).collect();
        if !Rect::from_points(&all).expand(6.0).contains(at) {
            continue;
        }
        for pair in path(&all).windows(2) {
            let (a, along) = (pair[0], pair[1] - pair[0]);
            let t = ((at - a).dot(along) / along.length_sq().max(1e-6)).clamp(0.0, 1.0);
            let far = at.distance(a + along * t);
            if far < best.0 {
                best = (far, Some(cord));
            }
        }
    }
    best.1
}

/// The menu of a wire.
fn cord_rows(ui: &mut Ui, doc: &Document, cord: Cord) -> Vec<Intent> {
    let mut out = Vec::new();
    let mut row = |ui: &mut Ui, ok: bool, says: &str, cmd: RoutingCommand| {
        if ui.add_enabled(ok, egui::Button::new(says)).clicked() {
            out.push(Intent::Command(vec![cmd.into()]));
            ui.close();
        }
    };
    match cord {
        Cord::Output(id) => {
            let master = doc.track(id).is_some_and(|t| t.route == Route::Master);
            let route = Route::Master;
            row(ui, !master, "Output to Master", RoutingCommand::SetRoute { id, route });
        }
        Cord::Send { from: id, to: dest } => {
            let send = doc.track(id).and_then(|t| t.sends.iter().find(|s| s.dest == dest));
            let Some(send) = send else { return out };
            let flip = if send.pre { "Post-fader" } else { "Pre-fader" };
            row(ui, true, flip, RoutingCommand::SetSendPre { id, dest, pre: !send.pre });
            row(ui, true, "Unity", RoutingCommand::SetSendLevel { id, dest, level_db: 0.0 });
            row(ui, true, "Remove", RoutingCommand::RemoveSend { id, dest });
        }
    }
    out
}

/// A channel of the project, in words.
fn about(doc: &Document, t: &Track) -> String {
    let name = |id: TrackId| doc.track(id).map_or("?", |t| t.name.as_str());
    let mut out = t.name.clone();
    let chain: Vec<String> = t.instrument.iter().chain(&t.fx).map(crate::rack::name).collect();
    if !chain.is_empty() {
        out += &format!("\n{}", chain.join(", "));
    }
    if t.id != TrackId::MASTER {
        let past = crate::mixer::past_the_song(t);
        let to = match (&past, t.route) {
            (Some(past), _) => past,
            (_, Route::Master) => "Master",
            (_, Route::Track(d)) => name(d),
        };
        out += &format!("\nGoes to {to}");
        if let Some(heard) = crate::outs::heard(doc, t) {
            out += &format!("\nHears {heard}");
        }
        for s in &t.sends {
            let db = applause_model::automation::db_text(f64::from(s.level_db));
            out += &format!("\nSends to {} at {db} dB", name(s.dest));
        }
    }
    if t.mute {
        out += "\nMuted";
    }
    out + "\nDouble-click for its graph"
}

// -- drawing -----------------------------------------------------------------

/// The points a wire goes by: straight in a pair, and in a curve between pairs.
fn path(via: &[Pos2]) -> Vec<Pos2> {
    const STEPS: usize = 18;
    let mut out: Vec<Pos2> = Vec::with_capacity(via.len() * STEPS);
    for (k, pair) in via.chunks_exact(2).enumerate() {
        if k > 0 {
            let (from, to) = (via[2 * k - 1], pair[0]);
            let half = (to.x - from.x) * 0.5;
            let (a, b) = (from + vec2(half, 0.0), to - vec2(half, 0.0));
            out.extend((1..STEPS).map(|s| {
                let t = s as f32 / STEPS as f32;
                let u = 1.0 - t;
                let sum = from.to_vec2() * (u * u * u)
                    + a.to_vec2() * (3.0 * u * u * t)
                    + b.to_vec2() * (3.0 * u * t * t)
                    + to.to_vec2() * (t * t * t);
                sum.to_pos2()
            }));
        }
        out.extend(pair);
    }
    out.dedup();
    out
}

/// A line of the kind for what it carries.
fn line_of(p: &egui::Painter, points: &[Pos2], carries: Carries, ink: Color32, zoom: f32) {
    let zoom = zoom.max(0.5);
    match carries {
        Carries::Sound => {
            p.line(points.to_vec(), Stroke::new(2.0 * zoom, ink));
        }
        Carries::Notes => {
            p.extend(egui::Shape::dotted_line(points, ink, 5.0 * zoom, 1.4 * zoom));
        }
        Carries::Send => {
            let line = Stroke::new(1.5 * zoom, ink);
            p.extend(egui::Shape::dashed_line(points, line, 6.0 * zoom, 3.0 * zoom));
        }
        Carries::Key => {
            let line = Stroke::new(1.2 * zoom, ink);
            p.extend(egui::Shape::dashed_line(points, line, 2.5 * zoom, 2.5 * zoom));
        }
    }
}

fn wire(ui: &Ui, w: &Wire, onto: Onto, much: f32) {
    let all: Vec<Pos2> = w.via.iter().map(|p| onto.at(*p)).collect();
    if !ui.is_rect_visible(Rect::from_points(&all).expand(2.0)) {
        return;
    }
    let ink = match w.on {
        true => w.colour.unwrap_or(theme::text_dim()),
        false => theme::grid_bar(),
    };
    line_of(ui.painter(), &path(&all), w.carries, ink.gamma_multiply(much), onto.zoom);
}

/// The level of a send, on its wire near where it starts, and dragged there.
fn label(ui: &Ui, doc: &Document, w: &Wire, onto: Onto, out: &mut Asked) {
    let points = path(&w.via[..4]);
    let at = onto.at(points[points.len() / 2]);
    let font = onto.font(8.5);
    let p = ui.painter();
    let words = p.layout_no_wrap(w.says.clone(), font, theme::text());
    let rect = Rect::from_center_size(at, words.size());
    let round = rect.expand2(vec2(3.0, 1.0));
    p.rect_filled(round, 2.0, theme::void());
    if let Some((id, dest)) = w.ends {
        let send = doc.track(id).and_then(|t| t.sends.iter().find(|s| s.dest == dest));
        let level = send.map_or(0.0, |s| s.level_db);
        let resp = ui.interact(round, level_id(id, dest), Sense::click_and_drag());
        let name = |id: TrackId| doc.track(id).map_or("?", |t| t.name.as_str());
        let called = format!("Level of the send from {} to {}", name(id), name(dest));
        crate::a11y::slider(&resp, called, f64::from(level));
        if resp.hovered() || resp.dragged() {
            p.rect_stroke(round, 2.0, Stroke::new(1.0, theme::text_dim()), egui::StrokeKind::Outside);
        }
        let set = |level_db| RoutingCommand::SetSendLevel { id, dest, level_db }.into();
        if resp.twice() {
            out.intents.push(Intent::Command(vec![set(0.0)]));
        } else {
            crate::matrix::drag_level(ui, &resp, resp.id, level, set, &mut out.intents);
        }
        resp.context_menu(|ui| {
            out.intents.extend(cord_rows(ui, doc, Cord::Send { from: id, to: dest }));
        });
        resp.on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text("Drag up or down for the level, double-click for 0 dB");
    }
    p.galley(rect.min, words, theme::text());
}

fn fill_of(node: &Node) -> Color32 {
    match (node.on, node.what) {
        (false, _) => theme::slot_bypass(),
        (_, What::Channel(TrackId::MASTER)) => theme::row_focus(),
        _ => theme::slot(),
    }
}

/// A box with its name, what is said under it, and its colour down the side.
fn boxed(ui: &Ui, node: &Node, onto: Onto, fill: Color32, lit: bool) {
    let rect = onto.rect(node.rect);
    let p = ui.painter_at(rect.expand(1.0));
    let z = onto.zoom;
    let round = CornerRadius::same((4.0 * z) as u8);
    let edge = if lit { theme::text_dim() } else { theme::grid_bar() };
    p.rect(rect, round, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let mut left = rect.min.x + 8.0 * z;
    if let Some(colour) = node.colour {
        let band = Rect::from_min_size(rect.min, vec2(3.0 * z, rect.height()));
        let colour = if node.on { colour } else { colour.gamma_multiply(0.4) };
        p.rect_filled(band, round, colour);
        left += 2.0 * z;
    }
    words(&p, node, onto, left, rect.max.x - 6.0 * z);
}

/// The name of a box and the line under it, between `left` and `right`.
fn words(p: &egui::Painter, node: &Node, onto: Onto, left: f32, right: f32) {
    let rect = onto.rect(node.rect);
    let ink = if node.on { theme::text() } else { theme::text_dim() };
    let one = |text: &str, size: f32, ink: Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.into(), onto.font(size), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(1.0));
        let text = p.layout_job(job);
        p.galley(pos2(left, y - text.size().y * 0.5), text, ink);
    };
    let middle = rect.center().y;
    match node.under.is_empty() {
        true => one(&node.name, 10.5, ink, middle),
        false => {
            one(&node.name, 10.5, ink, middle - 6.0 * onto.zoom);
            one(&node.under, 8.5, theme::text_dim(), middle + 7.0 * onto.zoom);
        }
    }
}

/// A box that only says something.
fn plain(ui: &Ui, node: &Node, onto: Onto) {
    if let What::Join(_) = node.what {
        let rect = onto.rect(node.rect);
        let ink = if node.on { theme::text_dim() } else { theme::grid_bar() };
        ui.painter().circle_filled(rect.center(), rect.width() * 0.5, ink);
        return;
    }
    let resp = ui.interact(onto.rect(node.rect), node_id(node.what), Sense::hover());
    boxed(ui, node, onto, fill_of(node), false);
    let says = match node.what {
        What::Notes => "The notes this track plays, from its clips and from the keyboard",
        What::Audio => "This track's audio clips, and what it records or monitors",
        What::Nothing => "No channel goes here yet",
        What::Trim => "The input trim and the polarity, before everything else",
        What::Part(_) if !node.on => "A part of the split that is not let through now",
        What::Part(_) => "A part of the split: what is on this line works on it only",
        What::Shelves => "The two shelves at the end of the strip, before the sends and the fader",
        What::Fader => "The fader, the pan and the width. Pre-fader sends are taken off before it",
        _ => "The end of it",
    };
    resp.on_hover_text(says);
}

/// The box of a plugin: what a row of the mixer's processor box is, as a box.
#[allow(clippy::too_many_arguments)]
fn plugin(
    ui: &mut Ui,
    live: &Live,
    slots: Slots<'_>,
    t: &Track,
    slot: PluginSlot,
    node: &Node,
    onto: Onto,
    out: &mut Asked,
) {
    let rect = onto.rect(node.rect);
    let id = node_id(node.what);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let Some(i) = t.slot(slot) else {
        crate::a11y::button(&resp, "Choose an instrument");
        boxed(ui, node, onto, theme::slot(), resp.hovered());
        if resp.clicked() {
            out.intents.push(Intent::Fill(t.id, slot));
        }
        return;
    };
    let name = crate::rack::name(i);
    crate::a11y::button(&resp, format!("{name} in the graph"));
    let trouble = live.marks.trouble(i.id);
    let fill = match trouble {
        Some(_) => theme::slot_missing(),
        None if !node.on => theme::slot_bypass(),
        None if slot == PluginSlot::Instrument => theme::slot_instrument(),
        None if i.plugin.shapes_notes() => crate::rack::for_notes_colour(),
        None => theme::slot_fx(),
    };
    let z = onto.zoom;
    let p = ui.painter_at(rect.expand(1.0));
    let edge = match (live.open.contains(&i.id), resp.hovered()) {
        (true, _) => theme::selected(),
        (_, true) => theme::text_dim(),
        _ => theme::grid_bar(),
    };
    let round = CornerRadius::same((4.0 * z) as u8);
    p.rect(rect, round, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    words(&p, node, onto, rect.min.x + 22.0 * z, rect.max.x - 6.0 * z);

    let dot = Rect::from_min_size(rect.min, vec2(20.0 * z, rect.height()));
    let switch = ui.interact(dot, id.with("bypass"), Sense::click());
    crate::a11y::toggle(&switch, format!("{name} on, in the graph"), !i.bypass);
    // As in the mixer: what a lane says it is, where a lane has it.
    let target = applause_model::automation::AutomationTarget::PluginBypass { processor: i.id };
    let (value, driven) = t.reads(target, live.playhead).unwrap_or((0.0, false));
    let out_of_it = value >= 0.5;
    let lamp = match (out_of_it, driven) {
        (true, _) => theme::text_dim(),
        (false, true) => theme::lane_curve(),
        (false, false) => theme::meter(),
    };
    p.circle_filled(dot.center(), 3.5 * z, lamp);
    if switch.hovered() {
        p.circle_stroke(dot.center(), 6.0 * z, Stroke::new(1.0, theme::text_dim()));
    }
    if switch.clicked() {
        let bypass = PluginCommand::SetBypass { track: t.id, slot, bypass: !out_of_it };
        out.intents.push(Intent::Command(vec![bypass.into()]));
    }
    switch.on_hover_text(if out_of_it { "Switch it on" } else { "Switch it off" });

    if resp.clicked() {
        out.intents.extend(crate::rack::open(live.sel, t.id, slot));
    }
    resp.dnd_set_drag_payload(Carried { track: t.id, slot, name: name.clone() });
    resp.context_menu(|ui| {
        let rows = crate::rack::slot_rows(ui, t, slot, live.sel, slots.marks, slots.presets);
        out.intents.extend(rows);
    });
    resp.on_hover_text(match trouble {
        Some(t) => format!("{name} {}", crate::apart::said(t)),
        None => format!("{name}\nClick to open it, or drag it along the wires"),
    });
}

/// A plugin on the end of the pointer: the gaps it can go in, the nearest of
/// them lit, and on release the drop.
fn carried(ui: &Ui, live: &Live, t: &Track, plan: &Plan, onto: Onto) -> Option<Carry> {
    let c = egui::DragAndDrop::payload::<Carried>(ui.ctx())?;
    let copy = crate::rack::copying(ui);
    let pos = ui.ctx().pointer_hover_pos().filter(|p| ui.clip_rect().contains(*p))?;
    if !crate::rack::on_top(ui, pos) {
        return None;
    }
    crate::rack::tag(ui, &c, copy);
    let from = live.doc.track(c.track)?;
    let notes = from.slot(c.slot).is_some_and(|p| p.plugin.shapes_notes());
    // An instrument has one place on a track, and no gap is that.
    let effect = matches!(c.slot, PluginSlot::Fx(_));
    let fits = |g: &&Gap| {
        effect
            && g.notes == notes
            && (copy || !ops::plugins::stays(live.doc, c.track, c.slot, t.id, g.dest(t)))
    };
    let ink = theme::slot_drop();
    let fitting: Vec<&Gap> = plan.gaps.iter().filter(fits).collect();
    for g in &fitting {
        ui.painter().circle_stroke(onto.at(g.at), 5.0 * onto.zoom, Stroke::new(1.5, ink));
    }
    let far = |g: &&&Gap| onto.at(g.at).distance(pos);
    let near = fitting.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
    let Some(gap) = near.filter(|g| far(g) <= NEAR * onto.zoom.max(0.5)) else {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        return None;
    };
    ui.ctx().set_cursor_icon(match copy {
        true => egui::CursorIcon::Copy,
        false => egui::CursorIcon::Grabbing,
    });
    ui.painter().circle(onto.at(gap.at), 8.0 * onto.zoom, ink, Stroke::new(1.5, theme::text()));
    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    let c = egui::DragAndDrop::take_payload::<Carried>(ui.ctx())?;
    Some(Carry { from_track: c.track, from: c.slot, to_track: t.id, to: gap.dest(t), copy })
}
