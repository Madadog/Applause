//! **Diff** — the whole-document inverse of [`fold`](Document::fold).
//!
//! [`diff(old, new)`](diff) returns the event stream that turns `old` into
//! `new`. It is what makes three otherwise-hard things ordinary:
//!
//! * **Undo** is a snapshot restore that still emits granular events, so every
//!   consumer — a client's cached copy, the engine's recompile, a second
//!   editor — sees "the gain changed" rather than "everything changed".
//! * **Opening a project** is a diff from the empty document, so loading uses
//!   the same path as editing and cannot drift from it.
//! * **Importing** a 1.0 project is the same trick with a different source.
//!
//! # The property
//!
//! ```text
//! fold_all(diff(a, b)) applied to a  ==  b
//! ```
//!
//! for *every* pair of documents. It is checked below over the whole command
//! surface, and it is the reason the diff is written the way it is: each helper
//! keeps a working copy in lockstep by folding every event as it emits it
//! (`emit`), so a helper always reads the state the events so far have
//! produced and never the state it started from. When a helper cannot express a
//! change granularly it rebuilds — remove everything, re-add in order — which is
//! larger but is never wrong.
//!
//! # What is *not* here
//!
//! Transient state and preferences. They are neither undoable nor part of the
//! document, so there is nothing for a document diff to say about them.

use crate::document::{Document, Event};
use crate::ids::TrackId;
use crate::track::TrackEvent;

/// Emit one event: fold it onto the working copy, then record it.
///
/// Both steps in one place is the invariant — `work` always reflects exactly
/// the events emitted so far, so a later comparison reads the right state.
pub(crate) fn emit(events: &mut Vec<Event>, work: &mut Document, ev: Event) {
    work.fold(&ev);
    events.push(ev);
}

/// The event stream that turns `old` into `new`.
pub fn diff(old: &Document, new: &Document) -> Vec<Event> {
    let mut events = Vec::new();
    let mut work = old.clone();
    let w = &mut work;

    // Document-level scalars and lists first: a per-track pass below may depend
    // on the tempo map, and nothing here depends on the tracks.
    crate::transport::diff_transport(&mut events, w, new);
    crate::clip::diff_resampling(&mut events, w, new);
    crate::tempo::diff_tempo(&mut events, w, new);
    crate::routing::diff_master(&mut events, w, new);
    crate::marker::diff_markers(&mut events, w, new);
    crate::learn::diff_cc_bindings(&mut events, w, new);
    crate::routing::diff_scenes(&mut events, w, new);
    crate::harmony::diff_harmony(&mut events, w, new);
    crate::tuning::diff_tuning(&mut events, w, new);
    crate::words::diff_words(&mut events, w, new);

    // The track set: remove what is gone, add what is new. Removal comes first
    // so an id that was removed and re-added under a different kind is not
    // mistaken for the same track.
    let removed: Vec<TrackId> = w
        .tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| new.track(*id).is_none())
        .collect();
    for id in removed {
        emit(&mut events, w, TrackEvent::Removed { id }.into());
    }
    for (index, t) in new.tracks.iter().enumerate() {
        if w.track(t.id).is_none() {
            emit(
                &mut events,
                w,
                TrackEvent::Added {
                    id: t.id,
                    kind: t.kind,
                    name: t.name.clone(),
                    index,
                }
                .into(),
            );
        }
    }

    // Track order: a left-to-right selection sort. Both lists now hold the same
    // ids, and a reorder is remove-then-insert, so placing each track in turn
    // converges — every position left of the cursor is already final.
    for (target, t) in new.tracks.iter().enumerate() {
        let at = w
            .track_index(t.id)
            .expect("present after the add/remove pass");
        if at != target {
            emit(
                &mut events,
                w,
                TrackEvent::Reordered {
                    id: t.id,
                    to: target,
                }
                .into(),
            );
        }
    }

    for (i, nt) in new.tracks.iter().enumerate() {
        // They are in the same places now. One that is shared is the same.
        if !w.tracks.same_at(i, &new.tracks, i) {
            crate::track::diff_track(&mut events, w, nt);
        }
    }
    crate::movers::diff_movers(&mut events, w, new);
    crate::master::diff_strip(&mut events, w, new);

    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{AutoMode, AutomationCommand, AutomationTarget};
    use crate::clip::{AudioSource, ClipCommand};
    use crate::curve::Interp;
    use crate::document::Command;
    use crate::drums::{Drums, MapRef};
    use crate::harmony::{Chord, HarmonyCommand, Use};
    use crate::ids::KitId;
    use crate::ids::{ClipId, CompId, LaneId, LoopId, MarkerId, NoteId, ProcessorId};
    use crate::learn::LearnCommand;
    use crate::looper::{Layer, Loop, LoopCommand, Material};
    use crate::marker::MarkerCommand;
    use crate::ids::MoverId;
    use crate::movers::{Lfo, MoverCommand, MoverKind};
    use crate::note::NoteCommand;
    use crate::plugin::{PluginCommand, PluginRef, PluginSlot};
    use crate::routing::RoutingCommand;
    use crate::takes::TakeCommand;
    use crate::tempo::TempoCommand;
    use crate::levels::Levels;
    use crate::timing::{Held, Timing};
    use crate::track::{TrackCommand, TrackKind};
    use crate::transport::TransportCommand;
    use crate::tuning::{Tuning, TuningCommand};
    use crate::ids::VersionId;
    use crate::versions::{Version, VersionCommand};
    use applause_plugin::BuiltinId;
    use applause_time::MusicalTime;

    const B: MusicalTime = MusicalTime::BEAT;

    /// The document a diff has to be able to reproduce: every domain populated,
    /// including the awkward corners — a comp group, a plugin state chunk, a
    /// non-default automation mode, a reordered fx chain.
    fn kitchen_sink() -> Document {
        let mut d = Document::default();
        for cmd in script() {
            let evs = d.apply(cmd.clone());
            assert!(
                !evs.iter().any(Event::is_rejection),
                "{cmd:?} refused: {evs:?}"
            );
        }
        // Off-command, like the save flow does it.
        d.capture_plugin_state(TrackId(1), PluginSlot::Fx(0), Some([9, 8, 7].into()));
        d
    }

    fn looped(id: u64, slot: usize, bpm: f64) -> Box<Loop> {
        let source = AudioSource::Take(id);
        let material = Material::Audio {
            source,
            offset_samples: 12,
            bpm,
        };
        Box::new(Loop::new(LoopId(id), slot, Layer::new(B * 4, material)))
    }

    fn script() -> Vec<Command> {
        vec![
            // Two tracks and a bus, routed and sent.
            TrackCommand::Add {
                id: TrackId(1),
                kind: TrackKind::Midi,
                name: "keys".into(),
            }
            .into(),
            TrackCommand::Add {
                id: TrackId(2),
                kind: TrackKind::Audio,
                name: "vox".into(),
            }
            .into(),
            TrackCommand::Add {
                id: TrackId(3),
                kind: TrackKind::Bus,
                name: "verb".into(),
            }
            .into(),
            TrackCommand::SetGain {
                id: TrackId(1),
                db: -4.5,
            }
            .into(),
            TrackCommand::SetPan {
                id: TrackId(2),
                pan: -0.25,
            }
            .into(),
            TrackCommand::SetSoloIsolate {
                id: TrackId(2),
                isolate: true,
            }
            .into(),
            TrackCommand::SetColour {
                id: TrackId(2),
                colour: Some(crate::track::Colour(0xc0, 0x60, 0x30)),
            }
            .into(),
            TrackCommand::SetTuned {
                id: TrackId(2),
                usage: Use::Never,
            }
            .into(),
            crate::words::WordsCommand::Set { text: "Down by the river".into() }.into(),
            MoverCommand::Add {
                id: MoverId(800),
                name: "Macro".into(),
                kind: MoverKind::Macro,
                value: 0.3,
            }
            .into(),
            MoverCommand::Add {
                id: MoverId(801),
                name: "LFO".into(),
                kind: MoverKind::Lfo(Lfo::default()),
                value: 1.0,
            }
            .into(),
            TuningCommand::Set {
                tuning: applause_music::tuning::named("just").map(Tuning::new),
            }
            .into(),
            TrackCommand::SetHarmonyUse {
                id: TrackId(2),
                usage: Use::Never,
            }
            .into(),
            TrackCommand::SetDrums {
                id: TrackId(1),
                drums: Some(Box::new(Drums {
                    lanes: Some(vec![36, 38]),
                    ..Drums::new(KitId(700), MapRef::builtin("gm"))
                })),
            }
            .into(),
            LoopCommand::Put {
                track: TrackId(2),
                item: looped(900, 3, 120.0),
            }
            .into(),
            LoopCommand::Put {
                track: TrackId(2),
                item: looped(901, 1, 90.0),
            }
            .into(),
            HarmonyCommand::PinChord {
                at: B * 4,
                len: B * 8,
                chord: Chord::parse("Dm7"),
            }
            .into(),
            HarmonyCommand::PinKey {
                at: B * 4,
                len: B * 8,
                key: crate::harmony::Key::new(
                    applause_music::PitchClass(2),
                    applause_music::Mode::Dorian,
                ),
            }
            .into(),
            TrackCommand::SetInputTrim {
                id: TrackId(2),
                db: 3.0,
            }
            .into(),
            TrackCommand::SetPolarity {
                id: TrackId(2),
                invert: true,
            }
            .into(),
            TrackCommand::AssignVca {
                id: TrackId(1),
                vca: TrackId(3),
            }
            .into(),
            RoutingCommand::SetRoute {
                id: TrackId(2),
                route: crate::routing::Route::Track(TrackId(3)),
            }
            .into(),
            RoutingCommand::AddSend {
                id: TrackId(1),
                dest: TrackId(3),
                level_db: -8.0,
                pre: true,
            }
            .into(),
            RoutingCommand::SetHears {
                id: TrackId(3),
                hears: Some(crate::routing::OutOf { track: TrackId(1), out: 2 }),
            }
            .into(),
            RoutingCommand::SetMasterGain { db: -1.5 }.into(),
            RoutingCommand::SetPanLaw {
                law: applause_dsp::PanLaw::Minus6dB,
            }
            .into(),
            RoutingCommand::SaveScene {
                name: "verse".into(),
            }
            .into(),
            RoutingCommand::SaveScene {
                name: "chorus".into(),
            }
            .into(),
            RoutingCommand::SwapMix.into(),
            // A plugin chain, reordered, with a side-chain and a tweaked param.
            PluginCommand::Insert {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                id: ProcessorId(1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            PluginCommand::Insert {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
                id: ProcessorId(2),
                plugin: PluginRef::Builtin(BuiltinId::Delay),
            }
            .into(),
            PluginCommand::Insert {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                id: ProcessorId(3),
                plugin: PluginRef::Builtin(BuiltinId::Compressor),
            }
            .into(),
            PluginCommand::MoveFx {
                track: TrackId(1),
                from: 0,
                to: 1,
            }
            .into(),
            PluginCommand::SetParam {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
                param: 4,
                value: 0.375,
            }
            .into(),
            // A whole patch replaced: a parameter dropped and a state chunk set,
            // the two things granular editing cannot say.
            PluginCommand::SetPatch {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                patch: crate::plugin::Patch {
                    params: vec![(2, 0.25)],
                    state: Some([1, 2, 3].into()),
                    ..Default::default()
                },
            }
            .into(),
            PluginCommand::SetBypass {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                bypass: true,
            }
            .into(),
            PluginCommand::SetOversampling {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                times: 4,
                only_exporting: true,
            }
            .into(),
            PluginCommand::SetSidechain {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
                source: TrackId(2),
            }
            .into(),
            // MIDI clips and notes, one muted and named.
            ClipCommand::AddMidi {
                track: TrackId(1),
                clip: ClipId(10),
                start: B * 4,
                len: B * 8,
            }
            .into(),
            NoteCommand::Add {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                pitch: 60,
                start: MusicalTime::ZERO,
                len: B,
                velocity: 0.8,
            }
            .into(),
            NoteCommand::Add {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                pitch: 67,
                start: B * 2,
                len: B / 2,
                velocity: 0.45,
            }
            .into(),
            NoteCommand::SetExpression {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                which: crate::note::Expr::Modulation,
                points: vec![crate::note::ExprPoint::new(B / 4, 0.75)],
            }
            .into(),
            NoteCommand::SetMark {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                mark: "hel-".into(),
            }
            .into(),
            NoteCommand::SetMuted {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                muted: true,
            }
            .into(),
            NoteCommand::SetPhrase {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                phrase: Some(crate::ids::PhraseId(70)),
            }
            .into(),
            NoteCommand::SetChannel {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                channel: 9,
            }
            .into(),
            NoteCommand::SetTune {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                cents: -31.25,
            }
            .into(),
            NoteCommand::SetString {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                string: Some(2),
            }
            .into(),
            NoteCommand::SetRelease {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                release: 0.4,
            }
            .into(),
            ClipCommand::SetMuted {
                track: TrackId(1),
                clip: ClipId(10),
                muted: true,
            }
            .into(),
            ClipCommand::SetName {
                track: TrackId(1),
                clip: ClipId(10),
                name: Some("riff".into()),
            }
            .into(),
            ClipCommand::SetLink {
                track: TrackId(1),
                clip: ClipId(10),
                link: Some(crate::ids::LinkId(90)),
            }
            .into(),
            ClipCommand::SetRecipe {
                track: TrackId(1),
                clip: ClipId(10),
                made: Some(Box::new(crate::recipe::Made::new(
                    applause_music::Recipe::new("bass/walking"),
                    B * 16,
                    &[],
                ))),
            }
            .into(),
            ClipCommand::AddMidi {
                track: TrackId(1),
                clip: ClipId(13),
                start: B * 16,
                len: B * 4,
            }
            .into(),
            // Audio clips, warped and faded, plus a comp group.
            ClipCommand::AddAudio {
                track: TrackId(2),
                clip: ClipId(20),
                source: AudioSource::File("audio/take1.wav".into()),
                start: MusicalTime::ZERO,
                len: B * 16,
                offset_samples: 4410,
            }
            .into(),
            ClipCommand::AddAudio {
                track: TrackId(2),
                clip: ClipId(21),
                source: AudioSource::Take(7),
                start: MusicalTime::ZERO,
                len: B * 16,
                offset_samples: 0,
            }
            .into(),
            ClipCommand::SetAudioMix {
                track: TrackId(2),
                clip: ClipId(20),
                gain_db: -2.0,
                fade_in: B / 4,
                fade_out: B / 2,
            }
            .into(),
            ClipCommand::SetAudioWarp {
                track: TrackId(2),
                clip: ClipId(20),
                stretch: 1.25,
                pitch_semitones: -2.0,
            }
            .into(),
            ClipCommand::SetAudioReverse {
                track: TrackId(2),
                clip: ClipId(20),
                reversed: true,
            }
            .into(),
            ClipCommand::SetAudioSoft {
                track: TrackId(2),
                clip: ClipId(20),
                soft: true,
            }
            .into(),
            ClipCommand::SetAudioStretchAlgo {
                track: TrackId(2),
                clip: ClipId(20),
                algo: applause_stretch::StretchAlgo::Wsola,
            }
            .into(),
            ClipCommand::SetAudioResampling {
                track: TrackId(2),
                clip: ClipId(20),
                care: Some(applause_dsp::parts::care::Care::Vintage),
            }
            .into(),
            ClipCommand::SetAudioTiming {
                track: TrackId(2),
                clip: ClipId(20),
                timing: Timing::of(vec![Held { at: 1.0, to: 1.25 }]),
            }
            .into(),
            ClipCommand::SetAudioLevels {
                track: TrackId(2),
                clip: ClipId(20),
                levels: Levels::default().with(1.5, -4.0),
            }
            .into(),
            ClipCommand::SetResampling {
                care: applause_dsp::parts::care::Care::Dull,
            }
            .into(),
            ClipCommand::SetName {
                track: TrackId(2),
                clip: ClipId(21),
                name: Some("alt".into()),
            }
            .into(),
            TakeCommand::Stash {
                track: TrackId(2),
                comp: CompId(22),
                stash: ClipId(21),
                active: ClipId(20),
            }
            .into(),
            // Automation: a lane with a bent ramp on it and a non-default mode.
            AutomationCommand::AddLane {
                track: TrackId(1),
                lane: LaneId(30),
                target: AutomationTarget::PluginParam {
                    processor: ProcessorId(2),
                    param: 1,
                },
                default: 0.25,
                scale: Some(applause_plugin::Scale::new(20.0, 20_000.0).logarithmic()),
            }
            .into(),
            AutomationCommand::SetPoint {
                track: TrackId(1),
                lane: LaneId(30),
                at: MusicalTime::ZERO,
                value: 0.0,
                interp: Interp::Linear,
                tension: 0.5,
            }
            .into(),
            AutomationCommand::SetPoint {
                track: TrackId(1),
                lane: LaneId(30),
                at: B * 4,
                value: 1.0,
                interp: Interp::Hold,
                tension: 0.0,
            }
            .into(),
            AutomationCommand::SetPoint {
                track: TrackId(1),
                lane: LaneId(30),
                at: B * 8,
                value: 0.4,
                interp: Interp::Smooth,
                tension: 0.0,
            }
            .into(),
            AutomationCommand::SetLaneMode {
                track: TrackId(1),
                lane: LaneId(30),
                mode: AutoMode::Latch,
            }
            .into(),
            // The master channel: a chain, one of it keyed from a track, and a
            // lane on a knob.
            PluginCommand::Insert {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(0),
                id: ProcessorId(50),
                plugin: PluginRef::Builtin(BuiltinId::Compressor),
            }
            .into(),
            PluginCommand::Insert {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(1),
                id: ProcessorId(51),
                plugin: PluginRef::Builtin(BuiltinId::Eq),
            }
            .into(),
            PluginCommand::SetSidechain {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(0),
                source: TrackId(3),
            }
            .into(),
            AutomationCommand::AddLane {
                track: TrackId::MASTER,
                lane: LaneId(52),
                target: AutomationTarget::PluginParam {
                    processor: ProcessorId(51),
                    param: 1,
                },
                default: 0.5,
                scale: Some(applause_plugin::Scale::new(0.0, 1.0)),
            }
            .into(),
            AutomationCommand::SetPoint {
                track: TrackId::MASTER,
                lane: LaneId(52),
                at: B * 4,
                value: 0.75,
                interp: Interp::Linear,
                tension: 0.0,
            }
            .into(),
            // With something in a part of it.
            PluginCommand::Insert {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(2),
                id: ProcessorId(61),
                plugin: PluginRef::Builtin(BuiltinId::Split),
            }
            .into(),
            PluginCommand::PlaceFx {
                track: TrackId::MASTER,
                from: 1,
                within: Some(crate::split::Within { split: ProcessorId(61), part: 1 }),
                to: 0,
            }
            .into(),
            // Everything else.
            MarkerCommand::Add {
                id: MarkerId(40),
                at: B * 4,
                name: "verse".into(),
            }
            .into(),
            MarkerCommand::Add {
                id: MarkerId(41),
                at: B * 20,
                name: "chorus".into(),
            }
            .into(),
            LearnCommand::SetCcBinding {
                cc: 7,
                track: TrackId(1),
                target: AutomationTarget::TrackGain,
                min: -60.0,
                max: 6.0,
            }
            .into(),
            TempoCommand::Set { bpm: 96.0 }.into(),
            TempoCommand::SetSegment {
                at: B * 16,
                bpm: 132.0,
            }
            .into(),
            TempoCommand::SetTimeSignature {
                at: MusicalTime::ZERO,
                numer: 7,
                denom: 8,
            }
            .into(),
            TransportCommand::SetLoop {
                start: B * 4,
                end: B * 12,
            }
            .into(),
            // A SoundFont on a track of its own, with a knob turned: the slot
            // a repoint keeps.
            TrackCommand::Add {
                id: TrackId(4),
                kind: TrackKind::Midi,
                name: "strings".into(),
            }
            .into(),
            PluginCommand::Insert {
                track: TrackId(4),
                slot: PluginSlot::Instrument,
                id: ProcessorId(40),
                plugin: PluginRef::soundfont("/banks/a.sf2"),
            }
            .into(),
            PluginCommand::SetParam {
                track: TrackId(4),
                slot: PluginSlot::Instrument,
                param: 15,
                value: 800.0,
            }
            .into(),
        ]
    }

    /// `fold_all(diff(a, b))` applied to `a` equals `b`.
    fn round_trips(a: &Document, b: &Document) {
        let mut work = a.clone();
        let evs = diff(a, b);
        for ev in &evs {
            assert!(
                !ev.is_rejection(),
                "a diff must never emit a rejection: {ev:?}"
            );
            work.fold(ev);
        }
        assert_eq!(
            &work,
            b,
            "diff produced {} events that did not converge",
            evs.len()
        );
    }

    #[test]
    fn loading_a_project_is_a_diff_from_nothing() {
        round_trips(&Document::default(), &kitchen_sink());
    }

    #[test]
    fn saving_a_project_is_a_diff_back_to_nothing() {
        round_trips(&kitchen_sink(), &Document::default());
    }

    #[test]
    fn a_document_diffs_to_itself_as_nothing() {
        let d = kitchen_sink();
        assert!(
            diff(&d, &d).is_empty(),
            "an unchanged document must be a no-op diff"
        );
    }

    #[test]
    fn every_single_command_round_trips_as_a_diff() {
        // The real coverage: one command at a time against the populated
        // document, so a domain whose diff support was forgotten fails here
        // rather than hiding behind the others.
        let mut base = kitchen_sink();
        for cmd in [
            VersionCommand::Begin {
                track: TrackId(2),
                version: VersionId(910),
                name: "first".into(),
            },
            VersionCommand::Insert {
                track: TrackId(2),
                version: Box::new(Version::new(VersionId(911), "second".into())),
                index: 1,
            },
        ] {
            assert!(!base.apply(cmd).iter().any(Event::is_rejection));
        }
        for cmd in edits() {
            let mut after = base.clone();
            let evs = after.apply(cmd.clone());
            assert!(
                !evs.iter().any(Event::is_rejection),
                "{cmd:?} refused: {evs:?}"
            );
            round_trips(&base, &after);
            round_trips(&after, &base);
        }
    }

    /// One edit per command kind, applied to [`kitchen_sink`].
    fn edits() -> Vec<Command> {
        let (track, id) = (TrackId(2), LoopId(900));
        vec![
            LoopCommand::Put {
                track,
                item: looped(900, 3, 121.0),
            }
            .into(),
            LoopCommand::Remove { track, id }.into(),
            // Into the slot the other had, on a track that had none.
            LoopCommand::Move {
                track,
                id,
                to: TrackId(1),
                slot: 1,
            }
            .into(),
            LoopCommand::AddLayer {
                track,
                id,
                layer: Box::new(Layer::new(B, Material::Notes(Vec::new()))),
            }
            .into(),
            LoopCommand::SetGain {
                track,
                id,
                db: -3.0,
            }
            .into(),
            TrackCommand::Add {
                id: TrackId(9),
                kind: TrackKind::Audio,
                name: "new".into(),
            }
            .into(),
            PluginCommand::SetSoundFont {
                track: TrackId(4),
                slot: PluginSlot::Instrument,
                path: "/banks/b.sf2".into(),
            }
            .into(),
            TrackCommand::Remove { id: TrackId(3) }.into(),
            // The same verbs on the master channel.
            PluginCommand::Insert {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(1),
                id: ProcessorId(60),
                plugin: PluginRef::Builtin(BuiltinId::Limiter),
            }
            .into(),
            PluginCommand::Remove {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(1),
            }
            .into(),
            PluginCommand::MoveFx {
                track: TrackId::MASTER,
                from: 0,
                to: 1,
            }
            .into(),
            PluginCommand::PlaceFx {
                track: TrackId::MASTER,
                from: 0,
                within: Some(crate::split::Within { split: ProcessorId(61), part: 1 }),
                to: 1,
            }
            .into(),
            PluginCommand::SetBypass {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(0),
                bypass: true,
            }
            .into(),
            PluginCommand::SetPatch {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(0),
                patch: crate::plugin::Patch {
                    params: vec![(1, 0.5)],
                    state: Some([4, 5].into()),
                    sounds: vec![AudioSource::Take(8)],
                },
            }
            .into(),
            PluginCommand::ClearSidechain {
                track: TrackId::MASTER,
                slot: PluginSlot::Fx(0),
            }
            .into(),
            AutomationCommand::RemovePoint {
                track: TrackId::MASTER,
                lane: LaneId(52),
                at: B * 4,
            }
            .into(),
            TrackCommand::SetGain {
                id: TrackId::MASTER,
                db: -7.0,
            }
            .into(),
            LearnCommand::SetCcBinding {
                cc: 9,
                track: TrackId::MASTER,
                target: AutomationTarget::PluginParam {
                    processor: ProcessorId(51),
                    param: 2,
                },
                min: 0.0,
                max: 1.0,
            }
            .into(),
            TrackCommand::Rename {
                id: TrackId(1),
                name: "renamed".into(),
            }
            .into(),
            TrackCommand::Reorder {
                id: TrackId(1),
                to: 2,
            }
            .into(),
            TrackCommand::SetGain {
                id: TrackId(2),
                db: -12.0,
            }
            .into(),
            TrackCommand::SetInputTrim {
                id: TrackId(1),
                db: -2.0,
            }
            .into(),
            TrackCommand::SetPolarity {
                id: TrackId(1),
                invert: true,
            }
            .into(),
            TrackCommand::SetPan {
                id: TrackId(1),
                pan: 0.5,
            }
            .into(),
            TrackCommand::SetWidth {
                id: TrackId(1),
                width: 0.25,
            }
            .into(),
            TrackCommand::SetShelf {
                id: TrackId(1),
                shelf: crate::track::Shelf::High,
                db: 4.5,
            }
            .into(),
            TrackCommand::SetShelfFrequency {
                id: TrackId(1),
                shelf: crate::track::Shelf::High,
                hz: 2_500.0,
            }
            .into(),
            TrackCommand::SetShelf {
                id: TrackId::MASTER,
                shelf: crate::track::Shelf::Low,
                db: -3.0,
            }
            .into(),
            TrackCommand::SetMute {
                id: TrackId(1),
                mute: true,
            }
            .into(),
            TrackCommand::SetSolo {
                id: TrackId(1),
                solo: true,
            }
            .into(),
            TrackCommand::SetSoloIsolate {
                id: TrackId(1),
                isolate: true,
            }
            .into(),
            TrackCommand::SetReference { id: TrackId(2), on: true }.into(),
            TrackCommand::SetOutputs { id: TrackId(2), pair: Some(1) }.into(),
            TrackCommand::Insert {
                track: Box::new(crate::track::Track::new(
                    TrackId(40),
                    TrackKind::Bus,
                    "copy".into(),
                )),
                index: 1,
            }
            .into(),
            TrackCommand::SetColour {
                id: TrackId(1),
                colour: Some(crate::track::Colour(0x30, 0x90, 0xc0)),
            }
            .into(),
            TrackCommand::SetTuned {
                id: TrackId(1),
                usage: Use::Always,
            }
            .into(),
            TrackCommand::SetHushed { id: TrackId(1), keys: [36, 42].into() }.into(),
            TuningCommand::Set { tuning: None }.into(),
            crate::words::WordsCommand::Set { text: String::new() }.into(),
            TrackCommand::SetHarmonyUse {
                id: TrackId(1),
                usage: Use::Always,
            }
            .into(),
            TrackCommand::SetDrums {
                id: TrackId(1),
                drums: Some(Box::new(Drums::new(
                    KitId(701),
                    MapRef::own(MapRef::builtin("bfd3").edited()),
                ))),
            }
            .into(),
            TrackCommand::SetDrums {
                id: TrackId(1),
                drums: None,
            }
            .into(),
            TrackCommand::SetKind {
                id: TrackId(1),
                kind: TrackKind::Bus,
            }
            .into(),
            HarmonyCommand::PinChord {
                at: B * 6,
                len: B,
                chord: None,
            }
            .into(),
            HarmonyCommand::UnpinChords {
                at: B * 5,
                len: B * 2,
            }
            .into(),
            HarmonyCommand::PinKey {
                at: B * 6,
                len: B * 20,
                key: crate::harmony::Key::new(
                    applause_music::PitchClass(10),
                    applause_music::Mode::Major,
                ),
            }
            .into(),
            HarmonyCommand::UnpinKeys { at: B, len: B * 20 }.into(),
            TrackCommand::SetArm {
                id: TrackId(2),
                arm: true,
            }
            .into(),
            TrackCommand::AssignVca {
                id: TrackId(2),
                vca: TrackId(3),
            }
            .into(),
            TrackCommand::ClearVca { id: TrackId(1) }.into(),
            RoutingCommand::SetRoute {
                id: TrackId(1),
                route: crate::routing::Route::Master,
            }
            .into(),
            RoutingCommand::AddSend {
                id: TrackId(2),
                dest: TrackId(1),
                level_db: -3.0,
                pre: false,
            }
            .into(),
            RoutingCommand::SetSendLevel {
                id: TrackId(1),
                dest: TrackId(3),
                level_db: -20.0,
            }
            .into(),
            RoutingCommand::SetSendPre {
                id: TrackId(1),
                dest: TrackId(3),
                pre: false,
            }
            .into(),
            RoutingCommand::RemoveSend {
                id: TrackId(1),
                dest: TrackId(3),
            }
            .into(),
            RoutingCommand::SetHears { id: TrackId(3), hears: None }.into(),
            RoutingCommand::SetMasterGain { db: -6.0 }.into(),
            RoutingCommand::SetMasterPan { pan: 0.1 }.into(),
            RoutingCommand::SetMasterMute { mute: true }.into(),
            RoutingCommand::SetPanLaw {
                law: applause_dsp::PanLaw::ZeroDb,
            }
            .into(),
            RoutingCommand::SetSoloMode {
                mode: crate::routing::SoloMode::Pfl,
            }
            .into(),
            RoutingCommand::SaveScene {
                name: "bridge".into(),
            }
            .into(),
            RoutingCommand::SwapMix.into(),
            RoutingCommand::DropOtherMix.into(),
            RoutingCommand::DeleteScene { index: 0 }.into(),
            RoutingCommand::RenameScene {
                index: 0,
                name: "renamed".into(),
            }
            .into(),
            RoutingCommand::RecallScene { index: 0 }.into(),
            PluginCommand::Insert {
                track: TrackId(2),
                slot: PluginSlot::Fx(0),
                id: ProcessorId(9),
                plugin: PluginRef::Builtin(BuiltinId::Reverb),
            }
            .into(),
            PluginCommand::Remove {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
            }
            .into(),
            PluginCommand::Remove {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
            }
            .into(),
            PluginCommand::SetParam {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                param: 0,
                value: 0.9,
            }
            .into(),
            PluginCommand::SetPatch {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                patch: crate::plugin::Patch {
                    params: vec![(3, 0.5)],
                    state: Some([9, 8, 7].into()),
                    ..Default::default()
                },
            }
            .into(),
            PluginCommand::SetBypass {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
                bypass: true,
            }
            .into(),
            PluginCommand::SetOversampling {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                times: 2,
                only_exporting: false,
            }
            .into(),
            PluginCommand::SetSidechain {
                track: TrackId(1),
                slot: PluginSlot::Fx(1),
                source: TrackId(2),
            }
            .into(),
            PluginCommand::ClearSidechain {
                track: TrackId(1),
                slot: PluginSlot::Fx(0),
            }
            .into(),
            PluginCommand::MoveFx {
                track: TrackId(1),
                from: 1,
                to: 0,
            }
            .into(),
            ClipCommand::AddMidi {
                track: TrackId(1),
                clip: ClipId(50),
                start: B * 24,
                len: B * 4,
            }
            .into(),
            ClipCommand::AddAudio {
                track: TrackId(2),
                clip: ClipId(51),
                source: AudioSource::Take(3),
                start: B * 32,
                len: B * 4,
                offset_samples: 128,
            }
            .into(),
            ClipCommand::Remove {
                track: TrackId(1),
                clip: ClipId(10),
            }
            .into(),
            ClipCommand::Remove {
                track: TrackId(2),
                clip: ClipId(20),
            }
            .into(),
            ClipCommand::Move {
                track: TrackId(1),
                clip: ClipId(10),
                start: B * 2,
            }
            .into(),
            ClipCommand::Resize {
                track: TrackId(2),
                clip: ClipId(20),
                len: B * 3,
            }
            .into(),
            ClipCommand::SetMuted {
                track: TrackId(2),
                clip: ClipId(20),
                muted: true,
            }
            .into(),
            ClipCommand::SetName {
                track: TrackId(1),
                clip: ClipId(10),
                name: None,
            }
            .into(),
            ClipCommand::SetLink {
                track: TrackId(1),
                clip: ClipId(10),
                link: None,
            }
            .into(),
            ClipCommand::SetRecipe {
                track: TrackId(1),
                clip: ClipId(10),
                made: None,
            }
            .into(),
            ClipCommand::SetAudioSource {
                track: TrackId(2),
                clip: ClipId(20),
                source: AudioSource::File("audio/other.wav".into()),
            }
            .into(),
            ClipCommand::SetAudioOffset {
                track: TrackId(2),
                clip: ClipId(20),
                offset_samples: 99,
            }
            .into(),
            ClipCommand::SetAudioMix {
                track: TrackId(2),
                clip: ClipId(20),
                gain_db: 1.0,
                fade_in: MusicalTime::ZERO,
                fade_out: MusicalTime::ZERO,
            }
            .into(),
            ClipCommand::SetAudioWarp {
                track: TrackId(2),
                clip: ClipId(20),
                stretch: 1.0,
                pitch_semitones: 0.0,
            }
            .into(),
            ClipCommand::SetAudioReverse {
                track: TrackId(2),
                clip: ClipId(20),
                reversed: false,
            }
            .into(),
            ClipCommand::SetAudioSoft {
                track: TrackId(2),
                clip: ClipId(20),
                soft: false,
            }
            .into(),
            ClipCommand::SetAudioStretchAlgo {
                track: TrackId(2),
                clip: ClipId(20),
                algo: applause_stretch::StretchAlgo::Resample,
            }
            .into(),
            ClipCommand::SetAudioResampling {
                track: TrackId(2),
                clip: ClipId(20),
                care: None,
            }
            .into(),
            ClipCommand::SetAudioTiming {
                track: TrackId(2),
                clip: ClipId(20),
                timing: Timing::default(),
            }
            .into(),
            ClipCommand::SetAudioLevels {
                track: TrackId(2),
                clip: ClipId(20),
                levels: Levels::default(),
            }
            .into(),
            ClipCommand::SetResampling {
                care: applause_dsp::parts::care::Care::LoFi,
            }
            .into(),
            NoteCommand::Add {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(13),
                pitch: 72,
                start: B,
                len: B,
                velocity: 1.0,
            }
            .into(),
            NoteCommand::Remove {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
            }
            .into(),
            NoteCommand::Move {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                pitch: 48,
                start: B * 3,
            }
            .into(),
            NoteCommand::Resize {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                len: B * 2,
            }
            .into(),
            NoteCommand::SetVelocity {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                velocity: 0.1,
            }
            .into(),
            NoteCommand::SetExpression {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                which: crate::note::Expr::Pitch,
                points: vec![
                    crate::note::ExprPoint::new(MusicalTime::ZERO, 0.0),
                    crate::note::ExprPoint::new(B, 2.0),
                ],
            }
            .into(),
            NoteCommand::SetMark {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                mark: "lo".into(),
            }
            .into(),
            NoteCommand::SetMuted {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                muted: true,
            }
            .into(),
            NoteCommand::SetPhrase {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                phrase: Some(crate::ids::PhraseId(70)),
            }
            .into(),
            NoteCommand::SetChannel {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                channel: 10,
            }
            .into(),
            NoteCommand::SetTune {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(11),
                cents: 13.5,
            }
            .into(),
            NoteCommand::SetString {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                string: Some(4),
            }
            .into(),
            NoteCommand::SetRelease {
                track: TrackId(1),
                clip: ClipId(10),
                note: NoteId(12),
                release: 0.6,
            }
            .into(),
            AutomationCommand::AddLane {
                track: TrackId(2),
                lane: LaneId(60),
                target: AutomationTarget::MidiCc { controller: 11 },
                default: 64.0,
                scale: None,
            }
            .into(),
            AutomationCommand::RemoveLane {
                track: TrackId(1),
                lane: LaneId(30),
            }
            .into(),
            AutomationCommand::SetPoint {
                track: TrackId(1),
                lane: LaneId(30),
                at: B * 2,
                value: 0.5,
                interp: Interp::Linear,
                tension: -0.25,
            }
            .into(),
            AutomationCommand::MovePoint {
                track: TrackId(1),
                lane: LaneId(30),
                from: B * 4,
                to: B * 3,
            }
            .into(),
            AutomationCommand::RemovePoint {
                track: TrackId(1),
                lane: LaneId(30),
                at: MusicalTime::ZERO,
            }
            .into(),
            AutomationCommand::SetLaneBypass {
                track: TrackId(1),
                lane: LaneId(30),
                bypass: true,
            }
            .into(),
            MoverCommand::Add {
                id: MoverId(802),
                name: "Macro".into(),
                kind: MoverKind::Macro,
                value: 0.3,
            }
            .into(),
            MoverCommand::Rename { id: MoverId(800), name: "Brightness".into() }.into(),
            MoverCommand::SetValue { id: MoverId(800), value: 0.6 }.into(),
            MoverCommand::SetKind {
                id: MoverId(801),
                kind: MoverKind::Lfo(Lfo { one_way: true, ..Lfo::default() }),
            }
            .into(),
            AutomationCommand::SetMove {
                track: TrackId(1),
                lane: LaneId(30),
                by: MoverId(800),
                depth: Some(-0.5),
            }
            .into(),
            AutomationCommand::SetMove {
                track: TrackId(1),
                lane: LaneId(30),
                by: MoverId(801),
                depth: Some(0.5),
            }
            .into(),
            MoverCommand::Remove { id: MoverId(800) }.into(),
            AutomationCommand::Replace {
                track: TrackId(1),
                lane: LaneId(30),
                from: B * 6,
                to: B * 9,
                points: vec![
                    crate::curve::Breakpoint::new(B * 7, 0.3, Interp::Smooth).bent(0.5),
                    crate::curve::Breakpoint::new(B * 9, 0.6, Interp::Hold),
                ],
            }
            .into(),
            AutomationCommand::SetLaneMode {
                track: TrackId(1),
                lane: LaneId(30),
                mode: AutoMode::Write,
            }
            .into(),
            AutomationCommand::WritePass {
                track: TrackId(1),
                lane: LaneId(30),
                start: B,
                end: B * 3,
                points: vec![
                    crate::curve::Breakpoint::new(B, 0.1, Interp::Linear),
                    crate::curve::Breakpoint::new(B * 3, 0.9, Interp::Linear),
                ],
                rest: Some(0.5),
            }
            .into(),
            TakeCommand::Stash {
                track: TrackId(1),
                comp: CompId(80),
                stash: ClipId(13),
                active: ClipId(10),
            }
            .into(),
            TakeCommand::Select {
                track: TrackId(2),
                comp: CompId(22),
                take: ClipId(21),
            }
            .into(),
            TakeCommand::Delete {
                track: TrackId(2),
                take: ClipId(21),
            }
            .into(),
            TakeCommand::Shift {
                track: TrackId(2),
                comp: CompId(22),
                by: B,
            }
            .into(),
            TakeCommand::Replace {
                track: TrackId(1),
                gone: Vec::new(),
                put: vec![crate::lay::Put {
                    clip: crate::lay::AnyClip::Midi(Box::new(crate::clip::Clip::new(
                        ClipId(900),
                        B * 50,
                        B,
                    ))),
                    live: true,
                }],
            }
            .into(),
            VersionCommand::Begin {
                track: TrackId(1),
                version: VersionId(901),
                name: "first".into(),
            }
            .into(),
            VersionCommand::Insert {
                track: TrackId(2),
                version: Box::new(Version::new(VersionId(902), "second".into())),
                index: 1,
            }
            .into(),
            VersionCommand::Rename {
                track: TrackId(2),
                version: VersionId(911),
                name: "other".into(),
            }
            .into(),
            VersionCommand::Select {
                track: TrackId(2),
                version: VersionId(911),
            }
            .into(),
            VersionCommand::Remove {
                track: TrackId(2),
                version: VersionId(911),
            }
            .into(),
            MarkerCommand::Add {
                id: MarkerId(42),
                at: B * 40,
                name: "outro".into(),
            }
            .into(),
            MarkerCommand::Remove { id: MarkerId(40) }.into(),
            MarkerCommand::Move {
                id: MarkerId(41),
                at: B * 24,
            }
            .into(),
            MarkerCommand::Rename {
                id: MarkerId(41),
                name: "drop".into(),
            }
            .into(),
            TempoCommand::Set { bpm: 174.0 }.into(),
            TempoCommand::SetSegment {
                at: B * 32,
                bpm: 60.0,
            }
            .into(),
            TempoCommand::RemoveSegment { at: B * 16 }.into(),
            TempoCommand::SetRamp {
                at: MusicalTime::ZERO,
                on: true,
            }
            .into(),
            TempoCommand::SetTimeSignature {
                at: B * 8,
                numer: 3,
                denom: 4,
            }
            .into(),
            TransportCommand::SetLoop {
                start: MusicalTime::ZERO,
                end: B * 4,
            }
            .into(),
            TransportCommand::ClearLoop.into(),
            TransportCommand::SetPunch {
                start: B * 2,
                end: B * 4,
            }
            .into(),
            TransportCommand::ClearPunch.into(),
            TransportCommand::SetPunch {
                start: B,
                end: B * 3,
            }
            .into(),
            LearnCommand::SetCcBinding {
                cc: 1,
                track: TrackId(2),
                target: AutomationTarget::TrackPan,
                min: -1.0,
                max: 1.0,
            }
            .into(),
            LearnCommand::ClearCcBinding { cc: 7 }.into(),
        ]
    }

    #[test]
    fn the_edit_list_covers_every_command_kind() {
        // Without this, adding a command and forgetting to exercise it above
        // would leave its diff support untested and the failure invisible.
        use crate::command::CommandSet;
        let covered: std::collections::BTreeSet<&str> = edits()
            .iter()
            .map(|c| match c {
                Command::Track(x) => x.meta().id,
                Command::Routing(x) => x.meta().id,
                Command::Plugin(x) => x.meta().id,
                Command::Clip(x) => x.meta().id,
                Command::Note(x) => x.meta().id,
                Command::Automation(x) => x.meta().id,
                Command::Take(x) => x.meta().id,
                Command::Marker(x) => x.meta().id,
                Command::Tempo(x) => x.meta().id,
                Command::Transport(x) => x.meta().id,
                Command::Learn(x) => x.meta().id,
                Command::Harmony(x) => x.meta().id,
                Command::Tuning(x) => x.meta().id,
                Command::Mover(x) => x.meta().id,
                Command::Loop(x) => x.meta().id,
                Command::Version(x) => x.meta().id,
                Command::Words(x) => x.meta().id,
            })
            .collect();
        let missing: Vec<&str> = crate::document::registry()
            .iter()
            .map(|m| m.id)
            .filter(|id| !covered.contains(id))
            .collect();
        assert!(
            missing.is_empty(),
            "commands with no diff round-trip test: {missing:?}"
        );
    }

    #[test]
    fn a_plugin_state_chunk_survives_a_diff() {
        // The state chunk travels too, or opening a project would lose every
        // hosted plugin's patch on the client's copy.
        let mut with = Document::default();
        with.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        with.apply(PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        });
        with.capture_plugin_state(TrackId(1), PluginSlot::Instrument, Some([1, 2, 3, 4].into()));
        round_trips(&Document::default(), &with);
    }

    #[test]
    fn reordering_tracks_converges_in_one_pass() {
        let mut a = Document::default();
        for id in 1..=5 {
            a.apply(TrackCommand::Add {
                id: TrackId(id),
                kind: TrackKind::Midi,
                name: format!("t{id}"),
            });
        }
        let mut b = a.clone();
        b.tracks.reverse();
        round_trips(&a, &b);
    }
}
