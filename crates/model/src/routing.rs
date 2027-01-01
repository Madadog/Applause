//! **Routing** — where a track's signal goes, and the master's fader it ends at.
//! (What else the master is, is in [`crate::master`].)
//!
//! One main destination per track ([`Route`]) plus any number of scaled taps
//! ([`Send`]) into other tracks. Because a track is also a bus, that is the
//! whole topology: there is no separate bus type to route differently.
//!
//! The rule the domain enforces is **acyclicity**. A route or a send that closed
//! a loop would be a feedback path the engine cannot schedule, so both
//! [`RoutingCommand::SetRoute`] and [`RoutingCommand::AddSend`] try the edge,
//! test the graph, and put it back if it cycles. Rejecting late like that (rather
//! than reasoning about which edges *could* cycle) means there is one definition
//! of "cyclic" and it is the one the engine uses.
//!
//! [`MixerScene`]s live here too: a named snapshot of the mix is a routing-and-
//! levels concern, and recalling one re-emits the *granular* per-track events
//! rather than a scene-shaped one, so every consumer that already handles a gain
//! change handles a recall for free.

use serde::{Deserialize, Serialize};

use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::TrackId;
use crate::track::{Shelves, TrackKind};

pub use crate::master::Master;
pub use applause_dsp::PanLaw;

/// Where a track's main output goes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Route {
    /// The master bus.
    #[default]
    Master,
    /// Another track, used as a bus.
    Track(TrackId),
}

/// One output of another track's instrument, which a bus can have to itself: the snare of
/// a kit. The rest of the kit stays where it was, and an output nobody has is in it.
///
/// It is the track that is named and not its instrument, so a kit can be changed for
/// another and its snare is still the snare.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct OutOf {
    pub track: TrackId,
    /// See [`applause_plugin::Out::id`].
    pub out: u16,
}

/// How soloing behaves.
///
/// `Sip` (solo-in-place) keeps soloed tracks audible in the main mix at their
/// normal fader/pan/routing. `Afl`/`Pfl` instead replace the **monitor** output
/// with a sum of just the soloed tracks — after their fader (AFL) or before it
/// (PFL, raw post-FX level) — leaving the mix itself alone.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum SoloMode {
    #[default]
    Sip,
    Afl,
    Pfl,
}

/// An aux send: a scaled tap of a track's signal summed into `dest`, in addition
/// to its main route. `pre` taps before the fader (independent of the track's
/// volume) rather than after.
///
/// **`dest` is the send's identity**: a track sends to a given destination at
/// most once, which is what lets every send verb address one by `(id, dest)`
/// with no send-id of its own.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Send {
    pub dest: TrackId,
    pub level_db: f32,
    pub pre: bool,
}

/// One track's captured send inside a [`MixerScene`].
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct SceneSend {
    pub dest: TrackId,
    pub level_db: f32,
    pub pre: bool,
}

/// One track's captured mixer state inside a [`MixerScene`], keyed by
/// [`TrackId`] so a recall re-targets the right track even after reordering.
///
/// **Solo is deliberately not captured.** It is transient monitoring state, not
/// part of the mix balance a scene restores — recalling a scene should not
/// change what you are listening to.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct SceneTrack {
    pub track: TrackId,
    pub gain_db: f32,
    pub pan: f32,
    #[serde(
        default = "crate::track::as_it_came",
        skip_serializing_if = "crate::track::is_as_it_came"
    )]
    pub width: f32,
    #[serde(default, skip_serializing_if = "Shelves::is_untouched")]
    pub shelves: Shelves,
    pub mute: bool,
    pub sends: Vec<SceneSend>,
}

/// A named, recallable snapshot of every track's mixer state.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct MixerScene {
    pub name: String,
    /// One entry per track that existed at capture time, in order.
    pub tracks: Vec<SceneTrack>,
}

/// Routing, master-bus and mixer-scene edits.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "routing", category = Routing)]
pub enum RoutingCommand {
    /// Point a track's main output somewhere. Rejected if it would cycle.
    SetRoute {
        id: TrackId,
        route: Route,
    },

    /// Have a bus hear one output of another track's instrument, or none. Rejected if
    /// it would cycle.
    #[cmd(title = "Hear an Instrument's Output")]
    SetHears {
        id: TrackId,
        hears: Option<OutOf>,
    },

    /// Add (or replace, by `dest`) an aux send. Rejected if it would cycle.
    AddSend {
        id: TrackId,
        dest: TrackId,
        level_db: f32,
        pre: bool,
    },
    SetSendLevel {
        id: TrackId,
        dest: TrackId,
        level_db: f32,
    },
    SetSendPre {
        id: TrackId,
        dest: TrackId,
        pre: bool,
    },
    RemoveSend {
        id: TrackId,
        dest: TrackId,
    },

    #[cmd(category = Track)]
    SetMasterGain {
        db: f32,
    },
    #[cmd(category = Track)]
    SetMasterPan {
        #[param(min = -1.0, max = 1.0)]
        pan: f32,
    },
    #[cmd(category = Track)]
    SetMasterMute {
        mute: bool,
    },
    #[cmd(category = Track)]
    SetPanLaw {
        #[param(options("ZeroDb", "Minus3dB", "Minus4_5dB", "Minus6dB"))]
        law: PanLaw,
    },
    #[cmd(category = Track)]
    SetSoloMode {
        #[param(options("Sip", "Afl", "Pfl"))]
        mode: SoloMode,
    },

    /// Capture every track's current gain/pan/mute + sends into a new scene.
    #[cmd(title = "Save Mixer Scene")]
    SaveScene {
        name: String,
    },
    #[cmd(title = "Delete Mixer Scene")]
    DeleteScene {
        index: usize,
    },
    #[cmd(title = "Rename Mixer Scene")]
    RenameScene {
        index: usize,
        name: String,
    },
    /// Re-apply a scene, emitting the granular per-track events. One undo.
    #[cmd(title = "Recall Mixer Scene")]
    RecallScene {
        index: usize,
    },
}

/// What actually changed in the routing domain.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum RoutingEvent {
    RouteChanged {
        id: TrackId,
        route: Route,
    },
    HearsChanged {
        id: TrackId,
        hears: Option<OutOf>,
    },

    SendAdded {
        id: TrackId,
        dest: TrackId,
        level_db: f32,
        pre: bool,
    },
    SendLevelChanged {
        id: TrackId,
        dest: TrackId,
        level_db: f32,
    },
    SendPreChanged {
        id: TrackId,
        dest: TrackId,
        pre: bool,
    },
    SendRemoved {
        id: TrackId,
        dest: TrackId,
    },

    MasterGainChanged {
        db: f32,
    },
    MasterPanChanged {
        pan: f32,
    },
    MasterMuteChanged {
        mute: bool,
    },
    PanLawChanged {
        law: PanLaw,
    },
    SoloModeChanged {
        mode: SoloMode,
    },

    /// Carries the whole captured scene, so a fold rebuilds it identically
    /// rather than re-capturing from a model that may have moved on.
    SceneSaved {
        scene: MixerScene,
    },
    SceneDeleted {
        index: usize,
    },
    SceneRenamed {
        index: usize,
        name: String,
    },
}

impl Document {
    pub(crate) fn apply_routing(&mut self, cmd: RoutingCommand) -> Vec<Event> {
        use RoutingCommand as C;
        use RoutingEvent as E;
        match cmd {
            C::SetRoute { id, route } => {
                let Some(i) = self.track_index(id) else {
                    return reject(format!("no such track {id}"));
                };
                if let Route::Track(dest) = route {
                    if dest == id {
                        return reject(format!("track {id} cannot route to itself"));
                    }
                    if self.track_index(dest).is_none() {
                        return reject(format!("no such route target {dest}"));
                    }
                }
                // Try it, then ask the graph — one definition of "cyclic".
                let old = self.tracks[i].route;
                self.tracks[i].route = route;
                if self.would_cycle() {
                    self.tracks[i].route = old;
                    return reject(format!(
                        "routing track {id} to {route:?} would create a feedback loop"
                    ));
                }
                vec![E::RouteChanged { id, route }.into()]
            }

            C::SetHears { id, hears } => {
                let Some(i) = self.track_index(id) else {
                    return reject(format!("no such track {id}"));
                };
                if let Some(of) = hears {
                    if self.tracks[i].kind != TrackKind::Bus {
                        return reject(format!("track {id} is not a bus"));
                    }
                    if of.track == id || self.track_index(of.track).is_none() {
                        return reject(format!("no such track {} to hear", of.track));
                    }
                }
                let old = std::mem::replace(&mut self.tracks[i].hears, hears);
                if self.would_cycle() {
                    self.tracks[i].hears = old;
                    return reject(format!("track {id} hearing that would be a feedback loop"));
                }
                vec![E::HearsChanged { id, hears }.into()]
            }

            C::AddSend {
                id,
                dest,
                level_db,
                pre,
            } => {
                if self.track_index(id).is_none() {
                    return reject(format!("no such track {id}"));
                }
                if dest == id {
                    return reject(format!("track {id} cannot send to itself"));
                }
                if self.track_index(dest).is_none() {
                    return reject(format!("no such send destination {dest}"));
                }
                if !level_db.is_finite() {
                    return reject(format!("send level must be finite, got {level_db}"));
                }
                let t = self.track_mut(id).expect("checked");
                let prev = t.sends.iter().position(|s| s.dest == dest);
                let saved = prev.map(|p| t.sends[p]);
                match prev {
                    Some(p) => {
                        t.sends[p] = Send {
                            dest,
                            level_db,
                            pre,
                        }
                    }
                    None => t.sends.push(Send {
                        dest,
                        level_db,
                        pre,
                    }),
                }
                // A send is a graph edge like a route, so it gets the same test.
                if self.would_cycle() {
                    let t = self.track_mut(id).expect("checked");
                    match (prev, saved) {
                        (Some(p), Some(old)) => t.sends[p] = old,
                        _ => t.sends.retain(|s| s.dest != dest),
                    }
                    return reject(format!(
                        "sending track {id} to {dest} would create a feedback loop"
                    ));
                }
                vec![E::SendAdded {
                    id,
                    dest,
                    level_db,
                    pre,
                }
                .into()]
            }
            C::SetSendLevel { id, dest, level_db } => {
                if !level_db.is_finite() {
                    return reject(format!("send level must be finite, got {level_db}"));
                }
                match self.send_mut(id, dest) {
                    Some(s) => s.level_db = level_db,
                    None => return reject(format!("no send from {id} to {dest}")),
                }
                vec![E::SendLevelChanged { id, dest, level_db }.into()]
            }
            C::SetSendPre { id, dest, pre } => {
                match self.send_mut(id, dest) {
                    Some(s) => s.pre = pre,
                    None => return reject(format!("no send from {id} to {dest}")),
                }
                vec![E::SendPreChanged { id, dest, pre }.into()]
            }
            C::RemoveSend { id, dest } => {
                let Some(t) = self.track_mut(id) else {
                    return reject(format!("no such track {id}"));
                };
                let before = t.sends.len();
                t.sends.retain(|s| s.dest != dest);
                if t.sends.len() == before {
                    return reject(format!("no send from {id} to {dest}"));
                }
                let mut events = vec![E::SendRemoved { id, dest }.into()];
                events.extend(t.drop_send_lanes(dest));
                events
            }

            C::SetMasterGain { db } => {
                if !db.is_finite() {
                    return reject(format!("master gain must be finite, got {db}"));
                }
                self.master.strip.gain_db = db;
                vec![E::MasterGainChanged { db }.into()]
            }
            C::SetMasterPan { pan } => {
                if !pan.is_finite() || !(-1.0..=1.0).contains(&pan) {
                    return reject(format!("master pan must be in [-1, 1], got {pan}"));
                }
                self.master.strip.pan = pan;
                vec![E::MasterPanChanged { pan }.into()]
            }
            C::SetMasterMute { mute } => {
                self.master.strip.mute = mute;
                vec![E::MasterMuteChanged { mute }.into()]
            }
            C::SetPanLaw { law } => {
                self.master.pan_law = law;
                vec![E::PanLawChanged { law }.into()]
            }
            C::SetSoloMode { mode } => {
                self.master.solo_mode = mode;
                vec![E::SoloModeChanged { mode }.into()]
            }

            // The event carries the captured scene so a fold appends the identical
            // one — apply and fold agree by construction rather than by re-running
            // the capture.
            C::SaveScene { name } => {
                let scene = self.capture_scene(name);
                self.scenes.push(scene.clone());
                vec![E::SceneSaved { scene }.into()]
            }
            // Out of range is a clean no-op: no event, so no undo entry for a
            // click that did nothing. The guard matches fold's.
            C::DeleteScene { index } => {
                if index >= self.scenes.len() {
                    return Vec::new();
                }
                self.scenes.remove(index);
                vec![E::SceneDeleted { index }.into()]
            }
            C::RenameScene { index, name } => {
                match self.scenes.get_mut(index) {
                    Some(s) => s.name = name.clone(),
                    None => return Vec::new(),
                }
                vec![E::SceneRenamed { index, name }.into()]
            }
            // Re-emit the same granular events the individual setters emit, so
            // every consumer downstream handles a recall through wiring it already
            // has. Tracks and sends gone since capture are skipped, never
            // mis-indexed; the values came from live, already-valid tracks, so
            // they are set without re-validation (which is also what fold does).
            C::RecallScene { index } => {
                let Some(scene) = self.scenes.get(index).cloned() else {
                    return Vec::new();
                };
                let mut events = Vec::new();
                for st in &scene.tracks {
                    let Some(t) = self.track_mut(st.track) else {
                        continue;
                    };
                    t.gain_db = st.gain_db;
                    t.pan = st.pan;
                    t.width = st.width;
                    t.shelves = st.shelves;
                    t.mute = st.mute;
                    events.push(
                        crate::track::TrackEvent::GainChanged {
                            id: st.track,
                            db: st.gain_db,
                        }
                        .into(),
                    );
                    events.push(
                        crate::track::TrackEvent::PanChanged {
                            id: st.track,
                            pan: st.pan,
                        }
                        .into(),
                    );
                    events.push(
                        crate::track::TrackEvent::WidthChanged {
                            id: st.track,
                            width: st.width,
                        }
                        .into(),
                    );
                    events.extend(st.shelves.events(st.track).map(Event::from));
                    events.push(
                        crate::track::TrackEvent::MuteChanged {
                            id: st.track,
                            mute: st.mute,
                        }
                        .into(),
                    );
                    for ss in &st.sends {
                        if let Some(s) = t.sends.iter_mut().find(|x| x.dest == ss.dest) {
                            s.level_db = ss.level_db;
                            s.pre = ss.pre;
                            events.push(
                                E::SendLevelChanged {
                                    id: st.track,
                                    dest: ss.dest,
                                    level_db: ss.level_db,
                                }
                                .into(),
                            );
                            events.push(
                                E::SendPreChanged {
                                    id: st.track,
                                    dest: ss.dest,
                                    pre: ss.pre,
                                }
                                .into(),
                            );
                        }
                    }
                }
                events
            }
        }
    }

    pub(crate) fn fold_routing(&mut self, ev: &RoutingEvent) {
        use RoutingEvent as E;
        match ev {
            E::RouteChanged { id, route } => {
                if let Some(t) = self.track_mut(*id) {
                    t.route = *route;
                }
            }
            E::HearsChanged { id, hears } => {
                if let Some(t) = self.track_mut(*id) {
                    t.hears = *hears;
                }
            }
            E::SendAdded {
                id,
                dest,
                level_db,
                pre,
            } => {
                if let Some(t) = self.track_mut(*id) {
                    let s = Send {
                        dest: *dest,
                        level_db: *level_db,
                        pre: *pre,
                    };
                    match t.sends.iter_mut().find(|x| x.dest == *dest) {
                        Some(x) => *x = s,
                        None => t.sends.push(s),
                    }
                }
            }
            E::SendLevelChanged { id, dest, level_db } => {
                if let Some(s) = self.send_mut(*id, *dest) {
                    s.level_db = *level_db;
                }
            }
            E::SendPreChanged { id, dest, pre } => {
                if let Some(s) = self.send_mut(*id, *dest) {
                    s.pre = *pre;
                }
            }
            E::SendRemoved { id, dest } => {
                if let Some(t) = self.track_mut(*id) {
                    t.sends.retain(|s| s.dest != *dest);
                }
            }

            E::MasterGainChanged { db } => self.master.strip.gain_db = *db,
            E::MasterPanChanged { pan } => self.master.strip.pan = *pan,
            E::MasterMuteChanged { mute } => self.master.strip.mute = *mute,
            E::PanLawChanged { law } => self.master.pan_law = *law,
            E::SoloModeChanged { mode } => self.master.solo_mode = *mode,

            E::SceneSaved { scene } => self.scenes.push(scene.clone()),
            E::SceneDeleted { index } => {
                if *index < self.scenes.len() {
                    self.scenes.remove(*index);
                }
            }
            E::SceneRenamed { index, name } => {
                if let Some(s) = self.scenes.get_mut(*index) {
                    s.name = name.clone();
                }
            }
        }
    }

    /// One track's send to `dest`, for mutation.
    fn send_mut(&mut self, id: TrackId, dest: TrackId) -> Option<&mut Send> {
        self.track_mut(id)?
            .sends
            .iter_mut()
            .find(|s| s.dest == dest)
    }

    /// Snapshot every track's recallable mixer state into a named scene.
    fn capture_scene(&self, name: String) -> MixerScene {
        let tracks = self
            .tracks
            .iter()
            .map(|t| SceneTrack {
                track: t.id,
                gain_db: t.gain_db,
                pan: t.pan,
                width: t.width,
                shelves: t.shelves,
                mute: t.mute,
                sends: t
                    .sends
                    .iter()
                    .map(|s| SceneSend {
                        dest: s.dest,
                        level_db: s.level_db,
                        pre: s.pre,
                    })
                    .collect(),
            })
            .collect();
        MixerScene { name, tracks }
    }

    /// Whether signal put into `from` arrives at `to`, by any chain of routes
    /// and sends.
    ///
    /// **The question a surface has to ask before the click.** Adding an edge
    /// `src → dest` closes a loop exactly when `dest` already reaches `src`, so
    /// this is what greys the cells of a routing matrix — and greying is only
    /// worth anything if it agrees with what the command would do, which is
    /// asserted exhaustively in this module's tests.
    ///
    /// Not `would_cycle` with the edge added: that means
    /// mutating the document and putting it back, which is right for a command
    /// applied once and wrong for a grid that asks about every cell on screen
    /// every frame.
    ///
    /// `from == to` is **false** — a track does not reach itself by standing
    /// still. The self case is refused by the commands for its own reason, and
    /// a caller that cares about it says so.
    pub fn reaches(&self, from: TrackId, to: TrackId) -> bool {
        // Both resolved to indices before anything is walked: an edge naming a
        // track that is not there is **not** an edge — the engine has no such
        // wire either — so a dangling `dest` must not be able to match a
        // dangling `to`.
        let (Some(start), Some(target)) = (self.track_index(from), self.track_index(to)) else {
            return false;
        };
        let mut seen = vec![false; self.tracks.len()];
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let t = &self.tracks[i];
            let route = match t.route {
                Route::Track(dest) => Some(dest),
                Route::Master => None,
            };
            let sends = t.sends.iter().map(|s| s.dest);
            for dest in route.into_iter().chain(sends).chain(self.hearing(t.id)) {
                // A self-edge is inert, for the same reason it is in
                // `would_cycle`.
                let Some(j) = self.track_index(dest).filter(|&j| j != i) else {
                    continue;
                };
                if j == target {
                    return true;
                }
                if !std::mem::replace(&mut seen[j], true) {
                    stack.push(j);
                }
            }
        }
        false
    }

    /// The tracks that have an output of this one's instrument to themselves.
    pub fn hearing(&self, id: TrackId) -> impl Iterator<Item = TrackId> + '_ {
        let hears = move |t: &&Track| t.hears.is_some_and(|of| of.track == id);
        self.tracks.iter().filter(hears).map(|t| t.id)
    }

    /// Does the track graph contain a cycle?
    ///
    /// Mirrors the engine's acyclicity rule: a track's main route and each of its
    /// sends are edges, and a Kahn topological sort that cannot consume every
    /// node means a feedback loop. Self-routes and routes to unknown tracks are
    /// inert (no edge), exactly as in the engine.
    pub(crate) fn would_cycle(&self) -> bool {
        let n = self.tracks.len();
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut indeg = vec![0usize; n];
        let add_edge =
            |from: usize, dest: TrackId, adj: &mut Vec<Vec<usize>>, indeg: &mut Vec<usize>| {
                if let Some(di) = self.track_index(dest) {
                    if di != from {
                        adj[from].push(di);
                        indeg[di] += 1;
                    }
                }
            };
        for (i, t) in self.tracks.iter().enumerate() {
            if let Route::Track(dest) = t.route {
                add_edge(i, dest, &mut adj, &mut indeg);
            }
            for s in &t.sends {
                add_edge(i, s.dest, &mut adj, &mut indeg);
            }
            if let Some(from) = t.hears.and_then(|of| self.track_index(of.track)) {
                add_edge(from, t.id, &mut adj, &mut indeg);
            }
        }
        let mut order: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
        let mut qi = 0;
        while qi < order.len() {
            let i = order[qi];
            qi += 1;
            for &d in &adj[i] {
                indeg[d] -= 1;
                if indeg[d] == 0 {
                    order.push(d);
                }
            }
        }
        order.len() != n
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;
use crate::track::Track;

impl Track {
    /// Take away the lanes that drove this track's send to `dest`, which is
    /// gone, and say so: a lane left behind would be a curve that drives
    /// nothing and cannot be told from one that does. In the same edit as
    /// the send's removal, so one undo brings both back.
    ///
    /// For `apply` only. An event that removes a send says nothing about
    /// lanes, because a document may hold a lane with no send (older files
    /// do) and a diff toward one must be able to say so.
    pub(crate) fn drop_send_lanes(&mut self, dest: TrackId) -> Vec<Event> {
        let target = crate::automation::AutomationTarget::SendLevel { dest };
        let gone: Vec<_> = (self.lanes.iter())
            .filter(|l| l.target == target)
            .map(|l| l.id)
            .collect();
        self.lanes.retain(|l| l.target != target);
        for v in &mut self.versions {
            v.lanes.retain(|l| l.target != target);
        }
        let track = self.id;
        gone.into_iter()
            .map(|lane| crate::automation::AutomationEvent::LaneRemoved { track, lane }.into())
            .collect()
    }
}

/// Diff a track's aux sends. Identity is `dest`, so a send is added, removed, or
/// changed in place — there is no ordering to reconcile.
pub(crate) fn diff_sends(events: &mut Vec<Event>, work: &mut Document, id: TrackId, nt: &Track) {
    let wt = work.track(id).expect("track present").clone();
    for ws in &wt.sends {
        if !nt.sends.iter().any(|ns| ns.dest == ws.dest) {
            emit(
                events,
                work,
                RoutingEvent::SendRemoved { id, dest: ws.dest }.into(),
            );
        }
    }
    for ns in &nt.sends {
        match wt.sends.iter().find(|ws| ws.dest == ns.dest) {
            None => emit(
                events,
                work,
                RoutingEvent::SendAdded {
                    id,
                    dest: ns.dest,
                    level_db: ns.level_db,
                    pre: ns.pre,
                }
                .into(),
            ),
            Some(ws) => {
                if ws.level_db != ns.level_db {
                    emit(
                        events,
                        work,
                        RoutingEvent::SendLevelChanged {
                            id,
                            dest: ns.dest,
                            level_db: ns.level_db,
                        }
                        .into(),
                    );
                }
                if ws.pre != ns.pre {
                    emit(
                        events,
                        work,
                        RoutingEvent::SendPreChanged {
                            id,
                            dest: ns.dest,
                            pre: ns.pre,
                        }
                        .into(),
                    );
                }
            }
        }
    }
}

/// Diff the master's settings — five independent scalars, each its own event.
/// Its chain and lanes are [`crate::master::diff_strip`]'s.
pub(crate) fn diff_master(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.master.strip.gain_db != new.master.strip.gain_db {
        emit(
            events,
            work,
            RoutingEvent::MasterGainChanged {
                db: new.master.strip.gain_db,
            }
            .into(),
        );
    }
    if work.master.strip.pan != new.master.strip.pan {
        emit(
            events,
            work,
            RoutingEvent::MasterPanChanged {
                pan: new.master.strip.pan,
            }
            .into(),
        );
    }
    if work.master.strip.mute != new.master.strip.mute {
        emit(
            events,
            work,
            RoutingEvent::MasterMuteChanged {
                mute: new.master.strip.mute,
            }
            .into(),
        );
    }
    let shelves = (work.master.strip.shelves, new.master.strip.shelves);
    crate::track::diff_shelves(events, work, TrackId::MASTER, shelves);
    if work.master.pan_law != new.master.pan_law {
        emit(
            events,
            work,
            RoutingEvent::PanLawChanged {
                law: new.master.pan_law,
            }
            .into(),
        );
    }
    if work.master.solo_mode != new.master.solo_mode {
        emit(
            events,
            work,
            RoutingEvent::SoloModeChanged {
                mode: new.master.solo_mode,
            }
            .into(),
        );
    }
}

/// Diff the scene list.
///
/// Scenes are **positional** — a snapshot has no stable id — so this is a list
/// diff, not an id diff. A recall changes only per-track levels, which
/// [`diff_track`](crate::track::diff_track) already covers; only save, delete
/// and rename reshape the list itself.
pub(crate) fn diff_scenes(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.scenes == new.scenes {
        return;
    }
    let same_len = work.scenes.len() == new.scenes.len();
    // Fast path: equal length and only names differ → one rename each.
    let only_names = same_len
        && work
            .scenes
            .iter()
            .zip(&new.scenes)
            .all(|(w, n)| w.tracks == n.tracks);
    if only_names {
        for (i, n) in new.scenes.iter().enumerate() {
            if work.scenes[i].name != n.name {
                emit(
                    events,
                    work,
                    RoutingEvent::SceneRenamed {
                        index: i,
                        name: n.name.clone(),
                    }
                    .into(),
                );
            }
        }
        return;
    }
    // General case: trim back to the common prefix (deleting from the end so
    // indices stay valid), then append the rest.
    let prefix = work
        .scenes
        .iter()
        .zip(&new.scenes)
        .take_while(|(w, n)| w == n)
        .count();
    for i in (prefix..work.scenes.len()).rev() {
        emit(events, work, RoutingEvent::SceneDeleted { index: i }.into());
    }
    for n in &new.scenes[prefix..] {
        emit(
            events,
            work,
            RoutingEvent::SceneSaved { scene: n.clone() }.into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::{TrackCommand, TrackKind};

    /// `n` tracks, wired by a bitmask over the `n * (n - 1)` possible send
    /// edges — index `k` is the edge from `k / (n - 1)` to the `k % (n - 1)`th
    /// *other* track.
    fn wired(n: usize, mask: u32) -> Document {
        let mut d = Document::default();
        for i in 0..n {
            d.apply(TrackCommand::Add {
                id: TrackId(i as u64 + 1),
                kind: TrackKind::Audio,
                name: format!("t{i}"),
            });
        }
        for k in 0..n * (n - 1) {
            if mask >> k & 1 == 0 {
                continue;
            }
            let from = k / (n - 1);
            let others: Vec<usize> = (0..n).filter(|&j| j != from).collect();
            d.apply(RoutingCommand::AddSend {
                id: TrackId(from as u64 + 1),
                dest: TrackId(others[k % (n - 1)] as u64 + 1),
                level_db: -6.0,
                pre: false,
            });
        }
        d
    }

    fn rejected(events: &[Event]) -> bool {
        events.iter().any(|e| matches!(e, Event::Rejected { .. }))
    }

    #[test]
    fn a_send_taken_away_takes_its_lane_with_it_and_undo_brings_both_back() {
        use crate::automation::{AutomationCommand, AutomationTarget};
        use crate::history::History;
        use crate::ids::LaneId;
        let target = AutomationTarget::SendLevel { dest: TrackId(2) };
        let mut h = History::new(wired(3, 0));
        h.edit(RoutingCommand::AddSend {
            id: TrackId(1),
            dest: TrackId(2),
            level_db: -6.0,
            pre: false,
        });
        h.edit(AutomationCommand::AddLane {
            track: TrackId(1),
            lane: LaneId(9),
            target,
            default: -6.0,
            scale: None,
        });
        let lanes = |h: &History| h.document().track(TrackId(1)).unwrap().lanes.len();
        let sends = |h: &History| h.document().track(TrackId(1)).unwrap().sends.len();

        // The send goes, and its lane in the same step.
        let events = h.edit(RoutingCommand::RemoveSend {
            id: TrackId(1),
            dest: TrackId(2),
        });
        assert!(!rejected(&events));
        assert_eq!((sends(&h), lanes(&h)), (0, 0));
        h.undo();
        assert_eq!((sends(&h), lanes(&h)), (1, 1), "one undo brings both back");

        // The same when it is the bus that is deleted.
        h.edit(TrackCommand::Remove { id: TrackId(2) });
        assert_eq!((sends(&h), lanes(&h)), (0, 0));
        h.undo();
        assert_eq!((sends(&h), lanes(&h)), (1, 1));
        assert!(h.document().track(TrackId(2)).is_some());
    }

    #[test]
    fn what_reaches_says_is_exactly_what_the_commands_refuse() {
        // The matrix greys the cells that would feed back, and greying is worth
        // nothing unless it agrees with the model — a grid that offers a
        // connection and then has it refused is worse than one that never
        // offered it. So the two are held together here rather than by anyone
        // remembering: over **every** four-track send graph, `reaches` must
        // predict the command's answer for every source and destination.
        //
        // Exhaustive rather than sampled: 4 tracks is 12 possible edges, and
        // 4096 graphs × 16 pairs is a few milliseconds of a cheap function.
        let n = 4;
        let mut checked = 0;
        let mut refusals = 0;
        for mask in 0..1u32 << (n * (n - 1)) {
            let doc = wired(n, mask);
            // Only graphs the model would actually let you build: `wired` uses
            // the real command, so a cyclic mask arrives here already trimmed,
            // and asking about a state that cannot exist proves nothing.
            for src in 1..=n as u64 {
                for dest in 1..=n as u64 {
                    let (src, dest) = (TrackId(src), TrackId(dest));
                    let predicted = src == dest || doc.reaches(dest, src);

                    let mut send = doc.clone();
                    let evs = send.apply(RoutingCommand::AddSend {
                        id: src,
                        dest,
                        level_db: 0.0,
                        pre: false,
                    });
                    assert_eq!(
                        predicted,
                        rejected(&evs),
                        "send {src}→{dest} in graph {mask:#014b}: reaches said {predicted}"
                    );

                    // And a *route* is the same edge, so the same prediction has
                    // to hold for it — which is what lets one greying rule serve
                    // both halves of the matrix.
                    let mut route = doc.clone();
                    let evs = route.apply(RoutingCommand::SetRoute {
                        id: src,
                        route: Route::Track(dest),
                    });
                    assert_eq!(
                        predicted,
                        rejected(&evs),
                        "route {src}→{dest} in {mask:#014b}"
                    );

                    checked += 1;
                    refusals += predicted as usize;
                }
            }
        }
        assert_eq!(checked, 4096 * 16);
        assert!(
            refusals > 0 && refusals < checked,
            "{refusals} of {checked} refused"
        );
    }

    #[test]
    fn reaching_follows_routes_and_sends_alike() {
        // Both are edges to the engine, so both are edges here. A matrix that
        // only followed sends would offer a loop through a bus chain.
        let mut d = wired(3, 0);
        let (a, b, c) = (TrackId(1), TrackId(2), TrackId(3));
        d.apply(RoutingCommand::SetRoute {
            id: a,
            route: Route::Track(b),
        });
        d.apply(RoutingCommand::AddSend {
            id: b,
            dest: c,
            level_db: 0.0,
            pre: false,
        });

        assert!(d.reaches(a, b), "a routes into b");
        assert!(d.reaches(a, c), "…and b sends on to c");
        assert!(!d.reaches(c, a), "nothing comes back");
        assert!(
            !d.reaches(a, a),
            "a track does not reach itself by standing still"
        );
    }

    #[test]
    fn an_edge_to_a_track_that_is_gone_is_not_an_edge() {
        // Removing a track leaves whatever pointed at it dangling, and the
        // engine wires nothing for a dangling edge. Two dangling edges must not
        // meet in the middle and invent a path.
        let mut d = wired(3, 0);
        let (a, b, gone) = (TrackId(1), TrackId(2), TrackId(9));
        d.apply(RoutingCommand::SetRoute {
            id: a,
            route: Route::Track(b),
        });
        d.tracks[0].sends.push(Send {
            dest: gone,
            level_db: 0.0,
            pre: false,
        });
        d.tracks[1].sends.push(Send {
            dest: gone,
            level_db: 0.0,
            pre: false,
        });

        assert!(!d.reaches(a, gone), "there is no such destination to reach");
        assert!(!d.reaches(gone, a), "and nothing starts there either");
        assert!(d.reaches(a, b), "the real edge still counts");
    }
}
