//! **The action registry** — one list of named operations, and everything that
//! offers the user a verb reads it.
//!
//! The project's design is "explicit commands, implicit actions". A
//! [`Command`] is explicit: it names its targets and carries its values, and
//! the model can validate it without knowing anything about a user. An
//! [`Action`] is the other side of the seam: a *named, user-facing operation*
//! that resolves the current context — the selection, the grid, the playhead,
//! the document — into commands.
//!
//! One registry, and the palette, the menu bar, the keymap, the shortcut editor
//! and any future scripting are all views over it.
//!
//! # An action resolves, it does not act
//!
//! [`Action::resolve`] takes a read-only [`Ctx`] and returns an
//! [`Outcome`]: model commands, changes to this crate's own state, and typed
//! [`Request`]s for the things only a session can do. `crate::drive` is the
//! only code that applies one. So an action is a pure function, and the test
//! for "does Ctrl+D duplicate the selection" is an equality assertion.
//!
//! # The registry is extensible
//!
//! A frontend's own verbs (zoom, panel toggles) belong to the frontend, but
//! they must appear in the *same* palette. So [`Registry::standard`] is the
//! edit layer's set and [`Registry::add`] takes a frontend's, and an action
//! whose effect this crate cannot describe emits [`Request::App`] for its
//! owner to interpret.
//!
//! # Parameters are scalars
//!
//! [`ActionParam`] is a number or a line of text, because that is what a prompt
//! can ask for. An operation that needs two targets or a browser — choosing a
//! plugin, wiring a routing matrix — is a *surface*, and a surface builds its
//! command directly. A few verbs still parse a comma-separated line (marked
//! `**compound**`); they are a stopgap, not the pattern.
//!
//! A **path** is the one scalar that says more about itself: still a line of
//! text, and one a client with a single field can ask for exactly as it asks
//! for a name, but carrying a [`Picking`] — existing or new, file or directory,
//! these extensions. A client that can draw a file browser draws one; the
//! alternative is a frontend keeping its own list of which action ids mean a
//! `.applause`, which goes stale the day another one is added.

use std::path::PathBuf;

use applause_model::command::Category;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, ProcessorId, TrackId};
use applause_model::plugin::PluginRef;
use applause_model::prefs::{PrefsCommand, SessionPrefs};
use applause_model::transport::Transient;
use applause_time::MusicalTime;

use crate::clipboard::Clipboard;
use crate::focus::Focus;
use crate::selection::Selection;
use crate::snap::Snap;
use crate::EditState;

/// A value captured for an action that needs one.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Text(String),
}

impl Value {
    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            Value::Text(t) => t.trim().parse().ok(),
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            Value::Number(_) => None,
        }
    }

    /// The comma-separated fields of a text value, trimmed — for the few
    /// palette-only actions that still take a compound argument (see the module
    /// note on parameters).
    pub fn fields(&self) -> Vec<&str> {
        self.text()
            .map(|t| t.split(',').map(str::trim).collect())
            .unwrap_or_default()
    }
}

/// What an action needs before it can run, so a UI knows to ask.
#[derive(Clone, Copy)]
pub enum ActionParam {
    Number {
        prompt: &'static str,
        default: Option<fn(&Ctx) -> f64>,
    },
    Text {
        prompt: &'static str,
        default: Option<fn(&Ctx) -> String>,
    },
    /// A path on disk. Still a line of text — a client with one field asks for
    /// it exactly as it asks for a name — but one whose *shape* is described,
    /// so a client that can draw a file browser draws one instead of making
    /// somebody type `/home/…` from memory.
    Path {
        prompt: &'static str,
        default: Option<fn(&Ctx) -> String>,
        picking: Picking,
    },
}

impl std::fmt::Debug for ActionParam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActionParam::Number { prompt, .. } => write!(f, "Number({prompt:?})"),
            ActionParam::Text { prompt, .. } => write!(f, "Text({prompt:?})"),
            ActionParam::Path { prompt, .. } => write!(f, "Path({prompt:?})"),
        }
    }
}

/// What kind of path an action wants.
///
/// Enough for a browser to be right without knowing which action opened it:
/// what to list, whether the thing has to exist already, and what to call the
/// button. The action declares it because the action is the only thing that
/// knows — a frontend that instead kept a list of ids ("`project.open` means a
/// `.applause`") would have to be edited every time one was added, and would be
/// wrong in the meantime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picking {
    /// Naming something that need not exist yet, rather than choosing
    /// something that does.
    pub saving: bool,
    /// A directory is the answer — stems go into one.
    pub directory: bool,
    /// Extensions worth showing, lowercase and without the dot. Empty means
    /// everything. A *directory* with one of these extensions is a thing to
    /// pick rather than a place to look in, which is what makes an unpacked
    /// `Song.applause/` behave like the archive it could have been.
    pub extensions: &'static [&'static str],
    /// The accept button's label — "Open", "Save", "Bounce".
    pub verb: &'static str,
    /// Several at once will do: the value is all of them, a line to each. A client that
    /// can only ask for one asks for one.
    pub many: bool,
}

impl Picking {
    /// Choose something that is already there.
    pub const fn open(verb: &'static str, extensions: &'static [&'static str]) -> Self {
        Self {
            saving: false,
            directory: false,
            extensions,
            verb,
            many: false,
        }
    }

    /// Any number of them.
    pub const fn many(mut self) -> Self {
        self.many = true;
        self
    }

    /// Name something to write.
    pub const fn save(verb: &'static str, extensions: &'static [&'static str]) -> Self {
        Self {
            saving: true,
            directory: false,
            extensions,
            verb,
            many: false,
        }
    }

    /// Choose a directory to write into.
    pub const fn directory(verb: &'static str) -> Self {
        Self {
            saving: true,
            directory: true,
            extensions: &[],
            verb,
            many: false,
        }
    }

    /// Whether `name` already ends in one of the extensions asked for.
    pub fn matches(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        self.extensions
            .iter()
            .any(|e| lower.ends_with(&format!(".{e}")))
    }
}

/// A concrete prompt for a UI to render.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub label: &'static str,
    /// Constrain the field to a number.
    pub numeric: bool,
    /// What to prefill, resolved against the current context.
    pub initial: String,
    /// The answer is a path of this shape. A one-field client ignores it and
    /// asks for text; a client with a file browser opens one.
    pub picking: Option<Picking>,
}

/// Everything an action may read. Borrowed, read-only, and small enough that a
/// test builds one in three lines.
pub struct Ctx<'a> {
    pub edit: &'a EditState,
    pub doc: &'a Document,
    /// Where the transport is — not part of the document, and not undoable.
    pub transient: Transient,
    /// The saved settings: metronome, count-in, monitor, the grid. Read-only
    /// here; changing one is a [`Request::Prefs`].
    pub prefs: SessionPrefs,
    /// Where the song goes on from next, if it has been told.
    pub going: Option<applause_session::Going>,
    /// The value a prompt captured, if this action asked for one.
    pub value: Option<Value>,
    /// Ids for the things an action creates. `&mut` because minting is the one
    /// side effect resolution has, and it is a counter.
    pub ids: &'a mut IdAlloc,
    /// The rate offsets into recordings are counted at, which is the project's
    /// ([`Document::rate`]). Needed by exactly one thing — splitting an audio clip
    /// has to say where in the *file* the second half starts, and that is a
    /// sample offset — but it has to come from somewhere, and inventing a rate
    /// would put the splice in the wrong place at any other one.
    pub sample_rate: u32,
    /// A fresh number per invocation, for the one operation that wants to be
    /// different each time you press it. See [`Ctx::rand`].
    pub entropy: u64,
    /// Where the clipboard came from, when that is **another project** — in
    /// which case the track ids in it mean nothing here. `None` for a paste in
    /// the project the copy was made in. See [`crate::ops::foreign`].
    pub from: Option<&'a crate::clipboard::Origin>,
    /// The outputs of the plugins that only they can name.
    pub offers: Option<&'a applause_session::Offers>,
}

impl<'a> Ctx<'a> {
    /// A context with nothing set but the two borrows every action needs.
    pub fn new(edit: &'a EditState, doc: &'a Document, ids: &'a mut IdAlloc) -> Self {
        Self {
            edit,
            doc,
            transient: Transient::default(),
            prefs: SessionPrefs::default(),
            going: None,
            value: None,
            ids,
            sample_rate: 48_000,
            entropy: 0,
            from: None,
            offers: None,
        }
    }

    /// Where `at` falls in an audio file, in frames — the question a split has
    /// to answer.
    pub fn samples(&self, at: MusicalTime) -> u64 {
        self.doc.tempo.ticks_to_samples(at, self.sample_rate)
    }

    /// The selected track, if it is still in the document.
    pub fn track(&self) -> Option<TrackId> {
        self.edit
            .selection
            .track()
            .filter(|id| self.doc.track(*id).is_some())
    }

    /// The selected strip: that track, or the master channel when it is what is
    /// picked. For what is about a chain or its lanes; everything else asks for
    /// [`track`](Self::track), and is told of none.
    pub fn strip(&self) -> Option<TrackId> {
        match self.edit.selection.strip() {
            Some(TrackId::MASTER) => Some(TrackId::MASTER),
            _ => self.track(),
        }
    }

    pub fn playhead(&self) -> MusicalTime {
        self.transient.playhead
    }

    /// The value as a number, however it was captured.
    pub fn number(&self) -> Option<f64> {
        self.value.as_ref().and_then(Value::number)
    }

    pub fn text(&self) -> Option<&str> {
        self.value.as_ref().and_then(Value::text)
    }

    /// The step a nudge along the timeline moves by.
    pub fn step(&self) -> MusicalTime {
        self.edit.snap.step()
    }

    /// The step a nudge of notes moves by.
    pub fn note_step(&self) -> MusicalTime {
        self.edit.notes.step()
    }

    /// The step of the place the keys go to, for what can be nudged from both.
    pub fn step_here(&self) -> MusicalTime {
        self.edit.grid(crate::GridOf::at(self.edit.focus)).step()
    }

    /// A stream of values in `[0, 1)`, seeded from [`entropy`](Self::entropy).
    ///
    /// Humanize is the reason this exists. It has to be *pure* — an action is a
    /// function and its test is an equality assertion — and it also has to give
    /// a different roll each time you press it, which a function of the document
    /// alone cannot. So randomness is an **input**: the frontend passes a fresh
    /// number, a test passes a fixed one, and the action stays a function.
    pub fn rand(&self) -> impl FnMut() -> f64 {
        // SplitMix64. Small, no dependency, and it does not need a good seed —
        // which matters, because a frame counter is a terrible one.
        let mut state = self.entropy.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        move || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        }
    }
}

/// A change to this crate's own state — the client cursor.
///
/// Total replacement per field rather than fine-grained deltas: the values are
/// small, an action already has the old one to build from, and a partial update
/// cannot half-apply.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Selection(Selection),
    Focus(Focus),
    Clipboard(Clipboard),
    /// The timeline's grid.
    Snap(Snap),
    /// The notes' grid.
    Notes(Snap),
    /// Whether one of the grids follows the zoom.
    Follows(crate::GridOf, bool),
    /// Whether the two are one.
    Linked(bool),
    Looping(crate::Looping),
    /// The track record is arming by itself.
    Arming(Option<TrackId>),
    /// Which slot of a track the looper's cursor is on.
    Slot(usize),
    /// See [`crate::EditState::keep_pitch`].
    KeepPitch(bool),
    /// See [`crate::EditState::groove`].
    Groove(crate::ops::groove::Groove),
}

/// Something only the assembled session can do.
///
/// These are *requests*, not calls: an action names what it wants and
/// `crate::drive` performs it. That is what keeps `applause-edit`'s pure half
/// free of the session, and it is what would let a second client send one over
/// a wire.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Play,
    Stop,
    TogglePlay,
    Locate(MusicalTime),
    /// What the song does next, while it plays: see [`Session::go_on`].
    ///
    /// [`Session::go_on`]: applause_session::Session::go_on
    GoOn(Option<applause_session::Going>),
    Record(bool),
    Panic,

    Undo,
    Redo,
    /// So many steps of the history at once, back if negative.
    Step(isize),

    New,
    Open(PathBuf),
    Save,
    SaveAs(PathBuf),
    /// Write the project to a file that others are begun from, and go on with
    /// this one as it was.
    SaveTemplate(PathBuf),
    /// Begin a new project with what is in this one.
    NewFrom(PathBuf),
    /// Write these tracks to a file of their own, without what is on their
    /// timelines.
    SaveTracks {
        tracks: Vec<TrackId>,
        path: PathBuf,
    },
    /// Add every track of the project in a file, after the last of `after`.
    AddTracks {
        path: PathBuf,
        after: Vec<TrackId>,
    },

    /// Render `[from, until)` to a WAV.
    Bounce {
        from: MusicalTime,
        until: MusicalTime,
        to: PathBuf,
        /// In 32 bits as it was rendered, and not rounded to 16.
        float: bool,
    },
    /// One WAV per track over `[from, until)`, into the directory `to`.
    Stems {
        from: MusicalTime,
        until: MusicalTime,
        to: PathBuf,
    },
    /// Bounce one track in place — see `Session::freeze`.
    Freeze(TrackId),
    /// Make one clip of several with a recording of what is heard of them — see
    /// `Session::glued` — and do what is in `with`, all of it one undo step.
    GlueAudio {
        record: Vec<crate::ops::clips::Recorded>,
        with: Vec<Command>,
    },
    /// Set these clips' own levels by what is heard of them — see
    /// `Session::levelled`.
    LevelClips {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        to: applause_session::ClipLevel,
    },
    /// Put these clips one after another as the songs of a record, so many seconds apart —
    /// see `Session::in_a_row`.
    InARow {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        gap: f64,
    },
    /// Make the pauses in these clips no longer than so many seconds, on their tracks alone —
    /// see `Session::pauses`.
    ShortenPauses {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        longest: f64,
    },
    /// Draw the volume lines of these clips by what is heard of them, so that all of it is
    /// as loud as the rest: so much of the way, 1 being all of it. See `Session::ridden`.
    RideClips {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        much: f32,
    },
    /// Set the level of every reference track's clips so that they are as loud, all in
    /// all, as the song has been since it was last measured. Where it has not been
    /// played, that is an error if it was `asked` for, and otherwise only said.
    MatchReference {
        asked: bool,
    },
    /// Cut out of these clips where they stay under a level, in dB — see
    /// `Session::without_silence`.
    CutSilence {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        below: f32,
    },
    /// Move every hit in these clips to the nearest line of a grid, by listening to them —
    /// see [`crate::ops::tighten`].
    Tighten {
        clips: crate::ops::stretch::Together,
        grid: MusicalTime,
    },
    /// Listen to these clips for the groove they are played in, and remember it —
    /// see [`crate::ops::groove`].
    HearGroove {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
    },
    /// Play these clips in the groove that was copied, with what goes before it.
    GiveGroove {
        before: Vec<Command>,
        clips: crate::ops::stretch::Together,
        groove: crate::ops::groove::Groove,
    },
    /// Have what is sung or played in each of these be together with what it is in the
    /// recordings of another track — see [`crate::ops::tighten::leads`].
    LineUp {
        lead: TrackId,
        each: Vec<crate::ops::stretch::Together>,
    },
    /// Bring the tone of the song this much of the way to that of its reference tracks, as
    /// an equalizer before the other effects of the master.
    MatchTone { part: f32 },
    /// Turn the master up or down until this mix is as loud as the other of the two that are
    /// compared.
    EvenMixes,
    /// Listen to every track, and put the faders where a mix can begin from — see
    /// [`crate::ops::rough`].
    RoughLevels,
    /// Listen for the noise that is there all the time on these tracks, and have a noise
    /// remover take it out: the one each has, or a new one before its other effects.
    RemoveNoise(Vec<TrackId>),
    /// Begin to take the recording these clips play apart into its voice, its drums, its bass
    /// and the rest — see [`crate::ops::unmix`]. It is done later: [`crate::Driver::taken_apart`].
    Unmix(Vec<(TrackId, applause_model::ids::ClipId)>),
    /// Put every note that is sung in these clips on the nearest of these, by listening to
    /// them — see [`crate::ops::voice`].
    TuneVoice {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        tones: crate::ops::tonal::Tones,
    },
    /// Take so much of the wavering out of every note in them, 0 to 1.
    SteadyVoice {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        much: f32,
    },
    /// Have these clips and the song go at one tempo with their beats on one another, by
    /// listening to them — see [`crate::ops::beat`].
    OneTempo {
        clips: crate::ops::stretch::Together,
        /// Whether the song gets the clips' tempo, or they the song's.
        song: bool,
        /// Whether a clip that has never been stretched keeps its pitch.
        keep: bool,
    },
    /// Write down what these recordings play as notes on a track of their own, by
    /// listening to them: their drums, or else their melody — see
    /// [`crate::ops::written`].
    WriteNotes {
        clips: Vec<(TrackId, applause_model::ids::ClipId)>,
        drums: bool,
    },
    /// Something of the looper — see `Session::looper`.
    Looper(applause_session::LoopAsk),
    /// Add an audio file to a track at a position. The length is the file's,
    /// which only the session can measure — hence a request rather than a
    /// command.
    ImportAudio {
        track: TrackId,
        path: PathBuf,
        at: MusicalTime,
        /// What one that is a loop is brought to.
        fit: applause_session::own_tempo::Fit,
    },
    /// The same with several, as one step: one after another on `track`, or with none a track
    /// each, all beginning there.
    ImportFiles {
        track: Option<TrackId>,
        paths: Vec<PathBuf>,
        at: MusicalTime,
        fit: applause_session::own_tempo::Fit,
    },
    ExportMidi(PathBuf),
    /// Write these notes, and nothing else of the song's but its tempo, as a
    /// MIDI file — see [`crate::actions::snippet`].
    SaveSnippet {
        phrase: applause_session::Phrase,
        bpm: f64,
        path: PathBuf,
    },
    /// The score as MusicXML — see [`crate::score`].
    ExportScore(PathBuf),
    ImportMidi(PathBuf),
    /// The whole song for another program, as a `.dawproject`.
    ExportDawProject(PathBuf),
    ImportDawProject(PathBuf),
    /// Every note in a MIDI file as one clip on an existing MIDI track, at a
    /// position — what dropping the file on the track means.
    ImportMidiOnto {
        track: TrackId,
        path: PathBuf,
        at: MusicalTime,
    },

    /// Read `tracks`' notes by the names the instrument `of` gives them, which
    /// only the running plugin knows.
    PluginDrumMap {
        tracks: Vec<TrackId>,
        of: ProcessorId,
        name: String,
    },
    /// Read a drum map from a file, and have these tracks use it.
    ImportDrumMap {
        tracks: Vec<TrackId>,
        path: PathBuf,
    },
    /// Write a drum map, already as text.
    ExportDrumMap {
        path: PathBuf,
        text: String,
    },
    /// Tune the song by a Scala scale (`.scl`), or lay its scale over the keys as
    /// a keyboard mapping (`.kbm`) says.
    LoadTuning(PathBuf),
    /// Write either, already as text.
    SaveTuning {
        path: PathBuf,
        text: String,
    },
    /// Have a built-in processor play the recording in a file: see
    /// [`crate::ops::sounds`].
    LoadSound {
        processor: ProcessorId,
        path: PathBuf,
    },
    /// Have an oscillator of the wavetable synth, `which` from 0 to 2, play the
    /// table in a file, or one made of the recording in it: see
    /// [`crate::ops::tables`].
    LoadTable {
        processor: ProcessorId,
        which: usize,
        how: applause_session::wavetable::own::recording::How,
        path: PathBuf,
    },
    /// Write the table such an oscillator has to a file.
    SaveTable {
        processor: ProcessorId,
        which: usize,
        path: PathBuf,
    },
    /// Take the sound in a file apart for the spectral synth on `track`.
    TakeSoundApart {
        track: TrackId,
        path: PathBuf,
    },

    /// Put recordings, a folder of them, an SFZ or an instrument of a SoundFont
    /// into the sampler on `track`, which gets one if it has none. For a whole
    /// SoundFont it is asked which: see [`Done::choose`](crate::drive::Done).
    Sample {
        track: TrackId,
        paths: Vec<PathBuf>,
        place: applause_session::samples::Place,
    },
    /// A sampler on a new track that plays the recording at `path`, whole or `cut` at its
    /// hits into pads.
    SampleFile {
        path: PathBuf,
        cut: bool,
    },
    /// Make a sampler of an audio clip, on a track of its own.
    SampleClip {
        track: TrackId,
        clip: applause_model::ids::ClipId,
    },
    /// Have the song, or a stretch of it, in another key. Which recordings have a pitch to
    /// go along with is for whoever can listen to them.
    ChangeKey {
        by: i32,
        /// The one it is in, if it has one, to say.
        now: Option<applause_model::harmony::Key>,
        over: crate::ops::key::Over,
    },
    /// Cut an audio clip at its hits into a sampler on a track of its own, with the notes
    /// that play the pieces.
    ChopClip {
        track: TrackId,
        clip: applause_model::ids::ClipId,
    },
    /// Have the sampler on this track play in time with the song, from the tempo that is
    /// heard in its recording.
    SamplerInTime {
        track: TrackId,
    },

    /// Change a saved setting — the metronome, the count-in, the monitor
    /// section, the grid. A request rather than a command because preferences
    /// are the third state class: the session owns them and they are not on the
    /// undo stack.
    Prefs(PrefsCommand),
    ResetLoudness,
    OpenPluginGui(ProcessorId),
    /// Run every copy of this plugin in a process of its own, or here again if
    /// it does already: a choice of this machine's.
    RunApart(PluginRef),
    /// The same for every plugin there is.
    RunAllApart,
    /// Start a plugin again whose process has ended.
    RestartPlugin(ProcessorId),
    /// Let every quarantined plugin out and look at the disk again — see
    /// `Session::rescan_plugins`.
    RescanPlugins,

    /// Wait for a controller and bind it to this control, or — with `None` —
    /// stop waiting.
    ///
    /// A request and not a command because the *binding* is the document edit
    /// and this is the question that precedes it: nothing has been decided until
    /// a knob moves, and what is waiting is a fact about this machine. The arm
    /// carries its own range for the reason a lane does — see
    /// [`crate::learn::Arm`].
    LearnCc(Option<crate::learn::Arm>),

    /// A verb the edit layer does not understand, for whoever registered it.
    /// The escape hatch that keeps a frontend's own actions in the same
    /// registry without putting the frontend's concepts in this crate.
    App(&'static str),
}

/// What an action decided to do.
///
/// The commands are **one undo step**: a user operation is one entry in the
/// history however many commands it takes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub commands: Vec<Command>,
    pub edits: Vec<Edit>,
    pub requests: Vec<Request>,
    /// One line for a status bar — why nothing happened, or what did.
    pub status: Option<String>,
}

impl Outcome {
    pub fn nothing() -> Self {
        Self::default()
    }

    pub fn commands(cmds: Vec<Command>) -> Self {
        Self {
            commands: cmds,
            ..Self::default()
        }
    }

    pub fn command(cmd: impl Into<Command>) -> Self {
        Self::commands(vec![cmd.into()])
    }

    pub fn request(r: Request) -> Self {
        Self {
            requests: vec![r],
            ..Self::default()
        }
    }

    pub fn edit(e: Edit) -> Self {
        Self {
            edits: vec![e],
            ..Self::default()
        }
    }

    /// Nothing happened, and here is why — what a user sees instead of a
    /// key that silently does nothing.
    pub fn refused(why: impl Into<String>) -> Self {
        Self {
            status: Some(why.into()),
            ..Self::default()
        }
    }

    pub fn with(mut self, e: Edit) -> Self {
        self.edits.push(e);
        self
    }

    pub fn asking(mut self, r: Request) -> Self {
        self.requests.push(r);
        self
    }

    pub fn saying(mut self, what: impl Into<String>) -> Self {
        self.status = Some(what.into());
        self
    }

    /// The commands, plus a selection to leave behind — what every op that
    /// creates something returns, so the new thing is what you are holding.
    pub fn selecting(cmds: Vec<Command>, selection: Selection) -> Self {
        Self {
            commands: cmds,
            edits: vec![Edit::Selection(selection)],
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty() && self.edits.is_empty() && self.requests.is_empty()
    }
}

/// A named, user-facing operation.
#[derive(Clone)]
pub struct Action {
    /// A stable dotted id. Bindings and scripts reference these strings —
    /// **keep them forever.**
    pub id: &'static str,
    /// The label a palette or menu shows.
    pub title: &'static str,
    /// What it is like, in a few quiet words beside the title, or nothing. For one
    /// of several alternatives, where a name alone does not say what it costs.
    pub line: &'static str,
    pub category: Category,
    /// What to ask for before running, if anything.
    pub param: Option<ActionParam>,
    /// Whether the current context can satisfy this action. A palette greys it
    /// out; a keymap declines to fire it.
    pub enabled: fn(&Ctx) -> bool,
    /// What to say to somebody who asks for it where it cannot be done, if
    /// there is something better than that it cannot.
    pub why: Option<fn(&Ctx) -> Option<&'static str>>,
    /// The same where it is always that, or nothing.
    pub wants: &'static str,
    /// Resolve the context into an [`Outcome`].
    pub resolve: fn(&mut Ctx) -> Outcome,
    /// For an action that is a **switch**: which way it is thrown here.
    ///
    /// A menu puts a tick beside it and a palette says "on"; `None` is every
    /// action that does something rather than being something. It sits beside
    /// `resolve` because the two read the same state — "Metronome" turns on
    /// what this says is off — and a frontend that kept its own table of
    /// which verbs are switches would be a second answer to that.
    ///
    /// A switch over a selection (Mute, on three tracks) answers for the
    /// *lead*, which is the one `resolve` reads before making the rest agree.
    pub on: Option<fn(&Ctx) -> bool>,
    /// Whether running this **replaces the whole document**, so unsaved work in
    /// the current one is gone.
    ///
    /// A flag on the action rather than a list in a frontend, for the reason
    /// [`Picking`] is: a client with a screen asks before running one of these,
    /// and it should not have to be told which they are. A client without a
    /// screen does what it was told, which is why this is not a refusal.
    pub discards: bool,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action")
            .field("id", &self.id)
            .field("title", &self.title)
            .finish()
    }
}

impl Action {
    /// A always-available action with no parameter — the common case, and the
    /// base every other one is built from.
    pub fn new(
        id: &'static str,
        title: &'static str,
        category: Category,
        resolve: fn(&mut Ctx) -> Outcome,
    ) -> Self {
        Self {
            id,
            title,
            line: "",
            category,
            param: None,
            enabled: |_| true,
            why: None,
            wants: "",
            resolve,
            on: None,
            discards: false,
        }
    }

    /// Make it a switch, and say how to read it — see [`Action::on`].
    pub fn switch(mut self, on: fn(&Ctx) -> bool) -> Self {
        self.on = Some(on);
        self
    }

    /// Say what it is like — see [`Action::line`].
    pub fn like(mut self, line: &'static str) -> Self {
        self.line = line;
        self
    }

    /// Restrict it to a context that can satisfy it.
    pub fn when(mut self, enabled: fn(&Ctx) -> bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Restrict it likewise, and say what it wants where it cannot be done: what to select
    /// first, or what there is none of.
    pub fn needs(self, enabled: fn(&Ctx) -> bool, wants: &'static str) -> Self {
        Self { wants, ..self.when(enabled) }
    }

    /// Why it cannot be done here, if it says.
    pub fn refusal(&self, ctx: &Ctx) -> Option<&'static str> {
        let why = self.why.and_then(|why| why(ctx));
        why.or(Some(self.wants).filter(|w| !w.is_empty()))
    }

    /// Say `why` where it cannot be done.
    pub fn or_say(mut self, why: fn(&Ctx) -> Option<&'static str>) -> Self {
        self.why = Some(why);
        self
    }

    /// Ask for a value first.
    pub fn asking(mut self, param: ActionParam) -> Self {
        self.param = Some(param);
        self
    }

    /// Mark it as replacing the document — see [`Action::discards`].
    pub fn discarding(mut self) -> Self {
        self.discards = true;
        self
    }

    /// The shape of path this action wants, if it wants one.
    pub fn picking(&self) -> Option<Picking> {
        match self.param {
            Some(ActionParam::Path { picking, .. }) => Some(picking),
            _ => None,
        }
    }

    /// The prompt to show before running, with its default resolved against the
    /// current context — so "Rename Track…" opens with the track's name in it.
    pub fn prompt(&self, ctx: &Ctx) -> Option<Prompt> {
        match self.param? {
            ActionParam::Number { prompt, default } => Some(Prompt {
                label: prompt,
                numeric: true,
                initial: default.map(|f| tidy(f(ctx))).unwrap_or_default(),
                picking: None,
            }),
            ActionParam::Text { prompt, default } => Some(Prompt {
                label: prompt,
                numeric: false,
                initial: default.map(|f| f(ctx)).unwrap_or_default(),
                picking: None,
            }),
            ActionParam::Path {
                prompt,
                default,
                picking,
            } => Some(Prompt {
                label: prompt,
                numeric: false,
                initial: default.map(|f| f(ctx)).unwrap_or_default(),
                picking: Some(picking),
            }),
        }
    }

    /// The namespace before the first dot — `"clip"` for `"clip.delete"`.
    pub fn namespace(&self) -> &'static str {
        self.id.split_once('.').map_or(self.id, |(ns, _)| ns)
    }
}

/// Format a number for a prompt field without a trailing `.0`, so 120 bpm
/// prefills as `120` and not `120.0`.
pub fn tidy(n: f64) -> String {
    match n.fract() == 0.0 && n.abs() < 1e15 {
        true => format!("{}", n as i64),
        false => {
            let s = format!("{n:.4}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }
}

/// The action an id that **this build retired** became, if it was renamed
/// rather than dropped.
///
/// A keymap is a file the user keeps across versions, so an id it names can
/// outlive its verb. When the clip and note CRUD verbs became the one set of
/// `edit.*` verbs, a saved `ctrl+d → note.duplicate` went on resolving — to
/// nothing, and since the user's rows win over the standard map it shadowed
/// the working `edit.duplicate`. See [`crate::keymap::Keymap::upgrade`].
pub fn successor(id: &str) -> Option<&'static str> {
    Some(match id {
        "clip.delete-selected" | "note.delete" => "edit.delete",
        "clip.duplicate-selected" | "note.duplicate" => "edit.duplicate",
        "clip.copy-selected" | "note.copy" => "edit.copy",
        "clip.cut-selected" | "note.cut" => "edit.cut",
        "clip.paste" | "note.paste" => "edit.paste",
        _ => return None,
    })
}

/// Every action the program knows about.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    actions: Vec<Action>,
}

impl Registry {
    /// The edit layer's own actions: everything that resolves against a
    /// document, a selection, a grid and a playhead.
    pub fn standard() -> Self {
        let mut r = Self::default();
        crate::actions::install(&mut r);
        r
    }

    pub fn empty() -> Self {
        Self::default()
    }

    /// Add an action. Panics on a duplicate id, because two actions answering
    /// to one name is a binding that fires the wrong one — and which one would
    /// depend on registration order, which is exactly the bug that never
    /// reproduces.
    pub fn add(&mut self, action: Action) {
        assert!(
            self.get(action.id).is_none(),
            "an action with id `{}` is already registered",
            action.id
        );
        self.actions.push(action);
    }

    pub fn extend(&mut self, actions: impl IntoIterator<Item = Action>) {
        for a in actions {
            self.add(a);
        }
    }

    pub fn get(&self, id: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.id == id)
    }

    pub fn all(&self) -> &[Action] {
        &self.actions
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// Resolve an action by id. `None` if there is no such action; an
    /// [`Outcome::refused`] if there is one but the context cannot satisfy it.
    ///
    /// **`enabled` is checked here, once**, so the palette, the shortcuts and
    /// the menu bar cannot disagree.
    pub fn resolve(&self, id: &str, ctx: &mut Ctx) -> Option<Outcome> {
        let action = self.get(id)?;
        if !(action.enabled)(ctx) {
            return Some(Outcome::refused(
                match action.refusal(ctx) {
                    Some(why) => why.to_string(),
                    None => format!("{} is not available here", action.title),
                },
            ));
        }
        let mut out = (action.resolve)(ctx);
        // A note put past the end of its clip would be neither seen nor heard.
        if id.starts_with("note.") {
            out.commands = crate::ops::notes::with_room(ctx.doc, out.commands);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy(id: &'static str) -> Action {
        Action {
            id,
            title: "Dummy",
            line: "",
            category: Category::Project,
            param: None,
            enabled: |_| true,
            why: None,
            wants: "",
            resolve: |_| Outcome::request(Request::App("dummy")),
            on: None,
            discards: false,
        }
    }

    #[test]
    fn a_duplicate_id_is_a_panic_and_not_a_coin_flip() {
        let mut r = Registry::empty();
        r.add(dummy("a.b"));
        let err = std::panic::catch_unwind(move || r.add(dummy("a.b")));
        assert!(
            err.is_err(),
            "two actions answering to one name must not be allowed"
        );
    }

    #[test]
    fn a_disabled_action_refuses_instead_of_running() {
        let mut r = Registry::empty();
        r.add(Action {
            id: "x.y",
            title: "Never",
            line: "",
            category: Category::Project,
            param: None,
            enabled: |_| false,
            why: None,
            wants: "",
            resolve: |_| panic!("resolve must not be reached for a disabled action"),
            on: None,
            discards: false,
        });
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let mut ctx = Ctx::new(&edit, &doc, &mut ids);
        let out = r.resolve("x.y", &mut ctx).expect("the action exists");
        assert!(out.is_empty());
        assert_eq!(out.status.as_deref(), Some("Never is not available here"));
        assert!(
            r.resolve("nope", &mut ctx).is_none(),
            "and an unknown id is None"
        );
    }

    #[test]
    fn numbers_prefill_without_a_trailing_zero() {
        assert_eq!(tidy(120.0), "120");
        assert_eq!(tidy(0.5), "0.5");
        assert_eq!(tidy(-3.25), "-3.25");
        assert_eq!(tidy(1.0 / 3.0), "0.3333");
    }

    #[test]
    fn randomness_is_an_input_so_an_action_stays_a_function() {
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let mut ctx = Ctx::new(&edit, &doc, &mut ids);

        let draw = |ctx: &Ctx| {
            let mut r = ctx.rand();
            (0..8).map(|_| r()).collect::<Vec<f64>>()
        };
        ctx.entropy = 7;
        let a = draw(&ctx);
        let b = draw(&ctx);
        ctx.entropy = 8;
        let c = draw(&ctx);

        assert_eq!(a, b, "the same entropy is the same stream");
        assert_ne!(a, c, "a different entropy is a different stream");
        assert!(
            a.iter().all(|v| (0.0..1.0).contains(v)),
            "and every draw is in [0, 1): {a:?}"
        );
        // A frame counter is a terrible seed, so consecutive ones must not
        // produce a first draw that walks in a straight line.
        let firsts: Vec<f64> = (0..4)
            .map(|e| {
                ctx.entropy = e;
                ctx.rand()()
            })
            .collect();
        let spread = firsts.iter().cloned().fold(f64::MIN, f64::max)
            - firsts.iter().cloned().fold(f64::MAX, f64::min);
        assert!(spread > 0.2, "seeds 0..4 gave {firsts:?}");
    }

    #[test]
    fn an_id_names_its_namespace() {
        assert_eq!(dummy("clip.nudge-left").namespace(), "clip");
        assert_eq!(dummy("undo").namespace(), "undo");
    }
}
