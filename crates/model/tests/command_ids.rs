//! **The command ids are a format.**
//!
//! Keymaps, scripts, saved preferences and any future wire protocol name a
//! command by its dotted id. Renaming one silently breaks every one of those,
//! and the breakage shows up as "my shortcut stopped working" rather than as a
//! compile error — so the full list is pinned here, per domain, and changing it
//! means changing this file on purpose.
//!
//! Adding a command is a one-line addition below. *Renaming* one should
//! normally be done with `#[cmd(id = "…")]` pinning the old id instead, which
//! keeps the id stable while the variant is free to be renamed.

use applause_model::automation::AutomationCommand;
use applause_model::clip::ClipCommand;
use applause_model::harmony::HarmonyCommand;
use applause_model::movers::MoverCommand;
use applause_model::tuning::TuningCommand;
use applause_model::words::WordsCommand;
use applause_model::learn::LearnCommand;
use applause_model::looper::LoopCommand;
use applause_model::marker::MarkerCommand;
use applause_model::note::NoteCommand;
use applause_model::plugin::PluginCommand;
use applause_model::prefs::PrefsCommand;
use applause_model::routing::RoutingCommand;
use applause_model::takes::TakeCommand;
use applause_model::tempo::TempoCommand;
use applause_model::track::TrackCommand;
use applause_model::transport::{TransientCommand, TransportCommand};
use applause_model::versions::VersionCommand;
use applause_model::{check_ids, registry, CommandSet};

#[test]
fn track_ids() {
    check_ids::<TrackCommand>(&[
        "track.add",
        "track.remove",
        "track.insert",
        "track.rename",
        "track.reorder",
        "track.set-colour",
        "track.set-harmony-use",
        "track.set-tuned",
        // The drums of a kit that are not heard.
        "track.set-hushed",
        "track.set-drums",
        "track.set-kind",
        "track.set-gain",
        "track.set-input-trim",
        "track.set-polarity",
        "track.set-pan",
        "track.set-width",
        "track.set-shelf",
        "track.set-shelf-frequency",
        "track.set-mute",
        "track.set-solo",
        "track.set-solo-isolate",
        "track.set-reference",
        "track.set-outputs",
        "track.set-arm",
        "track.assign-vca",
        "track.clear-vca",
    ]);
}

#[test]
fn routing_ids() {
    check_ids::<RoutingCommand>(&[
        "routing.set-route",
        "routing.set-hears",
        "routing.add-send",
        "routing.set-send-level",
        "routing.set-send-pre",
        "routing.remove-send",
        "routing.set-master-gain",
        "routing.set-master-pan",
        "routing.set-master-mute",
        "routing.set-pan-law",
        "routing.set-solo-mode",
        "routing.save-scene",
        "routing.delete-scene",
        "routing.rename-scene",
        "routing.recall-scene",
        "routing.swap-mix",
        "routing.drop-other-mix",
    ]);
}

#[test]
fn plugin_ids() {
    check_ids::<PluginCommand>(&[
        "plugin.insert",
        "plugin.remove",
        "plugin.set-param",
        "plugin.set-bypass",
        "plugin.set-sidechain",
        "plugin.clear-sidechain",
        "plugin.set-oversampling",
        "plugin.set-patch",
        "plugin.set-soundfont",
        "plugin.move-fx",
        "plugin.place-fx",
    ]);
}

#[test]
fn clip_ids() {
    check_ids::<ClipCommand>(&[
        "clip.add-midi",
        "clip.add-audio",
        "clip.remove",
        "clip.move",
        "clip.resize",
        "clip.set-muted",
        "clip.set-name",
        "clip.set-recipe",
            "clip.set-link",
        "clip.set-audio-source",
        "clip.set-audio-offset",
        "clip.set-audio-mix",
        "clip.set-audio-warp",
        "clip.set-audio-reverse",
        "clip.set-audio-soft",
        "clip.set-audio-stretch-algo",
        "clip.set-audio-resampling",
        "clip.set-audio-timing",
        "clip.set-audio-levels",
        "clip.set-resampling",
    ]);
}

#[test]
fn note_ids() {
    check_ids::<NoteCommand>(&[
        "note.add",
        "note.remove",
        "note.move",
        "note.resize",
        "note.set-velocity",
        "note.set-expression",
        "note.set-mark",
        "note.set-muted",
        "note.set-phrase",
        "note.set-channel",
        "note.set-release",
        "note.set-tune",
        // The string it is fingered on in tablature.
        "note.set-string",
    ]);
}

#[test]
fn automation_ids() {
    check_ids::<AutomationCommand>(&[
        "automation.add-lane",
        "automation.remove-lane",
        // The four clip verbs went with automation clips, in format version 2.
        "automation.set-point",
        "automation.move-point",
        "automation.remove-point",
        "automation.set-lane-mode",
        "automation.set-lane-bypass",
        "automation.set-move",
        "automation.replace",
        "automation.write-pass",
    ]);
}

#[test]
fn take_ids() {
    check_ids::<TakeCommand>(&["take.stash", "take.select", "take.delete", "take.shift", "take.replace"]);
}

#[test]
fn marker_ids() {
    check_ids::<MarkerCommand>(&[
        "marker.add",
        "marker.remove",
        "marker.move",
        "marker.rename",
    ]);
}

#[test]
fn tempo_ids() {
    check_ids::<TempoCommand>(&[
        "tempo.set",
        "tempo.set-segment",
        "tempo.remove-segment",
        "tempo.set-ramp",
        "tempo.set-time-signature",
    ]);
}

#[test]
fn transport_ids() {
    check_ids::<TransportCommand>(&[
        "transport.set-loop",
        "transport.clear-loop",
        "transport.set-punch",
        "transport.clear-punch",
    ]);
}

#[test]
fn learn_ids() {
    check_ids::<LearnCommand>(&["learn.set-cc-binding", "learn.clear-cc-binding"]);
}

#[test]
fn transient_ids() {
    // Not in `registry()` — these change transient state, not the document.
    check_ids::<TransientCommand>(&[
        "live.play",
        "live.stop",
        "live.locate",
        "live.set-recording",
    ]);
}

#[test]
fn prefs_ids() {
    // Also outside `registry()`: preferences are the third state class.
    check_ids::<PrefsCommand>(&[
        "prefs.set-metronome",
        "prefs.set-count-in",
        "prefs.set-monitor-mono",
        "prefs.set-monitor-dim",
        "prefs.set-monitor-reference",
        "prefs.set-click-in-phones",
        "prefs.set-monitor-mute",
        "prefs.set-snap",
        "prefs.set-snap-on",
        // The quantize size, separate from the drag grid. A project saved
        // without it gets the default.
        "prefs.set-quantize",
        "prefs.set-quantize-on",
        "prefs.set-snap-follows",
        "prefs.set-quantize-follows",
        "prefs.set-grids-linked",
        // Where the playhead goes when the transport stops.
        "prefs.set-on-stop",
        // The key the piano roll shows.
        "prefs.set-scale",
        "prefs.set-audio-preview",
        "prefs.set-looper",
        "prefs.set-lanes-follow",
        // What a recording becomes over what is there already.
        "prefs.set-passes",
        "prefs.set-quantize-recorded",
        "prefs.set-record-stays",
        "prefs.set-sections-at-bar",
        "prefs.set-metronome-level",
        "prefs.set-folded",
        // The clef, the tablature and the place in the score of a track.
        "prefs.set-staff",
    ]);
}

#[test]
fn harmony_ids() {
    check_ids::<HarmonyCommand>(&[
        "harmony.pin-chord",
        "harmony.unpin-chords",
        "harmony.pin-key",
        "harmony.unpin-keys",
    ]);
}

#[test]
fn looper_ids() {
    check_ids::<LoopCommand>(&[
        "looper.put",
        "looper.remove",
        "looper.move",
        "looper.add-layer",
        "looper.set-gain",
    ]);
    check_ids::<VersionCommand>(&[
        "version.begin",
        "version.insert",
        "version.select",
        "version.rename",
        "version.remove",
    ]);
}

#[test]
fn the_document_registry_is_exactly_the_document_domains() {
    // Catches a domain wired into `Command` but dropped from the dispatch table
    // (or the reverse) — the registry is generated from the same list.
    let expected: usize = TrackCommand::all().len()
        + RoutingCommand::all().len()
        + PluginCommand::all().len()
        + ClipCommand::all().len()
        + NoteCommand::all().len()
        + AutomationCommand::all().len()
        + TakeCommand::all().len()
        + MarkerCommand::all().len()
        + TempoCommand::all().len()
        + TransportCommand::all().len()
        + LearnCommand::all().len()
        + HarmonyCommand::all().len()
        + TuningCommand::all().len()
        + LoopCommand::all().len()
        + VersionCommand::all().len()
        + MoverCommand::all().len()
        + WordsCommand::all().len();
    assert_eq!(registry().len(), expected);
}

#[test]
fn every_command_has_a_title_and_a_domain_prefixed_id() {
    for m in registry() {
        assert!(!m.title.is_empty(), "{} has no title", m.id);
        assert!(
            m.id.contains('.') && !m.id.starts_with('.') && !m.id.ends_with('.'),
            "{} is not a domain-prefixed id",
            m.id
        );
        assert_eq!(m.id, m.id.to_lowercase(), "{} is not lower-case", m.id);
    }
}

#[test]
fn tuning_ids() {
    check_ids::<TuningCommand>(&["tuning.set"]);
}

#[test]
fn words_ids() {
    check_ids::<WordsCommand>(&["words.set"]);
}

#[test]
fn mover_ids() {
    check_ids::<MoverCommand>(&[
        "movers.add",
        "movers.remove",
        "movers.rename",
        "movers.set-value",
        "movers.set-kind",
    ]);
}
