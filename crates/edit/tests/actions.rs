//! **Every action in the registry is reachable, and every reachable one lands.**
//!
//! Two failures a palette can have, neither visible without running the app:
//!
//! * an action the context can never satisfy — it is in the list, it is never
//!   greyed out, and pressing it does nothing;
//! * an action that resolves to commands the *model then rejects* — no crash, no
//!   error, the document simply does not change.
//!
//! So this sweeps the whole registry across a handful of realistic contexts and
//! asserts both directions:
//!
//! 1. every action is **enabled in at least one** of them (nothing is dead), and
//! 2. wherever it is enabled it produces a **non-empty** outcome whose commands
//!    the document **accepts** (nothing is a no-op or a silent rejection).
//!
//! The contexts vary the three things the `enabled` predicates actually read:
//! whether the transport is rolling, what is on the clipboard, and what is
//! selected. Adding an action that needs a fourth means adding a context here,
//! which is the point — a verb nobody can reach is a bug the list cannot show
//! you.

use applause_edit_shared as _;

use applause_edit::action::{Ctx, Registry, Value};
use applause_edit::clipboard::{CopiedClip, CopiedContent, CopiedNote, CopiedPoint, CopiedPoints};
use applause_edit::{Clipboard, EditState, Focus, LaneRange, PianoTarget, Selection};
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::{Command, Document, Event};
use applause_model::history::History;
use applause_model::ids::{ClipId, IdAlloc, LaneId, MarkerId, NoteId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::marker::MarkerCommand;
use applause_model::note::{Expr, ExprPoint, NoteCommand};
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::takes::TakeCommand;
use applause_model::tempo::TempoCommand;
use applause_model::timing::{Held, Sung, Timing};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::{Transient, TransportCommand};
use applause_time::{MusicalTime, PPQN};

const BEAT: i64 = PPQN;

/// The two automation breakpoints the benches select, deliberately **off** the
/// grid: a curve already sitting on beat lines makes Quantize Points a no-op,
/// and a no-op is what this file exists to catch.
const POINT_A: i64 = 2 * BEAT + 137;
const POINT_B: i64 = 4 * BEAT + 61;

// ---------------------------------------------------------------------------
// The fixture
// ---------------------------------------------------------------------------

/// The bench whose tracks are written as tablature too.
const TABLATURE: &str = "a track with tablature";

struct Bench {
    name: &'static str,
    history: History,
    ids: IdAlloc,
    edit: EditState,
    transient: Transient,
}

/// A session with one of everything an `enabled` predicate can ask about:
/// three kinds of track, both kinds of clip, notes, an automation lane with a
/// curve, a marker, a mixer scene, a plugin in each slot, a send, a VCA, a comp
/// group with two takes, a CC binding, a loop and a tempo change.
fn populated() -> (History, IdAlloc, Parts) {
    let mut h = History::new(Document::default());
    let mut ids = IdAlloc::new();

    let midi = ids.track();
    let audio = ids.track();
    let bus = ids.track();
    let vca = ids.track();
    for (id, kind, name) in [
        (midi, TrackKind::Midi, "keys"),
        (audio, TrackKind::Audio, "gtr"),
        (bus, TrackKind::Bus, "bus"),
        (vca, TrackKind::Bus, "vca"),
    ] {
        h.edit(TrackCommand::Add {
            id,
            kind,
            name: name.into(),
        });
    }
    h.edit(TrackCommand::AssignVca { id: midi, vca });
    h.edit(RoutingCommand::AddSend {
        id: midi,
        dest: bus,
        level_db: -6.0,
        pre: false,
    });
    // Something muted, something soloed, something armed — the three "clear
    // all" verbs are only reachable when there is something to clear.
    h.edit(TrackCommand::SetMute {
        id: bus,
        mute: true,
    });
    h.edit(TrackCommand::SetSolo {
        id: audio,
        solo: true,
    });
    h.edit(TrackCommand::SetArm {
        id: audio,
        arm: true,
    });

    // Two MIDI clips on one track, so glue has something to glue.
    let clip_a = ids.clip();
    let clip_b = ids.clip();
    h.edit(ClipCommand::AddMidi {
        track: midi,
        clip: clip_a,
        start: MusicalTime::ZERO,
        len: MusicalTime(4 * BEAT),
    });
    h.edit(ClipCommand::AddMidi {
        track: midi,
        clip: clip_b,
        start: MusicalTime(4 * BEAT),
        len: MusicalTime(4 * BEAT),
    });
    // Pitches repeat and the notes are longer than the gap between them, so the
    // same-pitch verbs (remove-overlaps, glue, legato) have something to do —
    // a passage of four tidy non-overlapping notes makes half of them no-ops,
    // and a no-op is exactly what this file is trying to catch.
    let mut note_ids = Vec::new();
    for (i, pitch) in [60u8, 60, 64, 64].into_iter().enumerate() {
        let note = ids.note();
        note_ids.push(note);
        h.edit(NoteCommand::Add {
            track: midi,
            clip: clip_a,
            note,
            pitch,
            start: MusicalTime(i as i64 * BEAT),
            len: MusicalTime(BEAT * 3 / 2),
            velocity: 0.7,
        });
    }
    // The first two are a phrase.
    let phrase = Some(ids.phrase());
    for &note in &note_ids[..2] {
        h.edit(NoteCommand::SetPhrase {
            track: midi,
            clip: clip_a,
            note,
            phrase,
        });
    }

    // An audio clip, plus a second one stashed as an alternate take.
    let audio_clip = ids.clip();
    h.edit(ClipCommand::AddAudio {
        track: audio,
        clip: audio_clip,
        source: AudioSource::Take(1),
        start: MusicalTime::ZERO,
        len: MusicalTime(8 * BEAT),
        offset_samples: 0,
    });
    let level = |at, db| applause_model::levels::Level { at, db };
    h.edit(ClipCommand::SetAudioLevels {
        track: audio,
        clip: audio_clip,
        levels: applause_model::levels::Levels::of(vec![level(0.1, 0.0), level(0.2, -6.0)]),
    });
    let alt = ids.clip();
    h.edit(ClipCommand::AddAudio {
        track: audio,
        clip: alt,
        source: AudioSource::Take(2),
        start: MusicalTime::ZERO,
        len: MusicalTime(8 * BEAT),
        offset_samples: 0,
    });
    let comp = ids.comp();
    h.edit(TakeCommand::Stash {
        track: audio,
        comp,
        stash: alt,
        active: audio_clip,
    });

    // A gain lane with a curve on it.
    let lane = ids.lane();
    h.edit(AutomationCommand::AddLane {
        track: midi,
        lane,
        target: AutomationTarget::TrackGain,
        default: 0.0,
        scale: None,
    });
    for (at, value) in [(0, -6.0), (POINT_A, 0.0), (POINT_B, -3.0)] {
        h.edit(AutomationCommand::SetPoint {
            track: midi,
            lane,
            at: MusicalTime(at),
            value,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }

    // Plugins in both slot kinds, so every plugin verb has a target.
    h.edit(PluginCommand::Insert {
        track: midi,
        slot: PluginSlot::Instrument,
        id: ids.processor(),
        plugin: PluginRef::Builtin(BuiltinId::PolySynth),
    });
    h.edit(PluginCommand::Insert {
        track: midi,
        slot: PluginSlot::Fx(0),
        id: ids.processor(),
        plugin: PluginRef::Builtin(BuiltinId::Compressor),
    });

    let marker = ids.marker();
    h.edit(MarkerCommand::Add {
        id: marker,
        at: MusicalTime(6 * BEAT),
        name: "verse".into(),
    });
    // One marker each side of the playhead, or Go to Previous is unreachable.
    let early = ids.marker();
    h.edit(MarkerCommand::Add {
        id: early,
        at: MusicalTime(BEAT),
        name: "intro".into(),
    });
    h.edit(applause_model::harmony::HarmonyCommand::PinChord {
        at: MusicalTime::ZERO,
        len: MusicalTime(4 * BEAT),
        chord: applause_model::harmony::Chord::parse("Am7"),
    });
    h.edit(RoutingCommand::SaveScene {
        name: "Rough".into(),
    });
    // So that there is something to recall it for.
    h.edit(RoutingCommand::SetMasterPan { pan: 0.25 });
    h.edit(LearnCommand::SetCcBinding {
        cc: 7,
        track: midi,
        target: AutomationTarget::TrackGain,
        min: -60.0,
        max: 12.0,
    });
    h.edit(TransportCommand::SetLoop {
        start: MusicalTime::ZERO,
        end: MusicalTime(8 * BEAT),
    });
    h.edit(TempoCommand::SetSegment {
        at: MusicalTime(16 * BEAT),
        bpm: 140.0,
    });
    // Or Clear Track Colour has nothing to clear.
    h.edit(TrackCommand::SetColour {
        id: midi,
        colour: Some(applause_model::track::Colour(0xb0, 0x4a, 0x4a)),
    });

    let parts = Parts {
        midi,
        audio,
        clip_a,
        clip_b,
        audio_clip,
        lane,
        notes: note_ids,
        marker,
    };
    (h, ids, parts)
}

struct Parts {
    midi: TrackId,
    audio: TrackId,
    clip_a: ClipId,
    clip_b: ClipId,
    audio_clip: ClipId,
    lane: LaneId,
    notes: Vec<NoteId>,
    marker: MarkerId,
}

/// The selection every bench starts from: a bit of everything, but **not**
/// everything — so Select All has something left to do.
fn selected(edit: &mut EditState, p: &Parts) {
    edit.selection.select_track(p.midi);
    edit.selection.add_clip(p.midi, p.clip_a);
    edit.selection.add_clip(p.midi, p.clip_b);
    edit.selection.add_clip(p.audio, p.audio_clip);
    for n in p.notes.iter().take(3) {
        edit.selection.add_note(p.clip_a, *n);
    }
    // Not the point at position 0: a point selection touching the start of
    // the song cannot be nudged left, and a fixture that cannot move is a
    // fixture that proves nothing about the verb that moves it.
    edit.selection.add_point(p.lane, MusicalTime(POINT_A));
    edit.selection.add_point(p.lane, MusicalTime(POINT_B));
    edit.selection.select_marker(p.marker);
    // The clips were picked last, and are what a Delete means.
    edit.selection.add_clip(p.audio, p.audio_clip);
    edit.selection.add_track(p.midi);
}

impl Bench {
    fn new(name: &'static str, playing: bool, clipboard: Clipboard, piano: bool) -> Self {
        let (history, ids, p) = populated();
        let mut edit = EditState::new();
        selected(&mut edit, &p);
        edit.clipboard = clipboard;
        if piano {
            edit.focus = Focus::Piano(PianoTarget {
                track: p.midi,
                clip: p.clip_a,
            });
        }
        let transient = Transient {
            playing,
            // Inside the first clip, so Split has somewhere to cut.
            playhead: MusicalTime(2 * BEAT),
            recording: false,
            played_from: None,
        };
        Bench {
            name,
            history,
            ids,
            edit,
            transient,
        }
    }
}

/// A chord part and a bass line out of the library, the bass selected, and the
/// chords up a tone since it was written over them.
fn library() -> Bench {
    use applause_edit::loops::{place, sound::Sounds, Ground, Recipe};
    let mut b = Bench::new("loops of the library", false, Clipboard::Empty, false);
    let at = MusicalTime(64 * BEAT);
    let mut chords = None;
    for id in ["comp/piano-quarters", "bass/two-beat"] {
        let doc = b.history.document();
        let ground = Ground::around(doc, &[]);
        let bars = (at, ground.bars(at, 4));
        let recipe = Recipe::new(id);
        let new = place::Onto::New;
        let sounds = Sounds::default();
        let placed = place::place(doc, &ground, &recipe, bars, new, &sounds, &mut b.ids);
        let placed = placed.expect("there is room");
        b.history.edit_all(placed.commands);
        let (track, clip) = placed.clips[0];
        // A chain, as every other track here has.
        b.history.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(0),
            id: b.ids.processor(),
            plugin: PluginRef::Builtin(BuiltinId::Compressor),
        });
        b.edit.selection = applause_edit::Selection::new();
        b.edit.selection.select_clip(track, clip);
        chords.get_or_insert((track, clip));
    }
    let (track, clip) = chords.expect("two were placed");
    let part = place::find(b.history.document(), track, clip).expect("just placed");
    let up: Vec<applause_model::Command> = (part.notes.iter())
        .map(|n| {
            let (note, pitch, start) = (n.id, n.pitch + 2, n.start);
            NoteCommand::Move {
                track,
                clip,
                note,
                pitch,
                start,
            }
            .into()
        })
        .collect();
    b.history.edit_all(up);
    b
}

/// The speech synth on the selected track.
fn speaker() -> Bench {
    let mut b = Bench::new("a track that speaks", false, Clipboard::Empty, true);
    let doc = b.history.document();
    let midi = doc.tracks.iter().find(|t| t.kind == TrackKind::Midi);
    let track = midi.expect("there is one").id;
    let id = b.ids.processor();
    b.history.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Speech),
    });
    b.edit.selection.select_track(track);
    b
}

/// The audio clip half as long again as it was recorded.
fn stretched() -> Bench {
    let mut b = Bench::new("a stretched clip", false, Clipboard::Empty, false);
    let doc = b.history.document();
    let mut clips = doc.tracks.iter().flat_map(|t| t.audio_clips.iter().map(|c| (t.id, c.id)));
    let (track, clip) = clips.next().expect("there is one");
    b.history.edit(ClipCommand::SetAudioWarp {
        track,
        clip,
        stretch: 1.5,
        pitch_semitones: 0.0,
    });
    // And something in it is heard a little sooner than it was played.
    let timing = Timing::of(vec![Held { at: 0.1, to: 0.08 }]);
    // And a note of it is sung higher.
    let timing = timing.singing(vec![Sung { from: 0.05, to: 0.2, by: 1.0, steady: 0.0 }]);
    b.history.edit(ClipCommand::SetAudioTiming { track, clip, timing });
    b
}

/// A drum kit on the selected track, and something for it to play.
fn kit_that_plays() -> Bench {
    let mut b = Bench::new("a drum kit that plays", false, Clipboard::Empty, true);
    let doc = b.history.document();
    let plays = |t: &&applause_model::track::Track| t.clips.iter().any(|c| !c.notes.is_empty());
    let track = doc.tracks.iter().find(plays).expect("there is one");
    let (track, clip, note) = (track.id, track.clips[0].id, NoteId(90_001));
    let id = b.ids.processor();
    b.history.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::DrumMachine),
    });
    let (start, len) = (MusicalTime::ZERO, MusicalTime(BEAT));
    b.history.edit(NoteCommand::Add { track, clip, note, pitch: 38, start, len, velocity: 0.8 });
    // With one of its drums muted.
    b.history.edit(TrackCommand::SetHushed { id: track, keys: [36].into() });
    b.edit.selection.select_track(track);
    b
}

/// A synth on a cable on the selected track.
fn outside() -> Bench {
    let mut b = Bench::new("an external instrument", false, Clipboard::Empty, true);
    let doc = b.history.document();
    let track = doc.tracks.iter().find(|t| t.kind == TrackKind::Midi).expect("there is one").id;
    let (slot, id) = (PluginSlot::Instrument, b.ids.processor());
    let plugin = PluginRef::Builtin(BuiltinId::External);
    b.history.edit(PluginCommand::Insert { track, slot, id, plugin });
    b.edit.selection.select_track(track);
    b
}

/// The spectral synth on the selected track.
fn spectral() -> Bench {
    let mut b = Bench::new("a spectral synth", false, Clipboard::Empty, true);
    let doc = b.history.document();
    let midi = doc.tracks.iter().find(|t| t.kind == TrackKind::Midi);
    let track = midi.expect("there is one").id;
    let id = b.ids.processor();
    b.history.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Spectral),
    });
    b.edit.selection.select_track(track);
    b
}

/// A sampler on the selected track, with a loop in it that is cut in eight.
fn cut_up() -> Bench {
    use applause_session::sampler::map::{Info, Map, Shown};
    let mut b = Bench::new("a cut-up loop in a sampler", false, Clipboard::Empty, true);
    let doc = b.history.document();
    let midi = doc.tracks.iter().find(|t| t.kind == TrackKind::Midi);
    let track = midi.expect("there is one").id;
    let id = b.ids.processor();
    let slot = PluginSlot::Instrument;
    b.history.edit(PluginCommand::Insert {
        track,
        slot,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Sampler),
    });
    let cuts: Vec<u64> = (0..8).map(|k| k * 12_000).collect();
    let map = Map {
        shown: Shown::Slices,
        sounds: vec![Info {
            name: "loop".into(),
            rate: 48_000,
            frames: 96_000,
        }],
        zones: applause_session::sampler::onsets::slices(&cuts, 96_000, 36, &Default::default()),
        ..Map::default()
    };
    b.history.edit(PluginCommand::SetPatch {
        track,
        slot,
        patch: Patch {
            state: Some(map.to_bytes().into()),
            sounds: vec![AudioSource::File("/tmp/applause-test.wav".into())],
            ..Patch::default()
        },
    });
    b.edit.selection.select_track(track);
    b
}

/// Two tracks that are one drum kit, with a hit of it selected.
fn kit(name: &'static str, open: bool, grouped: bool) -> Bench {
    let mut b = Bench::new(name, false, Clipboard::Empty, false);
    let mut kit = b.ids.kit();
    let mut sel = applause_edit::Selection::new();
    let mut tracks = Vec::new();
    // An empty lane above the first hit and one under the last, to move to.
    for (which, hits, empty) in [
        ("one", vec![35, 38, 38, 42], 36),
        ("two", vec![36, 38, 49, 49], 51),
    ] {
        if !grouped {
            kit = b.ids.kit();
        }
        let mut lanes = hits.clone();
        lanes.dedup();
        lanes.push(empty);
        let (id, clip) = (b.ids.track(), b.ids.clip());
        let mut t = applause_model::Track::new(id, TrackKind::Midi, format!("Kit {which}"));
        // One that could say what it calls its notes, so it can be asked; and an
        // effect, as the verbs about slots are answered with the first.
        let mut plugin = || {
            applause_model::plugin::PluginInstance::new(
                b.ids.processor(),
                applause_model::plugin::PluginRef::Clap {
                    bundle: "/nowhere/drums.clap".into(),
                    id: "nobody.drums".into(),
                },
            )
        };
        t.instrument = Some(plugin());
        t.fx.push(plugin());
        let mut c = applause_model::clip::Clip::new(clip, MusicalTime::ZERO, MusicalTime(4 * BEAT));
        for (i, pitch) in hits.iter().enumerate() {
            let (note, at) = (b.ids.note(), MusicalTime((i as i64 + 1) * BEAT));
            // Long enough to overlap, for the note verbs that want that.
            let len = MusicalTime(BEAT + BEAT / 4);
            c.notes.push(applause_model::note::Note::plain(
                note, *pitch, at, len, 0.8,
            ));
            // All but the kick of the second, so "all" is more than this.
            if (which, i) != ("two", 0) {
                sel.add_note(clip, note);
            }
        }
        t.clips.push(c);
        t.drums = Some(Box::new(applause_model::drums::Drums {
            lanes: Some(lanes),
            ..applause_model::drums::Drums::new(kit, applause_model::drums::MapRef::builtin("gm"))
        }));
        b.history.edit(TrackCommand::Insert {
            track: Box::new(t),
            index: usize::MAX,
        });
        tracks.push((id, clip));
    }
    sel.add_track(tracks[0].0);
    if open {
        let (track, clip) = tracks[0];
        b.edit.focus = Focus::Piano(applause_edit::PianoTarget { track, clip });
    } else {
        sel.add_track(tracks[1].0);
    }
    b.edit.selection = sel;
    b
}

fn benches() -> Vec<Bench> {
    let notes = vec![CopiedNote {
        expression: Default::default(),
        pitch: 64,
        at: MusicalTime::ZERO,
        len: MusicalTime(BEAT / 2),
        velocity: 0.8,
    }];
    let clips = vec![CopiedClip {
        track: TrackId(1),
        start: MusicalTime::ZERO,
        at: MusicalTime::ZERO,
        len: MusicalTime(2 * BEAT),
        content: CopiedContent::Midi { notes: Vec::new() },
        muted: false,
        made: None,
        name: None,
    }];
    let points = CopiedPoints {
        target: AutomationTarget::TrackGain,
        scale: None,
        len: None,
        points: vec![CopiedPoint {
            at: MusicalTime::ZERO,
            value: -3.0,
            travel: AutomationTarget::TrackGain.travel(-3.0),
            interp: Interp::Linear,
            tension: 0.0,
        }],
    };
    vec![
        library(),
        speaker(),
        spectral(),
        stretched(),
        cut_up(),
        kit_that_plays(),
        outside(),
        Bench::new(
            "stopped, clips on the clipboard",
            false,
            Clipboard::Clips(clips),
            false,
        ),
        Bench::new(
            "rolling, notes on the clipboard",
            true,
            Clipboard::Notes(notes),
            false,
        ),
        Bench::new(
            "stopped, points on the clipboard",
            false,
            Clipboard::Points(points),
            false,
        ),
        Bench::new("piano roll has focus", false, Clipboard::Empty, true),
        {
            let mut b = Bench::new("a macro", false, Clipboard::Empty, false);
            let id = applause_model::ids::MoverId(900);
            let macro_ = applause_model::movers::MoverKind::Macro;
            let add = applause_edit::ops::movers::add(b.history.document(), id, macro_);
            b.history.edit(add);
            b
        },
        {
            let mut b = Bench::new("a clip linked to its copy", false, Clipboard::Empty, false);
            let sel = applause_edit::ops::clips::of(b.history.document(), &b.edit.selection);
            let midi: Vec<_> = sel.into_iter().filter(|r| r.is_midi()).collect();
            let after = (MusicalTime(400 * BEAT), 0);
            let doc = b.history.document();
            let (cmds, _) = applause_edit::ops::links::duplicate(doc, &midi, after, &mut b.ids);
            b.history.edit_all(cmds);
            b
        },
        // A track with a second version of itself, and the second one in front.
        {
            use applause_model::versions::{Version, VersionCommand};
            let mut b = Bench::new("a track with versions", false, Clipboard::Empty, false);
            let track = b.history.document().tracks[0].id;
            let (version, other) = (b.ids.version(), b.ids.version());
            let name = "Version 1".into();
            b.history.edit(VersionCommand::Begin { track, version, name });
            let version = Box::new(Version::new(other, "Version 2".into()));
            b.history.edit(VersionCommand::Insert { track, version, index: 1 });
            b.edit.selection = Selection::new();
            b.edit.selection.select_track(track);
            b
        },
        // A bus that a track plays into.
        {
            use applause_model::routing::{Route, RoutingCommand};
            use applause_model::track::TrackKind;
            let mut b = Bench::new("the bus of a group", false, Clipboard::Empty, false);
            let (bus, name) = (b.ids.track(), "group".into());
            b.history.edit(TrackCommand::Add { id: bus, kind: TrackKind::Bus, name });
            let tracks = &b.history.document().tracks;
            let id = tracks.iter().find(|t| t.kind == TrackKind::Audio).unwrap().id;
            b.history.edit(RoutingCommand::SetRoute { id, route: Route::Track(bus) });
            b.edit.selection = Selection::new();
            b.edit.selection.select_track(bus);
            b
        },
        // A double of another recording.
        {
            use applause_model::track::TrackKind;
            let mut b = Bench::new("a double", false, Clipboard::Empty, false);
            let had = |t: &&applause_model::Track| !t.audio_clips.is_empty();
            let t = b.history.document().tracks.iter().find(had).unwrap();
            let (track, was) = (t.id, t.audio_clips[0].clone());
            let (lead, clip) = (b.ids.track(), b.ids.clip());
            b.history.edit(TrackCommand::Add { id: lead, kind: TrackKind::Audio, name: "lead".into() });
            b.history.edit(ClipCommand::AddAudio {
                track: lead,
                clip,
                source: was.source.clone(),
                start: was.start,
                len: was.len,
                offset_samples: 0,
            });
            b.edit.selection = Selection::new();
            b.edit.selection.add_clip(track, was.id);
            b
        },
        // The groove of a part copied, for clips and for notes.
        {
            let mut b = Bench::new("a groove was copied", false, Clipboard::Empty, false);
            let off = |k: i64| applause_edit::ops::groove::Hit {
                at: MusicalTime(k * BEAT / 2 + k % 2 * 200),
                hard: 1.0 - (k % 2) as f32 * 0.5,
            };
            let hits: Vec<_> = (0..8).map(off).collect();
            b.edit.groove = applause_edit::ops::groove::of(&b.history.document().tempo, &hits);
            assert!(b.edit.groove.is_some());
            b
        },
        // A finished song to compare with.
        {
            use applause_model::track::TrackKind;
            let mut b = Bench::new("a reference", false, Clipboard::Empty, false);
            let tracks = &b.history.document().tracks;
            let id = tracks.iter().find(|t| t.kind == TrackKind::Audio).unwrap().id;
            b.history.edit(TrackCommand::SetReference { id, on: true });
            b.edit.selection = Selection::new();
            b.edit.selection.select_track(id);
            b
        },
        // A mix for headphones.
        {
            use applause_model::track::TrackKind;
            let mut b = Bench::new("headphones", false, Clipboard::Empty, false);
            let (id, name) = (b.ids.track(), "Phones".to_string());
            b.history.edit(TrackCommand::Add { id, kind: TrackKind::Bus, name });
            b.history.edit(TrackCommand::SetOutputs { id, pair: Some(1) });
            b.edit.selection = Selection::new();
            b.edit.selection.select_track(id);
            b
        },
        // A track whose notes go through an arpeggiator.
        {
            use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot, ShaperId};
            let mut b = Bench::new("an effect for notes", false, Clipboard::Empty, false);
            let has = |t: &&applause_model::Track| t.clips.iter().any(|c| !c.notes.is_empty());
            let track = b.history.document().tracks.iter().find(has).unwrap().id;
            for what in [BuiltinId::Shaper(ShaperId::Arpeggiator), BuiltinId::Eq] {
                let (slot, id) = (PluginSlot::Fx(0), b.ids.processor());
                let plugin = PluginRef::Builtin(what);
                b.history.edit(PluginCommand::Insert { track, slot, id, plugin });
            }
            b.edit.selection = Selection::new();
            b.edit.selection.select_track(track);
            b
        },
        // Two recordings, the second beginning in the first.
        {
            let mut b = Bench::new("recordings that overlap", false, Clipboard::Empty, false);
            let doc = b.history.document();
            let had = |t: &&applause_model::Track| !t.audio_clips.is_empty();
            let t = doc.tracks.iter().find(had).unwrap();
            let (track, was) = (t.id, t.audio_clips[0].clone());
            // No whole number of bars, which is what one action makes of it.
            let len = MusicalTime(7 * BEAT + BEAT / 2);
            let clip = was.id;
            b.history.edit(ClipCommand::Resize { track, clip, len });
            let clip = b.ids.clip();
            b.history.edit(ClipCommand::AddAudio {
                track,
                clip,
                source: was.source.clone(),
                start: was.start + len / 2,
                len,
                offset_samples: 0,
            });
            b.edit.selection = Selection::new();
            b.edit.selection.add_clip(track, was.id);
            b.edit.selection.add_clip(track, clip);
            b
        },
        // A selected clip nudged off the grid, so there is something to snap.
        {
            let mut b = Bench::new("a clip off the grid", false, Clipboard::Empty, false);
            let t = &b.history.document().tracks[0];
            let (track, clip) = (t.id, t.clips[1].id);
            b.history.edit(ClipCommand::Move {
                track,
                clip,
                start: MusicalTime(4 * BEAT + 7),
            });
            b
        },
        // A stretch of the gain lane picked out, and a point in it that the
        // line through its neighbours already passes through.
        {
            let mut b = Bench::new("a stretch of a lane", false, Clipboard::Empty, false);
            let t = &b.history.document().tracks[0];
            let (track, lane) = (t.id, t.lanes[0].id);
            for (at, value) in [(5 * BEAT, -4.0), (6 * BEAT, -5.0), (7 * BEAT, -6.0)] {
                b.history.edit(AutomationCommand::SetPoint {
                    track,
                    lane,
                    at: MusicalTime(at),
                    value,
                    interp: Interp::Linear,
                    tension: 0.0,
                });
            }
            let doc = b.history.document().clone();
            let range = LaneRange::new(track, lane, MusicalTime(BEAT), MusicalTime(8 * BEAT));
            b.edit.selection = Selection::new();
            b.edit.selection.select_track(track);
            b.edit.selection.select_range(&doc, range);
            b
        },
        {
            let mut b = Bench::new("a word and a bend on every note", false, Clipboard::Empty, true);
            let mut marks: Vec<Command> = Vec::new();
            for t in &b.history.document().tracks {
                for (c, n) in t
                    .clips
                    .iter()
                    .flat_map(|c| c.notes.iter().map(move |n| (c, n)))
                {
                    let (track, clip, note) = (t.id, c.id, n.id);
                    let mark = "da".to_string();
                    marks.push(
                        NoteCommand::SetMark {
                            track,
                            clip,
                            note,
                            mark,
                        }
                        .into(),
                    );
                    // And a bend, to be taken off again.
                    let point = |at, value| ExprPoint::new(MusicalTime(at), value);
                    marks.push(
                        NoteCommand::SetExpression {
                            track,
                            clip,
                            note,
                            which: Expr::Pitch,
                            points: vec![point(0, 0.0), point(BEAT, 2.0)],
                        }
                        .into(),
                    );
                }
            }
            b.history.edit_all(marks);
            b
        },
        // A wide chord held in the roll: something to name, turn over,
        // close up, strum and break into a pattern.
        {
            let mut b = Bench::new(
                "a chord selected in the roll",
                false,
                Clipboard::Empty,
                true,
            );
            let Focus::Piano(t) = b.edit.focus else {
                unreachable!("the bench was made with the roll in focus")
            };
            b.edit.selection.clear_notes();
            let mut chord: Vec<Command> = vec![ClipCommand::Resize {
                track: t.track,
                clip: t.clip,
                len: MusicalTime(8 * BEAT),
            }
            .into()];
            // And the bottom note struck again while it sounds, which is the
            // overlap the tidying verbs are for. All in the second bar, so that
            // there is one to go back by.
            let on = 5 * BEAT;
            for (pitch, at) in [(48, on), (67, on), (76, on), (48, on + BEAT / 2)] {
                let note = b.ids.note();
                b.edit.selection.add_note(t.clip, note);
                chord.push(
                    NoteCommand::Add {
                        track: t.track,
                        clip: t.clip,
                        note,
                        pitch,
                        start: MusicalTime(at),
                        // Not a length anyone would write down, either.
                        len: MusicalTime(BEAT - 120),
                        velocity: 0.8,
                    }
                    .into(),
                );
            }
            b.history.edit_all(chord);
            b
        },
        kit("a drum kit open in the roll", true, true),
        kit("the tracks of a drum kit selected", false, true),
        kit("two drum tracks that are not a kit yet", false, false),
        // The selected track with a loop in the slot the looper is on.
        {
            use applause_model::looper::{Layer, Loop, LoopCommand, Material};
            let mut b = Bench::new("a loop in the slot", false, Clipboard::Empty, false);
            let track = b.edit.selection.track().expect("a track is selected");
            let layer = Layer::new(MusicalTime(4 * BEAT), Material::Notes(Vec::new()));
            let item = Box::new(Loop::new(b.ids.looped(), 0, layer));
            b.history.edit(LoopCommand::Put { track, item });
            b
        },
        // A song in another tuning than the ordinary, and a note off its key.
        {
            let mut b = Bench::new("a tuned song", true, Clipboard::Empty, false);
            let scale = applause_model::tuning::named("19").expect("nineteen equal steps");
            let tuning = Some(applause_model::tuning::Tuning::new(scale));
            b.history.edit(applause_model::tuning::TuningCommand::Set { tuning });
            let (clip, held) = b.edit.selection.notes_by_clip().next().expect("notes are selected");
            let note = held.iter().next().expect("and one of them first");
            let track = b.history.document().tracks.iter().find(|t| t.clips.iter().any(|c| c.id == clip));
            let track = track.expect("the clip is on a track").id;
            b.history.edit(NoteCommand::SetTune { track, clip, note, cents: 12.0 });
            b
        },
        // A track with tablature, a note of it on a
        // string somebody chose.
        {
            let mut b = Bench::new(TABLATURE, true, Clipboard::Empty, false);
            let (clip, held) = b.edit.selection.notes_by_clip().next().expect("notes are selected");
            let note = held.iter().next().expect("and one of them first");
            let tracks = &b.history.document().tracks;
            let track = tracks.iter().find(|t| t.clips.iter().any(|c| c.id == clip));
            let track = track.expect("the clip is on a track").id;
            b.history.edit(NoteCommand::SetString { track, clip, note, string: Some(3) });
            b
        },
        // Two mixes held against each other.
        {
            let mut b = Bench::new("two mixes", true, Clipboard::Empty, false);
            b.history.edit(RoutingCommand::SwapMix);
            b
        },
        // Two beats of the song picked out, across an end of a clip.
        {
            let mut b = Bench::new("a stretch of time selected", false, Clipboard::Empty, false);
            let from = MusicalTime(BEAT);
            (b.edit.selection).set_span(Some((from, from + MusicalTime(2 * BEAT))));
            b
        },
        // The second track alone, so it has a track above it to move past.
        {
            let mut b = Bench::new("a lower track selected", false, Clipboard::Empty, false);
            let audio = b.history.document().tracks[1].id;
            b.edit.selection = applause_edit::Selection::new();
            b.edit.selection.select_track(audio);
            b
        },
    ]
}

// ---------------------------------------------------------------------------
// The value a prompt would have captured
// ---------------------------------------------------------------------------

/// What to type into the actions whose prompt has no useful default — and the
/// three whose default is deliberately wrong for this fixture.
///
/// Every entry is a real answer a user could give. An action that needs one and
/// is not listed shows up as a failure rather than as a silent skip, which is
/// what stops this test rotting as actions are added.
fn typed(id: &str) -> Option<Value> {
    let text = |s: &str| Some(Value::Text(s.into()));
    match id {
        // The fixture already has a gain lane, so the default would refuse.
        "automation.add-lane" => text("pan"),
        "automation.remove-lane" => text("gain"),
        "clip.line-up" => text("lead"),
        "track.assign-vca-selected" => text("vca"),
        "track.set-send-level" => text("bus, -12"),
        "track.toggle-send-pre" | "track.remove-send" => text("bus"),
        "track.set-route" => text("bus"),
        "master.set-pan-law" => text("-3dB"),
        "master.set-solo-mode" => text("afl"),
        "scene.recall" | "scene.delete" => text("Rough"),
        "scene.rename" => text("Rough, Final"),
        "plugin.set-sidechain-selected" => text("fx 1, gtr"),
        "plugin.duck-under" => text("bus"),
        "harmony.set-chord" => text("Am7"),
        "harmony.set-key" => text("D minor"),
        // Another than the one it is in.
        "harmony.change-key" | "section.change-key" => text("2"),
        "harmony.set-track-use" => text("never"),
        "tuning.set" => text("31"),
        "tuning.load" => text("/tmp/applause-test.scl"),
        "tuning.save-scale" => text("/tmp/applause-test.scl"),
        "tuning.save-keys" => text("/tmp/applause-test.kbm"),
        "note.detune" => Some(Value::Number(-14.0)),
        "drums.set-map" | "drums.retarget" | "drums.retarget-selected" => text("bfd3"),
        "drums.import-map" | "drums.export-map" => text("/tmp/applause-test.txt"),
        "drums.rename-lane" => text("Snare = Crack"),
        "drums.add-lane" => text("100 Anvil"),
        "drums.hide-lane" | "drums.remove-lane" | "drums.mute-lane" | "drums.solo-lane" => text("Snare"),
        "drums.lane-up" | "drums.lane-down" | "drums.move-lane-out" => text("Snare"),
        "drums.merge-keeping" => text("Kit two"),
        "drums.split" => text("snare"),
        "note.write" => text("la"),
        "note.lyrics" => text("twinkle twinkle little star"),
        "note.way" => text("mute"),
        "clip.set-warp-selected" => text("1.2, 2"),
        "clip.fit-to-bars" => Some(Value::Number(3.0)),
        "clip.match-tempo" => Some(Value::Number(77.0)),
        "clip.import-wav" | "reference.add" => text("/tmp/applause-test.wav"),
        "plugin.load-soundfont" => text("/tmp/applause-test.sf2"),
        "plugin.external-port" => text("Synth 28:0"),
        "plugin.load-voice" => text("/tmp/applause-test.onnx"),
        "plugin.take-apart-sound" => text("/tmp/applause-test.wav"),
        "plugin.sampler-open" | "plugin.sampler-add" => text("/tmp/applause-test.wav"),
        "plugin.sampler-folder" => text("/tmp/applause-test"),
        "plugin.import-sfz" => text("/tmp/applause-test.sfz"),
        "project.open" => text("/tmp/applause-test.applause"),
        "project.save-as" => text("/tmp/applause-test.applause"),
        "track.add-saved" | "track.save-selected" => text("/tmp/applause-track.applause"),
        "project.save-as-template" | "project.new-from-template" => {
            text("/tmp/applause-template.applause")
        }
        "project.export-daw" => text("/tmp/applause-test.dawproject"),
        "project.import-daw" => text("/tmp/applause-test.dawproject"),
        "project.export-midi" => text("/tmp/applause-test.mid"),
        "project.export-musicxml" => text("/tmp/applause-test.musicxml"),
        "project.import-midi" => text("/tmp/applause-test.mid"),
        "clip.save-snippet" => text("/tmp/applause-snippet.mid"),
        "file.export-wav" | "file.export-wav-float" => text("/tmp/applause-test.wav"),
        "file.export-stems" => text("/tmp/applause-stems"),
        "midi.bind-cc" => text("74, gain"),
        "midi.learn-cc" => text("gain"),
        "midi.clear-cc" => Some(Value::Number(7.0)),
        "note.set-channel" => Some(Value::Number(10.0)),
        "outputs.set" => Some(Value::Number(5.0)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// The sweep
// ---------------------------------------------------------------------------

#[test]
fn every_action_is_reachable_and_lands_where_it_is_reachable() {
    let registry = Registry::standard();
    let mut unreachable: Vec<&str> = Vec::new();

    for action in registry.all() {
        let mut ever_enabled = false;

        for bench in &mut benches() {
            let doc = bench.history.document().clone();
            let mut ids = bench.ids.clone();
            let mut ctx = Ctx::new(&bench.edit, &doc, &mut ids);
            if bench.name == TABLATURE {
                let tab = applause_model::prefs::Staff {
                    tab: Some(Default::default()),
                    ..Default::default()
                };
                ctx.prefs.staves = doc.tracks.iter().map(|t| (t.id, tab)).collect();
            }
            ctx.transient = bench.transient;
            ctx.entropy = 0x5eed;

            // Whatever the prompt would have handed back.
            ctx.value = typed(action.id).or_else(|| {
                action.prompt(&ctx).map(|p| match p.numeric {
                    true => Value::Number(p.initial.parse().unwrap_or(1.0)),
                    false => Value::Text(p.initial),
                })
            });
            assert!(
                action.param.is_none() || ctx.value.is_some(),
                "`{}` asks for a value but neither its prompt nor `typed` supplies one",
                action.id
            );

            let Some(out) = registry.resolve(action.id, &mut ctx) else {
                panic!("`{}` is in `all()` but not in `get()`", action.id)
            };
            if !(action.enabled)(&ctx) {
                assert!(
                    out.is_empty(),
                    "`{}` is disabled in `{}` but still did something",
                    action.id,
                    bench.name
                );
                continue;
            }
            ever_enabled = true;

            assert!(
                !out.is_empty(),
                "`{}` is enabled in `{}` but resolves to nothing at all{}",
                action.id,
                bench.name,
                out.status
                    .as_deref()
                    .map(|s| format!(" ({s})"))
                    .unwrap_or_default()
            );

            // The half a command-list assertion cannot reach: does the document
            // actually accept this?
            let events = bench.history.edit_all(out.commands.clone());
            let rejected: Vec<&String> = events
                .iter()
                .filter_map(|e| match e {
                    Event::Rejected { reason } => Some(reason),
                    _ => None,
                })
                .collect();
            assert!(
                rejected.is_empty(),
                "`{}` in `{}` produced commands the document rejected: {rejected:?}",
                action.id,
                bench.name
            );
            assert!(
                out.commands.is_empty() || !events.is_empty(),
                "`{}` in `{}` emitted commands that changed nothing",
                action.id,
                bench.name
            );
        }

        if !ever_enabled {
            unreachable.push(action.id);
        }
    }

    assert!(
        unreachable.is_empty(),
        "these actions are in the registry but no context can reach them: {unreachable:#?}"
    );
}

#[test]
fn nothing_breaks_on_an_empty_project() {
    // The other end of the range: a brand-new session with nothing selected.
    // The first assertion is simply that resolving every action does not
    // panic on an empty selection.
    //
    // Not asserted: that nothing happens. A few verbs are perfectly meaningful
    // on an empty project — adding a track, dropping a marker, setting the
    // tempo, looping bar one — and demanding silence from them would be
    // demanding the wrong thing. What *is* asserted is that whatever they emit
    // is accepted, because a command the document refuses here is a command
    // whose `enabled` test is lying.
    let registry = Registry::standard();
    let mut history = History::new(Document::default());
    let edit = EditState::new();

    for action in registry.all() {
        let doc = Document::default();
        let mut ids = IdAlloc::new();
        let mut ctx = Ctx::new(&edit, &doc, &mut ids);
        ctx.value = typed(action.id).or_else(|| {
            action.prompt(&ctx).map(|p| match p.numeric {
                true => Value::Number(p.initial.parse().unwrap_or(1.0)),
                false => Value::Text(p.initial),
            })
        });
        let out = registry.resolve(action.id, &mut ctx).expect("registered");
        assert!(
            out.commands.is_empty() || (action.enabled)(&ctx),
            "`{}` is disabled on an empty project but emitted commands anyway",
            action.id
        );
        let events = history.edit_all(out.commands);
        let rejected: Vec<&String> = events
            .iter()
            .filter_map(|e| match e {
                Event::Rejected { reason } => Some(reason),
                _ => None,
            })
            .collect();
        assert!(
            rejected.is_empty(),
            "`{}` on an empty project: {rejected:?}",
            action.id
        );
        // Undo it again so each action meets the same empty project.
        while !history.undo().is_empty() {}
    }
}

#[test]
fn the_registry_has_no_frontend_verbs_in_it() {
    // The boundary this crate exists to hold: window operations are a
    // frontend's, added with `Registry::add`.
    let registry = Registry::standard();
    let strays: Vec<&str> = registry
        .all()
        .iter()
        .filter(|a| matches!(a.namespace(), "view" | "window" | "panel" | "ui"))
        .map(|a| a.id)
        .collect();
    assert!(
        strays.is_empty(),
        "frontend verbs in the standard registry: {strays:?}"
    );
    assert!(
        registry.len() >= 80,
        "the standard set is {} actions",
        registry.len()
    );
}

#[test]
fn a_title_ends_in_an_ellipsis_exactly_when_it_asks_for_something() {
    // The convention every menu in every DAW uses, and the one thing about an
    // action a user reads before pressing it. Pinned because it is exactly the
    // kind of detail that drifts one entry at a time.
    for a in Registry::standard().all() {
        assert_eq!(
            a.title.ends_with('…'),
            a.param.is_some(),
            "`{}` is titled `{}` but {} a value",
            a.id,
            a.title,
            match a.param.is_some() {
                true => "asks for",
                false => "takes no",
            }
        );
        assert!(a.id.contains('.'), "`{}` has no namespace", a.id);
        assert!(!a.title.is_empty());
    }
}

#[test]
fn a_frontend_adds_its_own_verbs_to_the_same_list() {
    use applause_edit::action::{Action, Outcome, Request};
    use applause_model::command::Category;

    let mut r = Registry::standard();
    let before = r.len();
    r.add(Action::new(
        "view.toggle-mixer",
        "Detach Mixer",
        Category::Project,
        |_| Outcome::request(Request::App("view.toggle-mixer")),
    ));
    assert_eq!(r.len(), before + 1);

    let doc = Document::default();
    let edit = EditState::new();
    let mut ids = IdAlloc::new();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = r
        .resolve("view.toggle-mixer", &mut ctx)
        .expect("registered");
    assert_eq!(out.requests, vec![Request::App("view.toggle-mixer")]);
    // And it did not have to describe a window to this crate to get there.
    assert!(out.commands.is_empty());
}

#[test]
fn delete_in_the_piano_roll_cannot_remove_the_clip_you_are_editing() {
    // What the focus/dispatch arrangement exists for: one Delete, aimed by
    // focus, never handled by two surfaces at once.
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    let mut edit = EditState::new();
    selected(&mut edit, &p);
    edit.focus = Focus::Piano(PianoTarget {
        track: p.midi,
        clip: p.clip_a,
    });

    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = registry
        .resolve("edit.delete", &mut ctx)
        .expect("registered");
    history.edit_all(out.commands);

    let track = history
        .document()
        .track(p.midi)
        .expect("the track is still there");
    assert!(
        track.clips.iter().any(|c| c.id == p.clip_a),
        "the clip survived"
    );
    assert_eq!(
        track
            .clips
            .iter()
            .find(|c| c.id == p.clip_a)
            .map(|c| c.notes.len()),
        Some(1),
        "three of its four notes went"
    );
}

#[test]
fn delete_in_the_arrangement_takes_the_clip() {
    // The same key, the same selection, the other focus.
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    let mut edit = EditState::new();
    selected(&mut edit, &p);
    assert_eq!(edit.focus, Focus::Arrange);

    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = registry
        .resolve("edit.delete", &mut ctx)
        .expect("registered");
    history.edit_all(out.commands);

    let track = history
        .document()
        .track(p.midi)
        .expect("the track is still there");
    assert!(
        !track.clips.iter().any(|c| c.id == p.clip_a),
        "the clip went"
    );
}

#[test]
fn ctrl_d_in_the_roll_with_no_notes_picked_duplicates_the_clip() {
    // The roll has the keyboard and nothing in it is selected: "another one
    // of these" means the clip. Delete must still not reach the clip there.
    let registry = Registry::standard();
    let (history, mut ids, p) = populated();
    let mut edit = EditState::new();
    edit.selection.select_clip(p.midi, p.clip_a);
    edit.focus = Focus::Piano(PianoTarget {
        track: p.midi,
        clip: p.clip_a,
    });
    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = registry
        .resolve("edit.duplicate", &mut ctx)
        .expect("registered");
    let added = out
        .commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                applause_model::document::Command::Clip(ClipCommand::AddMidi { .. })
            )
        })
        .count();
    assert_eq!(added, 1, "the clip, once: {:?}", out.commands);
    let ctx = Ctx::new(&edit, &doc, &mut ids);
    let delete = registry.get("edit.delete").expect("registered");
    assert!(
        !(delete.enabled)(&ctx),
        "Delete in the roll reached the clip"
    );
}

#[test]
fn a_duplicate_leaves_you_holding_the_copy() {
    // What makes pressing Ctrl+D three times lay down three clips in a row
    // rather than three on top of each other.
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    let mut edit = EditState::new();
    edit.selection.select_clip(p.midi, p.clip_a);

    for round in 1..=3 {
        let doc = history.document().clone();
        let mut ctx = Ctx::new(&edit, &doc, &mut ids);
        let out = registry
            .resolve("edit.duplicate", &mut ctx)
            .expect("registered");
        history.edit_all(out.commands);
        for e in out.edits {
            if let applause_edit::action::Edit::Selection(s) = e {
                edit.selection = s;
            }
        }
        assert_eq!(
            history.document().track(p.midi).map(|t| t.clips.len()),
            Some(2 + round),
            "round {round}"
        );
    }

    let mut starts: Vec<i64> = history
        .document()
        .track(p.midi)
        .expect("track")
        .clips
        .iter()
        .map(|c| c.start.0)
        .collect();
    starts.sort_unstable();
    // clip_b sits at bar 2; the three copies chain off clip_a at 4-beat spacing.
    assert_eq!(starts, [0, 4 * BEAT, 4 * BEAT, 8 * BEAT, 12 * BEAT]);
}

#[test]
fn bar_one_is_the_start_of_the_project() {
    // Bars are 1-based on every ruler in every DAW and 0-based in the tempo
    // map. Off by one here means every "go to bar 33" lands a bar late, which
    // is the kind of thing that is obvious in use and invisible in code.
    use applause_edit::action::Request;
    let registry = Registry::standard();
    let doc = Document::default();
    let edit = EditState::new();

    for (bar, ticks) in [(1.0, 0), (2.0, 4 * BEAT), (5.0, 16 * BEAT)] {
        let mut ids = IdAlloc::new();
        let mut ctx = Ctx::new(&edit, &doc, &mut ids);
        ctx.value = Some(Value::Number(bar));
        let out = registry
            .resolve("transport.go-to-bar", &mut ctx)
            .expect("registered");
        assert_eq!(
            out.requests,
            vec![Request::Locate(MusicalTime(ticks))],
            "bar {bar}"
        );
    }
}

#[test]
fn bouncing_the_song_covers_the_last_thing_in_it() {
    // The whole song, not just the MIDI: "export" that silently stops before
    // the last audio clip is a render you only discover is short after sending
    // it to someone.
    use applause_edit::action::Request;
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    history.edit(TransportCommand::ClearLoop);
    // Push the audio clip past everything else.
    history.edit(ClipCommand::Move {
        track: p.audio,
        clip: p.audio_clip,
        start: MusicalTime(40 * BEAT),
    });

    let edit = EditState::new();
    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    ctx.value = Some(Value::Text("/tmp/applause-test.wav".into()));
    let out = registry
        .resolve("file.export-wav", &mut ctx)
        .expect("registered");
    let Some(Request::Bounce { from, until, .. }) = out.requests.first() else {
        panic!("expected a bounce, got {:?}", out.requests)
    };
    assert_eq!(*from, MusicalTime::ZERO);
    assert_eq!(
        *until,
        MusicalTime(48 * BEAT),
        "the audio clip's end, not the MIDI's"
    );
}

/// The `Selection` an outcome asks the client to adopt, if it asked for one.
fn new_selection(out: &applause_edit::action::Outcome) -> Option<applause_edit::Selection> {
    out.edits.iter().find_map(|e| match e {
        applause_edit::action::Edit::Selection(s) => Some(s.clone()),
        _ => None,
    })
}

#[test]
fn moving_a_point_moves_the_selection_with_it() {
    // A breakpoint has no id — it *is* its position — so a move renames every
    // point it touches. Without re-seating, the second nudge in a row would
    // aim at the old positions and do nothing.
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    let mut edit = EditState::new();
    selected(&mut edit, &p);

    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = registry
        .resolve("automation.nudge-points-right", &mut ctx)
        .expect("registered");
    history.edit_all(out.commands.clone());

    let after = new_selection(&out).expect("a point move re-seats the selection");
    let landed: Vec<i64> = after.points(p.lane).map(|t| t.0).collect();
    assert_eq!(landed, [POINT_A + BEAT, POINT_B + BEAT]);
    assert!(
        after.dangling(history.document()).is_empty(),
        "and they are real positions"
    );
}

#[test]
fn a_strip_toggle_makes_a_mixed_selection_agree() {
    // Inverting each track independently would make a half-muted selection
    // swap halves on every press and never converge.
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    history.edit(TrackCommand::SetMute {
        id: p.midi,
        mute: true,
    });

    let mut edit = EditState::new();
    edit.selection.add_track(p.audio); // not muted
    edit.selection.add_track(p.midi); // muted, and the lead

    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = registry
        .resolve("track.toggle-mute-selected", &mut ctx)
        .expect("registered");
    history.edit_all(out.commands);

    let muted: Vec<bool> = [p.audio, p.midi]
        .iter()
        .map(|id| history.document().track(*id).expect("track").mute)
        .collect();
    assert_eq!(
        muted,
        [false, false],
        "the lead was muted, so the whole selection unmutes"
    );
}

#[test]
fn clear_all_only_touches_what_is_set() {
    // One command per track that is actually muted, not one per track. The
    // difference is invisible in the result and very visible in the undo step,
    // which would otherwise carry a no-op for every track in the project.
    let registry = Registry::standard();
    let (history, mut ids, _) = populated();
    let doc = history.document().clone();
    let muted = doc.tracks.iter().filter(|t| t.mute).count();
    assert_eq!(muted, 1, "the fixture mutes exactly one track");

    let edit = EditState::new();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    let out = registry
        .resolve("track.clear-all-mutes", &mut ctx)
        .expect("registered");
    assert_eq!(out.commands.len(), muted, "{:?}", out.commands);
}

#[test]
fn a_note_paste_is_clip_local() {
    // A note's position is measured from its clip's start, and the playhead is
    // measured from the start of the project. Pasting the one as the other puts
    // the notes a clip-start further along than the user pointed at — and the
    // further into the arrangement you work, the further off it is.
    let registry = Registry::standard();
    let (mut history, mut ids, p) = populated();
    let mut edit = EditState::new();
    // The second clip starts at bar 2; paste one beat into it.
    edit.selection.select_clip(p.midi, p.clip_b);
    edit.focus = Focus::Piano(PianoTarget {
        track: p.midi,
        clip: p.clip_b,
    });
    edit.clipboard = Clipboard::Notes(vec![CopiedNote {
        expression: Default::default(),
        pitch: 67,
        at: MusicalTime::ZERO,
        len: MusicalTime(BEAT / 2),
        velocity: 0.9,
    }]);

    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    ctx.transient = Transient {
        playhead: MusicalTime(5 * BEAT),
        ..Transient::default()
    };
    let out = registry
        .resolve("edit.paste", &mut ctx)
        .expect("registered");
    history.edit_all(out.commands);

    let clip = history
        .document()
        .track(p.midi)
        .and_then(|t| t.clips.iter().find(|c| c.id == p.clip_b))
        .expect("the clip");
    let pasted = clip
        .notes
        .iter()
        .find(|n| n.pitch == 67)
        .expect("the pasted note");
    assert_eq!(
        pasted.start,
        MusicalTime(BEAT),
        "one beat into the clip, not five"
    );
    assert_eq!(
        clip.start + pasted.start,
        MusicalTime(5 * BEAT),
        "which is under the playhead"
    );
}

#[test]
fn a_note_clipboard_cannot_paste_through_arrangement_focus() {
    let registry = Registry::standard();
    let (history, mut ids, p) = populated();
    let mut edit = EditState::new();
    edit.selection.select_clip(p.midi, p.clip_a);
    edit.clipboard = Clipboard::Notes(vec![CopiedNote {
        expression: Default::default(),
        pitch: 67,
        at: MusicalTime::ZERO,
        len: MusicalTime(BEAT / 2),
        velocity: 0.9,
    }]);
    assert_eq!(edit.focus, Focus::Arrange);

    let mut ctx = Ctx::new(&edit, history.document(), &mut ids);
    let out = registry
        .resolve("edit.paste", &mut ctx)
        .expect("registered");

    assert!(out.commands.is_empty(), "notes crossed into the timeline");
    assert!(out.status.is_some(), "the disabled paste gave no feedback");
}

#[test]
fn a_disabled_action_says_why_instead_of_doing_nothing() {
    // A key that silently does nothing is indistinguishable from a broken
    // binding. `Registry::resolve` is the single place `enabled` is checked.
    let registry = Registry::standard();
    let doc = Document::default();
    let edit = EditState::new();
    let mut ids = IdAlloc::new();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);

    let out = registry
        .resolve("edit.delete", &mut ctx)
        .expect("registered");
    assert!(out.is_empty());
    assert!(out.status.is_some(), "and it says so");
}

#[test]
fn every_retired_crud_id_names_its_successor() {
    // A saved keymap outlives the verbs it names; `successor` is what keeps a
    // user's old Ctrl+D from shadowing the new one.
    let registry = Registry::standard();
    for old in [
        "clip.delete-selected",
        "clip.duplicate-selected",
        "clip.copy-selected",
        "clip.cut-selected",
        "clip.paste",
        "note.delete",
        "note.duplicate",
        "note.copy",
        "note.cut",
        "note.paste",
    ] {
        let new = applause_edit::action::successor(old).expect(old);
        assert!(
            registry.get(new).is_some(),
            "{old} → {new}, which is not registered"
        );
    }
}

#[test]
fn crud_has_one_user_facing_action_per_operation() {
    let registry = Registry::standard();
    for id in [
        "clip.delete-selected",
        "clip.duplicate-selected",
        "clip.copy-selected",
        "clip.cut-selected",
        "clip.paste",
        "note.delete",
        "note.duplicate",
        "note.copy",
        "note.cut",
        "note.paste",
    ] {
        assert!(
            registry.get(id).is_none(),
            "{id} duplicates a generic edit action"
        );
    }
    for id in [
        "edit.delete",
        "edit.duplicate",
        "edit.copy",
        "edit.cut",
        "edit.paste",
    ] {
        assert!(registry.get(id).is_some(), "{id} is missing");
    }
}

#[test]
fn humanize_rolls_differently_each_time_and_the_same_way_twice() {
    // Randomness is an input, which is what lets an action stay a function.
    let registry = Registry::standard();
    let (history, mut ids, p) = populated();
    let mut edit = EditState::new();
    selected(&mut edit, &p);
    let doc = history.document().clone();

    let run = |entropy: u64, ids: &mut IdAlloc| {
        let mut ctx = Ctx::new(&edit, &doc, ids);
        ctx.entropy = entropy;
        ctx.value = Some(Value::Text("40, 0.08".into()));
        registry
            .resolve("note.humanize", &mut ctx)
            .expect("registered")
            .commands
    };
    let a = run(1, &mut ids);
    let b = run(1, &mut ids);
    let c = run(2, &mut ids);
    assert_eq!(
        a, b,
        "the same entropy is the same roll — this is still a function"
    );
    assert_ne!(a, c, "a different entropy is a different roll");
    assert!(!a.is_empty());
}

#[test]
fn the_marker_verbs_fall_back_to_the_nearest_one() {
    // One verb, two targets: the selected marker if there is one, else the
    // one nearest the playhead.
    let registry = Registry::standard();
    let (mut history, mut ids, _) = populated();
    let far = ids.marker();
    history.edit(MarkerCommand::Add {
        id: far,
        at: MusicalTime(64 * BEAT),
        name: "outro".into(),
    });

    let mut edit = EditState::new(); // nothing selected at all
    edit.snap.on = false;
    let doc = history.document().clone();
    let mut ctx = Ctx::new(&edit, &doc, &mut ids);
    ctx.transient = Transient {
        playhead: MusicalTime(60 * BEAT),
        ..Transient::default()
    };
    let out = registry
        .resolve("marker.move-selected-to-playhead", &mut ctx)
        .expect("registered");
    history.edit_all(out.commands);

    let moved = history
        .document()
        .markers
        .iter()
        .find(|m| m.id == far)
        .expect("still there");
    assert_eq!(moved.at, MusicalTime(60 * BEAT), "the near one moved");
    assert!(
        history
            .document()
            .markers
            .iter()
            .any(|m| m.at == MusicalTime(6 * BEAT)),
        "and the far one did not"
    );
}

/// A grey row that does not say what it wants leaves somebody guessing.
#[test]
fn whatever_cannot_be_done_says_what_it_wants() {
    let registry = Registry::standard();
    let (empty, nothing) = (Document::default(), EditState::new());
    let all = benches();
    let mut places = vec![("nothing at all", &empty, &nothing)];
    places.extend(all.iter().map(|b| (b.name, b.history.document(), &b.edit)));
    let mut dumb = std::collections::BTreeSet::new();
    for (place, doc, edit) in places {
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(edit, doc, &mut ids);
        for a in registry.all().iter().filter(|a| !(a.enabled)(&ctx)) {
            if a.refusal(&ctx).is_none_or(|why| why.ends_with('.') || why.len() < 8) {
                dumb.insert(format!("{} ({place})", a.id));
            }
        }
    }
    assert!(dumb.is_empty(), "{dumb:#?}");
}
