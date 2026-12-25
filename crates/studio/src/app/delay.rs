//! **The recording delay, kept**: what the [row](crate::delay) asks for is
//! remembered with the settings, since it is this machine's, and the session in
//! front is told of it.

use super::App;
use crate::delay::{Ask, Delay};

impl App {
    /// How things stand, for the row.
    pub(super) fn delay(&self) -> Delay {
        let s = &self.session;
        Delay {
            own: self.settings.recording_late_ms,
            now: s.recording_delay() as f32 * 1000.0 / s.sample_rate(),
            as_pressed: self.settings.notes_as_pressed,
            measurable: s.device().is_some_and(|d| d.input_channels > 0),
            measuring: s.measuring_delay(),
        }
    }

    pub fn set_delay(&mut self, ask: Ask) {
        match ask {
            Ask::Late(ms) => self.settings.recording_late_ms = ms,
            Ask::AsPressed(on) => self.settings.notes_as_pressed = on,
            Ask::Measure => {
                self.status = match self.session.measure_delay() {
                    Ok(()) => "Measuring the recording delay…".into(),
                    Err(why) => format!("The recording delay was not measured: {why}"),
                };
                return;
            }
        }
        self.save_settings();
        self.tell_delay();
    }

    /// Each frame: the session in front may be another one, at another rate.
    pub(super) fn tend_delay(&mut self) {
        match self.session.delay_measured() {
            Some(Ok(samples)) => {
                let ms = samples as f32 * 1000.0 / self.session.sample_rate();
                self.status = format!("Recordings arrive {ms:.1} ms late, and are put right");
                self.set_delay(Ask::Late(Some(ms)));
            }
            Some(Err(why)) => {
                self.status = format!("The recording delay was not measured: {why}");
            }
            None => self.tell_delay(),
        }
    }

    fn tell_delay(&mut self) {
        let rate = self.session.sample_rate();
        let late = self.settings.recording_late_ms;
        self.session
            .set_recording_delay(late.map(|ms| (ms / 1000.0 * rate).round() as u32));
        self.session
            .set_notes_as_pressed(self.settings.notes_as_pressed);
    }
}
