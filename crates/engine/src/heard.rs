//! **When what comes in was played**: the transport as it was a little while
//! ago.
//!
//! Somebody playing along plays to what they hear, and what they hear left the
//! engine some milliseconds before. What they play takes some more to arrive.
//! So the sound in this block's input belongs not where the playhead is now but
//! where it was then, and *was* means everything about it: if the song has gone
//! round a loop since, the sound belongs to the end of the pass before, and if
//! it has been stopped since, to the last moment before the stop.
//!
//! So an engine that records remembers where it has been, for as long as the
//! way there and back takes. [`Past`] is that memory, kept as stretches: one
//! for as long as the song rolls on, or stands still, undisturbed. A block that
//! records asks it what the transport was doing [that long ago](Past::ago),
//! and files the input under the answer. With no delay the answer is the
//! present.
//!
//! Where the stretches begin matters as much as what they are: a pass ends when
//! the song stops, goes round, or is sent elsewhere, so the first piece of a
//! new stretch says it is [new](Piece::fresh).

/// Longest delay that is made up for, in samples: more than any soundcard has
/// at any rate. What is further back is forgotten.
pub const MOST: u32 = 1 << 16;

/// Stretches remembered. One more is made each time the song is sent somewhere,
/// so only a loop much shorter than the delay itself could use them up, and
/// then the oldest is forgotten.
const STRETCHES: usize = 64;

/// The most pieces one block of input is cut into.
const PIECES: usize = 8;

/// As long as the transport did one thing.
#[derive(Clone, Copy, Debug, Default)]
struct Stretch {
    playing: bool,
    /// Where it was at the beginning.
    playhead: u64,
    len: u64,
    fresh: bool,
}

impl Stretch {
    fn end(&self) -> u64 {
        match self.playing {
            true => self.playhead + self.len,
            false => self.playhead,
        }
    }
}

/// Part of a block of input, and what the transport was doing as it was played.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Piece {
    /// Where in the block it begins.
    pub from: usize,
    pub len: usize,
    pub playing: bool,
    pub playhead: u64,
    /// Whatever was being recorded ended just before it.
    pub fresh: bool,
}

impl Piece {
    /// The same, cut where the song passes `at` and `until`: where recording is
    /// to begin and end.
    pub fn punched(self, at: u64, until: u64) -> impl Iterator<Item = Piece> {
        let mut rest = Some(self);
        std::iter::from_fn(move || {
            let whole = rest.take()?;
            let cut = [at, until]
                .into_iter()
                .filter_map(|p| p.checked_sub(whole.playhead))
                .filter(|&into| into > 0 && into < whole.len as u64 && whole.playing)
                .min();
            let Some(into) = cut else { return Some(whole) };
            rest = Some(Piece {
                from: whole.from + into as usize,
                len: whole.len - into as usize,
                playhead: whole.playhead + into,
                fresh: false,
                ..whole
            });
            Some(Piece {
                len: into as usize,
                ..whole
            })
        })
    }
}

/// What a block of input is made of, in order and without gaps.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pieces {
    each: [Piece; PIECES],
    n: usize,
}

impl Pieces {
    fn push(&mut self, piece: Piece) {
        if let Some(slot) = self.each.get_mut(self.n) {
            *slot = piece;
            self.n += 1;
        }
    }
}

impl std::ops::Deref for Pieces {
    type Target = [Piece];
    fn deref(&self) -> &[Piece] {
        &self.each[..self.n]
    }
}

/// Where the transport has been.
pub(crate) struct Past {
    /// Oldest first, from `first` and round.
    stretches: [Stretch; STRETCHES],
    first: usize,
    n: usize,
    /// The next one is a new stretch, even if it carries straight on.
    cut: bool,
    /// How far back it may be asked about: what is further has been filed.
    reach: u64,
}

impl Past {
    pub fn new() -> Self {
        Self {
            stretches: [Stretch::default(); STRETCHES],
            first: 0,
            n: 0,
            cut: false,
            reach: 0,
        }
    }

    /// Everything more than `late` samples ago has been asked about already.
    pub fn filed(&mut self, late: u32) {
        self.reach = self.reach.min(u64::from(late));
    }

    fn at(&self, i: usize) -> &Stretch {
        &self.stretches[(self.first + i) % STRETCHES]
    }

    /// The song has been stopped or sent elsewhere.
    pub fn cut(&mut self) {
        self.cut = true;
    }

    /// `n` more samples, from `playhead`.
    pub fn went_on(&mut self, playing: bool, playhead: u64, n: usize) {
        let n = n as u64;
        self.reach += n;
        let fresh = std::mem::take(&mut self.cut);
        if self.n > 0 && !fresh {
            let last = (self.first + self.n - 1) % STRETCHES;
            let last = &mut self.stretches[last];
            if last.playing == playing && last.end() == playhead {
                last.len += n;
                return;
            }
        }
        if self.n == STRETCHES {
            self.first = (self.first + 1) % STRETCHES;
            self.n -= 1;
        }
        self.stretches[(self.first + self.n) % STRETCHES] = Stretch {
            playing,
            playhead,
            len: n,
            fresh,
        };
        self.n += 1;
    }

    /// What the last `n` samples were `late` samples earlier. Before there was
    /// anything, the song stood still.
    pub fn ago(&self, late: u32, n: usize) -> Pieces {
        let mut pieces = Pieces::default();
        // Both counted back from now.
        let begins = u64::from(late) + n as u64;
        let ends = u64::from(late);
        let mut back: u64 = (0..self.n).map(|i| self.at(i).len).sum();
        let reach = back.min(self.reach);
        if reach < begins {
            let len = (begins - reach).min(n as u64) as usize;
            pieces.push(Piece {
                len,
                ..Piece::default()
            });
        }
        for i in 0..self.n {
            let s = *self.at(i);
            let (from, to) = (back.min(begins).min(reach), (back - s.len).max(ends));
            if from > to {
                let into = back - from;
                pieces.push(Piece {
                    from: (begins - from) as usize,
                    len: (from - to) as usize,
                    playing: s.playing,
                    playhead: s.playhead + if s.playing { into } else { 0 },
                    fresh: s.fresh && into == 0,
                });
            }
            back -= s.len;
        }
        pieces
    }

    /// Forget what is more than [`MOST`] and a block ago, so that the numbers
    /// stay small however long the program is open.
    pub fn forget(&mut self, block: usize) {
        let keep = u64::from(MOST) + block as u64;
        let mut back: u64 = (0..self.n).map(|i| self.at(i).len).sum();
        while self.n > 1 && back - self.at(0).len >= keep {
            back -= self.at(0).len;
            self.first = (self.first + 1) % STRETCHES;
            self.n -= 1;
        }
    }
}

/// What this block's input is made of, for everything that records it.
pub(crate) struct Heard {
    past: Past,
    /// How late the sound at the inputs is, and the keys, in samples.
    late: [u32; 2],
    /// What they are to be as soon as nothing is being recorded.
    wanted: [u32; 2],
    /// Whether what is played is to be recorded.
    on: bool,
    /// The block's sound.
    pub audio: Pieces,
    /// What was played on a keyboard in it.
    pub keys: Pieces,
}

impl Heard {
    pub fn new() -> Self {
        Self {
            past: Past::new(),
            late: [0; 2],
            wanted: [0; 2],
            on: true,
            audio: Pieces::default(),
            keys: Pieces::default(),
        }
    }

    pub fn want(&mut self, audio: u32, keys: u32) {
        self.wanted = [audio.min(MOST), keys.min(MOST)];
    }

    /// Whether the delay is to be another, which it can be once no take is
    /// running.
    pub fn is_unsettled(&self) -> bool {
        self.late != self.wanted
    }

    pub fn settle(&mut self) {
        // A longer way looks further back, to what the shorter one has brought
        // in: nobody plays the end of the last take again.
        self.past.filed(self.late[0].max(self.late[1]));
        self.late = self.wanted;
    }

    /// Whether what is played from now on is to be recorded. Says whether that
    /// is a change.
    pub fn record(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.on, on) != on
    }

    /// Whether what is played is being recorded.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Whether what is played now is still on its way: a take of it goes on for
    /// a moment after the song has stopped.
    pub fn is_late(&self, midi: bool) -> bool {
        self.late[usize::from(midi)] > 0
    }

    /// The song has been stopped or sent elsewhere, or recording begins or ends.
    pub fn cut(&mut self) {
        self.past.cut();
    }

    /// What this block of `n` was, `late` samples ago: for what is made in
    /// here and is late by what plugins keep back, which is known to the
    /// sample and has nothing to do with the way to the device and back.
    pub fn ago(&self, late: u32, n: usize) -> Pieces {
        self.past.ago(late.min(MOST), n)
    }

    /// A block of `n` is about to be rendered.
    pub fn begin(&mut self, playing: bool, playhead: u64, n: usize) {
        // As good as standing still, if nothing of it is kept.
        let (playing, playhead) = match playing && self.on {
            true => (true, playhead),
            false => (false, 0),
        };
        self.past.went_on(playing, playhead, n);
        self.past.forget(n);
        self.audio = self.past.ago(self.late[0], n);
        self.keys = match self.late[0] == self.late[1] {
            true => self.audio,
            false => self.past.ago(self.late[1], n),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(from: usize, len: usize, at: Option<u64>, fresh: bool) -> Piece {
        Piece {
            from,
            len,
            playing: at.is_some(),
            playhead: at.unwrap_or(0),
            fresh,
        }
    }

    #[test]
    fn with_no_delay_it_is_the_present() {
        let mut past = Past::new();
        past.went_on(true, 4_000, 100);
        assert_eq!(*past.ago(0, 100), [piece(0, 100, Some(4_000), false)]);
        past.went_on(true, 4_100, 100);
        assert_eq!(*past.ago(0, 100), [piece(0, 100, Some(4_100), false)]);
    }

    #[test]
    fn what_was_played_before_the_start_belongs_to_no_pass() {
        let mut past = Past::new();
        past.went_on(false, 0, 100);
        past.cut();
        past.went_on(true, 0, 100);
        let first = past.ago(30, 100);
        assert_eq!(
            *first,
            [piece(0, 30, None, false), piece(30, 70, Some(0), true)]
        );
        past.went_on(true, 100, 100);
        assert_eq!(*past.ago(30, 100), [piece(0, 100, Some(70), false)]);
    }

    #[test]
    fn what_has_been_filed_is_not_heard_again_when_the_way_gets_longer() {
        let mut heard = Heard::new();
        heard.want(30, 0);
        heard.settle();
        heard.begin(true, 0, 100);
        heard.cut();
        // The song has stopped, and all that was played has come in.
        heard.begin(false, 100, 100);
        assert_eq!(heard.audio.last(), Some(&piece(30, 70, None, true)));
        heard.want(170, 0);
        heard.settle();
        for _ in 0..4 {
            heard.begin(false, 100, 50);
            assert!(heard.audio.iter().all(|p| !p.playing));
            assert_eq!(heard.audio.iter().map(|p| p.len).sum::<usize>(), 50);
        }
        // What is still on its way is not lost by it.
        heard.cut();
        heard.begin(true, 0, 100);
        heard.want(250, 0);
        heard.settle();
        heard.begin(true, 100, 100);
        heard.begin(true, 200, 100);
        assert_eq!(
            *heard.audio,
            [piece(0, 50, None, false), piece(50, 50, Some(0), true)]
        );
    }

    #[test]
    fn going_round_a_loop_is_heard_a_little_later() {
        let mut past = Past::new();
        past.went_on(true, 1_000, 100);
        past.cut();
        past.went_on(true, 600, 50);
        past.went_on(true, 650, 100);
        // The last hundred are from 650, and were played 80 earlier.
        let pieces = past.ago(80, 100);
        assert_eq!(
            *pieces,
            [
                piece(0, 30, Some(1_070), false),
                piece(30, 70, Some(600), true)
            ]
        );
        past.went_on(true, 750, 100);
        assert_eq!(
            *past.ago(80, 100),
            [piece(0, 100, Some(670), false)],
            "new only once"
        );
    }

    #[test]
    fn a_piece_is_cut_where_recording_begins_and_ends() {
        let whole = piece(10, 100, Some(1_000), true);
        let cut = |at, until| whole.punched(at, until).collect::<Vec<_>>();
        assert_eq!(cut(0, u64::MAX), [whole]);
        assert_eq!(
            cut(1_000, 1_100),
            [whole],
            "where it begins and ends anyway"
        );
        assert_eq!(
            cut(1_030, 1_090),
            [
                piece(10, 30, Some(1_000), true),
                piece(40, 60, Some(1_030), false),
                piece(100, 10, Some(1_090), false),
            ]
        );
        let still = piece(0, 100, None, false);
        assert_eq!(still.punched(5, 50).collect::<Vec<_>>(), [still]);
    }

    #[test]
    fn every_sample_is_accounted_for_whatever_happens() {
        let mut past = Past::new();
        let mut seed = 7u64;
        let mut roll = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        // The same thing kept the slow way: a place for every sample.
        let (mut all, late) = (Vec::new(), 333);
        let (mut playing, mut playhead) = (false, 0);
        for _ in 0..4_000 {
            if roll(6) == 0 {
                (playing, playhead) = (!playing, roll(10_000));
                past.cut();
            }
            let n = 1 + roll(128) as usize;
            past.went_on(playing, playhead, n);
            past.forget(128);
            all.extend((0..n as u64).map(|i| playing.then_some(playhead + i)));
            playhead += if playing { n as u64 } else { 0 };
            let mut next = 0;
            for p in past.ago(late, n).iter() {
                assert_eq!(p.from, next, "no gaps");
                next += p.len;
                for i in 0..p.len {
                    let back = late as usize + n - p.from - i;
                    let was = all.len().checked_sub(back).and_then(|at| all[at]);
                    let says = p.playing.then_some(p.playhead + i as u64);
                    assert_eq!(says, was);
                }
            }
            assert_eq!(next, n);
        }
    }
}
