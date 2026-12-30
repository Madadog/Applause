//! Input streams — and the channel-selection problem that makes them subtle.

use crate::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crate::cpal::{self, FromSample, Sample, SizedSample};
use rtrb::Producer;

use crate::error::IoError;
use crate::realtime::promote_to_realtime;

/// Which input device and channel to capture from.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct InputSel {
    /// Substring matched against device names; `None` => the default device.
    pub device: Option<String>,
    /// 0-based channel index within the device.
    pub channel: usize,
}

/// Input device names with their **maximum** channel count, for a picker.
///
/// Two things the obvious implementation gets wrong on a multichannel
/// interface (e.g. 8 inputs):
///
/// * **The channel count** must be the max across `supported_input_configs()`,
///   not `default_input_config().channels()`. The default config commonly
///   reports 2 — see [`input_config_for`] — which would cap a channel picker
///   at 1–2 and make six of the interface's inputs unreachable.
/// * **Enumeration** must use `host.devices()`, not `host.input_devices()`.
///   The latter filters by probing each device's input config and drops any
///   that momentarily fails, which can hide the very interface you are looking
///   for. Here, devices with no input capability at all fall through and are
///   skipped instead.
pub fn input_devices(host: &cpal::Host) -> Vec<(String, u16)> {
    let Ok(devices) = host.devices() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for d in devices {
        let Ok(name) = d.name() else { continue };
        let max_ch = d
            .supported_input_configs()
            .ok()
            .and_then(|cfgs| cfgs.map(|c| c.channels()).max());
        let ch = match max_ch {
            Some(c) => c,
            None => match d.default_input_config() {
                Ok(c) => c.channels(),
                Err(_) => continue, // no input capability -> output-only, skip
            },
        };
        out.push((name, ch));
    }
    out
}

/// The most input channels `device` can offer, across all its supported
/// configs — the number to open when the answer is "all of them".
///
/// The max rather than the default, for the reason [`input_devices`] gives:
/// `default_input_config()` reports 2 on JACK and on plenty of multichannel
/// ALSA devices, so trusting it makes six of an eight-input interface
/// unreachable.
pub fn input_channel_count(device: &cpal::Device) -> usize {
    let across = device
        .supported_input_configs()
        .ok()
        .and_then(|c| c.map(|c| c.channels()).max());
    match across.or_else(|| device.default_input_config().ok().map(|c| c.channels())) {
        Some(n) => n as usize,
        None => 0,
    }
}

/// The channel width `device` gives you when you *don't* name a channel — what
/// the device natively is, as opposed to the most it could be made to do.
///
/// The one to open by default. [`input_channel_count`] is the wrong number for
/// that under JACK, which advertises a 64-channel maximum because JACK will
/// create as many ports as anyone asks for; taking it literally registers 64
/// capture ports and sizes every downstream buffer for them.
pub fn input_natural_channels(device: &cpal::Device) -> usize {
    device
        .default_input_config()
        .map(|c| c.channels() as usize)
        .unwrap_or(0)
}

fn name_matches(name: &str, query: &str) -> bool {
    name.to_lowercase().contains(&query.to_lowercase())
}

/// Find an input device whose name *contains* `query`, case-insensitively —
/// for a fuzzy hint from a config file or a command line.
pub fn pick_input(host: &cpal::Host, query: &str) -> Option<cpal::Device> {
    host.input_devices()
        .ok()?
        .find(|d| d.name().map(|n| name_matches(&n, query)).unwrap_or(false))
}

/// Find the input device named **exactly** `name` — no substring match, no
/// fallback. For an explicit pick, where silently substituting the default
/// device would capture the wrong source.
pub fn pick_input_exact(host: &cpal::Host, name: &str) -> Option<cpal::Device> {
    host.input_devices()
        .ok()?
        .find(|d| d.name().map(|n| n == name).unwrap_or(false))
}

/// Pick an input config that actually **exposes** the requested `channel`.
///
/// This is the non-obvious one. `default_input_config()` reports just **2**
/// channels on JACK (cpal's hardcoded `DEFAULT_NUM_CHANNELS`), and frequently
/// on multichannel ALSA devices too. A stream built from it registers only two
/// ports, so [`build_input_on`]'s clamp folds every channel ≥ 2 onto input 2 —
/// the "all eight inputs on my interface read as input 2" bug, which looks
/// like a wiring fault rather than a software one.
///
/// Instead: take the **smallest** `supported_input_configs()` entry whose
/// channel count covers `channel` (fewest ports to register), at the device's
/// natural sample rate. Under JACK, cpal then registers `in_0..=in_channel`
/// and auto-connects them to `system:capture_1..`, so reading interleaved
/// index `channel` yields exactly the physical input the user picked.
pub fn input_config_for(
    device: &cpal::Device,
    channel: usize,
) -> Result<(cpal::StreamConfig, cpal::SampleFormat), IoError> {
    input_config_at(device, channel, None)
}

/// [`input_config_for`], but preferring a specific sample `rate` when the
/// device supports it.
///
/// For capture that has to line up with an output stream. The two are separate
/// clocks either way, but two streams at *different rates* are not a drift
/// problem, they are a pitch problem: the recording plays back at the ratio
/// between them. Nothing here resamples, so asking for the output's rate is how
/// that is avoided.
pub fn input_config_at(
    device: &cpal::Device,
    channel: usize,
    prefer: Option<u32>,
) -> Result<(cpal::StreamConfig, cpal::SampleFormat), IoError> {
    let want = (channel as u16).saturating_add(1);
    let natural = device.default_input_config().ok();
    let best = device.supported_input_configs().ok().and_then(|cfgs| {
        cfgs.filter(|c| c.channels() >= want)
            .min_by_key(|c| c.channels())
    });
    if let Some(range) = best {
        // Keep the device's natural rate if it falls in range — under JACK the
        // range is min == max == the server rate, so this is always the server
        // rate; on ALSA it avoids jumping a device to 192 k just because the
        // multichannel config permits it. Otherwise take the range's max.
        let (lo, hi) = (range.min_sample_rate(), range.max_sample_rate());
        let asked = prefer.map(cpal::SampleRate);
        let supported = match (asked, natural.as_ref().map(|n| n.sample_rate())) {
            (Some(r), _) if lo <= r && r <= hi => range.with_sample_rate(r),
            (_, Some(r)) if lo <= r && r <= hi => range.with_sample_rate(r),
            _ => range.with_max_sample_rate(),
        };
        let fmt = supported.sample_format();
        return Ok((supported.into(), fmt));
    }
    // Enumeration failed, or the device genuinely has fewer channels than asked
    // for: fall back to the default config and let the stream clamp.
    let supported = natural.ok_or_else(|| IoError::NoConfig("input".into()))?;
    let fmt = supported.sample_format();
    Ok((supported.into(), fmt))
}

/// A live input stream, plus what the consumer needs to make sense of the ring
/// it is filling.
pub struct InputStream {
    pub stream: cpal::Stream,
    /// Frames arrive interleaved with this stride. **Not** the number of
    /// channels asked for: the device decides, and a picker's "input 3" is an
    /// index into a frame of this width.
    pub channels: usize,
    /// The rate the stream is actually running.
    pub sample_rate: u32,
    pub device_name: String,
}

/// Build and start an input stream that pushes **every channel**, interleaved,
/// into `tx`.
///
/// The multichannel counterpart of [`build_input_on`], which pushes one channel
/// and so can only record mono. `reach` is the highest channel index the
/// consumer needs, and picks the config: see [`input_config_for`] for why
/// asking for the default one gets you two ports and every input folded onto
/// the second.
///
/// Interleaved and whole, rather than a selected subset, because *which*
/// channels are being recorded is a property of the arrangement — it changes
/// when a track is armed — and rebuilding the device stream for that would
/// interrupt every other track's monitoring. The consumer indexes the frame.
///
/// A full ring drops samples rather than blocking: the capture callback has the
/// same deadline as the playback one, and a recording with a hole in it beats
/// an xrun in the monitor path.
pub fn build_input_all(
    device: &cpal::Device,
    tx: Producer<f32>,
    reach: usize,
    rate: Option<u32>,
) -> Result<InputStream, IoError> {
    let (config, format) = input_config_at(device, reach, rate)?;
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate.0;
    let stream = match format {
        cpal::SampleFormat::F32 => in_stream_all::<f32>(device, &config, tx),
        cpal::SampleFormat::I16 => in_stream_all::<i16>(device, &config, tx),
        cpal::SampleFormat::U16 => in_stream_all::<u16>(device, &config, tx),
        other => return Err(IoError::UnsupportedFormat(other)),
    }?;
    let device_name = device.name().unwrap_or_else(|_| "<unknown>".into());
    Ok(InputStream {
        stream,
        channels,
        sample_rate,
        device_name,
    })
}

fn in_stream_all<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut tx: Producer<f32>,
) -> Result<cpal::Stream, IoError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut prio_set = false;
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            if !prio_set {
                prio_set = true;
                promote_to_realtime();
            }
            for &s in data {
                let _ = tx.push(f32::from_sample(s));
            }
        },
        |err| crate::report_trouble("input", err),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

/// Build and start an input stream on `device`, pushing `channel`'s samples
/// into `tx` as `f32`.
pub fn build_input_on(
    device: &cpal::Device,
    tx: Producer<f32>,
    channel: usize,
) -> Result<cpal::Stream, IoError> {
    let (config, format) = input_config_for(device, channel)?;
    match format {
        cpal::SampleFormat::F32 => in_stream::<f32>(device, &config, tx, channel),
        cpal::SampleFormat::I16 => in_stream::<i16>(device, &config, tx, channel),
        cpal::SampleFormat::U16 => in_stream::<u16>(device, &config, tx, channel),
        other => Err(IoError::UnsupportedFormat(other)),
    }
}

/// Build an input stream from a [`InputSel`]: a named device (fuzzy, falling
/// back to the default) or the default device.
///
/// `Ok(None)` means the host has no input device at all — a normal state on a
/// playback-only machine, not an error.
pub fn build_input(
    host: &cpal::Host,
    tx: Producer<f32>,
    sel: &InputSel,
) -> Result<Option<cpal::Stream>, IoError> {
    let device = match &sel.device {
        Some(query) => pick_input(host, query)
            .or_else(|| host.default_input_device())
            .ok_or_else(|| IoError::NoDevice(format!("no input device matching {query:?}")))?,
        None => match host.default_input_device() {
            Some(d) => d,
            None => return Ok(None),
        },
    };
    if let Ok(name) = device.name() {
        eprintln!("input: {name}, channel {}", sel.channel + 1);
    }
    Ok(Some(build_input_on(&device, tx, sel.channel)?))
}

fn in_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut tx: Producer<f32>,
    channel: usize,
) -> Result<cpal::Stream, IoError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let idx = channel.min(channels.saturating_sub(1));
    let mut prio_set = false;
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            if !prio_set {
                prio_set = true;
                promote_to_realtime();
            }
            for frame in data.chunks(channels) {
                let s = frame.get(idx).copied().unwrap_or(frame[0]);
                // Drop on a full ring: a momentary backlog must never block the
                // audio callback.
                let _ = tx.push(f32::from_sample(s));
            }
        },
        |err| crate::report_trouble("input", err),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_name_matching_is_case_insensitive_substring() {
        assert!(name_matches("Scarlett 2i2", "scarlett"));
        assert!(name_matches("Behringer UMC1820", "1820"));
        assert!(!name_matches("Built-in Microphone", "2i2"));
    }
}
