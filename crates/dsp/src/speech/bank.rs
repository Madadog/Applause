//! **A voice from a file**, opened and looked after away from the audio thread.
//!
//! What kinds of files there are is `applause-voices`' business; here is what an
//! instrument does with one, whatever it is ([`Bank`]). There is a [`Crew`] of
//! speakers, one for each voice there can be, which the audio thread is given
//! whole. And there is the [`Keeper`]: a thread that opens the file, so that
//! nobody waits for it, and tells the bank what is going to be said each time
//! the words, the song or the voice's settings change, for a bank that has to
//! work that out beforehand. There is none until a file is asked for.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use applause_speech::voice::{Setting, OWN};
use applause_speech::{Bank, Body, Coming, Line, Speaks};

use super::params::{Fit, Settings};
use super::script::{Book, Does, Score};
use super::throat::{self, FROM_FILE};
use super::{Desk, SPARE, VOICES};

/// How a file is opened.
pub type Opens = fn(&Path) -> Result<Arc<dyn Bank>, String>;

/// Open a voice. What is wrong with one that cannot be opened is said in words
/// for the screen.
pub fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    applause_voices::open(path)
}

/// What the audio thread needs of a bank.
#[derive(Default)]
pub struct Crew {
    /// One for each voice, or none.
    pub speakers: Vec<Box<dyn Speaks>>,
    settings: &'static [Setting],
    /// The pitch it is at home at.
    pitch: Option<f32>,
}

impl Crew {
    fn of(bank: &dyn Bank) -> Crew {
        Crew {
            speakers: (0..VOICES + SPARE).map(|_| bank.speaker()).collect(),
            settings: bank.settings(),
            pitch: bank.pitch(),
        }
    }

    /// Put `s` in this voice's own terms, if it is the one that speaks: its
    /// settings where the parameters have them, and its pitch as far from the
    /// one it is at home at as the parameter is from where that rests.
    pub fn fit(&self, s: &mut Settings) {
        if s.generator.number != FROM_FILE {
            return;
        }
        if self.speakers.is_empty() {
            // The formant voice, as it usually is.
            let knobs = throat::generator(0).knobs;
            s.own = std::array::from_fn(|k| knobs.get(k).map_or(0.0, |k| k.rest));
            return;
        }
        s.own = own(self.settings, &s.own);
        s.pitch = pitch(self.pitch, s.pitch);
    }
}

/// Where a file's setting is, for a parameter that is between 0 and 1, or under
/// that for as it usually is.
pub fn turned(s: &Setting, at: f32) -> f32 {
    if at < 0.0 {
        return s.usual;
    }
    let v = s.least + at.min(1.0) * (s.most - s.least);
    if s.names.is_empty() {
        v
    } else {
        v.round()
    }
}

/// The parameter that puts `s` at `value`.
pub fn turn_to(s: &Setting, value: f32) -> f32 {
    ((value - s.least) / (s.most - s.least).max(1e-6)).clamp(0.0, 1.0)
}

fn own(settings: &[Setting], at: &[f32; OWN]) -> [f32; OWN] {
    std::array::from_fn(|k| settings.get(k).map_or(0.0, |s| turned(s, at[k])))
}

/// Where the pitch parameter rests, as a note number.
const REST: f32 = 69.0 + 12.0 * -2.0; // 110 hertz

fn pitch(home: Option<f32>, at: f32) -> f32 {
    match home.filter(|hz| *hz > 20.0) {
        Some(hz) => 69.0 + 12.0 * (hz / 440.0).log2() + at - REST,
        None => at,
    }
}

/// What a bank has to know about the parameters, as the audio thread last had
/// them.
pub struct Asked {
    /// Goes up with every change.
    times: AtomicU32,
    values: [AtomicU32; ASKED],
}

const ASKED: usize = 12 + OWN;

impl Default for Asked {
    fn default() -> Self {
        Self {
            times: AtomicU32::new(0),
            values: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
}

/// [`Asked`], read.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Want {
    speaks: bool,
    sings: bool,
    by_key: bool,
    free: bool,
    tune: f32,
    pitch: f32,
    body: Body,
    own: [f32; OWN],
}

impl Asked {
    /// On the audio thread, with every change of a parameter.
    pub fn put(&self, s: &Settings) {
        let b = &s.body;
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let these = [
            flag(s.generator.number == FROM_FILE),
            flag(s.sings),
            flag(s.by_key),
            flag(s.fit == Fit::Itself),
            s.tune,
            s.pitch,
            b.size,
            b.breath,
            b.whisper,
            b.rough,
            b.press,
            b.open,
        ];
        let all = these.iter().chain(&s.own);
        let mut new = false;
        for (slot, v) in self.values.iter().zip(all) {
            new |= slot.swap(v.to_bits(), SeqCst) != v.to_bits();
        }
        if new {
            self.times.fetch_add(1, SeqCst);
        }
    }

    fn read(&self) -> Want {
        let v: [f32; ASKED] = std::array::from_fn(|k| f32::from_bits(self.values[k].load(SeqCst)));
        Want {
            speaks: v[0] > 0.5,
            sings: v[1] > 0.5,
            by_key: v[2] > 0.5,
            free: v[3] > 0.5,
            tune: v[4],
            pitch: v[5],
            body: Body {
                size: v[6],
                breath: v[7],
                whisper: v[8],
                rough: v[9],
                press: v[10],
                open: v[11],
            },
            own: std::array::from_fn(|k| v[12 + k]),
        }
    }
}

/// What the window shows about the file.
#[derive(Clone)]
pub struct Told {
    pub name: String,
    pub settings: &'static [Setting],
    /// Who is in it. The first setting is which.
    pub speakers: Arc<[String]>,
    /// How much of what is coming is still being worked out.
    pub waiting: usize,
    /// What is wrong with it, for one that cannot be opened.
    pub wrong: Option<String>,
}

type Opened = Result<Arc<dyn Bank>, String>;

/// The file the words are to be said by, as far as that has got.
#[derive(Default)]
pub(super) struct File {
    wanted: Option<PathBuf>,
    /// The one that has been opened, or why it could not be.
    is: Option<(PathBuf, Opened)>,
    speakers: Arc<[String]>,
    /// Something is different since the bank was last told, and since when.
    since: Option<Instant>,
    /// Which [`Asked`] it was told by.
    times: u32,
    running: bool,
}

impl File {
    fn bank(&self) -> Option<&Arc<dyn Bank>> {
        let (path, bank) = self.is.as_ref()?;
        bank.as_ref()
            .ok()
            .filter(|_| Some(path) == self.wanted.as_ref())
    }

    /// Whether the file that is wanted has been looked at.
    fn is_open(&self) -> bool {
        self.is.as_ref().map(|i| &i.0) == self.wanted.as_ref()
    }
}

/// How long nothing may have changed before a bank is told: somebody who types
/// is not done after every letter.
const SETTLED: Duration = Duration::from_millis(200);
/// How often the thread looks.
const LOOK: Duration = Duration::from_millis(50);

/// The one who looks after the file.
#[derive(Default)]
pub struct Keeper(Mutex<File>);

impl Keeper {
    fn lock(&self) -> std::sync::MutexGuard<'_, File> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The words or the song are different, or it is another file. Returns at
    /// once.
    pub(super) fn changed(&self, desk: &Arc<Desk>, path: Option<&PathBuf>) {
        let mut kept = self.lock();
        kept.wanted = path.cloned();
        kept.since = Some(Instant::now());
        if kept.wanted.is_some() && !kept.running {
            kept.running = true;
            let desk = Arc::downgrade(desk);
            let thread = std::thread::Builder::new().name("speech voice".into());
            if thread.spawn(move || keep(&desk)).is_err() {
                kept.running = false;
            }
        }
    }

    pub fn waiting(&self, asked: &Asked) -> usize {
        let kept = self.lock();
        if kept.wanted.is_none() {
            return 0;
        }
        let Some(bank) = kept.bank() else {
            return usize::from(!kept.is_open());
        };
        let late = kept.since.is_some() || kept.times != asked.times.load(SeqCst);
        bank.waiting() + usize::from(late)
    }

    pub fn told(&self) -> Option<Told> {
        let kept = self.lock();
        let path = kept.wanted.as_ref()?;
        let file = path.file_name().unwrap_or(path.as_os_str());
        let mut told = Told {
            name: file.to_string_lossy().into_owned(),
            settings: &[],
            speakers: kept.speakers.clone(),
            waiting: 0,
            wrong: None,
        };
        match kept.is.as_ref().filter(|_| kept.is_open()) {
            None => told.waiting = 1,
            Some((_, Err(why))) => told.wrong = Some(why.clone()),
            Some((_, Ok(bank))) => {
                told.name = bank.name().into();
                told.settings = bank.settings();
                told.waiting = bank.waiting();
            }
        }
        Some(told)
    }
}

/// The thread: until the synth is gone, or wants no file.
fn keep(desk: &Weak<Desk>) {
    loop {
        {
            let Some(desk) = desk.upgrade() else { return };
            if !look(&desk) {
                return;
            }
        }
        std::thread::sleep(LOOK);
    }
}

/// Do what there is to do. False when that is nothing any more.
fn look(desk: &Desk) -> bool {
    let mut kept = desk.keeper.lock();
    let Some(path) = kept.wanted.clone() else {
        kept.running = false;
        kept.is = None;
        kept.speakers = Arc::default();
        desk.crew.put(Box::default());
        return false;
    };
    if !kept.is_open() {
        // Nobody is kept waiting while it is read.
        drop(kept);
        let run = std::panic::AssertUnwindSafe(|| (desk.opens)(&path));
        let bank = std::panic::catch_unwind(run)
            .unwrap_or_else(|_| Err("something in the file could not be read".into()));
        let crew = bank
            .as_ref()
            .map_or_else(|_| Crew::default(), |b| Crew::of(&**b));
        let mut kept = desk.keeper.lock();
        kept.speakers = bank
            .as_ref()
            .map_or_else(|_| Arc::default(), |b| b.speakers().into());
        kept.is = Some((path, bank));
        kept.since = Some(Instant::now() - SETTLED);
        desk.crew.put(Box::new(crew));
        return true;
    }
    let times = desk.asked.times.load(SeqCst);
    if times != kept.times {
        kept.times = times;
        kept.since = Some(Instant::now());
        return true;
    }
    if !kept.since.is_some_and(|t| t.elapsed() >= SETTLED) {
        return true;
    }
    let Some(bank) = kept.bank().cloned() else {
        kept.since = None;
        return true;
    };
    let want = desk.asked.read();
    if want.speaks {
        drop(kept);
        let lines = desk.coming(&want, bank.pitch());
        let own = own(bank.settings(), &want.own);
        bank.expect(&lines, &want.body, &own);
        kept = desk.keeper.lock();
    }
    // Unless it has changed again meanwhile.
    if kept.since.is_some_and(|t| t.elapsed() >= SETTLED) {
        kept.since = None;
    }
    true
}

impl Desk {
    /// Everything that is going to be said, as the voices will be started with
    /// it.
    fn coming(&self, want: &Want, home: Option<f32>) -> Vec<Coming> {
        let (script, told) = {
            let kept = self.lock();
            (kept.script.clone(), kept.told.clone())
        };
        let rate = f32::from_bits(self.rate.load(SeqCst));
        let hz = |note: f32| 440.0 * 2f32.powf((note - 69.0) / 12.0);
        let mut out = Vec::new();
        let words = super::script::syllables(&script.words);
        let score = Score::new(&told, &words, rate);
        if want.sings {
            sung(&score, want.tune, &mut out);
            // And for a hand on the keys.
            out.extend(words.iter().map(|w| Coming {
                line: alone(&w.phones),
                hz: hz(pitch(home, want.pitch)),
                gap: 1.0,
                free: false,
            }));
            return out;
        }
        let middle = |key: f32, moved: f32| match want.by_key {
            true => hz(key + want.tune),
            false => hz(pitch(home, want.pitch) + moved + want.tune),
        };
        let mut say = |line: &Line, hz: f32| {
            out.push(Coming {
                line: line.clone(),
                hz,
                gap: 1.0,
                free: want.free,
            });
        };
        for n in &score.notes {
            if let Some(line) = &n.line {
                let key = f32::from(n.pitch);
                say(line, middle(key, key - 60.0));
            }
        }
        for (key, line) in &Book::new(&script).phrases {
            say(line, middle(f32::from(*key), 0.0));
        }
        out
    }
}

fn alone(phones: &[applause_speech::Phone]) -> Line {
    Line {
        phones: phones.to_vec(),
        ..Line::default()
    }
}

/// The notes of a song, part by part: each syllable after the one it is sung on
/// from.
fn sung(score: &Score, tune: f32, out: &mut Vec<Coming>) {
    let notes = &score.notes;
    for first in notes.iter().filter(|n| !n.goes_on()) {
        let mut gap = 1.0;
        let mut next = Some(first);
        while let Some(n) = next {
            if let Does::Sings(s) = &n.does {
                out.push(Coming {
                    line: alone(&s.phones),
                    hz: 440.0 * 2f32.powf((f32::from(n.pitch) + tune - 69.0) / 12.0),
                    gap,
                    free: false,
                });
                gap = 0.0;
            }
            next = n.then.map(|k| &notes[k as usize]).filter(|n| n.goes_on());
        }
    }
}
