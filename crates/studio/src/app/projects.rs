//! **Several projects open at once** — which one is in front, and what becomes
//! of the rest.
//!
//! # The project in front is the app's own fields
//!
//! `app.session`, `app.driver`, `app.view` and the others mean *the project in
//! front*, as they did when there was only one. Every other open project is a
//! [`Project`] put by in [`Tabs`], holding the same fields, and changing tabs
//! **swaps** the two. So nothing that draws or dispatches has to ask which
//! project it is about, and [`App::with_project`] can run any of it on one that
//! is put by.
//!
//! # Whose is each field
//!
//! The list is in [`per_project!`] below and nowhere else, and it decides both
//! what a [`Project`] holds and what is swapped. The rule: a field is the
//! **project's** if it names something in the document (a track, a clip, a
//! processor), or describes how far somebody had got in it. Ids are handed out
//! from 1 in every project, so a set of open tracks carried over to another
//! project would not be empty or refused — it would quietly open the wrong
//! ones.
//!
//! Everything else is the **machine's or the window's**: settings, the keymap,
//! the sidebar, presets, the device dialog, the plugin manager, which panels
//! are showing. Three that could have gone either way:
//!
//! * **The knife, follow and the mixer panel** stay put. They are how the
//!   person is working, and nobody wants the mixer to vanish because the other
//!   project was last seen without it.
//! * **The layout** (arrangement, split, full roll) is the project's: a full
//!   roll is *of* a clip, and coming back to a tab should find it.
//! * **The file browser and the unsaved question** are the window's, and are
//!   dropped on a change of tab: a Save As opened for one project must not be
//!   answered for another.
//!
//! Adding a field to [`App`] without deciding this does not compile —
//! see `every_field_is_decided`.
//!
//! # Changing tabs
//!
//! The one being left is stopped, its automation pass is written, and its
//! plugins' own windows are put away (to come back with it); its plugins stay
//! loaded. Leaving while recording ends the pass and keeps the take, in the
//! project it was recorded in, and the status line says so. (Refusing to change
//! tabs until the pass was stopped would have been the other answer. A tab that
//! does not respond to a click looks broken, and nothing is lost this way.)
//!
//! The sound goes with the front project, on the same open stream: see
//! [`Session::hand_over`].
//!
//! Folders that archives were unpacked into stay until the program ends, even
//! after the tab is closed: a clip copied out of it still names its audio.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use applause_edit::{Cursor, Value};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::TransientCommand;
use applause_session::Session;

use super::{App, Layout};
use crate::guard::Pending;
use crate::intent::Intent;
use crate::tabs::{Asked, Tab, TabId};
use crate::verbs;
use crate::view::View;

/// Declare the fields of [`App`] that belong to a project, and from that one
/// list: the struct that holds them for a project not in front, how it starts,
/// the swap, and a check that every other field of [`App`] has been looked at.
macro_rules! per_project {
    (
        project: { $($(#[$doc:meta])* $field:ident: $ty:ty,)+ }
        machine: { $($machine:ident,)+ }
    ) => {
        /// An open project that is not in front. See the module docs.
        pub(super) struct Project {
            pub(super) session: Session,
            /// The driver's half that is about a project: the selection, the
            /// focus, the grid, a pass, a control being taught.
            cursor: Cursor,
            $($(#[$doc])* pub(super) $field: $ty,)+
            /// The plugins' own windows that were showing when it was left,
            /// to be shown again when it is back in front.
            windows: Vec<ProcessorId>,
        }

        impl Project {
            fn new(session: Session) -> Self {
                Self {
                    cursor: Cursor::on(&session),
                    session,
                    $($field: Default::default(),)+
                    windows: Vec::new(),
                }
            }

            /// Change places with the project in front. Only the fields: what
            /// else a change of tab means is [`App::switch_to`]'s.
            fn swap(&mut self, app: &mut App) {
                // A key held down now would never be let go in there.
                app.playing.let_go(&mut app.session);
                std::mem::swap(&mut self.session, &mut app.session);
                app.driver.swap_cursor(&mut self.cursor);
                $(std::mem::swap(&mut self.$field, &mut app.$field);)+
                // The lane tool in hand is the window's, as the roll's is:
                // it went with the lanes just now, and comes back.
                std::mem::swap(&mut self.lanes.tool, &mut app.lanes.tool);
                std::mem::swap(&mut self.lanes.shape, &mut app.lanes.shape);
                std::mem::swap(&mut self.lanes.rate, &mut app.lanes.rate);
                // Notes are numbered in each project from one.
                app.step.typed.clear();
            }
        }

        /// Never called. It names every field of [`App`], with no `..`, so that
        /// a new one does not compile until it is put in one list or the other.
        const _: fn(App) = every_field_is_decided;
        fn every_field_is_decided(app: App) {
            let App {
                session: _,
                driver: _,
                $($field: _,)+
                $($machine: _,)+
            } = app;
        }
    };
}

per_project! {
    project: {
        /// How many steps there were to undo when the button went down.
        depth_at_press: usize,
        /// Where its playhead was last frame.
        seen_playhead: applause_time::MusicalTime,
        view: View,
        following: crate::view::Following,
        roll_following: crate::view::Following,
        rolls: BTreeMap<TrackId, crate::piano::RollState>,
        shown_last: Vec<applause_edit::focus::PianoTarget>,
        roll_view: View,
        rack_rows: Option<usize>,
        roll_lane: crate::piano::LaneView,
        layout: Layout,
        before_piano: Layout,
        sheet: crate::sheet::State,
        note_rows: crate::arrange::notes::Rows,
        open: BTreeSet<TrackId>,
        takes_open: BTreeSet<TrackId>,
        /// Its lanes' heights and whatever is being done to one. The tool in
        /// hand stays with the window (see `swap`).
        lanes: crate::auto::State,
        /// The track last selected, for a verb asked for with none.
        last_track: Option<TrackId>,
        /// The sounds being tried in a clip's place.
        in_place: Option<crate::app::in_place::InPlace>,
        /// The tracks whose notes the roll draws behind the one it edits, and
        /// those notes as they were last worked out.
        behind: crate::app::BehindNotes,
        /// Where the sounds of the notes it sings are.
        sung: crate::piano::sounds::Kept,
        /// What is picked of a recording's notes, where the roll is.
        voice_roll: crate::voice_roll::State,
        take_clipped: crate::app::TakeClipped,
        browsing: Option<crate::browser::Browsing>,
        picking: Option<crate::banks::picker::Picker>,
        editors: Vec<ProcessorId>,
        in_hand: Option<super::in_hand::InHand>,
        trying: Vec<ProcessorId>,
        fresh: Vec<ProcessorId>,
        stopped: Vec<ProcessorId>,
        native: crate::native::Windows,
        strips: crate::over::Strips,
        struck: bool,
        rack_scroll: BTreeMap<TrackId, usize>,
        remembered: Option<PathBuf>,
        documents_seen: u64,
        meters: crate::meter::Meters,
        harmony: crate::harmony::Harmony,
        kits: crate::kits::Kits,
        renaming: crate::rename::Renaming,
        moving: BTreeSet<(ProcessorId, u32)>,
        autosave: Option<crate::autosave::Autosave>,
        naming_preset: Option<(super::Naming, String)>,
        canvas_w: f32,
        fit_roll_time: bool,
        untitled: u32,
        visualiser: crate::visualiser::Visualiser,
        graph: crate::graph::Graph,
        sound_lane: crate::sound_lane::Window,
        form: crate::form::Window,
        chart: crate::chart::Window,
        faces: crate::faces::Faces,
    }
    machine: {
        hand_in, prompts_in,
        roll_frame, grid_panel, shape_ask, step, playing, taps, history, under_pointer,
        clock, ears, gauges, boards, roll_keys,
        palette, quiet, keymap, float, device, manager, follow, knife, range, timing, volume_lines, mixer, tempo_lane, sections_lane, mixer_zoom,
        settings, paper_here, settings_file, settings_shown, unpacking, samples_out, typed_last_frame, prefs_ui, ctx_scale,
        sidebar, snippets, browsers_changed, freeze_meters, recent, routing, locations, export, visualising, graphing, qa, fake, sockets, called, tuner, looking, lost_tried, wide_tried,
        mixer_detached, roll_detached, looper, modulation, notepad,
        status, files, guard, held, autosave_root, recovering, presets, confirmed, leaving, titled,
        qa_until, qa_later, watched, shown, scale, os_clipboard, midi_checked, tabs,
    }
}

/// The open projects: their order along the strip, which is in front, and the
/// ones that are not.
#[derive(Default)]
pub struct Tabs {
    /// Left to right, the one in front included.
    order: Vec<TabId>,
    front: TabId,
    /// Every open project but the one in front.
    parked: BTreeMap<TabId, Project>,
    made: u64,
    /// Projects whose unsaved work the person has agreed to lose, while they
    /// are being asked about the rest on the way out.
    discarded: BTreeSet<TabId>,
    /// Two of them on screen at once, if they are — see [`super::panes`]. One
    /// is always the one in front.
    pub(super) split: Option<super::panes::Split>,
    /// What was said in the pane that is not in front, to be done at the end
    /// of the frame, and a pane whose close button was clicked.
    pub(super) later: Vec<(TabId, Intent)>,
    pub(super) hide: Option<TabId>,
}

impl Tabs {
    /// The sessions of the projects not in front.
    pub(super) fn sessions(&mut self) -> impl Iterator<Item = &mut Session> {
        self.parked.values_mut().map(|p| &mut p.session)
    }

    /// One project, in front.
    pub(super) fn one() -> Self {
        Self {
            order: vec![TabId(0)],
            ..Self::default()
        }
    }
}

/// Whether an intent may leave a different project in front. They are
/// dispatched after everything else a frame said, which was said about the
/// project that was on screen — and since ids coincide between projects, a
/// command that arrived late would not be refused, it would hit something.
pub(super) fn changes_project(intent: &Intent) -> bool {
    match intent {
        Intent::Action(id, _) => matches!(
            id.as_str(),
            "project.new"
                | "project.new-from-template"
                | "project.open"
                | verbs::OPEN_IN_TAB
                | "project.new-tab"
                | "project.close-tab"
                | "view.next-tab"
                | "view.previous-tab"
        ),
        Intent::Drop { what, .. } => matches!(
            what,
            crate::sidebar::Dragged::File {
                kind: crate::sidebar::FileKind::Project,
                ..
            }
        ),
        _ => false,
    }
}

/// The same file, however its path was spelled.
fn same_file(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || real(a) == real(b)
}

/// What a project never saved is called.
fn untitled(n: u32) -> String {
    match n {
        0 | 1 => "Untitled".into(),
        n => format!("Untitled {n}"),
    }
}

/// What a project is called: its file, or which of the untitled ones it is.
pub(super) fn name_of(session: &Session, number: u32) -> String {
    session
        .path()
        .and_then(Path::file_stem)
        .map_or_else(|| untitled(number), |s| s.to_string_lossy().into_owned())
}

impl App {
    // -- looking -----------------------------------------------------------

    /// The project sharing the screen with the one in front, if one is.
    pub fn beside(&self) -> Option<TabId> {
        let split = self.tabs.split.as_ref()?;
        split.panes.into_iter().find(|id| *id != self.tabs.front)
    }

    /// The open projects, in the order of the strip.
    pub fn tabs(&self) -> Vec<Tab> {
        self.tabs
            .order
            .iter()
            .map(|&id| {
                let (session, number) = self.project(id);
                Tab {
                    id,
                    name: name_of(session, number),
                    path: session.path().map(|p| p.display().to_string()),
                    dirty: session.is_dirty(),
                    front: id == self.tabs.front,
                    beside: self.beside() == Some(id),
                }
            })
            .collect()
    }

    /// The project in front.
    pub fn front(&self) -> TabId {
        self.tabs.front
    }

    /// The session of an open project, in front or not.
    pub fn session_of(&self, id: TabId) -> Option<&Session> {
        self.tabs.order.contains(&id).then(|| self.project(id).0)
    }

    fn project(&self, id: TabId) -> (&Session, u32) {
        match self.tabs.parked.get(&id) {
            Some(p) => (&p.session, p.untitled),
            None => (&self.session, self.untitled),
        }
    }

    /// The tab a file is already open in, if it is.
    fn tab_of(&self, path: &Path) -> Option<TabId> {
        self.tabs.order.iter().copied().find(|&id| {
            let open = self.project(id).0;
            // Where it is on its way to as well.
            let mut at = open.path().into_iter().chain(open.saving_to());
            at.any(|at| same_file(at, path))
        })
    }

    /// Whether the project in front is one nobody would miss: never saved,
    /// nothing in it, nothing done to it. Opening into it replaces it rather
    /// than leaving an empty tab behind.
    pub fn untouched(&self) -> bool {
        self.session.path().is_none()
            && self.session.saving_to().is_none()
            && !self.session.is_dirty()
            && self.session.document().tracks.is_empty()
    }

    // -- working on one that is not in front -------------------------------

    /// Run `f` with project `id` in the app's fields, and put them back.
    ///
    /// For work on a project without *going* to it: the sound stays where it
    /// is and nothing is stopped. `f` must not change tabs. `None` if there is
    /// no such project.
    pub fn with_project<R>(&mut self, id: TabId, f: impl FnOnce(&mut App) -> R) -> Option<R> {
        if !self.tabs.order.contains(&id) {
            return None;
        }
        let front = self.tabs.front;
        self.bring(id);
        let out = f(self);
        debug_assert_eq!(self.tabs.front, id, "changed tabs inside with_project");
        self.bring(front);
        Some(out)
    }

    /// Put `id`'s fields in the app and the front project's in its place.
    fn bring(&mut self, id: TabId) {
        let Some(mut project) = self.tabs.parked.remove(&id) else {
            return;
        };
        project.swap(self);
        self.tabs.parked.insert(self.tabs.front, project);
        self.tabs.front = id;
    }

    // -- changing which is in front ----------------------------------------

    /// Bring project `id` to the front: its arrangement on screen, its mixer
    /// along the bottom, and the sound with it. See the module docs for what
    /// happens to the one that was there.
    pub fn switch_to(&mut self, id: TabId) {
        if id == self.tabs.front || !self.tabs.parked.contains_key(&id) {
            return;
        }
        let left = self.leave();
        let from = self.tabs.front;
        self.bring(id);
        // In a split view it takes the pane that had the focus, unless it is
        // already in the other one.
        if let Some(split) = &mut self.tabs.split {
            split.show(id, from);
        }
        self.take_the_sound_from(from);
        // `bring` swaps the app's fields and not this list, so the one found
        // under `from` is still the arriving project's.
        let showing = self
            .tabs
            .parked
            .get_mut(&from)
            .map(|p| std::mem::replace(&mut p.windows, left))
            .unwrap_or_default();
        for processor in showing {
            self.open_editor(processor);
        }
    }

    /// Wind up the project in front before another takes its place. Returns
    /// the plugins whose own windows were put away.
    fn leave(&mut self) -> Vec<ProcessorId> {
        let t = *self.session.transient();
        let recording = t.playing && t.recording;
        self.session.audition(None);
        self.session.transport(TransientCommand::Stop);
        // The pass a moving fader was writing closes on the stop, and it has to
        // be written while this is still the project it was written on.
        let done = self.driver.pass_tick(&mut self.session);
        self.absorb(done);
        self.carry();
        self.driver.learn.armed = None;
        let renamed = self.renaming.finish();
        self.dispatch(renamed);
        self.remember_project();
        self.keep_track_inputs();

        // A picture of what is playing goes; one that was held or rendered is
        // there to come back to.
        if !self.visualiser.still() {
            self.visualiser.rest();
        }
        self.ears.rest(&mut self.session);
        self.session.watch_notes(&[]);
        (self.gauges, self.boards) = Default::default();
        self.roll_keys = Default::default();
        self.faces.rest(&self.session);

        // Questions about this project go with it.
        self.palette.close();
        self.guard = None;
        self.held = None;
        if self.files.as_ref().is_some_and(|f| f.setting.is_none()) {
            self.files = None;
        }
        if recording {
            self.status = format!("Recording stopped — the take is in {}", self.project_name());
        }

        let showing: Vec<ProcessorId> = self
            .session
            .document()
            .strips()
            .flat_map(|t| t.instrument.iter().chain(&t.fx))
            .map(|i| i.id)
            .filter(|&id| self.session.plugin_gui_visible(id))
            .collect();
        for &processor in &showing {
            self.close_editor(processor);
        }
        showing
    }

    /// Make what is on the clipboard outlive the project it was copied in —
    /// see [`applause_edit::Driver::carry`].
    pub(super) fn carry(&mut self) {
        if let Err(why) = self.driver.carry(&mut self.session) {
            self.status = why;
        }
    }

    /// Give the front project the sound `from` had: the open device, the MIDI
    /// ports and the inputs, with nothing closed or reopened — see
    /// [`Session::hand_over`].
    fn take_the_sound_from(&mut self, from: TabId) {
        let Some(was) = self.tabs.parked.get_mut(&from) else {
            return;
        };
        let events = was.session.hand_over(&mut self.session);
        // A take that landed as it was left may have brought a lane with it,
        // which is shown as it would have been had the project stayed.
        self.with_project(from, |app| app.reveal_lanes(&events));
    }

    /// Go along the strip, round the end.
    pub(super) fn step_tab(&mut self, by: isize) {
        let n = self.tabs.order.len() as isize;
        let at = self.position(self.tabs.front) as isize;
        let to = self.tabs.order[(at + by).rem_euclid(n) as usize];
        self.switch_to(to);
    }

    fn position(&self, id: TabId) -> usize {
        let found = self.tabs.order.iter().position(|t| *t == id);
        found.unwrap_or(0)
    }

    // -- making and closing them -------------------------------------------

    /// Open `session` in a tab of its own after the front one, without going
    /// to it.
    pub fn add_tab(&mut self, mut session: Session) -> TabId {
        // What is heard of an input is the machine's, and a project has it
        // from the first, not from the first time it is in front.
        session.set_monitoring(self.settings.monitor_inputs);
        self.tabs.made += 1;
        let id = TabId(self.tabs.made);
        let mut project = Project::new(session);
        project.canvas_w = self.canvas_w;
        project.autosave = self
            .autosave_root
            .as_deref()
            .map(crate::autosave::Autosave::new);
        project.untitled = self.next_untitled();
        self.tabs
            .order
            .insert(self.position(self.tabs.front) + 1, id);
        self.tabs.parked.insert(id, project);
        id
    }

    /// Whether the projects that are not in front hear armed inputs: the
    /// machine's setting, told to each of them.
    pub(super) fn monitor_parked(&mut self, on: bool) {
        for project in self.tabs.parked.values_mut() {
            project.session.set_monitoring(on);
        }
    }

    /// The lowest number no unsaved project on screen is using.
    fn next_untitled(&self) -> u32 {
        let taken: Vec<u32> = self
            .tabs
            .order
            .iter()
            .map(|&id| self.project(id))
            .filter(|(session, _)| session.path().is_none())
            .map(|(_, number)| number.max(1))
            .collect();
        (1..).find(|n| !taken.contains(n)).unwrap_or(1)
    }

    /// A new, empty project in a tab of its own, in front.
    pub fn new_tab(&mut self) -> TabId {
        let id = self.add_tab(self.session.beside());
        self.switch_to(id);
        id
    }

    /// Begin a project from the template at `path` in a tab of its own, or say
    /// why not and leave everything where it was.
    fn new_tab_from(&mut self, path: &Path) {
        let id = self.add_tab(self.session.beside());
        let value = Value::Text(path.to_string_lossy().into_owned());
        let begun = self.with_project(id, |app| {
            let done = app.run("project.new-from-template", Some(value));
            done.map(|done| app.absorb(done)).is_some()
        });
        match begun {
            Some(true) => self.switch_to(id),
            _ => self.drop_tab(id),
        }
    }

    /// Open the project at `path` in a tab of its own — or go to the tab it is
    /// open in already: two copies of one file would each save over the other.
    ///
    /// It is read before anything changes, so a file that cannot be opened
    /// leaves everything where it was and says why.
    pub fn open_tab(&mut self, path: &Path) -> Option<TabId> {
        if let Some(open) = self.tab_of(path) {
            self.switch_to(open);
            self.status = format!("{} is already open", self.project_name());
            return Some(open);
        }
        let id = self.add_tab(self.session.beside());
        let value = Value::Text(path.to_string_lossy().into_owned());
        let opened = self.with_project(id, |app| {
            if let Some(done) = app.run("project.open", Some(value)) {
                app.absorb(done);
            }
            app.driver.edit.read_grids(app.session.prefs());
            app.session.path().is_some()
        });
        if opened != Some(true) {
            self.drop_tab(id);
            return None;
        }
        self.switch_to(id);
        Some(id)
    }

    /// Close a tab, asking first if there is unsaved work in it.
    pub fn close_tab(&mut self, id: TabId) {
        self.session.notice_editors();
        if self.hold(Pending::CloseTab(id), false) {
            return;
        }
        let Some(session) = self.session_of(id) else {
            return;
        };
        if session.has_unsaved_work() {
            // Asked about with the project on screen, so the answer can be
            // given by looking at it.
            self.switch_to(id);
            self.session.finish_recording();
            self.guard = Some(Pending::CloseTab(id));
        } else {
            self.drop_tab(id);
        }
    }

    /// Close a tab without asking. There is always a project in front, so
    /// closing the last one leaves a new one.
    pub(super) fn drop_tab(&mut self, id: TabId) {
        if !self.tabs.order.contains(&id) {
            return;
        }
        if self.tabs.order.len() == 1 {
            if self.untouched() {
                return;
            }
            self.add_tab(self.session.beside());
        }
        // A view split between it and another becomes the other.
        let beside = self.beside();
        if self.tabs.split.as_ref().is_some_and(|s| s.has(id)) {
            self.tabs.split = None;
        }
        if id == self.tabs.front {
            let at = self.position(id);
            let next = self.tabs.order.get(at + 1);
            let next = next.or_else(|| self.tabs.order.get(at.wrapping_sub(1)));
            if let Some(next) = beside.or(next.copied()) {
                self.switch_to(next);
            }
        }
        self.tabs.order.retain(|t| *t != id);
        self.tabs.discarded.remove(&id);
        if let Some(mut gone) = self.tabs.parked.remove(&id) {
            gone.wind_up();
        }
    }

    /// Do what the tab strip was asked.
    pub(super) fn apply_tabs(&mut self, asked: Asked) {
        match asked {
            Asked::Show(id) => self.switch_to(id),
            Asked::Close(id) => self.close_tab(id),
            Asked::InTabs => {
                self.run("audio.projects-in-tabs", None);
            }
            Asked::New => {
                self.new_tab();
            }
            Asked::Beside(id) => self.open_beside(id),
            Asked::Move(id, to) => {
                let at = self.position(id);
                let id = self.tabs.order.remove(at);
                self.tabs.order.insert(to.min(self.tabs.order.len()), id);
            }
        }
    }

    // -- New and Open ------------------------------------------------------

    /// Take New, Open and Save As when having several projects open changes
    /// what they mean. Returns whether it did; if not, the edit layer's action
    /// runs as it always has, over the project in front.
    pub(super) fn tabbed(&mut self, id: &str, value: &Option<Value>) -> bool {
        let path = match value {
            Some(Value::Text(path)) => Some(PathBuf::from(path)),
            _ => None,
        };
        let front = self.tabs.front;
        match (id, path) {
            (verbs::OPEN_IN_TAB, Some(path)) => {
                self.open_tab(&path);
            }
            ("project.new", _) if self.settings.open_in_tabs && !self.untouched() => {
                self.new_tab();
            }
            ("project.new-from-template", Some(path))
                if self.settings.open_in_tabs && !self.untouched() =>
            {
                self.new_tab_from(&path);
            }
            // Opening the file that is already in front is going back to what
            // was saved, so it is left to replace it — asking, if there is
            // unsaved work.
            ("project.open", Some(path)) => match self.tab_of(&path) {
                Some(open) if open == front => return false,
                None if !self.settings.open_in_tabs || self.untouched() => return false,
                _ => {
                    self.open_tab(&path);
                }
            },
            ("project.save-as", Some(path)) => match self.tab_of(&path) {
                Some(open) if open != front => {
                    self.status = format!(
                        "{} is open in another tab — save under another name",
                        name_of(self.project(open).0, 0)
                    );
                }
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    // -- every project, whichever is in front ------------------------------

    /// Look after the projects not in front, once a frame: anything their
    /// plugins or the capture thread had still to say, and the autosave.
    /// Returns how long until one of them is due to be written.
    pub(super) fn tend_the_others(&mut self) -> Option<std::time::Duration> {
        let now = std::time::Instant::now();
        let mut soonest: Option<std::time::Duration> = None;
        let mut ended = Vec::new();
        for p in self.tabs.parked.values_mut() {
            p.session.poll();
            for saved in p.session.take_saved() {
                ended.push((saved, name_of(&p.session, p.untitled)));
            }
            let Some(autosave) = p.autosave.as_mut() else {
                continue;
            };
            let (wait, failed) = autosave.tick(&mut p.session, now);
            soonest = [soonest, wait].into_iter().flatten().min();
            if let Some(why) = failed {
                self.status = format!("{}: {why}", name_of(&p.session, p.untitled));
            }
        }
        for (saved, name) in ended {
            self.heed(saved, Some(name));
        }
        soonest
    }

    /// The next project with unsaved work nobody has answered for, the one in
    /// front first.
    fn unanswered(&self) -> Option<TabId> {
        let front = std::iter::once(self.tabs.front);
        front
            .chain(self.tabs.order.iter().copied())
            .find(|&id| self.project(id).0.has_unsaved_work() && !self.tabs.discarded.contains(&id))
    }

    /// Whether leaving now would lose anything, in any project.
    pub fn would_lose(&self) -> bool {
        self.unanswered().is_some()
    }

    /// On the way out: ask about the next project with unsaved work, and
    /// return whether there was one, or whether one is still being saved. Each is brought to the front to be asked
    /// about, so the name in the question is the one on screen.
    pub(super) fn ask_before_leaving(&mut self) -> bool {
        self.session.notice_editors();
        if self.hold(Pending::Quit, false) {
            return true;
        }
        let Some(id) = self.unanswered() else {
            return false;
        };
        self.switch_to(id);
        // Asked about once it is on the timeline, to be looked at.
        self.session.finish_recording();
        self.guard = Some(Pending::Quit);
        true
    }

    /// The person has agreed to lose what is unsaved in the front project.
    pub(super) fn give_up_the_front(&mut self) {
        self.tabs.discarded.insert(self.tabs.front);
    }

    /// Leaving was called off, so nothing that was agreed on the way holds.
    pub(super) fn stay(&mut self) {
        self.tabs.discarded.clear();
    }

    /// Close every project's plugin editors and throw away its autosave, on a
    /// deliberate exit.
    #[cfg_attr(target_os = "emscripten", allow(dead_code))]
    pub(super) fn wind_up_the_others(&mut self) {
        for p in self.tabs.parked.values_mut() {
            p.wind_up();
        }
    }
}

impl Project {
    /// Before it is dropped: a plugin's editor must be destroyed while its
    /// plugin still exists, and a project closed on purpose has nothing left
    /// to recover.
    fn wind_up(&mut self) {
        self.session.close_plugin_guis();
        self.native.close_all();
        self.editors.clear();
        if let Some(autosave) = self.autosave.as_mut() {
            autosave.clear(&mut self.session);
        }
    }
}
