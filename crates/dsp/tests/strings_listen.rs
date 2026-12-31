//! **The strings, to be listened to**: a short phrase for each kind of
//! instrument, with what its hands can do, as WAV files and an `index.txt` that
//! says what to listen for.
//!
//! Ignored, since no test can hear. Say where to put them:
//!
//! ```text
//! APPLAUSE_LISTEN=/tmp/strings cargo test -p applause-dsp \
//!     --test strings_listen -- --ignored
//! ```
//!
//! A part is notes with spaces between. `C4+E4*1/2@80(slide)` is a chord that
//! is followed after one beat, held for two, played at 80 of 100, and has
//! `slide` written on it; what is left out is as it was for the note before,
//! but for what is written. `_` is a space in what is written, `.*2` a rest,
//! `[64=127]` a controller.

use applause_dsp_shared as _;

use std::fmt::Write as _;
use std::path::Path;

use applause_dsp::strings::instruments::Instrument;
use applause_dsp::strings::StringPlayer;
use applause_plugin::{mark_events, NoteEvent, Plugin};

const SR: usize = 48_000;
const BLOCK: usize = 256;

fn pitch(name: &str) -> u8 {
    let (step, rest) = name.split_at(1);
    let step = "C D EF G A B".find(step).expect("a note") as i32;
    let (bend, octave) = match rest.strip_prefix('#') {
        Some(o) => (1, o),
        None => match rest.strip_prefix('b') {
            Some(o) => (-1, o),
            None => (0, rest),
        },
    };
    (step + bend + 12 * (octave.parse::<i32>().unwrap() + 1)) as u8
}

/// What happens when, in beats; notes end before others begin.
fn read(part: &str) -> (Vec<(f64, u8, NoteEvent)>, f64) {
    let mut out = Vec::new();
    let (mut now, mut step, mut hold, mut loud) = (0.0, 1.0, 1.0, 0.7);
    for token in part.split_whitespace().filter(|t| *t != "|") {
        if let Some(cc) = token.strip_prefix('[') {
            let (controller, value) = cc.trim_end_matches(']').split_once('=').unwrap();
            let e = NoteEvent::Cc {
                frame: 0,
                controller: controller.parse().unwrap(),
                value: value.parse().unwrap(),
                channel: 0,
            };
            out.push((now, 1, e));
            continue;
        }
        let (token, mark) = match token.split_once('(') {
            Some((t, m)) => (t, m.trim_end_matches(')').replace('_', " ")),
            None => (token, String::new()),
        };
        let (token, at) = match token.split_once('@') {
            Some((t, v)) => (t, Some(v)),
            None => (token, None),
        };
        if let Some(v) = at {
            loud = v.parse::<f32>().unwrap() / 100.0;
        }
        let (notes, long) = match token.split_once('*') {
            Some((t, l)) => (t, Some(l)),
            None => (token, None),
        };
        if let Some(l) = long {
            let (a, b) = l.split_once('/').unwrap_or((l, l));
            (step, hold) = (a.parse().unwrap(), b.parse().unwrap());
        }
        for name in notes.split('+').filter(|n| *n != ".") {
            let pitch = pitch(name);
            let on = NoteEvent::On {
                frame: 0,
                pitch,
                velocity: loud,
                channel: 0,
            };
            for e in mark_events(pitch, &mark).chain([on]) {
                out.push((now, 2, e));
            }
            out.push((now + hold, 0, NoteEvent::Off { frame: 0, pitch, channel: 0 }));
        }
        now += step;
    }
    let end = out.iter().map(|e| e.0).fold(now, f64::max);
    (out, end)
}

fn moved(e: &NoteEvent, to: u32) -> NoteEvent {
    let mut e = *e;
    match &mut e {
        NoteEvent::On { frame, .. }
        | NoteEvent::Off { frame, .. }
        | NoteEvent::Cc { frame, .. }
        | NoteEvent::Mark { frame, .. } => *frame = to,
        other => panic!("{other:?}"),
    }
    e
}

/// Play it, and as long again as it takes to fade.
fn play(name: &str, bpm: f64, part: &str) -> [Vec<f32>; 2] {
    let (mut events, end) = read(part);
    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let beat = 60.0 / bpm * SR as f64;
    let mut s = StringPlayer::new();
    let params = Instrument::named(name).unwrap_or_else(|| panic!("no {name}"));
    s.load(&params.params());
    s.prepare(SR as f32, BLOCK);
    let long = (end * beat) as usize + 3 * SR;
    let (mut l, mut r) = (vec![0.0; long], vec![0.0; long]);
    let mut events = events.into_iter().peekable();
    for (n, (l, r)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
        let mut due = Vec::new();
        while let Some(e) = events.next_if(|e| ((e.0 * beat) as usize) < (n + 1) * BLOCK) {
            let at = ((e.0 * beat) as usize).saturating_sub(n * BLOCK);
            due.push(moved(&e.2, at.min(l.len() - 1) as u32));
        }
        s.process(l, r, &due);
    }
    // To nothing over the last second.
    for x in [&mut l, &mut r] {
        for (k, y) in x[long - SR..].iter_mut().enumerate() {
            *y *= 1.0 - k as f32 / SR as f32;
        }
    }
    [l, r]
}

/// As loud as it comes out, unless that is too loud for a file.
fn write(dir: &Path, name: &str, sound: [Vec<f32>; 2]) {
    let peak = sound.iter().flatten().fold(0.0f32, |m, y| m.max(y.abs()));
    assert!(peak > 0.02 && peak < 4.0, "{name}: {peak}");
    let gain = (0.89 / peak).min(2.0) * 32_767.0;
    let data: Vec<u8> = sound[0]
        .iter()
        .zip(&sound[1])
        .flat_map(|(l, r)| [l, r])
        .flat_map(|y| ((y * gain) as i16).to_le_bytes())
        .collect();
    let mut wav = Vec::with_capacity(data.len() + 44);
    wav.extend(b"RIFF");
    wav.extend((data.len() as u32 + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]);
    wav.extend((SR as u32).to_le_bytes());
    wav.extend((SR as u32 * 4).to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(dir.join(format!("{name}.wav")), wav).unwrap();
}

/// A file, the instrument, how fast, what it plays, and what to listen for.
type Phrase = (&'static str, &'static str, f64, &'static str, &'static str);

const PHRASES: &[Phrase] = &[
    (
        "01-nylon-guitar",
        "Nylon Guitar",
        92.0,
        "E2*.5/2@70 B2 G3 B3 E4 B3 G3 B2 | A2*.5/2 E3 C4 E4 A4@85 E4 C4 E3 |
         D3*.5/2@60 A3 F4 A3 D4 F4(vibrato) A4*1/1 | E2+B2+E3+G#3+B3+E4*2/2@75(rasgueado)
         E2+B2+E3+G#3+B3+E4*2/3@55(roll) | E4*1@70(harmonic) B4(harmonic) E5*2(harmonic)",
        "An arpeggio that rings over itself, a vibrato, a rasgueado and a rolled chord, then \
         three harmonics: thin, clear and without the note of the string under them.",
    ),
    (
        "02-steel-guitar",
        "Steel Guitar",
        112.0,
        "G2+D3+G3+B3+D4+G4*1/1@80(down) G2+D3+G3+B3+D4+G4*.5@55(down) B3+D4+G4(up)
         C3+E3+G3+C4+E4*1@80(down) C3+E3+G3+C4+E4*.5@55(down) C4+E4(up) |
         G2*.5@70(mute) G2(mute) D3(mute) G2(mute) B2(mute) G2(mute) D3(mute) G2(mute) |
         D3*.5/.6@75 E3(hammer) G3 A3(hammer) B3 A3(pull) G3*1 | G2+D3+G3+B3+D4+G4*4@85(down)",
        "Strums down and up, the side of the hand on the strings, and hammer-ons and \
         pull-offs that have no pick in them.",
    ),
    (
        "03-twelve-string",
        "Twelve-String",
        84.0,
        "D3*.5/3@65 A3 D4 F#4 A3 D4 F#4 D4 | B2*.5/3 F#3 D4 F#4 B3 D4 F#4 D4 | G2+B2+D3+G3+B3+G4*4/5@70",
        "Pairs of strings that beat against each other, the low ones an octave apart.",
    ),
    (
        "04-electric-clean",
        "Electric, Both",
        100.0,
        "E3*.5/1.5@65 G3 B3 D4 F#4 D4 B3 G3 | A3*1/1.2@75 B3*1(slide) D4*2(vibrato) |
         E4*.5@80(dead) E4(dead) E4 D4 B3*2(bend)",
        "Two coils together, a slide, dead notes, and a string pushed up by a whole tone.",
    ),
    (
        "05-electric-driven",
        "Electric, Driven",
        120.0,
        "E2*.5@85(mute) E2(mute) E2+B2+E3*1 E2*.5(mute) E2(mute) G2+D3+G3*1 |
         A2*.5(mute) A2(mute) A2+E3+A3*1 C3+G3+C4*2 | G4*2@90(pinch) E4*.5 G4(bend) A4*3(vibrato)",
        "Damped strings against open fifths, then a squeal and a bend: it is driven after \
         the strings, so a chord growls and a single note does not.",
    ),
    (
        "06-lap-steel",
        "Lap Steel",
        72.0,
        "G3+B3+D4*2/2@70 C4+E4+G4*2(slide) | B3*1 D4*1(slide) G4*2(slide_vibrato) |
         E4*1 D4*1(slide) B3*2(vibrato)",
        "A bar instead of fingers: between the notes there is every note.",
    ),
    (
        "07-fingered-bass",
        "Electric Bass, Fingers",
        104.0,
        "E1*.75@75 E1*.25@55 G1*.5@70 A1 B1*1 D2*.5 E2 | A1*.75 A1*.25@55 C2*.5@70 D2 E2*1 G2*.5 A2(slide) |
         E1*1.5 E1*.5(dead) E1*2(mute)",
        "Flesh on round wound strings, a slide, a dead note and the palm.",
    ),
    (
        "08-slap-bass",
        "Slap Bass",
        108.0,
        "E1*.5@90(slap) E2*.25(pop) E1*.25@60(dead) D2*.5@85(pop) E1(slap) G1(slap) G2(pop) A1(slap) A2(pop) |
         E1*.5(slap) D2*.25(pop) E2(hammer) E1*.5(slap) B1(slap) D2(pop) E2*1.5(pop)",
        "The thumb throws the string on the frets and the finger pulls it off them.",
    ),
    (
        "09-fretless-bass",
        "Fretless Bass",
        70.0,
        "D2*2@70(vibrato) F2*1(slide) A2*1 | G2*1.5 F2*.5 D2*2(slide_vibrato) | C2*1 Bb1*1(slide) A1*3(vibrato)",
        "The string buzzes on the wood of the neck, opens a moment after it is plucked, and \
         slides into its notes.",
    ),
    (
        "10-upright-bass",
        "Upright Bass",
        116.0,
        "F1*1@75 A1 C2 D2 | Eb2 D2 C2 A1 | Bb1 D2 F2 E2*.5 F2(dead) | F1*2 C2*.5(dead) F1*3",
        "A walking line: short, round, and all knock at the front.",
    ),
    (
        "11-violin",
        "Violin",
        76.0,
        "G4*1/1.05@60 Bb4*.5/.55 D5 G5*2/2@75 F5*.5/.55@65 Eb5 D5*1 | C5*.5@75(staccato) D5(staccato)
         Eb5(spiccato) F5(spiccato) G5(spiccato) F5(spiccato) D5*1(martele) |
         G4*.5@70(pizz) Bb4(pizz) D5(pizz) G5(pizz) D5*2@50(harmonic) | G4*2@55(bridge_tremolo) G4*2@45(flautando)",
        "One line under the bow, then short strokes that stop, bounce and bite, plucked \
         notes, a harmonic, a shiver close to the bridge, and breath over the fingerboard.",
    ),
    (
        "12-viola-muted",
        "Viola",
        60.0,
        "C4*1/1.05@55(mute) Eb4(mute) G4*2/2(mute) | Ab4*1/1.05(mute) G4(mute) D4*2(mute)",
        "With a mute on the bridge: the same notes behind a curtain.",
    ),
    (
        "13-cello",
        "Cello",
        66.0,
        "C2*1/1.05@65 G2 E3 G3 | A3*2/2@80 G3*1/1.05 F3 | E3*1/1.05@60 D3(slide) C3*2 | C2*1.5/1@85(snap) C2*.5/.2@90(wood) C2(wood) C2*1.5(wood)",
        "From the lowest string up to the third and down again, the end of it pulled on to \
         the fingerboard and struck with the stick.",
    ),
    (
        "14-double-bass-bowed",
        "Double Bass",
        60.0,
        "E1*2@70 G1*2 A1*1/1.05 B1 | E2*2 E1*3@80",
        "How long the lowest string takes to speak, and that it is then in tune.",
    ),
    (
        "15-string-section",
        "Violin Section",
        66.0,
        "G4+D5+B5*4@60 A4+D5+C6*4 | G4+E5+B5*2@75 A4+F#5+A5*2 G4+D5+G5*4@50",
        "Eight violins, each with their own vibrato, and none of them at the same moment.",
    ),
    (
        "16-hardanger-fiddle",
        "Hardanger Fiddle",
        126.0,
        "A4*.5/.55@70 E5 F#5 G#5 A5 G#5 F#5 E5 | D5 E5 F#5 D5 E5*2 | A4+E5*1 A4+F#5 A4+E5*3",
        "The strings under the fingerboard go on singing when the bow has left.",
    ),
    (
        "17-erhu",
        "Erhu",
        60.0,
        "D4*1/1.05@65 F4(slide) G4*2(vibrato) | A4*1/1.05 C5(slide) A4*.5(slide) G4 F4*3(slide_vibrato)",
        "A bow between two strings over a snake's skin, and a hand that slides everywhere.",
    ),
    (
        "18-hurdy-gurdy",
        "Hurdy-Gurdy",
        120.0,
        "G4*.5/.5@70 A4 B4 C5 D5*1 B4*.5 G4 | A4 B4 C5 A4 G4*3",
        "A wheel that never stops, over strings that only drone.",
    ),
    (
        "19-lute",
        "Lute",
        88.0,
        "G2*.5/2@65 D3 Bb3 D4 G4 D4 Bb3 D3 | C3*.5/2 G3 Eb4 G4 D3+A3+F#4*1 G2+D3+Bb3+G4*3(roll)",
        "Gut in pairs under fingertips: soft, and soon gone.",
    ),
    (
        "20-oud",
        "Oud",
        96.0,
        "D3*.5@75 Eb3 F#3 G3 A3 G3*.25 F#3 G3*.5 F#3 | Eb3*.5 F#3(slide) D3*1 A2*.5 D3*2(tremolo) D3*1",
        "No frets and a long quill, with a note held by striking it over and over.",
    ),
    (
        "21-banjo",
        "Bluegrass Banjo",
        144.0,
        "G3*.25/.6@75 B3 G4 D4 B3 G4 D4 B3 | C4 E4 G4 D4 E4 G4 C4 G4 | B3 D4 G4 D4 G3+B3+D4*1.5",
        "A roll that keeps coming back to the short fifth string.",
    ),
    (
        "22-mandolin",
        "Mandolin",
        92.0,
        "E5*1@70(tremolo) D5(tremolo) B4*2(tremolo) | G4*.25 A4 B4 D5 E5*.5 D5 B4*1 | G3+D4+B4+G5*2",
        "Steel in pairs: a tune held up by tremolo, and then picked.",
    ),
    (
        "23-ukulele",
        "Ukulele",
        120.0,
        "C4+E4+G4+C5*1@75(down) C4+E4+G4+C5*.5(down) C4+E4+G4+C5(up) F4+A4+C5+G4*1(down) F4+A4+C5+G4*1(dead) |
         G4+D4+B4+G4*.5(down) G4+D4+B4(up) C4+E4+G4+C5*3(roll)",
        "The high string on the thumb's side, strummed.",
    ),
    (
        "24-sitar",
        "Sitar",
        72.0,
        "C4*1/1.5@75 D4*.5 E4*1.5(bend) | F#4*.5 E4*.5(pull) D4*1(slide) C4*2(vibrato) | C3*.5 G3 C4*3",
        "The bridge is curved and the string buzzes along it, so that its colour moves by \
         itself; under it thirteen others answer.",
    ),
    (
        "25-tanpura",
        "Tanpura",
        50.0,
        "G2*1/4@65 C3 C3 C2*2/5 | G2*1/4 C3 C3 C2*2/6",
        "Four open strings and a thread under each: the partials light up one after another.",
    ),
    (
        "26-koto",
        "Koto",
        76.0,
        "D4*.5/2@70 E4 A4 B4 D5*1 B4*.5 A4(bend) | E4*1(vibrato) D4*.25 E4 A4 B4 E5*3(tremolo)",
        "Silk over movable bridges, with a string pressed behind its bridge.",
    ),
    (
        "27-pipa-shamisen",
        "Pipa",
        100.0,
        "A3*.5@75 D4 E4 A4 A4*2(tremolo) | G4*.25 E4 D4 E4 A3*1 A2+D3+E3+A3*2(rasgueado)",
        "Nails on four strings: a wheel of five fingers on one note, and a sweep.",
    ),
    (
        "28-harp",
        "Harp",
        80.0,
        "C3*.25/3@65 G3 C4 E4 G4 C5 E5 G5 C6*1 G5*.25 E5 C5 G4 | F2*.25/3 C3 A3 C4 F4 A4 C5 F5 C2+C3+G3+E4+C5+E5*4/5(roll)",
        "Every string rings until it is done.",
    ),
    (
        "29-kora",
        "Kora",
        112.0,
        "F3*.5/1.5@70 C4 A3 F4 E4 C4 A3 C4 | D3 A3 F4 A4 G4*.25 F4 E4 D4 C4*2",
        "A bass line and a tune with two thumbs and two fingers, on skin.",
    ),
    (
        "30-harpsichord",
        "Harpsichord, Two Choirs",
        96.0,
        "D3*.5/.45@70 D4 F4 A4 D5 C5*.25/.23 Bb4 A4*.5/.45 G4 | F4 E4 D4 C#4 D3+A3+D4+F4*2(roll)",
        "As loud however it is struck, and the quills are heard falling back.",
    ),
    (
        "31-clavichord-clavinet",
        "Clavinet",
        104.0,
        "E2*.25/.2@90 . E2 G2 . A2 Bb2 B2 D3*.5/.4 E3*.25/.2 D3 . B2 G2 A2 | E2*.25/.2 . E2 G2 . A2 D3 B2 E2*1",
        "A hammer that is also the end of the string.",
    ),
    (
        "32-grand-piano",
        "Grand Piano",
        66.0,
        "[64=127] Db3*.5/1@50 Ab3 F4 Ab4 Db5@70 Ab4@55 F4 Ab3 [64=0] [64=127] Gb2@55 Db3 Bb3 Db4 F4@75 Db4@55 Bb3 Db3 |
         [64=0] Ab2+Eb3+C4+Gb4*2@80 Db2+Ab2+F3+Db4+Ab4*4@45",
        "With the pedal down all of it rings; then loud and soft, which is another colour \
         and not only another loudness.",
    ),
    (
        "33-tack-prepared",
        "Prepared Piano",
        120.0,
        "C3*.5@80 G3 C4 F2 Bb3 C3 G4 D3 | C3 G3 C4 F2 A4*.25 A4 G4 C4 C3*2",
        "Bolts between the strings: a piano that is a set of small gongs.",
    ),
    (
        "34-dulcimer-santur",
        "Hammered Dulcimer",
        120.0,
        "D4*.25/1@70 A4 D5 F#5 A5 F#5 D5 A4 | G4 B4 D5 G5 A4 C#5 E5 A5 | D5*1.5(tremolo) A4*.5 D4+A4+D5*3",
        "Small hammers that bounce, and nothing that damps.",
    ),
    (
        "35-cimbalom",
        "Cimbalom",
        92.0,
        "A2*.5/2@75 E3 C4 E4 A4*1(tremolo) G#4*.25 A4 B4 C5 | D5*.5 C5 B4 A4 E3+B3+G#4*1 A2+E3+A3+C4+A4*3(roll)",
        "Heavier strings and cotton on the sticks.",
    ),
    (
        "36-berimbau",
        "Berimbau",
        104.0,
        "C3*.5@80 C3*.25 C3 D3*.5 C3 | C3(dead) D3*.25 D3 C3*.5 D3 | C3*.5 C3*.25 C3 D3*2",
        "One wire, a gourd and a stone.",
    ),
    (
        "37-everlasting-guitar",
        "Everlasting Guitar",
        60.0,
        "B3*2/2.1@70 D4*2 | F#4*4(vibrato)",
        "An instrument that is not: a magnet keeps a guitar string going for ever.",
    ),
    (
        "38-bowed-piano",
        "Bowed Piano",
        60.0,
        "C3+G3*4@60 C3+Ab3+Eb4*4 | Bb2+F3+D4*5",
        "Another: every string of a piano under a bow of its own.",
    ),
    (
        "39-string-orchestra",
        "String Orchestra",
        60.0,
        "G2+D3+B3+G4+D5+G5*4@60 A2+E3+C4+A4+E5+A5*4@70 | G2+D3+B3+G4+D5+D5*5@50",
        "From the basses on the right to the first violins on the left, and every note has somebody.",
    ),
    (
        "40-guitar-orchestra",
        "Guitar Orchestra",
        84.0,
        "A2+E3+A3+C4+E4*1/2@70 A4*.5 E4 C4*.5 E4 | F2+C3+A3+C4+F4*1/2 A4*.5 F4 C4 F4 | E2+B2+E3+G#3+B3+E4*4@75",
        "Eight strums that are not one, from the left to the right.",
    ),
    (
        "41-electric-double-tracked",
        "Electric, Double-Tracked",
        132.0,
        "E2+B2+E3*.5/.4@90 E2+B2+E3*.25/.2(palm) E2+B2(palm) E2+B2+E3*.5/.4 G2+D3+G3*1/.9 A2+E3+A3*1/.9 | E2+B2+E3*4",
        "Two takes, one on each side, and nothing of either on the other.",
    ),
    (
        "42-mandolin-orchestra",
        "Mandolin Orchestra",
        92.0,
        "D4+D5*2(tremolo)@60 F#4+F#5*1 A4+A5*1 G3+G5*2 A3+E5*2 | F#5*1 E5*1 D3+D4+D5*3",
        "Every tremolo at its own speed; mandolas and mandocellos under them.",
    ),
    (
        "43-ukulele-group",
        "Ukulele Group",
        112.0,
        "G4+C4+E4+A4*1/.9@75 G4+C4+E4+A4*.5/.45 G4+C4+E4+A4*.5/.45 A4+C4+F4*1/.9 A4+C4+F4*1/.9 | G4+C4+E4+C5*3",
        "People who like it, not all of them on the beat.",
    ),
];

#[test]
#[ignore = "writes sound files"]
fn write_them() {
    let dir = std::env::var("APPLAUSE_LISTEN").expect("APPLAUSE_LISTEN says where");
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut index = String::from(
        "THE STRINGS: a phrase each, at the loudness they come out at. Nobody has listened to\n\
         these: they were judged by measurements and spectrograms.\n\n",
    );
    for (file, name, bpm, part, what) in PHRASES {
        write(dir, file, play(name, *bpm, part));
        writeln!(index, "{file}.wav   ({name})\n    {what}").unwrap();
    }
    std::fs::write(dir.join("index.txt"), index).unwrap();
}

#[test]
fn every_phrase_can_be_played() {
    for (file, name, _, part, _) in PHRASES {
        assert!(Instrument::named(name).is_some(), "{file}: {name}");
        let (events, end) = read(part);
        assert!(!events.is_empty() && end < 60.0, "{file}");
        for (_, _, e) in events {
            if let NoteEvent::On { pitch, .. } = e {
                assert!((20..110).contains(&pitch), "{file}: {pitch}");
            }
        }
    }
}
