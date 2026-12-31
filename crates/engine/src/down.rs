//! What the MIDI input has left down on a node's instrument.
//!
//! Live MIDI reaches whatever is armed. A key pressed while one track is armed
//! and let go after another is armed instead would end on the second only,
//! and the first would hold its note for good; so would a pedal. A node remembers the
//! keys, and the pedal, that the input put down on it, and the ends of those
//! reach it wherever the input has gone since.

use applause_plugin::{Keys, NoteEvent, CHANNELS};

/// The sustain pedal's controller.
const PEDAL: u8 = 64;

/// Keys down, and on which channels the pedal is, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Down {
    keys: Keys,
    pedal: u16,
}

impl Down {
    /// Whether anything is.
    pub fn any(&self) -> bool {
        *self != Down::default()
    }

    /// What `events`, sent to the node from the input, put down and let up.
    pub fn hear(&mut self, events: &[NoteEvent]) {
        for ev in events {
            match *ev {
                NoteEvent::Cc {
                    controller: PEDAL,
                    value,
                    channel,
                    ..
                } => {
                    let bit = 1 << (channel % CHANNELS);
                    self.pedal = self.pedal & !bit | if value >= 64 { bit } else { 0 };
                }
                _ => self.keys.hear(ev),
            }
        }
    }

    /// Of `live`, what ends something still down here, put in `events` as far
    /// as there is room.
    pub fn ends(&mut self, live: &[NoteEvent], events: &mut Vec<NoteEvent>) {
        if !self.any() {
            return;
        }
        for ev in live {
            let end = match *ev {
                NoteEvent::Off { pitch, channel, .. } => self.keys.lift(channel, pitch),
                NoteEvent::Cc {
                    controller: PEDAL,
                    value,
                    channel,
                    ..
                } if self.pedal & 1 << (channel % CHANNELS) != 0 && value < 64 => {
                    self.pedal &= !(1 << (channel % CHANNELS));
                    true
                }
                _ => false,
            };
            if end && events.len() < events.capacity() {
                events.push(*ev);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(pitch: u8) -> NoteEvent {
        NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 1.0,
            channel: 0,
        }
    }

    fn off(pitch: u8) -> NoteEvent {
        NoteEvent::Off { frame: 0, pitch, channel: 0 }
    }

    fn pedal(value: u8) -> NoteEvent {
        NoteEvent::Cc {
            frame: 0,
            controller: PEDAL,
            value,
            channel: 0,
        }
    }

    #[test]
    fn only_the_ends_of_what_is_down_here_come_here() {
        let mut down = Down::default();
        down.hear(&[on(60), on(64), off(64), pedal(127)]);
        let mut events = Vec::with_capacity(16);
        let live = [off(64), on(67), off(60), pedal(100), pedal(0), off(60)];
        down.ends(&live, &mut events);
        assert_eq!(events, [off(60), pedal(0)]);
        assert_eq!(down, Down::default());
    }
}
