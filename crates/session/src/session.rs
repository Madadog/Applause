//! **The session** — one open project, playing.
//!
//! Everything else in this crate is a part; this is the whole. It owns the
//! document and its history, the two parks, and the engine, and it is the only
//! thing that knows how they relate:
//!
//! ```text
//!   edit ──▶ History ──▶ compile ──▶ Program ──┐
//!                │                             ├──▶ Engine
//!            parks: plugins + audio ───────────┘
//!                ▲                                    │
//!                └────────── finished takes ──────────┘
//! ```
//!
//! # One rule: an edit is followed by a publish
//!
//! There is no incremental engine update — no "set gain on track 3" command
//! crossing to the audio thread. Every change recompiles the whole program and
//! swaps it, because [reconcile](applause_engine::reconcile) made that cheap
//! enough to be the only path. So the session has exactly one way to change what
//! is playing, and it is the same way a project is opened, an undo is applied,
//! and a take is absorbed — no translation of events into realtime commands,
//! and no question of which changes need a rebuild.
//!
//! # The engine is parked, not owned
//!
//! A [`Session`] does not hold its [`Engine`] directly. It holds an
//! [`EngineCell`] that either side can take from, and that is what makes the
//! same session work in both modes:
//!
//! * **No device** — the session takes the engine and renders on demand, for a
//!   bounce, a test, the CLI.
//! * **A device is open** — the callback takes it every period, and the session
//!   only ever reaches it through the two wires: [`Control`] going in,
//!   [`Shared`] coming back. Except for a bounce, which takes the engine back
//!   and leaves the callback rendering silence for the duration.
//!
//! So there is one transport path, one meter path and one publish path, and
//! neither the tests nor the CLI exercise a code path the live case doesn't.

pub(crate) mod apart;
pub(crate) mod afterwards;
pub(crate) mod lost;
mod ahead;
mod aside;
pub mod cores;
mod cut_out;
pub(crate) mod daw_project;
mod colours;
mod delay;
mod exporting;
mod filing;
mod glue;
mod growing;
mod handover;
mod in_a_row;
mod in_place;
mod hearing;
mod unmixing;
mod key;
pub mod lasting;
pub mod stems;
pub mod levels;
mod lights;
mod loop_moves;
mod looping;
mod pads;
mod previewing;
mod probes;
mod ready;
mod sampling;
mod song_preview;
mod writing;

pub use ahead::Going;
pub use exporting::{Export, Exported, HowLoud, Measured, OneSound, Progress, CEILING};
pub use growing::{Growing, Part};
pub use hearing::{Listen, Overheard};
pub use unmixing::Unmixed;
pub use applause_dsp::beat::Beat;
pub use applause_dsp::written::{Hit, Melody, Sung};
pub use levels::ClipLevel;
pub use looping::{LoopAsk, LoopNow, LoopTake, Tweak};
pub use probes::{Block, Gauge, Point, Sampled, Signal};
pub(crate) use ready::catch_up;
pub use writing::Saved;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_dsp::tune::hand::Voice;
use applause_engine::{
    BuildError, Captured, Config, Control, DisposalWorker, Engine, EngineHandle, FinishedMidi,
    Health, Monitor, NodeId, ProbePoint, ProcId, ProgramUpdate, Shared, Tap,
};
use applause_model::automation::{AutomationCommand, Message};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::{Breakpoint, Interp};
use applause_model::ids::{ClipId, IdAlloc, LaneId, LoopId, ProcessorId, TrackId};
use applause_model::note::{ExprPoint, Expression, NoteCommand};
use applause_model::package::{self, Opened};
use applause_model::plugin::{Patch, PluginCommand, PluginInstance, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{
    Command, Document, Event, History, Origin, PackageError, Passes, PrefsCommand,
    SessionPrefs, Transient, TransientCommand, TransientEvent,
};
use applause_time::{MusicalTime, TempoMap};

use applause_hosts::{GuiHome, GuiTick, HostWindow};
use applause_plugin::{ParamInfo, PluginRef};

use crate::audio::{Device, DeviceRequest, EngineCell};
use crate::catalogue::Catalogue;
use crate::compile::{compile_again, Compile, RecordPlan, Resources, Warped};
use crate::kept::Kept;
use crate::notes::{self, Played};
use crate::outside::Outside;
use crate::own_tempo::{self, Fit, Was};
use crate::peaks::Peaks;
use crate::plugins::PluginPark;
use crate::preview::Previewer;
use crate::sources::SourcePark;
use filing::sounding;

/// A note a client is holding down on a track's instrument.
///
/// The frontend-facing half of [`applause_engine::Audition`], and the reason
/// there are two: a surface names a **track**, because a track is the thing on
/// its screen. What the engine runs is a node, and which node that is is this
/// layer's business — the same reason a meter is read by `TrackId` here and by
/// `NodeId` there.
///
/// Not on the timeline, not recorded, not in any document: a preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Audition {
    pub track: TrackId,
    pub pitch: u8,
    /// How hard the key was struck. Read once, when the note starts — see
    /// [`Session::audition`].
    pub velocity: f32,
    /// The MIDI channel, counted from 0.
    pub channel: u8,
}

/// What a background plugin scan is doing, as a frontend needs to draw it.
///
/// Deliberately not a borrow of the scanner's own progress type: this is the
/// answer to "what do I put under the filter box", and everything else about
/// the scan — the cache, the worker, the quarantine — is the session's problem
/// and not a picker's.
#[derive(Clone, PartialEq, Debug)]
pub enum PluginScan {
    /// Nothing is running. Either the list is ready ([`Catalogue::is_scanned`])
    /// or nobody has asked for it yet.
    Idle,
    /// A scan is in flight. The frontend should keep repainting — nothing else
    /// will wake it when the answer lands.
    Scanning {
        done: usize,
        total: usize,
        /// The plugin being loaded right now, by name.
        now: String,
    },
}

/// Where this project lives, and how it got here.
#[derive(Clone, Debug)]
struct Home {
    /// What the user opened or last saved to — a folder or an archive.
    path: PathBuf,
    /// The folder the document's relative audio paths resolve against. For an
    /// archive this is the extraction directory, which must outlive the session.
    folder: PathBuf,
    origin: Origin,
}

/// What puts a file into the song: see `Session::import_audio_at`.
struct Brought {
    cmds: Vec<Command>,
    len: MusicalTime,
    /// What it was brought from.
    was: Option<Was>,
    /// What it is a clip of, and on which track.
    source: AudioSource,
    onto: TrackId,
}

/// One open project.
pub struct Session {
    cfg: Config,
    history: History,
    transient: Transient,
    prefs: SessionPrefs,
    ids: IdAlloc,
    /// Whose recorded passes had nothing in them, until somebody is told.
    unplayed: Vec<TrackId>,
    /// And whose had something, for the same.
    recorded: Vec<TrackId>,

    plugins: PluginPark,
    sources: SourcePark,
    /// What this machine can host. Starts as the built-ins and is filled in by
    /// [`Session::scan_plugins`] — see [`crate::catalogue`] for why the scan is
    /// a thing somebody asks for rather than something that happens.
    catalogue: Catalogue,
    /// How the looking is done: in a child process, against a cache. Held
    /// rather than made per scan so that an app can point it somewhere else
    /// once ([`Session::set_plugin_scanner`]) and have every later scan follow.
    pub(crate) scanner: applause_scan::Scanner,
    pub(crate) trials: crate::trial::Trials,
    /// A background scan in flight, polled by
    /// [`Session::poll_plugin_scan`](Session::poll_plugin_scan).
    scanning: Option<applause_scan::Running>,
    /// The plugins the user has hidden. *This machine's* list, not the
    /// project's — a colleague opening the same project should not inherit
    /// somebody else's opinion of their plugin folder.
    ignored: applause_scan::Ignored,
    /// See [`Session::unseated`].
    unseated: Vec<ProcessorId>,

    record: RecordPlan,
    growing: Vec<growing::Growing>,
    /// The recordings on disk that are not in a document: see [`aside`].
    aside: aside::Aside,
    /// What a recording becomes, and what of it is heard before it has — see
    /// [`filing`].
    filing: filing::Filing,
    writing: BTreeSet<LaneId>,
    next_take: u64,
    /// How many documents this session has held: bumped by every Open and
    /// New. See [`Session::documents`].
    documents: u64,
    /// See [`Session::identity`].
    identity: u64,
    /// The file each take has been written to, so a take is written once
    /// however many times the project is saved. See [`writing`].
    bound: BTreeMap<u64, PathBuf>,
    /// What the package on disk calls each file it was given, as of the last
    /// save, and copies made of those that have gone. See [`writing`].
    packed: HashMap<PathBuf, PathBuf>,
    kept: HashMap<PathBuf, PathBuf>,
    /// What is being written to the disk — see [`writing`]. Before the folder
    /// below, which it may be reading from.
    writes: writing::Writing,
    /// Names this session's take files apart from every other session's.
    stamp: String,
    /// Where take files are written: a folder of this session's own, until it
    /// is told another ([`Session::adopt_machine`], [`Session::set_takes_dir`]).
    takes_dir: PathBuf,
    /// Has what is on the disk at hand before it is played.
    reader: crate::on_disk::Reader,
    onward: ahead::Onward,
    /// Where what is taken out of a SoundFont is unpacked, once this session is
    /// told ([`Session::adopt_machine`], [`Session::set_unpacked_dir`]).
    unpacked_dir: Option<PathBuf>,
    /// The folder this session made up for its takes, which goes when the
    /// last session using it does — whether or not it is still the one in use.
    /// Shared with the sessions opened [beside](Session::beside) this one: a
    /// clip pasted from one project into another names the first one's take.
    _own_takes: Arc<OwnFolder>,
    /// The note a client says its pointer is holding — see
    /// [`Session::audition`]. Kept only to tell a repeat from a change, so the
    /// engine is sent one message per *movement* and not one per frame.
    auditioning: Option<Audition>,
    /// The rest of the chord last asked for with it.
    auditioning_with: applause_engine::With,
    /// What it was last told that note has of its own.
    auditioning_own: applause_engine::Own,
    /// Where each controller stood the last time anyone asked — see
    /// [`Session::moved_controllers`]. Machine-local by nature: it is a fact
    /// about a keyboard plugged into *this* computer, and it belongs to the
    /// reader rather than to the engine, because "since I last looked" is a
    /// question only the one looking can answer.
    controllers: Box<[(u32, u8)]>,

    /// Where the engine is parked. Never `Engine` directly: see the module
    /// docs, and [`EngineCell`].
    cell: Arc<EngineCell>,
    shared: Arc<Shared>,
    handle: EngineHandle,
    _disposal: DisposalWorker,
    /// See [`cores`].
    cores: cores::Cores,
    /// The open device, if there is one. Dropping it stops the audio.
    device: Option<Device>,
    request: DeviceRequest,
    /// The open MIDI input ports, if there are any. Dropping them closes them.
    ///
    /// Separate from [`Self::device`] because a keyboard is not part of a
    /// soundcard: changing the audio interface must not unplug the controller,
    /// and vice versa.
    midi: Option<crate::audio::MidiPorts>,
    /// What reads each MIDI port that has been open, by its name: a keyboard says what it
    /// is once, and its port may be opened again after that.
    readers: crate::audio::Readers,
    /// The sending end of a MIDI input this session is driving itself, if
    /// anyone has ever called [`Session::write_midi`]. There is one MIDI input,
    /// so this and `midi` are never both live.
    typed: Option<rtrb::Producer<applause_midi::RawMidi>>,
    /// The instruments outside the machine, and who keeps time by the song.
    outside: Outside,

    /// The nodes the engine is running, and the delay capacity each was built
    /// with. The capacity matters: a node whose compensating delay grew past
    /// what its buffer holds cannot be carried, because the audio thread has no
    /// way to make a buffer bigger.
    running: HashMap<NodeId, u32>,
    /// The same of the places where a chain is forked.
    running_forks: HashMap<ProcId, u32>,
    generation: u64,
    /// What compiling the song worked out that is still good.
    worked_out: Kept,
    /// A program the engine refused, so the next chance should try again.
    behind: bool,
    /// Whether what is being published was moved by a pointer still dragging it:
    /// see [`edit_all_by_hand`](Session::edit_all_by_hand).
    by_hand: bool,
    /// The last compile that failed.
    last_error: Option<BuildError>,
    /// Audio the document names that could not be read, and why.
    missing_audio: Vec<(PathBuf, String)>,

    /// The points a client is listening to — see [`Session::probe`].
    probing: probes::Probing,
    /// The keyboards a client is drawing — see [`Session::watch_notes`].
    lighting: lights::Lighting,

    home: Option<Home>,

    /// The loops being played and recorded — see [`looping`].
    looping: looping::Looping,
    /// Keys and foot switches that press something — see [`pads`].
    pads: pads::Pads,
    /// How long after the song asks for it a sound comes out of the mix, in
    /// samples: the wait for the slowest plugin.
    arrival: u32,
    /// The last while of what came in, and what has been made of it — see
    /// [`afterwards`].
    afterwards: afterwards::Afterwards,
    /// The device that went away, if one has and has not come back.
    lost: Option<lost::Lost>,
    /// How late what is recorded arrives — see [`delay`].
    delay: delay::Delay,
    colours: colours::Colours,
    /// The sockets' trims this session's engine has been told, in decibels,
    /// and whether they are recorded — see [`Self::set_input_trims`].
    trims: (Vec<f32>, bool),

    /// What a browser is auditioning — see [`crate::preview`].
    previewer: Previewer,
    /// The few seconds of audio kept in the package — see [`song_preview`].
    song_preview: song_preview::SongPreview,
    /// The song being written to a file — see [`exporting`].
    exporting: Option<exporting::Exporting>,
    /// What a track or the mix does over time, being found out — see [`hearing`].
    hearing: Option<hearing::Hearing>,
    /// A recording being taken apart — see [`unmixing`].
    unmixing: Option<unmixing::Unmixing>,
}

/// The next [`Session::identity`]. From 1, so a client can hold 0 for "no
/// project".
fn next_identity() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A folder made up for one owner, removed when the owner goes.
struct OwnFolder(PathBuf);

impl Drop for OwnFolder {
    fn drop(&mut self) {
        // Usually it was never made: nothing is written until a take is saved.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Session {
    /// A new, empty session at `cfg`, **which keeps to itself**: no plugin is
    /// hidden, and takes are given files in a temp folder of its own that goes
    /// when it does.
    ///
    /// That is what a test, a render and a fixture want, and it is the default
    /// because the other way round is a trap: a session that reads the
    /// user's hidden-plugin list and writes its takes into the user's cache
    /// makes a test run depend on the first and fill the second. The program that *is* the application on this machine says so:
    /// [`Session::adopt_machine`].
    pub fn new(cfg: Config) -> Self {
        let (cell, mut handle, disposal) = EngineCell::new(cfg);
        let previewer = Previewer::new(handle.take_preview());
        let looping = looping::Looping::new(handle.take_looper());
        handle.control(Control::Record(false));
        let shared = Arc::clone(cell.shared());
        let ignored = applause_scan::Ignored::sealed();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        // The count, because two sessions made in one tick of a coarse clock
        // would otherwise share a folder, and the first to go would take it.
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let own_takes =
            std::env::temp_dir().join(format!("applause-takes-{}-{stamp}", std::process::id()));
        Self {
            cfg,
            history: History::new(Document::default()),
            transient: Transient::default(),
            prefs: SessionPrefs::default(),
            unplayed: Vec::new(),
            recorded: Vec::new(),
            ids: IdAlloc::new(),
            plugins: PluginPark::new(&cfg),
            sources: SourcePark::new(cfg.sample_rate as u32),
            catalogue: {
                let mut c = Catalogue::builtins();
                c.hide(|p| ignored.contains(p));
                c
            },
            scanner: applause_scan::Scanner::new(),
            trials: crate::trial::Trials::default(),
            scanning: None,
            ignored,
            unseated: Vec::new(),
            record: RecordPlan::default(),
            growing: Vec::new(),
            aside: aside::Aside::default(),
            filing: Default::default(),
            writing: BTreeSet::new(),
            next_take: 1,
            documents: 0,
            identity: next_identity(),
            bound: BTreeMap::new(),
            packed: HashMap::new(),
            kept: HashMap::new(),
            writes: Default::default(),
            stamp,
            takes_dir: own_takes.clone(),
            reader: Default::default(),
            onward: Default::default(),
            unpacked_dir: None,
            _own_takes: Arc::new(OwnFolder(own_takes)),
            auditioning: None,
            auditioning_with: Default::default(),
            auditioning_own: Default::default(),
            controllers: vec![(0, 0); applause_engine::CONTROLLERS].into_boxed_slice(),
            cell,
            shared,
            handle,
            _disposal: disposal,
            cores: cores::Cores::default(),
            device: None,
            midi: None,
            readers: Default::default(),
            typed: None,
            outside: Outside::default(),
            request: DeviceRequest::default(),
            running: HashMap::new(),
            running_forks: HashMap::new(),
            generation: 0,
            worked_out: Kept::default(),
            behind: false,
            by_hand: false,
            last_error: None,
            missing_audio: Vec::new(),
            probing: probes::Probing::default(),
            lighting: lights::Lighting::default(),
            home: None,
            previewer,
            looping,
            pads: Default::default(),
            arrival: 0,
            afterwards: Default::default(),
            lost: None,
            delay: delay::Delay::default(),
            colours: colours::Colours::default(),
            trims: (Vec::new(), false),
            song_preview: Default::default(),
            exporting: None,
            hearing: None,
            unmixing: None,
        }
    }

    // --- what a client reads ------------------------------------------------

    pub fn document(&self) -> &Document {
        self.history.document()
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn transient(&self) -> &Transient {
        &self.transient
    }

    pub fn prefs(&self) -> &SessionPrefs {
        &self.prefs
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Ids for a client that needs to name something before creating it — a new
    /// clip, a new track. The session owns the allocator because it is the thing
    /// that survives an open, and an id minted twice is corruption.
    pub fn ids(&mut self) -> &mut IdAlloc {
        &mut self.ids
    }

    /// How many times the document has been replaced wholesale — by Open or
    /// New. A frontend that keeps something per project (this machine's input
    /// choices, say) compares it with the last count it saw to tell "a
    /// different project is open" from "this project was saved somewhere
    /// else", which [`Self::path`] alone cannot: both change the path.
    pub fn documents(&self) -> u64 {
        self.documents
    }

    /// The path this project was opened from or last saved to.
    pub fn path(&self) -> Option<&Path> {
        self.home.as_ref().map(|h| h.path.as_path())
    }

    /// Whether the open project came from a 1.0 file (via the importer), which
    /// a caller should know before offering to save over it.
    pub fn origin(&self) -> Origin {

        self.home.as_ref().map_or(Origin::Native, |h| h.origin)
    }

    /// Whether Save can write over the file this project came from. Not if it
    /// has none, and not if that is a 1.0 project, which 1.0 could not read
    /// after, or a bare document, which a package is not.
    pub fn saves_in_place(&self) -> bool {
        self.home.as_ref().is_some_and(|h| {
            let bare = h.path.is_file() && package::classify(&h.path) == package::Kind::Document;
            h.origin == Origin::Native && !bare
        })
    }

    /// How often a plugin has been made for this project, or was tried to be.
    pub fn plugin_tries(&self) -> u64 {
        self.plugins.tries
    }

    /// Plugins the project names that this build could not load.
    pub fn missing_plugins(&self) -> Vec<(ProcessorId, &str)> {
        self.plugins.missing()
    }

    /// What this machine can host: the built-ins, plus whatever
    /// [`scan_plugins`](Self::scan_plugins) found.
    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    /// Look at the disk for installed plugins, **waiting for the answer**.
    /// Once per session; a second call is free.
    ///
    /// **Not for a startup path, and not for a frame.** The plugins are loaded
    /// in a child process now (they cannot crash this one), but they are still
    /// loaded, and a machine with a hundred of them takes seconds. A frontend
    /// wants [`begin_plugin_scan`](Self::begin_plugin_scan); this is for a CLI,
    /// a test, and anything else with nothing to draw meanwhile.
    pub fn scan_plugins(&mut self) {
        let report = self.scanner.scan();
        self.adopt_scan(&report);
    }

    /// Start looking for plugins on a background thread, and return
    /// immediately.
    ///
    /// Idempotent and cheap: call it every frame the picker is open. Nothing
    /// happens if the scan is already done or already running, so the frontend
    /// does not have to remember which.
    pub fn begin_plugin_scan(&mut self) {
        if self.catalogue.is_scanned() || self.scanning.is_some() {
            return;
        }
        self.scanning = Some(self.scanner.clone().spawn());
    }

    /// Take delivery of a background scan: `Scanning` while one is running (the
    /// frontend should keep repainting and say so), `Idle` otherwise.
    ///
    /// The catalogue is filled in here, on the caller's thread, so a picker
    /// drawn straight after this call is drawn from the finished list. That is
    /// the whole reason this is a *poll* and not a callback: the plugin list
    /// changing halfway through a frame is a picker whose rows move under the
    /// pointer.
    pub fn poll_plugin_scan(&mut self) -> PluginScan {
        let Some(running) = &mut self.scanning else {
            return PluginScan::Idle;
        };
        if let Some(report) = running.poll() {
            if !report.skipped.is_empty()
                || !matches!(
                    report.health,
                    applause_scan::Health::Used { restarts: 0 } | applause_scan::Health::NotNeeded
                )
            {
                eprintln!("plugin scan: {}", report.summary());
            }
            self.adopt_scan(&report);
            self.scanning = None;
            return PluginScan::Idle;
        }
        let p = running.progress();
        PluginScan::Scanning {
            done: p.done,
            total: p.total,
            now: p.now.clone(),
        }
    }

    /// Let every quarantined plugin out and look again — "rescan plugins".
    ///
    /// The scan remembers what crashed it so that a broken plugin costs one
    /// scan and not every launch ([`applause_scan`]); this is the other side of
    /// that bargain. A user who has fixed their machine — installed the missing
    /// library, plugged in the dongle — needs a way to say so, and the
    /// alternative is a file in `~/.cache` they have to be told about.
    ///
    /// Returns how many were let out. The scan itself is *not* started here;
    /// the next [`begin_plugin_scan`](Self::begin_plugin_scan) does it.
    pub fn rescan_plugins(&mut self) -> usize {
        let path = self.scanner.cache_path().to_path_buf();
        let mut cache = applause_scan::Cache::load(&path);
        let freed = cache.forget_bad();
        let _ = cache.save(&path);
        self.catalogue.forget_scan();
        let ignored = &self.ignored;
        self.catalogue.hide(|p| ignored.contains(p));
        self.scanning = None;
        self.trials.forget();
        freed
    }

    /// Take a finished scan into the catalogue, **and re-apply the user's
    /// hidden list on top of it**.
    ///
    /// One function because the two must not be able to happen separately: a
    /// scan builds the offer list from scratch, so a path that adopted without
    /// re-hiding would quietly un-hide everything the moment the disk was read
    /// — which is exactly the frame in which nobody is looking at the picker.
    fn adopt_scan(&mut self, report: &applause_scan::Report) {
        self.catalogue.adopt(report);
        let ignored = &self.ignored;
        self.catalogue.hide(|p| ignored.contains(p));
        // One that the project could not load, and is there now: it was just
        // installed, or mended.
        let there = |p: &PluginRef| report.descs.iter().any(|d| d.key.plugin_ref() == *p);
        let again = self.plugins.failed(there);
        if !again.is_empty() {
            self.plugins.forget(&again);
            self.publish();
        }
    }

    /// Hide a plugin from the pickers, or show it again. Returns whether
    /// anything changed.
    ///
    /// Saved at once, because there is no other moment to save it at — this is
    /// a property of the machine, not of the project, so it is not part of what
    /// Ctrl+S writes and a user who quits without saving has still hidden it.
    ///
    /// Hiding is **not** uninstalling: a project that already names this plugin
    /// still opens, still loads it and still plays it. The alternative — a list
    /// that silently unloads plugins — would let a tidy-up in a plugin manager
    /// quietly change how somebody's mixes sound.
    pub fn set_plugin_ignored(&mut self, plugin: &PluginRef, ignore: bool) -> bool {
        if !self.ignored.set(plugin, ignore) {
            return false;
        }
        if let Err(e) = self.ignored.save() {
            eprintln!("could not save the hidden-plugin list: {e}");
        }
        let ignored = &self.ignored;
        self.catalogue.hide(|p| ignored.contains(p));
        true
    }

    /// Show every hidden plugin again. Returns how many came back.
    pub fn show_all_plugins(&mut self) -> usize {
        let n = self.ignored.clear();
        if n > 0 {
            if let Err(e) = self.ignored.save() {
                eprintln!("could not save the hidden-plugin list: {e}");
            }
            self.catalogue.hide(|_| false);
        }
        n
    }

    /// Whether this plugin is hidden. For a surface drawing a row that is not
    /// in the catalogue at all — a project that names a plugin the user has
    /// since hidden, which still plays.
    pub fn is_plugin_ignored(&self, plugin: &PluginRef) -> bool {
        self.ignored.contains(plugin)
    }

    /// Be the application on this machine: take up the user's hidden-plugin
    /// list from their config, and their choice of plugins to run in processes
    /// of their own ([`adopt_apart`](Self::adopt_apart)), and write takes into their cache
    /// ([`takes_dir`](crate::sources::takes_dir)), where an autosaved copy can
    /// still find them after a crash, and what is taken out of a SoundFont among
    /// their own files ([`folder`](crate::banks::folder)).
    ///
    /// **Only a program's `main` calls this**, straight after making the
    /// session. Everything else — tests, fixtures, a render — gets the session
    /// [`Session::new`] describes, which reads and writes nothing of the
    /// user's.
    pub fn adopt_machine(&mut self) {
        self.set_ignored_plugins(applause_scan::Ignored::load(
            applause_scan::Ignored::default_path(),
        ));
        self.adopt_apart();
        self.takes_dir = crate::sources::takes_dir();
        self.unpacked_dir = crate::banks::folder();
        colours::leave_to_chance();
        self.try_editors_out();
    }

    /// Open no plugin's editor here before another process has
    /// ([`crate::trial`]). Part of [`Session::adopt_machine`].
    pub fn try_editors_out(&mut self) {
        self.trials.0.get_or_insert_default();
    }

    /// Hand the session a hidden-plugin list somebody else owns.
    ///
    /// A new session's is [`Ignored::sealed`](applause_scan::Ignored::sealed)
    /// — in memory, saved nowhere — so that a test which hides a plugin does
    /// not hide it in the *developer's* application, permanently, in a file
    /// they have no reason to go and look at.
    pub fn set_ignored_plugins(&mut self, ignored: applause_scan::Ignored) {
        self.ignored = ignored;
        let ignored = &self.ignored;
        self.catalogue.hide(|p| ignored.contains(p));
    }

    /// Scan with this instead of the default one — a cache somewhere else, a
    /// worker binary this build ships, a shorter patience.
    ///
    /// The one thing an app cannot do through here is make the scan happen in
    /// *this* process; that decision belongs to `applause-scan` and is what it
    /// is for.
    pub fn set_plugin_scanner(&mut self, scanner: applause_scan::Scanner) {
        self.scanner = scanner;
    }

    /// Hand the session a catalogue somebody else already has.
    ///
    /// Two callers with one shape: a fixture that must not `dlopen` the machine
    /// it happens to be running on (see [`Catalogue::builtins_only`]), and a
    /// frontend that keeps one scan across the several sessions an evening's
    /// work opens rather than paying for it per project.
    pub fn set_catalogue(&mut self, catalogue: Catalogue) {
        self.catalogue = catalogue;
    }

    /// What `processor`'s parameters are — for an inspector to draw, and for an
    /// automation lane to name.
    ///
    /// Empty for a processor that failed to load, and empty for one that has
    /// never been built. The list comes from the park, which read it on the way
    /// past: the plugin itself belongs to the audio thread by now.
    ///
    /// A `value` here is where the plugin was before the document's own were put
    /// on it. Where it is now is the document's, if the document holds one.
    pub fn params(&self, processor: ProcessorId) -> &[ParamInfo] {
        self.plugins.params(processor)
    }

    /// What instruments that nobody here has made have to offer besides their first
    /// output, for tracks of their own.
    pub fn offers(&self) -> &crate::plugins::Offers {
        self.plugins.offers()
    }

    /// Where `processor` can be watched at work: how far it is turning the
    /// sound down, where its echoes are. `None` for one with nothing to show,
    /// which is every hosted plugin. See [`Watch`](crate::Watch).
    pub fn watch(&self, processor: ProcessorId) -> Option<&Arc<crate::Watch>> {
        self.plugins.watch(processor)
    }

    /// What `processor` takes its state from, for an editor that has more to ask
    /// it than its parameters say: see [`TakesState::any`](applause_plugin::TakesState::any).
    pub fn desk(&self, processor: ProcessorId) -> Option<&Arc<dyn applause_plugin::TakesState>> {
        self.plugins.desk(processor)
    }

    /// Watch exactly `these` processors, asking each for what goes with it (0
    /// for nothing). A level, not an event: an editor says it every frame it
    /// is open, and a processor nobody names costs nothing.
    pub fn look(&self, these: &[(ProcessorId, u32)]) {
        self.plugins.look(these);
    }

    /// What a plugin calls its notes, by key, if it says: a drum plugin's own
    /// drum map. Asked of the plugin each time, because the kit loaded in it
    /// may be another one since.
    pub fn note_names(&mut self, processor: ProcessorId) -> Vec<(u8, String)> {
        let handle = self.plugins.handle(processor);
        handle.map_or_else(Vec::new, |h| h.note_names())
    }

    // --- a plugin's own editor ---------------------------------------------
    //
    // A window is the one thing this crate cannot own — it has no event loop
    // and no toolkit, and a headless render must never grow one. So the
    // *negotiation* is here, where the plugin instances are, and the window
    // itself belongs to whoever has a screen: ask [`plugin_gui_home`], build a
    // window if the answer says to, hand back its id, and pump every frame.

    /// Where `processor`'s own editor wants to live, or why there is none to
    /// open (a built-in, a plugin that failed to load, one with no GUI).
    pub fn plugin_gui_home(&mut self, processor: ProcessorId) -> Result<GuiHome, String> {
        self.plugins.gui_home(processor)
    }

    /// Open `processor`'s own editor. `window` is required when its home is
    /// [`GuiHome::Embedded`]; the returned size, if any, is what the plugin
    /// wants that window to be.
    pub fn open_plugin_gui(
        &mut self,
        processor: ProcessorId,
        window: Option<HostWindow>,
        title: &str,
    ) -> Result<Option<(u32, u32)>, String> {
        let opened = self.plugins.open_gui(processor, window, title);
        if opened.is_ok() {
            self.plugins.remember_state(processor);
        }
        opened
    }

    /// See whether anything was changed in the plugins' own windows that they
    /// did not say was: a sample loaded, a wavetable drawn. It is in their state
    /// and in no parameter, and the project is then not as it was saved.
    ///
    /// It asks every plugin that has had its window open for its whole state, so
    /// it is for when the answer matters — before a project is closed — and not
    /// for every frame.
    pub fn notice_editors(&mut self) {
        if self.plugins.states_changed(None) {
            self.history.touch();
        }
    }

    /// Whether `processor`'s own editor is open and on screen.
    pub fn plugin_gui_visible(&self, processor: ProcessorId) -> bool {
        self.plugins.gui_visible(processor)
    }

    /// Whether any plugin's own editor is on screen, and so whether
    /// [`pump_plugin_guis`](Self::pump_plugin_guis) has to go on being called.
    pub fn any_plugin_gui_visible(&self) -> bool {
        self.plugins.any_gui_visible()
    }

    /// Hide `processor`'s editor, keeping it built. `false` means there was
    /// nothing to hide and the caller should close it instead.
    pub fn hide_plugin_gui(&mut self, processor: ProcessorId) -> bool {
        if self.plugins.states_changed(Some(processor)) {
            self.history.touch();
        }
        self.plugins.hide_gui(processor)
    }

    /// Destroy `processor`'s editor. Idempotent.
    pub fn close_plugin_gui(&mut self, processor: ProcessorId) {
        if self.plugins.states_changed(Some(processor)) {
            self.history.touch();
        }
        self.plugins.close_gui(processor);
    }

    /// Destroy every open editor — at teardown, before the process exits.
    pub fn close_plugin_guis(&mut self) {
        self.plugins.close_all_guis();
    }

    /// Drive every open editor for one tick. **Every frame, unconditionally.**
    ///
    /// The ticks that come back are things the host must act on: a window the
    /// user closed, a size the plugin wants, and parameters it moved that the
    /// document has not seen — the last of which a frontend turns into edits,
    /// or a knob turn in the plugin's window is lost at save time.
    pub fn pump_plugin_guis(&mut self) -> Vec<(ProcessorId, GuiTick)> {
        let mut ticks = self.plugins.pump_guis();
        let mut late = false;
        let mut raw = self.handle.pop_param_edits();
        for (processor, tick) in &mut ticks {
            late |= tick.latency.take().is_some();
            let proc = applause_engine::ProcId(processor.get());
            let values = tick.values.drain(..);
            raw.extend(values.map(|(param, value)| applause_engine::ParamEdit {
                proc,
                param,
                value: value as f32,
            }));
        }
        ticks.retain(|(_, tick)| *tick != GuiTick::default());
        if late {
            // What is compensated for is in the program.
            self.publish();
        }
        for (processor, edits) in self.self_moved_params(raw) {
            match ticks.iter_mut().find(|(id, _)| *id == processor) {
                Some((_, tick)) => tick.edits.extend(edits),
                None => ticks.push((
                    processor,
                    GuiTick {
                        edits,
                        ..GuiTick::default()
                    },
                )),
            }
        }
        ticks
    }

    /// Parameters the **plugins** moved, arriving from the audio thread.
    ///
    /// VST3 and LV2 hand a knob-turn to the host on the main thread and reach a
    /// caller through their handles, which is why [`PluginPark::pump_guis`]
    /// already carries theirs. A CLAP plugin cannot: while it is active it
    /// reports its own moves on the *audio* thread's output event queue, so
    /// they come back the way a recorded note does — streamed off the callback
    /// through a ring (see [`applause_engine::ParamEdit`]) and made sense of
    /// here. Merged into the same [`GuiTick`] so a frontend has one rule.
    ///
    /// The rules are [`keep_param_edits`], which is where they can be read and
    /// tested; this is the wire.
    fn self_moved_params(
        &mut self,
        raw: Vec<applause_engine::ParamEdit>,
    ) -> Vec<(ProcessorId, Vec<(u32, f64)>)> {
        match raw.is_empty() {
            true => Vec::new(),
            false => keep_param_edits(self.history.document(), &raw, |processor, param| {
                self.plugins.at_rest(processor, param)
            }),
        }
    }

    /// Which controllers on the live MIDI input have moved since this was last
    /// asked, and where each one now stands: `(controller, 0..=127)`.
    ///
    /// The primitive under MIDI learn, and under a binding doing anything at
    /// all. Deliberately *not* the list of moves — the list of **positions**.
    /// A knob swept while the caller was busy elsewhere reports where the hand
    /// left it, not the forty places it passed through, because a fader that
    /// replayed the forty would be chasing a hand that has already stopped.
    /// (See [`Shared::controller`](applause_engine::Shared::controller), which
    /// is where that decision is actually made and why.)
    ///
    /// Reading consumes: two callers would each see half the movement. There
    /// should be one, and in this application it is
    /// [`Driver::cc_tick`](https://docs.rs/applause-edit) once a frame.
    ///
    /// Nothing here is filtered against the document. A controller nothing is
    /// bound to still reports, because that is the one a user is about to bind.
    pub fn moved_controllers(&mut self) -> Vec<(u8, u8)> {
        let mut out = Vec::new();
        for (cc, seen) in self.controllers.iter_mut().enumerate() {
            let now = self.shared.controller(cc as u8);
            if now != *seen {
                *seen = now;
                out.push((cc as u8, now.1));
            }
        }
        out
    }

    /// Whether there is anything for [`moved_controllers`](Self::moved_controllers)
    /// to tell of. Reading this does not consume it.
    pub fn controllers_moved(&self) -> bool {
        let mut all = self.controllers.iter().enumerate();
        all.any(|(cc, seen)| self.shared.controller(cc as u8) != *seen)
    }

    /// Audio the project names that could not be read, with the reason.
    ///
    /// A clip whose file is gone plays silence, which is the only sane thing to
    /// do — but it is also indistinguishable from a clip that is *meant* to be
    /// quiet, so the fact has to be reachable. Refreshed by every republish, so
    /// a file that reappears stops being reported.
    pub fn missing_audio(&self) -> &[(PathBuf, String)] {
        &self.missing_audio
    }

    /// What the audio this session holds *looks* like — see [`crate::peaks`].
    ///
    /// A shared borrow and never a computation: the summary is made when the
    /// audio arrives, so a surface drawing sixty frames a second is doing
    /// arithmetic on numbers that are already there, and a frontend still holds
    /// no engine type.
    pub fn waveforms(&self) -> Waveforms<'_> {
        Waveforms {
            park: Some(&self.sources),
        }
    }

    /// Put audio into the park under a take number without recording it.
    ///
    /// The way in for material that came from somewhere other than this
    /// session's own recorder: a fixture with something to draw, an importer,
    /// a test that needs a take to exist. Channels rather than one buffer,
    /// because a stereo take is two.
    pub fn adopt_take(&mut self, take: u64, channels: Vec<Vec<f32>>) {
        self.sources
            .add_take(take, applause_engine::Source::new(channels));
        self.publish();
    }

    // --- what a client does -------------------------------------------------

    /// Apply one document command and republish.
    pub fn edit(&mut self, cmd: impl Into<Command>) -> Vec<Event> {
        self.edit_all([cmd.into()])
    }

    /// Apply several commands as one undo step, and republish once.
    pub fn edit_all(&mut self, cmds: impl IntoIterator<Item = Command>) -> Vec<Event> {
        let cmds = self.coloured(cmds);
        // What is kept of a mix is what its plugins are set to now, and a plugin from elsewhere
        // knows that best.
        use applause_model::routing::RoutingCommand as R;
        let keeps = |c: &Command| matches!(c, Command::Routing(R::SaveScene { .. } | R::SwapMix));
        if cmds.iter().any(keeps) {
            self.capture_plugins();
        }
        let now = self.document();
        let cmds = lasting::with_recordings(now, now, self.cfg.sample_rate as u32, cmds);
        let events = self.history.edit_all(cmds);
        self.after(events)
    }

    /// Continue the gesture already on the undo stack: apply and republish, but
    /// push no new history entry.
    ///
    /// What a dragged fader calls after its first frame. In this design the
    /// document *is* the live audio path — there is no "set gain on track 3"
    /// message to the audio thread, only a recompile and a swap, which
    /// [reconcile](applause_engine::reconcile) made cheap enough to be the only
    /// path. That is the right trade for everything except the undo stack,
    /// which would otherwise gain sixty entries a second; this is the
    /// exception, and it is one function rather than a mode.
    ///
    /// A caller opens the gesture with [`edit_all`](Self::edit_all) and
    /// continues with this. See [`History::edit_all_continuing`].
    pub fn edit_all_continuing(&mut self, cmds: impl IntoIterator<Item = Command>) -> Vec<Event> {
        let cmds = self.coloured(cmds);
        let now = self.document();
        let was = self.history.before().unwrap_or(now);
        let cmds = lasting::with_recordings(was, now, self.cfg.sample_rate as u32, cmds);
        let events = self.history.edit_all_continuing(cmds);
        self.after(events)
    }

    /// [`edit_all_continuing`](Self::edit_all_continuing), from a pointer that is
    /// dragging something at this moment.
    ///
    /// The one way in for which a processor may glide to a new value rather than
    /// land on it. A bound controller is not it: what it does is written into
    /// lanes, and has to sound the same when they are played back.
    pub fn edit_all_by_hand(&mut self, cmds: impl IntoIterator<Item = Command>) -> Vec<Event> {
        self.by_hand = true;
        let events = self.edit_all_continuing(cmds);
        self.by_hand = false;
        events
    }

    pub fn undo(&mut self) -> Vec<Event> {
        let events = self.history.undo();
        self.after(events)
    }

    pub fn redo(&mut self) -> Vec<Event> {
        let events = self.history.redo();
        self.after(events)
    }

    /// Go several steps at once, back if `by` is negative: see
    /// [`History::step`](applause_model::history::History::step).
    pub fn step(&mut self, by: isize) -> Vec<Event> {
        let events = self.history.step(by);
        self.after(events)
    }

    /// Live transport: play, stop, locate.
    ///
    /// Not a document edit and not on the undo stack — the three state classes
    /// are three types, so this one couldn't be pushed onto it even by accident.
    ///
    /// Sent over the control ring rather than called on the engine, whether or
    /// not a device is open. There is no second path to keep in agreement, and
    /// the cost when the session is driving the engine itself is that the
    /// command lands at the top of the next block instead of instantly — which
    /// is the same latency the live case has, and therefore the one the tests
    /// should be exercising.
    pub fn transport(&mut self, cmd: TransientCommand) -> Vec<TransientEvent> {
        self.want_engine();
        // Where a stop lands is a preference, and this is the one place that
        // has both the preference and the pass's start — `Transient` remembers
        // the fact and applies no policy (see `OnStop`).
        //
        // Expressed as a second, ordinary `Locate` rather than by teaching the
        // `Rolling` arm to move the playhead: that arm sends `Control::Play`
        // and nothing else, so a playhead moved there would never reach the
        // engine. A `Locate` is already understood by everything downstream.
        let rewind = match cmd {
            TransientCommand::Stop if self.transient.playing => {
                self.prefs.on_stop.target(self.transient.played_from)
            }
            _ => None,
        };
        let mut events = self.transient.apply(cmd);
        for ev in &events {
            match ev {
                // A pass that records starts with the count, if one is set.
                TransientEvent::Rolling { playing, .. } => {
                    if !*playing {
                        self.forget_going();
                    }
                    if *playing {
                        self.loops_join_song();
                        self.start_filing();
                    }
                    let control = match self.count_in() {
                        Some(count) if *playing => Control::CountIn(count),
                        _ => Control::Play(*playing),
                    };
                    self.handle.control(control)
                }
                TransientEvent::Located { playhead } => {
                    self.forget_going();
                    // The place is told by the newest tempo, so that has to be
                    // on its way.
                    self.catch_up();
                    self.locate(*playhead);
                }
                TransientEvent::RecordingChanged { recording } => {
                    self.handle.control(Control::Record(*recording));
                }
            }
        }
        if !events.is_empty() {
            self.deliver();
        }
        if events
            .iter()
            .any(|e| matches!(e, TransientEvent::RecordingChanged { .. }))
        {
            self.settle_takes();
        }
        // After the stop has been told to the engine, not instead of it: the
        // transport has to actually stop before it is moved, or the locate
        // races the last block of a pass that is still rolling.
        if let Some(at) = rewind {
            events.extend(self.transport(TransientCommand::Locate { at }));
        }
        events
    }

    /// Change a preference. Saved with the project, never undoable.
    ///
    /// The metronome and the monitor section are compiled into the program,
    /// so a change to either is a recompile; the rest is read where it is
    /// needed (the grid by the frontend, the count-in by the next pass).
    pub fn prefer(&mut self, cmd: PrefsCommand) {
        let before = self.prefs.clone();
        self.prefs.apply(cmd);
        if heard(&before) != heard(&self.prefs) {
            self.publish();
        }
        if before.looper != self.prefs.looper {
            self.set_up_looper();
        }
    }

    /// The count-in a pass starting now gets: only when recording, and only
    /// when one is set.
    fn count_in(&self) -> Option<applause_engine::CountIn> {
        let bars = self.prefs.count_in_bars;
        (self.transient.recording && bars > 0).then(|| {
            crate::compile::count_in(
                &self.history.document().tempo,
                self.transient.playhead,
                bars,
                self.cfg.sample_rate as u32,
            )
        })
    }

    /// Mark a lane as being live-written, so the program stops driving it and
    /// the performer's hand wins.
    pub fn begin_write(&mut self, lane: LaneId) {
        if self.writing.insert(lane) {
            self.publish();
        }
    }

    /// End a live write pass. The committed edit is an ordinary command; this
    /// only puts the lane back under the program's control.
    pub fn end_write(&mut self, lane: LaneId) {
        if self.writing.remove(&lane) {
            self.publish();
        }
    }

    /// Whether this lane is currently suppressed by a live pass.
    ///
    /// Readable because a missing [`end_write`](Self::end_write) is otherwise
    /// invisible: the lane simply stops playing back, for the rest of the
    /// session, with nothing to see and nothing to assert on.
    pub fn is_writing(&self, lane: LaneId) -> bool {
        self.writing.contains(&lane)
    }

    // --- playing ------------------------------------------------------------

    /// Render one block into `l`/`r`.
    ///
    /// For a session that is driving its own engine. With a device open the
    /// callback is already doing this, and calling it here would fight it for
    /// the engine and produce two half-rendered streams.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.want_engine();
        self.catch_up();
        self.cell.take().render(l, r);
        self.follow_playhead();
    }

    /// Render one interleaved block, as a device callback would.
    pub fn render_interleaved(&mut self, out: &mut [f32], channels: usize) {
        self.want_engine();
        self.catch_up();
        self.cell.take().render_interleaved(out, channels);
        self.follow_playhead();
    }

    /// Feed a block of device input, for monitoring and recording.
    pub fn write_input(&mut self, interleaved: &[f32], channels: usize) {
        self.cell.take().write_input(interleaved, channels);
    }

    /// Feed one MIDI message by hand, as an open port would.
    ///
    /// The note-shaped counterpart of [`write_input`](Self::write_input): with
    /// `render`, the two of them are the whole of driving the engine yourself,
    /// which is what a headless session is for. Without it a caller could put
    /// audio into this DAW but not notes, and the only way to play the synth
    /// was to have a keyboard plugged in.
    ///
    /// There is **one** MIDI input, so this and
    /// [`open_midi_port`](Self::open_midi_port) are alternatives rather than
    /// additions: the first message written closes an open port, and opening a
    /// port afterwards stops these arriving. Two sources into one stream would
    /// be two keyboards on one track, which sounds like a stuck voice rather
    /// than like a duplicate.
    ///
    /// The message is delivered at the top of the next block, exactly as a
    /// port's would be — so it is heard by whatever is armed *then*, not now.
    pub fn write_midi(&mut self, msg: applause_midi::RawMidi) {
        if self.typed.is_none() {
            self.midi = None;
            self.typed = Some(crate::audio::direct_input(&self.cell));
        }
        // A full ring drops, as a port's does. The alternative is blocking the
        // caller on the audio thread's progress, which is the one thing no
        // producer here may do.
        let _ = self.typed.as_mut().expect("just assigned").push(msg);
    }

    /// Play `msg` beside whatever is plugged in: what
    /// [`write_midi`](Self::write_midi) does, but an open port stays open and
    /// the two are one keyboard. For a person at the computer's own keys, who
    /// may have a hand on another keyboard as well.
    pub fn play_midi(&mut self, msg: applause_midi::RawMidi) {
        match &self.midi {
            Some(ports) => ports.join_in(msg),
            None => self.write_midi(msg),
        }
    }

    /// Render `[from, until)` as fast as the machine can — a bounce.
    ///
    /// Renders any pending pitch-preserving warp first, synchronously: an
    /// offline render outruns a background one, so without this a bounce would
    /// non-deterministically capture the varispeed fallback and two bounces of
    /// the same project would differ.
    ///
    /// With a device open this **freewheels**: the engine is taken back for the
    /// duration and the device plays silence while it renders. A bounce is not
    /// something you listen to, and sharing the engine with a callback would
    /// mean rendering the project at the speed of the audio it is not producing.
    ///
    /// A plugin that looks ahead is late, and the whole mix with it. That is
    /// taken off the front and rendered after the end, so the file begins where
    /// the song does and lacks none of it.
    ///
    /// What is not [ready](Self::get_ready) in the end is silent in it.
    pub fn bounce(&mut self, from: MusicalTime, until: MusicalTime) -> (Vec<f32>, Vec<f32>) {
        self.bounced(from, until).0
    }

    /// [`bounce`](Self::bounce), and what is not in it as it should be.
    #[allow(clippy::type_complexity)]
    fn bounced(
        &mut self,
        from: MusicalTime,
        until: MusicalTime,
    ) -> ((Vec<f32>, Vec<f32>), Result<(), String>) {
        let ready = self.before_writing();
        let (from, until) = (self.samples(from), self.samples(until));
        // Takes the engine away from the device for the duration. That is what
        // freewheeling *is*: the callback finds the cell occupied, renders
        // silence, and counts it. Nothing needs to be told to stop.
        let mut engine = self.cell.take();
        let live = settle_for_offline(&mut engine, from);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let mut keep_up = || self.plugins.catch_up(ready::PATIENCE);
        let mut run = engine.offline(from);
        run.after_each_block(&mut keep_up);
        let late = self.arrival;
        run.render(until.saturating_sub(from) + u64::from(late), &mut l, &mut r);
        drop(run);
        back_to_live(&mut engine, live);
        drop(engine);
        self.after_writing();
        l.drain(..late as usize);
        r.drain(..late as usize);
        ((l, r), ready)
    }

    /// Everything a render needs the session to have done first: the warps
    /// rendered (see [`bounce`](Self::bounce)), the current document published
    /// and caught up with, and the instruments [ready](Self::get_ready) for it.
    fn before_offline(&mut self) -> Result<(), String> {
        self.want_engine();
        self.sources.settle_warps(self.history.document());
        self.publish();
        self.catch_up();
        self.wait_for_voices(ready::PATIENCE)
    }

    /// The same for a render that is going into a file: with the plugins that are
    /// oversampled only then oversampled. [`after_writing`](Self::after_writing) is
    /// to follow, whatever comes of this; it can come again before that.
    fn before_writing(&mut self) -> Result<(), String> {
        // Whatever has the engine is called off first, which would undo this.
        self.want_engine();
        self.plugins.exporting = true;
        self.before_offline()?;
        match self.plugins.unfit() {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    /// The plugins as they are played again.
    fn after_writing(&mut self) {
        let changed = std::mem::take(&mut self.plugins.exporting) && self.plugins.stands_in();
        if !changed {
            return;
        }
        // The ones that were put by are there once the engine has let go of them
        // and that has been seen to.
        self.cell.take().drain_updates();
        self._disposal.sync();
        self.publish();
        self.catch_up();
    }

    /// Render samples `[from, until)` capturing `nodes` at `tap`, a chunk at a
    /// time, handing each chunk's captures to `each` — which takes the samples
    /// out, so nothing longer than a chunk is ever held.
    fn render_captures(
        &mut self,
        from: u64,
        until: u64,
        tap: Tap,
        nodes: &[NodeId],
        mut each: impl FnMut(&mut [Captured]) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        if let Err(why) = self.before_writing() {
            self.after_writing();
            return Err(std::io::Error::other(why));
        }
        // Whole blocks, so the chunks add up to exactly the render one piece
        // would be — see `Offline::render`. Five seconds or so of them.
        let chunk = (self.cfg.max_block * (240_000 / self.cfg.max_block.max(1))) as u64;
        let mut engine = self.cell.take();
        let live = settle_for_offline(&mut engine, from);
        let mut keep_up = || self.plugins.catch_up(ready::PATIENCE);
        let mut run = engine.offline(from);
        run.after_each_block(&mut keep_up);
        run.capture(tap, nodes);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let total = until.saturating_sub(from);
        let (mut done, mut ended) = (0, Ok(()));
        while done < total && ended.is_ok() {
            let n = chunk.min(total - done);
            run.render(n, &mut l, &mut r);
            l.clear();
            r.clear();
            ended = each(run.captures());
            done += n;
        }
        drop(run);
        back_to_live(&mut engine, live);
        drop(engine);
        self.after_writing();
        ended
    }

    /// Render `[from, until)` and write every track's own output to `dir`, one
    /// 32-bit float WAV each, named `NN-name.wav` in track order. Returns the
    /// paths written.
    ///
    /// A stem is the track's output as it is routed — after its fader, pan and
    /// plugin-delay alignment ([`Tap::PostFader`]) — so the stems of the
    /// tracks routed to master add up to the mix as it reaches the master
    /// channel, before its effects and its fader, and a bus's stem is what it
    /// was fed, processed. Each begins where the song does: how late its plugins
    /// make it is taken off, as from a [`bounce`](Self::bounce). Written as it
    /// renders, so a long song never has to fit in memory.
    pub fn export_stems(
        &mut self,
        dir: &Path,
        from: MusicalTime,
        until: MusicalTime,
    ) -> std::io::Result<Vec<PathBuf>> {
        let stems: Vec<(NodeId, PathBuf)> = self
            .history
            .document()
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.in_song())
            .map(|(i, t)| (NodeId(t.id.get()), dir.join(stem_name(i, &t.name))))
            .collect();
        let rate = self.cfg.sample_rate as u32;
        let mut writers = stems
            .iter()
            .map(|(_, path)| applause_audio_file::WavWriter::create(path, 2, rate))
            .collect::<std::io::Result<Vec<_>>>()?;
        let nodes: Vec<NodeId> = stems.iter().map(|(node, _)| *node).collect();
        let (from, until) = (self.samples(from), self.samples(until));
        let len = until.saturating_sub(from);
        // How late each is, which is not the same for all: a bus is later than
        // what is routed to it.
        if let Err(why) = self.before_writing() {
            self.after_writing();
            return Err(std::io::Error::other(why));
        }
        let late: Vec<u64> = {
            let mut engine = self.cell.take();
            engine.drain_updates();
            let program = engine.program();
            let late = |&node| program.lateness(ProbePoint::Output(node)).unwrap_or(0);
            nodes.iter().map(|n| u64::from(late(n))).collect()
        };
        let until = until + late.iter().max().copied().unwrap_or(0);
        let mut at = 0;
        self.render_captures(from, until, Tap::PostFader, &nodes, |captures| {
            let mut had = 0;
            for ((c, w), late) in captures.iter_mut().zip(&mut writers).zip(&late) {
                had = c.l.len() as u64;
                let within = |t: u64| (t.clamp(at, at + had) - at) as usize;
                let ours = within(*late)..within(late + len);
                w.write(&[&c.l[ours.clone()], &c.r[ours]])?;
                c.l.clear();
                c.r.clear();
            }
            at += had;
            Ok(())
        })?;
        for w in writers {
            w.finish()?;
        }
        Ok(stems.into_iter().map(|(_, path)| path).collect())
    }

    /// The file at `path` as something the document can name, or why it cannot be
    /// played. For a processor that plays a recording of its own.
    pub fn readable_audio(&mut self, path: &Path) -> Result<AudioSource, String> {
        let path = self.unpacked(&package::absolutize(path))?;
        Ok(self.read_audio(&path)?.0)
    }

    /// The same, and how long it is, for a path that is absolute.
    fn read_audio(&mut self, path: &Path) -> Result<(AudioSource, usize), String> {
        let source = AudioSource::File(path.to_path_buf());
        let Some(audio) = self.sources.get(&source) else {
            return Err(match self.sources.why(path) {
                Some(why) => format!("could not read {}: {why}", path.display()),
                None => format!("could not read {}", path.display()),
            });
        };
        match audio.frames() {
            0 => Err(format!("{} has no audio in it", path.display())),
            frames => Ok((source, frames)),
        }
    }

    /// Put an audio file on `track` at `at`, as long as the file is. One undo
    /// step.
    ///
    /// Read and resampled to the session's rate now, so the length is known and
    /// the first play does not wait for the disk. The clip names the file where
    /// it is; saving copies it into the project. One in a SoundFont is unpacked
    /// first ([`crate::banks`]). A track that is not an audio
    /// track gets a new one beside it, named after the file, rather than a clip
    /// the arrangement would not show.
    pub fn import_audio(
        &mut self,
        track: TrackId,
        path: &Path,
        at: MusicalTime,
    ) -> Result<Vec<Event>, String> {
        self.import_audio_at(track, path, at, Fit::No).map(|(events, _)| events)
    }

    /// The same, and one that is a loop ([`crate::own_tempo`]) is brought to what it is to
    /// `fit`, as its preview was, and is as long as its beats. With it, what it was before.
    /// A song that is empty is brought to the loop instead: [`crate::own_tempo::is_free`].
    pub fn import_audio_at(
        &mut self,
        track: TrackId,
        path: &Path,
        at: MusicalTime,
        fit: Fit,
    ) -> Result<(Vec<Event>, Option<Was>), String> {
        let brought = self.bringing(Some(track), path, at, fit, &mut None)?;
        Ok((self.edit_all(brought.cmds), brought.was))
    }

    /// Several files as one step: one after another on `track`, or with none a track each, all
    /// beginning at `at`. With it, those that could not be read, and why, and what came of
    /// their being [tracks of one song](stems).
    pub fn import_files(
        &mut self,
        track: Option<TrackId>,
        paths: &[std::path::PathBuf],
        mut at: MusicalTime,
        fit: Fit,
    ) -> (Vec<Event>, Vec<(std::path::PathBuf, String)>, stems::Together) {
        let (mut cmds, mut failed) = (Vec::new(), Vec::new());
        let mut given = None;
        let mut all = Vec::new();
        for path in paths {
            match self.bringing(track, path, at, fit, &mut given) {
                Ok(brought) => {
                    cmds.extend(brought.cmds);
                    all.push((brought.onto, path.clone(), brought.source));
                    if track.is_some() {
                        at = at + brought.len;
                    }
                }
                Err(why) => failed.push((path.clone(), why)),
            }
        }
        let mut together = stems::Together::default();
        if track.is_none() && all.len() > 1 {
            let rate = self.cfg.sample_rate;
            let heard: Vec<_> = all.iter().filter_map(|(.., s)| self.sources.get(s)).collect();
            let named = all.iter().filter_map(|(id, path, s)| {
                Some((*id, path.clone(), self.sources.get(s)?.channels()))
            });
            let sides = stems::sides(&named.collect::<Vec<_>>());
            together.sides = sides.len();
            cmds.extend(sides);
            let seconds = |s: &Arc<applause_engine::Source>| s.channel(0).len() as f64 / f64::from(rate);
            let long: Vec<f64> = heard.iter().map(seconds).collect();
            together.songs = stems::are_songs(&long) && heard.iter().all(|s| s.channels() > 1);
            let song = self.history.document();
            let free = given.is_none() && fit != Fit::No && own_tempo::is_free(song);
            if free && stems::are_one_song(&long) {
                let heard: Vec<&applause_engine::Source> = heard.iter().map(|s| &**s).collect();
                match stems::beat_of(&heard, rate) {
                    Some((bpm, first)) if stems::begins_on_it(bpm, first) => {
                        stems::go_at(&mut cmds, &song.tempo, bpm);
                        together.goes = Some(bpm);
                    }
                    Some((bpm, _)) => together.sound_like = Some(bpm),
                    None => {}
                }
            }
        }
        (self.edit_all(cmds), failed, together)
    }

    /// What puts a file on `track`, or on a new one if it is not one for sounds. `given` is
    /// the tempo that the song has from the files before it.
    fn bringing(
        &mut self,
        track: Option<TrackId>,
        path: &Path,
        at: MusicalTime,
        fit: Fit,
        given: &mut Option<TempoMap>,
    ) -> Result<Brought, String> {
        let path = self.unpacked(&package::absolutize(path))?;
        let (source, frames) = self.read_audio(&path)?;
        let free = given.is_none() && fit != Fit::No && own_tempo::is_free(self.history.document());
        let mut tempo = match given {
            Some(t) => t.clone(),
            None => self.history.document().tempo.clone(),
        };
        let mut song = tempo.bpm_at_tick(at);
        let own = self.sources.get(&source).filter(|_| fit != Fit::No).and_then(|audio| {
            let channels: Vec<&[f32]> = (0..audio.channels()).map(|c| audio.channel(c)).collect();
            let rate = self.cfg.sample_rate.into();
            let own = crate::own_tempo::of(&path, &channels, rate, song)?;
            Some((own, fit.semitones(&path, &channels, rate)))
        });
        self.ids.observe(self.history.document());
        let mut cmds: Vec<Command> = Vec::new();
        // A whole song is not stretched to anything, but the beat that somebody has from
        // somewhere says in its name what it is.
        let said = || {
            let long = frames as f64 / f64::from(self.cfg.sample_rate) > own_tempo::LONGEST;
            let name = path.file_stem()?.to_string_lossy();
            own_tempo::said_tempo(&name).filter(|_| long)
        };
        if let Some(bpm) = own.map(|(own, _)| own.bpm).or_else(said).filter(|_| free) {
            song = own_tempo::given(bpm);
            tempo = TempoMap::constant(song);
            cmds.push(TempoCommand::SetSegment { at: MusicalTime::ZERO, bpm: song }.into());
            *given = Some(tempo.clone());
        }
        let onto = match track.and_then(|t| self.history.document().track(t)) {
            Some(t) if t.kind == TrackKind::Audio => t.id,
            _ => {
                let id = self.ids.track();
                let name = path
                    .file_stem()
                    .map_or_else(|| "Audio".into(), |s| s.to_string_lossy().into_owned());
                cmds.push(
                    TrackCommand::Add {
                        id,
                        kind: TrackKind::Audio,
                        name,
                    }
                    .into(),
                );
                id
            }
        };
        let clip = self.ids.clip();
        let heard = source.clone();
        let len = match own {
            Some((own, _)) => MusicalTime::from_beats(own.beats),
            None => {
                let rate = self.cfg.sample_rate as u32;
                tempo.samples_to_ticks(tempo.ticks_to_samples(at, rate) + frames as u64, rate) - at
            }
        };
        cmds.push(
            ClipCommand::AddAudio {
                track: onto,
                clip,
                source,
                start: at,
                len,
                offset_samples: 0,
            }
            .into(),
        );
        let warp = own.map(|(own, moved)| (own.bpm / song, f64::from(moved)));
        if let Some((stretch, pitch_semitones)) = warp.filter(|w| (w.0 - 1.0).abs() > own_tempo::SAME || w.1 != 0.0) {
            let (track, algo) = (onto, applause_stretch::StretchAlgo::Spectral);
            cmds.push(ClipCommand::SetAudioStretchAlgo { track, clip, algo }.into());
            cmds.push(ClipCommand::SetAudioWarp { track, clip, stretch, pitch_semitones }.into());
        }
        Ok(Brought { cmds, len, was: own.map(|(own, moved)| Was { bpm: own.bpm, moved }), source: heard, onto })
    }

    /// What a slot sounds like right now, as a patch to keep: the parameters
    /// the document holds and, for a plugin that keeps one, its state chunk
    /// taken from the running instance. `None` for a processor the project
    /// does not have.
    pub fn patch(&mut self, processor: ProcessorId) -> Option<Patch> {
        let instance = self.history.document().processor(processor)?;
        let params = instance.params.clone();
        let saved = instance.state.clone();
        let sounds = instance.sounds.clone();
        let state = self.plugins.capture(processor).or(saved);
        Some(Patch {
            params,
            state,
            sounds,
        })
    }

    /// Put `patch` into a slot as one undo step — loading a preset.
    ///
    /// The running instance's state is captured into the document first, so
    /// that undoing the load puts back exactly what was playing rather than
    /// whatever was last saved. A plugin given a different state chunk is
    /// rebuilt from it (see `PluginPark`); one without a chunk just takes the
    /// parameters.
    pub fn load_patch(&mut self, processor: ProcessorId, patch: Patch) -> Vec<Event> {
        let Some((track, slot)) = self.capture_state(processor) else {
            return Vec::new();
        };
        self.edit(PluginCommand::SetPatch { track, slot, patch })
    }

    /// Fold what every plugin keeps to itself into the document, as part of no
    /// edit.
    fn capture_plugins(&mut self) {
        let plugins = &mut self.plugins;
        self.history.amend(|document| plugins.capture_all(document));
        self.states_moved();
    }

    /// After a capture: what a plugin did by itself is not undone with what the
    /// user did before it.
    fn states_moved(&mut self) {
        for (processor, from, to) in self.plugins.moved_on() {
            self.history.state_moved(processor, &from, &to);
        }
    }

    /// Fold one running plugin's state chunk into the document, as a save
    /// does — the first half of [`load_patch`](Self::load_patch), for a client
    /// that sends the `SetPatch` itself. Returns where the processor sits.
    pub fn capture_state(&mut self, processor: ProcessorId) -> Option<(TrackId, PluginSlot)> {
        let (track, slot) = slot_of(self.history.document(), processor)?;
        let plugins = &mut self.plugins;
        self.history
            .amend(|document| plugins.capture_one(document, track, slot, processor));
        self.states_moved();
        Some((track, slot))
    }

    /// Write the project's MIDI as a Standard MIDI File: every MIDI track's
    /// notes as they are heard, and the tempo map. See [`crate::midi_file`].
    pub fn export_midi(&self, path: &Path) -> std::io::Result<()> {
        let song = crate::midi_file::song_of(self.history.document());
        std::fs::write(
            path,
            applause_midi::smf::write(&song, crate::midi_file::FILE_PPQ),
        )
    }

    /// Read a Standard MIDI File in as new MIDI tracks, one per track of notes
    /// in the file — see [`midi_file::commands_for`](crate::midi_file::commands_for)
    /// for where they land and when the tempo comes with them. One undo step.
    pub fn import_midi(&mut self, path: &Path) -> Result<Vec<Event>, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        let song = applause_midi::smf::read(&bytes)
            .map_err(|e| format!("{} is not a MIDI file: {e}", path.display()))?;
        if song.tracks.is_empty() {
            return Err(format!("{} has no notes in it", path.display()));
        }
        let name = path
            .file_stem()
            .map_or_else(|| "MIDI".into(), |s| s.to_string_lossy().into_owned());
        // Past every id the document holds, however it came by them.
        self.ids.observe(self.history.document());
        let cmds =
            crate::midi_file::commands_for(&song, self.history.document(), &mut self.ids, &name);
        Ok(self.edit_all(cmds))
    }

    /// Read a MIDI file into one clip on `track`, starting at `at` — see
    /// [`midi_file::commands_onto`](crate::midi_file::commands_onto). One undo
    /// step. Refused for a track that is not a MIDI track.
    pub fn import_midi_onto(
        &mut self,
        path: &Path,
        track: TrackId,
        at: MusicalTime,
    ) -> Result<Vec<Event>, String> {
        match self.history.document().track(track) {
            Some(t) if t.kind == applause_model::track::TrackKind::Midi => {}
            Some(t) => return Err(format!("{} is not a MIDI track", t.name)),
            None => return Err(format!("no such track {track}")),
        }
        let bytes =
            std::fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        let song = applause_midi::smf::read(&bytes)
            .map_err(|e| format!("{} is not a MIDI file: {e}", path.display()))?;
        if song.tracks.iter().all(|t| t.notes.is_empty()) {
            return Err(format!("{} has no notes in it", path.display()));
        }
        self.ids.observe(self.history.document());
        let cmds = crate::midi_file::commands_onto(&song, track, at, &mut self.ids);
        Ok(self.edit_all(cmds))
    }

    /// Bounce a track in place: render its source and inserts, bypass them,
    /// and put the render on the track instead.
    ///
    /// What the instrument and its effects cost stops being paid, and
    /// everything after them — fader, pan, sends, gain and pan automation —
    /// still works on the result, so the track sounds the same and mixes the
    /// same. The clips that made it are muted, not removed. One undo step, and
    /// undoing it thaws the track. The render is a take, saved with the
    /// project like a recording.
    ///
    /// Refused for a track other tracks feed: their audio would be baked into
    /// the render and then arrive a second time through the route.
    pub fn freeze(&mut self, track: TrackId) -> Result<Vec<Event>, String> {
        let doc = self.history.document();
        let Some(t) = doc.track(track) else {
            return Err(format!("there is no track {track}"));
        };
        let fed = doc.tracks.iter().any(|o| {
            track.is_master() // by all of them
                || o.route == applause_model::routing::Route::Track(track)
                || o.sends.iter().any(|s| s.dest == track)
        });
        if fed {
            return Err(format!(
                "{} is fed by other tracks; freezing it would bake theirs in",
                t.name
            ));
        }
        if doc.hearing(track).next().is_some() {
            return Err(format!(
                "sounds of {} are on tracks of their own; freezing it would silence those",
                t.name
            ));
        }
        if t.instrument.as_ref().is_some_and(|p| p.plugin.is_outside()) {
            return Err(format!(
                "{} plays an instrument outside the computer; record what comes back from it instead",
                t.name
            ));
        }
        let mut bypass = Vec::new();
        if t.instrument.as_ref().is_some_and(|p| !p.bypass) {
            bypass.push(PluginSlot::Instrument);
        }
        for (i, fx) in t.fx.iter().enumerate() {
            if !fx.bypass {
                bypass.push(PluginSlot::Fx(i));
            }
        }
        if bypass.is_empty() {
            return Err(format!("{} has no instrument or effect to freeze", t.name));
        }
        // What the chain delayed its output by, so the render can be put back
        // where the sound belongs: once the chain is bypassed, nothing delays
        // it any more.
        let name = t.name.clone();
        if let Err(why) = self.before_writing() {
            self.after_writing();
            return Err(why);
        }
        let t = self.history.document().track(track);
        let late = |p: &PluginInstance| u64::from(self.plugins.latency(p.id));
        let latency = t.map_or(0, |t| t.lateness(late));

        // The whole song, and for as long after it as anything rings on.
        let rate = self.cfg.sample_rate as u32;
        let end = self.samples(self.end()) + latency;
        let least = (end + u64::from(rate) * FREEZE_TAIL_SECONDS) as usize;
        let until = end + u64::from(rate) * FREEZE_TAIL_MOST;
        let quiet = rate as usize;
        let mut rang_out = false;
        let node = NodeId(track.get());
        let (mut l, mut r) = (Vec::new(), Vec::new());
        self.render_captures(0, until, Tap::PreFader, &[node], |captures| {
            for c in captures.iter_mut() {
                l.append(&mut c.l);
                r.append(&mut c.r);
            }
            let still = |s: &[f32]| s[s.len() - quiet..].iter().all(|x| x.abs() <= SILENT);
            rang_out = l.len() >= least.max(quiet) && still(&l) && still(&r);
            match rang_out {
                true => Err(std::io::ErrorKind::Interrupted.into()),
                false => Ok(()),
            }
        })
        .or_else(|e| if rang_out { Ok(()) } else { Err(e.to_string()) })?;
        let skip = (latency as usize).min(l.len());
        l.drain(..skip);
        r.drain(..skip);

        // Silence at either end is not worth keeping. The front is trimmed only
        // to a sample a tick lands on exactly, so the clip starts where its
        // audio does to the sample.
        let audible = |s: &f32| s.abs() > SILENT;
        let last = l.iter().rposition(audible).max(r.iter().rposition(audible));
        let Some(last) = last else {
            return Err(format!("{name} rendered nothing to freeze"));
        };
        l.truncate(last + 1);
        r.truncate(last + 1);
        let first = l
            .iter()
            .position(audible)
            .min(r.iter().position(audible))
            .unwrap_or(0) as u64;
        let mut start = self.ticks(first);
        while start > MusicalTime::ZERO && self.samples(start) > first {
            start -= MusicalTime(1);
        }
        let lead = self.samples(start) as usize;
        l.drain(..lead);
        r.drain(..lead);
        let len = self.ticks(lead as u64 + l.len() as u64) - start;

        let take = self.mint_take();
        self.sources
            .add_take(take, applause_engine::Source::new(vec![l, r]));
        self.ids.observe(self.history.document());
        let clip = self.ids.clip();
        let doc = self.history.document();
        let t = doc.track(track).expect("checked above");
        let mut cmds: Vec<Command> = bypass
            .into_iter()
            .map(|slot| {
                PluginCommand::SetBypass {
                    track,
                    slot,
                    bypass: true,
                }
                .into()
            })
            .collect();
        // The render already has the input stage in it.
        if t.input_trim_db != 0.0 {
            cmds.push(TrackCommand::SetInputTrim { id: track, db: 0.0 }.into());
        }
        if t.polarity {
            cmds.push(
                TrackCommand::SetPolarity {
                    id: track,
                    invert: false,
                }
                .into(),
            );
        }
        let clips = t.clips.iter().map(|c| (c.id, c.muted));
        let audio = t.audio_clips.iter().map(|c| (c.id, c.muted));
        for (id, muted) in clips.chain(audio) {
            if !muted {
                cmds.push(
                    ClipCommand::SetMuted {
                        track,
                        clip: id,
                        muted: true,
                    }
                    .into(),
                );
            }
        }
        cmds.push(
            ClipCommand::AddAudio {
                track,
                clip,
                source: AudioSource::Take(take),
                start,
                len,
                offset_samples: 0,
            }
            .into(),
        );
        Ok(self.edit_all(cmds))
    }

    /// Bounce and write a stereo WAV of 16 bits.
    pub fn export(
        &mut self,
        path: &Path,
        from: MusicalTime,
        until: MusicalTime,
    ) -> std::io::Result<()> {
        self.get_ready().map_err(std::io::Error::other)?;
        let ((l, r), ready) = self.bounced(from, until);
        ready.map_err(std::io::Error::other)?;
        applause_audio_file::write_stereo(path, &l, &r, self.cfg.sample_rate as u32)
    }

    /// The same, every sample as it was rendered: 32-bit float.
    pub fn export_float(
        &mut self,
        path: &Path,
        from: MusicalTime,
        until: MusicalTime,
    ) -> std::io::Result<()> {
        self.get_ready().map_err(std::io::Error::other)?;
        let ((l, r), ready) = self.bounced(from, until);
        ready.map_err(std::io::Error::other)?;
        applause_audio_file::write_stereo_f32(path, &l, &r, self.cfg.sample_rate as u32)
    }

    /// Where the last thing in the project ends — what a "bounce the song"
    /// command means by "the song".
    pub fn end(&self) -> MusicalTime {
        let doc = self.history.document();
        let mut end = MusicalTime::ZERO;
        // What the song is compared with is not the song.
        for track in doc.strips().filter(|t| t.in_song()) {
            for clip in &track.clips {
                end = end.max(clip.start + clip.len);
            }
            for clip in &track.audio_clips {
                end = end.max(clip.start + clip.len);
            }
            // A fade drawn out past the last clip is part of the song.
            for lane in &track.lanes {
                if let Some(last) = lane.curve.points().last() {
                    end = end.max(last.at);
                }
            }
        }
        end
    }

    // --- the device ---------------------------------------------------------

    /// Open an audio device and hand it the engine.
    ///
    /// The session **reconfigures itself to the device**, not the other way
    /// round: whatever rate it actually runs at becomes the session's, every
    /// plugin is rebuilt at it, and every source is reloaded resampled to it.
    /// That is not a courtesy — a plugin activated at one rate and fed at
    /// another is silently the wrong pitch, and a source resampled for the old
    /// rate is silently the wrong speed.
    pub fn open_device(&mut self, req: DeviceRequest) -> Result<&Device, applause_io::IoError> {
        // Stop the old device first. Two streams on one ALSA device is an
        // error, and on anything else it is two monitor paths for one project.
        self.device = None;
        let resolved = crate::audio::resolve(self.cfg, &req)?;
        self.reconfigure(resolved.cfg);
        let device = crate::audio::open(&self.cell, resolved, &req)?;
        self.request = req;
        self.device = Some(device);
        self.lost = None;
        // What the last device complained of as it went is not this one's.
        applause_io::take_trouble();
        Ok(self.device.as_ref().expect("just assigned"))
    }

    /// Open a device that is not a soundcard: the caller drives the
    /// [`Player`](crate::Player) it gets back, as a callback would, and
    /// captures into the ring. See [`Device::by_hand`].
    ///
    /// Everything else about it is a device — the engine is reached only
    /// through the callback, and [`hand_over`](Self::hand_over) moves it.
    pub fn open_device_by_hand(&mut self, cfg: Config) -> (crate::Player, rtrb::Producer<f32>) {
        self.device = None;
        self.reconfigure(cfg);
        let (device, player, input) = Device::by_hand(self.cfg, &self.cell);
        self.device = Some(device);
        self.lost = None;
        (player, input)
    }

    /// Stop the audio and take the engine back. The project is untouched: this
    /// is closing a window onto it, not closing it.
    pub fn close_device(&mut self) {
        self.device = None;
        // Stopped on purpose is not lost.
        self.lost = None;
        self.loops_fall_silent();
    }

    /// Open a MIDI input port, so what is played on it reaches armed tracks —
    /// **as well as** any already open: two keyboards, or a keyboard and a pad
    /// controller, play together.
    ///
    /// Independent of the audio device on purpose — a keyboard is not part of
    /// the soundcard, and changing one should not close the other. Returns the
    /// port's own name, which is not always the string that was asked for.
    ///
    /// Every open port is re-opened into a fresh ring (see
    /// [`MidiPorts::open`](crate::audio::MidiPorts::open)), so a note held on
    /// one of them is released — a port change is rare, and a voice left
    /// hanging is worse than one cut short.
    pub fn open_midi_port(&mut self, name: &str) -> Result<&str, applause_io::IoError> {
        let mut names = self.midi_ports_open();
        // Opened once: two connections to one port is every note twice, which
        // sounds like a stuck voice rather than like a duplicate.
        let had = names.len();
        if !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
        let failed = self.reopen_midi(&names);
        if let Some((_, why)) = failed.into_iter().find(|(n, _)| n == name) {
            return Err(why);
        }
        let ports = &self.midi.as_ref().expect("the port just opened").ports;
        // The one asked for: the new last port, or the one it already was.
        let at = match names.len() > had {
            true => ports.len() - 1,
            false => ports
                .iter()
                .position(|p| p.name == name)
                .unwrap_or(ports.len() - 1),
        };
        Ok(&ports[at].name)
    }

    /// Close one MIDI input port, leaving the others open.
    pub fn close_midi_port_named(&mut self, name: &str) {
        let names: Vec<String> = self
            .midi_ports_open()
            .into_iter()
            .filter(|n| n != name)
            .collect();
        for (port, why) in self.reopen_midi(&names) {
            eprintln!("MIDI port {port:?} did not reopen: {why}");
        }
    }

    /// Open exactly these ports, in one fresh ring. What would not open.
    fn reopen_midi(&mut self, names: &[String]) -> Vec<(String, applause_io::IoError)> {
        // Closed first, all of them, so a port is never connected twice.
        self.midi = None;
        self.typed = None;
        let (ports, failed) = crate::audio::MidiPorts::open(&self.cell, names, &mut self.readers);
        self.midi = ports;
        failed
    }

    /// Have what comes from the open port `name` read as from a keyboard that bends every
    /// note by itself ([`applause_midi::mpe`]), or only if it says that it is one.
    pub fn tell_mpe(&mut self, name: &str, told: bool) {
        if let Some(reader) = self.readers.get(name) {
            reader.lock().unwrap_or_else(|e| e.into_inner()).tell(told);
        }
    }

    /// Whether the keyboard on the port `name` has said that it is such a one.
    pub fn says_mpe(&self, name: &str) -> bool {
        let says = |r: &std::sync::Arc<std::sync::Mutex<applause_midi::mpe::Reader>>| {
            r.lock().unwrap_or_else(|e| e.into_inner()).says()
        };
        self.readers.get(name).is_some_and(says)
    }

    /// Close every MIDI port. Every sounding voice is released — see
    /// [`Engine::set_midi_input`](applause_engine::Engine::set_midi_input).
    pub fn close_midi_port(&mut self) {
        self.midi = None;
        self.typed = None;
        self.cell.take().set_midi_input(None);
    }

    /// The first open MIDI port, if there is one — "is a keyboard plugged
    /// in" for a caller that does not care which.
    pub fn midi_port(&self) -> Option<&str> {
        self.midi
            .as_ref()
            .and_then(|m| m.ports.first())
            .map(|p| p.name.as_str())
    }

    /// Every open MIDI port, by name, in the order they were opened.
    pub fn midi_ports_open(&self) -> Vec<String> {
        self.midi.as_ref().map(|m| m.names()).unwrap_or_default()
    }

    /// The MIDI ports this machine has to send to, as of a moment ago.
    pub fn midi_outs(&self) -> &[String] {
        self.outside.seen()
    }

    /// Whether the port of this name is there and being sent to.
    pub fn midi_out_is_open(&self, name: &str) -> bool {
        self.outside.is_open(name)
    }

    /// The ports the clock is sent to: where the song is, for a drum machine or a
    /// sequencer to go along with.
    pub fn midi_clocks(&self) -> &[String] {
        self.outside.clocks()
    }

    /// Send it to these, whether or not they are there.
    pub fn set_midi_clocks(&mut self, ports: Vec<String>) {
        self.outside.set_clocks(ports, &self.cell);
    }

    /// Take `ports` for the ones the machine has to send to.
    pub fn pretend_midi_outs(&mut self, ports: Box<dyn crate::outside::Ports>) {
        self.outside.pretend(ports);
    }

    /// Whether *anything* is feeding the MIDI input.
    ///
    /// Broader than [`midi_port`](Self::midi_port) and not a synonym for it: a
    /// session being driven by [`write_midi`](Self::write_midi) has a live input
    /// and no port, which is what a headless client and every test that plays a
    /// note look like. A frontend asking "could a controller reach me" wants
    /// this one; a frontend asking "which port did the user pick" wants the
    /// other.
    pub fn has_midi_input(&self) -> bool {
        self.midi.is_some() || self.typed.is_some()
    }

    /// The open device, if there is one.
    pub fn device(&self) -> Option<&Device> {
        self.device.as_ref()
    }

    /// Say what was asked for, of a device opened [by hand](Self::open_device_by_hand).
    pub fn remember_request(&mut self, request: DeviceRequest) {
        self.request = request;
    }

    /// The open device, to say of one driven by hand what it is to be taken
    /// for ([`Device::pretend`]).
    pub fn device_mut(&mut self) -> Option<&mut Device> {
        self.device.as_mut()
    }

    /// What was asked for last, which is not always what was opened — a picker
    /// should show the request and the [`Device`] side by side.
    pub fn device_request(&self) -> &DeviceRequest {
        &self.request
    }

    /// Samples a second, of what is played and of every source held.
    pub fn sample_rate(&self) -> f32 {
        self.cfg.sample_rate
    }

    /// Move the whole session to a new sample rate.
    ///
    /// What [`open_device`](Self::open_device) does when the hardware turns out
    /// to run at something other than what was asked for, available on its own
    /// for a bounce at a rate the monitoring path isn't using — an album master
    /// at 96 k from a session monitored at 48.
    ///
    /// Not cheap: every plugin is re-instantiated and every source is re-read
    /// and resampled, because both are rate-specific and a plugin fed at a rate
    /// it wasn't activated for is silently the wrong pitch.
    pub fn set_sample_rate(&mut self, rate: u32) {
        self.reconfigure(Config {
            sample_rate: rate as f32,
            ..self.cfg
        });
    }

    /// Rebuild the engine for a new [`Config`].
    ///
    /// Everything sized by it has to be rebuilt: the engine's buffers, every
    /// plugin instance (activated at a sample rate), and — if the rate moved —
    /// every source, which was resampled to the old one on the way in.
    ///
    /// The [`EngineCell`] survives, so a device callback already holding it
    /// picks up the new engine on its next block rather than playing a dead
    /// one, and a display holding the [`Shared`] does not go blank.
    fn reconfigure(&mut self, cfg: Config) {
        if cfg == self.cfg {
            return;
        }
        self.want_engine();
        // What was being played is closed and filed at the rate it was played.
        let (_, going) = self.settle_loops();
        // And so is a take: it is in the engine that is about to go. The song
        // rolls on in the new one, into takes with numbers of their own.
        if self.shared.is_recording() || self.handle.takes_pending() {
            self.handle.control(Control::Play(false));
            self.collect_takes();
        }
        self.record.takes.clear();
        self.number_takes();
        let rate_changed = cfg.sample_rate != self.cfg.sample_rate;
        if rate_changed {
            // Where the clips begin in their recordings was counted at this one.
            self.history.state_rate(self.cfg.sample_rate as u32);
        }
        self.cfg = cfg;
        let (mut handle, disposal) = self.cell.install(cfg);
        self.previewer.rewire(handle.take_preview());
        self.rewire_loops(handle.take_looper());
        self.handle = handle;
        self.outside.rewire(&self.cell);
        self.forget_delay();
        self.forget_memory();
        self.forget_cores();
        let recording = self.transient.recording;
        self.handle.control(Control::Record(recording));
        self._disposal = disposal;
        self.reprobe();
        self.rewatch();
        // Nothing is running on the new engine, so nothing can be carried into
        // it: every cell the next publish builds must be a fresh one.
        self.running.clear();
        self.running_forks.clear();
        // `retune`, not `rebuild`: the publish below does the reconcile, and its
        // handover is the one that reaches the engine. What they have in them
        // goes into the document first, which is what they are built from.
        self.capture_plugins();
        self.plugins.retune(&cfg);
        if rate_changed {
            self.sources.retune(cfg.sample_rate as u32);
            self.looping.park.retune();
        }
        self.publish();
        // A new engine starts stopped at zero, and the transport is the
        // session's state rather than the engine's — so it has to be told
        // again. Without this, changing the sample rate silently stops the
        // music, which reads as a broken device rather than a lost message.
        self.locate(self.transient.playhead);
        self.handle.control(Control::Play(self.transient.playing));
        self.deliver();
        self.resume_loops(going);

        // The new engine has no MIDI port: the ring's consumer went with the
        // old one, and a `Consumer` cannot be taken back out of a dropped
        // engine. So the port is re-opened. Without this, changing the sample
        // rate silently unplugs the keyboard — which looks exactly like a
        // broken controller, since everything else still works.
        let ports = self.midi_ports_open();
        if !ports.is_empty() {
            for (name, why) in self.reopen_midi(&ports) {
                eprintln!("MIDI port {name:?} did not survive the device change: {why}");
            }
        } else if self.typed.is_some() {
            // Same problem, same fix, for the input this session drives itself:
            // the ring's consumer went with the old engine, so the producer left
            // here writes into nothing.
            self.typed = Some(crate::audio::direct_input(&self.cell));
        }
    }

    // --- what the audio thread says -----------------------------------------

    /// Every metered track's levels since the last call, after its fader and
    /// at its input — see [`TrackLevels`].
    ///
    /// Reading clears the peaks — a peak is "the loudest since you last
    /// looked", so a display polling at frame rate cannot miss a transient
    /// between frames. There should therefore be exactly one caller, and it
    /// should read the input from here rather than from
    /// [`Self::input_peak`], which this has already cleared.
    pub fn meters(&self) -> Vec<TrackLevels> {
        self.shared
            .take_meters()
            .into_iter()
            .map(|m| TrackLevels {
                track: TrackId(m.node.0),
                out: Level::from(m.out),
                input: Level::from(m.input),
            })
            .collect()
    }

    /// The highest peak [`meters`](Self::meters) and
    /// [`master_level`](Self::master_level) have to tell of, and the
    /// [`dsp_load`](Self::dsp_load), without clearing any of it: whether it is
    /// worth a frame to show.
    pub fn glance(&self) -> (f32, f32) {
        self.shared.glance()
    }

    /// The master bus's level after its fader. Reading clears the peaks.
    pub fn master_level(&self) -> Level {
        Level::from(self.shared.take_master())
    }

    /// One track's post-fader peak since the last read.
    pub fn peak(&self, track: TrackId) -> f32 {
        self.shared.take_peak(NodeId(track.get()))
    }

    /// One track's pre-fader input peak — live while it is armed, including
    /// with the transport stopped.
    pub fn input_peak(&self, track: TrackId) -> f32 {
        self.shared.take_input_peak(NodeId(track.get()))
    }

    /// Hold no more than this many samples of recordings in memory, and have the longest on the
    /// disk from there on. It begins at half a gigabyte of them.
    pub fn hold_at_most(&mut self, samples: usize) {
        self.sources.enough = samples;
    }

    /// How many samples of recordings are held in memory.
    pub fn holding(&self) -> usize {
        self.sources.holding()
    }

    /// Where the audio thread has actually got to, in samples.
    ///
    /// Not the same as `transient().playhead`, which is the *model's* — that
    /// one only moves when [`poll`](Self::poll) adopts this one, so it is
    /// stable for the duration of a UI frame instead of changing under a
    /// redraw.
    pub fn engine_playhead(&self) -> u64 {
        self.shared.playhead()
    }

    /// Whether the engine has taken up the transport yet. Lags
    /// `transient().playing` by however long the command takes to cross —
    /// a block, live.
    pub fn engine_playing(&self) -> bool {
        self.shared.playing()
    }

    /// Where the engine is parked, for a host that is not the built-in device
    /// backend: a JACK client, a plugin wrapper, a test standing in for a
    /// soundcard.
    ///
    /// The contract is [`EngineCell`]'s — take it with `try_take` on a realtime
    /// thread and render silence when it is occupied, because the session takes
    /// it back for a bounce.
    pub fn cell(&self) -> Arc<EngineCell> {
        Arc::clone(&self.cell)
    }

    /// Momentary, short-term and gated integrated loudness of the master, LUFS.
    pub fn loudness(&self) -> (f32, f32, f32) {
        self.shared.loudness()
    }

    /// Begin a fresh loudness measurement.
    pub fn reset_loudness(&mut self) {
        self.handle.control(Control::ResetLoudness);
        self.deliver();
    }

    /// Release every sounding voice, now.
    ///
    /// The escape hatch for a hung note, which nothing else can reach: the
    /// note-off that would have ended it is an event on a timeline, and what
    /// has gone wrong is that nothing is consuming events there any more.
    pub fn panic(&mut self) {
        self.previewer.stop();
        self.outside.panic();
        self.handle.control(Control::Panic);
        // A previewed note is silenced with the rest of them, and what the
        // client is *holding* is deliberately not forgotten here — on either
        // side. This field mirrors the engine's, and the two only ever move
        // together, through `audition`. Clearing one of them would make the
        // next identical level look like a change to this side and like a
        // repeat to the other, which is a key that cannot be pressed again
        // until it has been let go. Panic wins until the gesture ends.
        self.deliver();
    }

    /// Sound a note on a track's instrument, now, for as long as it is asked
    /// for — or `None` for silence.
    ///
    /// **Say what should be sounding, every frame**, rather than sending a
    /// note-on once and remembering to send its note-off. Repeating what is
    /// already sounding costs nothing (nothing is sent), and a surface that
    /// stops asking — because the pointer came up, or because the panel it was
    /// drawn in is gone — releases the note by saying nothing. That is a
    /// preview that cannot hang, and hanging is the entire failure mode here.
    ///
    /// One note, because one pointer. A client with a chord to play has the
    /// live MIDI path ([`Session::write_midi`]), which goes to whatever is
    /// armed rather than to a named track.
    ///
    /// **A preview is not a performance**: this never reaches a take, however
    /// the transport is set, and never appears in a bounce — drawing a note
    /// while recording must not put a second one in the take underneath it.
    ///
    /// Velocity is read when the note starts. A level that differs only in
    /// velocity is the same note still held — retriggering per frame would be
    /// a machine gun rather than a preview.
    pub fn audition(&mut self, note: Option<Audition>) {
        let same = match (self.auditioning, note) {
            (Some(a), Some(b)) => {
                (a.track, a.pitch, a.channel) == (b.track, b.pitch, b.channel)
            }
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.want_engine();
        self.auditioning = note;
        self.handle
            .control(Control::Audition(note.map(|n| applause_engine::Audition {
                node: NodeId(n.track.get()),
                pitch: n.pitch,
                velocity: n.velocity,
                channel: n.channel,
            })));
        self.deliver();
    }

    /// The other pitches of the chord being auditioned: they sound with
    /// [`audition`](Self::audition)'s note, on its track and as hard, while
    /// it does. A level, said every frame as that is; an empty list is one
    /// note alone. Call it **before** `audition`, so that a chord starts as
    /// a chord.
    pub fn audition_with(&mut self, pitches: &[u8]) {
        let with = applause_engine::With::of(pitches);
        if with == self.auditioning_with {
            return;
        }
        self.auditioning_with = with;
        self.handle.control(Control::AuditionWith(with));
        self.deliver();
    }

    /// The bend, the modulation and the pressure of the note being
    /// auditioned and of the chord with it: a line heard while it is drawn. A
    /// level, said every frame as they are, and before
    /// [`audition`](Self::audition) likewise.
    pub fn audition_own(&mut self, own: applause_engine::Own) {
        if own == self.auditioning_own {
            return;
        }
        self.auditioning_own = own;
        self.handle.control(Control::AuditionOwn(own));
        self.deliver();
    }

    /// The other pitches of the chord last said to be sounding.
    pub fn auditioning_with(&self) -> &[u8] {
        self.auditioning_with.pitches()
    }

    /// What was last said by it.
    pub fn auditioning_own(&self) -> applause_engine::Own {
        self.auditioning_own
    }

    /// The note a client is holding, if any — what it last asked for and this
    /// session passed on.
    pub fn auditioning(&self) -> Option<Audition> {
        self.auditioning
    }

    /// Counters for everything that should not be happening — xruns, dropped
    /// commands, lost takes, faults.
    pub fn health(&self) -> Health {
        self.shared.health()
    }

    /// Peak DSP load since the last read; `1.0` is the whole callback budget.
    pub fn dsp_load(&self) -> f32 {
        self.shared.take_load()
    }

    /// Catch up with the audio thread: adopt the playhead it has reached, file
    /// any recording it has finished, and retry a publish it refused.
    ///
    /// The once-per-frame call for a client. With a device open it is the *only*
    /// thing pulling the session forward, because nothing else here runs per
    /// block any more.
    pub fn poll(&mut self) -> Vec<Event> {
        if let Some(device) = &mut self.device {
            device.tend();
        }
        self.tell_delay();
        let lead = self.device.as_ref().map_or(std::time::Duration::ZERO, Device::ahead);
        self.outside.tend(lead);
        self.tend_writing();
        self.tend_memory();
        self.follow_playhead();
        self.catch_up();
        if self.sources.tend_warps(self.history.document()) {
            self.publish();
        }
        // The disk has enough to do while something is recorded onto it.
        if !(self.transient.recording && self.transient.playing) && self.sources.tend_long(&self.takes_dir) {
            self.publish();
        }
        self.tend_going();
        self.reader.goes_to(self.goes_to());
        self.reader.follow(self.engine_playhead());
        self.tend_preview();
        self.tend_song_preview();
        let mut events = self.absorb_takes();
        self.follow_takes();
        self.hear_ahead();
        if !self.transient.recording {
            self.settle_takes();
        }
        events.extend(self.tend_loops());
        events
    }

    // --- recording ----------------------------------------------------------

    /// Whether the song's recordings are to be listened to, beside the song, for where
    /// something is struck in them, so that [`Waveforms::struck`] can say it.
    pub fn listen_for_hits(&mut self, on: bool) {
        self.sources.listen(on);
    }

    /// What is sung in a recording, once it has been listened to, which is done beside the
    /// song from when this is asked on: [`poll`](Self::poll) brings it.
    pub fn voice(&mut self, source: &AudioSource) -> Option<Arc<Voice>> {
        self.sources.voice(source)
    }

    /// Whether a clip is waiting to be stretched. [`poll`](Self::poll) brings it, so
    /// somebody has to go on calling that until it is there.
    pub fn stretching(&self) -> bool {
        self.sources.stretching()
    }

    /// Whether a take is on its way: being recorded, or ended and not here yet.
    /// [`poll`](Self::poll) brings it, so somebody has to go on calling that,
    /// with the song stopped or not.
    pub fn take_due(&self) -> bool {
        self.handle.takes_pending()
    }

    /// Which device input channels an armed track records from, by default.
    pub fn set_inputs(&mut self, inputs: Vec<u32>) {
        self.record.inputs = inputs;
        self.publish();
    }

    /// Record `track` from these channels instead of the default — or `None`
    /// to put it back on the default.
    ///
    /// This is what lets two microphones reach two tracks in one pass.
    ///
    /// A choice, not a request: whether the device is *wide* enough to have
    /// that channel is a separate question, answered by whoever opens it —
    /// [`RecordPlan::width`] says how wide it would have to be.
    pub fn set_track_input(&mut self, track: TrackId, channels: Option<Vec<u32>>) {
        match channels {
            Some(channels) => self.record.track_inputs.insert(track, channels),
            None => self.record.track_inputs.remove(&track),
        };
        self.publish();
    }

    /// A new audio track that records from these inputs, armed: one edit, and
    /// the input is its own from the first block, so its meter never shows
    /// what the default input had.
    pub fn add_track_recording(&mut self, id: TrackId, name: String, channels: Vec<u32>) -> Vec<Event> {
        self.record.track_inputs.insert(id, channels);
        self.edit_all([
            Command::from(TrackCommand::Add {
                id,
                kind: TrackKind::Audio,
                name,
            }),
            TrackCommand::SetArm { id, arm: true }.into(),
        ])
    }

    /// Record only between these two places, however long the song rolls
    /// either side of them — or with `None`, wherever Record is on. A punch:
    /// the bar that was fluffed is played again with a run-up, and nothing
    /// before or after it is touched.
    ///
    /// The song's, as the loop is ([`Document::punch`]): saved with it, and
    /// an edit that undo takes back. An empty or backward stretch is none.
    pub fn set_punch(&mut self, punch: Option<(MusicalTime, MusicalTime)>) {
        let punch = punch.filter(|(from, until)| until > from && *from >= MusicalTime::ZERO);
        if self.history.document().punch != punch {
            self.edit(match punch {
                Some((start, end)) => applause_model::transport::TransportCommand::SetPunch { start, end },
                None => applause_model::transport::TransportCommand::ClearPunch,
            });
        }
        self.record.punch = self.history.document().punch;
    }

    /// Whether armed tracks monitor their input through the strip.
    pub fn set_monitoring(&mut self, monitor: bool) {
        self.record.monitor = monitor;
        self.publish();
    }

    /// When `track`'s input is heard through its strip — or `None` to do as
    /// the [default](Self::set_monitoring) says.
    pub fn set_track_monitoring(&mut self, track: TrackId, hear: Option<crate::Monitoring>) {
        let was = match hear {
            Some(hear) => self.record.track_monitor.insert(track, hear),
            None => self.record.track_monitor.remove(&track),
        };
        if was != hear {
            self.publish();
        }
    }

    /// The input channels of the open device, every one, as `(peak since the
    /// last look, RMS)`: for a picker that shows which socket is alive before
    /// anything records from it. Asking is what makes the audio thread measure
    /// them, so somebody has to [say](Self::watch_inputs) they are looking.
    pub fn input_levels(&self) -> Vec<Level> {
        let width = self.device.as_ref().map_or(0, |d| d.input_channels);
        let mut levels: Vec<Level> = (self.shared.take_inputs().into_iter())
            .map(|(peak, rms)| Level {
                peak: [peak, 0.0],
                rms: [rms, 0.0],
                channels: 1,
            })
            .collect();
        levels.resize(
            width.min(applause_engine::MAX_INPUTS),
            Level {
                channels: 1,
                ..Level::default()
            },
        );
        levels
    }

    /// Whether anybody is looking at [`input_levels`](Self::input_levels).
    /// Unwatched, the inputs cost the audio thread nothing.
    pub fn watching_inputs(&self) -> bool {
        self.shared.inputs_watched()
    }

    /// Say whether anybody is looking at the inputs' levels.
    pub fn watch_inputs(&self, on: bool) {
        if self.shared.inputs_watched() != on {
            self.shared.watch_inputs(on);
        }
    }

    /// The loudest of the device's inputs, left for
    /// [`input_levels`](Self::input_levels) to find.
    pub fn glance_inputs(&self) -> f32 {
        self.shared.glance_inputs()
    }

    /// Tell the session which track the user is working on, so a keyboard can
    /// follow it.
    ///
    /// Live MIDI reaches whatever is armed; when nothing is, it reaches this
    /// instead — see [`compile::live_midi_reaches`](crate::compile::live_midi_reaches)
    /// for the whole rule. A frontend calls this from its *selection*, which
    /// the session deliberately knows nothing else about.
    ///
    /// Unchanged is free: a selection moves on every click, and republishing a
    /// program per click would be a graph swap per click.
    pub fn set_midi_target(&mut self, track: Option<TrackId>) {
        if self.record.midi_target == track {
            return;
        }
        self.record.midi_target = track;
        self.publish();
    }

    /// Say whose instrument is in hand, if one is: that track is played by the
    /// keyboard before any that is armed, until recording is switched on — see
    /// [`compile::in_hand`](crate::compile::in_hand). As
    /// [`set_midi_target`](Self::set_midi_target), and unchanged is free here
    /// too.
    pub fn set_midi_in_hand(&mut self, track: Option<TrackId>) {
        if self.record.midi_in_hand == track {
            return;
        }
        self.record.midi_in_hand = track;
        self.publish();
    }

    /// Which track a keyboard is actually playing right now — the one whose
    /// instrument is in hand, else the armed one if there is one, else the
    /// target, and nothing if there is none of them.
    ///
    /// The answer to "does my keyboard play this?", derived rather than stored
    /// so a frontend cannot show a different one from the engine's.
    pub fn midi_plays(&self) -> Option<TrackId> {
        let doc = self.history.document();
        let armed = || {
            let mut tracks = doc.tracks.iter();
            tracks.find(|t| t.arm && t.kind == applause_model::track::TrackKind::Midi)
        };
        crate::compile::live_midi_reaches(doc, &self.record).or_else(|| armed().map(|t| t.id))
    }

    /// Where the next pass will record from, and whether it is being monitored.
    ///
    /// A frontend that kept its own copy of "channel 3, monitoring on" would be
    /// one copy away from showing the wrong one — the plan is also reset by a
    /// device change and re-planned by arming, neither of which the frontend
    /// did. So the checkbox reads this rather than remembering what it last
    /// sent.
    pub fn record_plan(&self) -> &RecordPlan {
        &self.record
    }

    /// Take every recording the engine has finished and put it on the timeline.
    ///
    /// What one becomes that goes over what is there is the user's to say, and
    /// worked out in [`filing`]: as takes, N passes round a loop make one group
    /// with N members, and the one you are hearing is the last one you played.
    /// A take over empty timeline is just a clip.
    ///
    /// **A batch sees itself.** The document is not written until the end, so a
    /// call that collects two finished passes has to remember the first one to
    /// comp the second against it — otherwise they arrive as rivals. A short
    /// loop hands over several passes between two polls.
    pub fn absorb_takes(&mut self) -> Vec<Event> {
        let mut cmds = Vec::new();
        let mut stale = false;
        // The song as it is with the takes before this one in it: several can
        // arrive at once, and each lies over the last.
        let mut doc: Option<Document> = None;
        while let Some(take) = self.handle.pop_take() {
            self.memory_is_filed();
            let track = TrackId(take.node.0);
            stale |= self.top_up_takes(track);
            stale |= self.arrived(|id| id == take.id);
            self.heard_of(take.id);
            self.sources.add_take(take.id.0, Arc::clone(&take.source));
            let sound = filing::Sound {
                track,
                take: take.id.0,
                start: take.start,
                frames: take.frames,
            };
            let broken_off = self.broken_off(track, take.start, take.frames);
            let doc = doc.get_or_insert_with(|| self.history.document().clone());
            self.file(doc, filing::Pass::Sound(sound), broken_off, &mut cmds);
            self.recorded.push(track);
        }
        while let Some(take) = self.handle.pop_midi_take() {
            self.memory_is_filed();
            let track = TrackId(take.node.0);
            stale |= self.top_up_takes(track);
            stale |= self.arrived(|id| id == take.id);
            self.heard_of(take.id);
            let broken_off = self.broken_off(track, take.start, take.frames);
            let doc = doc.get_or_insert_with(|| self.history.document().clone());
            let had = cmds.len();
            self.file(doc, filing::Pass::Notes(take), broken_off, &mut cmds);
            match cmds.len() == had {
                true => self.unplayed.push(track),
                false => self.recorded.push(track),
            }
        }
        if cmds.is_empty() {
            // A pass nobody played into produces no commands and so would
            // return before the republish below — taking a freshly minted take
            // id with it, and the next pass would find nothing to record into.
            if stale {
                self.publish();
            }
            return Vec::new();
        }
        let events = self.history.edit_all(cmds);
        self.forget_layers();
        self.after(events)
    }

    /// The tracks that recorded a pass with nothing played in it, which leaves
    /// nothing on the timeline, since this was last asked.
    pub fn take_unplayed(&mut self) -> Vec<TrackId> {
        std::mem::take(&mut self.unplayed)
    }

    /// The tracks that recorded a pass with something in it since this was last
    /// asked, one for each pass.
    pub fn take_recorded(&mut self) -> Vec<TrackId> {
        std::mem::take(&mut self.recorded)
    }

    /// Whether closing this project now would lose something: an edit that is
    /// not saved, or a take that is being recorded or has not arrived, which is
    /// not in the document yet for [`is_dirty`](Self::is_dirty) to know of.
    pub fn has_unsaved_work(&self) -> bool {
        let t = &self.transient;
        let armed = || self.history.document().tracks.iter().any(|t| t.arm);
        self.is_dirty() || (t.playing && t.recording && armed()) || self.take_due()
    }

    /// End what is being recorded and put it on the timeline, as pressing Stop
    /// and waiting for it does. Nothing if nothing is.
    pub fn finish_recording(&mut self) -> Vec<Event> {
        let rolling = self.transient.playing && self.transient.recording;
        if !rolling && !self.take_due() {
            return Vec::new();
        }
        self.transport(TransientCommand::Stop);
        let events = self.collect_takes();
        if self.transient.recording {
            self.transport(TransientCommand::SetRecording { recording: false });
        }
        events
    }

    /// Wait for the takes of a song that has just been told to stop, and file
    /// them: milliseconds, and no longer than [`handover::TAKE_PATIENCE`].
    fn collect_takes(&mut self) -> Vec<Event> {
        // Told here, and not left to the callback: there may be none, or it
        // may be about to go.
        self.cell.take().drain_control();
        let mut events = self.absorb_takes();
        let deadline = std::time::Instant::now() + handover::TAKE_PATIENCE;
        while (self.shared.is_recording() || self.handle.takes_pending())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
            events.extend(self.absorb_takes());
        }
        events
    }

    /// Mint the take id the *next* pass on this track will need.
    ///
    /// [`number_takes`](Self::number_takes) mints [`PASSES_AHEAD`]; without this
    /// the pass after those finds none and records nothing at all. Called as
    /// each finished pass is absorbed, so the list stays as far ahead however
    /// long the recording runs.
    ///
    /// **Appended, never rebuilt**: `NodeCell::take_slot` is an index into this
    /// list, and re-ordering it would re-point a pass already in progress at
    /// somebody else's take.
    fn top_up_takes(&mut self, track: TrackId) -> bool {
        if !self.record.takes.contains_key(&track) {
            return false;
        }
        // Minted before the borrow, `mint_take` wanting `&mut self` too.
        let next = self.mint_take();
        match self.record.takes.get_mut(&track) {
            Some(takes) => {
                takes.push(next);
                true
            }
            None => false,
        }
    }

    /// A finished MIDI pass, as the commands that put it on the timeline.
    ///
    /// The clip covers the *pass*, not the notes: a performance that began with
    /// a count-in or ended on a held rest keeps the shape the performer heard,
    /// and trimming it is an edit they can make afterwards. A pass nobody played
    /// into produces nothing at all — an empty clip is not a recording, it is
    /// evidence that arming pointed at the wrong track.
    fn performance(&mut self, take: FinishedMidi) -> (Option<ClipId>, Vec<Command>) {
        let mut played = notes::assemble(&take.events, take.start, take.start + take.frames);
        if let Some(from) = self.next_begins(&take) {
            notes::leave_to_the_next(&mut played, from, take.frames);
        }
        // Struck as it ended, which leaves it no length.
        played.retain(|p| p.start < take.frames);
        let moved = notes::controllers(&take.events, take.start);
        if played.is_empty() && moved.is_empty() {
            return (None, Vec::new());
        }
        let track = TrackId(take.node.0);
        let start = self.ticks(take.start);
        let end = self.ticks(take.start + take.frames);

        // The wheels and the pedals, first: they are lanes rather than a clip,
        // and a pass that moved a controller and played nothing is still a pass
        // worth keeping — which is what a volume ride or a filter sweep played
        // over an existing part *is*.
        let mut cmds: Vec<Command> = Vec::new();
        for lane in moved {
            cmds.extend(self.recorded_lane(track, lane, take.start, start, end));
        }
        if played.is_empty() {
            return (None, cmds);
        }

        let clip = self.ids.clip();
        cmds.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start,
                len: end - start,
            }
            .into(),
        );
        // Converted through the tempo map at absolute positions and
        // subtracted, not converted as a duration: a note played across a
        // tempo change lasts a different number of ticks at each end, and a
        // duration converted at one tempo would be the wrong length by
        // exactly the amount the tempo moved.
        let place = |p: Played| {
            let at = self.ticks(take.start + p.start);
            let len = self.ticks(take.start + p.start + p.len) - at;
            let pressed = (p.pressed.iter()).map(|&(frame, value)| {
                (self.ticks(take.start + p.start + frame) - at, value)
            });
            let line = |said: &[(u64, f32)], near: f32| {
                let drawn = notes::drawn(said, self.cfg.sample_rate, near).into_iter();
                let mut points: Vec<ExprPoint> = drawn
                    .map(|(frame, v)| ExprPoint::new(self.ticks(take.start + p.start + frame) - at, v))
                    .collect();
                points.dedup_by_key(|p| p.at);
                points
            };
            let own = Expression {
                pitch: line(&p.bent, 0.04),
                modulation: line(&p.slid, 0.015),
                channel: p.channel,
                release: p.release,
                pressure: notes::pressing(pressed),
                ..Default::default()
            };
            (self.written_at(at, (start, end)), len, p, own)
        };
        let mut placed: Vec<_> = played.into_iter().map(place).collect();
        placed.sort_by_key(|(at, ..)| *at);
        for (at, len, p, own) in placed {
            let note = self.ids.note();
            cmds.push(
                NoteCommand::Add {
                    track,
                    clip,
                    note,
                    pitch: p.pitch,
                    start: at - start,
                    len: len.min(end - at).max(MusicalTime(1)),
                    velocity: p.velocity,
                }
                .into(),
            );
            cmds.extend(own.commands(track, clip, note));
        }
        (Some(clip), cmds)
    }

    /// Where a note is put that was struck at `at`, in a pass over `span`: there,
    /// or on the grid if that is asked for. One struck so late in a loop that it
    /// was meant for the beginning is put at the beginning; before or after any
    /// other pass there is nothing to put it on, and it stays where it was.
    fn written_at(&self, at: MusicalTime, (from, to): (MusicalTime, MusicalTime)) -> MusicalTime {
        if !self.prefs.quantize_recorded {
            return at;
        }
        let line = at.quantize(self.prefs.quantize);
        // A pass begins and ends on a sample, which is on no tick.
        let near = MusicalTime(MusicalTime::BEAT.0 / 100);
        let round = (self.history.document().loop_region)
            .is_some_and(|(a, b)| from <= a + near && a <= from + near && b <= to + near);
        match () {
            _ if line + near < to && line + near >= from => line.max(from),
            _ if line + near >= to && round => from,
            _ => at,
        }
    }

    /// One controller's recorded movement, as the commands that put it on a
    /// lane: the lane itself if the track has not got one yet, then the pass.
    ///
    /// **The pass is a [`AutomationCommand::WritePass`]**, which is the same
    /// verb a live Touch/Latch/Write take commits through — so recording a mod
    /// wheel over a stretch that already had one reconciles exactly as a fader
    /// pass does, and a client that already folds those events folds these.
    ///
    /// A lane that has to be created rests at its **neutral** value rather than
    /// at the first value recorded. The two differ where a pass starts with the
    /// wheel already up: resting there would mean the wheel was up before the
    /// take as well, which is a change to the part *before* the punch.
    fn recorded_lane(
        &mut self,
        track: TrackId,
        moved: notes::Moved,
        from: u64,
        start: MusicalTime,
        end: MusicalTime,
    ) -> Vec<Command> {
        let mut cmds: Vec<Command> = Vec::new();
        let existing = self
            .history
            .document()
            .track(track)
            .and_then(|t| t.lanes.iter().find(|l| l.target == moved.target))
            .map(|l| (l.id, l.value_at(start)));
        // Where the control was before it was first moved.
        let was = existing.and_then(|(_, value)| value).unwrap_or(0.0);
        let lane = match existing {
            Some((lane, _)) => lane,
            None => {
                let lane = self.ids.lane();
                cmds.push(
                    AutomationCommand::AddLane {
                        track,
                        lane,
                        target: moved.target,
                        default: 0.0,
                        // `None` because these targets state their own range —
                        // see `AutomationTarget::needs_scale`.
                        scale: None,
                    }
                    .into(),
                );
                lane
            }
        };
        // Held, each until the next: a message says where the control is from
        // then on. A line from one to the next would have a pedal come up all
        // the while it is held down.
        let mut points: Vec<Breakpoint> = moved
            .points
            .iter()
            // Positions through the tempo map one at a time, for the reason a
            // note's ends are: a sweep played across a tempo change is not the
            // same number of ticks at both ends of itself.
            .map(|&(at, value)| Breakpoint::new(self.ticks(from + at), value, Interp::Hold))
            .collect();
        // The sound that was chosen is the one there is until another is; and
        // before the first is chosen nobody has said which it was.
        let program = matches!(moved.target.midi(), Some((Message::Program, _)));
        let chosen = points.last().map(|p| p.value).filter(|_| program);
        if !program && points.first().is_some_and(|p| p.at > start) {
            points.insert(0, Breakpoint::new(start, was, Interp::Hold));
        }
        cmds.push(
            AutomationCommand::WritePass {
                track,
                lane,
                start,
                end,
                points,
                // A wheel has no control in the document to rest at; a lane
                // rests at its own default.
                rest: chosen,
            }
            .into(),
        );
        cmds
    }

    /// The take numbers are part of the program: put them in it when recording
    /// is switched on, and take them out when it has been switched off.
    ///
    /// Not while a take is running. The end of one that was switched off is
    /// still on its way in ([`delay`]), and without its number in the program it
    /// would be cut short; so they go at the [`poll`](Self::poll) after it has
    /// arrived. Switched on again before that, the tracks it was on have their
    /// numbers, and those armed since are given theirs.
    fn settle_takes(&mut self) {
        let planned = self.record.takes.len();
        if self.transient.recording {
            self.number_takes();
        } else if !self.shared.is_recording() {
            self.record.takes.clear();
        }
        if self.record.takes.len() != planned {
            self.publish();
        }
    }

    /// Mint take numbers for every armed track that has none, so a pass has its
    /// identities before it needs them — and so a track armed while recording
    /// is on already is one of those recorded.
    fn number_takes(&mut self) {
        if !self.transient.recording {
            return;
        }
        let armed = self.history.document().tracks.iter().filter(|t| t.arm);
        let without: Vec<TrackId> = armed
            .map(|t| t.id)
            .filter(|id| !self.record.takes.contains_key(id))
            .collect();
        for track in without {
            let takes = (0..PASSES_AHEAD).map(|_| self.mint_take()).collect();
            self.record.takes.insert(track, takes);
        }
    }

    fn mint_take(&mut self) -> u64 {
        // Not a number some sound is already kept under: a project put
        // together by hand (the demo is one) numbers its own takes, and a new
        // recording given one of those numbers would be heard in the old
        // clips as well.
        while self.sources.has_take(self.next_take) {
            self.next_take += 1;
        }
        let take = self.next_take;
        self.next_take += 1;
        take
    }

    // --- on disk ------------------------------------------------------------

    /// Open a project — an `.applause` package, or anything 1.0 ever wrote.
    ///
    /// `work_dir` is where an archive is extracted; it must outlive the session,
    /// because the document's audio paths point into it.
    pub fn open(&mut self, path: &Path, work_dir: &Path) -> Result<Vec<Event>, PackageError> {
        // It may be the one that is being saved.
        self.finish_writing();
        let Opened {
            document,
            folder,
            origin,
            prefs,
        } = package::open(path, work_dir)?;
        let events = self.replace(document);
        // The preferences the project was saved with. An older project — or a
        // 1.0 one — has none, and `package::read_prefs` answers with the
        // defaults rather than an error: a preference file is never worth
        // refusing to open a song over.
        //
        // After `replace`, which resets the session; a preference set *by the
        // project* would otherwise be overwritten by the reset it triggered.
        // And republished, because the program `replace` built heard the
        // defaults rather than the project's metronome and monitor.
        self.prefs = prefs;
        self.publish();
        self.load_song_preview(Some(&folder));
        self.home = Some(Home {
            path: path.to_path_buf(),
            folder,
            origin,
        });
        Ok(events)
    }

    /// Begin a new project with what is in the one at `path`, a template: it
    /// has never been saved, so saving it asks where and leaves the template as
    /// it is. `work_dir` as for [`open`](Self::open).
    pub fn open_template(
        &mut self,
        path: &Path,
        work_dir: &Path,
    ) -> Result<Vec<Event>, PackageError> {
        let events = self.open(path, work_dir)?;
        self.load_song_preview(None);
        self.home = None;
        Ok(events)
    }

    /// Start again with an empty project.
    ///
    /// **Keeping the machine.** Replacing the whole `Session` would be the
    /// obvious way to do this and it is wrong: the open soundcard, the open
    /// MIDI port and the plugin catalogue are facts about this *computer*, not
    /// about the project, and dropping the device is what stops the audio. So
    /// New empties the document and leaves the studio plugged in.
    pub fn new_project(&mut self) -> Vec<Event> {
        let events = self.replace(Document::default());
        self.home = None;
        events
    }

    /// What there is now is where this project begins: nothing before it to undo,
    /// and nothing in it to save. For a song that was put together by edits
    /// before anybody saw it.
    pub fn begin_here(&mut self) {
        self.history.open(self.history.document().clone());
    }

    /// Put a different document in, whether it came off a disk or out of thin
    /// air. Everything the *old* project owned goes with it.
    fn replace(&mut self, mut document: Document) -> Vec<Event> {
        self.finish_writing();
        // One from before projects said: it plays as it did when they were
        // counted at whatever it was played at, which was most likely this.
        if document != Document::default() {
            document.sample_rate.get_or_insert(self.cfg.sample_rate as u32);
        }
        // Nothing from the old project survives: its plugins are the wrong
        // plugins and its audio is the wrong audio.
        self.plugins = self.plugins.emptied();
        self.unseated.clear();
        self.sources = SourcePark::new(self.cfg.sample_rate as u32);
        self.ids = IdAlloc::new();
        self.ids.observe(&document);
        self.record.takes.clear();
        self.drop_aside();
        // The old project's tracks' inputs. `forget_removed_tracks` would keep
        // any whose id the new project happens to reuse — and ids are minted
        // from 1 in every project, so the second track of the song just opened
        // would record from wherever the second track of the last one did.
        self.record.track_inputs.clear();
        self.record.track_monitor.clear();
        self.record.midi_in_hand = None;
        self.packed.clear();
        self.kept.clear();
        self.reset_loops();
        self.load_song_preview(None);
        self.documents += 1;
        self.identity = next_identity();
        self.writing.clear();

        self.arrived(|_| true);
        let events = self.history.open(document);
        self.transport(TransientCommand::Locate {
            at: MusicalTime::ZERO,
        });
        self.after(events)
    }

    /// Which document this session holds, told apart from every other one this
    /// process has held — in this session before an Open, or in another. For a
    /// client carrying something between projects, whose ids all start from 1.
    pub fn identity(&self) -> u64 {
        self.identity
    }

    /// Write take files here rather than in this session's own temp folder —
    /// for a test that reads them back after the session is gone, or a caller
    /// with an opinion about where its working files live.
    pub fn set_takes_dir(&mut self, dir: PathBuf) {
        self.takes_dir = dir;
    }

    /// A number that changes with every edit, undo and redo — for a caller
    /// asking "anything new since I last looked?" without comparing documents.
    pub fn revision(&self) -> u64 {
        self.history.revision()
    }

    /// Open what [`autosave`](Self::autosave) left in `dir`: as unsaved work
    /// that belongs to the project it was autosaved from — so Save puts it
    /// back there — or to none, if that project had never been saved.
    pub fn recover(&mut self, dir: &Path) -> Result<Vec<Event>, PackageError> {
        let home = recovered_home(dir);
        let Opened {
            document, prefs, ..
        } = package::open_folder(dir)?;
        let events = self.replace(document);
        self.prefs = prefs;
        self.publish();
        self.home = home;
        self.recover_aside(dir);
        self.history.mark_unsaved();
        Ok(events)
    }

    /// Whether there is anything to save.
    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    // --- the one path to the engine ----------------------------------------

    /// Compile the document and hand the result to the engine.
    ///
    /// Reported rather than returned to every caller, because an edit that
    /// produced an unschedulable graph is a disagreement between the model's
    /// validation and the engine's — worth an error, but not worth making every
    /// call site handle one.
    pub fn republish(&mut self) -> Result<(), BuildError> {
        self.want_engine();
        self.missing_audio = self.sources.load(self.history.document());
        self.prepare_loops();
        self.forget_removed_tracks();
        // The punch is the song's: the plan says what the song says, however
        // it came to say it — an edit, an undo, a project opened.
        self.record.punch = self.history.document().punch;
        self.record.layers = self.prefs.passes == Passes::Layers;
        self.bring_ahead_up_to_date();
        self.generation += 1;

        let mut program = match self.compiled() {
            Ok(program) => program,
            Err(why) => {
                self.last_error = Some(why.clone());
                return Err(why);
            }
        };
        self.last_error = None;

        // One that is to run at another rate is made again, with what it has in
        // it, as one is that is to run somewhere else.
        self.plugins.hear_apart(self.history.document());
        for id in self.plugins.misfits(self.history.document()) {
            self.capture_state(id);
            if self.plugins.gui_visible(id) {
                self.unseated.push(id);
            }
            self.plugins.forget(&[id]);
        }
        let was: HashMap<ProcessorId, u32> = self.plugins.latencies().collect();
        let sources = &self.sources;
        let handover = self
            .plugins
            .reconcile(sounding(&self.filing, &self.history), &|plugin, source| {
                sources.heard_by(plugin, source)
            });
        // How late a plugin is, and what it listens for, is known once it has
        // been made. One made just now was not when the song was compiled, and
        // the other tracks would not wait for it, or would for the one before it.
        let news = |id: &ProcessorId| {
            let was = was.get(id).copied().unwrap_or(0);
            self.plugins.latency(*id) != was || self.plugins.hears(*id)
        };
        if handover.ids().iter().any(news) {
            program = self.compiled().unwrap_or(program);
        }
        let arrival = program.master_arrival();
        self.plugins.foretell(sounding(&self.filing, &self.history), &program);
        let handed = handover.ids();
        let moved = handover.moved().to_vec();
        let running = std::mem::take(&mut self.running);
        let cells = handover.cells(&program, &self.cfg, |id| {
            // Carry only if the node is running *and* its delay line is still
            // big enough. The engine cannot grow a buffer, so a node whose
            // compensation grew has to arrive with a new cell.
            let capacity = program
                .nodes()
                .iter()
                .find(|n| n.id == id)
                .map_or(0, |n| n.delay_capacity);
            running.get(&id).is_some_and(|&had| had >= capacity)
        });
        let forks: HashMap<ProcId, u32> =
            program.forks().iter().map(|f| (f.id, f.capacity)).collect();
        let cells = cells.carrying_forks(|id| {
            let had = self.running_forks.get(&id);
            had.is_some_and(|had| *had >= forks[&id])
        });
        let next: HashMap<NodeId, u32> = program
            .nodes()
            .iter()
            .map(|n| (n.id, n.delay_capacity))
            .collect();

        self.reader.plays(&program, f64::from(self.cfg.sample_rate));
        // Before it is played, or the first thing said would go nowhere.
        self.outside.follow(sounding(&self.filing, &self.history), &self.cell);

        match self.handle.publish(ProgramUpdate { program, cells }) {
            Ok(()) => {
                self.running = next;
                self.running_forks = forks;
                self.behind = false;
                if self.onward_waits() {
                    self.tell_going();
                }
            }
            Err(_refused) => {
                // The ring is full: the engine hasn't drained a block yet. The
                // update is dropped rather than queued — the next one supersedes
                // it anyway — but the park must be told, or it would believe it
                // handed over instances the engine never received and carry them
                // forever after.
                self.plugins.unsent(&handed);
                self.running = running;
                self.behind = true;
            }
        }

        // Parameter moves for instances the engine is **carrying**. There is no
        // other way to reach one: a carried plugin keeps its own state across a
        // swap by design, so a program that does not mention the value cannot
        // deliver it. This is the message that was missing, and its absence was
        // silent — the document held the value, the slider showed it, and the
        // sound was whatever the plugin was built with.
        //
        // Pushed whether or not the publish was accepted: a carried processor
        // is in the program the engine is running either way. A refused publish
        // only un-parks the *fresh* instances, which by definition are not
        // these.
        for m in &moved {
            let (proc, param, value) = (ProcId(m.processor.get()), m.param, m.value);
            self.handle.control(match self.by_hand {
                true => Control::Turn { proc, param, value },
                false => Control::SetParam { proc, param, value },
            });
        }
        if !moved.is_empty() {
            self.deliver();
        }
        self.forget_loops();
        self.arrival = arrival;
        self.tell_delay();
        Ok(())
    }

    /// The document as a program, by what is known of its plugins and its audio
    /// at this moment.
    fn compiled(&mut self) -> Result<Arc<applause_engine::Program>, BuildError> {
        let parks = Parks {
            sources: &self.sources,
            plugins: &self.plugins,
            loops: &self.looping.park,
        };
        let ctx = Compile {
            sample_rate: self.cfg.sample_rate as u32,
            generation: self.generation,
            resources: &parks,
            record: &self.record,
            writing: &self.writing,
            monitor: Monitor {
                mono: self.prefs.monitor_mono,
                dim: self.prefs.monitor_dim,
                cut: self.prefs.monitor_mute,
                reference: self.prefs.monitor_reference
                    && self.history.document().tracks.iter().any(|t| t.reference),
                click_in_phones: self.prefs.click_in_phones,
            },
            metronome: self.prefs.metronome,
            metronome_db: self.prefs.metronome_db,
        };
        compile_again(sounding(&self.filing, &self.history), &ctx, &mut self.worked_out)
    }

    /// The compile that failed, if the last one did.
    ///
    /// A [`BuildError`] means the model validated a graph the engine cannot
    /// schedule — the two disagreeing, which is a bug in one of them rather than
    /// anything the user did. It is recorded rather than panicked on, because a
    /// session that says what is wrong is more use than one that stops.
    pub fn last_error(&self) -> Option<&BuildError> {
        self.last_error.as_ref()
    }

    /// Make sure a queued [`Control`] actually arrives.
    ///
    /// With a device open the callback drains the ring every period and this is
    /// a no-op. Without one, nothing would: a caller that presses stop and then
    /// stops rendering would leave the command sitting in the ring — and a stop
    /// that never arrives leaves a recording open, which is a take that can
    /// never be filed. Same messages and the same code applying them; the
    /// session is only standing in for the callback that isn't there.
    fn deliver(&mut self) {
        if self.device.is_none() {
            self.cell.take().drain_control();
        }
    }

    /// [`republish`](Self::republish) for the internal callers, which have
    /// nowhere useful to return an error to — it is on the session either way.
    fn publish(&mut self) {
        let _ = self.republish();
    }

    /// Drop input choices for tracks that are gone.
    ///
    /// Here rather than at the delete, because a track can leave by an undo, a
    /// project open or a `New` as easily as by `RemoveTrack` — and because a
    /// stale entry is not harmless: ids are minted from a counter, so a later
    /// track can be handed the number and inherit a routing nobody chose for
    /// it.
    fn forget_removed_tracks(&mut self) {
        if self.record.track_inputs.is_empty() && self.record.track_monitor.is_empty() {
            return;
        }
        let doc = self.history.document();
        let there = |id: &TrackId| doc.tracks.iter().any(|t| t.id == *id);
        // Its own choice, and a choice to print it: a track that prints one
        // that has gone would print whatever is handed its number next.
        self.record.track_inputs.retain(|id, input| {
            let printed = match crate::Printed::of(input) {
                Some(crate::Printed::Track(from)) => there(&from),
                _ => true,
            };
            there(id) && printed
        });
        self.record.track_monitor.retain(|id, _| there(id));
    }

    /// Republish if the last attempt was refused.
    ///
    /// Once there is room, and not before: a compile costs milliseconds on a
    /// big project, this is asked on every frame, and the ring of an engine
    /// nothing is rendering — a project in a background tab, a machine with no
    /// soundcard — would otherwise stay full and have it done for nothing for
    /// as long as the app was open. With no device the engine is this
    /// session's own to empty the ring of.
    fn catch_up(&mut self) {
        if !self.behind {
            return;
        }
        if self.device.is_none() {
            self.cell.take().drain_updates();
        }
        if self.handle.has_room() {
            self.publish();
        }
    }

    /// Republish after an edit and hand the events back unchanged.
    fn after(&mut self, events: Vec<Event>) -> Vec<Event> {
        if !events.iter().all(Event::is_rejection) {
            self.number_takes();
            self.publish();
        }
        events
    }

    /// Bring the model's playhead in line with the engine's, which advances it.
    ///
    /// Read from [`Shared`] rather than the engine, so this works identically
    /// whether the session or a device callback is driving.
    fn follow_playhead(&mut self) {
        if self.transient.playing {
            // Not its sample by the document's tempo, which it may not have
            // heard of yet.
            self.transient.playhead = MusicalTime(self.shared.step());
        }
    }

    /// Send the engine somewhere.
    fn locate(&mut self, at: MusicalTime) {
        self.handle.control(Control::LocateIn {
            to: self.samples(at),
            generation: self.generation,
        });
    }

    fn samples(&self, at: MusicalTime) -> u64 {
        self.history
            .document()
            .tempo
            .ticks_to_samples(at, self.cfg.sample_rate as u32)
    }

    /// Where a recording that ran for `frames` from `start` can begin: the first
    /// tick in it, and how many samples into it that is. A clip begins on a
    /// tick, and a recording where it likes; put on the nearest tick it would
    /// be up to half of one out, which is little to the ear, but not to a sum of
    /// it and whatever else was recorded.
    fn tick_in(&self, start: u64, frames: u64) -> (MusicalTime, u64) {
        let near = self.ticks(start);
        for at in [near, near + MusicalTime(1)] {
            if let Some(into) = self.samples(at).checked_sub(start) {
                if into < frames {
                    return (at, into);
                }
            }
        }
        (near, 0)
    }

    fn ticks(&self, samples: u64) -> MusicalTime {
        self.history
            .document()
            .tempo
            .samples_to_ticks(samples, self.cfg.sample_rate as u32)
    }
}

/// The parks, as the compiler sees them.
///
/// The waveforms a session is holding, as a borrow a surface can keep for the
/// length of a frame.
///
/// A handle rather than a method per lookup, because a timeline asks once per
/// clip and would otherwise re-borrow the session inside a loop that is already
/// holding its document.
///
/// [`Default`] is "no audio at all", for a surface drawn without a session
/// behind it — a perf harness, a snapshot of an empty timeline. It is a real
/// state and not a test hack: a clip whose source is missing draws the same
/// way.
#[derive(Clone, Copy, Default)]
pub struct Waveforms<'a> {
    park: Option<&'a SourcePark>,
}

impl<'a> Waveforms<'a> {
    /// What `source` looks like, or `None` when this session is not holding it
    /// — a file that could not be read, or a take from a previous run.
    pub fn of(&self, source: &AudioSource) -> Option<&'a Peaks> {
        self.park?.peaks(source)
    }

    /// Where something is struck in `source`, in seconds of it, once it has been listened
    /// to: see [`Session::listen_for_hits`].
    pub fn struck(&self, source: &AudioSource) -> Option<&'a [f64]> {
        self.park?.struck(source)
    }

    /// Whether a clip is still heard as it was before it was stretched, because what it
    /// is to be is being made.
    pub fn on_its_way(&self, clip: ClipId) -> bool {
        self.park.is_some_and(|park| park.meanwhile(clip).is_some())
    }
}

/// A borrow-shaped adapter rather than an impl on [`Session`]: compiling reads
/// both parks while the session itself is being mutated, and this is what lets
/// the two borrows coexist without either park having to be cloned.
struct Parks<'a> {
    sources: &'a SourcePark,
    plugins: &'a PluginPark,
    loops: &'a crate::loops::LoopPark,
}

impl Resources for Parks<'_> {
    fn source(&self, source: &AudioSource) -> Option<Arc<applause_engine::Source>> {
        // `peek`, not `get`: compiling must not touch the disk. The session
        // loads what the document names *before* it compiles, so a read that
        // would have happened here is a read that already happened.
        self.sources.peek(source)
    }

    fn retimed(
        &self,
        source: &AudioSource,
        timing: &applause_model::timing::Timing,
    ) -> Option<Arc<applause_engine::Source>> {
        self.sources.retimed(source, timing)
    }

    fn warped(&self, req: &Warped<'_>) -> Option<(Arc<applause_engine::Source>, i64)> {
        self.sources.render(req)
    }

    fn meanwhile(&self, clip: ClipId) -> Option<&applause_model::clip::AudioClip> {
        self.sources.meanwhile(clip)
    }

    fn looped(&self, id: LoopId) -> Option<Arc<applause_engine::looper::LoopPlan>> {
        self.loops.plan(id)
    }

    fn latency(&self, processor: ProcessorId) -> u32 {
        self.plugins.latency(processor)
    }

    fn hears(&self, processor: ProcessorId) -> bool {
        self.plugins.hears(processor)
    }

    fn edition(&self) -> Option<u64> {
        Some(self.sources.edition())
    }
}

/// Which of the plugins' own parameter moves are the document's business.
///
/// Three rules, and each is a way of *not* writing something down:
///
/// 1. **A value the document already holds is not a move**, nor is the one the
///    plugin was built with (`at_rest`) where the document holds none. A plugin
///    that echoes what the host set it to would otherwise turn every automated
///    parameter into an undo entry that undoes nothing, and one that reports
///    its whole patch as it starts would put it all in the document.
/// 2. **A parameter an automation lane drives belongs to the lane.** The engine
///    writes that parameter every block from the curve, so a plugin reporting it
///    back is the host hearing its own voice — and writing it down would drag
///    the *stored* value along the curve for as long as the project played, and
///    mark it dirty while doing so. A knob turned against a running lane is a
///    fight the lane wins; that is what automation is.
/// 3. **The last value of a parameter wins.** A knob dragged across one frame
///    reports a dozen times and means one thing.
///
/// Rule 3 is applied *before* rule 1. A plugin given a state chunk can report
/// a parameter twice in one block: the effect's default as it switches, then
/// the chunk's value, which is the one the document already holds. Filtered
/// first, the second report was dropped as an echo and the first was kept,
/// so the default was written into the document and sent back to the plugin
/// (Airwindows Consolidated reset every reloaded preset this way).
///
/// A pure function of the document and what arrived, so the rules can be read
/// in one place and tested without an audio thread.
pub(crate) fn keep_param_edits(
    document: &Document,
    raw: &[applause_engine::ParamEdit],
    at_rest: impl Fn(ProcessorId, u32) -> Option<f32>,
) -> Vec<(ProcessorId, Vec<(u32, f64)>)> {
    let automated = |processor: ProcessorId, param: u32| {
        document.strips().any(|t| {
            t.lanes.iter().any(|l| {
                l.target
                    == applause_model::automation::AutomationTarget::PluginParam {
                        processor,
                        param,
                    }
            })
        })
    };

    let mut out: Vec<(ProcessorId, Vec<(u32, f64)>)> = Vec::new();
    for edit in raw {
        let processor = ProcessorId(edit.proc.0);
        let value = edit.value as f64;
        if automated(processor, edit.param) {
            continue;
        }
        let entry = match out.iter_mut().find(|(id, _)| *id == processor) {
            Some(entry) => entry,
            None => {
                out.push((processor, Vec::new()));
                out.last_mut().expect("just pushed")
            }
        };
        match entry.1.iter_mut().find(|(id, _)| *id == edit.param) {
            Some(last) => last.1 = value,
            None => entry.1.push((edit.param, value)),
        }
    }
    // Where each parameter ended up, against what the document holds.
    for (processor, moves) in &mut out {
        let params = document.processor(*processor).map(|inst| &inst.params);
        moves.retain(|&(param, value)| {
            let held = params.and_then(|p| p.iter().find(|(id, _)| *id == param));
            // As the plugin was told it: it has only ever heard an `f32`.
            let known = held.map(|&(_, v)| v as f32);
            let known = known.or_else(|| at_rest(*processor, param));
            known.is_none_or(|v| v != value as f32)
        });
    }
    out.retain(|(_, moves)| !moves.is_empty());
    out
}

/// Where a processor sits: its track, and its slot on that track.
fn slot_of(document: &Document, processor: ProcessorId) -> Option<(TrackId, PluginSlot)> {
    document.strips().find_map(|t| {
        if t.instrument.as_ref().is_some_and(|i| i.id == processor) {
            return Some((t.id, PluginSlot::Instrument));
        }
        let at = t.fx.iter().position(|f| f.id == processor)?;
        Some((t.id, PluginSlot::Fx(at)))
    })
}

/// How many passes over a loop a recording has numbers for before the session
/// has to look again. A window that is hidden, or writing a long save, looks at
/// nothing for a while, and a pass without a number is not recorded.
const PASSES_AHEAD: usize = 32;

/// The note an autosave leaves beside its copy: the project's path and folder,
/// one to a line, and the version of a 1.0 one; or nothing for a project never
/// saved.
const BELONGS_TO: &str = "belongs-to";
const IMPORTED: &str = "imported from 1.0, version ";

/// Where the project an autosave came from lives, if it lived anywhere.
fn recovered_home(dir: &Path) -> Option<Home> {
    let note = std::fs::read_to_string(dir.join(BELONGS_TO)).ok()?;
    let mut lines = note.lines().filter(|l| !l.is_empty());
    let path = PathBuf::from(lines.next()?);
    let folder = lines.next().map_or_else(|| path.clone(), PathBuf::from);
    let version = lines.next().and_then(|l| l.strip_prefix(IMPORTED)?.parse().ok());
    Some(Home {
        path,
        folder,
        origin: version.map_or(Origin::Native, |version| Origin::Imported { version }),
    })
}

/// What an autosave holds, for a list to offer it from.
#[derive(Clone, Debug, PartialEq)]
pub struct Recoverable {
    /// The folder [`Session::autosave`] wrote, and [`Session::recover`] reads.
    pub dir: PathBuf,
    /// The project it belongs to, or `None` for one never saved.
    pub project: Option<PathBuf>,
    /// When it was last written.
    pub when: std::time::SystemTime,
    /// What the tracks in it are called: one never saved has no other name.
    pub tracks: Vec<String>,
}

/// A song written down longer than this is not read for the names in it alone.
const LONGEST_TO_NAME: u64 = 16 << 20;

/// The names of the tracks in a project's file, as far as they can be read.
fn track_names(doc: &Path) -> Option<Vec<String>> {
    if std::fs::metadata(doc).ok()?.len() > LONGEST_TO_NAME {
        return None;
    }
    let (song, _) = applause_model::file::read(doc).ok()?;
    Some(song.tracks.iter().map(|t| t.name.clone()).collect())
}

impl Recoverable {
    /// What `dir` holds, if it holds an autosave at all.
    pub fn read(dir: &Path) -> Option<Recoverable> {
        let doc = package::doc_path(dir);
        let when = std::fs::metadata(&doc).and_then(|m| m.modified()).ok()?;
        Some(Recoverable {
            dir: dir.to_path_buf(),
            project: recovered_home(dir).map(|h| h.path),
            when,
            tracks: track_names(&doc).unwrap_or_default(),
        })
    }
}

/// How long a freeze renders past the end of the song, for a reverb or a
/// release to ring out into.
const FREEZE_TAIL_SECONDS: u64 = 2;

/// Seconds after the last clip that a freeze gives up at: an echo that feeds
/// itself never ends.
const FREEZE_TAIL_MOST: u64 = 60;

/// Below this a frozen render is silence and is trimmed off: −100 dBFS.
const SILENT: f32 = 1e-5;

/// Take the queued programs and parameter moves, then settle at `from`.
///
/// The programs *before* settling, or a render would start on whatever the
/// engine happened to be running — up to one edit behind per block, which for
/// a render that begins the instant an edit lands means rendering the project
/// the user just changed. The parameter moves after them, so a move finds the
/// program that names its processor rather than waiting for one: a value still
/// in the control ring is part of the project as much as a program is. And
/// settled, because a render is a function of the project, not of what the
/// operator did before pressing it — a fader mid-glide, a voice still ringing,
/// a delay line full of the last thing played.
///
/// Returns where the transport was, for [`back_to_live`].
fn settle_for_offline(engine: &mut Engine, from: u64) -> u64 {
    engine.drain_updates();
    engine.drain_control();
    let live = engine.playhead();
    engine.seek(from);
    engine.settle();
    live
}

/// Leave the engine as if the render had not happened: the transport where it
/// was, or the next Play starts at the end of what was rendered, and nothing
/// of the render still ringing to be heard when the device gets it back.
fn back_to_live(engine: &mut Engine, at: u64) {
    engine.seek(at);
    engine.settle();
}

/// A stem's file name: its place in the track list, then its name with
/// anything a file system might object to replaced.
fn stem_name(index: usize, name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| match c.is_alphanumeric() || " -_.".contains(c) {
            true => c,
            false => '_',
        })
        .collect();
    let clean = clean.trim_matches('.');
    match clean.is_empty() {
        true => format!("{:02}-track.wav", index + 1),
        false => format!("{:02}-{clean}.wav", index + 1),
    }
}

/// The preferences the program carries — the ones a change to has to be
/// recompiled to be heard.
fn heard(p: &SessionPrefs) -> ([bool; 7], f32) {
    let layers = p.passes == Passes::Layers;
    let monitor = [p.monitor_mono, p.monitor_dim, p.monitor_mute, p.monitor_reference];
    let [mono, dim, mute, reference] = monitor;
    let click = p.click_in_phones;
    ([p.metronome, mono, dim, mute, reference, click, layers], p.metronome_db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_engine::{ParamEdit, ProcId};
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    use applause_model::track::{TrackCommand, TrackKind};
    use applause_plugin::BuiltinId;

    /// One track with a plugin on it, at parameter 0 = 0.5.
    fn with_plugin() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "t".into(),
        });
        d.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Fx(0),
            id: ProcessorId(7),
            plugin: PluginRef::Builtin(BuiltinId::Gain),
        });
        d.apply(PluginCommand::SetParam {
            track: TrackId(1),
            slot: PluginSlot::Fx(0),
            param: 0,
            value: 0.5,
        });
        d
    }

    /// A plugin nobody has asked what it was built with.
    fn unread(_: ProcessorId, _: u32) -> Option<f32> {
        None
    }

    /// Values here are exact in binary on purpose. A plugin's parameter is an
    /// `f32` and the document holds an `f64`, so a value crosses by widening —
    /// and 0.9f32 widens to 0.8999999761581421, which is the plugin's *actual*
    /// value rather than a rounding error.
    fn edit(param: u32, value: f32) -> ParamEdit {
        ParamEdit {
            proc: ProcId(7),
            param,
            value,
        }
    }

    #[test]
    fn a_move_the_document_has_not_heard_about_is_kept() {
        let doc = with_plugin();
        assert_eq!(
            keep_param_edits(&doc, &[edit(0, 0.75)], unread),
            vec![(ProcessorId(7), vec![(0, 0.75)])]
        );
    }

    #[test]
    fn a_parameter_that_passes_through_a_value_and_comes_back_is_not_a_move() {
        // A plugin loading a state chunk reports the effect's default first
        // and then the chunk's value, in one block. Where it ended up is what
        // the document already holds, so nothing happened.
        let doc = with_plugin();
        assert_eq!(
            keep_param_edits(&doc, &[edit(0, 0.25), edit(0, 0.5)], unread),
            vec![],
            "the passing value was written down"
        );
        // And where it ended up somewhere new, that is the one kept.
        assert_eq!(
            keep_param_edits(&doc, &[edit(0, 0.5), edit(0, 0.25)], unread),
            vec![(ProcessorId(7), vec![(0, 0.25)])]
        );
    }

    #[test]
    fn a_value_the_document_already_holds_is_not_a_move() {
        // A plugin that echoes what the host set it to — and some do — would
        // otherwise put an undo entry on the stack for every block it played.
        let doc = with_plugin();
        assert!(keep_param_edits(&doc, &[edit(0, 0.5)], unread).is_empty());

        // The next distinct value is still a move, so the filter is about
        // equality and not about "the first one wins".
        assert_eq!(
            keep_param_edits(&doc, &[edit(0, 0.5), edit(0, 0.625)], unread),
            vec![(ProcessorId(7), vec![(0, 0.625)])]
        );
    }

    #[test]
    fn an_echo_of_a_value_no_f32_can_hold_is_still_an_echo() {
        // A controller bound to a knob puts 64/127 in the document. The plugin
        // was told the nearest `f32` and says that back.
        let mut doc = with_plugin();
        doc.apply(PluginCommand::SetParam {
            track: TrackId(1),
            slot: PluginSlot::Fx(0),
            param: 0,
            value: 64.0 / 127.0,
        });
        let echo = edit(0, (64.0f64 / 127.0) as f32);
        assert!(keep_param_edits(&doc, &[echo], unread).is_empty());
    }

    #[test]
    fn a_plugin_reading_out_its_patch_as_it_starts_has_moved_nothing() {
        // The document holds only parameters somebody has touched. One that it
        // does not hold is where it was when the plugin was built, and being
        // told so is not news, or opening a project would put the plugin's
        // whole patch in the document as edits to undo.
        let doc = with_plugin();
        let built = |_: ProcessorId, param: u32| (param == 1).then_some(0.25);
        let patch = [edit(1, 0.75), edit(1, 0.25)];
        assert!(keep_param_edits(&doc, &patch, built).is_empty());
        assert_eq!(
            keep_param_edits(&doc, &[edit(1, 0.75)], built),
            vec![(ProcessorId(7), vec![(1, 0.75)])],
            "turned for the first time"
        );
        // Where the document does hold one, that is what it has to match.
        let moved = keep_param_edits(&doc, &[edit(0, 0.25)], |_, _| Some(0.25));
        assert_eq!(moved, vec![(ProcessorId(7), vec![(0, 0.25)])]);
    }

    #[test]
    fn a_parameter_an_automation_lane_drives_belongs_to_the_lane() {
        // The failure this prevents is quiet and permanent: the engine writes
        // an automated parameter every block, so a plugin reporting it back
        // would drag the document's *stored* value along the curve for as long
        // as the project played — and mark it dirty the whole time.
        let mut doc = with_plugin();
        doc.apply(AutomationCommand::AddLane {
            track: TrackId(1),
            lane: applause_model::ids::LaneId(1),
            target: AutomationTarget::PluginParam {
                processor: ProcessorId(7),
                param: 0,
            },
            default: 0.5,
            scale: Some(applause_plugin::Scale::new(0.0, 1.0)),
        });
        assert!(keep_param_edits(&doc, &[edit(0, 0.875)], unread).is_empty());

        // A *different* parameter of the same plugin is nobody's but the
        // plugin's, so it still comes through.
        assert_eq!(
            keep_param_edits(&doc, &[edit(1, 0.875)], unread),
            vec![(ProcessorId(7), vec![(1, 0.875)])]
        );
    }

    #[test]
    fn a_drag_across_one_frame_is_one_value() {
        // A knob reports continuously; the document wants where it ended up.
        // Without this a two-second drag is two hundred undo entries.
        let doc = with_plugin();
        let drag: Vec<ParamEdit> = (1..=20).map(|i| edit(0, i as f32 / 20.0)).collect();
        assert_eq!(
            keep_param_edits(&doc, &drag, unread),
            vec![(ProcessorId(7), vec![(0, 1.0)])]
        );
    }

    #[test]
    fn moves_are_grouped_by_the_processor_that_made_them() {
        let mut doc = with_plugin();
        doc.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Fx(1),
            id: ProcessorId(8),
            plugin: PluginRef::Builtin(BuiltinId::Gain),
        });
        let kept = keep_param_edits(
            &doc,
            &[
                edit(0, 0.125),
                ParamEdit {
                    proc: ProcId(8),
                    param: 3,
                    value: 0.25,
                },
                edit(1, 0.375),
            ],
            unread,
        );
        assert_eq!(
            kept,
            vec![
                (ProcessorId(7), vec![(0, 0.125), (1, 0.375)]),
                (ProcessorId(8), vec![(3, 0.25)]),
            ]
        );
    }

    #[test]
    fn a_move_from_a_processor_that_is_gone_is_still_reported() {
        // The plugin was removed between the block and the poll. Reporting it
        // costs nothing — the command that follows is refused by the document,
        // which is the one place that decides — and *dropping* it here would
        // mean a second definition of "does this processor exist".
        let doc = Document::default();
        assert_eq!(
            keep_param_edits(&doc, &[edit(0, 0.75)], unread),
            vec![(ProcessorId(7), vec![(0, 0.75)])]
        );
    }
}

/// One signal's level, as a meter reads it: per channel, the peak since the
/// last read and the RMS (a 300 ms average of the power) now.
///
/// The session's own type rather than the engine's, so a frontend does not
/// depend on the engine for the shape of a number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// How many of the two carry signal: 2 for a track's output and the
    /// master, 1 or 2 for an armed track's input, 0 for an input nothing is
    /// capturing.
    pub channels: u8,
}

impl Level {
    /// The louder channel's peak.
    pub fn max_peak(&self) -> f32 {
        self.peak[0].max(self.peak[1])
    }
}

impl From<applause_engine::Reading> for Level {
    fn from(r: applause_engine::Reading) -> Self {
        Self {
            peak: r.peak,
            rms: r.rms,
            channels: r.channels,
        }
    }
}

/// One track's levels: after its fader, and at its input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackLevels {
    pub track: TrackId,
    pub out: Level,
    /// Live while the track is armed and capturing; `channels` is 0 otherwise.
    pub input: Level,
}
