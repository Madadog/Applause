//! The ways of playing chords.

use super::voicing::KINDS;
use crate::dice::{pick, roll};
use crate::param::ParamSpec;
use crate::player::{switch, Ctx, Engine, Ev, What, STEP};
use applause_time::PPQN;
use What::*;

const LOUD: f32 = 0.9;
const PLAIN: f32 = 0.74;
const SOFT: f32 = 0.56;

const fn dial(id: &'static str, name: &'static str, default: f32, help: &'static str) -> ParamSpec {
    ParamSpec::dial(id, name, (0.0, 1.0), default, help)
}

/// How the chord is laid out; each engine starts with the one that suits it.
const fn voicing(default: usize) -> ParamSpec {
    ParamSpec::choice(
        "voicing",
        "Voicing",
        KINDS,
        default,
        "How the chord is laid out.",
    )
}

const CLOSE: usize = 0;
const SHELL: usize = 2;
const GUITAR: usize = 3;
const POWER: usize = 4;
const UPPER: usize = 5;

const fn spread(default: f32) -> ParamSpec {
    ParamSpec::dial(
        "strum",
        "Strum",
        (0.0, 90.0),
        default,
        "Ticks between one string and the next: 0 strikes them together, 25 is a brisk strum.",
    )
}

const LEFT: ParamSpec = switch(
    "left",
    "Left hand",
    false,
    "Adds the bass note under the first chord of each bar.",
);

const fn engine(
    id: &'static str,
    name: &'static str,
    help: &'static str,
    own: &'static [ParamSpec],
    run: fn(&Ctx) -> Vec<Ev>,
) -> Engine {
    Engine {
        id,
        name,
        help,
        own,
        run,
    }
}

/// Every comping engine.
pub const ENGINES: &[Engine] = &[
    engine(
        "chords",
        "Block chords",
        "A written rhythm of whole chords.",
        &[voicing(CLOSE), spread(0.0), LEFT],
        chords,
    ),
    engine(
        "strum",
        "Strumming",
        "A written pattern of down and up strokes, with the strings a little apart.",
        &[
            voicing(GUITAR),
            spread(24.0),
            dial(
                "chucks",
                "Chucks",
                0.0,
                "Damped strokes in the gaps: the hand keeps going.",
            ),
        ],
        strum,
    ),
    engine(
        "pick",
        "Fingerpicking",
        "The thumb on the low strings, the fingers on the high ones.",
        &[
            voicing(GUITAR),
            switch(
                "pinch",
                "Pinch",
                true,
                "Thumb and finger together on the one.",
            ),
        ],
        pick_strings,
    ),
    engine(
        "chug",
        "Chugging",
        "Power chords, damped with the heel of the hand and let go on the accents.",
        &[
            voicing(POWER),
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &[
                    "Eighths",
                    "Gallop",
                    "Three-three-two",
                    "Sixteenths",
                    "Open chords",
                ],
                0,
                "Where the strokes fall.",
            ),
            dial(
                "open",
                "Open strokes",
                0.3,
                "How many strokes are let ring.",
            ),
        ],
        chug,
    ),
    engine(
        "skank",
        "Skank",
        "Short chords off the beat.",
        &[
            voicing(UPPER),
            spread(8.0),
            ParamSpec::choice(
                "style",
                "Style",
                &[
                    "Two and four",
                    "Every off-beat",
                    "Double chop",
                    "Organ bubble",
                ],
                0,
                "Where the chops fall.",
            ),
        ],
        skank,
    ),
    engine(
        "scratch",
        "Scratch",
        "Sixteenths that never stop, most of them damped.",
        &[
            voicing(UPPER),
            spread(10.0),
            dial("hits", "Hits", 0.4, "How many strokes are let sound."),
            dial("chucks", "Chucks", 0.7, "How many of the others are heard."),
        ],
        scratch,
    ),
    engine(
        "broken",
        "Broken chords",
        "One note at a time, a hand's worth to the bar.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "shape",
                "Shape",
                &["Up", "Up and down", "Alberti", "Wide", "Outside in"],
                1,
                "The order of the notes.",
            ),
            ParamSpec::choice(
                "rate",
                "Rate",
                &["Eighths", "Sixteenths", "Triplets"],
                0,
                "How fast.",
            ),
            switch(
                "pedal",
                "Pedal down",
                true,
                "Lets the notes ring to the end of the chord.",
            ),
            LEFT,
        ],
        broken,
    ),
    engine(
        "arp",
        "Arpeggiator",
        "What the button on the synth does.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "shape",
                "Order",
                &["Up", "Down", "Up and down", "Random", "Inside out", "Pairs"],
                0,
                "The order of the notes.",
            ),
            ParamSpec::choice(
                "rate",
                "Rate",
                &["Eighths", "Sixteenths", "Triplets", "Dotted eighths"],
                1,
                "How fast.",
            ),
            ParamSpec::count(
                "span",
                "Octaves",
                (1, 3),
                2,
                "How far up it goes before it turns.",
            ),
            switch("restart", "Restart", false, "Starts over with every bar."),
        ],
        arp,
    ),
    engine(
        "pad",
        "Pad",
        "Holds the chord.",
        &[
            voicing(1),
            spread(0.0),
            ParamSpec::choice(
                "restrike",
                "Again",
                &["With the chord", "Every bar", "Every half bar"],
                0,
                "How often it is struck.",
            ),
            LEFT,
        ],
        pad,
    ),
    engine(
        "gate",
        "Gate",
        "A held chord chopped to a rhythm.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &["Sixteenths", "Trance", "Threes", "Off-beats", "Stutter"],
                1,
                "Where it is let through.",
            ),
        ],
        gate,
    ),
    engine(
        "montuno",
        "Montuno",
        "The salsa piano: octaves and inner notes by turns, two bars long, against the clave.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "clave",
                "Clave",
                &["2-3", "3-2"],
                0,
                "Which side comes first.",
            ),
            switch("doubled", "Both hands", true, "The line in octaves."),
        ],
        montuno,
    ),
    engine(
        "stride",
        "Stride piano",
        "Both hands: low, chord, low, chord, and a tune of sorts on top.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "stride",
                "Low notes",
                &["Single", "Octaves", "None"],
                1,
                "What the left hand reaches down for; none leaves it to the bass player.",
            ),
            dial("right", "Right hand", 0.5, "How much goes on above."),
        ],
        stride,
    ),
    engine(
        "afterbeat",
        "After-beats",
        "The pah-pah to somebody else's oom.",
        &[
            voicing(CLOSE),
            switch("double", "Doubled", false, "Says each one twice, quicker."),
            LEFT,
        ],
        afterbeat,
    ),
    engine(
        "jazz",
        "Jazz comping",
        "Short phrases that leave room, different from bar to bar.",
        &[
            voicing(SHELL),
            dial("busy", "Busyness", 0.4, "How much is said."),
            dial(
                "early",
                "Early changes",
                0.4,
                "How often the next chord is played before its bar.",
            ),
        ],
        jazz,
    ),
    engine(
        "four",
        "Four to the bar",
        "A chop on every beat, felt more than heard.",
        &[
            voicing(SHELL),
            spread(9.0),
            dial(
                "backbeat",
                "Backbeat",
                0.4,
                "How much louder two and four are.",
            ),
        ],
        four,
    ),
    engine(
        "repeat",
        "Repeated chords",
        "The same chord at one speed: quarters on a piano, triplets in a slow dance, strings.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "rate",
                "Rate",
                &["Quarters", "Eighths", "Triplets", "Sixteenths"],
                0,
                "How fast.",
            ),
            dial("swell", "Swell", 0.2, "Grows through the bar."),
            LEFT,
        ],
        repeat,
    ),
    engine(
        "stabs",
        "Stabs",
        "A sampled chord, thrown in.",
        &[
            voicing(CLOSE),
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &["House piano", "Off-beats", "Rave", "Dub echo", "One"],
                0,
                "Where it lands.",
            ),
            dial(
                "fewer",
                "Space",
                0.0,
                "Leaves some of them out, others in other bars.",
            ),
        ],
        stabs,
    ),
];

/// What the characters of a comping cell mean.
fn letter(c: char) -> Option<(What, i32, f32)> {
    Some(match c {
        'C' => (Chord, 0, LOUD),
        'c' => (Chord, 0, PLAIN),
        'o' => (Chord, 0, SOFT),
        'n' => (Next, 0, PLAIN + 0.06),
        'T' => (Top(2), 0, LOUD),
        't' => (Top(2), 0, PLAIN),
        'i' => (Top(1), 0, PLAIN),
        'D' => (Down, 0, LOUD),
        'd' => (Down, 0, PLAIN),
        'U' => (Up, 0, LOUD),
        'u' => (Up, 0, SOFT + 0.06),
        'x' => (Chuck, 0, 0.36),
        'B' => (Bass, 0, PLAIN + 0.06),
        'b' => (BassFifth, 0, PLAIN),
        '1'..='6' => (FromBottom(c as u8 - b'1'), 0, PLAIN - 0.04),
        _ => return None,
    })
}

/// Puts the bass note under the first chord of every bar and of every change.
fn left_hand(out: &mut Vec<Ev>, ctx: &Ctx) {
    if ctx.knobs.or("left", 0.0) < 0.5 {
        return;
    }
    let mut at: Vec<i64> = ctx.each_bar().map(|(_, at, _)| at).collect();
    at.extend(ctx.harmony.segments().iter().map(|s| s.at));
    at.sort_unstable();
    at.dedup();
    for (i, &a) in at.iter().enumerate() {
        let end = at.get(i + 1).copied().unwrap_or(ctx.len);
        out.push(Ev::new(a, end - a, PLAIN, Bass));
    }
    out.sort_by_key(|e| e.at);
}

fn chords(ctx: &Ctx) -> Vec<Ev> {
    let mut out = ctx.read(letter);
    left_hand(&mut out, ctx);
    out
}

fn strum(ctx: &Ctx) -> Vec<Ev> {
    let mut out = ctx.read(letter);
    let chance = ctx.knobs.get("chucks");
    if chance > 0.0 {
        let taken: Vec<i64> = out.iter().map(|e| e.at).collect();
        for at in (0..ctx.len).step_by(STEP as usize) {
            let free = !taken.iter().any(|t| (t - at).abs() < STEP);
            if free && roll(ctx.seed, "chuck", at % ctx.bar, 0) < chance {
                out.push(Ev::new(at, STEP / 2, 0.34, Chuck));
            }
        }
        out.sort_by_key(|e| e.at);
        // A stroke is damped by the next one, chuck or not.
        for i in 0..out.len() {
            if let Some(next) = out.get(i + 1).map(|e| e.at) {
                out[i].len = out[i].len.min((next - out[i].at).max(1));
            }
        }
    }
    out
}

fn pick_strings(ctx: &Ctx) -> Vec<Ev> {
    let mut out = ctx.read(|c| {
        Some(match c {
            // Strings are counted from the thin one, as players count them.
            '1'..='6' => (FromTop(c as u8 - b'1'), 0, PLAIN - 0.06),
            _ => return letter(c),
        })
    });
    if ctx.knobs.on("pinch") {
        for (_, at, _) in ctx.each_bar() {
            let top = out
                .iter()
                .any(|e| e.at == at && matches!(e.what, FromTop(_)));
            if !top && out.iter().any(|e| e.at == at) {
                out.push(Ev::new(at, PPQN, PLAIN, FromTop(0)));
            }
        }
        out.sort_by_key(|e| e.at);
    }
    // Strings ring until they are picked again, or the chord is let go.
    for i in 0..out.len() {
        let again = out[i + 1..].iter().find(|n| n.what == out[i].what);
        let change = ctx.change_in(out[i].at + 1, out[i].at + ctx.bar);
        let end = again
            .map_or(ctx.len, |n| n.at)
            .min(change.unwrap_or(ctx.len))
            .min(out[i].at + ctx.bar);
        out[i].len = (end - out[i].at).max(1);
    }
    out
}

fn chug(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    // In sixteenths of a half bar: where, and whether it wants to ring.
    let cell: &[(i64, bool)] = match k.count("pattern") {
        1 => &[
            (0, true),
            (2, false),
            (3, false),
            (4, true),
            (6, false),
            (7, false),
        ],
        2 => &[(0, true), (3, true), (6, true)],
        3 => &[
            (0, true),
            (1, false),
            (2, false),
            (3, false),
            (4, true),
            (5, false),
            (6, false),
            (7, false),
        ],
        4 => &[(0, true)],
        _ => &[(0, true), (2, false), (4, false), (6, false)],
    };
    let open = k.get("open");
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        for x in (0..ctx.bar).step_by(8 * STEP as usize) {
            for (i, &(n, rings)) in cell.iter().enumerate() {
                let p = x + n * STEP;
                if p >= ctx.bar {
                    continue;
                }
                let next = cell.get(i + 1).map_or(8, |c| c.0);
                let room = ((next - n) * STEP).min(ctx.bar - p);
                let place = (b % 2) * ctx.bar + p;
                let fresh = ctx.change_in(at + p, at + p + 1).is_some();
                let rings = fresh || rings && roll(ctx.seed, "ring", place, 0) < 0.35 + open;
                let (what, len, level) = if rings {
                    (Chord, room, LOUD)
                } else {
                    // Damped, only the two low strings speak.
                    (FromBottom(0), room.min(STEP) * 2 / 3, SOFT + 0.08)
                };
                out.push(Ev::new(at + p, len, level, what));
                if !rings {
                    out.push(Ev::new(at + p, len, level * 0.9, FromBottom(1)));
                }
            }
        }
    }
    out
}

fn skank(ctx: &Ctx) -> Vec<Ev> {
    let style = ctx.knobs.count("style");
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for (i, (p, len)) in ctx.pulses(at).into_iter().enumerate() {
            let off = ctx.off(len);
            match style {
                1 => out.push(Ev::new(p + off, STEP, LOUD, Chord)),
                2 if i % 2 == 1 => {
                    out.push(Ev::new(p, STEP, LOUD, Chord));
                    out.push(Ev::new(p + off, STEP / 2, SOFT, Chord));
                }
                3 => {
                    // Left hand in front of the beat and behind, right hand on
                    // the off-beat between: it never quite stops.
                    out.push(Ev::new(p + off / 2, STEP, SOFT, FromBottom(0)));
                    out.push(Ev::new(p + off, STEP, PLAIN, Top(3)));
                    out.push(Ev::new(
                        p + off + (len - off) / 2,
                        STEP,
                        SOFT,
                        FromBottom(0),
                    ));
                }
                0 if i % 2 == 1 => out.push(Ev::new(p, STEP, LOUD, Chord)),
                _ => {}
            }
        }
    }
    out
}

fn scratch(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        for (i, x) in (0..ctx.bar).step_by(STEP as usize).enumerate() {
            let place = (b % 2) * 64 + i as i64;
            let ask = |what: &str| roll(ctx.seed, what, place, 0);
            // The places a right hand likes: the one, and around the backbeat.
            let like = match i % 8 {
                0 => 0.9,
                3 | 6 => 0.7,
                2 | 5 => 0.45,
                7 => 0.4,
                _ => 0.2,
            };
            let hit = i == 0 || ask("hit") < like * (0.35 + k.get("hits"));
            let down = i % 2 == 0;
            if hit {
                let what = if down { Down } else { Up };
                out.push(Ev::new(
                    at + x,
                    STEP * 2 / 3,
                    if i == 0 { LOUD } else { PLAIN },
                    what,
                ));
            } else if ask("chuck") < k.get("chucks") {
                out.push(Ev::new(
                    at + x,
                    STEP / 4,
                    if down { 0.38 } else { 0.3 },
                    Chuck,
                ));
            }
        }
    }
    out
}

/// The order a hand goes through a chord in, as notes from the bottom.
fn order(shape: i64, voices: u8) -> Vec<u8> {
    let n = voices.max(3);
    match shape {
        0 => (0..n + 1).collect(),
        2 => vec![0, 2, 1, 2],
        3 => vec![0, 2, 3, 4, 5, 4, 3, 2],
        4 => vec![0, n, 1, n - 1, 2, n - 1, 1, n],
        _ => (0..n + 1).chain((1..n).rev()).collect(),
    }
}

fn broken(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let step = match k.count("rate") {
        1 => STEP,
        2 => PPQN / 3,
        _ if crate::grooves::is_compound(ctx.meter) => PPQN / 2,
        _ => STEP * 2,
    };
    let shape = order(k.count("shape"), 3);
    let mut out = Vec::new();
    for s in ctx.harmony.segments() {
        let mut i = 0;
        let mut at = s.at;
        while at < s.end {
            if at % ctx.bar == 0 {
                i = 0;
            }
            let end = s.end.min((at / ctx.bar + 1) * ctx.bar);
            let len = if k.on("pedal") { end - at } else { step };
            let level = if i == 0 { PLAIN + 0.06 } else { SOFT + 0.06 };
            out.push(Ev::new(at, len, level, FromBottom(shape[i % shape.len()])));
            i += 1;
            at += step;
        }
    }
    left_hand(&mut out, ctx);
    out
}

fn arp(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let step = match k.count("rate") {
        0 => 2 * STEP,
        2 => PPQN / 3,
        3 => 3 * STEP,
        _ => STEP,
    };
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut at = 0;
    while at < ctx.len {
        let chord = ctx.harmony.segments()[ctx.harmony.index_at(at)].chord;
        let voices = chord.quality.intervals().len().min(4);
        let n = voices * k.count("span") as usize;
        if k.on("restart") && at % ctx.bar == 0 {
            i = 0;
        }
        let note = match k.count("shape") {
            1 => n - 1 - i % n,
            2 => {
                let turn = (2 * n - 2).max(1);
                let j = i % turn;
                if j < n {
                    j
                } else {
                    turn - j
                }
            }
            3 => pick(ctx.seed, "arp", at % (2 * ctx.bar), 0, n),
            4 => {
                // From the middle outwards.
                let j = i % n;
                let mid = n / 2;
                if j.is_multiple_of(2) {
                    (mid + j / 2).min(n - 1)
                } else {
                    mid.saturating_sub(j / 2 + 1)
                }
            }
            5 => (i / 2) % n,
            _ => i % n,
        };
        let level = if at % PPQN == 0 {
            PLAIN + 0.1
        } else {
            SOFT + 0.06
        };
        let note = FromBottom(note as u8);
        out.push(Ev::new(at, step * 4 / 5, level, note));
        i += 1;
        at += step;
    }
    out
}

fn pad(ctx: &Ctx) -> Vec<Ev> {
    let mut at: Vec<i64> = ctx.harmony.segments().iter().map(|s| s.at).collect();
    for (_, b, _) in ctx.each_bar() {
        if ctx.knobs.count("restrike") >= 1 {
            at.push(b);
        }
        if ctx.knobs.count("restrike") == 2 {
            let p = ctx.pulses(b);
            at.push(p[p.len() / 2].0);
        }
    }
    at.sort_unstable();
    at.dedup();
    let mut out: Vec<Ev> = at
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let end = at.get(i + 1).copied().unwrap_or(ctx.len);
            Ev::new(a, end - a, SOFT + 0.06, Chord)
        })
        .collect();
    left_hand(&mut out, ctx);
    out
}

fn gate(ctx: &Ctx) -> Vec<Ev> {
    const TRANCE: [f32; 16] = [
        0.9, 0.0, 0.7, 0.6, 0.0, 0.85, 0.0, 0.7, 0.9, 0.0, 0.7, 0.6, 0.0, 0.8, 0.7, 0.0,
    ];
    const THREES: [f32; 16] = [
        0.9, 0.0, 0.0, 0.8, 0.0, 0.0, 0.9, 0.0, 0.0, 0.8, 0.0, 0.0, 0.9, 0.0, 0.8, 0.0,
    ];
    const OFF: [f32; 16] = [
        0.0, 0.0, 0.9, 0.6, 0.0, 0.0, 0.9, 0.6, 0.0, 0.0, 0.9, 0.6, 0.0, 0.0, 0.9, 0.6,
    ];
    const STUTTER: [f32; 16] = [
        0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.9, 0.0, 0.7, 0.0, 0.9, 0.7, 0.8, 0.9,
    ];
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for (i, x) in (0..ctx.bar).step_by(STEP as usize).enumerate() {
            let level = match ctx.knobs.count("pattern") {
                0 => [0.9, 0.55, 0.7, 0.55][i % 4],
                1 => TRANCE[i % 16],
                2 => THREES[i % 16],
                3 => OFF[i % 16],
                _ => STUTTER[i % 16],
            };
            if level > 0.0 {
                out.push(Ev::new(at + x, STEP * 2 / 3, level, Chord));
            }
        }
    }
    out
}

fn montuno(ctx: &Ctx) -> Vec<Ev> {
    // Eighths over two bars, for a clave that starts on its two side: which
    // note of the chord, and whether it is the octave or the filling.
    const LINE: [&[(i64, u8)]; 2] = [
        &[(0, 0), (2, 3), (3, 1), (5, 3), (6, 2), (7, 0)],
        &[(1, 3), (3, 1), (4, 2), (5, 3), (7, 0)],
    ];
    let k = ctx.knobs;
    let first = k.count("clave");
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        let side = LINE[((b + first) % 2) as usize];
        for (i, &(x, note)) in side.iter().enumerate() {
            let p = x * 2 * STEP;
            if p >= ctx.bar {
                continue;
            }
            let next = side.get(i + 1).map_or(ctx.bar, |n| n.0 * 2 * STEP);
            let len = (next - p).min(2 * STEP);
            let level = if x % 2 == 1 { LOUD } else { PLAIN };
            // The last eighth already belongs to the next chord.
            let heard = if x == 7 && at + ctx.bar < ctx.len {
                at + ctx.bar
            } else {
                at + p
            };
            let mut strike = |what: What, oct: i32| {
                let mut e = Ev::new(at + p, len, level, what).up(oct);
                e.heard = heard;
                out.push(e);
            };
            strike(FromBottom(note), 0);
            if k.on("doubled") {
                strike(FromBottom(note), -1);
            }
            if note == 3 {
                // The hand closes on the notes inside the octave.
                strike(FromBottom(1), 0);
                strike(FromBottom(2), 0);
            }
        }
    }
    out
}

fn stride(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        for (i, (p, len)) in ctx.pulses(at).into_iter().enumerate() {
            let fresh = ctx.change_in(p, p + 1).is_some();
            if i % 2 == 0 || fresh {
                let what = if i % 4 == 2 && !fresh {
                    BassFifth
                } else {
                    Bass
                };
                if k.count("stride") < 2 {
                    out.push(Ev::new(p, len * 4 / 5, LOUD, what));
                }
                if k.count("stride") == 1 {
                    // The octave above: the one below is mud.
                    out.push(Ev::new(p, len * 4 / 5, PLAIN, what).up(1));
                }
            } else {
                out.push(Ev::new(p, len / 2, PLAIN, Chord));
            }
            // Ragged single notes up top, in the gaps the left hand leaves.
            let off = ctx.off(len);
            for x in [0, off] {
                let place = (b % 2) * 64 + i as i64 * 2 + (x > 0) as i64;
                let chance = if x > 0 { 0.9 } else { 0.5 };
                if roll(ctx.seed, "right", place, 0) < k.get("right") * chance {
                    let n = pick(ctx.seed, "tune", place, 0, 4) as u8;
                    out.push(Ev::new(p + x, len - off, PLAIN, FromBottom(n)).up(1));
                }
            }
        }
    }
    out
}

fn afterbeat(ctx: &Ctx) -> Vec<Ev> {
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        let pulses = ctx.pulses(at);
        let waltz = pulses.len() % 2 == 1;
        for (i, &(p, len)) in pulses.iter().enumerate() {
            if waltz && i > 0 || !waltz && i % 2 == 1 {
                let level = if i == 1 { PLAIN } else { PLAIN - 0.08 };
                if ctx.knobs.on("double") {
                    let off = ctx.off(len);
                    out.push(Ev::new(p, off * 2 / 3, level, Chord));
                    out.push(Ev::new(p + off, off / 2, level - 0.1, Chord));
                } else {
                    out.push(Ev::new(p, len / 2, level, Chord));
                }
            }
        }
    }
    left_hand(&mut out, ctx);
    out
}

fn jazz(ctx: &Ctx) -> Vec<Ev> {
    /// Phrases a left hand plays, sparse ones first: where in eighths, and
    /// how long.
    const PHRASES: [&[(i64, i64)]; 9] = [
        &[(0, 3)],
        &[(3, 1)],
        &[(0, 3), (3, 1)],
        &[(1, 1), (4, 3)],
        &[(3, 2), (7, 1)],
        &[(0, 1), (5, 1)],
        &[(1, 1), (3, 1), (6, 2)],
        &[(0, 1), (3, 1), (6, 1)],
        &[(2, 1), (3, 1), (5, 1), (7, 1)],
    ];
    let k = ctx.knobs;
    let reach = 3 + (k.get("busy") * 6.0).round() as usize;
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        let phrase = PHRASES[pick(ctx.seed, "phrase", b, 0, reach.min(9))];
        let pulses = ctx.pulses(at);
        for &(x, len) in phrase {
            let Some(&(p, beat)) = pulses.get(x as usize / 2) else {
                continue;
            };
            let p = if x % 2 == 1 { p + ctx.off(beat) } else { p };
            let what = if x == 7 { Next } else { Chord };
            let level = if x % 2 == 1 { PLAIN + 0.06 } else { PLAIN };
            let len = if len == 1 { STEP } else { len * 2 * STEP };
            out.push(Ev::new(p, len, level, what));
        }
        // A change nobody marked is marked, early or on time.
        let next = at + ctx.bar;
        if ctx.change_in(next, next + 1).is_some() && next < ctx.len {
            let (p, beat) = pulses[pulses.len() - 1];
            let early = p + ctx.off(beat);
            if roll(ctx.seed, "early", b, 0) < k.get("early") && !out.iter().any(|e| e.at >= p) {
                out.push(Ev::new(early, 3 * STEP, PLAIN + 0.08, Next));
            }
        }
    }
    out
}

fn four(ctx: &Ctx) -> Vec<Ev> {
    let back = ctx.knobs.get("backbeat");
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for (i, (p, len)) in ctx.pulses(at).into_iter().enumerate() {
            let level = SOFT + if i % 2 == 1 { 0.35 * back } else { 0.0 };
            out.push(Ev::new(p, len / 2, level, Down));
        }
    }
    out
}

fn repeat(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for (p, len) in ctx.pulses(at) {
            let n = match k.count("rate") {
                0 => 1,
                2 => 3,
                3 if len % 3 == 0 && len > PPQN => 6,
                3 => 4,
                _ if len > PPQN => 3,
                _ => 2,
            };
            for i in 0..n {
                let through = (p - at + i * len / n) as f32 / ctx.bar as f32;
                let level = if i == 0 { PLAIN } else { SOFT };
                let level = level - 0.2 * k.get("swell") * (1.0 - 2.0 * through);
                out.push(Ev::new(p + i * len / n, len / n * 9 / 10, level, Chord));
            }
        }
    }
    left_hand(&mut out, ctx);
    out
}

fn stabs(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    // In sixteenths: where, how long, how loud.
    let cell: &[(i64, i64, f32)] = match k.count("pattern") {
        1 => &[(2, 1, LOUD), (6, 1, LOUD), (10, 1, LOUD), (14, 1, LOUD)],
        2 => &[
            (0, 1, LOUD),
            (3, 1, LOUD),
            (6, 1, LOUD),
            (10, 1, LOUD),
            (12, 2, PLAIN),
        ],
        3 => &[(4, 1, LOUD), (7, 1, SOFT), (10, 1, 0.42), (13, 1, 0.3)],
        4 => &[(0, 2, LOUD)],
        _ => &[
            (0, 2, LOUD),
            (3, 2, PLAIN),
            (6, 2, LOUD),
            (9, 1, PLAIN),
            (11, 2, PLAIN),
            (14, 2, LOUD),
        ],
    };
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        for &(x, len, level) in cell.iter().filter(|c| c.0 * STEP < ctx.bar) {
            let place = (b % 4) * 16 + x;
            if x > 0 && roll(ctx.seed, "space", place, 0) < k.get("fewer") * 0.7 {
                continue;
            }
            out.push(Ev::new(at + x * STEP, len * STEP, level, Chord));
        }
    }
    out
}
