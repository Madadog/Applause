//! **What this machine remembers**, as against what a project does.
//!
//! Two stores, split by meaning, and the split is the whole design:
//!
//! | | where | examples |
//! |---|---|---|
//! | the *project's* settings | `prefs.json` inside the `.applause` package | metronome, count-in, grid, quantize size, what stop does |
//! | *this machine's* settings | `$XDG_CONFIG_HOME/applause/settings.json` | keybindings, UI scale, theme, default folders, recent projects, default instrument |
//!
//! The test is whose property it is. A grid of 1/32 belongs to the song being
//! edited and should travel with it to another machine; a keymap belongs to the
//! hands, and a project must not change your shortcuts by being opened.
//!
//! # Why the frontend owns this file
//!
//! Everything in it is the frontend's: a keymap is a window's idea of its
//! keyboard, UI scale is a window's idea of its screen, and the default
//! instrument is a thing a *picker* would otherwise ask for. `applause-edit`
//! stays headless and `applause-model` stays plain data. (eframe is built
//! without its `persistence` feature, so this file is the only store.)

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use applause_edit::action::{Picking, Registry};
use applause_edit::Keymap;
use applause_model::ids::TrackId;
use applause_model::note::Expr;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_time::{MusicalTime, PPQN};
use serde::{Deserialize, Serialize};

/// How far the UI is scaled. egui's own zoom factor, applied at startup.
pub const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.7..=2.0;

/// What a left press on empty canvas does in the piano roll — the tools down
/// the roll's sidebar. On a note, every tool but the knife and the two that draw
/// on it selects, moves and resizes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    /// A click adds a note; a drag draws one (or places one, at a fixed
    /// length). Ctrl+drag is a rubber band.
    #[default]
    #[serde(alias = "add")]
    Pencil,
    /// A click selects and a drag is a rubber band; a double-click adds a
    /// note.
    #[serde(alias = "select")]
    Cursor,
    /// A drag paints a run of notes, end to end, each at the pitch the pointer
    /// was at.
    Repeat,
    /// A click cuts the note under it on the nearest grid line; a drag down
    /// across notes cuts every one the line crosses.
    Knife,
    /// A drag from a note draws where its pitch goes, at the pointer's height
    /// in keys.
    Bend,
    /// A drag from a note draws its own modulation, in its bar.
    Modulation,
}

impl Tool {
    pub const ALL: [Tool; 6] = [
        Tool::Pencil,
        Tool::Cursor,
        Tool::Repeat,
        Tool::Knife,
        Tool::Bend,
        Tool::Modulation,
    ];

    /// Those a drum roll has: a hit has no line of its own to draw.
    pub const HITS: [Tool; 4] = [Tool::Pencil, Tool::Cursor, Tool::Repeat, Tool::Knife];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Pencil => "Pencil",
            Tool::Cursor => "Cursor",
            Tool::Repeat => "Repeat",
            Tool::Knife => "Knife",
            Tool::Bend => "Bend",
            Tool::Modulation => "Modulation",
        }
    }

    /// What it draws on a note, for the two that do.
    pub fn line(self) -> Option<Expr> {
        match self {
            Tool::Bend => Some(Expr::Pitch),
            Tool::Modulation => Some(Expr::Modulation),
            _ => None,
        }
    }
}

/// How the Bend and Modulation tools draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineBy {
    /// The line goes where the hand went.
    #[default]
    Free,
    /// One slide, from where the button goes down to where it comes up, on the
    /// lines of the grid and on the keys.
    Slide,
    /// Waves over the stretch dragged along, as deep as the drag is high.
    Wave,
}

impl LineBy {
    pub const ALL: [LineBy; 3] = [LineBy::Free, LineBy::Slide, LineBy::Wave];

    pub fn name(self) -> &'static str {
        match self {
            LineBy::Free => "Freehand",
            LineBy::Slide => "Slide",
            LineBy::Wave => "Wave",
        }
    }

    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }
}

/// How long a note the pencil or the repeat tool writes is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteLen {
    /// The last note drawn, resized or clicked.
    Last,
    /// One step of the grid.
    Grid,
    /// This many ticks.
    Ticks(i64),
}

impl NoteLen {
    /// The fixed lengths a menu offers, after Last and Grid: a 1/128 to a whole
    /// note.
    pub const FIXED: [i64; 8] = [
        PPQN / 32,
        PPQN / 16,
        PPQN / 8,
        PPQN / 4,
        PPQN / 2,
        PPQN,
        PPQN * 2,
        PPQN * 4,
    ];

    /// The length in ticks, given the grid and the last length used.
    pub fn resolve(self, step: MusicalTime, last: Option<MusicalTime>) -> MusicalTime {
        match self {
            NoteLen::Last => last.unwrap_or(step),
            NoteLen::Grid => step,
            NoteLen::Ticks(t) => MusicalTime(t),
        }
    }

    pub fn name(self) -> String {
        match self {
            NoteLen::Last => "Last note".into(),
            NoteLen::Grid => "Grid".into(),
            NoteLen::Ticks(t) => applause_edit::snap::label(MusicalTime(t)),
        }
    }
}

/// The roll's tool and each tool's options. One for every roll, saved with
/// this machine's settings: a way of working is the person's, not the song's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tools {
    pub tool: Tool,
    /// The pencil's note length. `None` is "the drag sets it"; a fixed one
    /// makes a drag *move* the note it put down instead.
    pub pencil: Option<NoteLen>,
    /// The repeat tool's note length, which is also its step.
    pub repeat: NoteLen,
    /// What dragging a selected note's velocity does to the rest of the
    /// selection.
    pub velocity: VelocityEdit,
    /// What a note being written or moved is held to: any pitch, the notes of
    /// the key, or those of the chord sounding there.
    pub hold: applause_edit::ops::tonal::Hold,
    /// The largest odd number in a ratio notes are held to.
    pub limit: u8,
    /// Whether the pencil and the repeat tool write a chord on the note
    /// pressed rather than the note alone, and which chord.
    pub chords: bool,
    pub stamp: applause_edit::ops::tonal::Stamp,
    /// What a note's colour says.
    pub colour: NoteColour,
    /// Whether the rows are shaded by the scale or the chords, and the notes
    /// outside them marked, rather than as a plain keyboard's.
    pub highlight: bool,
    /// Whether notes are heard as they are pressed, written and moved.
    pub hear: bool,
    /// Whether a note that is sung has its consonants and vowels under it.
    pub sounds: bool,
    /// Where the grid puts a note that is dragged.
    pub snap_to: SnapTo,
    /// Which rows the roll has.
    pub fold: Fold,
    /// How a line is drawn on a note; whether a slide leaves and arrives
    /// gently; and how long one wave is.
    pub stroke: LineBy,
    pub ease: bool,
    pub wave: MusicalTime,
    /// Whether the Modulation tool draws how hard a note's key is pressed, and
    /// not its modulation.
    pub pressure: bool,
    /// The MIDI channel notes are written on, counted from 0. For now and not
    /// for the next song: a plugin with one part may not hear any but the first.
    #[serde(skip)]
    pub channel: u8,
}

/// Which rows a piano roll shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fold {
    /// All 128.
    #[default]
    Off,
    /// The notes of the key (and any other pitch that has a note on it, so
    /// that nothing written disappears).
    Key,
    /// Only the pitches that have a note on them.
    Used,
}

impl Fold {
    pub const ALL: [Fold; 3] = [Fold::Off, Fold::Key, Fold::Used];

    pub fn name(self) -> &'static str {
        match self {
            Fold::Off => "Every note",
            Fold::Key => "The key's notes",
            Fold::Used => "Notes in use",
        }
    }
}

/// Where the grid puts a note that is moved or resized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapTo {
    /// It moves by whole grid steps from where it was: a note played a
    /// little early stays that much early.
    #[default]
    Steps,
    /// It lands on a grid line, wherever it was.
    Lines,
}

impl SnapTo {
    pub const ALL: [SnapTo; 2] = [SnapTo::Steps, SnapTo::Lines];

    pub fn name(self) -> &'static str {
        match self {
            SnapTo::Steps => "By grid steps",
            SnapTo::Lines => "Onto the grid",
        }
    }
}

/// What the colour of a note in the roll tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteColour {
    /// One colour, shaded by how hard the note is played.
    #[default]
    Plain,
    /// From cool to hot with velocity, for seeing a part's dynamics.
    Velocity,
    /// Which of the twelve notes it is: every C one colour, every G another.
    Note,
    /// Which line of the chords it is: the top notes one colour, the ones
    /// under them another.
    Voice,
    /// The MIDI channel it is on.
    Channel,
}

impl NoteColour {
    pub const ALL: [NoteColour; 5] = [
        NoteColour::Plain,
        NoteColour::Velocity,
        NoteColour::Note,
        NoteColour::Voice,
        NoteColour::Channel,
    ];

    pub fn name(self) -> &'static str {
        match self {
            NoteColour::Plain => "One colour",
            NoteColour::Velocity => "By velocity",
            NoteColour::Note => "By note",
            NoteColour::Voice => "By voice",
            NoteColour::Channel => "By channel",
        }
    }
}

impl Tools {
    /// What the tool in hand draws on a note, if it does.
    pub fn line(&self) -> Option<Expr> {
        match self.tool.line()? {
            Expr::Modulation if self.pressure => Some(Expr::Pressure),
            which => Some(which),
        }
    }
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            tool: Tool::Pencil,
            pencil: None,
            repeat: NoteLen::Grid,
            velocity: VelocityEdit::Relative,
            hold: Default::default(),
            limit: applause_edit::actions::tuning::LIMIT as u8,
            chords: false,
            stamp: Default::default(),
            colour: NoteColour::Plain,
            highlight: true,
            hear: true,
            sounds: true,
            snap_to: SnapTo::Steps,
            fold: Fold::Off,
            stroke: LineBy::Free,
            ease: true,
            wave: MusicalTime(PPQN / 3),
            pressure: false,
            channel: 0,
        }
    }
}

/// How the velocity lane edits a selection. Whichever it is, a selection
/// *masks* the lane: only selected notes' stalks can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VelocityEdit {
    /// A drag moves every selected stalk by the same amount.
    #[default]
    Relative,
    /// A drag sets every selected stalk to the same height.
    Absolute,
    /// Each stalk on its own: a drag draws across the selected ones.
    Independent,
}

impl VelocityEdit {
    pub const ALL: [VelocityEdit; 3] = [
        VelocityEdit::Relative,
        VelocityEdit::Absolute,
        VelocityEdit::Independent,
    ];

    pub fn name(self) -> &'static str {
        match self {
            VelocityEdit::Relative => "Together, by as much",
            VelocityEdit::Absolute => "Together, to one value",
            VelocityEdit::Independent => "Each on its own",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            VelocityEdit::Relative => {
                "Dragging moves every selected velocity up or down by the same amount"
            }
            VelocityEdit::Absolute => {
                "Dragging sets every selected velocity to where the pointer is"
            }
            VelocityEdit::Independent => {
                "Dragging draws across the selected stalks; the others are left alone"
            }
        }
    }
}

/// How the piano roll frames a clip — when one is opened, and when Fit is
/// pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RollFit {
    /// The least time a fit shows, in bars, however short the clip.
    pub min_bars: u32,
    /// The least pitch range a fit shows, in octaves, however narrow the part.
    pub min_octaves: u32,
    /// Semitones of room above the highest note and below the lowest.
    pub margin: u32,
}

impl Default for RollFit {
    fn default() -> Self {
        Self {
            min_bars: 4,
            min_octaves: 4,
            margin: 7,
        }
    }
}

/// The kinds of file a browser is opened for, each of which can start in a
/// folder of the user's choosing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    /// Opening and saving projects.
    Projects,
    /// Audio and MIDI brought into a project.
    Imports,
    /// Bounces, stems and exported MIDI.
    Exports,
    /// SoundFont banks.
    SoundFonts,
    /// Notes kept for another day, which the sidebar's MIDI tab lists.
    Snippets,
}

impl Folder {
    pub const ALL: [Folder; 5] = [
        Folder::Projects,
        Folder::Imports,
        Folder::Exports,
        Folder::SoundFonts,
        Folder::Snippets,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Folder::Projects => "Projects",
            Folder::Imports => "Imports",
            Folder::Exports => "Exports",
            Folder::SoundFonts => "SoundFonts",
            Folder::Snippets => "MIDI snippets",
        }
    }

    /// What is done with this one not set.
    pub fn unset(self) -> &'static str {
        match self {
            Folder::Snippets => "with this program's own files",
            _ => FOLDER_UNSET,
        }
    }

    /// Which folder a browser asked for `picking` starts in: decided by what
    /// is being chosen rather than by which action asked, so a new path verb
    /// gets the right one without being listed anywhere.
    pub fn for_picking(picking: &Picking) -> Folder {
        let wants = |ext| picking.extensions.contains(&ext);
        if wants("applause") {
            Folder::Projects
        } else if wants("sf2") && !wants("sfz") {
            Folder::SoundFonts
        } else if picking.saving || picking.directory {
            Folder::Exports
        } else {
            Folder::Imports
        }
    }
}

/// What a browser does for a kind of file with no folder set.
pub const FOLDER_UNSET: &str = "beside the open project, else home";

/// Which panels are open in the window, and how large they have been dragged,
/// `None` being as large as they open. See `app/left.rs`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    pub browser: bool,
    /// The browser's tab, open or not.
    pub tab: crate::sidebar::Tab,
    pub mixer: bool,
    pub looper: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub modulation: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub notepad: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notepad_width: Option<f32>,
    /// Whether it shows its words as they are sung, and how large.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prompter: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompter_size: Option<f32>,
    pub browser_width: Option<f32>,
    pub mixer_height: Option<f32>,
    pub looper_height: Option<f32>,
    /// How tall the panel of LFOs and macros is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modulation_height: Option<f32>,
    pub roll_height: Option<f32>,
}

/// The folders a file browser starts in, by what it is choosing. `None` is
/// "wherever it would have": [`FOLDER_UNSET`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folders {
    pub projects: Option<PathBuf>,
    pub imports: Option<PathBuf>,
    pub exports: Option<PathBuf>,
    pub soundfonts: Option<PathBuf>,
    pub snippets: Option<PathBuf>,
}

impl Folders {
    pub fn get(&self, which: Folder) -> Option<&Path> {
        match which {
            Folder::Projects => self.projects.as_deref(),
            Folder::Imports => self.imports.as_deref(),
            Folder::Exports => self.exports.as_deref(),
            Folder::SoundFonts => self.soundfonts.as_deref(),
            Folder::Snippets => self.snippets.as_deref(),
        }
    }

    pub fn set(&mut self, which: Folder, to: Option<PathBuf>) {
        let slot = match which {
            Folder::Projects => &mut self.projects,
            Folder::Imports => &mut self.imports,
            Folder::Exports => &mut self.exports,
            Folder::SoundFonts => &mut self.soundfonts,
            Folder::Snippets => &mut self.snippets,
        };
        *slot = to;
    }
}

/// How many projects the recent list keeps.
pub const RECENT_MAX: usize = 40;

/// A project this machine has opened or saved, newest first in
/// [`Settings::recent_projects`].
///
/// Times are whole seconds since the Unix epoch, which is what JSON can hold
/// plainly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: PathBuf,
    /// When it was last opened or saved here.
    pub opened: u64,
    /// When the project was made, as near as this machine can tell — see
    /// [`Settings::remember_project`].
    #[serde(default)]
    pub created: Option<u64>,
    /// Which device input channels each of its tracks records from, for the
    /// tracks that chose — see [`Settings::keep_track_inputs`].
    ///
    /// **Here and not in the project**: channel numbers name sockets on this
    /// machine's interface, and a song carried to another studio must not
    /// arrive recording from whatever happens to be plugged into its third
    /// socket. Keyed by the project's path, so it goes with the recent-list
    /// entry: a project that falls off the list, or is taken off it, forgets.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<TrackId, Vec<u32>>,
    /// When each of its tracks is heard through its strip, for the tracks
    /// that chose: `off`, `armed`, `tape` or `always`. This machine's for the
    /// reason the inputs are: whether a microphone may be heard depends on the
    /// room.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub monitor: BTreeMap<TrackId, String>,
}

/// Seconds since the epoch, for a [`RecentProject`].
pub fn secs(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The other way.
pub fn time(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

/// This machine's settings.
///
/// `#[serde(default)]` throughout, so a file written by an older build — or by
/// a newer one with a field this build has never heard of — still loads: keep
/// what you understand, ignore the rest, and never refuse to start over a
/// preference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// egui's zoom factor. `1.0` is the screen's own scale.
    pub scale: f32,
    /// Which of the piano roll's two left-click conventions is active.
    /// The piano roll's tool and its options. Read from `note_click` too, the
    /// name the pencil/cursor choice had before there were tools.
    #[serde(alias = "note_click", deserialize_with = "tools_or_click")]
    pub roll_tools: Tools,
    /// Whether a recording that is stretched for the first time keeps its pitch, or goes
    /// lower and higher like a tape: what was chosen last.
    pub keep_pitch: bool,
    /// Whether the window of a plugin opens when it is put in from the picker.
    pub open_new_plugins: bool,
    /// What sheet music is printed on, if it has been chosen: what the country uses
    /// if not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paper: Option<crate::pdf::Paper>,
    /// What a new MIDI track gets in its instrument slot; `None` leaves it
    /// empty. Out of the box it is the built-in synth: a track that makes no
    /// sound when its first note is drawn is the wrong first thing to meet.
    ///
    /// A [`PluginRef`] rather than a `BuiltinId`, so it need not be one of
    /// ours, and because `PluginRef` serializes a built-in by its stable name.
    ///
    /// **Written as `new_midi_track_instrument`.** Its first name in the file
    /// was `default_instrument`, from when an empty slot was the default.
    /// Every file those builds saved says `null` under that name, whether or
    /// not anybody chose it — saving the MIDI inputs wrote it too — so a
    /// `null` there cannot be read as a choice, and the old name is not read
    /// at all. Nothing is lost by that: the only other thing the Preferences
    /// window could put there was the synth, which is what unset now means.
    #[serde(rename = "new_midi_track_instrument")]
    pub default_instrument: Option<PluginRef>,
    /// Whether a new track gets a colour, picked at random. On out of the box.
    /// (A copy of a track has the colour of the one it was copied from either
    /// way.)
    pub colour_new_tracks: bool,
    /// The user's own key bindings, **appended to** the standard map rather
    /// than replacing it.
    ///
    /// `Keymap` resolves ties in favour of the last row, so a user's file
    /// overrides the defaults without restating or deleting them, and a
    /// binding for an action this build lacks survives the round trip.
    pub bindings: Keymap,
    /// How the piano roll frames a clip.
    pub roll_fit: RollFit,
    /// The MIDI inputs to open at every launch, by port name — the ones
    /// ticked in the device dialog. A keyboard is this machine's, not the
    /// song's. Kept while unplugged, and opened when it comes back.
    pub midi_inputs: Vec<String>,
    /// Those with a keyboard on them that bends every note by itself (MPE) and does not
    /// say so.
    pub midi_mpe: Vec<String>,
    /// The ports the clock of the song is sent to, for drum machines and sequencers
    /// to go along with. By name, and there or not, as above.
    pub midi_clocks: Vec<String>,
    /// The ports with a mixer with motor faders on them, from the left. They are no
    /// keyboards, and are not among `midi_inputs`.
    pub mixers: Vec<String>,
    /// Whether an armed track's input is heard through its strip. Off out of
    /// the box, because a microphone near the speakers howls. This machine's
    /// and not the song's: it is about how the room is wired.
    pub monitor_inputs: bool,
    /// How many seconds of what comes in are kept in case it was worth
    /// keeping — see `transport.keep-played`. Nothing with 0. The machine's:
    /// it is this machine's memory it is kept in.
    pub remember_secs: f32,
    /// How many processor cores work on the sound, or as many as suit this machine.
    pub cores: Option<usize>,
    /// What the sockets of an interface are called, by the interface's name:
    /// "Kick", "Vocal", "DI". Said once for this machine and shown wherever an
    /// input is picked. An empty name is a socket nobody has named.
    pub input_names: BTreeMap<String, Vec<String>>,
    /// A trim for each socket of an interface, in decibels, by the
    /// interface's name: for the microphone that comes in quieter than the
    /// one beside it. In what is heard of the input; in what is recorded only
    /// with [`Self::record_trims`].
    pub input_trims: BTreeMap<String, Vec<f32>>,
    /// Whether the sockets' trims are in the takes too. Off out of the box:
    /// a take is what the converter gave.
    pub record_trims: bool,
    /// Whether a plugin's parameter editor lays its parameters out in
    /// side-by-side columns (scrolling sideways past a few) rather than one
    /// long list. On out of the box: a SoundFont player's fifty knobs fit on
    /// the screen at once, and a synth with two hundred still scrolls.
    pub plugin_columns: bool,
    /// Whether plugin editors and popped-out windows stay above the main
    /// window while Applause is the app in use (and drop back when another
    /// app is). On out of the box: an editor that vanishes behind the
    /// arrangement whenever the arrangement is clicked has to be found again
    /// every time.
    pub keep_windows_above: bool,
    /// Whether an instrument's window has a keyboard under it — see
    /// [`crate::clavier`].
    pub window_keys: bool,
    /// Whether a plugin's own editor has a strip over it, with its meter, its
    /// bypass and its keyboard — see [`crate::over`].
    pub plugin_strip: bool,
    /// How wide the arrangement's track headers are — see [`crate::header`].
    pub header_width: f32,
    /// How tall the notes of a track open on the timeline, as they were last
    /// dragged — see [`crate::arrange::notes`].
    pub notes_height: Option<f32>,
    /// Whether New, Open, Open Recent and a project from the sidebar go into a
    /// tab of their own rather than replacing the project in front. On out of
    /// the box: it is the choice that loses nothing. (A project nobody has
    /// touched is replaced either way.)
    pub open_in_tabs: bool,
    /// Which palette the app is drawn in.
    pub theme: crate::theme::Theme,
    /// What is shown of the song's chords and key.
    pub harmony: crate::harmony::Showing,
    /// The whole song in a strip under the arrangement.
    pub overview: bool,
    /// Whether a second is as wide as any other on the arrangement's timeline,
    /// rather than a beat — see [`crate::view`].
    pub even_in_seconds: bool,
    /// The window's panels, as they were left.
    pub window: Window,
    /// The folders a file browser starts in.
    pub folders: Folders,
    /// Where the sidebar's browsers were left, and how they play things.
    pub browsers: crate::shelves::Remembered,
    /// How the built-ins' own windows are drawn.
    pub faces: crate::faces::Remembered,
    /// Whether a saved project carries a few seconds of how it sounds, for a
    /// browser to play. On out of the box; a project can say otherwise for
    /// itself.
    pub song_previews: bool,
    /// The keys, pads and foot switches that have been taught to work the
    /// looper, or anything else — see [`crate::looper`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub loop_pads: Vec<crate::looper::Pad>,
    /// How late a recording arrives, in milliseconds, for where the sound card
    /// does not say it right — see [`crate::delay`].
    #[serde(alias = "loop_late_ms", skip_serializing_if = "Option::is_none")]
    pub recording_late_ms: Option<f32>,
    /// Notes that are recorded go back to where the keys were pressed, rather
    /// than staying where they were heard.
    pub notes_as_pressed: bool,
    /// What the song was last written to a file as — see [`crate::export`].
    pub export: crate::export::Choice,
    /// The projects opened or saved here, newest first, at most
    /// [`RECENT_MAX`]. Kept with the settings because a list of *your*
    /// projects is this machine's, like the keyboard.
    pub recent_projects: Vec<RecentProject>,
}

/// The fields of `all` that are `good` one at a time, and of a field that is not,
/// those inside it that are. What is dropped is named in `left`.
fn salvage(
    all: serde_json::Map<String, serde_json::Value>,
    under: &str,
    left: &mut Vec<String>,
    good: &dyn Fn(serde_json::Value) -> bool,
) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::{Map, Value};
    let mut kept = Map::new();
    let one = |k: &str, v: Value| Value::Object(Map::from_iter([(k.to_string(), v)]));
    for (k, v) in all {
        let name = format!("{under}{k}");
        if good(one(&k, v.clone())) {
            kept.insert(k, v);
            continue;
        }
        let inside = match v {
            Value::Object(m) => {
                let deeper = |v: Value| good(one(&k, v));
                Value::Object(salvage(m, &format!("{name}."), left, &deeper))
            }
            Value::Array(items) => {
                let ok = |v: &Value| good(one(&k, Value::Array(vec![v.clone()])));
                let (some, bad): (Vec<_>, Vec<_>) = items.into_iter().partition(ok);
                left.extend((!bad.is_empty()).then(|| format!("{} of {name}", bad.len())));
                Value::Array(some)
            }
            _ => {
                left.push(name);
                continue;
            }
        };
        match good(one(&k, inside.clone())) {
            true => {
                kept.insert(k, inside);
            }
            false => left.push(name),
        }
    }
    kept
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            // The screen's own scale, which every snapshot is taken at.
            scale: 1.0,
            roll_tools: Tools::default(),
            keep_pitch: true,
            open_new_plugins: true,
            paper: None,
            default_instrument: Some(PluginRef::Builtin(BuiltinId::PolySynth)),
            colour_new_tracks: true,
            bindings: Keymap::default(),
            roll_fit: RollFit::default(),
            midi_inputs: Vec::new(),
            midi_mpe: Vec::new(),
            midi_clocks: Vec::new(),
            mixers: Vec::new(),
            monitor_inputs: false,
            remember_secs: 60.0,
            cores: None,
            input_names: BTreeMap::new(),
            input_trims: BTreeMap::new(),
            record_trims: false,
            plugin_columns: true,
            keep_windows_above: true,
            window_keys: true,
            plugin_strip: true,
            header_width: crate::header::NARROW,
            notes_height: None,
            open_in_tabs: true,
            theme: crate::theme::Theme::Dark,
            harmony: Default::default(),
            overview: true,
            even_in_seconds: false,
            window: Window::default(),
            folders: Folders::default(),
            browsers: Default::default(),
            faces: Default::default(),
            song_previews: true,
            loop_pads: Vec::new(),
            recording_late_ms: None,
            notes_as_pressed: false,
            export: Default::default(),
            recent_projects: Vec::new(),
        }
    }
}

impl Settings {
    /// Read the settings, or the defaults.
    ///
    /// **A bad file is not an error.** A settings file that fails to parse
    /// costs you your preferences; a settings file that stops the DAW starting
    /// costs you the DAW. So a parse failure is reported and then ignored.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            // Missing is the normal case on a first run.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return (Self::default(), Some(format!("{}: {e}", path.display()))),
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut s) => {
                s.bindings.upgrade();
                (s, None)
            }
            Err(e) => match serde_json::from_slice(&bytes) {
                // One thing in it that this build does not know — a newer one
                // wrote it, or a hand — costs that one thing.
                Ok(serde_json::Value::Object(all)) => {
                    let mut left = Vec::new();
                    let kept = salvage(all, "", &mut left, &|v| {
                        serde_json::from_value::<Self>(v).is_ok()
                    });
                    let mut s: Self = serde_json::from_value(kept.into()).unwrap_or_default();
                    s.bindings.upgrade();
                    // The next save leaves it out, so as it was is put aside.
                    let copy = path.with_extension("json.old");
                    let aside = match std::fs::write(&copy, &bytes) {
                        Ok(()) => format!(" (the file as it was is {})", copy.display()),
                        Err(_) => String::new(),
                    };
                    let why = format!("left out {}: {e}{aside}", left.join(", "));
                    (s, Some(why))
                }
                _ => (Self::default(), Some(format!("{}: {e}", path.display()))),
            },
        }
    }

    /// Write the settings, creating the directory if it is not there.
    ///
    /// Through a temp sibling and a rename, so an interrupted write cannot
    /// leave a half-file that the next launch then reports as corrupt.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)
    }

    /// Put `path` at the top of the recent list, as opened or saved at `now`.
    /// Returns whether the list changed (it does not, for the project that
    /// is already at the top).
    ///
    /// **When it was created** is kept from the first time the project is
    /// seen, and only made earlier after that. The file cannot be asked: a
    /// saved archive is a *new* file every save (written aside and renamed
    /// over, so a crash cannot leave half of one), so its birth time is the
    /// last save. So the first sighting decides — the earlier of the file's
    /// birth and modification times, and `now` — which for a project made
    /// here is the Save As that made it.
    pub fn remember_project(&mut self, path: &Path, now: SystemTime) -> bool {
        let was = self.recent_projects.iter().position(|r| r.path == path);
        if was == Some(0) {
            return false;
        }
        let seen = was.map(|i| self.recent_projects.remove(i));
        let born = std::fs::metadata(path).ok().map(|m| {
            [m.created().ok(), m.modified().ok(), Some(now)]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(now)
        });
        let created = match (seen.as_ref().and_then(|r| r.created), born) {
            (Some(a), Some(b)) => Some(a.min(secs(b))),
            (a, b) => a.or(b.map(secs)).or(Some(secs(now))),
        };
        // Kept from the old entry, because an Open reads them back. A Save As
        // over some *other* project's file is put right by the app, which
        // writes this project's own choices in straight after.
        let (inputs, monitor) = seen.map(|r| (r.inputs, r.monitor)).unwrap_or_default();
        self.recent_projects.insert(
            0,
            RecentProject {
                path: path.to_path_buf(),
                opened: secs(now),
                created,
                inputs,
                monitor,
            },
        );
        self.recent_projects.truncate(RECENT_MAX);
        true
    }

    /// The input channels this machine remembers for the tracks of the project
    /// at `path` — empty for one it has never seen choose.
    pub fn track_inputs(&self, path: &Path) -> BTreeMap<TrackId, Vec<u32>> {
        self.recent_projects
            .iter()
            .find(|r| r.path == path)
            .map(|r| r.inputs.clone())
            .unwrap_or_default()
    }

    /// Remember `inputs` as what the tracks of the project at `path` record
    /// from. Returns whether that changed anything, so the caller writes the
    /// file only when it did.
    ///
    /// A project not on the recent list is not remembered: the list is what
    /// bounds how much of this the file holds.
    pub fn keep_track_inputs(&mut self, path: &Path, inputs: &BTreeMap<TrackId, Vec<u32>>) -> bool {
        match self.recent_projects.iter_mut().find(|r| r.path == path) {
            Some(r) if r.inputs != *inputs => {
                r.inputs = inputs.clone();
                true
            }
            _ => false,
        }
    }

    /// When each track of the project at `path` is heard, for those that
    /// chose.
    pub fn track_monitor(&self, path: &Path) -> BTreeMap<TrackId, String> {
        self.recent_projects
            .iter()
            .find(|r| r.path == path)
            .map(|r| r.monitor.clone())
            .unwrap_or_default()
    }

    /// Remember when the tracks of the project at `path` are heard. Whether
    /// that changed anything.
    pub fn keep_track_monitor(&mut self, path: &Path, monitor: &BTreeMap<TrackId, String>) -> bool {
        match self.recent_projects.iter_mut().find(|r| r.path == path) {
            Some(r) if r.monitor != *monitor => {
                r.monitor = monitor.clone();
                true
            }
            _ => false,
        }
    }

    /// What the sockets of the interface called `device` are called.
    pub fn names_of(&self, device: &str) -> &[String] {
        self.input_names.get(device).map_or(&[], Vec::as_slice)
    }

    /// Call socket `channel` (from 0) of `device` this. Whether that changed
    /// anything.
    pub fn name_input(&mut self, device: &str, channel: usize, name: &str) -> bool {
        let name = name.trim();
        if self
            .names_of(device)
            .get(channel)
            .map_or("", String::as_str)
            == name
        {
            return false;
        }
        if channel >= applause_session::MAX_INPUTS {
            return false;
        }
        let names = self.input_names.entry(device.to_string()).or_default();
        if names.len() <= channel {
            names.resize(channel + 1, String::new());
        }
        names[channel] = name.chars().take(24).collect();
        // Nothing is kept of an interface with no names left.
        while names.last().is_some_and(String::is_empty) {
            names.pop();
        }
        if names.is_empty() {
            self.input_names.remove(device);
        }
        true
    }

    /// The trims of the sockets of the interface called `device`, in decibels.
    pub fn trims_of(&self, device: &str) -> &[f32] {
        self.input_trims.get(device).map_or(&[], Vec::as_slice)
    }

    /// Trim socket `channel` (from 0) of `device` by this many decibels.
    /// Whether that changed anything.
    pub fn trim_input(&mut self, device: &str, channel: usize, db: f32) -> bool {
        let db = match db.is_finite() {
            true => (db.clamp(-24.0, 24.0) * 10.0).round() / 10.0,
            false => 0.0,
        };
        if self.trims_of(device).get(channel).copied().unwrap_or(0.0) == db {
            return false;
        }
        if channel >= applause_session::MAX_INPUTS {
            return false;
        }
        let trims = self.input_trims.entry(device.to_string()).or_default();
        if trims.len() <= channel {
            trims.resize(channel + 1, 0.0);
        }
        trims[channel] = db;
        while trims.last().is_some_and(|t| *t == 0.0) {
            trims.pop();
        }
        if trims.is_empty() {
            self.input_trims.remove(device);
        }
        true
    }

    /// Take `path` off the recent list.
    pub fn forget_project(&mut self, path: &Path) {
        self.recent_projects.retain(|r| r.path != path);
    }

    /// The keymap this build should run: the standard one, this frontend's own
    /// chords, then the user's rows on top.
    ///
    /// **Except rows naming an action `registry` lacks.** They stay in the
    /// file (one may be from a newer build), but bound here they would shadow
    /// the standard row for the same chord and turn a working key into "not an
    /// action this build has".
    pub fn keymap(&self, registry: &Registry) -> Keymap {
        let mut m = crate::verbs::keymap();
        for b in &self.bindings.bindings {
            if registry.get(&b.action).is_some() {
                m.bind(b.clone());
            }
        }
        m
    }
}

/// `roll_tools`, or the `note_click` string it replaced.
fn tools_or_click<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Tools, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Tools(Tools),
        Click(Tool),
    }
    Ok(match Either::deserialize(d)? {
        Either::Tools(t) => t,
        Either::Click(tool) => Tools {
            tool,
            ..Tools::default()
        },
    })
}

/// Where the settings file lives on this machine.
///
/// **Asked once, by the binary** (`App::adopt_machine`), and handed on from
/// there: [`Settings::load`] and [`Settings::save`] take the path, and the
/// Preferences window is told it. Nothing that a test runs works it out from
/// the environment, which is how the window's snapshot came to have one
/// developer's home directory in it.
pub fn path() -> PathBuf {
    config_root().join("settings.json")
}

/// `path` the way a person writes it: `~/.config/applause/settings.json`
/// when it is under `home`, and as it is otherwise.
pub fn shown(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        // A home of `/` is a container's, and `~/home/you/…` helps nobody.
        Some(rest) if home.is_some_and(|h| h.parent().is_some()) => {
            format!("~/{}", rest.display())
        }
        _ => path.display().to_string(),
    }
}

/// `$XDG_CONFIG_HOME/applause`, else `$HOME/.config/applause`, else a temp dir,
/// so a machine with no `HOME` gets a working app rather than a panic.
pub fn config_root() -> PathBuf {
    root_from(
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// The resolution, with the environment passed in, so a test need not set
/// `HOME` (which would break whichever test runs beside it).
fn root_from(xdg: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    xdg.filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".config")))
        .unwrap_or_else(std::env::temp_dir)
        .join("applause")
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_edit::keymap::{Binding, KeyChord};

    #[test]
    fn a_value_this_build_does_not_know_costs_itself_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut was = Settings { scale: 1.5, header_width: 250.0, ..Settings::default() };
        was.bindings.bind(Binding::new(KeyChord::ch('y'), "edit.undo"));
        let mut file = serde_json::to_value(&was).unwrap();
        file["theme"] = "octarine".into();
        file["roll_tools"]["tool"] = "chainsaw".into();
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let (now, why) = Settings::load(&path);
        assert_eq!((now.scale, now.header_width), (1.5, 250.0));
        assert_eq!(now.bindings, was.bindings);
        assert_eq!(now.theme, Settings::default().theme);
        let why = why.expect("it says what it left out");
        assert!(why.contains("theme") && why.contains("roll_tools.tool"), "{why}");
        assert!(path.with_extension("json.old").exists(), "and keeps the file as it was");
    }

    #[test]
    fn xdg_wins_then_home_then_a_temp_dir() {
        assert_eq!(
            root_from(Some("/xdg".into()), Some("/home/a".into())),
            PathBuf::from("/xdg/applause")
        );
        assert_eq!(
            root_from(None, Some("/home/a".into())),
            PathBuf::from("/home/a/.config/applause")
        );
        // A relative `XDG_CONFIG_HOME` is not one — the spec says it is
        // ignored, and honouring it would put the settings wherever the app
        // happened to be started from.
        assert_eq!(
            root_from(Some("relative".into()), Some("/home/a".into())),
            PathBuf::from("/home/a/.config/applause")
        );
        assert!(
            root_from(None, None).ends_with("applause"),
            "a machine with no HOME still runs"
        );
    }

    #[test]
    fn the_file_is_shown_the_way_a_person_writes_it() {
        let file = Path::new("/home/a/.config/applause/settings.json");
        assert_eq!(
            shown(file, Some(Path::new("/home/a"))),
            "~/.config/applause/settings.json"
        );
        // Somebody else's home, no home, and a container's `HOME=/`.
        for home in [Some(Path::new("/home/b")), None, Some(Path::new("/"))] {
            assert_eq!(shown(file, home), file.display().to_string());
        }
    }

    #[test]
    fn settings_are_read_from_and_written_to_the_file_they_are_given() {
        // Not wherever the environment says: a test names a folder of its own,
        // and the developer's settings are neither read nor replaced.
        let dir = tempfile::tempdir().expect("a scratch folder");
        let file = dir.path().join("deeper").join("settings.json");

        let (fresh, why) = Settings::load(&file);
        assert_eq!((fresh, why), (Settings::default(), None), "a first run");

        let mine = Settings {
            scale: 1.5,
            ..Settings::default()
        };
        mine.save(&file).expect("the folder is made on the way");
        assert_eq!(Settings::load(&file), (mine, None));

        std::fs::write(&file, "not json").unwrap();
        let (back, why) = Settings::load(&file);
        assert_eq!(back, Settings::default(), "a bad file costs the settings");
        assert!(
            why.is_some_and(|w| w.contains("settings.json")),
            "and says so"
        );
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let mut s = Settings {
            scale: 1.25,
            roll_tools: Tools {
                tool: Tool::Repeat,
                pencil: Some(NoteLen::Last),
                repeat: NoteLen::Ticks(PPQN / 2),
                velocity: VelocityEdit::Independent,
                hold: applause_edit::ops::tonal::Hold::Chord,
                limit: 7,
                chords: true,
                stamp: applause_edit::ops::tonal::Stamp {
                    kind: applause_edit::ops::tonal::Kind::Key(4),
                    inversion: 1,
                    voicing: applause_edit::ops::tonal::Voicing::Drop2,
                },
                channel: 0,
                colour: NoteColour::Voice,
                highlight: false,
                hear: false,
                sounds: false,
                snap_to: SnapTo::Lines,
                fold: Fold::Used,
                stroke: LineBy::Slide,
                ease: false,
                pressure: true,
                wave: MusicalTime(PPQN / 4),
            },
            // Not the defaults, so the round trip has something to lose.
            default_instrument: None,
            colour_new_tracks: false,
            keep_pitch: false,
            open_new_plugins: false,
            monitor_inputs: true,
            plugin_columns: false,
            keep_windows_above: false,
            open_in_tabs: false,
            theme: crate::theme::Theme::Light,
            folders: Folders {
                projects: Some("/songs".into()),
                ..Folders::default()
            },
            recent_projects: vec![RecentProject {
                path: "/songs/Ballad.applause".into(),
                opened: 1_700_000_000,
                created: Some(1_600_000_000),
                inputs: [(TrackId(3), vec![4, 5])].into(),
                monitor: BTreeMap::new(),
            }],
            ..Settings::default()
        };
        s.bindings
            .bind(Binding::new(KeyChord::ctrl('t'), "track.add-midi"));

        let json = serde_json::to_string_pretty(&s).expect("serialize");
        assert!(
            json.contains("ctrl+t"),
            "chords are written as chords:\n{json}"
        );
        let back: Settings = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, s);
    }

    #[test]
    fn a_file_from_another_version_still_loads() {
        // Every field defaulted, so a file written before a field existed —
        // or after one was removed — is not a reason to refuse to start.
        let s: Settings = serde_json::from_str("{}").expect("an empty object is a valid file");
        assert_eq!(s, Settings::default());
        let s: Settings = serde_json::from_str(r#"{"scale": 1.5, "from_the_future": 7}"#)
            .expect("unknown fields");
        assert_eq!(s.scale, 1.5);
        assert_eq!(
            s.roll_tools,
            Tools::default(),
            "missing fields take the current default"
        );
        assert!(
            s.plugin_columns,
            "a file from before the setting gets columns, as a new one does"
        );
        // The old note-click choice is the tool it became.
        let s: Settings = serde_json::from_str(r#"{"note_click": "select"}"#).unwrap();
        assert_eq!(s.roll_tools.tool, Tool::Cursor);
        let s: Settings = serde_json::from_str(r#"{"note_click": "add"}"#).unwrap();
        assert_eq!(s.roll_tools.tool, Tool::Pencil);
    }

    #[test]
    fn a_new_midi_track_sounds_unless_this_machine_says_otherwise() {
        let synth = Some(PluginRef::Builtin(BuiltinId::PolySynth));
        assert_eq!(Settings::default().default_instrument, synth);

        // The file every build before this one wrote: `null` under the old
        // name, put there by saving something else. It is not a choice.
        let old: Settings =
            serde_json::from_str(r#"{"scale": 1.0, "default_instrument": null}"#).unwrap();
        assert_eq!(old.default_instrument, synth);

        // An empty slot that *was* chosen is written under the new name, and
        // stays chosen.
        let chosen = Settings {
            default_instrument: None,
            ..Settings::default()
        };
        let json = serde_json::to_string(&chosen).unwrap();
        assert!(
            json.contains(r#""new_midi_track_instrument":null"#),
            "{json}"
        );
        assert!(!json.contains("default_instrument"), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.default_instrument, None);
    }

    #[test]
    fn the_users_rows_win_over_the_defaults() {
        // `Keymap` resolves ties in favour of the last row.
        let mut s = Settings::default();
        let space = KeyChord::named(applause_edit::keymap::Named::Space);
        assert_eq!(
            s.keymap(&registry())
                .resolve(space, applause_edit::Focus::default(), false),
            Some("transport.play-stop")
        );

        s.bindings.bind(Binding::new(space, "transport.record"));
        assert_eq!(
            s.keymap(&registry())
                .resolve(space, applause_edit::Focus::default(), false),
            Some("transport.record")
        );
    }

    #[test]
    fn a_project_goes_to_the_top_of_the_recent_list_and_keeps_its_birthday() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let song = dir.path().join("Song.applause");
        let demo = dir.path().join("Demo.applause");
        std::fs::write(&song, b"pk").unwrap();
        let mut s = Settings::default();
        let day = |d: u64| time(1_800_000_000 + d * 86_400);

        // Seen for the first time: made no later than its file, which was
        // written just now — and no later than now, either way.
        assert!(s.remember_project(&song, day(0)));
        let first = s.recent_projects[0].clone();
        assert_eq!(first.opened, secs(day(0)));
        assert!(first.created.is_some_and(|c| c <= secs(day(0))));

        // A project that is not there (yet) is made "now".
        assert!(s.remember_project(&demo, day(1)));
        assert_eq!(s.recent_projects[0].created, Some(secs(day(1))));

        // Opening the one on top again is not a change; opening the other
        // moves it up and keeps when it was made, although the file is new.
        assert!(!s.remember_project(&demo, day(2)));
        std::fs::write(&song, b"pk again").unwrap();
        assert!(s.remember_project(&song, day(3)));
        let paths: Vec<_> = s.recent_projects.iter().map(|r| r.path.clone()).collect();
        assert_eq!(paths, [song.clone(), demo.clone()]);
        assert_eq!(s.recent_projects[0].created, first.created);
        assert_eq!(s.recent_projects[0].opened, secs(day(3)));

        s.forget_project(&song);
        assert_eq!(s.recent_projects.len(), 1);
    }

    #[test]
    fn a_projects_track_inputs_are_kept_with_its_place_on_the_list() {
        let mut s = Settings::default();
        let song = Path::new("/nowhere/Song.applause");
        let other = Path::new("/nowhere/Other.applause");
        let mine: BTreeMap<TrackId, Vec<u32>> = [(TrackId(2), vec![2, 3])].into();

        // Not on the list, so not kept: the list is what bounds the file.
        assert!(!s.keep_track_inputs(song, &mine));
        assert!(s.track_inputs(song).is_empty());

        s.remember_project(song, time(10));
        assert!(s.keep_track_inputs(song, &mine));
        assert!(
            !s.keep_track_inputs(song, &mine),
            "the same again is no change"
        );
        assert_eq!(s.track_inputs(song), mine);

        // Opening something else and coming back moves the entry, choices and
        // all; the other project has none of them.
        s.remember_project(other, time(20));
        assert!(s.track_inputs(other).is_empty());
        s.remember_project(song, time(30));
        assert_eq!(s.track_inputs(song), mine);

        s.forget_project(song);
        assert!(s.track_inputs(song).is_empty());
    }

    #[test]
    fn the_recent_list_is_only_so_long() {
        let mut s = Settings::default();
        for i in 0..RECENT_MAX + 5 {
            s.remember_project(Path::new(&format!("/nowhere/{i}.applause")), time(i as u64));
        }
        assert_eq!(s.recent_projects.len(), RECENT_MAX);
        assert_eq!(
            s.recent_projects[0].path,
            Path::new(&format!("/nowhere/{}.applause", RECENT_MAX + 4)),
            "the oldest fell off, not the newest"
        );
    }

    #[test]
    fn a_browser_starts_in_the_folder_for_what_it_is_choosing() {
        // By what the action asks for, so a new verb needs no list entry.
        const PROJECTS: &[&str] = &["applause"];
        const WAV: &[&str] = &["wav"];
        let cases = [
            (
                Picking::open("Open", &["applause", "json"]),
                Folder::Projects,
            ),
            (Picking::save("Save", PROJECTS), Folder::Projects),
            (Picking::open("Load", &["sf2", "sf3"]), Folder::SoundFonts),
            (Picking::open("Open", &["sfz", "sf2"]), Folder::Imports),
            (Picking::open("Import", WAV), Folder::Imports),
            (Picking::save("Bounce", WAV), Folder::Exports),
            (Picking::directory("Export"), Folder::Exports),
        ];
        for (picking, folder) in cases {
            assert_eq!(Folder::for_picking(&picking), folder, "{picking:?}");
        }
        let mut f = Folders::default();
        f.set(Folder::Imports, Some("/samples".into()));
        assert_eq!(f.get(Folder::Imports), Some(Path::new("/samples")));
        assert_eq!(f.get(Folder::Exports), None);
    }

    fn registry() -> Registry {
        let mut r = Registry::standard();
        crate::verbs::install(&mut r);
        r
    }

    #[test]
    fn a_row_for_a_verb_this_build_lacks_does_not_shadow_the_default() {
        // The file this was reported from: two rows for Ctrl+D, the later one
        // naming a verb merged into `edit.duplicate` months before. The later
        // row won, so Ctrl+D said "not an action this build has" everywhere.
        let json = r#"{"bindings": [
            {"chord": "ctrl+d", "action": "clip.duplicate-selected"},
            {"chord": "ctrl+d", "action": "note.duplicate"},
            {"chord": "ctrl+shift+k", "action": "from.the-future"}
        ]}"#;
        let mut s: Settings = serde_json::from_str(json).unwrap();
        s.bindings.upgrade();
        let m = s.keymap(&registry());
        let at = |c| m.resolve(c, applause_edit::Focus::default(), false);
        assert_eq!(at(KeyChord::ctrl('d')), Some("edit.duplicate"), "renamed");
        assert_eq!(at(KeyChord::ctrl_shift('k')), None, "unknown rows are not bound");
        assert!(
            s.bindings
                .bindings
                .iter()
                .any(|b| b.action == "from.the-future"),
            "but they stay in the file"
        );
    }
}
