//! **Play the string instrument into a file**, or say what every instrument
//! plays as one number each.
//!
//! ```text
//! strings_play render "Grand Piano" piece.txt out.wav rate=44100 tail=4 33=9
//! strings_play note "Grand Piano" 60 0.7 6 out.wav
//! strings_play hashes
//! strings_play list
//! strings_play cost "Grand Piano" 29,36,41,48 pedal=1 33=0
//! ```
//!
//! `cost` says what part of a core the instrument takes for a second and a
//! half after those keys go down, as `dsp/tests/strings_realtime.rs` measures
//! it, and with `N=V` what it would with something turned another way: how to
//! find out what a part of it costs.
//!
//! A line of `piece.txt` is when in seconds, which key, how hard (0 to 1), how
//! long, and what is written on the note if anything is; or a controller, the
//! pitch wheel or pressure:
//!
//! ```text
//! 0.0  cc 64 127
//! 0.5  60 0.8 1.2
//! 1.0  64 0.6 1.0 snap
//! 2.0  bend 4096
//! 2.5  pressure 90
//! ```
//!
//! `NUMBER=VALUE` after the file moves a parameter away from where the
//! instrument has it, `rate=` and `tail=` say how many samples a second and
//! how many seconds are left to ring after the last note, and `mono=1` writes
//! one channel, and `tempo=` that the song goes, at so many quarter notes a
//! minute from the first sample: what a hand that strums in the song's time
//! needs. The file is 24 bits, as loud as it came out.
//!
//! `hashes` plays every instrument through a fixed piece that has chords,
//! notes into each other, pedal, wheel and ways of playing in it, and prints a
//! number for each that is the same exactly when every sample is. It is how a
//! change is shown to have left the old sounds alone: run it before and after
//! and compare.

use std::path::Path;

use applause_dsp::strings::instruments::{Instrument, INSTRUMENTS};
use applause_dsp::strings::params::{param as p, Hands, Values};
use applause_dsp::strings::StringPlayer;
use applause_plugin::{mark_events, NoteEvent, Plugin, SongPosition};

/// When, in which order among those at one moment, and what.
type Events = Vec<(f64, u8, NoteEvent)>;

fn note(events: &mut Events, at: f64, key: u8, velocity: f32, long: f64, mark: &str) {
    for m in mark_events(key, mark) {
        events.push((at, 1, m));
    }
    let on = NoteEvent::On {
        frame: 0,
        pitch: key,
        velocity,
    };
    events.push((at, 2, on));
    let off = NoteEvent::Off {
        frame: 0,
        pitch: key,
    };
    events.push((at + long, 0, off));
}

fn read(file: &str) -> Events {
    let text = std::fs::read_to_string(file).expect("a piece to play");
    let mut events = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut w = line.split_whitespace();
        let mut next = || w.next().unwrap_or_else(|| panic!("too short: {line}"));
        let at: f64 = next().parse().expect("when");
        match next() {
            "cc" => {
                let e = NoteEvent::Cc {
                    frame: 0,
                    controller: next().parse().expect("which controller"),
                    value: next().parse().expect("0 to 127"),
                };
                events.push((at, 1, e));
            }
            "bend" => {
                let e = NoteEvent::PitchBend {
                    frame: 0,
                    value: next().parse().expect("-8192 to 8191"),
                };
                events.push((at, 1, e));
            }
            "pressure" => {
                let e = NoteEvent::ChannelPressure {
                    frame: 0,
                    value: next().parse().expect("0 to 127"),
                };
                events.push((at, 1, e));
            }
            key => {
                let key = key.parse().expect("which key");
                let velocity = next().parse().expect("how hard");
                let long = next().parse().expect("how long");
                let mark = w.collect::<Vec<_>>().join(" ");
                note(&mut events, at, key, velocity, long, &mark);
            }
        }
    }
    events
}

fn on_frame(mut e: NoteEvent, to: u32) -> NoteEvent {
    match &mut e {
        NoteEvent::On { frame, .. }
        | NoteEvent::Off { frame, .. }
        | NoteEvent::Cc { frame, .. }
        | NoteEvent::PitchBend { frame, .. }
        | NoteEvent::ChannelPressure { frame, .. }
        | NoteEvent::ProgramChange { frame, .. }
        | NoteEvent::Expression { frame, .. }
        | NoteEvent::Mark { frame, .. }
        | NoteEvent::Length { frame, .. } => *frame = to,
    }
    e
}

/// Both sides of `events` on the instrument that `params` make, for `seconds`.
fn play(
    params: &[(u32, f32)],
    mut events: Events,
    seconds: f64,
    rate: f64,
    block: usize,
    tempo: Option<f64>,
) -> [Vec<f32>; 2] {
    let mut s = StringPlayer::new();
    s.load(params);
    s.prepare(rate as f32, block);
    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let n = (seconds * rate) as usize;
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    let [l, r] = &mut out;
    let mut events = events.into_iter().peekable();
    for (b, (l, r)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
        let mut due = Vec::new();
        let end = (b * block + l.len()) as f64 / rate;
        while let Some((at, _, e)) = events.next_if(|e| e.0 < end) {
            let frame = ((at * rate) as usize).saturating_sub(b * block);
            due.push(on_frame(e, frame.min(l.len() - 1) as u32));
        }
        if let Some(tempo) = tempo {
            let sample = (b * block) as i64;
            let beat = sample as f64 * tempo / (60.0 * rate);
            s.set_song(&[SongPosition {
                frame: 0,
                playing: true,
                recording: false,
                sample,
                beat,
                tempo,
                meter: (4, 4),
                bar: (beat / 4.0).floor() as i32,
                bar_start: 4.0 * (beat / 4.0).floor(),
                looping: None,
            }]);
        }
        s.process(l, r, &due);
    }
    out
}

fn write(path: &Path, sound: &[Vec<f32>; 2], rate: u32, mono: bool) {
    let peak = sound.iter().flatten().fold(0.0f32, |m, y| m.max(y.abs()));
    let gain = if peak > 0.98 { 0.98 / peak } else { 1.0 };
    let channels: u16 = if mono { 1 } else { 2 };
    let mut data = Vec::with_capacity(sound[0].len() * 3 * usize::from(channels));
    let mut put = |y: f32| {
        let v = (f64::from(y * gain) * 8_388_607.0).round() as i32;
        data.extend_from_slice(&v.to_le_bytes()[..3]);
    };
    for (l, r) in sound[0].iter().zip(&sound[1]) {
        match mono {
            true => put(0.5 * (l + r)),
            false => {
                put(*l);
                put(*r);
            }
        }
    }
    let mut wav = Vec::with_capacity(data.len() + 44);
    wav.extend(b"RIFF");
    wav.extend((data.len() as u32 + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(channels.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 3 * u32::from(channels)).to_le_bytes());
    wav.extend((3 * channels).to_le_bytes());
    wav.extend(24u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(path, wav).expect("somewhere to write");
    if gain < 1.0 {
        eprintln!(
            "{}: turned down by {:.1} dB",
            path.display(),
            -20.0 * gain.log10()
        );
    }
}

/// What every instrument is asked to play for its number: a chord, a line
/// whose notes run into each other, the same key again and again, the pedal,
/// the wheel, the bend and a few ways of playing, soft and loud.
fn piece(v: &Values) -> Events {
    let (lo, hi) = match v.hands() {
        Hands::Neck => {
            let top = v.strings().played().iter().fold(0.0f32, |a, b| a.max(*b));
            (v.lowest(), top as u8 + 12)
        }
        _ => (v.get(p::LOWEST) as u8, v.get(p::HIGHEST) as u8),
    };
    let wide = f32::from(hi.saturating_sub(lo));
    let at = |x: f32| lo + (wide * x) as u8;
    let mut e = Vec::new();
    let base = at(0.2);
    for (n, k) in [0, 7, 12, 16].into_iter().enumerate() {
        note(&mut e, 0.0, base + k, 0.5 + 0.1 * n as f32, 0.9, "");
    }
    // A line, each note begun before the last is let go.
    for (n, k) in [0, 2, 4, 5, 7, 5, 4].into_iter().enumerate() {
        note(&mut e, 1.0 + 0.16 * n as f64, at(0.45) + k, 0.7, 0.2, "");
    }
    // One key four times, and then harder.
    for n in 0..4 {
        note(
            &mut e,
            2.3 + 0.11 * f64::from(n),
            at(0.6),
            0.4 + 0.2 * n as f32,
            0.08,
            "",
        );
    }
    let cc = |at: f64, controller: u8, value: u8| {
        let e = NoteEvent::Cc {
            frame: 0,
            controller,
            value,
        };
        (at, 1, e)
    };
    e.push(cc(2.9, 64, 127));
    note(&mut e, 3.0, at(0.1), 1.0, 0.1, "");
    note(&mut e, 3.1, at(0.5), 0.3, 0.1, "");
    note(&mut e, 3.2, at(0.9), 0.8, 0.1, "");
    e.push(cc(3.9, 64, 0));
    e.push(cc(4.0, 1, 100));
    note(&mut e, 4.0, at(0.4), 0.8, 0.5, "");
    let bend = NoteEvent::PitchBend {
        frame: 0,
        value: 4000,
    };
    e.push((4.2, 1, bend));
    let level = NoteEvent::PitchBend { frame: 0, value: 0 };
    e.push((4.6, 1, level));
    e.push(cc(4.6, 1, 0));
    for (n, mark) in [
        "mute",
        "harmonic",
        "snap",
        "slide",
        "tremolo",
        "bridge soft",
        "ring",
    ]
    .into_iter()
    .enumerate()
    {
        note(
            &mut e,
            4.7 + 0.2 * n as f64,
            at(0.3) + 2 * n as u8,
            0.75,
            0.15,
            mark,
        );
    }
    e
}

/// The part of a core it takes for a second and a half after `keys` go down:
/// the best of forty times, for whatever else the machine is doing comes and
/// goes, and the least disturbed is the nearest to what it costs.
fn cost(params: &[(u32, f32)], keys: &[u8], held: bool, rate: f64) -> f64 {
    const BLOCK: usize = 256;
    let blocks = (1.5 * rate / BLOCK as f64) as usize;
    let down = NoteEvent::Cc {
        frame: 0,
        controller: 64,
        value: 127,
    };
    let on = |k: &u8| NoteEvent::On {
        frame: 0,
        pitch: *k,
        velocity: 0.8,
    };
    let keys: Vec<_> = held.then_some(down).into_iter().chain(keys.iter().map(on)).collect();
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut best = f64::MAX;
    for _ in 0..40 {
        let mut s = StringPlayer::new();
        s.load(params);
        s.prepare(rate as f32, BLOCK);
        s.process(&mut l, &mut r, &keys);
        let t = std::time::Instant::now();
        for _ in 0..blocks {
            s.process(&mut l, &mut r, &[]);
            std::hint::black_box((&l, &r));
        }
        best = best.min(t.elapsed().as_secs_f64() / 1.5);
    }
    best
}

fn fnv(sound: &[Vec<f32>; 2]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for y in sound.iter().flatten() {
        for b in y.to_bits().to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

fn values(params: &[(u32, f32)]) -> Values {
    let mut v = Values::default();
    for &(id, x) in params {
        v.set(id, x);
    }
    v
}

fn hashes(only: Option<&str>) {
    for i in INSTRUMENTS {
        if only.is_some_and(|o| !i.name.contains(o)) {
            continue;
        }
        let params = i.params();
        let events = piece(&values(&params));
        let a = fnv(&play(&params, events.clone(), 7.0, 48_000.0, 256, None));
        let b = fnv(&play(&params, events, 7.0, 44_100.0, 61, None));
        println!("{a:016x} {b:016x} {}", i.name);
    }
}

fn rest_skip() {}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (mut rate, mut tail, mut mono) = (48_000.0, 3.0, false);
    let mut tempo = None;
    let mut sets = Vec::new();
    let mut rest = Vec::new();
    for a in args.iter().skip(1) {
        match a.split_once('=') {
            Some(("rate", v)) => rate = v.parse().expect("samples a second"),
            Some(("tail", v)) => tail = v.parse().expect("seconds"),
            Some(("mono", v)) => mono = v != "0",
            Some(("tempo", v)) => tempo = Some(v.parse().expect("quarter notes a minute")),
            Some(("pedal", _)) => rest_skip(),
            Some((id, v)) if id.parse::<u32>().is_ok() => {
                sets.push((id.parse().unwrap(), v.parse().expect("a value")));
            }
            _ => rest.push(*a),
        }
    }
    let instrument = |name: &str| {
        let i = Instrument::named(name).unwrap_or_else(|| panic!("no {name}"));
        let mut params = i.params();
        params.extend_from_slice(&sets);
        params
    };
    match (args.first().copied(), rest.as_slice()) {
        (Some("render"), [name, file, out]) => {
            let events = read(file);
            let end = events.iter().map(|e| e.0).fold(0.0, f64::max) + tail;
            let sound = play(&instrument(name), events, end, rate, 256, tempo);
            write(Path::new(out), &sound, rate as u32, mono);
        }
        (Some("note"), [name, key, velocity, long, out]) => {
            let mut events = Vec::new();
            let long: f64 = long.parse().expect("how long");
            let key = key.parse().expect("which key");
            note(
                &mut events,
                0.0,
                key,
                velocity.parse().expect("how hard"),
                long,
                "",
            );
            let sound = play(&instrument(name), events, long + tail, rate, 256, tempo);
            write(Path::new(out), &sound, rate as u32, mono);
        }
        (Some("cost"), [name, keys]) => {
            let keys: Vec<u8> = keys.split(',').map(|k| k.parse().expect("a key")).collect();
            let held = args.iter().any(|a| *a == "pedal=1");
            let part = cost(&instrument(name), &keys, held, rate);
            println!("{:.3} % of a core", 100.0 * part);
        }
        (Some("hashes"), only) => hashes(only.first().copied()),
        (Some("list"), _) => {
            for i in INSTRUMENTS {
                println!("{}\t{}", i.family, i.name);
            }
        }
        _ => {
            eprintln!(
                "strings_play render INSTRUMENT PIECE OUT.wav [rate=] [tail=] [mono=1] [tempo=] [N=V…]\n\
                 strings_play note INSTRUMENT KEY VELOCITY SECONDS OUT.wav […]\n\
                 strings_play hashes [PART OF A NAME]\n\
                 strings_play cost INSTRUMENT KEY,KEY,… [pedal=1] [N=V…]\n\
                 strings_play list"
            );
            std::process::exit(2);
        }
    }
}
