//! **What an example that plays an instrument into a file is made of**: reading
//! a piece, playing it, writing it down, and saying what it costs. The strings
//! and the winds are each a [`Shelf`] and a piece of their own.

use std::path::Path;

use applause_plugin::{mark_events, NoteEvent, Plugin, SongPosition};

type Params = Vec<(u32, f32)>;
/// An instrument that is set so.
type Make = fn(&[(u32, f32)]) -> Box<dyn Plugin>;

/// Instruments there are, and how one is played.
pub struct Shelf {
    /// What the example is called.
    pub called: &'static str,
    /// Of each its family, its name and what it sets.
    pub all: Vec<(&'static str, &'static str, Params)>,
    /// One that has been set so.
    pub make: Make,
    /// What one that is set so is asked to play for its number.
    pub piece: fn(&[(u32, f32)]) -> Events,
}

impl Shelf {
    fn named(&self, name: &str) -> &Params {
        let mut all = self.all.iter();
        let found = all.find(|i| i.1 == name);
        &found.unwrap_or_else(|| panic!("no {name}")).2
    }
}

/// When, in which order among those at one moment, and what.
pub type Events = Vec<(f64, u8, NoteEvent)>;

pub fn note(events: &mut Events, at: f64, key: u8, velocity: f32, long: f64, mark: &str) {
    for m in mark_events(key, mark) {
        events.push((at, 1, m));
    }
    let on = NoteEvent::On {
        frame: 0,
        pitch: key,
        velocity,
        channel: 0,
    };
    events.push((at, 2, on));
    let off = NoteEvent::Off {
        frame: 0,
        pitch: key,
        channel: 0,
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
                    channel: 0,
                };
                events.push((at, 1, e));
            }
            "bend" => {
                let e = NoteEvent::PitchBend {
                    frame: 0,
                    value: next().parse().expect("-8192 to 8191"),
                    channel: 0,
                };
                events.push((at, 1, e));
            }
            "pressure" => {
                let e = NoteEvent::ChannelPressure {
                    frame: 0,
                    value: next().parse().expect("0 to 127"),
                    channel: 0,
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
        | NoteEvent::Slur { frame, .. }
        | NoteEvent::Length { frame, .. }
        | NoteEvent::Lift { frame, .. } => *frame = to,
    }
    e
}

/// Both sides of `events` on `s`, for `seconds`.
fn play(
    mut s: Box<dyn Plugin>,
    mut events: Events,
    seconds: f64,
    rate: f64,
    block: usize,
    tempo: Option<f64>,
) -> [Vec<f32>; 2] {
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

/// The part of a core it takes for a second and a half after `keys` go down:
/// the best of forty times, for whatever else the machine is doing comes and
/// goes, and the least disturbed is the nearest to what it costs.
fn cost(make: impl Fn() -> Box<dyn Plugin>, keys: &[u8], held: bool, rate: f64) -> f64 {
    const BLOCK: usize = 256;
    let blocks = (1.5 * rate / BLOCK as f64) as usize;
    let down = NoteEvent::Cc {
        frame: 0,
        controller: 64,
        value: 127,
        channel: 0,
    };
    let on = |k: &u8| NoteEvent::On {
        frame: 0,
        pitch: *k,
        velocity: 0.8,
        channel: 0,
    };
    let keys: Vec<_> = held
        .then_some(down)
        .into_iter()
        .chain(keys.iter().map(on))
        .collect();
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut best = f64::MAX;
    for _ in 0..40 {
        let mut s = make();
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

fn hashes(shelf: &Shelf, only: Option<&str>) {
    for (_, name, params) in &shelf.all {
        if only.is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let made = || (shelf.make)(params);
        let events = (shelf.piece)(params);
        let a = fnv(&play(made(), events.clone(), 7.0, 48_000.0, 256, None));
        let b = fnv(&play(made(), events, 7.0, 44_100.0, 61, None));
        println!("{a:016x} {b:016x} {name}");
    }
}

/// Do what the command line asks for.
pub fn main(shelf: &Shelf) {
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
            Some(("pedal", _)) => {}
            Some((id, v)) if id.parse::<u32>().is_ok() => {
                sets.push((id.parse().unwrap(), v.parse().expect("a value")));
            }
            _ => rest.push(*a),
        }
    }
    let instrument = |name: &str| {
        let params = [shelf.named(name), &sets[..]].concat();
        (shelf.make)(&params)
    };
    match (args.first().copied(), rest.as_slice()) {
        (Some("render"), [name, file, out]) => {
            let events = read(file);
            let end = events.iter().map(|e| e.0).fold(0.0, f64::max) + tail;
            let sound = play(instrument(name), events, end, rate, 256, tempo);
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
            let sound = play(instrument(name), events, long + tail, rate, 256, tempo);
            write(Path::new(out), &sound, rate as u32, mono);
        }
        (Some("cost"), [name, keys]) => {
            let keys: Vec<u8> = keys.split(',').map(|k| k.parse().expect("a key")).collect();
            let held = args.contains(&"pedal=1");
            let part = cost(|| instrument(name), &keys, held, rate);
            println!("{:.3} % of a core", 100.0 * part);
        }
        (Some("hashes"), only) => hashes(shelf, only.first().copied()),
        (Some("list"), _) => {
            for (family, name, _) in &shelf.all {
                println!("{family}\t{name}");
            }
        }
        _ => {
            for how in [
                "render INSTRUMENT PIECE OUT.wav [rate=] [tail=] [mono=1] [tempo=] [N=V…]",
                "note INSTRUMENT KEY VELOCITY SECONDS OUT.wav […]",
                "hashes [PART OF A NAME]",
                "cost INSTRUMENT KEY,KEY,… [pedal=1] [N=V…]",
                "list",
            ] {
                eprintln!("{} {how}", shelf.called);
            }
            std::process::exit(2);
        }
    }
}
