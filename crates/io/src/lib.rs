//! **Audio and MIDI devices on Linux, with the sharp edges already filed off.**
//!
//! `cpal` and `midir` get you a stream. Getting a stream that a *pro audio*
//! user recognises as correct takes a pile of platform knowledge that isn't in
//! either crate's docs, and that this one exists to hold:
//!
//! * **JACK first, ALSA as the fallback** ([`pick_host`]). PipeWire *owns* a
//!   modern Linux desktop's interfaces, so raw ALSA enumeration simply cannot
//!   see a UMC1820. Going in through pipewire-jack is the path Ardour takes.
//! * **Realtime scheduling** ([`promote_to_realtime`]). cpal's ALSA backend
//!   leaves its callback thread at normal priority, where a compositor or a
//!   game engine's renderer will preempt it and you will underrun at small
//!   buffers. Nothing else will do this for you.
//! * **A period is not a buffer** ([`PERIODS_PER_BUFFER`]). ALSA runs a
//!   4-period ring, and the callback granularity every DAW calls "buffer size"
//!   is one *period*. Ask cpal for `Fixed(512)` and you get 128-frame
//!   callbacks — a quarter of what the user picked, and underruns.
//! * **Input devices under-report their channels** ([`input_config_for`]).
//!   `default_input_config()` says 2 channels on JACK (cpal's hardcoded
//!   default) and often on multichannel ALSA devices too, so a stream built
//!   from it registers 2 ports and every channel ≥ 2 folds onto input 2. The
//!   fix is to search `supported_input_configs()` for the smallest config that
//!   actually exposes the channel you asked for.
//! * **…and over-report them, one function away** ([`input_channel_count`] vs
//!   [`input_natural_channels`]). The *maximum* across supported configs is 64
//!   under JACK, which will create as many ports as anyone asks for. It is the
//!   right number for a picker ("what could this offer?") and the wrong one for
//!   a default ("what is this?"), and telling the two apart is the whole
//!   difference between opening a stereo pair and opening 64 capture ports.
//!
//! # Shape
//!
//! Streams take a **closure**, not an engine: [`build_output`] hands your
//! callback an interleaved `&mut [f32]` and a channel count, and this crate
//! deals with sample-format conversion, the scratch buffer, and RT promotion.
//! Whatever owns your DSP state, and whatever unsafe it takes to rebind that
//! state across a device change, stays yours.
//!
//! ```no_run
//! # fn main() -> Result<(), applause_io::IoError> {
//! let host = applause_io::pick_host();
//! let out = applause_io::build_output(&host, None, None, |rate| {
//!     // Called with the rate the stream will *actually* run, before it
//!     // exists — set your engine up here, then return the render callback.
//!     let mut phase = 0.0f32;
//!     let step = 440.0 / rate as f32;
//!     move |buf: &mut [f32], channels: usize| {
//!         for frame in buf.chunks_mut(channels) {
//!             phase = (phase + step).fract();
//!             frame.fill((phase * std::f32::consts::TAU).sin() * 0.1);
//!         }
//!     }
//! })?;
//! println!("running at {} Hz on {}", out.sample_rate, out.device_name);
//! # Ok(())
//! # }
//! ```
//!
//! # Platform
//!
//! Linux is what's exercised; the JACK preference and RT promotion are
//! `cfg`-gated and compile away elsewhere, leaving plain cpal behaviour. In a
//! browser the devices are Web Audio's and Web MIDI's, by the same names (`web`).

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

// Re-exported so a consumer can name a `Stream`, a `Device`, or a `BufferSize`
// without taking a direct cpal dependency (and risking a version skew with the
// one these streams were built by).
#[cfg(not(target_os = "emscripten"))]
pub use cpal;
#[cfg(not(target_os = "emscripten"))]
use midir;
#[cfg(target_os = "emscripten")]
pub use web::cpal;
#[cfg(target_os = "emscripten")]
use web::midir;

mod error;
mod input;
pub mod midi;
mod output;
mod ports;
mod realtime;
#[cfg(target_os = "emscripten")]
mod web;

pub use error::IoError;
pub use input::{
    build_input, build_input_all, build_input_on, input_channel_count, input_config_at,
    input_config_for, input_devices, input_natural_channels, pick_input, pick_input_exact,
    InputSel, InputStream,
};
pub use output::{
    build_output, build_output_on, output_devices, output_period_range, output_rate_supported,
    output_sample_rates, period_frames, period_to_buffer, pick_output, resolve_output_rate,
    OutputStream, PERIODS_PER_BUFFER,
};
pub use ports::{capture_ports, socket_names};
pub use realtime::promote_to_realtime;

#[cfg(target_os = "linux")]
use crate::cpal::traits::{DeviceTrait, HostTrait};

/// What the streams' error callbacks said and nobody has read yet.
static TROUBLE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A stream's error callback has this to say. Printed as it always was, and
/// kept for [`take_trouble`]: a device that has gone away says so here and
/// nowhere else. Not the audio callback's to call — cpal runs these on a
/// thread of its own.
pub fn report_trouble(stream: &str, err: impl std::fmt::Display) {
    let line = format!("{stream} stream error: {err}");
    eprintln!("{line}");
    if let Ok(mut all) = TROUBLE.lock() {
        // A backend that repeats itself forever fills nothing up.
        if all.len() < 32 {
            all.push(line);
        }
    }
}

/// Everything the streams have complained of since this was last asked.
pub fn take_trouble() -> Vec<String> {
    TROUBLE.lock().map(|mut all| std::mem::take(&mut *all)).unwrap_or_default()
}

/// Choose the audio host. On Linux, prefer **JACK** — which PipeWire provides
/// via pipewire-jack — when a server is actually reachable: it surfaces pro
/// interfaces (a UMC1820 etc.) that raw ALSA enumeration can't see, because
/// PipeWire *owns* the device, and it lets PipeWire manage buffering and RT.
/// Falls back to the default host (ALSA) if no server is up, or if
/// `APPLAUSE_FORCE_ALSA` is set.
pub fn pick_host() -> cpal::Host {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPLAUSE_FORCE_ALSA").is_none() {
            if let Ok(jack) = cpal::host_from_id(cpal::HostId::Jack) {
                // Probe: querying a device's config connects to the JACK/PipeWire
                // server; `Err`/`None` means no server is up — don't commit to JACK.
                let reachable = jack
                    .default_output_device()
                    .and_then(|d| d.default_output_config().ok())
                    .is_some();
                if reachable {
                    eprintln!("audio backend: JACK (PipeWire) — pro interfaces appear here");
                    return jack;
                }
            }
        }
    }
    #[cfg(not(target_os = "emscripten"))]
    eprintln!("audio backend: default (ALSA)");
    cpal::default_host()
}
