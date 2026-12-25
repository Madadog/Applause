//! **Riffs and leads**: what a player does with an amplifier turned up.
//!
//! Everything here is a hand doing something with a string, and the string does
//! the rest. It is on the same player as everything else and is what its hooks
//! call; an instrument that asks for none of it never gets past the first line of
//! each.
//!
//! * The side of the hand by the bridge, from hardly there to pressed down, and
//!   by itself for short low notes.
//! * One key for a fifth and its octave, or for two guitars in thirds.
//! * Muted strings struck on the way to a note, one stopped as the next begins,
//!   the edge of the pick along the windings, and what the strings beside the one
//!   that is struck say.
//! * Bends with a finger's speed that go a little too far, the bar, and the
//!   loudspeaker that takes a long note over.

use super::super::course::Damp;
use super::super::params::{Does, Hands, Riffs};
use super::super::touch::Hiss;
use super::super::ways::{Again, Bar, Blow, Left, Length, Manner, More, Mute, Node, Shake, Tool};
use super::{Glide, Hand, Player, Press, CHORD, FREE};

/// The way of going up and down that is a riff's: up only when there is no time.
const QUICK: u8 = 3;
/// The key of a string that no key is down for.
const NOBODY: u8 = 254;
/// How far over the lowest string one key still gives a chord: over that it is a
/// lead.
const CHORDS_TO: f32 = 21.0;
/// What the palm knocks into the string at the most, against a stroke.
const KNOCKS: f32 = 0.05;
/// How far a loudspeaker has the fourth partial swing. Those under it go further
/// for as much, as they do when a string is struck.
const SWINGS: f32 = 0.2;
/// How far a bar goes down if nobody says.
const DIVES: f32 = 12.0;

/// What a hand is in the middle of, besides what everybody does.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Doing {
    /// The palm lies there by itself, and is lifted if the note is held.
    pub by_itself: bool,
    /// The same key has another string.
    pub with: bool,
    /// Where it is heard from, if not where its string is.
    pub side: f32,
    /// How much firmer the palm lies there than it did on the whole.
    firm: f32,
    /// A loudspeaker pushes it.
    howls: bool,
}

/// A finger that pushes a string goes a little further than it meant to.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Past {
    /// Part of the way, and seconds it waits before it begins.
    pub over: f32,
    pub wait: f32,
}

impl Past {
    /// How much of the way it has gone after `t` seconds of `over`.
    pub fn at(&self, t: f32, over: f32) -> f32 {
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let x = (t - self.wait) / over;
        match x < 1.0 {
            true => smooth(x) * (1.0 + self.over),
            false => 1.0 + self.over * (1.0 - smooth((x - 1.0) / 0.6)),
        }
    }

    /// Seconds until it is there for good.
    pub fn ends(&self, over: f32) -> f32 {
        self.wait + over * if self.over > 0.0 { 1.6 } else { 1.0 }
    }
}

impl Player {
    fn riffs(&self) -> &Riffs {
        &self.s.riffs
    }

    /// How firmly the palm lies on string `i`, from 0.
    pub(super) fn palm(&self, i: usize) -> f32 {
        let (s, h) = (&self.s, &self.hands[i]);
        let usual = match h.m.mute {
            _ if s.tool == Tool::Bow => return self.w.of(s, Does::Mute),
            Mute::Palm => s.palm,
            Mute::Chug => s.palm.max(0.9),
            Mute::Half => 0.4 * s.palm,
            _ => {
                let by = self.w.of(s, Does::Mute);
                return s.palm
                    * if s.wheel == Does::Mute {
                        by.max(h.wheel)
                    } else {
                        by
                    };
            }
        };
        // Who strikes harder lets it open, if that is how it is played.
        let by = s.riffs.palm_touch * 1.1 * (0.72 - h.velocity);
        (usual + by + h.doing.firm).clamp(0.05, 1.0)
    }

    /// How much harder, further from the bridge and rounder this stroke is than it
    /// was meant to be. An amplifier makes every one as loud as the last, so what
    /// is left to tell them apart is where and how the pick goes through, and
    /// which way: a riff of strokes that are the same is a machine.
    pub(super) fn uneven(&mut self, i: usize, down: bool) -> [f32; 3] {
        let muted = matches!(
            self.hands[i].m.mute,
            Mute::Palm | Mute::Chug | Mute::Half | Mute::Dead
        );
        let riff = self.s.electric && self.s.hands == Hands::Neck;
        if !riff || !(muted || self.s.stroke == QUICK) {
            return [1.0; 3];
        }
        // Two takes of a riff are two people's strokes, or they would be one.
        let mut dice = match self.among {
            Some(_) => Hiss(self.hands[i].turn.seed | 1),
            None => self.dice,
        };
        let [a, b, c, d] = std::array::from_fn(|_| dice.draw() * self.s.human);
        if self.among.is_none() {
            self.dice = dice;
        }
        self.hands[i].doing.firm = 0.5 * a;
        [
            10f32.powf(0.2 * b),
            // Coming back up the pick is a little nearer the neck.
            (1.0 + 0.45 * c) * if down { 1.0 } else { 1.12 },
            2f32.powf(1.2 * d),
        ]
    }

    /// Whether a note by itself is chugged without anybody having said so.
    pub(super) fn chugs(&self, p: &Press) -> bool {
        let r = self.riffs();
        let plain = Manner {
            down: None,
            more: More::Usual,
            accent: false,
            ..p.m
        };
        if r.chug == 0 || self.s.hands != Hands::Neck || plain != self.s.way {
            return false;
        }
        let low = self.lowest_string();
        let short = p.lasts.map(|n| (n as f32) < r.short * self.rate as f32);
        // From a keyboard nobody knows yet: it begins muted and is let ring if it
        // is held.
        p.pitch < low + 9.5 && short.unwrap_or(r.chug == 2)
    }

    fn lowest_string(&self) -> f32 {
        let open = self.s.strings.played().iter();
        open.fold(127.0f32, |a, b| a.min(*b))
    }

    /// How far the bar, or a finger that has let go of a fret, may let a string
    /// down: only where there is a bar, and no lower than there is room for.
    pub(super) fn slack(&self, open: f32) -> f32 {
        let most = match self.s.electric && self.s.hands == Hands::Neck {
            true => self.riffs().bar.max(DIVES),
            false => 0.0,
        };
        most.min(open - 16.0).max(0.0)
    }

    /// The edge of the pick goes along the two lowest strings, whatever the note.
    pub(super) fn scrape(&mut self, p: &Press) {
        let low = self.lowest_string();
        let open = self.s.strings.played().iter();
        let next = open.fold(127.0f32, |a, b| if *b > low { a.min(*b) } else { a });
        let hertz = [low, next.min(low + 7.0)].map(|p| super::Course::hertz(p) as f32);
        let over = p.lasts.map_or(1.0, |n| n as f32 / self.rate as f32);
        let size = super::loudness(p.velocity, self.s.dynamics);
        self.scrape.key = p.key;
        self.scrape
            .begin(hertz, size, over, p.m.down != Some(false));
        for k in 0..self.s.strings.n {
            if self.courses[k].awake() {
                self.hush(k, 0.04);
            }
        }
    }

    /// A key has been let go: if it was for that, so is the pick.
    pub(super) fn scraped(&mut self, key: u8) {
        if self.scrape.on() && self.scrape.key == key {
            self.scrape.end();
        }
    }

    /// The other notes that one key plays, after it. Whether there are any.
    pub(super) fn one_key(&self, notes: &mut [Press; CHORD], n: &mut usize) -> bool {
        let p = notes[0];
        if self.s.hands != Hands::Neck || *n != 1 {
            return false;
        }
        if p.m.left == Left::Unison {
            // The lower string is bent up to the higher.
            notes[1] = p;
            notes[0].m.left = Left::Bend;
            notes[1].m.left = Left::Usual;
            *n = 2;
            return true;
        }
        let fits = p.pitch < self.lowest_string() + CHORDS_TO;
        let usual = self.riffs().one_key;
        let up: &[f32] = match (p.m.more, usual) {
            (More::Nothing, _) => &[],
            (More::Fifth, _) => &[7.0],
            (More::Power, _) => &[7.0, 12.0],
            (_, 1) if fits => &[7.0],
            (_, 2) if fits => &[7.0, 12.0],
            (_, 3) if fits => &[5.0],
            (_, 4) => &[12.0],
            (_, 5) => &[self.third(p.pitch, true)],
            (_, 6) => &[self.third(p.pitch, false)],
            _ => &[],
        };
        for (k, up) in up.iter().enumerate() {
            notes[k + 1] = Press {
                pitch: p.pitch + up,
                ..p
            };
        }
        *n += up.len();
        notes[..*n].sort_unstable_by(|a, b| a.pitch.total_cmp(&b.pitch));
        !up.is_empty()
    }

    /// A third away in the key it is in: the one of the two that the key has.
    fn third(&self, pitch: f32, up: bool) -> f32 {
        let key = self.riffs().in_key;
        // The notes of a minor key are those of the major one over it.
        let first = (key / 2 + if key % 2 == 1 { 3 } else { 0 }) as i32;
        let has = |p: i32| matches!((p - first).rem_euclid(12), 0 | 2 | 4 | 5 | 7 | 9 | 11);
        let way = if up { 1 } else { -1 };
        let wide = [3, 4]
            .into_iter()
            .find(|k| has(pitch.round() as i32 + way * k));
        (way * wide.unwrap_or(3)) as f32
    }

    /// Whether the two of them are two guitars, one on either side. One of
    /// several is in one place with all they play.
    pub(super) fn apart(&self) -> bool {
        self.among.is_none() && matches!(self.riffs().one_key, 5 | 6)
    }

    /// Strings under the one that is to be struck are struck on the way to it,
    /// with a hand on them. Seconds until it is its turn.
    pub(super) fn rake(&mut self, target: usize, velocity: f32) -> f32 {
        if self.s.hands != Hands::Neck {
            return 0.0;
        }
        let open = self.s.strings.open;
        let first = self.s.strings.drones;
        let mut under = [0usize; 3];
        let mut n = 0;
        let mut top = open[target];
        while n < under.len() {
            let next = (first..self.s.strings.n)
                .filter(|k| open[*k] < top && !self.hands[*k].on)
                .max_by(|a, b| open[*a].total_cmp(&open[*b]));
            let Some(k) = next else { break };
            (under[n], top) = (k, open[k]);
            n += 1;
        }
        let gap = 0.016 * (1.0 + 0.3 * self.roll());
        for (k, i) in under[..n].iter().rev().enumerate() {
            let p = self.ghost(open[*i] + 5.0, 0.8 * velocity);
            self.take(*i, &p, true);
            self.expect(gap * k as f32, *i, 0.7, true);
        }
        gap * n as f32
    }

    /// A string struck with a hand on it, that nobody has a key down for.
    fn ghost(&self, pitch: f32, velocity: f32) -> Press {
        Press {
            key: NOBODY,
            pitch,
            velocity,
            m: Manner {
                mute: Mute::Dead,
                length: Length::Short,
                ..Manner::default()
            },
            ..Press::default()
        }
    }

    /// String `i` was struck, by `size`.
    pub(super) fn struck(&mut self, i: usize, size: f32, down: bool) {
        if self.s.hands != Hands::Neck {
            return;
        }
        let h = self.hands[i];
        if h.m.again == Again::Sweep {
            // The finger before is lifted as this one is struck.
            for k in 0..self.s.strings.n {
                if k != i && self.courses[k].awake() && self.hands[k].born < h.born {
                    self.hush(k, 0.03);
                }
            }
        }
        let muted = matches!(h.m.mute, Mute::Palm | Mute::Chug | Mute::Half);
        let thump = self.riffs().thump * self.palm(i);
        if muted && thump > 0.0 {
            // The hand gives as the string is struck, and that is the end of the
            // string.
            self.courses[i].press(KNOCKS * thump * size, 0.0045, 0.0);
        }
        self.beside(i, size, down);
    }

    /// The strings next to it are touched too. Whoever plays has a hand on them,
    /// so it is a knock and not a note, but the amplifier makes it as loud as
    /// one.
    fn beside(&mut self, i: usize, size: f32, down: bool) {
        let much = self.riffs().others;
        if much <= 0.0 || self.hands[i].key == NOBODY || !self.s.electric {
            return;
        }
        let next = if down { i + 1 } else { i.wrapping_sub(1) };
        let there = next < self.s.strings.n && next >= self.s.strings.drones;
        if there && !self.hands[next].on && !self.courses[next].awake() {
            let open = self.s.strings.open[next];
            let p = self.ghost(open + 7.0, self.hands[i].velocity);
            let (born, last) = (self.born, self.last);
            self.take(next, &p, down);
            // It is not a note: nobody goes on from it, and nobody holds it, or
            // the string would be taken to be in use from now on, for it falls
            // silent before a short note is let go of.
            (self.born, self.last) = (born, last);
            self.hands[next].on = false;
            let place = self.place(next);
            let make = self.make(next, open);
            self.courses[next].become_like(&make);
            self.courses[next].stop(open + 7.0, true, 0.0005);
            self.courses[next].damp(KNOCK, 0.002);
            let size = 0.12 * much * size * (1.0 + 0.5 * self.roll());
            self.courses[next].pluck(size, place, 0.000_3, 0.4, 0.0);
        }
    }

    /// String `i` has fallen silent. If it was struck in passing, the hand on
    /// it is nobody's once its stroke has come: no key will let go of it, and
    /// a muted string can be silent before a short note is over.
    pub(super) fn passed(&mut self, i: usize) {
        let h = &self.hands[i];
        if h.on && h.key == NOBODY && !self.coming.iter().any(|c| c.hand == i) {
            self.hands[i].on = false;
        }
    }

    /// Stop string `k` as a finger does that is lifted and stays on it.
    fn hush(&mut self, k: usize, ring: f32) {
        self.hands[k].on = false;
        self.hands[k].kept = false;
        self.hands[k].m.again = Again::Once;
        self.unmagnet(k);
        // No key will lift a bow from it now.
        if let Some(d) = &mut self.hands[k].draw {
            d.leaving.get_or_insert(0.0);
        }
        let was = self.courses[k].damped();
        let damp = Damp {
            ring: ring.min(was.ring),
            high: (0.4 * ring).min(was.high),
        };
        self.courses[k].damp(damp, 0.008);
    }

    /// How a finger moves on a string that has just been struck, if it does.
    pub(super) fn bends(&mut self, h: &Hand) -> Option<Glide> {
        if !matches!(h.m.left, Left::Bend | Left::Release) {
            return None;
        }
        let (by, over) = (self.riffs().bend_by, self.riffs().bend_time);
        // Nobody stops at the note at once, or goes as far past it twice.
        let past = self.s.human * (0.10 + 0.08 * self.dice.draw());
        let uneven = 1.0 + 0.25 * self.roll();
        match h.m.left {
            Left::Bend => Some(Glide {
                from: h.to - by,
                t: 0.0,
                over: over * uneven,
                frets: false,
                past: Past {
                    over: past,
                    wait: 0.0,
                },
            }),
            Left::Release => {
                let wait = match h.lasts {
                    Some(n) => (0.4 * n as f32 / self.rate as f32).clamp(0.06, 0.8),
                    None => 0.25,
                };
                Some(Glide {
                    from: h.to + by,
                    t: 0.0,
                    over: over * uneven,
                    frets: false,
                    past: Past { over: 0.0, wait },
                })
            }
            _ => None,
        }
    }

    /// Semitones the bar has the string at, `age` seconds after it was struck.
    pub(super) fn bar(&self, h: &Hand) -> f32 {
        let most = match self.riffs().bar {
            b if b > 0.0 => b,
            _ => DIVES,
        };
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let t = h.age;
        let of = self.w.of(&self.s, Does::Bar);
        let by_hand = -most
            * if self.s.wheel == Does::Bar {
                of.max(h.wheel)
            } else {
                of
            };
        by_hand
            + match h.m.bar {
                Bar::None => 0.0,
                Bar::Dive => {
                    let lasts = h.lasts.map_or(1.4, |n| n as f32 / self.rate as f32);
                    let wait = (0.15 * lasts).min(0.25);
                    let x = ((t - wait) / (lasts - wait).max(0.1)).clamp(0.0, 1.0);
                    // Slowly at first and then all of it.
                    -most * x * (0.35 + 0.65 * x)
                }
                Bar::Dip => {
                    let way = (0.3 * most).clamp(1.0, 3.5);
                    -way * smooth((t - 0.06) / 0.07) * (1.0 - smooth((t - 0.15) / 0.1))
                }
                Bar::Scoop => -(0.25 * most).clamp(1.0, 3.0) * (1.0 - smooth((t - 0.02) / 0.13)),
                Bar::Flutter => {
                    let t = (t - 0.05).max(0.0);
                    // A bridge on springs swings some thirteen times a second.
                    1.3 * (-t / 0.22).exp() * (std::f32::consts::TAU * 13.0 * t).sin()
                }
            }
    }

    /// Where the foot is on the wah, if it is on it.
    pub fn treadle(&self) -> Option<f32> {
        let on = [self.s.wheel, self.s.pressure].contains(&Does::Wah);
        on.then(|| self.w.of(&self.s, Does::Wah))
    }

    /// How deep and how fast a finger shakes it: semitones, times a second, and
    /// whether only upwards.
    pub(super) fn shaking(&self, h: &Hand, by_itself: f32) -> (f32, f32, bool) {
        let s = &self.s;
        match h.m.shake {
            Shake::Usual => (by_itself, s.vibrato_rate, s.vibrato_up),
            Shake::Wide => (0.42, 4.6, true),
            Shake::Narrow => (0.13, 7.2, true),
        }
    }

    /// `dt` seconds later.
    pub(super) fn riff_on(&mut self, i: usize, dt: f32) {
        if self.s.hands != Hands::Neck || i >= FREE {
            return;
        }
        let h = self.hands[i];
        let first = |at: f32| h.age >= at && h.age - dt < at;
        if h.doing.by_itself && h.on && first(self.riffs().short) {
            // It was meant to ring after all.
            self.hands[i].doing.by_itself = false;
            self.hands[i].m.mute = Mute::Open;
            self.open(i);
        }
        let much = match h.m.howl {
            true => self.riffs().howl.max(0.7),
            false => self.riffs().howl.max(self.w.of(&self.s, Does::Howl)),
        };
        let able = self.s.electric && h.m.mute == Mute::Open && h.m.node != Node::Harmonic;
        if h.on && able && much > 0.0 && !h.doing.howls && h.age >= self.riffs().howl_after {
            self.howl(i, much);
        }
        if h.doing.howls && (!h.on || much <= 0.0) {
            self.hands[i].doing.howls = false;
            self.courses[i].howl(1.0, 0.0, 1.0, 0.1);
        }
    }

    /// The loudspeaker has the string.
    fn howl(&mut self, i: usize, much: f32) {
        let hz = super::Course::hertz(self.hands[i].to) as f32;
        let partial = match self.riffs().howl_at {
            // A room is loud somewhere between five hundred and a thousand.
            0 => (760.0 / hz).round().clamp(1.0, 6.0),
            n => n as f32,
        };
        // As much as makes up for what it loses, and has it there in a second.
        let most = SWINGS * much * (4.0 / partial).min(4.0);
        let lost = 6.9 / (hz * self.courses[i].make().ring * 0.3) + 1.6 / hz;
        self.courses[i].howl(partial, most * lost, most, 0.4);
        if partial > 1.0 {
            // What the speaker does to the rest of it, against its own swing.
            self.courses[i].node(1.0 / partial, 0.02 + 0.05 * much, 1e6);
        }
        self.hands[i].doing.howls = true;
    }

    /// The finger leaves the string, down the neck. Whether it does.
    pub(super) fn falls(&mut self, i: usize) -> bool {
        let h = self.hands[i];
        let far = (h.to - h.open).min(12.0);
        if !h.m.fall || far < 1.0 || h.m.blow == Blow::Scrape {
            return false;
        }
        self.hands[i].m.fall = false;
        self.hands[i].m.length = Length::Usual;
        let to = h.to - far;
        self.hands[i].glide = None;
        let was = h.to;
        self.hands[i].to = to;
        self.slide(i, was);
        if let Some(g) = &mut self.hands[i].glide {
            g.over = 0.028 * far;
        }
        let ring = 0.35;
        self.courses[i].damp(
            Damp {
                ring,
                high: 0.3 * ring,
            },
            0.05,
        );
        true
    }
}

/// A string somebody has a hand on, touched in passing.
const KNOCK: Damp = Damp {
    ring: 0.035,
    high: 0.01,
};
