//! **The speech synthesiser**: it says what is typed into it and sings what is
//! written on the notes, in the voices of the machines that could, from the
//! Voder of 1939 on.
//!
//! | | |
//! |---|---|
//! | [`script`] | what there is to say, worked out before it is played; the song as it is written |
//! | [`voice`] | one voice: where it is in its line, its pitch and its time |
//! | [`mouth`] | what the mouth does, sound by sound: the one place where words become resonances |
//! | [`source`] | the folds of the voice, noise, and resonances |
//! | [`throat`] | the list of the generators |
//! | [`formant`] | the generator all others are measured against |
//! | [`people`] | generators that are no machine: a person, a tuned one, a vocoded one, a choir |
//! | [`hand`] | the Voder's keys |
//! | [`bank`] | a voice from a file |
//! | [`glimpse`] | a line as it will sound, to draw |
//! | [`clock`] | from a generator's own sample rate to the soundcard's |
//! | [`heard`] | how loud that is at any frequency: what the other machines are given |
//! | [`bands`], [`playback`], [`lpc`], [`mea`], [`chips`], [`waves`] | the other machines |
//! | [`params`], [`presets`] | the parameters, and the voices that come with it |
//!
//! The words themselves (the dictionary, syllables, rhythm, melody) are
//! `applause-speech`'s.
//!
//! # What is kept where
//!
//! The parameters are ordinary parameters. The text is the plugin's state
//! ([`Plugin::takes_state`]): the session hands new text to the [`Desk`], which
//! works out how it is said there and then and leaves the result for the audio
//! thread to pick up.
//!
//! # Before the beat
//!
//! A singer puts the vowel on the beat and the consonants in front of it. A
//! note arrives on the beat, when it is too late for that. So the desk is told
//! of the whole track beforehand ([`TakesState::foretell`]), and while the song
//! plays the synth begins each syllable as much earlier as its consonants take.
//! When the note itself arrives its voice is already there. The same list says
//! which note follows on from which, and how long each lasts. A key that is
//! played live comes unannounced: its consonants are on the beat, and short.

pub mod bands;
pub mod bank;
pub mod chips;
pub mod clock;
pub mod formant;
pub mod glimpse;
pub mod hand;
pub mod heard;
pub mod lpc;
pub mod mea;
pub mod mouth;
pub mod params;
pub mod people;
pub mod playback;
pub mod presets;
pub mod script;
pub mod source;
pub mod throat;
pub mod voice;
pub mod waves;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use applause_plugin::{
    Foretold, Inbox, Marks, NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, SongPosition,
    TakesState, Watch,
};
use applause_speech::syllable::{self, MOST as MOST_SOUNDS};
use applause_speech::text::Spelled;
pub use applause_speech::ways;
pub use applause_speech::{say, spread, Line, Phoneme, Setting};
use applause_speech::{Lyrics, Manner, Phone, Sung};

use crate::crowd::Apart;
use bank::{Asked, Crew, Keeper, Opens};
use hand::Hand;
use params::{Legato, Settings, Values};
use script::{Book, Does, Meets, Score, Script};
use voice::{Frame, Start, Voice};

/// The most voices at once, and some more for the ones that are being cut off.
pub const VOICES: usize = 32;
const SPARE: usize = 6;
/// What one voice at full comes out at: about as loud as the other instruments,
/// with room for a chord of them.
const ROOM: f32 = 0.25;
/// Seconds the consonants of a key played live may take.
const LIVE: f32 = 0.07;
/// Seconds of silence between two notes that are sung apart.
const LETS_GO: f32 = 0.025;
/// The most that is begun before the beat.
const EARLIEST: f32 = 0.35;
/// How many keys that are down are remembered.
const DOWN: usize = 32;
/// How many numbers an editor is told about what is going on.
pub const TOLD: usize = 40;

/// What they are.
pub mod told {
    use super::glimpse::Moment;

    /// How many voices there are.
    pub const VOICES: usize = 0;
    /// The number of the sound the newest is on, or -1.
    pub const SOUND: usize = 1;
    /// Which that is in its line, and how far through it: 3.5 is the middle of
    /// the fourth.
    pub const PLACE: usize = 2;
    pub const HZ: usize = 3;
    /// The key that was pressed for it.
    pub const KEY: usize = 4;
    /// What its generator has to show: for all of them so far how loud the
    /// voice is, the three resonances, hiss, breath, nose, lips, and where it
    /// hisses.
    pub const MOUTH: usize = 8;
    /// And then what the Voder's and the vocoder's bands let through.
    pub const BANDS: usize = MOUTH + 9;

    /// The mouth out of those.
    pub fn mouth(told: &[f32]) -> Moment {
        let at = |k: usize| told.get(MOUTH + k).copied().unwrap_or(0.0);
        let mut m = Moment::rest();
        if at(1) > 0.0 {
            m.f = [at(1), at(2), at(3)];
            (m.voice, m.hiss, m.breath) = (at(0), at(4), at(5));
            (m.nose, m.lips, m.hiss_hz) = (at(6), at(7), at(8));
        }
        m
    }
}

/// Where new text is left, and where the song is told of. See
/// [`Plugin::takes_state`].
pub struct Desk {
    book: Inbox<Book>,
    score: Inbox<Score>,
    rate: AtomicU32,
    kept: Mutex<Kept>,
    /// The voice from a file, if there is one.
    crew: Inbox<Crew>,
    asked: Asked,
    keeper: Keeper,
    opens: Opens,
    me: Weak<Desk>,
}

/// What the desk needs both of to work out either.
#[derive(Default)]
struct Kept {
    script: Script,
    told: Vec<Foretold>,
}

impl Desk {
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The voice from a file, for the window. None if there is none.
    pub fn file(&self) -> Option<bank::Told> {
        self.keeper.told()
    }

    /// Something to say or sing is different.
    fn changed(&self, kept: &Kept) {
        if let Some(me) = self.me.upgrade() {
            self.keeper.changed(&me, kept.script.voice.as_ref());
        }
    }

    fn score(&self, kept: &Kept) {
        let rate = f32::from_bits(self.rate.load(Ordering::Relaxed));
        let words = script::syllables(&kept.script.words);
        self.score
            .put(Box::new(Score::new(&kept.told, &words, rate)));
    }
}

impl TakesState for Desk {
    fn put_state(&self, state: Option<&[u8]>) {
        let script = state.and_then(Script::from_bytes).unwrap_or_default();
        let mut kept = self.lock();
        self.book.put(Box::new(Book::new(&script)));
        let sung = kept.script.words != script.words;
        kept.script = script;
        if sung && !kept.told.is_empty() {
            self.score(&kept);
        }
        self.changed(&kept);
    }

    fn looks_ahead(&self) -> bool {
        true
    }

    fn foretell(&self, notes: &[Foretold]) {
        let mut kept = self.lock();
        kept.told = notes.to_vec();
        self.score(&kept);
        self.changed(&kept);
    }

    fn waiting(&self) -> usize {
        self.keeper.waiting(&self.asked)
    }

    fn any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// One pole, for the low and the high end of what comes out.
#[derive(Clone, Copy, Default)]
struct Pole(f32);

impl Pole {
    #[inline]
    fn low(&mut self, x: f32, g: f32) -> f32 {
        let v = (x - self.0) * g;
        let y = v + self.0;
        let next = y + v;
        self.0 = if next.abs() < 1e-15 { 0.0 } else { next };
        y
    }
}

pub struct SpeechSynth {
    values: Values,
    settings: Settings,
    stale: bool,
    tempo: f64,
    desk: Arc<Desk>,
    book: Box<Book>,
    score: Box<Score>,
    voices: Vec<Voice>,
    crew: Box<Crew>,
    marks: Marks,
    /// The keys about to go down that are one phrase with a note before them, a
    /// bit each.
    slurred: u128,
    lyrics: Lyrics,
    /// Which of the words a note with nothing on it sings next, and when the
    /// last note began.
    word: usize,
    last_on: u64,
    /// The vowel that was sung last, for a note that only carries it on.
    vowel: Phoneme,
    now: u64,
    born: u64,
    sr: f32,
    bend: f32,
    wheel: f32,
    pedal: bool,
    /// The keys that are down and were not foretold, the last one last.
    down: Vec<u8>,
    hand: Hand,
    /// Where the song is at the beginning of the block, and after each jump in
    /// it.
    song: [SongPosition; 8],
    places: usize,
    volume: f32,
    poles: [[Pole; 2]; 2],
    quiet: u32,
    watch: Arc<Watch>,
    /// Samples since it was last told.
    untold: u32,
}

const NOWHERE: SongPosition = SongPosition {
    frame: 0,
    playing: false,
    recording: false,
    sample: 0,
    beat: 0.0,
    tempo: 120.0,
    meter: (4, 4),
    bar: 0,
    bar_start: 0.0,
    looping: None,
};

/// How a note of the song has to do with the one before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Joins {
    /// The same voice goes on.
    On,
    /// It lets go of one and begins the other.
    Afresh,
    /// Not at all.
    Not,
}

/// A note with nothing known about it yet.
const START: Start<'static> = Start {
    phones: &[],
    melody: &[],
    hold: None,
    pitch: 60,
    velocity: 0.8,
    lasts: None,
    room: LIVE,
    from: None,
    singer: (0, 1),
    moved: 0.0,
    followed: false,
    early: 0.0,
    next: None,
    then: None,
    how: Manner::PLAIN,
};

impl SpeechSynth {
    pub fn new() -> Self {
        Self::opening(bank::open)
    }

    /// One that opens its voices some other way.
    pub fn opening(opens: Opens) -> Self {
        // The dictionary's first asking must not be while playing.
        let _ = applause_speech::english::Reader::get();
        let values = Values::default();
        let settings = Settings::read(&values, 120.0);
        let script = Script::default();
        let book = Box::new(Book::new(&script));
        let desk = Arc::new_cyclic(|me| Desk {
            book: Inbox::new(),
            score: Inbox::new(),
            rate: AtomicU32::new(48_000f32.to_bits()),
            kept: Mutex::new(Kept {
                script,
                told: Vec::new(),
            }),
            crew: Inbox::new(),
            asked: Asked::default(),
            keeper: Keeper::default(),
            opens,
            me: me.clone(),
        });
        Self {
            volume: settings.volume,
            values,
            settings,
            stale: false,
            tempo: 120.0,
            desk,
            book,
            score: Box::default(),
            voices: (0..VOICES + SPARE).map(Voice::new).collect(),
            crew: Box::default(),
            marks: Marks::default(),
            slurred: 0,
            lyrics: Lyrics::default(),
            word: 0,
            last_on: u64::MAX,
            vowel: Phoneme::AA,
            now: 0,
            born: 0,
            sr: 48_000.0,
            bend: 0.0,
            wheel: 0.0,
            pedal: false,
            down: Vec::with_capacity(DOWN),
            hand: Hand::default(),
            song: [NOWHERE; 8],
            places: 0,
            poles: Default::default(),
            quiet: u32::MAX,
            watch: Watch::new(TOLD),
            untold: 0,
        }
    }

    /// Put a whole sound on it: a preset, or a test's.
    pub fn load(&mut self, params: &[(u32, f32)], script: &Script) {
        self.values = Values::default();
        for &(id, v) in params {
            self.values.set(id, v);
        }
        self.desk.put_state(Some(&script.to_bytes()));
        self.stale = true;
        self.catch_up();
    }

    fn catch_up(&mut self) {
        self.desk.book.take(&mut self.book);
        self.desk.score.take(&mut self.score);
        if self.desk.crew.take(&mut self.crew) {
            self.stale = true;
            self.voices.iter_mut().for_each(Voice::another);
        }
        if std::mem::take(&mut self.stale) {
            self.settings = Settings::read(&self.values, self.tempo);
            self.desk.asked.put(&self.settings);
            self.crew.fit(&mut self.settings);
            if self.by_hand() {
                self.hand.put(&mut self.settings.own);
            }
        }
    }

    /// Where the song is at `frame` of this block, if it is moving.
    fn place(&self, frame: usize) -> Option<u64> {
        let here = self.song[..self.places]
            .iter()
            .rev()
            .find(|p| p.frame as usize <= frame)?;
        let at = here.sample + (frame as i64 - i64::from(here.frame));
        (here.playing && at >= 0).then_some(at as u64)
    }

    /// Seconds a section begins before its time, so that the middle of it is on
    /// it.
    fn early(&self) -> f32 {
        let s = &self.settings;
        (s.way.as_ref()).map_or(0.0, |w| people::early(&Apart::singers(w.loose), w.many()))
    }

    /// Whether a note goes on from the one before it, as things are set.
    fn joins(&self, n: &script::Note) -> Joins {
        if n.after.is_none() {
            return Joins::Not;
        }
        let set = self.settings.legato;
        match (n.how.joins, n.meets) {
            (Some(true), _) => Joins::On,
            (Some(false), Meets::Touch) => Joins::Afresh,
            (Some(false), _) => Joins::Not,
            // What is written as a held vowel is one.
            (None, Meets::Touch) if n.does == Does::Holds => Joins::On,
            (None, Meets::Touch) if set == Legato::Never => Joins::Afresh,
            (None, Meets::Touch) => Joins::On,
            (None, Meets::Over) if set == Legato::Over => Joins::On,
            (None, _) => Joins::Not,
        }
    }

    /// The note that goes on from this one or takes its place, and which of the
    /// two.
    fn then(&self, n: &script::Note) -> Option<(&script::Note, Joins)> {
        let t = &self.score.notes[n.then? as usize];
        Some((t, self.joins(t))).filter(|(_, j)| *j != Joins::Not)
    }

    /// Whether the voice of a note goes on to another.
    fn is_followed(&self, n: &script::Note) -> bool {
        matches!(self.then(n), Some((_, Joins::On)))
    }

    /// The sound the voice of a note goes on to. A voice from a file knows what
    /// it has been told of, and nothing else.
    fn goes_to(&self, n: &script::Note) -> Option<Phone> {
        if self.settings.generator.number == throat::FROM_FILE {
            return None;
        }
        match self.then(n)? {
            (t, Joins::On) => match &t.does {
                Does::Sings(s) => s.phones.first().copied(),
                _ => None,
            },
            _ => None,
        }
    }

    /// Seconds a note that only holds a vowel moves before its beat.
    fn lead(&self, n: &script::Note) -> f32 {
        let before = n.after.map(|a| &self.score.notes[a as usize]);
        match before.filter(|_| self.settings.glide_ahead && self.joins(n) == Joins::On) {
            Some(b) => {
                let leap = f32::from(n.pitch) - f32::from(b.pitch);
                0.5 * voice::glide(&self.settings, &n.how, leap)
            }
            None => 0.0,
        }
    }

    /// Seconds a syllable needs in front of its beat.
    fn onset(&self, n: &script::Note) -> f32 {
        let before = match &n.does {
            Does::Sings(s) => s.onset() * self.settings.consonants * n.how.consonants,
            Does::Holds => self.lead(n),
            Does::Nothing => return 0.0,
        };
        let mut most = EARLIEST;
        let before_it = n.after.filter(|_| self.joins(n) != Joins::Not);
        if let Some(a) = before_it.map(|a| &self.score.notes[a as usize]) {
            // Not all of the note before.
            most = most.min(0.45 * (n.at - a.at) as f32 / self.sr);
        }
        (before + self.early()).min(most)
    }

    /// The next syllable that has to begin before its note, from `frame` on and
    /// before `to`, and not one of the `after` first notes: at which frame, and
    /// which note.
    fn due(&self, frame: usize, after: usize, to: usize) -> Option<(usize, usize)> {
        if !(self.settings.sings && self.settings.early) || self.score.notes.is_empty() {
            return None;
        }
        let p = self.place(frame)?;
        let looping = self.song[self.places - 1].looping;
        let many = to.saturating_sub(frame);
        let far = (EARLIEST * self.sr) as u64 + many as u64 + 1;
        let mut best: Option<(usize, usize)> = None;
        let mut look = |from: u64, until: u64, shift: i64| {
            for k in self.score.from(from).max(after)..self.score.notes.len() {
                let n = &self.score.notes[k];
                if n.at >= until {
                    break;
                }
                let onset = (self.onset(n) * self.sr) as i64;
                if onset <= 0 {
                    continue;
                }
                let begins = n.at as i64 + shift - onset - p as i64;
                if begins >= 0 && begins < many as i64 {
                    let at = frame + begins as usize;
                    if best.is_none_or(|b| at < b.0) {
                        best = Some((at, k));
                    }
                }
            }
        };
        match looping.filter(|l| p < l.end && l.end > l.start) {
            Some(l) => {
                look(p, (p + far).min(l.end), 0);
                if p + far > l.end {
                    // Round to the beginning of it.
                    let over = p + far - l.end;
                    look(l.start, l.start + over, (l.end - l.start) as i64);
                }
            }
            None => look(p, p + far, 0),
        }
        best
    }

    /// Begin a syllable that its note has not come for yet.
    fn begin_early(&mut self, k: usize) {
        let n = &self.score.notes[k];
        let note = Some((n.at, n.pitch));
        let room = self.onset(n);
        if self.voices.iter().any(|v| v.is_active() && v.note == note) {
            return;
        }
        match n.does {
            Does::Holds => {
                self.hold_note(k, room);
            }
            _ => self.sing_note(k, room, 0.7),
        }
    }

    /// Seconds until a note of the song has to be done with its vowel and what
    /// comes after it, if it has to be: not when the next one carries it on.
    fn lasts(&self, n: &script::Note) -> Option<f32> {
        let written = (n.samples > 0).then(|| n.samples as f32 / self.sr);
        let until = |t: &script::Note| (t.at - n.at) as f32 / self.sr - self.onset(t);
        match self.then(n) {
            Some((t, Joins::On)) if t.does == Does::Holds => None,
            Some((t, Joins::On)) => Some(until(t)),
            // Done a moment before the other begins.
            Some((t, _)) => {
                let all = until(t) - LETS_GO;
                // And with its ringing on, if it is one that does.
                let rings = matches!(&n.does, Does::Sings(s) if s.hold + 1 == s.phones.len());
                let tail = if rings { self.settings.release } else { 0.0 };
                Some((all - tail.min(0.4 * all)).min(written?).max(0.02))
            }
            None => written,
        }
    }

    /// The note that follows one, and how many seconds after it that begins.
    fn next(&self, n: &script::Note) -> Option<(f32, u8)> {
        let (t, _) = self.then(n).filter(|(_, j)| *j == Joins::On)?;
        Some(((t.at - n.at) as f32 / self.sr - self.onset(t), t.pitch))
    }

    /// Go on with the vowel of the note before to this one, `early` seconds
    /// before its time. Whether there was anybody to.
    fn hold_note(&mut self, k: usize, early: f32) -> bool {
        let n = &self.score.notes[k];
        let note = Some((n.at, n.pitch));
        let before = self.before(n);
        let start = Start {
            pitch: n.pitch,
            lasts: self.lasts(n),
            followed: self.is_followed(n),
            early: early.min(self.early()),
            next: self.next(n),
            then: self.goes_to(n),
            how: n.how,
            ..START
        };
        let mut there = false;
        for v in &mut self.voices {
            if v.is_holding() && v.note == before && before.is_some() {
                v.slide(&start, early);
                v.note = note;
                there = true;
            }
        }
        there
    }

    /// The note whose voice one goes on with, as voices know it.
    fn before(&self, n: &script::Note) -> Option<(u64, u8)> {
        let a = n.after.filter(|_| self.joins(n) == Joins::On)?;
        let b = &self.score.notes[a as usize];
        Some((b.at, b.pitch))
    }

    /// Begin a note of the song. `room` is how long there is for its
    /// consonants.
    fn sing_note(&mut self, k: usize, room: f32, velocity: f32) {
        let n = &self.score.notes[k];
        let Does::Sings(s) = &n.does else { return };
        let before = self.before(n);
        let early = self.early().min(room - LIVE.min(room));
        let start = Start {
            phones: &s.phones,
            hold: Some(s.hold),
            pitch: n.pitch,
            velocity,
            lasts: self.lasts(n),
            room: room - early,
            followed: self.is_followed(n),
            early,
            next: self.next(n),
            then: self.goes_to(n),
            how: n.how,
            ..START
        };
        self.vowel = s.phones[s.hold].what;
        let f = Frame {
            s: &self.settings,
            sr: self.sr,
            bend: self.bend,
            wheel: self.wheel,
        };
        let note = Some((n.at, n.pitch));
        begin(
            &mut self.voices,
            &mut self.crew,
            &f,
            start,
            note,
            &mut self.born,
            |v| before.is_some() && v.note == before,
        );
    }

    fn press(&mut self, frame: u32, pitch: u8, velocity: f32) {
        let lasts = self.marks.length(frame, pitch).map(|n| n as f32 / self.sr);
        let known = self.place(frame as usize).and_then(|at| {
            let from = self.score.from(at);
            let same = self.score.notes[from..].iter().take_while(|n| n.at == at);
            same.enumerate()
                .find(|(_, n)| n.pitch == pitch)
                .map(|(k, _)| from + k)
        });
        // Two keys pressed together are a chord.
        let with_last = self.now.wrapping_sub(self.last_on) < (0.02 * self.sr) as u64;
        match (self.settings.sings, known) {
            (false, _) => self.speak(frame, known, pitch, velocity, lasts),
            (true, Some(k)) => self.sing_known(k, velocity),
            (true, None) => {
                self.sing(frame, pitch, velocity, lasts, with_last);
                self.down.retain(|k| *k != pitch);
                if self.down.len() < DOWN {
                    self.down.push(pitch);
                }
            }
        }
        self.last_on = self.now;
        self.slurred &= !(1 << (pitch & 127));
    }

    fn speak(
        &mut self,
        frame: u32,
        known: Option<usize>,
        pitch: u8,
        velocity: f32,
        lasts: Option<f32>,
    ) {
        let how = ways::read(self.marks.of(frame, pitch)).1;
        let written = known.and_then(|k| self.score.notes[k].line.as_deref());
        let found = match written {
            Some(line) => Some((line, i32::from(pitch) - 60)),
            None => self.book.phrase(pitch),
        };
        let Some((line, moved)) = found else { return };
        let start = Start {
            phones: &line.phones,
            melody: &line.melody,
            pitch,
            velocity,
            lasts,
            moved: moved as f32,
            how,
            ..START
        };
        let f = Frame {
            s: &self.settings,
            sr: self.sr,
            bend: self.bend,
            wheel: self.wheel,
        };
        begin(
            &mut self.voices,
            &mut self.crew,
            &f,
            start,
            None,
            &mut self.born,
            |_| false,
        );
    }

    /// A note of the song has come.
    fn sing_known(&mut self, k: usize, velocity: f32) {
        let n = &self.score.notes[k];
        let note = Some((n.at, n.pitch));
        let pitch = n.pitch;
        match &n.does {
            Does::Sings(_) => {
                let mut there = false;
                for v in &mut self.voices {
                    if v.is_active() && v.note == note && !v.is_fading() {
                        v.struck(&self.settings, velocity);
                        there = true;
                    }
                }
                if !there {
                    self.sing_note(k, LIVE, velocity);
                }
            }
            Does::Holds => {
                let lasts = self.lasts(n);
                let how = n.how;
                let came = |v: &Voice| v.is_active() && v.note == note && !v.is_fading();
                if !self.voices.iter().any(came) && !self.hold_note(k, 0.0) {
                    return self.carry(pitch, velocity, lasts, how);
                }
                // As hard as this one is.
                for v in self.voices.iter_mut().filter(|v| came(v)) {
                    v.struck(&self.settings, velocity);
                }
            }
            Does::Nothing => {}
        }
    }

    /// A key that nobody knew of.
    fn sing(&mut self, frame: u32, pitch: u8, velocity: f32, lasts: Option<f32>, with: bool) {
        let slurred = self.slurred & 1 << (pitch & 127) != 0;
        self.slurred &= !(1 << (pitch & 127));
        let mut sounds = [Spelled::NONE; MOST_SOUNDS];
        let mut room = [Phone::new(Phoneme::AA); MOST_SOUNDS];
        let mark = self.marks.of(frame, pitch);
        let mut how = ways::read(mark).1;
        if slurred {
            how.joins.get_or_insert(true);
        }
        let lasts = lasts.map(|l| l * how.lasts);
        let again = [Phone::new(self.vowel)];
        let (phones, hold) = match self.lyrics.read(mark, with, &mut sounds) {
            Sung::Hold if how.joins == Some(false) => (&again[..], Some(0)),
            Sung::Hold => return self.carry(pitch, velocity, lasts, how),
            Sung::Says(n) => {
                let (n, hold) = syllable::sung(&sounds[..n], &mut room);
                (&room[..n], hold)
            }
            Sung::Nothing if self.book.words.is_empty() => (&room[..1], Some(0)),
            Sung::Nothing => {
                if !with && self.last_on != u64::MAX {
                    self.word += 1;
                }
                let words = &self.book.words;
                let w = &words[self.word % words.len()];
                let plain = Manner {
                    joins: how.joins.filter(|_| !slurred),
                    ..how
                };
                if plain == Manner::PLAIN {
                    how = w.how;
                    if slurred {
                        how.joins.get_or_insert(true);
                    }
                }
                (&w.phones[..], Some(w.hold))
            }
        };
        let Some(hold) = hold else { return };
        self.vowel = phones[hold].what;
        let start = Start {
            phones,
            hold: Some(hold),
            pitch,
            velocity,
            lasts,
            how,
            ..START
        };
        let f = Frame {
            s: &self.settings,
            sr: self.sr,
            bend: self.bend,
            wheel: self.wheel,
        };
        let just = (0.05 * self.sr) as u32;
        let set = self.settings.legato;
        // One key after another, that is, and not a chord.
        let over = set == Legato::Over && !with || how.joins == Some(true);
        let alone = over || self.settings.voices <= self.settings.singers;
        let joins = how.joins.unwrap_or(set != Legato::Never);
        begin(
            &mut self.voices,
            &mut self.crew,
            &f,
            start,
            None,
            &mut self.born,
            |v| joins && (alone || v.released && v.since <= just),
        );
    }

    /// Carry the last vowel on at another pitch.
    fn carry(&mut self, pitch: u8, velocity: f32, lasts: Option<f32>, how: Manner) {
        let just = (0.08 * self.sr) as u32;
        let phones = [Phone::new(self.vowel)];
        let start = Start {
            phones: &phones,
            hold: Some(0),
            pitch,
            velocity,
            lasts,
            how,
            ..START
        };
        let mut there = false;
        for which in 0..self.settings.singers {
            let v = (self.voices.iter_mut())
                .filter(|v| v.is_holding() && !v.is_fading() && v.singer == which)
                .filter(|v| !v.released || v.since <= just)
                .max_by_key(|v| (v.released, v.born));
            if let Some(v) = v {
                v.slide(&start, 0.0);
                v.struck(&self.settings, velocity);
                there = true;
            }
        }
        if there {
            return;
        }
        let f = Frame {
            s: &self.settings,
            sr: self.sr,
            bend: self.bend,
            wheel: self.wheel,
        };
        begin(
            &mut self.voices,
            &mut self.crew,
            &f,
            start,
            None,
            &mut self.born,
            |_| false,
        );
    }

    fn lift(&mut self, pitch: u8) {
        let pedal = self.pedal;
        self.down.retain(|k| *k != pitch);
        // With one voice for all of them, it goes back to a key that is still
        // down: so a trill is one key held and another tapped.
        let s = &self.settings;
        let one = s.sings && (s.voices <= s.singers || s.legato == Legato::Over);
        let voices = &self.voices;
        let sung = |k: &&u8| {
            let mut all = voices.iter().filter(|v| v.is_active() && !v.released);
            all.any(|v| v.pitch == **k && !v.is_fading())
        };
        let back = self.down.iter().rev().find(|k| !sung(k)).copied();
        if let Some(back) = back.filter(|_| one && !pedal) {
            let mut there = false;
            for v in &mut self.voices {
                if v.pitch == pitch && !v.released && v.is_open() {
                    let start = Start {
                        pitch: back,
                        how: v.how(),
                        ..START
                    };
                    v.slide(&start, 0.0);
                    there = true;
                }
            }
            if there {
                return;
            }
        }
        for v in &mut self.voices {
            if !v.is_active() || v.released || v.pitch != pitch {
                continue;
            }
            match pedal {
                true => v.kept = true,
                false => v.release(&self.settings),
            }
        }
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if self.by_hand() => self.finger(pitch, velocity),
            NoteEvent::Off { pitch, .. } if self.by_hand() => self.finger(pitch, 0.0),
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                ..
            } if velocity > 0.0 => self.press(frame, pitch, velocity),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.lift(pitch),
            NoteEvent::Slur { pitch, .. } => self.slurred |= 1 << (pitch & 127),
            NoteEvent::PitchBend { value, .. } => self.bend = f32::from(value) / 8192.0 * 2.0,
            NoteEvent::Cc {
                controller, value, ..
            } => match controller {
                1 => self.wheel = f32::from(value) / 127.0,
                64 => {
                    self.pedal = value >= 64;
                    if !self.pedal {
                        for v in self.voices.iter_mut().filter(|v| v.kept) {
                            v.release(&self.settings);
                        }
                    }
                }
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                let ours = |v: &&mut Voice| v.is_active() && v.pitch == pitch && !v.is_fading();
                for v in self.voices.iter_mut().filter(ours) {
                    match which {
                        NoteExpr::Tuning => v.expression(Some(value), None),
                        NoteExpr::Modulation => v.expression(None, Some(value.clamp(0.0, 1.0))),
                        NoteExpr::Pressure => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether the keys are the Voder's.
    fn by_hand(&self) -> bool {
        hand::plays(self.settings.generator, &self.settings.own)
    }

    /// One of its keys goes down, or up. It is one voice, that is there while
    /// anybody plays it.
    fn finger(&mut self, key: u8, velocity: f32) {
        self.hand.press(key, velocity);
        self.hand.put(&mut self.settings.own);
        if velocity <= 0.0 {
            return;
        }
        let pitch = self.hand.pitch.unwrap_or(self.settings.pitch.round() as u8);
        let mut there = false;
        for v in &mut self.voices {
            if v.is_holding() && !v.is_fading() {
                v.slide(&Start { pitch, ..START }, 0.0);
                there = true;
            }
        }
        if there || key == pitch {
            return;
        }
        let start = Start {
            phones: &[Phone::new(Phoneme::AA)],
            hold: Some(0),
            pitch,
            velocity: 1.0,
            ..START
        };
        let f = Frame {
            s: &self.settings,
            sr: self.sr,
            bend: self.bend,
            wheel: self.wheel,
        };
        let (voices, crew) = (&mut self.voices, &mut self.crew);
        begin(voices, crew, &f, start, None, &mut self.born, |_| false);
    }

    /// `seconds` of the Voder have gone by.
    fn pass(&mut self, seconds: f32) {
        self.hand.pass(seconds);
        self.hand.put(&mut self.settings.own);
        if !self.hand.is_playing() {
            for v in &mut self.voices {
                v.release(&self.settings);
            }
        }
    }

    fn output(&mut self, l: &mut [f32], r: &mut [f32]) {
        let s = &self.settings;
        let turn = |hz: f32| {
            let g = (std::f32::consts::PI * (hz / self.sr).min(0.49)).tan();
            g / (1.0 + g)
        };
        let (low, high) = (turn(s.low_cut), turn(s.high_cut));
        let open = s.high_cut >= 21_999.0;
        let near = 1.0 - (-1.0 / (0.005 * self.sr)).exp();
        let mut volume = self.volume;
        for (l, r) in l.iter_mut().zip(r) {
            volume += (s.volume - volume) * near;
            for (y, [a, b]) in [l, r].into_iter().zip(&mut self.poles) {
                let x = *y - a.low(*y, low);
                *y = if open { x } else { b.low(x, high) } * volume * ROOM;
            }
        }
        self.volume = match (s.volume - volume).abs() < 1e-6 {
            true => s.volume,
            false => volume,
        };
    }

    /// Tell whoever is watching what the newest voice is doing.
    fn tell(&mut self) {
        let mut told = [0.0f32; TOLD];
        let number = self.settings.generator.number;
        told[told::VOICES] = self.voices.iter().filter(|v| v.is_active()).count() as f32;
        told[told::SOUND] = -1.0;
        let by_hand = self.by_hand();
        let all = self.voices.iter_mut().enumerate();
        let newest = all.filter(|(_, v)| v.is_active());
        if let Some((k, v)) = newest.max_by_key(|(_, v)| v.born) {
            if let Some((what, at, through, hz)) = v.place() {
                // Ten fingers do not say which sound they are after.
                let what = if by_hand { Phoneme::SIL } else { what };
                told[told::SOUND] = what.index() as f32;
                told[told::PLACE] = at as f32 + through;
                told[told::HZ] = hz;
            }
            told[told::KEY] = f32::from(v.pitch);
            v.show(
                number,
                self.crew.speakers.get_mut(k),
                &mut told[told::MOUTH..],
            );
        }
        self.watch.tell(&told);
    }
}

/// Give a note to as many voices as it has singers: the ones that sang what it
/// follows, if `goes_on` knows them, or free ones.
fn begin(
    voices: &mut [Voice],
    crew: &mut Crew,
    f: &Frame<'_>,
    start: Start<'_>,
    note: Option<(u64, u8)>,
    born: &mut u64,
    goes_on: impl Fn(&Voice) -> bool,
) {
    // People are as many as they are by themselves.
    let of = match f.s.way {
        Some(_) => 1,
        None => f.s.singers.clamp(1, f.s.voices.max(1)),
    };
    let first = *born;
    for which in 0..of {
        let start = Start {
            singer: (which, of),
            ..start
        };
        *born += 1;
        // The one nearest in pitch, if it could be any of several.
        let carry = (voices.iter_mut())
            .filter(|v| v.is_active() && !v.is_fading() && v.singer == which)
            .filter(|v| v.born <= first && goes_on(v))
            .min_by_key(|v| (v.pitch.abs_diff(start.pitch), std::cmp::Reverse(v.born)));
        if let Some(v) = carry.filter(|_| start.hold.is_some()) {
            v.sing_on(f, &start);
            v.born = *born;
            v.note = note;
            continue;
        }
        let sounding = |v: &&mut Voice| v.is_active() && !v.is_fading();
        if voices.iter_mut().filter(sounding).count() >= f.s.voices {
            let missed = voices.iter_mut().filter(sounding);
            if let Some(v) = missed.min_by_key(|v| (!v.released, v.born)) {
                v.cut();
            }
        }
        // A free one, or the one that has been fading longest.
        let free = (voices.iter_mut().enumerate())
            .min_by_key(|(_, v)| (v.is_active(), !v.is_fading(), v.born));
        if let Some((k, v)) = free {
            v.start(f, &start, crew.speakers.get_mut(k));
            v.born = *born;
            v.singer = which;
            v.note = note;
        }
    }
}

/// What a generator that goes by [`mouth`] has to show: how loud, the three
/// resonances, the hiss, the breath, the nose and the lips.
pub(crate) fn show(f: &mouth::Frame, voice: f32, to: &mut [f32]) -> usize {
    let all = [
        voice,
        f.f[0],
        f.f[1],
        f.f[2],
        f.hiss,
        f.breath,
        f.nose,
        f.lips,
        glimpse::hiss_hz(f),
    ];
    let n = all.len().min(to.len());
    to[..n].copy_from_slice(&all[..n]);
    n
}

impl Default for SpeechSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for SpeechSynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Speech Synth"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sr = sample_rate.max(8000.0);
        self.desk.rate.store(self.sr.to_bits(), Ordering::Relaxed);
        self.all_notes_off();
        // With the breath and the wavering each of them began with.
        self.voices = (0..VOICES + SPARE).map(Voice::new).collect();
        (self.now, self.born) = (0, 0);
        (self.bend, self.wheel) = (0.0, 0.0);
        self.poles = Default::default();
        self.quiet = u32::MAX;
        self.places = 0;
        self.stale = true;
        self.catch_up();
        self.volume = self.settings.volume;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        self.catch_up();
        let n = l.len().min(r.len());
        for e in notes {
            self.marks.hear(e);
        }
        let begin = self.now;
        let mut events = notes.iter().peekable();
        let mut at = 0;
        // The syllable that has to begin next, before its note comes.
        let mut due = self.due(0, 0, n);
        loop {
            self.now = begin + at as u64;
            while let Some((_, k)) = due.filter(|(frame, _)| *frame <= at) {
                self.begin_early(k);
                due = self
                    .due(at, k + 1, at + 1)
                    .or_else(|| self.due(at + 1, 0, n));
            }
            while let Some(e) = events.next_if(|e| e.frame() as usize <= at) {
                self.event(e);
            }
            if at >= n {
                break;
            }
            let mut to = events.peek().map_or(n, |e| (e.frame() as usize).min(n));
            if let Some((frame, _)) = due {
                to = to.min(frame);
            }
            let hand = self.by_hand();
            if hand {
                let until = (self.hand.until() * self.sr).min(1e9) as usize;
                to = to.min(at + until.max(16));
            }
            let to = to.max(at + 1);
            let f = Frame {
                s: &self.settings,
                sr: self.sr,
                bend: self.bend,
                wheel: self.wheel,
            };
            let all = self.voices.iter_mut().enumerate();
            for (k, v) in all.filter(|(_, v)| v.is_active()) {
                v.render(
                    &f,
                    self.crew.speakers.get_mut(k),
                    &mut l[at..to],
                    &mut r[at..to],
                );
                self.quiet = 0;
            }
            if hand {
                self.pass((to - at) as f32 / self.sr);
            }
            at = to;
        }
        self.now = begin + n as u64;
        self.marks.forget();
        if self.quiet < self.sr as u32 {
            self.output(&mut l[..n], &mut r[..n]);
            self.quiet += n as u32;
        } else {
            self.volume = self.settings.volume;
            self.poles = Default::default();
        }
        // As often as a picture could use it, whatever the block.
        self.untold += n as u32;
        if self.watch.on() && self.untold as f32 >= 0.008 * self.sr {
            self.untold = 0;
            self.tell();
        }
        // Where the next block is it will be told again.
        self.places = 0;
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if self.values.set(id, value) {
            self.stale = true;
            // A voice from a file is told at once: whoever renders a song waits
            // for it before there is any sound to find out in.
            (self.desk.asked).put(&Settings::read(&self.values, self.tempo));
        }
    }

    fn follows_song(&self) -> bool {
        true
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.places = song.len().min(self.song.len());
        self.song[..self.places].copy_from_slice(&song[..self.places]);
        let Some(tempo) = song.first().map(|s| s.tempo) else {
            return;
        };
        if tempo.is_finite() && tempo > 0.0 && tempo != self.tempo {
            self.tempo = tempo;
            self.stale = true;
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }

    fn all_notes_off(&mut self) {
        self.slurred = 0;
        self.pedal = false;
        self.down.clear();
        self.hand = Hand::default();
        self.lyrics.forget();
        self.word = 0;
        self.last_on = u64::MAX;
        for v in self.voices.iter_mut().filter(|v| v.is_active()) {
            v.silence();
        }
    }
}
