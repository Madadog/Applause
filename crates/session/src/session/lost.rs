//! **A device that goes away**: the interface unplugged, the sound server
//! stopped, the laptop shut and opened again.
//!
//! Until now nothing noticed. The streams' error callbacks printed a line to
//! a terminal nobody was reading, the window went on showing a song that
//! played into nothing, and a take being recorded stayed half in the engine
//! until the app was closed. Here the session finds out
//! ([`Session::device_fault`]), stops, brings in what was recorded so far, and
//! remembers what it had open so that it can be asked for again
//! ([`Session::lose_device`], [`Session::lost`]).
//!
//! # Two ways of finding out
//!
//! What the backend says: cpal hands a stream's errors to a callback, and
//! [`applause_io`] keeps them. Most are a late buffer and no more; a few mean
//! the device is not there ([`gone`]).
//!
//! And what it does: a device that asked for sound and has stopped asking has
//! gone, whatever it said ([`Device::stalled`](crate::Device::stalled)). ALSA
//! says nothing at all when a USB interface is pulled out.
//!
//! Neither sees an interface unplugged under PipeWire, which goes on calling
//! with nowhere to send the sound, and joins it up again when it comes back.

use std::time::Instant;

use applause_model::TransientCommand;

use crate::audio::DeviceRequest;

use super::Session;

/// A device that went away and has not come back.
#[derive(Clone, Debug)]
pub struct Lost {
    /// Why, as far as anybody said: for a person.
    pub why: String,
    /// What was open, to ask for again.
    pub request: DeviceRequest,
    /// Its name.
    pub name: String,
    /// Whether it was recording when it went.
    pub recording: bool,
}

/// Whether what a stream complained of means its device is gone, rather than
/// that a buffer was late.
pub fn gone(complaint: &str) -> bool {
    let c = complaint.to_lowercase();
    // What cpal says of a late buffer, under JACK and under ALSA.
    if c.contains("xrun") || c.contains("buffer over") || c.contains("underrun") {
        return false;
    }
    [
        // cpal's StreamError::DeviceNotAvailable.
        "no longer available",
        "unplugged",
        // Its JACK backend, when the server goes.
        "was shut down",
        "sample rate changed",
        // ALSA's own words for a card that is not there.
        "no such device",
        "enodev",
        "device disconnected",
    ]
    .iter()
    .any(|sign| c.contains(sign))
}

/// A stream's complaint as it is told to a person.
pub fn plainly(complaint: &str) -> String {
    let c = complaint.to_lowercase();
    if c.contains("sample rate changed") {
        "its sample rate was changed from outside".into()
    } else if c.contains("was shut down") {
        "the sound server stopped".into()
    } else if c.contains("stopped answering") {
        complaint.into()
    } else {
        "it was unplugged or switched off".into()
    }
}

impl Session {
    /// Whether the open device has gone away, and why. Asked once a frame;
    /// costs a look at a counter. The caller answers with
    /// [`lose_device`](Self::lose_device).
    pub fn device_fault(&mut self) -> Option<String> {
        let device = self.device.as_mut()?;
        let real = device.is_real();
        if device.stalled(Instant::now()) {
            return Some("it stopped answering: unplugged, switched off, or the sound server stopped".into());
        }
        if !real {
            return None;
        }
        let said = applause_io::take_trouble();
        said.iter().find(|c| gone(c)).map(|c| plainly(c))
    }

    /// The device is gone: stop, bring in what was being recorded, and
    /// remember what was open. The project is as it was, with the take in it.
    pub fn lose_device(&mut self, why: &str) {
        let Some(device) = self.device.take() else {
            return;
        };
        let name = device.output_name.clone();
        drop(device);
        let recording = self.transient.playing && self.transient.recording;
        if self.transient.playing {
            self.transport(TransientCommand::Stop);
        }
        if self.transient.recording {
            self.transport(TransientCommand::SetRecording { recording: false });
        }
        // The engine is this session's own again. It has not heard the stop,
        // and what it recorded is still in it: let it run on into nothing
        // until the take has come.
        let mut out = [[0.0f32; 256]; 2];
        for turn in 0..2_000 {
            let [l, r] = &mut out;
            self.render(l, r);
            self.poll();
            if turn >= 4 && !self.take_due() {
                break;
            }
            if turn >= 4 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        self.loops_fall_silent();
        self.lost = Some(Lost {
            why: why.to_string(),
            request: self.request.clone(),
            name,
            recording,
        });
    }

    /// The device that went away, until one is open again or audio is stopped
    /// on purpose.
    pub fn lost(&self) -> Option<&Lost> {
        self.lost.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_buffer_is_not_a_device_gone() {
        // What cpal 0.15 really says.
        for late in [
            "output stream error: A backend-specific error has occurred: xrun (buffer over or under run)",
            "input stream error: Buffer underrun/overrun occurred.",
        ] {
            assert!(!gone(late), "{late}");
        }
        for fatal in [
            "output stream error: The requested device is no longer available. For example, it has been unplugged.",
            "output stream error: A backend-specific error has occurred: JACK was shut down for reason: JACK server has been closed",
            "output stream error: A backend-specific error has occurred: sample rate changed to: 44100",
            "input stream error: A backend-specific error has occurred: ALSA function 'snd_pcm_readi' failed with error 'ENODEV: No such device'",
        ] {
            assert!(gone(fatal), "{fatal}");
            assert!(!plainly(fatal).is_empty());
        }
        assert_eq!(plainly("JACK was shut down for reason: x"), "the sound server stopped");
    }
}
