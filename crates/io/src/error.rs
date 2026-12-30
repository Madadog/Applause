//! One error type, so this crate stays usable from a library.
//!
//! Deliberately *not* `anyhow`: that's an application's error type, and a
//! foundation crate that forces it on every consumer has made a choice that
//! isn't its to make. `IoError` implements `std::error::Error + Send + Sync`,
//! so `?` still works inside an `anyhow::Result` for callers who do use it.

use std::fmt;

use crate::cpal;

#[derive(Debug)]
pub enum IoError {
    /// No device matched, or the host has none of that direction at all.
    NoDevice(String),
    /// The device exposes no usable configuration.
    NoConfig(String),
    /// A sample format cpal reported but we don't convert.
    UnsupportedFormat(cpal::SampleFormat),
    /// cpal failed to enumerate or query.
    Device(String),
    /// cpal failed to build or start the stream.
    Stream(String),
    /// midir failed to enumerate, open, or connect.
    Midi(String),
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IoError::NoDevice(what) => write!(f, "no audio device: {what}"),
            IoError::NoConfig(what) => write!(f, "device exposes no usable config: {what}"),
            IoError::UnsupportedFormat(fmt_) => write!(f, "unsupported sample format: {fmt_:?}"),
            IoError::Device(e) => write!(f, "audio device error: {e}"),
            IoError::Stream(e) => write!(f, "audio stream error: {e}"),
            IoError::Midi(e) => write!(f, "MIDI error: {e}"),
        }
    }
}

impl std::error::Error for IoError {}

impl From<cpal::DefaultStreamConfigError> for IoError {
    fn from(e: cpal::DefaultStreamConfigError) -> Self {
        IoError::Device(e.to_string())
    }
}
impl From<cpal::SupportedStreamConfigsError> for IoError {
    fn from(e: cpal::SupportedStreamConfigsError) -> Self {
        IoError::Device(e.to_string())
    }
}
impl From<cpal::DevicesError> for IoError {
    fn from(e: cpal::DevicesError) -> Self {
        IoError::Device(e.to_string())
    }
}
impl From<cpal::DeviceNameError> for IoError {
    fn from(e: cpal::DeviceNameError) -> Self {
        IoError::Device(e.to_string())
    }
}
impl From<cpal::BuildStreamError> for IoError {
    fn from(e: cpal::BuildStreamError) -> Self {
        IoError::Stream(e.to_string())
    }
}
impl From<cpal::PlayStreamError> for IoError {
    fn from(e: cpal::PlayStreamError) -> Self {
        IoError::Stream(e.to_string())
    }
}
