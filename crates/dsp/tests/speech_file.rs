//! **A voice from a file** on the speech synth, with a file that is none: what
//! it is told, when, and that it is heard.

mod speaking;

use applause_dsp_shared as _;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use applause_dsp::speech::params::{own, param as p};
use applause_dsp::speech::script::{Phrase, Script};
use applause_dsp::speech::throat::FROM_FILE;
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{NoteEvent, Plugin, TakesState};
use applause_speech::voice::{Setting, OWN};
use applause_speech::{Bank, Body, Coming, Now, Speaks};
use speaking::{Stage, Sung};

/// What it was last told, and what its speakers were asked for.
#[derive(Default)]
struct Book {
    lines: Vec<Coming>,
    own: [f32; OWN],
    told: usize,
    spoken: Vec<(u64, f32, [f32; OWN])>,
}

static BOOK: Mutex<Option<Arc<Mutex<Book>>>> = Mutex::new(None);
static ALONE: Mutex<()> = Mutex::new(());
static SLOW: AtomicBool = AtomicBool::new(false);
static ALIVE: AtomicUsize = AtomicUsize::new(0);

struct Paper {
    book: Arc<Mutex<Book>>,
    people: Vec<String>,
}

struct Reader(Arc<Mutex<Book>>, f32);

impl Drop for Reader {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, SeqCst);
    }
}

impl Speaks for Reader {
    fn rate(&self, _: &Body, _: &[f32; OWN]) -> f32 {
        16_000.0
    }

    fn begin(&mut self) {
        self.1 = 0.0;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let mut book = self.0.lock().unwrap();
        if book.spoken.last().is_none_or(|s| s.0 != now.key) {
            book.spoken.push((now.key, now.hz[0], *now.own));
        }
        for out in out {
            self.1 = (self.1 + now.hz[0] / 16_000.0).fract();
            *out = 0.3 * (std::f32::consts::TAU * self.1).sin();
        }
    }
}

const SETTINGS: &[Setting] = &[
    Setting {
        name: "Who",
        least: 0.0,
        most: 2.0,
        usual: 0.0,
        names: &["Ann", "Bob", "Cy"],
    },
    Setting {
        name: "Haste",
        least: 10.0,
        most: 20.0,
        usual: 12.0,
        names: &[],
    },
];

impl Bank for Paper {
    fn name(&self) -> &str {
        "Paper"
    }

    fn speaker(&self) -> Box<dyn Speaks> {
        ALIVE.fetch_add(1, SeqCst);
        Box::new(Reader(self.book.clone(), 0.0))
    }

    fn expect(&self, lines: &[Coming], _: &Body, own: &[f32; OWN]) {
        let mut book = self.book.lock().unwrap();
        book.lines = lines.to_vec();
        book.own = *own;
        book.told += 1;
    }

    fn pitch(&self) -> Option<f32> {
        Some(220.0)
    }

    fn settings(&self) -> &'static [Setting] {
        SETTINGS
    }

    fn speakers(&self) -> &[String] {
        &self.people
    }
}

fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    if SLOW.load(SeqCst) {
        std::thread::sleep(Duration::from_millis(150));
    }
    if path.ends_with("missing") {
        return Err("missing cannot be opened".into());
    }
    let book = Arc::new(Mutex::new(Book::default()));
    *BOOK.lock().unwrap() = Some(book.clone());
    Ok(Arc::new(Paper {
        book,
        people: ["Ann", "Bob", "Cy"].map(String::from).into(),
    }))
}

fn script(file: Option<&str>, says: &str, words: &str) -> Script {
    let mut s = Script::default();
    s.phrases = vec![Phrase {
        key: 60,
        text: says.into(),
    }];
    s.words = words.into();
    s.voice = file.map(Into::into);
    s
}

fn ready(desk: &dyn TakesState) {
    let since = Instant::now();
    while desk.waiting() > 0 {
        assert!(since.elapsed() < Duration::from_secs(5), "never ready");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn synth(params: &[(u32, f32)], script: &Script) -> (SpeechSynth, Arc<Mutex<Book>>) {
    let mut s = SpeechSynth::opening(open);
    s.prepare(48_000.0, 256);
    s.load(
        &[&[(p::GENERATOR, FROM_FILE as f32)], params].concat(),
        script,
    );
    ready(&*s.takes_state().unwrap());
    let book = BOOK.lock().unwrap().clone().expect("it was opened");
    (s, book)
}

fn say(s: &mut SpeechSynth, pitch: u8) -> f32 {
    let on = [NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 1.0,
        channel: 0,
    }];
    let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
    let mut most = 0.0f32;
    for b in 0..60 {
        s.process(&mut l, &mut r, if b == 0 { &on } else { &[] });
        most = l.iter().fold(most, |m, y| m.max(y.abs()));
    }
    most
}

#[test]
fn it_is_told_every_phrase_and_then_speaks_them() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut s, book) = synth(&[], &script(Some("/a/paper"), "Good morning.", ""));
    let key = {
        let book = book.lock().unwrap();
        assert_eq!(book.lines.len(), 1);
        assert!(book.lines[0].free);
        assert!(
            (book.lines[0].hz - 220.0).abs() < 0.1,
            "{}",
            book.lines[0].hz
        );
        assert_eq!(book.own[..2], [0.0, 12.0], "as it usually is");
        book.lines[0].line.key()
    };
    assert!(say(&mut s, 60) > 0.05);
    let first = book.lock().unwrap().spoken[0];
    assert_eq!(first.0, key, "what it says is what it was told");
    assert!((first.1 / 220.0).log2().abs() < 0.8, "{}", first.1);
    assert_eq!(first.2[..2], [0.0, 12.0]);
}

#[test]
fn a_song_is_told_part_by_part_with_the_lengths_of_its_notes() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut s, book) = synth(&[(p::MODE, 1.0)], &script(Some("/a/paper"), "", ""));
    let notes = [
        Sung(0.3, 0.5, 60, "lo-"),
        Sung(0.8, 0.5, 62, "ver"),
        Sung(1.3, 0.7, 64, "-"),
        Sung(2.4, 0.4, 60, "come"),
    ];
    // Once to be told of it, and once more when it has had the time.
    Stage::default().play_on(&mut s, &notes);
    ready(&*s.takes_state().unwrap());
    book.lock().unwrap().spoken.clear();
    s.all_notes_off();
    Stage::default().play_on(&mut s, &notes);
    let book = book.lock().unwrap();
    let vowel = |k: usize| {
        let phones = &book.lines[k].line.phones;
        phones.iter().map(|p| p.long).fold(0.0, f32::max)
    };
    assert_eq!(book.lines.len(), 3);
    assert!((vowel(0) - 0.5).abs() < 0.01, "{}", vowel(0));
    assert!(vowel(1) > 1.0, "the one that is held: {}", vowel(1));
    assert_eq!(book.lines[1].gap, 0.0);
    assert!(book.lines[2].gap > 0.0);
    let said: Vec<u64> = book.spoken.iter().map(|s| s.0).collect();
    let told: Vec<u64> = book.lines.iter().map(|l| l.line.key()).collect();
    assert_eq!(said, told, "each is the one it was told of");
}

#[test]
fn its_settings_are_in_its_own_terms_and_turning_one_is_told() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut s, book) = synth(&[], &script(Some("/a/paper"), "One.", ""));
    let told = book.lock().unwrap().told;
    s.set_param(own(FROM_FILE, 0), 1.0);
    s.set_param(own(FROM_FILE, 1), 0.5);
    let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
    s.process(&mut l, &mut r, &[]);
    let desk = s.takes_state().unwrap();
    assert!(desk.waiting() > 0, "it has not been told yet");
    ready(&*desk);
    {
        let book = book.lock().unwrap();
        assert!(book.told > told);
        assert_eq!(book.own[..2], [2.0, 15.0]);
    }
    say(&mut s, 60);
    assert_eq!(book.lock().unwrap().spoken[0].2[..2], [2.0, 15.0]);
}

#[test]
fn one_that_cannot_be_opened_says_why_and_the_formant_voice_stands_in() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = SpeechSynth::opening(open);
    s.prepare(48_000.0, 256);
    let sets = [(p::GENERATOR, FROM_FILE as f32)];
    s.load(&sets, &script(Some("/a/missing"), "Hello.", ""));
    let desk = s.takes_state().unwrap();
    ready(&*desk);
    let desk = desk
        .any()
        .unwrap()
        .downcast_ref::<applause_dsp::speech::Desk>();
    let told = desk.unwrap().file().expect("there is a file");
    assert_eq!(told.wrong.as_deref(), Some("missing cannot be opened"));
    assert!(say(&mut s, 60) > 0.02);
}

#[test]
fn opening_one_keeps_nobody_waiting_and_taking_it_away_frees_it() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let before = ALIVE.load(SeqCst);
    let mut s = SpeechSynth::opening(open);
    s.prepare(48_000.0, 256);
    SLOW.store(true, SeqCst);
    let t = Instant::now();
    s.load(
        &[(p::GENERATOR, FROM_FILE as f32)],
        &script(Some("/a/paper"), "Hello.", ""),
    );
    assert!(t.elapsed() < Duration::from_millis(100));
    let desk = s.takes_state().unwrap();
    assert_eq!(desk.waiting(), 1);
    ready(&*desk);
    SLOW.store(false, SeqCst);
    assert!(ALIVE.load(SeqCst) > before);
    say(&mut s, 60);
    desk.put_state(Some(&script(None, "Hello.", "").to_bytes()));
    let since = Instant::now();
    while ALIVE.load(SeqCst) > before {
        assert!(since.elapsed() < Duration::from_secs(5), "still there");
        std::thread::sleep(Duration::from_millis(20));
        // The audio thread hands the old ones back, and the next delivery
        // frees them.
        say(&mut s, 60);
        desk.put_state(Some(&script(Some("/a/missing"), "", "").to_bytes()));
        std::thread::sleep(Duration::from_millis(120));
        desk.put_state(None);
    }
}
