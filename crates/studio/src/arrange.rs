//! **The arrangement** — track headers, a ruler, and the timeline canvas.
//!
//! The surface the app is mostly looking at, and the one whose cost grows
//! with the document. Everything structural here follows from that.
//!
//! # It draws the window, not the project
//!
//! Every loop in this file is over the [`Rows`] on screen or filtered by
//! [`View::spans`]. `tests/perf.rs` keeps that true: it drives a fifty-track
//! fixture through a real [`egui::Context`] and fails if a frame is over
//! budget, or if a longer project emits more shapes for the same screenful.
//!
//! Two level-of-detail budgets on top:
//!
//! * **Text is skipped below `MIN_LABEL_W`.** A clip 12 points wide has room
//!   for no legible name, and laying out a galley only to clip it away is the
//!   most expensive thing this file could do per clip.
//! * **Note bodies are skipped below `MIN_NOTES_W`.** Above it, notes that
//!   fall on the same pixel of a key are drawn once, so that what a clip costs
//!   is bounded by how large it is.
//!
//! # Painting, not widgets
//!
//! The strips and clip bodies are drawn on an [`egui::Painter`] with
//! [`egui::Ui::interact`] for hit testing rather than composed from stock
//! widgets: fifty rows of `ui.horizontal(|ui| …)` with four buttons each is a
//! lot of layout state per frame for a strip whose layout never changes.
//!
//! # A continuous gesture previews and then commits
//!
//! Dragging a clip does **not** emit a command per frame. It draws a ghost
//! where the clip would land and emits one batch when the mouse comes up: one
//! undo entry, and one engine recompile, for a gesture that is finished.

mod links;
pub mod levels;
pub mod moments;
pub mod notes;
pub mod stretch;

use std::collections::{BTreeMap, BTreeSet};

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, Response, Sense, Stroke, Ui};

use applause_edit::action::Edit;
use applause_edit::actions::edit::{in_words, length, place};
use applause_edit::focus::{Focus, PianoTarget};
use applause_edit::ops::groups::Shown;
use applause_edit::ops::stretch::End;
use applause_edit::snap::SHORTEST;
use applause_edit::{ops, GridOf, Selection, Snap};
use applause_model::clip::{AudioClip, Clip, ClipCommand, StretchAlgo};
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, IdAlloc, LaneId, TrackId};
use applause_model::marker::{Marker, MarkerCommand};
use applause_model::takes::TakeCommand;
use applause_model::track::{Track, TrackKind};
use applause_model::transport::{Transient, TransientCommand, TransportCommand};
use applause_time::MusicalTime;

use crate::auto::{self, Lane, LANE_H};
use crate::chord_lane::{self, ChordLane};
use crate::clicks::Twice as _;
use crate::grid;
use crate::grids::{spot, Spot};
use links::Links;

use crate::hold::{self, Held, COPY, FREE};
use crate::growing::Recordings;
use crate::intent::Intent;
use crate::offer;
use crate::rename;
use crate::rows::{Band, Row, Rows};
use crate::settings::Tools;
use crate::sections_lane::{SectionsLane, SECTIONS_H};
use crate::tempo_lane::{TempoLane, BAR_NEAR, TEMPO_H};
use crate::theme;
use crate::view::{Ticks, View};

/// The ruler strip's height, in points.
pub const RULER_H: f32 = 22.0;

/// How much of a tall row its header takes: under that, where the notes of a track
/// are open, there is nothing more for it to say.
const HEADER_MOST: f32 = 132.0;

/// How wide the bar of a track's colour is, down the left of its header.
const COLOUR_BAR_W: f32 = 3.0;
/// How tall a track's line is at most on the row of the group it is folded into.
const FOLDED_H: f32 = 18.0;

/// An arrangement shorter than this has no chord lane and no sections.
const MIN_CHORDS_H: f32 = 200.0;
/// The same for the whole song's strip under the tracks.
const MIN_OVERVIEW_H: f32 = 360.0;

/// How far below the arrangement's top its rows begin: the ruler, and the
/// sections, tempo and chord lanes if they are shown.
pub const fn top_h(sections_lane: bool, tempo_lane: bool, chord_lane: bool) -> f32 {
    let sections = if sections_lane { SECTIONS_H } else { 0.0 };
    let tempo = if tempo_lane { TEMPO_H } else { 0.0 };
    let chords = if chord_lane { chord_lane::LANE_H } else { 0.0 };
    RULER_H + sections + tempo + chords
}
/// The track header column's width, in points, until it is dragged wider — see
/// [`crate::header`].
pub const HEADER_W: f32 = crate::header::NARROW;

/// A stashed take's widget id in a take row.
pub fn take_id(track: TrackId, clip: ClipId) -> egui::Id {
    crate::pane::id(("take-row", track.get(), clip.get()))
}

/// One strip chip's widget id — M, S, R, A or T, on a track header.
///
/// Absolute rather than derived from the enclosing `Ui`, for the reason
/// [`crate::rack::slot_id`] gives: `(track, index)` already names it uniquely,
/// so a test can find it in the composed window without reconstructing the
/// layout.
pub fn chip_id(track: TrackId, index: usize) -> egui::Id {
    crate::pane::id(("strip-chip", track.get(), index))
}

/// The "add a track" row under the last header, in points.
const ADD_ROW_H: f32 = 24.0;

/// The loop bar along the bottom of the ruler, in points.
const LOOP_BAR_H: f32 = 5.0;
/// How far either side of a loop bracket counts as grabbing it. A 1-point line
/// is a pixel-hunt; this makes the target 7 points wide.
const LOOP_GRIP: f32 = 3.5;
/// How far down the ruler a punch's flags reach, and may be taken hold of.
const PUNCH_H: f32 = 9.0;

/// Below this clip width, a name is not drawn.
const MIN_LABEL_W: f32 = 34.0;
/// Below this clip width, note bodies are not drawn.
const MIN_NOTES_W: f32 = 6.0;
/// Below this row height, note bodies are not drawn either.
const MIN_NOTES_H: f32 = 10.0;
/// The fewest semitones a clip is tall: a part of one or two notes is in the
/// middle of it, and a step up looks like a step.
const MIN_NOTES_SPAN: f32 = 11.0;
/// The same two rules for waveforms. Lower than the note thresholds: a smear of
/// audio still shows where the sound is.
const MIN_WAVE_W: f32 = 8.0;
const MIN_WAVE_H: f32 = 14.0;
/// How close to a clip's right edge counts as grabbing the edge.
///
/// Never more than a third of the clip, so a clip narrower than the grab zone
/// can still be moved rather than only resized.
const EDGE_W: f32 = 6.0;
/// How close to a fade's endpoint counts as grabbing its handle.
const FADE_GRIP: f32 = 7.0;
/// The strip along the top of a clip's face where the fade handles live, and
/// where they alone answer.
///
/// The two controls overlap in `x` — a fade-in handle at length zero sits
/// exactly on the gain slider — so the fades give up some `y`, a handle being a
/// point and the slider a range. Below this strip the whole left edge is the
/// slider's, so the *drawn* gain indicator (four fifths of the way up at unity)
/// is always the thing under the pointer.
const HANDLE_H: f32 = 10.0;
/// The height a clip's name takes from the top of it.
const LABEL_H: f32 = 13.0;
/// The width of the gain slider inside an audio clip's left edge. Capped at a
/// third of the clip like [`EDGE_W`], and for the same reason.
const GAIN_W: f32 = 10.0;
/// The strip down the left of an audio clip's face that is its left side, with
/// the gain slider next to it.
const SIDE_W: f32 = 4.0;
/// Below this width or this height, an audio clip is drawn and grabbed as a
/// plain block: no gain slider, no fade handles, only move and resize.
///
/// One threshold for both the drawing and the hit test (see [`has_mix`]). The
/// height is [`HANDLE_H`] plus enough slider to be worth aiming at.
const MIN_MIX_W: f32 = 30.0;
const MIN_MIX_H: f32 = 28.0;

/// The dB an audio clip's gain slider spans, bottom edge to top.
///
/// Deliberately not the fader's range or curve: this is a *trim* on one clip —
/// matching two takes, pulling a loud crash down — and most of that work is
/// within ±6 dB of unity, which would be a few points of throw on a fader's
/// curve. So it is linear in dB, not the square law of
/// [`AutomationTarget::travel`].
///
/// [`AutomationTarget::travel`]: applause_model::automation::AutomationTarget::travel
const GAIN_FLOOR: f32 = -24.0;
const GAIN_CEIL: f32 = 6.0;

/// Everything the arrangement reads. Borrowed, never owned: the surface is a
/// function of the session's state and this frontend's cursor.
pub struct Arrange<'a> {
    pub doc: &'a Document,
    /// The folder with the tracks that were saved for other songs.
    pub saved_tracks: Option<&'a std::path::Path>,
    /// The songs that were opened last, the latest first.
    pub recent: &'a [crate::settings::RecentProject],
    pub sel: &'a Selection,
    pub transient: &'a Transient,
    /// Where the song goes on from next, if it has been told.
    pub going: Option<applause_session::Going>,
    /// The tracks another one's solo is silencing.
    pub silenced: Vec<TrackId>,
    /// The timeline's grid. Alt lets go of it, whatever is dragged here, for as
    /// long as it is held.
    pub snap: Snap,
    /// The grid of the notes, for those that are open on a track.
    pub notes: Snap,
    /// The piano roll's tools, for the same.
    pub tools: &'a mut Tools,
    /// Mutable because pan and zoom are the view's own business: routing them
    /// through an intent would put a frame of latency on scrolling.
    pub view: &'a mut View,
    /// For the gestures that create something. A surface cannot reach the
    /// session's allocator, so the app lends it a copy and writes it back. An
    /// id minted by an abandoned gesture is simply burnt.
    pub ids: &'a mut IdAlloc,

    /// The tracks whose notes are open to be written on under their clips, and
    /// what is known of each this frame: see [`notes`].
    pub note_rows: &'a mut notes::Rows,
    pub written: Vec<notes::Written>,
    /// The tracks that share a drum kit with another.
    pub kits: &'a crate::kits::Signs,
    /// How a clip seen for the first time is framed.
    pub fit: crate::settings::RollFit,
    /// Which surface has the keyboard, so that open notes can say so.
    pub focus: Focus,
    /// Whether the knife is out: a click splits the clip under the pointer.
    pub knife: bool,
    /// Whether a drag picks out time wherever it begins, on a clip too.
    pub range: bool,
    /// Whether a recording that is stretched for the first time keeps its pitch.
    pub keep_pitch: bool,

    /// Which tracks are showing their automation lanes (window state, not the
    /// document's).
    pub open: &'a BTreeSet<TrackId>,
    /// The tracks that have rows, and those that are folded into another's.
    pub shown: &'a Shown,
    /// The lanes' own window state: the tool in hand, how tall each has been
    /// dragged, the gesture under way — see [`auto::State`].
    pub lanes: &'a mut auto::State,
    /// Which tracks are showing their stashed takes — see [`crate::takes`].
    pub takes_open: &'a BTreeSet<TrackId>,
    /// Whether the tempo lane is drawn under the ruler — see
    /// [`crate::tempo_lane`].
    pub tempo_lane: bool,
    /// Whether the song's sections are drawn there too — see
    /// [`crate::sections_lane`]. The markers are on the ruler otherwise.
    pub sections_lane: bool,
    /// The song's chords and key, as last heard, and whether their lane is
    /// drawn — see [`crate::chord_lane`].
    pub heard: &'a applause_edit::harmony::Analysis,
    pub chord_lane: bool,
    /// Lanes a live pass is recording right now, each with what it has
    /// taken down so far: their chips go hot and the ride is drawn as it is
    /// made.
    pub recording: &'a [(LaneId, &'a [(MusicalTime, f64)])],
    /// The clips being recorded right now — see [`crate::growing`].
    pub growing: &'a [applause_session::Growing],
    /// Waveform summaries of the session's audio, made when the audio arrived.
    pub waves: applause_session::Waveforms<'a>,
    /// The session's sample rate, which waveform summaries are counted in.
    pub rate: u32,

    /// A track name being typed in place. Shared with the mixer, which draws
    /// the same field on the same track — see [`crate::rename`].
    pub renaming: &'a mut crate::rename::Renaming,

    /// What a plugin calls the parameter each of its lanes drives, resolved by
    /// the app from `Session::params`. Missing for a lane whose plugin failed
    /// to load, when the header falls back to naming the index.
    pub param_names: &'a BTreeMap<LaneId, String>,

    /// Where each audio track records from, for the Input submenu of a
    /// track's right-click menu — `None` leaves it out. See
    /// [`crate::device::Inputs`].
    pub inputs: Option<crate::device::Inputs<'a>>,
    /// What there is to know of every track's plugins, for the instrument on
    /// its header and the rows of its menu.
    pub slots: crate::rack::Slots<'a>,
    /// The levels on the headers, and how wide the headers are.
    pub headers: crate::header::Headers<'a>,
    /// Whether there are clips to paste.
    pub can_paste: bool,
    /// Whether the whole song is drawn under the tracks, and what says that
    /// the document has changed — see [`crate::overview`].
    pub overview: Option<(u64, u64)>,
    /// Which clips have others linked to them. Worked out by the arrangement.
    pub links: Links,
    /// The moments of the recordings, if they are shown — see [`moments`].
    pub moments: moments::Moments,
    /// The volume lines of the recordings — see [`levels`].
    pub levels: levels::Lines,
}

/// What a right-click on the canvas landed on — see [`Arrange::clip_menu`].
#[derive(Clone, Copy, PartialEq, Debug)]
enum Under {
    Clip(TrackId, ClipId),
    /// An empty stretch of a track's row, at this (snapped) tick.
    Row(TrackId, MusicalTime),
    /// Nothing, in the stretch of time that is selected.
    Time,
    /// Under the last of the tracks.
    Nothing,
}

/// How many of the last songs an empty one lists.
const LAST_SONGS: usize = 6;

/// What an empty project's canvas says. Every line names something that is
/// really there: `the_welcome_names_only_what_exists` holds the quoted labels
/// and menu paths to the app.
pub const WELCOME: &[&str] = &[
    "“+ Add track” on the left adds one, and so does Track ▸ Add MIDI Track.",
    "A MIDI track plays through the instrument named on it: click that to open it, right-click to replace it.",
    "N on a track opens its notes right there: click to write. Double-click an empty row for a clip.",
    "Loops, on the far left, has bass lines, chords and beats to begin with.",
    "File ▸ Import Audio Files… brings in recordings, and files can be dropped here.",
    "Ctrl+P finds everything else.",
];

/// What the pointer went down on, held in egui's temp memory for the duration
/// of a drag: it is this widget's state and dies with the gesture.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Grab {
    /// Nothing. Present because egui's temp store wants a `Default`.
    #[default]
    None,
    /// Moving the selection, from the tick and the track row first grabbed:
    /// along the timeline, and onto other tracks of the same kind.
    /// With `linked`, a copy it leaves behind goes on having the same notes.
    Move { from: MusicalTime, row: usize, linked: bool },
    /// Dragging one side of a clip, which was at `was` — and with it the same
    /// side of every selected clip, if it is one of them.
    Resize {
        track: TrackId,
        clip: ClipId,
        left: bool,
        was: MusicalTime,
        /// The right side pulls repeats out of the clip, and leaves it as long
        /// as it is.
        again: bool,
    },
    /// Dragging a grip of an audio clip: the end that is held, and how far to the
    /// right of the pointer it was when it was taken hold of, in points.
    Stretch { clip: ClipId, end: End, off: f32 },
    /// Dragging a moment of a clip's recording, at so many seconds of it, and how far to
    /// the right of the pointer it was.
    Moment { track: TrackId, clip: ClipId, at: f64, off: f32 },
    /// Drawing a point of a clip's volume line — see [`levels`].
    Level { track: TrackId, clip: ClipId, hand: levels::InHand },
    /// A rubber band from an empty spot, from the track it started in.
    Band { tick: MusicalTime, track: usize },

    // The three that edit an audio clip's *mix* rather than its place on the
    // timeline. None carries the value it is changing: the document is not
    // written until the gesture ends, so the value at the press can still be
    // read from it.
    /// Dragging one end of a clip's fade.
    Fade {
        track: TrackId,
        clip: ClipId,
        side: Side,
    },
    /// Dragging a clip's gain slider.
    Gain { track: TrackId, clip: ClipId },
    /// Dragging a clip's body with Ctrl: the source slides under a window that
    /// stays where it is. `from` is the tick pressed, which is what the slip is
    /// measured against.
    Slip {
        track: TrackId,
        clip: ClipId,
        from: MusicalTime,
    },
}

/// The body of a clip, as it was when it was pressed: what a drag of it is made
/// from, whichever way it is dragged.
#[derive(Clone, Copy)]
struct Body {
    track: TrackId,
    clip: ClipId,
    from: MusicalTime,
    row: usize,
}

impl Body {
    fn grab(self, slip: bool, linked: bool) -> Grab {
        let Body {
            track,
            clip,
            from,
            row,
        } = self;
        match slip {
            true => Grab::Slip { track, clip, from },
            false => Grab::Move { from, row, linked },
        }
    }
}

/// Which end of a clip a fade belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    In,
    Out,
}

/// Which part of a clip's face the pointer is on.
///
/// The zones overlap — a fade-out handle at length zero sits on the resize
/// edge, and a fade-in handle at length zero sits on the gain slider — so the
/// order they are tested in *is* the design. [`part_at`] is where it lives.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Body,
    /// One of its two sides: `true` is the left.
    Edge(bool),
    /// The grip beside one of its sides — see [`stretch`].
    Stretch(End),
    Fade(Side),
    Gain,
    /// A moment of its recording, at so many seconds of it, heard so far along the canvas
    /// — see [`moments`].
    Moment(f64, f32),
    /// Its volume line, or a point of it — see [`levels`].
    Level(levels::InHand),
}

impl Arrange<'_> {
    /// The names of the tracks that the selected recordings can be put together with.
    fn leads(&self) -> Vec<String> {
        let all = ops::stretch::Together::of(&ops::clips::of(self.doc, self.sel));
        let leads = all.map_or(Vec::new(), |all| ops::tighten::leads(self.doc, all.clips()));
        let mut names: Vec<String> = Vec::new();
        for name in leads.into_iter().filter_map(|id| self.doc.track(id)).map(|t| &t.name) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }
}

impl<'a> Arrange<'a> {
    /// The strip a row belongs to. Of the *document*, so that what is changed
    /// here can be changed while looking at it.
    fn strip(&self, row: Row) -> &'a Track {
        crate::rows::strip(self.doc, row)
    }

    /// Where a clip drawn at `at` goes: the bar that is in, or what is free of it
    /// between the clips that are there.
    fn free_bar(&self, track: &Track, at: MusicalTime) -> (MusicalTime, MusicalTime) {
        let tempo = &self.doc.tempo;
        let at = at.at_least_zero();
        let bar = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
        let ends = track.clips.iter().map(|c| c.start + c.len).filter(|e| *e <= at);
        let starts = track.clips.iter().map(|c| c.start).filter(|s| *s > at);
        let start = ends.fold(bar, MusicalTime::max);
        (start, starts.fold(tempo.next_bar(at), MusicalTime::min) - start)
    }
}

impl<'a> Arrange<'a> {
    pub fn show(mut self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        self.snap.suspended = free(ui);
        self.links = Links::of(self.doc, self.sel);
        let full = ui.available_rect_before_wrap();
        // Squeezed between the mixer and the split pane, the tracks need the
        // room more; the pane has the chords under its own ruler.
        self.chord_lane &= full.height() >= MIN_CHORDS_H;
        self.sections_lane &= full.height() >= MIN_CHORDS_H;
        // The song's strip is the first to go: it is another view of what the
        // rows are.
        let whole = full;
        let overview = (self.overview)
            .filter(|_| full.height() >= MIN_OVERVIEW_H && !self.doc.tracks.is_empty());
        let full = match overview {
            Some(_) => full.with_max_y(full.max.y - crate::overview::OVERVIEW_H),
            None => full,
        };
        let top = top_h(self.sections_lane, self.tempo_lane, self.chord_lane);
        let header_w = crate::header::width(*self.headers.width, full.width());
        if full.width() <= header_w || full.height() <= top {
            return out;
        }
        ui.allocate_rect(whole, Sense::hover());

        let ruler = Rect::from_min_max(
            pos2(full.min.x + header_w, full.min.y),
            pos2(full.max.x, full.min.y + RULER_H),
        );
        let parts = Rect::from_min_max(
            pos2(ruler.min.x, ruler.max.y),
            pos2(full.max.x, full.min.y + top_h(self.sections_lane, false, false)),
        );
        let tempo = Rect::from_min_max(
            pos2(ruler.min.x, parts.max.y),
            pos2(full.max.x, full.min.y + top_h(self.sections_lane, self.tempo_lane, false)),
        );
        let chords = Rect::from_min_max(
            pos2(ruler.min.x, tempo.max.y),
            pos2(full.max.x, full.min.y + top),
        );
        let headers = Rect::from_min_max(
            pos2(full.min.x, full.min.y + top),
            pos2(full.min.x + header_w, full.max.y),
        );
        let canvas = Rect::from_min_max(pos2(ruler.min.x, full.min.y + top), full.max);

        // The lane tools, beside the ruler and over the headers, while there
        // is a lane on show to use them on.
        let lanes_shown =
            (self.doc.strips()).any(|t| self.open.contains(&t.id) && !t.lanes.is_empty());
        if lanes_shown {
            let strip = Rect::from_min_max(
                pos2(full.min.x + 6.0, full.min.y + 2.0),
                pos2(full.min.x + header_w - 8.0, full.min.y + RULER_H - 2.0),
            );
            auto::tools(ui, strip, self.lanes, "arrange");
        }
        let names = Rect::from_min_max(
            pos2(full.min.x, ruler.max.y),
            pos2(ruler.min.x - 1.0, full.min.y + top),
        );
        if names.height() > 1.0 {
            out.extend(self.names_menu(ui, names));
        }
        out.extend(self.evenness(ui, ruler));

        // Before the rows are laid out, because a vertical zoom changes how
        // tall they are, and laying out first would show the zoom a frame late.
        let content = self.rows(0.0, 0.0).content_h();
        self.navigate_headers(ui, headers, content);
        if let Some(lane) = self.lanes.sought.take() {
            self.scroll_to_lane(lane, canvas.height(), content);
        }
        if let Some(track) = self.lanes.sought_track.take() {
            self.scroll_to_track(track, canvas.height(), content);
        }
        self.show_opened(canvas.height(), content);

        spot(ui, GridOf::Timeline, Spot::Canvas(canvas));
        let vis = self.view.visible(canvas.width());
        let rows = self.rows(self.view.scroll_y, canvas.height());
        let lines = grid::lines(&self.doc.tempo, &vis, self.view);

        // Input first, so this frame's pan and zoom are painted this frame.
        //
        // Everything the pointer does inside a track's open notes, an automation
        // lane or a take row belongs to that surface, including the wheel;
        // otherwise one notch would scroll the tracks and the pitches at once.
        let resp = ui.interact(
            canvas,
            ui.id().with("arrange-canvas"),
            Sense::click_and_drag(),
        );
        // Asked of the *pointer*, not of `resp`: a sub-surface registers its
        // own interaction on top of the same pixels, so on a click inside one
        // this response has no position at all, and the arrangement would take
        // the click as its own. (egui resolves overlap from the previous
        // frame's layout, which is wrong on the frame a lane first appears.)
        let pointer = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
        let theirs = pointer.is_some_and(|p| {
            (rows.at(p.y - canvas.min.y))
                .is_some_and(|b| !b.row.is_track() && canvas.x_range().contains(p.x))
        });
        // A drag that began on the canvas is the canvas's wherever it goes: over
        // a lane it would otherwise be let go of unseen, and forgotten.
        let theirs = theirs && !resp.dragged() && !resp.drag_stopped();
        let rolling = pointer.is_some_and(|p| {
            canvas.contains(p) && rows.at(p.y - canvas.min.y).is_some_and(|b| b.row.is_notes())
        });
        // Only a roll has a wheel of its own.
        if !theirs || !rolling && ui.rect_contains_pointer(canvas) {
            self.navigate(ui, &resp, canvas, rows.content_h());
            self.scroll_at_the_edge(ui, &resp, canvas, rows.content_h());
        }

        // What the gesture in flight proposes, asked once and answered to both
        // the painter and the commit below — see [`Proposed`].
        self.turn(ui);
        let live = self.proposed(ui, &resp, canvas, &rows);
        let placing = self.placing(ui, &resp, canvas, &rows);
        let going = self.stretching(ui, &resp, canvas);
        let going = going.as_ref();
        let moment = self.carrying_moment(ui, &resp, canvas);
        self.show_carried(moment.as_ref());
        let drawing = self.drawing_level(ui, &resp, canvas, &rows);
        self.show_drawing(drawing.as_ref());

        self.paint_canvas(ui, canvas, &vis, &rows, &lines, live, placing, going);
        self.paint_quiet(ui, canvas, &rows);
        let over = self.over(ui, canvas, &rows).filter(|_| !theirs);
        out.extend(self.stretch_marks(ui, canvas, &rows, &vis, over, placing, going));
        out.extend(self.lanes(ui, canvas, &rows, &vis));
        out.extend(self.take_rows(ui, canvas, &rows, &vis));
        if !theirs {
            if let Some(going) = &moment {
                out.extend(self.carry_moment(ui, &resp, canvas, going));
            }
            if let Some(going) = &drawing {
                out.extend(self.draw_level(ui, &resp, canvas, going));
            }
            out.extend(self.gestures(ui, &resp, canvas, &rows, live, going));
            if let Some(calm) = self.calm(&resp, canvas, &rows) {
                crate::calm::here(ui, calm);
            }
        }
        // Its menu stays open wherever the pointer goes.
        out.extend(self.clip_menu(ui, &resp, canvas, &rows));
        // A press on the ruler, a lane or a take is a press in the arrangement:
        // the next Delete is about what is there.
        let pressed = ui.input(|i| i.pointer.any_pressed());
        let ours = pointer.filter(|p| pressed && !rolling && (canvas.contains(*p) || ruler.union(parts).contains(*p)));
        let on_top = |p| ui.ctx().layer_id_at(p) == Some(ui.layer_id());
        if self.focus != Focus::Arrange && ours.is_some_and(on_top) {
            out.push(Intent::cursor(Edit::Focus(Focus::Arrange)));
        }
        crate::calm::here(ui, headers);
        if self.doc.tracks.is_empty() {
            out.extend(self.welcome(ui, canvas));
        }
        out.extend(self.paint_headers(ui, headers, &rows));
        // After the headers, since their keys are in that column.
        out.extend(self.open_notes(ui, headers.union(canvas), canvas.min.x, &rows, content));
        crate::header::edge(ui, headers, full.width(), self.headers.width);
        out.extend(self.drops(ui, canvas, headers, &rows));
        out.extend(self.loop_drops(ui, canvas, &rows));
        out.extend(self.paint_ruler(ui, ruler, &lines));
        if let Some(version) = overview {
            let strip = Rect::from_min_max(pos2(canvas.min.x, canvas.max.y + 2.0), whole.max);
            let gutter = Rect::from_min_max(pos2(whole.min.x, strip.min.y), strip.left_bottom());
            out.extend(crate::overview::buttons(ui, gutter));
            out.extend(
                crate::overview::Overview {
                    doc: self.doc,
                    view: self.view,
                    playhead: self.transient.playhead,
                    width: canvas.width(),
                    version,
                }
                .show(ui, strip),
            );
        }
        if self.tempo_lane {
            self.lane_name(ui, tempo, "Tempo");
            out.extend(
                TempoLane {
                    map: &self.doc.tempo,
                    view: self.view,
                    snap: self.snap,
                    playhead: self.transient.playhead,
                    recording: self.transient.playing && self.transient.recording,
                }
                .show(ui, tempo),
            );
        }
        if self.chord_lane {
            ui.painter().text(
                pos2(
                    chords.min.x - 8.0,
                    chords.max.y - chord_lane::CHORDS_H * 0.5,
                ),
                Align2::RIGHT_CENTER,
                "Chords",
                FontId::proportional(10.0),
                theme::text_dim(),
            );
            out.extend(
                ChordLane {
                    doc: self.doc,
                    heard: self.heard,
                    view: self.view,
                    playhead: self.transient.playhead,
                    id: ui.id().with("chord-lane"),
                }
                .show(ui, chords),
            );
        }
        // Over the other lanes, for what is carried along it.
        if self.sections_lane {
            self.lane_name(ui, parts, "Sections");
            if crate::sections_lane::carried(ui) {
                let by = crate::edge::push(ui, canvas).x;
                self.view.pan(by);
                if by != 0.0 {
                    ui.ctx().request_repaint();
                }
            }
            out.extend(
                SectionsLane {
                    doc: self.doc,
                    sel: self.sel,
                    view: self.view,
                    snap: self.snap,
                    playhead: self.transient.playhead,
                    told: self.going,
                    rate: self.counted(),
                }
                .show(ui, parts, canvas, self.ids),
            );
        }
        out
    }

    fn lane_name(&self, ui: &Ui, lane: Rect, name: &str) {
        ui.painter().text(
            pos2(lane.min.x - 8.0, lane.center().y),
            Align2::RIGHT_CENTER,
            name,
            FontId::proportional(10.0),
            theme::text_dim(),
        );
    }

    // -- dropping from the sidebar ----------------------------------------

    /// Something from the sidebar dragged over the arrangement: light up the
    /// track it would land on — and the time, on the canvas — or the space
    /// under the tracks where a new one would go; and on release, say so.
    ///
    /// Only a target that [`sidebar::accepts`](crate::sidebar::accepts) the
    /// payload lights up, and only one that lights up takes it, so what the
    /// eye is shown is what the drop does.
    fn drops(&self, ui: &Ui, canvas: Rect, headers: Rect, rows: &Rows) -> Vec<Intent> {
        use crate::sidebar::{accepts, Onto};
        let mut out = Vec::new();
        let Some(what) = crate::sidebar::dragging(ui.ctx()) else {
            return out;
        };
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else {
            return out;
        };
        let area = canvas.union(headers);
        if !area.contains(p) || crate::drops::covered(ui, p) {
            return out;
        }
        let y = p.y - canvas.min.y;
        let at = canvas
            .contains(p)
            .then(|| self.snap.floor(self.view.tick_at(p.x - canvas.min.x)));
        let bottom = rows.content_h() - self.view.scroll_y;
        let (onto, kind, lit) = match rows.at(y) {
            Some(band) => {
                let t = self.strip(band.row);
                // The track's own row and its lanes light up together: a drop
                // on a lane is a drop on its track.
                let first = rows
                    .bands()
                    .iter()
                    .find(|b| b.row.track() == band.row.track())
                    .map_or(band.top, |b| b.top);
                let last = rows
                    .bands()
                    .iter()
                    .rev()
                    .find(|b| b.row.track() == band.row.track())
                    .map_or(band.bottom(), |b| b.bottom());
                let lit = Rect::from_min_max(
                    pos2(area.min.x, canvas.min.y + first),
                    pos2(area.max.x, canvas.min.y + last),
                );
                (Onto::Track { track: t.id, at }, Some(t.kind), lit)
            }
            None if y >= bottom => {
                let lit =
                    Rect::from_min_max(pos2(area.min.x, canvas.min.y + bottom.max(0.0)), area.max);
                (Onto::NewTrack { at }, None, lit)
            }
            None => return out,
        };
        if !accepts(&what, kind) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
            return out;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
        let p_ = ui.painter_at(area);
        p_.rect_filled(lit, 2.0, theme::selected().gamma_multiply(0.12));
        p_.rect_stroke(
            lit.shrink(1.0),
            2.0,
            Stroke::new(1.5, theme::selected()),
            egui::StrokeKind::Inside,
        );
        if let Some(at) = at {
            hold::say(ui, canvas, &[FREE]);
            let x = canvas.min.x + self.view.x_of(at);
            p_.line_segment(
                [pos2(x, lit.min.y), pos2(x, lit.max.y)],
                Stroke::new(2.0, theme::selected()),
            );
        }
        if matches!(onto, Onto::NewTrack { .. }) {
            p_.text(
                lit.center(),
                Align2::CENTER_CENTER,
                "New track",
                FontId::proportional(12.0),
                theme::selected(),
            );
        }
        if let Some(what) = crate::sidebar::released(ui.ctx()) {
            out.push(Intent::Drop { what, onto });
        }
        out
    }

    /// A loop out of the looper over the arrangement: the clip it would be, and
    /// that clip when it is let go. See [`crate::looper::carry`].
    fn loop_drops(&self, ui: &Ui, canvas: Rect, rows: &Rows) -> Vec<Intent> {
        use crate::looper::carry;
        let Some(what) = carry::dragging(ui.ctx()) else {
            return Vec::new();
        };
        let over = ui.input(|i| i.pointer.latest_pos());
        let Some(p) = over.filter(|p| canvas.contains(*p)) else {
            return Vec::new();
        };
        let band = rows.at(p.y - canvas.min.y);
        let of = band.map(|b| (b, self.strip(b.row)));
        let kind = match what.audio {
            true => TrackKind::Audio,
            false => TrackKind::Midi,
        };
        let Some((band, t)) = of.filter(|(_, t)| t.kind == kind) else {
            ui.ctx().set_cursor_icon(CursorIcon::NoDrop);
            return Vec::new();
        };
        ui.ctx().set_cursor_icon(CursorIcon::Copy);
        // A single layer is picked up with Alt, which is not about the grid then.
        let mut snap = self.snap;
        if what.layer.is_some() {
            snap.suspended = false;
        } else {
            hold::say(ui, canvas, &[FREE]);
        }
        let at = snap.floor(self.view.tick_at(p.x - canvas.min.x));
        let (y0, y1) = body_span(band.top, band.h);
        let x = |at: MusicalTime| canvas.min.x + self.view.x_of(at);
        let ghost = Rect::from_min_max(
            pos2(x(at), canvas.min.y + y0),
            pos2(x(at + what.len), canvas.min.y + y1),
        );
        let p = ui.painter_at(canvas);
        let body = theme::clip_body(t.colour, what.audio, false);
        p.rect_filled(ghost, 2.0, body.gamma_multiply(0.5));
        let edge = Stroke::new(1.5, theme::selected());
        p.rect_stroke(ghost, 2.0, edge, egui::StrokeKind::Inside);
        match carry::released(ui.ctx()) {
            Some(what) => vec![applause_session::LoopAsk::Put {
                track: what.track,
                slot: what.slot,
                layer: what.layer,
                onto: Some(t.id),
                at,
                laps: 1,
            }
            .into()],
            None => Vec::new(),
        }
    }

    /// The slot of the looper that the clips being moved are over, and what
    /// letting them go there means.
    fn over_a_slot(&self, ui: &Ui) -> Option<Intent> {
        let (rect, track, slot) = crate::looper::carry::under(ui.ctx())?;
        let picked = ops::clips::of(self.doc, self.sel);
        let first = picked.first()?.track;
        let alone = picked.iter().all(|r| r.track == first);
        let kind = |t| self.doc.track(t).map(|t| t.kind);
        // One track's clips are a loop there; several tracks' are a scene.
        if alone && kind(first) != kind(track) {
            ui.ctx().set_cursor_icon(CursorIcon::NoDrop);
            return None;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Copy);
        let says = match alone {
            true => "Loop this".to_string(),
            false => format!("Loop these as scene {}", slot + 1),
        };
        crate::looper::carry::light(ui.ctx(), rect, &says);
        let clips = picked.iter().map(|r| (r.track, r.id)).collect();
        let to = Some((track, slot));
        Some(applause_session::LoopAsk::Send { clips, to }.into())
    }

    // -- automation lanes --------------------------------------------------

    // -- take rows -----------------------------------------------------------

    /// Every take row on screen: each stashed take drawn where it sits on the
    /// timeline, dimmed because it is not what is heard. Clicking one makes it
    /// the take that is heard; its menu can also delete it.
    fn take_rows(&mut self, ui: &mut Ui, canvas: Rect, rows: &Rows, vis: &Ticks) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(canvas);
        let columns = self.columns(canvas);
        for b in rows.bands() {
            let Row::Take { row, .. } = b.row else {
                continue;
            };
            let t = self.strip(b.row);
            let (y0, y1) = body_span(b.top, b.h);
            let body = Rect::from_min_size(
                pos2(canvas.min.x, canvas.min.y + y0),
                vec2(canvas.width(), y1 - y0),
            );
            let mut swiped = None;
            let all = crate::takes::in_row(t, row);
            for (take, live) in all.iter().copied() {
                if !self.view.spans(vis, take.start(), take.len()) {
                    continue;
                }
                let r = self.clip_rect(canvas, body, take.start(), take.len());
                let resp = ui
                    .interact(r, take_id(t.id, take.id()), Sense::click_and_drag())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let resp = match resp.dragged() {
                    true => resp,
                    false if live => resp.on_hover_text("this is the take that is heard"),
                    false => resp.on_hover_text(
                        "click to hear this take instead, or drag over the part of it to hear",
                    ),
                };
                crate::a11y::button(&resp, format!("Take {} of {}", row + 1, t.name));
                let audio = matches!(take, crate::takes::Alternate::Audio(_));
                let fill = match live {
                    true => theme::clip_body(t.colour, audio, false),
                    false => theme::clip_body(None, audio, true),
                };
                self.paint_body(&p, r, fill, resp.hovered());
                match take {
                    crate::takes::Alternate::Audio(c) => {
                        if r.width() >= MIN_WAVE_W && r.height() >= MIN_WAVE_H {
                            if let Some(peaks) = self.waves.of(&c.source) {
                                let offset = self.doc.offset_at(self.rate, c.offset_samples);
                                let loud = Loud::of(&Mix::of(c), c.levels.clone());
                                paint_wave(&p, r, &columns, c, offset, peaks, &loud, theme::wave());
                            }
                        }
                    }
                    crate::takes::Alternate::Midi(c) => {
                        if r.height() >= MIN_NOTES_H && !c.notes.is_empty() {
                            paint_notes(&p, r, canvas, c, self.view);
                        }
                    }
                }
                if take.comp().is_none() {
                    continue;
                }
                swiped = swiped.or(resp.dragged().then_some(false)).or(resp.drag_stopped().then_some(true));
                if live {
                    continue;
                }
                let mut chosen = resp.clicked();
                resp.context_menu(|ui| {
                    if ui.button("Use This Take").clicked() {
                        chosen = true;
                        ui.close();
                    }
                    if ui.button("Delete Take").clicked() {
                        out.push(Intent::Command(vec![TakeCommand::Delete {
                            track: t.id,
                            take: take.id(),
                        }
                        .into()]));
                        ui.close();
                    }
                });
                if chosen {
                    let rate = self.doc.rate(self.rate);
                    let cmds = ops::takes::choose(self.doc, t.id, take.id(), self.ids, rate);
                    out.push(Intent::Command(cmds));
                }
            }
            if let Some(done) = swiped {
                out.extend(self.swipe(ui, canvas, body, t, &all, done));
            }
        }
        out
    }

    /// The name of a row of takes: pressed, that take is heard all along the track.
    fn take_header(&mut self, ui: &mut Ui, r: Rect, t: &Track, row: usize) -> Vec<Intent> {
        let all = crate::takes::in_row(t, row);
        let whole = all.iter().all(|(_, live)| *live);
        let id = ui.id().with(("take-header", t.id, row));
        let resp = ui.interact(r, id, Sense::click());
        crate::a11y::button(&resp, format!("Hear take {} of {}", row + 1, t.name));
        let p = ui.painter();
        p.rect_filled(r, 2.0, theme::lane());
        if resp.hovered() {
            p.rect_filled(r, 2.0, theme::text().gamma_multiply(0.07));
        }
        p.text(
            r.left_center() + vec2(14.0, 0.0),
            Align2::LEFT_CENTER,
            format!("take {}", row + 1),
            FontId::proportional(11.0),
            if whole { theme::text() } else { theme::text_dim() },
        );
        let says = match whole {
            true => "this is the take that is heard",
            false => "click to hear this take wherever there is one of it",
        };
        if !resp.on_hover_text(says).clicked() || whole {
            return Vec::new();
        }
        let (Some(from), Some(to)) = (
            all.iter().map(|(a, _)| a.start()).min(),
            all.iter().map(|(a, _)| a.start() + a.len()).max(),
        ) else {
            return Vec::new();
        };
        let takes: Vec<_> = all.iter().filter(|(_, live)| !live).map(|(a, _)| a.id()).collect();
        let rate = self.doc.rate(self.rate);
        let cmds = ops::takes::choose_part(self.doc, t.id, &takes, (from, to), self.ids, rate);
        match cmds.is_empty() {
            true => Vec::new(),
            false => vec![Intent::Command(cmds)],
        }
    }

    /// A drag along a row of takes: what it goes over is what is heard there from
    /// then on, so that the best of several is put together a phrase at a time.
    fn swipe(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        body: Rect,
        t: &Track,
        row: &[(crate::takes::Alternate, bool)],
        done: bool,
    ) -> Vec<Intent> {
        let (from, at) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
        let key = ui.id().with("take-swipe");
        // The origin is gone by the frame the button is let go of.
        let from = match from {
            Some(p) => {
                let tick = self.view.tick_at(p.x - canvas.min.x).0;
                ui.data_mut(|d| *d.get_temp_mut_or(key, tick))
            }
            None => match ui.data(|d| d.get_temp(key)) {
                Some(tick) => tick,
                None => return Vec::new(),
            },
        };
        let Some(at) = at else {
            return Vec::new();
        };
        let to = self.view.tick_at(at.x - canvas.min.x);
        let (from, to) = self.stretch_of(MusicalTime(from), to, free(ui));
        // Inside what there is of it.
        let over = |s: MusicalTime, e: MusicalTime| s < to && e > from;
        let parts: Vec<_> = (row.iter())
            .filter(|(a, _)| over(a.start(), a.start() + a.len()))
            .collect();
        let ends = (
            parts.iter().map(|(a, _)| a.start()).min(),
            parts.iter().map(|(a, _)| a.start() + a.len()).max(),
        );
        let (Some(first), Some(last)) = ends else {
            return Vec::new();
        };
        let (from, to) = (from.max(first), to.min(last));
        if done {
            ui.data_mut(|d| d.remove_temp::<i64>(key));
            if crate::keys::abandoned(ui.ctx()) {
                return Vec::new();
            }
            let takes: Vec<_> = parts.iter().filter(|(_, live)| !live).map(|(a, _)| a.id()).collect();
            let rate = self.doc.rate(self.rate);
            let cmds = ops::takes::choose_part(self.doc, t.id, &takes, (from, to), self.ids, rate);
            return match cmds.is_empty() {
                true => Vec::new(),
                false => vec![Intent::Command(cmds)],
            };
        }
        hold::say(ui, canvas, &[FREE]);
        let p = ui.painter_at(canvas);
        let r = self.clip_rect(canvas, body, from, to - from);
        p.rect_filled(r, 2.0, theme::selected().gamma_multiply(0.3));
        p.rect_stroke(r, 2.0, Stroke::new(1.5, theme::selected()), egui::StrokeKind::Inside);
        let words = format!("hear {}", in_words(&self.doc.tempo, (from, to)));
        crate::beside::show(ui, canvas, at, &words);
        Vec::new()
    }

    /// Every lane band on screen, each drawn by [`Lane`].
    fn lanes(&mut self, ui: &mut Ui, canvas: Rect, rows: &Rows, vis: &Ticks) -> Vec<Intent> {
        let mut out = Vec::new();
        for b in rows.bands() {
            let Row::Lane { lane, .. } = b.row else {
                continue;
            };
            let t = self.strip(b.row);
            let Some(l) = t.lanes.get(lane) else { continue };
            let rect = Rect::from_min_max(
                pos2(canvas.min.x, canvas.min.y + b.top),
                pos2(canvas.max.x, canvas.min.y + b.bottom()),
            )
            .intersect(canvas);
            out.extend(
                Lane {
                    doc: self.doc,
                    sel: self.sel,
                    snap: self.snap,
                    view: self.view,
                    track: t.id,
                    lane: l,
                    recording: (self.recording.iter())
                        .find(|(id, _)| *id == l.id)
                        .map(|(_, take)| *take),
                    playhead: self.transient.playhead,
                    state: self.lanes,
                }
                .show(ui, rect, vis),
            );
        }
        out
    }

    /// The rows of this frame, from `scroll` down.
    fn rows(&self, scroll: f32, height: f32) -> Rows {
        Rows::of(
            self.doc,
            self.shown,
            self.open,
            self.takes_open,
            |t| self.note_rows.get(&t).map(|n| n.h),
            self.view.row_h,
            LANE_H,
            &self.lanes.heights,
            scroll,
            height,
        )
    }

    // -- gestures ----------------------------------------------------------

    /// Click, drag, resize, rubber-band and draw, in the one place that knows
    /// where the clips are on screen.
    fn gestures(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        rows: &Rows,
        live: Option<Proposed>,
        going: Option<&stretch::Going>,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = grab_key(ui);
        let local = |p: egui::Pos2| (p.x - canvas.min.x, p.y - canvas.min.y);

        // The split roll and the timeline are live at the same time. Whichever
        // one the pointer acts in owns the next generic edit verb.
        if (resp.clicked() || resp.secondary_clicked() || resp.drag_started())
            && self.focus != Focus::Arrange
        {
            out.push(Intent::cursor(Edit::Focus(Focus::Arrange)));
        }

        // The knife takes the pointer over from every gesture below. Its own
        // gesture is a click, so this returns before any drag is set up.
        if self.knife {
            return self.cut(ui, resp, canvas, rows, out);
        }

        // A hover says what the press will do.
        if let Some(p) = resp.hover_pos().filter(|_| self.range) {
            let (_, y) = local(p);
            if rows.track_at(y).is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            }
        } else if let Some(p) = resp.hover_pos() {
            let (x, y) = local(p);
            let hit = self.at(rows, x, y);
            match hit.map(|h| h.part) {
                Some(Part::Stretch(_)) => {
                    let h = hit.filter(|_| !resp.dragged());
                    h.iter().for_each(|h| self.over_a_grip(ui, resp, h.track, h.clip));
                }
                Some(Part::Edge(_) | Part::Fade(_) | Part::Moment(..)) => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                }
                Some(Part::Gain) => ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical),
                Some(Part::Level(_)) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
                // Ctrl over the body of a recording is a slip, the one gesture
                // with no handle, so only the cursor can announce it.
                Some(Part::Body) if self.slipping(ui) && self.recorded_at(rows, x, y) => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                }
                _ => {}
            }
        }

        if resp.drag_started_by(egui::PointerButton::Primary) {
            // Where the button went down, not where the pointer is now: egui
            // only declares a drag once the pointer has moved past a threshold.
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                let (x, y) = local(p);
                let tick = self.view.tick_at(x);
                // Only the body selects what it grabbed, because moving acts on
                // the selection. The others name the one clip they edit, so a
                // fade dragged on one clip leaves the selection alone.
                let grab = match self.at(rows, x, y).filter(|_| !self.range) {
                    Some(h) => match h.part {
                        Part::Edge(left) => Grab::Resize {
                            track: h.track,
                            clip: h.clip,
                            left,
                            was: match left {
                                true => h.start,
                                false => h.start + h.len,
                            },
                            again: !left && ui.input(|i| i.modifiers.command),
                        },
                        Part::Stretch(end) => {
                            let at = match end {
                                End::Left => h.start,
                                End::Right => h.start + h.len,
                            };
                            let off = self.view.x_of(at) - x;
                            Grab::Stretch { clip: h.clip, end, off }
                        }
                        Part::Fade(side) => Grab::Fade {
                            track: h.track,
                            clip: h.clip,
                            side,
                        },
                        Part::Gain => Grab::Gain {
                            track: h.track,
                            clip: h.clip,
                        },
                        Part::Moment(at, there) => {
                            let (track, clip, off) = (h.track, h.clip, there - x);
                            Grab::Moment { track, clip, at, off }
                        }
                        Part::Level(hand) => {
                            Grab::Level { track: h.track, clip: h.clip, hand }
                        }
                        Part::Body => {
                            // Grabbing an unselected clip selects it first, so
                            // a drag moves what is under the pointer.
                            if !self.sel.clips().contains(h.clip) {
                                let mut sel = self.sel.clone();
                                sel.select_clip(h.track, h.clip);
                                out.push(Intent::cursor(Edit::Selection(sel)));
                            }
                            let row = rows.nearest_track(y).unwrap_or(0);
                            let body = Body {
                                track: h.track,
                                clip: h.clip,
                                from: tick,
                                row,
                            };
                            ui.data_mut(|d| d.insert_temp(key.with("body"), body));
                            body.grab(self.slips(ui, body), false)
                        }
                    },
                    None => Grab::Band {
                        tick,
                        track: rows.nearest_track(y).unwrap_or(0),
                    },
                };
                ui.data_mut(|d| d.insert_temp(key, grab));
            }
        }

        self.lanes.carried.clear();
        if resp.drag_stopped() && crate::keys::abandoned(ui.ctx()) {
            ui.data_mut(|d| d.remove_temp::<Grab>(key));
            return out;
        }
        let grab: Grab = ui.data(|d| d.get_temp(key)).unwrap_or_default();
        let Some(grab) = (grab != Grab::None).then_some(grab) else {
            // No gesture in flight: the discrete verbs are the whole story.
            out.extend(self.clicks(ui, resp, canvas, rows));
            return out;
        };

        let Some(p) = resp.interact_pointer_pos() else {
            ui.data_mut(|d| d.remove_temp::<Grab>(key));
            return out;
        };
        if let Grab::Stretch { .. } = grab {
            if resp.drag_stopped() {
                ui.data_mut(|d| d.remove_temp::<Grab>(key));
            }
            out.extend(going.into_iter().flat_map(|g| self.stretch_on(ui, resp, canvas, g)));
            return out;
        }
        // What it does is done by [`moments`], or by [`levels`].
        if let Grab::Moment { .. } | Grab::Level { .. } = grab {
            if resp.drag_stopped() {
                ui.data_mut(|d| d.remove_temp::<Grab>(key));
            }
            return out;
        }
        let (x, y) = local(p);
        // The rubber band's moving edge, unsnapped: a band only asks what it
        // touched, and a snapped one would jump in grid steps on one side.
        let raw = self.view.tick_at(x);

        let moving = matches!(grab, Grab::Move { .. });
        if moving && crate::looper::carry::under(ui.ctx()).is_some() {
            let send = self.over_a_slot(ui);
            if resp.drag_stopped() {
                ui.data_mut(|d| d.remove_temp::<Grab>(key));
                out.extend(send);
            }
            return out;
        }

        if resp.dragged() {
            hold::say(ui, canvas, self.holds(ui, grab));
            self.preview(ui, canvas, rows, grab, raw, y);
            let going = self.place(
                grab,
                x,
                y,
                (ui.input(|i| i.modifiers.shift), free(ui)),
                rows,
            );
            if let Some(words) = going.and_then(|g| self.said(grab, g)) {
                crate::beside::show(ui, canvas, p, &words);
            }
        }
        // Shift makes a move a copy, and says so while the drag is on.
        let copy = ui.input(|i| i.modifiers.shift);
        // While automation follows clips, the lanes show where theirs will
        // be, as the clips do.
        if resp.dragged() && self.lanes.follow && moving {
            if let Some(Placing::Move { delta, shift, copy, .. }) =
                self.place(grab, x, y, (copy, free(ui)), rows)
            {
                self.lanes.carried = self.carried(delta, shift, copy);
            }
        }
        if copy && matches!(grab, Grab::Move { .. }) && resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Copy);
        }
        if resp.drag_stopped() {
            ui.data_mut(|d| d.remove_temp::<Grab>(key));
            let placing = self.place(grab, x, y, (copy, free(ui)), rows);
            out.extend(self.commit(rows, grab, live, placing, raw, y, (copy, free(ui))));
        }
        out
    }

    /// **What right-clicking the canvas offers**: on a clip, the verbs for it;
    /// on an empty stretch of a MIDI track, a clip there.
    ///
    /// Every row is a registry verb acting on the selection, so the menu, the
    /// menu bar and the keys cannot disagree about what "mute" does to a clip.
    /// A clip outside the selection is selected first, so the menu always
    /// means at least the clip it was opened on — as a track's own menu does.
    ///
    /// Until this existed a right-click on a clip did nothing at all, and the
    /// only way to find out that a double-click on an empty row draws a clip
    /// was to try one.
    fn clip_menu(&mut self, ui: &Ui, resp: &Response, canvas: Rect, rows: &Rows) -> Vec<Intent> {
        let mut out = Vec::new();
        if self.knife {
            return out;
        }
        let key = ui.id().with("canvas-menu");
        // What the button went down on is remembered, because the menu is
        // drawn on later frames, with the pointer somewhere else.
        if resp.secondary_clicked() {
            let under = resp.interact_pointer_pos().and_then(|p| {
                let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
                match self.at(rows, x, y) {
                    Some(h) => Some(Under::Clip(h.track, h.clip)),
                    None if rows.at(y).is_none() && y >= 0.0 => Some(Under::Nothing),
                    None => {
                        let band = rows.at(y).filter(|b| b.row.is_track())?;
                        let t = self.strip(band.row);
                        match t.kind {
                            TrackKind::Midi | TrackKind::Audio => {
                                Some(Under::Row(t.id, self.snap.floor(self.view.tick_at(x))))
                            }
                            _ => self
                                .in_stretch(t.id, self.view.tick_at(x))
                                .then_some(Under::Time),
                        }
                    }
                }
            });
            // Whether it was in the selected stretch, for the rows about that.
            let timed = resp.interact_pointer_pos().is_some_and(|p| {
                let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
                let track = rows.track_at(y).map(|t| self.strip(Row::Track(t)).id);
                let kept = match under {
                    Some(Under::Clip(_, clip)) => self.range || self.sel.clips().contains(clip),
                    _ => true,
                };
                kept && track.is_some_and(|t| self.in_stretch(t, self.view.tick_at(x)))
            });
            // `None` too: a right-click on nothing forgets the last one.
            ui.data_mut(|d| d.insert_temp(key, under));
            ui.data_mut(|d| d.insert_temp(key.with("timed"), timed));
            if let Some(Under::Clip(track, clip)) = under {
                if !self.sel.clips().contains(clip) {
                    let mut sel = self.sel.clone();
                    sel.select_clip(track, clip);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
            }
        }
        let Some(under) = ui.data(|d| d.get_temp::<Option<Under>>(key)).flatten() else {
            return out;
        };
        let timed = ui.data(|d| d.get_temp(key.with("timed"))).unwrap_or(false);
        let mut asked = Vec::new();
        resp.context_menu(|ui| {
            match under {
                Under::Time => {}
                Under::Nothing => {
                    ui.small("New track");
                    self.new_tracks(ui, &mut out);
                    ui.separator();
                    let (_, all) =
                        crate::transport::staying_under("Show on the Timeline").ui(ui, offer::shows);
                    out.extend(all.into_iter().flat_map(|i| i.inner).map(Intent::act));
                }
                Under::Clip(track, clip) => {
                    let t = self.doc.track(track);
                    let midi = t.is_some_and(|t| t.clips.iter().any(|c| c.id == clip));
                    if midi && offer::row_on(ui, "Edit Notes Here", "view.toggle-inline") {
                        out.push(Intent::act("view.toggle-inline"));
                    }
                    if midi && offer::row(ui, "Open in Piano Roll", "view.open-piano") {
                        out.push(Intent::cursor(Edit::Focus(Focus::Piano(PianoTarget {
                            track,
                            clip,
                        }))));
                        out.push(Intent::act("view.open-piano"));
                    }
                    let mut row = |ui: &mut Ui, label: &str, verb: &'static str| {
                        if offer::row_on(ui, label, verb) {
                            out.push(Intent::act(verb));
                        }
                    };
                    let made = t.and_then(|t| t.clips.iter().find(|c| c.id == clip));
                    if let Some(made) = made.and_then(|c| c.made.as_ref()) {
                        row(ui, "Edit Loop…", "view.edit-loop");
                        let drums = applause_edit::loops::Chair::Drums;
                        if made.recipe.chairs().iter().any(|c| *c != drums) {
                            row(ui, "Follow the Chords Again", "loop.follow-chords");
                        }
                        ui.separator();
                    }
                    row(ui, "Split at Playhead", "clip.split-at-playhead");
                    row(ui, "Glue Clips", "clip.merge-selected");
                    row(ui, "Duplicate", "edit.duplicate");
                    row(ui, "Repeat to the End", "clip.repeat-to-end");
                    row(ui, "Make Variations…", "clip.vary");
                    if midi {
                        row(ui, "Duplicate as Linked", "clip.duplicate-linked");
                        if !self.doc.linked(clip).is_empty() {
                            row(ui, "Select Linked Clips", "clip.select-linked");
                            row(ui, "Unlink", "clip.unlink");
                        }
                    }
                    ui.separator();
                    row(ui, "Cut", "edit.cut");
                    row(ui, "Copy", "edit.copy");
                    ui.separator();
                    row(ui, "Send to the Looper", "looper.send");
                    // Named for what it will do to the clip the menu is on.
                    let muted = t.is_some_and(|t| {
                        t.clips.iter().any(|c| c.id == clip && c.muted)
                            || t.audio_clips.iter().any(|c| c.id == clip && c.muted)
                    });
                    let mute = match muted {
                        true => "Unmute",
                        false => "Mute",
                    };
                    row(ui, mute, "clip.toggle-mute-selected");
                    row(ui, "Rename…", "clip.rename-selected");
                    row(ui, "Export as a File…", "project.export-sounds");
                    if midi {
                        row(ui, "Save as MIDI Snippet…", "clip.save-snippet");
                        row(ui, "Copy the Groove", "clip.copy-groove");
                        row(ui, "Play It in the Copied Groove", "clip.give-groove");
                    }
                    let (mut resampled, mut hits, mut line_up) = (None, false, None);
                    let mut lines = false;
                    if !midi {
                        row(ui, "Reverse", "clip.toggle-reverse-selected");
                        row(ui, "Songs in a Row…", "section.songs-in-a-row");
                        ui.menu_button("Level", |ui| {
                            row(ui, "Set Gain…", "clip.set-gain-selected");
                            row(ui, "Normalise…", "clip.normalise-selected");
                            row(ui, "Even Out Loudness", "clip.even-out-selected");
                            ui.separator();
                            row(ui, "Even Out Inside…", "clip.ride-levels");
                            row(ui, "Clear the Volume Line", "clip.clear-levels");
                            ui.separator();
                            let mut on = self.levels.on;
                            lines = ui.checkbox(&mut on, "Show Volume Lines, to Draw Them").clicked();
                            if lines {
                                ui.close();
                            }
                        });
                        row(ui, "Crossfade", "clip.crossfade-selected");
                        ui.menu_button("Silence and Noise", |ui| {
                            row(ui, "Cut Out Silence…", "clip.cut-silence-selected");
                            row(ui, "Shorten Pauses…", "clip.shorten-pauses");
                            row(ui, "Take Out Steady Noise", "clip.remove-noise");
                        });
                        ui.menu_button("Turn Into", |ui| {
                            row(ui, "Voice, Drums, Bass and Other", "clip.take-apart");
                            ui.separator();
                            row(ui, "Notes of Its Melody", "clip.melody-to-notes");
                            row(ui, "Notes of Its Drums", "clip.drums-to-notes");
                            row(ui, "Slices, Played by Notes", "clip.chop");
                            row(ui, "A Sampler", "clip.to-sampler");
                        });
                        ui.menu_button("Pitch", |ui| {
                            row(ui, "Correct the Pitch of a Voice", "clip.tune-voice");
                            row(ui, "Hold the Notes Steady…", "clip.steady-voice");
                            row(ui, "As It Was Sung", "clip.as-sung");
                            ui.separator();
                            row(ui, "Show the Notes, to Move Them", "view.open-piano");
                        });
                        ui.menu_button("Timing", |ui| {
                            row(ui, "Tighten to the Beats", "clip.tighten-beats");
                            row(ui, "Tighten to Eighths", "clip.tighten-eighths");
                            row(ui, "Tighten to Eighth Triplets", "clip.tighten-triplets");
                            row(ui, "Tighten to Sixteenths", "clip.tighten-sixteenths");
                            ui.separator();
                            row(ui, "Half as Tight", "clip.loosen");
                            row(ui, "As It Was Played", "clip.as-played");
                            ui.separator();
                            line_up = ui
                                .menu_button("Line Up With", |ui| {
                                    let leads = self.leads();
                                    if leads.is_empty() {
                                        ui.weak("No other track has a recording here");
                                    }
                                    let named = leads.into_iter().find(|name| ui.button(name).clicked());
                                    named.inspect(|_| ui.close())
                                })
                                .inner
                                .flatten();
                            ui.separator();
                            row(ui, "Copy the Groove", "clip.copy-groove");
                            row(ui, "Play It in the Copied Groove", "clip.give-groove");
                            ui.separator();
                            let mut on = self.moments.on;
                            hits = ui.checkbox(&mut on, "Show the Hits, to Move Them").clicked();
                            if hits {
                                ui.close();
                            }
                        });
                        ui.menu_button("Stretch", |ui| {
                            self.stretch_rows(ui, track, clip, &mut asked)
                        });
                        let its = t.and_then(|t| t.audio_clips.iter().find(|c| c.id == clip));
                        let of = |c| {
                            crate::choices::of_clip(ui, c, (self.doc.resampling, self.keep_pitch))
                        };
                        resampled = its.and_then(of);
                        row(ui, "Find Sounds Like This", "clip.sounds-like-this");
                    }
                    ui.separator();
                    row(ui, "Delete", "edit.delete");
                    out.extend(resampled.map(Intent::act));
                    let with = |name| Intent::act_with("clip.line-up", applause_edit::action::Value::Text(name));
                    out.extend(line_up.map(with));
                    out.extend(hits.then(|| Intent::act("view.toggle-timing")));
                    out.extend(lines.then(|| Intent::act("view.toggle-levels")));
                }
                Under::Row(track, start) => {
                    let midi = (self.doc.track(track)).is_some_and(|t| t.kind == TrackKind::Midi);
                    if midi && ui.button("Add MIDI Clip Here").clicked() {
                        let clip = self.ids.clip();
                        let mut sel = self.sel.clone();
                        sel.select_clip(track, clip);
                        out.push(Intent::Command(vec![ClipCommand::AddMidi {
                            track,
                            clip,
                            start,
                            len: self.doc.tempo.ticks_per_bar(start),
                        }
                        .into()]));
                        out.push(Intent::cursor(Edit::Selection(sel)));
                        ui.close();
                    }
                    let mut on = |act: Intent| {
                        let mut sel = Selection::new();
                        sel.select_track(track);
                        out.push(Intent::cursor(Edit::Selection(sel)));
                        out.push(act);
                    };
                    if offer::row_if(ui, self.can_paste, "Paste Here", "clip.paste-at-bar", NO_CLIPS) {
                        let bar = applause_edit::actions::clip::bar_number(&self.doc.tempo, start);
                        on(Intent::act_with(
                            "clip.paste-at-bar",
                            applause_edit::action::Value::Number(bar),
                        ));
                    }
                    if offer::row_if(ui, self.can_paste, "Paste at Playhead", "edit.paste", NO_CLIPS) {
                        on(Intent::act("edit.paste"));
                    }
                    if !midi && offer::row(ui, "Import Audio Files…", "clip.import-wav") {
                        on(Intent::act("clip.import-wav"));
                    }
                    let all = "Select All Clips on Track";
                    if offer::row(ui, all, "edit.select-track-clips") {
                        on(Intent::act("edit.select-track-clips"));
                    }
                }
            }
            if timed && self.sel.span().is_some() {
                if under != Under::Time {
                    ui.separator();
                }
                self.time_rows(ui, &mut out);
            }
        });
        out.extend(asked);
        out
    }

    /// Whether this point of this track is in the selected stretch of time.
    fn in_stretch(&self, track: TrackId, at: MusicalTime) -> bool {
        let tracks = self.sel.tracks();
        self.sel.span().is_some_and(|(a, b)| a <= at && at < b)
            && (tracks.is_empty() || tracks.contains(track))
    }

    /// An empty project says how to stop being one. Drawn over the grid, in
    /// the canvas a new user is already looking at: the two controls that add
    /// a track are a small "+" each, and nothing else on screen is a next step.
    /// Under it are the last songs, for whoever came to go on with one.
    fn welcome(&self, ui: &Ui, canvas: Rect) -> Option<Intent> {
        let p = ui.painter_at(canvas);
        let at = pos2(canvas.min.x + 28.0, canvas.min.y + 26.0);
        p.text(
            at,
            Align2::LEFT_TOP,
            "No tracks yet",
            FontId::proportional(16.0),
            theme::text(),
        );
        let mut y = at.y + 28.0;
        for line in WELCOME {
            p.text(
                pos2(at.x, y),
                Align2::LEFT_TOP,
                *line,
                FontId::proportional(12.5),
                theme::text_dim(),
            );
            y += 20.0;
        }
        if self.recent.is_empty() {
            return None;
        }
        let small = FontId::proportional(12.5);
        y += 12.0;
        p.text(pos2(at.x, y), Align2::LEFT_TOP, "Go on with", small.clone(), theme::text());
        let mut open = None;
        for r in self.recent.iter().take(LAST_SONGS) {
            y += 20.0;
            let name = r.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let text = p.layout_no_wrap(name.clone(), small.clone(), theme::text_dim());
            let rect = Rect::from_min_size(pos2(at.x, y), text.size()).expand2(vec2(5.0, 2.0));
            if !canvas.contains_rect(rect) {
                break;
            }
            let resp = ui.interact(rect, crate::pane::id(("go-on-with", &r.path)), Sense::click());
            crate::a11y::button(&resp, format!("Go on with {name}"));
            let colour = match resp.hovered() {
                true => {
                    p.rect_filled(rect, 3.0, theme::selected().gamma_multiply(0.3));
                    theme::text()
                }
                false => theme::text_dim(),
            };
            p.galley_with_override_text_color(pos2(at.x, y), text, colour);
            if resp.on_hover_text(r.path.display().to_string()).clicked() {
                let path = applause_edit::action::Value::Text(r.path.to_string_lossy().into_owned());
                open = Some(Intent::act_with("project.open", path));
            }
        }
        open
    }

    /// Everything that is a press rather than a drag.
    fn clicks(&mut self, ui: &Ui, resp: &Response, canvas: Rect, rows: &Rows) -> Vec<Intent> {
        // Which track the pointer is over, for a verb asked for by key with
        // no track selected (see `under_pointer`).
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
            let over = (canvas.min.y..canvas.max.y).contains(&p.y) && p.x < canvas.max.x;
            if let Some(t) = rows.track_at(p.y - canvas.min.y).filter(|_| over) {
                let t = self.strip(Row::Track(t)).id;
                self.lanes.under = Some((t, ui.input(|i| i.time)));
            }
        }
        let mut out = Vec::new();
        let Some(p) = resp.interact_pointer_pos() else {
            return out;
        };
        let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);

        if resp.twice() {
            // Double-clicking a MIDI clip opens it in the roll, through the
            // same `view.open-piano` verb the menu and the palette use.
            if let Some(h) = self.at(rows, x, y) {
                if let Part::Stretch(end) = h.part {
                    return self.own_speed(h.clip, end);
                }
                if let Part::Level(hand) = h.part {
                    return self.point_or_none(h.track, h.clip, hand);
                }
                if self.moments.on && matches!(h.part, Part::Body | Part::Moment(..)) {
                    let held = self.hold_or_let_go(h.track, h.clip, x);
                    if !held.is_empty() {
                        return held;
                    }
                }
                let midi = self
                    .doc
                    .track(h.track)
                    .is_some_and(|t| t.clips.iter().any(|c| c.id == h.clip));
                if !midi && self.audio(h.track, h.clip).is_some() {
                    // And a recording opens there for the notes that are sung in it.
                    let mut sel = self.sel.clone();
                    sel.select_clip(h.track, h.clip);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                    out.push(Intent::act("view.open-piano"));
                }
                if midi {
                    let mut sel = self.sel.clone();
                    sel.select_clip(h.track, h.clip);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                    out.push(Intent::cursor(Edit::Focus(Focus::Piano(PianoTarget {
                        track: h.track,
                        clip: h.clip,
                    }))));
                    out.push(Intent::act("view.open-piano"));
                }
                return out;
            }
            // Draw a clip, where there is not one already, on a MIDI track
            // (an audio clip needs a file).
            if let Some(row) = rows.at(y).filter(|b| b.row.is_track()) {
                let t = self.strip(row.row);
                if t.kind == TrackKind::Midi {
                    out.extend(self.new_clip(t, self.view.tick_at(x)));
                }
            }
            return out;
        }

        // A click with the tool for time puts the playhead there.
        if resp.clicked() && self.range {
            let mut sel = Selection::new();
            if let Some(track) = rows.track_at(y) {
                sel.select_track(self.strip(Row::Track(track)).id);
            }
            out.push(Intent::cursor(Edit::Selection(sel)));
            let at = self.view.tick_at(x).max(MusicalTime::ZERO);
            out.push(Intent::Live(TransientCommand::Locate { at }));
            return out;
        }

        if resp.clicked() {
            let mut sel = self.sel.clone();
            let (additive, run) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
            use ops::reach;
            match self.at(rows, x, y) {
                Some(h) if run => sel = reach::clips(self.doc, &sel, (h.track, h.clip), additive),
                None if run => match rows.track_at(y) {
                    Some(t) => {
                        let to = self.strip(Row::Track(t)).id;
                        sel = reach::tracks(self.shown.order(), &sel, to, additive);
                    }
                    None => return out,
                },
                Some(h) if additive => sel.toggle_clip(h.track, h.clip),
                // A grip is for all that is selected with its clip, and a click on it
                // may be the first of two.
                Some(h) if matches!(h.part, Part::Stretch(_)) && sel.clips().contains(h.clip) => {
                    return out
                }
                Some(h) => sel.select_clip(h.track, h.clip),
                // Clicking nothing clears the selection but keeps the track,
                // so the next "add clip" still knows where to put one.
                None if !additive => {
                    sel = Selection::new();
                    if let Some(track) = rows.track_at(y) {
                        sel.select_track(self.strip(Row::Track(track)).id);
                    }
                }
                None => return out,
            }
            out.push(Intent::cursor(Edit::Selection(sel)));
        }
        out
    }

    /// The ghost drawn while a gesture is in flight. Nothing here touches the
    /// document.
    fn preview(&self, ui: &Ui, canvas: Rect, rows: &Rows, grab: Grab, raw: MusicalTime, y: f32) {
        let p = ui.painter_at(canvas);
        match grab {
            Grab::None => {}
            // Drawn as themselves, where they are going — see
            // [`Arrange::paint_moving`].
            Grab::Move { .. } | Grab::Resize { .. } => {}
            Grab::Band { tick, track } => {
                let here = rows.nearest_track(y).unwrap_or(track);
                let (t0, t1) = (tick.min(raw), tick.max(raw));
                let (top, bottom) = self.track_span(rows, track.min(here), track.max(here));
                let rect = Rect::from_min_max(
                    pos2(canvas.min.x + self.view.x_of(t0), canvas.min.y + top),
                    pos2(canvas.min.x + self.view.x_of(t1), canvas.min.y + bottom),
                )
                .intersect(canvas);
                p.rect_filled(rect, 0.0, theme::loop_region());
                p.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(1.0, theme::selected()),
                    egui::StrokeKind::Inside,
                );
                // The time that will be selected, which is on the grid when
                // the band is not.
                let (from, to) = self.stretch_of(tick, raw, free(ui));
                if to > from {
                    for at in [from, to] {
                        let x = (canvas.min.x + self.view.x_of(at)).round();
                        let line = Stroke::new(1.0, theme::selected().gamma_multiply(0.6));
                        p.line_segment([pos2(x, canvas.min.y), pos2(x, canvas.max.y)], line);
                    }
                    let words = in_words(&self.doc.tempo, (from, to));
                    // On a plate at the foot, clear of the clips' names.
                    let g = p.layout_no_wrap(words, FontId::proportional(11.0), theme::text());
                    let at = pos2(rect.min.x + 4.0, rect.max.y - g.size().y - 5.0);
                    let plate = Rect::from_min_size(at, g.size()).expand2(vec2(3.0, 1.0));
                    p.rect_filled(plate, 2.0, theme::void());
                    p.galley(at, g, theme::text());
                }
            }
            // The three mix gestures have no ghost: the clip itself is drawn
            // from the [`Proposed`] mix (see [`Arrange::paint_clips`]).
            Grab::Fade { .. } | Grab::Gain { .. } | Grab::Slip { .. } => {}
            Grab::Stretch { .. } | Grab::Moment { .. } | Grab::Level { .. } => {}
        }
    }

    /// The stretch of time a rubber band between two ticks picks out: its ends
    /// on the grid, or where they are with Alt held.
    fn stretch_of(&self, a: MusicalTime, b: MusicalTime, free: bool) -> (MusicalTime, MusicalTime) {
        let mut snap = self.snap;
        snap.suspended |= free;
        let zero = MusicalTime::ZERO;
        (
            snap.nearest(a.min(b)).max(zero),
            snap.nearest(a.max(b)).max(zero),
        )
    }

    /// The selected stretch of time, on the tracks it was dragged over (on all
    /// of them, when none is selected): a wash under the clips.
    fn paint_stretch(&self, p: &egui::Painter, canvas: Rect, rows: &Rows) {
        let Some((from, to)) = self.sel.span() else {
            return;
        };
        let x = |t| canvas.min.x + self.view.x_of(t);
        let (x0, x1) = (x(from).max(canvas.min.x), x(to).min(canvas.max.x));
        if x1 <= x0 {
            return;
        }
        let tracks = self.sel.tracks();
        for b in rows.bands() {
            if tracks.is_empty() || tracks.contains(self.strip(b.row).id) {
                let y = canvas.min.y + b.top;
                let r = Rect::from_min_max(pos2(x0, y), pos2(x1, y + b.h));
                p.rect_filled(r, 0.0, theme::selected().gamma_multiply(0.14));
            }
        }
    }

    /// Its two ends, over the clips, from the top of `rect` to the bottom.
    fn stretch_ends(&self, p: &egui::Painter, rect: Rect) {
        for at in self.sel.span().into_iter().flat_map(|(a, b)| [a, b]) {
            let x = (rect.min.x + self.view.x_of(at)).round();
            if rect.x_range().contains(x) {
                let line = Stroke::new(1.0, theme::selected().gamma_multiply(0.6));
                p.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], line);
            }
        }
    }

    /// The menu rows about a stretch of time, under a line that says which: the
    /// one selected, or else the loop.
    fn time_rows(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let picked = self.sel.span();
        let Some(span) = picked.or(self.doc.loop_region) else {
            return;
        };
        let what = match picked {
            Some(_) => "Selected",
            None => "Loop",
        };
        ui.weak(format!("{what}: {}", in_words(&self.doc.tempo, span)));
        for (label, verb, both) in [
            ("Loop the Selection", "transport.loop-selection", false),
            ("Zoom to Selection", "view.zoom-selection", false),
            ("Split at the Selection's Ends", "edit.split-at-ends", false),
            ("Repeat Time", "edit.repeat-time", true),
            ("Insert Silence", "edit.insert-silence", true),
            ("Delete Time", "edit.delete-time", true),
            ("Delete Time on These Tracks", "edit.delete-time-here", false),
            ("Clear It on These Tracks", "edit.clear-time", false),
        ] {
            if (both || picked.is_some()) && offer::row(ui, label, verb) {
                out.push(Intent::act(verb));
            }
        }
    }

    /// The one batch a finished gesture emits.
    #[allow(clippy::too_many_arguments)]
    fn commit(
        &mut self,
        rows: &Rows,
        grab: Grab,
        live: Option<Proposed>,
        placing: Option<Placing>,
        raw: MusicalTime,
        y: f32,
        (copy, free): (bool, bool),
    ) -> Vec<Intent> {
        match grab {
            // A stretch is done by `stretch_on`.
            Grab::None | Grab::Stretch { .. } | Grab::Moment { .. } | Grab::Level { .. } => Vec::new(),
            // Whatever was being drawn is what lands. The three share one
            // commit because they share one value, [`Mix`].
            Grab::Fade { .. } | Grab::Gain { .. } | Grab::Slip { .. } => {
                live.map(|l| self.mixed(l)).unwrap_or_default()
            }
            Grab::Move { .. } => {
                let Some(Placing::Move { delta, shift, linked, .. }) = placing else {
                    return Vec::new();
                };
                if delta.0 == 0 && shift == 0 {
                    return Vec::new();
                }
                // `ops` owns the clamp at bar 1 and the per-clip resolution;
                // this only knows how far the mouse went.
                let sel = ops::clips::of(self.doc, self.sel);
                if linked {
                    let by = (ops::clips::travel(&sel, delta), shift);
                    let (cmds, made) = ops::links::duplicate(self.doc, &sel, by, self.ids);
                    return held(cmds, made);
                }
                if shift != 0 {
                    return self.move_across(&sel, delta, shift, copy);
                }
                if !copy {
                    let mut out = vec![Intent::Command(ops::clips::move_by(&sel, delta))];
                    // The stretch they were picked out with goes with them.
                    if self.sel.span().is_some() {
                        let mut held = self.sel.clone();
                        held.carry_span(ops::clips::travel(&sel, delta));
                        out.push(Intent::cursor(Edit::Selection(held)));
                    }
                    return out;
                }
                // A copy where they would have gone, and the copy held after,
                // as Duplicate does.
                let (cmds, created) = ops::clips::duplicate(self.doc, &sel, delta, self.ids);
                let mut held = Selection::new();
                for (r, id) in sel.iter().zip(&created) {
                    held.add_clip(r.track, *id);
                }
                vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(held))]
            }
            Grab::Resize { again: true, .. } => {
                let Some(Placing::Repeat { clip, to, linked }) = placing else {
                    return Vec::new();
                };
                let (sel, by) = self.repeated(clip, to);
                let (cmds, made) = ops::links::repeats(self.doc, &sel, by, linked, self.ids);
                held(cmds, made)
            }
            Grab::Resize { clip, left, .. } => {
                let Some(Placing::Resize {
                    delta, all, least, ..
                }) = placing
                else {
                    return Vec::new();
                };
                let sel = match all {
                    true => ops::clips::of(self.doc, self.sel),
                    false => ops::clips::find(self.doc, clip).into_iter().collect(),
                };
                let tempo = &self.doc.tempo;
                match ops::clips::drag_side(&sel, left, delta, least, tempo, self.counted()) {
                    cmds if cmds.is_empty() => Vec::new(),
                    cmds => vec![Intent::Command(cmds)],
                }
            }
            Grab::Band { tick, track } => {
                let here = rows.nearest_track(y).unwrap_or(track);
                let (r0, r1) = (track.min(here), track.max(here));
                let (t0, t1) = (tick.min(raw), tick.max(raw));

                // With Shift, besides what is selected.
                let mut sel = match copy {
                    true => self.sel.clone(),
                    false => Selection::new(),
                };
                // Over a folded group, everything in it.
                let inside = |id| {
                    let row = self.doc.tracks.iter().position(|t| t.id == self.shown.stands(id));
                    row.is_some_and(|row| (r0..=r1).contains(&row))
                };
                for t in self.doc.tracks.iter().filter(|t| inside(t.id)) {
                    sel.add_track(t.id);
                    let touches = |start: MusicalTime, len: MusicalTime| {
                        start.0 < t1.0 && start.0 + len.0 > t0.0
                    };
                    // With the tool for it, the time is meant and not what is in it.
                    if self.range {
                        continue;
                    }
                    for c in t.clips.iter().filter(|c| touches(c.start, c.len)) {
                        sel.add_clip(t.id, c.id);
                    }
                    for c in t.audio_clips.iter().filter(|c| touches(c.start, c.len)) {
                        sel.add_clip(t.id, c.id);
                    }
                }
                // And the time it went over, to the grid: with Shift, from the
                // earliest of what is picked out to the latest.
                let (from, to) = self.stretch_of(tick, raw, free);
                let (from, to) = match self.sel.span().filter(|_| copy) {
                    Some((a, b)) if to > from => (a.min(from), b.max(to)),
                    Some(was) => was,
                    None => (from, to),
                };
                sel.set_span(Some((from, to)));
                vec![Intent::cursor(Edit::Selection(sel))]
            }
        }
    }

    /// The commands a finished mix gesture leaves behind: the proposal, diffed
    /// against the document rather than chosen by gesture, so a fade drag can
    /// never emit a `SetAudioOffset`.
    fn mixed(&self, l: Proposed) -> Vec<Intent> {
        let Some(c) = self.audio(l.track, l.clip) else {
            return Vec::new();
        };
        let was = Mix::of(c);
        let mut cmds = Vec::new();
        if (l.mix.gain_db, l.mix.fade_in, l.mix.fade_out)
            != (was.gain_db, was.fade_in, was.fade_out)
        {
            cmds.push(
                ClipCommand::SetAudioMix {
                    track: l.track,
                    clip: l.clip,
                    gain_db: l.mix.gain_db,
                    fade_in: l.mix.fade_in,
                    fade_out: l.mix.fade_out,
                }
                .into(),
            );
        }
        if l.mix.offset != was.offset {
            cmds.push(
                ClipCommand::SetAudioOffset {
                    track: l.track,
                    clip: l.clip,
                    offset_samples: l.mix.offset,
                }
                .into(),
            );
        }
        // A gesture that put the handle back where it found it is not an undo
        // entry.
        match cmds.is_empty() {
            true => Vec::new(),
            false => vec![Intent::Command(cmds)],
        }
    }

    /// Whether the modifier that turns a body drag into a slip is held: Ctrl,
    /// since Alt is off the grid and Shift is a copy, here as everywhere.
    fn slipping(&self, ui: &Ui) -> bool {
        ui.input(|i| i.modifiers.command)
    }

    /// Whether a drag of this clip's body slips it: a slip needs a source to
    /// slide, so only of a recording.
    fn slips(&self, ui: &Ui, body: Body) -> bool {
        self.slipping(ui) && self.audio(body.track, body.clip).is_some()
    }

    fn recorded_at(&self, rows: &Rows, x: f32, y: f32) -> bool {
        self.at(rows, x, y).is_some_and(|h| self.audio(h.track, h.clip).is_some())
    }

    /// The drag of a clip's body made a slip or a move by the key as it is held
    /// now, from where it was pressed: it can be let go of, or thought of late.
    fn turn(&self, ui: &Ui) {
        let key = grab_key(ui);
        let grab = ui.data(|d| d.get_temp::<Grab>(key));
        if let Some(Grab::Move { .. } | Grab::Slip { .. }) = grab {
            if let Some(body) = ui.data(|d| d.get_temp::<Body>(key.with("body"))) {
                let ctrl = ui.input(|i| i.modifiers.command);
                let grab = body.grab(self.slips(ui, body), ctrl);
                ui.data_mut(|d| d.insert_temp(key, grab));
            }
        }
        // And a side that is dragged, a side or a row of repeats.
        if let Some(Grab::Resize { track, clip, left: false, was, .. }) = grab {
            let again = ui.input(|i| i.modifiers.command);
            let grab = Grab::Resize { track, clip, left: false, was, again };
            ui.data_mut(|d| d.insert_temp(key, grab));
        }
    }

    /// What can be held while this is dragged.
    fn holds(&self, ui: &Ui, grab: Grab) -> &'static [Held] {
        const SLIP: Held = (hold::Key::Ctrl, "slide the sound inside");
        const REPEAT: Held = (hold::Key::Ctrl, "repeat it");
        let sound = || {
            let body = ui.data(|d| d.get_temp::<Body>(grab_key(ui).with("body")));
            body.is_some_and(|b| self.audio(b.track, b.clip).is_some())
        };
        match grab {
            Grab::Move { .. } if sound() => &[FREE, COPY, SLIP],
            Grab::Move { .. } => &[FREE, COPY, (hold::Key::Ctrl, "a linked copy, with Shift")],
            Grab::Resize { again: true, .. } => {
                &[FREE, REPEAT, (hold::Key::Shift, "linked: the notes stay the same in all")]
            }
            Grab::Resize { left: false, .. } => &[FREE, REPEAT],
            Grab::Slip { .. } => &[SLIP],
            Grab::Resize { .. } | Grab::Stretch { .. } | Grab::Moment { .. } | Grab::Level { .. } => &[FREE],
            Grab::Band { .. } => &[FREE, (hold::Key::Shift, "as well as what is selected")],
            Grab::Fade { .. } | Grab::Gain { .. } | Grab::None => &[],
        }
    }

    /// **The knife** — a cut line that follows the pointer, and a click that
    /// splits the clip under it with [`ops::takes::split`].
    ///
    /// A mode rather than a modifier, so six clips can be cut in six clicks.
    fn cut(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        rows: &Rows,
        mut out: Vec<Intent>,
    ) -> Vec<Intent> {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        // A drag that was in flight when the knife came out is dropped: nothing
        // after this point would ever commit or clear it.
        ui.data_mut(|d| d.remove_temp::<Grab>(grab_key(ui)));
        let Some(p) = resp.hover_pos().or_else(|| resp.interact_pointer_pos()) else {
            return out;
        };
        let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
        let at = self.snap.nearest(self.view.tick_at(x));
        let hit = self.at(rows, x, y).filter(|h| cuts(at, h.start, h.len));
        if hit.is_some() {
            hold::say(ui, canvas, &[FREE]);
        }

        // The line, over the band the pointer is in: bright where a click
        // would cut, dim where it would not.
        if let Some(band) = rows.at(y).filter(|b| b.row.is_track()) {
            let (y0, y1) = body_span(band.top, band.h);
            let lx = canvas.min.x + self.view.x_of(at);
            // The ghost colour, not the playhead's red: a red vertical line on
            // a timeline already means the playhead.
            let colour = match hit.is_some() {
                true => theme::selected(),
                false => theme::grid_bar(),
            };
            ui.painter_at(canvas).line_segment(
                [
                    pos2(lx, canvas.min.y + y0),
                    pos2(lx, canvas.min.y + y1.min(canvas.height())),
                ],
                Stroke::new(1.0, colour),
            );
        }

        if resp.clicked() {
            if let Some(h) = hit {
                let new_id = self.ids.clip();
                let rate = self.counted();
                let tempo = &self.doc.tempo;
                let cmds = ops::takes::split(self.doc, h.clip, at, new_id, self.ids, |t| {
                    tempo.ticks_to_samples(t, rate)
                });
                if !cmds.is_empty() {
                    // Both halves end up selected, as with the verb.
                    let mut sel = self.sel.clone();
                    sel.select_clip(h.track, h.clip);
                    sel.add_clip(h.track, new_id);
                    out.push(Intent::Command(cmds));
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
            }
        }
        out
    }

    /// The canvas-local top and bottom of a run of tracks, lanes included.
    /// Off-screen ends, which have no band, extend past the canvas.
    fn track_span(&self, rows: &Rows, first: usize, last: usize) -> (f32, f32) {
        let top = rows.find(Row::Track(first)).map_or(f32::MIN, |b| b.top);
        let bottom = rows
            .bands()
            .iter()
            .filter(|b| b.row.track() == last)
            .map(|b| b.bottom())
            .fold(f32::MIN, f32::max);
        (top, if bottom == f32::MIN { f32::MAX } else { bottom })
    }

    /// What is under a canvas-local point, if anything. Automation lanes are
    /// never a `Hit` ([`show`](Self::show) also keeps lane pixels away from
    /// here).
    fn at(&self, rows: &Rows, x: f32, y: f32) -> Option<Hit> {
        let band = rows.at(y).filter(|b| b.row.is_track())?;
        let t = self.strip(band.row);
        let at = self.view.tick_at(x);
        let (y0, y1) = body_span(band.top, band.h);

        if let Some(grip) = self.outer_grip(t, band, x, y) {
            return Some(grip);
        }
        // Later clips win, matching the paint order — what you see on top is
        // what you grab.
        let mut best: Option<Hit> = None;
        let mut consider =
            |clip: ClipId, start: MusicalTime, len: MusicalTime, mix: Option<Mix>| {
                if at.0 < start.0 || at.0 > start.0 + len.0 {
                    return;
                }
                let left = self.view.x_of(start);
                let right = self.view.x_of(MusicalTime(start.0 + len.0));
                let w = self.view.width(start, start + len);
                let part = match mix {
                    // A MIDI clip has no mix, and the row padding above and
                    // below a clip belongs to move and resize.
                    Some(m) if y >= y0 && y <= y1 => part_at(
                        x,
                        y - y0,
                        left,
                        right,
                        self.view.x_of(MusicalTime(start.0 + m.fade_in.0)),
                        self.view
                            .x_of(MusicalTime(start.0 + len.0 - m.fade_out.min(len).0)),
                        w,
                        y1 - y0,
                    ),
                    _ if x >= right - EDGE_W.min(w / 3.0) => Part::Edge(false),
                    _ if x <= left + EDGE_W.min(w / 4.0) => Part::Edge(true),
                    _ => Part::Body,
                };
                best = Some(Hit {
                    track: t.id,
                    clip,
                    start,
                    len,
                    part,
                });
            };
        for c in &t.clips {
            consider(c.id, c.start, c.len, None);
        }
        for c in &t.audio_clips {
            consider(c.id, c.start, c.len, Some(Mix::of(c)));
        }
        if let Some(hit) = best.as_mut().filter(|h| matches!(h.part, Part::Body | Part::Gain)) {
            let c = t.audio_clips.iter().find(|c| c.id == hit.clip);
            if let Some(m) = c.and_then(|c| self.moment_at(c, x)) {
                hit.part = Part::Moment(m.at, m.x);
            }
            if hit.part == Part::Body {
                let hand = c.and_then(|c| self.level_at(c, x, y, (y0, y1)));
                hit.part = hand.map_or(Part::Body, Part::Level);
            }
        }
        best
    }

    /// What the pointer is on, when it is free to take hold of something there.
    fn over(&self, ui: &Ui, canvas: Rect, rows: &Rows) -> Option<Hit> {
        let p = ui.input(|i| i.pointer.hover_pos())?;
        let on_top = ui.ctx().layer_id_at(p) == Some(ui.layer_id());
        let dragging = ui.ctx().dragged_id().is_some();
        let free = on_top && canvas.contains(p) && !self.knife && !dragging;
        let at = p - canvas.min;
        self.at(rows, at.x, at.y).filter(|_| free)
    }

    /// Around the pointer, where it would do the same: between the ends and the
    /// handles of the clips, which are what [`at`](Self::at) tells apart. Not
    /// with the knife, whose line follows the pointer, nor on an audio clip,
    /// which has handles all over it.
    fn calm(&self, resp: &Response, canvas: Rect, rows: &Rows) -> Option<Rect> {
        let p = resp.hover_pos().filter(|_| !self.knife)?;
        let Some(band) = rows.at(p.y - canvas.min.y) else {
            // Under the last row, or over nothing at all.
            let end = rows.bands().last().map_or(0.0, |b| b.bottom().max(0.0));
            return Some(canvas.with_min_y(canvas.min.y + end));
        };
        if !band.row.is_track() {
            return None;
        }
        let track = self.strip(band.row);
        let x_of = |at| canvas.min.x + self.view.x_of(at);
        let midi = track.clips.iter().flat_map(|c| {
            let (from, to) = (x_of(c.start), x_of(c.start + c.len));
            let w = to - from;
            [
                from,
                from + EDGE_W.min(w / 4.0),
                to - EDGE_W.min(w / 3.0),
                to,
            ]
        });
        let audio = track.audio_clips.iter().map(|c| (c.start, c.start + c.len));
        if audio.clone().any(|(a, b)| x_of(a) <= p.x && p.x <= x_of(b)) {
            return None;
        }
        let y = canvas.min.y + band.top;
        let row = Rect::from_x_y_ranges(canvas.x_range(), y..=y + band.h).intersect(canvas);
        let cuts = midi.chain(audio.flat_map(|(a, b)| [x_of(a), x_of(b)]));
        crate::calm::between(row, p.x, cuts)
    }

    /// The audio clip `id` on `track`, for the gestures that edit one.
    fn audio(&self, track: TrackId, id: ClipId) -> Option<&AudioClip> {
        self.doc
            .track(track)?
            .audio_clips
            .iter()
            .find(|c| c.id == id)
    }

    /// What the mix gesture in flight proposes, recomputed from the pointer
    /// every frame rather than accumulated, so a drag that leaves the window
    /// and comes back lands where the pointer is. `None` when no mix is being
    /// edited.
    ///
    /// Asked of the *response*, not the raw pointer: with no button down on
    /// this widget there is no interact position, so a stale grab cannot go on
    /// proposing things. egui still answers on the frame the button comes up,
    /// which is the frame the commit needs.
    fn proposed(&self, ui: &Ui, resp: &Response, canvas: Rect, rows: &Rows) -> Option<Proposed> {
        let grab: Grab = ui.data(|d| d.get_temp(grab_key(ui)))?;
        let p = resp.interact_pointer_pos()?;
        let (x, y) = (p.x - canvas.min.x, p.y - canvas.min.y);
        let (track, clip) = match grab {
            Grab::Fade { track, clip, .. } | Grab::Gain { track, clip } => (track, clip),
            Grab::Slip { track, clip, .. } => (track, clip),
            _ => return None,
        };
        let c = self.audio(track, clip)?;
        let mut mix = Mix::of(c);
        match grab {
            // Unsnapped, all three: these are fine adjustments.
            Grab::Fade { side, .. } => {
                let len = fade_len(side, c.start, c.len, self.view.tick_at(x));
                match side {
                    Side::In => mix.fade_in = len,
                    Side::Out => mix.fade_out = len,
                }
            }
            Grab::Gain { .. } => {
                let row = self.doc.tracks.iter().position(|t| t.id == track)?;
                let band = rows.find(Row::Track(row))?;
                let (y0, y1) = body_span(band.top, band.h);
                let (top, bottom) = gain_span(y0, y1);
                mix.gain_db = gain_value((bottom - y) / (bottom - top).max(1.0));
            }
            Grab::Slip { from, .. } => {
                // Dragging the body right reveals *earlier* material, so the
                // read offset goes down by however far the pointer travelled.
                let rate = self.counted();
                let at = |t: MusicalTime| self.doc.tempo.ticks_to_samples(t, rate) as i64;
                let moved = at(self.view.tick_at(x)) - at(from);
                // Not further before the recording's beginning than it is.
                mix.offset = (mix.offset - moved).max(mix.offset.min(0));
            }
            _ => return None,
        }
        Some(Proposed { clip, track, mix })
    }

    /// Where the move or resize in flight would put its clips, from the pointer
    /// this frame — asked before painting, so the clips are drawn there. `None`
    /// for every other gesture.
    fn placing(&self, ui: &Ui, resp: &Response, canvas: Rect, rows: &Rows) -> Option<Placing> {
        let grab: Grab = ui.data(|d| d.get_temp(grab_key(ui)))?;
        let p = resp.interact_pointer_pos()?;
        // On their way to the looper they stay where they are here.
        if matches!(grab, Grab::Move { .. }) && crate::looper::carry::under(ui.ctx()).is_some() {
            return None;
        }
        let copy = ui.input(|i| i.modifiers.shift);
        self.place(
            grab,
            p.x - canvas.min.x,
            p.y - canvas.min.y,
            (copy, free(ui)),
            rows,
        )
    }

    /// The same, from a grab and a canvas-local point: one function for the
    /// painter and the commit, so what lands is what was drawn.
    ///
    /// **The grid is the roll's**: a clip goes by whole grid steps from where
    /// it was, or onto a grid line, as the roll's *Snap* says a note does; and
    /// Alt lets it go free, as it does a note.
    fn place(
        &self,
        grab: Grab,
        x: f32,
        y: f32,
        (copy, free): (bool, bool),
        rows: &Rows,
    ) -> Option<Placing> {
        let mut snap = self.snap;
        snap.suspended |= free;
        let raw = self.view.tick_at(x);
        let now = snap.nearest(raw);
        match grab {
            Grab::Move { from, row, linked } => {
                let steps = MusicalTime(now.0 - snap.nearest(from).0);
                // Onto the grid, the first of the clips lands on a line, and
                // stays put until the pointer has gone half a step.
                let first = (ops::clips::of(self.doc, self.sel).iter())
                    .map(|r| r.start)
                    .min();
                let delta = match (self.tools.snap_to, first) {
                    (crate::settings::SnapTo::Lines, Some(was))
                        if snap.active() && steps.0 != 0 =>
                    {
                        MusicalTime(snap.nearest(MusicalTime(was.0 + raw.0 - from.0)).0 - was.0)
                    }
                    _ => steps,
                };
                let shift = rows
                    .nearest_track(y)
                    .map_or(0, |r| r as isize - row as isize);
                // Over a track the selection cannot land on, it stays on its
                // own rows rather than refusing to move at all.
                let sel = ops::clips::of(self.doc, self.sel);
                // Nor does a clip go to a track that is folded away.
                let lands = sel.iter().all(|r| {
                    let to = ops::clips::landing(self.doc, r, shift);
                    to.is_some_and(|to| shift == 0 || !self.shown.hides(to))
                });
                Some(Placing::Move {
                    delta,
                    shift: if lands { shift } else { 0 },
                    copy,
                    linked: linked && copy && sel.iter().any(|r| r.is_midi()),
                })
            }
            Grab::Resize { clip, again: true, .. } => Some(Placing::Repeat {
                clip,
                to: now,
                linked: copy,
            }),
            // The side itself lands on the grid, whatever it was off it by.
            Grab::Resize {
                clip, left, was, ..
            } => Some(Placing::Resize {
                clip,
                left,
                delta: now - was,
                all: self.sel.clips().contains(clip),
                least: min_len(snap),
            }),
            _ => None,
        }
    }

    /// What the lanes would do if the clips being dragged were let go of
    /// here, for the lanes to show: see `Driver::carrying` and `following`,
    /// which do it.
    fn carried(
        &self,
        delta: MusicalTime,
        shift: isize,
        copy: bool,
    ) -> Vec<applause_model::document::Command> {
        use ops::lanes::{carry, follow, Carried, Followed};
        if delta.0 == 0 && shift == 0 {
            return Vec::new();
        }
        let sel = ops::clips::of(self.doc, self.sel);
        if shift == 0 && !copy {
            let moved: Vec<Carried> = (sel.iter())
                .map(|r| Carried::stretched(r, delta, r.len))
                .collect();
            return carry(self.doc, &moved);
        }
        let moved: Vec<Followed> = (sel.iter())
            .filter_map(|r| {
                Some(Followed {
                    track: r.track,
                    from: r.start,
                    to: r.end(),
                    onto: ops::clips::landing(self.doc, r, shift)?,
                    at: MusicalTime((r.start + delta).0.max(0)),
                    lift: !copy,
                })
            })
            .collect();
        // Ids for lanes it would make: not kept, since nothing is made yet.
        follow(self.doc, &moved, &mut self.ids.clone())
    }

    /// The commit of a move onto other tracks: re-created there, and the
    /// originals kept too if it is a copy. What landed is selected.
    fn move_across(
        &mut self,
        sel: &[ops::clips::Ref],
        delta: MusicalTime,
        shift: isize,
        copy: bool,
    ) -> Vec<Intent> {
        let Some((mut cmds, landed)) =
            ops::clips::move_across(self.doc, sel, delta, shift, self.ids)
        else {
            return Vec::new();
        };
        if copy {
            // `move_across` ends by removing the originals; a copy keeps them.
            let removed = ops::clips::delete(sel);
            cmds.retain(|c| !removed.contains(c));
        }
        let mut held = Selection::new();
        for (track, id) in landed {
            held.add_clip(track, id);
        }
        vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(held))]
    }

    /// A move or a resize in flight in words: where it is going and how far,
    /// or how long it now is.
    fn said(&self, grab: Grab, going: Placing) -> Option<String> {
        let tempo = &self.doc.tempo;
        match going {
            Placing::Move { delta, .. } => {
                let sel = ops::clips::of(self.doc, self.sel);
                let first = sel.iter().map(|r| r.start).min()?;
                let delta = ops::clips::travel(&sel, delta);
                let far = MusicalTime(delta.0.abs());
                let to = place(tempo, first + delta);
                Some(match delta.0.signum() {
                    0 => to,
                    n => {
                        let sign = if n > 0 { '+' } else { '−' };
                        format!("{to}  ({sign}{})", length(tempo, first, far))
                    }
                })
            }
            Placing::Repeat { clip, to, linked } => {
                let (sel, by) = self.repeated(clip, to);
                let span = ops::clips::span(&sel).0.max(1);
                let times = (by.0.max(0) as f64 / span as f64 * 100.0).round() / 100.0;
                let how = if linked { ", linked" } else { "" };
                Some(match times == 0.0 {
                    true => "pull to the right to repeat".into(),
                    false => format!("{times} more{how}"),
                })
            }
            Placing::Resize {
                left, delta, least, ..
            } => {
                let Grab::Resize { clip, .. } = grab else {
                    return None;
                };
                let r = ops::clips::find(self.doc, clip)?;
                let to = match &r.kind {
                    ops::clips::Kind::Midi(c) => ops::clips::midi_side(c, left, delta, least),
                    ops::clips::Kind::Audio(c) => {
                        ops::clips::audio_side(c, left, delta, least, tempo, self.counted())
                    }
                };
                let long = length(tempo, to.start, to.len);
                Some(match left {
                    true => format!("{}, {long}", place(tempo, to.start)),
                    // Made longer, it may be that more of the same was wanted.
                    false if delta > MusicalTime::ZERO => format!("{long}  (Ctrl repeats it)"),
                    false => long,
                })
            }
        }
    }

    // -- input ------------------------------------------------------------

    /// Scroll by the least that has the row of `track` in sight.
    fn scroll_to_track(&mut self, track: TrackId, height: f32, content: f32) {
        let all = self.rows(0.0, f32::INFINITY);
        let is = |b: &&Band| matches!(b.row, Row::Track(_)) && crate::rows::strip(self.doc, b.row).id == track;
        if let Some(b) = all.bands().iter().find(is) {
            let to = self.view.scroll_y.max(b.bottom() - height).min(b.top);
            self.view.pan_v(to - self.view.scroll_y, height, content);
        }
    }

    /// Scroll by the least that has all of `lane` in sight, and its track too if
    /// there is room for both.
    fn scroll_to_lane(&mut self, lane: LaneId, height: f32, content: f32) {
        let all = self.rows(0.0, f32::INFINITY);
        let here = all.bands().iter().find(|b| match b.row {
            Row::Lane { lane: j, .. } => {
                let lanes = &crate::rows::strip(self.doc, b.row).lanes;
                lanes.get(j).is_some_and(|l| l.id == lane)
            }
            _ => false,
        });
        let Some(here) = here else {
            return;
        };
        let foot = here.top + here.h;
        let head = all.find(Row::Track(here.row.track())).map_or(here.top, |b| b.top);
        let head = if foot - head <= height { head } else { here.top };
        let to = self.view.scroll_y.max(foot - height).min(head);
        self.view.pan_v(to - self.view.scroll_y, height, content);
    }

    /// A clip or a rubber band taken to the side of the canvas scrolls it —
    /// see [`crate::edge`].
    fn scroll_at_the_edge(&mut self, ui: &Ui, resp: &Response, canvas: Rect, content: f32) {
        if !resp.dragged_by(egui::PointerButton::Primary) {
            return;
        }
        let grab: Grab = ui.data(|d| d.get_temp(grab_key(ui))).unwrap_or_default();
        let down = match grab {
            Grab::Move { .. } | Grab::Band { .. } => true,
            Grab::Resize { .. } | Grab::Stretch { .. } => false,
            _ => return,
        };
        // On their way to the looper, the clips are not going anywhere here.
        if crate::looper::carry::under(ui.ctx()).is_some() {
            return;
        }
        let by = crate::edge::push(ui, canvas);
        let was = self.view.clone();
        self.view.pan(by.x);
        if down {
            self.view.pan_v(by.y, canvas.height(), content);
        }
        if *self.view != was {
            ui.ctx().request_repaint();
        }
    }

    /// Wheel and drag navigation: ctrl+wheel zooms about the pointer,
    /// shift+wheel scrolls the timeline, plain wheel scrolls the tracks,
    /// middle-drag grabs the canvas.
    fn navigate(&mut self, ui: &Ui, resp: &Response, canvas: Rect, content: f32) {
        if !resp.hovered() && !resp.dragged() && !ui.rect_contains_pointer(canvas) {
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
        let anchor = pointer.map_or(canvas.width() * 0.5, |p| p.x - canvas.min.x);

        let w = canvas.width();
        if zoom != 1.0 {
            self.view.zoom_at(anchor, zoom, w);
        } else if mods.command {
            // Wheel-as-zoom: 1.0015 per notch is the exponent that makes a
            // trackpad flick feel like the pinch it is standing in for.
            if scroll.y != 0.0 {
                self.view.zoom_at(anchor, 1.0015f32.powf(scroll.y), w);
            }
        } else if mods.shift {
            self.view.pan(-scroll.y - scroll.x);
        } else {
            self.view.pan(-scroll.x);
            self.view.pan_v(-scroll.y, canvas.height(), content);
        }

        if resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            self.view.pan(-d.x);
            self.view.pan_v(-d.y, canvas.height(), content);
        }
    }

    /// The wheel over the **header column**: ctrl+wheel zooms the row height
    /// (the column's axis, as the canvas's is time), and plain wheel scrolls
    /// the tracks with the canvas.
    ///
    /// `rect_contains_pointer` rather than a `Response`, because each header
    /// registers its own interaction on top of the column, and a response
    /// underneath them would never report itself hovered.
    fn navigate_headers(&mut self, ui: &Ui, headers: Rect, content: f32) {
        if !ui.rect_contains_pointer(headers) {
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
        let anchor = pointer.map_or(headers.height() * 0.5, |p| p.y - headers.min.y);
        let factor = match (zoom != 1.0, mods.command && scroll.y != 0.0) {
            (true, _) => zoom,
            // The exponent the canvas uses, so both axes zoom at the same rate.
            (false, true) => 1.0015f32.powf(scroll.y),
            (false, false) => {
                if scroll.y != 0.0 {
                    self.view.pan_v(-scroll.y, headers.height(), content);
                }
                return;
            }
        };
        self.zoom_rows(anchor, factor, headers.height(), content);
    }

    /// Scale the row height about a point, keeping whatever row is under
    /// `anchor_y` there — the vertical twin of [`View::zoom_around`].
    fn zoom_rows(&mut self, anchor_y: f32, factor: f32, height: f32, content: f32) {
        let before = self.view.row_h;
        let after =
            (before * factor).clamp(*crate::app::ROW_RANGE.start(), *crate::app::ROW_RANGE.end());
        if after == before {
            return;
        }
        // Where the anchor is in *content* space, held across the change.
        let at = (self.view.scroll_y + anchor_y) / before.max(1.0);
        self.view.row_h = after;
        let grown = content / before.max(1.0) * after;
        self.view.scroll_y = (at * after - anchor_y).clamp(0.0, (grown - height).max(0.0));
    }

    // -- the canvas -------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paint_canvas(
        &self,
        ui: &Ui,
        canvas: Rect,
        vis: &Ticks,
        rows: &Rows,
        lines: &[grid::Line],
        live: Option<Proposed>,
        placing: Option<Placing>,
        going: Option<&stretch::Going>,
    ) {
        let p = ui.painter_at(canvas);
        p.rect_filled(canvas, 0.0, theme::void());

        // Bands behind everything, so a grid line crosses a track rather than
        // being covered by the next one. A lane's fill is drawn here; its
        // contents belong to [`Lane`].
        let lead = self.sel.strip();
        for b in rows.bands() {
            let t = self.strip(b.row);
            let focus = Some(t.id) == lead;
            let r = Rect::from_min_size(
                pos2(canvas.min.x, canvas.min.y + b.top),
                vec2(canvas.width(), b.h),
            );
            let fill = match (!b.row.is_track(), focus) {
                (true, true) => theme::lane_focus(),
                (true, false) => theme::lane(),
                (false, true) => theme::row_focus(),
                (false, false) if b.row.track() % 2 == 0 => theme::row(),
                (false, false) => theme::row_alt(),
            };
            p.rect_filled(r, 0.0, fill);
        }

        // Every other bar a little lighter, or every other few where the ruler
        // counts in those, so that a place far down is found from the numbers.
        let foot = rows.bands().last().map_or(canvas.min.y, |b| canvas.min.y + b.bottom());
        let tracks = canvas.with_max_y(foot.clamp(canvas.min.y, canvas.max.y));
        for (from, to) in grid::alternate(&self.doc.tempo, lines, vis) {
            let x = |t| canvas.min.x + self.view.x_of(t);
            let r = Rect::from_x_y_ranges(x(from)..=x(to), tracks.y_range()).intersect(tracks);
            if r.is_positive() {
                p.rect_filled(r, 0.0, theme::text().gamma_multiply(0.022));
            }
        }

        if let Some((from, to)) = self.doc.loop_region {
            let r = Rect::from_min_max(
                pos2(canvas.min.x + self.view.x_of(from), canvas.min.y),
                pos2(canvas.min.x + self.view.x_of(to), canvas.max.y),
            );
            if r.max.x > canvas.min.x && r.min.x < canvas.max.x {
                p.rect_filled(r.intersect(canvas), 0.0, theme::loop_region());
            }
        }

        self.paint_stretch(&p, canvas, rows);

        let columns = self.columns(canvas);
        let subs = grid::subdivisions(&self.doc.tempo, vis, self.view, self.snap);
        // Where there are tracks: under them there is nothing to line up.
        grid::paint(&p, tracks, self.view, lines, &subs);

        for b in rows.bands().iter().filter(|b| b.row.is_track()) {
            self.paint_folded(&p, canvas, vis, *b);
            self.paint_clips(&p, &columns, vis, *b, live, placing, going);
            let t = self.strip(b.row);
            self.recordings()
                .paint(&p, &columns, body_rect(canvas, *b), t, self.view);
        }
        if let Some(Placing::Move { delta, shift, .. }) = placing {
            self.paint_moving(&p, &columns, vis, rows, delta, shift);
        }
        if let Some(Placing::Repeat { clip, to, .. }) = placing {
            self.paint_repeats(&p, &columns, vis, rows, clip, to);
        }
        // Where the time is meant and not the clips, over them too.
        if self.sel.clips().is_empty() {
            self.paint_stretch(&p, canvas, rows);
        }
        self.stretch_ends(&p, canvas);

        let x = (canvas.min.x + self.view.x_of(self.transient.playhead)).round();
        if canvas.x_range().contains(x) {
            p.line_segment(
                [pos2(x, canvas.min.y), pos2(x, canvas.max.y)],
                Stroke::new(1.5, theme::playhead()),
            );
        }
    }

    /// The rate that where a clip begins in its recording is counted at.
    fn counted(&self) -> u32 {
        self.doc.rate(self.rate)
    }

    fn columns(&self, canvas: Rect) -> Columns<'a> {
        Columns::new(canvas, self.view.clone(), &self.doc.tempo, self.rate)
    }

    fn recordings(&self) -> Recordings<'_> {
        Recordings {
            all: self.growing,
            tempo: &self.doc.tempo,
            rate: self.rate,
        }
    }

    /// On the row of a folded group, where the clips of its tracks are: a line of
    /// plain bars for each track that has any, in the tracks' order.
    fn paint_folded(&self, p: &egui::Painter, canvas: Rect, vis: &Ticks, band: Band) {
        let bus = self.strip(band.row).id;
        if self.shown.behind(bus) == 0 {
            return;
        }
        let inside = |t: &&Track| {
            self.shown.hides(t.id)
                && self.shown.stands(t.id) == bus
                && !(t.clips.is_empty() && t.audio_clips.is_empty())
        };
        let n = self.doc.tracks.iter().filter(inside).count().max(1);
        let body = body_rect(canvas, band);
        let h = (body.height() / n as f32).min(FOLDED_H);
        for (i, t) in self.doc.tracks.iter().filter(inside).enumerate() {
            let line = Rect::from_min_size(
                pos2(body.min.x, body.min.y + i as f32 * h),
                vec2(body.width(), (h - 1.0).max(1.0)),
            );
            let midi = t.clips.iter().map(|c| (c.id, c.start, c.len, c.muted, false));
            let audio = t.audio_clips.iter().map(|c| (c.id, c.start, c.len, c.muted, true));
            for (id, start, len, muted, audio) in midi.chain(audio) {
                if !self.view.spans(vis, start, len) {
                    continue;
                }
                let r = self.clip_rect(canvas, line, start, len);
                let fill = match self.sel.clips().contains(id) {
                    true => theme::selected(),
                    false => theme::clip_body(t.colour, audio, muted),
                };
                p.rect_filled(r, 1.0, fill);
            }
        }
    }

    /// One track row's clips, MIDI and audio alike. The `spans` filter is the
    /// cull; everything after it is per *visible* clip.
    ///
    /// A clip being moved is drawn where it is going, by
    /// [`paint_moving`](Self::paint_moving) — here it leaves only an outline
    /// where it was, unless the move is a copy. A clip being resized is drawn
    /// at its new length, and so is one being stretched.
    #[allow(clippy::too_many_arguments)]
    fn paint_clips(
        &self,
        p: &egui::Painter,
        columns: &Columns<'_>,
        vis: &Ticks,
        band: Band,
        live: Option<Proposed>,
        placing: Option<Placing>,
        going: Option<&stretch::Going>,
    ) {
        let canvas = columns.canvas;
        let t = self.strip(band.row);
        let body = body_rect(canvas, band);
        let leaving = |id: ClipId| {
            matches!(placing, Some(Placing::Move { copy: false, .. }))
                && self.sel.clips().contains(id)
        };
        // Which side of this clip is being dragged, how far, and the least
        // that is to be left of it.
        let pulled = |id: ClipId| match placing {
            Some(Placing::Resize {
                clip,
                left,
                delta,
                all,
                least,
            }) if clip == id || all && self.sel.clips().contains(id) => Some((left, delta, least)),
            _ => None,
        };

        let mut there: Vec<(MusicalTime, MusicalTime)> = Vec::new();
        for c in &t.clips {
            let to = pulled(c.id).map(|(left, d, least)| ops::clips::midi_side(c, left, d, least));
            let (start, len) = to.map_or((c.start, c.len), |to| (to.start, to.len));
            if !self.view.spans(vis, start, len) {
                continue;
            }
            if leaving(c.id) {
                self.paint_vacated(p, canvas, body, c.start, c.len);
                continue;
            }
            if !c.muted {
                there.push((start, start + len));
            }
            match (start, len) == (c.start, c.len) {
                true => self.paint_midi(p, canvas, body, t, c),
                false => {
                    // The notes stay where they are, and those the side has
                    // gone past are not there.
                    let gone = start - c.start;
                    let mut c = Clip {
                        start,
                        len,
                        ..c.clone()
                    };
                    c.notes.retain(|n| n.start >= gone);
                    c.notes.iter_mut().for_each(|n| n.start -= gone);
                    self.paint_midi(p, canvas, body, t, &c)
                }
            }
        }

        for c in &t.audio_clips {
            let c = going.and_then(|g| g.of(c.id)).unwrap_or(c);
            let c = self.moments.now.iter().find(|now| now.id == c.id).unwrap_or(c);
            let c = self.levels.now.iter().find(|now| now.id == c.id).unwrap_or(c);
            let to = pulled(c.id).map(|(left, d, least)| {
                ops::clips::audio_side(c, left, d, least, &self.doc.tempo, self.counted())
            });
            let (start, len) = to.map_or((c.start, c.len), |to| (to.start, to.len));
            if !self.view.spans(vis, start, len) {
                continue;
            }
            if leaving(c.id) {
                self.paint_vacated(p, canvas, body, c.start, c.len);
                continue;
            }
            if !c.muted {
                there.push((start, start + len));
            }
            let live = live.filter(|l| l.clip == c.id);
            match to {
                None => self.paint_audio(p, columns, body, t, c, live),
                Some(to) => {
                    let mut c = c.clone();
                    (c.start, c.len, c.offset_samples) = (to.start, to.len, to.offset);
                    self.paint_audio(p, columns, body, t, &c, live)
                }
            }
        }
        self.paint_doubled(p, canvas, body, there);
    }

    /// Stripes along the foot of the row wherever two clips are heard at once,
    /// one of them drawn over the other: a paste on top of what was there
    /// looks just like a paste into a gap without them.
    fn paint_doubled(
        &self,
        p: &egui::Painter,
        canvas: Rect,
        body: Rect,
        mut there: Vec<(MusicalTime, MusicalTime)>,
    ) {
        there.sort_unstable();
        let mut until = MusicalTime(i64::MIN);
        for (from, to) in there {
            if from < until {
                let r = self.clip_rect(canvas, body, from, to.min(until) - from);
                let r = Rect::from_min_max(pos2(r.min.x, (r.max.y - 5.0).max(r.min.y)), r.max);
                let p = p.with_clip_rect(r.intersect(p.clip_rect()));
                p.rect_filled(r, 0.0, theme::void().gamma_multiply(0.7));
                let ink = Stroke::new(1.5, theme::text());
                let mut x = r.min.x - 5.0;
                while x < r.max.x {
                    p.line_segment([pos2(x, r.max.y), pos2(x + 5.0, r.min.y)], ink);
                    x += 6.0;
                }
            }
            until = until.max(to);
        }
    }

    /// The selection, drawn whole where a move in flight would put it — on
    /// whichever track it is going to. The real thing rather than an outline,
    /// so what lands is what was seen.
    fn paint_moving(
        &self,
        p: &egui::Painter,
        columns: &Columns<'_>,
        vis: &Ticks,
        rows: &Rows,
        delta: MusicalTime,
        shift: isize,
    ) {
        let canvas = columns.canvas;
        for (i, t) in self.doc.tracks.iter().enumerate() {
            let to = i as isize + shift;
            let Some(band) = usize::try_from(to)
                .ok()
                .and_then(|to| rows.find(Row::Track(to)))
            else {
                continue;
            };
            let body = body_rect(canvas, band);
            let at = |start: MusicalTime| MusicalTime((start.0 + delta.0).max(0));
            for c in t.clips.iter().filter(|c| self.sel.clips().contains(c.id)) {
                if self.view.spans(vis, at(c.start), c.len) {
                    let c = Clip {
                        start: at(c.start),
                        ..c.clone()
                    };
                    self.paint_midi(p, canvas, body, t, &c);
                }
            }
            for c in t
                .audio_clips
                .iter()
                .filter(|c| self.sel.clips().contains(c.id))
            {
                if self.view.spans(vis, at(c.start), c.len) {
                    let c = AudioClip {
                        start: at(c.start),
                        ..c.clone()
                    };
                    self.paint_audio(p, columns, body, t, &c, None);
                }
            }
        }
    }

    /// Where a clip being moved was: an outline, so the eye can measure the
    /// move.
    fn paint_vacated(
        &self,
        p: &egui::Painter,
        canvas: Rect,
        body: Rect,
        start: MusicalTime,
        len: MusicalTime,
    ) {
        let r = self.clip_rect(canvas, body, start, len);
        p.rect_stroke(
            r,
            2.0,
            Stroke::new(1.0, theme::text_dim().gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
    }

    /// One MIDI clip's face: its body, its notes in miniature, its name.
    fn paint_midi(&self, p: &egui::Painter, canvas: Rect, body: Rect, t: &Track, c: &Clip) {
        let r = self.clip_rect(canvas, body, c.start, c.len);
        let fill = theme::clip_body(t.colour, false, c.muted);
        self.paint_body(p, r, fill, self.sel.clips().contains(c.id));
        // Measured against the clip's **true** width, not the clipped one,
        // so a long clip's notes do not vanish as it scrolls off screen.
        let full_w = self.view.width(c.start, c.start + c.len);
        // Its notes are under it while they are open.
        let room = r.height() >= MIN_NOTES_H && r.height() > crate::rows::TITLES_H;
        if full_w >= MIN_NOTES_W && room && !c.notes.is_empty() {
            paint_notes(p, under_name(r, c.name.as_deref()), canvas, c, self.view);
        }
        if let Some(name) = c.name.as_deref().filter(|_| r.width() >= MIN_LABEL_W) {
            label(p, r, name, 0.0);
        }
        self.links.paint(p, r, c);
        if let Some(comp) = c.comp {
            take_badge(
                p,
                r,
                1 + t.midi_takes.iter().filter(|o| o.comp == Some(comp)).count(),
            );
        }
    }

    /// One audio clip's face: its body, its waveform, its fades and gain, its
    /// name. A mix gesture in flight on it is drawn instead of the
    /// document's numbers — see [`Proposed`].
    fn paint_audio(
        &self,
        p: &egui::Painter,
        columns: &Columns<'_>,
        body: Rect,
        t: &Track,
        c: &AudioClip,
        live: Option<Proposed>,
    ) {
        let canvas = columns.canvas;
        let r = self.clip_rect(canvas, body, c.start, c.len);
        let mix = live.map_or(Mix::of(c), |l| l.mix);
        let fill = theme::clip_body(t.colour, true, c.muted);
        self.paint_body(p, r, fill, self.sel.clips().contains(c.id));
        if r.width() >= MIN_WAVE_W && r.height() >= MIN_WAVE_H {
            if let Some(peaks) = self.waves.of(&c.source) {
                let offset = self.doc.offset_at(self.rate, mix.offset);
                let colour = theme::wave_for(t.colour);
                let loud = Loud::of(&mix, self.levels_now(c));
                paint_wave(p, r, columns, c, offset, peaks, &loud, colour);
            }
        }
        self.paint_moments(p, canvas, r, c);
        self.paint_levels(p, canvas, r, c);
        // The true width again, and the same test `part_at` makes, so every
        // drawn control is grabbable and every grabbable one is drawn.
        let full_w = self.view.width(c.start, c.start + c.len);
        let mixable = has_mix(full_w, r.height());
        if let Some(name) = c.name.as_deref().filter(|_| r.width() >= MIN_LABEL_W) {
            // Out of the gain slider's way.
            let inset = if mixable { GAIN_W } else { 0.0 };
            label(p, r, name, inset);
        }
        if mixable {
            self.paint_fades(p, canvas, r, c.start, c.len, &mix);
            // The one on top hides the other, and in a crossfade both are heard:
            // the other's curve is drawn over it, so that it can be seen to be one.
            let crossed = |o: &&AudioClip| !o.muted && (crosses(o, c) || crosses(c, o));
            for o in t.audio_clips.iter().filter(crossed) {
                let x = |t| (canvas.min.x + self.view.x_of(t)).clamp(r.min.x, r.max.x);
                let (from, to) = (o.start.max(c.start), (o.start + o.len).min(c.start + c.len));
                let (silent, open) = match o.start < c.start {
                    true => (x(to), x(from)),
                    false => (x(from), x(to)),
                };
                curve(p, r, silent, open, theme::clip_mix());
            }
            paint_gain(p, r, mix.gain_db, live.is_some());
        }
        if let Some(comp) = c.comp {
            take_badge(
                p,
                r,
                1 + t.takes.iter().filter(|o| o.comp == Some(comp)).count(),
            );
        }
    }

    /// What is about to be cut out of clips, darkened: what stays light is what is left.
    fn paint_quiet(&self, ui: &Ui, canvas: Rect, rows: &Rows) {
        let p = ui.painter_at(canvas);
        for b in rows.bands().iter().filter(|b| matches!(b.row, Row::Track(_))) {
            let id = self.strip(b.row).id;
            let (top, foot) = body_span(b.top, b.h);
            let body = Rect::from_x_y_ranges(canvas.x_range(), canvas.min.y + top..=canvas.min.y + foot);
            for (_, from, to) in self.lanes.quiet.iter().filter(|(t, ..)| *t == id) {
                let r = self.clip_rect(canvas, body, *from, *to - *from);
                if r.intersects(canvas) {
                    p.rect_filled(r, 0.0, theme::void().gamma_multiply(0.75));
                }
            }
        }
    }

    /// A clip's on-screen rectangle, clamped to the canvas: at high zoom a clip
    /// a thousand bars off screen would otherwise have coordinates in the
    /// millions, and egui tessellates what it is given.
    fn clip_rect(&self, canvas: Rect, body: Rect, start: MusicalTime, len: MusicalTime) -> Rect {
        let x0 = canvas.min.x + self.view.x_of(start);
        let x1 = canvas.min.x + self.view.x_of(MusicalTime(start.0 + len.0.max(0)));
        Rect::from_min_max(
            pos2(x0.max(canvas.min.x - 1.0), body.min.y),
            pos2(x1.min(canvas.max.x + 1.0).max(x0 + 1.0), body.max.y),
        )
    }

    /// An audio clip's two fades, drawn *over* the waveform. Both are one curve
    /// with its ends swapped: silent at one end, open at the other.
    fn paint_fades(
        &self,
        p: &egui::Painter,
        canvas: Rect,
        r: Rect,
        start: MusicalTime,
        len: MusicalTime,
        mix: &Mix,
    ) {
        // Capped the way the engine caps them, for a clip whose two fades
        // overlap.
        let fi = mix.fade_in.min(len);
        let fo = mix.fade_out.min(MusicalTime(len.0 - fi.0));
        let x_of = |t: MusicalTime| {
            (canvas.min.x + self.view.x_of(t)).clamp(canvas.min.x - 1.0, canvas.max.x + 1.0)
        };
        let end = MusicalTime(start.0 + len.0);
        fade_curve(
            p,
            r,
            x_of(start),
            x_of(MusicalTime(start.0 + fi.0)),
            fi.0 > 0,
        );
        fade_curve(p, r, x_of(end), x_of(MusicalTime(end.0 - fo.0)), fo.0 > 0);
    }

    /// A clip's body: its fill, edged so two clips end to end read as two —
    /// and in the selection colour, heavier, when it is selected.
    fn paint_body(&self, p: &egui::Painter, r: Rect, fill: Color32, selected: bool) {
        p.rect_filled(r, 2.0, fill);
        let edge = match selected {
            true => Stroke::new(2.0, theme::selected()),
            false => Stroke::new(1.0, theme::clip_edge()),
        };
        p.rect_stroke(r, 2.0, edge, egui::StrokeKind::Inside);
    }

    // -- the headers ------------------------------------------------------

    fn paint_headers(&mut self, ui: &mut Ui, rect: Rect, rows: &Rows) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::void());
        // For everything on a row, which must not be drawn or pressed outside
        // the column when the row is scrolled half out of it.
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        inside.set_clip_rect(rect.intersect(ui.clip_rect()));

        let mut carried = None;
        for b in rows.bands() {
            let ui = &mut inside;
            let t = self.strip(b.row);
            let r = Rect::from_min_size(
                pos2(rect.min.x, rect.min.y + b.top),
                vec2(rect.width(), b.h),
            )
            .shrink(1.0);
            if !r.intersects(rect) {
                continue;
            }
            let selected = self.sel.has_strip(t.id);

            if let Row::Take { row, .. } = b.row {
                out.extend(self.take_header(ui, r, t, row));
                continue;
            }
            if let Row::Lane { lane, .. } = b.row {
                let Some(l) = t.lanes.get(lane) else { continue };
                // What the lane reads at the playhead: its curve, or where
                // its control rests while there is nothing on it, and what
                // moves it from there.
                let now = self.transient.playhead;
                let value = match l.is_moved() {
                    true => applause_session::moved::Moving::of(self.doc).value(t, l, now),
                    false => l.value_at(now).unwrap_or_else(|| t.rest(l)),
                };
                let name = auto::name_of(self.doc, l, self.param_names);
                out.extend(auto::header(
                    ui,
                    r,
                    auto::Head {
                        track: t.id,
                        lane: l,
                        value,
                        selected,
                        recording: self.recording.iter().any(|(id, _)| *id == l.id),
                        name: name.as_deref(),
                        owner: (t.colour.map(theme::rgb), &t.name),
                    },
                    self.lanes,
                ));
                continue;
            }

            let fill = match selected {
                true => theme::row_focus(),
                false => theme::row_alt(),
            };
            // Over its open notes too, beside their keys; and said once, for
            // whichever of the two rows is on screen.
            let Some(r) = self.beside_notes(rows, b, r) else {
                continue;
            };
            let whole = r;
            let r = Rect::from_min_max(
                r.min,
                pos2(r.max.x - self.keys_w(t.id, rect.width()), r.max.y.min(r.min.y + HEADER_MOST)),
            );
            if t.id == TrackId::MASTER {
                out.extend(self.masters_header(ui, &p, r, fill));
                continue;
            }
            let fill = match self.recordings().on(t) {
                true => crate::growing::header(fill),
                false => fill,
            };
            p.rect_filled(whole, 2.0, fill);
            if let Some(c) = t.colour {
                p.rect_filled(
                    Rect::from_min_size(r.min, vec2(COLOUR_BAR_W, whole.height())),
                    1.0,
                    theme::rgb(c),
                );
            }
            // Beside its own colour, that of the bus it plays into.
            if let applause_model::routing::Route::Track(to) = t.route {
                let bus = self.doc.track(to).filter(|b| b.kind == TrackKind::Bus);
                if let Some(bus) = bus {
                    let at = r.min + vec2(COLOUR_BAR_W + 0.5, 0.0);
                    let bar = Rect::from_min_size(at, vec2(1.5, whole.height()));
                    p.rect_filled(bar, 0.0, bus.colour.map_or(theme::text_dim(), theme::rgb));
                }
            }
            // What the header has room for, and what that leaves the name.
            let plan = match self.note_rows.contains_key(&t.id) {
                true => crate::header::Plan::open(r, self.view.row_h),
                false => crate::header::Plan::of(r),
            };
            let text = plan.text;
            let kit = self.kits.get(&t.id);
            let kind = p.text(
                pos2(text.max.x - 6.0, r.min.y + 4.0),
                Align2::RIGHT_TOP,
                kit.map_or_else(
                    || match self.shown.behind(t.id) {
                        0 if t.reference => "REF".into(),
                        0 if t.outputs.is_some() => "OUT".into(),
                        0 => kind_label(t.kind).into(),
                        n => format!("{} +{n}", kind_label(t.kind)),
                    },
                    |n| crate::kits::label(self.kits, *n),
                ),
                FontId::proportional(10.0),
                theme::text_dim(),
            );
            // The name, or the field replacing it while it is renamed.
            let name = Rect::from_min_size(r.min + vec2(4.0, 2.0), vec2(text.width() - 44.0, 16.0));
            // `any`, not `is`: while the *mixer* is editing this name the
            // header must stand down too (see [`rename`]).
            let editing = self.renaming.any(t.id);
            if editing {
                out.extend(
                    self.renaming
                        .field(ui, name, t.id, rename::Surface::Arrange),
                );
            } else {
                let colour = match selected {
                    true => theme::text(),
                    false => theme::text_dim(),
                };
                let at = r.min + vec2(6.0, 4.0);
                let font = FontId::proportional(12.0);
                let mut job =
                    egui::text::LayoutJob::simple_singleline(t.name.clone(), font, colour);
                let room = (kind.min.x - 6.0 - at.x).max(10.0);
                job.wrap = egui::text::TextWrapping::truncate_at_width(room);
                p.galley(at, p.layout_job(job), colour);
            }
            // Hover only, so the header under it still takes the click.
            ui.interact(kind, ui.id().with(("kind-tip", t.id.get())), Sense::hover())
                .on_hover_text(match (t.reference, t.outputs) {
                    (true, _) => crate::abbrev::REFERENCE.text(),
                    (_, Some(pair)) => format!(
                        "Not in the song: straight to {}",
                        applause_model::track::pair_name(pair).to_lowercase()
                    ),
                    _ => crate::abbrev::kind(t.kind).text(),
                });
            let controls = crate::strip::Controls {
                doc: self.doc,
                sel: self.sel,
                playhead: self.transient.playhead,
                shown: Some(self.shown),
            };
            // Clicking the header selects the track. The name and the chips are
            // declared after it, so they are on top and take their own clicks.
            // Dragged, it takes the track somewhere else in the list.
            let click = ui.interact(
                whole,
                ui.id().with(("hdr", b.row.track())),
                Sense::click_and_drag(),
            );
            if click.drag_started_by(egui::PointerButton::Primary) {
                ui.data_mut(|d| d.insert_temp(carried_key(), t.id));
                if !selected {
                    let mut sel = self.sel.clone();
                    sel.select_track(t.id);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
            }
            if click.dragged_by(egui::PointerButton::Primary) || click.drag_stopped() {
                carried = Some(click.clone());
            }
            crate::a11y::toggle(&click, format!("Track {}", t.name), selected);
            if kit.is_some() {
                out.extend(crate::kits::sign(ui, kind, t, self.kits, Focus::Arrange));
            }
            // On the name, a double click renames and a single one still
            // selects.
            let on_name = match editing {
                true => None,
                false => Some(crate::rename::hit(ui, name, t.id)),
            };
            // Right-click on either is the track's own menu.
            for resp in std::iter::once(&click).chain(on_name.as_ref()) {
                out.extend(self.track_menu(resp, t));
            }
            if on_name.as_ref().is_some_and(|r| r.twice()) {
                self.renaming.begin(t.id, rename::Surface::Arrange, &t.name);
            } else if click.clicked() || on_name.as_ref().is_some_and(egui::Response::clicked) {
                out.push(controls.picked(ui, t));
                if self.focus != Focus::Arrange {
                    out.push(Intent::cursor(Edit::Focus(Focus::Arrange)));
                }
            }

            out.extend(self.strip_chips(ui, r.with_max_x(text.max.x).with_max_y(plan.foot), t));
            if let Some(at) = plan.source {
                out.extend(self.source(ui, at, t));
            }
            out.extend(crate::header::show(
                ui,
                &plan,
                t,
                controls,
                self.headers.meters,
            ));
        }
        out.extend(self.add_track(ui, rect, rows));
        if let Some(resp) = carried {
            out.extend(self.carry_tracks(ui, &resp, rect, rows));
        }
        out
    }

    /// The track's own menu, on a right-click on `resp`.
    fn track_menu(&mut self, resp: &Response, t: &Track) -> Vec<Intent> {
        let heard = crate::harmony::verdict(self.heard, self.doc, t.id);
        let home = Focus::Arrange;
        let (sel, inputs, slots) = (self.sel, self.inputs, self.slots);
        let chosen = crate::track_menu::show(resp, self.doc, home, t, sel, inputs, slots, heard);
        if chosen.rename {
            self.renaming.begin(t.id, rename::Surface::Arrange, &t.name);
        }
        chosen.intents
    }

    /// What plays a track, on its header: the instrument, to open or to choose,
    /// or where an audio track records from.
    fn source(&mut self, ui: &Ui, rect: Rect, t: &Track) -> Vec<Intent> {
        match (t.kind, self.inputs) {
            (TrackKind::Midi, _) => self.slots.instrument(ui, rect, t, self.sel),
            (TrackKind::Audio, Some(inputs)) => {
                let id = crate::pane::id(("hdr-input", t.id.get()));
                let resp = ui.interact(rect, id, Sense::click());
                crate::a11y::button(&resp, format!("Source of {}", t.name));
                let (fill, ink) = match (resp.hovered(), inputs.own(t.id)) {
                    (true, _) => (theme::row_focus(), theme::text()),
                    (false, Some(_)) => (theme::slot(), theme::text()),
                    (false, None) => (theme::slot(), theme::text_dim()),
                };
                let p = ui.painter_at(rect);
                p.rect_filled(rect, 2.0, fill);
                let at = rect.left_center() + vec2(4.0, 0.0);
                let says = format!("in {}", inputs.short(t.id));
                p.text(at, Align2::LEFT_CENTER, says, FontId::proportional(10.0), ink);
                let resp = resp.on_hover_text(inputs.describe(t.id));
                // An id of its own, or it and the track's menu would be one.
                let menu = egui::Popup::menu(&resp).id(id.with("sockets"));
                let menu = menu.show(|ui| inputs.menu(ui, t.id, true));
                let mut out: Vec<_> = menu.and_then(|m| m.inner).into_iter().collect();
                out.extend(self.track_menu(&resp, t));
                out
            }
            (TrackKind::Bus, _) => {
                if let Some(says) = crate::outs::heard(self.doc, t) {
                    let (at, font) = (rect.left_center() + vec2(4.0, 0.0), FontId::proportional(10.0));
                    ui.painter_at(rect).text(at, Align2::LEFT_CENTER, says, font, theme::text_dim());
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// A header being dragged: a line where the selected tracks would go, and
    /// on release, there they are. Its lanes and takes are part of a track, so
    /// the line is never between them.
    fn carry_tracks(&mut self, ui: &Ui, resp: &Response, rect: Rect, rows: &Rows) -> Vec<Intent> {
        let key = carried_key();
        let Some(held) = ui.data(|d| d.get_temp::<TrackId>(key)) else {
            return Vec::new();
        };
        let chosen: Vec<TrackId> = match self.sel.tracks().contains(held) {
            true => self.sel.tracks().iter().collect(),
            false => vec![held],
        };
        let Some(p) = resp.interact_pointer_pos() else {
            return Vec::new();
        };
        // The gap nearest the pointer, of those on screen: before the first
        // track whose middle is under it.
        let y = p.y - rect.min.y;
        let mut spans: BTreeMap<usize, (f32, f32)> = BTreeMap::new();
        // None of them goes under the master channel's row.
        let order = self.shown.order();
        let place = |b: &Band| {
            let id = self.doc.tracks.get(b.row.track())?.id;
            order.iter().position(|t| *t == id)
        };
        for (i, b) in rows.bands().iter().filter_map(|b| Some((place(b)?, b))) {
            let s = spans.entry(i).or_insert((b.top, b.top));
            s.1 = b.top + b.h;
        }
        let gap = (spans.iter())
            .find(|(_, (top, end))| y < (top + end) * 0.5)
            .map(|(i, (top, _))| (*i, *top))
            .or_else(|| spans.iter().last().map(|(i, (_, end))| (i + 1, *end)));
        let Some((gap, at)) = gap else {
            return Vec::new();
        };
        let cmds = self.shown.put(&chosen, gap);
        if resp.drag_stopped() {
            ui.data_mut(|d| d.remove::<TrackId>(key));
            return match cmds.is_empty() || crate::keys::abandoned(ui.ctx()) {
                true => Vec::new(),
                false => vec![Intent::Command(cmds)],
            };
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        // Nowhere new, no line.
        if !cmds.is_empty() {
            let y = rect.min.y + at;
            let p = ui.painter_at(rect.with_max_x(ui.max_rect().max.x));
            let line = Stroke::new(2.0, theme::selected());
            p.line_segment([pos2(rect.min.x, y), pos2(p.clip_rect().max.x, y)], line);
        }
        let words = match (chosen.len(), self.doc.track(held)) {
            (1, Some(t)) => t.name.clone(),
            (n, _) => format!("{n} tracks"),
        };
        crate::beside::show(ui, ui.max_rect(), p, &words);
        let was = self.view.clone();
        let by = crate::edge::push(ui, rect);
        self.view.pan_v(by.y, rect.height(), rows.content_h());
        if *self.view != was {
            ui.ctx().request_repaint();
        }
        Vec::new()
    }

    /// The "+" under the last track header: a menu of the three track kinds.
    fn add_track(&self, ui: &mut Ui, rect: Rect, rows: &Rows) -> Vec<Intent> {
        let mut out = Vec::new();
        let top = rect.min.y + rows.content_h() - self.view.scroll_y;
        let r =
            Rect::from_min_size(pos2(rect.min.x, top), vec2(rect.width(), ADD_ROW_H)).shrink(1.0);
        // Not when it is scrolled out of the column: an offscreen menu button
        // still swallows clicks.
        if r.min.y >= rect.max.y || r.max.y <= rect.min.y {
            return out;
        }
        let p = ui.painter_at(rect);
        p.rect_filled(r, 2.0, theme::row());

        // Spelled out. A lone "+" in the corner of an empty window was the
        // only way in, and did not look like one.
        // Under the names, and as wide as the row.
        let label = egui::RichText::new("+ Add track").color(theme::text_dim());
        let r = r.with_min_x(r.min.x + 6.0);
        let button = egui::Button::new(label).frame(false).min_size(r.size());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        egui::containers::menu::MenuButton::from_button(button)
            .ui(&mut child, |ui| {
                self.new_tracks(ui, &mut out);
            })
            .0
            .on_hover_text("Add a track");
        out
    }

    /// The kinds of track there are to add, and what a new one is like.
    fn new_tracks(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        for (id, label) in [
            ("track.add-midi", "MIDI Track"),
            ("track.add-drums", "Drum Track"),
            ("track.add-audio", "Audio Track"),
            ("track.add-bus", "Bus"),
            ("track.add-external", "External Instrument"),
            ("reference.add", "Reference Song…"),
        ] {
            if ui.button(label).clicked() {
                out.push(Intent::act(id));
                ui.close();
            }
        }
        ui.separator();
        out.extend(saved_tracks(ui, self.saved_tracks));
        ui.separator();
        if offer::tick(ui, "New Tracks Get a Random Colour", "audio.random-colours") {
            out.push(Intent::act("audio.random-colours"));
        }
    }

    /// The master channel's row: its name, to pick it by, and the chip that
    /// folds its lanes. It has no clips, and its fader is in the mixer.
    fn masters_header(&self, ui: &Ui, p: &egui::Painter, r: Rect, fill: Color32) -> Vec<Intent> {
        let mut out = Vec::new();
        let t = &self.doc.master.strip;
        let picked = self.sel.has_strip(t.id);
        p.rect_filled(r, 2.0, fill);
        p.text(
            r.left_center() + vec2(6.0, 0.0),
            Align2::LEFT_CENTER,
            &t.name,
            FontId::proportional(12.0),
            match picked {
                true => theme::text(),
                false => theme::text_dim(),
            },
        );
        let click = ui.interact(r, ui.id().with("hdr-master"), Sense::click());
        crate::a11y::toggle(&click, format!("Track {}", t.name), picked);
        let chip = Rect::from_center_size(r.right_center() - vec2(17.0, 0.0), vec2(22.0, 15.0));
        let on = self.open.contains(&t.id);
        let (chip, tip) = (chip.intersect(r), crate::abbrev::AUTOMATION.text());
        let fold = lit_chip(ui, p, chip, chip_id(t.id, 3), "A", on, theme::lane_curve());
        let fold = fold.on_hover_text(tip);
        crate::a11y::toggle(&fold, format!("Automation {}", t.name), on);
        if click.clicked() || fold.clicked() {
            let mut sel = self.sel.clone();
            sel.select_track(t.id);
            out.push(Intent::cursor(Edit::Selection(sel)));
        }
        if fold.clicked() {
            out.push(Intent::act("view.toggle-automation"));
        }
        out
    }

    /// The mute / solo / arm / automation row on a track header.
    ///
    /// Each is an action, not a command: `track.toggle-mute-selected` already
    /// knows how to make a mixed selection agree, and going through the
    /// registry means the header and the palette cannot disagree about what
    /// "mute" does. The interaction tests click each chip, since a mistyped id
    /// would only fail at runtime.
    fn strip_chips(&self, ui: &Ui, r: Rect, t: &Track) -> Vec<Intent> {
        let mut out = Vec::new();
        // A row with no room for a line of them has the ones that are on, over
        // the end of the name: a muted track must not look like any other.
        let short = r.height() < 34.0;
        let y = match short {
            true => r.center().y - 7.5,
            false => r.max.y - 18.0,
        };
        let open = self.open.contains(&t.id);
        // Lit while the track is muted *here*, if its mute is drawn on a lane.
        let target = applause_model::automation::AutomationTarget::TrackMute;
        let muted = crate::strip::reads(t, target, self.transient.playhead).0 >= 0.5;
        let silenced = !muted && self.silenced.contains(&t.id);
        let mut chips = vec![
            ("M", muted, theme::mute_on(), "track.toggle-mute-selected"),
            ("S", t.solo, theme::solo_on(), "track.toggle-solo-selected"),
            ("R", t.arm, theme::arm_on(), "track.toggle-arm-selected"),
            // A *view* verb, so it does not edit the project — except on a
            // track with no lanes, where it adds the gain lane it is about to
            // show.
            ("A", open, theme::lane_curve(), "view.toggle-automation"),
        ];
        if t.kind == TrackKind::Midi {
            let written = self.note_rows.contains_key(&t.id);
            chips.push(("N", written, theme::lane_curve(), "view.toggle-inline"));
        }
        // A bus that others play into has, where a track is armed, what folds
        // them away under it.
        let folded = self.shown.behind(t.id) > 0;
        let group = t.kind == TrackKind::Bus && self.doc.gathers(t.id);
        if group {
            let glyph = if folded { "▸" } else { "▾" };
            chips[2] = (glyph, folded, theme::lane_curve(), "track.toggle-fold-selected");
        }
        // Only where there is something to show.
        if crate::takes::rows(t) > 0 {
            let shown = self.takes_open.contains(&t.id);
            chips.push(("T", shown, theme::lane_curve(), "view.toggle-takes"));
        }
        // Which of its versions is on the timeline, of a track that has several.
        let at = t.versions.iter().position(|v| Some(v.id) == t.version);
        let of = at.map(|i| (format!("{}/{}", i + 1, t.versions.len()), &t.versions[i].name));
        if let Some((n, _)) = &of {
            chips.push((n, false, theme::lane_curve(), "version.next"));
        }
        let chips = chips.into_iter().enumerate();
        let mut chips: Vec<_> = match short {
            true => (chips.filter(|(_, (g, on, ..))| {
                let fold = matches!(*g, "▸" | "▾");
                fold || (*on || *g == "M" && silenced) && matches!(*g, "M" | "S" | "R")
            }))
            .collect(),
            false => chips.collect(),
        };
        if t.kind == applause_model::track::TrackKind::Bus {
            chips.retain(|(i, _)| !short || group || *i != 2);
        }
        let all = chips.len();
        // Narrower where there are many of them, so that there is room for all.
        let most = chips.last().map_or(1, |(i, _)| i + 1) as f32;
        let w = ((r.width() - 6.0) / most - 3.0).clamp(10.0, 22.0);
        for (place, (i, (glyph, on, color, action))) in chips.into_iter().enumerate() {
            let x = match short {
                true => r.max.x - 6.0 - (all - place) as f32 * (w + 3.0),
                false => r.min.x + 6.0 + i as f32 * (w + 3.0),
            };
            let cr = Rect::from_min_size(pos2(x, y), vec2(w, 15.0));
            if cr.max.x > r.max.x + 0.5 {
                break;
            }
            // A bus records nothing, so it has no button that says it might.
            // Its place is kept, so that the others stay where they are on
            // every row.
            if glyph == "R" && t.kind == applause_model::track::TrackKind::Bus {
                continue;
            }
            let (what, tip) = match glyph {
                "M" if silenced => ("Mute", crate::strip::SILENCED.into()),
                "M" => ("Mute", crate::abbrev::MUTE.text()),
                "S" => (
                    "Solo",
                    crate::abbrev::SOLO.with("Ctrl+click: solo only this"),
                ),
                "R" => ("Arm", crate::abbrev::ARM.text()),
                "▸" | "▾" => ("Fold", fold_tip(self.shown.behind(t.id))),
                "A" => ("Automation", crate::abbrev::AUTOMATION.text()),
                "N" => ("Notes", crate::abbrev::NOTES.text()),
                "T" => ("Takes", crate::abbrev::TAKES.text()),
                _ => (
                    "Version",
                    format!(
                        "{}. Click for the next version of this track's timeline; \
                         right-click the track for all of them",
                        of.as_ref().map_or("", |(_, name)| name.as_str()),
                    ),
                ),
            };
            let p = ui.painter_at(r);
            let resp =
                lit_chip(ui, &p, cr, chip_id(t.id, i), glyph, on, color).on_hover_text(tip);
            crate::a11y::toggle(&resp, format!("{what} {}", t.name), on);
            if glyph == "M" && silenced {
                crate::strip::silenced(&p, cr);
            }
            if resp.clicked() {
                // Select the track first, so M mutes *this* track.
                let mut sel = self.sel.clone();
                if !sel.tracks().contains(t.id) {
                    sel.select_track(t.id);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
                out.push(Intent::act(exclusive(ui, glyph, action)));
            }
        }
        out
    }

    // -- the ruler --------------------------------------------------------

    /// What the timeline is even in, before the ruler: a click changes it.
    fn evenness(&self, ui: &Ui, ruler: Rect) -> Option<Intent> {
        let seconds = self.view.clock.is_some();
        let (says, tip) = match seconds {
            true => (
                "Seconds",
                "Even in seconds: bars are drawn to fit the audio.\nClick for even in beats.",
            ),
            false => (
                "Beats",
                "Even in beats: audio is drawn to fit the bars.\nClick for even in seconds.",
            ),
        };
        let p = ui.painter();
        let font = FontId::proportional(10.0);
        let text = p.layout_no_wrap(says.into(), font, Color32::PLACEHOLDER);
        let at = pos2(ruler.min.x - 8.0, ruler.center().y);
        let r = Align2::RIGHT_CENTER.anchor_size(at, text.size());
        let button = r.expand2(vec2(4.0, 2.0));
        let resp = ui.interact(button, evenness_id(), Sense::click());
        let mut asked = Vec::new();
        resp.context_menu(|ui| self.about_time(ui, &mut asked));
        let (fill, ink) = match resp.hovered() {
            true => (theme::row_focus(), theme::text()),
            false => (theme::row(), theme::text_dim()),
        };
        p.rect_filled(button, 2.0, fill);
        p.galley(r.min, text, ink);
        crate::a11y::toggle(&resp, "Timeline Even in Seconds", seconds);
        let resp = resp.on_hover_text(tip);
        resp.clicked().then(|| Intent::act("view.toggle-seconds"))
    }

    fn paint_ruler(&self, ui: &Ui, rect: Rect, lines: &[grid::Line]) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::row_alt());
        if let Some((from, to)) = self.sel.span() {
            let x = |t| rect.min.x + self.view.x_of(t);
            let r = Rect::from_x_y_ranges(x(from)..=x(to), rect.y_range()).intersect(rect);
            if r.is_positive() {
                p.rect_filled(r, 0.0, theme::selected().gamma_multiply(0.22));
            }
            self.stretch_ends(&p, rect);
        }

        // Number every bar line the grid kept, but only where there is room
        // for the digits — the grid thins by zoom, the labels thin by width.
        let mut last_label = f32::NEG_INFINITY;
        for line in lines {
            let x = (rect.min.x + self.view.x_of(line.at)).round();
            let bar = if line.is_bar() { 1.0 } else { 0.55 };
            p.line_segment(
                [pos2(x, rect.max.y - 7.0 * bar), pos2(x, rect.max.y)],
                Stroke::new(
                    1.0,
                    if line.is_bar() {
                        theme::grid_bar()
                    } else {
                        theme::grid()
                    },
                ),
            );
            if let Some(n) = line.bar {
                if x - last_label >= 32.0 {
                    p.text(
                        pos2(x + 3.0, rect.min.y + 2.0),
                        Align2::LEFT_TOP,
                        n.to_string(),
                        FontId::monospace(10.0),
                        theme::text_dim(),
                    );
                    last_label = x;
                }
            }
        }

        let mut chips: Vec<(Rect, &Marker)> = Vec::new();
        for m in &self.doc.markers {
            let x = rect.min.x + self.view.x_of(m.at);
            if !rect.x_range().contains(x) {
                continue;
            }
            let picked = self.sel.markers().contains(m.id);
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(if picked { 2.0 } else { 1.0 }, theme::marker()),
            );
            // Its name is on its section where those have a lane.
            if self.sections_lane {
                continue;
            }
            // A filled chip rather than bare text, so a marker name does not
            // overprint the bar numbers on the same strip.
            let g = p.layout_no_wrap(m.name.clone(), FontId::proportional(10.0), theme::void());
            let chip =
                Rect::from_min_size(pos2(x + 1.0, rect.min.y + 1.0), g.size() + vec2(6.0, 1.0));
            p.rect_filled(chip, 2.0, theme::marker());
            if picked {
                p.rect_stroke(
                    chip.expand(1.0),
                    2.0,
                    Stroke::new(1.0, theme::selected()),
                    egui::StrokeKind::Outside,
                );
            }
            p.galley(chip.min + vec2(3.0, 0.0), g, theme::void());
            chips.push((chip, m));
        }

        let x = rect.min.x + self.view.x_of(self.transient.playhead);
        if rect.x_range().contains(x) {
            p.line_segment(
                [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                Stroke::new(1.5, theme::playhead()),
            );
        }

        // The ruler's own strip is registered *first*, so the marker chips are
        // on top of it: a later widget wins an overlap, and a click on a chip
        // never reaches the ruler.
        let ruler = ui.interact(rect, ui.id().with("ruler"), Sense::click_and_drag());

        for (chip, m) in &chips {
            let resp = ui
                .interact(
                    *chip,
                    ui.id().with(("marker", m.id.get())),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            crate::a11y::button(&resp, format!("Marker {}", m.name));

            // A click both selects and goes there. Selecting is what makes
            // "Rename Marker…" mean *this* one.
            if resp.clicked() {
                let mut sel = self.sel.clone();
                sel.select_marker(m.id);
                out.push(Intent::cursor(Edit::Selection(sel)));
                out.push(Intent::Live(TransientCommand::Locate { at: m.at }));
            }

            // Dragging previews and commits once, like a clip. Anchored on the
            // tick the press started at, so a chip grabbed by its far end does
            // not jump; kept in egui's temp store for the life of the gesture,
            // like [`Grab`], because the press origin is gone by `drag_stopped`.
            let key = ui.id().with(("marker-from", m.id.get()));
            let tick = |x: f32| self.snap.nearest(self.view.tick_at(x - rect.min.x));
            if resp.drag_started() {
                // `press_origin`, not the pointer, which has already moved past
                // the drag threshold.
                if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                    let from = self.view.tick_at(origin.x - rect.min.x);
                    ui.data_mut(|d| d.insert_temp(key, from.0));
                }
            }
            let from: Option<i64> = ui.data(|d| d.get_temp(key));
            if let (Some(pos), Some(from)) = (resp.interact_pointer_pos(), from) {
                let from = self.snap.nearest(MusicalTime(from));
                let at = (m.at + tick(pos.x) - from).max(MusicalTime::ZERO);
                if resp.dragged() {
                    hold::say(ui, rect, &[FREE]);
                    let x = rect.min.x + self.view.x_of(at);
                    p.line_segment(
                        [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                        Stroke::new(1.5, theme::selected()),
                    );
                }
                if resp.drag_stopped() {
                    ui.data_mut(|d| d.remove_temp::<i64>(key));
                    if at != m.at && !crate::keys::abandoned(ui.ctx()) {
                        out.push(Intent::Command(vec![
                            MarkerCommand::Move { id: m.id, at }.into()
                        ]));
                    }
                }
            }

            // The verbs that act on a marker, on its right-click menu (a left
            // click already selects and locates). Each runs through the
            // registry, like its menu row and palette entry.
            resp.context_menu(|ui| {
                let mut sel = self.sel.clone();
                sel.select_marker(m.id);
                for (id, label) in [
                    ("marker.rename-selected", "Rename…"),
                    ("marker.move-selected-to-playhead", "Move to Playhead"),
                    ("marker.remove-selected", "Remove"),
                ] {
                    if offer::row(ui, label, id) {
                        // The selection first: these verbs act on it.
                        out.push(Intent::cursor(Edit::Selection(sel.clone())));
                        out.push(Intent::act(id));
                    }
                }
            });
        }

        out.extend(self.loop_brackets(ui, rect, &ruler, &p));
        out.extend(self.ruler_menu(ui, rect, &ruler));

        // Clicking the ruler locates — transport, so neither undoable nor
        // saved. Not with Alt held, which draws a loop region instead.
        if let Some(pos) = ruler.interact_pointer_pos() {
            if (ruler.clicked() || ruler.dragged()) && !ui.input(|i| i.modifiers.alt) {
                let at = self.view.tick_at(pos.x - rect.min.x);
                out.push(Intent::Live(TransientCommand::Locate { at }));
            }
        }
        out
    }

    /// Right-click the ruler: what can be done *at this point in the song*.
    ///
    /// Everything here was reachable, and none of it from here: a marker went
    /// in at the playhead from the Transport menu, and a loop was an alt-drag
    /// nobody is told about. (A marker chip has a menu of its own, and wins
    /// the click.)
    /// The switches of the time axis itself: how it is laid out, whether it keeps
    /// up with the song, and what is shown along it.
    fn about_time(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        for (label, verb) in [
            ("Timeline Even in Seconds", "view.toggle-seconds"),
            ("Follow the Playhead", "view.toggle-follow"),
        ] {
            if offer::tick(ui, label, verb) {
                out.push(Intent::act(verb));
            }
        }
        let (_, inner) = crate::transport::staying_under("Show on the Timeline").ui(ui, offer::shows);
        out.extend(inner.into_iter().flat_map(|i| i.inner).map(Intent::act));
    }

    /// The names at the left of the ruler and of the lanes under it: a right-click
    /// on any of them is about what is shown there.
    fn names_menu(&self, ui: &Ui, names: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let resp = ui.interact(names, crate::pane::id("lane-names"), Sense::click());
        crate::a11y::button(&resp, "What the timeline shows");
        let resp = resp.on_hover_text("Right-click: what is shown here");
        let menu = egui::Popup::context_menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        if let Some(asked) = menu.show(offer::shows) {
            out.extend(asked.inner.into_iter().map(Intent::act));
        }
        out
    }

    fn ruler_menu(&self, ui: &Ui, rect: Rect, ruler: &Response) -> Vec<Intent> {
        let mut out = Vec::new();
        // Where the press was, kept while the menu is open: by the time a row
        // is clicked the pointer is on the menu and not on the ruler.
        let key = ui.id().with("ruler-menu-at");
        if ruler.secondary_clicked() {
            if let Some(pos) = ruler.interact_pointer_pos() {
                let at = self.on_bars(self.snap, pos.x - rect.min.x);
                ui.data_mut(|d| d.insert_temp(key, at.0.max(0)));
            }
        }
        let Some(at) = ui.data(|d| d.get_temp::<i64>(key)).map(MusicalTime) else {
            return out;
        };
        let here = Intent::Live(TransientCommand::Locate { at });
        ruler.context_menu(|ui| {
            self.about_time(ui, &mut out);
            ui.separator();
            // The two that are the playhead's verbs, with the playhead put
            // here first: the marker one asks for its name in the palette.
            for (label, verb) in [
                ("Play from Here", "transport.play"),
                ("Add Marker Here…", "marker.add-at-playhead"),
                ("Add Tempo Change Here…", "tempo.add-segment-at-playhead"),
                ("Add Time Signature Here…", "tempo.add-time-signature-at-playhead"),
            ] {
                if ui.button(label).clicked() {
                    out.push(here.clone());
                    out.push(Intent::act(verb));
                    ui.close();
                }
            }
            ui.separator();
            let set = |out: &mut Vec<Intent>,
                       ui: &mut Ui,
                       label: &str,
                       ok: bool,
                       cmd: TransportCommand| {
                if ui.add_enabled(ok, egui::Button::new(label)).clicked() {
                    out.push(Intent::Command(vec![cmd.into()]));
                    ui.close();
                }
            };
            match self.doc.loop_region {
                // An end is moved, and stays an end: not past the other one.
                Some((start, end)) => {
                    set(
                        &mut out,
                        ui,
                        "Loop Starts Here",
                        at < end,
                        TransportCommand::SetLoop { start: at, end },
                    );
                    set(
                        &mut out,
                        ui,
                        "Loop Ends Here",
                        at > start,
                        TransportCommand::SetLoop { start, end: at },
                    );
                    set(
                        &mut out,
                        ui,
                        "Clear Loop",
                        true,
                        TransportCommand::ClearLoop,
                    );
                    ui.separator();
                    let label = "Send What Is in the Loop to the Looper";
                    if ui.button(label).clicked() {
                        let ask = applause_session::LoopAsk::SendRange {
                            tracks: self.doc.tracks.iter().map(|t| t.id).collect(),
                            from: start,
                            until: end,
                        };
                        out.push(ask.into());
                        ui.close();
                    }
                }
                None => {
                    let end = at + self.doc.tempo.ticks_per_bar(at);
                    set(
                        &mut out,
                        ui,
                        "Loop a Bar from Here",
                        true,
                        TransportCommand::SetLoop { start: at, end },
                    );
                }
            }
            // The punch: where a pass records.
            ui.separator();
            let place = crate::punch::place(&self.doc.tempo, at);
            match self.doc.punch {
                Some((start, end)) => {
                    set(
                        &mut out,
                        ui,
                        &format!("Punch In Here ({place})"),
                        at < end,
                        TransportCommand::SetPunch { start: at, end },
                    );
                    set(
                        &mut out,
                        ui,
                        &format!("Punch Out Here ({place})"),
                        at > start,
                        TransportCommand::SetPunch { start, end: at },
                    );
                    set(
                        &mut out,
                        ui,
                        "Clear Punch",
                        true,
                        TransportCommand::ClearPunch,
                    );
                }
                None => {
                    let end = at + self.doc.tempo.ticks_per_bar(at);
                    set(
                        &mut out,
                        ui,
                        &format!("Punch a Bar from Here ({place})"),
                        true,
                        TransportCommand::SetPunch { start: at, end },
                    );
                }
            }
            if self.sel.span().or(self.doc.loop_region).is_some() {
                ui.separator();
                self.time_rows(ui, &mut out);
            }
        });
        out
    }

    /// The loop region on the ruler: **alt-drag** anywhere draws a new one,
    /// and each **end** can be dragged on its own.
    ///
    /// Each drag is one undo entry and live while it happens — the first frame
    /// is a `Command` and the rest are `Amend`s, like a fader — so the
    /// transport already loops where you are pointing before you let go.
    fn loop_brackets(
        &self,
        ui: &Ui,
        rect: Rect,
        ruler: &Response,
        p: &egui::Painter,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let tick = |x: f32| self.on_bars(self.snap, x - rect.min.x);
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        // Along the bottom edge, under the bar numbers and the marker chips.
        let (top, bottom) = (rect.max.y - LOOP_BAR_H, rect.max.y);

        // -- drawing what is set
        // The punch: where a pass records, in the colour of Record, along
        // the top edge so that it and the loop can both be seen.
        //
        // Each end is dragged on its own, like the loop's, and says where it
        // is in bars and beats.
        if let Some((from, to)) = self.doc.punch {
            let band = Rect::from_min_max(
                pos2(x_of(from), rect.min.y),
                pos2(x_of(to), rect.min.y + 3.0),
            );
            if band.max.x > rect.min.x && band.min.x < rect.max.x {
                p.rect_filled(band.intersect(rect), 0.0, theme::arm_on());
            }
            for (i, at) in [from, to].into_iter().enumerate() {
                let x = x_of(at);
                if !rect.x_range().contains(x) {
                    continue;
                }
                // A flag at each end, turned inwards.
                let (a, b) = match i {
                    0 => (x, x + 1.5),
                    _ => (x - 1.5, x),
                };
                p.rect_filled(
                    Rect::from_min_max(pos2(a, rect.min.y), pos2(b, rect.min.y + PUNCH_H)),
                    0.0,
                    theme::arm_on(),
                );
                let grip = Rect::from_min_max(
                    pos2(x - LOOP_GRIP, rect.min.y),
                    pos2(x + LOOP_GRIP, rect.min.y + PUNCH_H),
                );
                let id = ui.id().with(("punch-edge", i));
                let (what, other) = match i {
                    0 => ("Punch in", to),
                    _ => ("Punch out", from),
                };
                let resp = ui
                    .interact(grip, id, Sense::drag())
                    .on_hover_cursor(CursorIcon::ResizeHorizontal)
                    .on_hover_text(format!(
                        "{what}: {}. Recording is from {} to {}. Drag to move it.",
                        crate::punch::place(&self.doc.tempo, at),
                        crate::punch::place(&self.doc.tempo, from),
                        crate::punch::place(&self.doc.tempo, to),
                    ));
                if let (Some(pos), true) = (resp.interact_pointer_pos(), resp.dragged()) {
                    hold::say(ui, rect, &[FREE]);
                    let now = tick(pos.x).at_least_zero();
                    let (start, end) = (now.min(other), now.max(other));
                    if end > start {
                        let cmd = TransportCommand::SetPunch { start, end }.into();
                        out.push(match ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                            true => Intent::Amend(vec![cmd]),
                            false => {
                                ui.data_mut(|d| d.insert_temp(id, true));
                                Intent::Command(vec![cmd])
                            }
                        });
                    }
                    // Said where the hand is, while it moves.
                    p.text(
                        pos2(x_of(now) + 4.0, rect.min.y + 1.0),
                        Align2::LEFT_TOP,
                        format!("{what} {}", crate::punch::place(&self.doc.tempo, now)),
                        FontId::proportional(10.0),
                        theme::arm_on(),
                    );
                }
                if resp.drag_stopped() {
                    ui.data_mut(|d| d.remove_temp::<bool>(id));
                }
            }
        }
        if let Some((from, to)) = self.doc.loop_region {
            let band = Rect::from_min_max(pos2(x_of(from), top), pos2(x_of(to), bottom));
            if band.max.x > rect.min.x && band.min.x < rect.max.x {
                p.rect_filled(band.intersect(rect), 0.0, theme::loop_bar());
            }
            for (i, at) in [from, to].into_iter().enumerate() {
                let x = x_of(at);
                if !rect.x_range().contains(x) {
                    continue;
                }
                p.line_segment(
                    [pos2(x, rect.min.y), pos2(x, bottom)],
                    Stroke::new(1.5, theme::loop_bar()),
                );
                // The grab target is wider than the line it moves.
                let grip = Rect::from_min_max(
                    pos2(x - LOOP_GRIP, top - LOOP_GRIP),
                    pos2(x + LOOP_GRIP, bottom),
                );
                let id = ui.id().with(("loop-edge", i));
                let resp = ui
                    .interact(grip, id, Sense::drag())
                    .on_hover_cursor(CursorIcon::ResizeHorizontal);
                if let Some(pos) = resp.interact_pointer_pos() {
                    if resp.dragged() {
                        hold::say(ui, rect, &[FREE]);
                        // The dragged edge moves and the other stays; dragging
                        // one end past the other flips them.
                        let other = if i == 0 { to } else { from };
                        let now = tick(pos.x);
                        let (start, end) = (now.min(other), now.max(other));
                        if end > start {
                            out.push(self.set_loop(ui, id, start, end));
                            self.say_loop(ui, rect, pos, (start, end));
                        }
                    }
                }
                if resp.drag_stopped() {
                    ui.data_mut(|d| d.remove_temp::<bool>(id));
                }
            }
        }

        // -- drawing a new one
        // Alt is what draws it, so it is on the grid with Alt held.
        let mut snap = self.snap;
        snap.suspended = false;
        let tick = |x: f32| self.on_bars(snap, x - rect.min.x);
        let id = ui.id().with("loop-draw");
        if ruler.drag_started() && ui.input(|i| i.modifiers.alt) {
            // `press_origin`, not the pointer, which has already moved past
            // the drag threshold.
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                ui.data_mut(|d| d.insert_temp(ui.id().with("loop-from"), tick(origin.x).0));
            }
        }
        let from: Option<i64> = ui.data(|d| d.get_temp(ui.id().with("loop-from")));
        if let (Some(pos), Some(from)) = (ruler.interact_pointer_pos(), from) {
            let (a, b) = (MusicalTime(from), tick(pos.x));
            let (start, end) = (a.min(b), a.max(b));
            if ruler.dragged() && end > start {
                out.push(self.set_loop(ui, id, start, end));
                self.say_loop(ui, rect, pos, (start, end));
            }
            if ruler.drag_stopped() {
                ui.data_mut(|d| d.remove_temp::<i64>(ui.id().with("loop-from")));
                ui.data_mut(|d| d.remove_temp::<bool>(id));
            }
        }
        out
    }

    /// On the grid, or on the line of a bar that is a few points away: a loop and a
    /// punch are of whole bars nearly always, and the grid can be much finer.
    fn on_bars(&self, snap: Snap, x: f32) -> MusicalTime {
        let (map, at) = (&self.doc.tempo, self.view.tick_at(x));
        let bar = map.start_of_bar(map.bar_beat_at(at).bar);
        let near = |bar: &MusicalTime| (self.view.x_of(*bar) - x).abs() < BAR_NEAR;
        let bar = [bar, map.next_bar(at)].into_iter().filter(near);
        let bar = bar.min_by_key(|bar| (*bar - at).0.abs());
        bar.filter(|_| snap.active()).unwrap_or_else(|| snap.nearest(at))
    }

    /// Where the loop is, beside the hand that draws it.
    fn say_loop(&self, ui: &Ui, rect: Rect, at: egui::Pos2, span: (MusicalTime, MusicalTime)) {
        let words = format!("loop {}", in_words(&self.doc.tempo, span));
        crate::beside::show(ui, rect, at, &words);
    }

    /// One frame of a loop drag: the first is an undo entry, the rest join it.
    fn set_loop(&self, ui: &Ui, id: egui::Id, start: MusicalTime, end: MusicalTime) -> Intent {
        let cmd = TransportCommand::SetLoop { start, end }.into();
        match ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
            true => Intent::Amend(vec![cmd]),
            false => {
                ui.data_mut(|d| d.insert_temp(id, true));
                Intent::Command(vec![cmd])
            }
        }
    }
}

/// What the pointer is over.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Hit {
    track: TrackId,
    clip: ClipId,
    start: MusicalTime,
    len: MusicalTime,
    /// Which of its zones. A MIDI clip only ever answers `Body` or `Edge`: it
    /// has no mix to grab.
    part: Part,
}

/// An audio clip's mix — the four numbers a gesture on its face can change.
///
/// A gesture in flight is one of these ([`Proposed`]): the painter draws from
/// it, and the commit compares it against the document to decide what
/// changed. One value, two readers, so the picture and the command cannot
/// disagree.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Mix {
    gain_db: f32,
    fade_in: MusicalTime,
    fade_out: MusicalTime,
    offset: i64,
}

impl Mix {
    fn of(c: &AudioClip) -> Self {
        Self {
            gain_db: c.gain_db,
            fade_in: c.fade_in,
            fade_out: c.fade_out,
            offset: c.offset_samples,
        }
    }
}

/// What the gesture in flight proposes for one clip, recomputed every frame
/// from the grab and the pointer. See [`Mix`].
#[derive(Clone, Copy, PartialEq, Debug)]
struct Proposed {
    clip: ClipId,
    track: TrackId,
    mix: Mix,
}

/// Where a move or resize in flight would put its clips — the painter's
/// picture and the commit's batch, from one value.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Placing {
    /// The selection, `delta` along and `shift` tracks down. `shift` is
    /// already zero where the selection could not land.
    Move {
        delta: MusicalTime,
        shift: isize,
        copy: bool,
        linked: bool,
    },
    /// A clip, or the selection it is in, over and over until `to`.
    Repeat {
        clip: ClipId,
        to: MusicalTime,
        linked: bool,
    },
    /// The left or right side of a clip gone by `delta`, and of every selected
    /// clip if `all`; none of them left shorter than `least`.
    Resize {
        clip: ClipId,
        left: bool,
        delta: MusicalTime,
        all: bool,
        least: MusicalTime,
    },
}

/// A batch that made clips, and those held after it, as Duplicate does.
fn held(
    cmds: Vec<applause_model::document::Command>,
    made: Vec<(TrackId, ClipId)>,
) -> Vec<Intent> {
    if cmds.is_empty() {
        return Vec::new();
    }
    let mut held = Selection::new();
    made.into_iter().for_each(|(track, clip)| held.add_clip(track, clip));
    vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(held))]
}

/// A track row's clip bodies, in screen points.
fn body_rect(canvas: Rect, band: Band) -> Rect {
    let (y0, y1) = body_span(band.top, band.h);
    Rect::from_min_size(
        pos2(canvas.min.x, canvas.min.y + y0),
        vec2(canvas.width(), y1 - y0),
    )
}

/// Whether the modifier that lets a dragged clip go free of the grid is
/// held: Alt, as in the roll.
fn free(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.alt)
}

/// The shortest a drag may make a clip: one grid step, or that and no more than
/// a beat when it is off the grid. A zero-length clip would be lost behind its
/// own left edge.
fn min_len(snap: Snap) -> MusicalTime {
    match snap.active() {
        true => snap.grid,
        false => snap.grid.clamp(SHORTEST, MusicalTime::BEAT),
    }
}

/// Where the track whose header is being dragged is kept.
fn carried_key() -> egui::Id {
    crate::pane::id("header-carried")
}

/// Where a gesture in flight is kept. One function, because several methods
/// name this id.
fn grab_key(ui: &Ui) -> egui::Id {
    ui.id().with("arrange-grab")
}

/// The vertical extent of a track row's clip bodies, in canvas-local points.
/// Shared by the painter and the hit test, so they cannot disagree.
fn body_span(top: f32, h: f32) -> (f32, f32) {
    (top + 1.0, top + h - 1.0)
}

/// Whether an audio clip `w` × `h` points is big enough to be drawn with its
/// mix controls — and therefore whether they can be grabbed. One function for
/// [`part_at`] and [`Arrange::paint_clips`], so what is not drawn cannot be
/// grabbed.
fn has_mix(w: f32, h: f32) -> bool {
    w >= MIN_MIX_W && h >= MIN_MIX_H
}

/// The gain slider's travel inside a clip's face, from just under the fade
/// handles to just above the bottom edge. The painter and the gesture both use
/// it, so the drag measures the pixels you are looking at.
fn gain_span(top: f32, bottom: f32) -> (f32, f32) {
    (top + HANDLE_H, bottom - 3.0)
}

/// Which zone of a clip's face `x` is in.
///
/// `left`/`right` are the clip's edges and `in_x`/`out_x` its two fade
/// endpoints, all in the same horizontal coordinate; `dy` is how far the
/// pointer is below the top of the clip's face; `w` and `h` are the clip's
/// *true* size, which is what decides whether it has a face at all.
///
/// The order is the design:
///
/// 1. **The fade handles, and only in the [`HANDLE_H`] strip.** They are
///    grabbed at the fade's current endpoint rather than at the corner, so a
///    drag starts from the length the fade already has.
/// 2. **The nearer of the two**, when both are in range: on a narrow clip the
///    grab zones overlap, and a fixed "in wins" would make fade-out
///    unreachable.
/// 3. **The left side**, a strip too narrow to be in the way; the gain slider
///    beside it; the right side; the two grips beside those; and then the body.
#[allow(clippy::too_many_arguments)]
fn part_at(x: f32, dy: f32, left: f32, right: f32, in_x: f32, out_x: f32, w: f32, h: f32) -> Part {
    let edge = EDGE_W.min(w / 3.0);
    if !has_mix(w, h) {
        // Too small to have drawn a slider or a handle.
        return match () {
            _ if x >= right - edge => Part::Edge(false),
            _ if x <= left + EDGE_W.min(w / 4.0) => Part::Edge(true),
            _ => Part::Body,
        };
    }
    if dy <= HANDLE_H {
        let (din, dout) = ((x - in_x).abs(), (x - out_x).abs());
        if din <= FADE_GRIP || dout <= FADE_GRIP {
            return Part::Fade(if din <= dout { Side::In } else { Side::Out });
        }
    }
    if x <= left + SIDE_W {
        return Part::Edge(true);
    }
    if x <= left + SIDE_W + GAIN_W.min(w / 3.0) {
        return Part::Gain;
    }
    if x >= right - edge {
        return Part::Edge(false);
    }
    stretch::grip_at(x, dy, left, right, h).map_or(Part::Body, Part::Stretch)
}

/// A clip gain in dB → how far up its slider sits, `0` at the bottom edge and
/// `1` at the top. See [`GAIN_FLOOR`].
fn gain_travel(db: f32) -> f32 {
    ((db - GAIN_FLOOR) / (GAIN_CEIL - GAIN_FLOOR)).clamp(0.0, 1.0)
}

/// The inverse, so a slider put back where it was picked up reads the same dB.
fn gain_value(travel: f32) -> f32 {
    GAIN_FLOOR + travel.clamp(0.0, 1.0) * (GAIN_CEIL - GAIN_FLOOR)
}

/// The length a fade drag proposes, from the pointer: measured from the fade's
/// own end of the clip, and clamped into the clip so the handle stays findable.
fn fade_len(side: Side, start: MusicalTime, len: MusicalTime, at: MusicalTime) -> MusicalTime {
    let raw = match side {
        Side::In => at.0 - start.0,
        Side::Out => (start.0 + len.0) - at.0,
    };
    MusicalTime(raw.clamp(0, len.0))
}

/// Whether a cut at `at` would divide a clip, rather than shave nothing off
/// one of its ends.
///
/// `ops::clips::split` enforces the rule itself; this decides whether the
/// knife's line goes bright, so it must agree with the op (a test holds it
/// to the op's condition).
fn cuts(at: MusicalTime, start: MusicalTime, len: MusicalTime) -> bool {
    at.0 > start.0 && at.0 < start.0 + len.0
}

/// An equal-power fade's gain at `t` of the way through it, `0` silent and `1`
/// open.
///
/// The engine's curve (`ClipPlan::envelope` multiplies by `sin(t · π/2)`),
/// re-derived here because a frontend cannot depend on the engine; a test
/// holds it to the equal-power property.
fn fade_gain(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin()
}

/// Where in the song each column of pixels of a canvas is, in samples: the same
/// for every clip on it, so it is worked out once, and only if there is one to
/// draw a waveform in.
pub(crate) struct Columns<'a> {
    pub(crate) canvas: Rect,
    view: View,
    tempo: &'a applause_time::TempoMap,
    rate: u32,
    at: std::cell::OnceCell<Vec<u64>>,
}

impl<'a> Columns<'a> {
    pub(crate) fn new(
        canvas: Rect,
        view: View,
        tempo: &'a applause_time::TempoMap,
        rate: u32,
    ) -> Self {
        Self {
            canvas,
            view,
            tempo,
            rate,
            at: Default::default(),
        }
    }

    /// The first column there is: a clip goes on for a point past the canvas.
    fn first(&self) -> f32 {
        (self.canvas.min.x - 1.0).ceil()
    }

    /// The columns from the one at `x` on, up to a few past the canvas.
    fn from(&self, x: f32) -> &[u64] {
        let all = self.at.get_or_init(|| {
            let first = self.first();
            let many = (self.canvas.max.x - first).max(0.0) as usize + 4;
            let at = |k: usize| self.view.tick_at(first + k as f32 - self.canvas.min.x);
            let at = |k| self.tempo.ticks_to_samples(at(k), self.rate);
            (0..many).map(at).collect()
        });
        let gone = (x - self.first()).max(0.0) as usize;
        &all[gone.min(all.len())..]
    }
}

/// Where in its source an audio clip is, at whatever sample of the song is asked
/// for.
///
/// * **The read rate** is [`AudioClip::read_rate`]. A clip stretched to twice the
///   length consumes its source half as fast, and one pitched up an octave twice as
///   fast, if it is stretched like tape.
/// * **The offset** is where the clip starts reading, in source frames; it does
///   not scale with the rate. It is passed in rather than read off the clip
///   because a slip in flight has moved it — see [`Proposed`].
/// * **Reversed** walks back from the far end of the region the clip covers,
///   as the engine's reversed read does.
/// * **Before the clip's start** reads as the clip's start.
fn source_frames(
    clip: &AudioClip,
    offset: i64,
    tempo: &applause_time::TempoMap,
    rate: u32,
) -> impl Fn(u64) -> i64 {
    let read = clip.read_rate();
    let start = tempo.ticks_to_samples(clip.start, rate);
    let into = move |at: u64| (at.saturating_sub(start) as f64 * read) as i64;
    let end = tempo.ticks_to_samples(clip.start + clip.len, rate);
    let region = clip.reversed.then(|| into(end));
    move |at| match region {
        None => offset + into(at),
        Some(region) => offset + (region - into(at)).max(0),
    }
}

/// The sound inside an audio clip: one vertical line per pixel column, from the
/// lowest to the highest sample that column covers. The summary
/// ([`applause_session::Peaks`]) has already reduced the audio to buckets; this
/// reduces the buckets to columns.
///
/// The clip's on-screen rect is clamped to the canvas, so a column is mapped
/// through *time* rather than through the rect: x → tick → sample position
/// ([`Columns`]) → source frame ([`source_frames`]).
///
/// It is as tall as it is loud: the clip's gain, its volume line and its fades, as
/// `loud` has them, make it so.
///
/// A clip whose pitch-preserving render has landed is *heard* through WSOLA
/// rather than the varispeed rate, and this still draws what the varispeed
/// read would reach: right about where the drum hit is, approximate about its
/// shape.
pub(crate) fn paint_wave(
    p: &egui::Painter,
    r: Rect,
    columns: &Columns<'_>,
    clip: &AudioClip,
    offset: i64,
    peaks: &applause_session::Peaks,
    loud: &Loud,
    colour: Color32,
) {
    let loud = loud.over(clip, columns);
    let mid = r.center().y;
    let half = (r.height() * 0.5 - 2.0).max(1.0);
    let read = source_frames(clip, offset, columns.tempo, columns.rate);
    // Which moment of the recording that is, if some of them were moved.
    let (plain, rate) = (clip.timing.in_time(), f64::from(columns.rate));
    let frame = |at: u64| match (plain, read(at)) {
        (true, at) => at,
        (false, at) => (clip.timing.played(at as f64 / rate) * rate).round() as i64,
    };

    let first = r.min.x.ceil();
    let many = (r.max.x - first).ceil().max(0.0) as usize;
    let each = columns.from(first).windows(2).take(many);
    let line = |(k, at): (usize, &[u64])| {
        let (left, right) = (frame(at[0]), frame(at[1]));
        let (from, to) = (left.min(right), left.max(right));
        let (lo, hi) = match u64::try_from(to.max(from + 1) - 1) {
            Ok(last) => peaks.span(from.max(0) as u64, last + 1),
            // Before the recording begins.
            Err(_) => (0.0, 0.0),
        };
        let gain = loud(at[0], from);
        let (lo, hi) = ((lo * gain).clamp(-1.0, 1.0), (hi * gain).clamp(-1.0, 1.0));
        (first + k as f32, mid - hi * half, mid - lo * half)
    };
    crate::upright::lines(p, each.enumerate().map(line), colour);
}

/// How loud a clip is from one moment to the next: what its picture is as tall as.
#[derive(Clone, Debug, Default)]
pub(crate) struct Loud {
    gain_db: f32,
    fade_in: MusicalTime,
    fade_out: MusicalTime,
    levels: applause_model::levels::Levels,
}

impl Loud {
    fn of(mix: &Mix, levels: applause_model::levels::Levels) -> Self {
        let Mix { gain_db, fade_in, fade_out, .. } = *mix;
        Self { gain_db, fade_in, fade_out, levels }
    }

    /// What to multiply by, from where that is in the song and in the recording, in samples.
    fn over<'a>(&'a self, clip: &AudioClip, of: &Columns<'_>) -> impl Fn(u64, i64) -> f32 + 'a {
        let at = |t: MusicalTime| of.tempo.ticks_to_samples(t, of.rate) as f32;
        let gain = |db: f32| match db <= applause_model::levels::LEAST {
            true => 0.0,
            false => 10f32.powf(db / 20.0),
        };
        let (whole, rate) = (gain(self.gain_db), f64::from(of.rate));
        // The fades are capped as the engine caps them, if they overlap.
        let fade_in = self.fade_in.min(clip.len);
        let fade_out = self.fade_out.min(clip.len - fade_in);
        let (begin, end) = (at(clip.start), at(clip.start + clip.len));
        let (open, shut) = (at(clip.start + fade_in), at(clip.start + clip.len - fade_out));
        move |song, recording| {
            let mut all = whole;
            if !self.levels.is_empty() {
                all *= gain(self.levels.db_at(recording as f64 / rate));
            }
            let song = song as f32;
            if song < open {
                all *= fade_gain((song - begin) / (open - begin));
            }
            if song > shut {
                all *= fade_gain((end - song) / (end - shut));
            }
            all
        }
    }
}

/// How many segments a drawn fade curve is made of: enough that the corners
/// do not show at the tallest row height.
const FADE_SEGS: usize = 12;

/// Whether `a` goes out over just the stretch in which `b` comes in, which is
/// when the engine plays both (see `applause_engine::timeline`).
fn crosses(a: &AudioClip, b: &AudioClip) -> bool {
    let shared = a.start + a.len - b.start;
    let like = |fade: MusicalTime| (fade.0 - shared.0).abs() <= shared.0 / 50 + 1;
    a.start < b.start
        && shared > MusicalTime::ZERO
        && a.start + a.len < b.start + b.len
        && like(a.fade_out)
        && like(b.fade_in)
}

fn curve(p: &egui::Painter, r: Rect, silent_x: f32, open_x: f32, colour: Color32) {
    let mut prev = pos2(silent_x, r.max.y);
    for i in 1..=FADE_SEGS {
        let t = i as f32 / FADE_SEGS as f32;
        let next = pos2(
            silent_x + (open_x - silent_x) * t,
            r.max.y - fade_gain(t) * r.height(),
        );
        p.line_segment([prev, next], Stroke::new(1.0, colour));
        prev = next;
    }
}

/// One fade: a curve from silence at `silent_x` to open at `open_x`, with a
/// handle at the open end.
///
/// The handle is drawn even when the fade is zero — dim, in the clip's
/// corner — because a grab zone with nothing in it is a feature nobody finds.
fn fade_curve(p: &egui::Painter, r: Rect, silent_x: f32, open_x: f32, on: bool) {
    let colour = match on {
        true => theme::clip_mix(),
        false => theme::clip_mix().gamma_multiply(0.45),
    };
    if on {
        curve(p, r, silent_x, open_x, colour);
    }
    // The handle, at the open end on the clip's top edge, where `part_at`
    // looks for it.
    p.rect_filled(
        Rect::from_center_size(pos2(open_x, r.min.y + 2.0), vec2(7.0, 4.0)),
        1.0,
        colour,
    );
}

/// An audio clip's gain: a slider inside its left edge, and — while it is being
/// dragged — the number.
///
/// A slider rather than a line across the clip, which would read as an
/// automation lane. The number appears only during the gesture; at rest the
/// slider's position is the readout.
fn paint_gain(p: &egui::Painter, r: Rect, db: f32, live: bool) {
    let x = r.min.x + SIDE_W + GAIN_W * 0.5;
    let (top, bottom) = gain_span(r.min.y, r.max.y);
    p.rect_filled(
        Rect::from_min_max(pos2(x - 1.0, top), pos2(x + 1.0, bottom)),
        1.0,
        theme::clip_mix().gamma_multiply(0.3),
    );
    let y = bottom - gain_travel(db) * (bottom - top);
    p.rect_filled(
        Rect::from_center_size(pos2(x, y), vec2(GAIN_W - 2.0, 3.0)),
        1.0,
        theme::clip_mix(),
    );
    if live {
        // On a plate, over the clip's name, which it is drawn across.
        let words = format!("{db:+.1} dB");
        let g = p.layout_no_wrap(words, FontId::proportional(10.0), theme::text());
        let at = pos2(r.min.x + SIDE_W + GAIN_W + 5.0, y - g.size().y * 0.5);
        let plate = Rect::from_min_size(at, g.size()).expand2(vec2(3.0, 1.0));
        p.rect_filled(plate, 2.0, theme::void());
        p.galley(at, g, theme::text());
    }
}

/// The notes inside a MIDI clip body, scaled to the pitches actually present,
/// so a bass part and a hi-hat part are both legible in a short row.
pub(crate) fn paint_notes(p: &egui::Painter, r: Rect, canvas: Rect, clip: &Clip, view: &View) {
    let (lo, hi) = clip
        .notes
        .iter()
        .fold((127u8, 0u8), |(l, h), n| (l.min(n.pitch), h.max(n.pitch)));
    let range = hi.saturating_sub(lo) as f32;
    let span = range.max(MIN_NOTES_SPAN);
    let low = lo as f32 - (span - range) * 0.5;
    // An outline of what there is rather than nothing, in a low row.
    let inner = r.shrink(if r.height() < 20.0 { 1.0 } else { 2.0 });
    let h = (inner.height() / (span + 1.0)).clamp(1.0, 4.0);

    // Through the timeline, not through the rectangle: `r` is the clip clamped
    // to the canvas (see `clip_rect`), so scaling into it would squeeze the
    // notes as the clip scrolled off screen.
    let x_of = |at: MusicalTime| canvas.min.x + view.x_of(MusicalTime(clip.start.0 + at.0));

    // How far along each line of the clip is drawn already: zoomed out, a
    // hundred notes on one spot are one.
    let mut drawn = [f32::NEG_INFINITY; 128];
    let thick = h.max(2.0);
    for n in &clip.notes {
        let x0 = x_of(n.start);
        let x1 = x_of(MusicalTime(n.start.0 + n.len.0));
        if x1 < inner.min.x || x0 > inner.max.x {
            continue;
        }
        let y = inner.max.y - ((n.pitch as f32 - low) / span) * (inner.height() - h) - h;
        let line = ((y - inner.min.y) / thick).max(0.0) as usize;
        let end = &mut drawn[line.min(127)];
        if x1.max(x0 + 1.0) <= *end + 0.5 && x0 >= *end - 1.5 {
            continue;
        }
        *end = x1.max(x0 + 1.0);
        p.rect_filled(
            Rect::from_min_max(
                pos2(x0.max(inner.min.x), y),
                pos2(x1.min(inner.max.x).max(x0 + 1.0), y + h),
            ),
            0.0,
            theme::note(),
        );
    }
}

/// The widget id of the switch before the ruler, by pane.
fn evenness_id() -> egui::Id {
    crate::pane::id("timeline-evenness")
}

/// What a clip's name leaves for its notes, in a row tall enough for both. In a
/// shorter one they share it.
pub(crate) fn under_name(r: Rect, name: Option<&str>) -> Rect {
    match name.is_some() && r.width() >= MIN_LABEL_W && r.height() >= 2.5 * LABEL_H {
        true => r.with_min_y(r.min.y + LABEL_H),
        false => r,
    }
}

/// A clip's name, clipped to its body so a long name cannot spill onto the
/// next clip. There is none where it has none: what it holds can be seen, and
/// its track says what it is.
pub(crate) fn label(p: &egui::Painter, r: Rect, text: &str, inset: f32) {
    // On a strip of its own where there is the room, as notes and waves are
    // drawn up to the top.
    if r.height() >= 2.5 * LABEL_H {
        let strip = r.shrink(1.0).with_max_y(r.min.y + LABEL_H);
        p.rect_filled(strip, 1.0, theme::void().gamma_multiply(0.35));
    }
    p.with_clip_rect(r.intersect(p.clip_rect())).text(
        r.min + vec2(4.0 + inset, 2.0),
        Align2::LEFT_TOP,
        text,
        FontId::proportional(10.0),
        theme::text(),
    );
}

/// How many takes a comped clip is one of, in its top-right corner.
///
/// A stashed take is not in the track's clip list, so without this three
/// passes look like one clip and `Next Take` reads as a verb for something
/// that is not there. Skipped when the clip is too narrow to hold it.
fn take_badge(p: &egui::Painter, r: Rect, takes: usize) {
    const W: f32 = 22.0;
    const H: f32 = 12.0;
    if r.width() < W + 6.0 || r.height() < H + 4.0 {
        return;
    }
    let badge = Rect::from_min_size(pos2(r.max.x - W - 2.0, r.min.y + 2.0), vec2(W, H));
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    p.rect_filled(badge, 2.0, theme::void());
    // Latin-1 `×`: glyphs like `⧉` and `≡` are not in egui's default fonts and
    // render as a tofu box.
    p.text(
        badge.center(),
        Align2::CENTER_CENTER,
        format!("×{takes}"),
        FontId::proportional(9.0),
        theme::text_dim(),
    );
}

/// Why a paste is greyed.
const NO_CLIPS: &str = "No clips have been copied";

/// What a click on a track's M, S or R chip runs: its toggle — except
/// Ctrl+click on S, which solos this track and unsolos every other, as in
/// most DAWs.
pub fn exclusive(ui: &Ui, glyph: &str, action: &'static str) -> &'static str {
    match glyph == "S" && ui.input(|i| i.modifiers.command) {
        true => "track.solo-exclusive-selected",
        false => action,
    }
}

/// A letter to click on a header, in `lit` while what it is for is on.
fn lit_chip(
    ui: &Ui,
    p: &egui::Painter,
    rect: Rect,
    id: egui::Id,
    glyph: &str,
    on: bool,
    lit: Color32,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let (fill, ink) = match (on, resp.hovered()) {
        (true, _) => (lit, Color32::BLACK),
        (false, true) => (theme::row_focus(), theme::text_dim()),
        (false, false) => (theme::row(), theme::text_dim()),
    };
    p.rect_filled(rect, 2.0, fill);
    let font = FontId::monospace(10.0);
    p.text(rect.center(), Align2::CENTER_CENTER, glyph, font, ink);
    resp
}

/// What the button does that folds a group, which stands for `behind` tracks now.
pub fn fold_tip(behind: usize) -> String {
    match behind {
        0 => "Fold the group: the tracks that play into this bus are not shown, here or in \
              the mixer, until it is unfolded"
            .into(),
        1 => "Unfold the group: one track is in it".into(),
        n => format!("Unfold the group: {n} tracks are in it"),
    }
}

/// A track kind's short label, for a track header or a mixer strip.
pub fn kind_label(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Midi => "MIDI",
        TrackKind::Audio => "AUD",
        TrackKind::Bus => "BUS",
    }
}

/// The rows for the tracks saved in `folder`, read as they are shown: they add
/// one, or throw one away. The last looks for some in any file.
fn saved_tracks(ui: &mut Ui, folder: Option<&std::path::Path>) -> Vec<Intent> {
    let mut out = Vec::new();
    let files = folder.and_then(|dir| std::fs::read_dir(dir).ok());
    let mut saved: Vec<(String, std::path::PathBuf)> = (files.into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "applause"))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect();
    saved.sort_by_key(|(name, _)| name.to_lowercase());
    let path = |p: &std::path::Path| {
        let text = p.to_string_lossy().into_owned();
        applause_edit::action::Value::Text(text)
    };
    ui.label(egui::RichText::new("Saved").small().color(theme::text_dim()));
    if saved.is_empty() {
        let how = "none yet: right-click a track's name, Save for Other Songs…";
        ui.label(egui::RichText::new(how).weak());
    }
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        for (name, file) in &saved {
            if ui.button(name).clicked() {
                out.push(Intent::act_with("track.add-saved", path(file)));
                ui.close();
            }
        }
    });
    if ui
        .button("From a File…")
        .on_hover_text("Saved tracks, or every track of another project with what is on it")
        .clicked()
    {
        out.push(Intent::act("track.add-saved"));
        ui.close();
    }
    if !saved.is_empty() {
        ui.menu_button("Delete", |ui| {
            for (name, file) in &saved {
                if ui.button(name).clicked() {
                    out.push(Intent::Forget(file.clone()));
                    ui.close();
                }
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::AudioSource;
    use applause_time::TempoMap;

    const RATE: u32 = 48_000;

    fn clip() -> AudioClip {
        AudioClip::new(
            ClipId(1),
            AudioSource::Take(1),
            MusicalTime::BEAT * 4,
            MusicalTime::BEAT * 4,
            0,
        )
    }

    /// At 120 bpm a beat is half a second.
    fn beat_frames() -> i64 {
        i64::from(RATE) / 2
    }

    fn frame_at(c: &AudioClip, t: &TempoMap, at: MusicalTime) -> i64 {
        source_frames(c, c.offset_samples, t, RATE)(t.ticks_to_samples(at, RATE))
    }

    #[test]
    fn a_plain_clip_reads_its_source_at_one_frame_per_frame() {
        let c = clip();
        let t = TempoMap::default();
        assert_eq!(frame_at(&c, &t, c.start), 0);
        assert_eq!(frame_at(&c, &t, c.start + MusicalTime::BEAT), beat_frames());
    }

    #[test]
    fn the_read_offset_is_where_it_starts_and_does_not_scale() {
        let mut c = clip();
        c.offset_samples = 1000;
        c.stretch = 2.0;
        let t = TempoMap::default();
        assert_eq!(frame_at(&c, &t, c.start), 1000);
        // Twice the length: half the source per beat, and the offset is still
        // one thousand frames rather than five hundred.
        assert_eq!(
            frame_at(&c, &t, c.start + MusicalTime::BEAT),
            1000 + beat_frames() / 2
        );
    }

    #[test]
    fn an_octave_up_consumes_the_source_twice_as_fast() {
        let mut c = clip();
        c.pitch_semitones = 12.0;
        let t = TempoMap::default();
        assert_eq!(
            frame_at(&c, &t, c.start + MusicalTime::BEAT),
            beat_frames() * 2
        );
    }

    #[test]
    fn an_octave_up_at_the_same_length_consumes_no_more_of_it() {
        let mut c = clip();
        (c.pitch_semitones, c.algo) = (12.0, StretchAlgo::Spectral);
        let t = TempoMap::default();
        assert_eq!(frame_at(&c, &t, c.start + MusicalTime::BEAT), beat_frames());
    }

    /// A reversed clip starts at the far end of the region it covers and walks
    /// back to the offset — the same span, read the other way.
    #[test]
    fn reversed_walks_back_from_the_end_of_the_region() {
        let mut c = clip();
        c.offset_samples = 500;
        c.reversed = true;
        let t = TempoMap::default();
        let region = beat_frames() * 4;
        assert_eq!(frame_at(&c, &t, c.start), 500 + region);
        assert_eq!(frame_at(&c, &t, c.start + c.len), 500);
        assert_eq!(
            frame_at(&c, &t, c.start + MusicalTime::BEAT),
            500 + region - beat_frames()
        );
    }

    #[test]
    fn a_column_left_of_the_clip_reads_its_first_frame() {
        let mut c = clip();
        c.offset_samples = 77;
        let t = TempoMap::default();
        assert_eq!(frame_at(&c, &t, MusicalTime::ZERO), 77);
    }

    // -- the clip's face ---------------------------------------------------

    /// A clip 200 points wide and 60 tall, with both fades at zero — so both
    /// handles are in the corners, which is the arrangement the zones have to
    /// survive.
    fn face(x: f32, dy: f32) -> Part {
        part_at(x, dy, 100.0, 300.0, 100.0, 300.0, 200.0, 60.0)
    }

    #[test]
    fn the_fade_handles_own_the_top_strip_and_nothing_below_it() {
        assert_eq!(face(100.0, 1.0), Part::Fade(Side::In));
        assert_eq!(face(300.0, 1.0), Part::Fade(Side::Out));
        assert_eq!(face(100.0, HANDLE_H - 0.5), Part::Fade(Side::In));
        // One point lower and the same pixel is the gain slider's.
        assert_eq!(face(101.0 + SIDE_W, HANDLE_H + 1.0), Part::Gain);
        // And between the slider and nothing is the clip's side.
        assert_eq!(face(101.0, HANDLE_H + 1.0), Part::Edge(true));
    }

    #[test]
    fn a_fade_handle_is_grabbed_at_the_fade_it_already_has() {
        // Fade-in one tenth of the way in: the handle has moved with it, and
        // the clip's own corner is now plain body.
        let at = |x: f32| part_at(x, 2.0, 100.0, 300.0, 120.0, 300.0, 200.0, 60.0);
        assert_eq!(at(120.0), Part::Fade(Side::In));
        assert_eq!(at(150.0), Part::Body);
    }

    #[test]
    fn the_nearer_handle_wins_where_the_two_zones_overlap() {
        // A clip narrower than two grab zones: a fixed "in first" would make
        // the fade-out unreachable.
        let at = |x: f32| part_at(x, 2.0, 100.0, 110.0, 100.0, 110.0, 40.0, 60.0);
        assert_eq!(at(102.0), Part::Fade(Side::In));
        assert_eq!(at(108.0), Part::Fade(Side::Out));
    }

    #[test]
    fn a_clip_too_small_to_draw_its_controls_does_not_answer_to_them() {
        // What is not drawn cannot be grabbed. Narrow, then short, then both:
        // each is a clip whose whole face is move and resize.
        for (w, h) in [(20.0, 60.0), (200.0, 20.0), (20.0, 20.0)] {
            let edge = EDGE_W.min(w / 3.0);
            let at = |x: f32, dy: f32| part_at(x, dy, 100.0, 100.0 + w, 100.0, 100.0 + w, w, h);
            assert_eq!(at(100.0, 1.0), Part::Edge(true), "{w}x{h}: a fade handle");
            assert_eq!(at(107.0, h * 0.5), Part::Body, "{w}x{h}: a gain slider");
            assert_eq!(
                at(100.0 + w - edge * 0.5, h * 0.5),
                Part::Edge(false),
                "{w}x{h}: the resize edge went with them"
            );
        }
    }

    #[test]
    fn a_fade_is_measured_from_its_own_end_of_the_clip() {
        let (start, len) = (MusicalTime::BEAT * 2, MusicalTime::BEAT * 8);
        let at = |b: i64| MusicalTime::BEAT * b;
        assert_eq!(fade_len(Side::In, start, len, at(5)), MusicalTime::BEAT * 3);
        assert_eq!(
            fade_len(Side::Out, start, len, at(7)),
            MusicalTime::BEAT * 3
        );
        // Dragged off either end: into the clip, and no further.
        assert_eq!(fade_len(Side::In, start, len, at(99)), len);
        assert_eq!(fade_len(Side::In, start, len, at(-9)), MusicalTime::ZERO);
        assert_eq!(fade_len(Side::Out, start, len, at(99)), MusicalTime::ZERO);
        assert_eq!(fade_len(Side::Out, start, len, at(-9)), len);
    }

    #[test]
    fn the_drawn_fade_is_the_curve_the_engine_plays() {
        // Equal power, as `ClipPlan::envelope` is: half way through, a fade is
        // at −3 dB, not at half amplitude.
        assert!(fade_gain(0.0).abs() < 1e-6);
        assert!((fade_gain(1.0) - 1.0).abs() < 1e-6);
        let half = fade_gain(0.5);
        assert!(
            (half - 0.5f32.sqrt()).abs() < 1e-6,
            "half way through the fade is {half}, not −3 dB"
        );
        // Clamped, because a drawn curve is asked for points off both ends.
        assert_eq!(fade_gain(-1.0), 0.0);
        assert_eq!(fade_gain(2.0), 1.0);
    }

    #[test]
    fn a_cut_on_either_end_of_a_clip_is_not_a_cut() {
        // Held to `ops::clips::split_audio`'s own refusal (`head.0 <= 0 ||
        // head >= clip.len`), so the bright line and the op agree.
        let (start, len) = (MusicalTime::BEAT * 2, MusicalTime::BEAT * 4);
        assert!(cuts(MusicalTime::BEAT * 3, start, len));
        assert!(!cuts(start, start, len), "the start is not a cut");
        assert!(!cuts(start + len, start, len), "the end is not a cut");
        assert!(!cuts(MusicalTime::ZERO, start, len));
        assert!(!cuts(MusicalTime::BEAT * 99, start, len));
    }

    #[test]
    fn the_gain_slider_reads_back_what_it_was_set_to() {
        for db in [GAIN_FLOOR, -12.0, -3.0, 0.0, GAIN_CEIL] {
            let there = gain_value(gain_travel(db));
            assert!((there - db).abs() < 1e-4, "{db} dB came back as {there}");
        }
        // The ends, and past them.
        assert_eq!(gain_travel(GAIN_FLOOR), 0.0);
        assert_eq!(gain_travel(GAIN_CEIL), 1.0);
        assert_eq!(gain_travel(-90.0), 0.0);
        assert_eq!(gain_value(2.0), GAIN_CEIL);
        // Linear in dB, unlike the fader: unity is four fifths of the way up
        // a −24…+6 throw.
        assert!((gain_travel(0.0) - 0.8).abs() < 1e-6);
        assert!((gain_travel(-9.0) - 0.5).abs() < 1e-6);
    }
}
