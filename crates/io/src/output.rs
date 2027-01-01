//! Output streams: device selection, rate/buffer negotiation, and the callback.

use crate::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crate::cpal::{self, FromSample, SizedSample};

use crate::error::IoError;
use crate::realtime::promote_to_realtime;

/// cpal's ALSA backend sets the hardware **period** to `buffer / 4` for a
/// `BufferSize::Fixed(buffer)` — four periods per buffer. The *period* is the
/// actual callback granularity, and it is what every DAW (Ardour, etc)
/// calls "buffer size" in its settings.
///
/// So a picker that shows the user "256" must request a cpal buffer of
/// `256 * 4`. Requesting `Fixed(256)` directly yields 64-frame callbacks — a
/// quarter of what the user asked for — and underruns. Use [`period_to_buffer`]
/// and [`period_frames`] rather than doing this arithmetic at call sites.
pub const PERIODS_PER_BUFFER: u32 = 4;

/// Sample rates a picker offers, filtered by what the device actually supports,
/// so the UI shows discrete choices rather than a raw `min..max` band.
const STANDARD_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// A live output stream, plus everything needed to rebuild it on a device,
/// rate, or buffer change.
pub struct OutputStream {
    pub stream: cpal::Stream,
    pub device: cpal::Device,
    pub config: cpal::StreamConfig,
    pub format: cpal::SampleFormat,
    /// The rate the stream is **actually** running — not necessarily the one
    /// requested; see [`resolve_output_rate`].
    pub sample_rate: u32,
    pub device_name: String,
}

/// Output device names, for a picker.
pub fn output_devices(host: &cpal::Host) -> Vec<String> {
    host.output_devices()
        .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

/// Find the output device named **exactly** `name`. No fallback — the caller
/// decides what to do when a picked device has vanished, because silently
/// substituting the default is how you end up monitoring the wrong interface.
pub fn pick_output(host: &cpal::Host, name: &str) -> Option<cpal::Device> {
    host.output_devices()
        .ok()
        .and_then(|mut devs| devs.find(|d| d.name().map(|n| n == name).unwrap_or(false)))
}

/// Whether `device` accepts `rate` — tested against its supported config
/// ranges, since ALSA reports either discrete rates or a contiguous band.
pub fn output_rate_supported(device: &cpal::Device, rate: u32) -> bool {
    device
        .supported_output_configs()
        .map(|it| {
            it.into_iter()
                .any(|r| r.min_sample_rate().0 <= rate && rate <= r.max_sample_rate().0)
        })
        .unwrap_or(false)
}

/// The rate `device` will **actually** run for a requested `want`: `want` if
/// supported, else the device's default.
///
/// Call this before building when anything downstream is fixed at a rate on
/// activation — a hosted plugin, say — so it can be set up at the real rate
/// rather than the hoped-for one. A stream at 48 k driving a plugin activated
/// at 96 k is a bug that only shows up as everything being the wrong pitch.
pub fn resolve_output_rate(device: &cpal::Device, want: u32) -> u32 {
    if output_rate_supported(device, want) {
        want
    } else {
        device
            .default_output_config()
            .map(|c| c.sample_rate().0)
            .unwrap_or(want)
    }
}

/// Standard sample rates this device supports, for a picker.
pub fn output_sample_rates(device: &cpal::Device) -> Vec<u32> {
    STANDARD_RATES
        .iter()
        .copied()
        .filter(|&r| output_rate_supported(device, r))
        .collect()
}

/// Turn a user-facing **period** (frames per callback) into the cpal buffer
/// size to request, clamped into the device's supported range. See
/// [`PERIODS_PER_BUFFER`] for why these are not the same number.
pub fn period_to_buffer(device: &cpal::Device, period: u32) -> cpal::BufferSize {
    let want = period.saturating_mul(PERIODS_PER_BUFFER);
    let clamped = match device
        .default_output_config()
        .ok()
        .map(|c| *c.buffer_size())
    {
        Some(cpal::SupportedBufferSize::Range { min, max }) => want.clamp(min, max),
        _ => want,
    };
    cpal::BufferSize::Fixed(clamped)
}

/// The **period** (callback granularity) a built config corresponds to, or
/// `None` for host default. The inverse of [`period_to_buffer`].
pub fn period_frames(config: &cpal::StreamConfig) -> Option<u32> {
    match config.buffer_size {
        cpal::BufferSize::Fixed(n) => Some(n / PERIODS_PER_BUFFER),
        cpal::BufferSize::Default => None,
    }
}

/// The device's supported **period** range in frames — its total-buffer range
/// divided by [`PERIODS_PER_BUFFER`], since the period is what a picker selects.
pub fn output_period_range(device: &cpal::Device) -> Option<(u32, u32)> {
    device
        .default_output_config()
        .ok()
        .and_then(|cfg| match *cfg.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                let (lo, hi) = (min / PERIODS_PER_BUFFER, max / PERIODS_PER_BUFFER);
                Some((lo.max(1), hi.max(lo + 1)))
            }
            cpal::SupportedBufferSize::Unknown => None,
        })
}

/// How many channels to open: the fewest the device has that are as many as are wanted, or
/// failing that the most.
fn output_width(
    device: &cpal::Device,
    usual: u16,
    format: cpal::SampleFormat,
    rate: u32,
    wide: usize,
) -> u16 {
    if wide <= usize::from(usual) {
        return usual;
    }
    let configs = device.supported_output_configs();
    let there = configs.into_iter().flatten().filter(|c| {
        let rates = c.min_sample_rate().0..=c.max_sample_rate().0;
        c.sample_format() == format && rates.contains(&rate)
    });
    enough(there.map(|c| c.channels()), usual, wide)
}

fn enough(there: impl Iterator<Item = u16>, usual: u16, wide: usize) -> u16 {
    there.fold(usual, |best, n| {
        let (was, is) = (usize::from(best) >= wide, usize::from(n) >= wide);
        match (was, is) {
            (false, _) => best.max(n),
            (true, true) => best.min(n),
            (true, false) => best,
        }
    })
}

/// Build and start an output stream on `device`.
///
/// `sr` `None` takes the device's default rate; a requested rate the device
/// can't do falls back to the default (see [`resolve_output_rate`]).
///
/// `make_render` is handed the rate the stream will **actually** run, *before*
/// the stream exists, and returns the render callback. That ordering is the
/// point of the signature: whatever your callback drives gets configured for
/// the real rate with no window in which a callback could fire first.
///
/// The render callback receives an interleaved `&mut [f32]` and the channel
/// count. Sample-format conversion, the scratch buffer, and realtime promotion
/// are handled here.
///
/// It has as many channels as the device has by default, or `wide` if that is more and the
/// device can; where it cannot, as many more as it can.
pub fn build_output_on<F>(
    device: cpal::Device,
    sr: Option<u32>,
    buffer: cpal::BufferSize,
    wide: usize,
    make_render: impl FnOnce(u32) -> F,
) -> Result<OutputStream, IoError>
where
    F: FnMut(&mut [f32], usize) + Send + 'static,
{
    let default = device.default_output_config()?;
    let format = default.sample_format();
    let rate = match sr {
        Some(want) if output_rate_supported(&device, want) => want,
        Some(want) => {
            eprintln!("output device does not support {want} Hz; using its default");
            default.sample_rate().0
        }
        None => default.sample_rate().0,
    };
    let channels = output_width(&device, default.channels(), format, rate, wide);
    let config = cpal::StreamConfig {
        channels,
        sample_rate: cpal::SampleRate(rate),
        buffer_size: buffer,
    };

    let render = make_render(rate);
    let stream = match format {
        cpal::SampleFormat::F32 => out_stream::<f32, F>(&device, &config, render)?,
        cpal::SampleFormat::I16 => out_stream::<i16, F>(&device, &config, render)?,
        cpal::SampleFormat::U16 => out_stream::<u16, F>(&device, &config, render)?,
        other => return Err(IoError::UnsupportedFormat(other)),
    };
    let device_name = device.name().unwrap_or_else(|_| "<unknown>".into());
    Ok(OutputStream {
        stream,
        device,
        config,
        format,
        sample_rate: rate,
        device_name,
    })
}

/// Build an output stream on a named device, or the host default when `name`
/// is `None`. The convenience entry; [`build_output_on`] is the one to use when
/// you already hold a device and want to rebuild on it.
pub fn build_output<F>(
    host: &cpal::Host,
    name: Option<&str>,
    sr: Option<u32>,
    make_render: impl FnOnce(u32) -> F,
) -> Result<OutputStream, IoError>
where
    F: FnMut(&mut [f32], usize) + Send + 'static,
{
    let device = match name {
        Some(n) => pick_output(host, n)
            .ok_or_else(|| IoError::NoDevice(format!("output device {n:?} not found")))?,
        None => host
            .default_output_device()
            .ok_or_else(|| IoError::NoDevice("no default output device".into()))?,
    };
    build_output_on(device, sr, cpal::BufferSize::Default, 2, make_render)
}

/// One typed output stream. The scratch buffer is sized up front so the steady
/// state never allocates in the callback.
fn out_stream<T, F>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut render: F,
) -> Result<cpal::Stream, IoError>
where
    T: SizedSample + FromSample<f32>,
    F: FnMut(&mut [f32], usize) + Send + 'static,
{
    let channels = config.channels as usize;
    // Pre-size generously: for `Fixed(n)` cpal hands us `n / PERIODS_PER_BUFFER`
    // frames per callback, so `n` frames' worth is 4x headroom; the `Default`
    // case picks a size no sane host will exceed. The `resize` below stays as a
    // correctness net, but it must not be what happens on every stream's first
    // callback — that is an allocation on the audio thread.
    let preallocate = match config.buffer_size {
        cpal::BufferSize::Fixed(n) => n as usize,
        cpal::BufferSize::Default => 8192,
    } * channels;
    let mut scratch: Vec<f32> = vec![0.0; preallocate];
    let mut prio_set = false;

    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            // Put this (audio) thread on the realtime scheduler the first time it
            // runs — cpal doesn't, so it would otherwise be preempted and underrun.
            if !prio_set {
                prio_set = true;
                promote_to_realtime();
            }
            if scratch.len() < data.len() {
                scratch.resize(data.len(), 0.0);
            }
            let s = &mut scratch[..data.len()];
            render(s, channels);
            for (o, &v) in data.iter_mut().zip(s.iter()) {
                *o = T::from_sample(v);
            }
        },
        |err| crate::report_trouble("output", err),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_few_channels_as_are_enough_and_otherwise_all() {
        let of = |there: &[u16], wide| enough(there.iter().copied(), 2, wide);
        assert_eq!(of(&[1, 2, 10, 4, 64], 4), 4);
        assert_eq!(of(&[64, 10, 2], 6), 10);
        assert_eq!(of(&[2, 6, 4], 8), 6);
        assert_eq!(of(&[1, 2], 4), 2);
        assert_eq!(of(&[], 4), 2);
    }

    /// The period/buffer conversion is the whole point of [`PERIODS_PER_BUFFER`],
    /// and getting it backwards is silent (you just underrun), so pin the
    /// round-trip.
    #[test]
    fn period_and_buffer_round_trip() {
        let cfg = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(48_000),
            buffer_size: cpal::BufferSize::Fixed(256 * PERIODS_PER_BUFFER),
        };
        assert_eq!(
            period_frames(&cfg),
            Some(256),
            "a picker's 256 must read back as 256"
        );
    }

    #[test]
    fn host_default_buffer_has_no_period() {
        let cfg = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(48_000),
            buffer_size: cpal::BufferSize::Default,
        };
        assert_eq!(period_frames(&cfg), None);
    }
}
