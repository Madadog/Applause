//! **How late what is recorded arrives**, and who is told.
//!
//! Somebody playing along plays to what they hear, which left the engine a
//! moment ago, and what they play takes another moment to come in. The engine
//! puts a take that much earlier (`applause_engine`'s `heard`), and the looper a
//! loop; this is where the figure they both go by is worked out.
//!
//! Sound at an input has been there and back. Notes from a keyboard are another
//! matter: they go through an instrument in here, so what the player hears of
//! them is as late as the song is, and a player who is in time with the song as
//! they hear it is in time with it in the engine as well. So notes stay where
//! they were heard, unless it is asked for them to go back to where the keys
//! were pressed ([`Session::set_notes_as_pressed`]), which suits somebody who
//! listens to the keyboard's own sound.

use applause_engine::looper::Setup;
use applause_engine::Control;

use super::Session;

/// What the session knows of it.
#[derive(Default)]
pub(super) struct Delay {
    /// There and back, in samples, where somebody has said.
    set: Option<u32>,
    notes_as_pressed: bool,
    /// What the engine has been told: for sound, and for keys.
    told: [u32; 2],
}

impl Session {
    /// How late what is recorded arrives, in samples, there and back, or `None`
    /// to go by the device. This machine's, like the device itself.
    pub fn set_recording_delay(&mut self, late: Option<u32>) {
        if self.delay.set != late {
            self.delay.set = late;
            self.tell_delay();
        }
    }

    /// How late it is taken to arrive. Not counting the wait for the slowest
    /// plugin, which comes on top of it and is known exactly.
    pub fn recording_delay(&self) -> u32 {
        let auto = || self.device.as_ref().map_or(0, |d| d.way_round());
        self.delay.set.unwrap_or_else(auto)
    }

    /// Whether notes are put where the key was pressed rather than where the
    /// note was heard.
    pub fn set_notes_as_pressed(&mut self, pressed: bool) {
        if self.delay.notes_as_pressed != pressed {
            self.delay.notes_as_pressed = pressed;
            self.tell_delay();
        }
    }

    /// Play a short burst of noise in place of the song, and listen for it.
    /// [`delay_measured`](Self::delay_measured) says what came of it, in well
    /// under a second.
    pub fn measure_delay(&mut self) -> Result<(), String> {
        let device = self.device.as_ref().ok_or("no sound card is open")?;
        if device.input_channels == 0 {
            return Err("no input is open to hear it with".into());
        }
        device.measure().ask();
        Ok(())
    }

    /// Whether a measurement is under way.
    pub fn measuring_delay(&self) -> bool {
        let device = self.device.as_ref();
        device.is_some_and(|d| d.measure().is_running())
    }

    /// The delay that was measured, in samples, once, when it has been; `Err`
    /// when nothing came back.
    pub fn delay_measured(&mut self) -> Option<Result<u32, String>> {
        let found = self.device.as_ref()?.measure().result()?;
        Some(found.ok_or_else(|| {
            "nothing came back: join an output to an input with a cable, or hold the \
             microphone to a speaker"
                .into()
        }))
    }

    /// How late sound is, and keys, as of now.
    pub(super) fn lateness(&self) -> [u32; 2] {
        if self.device.is_none() {
            return [0; 2];
        }
        let there_and_back = self.recording_delay();
        // Of three parts of the way, two are the way out.
        let keys = match self.delay.notes_as_pressed {
            true => there_and_back * 2 / 3 + self.arrival,
            false => 0,
        };
        [there_and_back + self.arrival, keys]
    }

    /// Tell the engine and the looper, if it is not what they were told last.
    /// Once a frame, and whenever there is a program to play: what it depends on
    /// is moved by the device, by a plugin, and by hand.
    pub(super) fn tell_delay(&mut self) {
        let late = self.lateness();
        if late == self.delay.told {
            return;
        }
        self.delay.told = late;
        let [audio, keys] = late;
        self.handle.control(Control::Late { audio, keys });
        self.deliver();
        self.set_up_looper();
    }

    /// **A trim for each socket of the device**, in decibels from input 1 —
    /// see [`applause_engine::Shared::trim_input`] — and whether the trims are in
    /// what is recorded as well as in what is heard. The machine's, like the
    /// device: asked every frame by whoever keeps it, and passed on only when
    /// it is not what this session's engine was told last.
    pub fn set_input_trims(&mut self, db: &[f32], recorded: bool) {
        if self.trims.0 == db && self.trims.1 == recorded {
            return;
        }
        let most = applause_engine::MAX_INPUTS.max(self.trims.0.len());
        for channel in 0..most {
            let db = db.get(channel).copied().unwrap_or(0.0).clamp(-24.0, 24.0);
            let gain = match db == 0.0 {
                true => 1.0,
                false => 10f32.powf(db / 20.0),
            };
            if self.shared.input_trim(channel) != gain {
                self.shared.trim_input(channel, gain);
            }
        }
        self.shared.record_trims(recorded);
        self.trims = (db.to_vec(), recorded);
    }

    /// A new engine has been told nothing.
    pub(super) fn forget_delay(&mut self) {
        self.delay.told = [0; 2];
    }

    pub(super) fn set_up_looper(&mut self) {
        if !self.looping.awake {
            return;
        }
        let [audio_late, keys_late] = self.lateness();
        let prefs = self.prefs.looper;
        if let Some(handle) = &mut self.looping.handle {
            handle.setup(Setup {
                audio_late,
                keys_late,
                run_on: prefs.run_on,
                feedback: prefs.feedback,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_engine::Config;

    #[test]
    fn what_plugins_keep_back_comes_on_top_for_the_keys_in_full() {
        let mut s = Session::new(Config::default());
        assert_eq!(s.lateness(), [0, 0], "nothing is heard without a device");
        let _device = s.open_device_by_hand(Config::default());
        s.arrival = 500;
        assert_eq!(s.lateness(), [500, 0], "a wire this short adds nothing");
        s.set_recording_delay(Some(900));
        assert_eq!(s.lateness(), [1_400, 0]);
        s.set_notes_as_pressed(true);
        assert_eq!(s.lateness(), [1_400, 1_100], "the way out, and the wait");
        assert_eq!(s.delay.told, s.lateness(), "and it has been said");
    }
}
