use std::time::{Duration, Instant};

use super::*;
use crate::kit::{line, pitch_of, rms, sung};
use crate::play::play;
use Phoneme as P;

const RATE: f32 = 16_000.0;

/// What it was asked to say, as names and pitches.
type Log = Arc<Mutex<Vec<String>>>;

/// A voice that hums, and writes down what it is asked for.
struct Hums {
    log: Log,
    /// Sit there until nobody wants it, at a phrase with so many sounds.
    stuck_at: usize,
}

impl Says for Hums {
    fn say(&mut self, phrase: &Phrase, wanted: &Wanted<'_>) -> Result<Option<Said>, String> {
        let names: Vec<&str> = phrase.phones.iter().map(|p| p.what.name()).collect();
        self.log.lock().unwrap().push(names.join(" "));
        while phrase.phones.len() == self.stuck_at {
            if !wanted.still() {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if phrase.phones[0].what == P::ZH {
            return Err("no such sound".into());
        }
        let (mut samples, mut starts) = (Vec::new(), vec![0]);
        let mut phase = 0.0f32;
        for (p, hz) in phrase.phones.iter().zip(&phrase.hz) {
            for _ in 0..(p.long * RATE) as usize {
                phase = (phase + hz[0] / RATE).fract();
                let loud = if p.what.is_voiced() { 0.5 } else { 0.0 };
                samples.push(loud * (1.0 - 2.0 * phase));
            }
            starts.push(samples.len());
        }
        Ok(Some(Said {
            samples,
            starts,
            pitch: None,
        }))
    }
}

fn hums(stuck_at: usize) -> (Arc<dyn Bank>, Log) {
    let log = Log::default();
    let about = About {
        name: "hum".into(),
        rate: RATE,
        settings: settings(vec![
            from_0_to_1("Own melody", 1.0),
            from_0_to_1("Colour", 0.0),
        ]),
        ..About::default()
    };
    let says = Hums {
        log: log.clone(),
        stuck_at,
    };
    (Ahead::open(about, says).unwrap(), log)
}

fn expect(bank: &dyn Bank, lines: &[Coming], own: &[f32; OWN]) {
    bank.expect(lines, &Body::default(), own);
    let began = Instant::now();
    while bank.waiting() > 0 {
        assert!(began.elapsed() < Duration::from_secs(30), "never ready");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn asked(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.lock().unwrap())
}

fn song() -> Vec<Coming> {
    let mut song = sung(&[
        (&[(P::M, 0.1), (P::AA, 0.4)], 220.0),
        (&[(P::N, 0.1), (P::IY, 0.4)], 247.0),
        (&[(P::L, 0.1), (P::UW, 0.4)], 262.0),
        (&[(P::L, 0.1), (P::OW, 0.4)], 294.0),
    ]);
    // A moment to breathe, and then a rest.
    song[2].gap = 0.1;
    song[3].gap = 1.0;
    song
}

#[test]
fn what_is_sung_without_a_breath_is_worked_out_as_one_and_only_once() {
    let (bank, log) = hums(0);
    let own = [0.0; OWN];
    let mut song = song();
    expect(&*bank, &song, &own);
    assert_eq!(
        asked(&log),
        ["M AA N IY SIL L UW", "L OW"].map(String::from)
    );
    expect(&*bank, &song, &own);
    assert!(asked(&log).is_empty());
    // A note is moved: its own phrase, and nothing else.
    song[3].hz = 330.0;
    expect(&*bank, &song, &own);
    assert!(asked(&log).is_empty(), "a take follows the note");
    song[3].line = line(&[(P::M, 0.1), (P::OW, 0.4)]);
    expect(&*bank, &song, &own);
    assert_eq!(asked(&log), ["M OW"]);
    // How much of its own melody it keeps is heard without working it out
    // again; everything else is another voice.
    let other = {
        let mut own = own;
        own[0] = 0.5;
        own
    };
    expect(&*bank, &song, &other);
    assert!(asked(&log).is_empty());
    let mut other = own;
    other[1] = 0.5;
    expect(&*bank, &song, &other);
    assert_eq!(asked(&log).len(), 2);
}

#[test]
fn a_change_stops_what_is_being_worked_out() {
    let (bank, log) = hums(3);
    let own = [0.0; OWN];
    let stuck = sung(&[(&[(P::M, 0.1), (P::AA, 0.4), (P::N, 0.1)], 220.0)]);
    bank.expect(&stuck, &Body::default(), &own);
    let began = Instant::now();
    while log.lock().unwrap().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(bank.waiting(), 1);
    let other = sung(&[(&[(P::L, 0.1), (P::AA, 0.4)], 220.0)]);
    expect(&*bank, &other, &own);
    assert_eq!(asked(&log), ["M AA N", "L AA"]);
    // And the thread ends with the bank, even if it was in the middle.
    bank.expect(&stuck, &Body::default(), &own);
    drop(bank);
}

#[test]
fn it_is_played_at_the_note_wherever_that_has_gone_since() {
    let (bank, _) = hums(0);
    let own = [0.0; OWN];
    let patience = Duration::from_secs(30);
    let mut song = song();
    let sing = |song: &[Coming]| play(&*bank, song, &Body::default(), &own, patience).unwrap();
    let one = sing(&song);
    assert_eq!(one.samples, sing(&song).samples, "not the same twice");
    song[0].hz = 277.0;
    for (played, wanted) in [(one, 220.0), (sing(&song), 277.0)] {
        let at = played.starts[0][1];
        let vowel = &played.samples[at + 2400..at + 6000];
        let hz = pitch_of(vowel, RATE);
        assert!((hz / wanted - 1.0).abs() < 0.006, "{hz} for {wanted}");
        assert!(rms(vowel) > 0.05);
    }
}

#[test]
fn what_it_cannot_say_is_silent_and_the_rest_is_not() {
    let (bank, log) = hums(0);
    let own = [0.0; OWN];
    let mut song = sung(&[
        (&[(P::ZH, 0.1), (P::AA, 0.4)], 220.0),
        (&[(P::M, 0.1), (P::AA, 0.4)], 220.0),
    ]);
    song[1].gap = 1.0;
    let patience = Duration::from_secs(30);
    let out = play(&*bank, &song, &Body::default(), &own, patience).unwrap();
    let vowel = |i: usize| &out.samples[out.starts[i][1] + 1600..out.starts[i][2]];
    assert!(rms(vowel(0)) < 1e-4 && rms(vowel(1)) > 0.05);
    assert_eq!(asked(&log).len(), 2);
    // Not tried for ever.
    expect(&*bank, &song, &own);
    assert!(asked(&log).is_empty());
}

#[test]
fn a_page_is_said_a_sentence_at_a_time() {
    let (bank, log) = hums(0);
    let text = "One two. Three four. ".repeat(20);
    let page = Coming {
        line: applause_speech::say(&text),
        hz: 120.0,
        gap: 0.0,
        free: true,
    };
    expect(&*bank, &[page], &[0.0; OWN]);
    let asked = asked(&log);
    assert!(asked.len() >= 20, "{}", asked.len());
    assert!(asked.iter().all(|a| a.split(' ').count() < MOST_SOUNDS));
}

/// As an instrument does: a syllable that is sung on from another has the last
/// sound of that before its own.
#[test]
fn sung_on_from_another_line_or_begun_in_the_middle_it_is_heard() {
    let (bank, log) = hums(0);
    let own = [0.0; OWN];
    let song = sung(&[
        (&[(P::M, 0.1), (P::AA, 0.4)], 220.0),
        (&[(P::N, 0.1), (P::IY, 0.4)], 220.0),
    ]);
    expect(&*bank, &song, &own);
    let mut speaker = bank.speaker();
    let mut speak = |coming: &Coming, from: Option<Phone>, pieces: std::ops::Range<usize>| {
        let mut phones: Vec<Phone> = from.into_iter().collect();
        let first = phones.len();
        phones.extend(&coming.line.phones);
        let mut out = Vec::new();
        for piece in pieces {
            let t = piece as f32 * 0.0025;
            let on = usize::from(t >= 0.1);
            let now = applause_speech::Now {
                phones: &phones,
                melody: &[],
                key: coming.line.key(),
                at: first + on,
                into: t - 0.1 * on as f32,
                left: if on == 0 { 0.1 - t } else { 0.5 - t },
                hz: [220.0; 2],
                loud: [1.0; 2],
                joined: first > 0,
                free: false,
                body: Body::default(),
                own: &own,
            };
            let mut some = [0.0; 40];
            speaker.speak(&now, &mut some);
            out.extend(some);
        }
        out
    };
    let vowel = |out: &[f32]| rms(&out[4000..7000]);
    assert!(vowel(&speak(&song[0], None, 0..200)) > 0.05);
    let before = song[0].line.phones[1];
    assert!(vowel(&speak(&song[1], Some(before), 0..200)) > 0.05);
    // From the second note on, with nothing before it.
    let mut other = bank.speaker();
    std::mem::swap(&mut speaker, &mut other);
    let mut now = applause_speech::Now {
        phones: &song[1].line.phones,
        melody: &[],
        key: song[1].line.key(),
        at: 1,
        into: 0.1,
        left: 0.2,
        hz: [220.0; 2],
        loud: [1.0; 2],
        joined: false,
        free: false,
        body: Body::default(),
        own: &own,
    };
    let mut out = [0.0; 1600];
    speaker.speak(&now, &mut out);
    assert!(rms(&out) > 0.05);
    // It was never asked for like that, and is worked out when it is.
    asked(&log);
    expect(&*bank, &song[1..], &own);
    assert_eq!(asked(&log), ["N IY"]);
    // After its end comes silence under the same name, and not the line again.
    let rest = [Phone::new(P::SIL)];
    (now.phones, now.at, now.into, now.left) = (&rest, 0, 0.0, 1.0);
    speaker.speak(&now, &mut out);
    speaker.speak(&now, &mut out);
    assert!(rms(&out[800..]) < 1e-4);
}
