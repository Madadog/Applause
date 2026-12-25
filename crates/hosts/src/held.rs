//! What a hosted plugin has been told is down, so that stop and a locate can
//! let all of it up.
//!
//! The engine ends what sounds with [`Plugin::all_notes_off`] and sends no
//! offs: each host sends them itself. A key struck twice and let go once is
//! still down, and a plugin that gives each strike a voice needs an off for
//! each. A sustain pedal held when the song stopped is still down in the
//! plugin, and holds every note played afterwards, wherever the song is
//! started again, until a pedal comes up that nobody may ever send; the
//! built-in instruments forget their pedal on all notes off, and a hosted one
//! is told to lift it.
//!
//! [`Plugin::all_notes_off`]: applause_plugin::Plugin::all_notes_off

use applause_plugin::NoteEvent;

/// The sustain pedal's controller.
const PEDAL: u8 = 64;
/// The most strikes of one key kept count of, so that what all notes off
/// sends has a bound: four times struck and not let go is a sequence piled
/// up, not playing.
const MOST: u8 = 4;

/// Keys down, as how many times each was struck and not let go, and whether
/// the sustain pedal is. Fixed in size, for the audio thread.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    keys: [u8; 128],
    pedal: bool,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            keys: [0; 128],
            pedal: false,
        }
    }
}

impl Held {
    /// What `event`, about to be sent, puts down or lets up.
    pub(crate) fn hear(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::On { pitch, .. } => {
                let key = &mut self.keys[usize::from(pitch & 127)];
                *key = (*key + 1).min(MOST);
            }
            NoteEvent::Off { pitch, .. } => {
                let key = &mut self.keys[usize::from(pitch & 127)];
                *key = key.saturating_sub(1);
            }
            NoteEvent::Cc {
                controller: PEDAL,
                value,
                ..
            } => self.pedal = value >= 64,
            _ => {}
        }
    }

    /// Everything that lets what is down up, on the first frame: the pedal,
    /// and an off for each strike.
    pub(crate) fn release(self) -> impl Iterator<Item = NoteEvent> {
        let pedal = self.pedal.then_some(NoteEvent::Cc {
            frame: 0,
            controller: PEDAL,
            value: 0,
        });
        let keys = (0..128u8).flat_map(move |pitch| {
            let off = NoteEvent::Off { frame: 0, pitch };
            std::iter::repeat_n(off, usize::from(self.keys[usize::from(pitch)]))
        });
        pedal.into_iter().chain(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(pitch: u8) -> NoteEvent {
        NoteEvent::On {
            frame: 3,
            pitch,
            velocity: 1.0,
        }
    }

    fn off(pitch: u8) -> NoteEvent {
        NoteEvent::Off { frame: 3, pitch }
    }

    fn pedal(value: u8) -> NoteEvent {
        NoteEvent::Cc {
            frame: 3,
            controller: PEDAL,
            value,
        }
    }

    fn released(said: &[NoteEvent]) -> Vec<NoteEvent> {
        let mut held = Held::default();
        said.iter().for_each(|e| held.hear(e));
        held.release().collect()
    }

    #[test]
    fn what_is_let_go_of_is_not_let_go_of_again() {
        assert_eq!(released(&[on(60), off(60), off(61)]), []);
    }

    #[test]
    fn a_key_struck_twice_and_let_go_once_is_let_go_once_more() {
        let gone = released(&[on(60), on(60), off(60), on(64)]);
        let off = |pitch| NoteEvent::Off { frame: 0, pitch };
        assert_eq!(gone, [off(60), off(64)]);
    }

    #[test]
    fn a_pedal_left_down_is_lifted_and_one_lifted_is_not() {
        let up = NoteEvent::Cc {
            frame: 0,
            controller: PEDAL,
            value: 0,
        };
        assert_eq!(released(&[pedal(127)]), [up]);
        assert_eq!(released(&[pedal(127), pedal(0)]), []);
        assert_eq!(released(&[pedal(30)]), []);
    }

    #[test]
    fn what_is_sent_has_a_bound() {
        let mut held = Held::default();
        for _ in 0..1000 {
            (0..128).for_each(|p| held.hear(&on(p)));
        }
        held.hear(&pedal(127));
        assert_eq!(held.release().count(), 128 * usize::from(MOST) + 1);
    }
}
