//! **Automation** — a parameter as a function of musical time.
//!
//! A [`AutomationLane`] belongs to a track and drives one
//! [`AutomationTarget`] with one [`BreakpointCurve`] in **track time**: a point
//! at bar 9 is at bar 9, whatever else is on the track.
//!
//! # A lane with nothing on it drives nothing
//!
//! While its curve has no points a lane leaves its control where the hand put
//! it: the fader is still the fader. The first point takes the control over
//! for the whole timeline — before the first point the curve reads that
//! point, after the last it reads the last — and a lane that is
//! [bypassed](AutomationLane::bypass) hands it back without losing the curve.
//!
//! # Positions are exact
//!
//! Positions are [`MusicalTime`], compared exactly — an epsilon in a
//! *position* comparison would stop matching relative spacing as a project
//! grows. Values are continuous and compared with
//! [`differs`](crate::curve::differs).
//!
//! # Writing a stretch
//!
//! Two verbs rewrite a whole span at once and both leave the rest of the lane
//! reading what it read: [`AutomationCommand::WritePass`], for a recorded
//! Touch/Latch/Write take, a pencil stroke or a stamped shape, keeps the
//! values either side itself (see [`BreakpointCurve::overwrite`]);
//! [`AutomationCommand::Replace`] puts down exactly the points it is given,
//! for an edit that has already worked out what the span should hold. Either
//! is one undoable edit made of ordinary point events.
//!
//! # Lanes used to hold clips
//!
//! Until format version 2 a lane held automation *clips*, each a window with a
//! curve of its own, and read a resting `default` between them.
//! [`Document::adopt_old_lanes`] turns such a lane into the one curve that
//! reads the same; nothing else knows clips existed.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

/// A control's span, re-exported so a lane's scale can be named without
/// depending on the plugin contract directly. See [`AutomationLane::scale`].
pub use applause_plugin::Scale;

use crate::command::Commands;
use crate::curve::{differs, Breakpoint, BreakpointCurve, Interp};
use crate::document::{reject, Document, Event};
use crate::ids::{ClipId, LaneId, MoverId, ProcessorId, TrackId};
use crate::movers::Move;
use crate::track::{Shelf, Track, SHELF_DB};

/// What a lane drives. Track-relative, because the lane lives on the track.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AutomationTarget {
    /// The track's fader, in dB.
    TrackGain,
    /// The track's pan, in `[-1, 1]`.
    TrackPan,
    /// How wide the track's stereo is, from 0, mono, to 2.
    TrackWidth,
    /// One of the two shelves at the end of the track's chain, in dB.
    TrackShelf { shelf: Shelf },
    /// Where that shelf is, in hertz: an octave is as far anywhere on it.
    ShelfFrequency { shelf: Shelf },
    /// The track's mute: on from a half up, off below. It mutes what the
    /// button mutes, and while it has points it *is* the button, as a gain
    /// lane is the fader.
    TrackMute,
    /// The level, in dB, of the track's send to `dest`: what a reverb throw is
    /// drawn on. At the bottom of its range the send is shut. A lane whose
    /// send has been taken away drives nothing.
    SendLevel { dest: TrackId },
    /// A parameter of the plugin with this stable id — the instrument or an
    /// insert. Naming the *processor* rather than a slot index is what makes a
    /// chain edit unable to silently re-point automation at the wrong plugin.
    PluginParam { processor: ProcessorId, param: u32 },
    /// Whether the plugin with this id is bypassed: bypassed from a half up,
    /// in circuit below. An effect that is only wanted for a chorus, or a
    /// delay switched in for one word. While the lane has points it *is* the
    /// plugin's bypass button, as a mute lane is the mute.
    PluginBypass { processor: ProcessorId },
    /// A MIDI Control Change lane: the curve's values (0–127) are emitted as CC
    /// events into the track's instrument stream.
    MidiCc { controller: u8 },
    /// The pitch wheel: signed 14-bit, −8192…8191, centre 0.
    ///
    /// Its own target rather than a CC, because it is its own MIDI message with
    /// its own resolution — a wheel recorded into a 0–127 lane would come back
    /// a hundred and twenty-eighth as expressive as it was played.
    PitchBend,
    /// Channel pressure — what a keyboard sends when you lean on a key that is
    /// already down. Mono, 0–127; polyphonic aftertouch is per-note and belongs
    /// to a note rather than to a lane.
    Aftertouch,
    /// A message on one MIDI channel and no other, counted from 0: for a plugin
    /// with several parts. The three above are for every channel the track's
    /// notes are on.
    OnChannel { channel: u8, message: Message },
    /// The value of one of the project's LFOs or macros, 0 to 1, on the master
    /// channel: see [`crate::movers`].
    Mover { mover: MoverId },
}

/// A MIDI message a lane can send.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Message {
    Cc { controller: u8 },
    PitchBend,
    Aftertouch,
    /// Which of its 128 sounds a channel plays, counted from 0 as MIDI does. A
    /// lane of these goes in steps: there is nothing between two sounds.
    Program,
}

impl Message {
    /// What drives this message on `channel`, or on all of them. A program is
    /// always for one: the first, if none is named.
    pub fn on(self, channel: Option<u8>) -> AutomationTarget {
        match (channel, self) {
            (None, Message::Cc { controller }) => AutomationTarget::MidiCc { controller },
            (None, Message::PitchBend) => AutomationTarget::PitchBend,
            (None, Message::Aftertouch) => AutomationTarget::Aftertouch,
            (channel, message) => AutomationTarget::OnChannel {
                channel: channel.unwrap_or(0),
                message,
            },
        }
    }

    pub fn range(self) -> (f64, f64) {
        match self {
            Message::PitchBend => (-8192.0, 8191.0),
            _ => (0.0, 127.0),
        }
    }
}

impl AutomationTarget {
    /// Whether a value of this target is one of two states rather than a
    /// level: a lane on it is drawn, and written, as steps.
    pub fn is_switch(&self) -> bool {
        matches!(
            self,
            AutomationTarget::TrackMute | AutomationTarget::PluginBypass { .. }
        )
    }

    /// The MIDI message it sends, if that is what it drives, and the channel if
    /// it is for one alone.
    pub fn midi(&self) -> Option<(Message, Option<u8>)> {
        match *self {
            AutomationTarget::MidiCc { controller } => Some((Message::Cc { controller }, None)),
            AutomationTarget::PitchBend => Some((Message::PitchBend, None)),
            AutomationTarget::Aftertouch => Some((Message::Aftertouch, None)),
            AutomationTarget::OnChannel { channel, message } => Some((message, Some(channel))),
            _ => None,
        }
    }

    /// Whether a lane on it is drawn, and written, as steps: a switch, or a
    /// choice of one thing or another.
    pub fn is_stepped(&self) -> bool {
        self.is_switch() || matches!(self.midi(), Some((Message::Program, _)))
    }

    /// Whether this target names the plugin with id `processor` — the test that
    /// decides which lanes go when a plugin is removed.
    pub(crate) fn targets_processor(&self, processor: ProcessorId) -> bool {
        matches!(self,
            AutomationTarget::PluginParam { processor: p, .. }
            | AutomationTarget::PluginBypass { processor: p } if *p == processor)
    }

    /// The values this target can hold, low to high — **for the targets whose
    /// range is the domain's to know.**
    ///
    /// Gain, pan and CC are facts about a mixer and about MIDI, so they are
    /// stated here and there is deliberately only one statement of them: a lane
    /// is drawn against this range, a live pass is thinned relative to it, a
    /// nudge is clamped to it and a fader's travel spans it. Separate copies
    /// would disagree, and a lane would reach where a fader cannot.
    ///
    /// A plugin parameter's range is **not** such a fact. It is 20 Hz–20 kHz or
    /// 1–20:1 or whatever the plugin says, only the plugin can say it, and the
    /// document does not host plugins. So this returns the neutral `0..1` for
    /// one, and callers are expected to ask the *lane*
    /// ([`AutomationLane::range`]) — which carries the real span in
    /// [`AutomationLane::scale`] and falls back here when it has none.
    pub fn range(&self) -> (f64, f64) {
        match self {
            AutomationTarget::TrackGain => (GAIN_OFF, GAIN_MAX),
            AutomationTarget::SendLevel { .. } => (GAIN_MIN, GAIN_MAX),
            AutomationTarget::TrackPan => (-1.0, 1.0),
            AutomationTarget::TrackWidth => (0.0, crate::track::WIDTH_MAX as f64),
            AutomationTarget::TrackShelf { .. } => (-SHELF_DB as f64, SHELF_DB as f64),
            AutomationTarget::ShelfFrequency { shelf } => {
                let (lo, hi) = shelf.reach();
                (lo as f64, hi as f64)
            }
            AutomationTarget::TrackMute
            | AutomationTarget::PluginBypass { .. }
            | AutomationTarget::PluginParam { .. } => (0.0, 1.0),
            AutomationTarget::MidiCc { .. } | AutomationTarget::Aftertouch => (0.0, 127.0),
            AutomationTarget::PitchBend => (-8192.0, 8191.0),
            AutomationTarget::OnChannel { message, .. } => message.range(),
            AutomationTarget::Mover { .. } => (0.0, 1.0),
        }
    }

    /// Whether this target's range is the document's to know. False for exactly
    /// one variant, and the test [`AutomationCommand::AddLane`] applies: a lane
    /// on a plugin parameter must carry a scale, and no other lane may.
    pub fn needs_scale(&self) -> bool {
        matches!(self, AutomationTarget::PluginParam { .. })
    }

    /// Clamp a value into this target's range. See [`AutomationLane::clamp`],
    /// which is what a lane on a plugin parameter needs.
    pub fn clamp(&self, value: f64) -> f64 {
        let (lo, hi) = self.range();
        value.clamp(lo, hi)
    }

    /// Where a value sits on its control's travel, as a fraction from 0 to 1.
    ///
    /// **Not linear for gain, and that is the point.** Linear in dB puts unity
    /// at 91% of the travel, so the whole useful range is crammed into the top
    /// tenth and the rest is −60…−20, where a decibel is not a decision anybody
    /// makes. Squaring the linear fraction gives −12…+6 the top half, which is
    /// the shape every console approximates.
    ///
    /// It lives here rather than in a fader because a **lane** needs the same
    /// answer: a gain lane drawn on a linear axis and a fader drawn on this one
    /// disagree about where −6 dB is, and then reading a curve tells you
    /// nothing about where to put your hand. A plugin parameter needs the same
    /// agreement for the same reason, and gets it from its [`Scale`].
    ///
    /// **The bottom of a fader is off.** The curve above runs from −60 dB,
    /// and its last hundredth ([`OFF_TRAVEL`], which on that curve is the
    /// stretch under [`GAIN_KNEE`]) goes instead straight down to
    /// [`GAIN_OFF`], which is silence. So everything from the knee up is
    /// *exactly* where it always was, on the fader and in a lane, and a fade
    /// drawn to the foot of a lane ends in nothing.
    pub fn travel(&self, value: f64) -> f64 {
        let (lo, hi) = self.range();
        match self {
            AutomationTarget::TrackGain if value < GAIN_KNEE => {
                OFF_TRAVEL * ((value - GAIN_OFF) / (GAIN_KNEE - GAIN_OFF)).clamp(0.0, 1.0)
            }
            AutomationTarget::TrackGain => {
                let t = ((value - GAIN_MIN) / (hi - GAIN_MIN)).clamp(0.0, 1.0);
                t * t
            }
            AutomationTarget::SendLevel { .. } => {
                let t = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
                t * t
            }
            AutomationTarget::ShelfFrequency { .. } => {
                ((value.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
            }
            _ => ((value - lo) / (hi - lo)).clamp(0.0, 1.0),
        }
    }

    /// The inverse of [`travel`](Self::travel), so a control put back where it
    /// was picked up reads the same number.
    pub fn value(&self, travel: f64) -> f64 {
        let (lo, hi) = self.range();
        let t = travel.clamp(0.0, 1.0);
        match self {
            AutomationTarget::TrackGain if t < OFF_TRAVEL => {
                GAIN_OFF + t / OFF_TRAVEL * (GAIN_KNEE - GAIN_OFF)
            }
            AutomationTarget::TrackGain => GAIN_MIN + t.sqrt() * (hi - GAIN_MIN),
            AutomationTarget::SendLevel { .. } => lo + t.sqrt() * (hi - lo),
            AutomationTarget::ShelfFrequency { .. } => (lo * (hi / lo).powf(t)).clamp(lo, hi),
            _ => lo + t * (hi - lo),
        }
    }
}

/// The fader range, and so the gain lane's.
///
/// `+6` is a deliberate ceiling: a channel that needs more than 6 dB of make-up
/// wants gain staging, not a longer fader.
pub const GAIN_MIN: f64 = -60.0;
pub const GAIN_MAX: f64 = 6.0;

/// The bottom of a fader's travel, and of a gain lane: **off**. The engine
/// plays nothing at all from here down (`applause_engine::fader`), and a
/// readout says −∞. A number and not an infinity because it is saved, and
/// drawn, and a line is drawn to it. No project made while a fader stopped at
/// [`GAIN_MIN`] holds anything under that, so every one of them sounds as it
/// did.
pub const GAIN_OFF: f64 = -100.0;

/// How much of a fader's travel lies under [`GAIN_MIN`]: the run down to off.
pub const OFF_TRAVEL: f64 = 0.01;

/// The level at that point of the travel, on the curve everything above it
/// keeps: a tenth of the way from [`GAIN_MIN`] to [`GAIN_MAX`] in decibels,
/// since the curve is a square. Under it the fader runs straight to off.
pub const GAIN_KNEE: f64 = GAIN_MIN + 0.1 * (GAIN_MAX - GAIN_MIN);

/// A level in decibels as a fader says it: `-6.0`, and `−∞` at the bottom.
pub fn db_text(db: f64) -> String {
    match db <= GAIN_OFF + 0.05 {
        true => "−∞".to_string(),
        false => format!("{db:+.1}"),
    }
}

/// How a lane responds to live control while the transport runs.
///
/// Purely a recording-arm flag: it has no bearing on how a lane *plays*, so an
/// offline render ignores it entirely.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum AutoMode {
    /// Play the lane back and ignore live control. The resting state.
    #[default]
    Read,
    /// Capture only while the control is actively touched.
    Touch,
    /// Capture from the first touch until the transport stops.
    Latch,
    /// Capture continuously from the moment the transport rolls.
    Write,
}

impl AutoMode {
    /// Whether this mode captures live moves — anything but `Read`.
    pub fn is_armed(self) -> bool {
        !matches!(self, AutoMode::Read)
    }

    /// The next mode in the cycle a UI chip steps through.
    pub fn next(self) -> Self {
        match self {
            AutoMode::Read => AutoMode::Touch,
            AutoMode::Touch => AutoMode::Latch,
            AutoMode::Latch => AutoMode::Write,
            AutoMode::Write => AutoMode::Read,
        }
    }
}

/// One automation clip, as lanes held them before format version 2: a window
/// on a lane with its own curve in clip-local time. Read from old files and
/// from 1.0's, and turned into the lane's one curve by
/// [`Document::adopt_old_lanes`]; never written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationClip {
    pub id: ClipId,
    pub start: MusicalTime,
    pub len: MusicalTime,
    /// Breakpoints in **clip-local** time.
    pub curve: BreakpointCurve,
}

impl AutomationClip {
    /// The end of the clip's window, exclusive.
    pub fn end(&self) -> MusicalTime {
        self.start + self.len
    }
}

/// One automation lane on a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutomationLane {
    pub id: LaneId,
    pub target: AutomationTarget,
    /// What the lane rested at when it was made. Where a lane with no points
    /// is drawn when its target has no control to read (a MIDI controller),
    /// and what an old file's lane read between its clips.
    pub default: f64,
    /// What an old file's lane held instead of one curve. Empty once
    /// [`Document::adopt_old_lanes`] has run, and never written.
    #[serde(default, skip_serializing)]
    pub clips: Vec<AutomationClip>,
    /// The lane's values, in track time. With no points the lane drives
    /// nothing; see the module docs.
    #[serde(default)]
    pub curve: BreakpointCurve,
    #[serde(default)]
    pub mode: AutoMode,
    /// The span this lane's values run over, when the *target* cannot say.
    ///
    /// `None` for gain, pan and CC — their ranges are domain facts and
    /// [`AutomationTarget::range`] states them once. `Some` for a plugin
    /// parameter, whose 20 Hz–20 kHz only the plugin knows, captured from its
    /// `ParamInfo` when the lane is created.
    ///
    /// It travels **with the lane**, exactly as `default` does and for the same
    /// reason: only a host can supply it, and a document opened on a machine
    /// without the plugin still has to draw the curve somebody authored. A
    /// looked-up range would fall back to `0..1` there and silently misdraw a
    /// saved lane; a stored one is also the range the curve was *authored*
    /// against, which stays the right answer even if a plugin update widens the
    /// parameter later.
    ///
    /// `None` on a plugin-parameter lane means the span was never recorded — an
    /// imported 1.0 project, or a hand-edited file. [`range`](Self::range)
    /// falls back to `0..1` for it. [`AutomationCommand::AddLane`] refuses to
    /// *create* one.
    #[serde(default)]
    pub scale: Option<Scale>,
    /// Off: the curve is kept and drawn, and the control is the hand's again.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bypass: bool,
    /// What the project's LFOs and macros add to what it reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Move>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl AutomationLane {
    /// A lane with nothing on it.
    pub fn new(id: LaneId, target: AutomationTarget, default: f64) -> Self {
        Self {
            id,
            target,
            default,
            clips: Vec::new(),
            curve: BreakpointCurve::new(default),
            mode: AutoMode::Read,
            scale: None,
            bypass: false,
            moves: Vec::new(),
        }
    }

    /// The same lane with its span stated — see [`scale`](Self::scale).
    pub fn scaled(mut self, scale: Scale) -> Self {
        self.scale = Some(scale);
        self
    }

    /// Whether the lane is in charge of its target: it has points and is not
    /// bypassed.
    pub fn drives(&self) -> bool {
        !self.bypass && !self.curve.points().is_empty()
    }

    fn set_move(&mut self, by: MoverId, depth: Option<f64>) {
        let at = self.moves.iter().position(|m| m.by == by);
        match (at, depth) {
            (Some(i), Some(depth)) => self.moves[i].depth = depth,
            (None, Some(depth)) => self.moves.push(Move { by, depth }),
            (Some(i), None) => {
                self.moves.remove(i);
            }
            (None, None) => {}
        }
    }

    /// Whether an LFO or a macro moves the target, which with no points on the
    /// lane is moved from where its control is.
    pub fn is_moved(&self) -> bool {
        !self.bypass && !self.moves.is_empty()
    }

    /// What the curve says at `at`, or `None` while it has no points and so
    /// says nothing.
    pub fn value_at(&self, at: MusicalTime) -> Option<f64> {
        (!self.curve.points().is_empty()).then(|| self.curve.value_at(at))
    }

    /// The span this lane's values run over: its own [`scale`](Self::scale) if
    /// it has one, else its target's.
    ///
    /// **This, not `lane.target.range()`, is what a drawing, a clamp or a
    /// thinning epsilon should ask.** The target's answer is right for three of
    /// the four variants and neutral-but-wrong for the fourth.
    pub fn range(&self) -> (f64, f64) {
        match self.scale.filter(Scale::is_usable) {
            Some(s) => (s.min, s.max),
            None => self.target.range(),
        }
    }

    /// Where `value` sits on this lane's axis, 0 (bottom) to 1 (top).
    pub fn travel(&self, value: f64) -> f64 {
        match self.scale.filter(Scale::is_usable) {
            Some(s) => s.travel(value),
            None => self.target.travel(value),
        }
    }

    /// The inverse of [`travel`](Self::travel).
    pub fn value(&self, travel: f64) -> f64 {
        match self.scale.filter(Scale::is_usable) {
            Some(s) => s.at(travel),
            None => self.target.value(travel),
        }
    }

    /// Clamp a value into this lane's span.
    pub fn clamp(&self, value: f64) -> f64 {
        let (lo, hi) = self.range();
        value.clamp(lo, hi)
    }
}

impl Track {
    /// What a target's own control reads on this track — the fader, the pan
    /// knob, a plugin's stored parameter — or `None` when the document holds
    /// no such number: a MIDI controller is a stream rather than a control,
    /// and a parameter nobody has moved is wherever its plugin starts it.
    ///
    /// This is what a lane with no points leaves in charge, so it is where
    /// such a lane is drawn and what a stretch written onto it rests at.
    pub fn control(&self, target: AutomationTarget) -> Option<f64> {
        match target {
            AutomationTarget::TrackGain => Some(self.gain_db as f64),
            AutomationTarget::TrackPan => Some(self.pan as f64),
            AutomationTarget::TrackWidth => Some(self.width as f64),
            AutomationTarget::TrackShelf { shelf } => Some(self.shelves.db(shelf) as f64),
            AutomationTarget::ShelfFrequency { shelf } => Some(self.shelves.hz(shelf) as f64),
            AutomationTarget::TrackMute => Some(if self.mute { 1.0 } else { 0.0 }),
            AutomationTarget::SendLevel { dest } => self
                .sends
                .iter()
                .find(|s| s.dest == dest)
                .map(|s| s.level_db as f64),
            AutomationTarget::PluginParam { processor, param } => self
                .instrument
                .iter()
                .chain(&self.fx)
                .find(|p| p.id == processor)
                .and_then(|p| p.params.iter().find(|(id, _)| *id == param))
                .map(|(_, v)| *v),
            AutomationTarget::PluginBypass { processor } => self
                .instrument
                .iter()
                .chain(&self.fx)
                .find(|p| p.id == processor)
                .map(|p| if p.bypass { 1.0 } else { 0.0 }),
            AutomationTarget::MidiCc { .. }
            | AutomationTarget::PitchBend
            | AutomationTarget::Aftertouch
            | AutomationTarget::OnChannel { .. } => None,
            AutomationTarget::Mover { mover } => {
                (self.movers.iter()).find(|m| m.id == mover).map(|m| m.value)
            }
        }
    }

    /// What `target` reads at `at`, and whether a lane is what says so: the
    /// lane's curve there if one drives it, else the control itself. What a
    /// fader should show while the song plays under it. `None` for a target
    /// this track has neither a lane nor a control for.
    pub fn reads(&self, target: AutomationTarget, at: MusicalTime) -> Option<(f64, bool)> {
        let lane = self.lanes.iter().find(|l| l.target == target && l.drives());
        match lane.and_then(|l| l.value_at(at)) {
            Some(value) => Some((value, true)),
            None => self.control(target).map(|value| (value, false)),
        }
    }

    /// What a lane reads at rest: its target's control, or the lane's own
    /// default when there is none to read.
    pub fn rest(&self, lane: &AutomationLane) -> f64 {
        self.control(lane.target).unwrap_or(lane.default)
    }
}

/// Automation editing.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "automation", category = Automation)]
pub enum AutomationCommand {
    /// `default` and `scale` are both carried explicitly rather than read off
    /// the target, so the document never has to know what a plugin parameter
    /// currently reads or how far it goes. `scale` is required for a
    /// `PluginParam` target and refused for every other one — see
    /// [`AutomationLane::scale`].
    AddLane {
        track: TrackId,
        lane: LaneId,
        target: AutomationTarget,
        default: f64,
        #[serde(default)]
        scale: Option<Scale>,
    },
    RemoveLane {
        track: TrackId,
        lane: LaneId,
    },

    /// Insert or replace the breakpoint at `at`.
    SetPoint {
        track: TrackId,
        lane: LaneId,
        at: MusicalTime,
        value: f64,
        interp: Interp,
        #[serde(default)]
        tension: f64,
    },
    /// Relocate a breakpoint, keeping its value and shape. (Changing a value
    /// is [`SetPoint`](Self::SetPoint).)
    MovePoint {
        track: TrackId,
        lane: LaneId,
        from: MusicalTime,
        to: MusicalTime,
    },
    RemovePoint {
        track: TrackId,
        lane: LaneId,
        at: MusicalTime,
    },

    #[cmd(title = "Set Automation Mode")]
    SetLaneMode {
        track: TrackId,
        lane: LaneId,
        mode: AutoMode,
    },
    #[cmd(title = "Bypass Automation Lane")]
    SetLaneBypass {
        track: TrackId,
        lane: LaneId,
        bypass: bool,
    },
    /// Have the project's LFO or macro `by` move what the lane drives, by `depth`
    /// of its whole travel, or with `None` no longer.
    #[cmd(title = "Move a Control")]
    SetMove {
        track: TrackId,
        lane: LaneId,
        by: MoverId,
        depth: Option<f64>,
    },

    /// Put exactly `points` at `from..=to`, in place of whatever was there.
    /// Nothing outside the span is touched, and nothing is added to keep it
    /// reading as it did: for an edit that has worked out the whole span
    /// already.
    Replace {
        track: TrackId,
        lane: LaneId,
        from: MusicalTime,
        to: MusicalTime,
        points: Vec<Breakpoint>,
    },

    /// Write one stretch onto `lane` as a single atomic edit: a recorded pass,
    /// a pencil stroke, a stamped shape.
    ///
    /// `points` are inside `[start, end]`, sorted. They replace what was
    /// there, and **what the lane read before `start` and after `end` is
    /// kept** — see [`BreakpointCurve::overwrite`]. So a stretch that stops
    /// short of `end` glides back to what was there, and one that runs right
    /// up to it steps back.
    ///
    /// `rest` is what the lane's control read before the stretch was written,
    /// which is what the lane is taken to have read if it had no points.
    /// Absent, the lane's own default.
    WritePass {
        track: TrackId,
        lane: LaneId,
        start: MusicalTime,
        end: MusicalTime,
        points: Vec<Breakpoint>,
        #[serde(default)]
        rest: Option<f64>,
    },
}

/// What actually changed in automation.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum AutomationEvent {
    LaneAdded {
        track: TrackId,
        lane: LaneId,
        target: AutomationTarget,
        default: f64,
        #[serde(default)]
        scale: Option<Scale>,
    },
    LaneRemoved {
        track: TrackId,
        lane: LaneId,
    },
    LaneModeChanged {
        track: TrackId,
        lane: LaneId,
        mode: AutoMode,
    },
    LaneBypassed {
        track: TrackId,
        lane: LaneId,
        bypass: bool,
    },
    MoveChanged {
        track: TrackId,
        lane: LaneId,
        by: MoverId,
        depth: Option<f64>,
    },

    PointSet {
        track: TrackId,
        lane: LaneId,
        at: MusicalTime,
        value: f64,
        interp: Interp,
        #[serde(default)]
        tension: f64,
    },
    PointMoved {
        track: TrackId,
        lane: LaneId,
        from: MusicalTime,
        to: MusicalTime,
    },
    PointRemoved {
        track: TrackId,
        lane: LaneId,
        at: MusicalTime,
    },
}

impl Document {
    pub(crate) fn apply_automation(&mut self, cmd: AutomationCommand) -> Vec<Event> {
        use AutomationCommand as C;
        use AutomationEvent as E;
        match cmd {
            C::AddLane {
                track,
                lane,
                target,
                default,
                scale,
            } => {
                if !default.is_finite() {
                    return reject(format!("automation default must be finite, got {default}"));
                }
                // The scale and the target have to agree, both ways. A plugin
                // parameter without one would silently draw and clamp on 0..1
                // while its values are in hertz; a gain lane *with* one would be
                // a second, forgeable statement of a range the domain already
                // owns. Neither is a shape a verb should be able to mint.
                match (target.needs_scale(), scale) {
                    (true, None) => {
                        return reject(format!(
                            "a lane on {target:?} needs the parameter's range — only a host can supply it"
                        ))
                    }
                    (false, Some(_)) => {
                        return reject(format!("a lane on {target:?} has a range of its own"))
                    }
                    (true, Some(s)) if !s.is_usable() => {
                        return reject(format!("automation range must be finite and non-empty, got {s:?}"))
                    }
                    _ => {}
                }
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                if t.lanes.iter().any(|l| l.id == lane) {
                    return reject(format!(
                        "automation lane {lane} already exists on track {track}"
                    ));
                }
                let mut made = AutomationLane::new(lane, target, default);
                made.scale = scale;
                t.lanes.push(made);
                vec![E::LaneAdded {
                    track,
                    lane,
                    target,
                    default,
                    scale,
                }
                .into()]
            }
            C::RemoveLane { track, lane } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                let before = t.lanes.len();
                t.lanes.retain(|l| l.id != lane);
                if t.lanes.len() == before {
                    return reject(format!("no such automation lane {lane} on track {track}"));
                }
                vec![E::LaneRemoved { track, lane }.into()]
            }
            C::SetLaneMode { track, lane, mode } => {
                match self.lane_mut(track, lane) {
                    Some(l) => l.mode = mode,
                    None => {
                        return reject(format!("no such automation lane {lane} on track {track}"))
                    }
                }
                vec![E::LaneModeChanged { track, lane, mode }.into()]
            }
            C::SetLaneBypass {
                track,
                lane,
                bypass,
            } => {
                match self.lane_mut(track, lane) {
                    Some(l) => l.bypass = bypass,
                    None => {
                        return reject(format!("no such automation lane {lane} on track {track}"))
                    }
                }
                vec![E::LaneBypassed {
                    track,
                    lane,
                    bypass,
                }
                .into()]
            }

            C::SetMove { track, lane, by, depth } => {
                if depth.is_some_and(|d| !d.is_finite()) {
                    return reject("how far a control is moved must be finite".into());
                }
                let depth = depth.map(|d| d.clamp(-1.0, 1.0));
                if depth.is_some() && self.mover(by).is_none() {
                    return reject(format!("no such mover {by}"));
                }
                let Some(l) = self.lane_mut(track, lane) else {
                    return reject(format!("no such automation lane {lane} on track {track}"));
                };
                if l.target == (AutomationTarget::Mover { mover: by }) {
                    return reject("an LFO or a macro cannot move itself".into());
                }
                l.set_move(by, depth);
                vec![E::MoveChanged { track, lane, by, depth }.into()]
            }

            C::SetPoint {
                track,
                lane,
                at,
                value,
                interp,
                tension,
            } => {
                if !value.is_finite() {
                    return reject(format!("automation value must be finite, got {value}"));
                }
                let bp = Breakpoint::new(at, value, interp).bent(tension);
                match self.lane_mut(track, lane) {
                    Some(l) => {
                        l.curve.put(bp);
                    }
                    None => {
                        return reject(format!("no such automation lane {lane} on track {track}"))
                    }
                }
                vec![set(track, lane, &bp)]
            }
            C::MovePoint {
                track,
                lane,
                from,
                to,
            } => {
                let Some(l) = self.lane_mut(track, lane) else {
                    return reject(format!("no such automation lane {lane} on track {track}"));
                };
                // Value and shape ride along — a move is a move.
                let Some(bp) = l.curve.point_at(from) else {
                    return reject(format!("no automation point at {from} on lane {lane}"));
                };
                l.curve.remove_at(from);
                l.curve.put(Breakpoint { at: to, ..bp });
                vec![E::PointMoved {
                    track,
                    lane,
                    from,
                    to,
                }
                .into()]
            }
            C::RemovePoint { track, lane, at } => {
                let Some(l) = self.lane_mut(track, lane) else {
                    return reject(format!("no such automation lane {lane} on track {track}"));
                };
                if !l.curve.remove_at(at) {
                    return reject(format!("no automation point at {at} on lane {lane}"));
                }
                vec![E::PointRemoved { track, lane, at }.into()]
            }

            C::Replace {
                track,
                lane,
                from,
                to,
                points,
            } => {
                if from > to {
                    return reject(format!(
                        "automation span runs backwards, got ({from}, {to})"
                    ));
                }
                if points.iter().any(|p| !p.value.is_finite()) {
                    return reject("automation values must be finite".into());
                }
                let Some(l) = self.lane_mut(track, lane) else {
                    return reject(format!("no such automation lane {lane} on track {track}"));
                };
                let mut next = l.curve.clone();
                next.remove_between(from, to);
                for bp in points.iter().filter(|p| p.at >= from && p.at <= to) {
                    next.put(bp.bent(bp.tension));
                }
                // The plan is ordinary point events, so `apply` is literally
                // `fold` of what it emits and every consumer sees edits it
                // already understands.
                let events = curve_events(track, lane, &l.curve, &next);
                l.curve = next;
                events
            }
            C::WritePass {
                track,
                lane,
                start,
                end,
                points,
                rest,
            } => {
                if start >= end {
                    return reject(format!(
                        "automation pass requires start < end, got ({start}, {end})"
                    ));
                }
                if points.iter().any(|p| !p.value.is_finite()) {
                    return reject("automation values must be finite".into());
                }
                let Some(l) = self.lane_mut(track, lane) else {
                    return reject(format!("no such automation lane {lane} on track {track}"));
                };
                let mut next = l.curve.clone();
                next.overwrite(start, end, &points, rest.unwrap_or(l.default));
                let events = curve_events(track, lane, &l.curve, &next);
                l.curve = next;
                events
            }
        }
    }

    pub(crate) fn fold_automation(&mut self, ev: &AutomationEvent) {
        use AutomationEvent as E;
        match ev {
            E::LaneAdded {
                track,
                lane,
                target,
                default,
                scale,
            } => {
                if let Some(t) = self.track_mut(*track) {
                    if !t.lanes.iter().any(|l| l.id == *lane) {
                        let mut made = AutomationLane::new(*lane, *target, *default);
                        made.scale = *scale;
                        t.lanes.push(made);
                    }
                }
            }
            E::LaneRemoved { track, lane } => {
                if let Some(t) = self.track_mut(*track) {
                    t.lanes.retain(|l| l.id != *lane);
                }
            }
            E::LaneModeChanged { track, lane, mode } => {
                if let Some(l) = self.lane_mut(*track, *lane) {
                    l.mode = *mode;
                }
            }
            E::LaneBypassed {
                track,
                lane,
                bypass,
            } => {
                if let Some(l) = self.lane_mut(*track, *lane) {
                    l.bypass = *bypass;
                }
            }
            E::MoveChanged { track, lane, by, depth } => {
                if let Some(l) = self.lane_mut(*track, *lane) {
                    l.set_move(*by, *depth);
                }
            }
            E::PointSet {
                track,
                lane,
                at,
                value,
                interp,
                tension,
            } => {
                if let Some(l) = self.lane_mut(*track, *lane) {
                    l.curve
                        .put(Breakpoint::new(*at, *value, *interp).bent(*tension));
                }
            }
            E::PointMoved {
                track,
                lane,
                from,
                to,
            } => {
                if let Some(l) = self.lane_mut(*track, *lane) {
                    if let Some(bp) = l.curve.point_at(*from) {
                        l.curve.remove_at(*from);
                        l.curve.put(Breakpoint { at: *to, ..bp });
                    }
                }
            }
            E::PointRemoved { track, lane, at } => {
                if let Some(l) = self.lane_mut(*track, *lane) {
                    l.curve.remove_at(*at);
                }
            }
        }
    }

    fn lane_mut(&mut self, track: TrackId, lane: LaneId) -> Option<&mut AutomationLane> {
        self.track_mut(track)?.lane_mut(lane)
    }

    /// Turn every lane that still holds clips into one curve that reads the
    /// same, for a file written before format version 2 and for one 1.0 wrote.
    ///
    /// A lane used to read its `default` wherever no clip covered, and now
    /// leaves its control alone while it has no points. So each old lane's
    /// curve starts at the default and goes back to it after each clip, and a
    /// lane that had no clips at all keeps one point saying its default,
    /// unless the control already reads exactly that.
    ///
    /// One thing moves, by one tick: a clip whose last point sat exactly on
    /// its end went back to the default *at* that position, and two points
    /// cannot share one, so the step back is a tick later (a quarter of a
    /// millisecond at 120 to the minute).
    pub fn adopt_old_lanes(&mut self) {
        for t in &mut self.tracks {
            let controls: Vec<Option<f64>> = t.lanes.iter().map(|l| t.control(l.target)).collect();
            for (l, control) in t.lanes.iter_mut().zip(controls) {
                if !l.curve.points().is_empty() {
                    l.clips.clear();
                    continue;
                }
                let clips = std::mem::take(&mut l.clips);
                l.curve = one_curve(l.default, &clips);
                let says_nothing_new = control.is_some_and(|c| !differs(c, l.default));
                if l.curve.points().is_empty() && !says_nothing_new {
                    l.curve.set(MusicalTime::ZERO, l.default, Interp::Hold);
                }
            }
        }
    }
}

fn set(track: TrackId, lane: LaneId, bp: &Breakpoint) -> Event {
    AutomationEvent::PointSet {
        track,
        lane,
        at: bp.at,
        value: bp.value,
        interp: bp.interp,
        tension: bp.tension,
    }
    .into()
}

/// The point events that turn one curve into another: a removal for every
/// position `new` no longer has, then a set for every point that is new or
/// differs. A move is expressible as remove + set, so those two suffice and
/// nothing has to guess which point moved where.
fn curve_events(
    track: TrackId,
    lane: LaneId,
    old: &BreakpointCurve,
    new: &BreakpointCurve,
) -> Vec<Event> {
    let mut ev = Vec::new();
    for bp in old.points() {
        if !new.has_point(bp.at) {
            ev.push(
                AutomationEvent::PointRemoved {
                    track,
                    lane,
                    at: bp.at,
                }
                .into(),
            );
        }
    }
    for bp in new.points() {
        if old.point_at(bp.at) != Some(*bp) {
            ev.push(set(track, lane, bp));
        }
    }
    ev
}

/// An old lane's clips as the one curve that reads what they read: the
/// default before the first clip, between clips and after the last.
///
/// This is what the compiler did to a lane on every edit while lanes held
/// clips; it now happens once, when the file is opened.
fn one_curve(default: f64, clips: &[AutomationClip]) -> BreakpointCurve {
    let mut flat = BreakpointCurve::new(default);

    // Start order, so where two clips touch the later one's opening value wins.
    let mut clips: Vec<_> = clips.iter().collect();
    clips.sort_by_key(|c| c.start);

    for c in &clips {
        let mut ends_on_point = false;
        // The clip's last point, which was held to the clip's end before the
        // value stepped back to the default.
        let mut last = None;
        for bp in c.curve.points() {
            if bp.at < MusicalTime::ZERO || bp.at > c.len {
                continue; // outside the clip's window: it was never read
            }
            ends_on_point |= bp.at == c.len;
            let at = c.start + bp.at;
            flat.put(Breakpoint { at, ..*bp });
            last = Some((at, bp.value));
        }
        if !ends_on_point {
            if let Some((at, value)) = last {
                flat.set(at, value, Interp::Hold);
            }
            flat.set(c.end(), default, Interp::Hold);
        }
    }

    // A clip that ended on a point went back to the default at its end, unless
    // another clip took over there.
    for c in &clips {
        let Some(last) = c.curve.points().iter().find(|p| p.at == c.len) else {
            continue;
        };
        let end = c.end();
        let governed = clips
            .iter()
            .any(|o| o.id != c.id && o.start <= end && end < o.end());
        let after = MusicalTime(end.0 + 1);
        if governed || flat.has_point(after) || !differs(last.value, default) {
            continue;
        }
        flat.set(end, last.value, Interp::Hold);
        flat.set(after, default, Interp::Hold);
    }

    // The default applied before the first clip too.
    if let Some(first) = flat.points().first() {
        if first.at > MusicalTime::ZERO {
            flat.set(MusicalTime::ZERO, default, Interp::Hold);
        }
    }
    flat
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

/// Diff a track's lanes. A lane's target, default and scale are not editable in
/// place, so a change to any of them is a structural change and rebuilds the
/// list.
pub(crate) fn diff_lanes(events: &mut Vec<Event>, work: &mut Document, id: TrackId, nt: &Track) {
    let wt = work.track(id).expect("track present").clone();
    let shape_matches = wt.lanes.len() == nt.lanes.len()
        && wt.lanes.iter().zip(&nt.lanes).all(|(a, b)| {
            a.id == b.id && a.target == b.target && a.default == b.default && a.scale == b.scale
        });

    if shape_matches {
        for (i, (wl, nl)) in wt.lanes.iter().zip(&nt.lanes).enumerate() {
            if !wt.lanes.same_at(i, &nt.lanes, i) {
                diff_lane(events, work, id, wl, nl);
            }
        }
        return;
    }
    for lane in wt.lanes.iter().map(|l| l.id).collect::<Vec<_>>() {
        emit(
            events,
            work,
            AutomationEvent::LaneRemoved { track: id, lane }.into(),
        );
    }
    for nl in &nt.lanes {
        emit(
            events,
            work,
            AutomationEvent::LaneAdded {
                track: id,
                lane: nl.id,
                target: nl.target,
                default: nl.default,
                scale: nl.scale,
            }
            .into(),
        );
        // A re-added lane starts in Read, on, with nothing on it.
        let fresh = AutomationLane::new(nl.id, nl.target, nl.default);
        diff_lane(events, work, id, &fresh, nl);
    }
}

/// Diff what can change in place on one lane: its mode, whether it is
/// bypassed, and its points.
fn diff_lane(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    wl: &AutomationLane,
    nl: &AutomationLane,
) {
    if wl.mode != nl.mode {
        emit(
            events,
            work,
            AutomationEvent::LaneModeChanged {
                track,
                lane: nl.id,
                mode: nl.mode,
            }
            .into(),
        );
    }
    if wl.bypass != nl.bypass {
        emit(
            events,
            work,
            AutomationEvent::LaneBypassed {
                track,
                lane: nl.id,
                bypass: nl.bypass,
            }
            .into(),
        );
    }
    if wl.moves != nl.moves {
        let lane = nl.id;
        let mut change = |by, depth| {
            emit(events, work, AutomationEvent::MoveChanged { track, lane, by, depth }.into());
        };
        // In the order they have, which is that of being put there.
        let by = |l: &AutomationLane| l.moves.iter().map(|m| m.by).collect::<Vec<_>>();
        if by(wl) != by(nl) {
            by(wl).into_iter().for_each(|by| change(by, None));
        }
        nl.moves.iter().for_each(|m| change(m.by, Some(m.depth)));
    }
    for ev in curve_events(track, nl.id, &wl.curve, &nl.curve) {
        emit(events, work, ev);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_midi_targets_state_their_own_ranges() {
        // A wheel squeezed into a CC's 0–127 comes back a hundred and
        // twenty-eighth as expressive as it was played, and a lane is *drawn*
        // against this number as well as clamped to it.
        assert_eq!(AutomationTarget::PitchBend.range(), (-8192.0, 8191.0));
        assert_eq!(AutomationTarget::Aftertouch.range(), (0.0, 127.0));
        assert_eq!(
            AutomationTarget::MidiCc { controller: 1 }.range(),
            (0.0, 127.0)
        );
        // …and none of them needs a scale, which is what makes them addable
        // from a text prompt at all.
        assert!(!AutomationTarget::PitchBend.needs_scale());
        assert!(!AutomationTarget::Aftertouch.needs_scale());
    }

    use super::*;
    use crate::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);
    const L: LaneId = LaneId(5);
    const B: MusicalTime = MusicalTime::BEAT;

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        d.apply(AutomationCommand::AddLane {
            track: T,
            lane: L,
            target: AutomationTarget::TrackGain,
            default: 0.0,
            scale: None,
        });
        d
    }

    fn point(d: &mut Document, at: MusicalTime, value: f64) {
        d.apply(AutomationCommand::SetPoint {
            track: T,
            lane: L,
            at,
            value,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }

    fn lane(d: &Document) -> &AutomationLane {
        &d.track(T).unwrap().lanes[0]
    }

    fn pass(d: &mut Document, start: MusicalTime, end: MusicalTime, points: &[(MusicalTime, f64)]) -> Vec<Event> {
        d.apply(AutomationCommand::WritePass {
            track: T,
            lane: L,
            start,
            end,
            points: points
                .iter()
                .map(|(at, v)| Breakpoint::new(*at, *v, Interp::Linear))
                .collect(),
            rest: None,
        })
    }

    #[test]
    fn a_lane_with_no_points_drives_nothing_and_says_so() {
        let mut d = doc();
        assert!(!lane(&d).drives());
        assert_eq!(lane(&d).value_at(B), None);
        point(&mut d, B * 4, -6.0);
        assert!(lane(&d).drives());
        // One point is the whole timeline.
        assert_eq!(lane(&d).value_at(MusicalTime::ZERO), Some(-6.0));
        assert_eq!(lane(&d).value_at(B * 400), Some(-6.0));
        // Bypassed, it keeps its curve and stops driving.
        d.apply(AutomationCommand::SetLaneBypass {
            track: T,
            lane: L,
            bypass: true,
        });
        assert!(!lane(&d).drives());
        assert_eq!(lane(&d).curve.points().len(), 1);
    }

    #[test]
    fn a_pass_over_an_empty_lane_rests_at_the_control_either_side() {
        let mut d = doc();
        d.apply(AutomationCommand::WritePass {
            track: T,
            lane: L,
            start: B * 4,
            end: B * 8,
            points: vec![
                Breakpoint::new(B * 4, -6.0, Interp::Linear),
                Breakpoint::new(B * 6, 0.0, Interp::Linear),
            ],
            rest: Some(-3.0),
        });
        let l = lane(&d);
        assert_eq!(l.value_at(B * 4), Some(-6.0));
        assert_eq!(l.value_at(MusicalTime::ZERO), Some(-3.0), "before the pass");
        assert_eq!(l.value_at(B * 9), Some(-3.0), "after it");
        // It stopped short of its end, so it glides back rather than steps.
        let half = l.value_at(B * 7).unwrap();
        assert!(half < 0.0 && half > -3.0, "gliding back, at {half}");
    }

    #[test]
    fn a_pass_inside_a_ramp_keeps_both_sides_reading_the_same() {
        // The surgery's whole point: outside the pass, nothing may change.
        let mut d = doc();
        point(&mut d, MusicalTime::ZERO, 0.0);
        point(&mut d, B * 16, 16.0);
        let before: Vec<f64> = [B * 2, B * 4 - MusicalTime(1), B * 12 + MusicalTime(1), B * 14]
            .iter()
            .map(|at| lane(&d).value_at(*at).unwrap())
            .collect();

        pass(&mut d, B * 4, B * 12, &[(B * 4, -3.0), (B * 12, -3.0)]);

        let l = lane(&d);
        let after: Vec<f64> = [B * 2, B * 4 - MusicalTime(1), B * 12 + MusicalTime(1), B * 14]
            .iter()
            .map(|at| l.value_at(*at).unwrap())
            .collect();
        for (a, b) in before.iter().zip(&after) {
            assert!((a - b).abs() < 1e-9, "{before:?} became {after:?}");
        }
        assert_eq!(l.value_at(B * 8), Some(-3.0));
    }

    #[test]
    fn a_pass_swallows_what_was_under_it() {
        let mut d = doc();
        point(&mut d, B * 5, 1.0);
        point(&mut d, B * 6, 0.5);
        pass(&mut d, B * 4, B * 8, &[(B * 4, 1.0), (B * 8, 1.0)]);
        assert!(lane(&d).curve.between(B * 5, B * 6).is_empty());
    }

    #[test]
    fn what_a_pass_did_is_ordinary_point_events() {
        // So undo, a second client and a loaded file all see edits they
        // already understand: folding the events onto the document as it was
        // gives the document as it is.
        let mut d = doc();
        point(&mut d, MusicalTime::ZERO, 0.0);
        point(&mut d, B * 16, 16.0);
        let mut replay = d.clone();
        let events = pass(&mut d, B * 4, B * 12, &[(B * 4, -3.0), (B * 9, 2.0)]);
        assert!(events.iter().all(|e| matches!(
            e,
            Event::Automation(AutomationEvent::PointSet { .. } | AutomationEvent::PointRemoved { .. })
        )));
        for e in &events {
            replay.fold(e);
        }
        assert_eq!(replay, d);
    }

    #[test]
    fn an_empty_span_is_refused() {
        let mut d = doc();
        let evs = pass(&mut d, B * 4, B * 4, &[]);
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert!(lane(&d).curve.points().is_empty());
    }

    #[test]
    fn a_replace_puts_down_exactly_what_it_is_given() {
        let mut d = doc();
        for k in 0..=8 {
            point(&mut d, B * k, k as f64);
        }
        d.apply(AutomationCommand::Replace {
            track: T,
            lane: L,
            from: B * 2,
            to: B * 6,
            points: vec![
                Breakpoint::new(B * 3, -1.0, Interp::Smooth).bent(0.25),
                Breakpoint::new(B * 99, 5.0, Interp::Linear), // outside: ignored
            ],
        });
        let at: Vec<i64> = lane(&d).curve.points().iter().map(|p| p.at.0 / B.0).collect();
        assert_eq!(at, [0, 1, 3, 7, 8]);
        let p = lane(&d).curve.point_at(B * 3).unwrap();
        assert_eq!((p.interp, p.tension), (Interp::Smooth, 0.25));
        // A span run backwards is refused.
        let evs = d.apply(AutomationCommand::Replace {
            track: T,
            lane: L,
            from: B * 6,
            to: B * 2,
            points: vec![],
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
    }

    // -- lanes that held clips ----------------------------------------------

    fn clip(id: u64, start: MusicalTime, len: MusicalTime, pts: &[(MusicalTime, f64, Interp)]) -> AutomationClip {
        let mut curve = BreakpointCurve::new(0.0);
        for (at, v, i) in pts {
            curve.set(*at, *v, *i);
        }
        AutomationClip {
            id: ClipId(id),
            start,
            len,
            curve,
        }
    }

    fn old(default: f64, gain: f32, clips: Vec<AutomationClip>) -> Document {
        let mut d = doc();
        let t = d.track_mut(T).unwrap();
        t.gain_db = gain;
        t.lanes[0].default = default;
        t.lanes[0].clips = clips;
        d.adopt_old_lanes();
        d
    }

    #[test]
    fn an_old_lane_reads_its_default_between_its_clips_as_it_did() {
        let d = old(
            -6.0,
            0.0,
            vec![
                clip(1, B * 4, B * 4, &[(MusicalTime::ZERO, 0.0, Interp::Linear), (B * 2, 4.0, Interp::Linear)]),
                clip(2, B * 12, B * 4, &[(B, 3.0, Interp::Hold)]),
            ],
        );
        let l = lane(&d);
        assert!(l.clips.is_empty(), "the clips are gone");
        let read = |beats: f64| l.value_at(MusicalTime::from_beats(beats)).unwrap();
        assert_eq!(read(0.0), -6.0, "before the first clip");
        assert_eq!(read(5.0), 2.0, "half way up the ramp");
        assert_eq!(read(7.0), 4.0, "its last point held to the clip's end");
        assert_eq!(read(8.0), -6.0, "and back to the default after it");
        assert_eq!(read(11.9), -6.0);
        // As the compiler read it: a clip took over at its first point, not
        // at its start.
        assert_eq!(read(12.5), -6.0);
        assert_eq!(read(13.5), 3.0);
        assert_eq!(read(16.0), -6.0);
        assert_eq!(read(400.0), -6.0);
    }

    #[test]
    fn an_old_clip_that_ended_on_a_point_steps_back_one_tick_later() {
        let d = old(
            0.0,
            0.0,
            vec![clip(1, B * 4, B * 4, &[(MusicalTime::ZERO, 0.0, Interp::Linear), (B * 4, 8.0, Interp::Linear)])],
        );
        let l = lane(&d);
        assert_eq!(l.value_at(B * 6), Some(4.0));
        assert_eq!(l.value_at(B * 8), Some(8.0), "the ramp arrives");
        assert_eq!(l.value_at(B * 8 + MusicalTime(1)), Some(0.0), "and steps back");
        // Not where the next clip took over at that position.
        let d = old(
            0.0,
            0.0,
            vec![
                clip(1, B * 4, B * 4, &[(MusicalTime::ZERO, 0.0, Interp::Linear), (B * 4, 8.0, Interp::Linear)]),
                clip(2, B * 8, B * 4, &[(MusicalTime::ZERO, 8.0, Interp::Linear), (B * 2, 2.0, Interp::Linear)]),
            ],
        );
        assert_eq!(lane(&d).value_at(B * 9), Some(5.0), "one unbroken pass");
    }

    #[test]
    fn an_old_lane_with_no_clips_keeps_saying_its_default() {
        // It read −6 everywhere whatever the fader said, so it still must.
        let d = old(-6.0, 0.0, vec![]);
        assert_eq!(lane(&d).value_at(B * 3), Some(-6.0));
        // Where the fader already says the same, there is nothing to keep, and
        // the lane is the empty lane it looks like.
        let d = old(-6.0, -6.0, vec![]);
        assert!(lane(&d).curve.points().is_empty());
        // Adopting twice changes nothing.
        let mut again = old(-6.0, 0.0, vec![]);
        let was = again.clone();
        again.adopt_old_lanes();
        assert_eq!(again, was);
    }

    #[test]
    fn a_lane_is_written_without_clips_and_read_with_or_without() {
        let mut d = doc();
        point(&mut d, B, 1.0);
        let json = serde_json::to_string(&d).expect("serialize");
        assert!(!json.contains("\"clips\":[]") || json.matches("\"clips\"").count() <= 2, "{json}");
        let back: Document = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, d);
        // A version-1 lane, as written: clips, no curve.
        let old: AutomationLane = serde_json::from_str(
            r#"{"id":5,"target":"TrackGain","default":-3.0,
                "clips":[{"id":9,"start":0,"len":1920,
                          "curve":{"points":[{"at":0,"value":1.0,"interp":"Linear"}],"default":-3.0}}],
                "mode":"Read"}"#,
        )
        .expect("an old lane still reads");
        assert_eq!(old.clips.len(), 1);
        assert!(old.curve.points().is_empty());
    }

    // -- the scale ---------------------------------------------------------

    const CUTOFF: AutomationTarget = AutomationTarget::PluginParam {
        processor: ProcessorId(9),
        param: 3,
    };

    fn add(d: &mut Document, target: AutomationTarget, scale: Option<Scale>) -> Vec<Event> {
        d.apply(AutomationCommand::AddLane {
            track: T,
            lane: LaneId(77),
            target,
            default: 0.0,
            scale,
        })
    }

    #[test]
    fn a_plugin_parameter_lane_carries_the_range_only_a_host_could_supply() {
        // The whole point. Without this the lane would draw, clamp and thin
        // against `AutomationTarget::range`'s neutral 0..1 while its values are
        // in hertz — a cutoff dragged to the top of its band would land at 1 Hz.
        let mut d = doc();
        let cutoff = Scale::new(20.0, 20_000.0).logarithmic();
        add(&mut d, CUTOFF, Some(cutoff));
        let l = d
            .track(T)
            .unwrap()
            .lanes
            .iter()
            .find(|l| l.id == LaneId(77))
            .unwrap();
        assert_eq!(l.range(), (20.0, 20_000.0));
        assert_eq!(
            l.clamp(48_000.0),
            20_000.0,
            "a value past the top is the top"
        );
    }

    #[test]
    fn a_lane_that_cannot_state_its_range_is_refused_rather_than_guessed() {
        // A rejection, not a default. A lane silently created on 0..1 would be
        // indistinguishable from a working one until something made a sound.
        let mut d = doc();
        assert!(matches!(
            add(&mut d, CUTOFF, None).as_slice(),
            [Event::Rejected { .. }]
        ));
        assert_eq!(d.track(T).unwrap().lanes.len(), 1, "nothing was added");
    }

    #[test]
    fn a_lane_whose_target_owns_its_range_may_not_restate_it() {
        // The other direction, and the reason the field is an `Option` rather
        // than always-present: a gain lane carrying its own span would be a
        // second, forgeable statement of what a fader is, and the two could
        // disagree in a saved file.
        let mut d = doc();
        for target in [
            AutomationTarget::TrackGain,
            AutomationTarget::TrackPan,
            AutomationTarget::TrackWidth,
            AutomationTarget::TrackShelf { shelf: Shelf::Low },
            AutomationTarget::MidiCc { controller: 7 },
        ] {
            let evs = add(&mut d, target, Some(Scale::new(0.0, 1.0)));
            assert!(
                matches!(evs.as_slice(), [Event::Rejected { .. }]),
                "{target:?} kept a scale"
            );
        }
    }

    #[test]
    fn a_span_with_no_two_ends_is_refused() {
        let mut d = doc();
        for bad in [
            Scale::new(1.0, 1.0),
            Scale::new(20.0, 5.0),
            Scale::new(0.0, f64::NAN),
        ] {
            let evs = add(&mut d, CUTOFF, Some(bad));
            assert!(
                matches!(evs.as_slice(), [Event::Rejected { .. }]),
                "{bad:?} was accepted"
            );
        }
    }

    #[test]
    fn a_logarithmic_lane_puts_its_middle_octaves_in_the_middle_of_the_band() {
        // Why the flag is on the scale and not just the min and max. Half way up
        // a 20 Hz–20 kHz lane is 632 Hz — a decision somebody makes — and not
        // 10 kHz, which would leave every musical setting in the bottom 3% of
        // the band. Same finding as the fader's dB curve, one layer down.
        let mut d = doc();
        add(
            &mut d,
            CUTOFF,
            Some(Scale::new(20.0, 20_000.0).logarithmic()),
        );
        let l = d
            .track(T)
            .unwrap()
            .lanes
            .iter()
            .find(|l| l.id == LaneId(77))
            .unwrap();
        assert!(
            (l.value(0.5) - 632.0).abs() < 1.0,
            "midpoint was {}",
            l.value(0.5)
        );
        // And the round trip holds, so a point put back where it was picked up
        // reads the same number.
        for v in [20.0, 100.0, 1_000.0, 12_000.0, 20_000.0] {
            assert!(
                (l.value(l.travel(v)) - v).abs() < v * 1e-9,
                "{v} did not round-trip"
            );
        }
    }

    #[test]
    fn a_lane_that_never_recorded_its_range_falls_back_rather_than_breaking() {
        // The imported-1.0 case, and a hand-edited file. `AddLane` refuses to
        // *create* one of these, but a document can hold one, and it has to draw
        // on something: 0..1.
        let lane = AutomationLane::new(L, CUTOFF, 0.0);
        assert_eq!(lane.range(), (0.0, 1.0));
        assert_eq!(lane.travel(0.5), 0.5);
    }

    #[test]
    fn a_lane_that_changes_its_range_is_rebuilt_rather_than_edited() {
        // There is no verb that re-ranges a lane in place, so the diff has to
        // treat a changed span the way it treats a changed target: structurally.
        // A diff that compared everything *but* the scale would hand a client a
        // lane whose curve no longer meant what it drew.
        let mut work = doc();
        add(
            &mut work,
            CUTOFF,
            Some(Scale::new(20.0, 20_000.0).logarithmic()),
        );
        let mut next = work.clone();
        next.track_mut(T).unwrap().lanes.last_mut().unwrap().scale = Some(Scale::new(1.0, 10.0));

        let events = crate::diff::diff(&work, &next);
        assert!(
            events.iter().any(|e| matches!(
                e,
                Event::Automation(AutomationEvent::LaneAdded { scale: Some(s), .. })
                    if *s == Scale::new(1.0, 10.0)
            )),
            "the new span was never announced: {events:?}"
        );
    }

    #[test]
    fn a_lanes_scale_survives_being_saved() {
        // It is document state, so it round-trips — including the flag, which is
        // the part a plain (min, max) pair would have dropped.
        let mut d = doc();
        add(
            &mut d,
            CUTOFF,
            Some(Scale::new(20.0, 20_000.0).logarithmic()),
        );
        let json = serde_json::to_string(&d).expect("serialize");
        let back: Document = serde_json::from_str(&json).expect("deserialize");
        let l = back
            .track(T)
            .unwrap()
            .lanes
            .iter()
            .find(|l| l.id == LaneId(77))
            .unwrap();
        assert_eq!(l.scale, Some(Scale::new(20.0, 20_000.0).logarithmic()));
        assert!((l.value(0.5) - 632.0).abs() < 1.0, "it came back linear");
    }

    #[test]
    fn a_rebuilt_lane_gets_its_points_its_mode_and_its_bypass_back() {
        let mut work = doc();
        let mut next = work.clone();
        {
            let l = &mut next.track_mut(T).unwrap().lanes[0];
            l.default = -9.0; // structural: the lane is rebuilt
            l.curve.put(Breakpoint::new(B, 1.0, Interp::Smooth).bent(-0.5));
            l.curve.set(B * 2, 2.0, Interp::Hold);
            l.mode = AutoMode::Latch;
            l.bypass = true;
        }
        for e in crate::diff::diff(&work, &next) {
            work.fold(&e);
        }
        // The curve's own default is not event-borne; the lane's is.
        assert_eq!(lane(&work).curve.points(), lane(&next).curve.points());
        assert_eq!(lane(&work).mode, AutoMode::Latch);
        assert!(lane(&work).bypass);
        assert_eq!(lane(&work).default, -9.0);
    }

    #[test]
    fn moving_a_point_keeps_its_value_and_shape() {
        let mut d = doc();
        point(&mut d, MusicalTime::ZERO, 0.0);
        d.apply(AutomationCommand::SetPoint {
            track: T,
            lane: L,
            at: B * 8,
            value: 8.0,
            interp: Interp::Smooth,
            tension: 0.5,
        });
        d.apply(AutomationCommand::MovePoint {
            track: T,
            lane: L,
            from: B * 8,
            to: B * 2,
        });
        let pts = lane(&d).curve.points();
        assert_eq!(pts.len(), 2);
        assert_eq!((pts[1].at, pts[1].value), (B * 2, 8.0));
        assert_eq!((pts[1].interp, pts[1].tension), (Interp::Smooth, 0.5));
    }
}
