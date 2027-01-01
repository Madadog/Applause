//! **The processor contract** — one trait every audio processor implements,
//! whatever it actually is.
//!
//! Two roles share it:
//!   * **Instruments** turn note events into audio — they *overwrite* the block.
//!   * **Effects** transform audio in place.
//!
//! This crate is deliberately tiny and dependency-light: it is the vocabulary
//! a *host* and a *processor* have to agree on, and nothing else. In Applause
//! the in-house processors live in `applause-dsp`, the CLAP/VST3/LV2 hosts in
//! `applause-hosts`, and the mixer that runs them can't tell the difference —
//! all three sides name only the types defined here.
//!
//! [`PluginRef`] is the other half of the contract: a **key**, not a handle —
//! plain data naming a processor (format + locator + id) that serializes into
//! a saved project and resolves to a live [`Plugin`] only at instantiate time.
//! Keeping the key here is what lets a document model reference plugins with
//! no hosting dependency at all.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod song;
mod watch;
pub use song::{SongLoop, SongPosition};
pub use watch::{Watch, READINGS};

mod inbox;
pub use inbox::{Foretold, Inbox, Recording, TakesState};

mod keys;
pub use keys::{key_of, of_key, Keys, CHANNELS, EVERY_CHANNEL, KEYS};

mod mark;
pub use mark::{mark_events, Marks, MARK_MAX, PIECE};

mod outs;
pub use outs::{Out, Outs, OUTS};

mod slur;
pub use slur::{lined_up, Place, Slurs};

/// The largest block, in frames, a [`Plugin::process`] call may be handed —
/// the ceiling every implementation may size its scratch buffers against in
/// [`Plugin::prepare`]. A host must split anything longer.
pub const MAX_BLOCK: usize = 512;

/// A note/controller event, scheduled at a sample offset within the current
/// block. Control variants (`Cc`/`PitchBend`/`ProgramChange`/`ChannelPressure`)
/// carry raw MIDI units so live-MIDI intake is a lossless byte→variant map and
/// hosted CLAP plugins receive faithful channel-voice messages. Effects ignore
/// every variant (they take `&[NoteEvent]` but only instruments act on them).
///
/// A note is on one of [`CHANNELS`] channels, counted from 0, which a hosted
/// plugin is told and the built-in instruments, being one instrument each, do
/// not read. The same key can be down on two of them, and an off ends it on its
/// own. A controller is on one as well, or on [`EVERY_CHANNEL`]: all the
/// channels the notes are on, which a host sees to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteEvent {
    On {
        frame: u32,
        pitch: u8,
        velocity: f32,
        channel: u8,
    },
    Off {
        frame: u32,
        pitch: u8,
        channel: u8,
    },
    /// Control change: raw `controller`/`value` in 0..=127.
    Cc {
        frame: u32,
        controller: u8,
        value: u8,
        channel: u8,
    },
    /// Pitch bend: signed 14-bit, -8192..=8191, 0 = centre.
    PitchBend {
        frame: u32,
        value: i16,
        channel: u8,
    },
    ProgramChange {
        frame: u32,
        program: u8,
        channel: u8,
    },
    /// Channel (mono) aftertouch pressure, 0..=127.
    ChannelPressure {
        frame: u32,
        value: u8,
        channel: u8,
    },
    /// How fast the key at `pitch` is about to come up, `[0, 1]`: MIDI's release
    /// velocity. Comes right before the [`Off`](NoteEvent::Off) it is of, and
    /// only where it is known.
    Lift {
        frame: u32,
        pitch: u8,
        velocity: f32,
        channel: u8,
    },
    /// One sounding note's own expression — its bend or its modulation,
    /// leaving every other note alone. The note is named by its key: the one
    /// sounding at `pitch` (the most recent, if more than one is).
    ///
    /// Unlike the channel controllers above this is not MIDI 1.0 and has no
    /// byte form; it is what CLAP calls a note expression, and the built-in
    /// instruments read it directly. An instrument that cannot address one
    /// note ignores it.
    Expression {
        frame: u32,
        pitch: u8,
        which: NoteExpr,
        value: f32,
    },
    /// Part of what is written on the note about to begin at `pitch`, for an
    /// instrument that reads such things: a syllable, a way of playing. Comes
    /// on the note's own frame, before its `On`; put back together by
    /// [`Marks`]. Not MIDI either, and of no use to a hosted plugin.
    Mark {
        frame: u32,
        pitch: u8,
        part: u8,
        text: [u8; PIECE],
    },
    /// How long the note about to begin at `pitch` will last, in samples, for
    /// an instrument that has to know before it ends: a voice, to have its last
    /// consonant said in time. Comes with the marks, and like them only where
    /// it is known: not from a keyboard.
    Length {
        frame: u32,
        pitch: u8,
        samples: u32,
    },
    /// The note about to begin at `pitch` is one phrase with the one that sounds
    /// at `from`, and takes its sound over instead of being struck: see
    /// [`Slurs`]. Comes on the note's own frame, before the end of the other,
    /// which is still sent. For the built-in instruments, like a mark.
    Slur {
        frame: u32,
        pitch: u8,
        from: u8,
    },
}

/// What a [`NoteEvent::Expression`] changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteExpr {
    /// Semitones from the note's own pitch, either way. CLAP's `TUNING`.
    Tuning,
    /// `[0, 1]`: what the mod wheel does, for this note alone. Sent to a CLAP
    /// plugin as `BRIGHTNESS`, the per-note dimension MPE synths map the way
    /// they map the wheel (MPE's "timbre", CC 74).
    Modulation,
    /// `[0, 1]`: how hard this key is leaned on while it is down, which MIDI
    /// calls polyphonic aftertouch. CLAP's `PRESSURE`.
    Pressure,
}

impl NoteEvent {
    pub fn frame(&self) -> u32 {
        match self {
            NoteEvent::On { frame, .. }
            | NoteEvent::Off { frame, .. }
            | NoteEvent::Cc { frame, .. }
            | NoteEvent::PitchBend { frame, .. }
            | NoteEvent::ProgramChange { frame, .. }
            | NoteEvent::ChannelPressure { frame, .. }
            | NoteEvent::Lift { frame, .. }
            | NoteEvent::Expression { frame, .. }
            | NoteEvent::Mark { frame, .. }
            | NoteEvent::Length { frame, .. }
            | NoteEvent::Slur { frame, .. } => *frame,
        }
    }

    /// The same event on another frame.
    #[inline]
    pub fn on_frame(mut self, to: u32) -> Self {
        match &mut self {
            NoteEvent::On { frame, .. }
            | NoteEvent::Off { frame, .. }
            | NoteEvent::Cc { frame, .. }
            | NoteEvent::PitchBend { frame, .. }
            | NoteEvent::ProgramChange { frame, .. }
            | NoteEvent::ChannelPressure { frame, .. }
            | NoteEvent::Lift { frame, .. }
            | NoteEvent::Expression { frame, .. }
            | NoteEvent::Mark { frame, .. }
            | NoteEvent::Length { frame, .. }
            | NoteEvent::Slur { frame, .. } => *frame = to,
        }
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PluginKind {
    Instrument,
    Effect,
}

/// **What a control spans, and what shape it travels in** — the span of a
/// parameter, detached from the parameter.
///
/// A [`ParamInfo`] describes a knob on a live plugin. This is the part of that
/// description a *document* has to keep: an automation lane for a cutoff needs
/// to know it runs 20 Hz to 20 kHz logarithmically, and it needs to know that
/// on a machine where the plugin is not installed. So the span is a type of its
/// own, plain and serializable, and `applause-model` stores one on the lane
/// (see `AutomationLane::scale`).
///
/// Both sides share this one implementation deliberately. A lane drawn against
/// one curve and a slider drawn against another disagree about where 1 kHz is,
/// and then reading a curve tells you nothing about where to put your hand —
/// which is the exact bug `AutomationTarget::travel` was written to prevent for
/// the fader.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    /// Travel logarithmically — hertz, seconds, ratios. Ignored when `min <= 0`,
    /// because a logarithmic scale has no room for zero.
    #[serde(default)]
    pub logarithmic: bool,
}

impl Scale {
    pub fn new(min: f64, max: f64) -> Self {
        Self {
            min,
            max,
            logarithmic: false,
        }
    }

    /// Builder form: mark this span logarithmic.
    pub fn logarithmic(mut self) -> Self {
        self.logarithmic = true;
        self
    }

    /// Whether this span is *usable* as a logarithm — the flag plus a positive
    /// floor.
    pub fn is_log(&self) -> bool {
        self.logarithmic && self.min > 0.0
    }

    /// Where `value` sits along the control, 0 to 1.
    pub fn travel(&self, value: f64) -> f64 {
        if self.max <= self.min {
            return 0.0;
        }
        let t = match self.is_log() {
            true => (value.max(self.min) / self.min).ln() / (self.max / self.min).ln(),
            false => (value - self.min) / (self.max - self.min),
        };
        t.clamp(0.0, 1.0)
    }

    /// The value at a fraction of the control — the inverse of
    /// [`travel`](Self::travel).
    pub fn at(&self, travel: f64) -> f64 {
        let travel = travel.clamp(0.0, 1.0);
        let v = match self.is_log() {
            true => self.min * (self.max / self.min).powf(travel),
            false => self.min + travel * (self.max - self.min),
        };
        v.clamp(self.min, self.max.max(self.min))
    }

    pub fn clamp(&self, value: f64) -> f64 {
        value.clamp(self.min, self.max.max(self.min))
    }

    /// Whether this span is one a control can actually be drawn against:
    /// finite, and wide enough to have two ends.
    pub fn is_usable(&self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.max > self.min
    }
}

/// A parameter the UI can display and tweak. In-house processors fill these
/// directly; a hosted CLAP plugin fills them from the `clap.params` extension.
/// `default` is the plugin's reset value; `stepped` marks integer/enum params
/// so a UI can round (CLAP `IS_STEPPED`/`IS_ENUM`).
#[derive(Clone, Debug)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub min: f32,
    pub max: f32,
    /// The current value at the moment the info was captured (built-ins) or read
    /// back from the live plugin (CLAP, at instantiate time).
    pub value: f32,
    /// The plugin's default/reset value (built-ins default this to `value`).
    pub default: f32,
    /// Whether the parameter takes only discrete (integer/enum) steps.
    pub stepped: bool,
    /// Whether a control for this parameter should travel *logarithmically* —
    /// true of anything measured in hertz or seconds (CLAP has no flag for it;
    /// in-house processors say so here).
    ///
    /// It is a display property and nothing else: the value in `min..=max` is
    /// always the plugin's own unit, and `process` never learns which kind of
    /// slider produced it. But the difference is not cosmetic. A cutoff over
    /// 20 Hz–20 kHz on a linear control puts every musically useful setting in
    /// the first twentieth of the travel, where a pixel is a hundred hertz and
    /// the other 95% is dog whistles.
    ///
    /// Ignored when `min <= 0` — a logarithmic scale has no room for zero, and
    /// a "0 to 1 mix" is linear anyway.
    pub logarithmic: bool,
    /// Names for particular values — what a stepped parameter *means* at each
    /// of its steps: `0 = "Poly"`, `1 = "Mono"`, or a SoundFont's presets.
    ///
    /// Empty for a plain number. When it is not, a UI offers a chooser rather
    /// than a bar, and the readout says the name rather than the number. The
    /// values need not be contiguous: a preset is keyed `bank × 128 + program`,
    /// and most of that range is empty. A value with no name of its own reads
    /// as the nearest named one below it (see [`choice`](Self::choice)), which
    /// is what the processor itself does with it.
    pub choices: Vec<(f32, String)>,
    /// The heading this parameter sits under — "Filter", "LFO 1" — or `None`.
    ///
    /// A display grouping and nothing else: ids, ranges and order are what
    /// they are without it. A processor with fifty knobs is a wall of sliders
    /// without one; a UI draws a heading wherever this changes from one
    /// parameter to the next.
    pub section: Option<String>,
    /// Groups of [`choices`](Self::choices), as `(first value, name)` sorted
    /// by value: a choice belongs to the last group starting at or below it.
    /// A SoundFont's banks — so a UI can show a hundred and twenty-eight
    /// programs a bank at a time rather than as one list. Empty when the
    /// choices are not grouped.
    pub groups: Vec<(f32, String)>,
    /// What each of the [`choices`](Self::choices) is like, in a few words, as
    /// `(value, words)`, and **in the order to show them in**, which need not be
    /// that of their values. Empty when their names say enough, as they mostly do:
    /// this is for a choice that has a price, and somebody has to be told it.
    pub said: &'static [(f32, &'static str)],
}

impl ParamInfo {
    /// A continuous parameter whose default equals its current value — the common
    /// shape for the built-ins (their "default" isn't meaningfully distinct from
    /// the constructed value for the prototype UI).
    pub fn new(id: u32, name: impl Into<String>, min: f32, max: f32, value: f32) -> Self {
        Self {
            id,
            name: name.into(),
            min,
            max,
            value,
            default: value,
            stepped: false,
            logarithmic: false,
            choices: Vec::new(),
            section: None,
            groups: Vec::new(),
            said: &[],
        }
    }

    /// A stepped parameter whose steps are **named**, 0 to `names.len() - 1`:
    /// a mode switch. The UI draws a chooser.
    pub fn choice(id: u32, name: impl Into<String>, names: &[&str], value: f32) -> Self {
        let max = names.len().saturating_sub(1) as f32;
        Self::stepped(id, name, 0.0, max, value).named(
            names
                .iter()
                .enumerate()
                .map(|(i, n)| (i as f32, n.to_string()))
                .collect(),
        )
    }

    /// Name particular values (builder form) — see [`choices`](Self::choices).
    /// Sorted by value here, so every reader may rely on the order.
    pub fn named(mut self, mut choices: Vec<(f32, String)>) -> Self {
        choices.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.choices = choices;
        self
    }

    /// Group the choices (builder form) — see [`groups`](Self::groups).
    pub fn grouped(mut self, mut groups: Vec<(f32, String)>) -> Self {
        groups.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.groups = groups;
        self
    }

    /// Say what each choice is like, and in what order to show them (builder
    /// form) — see [`said`](Self::said).
    pub fn saying(mut self, said: &'static [(f32, &'static str)]) -> Self {
        self.said = said;
        self
    }

    /// The choices in the order to show them in, each with what is said of it.
    /// Those of which nothing is come last.
    pub fn listed(&self) -> Vec<(f32, &str, &'static str)> {
        let line = |v: f32| self.said.iter().position(|s| s.0 == v);
        let mut all: Vec<_> = self.choices.iter().map(|c| (line(c.0), c)).collect();
        all.sort_by_key(|(place, _)| place.unwrap_or(usize::MAX));
        let each = all.into_iter();
        each.map(|(at, (v, name))| (*v, name.as_str(), at.map_or("", |k| self.said[k].1)))
            .collect()
    }

    /// Which group a value falls in: the last one starting at or below it,
    /// or the first if it is below them all. `None` when there are no groups.
    pub fn group_of(&self, value: f32) -> Option<usize> {
        if self.groups.is_empty() {
            return None;
        }
        Some(
            self.groups
                .iter()
                .rposition(|(start, _)| *start <= value + 1e-3)
                .unwrap_or(0),
        )
    }

    /// Put this parameter under a heading (builder form).
    pub fn in_section(mut self, section: impl Into<String>) -> Self {
        self.section = Some(section.into());
        self
    }

    /// The named value `value` stands for: the one at or nearest below it, or
    /// the first if it is below them all. `None` when nothing is named.
    pub fn choice_at(&self, value: f32) -> Option<&(f32, String)> {
        let below = self.choices.iter().rev().find(|(v, _)| *v <= value + 1e-3);
        below.or(self.choices.first())
    }

    /// A **stepped** (integer/enum) parameter — the UI rounds to whole steps and
    /// can render it as a discrete chooser (CLAP `IS_STEPPED`/`IS_ENUM`).
    pub fn stepped(id: u32, name: impl Into<String>, min: f32, max: f32, value: f32) -> Self {
        Self::new(id, name, min, max, value).step()
    }

    /// Mark this param stepped (builder form).
    pub fn step(mut self) -> Self {
        self.stepped = true;
        self
    }

    /// Mark this param logarithmic (builder form) — hertz, seconds, ratios.
    pub fn log(mut self) -> Self {
        self.logarithmic = true;
        self
    }

    /// This parameter's span, on its own — what an automation lane keeps so it
    /// can still draw the curve on a machine without the plugin.
    pub fn scale(&self) -> Scale {
        Scale {
            min: self.min as f64,
            max: self.max as f64,
            logarithmic: self.logarithmic,
        }
    }

    /// Where `value` sits along this parameter's control, 0 to 1.
    ///
    /// Here rather than in a UI because it is the *parameter's* property: two
    /// frontends drawing the same plugin must put its cutoff in the same place,
    /// and an automation lane has to agree with both — which is why the maths
    /// itself lives in [`Scale`], where a lane can reach it.
    pub fn travel(&self, value: f32) -> f32 {
        self.scale().travel(value as f64) as f32
    }

    /// The value at a fraction of the control — the inverse of [`travel`], and
    /// rounded to whole steps for a stepped parameter.
    ///
    /// [`travel`]: Self::travel
    pub fn at(&self, travel: f32) -> f32 {
        let v = self.scale().at(travel as f64) as f32;
        let v = if self.stepped { v.round() } else { v };
        v.clamp(self.min, self.max.max(self.min))
    }

    /// Override the reset/default value (it isn't always the constructed value —
    /// e.g. a "mix" might construct at 0.3 but reset to 0).
    pub fn with_default(mut self, default: f32) -> Self {
        self.default = default;
        self
    }
}

/// The most parts an effect takes the sound into: see [`Plugin::take_apart`].
pub const PARTS: usize = 4;

/// The parts of a block, left and right of each.
pub type Parts<'a> = [[&'a mut [f32]; 2]; PARTS];

/// One hosted processor. `Send` so a freshly-instantiated plugin can be handed
/// from the (non-realtime) instantiation site to the audio thread over a ring.
pub trait Plugin: Send {
    fn kind(&self) -> PluginKind;
    fn name(&self) -> &str;

    /// Prepare for `sample_rate` and a maximum block of `max_block` frames.
    /// Always called off the audio thread before the plugin goes live.
    fn prepare(&mut self, sample_rate: f32, max_block: usize);

    /// Process one stereo block. `notes` is sorted by frame, every frame is
    /// `< l.len()`. Instruments **overwrite** `l`/`r`; effects edit in place.
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]);

    /// The same of an instrument some of whose outputs are wanted apart: what is in
    /// those is not in `l` and `r`. They are silent when it is called.
    ///
    /// Default: it has none, and all of it is in `l` and `r`.
    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        _outs: &mut Outs<'_>,
    ) {
        self.process(l, r, notes);
    }

    /// Whether it ever has outputs to be had apart: see
    /// [`process_outs`](Self::process_outs).
    fn has_outs(&self) -> bool {
        !self.outs().is_empty()
    }

    /// Those of an instrument that nobody here has made, which is the only one to know
    /// what they are. What a built-in has to offer is in the project.
    fn outs(&self) -> Vec<Out> {
        Vec::new()
    }

    fn params(&self) -> Vec<ParamInfo> {
        Vec::new()
    }
    fn set_param(&mut self, _id: u32, _value: f32) {}

    /// The same, from a hand that is turning a knob at this moment: the one kind
    /// of change a processor may smooth.
    ///
    /// Everything else that moves a parameter is part of the project (a lane, a
    /// controller, a preset, an undo, the values a project is opened with) and
    /// comes through [`set_param`](Self::set_param). How those land is part of
    /// how the project sounds, so it must not change when the processor learns
    /// to glide. Default: no difference.
    fn turn(&mut self, id: u32, value: f32) {
        self.set_param(id, value);
    }

    /// Parameter moves the plugin made **itself** — a knob turned in its own
    /// editor, a preset it loaded, a control surface it listens to directly.
    ///
    /// Reported through `report` and then forgotten, so the caller sees each
    /// move once. Called after every [`process`](Plugin::process), **on the
    /// audio thread**: an implementation reports out of a buffer it already
    /// owns and allocates nothing.
    ///
    /// This exists because a plugin's parameters are not the host's to know
    /// otherwise. The host writes them with [`set_param`](Plugin::set_param)
    /// and reads them with [`params`](Plugin::params), and neither says *when*
    /// one moved — so without this, a knob turned in the plugin's own window
    /// is a change the document never hears about: it survives inside a saved
    /// state chunk and is invisible to the parameter editor, to an automation
    /// lane, and to undo.
    ///
    /// The built-ins have no editors of their own, so none of them implements
    /// it. CLAP is the format that needs it: a CLAP plugin reports its own
    /// moves on the *audio* thread's output event queue, which no main-thread
    /// handle can reach — VST3 and LV2 hand theirs to the host on the main
    /// thread, and reach the document through their handles instead.
    fn take_param_edits(&mut self, _report: &mut dyn FnMut(u32, f32)) {}

    /// Feed an external side-chain detector signal (mono) for the **next**
    /// [`process`](Plugin::process) call only. Default: ignored. Built-in
    /// dynamics (compressor/gate) use it as the detector in place of their own
    /// input. The slice lives only for the call, so an implementer must copy what
    /// it needs (into a buffer pre-sized in [`prepare`](Plugin::prepare)).
    fn set_sidechain(&mut self, _detector: &[f32]) {}

    /// Whether an **effect** is to be handed notes: those of the track its
    /// side-chain comes from, live and recorded, in [`process`](Plugin::process)
    /// as an instrument is handed its own. Asked once, off the audio thread,
    /// when the processor goes live. They come with the sound that was made
    /// when they were played, however late that reaches the effect; and that
    /// track is rendered first where the routing lets it, so that its sound is
    /// not a block behind either. That sound is taken before the fader, so what
    /// is listened to can be muted, or left out of a solo, and still be heard
    /// here. An effect that says no is never handed any notes, and its
    /// side-chain is what comes out of the fader.
    fn hears_notes(&self) -> bool {
        false
    }

    /// Which of its parameters, if any, is settled when it is made: a latency
    /// there is a choice of. The host reads [`latency`](Plugin::latency) once,
    /// so it makes the processor anew when that one is changed, and the
    /// processor holds to what it was given before its first block.
    fn settled(&self) -> Option<u32> {
        None
    }

    /// Whether [`set_song`](Plugin::set_song) does anything. Asked once, off
    /// the audio thread, when the processor goes live: one that says no costs
    /// nothing and is never told.
    fn follows_song(&self) -> bool {
        false
    }

    /// Where the song is, for the **next** [`process`](Plugin::process) call
    /// only: at frame 0, and again at every sample of the block where the tempo
    /// or the meter changes or the song jumps. Never empty, and in order.
    fn set_song(&mut self, _song: &[SongPosition]) {}

    /// Where an editor can watch this processor work, if it has anything to
    /// show that cannot be read off the sound. Asked once, off the audio
    /// thread, when the processor is made; see [`Watch`], which costs nothing
    /// until somebody looks.
    fn watch(&self) -> Option<std::sync::Arc<Watch>> {
        None
    }

    /// Whether this is an **effect for notes**: one that stands before the
    /// instrument and changes what it is told to play. Asked once, off the audio
    /// thread, when the processor goes live. One that says yes is handed its
    /// track's notes in [`shape`](Self::shape) every block, and
    /// [`process`](Self::process) is never called.
    fn shapes_notes(&self) -> bool {
        false
    }

    /// Read a block's notes and write what is to be played instead into `out`,
    /// both sorted by frame. Never more than `out` has room for: what does not
    /// go in waits for the next block, since a note's end must not be lost.
    ///
    /// The beat it is told ([`set_song`](Self::set_song)) is the exact one at
    /// that sample; a note on a beat belongs on the sample nearest to it.
    ///
    /// Called for every block of `frames`, notes or not. With `bypassed` it
    /// ends whatever it has made and lets everything by as it came, so that a
    /// switch thrown in the middle of a note leaves nothing sounding.
    ///
    /// Default: everything goes by.
    fn shape(&mut self, notes: &[NoteEvent], out: &mut Vec<NoteEvent>, frames: u32, bypassed: bool) {
        let _ = (frames, bypassed);
        let room = out.capacity() - out.len();
        out.extend_from_slice(&notes[..notes.len().min(room)]);
    }

    /// The first half of an effect that has others on the parts of its sound
    /// ([`BuiltinId::parts`]): take `l` and `r` apart into `parts`, each as long.
    /// Whoever runs it then runs what is on each part, over that part, and has
    /// [`put_together`](Self::put_together) called with what came out. With
    /// nothing on any of them, [`process`](Self::process) is called instead and
    /// does both.
    ///
    /// Default: all of it is in the first.
    fn take_apart(&mut self, l: &[f32], r: &[f32], parts: &mut Parts<'_>) {
        for (k, [a, b]) in parts.iter_mut().enumerate() {
            match k {
                0 => {
                    a.copy_from_slice(l);
                    b.copy_from_slice(r);
                }
                _ => {
                    a.fill(0.0);
                    b.fill(0.0);
                }
            }
        }
    }

    /// The other half: write what `parts` come to into `l` and `r`.
    fn put_together(&mut self, parts: &Parts<'_>, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        for [a, b] in parts {
            l.iter_mut().zip(a.iter()).for_each(|(l, x)| *l += x);
            r.iter_mut().zip(b.iter()).for_each(|(r, x)| *r += x);
        }
    }

    /// Whether it says what it is played to something outside the machine. Asked once,
    /// when it is made. Muting its track then ends its notes, since nothing it puts out
    /// could be turned down.
    fn sends(&self) -> bool {
        false
    }

    /// Hand over what it has to say since it was last asked, in MIDI's bytes: which
    /// frame of the block, which can lie before or after it, and how many of them are
    /// any. Realtime-safe.
    fn take_sent(&mut self, _to: &mut dyn FnMut(i32, [u8; 3], u8)) {}

    /// Release every sounding note (called on stop/seek so nothing hangs).
    /// Effects don't need this; instruments should silence gracefully.
    fn all_notes_off(&mut self) {}

    /// Reported processing latency in samples at the activated sample rate. The
    /// mixer compensates (delays the shorter parallel branches) so summed paths
    /// stay phase-aligned. 0 = no reported latency. Built-ins are all 0 (including
    /// `Delay`, whose dry path is zero-latency — the echo is intended signal, not
    /// algorithmic latency); a CLAP plugin reports its `clap.latency`.
    fn latency(&self) -> u32 {
        0
    }

    /// Where to leave this processor a new state while it plays, if it has any
    /// beyond its parameters. Asked once, off the audio thread, when it is
    /// made. A hosted plugin has a handle of its own for that, and is made
    /// again instead.
    fn takes_state(&self) -> Option<std::sync::Arc<dyn TakesState>> {
        None
    }
}

// ---------------------------------------------------------------------------
// Built-in registry
// ---------------------------------------------------------------------------

/// The effects for notes: what stands before an instrument and changes what it is
/// told to play ([`Plugin::shapes_notes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShaperId {
    /// A chord held, played a note at a time.
    Arpeggiator,
    /// One key, a whole chord.
    Chord,
    /// Every note one of a scale.
    Scale,
    /// Notes that come again, fainter.
    NoteEcho,
    /// How hard notes are struck, and how evenly.
    Velocity,
    /// Which keys and which strengths get through, and where to.
    KeyRange,
}

impl ShaperId {
    pub const ALL: [ShaperId; 6] = [
        ShaperId::Arpeggiator,
        ShaperId::Chord,
        ShaperId::Scale,
        ShaperId::NoteEcho,
        ShaperId::Velocity,
        ShaperId::KeyRange,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            ShaperId::Arpeggiator => "Arpeggiator",
            ShaperId::Chord => "Chord",
            ShaperId::Scale => "Scale",
            ShaperId::NoteEcho => "Note Echo",
            ShaperId::Velocity => "Velocity",
            ShaperId::KeyRange => "Key Range",
        }
    }

    /// What it does, for somebody choosing one.
    pub const fn says(self) -> &'static str {
        match self {
            ShaperId::Arpeggiator => "The keys held, a note at a time, to a rhythm you draw",
            ShaperId::Chord => "A whole chord from one key, strummed if you like",
            ShaperId::Scale => "Every note one of a scale, so that none is wrong",
            ShaperId::NoteEcho => "Notes that come again in time, fainter, or up and up",
            ShaperId::Velocity => "How hard notes are struck: evened out, bent or left to chance",
            ShaperId::KeyRange => "Only some of the keys, moved up or down: for a split keyboard",
        }
    }
}

/// Which of the machines the semi-modular synthesiser has after its voices: the
/// effects modelled on circuits, each a built-in of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MachineId {
    JunoChorus,
    Dimension,
    StringEnsemble,
    BbdFlanger,
    BbdDelay,
    TapeEcho,
    SpringReverb,
    PlateReverb,
    Phaser,
    Rotary,
    RingMod,
    Shifter,
    Drive,
}

impl MachineId {
    pub const ALL: [MachineId; 13] = [
        MachineId::JunoChorus,
        MachineId::Dimension,
        MachineId::StringEnsemble,
        MachineId::BbdFlanger,
        MachineId::BbdDelay,
        MachineId::TapeEcho,
        MachineId::SpringReverb,
        MachineId::PlateReverb,
        MachineId::Phaser,
        MachineId::Rotary,
        MachineId::RingMod,
        MachineId::Shifter,
        MachineId::Drive,
    ];

    /// What it is called: by whoever makes one, too.
    pub const fn name(self) -> &'static str {
        match self {
            MachineId::JunoChorus => "Juno Chorus",
            MachineId::Dimension => "Dimension",
            MachineId::StringEnsemble => "String Ensemble",
            MachineId::BbdFlanger => "BBD Flanger",
            MachineId::BbdDelay => "BBD Delay",
            MachineId::TapeEcho => "Tape Echo",
            MachineId::SpringReverb => "Spring Reverb",
            MachineId::PlateReverb => "Plate Reverb",
            MachineId::Phaser => "Phaser",
            MachineId::Rotary => "Rotary Speaker",
            MachineId::RingMod => "Ring Modulator",
            MachineId::Shifter => "Frequency Shifter",
            MachineId::Drive => "Drive",
        }
    }
}

/// Identifies a built-in plugin so the UI can request one over the command ring.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BuiltinId {
    PolySynth,
    Gain,
    LowPass,
    Delay,
    // The composable "stock effects" shelf — each one primitive. `LowPass` is
    // kept for save-compat; `Filter` is its multi-mode superset.
    Filter,
    Eq,
    Compressor,
    Gate,
    Reverb,
    Saturator,
    Chorus,
    Flanger,
    StereoUtil,
    DrumMachine,
    /// The chip synthesiser.
    Retro,
    /// The speech synthesiser.
    Speech,
    /// The string instrument: guitars, fiddles, harps and pianos.
    Strings,
    /// The wind instrument: flutes, reeds and brass.
    Winds,
    /// The semi-modular synthesiser.
    Modular,
    /// The spectral synthesiser: sound made as partials and bands of noise.
    Spectral,
    /// An effect modelled on a circuit.
    Machine(MachineId),
    /// The string instrument's pedals, amplifier and cabinet.
    GuitarAmp,
    /// The room the strings and the winds play in.
    Room,
    /// What the drum machine's kit goes through.
    DrumBus,
    /// PolySynth's chorus.
    Section,
    /// The FM synthesiser: eight operators and a matrix.
    Fm,
    /// The wavetable synthesiser.
    Wavetable,
    /// The sampler: one recording across the keys, or a great many.
    Sampler,
    /// Tines and reeds, struck, and the pickups beside them.
    ElectricPiano,
    /// The tonewheel organ.
    Organ,
    /// The limiter: nothing over the ceiling, between the samples either.
    Limiter,
    /// The multiband compressor, which turns up as well as down.
    Multiband,
    /// The transient shaper: how a sound begins against how it goes on.
    Transient,
    /// The convolution reverb: a place, or a box, as it was recorded.
    Convolution,
    /// The granular effect: what goes in, in grains.
    Granular,
    /// The glitch effect: what goes in cut up, turned round and repeated, in time.
    Glitch,
    /// The pitch corrector for a voice.
    VocalTune,
    /// The vocoder: one sound with the mouth of another.
    Vocoder,
    /// Motors, engines, presses and the rest of a factory.
    Machinery,
    /// An effect for notes, which stands before the instrument.
    Shaper(ShaperId),
    /// The sound taken apart, by frequency or into middle and sides, for effects
    /// on each part of it.
    Split,
    /// A synth on the other end of a cable, which is sent the notes.
    External,
    /// The de-esser: what is sharp in a voice turned down.
    DeEsser,
    /// What is there all the time in a recording turned down under what is not.
    NoiseRemover,
}

impl BuiltinId {
    pub const ALL: [BuiltinId; 61] = [
        BuiltinId::PolySynth,
        BuiltinId::Gain,
        BuiltinId::LowPass,
        BuiltinId::Delay,
        BuiltinId::Filter,
        BuiltinId::Eq,
        BuiltinId::Compressor,
        BuiltinId::Gate,
        BuiltinId::Reverb,
        BuiltinId::Saturator,
        BuiltinId::Chorus,
        BuiltinId::Flanger,
        BuiltinId::StereoUtil,
        BuiltinId::DrumMachine,
        BuiltinId::Retro,
        BuiltinId::Speech,
        BuiltinId::Strings,
        BuiltinId::Winds,
        BuiltinId::Modular,
        BuiltinId::Spectral,
        BuiltinId::Machine(MachineId::JunoChorus),
        BuiltinId::Machine(MachineId::Dimension),
        BuiltinId::Machine(MachineId::StringEnsemble),
        BuiltinId::Machine(MachineId::BbdFlanger),
        BuiltinId::Machine(MachineId::BbdDelay),
        BuiltinId::Machine(MachineId::TapeEcho),
        BuiltinId::Machine(MachineId::SpringReverb),
        BuiltinId::Machine(MachineId::PlateReverb),
        BuiltinId::Machine(MachineId::Phaser),
        BuiltinId::Machine(MachineId::Rotary),
        BuiltinId::Machine(MachineId::RingMod),
        BuiltinId::Machine(MachineId::Shifter),
        BuiltinId::Machine(MachineId::Drive),
        BuiltinId::GuitarAmp,
        BuiltinId::Room,
        BuiltinId::DrumBus,
        BuiltinId::Section,
        BuiltinId::Fm,
        BuiltinId::Wavetable,
        BuiltinId::Sampler,
        BuiltinId::ElectricPiano,
        BuiltinId::Organ,
        BuiltinId::Limiter,
        BuiltinId::Multiband,
        BuiltinId::Transient,
        BuiltinId::Convolution,
        BuiltinId::Granular,
        BuiltinId::Glitch,
        BuiltinId::VocalTune,
        BuiltinId::Vocoder,
        BuiltinId::Machinery,
        BuiltinId::Shaper(ShaperId::Arpeggiator),
        BuiltinId::Shaper(ShaperId::Chord),
        BuiltinId::Shaper(ShaperId::Scale),
        BuiltinId::Shaper(ShaperId::NoteEcho),
        BuiltinId::Shaper(ShaperId::Velocity),
        BuiltinId::Shaper(ShaperId::KeyRange),
        BuiltinId::Split,
        BuiltinId::External,
        BuiltinId::DeEsser,
        BuiltinId::NoiseRemover,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            BuiltinId::PolySynth => "PolySynth",
            BuiltinId::Gain => "Gain",
            BuiltinId::LowPass => "LowPass",
            BuiltinId::Delay => "Delay",
            BuiltinId::Filter => "Filter",
            BuiltinId::Eq => "EQ",
            BuiltinId::Compressor => "Compressor",
            BuiltinId::Gate => "Gate",
            BuiltinId::Reverb => "Reverb",
            BuiltinId::Saturator => "Saturator",
            BuiltinId::Chorus => "Chorus",
            BuiltinId::Flanger => "Flanger",
            BuiltinId::StereoUtil => "Stereo Util",
            BuiltinId::DrumMachine => "Drum Machine",
            BuiltinId::Retro => "Chip Synth",
            BuiltinId::Speech => "Speech Synth",
            BuiltinId::Strings => "Strings",
            BuiltinId::Winds => "Winds",
            BuiltinId::Modular => "Semi-Modular",
            BuiltinId::Spectral => "Spectral Synth",
            BuiltinId::Machine(m) => m.name(),
            BuiltinId::GuitarAmp => "Guitar Amp",
            BuiltinId::Room => "Room",
            BuiltinId::DrumBus => "Drum Bus",
            BuiltinId::Section => "Section Chorus",
            BuiltinId::Fm => "FM Synth",
            BuiltinId::Wavetable => "Wavetable Synth",
            BuiltinId::Sampler => "Sampler",
            BuiltinId::ElectricPiano => "Electric Piano",
            BuiltinId::Organ => "Tonewheel Organ",
            BuiltinId::Limiter => "Limiter",
            BuiltinId::Multiband => "Multiband Compressor",
            BuiltinId::Transient => "Transient Shaper",
            BuiltinId::Convolution => "Convolution Reverb",
            BuiltinId::Granular => "Granular",
            BuiltinId::Glitch => "Glitch",
            BuiltinId::VocalTune => "Vocal Tune",
            BuiltinId::Vocoder => "Vocoder",
            BuiltinId::Machinery => "Machinery",
            BuiltinId::Shaper(s) => s.name(),
            BuiltinId::Split => "Split",
            BuiltinId::External => "External Instrument",
            BuiltinId::DeEsser => "De-esser",
            BuiltinId::NoiseRemover => "Noise Remover",
        }
    }

    /// How many parts it can take the sound into, for effects to be on: 0 for
    /// anything but a split. How many it does take it into is for its parameters
    /// to say. See [`Plugin::take_apart`].
    pub fn parts(self) -> usize {
        match self {
            BuiltinId::Split => PARTS,
            _ => 0,
        }
    }

    /// Whether it does anything with what another track sounds like, or with the notes
    /// there: a side-chain given to any other is not heard.
    pub fn hears_another(self) -> bool {
        use BuiltinId::*;
        matches!(self, Filter | Eq | Compressor | Gate | Multiband | Glitch | VocalTune | Vocoder)
    }

    /// Whether it is an effect for notes, and so stands before the instrument
    /// wherever in a track's effects it is kept: [`Plugin::shapes_notes`], for
    /// whoever has only the name of one.
    pub fn shapes_notes(self) -> bool {
        matches!(self, BuiltinId::Shaper(_))
    }

    pub fn kind(self) -> PluginKind {
        match self {
            BuiltinId::PolySynth
            | BuiltinId::DrumMachine
            | BuiltinId::Retro
            | BuiltinId::Speech
            | BuiltinId::Strings
            | BuiltinId::Winds
            | BuiltinId::Modular
            | BuiltinId::Spectral
            | BuiltinId::Fm
            | BuiltinId::Wavetable
            | BuiltinId::Sampler
            | BuiltinId::ElectricPiano
            | BuiltinId::Organ
            | BuiltinId::Machinery
            | BuiltinId::External => PluginKind::Instrument,
            _ => PluginKind::Effect,
        }
    }

    /// Whether it reads what is written on a note ([`NoteEvent::Mark`]). One
    /// that does is told how long every note is, written on or not.
    pub fn reads_marks(self) -> bool {
        matches!(
            self,
            BuiltinId::Speech | BuiltinId::Strings | BuiltinId::Winds
        )
    }
}

// ---------------------------------------------------------------------------
// PluginRef — the serializable key
// ---------------------------------------------------------------------------

/// A reference to a plugin **by key rather than by hosted instance** — the one
/// form a document model, a command, or a wire protocol may carry. It names a
/// plugin without depending on any hosting backend, so a project loads and an
/// edit replays on a build with every format feature switched off. A host
/// resolves it into a live [`Plugin`] at instantiate time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginRef {
    /// One of the always-available built-ins. Serialized by its stable variant
    /// name (see `builtin_id`) so saved projects survive enum reordering.
    Builtin(#[serde(with = "builtin_id")] BuiltinId),
    /// A CLAP plugin: the `.clap` bundle on disk plus the plugin id within it.
    Clap { bundle: PathBuf, id: String },
    /// An LV2 plugin, identified by its globally unique URI (the lilv world
    /// resolves the URI to a bundle at instantiate time, so no path is stored).
    Lv2 { uri: String },
    /// A VST3 plugin: the `.vst3` bundle (or bare `.so`) on disk plus the class
    /// UID within it, as 32 hex chars (a module can export several classes).
    Vst3 { module: PathBuf, uid: String },
    /// The built-in SoundFont player, playing this `.sf2` file.
    ///
    /// The file is part of the *key*, not of the patch, the way a CLAP bundle
    /// is: a different file is a different instrument with a different list of
    /// presets, and resolving one means reading the file. Unlike a CLAP bundle
    /// the processor is the same either way, so the player's parameters mean
    /// the same thing whichever file it holds — which is why the document may
    /// point an existing slot at another file without forgetting its patch
    /// (see [`PluginRef::same_processor`]).
    SoundFont { path: PathBuf },
}

impl PluginRef {
    /// What to call it in a word or two, without asking whoever made it.
    pub fn called(&self) -> String {
        match self {
            PluginRef::Builtin(id) => id.display_name().to_string(),
            PluginRef::Clap { bundle, id } => bundle
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| id.clone()),
            PluginRef::Lv2 { uri } => uri
                .rsplit(['/', '#'])
                .find(|s| !s.is_empty())
                .unwrap_or(uri)
                .to_string(),
            PluginRef::Vst3 { module, uid } => module
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| uid.clone()),
            // The bank's file name: which bank is the thing worth reading on a
            // strip, and every one of them is "the SoundFont player".
            PluginRef::SoundFont { path } => path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "SoundFont".to_string()),
        }
    }

    /// Whether it stands before the instrument and changes its notes: see
    /// [`BuiltinId::shapes_notes`]. Only the built-ins have any.
    pub fn shapes_notes(&self) -> bool {
        matches!(self, PluginRef::Builtin(id) if id.shapes_notes())
    }

    /// Whether the instrument it stands for is outside the machine, and is only sent its
    /// notes: see [`Plugin::sends`].
    pub fn is_outside(&self) -> bool {
        *self == PluginRef::Builtin(BuiltinId::External)
    }

    /// See [`BuiltinId::hears_another`]. Of somebody else's plugin it is not known.
    pub fn hears_another(&self) -> bool {
        match self {
            PluginRef::Builtin(id) => id.hears_another(),
            PluginRef::SoundFont { .. } => false,
            _ => true,
        }
    }

    /// See [`BuiltinId::parts`]. Only a built-in has any.
    pub fn parts(&self) -> usize {
        match self {
            PluginRef::Builtin(id) => id.parts(),
            _ => 0,
        }
    }

    /// Whether it can be run faster than the project. Not an effect for notes, or an
    /// instrument outside the machine, which has no sound; and not a split, whose sound goes through others on the
    /// way.
    pub fn oversamples(&self) -> bool {
        !self.shapes_notes() && self.parts() == 0 && !self.is_outside()
    }

    /// Whether `self` and `other` name the same *processor*, perhaps loaded
    /// with different content — so the same parameter ids mean the same
    /// things on both, and an instance can be moved from one to the other
    /// keeping its patch.
    ///
    /// True of a key and itself, and of two SoundFont keys whatever their
    /// files. Nothing else: two CLAP bundles are two unrelated programs.
    pub fn same_processor(&self, other: &PluginRef) -> bool {
        self == other
            || matches!(
                (self, other),
                (PluginRef::SoundFont { .. }, PluginRef::SoundFont { .. })
            )
    }

    /// The SoundFont key for `path`.
    pub fn soundfont(path: impl Into<PathBuf>) -> Self {
        PluginRef::SoundFont { path: path.into() }
    }
}

/// Serialize [`BuiltinId`] as a stable string, so the on-disk form is
/// independent of the enum's declaration order and reordering the variants
/// can never silently repoint a saved project at a different processor.
mod builtin_id {
    use super::{BuiltinId, MachineId, ShaperId};
    use serde::de::{Error, Unexpected};
    use serde::{Deserialize, Deserializer, Serializer};

    fn name(id: BuiltinId) -> &'static str {
        match id {
            BuiltinId::PolySynth => "PolySynth",
            BuiltinId::Gain => "Gain",
            BuiltinId::LowPass => "LowPass",
            BuiltinId::Delay => "Delay",
            BuiltinId::Filter => "Filter",
            BuiltinId::Eq => "Eq",
            BuiltinId::Compressor => "Compressor",
            BuiltinId::Gate => "Gate",
            BuiltinId::Reverb => "Reverb",
            BuiltinId::Saturator => "Saturator",
            BuiltinId::Chorus => "Chorus",
            BuiltinId::Flanger => "Flanger",
            BuiltinId::StereoUtil => "StereoUtil",
            BuiltinId::DrumMachine => "DrumMachine",
            BuiltinId::Retro => "Retro",
            BuiltinId::Speech => "Speech",
            BuiltinId::Strings => "Strings",
            BuiltinId::Winds => "Winds",
            BuiltinId::Modular => "Modular",
            BuiltinId::Spectral => "Spectral",
            BuiltinId::Machine(MachineId::JunoChorus) => "JunoChorus",
            BuiltinId::Machine(MachineId::Dimension) => "Dimension",
            BuiltinId::Machine(MachineId::StringEnsemble) => "StringEnsemble",
            BuiltinId::Machine(MachineId::BbdFlanger) => "BbdFlanger",
            BuiltinId::Machine(MachineId::BbdDelay) => "BbdDelay",
            BuiltinId::Machine(MachineId::TapeEcho) => "TapeEcho",
            BuiltinId::Machine(MachineId::SpringReverb) => "SpringReverb",
            BuiltinId::Machine(MachineId::PlateReverb) => "PlateReverb",
            BuiltinId::Machine(MachineId::Phaser) => "Phaser",
            BuiltinId::Machine(MachineId::Rotary) => "Rotary",
            BuiltinId::Machine(MachineId::RingMod) => "RingMod",
            BuiltinId::Machine(MachineId::Shifter) => "Shifter",
            BuiltinId::Machine(MachineId::Drive) => "AnalogDrive",
            BuiltinId::GuitarAmp => "GuitarAmp",
            BuiltinId::Room => "Room",
            BuiltinId::DrumBus => "DrumBus",
            BuiltinId::Section => "Section",
            BuiltinId::Fm => "Fm",
            BuiltinId::Wavetable => "Wavetable",
            BuiltinId::Sampler => "Sampler",
            BuiltinId::ElectricPiano => "ElectricPiano",
            BuiltinId::Organ => "Organ",
            BuiltinId::Limiter => "Limiter",
            BuiltinId::Multiband => "Multiband",
            BuiltinId::Transient => "Transient",
            BuiltinId::Convolution => "Convolution",
            BuiltinId::Granular => "Granular",
            BuiltinId::Glitch => "Glitch",
            BuiltinId::VocalTune => "VocalTune",
            BuiltinId::Vocoder => "Vocoder",
            BuiltinId::Machinery => "Machinery",
            BuiltinId::Shaper(ShaperId::Arpeggiator) => "Arpeggiator",
            BuiltinId::Shaper(ShaperId::Chord) => "Chord",
            BuiltinId::Shaper(ShaperId::Scale) => "Scale",
            BuiltinId::Shaper(ShaperId::NoteEcho) => "NoteEcho",
            BuiltinId::Shaper(ShaperId::Velocity) => "Velocity",
            BuiltinId::Shaper(ShaperId::KeyRange) => "KeyRange",
            BuiltinId::Split => "Split",
            BuiltinId::External => "External",
            BuiltinId::DeEsser => "DeEsser",
            BuiltinId::NoiseRemover => "NoiseRemover",
        }
    }

    pub fn serialize<S: Serializer>(id: &BuiltinId, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(name(*id))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BuiltinId, D::Error> {
        let s = String::deserialize(d)?;
        BuiltinId::ALL
            .into_iter()
            .find(|&id| name(id) == s)
            .ok_or_else(|| Error::invalid_value(Unexpected::Str(&s), &"a built-in plugin name"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_value_and_its_group_are_the_ones_at_or_below_it() {
        let info = ParamInfo::stepped(0, "preset", 0.0, 300.0, 0.0)
            .named(vec![
                (130.0, "b".into()),
                (0.0, "a".into()),
                (256.0, "c".into()),
            ])
            .grouped(vec![(128.0, "Bank 1".into()), (0.0, "Bank 0".into())]);
        // Sorted on the way in, whatever order they were given in.
        assert_eq!(info.choices[0].1, "a");
        assert_eq!(info.groups[0].1, "Bank 0");
        assert_eq!(info.choice_at(129.0).unwrap().1, "a");
        assert_eq!(info.choice_at(130.0).unwrap().1, "b");
        assert_eq!(info.choice_at(-1.0).unwrap().1, "a");
        assert_eq!(info.group_of(130.0), Some(1));
        assert_eq!(info.group_of(127.0), Some(0));
        assert_eq!(info.group_of(-1.0), Some(0));
        assert_eq!(ParamInfo::new(1, "x", 0.0, 1.0, 0.0).group_of(0.5), None);
    }

    #[test]
    fn choices_are_listed_as_they_are_to_be_shown_and_none_is_left_out() {
        let info = ParamInfo::choice(0, "quality", &["a", "b", "c"], 0.0);
        assert_eq!(info.listed()[1], (1.0, "b", ""));
        let info = info.saying(&[(2.0, "rough"), (0.0, "fine")]);
        let all = [(2.0, "c", "rough"), (0.0, "a", "fine"), (1.0, "b", "")];
        assert_eq!(info.listed(), all);
        assert_eq!(info.choices[2].1, "c", "by value, as ever");
    }

    #[test]
    fn a_control_reads_back_the_value_it_was_put_at() {
        // The property every slider depends on: put the handle somewhere, read
        // the number, and putting the handle back at the number it reports must
        // not move it. Asserted on both scales, because the logarithmic one is
        // an exp/ln round trip and those are exactly the ones that drift.
        let linear = ParamInfo::new(1, "mix", 0.0, 1.0, 0.5);
        let log = ParamInfo::new(2, "cutoff", 20.0, 20_000.0, 440.0).log();
        for info in [&linear, &log] {
            for step in 0..=20 {
                let t = step as f32 / 20.0;
                let v = info.at(t);
                assert!(
                    (info.travel(v) - t).abs() < 1e-4,
                    "{} at {t} gave {v}, which reads back as {}",
                    info.name,
                    info.travel(v)
                );
            }
        }
    }

    #[test]
    fn a_logarithmic_control_puts_the_useful_octaves_in_the_middle() {
        // The whole reason the flag exists. 20 Hz–20 kHz is ten octaves; on a
        // linear control the first five of them share the bottom 3% of the
        // travel, which is a pixel or two on any real slider.
        let log = ParamInfo::new(1, "cutoff", 20.0, 20_000.0, 440.0).log();
        let linear = ParamInfo::new(1, "cutoff", 20.0, 20_000.0, 440.0);
        assert!(
            linear.travel(640.0) < 0.05,
            "the linear one really is that bad"
        );
        // 640 Hz is five octaves up from 20, i.e. halfway in octaves.
        assert!(
            (log.travel(640.0) - 0.5).abs() < 0.01,
            "got {}",
            log.travel(640.0)
        );
        assert_eq!(log.travel(20.0), 0.0);
        assert_eq!(log.travel(20_000.0), 1.0);
    }

    #[test]
    fn a_scale_with_no_room_for_a_logarithm_stays_linear() {
        // A "0 to 1 depth" marked logarithmic by mistake, or a plugin that
        // reports a range starting at zero. `ln(0)` is negative infinity and a
        // slider drawn at negative infinity is a slider that has vanished.
        let zero = ParamInfo::new(1, "depth", 0.0, 10.0, 1.0).log();
        assert_eq!(zero.travel(5.0), 0.5, "fell back to linear");
        assert_eq!(zero.at(0.5), 5.0);
        let degenerate = ParamInfo::new(2, "fixed", 1.0, 1.0, 1.0).log();
        assert_eq!(degenerate.travel(1.0), 0.0, "no range to travel");
        assert_eq!(degenerate.at(0.7), 1.0);
    }

    #[test]
    fn frame_is_total_over_all_variants() {
        let evs = [
            NoteEvent::On {
                frame: 7,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            },
            NoteEvent::Off {
                frame: 7,
                pitch: 60,
                channel: 0,
            },
            NoteEvent::Cc {
                frame: 7,
                controller: 1,
                value: 64,
                channel: 0,
            },
            NoteEvent::PitchBend { frame: 7, value: 0, channel: 0 },
            NoteEvent::ProgramChange {
                frame: 7,
                program: 3,
                channel: 0,
            },
            NoteEvent::ChannelPressure {
                frame: 7,
                value: 80,
                channel: 0,
            },
        ];
        assert!(
            evs.iter().all(|e| e.frame() == 7),
            "frame() is total over every variant"
        );
    }

    /// The serialized name of a built-in is a **stable key**: reordering or
    /// inserting `BuiltinId` variants must never change what a saved project
    /// resolves to. Round-trip every variant through the adapter to pin that.
    #[test]
    fn builtin_ref_round_trips_by_stable_name() {
        for id in BuiltinId::ALL {
            let r = PluginRef::Builtin(id);
            let json = serde_json::to_string(&r).expect("serialize");
            let variant = match id {
                // `Drive` alone could be anything.
                BuiltinId::Machine(MachineId::Drive) => "AnalogDrive".into(),
                BuiltinId::Machine(m) => format!("{m:?}"),
                BuiltinId::Shaper(s) => format!("{s:?}"),
                _ => format!("{id:?}"),
            };
            assert!(
                json.contains(&format!("\"{variant}\"")) || matches!(id, BuiltinId::Eq),
                "{id:?} should serialize under its variant name, got {json}"
            );
            assert_eq!(
                serde_json::from_str::<PluginRef>(&json).expect("deserialize"),
                r
            );
        }
    }

    /// An unknown built-in name is an error, not a silent default — a project
    /// saved by a newer build must fail loudly rather than load as a Gain.
    #[test]
    fn unknown_builtin_name_is_rejected() {
        assert!(serde_json::from_str::<PluginRef>(r#"{"Builtin":"Theremin"}"#).is_err());
    }
}
