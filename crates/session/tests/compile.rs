//! **The model→engine crossing**, tested without an audio device.
//!
//! The compiler is a pure function, which is the reason it can be tested like
//! this and the reason it is worth testing this hard: everything it gets wrong
//! is *silent*. A note placed a hundred samples late still plays. A lane that
//! reverts at the wrong instant still automates something. So most of what
//! follows asserts exact sample positions rather than "roughly right".
//!
//! At 120 bpm and 48 kHz — the numbers used throughout — one beat is 24 000
//! samples, which makes every expected position arithmetic a reader can check.

use applause_session_shared as _;

use std::collections::BTreeSet;
use std::sync::Arc;

use applause_engine::{
    AutoTarget, Cells, Config, Engine, EngineHandle, NoteEvent, Plugin, PluginKind, ProcId,
    Program, ProgramUpdate, Route, Source, StretchAlgo, TakeId,
};
use applause_model::automation::{AutomationClip, AutomationLane, AutomationTarget};
use applause_model::clip::{AudioClip, AudioSource, Clip};
use applause_model::curve::{Breakpoint, BreakpointCurve, Interp};
use applause_model::ids::{ClipId, LaneId, NoteId, ProcessorId, TrackId};
use applause_model::note::Note;
use applause_model::plugin::{PluginInstance, PluginRef};
use applause_model::routing::{Route as ModelRoute, Send, SoloMode};
use applause_model::track::{Track, TrackKind};
use applause_model::Document;
use applause_plugin::BuiltinId;
use applause_session::{compile, Compile, RecordPlan, Resources, Warped};
use applause_time::{MusicalTime, TempoMap};

const RATE: u32 = 48_000;
/// One beat at 120 bpm, 48 kHz.
const BEAT: u64 = 24_000;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// A stand-in for the session's parks.
#[derive(Default)]
struct Park {
    sources: Vec<(AudioSource, Arc<Source>)>,
    /// Finished warp renders, keyed by the request's source and output length —
    /// enough to tell "the render arrived" from "it hasn't".
    renders: Vec<(AudioSource, u64, Arc<Source>)>,
    latency: Vec<(ProcessorId, u32)>,
}

impl Resources for Park {
    fn source(&self, source: &AudioSource) -> Option<Arc<Source>> {
        self.sources
            .iter()
            .find(|(s, _)| s == source)
            .map(|(_, a)| Arc::clone(a))
    }

    fn warped(&self, req: &Warped<'_>) -> Option<(Arc<Source>, i64)> {
        self.renders
            .iter()
            .find(|(s, len, _)| s == req.source && *len == req.len)
            .map(|(_, _, a)| (Arc::clone(a), 0))
    }

    fn latency(&self, processor: ProcessorId) -> u32 {
        self.latency
            .iter()
            .find(|(p, _)| *p == processor)
            .map(|(_, l)| *l)
            .unwrap_or(0)
    }
}

/// Compile with nothing armed and nothing being written.
fn build(document: &Document, park: &Park) -> Arc<Program> {
    let document = old(document.clone());
    compile(&document, &Compile::new(RATE, 1, park)).expect("the document compiles")
}

fn track(id: u64, kind: TrackKind) -> Track {
    Track::new(TrackId(id), kind, format!("t{id}"))
}

/// A MIDI clip holding one note that fills it.
fn clip_with_note(id: u64, start: MusicalTime, len: MusicalTime, pitch: u8) -> Clip {
    let mut c = Clip::new(ClipId(id), start, len);
    c.notes.push(Note {
        expression: Default::default(),
        id: NoteId(id * 100),
        pitch,
        start: MusicalTime::ZERO,
        len,
        velocity: 0.8,
    });
    c
}

/// A lane as format version 1 held it: clips over a resting default. [`build`]
/// adopts it as opening such a file does, so these tests are of what an old
/// project plays.
fn lane(
    id: u64,
    target: AutomationTarget,
    default: f64,
    clips: Vec<AutomationClip>,
) -> AutomationLane {
    let mut lane = AutomationLane::new(LaneId(id), target, default);
    lane.clips = clips;
    lane
}

/// A lane as it is held now: one curve, in track time.
fn curved(id: u64, target: AutomationTarget, points: &[(MusicalTime, f64, Interp, f64)]) -> AutomationLane {
    let mut lane = AutomationLane::new(LaneId(id), target, 0.0);
    for &(at, value, interp, tension) in points {
        lane.curve.put(Breakpoint::new(at, value, interp).bent(tension));
    }
    lane
}

/// A document as opening its file leaves it.
fn old(mut document: Document) -> Document {
    document.adopt_old_lanes();
    document
}

fn auto_clip(
    id: u64,
    start: MusicalTime,
    len: MusicalTime,
    curve: BreakpointCurve,
) -> AutomationClip {
    AutomationClip {
        id: ClipId(id),
        start,
        len,
        curve,
    }
}

/// The value the engine would read from `node`'s lane driving `target` at
/// `sample` — the same lookup the executor does, so a test asserts against what
/// is actually heard rather than against the list's shape.
fn automated(program: &Program, node: usize, target: AutoTarget, sample: u64) -> Option<f64> {
    let lane = program.nodes()[node]
        .automation
        .iter()
        .find(|l| l.target == target)?;
    applause_engine::value_at(&lane.points, sample)
}

// ---------------------------------------------------------------------------
// Musical time becomes samples
// ---------------------------------------------------------------------------

/// The headline conversion, on a constant tempo: beat 2 is 48 000 samples in,
/// and a one-beat note is 24 000 long.
#[test]
fn a_note_lands_on_the_sample_its_beat_names() {
    let mut t = track(1, TrackKind::Midi);
    t.clips.push(clip_with_note(
        10,
        MusicalTime::BEAT * 2,
        MusicalTime::BEAT,
        60,
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let events = &program.nodes()[0].events;
    assert_eq!(events.len(), 2, "one note is an on and an off: {events:?}");
    assert_eq!(events[0].at, 2 * BEAT);
    assert_eq!(events[1].at, 3 * BEAT);
    assert!(matches!(events[0].ev, NoteEvent::On { pitch: 60, .. }));
    assert!(matches!(events[1].ev, NoteEvent::Off { pitch: 60, .. }));
}

/// A tempo change *inside* a clip has to be integrated, not approximated.
///
/// Two beats at 120 then two at 60: the first two take 48 000 samples, the next
/// two take twice that. A conversion that multiplied a beat-duration by one
/// samples-per-beat would put the last note 48 000 samples early — and it would
/// still play, which is why this is asserted exactly.
#[test]
fn a_tempo_change_inside_a_clip_moves_everything_after_it() {
    let mut tempo = TempoMap::constant(120.0);
    tempo.set_tempo_at(MusicalTime::BEAT * 2, 60.0);

    let mut t = track(1, TrackKind::Midi);
    let mut c = Clip::new(ClipId(10), MusicalTime::ZERO, MusicalTime::BEAT * 4);
    for beat in 0..4 {
        c.notes.push(Note {
            expression: Default::default(),
            id: NoteId(beat as u64),
            pitch: 60 + beat as u8,
            start: MusicalTime::BEAT * beat,
            len: MusicalTime::BEAT,
            velocity: 0.8,
        });
    }
    t.clips.push(c);
    let doc = Document {
        tempo,
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let at = |on: bool| -> Vec<u64> {
        program.nodes()[0]
            .events
            .iter()
            .filter(|e| matches!(e.ev, NoteEvent::On { .. }) == on)
            .map(|e| e.at)
            .collect()
    };
    // 120 bpm: 24 000/beat. 60 bpm: 48 000/beat.
    assert_eq!(at(true), vec![0, 24_000, 48_000, 96_000], "note starts");
    // And the *lengths*: the note spanning the change is 48 000 samples long,
    // not the 24 000 that converting a one-beat duration on its own would give.
    // This is the half-second error a duration conversion makes, and it is
    // invisible — the note still plays, just for the wrong length.
    assert_eq!(
        at(false),
        vec![24_000, 48_000, 96_000, 144_000],
        "note ends"
    );
}

// ---------------------------------------------------------------------------
// The clip is a window
// ---------------------------------------------------------------------------

/// A clip resized under its notes gates them at its end — and leaves the
/// document alone, so lengthening the clip brings the note back whole.
#[test]
fn a_clip_cuts_a_note_that_runs_past_its_end() {
    let mut t = track(1, TrackKind::Midi);
    let mut c = Clip::new(ClipId(10), MusicalTime::ZERO, MusicalTime::BEAT * 4);
    c.notes.push(Note {
        expression: Default::default(),
        id: NoteId(1),
        pitch: 60,
        start: MusicalTime::BEAT * 3,
        len: MusicalTime::BEAT * 4, // runs three beats past the clip
        velocity: 0.8,
    });
    // A note the shortened clip no longer reaches at all.
    c.notes.push(Note {
        expression: Default::default(),
        id: NoteId(2),
        pitch: 62,
        start: MusicalTime::BEAT * 6,
        len: MusicalTime::BEAT,
        velocity: 0.8,
    });
    t.clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let events = &program.nodes()[0].events;
    assert_eq!(
        events.len(),
        2,
        "only the note the clip still reaches: {events:?}"
    );
    assert_eq!(events[0].at, 3 * BEAT);
    assert_eq!(events[1].at, 4 * BEAT, "the note stops where the clip does");

    // The document still holds both notes at full length.
    let notes = &doc.tracks[0].clips[0].notes;
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].len, MusicalTime::BEAT * 4);
}

/// A muted clip keeps its extent and produces nothing. One choke point, so it
/// cannot be true live and false in a bounce.
#[test]
fn a_muted_clip_contributes_no_notes() {
    let mut t = track(1, TrackKind::Midi);
    let mut c = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT, 60);
    c.muted = true;
    t.clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    assert!(build(&doc, &Park::default()).nodes()[0].events.is_empty());
}

/// A zero-length note must still be *heard*: its off cannot land on or before
/// its on, or the executor consumes both in one block and the instrument never
/// sees a voice start.
#[test]
fn a_zero_length_note_still_sounds() {
    let mut t = track(1, TrackKind::Midi);
    let mut c = Clip::new(ClipId(10), MusicalTime::ZERO, MusicalTime::BEAT);
    c.notes.push(Note {
        expression: Default::default(),
        id: NoteId(1),
        pitch: 60,
        start: MusicalTime::ZERO,
        len: MusicalTime::ZERO,
        velocity: 0.8,
    });
    t.clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let events = build(&doc, &Park::default()).nodes()[0].events.clone();
    assert_eq!(events[0].at, 0);
    assert!(
        events[1].at > events[0].at,
        "the off must follow the on: {events:?}"
    );
}

// ---------------------------------------------------------------------------
// Stacked MIDI clips
// ---------------------------------------------------------------------------

/// Every event as `(sample, pitch, on)`, for comparing a whole stream at once.
fn edges(program: &Program) -> Vec<(u64, u8, bool)> {
    program.nodes()[0]
        .events
        .iter()
        .map(|e| match e.ev {
            NoteEvent::On { pitch, .. } => (e.at, pitch, true),
            NoteEvent::Off { pitch, .. } => (e.at, pitch, false),
            ref other => panic!("not a note: {other:?}"),
        })
        .collect()
}

fn midi_doc(clips: Vec<Clip>) -> Document {
    let mut t = track(1, TrackKind::Midi);
    t.clips = clips.into();
    Document {
        tracks: vec![t].into(),
        ..Document::default()
    }
}

/// Where two MIDI clips overlap, only the top one — the later in the list — is
/// heard, exactly as for audio clips. The one beneath stops at the edge.
#[test]
fn where_midi_clips_overlap_only_the_top_one_is_heard() {
    let bottom = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    let top = clip_with_note(11, MusicalTime::BEAT * 2, MusicalTime::BEAT * 2, 64);
    let program = build(&midi_doc(vec![bottom, top]), &Park::default());

    assert_eq!(
        edges(&program),
        [
            (0, 60, true),
            (2 * BEAT, 60, false),
            (2 * BEAT, 64, true),
            (4 * BEAT, 64, false),
        ]
    );
}

/// A muted note is written and not played; the others in its clip are.
#[test]
fn a_muted_note_is_not_played() {
    let mut clip = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    let mut quiet = clip.notes[0].clone();
    quiet.id = NoteId(7);
    quiet.pitch = 64;
    quiet.expression.muted = true;
    clip.notes.push(quiet);
    let program = build(&midi_doc(vec![clip]), &Park::default());
    assert_eq!(edges(&program), [(0, 60, true), (4 * BEAT, 60, false)]);
}

/// And so with all the notes of a key that is muted on the track.
#[test]
fn the_notes_of_a_muted_key_are_not_played() {
    let clips = [(10, 0, 60), (11, 1, 64)].map(|(id, at, key)| {
        clip_with_note(id, MusicalTime::BEAT * at, MusicalTime::BEAT, key)
    });
    let mut doc = midi_doc(clips.into());
    doc.tracks[0].hushed = [60].into();
    let program = build(&doc, &Park::default());
    assert_eq!(edges(&program), [(BEAT, 64, true), (2 * BEAT, 64, false)]);
}

/// A note that runs under a covering clip and out the other side sounds again
/// from that edge — and a covering clip with no notes in it is still a cover:
/// it is a silent clip, not an absent one.
#[test]
fn a_note_under_a_short_clip_sounds_again_after_it() {
    let bottom = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    let silent = Clip::new(ClipId(11), MusicalTime::BEAT, MusicalTime::BEAT);
    let program = build(&midi_doc(vec![bottom, silent]), &Park::default());

    assert_eq!(
        edges(&program),
        [
            (0, 60, true),
            (BEAT, 60, false),
            (2 * BEAT, 60, true),
            (4 * BEAT, 60, false),
        ]
    );
}

/// Muting the top clip lets the one beneath through whole: mute means "as
/// though it were not there", for MIDI as for audio.
#[test]
fn a_muted_top_clip_lets_the_one_beneath_through() {
    let bottom = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    let mut top = clip_with_note(11, MusicalTime::BEAT, MusicalTime::BEAT, 64);
    top.muted = true;
    let program = build(&midi_doc(vec![bottom, top]), &Park::default());

    assert_eq!(edges(&program), [(0, 60, true), (4 * BEAT, 60, false)]);
}

/// The order of clips is the stack: the same two clips listed the other way
/// round put the long one on top, and it hides the short one entirely.
#[test]
fn the_list_order_is_the_stacking_order() {
    let long = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    let short = clip_with_note(11, MusicalTime::BEAT, MusicalTime::BEAT, 64);
    let program = build(&midi_doc(vec![short, long]), &Park::default());

    assert_eq!(edges(&program), [(0, 60, true), (4 * BEAT, 60, false)]);
}

/// Two notes of one pitch, end to end, stored in the "wrong" order: at the
/// shared sample the first one's off must come before the second one's on,
/// or an instrument that releases by pitch would cut the new note dead.
#[test]
fn a_note_ending_where_the_next_begins_does_not_cut_it_off() {
    let mut c = Clip::new(ClipId(10), MusicalTime::ZERO, MusicalTime::BEAT * 2);
    for (id, start) in [(2, MusicalTime::BEAT), (1, MusicalTime::ZERO)] {
        c.notes.push(Note {
            expression: Default::default(),
            id: NoteId(id),
            pitch: 60,
            start,
            len: MusicalTime::BEAT,
            velocity: 0.8,
        });
    }
    let program = build(&midi_doc(vec![c]), &Park::default());

    assert_eq!(
        edges(&program),
        [
            (0, 60, true),
            (BEAT, 60, false),
            (BEAT, 60, true),
            (2 * BEAT, 60, false),
        ]
    );
}

// ---------------------------------------------------------------------------
// The strip
// ---------------------------------------------------------------------------

/// Every mixer field on a track reaches the node the engine runs.
#[test]
fn the_channel_strip_arrives_whole() {
    let mut t = track(1, TrackKind::Audio);
    t.gain_db = -6.0;
    t.pan = 0.25;
    t.input_trim_db = 3.0;
    t.polarity = true;
    t.solo_isolate = true;
    let mut master_bus = track(2, TrackKind::Bus);
    master_bus.gain_db = -3.0;
    t.route = ModelRoute::Track(TrackId(2));
    t.sends.push(Send {
        dest: TrackId(2),
        level_db: -12.0,
        pre: true,
    });
    t.vca = Some(TrackId(2));

    let doc = Document {
        master: applause_model::routing::Master {
            pan_law: applause_dsp::PanLaw::ZeroDb,
            solo_mode: SoloMode::Pfl,
            ..applause_model::routing::Master::at(-1.0, -0.5, false)
        },
        tracks: vec![t, master_bus].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let node = &program.nodes()[0];
    assert_eq!(node.gain_db, -6.0);
    assert_eq!(node.pan, 0.25);
    // Trim folds dB and polarity into one signed multiplier.
    assert!(
        (node.trim + applause_dsp::db_to_lin(3.0)).abs() < 1e-6,
        "trim: {}",
        node.trim
    );
    assert_eq!(node.vca_db, -3.0, "the VCA master's fader folds in");
    assert_eq!(node.route, Route::Node(1));
    assert_eq!(node.sends.len(), 1);
    assert!(node.sends[0].pre);

    assert_eq!(program.master().gain_db, -1.0);
    assert_eq!(program.master().pan, -0.5);
    assert_eq!(program.master().solo_mode, applause_engine::SoloMode::Pfl);
}

/// The plugin chain: instrument first, then the inserts in order, with bypass,
/// side-chain and the latency the session read off the live instance.
#[test]
fn the_plugin_chain_keeps_its_order_and_its_wiring() {
    let mut t = track(1, TrackKind::Midi);
    t.instrument = Some(PluginInstance::new(
        ProcessorId(100),
        PluginRef::Builtin(BuiltinId::PolySynth),
    ));
    let mut comp = PluginInstance::new(ProcessorId(101), PluginRef::Builtin(BuiltinId::Compressor));
    comp.sidechain = Some(TrackId(2));
    let mut verb = PluginInstance::new(ProcessorId(102), PluginRef::Builtin(BuiltinId::Reverb));
    verb.bypass = true;
    t.fx = vec![comp, verb];

    let doc = Document {
        tracks: vec![t, track(2, TrackKind::Audio)].into(),
        ..Document::default()
    };
    let park = Park {
        latency: vec![(ProcessorId(101), 64)],
        ..Park::default()
    };

    let program = build(&doc, &park);
    let node = &program.nodes()[0];
    let chain: Vec<u64> = node
        .chain
        .iter()
        .map(|&i| program.procs()[i as usize].id.0)
        .collect();
    assert_eq!(
        chain,
        vec![100, 101, 102],
        "instrument first, then inserts in order"
    );

    let comp = program
        .procs()
        .iter()
        .find(|p| p.id == ProcId(101))
        .unwrap();
    assert_eq!(comp.latency, 64);
    assert_eq!(
        comp.sidechain,
        Some(1),
        "keyed off track 2, which is node index 1"
    );
    let verb = program
        .procs()
        .iter()
        .find(|p| p.id == ProcId(102))
        .unwrap();
    assert!(verb.bypass);
}

// ---------------------------------------------------------------------------
// Audio clips
// ---------------------------------------------------------------------------

fn ramp(frames: usize) -> Arc<Source> {
    Source::mono((0..frames).map(|i| i as f32 / frames as f32).collect())
}

/// Position, length, offset, gain, reverse and fades all cross into the plan.
#[test]
fn an_audio_clip_crosses_with_its_whole_shape() {
    let source = AudioSource::Take(7);
    let mut c = AudioClip::new(
        ClipId(10),
        source.clone(),
        MusicalTime::BEAT,
        MusicalTime::BEAT * 2,
        500,
    );
    c.gain_db = -6.0;
    c.fade_in = MusicalTime::BEAT / 2;
    c.fade_out = MusicalTime::BEAT;
    c.reversed = true;

    let mut t = track(1, TrackKind::Audio);
    t.audio_clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let park = Park {
        sources: vec![(source, ramp(96_000))],
        ..Park::default()
    };

    let program = build(&doc, &park);
    let node = &program.nodes()[0];
    assert_eq!(node.clips.len(), 1);
    let plan = &node.clips[0];
    assert_eq!(plan.len, 2 * BEAT);
    assert_eq!(plan.offset, 500);
    assert!((plan.gain - applause_dsp::db_to_lin(-6.0)).abs() < 1e-6);
    assert_eq!(plan.fade_in, BEAT / 2);
    assert_eq!(plan.fade_out, BEAT);
    assert!(plan.reversed);
    assert!(plan.varispeed.is_none(), "no warp means the source is read 1:1");

    assert_eq!(node.spans.len(), 1);
    assert_eq!(node.spans[0].at, BEAT, "the clip starts on beat 2");
    assert_eq!(node.spans[0].len, 2 * BEAT);
}

/// A clip whose audio the session doesn't have is **dropped**, not silenced —
/// so a take underneath it is heard. Silencing would hide it, and the whole
/// point of stacked clips is that the one on top can be taken away.
#[test]
fn a_clip_with_no_audio_lets_the_one_beneath_show_through() {
    let present = AudioSource::Take(1);
    let missing = AudioSource::File("/gone/vox.wav".into());

    let mut t = track(1, TrackKind::Audio);
    t.audio_clips.push(AudioClip::new(
        ClipId(10),
        present.clone(),
        MusicalTime::ZERO,
        MusicalTime::BEAT * 4,
        0,
    ));
    // Stacked on top, covering the middle two beats.
    t.audio_clips.push(AudioClip::new(
        ClipId(11),
        missing,
        MusicalTime::BEAT,
        MusicalTime::BEAT * 2,
        0,
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let park = Park {
        sources: vec![(present, ramp(200_000))],
        ..Park::default()
    };

    let program = build(&doc, &park);
    let node = &program.nodes()[0];
    assert_eq!(node.clips.len(), 1, "the clip with no audio is gone");
    assert_eq!(
        node.spans.len(),
        1,
        "so the one beneath covers the whole span"
    );
    assert_eq!(node.spans[0].len, 4 * BEAT);
}

/// A tape-style warp is a **read rate**: time and pitch collapse into one
/// number the engine already applies.
#[test]
fn a_resampling_warp_becomes_a_read_rate() {
    let source = AudioSource::Take(1);
    let mut c = AudioClip::new(
        ClipId(10),
        source.clone(),
        MusicalTime::ZERO,
        MusicalTime::BEAT,
        0,
    );
    c.stretch = 2.0; // twice as long => read at half speed
    c.algo = StretchAlgo::Resample;

    let mut t = track(1, TrackKind::Audio);
    t.audio_clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let park = Park {
        sources: vec![(source, ramp(96_000))],
        ..Park::default()
    };

    let program = build(&doc, &park);
    let plan = &program.nodes()[0].clips[0];
    assert!((plan.rate - 0.5).abs() < 1e-9, "rate {}", plan.rate);
    assert!(plan.varispeed.is_some());
}

/// A pitch-preserving warp plays the varispeed fallback until its render
/// exists, then plays the render at unity. Both are the right *length*; only
/// the pitch differs, which is why the fallback is acceptable.
#[test]
fn a_pitch_preserving_warp_waits_for_its_render() {
    let source = AudioSource::Take(1);
    let mut c = AudioClip::new(
        ClipId(10),
        source.clone(),
        MusicalTime::ZERO,
        MusicalTime::BEAT,
        500,
    );
    c.stretch = 2.0;
    c.algo = StretchAlgo::Wsola;

    let mut t = track(1, TrackKind::Audio);
    t.audio_clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    // In flight: varispeed, reading from the clip's offset into the raw source.
    let park = Park {
        sources: vec![(source.clone(), ramp(96_000))],
        ..Park::default()
    };
    let program = build(&doc, &park);
    let plan = &program.nodes()[0].clips[0];
    assert!((plan.rate - 0.5).abs() < 1e-9);
    assert_eq!(plan.offset, 500);

    // Landed: the rendered buffer *is* the clip's region at its timeline
    // length, so it plays from its own start at unity.
    let rendered = ramp(BEAT as usize);
    let park = Park {
        sources: vec![(source.clone(), ramp(96_000))],
        renders: vec![(source, BEAT, Arc::clone(&rendered))],
        ..Park::default()
    };
    let program = build(&doc, &park);
    let plan = &program.nodes()[0].clips[0];
    assert!(
        plan.varispeed.is_none(),
        "the render is already stretched: {}",
        plan.rate
    );
    assert_eq!(plan.offset, 0, "and already starts where the clip reads");
    assert!(Arc::ptr_eq(&plan.source, &rendered));
}

// ---------------------------------------------------------------------------
// Automation
// ---------------------------------------------------------------------------

/// A lane with no points drives nothing: its control is left to the hand.
#[test]
fn a_lane_with_no_points_drives_nothing() {
    let mut t = track(1, TrackKind::Audio);
    t.gain_db = -9.0;
    t.lanes
        .push(curved(1, AutomationTarget::TrackGain, &[]));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let park = Park::default();
    let program = compile(&doc, &Compile::new(RATE, 1, &park)).unwrap();
    assert!(program.nodes()[0].automation.is_empty());
    assert_eq!(program.nodes()[0].gain_db, -9.0);
}

/// Nor does one that is bypassed, whatever is on it.
#[test]
fn a_bypassed_lane_drives_nothing() {
    let mut t = track(1, TrackKind::Midi);
    let mut gain = curved(
        1,
        AutomationTarget::TrackGain,
        &[(MusicalTime::ZERO, -20.0, Interp::Hold, 0.0)],
    );
    gain.bypass = true;
    let mut wheel = curved(
        2,
        AutomationTarget::MidiCc { controller: 1 },
        &[(MusicalTime::ZERO, 90.0, Interp::Hold, 0.0)],
    );
    wheel.bypass = true;
    t.lanes.extend([gain, wheel]);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let program = build(&doc, &Park::default());
    assert!(program.nodes()[0].automation.is_empty());
    assert!(program.nodes()[0].events.is_empty());
}

/// A straight segment is its two ends and nothing between: the engine runs
/// along the line itself.
#[test]
fn a_straight_segment_is_its_two_ends() {
    let mut t = track(1, TrackKind::Audio);
    t.lanes.push(curved(
        1,
        AutomationTarget::TrackGain,
        &[
            (MusicalTime::BEAT, -40.0, Interp::Linear, 0.0),
            (MusicalTime::BEAT * 3, 0.0, Interp::Hold, 0.0),
            (MusicalTime::BEAT * 4, -6.0, Interp::Linear, 0.0),
        ],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let program = build(&doc, &Park::default());
    let points = &program.nodes()[0].automation[0].points;
    let corners: Vec<(u64, f64)> = points.iter().map(|p| (p.at, p.value)).collect();
    assert_eq!(
        corners,
        vec![
            (BEAT, -40.0),
            (3 * BEAT, 0.0),
            // The held point: flat to the next, then a step on its sample.
            (4 * BEAT, 0.0),
            (4 * BEAT, -6.0),
        ]
    );
    let at = |s: u64| automated(&program, 0, AutoTarget::Gain, s).unwrap();
    assert_eq!(at(0), -40.0, "the first point governs what comes before it");
    assert_eq!(at(2 * BEAT), -20.0, "half way along the line");
    assert_eq!(at(4 * BEAT - 1), 0.0);
    assert_eq!(at(9 * BEAT), -6.0, "and the last, what comes after");
}

/// A bent segment is cut into enough straight pieces to follow its curve.
#[test]
fn a_bent_segment_is_followed_closely() {
    for (interp, tension) in [
        (Interp::Linear, 0.6),
        (Interp::Linear, -1.0),
        (Interp::Smooth, 0.0),
        (Interp::Smooth, 0.8),
    ] {
        let mut t = track(1, TrackKind::Audio);
        let lane = curved(
            1,
            AutomationTarget::TrackPan,
            &[
                (MusicalTime::ZERO, -1.0, interp, tension),
                (MusicalTime::BEAT * 4, 1.0, Interp::Linear, 0.0),
            ],
        );
        let curve = lane.curve.clone();
        t.lanes.push(lane);
        let doc = Document {
            tracks: vec![t].into(),
            ..Document::default()
        };
        let program = build(&doc, &Park::default());
        let points = &program.nodes()[0].automation[0].points;
        assert!(
            (8..=100).contains(&points.len()),
            "{interp:?} {tension}: {} corners",
            points.len()
        );
        let mut worst: f64 = 0.0;
        for k in 0..=400u64 {
            let ticks = MusicalTime(MusicalTime::BEAT.0 * 4 * k as i64 / 400);
            let sample = 4 * BEAT * k / 400;
            let heard = automated(&program, 0, AutoTarget::Pan, sample).unwrap();
            worst = worst.max((heard - curve.value_at(ticks)).abs());
        }
        // Of a travel of 2: under half a percent, wherever on the bend.
        assert!(worst < 0.01, "{interp:?} {tension}: off by {worst}");
    }
}

/// A line is straight in musical time, so a tempo change under it is a corner
/// in samples.
#[test]
fn a_tempo_change_under_a_ramp_is_a_corner() {
    let mut t = track(1, TrackKind::Audio);
    t.lanes.push(curved(
        1,
        AutomationTarget::TrackPan,
        &[
            (MusicalTime::ZERO, 0.0, Interp::Linear, 0.0),
            (MusicalTime::BEAT * 4, 1.0, Interp::Linear, 0.0),
        ],
    ));
    let mut doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    doc.tempo.set_tempo(2.0, 60.0);
    let program = build(&doc, &Park::default());
    let points = &program.nodes()[0].automation[0].points;
    let corners: Vec<(u64, f64)> = points.iter().map(|p| (p.at, p.value)).collect();
    // Two beats at 120, then two at 60: half the ramp in a third of the time.
    assert_eq!(
        corners,
        vec![(0, 0.0), (2 * BEAT, 0.5), (2 * BEAT + 2 * 2 * BEAT, 1.0)]
    );
}

/// A gradual change of tempo bends the line all the way, and a few corners
/// follow it.
#[test]
fn a_line_through_a_gradual_change_of_tempo_keeps_to_the_music() {
    let mut t = track(1, TrackKind::Audio);
    let ends = [
        (MusicalTime::ZERO, 0.0, Interp::Linear, 0.0),
        (MusicalTime::BEAT * 32, 1.0, Interp::Linear, 0.0),
    ];
    let lane = curved(1, AutomationTarget::TrackPan, &ends);
    let curve = lane.curve.clone();
    t.lanes.push(lane);
    let mut doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    doc.tempo.set_tempo(32.0, 240.0);
    assert!(doc.tempo.set_ramp_at(MusicalTime::ZERO, true));
    let program = build(&doc, &Park::default());
    assert!(program.nodes()[0].automation[0].points.len() < 12);
    for k in 0..=400 {
        let at = MusicalTime(MusicalTime::BEAT.0 * 32 * k / 400);
        let sample = doc.tempo.ticks_to_samples(at, 48_000);
        let heard = automated(&program, 0, AutoTarget::Pan, sample).unwrap();
        let off = (heard - curve.value_at(at)).abs();
        assert!(off < 0.002, "off by {off} at {k}");
    }
}

/// A mute lane and a send lane reach the engine as what they are, and a send
/// lane with no send to drive is left out rather than failing the build.
#[test]
fn mute_and_send_lanes_are_carried_across() {
    let mut bus = track(2, TrackKind::Bus);
    bus.name = "Verb".into();
    let mut t = track(1, TrackKind::Audio);
    t.sends.push(Send {
        dest: TrackId(2),
        level_db: -12.0,
        pre: false,
    });
    // Muted by the button, and by a lane that lets it through: the lane is
    // the mute while it has points.
    t.mute = true;
    let flat = [(MusicalTime::ZERO, 0.0, Interp::Hold, 0.0)];
    t.lanes.push(curved(1, AutomationTarget::TrackMute, &flat));
    t.lanes.push(curved(
        2,
        AutomationTarget::SendLevel { dest: TrackId(2) },
        &flat,
    ));
    t.lanes.push(curved(
        3,
        AutomationTarget::SendLevel { dest: TrackId(77) },
        &flat,
    ));
    let doc = Document {
        tracks: vec![t, bus].into(),
        ..Document::default()
    };
    let program = build(&doc, &Park::default());
    let node = program.node_index(applause_engine::NodeId(1)).unwrap();
    let targets: Vec<AutoTarget> = program.nodes()[node]
        .automation
        .iter()
        .map(|l| l.target)
        .collect();
    assert_eq!(targets, vec![AutoTarget::Mute, AutoTarget::Send(0)]);
    assert!(program.nodes()[node].audible, "the lane says it is not muted");
}

// --- what an old project plays ------------------------------------------------

/// An old lane with no clips was not nothing: it held its default everywhere,
/// and still does.
#[test]
fn an_old_empty_lane_still_holds_its_default() {
    let mut t = track(1, TrackKind::Audio);
    t.lanes
        .push(lane(1, AutomationTarget::TrackGain, -6.0, vec![]));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    assert_eq!(automated(&program, 0, AutoTarget::Gain, 0), Some(-6.0));
    assert_eq!(
        automated(&program, 0, AutoTarget::Gain, 10_000_000),
        Some(-6.0)
    );
}

/// An old automation clip was a **local override**: before it, and after it,
/// the lane read its resting value, and still does.
#[test]
fn a_lane_rests_at_its_default_outside_its_clips() {
    let mut curve = BreakpointCurve::new(0.0);
    curve.set(MusicalTime::ZERO, -12.0, Interp::Hold);
    let mut t = track(1, TrackKind::Audio);
    t.lanes.push(lane(
        1,
        AutomationTarget::TrackGain,
        0.0,
        vec![auto_clip(
            10,
            MusicalTime::BEAT * 2,
            MusicalTime::BEAT * 2,
            curve,
        )],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let at = |s: u64| automated(&program, 0, AutoTarget::Gain, s);
    assert_eq!(at(0), Some(0.0), "before the clip: resting");
    assert_eq!(at(BEAT), Some(0.0), "still before it");
    assert_eq!(at(2 * BEAT), Some(-12.0), "inside it: the clip's value");
    assert_eq!(at(3 * BEAT), Some(-12.0));
    assert_eq!(at(4 * BEAT), Some(0.0), "after it: resting again");
}

/// A breakpoint sitting exactly *on* an old clip's end keeps its value right up
/// to the boundary — the ramp leading in still arrives — and the lane reverts
/// to its default a tick past that sample (two points cannot share a
/// position), not before it.
#[test]
fn a_breakpoint_on_the_clip_end_reverts_at_the_boundary_not_before() {
    let mut curve = BreakpointCurve::new(0.0);
    curve.set(MusicalTime::ZERO, 0.0, Interp::Linear);
    curve.set(MusicalTime::BEAT * 2, 100.0, Interp::Hold);
    let mut t = track(1, TrackKind::Audio);
    t.lanes.push(lane(
        1,
        AutomationTarget::TrackPan,
        -1.0,
        vec![auto_clip(
            10,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 2,
            curve,
        )],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let at = |s: u64| automated(&program, 0, AutoTarget::Pan, s).unwrap();
    let just_before = at(2 * BEAT - 48);
    assert!(
        just_before > 90.0,
        "the ramp reaches its target: {just_before}"
    );
    // A tick is twelve and a half samples at this tempo and rate.
    assert_eq!(
        at(2 * BEAT + 13),
        -1.0,
        "and the lane rests from a tick past the boundary on"
    );
}

/// …but not when the next clip starts exactly where the last one ended.
/// Adjacent clips are how a long pass is drawn, and reverting between them
/// would punch a hole at every join.
#[test]
fn adjacent_automation_clips_do_not_revert_at_their_join() {
    let end_point = |value: f64| {
        let mut c = BreakpointCurve::new(0.0);
        c.set(MusicalTime::ZERO, value, Interp::Hold);
        c.set(MusicalTime::BEAT * 2, value, Interp::Hold);
        c
    };
    let mut t = track(1, TrackKind::Audio);
    t.lanes.push(lane(
        1,
        AutomationTarget::TrackPan,
        -1.0,
        vec![
            auto_clip(10, MusicalTime::ZERO, MusicalTime::BEAT * 2, end_point(0.5)),
            auto_clip(
                11,
                MusicalTime::BEAT * 2,
                MusicalTime::BEAT * 2,
                end_point(0.9),
            ),
        ],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let at = |s: u64| automated(&program, 0, AutoTarget::Pan, s).unwrap();
    assert_eq!(at(BEAT), 0.5);
    assert_eq!(at(2 * BEAT), 0.9, "the second clip governs its own start");
    assert_eq!(at(3 * BEAT), 0.9);
    assert_eq!(
        at(4 * BEAT + 13),
        -1.0,
        "and the pair reverts once, a tick past the far end"
    );
}

/// A lane driving a plugin parameter names the *processor*, and the compiler
/// resolves it to the index the executor pokes.
#[test]
fn a_parameter_lane_resolves_to_its_processor() {
    let mut t = track(1, TrackKind::Midi);
    t.instrument = Some(PluginInstance::new(
        ProcessorId(100),
        PluginRef::Builtin(BuiltinId::PolySynth),
    ));
    t.lanes.push(lane(
        1,
        AutomationTarget::PluginParam {
            processor: ProcessorId(100),
            param: 3,
        },
        0.75,
        vec![],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let target = program.nodes()[0].automation[0].target;
    assert_eq!(target, AutoTarget::Param { proc: 0, param: 3 });
    assert_eq!(automated(&program, 0, target, 0), Some(0.75));
}

/// A lane the session is live-writing is **omitted**, so the value the
/// performer's hand is setting has nothing to fight with.
#[test]
fn a_lane_being_written_is_left_out_of_the_program() {
    let mut curve = BreakpointCurve::new(0.0);
    curve.set(MusicalTime::ZERO, -20.0, Interp::Hold);
    let mut t = track(1, TrackKind::Audio);
    t.gain_db = -6.0;
    t.lanes.push(lane(
        7,
        AutomationTarget::TrackGain,
        0.0,
        vec![auto_clip(
            10,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 4,
            curve,
        )],
    ));
    let doc = old(Document {
        tracks: vec![t].into(),
        ..Document::default()
    });
    let park = Park::default();

    // Playing back: the lane drives the fader.
    let program = build(&doc, &park);
    assert_eq!(automated(&program, 0, AutoTarget::Gain, 0), Some(-20.0));

    // Writing: no lane, so the node's own gain stands.
    let writing = BTreeSet::from([LaneId(7)]);
    let ctx = Compile {
        writing: &writing,
        ..Compile::new(RATE, 2, &park)
    };
    let program = compile(&doc, &ctx).unwrap();
    assert!(program.nodes()[0].automation.is_empty());
    assert_eq!(program.nodes()[0].gain_db, -6.0);
}

// ---------------------------------------------------------------------------
// CC lanes are events, not parameters
// ---------------------------------------------------------------------------

/// A CC lane compiles into the instrument's event stream, merged with the notes
/// and sorted — the engine has no CC parameter to drive.
#[test]
fn a_cc_lane_becomes_events_merged_with_the_notes() {
    let mut curve = BreakpointCurve::new(0.0);
    curve.set(MusicalTime::ZERO, 64.0, Interp::Hold);
    let mut t = track(1, TrackKind::Midi);
    t.clips
        .push(clip_with_note(10, MusicalTime::BEAT, MusicalTime::BEAT, 60));
    t.lanes.push(lane(
        1,
        AutomationTarget::MidiCc { controller: 74 },
        0.0,
        vec![auto_clip(
            20,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 4,
            curve,
        )],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let node = &program.nodes()[0];
    assert!(
        node.automation.is_empty(),
        "a CC lane is not a parameter lane"
    );

    let ccs: Vec<_> = node
        .events
        .iter()
        .filter(|e| matches!(e.ev, NoteEvent::Cc { .. }))
        .collect();
    assert!(!ccs.is_empty(), "the lane produced CC: {:?}", node.events);
    assert!(matches!(
        ccs[0].ev,
        NoteEvent::Cc {
            controller: 74,
            value: 64,
            ..
        }
    ));

    assert!(
        node.events.windows(2).all(|w| w[0].at <= w[1].at),
        "notes and CC must arrive interleaved in order: {:?}",
        node.events
    );
}

/// The dedup that makes CC affordable: a ramp is sub-sampled every millisecond,
/// but only 128 bytes exist, so the event list is bounded by the *resolution of
/// MIDI* rather than by the control rate.
#[test]
fn a_cc_ramp_is_deduplicated_on_the_byte_it_sends() {
    let mut curve = BreakpointCurve::new(0.0);
    curve.set(MusicalTime::ZERO, 0.0, Interp::Linear);
    curve.set(MusicalTime::BEAT * 8, 127.0, Interp::Hold);
    let mut t = track(1, TrackKind::Midi);
    t.lanes.push(lane(
        1,
        AutomationTarget::MidiCc { controller: 1 },
        0.0,
        vec![auto_clip(
            20,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 8,
            curve,
        )],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let events = &program.nodes()[0].events;
    // Four seconds of ramp is ~4000 control steps; 7-bit CC has 128 values,
    // plus the revert to 0 at the clip's end.
    assert!(
        events.len() <= 129,
        "a CC ramp must collapse to distinct bytes, got {}",
        events.len()
    );
    assert!(
        events.len() > 100,
        "…without collapsing the ramp itself: {}",
        events.len()
    );

    let bytes: Vec<u8> = events
        .iter()
        .filter_map(|e| match e.ev {
            NoteEvent::Cc { value, .. } => Some(value),
            _ => None,
        })
        .collect();
    assert!(
        bytes.windows(2).all(|w| w[0] != w[1]),
        "no two consecutive events repeat a byte"
    );
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

/// An armed track gets a capture plan carrying the session's inputs, the take
/// numbers it minted, and the punch window in samples. An unarmed one gets
/// nothing at all.
#[test]
fn arming_a_track_gives_it_the_sessions_capture_plan() {
    let mut armed = track(1, TrackKind::Audio);
    armed.arm = true;
    let doc = Document {
        tracks: vec![armed, track(2, TrackKind::Audio)].into(),
        ..Document::default()
    };

    let park = Park::default();
    let record = RecordPlan {
        inputs: vec![0, 1],
        takes: [(TrackId(1), vec![41, 42])].into_iter().collect(),
        punch: Some((MusicalTime::BEAT * 2, MusicalTime::BEAT * 6)),
        monitor: true,
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    let capture = program.nodes()[0]
        .capture
        .as_ref()
        .expect("the armed track records");
    assert_eq!(capture.inputs, vec![0, 1], "stereo input");
    assert_eq!(
        capture.takes,
        vec![TakeId(41), TakeId(42)],
        "two passes, minted ahead"
    );
    assert_eq!(capture.from, 2 * BEAT);
    assert_eq!(capture.until, 6 * BEAT);
    assert!(capture.monitor);

    assert!(
        program.nodes()[1].capture.is_none(),
        "an unarmed track records nothing"
    );
}

/// An armed track the session minted no takes for is still armed: it monitors
/// and meters, which is what arming means before you press record.
#[test]
fn an_armed_track_with_no_takes_still_monitors() {
    let mut armed = track(1, TrackKind::Audio);
    armed.arm = true;
    let doc = Document {
        tracks: vec![armed].into(),
        ..Document::default()
    };

    let park = Park::default();
    let record = RecordPlan {
        inputs: vec![0],
        monitor: true,
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    let capture = program.nodes()[0].capture.as_ref().unwrap();
    assert!(capture.takes.is_empty());
    assert!(capture.monitor);
    assert_eq!(capture.until, u64::MAX, "no punch window");
}

/// Each track says for itself whether its input is heard, and one that has not
/// said goes by the switch there was before there was any saying.
#[test]
fn a_track_is_heard_the_way_it_was_asked_to_be() {
    use applause_session::Monitoring::{self, *};
    let tracks: Vec<_> = (1..=6)
        .map(|i| {
            let mut t = track(i, TrackKind::Audio);
            t.arm = i != 5 && i != 6;
            t
        })
        .collect();
    let doc = Document {
        tracks: tracks.into(),
        ..Document::default()
    };
    let park = Park::default();
    let hear = |pairs: &[(u64, Monitoring)]| pairs.iter().map(|&(t, m)| (TrackId(t), m)).collect();
    let record = RecordPlan {
        inputs: vec![0],
        monitor: true,
        // Track 1 has not said. 5 and 6 are not armed.
        track_monitor: hear(&[(2, Off), (3, Tape), (4, Always), (5, Always), (6, Tape)]),
        track_inputs: [(TrackId(5), vec![3])].into(),
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 4, &park)
    };
    let program = compile(&doc, &ctx).unwrap();
    let got: Vec<_> = program
        .nodes()
        .iter()
        .take(6)
        .map(|n| n.capture.as_ref().map(|c| (c.monitor, c.tape)))
        .collect();
    assert_eq!(
        got,
        [
            Some((true, false)),
            Some((false, false)),
            Some((true, true)),
            Some((true, false)),
            Some((true, false)),
            None,
        ]
    );
    let amp = program.nodes()[4].capture.as_ref().unwrap();
    assert_eq!(amp.inputs, [3], "its own input, armed or not");
    assert!(amp.takes.is_empty(), "and it records nothing");

    // With the old switch off, a track that has not said is not heard.
    let record = RecordPlan {
        monitor: false,
        ..record
    };
    assert_eq!(record.monitoring_for(TrackId(1)), Off);
    assert_eq!(record.monitoring_for(TrackId(3)), Tape);
    for m in Monitoring::ALL {
        assert_eq!(Monitoring::from_key(m.key()), Some(m));
    }
    assert_eq!(Monitoring::from_key("loud"), None);
}

// ---------------------------------------------------------------------------
// Where a keyboard plays
// ---------------------------------------------------------------------------

/// Nothing armed: the keyboard plays the track the frontend says is selected,
/// and records nothing while doing it.
#[test]
fn with_nothing_armed_a_keyboard_plays_the_selected_track() {
    let doc = Document {
        tracks: vec![track(1, TrackKind::Midi), track(2, TrackKind::Midi)].into(),
        ..Document::default()
    };
    let park = Park::default();
    // Monitoring on and an input open, so "armed to play" and "armed" are
    // distinguishable: the selected track must get neither.
    let record = RecordPlan {
        midi_target: Some(TrackId(2)),
        inputs: vec![0],
        monitor: true,
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    assert!(
        program.nodes()[0].capture.is_none(),
        "an unselected track hears nothing"
    );
    let cap = program.nodes()[1]
        .capture
        .as_ref()
        .expect("the selected track hears the keyboard");
    assert!(cap.midi);
    assert!(
        cap.takes.is_empty(),
        "armed to *play* — selecting a track must not record on it"
    );
    assert!(cap.inputs.is_empty());
    assert!(!cap.monitor);
}

/// Arming wins. Someone said so out loud, and a keyboard that wandered off the
/// armed track because they clicked another one to rename it would be worse
/// than one that never wandered at all.
#[test]
fn an_armed_track_keeps_the_keyboard_wherever_the_selection_goes() {
    let mut armed = track(1, TrackKind::Midi);
    armed.arm = true;
    let doc = Document {
        tracks: vec![armed, track(2, TrackKind::Midi)].into(),
        ..Document::default()
    };
    let park = Park::default();
    let record = RecordPlan {
        midi_target: Some(TrackId(2)),
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    assert!(program.nodes()[0].capture.is_some(), "the armed track");
    assert!(
        program.nodes()[1].capture.is_none(),
        "and only the armed track"
    );
}

/// An instrument in hand goes before what is armed, but not once recording is
/// switched on: then the plan has takes, and what is armed is what is played.
#[test]
fn an_instrument_in_hand_has_the_keyboard_until_recording_is_switched_on() {
    let mut armed = track(1, TrackKind::Midi);
    armed.arm = true;
    let doc = Document {
        tracks: vec![armed, track(2, TrackKind::Midi)].into(),
        ..Document::default()
    };
    let park = Park::default();
    let mut record = RecordPlan {
        midi_target: Some(TrackId(2)),
        midi_in_hand: Some(TrackId(2)),
        ..RecordPlan::default()
    };
    let hear = |record: &RecordPlan| {
        let ctx = Compile {
            record,
            ..Compile::new(RATE, 1, &park)
        };
        let program = compile(&doc, &ctx).unwrap();
        [0, 1].map(|i| program.nodes()[i].capture.is_some())
    };
    assert_eq!(hear(&record), [false, true]);
    record.takes.insert(TrackId(1), vec![7, 8]);
    assert_eq!(hear(&record), [true, false]);
}

/// An armed *audio* track is not a keyboard's business, so it does not take the
/// keyboard away from the MIDI track being worked on.
#[test]
fn an_armed_audio_track_does_not_take_the_keyboard_away() {
    let mut vox = track(1, TrackKind::Audio);
    vox.arm = true;
    let doc = Document {
        tracks: vec![vox, track(2, TrackKind::Midi)].into(),
        ..Document::default()
    };
    let park = Park::default();
    let record = RecordPlan {
        midi_target: Some(TrackId(2)),
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    assert!(
        program.nodes()[1].capture.is_some(),
        "the selected MIDI track still hears it"
    );
}

/// Selecting an audio track leaves the keyboard quiet rather than leaving it on
/// whatever was selected before — "the last MIDI track you happened to touch"
/// is not a thing anybody can see on screen.
#[test]
fn selecting_an_audio_track_leaves_the_keyboard_nowhere() {
    let doc = Document {
        tracks: vec![track(1, TrackKind::Midi), track(2, TrackKind::Audio)].into(),
        ..Document::default()
    };
    let park = Park::default();
    let record = RecordPlan {
        midi_target: Some(TrackId(2)),
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    assert!(program.nodes().iter().all(|n| n.capture.is_none()));
}

/// The track's *kind* decides what a pass captures, and it decides it once —
/// here, in the plan — rather than in every place downstream that would
/// otherwise have to remember which sort of track it was looking at.
#[test]
fn an_armed_midi_track_records_what_is_played_and_is_given_no_audio_inputs() {
    let mut keys = track(1, TrackKind::Midi);
    keys.arm = true;
    let mut vox = track(2, TrackKind::Audio);
    vox.arm = true;
    let doc = Document {
        tracks: vec![keys, vox].into(),
        ..Document::default()
    };

    let park = Park::default();
    let record = RecordPlan {
        inputs: vec![0, 1],
        takes: [(TrackId(1), vec![41]), (TrackId(2), vec![51])]
            .into_iter()
            .collect(),
        monitor: true,
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    let keys = program.nodes()[0]
        .capture
        .as_ref()
        .expect("the armed MIDI track records");
    assert!(keys.midi, "a MIDI track records what was played");
    assert!(
        keys.inputs.is_empty(),
        "a keyboard is not a microphone: handing a MIDI track the device's input \
         channels arms it to meter and monitor something it is not connected to"
    );
    assert_eq!(
        keys.takes,
        vec![TakeId(41)],
        "and it still gets the identities minted for it"
    );

    let vox = program.nodes()[1]
        .capture
        .as_ref()
        .expect("the armed audio track records");
    assert!(!vox.midi);
    assert_eq!(
        vox.inputs,
        vec![0, 1],
        "the audio track keeps the plan's inputs"
    );
}

/// Two microphones onto two tracks, in one pass.
#[test]
fn a_track_records_from_the_input_it_was_given_and_the_rest_from_the_default() {
    let mut left = track(1, TrackKind::Audio);
    left.arm = true;
    let mut right = track(2, TrackKind::Audio);
    right.arm = true;
    let mut spare = track(3, TrackKind::Audio);
    spare.arm = true;
    let doc = Document {
        tracks: vec![left, right, spare].into(),
        ..Document::default()
    };

    let park = Park::default();
    let record = RecordPlan {
        inputs: vec![0],
        track_inputs: [(TrackId(2), vec![4, 5])].into_iter().collect(),
        takes: [
            (TrackId(1), vec![1]),
            (TrackId(2), vec![2]),
            (TrackId(3), vec![3]),
        ]
        .into_iter()
        .collect(),
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    let cap = |n: usize| {
        program.nodes()[n]
            .capture
            .as_ref()
            .expect("armed")
            .inputs
            .clone()
    };
    assert_eq!(
        cap(0),
        vec![0],
        "a track with no choice records the default"
    );
    assert_eq!(cap(1), vec![4, 5], "and one with a choice records that");
    assert_eq!(cap(2), vec![0], "and the choice is not contagious");

    // The device has to be opened wide enough for the highest channel anything
    // asked for — which is the per-track choice, not the default.
    assert_eq!(record.width(), 6);
}

/// A MIDI track is given no audio inputs whatever the plan says about it,
/// because a keyboard is not a microphone — the rule `capture` states, held to
/// the per-track path as well as the default one.
#[test]
fn a_midi_track_is_given_no_inputs_even_when_it_has_been_handed_some() {
    let mut keys = track(1, TrackKind::Midi);
    keys.arm = true;
    let doc = Document {
        tracks: vec![keys].into(),
        ..Document::default()
    };

    let park = Park::default();
    let record = RecordPlan {
        inputs: vec![0],
        track_inputs: [(TrackId(1), vec![7])].into_iter().collect(),
        takes: [(TrackId(1), vec![1])].into_iter().collect(),
        ..RecordPlan::default()
    };
    let ctx = Compile {
        record: &record,
        ..Compile::new(RATE, 1, &park)
    };
    let program = compile(&doc, &ctx).unwrap();

    let keys = program.nodes()[0].capture.as_ref().expect("armed");
    assert!(keys.inputs.is_empty());
    assert!(keys.midi);
}

// ---------------------------------------------------------------------------
// End to end
// ---------------------------------------------------------------------------

/// Reports which pitches it was asked to play and when — the other end of the
/// crossing, so a test can assert that a document *sounds*.
struct Spy {
    heard: Arc<std::sync::Mutex<Vec<(u32, u8)>>>,
}

impl Plugin for Spy {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "spy"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], events: &[NoteEvent]) {
        for ev in events {
            if let NoteEvent::On { frame, pitch, .. } = ev {
                self.heard.lock().unwrap().push((*frame, *pitch));
            }
        }
        l.fill(0.0);
        r.fill(0.0);
    }
}

/// The whole crossing, end to end: a document with two notes, compiled, handed
/// to a real engine, played — and the instrument hears them at the frames the
/// beats named.
///
/// Everything above tests the compiler against the *shape* of a program. This
/// tests it against the thing that actually consumes one.
#[test]
fn a_compiled_document_plays_its_notes_at_the_right_frames() {
    let mut t = track(1, TrackKind::Midi);
    t.instrument = Some(PluginInstance::new(
        ProcessorId(100),
        PluginRef::Builtin(BuiltinId::PolySynth),
    ));
    let mut c = Clip::new(ClipId(10), MusicalTime::ZERO, MusicalTime::BEAT * 2);
    c.notes.push(Note {
        expression: Default::default(),
        id: NoteId(1),
        pitch: 60,
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        velocity: 1.0,
    });
    c.notes.push(Note {
        expression: Default::default(),
        id: NoteId(2),
        pitch: 67,
        // An eighth note in: half a beat, so 12 000 samples. At 64 frames per
        // block that is block 187 (11 968 samples) plus 32 frames.
        start: MusicalTime::note(8),
        len: MusicalTime::BEAT,
        velocity: 1.0,
    });
    t.clips.push(c);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let program = build(&doc, &Park::default());

    let cfg = Config::default();
    let (mut engine, mut handle, _worker): (Engine, EngineHandle, _) = Engine::new(cfg);
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |_| {
            Some(Box::new(Spy {
                heard: Arc::clone(&heard),
            }) as Box<dyn Plugin>)
        },
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .expect("ring has room");

    engine.set_playing(true);
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    for _ in 0..188 {
        engine.render(&mut l, &mut r);
    }

    let heard = heard.lock().unwrap().clone();
    assert_eq!(
        heard,
        vec![(0, 60), (32, 67)],
        "the downbeat at frame 0, the eighth note 12 000 samples later — \
         which is 32 frames into block 187"
    );
}

/// The wheel and the pedal compile the same way a CC lane does, into their own
/// messages — which is the other half of recording them: a pass writes a lane,
/// and a lane has to come back out as what was played into it.
#[test]
fn a_bend_lane_and_an_aftertouch_lane_become_their_own_messages() {
    let mut bend = BreakpointCurve::new(0.0);
    bend.set(MusicalTime::ZERO, -4000.0, Interp::Hold);
    let mut touch = BreakpointCurve::new(0.0);
    touch.set(MusicalTime::ZERO, 90.0, Interp::Hold);

    let mut t = track(1, TrackKind::Midi);
    t.clips
        .push(clip_with_note(10, MusicalTime::BEAT, MusicalTime::BEAT, 60));
    t.lanes.push(lane(
        1,
        AutomationTarget::PitchBend,
        0.0,
        vec![auto_clip(
            20,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 4,
            bend,
        )],
    ));
    t.lanes.push(lane(
        2,
        AutomationTarget::Aftertouch,
        0.0,
        vec![auto_clip(
            21,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 4,
            touch,
        )],
    ));
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };

    let program = build(&doc, &Park::default());
    let node = &program.nodes()[0];
    assert!(node.automation.is_empty(), "neither is a parameter lane");

    // The bend keeps its fourteen bits: a wheel squeezed through a CC byte
    // would come back as -4032 or -3968 and never as what was played.
    let bends: Vec<i16> = node
        .events
        .iter()
        .filter_map(|e| match e.ev {
            NoteEvent::PitchBend { value, .. } => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(bends.first(), Some(&-4000), "{:?}", node.events);

    let pressure: Vec<u8> = node
        .events
        .iter()
        .filter_map(|e| match e.ev {
            NoteEvent::ChannelPressure { value, .. } => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(pressure.first(), Some(&90));

    assert!(
        node.events.windows(2).all(|w| w[0].at <= w[1].at),
        "every kind of event arrives in one sorted stream: {:?}",
        node.events
    );
}

/// A lane the transport is *writing* is silent, for the wheel exactly as for a
/// fader: the hand on the controller is the source while a pass records, and
/// playing the old curve underneath it would fight what is being played.
#[test]
fn a_bend_lane_being_recorded_over_is_not_also_played_back() {
    let mut curve = BreakpointCurve::new(0.0);
    curve.set(MusicalTime::ZERO, 2000.0, Interp::Hold);
    let mut t = track(1, TrackKind::Midi);
    t.lanes.push(lane(
        7,
        AutomationTarget::PitchBend,
        0.0,
        vec![auto_clip(
            20,
            MusicalTime::ZERO,
            MusicalTime::BEAT * 4,
            curve,
        )],
    ));
    let doc = old(Document {
        tracks: vec![t].into(),
        ..Document::default()
    });
    let park = Park::default();

    let program = build(&doc, &park);
    assert!(
        !program.nodes()[0].events.is_empty(),
        "it plays when nobody is writing it"
    );

    let writing = BTreeSet::from([LaneId(7)]);
    let ctx = Compile {
        writing: &writing,
        ..Compile::new(RATE, 2, &park)
    };
    let program = compile(&doc, &ctx).unwrap();
    assert!(
        program.nodes()[0].events.is_empty(),
        "a lane being written must not also sound"
    );
}

// ---------------------------------------------------------------------------
// The metronome and the monitor section
// ---------------------------------------------------------------------------

/// A click on every beat of the meter, accented on the bar, one span per
/// tempo segment.
#[test]
fn the_click_grid_follows_the_tempo_map() {
    let mut tempo = TempoMap::constant(120.0);
    tempo.set_tempo(8.0, 90.0);
    tempo.set_meter(8.0, 3, 4);
    let grid = applause_session::compile::click_grid(&tempo, RATE);

    assert_eq!(grid.len(), 2, "{grid:?}");
    assert_eq!(grid[0].start, 0);
    assert_eq!(grid[0].period, BEAT as f64);
    assert_eq!(grid[0].accent_every, 4);
    assert_eq!(grid[1].start, 8 * BEAT, "beat 8, at the old tempo");
    assert_eq!(grid[1].period, 32_000.0, "a beat at 90 bpm");
    assert_eq!(grid[1].accent_every, 3);
    assert_eq!((grid[1].phase, grid[1].beat), (0.0, 0), "on a downbeat");
}

/// A tempo change part-way through a bar — and part-way through a beat — does
/// not move the bar, so the accent stays where the clock puts beat 1.
#[test]
fn a_tempo_change_mid_bar_keeps_the_accent_on_the_bar() {
    let mut tempo = TempoMap::constant(120.0);
    // Half a beat into the second beat of bar 2.
    tempo.set_tempo(5.5, 60.0);
    let grid = applause_session::compile::click_grid(&tempo, RATE);

    assert_eq!(grid[1].start, BEAT * 11 / 2);
    assert_eq!(
        grid[1].phase, BEAT as f64,
        "the next beat is half a beat away, which at 60 bpm is a whole beat of 120"
    );
    assert_eq!(grid[1].beat, 2, "and it is the third beat of the bar");
}

/// The beat is the meter's own: 6/8 clicks eighths, six to the bar.
#[test]
fn a_compound_meter_clicks_its_own_beat() {
    let mut tempo = TempoMap::constant(120.0);
    tempo.set_meter(0.0, 6, 8);
    let grid = applause_session::compile::click_grid(&tempo, RATE);
    assert_eq!(grid[0].period, BEAT as f64 / 2.0);
    assert_eq!(grid[0].accent_every, 6);
}

/// The count-in is in the time the take will be played in: the meter and
/// tempo at the playhead.
#[test]
fn a_count_in_counts_in_the_time_at_the_playhead() {
    let mut tempo = TempoMap::constant(120.0);
    tempo.set_tempo(8.0, 90.0);
    tempo.set_meter(8.0, 3, 4);

    let early = applause_session::compile::count_in(&tempo, MusicalTime::ZERO, 2, RATE);
    assert_eq!((early.beats, early.accent_every), (8, 4));
    assert_eq!(early.period, BEAT as f64);

    let late = applause_session::compile::count_in(&tempo, MusicalTime::BEAT * 9, 1, RATE);
    assert_eq!((late.beats, late.accent_every), (3, 3));
    assert_eq!(late.period, 32_000.0);
}

/// Off unless asked for, and carried whole when asked for.
#[test]
fn the_program_carries_the_metronome_and_the_monitor_only_when_asked() {
    let doc = Document::default();
    let park = Park::default();

    let plain = build(&doc, &park);
    assert!(plain.click().is_empty());
    assert_eq!(plain.monitor(), applause_engine::Monitor::default());

    let monitor = applause_engine::Monitor {
        mono: true,
        dim: true,
        cut: false,
        reference: true,
        click_in_phones: false,
    };
    let ctx = Compile {
        metronome: true,
        monitor,
        ..Compile::new(RATE, 2, &park)
    };
    let program = compile(&doc, &ctx).unwrap();
    assert_eq!(program.click().len(), 1);
    assert_eq!(program.monitor(), monitor);
}

/// A note's own bend reaches its instrument as note expression: the value at
/// the start right after the note-on (it needs the voice), then the curve as
/// it moves, nothing once it holds still, and nothing at or after the off.
/// A note under a covering clip comes back in mid-bend.
#[test]
fn a_notes_own_bend_follows_its_note_on_and_stops_before_its_off() {
    use applause_model::note::ExprPoint;
    use applause_plugin::NoteExpr;
    let mut c = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    // Up two semitones over the first beat, then held.
    c.notes[0].expression.pitch = vec![
        ExprPoint::new(MusicalTime::ZERO, 0.0),
        ExprPoint::new(MusicalTime::BEAT, 2.0),
    ];
    let program = build(&midi_doc(vec![c.clone()]), &Park::default());
    let events = &program.nodes()[0].events;
    assert!(matches!(events[0].ev, NoteEvent::On { .. }));
    let bends: Vec<(u64, f32)> = events
        .iter()
        .filter_map(|e| match e.ev {
            NoteEvent::Expression {
                pitch: 60,
                which: NoteExpr::Tuning,
                value,
                ..
            } => Some((e.at, value)),
            _ => None,
        })
        .collect();
    assert_eq!(bends[0], (0, 0.0), "the start, at the note-on");
    assert!(
        bends.windows(2).all(|w| w[1].1 > w[0].1),
        "rising, no repeats"
    );
    let (last_at, last) = *bends.last().unwrap();
    assert_eq!(last, 2.0);
    assert!(last_at <= BEAT + 256, "nothing once it holds: {last_at}");
    let off = events
        .iter()
        .find(|e| matches!(e.ev, NoteEvent::Off { .. }))
        .unwrap();
    assert_eq!(off.at, 4 * BEAT);

    // Hide the first half beat under an empty clip: the note comes back at
    // half a beat already a semitone up.
    let cover = Clip::new(ClipId(11), MusicalTime::ZERO, MusicalTime::BEAT / 2);
    let program = build(&midi_doc(vec![c, cover]), &Park::default());
    let first = program.nodes()[0]
        .events
        .iter()
        .find_map(|e| match e.ev {
            NoteEvent::Expression { value, .. } => Some((e.at, value)),
            _ => None,
        })
        .unwrap();
    assert_eq!(first.0, BEAT / 2);
    assert!((first.1 - 1.0).abs() < 1e-3, "{first:?}");
}

/// What is written on a note goes to its instrument on the note's own sample,
/// before it, also where a covering clip has cut off the head of the note.
#[test]
fn what_is_written_on_a_note_comes_just_before_it() {
    let mut c = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    c.notes[0].expression.mark = "hel-".into();
    let cover = Clip::new(ClipId(11), MusicalTime::ZERO, MusicalTime::BEAT / 2);
    for (clips, at) in [(vec![c.clone()], 0), (vec![c, cover], BEAT / 2)] {
        let program = build(&midi_doc(clips), &Park::default());
        let events = &program.nodes()[0].events;
        assert_eq!(events.len(), 4, "{events:?}");
        assert!(matches!(events[2].ev, NoteEvent::On { .. }));
        assert!(events[..3].iter().all(|e| e.at == at));
        let mut marks = applause_plugin::Marks::default();
        events[..2].iter().for_each(|e| marks.hear(&e.ev));
        assert_eq!(marks.of(0, 60), "hel-");
        let lasts = (4 * BEAT - at) as u32;
        assert_eq!(marks.length(0, 60), Some(lasts), "as much as is heard");
    }
}

/// A clip of notes: the key, the beat each begins on and how long it is, and the
/// phrase it is in.
fn phrased(id: u64, start: u64, notes: &[(u8, f64, f64, Option<u64>)]) -> Clip {
    let mut c = clip_with_note(id, MusicalTime::BEAT * start as i64, MusicalTime::BEAT * 4, 60);
    let plain = c.notes[0].clone();
    c.notes = (notes.iter().enumerate())
        .map(|(k, &(pitch, start, len, phrase))| {
            let mut n = plain.clone();
            n.id = NoteId(id * 100 + k as u64);
            (n.pitch, n.start, n.len) = (pitch, MusicalTime::from_beats(start), MusicalTime::from_beats(len));
            n.expression.phrase = phrase.map(applause_model::ids::PhraseId);
            n
        })
        .collect();
    c
}

/// What an instrument built in is sent, in order: the beat, and an end, a
/// beginning or a slur with the key it comes from.
fn told(clips: Vec<Clip>) -> Vec<(f64, &'static str, u8)> {
    let mut doc = midi_doc(clips);
    let mut t = doc.tracks[0].clone();
    let synth = PluginRef::Builtin(BuiltinId::PolySynth);
    t.instrument = Some(PluginInstance::new(ProcessorId(100), synth));
    doc.tracks = vec![t].into();
    let program = build(&doc, &Park::default());
    let events = &program.nodes()[0].events;
    (events.iter())
        .map(|e| {
            let (what, pitch) = match e.ev {
                NoteEvent::On { pitch, .. } => ("on", pitch),
                NoteEvent::Off { pitch, .. } => ("off", pitch),
                NoteEvent::Slur { from, .. } => ("from", from),
                ref other => panic!("not a note: {other:?}"),
            };
            (e.at as f64 / BEAT as f64, what, pitch)
        })
        .collect()
}

/// Notes of a phrase reach from each to the next, whether there was a gap
/// between them or an overlap, and the instrument is told that each goes on
/// from the last. The highest of those that begin together is the one played.
#[test]
fn a_phrase_is_one_line_without_gaps() {
    let p = Some(1);
    let notes = [(60, 0.0, 0.5, p), (64, 1.0, 1.5, p), (59, 2.0, 1.0, p), (62, 2.0, 0.5, p)];
    assert_eq!(
        told(vec![phrased(10, 0, &notes)]),
        [
            (0.0, "on", 60),
            (1.0, "from", 60),
            (1.0, "off", 60),
            (1.0, "on", 64),
            (2.0, "from", 64),
            (2.0, "off", 64),
            (2.0, "on", 62),
            (2.5, "off", 62),
        ]
    );
    // And so it goes into a MIDI file, which has no phrases.
    let doc = midi_doc(vec![phrased(10, 0, &notes)]);
    let song = applause_session::midi_file::song_of(&doc);
    let mut out: Vec<_> = (song.tracks[0].notes.iter())
        .map(|n| (n.start_beats, n.len_beats, n.pitch))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(out, [(0.0, 1.0, 60), (1.0, 1.0, 64), (2.0, 0.5, 62)]);
}

/// Phrases are lines of their own beside one another and beside notes that are
/// in none, and a phrase of the next clip does not go on from this one's, though
/// it has the same number: it is a copy.
#[test]
fn a_phrase_is_its_own_and_its_clips() {
    let line = |low: u8, p| [(low, 0.0, 1.0, p), (low + 2, 1.0, 3.0, p)];
    let notes = [line(60, Some(1)), line(70, Some(2)), line(80, None)].concat();
    let slurs = |clips| {
        let mut out = told(clips);
        out.retain(|e| e.1 == "from");
        out
    };
    let first = phrased(10, 0, &notes);
    assert_eq!(slurs(vec![first.clone()]), [(1.0, "from", 60), (1.0, "from", 70)]);
    assert_eq!(
        slurs(vec![first, phrased(11, 4, &notes)]),
        [(1.0, "from", 60), (1.0, "from", 70), (5.0, "from", 60), (5.0, "from", 70)]
    );
}

/// An instrument that is not built in is not told of slurs, so it hears what a
/// legato of its own goes by: a key that comes up just after the next is down.
/// One key twice is still let go before it is struck again.
#[test]
fn a_phrase_overlaps_for_an_instrument_that_hears_no_slurs() {
    let p = Some(1);
    let notes = [(60, 0.0, 0.5, p), (64, 1.0, 0.5, p), (64, 2.0, 1.0, p)];
    let program = build(&midi_doc(vec![phrased(10, 0, &notes)]), &Park::default());
    assert_eq!(
        edges(&program),
        [
            (0, 60, true),
            (BEAT, 64, true),
            (BEAT, 60, false),
            (2 * BEAT, 64, false),
            (2 * BEAT, 64, true),
            (3 * BEAT, 64, false),
        ]
    );
}

// ---------------------------------------------------------------------------
// The other MIDI messages
// ---------------------------------------------------------------------------

/// Which sound, on its own channel, in steps and after the bank it is from; how
/// hard a key is pressed; and how fast it comes up, right before it is up.
#[test]
fn programs_key_pressure_and_release_velocity_reach_the_instrument() {
    use applause_model::automation::Message;
    use applause_model::note::ExprPoint;
    use applause_plugin::{NoteExpr, EVERY_CHANNEL};
    let mut t = track(1, TrackKind::Midi);
    let mut clip = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT, 60);
    clip.notes[0].expression.release = 0.25;
    clip.notes[0].expression.channel = 3;
    clip.notes[0].expression.pressure = vec![ExprPoint::new(MusicalTime::ZERO, 0.5)];
    t.clips.push(clip);
    let mut points = |id, target, points: &[(f64, f64)]| {
        let mut lane = AutomationLane::new(LaneId(id), target, 0.0);
        for &(beat, value) in points {
            lane.curve.set(MusicalTime::from_beats(beat), value, Interp::Linear);
        }
        t.lanes.push(lane);
    };
    points(1, Message::Program.on(Some(3)), &[(0.0, 4.0), (2.0, 7.0)]);
    points(2, Message::Cc { controller: 0 }.on(Some(3)), &[(0.0, 1.0)]);
    points(3, Message::Cc { controller: 74 }.on(None), &[(0.0, 9.0)]);
    let doc = Document {
        tracks: vec![t].into(),
        ..Document::default()
    };
    let program = build(&doc, &Park::default());
    let said: Vec<_> = program.nodes()[0].events.iter().map(|e| (e.at, e.ev)).collect();
    let (frame, channel, pitch) = (0, 3, 60);
    let find = |ev: NoteEvent| {
        let at = said.iter().position(|(_, e)| *e == ev);
        at.unwrap_or_else(|| panic!("no {ev:?} in {said:?}"))
    };
    let bank = find(NoteEvent::Cc { frame, controller: 0, value: 1, channel });
    let first = find(NoteEvent::ProgramChange { frame, program: 4, channel });
    let second = find(NoteEvent::ProgramChange { frame, program: 7, channel });
    let on = find(NoteEvent::On { frame, pitch, velocity: 0.8, channel });
    assert!(bank < first && first < on, "{said:?}");
    assert_eq!(said[second].0, 2 * BEAT);
    let programs = said.iter().filter(|(_, e)| matches!(e, NoteEvent::ProgramChange { .. }));
    assert_eq!(programs.count(), 2, "and none between the two");
    find(NoteEvent::Cc { frame, controller: 74, value: 9, channel: EVERY_CHANNEL });
    find(NoteEvent::Expression { frame, pitch, which: NoteExpr::Pressure, value: 0.5 });
    let lift = find(NoteEvent::Lift { frame, pitch, velocity: 0.25, channel });
    assert_eq!(said[lift + 1], (BEAT, NoteEvent::Off { frame, pitch, channel }));
}

/// A note that is off its key is told so once, and a bend goes on from there.
#[test]
fn a_note_off_its_key_is_bent_from_there() {
    use applause_model::note::ExprPoint;
    let mut c = clip_with_note(10, MusicalTime::ZERO, MusicalTime::BEAT * 4, 60);
    c.notes[0].expression.tune = -14.0;
    let said = |c: &Clip| -> Vec<(u64, f32)> {
        let program = build(&midi_doc(vec![c.clone()]), &Park::default());
        let events = program.nodes()[0].events.iter();
        let said = events.filter_map(|e| match e.ev {
            NoteEvent::Expression { value, .. } => Some((e.at, value)),
            _ => None,
        });
        said.collect()
    };
    assert_eq!(said(&c), [(0, -0.14)]);
    c.notes[0].expression.pitch = vec![
        ExprPoint::new(MusicalTime::ZERO, 0.0),
        ExprPoint::new(MusicalTime::BEAT, 2.0),
    ];
    let bends = said(&c);
    assert_eq!(bends[0], (0, -0.14));
    assert!((bends.last().unwrap().1 - 1.86).abs() < 1e-4);
}

/// A song's tuning is with every track that goes by it, and takes nothing from
/// one that does not.
#[test]
fn the_tuning_of_the_song_is_with_its_tracks() {
    use applause_model::harmony::Use;
    use applause_model::tuning::Tuning;
    let mut d = midi_doc(vec![]);
    let has = |d: &Document| build(d, &Park::default()).nodes()[0].tuned.is_some();
    assert!(!has(&d));
    d.tuning = Some(Tuning::new(applause_model::tuning::named("31").unwrap()));
    assert!(has(&d));
    d.tracks[0].tuned = Use::Never;
    assert!(!has(&d));
}
