//! **An instrument outside the machine**: it makes no sound, and says what it is played
//! as MIDI messages, for a port to have ([`Plugin::take_sent`]).
//!
//! Which port that is, it does not know: the name of it is its state, and whoever holds
//! the ports reads it ([`port_of`]). What a synth on a cable cannot be told it leaves
//! out: a bend of one note among several, a syllable. A bend of the only note there is
//! goes out as the bend of the channel.

use applause_plugin::{NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, EVERY_CHANNEL};

pub mod param {
    /// 0 for the channel each note is on, or 1 to 16 for all on that one.
    pub const CHANNEL: u32 = 0;
    /// Milliseconds sooner or later than the rest of the song.
    pub const OFFSET: u32 = 1;
    /// 0 for the sound that is on, or 1 to 128.
    pub const PROGRAM: u32 = 2;
    /// The two halves of the bank it is in, 0 for not to say.
    pub const BANK: u32 = 3;
    pub const BANK_FINE: u32 = 4;
    /// Semitones the instrument bends by, as it is set itself.
    pub const BEND: u32 = 5;
}

/// How much sooner or later it can be.
pub const MOST: f32 = 100.0;

/// What can be said in a block, which is more than a cable carries in one.
const ROOM: usize = 1024;

/// A message, and on which frame. That can lie before the block, or after it.
type Said = (i32, [u8; 3], u8);

pub struct External {
    rate: f32,
    channel: u8,
    offset: f32,
    program: [u8; 3],
    /// How far the instrument bends.
    range: f32,
    /// The sound has been chosen and not yet been asked for.
    choose: bool,
    /// The keys that are down, a bit each, by channel.
    down: [u128; 16],
    /// The channels anything has been played on.
    used: u16,
    /// The pedals that are down, by channel.
    pedals: u16,
    /// Bend of the wheel and of the only note there is, in semitones.
    wheel: f32,
    tune: f32,
    bent: bool,
    /// How fast the next key comes up.
    lift: Option<(u8, u8)>,
    said: Vec<Said>,
}

pub fn make() -> Box<dyn Plugin> {
    Box::new(External {
        rate: 48_000.0,
        channel: 0,
        offset: 0.0,
        program: [0; 3],
        range: 2.0,
        choose: false,
        down: [0; 16],
        used: 0,
        pedals: 0,
        wheel: 0.0,
        tune: 0.0,
        bent: false,
        lift: None,
        said: Vec::with_capacity(ROOM),
    })
}

/// The port `state` names, if it names one.
pub fn port_of(state: Option<&[u8]>) -> Option<&str> {
    std::str::from_utf8(state?).ok().filter(|name| !name.is_empty())
}

fn seven(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 127.0).round() as u8
}

impl External {
    /// An off always finds room, or a note would sound for ever.
    fn say(&mut self, frame: u32, data: [u8; 3], len: u8) {
        let room = match data[0] & 0xF0 {
            0x80 => ROOM,
            _ => ROOM / 2,
        };
        if self.said.len() < room {
            let shift = (self.offset * self.rate / 1000.0).round() as i32;
            self.said.push((frame as i32 + shift, data, len));
        }
    }

    fn on(&self, channel: u8) -> u8 {
        match self.channel {
            0 => channel & 15,
            n => n - 1,
        }
    }

    /// Say it on `channel`, or on all there is anything on.
    fn told(&mut self, frame: u32, channel: u8, status: u8, rest: [u8; 2], len: u8) {
        let one = 1u16 << self.on(channel);
        let to = match (channel == EVERY_CHANNEL && self.channel == 0, self.used) {
            (true, 0) => 1,
            (true, used) => used,
            (false, _) => one,
        };
        for k in (0..16u8).filter(|k| to >> k & 1 == 1) {
            self.say(frame, [status | k, rest[0], rest[1]], len);
        }
    }

    fn up(&mut self, frame: u32, channel: u8, pitch: u8) {
        let bit = 1u128 << pitch;
        if self.down[usize::from(channel)] & bit == 0 {
            return;
        }
        let speed = match self.lift.take() {
            Some((key, speed)) if key == pitch => speed,
            _ => 64,
        };
        // Said first and noted after: one that found no room is tried again later.
        let before = self.said.len();
        self.say(frame, [0x80 | channel, pitch, speed], 3);
        if self.said.len() > before {
            self.down[usize::from(channel)] &= !bit;
        }
    }

    fn sound(&mut self, frame: u32) {
        self.choose = false;
        let [program, bank, fine] = self.program;
        if program == 0 {
            return;
        }
        let every = EVERY_CHANNEL;
        for (controller, half) in [(0, bank), (32, fine)] {
            if half > 0 {
                self.told(frame, every, 0xB0, [controller, half - 1], 3);
            }
        }
        self.told(frame, every, 0xC0, [program - 1, 0], 2);
    }

    fn bend(&mut self, frame: u32, channel: u8) {
        let to = (self.wheel + self.tune) / self.range * 8192.0;
        let to = (to.round().clamp(-8192.0, 8191.0) as i32 + 8192) as u16;
        self.told(frame, channel, 0xE0, [(to & 127) as u8, (to >> 7) as u8], 3);
        self.bent = self.tune != 0.0;
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On { frame, pitch, velocity, channel } => {
                let (pitch, to) = (pitch & 127, self.on(channel));
                self.up(frame, to, pitch);
                if self.bent {
                    self.tune = 0.0;
                    self.bend(frame, channel);
                }
                let before = self.said.len();
                self.say(frame, [0x90 | to, pitch, seven(velocity).max(1)], 3);
                if self.said.len() > before {
                    self.down[usize::from(to)] |= 1 << pitch;
                }
                self.used |= 1 << to;
            }
            NoteEvent::Off { frame, pitch, channel } => {
                self.up(frame, self.on(channel), pitch & 127)
            }
            NoteEvent::Lift { pitch, velocity, .. } => self.lift = Some((pitch & 127, seven(velocity))),
            NoteEvent::Cc { frame, controller, value, channel } => {
                if controller == 64 {
                    let of = match channel == EVERY_CHANNEL && self.channel == 0 {
                        true => self.used.max(1),
                        false => 1 << self.on(channel),
                    };
                    match value >= 64 {
                        true => self.pedals |= of,
                        false => self.pedals &= !of,
                    }
                }
                self.told(frame, channel, 0xB0, [controller & 127, value & 127], 3);
            }
            NoteEvent::PitchBend { frame, value, channel } => {
                // As it came: how far that is, is the instrument's to say.
                self.wheel = f32::from(value) / 8192.0 * self.range;
                self.bend(frame, channel);
            }
            NoteEvent::ProgramChange { frame, program, channel } => {
                self.told(frame, channel, 0xC0, [program & 127, 0], 2)
            }
            NoteEvent::ChannelPressure { frame, value, channel } => {
                self.told(frame, channel, 0xD0, [value & 127, 0], 2)
            }
            NoteEvent::Expression { frame, pitch, which, value } => {
                let pitch = pitch & 127;
                let Some(channel) = (0..16u8).find(|c| self.down[usize::from(*c)] >> pitch & 1 == 1)
                else {
                    return;
                };
                let alone = self.down.iter().map(|d| d.count_ones()).sum::<u32>() == 1;
                match which {
                    NoteExpr::Pressure => self.say(frame, [0xA0 | channel, pitch, seven(value)], 3),
                    NoteExpr::Tuning if alone => {
                        self.tune = value;
                        self.bend(frame, channel);
                    }
                    NoteExpr::Modulation if alone => {
                        self.say(frame, [0xB0 | channel, 1, seven(value)], 3)
                    }
                    _ => {}
                }
            }
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => {}
        }
    }
}

impl Plugin for External {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "External Instrument"
    }

    fn prepare(&mut self, sample_rate: f32, _: usize) {
        self.rate = sample_rate;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        if self.choose {
            self.sound(0);
        }
        for e in notes {
            self.event(e);
        }
    }

    fn sends(&self) -> bool {
        true
    }

    fn take_sent(&mut self, to: &mut dyn FnMut(i32, [u8; 3], u8)) {
        for (frame, data, len) in self.said.drain(..) {
            to(frame, data, len);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let list = |id, name: &str, none: &str, most: u8| {
            let numbers = (1..=most).map(|n| (f32::from(n), n.to_string()));
            let all = std::iter::once((0.0, none.to_string())).chain(numbers);
            ParamInfo::stepped(id, name, 0.0, most.into(), 0.0).named(all.collect())
        };
        vec![
            list(param::CHANNEL, "Channel", "as written", 16),
            ParamInfo::new(param::OFFSET, "Offset (ms)", -MOST, MOST, 0.0),
            list(param::PROGRAM, "Program", "not sent", 128),
            list(param::BANK, "Bank", "not sent", 128),
            list(param::BANK_FINE, "Bank, fine", "not sent", 128),
            ParamInfo::stepped(param::BEND, "Bend Range", 1.0, 48.0, 2.0),
        ]
    }

    fn set_param(&mut self, id: u32, value: f32) {
        let whole = value.round().clamp(0.0, 128.0) as u8;
        match id {
            // What is down on the old one would stay down.
            param::CHANNEL if whole.min(16) != self.channel => {
                self.all_notes_off();
                (self.channel, self.used, self.choose) = (whole.min(16), 0, true);
            }
            param::OFFSET => self.offset = value.clamp(-MOST, MOST),
            param::PROGRAM | param::BANK | param::BANK_FINE => {
                let k = (id - param::PROGRAM) as usize;
                self.choose |= self.program[k] != whole;
                self.program[k] = whole;
            }
            param::BEND => self.range = value.clamp(1.0, 48.0),
            _ => {}
        }
    }

    fn all_notes_off(&mut self) {
        for channel in 0..16u8 {
            let mut left = self.down[usize::from(channel)];
            while left != 0 {
                let pitch = left.trailing_zeros() as u8;
                left &= left - 1;
                self.up(0, channel, pitch);
            }
            if self.pedals >> channel & 1 == 1 {
                self.say(0, [0xB0 | channel, 64, 0], 3);
            }
        }
        self.pedals = 0;
        if self.bent || self.wheel != 0.0 {
            (self.wheel, self.tune) = (0.0, 0.0);
            self.bend(0, EVERY_CHANNEL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(p: &mut Box<dyn Plugin>, notes: &[NoteEvent]) -> Vec<(i32, Vec<u8>)> {
        let (mut l, mut r) = ([1.0; 64], [1.0; 64]);
        p.process(&mut l, &mut r, notes);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
        let mut out = Vec::new();
        p.take_sent(&mut |frame, data, len| out.push((frame, data[..usize::from(len)].to_vec())));
        out
    }

    fn on(frame: u32, pitch: u8, channel: u8) -> NoteEvent {
        NoteEvent::On { frame, pitch, velocity: 1.0, channel }
    }

    #[test]
    fn notes_go_out_on_their_channel_or_on_the_one_that_is_set() {
        let mut p = make();
        p.prepare(48_000.0, 64);
        let notes = [on(3, 60, 2), NoteEvent::Off { frame: 9, pitch: 60, channel: 2 }];
        let plain = vec![(3, vec![0x92, 60, 127]), (9, vec![0x82, 60, 64])];
        assert_eq!(said(&mut p, &notes), plain);
        p.set_param(param::CHANNEL, 10.0);
        p.set_param(param::OFFSET, -10.0);
        let moved = vec![(3 - 480, vec![0x99, 60, 127]), (9 - 480, vec![0x89, 60, 64])];
        assert_eq!(said(&mut p, &notes), moved);
    }

    #[test]
    fn whatever_is_down_comes_up_and_only_once() {
        let mut p = make();
        said(&mut p, &[on(0, 60, 0), on(0, 64, 1)]);
        let pedal = NoteEvent::Cc { frame: 0, controller: 64, value: 127, channel: 1 };
        said(&mut p, &[pedal]);
        p.all_notes_off();
        let ends = said(&mut p, &[]);
        let want = [vec![0x80, 60, 64], vec![0x81, 64, 64], vec![0xB1, 64, 0]];
        assert_eq!(ends.iter().map(|e| e.1.clone()).collect::<Vec<_>>(), want);
        p.all_notes_off();
        assert!(said(&mut p, &[]).is_empty());
        // And however much there is to say, the ends of it are said.
        let many: Vec<_> = (0..3000).map(|k| on(0, (k % 128) as u8, 0)).collect();
        said(&mut p, &many);
        p.all_notes_off();
        said(&mut p, &[]);
        p.all_notes_off();
        assert!(said(&mut p, &[]).is_empty());
    }

    #[test]
    fn a_sound_is_asked_for_once_with_its_bank_first() {
        let mut p = make();
        p.set_param(param::CHANNEL, 3.0);
        p.set_param(param::PROGRAM, 5.0);
        p.set_param(param::BANK, 2.0);
        let want = vec![(0, vec![0xB2, 0, 1]), (0, vec![0xC2, 4])];
        assert_eq!(said(&mut p, &[]), want);
        assert!(said(&mut p, &[]).is_empty());
    }

    #[test]
    fn the_only_note_bends_and_one_of_two_does_not() {
        let mut p = make();
        let bend = |pitch, value| NoteEvent::Expression {
            frame: 1,
            pitch,
            which: NoteExpr::Tuning,
            value,
        };
        let one = said(&mut p, &[on(0, 60, 0), bend(60, 1.0)]);
        assert_eq!(one[1].1, [0xE0, 0, 96]);
        // The next starts straight.
        let two = said(&mut p, &[on(2, 62, 0), bend(62, 1.0)]);
        assert_eq!(two, [(2, vec![0xE0, 0, 64]), (2, vec![0x90, 62, 127])]);
    }
}
