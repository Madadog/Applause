//! **The headless DAW** — the document, the engine, the devices and the live
//! plugin instances, assembled into one thing that plays.
//!
//! Everything below this crate is a part: [`applause_model`] is the piece,
//! [`applause_engine`] is a graph that renders, `applause-hosts` loads plugins,
//! `applause-io` opens devices. None of them knows about the others. This crate
//! is where they meet, once, for every frontend.
//!
//! # The parts
//!
//! | | |
//! |---|---|
//! | [`Session`] | one open project: history, parks, engine, transport, recording, save/open, bounce. |
//! | [`compile`](mod@compile) | the model→engine crossing, where musical time becomes samples. A pure function. |
//! | [`plugins`] | live plugin instances, built from the document's keys and kept across recompiles. |
//! | [`catalogue`] | what this machine can host, as plain data — what a picker offers. |
//! | [`sources`] | the audio behind a clip: files, takes, and rendered warps. |
//! | [`peaks`] | what a recording looks like, summarised once for a timeline to draw. |
//! | [`midi_file`] | the document's MIDI as a Standard MIDI File, and a file's notes as tracks. |
//! | [`audio`] | the device: where the engine is parked so a callback and the session can share it. |
//! | [`preview`] | hearing a file, a loop or another project without putting it in this one. |
//! | [`library`] | which projects, samples and MIDI files are in a folder, found off-thread. |
//! | [`thumbs`] | a small picture of each, made as they come into view. |
//! | [`notes`] | a recorded performance, paired back into notes with lengths. |
//!
//! The session compiles, plays, records, saves and bounces, and it does all of
//! it the same way whether it is driving the engine itself — a bounce, a test,
//! the CLI — or has handed it to a device callback and is talking to it over a
//! ring.
//!
//! Its clients — `applause-studio`, `applause-cli` and `applause-tracker` —
//! depend on none of the engine, the plugin hosts, the scanner or the device
//! layer, and `applause-boundaries` fails the build if one starts to. What a
//! frontend needs from underneath is re-exported here ([`Config`], [`Health`],
//! [`MAX_BLOCK`], [`input_devices`], [`output_devices`], …); anything else it
//! needs is something this crate is missing, not something to reach past it
//! for.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod audio;
pub mod banks;
pub mod catalogue;
pub mod compile;
pub mod ears;
mod foretell;
pub(crate) mod interchange;
mod kept;
pub mod library;
mod loops;
mod meanwhile;
pub mod moved;
mod measure;
pub mod midi_file;
mod midi_ramps;
mod retimed;
pub mod notes;
mod on_disk;
pub mod outside;
pub mod own_tempo;
pub mod packed;
pub mod peaks;
mod performance;
pub mod plugins;
pub mod preview;
pub mod samples;
pub mod session;
pub mod shaped;
mod song;
pub mod sources;
pub mod stars;
pub mod surfaces;
pub mod take_apart;
pub mod wavetables;
pub mod thumbs;
pub mod trial;

pub use applause_dsp::even::Hand;
pub use applause_audio_file::{About, Chapter, Cover, Format as SoundFormat};
pub use audio::{
    input_devices, midi_ports, output_devices, Device, DeviceRequest, EngineCell, InputRequest,
    Player, STALL,
};
pub use catalogue::{Catalogue, Format, Offer, Skipped};
pub use compile::{
    compile, compile_again, Compile, Monitoring, Printed, RecordPlan, Resources, Warped,
};
pub use kept::Kept;
pub use peaks::{Peaks, BUCKET};
pub use plugins::{Handover, PluginPark};
pub use preview::{
    Band, BandPart, BandPlayer, Phrase, PhraseNote, Preview, Previewing, Sound, Stage, Start,
    Through,
};
pub use session::afterwards::{memory_bytes, Captured as CapturedPlaying, MEMORY_BUDGET};
pub use session::cores::{cores, suitable_cores};
pub use session::daw_project::Brought;
pub use session::lost::Lost;
/// The highest peak a file made as loud as asked is given, in dB.
pub use session::CEILING;
pub use session::{
    Audition, Beat, Block, ClipLevel, Export, Exported, Gauge, Going, Growing, Hit, HowLoud, Measured, Level, Listen, LoopAsk, LoopNow, Melody, Sung,
    LoopTake, Overheard, Part, PluginScan, Point, Progress, Recoverable, Sampled, OneSound, Saved, Session, Signal,
    TrackLevels, Tweak, Unmixed, Waveforms,
};
pub use sources::SourcePark;
/// What a recording is taken apart into, by [`Session::begin_unmix`].
pub use applause_dsp::unmix::PARTS as SONG_PARTS;
/// What a sound does over time: what [`Session::begin_hearing`] finds out.
pub use applause_dsp::follow::{Traces, BANDS as LOUDNESS_BANDS, SILENCE as TRACED_SILENCE};
pub use trial::Trial;

/// A plugin's parameters, and what kind of plugin it is, as a client sees them.
///
/// Re-exported for the same reason as [`Config`]: a frontend draws a slider per
/// parameter and needs to know a parameter's name and range to do it, and
/// [`Session::params`](session::Session::params) is where it gets them. Naming
/// the type here keeps a frontend from depending on `applause-plugin`.
pub use plugins::Offers;
pub use applause_plugin::{Out, ParamInfo, PluginKind, OUTS, Recording, TakesState, Watch, PARTS};

/// Re-exported because they are the session's own surface, not the engine's:
/// [`Config`] is what a client opens a session *at*, and [`Health`] is what it
/// reads back. Naming them here is what lets a frontend depend on this crate
/// and nothing beneath it.
pub use applause_engine::looper::{DeckNext, DeckState, LoopClock};
pub use applause_engine::Trigger;
pub use applause_engine::With as AuditionWith;
pub use applause_engine::Own as AuditionOwn;
pub use applause_engine::Tunes as AuditionTunes;
pub use applause_engine::{
    lights::Key, Config, Health, MAX_BLOCK, MAX_INPUTS, MAX_LIT, MAX_PROBES,
};

/// Turning what [`Session::heard`](session::Session::heard) hears into a
/// picture: the transform, and the spectrum a frontend draws. And the built-in
/// effects' own arithmetic, so that the curve a frontend draws is the one that
/// is heard.
pub use applause_dsp::{effects, fft, fresh, spectrum, tone};

/// The chip synthesiser's parameters, drawings, chips and sounds, and the
/// strings' and the winds' parameters, instruments, tunings and ways of
/// playing, for whatever shows them.
pub use applause_dsp::{retro, strings, winds};

/// The speech synthesiser's: its generators, voices and text, and what its mouth
/// looks like.
pub use applause_dsp::speech;
/// The curve of the two shelves at the end of a channel.
pub use applause_dsp::shelves::response as shelf_response;
/// What is sung in a recording, and a note of it.
pub use applause_dsp::tune::hand::{Heard as HeardNote, Voice};
/// The ways of singing that can be written on a note.
pub use applause_dsp::speech::ways as singing;

/// The drum machine's: its kits, its slots and their models, where each drum
/// stands, and one hit of it to draw.
pub use applause_dsp::drums;

/// The synth's, likewise: what each knob is, what can move what, and the
/// arithmetic of its waves, its filters and its envelopes.
pub use applause_dsp::synth;

/// The semi-modular synthesiser's: its jacks, knobs and sounds, and the analog
/// parts it is built from, for its face.
pub use applause_dsp::{analog, modular};

/// The spectral synthesiser's: its parameters, sources, filter curves and
/// drawings, and taking a sound apart into one.
pub use applause_dsp::spectral;

/// What the processors after those come with, and what their faces read: the FM
/// and wavetable synthesisers, the sampler, the electric piano and organ, and
/// the pitch corrector with its vocoder.
pub use applause_dsp::{another, fm, keys, machinery, sampler, shapers, shelf, tune, wavetable};

/// The SoundFont player's parameters, for whoever asks it for a preset. What is
/// in a bank is [`banks`]' to say.
pub use applause_dsp::soundfont;

/// The instrument that is outside the machine: what it is set to, and where the name
/// of its port is kept.
pub use applause_dsp::external;

/// What more than one synthesiser is made of: the wavetables, the envelopes and
/// what can move what, for the faces that draw them.
pub use applause_dsp::parts;

/// **Be the plugin scan worker, if this process was started as one.**
///
/// The first statement of every frontend's `main` — before the window, the
/// audio device, the logger, anything:
///
/// ```no_run
/// applause_session::scan_worker_hook(); // may not return
/// // … open the DAW …
/// ```
///
/// Plugins are scanned in a child process so that one crashing on load costs a
/// row in a report instead of the user's session (`applause-scan`), and the
/// child is *this program*, re-executed — same build, same hosting features,
/// same view of the disk. This line is what makes that possible; without it
/// the re-executed copy would start a second DAW, which the scanner notices
/// and complains about, but only after ten seconds of waiting for a greeting
/// that never comes.
///
/// Re-exported here because a frontend depends on this crate and on nothing
/// below it; otherwise this one line would cost every app a dependency on the
/// scanner.
///
/// The same goes for a plugin that runs in a process of its own
/// (`applause_hosts::apart`), which is this program as well.
pub fn scan_worker_hook() {
    applause_hosts::apart::child::run_if_child();
    applause_scan::worker::run_if_worker()
}

/// Plugins in processes of their own, for a frontend to show and for a test to
/// stand in for: which were chosen, what can be wrong with one, and what a
/// plugin's process is when it is not this program.
pub mod apart {
    pub use crate::session::apart::Trouble;
    #[cfg(not(target_os = "emscripten"))]
    pub use applause_hosts::apart::child::{made, run, Made, MainHalf};
    pub use applause_hosts::apart::Program;
    pub use applause_scan::apart::{hosted, Apart};
}

/// How a frontend's `main` ends once plugins may have been loaded: without
/// running their destructors, some of which crash.
pub use applause_hosts::leave;

/// Which plugin formats this build can host, by name — possibly none, which is
/// a different thing from finding none and is worth being able to say.
pub use applause_scan::formats as hostable_formats;

/// The user's hidden-plugin list. Named here because a *fixture* has to be able
/// to seal it ([`Session::set_ignored_plugins`](session::Session::set_ignored_plugins)),
/// and a test that could not would hide plugins in the developer's own copy of
/// the application.
pub use applause_scan::Ignored;

/// The scan itself, for an app that wants to point it at its own cache or its
/// own worker binary ([`Session::set_plugin_scanner`](session::Session::set_plugin_scanner)).
///
/// Named here for the same reason as [`Config`]: it is part of this crate's
/// surface, and needing it must not be a reason to depend on what is below.
pub use applause_scan::Scanner;

/// One MIDI message, as a port delivers it.
///
/// In this crate's surface because [`Session::write_midi`](Session::write_midi)
/// takes one: a frontend with notes of its own to play — an on-screen keyboard,
/// the computer keyboard, a test — needs to name the type, and naming it here
/// is what stops that being a reason to depend on anything below this crate.
pub use applause_midi::RawMidi;

/// The three plain-data types a plugin's own editor is negotiated in: where it
/// wants to live, the window it is given, and what one tick of it reported.
///
/// A frontend that opens plugin windows needs all three and must still not
/// depend on `applause-hosts`, which is why none of them holds a host type —
/// [`HostWindow`] is an X11 window id and a scale factor.
pub use applause_hosts::{GuiHome, GuiTick, HostWindow};
