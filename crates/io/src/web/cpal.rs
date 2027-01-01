//! What this crate and the session use of `cpal`, by its names, on Web Audio.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use dasp_sample::{FromSample, Sample};

use super::{wait, Ring};

/// Frames to a callback unless one is asked for.
const PERIOD: u32 = 512;
/// How many of them are kept waiting for the browser. What a late one hides
/// behind, and what everything is heard late by.
const AHEAD: u32 = 3;
/// The least that is kept waiting: the browser takes 128 at a time, and may do
/// so for several times that in one go.
const LEAST: u32 = 1024;
/// Web Audio's own limits.
const RATES: (u32, u32) = (8_000, 96_000);
const CHANNELS: u16 = 2;
/// With nothing taken for this long nobody is listening: a page makes no sound
/// until it has been clicked on.
const DEAF: Duration = Duration::from_millis(250);

const SPEAKERS: &str = "Browser audio";
const MICROPHONE: &str = "Microphone";

extern "C" {
    fn applause_audio_rate() -> u32;
    fn applause_audio_open(ring: *const Ring, rate: u32) -> u32;
    fn applause_microphone_there() -> bool;
    fn applause_microphone_open(
        ring: *const Ring,
        rate: u32,
        trouble: extern "C" fn(*const std::ffi::c_char),
    ) -> u32;
    fn applause_audio_close(stream: u32);
}

extern "C" fn trouble(why: *const std::ffi::c_char) {
    // SAFETY: a string of `devices.js`'s, there until this returns.
    let why = unsafe { std::ffi::CStr::from_ptr(why) };
    crate::report_trouble("input", why.to_string_lossy());
}

macro_rules! errors {
    ($($name:ident)*) => {$(
        #[derive(Debug)]
        pub struct $name(String);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}
errors!(DefaultStreamConfigError SupportedStreamConfigsError DevicesError
    DeviceNameError BuildStreamError PlayStreamError StreamError);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleFormat {
    F32,
    I16,
    U16,
    /// None that a browser has. It is matched for.
    Other,
}

/// With a way to and from what the browser takes, which is always `f32`.
pub trait SizedSample: Sample + Send + 'static {
    fn given(sample: f32) -> Self;
    fn taken(self) -> f32;
}

macro_rules! sized {
    ($($kind:ty)*) => {$(
        impl SizedSample for $kind {
            fn given(sample: f32) -> Self {
                Self::from_sample(sample)
            }
            fn taken(self) -> f32 {
                f32::from_sample(self)
            }
        }
    )*};
}
sized!(f32 i16 u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SampleRate(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferSize {
    Default,
    Fixed(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupportedBufferSize {
    Range { min: u32, max: u32 },
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamConfig {
    pub channels: u16,
    pub sample_rate: SampleRate,
    pub buffer_size: BufferSize,
}

#[derive(Clone, Copy, Debug)]
pub struct SupportedStreamConfig {
    rate: SampleRate,
    buffer: SupportedBufferSize,
}

impl SupportedStreamConfig {
    pub fn channels(&self) -> u16 {
        CHANNELS
    }
    pub fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    pub fn sample_format(&self) -> SampleFormat {
        SampleFormat::F32
    }
    pub fn buffer_size(&self) -> &SupportedBufferSize {
        &self.buffer
    }
}

impl From<SupportedStreamConfig> for StreamConfig {
    fn from(it: SupportedStreamConfig) -> Self {
        Self {
            channels: CHANNELS,
            sample_rate: it.rate,
            buffer_size: BufferSize::Default,
        }
    }
}

/// Any rate there is, in stereo.
pub struct SupportedStreamConfigRange;

impl SupportedStreamConfigRange {
    pub fn channels(&self) -> u16 {
        CHANNELS
    }
    pub fn sample_format(&self) -> SampleFormat {
        SampleFormat::F32
    }
    pub fn min_sample_rate(&self) -> SampleRate {
        SampleRate(RATES.0)
    }
    pub fn max_sample_rate(&self) -> SampleRate {
        SampleRate(RATES.1)
    }
    pub fn with_sample_rate(self, rate: SampleRate) -> SupportedStreamConfig {
        SupportedStreamConfig {
            rate,
            buffer: PERIODS,
        }
    }
    pub fn with_max_sample_rate(self) -> SupportedStreamConfig {
        let most = self.max_sample_rate();
        self.with_sample_rate(most)
    }
}

/// From the browser's own 128 frames up, in what this crate calls a buffer.
const PERIODS: SupportedBufferSize = SupportedBufferSize::Range {
    min: 128 * crate::PERIODS_PER_BUFFER,
    max: 4096 * crate::PERIODS_PER_BUFFER,
};

pub struct Host;

pub fn default_host() -> Host {
    Host
}

impl Host {
    pub fn id(&self) -> HostId {
        HostId
    }
}

pub struct HostId;

impl HostId {
    pub fn name(&self) -> &'static str {
        "Web Audio"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Speakers,
    Microphone,
}

fn microphone() -> Option<Device> {
    // SAFETY: asks, and touches nothing.
    unsafe { applause_microphone_there() }.then_some(Device::Microphone)
}

pub mod traits {
    use super::*;

    pub trait HostTrait {
        fn devices(&self) -> Result<std::vec::IntoIter<Device>, DevicesError>;
        fn output_devices(&self) -> Result<std::vec::IntoIter<Device>, DevicesError>;
        fn input_devices(&self) -> Result<std::vec::IntoIter<Device>, DevicesError>;
        fn default_output_device(&self) -> Option<Device>;
        fn default_input_device(&self) -> Option<Device>;
    }

    impl HostTrait for Host {
        fn devices(&self) -> Result<std::vec::IntoIter<Device>, DevicesError> {
            let all = [Device::Speakers].into_iter().chain(microphone());
            Ok(all.collect::<Vec<_>>().into_iter())
        }
        fn output_devices(&self) -> Result<std::vec::IntoIter<Device>, DevicesError> {
            Ok(vec![Device::Speakers].into_iter())
        }
        fn input_devices(&self) -> Result<std::vec::IntoIter<Device>, DevicesError> {
            Ok(microphone().into_iter().collect::<Vec<_>>().into_iter())
        }
        fn default_output_device(&self) -> Option<Device> {
            Some(Device::Speakers)
        }
        /// None: opening one has the browser ask whether it may, which is not
        /// how a page should greet anybody. It is there to be picked by name.
        fn default_input_device(&self) -> Option<Device> {
            None
        }
    }

    pub trait DeviceTrait {
        fn name(&self) -> Result<String, DeviceNameError>;
        fn supported_output_configs(
            &self,
        ) -> Result<std::vec::IntoIter<SupportedStreamConfigRange>, SupportedStreamConfigsError>;
        fn supported_input_configs(
            &self,
        ) -> Result<std::vec::IntoIter<SupportedStreamConfigRange>, SupportedStreamConfigsError>;
        fn default_output_config(&self) -> Result<SupportedStreamConfig, DefaultStreamConfigError>;
        fn default_input_config(&self) -> Result<SupportedStreamConfig, DefaultStreamConfigError>;
        fn build_output_stream<T: SizedSample>(
            &self,
            config: &StreamConfig,
            data: impl FnMut(&mut [T], &OutputCallbackInfo) + Send + 'static,
            error: impl FnMut(StreamError) + Send + 'static,
            timeout: Option<Duration>,
        ) -> Result<Stream, BuildStreamError>;
        fn build_input_stream<T: SizedSample>(
            &self,
            config: &StreamConfig,
            data: impl FnMut(&[T], &InputCallbackInfo) + Send + 'static,
            error: impl FnMut(StreamError) + Send + 'static,
            timeout: Option<Duration>,
        ) -> Result<Stream, BuildStreamError>;
    }

    impl DeviceTrait for Device {
        fn name(&self) -> Result<String, DeviceNameError> {
            Ok(match self {
                Device::Speakers => SPEAKERS.into(),
                Device::Microphone => MICROPHONE.into(),
            })
        }

        fn supported_output_configs(
            &self,
        ) -> Result<std::vec::IntoIter<SupportedStreamConfigRange>, SupportedStreamConfigsError>
        {
            Ok(match self {
                Device::Speakers => vec![SupportedStreamConfigRange],
                Device::Microphone => Vec::new(),
            }
            .into_iter())
        }

        fn supported_input_configs(
            &self,
        ) -> Result<std::vec::IntoIter<SupportedStreamConfigRange>, SupportedStreamConfigsError>
        {
            Ok(match self {
                Device::Speakers => Vec::new(),
                Device::Microphone => vec![SupportedStreamConfigRange],
            }
            .into_iter())
        }

        fn default_output_config(&self) -> Result<SupportedStreamConfig, DefaultStreamConfigError> {
            match self {
                Device::Speakers => Ok(native()),
                Device::Microphone => Err(DefaultStreamConfigError("it only listens".into())),
            }
        }

        fn default_input_config(&self) -> Result<SupportedStreamConfig, DefaultStreamConfigError> {
            match self {
                Device::Microphone => Ok(native()),
                Device::Speakers => Err(DefaultStreamConfigError("it only plays".into())),
            }
        }

        fn build_output_stream<T: SizedSample>(
            &self,
            config: &StreamConfig,
            mut data: impl FnMut(&mut [T], &OutputCallbackInfo) + Send + 'static,
            _: impl FnMut(StreamError) + Send + 'static,
            _: Option<Duration>,
        ) -> Result<Stream, BuildStreamError> {
            let (channels, rate) = (config.channels, config.sample_rate.0);
            let period = match config.buffer_size {
                BufferSize::Default => PERIOD,
                BufferSize::Fixed(n) => (n / crate::PERIODS_PER_BUFFER).clamp(128, 4096),
            };
            let ring = Ring::new(channels);
            let ahead = (period * AHEAD).max(LEAST);
            // SAFETY: the ring is never given back.
            let page = unsafe { applause_audio_open(ring, rate) };
            let long = Duration::from_secs_f64(f64::from(period) / f64::from(rate));
            Stream::new("audio", page, move |stop| {
                let mut typed = vec![T::EQUILIBRIUM; period as usize * channels as usize];
                let mut block = vec![0.0f32; typed.len()];
                let mut taken = (ring.read.load(Ordering::Relaxed), Instant::now());
                // When the next block is due with nobody listening.
                let mut due = Instant::now();
                while !stop.load(Ordering::Relaxed) {
                    let read = ring.read.load(Ordering::Acquire);
                    let now = Instant::now();
                    if read != taken.0 {
                        taken = (read, now);
                    }
                    let room = ring.queued() + period <= ahead;
                    let deaf = !room && now - taken.1 > DEAF;
                    if !room && !deaf {
                        wait(&ring.read, read, long);
                        due = Instant::now();
                        continue;
                    }
                    if deaf && now < due {
                        wait(&ring.read, read, due - now);
                        continue;
                    }
                    data(&mut typed, &OutputCallbackInfo);
                    // The song goes on, and what is not heard of it is dropped.
                    if deaf {
                        due = (due + long).max(now);
                        continue;
                    }
                    for (to, from) in block.iter_mut().zip(&typed) {
                        *to = from.taken();
                    }
                    ring.put(&block);
                }
            })
        }

        fn build_input_stream<T: SizedSample>(
            &self,
            config: &StreamConfig,
            mut data: impl FnMut(&[T], &InputCallbackInfo) + Send + 'static,
            _: impl FnMut(StreamError) + Send + 'static,
            _: Option<Duration>,
        ) -> Result<Stream, BuildStreamError> {
            let ring = Ring::new(config.channels);
            // SAFETY: the ring is never given back.
            let page = unsafe { applause_microphone_open(ring, config.sample_rate.0, trouble) };
            Stream::new("microphone", page, move |stop| {
                let mut block = Vec::new();
                let mut typed: Vec<T> = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    let wrote = ring.wrote.load(Ordering::Acquire);
                    let frames = ring.queued();
                    if frames == 0 {
                        wait(&ring.wrote, wrote, Duration::from_millis(50));
                        continue;
                    }
                    block.resize((frames * ring.channels) as usize, 0.0);
                    ring.take(&mut block);
                    typed.clear();
                    typed.extend(block.iter().map(|s| T::given(*s)));
                    data(&typed, &InputCallbackInfo);
                }
            })
        }
    }

    pub trait StreamTrait {
        fn play(&self) -> Result<(), PlayStreamError>;
    }

    impl StreamTrait for Stream {
        /// It has been since it was made.
        fn play(&self) -> Result<(), PlayStreamError> {
            Ok(())
        }
    }
}

/// At the rate the machine runs at, so that the browser has nothing to convert.
fn native() -> SupportedStreamConfig {
    // SAFETY: asks, and touches nothing.
    let rate = unsafe { applause_audio_rate() };
    SupportedStreamConfig {
        rate: SampleRate(rate.clamp(RATES.0, RATES.1)),
        buffer: PERIODS,
    }
}

pub struct OutputCallbackInfo;
pub struct InputCallbackInfo;

/// One that runs until it is dropped, and by then has stopped.
pub struct Stream {
    page: u32,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Stream {
    fn new(
        name: &str,
        page: u32,
        run: impl FnOnce(&AtomicBool) + Send + 'static,
    ) -> Result<Self, BuildStreamError> {
        if page == 0 {
            return Err(BuildStreamError("the browser gives none".into()));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let told = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || run(&told));
        // Made first, so that a failure closes the page's half.
        let mut stream = Self {
            page,
            stop,
            thread: None,
        };
        stream.thread = Some(thread.map_err(|e| BuildStreamError(e.to_string()))?);
        Ok(stream)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // SAFETY: the number `devices.js` gave it.
        unsafe { applause_audio_close(self.page) };
    }
}
