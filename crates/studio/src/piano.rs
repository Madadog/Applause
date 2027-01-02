//! **The piano roll** — one surface, three placements.
//!
//! [`Roll`] paints into a rectangle. The full-window editor, the split pane
//! and a track row are the same call with a different rectangle and two
//! flags, so a gesture is written once and works everywhere.
//!
//! # It borrows the timeline's [`View`]
//!
//! The roll does not own a horizontal axis — it is handed the arrangement's.
//! Bar 9 is therefore at the same x in the roll as in the ruler above, and
//! zooming one zooms the other.
//!
//! The vertical axis it does own ([`Pitch`]), because nothing else has one —
//! one per clip, in a [`RollState`], so rolls of several clips stacked
//! together each keep their own keyboard.
//!
//! The full-window placement is the exception: it is handed a time axis of its
//! own ([`Roll::own_time`]), so zooming the roll there leaves the
//! arrangement's zoom alone.
//!
//! # The gestures are the arrangement's, one dimension richer
//!
//! Same shape as [`crate::arrange`]: a grab goes into egui's temp memory, every
//! frame draws a **ghost**, and the mouse coming up emits one batch through
//! `applause_edit::ops::notes`. A note drag carries pitch *and* time, which is
//! why `ops::notes::move_by` takes both — one gesture, one undo entry, both
//! axes.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke, Ui,
};

use applause_edit::action::Edit;
use applause_edit::focus::{Focus, PianoTarget};
use applause_edit::snap::SHORTEST;
use applause_edit::{ops, GridOf, Selection, Snap};
use applause_model::automation::AutomationTarget;
use applause_model::clip::{Clip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, LaneId, NoteId, TrackId};
use applause_model::note::{Expr, Expression, Note, NoteCommand};
use applause_model::transport::Transient;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::grid;
use crate::grids::{spot, Spot};
use crate::hold::{self, Held, COPY, FREE};
use crate::intent::Intent;
use crate::pitch::{self, Pitch};
use crate::settings::{NoteLen, Tool, Tools, VelocityEdit};
use crate::theme;
use crate::view::View;

use ratios::{Aim, Going, Put};

mod bend;
pub mod drum_roll;
pub mod lanes;
mod names;
pub mod overview;
mod phrase;
mod ratios;
pub(crate) mod sounds;
pub mod shape;
mod strip;
mod touch;
pub mod tracks;
pub mod tunings;
mod writing;

pub use strip::STRIP_H;

/// The keyboard gutter's width, in points.
pub const KEYS_W: f32 = 46.0;
/// The "back" chip above the keyboard, in points.
const BACK_W: f32 = 40.0;
/// The lane under the notes' height until it is dragged, in points.
pub const VEL_H: f32 = 52.0;
/// The shortest the lane may be dragged.
pub const MIN_LANE_H: f32 = 24.0;
/// The most of a roll the lane may take.
const MAX_LANE_SHARE: f32 = 0.6;
/// How tall the grip along the lane's top edge is.
const LANE_GRIP: f32 = 6.0;
/// The controllers the lane's menu offers to add a lane for, with names.
/// A roll shorter than this has no velocity lane, so that two or three
/// stacked in the split pane still have room for their notes.
pub const MIN_LANE_ROLL_H: f32 = 170.0;
/// A roll shorter than this has no chord lane either.
pub const MIN_CHORDS_ROLL_H: f32 = 180.0;
/// How thick the scrollbars are, down the right of the notes and along their
/// bottom.
pub const SCROLL_W: f32 = 10.0;
/// The ruler over the notes, in a placement with a gutter: bar numbers, the
/// playhead, and the clip's extent with its end to drag.
pub const RULER_H: f32 = 18.0;
/// How much one press of a zoom button zooms, either axis.
const ZOOM_STEP: f32 = 1.35;

/// How close to a note's edge counts as grabbing it, capped at a third of the
/// note so a short note can still be moved rather than only resized.
const EDGE_W: f32 = 5.0;
/// A note narrower than this is taken hold of as if it were this wide, and is
/// moved, wherever it is pressed: a 1/128 seen from far off has no room for two
/// ends. It is resized from nearer, or by the arrow keys.
const HELD_W: f32 = 6.0;
/// How close to a clip's side counts as grabbing it: with a tool that takes hold of
/// things, either side of the line. One that writes takes it from outside, a
/// little wider, because the first note of a part is written right inside its start.
const SIDE_W: f32 = 4.0;
const SIDE_OUT_W: f32 = 6.0;
/// And the end from inside, because the next note is written right after it.
const PEN_SIDE_W: f32 = 3.0;
/// The tool buttons down the sidebar: their size, and where they start under
/// the gutter's other rows.
const TOOL_W: f32 = 26.0;
const TOOL_H: f32 = 20.0;
const TOOLS_Y: f32 = 22.0 + 4.0 * 18.0 + 6.0;
/// From one tool to the next on the strip of a row of the timeline.
const ROW_TOOL_W: f32 = 24.0;
/// What the two tools that draw on notes do, in the gutter while one is in hand.
const BEND_SAID: &str = "Drag from a note to bend it: it goes where the pointer goes. Shift keeps to \
    whole keys. Click for a point to drag; right-click or right-drag to take points out; \
    Alt-drag the line to curve it";
const MODULATION_SAID: &str = "Drag from a note to draw its modulation, up for more. Click for a \
    point to drag; right-click or right-drag to take points out; Alt-drag the line to curve it";
const PRESSURE_SAID: &str = "Drag from a note to draw how hard its key is pressed, up for more. Click \
    for a point to drag; right-click or right-drag to take points out; Alt-drag the line to curve it";
const SLIDE_SAID: &str = "Drag from where a slide begins to where it ends: it lands on the grid and on a \
    key. Drag back to come from there. Click for a point to drag; right-drag takes them out";
const SWELL_SAID: &str = "Drag from where a swell begins to where it ends, and how much. \
    Click for a point to drag; right-drag takes them out";
const WAVE_SAID: &str = "Drag along a note: the wave is as deep as the line you draw is far \
    from where you began. Right-drag takes its points out";

/// What a tool that draws on notes does, the way it draws now.
fn line_said(which: applause_model::note::Expr, stroke: crate::settings::LineBy) -> &'static str {
    use crate::settings::LineBy;
    use applause_model::note::Expr;
    match (stroke, which) {
        (LineBy::Free, Expr::Pitch) => BEND_SAID,
        (LineBy::Free, Expr::Modulation) => MODULATION_SAID,
        (LineBy::Free, Expr::Pressure) => PRESSURE_SAID,
        (LineBy::Slide, Expr::Pitch) => SLIDE_SAID,
        (LineBy::Slide, Expr::Modulation | Expr::Pressure) => SWELL_SAID,
        (LineBy::Wave, _) => WAVE_SAID,
    }
}

/// What the switch for shading the rows does.
const HIGHLIGHT_SAID: &str = "Shade the rows by the scale or the chords, and mark the notes outside the key. \
    Off, the rows are a plain keyboard's";

/// How far apart the stalks of notes that start together stand in the
/// velocity lane, and how many of them are told apart before the rest share
/// the last place.
const VEL_FAN: f32 = 5.0;
const VEL_FAN_MOST: usize = 7;
/// How hard a note drawn — or a key clicked — is struck. One constant for
/// both, so the preview sounds like the note the gesture writes.
pub const DEFAULT_VELOCITY: f32 = 0.8;
/// How long a preview that nobody is holding down sounds for, in seconds.
///
/// A click is over in a few tens of milliseconds — long enough to hear a
/// click and not a note — so a note added or clicked gets this instead.
const ONE_SHOT: f64 = 0.25;
/// A note narrower or shorter than this has no room for its name.
const NOTE_LABEL_W: f32 = 26.0;
const NOTE_LABEL_H: f32 = 10.0;
/// Below this key height the gutter labels only the Cs.
const MIN_KEY_LABEL_H: f32 = 15.0;
/// Below this key height it labels nothing at all.
const MIN_C_LABEL_H: f32 = 7.0;
/// The least height of a key at which the name of what it plays can be read.
const MIN_WORD_H: f32 = 8.0;

/// What the lane under the notes shows.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum LaneShows {
    /// A lollipop per note.
    #[default]
    Velocity,
    /// The same for how fast each note's key comes up.
    Release,
    /// The track's automation lane for this target, drawn and edited as the
    /// arrangement draws it — a controller the part plays (a CC, the wheel,
    /// aftertouch), or anything else the track automates.
    Automation(AutomationTarget),
}

/// The lanes under the notes: how tall, and what each shows. One set for the
/// whole window, so every stacked roll shows the same.
#[derive(Clone, PartialEq, Debug)]
pub struct LaneView {
    pub h: f32,
    pub shows: LaneShows,
    /// Those under the first.
    pub more: Vec<lanes::Another>,
}

impl Default for LaneView {
    fn default() -> Self {
        Self {
            h: VEL_H,
            shows: LaneShows::Velocity,
            more: Vec::new(),
        }
    }
}

/// What one track's roll remembers between frames.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct RollState {
    /// Where its keyboard is.
    pub pitch: Pitch,
    /// Its note canvas's height last frame, in a placement with a gutter;
    /// zero before the first.
    pub h: f32,
    /// Whether its notes have been framed yet. Framing is a once-per-roll
    /// event: refitting every frame would spring back every scroll.
    pub fitted: bool,
    /// How many rows it had last frame (128 unless it is folded; zero before
    /// the first), so that folding it frames its notes again.
    pub rows: u16,
    /// Where it was to be looked at last frame with nothing in it.
    pub home: Option<(u8, u8)>,
    /// How it looks while it is a drum roll.
    pub drums: drum_roll::Looks,
    /// The selected notes as they were last looked at.
    pub picked: Picked,
    /// A bit for each MIDI channel whose notes are not shown. They play all the
    /// same.
    pub hidden: u16,
}

/// The selected notes: which, where, and whether all of them were in view.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Picked {
    /// The song's revision and what is selected in it, so that ten thousand
    /// notes are gone through when one of those changes and not every frame.
    seen: (u64, usize, u64),
    who: u64,
    whither: u64,
    /// The pen has written and what it wrote is not selected yet; and what is selected is
    /// that.
    writing: bool,
    penned: bool,
    /// The pitches and starts alone: what a change of is a move.
    placed: u64,
    /// The song's revision as a drag in the canvas let go of them. That was
    /// heard already.
    dropped: Option<u64>,
    /// Lowest and highest pitch, first start and last end.
    span: Option<(u8, u8, MusicalTime, MusicalTime)>,
    /// How many there are, and the lowest and highest row they are on.
    many: usize,
    rows: [u8; 2],
    within: bool,
    channel: OnChannel,
}

/// The MIDI channel of the first of the selected notes and whether others are on
/// another, for the selection it was last looked up for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct OnChannel {
    seen: Option<(u64, u64)>,
    first: Option<u8>,
    mixed: bool,
}

/// A number that is another for every other selection, and much less work than asking
/// of each note whether it is in it.
fn mark(set: &applause_edit::id_set::IdSet<NoteId>) -> u64 {
    set.iter().fold(set.len() as u64, |h, id| (h.rotate_left(5) ^ id.get()).wrapping_mul(0x517c_c1b7_2722_0a95))
}

/// Everything the roll reads, borrowed.
pub struct Roll<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    pub transient: &'a Transient,
    pub snap: Snap,
    /// The tool, and each tool's options — changed from the sidebar, and
    /// saved by the app when they change.
    pub tools: &'a mut Tools,
    /// The clip with the keyboard: what `Focus::Piano` names until a press
    /// lands on another of [`open`](Self::open). The roll is always *of*
    /// something.
    pub target: PianoTarget,
    /// Every clip on the target's track the roll is editing — the selected
    /// ones, pooled into one roll. The track's other MIDI clips are drawn as
    /// ghosts, a click away.
    pub open: &'a [ClipId],
    /// The time axis: the arrangement's, shared — or, with
    /// [`own_time`](Self::own_time), the full roll's own.
    pub view: &'a mut View,
    /// This track's keyboard, canvas height and framing.
    pub state: &'a mut RollState,
    /// Whether the time axis is the roll's own rather than the arrangement's,
    /// which decides whether Fit may zoom it.
    pub own_time: bool,
    pub ids: &'a mut IdAlloc,
    /// The automation lanes' window state — the tool in hand among it — for
    /// a lane shown along the roll's foot. See [`crate::auto::State`].
    pub lanes: &'a mut crate::auto::State,
    /// The current focus, so the roll knows whether it already has it — and
    /// draws a ring when it does.
    pub focus: Focus,
    /// The width of the left column, in points — **not** the keyboard's width.
    ///
    /// The keyboard is [`KEYS_W`] wide and sits at the right of this column,
    /// which matches the arrangement's track headers so that a tick is at the
    /// same *pixel* in both canvases. On the timeline it is the keyboard alone.
    /// Zero draws no gutter at all, and no scrollbars, zoom buttons or tools.
    pub gutter: f32,
    /// Draw the lane under the notes — velocity, or a controller.
    pub velocity: bool,
    /// How tall that lane is, and what it shows. Dragging its top edge
    /// changes the height; its menu changes what it shows.
    pub lane: &'a mut LaneView,
    /// Plugin parameters' own names for the lanes that drive them, for the
    /// lane's menu and label.
    pub param_names: Option<&'a std::collections::BTreeMap<LaneId, String>>,
    /// Whether the roll is in a window of its own, where its way home is
    /// Dock rather than back.
    pub detached: bool,
    /// The key to show, if one is set: rows outside it are shaded as black
    /// keys otherwise are, and the root's rows are marked.
    pub scale: Option<applause_model::prefs::Scale>,
    /// The song's own chords and key: what each note is, the rows shaded by
    /// them where no scale is set, and the chord lane under the ruler.
    pub harmony: Option<crate::harmony::InRoll>,
    /// How Fit frames the clip: the least it shows, and the room around it.
    pub fit: crate::settings::RollFit,
    /// What is being recorded, of which the roll shows the notes going to its
    /// own track — see [`crate::growing`].
    pub growing: &'a [applause_session::Growing],
    /// The drum kit the target's track is in: draw lanes rather than a
    /// keyboard, for every track of it. See [`drum_roll`].
    pub kit: Option<&'a applause_edit::drums::Kit>,
    /// What came later than the placements that build a roll by hand: the
    /// song as it was read, and whether this roll carries the strip.
    pub more: More,
}

/// The rest of what a roll is told. All of it has a default that is the roll
/// as it was before there was any of it, which is what the loop browser's
/// picture wants.
#[derive(Clone, Default)]
pub struct More {
    /// The song's keys and chords, for holding a note to them. Apart from
    /// [`Roll::harmony`], which is only there while some of it is *shown*.
    pub heard: Option<std::sync::Arc<applause_edit::harmony::Analysis>>,
    /// Whether to draw the strip of switches along the top: the first roll of
    /// a stack does, since what is on it belongs to every roll.
    pub strip: bool,
    /// The session's revision, for a panel that has to know when somebody
    /// else has edited the song.
    pub revision: u64,
    /// What Quantize rounds to, as the toolbar has it.
    /// The grid the notes are on, for its button on the strip.
    pub grid: Option<crate::grids::Shown>,
    /// A reshaping panel a verb asked this roll to open.
    pub ask: Option<shape::Kind>,
    /// The groove that was copied, for the panel that puts it on.
    pub groove: Option<applause_edit::ops::groove::Groove>,
    /// Step entry is on: the letters are a piano. Shown on the strip.
    pub typing: bool,
    /// A roll under another in a stack: the tools and their options are on
    /// the one above, and are not said again.
    pub under: bool,
    /// Open on the timeline, in its track's own row: the keys alone beside it,
    /// no ruler, and its tools on the strip.
    pub in_row: bool,
    /// Where the strip's left end is this frame, over the gutter: the tools
    /// go there when there is a strip, and leave the gutter to their options.
    pub(crate) tools_at: Option<Rect>,
    /// Ctrl is down: the end of the selected notes repeats them when pulled.
    pub(crate) again: bool,
    /// Where the roll ends, for a line down all of it.
    pub(crate) foot: f32,
    /// Which lane under the notes is being drawn, whether there are others,
    /// what they all show, and what its menu asked for.
    pub(crate) nth_lane: usize,
    pub(crate) several: bool,
    pub(crate) lanes_shown: Vec<LaneShows>,
    pub(crate) ask_lanes: Option<lanes::Ask>,
    /// Alt is down: a note goes where the pointer is, whatever it is held to.
    /// Worked out by the roll each frame.
    pub(crate) free: bool,
    /// Other tracks' notes, to draw faintly behind this one's: what the part
    /// is being written against. Never pressed, never edited.
    pub behind: std::sync::Arc<[Behind]>,
    /// Where the sounds of what it sings are, if it sings.
    pub sung: Option<std::sync::Arc<sounds::Sung>>,
    /// How brightly the keys of each track shown are lit by what is played.
    pub lit: Lit,
    /// What the track's plugin calls its notes, if it is one that says.
    pub named: Option<std::sync::Arc<[(u8, String)]>>,
    /// What the keys are for besides notes. Worked out by the roll.
    pub(crate) keys: names::KeyNames,
    /// The frame round the selection this frame, if several notes are
    /// selected. Worked out by the roll.
    pub(crate) frame: Option<Frame>,
    /// What the tools that draw on notes are about, this frame. Worked out by
    /// the roll.
    pub(crate) lines: bend::Lines,
}

/// How brightly each key is lit, from 0 to 1, by track.
pub type Lit = std::collections::BTreeMap<TrackId, [f32; 128]>;

/// One other track's notes, as a roll draws them behind its own.
#[derive(Clone, Debug)]
pub struct Behind {
    pub track: TrackId,
    pub colour: Color32,
    /// The longest of them, which says how far back a note that reaches the
    /// left edge can start.
    pub longest: MusicalTime,
    /// `(start in the song, length, key)`, in order of start.
    pub notes: std::sync::Arc<[(MusicalTime, MusicalTime, Put)]>,
}

impl Behind {
    /// What `track` plays, as a roll draws it behind another track's notes:
    /// its clips that sound, and of those the notes that do.
    pub fn of(doc: &Document, track: TrackId) -> Option<Self> {
        let t = doc.track(track)?;
        let index = doc.tracks.iter().position(|x| x.id == track).unwrap_or(0);
        let mut notes = Vec::new();
        for c in t.clips.iter().filter(|c| !c.muted) {
            for n in c
                .notes
                .iter()
                .filter(|n| !n.expression.muted && n.start < c.len)
            {
                let len = MusicalTime(n.len.0.min((c.len - n.start).0));
                notes.push((c.start + n.start, len, Put::from(n)));
            }
        }
        notes.sort_by_key(|n| n.0);
        let longest = notes.iter().map(|n| n.1).max().unwrap_or_default();
        Some(Self {
            track,
            colour: match t.colour {
                Some(c) => theme::rgb(c),
                // Tracks nobody has coloured are told apart by where they
                // are in the list.
                None => strip::wheel((index as f32 * 0.381_966).fract()),
            },
            longest,
            notes: notes.into(),
        })
    }
}

/// Which line of its chord each note of the roll is.
type Voices = std::collections::HashMap<(ClipId, NoteId), u8>;

/// One clip the roll shows, as this frame sees it: one it is editing, or a
/// ghost — another clip on the same track, drawn faintly.
#[derive(Clone, Debug)]
struct Part<'a> {
    track: TrackId,
    clip: ClipId,
    start: MusicalTime,
    len: MusicalTime,
    notes: std::borrow::Cow<'a, [Note]>,
}

impl<'a> Part<'a> {
    fn of(track: TrackId, c: &'a Clip) -> Self {
        Self {
            track,
            clip: c.id,
            start: c.start,
            len: c.len,
            notes: std::borrow::Cow::Borrowed(&c.notes),
        }
    }

    fn end(&self) -> MusicalTime {
        self.start + self.len
    }

    /// Whether `t` is inside the clip — where a note may be drawn.
    fn holds(&self, t: MusicalTime) -> bool {
        self.start <= t && t < self.end()
    }
}

/// A clip, and the part of the song it has or could have: see `room_at`.
struct Room {
    clip: ClipId,
    start: MusicalTime,
    end: MusicalTime,
}

/// The clip at `t` among `parts`: the later one where two overlap, as the
/// arrangement draws the later one on top.
fn part_at<'p, 'a>(parts: &'p [Part<'a>], t: MusicalTime) -> Option<&'p Part<'a>> {
    parts.iter().rev().find(|p| p.holds(t))
}

/// Every note in `parts`, with the clip it is in.
fn each<'p, 'a>(parts: &'p [Part<'a>]) -> impl Iterator<Item = (&'p Part<'a>, &'p Note)> {
    parts
        .iter()
        .flat_map(|p| p.notes.iter().map(move |n| (p, n)))
}

/// A gesture in flight, in egui's temp memory, as in [`crate::arrange`].
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Grab {
    #[default]
    None,
    /// Moving the selected notes, from the tick and pitch first grabbed.
    /// `velocity` is the grabbed note's own, so the preview sounds it as it is
    /// written.
    Move {
        tick: MusicalTime,
        pitch: u8,
        velocity: f32,
        /// Where the grabbed note starts in the song: what lands on a grid
        /// line when notes are put onto the grid.
        start: MusicalTime,
        /// The grabbed note, if it is one and not the frame round them all, and
        /// what would sound where it was grabbed.
        own: Option<Put>,
        sounds: f32,
    },
    /// Dragging one edge of the selection. `left` is the start edge; `len`
    /// the grabbed note's length, which the drag leaves as the length the
    /// next drawn note gets.
    Resize {
        tick: MusicalTime,
        left: bool,
        len: MusicalTime,
        /// Where the grabbed edge is in the song.
        edge: MusicalTime,
    },
    /// A rubber band from an empty spot: where the button went down, in raw
    /// ticks and fractional pitch — a band is drawn and measured exactly
    /// where the pointer is, never on the grid or a row boundary. `xor`
    /// (Ctrl+Shift) flips what it catches in the selection rather than
    /// replacing it.
    Band {
        tick: MusicalTime,
        pitch: f32,
        xor: bool,
    },
    /// The pencil drawing a note as long as the drag, in `clip`, from `from`
    /// (on the grid).
    Draw {
        clip: ClipId,
        from: MusicalTime,
        aim: Aim,
    },
    /// The pencil at a fixed length: a note put down at the press and
    /// carried by the drag, kept inside its clip's `lo..hi`.
    Place {
        clip: ClipId,
        len: MusicalTime,
        lo: MusicalTime,
        hi: MusicalTime,
    },
    /// The repeat tool painting a run of notes `len` long, end to end from
    /// `from`, inside `lo..hi`. Each step's pitch is beside the grab in temp
    /// memory — see [`Run`].
    Repeat {
        clip: ClipId,
        from: MusicalTime,
        len: MusicalTime,
        lo: MusicalTime,
        hi: MusicalTime,
    },
    /// The knife dragged along a grid line, from a fractional pitch: every
    /// note it crosses is cut there.
    Knife { tick: MusicalTime, pitch: f32 },
    /// A selected note dragged with Ctrl from where the button went down: how
    /// hard they are struck.
    Harder { hit: Hit, from: Pos2 },
    /// A clip's side, in the canvas. `left` is its start.
    Side { clip: ClipId, left: bool },
    /// Setting velocity in the lane. `opened` is whether the first frame has
    /// already opened an undo entry — see [`Intent::Amend`].
    Velocity { opened: bool },
    /// A side handle of the selection's frame: the selection from `t0` to
    /// `t1` is stretched in time, the other side staying where it is.
    Stretch {
        tick: MusicalTime,
        left: bool,
        t0: MusicalTime,
        t1: MusicalTime,
    },
}

/// Ctrl, on the end of the selected notes.
const AGAIN: Held = (hold::Key::Ctrl, "repeat them up to here");

impl Grab {
    /// What can be held while it is dragged.
    fn holds(self) -> &'static [Held] {
        match self {
            Grab::Move { .. } => &[FREE, COPY],
            Grab::Stretch { left: false, .. } => &[FREE, AGAIN],
            Grab::Resize { .. } | Grab::Stretch { .. } | Grab::Side { .. } => &[FREE],
            Grab::Draw { .. } | Grab::Place { .. } => &[FREE],
            // These are placed by where they were pressed, or not on the grid.
            Grab::Repeat { .. } | Grab::Knife { .. } | Grab::Band { .. } => &[],
            Grab::Velocity { .. } | Grab::Harder { .. } | Grab::None => &[],
        }
    }
}

/// The frame round a selection of several notes: where it is in the song and
/// on the screen. Its sides are handles that stretch it in time, and the bar
/// along its top moves it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Frame {
    t0: MusicalTime,
    t1: MusicalTime,
    rect: Rect,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Handle {
    Left,
    Right,
    Bar,
}

/// How wide a side handle is, and how tall the bar; and the gap between
/// either and the notes, so that a note's own edge is still a note's.
const HANDLE_W: f32 = 7.0;
const HANDLE_GAP: f32 = 2.0;

impl Frame {
    fn handle(&self, which: Handle) -> Rect {
        let r = self.rect;
        match which {
            Handle::Left => Rect::from_min_max(
                pos2(r.min.x - HANDLE_GAP - HANDLE_W, r.min.y),
                pos2(r.min.x - HANDLE_GAP, r.max.y),
            ),
            Handle::Right => Rect::from_min_max(
                pos2(r.max.x + HANDLE_GAP, r.min.y),
                pos2(r.max.x + HANDLE_GAP + HANDLE_W, r.max.y),
            ),
            Handle::Bar => Rect::from_min_max(
                pos2(r.min.x, r.min.y - HANDLE_GAP - HANDLE_W),
                pos2(r.max.x, r.min.y - HANDLE_GAP),
            ),
        }
    }

    fn at(&self, p: Pos2) -> Option<Handle> {
        [Handle::Left, Handle::Right, Handle::Bar]
            .into_iter()
            .find(|h| self.handle(*h).contains(p))
    }
}

/// The repeat tool's run so far: where the hand was for each step from the press, the
/// step's number signed by which way the drag went.
type Run = Vec<(i64, Aim)>;

/// Where a gesture in flight would put what it holds, from the grab and the
/// pointer — asked before painting, so the notes and clips are drawn there
/// rather than outlined. The commit lands the same value.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Placing {
    /// The selected notes, so far along and up. A copy leaves the originals
    /// where they are.
    Move { to: Going, copy: bool },
    /// The selected notes' start (`left`) or end, `d` along.
    Resize { d: MusicalTime, left: bool },
    /// A clip's new extent.
    Side {
        clip: ClipId,
        start: MusicalTime,
        end: MusicalTime,
    },
    /// The selection stretched in time about `anchor`, from `old` long to
    /// `new`.
    Stretch {
        anchor: MusicalTime,
        old: MusicalTime,
        new: MusicalTime,
    },
    /// The selection over again every `every`, up to `until`.
    Again {
        every: MusicalTime,
        until: MusicalTime,
    },
}

/// A stroke in flight — erasing, or painting velocities: where the pointer
/// was last frame, and whether the stroke's undo entry is open yet.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Stroke2 {
    last: Pos2,
    opened: bool,
}

/// Points along the segment from `a` to `b`, every few points and both ends
/// included — what a stroke passed over between two frames.
fn path(a: Pos2, b: Pos2) -> Vec<Pos2> {
    let steps = ((b - a).length() / 3.0).ceil().max(1.0) as usize;
    (0..=steps)
        .map(|i| a + (b - a) * (i as f32 / steps as f32))
        .collect()
}

/// A preview nobody is holding down, and when it stops. Kept in egui's temp
/// memory beside the grab. (A *held* preview needs no memory: it is derived
/// from the pointer every frame, so one cannot be left behind.)
///
/// `until` is on **egui's** clock (`input.time`), which a headless test that
/// steps frames steps too.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Shot {
    /// `None` is the track the roll is on.
    track: Option<TrackId>,
    pitch: u8,
    channel: u8,
    velocity: f32,
    until: f64,
    /// The rest of the chord, if what was written was one.
    with: applause_session::AuditionWith,
    /// What its notes are off their keys.
    tunes: applause_session::AuditionTunes,
}

/// Where the pointer is, in the roll's own coordinates — both axes together,
/// as a note gesture is two-dimensional all the way through.
#[derive(Clone, Copy, PartialEq, Debug)]
struct At {
    /// Snapped to the grid — where a *thing* would land.
    tick: MusicalTime,
    /// The pointer's actual position, unsnapped, for a rubber band: a band only
    /// asks what it touched, and a snapped one would jump in grid steps on one
    /// side and catch notes depending on the grid setting.
    raw: MusicalTime,
    pitch: u8,
    /// The pitch, fractionally — the rubber band's vertical `raw`.
    pf: f32,
    /// What would sound there.
    sounds: f32,
}

/// What the pointer is over in the note canvas.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Hit {
    clip: ClipId,
    note: NoteId,
    /// Within a grab zone, and which end.
    edge: Option<bool>,
}

impl<'a> Roll<'a> {
    /// Draw into whatever space is left. The panel and split placements.
    pub fn show(self, ui: &mut Ui) -> Vec<Intent> {
        let rect = ui.available_rect_before_wrap();
        if rect.width() < 40.0 || rect.height() < 24.0 {
            return Vec::new();
        }
        ui.allocate_rect(rect, Sense::hover());
        self.show_in(ui, rect)
    }

    /// Draw into a given rectangle. A track's notes on the timeline, and what
    /// [`show`] calls.
    ///
    /// [`show`]: Roll::show
    pub fn show_in(self, ui: &mut Ui, rect: Rect) -> Vec<Intent> {
        // First, so that whatever is picked out this frame is what is.
        let mut out = Vec::from_iter(self.without_hidden());
        if let Some(kit) = self.kit {
            out.extend(self.show_drums(ui, rect, kit));
            return out;
        }
        let fold = self.fold();
        let tuning = self.tuning();
        out.extend(pitch::folded(fold, || pitch::tuned(tuning, || self.show_rows(ui, rect))));
        out
    }

    /// The MIDI channels whose notes are not shown, a bit each. The one that is
    /// written on always is: a note that is put down is not to vanish.
    fn hidden(&self) -> u16 {
        self.state.hidden & !(1 << self.tools.channel)
    }

    /// `part` without the notes that are not shown.
    fn seen(&self, mut part: Part<'a>) -> Part<'a> {
        let hidden = self.hidden();
        let gone = |n: &Note| hidden & 1 << n.expression.channel != 0;
        if hidden != 0 && part.notes.iter().any(gone) {
            part.notes.to_mut().retain(|n| !gone(n));
        }
        part
    }

    /// What is selected, without the notes that are not shown, if some are: what
    /// is done to the selection is not to be done out of sight.
    fn without_hidden(&self) -> Option<Intent> {
        let hidden = self.hidden();
        if hidden == 0 {
            return None;
        }
        let kit = self.kit.into_iter().flat_map(|k| k.tracks());
        let tracks = kit.chain([self.target.track]).filter_map(|id| self.doc.track(id));
        let mut left = self.sel.clone();
        for c in tracks.flat_map(|t| &t.clips) {
            let Some(held) = self.sel.notes(c.id) else {
                continue;
            };
            for n in c.notes.iter().filter(|n| held.contains(n.id)) {
                if hidden & 1 << n.expression.channel != 0 {
                    left.toggle_note(c.id, n.id);
                }
            }
        }
        (left.note_count() != self.sel.note_count()).then(|| Intent::cursor(Edit::Selection(left)))
    }

    /// The rows this roll shows, where that is not all of them — see
    /// [`pitch::Fold`]. Every pitch with a note on it has a row whichever
    /// way it is folded, so nothing that is written is ever out of sight;
    /// and a roll with nothing to go by (no key known, no notes yet) is not
    /// folded at all, rather than being a roll with no rows.
    fn fold(&self) -> Option<pitch::Fold> {
        use crate::settings::Fold;
        if self.tools.fold == Fold::Off || self.gutter <= 0.0 {
            return None;
        }
        let (parts, ghosts) = self.parts();
        let mut kept = [false; 128];
        for (_, n) in each(&parts).chain(each(&ghosts)) {
            kept[usize::from(n.pitch.min(127))] = true;
        }
        for n in self.more.behind.iter().flat_map(|b| b.notes.iter()) {
            kept[usize::from(n.2.key.min(127))] = true;
        }
        if self.tools.fold == Fold::Key {
            let at = (parts.iter().map(|p| p.start).min()).unwrap_or(self.transient.playhead);
            let at = match parts.iter().any(|p| p.holds(self.transient.playhead)) {
                true => self.transient.playhead,
                false => at,
            };
            let key = self.ground().key(at)?;
            for p in 0..=127u8 {
                kept[usize::from(p)] |= key.has(p);
            }
        }
        pitch::Fold::of((0..=127u8).filter(|p| kept[usize::from(*p)]))
    }

    fn show_rows(mut self, ui: &mut Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let (parts, ghosts) = self.parts();
        if parts.is_empty() {
            hint(ui, rect, "no MIDI clip to edit");
            return out;
        }
        let first = parts.iter().map(|p| p.start).min().unwrap_or_default();
        let last = parts.iter().map(Part::end).max().unwrap_or_default();
        if let Some(t) = self.doc.track(self.target.track) {
            self.more.keys = names::KeyNames::of(t, self.more.named.as_deref().unwrap_or(&[]));
        }

        let gutter_w = self.gutter.clamp(0.0, rect.width() * 0.5);
        let lanes = self.lane_heights(rect.height());
        let lane_h: f32 = lanes.iter().sum();
        let bar = if gutter_w > 0.0 { SCROLL_W } else { 0.0 };
        // The scrollbar in time is a picture of the part.
        // Neither in a row of the timeline, which has both already.
        let own = gutter_w > 0.0 && !self.more.in_row;
        let foot = if own { overview::height(rect.height()) } else { 0.0 };
        let ruler_h = if own { RULER_H } else { 0.0 };
        // The strip of switches, where the roll is tall enough to spare it.
        let strip_h = match self.more.strip && gutter_w > 0.0 && rect.height() >= strip::MIN_ROLL_H
        {
            true => STRIP_H,
            false => 0.0,
        };
        let whole = rect;
        self.more.foot = rect.max.y;
        let rect = Rect::from_min_max(pos2(rect.min.x, rect.min.y + strip_h), rect.max);
        self.more.tools_at = (strip_h > 0.0)
            .then(|| Rect::from_min_max(whole.min, pos2(whole.min.x + gutter_w, rect.min.y)));
        self.more.free = ui.input(|i| i.modifiers.alt);
        self.more.again = ui.input(|i| i.modifiers.command);
        // Alt lets go of the grid as well, for as long as it is held: the
        // toolbar's switch is as it was when the key comes up.
        self.snap.suspended = self.more.free;
        // The chords go under the ruler where that still leaves a keyboard.
        let chords_h = match &self.harmony {
            Some(h) if h.showing.lane && ruler_h > 0.0 && rect.height() >= MIN_CHORDS_ROLL_H => {
                crate::chord_lane::CHORDS_H
            }
            _ => 0.0,
        };
        let canvas = Rect::from_min_max(
            pos2(rect.min.x + gutter_w, rect.min.y + ruler_h + chords_h),
            pos2(rect.max.x - bar, rect.max.y - lane_h - foot),
        );
        if canvas.width() < 8.0 || canvas.height() < 8.0 {
            return out;
        }
        spot(ui, GridOf::Notes, Spot::Canvas(canvas));
        self.size(canvas, &parts);
        self.keep_in_view(ui, canvas, &parts);
        self.more.frame = self.frame(canvas);

        // Input before paint, so this frame's scroll is this frame's picture.
        let resp = ui.interact(
            canvas,
            ui.id().with(("roll", self.key())),
            Sense::click_and_drag(),
        );
        self.navigate(ui, &resp, canvas);
        self.scroll_at_the_edge(ui, &resp, canvas);
        let bars = (bar > 0.0).then(|| {
            let pitch = Rect::from_min_max(
                pos2(canvas.max.x, canvas.min.y),
                pos2(rect.max.x, canvas.max.y),
            );
            let time = Rect::from_min_max(
                pos2(canvas.min.x, canvas.max.y),
                pos2(canvas.max.x, canvas.max.y + foot),
            );
            self.scroll_pitch(ui, pitch, canvas.height());
            if foot > 0.0 {
                self.scroll_part(ui, time, canvas.width(), &parts);
            }
            (pitch, time)
        });

        // What the gesture in flight proposes, asked once and drawn — see
        // [`Placing`].
        let placing = self.placing(ui, &resp, canvas, &parts);
        out.extend(self.draw_lines(ui, &resp, canvas, &parts));
        self.paint_canvas(ui, canvas, &parts, &ghosts, placing);
        out.extend(self.gestures(ui, &resp, canvas, &parts, &ghosts));
        out.extend(self.sounds_under(ui, canvas, &parts));
        out.extend(self.writing(ui, canvas, &parts));
        self.hush(&mut out);
        out.extend(self.shaping(ui, canvas, &parts));
        if let Some(calm) = self.calm(&resp, canvas, &parts, &ghosts) {
            crate::calm::here(ui, calm);
        }
        if ruler_h > 0.0 {
            let ruler = Rect::from_min_max(
                pos2(canvas.min.x, rect.min.y),
                pos2(canvas.max.x, rect.min.y + ruler_h),
            );
            out.extend(self.ruler(ui, ruler, &parts, &ghosts, placing));
        }

        if let Some(h) = self.harmony.as_ref().filter(|_| chords_h > 0.0) {
            let lane = Rect::from_min_max(
                pos2(canvas.min.x, canvas.min.y - chords_h),
                pos2(canvas.max.x, canvas.min.y),
            );
            let by = lane.left_center() - vec2(8.0, 0.0);
            crate::chord_lane::beside(ui.painter(), by, &h.heard, self.view, lane.width());
            out.extend(
                crate::chord_lane::ChordLane {
                    doc: self.doc,
                    heard: &h.heard,
                    view: self.view,
                    playhead: self.transient.playhead,
                    id: ui.id().with(("roll-chords", self.key())),
                }
                .show(ui, lane),
            );
        }

        // Preview priority: a note still ringing from a click yields to
        // anything the pointer is holding *now* — the canvas above, whose
        // declaration this looks for, and the keyboard below, which comes later
        // and wins because `App::sounding` takes the last one.
        if !out.iter().any(|i| matches!(i, Intent::Audition(_))) {
            out.extend(self.shot(ui));
        }

        if lane_h > 0.0 {
            let lane = Rect::from_min_max(pos2(rect.min.x, canvas.max.y + foot), rect.max);
            out.extend(self.lanes_under(ui, lane, &lanes, gutter_w, canvas, &parts, (rect, None)));
        }
        if let Some((pitch, time)) = bars {
            self.paint_scroll_pitch(ui, pitch, canvas.height());
            if foot > 0.0 {
                self.paint_part(ui, time, canvas.width(), &parts);
            }
        }
        if strip_h > 0.0 {
            let strip = Rect::from_min_max(whole.min, pos2(whole.max.x, rect.min.y));
            out.extend(self.switches(ui, strip, gutter_w + self.tools_w(), &parts));
            if self.more.in_row {
                out.extend(self.row_tools(ui, strip, gutter_w, canvas, &parts));
            }
        }
        if gutter_w > 0.0 {
            let keys = Rect::from_min_max(
                pos2(rect.min.x, canvas.min.y),
                pos2(rect.min.x + gutter_w, canvas.max.y),
            );
            out.extend(self.keys(ui, keys, canvas.height(), &parts));
            out.extend(self.zoom_buttons(ui, keys, canvas, first, last, &parts));
            out.extend(self.scale_menu(ui, keys));
            out.extend(self.sidebar(ui, keys));
        }

        let rect = whole;

        // The focus ring, last, so it sits over everything the roll drew. In
        // every placement, because focus decides what
        // `Delete` deletes.
        if self.has_focus() {
            ui.painter().rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, theme::selected()),
                egui::StrokeKind::Inside,
            );
        }
        out
    }

    /// The clips this roll edits, and the track's other MIDI clips — its
    /// ghosts — in the track's own order.
    fn parts(&self) -> (Vec<Part<'a>>, Vec<Part<'a>>) {
        let Some(t) = self.doc.track(self.target.track) else {
            return Default::default();
        };
        t.clips
            .iter()
            .map(|c| self.seen(Part::of(t.id, c)))
            .partition(|p| p.clip == self.target.clip || self.open.contains(&p.clip))
    }

    /// What this roll's widgets and gestures are known by: its track, or a
    /// kit's first, which stays the same while the focus goes from one track
    /// of the kit to another.
    fn key(&self) -> TrackId {
        let first = self.kit.and_then(|k| k.parts.first());
        first.map_or(self.target.track, |p| p.track)
    }

    /// The track a clip in this roll is on.
    fn track_of(&self, clip: ClipId) -> TrackId {
        let on = |id: &TrackId| {
            let t = self.doc.track(*id);
            t.is_some_and(|t| t.clips.iter().any(|c| c.id == clip))
        };
        let mut kit = self.kit.into_iter().flat_map(|k| k.tracks());
        kit.find(on).unwrap_or(self.target.track)
    }

    /// Whether the keyboard is on this roll — on any of its clips.
    fn has_focus(&self) -> bool {
        matches!(self.focus, Focus::Piano(t)
            if (t.track == self.target.track || self.kit.is_some())
                && (t.clip == self.target.clip || self.open.contains(&t.clip)))
    }

    /// Selected notes moved by a key are followed out of the view: an octave
    /// up can be off the top of it. Not ones moved by a hand, which is where it
    /// wants to be, nor ones that were half out of view to begin with.
    fn keep_in_view(&mut self, ui: &Ui, canvas: Rect, parts: &[Part]) {
        use std::hash::{Hash, Hasher};
        if self.gutter <= 0.0 {
            return;
        }
        let was = self.state.picked;
        let sets = parts.iter().filter_map(|p| self.sel.notes(p.clip));
        let (count, lead) = sets.fold((0, 0), |(n, lead), set| {
            (n + set.len(), lead ^ mark(set))
        });
        let seen = (self.more.revision, count, lead);
        let (h, w) = (canvas.height(), canvas.width());
        let within = |roll: &Self, span| {
            let Some((lo, hi, from, _)) = span else { return false };
            let (rows, time) = (roll.state.pitch.visible(h), roll.view.visible(w));
            rows.contains(&lo) && rows.contains(&hi) && time.start <= from && from < time.end
        };
        if seen == was.seen {
            self.state.picked.within = within(self, was.span);
            return;
        }
        let new = std::collections::hash_map::DefaultHasher::new;
        let (mut who, mut whither, mut placed) = (new(), new(), new());
        let mut span: Option<(u8, u8, MusicalTime, MusicalTime)> = None;
        // The rows they are on, which for a note that is tuned can be two.
        let (mut low, mut high, mut many) = (u8::MAX, u8::MIN, 0);
        for part in parts {
            let Some(picked) = self.sel.notes(part.clip) else { continue };
            for n in part.notes.iter().filter(|n| picked.contains(n.id)) {
                n.id.hash(&mut who);
                let (from, to) = (part.start + n.start, part.start + n.start + n.len);
                (n.pitch, from, to).hash(&mut whither);
                (n.pitch, from).hash(&mut placed);
                let [lo, hi] = Put::from(n).rows();
                (low, high, many) = (low.min(lo), high.max(hi), many + 1);
                span = Some(match span {
                    None => (n.pitch, n.pitch, from, to),
                    Some((a, b, s, e)) => (a.min(n.pitch), b.max(n.pitch), s.min(from), e.max(to)),
                });
            }
        }
        let Some((lo, hi, from, to)) = span else {
            self.state.picked = Picked { seen, channel: was.channel, ..Picked::default() };
            return;
        };
        let (who, whither, placed) = (who.finish(), whither.finish(), placed.finish());
        let by_key = !ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
        let moved = was.who == who && was.whither != whither;
        if moved && by_key && was.within && !within(self, span) {
            // The side they left by last, so that it is the one in view if
            // both cannot be.
            let down = !self.state.pitch.visible(h).contains(&lo);
            for pitch in if down { [hi, lo] } else { [lo, hi] } {
                self.state.pitch.reveal(pitch, h);
            }
            let time = self.view.visible(w);
            if from < time.start || time.end <= from {
                self.view.reveal(to, w);
                self.view.reveal(from, w);
            }
        }
        // Moved by a key, they are heard as they are where a hand takes them.
        // While the song plays it is heard already.
        let heard = was.dropped == Some(was.seen.0) || self.transient.playing;
        if was.who == who && was.placed != placed && by_key && !heard {
            self.strike_lead(ui, parts);
        }
        let within = within(self, span);
        self.state.picked = Picked {
            seen,
            who,
            whither,
            placed,
            writing: false,
            penned: was.writing || was.penned && was.who == who,
            dropped: None,
            span,
            many,
            rows: [low, high],
            within,
            channel: was.channel,
        };
    }

    /// Keep the keyboard sensible for this frame's canvas, before anything is
    /// measured from it.
    ///
    /// A placement with a gutter notes its canvas height, and when that
    /// changes — the split pane dragged, the full editor opened, the window
    /// resized — keeps the same pitches in view rather than the same key
    /// height.
    ///
    /// A roll seen for the first time is framed: its notes on screen with the
    /// Fit preferences' room around them, and scrolled to if it is off
    /// screen — scrolled only, since only an explicit open may zoom a time
    /// axis shared with the arrangement.
    fn size(&mut self, canvas: Rect, parts: &[Part]) {
        let h = canvas.height();
        if self.gutter > 0.0 {
            let was = self.state.h;
            if self.state.fitted && was > 1.0 && (h - was).abs() > 0.5 {
                self.state.pitch.resize(was, h);
            }
            self.state.h = h;
        }
        // Folded or unfolded since last frame, the rows are other rows: the
        // notes are framed again rather than left wherever that put them.
        let rows = pitch::rows() as u16;
        if self.gutter > 0.0 && self.state.rows != rows {
            self.state.fitted &= self.state.rows == 0;
            self.state.rows = rows;
        }
        // Given another sound before anything is written, it is looked at where that plays.
        let home = self.more.keys.home();
        if self.state.home != home {
            self.state.fitted &= each(parts).next().is_some();
            self.state.home = home;
        }
        if !self.state.fitted {
            self.state.fitted = true;
            self.fit_pitch_to(parts, h);
            let first = parts.iter().map(|p| p.start).min().unwrap_or_default();
            if !self.view.visible(canvas.width()).contains(&first) {
                self.view.reveal(first, canvas.width());
            }
        }
        self.state.pitch.clamp(h);
    }

    /// The clip under the target, if it is still there. `None` after an undo
    /// deletes it, which is why every path checks.
    fn clip(&self) -> Option<&Clip> {
        self.doc
            .track(self.target.track)?
            .clips
            .iter()
            .find(|c| c.id == self.target.clip)
    }

    // -- gestures ----------------------------------------------------------

    fn grab_key(&self, ui: &Ui) -> egui::Id {
        ui.id().with(("roll-grab", self.key()))
    }

    /// Where a note pressed this frame was selected by the press, so the
    /// release does not take it straight back out.
    fn fresh_key(&self, ui: &Ui) -> egui::Id {
        ui.id().with(("roll-fresh", self.key()))
    }

    /// Set by a press that opened a ghost clip, until the next press: that
    /// press was to open it, so its click or drag writes nothing there.
    fn opened_key(&self, ui: &Ui) -> egui::Id {
        ui.id().with(("roll-opened-ghost", self.key()))
    }

    /// The frame round the selected notes, when there are several: from the
    /// first of them to the end of the last, over the rows they are on.
    fn frame(&self, canvas: Rect) -> Option<Frame> {
        let on_notes = self.tools.tool == Tool::Knife || self.tools.line().is_some();
        if on_notes || self.gutter <= 0.0 || self.sel.note_count() < 2 {
            return None;
        }
        // What the pen has just put down is no selection somebody made, and the next chord
        // goes right beside or over it, where the handles would be.
        if matches!(self.tools.tool, Tool::Pencil | Tool::Repeat) && self.state.picked.penned {
            return None;
        }
        // Worked out when they or the notes last changed, and not in every frame.
        let (_, _, t0, t1) = self.state.picked.span?;
        let [lo, hi] = self.state.picked.rows;
        if self.state.picked.many < 2 || t1 <= t0 {
            return None;
        }
        let h = canvas.height();
        let x = |t: MusicalTime| canvas.min.x + self.view.x_of(t);
        let rect = Rect::from_min_max(
            pos2(x(t0), canvas.min.y + self.state.pitch.y_of(hi, h)),
            pos2(
                x(t1),
                canvas.min.y + self.state.pitch.y_of(lo, h) + self.state.pitch.key_h,
            ),
        );
        Some(Frame { t0, t1, rect })
    }

    /// The frame's handle at a canvas-local point, if one is there.
    fn handle_at(&self, canvas: Rect, x: f32, y: f32) -> Option<(Frame, Handle)> {
        let frame = self.more.frame?;
        let p = pos2(canvas.min.x + x, canvas.min.y + y);
        frame.at(p).map(|h| (frame, h))
    }

    fn just_opened(&self, ui: &Ui) -> bool {
        ui.data(|d| d.get_temp::<bool>(self.opened_key(ui)))
            .unwrap_or(false)
    }

    fn gestures(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        parts: &[Part],
        ghosts: &[Part],
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = self.grab_key(ui);
        let local = |p: egui::Pos2| (p.x - canvas.min.x, p.y - canvas.min.y);
        let h = canvas.height();
        let tool = self.tools.tool;
        let mods = ui.input(|i| i.modifiers);
        // A line on a note, or one in hand, is its tool's — see [`bend`].
        let drawing = self.more.lines.on.is_some();

        if let Some(p) = resp.hover_pos().filter(|_| !resp.dragged() && !drawing) {
            let (x, y) = local(p);
            let hit = self.at(canvas, parts, x, y);
            let handle = self.handle_at(canvas, x, y).filter(|_| hit.is_none());
            if let Some((_, handle)) = handle {
                ui.ctx().set_cursor_icon(match handle {
                    Handle::Bar => CursorIcon::Grab,
                    _ => CursorIcon::ResizeHorizontal,
                });
                resp.clone().on_hover_text_at_pointer(match handle {
                    Handle::Bar => "Drag to move the selected notes together",
                    _ => {
                        "Drag to stretch the selected notes in time: the other side stays \
                         where it is. Alt goes free of the grid, and Ctrl on the right side \
                         repeats them instead"
                    }
                });
            }
            // What the press will do. Empty canvas keeps the ordinary pointer.
            match hit.filter(|_| tool != Tool::Knife && handle.is_none()) {
                Some(Hit { edge: Some(_), .. }) => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                }
                Some(_) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
                None if handle.is_some() => {}
                None if tool != Tool::Knife && self.side_at(parts, x, tool).is_some() => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                }
                None => {
                    self.over_behind(ui, canvas, x, y);
                    // A ghost clip under the pointer lights up and says what a
                    // click does.
                    if let Some(g) = self
                        .ghost_at(canvas, parts, ghosts, x, y)
                        .and_then(|(clip, _)| ghosts.iter().find(|g| g.clip == clip))
                    {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        let r = Rect::from_min_max(
                            pos2(canvas.min.x + self.view.x_of(g.start), canvas.min.y),
                            pos2(canvas.min.x + self.view.x_of(g.end()), canvas.max.y),
                        )
                        .intersect(canvas);
                        let p = ui.painter_at(canvas);
                        p.rect_filled(r, 0.0, theme::clip_midi().gamma_multiply(0.12));
                        p.text(
                            pos2(r.min.x + 6.0, r.min.y + 4.0),
                            Align2::LEFT_TOP,
                            "click to edit this clip (Ctrl: as well)",
                            FontId::proportional(10.5),
                            theme::text_dim(),
                        );
                    }
                }
            }
            // The note under the pointer is outlined: the one a press takes.
            if let Some((part, n)) = hit
                .filter(|_| tool != Tool::Knife)
                .and_then(|h| self.note(parts, h))
            {
                let r = self.note_rect(canvas, part.start + n.start, n.len, n);
                ui.painter_at(canvas).rect_stroke(
                    r,
                    1.0,
                    Stroke::new(1.0, theme::text()),
                    egui::StrokeKind::Inside,
                );
            }
            // The knife says where it will cut.
            if tool == Tool::Knife {
                if let Some((part, n)) = hit.and_then(|h| self.note(parts, h)) {
                    self.paint_cut(ui, canvas, part, n, self.snap.nearest(self.view.tick_at(x)));
                }
            }
            // What the note under the pointer is, in numbers.
            if let Some((part, n)) = hit.and_then(|h| self.note(parts, h)) {
                resp.clone()
                    .on_hover_text_at_pointer(self.describe(part, n));
            }
        }

        // Held to ratios, the pencil shows where they are before it is down.
        if let Some(p) = resp.hover_pos().filter(|_| !resp.dragged() && self.by_ratio()) {
            let (x, y) = local(p);
            let at = self.at_pointer(x, y, h);
            let writes = matches!(tool, Tool::Pencil | Tool::Repeat);
            let part = part_at(parts, at.raw).filter(|_| writes && self.at(canvas, parts, x, y).is_none());
            if let Some(part) = part {
                let from = self.snap.floor(at.raw).max(part.start);
                self.paint_ratios(ui, canvas, (from, at.aim(), p), &[]);
            }
        }

        // Any press in the roll gives it the keyboard — on the clip pressed,
        // so a paste lands where the hand was — so `Delete` means notes and
        // `q` means quantize without anyone aiming first.
        if resp.clicked() || resp.secondary_clicked() || resp.drag_started() {
            let at = resp
                .interact_pointer_pos()
                .map(local)
                .and_then(|(x, y)| self.clip_under(canvas, parts, x, y))
                .unwrap_or(self.target.clip);
            let target = PianoTarget {
                track: self.target.track,
                clip: at,
            };
            if self.focus != Focus::Piano(target) {
                out.push(Intent::cursor(Edit::Focus(Focus::Piano(target))));
            }
        }

        if drawing {
            return out;
        }
        if tool.line().is_none() {
            out.extend(self.erase_drag(ui, resp, canvas, parts));
        }
        out.extend(self.press(ui, resp, canvas, parts, ghosts));

        if resp.drag_started_by(egui::PointerButton::Primary) {
            // `press_origin`, not `interact_pointer_pos`: egui declares a drag
            // started only once the pointer has moved past its threshold, and
            // a gesture anchored where the button went down moves by the whole
            // distance the hand moved.
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let (x, y) = local(p);
                let grab = self.grab(ui, canvas, parts, ghosts, x, y, mods, &mut out);
                ui.data_mut(|d| d.insert_temp(key, grab));
            }
        }

        if resp.drag_stopped() && crate::keys::abandoned(ui.ctx()) {
            ui.data_mut(|d| {
                d.remove_temp::<Grab>(key);
                d.remove_temp::<Run>(key.with("run"));
            });
            return out;
        }
        let grab: Grab = ui.data(|d| d.get_temp(key)).unwrap_or_default();
        let Some(grab) = (grab != Grab::None).then_some(grab) else {
            // A press that has not become a drag (yet) still sounds the note
            // under it, from the moment the button goes down. Not on an edge,
            // which is a resize about to start, nor with the knife.
            if let Some(p) = resp
                .interact_pointer_pos()
                .filter(|_| resp.is_pointer_button_down_on() && tool != Tool::Knife)
            {
                let (x, y) = local(p);
                if let Some((_, n)) = self
                    .at(canvas, parts, x, y)
                    .filter(|hit| hit.edge.is_none())
                    .and_then(|hit| self.note(parts, hit))
                {
                    out.extend(self.holding_note(n));
                }
            }
            out.extend(self.clicks(ui, resp, canvas, parts, ghosts));
            return out;
        };

        let Some(p) = resp.interact_pointer_pos() else {
            ui.data_mut(|d| d.remove_temp::<Grab>(key));
            return out;
        };
        let (x, y) = local(p);
        let at = self.at_pointer(x, y, h);
        if let Grab::Harder { hit, from } = grab {
            out.extend(self.strike_harder(ui, resp, canvas, parts, (hit, from)));
            if resp.drag_stopped() {
                ui.data_mut(|d| d.remove_temp::<Grab>(key));
            }
            return out;
        }
        if let Grab::Repeat { from, len, .. } = grab {
            let k = (at.raw.0 - from.0).div_euclid(len.0.max(1));
            let mut run: Run = ui.data(|d| d.get_temp(key.with("run"))).unwrap_or_default();
            extend_run(&mut run, k, at.aim());
            ui.data_mut(|d| d.insert_temp(key.with("run"), run));
        }
        if resp.dragged() {
            hold::say(ui, canvas, grab.holds());
            self.preview(ui, canvas, grab, at, parts);
            self.show_ratios(ui, canvas, grab, at, parts, p);
        }
        // What is being held sounds where it has got to, so a pitch drag needs
        // no counting of rows. Not a resize, which is not about pitch, nor a
        // rubber band, which is not about a note.
        match grab {
            Grab::Move { pitch, velocity, own, .. } => {
                let to = match self.place(grab, at, false, parts) {
                    Some(Placing::Move { to, .. }) => to,
                    _ => Going::default(),
                };
                match to.is_nowhere() {
                    // Not gone anywhere yet: the note under the hand, as it
                    // has been since the press.
                    true if velocity > 0.0 => {
                        let own = own.unwrap_or(pitch.into());
                        out.extend(Self::off_keys(&[own]));
                        out.push(self.holding(own.key, velocity));
                    }
                    true => {}
                    false => out.extend(self.holding_lead(parts, to)),
                }
            }
            // What the pencil is writing sounds as what it will be: with
            // chords on, the chord.
            Grab::Draw { from, aim, .. } => out.extend(self.holding_written(from, aim)),
            Grab::Place { .. } | Grab::Repeat { .. } => {
                out.extend(self.holding_written(at.tick, at.aim()))
            }
            _ => {}
        }
        // Shift makes a move a copy, and says so while the drag is on.
        let copy = mods.shift;
        if copy && matches!(grab, Grab::Move { .. }) && resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Copy);
        }
        if resp.drag_stopped() {
            ui.data_mut(|d| d.remove_temp::<Grab>(key));
            let mut done = self.commit(ui, grab, at, parts, copy);
            if !done.is_empty() {
                self.state.picked.dropped = Some(self.more.revision);
            }
            for intent in &mut done {
                if let Intent::Command(cmds) = intent {
                    *cmds = ops::notes::with_room(self.doc, std::mem::take(cmds));
                }
            }
            out.extend(done);
            ui.data_mut(|d| d.remove_temp::<Run>(key.with("run")));
        }
        out
    }

    /// Where the pointer is, at a canvas-local point.
    fn at_pointer(&self, x: f32, y: f32, h: f32) -> At {
        At {
            tick: self.snap.nearest(self.view.tick_at(x)),
            raw: self.view.tick_at(x),
            // Clamped rather than optional: a drag that runs off the top of
            // the canvas, or into the void past the last key, should pin at
            // the end of the keyboard, not stop responding.
            pitch: self.state.pitch.at_clamped(y.clamp(0.0, h - 0.5), h),
            pf: self.state.pitch.pitch_f(y, h),
            sounds: self.state.pitch.sounding_at(y, h),
        }
    }

    /// What a drag starting at a canvas-local point takes hold of.
    ///
    /// A note first, whatever the tool but the knife; then the knife; then a
    /// clip's side; then — nothing, on a ghost, whose press already opened
    /// it. What is left is empty canvas: inside a clip the pencil and the
    /// repeat tool write there, as they do after it; everywhere else (or with
    /// Ctrl) a drag is a rubber band.
    #[allow(clippy::too_many_arguments)]
    fn grab(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        parts: &[Part],
        ghosts: &[Part],
        x: f32,
        y: f32,
        mods: egui::Modifiers,
        out: &mut Vec<Intent>,
    ) -> Grab {
        let h = canvas.height();
        let tool = self.tools.tool;
        let tick = self.view.tick_at(x);
        let under = self.state.pitch.at(y, h);
        let pf = self.state.pitch.pitch_f(y, h);
        let sounds = self.state.pitch.sounding_at(y, h);
        let band = mods.command;
        let hit = self.at(canvas, parts, x, y).filter(|_| tool != Tool::Knife);
        if let (None, Some((frame, handle))) = (hit, self.handle_at(canvas, x, y)) {
            return match handle {
                // The bar moves them, as dragging any one of them would: from
                // the first of them, which is what lands on the grid.
                Handle::Bar => Grab::Move {
                    tick,
                    pitch: self.state.pitch.at_clamped(y.clamp(0.0, h - 0.5), h),
                    // Nothing sounds until they move: the pointer is over no
                    // note of theirs.
                    velocity: 0.0,
                    start: frame.t0,
                    own: None,
                    sounds,
                },
                side => Grab::Stretch {
                    tick,
                    left: side == Handle::Left,
                    t0: frame.t0,
                    t1: frame.t1,
                },
            };
        }
        if let Some(hit) = hit {
            // Grabbing an unselected note selects it first, so a drag always
            // moves what is under the pointer. (The press has usually done
            // this already.)
            if !self.held(hit) {
                let mut sel = self.sel.clone();
                sel.select_note(hit.clip, hit.note);
                out.push(Intent::cursor(Edit::Selection(sel)));
            }
            if mods.command && hit.edge.is_none() {
                let from = pos2(canvas.min.x + x, canvas.min.y + y);
                return Grab::Harder { hit, from };
            }
            let found = self.note(parts, hit);
            let start = found.map_or(tick, |(p, n)| p.start + n.start);
            let n = found.map(|(_, n)| n);
            return match hit.edge {
                Some(left) => Grab::Resize {
                    tick,
                    left,
                    len: n.map_or(SHORTEST, |n| n.len),
                    edge: match left {
                        true => start,
                        false => start + n.map_or(SHORTEST, |n| n.len),
                    },
                },
                None => Grab::Move {
                    tick,
                    pitch: under.unwrap_or(60),
                    velocity: n.map_or(DEFAULT_VELOCITY, |n| n.velocity),
                    start,
                    own: n.map(Put::from),
                    sounds,
                },
            };
        }
        if band {
            return Grab::Band {
                tick,
                pitch: pf,
                xor: mods.shift,
            };
        }
        if tool == Tool::Knife {
            return Grab::Knife {
                tick: self.snap.nearest(tick),
                pitch: pf,
            };
        }
        if let Some((clip, left)) = self.side_at(parts, x, tool) {
            return Grab::Side { clip, left };
        }
        if self.ghost_at(canvas, parts, ghosts, x, y).is_some() || self.just_opened(ui) {
            return Grab::None;
        }
        let writes = matches!(tool, Tool::Pencil | Tool::Repeat);
        match (self.room_at(parts, tick), under) {
            (Some(part), Some(pitch)) if writes => {
                let from = self.snap.floor(tick).max(part.start);
                let aim = Aim { key: pitch, sounds };
                match (tool, self.tools.pencil) {
                    (Tool::Pencil, None) => Grab::Draw {
                        clip: part.clip,
                        from,
                        aim,
                    },
                    (Tool::Pencil, Some(len)) => Grab::Place {
                        clip: part.clip,
                        len: self.length_in(ui, len),
                        lo: part.start,
                        hi: part.end,
                    },
                    _ => {
                        let run: Run = vec![(0, aim)];
                        ui.data_mut(|d| d.insert_temp(self.grab_key(ui).with("run"), run));
                        Grab::Repeat {
                            clip: part.clip,
                            from,
                            len: self.length_in(ui, self.tools.repeat),
                            lo: part.start,
                            hi: part.end,
                        }
                    }
                }
            }
            _ => Grab::Band {
                tick,
                pitch: pf,
                xor: false,
            },
        }
    }

    /// A tool's note length in ticks: never shorter than the shortest note.
    fn length_in(&self, ui: &Ui, len: NoteLen) -> MusicalTime {
        MusicalTime(
            len.resolve(draw_len(self.snap), last_len(ui))
                .0
                .max(SHORTEST.0),
        )
    }

    /// The moment the button goes down: a note is selected there and then —
    /// not when the button comes up, nor once the hand has moved — so what is
    /// about to be dragged is already lit. Shift or Ctrl adds it to the
    /// selection. A ghost clip pressed is opened.
    fn press(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        parts: &[Part],
        ghosts: &[Part],
    ) -> Vec<Intent> {
        let (pressed, pos, mods) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.interact_pos(),
                i.modifiers,
            )
        });
        let Some(p) = pos.filter(|_| pressed && resp.hovered()) else {
            return Vec::new();
        };
        let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
        ui.data_mut(|d| d.remove_temp::<Option<NoteId>>(self.fresh_key(ui)));
        ui.data_mut(|d| d.remove_temp::<bool>(self.opened_key(ui)));
        if self.tools.tool == Tool::Knife {
            return Vec::new();
        }
        let add = mods.command || mods.shift;
        let hit = self.at(canvas, parts, x, y);
        // A handle of the selection's frame: the selection is what it is for.
        if hit.is_none() && self.handle_at(canvas, x, y).is_some() {
            return Vec::new();
        }
        if let Some(hit) = hit {
            if self.held(hit) {
                return Vec::new();
            }
            let mut sel = self.sel.clone();
            match add {
                true => sel.add_note(hit.clip, hit.note),
                false => sel.select_note(hit.clip, hit.note),
            }
            ui.data_mut(|d| d.insert_temp(self.fresh_key(ui), Some(hit.note)));
            return vec![Intent::cursor(Edit::Selection(sel))];
        }
        if self.side_at(parts, x, self.tools.tool).is_some() {
            return Vec::new();
        }
        match self.ghost_at(canvas, parts, ghosts, x, y) {
            Some((clip, note)) => {
                ui.data_mut(|d| d.insert_temp(self.opened_key(ui), true));
                self.open_ghost(clip, note, add)
            }
            None => Vec::new(),
        }
    }

    /// Open a ghost clip: in place of this track's other clips, or beside
    /// them with `add` (Shift or Ctrl). Other tracks' clips stay selected, so
    /// their rolls stay open. A ghost note pressed is selected in it.
    fn open_ghost(&self, clip: ClipId, note: Option<NoteId>, add: bool) -> Vec<Intent> {
        let track = self.target.track;
        let mut sel = self.sel.clone();
        for c in self.open.iter().chain([&self.target.clip]) {
            match add {
                true => sel.add_clip(track, *c),
                false if sel.clips().contains(*c) => sel.toggle_clip(track, *c),
                false => {}
            }
            if !add {
                sel.clear_notes_in(*c);
            }
        }
        sel.add_clip(track, clip);
        match note {
            Some(n) if add => sel.add_note(clip, n),
            Some(n) => sel.select_note(clip, n),
            None => {}
        }
        vec![
            Intent::cursor(Edit::Selection(sel)),
            Intent::cursor(Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        ]
    }

    /// A right-button drag erases every note it passes over, as a right click
    /// erases one: one undo entry for the stroke, the first frame a command
    /// and the rest amending it. The pointer's path since the last frame is
    /// walked, so a quick stroke does not skip a note between two frames.
    fn erase_drag(&self, ui: &Ui, resp: &Response, canvas: Rect, parts: &[Part]) -> Vec<Intent> {
        let key = ui.id().with(("roll-erase", self.key()));
        if resp.drag_stopped_by(egui::PointerButton::Secondary) {
            ui.data_mut(|d| d.remove::<Stroke2>(key));
            return Vec::new();
        }
        if !resp.dragged_by(egui::PointerButton::Secondary) {
            return Vec::new();
        }
        let Some(now) = resp.interact_pointer_pos() else {
            return Vec::new();
        };
        let was: Stroke2 = ui.data(|d| d.get_temp(key)).unwrap_or(Stroke2 {
            last: ui.input(|i| i.pointer.press_origin()).unwrap_or(now),
            opened: false,
        });
        let mut gone: Vec<Hit> = Vec::new();
        for p in path(was.last, now) {
            let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
            if let Some(hit) = self.at(canvas, parts, x, y) {
                if !gone
                    .iter()
                    .any(|g| g.note == hit.note && g.clip == hit.clip)
                {
                    gone.push(hit);
                }
            }
        }
        ui.data_mut(|d| {
            d.insert_temp(
                key,
                Stroke2 {
                    last: now,
                    opened: was.opened || !gone.is_empty(),
                },
            )
        });
        if gone.is_empty() {
            return Vec::new();
        }
        let cmds = gone.into_iter().map(|h| self.remove(h)).collect();
        vec![match was.opened {
            true => Intent::Amend(cmds),
            false => Intent::Command(cmds),
        }]
    }

    fn remove(&self, hit: Hit) -> Command {
        NoteCommand::Remove {
            track: self.track_of(hit.clip),
            clip: hit.clip,
            note: hit.note,
        }
        .into()
    }

    /// Presses rather than drags: select, deselect, draw, cut, delete.
    fn clicks(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        parts: &[Part],
        ghosts: &[Part],
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let Some(p) = resp.interact_pointer_pos() else {
            return out;
        };
        let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
        let hit = self.at(canvas, parts, x, y);
        let tick = self.view.tick_at(x);
        let tool = self.tools.tool;
        let mods = ui.input(|i| i.modifiers);
        // A click on a handle of the frame is a drag that did not happen.
        if hit.is_none() && self.handle_at(canvas, x, y).is_some() {
            return out;
        }

        // Right-click erases: a note, whatever the tool, but for the two that
        // draw on notes and erase that.
        if resp.secondary_clicked() {
            if let Some(h) = hit.filter(|_| tool.line().is_none()) {
                out.push(Intent::Command(vec![self.remove(h)]));
            }
            return out;
        }

        if tool == Tool::Knife {
            if let Some((part, n)) = hit
                .filter(|_| resp.clicked())
                .and_then(|h| self.note(parts, h))
            {
                out.extend(self.cut(&[(part.clip, n.clone())], self.snap.nearest(tick)));
            }
            return out;
        }

        // Twice on a note writes on it; on nothing it draws one, below.
        if tool == Tool::Cursor && resp.twice() {
            if let Some((part, n)) = hit.and_then(|h| self.note(parts, h)) {
                self.begin_writing(ui, part, n);
                return out;
            }
        }

        if let Some(h) = hit.filter(|_| resp.clicked()) {
            if let Some((_, n)) = self.note(parts, h) {
                // A click is a press too short to hear, so it leaves a one-shot
                // behind at the note's own velocity.
                self.strike_note(ui, n);
                // Clicking a note picks its length up for the next one drawn.
                remember_len(ui, n.len);
            }
            // The press selected it if it was not; if it already was, the
            // click narrows the selection to it — or, with Ctrl, takes it out.
            let fresh = ui
                .data_mut(|d| d.remove_temp::<Option<NoteId>>(self.fresh_key(ui)))
                .flatten();
            if fresh != Some(h.note) && !mods.shift {
                let mut sel = self.sel.clone();
                match mods.command {
                    true => sel.toggle_note(h.clip, h.note),
                    false => sel.select_note(h.clip, h.note),
                }
                out.push(Intent::cursor(Edit::Selection(sel)));
            }
            return out;
        }
        if hit.is_some()
            || self.ghost_at(canvas, parts, ghosts, x, y).is_some()
            || self.just_opened(ui)
        {
            return out;
        }

        if resp.clicked() && mods.command {
            if let Some(go) = self.to_behind(canvas, x, y) {
                out.push(go);
                return out;
            }
        }

        let draws = match tool {
            Tool::Pencil | Tool::Repeat => resp.clicked() && !mods.command,
            Tool::Cursor => resp.twice(),
            Tool::Knife | Tool::Bend | Tool::Modulation => false,
        };
        let pitch = self.state.pitch.at(y, canvas.height());
        // A side is there to be dragged: a click of the pen on it writes, or the first
        // note of a clip and the one after its last would be hard to hit.
        let writes = matches!(tool, Tool::Pencil | Tool::Repeat);
        let inside = self.room_at(parts, tick);
        let inside = inside.filter(|_| writes || self.side_at(parts, x, tool).is_none());
        if let (true, Some(part), Some(pitch)) = (draws, inside, pitch) {
            let len = match tool {
                Tool::Pencil => self.tools.pencil.unwrap_or(NoteLen::Last),
                Tool::Repeat => self.tools.repeat,
                _ => NoteLen::Last,
            };
            let at = self.snap.floor(tick).max(part.start);
            let len = self.length_in(ui, len);
            let aim = Aim {
                key: pitch,
                sounds: self.state.pitch.sounding_at(y, canvas.height()),
            };
            // A completed click has no "still held" level, so the note gets a
            // short one-shot preview instead: all of it, if it is a chord.
            self.strike_written(ui, at, aim);
            out.extend(self.add(&[(part.clip, at - part.start, len, aim)], false));
            return out;
        }

        // Clicking nothing clears this roll's notes and leaves other
        // surfaces' selections alone.
        if resp.clicked() && !mods.command {
            let mut sel = self.sel.clone();
            for p in parts {
                sel.clear_notes_in(p.clip);
            }
            if &sel != self.sel {
                out.push(Intent::cursor(Edit::Selection(sel)));
            }
        }
        out
    }

    /// New notes — `(clip, clip-local start, length, where)` each — as one
    /// command, selected: alone, or beside what was with `keep`.
    fn add(&mut self, notes: &[(ClipId, MusicalTime, MusicalTime, Aim)], keep: bool) -> Vec<Intent> {
        self.state.picked.writing = true;
        let mut sel = self.sel.clone();
        if !keep {
            sel.clear_notes();
        }
        let mut cmds = Vec::new();
        let channel = self.tools.channel;
        let tuning = self.tuning();
        // Already put down by this very call: two of its notes on one pitch
        // at one moment (a chord's octave doubling) are one note.
        let mut put: Vec<(ClipId, MusicalTime, Put)> = Vec::new();
        // Those of one call are all in one clip.
        if let Some(&(clip, start, ..)) = notes.iter().max_by_key(|n| n.1) {
            let end = notes.iter().map(|n| n.1 + n.2).max().unwrap_or(start);
            cmds.extend(self.lengthen(clip, start, end));
        }
        for &(clip, start, len, aim) in notes {
            let from = self.clip_start(clip);
            let there = (self.doc.track(self.target.track))
                .and_then(|t| t.clips.iter().find(|c| c.id == clip))
                .map_or(&[][..], |c| &c.notes);
            for mut new in self.written(from + start, aim) {
                let same = |p: &Put| (p.sounds() - new.sounds()).abs() < 0.005;
                if put.iter().any(|(c, s, p)| (*c, *s) == (clip, start) && same(p)) {
                    continue;
                }
                // A note of this pitch already sounding there is the note:
                // it is taken hold of, made as long as what is written if
                // that is longer, and not written over with a second one
                // that would cut it off when it ended.
                let here = (there.iter()).filter(|n| {
                    n.expression.channel == channel && n.start <= start && start < n.start + n.len
                });
                if let Some(n) = here.clone().find(|n| same(&Put::from(*n))) {
                    put.push((clip, start, new));
                    sel.add_note(clip, n.id);
                    let reach = start + len - n.start;
                    if reach > n.len {
                        cmds.push(
                            NoteCommand::Resize {
                                track: self.target.track,
                                clip,
                                note: n.id,
                                len: reach,
                            }
                            .into(),
                        );
                    }
                    continue;
                }
                // Another pitch that is on the same key would be cut off by it,
                // so this one is on the next, and further off that.
                let beside = put.iter().filter(|(c, s, _)| (*c, *s) == (clip, start));
                let mut taken: Vec<u8> = beside.map(|(_, _, p)| p.key).collect();
                taken.extend(here.map(|n| n.pitch));
                if taken.contains(&new.key) {
                    let pitch = applause_model::tuning::sounds(tuning, new.key)
                        .map(|p| p + f64::from(new.tune) / 100.0);
                    let free = pitch.and_then(|p| ops::tuned::spot(tuning, p, None, &taken));
                    let Some(free) = free else {
                        continue;
                    };
                    new = free.into();
                }
                put.push((clip, start, new));
                let note = self.ids.note();
                sel.add_note(clip, note);
                cmds.push(
                    NoteCommand::Add {
                        track: self.target.track,
                        clip,
                        note,
                        pitch: new.key,
                        start,
                        len,
                        velocity: DEFAULT_VELOCITY,
                    }
                    .into(),
                );
                let own = Expression {
                    channel,
                    tune: new.tune,
                    ..Default::default()
                };
                cmds.extend(own.commands(self.target.track, clip, note));
            }
        }
        match cmds.is_empty() {
            // Nothing new to write: the notes there are picked out.
            true => vec![Intent::cursor(Edit::Selection(sel))],
            false => vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(sel))],
        }
    }

    /// Cut notes at the song position `at`: each one it falls strictly inside
    /// becomes two, the second selected with the first.
    fn cut(&mut self, notes: &[(ClipId, Note)], at: MusicalTime) -> Vec<Intent> {
        let mut groups: Vec<ops::notes::Group> = Vec::new();
        for (clip, n) in notes {
            match groups.iter_mut().find(|g| g.clip == *clip) {
                Some(g) => g.notes.push(n.clone()),
                None => groups.push(ops::notes::Group {
                    track: self.target.track,
                    clip: *clip,
                    start: ops::clips::find(self.doc, *clip).map_or(at, |c| c.start),
                    notes: vec![n.clone()],
                }),
            }
        }
        let (cmds, fresh) = ops::notes::split_at(&groups, |g| at - g.start, self.ids);
        if cmds.is_empty() {
            return Vec::new();
        }
        let mut sel = self.sel.clone();
        for (clip, n) in notes {
            sel.add_note(*clip, n.id);
        }
        for (clip, id) in fresh {
            sel.add_note(clip, id);
        }
        vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(sel))]
    }

    /// What the move, resize or side drag in flight would do, from the
    /// pointer this frame. `None` for every other gesture.
    fn placing(&self, ui: &Ui, resp: &Response, canvas: Rect, parts: &[Part]) -> Option<Placing> {
        let grab: Grab = ui.data(|d| d.get_temp(self.grab_key(ui)))?;
        let p = resp.interact_pointer_pos()?;
        let at = self.at_pointer(p.x - canvas.min.x, p.y - canvas.min.y, canvas.height());
        self.place(grab, at, ui.input(|i| i.modifiers.shift), parts)
    }

    /// The same, from a grab and a pointer: one function for the painter and
    /// the commit, so what lands is what was drawn.
    fn place(&self, grab: Grab, at: At, copy: bool, parts: &[Part]) -> Option<Placing> {
        match grab {
            Grab::Move {
                tick,
                pitch,
                start,
                own,
                sounds,
                ..
            } => {
                // All of them as far as the first can go.
                let dt = ops::notes::travel(
                    &ops::notes::of(self.doc, self.sel),
                    self.dragged_by(at, tick, start),
                );
                let by = own.filter(|_| self.by_ratio());
                let by = by.and_then(|own| self.to_ratio((own, sounds), &at, start + dt));
                let dp = match by {
                    Some(_) => 0,
                    None => at.pitch as i32 - pitch as i32,
                };
                let to = Going { dt, dp, by };
                Some(Placing::Move { to, copy })
            }
            Grab::Resize {
                tick, left, edge, ..
            } => Some(Placing::Resize {
                d: self.dragged_by(at, tick, edge),
                left,
            }),
            Grab::Stretch { tick, left, t0, t1 } => {
                // The side goes as a dragged note's edge does: by steps, or
                // onto the grid, or with Alt wherever the pointer is.
                let edge = if left { t0 } else { t1 };
                let to = edge + self.dragged_by(at, tick, edge);
                if self.more.again && !left {
                    // Every whole step of the grid, so that a last note short of
                    // the line does not put the copies ahead of it.
                    return Some(Placing::Again {
                        every: self.snap.ceil(t1 - t0),
                        until: to,
                    });
                }
                let least = SHORTEST.0;
                let new = match left {
                    true => (t1 - to).0.max(least),
                    false => (to - t0).0.max(least),
                };
                Some(Placing::Stretch {
                    anchor: if left { t1 } else { t0 },
                    old: t1 - t0,
                    new: MusicalTime(new),
                })
            }
            Grab::Side { clip, left } => {
                let p = parts.iter().find(|p| p.clip == clip)?;
                let least = self.snap.shortest();
                let (start, end) = match left {
                    true => (
                        MusicalTime(at.tick.0.min((p.end() - least).0).max(0)),
                        p.end(),
                    ),
                    false => (p.start, MusicalTime(at.tick.0.max((p.start + least).0))),
                };
                Some(Placing::Side { clip, start, end })
            }
            _ => None,
        }
    }

    /// How far a drag has carried the thing grabbed at `tick`, which was at
    /// `was` in the song.
    ///
    /// By grid steps, it goes as many whole steps as the pointer has, and
    /// keeps whatever it was off the grid by. Onto the grid, `was` itself
    /// lands on a line — and stays where it is until the pointer has gone
    /// half a step, so a press that does not move changes nothing.
    fn dragged_by(&self, at: At, tick: MusicalTime, was: MusicalTime) -> MusicalTime {
        let steps = MusicalTime(at.tick.0 - self.snap.nearest(tick).0);
        match self.tools.snap_to {
            crate::settings::SnapTo::Lines if self.snap.active() && steps.0 != 0 => {
                MusicalTime(self.snap.nearest(MusicalTime(was.0 + at.raw.0 - tick.0)).0 - was.0)
            }
            _ => steps,
        }
    }

    /// The ghost of a gesture that is not drawn as the thing itself: a band,
    /// a note being written, the knife's line. Nothing here touches the
    /// document.
    fn preview(&self, ui: &Ui, canvas: Rect, grab: Grab, at: At, parts: &[Part]) {
        let p = ui.painter_at(canvas);
        let stroke = Stroke::new(1.5, theme::selected());
        let ghost = |r: Rect| {
            p.rect_filled(r, 1.0, theme::roll_note().gamma_multiply(0.6));
            p.rect_stroke(r, 1.0, stroke, egui::StrokeKind::Inside);
        };
        match grab {
            Grab::Draw { from, aim, .. } => {
                for pitch in self.written(from, aim) {
                    ghost(self.note_rect(canvas, from, self.drawn(from, at.tick), pitch));
                }
            }
            Grab::Place { len, lo, hi, .. } => {
                let (start, len) = self.placed(at.raw, len, lo, hi);
                for pitch in self.written(start, at.aim()) {
                    ghost(self.note_rect(canvas, start, len, pitch));
                }
            }
            Grab::Repeat {
                from, len, lo, hi, ..
            } => {
                let run: Run = ui
                    .data(|d| d.get_temp(self.grab_key(ui).with("run")))
                    .unwrap_or_default();
                for (start, len, aim) in self.run_notes(&run, from, len, lo, hi) {
                    for pitch in self.written(start, aim) {
                        ghost(self.note_rect(canvas, start, len, pitch));
                    }
                }
            }
            Grab::Knife { tick, pitch } => {
                let x = canvas.min.x + self.view.x_of(tick);
                let h = canvas.height();
                let (a, b) = (
                    canvas.min.y + self.state.pitch.y_of_f(pitch, h),
                    canvas.min.y + self.state.pitch.y_of_f(at.pf, h),
                );
                p.line_segment(
                    [pos2(x, a), pos2(x, b)],
                    Stroke::new(1.5, theme::playhead()),
                );
                for (part, n) in self.knifed(parts, tick, pitch, at.pf) {
                    let r = self.note_rect(canvas, part.start + n.start, n.len, n);
                    p.rect_stroke(
                        r,
                        1.0,
                        Stroke::new(1.5, theme::playhead()),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            Grab::Band { tick, pitch, .. } => {
                let r = self.band_rect(canvas, tick, pitch, at.raw, at.pf);
                p.rect_filled(r.intersect(canvas), 0.0, theme::loop_region());
                p.rect_stroke(
                    r.intersect(canvas),
                    0.0,
                    Stroke::new(1.0, theme::selected()),
                    egui::StrokeKind::Inside,
                );
            }
            // Drawn as themselves by the painter — see [`Placing`].
            Grab::Move { .. } | Grab::Resize { .. } | Grab::Side { .. } => {}
            Grab::None | Grab::Velocity { .. } | Grab::Harder { .. } | Grab::Stretch { .. } => {}
        }
    }

    /// The notes of this roll that a pull with Ctrl repeats, and where `until`
    /// in the song is in each one's clip.
    fn repeating<'p>(
        &self,
        mut groups: Vec<ops::notes::Group>,
        until: MusicalTime,
        parts: &'p [Part<'a>],
    ) -> (Vec<ops::notes::Group>, impl Fn(&ops::notes::Group) -> MusicalTime + 'p) {
        let start = move |clip: ClipId| parts.iter().find(|p| p.clip == clip).map(|p| p.start);
        groups.retain(|g| start(g.clip).is_some());
        (groups, move |g| until - start(g.clip).unwrap_or_default())
    }

    /// The copies a pull with Ctrl is about to make, as they will be.
    fn paint_again(
        &self,
        p: &egui::Painter,
        canvas: Rect,
        (every, until): (MusicalTime, MusicalTime),
        parts: &[Part],
    ) {
        let x = canvas.min.x + self.view.x_of(until);
        p.vline(x, canvas.y_range(), Stroke::new(1.0, theme::selected()));
        if every < SHORTEST {
            return;
        }
        let vis = self.view.visible(canvas.width());
        let (groups, end) = self.repeating(ops::notes::of(self.doc, self.sel), until, parts);
        for g in &groups {
            let offset = until - end(g);
            for n in &g.notes {
                let at = offset + n.start;
                // Straight to the first copy that can be on screen.
                let first = ((vis.start - at - n.len).0.div_euclid(every.0)).max(1);
                for k in first..=ops::notes::MOST_REPEATS {
                    let at = at + every * k;
                    if at >= until.min(vis.end) {
                        break;
                    }
                    let r = self.note_rect(canvas, at, n.len.min(until - at), n);
                    p.rect_filled(r, 1.0, theme::note_selected().gamma_multiply(0.55));
                    if r.width() >= 4.0 {
                        let line = Stroke::new(1.0, theme::selected());
                        p.rect_stroke(r, 1.0, line, egui::StrokeKind::Inside);
                    }
                }
            }
        }
    }

    /// Where the pencil at a fixed length puts its note with the pointer at
    /// `raw`: on the grid under it, starting inside `lo..hi`. (It may hang
    /// past the clip's end, as a note drawn or resized may.)
    fn placed(
        &self,
        raw: MusicalTime,
        len: MusicalTime,
        lo: MusicalTime,
        hi: MusicalTime,
    ) -> (MusicalTime, MusicalTime) {
        let start = self
            .snap
            .floor(raw)
            .min(MusicalTime((hi - SHORTEST).0.max(lo.0)))
            .max(lo);
        (start, len)
    }

    /// The repeat tool's notes so far, in song time: one per step of the run
    /// that starts inside the clip.
    fn run_notes(
        &self,
        run: &Run,
        from: MusicalTime,
        len: MusicalTime,
        lo: MusicalTime,
        hi: MusicalTime,
    ) -> Vec<(MusicalTime, MusicalTime, Aim)> {
        let mut out: Vec<_> = run
            .iter()
            .map(|&(i, aim)| (MusicalTime(from.0 + i * len.0), aim))
            .filter(|(at, _)| *at >= lo && *at < hi)
            .map(|(at, aim)| (at, len, aim))
            .collect();
        out.sort_by_key(|n| n.0);
        out
    }

    /// The notes a knife line at `tick`, from pitch `a` to `b`, cuts.
    fn knifed<'p>(
        &self,
        parts: &'p [Part<'a>],
        tick: MusicalTime,
        from: f32,
        to: f32,
    ) -> Vec<(&'p Part<'a>, &'p Note)> {
        let (lo, hi) = (from.min(to), from.max(to));
        each(parts)
            .filter(|(p, n)| {
                let row = n.pitch as f32 + Put::from(*n).off();
                let at = p.start + n.start;
                row < hi.max(lo + 0.01) && row + 1.0 > lo && at < tick && tick < at + n.len
            })
            .collect()
    }

    /// The one batch a finished gesture emits.
    fn commit(&mut self, ui: &Ui, grab: Grab, at: At, parts: &[Part], copy: bool) -> Vec<Intent> {
        let groups = ops::notes::of(self.doc, self.sel);
        let start_of = |clip: ClipId| parts.iter().find(|p| p.clip == clip).map(|p| p.start);
        match (grab, self.place(grab, at, copy, parts)) {
            (Grab::Move { .. }, Some(Placing::Move { to, copy })) => {
                if to.is_nowhere() {
                    return Vec::new();
                }
                let Going { dt, dp, by } = to;
                let was = groups.clone();
                // Held to the key, each note has somewhere of its own to
                // go; the batch is still one move by `dp`, of notes set where
                // that puts them there.
                let groups = match by {
                    Some(by) => self.exactly(groups, by, dt),
                    None => self.aimed(groups, dp, dt),
                };
                if !copy {
                    let mut cmds = ops::notes::move_by(&groups, dp, dt);
                    for (was, now) in was.iter().zip(&groups) {
                        let both = was.notes.iter().zip(&now.notes);
                        cmds.extend(both.flat_map(|(a, b)| ops::tuned::tuned(was, a, b.expression.tune)));
                    }
                    return vec![Intent::Command(cmds)];
                }
                // The copy lands where the notes would have gone, the clip
                // grows to hold it, and the copy is what is held after.
                let (mut cmds, fresh) = ops::notes::copy_by(&groups, dp, dt, self.ids);
                for g in &groups {
                    let end = MusicalTime((g.last() + dt).0.max(0));
                    cmds.extend(ops::notes::grow(self.doc, g.track, g.clip, end));
                }
                let mut sel = self.sel.clone();
                sel.clear_notes();
                for (clip, id) in fresh {
                    sel.add_note(clip, id);
                }
                vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(sel))]
            }
            (Grab::Stretch { .. }, Some(Placing::Stretch { anchor, old, new })) => {
                // The frame is round this roll's notes. Those selected in
                // another roll are not in it, and stay as they are.
                let mut groups = groups;
                groups.retain(|g| start_of(g.clip).is_some());
                let local = |g: &ops::notes::Group| anchor - start_of(g.clip).unwrap_or_default();
                let mut cmds = ops::notes::stretch_about(&groups, local, (old, new), SHORTEST);
                if cmds.is_empty() {
                    return Vec::new();
                }
                // Pulled out past the end of its clip, the clip grows to hold it.
                for g in &groups {
                    let about = local(g);
                    let end = (g.notes.iter())
                        .map(|n| {
                            let s = about.0
                                + ((n.start - about).0 as i128 * new.0 as i128 / old.0 as i128)
                                    as i64;
                            s + (n.len.0 as i128 * new.0 as i128 / old.0 as i128) as i64
                        })
                        .max();
                    if let Some(end) = end {
                        cmds.extend(ops::notes::grow(
                            self.doc,
                            g.track,
                            g.clip,
                            MusicalTime(end),
                        ));
                    }
                }
                vec![Intent::Command(cmds)]
            }
            (Grab::Stretch { .. }, Some(Placing::Again { every, until })) => {
                let (groups, end) = self.repeating(groups, until, parts);
                let (mut cmds, fresh) = ops::notes::repeats(&groups, every, &end, self.ids);
                if cmds.is_empty() {
                    return Vec::new();
                }
                let mut sel = self.sel.clone();
                for (clip, id) in fresh {
                    sel.add_note(clip, id);
                }
                for g in &groups {
                    cmds.extend(ops::notes::grow(self.doc, g.track, g.clip, end(g)));
                }
                vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(sel))]
            }
            (Grab::Resize { len, .. }, Some(Placing::Resize { d, left })) => {
                if d.0 == 0 {
                    return Vec::new();
                }
                let dlen = MusicalTime(if left { -d.0 } else { d.0 });
                let least = self.snap.shortest();
                remember_len(ui, (len + dlen).max(least.min(len)));
                vec![Intent::Command(ops::notes::resize_by(
                    &groups, dlen, least, left,
                ))]
            }
            (Grab::Side { .. }, Some(Placing::Side { clip, start, end })) => {
                let Some(c) = self
                    .doc
                    .track(self.target.track)
                    .and_then(|t| t.clips.iter().find(|c| c.id == clip))
                else {
                    return Vec::new();
                };
                let cmds = match start == c.start {
                    true if end != c.start + c.len => {
                        vec![ClipCommand::Resize {
                            track: self.target.track,
                            clip,
                            len: end - start,
                        }
                        .into()]
                    }
                    true => Vec::new(),
                    false => ops::clips::slide_start(self.target.track, c, start),
                };
                match cmds.is_empty() {
                    true => Vec::new(),
                    false => vec![Intent::Command(cmds)],
                }
            }
            (Grab::Draw { clip, from, aim }, _) => {
                let Some(start) = start_of(clip) else {
                    return Vec::new();
                };
                let len = self.drawn(from, at.tick);
                remember_len(ui, len);
                self.add(&[(clip, from - start, len, aim)], false)
            }
            (Grab::Place { clip, len, lo, hi }, _) => {
                let Some(start) = start_of(clip) else {
                    return Vec::new();
                };
                let (at_, len) = self.placed(at.raw, len, lo, hi);
                self.add(&[(clip, at_ - start, len, at.aim())], false)
            }
            (
                Grab::Repeat {
                    clip,
                    from,
                    len,
                    lo,
                    hi,
                },
                _,
            ) => {
                let Some(start) = start_of(clip) else {
                    return Vec::new();
                };
                let run: Run = ui
                    .data(|d| d.get_temp(self.grab_key(ui).with("run")))
                    .unwrap_or_default();
                let notes: Vec<_> = self
                    .run_notes(&run, from, len, lo, hi)
                    .into_iter()
                    .map(|(at, len, aim)| (clip, at - start, len, aim))
                    .collect();
                self.add(&notes, false)
            }
            (Grab::Knife { tick, pitch }, _) => {
                let notes: Vec<(ClipId, Note)> = self
                    .knifed(parts, tick, pitch, at.pf)
                    .into_iter()
                    .map(|(p, n)| (p.clip, n.clone()))
                    .collect();
                self.cut(&notes, tick)
            }
            (Grab::Band { tick, pitch, xor }, _) => {
                let (t0, t1) = (tick.min(at.raw), tick.max(at.raw));
                let (p0, p1) = (pitch.min(at.pf), pitch.max(at.pf));
                let mut sel = self.sel.clone();
                if !xor {
                    for p in parts {
                        sel.clear_notes_in(p.clip);
                    }
                }
                for (p, n) in each(parts) {
                    let at = p.start + n.start;
                    let touches = at.0 < t1.0 && at.0 + n.len.0 > t0.0;
                    // Row `p` is `(p, p + 1]` in fractional pitch: the band
                    // catches a note it overlaps at all, however little.
                    let row = n.pitch as f32 + Put::from(n).off();
                    if touches && row < p1 && row + 1.0 > p0 {
                        match xor {
                            true => sel.toggle_note(p.clip, n.id),
                            false => sel.add_note(p.clip, n.id),
                        }
                    }
                }
                vec![Intent::cursor(Edit::Selection(sel))]
            }
            _ => Vec::new(),
        }
    }

    // -- in key ------------------------------------------------------------

    /// Where the notes that belong are known from: the scale that was set, or
    /// the song as it was read.
    fn ground(&self) -> ops::tonal::Ground<'_> {
        ops::tonal::Ground {
            scale: self.scale,
            heard: self.more.heard.as_deref(),
        }
    }

    /// Whether these notes are drums, whichever roll shows them: they are in no key, and
    /// three of them are not a chord.
    fn on_drums(&self) -> bool {
        let track = self.doc.track(self.target.track);
        track.is_some_and(|t| applause_edit::drums::known_map(t).is_some())
    }

    /// What notes are held to now: the switch, unless Alt lets go of it.
    fn hold(&self) -> ops::tonal::Hold {
        match self.more.free {
            true => ops::tonal::Hold::Off,
            false if self.on_drums() => ops::tonal::Hold::Off,
            // Keys and chords are of twelve notes: another scale has its own.
            false if self.tools.hold.is_of_twelve() && !self.is_twelve() => ops::tonal::Hold::Off,
            false => self.tools.hold,
        }
    }

    /// Where a clip of this roll's track starts in the song.
    fn clip_start(&self, clip: ClipId) -> MusicalTime {
        let t = self.doc.track(self.target.track);
        let c = t.and_then(|t| t.clips.iter().find(|c| c.id == clip));
        c.map_or(MusicalTime::ZERO, |c| c.start)
    }

    /// Where a note at `pitch` lands, moved by `dp` to song time `at`. A
    /// move along the row leaves it on the pitch it has, in key or out.
    fn lands(&self, at: MusicalTime, pitch: u8, dp: i32) -> u8 {
        let to = (pitch as i32 + dp).clamp(0, pitch::HIGHEST as i32) as u8;
        match dp {
            0 => to,
            _ => self.ground().held(at, self.hold(), to, dp.signum()),
        }
    }

    /// The groups with each note's pitch set so that moving it by `dp` and
    /// `dt` puts it where [`lands`](Self::lands) says: how a move held to the
    /// key stays the one batch a chromatic move is.
    fn aimed(
        &self,
        mut groups: Vec<ops::notes::Group>,
        dp: i32,
        dt: MusicalTime,
    ) -> Vec<ops::notes::Group> {
        if dp == 0 || self.hold() == ops::tonal::Hold::Off {
            return groups;
        }
        for g in &mut groups {
            let from = self.clip_start(g.clip);
            for n in &mut g.notes {
                let at = from + MusicalTime((n.start.0 + dt.0).max(0));
                let to = self.lands(at, n.pitch, dp) as i32;
                n.pitch = (to - dp).clamp(0, pitch::HIGHEST as i32) as u8;
            }
        }
        groups
    }

    /// Which line of its chord each note is, for colouring by voice: worked
    /// out when the notes change and kept until they do again.
    fn voices(&self, ui: &Ui, parts: &[Part]) -> std::sync::Arc<Voices> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // The session's revision moves with every edit, so the notes need
        // not be read to know they are the same ones.
        self.more.revision.hash(&mut h);
        for part in parts {
            (part.clip, part.notes.len()).hash(&mut h);
        }
        let stamp = h.finish();
        let id = crate::pane::id(("roll-voices", self.key()));
        let kept: Option<(u64, std::sync::Arc<Voices>)> = ui.data(|d| d.get_temp(id));
        if let Some((_, v)) = kept.filter(|(was, _)| *was == stamp) {
            return v;
        }
        let mut voices = Voices::new();
        for part in parts {
            for (note, voice) in ops::chords::voices(&part.notes) {
                voices.insert((part.clip, note), voice);
            }
        }
        let voices = std::sync::Arc::new(voices);
        ui.data_mut(|d| d.insert_temp(id, (stamp, voices.clone())));
        voices
    }

    // -- previews ----------------------------------------------------------

    /// With **Hear** off, what the hand does to the notes is not heard. The
    /// keyboard beside them and the ruler still are: they are there to listen.
    fn hush(&self, out: &mut Vec<Intent>) {
        if !self.tools.hear {
            out.retain(|i| {
                !matches!(i, Intent::Audition(_) | Intent::AuditionWith(_) | Intent::AuditionOwn(..))
            });
        }
    }

    /// A note this roll is holding down, as the frame's declaration. It sounds
    /// on the track this roll is editing, whatever is armed: the instrument you
    /// hear is the one you are writing for.
    fn holding(&self, pitch: u8, velocity: f32) -> Intent {
        Intent::Audition(applause_session::Audition {
            track: self.target.track,
            pitch,
            velocity,
            channel: self.tools.channel,
        })
    }

    /// The same for a note that is there, on its own channel.
    fn holding_note(&self, n: &Note) -> Vec<Intent> {
        let note = Intent::Audition(applause_session::Audition {
            track: self.target.track,
            pitch: n.pitch,
            velocity: n.velocity,
            channel: n.expression.channel,
        });
        Self::off_keys(&[n.into()]).into_iter().chain([note]).collect()
    }

    /// [`holding`](Self::holding) for what a hand at `aim` at song time `at` is
    /// writing: every note it will put down.
    fn holding_written(&self, at: MusicalTime, aim: Aim) -> Vec<Intent> {
        let all = self.written(at, aim);
        let Some((first, rest)) = all.split_first() else {
            return Vec::new();
        };
        let with = (!rest.is_empty())
            .then(|| Intent::AuditionWith(rest.iter().map(|p| p.key).collect()));
        let first = self.holding(first.key, DEFAULT_VELOCITY);
        with.into_iter().chain(Self::off_keys(&all)).chain([first]).collect()
    }

    /// Start a preview that nothing is holding down: a note that was clicked.
    fn strike_note(&self, ui: &Ui, n: &Note) {
        let key = (n.expression.channel, n.pitch);
        self.strike_on(ui, self.target.track, key, n.velocity);
        self.strike_with(ui, &[n.into()]);
    }

    /// The same for what the pencil is writing at `at` from `aim`: the note, or
    /// with chords on, the whole chord it puts down.
    fn strike_written(&self, ui: &Ui, at: MusicalTime, aim: Aim) {
        let all = self.written(at, aim);
        let Some(first) = all.first() else {
            return;
        };
        let key = (self.tools.channel, first.key);
        self.strike_on(ui, self.target.track, key, DEFAULT_VELOCITY);
        self.strike_with(ui, &all);
    }

    /// The preview that was just started is of all these, the first of which it
    /// has.
    fn strike_with(&self, ui: &Ui, all: &[Put]) {
        let key = self.shot_key(ui);
        let rest: Vec<u8> = all.iter().skip(1).map(|p| p.key).collect();
        ui.data_mut(|d| {
            let shot = d.get_temp_mut_or_default::<Shot>(key);
            shot.with = applause_session::AuditionWith::of(&rest);
            shot.tunes =
                applause_session::AuditionTunes::new(all.iter().map(|p| (p.key, p.tune / 100.0)));
        });
    }

    fn strike_on(&self, ui: &Ui, track: TrackId, (channel, pitch): (u8, u8), velocity: f32) {
        if !self.tools.hear {
            return;
        }
        let until = ui.input(|i| i.time) + ONE_SHOT;
        ui.data_mut(|d| {
            d.insert_temp(
                self.shot_key(ui),
                Shot {
                    track: Some(track),
                    pitch,
                    channel,
                    velocity,
                    until,
                    with: Default::default(),
                    tunes: Default::default(),
                },
            )
        });
    }

    /// The one-shot preview, while it lasts. It also asks for the frame that
    /// will end it, or an idle app would keep the note sounding until the
    /// mouse next moved.
    fn shot(&self, ui: &Ui) -> Vec<Intent> {
        let key = self.shot_key(ui);
        let Some(shot) = ui.data(|d| d.get_temp::<Shot>(key)) else {
            return Vec::new();
        };
        let left = shot.until - ui.input(|i| i.time);
        if left <= 0.0 {
            ui.data_mut(|d| d.remove_temp::<Shot>(key));
            return Vec::new();
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(left));
        let note = Intent::Audition(applause_session::Audition {
            track: shot.track.unwrap_or(self.target.track),
            pitch: shot.pitch,
            velocity: shot.velocity,
            channel: shot.channel,
        });
        let own = (shot.tunes != Default::default()).then(|| {
            Intent::AuditionOwn(applause_session::AuditionOwn {
                tunes: shot.tunes,
                ..Default::default()
            })
        });
        let with = match shot.with.pitches() {
            [] => None,
            rest => Some(Intent::AuditionWith(rest.to_vec())),
        };
        with.into_iter().chain(own).chain([note]).collect()
    }

    fn shot_key(&self, ui: &Ui) -> egui::Id {
        ui.id().with(("roll-shot", self.key()))
    }

    /// Whether a note is selected.
    fn held(&self, hit: Hit) -> bool {
        self.sel
            .notes(hit.clip)
            .is_some_and(|n| n.contains(hit.note))
    }

    /// The note a hit is on, with its clip.
    fn note<'p>(&self, parts: &'p [Part<'a>], hit: Hit) -> Option<(&'p Part<'a>, &'p Note)> {
        let p = parts.iter().find(|p| p.clip == hit.clip)?;
        Some((p, p.notes.iter().find(|n| n.id == hit.note)?))
    }

    /// What is under a canvas-local point. Later notes win, matching the paint
    /// order, as in the arrangement; and a note under the point wins over one
    /// that is only near it.
    fn at(&self, canvas: Rect, parts: &[Part], x: f32, y: f32) -> Option<Hit> {
        let h = canvas.height();
        let pitch = self.state.pitch.at(y, h)?;
        let (mut best, mut near) = (None, None);
        for (p, n) in each(parts).filter(|(_, n)| self.is_at(n, pitch, y, h)) {
            let x0 = self.view.x_of(p.start + n.start);
            let x1 = self.view.x_of(p.start + n.start + n.len);
            let (from, to) = held(x0, x1);
            if x < from || x > to {
                continue;
            }
            let zone = EDGE_W.min((x1 - x0) / 3.0);
            let edge = if x1 - x0 < HELD_W {
                None
            } else if x >= x1 - zone {
                Some(false)
            } else if x <= x0 + zone {
                Some(true)
            } else {
                None
            };
            let hit = Some(Hit {
                clip: p.clip,
                note: n.id,
                edge,
            });
            match (x0..=x1).contains(&x) {
                true => best = hit,
                false => near = hit,
            }
        }
        best.or(near)
    }

    /// Around a pointer that is on no note, where it would still be on none and
    /// no nearer to a side of a clip: along its row as far as the next note, and
    /// up and down as many rows as are empty over that stretch.
    fn calm(&self, resp: &Response, canvas: Rect, parts: &[Part], ghosts: &[Part]) -> Option<Rect> {
        // A bend goes through rows that are empty of notes.
        if self.tools.line().is_some() {
            return None;
        }
        let p = resp.hover_pos()?;
        let h = canvas.height();
        let pitch = self.state.pitch.at(p.y - canvas.min.y, h)?;
        let x_of = |at| canvas.min.x + self.view.x_of(at);
        let notes = || {
            each(parts).chain(each(ghosts)).flat_map(|(part, n)| {
                let from = part.start + n.start;
                let (from, to) = held(x_of(from), x_of(from + n.len));
                // One between two rows is on both.
                let [low, high] = Put::from(n).rows();
                let both = (high != low).then_some((high, from, to));
                [(low, from, to)].into_iter().chain(both)
            })
        };
        let inside = |(at, from, to): &(u8, f32, f32)| *at == pitch && *from <= p.x && p.x <= *to;
        if notes().any(|n| inside(&n)) {
            return None;
        }
        let sides = parts.iter().chain(ghosts).flat_map(|part| {
            let (from, to) = (x_of(part.start), x_of(part.end()));
            [
                from - SIDE_W,
                from,
                from + SIDE_W,
                to - SIDE_W,
                to,
                to + SIDE_W,
            ]
        });
        let row = notes().filter(|n| n.0 == pitch).flat_map(|n| [n.1, n.2]);
        let calm = crate::calm::between(canvas, p.x, sides.chain(row))?;
        let (mut below, mut above) = (None, None);
        for (at, _, _) in notes().filter(|n| n.1 <= calm.max.x && n.2 >= calm.min.x) {
            match at < pitch {
                true => below = below.max(Some(at)),
                false => above = Some(above.map_or(at, |a: u8| a.min(at))),
            }
        }
        let y_of = |at| canvas.min.y + self.state.pitch.y_of(at, h);
        let top = above.map_or(canvas.min.y, |a| y_of(a) + self.state.pitch.key_h);
        let bottom = below.map_or(canvas.max.y, y_of);
        Some(calm.intersect(Rect::from_x_y_ranges(canvas.x_range(), top..=bottom)))
    }

    /// Where a note at `t` would be written: in the clip there, or in the last
    /// one before it, which [`add`](Self::add) then makes longer, as far as the
    /// track's next clip.
    fn room_at(&self, parts: &[Part], t: MusicalTime) -> Option<Room> {
        if let Some(p) = part_at(parts, t) {
            return Some(Room { clip: p.clip, start: p.start, end: p.end() });
        }
        let p = parts.iter().filter(|p| p.end() <= t).max_by_key(|p| p.end())?;
        let end = self.free_until(p.track, p.end());
        (t < end).then_some(Room { clip: p.clip, start: p.start, end })
    }

    /// Where the first of a track's clips at or after `t` begins.
    fn free_until(&self, track: TrackId, t: MusicalTime) -> MusicalTime {
        let clips = self.doc.track(track).into_iter().flat_map(|t| t.clips.iter());
        let after = clips.filter(|c| c.start + c.len > t).map(|c| c.start.max(t));
        after.min().unwrap_or(MusicalTime(i64::MAX / 4))
    }

    /// What makes a clip hold a note `start..end` into it, if that begins after
    /// the clip ends: as far as the next clip, at most.
    fn lengthen(&self, clip: ClipId, start: MusicalTime, end: MusicalTime) -> Option<Command> {
        let track = self.target.track;
        let c = self.doc.track(track)?.clips.iter().find(|c| c.id == clip)?;
        let free = self.free_until(track, c.start + c.len) - c.start;
        match ops::notes::grow(self.doc, track, clip, end).filter(|_| start >= c.len)? {
            Command::Clip(ClipCommand::Resize { len, .. }) => {
                Some(ClipCommand::Resize { track, clip, len: len.min(free) }.into())
            }
            _ => None,
        }
    }

    /// The side of an edited clip within grabbing distance of `x`: the clip,
    /// and whether it is its start.
    fn side_at(&self, parts: &[Part], x: f32, tool: Tool) -> Option<(ClipId, bool)> {
        // Right after the end is where the next note goes, and right after the start the
        // first, so the pen has the start from outside and the end from inside. On the
        // timeline the clip itself is right above, with both its sides, and the pen has all
        // of the row.
        let writes = matches!(tool, Tool::Pencil | Tool::Repeat);
        if writes && self.more.in_row {
            return None;
        }
        let (of_start, of_end) = match writes {
            true => ((0.0, SIDE_OUT_W), (PEN_SIDE_W, 0.0)),
            false => ((SIDE_W, SIDE_W), (SIDE_W, SIDE_W)),
        };
        // Right beside one clip may be right inside the next.
        let near = |out: f32, (within, outside): (f32, f32)| {
            (-within..=0.0).contains(&out)
                || (0.0..=outside).contains(&out)
                    && (out <= within || part_at(parts, self.view.tick_at(x)).is_none())
        };
        parts.iter().rev().find_map(|p| {
            if near(x - self.view.x_of(p.end()), of_end) {
                Some((p.clip, false))
            } else if near(self.view.x_of(p.start) - x, of_start) {
                Some((p.clip, true))
            } else {
                None
            }
        })
    }

    /// The ghost clip at a canvas-local point where no edited clip is, and
    /// the ghost note under it, if any.
    fn ghost_at(
        &self,
        canvas: Rect,
        parts: &[Part],
        ghosts: &[Part],
        x: f32,
        y: f32,
    ) -> Option<(ClipId, Option<NoteId>)> {
        let t = self.view.tick_at(x);
        if part_at(parts, t).is_some() {
            return None;
        }
        let g = part_at(ghosts, t)?;
        let pitch = self.state.pitch.at(y, canvas.height());
        let note = g
            .notes
            .iter()
            .rev()
            .find(|n| {
                pitch.is_some_and(|key| self.is_at(n, key, y, canvas.height()))
                    && g.start + n.start <= t && t <= g.start + n.start + n.len
            })
            .map(|n| n.id);
        Some((g.clip, note))
    }

    /// The edited clip a canvas-local point is on: its note's, or the one
    /// whose extent holds it.
    fn clip_under(&self, canvas: Rect, parts: &[Part], x: f32, y: f32) -> Option<ClipId> {
        self.at(canvas, parts, x, y)
            .map(|h| h.clip)
            .or_else(|| part_at(parts, self.view.tick_at(x)).map(|p| p.clip))
    }

    /// The knife's line through one note, where a click would cut it.
    fn paint_cut(&self, ui: &Ui, canvas: Rect, part: &Part, n: &Note, at: MusicalTime) {
        let from = part.start + n.start;
        if !(from < at && at < from + n.len) {
            return;
        }
        let r = self.note_rect(canvas, from, n.len, n);
        let x = canvas.min.x + self.view.x_of(at);
        ui.painter_at(canvas).line_segment(
            [pos2(x, r.min.y - 3.0), pos2(x, r.max.y + 3.0)],
            Stroke::new(1.5, theme::playhead()),
        );
    }

    // -- the sidebar ---------------------------------------------------------

    /// The tools, in the gutter under the scale menu: a button each, and under
    /// them the chosen tool's options. Keys 1 to 6 choose them too.
    fn sidebar(&mut self, ui: &mut Ui, column: Rect) -> Vec<Intent> {
        let free = column.width() - KEYS_W - 8.0;
        // On the strip where there is one, and else under the gutter's
        // buttons; their options are under those either way.
        let (top, below, room) = match self.more.tools_at {
            Some(strip) => (
                strip.center().y - TOOL_H * 0.5,
                column.min.y + TOOLS_Y,
                strip.width() - 8.0,
            ),
            None => (
                column.min.y + TOOLS_Y,
                column.min.y + TOOLS_Y + TOOL_H + 6.0,
                free,
            ),
        };
        // As wide as there is room for, side by side.
        const GAP: f32 = 2.0;
        let tool_w = ((room + GAP) / Tool::ALL.len() as f32 - GAP).min(TOOL_W);
        if tool_w < 14.0 || column.max.y < top + TOOL_H {
            return Vec::new();
        }
        let x0 = column.min.x + 4.0;
        if self.more.under {
            let opts = Rect::from_min_max(pos2(x0, below), pos2(x0 + free, column.max.y - 4.0));
            if opts.height() < 16.0 {
                return Vec::new();
            }
            let mut ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(opts)
                    .id_salt(("roll-tool-options", self.key())),
            );
            ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
            ui.set_clip_rect(opts.intersect(ui.clip_rect()));
            return self.writes(&mut ui, free);
        }
        for (i, tool) in Tool::ALL.into_iter().enumerate() {
            let at = pos2(x0 + i as f32 * (tool_w + GAP), top);
            self.tool_button(ui, Rect::from_min_size(at, vec2(tool_w, TOOL_H)), tool);
        }

        let opts = Rect::from_min_max(pos2(x0, below), pos2(x0 + free, column.max.y - 4.0));
        if opts.height() < 16.0 {
            return Vec::new();
        }
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(opts)
                .id_salt(("roll-tool-options", self.key())),
        );
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.set_clip_rect(opts.intersect(ui.clip_rect()));
        let track = self.target.track;
        // With a strip over the roll, what a tool writes and how the stalks
        // go together are on it, and the gutter keeps the tools' few words.
        if self.more.tools_at.is_some() {
            let dim = |t: &str| egui::RichText::new(t).color(theme::text_dim());
            ui.label(dim(match self.tools.tool {
                Tool::Pencil => {
                    "Click or drag to write a note; drag one to move it, or with Ctrl up or \
                     down for its velocity"
                },
                Tool::Cursor => {
                    "Drag to select; double-click to add a note, or a note to write on it"
                }
                Tool::Repeat => "Drag to paint notes, one after another",
                Tool::Knife => "Click a note to cut it; drag down across notes to cut them all",
                Tool::Bend => line_said(applause_model::note::Expr::Pitch, self.tools.stroke),
                Tool::Modulation => {
                    line_said(self.tools.line().unwrap_or(applause_model::note::Expr::Modulation), self.tools.stroke)
                }
            }));
            return self.writes(&mut ui, free);
        }
        match self.tools.tool {
            Tool::Pencil => {
                let mut fixed = self.tools.pencil.is_some();
                ui.radio_value(&mut fixed, false, "Drag sets length")
                    .on_hover_text("Drag from a click to draw the note as long as the drag");
                ui.radio_value(&mut fixed, true, "Fixed length")
                    .on_hover_text("Every note this long; dragging moves the note you put down");
                self.tools.pencil = match (fixed, self.tools.pencil) {
                    (false, _) => None,
                    (true, None) => Some(NoteLen::Last),
                    (true, len) => len,
                };
                if let Some(len) = &mut self.tools.pencil {
                    len_menu(
                        &mut ui,
                        crate::pane::id(("roll-pencil-len", track)),
                        len,
                        free,
                    );
                }
            }
            Tool::Cursor => {
                ui.label("Drag to select; double-click to add a note, or a note to write on it");
            }
            Tool::Repeat => {
                ui.label("Drag to paint notes this long:");
                len_menu(
                    &mut ui,
                    crate::pane::id(("roll-repeat-len", track)),
                    &mut self.tools.repeat,
                    free,
                );
            }
            Tool::Knife => {
                ui.label("Click a note to cut it; drag down across notes to cut them all");
            }
            Tool::Bend | Tool::Modulation => {
                self.strokes(&mut ui, true);
                let which = self.tools.line().unwrap_or(applause_model::note::Expr::Pitch);
                ui.label(line_said(which, self.tools.stroke));
            }
        }

        // The velocity lane's rule for a selection, whichever tool is out.
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Selected velocities").color(theme::text_dim()))
            .on_hover_text("With notes selected, only their stalks in the velocity lane change");
        for mode in VelocityEdit::ALL {
            ui.radio_value(&mut self.tools.velocity, mode, mode.name())
                .on_hover_text(mode.hint());
        }
        self.writes(&mut ui, free)
    }

    /// One tool's button.
    fn tool_button(&mut self, ui: &Ui, r: Rect, tool: Tool) {
        let place = Tool::ALL.iter().position(|t| *t == tool).unwrap_or(0);
        let resp = ui
            .interact(r, tool_id(self.key(), tool), Sense::click())
            .on_hover_text(format!("{}  ({})", tool.name(), place + 1))
            .on_hover_cursor(CursorIcon::PointingHand);
        crate::a11y::button(&resp, format!("{} tool", tool.name()));
        let on = self.tools.tool == tool;
        let p = ui.painter_at(r);
        p.rect_filled(
            r,
            3.0,
            match (on, resp.hovered()) {
                (true, _) => theme::selected().gamma_multiply(0.85),
                (false, true) => theme::row_focus(),
                (false, false) => theme::row(),
            },
        );
        let ink = if on { theme::void() } else { theme::text_dim() };
        tool_icon(&p, r.shrink2(vec2(r.width() * 0.15, 4.0)), tool, ink);
        if resp.clicked() {
            self.tools.tool = tool;
        }
    }

    /// On the timeline: the tools at the left of the strip, and over the keys what
    /// puts all the notes in sight.
    fn row_tools(
        &mut self,
        ui: &Ui,
        strip: Rect,
        gutter_w: f32,
        canvas: Rect,
        parts: &[Part],
    ) -> Option<Intent> {
        let drums = self.kit.is_some();
        let (x0, y) = (strip.min.x + gutter_w + 6.0, strip.center().y);
        for (i, tool) in self.row_has().iter().enumerate() {
            let middle = pos2(x0 + (i as f32 + 0.5) * ROW_TOOL_W, y);
            let r = Rect::from_center_size(middle, vec2(ROW_TOOL_W - 2.0, TOOL_H));
            match drums {
                true => self.hit_tool(ui, r, *tool),
                false => self.tool_button(ui, r, *tool),
            }
        }
        let fit = Rect::from_center_size(
            pos2(strip.min.x + gutter_w * 0.5, y),
            vec2(gutter_w - 6.0, 14.0),
        );
        let tip = "Put all the notes in sight\nRight-click: how much is shown";
        let fit = chip_at(ui, fit, zoom_id(self.key(), "fit"), "Fit", tip);
        let mut asked = None;
        fit.context_menu(|ui| asked = self.fit_rows(ui));
        if fit.clicked() {
            match drums {
                true => (self.state.drums.row, self.state.drums.y) = (0.0, 0.0),
                false => self.fit_pitch_to(parts, canvas.height()),
            }
        }
        asked
    }

    /// The tools on a strip in a row of the timeline.
    fn row_has(&self) -> &'static [Tool] {
        if self.kit.is_some() { &Tool::HITS } else { &Tool::ALL }
    }

    /// How much of the strip they have.
    fn tools_w(&self) -> f32 {
        match self.more.in_row {
            true => 6.0 + self.row_has().len() as f32 * ROW_TOOL_W,
            false => 0.0,
        }
    }

    // -- the lane under the notes -------------------------------------------

    /// The lane under the notes: velocity, or one of the track's automation
    /// lanes, with a menu in the gutter to choose.
    fn under(
        &mut self,
        ui: &mut Ui,
        full: Rect,
        gutter_w: f32,
        canvas: Rect,
        parts: &[Part],
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let target = match self.lane.shows {
            LaneShows::Velocity | LaneShows::Release => None,
            LaneShows::Automation(t) => Some(t),
        };
        let lane = target.and_then(|target| {
            self.doc
                .track(self.target.track)?
                .lanes
                .iter()
                .find(|l| l.target == target)
        });
        match (target, lane) {
            (None, _) => {
                out.extend(self.stalks(ui, full, gutter_w, parts));
                if let Some(stalks) = ui.ctx().read_response(self.stalks_id(ui)) {
                    out.extend(self.velocities_menu(&stalks));
                }
            }
            (Some(_), Some(lane)) => {
                let p = ui.painter_at(full);
                p.rect_filled(full, 0.0, theme::roll_black());
                p.line_segment(
                    [full.left_top(), full.right_top()],
                    Stroke::new(1.0, theme::grid_bar()),
                );
                // The notes' own x range, so a point and the note above it
                // line up.
                let band = Rect::from_min_max(
                    pos2(canvas.min.x, full.min.y + 1.0),
                    pos2(canvas.max.x, full.max.y),
                );
                let vis = self.view.visible(canvas.width());
                // In a scope of the track's own, beside other stacked rolls.
                let lane = lane.clone();
                let (doc, sel, snap, track) = (self.doc, self.sel, self.snap, self.target.track);
                let view = self.view.clone();
                let playhead = self.transient.playhead;
                let state = &mut *self.lanes;
                let asked = ui
                    .push_id(("roll-lane", self.target.track), |ui| {
                        crate::auto::Lane {
                            doc,
                            sel,
                            snap,
                            view: &view,
                            track,
                            lane: &lane,
                            recording: None,
                            playhead,
                            state,
                        }
                        .show(ui, band, &vis)
                    })
                    .inner;
                out.extend(asked.into_iter().map(|i| self.keep_clips(i)));
                // Its points are the arrangement's to delete, copy and nudge,
                // so pressing in it hands the keyboard there.
                let pressed = ui.input(|i| {
                    i.pointer.any_pressed()
                        && i.pointer.interact_pos().is_some_and(|p| band.contains(p))
                });
                if pressed && self.focus != Focus::Arrange {
                    out.push(Intent::cursor(Edit::Focus(Focus::Arrange)));
                }
            }
            (Some(t), None) => {
                let p = ui.painter_at(full);
                p.rect_filled(full, 0.0, theme::roll_black());
                p.text(
                    pos2(canvas.min.x + 8.0, full.center().y),
                    Align2::LEFT_CENTER,
                    format!(
                        "this track has no {} lane — add one from the menu on the left",
                        self.lane_name(t, None)
                    ),
                    FontId::proportional(11.0),
                    theme::text_dim(),
                );
            }
        }
        if gutter_w > 60.0 {
            out.extend(self.lane_menu(ui, full, gutter_w));
        }
        out
    }

    /// A selection the automation lane made, with the clips this roll is
    /// showing put back. The lane is the arrangement's, where clicking a point
    /// or the background starts a fresh selection — which here would take
    /// the roll's clips away and close it under the pointer.
    fn keep_clips(&self, intent: Intent) -> Intent {
        let Intent::Cursor(edits) = intent else {
            return intent;
        };
        let edits = edits
            .into_iter()
            .map(|e| match e {
                Edit::Selection(mut sel) => {
                    for t in &self.doc.tracks {
                        for c in t.clips.iter().filter(|c| self.sel.clips().contains(c.id)) {
                            sel.add_clip(t.id, c.id);
                        }
                    }
                    // The lane's track stays the one "the selected track"
                    // means.
                    sel.add_track(self.target.track);
                    Edit::Selection(sel)
                }
                e => e,
            })
            .collect();
        Intent::Cursor(edits)
    }

    /// The lane's name, for its menu.
    fn lane_name(&self, target: AutomationTarget, lane: Option<LaneId>) -> String {
        if let Some(name) = crate::auto::messages::lane(target) {
            return name;
        }
        let param = lane
            .and_then(|l| self.param_names?.get(&l))
            .map(String::as_str);
        crate::auto::label(target, param)
    }

    /// The lane's top edge, dragged to make it taller or shorter. Declared
    /// after everything under it, so it wins the few points it overlaps.
    fn lane_grip(&mut self, ui: &Ui, lane: Rect, roll: Rect) {
        let grip = Rect::from_center_size(
            pos2(lane.center().x, lane.min.y),
            vec2(lane.width(), LANE_GRIP),
        );
        let resp = ui
            .interact(
                grip,
                ui.id().with(("roll-lane-grip", self.key(), self.more.nth_lane)),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeVertical);
        crate::a11y::slider(&resp, "Lane height", self.lane.h as f64);
        if resp.dragged() {
            let most = (roll.height() * MAX_LANE_SHARE).max(MIN_LANE_H);
            self.lane.h = (lane.height() - resp.drag_delta().y).clamp(MIN_LANE_H, most);
        }
        if resp.hovered() || resp.dragged() {
            ui.painter().line_segment(
                [lane.left_top(), lane.right_top()],
                Stroke::new(2.0, theme::selected()),
            );
        }
    }

    // -- the lanes of stalks -------------------------------------------------

    fn stalks_id(&self, ui: &Ui) -> egui::Id {
        let release = self.lane.shows == LaneShows::Release;
        ui.id().with((if release { "roll-rel" } else { "roll-vel" }, self.key()))
    }

    /// A stalk per note, for its velocity or for how fast its key comes up, and
    /// a drag that sets one.
    ///
    /// The drag is the [fader's](crate::mixer) shape rather than the canvas's:
    /// velocity is a value with a live picture, not a position with a ghost, so
    /// it edits every frame and opens the undo entry only once.
    fn stalks(&mut self, ui: &Ui, full: Rect, gutter_w: f32, parts: &[Part]) -> Vec<Intent> {
        let mut out = Vec::new();
        let release = self.lane.shows == LaneShows::Release;
        let level_of = |n: &Note| match release {
            true => n.expression.release.clamp(0.0, 1.0),
            false => n.velocity.clamp(0.0, 1.0),
        };
        let ink = match release {
            true => theme::lane_curve(),
            false => theme::velocity(),
        };
        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, theme::roll_black());
        p.line_segment(
            [full.left_top(), full.right_top()],
            Stroke::new(1.0, theme::grid_bar()),
        );

        // The lane's own share of the gutter column, so the strip reads as one
        // band across the window rather than stopping short of the keyboard.
        let rect = Rect::from_min_max(pos2(full.min.x + gutter_w, full.min.y), full.max);
        if gutter_w > 24.0 && gutter_w <= 60.0 {
            let label = p.text(
                pos2(rect.min.x - 6.0, full.center().y),
                Align2::RIGHT_CENTER,
                if release { "rel" } else { "vel" },
                FontId::proportional(10.0),
                theme::text_dim(),
            );
            let about = match release {
                true => "Release velocity: how fast each key comes up",
                false => &crate::abbrev::VELOCITY.text(),
            };
            let name = ui
                .interact(label.expand(4.0), ui.id().with(("vel-tip", self.key())), Sense::click())
                .on_hover_text(format!("{about}\nRight-click for what is shown here"));
            out.extend(self.velocities_menu(&name));
        }

        // Notes that start together would stand on one another's stalks, and
        // only the last drawn could be reached. They are fanned out instead:
        // the lowest where they all begin and the rest a few points apart to
        // its right, in order of pitch, so each has a stalk of its own to
        // take hold of. (Not in a part so dense that stalks are a pixel
        // apart anyway.)
        let across = self.view.visible(rect.width());
        let mut together: Vec<(MusicalTime, u8, ClipId, NoteId)> = Vec::new();
        if each(parts).count() <= rect.width() as usize * 2 {
            together = each(parts)
                .filter(|(part, n)| across.contains(&(part.start + n.start)))
                .map(|(part, n)| (part.start + n.start, n.pitch, part.clip, n.id))
                .collect();
            together.sort_unstable_by_key(|t| (t.0, t.1));
        }
        let mut fan: std::collections::HashMap<(ClipId, NoteId), u8> = Default::default();
        for chord in together.chunk_by(|a, b| a.0 == b.0).filter(|c| c.len() > 1) {
            for (i, t) in chord.iter().enumerate().skip(1) {
                fan.insert((t.2, t.3), i.min(VEL_FAN_MOST) as u8);
            }
        }
        let x_of = |part: &Part, n: &Note| {
            let nth = fan.get(&(part.clip, n.id)).copied().unwrap_or(0);
            rect.min.x + self.view.x_of(part.start + n.start) + f32::from(nth) * VEL_FAN
        };
        let inner = rect.shrink2(vec2(0.0, 3.0));
        let held = |part: &Part, n: &Note| {
            self.held(Hit {
                clip: part.clip,
                note: n.id,
                edge: None,
            })
        };
        // A selection masks the lane: only its stalks can be changed, and the
        // rest are drawn faint to say so.
        // One that is out of sight masks nothing: there would be no telling why
        // the stalks here could not be moved, and what was moved instead.
        let masked = each(parts)
            .any(|(part, n)| held(part, n) && across.contains(&(part.start + n.start)));
        let open = |part: &Part, n: &Note| !masked || held(part, n);
        // More notes than there are pixels across: stalks landing on the very
        // pixel of one already drawn would only be drawn over it, and a long
        // dense part is thousands of them.
        let crowded = each(parts).count() > rect.width() as usize * 2;
        let mut drawn = std::collections::HashSet::new();
        for (part, n) in each(parts) {
            let x = x_of(part, n);
            if !rect.x_range().contains(x) {
                continue;
            }
            let top = inner.max.y - level_of(n) * inner.height();
            if crowded && !drawn.insert((x as i32, top as i32, held(part, n))) {
                continue;
            }
            let color = match (held(part, n), masked) {
                (true, _) => theme::note_selected(),
                (false, false) => ink,
                (false, true) => ink.gamma_multiply(0.35),
            };
            // A muted note's stalk is there to be set, and plainly not heard.
            let color = match n.expression.muted {
                true => color.gamma_multiply(0.4),
                false => color,
            };
            p.line_segment(
                [pos2(x, top), pos2(x, inner.max.y)],
                Stroke::new(2.0, color),
            );
            p.circle_filled(pos2(x, top), 2.5, color);
        }

        let key = self.stalks_id(ui);
        let resp = ui.interact(rect, key, Sense::click_and_drag());
        let sweep = key.with("sweep");
        let what = if release { "release" } else { "velocity" };
        let velocity = |v: f32| match (v.clamp(0.0, 1.0) * 127.0).round() as u8 {
            0 if release => "release not set".to_string(),
            v => format!("{what} {v}"),
        };
        // The stalk under the pointer says its number; a drag says the one
        // it is setting.
        if let Some(pos) = resp.hover_pos().filter(|_| !resp.dragged()) {
            if let Some((part, n)) = each(parts)
                .filter(|(part, n)| open(part, n))
                .map(|(part, n)| ((part, n), (x_of(part, n) - pos.x).abs()))
                .filter(|(_, d)| *d <= 6.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(pn, _)| pn)
            {
                // Which note it is as well as how hard: in a chord the
                // stalks are side by side and nothing else tells them apart.
                let top = inner.max.y - level_of(n) * inner.height();
                let said = format!(
                    "{} · {}",
                    ops::notes::pitch_name(n.pitch),
                    velocity(level_of(n))
                );
                crate::auto::readout_at(ui, rect, pos2(x_of(part, n), top), &said);
            }
        }
        // What the selection's stalks were when the drag began: a relative
        // drag moves each from there, however many frames it has amended.
        let before = key.with("before");
        if resp.drag_stopped() || resp.drag_started() {
            ui.data_mut(|d| d.remove_temp::<Grab>(key));
            ui.data_mut(|d| d.remove::<Stroke2>(sweep));
            ui.data_mut(|d| d.remove::<Vec<(ClipId, NoteId, f32)>>(before));
        }
        self.take_keys(&resp, &mut out);
        if !resp.dragged_by(egui::PointerButton::Primary) {
            return out;
        }
        let Some(pos) = resp.interact_pointer_pos() else {
            return out;
        };
        let v = ((inner.max.y - pos.y) / inner.height().max(1.0)).clamp(0.0, 1.0);
        let shared = masked && self.tools.velocity != VelocityEdit::Independent;
        if !shared {
            crate::auto::readout_at(ui, rect, pos, &velocity(v));
        }
        let level = |y: f32| ((inner.max.y - y) / inner.height().max(1.0)).clamp(0.0, 1.0);
        let on = |clip: ClipId| parts.iter().find(|p| p.clip == clip).map(|p| p.track);
        let set =
            |clip: ClipId, note: NoteId, velocity: f32| -> Command {
                let track = on(clip).unwrap_or(self.target.track);
                match release {
                    true => NoteCommand::SetRelease {
                        track,
                        clip,
                        note,
                        release: velocity,
                    },
                    false => NoteCommand::SetVelocity {
                        track,
                        clip,
                        note,
                        velocity,
                    },
                }
                .into()
            };

        // A sweep: every stalk the pointer passed over since the last frame
        // takes the height of the line from there to here, so drawing across
        // the lane draws a ramp, however fast the hand.
        // The first frame of a drag starts the stroke where the button went
        // down: by then the pointer is already past the drag threshold.
        let cmds = if shared {
            let was: Vec<(ClipId, NoteId, f32)> = match ui.data(|d| d.get_temp(before)) {
                Some(was) => was,
                None => {
                    let was: Vec<_> = each(parts)
                        .filter(|(part, n)| held(part, n))
                        .map(|(part, n)| (part.clip, n.id, level_of(n)))
                        .collect();
                    ui.data_mut(|d| d.insert_temp(before, was.clone()));
                    was
                }
            };
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            match self.tools.velocity {
                VelocityEdit::Absolute => {
                    crate::auto::readout_at(ui, rect, pos, &velocity(v));
                    was.iter().map(|&(c, n, _)| set(c, n, v)).collect()
                }
                _ => {
                    let by = (from.y - pos.y) / inner.height().max(1.0);
                    let steps = (by * 127.0).round() as i32;
                    crate::auto::readout_at(ui, rect, pos, &format!("{what} {steps:+}"));
                    was.iter()
                        .map(|&(c, n, v0)| set(c, n, (v0 + by).clamp(0.0, 1.0)))
                        .collect()
                }
            }
        } else {
            self.velocity_sweep(ui, sweep, pos, parts, &x_of, &open, &level, &set)
        };
        if cmds.is_empty() {
            return out;
        }

        let grab: Grab = ui.data(|d| d.get_temp(key)).unwrap_or_default();
        match grab {
            Grab::Velocity { opened: true } => out.push(Intent::Amend(cmds)),
            _ => {
                ui.data_mut(|d| d.insert_temp(key, Grab::Velocity { opened: true }));
                out.push(Intent::Command(cmds));
            }
        }
        out
    }

    /// A press on a lane or the ruler of the roll is a press in the roll.
    fn take_keys(&self, resp: &Response, out: &mut Vec<Intent>) {
        let pressed = resp.clicked() || resp.secondary_clicked() || resp.drag_started();
        if pressed && !matches!(self.focus, Focus::Piano(t) if t.track == self.target.track) {
            out.push(Intent::cursor(Edit::Focus(Focus::Piano(self.target))));
        }
    }

    /// A drag drawn across the velocity lane, over the stalks `open` lets it
    /// change.
    #[allow(clippy::too_many_arguments)]
    fn velocity_sweep(
        &self,
        ui: &Ui,
        sweep: egui::Id,
        pos: Pos2,
        parts: &[Part],
        x_of: &dyn Fn(&Part, &Note) -> f32,
        open: &dyn Fn(&Part, &Note) -> bool,
        level: &dyn Fn(f32) -> f32,
        set: &dyn Fn(ClipId, NoteId, f32) -> Command,
    ) -> Vec<Command> {
        let last = ui.data(|d| d.get_temp::<Stroke2>(sweep)).map_or_else(
            || ui.input(|i| i.pointer.press_origin()).unwrap_or(pos),
            |s| s.last,
        );
        ui.data_mut(|d| {
            d.insert_temp(
                sweep,
                Stroke2 {
                    last: pos,
                    opened: true,
                },
            )
        });
        let (x0, x1) = (last.x.min(pos.x) - 3.0, last.x.max(pos.x) + 3.0);
        let swept: Vec<Command> = each(parts)
            .filter(|(part, n)| open(part, n))
            .filter_map(|(part, n)| {
                let x = x_of(part, n);
                (x0..=x1).contains(&x).then(|| {
                    let t = match (pos.x - last.x).abs() < 0.5 {
                        true => 1.0,
                        false => ((x - last.x) / (pos.x - last.x)).clamp(0.0, 1.0),
                    };
                    set(part.clip, n.id, level(last.y + (pos.y - last.y) * t))
                })
            })
            .collect();
        if swept.len() > 1 {
            return swept;
        }
        // The stalk nearest the pointer, within a few points.
        each(parts)
            .filter(|(part, n)| open(part, n))
            .map(|(part, n)| ((part, n), (x_of(part, n) - pos.x).abs()))
            .filter(|(_, d)| *d <= 6.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|((part, n), _)| vec![set(part.clip, n.id, level(pos.y))])
            .unwrap_or_default()
    }

    // -- the keyboard ------------------------------------------------------

    /// The gutter: the keyboard, and the clip's name with a way back out.
    /// Clicking a key selects every note of that pitch, and holding one sounds
    /// it.
    fn keys(&mut self, ui: &Ui, column: Rect, h: f32, parts: &[Part]) -> Vec<Intent> {
        let mut out = Vec::new();
        // Before anything is measured from it.
        self.navigate_keys(ui, column, h);
        let p = ui.painter_at(column);
        p.rect_filled(column, 0.0, theme::void());
        let key_h = self.state.pitch.key_h;
        // The keyboard itself, right-aligned against the canvas.
        let rect = Rect::from_min_max(
            pos2((column.max.x - KEYS_W).max(column.min.x), column.min.y),
            column.max,
        );

        // Whatever is left of the column names the clip being edited, beside a
        // button back to the arrangement.
        if column.width() > rect.width() + 24.0 {
            let back = Rect::from_min_size(
                pos2(column.min.x + 4.0, column.min.y + 3.0),
                vec2(BACK_W, 14.0),
            );
            let (label, verb, tip) = match self.detached {
                true => (
                    "Dock",
                    "view.detach-piano",
                    "Put the piano roll back in the main window",
                ),
                false => (
                    "‹ back",
                    "view.editor-back",
                    "Back to the arrangement  (Esc)",
                ),
            };
            if chip(ui, back, zoom_id(self.key(), "back"), label, tip) {
                out.push(Intent::act(verb));
            }
            let name = Rect::from_min_max(
                pos2(back.max.x + 3.0, column.min.y + 3.0),
                pos2(rect.min.x - 3.0, column.min.y + 18.0),
            );
            out.extend(self.track_menu(ui, name, parts));
        }

        let lit = self.more.lit.get(&self.target.track);
        for n in self.state.pitch.shown(h) {
            let y = rect.min.y + self.state.pitch.y_of(n, h);
            let black = pitch::is_black(n);
            let word = self.more.keys.word(n);
            // One with a name is as wide as a white one, for the name.
            let w = if black && word.is_none() {
                rect.width() * 0.62
            } else {
                rect.width()
            };
            let r = Rect::from_min_size(pos2(rect.min.x, y), vec2(w, (key_h - 1.0).max(1.0)));
            let rest = match black {
                true => theme::key_black(),
                false => theme::key_white(),
            };
            let rest = match pitch::is_mapped(n) {
                true => rest,
                false => theme::void(),
            };
            let light = lit.map_or(0.0, |l| l[usize::from(n)]);
            let fill = crate::clavier::lit(self.more.keys.tint(n, rest), light);
            p.rect_filled(r, 1.0, fill);
            // Ink that shows on the key whatever the theme has made of it.
            let on = |c: Color32| match u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b()) {
                s if s > 384 => Color32::from_gray(24),
                _ => Color32::from_gray(236),
            };
            if let Some(word) = word {
                if key_h >= MIN_WORD_H {
                    let font = FontId::proportional((key_h - 2.0).clamp(7.0, 9.5));
                    let text = p.layout_no_wrap(word.to_string(), font, on(fill));
                    // From the left, so what is cut off is the end.
                    let at = pos2(rect.min.x + 3.0, r.center().y - text.size().y * 0.5);
                    p.with_clip_rect(r.intersect(p.clip_rect())).galley(at, text, on(fill));
                }
                continue;
            }

            // Folded, the rows cannot be counted from a C: each says what
            // it is, the black ones too, beside their key.
            let folded = pitch::rows() < 128;
            let named = match folded {
                true => key_h >= MIN_C_LABEL_H + 2.0,
                false => {
                    !black
                        && (key_h >= MIN_KEY_LABEL_H || (pitch::is_c(n) && key_h >= MIN_C_LABEL_H))
                }
            };
            if named {
                p.text(
                    pos2(rect.max.x - 3.0, y + key_h * 0.5),
                    Align2::RIGHT_CENTER,
                    pitch::name(n),
                    FontId::proportional((key_h - 3.0).clamp(7.0, 11.0)),
                    match black {
                        true => theme::text(),
                        false => on(fill),
                    },
                );
            }
        }

        // `click_and_drag`, so the pointer keeps this widget while it is down
        // and sliding down the keys is a glissando.
        let resp = ui.interact(
            rect,
            ui.id().with(("roll-keys", self.key())),
            Sense::click_and_drag(),
        );
        resp.widget_info(|| {
            let sounding = (0..128u8).filter(|k| lit.is_some_and(|l| l[usize::from(*k)] > 0.0));
            let names: Vec<_> = sounding.map(pitch::name).collect();
            let label = match names.is_empty() {
                true => "Roll keyboard".to_string(),
                false => format!("Roll keyboard, playing {}", names.join(" ")),
            };
            egui::WidgetInfo::labeled(egui::WidgetType::Other, true, label)
        });
        out.extend(self.about_keys(&resp, h, parts));
        let over = resp.hover_pos().filter(|at| rect.contains(*at));
        let over = over.and_then(|at| self.state.pitch.at(at.y - rect.min.y, h));
        let says = over.and_then(|key| {
            let own = self.more.keys.says(key);
            let tuned = self.tuning().map(|t| applause_edit::actions::tuning::key_said(t, key));
            match (own, tuned) {
                (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
                (a, b) => a.or(b),
            }
        });
        if let Some(says) = says {
            resp.clone().on_hover_text(says);
        }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if let Some(pitch) = self.state.pitch.at(pos.y - rect.min.y, h) {
                    let mut sel = self.sel.clone();
                    for p in parts {
                        sel.clear_notes_in(p.clip);
                    }
                    for (p, n) in each(parts).filter(|(_, n)| n.pitch == pitch) {
                        sel.add_note(p.clip, n.id);
                    }
                    out.push(Intent::cursor(Edit::Focus(Focus::Piano(self.target))));
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
            }
        }

        // And it sounds, for as long as it is held. Derived from the pointer
        // rather than remembered, so nothing can be left sounding.
        if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = resp.interact_pointer_pos() {
                if let Some(pitch) = self.state.pitch.at(pos.y - rect.min.y, h) {
                    out.push(self.holding(pitch, DEFAULT_VELOCITY));
                }
            }
        }
        out
    }

    /// What the keys and the rows beside them are like, on a right-click on them.
    fn about_keys(&mut self, resp: &Response, h: f32, parts: &[Part]) -> Vec<Intent> {
        let mut out = Vec::new();
        resp.context_menu(|ui| {
            ui.menu_button("Rows", |ui| {
                for fold in crate::settings::Fold::ALL {
                    if ui.radio_value(&mut self.tools.fold, fold, fold.name()).clicked() {
                        ui.close();
                    }
                }
            });
            for (label, verb) in [
                ("Highlight the Scale and Chords", "roll.toggle-highlight"),
                ("Follow the Song's Key and Chords", "roll.follow-harmony"),
                ("Play Notes from the Computer Keyboard", "view.toggle-keyboard"),
            ] {
                if crate::offer::tick(ui, label, verb) {
                    out.push(Intent::act(verb));
                }
            }
            if crate::offer::row(ui, "Set the Scale…", "edit.set-scale") {
                out.push(Intent::act("edit.set-scale"));
            }
            ui.separator();
            if ui.button("Put All the Notes in Sight").clicked() {
                self.fit_pitch_to(parts, h);
                ui.close();
            }
            out.extend(self.fit_rows(ui));
        });
        out
    }

    /// How much Fit shows, to set where Fit is.
    fn fit_rows(&mut self, ui: &mut Ui) -> Option<Intent> {
        let was = self.fit;
        ui.menu_button("How Much Fit Shows", |ui| crate::prefs_ui::roll_fit(ui, &mut self.fit));
        (self.fit != was).then_some(Intent::RollFit(self.fit))
    }

    /// What a lane of velocities shows and how they change together, on a
    /// right-click on them or on their name.
    fn velocities_menu(&mut self, resp: &Response) -> Vec<Intent> {
        let mut out = Vec::new();
        let shows = self.lane.shows;
        let mut ask = None;
        resp.context_menu(|ui| {
            ui.menu_button("Show Here", |ui| ask = self.choices(ui, Some(shows), &mut out));
            ui.separator();
            ui.label(egui::RichText::new("Selected velocities").color(theme::text_dim()));
            for mode in VelocityEdit::ALL {
                if ui
                    .radio_value(&mut self.tools.velocity, mode, mode.name())
                    .on_hover_text(mode.hint())
                    .clicked()
                {
                    ui.close();
                }
            }
        });
        if let Some(shows) = ask {
            self.more.ask_lanes = Some(lanes::Ask::Show(shows));
        }
        out
    }

    /// The wheel over the key gutter: ctrl (or alt) zooms pitch, as ctrl does
    /// over the arrangement's track headers; plain wheel scrolls it.
    ///
    /// `rect_contains_pointer` rather than a response, because the keyboard
    /// registers its own interaction over these pixels so it can be played.
    fn navigate_keys(&mut self, ui: &Ui, column: Rect, h: f32) {
        if !ui.rect_contains_pointer(column) {
            return;
        }
        let (scroll, zoom, mods, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
            )
        });
        let anchor = pointer.map_or(h * 0.5, |p| p.y - column.min.y);
        if zoom != 1.0 {
            self.state.pitch.zoom(anchor, h, zoom);
        } else if mods.command || mods.alt {
            if scroll.y != 0.0 {
                self.state.pitch.zoom(anchor, h, 1.0015f32.powf(scroll.y));
            }
        } else if scroll.y != 0.0 {
            self.state.pitch.scroll(scroll.y, h);
        }
    }

    // -- input -------------------------------------------------------------

    /// Wheel and drag navigation: the arrangement's bindings with the vertical
    /// axis swapped for pitch. Ctrl+wheel zooms time, shift+wheel pans time,
    /// alt+wheel zooms pitch, plain wheel scrolls pitch.
    fn navigate(&mut self, ui: &Ui, resp: &Response, canvas: Rect) {
        if !resp.hovered() && !resp.dragged() {
            return;
        }
        let (scroll, zoom, mods, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
            )
        });
        let ax = pointer.map_or(canvas.width() * 0.5, |p| p.x - canvas.min.x);
        let ay = pointer.map_or(canvas.height() * 0.5, |p| p.y - canvas.min.y);

        let w = canvas.width();
        if zoom != 1.0 {
            self.view.zoom_at(ax, zoom, w);
        } else if mods.command {
            if scroll.y != 0.0 {
                self.view.zoom_at(ax, 1.0015f32.powf(scroll.y), w);
            }
        } else if mods.alt {
            if scroll.y != 0.0 {
                self.state
                    .pitch
                    .zoom(ay, canvas.height(), 1.0015f32.powf(scroll.y));
            }
        } else if mods.shift {
            self.view.pan(-scroll.y - scroll.x);
        } else {
            self.view.pan(-scroll.x);
            self.state.pitch.scroll(scroll.y, canvas.height());
        }

        if resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            self.view.pan(-d.x);
            self.state.pitch.scroll(d.y, canvas.height());
        }
    }

    /// What is being dragged to the side of the canvas scrolls it — see
    /// [`crate::edge`]. In time wherever the roll is; in pitch where it has a
    /// keyboard, since the row of a track is all edge.
    fn scroll_at_the_edge(&mut self, ui: &Ui, resp: &Response, canvas: Rect) {
        if !resp.dragged_by(egui::PointerButton::Primary) {
            return;
        }
        let pitched = match ui
            .data(|d| d.get_temp(self.grab_key(ui)))
            .unwrap_or_default()
        {
            Grab::Move { .. } | Grab::Band { .. } => true,
            Grab::Resize { .. }
            | Grab::Draw { .. }
            | Grab::Place { .. }
            | Grab::Repeat { .. }
            | Grab::Side { .. }
            | Grab::Stretch { .. } => false,
            Grab::None | Grab::Knife { .. } | Grab::Velocity { .. } | Grab::Harder { .. } => return,
        };
        let by = crate::edge::push(ui, canvas);
        let was = (self.view.clone(), self.state.pitch.lo);
        self.view.pan(by.x);
        if pitched && self.gutter > 0.0 {
            self.state.pitch.scroll(-by.y, canvas.height());
        }
        if (&*self.view, self.state.pitch.lo) != (&was.0, was.1) {
            ui.ctx().request_repaint();
        }
    }

    // -- the ruler -----------------------------------------------------------

    /// Bar numbers and the playhead over the notes, as the arrangement's
    /// ruler has them: click or drag to go somewhere. Along its bottom, the
    /// clip's extent, whose end can be dragged to make the clip longer or
    /// shorter — live, as one undo entry, like a fader.
    fn ruler(
        &self,
        ui: &Ui,
        rect: Rect,
        parts: &[Part],
        ghosts: &[Part],
        placing: Option<Placing>,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::row_alt());
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        let vis = self.view.visible(rect.width());
        let lines = grid::lines(&self.doc.tempo, &vis, self.view);
        // The song's landmarks, as the arrangement's ruler shows them: the
        // loop along the top, and each marker's line and name — the names
        // first, so a bar number they would overprint is left out.
        if let Some((a, b)) = self.doc.loop_region {
            let band =
                Rect::from_min_max(pos2(x_of(a), rect.min.y), pos2(x_of(b), rect.min.y + 3.0));
            if band.max.x > rect.min.x && band.min.x < rect.max.x {
                p.rect_filled(band.intersect(rect), 0.0, theme::loop_bar());
            }
        }
        let mut named: Vec<(f32, f32)> = Vec::new();
        for m in &self.doc.markers {
            let x = x_of(m.at);
            if !rect.x_range().contains(x) {
                continue;
            }
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(1.0, theme::marker()),
            );
            let g = p.layout_no_wrap(m.name.clone(), FontId::proportional(9.5), theme::marker());
            named.push((x, x + g.size().x + 6.0));
            p.galley(pos2(x + 3.0, rect.min.y + 2.0), g, theme::marker());
        }
        let mut last_label = f32::NEG_INFINITY;
        for line in &lines {
            let x = x_of(line.at).round();
            let tall = if line.is_bar() { 6.0 } else { 3.0 };
            p.line_segment(
                [pos2(x, rect.max.y - tall), pos2(x, rect.max.y)],
                Stroke::new(1.0, theme::grid_bar()),
            );
            let under_a_name = named.iter().any(|(a, b)| (*a - 2.0..*b).contains(&x));
            if let Some(n) = line.bar.filter(|_| x - last_label >= 28.0 && !under_a_name) {
                p.text(
                    pos2(x + 3.0, rect.min.y + 1.0),
                    Align2::LEFT_TOP,
                    n.to_string(),
                    FontId::monospace(10.0),
                    theme::text_dim(),
                );
                last_label = x;
            }
        }

        // Locating is the strip's own; the clip's end handle, declared after
        // it, is on top.
        let strip = ui.interact(
            rect,
            ui.id().with(("roll-ruler", self.key())),
            Sense::click_and_drag(),
        );
        crate::a11y::button(&strip, "Roll ruler");
        self.take_keys(&strip, &mut out);
        strip.context_menu(|ui| {
            for (label, verb) in [
                ("Follow the Playhead", "view.toggle-follow"),
                ("Timeline Even in Seconds", "view.toggle-seconds"),
                ("Show the Chords and Key", "view.toggle-harmony"),
            ] {
                // Its own time axis is in beats whatever the timeline's is.
                if verb == "view.toggle-seconds" && self.own_time {
                    continue;
                }
                if crate::offer::tick(ui, label, verb) {
                    out.push(Intent::act(verb));
                }
            }
        });
        if let Some(pos) = strip.interact_pointer_pos() {
            let at = self.view.tick_at(pos.x - rect.min.x);
            if ui.input(|i| i.modifiers.shift) {
                if strip.is_pointer_button_down_on() {
                    out.extend(self.listen(ui, rect, at, parts));
                }
            } else if strip.clicked() || strip.dragged() {
                out.push(Intent::Live(
                    applause_model::transport::TransientCommand::Locate { at },
                ));
            }
        }

        // Each clip's extent along the bottom — the ghosts' faint — with the
        // end of each one the roll edits to drag.
        for (g, colour) in ghosts
            .iter()
            .map(|g| (g, theme::clip_midi().gamma_multiply(0.35)))
            .chain(parts.iter().map(|g| (g, theme::clip_midi())))
        {
            // A side being dragged in the canvas, where it has got to.
            let (a, b) = match placing {
                Some(Placing::Side { clip, start, end }) if clip == g.clip => (start, end),
                _ => (g.start, g.end()),
            };
            let band =
                Rect::from_min_max(pos2(x_of(a), rect.max.y - 4.0), pos2(x_of(b), rect.max.y));
            if band.max.x > rect.min.x && band.min.x < rect.max.x {
                p.rect_filled(band.intersect(rect), 1.0, colour);
            }
        }
        for part in parts {
            let (start, len) = (part.start, part.len);
            let end = x_of(start + len);
            if !rect.x_range().contains(end) {
                continue;
            }
            let grip = Rect::from_center_size(pos2(end, rect.center().y), vec2(8.0, rect.height()));
            let id = crate::pane::id(("roll-clip-end", part.clip.get()));
            let resp = ui
                .interact(grip, id, Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text("Drag to make the clip longer or shorter");
            crate::a11y::slider(&resp, "Clip end", len.beats());
            p.rect_filled(
                Rect::from_center_size(pos2(end, rect.center().y), vec2(3.0, rect.height() - 2.0)),
                1.0,
                if resp.hovered() || resp.dragged() {
                    theme::selected()
                } else {
                    theme::clip_midi()
                },
            );
            let (track, clip) = (part.track, part.clip);
            out.extend(crate::intent::drag(ui, &resp, id, |pos| {
                let at = self.snap.nearest(self.view.tick_at(pos.x - rect.min.x));
                applause_model::clip::ClipCommand::Resize {
                    track,
                    clip,
                    len: (at - start).max(self.snap.shortest()),
                }
                .into()
            }));
        }

        let x = x_of(self.transient.playhead);
        if rect.x_range().contains(x) {
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(1.5, theme::playhead()),
            );
        }
        out
    }

    /// The key the roll shows, chosen in the gutter under the zoom buttons:
    /// a root, then a kind of scale, or none.
    fn scale_menu(&mut self, ui: &mut Ui, column: Rect) -> Vec<Intent> {
        use applause_model::prefs::{PrefsCommand, Scale, ScaleKind, ROOTS};
        let mut out = Vec::new();
        let free = column.width() - KEYS_W - 8.0;
        if free < 80.0 || column.height() < 110.0 {
            return out;
        }
        let rect = Rect::from_min_size(
            pos2(column.min.x + 4.0, column.min.y + 22.0 + 3.0 * 18.0),
            vec2(free, 16.0),
        );
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let follow = self.harmony.as_ref().is_some_and(|h| h.showing.roll);
        let label = match self.scale {
            Some(s) => s.name(),
            None if follow => "Follow song".into(),
            None => "No scale".into(),
        };
        let set = |out: &mut Vec<Intent>, scale: Option<Scale>| {
            out.push(Intent::Prefs(PrefsCommand::SetScale { scale }));
        };
        row.style_mut().override_text_style = Some(egui::TextStyle::Small);
        // Greyed while the rows do not show it.
        let label = match self.tools.highlight {
            true => egui::RichText::new(label),
            false => egui::RichText::new(label).color(theme::text_dim()),
        };
        row.menu_button(label, |ui| {
            let none = self.scale.is_none();
            ui.checkbox(&mut self.tools.highlight, "Highlight in the roll")
                .on_hover_text(HIGHLIGHT_SAID);
            ui.separator();
            if ui.selectable_label(none && !follow, "None").clicked() {
                if !none {
                    set(&mut out, None);
                }
                if follow {
                    out.push(Intent::act("roll.follow-harmony"));
                }
                ui.close();
            }
            let song = ui
                .selectable_label(none && follow, "Follow the Song")
                .on_hover_text("Rows shaded by the chord and key sounding there");
            if song.clicked() {
                if !(none && follow) {
                    out.push(Intent::act("roll.follow-harmony"));
                }
                self.tools.highlight = true;
                ui.close();
            }
            ui.separator();
            for (root, name) in ROOTS.iter().enumerate() {
                ui.menu_button(*name, |ui| {
                    for kind in ScaleKind::ALL {
                        let scale = Scale {
                            root: root as u8,
                            kind,
                        };
                        if ui
                            .selectable_label(self.scale == Some(scale), kind.name())
                            .clicked()
                        {
                            set(&mut out, Some(scale));
                            self.tools.highlight = true;
                            ui.close();
                        }
                    }
                });
            }
        })
        .response
        .on_hover_text("The key to show: notes outside it are shaded");
        out
    }

    // -- scrollbars and zoom buttons ---------------------------------------

    /// The pitch scrollbar: all 128 keys and the void either side, top to
    /// bottom, the thumb over what is on screen. Dragging scrolls by the same
    /// proportion; a click on the track centres the view there.
    fn scroll_pitch(&mut self, ui: &Ui, bar: Rect, h: f32) {
        let total = pitch::range();
        let span = self.state.pitch.span(h).min(total);
        let resp = ui.interact(bar, scroll_id(self.key(), "pitch"), Sense::click_and_drag());
        if resp.dragged() {
            self.state.pitch.lo -= resp.drag_delta().y / bar.height() * total;
            self.state.pitch.clamp(h);
        } else if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
            let at = (1.0 - (pos.y - bar.min.y) / bar.height()) * total - pitch::MARGIN;
            self.state.pitch.lo = at - span * 0.5;
            self.state.pitch.clamp(h);
        }
    }

    fn paint_scroll_pitch(&self, ui: &Ui, bar: Rect, h: f32) {
        let total = pitch::range();
        let span = self.state.pitch.span(h).min(total);
        let y_of = |p: f32| bar.min.y + (1.0 - (p + pitch::MARGIN) / total) * bar.height();
        let thumb = Rect::from_min_max(
            pos2(bar.min.x + 2.0, y_of(self.state.pitch.lo + span)),
            pos2(bar.max.x - 2.0, y_of(self.state.pitch.lo)),
        );
        paint_scrollbar(ui, bar, thumb, scroll_id(self.key(), "pitch"));
    }

    /// Zoom in and out on either axis, frame the clip, and pop the roll out,
    /// from buttons in the part of the gutter the keyboard leaves — for a
    /// trackpad, or a hand that does not know the wheel's modifiers.
    #[allow(clippy::too_many_arguments)]
    fn zoom_buttons(
        &mut self,
        ui: &Ui,
        column: Rect,
        canvas: Rect,
        start: MusicalTime,
        end: MusicalTime,
        parts: &[Part],
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let free = column.width() - KEYS_W - 8.0;
        if free < 80.0 || column.height() < 70.0 {
            return out;
        }
        let p = ui.painter_at(column);
        let (w, h) = (canvas.width(), canvas.height());
        let x0 = column.min.x + 4.0;
        let row = |i: f32| column.min.y + 22.0 + i * 18.0;
        for (i, label) in [(0.0, "Time"), (1.0, "Keys")] {
            p.text(
                pos2(x0, row(i) + 7.0),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(10.0),
                theme::text_dim(),
            );
        }
        let small = |at: Pos2| Rect::from_min_size(at, vec2(18.0, 14.0));
        let (minus, plus) = (x0 + 34.0, x0 + 54.0);
        if chip(
            ui,
            small(pos2(minus, row(0.0))),
            zoom_id(self.key(), "time-out"),
            "−",
            "Zoom out in time",
        ) {
            self.view.zoom_around(w * 0.5, 1.0 / ZOOM_STEP);
        }
        if chip(
            ui,
            small(pos2(plus, row(0.0))),
            zoom_id(self.key(), "time-in"),
            "+",
            "Zoom in in time",
        ) {
            self.view.zoom_around(w * 0.5, ZOOM_STEP);
        }
        if chip(
            ui,
            small(pos2(minus, row(1.0))),
            zoom_id(self.key(), "keys-out"),
            "−",
            "Smaller keys",
        ) {
            self.state.pitch.zoom(h * 0.5, h, 1.0 / ZOOM_STEP);
        }
        if chip(
            ui,
            small(pos2(plus, row(1.0))),
            zoom_id(self.key(), "keys-in"),
            "+",
            "Bigger keys",
        ) {
            self.state.pitch.zoom(h * 0.5, h, ZOOM_STEP);
        }
        let fit = Rect::from_min_size(pos2(x0, row(2.0)), vec2(30.0, 14.0));
        let tip = match self.own_time {
            true => "Fit the clips in both directions",
            false => "Fit the notes vertically — the split view keeps the arrangement's zoom",
        };
        let fit = chip_at(ui, fit, zoom_id(self.key(), "fit"), "Fit", tip);
        fit.context_menu(|ui| out.extend(self.fit_rows(ui)));
        if fit.clicked() {
            match self.own_time {
                true => self.fit_time(start, end - start, w),
                // Scrolled to, not zoomed to: the time axis is the
                // arrangement's too.
                false => {
                    if !self.view.visible(w).contains(&start) {
                        self.view.reveal(start, w);
                    }
                }
            }
            self.fit_pitch_to(parts, h);
        }
        // What else these clips can be shown as, one under the other.
        let other = |i: f32| Rect::from_min_size(pos2(x0 + 76.0, row(i)), vec2(38.0, 14.0));
        if free >= 110.0 {
            let id = zoom_id(self.key(), "drums");
            if chip(ui, other(0.0), id, "Drums", "Show as a drum roll") {
                out.push(Intent::cursor(Edit::Focus(Focus::Piano(self.target))));
                out.push(Intent::act("drums.toggle-roll"));
            }
            let id = zoom_id(self.key(), "sheet");
            let tip = "Show these clips as sheet music";
            if chip(ui, other(1.0), id, "Sheet", tip) {
                out.push(Intent::act("view.toggle-sheet"));
            }
        }
        // In its own window, the back chip is the way home instead.
        if !self.detached {
            let pop = Rect::from_min_size(pos2(x0 + 34.0, row(2.0)), vec2(52.0, 14.0));
            if chip(
                ui,
                pop,
                zoom_id(self.key(), "pop-out"),
                "Pop Out",
                "Move the piano roll into a window of its own",
            ) {
                out.push(Intent::act("view.detach-piano"));
            }
        }
        out
    }

    // -- painting ----------------------------------------------------------

    fn paint_canvas(
        &self,
        ui: &Ui,
        canvas: Rect,
        parts: &[Part],
        ghosts: &[Part],
        placing: Option<Placing>,
    ) {
        let p = ui.painter_at(canvas);
        let h = canvas.height();
        p.rect_filled(canvas, 0.0, theme::roll_white());

        // Rows: only the shaded ones need painting, since the rest is the
        // background — the black keys, or with a scale set, the notes outside
        // it, and the root a shade warmer.
        let shaded = self.tools.highlight;
        let scale = self.scale.filter(|_| shaded);
        let follow = (self.harmony.as_ref())
            .filter(|h| shaded && h.showing.roll && self.scale.is_none());
        if let Some(song) = follow {
            song.rows(&p, canvas, self.view, &self.state.pitch);
        }
        for n in self.state.pitch.shown(h) {
            if follow.is_some() {
                break;
            }
            let shade = match scale {
                Some(s) if s.root % 12 == pitch::ordinary(n) % 12 => Some(theme::roll_root()),
                Some(s) => (!s.contains(pitch::ordinary(n))).then_some(theme::roll_black()),
                None => pitch::is_black(n).then_some(theme::roll_black()),
            };
            let Some(shade) = shade else { continue };
            let y = canvas.min.y + self.state.pitch.y_of(n, h);
            p.rect_filled(
                Rect::from_min_size(
                    pos2(canvas.min.x, y),
                    vec2(canvas.width(), self.state.pitch.key_h),
                ),
                0.0,
                shade,
            );
        }
        // The rows that choose how it is played are not for tunes.
        for n in self.state.pitch.shown(h).filter(|n| self.more.keys.switch(*n).is_some()) {
            let y = canvas.min.y + self.state.pitch.y_of(n, h);
            p.rect_filled(
                Rect::from_min_size(
                    pos2(canvas.min.x, y),
                    vec2(canvas.width(), self.state.pitch.key_h),
                ),
                0.0,
                self.more.keys.colour().gamma_multiply(0.12),
            );
        }
        // An octave line under every C, so a pitch can be found by counting
        // octaves rather than semitones.
        for n in self.state.pitch.shown(h) {
            if !pitch::is_c(n) {
                continue;
            }
            let y = (canvas.min.y + self.state.pitch.y_of(n, h) + self.state.pitch.key_h).round();
            p.line_segment(
                [pos2(canvas.min.x, y), pos2(canvas.max.x, y)],
                Stroke::new(1.0, theme::grid_bar()),
            );
        }

        let vis = self.view.visible(canvas.width());
        let subs = grid::subdivisions(&self.doc.tempo, &vis, self.view, self.snap);
        let lines = grid::lines(&self.doc.tempo, &vis, self.view);
        grid::paint(&p, canvas, self.view, &lines, &subs);

        // Each clip's extent this frame — a side being dragged is drawn
        // where it has got to.
        let extent = |part: &Part| match placing {
            Some(Placing::Side { clip, start, end }) if clip == part.clip => (start, end),
            _ => (part.start, part.end()),
        };
        let x_of = |t: MusicalTime| {
            (canvas.min.x + self.view.x_of(t)).clamp(canvas.min.x - 1.0, canvas.max.x + 1.0)
        };

        // Everything outside the clips being edited is dimmed, so their extent
        // is visible without a border that a note could hide behind.
        let mut spans: Vec<(f32, f32)> = parts
            .iter()
            .map(|part| {
                let (a, b) = extent(part);
                (x_of(a), x_of(b))
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut x = canvas.min.x;
        for (a, b) in spans.iter().copied().chain([(canvas.max.x, canvas.max.x)]) {
            if a > x {
                p.rect_filled(
                    Rect::from_min_max(pos2(x, canvas.min.y), pos2(a, canvas.max.y)),
                    0.0,
                    theme::outside(),
                );
            }
            x = x.max(b);
        }

        // The other tracks' notes somebody asked to see behind these: faint,
        // in their track's colour, under everything that can be pressed.
        let pitches = self.state.pitch.visible(h);
        for b in self.more.behind.iter() {
            let ink = b.colour.gamma_multiply(0.42);
            // In order of start: nothing before the first that could reach
            // the left edge, nothing after the right edge.
            let from = (b.notes).partition_point(|n| n.0 + b.longest < vis.start);
            for &(at, len, pitch) in &b.notes[from..] {
                if at >= vis.end {
                    break;
                }
                if !pitches.contains(&pitch.key) || !pitch::shows(pitch.key) || at + len < vis.start {
                    continue;
                }
                let r = self.note_rect(canvas, at, len, pitch);
                p.rect_filled(r.shrink2(vec2(0.0, (r.height() * 0.18).min(3.0))), 1.0, ink);
            }
        }

        // The track's other clips: a faint body each, their edges, and their
        // notes — what the part is being written against, and a click away.
        {
            for g in ghosts {
                if !self.view.spans(&vis, g.start, g.len) {
                    continue;
                }
                let r = Rect::from_min_max(
                    pos2(x_of(g.start), canvas.min.y),
                    pos2(x_of(g.end()), canvas.max.y),
                );
                p.rect_filled(r, 0.0, theme::clip_midi().gamma_multiply(0.07));
                for x in [r.min.x, r.max.x] {
                    p.line_segment(
                        [pos2(x, canvas.min.y), pos2(x, canvas.max.y)],
                        Stroke::new(1.0, theme::clip_midi().gamma_multiply(0.45)),
                    );
                }
                for n in g.notes.iter() {
                    if n.start >= g.len
                        || !Self::in_view(&pitches, n)
                        || !self.view.spans(&vis, g.start + n.start, n.len)
                    {
                        continue;
                    }
                    let r = self.note_rect(canvas, g.start + n.start, n.len, n);
                    p.rect_filled(r, 1.0, theme::roll_note().gamma_multiply(0.28));
                }
            }
        }

        // What is being played into this track at the moment: red, as it is on
        // the timeline, and out of reach until it is a clip.
        let hot = theme::arm_on();
        for c in crate::growing::notes(self.growing, self.target.track) {
            let (a, b) = (x_of(c.start), x_of(c.start + c.len));
            let r = Rect::from_min_max(pos2(a, canvas.min.y), pos2(b, canvas.max.y));
            p.rect_filled(r, 0.0, hot.gamma_multiply(0.08));
            for n in c.notes.iter().filter(|n| {
                Self::in_view(&pitches, n) && self.view.spans(&vis, c.start + n.start, n.len)
            }) {
                let r = self.note_rect(canvas, c.start + n.start, n.len, n);
                p.rect_filled(r, 1.0, hot);
            }
        }

        // The edited clips' sides, which drag.
        for part in parts {
            let (a, b) = extent(part);
            for x in [x_of(a), x_of(b)] {
                if canvas.x_range().contains(x) {
                    p.line_segment(
                        [pos2(x, canvas.min.y), pos2(x, canvas.max.y)],
                        Stroke::new(1.0, theme::clip_midi()),
                    );
                }
            }
        }

        // The notes. A move in flight draws the selection where it is going,
        // with an outline left where it was; a resize draws it at its new
        // length — see [`Placing`].
        let moving = match placing {
            Some(Placing::Move { to, copy }) => Some((to, copy)),
            _ => None,
        };
        let mut moved: Vec<Rect> = Vec::new();
        let mut marks = writing::Marks::default();
        // What the notes have drawn on them, which goes over all of them.
        let mut lines = Vec::new();
        let voices = (self.tools.colour == crate::settings::NoteColour::Voice)
            .then(|| self.voices(ui, parts));
        // With no gesture in flight a note is where the document has it, so
        // one that is off screen is passed over before anything is asked
        // about it: a long part costs its screenful.
        let idle = placing.is_none();
        // Worked out at the first note that is in one, as most parts have none
        // and are not to be gone through twice.
        let mut phrases = None;
        for (part, n) in each(parts) {
            if n.expression.phrase.is_some() && phrases.is_none() {
                phrases = Some(phrase::Phrases::of(parts));
            }
            if idle
                && !(Self::in_view(&pitches, n)
                    && self.view.spans(&vis, part.start + n.start, n.len))
            {
                continue;
            }
            let on = self.held(Hit {
                clip: part.clip,
                note: n.id,
                edge: None,
            });
            let (mut at, mut len, pitch) = (part.start + n.start, n.len, n.pitch);
            if on {
                match (moving, placing) {
                    (Some((Going { dt, dp, by }, copy)), _) => {
                        let at_ = part.start + MusicalTime((n.start.0 + dt.0).max(0));
                        let r = match by {
                            Some(by) => {
                                let sounds = Put::from(n).sounds() + by as f32;
                                self.sounding_rect(canvas, at_, n.len, sounds)
                            }
                            None => {
                                let (key, tune) = (self.lands(at_, n.pitch, dp), n.expression.tune);
                                self.note_rect(canvas, at_, n.len, Put { key, tune })
                            }
                        };
                        if r.intersects(canvas) {
                            moved.push(r);
                        }
                        if !copy {
                            if Self::in_view(&pitches, n) {
                                p.rect_stroke(
                                    self.note_rect(canvas, at, len, n),
                                    1.0,
                                    Stroke::new(1.0, theme::text_dim().gamma_multiply(0.6)),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            continue;
                        }
                    }
                    (None, Some(Placing::Resize { d, left })) => {
                        let dlen = if left { -d.0 } else { d.0 };
                        let least = self.snap.shortest().min(n.len);
                        len = MusicalTime(n.len.0 + dlen).max(least);
                        if left {
                            at = part.start + MusicalTime((n.start.0 + n.len.0 - len.0).max(0));
                        }
                    }
                    (None, Some(Placing::Stretch { anchor, old, new })) if old.0 > 0 => {
                        let scale = |t: i64| (t as i128 * new.0 as i128 / old.0 as i128) as i64;
                        at = MusicalTime((anchor.0 + scale((at - anchor).0)).max(part.start.0));
                        len = MusicalTime(scale(n.len.0).max(SHORTEST.0));
                    }
                    _ => {}
                }
            }
            if !Self::in_view(&pitches, n) || !self.view.spans(&vis, at, len) {
                continue;
            }
            let r = self.note_rect(canvas, at, len, n);
            // Velocity shades the note's body, for reading a part at a glance;
            // a selected note is the selection's colour whatever else colour
            // is saying.
            let shade = 0.45 + 0.55 * n.velocity.clamp(0.0, 1.0);
            let base = if on {
                theme::note_selected().gamma_multiply(shade)
            } else {
                let voice = voices.as_ref().and_then(|v| v.get(&(part.clip, n.id)));
                strip::body(self.tools.colour, n, voice.copied())
            };
            // A muted note is hollow: where it is and what it is, and
            // plainly not sounding.
            let muted = n.expression.muted
                || self.doc.track(part.track).is_some_and(|t| t.hushed.contains(&n.pitch))
                || phrases.as_ref().is_some_and(|p| p.passes_over(part.clip, n.id));
            match muted {
                true => {
                    p.rect_filled(r, 1.0, base.gamma_multiply(0.16));
                    p.rect_stroke(r, 1.0, Stroke::new(1.0, base), egui::StrokeKind::Inside);
                }
                false => drop(p.rect_filled(r, 1.0, base)),
            }
            // A dark edge, so two notes end to end read as two.
            if !muted && r.width() >= 4.0 && r.height() >= 5.0 {
                p.rect_stroke(
                    r,
                    1.0,
                    Stroke::new(1.0, theme::note_ink().gamma_multiply(0.7)),
                    egui::StrokeKind::Inside,
                );
            }
            // A key that chooses how to play is in no key.
            let switch = self.more.keys.switch(pitch);
            if let Some(l) = follow.and_then(|h| h.label(part.clip, n)) {
                if switch.is_none() {
                    crate::harmony::mark(&p, r, l);
                }
            }
            let bent = |w: &Expr| !n.expression.get(*w).is_empty();
            if Expr::ALL.iter().any(bent) || self.more.lines.on.is_some() {
                lines.push(((part, n), (at, r), base));
            }
            // What is written on it, or else its name, where there is room to
            // read one.
            if !n.expression.mark.is_empty() {
                marks.push(pitch, r, &n.expression.mark);
            } else if let Some(m) = switch {
                // However short it is: a switch is usually a tap.
                marks.push(pitch, r, m.word);
            } else if r.width() >= NOTE_LABEL_W && r.height() >= NOTE_LABEL_H {
                let font = FontId::proportional((r.height() - 3.0).clamp(7.0, 10.0));
                let write = |s: String| p.layout_no_wrap(s, font.clone(), theme::note_ink());
                // Its own name where that fits, and else its pitch.
                let channel = if n.expression.channel > 0 { 13.0 } else { 0.0 };
                let own = (self.more.keys.word(pitch).map(|w| write(w.to_string())))
                    .filter(|g| g.size().x + 5.0 + channel <= r.width());
                let said = own.unwrap_or_else(|| {
                    // What it is off its key goes with that if there is room.
                    let whole = write(Put::from(n).name());
                    match whole.size().x + 5.0 + channel <= r.width() {
                        true => whole,
                        false => write(pitch::name(pitch)),
                    }
                });
                let at = pos2(r.min.x + 3.0, r.center().y - said.size().y * 0.5);
                p.galley(at, said, theme::note_ink());
            }
            strip::channel_mark(&p, r, n);
        }
        for r in moved {
            p.rect_filled(r, 1.0, theme::note_selected());
            p.rect_stroke(
                r,
                1.0,
                Stroke::new(1.0, theme::note_ink().gamma_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
        }

        if let Some(phrases) = &phrases {
            self.paint_phrases(&p, canvas, parts, phrases, idle);
        }
        for (of, bar, ink) in lines {
            self.paint_lines(&p, canvas, of, bar, ink);
        }
        self.paint_on_line(&p, canvas, parts);
        marks.paint(&p);

        if let Some(Placing::Again { every, until }) = placing {
            self.paint_again(&p, canvas, (every, until), parts);
        }
        // The frame round a selection of several notes, while nothing is
        // being dragged: its two sides to stretch it by, and the bar over it
        // to move it by.
        if let (Some(frame), None) = (self.more.frame, placing) {
            let ink = theme::note_selected();
            p.rect_stroke(
                frame.rect.expand(HANDLE_GAP),
                1.0,
                Stroke::new(1.0, ink.gamma_multiply(0.55)),
                egui::StrokeKind::Outside,
            );
            let over = ui
                .input(|i| i.pointer.hover_pos())
                .and_then(|at| frame.at(at));
            for which in [Handle::Left, Handle::Right, Handle::Bar] {
                let r = frame.handle(which);
                let lit = match over == Some(which) {
                    true => 0.95,
                    false => 0.5,
                };
                match which {
                    Handle::Bar => {
                        let r = Rect::from_center_size(r.center(), vec2(r.width(), 3.0));
                        p.rect_filled(r, 1.5, ink.gamma_multiply(lit));
                    }
                    _ => {
                        p.rect_filled(r, 2.0, ink.gamma_multiply(lit * 0.5));
                        // A grip: two short lines, so it reads as a handle
                        // and not as a note.
                        let c = r.center();
                        let half = (r.height() * 0.25).clamp(3.0, 10.0);
                        for dx in [-1.5, 1.5] {
                            p.line_segment(
                                [pos2(c.x + dx, c.y - half), pos2(c.x + dx, c.y + half)],
                                Stroke::new(1.0, theme::void()),
                            );
                        }
                    }
                }
            }
        }

        // The void past either end of the keyboard: no rows, no grid, no
        // notes.
        let top = canvas.min.y + self.state.pitch.y_of(pitch::top(), h);
        if top > canvas.min.y {
            p.rect_filled(
                Rect::from_min_max(canvas.min, pos2(canvas.max.x, top)),
                0.0,
                theme::void(),
            );
        }
        let bottom = canvas.min.y + self.state.pitch.y_of(0, h) + self.state.pitch.key_h;
        if bottom < canvas.max.y {
            p.rect_filled(
                Rect::from_min_max(pos2(canvas.min.x, bottom), canvas.max),
                0.0,
                theme::void(),
            );
        }

        let x = (canvas.min.x + self.view.x_of(self.transient.playhead)).round();
        if canvas.x_range().contains(x) {
            p.line_segment(
                [pos2(x, canvas.min.y), pos2(x, canvas.max.y)],
                Stroke::new(1.5, theme::playhead()),
            );
        }
    }

    /// Frame the notes vertically: their range, the margin around it, and at
    /// least the minimum span — all from [`crate::settings::RollFit`]. An
    /// empty clip is framed around middle C.
    pub fn fit_pitch(&mut self, notes: &[Note], h: f32) {
        // A row of the timeline is low, and its notes are to be big enough to take
        // hold of.
        let (octaves, margin) = match self.more.in_row {
            // All of the kit, as big as it fits.
            true if notes.is_empty() && self.more.keys.home().is_some_and(|(l, h)| h > l + 12) => (1, 0),
            true => (self.fit.min_octaves.min(2), self.fit.margin.min(3)),
            false => (self.fit.min_octaves, self.fit.margin),
        };
        let (lo, hi) = match notes.is_empty() {
            true => self.more.keys.home().unwrap_or((60, 60)),
            false => notes
                .iter()
                .fold((127, 0), |(l, h), n| (l.min(n.pitch), h.max(n.pitch))),
        };
        self.state
            .pitch
            .fit(lo, hi, h, octaves * 12, margin);
    }

    /// [`fit_pitch`](Self::fit_pitch) on every note the roll edits.
    fn fit_pitch_to(&mut self, parts: &[Part], h: f32) {
        let notes: Vec<Note> = each(parts).map(|(_, n)| n.clone()).collect();
        self.fit_pitch(&notes, h);
    }

    /// Frame the clip horizontally, as at least the minimum number of bars.
    fn fit_time(&mut self, start: MusicalTime, len: MusicalTime, w: f32) {
        fit_time(self.view, &self.doc.tempo, self.fit, start, start + len, w);
    }

    /// A note in words: its pitch, where it starts, how long it is and how hard
    /// it is struck — the numbers the drawing only suggests.
    fn describe(&self, part: &Part, n: &Note) -> String {
        let at = self.doc.tempo.bar_beat_at(part.start + n.start);
        let numbers = format!(
            "{}   {}   {}   velocity {}",
            pitch::name(n.pitch),
            at,
            applause_edit::snap::label(n.len),
            (n.velocity * 127.0).round() as u8,
        );
        let numbers = match n.expression.mark.as_str() {
            "" => numbers,
            mark => format!("{numbers}\n“{mark}”"),
        };
        let numbers = match n.expression.channel {
            0 => numbers,
            channel => format!("{numbers}   channel {}", channel + 1),
        };
        let numbers = match self.describe_pitch(part, n) {
            Some(what) => format!("{numbers}\n{what}"),
            None => numbers,
        };
        let numbers = match phrase::describe(part, n) {
            Some(what) => format!("{numbers}\n{what}"),
            None => numbers,
        };
        let numbers = match self.more.keys.says(n.pitch) {
            Some(what) => format!("{numbers}\n{what}"),
            None => numbers,
        };
        // Which has no place in the harmony.
        if self.more.keys.switch(n.pitch).is_some() {
            return numbers;
        }
        let harmony = self.harmony.as_ref();
        match harmony.and_then(|h| h.describe(part.clip, part.start, n)) {
            Some(what) => format!("{numbers}\n{what}"),
            None => numbers,
        }
    }

    /// How long a note drawn from `from` to the snapped tick `now` is: at
    /// least one grid step, so a drag back over its own start still draws one.
    /// Off the grid it is as long as the drag, once there is one to see.
    fn drawn(&self, from: MusicalTime, now: MusicalTime) -> MusicalTime {
        let (long, step) = (now - from, draw_len(self.snap));
        let seen = HELD_W < self.view.x_of(now) - self.view.x_of(from);
        match self.snap.active() || !seen {
            true => long.max(step),
            false => long.max(SHORTEST),
        }
    }

    /// A note's rectangle, clamped to the canvas as the arrangement clamps
    /// clips: egui tessellates whatever coordinates it is handed.
    fn note_rect(
        &self,
        canvas: Rect,
        at: MusicalTime,
        len: MusicalTime,
        on: impl Into<Put>,
    ) -> Rect {
        let on = on.into();
        let x0 = canvas.min.x + self.view.x_of(at);
        let x1 = canvas.min.x + self.view.x_of(at + MusicalTime(len.0.max(0)));
        let y = canvas.min.y + self.state.pitch.y_of(on.key, canvas.height())
            - on.off() * self.state.pitch.key_h;
        Rect::from_min_max(
            pos2(x0.max(canvas.min.x - 1.0), y),
            pos2(
                x1.min(canvas.max.x + 1.0).max(x0 + 1.5),
                y + (self.state.pitch.key_h - 1.0).max(1.0),
            ),
        )
    }

    /// The rubber band, corner to corner exactly where the pointer went down
    /// and where it is now — in ticks and fractional pitch rather than in
    /// points, so it stays on the notes it covers while the view scrolls.
    fn band_rect(&self, canvas: Rect, t0: MusicalTime, p0: f32, t1: MusicalTime, p1: f32) -> Rect {
        let h = canvas.height();
        let (lo, hi) = (t0.min(t1), t0.max(t1));
        Rect::from_min_max(
            pos2(
                canvas.min.x + self.view.x_of(lo),
                canvas.min.y + self.state.pitch.y_of_f(p0.max(p1), h),
            ),
            pos2(
                canvas.min.x + self.view.x_of(hi),
                canvas.min.y + self.state.pitch.y_of_f(p0.min(p1), h),
            ),
        )
    }
}

/// Frame `from..to` in a time axis `w` points wide, as at least the Fit
/// preferences' minimum number of bars — what Fit and opening a clip in the
/// full roll do.
pub fn fit_time(
    view: &mut View,
    tempo: &applause_time::TempoMap,
    fit: crate::settings::RollFit,
    from: MusicalTime,
    to: MusicalTime,
    w: f32,
) {
    let least = tempo.ticks_per_bar(from).0 * fit.min_bars as i64;
    view.fit_range(from, MusicalTime(to.0.max(from.0 + least)), w);
}

/// One of the gutter's small buttons: painted, so it costs no layout, and
/// labelled for the accessibility tree, so a test or a QA script can find it
/// by what it says. Returns whether it was clicked.
fn chip(ui: &Ui, rect: Rect, id: egui::Id, label: &str, tip: &str) -> bool {
    chip_at(ui, rect, id, label, tip).clicked()
}

/// The same, for a chip that a menu hangs on.
fn chip_at(ui: &Ui, rect: Rect, id: egui::Id, label: &str, tip: &str) -> Response {
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_text(tip)
        .on_hover_cursor(CursorIcon::PointingHand);
    // A one-character chip ("−", "+") is named by what it does instead.
    let name = match label.chars().count() {
        1 => tip,
        _ => label,
    };
    crate::a11y::button(&resp, name);
    let p = ui.painter_at(rect);
    p.rect_filled(
        rect,
        2.0,
        if resp.hovered() {
            theme::row_focus()
        } else {
            theme::row()
        },
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.5),
        theme::text_dim(),
    );
    resp
}

/// A scrollbar's widget id, by track and axis, absolute so a test can find
/// it.
pub fn scroll_id(track: TrackId, axis: &str) -> egui::Id {
    crate::pane::id(("roll-scroll", track.get(), axis))
}

/// A gutter button's widget id, by track: `time-in`, `time-out`, `keys-in`,
/// `keys-out`, `fit`, `pop-out` or `back`.
pub fn zoom_id(track: TrackId, which: &str) -> egui::Id {
    crate::pane::id(("roll-zoom", track.get(), which))
}

/// A tool button's widget id, by track.
pub fn tool_id(track: TrackId, tool: Tool) -> egui::Id {
    crate::pane::id(("roll-tool", track.get(), tool.name()))
}

/// Grow or shrink the repeat tool's run to step `k`, the pointer at `aim`:
/// the steps between the press and `k` are kept (or painted, at `aim`, if
/// the hand moved faster than a step a frame), and any beyond it dropped.
fn extend_run(run: &mut Run, k: i64, aim: Aim) {
    let (lo, hi) = (k.min(0), k.max(0));
    run.retain(|(i, _)| (lo..=hi).contains(i));
    for i in lo..=hi {
        if !run.iter().any(|(j, _)| *j == i) {
            run.push((i, aim));
        }
    }
}

/// A tool's picture: drawn, since an emoji is a missing glyph here.
fn tool_icon(p: &egui::Painter, r: Rect, tool: Tool, ink: egui::Color32) {
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    match tool {
        Tool::Pencil => {
            p.line_segment([at(0.85, 0.1), at(0.3, 0.68)], Stroke::new(3.0, ink));
            p.add(egui::Shape::convex_polygon(
                vec![at(0.22, 0.62), at(0.36, 0.76), at(0.12, 0.9)],
                ink,
                Stroke::NONE,
            ));
        }
        Tool::Cursor => {
            p.add(egui::Shape::convex_polygon(
                vec![at(0.24, 0.02), at(0.76, 0.6), at(0.24, 0.78)],
                ink,
                Stroke::NONE,
            ));
            p.line_segment([at(0.42, 0.55), at(0.62, 0.98)], Stroke::new(2.5, ink));
        }
        Tool::Repeat => {
            for i in 0..3 {
                let x = 0.04 + i as f32 * 0.33;
                let y = 0.62 - i as f32 * 0.22;
                p.rect_filled(
                    Rect::from_min_max(at(x, y), at(x + 0.27, y + 0.2)),
                    1.0,
                    ink,
                );
            }
        }
        Tool::Knife => {
            p.add(egui::Shape::convex_polygon(
                vec![at(0.2, 0.8), at(0.85, 0.08), at(0.62, 0.62)],
                ink,
                Stroke::NONE,
            ));
            p.line_segment([at(0.2, 0.8), at(0.08, 0.95)], Stroke::new(2.5, ink));
        }
        // A note, and the line that leaves it for a higher one.
        Tool::Bend => {
            let bar = Rect::from_min_max(at(0.0, 0.72), at(1.0, 0.95));
            p.rect_filled(bar, 1.0, ink.gamma_multiply(0.6));
            let line = [(0.0, 0.83), (0.3, 0.8), (0.55, 0.5), (0.72, 0.2), (1.0, 0.12)];
            let line = line.map(|(x, y)| at(x, y)).to_vec();
            p.add(egui::Shape::line(line, Stroke::new(2.0, ink)));
        }
        // A wave.
        Tool::Modulation => {
            let wave = |k: i32| {
                let x = k as f32 / 16.0;
                at(x, 0.5 - 0.38 * (x * 2.0 * std::f32::consts::TAU).sin())
            };
            let line = (0..=16).map(wave).collect();
            p.add(egui::Shape::line(line, Stroke::new(2.0, ink)));
        }
    }
}

/// A menu of note lengths: the last one used, the grid, or a fixed length.
fn len_menu(ui: &mut Ui, id: egui::Id, len: &mut NoteLen, width: f32) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(len.name())
        .width(width)
        .show_ui(ui, |ui| {
            for l in [NoteLen::Last, NoteLen::Grid]
                .into_iter()
                .chain(NoteLen::FIXED.map(NoteLen::Ticks))
            {
                ui.selectable_value(len, l, l.name());
            }
        });
}

/// A track and its thumb, the thumb lighter while it is under the pointer or
/// being dragged.
fn paint_scrollbar(ui: &Ui, bar: Rect, thumb: Rect, id: egui::Id) {
    let p = ui.painter_at(bar);
    p.rect_filled(bar, 0.0, theme::void());
    let live = ui
        .ctx()
        .read_response(id)
        .is_some_and(|r| r.hovered() || r.dragged());
    p.rect_filled(
        thumb,
        3.0,
        if live {
            theme::lane_rest()
        } else {
            theme::grid_bar()
        },
    );
}

/// The length the next note gets when it is drawn with a click: the last one
/// drawn, resized or clicked, as in most rolls — a part of eighths is drawn
/// in eighths without setting anything.
fn last_len(ui: &Ui) -> Option<MusicalTime> {
    ui.data(|d| d.get_temp::<i64>(last_len_id()))
        .map(MusicalTime)
}

fn remember_len(ui: &Ui, len: MusicalTime) {
    ui.data_mut(|d| d.insert_temp(last_len_id(), len.0.max(SHORTEST.0)));
}

fn last_len_id() -> egui::Id {
    egui::Id::new("roll-last-length")
}

/// From where to where a note drawn from `x0` to `x1` is taken hold of.
fn held(x0: f32, x1: f32) -> (f32, f32) {
    let more = (HELD_W - (x1 - x0)).max(0.0) * 0.5;
    (x0 - more, x1 + more)
}

/// How long a note of the grid's length is: a beat with the grid off. Alt lets
/// go of where the lines are, and not of how far apart.
fn draw_len(snap: Snap) -> MusicalTime {
    match snap.on {
        true => snap.grid.max(SHORTEST),
        false => MusicalTime::BEAT,
    }
}

/// What the roll shows when it has nothing to edit.
fn hint(ui: &Ui, rect: Rect, text: &str) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, theme::void());
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(12.0),
        theme::text_dim(),
    );
}
