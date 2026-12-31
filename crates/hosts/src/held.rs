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
//! And **which channels its notes have been on**. A controller of ours may be for
//! the whole track ([`EVERY_CHANNEL`]), and MIDI's are each for one channel: so
//! that is sent on every channel in use, and a channel that comes into use is
//! told where they are before anything else. One said for a channel is for that
//! channel alone.
//!
//! [`Plugin::all_notes_off`]: applause_plugin::Plugin::all_notes_off

use applause_plugin::{key_of, of_key, NoteEvent, NoteExpr, CHANNELS, EVERY_CHANNEL, KEYS};

/// The sustain pedal's controller.
const PEDAL: u8 = 64;
/// The most strikes of one key kept count of, so that what all notes off
/// sends has a bound: four times struck and not let go is a sequence piled
/// up, not playing.
const MOST: u8 = 4;

/// Keys down, as how many times each was struck and not let go, whether
/// the sustain pedal is, and the channels in use. Fixed in size, for the audio
/// thread.
#[derive(Clone)]
pub(crate) struct Held {
    keys: [u8; KEYS],
    /// A bit a channel: where the pedal is down.
    pedal: u16,
    /// A bit a channel. The first is always in use.
    used: u16,
    turned: [Turned; CHANNELS as usize],
    /// The key that was last said to be let go of at some speed, and the speed:
    /// for its off, which comes next.
    lifted: Option<(usize, f32)>,
}

/// Where a channel's controllers are, as far as they were moved.
#[derive(Clone, Copy)]
pub(crate) struct Turned {
    cc: [Option<u8>; 128],
    bend: Option<i16>,
    pressure: Option<u8>,
}

impl Default for Held {
    fn default() -> Self {
        let turned = Turned {
            cc: [None; 128],
            bend: None,
            pressure: None,
        };
        Self {
            keys: [0; KEYS],
            pedal: 0,
            used: 1,
            turned: [turned; CHANNELS as usize],
            lifted: None,
        }
    }
}

/// The channels a controller on `channel` is for, a bit each.
fn bits(channel: u8) -> u16 {
    match channel {
        EVERY_CHANNEL => u16::MAX,
        one => 1 << (one % CHANNELS),
    }
}

impl Held {
    /// What `event`, about to be sent, puts down or lets up. If it is the first
    /// thing on its channel, what that channel has to be told before it.
    pub(crate) fn hear(&mut self, event: &NoteEvent) -> Option<(u8, Turned)> {
        let new = match *event {
            NoteEvent::On { channel, .. }
            | NoteEvent::Cc { channel, .. }
            | NoteEvent::PitchBend { channel, .. }
            | NoteEvent::ChannelPressure { channel, .. }
            | NoteEvent::ProgramChange { channel, .. }
                if channel != EVERY_CHANNEL =>
            {
                let channel = channel % CHANNELS;
                let new = self.used & 1 << channel == 0;
                self.used |= 1 << channel;
                new.then(|| (channel, self.turned[usize::from(channel)]))
            }
            _ => None,
        };
        match *event {
            NoteEvent::On { pitch, channel, .. } => {
                let at = key_of(channel, pitch);
                self.keys[at] = (self.keys[at] + 1).min(MOST);
                self.lifted = self.lifted.filter(|(key, _)| *key != at);
            }
            NoteEvent::Off { pitch, channel, .. } => {
                let key = &mut self.keys[key_of(channel, pitch)];
                *key = key.saturating_sub(1);
            }
            NoteEvent::Lift {
                pitch,
                velocity,
                channel,
                ..
            } => self.lifted = Some((key_of(channel, pitch), velocity.clamp(0.0, 1.0))),
            NoteEvent::Cc {
                controller,
                value,
                channel,
                ..
            } => {
                if controller == PEDAL {
                    match value >= 64 {
                        true => self.pedal |= bits(channel),
                        false => self.pedal &= !bits(channel),
                    }
                }
                self.turn(channel, |t| t.cc[usize::from(controller & 127)] = Some(value));
            }
            NoteEvent::PitchBend { value, channel, .. } => {
                self.turn(channel, |t| t.bend = Some(value));
            }
            NoteEvent::ChannelPressure { value, channel, .. } => {
                self.turn(channel, |t| t.pressure = Some(value));
            }
            _ => {}
        }
        new
    }

    fn turn(&mut self, channel: u8, to: impl Fn(&mut Turned)) {
        each_bit(bits(channel)).for_each(|c| to(&mut self.turned[usize::from(c)]));
    }

    /// The channels `event` is for: a note's own, for a controller its own or
    /// every one in use, and for how hard a key is pressed those that hold it.
    /// Any other thing said of one note is said once, and not by channel.
    pub(crate) fn channels(&self, event: &NoteEvent) -> impl Iterator<Item = u8> + use<> {
        let on = match *event {
            NoteEvent::On { channel, .. }
            | NoteEvent::Off { channel, .. }
            | NoteEvent::ProgramChange { channel, .. } => 1 << (channel % CHANNELS),
            NoteEvent::Cc { channel, .. }
            | NoteEvent::PitchBend { channel, .. }
            | NoteEvent::ChannelPressure { channel, .. } => self.used & bits(channel),
            NoteEvent::Expression {
                which: NoteExpr::Pressure,
                pitch,
                ..
            } => (0..CHANNELS)
                .filter(|c| self.keys[key_of(*c, pitch)] > 0)
                .fold(0, |all, c| all | 1 << c),
            _ => 1,
        };
        each_bit(on)
    }

    /// How fast the key of an off was let go of, if anybody said.
    pub(crate) fn lifted(&self, channel: u8, pitch: u8) -> Option<f32> {
        let (key, velocity) = self.lifted?;
        (key == key_of(channel, pitch)).then_some(velocity)
    }

    /// Every channel that has had a note, and the first.
    #[cfg_attr(not(any(feature = "lv2", feature = "vst3")), allow(dead_code))]
    pub(crate) fn in_use(&self) -> impl Iterator<Item = u8> + use<> {
        each_bit(self.used)
    }

    /// Everything that lets what is down up, on the first frame: the pedals,
    /// and an off for each strike. For the caller to send, and so to
    /// [`hear`](Self::hear); here it is up already.
    pub(crate) fn release(&mut self) -> impl Iterator<Item = NoteEvent> + use<> {
        self.lifted = None;
        let keys = std::mem::replace(&mut self.keys, [0; KEYS]);
        let up = |channel| NoteEvent::Cc {
            frame: 0,
            controller: PEDAL,
            value: 0,
            channel,
        };
        let (all, some) = match std::mem::take(&mut self.pedal) {
            u16::MAX => (Some(up(EVERY_CHANNEL)), 0),
            some => (None, some),
        };
        let pedals = all.into_iter().chain(each_bit(some).map(up));
        let keys = (0..KEYS).flat_map(move |key| {
            let (channel, pitch) = of_key(key);
            let off = NoteEvent::Off {
                frame: 0,
                pitch,
                channel,
            };
            std::iter::repeat_n(off, usize::from(keys[key]))
        });
        pedals.chain(keys)
    }
}

/// `[0, 1]` in MIDI's seven bits.
#[cfg_attr(not(any(feature = "lv2", feature = "clap")), allow(dead_code))]
pub(crate) fn seven(of: f32) -> u8 {
    (of.clamp(0.0, 1.0) * 127.0).round() as u8
}

fn each_bit(of: u16) -> impl Iterator<Item = u8> {
    (0..CHANNELS).filter(move |c| of & (1 << c) != 0)
}

impl Turned {
    /// Every controller that was moved, where it is, on `frame` and `channel`.
    pub(crate) fn each(self, frame: u32, channel: u8) -> impl Iterator<Item = NoteEvent> {
        let cc = (0..128u8).filter_map(move |controller| {
            let value = self.cc[usize::from(controller)]?;
            Some(NoteEvent::Cc {
                frame,
                controller,
                value,
                channel,
            })
        });
        let bend = self.bend.map(|value| NoteEvent::PitchBend {
            frame,
            value,
            channel,
        });
        let pressure = self.pressure.map(|value| NoteEvent::ChannelPressure {
            frame,
            value,
            channel,
        });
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
            channel: EVERY_CHANNEL,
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
            channel: EVERY_CHANNEL,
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
        let bent = |frame, channel| NoteEvent::PitchBend {
            frame,
            value: 99,
            channel,
        };
        let bend = |frame| bent(frame, EVERY_CHANNEL);
        let mut held = Held::default();
        assert!(held.hear(&bend(0)).is_none());
        assert!(held.hear(&on(0)).is_none(), "the first is always in use");
        assert_eq!(held.channels(&bend(0)).collect::<Vec<_>>(), [0]);
        let (channel, turned) = held.hear(&on(9)).expect("new");
        assert_eq!(channel, 9);
        assert_eq!(turned.each(5, 9).collect::<Vec<_>>(), [bent(5, 9)]);
        assert!(held.hear(&on(9)).is_none());
        assert_eq!(held.channels(&bend(0)).collect::<Vec<_>>(), [0, 9]);
        // Let up on the channel it is down on, and still in use after that.
        assert_eq!(held.release().count(), 3);
        assert_eq!(held.release().count(), 0);
        assert!(held.hear(&on(9)).is_none());
    }

    #[test]
    fn a_controller_of_one_channel_is_that_channels() {
        let turn = |channel, value| NoteEvent::Cc {
            frame: 0,
            controller: 74,
            value,
            channel,
        };
        let mut held = Held::default();
        held.hear(&turn(EVERY_CHANNEL, 10));
        // It brings its channel into use, which is told of the others first.
        let (channel, before) = held.hear(&turn(3, 90)).expect("new");
        assert_eq!(channel, 3);
        assert_eq!(before.each(0, 3).collect::<Vec<_>>(), [turn(3, 10)]);
        assert_eq!(held.channels(&turn(3, 90)).collect::<Vec<_>>(), [3]);
        assert_eq!(held.channels(&turn(EVERY_CHANNEL, 1)).collect::<Vec<_>>(), [0, 3]);
        let (_, others) = held.hear(&NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 1.0,
            channel: 5,
        })
        .expect("new");
        assert_eq!(others.each(0, 5).collect::<Vec<_>>(), [turn(5, 10)]);
    }

    #[test]
    fn a_pedal_is_lifted_where_it_is_down() {
        let pedal = |channel, value| NoteEvent::Cc {
            frame: 0,
            controller: PEDAL,
            value,
            channel,
        };
        assert_eq!(released(&[pedal(2, 127), pedal(4, 127), pedal(4, 0)]), [pedal(2, 0)]);
    }

    #[test]
    fn the_speed_a_key_is_let_go_of_at_is_for_its_own_off() {
        let mut held = Held::default();
        held.hear(&on(60));
        held.hear(&NoteEvent::Lift {
            frame: 3,
            pitch: 60,
            velocity: 0.25,
            channel: 0,
        });
        assert_eq!(held.lifted(0, 60), Some(0.25));
        assert_eq!((held.lifted(0, 61), held.lifted(1, 60)), (None, None));
        held.hear(&off(60));
        held.hear(&on(60));
        assert_eq!(held.lifted(0, 60), None, "that was the one before");
    }

    #[test]
    fn how_hard_a_key_is_pressed_goes_where_the_key_is_down() {
        let mut held = Held::default();
        let on = |channel| NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 1.0,
            channel,
        };
        (held.hear(&on(2)), held.hear(&on(7)));
        let pressed = |pitch| NoteEvent::Expression {
            frame: 0,
            pitch,
            which: NoteExpr::Pressure,
            value: 0.5,
        };
        assert_eq!(held.channels(&pressed(60)).collect::<Vec<_>>(), [2, 7]);
        assert_eq!(held.channels(&pressed(61)).count(), 0);
    }
}
