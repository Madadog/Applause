//! **How many play, and what comes out**: the instrument as a whole, from the
//! notes it is sent to the two sides of its sound.
//!
//! Nobody has more than one breath, so a [`Player`] plays one note at a time
//! and there have to be as many of them as there are notes. Which is done in
//! two ways.
//!
//! * **One instrument** ([`Solo`]) plays a line: a note that begins while
//!   another is held goes on from it. Keys that go down together are a chord,
//!   and a chord is more people with the same instrument, for as long as it
//!   lasts; so nothing that is played is left out, and nothing has to be said
//!   first. It can be told to give everybody a note of their own whatever
//!   overlaps.
//! * **An ensemble** divides what there is as people do: who takes which note
//!   is from [`deal`](crate::strings::deal), what they do to it from
//!   [`crowd`](crate::crowd), and what they hold from [`parts`](super::parts).
//!   A chord with more notes than people is played all the same: somebody comes
//!   in from outside for the ones in the middle.
//!
//! Everybody is told what to do a little after the beat, each in their own
//! time, and in the order in which it was written.
//!
//! Each of them is one point in the room, and what is heard on the left and on
//! the right differs in how loud they are and in nothing else.

use std::sync::Arc;

use applause_plugin::{Marks, NoteEvent, ParamInfo, Plugin, PluginKind, Slurs, Watch};

use super::params::{Overlap, People, Settings, Values, PLAYERS};
use super::parts::{self, KINDS, PARTS};
use super::player::{self, Among, Order, Player, Press, MORE, PART, TOLD};
use super::ways::{self, Begin, Manner};
use crate::crowd::{Apart, Crowd, Moment, Person, Seat, Seats, Turn};
use crate::parts::wide::Path;
use crate::strings::beside::{Before, Beside, Played};
use crate::strings::course::TICK;
use crate::strings::deal::{Dealer, New, Reach, Step, STEPS};
use crate::strings::room::Room;
use crate::strings::Sits;

/// Notes that begin together.
const CHORD: usize = 32;
/// Seconds without a note after which the next is the first of something.
const REST: f64 = 0.35;

/// What a player makes of a moment, and those who are made of that player.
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

/// Keys one of them can have down, of which the last is heard.
const KEYS: usize = 16;

/// What somebody has who plays by themselves.
#[derive(Clone, Copy, Debug)]
struct Line {
    keys: [(u8, f32); KEYS],
    n: usize,
    /// Its keys are up, and the pedal is down.
    kept: bool,
    pitch: f32,
    /// When it last began something, and when it let go.
    begun: Option<u64>,
}

impl Line {
    const NONE: Line = Line {
        keys: [(0, 0.0); KEYS],
        n: 0,
        kept: false,
        pitch: 60.0,
        begun: None,
    };

    fn busy(&self) -> bool {
        self.n > 0 || self.kept
    }

    fn take(&mut self, key: u8, pitch: f32, at: u64) {
        self.leave(key);
        if self.n == KEYS {
            self.keys.rotate_left(1);
            self.n -= 1;
        }
        self.keys[self.n] = (key, pitch);
        self.n += 1;
        (self.pitch, self.begun, self.kept) = (pitch, Some(at), false);
    }

    /// Whether it had this key.
    fn leave(&mut self, key: u8) -> bool {
        let Some(i) = self.keys[..self.n].iter().position(|k| k.0 == key) else {
            return false;
        };
        self.keys[i..self.n].rotate_left(1);
        self.n -= 1;
        if self.n > 0 {
            self.pitch = self.keys[self.n - 1].1;
        }
        true
    }
}

/// One instrument, and as many more of the same as a chord needs.
#[derive(Clone, Debug)]
struct Solo {
    lines: [Line; PLAYERS],
    pedal: bool,
}

impl Solo {
    const NEW: Solo = Solo {
        lines: [Line::NONE; PLAYERS],
        pedal: false,
    };

    /// Who plays a note that begins at `at`, and which key they leave for it if
    /// they do not go back to it. `together` is how many samples apart notes may
    /// begin and still be a chord.
    fn press(
        &mut self,
        key: u8,
        pitch: f32,
        at: u64,
        how: Overlap,
        together: u64,
    ) -> (usize, Option<u8>) {
        // What has begun just now is of the same chord, and stays.
        let now = |l: &Line| l.n > 0 && l.begun.is_some_and(|b| b + together >= at);
        let far = |l: &Line| (l.pitch - pitch).abs();
        let all = || self.lines.iter().enumerate();
        let nearest = |of: &dyn Fn(&Line) -> bool| {
            let some = all().filter(|(_, l)| of(l));
            let best = some.min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
            best.map(|b| b.0)
        };
        let goes_on = match how {
            Overlap::Together => None,
            _ => nearest(&|l| l.busy() && !now(l)),
        };
        let free = all().find(|(_, l)| !l.busy()).map(|f| f.0);
        // Nobody is left: whoever has had theirs the longest.
        let oldest = || all().min_by_key(|(_, l)| l.begun).map_or(0, |o| o.0);
        let who = goes_on.or(free).unwrap_or_else(oldest);
        let l = &mut self.lines[who];
        let left = (how == Overlap::Together && l.n > 0).then_some(l.keys[0].0);
        if left.is_some() {
            *l = Line::NONE;
        }
        l.take(key, pitch, at);
        (who, left)
    }

    /// Who had this key, which has come up.
    fn lift(&mut self, key: u8) -> Option<usize> {
        let who = self.lines.iter_mut().position(|l| l.leave(key))?;
        let l = &mut self.lines[who];
        l.kept = l.n == 0 && self.pedal;
        Some(who)
    }

    fn pedal(&mut self, down: bool) {
        self.pedal = down;
        if !down {
            self.lines.iter_mut().for_each(|l| l.kept = false);
        }
    }
}

/// See the [module](self).
pub struct WindPlayer {
    values: Values,
    s: Settings,
    stale: bool,
    rate: f64,
    now: u64,
    /// The quickest way this machine has to do several at once.
    path: Path,
    players: Vec<Player>,
    members: Vec<Member>,
    crowd: Crowd,
    solo: Solo,
    dealer: Dealer,
    steps: Vec<Step>,
    /// Who came in from outside, for which key.
    extra: [Option<u8>; PLAYERS],
    homes: [(f32, f32); PLAYERS],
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
    /// The way the last key switch chose, as a place in the list.
    chosen: Option<usize>,
    /// The room all of them are in.
    room: Room,
    volume: f32,
    quiet: bool,
    watch: Arc<Watch>,
    tell_at: u64,
}

impl WindPlayer {
    pub fn new() -> Self {
        parts::ready();
        let values = Values::default();
        let s = Settings::read(&values);
        WindPlayer {
            values,
            volume: s.volume,
            s,
            stale: true,
            rate: 48_000.0,
            now: 0,
            path: Path::best(),
            players: (0..PLAYERS).map(|k| Player::new(k as u32)).collect(),
            members: Vec::new(),
            crowd: Crowd::new(1, 1, Apart::MACHINE),
            solo: Solo::NEW,
            dealer: Dealer::default(),
            steps: Vec::with_capacity(STEPS),
            extra: [None; PLAYERS],
            homes: [(0.0, 127.0); PLAYERS],
            chord: [None; CHORD],
            chord_at: 0,
            said: [Press::NONE; 128],
            which: 0,
            last: None,
            let_go: 0,
            down: 0,
            marks: Marks::default(),
            slurs: Slurs::default(),
            chosen: None,
            room: Room::new(48_000.0),
            quiet: true,
            watch: Watch::new(TOLD),
            tell_at: 0,
        }
    }

    /// Put a whole instrument on it: a preset, or a test's.
    pub fn load(&mut self, params: &[(u32, f32)]) {
        self.values = Values::of(params);
        self.stale = true;
    }

    /// What each of those who blow means to play, and what comes of it.
    #[cfg(test)]
    pub(super) fn playing(&self) -> Vec<(usize, f32, f32)> {
        let all = self.players.iter().enumerate().filter(|p| p.1.blows());
        all.map(|(k, p)| (k, p.pitches().0, p.pitches().1))
            .collect()
    }

    /// Where the pitch of the first of them is, or was last.
    #[cfg(test)]
    pub(super) fn pitch(&self) -> f32 {
        self.players[0].pitches().1
    }

    /// One instrument, and not several people who play at once.
    fn alone(&self) -> bool {
        self.s.people.count == 1
    }

    fn catch_up(&mut self) {
        // There is nobody yet to tell.
        if self.members.is_empty() || !std::mem::take(&mut self.stale) {
            return;
        }
        let s = Settings::read(&self.values);
        let was = std::mem::replace(&mut self.s, s);
        if was.way != s.way || self.values.get(super::params::param::SWITCHES) < 0.5 {
            self.chosen = None;
        }
        self.room.set(s.room);
        let (a, b) = (was.people, s.people);
        if a.each != b.each {
            // What was kept to make others of is not what they go on from.
            let all = self.members.iter_mut().flat_map(|m| &mut m.more);
            all.for_each(Beside::clear);
        }
        if (a.count, a.kind, a.each) != (b.count, b.kind, b.each) || was.overlap != s.overlap {
            // Others, or who go about it differently: nobody goes on with what
            // somebody else was in the middle of.
            self.leave_off(self.now);
        }
        self.gather();
    }

    /// Everybody as they are now: who, with what, and where.
    fn gather(&mut self) {
        let s = self.s;
        let people = s.people;
        let n = people.count;
        let apart = match self.alone() {
            // Nobody to be apart from; but nobody plays two notes alike either.
            true => Apart::players(0.5 * s.human).in_tune(0.7),
            false => {
                // The scatter of pitch is in cents where the others are in how
                // good they are, at what is usual.
                let usual = Apart::players(0.5).out_of_tune();
                Apart::players(people.loose).in_tune(people.apart / usual)
            }
        };
        let heads;
        (self.crowd, heads) = crowds(&people, apart);
        let kind = &KINDS[people.kind];
        let mixed = n > 1 && kind.parts.len() > 1;
        let first = match mixed {
            true => parts::nearest(&self.values).clone(),
            false => self.values.clone(),
        };
        let mut of: [Option<(Settings, f32)>; PARTS] = [None; PARTS];
        let mut reach = [Reach::default(); PLAYERS];
        let mut all = 0.0;
        for k in 0..PLAYERS {
            // Whoever comes in from outside plays what one of them does.
            let (at, ..) = kind.place(k % n, n);
            let part = &kind.parts[at];
            let (mut own, trim) = *of[at].get_or_insert_with(|| {
                let (v, trim) = match mixed {
                    true => parts::played(&self.values, &first, people.kind, at),
                    false => (self.values.clone(), 0.0),
                };
                (Settings::read(&v), trim)
            });
            let home = if mixed {
                part.home
            } else {
                (own.lowest, own.highest)
            };
            self.homes[k] = home;
            reach[k] = Reach {
                fingers: 1,
                from: home.0,
                to: home.1,
                ..Reach::default()
            };
            let who = self.crowd.person(k);
            if !self.alone() {
                // Somebody else's instrument, and somebody else's mouth.
                let t = |what: u32| people.unlike * self.crowd.trait_of(k, what);
                let m = &mut own.make;
                m.opening = (m.opening * (1.0 + 0.10 * t(0))).clamp(0.0, 1.0);
                m.stiff *= 2f32.powf(0.12 * t(1));
                m.cone *= 1.0 + 0.03 * t(2);
                m.cutoff *= 1.0 + 0.06 * t(3);
                m.edge *= 1.0 + 0.2 * t(4);
                m.brassy *= 1.0 + 0.15 * t(5);
                own.bell.hills[0].0 *= 1.0 + 0.035 * t(6);
                own.bell.hills[1].0 *= 1.0 + 0.035 * t(7);
                own.bell.tone += 1.2 * t(8) + 0.6 * who.bright;
                own.air *= 2f32.powf(0.3 * t(9));
                own.attack *= 2f32.powf(0.2 * t(10));
                own.below *= 1.0 + 0.4 * t(11);
            }
            let seat = |head: usize| seat(&people, &self.crowd, &heads, k % n, head);
            let there = seat(0);
            own.bell.tone += 2.0 * there.dull();
            let among = Among {
                apart,
                rate: if self.alone() { 1.0 } else { who.rate },
                depth: if self.alone() { 1.0 } else { who.depth },
            };
            let loud = crate::db2lin(part.loud + trim);
            let mut heard = [[0.0; 2]; 1 + MORE];
            for (head, heard) in heard[..people.each].iter_mut().enumerate() {
                let at = seat(head);
                let g = at.loud() * loud;
                if k < n {
                    all += g * g;
                }
                *heard = at.sides(s.width).map(|x| x * g);
            }
            let m = &mut self.members[k];
            (m.who, m.far, m.heard) = (who, there.late(), heard);
            for (j, (more, other)) in m.more.iter_mut().zip(&mut m.others).enumerate() {
                let head = PLAYERS * (1 + j) + k;
                *other = self.crowd.person(head);
                let odd = |what| people.unlike * self.crowd.trait_of(head, what);
                more.become_a(*other, odd(0), odd(1));
            }
            self.players[k].become_a(own, among);
        }
        // As loud as one of them: people who are not together add up by their
        // power.
        let g = 1.0 / f32::sqrt(all).max(1e-3);
        for m in &mut self.members {
            m.heard.iter_mut().flatten().for_each(|x| *x *= g);
        }
        let crowd = self.crowd;
        let line = s.overlap != Overlap::Together;
        self.dealer.set(&reach[..n], |k| crowd.spread(k), line);
        // Who has the highest instrument has the highest note.
        self.dealer.in_order(mixed);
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
                if let Some((_, n, _)) = ways::switches(&self.values).find(|s| s.0 == pitch) {
                    self.chosen = Some(n);
                    self.tell_way();
                    return;
                }
                let usual = match self.chosen {
                    Some(n) => Manner::of(n),
                    None => self.s.way,
                };
                let mut m = usual.with(self.marks.of(frame, pitch));
                if self.slurs.arrives(pitch).is_some() && m.begin == Begin::Usual {
                    m.begin = Begin::Slur;
                }
                let p = Press {
                    key: pitch,
                    pitch: f32::from(pitch) + self.s.transpose,
                    velocity,
                    m,
                    lasts: self.marks.length(frame, pitch),
                    ..Press::NONE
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
            } => self.leave_off(at),
            NoteEvent::Slur { .. } => self.slurs.hear(e),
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
            _ => {
                if let NoteEvent::Cc {
                    controller: 64,
                    value,
                    ..
                } = *e
                {
                    // What begins with it is played first.
                    self.deal();
                    self.solo.pedal(value >= 64);
                }
                self.tell_all(e, at);
            }
        }
    }

    /// Everybody hears it, as late as they are with what they play.
    fn tell_all(&mut self, e: &NoteEvent, at: u64) {
        for (p, m) in self.players.iter_mut().zip(&self.members) {
            p.order(at + samples(m.late, self.rate), Order::Hear(*e));
        }
    }

    /// Every note that begins at one moment: who plays it, and when.
    fn deal(&mut self) {
        let mut notes = [Press::NONE; CHORD];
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
        notes.sort_unstable_by(|a, b| a.pitch.total_cmp(&b.pitch));
        for p in notes.iter() {
            // Down already: it has to come up first.
            if self.is_down(p.key) {
                self.lift(p.key, at);
            }
        }
        let turns = self.turns(at);
        for (m, [t, ..]) in self.members.iter_mut().zip(&turns) {
            m.late = t.late + m.far;
        }
        for p in notes.iter() {
            self.said[usize::from(p.key)] = *p;
            self.down += 1;
        }
        if self.alone() {
            let together = samples(self.s.together, self.rate);
            for p in notes.iter() {
                let how = self.s.overlap;
                let (who, left) = self.solo.press(p.key, p.pitch, at, how, together);
                if let Some(key) = left {
                    self.stop(who, key, at, &turns[who]);
                }
                self.tell_to(who, at, *p, &turns[who]);
            }
            return;
        }
        self.bring_in(at, notes, &turns);
        let mut new = [New {
            key: 0,
            pitch: 0.0,
            ends: None,
        }; CHORD];
        let mut n = 0;
        for p in notes.iter().filter(|p| !self.extra.contains(&Some(p.key))) {
            new[n] = New {
                key: p.key,
                pitch: p.pitch,
                ends: p.lasts.map(|l| at + u64::from(l)),
            };
            n += 1;
        }
        self.steps.clear();
        self.dealer.begin(at, &new[..n], &mut self.steps);
        self.do_steps(at, &turns);
    }

    /// More notes than there are people: others play what is in the middle.
    fn bring_in(&mut self, at: u64, notes: &[Press], turns: &[Turns; PLAYERS]) {
        let count = self.s.people.count;
        let theirs = (0..128u8).filter(|k| self.dealer.playing(*k) > 0).count();
        let spare = count.saturating_sub(theirs);
        let over = notes.len().saturating_sub(spare);
        let from = notes.len().saturating_sub(over) / 2;
        for p in notes.iter().skip(from).take(over) {
            let far = |k: &usize| {
                let (lo, hi) = self.homes[*k];
                (lo - p.pitch).max(p.pitch - hi).max(0.0)
            };
            let free = (count..PLAYERS).filter(|k| self.extra[*k].is_none());
            let Some(who) = free.min_by(|a, b| far(a).total_cmp(&far(b))) else {
                return;
            };
            self.extra[who] = Some(p.key);
            self.tell_to(who, at, *p, &turns[who]);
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
        let mut all = self.turns_of(m);
        if self.alone() {
            // Nobody else to be late for.
            all.iter_mut()
                .for_each(|[t, ..]| (t.late, t.lets_go) = (0.0, 0.0));
        }
        all
    }

    /// What each of them makes of `m`, and those who are made of them.
    fn turns_of(&self, m: Moment) -> [Turns; PLAYERS] {
        let each = self.s.people.each;
        std::array::from_fn(|k| {
            let who = &self.members[k];
            let mut all = [Turn::PLAIN; 1 + MORE];
            all[0] = self.crowd.note(k, &who.who, m);
            let others = all[1..].iter_mut().zip(&who.others).take(each - 1);
            for (j, (turn, other)) in others.enumerate() {
                *turn = self.crowd.note(PLAYERS * (1 + j) + k, other, m);
            }
            all
        })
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
                Step::Press { who, key, .. } => {
                    self.tell_to(who, at, self.said[usize::from(key)], &turns[who]);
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
        if !self.is_down(key) {
            return;
        }
        self.said[usize::from(key)].velocity = 0.0;
        self.down = self.down.saturating_sub(1);
        self.let_go = at;
        if self.alone() {
            if let Some(who) = self.solo.lift(key) {
                self.stop(who, key, at, &[Turn::PLAIN; 1 + MORE]);
            }
            return;
        }
        // Each ends it in their own way.
        let m = Moment {
            which: self.which ^ 0x4000_0000 ^ (u32::from(key) << 16),
            gap: 0.5,
            rested: false,
        };
        let turns = self.turns_of(m);
        if let Some(who) = self.extra.iter().position(|e| *e == Some(key)) {
            self.extra[who] = None;
            self.stop(who, key, at, &turns[who]);
            return;
        }
        self.steps.clear();
        self.dealer.end(at, key, &mut self.steps);
        self.do_steps(at, &turns);
    }

    /// Everybody stops at `at`.
    fn leave_off(&mut self, at: u64) {
        self.players.iter_mut().for_each(|p| p.leave_off(at));
        self.members.iter_mut().for_each(|m| m.late = 0.0);
        self.dealer.clear();
        self.solo = Solo::NEW;
        self.extra = [None; PLAYERS];
        self.chord = [None; CHORD];
        self.said = [Press::NONE; 128];
        self.down = 0;
        // Once more from the top, they are late where they were late.
        (self.which, self.last) = (0, None);
    }

    // -- what is heard ------------------------------------------------------

    /// The next of everybody from `now` on, up to [`PART`] samples. Whether
    /// there is any.
    fn everybody(&mut self, now: u64, l: &mut [f32], r: &mut [f32]) -> bool {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        let each = self.s.people.each;
        let mut heard = false;
        player::play(self.path, &mut self.players, now, n);
        for (p, m) in self.players.iter_mut().zip(&mut self.members) {
            for b in p.begun() {
                let before = match b.fresh {
                    true => Before::Nothing,
                    false => Before::Another,
                };
                for (more, turn) in m.more.iter_mut().zip(&b.others).take(each - 1) {
                    more.begin(b.at, turn, b.late, before);
                }
            }
            let Some((x, bent)) = p.heard(n) else {
                continue;
            };
            heard = true;
            let mut y = [0.0f32; PART];
            let y = &mut y[..n];
            let mut add = |x: &[f32], [a, b]: [f32; 2]| {
                for ((l, r), x) in l.iter_mut().zip(r.iter_mut()).zip(x) {
                    *l += a * x;
                    *r += b * x;
                }
            };
            add(x, m.heard[0]);
            let rate = self.s.vibrato_rate * m.who.rate;
            for (j, more) in m.more[..each - 1].iter_mut().enumerate() {
                let parts = x.chunks(TICK).zip(bent.chunks(TICK));
                for (n, ((x, bent), y)) in parts.zip(y.chunks_mut(TICK)).enumerate() {
                    let played = Played {
                        from: now + (n * TICK) as u64,
                        sound: x,
                        bent,
                        up: false,
                        rate,
                    };
                    more.run(&played, &self.crowd.apart, y);
                }
                add(y, m.heard[1 + j]);
            }
        }
        heard
    }

    /// As loud as it is to be.
    fn out(&mut self, l: &mut [f32], r: &mut [f32]) {
        let to = self.s.volume;
        let near = 1.0 - (-1.0 / (0.005 * self.rate)).exp() as f32;
        let (a, b) = (
            (1.0 - self.s.pan).min(1.0) * 0.5,
            (1.0 + self.s.pan).min(1.0) * 0.5,
        );
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            self.volume += near * (to - self.volume);
            *l *= self.volume * a;
            *r *= self.volume * b;
        }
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
            self.players.iter().for_each(|p| p.tell(&self.watch));
            self.tell_at = self.now + (0.012 * self.rate) as u64;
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
    if people.count * people.each == 1 {
        return Seat::default();
    }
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
            let at = seat(&people, &crowd, &heads, who, head);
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

impl Default for WindPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for WindPlayer {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Winds"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.rate = f64::from(sample_rate.clamp(8000.0, 400_000.0));
        self.players.iter_mut().for_each(|p| p.prepare(self.rate));
        let rate = self.rate as f32;
        self.members = (0..PLAYERS).map(|_| Member::new(rate)).collect();
        self.dealer.at_rate(self.rate);
        self.now = 0;
        self.leave_off(0);
        self.chosen = None;
        self.tell_at = 0;
        self.room = Room::new(sample_rate);
        self.quiet = true;
        self.stale = true;
        self.catch_up();
        self.volume = self.s.volume;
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
            self.event(e, at);
        }
        self.deal();
        self.marks.forget();
        let parts = l[..n].chunks_mut(PART).zip(r[..n].chunks_mut(PART));
        for (k, (l, r)) in parts.enumerate() {
            if self.everybody(self.now + (k * PART) as u64, l, r) {
                self.out(l, r);
                self.room.run(l, r);
            } else {
                // Nothing to turn up or down either.
                self.volume = self.s.volume;
                if self.room.rings() {
                    // Nobody plays, and the room has not finished.
                    self.room.run(l, r);
                }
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

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.leave_off(self.now);
    }
}
