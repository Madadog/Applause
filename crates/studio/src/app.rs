//! **The app** — one session, one cursor, one dispatcher.
//!
//! Everything else in this crate draws. This is the only place that owns the
//! [`Session`] (the DAW), the [`Driver`] (this client's cursor plus the action
//! registry) and the [`View`] (where the timeline is looking); the surfaces
//! borrow what they read and return [`Intent`]s.
//!
//! # One command path
//!
//! Every intent leaves through [`App::dispatch`] → [`Driver::apply`], so undo
//! grouping, engine republish and selection pruning happen in one place,
//! whether the gesture came from a menu, a key, a drag or the palette.
//!
//! Surfaces are handed `&Document`, not `&mut Session`: in an immediate-mode
//! GUI it is tempting to edit the document in place, and this makes it
//! impossible.
//!
//! # The frontend's own verbs
//!
//! Zoom is not an edit (see [`crate::verbs`]). Those ids are intercepted here,
//! before the session hears about them, and a test at the bottom of this file
//! stops the palette offering one the app does not perform.

mod delay;
mod in_hand;
mod in_place;
mod left;
mod listening;
mod looper;
mod modulation;
mod notepad;
mod loops;
mod panes;
mod projects;
pub mod saving;
mod sheet;
pub mod playing;
pub mod step;
mod strips;
mod graphing;
mod visualising;

pub use looper::LOOPER_VIEWPORT;
pub use loops::{Seen, LOOP_VIEWPORT};
pub use graphing::GRAPH_VIEWPORT;
pub use visualising::VISUALISER_VIEWPORT;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use egui::Ui;

use applause_edit::action::{Ctx, Outcome, Picking, Registry, Request, Value};
use applause_edit::focus::{Focus, PianoTarget};
use applause_edit::{Done, Driver, GridOf, Keymap, Palette};
use applause_model::clip::{Clip, ClipEvent};
use applause_model::ids::{ClipId, IdAlloc, LaneId, ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::prefs::Passes;
use applause_model::track::{Shelf, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Audition, GuiHome, GuiTick, HostWindow, Monitoring, Session, Trial};
use applause_time::MusicalTime;

use crate::browser::{self, Browsing};
use crate::command_bar;
use crate::files::{Chose, Files};
use crate::foot::{Foot, Panels};
use crate::grids::Shown;
use crate::guard::{self, Answer, Pending};
use crate::inspector::Inspector;
use crate::intent::Intent;
use crate::keys;
use crate::mixer::Mixer;
use crate::piano::{self, Roll, RollState};
use crate::pitch::Pitch;
use crate::rack;
use crate::settings::SnapTo;
use crate::transport::Bar;
use crate::view::View;
use crate::{theme, verbs, voice_roll};

/// How much one press of zoom-in changes the scale. A ratio rather than a
/// step, so the gesture feels the same at every zoom.
const ZOOM_STEP: f32 = 1.35;

/// What the window system knows this program as. Every window it opens says
/// so, or a taskbar files a popped-out mixer under some other program.
pub const APP_ID: &str = "applause-studio";

/// The windows the mixer and the roll pop out into. Fixed, so the window
/// system can put each back where it was last time.
pub const MIXER_VIEWPORT: &str = "applause-mixer";
pub const ROLL_VIEWPORT: &str = "applause-piano-roll";
/// Track-height steps, in points, and the range they stay inside.
const ROW_STEP: f32 = 12.0;
pub const ROW_RANGE: std::ops::RangeInclusive<f32> = 24.0..=220.0;

/// How tall the split pane opens.
const ROLL_H: f32 = 260.0;
/// The shortest the split pane may be dragged: one roll with room for notes.
const ROLL_MIN_H: f32 = 90.0;
/// How often a default MIDI input that is not plugged in is looked for again.
/// What the soundcard that is not one is called.
pub const FAKE_CARD: &str = "Made-up card";

const MIDI_RETRY: std::time::Duration = std::time::Duration::from_secs(3);
/// The shortest one of several stacked rolls is drawn. Past what fits at this
/// height, the rest of the selected clips wait, and the pane says how many.
pub const STACKED_ROLL_H: f32 = 120.0;
/// The line under a stack of rolls that says how many more there would be.
const MORE_H: f32 = 18.0;
/// What has the keyboard while a roll or a sheet covers the arrangement and
/// there is no clip in it.
pub const EMPTY_ROLL: applause_edit::focus::PanelId = applause_edit::focus::PanelId("empty-roll");

/// Something the binary was asked to do once the app has settled, rather than
/// before its first frame. See [`App::qa_later`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Later {
    /// One action from the registry, by id.
    Act(String),
    /// Insert a plugin by name and open its editor — [`App::qa_open_plugin`].
    Plugin(String),
}

/// Where the note editor is. The three placements are one widget in three
/// different rectangles — see [`crate::piano`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Layout {
    /// The arrangement alone. Notes can still be edited on its tracks.
    #[default]
    Arrange,
    /// The arrangement above, the roll below, on one shared time axis.
    Split,
    /// The roll alone, for when the part is the work.
    Piano,
    /// The whole song as sheet music — see [`crate::sheet`].
    Score,
}

/// What is being named before it is kept.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Naming {
    /// What a plugin sounds like.
    Preset(ProcessorId),
    /// The saved preset of this name for that plugin, which is to be called something else.
    Again(ProcessorId, String),
    /// The effects on a track.
    Chain(TrackId),
}

/// The whole application. The fields that are about *a project* are the one in
/// front's; the rest of the open ones are put by — see [`projects`].
pub struct App {
    pub session: Session,
    /// The client cursor and the action registry, together — see
    /// `applause_edit::drive`.
    pub driver: Driver,
    pub view: View,
    /// How the arrangement and the full roll keep up with the playhead.
    following: crate::view::Following,
    roll_following: crate::view::Following,
    /// The window a hand last did something in, and the one the palette and
    /// the plugin picker are therefore in: a popped-out mixer's prompts belong
    /// over it, not over a window that may be behind it.
    hand_in: egui::ViewportId,
    prompts_in: egui::ViewportId,
    pub palette: Palette,
    /// Chords to action ids. A file the user edits — see
    /// `applause_edit::keymap`.
    pub keymap: Keymap,

    /// Each track's roll: its keyboard, its canvas height, whether it has
    /// been framed. Per track — the roll's clips are a track's selected ones,
    /// pooled — so a stack of rolls each keeps its own, and coming back to a
    /// track finds the keyboard where it was left.
    pub rolls: BTreeMap<TrackId, RollState>,
    /// What a roll on screen last showed: see [`Self::shown_targets`].
    shown_last: Vec<PianoTarget>,
    /// The full piano roll's time axis — its own, so zooming the roll does not
    /// zoom the arrangement. The split pane shares the arrangement's
    /// [`view`](Self::view) instead, as a roll on the timeline does.
    pub roll_view: View,
    /// What a key about a grid brings up for a moment.
    pub grid_panel: crate::grids::Panel,
    /// Whether the rolls last drawn had a time axis of their own, and how
    /// wide their canvas was: what a zoom asked for from the keyboard frames
    /// into.
    pub(crate) roll_frame: (bool, f32),
    /// Notes typed into the roll from the computer's keyboard.
    pub step: step::Step,
    /// The computer's keyboard as a piano, and what it sounds.
    pub playing: playing::Playing,
    /// The steps of the song's history, in a window: see [`crate::history`].
    pub history: crate::history::History,
    /// The tempo being tapped.
    pub taps: crate::taps::Taps,
    /// A reshaping panel a verb asked for, until a roll takes it.
    pub(crate) shape_ask: Option<piano::shape::Kind>,
    /// How many plugin slots every mixer strip shows, when the split between
    /// the slots and the faders has been dragged; `None` fits the longest
    /// chain.
    pub rack_rows: Option<usize>,
    /// The lane under the roll's notes: how tall, and what it shows.
    pub roll_lane: piano::LaneView,
    /// Where the note editor is.
    pub layout: Layout,
    /// Where Escape from the full roll goes back to.
    before_piano: Layout,
    /// What this project's sheet music looks like — see [`crate::sheet`].
    pub sheet: crate::sheet::State,
    /// egui's clock at this frame, for what is done outside one.
    clock: f64,
    /// Whether the focused clip is edited in its own track row as well.
    pub note_rows: crate::arrange::notes::Rows,
    /// How many steps there were to undo when the button went down.
    depth_at_press: usize,
    /// Where the playhead was last frame.
    seen_playhead: MusicalTime,
    /// Tracks showing their automation lanes. Window state rather than a flag
    /// on the track: showing a lane must not mark the project dirty.
    pub open: BTreeSet<TrackId>,
    /// Tracks showing their stashed takes, for the same reason — see
    /// [`crate::takes`].
    pub takes_open: BTreeSet<TrackId>,
    /// The automation lanes' tool, heights and gesture — see
    /// [`crate::auto::State`].
    pub lanes: crate::auto::State,
    /// The track last selected in this project, and the one the pointer is
    /// over in the arrangement: what a verb asked for with no track selected
    /// is about.
    pub last_track: Option<TrackId>,
    pub(crate) behind: BehindNotes,
    /// What the notes of a recording are seen by, where the roll is.
    pub voice_roll: voice_roll::State,
    /// Where the sounds of the tracks that sing are, for the rolls.
    sung: piano::sounds::Kept,
    /// Which armed tracks' inputs have clipped in the pass being recorded, or
    /// the last one — see [`Self::watch_take`].
    pub(crate) take_clipped: TakeClipped,
    pub under_pointer: Option<TrackId>,

    /// The plugin picker, if one is open, and which slot it is filling.
    pub browsing: Option<Browsing>,
    /// Processors with a generic parameter editor open, in the order they were
    /// opened. egui owns where each window is and how big; this owns only that
    /// it exists. A processor that leaves the document takes its entry with it.
    pub editors: Vec<ProcessorId>,
    /// The instrument whose window was pressed last, which has the keyboard.
    in_hand: Option<in_hand::InHand>,
    /// The plugins whose own editor is being tried out in another process
    /// before it is opened in this one (`applause_session::trial`).
    pub(crate) trying: Vec<ProcessorId>,
    /// Those put in from the picker just now, whose window is to open.
    fresh: Vec<ProcessorId>,
    /// Processors whose process has ended, and the user has been told.
    stopped: Vec<ProcessorId>,
    /// The windows lent to plugins drawing their *own* editors — see
    /// [`crate::native`]. The alternative to [`Self::editors`]: a plugin with
    /// an editor of its own gets a window, and one without gets sliders.
    pub native: crate::native::Windows,
    /// What is over the editors in them — see [`crate::over`].
    strips: crate::over::Strips,
    /// Whether a key on one of those is held down, as of the last look.
    struck: bool,
    /// Whether Applause is the app in use, for keeping its other windows
    /// above the main one — see [`App::float_windows`].
    float: Float,
    /// Where each track's insert chain is scrolled to, for chains longer than
    /// the box.
    pub rack_scroll: BTreeMap<TrackId, usize>,

    /// The audio-device dialog, and with it whether this app may touch a
    /// soundcard at all. Sealed by default; only [`App::enable_audio`] unseals
    /// it, which the binary calls and no test does.
    pub device: crate::device::Settings,
    /// The plugin manager — see [`crate::manager`]. Needs no seal of its own:
    /// its list comes from the session's catalogue, which tests seal.
    pub manager: crate::manager::Manager,

    /// Whether the arrangement scrolls to keep the playhead in frame.
    pub follow: bool,
    /// Whether the knife is out. It changes what a click on the arrangement
    /// means and nothing else.
    pub knife: bool,
    /// Whether the tool is out that picks out time wherever a drag begins.
    pub range: bool,
    /// Whether the hits of the recordings are shown on their clips, to be moved.
    pub timing: bool,
    /// Whether the volume lines of recordings are shown, to be drawn — see
    /// [`crate::arrange::levels`].
    pub volume_lines: bool,
    /// Whether the mixer panel is showing along the bottom.
    pub mixer: bool,
    /// What would be cut out of the selected clips, while that is asked.
    pub(crate) quiet: crate::quiet::Quiet,
    /// Whether the tempo lane is drawn under the ruler.
    pub tempo_lane: bool,
    /// Whether the song's sections have a lane under the ruler.
    pub sections_lane: bool,
    /// This project's chords and key — see [`crate::harmony`].
    pub harmony: crate::harmony::Harmony,
    /// Which of its tracks are drums.
    kits: crate::kits::Kits,
    /// How far the console is zoomed. See [`crate::mixer::ZOOM_RANGE`].
    pub mixer_zoom: f32,
    /// This machine's settings, and the window that edits them.
    pub settings: crate::settings::Settings,
    /// What printers hold where this machine is, for who has not chosen.
    paper_here: crate::pdf::Paper,
    /// The file this machine's settings are kept in, once the app has been
    /// given one: by [`Self::adopt_machine`], which only the binary calls, or
    /// by [`Self::keep_settings_in`] for a test with a folder of its own. An
    /// app that was never given one — every other test — reads no settings
    /// file and writes none.
    settings_file: Option<PathBuf>,
    /// That file as the Preferences window names it.
    settings_shown: String,
    /// The folder archives are unpacked under when it is the machine's, to be
    /// cleared away on a clean exit. See [`Self::adopt_machine`].
    unpacking: Option<PathBuf>,
    /// Whether a text field had the keyboard when the last frame ended.
    ///
    /// egui drops a field's focus the moment an Escape arrives, before this
    /// frame's keymap runs, so asking egui alone would let the Escape that
    /// closes a rename field also back out of the editor. See
    /// [`Self::keys_held`].
    typed_last_frame: bool,
    pub prefs_ui: crate::prefs_ui::Prefs,
    /// A UI scale waiting to be applied. egui wants this set on the context
    /// rather than passed down, and doing it mid-frame would re-lay-out
    /// everything already drawn.
    ctx_scale: Option<f32>,
    /// The project last put at the top of the recent list, so it is put
    /// there once rather than every frame — see [`Self::remember_project`].
    remembered: Option<PathBuf>,
    /// [`Session::documents`] as last seen, so a newly opened project gets its
    /// tracks' inputs back once — see [`Self::keep_track_inputs`].
    documents_seen: u64,
    /// The browser down the left — see [`crate::sidebar`].
    pub sidebar: crate::sidebar::Sidebar,
    /// Where snippets are kept when no folder is set for them: this machine's,
    /// so `None` until [`Self::adopt_machine`].
    pub snippets: Option<PathBuf>,
    /// What the sidebar remembers has changed, and has not been written down.
    browsers_changed: bool,
    /// Every mixer strip's meter, moved on once a frame — see
    /// [`crate::meter`].
    pub meters: crate::meter::Meters,
    /// Every input of the device: its meter, and the window of them.
    pub sockets: crate::inputs::Sockets,
    /// What each socket of the open input is called: what was typed for it on
    /// this machine, and where nothing was, what the backend calls it. Worked
    /// out once a frame.
    pub called: Vec<String>,
    pub tuner: crate::tuner::Tuner,
    /// Whether anything looked at the inputs' levels in the last frame.
    looking: bool,
    /// When a device that went away was last looked for, and how long to
    /// leave it before looking again, in seconds.
    lost_tried: (f64, f64),
    /// The device that was last found to have too few outputs, and how many were asked for.
    wide_tried: Option<(String, usize)>,
    /// Draw the meters as they stand rather than moving them on from the
    /// engine — for a snapshot or a QA shot of a meter in a given state,
    /// which a session with no device would otherwise empty on the first
    /// frame. The load and the missed deadlines read nought: they are how busy
    /// the machine drawing the picture was.
    pub freeze_meters: bool,
    /// Whether an event loop looks out for what comes from outside and runs the
    /// plugin editors when no frame does ([`stirring`](Self::stirring),
    /// [`away`](Self::away)).
    /// With none, in a test or a script, frames have to keep coming for both.
    pub watched: bool,
    /// The DSP load and the count of xruns on the bar, and when they were put
    /// there: the last frame.
    shown: (f32, u64, std::time::Instant),
    /// The Recent Projects window — see [`crate::recent`].
    pub recent: crate::recent::Recent,
    /// The window that asks what of a SoundFont goes into a sampler, while it
    /// does.
    pub picking: Option<crate::banks::picker::Picker>,
    /// The samples of a SoundFont being written as files.
    samples_out: Option<applause_session::banks::Unpacking>,
    /// A track name being typed in place, in either the header column or a
    /// mixer strip. One value for both, because only one name is ever being
    /// edited — see [`crate::rename`].
    pub renaming: crate::rename::Renaming,
    /// Whether the routing matrix window is open. A window rather than a
    /// panel, so it can be as wide as the project rather than whatever is left
    /// beside the timeline.
    pub routing: bool,
    /// Whether the Locations window is open — see [`crate::locations`].
    pub locations: bool,
    /// The sounds being tried in a clip's place.
    in_place: Option<in_place::InPlace>,
    /// The Export window — see [`crate::export`].
    pub export: crate::export::Window,
    /// The song's chord sheet — see [`crate::chart`].
    pub chart: crate::chart::Window,
    /// A song being made of a loop — see [`crate::form`].
    pub form: crate::form::Window,
    /// A lane being drawn from a sound — see [`crate::sound_lane`].
    pub sound_lane: crate::sound_lane::Window,
    /// What the visualiser is looking at in this project, and how its window
    /// is being used — see [`crate::visualiser`].
    pub visualiser: crate::visualiser::Visualiser,
    pub visualising: crate::visualiser::Window,
    /// What the node graph is of in this project, and whether its window is
    /// open — see [`crate::graph`].
    pub graph: crate::graph::Graph,
    pub graphing: crate::graph::Window,
    /// What everything on screen that shows sound is listening to — see
    /// [`crate::ears`].
    pub ears: crate::ears::Ears,
    /// How loud the processor of each open window is.
    pub gauges: crate::gauges::Gauges,
    /// What the instruments of open windows are being played.
    pub boards: crate::clavier::Boards,
    /// Whose keys the rolls on screen draw.
    roll_keys: listening::RollKeys,
    /// What the built-ins' own windows have heard, and what is picked in them
    /// — see [`crate::faces`].
    pub faces: crate::faces::Faces,
    /// The QA script driving this app, if one is — see [`crate::qa`].
    pub qa: Option<std::sync::Arc<std::sync::Mutex<crate::link::Link>>>,
    /// The soundcard that is not one, when a script or a test runs on it. See
    /// [`App::enable_fake_audio`].
    pub fake: Option<std::sync::Arc<crate::fake::Desk>>,
    /// Whether the mixer is in a window of its own rather than the bottom
    /// panel. Closing that window puts it back.
    pub mixer_detached: bool,
    /// The looper's panel: whether it is open, and where — see
    /// [`crate::looper`].
    pub looper: crate::looper::State,
    /// Whether the panel of LFOs and macros is open.
    pub modulation: bool,
    /// The song's words and remarks, at the right of the arrangement.
    notepad: crate::notepad::Notepad,
    /// Whether the piano roll is in a window of its own. While it is, the main
    /// window is the arrangement, whatever the layout says.
    pub roll_detached: bool,
    /// The last thing an action had to say, for the status line.
    pub status: String,

    /// Parameters a plugin's own editor moved *last* frame, so this frame can
    /// tell the start of a gesture from the middle of one.
    moving: BTreeSet<(ProcessorId, u32)>,

    /// The file browser, if a path is being chosen — see [`crate::files`].
    pub files: Option<Files>,
    /// The question standing between unsaved work and whatever would destroy
    /// it, and what that was — see [`crate::guard`].
    pub guard: Option<Pending>,
    /// What waits for a project to be written — see [`saving`].
    pub held: Option<saving::Held>,
    /// Unsaved work written aside as it happens — see [`crate::autosave`].
    /// `None` until the binary asks for it, so no test writes into the
    /// user's state directory.
    autosave: Option<crate::autosave::Autosave>,
    /// Where those copies go, so that a tab opened later gets its own.
    autosave_root: Option<PathBuf>,
    /// What a crash left behind, still being offered back.
    pub recovering: Vec<applause_session::Recoverable>,
    /// This machine's presets. `None` until `adopt_settings`, like the rest of
    /// what is this machine's, so no test reads or writes the user's library.
    pub presets: Option<crate::presets::Library>,
    /// A preset being named before it is kept: for which processor, and the
    /// name so far.
    pub naming_preset: Option<(Naming, String)>,
    /// Whether the action being dispatched is one the user has already been
    /// asked about. Otherwise answering "discard" and then running the thing
    /// would ask about it again, forever.
    confirmed: bool,
    /// Whether the window has been allowed to close. The close request is
    /// *cancelled* while the guard is up, so this is what stops the second one
    /// being cancelled too.
    leaving: bool,
    /// What the title bar currently says, so it is set when it changes and not
    /// sixty times a second.
    titled: String,
    /// When a QA recording pass should stop itself. See [`App::qa_record`].
    qa_until: Option<std::time::Instant>,
    /// What to do once the app has been sitting still for a while, and when.
    /// See [`App::qa_later`].
    qa_later: Option<(std::time::Instant, Vec<Later>)>,
    /// Width of the arrangement canvas last frame, so "reveal the playhead"
    /// and "fit the project" have something to fit *into*. Zero until the
    /// first frame has been drawn, which is why both guard against it.
    canvas_w: f32,
    /// The full roll is to frame the clips it opens on, horizontally, the next
    /// time it is drawn — when there is a width to fit into.
    fit_roll_time: bool,
    /// Points to physical pixels, as of last frame. A plugin drawing into a
    /// window of ours has to be told its scale, or a hidpi screen gets a
    /// quarter-size editor.
    scale: f32,
    /// Text for the system clipboard, after a copy. See [`App::dispatch`].
    os_clipboard: Option<String>,
    /// When the default MIDI inputs were last looked for. See
    /// [`App::poll_default_midi`].
    midi_checked: Option<std::time::Instant>,
    /// Which of the untitled projects this is, for telling them apart. 0 and 1
    /// are both plain "Untitled".
    untitled: u32,
    /// The other open projects, and the order they are shown in.
    tabs: projects::Tabs,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self::with_session(Session::new(applause_session::Config::default()))
    }

    /// An app around a session someone else built — a demo project, a fixture,
    /// a file named on the command line.
    pub fn with_session(session: Session) -> Self {
        let mut driver = Driver::new();
        driver.save_meanwhile = true;
        verbs::install(&mut driver.registry);
        // The live grid starts from the project's saved one. There are two
        // copies on purpose: the pref is saved, and the live one carries the
        // momentary Ctrl bypass.
        driver.edit.read_grids(session.prefs());

        Self {
            session,
            driver,
            view: View::default(),
            palette: Palette::default(),
            following: Default::default(),
            roll_following: Default::default(),
            hand_in: egui::ViewportId::ROOT,
            prompts_in: egui::ViewportId::ROOT,
            keymap: verbs::keymap(),
            rolls: BTreeMap::new(),
            shown_last: Vec::new(),
            roll_view: View::default(),
            grid_panel: Default::default(),
            roll_frame: (false, 0.0),
            shape_ask: None,
            step: step::Step::new(),
            playing: Default::default(),
            history: Default::default(),
            taps: Default::default(),
            roll_lane: piano::LaneView::default(),
            rack_rows: None,
            layout: Layout::default(),
            before_piano: Layout::Arrange,
            sheet: Default::default(),
            clock: 0.0,
            note_rows: Default::default(),
            depth_at_press: 0,
            seen_playhead: MusicalTime::ZERO,
            open: BTreeSet::new(),
            takes_open: BTreeSet::new(),
            lanes: crate::auto::State::default(),
            last_track: None,
            behind: BehindNotes::default(),
            voice_roll: voice_roll::State::default(),
            sung: Default::default(),
            take_clipped: TakeClipped::default(),
            under_pointer: None,
            browsing: None,
            editors: Vec::new(),
            in_hand: None,
            trying: Vec::new(),
            fresh: Vec::new(),
            stopped: Vec::new(),
            native: crate::native::Windows::default(),
            strips: Default::default(),
            struck: false,
            float: Float::default(),
            rack_scroll: BTreeMap::new(),
            device: crate::device::Settings::default(),
            manager: crate::manager::Manager::default(),
            follow: true,
            knife: false,
            range: false,
            timing: false,
            volume_lines: false,
            mixer: true,
            quiet: Default::default(),
            tempo_lane: true,
            sections_lane: true,
            harmony: Default::default(),
            kits: Default::default(),
            mixer_zoom: 1.0,
            settings: crate::settings::Settings::default(),
            paper_here: crate::pdf::Paper::default(),
            settings_file: None,
            settings_shown: String::new(),
            unpacking: None,
            typed_last_frame: false,
            prefs_ui: crate::prefs_ui::Prefs::default(),
            ctx_scale: None,
            remembered: None,
            documents_seen: 0,
            meters: Default::default(),
            sockets: Default::default(),
            called: Vec::new(),
            tuner: Default::default(),
            looking: false,
            lost_tried: (0.0, 2.0),
            wide_tried: None,
            sidebar: Default::default(),
            freeze_meters: false,
            watched: false,
            shown: (0.0, 0, std::time::Instant::now()),
            recent: crate::recent::Recent::default(),
            picking: None,
            samples_out: None,
            renaming: crate::rename::Renaming::default(),
            routing: false,
            locations: false,
            in_place: None,
            export: Default::default(),
            chart: Default::default(),
            form: Default::default(),
            sound_lane: Default::default(),
            visualiser: Default::default(),
            graph: Default::default(),
            graphing: Default::default(),
            ears: Default::default(),
            gauges: Default::default(),
            boards: Default::default(),
            roll_keys: Default::default(),
            faces: Default::default(),
            visualising: Default::default(),
            qa: None,
            fake: None,
            mixer_detached: false,
            looper: Default::default(),
            modulation: false,
            notepad: Default::default(),
            roll_detached: false,
            status: String::new(),
            moving: BTreeSet::new(),
            files: None,
            guard: None,
            held: None,
            autosave: None,
            autosave_root: None,
            recovering: Vec::new(),
            presets: None,
            snippets: None,
            browsers_changed: false,
            naming_preset: None,
            confirmed: false,
            leaving: false,
            titled: String::new(),
            qa_until: None,
            qa_later: None,
            canvas_w: 0.0,
            fit_roll_time: false,
            scale: 1.0,
            os_clipboard: None,
            midi_checked: None,
            untitled: 0,
            tabs: projects::Tabs::one(),
        }
    }

    /// An app over a fixture project, for `--demo` and for tests.
    ///
    /// Built through [`crate::fixture::populate`] rather than handed a
    /// `Document`, because the session owns the id allocator and has to mint
    /// the fixture's ids itself, or the next new clip collides with an old one.
    pub fn demo(shape: crate::fixture::Shape) -> Self {
        let mut session = Session::new(applause_session::Config::default());
        crate::fixture::populate(&mut session, shape);
        // Sealed to the built-ins, so a test that opens the picker does not
        // scan (and `dlopen`) this machine's plugins. (The hidden-plugin list
        // is sealed already: every new session's is.)
        session.set_catalogue(applause_session::Catalogue::builtins_only());
        Self::with_session(session)
    }

    /// An app over the fixture that is hard to write out — see
    /// [`crate::fixture::recital`].
    pub fn recital() -> Self {
        let mut session = Session::new(applause_session::Config::default());
        crate::fixture::recital(&mut session);
        session.set_catalogue(applause_session::Catalogue::builtins_only());
        Self::with_session(session)
    }

    /// An app over the fixture that is music — see [`crate::fixture::song`].
    pub fn song() -> Self {
        let mut session = Session::new(applause_session::Config::default());
        crate::fixture::song(&mut session);
        session.set_catalogue(applause_session::Catalogue::builtins_only());
        Self::with_session(session)
    }

    /// An app over a mix with instruments, chains and buses — see
    /// [`crate::fixture::mix`].
    pub fn mix() -> Self {
        let mut session = Session::new(applause_session::Config::default());
        crate::fixture::mix(&mut session);
        session.set_catalogue(applause_session::Catalogue::builtins_only());
        Self::with_session(session)
    }

    // -- the sound ---------------------------------------------------------

    /// Turn the audio on: enumerate real devices from here on, and open one.
    ///
    /// **Only the binary calls this.** Every other entry point leaves the app
    /// silent, so no test can touch a soundcard.
    ///
    /// An input is opened along with the output, falling back to playback
    /// alone: a record button that needs a trip to a dialog first looks broken,
    /// and refusing to start because something else holds the microphone would
    /// be worse.
    pub fn enable_audio(&mut self) {
        self.device = crate::device::Settings::live();
        let with_input = applause_session::DeviceRequest {
            input: Some(applause_session::InputRequest::default()),
            ..applause_session::DeviceRequest::default()
        };
        if !self.open_device(with_input) {
            self.open_device(applause_session::DeviceRequest::default());
        }
    }

    /// Run the audio with no soundcard: everything plays, at the speed it
    /// would, and goes nowhere. For a script, whose pictures would otherwise
    /// all be of a mix standing still.
    pub fn enable_dry_audio(&mut self) {
        let cfg = *self.session.config();
        let (mut player, _) = self.session.open_device_by_hand(cfg);
        std::thread::spawn(move || {
            const FRAMES: usize = 256;
            let mut out = [0.0f32; 2 * FRAMES];
            let began = std::time::Instant::now();
            let mut played = 0u64;
            while !player.closed() {
                player.play(&mut out, 2, cfg.sample_rate);
                played += FRAMES as u64;
                let due = began
                    + std::time::Duration::from_secs_f64(
                        played as f64 / f64::from(cfg.sample_rate),
                    );
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
            }
        });
        self.status = "Audio: running without a soundcard".into();
    }

    /// Run the audio on a soundcard that is not one ([`crate::fake`]), with
    /// `inputs` made-up sockets. From here on every device this app opens is
    /// that one, so the dialog, a card that goes away and one that comes back
    /// can all be tried where no microphone may be opened.
    pub fn enable_fake_audio(&mut self, inputs: usize) -> std::sync::Arc<crate::fake::Desk> {
        let desk = crate::fake::Desk::new(inputs.min(applause_session::MAX_INPUTS));
        self.fake = Some(std::sync::Arc::clone(&desk));
        let request = applause_session::DeviceRequest {
            input: (inputs > 0).then(|| applause_session::InputRequest {
                device: None,
                channels: Some(inputs),
            }),
            ..applause_session::DeviceRequest::default()
        };
        self.open_device(request);
        desk
    }

    /// Open the made-up card as `request` asks, as far as it can be: so many
    /// of its inputs, at such a rate.
    fn open_fake(
        &mut self,
        desk: std::sync::Arc<crate::fake::Desk>,
        request: applause_session::DeviceRequest,
    ) -> Result<(), String> {
        use crate::fake::{Voices, CALLBACKS, PERIOD};
        if desk.gone() {
            return Err(format!("{FAKE_CARD} is not connected"));
        }
        let wide = match &request.input {
            Some(input) => input.channels.unwrap_or(2).clamp(1, desk.inputs().max(1)),
            None => 0,
        }
        .min(desk.inputs());
        let out_wide = request.output_channels.unwrap_or(2).clamp(2, crate::fake::OUTPUTS);
        let rate = request
            .sample_rate
            .map_or(self.session.config().sample_rate, |r| r as f32);
        let cfg = applause_session::Config {
            sample_rate: rate,
            max_in_channels: wide,
            ..*self.session.config()
        };
        let (mut player, mut input) = self.session.open_device_by_hand(cfg);
        let period = request
            .period
            .map_or(PERIOD, |p| p as usize)
            .clamp(16, 4096);
        if let Some(device) = self.session.device_mut() {
            let input = (wide > 0).then_some(FAKE_CARD);
            device.pretend(FAKE_CARD, input, period as u32, CALLBACKS);
            device.pretend_ports(&desk.ports());
            device.pretend_outputs(out_wide);
            // Unplugged, it stops asking for sound, and is found out as a
            // soundcard is.
            device.watch();
        }
        self.session.remember_request(request);
        std::thread::spawn(move || {
            // The whole desk is made, and the first `wide` of it handed over.
            let all = desk.inputs().max(1);
            let mut voices = Voices::new(&desk, cfg.sample_rate);
            let mut made = vec![0.0f32; all * period];
            let mut out = vec![0.0f32; out_wide * period];
            let began = std::time::Instant::now();
            let mut played = 0u64;
            while !player.closed() {
                if !desk.gone() {
                    voices.fill(&mut made);
                    if wide > 0 && input.slots() >= wide * period {
                        for frame in made.chunks_exact(all) {
                            for x in &frame[..wide] {
                                let _ = input.push(*x);
                            }
                        }
                    }
                    player.play(&mut out, out_wide, cfg.sample_rate);
                    desk.heard(&out, out_wide);
                }
                played += period as u64;
                let due = began
                    + std::time::Duration::from_secs_f64(
                        played as f64 / f64::from(cfg.sample_rate),
                    );
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
            }
        });
        Ok(())
    }

    /// Open a device and say on the status line what happened. Returns whether
    /// there is now audio. A failure leaves the app running without sound: a
    /// session edits and renders fine without a device.
    pub fn open_device(&mut self, request: applause_session::DeviceRequest) -> bool {
        if let Some(desk) = self.fake.clone() {
            let opened = match self.open_fake(desk, request) {
                Ok(()) => {
                    let d = self.session.device().expect("just opened");
                    self.status = format!("Audio: {}", crate::device::playing_through(d));
                    true
                }
                Err(why) => {
                    self.status = format!("No audio: {why}");
                    false
                }
            };
            self.refit_inputs();
            return opened;
        }
        // What is open now, to go back to if this cannot be had: asking for
        // an interface that is switched off should not cost the one that works.
        let before = (self.session.device().is_some())
            .then(|| self.session.device_request().clone())
            .filter(|was| *was != request);
        let opened = match self.session.open_device(request) {
            Ok(d) => {
                self.status = format!("Audio: {}", crate::device::playing_through(d));
                for warning in &d.warnings {
                    self.status.push_str(&format!(" — but {warning}"));
                }
                true
            }
            Err(e) => {
                let why = crate::device::plain_error(&e.to_string());
                self.status = match before.map(|was| self.session.open_device(was)) {
                    Some(Ok(d)) => format!(
                        "Could not open that: {why}. Still playing through {}",
                        d.output_name
                    ),
                    _ => format!("No audio: {why}"),
                };
                self.session.device().is_some()
            }
        };
        self.refit_inputs();
        opened
    }

    /// Notice a device that has gone away, keep what it was recording, and
    /// go on asking for it until it is back.
    fn tend_device(&mut self, now: f64) {
        if let Some(why) = self.session.device_fault() {
            self.session.lose_device(&why);
            let lost = self.session.lost().expect("just lost");
            self.status = format!(
                "{} stopped: {}. {}Looking for it…",
                lost.name,
                lost.why,
                match lost.recording {
                    true => "What was recorded up to then is on the timeline. ",
                    false => "",
                }
            );
            self.lost_tried = (now, 2.0);
            self.refit_inputs();
            // Nothing is coming in or going out: no meter stays where it was.
            self.meters = Default::default();
            self.sockets.rest();
            return;
        }
        let Some(lost) = self.session.lost() else {
            return;
        };
        let (tried, wait) = self.lost_tried;
        if now - tried < wait {
            return;
        }
        // Less and less often: looking for a soundcard takes the window a
        // moment each time.
        self.lost_tried = (now, (wait * 1.5).min(10.0));
        let (request, name) = (lost.request.clone(), lost.name.clone());
        let back = match self.fake.clone() {
            Some(desk) => self.open_fake(desk, request).is_ok(),
            // The same device and no other: its name, or it is not back.
            None => {
                applause_session::output_devices().contains(&name)
                    && self.session.open_device(request).is_ok()
            }
        };
        if back {
            let d = self.session.device().expect("just opened");
            self.status = format!("{name} is back: {}", crate::device::playing_through(d));
            self.refit_inputs();
        }
    }

    /// Open as many outputs as the song sends something to, if the device has them, and say
    /// so if it has not. Not while something is recorded, since it is a gap in the sound.
    fn tend_outputs(&mut self) {
        let pairs = self.session.document().tracks.iter().filter_map(|t| t.outputs);
        let Some(need) = pairs.max().map(|p| 2 * usize::from(p) + 2) else {
            return;
        };
        let Some(device) = self.session.device() else {
            return;
        };
        let tried = (device.output_name.clone(), need);
        let enough = device.output_channels >= need;
        if enough || self.wide_tried.as_ref() == Some(&tried) || self.session.transient().recording {
            return;
        }
        let mut request = self.session.device_request().clone();
        request.output_channels = Some(need);
        self.open_device(request);
        if let Some(d) = self.session.device().filter(|d| d.output_channels < need) {
            self.wide_tried = Some(tried);
            self.status = format!(
                "{} has {} outputs: what goes to the others is not heard",
                d.output_name, d.output_channels
            );
        }
    }

    /// Make the record plan fit the device that is open **now**.
    ///
    /// Called after every device change: the plan's entries are channel
    /// indices, and a narrower device would leave them pointing at channels the
    /// stream does not have, which the engine records as silence.
    pub fn refit_inputs(&mut self) {
        let width = self.session.device().map_or(0, |d| d.input_channels);
        let inputs = self.device.channels(width);
        self.session.set_inputs(inputs);
        // A track's *own* input is not refitted: it says where a microphone is
        // plugged in, and moving it silently would record the wrong socket. It
        // is reported instead ([`Self::beyond_the_device`]).
    }

    /// Whether anything on screen is fed by the engine or a background thread,
    /// and so whether another frame is owed.
    ///
    /// This is the whole of repaint-on-demand, and getting it wrong fails
    /// quietly: a readout that stops updating looks like one with nothing to
    /// say.
    pub fn wants_frames(&self) -> bool {
        // Besides the transport, the audio dialog's MIDI counter is fed by the
        // engine *while stopped*.
        self.session.transient().playing
            || (self.metering() && !self.freeze_meters && self.meters.moving())
            || (!self.freeze_meters && self.gauges.moving())
            || self.boards.moving()
            || self.device.open
            // The inputs' meters, in a menu or a window, while there is
            // anything coming in to move them; and the tuner's needle.
            || (self.looking && (self.sockets.moving() || self.session.glance_inputs() > 1e-4))
            || (self.sockets.open && self.sockets.tuning.is_some())
            // A device that went away is looked for until it is back.
            || self.session.lost().is_some()
            || self.session.measuring_delay()
            // The end of a take comes in after the song has stopped.
            || self.session.take_due()
            // A clip is stretched beside the song, and is heard when it is done.
            || self.session.stretching()
            || (self.visualising.open && self.visualiser.moving())
            || self.faces.moving()
            // A plugin scan finishes on a background thread, and nothing else
            // would wake the frame that shows it. Only while a surface that
            // lists plugins is open.
            || ((self.browsing.is_some()
                || self.manager.open
                || (self.sidebar.open && self.sidebar.tab == crate::sidebar::Tab::Plugins))
                && !self.session.catalogue().is_scanned())
            // A knob let go of is let go of some ticks later.
            || self.driver.learn.moving()
            // The loops going round, with the song or without it.
            || (self.looper.open && self.session.loop_clock().running)
            // With nobody else to see to it, what comes from outside.
            || (!self.watched && (self.hears() || self.heeds() || self.heeds_pads() || self.has_boxes()))
            // A hand is on a mixer with faders of its own, or was just now.
            || self.driver.surface.busy()
    }

    /// Whether an armed track has a meter that its input would move.
    fn hears(&self) -> bool {
        self.session.device().is_some() && self.session.document().tracks.iter().any(|t| t.arm)
    }

    /// Whether a control on the person's hardware is bound to something, or about
    /// to be. `cc_tick` reads them once a frame, so an idle app would ignore them.
    fn heeds(&self) -> bool {
        self.session.has_midi_input()
            && (self.driver.learn.armed.is_some()
                || !self.session.document().cc_bindings.is_empty())
    }

    /// Whether there is a mixer with motor faders to see to, plugged in or to be looked for.
    fn has_boxes(&self) -> bool {
        !self.driver.surface.boxes.is_empty()
    }

    /// Whether any strip's level is on screen, or on such a mixer: the mixer's, or the track
    /// headers' when there is room for them — see [`crate::header`].
    fn metering(&self) -> bool {
        let headers = matches!(self.layout, Layout::Arrange | Layout::Split)
            && crate::header::metered(self.view.row_h, self.settings.header_width);
        self.mixer || headers || self.driver.surface.boxes.any()
    }

    /// How fast the playhead is crossing the screen, in pixels a second.
    fn speed(&self) -> f64 {
        let transient = self.session.transient();
        if !transient.playing {
            return 0.0;
        }
        let bpm = self
            .session
            .document()
            .tempo
            .bpm_at_tick(transient.playhead);
        let own = self.layout == Layout::Piano || self.roll_detached;
        let beat = |view: &View| view.beat_at(transient.playhead);
        let zoom = match own {
            true => beat(&self.view).max(beat(&self.roll_view)),
            false => beat(&self.view),
        };
        zoom * f64::from(self.scale) * bpm / 60.0
    }

    /// An armed track whose chosen input the open device cannot supply.
    pub fn beyond_the_device(&self) -> Option<TrackId> {
        let width = self.session.device()?.input_channels as u32;
        beyond(width, self.session.document(), self.session.record_plan())
    }

    /// Which strips meter their **input** rather than their playback: armed
    /// audio tracks. An armed MIDI track's input is a keyboard, so it meters
    /// what its instrument plays.
    pub fn input_metered(&self) -> Vec<TrackId> {
        self.session
            .document()
            .tracks
            .iter()
            .filter(|t| t.arm && t.kind == TrackKind::Audio)
            .map(|t| t.id)
            .collect()
    }

    /// After a take: the tracks nothing was heard for, which is a microphone that is not
    /// plugged in, is switched off, or is in another socket. Better said after the first
    /// verse than found out after the last.
    fn say_what_was_silent(&mut self) {
        /// −60 dB: under what any room has in it.
        const NOTHING: f32 = 0.001;
        if self.clock - self.take_clipped.since < 1.0 {
            return;
        }
        let plan = self.session.record_plan();
        let silent = (self.take_clipped.loudest.iter()).filter(|(_, peak)| **peak < NOTHING);
        let silent: Vec<String> = silent
            .filter(|(t, _)| plan.printed_for(**t).is_none())
            .filter_map(|(t, _)| {
                let name = &self.session.document().track(*t)?.name;
                let from = crate::device::channel_label(plan.inputs_for(*t));
                Some(format!("input {from} for {name}"))
            })
            .collect();
        if !silent.is_empty() {
            self.take_clipped.warned = true;
            let silent = silent.join(", or on ");
            self.status = format!(
                "Nothing was heard on {silent}: is it plugged in and turned up? The box under \
                 the track's name has the other inputs"
            );
        }
    }

    /// **Whether an input clipped during the take**: `peaks` are this frame's
    /// loudest samples at the inputs of the armed audio tracks. A light on
    /// the transport bar stays on from the frame one is over full scale until
    /// it is clicked or the next pass begins — the meter that showed it has
    /// long since fallen back, and the take is spoiled whether anyone was
    /// looking or not.
    fn watch_take(&mut self, peaks: &[(TrackId, f32)]) {
        let transient = self.session.transient();
        let rolling = transient.playing && transient.recording;
        if rolling && !self.take_clipped.rolling {
            // A new pass: what the last one did is no longer the question.
            self.take_clipped.tracks.clear();
            self.take_clipped.loudest.clear();
            self.take_clipped.since = self.clock;
            self.take_clipped.warned = false;
        }
        let ended = self.take_clipped.rolling && !rolling;
        self.take_clipped.rolling = rolling;
        if ended {
            self.say_what_was_silent();
        }
        if !rolling {
            return;
        }
        let plan = self.session.record_plan();
        for (track, peak) in peaks {
            let loudest = self.take_clipped.loudest.entry(*track).or_default();
            *loudest = loudest.max(*peak);
            // A print is made in here, in floating point: over full scale it
            // is loud and not clipped.
            if *peak >= 1.0
                && plan.printed_for(*track).is_none()
                && !self.take_clipped.tracks.contains(track)
            {
                self.take_clipped.tracks.push(*track);
                self.take_clipped.warned = true;
                let name = (self.session.document().track(*track))
                    .map_or_else(|| "a track".to_string(), |t| t.name.clone());
                self.status = format!(
                    "The input of {name} clipped during this take: turn it down at the interface"
                );
            }
        }
    }

    /// What a pass has come to, once it is on the timeline. With the song
    /// stopped its clips are what is selected, so that what is done next, such
    /// as Quantize, is done to them.
    fn tell_of_a_take(&mut self, events: &[applause_model::Event]) {
        let over = recorded_over(events, self.session.prefs().passes);
        let mut tracks = self.session.take_recorded();
        tracks.sort();
        tracks.dedup();
        if tracks.is_empty() || self.session.transient().playing {
            self.status = over.unwrap_or_else(|| std::mem::take(&mut self.status));
            return;
        }
        let new: Vec<(TrackId, ClipId)> = (events.iter())
            .filter_map(|e| match e {
                applause_model::Event::Clip(
                    ClipEvent::MidiAdded { track, clip, .. }
                    | ClipEvent::AudioAdded { track, clip, .. },
                ) => Some((*track, *clip)),
                _ => None,
            })
            .filter(|(track, _)| tracks.contains(track))
            .collect();
        for (i, (track, clip)) in new.iter().enumerate() {
            match i {
                0 => self.driver.edit.selection.select_clip(*track, *clip),
                _ => self.driver.edit.selection.add_clip(*track, *clip),
            }
        }
        if let Some(said) = over {
            self.status = said;
            return;
        }
        // Silence and clipping are the more important to know of.
        if self.take_clipped.warned {
            return;
        }
        let doc = self.session.document();
        let Some(track) = tracks.first().and_then(|t| doc.track(*t)) else {
            return;
        };
        let notes = || {
            let of = |id| track.clips.iter().find(|c| c.id == id).map(|c| c.notes.len());
            let all: Vec<usize> = new.iter().filter_map(|(_, c)| of(*c)).collect();
            (!all.is_empty()).then(|| applause_edit::many(all.iter().sum::<usize>(), "note"))
        };
        self.status = match (tracks.len(), notes()) {
            (1, Some(notes)) => format!("Recorded {notes} on {}", track.name),
            (1, None) => format!("Recorded on {}", track.name),
            (n, _) => format!("Recorded on {n} tracks"),
        };
        if !self.session.transient().recording {
            self.status += ": press Play to listen";
        }
    }

    /// What the transport bar's clip light says, if it is lit.
    fn take_clip(&self) -> Option<String> {
        let doc = self.session.document();
        let names: Vec<&str> = (self.take_clipped.tracks.iter())
            .filter_map(|t| doc.track(*t).map(|t| t.name.as_str()))
            .collect();
        (!self.take_clipped.tracks.is_empty()).then(|| {
            format!(
                "An input went over full scale while recording, on {}. The take has it in it: \
                 turn the input down at the interface and record again. Click to put the light out.",
                match names.is_empty() {
                    true => "a track that has gone".to_string(),
                    false => names.join(", "),
                }
            )
        })
    }

    /// What the status line says while a control is waiting to be taught.
    ///
    /// It names the control, so the user need not remember which fader they
    /// right-clicked, and it says so when no MIDI port is open and nothing can
    /// ever arrive.
    pub fn learn_prompt(&self) -> Option<String> {
        if let Some(does) = &self.looper.teaching {
            let what = crate::looper::called(does, self.session.document(), &self.driver.registry);
            return Some(match self.session.has_midi_input() {
                true => format!("Press a key, a pad or a foot switch for {what} — Esc to cancel"),
                false => format!(
                    "Waiting for something to be pressed for {what}, but no MIDI input is open — \
                     see Audio Device…"
                ),
            });
        }
        let arm = self.driver.learn.armed?;
        let what = applause_edit::learn::describe_arm(self.session.document(), &arm);
        Some(match self.session.has_midi_input() {
            true => format!("Move a controller to bind it to {what} — Esc to cancel"),
            false => format!(
                "Waiting for a controller to bind to {what}, but no MIDI input is open — \
                 see Audio Device…"
            ),
        })
    }

    /// Says so while a count-in holds the transport: play was pressed, the
    /// playhead is not moving, and that is the click's doing rather than a
    /// broken button.
    pub fn counting_in(&self) -> Option<&'static str> {
        let t = self.session.transient();
        (t.playing
            && t.recording
            && self.session.prefs().count_in_bars > 0
            && !self.session.engine_playing())
        .then_some("counting in…")
    }

    /// Why the next pass will record nothing, if it will.
    ///
    /// Derived every frame rather than reported when record is pressed,
    /// because it is a *condition*: it appears and clears as devices open,
    /// tracks are armed and inputs are chosen. A record button that arms
    /// cleanly and then captures silence is indistinguishable from a broken
    /// program, and each of these states has a different fix.
    ///
    /// An armed MIDI track wants a port and does not care about a soundcard;
    /// an armed audio track is the other way round. So this asks what is armed
    /// before it asks what is open.
    pub fn capture_warning(&self) -> Option<&'static str> {
        if self.session.lost().is_some() {
            return Some(
                "the audio device stopped — looking for it; Audio Device… to choose another",
            );
        }
        // The engine goes on with the last project it could play, so nothing
        // done since is heard, and nothing armed since is recorded.
        if self.session.last_error().is_some() {
            return Some(
                "the engine cannot play the project as it is now, and is still on what it was \
                 before — undo the last edit, or save and open it again",
            );
        }
        let armed: Vec<_> = self
            .session
            .document()
            .tracks
            .iter()
            .filter(|t| t.arm)
            .collect();
        let midi = armed.iter().any(|t| t.kind == TrackKind::Midi);
        let audio = armed.iter().any(|t| t.kind == TrackKind::Audio);
        // The computer's own keys play as a port does.
        let keys = self.playing.on;

        if self.session.transient().recording {
            if armed.is_empty() {
                return Some("record is armed, but no track is — arm one with its R button");
            }
            let past = self.session.transient();
            if (self.session.document().punch).is_some_and(|(_, out)| past.playhead >= out)
                && !past.playing
            {
                return Some("recording ends at the punch-out, and the playhead is past it");
            }
            if midi && !keys && self.session.midi_port().is_none() {
                return Some(
                    "no MIDI input is open for the armed track — see Audio Device…, or turn on Keys",
                );
            }
            if audio && self.session.device().is_none() {
                return Some("record is armed, but there is no audio device — see Audio Device…");
            }
            // Its own, or the one for those that have not chosen; or another
            // track's output, which is an input too.
            let plan = self.session.record_plan();
            if armed.iter().any(|t| t.kind == TrackKind::Audio && plan.inputs_for(t.id).is_empty()) {
                return Some("record is armed, but no input is open — see Audio Device…");
            }
            // A track pointed at a channel the stream does not have records
            // silence.
            if audio && self.beyond_the_device().is_some() {
                return Some(
                    "an armed track records from a channel this device does not have — \
                     see Audio Device…",
                );
            }
            return None;
        }

        // Not recording. Arming a MIDI track is also how you play it live, so
        // an armed MIDI track with no port open is worth a warning before
        // anyone tries. Not one that record armed for itself: that was for the
        // take, which is over.
        let own = self.driver.edit.arming;
        let midi = armed.iter().any(|t| t.kind == TrackKind::Midi && Some(t.id) != own);
        if midi && !keys && self.session.midi_port().is_none() {
            return Some("no MIDI input is open for the armed track — see Audio Device…, or turn on Keys");
        }
        None
    }

    /// Apply what the plugin manager asked for. Public so a test can drive it
    /// without finding a button by its label.
    ///
    /// The rescan goes back out as an intent, so the button, the palette and
    /// the menu all run the same registered `plugin.rescan`.
    pub fn apply_manager(&mut self, asked: Vec<crate::manager::Asked>, intents: &mut Vec<Intent>) {
        for one in asked {
            match one {
                crate::manager::Asked::Hide(plugin, hide) => {
                    if self.session.set_plugin_ignored(&plugin, hide) {
                        self.status = match hide {
                            true => "Plugin hidden from the pickers".into(),
                            false => "Plugin shown again".into(),
                        };
                    }
                }
                crate::manager::Asked::ShowAll => {
                    let n = self.session.show_all_plugins();
                    self.status = format!("{n} hidden plugin(s) shown again");
                }
                crate::manager::Asked::Rescan => intents.push(Intent::act("plugin.rescan")),
            }
        }
    }

    /// Apply what the device dialog asked for. Public so a test can drive it
    /// without clicking a combo box.
    pub fn apply_device(&mut self, asked: crate::device::Asked) {
        if let Some(request) = asked.open {
            self.open_device(request);
        }
        if asked.close {
            self.session.close_device();
            self.status = "Audio stopped".into();
        }
        if let Some(inputs) = asked.inputs {
            self.session.set_inputs(inputs);
        }
        for (track, channels) in asked.track_inputs {
            self.set_track_input(track, channels);
        }
        for (track, hear) in asked.track_monitor {
            self.set_track_monitor(track, hear);
        }
        if asked.all_inputs {
            self.sockets.open = true;
        }
        if let Some(secs) = asked.remember {
            self.settings.remember_secs = secs;
            self.session.set_memory_seconds(secs);
            self.save_settings();
        }
        if let Some(cores) = asked.cores {
            self.settings.cores = cores;
            self.session.use_cores(cores);
            self.save_settings();
        }
        if let Some(on) = asked.monitor {
            self.monitor_inputs(on);
        }
        for ask in asked.delay {
            self.set_delay(ask);
        }
        // A ticked input is opened now and remembered for every launch; an
        // unticked one is closed and forgotten.
        for (port, on) in asked.midi {
            let mut remembered = self.settings.midi_inputs.clone();
            remembered.retain(|p| !crate::device::same_port(p, &port));
            if on {
                remembered.push(port.clone());
                self.status = match self.session.open_midi_port(&port) {
                    Ok(name) => format!("MIDI in: {name} — opened at every launch from now on"),
                    Err(e) => format!("MIDI in {port} unavailable now, opened when it is: {e}"),
                };
            } else {
                let open = self.session.midi_ports_open();
                for p in open.iter().filter(|p| crate::device::same_port(p, &port)) {
                    self.session.close_midi_port_named(p);
                }
                self.status = format!("MIDI in: {port} closed, and no longer opened at launch");
            }
            self.remember_midi(remembered);
        }
        for (port, on) in asked.mpe {
            self.settings.midi_mpe.retain(|p| !crate::device::same_port(p, &port));
            if on {
                self.settings.midi_mpe.push(port.clone());
            }
            self.status = match on {
                true => format!("Every note of {port} has its own bend, slide and pressure"),
                false => format!("{port} is read as an ordinary keyboard, unless it says otherwise"),
            };
            self.tell_mpe();
            self.save_settings();
        }
        for (port, on) in asked.mixers {
            let same = |p: &String| crate::device::same_port(p, &port);
            self.settings.mixers.retain(|p| !same(p));
            self.status = match on {
                true => format!("The mixer on {port} goes with the song"),
                false => format!("The mixer on {port} is left alone"),
            };
            if on {
                let open = self.session.midi_ports_open();
                open.iter().filter(|p| same(p)).for_each(|p| self.session.close_midi_port_named(p));
                self.settings.midi_inputs.retain(|p| !same(p));
                self.settings.mixers.push(port);
            }
            self.driver.surface.boxes.set(&self.settings.mixers);
            self.save_settings();
        }
        for (port, on) in asked.clocks {
            self.settings.midi_clocks.retain(|p| !crate::device::same_port(p, &port));
            self.status = match on {
                true => format!("MIDI clock to {port}"),
                false => format!("MIDI clock to {port} is off"),
            };
            if on {
                self.settings.midi_clocks.push(port);
            }
            self.session.set_midi_clocks(self.settings.midi_clocks.clone());
            self.save_settings();
        }
    }

    // -- the one dispatcher ------------------------------------------------

    /// Apply everything the surfaces said this frame, in order: a click that
    /// changes the selection and then runs an action on it arrives as two
    /// intents, and the action must see the new selection.
    pub fn dispatch(&mut self, intents: Vec<Intent>) {
        // The export has the engine. What its window lets through is only what
        // was said in the frame it began in.
        if self.session.exporting().is_some() {
            return;
        }
        for intent in intents {
            let done = match intent {
                // This frontend's own verbs never reach the session: they
                // change this window, not the project.
                Intent::Action(id, _) if verbs::is_frontend_verb(&id) => {
                    self.perform_own(&id);
                    self.keep_focus();
                    continue;
                }
                // With several projects open, New and Open may be about a tab
                // rather than about the project in front.
                Intent::Action(id, value) if self.tabbed(&id, &value) => continue,
                Intent::Action(id, None) if id == "edit.select-all" && self.select_the_score() => continue,
                Intent::Action(id, Some(Value::Text(path))) if id == verbs::SAVE_POINT => {
                    self.save_point(std::path::Path::new(&path));
                    continue;
                }
                Intent::Action(id, Some(Value::Text(path)))
                    if id == verbs::SCORE_PDF || id == verbs::PARTS_PDF =>
                {
                    self.print_score(std::path::Path::new(&path), id == verbs::PARTS_PDF);
                    continue;
                }
                Intent::Action(id, Some(Value::Text(path))) if id == verbs::CHORDS_PDF => {
                    self.print_chords(std::path::Path::new(&path));
                    continue;
                }
                // The sound is taken when it is asked for, not when the file
                // has been named.
                Intent::Action(id, None) if id == verbs::SAVE_POINT && !self.hold_sample() => {
                    continue;
                }
                // A verb that takes a value, invoked without one, opens its
                // prompt — whether it came from a key, a menu item or a
                // context menu.
                // What to automate is searched for, not typed from memory;
                // the typed name is still there for a script and the palette.
                Intent::Action(id, Some(v)) if id == "audio.tune" => {
                    self.tune(v.number().unwrap_or(0.0).max(0.0) as u32);
                    continue;
                }
                Intent::Action(id, Some(v)) if id == piano::tracks::GO => {
                    self.roll_to(TrackId(v.number().unwrap_or(0.0) as u64));
                    continue;
                }
                Intent::Action(id, Some(v)) if id == "roll.behind" => {
                    let which = v.number().unwrap_or(0.0);
                    self.behind.pick(self.session.document(), which);
                    continue;
                }
                Intent::Action(id, None) if id == "automation.add-lane" => {
                    self.pick_automation();
                    continue;
                }
                Intent::Action(id, None) if self.asks(&id) => {
                    self.prompt(&id);
                    continue;
                }
                // Save on a project that has never been saved is Save As. The
                // edit layer has no dialogs and would only refuse it.
                Intent::Action(id, None) if id == "project.save" && self.unsaved() => {
                    self.prompt("project.save-as");
                    continue;
                }
                // Nothing replaces a document with unsaved work in it without
                // asking. After the prompt, so the question comes once the new
                // file has been chosen.
                Intent::Action(id, value) if self.would_discard(&id) => {
                    self.session.finish_recording();
                    let then = Pending::Act(id, value);
                    if !self.hold(then.clone(), false) {
                        self.guard = Some(then);
                    }
                    continue;
                }
                Intent::Action(id, value) => match {
                    // What the status line said was about an edit that is
                    // about to be taken back: it says so instead of standing.
                    let depth = self.session.history().depth();
                    let played = self.session.transient().playing;
                    let ran = self.run(&id, value);
                    let now = self.session.history().depth();
                    match (id.as_str(), depth != now) {
                        ("edit.undo", true) => self.status = "Undone".into(),
                        ("edit.undo", false) => self.status = "Nothing to undo".into(),
                        ("edit.redo", true) => self.status = "Redone".into(),
                        ("edit.redo", false) => self.status = "Nothing to redo".into(),
                        // What stands there was said about something else.
                        (_, true) => self.status.clear(),
                        _ => {}
                    }
                    // The button shows that it plays, and nothing moves.
                    if self.session.device().is_none() && !played && self.session.transient().playing {
                        self.status = "No audio device is open, so the song stands still: choose one \
                                       with \u{201c}no audio\u{201d}, top right"
                            .into();
                    }
                    ran
                } {
                    Some(done) => {
                        self.copied(&id);
                        // A new MIDI track gets this machine's default
                        // instrument — however it was made: added, or read in
                        // from a MIDI file. Here rather than in the actions,
                        // because the edit layer cannot see a machine
                        // preference.
                        //
                        // Not when a project was opened: its tracks arrive as
                        // events too, and one saved without an instrument is
                        // meant to have none — filling it in changed the song
                        // just by opening it, and left it unsaved.
                        // The same goes for a template, and for tracks that were
                        // saved.
                        let brought = [
                            "project.open",
                            "project.new-from-template",
                            "track.add-saved",
                        ];
                        if !brought.contains(&id.as_str()) {
                            self.fit_default_instrument(&done.events);
                        }
                        done
                    }
                    None => {
                        self.status = format!("`{id}` is not an action this build has");
                        continue;
                    }
                },
                Intent::Command(cmds) | Intent::Amend(cmds) if cmds.is_empty() => continue,
                // Done as it was told to.
                Intent::Command(cmds) if self.status == applause_edit::actions::transport::NONE_ARMED => {
                    self.status.clear();
                    self.driver.apply(&mut self.session, Outcome::commands(cmds))
                }
                Intent::Command(cmds) => self
                    .driver
                    .apply(&mut self.session, Outcome::commands(cmds)),
                Intent::Amend(cmds) => self.driver.drag(&mut self.session, Outcome::commands(cmds)),
                Intent::Cursor(edits) => self.driver.apply(
                    &mut self.session,
                    Outcome {
                        edits,
                        ..Outcome::nothing()
                    },
                ),
                Intent::Input { track, channels } => {
                    self.set_track_input(track, channels);
                    continue;
                }
                Intent::Monitor { track, hear } => {
                    self.set_track_monitor(track, hear);
                    continue;
                }
                Intent::Drop { what, onto } => {
                    self.drop_in(what, onto);
                    continue;
                }
                Intent::Unpack(bank) => {
                    self.choose_where_to_unpack(bank);
                    continue;
                }
                Intent::LoadSound(processor, None) => {
                    let any = Picking::open("Load", &applause_session::samples::ENDINGS);
                    self.browse("Load a Recording", any, None);
                    self.files.iter_mut().for_each(|f| f.sound = Some(processor));
                    continue;
                }
                Intent::LoadSound(processor, Some(path)) => {
                    let load = Request::LoadSound { processor, path };
                    self.driver.apply(&mut self.session, Outcome::request(load))
                }
                Intent::InPlace(path, preview) => {
                    self.try_in_place(&path, *preview);
                    continue;
                }
                Intent::Preview(preview) => {
                    self.hear(preview);
                    continue;
                }
                Intent::Loop(ask) => {
                    self.perform_loop(ask);
                    continue;
                }
                Intent::Looper(ask) => {
                    self.ask_looper(ask);
                    continue;
                }
                Intent::Fill(track, slot) => {
                    self.browsing = Some(self.browse_for(track, slot));
                    continue;
                }
                Intent::FillPart(track, within) => {
                    self.browsing = Some(self.browse_for_part(track, Some(within)));
                    continue;
                }
                Intent::FillAt(track, within, nth) => {
                    let mut browsing = self.browse_for_part(track, within);
                    browsing.nth = Some(nth);
                    self.browsing = Some(browsing);
                    continue;
                }
                Intent::FillNotes(track) => {
                    self.browse_for_notes(track);
                    continue;
                }
                Intent::Automate(track, target) => {
                    self.automate(track, target);
                    continue;
                }
                Intent::Move(track, target, by) => {
                    self.move_with(track, target, by);
                    continue;
                }
                Intent::Follow(track, target) => {
                    self.follow_sound(Some((track, target)));
                    continue;
                }
                Intent::Ask(request) => self
                    .driver
                    .apply(&mut self.session, Outcome::request(request)),
                Intent::AskWithFile {
                    request,
                    title,
                    picking,
                } => {
                    self.browse(title, picking, None);
                    if let Some(files) = &mut self.files {
                        files.ask = Some(request);
                    }
                    continue;
                }
                Intent::Learn(arm) => self
                    .driver
                    .apply(&mut self.session, Outcome::request(Request::LearnCc(arm))),
                Intent::RollFit(fit) => {
                    self.settings.roll_fit = fit;
                    self.save_settings();
                    continue;
                }
                Intent::Prefs(cmd) => self
                    .driver
                    .apply(&mut self.session, Outcome::request(Request::Prefs(cmd))),
                Intent::Live(cmd) => self
                    .driver
                    .apply(&mut self.session, Outcome::request(live(cmd))),
                Intent::Forget(file) => {
                    // Only what is kept there: nothing else is this program's
                    // to throw away.
                    let ours = self.kept_in("track.add-saved");
                    if ours.is_none() || ours.as_deref() != file.parent() {
                        continue;
                    }
                    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    self.status = match std::fs::remove_file(&file) {
                        Ok(()) => format!("Deleted {name}"),
                        Err(e) => format!("could not delete {name}: {e}"),
                    };
                    continue;
                }
                Intent::Preset(preset) => match self.preset(preset) {
                    Some(done) => done,
                    None => continue,
                },
                // Not applied here: an audition is a level, not an event.
                // `frame` decides it once for the whole frame with `sounding`,
                // because *no* audition (the release) matters as much as one,
                // and a loop over the batch cannot see an absence.
                Intent::Audition(_) | Intent::AuditionWith(_) | Intent::AuditionOwn(..) => continue,
            };
            self.absorb(done);
        }
    }

    /// Keep, put back or throw away a preset. Loading one is an edit, and goes
    /// through the driver like any other; the rest only touches the library.
    fn preset(&mut self, preset: crate::intent::Preset) -> Option<Done> {
        use crate::intent::Preset as P;
        let processor = match &preset {
            P::Load(p, _) | P::Save(p) | P::Rename(p, _) | P::Delete(p, _) => *p,
        };
        let plugin = self.session.document().processor(processor)?.plugin.clone();
        if let P::Load(_, name) = &preset {
            // The ones that come with a built-in are there whether or not this
            // machine keeps any, unless it keeps one of that name.
            let kept = match &self.presets {
                Some(library) => library
                    .load(&plugin, name)
                    .map_err(|e| format!("could not read preset {name}: {e}")),
                None => Err("presets are not available here".into()),
            };
            let instance = self.session.document().processor(processor)?;
            let patch = kept.or_else(|why| {
                let patch = crate::faces::presets::patch(&plugin, name).ok_or(why)?;
                Ok::<_, String>(crate::faces::presets::over(instance, patch))
            });
            return match patch {
                Ok(patch) => self.put_preset(processor, name, patch),
                Err(why) => {
                    self.status = why;
                    None
                }
            };
        }
        let Some(library) = self.presets.clone() else {
            self.status = "presets are not available here".into();
            return None;
        };
        match preset {
            P::Save(_) => {
                let names = library.names(&plugin);
                // One of the person's own that was changed is most likely to be kept
                // under its name; of one that came with the plugin they make another.
                let was = self.faces.called(processor).map(String::from);
                let name = match was {
                    Some(name) if names.contains(&name) => name,
                    was => {
                        let (stem, from) = match &was {
                            Some(name) => (name.as_str(), 2),
                            None => ("Preset", 1),
                        };
                        let mut each = (from..).map(|n| format!("{stem} {n}"));
                        each.find(|n| !names.contains(n)).unwrap_or_default()
                    }
                };
                self.naming_preset = Some((Naming::Preset(processor), name));
                None
            }
            P::Rename(_, name) => {
                self.naming_preset = Some((Naming::Again(processor, name.clone()), name));
                None
            }
            P::Delete(_, name) => {
                self.status = match library.delete(&plugin, &name) {
                    Ok(()) => format!("Deleted preset {name}"),
                    Err(e) => format!("could not delete preset {name}: {e}"),
                };
                None
            }
            P::Load(..) => unreachable!("done above"),
        }
    }

    /// Put `patch` on a processor: an undoable edit.
    fn put_preset(
        &mut self,
        processor: ProcessorId,
        name: &str,
        patch: applause_model::plugin::Patch,
    ) -> Option<Done> {
        // The live state into the document first, so that undoing the
        // load puts back what was playing — see `Session::load_patch`.
        let (track, slot) = self.session.capture_state(processor)?;
        self.faces.is_called(processor, name);
        let mut cmds = vec![PluginCommand::SetPatch { track, slot, patch }.into()];
        if slot == PluginSlot::Instrument {
            cmds.extend(crate::naming::after(self.session.document(), track, name));
        }
        let mut done = self.driver.apply(&mut self.session, Outcome::commands(cmds));
        done.status
            .get_or_insert_with(|| format!("Loaded preset {name}"));
        Some(done)
    }

    /// The window that names a preset or a chain of effects before it is kept. Enter keeps it and
    /// Escape forgets it, as in a rename.
    fn name_preset(&mut self, ui: &mut Ui) {
        let Some((of, mut name)) = self.naming_preset.take() else {
            return;
        };
        let (mut keep, mut forget) = (false, false);
        let plugin = match &of {
            Naming::Preset(p) | Naming::Again(p, _) => self.session.document().processor(*p).map(|p| p.plugin.clone()),
            Naming::Chain(_) => None,
        };
        let names = match (&self.presets, &plugin) {
            (Some(library), Some(plugin)) => library.names(plugin),
            (Some(library), None) => crate::chains::Library::beside(library.root()).names(),
            _ => Vec::new(),
        };
        let (title, what) = match &of {
            Naming::Preset(_) => ("Save Preset", "preset"),
            Naming::Again(..) => ("Rename Preset", "preset"),
            Naming::Chain(_) => ("Keep Chain", "chain"),
        };
        let screen = ui.ctx().viewport_rect();
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                let out = egui::TextEdit::singleline(&mut name).show(ui);
                let field = out.response;
                // Opened with the suggestion selected, so typing replaces it.
                if !field.has_focus() && !field.lost_focus() {
                    field.request_focus();
                    let all = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(name.chars().count()),
                    );
                    let mut state = out.state;
                    state.cursor.set_char_range(Some(all));
                    state.store(ui.ctx(), field.id);
                }
                let (enter, escape) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Enter),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                // Writing over one takes the button that says so.
                let itself = matches!(&of, Naming::Again(_, old) if old == name.trim());
                let there = !itself && names.iter().any(|n| n == name.trim());
                if there {
                    ui.label(format!("There is a {what} called {} already", name.trim()));
                }
                ui.horizontal(|ui| {
                    let save = ui.button(if there { "Overwrite" } else { "Save" });
                    keep = save.clicked() || enter && !there;
                    forget = ui.button("Cancel").clicked() || escape;
                });
            });
        if forget {
            return;
        }
        if !keep {
            self.naming_preset = Some((of, name));
            return;
        }
        let Some(library) = self.presets.clone() else {
            return;
        };
        let processor = match of {
            Naming::Preset(processor) => processor,
            Naming::Again(processor, old) => {
                let Some(plugin) = plugin else { return };
                self.status = match library.rename(&plugin, &old, &name) {
                    Ok(stored) => {
                        if self.faces.called(processor) == Some(&old) {
                            self.faces.is_called(processor, &stored);
                        }
                        format!("The preset {old} is called {stored} now")
                    }
                    Err(e) => format!("could not rename the preset {old}: {e}"),
                };
                return;
            }
            Naming::Chain(track) => {
                let chain = self.chain_of(track);
                let library = crate::chains::Library::beside(library.root());
                self.status = match library.save(&name, &chain) {
                    Ok(stored) => format!("Kept the chain {stored}: it is under Chains where an effect is chosen"),
                    Err(e) => format!("could not keep the chain: {e}"),
                };
                return;
            }
        };
        let Some(plugin) = plugin else {
            return;
        };
        let Some(patch) = self.session.patch(processor) else {
            return;
        };
        self.status = match library.save(&plugin, &name, &patch) {
            Ok(stored) => {
                self.faces.is_called(processor, &stored);
                format!("Saved preset {stored}")
            }
            Err(e) => format!("could not save preset: {e}"),
        };
    }

    /// The effects on a track as they sound now.
    fn chain_of(&mut self, track: TrackId) -> Vec<applause_model::plugin::PluginInstance> {
        let there = self.session.document().track(track);
        let mut chain = there.map(|t| t.fx.clone()).unwrap_or_default();
        for p in &mut chain {
            if let Some(patch) = self.session.patch(p.id) {
                (p.params, p.state, p.sounds) = (patch.params, patch.state, patch.sounds);
            }
        }
        chain
    }

    /// Ask what the effects on a track are to be called as a chain.
    fn keep_chain(&mut self, track: TrackId) {
        let there = self.session.document().track(track);
        let Some(t) = there.filter(|t| !t.fx.is_empty()) else {
            self.status = "there are no effects on that track to keep".into();
            return;
        };
        let name = t.name.clone();
        match self.presets {
            Some(_) => self.naming_preset = Some((Naming::Chain(track), name)),
            None => self.status = "chains cannot be kept here".into(),
        }
    }

    /// The first selected track, or the strip that is selected in the mixer.
    fn picked_strip(&self) -> Option<TrackId> {
        let sel = &self.driver.edit.selection;
        sel.tracks().sorted().next().or(sel.strip())
    }

    /// The picker at its chains, for the end of the selected track.
    fn browse_for_chain(&mut self) {
        self.browse_for_insert();
        if let Some(browsing) = self.browsing.as_mut() {
            browsing.chains = true;
        }
    }

    fn run(&mut self, id: &str, value: Option<Value>) -> Option<Done> {
        let done = self.driver.run(&mut self.session, id, value);
        // It may have written a file the sidebar is looking at.
        if id.starts_with("project.")
            || id.starts_with("file.")
            || id == applause_edit::actions::snippet::SAVE
        {
            self.sidebar.refresh();
        }
        // All of the record, most of which would be out of sight.
        if id == "section.songs-in-a-row" && done.as_ref().is_some_and(|d| !d.events.is_empty()) {
            self.perform_own("view.zoom-fit");
        }
        if id.starts_with("master.fade-") {
            self.show_fade(id == "master.fade-out");
        }
        done
    }

    /// Bring the fade at the end of the song, or at its beginning, into view.
    fn show_fade(&mut self, out: bool) {
        use applause_model::automation::AutomationTarget::TrackGain;
        let strip = &self.session.document().master.strip;
        let Some(lane) = strip.lanes.iter().find(|l| l.target == TrackGain) else {
            return;
        };
        let points = lane.curve.points();
        let end = if out { points.last() } else { points.first() };
        self.lanes.sought = Some(lane.id);
        if let Some(at) = end.map(|p| p.at) {
            self.view.reveal(at, self.canvas_w);
        }
        self.open.insert(TrackId::MASTER);
    }

    /// What should be sounding under the pointer, given everything the surfaces
    /// said this frame. The last one wins: a surface drawn later is on top.
    fn sounding(intents: &[Intent]) -> Option<Audition> {
        intents.iter().rev().find_map(|i| match i {
            Intent::Audition(note) => Some(*note),
            _ => None,
        })
    }

    /// Whether this verb takes a parameter it has to be given.
    fn asks(&self, id: &str) -> bool {
        self.driver
            .registry
            .get(id)
            .is_some_and(|a| a.param.is_some())
    }

    /// Whether running this now would throw away unsaved work: the action
    /// replaces the document, the document has unsaved changes, and the user
    /// has not already agreed to it.
    fn would_discard(&mut self, id: &str) -> bool {
        if self.confirmed || !self.driver.registry.get(id).is_some_and(|a| a.discards) {
            return false;
        }
        self.session.notice_editors();
        self.session.has_unsaved_work() || self.session.saving_to().is_some()
    }

    /// Whether the window has been let go — see `hold_the_door`.
    pub fn leaving(&self) -> bool {
        self.leaving
    }

    /// Whether this project has no file of its own to be saved over: it has
    /// never been written anywhere, or came from one that has to stay as it is.
    fn unsaved(&self) -> bool {
        !self.session.saves_in_place() && self.session.saving_to().is_none()
    }

    /// What the window is called: the project, a dot if it has unsaved changes,
    /// and the program.
    pub fn window_title(&self) -> String {
        match (self.project_name(), self.session.is_dirty()) {
            (name, true) => format!("{name} • — Applause"),
            (name, false) => format!("{name} — Applause"),
        }
    }

    /// What the project is called, for a title bar and for a question about it.
    pub fn project_name(&self) -> String {
        projects::name_of(&self.session, self.untitled)
    }

    /// Put the palette into its prompt state for `id` — the one prompt
    /// implementation, reached from a key, a menu item or a context menu
    /// alike. A verb that wants a *path* goes into the same state, and
    /// [`command_bar`](crate::command_bar) turns it into a file browser (see
    /// [`crate::files`]).
    fn prompt(&mut self, id: &str) {
        let mut palette = std::mem::take(&mut self.palette);
        self.with_ctx(|reg, _, c| palette.invoke(reg, c, id));
        self.palette = palette;
    }

    /// The shape of path a verb wants, if it wants one.
    fn picking_for(&self, id: &str) -> Option<Picking> {
        self.driver.registry.get(id).and_then(|a| a.picking())
    }

    /// Open the file browser for `id`, optionally carrying something to do once
    /// it has succeeded.
    ///
    /// It starts in the default folder for what is being chosen (see
    /// [`crate::settings::Folder`]), if one is set — except a Save As of a
    /// project that is already saved somewhere, which starts beside it: that
    /// is a copy of *this* project, and belongs with it.
    pub fn browse(&mut self, id: &str, picking: Picking, then: Option<Pending>) {
        use crate::settings::Folder;
        let title = self.driver.registry.get(id).map_or(id, |a| a.title);
        let near = self.session.path().map(std::path::Path::to_path_buf);
        let snippet = id == applause_edit::actions::snippet::SAVE;
        let name = match snippet {
            true => self.snippet_name(),
            false => self.project_name(),
        };
        let mut files = Files::new(id, title, picking, near.as_deref(), &name);
        files.then = then;
        if snippet {
            // Made the first time something is kept in it.
            let (dir, _) = self.shelf_home(applause_session::library::Shelf::Midi);
            let _ = std::fs::create_dir_all(&dir);
            files.start_in(&dir);
            files.places = self.places();
            self.files = Some(files);
            return;
        }
        if let Some(dir) = self.kept_in(id) {
            // Likewise.
            let _ = std::fs::create_dir_all(&dir);
            files.start_in(&dir);
            if id == "track.save-selected" {
                let lead = self.driver.edit.selection.tracks().lead();
                let track = lead.and_then(|id| self.session.document().track(id));
                files.propose(track.map_or("Track", |t| &t.name));
            }
            files.places = self.places();
            files.places.push(("Kept Here".into(), dir));
            self.files = Some(files);
            return;
        }
        let kind = Folder::for_picking(&picking);
        let copy_of_this = kind == Folder::Projects && picking.saving && near.is_some();
        if let (Some(dir), false) = (self.settings.folders.get(kind), copy_of_this) {
            files.start_in(dir);
        }
        files.places = self.places();
        self.files = Some(files);
    }

    /// The folder of this machine's own that what the action `id` writes or
    /// reads is kept in: tracks for other songs, and templates. Beside the
    /// presets, and like them not there where nobody said where those are.
    fn kept_in(&self, id: &str) -> Option<PathBuf> {
        let folder = match id {
            "track.save-selected" | "track.add-saved" => "tracks",
            "project.save-as-template" | "project.new-from-template" => "templates",
            _ => return None,
        };
        Some(self.presets.as_ref()?.root().parent()?.join(folder))
    }

    /// What to call a snippet of what is selected: after the clip, if the clip
    /// has a name, else its track.
    fn snippet_name(&self) -> String {
        let doc = self.session.document();
        let sel = &self.driver.edit.selection;
        let clip = applause_edit::ops::clips::of(doc, sel).into_iter().next();
        let named = clip.as_ref().and_then(|c| c.name.clone());
        let track = clip.and_then(|c| Some(doc.track(c.track)?.name.clone()));
        named
            .filter(|n| !n.trim().is_empty())
            .or(track)
            .unwrap_or_else(|| "Snippet".into())
    }

    /// The default folders that are set, for a browser's quick-jump row.
    fn places(&self) -> Vec<(String, PathBuf)> {
        crate::settings::Folder::ALL
            .iter()
            .filter_map(|&f| {
                let dir = self.settings.folders.get(f)?;
                Some((f.name().to_string(), dir.to_path_buf()))
            })
            .collect()
    }

    /// The sidebar's buttons: every default folder that is set, then the open
    /// project's own folder, then home — a way back from wherever the
    /// browsing went.
    fn sidebar_places(&self) -> Vec<(String, PathBuf)> {
        let mut out = self.places();
        if let Some(dir) = self.session.path().and_then(Path::parent) {
            out.push(("This project".into(), dir.to_path_buf()));
        }
        let home = crate::files::start_dir(None);
        if !out.iter().any(|(_, p)| *p == home) {
            out.push(("Home".into(), home));
        }
        out
    }

    /// Open a browser to choose the default folder for `which`, from the
    /// Preferences window. It starts in the folder already set, if there is
    /// one.
    pub fn choose_folder(&mut self, which: crate::settings::Folder) {
        let near = self.session.path().map(std::path::Path::to_path_buf);
        let title = format!("{} Folder", which.name());
        let mut files = Files::new(
            "",
            &title,
            Picking::directory("Use This Folder"),
            near.as_deref(),
            "",
        );
        if let Some(dir) = self.settings.folders.get(which) {
            files.start_in(dir);
        }
        files.places = self.places();
        files.setting = Some(which);
        self.files = Some(files);
    }

    /// Write unsaved work aside from now on, and offer back whatever a crash
    /// left behind — see [`crate::autosave`]. Only the binary calls this.
    pub fn enable_autosave(&mut self) {
        let root = crate::autosave::root();
        self.autosave_in(root.clone());
        let cache = applause_session::sources::cache_dir();
        std::thread::spawn(move || {
            crate::autosave::tidy(&root, &cache, std::time::SystemTime::now());
        });
    }

    /// [`Self::enable_autosave`], in a folder of the caller's choosing — a
    /// test's own. Every project open now or later gets a slot under it.
    pub fn autosave_in(&mut self, root: PathBuf) {
        self.recovering = crate::autosave::orphans(&root);
        self.autosave = Some(crate::autosave::Autosave::new(&root));
        self.autosave_root = Some(root);
    }

    /// The copies a crash left behind, offered back one at a time. Each goes
    /// into a tab of its own; with that switched off it replaces the project,
    /// so it waits until there is nothing unsaved to lose. "Later" puts the
    /// question off to the next start.
    fn offer_recovery(&mut self, ui: &mut Ui) {
        if self.recovering.is_empty() {
            return;
        }
        let busy = self.session.is_dirty() && !self.settings.open_in_tabs;
        let mut chosen: Option<(usize, bool)> = None;
        let (mut later, mut all) = (false, false);
        let screen = ui.ctx().viewport_rect();
        egui::Window::new("Recover unsaved work")
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                ui.label("Applause closed without saving this work:");
                ui.add_space(4.0);
                let room = (screen.height() - 160.0).max(80.0);
                let list = egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room);
                list.show(ui, |ui| egui::Grid::new("recoverable")
                    .num_columns(3)
                    .show(ui, |ui| {
                        for (i, found) in self.recovering.iter().enumerate() {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                                ui.label(format!(
                                    "{} — autosaved {}",
                                    recovered_name(found),
                                    crate::autosave::ago(found.when)
                                ));
                                let holds = crate::autosave::holds(&found.tracks);
                                ui.label(egui::RichText::new(holds).small().color(theme::text_dim()));
                            });
                            let recover = ui
                                .add_enabled(!busy, egui::Button::new("Recover"))
                                .on_disabled_hover_text(
                                    "save or discard the project you have open first",
                                );
                            if recover.clicked() {
                                chosen = Some((i, true));
                            }
                            let discard = egui::RichText::new("Discard").color(theme::meter_clip());
                            if ui.button(discard).clicked() {
                                chosen = Some((i, false));
                            }
                            ui.end_row();
                        }
                    }));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .small_button("Later")
                        .on_hover_text("ask again the next time Applause starts")
                        .clicked()
                    {
                        later = true;
                    }
                    let n = self.recovering.len();
                    if n < 2 {
                        return;
                    }
                    // There is no way back from it, so it takes a second click.
                    let id = ui.id().with("discard-all");
                    let asked = ui.data(|d| d.get_temp(id)) == Some(n);
                    let says = match asked {
                        true => format!("Discard all {n} for good"),
                        false => "Discard All…".to_string(),
                    };
                    let says = egui::RichText::new(says).color(theme::meter_clip());
                    if ui.small_button(says).clicked() {
                        ui.data_mut(|d| d.insert_temp(id, n));
                        all = asked;
                    }
                });
            });
        if later {
            self.recovering.clear();
            return;
        }
        if all {
            let gone = std::mem::take(&mut self.recovering);
            gone.iter().for_each(crate::autosave::discard);
            self.status = format!("Discarded {} autosaves", gone.len());
            return;
        }
        let Some((i, recover)) = chosen else {
            return;
        };
        let found = self.recovering.remove(i);
        let name = recovered_name(&found);
        if !recover {
            crate::autosave::discard(&found);
            self.status = format!("Discarded the autosave of {name}");
            return;
        }
        let into = match self.settings.open_in_tabs && !self.untouched() {
            true => self.add_tab(self.session.beside()),
            false => self.front(),
        };
        let recovered = self.with_project(into, |app| {
            app.carry();
            let done = app.session.recover(&found.dir).map(|_| ());
            if done.is_ok() {
                app.driver.start_over();
                app.open.clear();
            }
            done
        });
        match recovered {
            Some(Ok(())) => {
                self.switch_to(into);
                // In this session now, and autosaved under its own name from
                // the next frame: the old copy has done its job.
                crate::autosave::discard(&found);
                self.status = format!("Recovered {name} — save it to keep it");
            }
            Some(Err(e)) => {
                if into != self.front() {
                    self.drop_tab(into);
                }
                self.status = format!("could not recover {name}: {e}");
            }
            None => {}
        }
    }

    /// Do the thing the user agreed to. Marked as confirmed for the length of
    /// the dispatch, so the guard it just came through does not fire again.
    fn perform(&mut self, pending: Pending, ctx: &egui::Context) {
        match pending {
            // On to the next project with something unsaved in it, until there
            // is none.
            Pending::Quit => {
                if !self.ask_before_leaving() {
                    self.leaving = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Pending::CloseTab(id) => self.drop_tab(id),
            Pending::Act(id, value) => {
                self.confirmed = true;
                self.dispatch(vec![Intent::Action(id, value)]);
                self.confirmed = false;
            }
        }
    }

    /// The piano roll in a window of its own, on whatever clip it would be on
    /// in the main window. Closing the window puts it back.
    fn roll_window(&mut self, ui: &Ui, targets: &[PianoTarget], ids: &mut IdAlloc) -> Vec<Intent> {
        let title = match targets {
            [t] => match (self.clip_of(*t), self.session.document().track(t.track)) {
                (Some(c), Some(t)) => {
                    format!("Piano Roll — {}", c.name.as_deref().unwrap_or(&t.name))
                }
                _ => "Piano Roll".to_string(),
            },
            [] => "Piano Roll".to_string(),
            many => format!("Piano Roll — {} clips", many.len()),
        };
        let builder = egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title(title)
            .with_inner_size([900.0, 480.0])
            .with_window_level(self.window_level());
        let ctx = ui.ctx().clone();
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(ROLL_VIEWPORT),
            builder,
            |ui, class| {
                if ui.input(|i| i.viewport().close_requested()) {
                    self.roll_detached = false;
                }
                self.feel(ui);
                let keys = self.own_keyboard(ui, class);
                let mut out = egui::CentralPanel::default()
                    .show(ui, |ui| {
                        let mut out = keys;
                        let groups = self.roll_groups(targets);
                        out.extend(self.rolls(ui, &groups, true, true, ids));
                        out
                    })
                    .inner;
                out.extend(self.prompts_over(ui));
                out.extend(self.grid_panel(ui.ctx()));
                out
            },
        )
    }

    /// One of the grids, for a button or a menu to say.
    pub fn shown_grid(&self, of: GridOf) -> Shown {
        let lines = self.settings.roll_tools.snap_to == SnapTo::Lines;
        Shown::of(&self.driver.edit, self.session.prefs(), of, lines)
    }

    /// The panel that a key about a grid brought up, in the window it was
    /// pressed in.
    fn grid_panel(&mut self, ctx: &egui::Context) -> Vec<Intent> {
        let mut panel = std::mem::take(&mut self.grid_panel);
        let asked = panel.show(ctx, |of| self.shown_grid(of));
        self.grid_panel = panel;
        asked
    }

    /// Set each grid that follows the zoom by the zoom of the place it is the
    /// grid of. Whether that changed either.
    fn follow_the_zoom(&mut self) -> bool {
        let edit = &self.driver.edit;
        let was = (edit.snap.grid, edit.notes.grid);
        let beat = |v: &View| v.beat_at(v.origin) / applause_time::PPQN as f64;
        let (timeline, notes) = (beat(&self.view), beat(self.roll_time()));
        let prefs = self.session.prefs();
        let edit = &mut self.driver.edit;
        edit.follow_zoom(GridOf::Timeline, prefs, timeline);
        edit.follow_zoom(GridOf::Notes, prefs, notes);
        (edit.snap.grid, edit.notes.grid) != was
    }

    /// The roll, into the space left in `ui`: one per track in `groups`, its
    /// clips pooled, stacked top to bottom on the one time axis. `own_time`
    /// draws it against the full roll's [`roll_view`](Self::roll_view) rather
    /// than the arrangement's; `detached` is its own window.
    fn rolls(
        &mut self,
        ui: &mut Ui,
        groups: &[(PianoTarget, Vec<ClipId>)],
        own_time: bool,
        detached: bool,
        ids: &mut IdAlloc,
    ) -> Vec<Intent> {
        let rect = ui.available_rect_before_wrap();
        if let Some(at) = self.voice_target() {
            ui.allocate_rect(rect, egui::Sense::hover());
            return self.voice_of(ui, rect, at, own_time);
        }
        if groups.is_empty() {
            hint(ui, "There are no notes in this song yet");
            return Vec::new();
        }
        ui.allocate_rect(rect, egui::Sense::hover());
        let canvas_w = (rect.width() - crate::arrange::HEADER_W - piano::SCROLL_W).max(1.0);
        self.roll_frame = (own_time, canvas_w);
        // A sheet follows the playhead by how wide its own bars are.
        let sheet = self.sheet.on;
        if own_time {
            // An open asked for the clips to be framed; this is the first
            // frame with a width to frame them into.
            if self.fit_roll_time && rect.width() > crate::arrange::HEADER_W {
                self.fit_roll_time = false;
                let span = groups
                    .iter()
                    .flat_map(|(t, open)| {
                        open.iter().map(|clip| PianoTarget {
                            track: t.track,
                            clip: *clip,
                        })
                    })
                    .filter_map(|t| self.clip_of(t))
                    .map(|c| (c.start, c.start + c.len))
                    .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
                if let Some((from, to)) = span {
                    let tempo = &self.session.document().tempo;
                    piano::fit_time(
                        &mut self.roll_view,
                        tempo,
                        self.settings.roll_fit,
                        from,
                        to,
                        canvas_w,
                    );
                }
            }
            let t = self.session.transient();
            let on = self.follow && t.playing && !sheet;
            self.roll_following.step(&mut self.roll_view, t.playhead, canvas_w, on);
        }
        if sheet {
            return self.sheet_of(ui, rect, groups, own_time, detached, ids);
        }

        // As many as fit at a useful height; the rest wait, and say so.
        let fits = ((rect.height() / STACKED_ROLL_H).floor() as usize).max(1);
        let shown = groups.len().min(fits);
        let more = groups.len() - shown;
        let area = match more {
            0 => rect,
            _ => egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.max.y - MORE_H)),
        };
        let each = area.height() / shown as f32;
        let names = self.param_names();
        let behind = self.behind.notes(&self.session);
        let beside = crate::header::width(self.settings.header_width, rect.width());
        let mut out = Vec::new();
        // A panel asked for from the keyboard opens on the roll that has it.
        let focus = self.driver.edit.focus.piano();
        let asked = (groups[..shown].iter())
            .position(|(t, open)| {
                focus.is_some_and(|f| f.track == t.track && open.contains(&f.clip))
            })
            .unwrap_or(0);
        for (i, (t, open)) in groups[..shown].iter().enumerate() {
            let r = egui::Rect::from_min_size(
                egui::pos2(area.min.x, area.min.y + i as f32 * each),
                egui::vec2(area.width(), each),
            );
            let view = match own_time {
                true => &mut self.roll_view,
                false => &mut self.view,
            };
            let kit = self.kits.shown(&self.session, t.track);
            let first = kit.as_ref().and_then(|k| k.tracks().next());
            let state = self.rolls.entry(first.unwrap_or(t.track)).or_default();
            let showing = self.settings.harmony;
            // Drums have no chords to be told about.
            let harmony = match kit {
                Some(_) => None,
                None => (self.harmony).in_roll(self.session.document(), t.track, showing),
            };
            let lit = self.roll_keys.lit(self.session.document(), &self.boards, t.track, kit.as_deref());
            let named = self.roll_keys.named(self.session.document(), t.track);
            let sung = match self.settings.roll_tools.sounds {
                true => self.sung.of(&self.session, t.track),
                false => None,
            };
            let mut roll = roll(
                &self.session,
                &self.driver.edit,
                view,
                state,
                ids,
                (*t, open),
                &mut self.settings,
                (&mut self.roll_lane, &mut self.lanes),
            );
            roll.param_names = Some(&names);
            roll.harmony = harmony;
            roll.kit = kit.as_deref();
            roll.own_time = own_time;
            // Beside the arrangement it starts where the arrangement does.
            if !own_time {
                roll.gutter = beside;
            }
            roll.detached = detached;
            // What is on the strip is every roll's: once, on the top one.
            roll.more.strip = i == 0;
            roll.more.under = i > 0;
            roll.more.typing = self.step.on;
            roll.more.lit = lit;
            roll.more.named = named;
            roll.more.sung = sung;
            // Not the track it is editing, nor any other of its kit.
            roll.more.behind = (behind.iter())
                .filter(|b| b.track != t.track && Some(b.track) != first)
                .cloned()
                .collect();
            if i == asked {
                roll.more.ask = self.shape_ask.take();
            }
            out.extend(roll.show_in(ui, r));
        }
        if more > 0 {
            ui.painter().text(
                egui::pos2(rect.min.x + 8.0, rect.max.y - MORE_H * 0.5),
                egui::Align2::LEFT_CENTER,
                format!(
                    "clips on {more} more track{} — not enough room to stack them here",
                    if more == 1 { "" } else { "s" }
                ),
                egui::FontId::proportional(11.0),
                theme::text_dim(),
            );
        }
        out
    }

    /// The recording whose notes are shown where the roll is: the first selected audio
    /// clip, if no MIDI clip is selected with it.
    pub fn voice_target(&self) -> Option<(TrackId, ClipId)> {
        let sel = self.driver.edit.selection.clips();
        let tracks = &self.session.document().tracks;
        if tracks.iter().flat_map(|t| &t.clips).any(|c| sel.contains(c.id)) {
            return None;
        }
        let of = |t: &applause_model::track::Track| {
            let picked = t.audio_clips.iter().filter(|c| sel.contains(c.id));
            picked.min_by_key(|c| c.start).map(|c| (t.id, c.id))
        };
        tracks.iter().find_map(of)
    }

    /// See [`crate::voice_roll`].
    fn voice_of(
        &mut self,
        ui: &mut Ui,
        rect: egui::Rect,
        (track, clip): (TrackId, ClipId),
        own_time: bool,
    ) -> Vec<Intent> {
        let find = |doc: &applause_model::Document| {
            doc.track(track)?.audio_clips.iter().find(|c| c.id == clip).cloned()
        };
        let Some(clip) = find(self.session.document()) else {
            return Vec::new();
        };
        let voice = self.session.voice(&clip.source);
        let gutter = match own_time {
            true => crate::arrange::HEADER_W,
            false => crate::header::width(self.settings.header_width, rect.width()),
        };
        let canvas_w = (rect.width() - gutter - piano::SCROLL_W).max(1.0);
        self.roll_frame = (own_time, canvas_w);
        // The rest of the track, as far as it is in sight and has been listened to. One
        // recording is listened to at a time: the clip's own first, then the next one
        // that is missing.
        let seen = if own_time { &self.roll_view } else { &self.view }.visible(canvas_w);
        let in_sight = |c: &&applause_model::clip::AudioClip| {
            c.id != clip.id && c.start < seen.end && c.start + c.len > seen.start
        };
        let track_of = self.session.document().track(track);
        let clips = track_of.iter().flat_map(|t| &t.audio_clips);
        let heard = |c: &&applause_model::clip::AudioClip| {
            voice.is_some() && self.session.waveforms().of(&c.source).is_some()
        };
        let near: Vec<_> = clips.filter(in_sight).filter(heard).cloned().collect();
        let others: Vec<_> = near
            .into_iter()
            .map_while(|c| self.session.voice(&c.source).map(|v| (c, v)))
            .collect();
        let t = self.session.transient();
        let doc = self.session.document();
        let sel = self.driver.edit.selection.clips();
        let selected = doc.tracks.iter().flat_map(|t| &t.audio_clips).filter(|c| sel.contains(c.id));
        let selected: Vec<_> = selected.collect();
        if own_time {
            if std::mem::take(&mut self.fit_roll_time) {
                let (view, fit) = (&mut self.roll_view, self.settings.roll_fit);
                piano::fit_time(view, &doc.tempo, fit, clip.start, clip.start + clip.len, canvas_w);
            }
            let on = self.follow && t.playing;
            self.roll_following.step(&mut self.roll_view, t.playhead, canvas_w, on);
        }
        voice_roll::VoiceRoll {
            doc,
            rate: self.session.sample_rate() as u32,
            playhead: t.playhead,
            track,
            clip: &clip,
            voice: voice.as_deref(),
            others: &others,
            clips: selected.len(),
            changed: selected.iter().any(|c| !c.timing.sung().is_empty()),
            there: self.session.waveforms().of(&clip.source).is_some(),
            view: if own_time { &mut self.roll_view } else { &mut self.view },
            state: &mut self.voice_roll,
            scale: self.session.prefs().scale,
            snap: self.driver.edit.notes,
            gutter,
            focused: self.driver.edit.focus == Focus::Panel(voice_roll::PANEL),
        }
        .show(ui, rect)
    }

    /// A popped-out window's own keys, through the same keymap as the main
    /// window's. Only for a window that really is separate: embedded (in a
    /// test, or where the platform has one window), its keys are the main
    /// window's, already read — and reading them twice is a key that acts
    /// twice.
    fn own_keyboard(&mut self, ui: &Ui, class: egui::ViewportClass) -> Vec<Intent> {
        match class {
            egui::ViewportClass::Immediate | egui::ViewportClass::Deferred => {
                self.keyboard(ui.ctx())
            }
            _ => Vec::new(),
        }
    }

    /// The Locations window, if it is open.
    fn locations_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if !self.locations {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut open = true;
        let screen = ui.ctx().viewport_rect();
        egui::Window::new("Locations")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(420.0)
            .default_height((screen.height() * 0.5).max(200.0))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                out = crate::locations::Locations {
                    doc: self.session.document(),
                    sel: &self.driver.edit.selection,
                    playhead: self.session.transient().playhead,
                }
                .show(ui);
            });
        self.locations = open;
        out
    }

    /// Open the window that draws a lane from a sound: on this control, which is
    /// given a lane if it has none, or on the lane that is in hand.
    fn follow_sound(&mut self, onto: Option<(TrackId, applause_model::automation::AutomationTarget)>) {
        let sel = &self.driver.edit.selection;
        let doc = self.session.document();
        let picked = sel.range().map(|r| r.lane);
        let picked = picked.or(sel.points_by_lane().next().map(|(lane, _)| lane));
        let of = |lane| {
            let (t, l) = applause_edit::ops::points::find(doc, lane)?;
            Some((t.id, l.target))
        };
        let on = |t| doc.track(t)?.lanes.first().map(|l| (t, l.target));
        let onto = onto
            .or(picked.and_then(of))
            .or(self.sound_lane.onto.filter(|_| self.sound_lane.open))
            .or(sel.strip().and_then(on))
            .filter(|(_, target)| applause_edit::ops::follow::can_follow(*target));
        let before = self.session.revision();
        if let Some((track, target)) = onto {
            let has = applause_edit::ops::lanes::on(self.session.document(), track, target);
            match has {
                Some(_) => {
                    self.open.insert(track);
                }
                None => self.automate(track, target),
            }
        }
        // An empty lane is not heard.
        self.sound_lane.wrote(before, self.session.revision());
        let doc = self.session.document();
        self.sound_lane.open_on(doc, &self.driver.edit.selection, onto);
    }

    /// The window that draws a lane from a sound, if it is open.
    fn sound_lane_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        use crate::sound_lane::{Asked, Live};
        if !self.sound_lane.open {
            self.session.cancel_hearing();
            return Vec::new();
        }
        let came = self.session.take_heard();
        let names = self.param_names();
        let live = Live {
            doc: self.session.document(),
            sel: &self.driver.edit.selection,
            playing: self.session.transient().playing || self.session.loop_clock().running,
            revision: self.session.revision(),
            progress: self.session.hearing(),
            names: &names,
        };
        if let Some(came) = came {
            let wanted = self.sound_lane.wanted(&live);
            self.sound_lane.came(came, wanted);
        }
        let mut listen = None;
        match self.sound_lane.show(ui, &live) {
            Asked::Nothing => {}
            Asked::Listen(of) => listen = Some(of),
            Asked::StopAndListen => {
                return vec![Intent::Live(TransientCommand::Stop)];
            }
            Asked::Pick(track, at) => {
                self.sound_lane.awaited = Some(track);
                self.lanes.picker = Some(crate::auto::Picker::new(track, at));
            }
            Asked::Write(cmd, points, range) => {
                let before = self.session.revision();
                // The stretch is picked out, to be tilted, squeezed or lifted.
                let mut sel = self.driver.edit.selection.clone();
                sel.set_range(Some(range));
                self.dispatch(vec![
                    Intent::Command(vec![cmd]),
                    Intent::cursor(applause_edit::action::Edit::Selection(sel)),
                ]);
                self.sound_lane.wrote(before, self.session.revision());
                self.status = match points {
                    1 => "Wrote one point".into(),
                    n => format!("Wrote {n} points: drag, tilt or squeeze them as any others"),
                };
            }
        }
        if let Some(of) = listen {
            if let Err(why) = self.session.begin_hearing(of) {
                self.sound_lane.refuse(of, why);
            }
            ui.ctx().request_repaint();
        }
        Vec::new()
    }

    /// How far a recording is that is being taken apart, in a corner, and what came of it.
    fn unmix_window(&mut self, ui: &mut Ui) {
        if let Some(done) = self.driver.taken_apart(&mut self.session) {
            self.absorb(done);
        }
        let Some((name, far)) = self.session.unmixing() else {
            return;
        };
        let text = format!("Taking {name} apart");
        let mut off = false;
        egui::Window::new("unmixing")
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -36.0])
            .show(ui.ctx(), |ui| {
                ui.set_width(260.0);
                ui.add(egui::Label::new(text).truncate());
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(far).desired_width(190.0).show_percentage());
                    off = ui.button("Cancel").clicked();
                });
            });
        if off {
            self.session.cancel_unmix();
            self.status = "cancelled".into();
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// The window that makes a song of a loop, if it is open.
    fn form_window(&mut self, ui: &mut Ui) {
        use crate::form::{clock, Asked};
        let chosen = self.driver.edit.selection.span();
        let Asked::Make { span, parts, drums } = self.form.show(ui, self.session.document(), chosen)
        else {
            return;
        };
        let doc = self.session.document().clone();
        let rate = self.session.config().sample_rate as u32;
        let samples = |t| doc.tempo.ticks_to_samples(t, rate);
        let ids = self.session.ids();
        let cmds = applause_edit::ops::form::build(&doc, span, &parts, &drums, ids, samples);
        if cmds.is_empty() {
            return;
        }
        // What was selected is not there any more, and the time that was is a
        // part of the song like any other.
        let mut sel = self.driver.edit.selection.clone();
        sel.clear();
        self.dispatch(vec![
            Intent::Command(cmds),
            Intent::cursor(applause_edit::action::Edit::Selection(sel)),
        ]);
        let long = applause_edit::ops::form::length(&doc, span.0, &parts);
        let tempo = &self.session.document().tempo;
        let seconds = tempo.seconds_at(span.0 + long) - tempo.seconds_at(span.0);
        let bars: u32 = parts.iter().map(|p| p.bars).sum();
        self.status = format!("Made a song of {bars} bars, {}", clock(seconds));
        // All of it is to be seen, and its parts.
        self.sections_lane = true;
        self.perform_own("view.zoom-fit");
    }

    /// The Export window, if it is open, and how far an export is.
    fn export_window(&mut self, ui: &mut Ui) {
        use crate::export::{Asked, Live};
        if let Some(came) = self.session.take_exported() {
            self.status = match &came {
                Ok(made) => match &made.paths[..] {
                    [one] => format!("Exported {}", one.display()),
                    many => format!("Exported {} files", many.len()),
                },
                Err(why) => why.clone(),
            };
            self.export.came = Some(came);
            self.sidebar.refresh();
        }
        // One that was never saved has no name that means anything.
        let project = self.project_name();
        let name = match self.session.path() {
            Some(_) => project.as_str(),
            None => "",
        };
        let live = Live {
            doc: self.session.document(),
            end: self.session.end(),
            selected: self.driver.edit.selection.span(),
            clips: self.driver.edit.selection.clips(),
            rate: self.session.config().sample_rate as u32,
            progress: self.session.exporting(),
            name,
            project: &project,
        };
        let mut choice = self.settings.export.clone();
        match self.export.show(ui, &live, &mut choice) {
            Asked::Nothing => {}
            Asked::Cancel => {
                self.session.cancel_export();
                self.status = "cancelled".into();
            }
            Asked::Export(export) => self.export_where(export),
            Asked::Cover => {
                let picking = Picking::open("Use This Picture", &["jpg", "jpeg", "png"]);
                let near = choice.cover.clone().or_else(|| self.session.path().map(Into::into));
                let mut files = Files::new("", "Cover", picking, near.as_deref(), "");
                files.places = self.places();
                files.cover = true;
                self.files = Some(files);
            }
        }
        if choice != self.settings.export {
            self.settings.export = choice;
            self.save_settings();
        }
    }

    /// Ask what the file is to be called, or which folder the files go in.
    fn export_where(&mut self, export: applause_session::Export) {
        let extensions: &[&str] = match export.format.ending() {
            "flac" => &["flac"],
            "opus" => &["opus"],
            "mp3" => &["mp3"],
            _ => &["wav"],
        };
        let picking = match export.each_track || !export.sections.is_empty() || !export.sounds.is_empty() {
            true => Picking::directory("Export Here"),
            false => Picking::save("Export", extensions),
        };
        let near = self.session.path().map(std::path::Path::to_path_buf);
        let mut files = Files::new(
            "",
            "Export Audio",
            picking,
            near.as_deref(),
            &self.project_name(),
        );
        if let Some(dir) = self.settings.folders.get(crate::settings::Folder::Exports) {
            files.start_in(dir);
        }
        files.places = self.places();
        files.export = Some(export);
        self.files = Some(files);
    }

    /// The routing matrix, if it is open. Sized to the grid but never past the
    /// screen; a bigger matrix scrolls.
    fn routing_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if !self.routing {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut open = true;
        let screen = ui.ctx().viewport_rect();
        let wanted = crate::matrix::Matrix {
            doc: self.session.document(),
            sel: &self.driver.edit.selection,
        }
        .size();
        egui::Window::new("Routing")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            // Room for the window frame and the scroll margins, so a small
            // matrix opens without a scrollbar.
            // And wide enough for the key above the grid to be one line, on a
            // screen with room for that.
            .default_width((wanted.x + 28.0).max(640.0).min(screen.width() * 0.8))
            .default_height((wanted.y + 58.0 + crate::matrix::LEGEND_H).min(screen.height() * 0.6))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                out = crate::matrix::Matrix {
                    doc: self.session.document(),
                    sel: &self.driver.edit.selection,
                }
                .show(ui);
            });
        self.routing = open;
        out
    }

    /// A processor dragged from one box to another: moved, or with Shift
    /// copied. The running plugin's state is folded into the document first,
    /// so what arrives sounds like what left rather than like the last save.
    pub fn carry_processor(&mut self, c: crate::rack::Carry) -> Vec<Intent> {
        use applause_model::plugin::PluginSlot;
        let doc = self.session.document();
        let track = doc.track(c.from_track);
        let Some((t, p)) = track.and_then(|t| Some((t, t.slot(c.from)?))) else {
            return Vec::new();
        };
        let name = crate::rack::name(p);
        let whole: Vec<_> = match c.from {
            PluginSlot::Instrument => vec![p.id],
            PluginSlot::Fx(i) => t.fx[t.whole_of(i)].iter().map(|p| p.id).collect(),
        };
        let onto = doc
            .track(c.to_track)
            .map_or_else(String::new, |t| t.name.clone());
        for id in whole {
            self.session.capture_state(id);
        }
        let doc = self.session.document().clone();
        match applause_edit::ops::plugins::carry(
            &doc,
            self.session.ids(),
            c.from_track,
            c.from,
            c.to_track,
            c.to,
            c.copy,
        ) {
            Ok(cmds) if cmds.is_empty() => Vec::new(),
            Ok(cmds) => {
                self.status = match (c.copy, c.from_track == c.to_track) {
                    (true, _) => format!("Copied {name} to {onto}"),
                    (false, true) => format!("Moved {name}"),
                    (false, false) => format!("Moved {name} to {onto}"),
                };
                vec![Intent::Command(cmds)]
            }
            Err(why) => {
                self.status = why;
                Vec::new()
            }
        }
    }

    /// Draw the Recent Projects window, if it is open, and do what it asked.
    fn recent_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        let mut recent = std::mem::take(&mut self.recent);
        let asked = recent.show(ui, &self.settings.recent_projects);
        self.recent = recent;
        match asked {
            crate::recent::Asked::Nothing => Vec::new(),
            // Through the action, so unsaved work is asked about first.
            crate::recent::Asked::Open(path) => vec![Intent::Action(
                "project.open".into(),
                Some(Value::Text(path.to_string_lossy().into_owned())),
            )],
            crate::recent::Asked::Forget(path) => {
                self.settings.forget_project(&path);
                self.save_settings();
                Vec::new()
            }
            crate::recent::Asked::Browse => {
                if let Some(p) = self.picking_for("project.open") {
                    self.browse("project.open", p, None);
                }
                Vec::new()
            }
        }
    }

    /// Draw the window that asks what of a SoundFont goes into a sampler, if it
    /// is open, and put what was chosen there.
    fn picking_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        use crate::banks::picker::{Answer, Live};
        let Some(mut picker) = self.picking.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let now = self.session.previewing();
        let live = Live {
            remembered: &mut self.settings.browsers,
            now: now.as_ref(),
            track: self.driver.edit.selection.track(),
        };
        let Some(answer) = picker.show(ui, live, &mut out) else {
            self.picking = Some(picker);
            return out;
        };
        if now.is_some() {
            out.push(Intent::Preview(None));
        }
        match answer {
            Answer::Cancel => self.status = "cancelled".into(),
            Answer::This(path) => out.push(Intent::Ask(Request::Sample {
                track: picker.asked.track,
                paths: vec![path],
                place: picker.asked.place,
            })),
        }
        out
    }

    /// Ask which folder all the samples of `bank` are to be written into.
    fn choose_where_to_unpack(&mut self, bank: PathBuf) {
        let name = bank.file_stem().unwrap_or_default().to_string_lossy();
        let title = format!("Unpack the Samples of {name}");
        let near = Some(bank.as_path());
        let mut files = Files::new("", &title, Picking::directory("Unpack Here"), near, "");
        if let Some(dir) = self.settings.folders.get(crate::settings::Folder::Imports) {
            files.start_in(dir);
        }
        files.places = self.places();
        files.unpack = Some(bank);
        self.files = Some(files);
    }

    /// Say how far the samples being unpacked are, and what became of them.
    fn tend_unpacking(&mut self, ctx: &egui::Context) {
        let Some(out) = &mut self.samples_out else {
            return;
        };
        if let Some(said) = out.over() {
            self.status = said;
            self.samples_out = None;
            self.sidebar.refresh();
            return;
        }
        self.status = out.says();
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// Put the session's project at the top of the recent list when it
    /// changes — opened, saved as, recovered — once, not every frame.
    fn remember_project(&mut self) {
        let Some(path) = self.session.path() else {
            return;
        };
        if self.remembered.as_deref() == Some(path) {
            return;
        }
        let path = path.to_path_buf();
        let changed = self
            .settings
            .remember_project(&path, std::time::SystemTime::now());
        self.remembered = Some(path);
        if changed {
            self.save_settings();
        }
    }

    /// Play something outside the song, or stop what was playing. With no
    /// device there is nothing to play it, and that is said rather than left
    /// to be wondered at.
    fn hear(&mut self, preview: Option<applause_session::Preview>) {
        match preview {
            None => self.session.stop_preview(),
            Some(_) if self.session.device().is_none() => {
                self.status = "no audio device is open, so there is nothing to hear it with".into();
            }
            Some(preview) => self.session.preview(preview),
        }
    }

    /// How wide the browser is, with its tabs.
    fn browser_width(&self) -> f32 {
        match self.sidebar.open {
            true => self.sidebar.width,
            false => crate::sidebar_tabs::RAIL_W,
        }
    }

    /// The folder `shelf`'s browser starts in, and whether somebody chose it.
    fn shelf_home(&self, shelf: applause_session::library::Shelf) -> (PathBuf, bool) {
        use crate::settings::Folder;
        use applause_session::library::Shelf;
        let set = self.settings.folders.get(match shelf {
            Shelf::Projects => Folder::Projects,
            Shelf::Samples => Folder::Imports,
            Shelf::Midi => Folder::Snippets,
        });
        let own = match shelf {
            Shelf::Midi => self.snippets.as_deref(),
            _ => None,
        };
        match set.or(own) {
            Some(dir) => (dir.to_path_buf(), true),
            None => (crate::files::start_dir(self.session.path()), false),
        }
    }

    /// Do what dropping `what` from the sidebar onto `onto` means — the table
    /// in [`crate::sidebar`]. A drop the target does not take says why on the
    /// status line rather than doing something else.
    pub fn drop_in(&mut self, what: crate::sidebar::Dragged, onto: crate::sidebar::Onto) {
        use crate::sidebar::{accepts, Dragged as D, FileKind as F, Onto as O};
        use applause_edit::action::Edit;
        use applause_model::track::TrackCommand;

        if let O::Slot { track, slot } = onto {
            return self.drop_in_slot(what, track, slot);
        }
        // A loop is written for where it lands, rather than read from a file.
        let what = match what {
            D::Loop { id, recipe, .. } => {
                let recipe = recipe
                    .map(|r| *r)
                    .or_else(|| self.sidebar.loops.recipe(&id));
                if let Some(recipe) = recipe {
                    self.perform_loop(crate::loops::Ask::Put {
                        recipe: Box::new(recipe),
                        onto,
                        apart: false,
                    });
                }
                return;
            }
            other => other,
        };
        if let D::Files(paths) = what {
            return self.drop_files(paths, onto);
        }
        if let (D::File { path, .. }, O::Sampler { cut }) = (&what, onto) {
            let asked = Request::SampleFile { path: path.clone(), cut };
            let done = self.driver.apply(&mut self.session, Outcome::request(asked));
            self.absorb(done);
            return;
        }
        if let D::File { path, kind: F::Foreign } = &what {
            let path = Value::Text(path.display().to_string());
            self.dispatch(vec![Intent::act_with("project.import-daw", path)]);
            return;
        }
        // A project opens wherever it lands, through the unsaved-changes guard.
        if let D::File {
            path,
            kind: F::Project,
        } = &what
        {
            self.dispatch(vec![Intent::act_with(
                "project.open",
                Value::Text(path.display().to_string()),
            )]);
            return;
        }

        let doc = self.session.document();
        // A double-click means the selected track — or a new one, for what can
        // make its own.
        let (track, at) =
            match onto {
                O::Track { track, at } => (Some(track), at),
                O::NewTrack { at } => (None, at),
                O::Slot { .. } | O::Sampler { .. } => return,
                O::Selected => {
                    let selected =
                        self.driver.edit.selection.strip().filter(|t| {
                            doc.track(*t).is_some_and(|t| accepts(&what, Some(t.kind)))
                        });
                    // One sound is not put over another that nobody pointed at.
                    let at = self.driver.edit.snap.floor(self.session.transient().playhead);
                    let sound = matches!(what, D::File { kind: F::Audio, .. });
                    (selected.filter(|t| !sound || applause_edit::ops::clips::takes_sound(doc, *t, at)), None)
                }
            };
        let kind = track.and_then(|t| doc.track(t)).map(|t| t.kind);
        if track.is_some() && kind.is_none() {
            return;
        }
        if !accepts(&what, kind) {
            let name = track
                .and_then(|t| doc.track(t))
                .map_or_else(|| "a new track".into(), |t| t.name.clone());
            self.status = match (&what, onto) {
                (_, O::Selected) => format!("Select a track for {} first", what.name()),
                _ => {
                    format!("{} cannot go on {name}", what.name())
                }
            };
            return;
        }
        let at = at.unwrap_or_else(|| {
            self.driver
                .edit
                .snap
                .floor(self.session.transient().playhead)
        });
        let stem = crate::banks::title;

        // The track it lands on, made first if there is not one. Its id is
        // minted here so the commands after it can name it.
        let mut commands: Vec<applause_model::Command> = Vec::new();
        let (target, new_kind, new_name) = match (&what, track) {
            (_, Some(t)) => (t, None, String::new()),
            (
                D::File {
                    path,
                    kind: F::Audio,
                },
                None,
            ) => (
                self.session.ids().track(),
                Some(TrackKind::Audio),
                stem(path),
            ),
            (D::File { path, .. }, None) => (
                self.session.ids().track(),
                Some(TrackKind::Midi),
                stem(path),
            ),
            (D::Plugin { name, .. }, None) => (
                self.session.ids().track(),
                Some(TrackKind::Midi),
                name.clone(),
            ),
            (D::Loop { .. } | D::Files(_), None) => return,
        };
        // A MIDI file onto nothing is Import MIDI, which makes its own tracks.
        if let (
            D::File {
                path,
                kind: F::Midi,
            },
            None,
        ) = (&what, track)
        {
            let done = self.driver.apply(
                &mut self.session,
                Outcome::request(Request::ImportMidi(path.clone())),
            );
            self.absorb(done);
            return;
        }
        if let Some(kind) = new_kind {
            commands.push(
                TrackCommand::Add {
                    id: target,
                    kind,
                    name: new_name,
                }
                .into(),
            );
        }
        let mut sel = self.driver.edit.selection.clone();
        sel.select_track(target);
        let mut outcome = Outcome {
            commands,
            edits: vec![Edit::Selection(sel)],
            ..Outcome::nothing()
        };
        let mut then = None;
        match what {
            D::File {
                path,
                kind: F::Audio,
            } => {
                outcome.requests.push(Request::ImportAudio {
                    track: target,
                    path,
                    at,
                    fit: self.settings.browsers.fitting(self.song_key(at)),
                });
            }
            D::File {
                path,
                kind: F::Midi,
            } => {
                outcome.requests.push(Request::ImportMidiOnto {
                    track: target,
                    path,
                    at,
                });
            }
            D::File { path, kind: F::Sfz } => {
                outcome.requests.push(Request::Sample {
                    track: target,
                    paths: vec![path],
                    place: applause_session::samples::Place::Anew,
                });
            }
            // The action knows how to put a player in the slot, or change the
            // file of the one already there, and it acts on the selection —
            // which the outcome above has just made this track.
            D::File { path, .. } => {
                then = Some(Intent::act_with(
                    "plugin.load-soundfont",
                    Value::Text(path.display().to_string()),
                ));
            }
            D::Plugin { plugin, kind, name } => {
                let slot = match kind {
                    applause_session::PluginKind::Instrument => PluginSlot::Instrument,
                    applause_session::PluginKind::Effect => PluginSlot::Fx(
                        self.session
                            .document()
                            .track(target)
                            .map_or(0, |t| t.fx.len()),
                    ),
                };
                outcome.commands.push(
                    PluginCommand::Insert {
                        track: target,
                        slot,
                        id: self.session.ids().processor(),
                        plugin,
                    }
                    .into(),
                );
                if slot == PluginSlot::Instrument {
                    let doc = self.session.document();
                    outcome.commands.extend(crate::naming::after(doc, target, &name));
                }
                outcome.status = Some(format!("Added {name}"));
            }
            D::Loop { .. } | D::Files(_) => return,
        }
        let done = self.driver.apply(&mut self.session, outcome);
        self.absorb(done);
        if let Some(then) = then {
            self.dispatch(vec![then]);
        }
    }

    /// Open what was named when the program was started: every song in a tab of
    /// its own, the first in front, and the rest on tracks of it.
    pub fn open_files(&mut self, paths: Vec<PathBuf>) {
        use crate::sidebar::{FileKind, Onto};
        let (songs, rest): (Vec<PathBuf>, Vec<PathBuf>) =
            (paths.into_iter()).partition(|p| FileKind::of(p) == Some(FileKind::Project));
        let front = self.front();
        for (i, song) in songs.iter().enumerate() {
            if i == 0 {
                let path = Value::Text(song.to_string_lossy().into_owned());
                self.dispatch(vec![Intent::act_with("project.open", path)]);
            } else {
                self.open_tab(song);
            }
        }
        if songs.len() > 1 {
            self.switch_to(front);
        }
        if !rest.is_empty() {
            // A folder is what is in it.
            self.drop_in(crate::sidebar::Dragged::files(rest), Onto::NewTrack { at: None });
        }
    }

    /// Several files from another program let go at once. Sounds go one after another on an
    /// audio track, and on a track each anywhere else, which is how a song's stems are
    /// brought in. What goes on a track of notes goes there if it is the only one.
    fn drop_files(&mut self, paths: Vec<PathBuf>, onto: crate::sidebar::Onto) {
        use crate::sidebar::{accepts, Dragged as D, FileKind as F, Onto as O};

        let of = |path: &PathBuf| {
            F::of(path).map(|kind| D::File { path: path.clone(), kind })
        };
        // A song opens in place of this one, so nothing is brought into that.
        let all: Vec<D> = paths.iter().filter_map(of).collect();
        let song = |d: &&D| matches!(d, D::File { kind: F::Project | F::Foreign, .. });
        if let Some(song) = all.iter().find(song) {
            return self.drop_in(song.clone(), onto);
        }
        let (track, at) = match onto {
            O::Track { track, at } => (Some(track), at),
            O::NewTrack { at } => (None, at),
            O::Slot { .. } | O::Selected | O::Sampler { .. } => (None, None),
        };
        if all.is_empty() {
            self.status = match &paths[..] {
                [] => "There is nothing in that folder this program can open".into(),
                _ => format!("{} cannot be opened here", D::Files(paths).name()),
            };
            return;
        }
        let playhead = self.session.transient().playhead;
        let at = at.unwrap_or_else(|| self.driver.edit.snap.floor(playhead));
        let (sounds, rest): (Vec<D>, Vec<D>) =
            all.into_iter().partition(|d| matches!(d, D::File { kind: F::Audio, .. }));
        let kind = track.and_then(|t| self.session.document().track(t)).map(|t| t.kind);
        let sounds: Vec<PathBuf> = sounds
            .into_iter()
            .filter_map(|d| match d {
                D::File { path, .. } => Some(path),
                _ => None,
            })
            .collect();
        if !sounds.is_empty() {
            let asked = Request::ImportFiles {
                track: track.filter(|_| kind == Some(TrackKind::Audio)),
                paths: sounds,
                at,
                fit: self.settings.browsers.fitting(self.song_key(at)),
            };
            let done = self.driver.apply(&mut self.session, Outcome::request(asked));
            self.absorb(done);
        }
        let only = rest.len() == 1;
        for what in rest {
            let here = only && kind.is_some() && accepts(&what, kind);
            let onto = match track.filter(|_| here) {
                Some(track) => O::Track { track, at: Some(at) },
                None => O::NewTrack { at: Some(at) },
            };
            self.drop_in(what, onto);
        }
    }

    /// Record `track` from these input channels, or from the default with
    /// `None` — wherever it was chosen: a strip, the inspector, a track's menu
    /// or the Audio Device dialog.
    pub fn set_track_input(&mut self, track: TrackId, channels: Option<Vec<u32>>) {
        let name = self
            .session
            .document()
            .track(track)
            .map_or_else(|| format!("track {track}"), |t| t.name.clone());
        self.status = match &channels {
            Some(c) if applause_session::Printed::of(c).is_some() => {
                let printed = applause_session::Printed::of(c).expect("just asked");
                let from = crate::device::printed_label(&self.session.document().tracks, printed);
                format!("{name} records {from}: arm it and record to print it")
            }
            Some(c) => format!(
                "{name} records from input {}",
                crate::device::channel_label(c)
            ),
            None => format!("{name} follows the default input"),
        };
        self.session.set_track_input(track, channels);
    }

    /// What every track records from, and how wide the open input is — for
    /// the input pickers. See [`crate::device::Inputs`].
    pub fn inputs(&self) -> crate::device::Inputs<'_> {
        let mut inputs =
            crate::device::Inputs::of(&self.session, &self.settings.input_names, &self.sockets);
        inputs.names = &self.called;
        inputs
    }

    /// Work out what each socket is called: see [`Self::called`].
    fn name_sockets(&mut self) {
        let device = self.session.device();
        let typed =
            (device.and_then(|d| d.input_label())).map_or(&[][..], |n| self.settings.names_of(n));
        let ports = device.map_or(&[][..], |d| d.input_ports.as_slice());
        let trims =
            (device.and_then(|d| d.input_label())).map_or(&[][..], |n| self.settings.trims_of(n));
        let (trims, recorded) = (trims.to_vec(), self.settings.record_trims);
        if typed.is_empty() && ports.is_empty() {
            self.called.clear();
        } else {
            let called = crate::inputs::called(typed, ports);
            if called != self.called {
                self.called = called;
            }
        }
        // And how each is trimmed: the session in front may be another one.
        self.session.set_input_trims(&trims, recorded);
    }

    /// Hear `track`'s input this way, or with `None` as every track that has
    /// not said is heard.
    pub fn set_track_monitor(&mut self, track: TrackId, hear: Option<Monitoring>) {
        let name = self
            .session
            .document()
            .track(track)
            .map_or_else(|| format!("track {track}"), |t| t.name.clone());
        self.session.set_track_monitoring(track, hear);
        let now = self.session.record_plan().monitoring_for(track);
        let inputs = self.inputs();
        self.status = match now {
            Monitoring::Off => format!("{name}: its input is not heard"),
            _ => format!(
                "{name}: its input is heard {}. {}",
                crate::inputs::hear_title(now).to_lowercase(),
                inputs.way_out()
            ),
        };
    }

    /// Read the inputs' levels if anything looked at them in the last frame,
    /// and stop measuring them if nothing did.
    fn watch_inputs(&mut self, ctx: &egui::Context) {
        self.looking = crate::inputs::looked(ctx);
        // Whichever project is in front: the memory is the machine's.
        self.session.set_memory_seconds(self.settings.remember_secs);
        // A program that has settings is the one on this machine, and not a test.
        if self.settings_file.is_some() {
            self.session.use_cores(self.settings.cores);
        }
        self.session.watch_inputs(self.looking);
        if self.looking {
            let levels = self.session.input_levels();
            self.sockets.update(&levels, ctx.input(|i| i.time));
        } else {
            self.sockets.rest();
        }
    }

    /// The Inputs window, and what was asked in it.
    fn show_inputs(&mut self, ui: &mut egui::Ui, intents: &mut Vec<Intent>) {
        if !self.sockets.open {
            return;
        }
        let doc = self.session.document();
        let plan = self.session.record_plan();
        let users: Vec<(TrackId, String, Vec<u32>, bool)> = (doc.tracks.iter())
            .filter(|t| t.kind == TrackKind::Audio)
            .filter(|t| t.arm || plan.track_inputs.contains_key(&t.id))
            .map(|t| (t.id, t.name.clone(), plan.sockets_for(t.id).to_vec(), t.arm))
            .collect();
        let selected = self.selected_audio().len();
        let tuned = match self.sockets.tuning {
            Some(channel) => {
                let now = ui.input(|i| i.time);
                self.tuner.listen(&self.session, channel, now)
            }
            None => None,
        };
        let device = self.session.device();
        let name = device.and_then(|d| d.input_label()).map(str::to_string);
        let late_ms = self.inputs().late_ms;
        let names = name
            .as_deref()
            .map_or(Vec::new(), |n| self.settings.names_of(n).to_vec());
        let ports = device.map_or(Vec::new(), |d| d.input_ports.clone());
        let trims = name
            .as_deref()
            .map_or(Vec::new(), |n| self.settings.trims_of(n).to_vec());
        let record_trims = self.settings.record_trims;
        let asked = crate::inputs::Window {
            sockets: &mut self.sockets,
            device: name.as_deref(),
            names: &names,
            ports: &ports,
            trims: (&trims, record_trims),
            users: &users,
            selected,
            late_ms,
            tuned,
        }
        .show(ui);
        for one in asked {
            use crate::inputs::Asked;
            match one {
                Asked::Name(channel, text) => {
                    if let Some(device) = &name {
                        if self.settings.name_input(device, channel, &text) {
                            self.save_settings();
                            self.status = match text.trim() {
                                "" => format!("Input {} has no name now", channel + 1),
                                text => format!(
                                    "Input {} is called {text} on this machine",
                                    channel + 1
                                ),
                            };
                        }
                    }
                }
                Asked::Trim(channel, db) => {
                    if let Some(device) = &name {
                        if self.settings.trim_input(device, channel, db) {
                            self.save_settings();
                            self.status = format!(
                                "Input {} is heard {db:+.1} dB{}",
                                channel + 1,
                                match self.settings.record_trims {
                                    true => ", and recorded so",
                                    false => "; takes are as they come in",
                                }
                            );
                        }
                    }
                }
                Asked::RecordTrims(on) => {
                    self.settings.record_trims = on;
                    self.save_settings();
                    self.status = match on {
                        true => "The sockets' trims are in the takes from now on".into(),
                        false => "Takes are recorded as they come in; trims are only heard".into(),
                    };
                }
                Asked::Track(channels) => self.track_for_input(channels),
                Asked::Spread(first) => self.deal_inputs(Some(first)),
                Asked::Reset => {
                    self.sockets.reset();
                    self.meters.reset_all();
                }
                Asked::Tune(channel) => {
                    self.sockets.tuning = channel;
                    self.tuner.forget();
                }
                Asked::Device => intents.push(Intent::act("audio.settings")),
                Asked::Close => {
                    self.sockets.open = false;
                    self.sockets.tuning = None;
                }
            }
        }
    }

    /// The selected audio tracks, in the order they are in.
    fn selected_audio(&self) -> Vec<TrackId> {
        let selection = self.driver.edit.selection.tracks();
        (self.session.document().tracks.iter())
            .filter(|t| t.kind == TrackKind::Audio && selection.contains(t.id))
            .map(|t| t.id)
            .collect()
    }

    /// A new audio track that records from these inputs, armed and selected:
    /// the socket was seen to have the guitar in it, and this is the one click
    /// from there to recording it.
    fn track_for_input(&mut self, channels: Vec<u32>) {
        let id = self.session.ids().track();
        let names = &self.called;
        let name = match channels
            .first()
            .and_then(|c| crate::inputs::name(names, *c))
        {
            Some(name) => name.to_string(),
            None => format!("In {}", crate::device::channel_label(&channels)),
        };
        self.session
            .add_track_recording(id, name.clone(), channels.clone());
        self.driver.edit.selection.select_track(id);
        self.status = format!(
            "{name}: a new track, armed, recording from input {}",
            crate::device::channel_label(&channels)
        );
    }

    /// The tuner, on this socket: from a strip, where the socket is the one
    /// the strip's track records from.
    pub fn tune(&mut self, socket: u32) {
        self.sockets.open = true;
        self.sockets.tuning = Some(socket);
        self.tuner.forget();
        self.status = match (
            self.session.device(),
            self.session.memory_seconds().1 <= 0.0,
        ) {
            (None, _) => "The tuner needs an audio device with an input: see Audio Device…".into(),
            (Some(_), true) => {
                "The tuner listens to what is remembered: set Remember in Audio Device above 0"
                    .into()
            }
            (Some(_), false) => format!(
                "Tuner on input {}",
                crate::inputs::label(&self.called, &[socket])
            ),
        };
    }

    /// Give the selected audio tracks an input each, in order, from `first`
    /// or from the first of them's own: eight tracks for eight microphones in
    /// one go. A track that records a pair is given the next pair.
    pub fn deal_inputs(&mut self, first: Option<u32>) {
        let tracks = self.selected_audio();
        if tracks.is_empty() {
            self.status =
                "Select audio tracks first: each selected one is given the next input".into();
            return;
        }
        let plan = self.session.record_plan();
        let width = self.session.device().map_or(0, |d| d.input_channels) as u32;
        let mut next =
            first.unwrap_or_else(|| plan.sockets_for(tracks[0]).first().copied().unwrap_or(0));
        let from = next;
        let mut dealt = Vec::new();
        for &track in &tracks {
            let wide = plan.sockets_for(track).len().clamp(1, 2) as u32;
            // Past the last socket there is nothing to give.
            if width > 0 && next + wide > width {
                break;
            }
            dealt.push((track, (next..next + wide).collect::<Vec<u32>>()));
            next += wide;
        }
        let n = dealt.len();
        for (track, channels) in dealt {
            self.session.set_track_input(track, Some(channels));
        }
        self.status = match n == tracks.len() {
            true => format!("{n} track(s) record from inputs {}–{next}", from + 1),
            false => format!(
                "{n} of {} tracks given an input: the device has {width}",
                tracks.len()
            ),
        };
    }

    /// Record only over the selected clips, or with none selected over the
    /// loop; asked again, everywhere as before.
    pub fn toggle_punch(&mut self) {
        if self.session.record_plan().punch.is_some() {
            self.session.set_punch(None);
            self.status = "Punch off: a pass records for as long as Record is on".into();
            return;
        }
        let doc = self.session.document();
        let selection = &self.driver.edit.selection;
        let mut spans = Vec::new();
        for t in &doc.tracks {
            let midi = t.clips.iter().map(|c| (c.id, c.start, c.len));
            let audio = t.audio_clips.iter().map(|c| (c.id, c.start, c.len));
            spans.extend(
                midi.chain(audio)
                    .filter(|c| selection.clips().contains(c.0))
                    .map(|c| (c.1, c.1 + c.2)),
            );
        }
        let over = match (
            spans.iter().map(|s| s.0).min(),
            spans.iter().map(|s| s.1).max(),
        ) {
            (Some(from), Some(until)) => Some((from, until, "the selected clips")),
            _ => doc
                .loop_region
                .map(|(from, until)| (from, until, "the loop")),
        };
        let Some((from, until, what)) = over else {
            self.status = "Select the clips to record over, or set a loop, and ask again".into();
            return;
        };
        self.session.set_punch(Some((from, until)));
        self.status = format!(
            "Punch: a pass records over {what} only, {}. Start before it for a run-up",
            crate::punch::stretch(&self.session.document().tempo, (from, until)),
        );
    }

    /// Put what was played before Record was pressed on the timeline.
    pub fn keep_played(&mut self) {
        match self.session.capture_played(None) {
            Ok((made, _)) => {
                let what = match (made.tracks.len(), made.notes) {
                    (0, Some((_, n))) => format!("{n} note(s)"),
                    (n, None) => format!("{n} track(s) of audio"),
                    (n, Some((_, notes))) => format!("{n} track(s) of audio and {notes} note(s)"),
                };
                self.status = format!(
                    "Kept the last {:.1} s: {what}, {}. Undo takes it away",
                    made.seconds,
                    match made.along {
                        true => "where it was played",
                        false => "at the playhead",
                    }
                );
            }
            Err(why) => self.status = why,
        }
    }

    /// Keep this project's input choices in this machine's settings, and give
    /// a project its choices back when it is opened.
    ///
    /// **Mirrored, not saved at the moment of choosing**: a choice is also
    /// dropped when its track is removed, and a project saved under a new name
    /// takes its choices with it. Comparing the session's plan with the stored
    /// entry every frame covers all of that with one rule; it is a map of a
    /// handful of entries, and the file is written only when they differ.
    ///
    /// The restore must come first. The plan of a project just opened is empty
    /// (the session drops the last project's choices), and mirroring that
    /// would erase what was being restored.
    fn keep_track_inputs(&mut self) {
        let documents = self.session.documents();
        let Some(path) = self.session.path().map(Path::to_path_buf) else {
            self.documents_seen = documents;
            return;
        };
        if documents != self.documents_seen {
            self.documents_seen = documents;
            for (track, channels) in self.settings.track_inputs(&path) {
                // Only onto an audio track that is there: an entry written
                // before a track was removed must not land on whatever now
                // has its number.
                let audio = self
                    .session
                    .document()
                    .track(track)
                    .is_some_and(|t| t.kind == TrackKind::Audio);
                if audio {
                    self.session.set_track_input(track, Some(channels));
                }
            }
            for (track, hear) in self.settings.track_monitor(&path) {
                let audio = self
                    .session
                    .document()
                    .track(track)
                    .is_some_and(|t| t.kind == TrackKind::Audio);
                // A way of hearing this build does not know is none chosen.
                if let (true, Some(hear)) = (audio, Monitoring::from_key(&hear)) {
                    self.session.set_track_monitoring(track, Some(hear));
                }
            }
        }
        let plan = self.session.record_plan().track_inputs.clone();
        let hear: BTreeMap<TrackId, String> = (self.session.record_plan().track_monitor.iter())
            .map(|(track, hear)| (*track, hear.key().to_string()))
            .collect();
        let inputs = self.settings.keep_track_inputs(&path, &plan);
        if self.settings.keep_track_monitor(&path, &hear) || inputs {
            self.save_settings();
        }
    }

    /// Draw the file browser, if one is open, and turn what it chose into the
    /// action that was waiting for it.
    fn pick_file(&mut self, ui: &mut Ui) -> Vec<Intent> {
        let Some(mut files) = self.files.take() else {
            return Vec::new();
        };
        match files.show(ui) {
            Chose::Nothing => {
                self.files = Some(files);
                Vec::new()
            }
            Chose::Cancelled => {
                // Whatever this was the first half of is off too: a cancelled
                // save must not be followed by the close it was for.
                self.stay();
                self.status = "cancelled".into();
                Vec::new()
            }
            Chose::Path(path) if files.setting.is_some() => {
                let which = files.setting.expect("matched");
                self.status = format!("{} folder: {}", which.name(), path.display());
                self.settings.folders.set(which, Some(path));
                self.save_settings();
                Vec::new()
            }
            Chose::Path(path) if files.unpack.is_some() => {
                let bank = files.unpack.take().expect("matched");
                match applause_session::banks::Unpacking::begin(&bank, &path) {
                    Ok(begun) => self.samples_out = Some(begun),
                    Err(why) => self.status = why,
                }
                Vec::new()
            }
            Chose::Path(path) if files.cover => {
                self.settings.export.cover = Some(path);
                self.save_settings();
                Vec::new()
            }
            Chose::Path(path) if files.export.is_some() => {
                let mut export = files.export.take().expect("matched");
                export.to = path;
                if let Err(why) = self.session.begin_export(export) {
                    self.export.came = Some(Err(why));
                }
                Vec::new()
            }
            Chose::Path(path) if files.sound.is_some() => {
                let processor = files.sound.expect("matched");
                vec![Intent::LoadSound(processor, Some(path))]
            }
            Chose::Path(chosen) if files.ask.is_some() => {
                let mut request = files.ask.clone().expect("matched");
                if let Request::LoadTable { path, .. } | Request::SaveTable { path, .. } =
                    &mut request
                {
                    *path = chosen;
                }
                vec![Intent::Ask(request)]
            }
            Chose::Many(paths) => {
                let lines: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
                let text = Value::Text(lines.join("\n"));
                vec![Intent::Action(files.action.clone(), Some(text))]
            }
            Chose::Path(path) => {
                let text = path.to_string_lossy().into_owned();
                let intent = Intent::Action(files.action.clone(), Some(Value::Text(text)));
                // The second half of "save, then close", if there is one. Run
                // now rather than queued, so it sees the session the save left
                // behind, and only if the work is safe.
                if let Some(then) = files.then.take() {
                    self.dispatch(vec![intent]);
                    if !self.hold(then.clone(), false) && !self.session.is_dirty() {
                        self.perform(then, ui.ctx());
                    }
                    return Vec::new();
                }
                vec![intent]
            }
        }
    }

    /// Draw the unsaved-changes question, if something is waiting on it.
    fn ask_guard(&mut self, ui: &mut Ui) {
        let Some(pending) = self.guard.clone() else {
            return;
        };
        let name = self.project_name();
        match guard::show(ui, &name, &pending) {
            Answer::Waiting => {}
            Answer::Cancel => {
                self.guard = None;
                self.stay();
                self.status = "cancelled".into();
            }
            Answer::Discard => {
                self.guard = None;
                if pending == Pending::Quit {
                    self.give_up_the_front();
                }
                if !self.hold(pending.clone(), true) {
                    self.perform(pending, ui.ctx());
                }
            }
            Answer::Save => {
                self.guard = None;
                match self.unsaved() {
                    // Never saved anywhere: ask where, and carry what was
                    // pending through the browser.
                    true => match self.picking_for("project.save-as") {
                        Some(p) => self.browse("project.save-as", p, Some(pending)),
                        None => self.status = "Save As is not available".into(),
                    },
                    // It goes on once the work is safe. If the save fails it
                    // does not: see `heed`.
                    false => {
                        self.save_now();
                        self.hold(pending, false);
                    }
                }
            }
        }
    }

    /// Put the project's name in the title bar, with a dot when it has
    /// unsaved changes. Sent only when it changes.
    fn title(&mut self, ctx: &egui::Context) {
        let want = self.window_title();
        if self.titled != want {
            self.titled = want.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(want));
        }
    }

    /// Stand in front of the close button while there is unsaved work.
    ///
    /// The close is *cancelled* and a question is put up instead; answering it
    /// sends the close again with [`Self::leaving`] set, which is what stops
    /// this cancelling its own answer.
    fn hold_the_door(&mut self, ctx: &egui::Context) {
        if self.leaving || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        self.stay();
        if self.ask_before_leaving() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else {
            self.leaving = true;
        }
    }

    /// Begin to save over the project's own path.
    fn save_now(&mut self) {
        self.session.finish_recording();
        if let Some(done) = self.run("project.save", None) {
            self.absorb(done);
        }
    }

    /// Build the [`Ctx`] an action reads, hand it to `f`, and throw it away.
    ///
    /// Which way one of this window's own switches is thrown, or `None` for a
    /// verb of its that is not one ("Zoom In") and for everything that is not
    /// its at all.
    ///
    /// The other half of [`applause_edit::action::Action::on`]: that answers
    /// for switches over the session, this for the ones whose state is a field
    /// here. Where several verbs choose between alternatives — the three
    /// layouts, the roll's four tools — the one in force is the one that is on.
    pub fn own_switch(&self, id: &str) -> Option<bool> {
        // A switch over the selected tracks answers for the first of them,
        // which is the one that decides what the verb does.
        let lead_in = |set: &BTreeSet<TrackId>| {
            let sel = &self.driver.edit.selection;
            let first = sel.tracks().sorted().next().or(sel.strip());
            first.is_some_and(|t| set.contains(&t))
        };
        Some(match id {
            "view.toggle-follow" => self.follow,
            "view.toggle-mixer" => self.mixer,
            "view.toggle-routing" => self.routing,
            "view.toggle-graph" => self.graphing.open,
            "view.detach-graph" => self.graphing.open && self.graphing.detached,
            "view.toggle-locations" => self.locations,
            "view.toggle-history" => self.history.open,
            "view.toggle-visualiser" => self.visualising.open,
            "view.detach-visualiser" => self.visualising.open && self.visualising.detached,
            "visualiser.freeze" => self.visualiser.frozen,
            "view.toggle-sidebar" => self.sidebar.open,
            "view.detach-loop" => self.sidebar.loops.detached,
            "view.toggle-autoplay" => self.settings.browsers.autoplay,
            "view.detach-mixer" => self.mixer_detached,
            "view.toggle-looper" => self.looper.open,
            "view.toggle-modulation" => self.modulation,
            "view.toggle-notepad" => self.notepad.open,
            "view.toggle-prompter" => self.notepad.open && self.notepad.prompter.on,
            "view.detach-looper" => self.looper.open && self.looper.detached,
            "view.detach-piano" => self.roll_detached,
            "view.toggle-tempo" => self.tempo_lane,
            "view.toggle-sections" => self.sections_lane,
            "view.toggle-harmony" => self.settings.harmony.lane,
            "view.toggle-overview" => self.settings.overview,
            "view.toggle-seconds" => self.settings.even_in_seconds,
            "audio.projects-in-tabs" => self.settings.open_in_tabs,
            "audio.random-colours" => self.settings.colour_new_tracks,
            "audio.knobs-in-columns" => self.settings.plugin_columns,
            "audio.keys-in-windows" => self.settings.window_keys,
            "audio.strips-over-windows" => self.settings.plugin_strip,
            "roll.follow-harmony" => self.settings.harmony.follows(self.session.prefs()),
            "roll.toggle-chords" => self.settings.roll_tools.chords,
            "roll.toggle-highlight" => self.settings.roll_tools.highlight,
            "roll.toggle-hear" => self.settings.roll_tools.hear,
            "roll.toggle-sounds" => self.settings.roll_tools.sounds,
            "roll.toggle-step" => self.step.on,
            "view.toggle-keyboard" => self.playing.on,
            "roll.snap-to-lines" => self.settings.roll_tools.snap_to == SnapTo::Lines,
            // Three positions and four: not switches.
            "roll.cycle-hold" | "roll.cycle-colour" | "roll.zoom-selection" | "roll.cycle-fold" => {
                return None
            }
            "roll.toggle-behind" => !self.behind.tracks.is_empty(),
            id if id.starts_with("roll.shape-") => return None,
            "view.toggle-automation" => lead_in(&self.open),
            id if id.starts_with("automation.tool-") => self.lanes.tool.verb() == id,
            "view.toggle-takes" => lead_in(&self.takes_open),
            "view.toggle-inline" => {
                lead_in(&self.note_rows.keys().copied().collect())
            }
            "view.toggle-knife" => self.knife,
            "view.toggle-range" => self.range,
            "view.toggle-timing" => self.timing,
            "view.toggle-levels" => self.volume_lines,
            "view.editor-arrange" => self.layout == Layout::Arrange,
            "view.editor-split" | "view.toggle-split" => self.layout == Layout::Split,
            "view.editor-piano" => self.layout == Layout::Piano,
            _ if self.sheet_switch(id).is_some() => return self.sheet_switch(id),
            "audio.toggle-monitor" => self.session.record_plan().monitor,
            "transport.toggle-punch" => self.session.record_plan().punch.is_some(),
            "audio.inputs" => self.sockets.open && self.sockets.tuning.is_none(),
            "audio.tuner" => self.sockets.open && self.sockets.tuning.is_some(),
            _ => {
                let tool = id.strip_prefix("roll.tool-")?;
                self.settings.roll_tools.tool.name().to_lowercase() == tool
            }
        })
    }

    /// Every one of this window's switches and which way it is — what
    /// [`command_bar::Switches`] is handed.
    fn own_switches(&self) -> Vec<(&'static str, bool)> {
        verbs::VERBS
            .iter()
            .filter_map(|(id, _)| self.own_switch(id).map(|on| (*id, on)))
            .collect()
    }

    /// Which way a switch is thrown, whoever keeps its state; `None` for an
    /// action that is not one.
    pub fn switch(&mut self, id: &str) -> Option<bool> {
        let own = self.own_switches();
        let switches = command_bar::Switches { own: &own };
        self.with_ctx(|registry, _, ctx| switches.of(registry.get(id)?, ctx))
    }

    /// Whether an action could run now — what a menu greys a row by.
    pub fn can(&mut self, id: &str) -> bool {
        self.with_ctx(|registry, _, ctx| registry.get(id).is_some_and(|a| (a.enabled)(ctx)))
    }

    /// The palette and the menu bar need a `Ctx` only to ask `enabled`, but a
    /// `Ctx` holds an id allocator, so it gets a copy that is discarded.
    /// Anything that creates something goes through [`Driver::run`], which
    /// writes its allocator back.
    fn with_ctx<R>(&mut self, f: impl FnOnce(&Registry, &Keymap, &Ctx) -> R) -> R {
        let mut ids = self.session.ids().clone();
        let ctx = Ctx {
            edit: &self.driver.edit,
            doc: self.session.document(),
            transient: *self.session.transient(),
            prefs: self.session.prefs().clone(),
            going: self.session.going(),
            value: None,
            ids: &mut ids,
            sample_rate: (self.session.document()).rate(self.session.config().sample_rate as u32),
            entropy: 0,
            from: self.driver.copied_elsewhere(&self.session),
            offers: Some(self.session.offers()),
        };
        f(&self.driver.registry, &self.keymap, &ctx)
    }

    /// This frame's keys, as intents. Three rules, in order:
    ///
    /// 1. **Ctrl+P opens the palette**, even while something else has focus —
    ///    it is how you get *out* of not knowing what a key does.
    /// 2. **A key is handled once.** While a text field, a dialog or a
    ///    shortcut capture has the keyboard, the keymap stands down — see
    ///    [`Self::keys_held`].
    /// 3. **A shortcut on a verb that takes a value opens its prompt**, via
    ///    [`Self::dispatch`].
    fn keyboard(&mut self, ctx: &egui::Context) -> Vec<Intent> {
        keys::abandon_drag(ctx);
        self.keep_focus();
        // A fader, or an end of the loop, changes the song as it is dragged:
        // let go of with Escape it goes back to where it was.
        let (pressed, down) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_down()));
        let depth = self.session.history().depth().0;
        if pressed || !down {
            self.depth_at_press = depth;
        } else if keys::abandoned(ctx) {
            let rolling = self.session.transient().playing && self.session.transient().recording;
            let back = depth.saturating_sub(self.depth_at_press);
            self.depth_at_press = depth - back;
            let undo = if rolling { 0 } else { back };
            return (0..undo).map(|_| Intent::act("edit.undo")).collect();
        }
        let palette_key = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::P));
        if palette_key {
            self.palette.toggle();
            return Vec::new();
        }

        // Escape with a menu open shuts the menu, and is not for the editor behind
        // it as well.
        if egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Vec::new();
        }

        // Escape gets out of MIDI learn. Consumed here, and only while learn is
        // waiting, rather than bound in the keymap where it would shadow
        // everything else that wants Escape.
        if self.driver.learn.armed.is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return vec![Intent::Learn(None)];
        }

        if self.looper.teaching.is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return vec![Intent::Looper(crate::looper::Ask::Teach(None))];
        }

        let held = self.keys_held(ctx);
        // The browser's own keys, while it has them — and Escape, which stops
        // what is being previewed before it means anything else.
        let free = matches!(held, keys::Held::Free);
        let now = self.session.previewing();
        let said = self.sidebar.keys(ctx, now.as_ref(), free);
        if !said.is_empty() {
            return said;
        }
        self.faces.keys(ctx, free);
        let focus = self.driver.edit.focus;
        // A selection of automation has the arrow keys while it is what the
        // arrangement would edit.
        let mut over = self.sheet_keys().to_vec();
        let sel = &self.driver.edit.selection;
        let points = sel.point_count() > 0 || sel.range().is_some();
        if points && sel.clips().is_empty() && focus.scope() == applause_edit::Scope::Arrange {
            over.push(applause_edit::keymap::Where::Points);
        }
        // A reshaping panel has Enter and Escape while it is open.
        if free && crate::piano::shape::keys(ctx) {
            return Vec::new();
        }
        // Notes typed into the roll have the letters before any shortcut.
        if free {
            if let Some(said) = self.step_keys(ctx) {
                return said;
            }
        }
        // So has the piano the letters are: what is not a key of it goes on to
        // the shortcuts.
        self.play_keys(ctx, free);
        let ids = keys::actions(ctx, &self.keymap, &over, focus, held);
        if !ids.is_empty() {
            keys::spent(ctx);
        }
        // A key about a grid shows what it did, and what else there is.
        if let Some(of) = ids.iter().find_map(|id| crate::grids::changed_by(id)) {
            self.grid_panel.raise(ctx, of);
        }

        // With no notes to move by a bar, those keys are what they are
        // everywhere else.
        let none = self.driver.edit.selection.note_count() == 0;
        let meant = |id: String| match id.as_str() {
            "note.bar-right" if none => "marker.go-to-next".into(),
            "note.bar-left" if none => "marker.go-to-previous".into(),
            _ => id,
        };
        // `dispatch` decides between running each one and prompting for it.
        ids.into_iter().map(|id| Intent::Action(meant(id), None)).collect()
    }

    /// Who besides the keymap has the keyboard this frame.
    ///
    /// Everything that reads its own keys is listed here, because the keymap
    /// runs before any of them is drawn and cannot see them take a key: a text
    /// field (the palette is one), the file browser and the plugin picker
    /// (Enter, Escape, the arrows), the unsaved-changes question, and the
    /// Preferences window waiting for a chord to bind. The device dialog, the
    /// plugin manager and the Preferences window itself are windows rather
    /// than questions, so they take only the Escape that closes them.
    pub fn keys_held(&self, ctx: &egui::Context) -> keys::Held {
        if keys::Typing::anywhere(ctx, self.palette.is_typing())
            || self.typed_last_frame
            || self.files.is_some()
            || self.browsing.is_some()
            || self.guard.is_some()
            || self.held.is_some()
            || self.session.exporting().is_some()
            || self.prefs_ui.is_capturing()
            || self.recent.open
            || self.picking.is_some()
        {
            keys::Held::All
        } else if self.device.open || self.manager.open || self.prefs_ui.open {
            keys::Held::Escape
        } else {
            keys::Held::Free
        }
    }

    /// Show the automation of any track that has just gained a lane, so a new
    /// lane is never hidden. Called from both places events arrive:
    /// [`Self::absorb`], for what this client asked for, and `frame`'s poll,
    /// for what the audio thread brought back (a recorded wheel arrives as a
    /// lane).
    fn reveal_lanes(&mut self, events: &[applause_model::document::Event]) {
        use applause_model::automation::AutomationEvent;
        use applause_model::document::Event;
        for e in events {
            if let Event::Automation(AutomationEvent::LaneAdded { track, .. }) = e {
                self.open.insert(*track);
            }
        }
    }

    /// Bring the lane that an edit just made into view.
    fn seek_lane(&mut self, events: &[applause_model::document::Event]) {
        use applause_model::automation::AutomationEvent;
        use applause_model::document::Event;
        let added = events.iter().find_map(|e| match e {
            Event::Automation(AutomationEvent::LaneAdded { lane, .. }) => Some(*lane),
            _ => None,
        });
        if added.is_some() {
            self.lanes.sought = added;
        }
    }

    /// The keyboard is with something that is on screen. What had it may have
    /// been closed or covered since, and a key would then change what nobody
    /// can see: notes picked in a roll that is shut, or the whole arrangement
    /// from under a full-size one.
    pub(super) fn keep_focus(&mut self) {
        let focus = self.driver.edit.focus;
        let roll = matches!(self.layout, Layout::Split | Layout::Piano)
            || self.roll_detached
            || self.note_rows.contains_key(&focus.piano().map_or(TrackId::MASTER, |t| t.track))
            || self.sheet_showing();
        let covered = match self.layout {
            Layout::Piano => !self.roll_detached,
            Layout::Score => true,
            Layout::Arrange | Layout::Split => false,
        };
        let open = |app: &Self| app.piano_target().map(Focus::Piano);
        let shown = |app: &Self| app.shown_targets().first().copied().map(Focus::Piano);
        // Where the roll is, a recording's notes may be.
        let sung = roll && self.note_rows.is_empty() && self.voice_target().is_some();
        let behind = |app: &Self| match covered {
            true if sung => Focus::Panel(voice_roll::PANEL),
            true => (open(app).or(shown(app))).unwrap_or(Focus::Panel(EMPTY_ROLL)),
            false => Focus::Arrange,
        };
        let to = match focus {
            Focus::Piano(_) if !roll || sung => behind(self),
            // Notes open on the timeline are on screen whatever else is.
            Focus::Piano(t) if self.in_row(t) => focus,
            Focus::Piano(t) => match self.piano_targets().contains(&t) || self.in_kit_shown(t) {
                true => focus,
                false => open(self).unwrap_or(behind(self)),
            },
            Focus::Arrange => behind(self),
            Focus::Panel(voice_roll::PANEL) if !sung => behind(self),
            Focus::Panel(EMPTY_ROLL) => behind(self),
            Focus::Mixer if !self.mixer => behind(self),
            _ => focus,
        };
        if to != focus {
            self.driver.edit.focus = to;
        }
    }

    /// Whether `t` is a clip of the drum kit a roll is showing, which is every
    /// track of it.
    fn in_kit_shown(&self, t: PianoTarget) -> bool {
        let kit = self.kits.shown(&self.session, t.track);
        self.clip_of(t).is_some()
            && kit.is_some_and(|k| {
                self.piano_targets().iter().any(|p| k.tracks().any(|id| id == p.track))
            })
    }

    /// Take in what an action did. The status line gets the action's message,
    /// and a refusal wins over it: a user who pressed a key that did nothing
    /// needs the reason more than the confirmation.
    fn absorb(&mut self, done: Done) {
        self.reveal_lanes(&done.events);
        self.seek_lane(&done.events);
        // The way a recording was last chosen to be stretched is that of the next one.
        if self.settings.keep_pitch != self.driver.edit.keep_pitch {
            self.settings.keep_pitch = self.driver.edit.keep_pitch;
            self.save_settings();
        }
        // A plugin editor is the one thing the edit layer resolves and cannot
        // perform: it names the processor and this opens a window.
        for id in done.open_gui.clone() {
            self.open_editor(id);
            self.pick_up(id);
        }
        if let Some(choose) = done.choose.clone() {
            match crate::banks::picker::Picker::new(choose) {
                Ok(picker) => self.picking = Some(picker),
                Err(why) => {
                    self.status = why;
                    return;
                }
            }
        }
        if let Some(first) = done.unavailable.first() {
            self.status = first.clone();
        } else if let Some(s) = done.status {
            self.status = s;
        } else if let Some(why) = done.rejected().first() {
            self.status = (*why).to_string();
        }
    }

    /// Say what a new track's colour is picked from, to whichever project is
    /// in front: whether there is one at all is this machine's preference.
    fn tell_colours(&mut self) {
        let from: &[_] = match self.settings.colour_new_tracks {
            true => applause_edit::actions::track::NEW_TRACKS,
            false => &[],
        };
        self.session.set_new_track_colours(from);
    }

    /// Put this machine's default instrument on a MIDI track that was just
    /// added. `track.add-midi` selects the track it made, which is how this
    /// finds it.
    fn fit_default_instrument(&mut self, events: &[applause_model::document::Event]) {
        use applause_model::document::Event;
        use applause_model::track::TrackEvent;
        let Some(plugin) = self.settings.default_instrument.clone() else {
            return;
        };
        let added: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                Event::Track(TrackEvent::Added {
                    id,
                    kind: TrackKind::Midi,
                    ..
                }) => Some(*id),
                _ => None,
            })
            .collect();
        let mut cmds = Vec::new();
        for track in added {
            // Only onto an empty slot: a preference must never overwrite
            // something a user put there.
            let empty = self
                .session
                .document()
                .track(track)
                .is_some_and(|t| t.instrument.is_none());
            if empty {
                cmds.push(
                    PluginCommand::Insert {
                        track,
                        slot: PluginSlot::Instrument,
                        id: self.session.ids().processor(),
                        plugin: plugin.clone(),
                    }
                    .into(),
                );
            }
        }
        // Part of the step that made the track, so one undo takes both.
        if !cmds.is_empty() {
            self.driver
                .amend(&mut self.session, Outcome::commands(cmds));
        }
    }

    /// **Be the application on this machine**: read its settings and presets,
    /// take up the user's hidden-plugin list, and keep takes and unpacked
    /// archives in its cache.
    ///
    /// **Called by `main`, not by `App::new`.** This is the one place the
    /// environment is asked where anything lives, so no test depends on the
    /// developer's config (a UI scale or a stray keybinding would change what
    /// a snapshot or a keystroke test sees) and none writes into their
    /// folders.
    ///
    /// Returns the reason if the settings could not be read; it is also put on
    /// the status line. A bad settings file costs you your preferences, not the
    /// DAW.
    pub fn adopt_machine(&mut self) -> Option<String> {
        self.session.adopt_machine();
        // Unpacked archives go where a recovery can still find them after a
        // reboot, in a folder no other window shares. Cleared in `on_exit`.
        let unpacking = applause_session::sources::unpack_dir();
        self.driver.set_work_dir(&unpacking);
        self.unpacking = Some(unpacking);
        self.presets = Some(crate::presets::Library::new(crate::presets::root()));
        self.snippets = Some(crate::presets::root().with_file_name("snippets"));
        let loops = crate::presets::root().with_file_name("loops");
        self.sidebar.loops.mine.keep_in(loops);
        let heard = applause_session::sources::cache_dir().join("heard");
        self.sidebar.shelves.ears.keep_in(heard);

        let said = ["LC_ALL", "LC_PAPER", "LANG"];
        let mut said = said.iter().filter_map(|v| std::env::var(v).ok());
        let place = said.find(|v| !v.is_empty()).unwrap_or_default();
        self.paper_here = crate::pdf::Paper::of(&place);

        let file = crate::settings::path();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let shown = crate::settings::shown(&file, home.as_deref());
        self.keep_settings_in(file, shown)
    }

    /// The song's key at `at`: the scale chosen for it, or else what its notes are in.
    fn song_key(&self, at: MusicalTime) -> Option<applause_model::prefs::Scale> {
        (self.session.prefs().scale).or_else(|| crate::harmony::key_at(&self.harmony.heard(), at))
    }

    /// Read this machine's settings from `file`, and write them back there
    /// whenever they change. `shown` is what the Preferences window calls the
    /// file — said by the caller, because a test's folder has a process id in
    /// its name and a picture of the window must not.
    ///
    /// Returns the reason if the file could not be read, as
    /// [`Self::adopt_machine`] does.
    pub fn keep_settings_in(&mut self, file: PathBuf, shown: impl Into<String>) -> Option<String> {
        let (settings, why) = crate::settings::Settings::load(&file);
        self.keymap = settings.keymap(&self.driver.registry);
        self.ctx_scale = Some(settings.scale);
        self.session.set_monitoring(settings.monitor_inputs);
        self.session.set_memory_seconds(settings.remember_secs);
        self.session.use_cores(settings.cores);
        self.session.set_song_previews(settings.song_previews);
        self.session.set_midi_clocks(settings.midi_clocks.clone());
        self.driver.surface.boxes.set(&settings.mixers);
        self.settings = settings;
        self.tell_colours();
        self.open_as_left();
        self.settings_shown = shown.into();
        self.settings_file = Some(file);
        if let Some(why) = &why {
            self.status = format!("preferences: {why}");
        } else if let unknown @ [_, ..] = &self.settings.bindings.unknown(&self.driver.registry)[..]
        {
            let names: Vec<_> = unknown
                .iter()
                .map(|b| format!("{} → {}", b.chord, b.action))
                .collect();
            self.status = format!(
                "shortcuts for actions this build does not have are ignored: {}",
                names.join(", ")
            );
        }
        why
    }

    /// Take what the Preferences window decided.
    ///
    /// The project's preferences become ordinary `Intent::Prefs` (not undoable,
    /// saved with the song). This machine's are written to disk immediately:
    /// there is no Apply button, because people close settings windows without
    /// pressing it. A failed write is reported, not fatal.
    fn apply_settings(&mut self, asked: crate::prefs_ui::Asked, intents: &mut Vec<Intent>) {
        intents.extend(asked.prefs.into_iter().map(Intent::Prefs));
        if let Some(care) = asked.resampling {
            let set = applause_model::clip::ClipCommand::SetResampling { care };
            intents.push(Intent::Command(vec![set.into()]));
        }
        if let Some(which) = asked.choose_folder {
            self.choose_folder(which);
        }
        intents.extend(asked.teach.map(|t| Intent::Looper(crate::looper::Ask::Teach(t))));
        match asked.apart {
            Some(crate::apart::Choice::Every(_)) => {
                intents.push(Intent::act("plugin.run-all-apart"));
            }
            Some(crate::apart::Choice::Drop(plugin)) => {
                self.session.set_plugin_apart(&plugin, false);
            }
            None => {}
        }
        let Some(settings) = asked.settings else {
            return;
        };

        // Applied through egui's zoom factor on the next frame; `App::scale`,
        // which plugin editor windows are told, follows from that.
        if settings.scale != self.settings.scale {
            self.ctx_scale = Some(settings.scale);
        }
        // Rebuilt rather than patched: the user's rows are appended to the
        // standard ones (see `Settings::keymap`), so dropping a row means
        // building the map again.
        self.keymap = settings.keymap(&self.driver.registry);
        self.session.set_song_previews(settings.song_previews);
        self.session.set_midi_clocks(settings.midi_clocks.clone());
        self.driver.surface.boxes.set(&settings.mixers);
        self.settings = settings;
        self.save_settings();
    }

    /// Hear armed tracks' inputs or not, now and at the next launch.
    fn monitor_inputs(&mut self, on: bool) {
        self.session.set_monitoring(on);
        // Every project open, not only the one in front: it is the machine's.
        self.monitor_parked(on);
        self.settings.monitor_inputs = on;
        self.save_settings();
    }

    /// Tell the session which open ports have a keyboard on them that bends every note by
    /// itself.
    fn tell_mpe(&mut self) {
        for port in self.session.midi_ports_open() {
            let told = self.settings.midi_mpe.iter().any(|p| crate::device::same_port(p, &port));
            self.session.tell_mpe(&port, told);
        }
    }

    /// Keep this machine's default MIDI inputs, and write them down.
    fn remember_midi(&mut self, ports: Vec<String>) {
        self.settings.midi_inputs = ports;
        self.tell_mpe();
        self.save_settings();
    }

    /// Write this machine's settings down, if they are this app's to write.
    fn save_settings(&mut self) {
        let Some(file) = &self.settings_file else {
            return;
        };
        if let Err(e) = self.settings.save(file) {
            self.status = format!("could not save preferences: {e}");
        }
    }

    /// Open whichever of this machine's default MIDI inputs are plugged in and
    /// not open yet — at launch, and every few seconds after while one is
    /// missing, so a keyboard switched on later is picked up without a trip
    /// to the device dialog. Returns the ports it opened.
    pub fn open_default_midi(&mut self) -> Vec<String> {
        use crate::device::same_port;
        let open = self.session.midi_ports_open();
        let missing: Vec<String> = self
            .settings
            .midi_inputs
            .iter()
            .filter(|p| !open.iter().any(|o| same_port(o, p)))
            .cloned()
            .collect();
        if missing.is_empty() {
            return Vec::new();
        }
        // By name without the ALSA numbers, which change between plug-ins.
        let present = applause_session::midi_ports();
        let mut opened = Vec::new();
        for want in missing {
            let Some(port) = present.iter().find(|p| same_port(p, &want)) else {
                continue;
            };
            match self.session.open_midi_port(port) {
                Ok(name) => opened.push(name.to_string()),
                Err(e) => eprintln!("MIDI in {port}: {e}"),
            }
        }
        if !opened.is_empty() {
            self.tell_mpe();
            self.status = format!("MIDI in: {}", opened.join(", "));
        }
        opened
    }

    /// [`App::open_default_midi`], at most every couple of seconds, and only
    /// in an app that owns this machine's settings.
    fn poll_default_midi(&mut self) {
        if self.settings_file.is_none() || self.settings.midi_inputs.is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        if self.midi_checked.is_some_and(|t| now - t < MIDI_RETRY) {
            return;
        }
        self.midi_checked = Some(now);
        self.open_default_midi();
    }

    /// A copy also puts a line of text on the system clipboard.
    ///
    /// Not for another program's sake: egui-winit turns Ctrl+V into a paste
    /// *event*, and sends none at all while the system clipboard is empty — so
    /// without something there, the first Ctrl+V after a copy does nothing.
    /// See [`keys::pressed`].
    fn copied(&mut self, id: &str) {
        use applause_edit::Clipboard;
        if !matches!(id, "edit.copy" | "edit.cut" | "automation.copy-points") {
            return;
        }
        self.os_clipboard = match &self.driver.edit.clipboard {
            Clipboard::Empty => None,
            Clipboard::Notes(v) => Some(format!("Applause: {} note(s)", v.len())),
            Clipboard::Clips(v) => Some(format!("Applause: {} clip(s)", v.len())),
            Clipboard::Points(v) => Some(format!("Applause: {} point(s)", v.points.len())),
            Clipboard::Tracks(v) => Some(format!("Applause: {} track(s)", v.len())),
        };
    }

    /// Perform one of this frontend's own verbs (see [`crate::verbs`]).
    /// Returns whether the id was one of ours, so a test can hold
    /// [`verbs::VERBS`] and this function to each other.
    pub fn perform_own(&mut self, id: &str) -> bool {
        let w = self.canvas_w.max(1.0);
        match id {
            "view.zoom-in" => self.view.zoom_around(w * 0.5, ZOOM_STEP),
            "view.zoom-out" => self.view.zoom_around(w * 0.5, 1.0 / ZOOM_STEP),
            "view.zoom-fit" => {
                let end = self.session.end().max(MusicalTime::note(4) * 4);
                self.view.fit(end, w);
            }
            "view.zoom-selection" => {
                let sel = applause_edit::ops::clips::of(
                    self.session.document(),
                    &self.driver.edit.selection,
                );
                let from = sel.iter().map(|r| r.start).min();
                let to = sel.iter().map(|r| r.end()).max();
                match self.driver.edit.selection.span().or(from.zip(to)) {
                    Some((from, to)) => self.view.fit_range(from, to, w),
                    None => self.status = "nothing selected to zoom to".into(),
                }
            }
            "view.taller-tracks" => {
                self.view.row_h =
                    (self.view.row_h + ROW_STEP).clamp(*ROW_RANGE.start(), *ROW_RANGE.end())
            }
            "view.shorter-tracks" => {
                self.view.row_h =
                    (self.view.row_h - ROW_STEP).clamp(*ROW_RANGE.start(), *ROW_RANGE.end())
            }
            "view.toggle-follow" => {
                self.follow = !self.follow;
                self.status = format!("Follow playhead {}", if self.follow { "on" } else { "off" });
            }
            "view.toggle-mixer" => {
                self.mixer = !self.mixer;
                if self.mixer {
                    self.dispatch(vec![Intent::cursor(applause_edit::action::Edit::Focus(
                        Focus::Mixer,
                    ))]);
                }
            }
            "view.toggle-routing" => self.routing = !self.routing,
            "view.toggle-modulation" => self.modulation = !self.modulation,
            "view.toggle-notepad" => self.notepad.open = !self.notepad.open,
            "view.toggle-prompter" | "lyrics.line-now" | "lyrics.clear-times" => self.perform_lyrics(id),
            "view.toggle-locations" => self.locations = !self.locations,
            "view.toggle-history" => self.history.open = !self.history.open,
            "view.toggle-sidebar" => {
                self.sidebar.open = !self.sidebar.open;
                // What is heard from a loop's own window goes on.
                if !self.sidebar.open && self.sidebar.loops.editing.is_none() {
                    self.session.stop_preview();
                }
            }
            "view.browse-loops" | "view.edit-loop" | "view.detach-loop" | "loops.hear"
            | "loops.insert" | "loops.insert-apart" | "loops.randomise" => {
                return self.perform_loops(id)
            }
            "view.browse-projects" | "view.browse-samples" | "view.browse-midi"
            | "view.browse-files" | "view.browse-plugins" => {
                let mut tabs = crate::sidebar::Tab::ALL.into_iter();
                if let Some((tab, _)) = tabs.find(|(tab, _)| tab.verb() == id) {
                    self.sidebar.open = true;
                    self.sidebar.turn_to(tab);
                    self.session.stop_preview();
                }
            }
            "clip.sounds-like-this" => self.sounds_like_this(),
            "view.browser-view" => {
                let browsers = &mut self.settings.browsers;
                let view = match self.sidebar.tab.shelf() {
                    _ if self.sidebar.tab == crate::sidebar::Tab::Loops => &mut browsers.loops.view,
                    Some(shelf) => &mut browsers.place_mut(shelf).view,
                    None => &mut browsers.files.view,
                };
                *view = view.next();
                self.save_settings();
            }
            "view.toggle-autoplay" => {
                let on = &mut self.settings.browsers.autoplay;
                *on = !*on;
                self.status = format!("Autoplay {}", if *on { "on" } else { "off" });
                self.save_settings();
            }
            "view.stop-preview" => self.session.stop_preview(),
            "view.close-plugin-windows" => {
                let mut open = self.showing_editors();
                open.sort_unstable();
                open.dedup();
                for &processor in &open {
                    self.close_editor(processor);
                }
                self.editors.clear();
                self.trying.clear();
                self.status = match open.len() {
                    0 => "No plugin windows are open".into(),
                    1 => "Closed 1 plugin window".into(),
                    n => format!("Closed {n} plugin windows"),
                };
            }
            "view.toggle-graph" | "view.detach-graph" | "graph.track" => {
                return self.perform_graph(id)
            }
            "view.toggle-visualiser"
            | "view.detach-visualiser"
            | "visualiser.track"
            | "visualiser.freeze"
            | "visualiser.render"
            | "visualiser.sample"
            | "visualiser.sample-loop" => return self.perform_visualiser(id),
            "view.toggle-looper" | "view.detach-looper" => return self.perform_looper(id),
            "view.detach-mixer" => {
                self.mixer_detached = !self.mixer_detached;
                // Detaching a hidden mixer means wanting to see it.
                self.mixer |= self.mixer_detached;
            }
            "view.detach-piano" => self.roll_detached = !self.roll_detached,
            "audio.preferences" => {
                self.prefs_ui.open = !self.prefs_ui.open || self.prefs_ui.only_shortcuts;
                self.prefs_ui.only_shortcuts = false;
            }
            "audio.shortcuts" => {
                self.prefs_ui.open = true;
                self.prefs_ui.only_shortcuts = true;
                self.prefs_ui.fresh = true;
            }
            "project.recent" => self.recent.toggle(),
            "project.chord-sheet" => self.chart.open = !self.chart.open,
            "section.make-song" => {
                let span = self.driver.edit.selection.span();
                self.form.toggle(self.session.document(), span);
            }
            "project.export-audio" => {
                let selected = self.driver.edit.selection.span().is_some();
                self.export.toggle(self.session.document(), selected);
            }
            "project.export-sounds" => {
                let clips = !self.driver.edit.selection.clips().is_empty();
                self.export.open_for_sounds(&mut self.settings.export, clips);
            }
            "project.new-tab" => {
                self.new_tab();
            }
            "project.close-tab" => self.close_tab(self.front()),
            "view.next-tab" => self.step_tab(1),
            "view.previous-tab" => self.step_tab(-1),
            "view.split-right" => self.split(panes::Along::Across),
            "view.split-down" => self.split(panes::Along::Down),
            "view.close-split" => self.tabs.split = None,
            "audio.plugins" => self.manager.open = !self.manager.open,
            "audio.settings" => {
                self.device.open = !self.device.open;
                // Adopted every time it opens, not once: the request may have
                // changed since, and a dialog that proposed reverting it would
                // undo things by being looked at.
                if self.device.open {
                    let inputs = self.session.record_plan().inputs.clone();
                    self.device.adopt(self.session.device_request(), &inputs);
                }
            }
            "audio.inputs" => {
                self.sockets.open = !self.sockets.open;
                self.sockets.tuning = None;
            }
            "audio.tuner" => {
                // On the input of the track in hand, if it has one.
                let plan = self.session.record_plan();
                let doc = self.session.document();
                let selected = self.selected_audio();
                let track = selected.first().copied().or_else(|| {
                    let armed =
                        |t: &&applause_model::track::Track| t.arm && t.kind == TrackKind::Audio;
                    doc.tracks.iter().find(armed).map(|t| t.id)
                });
                let channel = track
                    .and_then(|t| plan.sockets_for(t).first().copied())
                    .or_else(|| plan.inputs.first().copied())
                    .unwrap_or(0);
                let showing = self.sockets.open && self.sockets.tuning.is_some();
                self.sockets.open = !showing;
                self.sockets.tuning = (!showing).then_some(channel);
                self.tuner.forget();
                if !showing && self.session.memory_seconds().1 <= 0.0 {
                    self.status = match self.session.device() {
                        None => "The tuner needs an audio device with an input: see Audio Device…".into(),
                        Some(_) => "The tuner listens to what is remembered: set Remember in Audio Device above 0".into(),
                    };
                }
            }
            "audio.deal-inputs" => self.deal_inputs(None),
            "audio.cycle-monitor" => {
                let Some(&track) = self.selected_audio().first() else {
                    self.status = "Select an audio track first".into();
                    return true;
                };
                let now = self.session.record_plan().monitoring_for(track);
                let at = Monitoring::ALL.iter().position(|m| *m == now).unwrap_or(0);
                let next = Monitoring::ALL[(at + 1) % Monitoring::ALL.len()];
                self.set_track_monitor(track, Some(next));
            }
            "transport.keep-played" => self.keep_played(),
            "transport.toggle-punch" => self.toggle_punch(),
            "transport.clear-clip" => {
                self.status = match self.take_clipped.tracks.is_empty() {
                    true => "No input has clipped during a take".into(),
                    false => "The take's clip light is out".into(),
                };
                self.take_clipped.tracks.clear();
            }
            "audio.toggle-monitor" => {
                let on = !self.session.record_plan().monitor;
                self.monitor_inputs(on);
                self.status = format!("Input monitoring {}", if on { "on" } else { "off" });
            }
            "view.toggle-automation" => self.toggle_automation(),
            "automation.pick" => self.pick_automation(),
            "automation.automate-touched" => self.automate_touched(),
            "modulation.move-touched" => self.move_touched(),
            "automation.follow-sound" => self.follow_sound(None),
            id if id.starts_with("automation.tool-") => {
                use crate::auto::Tool;
                use applause_edit::ops::shapes::Shape;
                if let Some(tool) = Tool::ALL.into_iter().find(|t| t.verb() == id) {
                    // Asked for again while it is in hand, the Shape tool
                    // takes up the next shape: one key walks through them.
                    if tool == Tool::Shape && self.lanes.tool == Tool::Shape {
                        let at = Shape::ALL.iter().position(|s| *s == self.lanes.shape);
                        self.lanes.shape = Shape::ALL[(at.unwrap_or(0) + 1) % Shape::ALL.len()];
                    }
                    self.lanes.tool = tool;
                    self.status = match tool {
                        Tool::Shape => format!(
                            "Lane tool: Shape — {}, every {}",
                            self.lanes.shape.name(),
                            self.lanes.rate.name()
                        ),
                        _ => format!("Lane tool: {} — {}", tool.name(), tool.tip()),
                    };
                }
            }
            "view.toggle-takes" => self.toggle_takes(),
            "view.toggle-tempo" => self.tempo_lane = !self.tempo_lane,
            "view.toggle-sections" => self.sections_lane = !self.sections_lane,
            "view.toggle-harmony" => {
                self.settings.harmony.lane = !self.settings.harmony.lane;
                self.save_settings();
            }
            "view.toggle-overview" => {
                self.settings.overview = !self.settings.overview;
                self.save_settings();
            }
            "audio.projects-in-tabs"
            | "audio.random-colours"
            | "audio.knobs-in-columns"
            | "audio.keys-in-windows"
            | "audio.strips-over-windows" => {
                let s = &mut self.settings;
                let (switch, says) = match id {
                    "audio.projects-in-tabs" => (&mut s.open_in_tabs, "Projects open in new tabs"),
                    "audio.random-colours" => {
                        (&mut s.colour_new_tracks, "New tracks get a random colour")
                    }
                    "audio.knobs-in-columns" => {
                        (&mut s.plugin_columns, "Plugins' parameters in columns")
                    }
                    "audio.keys-in-windows" => {
                        (&mut s.window_keys, "A keyboard under each instrument")
                    }
                    _ => (&mut s.plugin_strip, "A strip over each plugin's own window"),
                };
                *switch = !*switch;
                self.status = format!("{says}: {}", if *switch { "on" } else { "off" });
                self.save_settings();
            }
            "view.toggle-seconds" => {
                self.settings.even_in_seconds = !self.settings.even_in_seconds;
                self.save_settings();
            }
            "roll.follow-harmony" => {
                let on = !self.settings.harmony.follows(self.session.prefs());
                self.settings.harmony.roll = on;
                self.settings.roll_tools.highlight |= on;
                self.save_settings();
                // One scale for the whole song would hide it.
                if on && self.session.prefs().scale.is_some() {
                    self.dispatch(vec![Intent::Prefs(crate::harmony::NO_SCALE)]);
                }
            }
            "view.insert-plugin" => self.browse_for_insert(),
            "view.insert-note-effect" => self.browse_for_note_effect(),
            "view.insert-chain" => self.browse_for_chain(),
            "view.keep-chain" => match self.picked_strip() {
                Some(track) => self.keep_chain(track),
                None => self.status = "select a track first".into(),
            },
            "view.editor-arrange" => self.layout = Layout::Arrange,
            "view.editor-split" => self.layout = Layout::Split,
            "view.editor-piano" => self.enter_piano(),
            // The split pane is a panel you keep open, not a mode a clip puts
            // you in: it follows the selection while it is there.
            "view.toggle-split" => {
                self.layout = match self.layout {
                    Layout::Split => Layout::Arrange,
                    _ => Layout::Split,
                }
            }
            // One step out at a time: the full roll goes back to the split
            // view, and the split view to the arrangement.
            "view.editor-back" => {
                if self.stop_writing() {
                    return true;
                }
                // The knife goes away first: a tool in your hand is the
                // innermost thing to get out of.
                if self.range {
                    self.range = false;
                    self.status = "Selecting clips again".into();
                    return true;
                }
                if self.knife {
                    self.knife = false;
                    self.status = "Knife away".into();
                    return true;
                }
                self.layout = match self.layout {
                    Layout::Piano => self.before_piano,
                    Layout::Split | Layout::Arrange | Layout::Score => Layout::Arrange,
                }
            }
            "roll.toggle-chords" => {
                let tools = &mut self.settings.roll_tools;
                tools.chords = !tools.chords;
                self.status = match tools.chords {
                    true => "Piano roll: the pencil writes chords".into(),
                    false => "Piano roll: the pencil writes single notes".into(),
                };
                self.save_settings();
            }
            "roll.toggle-hear" => {
                let tools = &mut self.settings.roll_tools;
                tools.hear = !tools.hear;
                self.status = match tools.hear {
                    true => "Piano roll: notes are heard as they are written and moved".into(),
                    false => "Piano roll: notes are written and moved in silence".into(),
                };
                self.save_settings();
            }
            "roll.toggle-sounds" => {
                let tools = &mut self.settings.roll_tools;
                tools.sounds = !tools.sounds;
                self.status = match tools.sounds {
                    true => "Piano roll: sung notes have their consonants and vowels under them".into(),
                    false => "Piano roll: sung notes are shown without their sounds".into(),
                };
                self.save_settings();
            }
            "roll.toggle-highlight" => {
                let tools = &mut self.settings.roll_tools;
                tools.highlight = !tools.highlight;
                self.status = match tools.highlight {
                    true => "Piano roll: rows shaded by the scale and the chords".into(),
                    false => "Piano roll: rows as on a plain keyboard".into(),
                };
                self.save_settings();
            }
            "roll.snap-to-lines" => {
                let to = &mut self.settings.roll_tools.snap_to;
                *to = match to {
                    SnapTo::Steps => SnapTo::Lines,
                    SnapTo::Lines => SnapTo::Steps,
                };
                self.status = match to {
                    SnapTo::Steps => "What is dragged goes by whole steps of the grid".into(),
                    SnapTo::Lines => "What is dragged lands on a line of the grid".into(),
                };
                self.save_settings();
            }
            "roll.cycle-hold" => {
                use applause_edit::ops::tonal::Hold;
                let tools = &mut self.settings.roll_tools;
                let at = Hold::ALL.iter().position(|h| *h == tools.hold).unwrap_or(0);
                tools.hold = Hold::ALL[(at + 1) % Hold::ALL.len()];
                self.status = format!("Piano roll: notes are held to — {}", tools.hold.name());
                self.save_settings();
            }
            "roll.cycle-colour" => {
                use crate::settings::NoteColour;
                let tools = &mut self.settings.roll_tools;
                let at = NoteColour::ALL.iter().position(|c| *c == tools.colour);
                tools.colour = NoteColour::ALL[(at.unwrap_or(0) + 1) % NoteColour::ALL.len()];
                self.status = format!("Piano roll: notes coloured — {}", tools.colour.name());
                self.save_settings();
            }
            "roll.zoom-selection" => self.zoom_to_selected_notes(),
            "roll.cycle-fold" => {
                use crate::settings::Fold;
                let tools = &mut self.settings.roll_tools;
                let at = Fold::ALL.iter().position(|f| *f == tools.fold).unwrap_or(0);
                tools.fold = Fold::ALL[(at + 1) % Fold::ALL.len()];
                self.status = format!("Piano roll: rows — {}", tools.fold.name().to_lowercase());
                self.save_settings();
            }
            "roll.toggle-behind" => {
                let all = match self.behind.tracks.is_empty() {
                    true => -1.0,
                    false => 0.0,
                };
                self.behind.pick(self.session.document(), all);
                self.status = match self.behind.tracks.len() {
                    0 => "Piano roll: only this track's notes".into(),
                    _ => "Piano roll: the other tracks' notes behind this one's".into(),
                };
            }
            "view.toggle-keyboard" => {
                self.playing.on = !self.playing.on;
                // The letters can be one piano at a time.
                self.step.on &= !self.playing.on;
                self.status = match self.playing.on {
                    true => "Z X C V B N M are the white notes, Q W E R T Y U the octave above; [ ] octave, − = velocity".into(),
                    false => "The letters are shortcuts again".into(),
                };
            }
            "tempo.tap" => return self.tap_tempo(),
            "roll.next-track" | "roll.previous-track" => {
                let shown = self.shown_targets().first().map(|t| t.track);
                // A drum kit is one roll, whichever of its tracks is in front.
                let kit = shown.and_then(|t| self.kits.shown(&self.session, t));
                let on: Vec<TrackId> = match &kit {
                    Some(kit) => kit.tracks().collect(),
                    None => shown.into_iter().collect(),
                };
                let down = id == "roll.next-track";
                match piano::tracks::beside(self.session.document(), &on, down) {
                    Some(track) => self.roll_to(track),
                    None => self.status = "Piano roll: no other track has notes".into(),
                }
            }
            "roll.toggle-step" => {
                self.step.on = !self.step.on;
                self.playing.on &= !self.step.on;
                self.step.typed.clear();
                // Turned on from the strip or a menu, the roll gets the
                // keyboard: the letters are no use anywhere else.
                if let (true, Some(t)) = (self.step.on, self.piano_target()) {
                    self.dispatch(vec![Intent::cursor(applause_edit::action::Edit::Focus(
                        Focus::Piano(t),
                    ))]);
                }
                self.status = match self.step.on {
                    true => format!(
                        "Step entry: Z X C V B N M are the white notes from C{}, Q W E R T Y U those above; \
                         hold one and press another for a chord; [ ] octave, → rest, Backspace back, Esc leaves",
                        self.step.octave
                    ),
                    false => "Step entry off".into(),
                };
            }
            id if id.starts_with("roll.shape-") => {
                let kind = piano::shape::Kind::ALL.into_iter().find(|k| k.verb() == id);
                let without = kind == Some(piano::shape::Kind::Groove) && self.driver.edit.groove.is_none();
                match self.piano_target() {
                    Some(_) if without => {
                        self.status = "Copy the groove of a clip or of some notes first".into()
                    }
                    Some(_) => self.shape_ask = kind,
                    None => {
                        self.status = "Open a clip in the piano roll to reshape its notes".into()
                    }
                }
            }
            id if id.starts_with("roll.tool-") => {
                let tool = crate::settings::Tool::ALL
                    .into_iter()
                    .find(|t| id.ends_with(&t.name().to_lowercase()))
                    .unwrap_or_default();
                let tools = &mut self.settings.roll_tools;
                // Asked for again while it is in hand, one that draws on notes
                // takes up its next way of drawing.
                if tool.line().is_some() && tools.tool == tool {
                    tools.stroke = tools.stroke.next();
                }
                tools.tool = tool;
                self.status = match tool.line() {
                    Some(_) => format!("Piano roll: {}, {}", tool.name(), tools.stroke.name()),
                    None => format!("Piano roll: {}", tool.name()),
                };
                self.save_settings();
            }
            "view.toggle-timing" => {
                self.timing = !self.timing;
                self.status = match self.timing {
                    true => "Drag a line on a recording to move what is struck there; double-click to hold or let go",
                    false => "The hits are not shown",
                }
                .into();
            }
            "view.toggle-levels" => {
                self.volume_lines = !self.volume_lines;
                self.status = match self.volume_lines {
                    true => "Drag the line on a recording to make it louder or softer there; double-click a point to remove it",
                    false => "Only the volume lines that were drawn are shown",
                }
                .into();
            }
            "view.toggle-range" => {
                self.range = !self.range;
                self.knife = false;
                self.status = match self.range {
                    true => "Drag over clips to select time: Delete empties it, Ctrl+Shift+Delete closes it up".into(),
                    false => "Selecting clips again".into(),
                };
            }
            "view.toggle-knife" => {
                self.knife = !self.knife;
                self.range = false;
                self.status = match self.knife {
                    true => "Knife — click a clip to split it there".into(),
                    false => "Knife away".into(),
                };
            }
            "view.toggle-inline" => self.toggle_notes(),
            "view.open-piano" => {
                // A toggle: the key that opens the full roll also closes it.
                if self.layout == Layout::Piano && !self.roll_detached {
                    self.layout = self.before_piano;
                    return true;
                }
                self.enter_piano();
                // An explicit open frames what it opens, both ways: the
                // pitches on the next frame, when there is a height to frame
                // them into, and the roll's own time axis likewise. Never the
                // arrangement's — the full roll has a zoom of its own.
                for t in self.piano_targets() {
                    self.rolls.remove(&t.track);
                }
                self.fit_roll_time = true;
                // And it has the keyboard: a roll opened with a key is
                // worked in with keys, without a click on it first.
                if let Some(t) = self.piano_target() {
                    self.dispatch(vec![Intent::cursor(applause_edit::action::Edit::Focus(
                        Focus::Piano(t),
                    ))]);
                }
            }
            _ => return self.perform_sheet(id),
        }
        true
    }

    // -- automation lanes --------------------------------------------------

    /// Show or hide the selected tracks' automation lanes.
    ///
    /// On a track with no lanes this adds the gain lane first — the one edit a
    /// `view.*` verb makes — so the chip never opens an empty space.
    /// Show or hide the selected tracks' stashed takes, decided by the first
    /// one as with automation.
    fn toggle_takes(&mut self) {
        let tracks: Vec<_> = self.driver.edit.selection.tracks().sorted().collect();
        let Some(&first) = tracks.first() else {
            self.status = "select a track to show its takes".into();
            return;
        };
        let showing = !self.takes_open.contains(&first);
        for id in tracks {
            match showing {
                true => self.takes_open.insert(id),
                false => self.takes_open.remove(&id),
            };
        }
        self.status = match showing {
            true => "Takes shown: press one to hear it instead, or drag along it to hear only that part".into(),
            false => "Takes hidden".into(),
        };
    }

    /// Open the notes of the selected tracks on the timeline, or shut them.
    fn toggle_notes(&mut self) {
        let doc = self.session.document();
        let midi = |t: &TrackId| doc.track(*t).is_some_and(|t| t.kind == TrackKind::Midi);
        let sel = &self.driver.edit.selection;
        let tracks: Vec<_> = sel.tracks().sorted().filter(midi).collect();
        // The first says which, as it does for the automation lanes. With none
        // selected there may be some to shut.
        let opening = match tracks.first() {
            Some(t) => !self.note_rows.contains_key(t),
            None if self.note_rows.is_empty() => {
                self.status = "select a MIDI track to edit its notes here".into();
                return;
            }
            None => false,
        };
        match (opening, tracks.is_empty()) {
            (true, _) => {
                let h = self.settings.notes_height.unwrap_or(crate::arrange::notes::NOTES_H);
                for t in tracks {
                    self.note_rows.entry(t).or_insert_with(|| crate::arrange::notes::Open::new(h));
                }
                if !matches!(self.layout, Layout::Arrange | Layout::Split) {
                    self.layout = Layout::Arrange;
                }
            }
            (false, true) => self.note_rows.clear(),
            (false, false) => self.note_rows.retain(|t, _| !tracks.contains(t)),
        }
        self.status = match opening {
            true => "Notes open on the timeline".into(),
            false => "Notes shut".into(),
        };
    }

    fn toggle_automation(&mut self) {
        let sel = &self.driver.edit.selection;
        let mut tracks: Vec<_> = sel.tracks().sorted().collect();
        // The master channel, picked, is by itself.
        if let Some(TrackId::MASTER) = sel.strip() {
            tracks.push(TrackId::MASTER);
        }
        if tracks.is_empty() {
            self.status = "select a track to show its automation".into();
            return;
        }
        // Open or close is decided by the first track, so a mixed selection
        // ends up agreeing rather than inverting track by track.
        let opening = !self.open.contains(&tracks[0]);
        for id in tracks {
            match opening {
                true => {
                    let bare = self
                        .session
                        .document()
                        .track(id)
                        .is_some_and(|t| t.lanes.is_empty());
                    if bare {
                        self.run("automation.add-lane", Some(Value::Text("gain".into())));
                    }
                    self.open.insert(id);
                }
                false => {
                    self.open.remove(&id);
                }
            }
        }
        self.status = match opening {
            true => "Automation lanes shown".into(),
            false => "Automation lanes hidden".into(),
        };
    }

    /// Open the search for something to automate on the selected track.
    fn pick_automation(&mut self) {
        // The selected track, or the master channel; with none, the one the
        // pointer is over, or the one whose control was last moved.
        let doc = self.session.document();
        let track = (self.driver.edit.selection.strip())
            .or(self.under_pointer)
            .or(self.driver.touched.map(|(t, _)| t))
            .or(self.last_track)
            .filter(|t| doc.track(*t).is_some());
        let Some(track) = track else {
            self.status = "select a track to automate something on".into();
            return;
        };
        if self.driver.edit.selection.strip() != Some(track) {
            let mut sel = self.driver.edit.selection.clone();
            sel.select_track(track);
            self.dispatch(vec![Intent::cursor(
                applause_edit::action::Edit::Selection(sel),
            )]);
        }
        let at = egui::pos2(crate::arrange::HEADER_W + 12.0, 120.0);
        self.lanes.picker = Some(crate::auto::Picker::new(track, at));
    }

    /// Everything on `track` a lane can drive, for the search: the strip's
    /// own controls, its sends and the buses it could send to, every
    /// parameter of every plugin on it, and what a MIDI track can be sent.
    fn automatable(&self, track: TrackId) -> Vec<crate::auto::Entry> {
        use applause_model::automation::AutomationTarget as T;
        use applause_model::track::TrackKind;
        let doc = self.session.document();
        let Some(t) = doc.track(track) else {
            return Vec::new();
        };
        let entry = |group: &str, name: String, target: T| crate::auto::Entry {
            group: group.into(),
            name,
            target,
            scale: None,
        };
        let own = if track.is_master() { "Master" } else { "Track" };
        let mut out = vec![
            entry(own, "Volume".into(), T::TrackGain),
            entry(own, "Pan".into(), T::TrackPan),
            entry(own, "Width".into(), T::TrackWidth),
            entry(own, "Low shelf".into(), T::TrackShelf { shelf: Shelf::Low }),
            entry(own, "High shelf".into(), T::TrackShelf { shelf: Shelf::High }),
            entry(
                own,
                "Low shelf frequency".into(),
                T::ShelfFrequency { shelf: Shelf::Low },
            ),
            entry(
                own,
                "High shelf frequency".into(),
                T::ShelfFrequency { shelf: Shelf::High },
            ),
            entry(own, "Mute".into(), T::TrackMute),
        ];
        for m in &t.movers {
            out.push(entry("LFOs and Macros", m.name.clone(), T::Mover { mover: m.id }));
        }
        // The mix is as wide as it is.
        if track.is_master() {
            out.retain(|e| e.target != T::TrackWidth);
        }
        // The sends it has first, then the buses it has none to yet.
        let sent: Vec<TrackId> = t.sends.iter().map(|s| s.dest).collect();
        let buses = doc
            .tracks
            .iter()
            .filter(|_| track != TrackId::MASTER)
            .filter(|b| b.kind == TrackKind::Bus && b.id != track && !sent.contains(&b.id))
            .map(|b| b.id);
        for dest in sent.iter().copied().chain(buses) {
            if let Some(d) = doc.track(dest) {
                let name = match sent.contains(&dest) {
                    true => d.name.clone(),
                    false => format!("{} (a new send)", d.name),
                };
                out.push(entry("Sends", name, T::SendLevel { dest }));
            }
        }
        for p in t.instrument.iter().chain(&t.fx) {
            let group = crate::rack::plugin_name(&p.plugin);
            out.push(entry(
                &group,
                "Bypass".into(),
                T::PluginBypass { processor: p.id },
            ));
            for info in self.session.params(p.id) {
                out.push(crate::auto::Entry {
                    group: group.clone(),
                    name: info.name.clone(),
                    target: T::PluginParam {
                        processor: p.id,
                        param: info.id,
                    },
                    scale: Some(info.scale()),
                });
            }
        }
        if t.kind == TrackKind::Midi {
            use crate::auto::messages;
            use applause_model::automation::Message;
            let typed = self.lanes.picker.as_ref().map(|p| p.text.as_str());
            let typed = typed.unwrap_or_default();
            // One channel's, once somebody asks for a channel.
            let channel = messages::asked_channel(typed);
            // The nine people ask for; and every other, once something is typed.
            let every = !typed.trim().is_empty();
            let (first, rest) = (messages::CONTROLLERS, 0..=messages::LAST_CONTROLLER);
            let rest = rest.filter(|n| every && !first.iter().any(|(c, _)| c == n));
            let controllers = first.iter().map(|(c, _)| *c).chain(rest);
            let controllers = controllers.map(|controller| Message::Cc { controller });
            for of in controllers.chain([Message::PitchBend, Message::Aftertouch, Message::Program])
            {
                let target = of.on(channel);
                out.push(entry("MIDI", crate::auto::message_lane(target), target));
            }
        }
        out
    }

    /// The search for something to automate, if it is open: what it finds is
    /// made a lane, and the track's lanes are shown.
    fn automation_picker(&mut self, ctx: &egui::Context) -> Vec<Intent> {
        let Some(track) = self.lanes.picker.as_ref().map(|p| p.track) else {
            return Vec::new();
        };
        let entries = self.automatable(track);
        let mut ids = self.session.ids().clone();
        let doc = self.session.document();
        let (out, shown) = crate::auto::picker(ctx, &mut self.lanes, doc, &entries, &mut ids);
        *self.session.ids() = ids;
        if let Some((track, target)) = shown {
            self.open.insert(track);
            // The window that asked has it once it is there.
            if self.sound_lane.awaited.take().is_some_and(|t| t == track) {
                let before = self.session.revision();
                self.dispatch(out);
                self.sound_lane.wrote(before, self.session.revision());
                self.follow_sound(Some((track, target)));
                return Vec::new();
            }
        }
        if self.lanes.picker.is_none() {
            self.sound_lane.awaited = None;
        }
        out
    }

    /// Give the last control anything moved a lane, and show it.
    fn automate_touched(&mut self) {
        match self.driver.touched {
            Some((track, target)) => self.automate(track, target),
            None => self.status = "move a fader or a knob first, then ask again".into(),
        }
    }

    /// Give `target` on `track` a lane if it has none, and show it: unfold
    /// the track's lanes and bring the arrangement to it. Adding the lane
    /// changes nothing heard — an empty lane drives nothing.
    fn automate(&mut self, track: TrackId, target: applause_model::automation::AutomationTarget) {
        let doc = self.session.document();
        let Some(t) = doc.track(track) else {
            self.status = "that control's track is gone".into();
            return;
        };
        let entry = self
            .automatable(track)
            .into_iter()
            .find(|e| e.target == target);
        let name = entry
            .as_ref()
            .map_or_else(|| crate::auto::label(target, None), |e| e.name.clone());
        let said = format!("{name} on {} has a lane", t.name);
        if applause_edit::ops::lanes::on(doc, track, target).is_none() {
            let scale = entry.and_then(|e| e.scale);
            if target.needs_scale() && scale.is_none() {
                self.status = "that plugin is not loaded, so its knob has no range to draw".into();
                return;
            }
            let lane = self.session.ids().lane();
            let cmds =
                applause_edit::ops::lanes::add(self.session.document(), track, lane, target, scale);
            self.dispatch(vec![Intent::Command(cmds)]);
        }
        self.open.insert(track);
        self.status = said;
    }

    // -- plugins -----------------------------------------------------------

    /// Open the picker on the end of the selected track's insert chain, or the
    /// master channel's — the same window a click on an empty slot opens. It
    /// appends: a verb with no pointer behind it has no slot to mean, and
    /// appending destroys nothing.
    fn browse_for_insert(&mut self) {
        let Some(track) = self.picked_strip() else {
            self.status = "select a track to insert a plugin on".into();
            return;
        };
        let Some(t) = self.session.document().track(track) else {
            return;
        };
        self.browsing = Some(self.browse_for(track, PluginSlot::Fx(t.fx.len())));
    }

    /// The same for an effect that changes the notes on their way to the
    /// instrument.
    fn browse_for_note_effect(&mut self) {
        let doc = self.session.document();
        let tracks = self.driver.edit.selection.tracks().sorted();
        let kind = |id: &TrackId| doc.track(*id).map(|t| t.kind);
        let track = tracks.into_iter().find(|t| kind(t) == Some(TrackKind::Midi));
        match track {
            Some(track) => self.browse_for_notes(track),
            None => self.status = "select a track with notes on it first".into(),
        }
    }

    fn browse_for_notes(&mut self, track: TrackId) {
        let doc = self.session.document();
        let Some(fx) = doc.track(track).map(|t| t.fx.len()) else {
            return;
        };
        let mut browsing = Browsing::new(track, PluginSlot::Fx(fx));
        browsing.notes = browser::Notes::Only;
        self.browsing = Some(browsing);
    }

    /// The picker for a slot, with the effects for notes in it if the track has
    /// any notes.
    fn browse_for(&self, track: TrackId, slot: PluginSlot) -> Browsing {
        let mut browsing = Browsing::new(track, slot);
        let there = self.session.document().track(track);
        let on_a_part = there.and_then(|t| t.slot(slot)).is_some_and(|p| p.within.is_some());
        if on_a_part || there.is_none_or(|t| t.kind != TrackKind::Midi) {
            browsing.notes = browser::Notes::None;
        }
        browsing
    }

    /// The picker for the end of a part of a split, or of the strip itself. Not
    /// for effects for notes.
    fn browse_for_part(
        &self,
        track: TrackId,
        within: Option<applause_model::split::Within>,
    ) -> Browsing {
        let fx = self.session.document().track(track).map_or(0, |t| t.fx.len());
        let mut browsing = Browsing::new(track, PluginSlot::Fx(fx));
        browsing.within = within;
        browsing.notes = browser::Notes::None;
        browsing
    }

    /// What each automation lane's parameter is called, for the lane headers.
    ///
    /// Walks the lanes rather than the plugins, which can have thousands of
    /// parameters. Only the session can answer: the document holds a
    /// parameter index, and "index 4 is Cutoff" is a fact about a loaded plugin.
    fn param_names(&self) -> BTreeMap<LaneId, String> {
        use applause_model::automation::AutomationTarget;
        let mut out = BTreeMap::new();
        let mut units = BTreeMap::new();
        for t in self.session.document().strips() {
            for l in &t.lanes {
                let AutomationTarget::PluginParam { processor, param } = l.target else {
                    continue;
                };
                if let Some(info) = self
                    .session
                    .params(processor)
                    .iter()
                    .find(|p| p.id == param)
                {
                    out.insert(l.id, info.name.clone());
                    // What its numbers are numbers of, for every readout of
                    // the lane. A list of names too long to be worth copying
                    // every frame (a SoundFont's presets) reads as its number.
                    let mut slim = applause_session::ParamInfo::new(
                        info.id,
                        "",
                        info.min,
                        info.max,
                        info.default,
                    );
                    slim.stepped = info.stepped;
                    slim.logarithmic = info.logarithmic;
                    if info.choices.len() <= 64 {
                        slim.choices = info.choices.clone();
                    }
                    units.insert(l.id, (crate::auto::unit_of(info), slim));
                }
            }
        }
        crate::auto::set_units(units);
        out
    }

    // -- a plugin's editor -------------------------------------------------

    /// Show `processor`'s editor: its **own**, if it has one, and the generic
    /// box of sliders if it does not. A plugin whose own editor fails to open
    /// falls back to the sliders, with the reason on the status line.
    pub fn open_editor(&mut self, processor: ProcessorId) {
        // An `Err` from `plugin_gui_home` means a built-in or a plugin with no
        // editor, and is not worth reporting. An `Err` from *opening* one is.
        if let Ok(home) = self.session.plugin_gui_home(processor) {
            let trial = match home {
                GuiHome::Embedded => self.session.try_plugin_editor(processor),
                GuiHome::Floating => Trial::Fine,
            };
            let opened = match trial {
                Trial::Fine => self.open_native(processor, home),
                Trial::Refused(why) => Err(why),
                Trial::Running => {
                    if !self.trying.contains(&processor) {
                        self.trying.push(processor);
                        self.status = TRYING.into();
                    }
                    return;
                }
            };
            if self.status == TRYING {
                self.status.clear();
            }
            match opened {
                Ok(()) => return,
                Err(why) => self.status = why,
            }
        }
        if !self.editors.contains(&processor) {
            self.editors.push(processor);
        }
    }

    /// Open the plugin's own editor, building it a window first if it wants
    /// one. Leaves no empty window behind on failure.
    fn open_native(&mut self, processor: ProcessorId, home: GuiHome) -> Result<(), String> {
        let title = self
            .session
            .document()
            .processor(processor)
            .map(crate::rack::name)
            .unwrap_or_else(|| "Plugin".into());

        if home == GuiHome::Floating {
            // The plugin owns the window; we are only told the title to suggest.
            self.session.open_plugin_gui(processor, None, &title)?;
            return Ok(());
        }

        let reused = self.native.has(processor);
        let window = self.native.open(processor, &title, None)?;
        // Before the plugin says how big it is, so that its window is the
        // right size the first time.
        self.fit_strip(processor);
        let scale = self.scale;
        match self.session.open_plugin_gui(
            processor,
            Some(HostWindow {
                x11: window as _, // as long as a pointer is
                scale: Some(scale as f64),
            }),
            &title,
        ) {
            Ok(size) => {
                if let Some((w, h)) = size {
                    self.native.resize(processor, w, h);
                }
                Ok(())
            }
            Err(why) => {
                // A window that was already there stays: the editor inside it
                // may still be live, and destroying it would take that with it.
                if !reused {
                    self.native.close(processor);
                }
                Err(why)
            }
        }
    }

    /// Put `processor`'s own editor away.
    ///
    /// Hidden rather than destroyed where the format has a call for it (CLAP):
    /// a reopen just maps the window back, with the editor as it was left. A
    /// plugin that cannot be hidden is closed, and its window with it.
    pub fn close_editor(&mut self, processor: ProcessorId) {
        self.trying.retain(|p| *p != processor);
        if self.session.hide_plugin_gui(processor) {
            self.native.hide(processor);
        } else {
            // The editor first, then the window it was drawing into.
            self.session.close_plugin_gui(processor);
            self.native.close(processor);
        }
    }

    /// One tick of every open plugin editor — see
    /// [`applause_session::Session::pump_plugin_guis`]. Returns the edits the
    /// user made *inside* a plugin's own window, as intents.
    fn pump_editors(&mut self) -> Vec<Intent> {
        for shut in self.native.closed_by_user() {
            if shut.gone {
                // The window was destroyed under the editor, taking the
                // plugin's child window with it. Destroy the editor so a reopen
                // builds a new one.
                self.session.close_plugin_gui(shut.processor);
            } else {
                self.close_editor(shut.processor);
            }
        }
        for processor in std::mem::take(&mut self.trying) {
            self.open_editor(processor);
        }
        for processor in std::mem::take(&mut self.fresh) {
            if crate::inspector::site(self.session.document(), processor).is_some() {
                self.open_editor(processor);
                self.pick_up(processor);
            }
        }
        let ticks = self.session.pump_plugin_guis();
        let out = self.absorb_editors(ticks);
        // Made again, in another process or after a crash: a new editor, in a new
        // window, since the old one was the size of the old editor.
        for processor in self.session.unseated() {
            self.native.close(processor);
            self.open_editor(processor);
        }
        out
    }

    /// Say on the status line that a plugin has stopped, once.
    fn tell_of_troubles(&mut self, marks: &crate::apart::Marks) {
        for t in marks.ended() {
            let told = self.stopped.contains(&t.processor);
            let Some(i) = self.session.document().processor(t.processor) else {
                continue;
            };
            if !told {
                let (name, why) = (crate::rack::name(i), crate::apart::said(t));
                self.status = format!("{name} {why}. Right-click its slot to restart it");
            }
        }
        self.stopped.clear();
        self.stopped.extend(marks.ended().map(|t| t.processor));
    }

    /// The editors' tick, every frame.
    fn tick_plugin_guis(&mut self, ctx: &egui::Context) -> Vec<Intent> {
        let mut out = self.pump_editors();
        let now = ctx.input(|i| i.time);
        let strips = self.tick_strips(now);
        self.struck = Self::sounding(&strips).is_some();
        out.extend(strips);
        let ours = ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)));
        self.float_windows(ctx, now, ours);

        // An editor on screen has to be pumped, and egui only redraws when
        // something happens to *it*. The event loop does it between frames,
        // where there is one: drawing this whole window for the sake of
        // another costs five times what the pumping does.
        if !self.watched && self.editor_on_screen() {
            ctx.request_repaint();
        }
        // The answer comes from another process, which wakes nobody.
        if !self.trying.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        out
    }

    /// The session is asked and not `native`, which has never heard of a plugin
    /// that opened a window of its own.
    pub(crate) fn editor_on_screen(&self) -> bool {
        self.session.any_plugin_gui_visible()
    }

    /// The editors' tick when there is no frame to do it in: nothing is
    /// happening in the main window, or it is out of sight, and an editor is a
    /// window of its own and may be what is being watched. A tuner, say, with
    /// everything else put away.
    ///
    /// `since` is how many seconds ago the last frame was, which is what egui
    /// still goes by, and `ours` whether one of egui's windows has the focus.
    #[cfg(not(target_os = "emscripten"))]
    pub(crate) fn away(&mut self, ctx: &egui::Context, since: f64, ours: bool) {
        let open = (self.editor_on_screen(), self.native.visible());
        let mut edits = self.pump_editors();
        let now = ctx.input(|i| i.time) + since;
        if !self.under_strips().is_empty() {
            self.overhear(now);
            edits.extend(self.tick_strips(now));
            // Not over a note that a frame holds: this comes between frames.
            let key = Self::sounding(&edits);
            if key.is_some() || self.struck {
                self.session.audition(key);
            }
            self.struck = key.is_some();
        }
        // A knob turned in there is a lane or a slider in here, and an editor
        // shut is a button put out.
        if !edits.is_empty() || open != (self.editor_on_screen(), self.native.visible()) {
            ctx.request_repaint();
        }
        self.dispatch(edits);
        self.float_windows(ctx, now, ours);
    }

    /// Keep the plugin editors and the popped-out windows above the main one
    /// while Applause is the app in use, and let them go when it is not.
    ///
    /// "In use" is any of its windows having the focus: one of egui's, or a
    /// plugin's editor (which the window manager is asked, a few times a
    /// second). Held for a moment after the last sighting, because focus
    /// moving from the main window to an editor passes through "neither" on
    /// the way.
    fn float_windows(&mut self, ctx: &egui::Context, now: f64, ours: bool) {
        if self.native.any_visible() && now - self.float.asked_at >= 0.25 {
            let active = self.native.active();
            if active != std::mem::replace(&mut self.float.editor_active, active) {
                if let Some(processor) = active {
                    self.pick_up(processor);
                }
            }
            self.float.asked_at = now;
        }
        if ours || self.float.editor_active.is_some() {
            self.float.seen_at = Some(now);
        }
        let held = self.float.seen_at.is_some_and(|t| now - t < FLOAT_HOLD);
        let on = self.settings.keep_windows_above && held;
        self.native.keep_above(on);
        self.float.on = on;
        let floating = self.native.any_visible()
            || self.mixer_detached
            || self.roll_detached
            || (self.looper.open && self.looper.detached)
            || (self.visualising.open && self.visualising.detached);
        if on && floating {
            // Look again once the hold runs out: losing the focus to another
            // app is one event, and it may be the last for a while.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(FLOAT_HOLD + 0.1));
        }
    }

    /// Whether a meter of any kind is on show, with a device to move it.
    fn metered(&self) -> bool {
        (self.metering() || self.visualising.open || !self.editors.is_empty())
            && self.session.device().is_some()
    }

    /// Whether something from outside would show, with nothing to say that it
    /// has come: a note on a keyboard with the transport stopped, the input of an
    /// armed track, a knob bound to a fader.
    pub fn watches(&self) -> bool {
        (self.metered() || self.heeds() || self.heeds_pads() || self.has_boxes()) && !self.wants_frames()
    }

    /// Whether it has come, or the bar's figures are no longer true. Looked at as
    /// often as a frame would be, for a thousandth of what one costs. Once a
    /// meter moves or a knob turns [`wants_frames`](Self::wants_frames) keeps
    /// frames coming until it is over.
    ///
    /// `now` is egui's time, as if a frame were drawn.
    pub fn stirring(&mut self, now: f64) -> bool {
        if self.driver.surface.boxes.stirs() || self.heeds() && self.session.controllers_moved() {
            return true;
        }
        if self.heeds_pads() && self.session.button_pressed() {
            return true;
        }
        if !self.metered() || self.freeze_meters {
            return false;
        }
        // A processor's window hears its own, which may go no further; and a
        // roll's keys are played with the song standing still.
        if !self.editors.is_empty() || self.boards.any() {
            self.overhear(now);
            if self.gauges.moving() || self.boards.moving() {
                return true;
            }
        }
        let (peak, load) = self.session.glance();
        let peak = match self.metering() {
            true => peak,
            // Nobody takes the peaks, and they would stand for ever.
            false => {
                let [left, right] = self.session.master_level().peak;
                left.max(right)
            }
        };
        // The load is never still on a busy machine: to the nearest few points,
        // and no more than twice a second.
        let (shown, xruns, at) = self.shown;
        crate::meter::db(peak) > crate::meter::FLOOR_DB
            || self.session.health().xruns != xruns
            || ((load - shown).abs() > 0.05 && at.elapsed().as_millis() > 500)
    }

    /// The level a popped-out window asks for: above the main one while
    /// Applause is in use. Honoured on X11; Wayland gives an app no say.
    fn window_level(&self) -> egui::WindowLevel {
        match self.float.on {
            true => egui::WindowLevel::AlwaysOnTop,
            false => egui::WindowLevel::Normal,
        }
    }

    /// What the open editors reported, as intents. Split from the pumping so a
    /// test can feed it ticks without a third-party plugin on screen.
    pub fn absorb_editors(&mut self, ticks: Vec<(ProcessorId, GuiTick)>) -> Vec<Intent> {
        let mut out = Vec::new();
        let mut moving = BTreeSet::new();
        for (processor, tick) in ticks {
            if tick.closed {
                self.close_editor(processor);
                continue;
            }
            if let Some((w, h)) = tick.resize {
                self.native.resize(processor, w, h);
            }
            let Some((track, slot)) = crate::inspector::site(self.session.document(), processor)
            else {
                continue;
            };
            for (param, value) in tick.edits {
                // On the status line, because this happens in *somebody else's*
                // window and there is otherwise no sign the host heard it.
                self.status = match self
                    .session
                    .params(processor)
                    .iter()
                    .find(|p| p.id == param)
                {
                    Some(info) => format!("{} → {value:.3}", info.name),
                    None => format!("parameter {param} → {value:.3}"),
                };
                let cmd = PluginCommand::SetParam {
                    track,
                    slot,
                    param,
                    value,
                }
                .into();
                // The first frame of a knob's move opens an undo entry and the
                // rest continue it, like a fader drag (see [`crate::intent`]).
                // A plugin's editor reports no press or release, so "was this
                // parameter moving last frame" stands in for them.
                let held = self.moving.contains(&(processor, param));
                moving.insert((processor, param));
                out.push(match held {
                    true => Intent::Amend(vec![cmd]),
                    false => Intent::Command(vec![cmd]),
                });
            }
        }
        self.moving = moving;
        out
    }

    /// **QA only.** Insert the first plugin whose name contains `needle`, and
    /// open its editor. Returns what happened, for a caller to print.
    ///
    /// A plugin's own editor is somebody else's toolkit drawing into an X11
    /// window, which no headless test can see. This is how to check it by hand
    /// after anything here changes:
    ///
    /// ```text
    /// cargo run -p applause-studio -- --demo --plugin "surge xt"   # embedded
    /// cargo run -p applause-studio -- --demo --plugin cardinal     # floating
    /// ```
    pub fn qa_open_plugin(&mut self, needle: &str) -> String {
        // Unsealing what `App::demo` sealed: this path exists to reach the
        // machine's real plugins.
        self.session
            .set_catalogue(applause_session::Catalogue::builtins());
        self.session.scan_plugins();
        let needle = needle.to_lowercase();
        let Some(offer) = self
            .session
            .catalogue()
            .offers()
            .iter()
            .find(|o| {
                let tagged = format!("{} {}", o.name, o.format.tag());
                tagged.to_lowercase().contains(&needle)
            })
            .cloned()
        else {
            return format!("no plugin matching {needle:?}");
        };

        let instrument = offer.kind == applause_session::PluginKind::Instrument;
        let doc = self.session.document();
        let Some(track) = doc
            .tracks
            .iter()
            .find(|t| !instrument || t.instrument.is_some() || t.kind == TrackKind::Midi)
            .or_else(|| doc.tracks.first())
            .map(|t| (t.id, t.fx.len()))
        else {
            return "the project has no tracks to put a plugin on".into();
        };
        let (track, fx) = track;
        let slot = if instrument {
            PluginSlot::Instrument
        } else {
            PluginSlot::Fx(fx)
        };

        let id = self.session.ids().processor();
        self.session.edit(PluginCommand::Insert {
            track,
            slot,
            id,
            plugin: offer.plugin.clone(),
        });
        let home = self.session.plugin_gui_home(id);
        self.open_editor(id);
        format!(
            "{} [{}] on {track} {slot} — editor: {home:?}{}",
            offer.name,
            offer.format.tag(),
            if self.status.is_empty() {
                String::new()
            } else {
                format!(" — {}", self.status)
            }
        )
    }

    /// **QA only.** Open a MIDI input port by substring and arm a MIDI track,
    /// so a key pressed on a real keyboard sounds. The engine's tests push MIDI
    /// into its ring directly; only this reaches ALSA.
    pub fn qa_open_midi(&mut self, needle: &str) -> String {
        use applause_model::track::TrackCommand;

        let ports = applause_session::midi_ports();
        let needle = needle.to_lowercase();
        let Some(port) = ports
            .iter()
            .find(|p| p.to_lowercase().contains(&needle))
            .cloned()
        else {
            return format!("no MIDI port matching {needle:?}; ports are {ports:?}");
        };
        let opened = match self.session.open_midi_port(&port) {
            Ok(name) => name.to_string(),
            Err(e) => return format!("{port}: {e}"),
        };
        // Arm something to play. An empty project gets a track and a synth, so
        // `studio --midi <port>` on its own is playable.
        let midi = self
            .session
            .document()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi);
        let track = match midi.map(|t| t.id) {
            Some(track) => track,
            None => {
                let (track, processor) =
                    (self.session.ids().track(), self.session.ids().processor());
                self.session.edit_all([
                    TrackCommand::Add {
                        id: track,
                        kind: TrackKind::Midi,
                        name: "keys".into(),
                    }
                    .into(),
                    PluginCommand::Insert {
                        track,
                        slot: PluginSlot::Instrument,
                        id: processor,
                        plugin: applause_model::plugin::PluginRef::Builtin(
                            applause_model::plugin::BuiltinId::PolySynth,
                        ),
                    }
                    .into(),
                ]);
                track
            }
        };
        self.session.edit(TrackCommand::SetArm {
            id: track,
            arm: true,
        });
        format!("MIDI in: {opened} → {track} (armed)")
    }

    /// **QA only.** Record for `seconds`, then stop — what the transport bar
    /// does, timed, so a take can be made with nobody at the controls. It
    /// checks what no headless test reaches: that a real device callback files
    /// a pass the way a test rendering by hand does.
    pub fn qa_record(&mut self, seconds: f32) -> String {
        self.dispatch(vec![
            crate::Intent::act("transport.record"),
            crate::Intent::act("transport.play"),
        ]);
        self.qa_until =
            Some(std::time::Instant::now() + std::time::Duration::from_secs_f32(seconds));
        match self.capture_warning() {
            Some(why) => format!("recording for {seconds}s — but: {why}"),
            None => format!("recording for {seconds}s"),
        }
    }

    /// **QA only.** Do something `secs` from now — that is, **after the app has
    /// gone idle**.
    ///
    /// The other QA flags act before the first frame, which shows whether a
    /// window looks right but not whether it *arrives*: a window opened on an
    /// idle app has to wake it and get the passes egui needs to measure and
    /// show it. It also gets window order right, since a plugin editor opened
    /// before the app's own window exists ends up behind it.
    pub fn qa_later(&mut self, secs: f32, what: Vec<Later>) -> String {
        let names: Vec<&str> = what
            .iter()
            .map(|w| match w {
                Later::Act(id) => id.as_str(),
                Later::Plugin(name) => name.as_str(),
            })
            .collect();
        let line = format!("in {secs}s: {}", names.join(", "));
        self.qa_later = Some((
            std::time::Instant::now() + std::time::Duration::from_secs_f32(secs),
            what,
        ));
        line
    }

    /// Do the delayed QA work when it is due, and make sure that frame
    /// happens: an idle app has asked for no repaints.
    fn tick_qa_later(&mut self, ctx: &egui::Context) {
        let Some((at, _)) = &self.qa_later else {
            return;
        };
        let now = std::time::Instant::now();
        if now < *at {
            ctx.request_repaint_after(*at - now);
            return;
        }
        // As below, which the first frame has not got to.
        self.scale = ctx.pixels_per_point();
        let Some((_, what)) = self.qa_later.take() else {
            unreachable!("just matched")
        };
        for one in what {
            match one {
                Later::Act(id) => {
                    println!("running {id}");
                    self.dispatch(vec![crate::Intent::act(id)]);
                }
                Later::Plugin(name) => println!("{}", self.qa_open_plugin(&name)),
            }
        }
    }

    /// Every processor with an editor on screen, of either kind, so the rack
    /// can light its row.
    fn showing_editors(&self) -> Vec<ProcessorId> {
        let mut out = self.editors.clone();
        for track in self.session.document().strips() {
            for i in track.instrument.iter().chain(&track.fx) {
                if self.session.plugin_gui_visible(i.id) {
                    out.push(i.id);
                }
            }
        }
        out
    }

    /// Close every plugin editor, for good. The app's exit path: a plugin's GUI
    /// must be destroyed while its instance still exists.
    ///
    /// Editors first, windows second — the other way round pulls the parent
    /// out from under a toolkit that is still drawing into it.
    pub fn close_all_editors(&mut self) {
        self.session.close_plugin_guis();
        self.native.close_all();
        self.editors.clear();
        self.trying.clear();
    }

    /// The plugin picker, if it is open, in whichever window it was asked for
    /// from.
    fn plugin_picker(&mut self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        if let Some(mut browsing) = self.browsing.take() {
            // The scan runs in a child process, so the picker shows the
            // built-ins while it is still going. Both calls are cheap and
            // idempotent, so they can run every frame.
            self.session.begin_plugin_scan();
            let scan = self.session.poll_plugin_scan();
            let kept = (self.presets.as_ref()).map(|p| crate::chains::Library::beside(p.root()));
            if browsing.own.is_none() {
                browsing.own = kept.as_ref().map(|k| k.names());
            }
            if browsing.saved.is_none() {
                browsing.saved = self.presets.as_ref().map(|p| p.everything());
            }
            let on = self.session.document().track(browsing.track);
            let on = on.map_or("the Master".into(), |t| t.name.clone());
            let mut opens = self.settings.open_new_plugins;
            let chosen = browser::show(ui, &mut browsing, &on, self.session.catalogue(), &scan, &mut opens);
            if opens != self.settings.open_new_plugins {
                self.settings.open_new_plugins = opens;
                self.save_settings();
            }
            match chosen {
                browser::Chosen::Nothing => self.browsing = Some(browsing),
                browser::Chosen::Closed => {}
                browser::Chosen::KeepChain => self.keep_chain(browsing.track),
                browser::Chosen::ForgetChain(name) => {
                    self.status = match kept.map(|k| k.delete(&name)) {
                        Some(Err(e)) => format!("could not delete the chain {name}: {e}"),
                        _ => format!("Deleted the chain {name}"),
                    };
                    browsing.own = None;
                    self.browsing = Some(browsing);
                }
                browser::Chosen::Chain(pick) => {
                    use crate::chains::Pick;
                    let (name, chain) = match &pick {
                        Pick::Made(name) => (*name, Ok(crate::chains::made(name).map(|m| m.chain()))),
                        Pick::Own(name) => (name.as_str(), kept.map(|k| k.load(name)).transpose()),
                    };
                    match chain {
                        Ok(chain) => {
                            let PluginSlot::Fx(at) = browsing.slot else { return out };
                            let row = browsing.nth.map(|n| (browsing.within, n));
                            let row = row.or_else(|| {
                                let w = browsing.within?;
                                let t = self.session.document().track(browsing.track)?;
                                Some((Some(w), t.row_of(Some(w)).count()))
                            });
                            let mut ids = self.session.ids().clone();
                            let cmds = applause_edit::ops::plugins::put_chain(
                                self.session.document(),
                                &mut ids,
                                browsing.track,
                                at,
                                row,
                                &chain.unwrap_or_default(),
                            );
                            *self.session.ids() = ids;
                            if cmds.is_empty() {
                                self.status = format!("nothing in the chain {name} can go there");
                            } else {
                                self.status = format!("Put the chain {name} on {on}");
                                out.push(Intent::Command(cmds));
                            }
                        }
                        Err(e) => self.status = format!("could not read the chain {name}: {e}"),
                    }
                }
                browser::Chosen::SoundFontFile => {
                    // The action resolves against the selected track, so the
                    // track the picker was opened for is selected first, and
                    // its prompt is the file browser.
                    let mut sel = self.driver.edit.selection.clone();
                    sel.select_track(browsing.track);
                    out.push(Intent::cursor(applause_edit::action::Edit::Selection(sel)));
                    out.push(Intent::act("plugin.load-soundfont"));
                }
                browser::Chosen::Insert(plugin, sound) => {
                    let saved = |name: &str| self.presets.as_ref()?.load(&plugin, name).ok();
                    let patch = sound.as_deref().and_then(|name| {
                        saved(name).or_else(|| crate::faces::presets::patch(&plugin, name))
                    });
                    let (track, slot) = (browsing.track, browsing.slot);
                    let called = match sound {
                        Some(name) => name,
                        None => crate::rack::plugin_name(&plugin),
                    };
                    let called = crate::naming::after(self.session.document(), track, &called);
                    // Chosen for a slot with an effect in it, it is instead of
                    // that one. An instrument's is replaced as it is.
                    let t = self.session.document().track(track);
                    let there = matches!(slot, PluginSlot::Fx(_))
                        && t.is_some_and(|t| t.slot(slot).is_some());
                    // In the part of a split it was asked for in, or that the one
                    // it is instead of was in.
                    let within = match there {
                        true => t.and_then(|t| t.slot(slot)?.within),
                        false => browsing.within,
                    };
                    let part = t.zip(within).map(|(t, w)| {
                        let first = |i: &usize| PluginSlot::Fx(*i) != slot;
                        (w, t.row_of(within).take_while(first).count())
                    });
                    let mut cmds: Vec<applause_model::Command> = Vec::new();
                    if there {
                        cmds.push(PluginCommand::Remove { track, slot }.into());
                    }
                    // Minted here, where the plugin is chosen; the id travels on
                    // the command so every client folds the same one.
                    let id = self.session.ids().processor();
                    if opens && browsing.opens() {
                        // Once it is there, which is after this frame.
                        self.fresh.push(id);
                    }
                    cmds.push(
                        PluginCommand::Insert {
                            track,
                            slot,
                            id,
                            plugin,
                        }
                        .into(),
                    );
                    if let Some(patch) = patch {
                        cmds.push(PluginCommand::SetPatch { track, slot, patch }.into());
                    }
                    let part = match browsing.nth {
                        Some(nth) => Some((within, nth)),
                        None => part.map(|(w, to)| (Some(w), to)),
                    };
                    if let (Some((within, to)), PluginSlot::Fx(from)) = (part, slot) {
                        cmds.push(PluginCommand::PlaceFx { track, from, within, to }.into());
                    }
                    cmds.extend(called.filter(|_| slot == PluginSlot::Instrument));
                    out.push(Intent::Command(cmds));
                }
            }
        }
        out
    }

    /// The palette and the prompts it asks, likewise.
    fn palette_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        let mut palette = std::mem::take(&mut self.palette);
        let own = self.own_switches();
        let switches = command_bar::Switches { own: &own };
        let would = self.quiet.would.take();
        let step = self.with_ctx(|reg, keys, ctx| {
            command_bar::palette(ui, &mut palette, reg, ctx, keys, switches, would.as_deref())
        });
        self.palette = palette;
        match step {
            command_bar::Outcome::Run(id, value) => return vec![Intent::Action(id, value)],
            // A verb that wants a path: the answer is a file browser, not a
            // line of text.
            command_bar::Outcome::Pick(id, picking) => {
                self.palette.close();
                self.browse(id, picking, None);
            }
            command_bar::Outcome::Idle => {}
        }
        Vec::new()
    }

    /// Note that a hand did something in this window, if one did.
    fn feel(&mut self, ui: &Ui) {
        let acted = |e: &egui::Event| {
            matches!(
                e,
                egui::Event::PointerButton { pressed: true, .. } | egui::Event::Key { pressed: true, .. }
            )
        };
        if ui.input(|i| i.events.iter().any(acted)) {
            self.hand_in = ui.ctx().viewport_id();
        }
        if self.browsing.is_none() && !self.palette.is_open() {
            self.prompts_in = self.hand_in;
        }
    }

    /// Where the palette and the picker go this frame: where the hand was when
    /// they were opened, for as long as that window is there.
    fn place_prompts(&mut self) {
        let window = |name: &str| egui::ViewportId::from_hash_of(name);
        let there = |id| {
            id == egui::ViewportId::ROOT
                || self.mixer && self.mixer_detached && id == window(MIXER_VIEWPORT)
                || self.roll_detached && id == window(ROLL_VIEWPORT)
        };
        if !there(self.prompts_in) {
            self.prompts_in = egui::ViewportId::ROOT;
        }
    }

    /// What a popped-out window has over it.
    fn prompts_over(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if self.prompts_in == egui::ViewportId::ROOT || ui.ctx().viewport_id() != self.prompts_in {
            return Vec::new();
        }
        let mut out = self.plugin_picker(ui);
        out.extend(self.palette_window(ui));
        out
    }

    /// The plugin picker and the open parameter editors: windows rather than
    /// panels, because each is about one plugin rather than the project.
    fn plugin_windows(&mut self, ui: &mut Ui, marks: &crate::apart::Marks) -> Vec<Intent> {
        let mut out = Vec::new();

        if self.prompts_in == egui::ViewportId::ROOT {
            out.extend(self.plugin_picker(ui));
        }

        // Collected first: `Inspector` borrows the document and the loop needs
        // to write `self.editors`.
        let (mut closed, mut pressed) = (Vec::new(), None);
        // Cloned and written back, as in `frame`: automating a parameter row
        // mints a lane id.
        let mut ids = self.session.ids().clone();
        let remembered = self.settings.faces.clone();
        let screen = ui.ctx().viewport_rect().width();
        let left = self.browser_width() + crate::header::width(self.settings.header_width, screen - self.browser_width());
        for &processor in &self.editors {
            let edited = Inspector {
                doc: self.session.document(),
                processor,
                params: self.session.params(processor),
                marks,
                refused: self.session.refused_editor(processor),
                left,
                ids: &mut ids,
                columns: self.settings.plugin_columns,
                now: self.session.transient().playhead,
                ears: &mut self.ears,
                trim: crate::plate::Trim {
                    gauges: &mut self.gauges,
                    presets: self.presets.as_ref(),
                    boards: self.settings.window_keys.then_some(&mut self.boards),
                    kit: listening::instrument_of(self.session.document(), processor)
                        .and_then(|t| self.kits.of(&self.session, t)),
                },
                given: crate::faces::Given {
                    faces: &mut self.faces,
                    remembered: &mut self.settings.faces,
                },
            }
            .show(ui);
            out.extend(edited.intents);
            if edited.close {
                closed.push(processor);
            } else if edited.pressed {
                pressed = Some(processor);
            }
        }
        self.browsers_changed |= self.settings.faces != remembered;
        *self.session.ids() = ids;
        self.editors.retain(|p| !closed.contains(p));
        if let Some(processor) = pressed {
            self.pick_up(processor);
        }
        out
    }

    // -- the piano roll ----------------------------------------------------

    /// Which clip the roll is on: the focused one, which the user last pointed
    /// at, or else the selected one, so the split view follows the arrangement
    /// without a second click.
    /// Frame the selected notes in the roll: the pitches always, and the
    /// time too where the roll's time is its own to zoom. Beside the
    /// arrangement, whose time it shares, it scrolls to them instead.
    fn zoom_to_selected_notes(&mut self) {
        let doc = self.session.document();
        let groups = applause_edit::ops::notes::of(doc, &self.driver.edit.selection);
        let mut span: Option<(MusicalTime, MusicalTime, u8, u8)> = None;
        for g in &groups {
            let start =
                applause_edit::ops::clips::find(doc, g.clip).map_or(MusicalTime::ZERO, |c| c.start);
            for n in &g.notes {
                let (a, b) = (start + n.start, start + n.start + n.len);
                span = Some(match span {
                    None => (a, b, n.pitch, n.pitch),
                    Some((from, to, lo, hi)) => {
                        (from.min(a), to.max(b), lo.min(n.pitch), hi.max(n.pitch))
                    }
                });
            }
        }
        let (Some((from, to, lo, hi)), Some(first)) = (span, groups.first()) else {
            self.status = "Select the notes to zoom to".into();
            return;
        };
        let (own_time, w) = self.roll_frame;
        if w > 1.0 {
            // A little room either side, so the first note is not on the edge.
            let pad = MusicalTime(((to - from).0 / 12).max(applause_time::PPQN / 4));
            match own_time {
                true => self
                    .roll_view
                    .fit_range(MusicalTime((from - pad).0.max(0)), to + pad, w),
                false => self.view.reveal(from, w),
            }
        }
        let track = first.track;
        let kit = self.kits.shown(&self.session, track);
        let key = kit
            .as_ref()
            .and_then(|k| k.tracks().next())
            .unwrap_or(track);
        if let Some(state) = self.rolls.get_mut(&key).filter(|s| s.h > 1.0) {
            state.pitch.fit(lo, hi, state.h, 12, 2);
        }
    }

    pub fn piano_target(&self) -> Option<PianoTarget> {
        let all = self.piano_targets();
        match self.driver.edit.focus {
            Focus::Piano(t) if all.contains(&t) || self.in_row(t) => Some(t),
            _ => all.first().copied(),
        }
    }

    /// Whether `t` is among the notes open on the timeline, and the timeline is
    /// there to be seen.
    fn in_row(&self, t: PianoTarget) -> bool {
        matches!(self.layout, Layout::Arrange | Layout::Split)
            && self.note_rows.contains_key(&t.track)
            && self.clip_of(t).is_some()
    }

    /// Every clip the roll is showing, top to bottom: the selected MIDI clips,
    /// in track order and then left to right; or, with none selected, the one
    /// the roll has the keyboard on. Several selected clips are several rolls,
    /// stacked on the one time axis.
    pub fn piano_targets(&self) -> Vec<PianoTarget> {
        let doc = self.session.document();
        let sel = self.driver.edit.selection.clips();
        let mut out: Vec<(usize, MusicalTime, PianoTarget)> = Vec::new();
        for (i, t) in doc.tracks.iter().enumerate() {
            for c in t.clips.iter().filter(|c| sel.contains(c.id)) {
                out.push((
                    i,
                    c.start,
                    PianoTarget {
                        track: t.id,
                        clip: c.id,
                    },
                ));
            }
        }
        out.sort_by_key(|(i, at, _)| (*i, *at));
        let mut out: Vec<PianoTarget> = out.into_iter().map(|(_, _, t)| t).collect();
        if out.is_empty() {
            if let Focus::Piano(t) = self.driver.edit.focus {
                if self.clip_of(t).is_some() {
                    out.push(t);
                }
            }
        }
        out
    }

    /// What a roll on screen shows: [`Self::piano_targets`], or, with none
    /// selected, what it showed last. The first time, and on a track with none
    /// of those on it, that is the clip nearest the playhead. A roll is never
    /// empty while the song has notes to show.
    pub fn shown_targets(&self) -> Vec<PianoTarget> {
        let open = self.piano_targets();
        if !open.is_empty() {
            return open;
        }
        let doc = self.session.document();
        let with_clips = |id: &TrackId| doc.track(*id).is_some_and(|t| !t.clips.is_empty());
        let on = self.driver.edit.selection.track().filter(with_clips);
        let mut last = self.shown_last.clone();
        last.retain(|t| self.clip_of(*t).is_some() && on.is_none_or(|on| on == t.track));
        if !last.is_empty() {
            return last;
        }
        let first = || doc.tracks.iter().map(|t| t.id).find(with_clips);
        let Some(track) = on.or_else(first) else {
            return Vec::new();
        };
        let at = self.session.transient().playhead;
        // How far off it is: nothing, for one the playhead is in.
        let off = |c: &&Clip| (c.start.0 - at.0).max(at.0 - (c.start + c.len).0 + 1).max(0);
        let clips = doc.track(track).into_iter().flat_map(|t| &t.clips);
        let near = clips.min_by_key(off).map(|c| PianoTarget { track, clip: c.id });
        near.into_iter().collect()
    }

    /// The rolls `targets` make: one per track, in the same order, with the
    /// clips on it pooled and the one with the keyboard first — the focused
    /// one if it is among them.
    pub fn roll_groups(&self, targets: &[PianoTarget]) -> Vec<(PianoTarget, Vec<ClipId>)> {
        // The tracks of a drum kit are one roll.
        let kit = |id: TrackId| self.kits.shown(&self.session, id);
        let first = |id: TrackId| kit(id).and_then(|k| k.tracks().next()).unwrap_or(id);
        let mut out: Vec<(PianoTarget, Vec<ClipId>)> = Vec::new();
        for t in targets {
            match (out.iter_mut()).find(|(p, _)| first(p.track) == first(t.track)) {
                Some((_, open)) => open.push(t.clip),
                None => out.push((*t, vec![t.clip])),
            }
        }
        for (p, open) in &mut out {
            if let Some(kit) = kit(p.track).filter(|k| k.parts.len() > 1) {
                self.open_alongside(&kit, open);
            }
        }
        if let Focus::Piano(f) = self.driver.edit.focus {
            for (p, open) in &mut out {
                if open.contains(&f.clip) {
                    *p = f;
                }
            }
        }
        out
    }

    /// Open with some clips of a kit the clips of its other tracks over the
    /// same bars: they are the same bars of the same drums.
    fn open_alongside(&self, kit: &applause_edit::drums::Kit, open: &mut Vec<ClipId>) {
        let doc = self.session.document();
        let tracks = || kit.tracks().filter_map(|id| doc.track(id));
        let clips = || tracks().flat_map(|t| &t.clips);
        let spans: Vec<_> = (clips().filter(|c| open.contains(&c.id)))
            .map(|c| (c.start, c.start + c.len))
            .collect();
        for c in clips()
            .filter(|c| !c.muted && !open.contains(&c.id))
            .collect::<Vec<_>>()
        {
            let over = |(a, b): &(_, _)| c.start < *b && *a < c.start + c.len;
            if spans.iter().any(over) {
                open.push(c.id);
            }
        }
    }

    /// The full roll, from wherever the editor was. Escape goes back there.
    /// Put another track's notes in the roll — see [`piano::tracks`].
    fn roll_to(&mut self, track: TrackId) {
        let open = self.shown_targets();
        let Some(edits) = piano::tracks::go_to(self.session.document(), &open, track) else {
            return;
        };
        self.dispatch(vec![Intent::Cursor(edits)]);
        // Where it had no clip over the same bars, the roll goes to where it has.
        let width = self.roll_frame.1;
        let start = self.piano_target().and_then(|t| self.clip_of(t)).map(|c| (c.start, c.start + c.len));
        if let Some((from, to)) = start {
            let own = self.layout == Layout::Piano || self.roll_detached;
            let view = if own { &mut self.roll_view } else { &mut self.view };
            let vis = view.visible(width);
            if to <= vis.start || from >= vis.end {
                view.reveal(from, width);
            }
        }
        if let Some(t) = self.session.document().track(track) {
            self.status = format!("Piano roll: {}", t.name);
        }
    }

    fn enter_piano(&mut self) {
        if self.layout != Layout::Piano {
            self.before_piano = self.layout;
        }
        self.layout = Layout::Piano;
        // The first time, the roll's own time axis starts framed on what it
        // shows rather than at the default zoom from bar 1.
        if self.roll_view == View::default() {
            self.fit_roll_time = true;
        }
    }

    /// The time axis the roll is drawn against: its own in the full
    /// placement (or its own window), the arrangement's in the split pane.
    pub fn roll_time(&self) -> &View {
        match self.layout == Layout::Piano || self.roll_detached {
            true => &self.roll_view,
            false => &self.view,
        }
    }

    /// The tracks whose notes the roll draws behind the one it edits.
    pub fn behind(&self) -> Vec<TrackId> {
        self.behind.tracks.iter().copied().collect()
    }

    /// The keyboard of the roll with the keyboard focus — or the first, or a
    /// default one before any roll has been drawn. For tests and QA, which
    /// mostly have one roll on screen.
    pub fn pitch(&self) -> Pitch {
        self.roll_in_front()
            .and_then(|t| self.rolls.get(&t.track))
            .map_or_else(Pitch::default, |r| r.pitch)
    }

    /// The same, to change.
    pub fn pitch_mut(&mut self) -> &mut Pitch {
        let track = self.roll_in_front().map(|t| t.track).unwrap_or(TrackId(0));
        &mut self.rolls.entry(track).or_default().pitch
    }

    /// The width of the timeline canvas as drawn last frame (zero before the
    /// first), for callers of [`View::visible`].
    pub fn canvas_width(&self) -> f32 {
        self.canvas_w
    }

    /// The height of the roll's canvas as drawn last frame (zero before the
    /// first), for callers of [`Pitch::visible`] — the roll [`App::pitch`]
    /// is of.
    pub fn roll_height(&self) -> f32 {
        self.roll_in_front()
            .and_then(|t| self.rolls.get(&t.track))
            .map_or(0.0, |r| r.h)
    }

    fn roll_in_front(&self) -> Option<PianoTarget> {
        let shown = || self.shown_targets().first().copied();
        self.piano_target().or_else(shown)
    }

    /// The clip the roll is on, if it is still in the document.
    fn clip_of(&self, target: PianoTarget) -> Option<&Clip> {
        self.session
            .document()
            .track(target.track)?
            .clips
            .iter()
            .find(|c| c.id == target.clip)
    }

    // -- the frame ---------------------------------------------------------

    /// Draw one frame. The entry point a window and a test call alike — no
    /// `eframe` in the signature, so the whole app runs under `egui_kittest`
    /// with no window and no audio device.
    pub fn frame(&mut self, ui: &mut Ui) {
        crate::arrivals::listen(ui.ctx());
        // The roll's sidebar changes its tools in place; they are saved once
        // the frame is over if it did.
        let tools = self.settings.roll_tools;
        self.clock = ui.input(|i| i.time);
        crate::auto::set_now(ui.ctx(), self.session.transient().playhead);
        self.ask_quiet();
        self.lanes.follow = self.session.prefs().lanes_follow;
        self.driver.edit.keep_pitch = self.settings.keep_pitch;
        self.lanes.can_paste =
            matches!(self.driver.edit.clipboard, applause_edit::Clipboard::Points(_));
        self.under_pointer = (self.lanes.under)
            .filter(|(_, seen)| self.clock - seen < 0.25)
            .map(|(track, _)| track);
        if let Some(t) = self.driver.edit.selection.track() {
            self.last_track = Some(t);
        }
        self.follow_the_zoom();
        crate::calm::begin(ui.ctx());
        crate::offer::set_keys(ui.ctx(), &self.keymap, self.driver.edit.focus);
        // First: a close request that arrived while there is unsaved work has
        // to be cancelled in the frame it arrived in.
        self.hold_the_door(ui.ctx());
        self.focus_the_pressed_pane(ui.ctx());
        self.drive_qa(ui.ctx());

        self.tick_qa_later(ui.ctx());

        // A QA recording runs out on its own. Before `poll`, so the stop and
        // the take it closes are absorbed by the same frame.
        if self
            .qa_until
            .is_some_and(|t| std::time::Instant::now() >= t)
        {
            self.qa_until = None;
            self.dispatch(vec![crate::Intent::act("transport.stop")]);
            if self.session.transient().recording {
                self.dispatch(vec![crate::Intent::act("transport.record")]);
            }
        }

        self.aim_keyboard();

        // Adopt whatever the audio thread got to, once, before anything is
        // drawn from it. A surface that read the playhead directly would see a
        // different one in the ruler than in the canvas.
        self.poll_default_midi();
        self.session.listen_for_hits(self.timing);
        let events = self.session.poll();
        if !events.is_empty() {
            self.driver.edit.prune(self.session.document());
        }
        self.reveal_lanes(&events);
        self.tell_of_a_take(&events);

        if let Some(&t) = self.session.take_unplayed().last() {
            if let Some(t) = self.session.document().track(t) {
                self.status = format!("No notes came in for {}, so it has no new clip", t.name);
            }
        }

        // One tick of the control surface, before the automation pass and the
        // surfaces: a knob that moved must move its fader before the fader is
        // drawn, and touch the recorder before the recorder samples.
        let done = self.driver.cc_tick(&mut self.session);
        self.absorb(done);
        let (boxes, meters) = (&self.driver.surface.boxes, &self.meters);
        if !boxes.is_empty() {
            let peak = |t| Some(meters.get(t)?.columns.iter().map(|c| c.peak).fold(crate::meter::FLOOR_DB, f32::max));
            let loud: BTreeMap<TrackId, f32> = (self.session.document().tracks.iter())
                .filter_map(|t| Some((t.id, peak(t.id)?)))
                .collect();
            let of = |t| loud.get(&t).copied().unwrap_or(crate::meter::FLOOR_DB);
            let done = self.driver.surface_tick(&mut self.session, of);
            self.absorb(done);
        }

        // One tick of live automation, at the playhead this frame is about to
        // draw. Before the surfaces, so a pass that finished on the transport
        // stop is already in the document when the lane is drawn.
        let done = self.driver.pass_tick(&mut self.session);
        self.absorb(done);

        let mut intents = self.pressed_pads();
        self.tell_colours();
        self.tend_delay();
        self.tend_looper(ui.ctx());

        // A scale chosen last frame, applied before anything is drawn.
        if let Some(zoom) = self.ctx_scale.take() {
            ui.ctx().set_zoom_factor(zoom);
        }
        // The theme the settings name, if it is not the one drawing: chosen
        // in Preferences last frame, or read from the file at startup.
        if crate::theme::current() != self.settings.theme {
            crate::theme::set(ui.ctx(), self.settings.theme);
        }
        self.scale = ui.ctx().pixels_per_point();

        // Every open plugin editor, every frame: a plugin GUI runs on timers
        // this host provides, and skipping a frame makes it stutter.
        intents.extend(self.tick_plugin_guis(ui.ctx()));

        self.feel(ui);
        self.place_prompts();
        // Only a menu asks what cannot be done, and only while it is open.
        if egui::Popup::is_any_open(ui.ctx()) {
            let refused = self.with_ctx(|reg, _, ctx| {
                (reg.all().iter().filter(|a| !(a.enabled)(ctx)))
                    .map(|a| (a.id, a.refusal(ctx)))
                    .collect()
            });
            crate::offer::set_refused(ui.ctx(), refused);
            let own = self.own_switches();
            let switches = command_bar::Switches { own: &own };
            let thrown = self.with_ctx(|reg, _, ctx| {
                (reg.all().iter()).filter_map(|a| Some((a.id, switches.of(a, ctx)?))).collect()
            });
            crate::offer::set_thrown(ui.ctx(), thrown);
        }
        // The keyboard, before anything is drawn, so this frame's paint shows
        // what a shortcut did.
        intents.extend(self.keyboard(ui.ctx()));
        // By the tempo as it is now, which a shortcut may just have changed.
        let tempo = &self.session.document().tempo;
        let seconds = self.settings.even_in_seconds;
        self.view.even_in_seconds(seconds.then_some(tempo));
        // Not at all where none of it is shown: the song is then nobody's to read.
        let wanted = self.settings.harmony.any()
            || self.sheet_showing()
            || self.loops_wanted()
            || self.sidebar.open
            || self.chart.open;
        let heard = match wanted {
            true => self.harmony.look(&self.session, ui.ctx()),
            false => Default::default(),
        };
        self.tend_loops(ui, &heard);
        self.driver.edit.heard = heard.clone();
        self.driver.edit.beat_drawn = self.view.beat_at(self.view.origin);

        let menu = egui::Panel::top("menu").show(ui, |ui| {
            let own = self.own_switches();
            let switches = command_bar::Switches { own: &own };
            let from_menu =
                self.with_ctx(|reg, keys, ctx| command_bar::menu(ui, reg, ctx, keys, switches));
            intents.extend(from_menu);
        });
        crate::calm::here(ui, menu.response.rect);

        // One project needs no strip to say which it is.
        let mut asked_of_tabs = None;
        let tabs = self.tabs();
        if tabs.len() > 1 {
            egui::Panel::top("tabs").show(ui, |ui| {
                asked_of_tabs = crate::tabs::strip(ui, &tabs);
            });
        }

        let (load, xruns) = match self.freeze_meters {
            true => (0.0, 0),
            false => (self.session.dsp_load(), self.session.health().xruns),
        };
        self.shown = (load, xruns, std::time::Instant::now());
        let seen = crate::grids::seen(ui.ctx());
        let over = matches!(self.layout, Layout::Arrange | Layout::Split);
        let timeline = over.then(|| crate::transport::Timeline {
            knife: self.knife,
            range: self.range,
            show: (crate::transport::SHOWS.into_iter())
                .map(|(verb, name)| (verb, name, self.switch(verb) == Some(true)))
                .collect(),
        });
        let plays = self.keyboard_plays();
        let mut playing = std::mem::take(&mut self.playing);
        let transport = egui::Panel::top("transport").show(ui, |ui| {
            intents.extend(
                Bar {
                    doc: self.session.document(),
                    transient: self.session.transient(),
                    prefs: self.session.prefs(),
                    grid: self.shown_grid(GridOf::Timeline),
                    notes: (seen.bare() && !self.driver.edit.linked)
                        .then(|| self.shown_grid(GridOf::Notes)),
                    looping: self.driver.edit.looping,
                    xruns: self.shown.1,
                    dsp_load: self.shown.0,
                    lost: crate::transport::Lost::of(&self.session.health()),
                    clipped: self.take_clip(),
                    follow: self.follow,
                    playing: &mut playing,
                    plays,
                    timeline,
                    audio: self.session.device().map(|d| crate::transport::Audio {
                        chip: crate::device::chip(d),
                        detail: crate::device::playing_through(d),
                    }),
                }
                .show(ui),
            );
        });
        self.playing = playing;
        crate::calm::here(ui, transport.response.rect);

        // Waiting for a controller is a *condition*, so it goes in the warning
        // slot, which stays put, rather than the status text, which the next
        // action replaces.
        let learning = self.learn_prompt();
        let project = self.project_name();
        let foot = egui::Panel::bottom("status").show(ui, |ui| {
            let said = Foot {
                panels: Panels {
                    layout: self.layout,
                    roll_detached: self.roll_detached,
                    mixer: self.mixer,
                    mixer_detached: self.mixer_detached,
                    looper: self.looper.open,
                    looper_detached: self.looper.detached,
                    modulation: self.modulation,
                    routing: self.routing,
                    graph: self.graphing.open,
                    graph_detached: self.graphing.detached,
                    locations: self.locations,
                    visualiser: self.visualising.open,
                    visualiser_detached: self.visualising.detached,
                },
                text: &self.status,
                warning: learning
                    .as_deref()
                    .or_else(|| self.capture_warning())
                    .or_else(|| self.counting_in())
                    .or_else(|| self.step.on.then_some("Typing notes — Escape to stop")),
                project: &project,
                dirty: self.session.is_dirty(),
            };
            said.show(ui)
        });
        intents.extend(foot.inner);
        crate::calm::here(ui, foot.response.rect);

        // A surface that creates something mints ids from a copy of the
        // session's allocator, written back **before** the dispatch below, so
        // an action resolved this frame cannot mint an id a gesture took.
        // And taken after the device is seen to: one that has gone files what
        // was being recorded on it, under ids of the session's own.
        self.tend_device(ui.input(|i| i.time));
        self.tend_outputs();
        self.watch_inputs(ui.ctx());
        let mut ids = self.session.ids().clone();

        // Meters are read once: `meters()` *takes* the peaks, inputs
        // included, so a second read in the same frame would report silence.
        let master_lufs = if self.metering() {
            let levels = self.session.meters();
            let master = self.session.master_level();
            let inputs = self.input_metered();
            let now = ui.input(|i| i.time);
            if !self.freeze_meters {
                self.meters.update(&levels, &inputs, master, now);
            }
            let peaks: Vec<(TrackId, f32)> = (levels.iter())
                .filter(|l| inputs.contains(&l.track))
                .map(|l| (l.track, l.input.max_peak()))
                .collect();
            self.watch_take(&peaks);
            self.session.loudness().0
        } else {
            // Nobody is looking at a meter, and a take can clip all the same.
            let transient = self.session.transient();
            if transient.playing && transient.recording {
                let peaks: Vec<(TrackId, f32)> = (self.input_metered().into_iter())
                    .map(|t| (t, self.session.input_peak(t)))
                    .collect();
                self.watch_take(&peaks);
            } else {
                self.watch_take(&[]);
            }
            f32::NEG_INFINITY
        };

        self.listen(ui.input(|i| i.time));

        // Read once, before the strips: it walks the park, and both the box and
        // every open editor want the same answer.
        let marks = crate::apart::Marks::of(&self.session);
        self.tell_of_troubles(&marks);
        // The browser down the left, beside both the arrangement and the
        // mixer: before the mixer's panel, so it runs the full height.
        let open = self.sidebar.open.then_some(self.sidebar.tab);
        if let Some(tab) = crate::sidebar_tabs::rail(ui, open) {
            intents.push(Intent::act(match open == Some(tab) {
                true => "view.toggle-sidebar",
                false => tab.verb(),
            }));
        }
        if self.sidebar.open {
            let places = self.sidebar_places();
            // The scan loads third-party code in a child process, so it waits
            // until a list of plugins is actually on screen.
            let scan = match self.sidebar.tab {
                crate::sidebar::Tab::Plugins => {
                    self.session.begin_plugin_scan();
                    self.session.poll_plugin_scan()
                }
                _ => applause_session::PluginScan::Idle,
            };
            let project = self.session.path().map(Path::to_path_buf);
            let home = self.sidebar.tab.shelf().map(|s| self.shelf_home(s));
            let recent: Vec<PathBuf> = match self.sidebar.tab {
                crate::sidebar::Tab::Projects => {
                    let list = self.settings.recent_projects.iter();
                    list.map(|r| r.path.clone()).collect()
                }
                _ => Vec::new(),
            };
            let now = self.session.previewing();
            let track = self.driver.edit.selection.track();
            let scale = self.song_key(self.session.transient().playhead);
            let volume = self.settings.browsers.volume_db;
            let before = self.settings.browsers.clone();
            let width = self.settings.window.browser_width;
            let panel = egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(width.unwrap_or(crate::sidebar::WIDTH))
                .min_size(160.0)
                .show(ui, |ui| {
                    self.sidebar.show(
                        ui,
                        crate::sidebar::Live {
                            places: &places,
                            catalogue: self.session.catalogue(),
                            scan: &scan,
                            project: project.as_deref(),
                            remembered: &mut self.settings.browsers,
                            home,
                            recent: &recent,
                            now: now.as_ref(),
                            track,
                            scale,
                        },
                    )
                });
            let size = panel.response.rect.width();
            self.note_size(ui.ctx(), "sidebar".into(), size, |w| &mut w.browser_width);
            let dropped = panel.inner;
            if self.settings.browsers.volume_db != volume {
                self.session
                    .set_preview_gain(self.settings.browsers.volume_db);
            }
            self.browsers_changed |= self.settings.browsers != before;
            intents.extend(dropped);
        }

        let showing = self.showing_editors();
        let rack_rows = self
            .rack_rows
            .unwrap_or_else(|| rack::rows_for(self.session.document()));

        let mut carried = None;
        if self.mixer {
            let mut asked = crate::rack::Asked::default();
            let console = |this: &mut Self, ui: &mut Ui| {
                let kits = this.kits.signs(&this.session);
                Mixer::new(
                    this.session.document(),
                    &this.driver.edit.selection,
                    rack_rows,
                    &this.rack_scroll,
                    &marks,
                    &showing,
                    &mut this.meters,
                    master_lufs,
                    &mut this.mixer_zoom,
                    &mut this.renaming,
                )
                .presets(this.presets.as_ref())
                .playhead(this.session.transient().playhead)
                .prefs(this.session.prefs().clone())
                .heard(&heard)
                .kits(&kits)
                .detached(this.mixer_detached)
                .inputs(crate::device::Inputs::of(
                    &this.session,
                    &this.settings.input_names,
                    &this.sockets,
                ))
                .show(ui)
            };
            if self.mixer_detached {
                let ctx = ui.ctx().clone();
                let builder = egui::ViewportBuilder::default()
                    .with_app_id(APP_ID)
                    .with_title("Mixer")
                    .with_inner_size([960.0, crate::mixer::PANEL_H + 120.0])
                    .with_window_level(self.window_level());
                asked = ctx.show_viewport_immediate(
                    egui::ViewportId::from_hash_of(MIXER_VIEWPORT),
                    builder,
                    |ui, class| {
                        if ui.input(|i| i.viewport().close_requested()) {
                            self.mixer_detached = false;
                        }
                        self.feel(ui);
                        let keys = self.own_keyboard(ui, class);
                        let mut asked = egui::CentralPanel::default()
                            .show(ui, |ui| console(self, ui))
                            .inner;
                        asked.intents.splice(0..0, keys);
                        asked.intents.extend(self.prompts_over(ui));
                        asked
                    },
                );
            } else {
                let fits = crate::mixer::PANEL_H + rack::height(rack_rows);
                let panel = egui::Panel::bottom("mixer")
                    .resizable(true)
                    // egui's default floor is a 20-point sliver. The console
                    // sheds chain rows before the fader as it shrinks, down to
                    // this.
                    .min_size(crate::mixer::MIN_PANEL_H)
                    .default_size(self.settings.window.mixer_height.unwrap_or(fits))
                    .show(ui, |ui| asked = console(self, ui));
                let size = panel.response.rect.height();
                self.note_size(ui.ctx(), "mixer".into(), size, |w| &mut w.mixer_height);
                crate::calm::here(ui, panel.response.rect);
            }
            // A strip that is picked is a track to look at in the arrangement as well.
            let picked = |i: &Intent| match i {
                Intent::Cursor(edits) => edits.iter().find_map(|e| match e {
                    applause_edit::action::Edit::Selection(sel) if sel.tracks().len() == 1 => sel.tracks().iter().next(),
                    _ => None,
                }),
                _ => None,
            };
            if let Some(track) = asked.intents.iter().find_map(picked) {
                self.lanes.sought_track = Some(track);
            }
            intents.extend(std::mem::take(&mut asked.intents));
            if let Some((track, at)) = asked.scroll {
                self.rack_scroll.insert(track, at);
            }
            if let Some(rows) = asked.rows {
                self.rack_rows = rows;
            }
            carried = asked.carry;
        }

        intents.extend(self.looper_panel(ui));
        intents.extend(self.modulation_panel(ui));
        intents.extend(self.notepad_panel(ui));

        // The arrangement and the roll — of the project in front, or of two of
        // them side by side.
        intents.extend(self.workspace(ui, &mut ids));
        if self.roll_detached {
            let targets = self.shown_targets();
            self.shown_last.clone_from(&targets);
            intents.extend(self.roll_window(ui, &targets, &mut ids));
        }
        *self.session.ids() = ids;

        // After the ids are written back: a copy mints from the session's own
        // allocator, and written over, the next copy would be given its number.
        if let Some(carry) = carried {
            intents.extend(self.carry_processor(carry));
        }

        // The plugin windows, over the panels and under the palette.
        intents.extend(self.plugin_windows(ui, &marks));
        intents.extend(self.automation_picker(ui.ctx()));

        // Preferences. Taken out of `self` for the call, because it draws from
        // the state it is about to change.
        let mut prefs_ui = std::mem::take(&mut self.prefs_ui);
        let asked = prefs_ui.show(
            ui,
            crate::prefs_ui::Live {
                settings: &self.settings,
                kept_in: self.settings_file.as_ref().map(|_| &*self.settings_shown),
                project: self.session.prefs(),
                resampling: self.session.document().resampling,
                registry: &self.driver.registry,
                apart: self.session.apart(),
                keymap: &self.keymap,
                teaching: self.looper.teaching.as_ref(),
            },
        );
        self.prefs_ui = prefs_ui;
        self.apply_settings(asked, &mut intents);

        // The device dialog. Taken out of `self` for the call, because it draws
        // from the session it is about to change.
        let mut settings = std::mem::take(&mut self.device);
        let plays = self
            .session
            .midi_plays()
            .and_then(|id| self.session.document().track(id))
            .map(|t| (t.name.clone(), t.arm));
        // Audio tracks only: a MIDI track has no input channels to choose.
        let tracks: Vec<(TrackId, String)> = self
            .session
            .document()
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .map(|t| (t.id, t.name.clone()))
            .collect();
        let midi_open = self.session.midi_ports_open();
        let says_mpe: Vec<String> =
            midi_open.iter().filter(|p| self.session.says_mpe(p)).cloned().collect();
        let boxes = &self.driver.surface.boxes;
        let mixers: Vec<(String, bool)> =
            (self.settings.mixers.iter()).map(|p| (p.clone(), boxes.is_there(p))).collect();
        let asked = settings.show(
            ui,
            crate::device::Live {
                device: self.session.device(),
                monitor: self.session.record_plan().monitor,
                tracks: &tracks,
                plan: self.session.record_plan(),
                inputs: crate::device::Inputs::of(
                    &self.session,
                    &self.settings.input_names,
                    &self.sockets,
                ),
                remember: self.session.memory_seconds(),
                cores: self.settings.cores,
                midi_open: &midi_open,
                midi_default: &self.settings.midi_inputs,
                midi_mpe: &self.settings.midi_mpe,
                midi_says_mpe: &says_mpe,
                midi_outs: self.session.midi_outs(),
                midi_clocks: &self.settings.midi_clocks,
                mixers: &mixers,
                midi_seen: self.session.health().midi_in,
                midi_plays: plays.as_ref().map(|(name, _)| name.as_str()),
                midi_in_hand: applause_session::compile::in_hand(
                    self.session.document(),
                    self.session.record_plan(),
                )
                .is_some(),
                midi_armed: plays.as_ref().is_some_and(|(_, arm)| *arm),
                delay: self.delay(),
            },
        );
        self.device = settings;
        self.apply_device(asked);
        self.show_inputs(ui, &mut intents);

        // The plugin manager. Like the picker, opening it starts the scan.
        if self.manager.open {
            self.session.begin_plugin_scan();
            let scan = self.session.poll_plugin_scan();
            let mut manager = std::mem::take(&mut self.manager);
            let asked = manager.show(ui, self.session.catalogue(), &scan);
            self.manager = manager;
            self.apply_manager(asked, &mut intents);
        }

        // The palette last, so its window is on top of every panel, and after
        // the id write-back so a prompt resolved this frame mints cleanly.
        if self.prompts_in == egui::ViewportId::ROOT {
            intents.extend(self.palette_window(ui));
        }

        intents.extend(self.routing_window(ui));
        intents.extend(self.graph_window(ui, &marks));
        intents.extend(self.locations_window(ui));
        intents.extend(self.history.show(ui, &self.session));
        self.export_window(ui);
        self.form_window(ui);
        self.chart_window(ui);
        intents.extend(self.sound_lane_window(ui));
        self.unmix_window(ui);
        intents.extend(self.visualiser_window(ui));
        intents.extend(self.loop_window(ui));
        intents.extend(self.recent_window(ui));
        intents.extend(self.picking_window(ui));
        self.tend_unpacking(ui.ctx());
        intents.extend(self.grid_panel(ui.ctx()));
        crate::hold::settle(ui.ctx());
        crate::grids::settle(ui.ctx(), seen);

        // What is sounding under the pointer, decided from the whole frame: a
        // frame that says *nothing* (the pointer came up, the roll went away)
        // is the release, which is why a preview cannot hang.
        let chord = intents.iter().rev().find_map(|i| match i {
            Intent::AuditionWith(pitches) => Some(pitches.as_slice()),
            _ => None,
        });
        self.session.audition_with(chord.unwrap_or(&[]));
        let own = intents.iter().rev().find_map(|i| match i {
            Intent::AuditionOwn(own) => Some(*own),
            _ => None,
        });
        self.session.audition_own(own.unwrap_or_default());
        self.session.audition(Self::sounding(&intents));

        // Everything above was said about the project it was drawn from, so it
        // is done before anything below can put another one in front; and of
        // these, whatever does that goes last.
        intents.sort_by_key(projects::changes_project);
        self.dispatch(intents);
        if self.follow_the_zoom() {
            ui.ctx().request_repaint();
        }

        // The file browser and the guard, over everything including the palette
        // — a question about losing work must not be behind anything.
        let chosen = self.pick_file(ui);
        self.dispatch(chosen);
        self.ask_guard(ui);
        self.tend_saves(ui);
        self.offer_recovery(ui);
        self.name_preset(ui);
        self.finish_split();
        if let Some(asked) = asked_of_tabs {
            self.apply_tabs(asked);
        }
        self.remember_project();
        self.keep_track_inputs();
        self.name_sockets();
        if let Some(text) = self.os_clipboard.take() {
            ui.ctx().copy_text(text);
        }
        self.note_as_left();
        // Not while a slider is still being dragged: once, when it is let go.
        let browsers = self.browsers_changed && !ui.input(|i| i.pointer.any_down());
        if self.settings.roll_tools != tools || browsers {
            self.browsers_changed = false;
            self.save_settings();
        }
        self.title(ui.ctx());
        self.typed_last_frame = ui.ctx().text_edit_focused();
        if let Some(wait) = self.tend_the_others() {
            ui.ctx().request_repaint_after(wait);
        }
        // A saved project's preview is made once things have been quiet a
        // while, and it is `poll` that notices.
        if self.session.song_preview_due() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
        if let Some(autosave) = self.autosave.as_mut() {
            let (wait, failed) = autosave.tick(&mut self.session, std::time::Instant::now());
            if let Some(wait) = wait {
                ui.ctx().request_repaint_after(wait);
            }
            if let Some(why) = failed {
                self.status = why;
            }
        }

        // Files from another program that were let go where nothing takes them, or nobody can
        // say where, are for the song all the same.
        if let Some(what) = crate::arrivals::left(ui.ctx()) {
            self.drop_in(what, crate::sidebar::Onto::NewTrack { at: None });
            ui.ctx().request_repaint();
        }
        crate::arrivals::hint(ui);

        // Repaint while something on screen is moving, and otherwise not at
        // all: an idle DAW should cost nothing.
        if self.wants_frames() {
            crate::pace::next(ui.ctx(), self.speed().max(self.looper_speed()));
        } else if !self.watched && self.watches() {
            // Except a glance at the meters ten times a second, if nobody else
            // is looking.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(link) = &self.qa {
            link.lock().unwrap_or_else(|e| e.into_inner()).status = self.status.clone();
        }
    }

    /// What a QA script asked of the app since its last frame — see
    /// [`crate::qa`]: actions to run, state to write down, and whether to
    /// close.
    fn drive_qa(&mut self, ctx: &egui::Context) {
        let Some(link) = self.qa.clone() else {
            return;
        };
        let (acts, dumps, quit, fakes) = {
            let mut l = link.lock().unwrap_or_else(|e| e.into_inner());
            (
                std::mem::take(&mut l.acts),
                std::mem::take(&mut l.dumps),
                l.quit,
                std::mem::take(&mut l.fakes),
            )
        };
        for line in fakes {
            let said = match &self.fake {
                Some(desk) => desk.say(&line),
                None => Err("there is no made-up card: run with --inputs N".into()),
            };
            if let Err(why) = said {
                eprintln!("qa: FAILED: {line}: {why}");
                link.lock().unwrap_or_else(|e| e.into_inner()).failures += 1;
            }
        }
        for id in acts {
            self.dispatch(vec![Intent::act(id)]);
        }
        for path in dumps {
            match self.write_dump(&path) {
                Ok(()) => eprintln!("qa: wrote {}", path.display()),
                Err(why) => {
                    eprintln!("qa: FAILED: could not write {}: {why}", path.display());
                    link.lock().unwrap_or_else(|e| e.into_inner()).failures += 1;
                }
            }
        }
        link.lock().unwrap_or_else(|e| e.into_inner()).status = self.status.clone();
        if quit && !self.leaving {
            // A script's work is never the person's: close without the
            // unsaved-changes question.
            self.leaving = true;
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
    }

    /// Everything a script might want to check, as JSON: the document, the
    /// preferences, the transport, and this window's own state.
    fn write_dump(&self, path: &std::path::Path) -> Result<(), String> {
        let edit = &self.driver.edit;
        let projects: Vec<_> = self
            .tabs()
            .into_iter()
            .map(|t| {
                serde_json::json!({
                    "id": t.id.0,
                    "name": t.name,
                    "path": t.path,
                    "dirty": t.dirty,
                    "focused": t.front,
                    "beside": t.beside,
                    "tracks": self.session_of(t.id).map(|s| s.document().tracks.len()),
                })
            })
            .collect();
        let state = serde_json::json!({
            "status": self.status,
            "projects": projects,
            "split": self.split_view().map(|(along, panes)| serde_json::json!({
                "along": format!("{along:?}"),
                "panes": panes.map(|p| p.0),
            })),
            "layout": format!("{:?}", self.layout),
            "focus": format!("{:?}", edit.focus),
            "selection": format!("{:?}", edit.selection),
            "windows": {
                "mixer": self.mixer,
                "mixer_detached": self.mixer_detached,
                "looper": self.looper.open,
                "looper_detached": self.looper.detached,
                "roll_detached": self.roll_detached,
                "modulation": self.modulation,
                "notepad": self.notepad.open,
                "routing": self.routing,
                "graph": self.graphing.open,
                "graph_detached": self.graphing.detached,
                "locations": self.locations,
                "visualiser": self.visualising.open,
                "visualiser_detached": self.visualising.detached,
                "tempo_lane": self.tempo_lane,
                "sections_lane": self.sections_lane,
            },
            "transient": self.session.transient(),
            "prefs": self.session.prefs(),
            "document": self.session.document(),
        });
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&state).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }
}

#[cfg(not(target_os = "emscripten"))]
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }

    /// A plugin's editor must be destroyed while its plugin still exists, and the
    /// program ends without taking either apart (`applause_session::leave`).
    fn on_exit(&mut self) {
        self.finish_saves();
        self.wind_up_the_others();
        self.close_all_editors();
        // A deliberate close: the guard has already asked about unsaved work,
        // so there is nothing to recover from it.
        if let Some(autosave) = self.autosave.as_mut() {
            autosave.clear(&mut self.session);
        }
        // And so nothing is left that still needs the archives this window
        // unpacked. A crash does not come through here, and its folder stays
        // for the recovery to read.
        if let Some(dir) = &self.unpacking {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// What to say of a recording that went over something: where what was there is
/// now, or where the recording is, if neither is to be seen.
fn recorded_over(events: &[applause_model::Event], passes: Passes) -> Option<String> {
    use applause_model::takes::TakeEvent;
    use applause_model::track::TrackEvent;
    use applause_model::Event;
    let over = || events.iter().any(|e| matches!(e, Event::Take(TakeEvent::Replaced { .. })));
    match passes {
        Passes::Takes => over().then(|| {
            "Recorded over what was there: it is another take now, under the track's T".into()
        }),
        Passes::Layers => events.iter().find_map(|e| match e {
            Event::Track(TrackEvent::Inserted { track, .. }) => {
                Some(format!("The new layer is on a track of its own, {}", track.name))
            }
            _ => None,
        }),
        Passes::Replace => None,
    }
}

/// What a recoverable copy is called: its project, or "Untitled".
fn recovered_name(found: &applause_session::Recoverable) -> String {
    found
        .project
        .as_deref()
        .and_then(|p| p.file_stem())
        .map_or_else(|| "Untitled".into(), |s| s.to_string_lossy().into_owned())
}

/// The first armed audio track whose input a device `width` channels wide
/// cannot supply. A free function so a test can pass a width without opening a
/// device.
fn beyond(
    width: u32,
    doc: &applause_model::document::Document,
    plan: &applause_session::RecordPlan,
) -> Option<TrackId> {
    doc.tracks
        .iter()
        .filter(|t| t.arm && t.kind == TrackKind::Audio)
        .find(|t| plan.inputs_for(t.id).iter().any(|c| *c >= width))
        .map(|t| t.id)
}

/// The clip light of a take: see [`App::watch_take`].
#[derive(Clone, Debug, Default)]
pub struct TakeClipped {
    /// The tracks whose input went over, in the order they did.
    pub tracks: Vec<TrackId>,
    /// Whether a pass was being recorded on the last frame.
    rolling: bool,
    /// Whether anything was said about it that is not to be written over.
    warned: bool,
    /// When it began, by egui's clock, and the loudest there was at each input.
    since: f64,
    loudest: std::collections::BTreeMap<TrackId, f32>,
}

/// Which tracks' notes a roll draws behind its own, and the notes.
///
/// Worked out when the song or the choice changes and not every frame: fifty
/// tracks' notes sorted is a millisecond, and a roll is drawn sixty times a
/// second.
#[derive(Default)]
pub(crate) struct BehindNotes {
    pub tracks: BTreeSet<TrackId>,
    /// The revision the notes were read at, and the notes.
    made: Option<(u64, std::sync::Arc<[piano::Behind]>)>,
}

impl BehindNotes {
    /// The notes, as of this revision of the song.
    fn notes(&mut self, session: &Session) -> std::sync::Arc<[piano::Behind]> {
        if self.tracks.is_empty() {
            self.made = None;
            return Default::default();
        }
        let now = session.revision();
        match &self.made {
            Some((at, notes)) if *at == now => notes.clone(),
            _ => {
                let doc = session.document();
                let notes: std::sync::Arc<[piano::Behind]> = (self.tracks.iter())
                    .filter_map(|t| piano::Behind::of(doc, *t))
                    .collect();
                self.made = Some((now, notes.clone()));
                notes
            }
        }
    }

    /// Show `track`'s, or stop; `None` for none of them, and every track
    /// with notes for `all`.
    fn pick(&mut self, doc: &applause_model::document::Document, which: f64) {
        self.made = None;
        if which == 0.0 {
            self.tracks.clear();
        } else if which < 0.0 {
            self.tracks = (doc.tracks.iter())
                .filter(|t| !t.clips.is_empty())
                .map(|t| t.id)
                .collect();
        } else {
            let id = (doc.tracks.iter())
                .map(|t| t.id)
                .find(|t| t.get() as f64 == which);
            if let Some(id) = id {
                if !self.tracks.remove(&id) {
                    self.tracks.insert(id);
                }
            }
        }
    }
}

/// What the note editor shows when there is nothing to edit: an instruction
/// rather than an empty panel.
///
/// **It claims the space it is centred in.** A resizable panel is as big as
/// what its contents allocate, and remembers that size: a hint that only
/// painted shrank the split pane to a sliver the first time it opened with no
/// clip selected, and it stayed one.
fn hint(ui: &mut Ui, text: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, egui::Sense::hover());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(12.0),
        theme::text_dim(),
    );
}

/// Install the theme on a fresh context. One function, so a window and a
/// snapshot test cannot end up looking different.
pub fn setup(ctx: &egui::Context) {
    theme::install(ctx);
}

/// The roll, wherever it is going — one constructor, so the full-window and
/// split-pane placements cannot drift apart.
///
/// A free function rather than a method because it borrows four *different*
/// fields of the app, which a method taking `&mut self` would merge into one.
#[allow(clippy::too_many_arguments)]
fn roll<'a>(
    session: &'a Session,
    edit: &'a applause_edit::EditState,
    view: &'a mut View,
    state: &'a mut RollState,
    ids: &'a mut IdAlloc,
    (target, open): (PianoTarget, &'a [ClipId]),
    settings: &'a mut crate::settings::Settings,
    (lane, lanes): (&'a mut piano::LaneView, &'a mut crate::auto::State),
) -> Roll<'a> {
    let fit = settings.roll_fit;
    let lines = settings.roll_tools.snap_to == SnapTo::Lines;
    let note_grid = Shown::of(edit, session.prefs(), GridOf::Notes, lines);
    Roll {
        doc: session.document(),
        sel: &edit.selection,
        transient: session.transient(),
        snap: edit.notes,
        tools: &mut settings.roll_tools,
        target,
        open,
        view,
        state,
        own_time: false,
        ids,
        focus: edit.focus,
        // The same column the arrangement's track headers occupy, so the two
        // canvases start at the same x and a shared `View` really does put a
        // tick at the same pixel in both.
        gutter: crate::arrange::HEADER_W,
        velocity: true,
        lane,
        lanes,
        param_names: None,
        detached: false,
        scale: session.prefs().scale,
        harmony: None,
        fit,
        growing: session.growing(),
        kit: None,
        more: piano::More {
            heard: Some(edit.heard.clone()),
            strip: true,
            revision: session.revision(),
            grid: Some(note_grid),
            groove: edit.groove,
            ..Default::default()
        },
    }
}

/// Live transport commands map one-to-one onto requests the driver already
/// performs, so there is no second transport path.
fn live(cmd: TransientCommand) -> Request {
    match cmd {
        TransientCommand::Play => Request::Play,
        TransientCommand::Stop => Request::Stop,
        TransientCommand::Locate { at } => Request::Locate(at),
        TransientCommand::SetRecording { recording } => Request::Record(recording),
    }
}

/// How long Applause counts as in use after the last sign of it, in seconds.
const FLOAT_HOLD: f64 = 0.6;

/// Said while an editor that has not been opened on this machine before is
/// tried out somewhere else.
const TRYING: &str = "trying this plugin's editor out before it is opened for the first time";

/// What [`App::float_windows`] remembers between frames.
#[derive(Debug, Default)]
struct Float {
    /// When one of Applause's windows last had the focus.
    seen_at: Option<f64>,
    /// When the window manager was last asked which window is active, and the
    /// plugin whose editor it was, if it was one.
    asked_at: f64,
    editor_active: Option<ProcessorId>,
    /// Whether the windows are being kept above now.
    on: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::Shape;

    /// egui's clock and its idea of the focus are from its last frame. Going by
    /// them, the editors of a minimised window stayed above every other app.
    #[test]
    fn out_of_sight_the_editors_still_let_another_app_in_front() {
        let mut app = App::new();
        let ctx = egui::Context::default();
        app.away(&ctx, 0.1, true);
        assert!(app.float.on);
        app.away(&ctx, 0.2, false);
        assert!(app.float.on, "the focus may be on its way to an editor");
        app.away(&ctx, 0.2 + FLOAT_HOLD, false);
        assert!(!app.float.on);
    }

    /// A track recording from a channel the interface does not have captures
    /// silence while everything else looks right.
    #[test]
    fn a_track_pointed_past_the_devices_last_channel_is_found() {
        use applause_model::track::Track;
        let armed = |id: u64, kind| Track {
            arm: true,
            ..Track::new(TrackId(id), kind, "t".into())
        };
        let doc = applause_model::document::Document {
            tracks: vec![
                armed(1, TrackKind::Audio),
                armed(2, TrackKind::Audio),
                armed(3, TrackKind::Midi),
            ].into(),
            ..Default::default()
        };
        let mut plan = applause_session::RecordPlan {
            inputs: vec![0],
            ..Default::default()
        };
        assert_eq!(beyond(2, &doc, &plan), None, "everything is on channel 1");

        plan.track_inputs.insert(TrackId(2), vec![5]);
        assert_eq!(
            beyond(2, &doc, &plan),
            Some(TrackId(2)),
            "channel 6 of a 2-in device"
        );
        assert_eq!(
            beyond(6, &doc, &plan),
            None,
            "and a wide enough device is fine"
        );

        // A MIDI track is never the answer: it has no input channels.
        plan.track_inputs.insert(TrackId(3), vec![9]);
        assert_eq!(beyond(6, &doc, &plan), None);
    }

    #[test]
    fn every_frontend_verb_is_one_the_app_performs() {
        // The palette and the menu bar offer these; one that `perform_own`
        // did not handle would be an entry that does nothing.
        let mut app = App::new();
        for (id, title) in verbs::VERBS {
            assert!(
                app.perform_own(id),
                "the palette offers `{title}` and nothing performs it"
            );
        }
        assert!(
            !app.perform_own("view.not-a-verb"),
            "an unknown id must not be claimed"
        );
    }

    #[test]
    fn a_frontend_verb_never_reaches_the_session() {
        // Zooming is not an edit: no command, no history entry.
        let mut app = App::demo(Shape::demo());
        let before = app.session.history().depth().0;

        app.dispatch(vec![
            Intent::act("view.zoom-in"),
            Intent::act("view.taller-tracks"),
            Intent::act("view.toggle-follow"),
        ]);

        assert_eq!(
            app.session.history().depth().0,
            before,
            "a view change entered the undo history"
        );
        assert!(!app.follow, "and it did happen");
    }

    #[test]
    fn an_unknown_action_says_so_instead_of_doing_nothing() {
        let mut app = App::new();
        app.dispatch(vec![Intent::act("clip.definitely-not-a-verb")]);
        assert!(
            app.status.contains("not an action"),
            "status was {:?}",
            app.status
        );
    }

    #[test]
    fn several_commands_from_one_gesture_are_one_undo_step() {
        // A drag that moves three clips is one thing the user did, and one
        // `Intent::Command`.
        use applause_model::clip::ClipCommand;
        let mut app = App::demo(Shape::demo());

        let track = app.session.document().tracks[0].id;
        let clips: Vec<_> = app.session.document().tracks[0]
            .clips
            .iter()
            .map(|c| c.id)
            .collect();
        assert!(
            clips.len() >= 3,
            "the fixture should give this something to move"
        );

        let before = app.session.history().depth().0;
        let starts: Vec<_> = app.session.document().tracks[0]
            .clips
            .iter()
            .map(|c| c.start)
            .collect();
        app.dispatch(vec![Intent::Command(
            clips
                .iter()
                .zip(&starts)
                .map(|(clip, start)| {
                    ClipCommand::Move {
                        track,
                        clip: *clip,
                        start: MusicalTime(start.0 + 960),
                    }
                    .into()
                })
                .collect(),
        )]);
        assert_eq!(
            app.session.history().depth().0,
            before + 1,
            "one gesture, one entry"
        );

        app.dispatch(vec![Intent::act("edit.undo")]);
        let after: Vec<_> = app.session.document().tracks[0]
            .clips
            .iter()
            .map(|c| c.start)
            .collect();
        assert_eq!(after, starts, "one undo put every clip back");
    }

    #[test]
    fn a_whole_fader_drag_is_one_undo_entry_and_is_heard_throughout() {
        // The mixer's drag emits one `Command` and then `Amend`s. Each frame's
        // value must reach the document, which *is* the live audio path, and
        // the whole drag must be one undo entry.
        // The second track: the first one's fader has a lane on it, and
        // moving that moves the lane's ride instead.
        use applause_model::track::TrackCommand;
        let mut app = App::demo(Shape::demo());
        let id = app.session.document().tracks[1].id;
        let before = app.session.document().tracks[1].gain_db;
        let entries = app.session.history().depth().0;

        app.dispatch(vec![Intent::Command(vec![TrackCommand::SetGain {
            id,
            db: -3.0,
        }
        .into()])]);
        for i in 1..=40 {
            let db = -3.0 - i as f32 * 0.2;
            app.dispatch(vec![Intent::Amend(vec![
                TrackCommand::SetGain { id, db }.into()
            ])]);
            assert_eq!(
                app.session.document().tracks[1].gain_db,
                db,
                "frame {i} of the drag never reached the document"
            );
        }

        assert_eq!(
            app.session.history().depth().0,
            entries + 1,
            "one drag, one entry"
        );
        app.dispatch(vec![Intent::act("edit.undo")]);
        assert_eq!(
            app.session.document().tracks[1].gain_db,
            before,
            "one undo went back past the whole drag"
        );
    }

    #[test]
    fn the_transport_goes_through_the_same_path_as_everything_else() {
        let mut app = App::new();
        app.dispatch(vec![Intent::Live(TransientCommand::Play)]);
        assert!(app.session.transient().playing);
        app.dispatch(vec![Intent::Live(TransientCommand::Locate {
            at: MusicalTime::note(4) * 8,
        })]);
        assert_eq!(app.session.transient().playhead, MusicalTime::note(4) * 8);
        app.dispatch(vec![Intent::Live(TransientCommand::Stop)]);
        assert!(!app.session.transient().playing);
        assert_eq!(
            app.session.history().depth().0,
            0,
            "transport is not an edit"
        );
    }

    #[test]
    fn the_roll_starts_where_the_arrangement_canvas_starts() {
        // Sharing a `View` makes the roll and the timeline agree about *ticks*.
        // Agreeing about *pixels* also needs their canvases to begin at the
        // same x, so the roll's left column is the width of the track headers.
        let mut app = App::demo(Shape::demo());
        let track = app.session.document().tracks[0].id;
        let clip = app.session.document().tracks[0].clips[0].id;
        let mut ids = app.session.ids().clone();
        let mut state = RollState::default();
        let open = [clip];
        let r = roll(
            &app.session,
            &app.driver.edit,
            &mut app.view,
            &mut state,
            &mut ids,
            (PianoTarget { track, clip }, &open),
            &mut app.settings,
            (&mut app.roll_lane, &mut app.lanes),
        );
        assert_eq!(r.gutter, crate::arrange::HEADER_W);
    }

    #[test]
    fn notes_open_on_the_tracks_that_are_selected_and_shut_again() {
        use applause_edit::{action::Edit, Selection};
        let mut app = App::demo(Shape::demo());
        let tracks = app.session.document().tracks.iter();
        let tracks: Vec<_> = tracks.filter(|t| t.kind == TrackKind::Midi).map(|t| t.id).collect();
        let before = app.view.row_h;
        let mut sel = Selection::new();
        sel.select_track(tracks[1]);
        app.dispatch(vec![
            Intent::cursor(Edit::Selection(sel)),
            Intent::act("view.toggle-inline"),
        ]);
        assert_eq!(app.note_rows.keys().copied().collect::<Vec<_>>(), [tracks[1]]);
        assert_eq!(app.own_switch("view.toggle-inline"), Some(true));
        assert_eq!(app.view.row_h, before, "the other tracks were stretched");
        // With nothing selected it shuts what there is.
        app.dispatch(vec![
            Intent::cursor(Edit::Selection(Selection::new())),
            Intent::act("view.toggle-inline"),
        ]);
        assert!(app.note_rows.is_empty());
    }

    #[test]
    fn the_roll_follows_the_selection_and_the_keyboard_picks_among_it() {
        // The selected clips are what the roll shows — one roll each — and
        // focus only says which of them has the keyboard. With nothing
        // selected, the clip the roll has the keyboard on is still shown.
        let mut app = App::demo(Shape::demo());
        let (t0, c0) = {
            let d = app.session.document();
            (d.tracks[0].id, d.tracks[0].clips[0].id)
        };
        let (t3, c3) = {
            let d = app.session.document();
            (d.tracks[3].id, d.tracks[3].clips[1].id)
        };
        assert_eq!(
            app.piano_target(),
            None,
            "nothing selected, nothing to edit"
        );

        let mut sel = applause_edit::Selection::new();
        sel.select_clip(t0, c0);
        app.driver.edit.selection = sel;
        assert_eq!(
            app.piano_target(),
            Some(PianoTarget {
                track: t0,
                clip: c0
            })
        );

        let p0 = PianoTarget {
            track: t0,
            clip: c0,
        };
        let p3 = PianoTarget {
            track: t3,
            clip: c3,
        };
        // Focus on a clip the selection has left: the selection wins.
        app.driver.edit.focus = Focus::Piano(p3);
        assert_eq!(app.piano_targets(), vec![p0]);
        assert_eq!(app.piano_target(), Some(p0));

        // Both selected: two rolls, top track first, and the focused one is
        // the one with the keyboard.
        app.driver.edit.selection.add_clip(t3, c3);
        assert_eq!(app.piano_targets(), vec![p0, p3]);
        assert_eq!(app.piano_target(), Some(p3));

        // Two clips on one track are one roll, pooled; the other track's is a
        // roll of its own.
        let c1 = app.session.document().tracks[0].clips[1].id;
        app.driver.edit.selection.add_clip(t0, c1);
        let groups = app.roll_groups(&app.piano_targets());
        assert_eq!(groups, vec![(p0, vec![c0, c1]), (p3, vec![c3])]);

        // Nothing selected: the roll stays on what it has the keyboard on.
        app.driver.edit.selection = applause_edit::Selection::new();
        assert_eq!(app.piano_targets(), vec![p3]);

        // An audio clip is not something the roll can open.
        let (ta, ca) = {
            let d = app.session.document();
            (d.tracks[1].id, d.tracks[1].audio_clips[0].id)
        };
        app.driver.edit.focus = Focus::Arrange;
        let mut sel = applause_edit::Selection::new();
        sel.select_clip(ta, ca);
        app.driver.edit.selection = sel;
        assert_eq!(
            app.piano_target(),
            None,
            "an audio clip opened in the piano roll"
        );
    }

    #[test]
    fn a_refusal_reaches_the_status_line() {
        // A key that does nothing must say why.
        let mut app = App::new();
        app.dispatch(vec![Intent::act("nonsense.not-a-verb")]);
        assert!(
            !app.status.is_empty(),
            "a refused action left the status line empty"
        );
    }
}
