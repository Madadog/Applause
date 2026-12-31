//! The effects that make so many notes of every note: a chord, the nearest one
//! in a scale, one that comes again and again, one struck harder, or none.
//!
//! All of them are one thing, a list for every key pressed ([`List`]): which
//! notes, how hard and how much later. What ends the key ends those, each as
//! much later as it began.

use applause_plugin::{NoteEvent, ParamInfo, ShaperId};

use super::clock::Clock;
use super::made::Made;
use super::{chance, rate_names, scale_names, Style, Values, EIGHTH, KEYS, RATES};
use crate::tune::scale::{Notes, Say};

/// One key, a whole chord.
pub mod chord {
    /// Whether the notes are counted in semitones or in steps of the key.
    pub const COUNTS: u32 = 0;
    pub const KEY: u32 = 1;
    pub const SCALE: u32 = 2;
    /// The first of [`NOTES`]: how far from the key pressed, 0 being none.
    pub const NOTE: u32 = 3;
    pub const NOTES: u32 = 5;
    pub const STRUM: u32 = 8;
    pub const WAY: u32 = 9;
    pub const LEVEL: u32 = 10;
    /// Whether the key pressed is itself in what is played.
    pub const ROOT: u32 = 11;

    /// The chords there are a button for: a name, and the notes over the one
    /// pressed, in semitones.
    pub const SHAPES: [(&str, [i32; NOTES as usize]); 16] = [
        ("Octave", [12, 0, 0, 0, 0]),
        ("Fifth", [7, 12, 0, 0, 0]),
        ("Major", [4, 7, 0, 0, 0]),
        ("Minor", [3, 7, 0, 0, 0]),
        ("Sus 2", [2, 7, 0, 0, 0]),
        ("Sus 4", [5, 7, 0, 0, 0]),
        ("Dim", [3, 6, 0, 0, 0]),
        ("Aug", [4, 8, 0, 0, 0]),
        ("7", [4, 7, 10, 0, 0]),
        ("Maj 7", [4, 7, 11, 0, 0]),
        ("Min 7", [3, 7, 10, 0, 0]),
        ("Dim 7", [3, 6, 9, 0, 0]),
        ("Add 9", [4, 7, 14, 0, 0]),
        ("Min 9", [3, 7, 10, 14, 0]),
        ("Maj 9", [4, 7, 11, 14, 0]),
        ("6/9", [4, 7, 9, 14, 0]),
    ];

    /// The same in steps of the key, whatever they come to there.
    pub const STEPS: [(&str, [i32; NOTES as usize]); 8] = [
        ("Third", [2, 0, 0, 0, 0]),
        ("Sixth", [5, 0, 0, 0, 0]),
        ("Triad", [2, 4, 0, 0, 0]),
        ("Open", [4, 9, 0, 0, 0]),
        ("Fourths", [3, 6, 0, 0, 0]),
        ("Seventh", [2, 4, 6, 0, 0]),
        ("Ninth", [2, 4, 6, 8, 0]),
        ("Bass", [-7, 2, 4, 0, 0]),
    ];
}

/// Every note one of a scale.
pub mod scale {
    pub const KEY: u32 = 0;
    pub const SCALE: u32 = 1;
    pub const OTHERS: u32 = 2;
    pub const STEPS: u32 = 3;
}

/// Notes that come again.
pub mod echo {
    pub const RATE: u32 = 0;
    pub const TIMES: u32 = 1;
    pub const FADE: u32 = 2;
    pub const STEP: u32 = 3;
    pub const DRY: u32 = 4;
    /// The most there can be of them.
    pub const MOST: usize = 16;
}

/// How hard notes are struck.
pub mod velocity {
    pub const SOFTEST: u32 = 0;
    pub const HARDEST: u32 = 1;
    pub const CURVE: u32 = 2;
    pub const SPREAD: u32 = 3;
    pub const LATE: u32 = 4;
    pub const CHANCE: u32 = 5;

    /// What a key struck `x` hard is made to be, before what falls by chance.
    pub fn shaped(x: f32, softest: f32, hardest: f32, curve: f32) -> f32 {
        let bent = x.clamp(0.0, 1.0).powf(2f32.powf(-curve / 40.0));
        (softest + (hardest - softest) * bent) / 127.0
    }
}

/// Which keys get through, and where to.
pub mod range {
    pub const LOWEST: u32 = 0;
    pub const HIGHEST: u32 = 1;
    pub const SOFTEST: u32 = 2;
    pub const HARDEST: u32 = 3;
    pub const OTHERS: u32 = 4;
    pub const TRANSPOSE: u32 = 5;
}

/// Notes made of one, at the most: every echo, and the note itself.
const MANY: usize = echo::MOST + 1;

/// Keys that can be down.
const DOWN: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct One {
    pitch: u8,
    /// So many times as hard as the key was struck.
    hard: f32,
    late: i64,
}

/// What is made of a note.
#[derive(Clone, Copy, Debug, Default)]
struct List {
    all: [One; MANY],
    many: usize,
}

impl List {
    fn add(&mut self, pitch: i32, hard: f32, late: i64) {
        // A note that is not on a keyboard is no note, and one twice is once.
        let there = (0..=127).contains(&pitch) && self.many < MANY;
        let twice = |o: &One| i32::from(o.pitch) == pitch && o.late == late;
        if there && !self.of().iter().any(twice) {
            self.all[self.many] = One {
                pitch: pitch as u8,
                hard,
                late,
            };
            self.many += 1;
        }
    }

    fn of(&self) -> &[One] {
        &self.all[..self.many]
    }
}

#[derive(Clone, Copy)]
struct Down {
    pitch: u8,
    channel: u8,
    list: List,
}

pub struct Each {
    id: ShaperId,
    values: Values,
    /// The keys that are down, the newest last.
    down: Vec<Down>,
    /// What is written on the note about to begin, until it does.
    written: Vec<NoteEvent>,
    /// Chords strummed, for the ones that go up and down in turn.
    strummed: usize,
}

fn key_and_scale(at: u32) -> [ParamInfo; 2] {
    [
        ParamInfo::choice(at, "Key", &KEYS, 0.0),
        ParamInfo::choice(at + 1, "Scale", &scale_names(), 1.0),
    ]
}

fn infos(id: ShaperId) -> Vec<ParamInfo> {
    match id {
        ShaperId::Chord => {
            let mut all = vec![ParamInfo::choice(
                chord::COUNTS,
                "Counts in",
                &["Semitones", "Steps of the key"],
                0.0,
            )];
            all.extend(key_and_scale(chord::KEY));
            let at = |k: u32| [4.0, 7.0].get(k as usize).copied().unwrap_or(0.0);
            all.extend((0..chord::NOTES).map(|k| {
                let name = format!("Note {}", k + 2);
                ParamInfo::stepped(chord::NOTE + k, name, -24.0, 24.0, at(k))
            }));
            all.extend([
                ParamInfo::new(chord::STRUM, "Strum", 0.0, 200.0, 0.0),
                ParamInfo::choice(chord::WAY, "Strummed", &["Up", "Down", "Up and down"], 0.0),
                ParamInfo::new(chord::LEVEL, "Added notes", 1.0, 100.0, 100.0),
                ParamInfo::choice(chord::ROOT, "Played note", &["Left out", "Kept"], 1.0),
            ]);
            all
        }
        ShaperId::Scale => {
            let mut all = Vec::from(key_and_scale(scale::KEY));
            let others = ["To the nearest", "Up", "Down", "Left out"];
            all.extend([
                ParamInfo::choice(scale::OTHERS, "Other notes", &others, 0.0),
                ParamInfo::stepped(scale::STEPS, "Steps", -14.0, 14.0, 0.0),
            ]);
            all
        }
        ShaperId::NoteEcho => vec![
            ParamInfo::choice(echo::RATE, "Time", &rate_names(), EIGHTH as f32),
            ParamInfo::stepped(echo::TIMES, "Times", 1.0, echo::MOST as f32, 3.0),
            ParamInfo::new(echo::FADE, "Fades by", 0.0, 90.0, 30.0),
            ParamInfo::stepped(echo::STEP, "Moves by", -12.0, 12.0, 0.0),
            ParamInfo::choice(echo::DRY, "Played note", &["Left out", "Kept"], 1.0),
        ],
        ShaperId::KeyRange => vec![
            ParamInfo::stepped(range::LOWEST, "Lowest key", 0.0, 127.0, 0.0),
            ParamInfo::stepped(range::HIGHEST, "Highest key", 0.0, 127.0, 127.0),
            ParamInfo::stepped(range::SOFTEST, "Softest", 1.0, 127.0, 1.0),
            ParamInfo::stepped(range::HARDEST, "Hardest", 1.0, 127.0, 127.0),
            ParamInfo::choice(
                range::OTHERS,
                "Other keys",
                &["Left out", "Moved by octaves"],
                0.0,
            ),
            ParamInfo::stepped(range::TRANSPOSE, "Transpose", -48.0, 48.0, 0.0),
        ],
        _ => vec![
            ParamInfo::stepped(velocity::SOFTEST, "Softest", 1.0, 127.0, 1.0),
            ParamInfo::stepped(velocity::HARDEST, "Hardest", 1.0, 127.0, 127.0),
            ParamInfo::new(velocity::CURVE, "Curve", -100.0, 100.0, 0.0),
            ParamInfo::new(velocity::SPREAD, "Uneven", 0.0, 100.0, 0.0),
            ParamInfo::new(velocity::LATE, "Loose", 0.0, 50.0, 0.0),
            ParamInfo::new(velocity::CHANCE, "Chance", 0.0, 100.0, 100.0),
        ],
    }
}

impl Each {
    pub fn new(id: ShaperId) -> Self {
        Self {
            id,
            values: Values::new(infos(id)),
            down: Vec::with_capacity(DOWN),
            written: Vec::with_capacity(DOWN),
            strummed: 0,
        }
    }

    /// What is to be played for `pitch`, struck so hard at `frame`.
    fn list(&mut self, pitch: u8, hard: f32, frame: u32, clock: &Clock) -> List {
        let v = &self.values;
        let own = i32::from(pitch);
        let mut list = List::default();
        match self.id {
            ShaperId::Chord => {
                let steps = v.on(chord::COUNTS);
                let notes = Notes::new(
                    v.at(chord::KEY) as u8,
                    v.at(chord::SCALE),
                    &[Say::Scale; 12],
                );
                let root = match steps {
                    true => notes.nearest(own as f32).unwrap_or(own),
                    false => own,
                };
                if v.on(chord::ROOT) {
                    list.add(root, 1.0, 0);
                }
                let level = v.get(chord::LEVEL) / 100.0;
                for k in 0..chord::NOTES {
                    match v.get(chord::NOTE + k) as i32 {
                        0 => {}
                        by if steps => list.add(notes.along(root, by), level, 0),
                        by => list.add(root + by, level, 0),
                    }
                }
                let strum = v.get(chord::STRUM);
                if strum > 0.0 && list.many > 1 {
                    let many = list.many;
                    list.all[..many].sort_unstable_by_key(|o| o.pitch);
                    let piece = clock.at(frame);
                    let down = match v.at(chord::WAY) {
                        0 => false,
                        1 => true,
                        // As a hand goes: down on the beat and up between.
                        _ if piece.playing => (piece.beat_at(frame) * 2.0 + 0.1) as i64 % 2 == 1,
                        _ => self.strummed % 2 == 1,
                    };
                    self.strummed += 1;
                    let gap = f64::from(strum) / 1000.0 / (many - 1) as f64;
                    for (k, one) in list.all[..many].iter_mut().enumerate() {
                        let k = if down { many - 1 - k } else { k };
                        one.late = clock.samples(gap * k as f64);
                    }
                }
            }
            ShaperId::Scale => {
                let notes = Notes::new(
                    v.at(scale::KEY) as u8,
                    v.at(scale::SCALE),
                    &[Say::Scale; 12],
                );
                let to = match v.at(scale::OTHERS) {
                    _ if notes.has(own) => Some(own),
                    0 => notes.nearest(own as f32),
                    1 => Some(notes.along(own, 1)),
                    2 => Some(notes.along(own, -1)),
                    _ => None,
                };
                if let Some(to) = to {
                    list.add(notes.along(to, v.get(scale::STEPS) as i32), 1.0, 0);
                }
            }
            ShaperId::NoteEcho => {
                if v.on(echo::DRY) {
                    list.add(own, 1.0, 0);
                }
                let every = RATES[v.at(echo::RATE).min(RATES.len() - 1)].1;
                let (keeps, by) = (1.0 - v.get(echo::FADE) / 100.0, v.get(echo::STEP) as i32);
                for k in 1..=v.at(echo::TIMES).min(echo::MOST) {
                    let late = clock.at(frame).samples_of(every * k as f64);
                    list.add(own + by * k as i32, keeps.powi(k as i32), late);
                }
            }
            ShaperId::KeyRange => {
                let low = v.get(range::LOWEST).min(v.get(range::HIGHEST)) as i32;
                let high = v.get(range::LOWEST).max(v.get(range::HIGHEST)) as i32;
                let struck = (hard * 127.0).round();
                let soft = v.get(range::SOFTEST).min(v.get(range::HARDEST));
                let loud = v.get(range::SOFTEST).max(v.get(range::HARDEST));
                let mut to = own;
                if v.on(range::OTHERS) {
                    // As far as an octave has room between them.
                    while to < low {
                        to += 12;
                    }
                    while to > high {
                        to -= 12;
                    }
                }
                if (low..=high).contains(&to) && (soft..=loud).contains(&struck) {
                    list.add(to + v.get(range::TRANSPOSE) as i32, 1.0, 0);
                }
            }
            _ => {
                let beat = clock.at(frame).beat_at(frame);
                let falls = |which: u32| chance(beat, which * 128 + u32::from(pitch));
                if falls(1) * 100.0 < v.get(velocity::CHANCE) {
                    let ends = (v.get(velocity::SOFTEST), v.get(velocity::HARDEST));
                    let to = velocity::shaped(hard, ends.0, ends.1, v.get(velocity::CURVE));
                    // As far either way as half of all there is.
                    let off = (falls(2) - 0.5) * v.get(velocity::SPREAD) / 100.0;
                    let to = (to + off).clamp(1.0 / 127.0, 1.0);
                    let late = falls(3) * v.get(velocity::LATE) / 1000.0;
                    list.add(own, to / hard.max(1e-6), clock.samples(late.into()));
                }
            }
        }
        list
    }

    fn press(
        &mut self,
        (pitch, channel): (u8, u8),
        hard: f32,
        frame: u32,
        clock: &Clock,
        made: &mut Made,
    ) {
        let mut list = self.list(pitch, hard, frame, clock);
        for (k, one) in list.all[..list.many].iter_mut().enumerate() {
            let at = i64::from(frame) + one.late;
            for ev in &self.written {
                if let Some(ev) = self.about(*ev, pitch, k, one.pitch) {
                    made.put(at, ev);
                }
            }
            let on = NoteEvent::On {
                frame,
                pitch: one.pitch,
                velocity: (hard * one.hard).clamp(1.0 / 127.0, 1.0),
                channel,
            };
            if !made.put(at, on) {
                // It will not begin, so it is not to end either.
                one.late = i64::MIN;
            }
        }
        self.written.clear();
        if self.down.len() < DOWN {
            self.down.push(Down {
                pitch,
                channel,
                list,
            });
        }
    }

    /// `ev`, which is about the note on `of`, as it is about the `k`th that is
    /// made of it.
    fn about(&self, ev: NoteEvent, of: u8, k: usize, to: u8) -> Option<NoteEvent> {
        match ev {
            NoteEvent::Mark {
                frame,
                pitch,
                part,
                text,
            } if pitch == of => Some(NoteEvent::Mark {
                frame,
                pitch: to,
                part,
                text,
            }),
            NoteEvent::Length {
                frame,
                pitch,
                samples,
            } if pitch == of => Some(NoteEvent::Length {
                frame,
                pitch: to,
                samples,
            }),
            // Each goes over from the one that has its place in the last.
            NoteEvent::Slur { frame, pitch, from } if pitch == of => {
                let last = self.down.iter().rev().find(|d| d.pitch == from)?;
                let from = last.list.of().get(k)?.pitch;
                Some(NoteEvent::Slur {
                    frame,
                    pitch: to,
                    from,
                })
            }
            _ => None,
        }
    }

    fn release(&mut self, (pitch, channel): (u8, u8), frame: u32, made: &mut Made) {
        let own = |d: &Down| d.pitch == pitch && d.channel == channel;
        let Some(k) = self.down.iter().position(own) else {
            // One that was down before this came is let go of as it is.
            made.end_a_stranger(frame.into(), pitch, channel);
            return;
        };
        let list = self.down.remove(k).list;
        for one in list.of().iter().filter(|o| o.late >= 0) {
            let off = NoteEvent::Off {
                frame,
                pitch: one.pitch,
                channel,
            };
            made.put(i64::from(frame) + one.late, off);
        }
    }
}

impl Style for Each {
    fn values(&mut self) -> &mut Values {
        &mut self.values
    }

    fn values_ref(&self) -> &Values {
        &self.values
    }

    fn clear(&mut self) {
        self.down.clear();
        self.written.clear();
        self.strummed = 0;
    }

    fn run(&mut self, notes: &[NoteEvent], clock: &Clock, made: &mut Made) {
        for ev in notes {
            let frame = ev.frame();
            match *ev {
                NoteEvent::On {
                    pitch,
                    velocity,
                    channel,
                    ..
                } if velocity > 0.0 => self.press((pitch, channel), velocity, frame, clock, made),
                NoteEvent::On { pitch, channel, .. } | NoteEvent::Off { pitch, channel, .. } => {
                    self.release((pitch, channel), frame, made);
                }
                NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => {
                    if self.written.first().is_some_and(|w| w.frame() != frame) {
                        self.written.clear();
                    }
                    if self.written.len() < DOWN {
                        self.written.push(*ev);
                    }
                }
                NoteEvent::Expression {
                    pitch,
                    which,
                    value,
                    ..
                } => {
                    let of = self.down.iter().rev().find(|d| d.pitch == pitch);
                    for one in of.iter().flat_map(|d| d.list.of()).filter(|o| o.late >= 0) {
                        let ev = NoteEvent::Expression {
                            frame,
                            pitch: one.pitch,
                            which,
                            value,
                        };
                        made.put(i64::from(frame) + one.late, ev);
                    }
                }
                ev => {
                    made.put(frame.into(), ev);
                }
            }
        }
    }
}
