//! **The compiler** — the document, rendered as a program the engine can run.
//!
//! This is the model→engine crossing, and it is a *pure function*: documents and
//! plain values in, an [`Arc<Program>`] out. No devices, no threads, no
//! `unsafe`, nothing that has to be running for a test to call it. That is
//! deliberate — it is the piece where a wrong answer is silent (a note that
//! never sounds, a lane that drives nothing), so it is the piece that most needs
//! to be testable without an audio card. [`compile_again`] is the same function
//! for somebody who compiles a song over and over: it is given what is still good
//! of the last time ([`Kept`]), and is as quick as the edit is small.
//!
//! # What crosses here, and only here
//!
//! **Musical time becomes samples.** [`MusicalTime`] goes in; `u64` sample
//! positions come out. The engine has no notion of a beat and the document has
//! no notion of a sample rate, so this one function is the entire boundary
//! between them — which is why a tempo bug has exactly one place to be.
//!
//! Every conversion is a **difference of two absolute positions**, never a
//! duration converted on its own: a note's length is `end_samples −
//! start_samples`. Convert a duration independently of where it starts and a
//! tempo change inside it silently shortens it.
//!
//! # What the compiler answers so the engine doesn't have to
//!
//! Beyond the [`ProgramBuilder`]'s own analysis passes (order, solo, VCA, PDC):
//!
//! * **A lane's curve becomes corners.** The engine joins its breakpoints
//!   with straight lines, so a straight segment is its two ends, a held one is
//!   a step, and a bent one is cut into enough straight pieces to follow it
//!   (`points`). A lane with no points, or bypassed, is not sent at all, and
//!   the control it would have driven is left where it is.
//! * **MIDI clips become note events**, gated by each clip's window: a note
//!   extending past the end of a clip that was resized under it stops there,
//!   and is still whole in the document if the clip grows back. Clips stack
//!   like audio clips — where two overlap only the top one is heard — and that
//!   is resolved here too (`heard`).
//! * **A CC lane becomes CC events**, deduplicated on the 7-bit byte actually
//!   sent — a linear ramp over a bar collapses to at most 128 events instead of
//!   one per millisecond.
//! * **A warp becomes either a read rate or a different source.** Varispeed is
//!   a rate the engine already applies; a pitch-preserving stretch is a
//!   *rendered* source played at unity, and until that render exists the clip
//!   plays the varispeed fallback — in the right place, at the wrong pitch,
//!   which is the failure a user can live with for a few hundred milliseconds.
//!
//! # What it needs from the session
//!
//! Three things the document cannot know, behind one trait ([`Resources`]):
//! the samples behind an [`AudioSource`], a rendered warp if one is ready, and a
//! plugin's reported latency. Everything else is in the document.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use applause_engine::looper::LoopPlan;
use applause_engine::{
    AutoPoint, AutoTargetSpec, BuildError, CaptureSpec, ClickSpan, ClipSpec, CountIn, Event,
    PartOf, PrintFrom,
    Layout, MasterPlan, Monitor, NodeId, NodeSpec, ProcId, ProcSpec, Program, ProgramBuilder,
    Ride, RouteSpec, Score, SendSpec, SoloMode, Source, StretchAlgo, TakeId, Tuned, Warp,
};
use applause_model::automation::{AutomationLane, AutomationTarget, Message};
use applause_model::clip::{recount, AudioClip, AudioSource, Care, Clip};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, IdAlloc, LaneId, LoopId, PhraseId, ProcessorId, TrackId};
use applause_model::list::List;
use applause_model::note::{Expr, Expression, Note};
use applause_model::plugin::PluginInstance;
use applause_model::routing::Route;
use applause_model::track::{Shelf, Track, TrackKind};
use applause_model::tuning::{sounds, Tuning};
use applause_model::Document;
use applause_plugin::{lined_up, BuiltinId, mark_events, NoteEvent, EVERY_CHANNEL, Place, PluginRef};
use applause_model::timing::Timing;
use applause_time::{MusicalTime, TempoMap};

use crate::kept::Kept;

/// What the compiler needs that isn't in the document: live audio and live
/// latencies.
///
/// Implemented by the session's parks. The two rendering questions have safe
/// defaults, so a caller that only wants to compile a MIDI arrangement — a test,
/// an inspector — implements one method.
pub trait Resources {
    /// The samples behind `source`, unwarped and un-sliced.
    ///
    /// `None` means the session doesn't have them: a file that has moved, a take
    /// still being written. The clip is then dropped from the program rather
    /// than played as silence, so a clip beneath it shows through — the same
    /// rule mute follows.
    fn source(&self, source: &AudioSource) -> Option<Arc<Source>>;

    /// The same with its moments heard when `timing` has them, once that has been made.
    /// Until then it is played as it was recorded.
    fn retimed(&self, _source: &AudioSource, _timing: &Timing) -> Option<Arc<Source>> {
        None
    }

    /// A finished pitch-preserving render of a clip's region, if one exists, and
    /// where in it the region begins.
    ///
    /// Returning `None` is always safe and is the normal answer while a render
    /// is in flight; see [`Warped`].
    fn warped(&self, _req: &Warped<'_>) -> Option<(Arc<Source>, i64)> {
        None
    }

    /// What a clip was before it was changed, while what it is to be is still being
    /// made: it is played as that until then. `None` is that it does not wait.
    fn meanwhile(&self, _clip: ClipId) -> Option<&AudioClip> {
        None
    }

    /// A loop, worked out — see [`crate::loops`]. `None` leaves it out, as a
    /// clip without its audio is.
    fn looped(&self, _loop: LoopId) -> Option<Arc<LoopPlan>> {
        None
    }

    /// A plugin's reported latency in samples, for delay compensation. Read off
    /// the live instance by the session, because the document holds a key and
    /// not a plugin.
    fn latency(&self, _processor: ProcessorId) -> u32 {
        0
    }

    /// Whether a plugin is to have the notes of its side-chain's source, read
    /// off it likewise.
    fn hears(&self, _processor: ProcessorId) -> bool {
        false
    }

    /// A number that is another as soon as [`source`](Self::source),
    /// [`warped`](Self::warped) or, for clips that are the same,
    /// [`meanwhile`](Self::meanwhile) may answer differently. `None` is that they
    /// always may, so that nothing made of their answers is [`Kept`].
    fn edition(&self) -> Option<u64> {
        None
    }
}

/// A request for a rendered warp: *this* region of *this* source, stretched to
/// *this* length.
///
/// Clip-shaped rather than source-shaped, because a stretch is a property of the
/// clip: two clips on the same take can be warped differently, and rendering the
/// whole source for each would render material neither of them plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warped<'a> {
    pub source: &'a AudioSource,
    /// Where in the source the clip reads from, in samples.
    pub offset: i64,
    /// How many samples the render must produce — the clip's timeline length.
    pub len: u64,
    pub warp: Warp,
    pub algo: StretchAlgo,
    /// How carefully it is read where its pitch is changed too.
    pub care: Care,
    /// When what is in the source is heard: `offset` is a place in that.
    pub timing: &'a Timing,
}

/// When a track's input is heard through its strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Monitoring {
    /// Never: the meter moves and nothing is heard. For a microphone in a room
    /// with loudspeakers, and for somebody who hears themselves some other way.
    #[default]
    Off,
    /// While the track is armed, on top of whatever the track plays.
    Armed,
    /// While the track is armed, as a tape machine does it: the input while
    /// the song stands still and while the track is recording, and the track
    /// itself, alone, while the song rolls and it is not. So a punch is heard
    /// as it will be on the take.
    Tape,
    /// Always, armed or not: an instrument played through the track's effects
    /// with no thought of recording it.
    Always,
}

impl Monitoring {
    pub const ALL: [Monitoring; 4] = [
        Monitoring::Off,
        Monitoring::Armed,
        Monitoring::Tape,
        Monitoring::Always,
    ];

    /// The name it is kept under in a settings file.
    pub fn key(self) -> &'static str {
        match self {
            Monitoring::Off => "off",
            Monitoring::Armed => "armed",
            Monitoring::Tape => "tape",
            Monitoring::Always => "always",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == key)
    }
}

/// A track's input that is not a socket: **what another track, a bus or the
/// master puts out**, recorded onto this one — a print.
///
/// Kept where a choice of sockets is, as channel numbers no device has, so
/// that it is remembered, carried by Save As and dropped with its track by
/// everything that already does that for an input — and a build that does not
/// know of it sees a socket that is not there, which records silence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Printed {
    /// The whole mix, after the master fader.
    Master,
    /// A track or a bus, after its fader.
    Track(TrackId),
}

impl Printed {
    /// Channel numbers from here up are not sockets.
    pub const BASE: u32 = 1 << 30;

    /// As an input choice: see [`RecordPlan::track_inputs`].
    pub fn channels(self) -> Vec<u32> {
        match self {
            Printed::Master | Printed::Track(TrackId::MASTER) => vec![Self::BASE],
            Printed::Track(t) => vec![Self::BASE + 1 + (t.get().min(u64::from(Self::BASE) - 2) as u32)],
        }
    }

    /// What an input choice prints, if that is what it is.
    pub fn of(channels: &[u32]) -> Option<Self> {
        match channels {
            [c] if *c == Self::BASE => Some(Printed::Master),
            [c] if *c > Self::BASE => Some(Printed::Track(TrackId(u64::from(*c - Self::BASE - 1)))),
            _ => None,
        }
    }
}

/// What the session has armed for recording, and the identities it has minted.
///
/// Arming itself is in the document ([`Track::arm`]); *which* device channel
/// feeds an armed track, and which take numbers the passes ahead will use, are
/// facts about this run of this session and belong here.
#[derive(Clone, Debug, Default)]
pub struct RecordPlan {
    /// Device input channels feeding an armed track, in order. One entry records
    /// mono, two record stereo.
    ///
    /// The default for every track. A track that has chosen for itself is in
    /// [`Self::track_inputs`] — see [`Self::inputs_for`].
    pub inputs: Vec<u32>,
    /// Tracks that record from somewhere other than the default.
    ///
    /// **Why here and not on the track**: these are channel numbers on *this*
    /// machine's interface. A document that carried them would arrive on
    /// another machine recording from whichever socket happened to be third,
    /// which is worse than arriving with no opinion at all. Same reason the
    /// device itself is a session's choice and not a project's.
    pub track_inputs: BTreeMap<TrackId, Vec<u32>>,
    /// Take numbers per armed track, one per pass, in order. A track with no
    /// entry is armed for monitoring and metering only.
    ///
    /// A *list* because loop recording needs the next pass to start the instant
    /// the last one ends — see [`CaptureSpec::takes`].
    pub takes: BTreeMap<TrackId, Vec<u64>>,
    /// Punch region. `None` records from wherever the transport is until it
    /// stops. In a session this is what the song says
    /// ([`Document::punch`]), copied here before every compile.
    pub punch: Option<(MusicalTime, MusicalTime)>,
    /// Whether armed tracks monitor their input through the strip: what a
    /// track does that has not chosen for itself ([`Monitoring::Armed`], or
    /// [`Monitoring::Off`]).
    pub monitor: bool,
    /// Tracks that have chosen. Here and not on the track for the reason
    /// [`Self::track_inputs`] is: whether it is safe to hear an input depends
    /// on the room the machine is in.
    pub track_monitor: BTreeMap<TrackId, Monitoring>,
    /// The track the frontend says the user is working on.
    ///
    /// A keyboard plays it when nothing is armed — see [`live_midi_reaches`].
    /// The session does not know what "working on" means and does not want to:
    /// selection is the edit layer's business, and all that crosses the seam is
    /// one id.
    pub midi_target: Option<TrackId>,
    /// The track whose instrument is in hand: its window is what was pressed
    /// last. It has the keyboard although others are armed, for as long as
    /// recording is not switched on. See [`in_hand`].
    pub midi_in_hand: Option<TrackId>,
    /// Whether what is recorded sounds together with what is on its track: see
    /// [`Passes::Layers`](applause_model::Passes::Layers). In a session, what
    /// the preference says.
    pub layers: bool,
}

impl RecordPlan {
    /// Which device channels `track` records from: its own, if it has chosen,
    /// and the default otherwise.
    ///
    /// One rule in one place, because the alternative is the compiler asking
    /// the map and the input meter asking the field and the two disagreeing
    /// about what is being recorded — which is a bug that only shows up in the
    /// take.
    pub fn inputs_for(&self, track: TrackId) -> &[u32] {
        match self.track_inputs.get(&track) {
            Some(own) => own,
            None => &self.inputs,
        }
    }

    /// The device's sockets `track` records from: [`Self::inputs_for`], and
    /// none for a track that [prints](Printed).
    pub fn sockets_for(&self, track: TrackId) -> &[u32] {
        match self.inputs_for(track) {
            printed if Printed::of(printed).is_some() => &[],
            sockets => sockets,
        }
    }

    /// What `track` prints, if it records another's output and not a socket.
    pub fn printed_for(&self, track: TrackId) -> Option<Printed> {
        Printed::of(self.inputs_for(track))
    }

    /// When `track`'s input is heard: as it has chosen, or as the default
    /// says.
    pub fn monitoring_for(&self, track: TrackId) -> Monitoring {
        match (self.track_monitor.get(&track), self.monitor) {
            (Some(own), _) => *own,
            (None, true) => Monitoring::Armed,
            (None, false) => Monitoring::Off,
        }
    }

    /// The widest channel index anything wants, plus one — how wide the input
    /// stream has to be opened for every track to get what it asked for.
    pub fn width(&self) -> usize {
        self.inputs
            .iter()
            .chain(self.track_inputs.values().flatten())
            // A print is no socket, and asks for no room.
            .filter(|c| **c < Printed::BASE)
            .map(|c| *c as usize + 1)
            .max()
            .unwrap_or(0)
    }
}

/// Everything the compiler needs beyond the document itself.
pub struct Compile<'a> {
    pub sample_rate: u32,
    /// Monotonic stamp for the program built. The session bumps it.
    pub generation: u64,
    pub resources: &'a dyn Resources,
    pub record: &'a RecordPlan,
    /// Lanes the session is currently writing a live pass into.
    ///
    /// They are **omitted** from the program, so the value the performer's hand
    /// is setting wins by there being nothing to override it. The graph is
    /// recompiled anyway, so leaving the lane out is free.
    pub writing: &'a BTreeSet<LaneId>,
    /// The control-room section, from the session's preferences. The engine
    /// leaves it out of a bounce.
    pub monitor: Monitor,
    /// Whether the metronome clicks while the transport rolls — also live
    /// only.
    pub metronome: bool,
    /// How loud it is, and the count-in, in decibels.
    pub metronome_db: f32,
}

impl Compile<'_> {
    /// A context with nothing armed and nothing being written — what an offline
    /// render or an inspection wants.
    pub fn new(sample_rate: u32, generation: u64, resources: &dyn Resources) -> Compile<'_> {
        // Statics rather than fields so the common case doesn't allocate and
        // doesn't oblige a caller to keep two empty values alive.
        static NOTHING_ARMED: std::sync::OnceLock<RecordPlan> = std::sync::OnceLock::new();
        static NOTHING_WRITTEN: std::sync::OnceLock<BTreeSet<LaneId>> = std::sync::OnceLock::new();
        Compile {
            sample_rate,
            generation,
            resources,
            record: NOTHING_ARMED.get_or_init(RecordPlan::default),
            writing: NOTHING_WRITTEN.get_or_init(BTreeSet::new),
            monitor: Monitor::default(),
            metronome: false,
            metronome_db: 0.0,
        }
    }
}

/// Compile `document` into a program.
///
/// Fails only on a graph the engine cannot schedule — a cycle, or a reference to
/// something that isn't there. Both are refused by the document's own commands,
/// so a [`BuildError`] here means the two disagree, which is worth an error
/// rather than a silence.
pub fn compile(document: &Document, ctx: &Compile<'_>) -> Result<Arc<Program>, BuildError> {
    compile_again(document, ctx, &mut Kept::default())
}

/// [`compile`], with what is still good of what was worked out the last time.
/// The program is the same one either way.
pub fn compile_again(
    document: &Document,
    ctx: &Compile<'_>,
    kept: &mut Kept,
) -> Result<Arc<Program>, BuildError> {
    kept.begin(document, ctx.sample_rate, ctx.resources.edition());
    let document = &*crate::moved::moved(document, &mut kept.drawn);
    let mut builder = ProgramBuilder::new(ctx.generation);
    builder.master(MasterPlan {
        gain_db: document.master.strip.gain_db,
        pan: document.master.strip.pan,
        mute: document.master.strip.mute,
        pan_law: document.master.pan_law,
        solo_mode: match document.master.solo_mode {
            applause_model::routing::SoloMode::Sip => SoloMode::Sip,
            applause_model::routing::SoloMode::Afl => SoloMode::Afl,
            applause_model::routing::SoloMode::Pfl => SoloMode::Pfl,
        },
    });

    // The master's own controls. Its effects' lanes, and its shelves', are their
    // node's: see `inserts`.
    for lane in document.master.strip.lanes.iter().filter(|l| drives(l, ctx)) {
        let Some(target) = automation_target(&lane.target).filter(desks) else {
            continue;
        };
        let ride = Ride::new(points(lane, &document.tempo, ctx.sample_rate));
        builder.master_ride(target, ride);
    }

    // The loop, ticks to samples, here and nowhere else — the same conversion
    // the punch window gets, and for the same reason: the engine counts
    // samples and the document states music. Doing it on every compile is what
    // makes a tempo edit move the loop with it, without anyone having to
    // remember to re-push anything.
    builder.looping(document.loop_region.map(|(start, end)| {
        (
            document.tempo.ticks_to_samples(start, ctx.sample_rate),
            document.tempo.ticks_to_samples(end, ctx.sample_rate),
        )
    }));
    builder.song(crate::song::song_map(&document.tempo, ctx.sample_rate));
    builder.monitor(ctx.monitor);
    builder.click_level(ctx.metronome_db);
    if ctx.metronome {
        builder.click(click_grid(&document.tempo, ctx.sample_rate));
    }

    let plays = live_midi_reaches(document, ctx.record);
    let inserts = inserts(document, ctx, kept);
    let many = document.tracks.len() + usize::from(inserts.is_some());
    for track in &document.tracks {
        for (slot, plugin) in track.chain() {
            let plays = matches!(slot, applause_model::plugin::PluginSlot::Instrument);
            builder.proc(processor(plugin, ctx).plays(plays));
        }
        let mut node = node(track, document, ctx, plays, kept);
        node.tuned = document.tuning_of(track.id).map(|t| Arc::new(tuned(t, track)));
        if let (Some(inserts), RouteSpec::Master) = (&inserts, node.route) {
            node.route = RouteSpec::Node(inserts.id);
        }
        builder.node(node);
    }
    if let Some(inserts) = inserts {
        for plugin in &document.master.strip.fx {
            builder.proc(processor(plugin, ctx));
        }
        builder.node(inserts);
    }
    kept.end(document, many);

    builder.build()
}

/// A tuning as the engine has it: where each key of a track sounds.
fn tuned(tuning: &Tuning, track: &Track) -> Tuned {
    Tuned::with_switches(|key| sounds(Some(tuning), key).map(|s| s as f32), switches(track))
}

/// The keys of a track's instrument that choose how the others are played, a bit
/// each.
fn switches(track: &Track) -> u128 {
    use applause_dsp::{strings, winds};
    let Some(it) = &track.instrument else {
        return 0;
    };
    let sets = it.params.iter().map(|(id, v)| (*id, *v as f32));
    let bits = |keys: &mut dyn Iterator<Item = u8>| keys.fold(0, |all, k| all | 1 << k.min(127));
    match it.plugin {
        PluginRef::Builtin(BuiltinId::Strings) => {
            let mut v = strings::params::Values::default();
            sets.for_each(|(id, to)| {
                v.set(id, to);
            });
            bits(&mut strings::ways::switches(&v).map(|s| s.0))
        }
        PluginRef::Builtin(BuiltinId::Winds) => {
            let mut v = winds::params::Values::default();
            sets.for_each(|(id, to)| {
                v.set(id, to);
            });
            bits(&mut winds::ways::switches(&v).map(|s| s.0))
        }
        _ => 0,
    }
}

/// Whether what a lane on the master drives is the desk's and not a node's.
fn desks(target: &AutoTargetSpec) -> bool {
    matches!(
        target,
        AutoTargetSpec::Gain | AutoTargetSpec::Pan | AutoTargetSpec::Mute
    )
}

/// The effects on the master channel, and its shelves, as a node everything that goes to the
/// master goes through; `None` while there are none, and the mix then goes
/// where it always did.
///
/// It comes before the master's fader, which stays the desk's own
/// ([`MasterPlan`]), and so do its meters, the loudness and whatever prints the
/// mix. The click, a preview and the monitor section are added after that, and
/// what is soloed to be *listened* to replaces the mix there too, so none of
/// them is ever heard through these.
fn inserts(document: &Document, ctx: &Compile<'_>, kept: &mut Kept) -> Option<NodeSpec> {
    let strip = &document.master.strip;
    let shelved = |l: &AutomationLane| {
        matches!(l.target, AutomationTarget::TrackShelf { .. }) && drives(l, ctx)
    };
    let shelved = !strip.shelves.is_flat() || strip.lanes.iter().any(shelved);
    (!strip.fx.is_empty() || shelved).then(|| {
        node(strip, document, ctx, None, kept)
            .gain_db(0.0)
            .pan(0.0)
            .muted(false)
            .through()
    })
}

/// The metronome's grid: a click on every beat of the meter in force — its
/// denominator, so 6/8 clicks eighths — accented on the bar.
///
/// One span per step of the tempo, each starting on the first beat at or after
/// the step and knowing which beat of its bar that is: a tempo change
/// part-way through a bar does not move the bar, so it must not move the
/// accent. The bars are the bar|beat clock's own; a click that disagreed with
/// the clock would be worse than none.
pub fn click_grid(tempo: &TempoMap, rate: u32) -> Vec<ClickSpan> {
    tempo
        .steps()
        .iter()
        .map(|s| {
            let at = MusicalTime::from_beats(s.start_beat);
            let clock = tempo.bar_beat_at(at);
            let beat_len = MusicalTime::note(u32::from(s.denom));
            let (to_first, beat) = match clock.tick {
                0 => (MusicalTime::ZERO, clock.beat - 1),
                t => (
                    MusicalTime(beat_len.0 - i64::from(t)),
                    clock.beat % u32::from(s.numer),
                ),
            };
            ClickSpan {
                start: tempo.beats_to_samples(s.start_beat, rate),
                // At the step's own tempo, which holds until it ends.
                phase: to_first.beats() * f64::from(rate) * 60.0 / s.bpm,
                period: beat_period(s.bpm, s.denom, rate),
                beat,
                accent_every: u32::from(s.numer),
            }
        })
        .collect()
}

/// The count-in for a pass starting at `at`: `bars` bars of the meter and
/// tempo in force there, so the count is in the time the take will be played
/// in.
pub fn count_in(tempo: &TempoMap, at: MusicalTime, bars: u32, rate: u32) -> CountIn {
    let (numer, denom) = tempo.time_sig_at_tick(at);
    CountIn {
        beats: bars * u32::from(numer),
        period: beat_period(tempo.bpm_at_tick(at), denom, rate),
        accent_every: u32::from(numer),
    }
}

/// Samples per beat of a meter whose beat is a `denom`th note, at `bpm`
/// quarter notes a minute.
fn beat_period(bpm: f64, denom: u8, rate: u32) -> f64 {
    f64::from(rate) * 60.0 / bpm * 4.0 / f64::from(denom)
}

/// Which track a keyboard plays, beyond whatever is armed.
///
/// **Arming still wins.** A track that is armed is armed because someone said
/// so, and a keyboard that wandered off it because they clicked another track
/// to rename it would be worse than one that never wandered at all. So the
/// target only applies when no MIDI track is armed — which is otherwise the
/// state where the keyboard reaches nothing whatsoever, and that is the state a
/// new project is in and the one that reads as "MIDI is broken".
///
/// An instrument in hand goes before both: see [`in_hand`].
///
/// Only a MIDI track. Selecting an audio track leaves the keyboard quiet rather
/// than leaving it on whatever was selected before, because "the last MIDI
/// track you happened to touch" is not a thing anyone can see on screen.
pub fn live_midi_reaches(document: &Document, plan: &RecordPlan) -> Option<TrackId> {
    if let Some(track) = in_hand(document, plan) {
        return Some(track);
    }
    if document
        .tracks
        .iter()
        .any(|t| t.arm && t.kind == TrackKind::Midi)
    {
        return None;
    }
    let target = plan.midi_target?;
    document
        .track(target)
        .filter(|t| t.kind == TrackKind::Midi)
        .map(|t| t.id)
}

/// The MIDI track that has the keyboard to itself because its instrument is in
/// hand, whatever is armed.
///
/// Pressing an instrument's window says which one is meant as plainly as arming
/// does, and later. But what is armed is what is recorded, so once recording is
/// switched on (which is when the plan has takes) the keyboard is theirs.
pub fn in_hand(document: &Document, plan: &RecordPlan) -> Option<TrackId> {
    let track = document.track(plan.midi_in_hand?)?;
    (track.kind == TrackKind::Midi && plan.takes.is_empty()).then_some(track.id)
}

/// One plugin instance as the engine's slot for it.
fn processor(plugin: &PluginInstance, ctx: &Compile<'_>) -> ProcSpec {
    let mut spec = ProcSpec::new(ProcId(plugin.id.get()))
        .bypassed(plugin.bypass)
        .latency(ctx.resources.latency(plugin.id))
        .hears(ctx.resources.hears(plugin.id));
    if let Some(source) = plugin.sidechain {
        spec = spec.sidechain(NodeId(source.get()));
    }
    spec
}

/// One track as a node. `plays` is the track a keyboard reaches, if any.
fn node(
    track: &Track,
    document: &Document,
    ctx: &Compile<'_>,
    plays: Option<TrackId>,
    kept: &mut Kept,
) -> NodeSpec {
    let tempo = &document.tempo;
    let rate = ctx.sample_rate;
    let counted = document.rate(rate);
    let kept = kept.track(track.id);

    // The lanes that are messages to the instrument, which are played with the
    // notes. One that a live pass is writing is left to the hand.
    let mut messages = track.lanes.clone();
    messages.retain(|l| automation_target(&l.target).is_none() && drives(l, ctx));
    let reads = Reads::of(track);
    let score = kept.score(&track.clips, &messages, reads, || {
        Score::new(events((&track.clips, &track.hushed), &messages, reads, tempo, rate))
    });
    let layout = kept.layout(&track.audio_clips, || {
        let clips = track.audio_clips.iter();
        let soft = soft_ends(&track.audio_clips, tempo, counted);
        let clips = clips.zip(soft).filter_map(|(c, soft)| {
            let care = document.resampling_of(c);
            clip(c, (soft, care), tempo, (rate, counted), ctx)
        });
        Layout::new(&clips.collect::<Vec<_>>())
    });

    let mut spec = NodeSpec::new(NodeId(track.id.get()))
        .chain(
            track.chain().map(|(_, p)| ProcId(p.id.get())),
        )
        .parts(track.fx.iter().filter_map(|p| {
            let within = p.within?;
            Some(PartOf {
                proc: ProcId(p.id.get()),
                split: ProcId(within.split.get()),
                part: within.part,
            })
        }))
        .gain_db(track.gain_db)
        .trim(track.input_trim_db, track.polarity)
        .pan(track.pan)
        .width(track.width)
        .shelves(track.shelves.low_db, track.shelves.high_db)
        .shelves_at(track.shelves.low_hz, track.shelves.high_hz)
        .muted(track.mute)
        .soloed(track.solo)
        .solo_isolated(track.solo_isolate)
        .score(score)
        .laid_out(layout)
        .hears(track.hears.and_then(|of| {
            let gives = document.track(of.track)?.instrument.as_ref()?;
            Some((ProcId(gives.id.get()), of.out))
        }))
        .loops(
            track
                .loops
                .iter()
                .filter_map(|l| ctx.resources.looped(l.id))
                .collect(),
        );

    spec.route = match (track.reference, track.route) {
        (true, _) => RouteSpec::Reference,
        _ if track.outputs.is_some() => RouteSpec::Outputs {
            pair: track.outputs.unwrap_or(1),
            phones: track.kind == TrackKind::Bus,
        },
        (_, Route::Master) => RouteSpec::Master,
        (_, Route::Track(dest)) => RouteSpec::Node(NodeId(dest.get())),
    };
    // Nothing of a reference gets into the mix.
    let sends = track.sends.iter().filter(|_| !track.reference);
    spec.sends = sends
        .map(|s| SendSpec {
            dest: NodeId(s.dest.get()),
            level_db: s.level_db,
            pre: s.pre,
        })
        .collect();
    if let Some(master) = track.vca {
        spec = spec.vca(NodeId(master.get()));
    }
    kept.only(&track.lanes);
    for (i, lane) in track.lanes.iter().enumerate() {
        if !drives(lane, ctx) {
            continue;
        }
        // A CC lane is not a parameter — it compiles into the event stream
        // above, alongside the notes.
        let Some(target) = automation_target(&lane.target) else {
            continue;
        };
        // The master's fader is not its node's.
        if track.id.is_master() && desks(&target) {
            continue;
        }
        // A send's lane with no send to drive: the send was taken away, and
        // the lane waits for it.
        if let AutoTargetSpec::Send { dest } = target {
            if !spec.sends.iter().any(|s| s.dest == dest) {
                continue;
            }
        }
        // Nor one for an effect that is not on this track. Nothing writes that,
        // but a copied track was saved with it until 2026-12-27, and the engine
        // would refuse the whole song for it.
        if let AutomationTarget::PluginParam { processor, .. }
        | AutomationTarget::PluginBypass { processor } = lane.target
        {
            let mut there = track.instrument.iter().chain(&track.fx);
            if !there.any(|p| p.id == processor) {
                continue;
            }
        }
        // A mute lane is the mute while it drives, as a gain lane is the
        // fader: the button's own state waits underneath it.
        if target == AutoTargetSpec::Mute {
            spec = spec.muted(false);
        }
        let ride = kept.ride(&track.lanes, i, || Ride::new(points(lane, tempo, rate)));
        spec = spec.ride(target, ride);
    }
    let elsewhere = plays.is_some_and(|t| t != track.id) && track.kind == TrackKind::Midi;
    if track.arm && !elsewhere {
        spec = spec.capture(capture(track, tempo, rate, ctx.record));
    } else if track.kind == TrackKind::Audio
        && ctx.record.monitoring_for(track.id) == Monitoring::Always
    {
        // Heard and metered, recording nothing: the engine's own words for a
        // capture with no takes.
        spec = spec.capture(CaptureSpec::armed(ctx.record.sockets_for(track.id).to_vec()));
    } else if plays == Some(track.id) {
        // Armed to *play*, which is a real thing and not a lesser arming: a
        // capture spec with no takes is what the engine already calls
        // "monitored and metered, recording nothing", and live MIDI is routed
        // by `capture.is_some()`. So this costs no new rule anywhere below.
        spec = spec.capture(CaptureSpec::armed([]).midi(true).monitoring(false));
    }
    spec
}

/// Whether a lane has the say over its control. One with nothing on it, or
/// switched off, leaves it to the hand; so does one a live pass is writing.
fn drives(lane: &AutomationLane, ctx: &Compile<'_>) -> bool {
    lane.drives() && !ctx.writing.contains(&lane.id)
}

/// What a track's instrument is told besides which notes there are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Reads {
    /// What is written on them, and how long they are.
    marks: bool,
    /// Which of them are one phrase. One that is not told is played the notes of
    /// a phrase a little over each other, which is legato to a synth that has it.
    slurs: bool,
}

impl Reads {
    pub(crate) fn of(track: &Track) -> Self {
        let plugin = track.instrument.as_ref().map(|i| &i.plugin);
        Self {
            marks: matches!(plugin, Some(PluginRef::Builtin(id)) if id.reads_marks()),
            slurs: matches!(plugin, Some(PluginRef::Builtin(_) | PluginRef::SoundFont { .. })),
        }
    }
}

/// What the engine calls the lane's target, or `None` for the MIDI lanes —
/// which are *events* fed to an instrument rather than parameters of a node.
fn automation_target(target: &AutomationTarget) -> Option<AutoTargetSpec> {
    match *target {
        AutomationTarget::TrackGain => Some(AutoTargetSpec::Gain),
        AutomationTarget::TrackPan => Some(AutoTargetSpec::Pan),
        AutomationTarget::TrackWidth => Some(AutoTargetSpec::Width),
        AutomationTarget::TrackShelf { shelf } => Some(match shelf {
            Shelf::Low => AutoTargetSpec::LowShelf,
            Shelf::High => AutoTargetSpec::HighShelf,
        }),
        AutomationTarget::ShelfFrequency { shelf } => Some(match shelf {
            Shelf::Low => AutoTargetSpec::LowShelfHz,
            Shelf::High => AutoTargetSpec::HighShelfHz,
        }),
        AutomationTarget::TrackMute => Some(AutoTargetSpec::Mute),
        AutomationTarget::SendLevel { dest } => Some(AutoTargetSpec::Send {
            dest: NodeId(dest.get()),
        }),
        AutomationTarget::PluginParam { processor, param } => Some(AutoTargetSpec::Param {
            proc: ProcId(processor.get()),
            param,
        }),
        AutomationTarget::PluginBypass { processor } => Some(AutoTargetSpec::Bypass {
            proc: ProcId(processor.get()),
        }),
        AutomationTarget::MidiCc { .. }
        | AutomationTarget::PitchBend
        | AutomationTarget::Aftertouch
        | AutomationTarget::OnChannel { .. }
        // What it moves has been drawn into the lanes by now.
        | AutomationTarget::Mover { .. } => None,
    }
}

/// What a track records: the plan's inputs, the take numbers minted for it, and
/// the punch window in samples.
///
/// The track's *kind* decides what a pass captures. A MIDI track records what
/// was played and is given no input channels at all — the plan's inputs are
/// device audio, which a keyboard is not, and handing them over would arm a
/// MIDI track to monitor and meter a microphone it is not connected to.
fn capture(track: &Track, tempo: &TempoMap, rate: u32, plan: &RecordPlan) -> CaptureSpec {
    let midi = track.kind == TrackKind::Midi;
    let takes = plan
        .takes
        .get(&track.id)
        .map(|ts| ts.iter().map(|&t| TakeId(t)).collect())
        .unwrap_or_default();
    let inputs = if midi {
        Vec::new()
    } else {
        plan.sockets_for(track.id).to_vec()
    };
    // Its own output is not something a track can print: it would be recording
    // what it plays.
    let printed = (plan.printed_for(track.id))
        .filter(|p| !midi && *p != Printed::Track(track.id));
    let hear = plan.monitoring_for(track.id);
    let mut spec = CaptureSpec::recording(inputs, takes)
        .monitoring(hear != Monitoring::Off)
        .tape(hear == Monitoring::Tape)
        .over(plan.layers)
        .midi(midi);
    if let Some(printed) = printed {
        spec = spec.print(match printed {
            Printed::Master => PrintFrom::Master,
            Printed::Track(from) => PrintFrom::Node(NodeId(from.get())),
        });
    }
    if let Some((from, until)) = plan.punch {
        spec = spec.punch(
            tempo.ticks_to_samples(from, rate),
            tempo.ticks_to_samples(until, rate),
        );
    }
    spec
}

// ---------------------------------------------------------------------------
// Events: notes and CC
// ---------------------------------------------------------------------------

/// Every event a track feeds its instrument, sorted by position — the notes
/// in its MIDI clips and the values of those of its lanes that are messages,
/// merged, for an instrument that `reads` what it does.
///
/// A note of a phrase lasts until the next one of it begins, whether it was
/// written shorter or longer.
pub(crate) fn events(
    (clips, hushed): (&List<Clip>, &BTreeSet<u8>),
    messages: &List<AutomationLane>,
    reads: Reads,
    tempo: &TempoMap,
    rate: u32,
) -> Vec<Event> {
    let notes = heard(clips, hushed);
    let phrased = notes.iter().any(|n| n.expression.phrase.is_some());
    let places = places(&notes);
    let sample = |t: MusicalTime| tempo.ticks_to_samples(t, rate);
    let begins: HashSet<(u64, u8, u8)> = match phrased && !reads.slurs {
        true => notes.iter().map(|n| (sample(n.start), n.expression.channel, n.pitch)).collect(),
        false => HashSet::new(),
    };
    // Which notes end just after what begins on their last sample, not before.
    let mut over = HashSet::new();
    let mut out = Vec::with_capacity(notes.len() * 2);
    for (note, place) in notes.iter().zip(&places) {
        if place.passed_over {
            continue;
        }
        let at = sample(note.start);
        let then = place.then.map(|k| &notes[k]);
        let off = sample(then.map_or(note.end, |n| n.start));
        let key = (off, note.expression.channel, note.pitch);
        if then.is_some() && !reads.slurs && !begins.contains(&key) {
            over.insert(key);
        }
        if let Some(before) = place.after.filter(|_| reads.slurs) {
            let (pitch, from) = (note.pitch, notes[before].pitch);
            out.push(Event { at, ev: NoteEvent::Slur { frame: 0, pitch, from } });
        }
        expression(note, at, off, tempo, rate, &mut out);
        if reads.marks || !note.expression.mark.is_empty() {
            let mark = mark_events(note.pitch, &note.expression.mark);
            out.extend(mark.map(|ev| Event { at, ev }));
            out.push(Event {
                at,
                ev: NoteEvent::Length {
                    frame: 0,
                    pitch: note.pitch,
                    samples: (off.max(at + 1) - at).min(u64::from(u32::MAX)) as u32,
                },
            });
        }
        out.push(Event {
            at,
            ev: NoteEvent::On {
                frame: 0,
                pitch: note.pitch,
                velocity: note.velocity,
                channel: note.expression.channel,
            },
        });
        if note.expression.release > 0.0 {
            out.push(Event {
                at: off.max(at + 1),
                ev: NoteEvent::Lift {
                    frame: 0,
                    pitch: note.pitch,
                    velocity: note.expression.release,
                    channel: note.expression.channel,
                },
            });
        }
        out.push(Event {
            // A zero-length note would otherwise emit its off before its on
            // after rounding, and the executor would never see the note at all.
            at: off.max(at + 1),
            ev: NoteEvent::Off {
                frame: 0,
                pitch: note.pitch,
                channel: note.expression.channel,
            },
        });
    }
    for lane in messages {
        // Each MIDI lane is the same walk with a different message at the end
        // of it — see `midi_of`, which is where "a repeat is not worth sending"
        // is stated once for all of them.
        let Some((message, channel)) = lane.target.midi() else {
            continue;
        };
        let channel = channel.unwrap_or(EVERY_CHANNEL);
        midi_of(lane, tempo, rate, &mut out, |v| said(message, channel, v));
    }
    // The builder rejects an unsorted list rather than sorting one, because the
    // executor walks a cursor and a wrong order would silently drop notes.
    //
    // Within one sample, slurs go first, which say of an off that it is none;
    // then offs, so a note ending where the next one of
    // the same pitch begins cannot cut it off; then controllers, so a note
    // starts under the value it was written against, and what is written on
    // the notes, which is read as they begin; then ons; then a note's
    // own expression, which needs the voice its note-on makes. The sort is
    // stable, so anything else keeps the order it was pushed in.
    out.sort_by_key(|e| {
        let rank = match e.ev {
            NoteEvent::Slur { .. } => 0,
            NoteEvent::Off { pitch, channel, .. } | NoteEvent::Lift { pitch, channel, .. }
                if over.contains(&(e.at, channel, pitch)) => 4,
            NoteEvent::Off { .. } | NoteEvent::Lift { .. } => 1,
            NoteEvent::On { .. } => 3,
            NoteEvent::Expression { .. } => 5,
            _ => 2,
        };
        // Which bank a sound is from is said before the sound is asked for.
        (e.at, rank, matches!(e.ev, NoteEvent::ProgramChange { .. }))
    });
    out
}

/// How often a note's own curve is sampled, in frames: about 5 ms at 48 kHz,
/// which the instruments smooth over. A straight stretch costs one event per
/// step, a flat one costs nothing after its first.
pub(crate) const EXPRESSION_STEP: u64 = 256;

/// A note's own bend and modulation, as events from its note-on to just
/// before its note-off.
///
/// The curve is read relative to where the **note** starts, not where it
/// starts being heard: a note whose head is hidden under another clip comes
/// in mid-bend, as audio would.
fn expression(note: &Heard, at: u64, off: u64, tempo: &TempoMap, rate: u32, out: &mut Vec<Event>) {
    for which in Expr::ALL {
        if !note.expression.says(which) {
            continue;
        }
        let kind = which.told();
        let still = note.expression.get(which).is_empty();
        let mut last = None;
        let mut frame = at;
        loop {
            let tick = tempo.samples_to_ticks(frame, rate).max(note.start) - note.from;
            let value = note.expression.told(which, tick);
            if last != Some(value) {
                last = Some(value);
                out.push(Event {
                    at: frame,
                    ev: NoteEvent::Expression {
                        frame: 0,
                        pitch: note.pitch,
                        which: kind,
                        value,
                    },
                });
            }
            frame += EXPRESSION_STEP;
            if still || frame >= off {
                break;
            }
        }
    }
}

/// One stretch of a note as it is heard, in ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard<'a> {
    pub pitch: u8,
    pub velocity: f32,
    pub start: MusicalTime,
    /// Equal to `start` for a zero-length note, which is still heard.
    pub end: MusicalTime,
    /// Where the note itself starts — earlier than `start` when another clip
    /// hides its head — which is what its expression is measured from.
    pub from: MusicalTime,
    pub expression: &'a Expression,
    /// Which stretch of which clip it is in: a phrase is one line within that,
    /// and its copy in the next clip another.
    pub window: u32,
}

/// Numbers for the phrases of notes that are put into another clip: one for each
/// phrase in each place it came from, so that what was two lines stays two.
#[derive(Default)]
pub struct Phrases<K>(HashMap<(K, PhraseId), PhraseId>);

impl<K: Eq + Hash> Phrases<K> {
    /// `phrase` of `place`, as it is called where it goes.
    pub fn own(&mut self, place: K, phrase: Option<PhraseId>, ids: &mut IdAlloc) -> Option<PhraseId> {
        phrase.map(|p| *self.0.entry((place, p)).or_insert_with(|| ids.phrase()))
    }
}

/// A track's MIDI clips, resolved into what is actually heard.
///
/// Clips **stack** the way audio clips do: later in the list is on top, and
/// where two overlap only the top one is heard. A clip is a window on its
/// notes, so a note sounds only where its clip is visible — cut at the clip's
/// own end, and at the edge of any clip laid over it. A note that runs under a
/// covering clip and out the other side sounds again from that edge, which is
/// the nearest MIDI comes to audio showing through.
///
/// Muted and zero-length clips are dropped first, so a clip beneath a muted one
/// shows through: mute means "as though it were not there", as it does for
/// audio. A clip with no notes still covers what is beneath it — it is a silent
/// clip, not an absent one.
///
/// The document is untouched, so moving or shortening the top clip brings back
/// whatever it was hiding.
pub fn heard<'a>(clips: &'a List<Clip>, hushed: &BTreeSet<u8>) -> Vec<Heard<'a>> {
    let live: Vec<&Clip> = clips
        .iter()
        .filter(|c| !c.muted && c.len > MusicalTime::ZERO)
        .collect();
    let mut out = Vec::with_capacity(live.iter().map(|c| c.notes.len()).sum());
    let mut window = 0;
    for (i, clip) in live.iter().enumerate() {
        let above = live[i + 1..].iter().map(|c| (c.start, c.start + c.len));
        for (from, to) in uncovered((clip.start, clip.start + clip.len), above) {
            window += 1;
            // A muted note is written and not played, and so are those of a muted key.
            let played = |n: &&Note| !n.expression.muted && !hushed.contains(&n.pitch);
            for note in clip.notes.iter().filter(played) {
                let ns = clip.start + note.start;
                let ne = ns + note.len;
                let (start, end) = (ns.max(from), ne.min(to));
                // A zero-length note is an instant: heard if it falls inside.
                let instant = note.len == MusicalTime::ZERO && from <= ns && ns < to;
                if start < end || instant {
                    out.push(Heard {
                        pitch: note.pitch,
                        velocity: note.velocity,
                        start,
                        end: end.max(start),
                        from: ns,
                        expression: &note.expression,
                        window,
                    });
                }
            }
        }
    }
    out
}

/// How the notes that are heard follow one another in their phrases, note for
/// note. A stretch of a clip between two that cover it is a phrase of its own.
pub(crate) fn places(notes: &[Heard]) -> Vec<Place> {
    match notes.iter().any(|n| n.expression.phrase.is_some()) {
        true => lined_up(notes, |n| Some(((n.window, n.expression.phrase?), n.start, n.pitch))),
        false => vec![Place::default(); notes.len()],
    }
}

/// What is left of `span` once each of `holes` is cut out of it, in order.
pub(crate) fn uncovered(
    span: (MusicalTime, MusicalTime),
    holes: impl Iterator<Item = (MusicalTime, MusicalTime)>,
) -> Vec<(MusicalTime, MusicalTime)> {
    let mut left = vec![span];
    for (hole_start, hole_end) in holes {
        let mut next = Vec::with_capacity(left.len() + 1);
        for (s, e) in left {
            if hole_end <= s || hole_start >= e {
                next.push((s, e));
                continue;
            }
            if s < hole_start {
                next.push((s, hole_start));
            }
            if hole_end < e {
                next.push((hole_end, e));
            }
        }
        left = next;
    }
    left
}

/// One CC lane, as events — deduplicated on the byte actually sent.
///
/// The dedup is what makes this affordable: a moving stretch is read every
/// millisecond, but 7-bit CC has 128 distinct values, so a smooth sweep over a
/// bar collapses from ~2000 steps to at most 128 events.
fn midi_of(
    lane: &AutomationLane,
    tempo: &TempoMap,
    rate: u32,
    out: &mut Vec<Event>,
    message: impl Fn(f64) -> NoteEvent,
) {
    let mut last: Option<NoteEvent> = None;
    for point in steps(lane, tempo, rate) {
        let ev = message(point.value);
        // A repeat is not worth sending: a lane sampled at the grid emits the
        // same value many times over a flat stretch, and a wheel that stopped
        // moving should stop talking.
        if last == Some(ev) {
            continue;
        }
        last = Some(ev);
        out.push(Event { at: point.at, ev });
    }
}

/// A lane's message at `value`.
pub(crate) fn said(message: Message, channel: u8, value: f64) -> NoteEvent {
    let frame = 0;
    match message {
        Message::Cc { controller } => {
            let value = cc_byte(value);
            NoteEvent::Cc { frame, controller, value, channel }
        }
        Message::PitchBend => {
            let value = value.round().clamp(-8192.0, 8191.0) as i16;
            NoteEvent::PitchBend { frame, value, channel }
        }
        Message::Aftertouch => {
            NoteEvent::ChannelPressure { frame, value: cc_byte(value), channel }
        }
        Message::Program => {
            NoteEvent::ProgramChange { frame, program: cc_byte(value), channel }
        }
    }
}

/// An automation value as the byte a CC message carries.
fn cc_byte(value: f64) -> u8 {
    value.round().clamp(0.0, 127.0) as u8
}

// ---------------------------------------------------------------------------
// Audio clips
// ---------------------------------------------------------------------------

/// How long a [soft](AudioClip::soft) clip is faded where it was cut: one part
/// in so many of a second.
const SOFT: u32 = 250;

/// Whether each of `clips` is to be faded where it begins and where it ends,
/// because it or what it lies against there is [soft](AudioClip::soft): not
/// where the next goes on with the same sound, which is no cut at all.
fn soft_ends(clips: &List<AudioClip>, tempo: &TempoMap, counted: u32) -> Vec<(bool, bool)> {
    let mut ends: Vec<_> = clips.iter().map(|c| (c.soft, c.soft)).collect();
    if !ends.iter().any(|e| e.0) {
        return ends;
    }
    let samples = |t| tempo.ticks_to_samples(t, counted);
    let near = |a: MusicalTime, b: MusicalTime| (a.0 - b.0).abs() <= MusicalTime::BEAT.0 / 32;
    let heard = |c: &AudioClip| !c.muted && c.len > MusicalTime::ZERO;
    let mut order: Vec<_> = (0..clips.len()).filter(|i| heard(&clips[*i])).collect();
    order.sort_by_key(|i| clips[*i].start);
    for pair in order.windows(2) {
        let (a, b) = (&clips[pair[0]], &clips[pair[1]]);
        if near(a.start + a.len, b.start) {
            let soft = (a.soft || b.soft) && !goes_on(a, b, samples);
            (ends[pair[0]].1, ends[pair[1]].0) = (soft, soft);
        }
    }
    ends
}

/// Whether `b`, which begins where `a` ends, goes on with the sound `a` was
/// playing, as the two sides of a cut do.
fn goes_on(a: &AudioClip, b: &AudioClip, samples: impl Fn(MusicalTime) -> u64) -> bool {
    a.gain_db == b.gain_db && a.levels == b.levels && reads_on(a, b, samples)
}

/// Whether `b`, which begins where `a` ends, reads on in the recording from where `a`
/// stops, at the same speed: the two sides of a cut, however loud each is played.
pub fn reads_on(
    a: &AudioClip,
    b: &AudioClip,
    samples: impl Fn(MusicalTime) -> u64,
) -> bool {
    let read = |c: &AudioClip| {
        let played = samples(c.start + c.len).saturating_sub(samples(c.start));
        c.offset_samples + (played as f64 * c.read_rate()).round() as i64
    };
    let like = |c: &AudioClip| (c.reversed, c.algo, c.stretch, c.pitch_semitones);
    let next = match a.reversed {
        true => a.offset_samples - read(b),
        false => b.offset_samples - read(a),
    };
    a.source == b.source && a.timing == b.timing && like(a) == like(b) && next.abs() <= 2
}

/// One audio clip, or `None` if the session has no audio for it.
///
/// A clip whose source is missing is **dropped**, not silenced: the engine
/// stacks clips and the topmost covering a sample wins, so silencing one would
/// hide whatever is under it. Dropping lets the take below show through, which
/// is also what mute does.
///
/// `counted` is the rate its offset is in samples of, and `rate` what it is
/// played at. `soft` is whether it is faded where it begins and where it ends,
/// if it is not already: see [`soft_ends`]. `care` is what it is read with, if it
/// has to be.
///
/// One that waits for its sound is what it was before ([`Resources::meanwhile`]).
fn clip(
    c: &AudioClip,
    (soft, care): ((bool, bool), Care),
    tempo: &TempoMap,
    rates: (u32, u32),
    ctx: &Compile<'_>,
) -> Option<ClipSpec> {
    if c.muted {
        return None;
    }
    if let Some(was) = ctx.resources.meanwhile(c.id) {
        match placed(was, (soft, care), tempo, rates, ctx) {
            Some((spec, true)) => return Some(spec),
            Some(_) => {}
            None => return None,
        }
    }
    placed(c, (soft, care), tempo, rates, ctx).map(|(spec, _)| spec)
}

/// A clip where it is in the song, and whether it is as it is to be heard: one that
/// keeps its pitch is played as a tape is until its sound is there.
fn placed(
    c: &AudioClip,
    (soft, care): ((bool, bool), Care),
    tempo: &TempoMap,
    (rate, counted): (u32, u32),
    ctx: &Compile<'_>,
) -> Option<(ClipSpec, bool)> {
    if c.muted || c.len <= MusicalTime::ZERO {
        return None;
    }
    let start = tempo.ticks_to_samples(c.start, rate);
    let end = tempo.ticks_to_samples(c.start + c.len, rate);
    let len = end.saturating_sub(start);
    if len == 0 {
        return None;
    }
    let mut source = ctx.resources.source(&c.source)?;
    let mut there = true;
    if !c.timing.is_plain() {
        let made = ctx.resources.retimed(&c.source, &c.timing);
        there = made.is_some();
        source = made.unwrap_or(source);
    }
    let offset = recount(c.offset_samples, counted, rate);
    let least = |soft: bool| if soft { u64::from(rate / SOFT).min(len / 2) } else { 0 };
    let fades = (
        fade(c.start, c.fade_in, tempo, rate).max(least(soft.0)),
        fade(c.start, c.fade_out, tempo, rate).max(least(soft.1)),
    );

    let warp = Warp {
        stretch: c.stretch,
        pitch_semitones: c.pitch_semitones,
    }
    .sanitized();
    let mut spec = ClipSpec::new(source, start, len)
        .offset(offset)
        .gain_db(c.gain_db)
        .reversed(c.reversed)
        .care(care)
        .fades(fades.0, fades.1);

    if !warp.is_identity() {
        // Varispeed first, so the clip is in the right place whatever happens
        // next — then, if the pitch-preserving render exists, swap to it.
        spec = spec.varispeed(warp);
        if c.algo != StretchAlgo::Resample {
            let req = Warped {
                source: &c.source,
                offset,
                len,
                warp,
                algo: c.algo,
                care,
                timing: &c.timing,
            };
            let made = ctx.resources.warped(&req);
            there = made.is_some();
            if let Some((rendered, from)) = made {
                // The render already covers the clip's region at its timeline
                // length, so it plays at unity.
                spec = ClipSpec::new(rendered, start, len)
                    .offset(from)
                    .gain_db(c.gain_db)
                    .reversed(c.reversed)
                    .fades(fades.0, fades.1);
            }
        }
    }
    if !c.levels.is_empty() {
        // Where its moments are in the clip as it is heard.
        let (long, speed) = (len as i64, c.read_rate());
        spec = spec.line(c.levels.points().iter().map(|p| {
            let under = c.timing.heard(p.at) * f64::from(rate) - offset as f64;
            let at = (under / speed).round() as i64;
            (if c.reversed { long - at } else { at }, p.db)
        }));
    }
    Some((spec, there))
}

/// A fade length in samples, measured from the clip's start so a tempo change
/// inside the fade is integrated rather than approximated.
fn fade(start: MusicalTime, len: MusicalTime, tempo: &TempoMap, rate: u32) -> u64 {
    if len <= MusicalTime::ZERO {
        return 0;
    }
    tempo
        .ticks_to_samples(start + len, rate)
        .saturating_sub(tempo.ticks_to_samples(start, rate))
}

// ---------------------------------------------------------------------------
// Automation
// ---------------------------------------------------------------------------

/// How often a moving controller is read for its MIDI lane: about a
/// millisecond.
///
/// Scaled by the sample rate rather than fixed in samples, so the control rate
/// is the same resolution at 96 kHz as at 48.
fn stride(rate: u32) -> u64 {
    (rate as u64 / 1000).max(1)
}

/// How many straight pieces a bent segment `samples` long is cut into: one
/// every couple of milliseconds, and never so few that the bend shows its
/// corners nor so many that a long slow curve costs what a recorded pass does.
fn pieces(samples: u64, rate: u32) -> u64 {
    (samples / (stride(rate) * 2).max(1)).clamp(8, 96)
}

/// How many pieces a straight segment is cut into that a gradual change of tempo
/// bends. That is a slight bend: where the tempo doubles on the way, this many
/// leave it a five hundredth of its height from where it should be.
const RAMP_PIECES: i64 = 8;

/// A lane as the engine's corners: sorted `(sample, value)` breakpoints, read
/// along the straight line from each to the next.
///
/// * A straight segment is its two ends — and a corner at every tempo change
///   inside it, since it is straight in *musical* time and a tempo change
///   bends that in samples. A gradual one bends it all the way, for which it
///   is cut into [`RAMP_PIECES`].
/// * A held segment is a step: its value again at the next point's sample,
///   then the next point's own.
/// * A bent one is [`pieces`] straight ones, cut evenly in musical time.
///
/// Called only for a lane that [drives](AutomationLane::drives), so there is
/// always at least one point.
fn points(lane: &AutomationLane, tempo: &TempoMap, rate: u32) -> Vec<AutoPoint> {
    let authored = lane.curve.points();
    let mut out: Vec<AutoPoint> = Vec::with_capacity(authored.len() * 2);
    let mut inner: Vec<MusicalTime> = Vec::new();

    for (i, bp) in authored.iter().enumerate() {
        let at = tempo.ticks_to_samples(bp.at, rate);
        push(&mut out, at, bp.value);
        let Some(next) = authored.get(i + 1) else {
            break;
        };
        let until = tempo.ticks_to_samples(next.at, rate);
        if bp.interp == Interp::Hold || bp.value == next.value {
            push(&mut out, until, bp.value);
            continue;
        }
        inner.clear();
        let span = bp.at..next.at;
        let changes = tempo.segments_in(&span);
        inner.extend(changes.iter().map(|s| MusicalTime::from_beats(s.start_beat)));
        let ramp = tempo.changes_in(&span).len() > changes.len();
        let n = match bp.interp != Interp::Linear || bp.tension != 0.0 {
            true => pieces(until.saturating_sub(at), rate) as i64,
            false if ramp => RAMP_PIECES,
            false => 1,
        };
        if n > 1 {
            let span = (next.at - bp.at).0;
            inner.extend((1..n).map(|k| MusicalTime(bp.at.0 + span * k / n)));
            inner.sort_unstable();
            inner.dedup();
        }
        for t in inner.iter().filter(|t| bp.at < **t && **t < next.at) {
            let u = (*t - bp.at).0 as f64 / (next.at - bp.at).0 as f64;
            push(&mut out, tempo.ticks_to_samples(*t, rate), bp.toward(next, u));
        }
    }
    out
}

/// Append a corner, unless it says exactly what the last one said.
fn push(out: &mut Vec<AutoPoint>, at: u64, value: f64) {
    if out.last().is_some_and(|l| l.at == at && l.value == value) {
        return;
    }
    out.push(AutoPoint { at, value });
}

/// A lane as steps a millisecond apart wherever it is moving, for a MIDI
/// controller: a message is a value that holds until the next one.
fn steps(lane: &AutomationLane, tempo: &TempoMap, rate: u32) -> Vec<AutoPoint> {
    let authored = lane.curve.points();
    let stride = stride(rate);
    let mut out: Vec<AutoPoint> = Vec::new();
    let step = |out: &mut Vec<AutoPoint>, at: u64, value: f64| match out.last_mut() {
        Some(last) if last.value == value => {}
        Some(last) if last.at == at => last.value = value,
        _ => out.push(AutoPoint { at, value }),
    };
    for (i, bp) in authored.iter().enumerate() {
        let at = tempo.ticks_to_samples(bp.at, rate);
        step(&mut out, at, bp.value);
        let Some(next) = authored.get(i + 1) else {
            break;
        };
        if bp.interp == Interp::Hold || bp.value == next.value || lane.target.is_stepped() {
            continue;
        }
        // Read in *musical* time, so a tempo change inside the segment bends
        // the ramp with it.
        let until = tempo.ticks_to_samples(next.at, rate);
        let mut s = at.saturating_add(stride);
        while s < until {
            let value = lane.curve.value_at(tempo.samples_to_ticks(s, rate));
            step(&mut out, s, value);
            s = s.saturating_add(stride);
        }
    }
    out
}
