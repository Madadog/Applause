//! **How many play, and what comes out**: the instrument as a whole, from the
//! notes it is sent to the two sides of its sound.
//!
//! Alone, a [`Player`] is told what there is to play and is heard as they are.
//! Among others every one of them is a player of their own, with their own
//! strings, box and hands: nobody is a copy of anybody. What they do to a note
//! is from [`crowd`](crate::crowd), which of them plays it from
//! [`deal`](super::deal), and what they hold from [`parts`](super::parts).
//!
//! Everybody is told what to do a little after the beat, each in their own
//! time, and in the order in which it was written: so a line stays a line
//! however late somebody is with it.
//!
//! Each of them is one point in the room. What is heard on the left and on the
//! right differs in how loud they are and in nothing else, so that both sides
//! together are what there would have been without any (see
//! [`Seat::sides`](crate::crowd::Seat::sides)), and two guitars all the way
//! over have nothing of each other, which an amplifier for each side needs.

use std::sync::Arc;

use applause_plugin::{Marks, NoteEvent, ParamInfo, Plugin, PluginKind, Slurs, Watch};

use super::beside::{Before, Beside, Played};
use super::course::TICK;
use super::deal::{Dealer, New, Reach, Step, EACH, STEPS};
use super::electric::Electric;
use super::params::{Hands, Overlap, People, Settings, Values, PLAYERS};
use super::parts::KINDS;
use super::player::{Among, Order, Player, Pluck, Press, CHORD, MORE, TOLD};
use super::strum::{self, Act};
use super::ways::{Again, Blow, Length, Mute, Tool};
use super::rig::Chain;
use super::room::Room;
use super::ways::{self, Manner};
use crate::crowd::{Apart, Crowd, Moment, Person, Seat, Seats, Turn};

/// Samples worked out for one after another.
const PART: usize = 256;
/// Seconds without a note after which the next is the first of something.
const REST: f64 = 0.35;

/// What somebody makes of a moment, and then those who are made of them.
type Turns = [Turn; 1 + MORE];

/// One of them, as the others know them.
struct Member {
    who: Person,
    /// Seconds longer it is until they are heard, for sitting further back.
    far: f32,
    /// How loud on either side, and each of those made of them.
    heard: [[f32; 2]; 1 + MORE],
    /// How late they were with the last thing.
    late: f32,
    more: [Beside; MORE],
    others: [Person; MORE],
}

impl Member {
    fn new(rate: f32) -> Self {
        Member {
            who: Person::NOBODY,
            far: 0.0,
            heard: [[0.0; 2]; 1 + MORE],
            late: 0.0,
            more: [Beside::new(rate), Beside::new(rate)],
            others: [Person::NOBODY; MORE],
        }
    }
}

pub struct StringPlayer {
    values: Values,
    s: Settings,
    stale: bool,
    rate: f64,
    now: u64,
    players: Vec<Player>,
    members: Vec<Member>,
    crowd: Crowd,
    dealer: Dealer,
    steps: Vec<Step>,
    /// Notes that begin at one moment, and which that is.
    chord: [Option<Press>; CHORD],
    chord_at: u64,
    /// What is known of every key that is down.
    said: [Press; 128],
    /// Moments so far, when the last was, and when the last key came up.
    which: u32,
    last: Option<u64>,
    let_go: u64,
    down: u32,
    marks: Marks,
    slurs: Slurs,
    /// The keys that come up once those that go on from them are down.
    leaving: u128,
    /// The way the last key switch chose, as a place in the list.
    chosen: Option<usize>,
    /// The coils, and what is behind them: an amplifier for each side, and
    /// where every take has its own a second pair for the third and the fourth.
    electric: [Electric; 2],
    chains: [Chain; 2],
    /// The room all of them are in.
    room: Room,
    takes: bool,
    /// What goes to that second pair, and how much louder it all is after them.
    second: [[f32; PART]; 2],
    after: f32,
    volume: f32,
    /// Samples since anything came out.
    quiet: u32,
    watch: Arc<Watch>,
    tell_at: u64,
    /// The hand that strums a chord that is held, and what each of them makes
    /// of its last stroke.
    hand: strum::Hand,
    strokes: [Turns; PLAYERS],
    #[cfg(test)]
    aside: u32,
}

impl StringPlayer {
    pub fn new() -> Self {
        let values = Values::default();
        let s = Settings::read(&values);
        let mut p = StringPlayer {
            values,
            volume: s.volume,
            s,
            stale: true,
            rate: 48_000.0,
            now: 0,
            players: (0..PLAYERS).map(|k| Player::new(k as u32)).collect(),
            members: Vec::new(),
            crowd: Crowd::new(1, 1, Apart::MACHINE),
            dealer: Dealer::default(),
            steps: Vec::with_capacity(STEPS),
            chord: [None; CHORD],
            chord_at: 0,
            said: [Press::default(); 128],
            which: 0,
            last: None,
            let_go: 0,
            down: 0,
            marks: Marks::default(),
            slurs: Slurs::default(),
            leaving: 0,
            chosen: None,
            electric: [Electric::new(48_000.0), Electric::new(48_000.0)],
            chains: [Chain::new(48_000.0), Chain::new(48_000.0)],
            room: Room::new(48_000.0),
            takes: false,
            second: [[0.0; PART]; 2],
            after: 1.0,
            quiet: u32::MAX,
            watch: Watch::new(TOLD),
            tell_at: 0,
            hand: strum::Hand::new(),
            strokes: [[Turn::PLAIN; 1 + MORE]; PLAYERS],
            #[cfg(test)]
            aside: 0,
        };
        p.catch_up();
        p
    }

    /// Put a whole instrument on it: a preset, or a test's.
    pub fn load(&mut self, params: &[(u32, f32)]) {
        self.values = Values::default();
        for &(id, v) in params {
            self.values.set(id, v);
        }
        self.stale = true;
    }

    /// The strings that sound: which, at what pitch, how loud; the first
    /// player's and then the others'.
    #[cfg(test)]
    pub(super) fn all_there_is(&self) -> Vec<(usize, f32, f32)> {
        self.players.iter().flat_map(Player::all_there_is).collect()
    }

    /// Keys taken to be down, and strings with a hand on them, of everybody.
    #[cfg(test)]
    pub(super) fn holding(&self) -> (usize, usize) {
        let all = self.players.iter().map(Player::holding);
        all.fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }

    /// What anybody still does as if a key were down: see
    /// [`Player::left_on`]. And what is still taken to be down here.
    #[cfg(test)]
    pub(super) fn left_on(&self, floor: f32) -> Vec<String> {
        let mut out = Vec::new();
        let said = (0..128u8).filter(|k| self.is_down(*k)).collect::<Vec<_>>();
        if !said.is_empty() || self.down > 0 || self.chord[0].is_some() {
            out.push(format!("keys {said:?} down, {} counted", self.down));
        }
        let dealt = (0..128u8).filter(|k| self.dealer.playing(*k) > 0);
        if let Some(k) = dealt.clone().next() {
            out.push(format!("key {k} dealt, of {}", dealt.count()));
        }
        // Alone, nobody else plays on: whoever was there before stays as they
        // were until there are others again.
        let n = if self.alone() { 1 } else { self.players.len() };
        for (k, p) in self.players[..n].iter().enumerate() {
            out.extend(p.left_on(floor).into_iter().map(|w| format!("{k}: {w}")));
        }
        out
    }

    /// Silence everybody's strings that only ring along.
    #[cfg(test)]
    pub(super) fn hush_along(&mut self) {
        self.players.iter_mut().for_each(Player::hush_along);
    }

    /// The strings of each of them that sound.
    #[cfg(test)]
    pub(super) fn each(&self) -> Vec<Vec<(usize, f32, f32)>> {
        let there = &self.players[..self.s.people.count];
        there.iter().map(Player::all_there_is).collect()
    }

    /// These go on playing, a bit each, and are not heard.
    #[cfg(test)]
    pub(super) fn set_aside(&mut self, who: u32) {
        self.aside = who;
    }

    /// Nobody else is there, nor anybody made of who is.
    fn alone(&self) -> bool {
        self.s.people.count == 1 && self.s.people.each == 1
    }

    /// Whether there can be a hand that strums: on a neck whose strings are
    /// plucked, that everybody there has the same of.
    fn strums(&self) -> bool {
        let s = &self.s;
        let plucked = !matches!(s.tool, Tool::Bow | Tool::Magnet | Tool::Hammer | Tool::Tangent);
        let same = KINDS[s.people.kind].parts.len() <= 1 || s.people.count == 1;
        s.hands == Hands::Neck && plucked && same && !(s.people.divided && s.people.count > 1)
    }

    /// What the strumming hand does is told to everybody, each a little after
    /// the beat in their own time.
    fn strum(&mut self, at: u64, act: Act) {
        let n = self.s.people.count;
        let alone = self.alone();
        match act {
            Act::Release(string) => {
                for (k, p) in self.players[..n].iter_mut().enumerate() {
                    let late = if alone { 0.0 } else { self.members[k].late };
                    p.order(at + samples(late, self.rate), Order::Release(string));
                }
            }
            Act::Pluck {
                string,
                pitch,
                velocity,
                loud,
                down,
                mute,
                tremolo,
                first,
            } => {
                if first && !alone {
                    self.strokes = self.turns(at);
                    for (m, [t, ..]) in self.members.iter_mut().zip(&self.strokes).take(n) {
                        m.late = t.late + m.far;
                    }
                }
                let usual = match self.chosen {
                    Some(n) => Manner::of(n),
                    None => self.s.way,
                };
                let mut m = Manner {
                    down: Some(down),
                    // What needs a whole chord at once, or no stroke at all,
                    // is not for a hand that goes string by string.
                    again: match usual.again {
                        Again::Tremolo | Again::Trill => usual.again,
                        _ => Again::Once,
                    },
                    blow: match usual.blow {
                        Blow::Scrape => Blow::None,
                        other => other,
                    },
                    rake: false,
                    ..usual
                };
                if mute != Mute::Open {
                    m.mute = mute;
                }
                if mute == Mute::Dead {
                    m.length = Length::Short;
                }
                if tremolo {
                    m.again = Again::Tremolo;
                }
                for (k, p) in self.players[..n].iter_mut().enumerate() {
                    let (turn, others, far) = match alone {
                        true => (Turn::PLAIN, [Turn::PLAIN; MORE], 0.0),
                        false => {
                            let [turn, others @ ..] = self.strokes[k];
                            (turn, others, self.members[k].far)
                        }
                    };
                    let pluck = Pluck {
                        string,
                        pitch,
                        velocity,
                        loud,
                        down,
                        m,
                        turn,
                        first: first.then_some(others),
                    };
                    let when = at + samples(turn.late + far, self.rate);
                    p.order(when, Order::Pluck(pluck));
                }
            }
        }
    }

    /// The hand, up to `to`.
    fn hand_on(&mut self, to: u64) {
        let mut hand = std::mem::take(&mut self.hand);
        hand.run(to, &mut |at, act| self.strum(at, act));
        self.hand = hand;
    }

    /// There is a coil, or something behind one.
    fn amplified(&self) -> bool {
        self.electric[0].on() || self.chains[0].on()
    }

    fn catch_up(&mut self) {
        // There is nobody yet to tell.
        if self.members.is_empty() || !std::mem::take(&mut self.stale) {
            return;
        }
        let s = Settings::read(&self.values);
        let was = std::mem::replace(&mut self.s, s);
        if was.way != self.s.way || ways::kinds(&self.values).0 == 0 {
            self.chosen = None;
        }
        self.electric.iter_mut().for_each(|e| e.set(self.s.coil));
        self.chains.iter_mut().for_each(|c| c.set(self.s.rig));
        self.room.set(self.s.room);
        let (a, b) = (was.people, self.s.people);
        if (a.count, a.kind, a.divided, a.each) != (b.count, b.kind, b.divided, b.each) {
            // Others, or who know their parts differently: nobody goes on with
            // what somebody else was in the middle of.
            self.leave_off(None);
        }
        if a.each != b.each {
            // Nor does anybody who is made of another, and was not there.
            let all = self.members.iter_mut().flat_map(|m| &mut m.more);
            all.for_each(Beside::clear);
        }
        let hand = strum::Set {
            mode: match self.strums() {
                true => self.s.hand.mode,
                false => strum::Mode::Off,
            },
            ..self.s.hand
        };
        let had = self.hand.on();
        let stop = self.hand.become_a(hand, &self.s.strings);
        if !had && self.hand.on() {
            // Keys that are down are a chord from now on, and no key will
            // let go of the notes they were.
            self.leave_off(None);
        }
        if stop {
            // Another hand, or none: what the last one had going is let go of.
            let n = self.s.people.count;
            for p in &mut self.players[..n] {
                p.order(self.now, Order::Release(strum::ALL));
            }
        }
        if self.alone() {
            self.players[0].become_a(self.s.clone(), None);
            return;
        }
        self.gather();
    }

    /// Everybody as they are now: who, with what, and where.
    fn gather(&mut self) {
        let s = &self.s;
        let people = s.people;
        let n = people.count;
        let apart = Apart::players(people.loose);
        // The scatter of pitch is in cents where the others are in how good
        // they are, at what is usual.
        let usual = Apart::players(0.5).out_of_tune();
        let apart = apart.in_tune(people.apart / usual);
        let heads;
        (self.crowd, heads) = crowds(&people, apart);
        let kind = &KINDS[people.kind];
        let mut reach = [Reach::default(); PLAYERS];
        let mut all = 0.0;
        for k in 0..n {
            let (part, ..) = kind.part(k, n);
            let who = self.crowd.person(k);
            let mut own = s.clone();
            part.dress(&mut own);
            reach[k] = Self::reach(&own, part.home, kind.parts.len() > 1);

            // Somebody else's instrument: how old its strings are, how large its
            // box came out, and where this one likes to play on it.
            let t = |what: u32| people.unlike * self.crowd.trait_of(k, what);
            own.body.size *= 1.0 + 0.022 * t(0);
            own.body.ring *= 2f32.powf(0.12 * t(1));
            own.body.tilt += 0.7 * t(2) + 0.5 * who.bright;
            own.ring *= 2f32.powf(0.12 * t(3));
            own.highs *= 2f32.powf(0.3 * t(4));
            own.stiff *= 2f32.powf(0.12 * t(5));
            own.hard = (own.hard + 0.04 * t(6)).clamp(0.0, 1.0);
            own.place = (own.place * (1.0 + 0.06 * t(7))).clamp(0.005, 0.5);
            own.bow_pressure = (own.bow_pressure + 0.03 * t(8)).clamp(0.0, 1.0);
            own.strum *= 2f32.powf(0.3 * t(9));
            own.width = 0.0;

            let seat = |head: usize| seat(&people, &self.crowd, &heads, k, head);
            let first = seat(0);
            // An amplifier is where it is, whoever plays into it.
            let there = if s.electric {
                Seat { back: 0.0, ..first }
            } else {
                first
            };
            own.body.tilt += there.dull();
            let among = Among {
                apart,
                rate: who.rate,
                depth: who.depth,
            };
            let loud = crate::db2lin(part.loud);
            let mut heard = [[0.0; 2]; 1 + MORE];
            for (head, heard) in heard[..people.each].iter_mut().enumerate() {
                let at = seat(head);
                let far = if s.electric { 1.0 } else { at.loud() };
                let g = far * loud;
                all += g * g;
                *heard = at.sides(s.width).map(|x| x * g);
            }
            let m = &mut self.members[k];
            (m.who, m.far, m.heard) = (who, there.late(), heard);
            for (j, (more, other)) in m.more.iter_mut().zip(&mut m.others).enumerate() {
                let head = n + k + j * n;
                *other = self.crowd.person(head);
                let odd = |what| people.unlike * self.crowd.trait_of(head, what);
                more.become_a(*other, odd(0), odd(1));
            }
            self.players[k].become_a(own, Some(among));
        }
        // As loud as one of them: people who are not together add up by their
        // power.
        let g = 1.0 / f32::sqrt(all).max(1e-3);
        // Every take of a guitar has its own amplifier, and is as loud in front
        // of it as if it were the only one, or it would not be driven as hard.
        self.takes = self.amplified() && people.seats == Seats::Sides && n <= 4;
        let heard = self.members[..n]
            .iter()
            .flat_map(|m| m.heard.iter().flatten());
        let most = heard.fold(0.0f32, |a, b| a.max(*b)).max(1e-3);
        let before = if self.takes { 1.0 / most } else { g };
        self.after = g / before;
        for m in &mut self.members[..n] {
            m.heard.iter_mut().flatten().for_each(|x| *x *= before);
        }
        let line = self.s.overlap != Overlap::Ring && self.s.hands == Hands::Neck;
        let crowd = self.crowd;
        self.dealer.set(&reach[..n], |k| crowd.spread(k), line);
    }

    /// What somebody can play who has `s`.
    fn reach(s: &Settings, home: (f32, f32), parts: bool) -> Reach {
        let mut r = Reach::default();
        match s.hands {
            Hands::Neck => {
                let own = s.strings.played();
                r.count = own.len();
                r.strings[..own.len()].copy_from_slice(own);
                r.strings[..own.len()].sort_unstable_by(f32::total_cmp);
                r.frets = s.frets;
                r.from = r.strings[0];
                r.to = r.strings[own.len() - 1] + s.frets;
            }
            // Four fingers of either hand.
            Hands::Keys => r.fingers = 8,
            Hands::Any => r.fingers = EACH,
        }
        if parts {
            (r.from, r.to) = home;
        }
        r
    }

    // -- what is to be played -----------------------------------------------

    fn event(&mut self, e: &NoteEvent, at: u64) {
        match *e {
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                ..
            } if velocity > 0.0 => {
                let from = self.slurs.arrives(pitch);
                if let Some((_, n, _)) = ways::switches(&self.values).find(|s| s.0 == pitch) {
                    self.chosen = Some(n);
                    self.tell_way();
                    self.leave(at);
                    return;
                }
                if self.hand.on() {
                    let sounds = f32::from(pitch) + self.s.transpose;
                    let mut hand = std::mem::take(&mut self.hand);
                    hand.key_on(at, pitch, sounds, velocity, &mut |at, act| self.strum(at, act));
                    self.hand = hand;
                    return;
                }
                let usual = match self.chosen {
                    Some(n) => Manner::of(n),
                    None => self.s.way,
                };
                let p = Press {
                    key: pitch,
                    pitch: f32::from(pitch) + self.s.transpose,
                    velocity,
                    m: usual.with(self.marks.of(frame, pitch)),
                    lasts: self.marks.length(frame, pitch),
                    from,
                    ..Press::default()
                };
                // The same key twice at once is once.
                let same = |c: &Option<Press>| c.is_some_and(|c| c.key == pitch);
                if !self.chord.iter().any(same) {
                    if let Some(free) = self.chord.iter_mut().find(|c| c.is_none()) {
                        *free = Some(p);
                        self.chord_at = at;
                    }
                }
            }
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } if self.hand.on() => {
                let mut hand = std::mem::take(&mut self.hand);
                hand.key_off(at, pitch, &mut |at, act| self.strum(at, act));
                self.hand = hand;
            }
            // The pedal keeps the chord for a hand that strums, and is not a
            // damper's.
            NoteEvent::Cc {
                controller: 64,
                value,
                ..
            } if self.hand.on() => {
                let mut hand = std::mem::take(&mut self.hand);
                hand.pedal(at, value >= 64, &mut |at, act| self.strum(at, act));
                self.hand = hand;
            }
            // The string it was on is wanted for the next note, and comes free when
            // that has begun.
            NoteEvent::Off { pitch, .. } if self.slurs.leaves(pitch) => {
                self.leaving |= 1 << (pitch & 127);
            }
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => {
                let same = |c: &Option<Press>| c.is_some_and(|c| c.key == pitch);
                if self.chord.iter().any(same) {
                    self.deal();
                }
                self.lift(pitch, at);
            }
            NoteEvent::Cc {
                controller: 120 | 123,
                ..
            } => self.leave_off(Some(at)),
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::ProgramChange { .. } => {
            }
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                let mut chord = self.chord.iter_mut().flatten();
                if let Some(p) = chord.find(|p| p.key == pitch) {
                    // It is to begin, and begins with it.
                    p.hear(which, value);
                    return;
                }
                // Whoever joins in later has it too.
                if let Some(p) = self.said.get_mut(usize::from(pitch)) {
                    p.hear(which, value);
                }
                self.tell_all(e, at);
            }
            _ => self.tell_all(e, at),
        }
    }

    /// Everybody hears it, as late as they are with what they play.
    fn tell_all(&mut self, e: &NoteEvent, at: u64) {
        let n = self.s.people.count;
        for (p, m) in self.players[..n].iter_mut().zip(&self.members) {
            let late = if n > 1 { m.late } else { 0.0 };
            p.order(at + samples(late, self.rate), Order::Hear(*e));
        }
    }

    /// Every note that begins at one moment: who plays it, and when.
    fn deal(&mut self) {
        let mut notes = [Press::default(); CHORD];
        let mut n = 0;
        for p in self.chord.iter_mut().filter_map(Option::take) {
            notes[n] = p;
            n += 1;
        }
        let notes = &mut notes[..n];
        let at = self.chord_at;
        if notes.is_empty() {
            return;
        }
        for p in notes.iter() {
            // Two lines that change places: this key comes up before it is
            // struck again, and not after.
            if self.leaving & 1 << (p.key & 127) != 0 {
                self.leaving &= !(1 << (p.key & 127));
                self.lift(p.key, at);
            }
        }
        self.begin(at, notes);
        self.leave(at);
    }

    /// The keys come up that other notes have gone on from.
    fn leave(&mut self, at: u64) {
        while self.leaving != 0 {
            let key = self.leaving.trailing_zeros() as u8;
            self.leaving &= self.leaving - 1;
            self.lift(key, at);
        }
    }

    fn begin(&mut self, at: u64, notes: &mut [Press]) {
        let n = notes.len();
        if self.alone() {
            for p in notes {
                self.players[0].order(at, Order::Press(*p));
            }
            return;
        }
        notes.sort_unstable_by(|a, b| a.pitch.total_cmp(&b.pitch));
        for p in notes.iter() {
            // Down already: it has to come up first.
            if self.is_down(p.key) {
                self.lift(p.key, at);
            }
        }
        let turns = self.turns(at);
        for p in notes.iter() {
            self.said[usize::from(p.key)] = *p;
            self.down += 1;
        }
        let count = self.s.people.count;
        if self.s.people.divided {
            let mut new = [New {
                key: 0,
                pitch: 0.0,
                ends: None,
            }; CHORD];
            for (n, p) in new.iter_mut().zip(notes.iter()) {
                *n = New {
                    key: p.key,
                    pitch: p.pitch,
                    ends: p.lasts.map(|l| at + u64::from(l)),
                };
            }
            self.steps.clear();
            self.dealer.begin(at, &new[..n], &mut self.steps);
            self.do_steps(at, &turns);
        } else {
            let kind = &KINDS[self.s.people.kind];
            for p in notes.iter() {
                let far = |k: usize| {
                    let (lo, hi) = kind.part(k, count).0.home;
                    (lo - p.pitch).max(p.pitch - hi).max(0.0)
                };
                // Whoever is at home there, or else who is nearest.
                let near = (0..count).map(far).fold(f32::INFINITY, f32::min);
                for k in (0..count).filter(|k| far(*k) <= near) {
                    self.tell_to(k, at, *p, &turns[k]);
                }
            }
        }
        for (m, [t, ..]) in self.members.iter_mut().zip(&turns).take(count) {
            m.late = t.late + m.far;
        }
    }

    fn is_down(&self, key: u8) -> bool {
        self.said[usize::from(key)].velocity > 0.0
    }

    /// What each of them makes of the next moment.
    fn turns(&mut self, at: u64) -> [Turns; PLAYERS] {
        let since = |t: u64| at.saturating_sub(t) as f64 / self.rate;
        let gap = self.last.map_or(f64::INFINITY, since);
        let rested = self.down == 0 && gap > REST && since(self.let_go) > 0.5 * REST;
        let m = Moment {
            which: self.which,
            gap: gap.min(10.0) as f32,
            rested: rested || self.last.is_none(),
        };
        self.which = self.which.wrapping_add(1);
        self.last = Some(at);
        self.turns_of(m)
    }

    /// What each of them makes of `m`, and those who are made of them.
    fn turns_of(&self, m: Moment) -> [Turns; PLAYERS] {
        let (n, each) = (self.s.people.count, self.s.people.each);
        let mut out = [[Turn::PLAIN; 1 + MORE]; PLAYERS];
        for (k, (out, who)) in out.iter_mut().zip(&self.members).take(n).enumerate() {
            out[0] = self.crowd.note(k, &who.who, m);
            for (j, other) in who.others[..each - 1].iter().enumerate() {
                out[1 + j] = self.crowd.note(n + k + j * n, other, m);
            }
        }
        out
    }

    fn tell_to(&mut self, k: usize, at: u64, p: Press, turns: &Turns) {
        let [turn, others @ ..] = *turns;
        let when = at + samples(turn.late + self.members[k].far, self.rate);
        let p = Press { turn, others, ..p };
        self.players[k].order(when, Order::Press(p));
    }

    fn do_steps(&mut self, at: u64, turns: &[Turns; PLAYERS]) {
        for n in 0..self.steps.len() {
            match self.steps[n] {
                Step::Press { who, key, beside } => {
                    let p = Press {
                        beside,
                        ..self.said[usize::from(key)]
                    };
                    self.tell_to(who, at, p, &turns[who]);
                }
                Step::Leave { who, from, key } => {
                    let p = self.said[usize::from(key)];
                    if !self.players[who].instead(from, p, at) {
                        self.tell_to(who, at, p, &turns[who]);
                        self.stop(who, from, at, &turns[who]);
                    }
                }
                Step::Lift { who, key } => self.stop(who, key, at, &turns[who]),
            }
        }
    }

    fn stop(&mut self, who: usize, key: u8, at: u64, [turn, ..]: &Turns) {
        let after = self.members[who].far + turn.lets_go;
        self.players[who].order(at + samples(after, self.rate), Order::Lift(key));
    }

    /// This key has come up.
    fn lift(&mut self, key: u8, at: u64) {
        if self.alone() {
            self.players[0].order(at, Order::Lift(key));
            return;
        }
        if !self.is_down(key) {
            return;
        }
        self.said[usize::from(key)].velocity = 0.0;
        self.down = self.down.saturating_sub(1);
        self.let_go = at;
        // Each ends it in their own way.
        let m = Moment {
            which: self.which ^ 0x4000_0000 ^ (u32::from(key) << 16),
            gap: 0.5,
            rested: false,
        };
        let turns = self.turns_of(m);
        if self.s.people.divided {
            self.steps.clear();
            self.dealer.end(at, key, &mut self.steps);
            self.do_steps(at, &turns);
        } else {
            for (k, t) in turns[..self.s.people.count].iter().enumerate() {
                self.stop(k, key, at, t);
            }
        }
    }

    /// Everybody stops: when `at` comes, or else now.
    fn leave_off(&mut self, at: Option<u64>) {
        for p in &mut self.players {
            match at {
                Some(at) => p.leave_off_at(at),
                None => p.leave_off(),
            }
        }
        self.members.iter_mut().for_each(|m| m.late = 0.0);
        self.dealer.clear();
        self.hand.forget();
        self.chord = [None; CHORD];
        self.leaving = 0;
        self.said = [Press::default(); 128];
        self.down = 0;
        // Once more from the top, they are late where they were late.
        (self.which, self.last) = (0, None);
    }

    // -- what is heard ------------------------------------------------------

    /// The next of everybody from `now` on, up to [`PART`] samples. Whether
    /// there is any.
    fn everybody(&mut self, now: u64, l: &mut [f32], r: &mut [f32]) -> bool {
        if self.alone() {
            return self.players[0].play(now, l, r, None);
        }
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        let mut heard = false;
        let people = self.s.people;
        let second = &mut self.second;
        let both = self.takes && people.count > 2;
        if both {
            second.iter_mut().for_each(|x| x[..n].fill(0.0));
        }
        for (k, (p, m)) in self.players.iter_mut().zip(&mut self.members).enumerate() {
            let (mut x, mut y, mut bent) = ([0.0f32; PART], [0.0f32; PART], [[0.0f32; 2]; PART]);
            let (x, y, bent) = (&mut x[..n], &mut y[..n], &mut bent[..n]);
            let made = k < people.count && people.each > 1;
            let plays = p.play(now, x, y, made.then_some(&mut *bent));
            for b in p.begun() {
                for (more, turn) in m.more.iter_mut().zip(&b.others).take(people.each - 1) {
                    more.begin(b.at, turn, b.late, Before::Heard);
                }
            }
            if !plays {
                continue;
            }
            heard = true;
            #[cfg(test)]
            if self.aside & (1 << k) != 0 {
                continue;
            }
            for (x, y) in x.iter_mut().zip(&*y) {
                *x = 0.5 * (*x + y);
            }
            let [c, d] = &mut *second;
            let (l, r) = match both && k > 1 {
                true => (&mut c[..n], &mut d[..n]),
                false => (&mut *l, &mut *r),
            };
            let mut add = |x: &[f32], [a, b]: [f32; 2]| {
                for ((l, r), x) in l.iter_mut().zip(r.iter_mut()).zip(x) {
                    *l += a * x;
                    *r += b * x;
                }
            };
            // Whoever is not there any more is heard from where they were.
            add(x, m.heard[0]);
            if !made {
                continue;
            }
            let (up, rate) = p.shakes();
            for (j, more) in m.more[..people.each - 1].iter_mut().enumerate() {
                let parts = x.chunks(TICK).zip(bent.chunks(TICK));
                for (n, ((x, bent), y)) in parts.zip(y.chunks_mut(TICK)).enumerate() {
                    let played = Played {
                        from: now + (n * TICK) as u64,
                        sound: x,
                        bent,
                        up,
                        rate,
                    };
                    more.run(&played, &self.crowd.apart, y);
                }
                add(y, m.heard[1 + j]);
            }
        }
        heard
    }

    fn loudness(&self) -> f32 {
        let after = if self.alone() { 1.0 } else { self.after };
        self.s.volume * after
    }

    /// Through the amplifier, and as loud as it is to be.
    fn out(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        if self.amplified() {
            // Everybody has the same foot: whoever plays sends one wheel.
            let foot = self.players[0].treadle();
            let [one, two] = &mut self.electric;
            let [first, other] = &mut self.chains;
            through(one, first, foot, l, r);
            if self.takes && self.s.people.count > 2 {
                let [c, d] = &mut self.second;
                through(two, other, foot, &mut c[..n], &mut d[..n]);
                for (x, y) in l.iter_mut().zip(&*c).chain(r.iter_mut().zip(&*d)) {
                    *x += y;
                }
            }
        }
        let to = self.loudness();
        let near = 1.0 - (-(n as f32) / (0.005 * self.rate) as f32).exp();
        let next = self.volume + (to - self.volume) * near;
        let next = if (next - to).abs() < 1e-5 * to {
            to
        } else {
            next
        };
        let step = (next - self.volume) / n as f32;
        let (a, b) = (
            (1.0 - self.s.pan).min(1.0) * 0.5,
            (1.0 + self.s.pan).min(1.0) * 0.5,
        );
        let mut g = self.volume;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            g += step;
            *l *= g * a;
            *r *= g * b;
        }
        self.volume = next;
    }

    // -- for whoever is watching --------------------------------------------

    fn tell_way(&self) {
        if self.watch.on() {
            let n = self.chosen.map_or(-1.0, |n| n as f32);
            self.watch
                .tell(&[0.0, n, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        }
    }

    /// Tell who is looking, if it is time to.
    fn said(&mut self) {
        if self.watch.on() && self.now >= self.tell_at {
            self.tell_way();
            let n = self.s.people.count;
            // As many as can be seen anyway, and somebody from everybody.
            let most = if n == 1 { 24 } else { (48 / n).max(4) };
            for (k, p) in self.players[..n].iter().enumerate() {
                p.tell(&self.watch, k, most);
            }
            self.tell_at = self.now + (0.012 * self.rate) as u64;
        }
    }
}

/// Through the coil and whatever is behind it, with `foot` on the wah.
fn through(
    coil: &mut Electric,
    chain: &mut Chain,
    foot: Option<f32>,
    l: &mut [f32],
    r: &mut [f32],
) {
    for (l, r) in l.chunks_mut(TICK).zip(r.chunks_mut(TICK)) {
        coil.run(l, r);
        if chain.on() {
            chain.run(l, r, foot);
        }
    }
}

/// Those who play, and all who are heard, where some are made of others.
fn crowds(people: &People, apart: Apart) -> (Crowd, Crowd) {
    let of = |n: usize| Crowd::new(people.who, n, apart);
    (of(people.count), of(people.count * people.each))
}

/// Where `head` of player `k` sits: 0 for the player, and then whoever is made
/// of what that one plays.
fn seat(people: &People, crowd: &Crowd, heads: &Crowd, k: usize, head: usize) -> Seat {
    let (part, nth, of) = KINDS[people.kind].part(k, people.count);
    let (lo, hi) = part.across;
    let seat = match people.seats {
        // Whoever is made of one player is on the side that one is on.
        Seats::Sides => crowd.seat(k, Seats::Sides),
        how => {
            let here = Crowd {
                seed: heads.seed.wrapping_add(lo.to_bits()),
                count: of * people.each,
                ..*heads
            };
            here.seat(nth * people.each + head, how)
        }
    };
    Seat {
        across: match people.seats {
            Seats::Sides => seat.across,
            _ => 0.5 * (lo + hi) + 0.5 * (hi - lo) * seat.across,
        },
        back: (seat.back + part.back) * people.deep,
    }
}

/// Somebody there, for a picture of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sits {
    /// Which player it is, or whose playing this one is made of.
    pub who: usize,
    pub made: bool,
    pub part: &'static str,
    /// The how manieth of their part.
    pub nth: usize,
    /// From -1 on the left to 1, as they are heard, and how many metres back.
    pub across: f32,
    pub back: f32,
}

/// Who sits where, with everything as `v` has it: the players in their order,
/// each followed by those that are made of them.
pub fn seats(v: &Values) -> Vec<Sits> {
    let s = Settings::read(v);
    let people = s.people;
    let (crowd, heads) = crowds(&people, Apart::players(people.loose));
    let mut all = Vec::new();
    for who in 0..people.count {
        let (part, nth, _) = KINDS[people.kind].part(who, people.count);
        for head in 0..people.each {
            let at = match people.count * people.each {
                1 => Seat::default(),
                _ => seat(&people, &crowd, &heads, who, head),
            };
            all.push(Sits {
                who,
                made: head > 0,
                part: part.name,
                nth,
                across: (s.width * at.across).clamp(-1.0, 1.0),
                back: at.back,
            });
        }
    }
    all
}

fn samples(seconds: f32, rate: f64) -> u64 {
    (f64::from(seconds) * rate) as u64
}

impl Default for StringPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for StringPlayer {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Strings"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.rate = f64::from(sample_rate.clamp(8000.0, 400_000.0));
        self.players.iter_mut().for_each(|p| p.prepare(self.rate));
        let rate = self.rate as f32;
        self.members = (0..PLAYERS).map(|_| Member::new(rate)).collect();
        self.dealer.at_rate(self.rate);
        self.leave_off(None);
        self.hand.prepare(self.rate);
        self.chosen = None;
        self.now = 0;
        self.electric = [Electric::new(sample_rate), Electric::new(sample_rate)];
        self.chains = [Chain::new(sample_rate), Chain::new(sample_rate)];
        self.room = Room::new(sample_rate);
        self.room.set(self.s.room);
        self.quiet = u32::MAX;
        self.stale = true;
        self.catch_up();
        self.volume = self.loudness();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.catch_up();
        let n = l.len().min(r.len());
        for e in notes {
            let at = self.now + u64::from(e.frame());
            if self.chord[0].is_some() && at != self.chord_at {
                self.deal();
            }
            self.marks.hear(e);
            if self.hand.on() {
                self.hand_on(at);
            }
            self.event(e, at);
        }
        self.deal();
        self.marks.forget();
        match self.hand.on() {
            true => self.hand_on(self.now + n as u64),
            false => self.hand.skip(self.now + n as u64),
        }
        self.hand.heard();
        let parts = l[..n].chunks_mut(PART).zip(r[..n].chunks_mut(PART));
        for (k, (l, r)) in parts.enumerate() {
            self.quiet = match self.everybody(self.now + (k * PART) as u64, l, r) {
                true => 0,
                false => self.quiet.saturating_add(l.len() as u32),
            };
            if self.quiet > 0 {
                // Nothing for a while: nothing to turn up or down either.
                self.electric.iter_mut().for_each(Electric::clear);
                self.chains.iter_mut().for_each(Chain::clear);
                self.volume = self.loudness();
                if self.room.rings() {
                    // Nobody plays, and the room has not finished.
                    l.fill(0.0);
                    r.fill(0.0);
                    self.room.run(l, r);
                }
            } else {
                self.out(l, r);
                self.room.run(l, r);
            }
        }
        self.now += n as u64;
        self.said();
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.stale |= self.values.set(id, value);
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[applause_plugin::SongPosition]) {
        self.hand.song(self.now, song);
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.leave_off(None);
    }
}
