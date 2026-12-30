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
//! And **which channels its notes have been on**. A controller of ours is for the
//! whole track, and MIDI's are each for one channel: so it is sent on every
//! channel that has had a note, and one that has its first is told where all of
//! them are before it is played.
//!
//! [`Plugin::all_notes_off`]: applause_plugin::Plugin::all_notes_off

use applause_plugin::{key_of, of_key, NoteEvent, CHANNELS, KEYS};

/// The sustain pedal's controller.
const PEDAL: u8 = 64;
/// The most strikes of one key kept count of, so that what all notes off
/// sends has a bound: four times struck and not let go is a sequence piled
/// up, not playing.
const MOST: u8 = 4;

/// Keys down, as how many times each was struck and not let go, whether
/// the sustain pedal is, and the channels in use. Fixed in size, for the audio
/// thread.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    keys: [u8; KEYS],
    pedal: bool,
    /// A bit a channel. The first is always in use.
    used: u16,
    turned: Turned,
}

/// Where the controllers are, as far as they were moved.
#[derive(Clone, Copy)]
pub(crate) struct Turned {
    cc: [Option<u8>; 128],
    bend: Option<i16>,
    pressure: Option<u8>,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            keys: [0; KEYS],
            pedal: false,
            used: 1,
            turned: Turned {
                cc: [None; 128],
                bend: None,
                pressure: None,
            },
        }
    }
}

impl Held {
    /// What `event`, about to be sent, puts down or lets up. If it is the first
    /// note of its channel, what that channel has to be told before it.
    pub(crate) fn hear(&mut self, event: &NoteEvent) -> Option<(u8, Turned)> {
        match *event {
            NoteEvent::On { pitch, channel, .. } => {
                let key = &mut self.keys[key_of(channel, pitch)];
                *key = (*key + 1).min(MOST);
                let bit = 1 << (channel % CHANNELS);
                let new = self.used & bit == 0;
                self.used |= bit;
                return new.then_some((channel % CHANNELS, self.turned));
            }
            NoteEvent::Off { pitch, channel, .. } => {
                let key = &mut self.keys[key_of(channel, pitch)];
                *key = key.saturating_sub(1);
            }
            NoteEvent::Cc {
                controller, value, ..
            } => {
                if controller == PEDAL {
                    self.pedal = value >= 64;
                }
                self.turned.cc[usize::from(controller & 127)] = Some(value);
            }
            NoteEvent::PitchBend { value, .. } => self.turned.bend = Some(value),
            NoteEvent::ChannelPressure { value, .. } => self.turned.pressure = Some(value),
            _ => {}
        }
        None
    }

    /// The channels `event` is for: a note's own, and for a controller every one
    /// in use. A note's own bend is said once, and not by channel.
    pub(crate) fn channels(&self, event: &NoteEvent) -> impl Iterator<Item = u8> + use<> {
        let on = match *event {
            NoteEvent::On { channel, .. }
            | NoteEvent::Off { channel, .. }
            | NoteEvent::ProgramChange { channel, .. } => 1 << (channel % CHANNELS),
            NoteEvent::Expression { .. } | NoteEvent::Mark { .. } | NoteEvent::Length { .. } => 1,
            _ => self.used,
        };
        each_bit(on)
    }

    /// Every channel that has had a note, and the first.
    #[cfg_attr(not(any(feature = "lv2", feature = "vst3")), allow(dead_code))]
    pub(crate) fn in_use(&self) -> impl Iterator<Item = u8> + use<> {
        each_bit(self.used)
    }

    /// Everything that lets what is down up, on the first frame: the pedal,
    /// and an off for each strike. For the caller to send, and so to
    /// [`hear`](Self::hear); here it is up already.
    pub(crate) fn release(&mut self) -> impl Iterator<Item = NoteEvent> + use<> {
        let keys = std::mem::replace(&mut self.keys, [0; KEYS]);
        let pedal = std::mem::take(&mut self.pedal).then_some(NoteEvent::Cc {
            frame: 0,
            controller: PEDAL,
            value: 0,
        });
        let keys = (0..KEYS).flat_map(move |key| {
            let (channel, pitch) = of_key(key);
            let off = NoteEvent::Off {
                frame: 0,
                pitch,
                channel,
            };
            std::iter::repeat_n(off, usize::from(keys[key]))
        });
        pedal.into_iter().chain(keys)
    }
}

fn each_bit(of: u16) -> impl Iterator<Item = u8> {
    (0..CHANNELS).filter(move |c| of & (1 << c) != 0)
}

impl Turned {
    /// Every controller that was moved, where it is, on `frame`.
    pub(crate) fn each(self, frame: u32) -> impl Iterator<Item = NoteEvent> {
        let cc = (0..128u8).filter_map(move |controller| {
            let value = self.cc[usize::from(controller)]?;
            Some(NoteEvent::Cc {
                frame,
                controller,
                value,
            })
        });
        let bend = self.bend.map(|value| NoteEvent::PitchBend { frame, value });
        let pressure = (self.pressure).map(|value| NoteEvent::ChannelPressure { frame, value });
        cc.chain(bend).chain(pressure)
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
            channel: 0,
        }
    }

    fn off(pitch: u8) -> NoteEvent {
        NoteEvent::Off { frame: 3, pitch, channel: 0 }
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
        said.iter().for_each(|e| drop(held.hear(e)));
        held.release().collect()
    }

    #[test]
    fn what_is_let_go_of_is_not_let_go_of_again() {
        assert_eq!(released(&[on(60), off(60), off(61)]), []);
    }

    #[test]
    fn a_key_struck_twice_and_let_go_once_is_let_go_once_more() {
        let gone = released(&[on(60), on(60), off(60), on(64)]);
        let off = |pitch| NoteEvent::Off { frame: 0, pitch, channel: 0 };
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
            (0..128).for_each(|p| drop(held.hear(&on(p))));
        }
        held.hear(&pedal(127));
        assert_eq!(held.release().count(), 128 * usize::from(MOST) + 1);
    }

    #[test]
    fn a_channel_with_its_first_note_is_told_where_the_controllers_are() {
        let on = |channel| NoteEvent::On {
            frame: 5,
            pitch: 60,
            velocity: 1.0,
            channel,
        };
        let bend = |frame| NoteEvent::PitchBend { frame, value: 99 };
        let mut held = Held::default();
        assert!(held.hear(&bend(0)).is_none());
        assert!(held.hear(&on(0)).is_none(), "the first is always in use");
        assert_eq!(held.channels(&bend(0)).collect::<Vec<_>>(), [0]);
        let (channel, turned) = held.hear(&on(9)).expect("new");
        assert_eq!(channel, 9);
        assert_eq!(turned.each(5).collect::<Vec<_>>(), [bend(5)]);
        assert!(held.hear(&on(9)).is_none());
        assert_eq!(held.channels(&bend(0)).collect::<Vec<_>>(), [0, 9]);
        // Let up on the channel it is down on, and still in use after that.
        assert_eq!(held.release().count(), 3);
        assert_eq!(held.release().count(), 0);
        assert!(held.hear(&on(9)).is_none());
    }
}
