//! The ways of making a bass line.
//!
//! Each returns events on the straight grid, in chord terms, and leaves swing,
//! octaves, density and the rest to [`player`](crate::player).

use super::{in_key, roots};
use crate::dice::{pick, roll};
use crate::grooves::{generate, PartKind};
use crate::harmony::fits;
use crate::param::ParamSpec;
use crate::player::{switch, Ctx, Engine, Ev, What, STEP};
use applause_time::PPQN;
use What::*;

const LOUD: f32 = 0.92;
const PLAIN: f32 = 0.78;
const SOFT: f32 = 0.6;

const fn dial(id: &'static str, name: &'static str, default: f32, help: &'static str) -> ParamSpec {
    ParamSpec::dial(id, name, (0.0, 1.0), default, help)
}

const APPROACH: ParamSpec = dial(
    "approach",
    "Approach notes",
    0.4,
    "How often the last note before a change leads into the new chord by step.",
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

/// Every bass engine.
pub const ENGINES: &[Engine] = &[
    engine(
        "riff",
        "Riff",
        "A written rhythm of roots, fifths and passing notes, following the chords.",
        &[APPROACH],
        riff,
    ),
    engine(
        "two_beat",
        "Two-beat",
        "Root and fifth, as country and folk have it, and ways out of the rut.",
        &[
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &[
                    "Root and fifth",
                    "Straight quarters",
                    "Root, fifth, octave, fifth",
                    "Root, third, fifth, sixth",
                    "Root only",
                ],
                0,
                "What falls on the beats.",
            ),
            dial(
                "loosen",
                "Loosen",
                0.0,
                "Everything a bored bass player does to it at once: walk-ups, pick-ups, octaves.",
            ),
            dial(
                "walkups",
                "Walk-ups",
                0.25,
                "Walks up or down to a new chord through the key.",
            ),
            dial(
                "pickup",
                "Pick-ups",
                0.0,
                "A short syncopated note before the beat.",
            ),
            switch(
                "drop",
                "Dropped fifth",
                true,
                "The fifth below the root, not above.",
            ),
        ],
        two_beat,
    ),
    engine(
        "walk",
        "Walking",
        "A note to every beat, led from chord to chord.",
        &[
            dial(
                "chromatic",
                "Chromatic",
                0.5,
                "Left keeps to the key; right squeezes in the notes between.",
            ),
            dial(
                "leaps",
                "Leaps",
                0.3,
                "Left moves by step; right jumps about the chord.",
            ),
            dial(
                "skips",
                "Skips",
                0.15,
                "Quick off-beat notes between the beats.",
            ),
            switch(
                "two_feel",
                "Two feel",
                false,
                "Half as many notes: a first chorus.",
            ),
        ],
        walk,
    ),
    engine(
        "stride",
        "Stride",
        "A pianist's left hand: low on one and three, the chord on two and four.",
        &[
            ParamSpec::choice(
                "stride",
                "Low notes",
                &["Single", "Octaves", "Tenths", "Octave, then tenth"],
                0,
                "What the low hand plays. Turn it up to double the stride.",
            ),
            switch(
                "chords",
                "Chords between",
                true,
                "The chord on the beats between.",
            ),
            dial(
                "walkups",
                "Walking links",
                0.3,
                "Walks to the next chord in place of the last pair.",
            ),
        ],
        stride,
    ),
    engine(
        "boogie",
        "Boogie-woogie",
        "Eight to the bar.",
        &[ParamSpec::choice(
            "figure",
            "Figure",
            &[
                "Rolling sixth",
                "Walking octaves",
                "Rocking fifths",
                "Up to the seventh",
                "Blue thirds",
            ],
            0,
            "Which of the old left hands.",
        )],
        boogie,
    ),
    engine(
        "pulse",
        "Pulse",
        "The root, over and over, at one speed.",
        &[
            ParamSpec::choice(
                "rate",
                "Rate",
                &["Quarters", "Eighths", "Sixteenths", "Dotted eighths"],
                1,
                "How fast.",
            ),
            dial(
                "passing",
                "Passing notes",
                0.3,
                "Lets the end of a bar move towards the next chord.",
            ),
            dial(
                "jumps",
                "Octave jumps",
                0.0,
                "Throws the odd note up an octave.",
            ),
            switch(
                "pedal",
                "Pedal",
                false,
                "Stays on the key note under every chord it fits.",
            ),
        ],
        pulse,
    ),
    engine(
        "gallop",
        "Gallop",
        "Metal's right hand.",
        &[
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &[
                    "Gallop",
                    "Reverse gallop",
                    "Triplets",
                    "Sixteenths",
                    "Chugs and gaps",
                ],
                0,
                "Which way the horse runs.",
            ),
            dial(
                "tail",
                "Riff tail",
                0.4,
                "Ends bars on the flat seventh, the fifth or the blue note.",
            ),
        ],
        gallop,
    ),
    engine(
        "octaves",
        "Octaves",
        "Low and high in turn: disco, and what came after.",
        &[
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &[
                    "Low-high eighths",
                    "High off-beats",
                    "Sixteenth gallop",
                    "Two and two",
                ],
                0,
                "How the two take turns.",
            ),
            dial(
                "passing",
                "Passing notes",
                0.4,
                "Moves to the next chord through the key.",
            ),
        ],
        octaves,
    ),
    engine(
        "offbeat",
        "Off-beat",
        "Keeps out of the kick's way.",
        &[
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &[
                    "Off-beat eighths",
                    "Rolling sixteenths",
                    "Off-beat and pick-up",
                    "Dotted",
                ],
                0,
                "What is played between the kicks.",
            ),
            dial(
                "movement",
                "Movement",
                0.2,
                "Lets some notes leave the root.",
            ),
        ],
        offbeat,
    ),
    engine(
        "tumbao",
        "Tumbao",
        "The bass that never plays the one: the fifth before three, the next chord before the bar.",
        &[
            ParamSpec::choice(
                "style",
                "Style",
                &["Tumbao", "With the one", "Cha-cha", "Bolero"],
                0,
                "How much of the beat is given away.",
            ),
            dial("thirds", "Thirds", 0.2, "Swaps some fifths for thirds."),
        ],
        tumbao,
    ),
    engine(
        "sub",
        "808",
        "Long low notes in odd places, some of them sliding.",
        &[
            dial("busy", "Busyness", 0.4, "How many notes."),
            dial(
                "glide",
                "Glides",
                0.3,
                "Slides into the fifth or the octave.",
            ),
        ],
        sub,
    ),
    engine(
        "acid",
        "Acid",
        "A sixteen-step sequence with accents and slides, dealt by the seed.",
        &[
            dial(
                "busy",
                "Busyness",
                0.7,
                "How many of the sixteen steps sound.",
            ),
            dial(
                "slides",
                "Slides",
                0.35,
                "How many notes run into the next.",
            ),
            dial("accents", "Accents", 0.35, "How many are struck hard."),
            dial(
                "jumps",
                "Octave jumps",
                0.35,
                "How many leave the low octave.",
            ),
            dial(
                "spice",
                "Spice",
                0.3,
                "How many leave the chord for the rest of the key.",
            ),
        ],
        acid,
    ),
    engine(
        "rumble",
        "Rumble",
        "Techno's low end: what the kick leaves in the room.",
        &[dial(
            "tail",
            "Tail",
            0.6,
            "How loud the echo is after each kick.",
        )],
        rumble,
    ),
    engine(
        "drone",
        "Long notes",
        "Holds on, and says it again now and then.",
        &[
            ParamSpec::choice(
                "restrike",
                "Again",
                &[
                    "With the chord",
                    "Every bar",
                    "Every half bar",
                    "Syncopated",
                ],
                1,
                "How often the note is struck.",
            ),
            dial("turn", "Turns", 0.2, "A short answer at the end of a bar."),
        ],
        drone,
    ),
    engine(
        "arp",
        "Arpeggio",
        "Up and down the chord without stopping.",
        &[
            ParamSpec::choice(
                "shape",
                "Shape",
                &[
                    "Up",
                    "Down",
                    "Up and down",
                    "Root, fifth, octave",
                    "Root and octaves",
                ],
                3,
                "The order of the notes.",
            ),
            ParamSpec::choice(
                "rate",
                "Rate",
                &["Eighths", "Sixteenths", "Dotted eighths"],
                0,
                "How fast.",
            ),
        ],
        arp,
    ),
    engine(
        "euclid",
        "Euclidean",
        "So many notes as evenly as they go over so many steps.",
        &[
            ParamSpec::count("hits", "Hits", (1, 16), 3, "How many notes."),
            ParamSpec::count("steps", "Steps", (2, 16), 8, "Over how many sixteenths."),
            ParamSpec::count(
                "turn",
                "Turn",
                (0, 15),
                0,
                "How far round the cycle starts.",
            ),
            ParamSpec::choice(
                "tones",
                "Notes",
                &[
                    "Root",
                    "Root and octave",
                    "Root and fifth",
                    "The chord",
                    "The key",
                ],
                2,
                "What the hits are played on.",
            ),
            switch(
                "drift",
                "Drift",
                false,
                "Lets the cycle run on over the bar line.",
            ),
        ],
        euclid,
    ),
    engine(
        "oompah",
        "Oom-pah",
        "The downbeat and not much else: waltzes, polkas, marches.",
        &[
            switch(
                "alternate",
                "Alternate",
                true,
                "Takes turns between the root and the fifth.",
            ),
            dial(
                "walkups",
                "Walk-ups",
                0.3,
                "Fills the beats before a change.",
            ),
        ],
        oompah,
    ),
    engine(
        "slap",
        "Slap",
        "Thumb on the low string, finger on the high one, and dead notes between.",
        &[
            dial("pops", "Pops", 0.6, "How many high notes."),
            dial(
                "dead",
                "Dead notes",
                0.5,
                "How many of the gaps are struck anyway.",
            ),
            dial("blue", "Blue notes", 0.3, "Sevenths and flat thirds."),
        ],
        slap,
    ),
    engine(
        "tresillo",
        "Tresillo",
        "Three, three, two: the rhythm half of the Americas stands on.",
        &[
            ParamSpec::choice(
                "pattern",
                "Pattern",
                &["Tresillo", "Habanera", "Cinquillo", "Baiao"],
                0,
                "Which of the family.",
            ),
            APPROACH,
        ],
        tresillo,
    ),
];

/// What the characters of a bass cell mean.
fn letter(c: char) -> Option<(What, i32, f32)> {
    Some(match c {
        'R' => (Root, 0, LOUD),
        'r' => (Root, 0, PLAIN),
        'o' => (Root, 0, SOFT),
        '8' => (Root, 1, PLAIN),
        'u' => (Root, -1, PLAIN),
        '2' => (Second, 0, PLAIN),
        '3' => (Third, 0, PLAIN),
        't' => (MinorThird, 0, PLAIN),
        'T' => (MajorThird, 0, PLAIN),
        '4' => (Fourth, 0, PLAIN),
        'b' => (FlatFifth, 0, PLAIN),
        '5' => (Fifth, 0, PLAIN),
        'v' => (FifthBelow, 0, PLAIN),
        '6' => (Sixth, 0, PLAIN),
        'y' => (Sixth, -1, PLAIN),
        '7' => (Seventh, 0, PLAIN),
        's' => (Seventh, -1, PLAIN),
        'n' => (Next, 0, PLAIN),
        'a' => (Lead, 0, 0.72),
        'x' => (Dead, 0, 0.3),
        _ => return None,
    })
}

fn riff(ctx: &Ctx) -> Vec<Ev> {
    let mut out = ctx.read(letter);
    lead_in(&mut out, ctx, ctx.knobs.get("approach"));
    out
}

/// Turns the last note before some of the changes into one that leads there.
fn lead_in(out: &mut [Ev], ctx: &Ctx, chance: f32) {
    for s in ctx.harmony.segments().iter().skip(1) {
        let last = out
            .iter_mut()
            .rev()
            .find(|e| e.at < s.at && !e.what.is_dead());
        let Some(last) = last else { continue };
        let close = s.at - last.at <= ctx.beat.max(PPQN);
        let movable = last.at % ctx.bar != 0 && !matches!(last.what, Next | Lead | Run(_));
        if close && movable && roll(ctx.seed, "lead", s.at, 0) < chance {
            last.what = Lead;
            last.oct = 0;
        }
    }
}

/// `n` steps of the key up (or down) to the chord at `to`, the last of them
/// just before it.
fn run_up(out: &mut Vec<Ev>, to: i64, n: i64, step: i64, down: bool) {
    let from = to - n * step;
    out.retain(|e| e.at < from || e.at >= to);
    for e in out
        .iter_mut()
        .filter(|e| e.at < from && e.at + e.len > from)
    {
        e.len = from - e.at;
    }
    for i in 0..n {
        let k = (n - i) as i8;
        let what = Run(if down { k } else { -k });
        out.push(Ev::new(from + i * step, step, PLAIN, what));
    }
}

/// The changes a line walks to: each chord's start, and which way.
fn walk_ups(out: &mut Vec<Ev>, ctx: &Ctx, chance: f32) {
    for s in ctx.harmony.segments().iter().skip(1) {
        let one = ctx.beat.max(PPQN);
        if (s.at % ctx.bar) % one != 0 || roll(ctx.seed, "walk-up", s.at, 0) >= chance {
            continue;
        }
        let beats = if ctx.pulses(0).len() >= 4 { 2 } else { 1 };
        // Not over the chord's own first note.
        let room = s.at - ctx.harmony.segments()[ctx.harmony.index_at(s.at - 1)].at;
        if room <= beats * one {
            continue;
        }
        let down = roll(ctx.seed, "walk-down", s.at, 0) < 0.35;
        run_up(out, s.at, beats, one, down);
    }
    out.sort_by_key(|e| e.at);
}

fn two_beat(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let loosen = k.get("loosen");
    let fifth = if k.on("drop") { FifthBelow } else { Fifth };
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        let pulses = ctx.pulses(at);
        let four = matches!(k.count("pattern"), 1..=3);
        for (i, &(p, len)) in pulses.iter().enumerate() {
            let half = i % 2 == 0;
            if !four && !half && pulses.len() != 3 {
                continue;
            }
            let turn = (i / 2) % 2 == 1;
            // A chord that has just come is told by its root.
            let seg = ctx.harmony.segments()[ctx.harmony.index_at(p)];
            let fresh = seg.at > at && seg.at == p;
            let (what, oct) = match k.count("pattern") {
                _ if fresh => (Root, 0),
                0 if pulses.len() == 3 => match i {
                    0 if b % 2 == 1 => (fifth, 0),
                    0 => (Root, 0),
                    _ => continue,
                },
                0 if turn => (fifth, 0),
                1 if turn => (fifth, 0),
                2 => [(Root, 0), (Fifth, 0), (Root, 1), (Fifth, 0)][i % 4],
                3 => [(Root, 0), (Third, 0), (Fifth, 0), (Sixth, 0)][i % 4],
                _ => (Root, 0),
            };
            // Loosened, the second half of some bars goes somewhere else.
            let strays = i == pulses.len() / 2 && roll(ctx.seed, "stray", p, 0) < loosen * 0.5;
            let (what, oct) = if strays && !fresh {
                [(Root, 1), (Third, 0), (Sixth, -1)][pick(ctx.seed, "where", p, 0, 3)]
            } else {
                (what, oct)
            };
            let len = if four { len * 5 / 6 } else { len * 5 / 4 };
            let level = if i == 0 { LOUD } else { PLAIN };
            out.push(Ev::new(p, len, level, what).up(oct));
            let pickup = k.get("pickup").max(loosen * 0.6);
            if i > 0 && roll(ctx.seed, "pick-up", p, 0) < pickup {
                let early = p - (pulses[i - 1].1 - ctx.off(pulses[i - 1].1));
                out.push(Ev::new(early, p - early, SOFT, Root));
            }
        }
    }
    walk_ups(&mut out, ctx, k.get("walkups").max(loosen * 0.9));
    out
}

/// A walking line, found rather than dealt: every beat may be any note in
/// range, each choice has a price, and the cheapest way through the whole
/// piece is played. The seed puts small prices on notes at random, so another
/// seed takes another way round.
fn walk(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let (low, high) = ctx.range;
    let notes: Vec<i32> = (low..=high).collect();
    let (chromatic, leaps) = (k.get("chromatic"), k.get("leaps"));
    let two = k.on("two_feel");
    let mut beats: Vec<(i64, i64)> = ctx
        .each_bar()
        .flat_map(|(_, at, _)| {
            let p = ctx.pulses(at);
            let every = if two && p.len() > 2 { 2 } else { 1 };
            p.into_iter()
                .step_by(every)
                .map(move |(at, len)| (at, len * every as i64))
                .collect::<Vec<_>>()
        })
        .collect();
    beats.retain(|b| b.0 < ctx.len);
    if beats.is_empty() {
        return vec![];
    }
    let places = roots(&ctx.harmony, ctx.range);
    let new: Vec<bool> = beats
        .iter()
        .enumerate()
        .map(|(i, b)| i == 0 || ctx.harmony.index_at(b.0) != ctx.harmony.index_at(beats[i - 1].0))
        .collect();
    let stand = |i: usize, p: i32| -> f32 {
        let (at, _) = beats[i];
        let seg = ctx.harmony.index_at(at);
        let chord = ctx.harmony.segments()[seg].chord;
        let root = (p - places[seg]).rem_euclid(12) == 0;
        let mut cost = roll(ctx.seed, "price", at, p as i64) * 1.1;
        cost += (p - (low + high) / 2).abs() as f32 * 0.05;
        let in_bar = ((at % ctx.bar) / ctx.beat.max(PPQN)) as usize;
        cost += if new[i] {
            if root {
                0.0
            } else {
                60.0
            }
        } else if in_bar == 0 {
            if fits(chord, p) {
                0.3
            } else {
                40.0
            }
        } else if fits(chord, p) {
            0.3
        } else if in_key(ctx, p) {
            if in_bar.is_multiple_of(2) {
                1.4
            } else {
                0.5
            }
        } else {
            2.6 - 2.2 * chromatic
        };
        cost
    };
    // The price of a move depends on how far it is and whether it arrives at
    // a new chord; one table for each, since the search asks for a great many.
    let move_to = |d: i32, arrives: bool| -> f32 {
        let cost = match d {
            0 => 4.5,
            1 => 0.3,
            2 => 0.2,
            3 | 4 => 1.1 - leaps,
            5 => 1.7 - 1.4 * leaps,
            7 => 2.0 - 1.4 * leaps,
            12 => 2.6 - 1.6 * leaps,
            _ => 3.0 + d as f32 * 0.2,
        };
        // Into a new chord by step, or down a fifth; never by accident.
        cost + match d {
            _ if !arrives => 0.0,
            1 | 2 => 0.0,
            5 | 7 => 2.0,
            _ => 8.0,
        }
    };
    let far = notes.len() as i32 + 12;
    let moves: [Vec<f32>; 2] = [false, true].map(|a| (0..=far).map(|d| move_to(d, a)).collect());
    // A note of neither chord nor key only makes sense on its way to the next
    // one, half a tone off. What leaving beat `i` from each note costs else.
    let strangers = |i: usize| -> Vec<f32> {
        let chord = ctx.harmony.segments()[ctx.harmony.index_at(beats[i].0)].chord;
        let price = |p: &i32| {
            if in_key(ctx, *p) || fits(chord, *p) {
                0.0
            } else {
                6.0
            }
        };
        notes.iter().map(price).collect()
    };
    // The cheapest way to `q` from anywhere on beat `i`.
    let cheapest = |i: usize, best: &[f32], strange: &[f32], q: i32| -> (usize, f32) {
        let table = &moves[new[(i + 1) % beats.len()] as usize];
        let mut found = (0, f32::MAX);
        for (j, (&so_far, &extra)) in best.iter().zip(strange).enumerate() {
            let d = (q - notes[j]).unsigned_abs() as usize;
            let cost = so_far + table[d.min(far as usize)] + if d == 1 { 0.0 } else { extra };
            if cost < found.1 {
                found = (j, cost);
            }
        }
        found
    };
    let mut best: Vec<f32> = notes.iter().map(|p| stand(0, *p)).collect();
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(beats.len());
    for i in 1..beats.len() {
        let strange = strangers(i - 1);
        let (from, now) = notes
            .iter()
            .map(|q| {
                let (j, cost) = cheapest(i - 1, &best, &strange, *q);
                (j, cost + stand(i, *q))
            })
            .unzip();
        best = now;
        back.push(from);
    }
    // The last beat leads home, for when it goes round.
    let last = beats.len() - 1;
    let mut j = cheapest(last, &best, &strangers(last), places[0]).0;
    let mut line = vec![notes[j]];
    for from in back.iter().rev() {
        j = from[j];
        line.push(notes[j]);
    }
    line.reverse();

    let mut out = Vec::new();
    for (i, (&(at, len), &p)) in beats.iter().zip(&line).enumerate() {
        let level = if i % 2 == 1 { 0.84 } else { PLAIN };
        out.push(Ev::new(at, len, level, Pitch(p)));
        if roll(ctx.seed, "skip", at, 0) < k.get("skips") {
            let off = at + ctx.off(ctx.beat.max(PPQN));
            let what = if roll(ctx.seed, "skip dead", at, 0) < 0.5 {
                Dead
            } else {
                Pitch(p)
            };
            out.push(Ev::new(off, STEP, 0.5, what));
        }
    }
    out
}

fn stride(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    let mut low = 0;
    for (_, at, _) in ctx.each_bar() {
        let pulses = ctx.pulses(at);
        for (i, &(p, len)) in pulses.iter().enumerate() {
            let seg = ctx.harmony.segments()[ctx.harmony.index_at(p)];
            let fresh = seg.at == p;
            if i % 2 == 0 && (pulses.len() != 3 || i == 0) || fresh {
                let what = if fresh || i == 0 { Root } else { FifthBelow };
                out.push(Ev::new(p, len, LOUD, what));
                let how = match k.count("stride") {
                    3 => 1 + low % 2,
                    n => n,
                };
                low += 1;
                match how {
                    // The octave under it in the hand is the one over it here:
                    // the root is already as low as the range goes.
                    1 => out.push(Ev::new(p, len, PLAIN, what).up(1)),
                    2 if what == Root => out.push(Ev::new(p, len, PLAIN, Third).up(1)),
                    2 => out.push(Ev::new(p, len, PLAIN, Second).up(1)),
                    _ => {}
                }
            } else if k.on("chords") {
                for (what, oct) in [(Third, 1), (Fifth, 1), (Seventh, 1)] {
                    out.push(Ev::new(p, len / 2, SOFT, what).up(oct));
                }
            }
        }
    }
    // A link replaces the last low note and its chord, beat for beat.
    walk_ups(&mut out, ctx, k.get("walkups"));
    out
}

fn boogie(ctx: &Ctx) -> Vec<Ev> {
    const FIGURES: [[(What, i32); 8]; 5] = [
        [
            (Root, 0),
            (MajorThird, 0),
            (Fifth, 0),
            (Sixth, 0),
            (Seventh, 0),
            (Sixth, 0),
            (Fifth, 0),
            (MajorThird, 0),
        ],
        [
            (Root, 0),
            (Root, 1),
            (Third, 0),
            (Third, 1),
            (Fifth, 0),
            (Fifth, 1),
            (Sixth, 0),
            (Sixth, 1),
        ],
        [
            (Root, 0),
            (Fifth, 0),
            (Root, 0),
            (Sixth, 0),
            (Root, 0),
            (Seventh, 0),
            (Root, 0),
            (Sixth, 0),
        ],
        [
            (Root, 0),
            (Root, 0),
            (Third, 0),
            (Third, 0),
            (Fifth, 0),
            (Sixth, 0),
            (Seventh, 0),
            (Sixth, 0),
        ],
        [
            (Root, 0),
            (Root, 1),
            (MinorThird, 0),
            (MajorThird, 0),
            (Fifth, 0),
            (Root, 1),
            (Sixth, 0),
            (Fifth, 0),
        ],
    ];
    let figure = &FIGURES[(ctx.knobs.count("figure") as usize).min(4)];
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        let mut i = 0;
        for (p, len) in ctx.pulses(at) {
            // The figure starts over with a chord.
            if ctx.change_in(p, p + 1).is_some() {
                i = 0;
            }
            let off = ctx.off(len);
            for (x, l, level) in [(0, off, LOUD), (off, len - off, SOFT + 0.08)] {
                let (what, oct) = figure[i % 8];
                out.push(Ev::new(p + x, l, level, what).up(oct));
                i += 1;
            }
        }
    }
    out
}

fn pulse(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let step = match k.count("rate") {
        0 => PPQN,
        2 => STEP,
        3 => STEP * 3,
        _ => STEP * 2,
    };
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for x in (0..ctx.bar).step_by(step as usize) {
            let on = x % PPQN == 0;
            let up = x > 0 && roll(ctx.seed, "jump", at + x, 0) < k.get("jumps") * 0.6;
            let level = match (x, on) {
                (0, _) => LOUD,
                (_, true) => PLAIN + 0.04,
                _ => PLAIN - 0.08,
            };
            out.push(Ev::new(at + x, step.min(ctx.bar - x), level, Root).up(up as i32));
        }
    }
    if k.on("pedal") {
        pedal(&mut out, ctx);
    } else {
        pass(&mut out, ctx, k.get("passing"));
    }
    out
}

/// Holds the key note under any chord that has it.
fn pedal(out: &mut [Ev], ctx: &Ctx) {
    let tonic = ctx.harmony.key.tonic;
    let places = roots(&ctx.harmony, ctx.range);
    let home = crate::harmony::nearest(tonic, places[0], ctx.range.0, ctx.range.1);
    for e in out {
        let chord = ctx.harmony.segments()[ctx.harmony.index_at(e.heard)].chord;
        if fits(chord, home) {
            e.what = Pitch(home + 12 * e.oct);
        }
    }
}

/// The last one or two notes before a change step towards it.
fn pass(out: &mut [Ev], ctx: &Ctx, chance: f32) {
    for s in ctx.harmony.segments().iter().skip(1) {
        if roll(ctx.seed, "pass", s.at, 0) >= chance {
            continue;
        }
        let two = roll(ctx.seed, "pass two", s.at, 0) < 0.5;
        let last = out.iter_mut().rev().filter(|e| e.at < s.at);
        for (i, e) in last.take(1 + two as usize).enumerate() {
            if e.at % ctx.bar != 0 && s.at - e.at <= PPQN {
                e.what = Run(-(i as i8 + 1));
                e.oct = 0;
            }
        }
    }
}

fn gallop(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    // Within one beat, in twelfths of it.
    let cell: &[(i64, i64)] = match k.count("pattern") {
        1 => &[(0, 3), (3, 3), (6, 6)],
        2 => &[(0, 4), (4, 4), (8, 4)],
        3 => &[(0, 3), (3, 3), (6, 3), (9, 3)],
        4 => &[(0, 3), (9, 3)],
        _ => &[(0, 6), (6, 3), (9, 3)],
    };
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        let pulses = ctx.pulses(at);
        let tail = roll(ctx.seed, "tail", b, 0) < k.get("tail");
        for (i, &(p, len)) in pulses.iter().enumerate() {
            for &(x, l) in cell {
                let level = if x == 0 { LOUD } else { PLAIN - 0.06 };
                let what = if tail && i + 1 == pulses.len() {
                    match pick(ctx.seed, "tail note", b, x, 4) {
                        0 => Fifth,
                        1 => Seventh,
                        2 => MinorThird,
                        _ => FlatFifth,
                    }
                } else {
                    Root
                };
                out.push(Ev::new(p + x * len / 12, l * len / 12 * 4 / 5, level, what));
            }
        }
    }
    out
}

fn octaves(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    // In sixteenths of a beat: where, how long, how high.
    let cell: &[(i64, i64, i32)] = match k.count("pattern") {
        1 => &[(2, 2, 1)],
        2 => &[(0, 2, 0), (2, 1, 1), (3, 1, 0)],
        3 => &[(0, 1, 0), (1, 1, 0), (2, 1, 1), (3, 1, 1)],
        _ => &[(0, 2, 0), (2, 2, 1)],
    };
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for (p, len) in ctx.pulses(at) {
            for &(x, l, oct) in cell {
                let level = if oct == 0 { LOUD } else { PLAIN };
                out.push(Ev::new(p + x * len / 4, l * len / 4 * 4 / 5, level, Root).up(oct));
            }
        }
    }
    pass(&mut out, ctx, k.get("passing"));
    out
}

fn offbeat(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let cell: &[(i64, i64)] = match k.count("pattern") {
        1 => &[(1, 1), (2, 1), (3, 1)],
        2 => &[(2, 1), (3, 1)],
        3 => &[(0, 0)],
        _ => &[(2, 2)],
    };
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        if k.count("pattern") == 3 {
            // Three sixteenths at a time, across the beat.
            for (i, x) in (0..ctx.bar).step_by(3 * STEP as usize).enumerate() {
                let level = if i == 0 { LOUD } else { PLAIN };
                out.push(Ev::new(at + x, 2 * STEP, level, Root));
            }
            continue;
        }
        for (p, len) in ctx.pulses(at) {
            for &(x, l) in cell {
                let level = if x == 2 { LOUD } else { PLAIN - 0.05 };
                out.push(Ev::new(p + x * len / 4, l * len / 4, level, Root));
            }
        }
    }
    for e in &mut out {
        if e.at % ctx.bar != 0
            && roll(ctx.seed, "move", e.at % (2 * ctx.bar), 0) < k.get("movement") * 0.5
        {
            let (what, oct) = [(Root, 1), (Fifth, 0), (Seventh, -1), (Third, 0)]
                [pick(ctx.seed, "to", e.at % (2 * ctx.bar), 0, 4)];
            (e.what, e.oct) = (what, oct);
        }
    }
    out
}

fn tumbao(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let style = k.count("style");
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        let pulses = ctx.pulses(at);
        let n = pulses.len();
        // The second half of the bar, a half beat early; and its last beat.
        let mid = pulses[n / 2].0;
        let early = mid - (pulses[(n / 2).max(1) - 1].1 - ctx.off(pulses[(n / 2).max(1) - 1].1));
        let last = pulses[n - 1];
        let third = roll(ctx.seed, "third", at, 0) < k.get("thirds");
        let other = if third { Third } else { FifthBelow };
        let begins = b == 0 || style != 0;
        let end = at + ctx.bar;
        match style {
            2 => {
                out.push(Ev::new(at, early - at, LOUD, Root));
                out.push(Ev::new(early, mid - early, PLAIN, other));
                out.push(Ev::new(mid, last.0 - mid, PLAIN, Root));
                out.push(Ev::new(last.0, last.1, PLAIN, Lead));
            }
            3 => {
                out.push(Ev::new(at, mid - at, LOUD, Root));
                out.push(Ev::new(mid, last.0 - mid, PLAIN, other));
                out.push(Ev::new(
                    last.0,
                    last.1,
                    PLAIN,
                    if third { Lead } else { Root },
                ));
            }
            _ => {
                if begins {
                    out.push(Ev::new(at, early - at, PLAIN, Root));
                }
                out.push(Ev::new(early, last.0 - early, PLAIN + 0.05, other));
                // Held over the bar line into the fifth of the next.
                let hold = if style == 0 { early - at } else { 0 };
                let long = (end - last.0 + hold).min(ctx.len - last.0);
                out.push(Ev::new(last.0, long, LOUD, Next).fixed());
            }
        }
    }
    out
}

fn sub(ctx: &Ctx) -> Vec<Ev> {
    /// Where an 808 falls in a bar, sparse ones first.
    const SHAPES: [&[i64]; 8] = [
        &[0],
        &[0, 10],
        &[0, 6],
        &[0, 6, 10],
        &[0, 3, 10],
        &[0, 7, 10],
        &[0, 3, 6, 11],
        &[0, 6, 10, 13],
    ];
    let k = ctx.knobs;
    let mut out: Vec<Ev> = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        // Two bars to the phrase, and the second answers the first.
        let reach = 2 + (k.get("busy") * 6.0).round() as usize;
        let shape = SHAPES[pick(ctx.seed, "shape", b % 2, 0, reach.min(8))];
        for &x in shape.iter().filter(|x| **x * STEP < ctx.bar) {
            let p = at + x * STEP;
            let what = match roll(ctx.seed, "808 note", p % (4 * ctx.bar), 0) {
                _ if x == 0 => Root,
                r if r < 0.14 => Fifth,
                r if r < 0.24 => Seventh,
                _ => Root,
            };
            out.push(Ev::new(p, ctx.bar, if x == 0 { LOUD } else { PLAIN }, what));
        }
    }
    // A glide is a second note struck while the first still sounds.
    let mut more = Vec::new();
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(ctx.len, |e| e.at);
        let e = &mut out[i];
        let room = next - e.at;
        if room >= 4 * STEP && roll(ctx.seed, "glide", e.at, 0) < k.get("glide") {
            let at = next - 2 * STEP;
            e.slide = true;
            let up = roll(ctx.seed, "glide up", e.at, 0) < 0.6;
            more.push(Ev::new(at, 2 * STEP, PLAIN, if up { Root } else { Fifth }).up(up as i32));
        }
        e.len = room;
    }
    out.extend(more);
    out.sort_by_key(|e| e.at);
    out
}

fn acid(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        // One bar of sequence, which every bar plays; the fourth turns a knob.
        let turn = (b % 4 == 3) as i64;
        for (i, x) in (0..ctx.bar).step_by(STEP as usize).enumerate() {
            let i = i as i64;
            let ask = |what: &str| roll(ctx.seed, what, i, if i >= 12 { turn } else { 0 });
            if i > 0 && ask("rest") > k.get("busy") {
                continue;
            }
            let what = if i > 0 && ask("spice") < k.get("spice") {
                Scale([1, 2, 3, 5, 6, -1][pick(ctx.seed, "acid note", i, turn, 6)])
            } else if ask("chord") < 0.25 && i > 0 {
                [Fifth, Third, Seventh][pick(ctx.seed, "acid tone", i, 0, 3)]
            } else {
                Root
            };
            let up = (i > 0 && ask("up") < k.get("jumps") * 0.7) as i32;
            let loud = i == 0 || ask("accent") < k.get("accents");
            let slide = ask("slide") < k.get("slides");
            let level = if loud { 0.98 } else { 0.62 };
            let mut e = Ev::new(at + x, STEP * 3 / 4, level, what).up(up);
            e.slide = slide;
            out.push(e);
        }
    }
    // A slide needs a neighbour to slide into.
    for i in 0..out.len() {
        let next = out.get(i + 1).map(|e| e.at);
        if next != Some(out[i].at + STEP) {
            out[i].slide = false;
        }
    }
    out
}

fn rumble(ctx: &Ctx) -> Vec<Ev> {
    let tail = ctx.knobs.get("tail");
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        for (p, len) in ctx.pulses(at) {
            for i in 1..(len / STEP) {
                // Loudest in the middle, ducked by the kick on either side.
                let level = match i {
                    1 => 0.4,
                    2 => 0.62,
                    _ => 0.55,
                };
                let level = level * (0.5 + 0.7 * tail);
                out.push(Ev::new(p + i * STEP, STEP, level.max(0.42), Root));
            }
        }
    }
    out
}

fn drone(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out: Vec<Ev> = Vec::new();
    let mut strike = |at: i64, len: i64, level: f32, what: What| {
        out.push(Ev::new(at, len, level, what));
    };
    match k.count("restrike") {
        0 => {
            for s in ctx.harmony.segments() {
                strike(s.at, s.end - s.at, LOUD, Root);
            }
        }
        how => {
            for (b, at, _) in ctx.each_bar() {
                let half = ctx.pulses(at)[ctx.pulses(at).len() / 2].0;
                match how {
                    2 => {
                        strike(at, half - at, LOUD, Root);
                        strike(half, at + ctx.bar - half, PLAIN, Root);
                    }
                    3 => {
                        // One, the "and" of two, and a late answer.
                        let x = if b % 2 == 0 { 6 } else { 10 };
                        let cut = (x * STEP).min(ctx.bar - STEP);
                        strike(at, cut, LOUD, Root);
                        strike(at + cut, ctx.bar - cut, PLAIN, Root);
                    }
                    _ => strike(at, ctx.bar, LOUD, Root),
                }
            }
        }
    }
    // Every chord is struck, wherever it starts.
    for s in ctx.harmony.segments() {
        if !out.iter().any(|e| e.at == s.at) {
            out.push(Ev::new(s.at, s.end - s.at, LOUD, Root));
        }
    }
    out.sort_by_key(|e| e.at);
    for (_, at, part) in ctx.each_bar() {
        if part == PartKind::Main && roll(ctx.seed, "turn", at, 0) < k.get("turn") {
            let last = at + ctx.bar - PPQN.min(ctx.bar / 2);
            let what = [Fifth, Seventh, Root][pick(ctx.seed, "turn to", at, 0, 3)];
            if !out.iter().any(|e| e.at >= last && e.at < at + ctx.bar) {
                out.push(Ev::new(last, STEP * 2, PLAIN, what));
                out.push(Ev::new(last + STEP * 2, STEP * 2, PLAIN, Lead));
            }
        }
    }
    out.sort_by_key(|e| e.at);
    out
}

fn arp(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let shape: &[(What, i32)] = match k.count("shape") {
        0 => &[(Root, 0), (Third, 0), (Fifth, 0), (Root, 1)],
        1 => &[(Root, 1), (Fifth, 0), (Third, 0), (Root, 0)],
        2 => &[
            (Root, 0),
            (Third, 0),
            (Fifth, 0),
            (Root, 1),
            (Fifth, 0),
            (Third, 0),
        ],
        3 => &[(Root, 0), (Fifth, 0), (Root, 1), (Fifth, 0)],
        _ => &[(Root, 0), (Root, 0), (Root, 1), (Root, 0)],
    };
    let step = match k.count("rate") {
        1 => STEP,
        2 => 3 * STEP,
        _ => 2 * STEP,
    };
    let mut out = Vec::new();
    for s in ctx.harmony.segments() {
        // From the top of the shape with every bar and every chord.
        let mut i = 0;
        let mut at = s.at;
        while at < s.end {
            if at % ctx.bar == 0 && k.count("rate") != 2 {
                i = 0;
            }
            let (what, oct) = shape[i % shape.len()];
            let level = if i.is_multiple_of(shape.len()) {
                LOUD
            } else {
                PLAIN - 0.04
            };
            out.push(Ev::new(at, step, level, what).up(oct));
            i += 1;
            at += step;
        }
    }
    out
}

fn euclid(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let steps = k.count("steps");
    let ring = generate::euclid(k.count("hits") as usize, steps as usize, k.count("turn"));
    let tones: &[(What, i32)] = match k.count("tones") {
        0 => &[(Root, 0)],
        1 => &[(Root, 0), (Root, 1)],
        2 => &[(Root, 0), (Fifth, 0)],
        3 => &[(Root, 0), (Third, 0), (Fifth, 0)],
        _ => &[
            (Root, 0),
            (Scale(1), 0),
            (Third, 0),
            (Scale(3), 0),
            (Fifth, 0),
        ],
    };
    let mut out: Vec<Ev> = Vec::new();
    let mut i = 0;
    for at in (0..ctx.len).step_by(STEP as usize) {
        let x = if k.on("drift") { at } else { at % ctx.bar };
        if at % ctx.bar == 0 {
            i = 0;
        }
        if !ring[((x / STEP) % steps) as usize] {
            continue;
        }
        let (what, oct) = tones[i % tones.len()];
        let level = if i == 0 { LOUD } else { PLAIN };
        out.push(Ev::new(at, STEP * 2, level, what).up(oct));
        i += 1;
    }
    for j in 0..out.len() {
        let next = out.get(j + 1).map_or(ctx.len, |e| e.at);
        out[j].len = (next - out[j].at).min(4 * STEP);
    }
    out
}

fn oompah(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    let mut turn = 0;
    let mut seg = usize::MAX;
    for (_, at, _) in ctx.each_bar() {
        let pulses = ctx.pulses(at);
        // A waltz has one to the bar, anything in two has two.
        let downs: Vec<_> = match pulses.len() {
            3 => pulses[..1].to_vec(),
            n if n >= 4 => pulses.iter().copied().step_by(2).collect(),
            _ => pulses.clone(),
        };
        for (p, len) in downs {
            let now = ctx.harmony.index_at(p);
            if now != seg {
                (seg, turn) = (now, 0);
            }
            let what = if k.on("alternate") && turn % 2 == 1 {
                FifthBelow
            } else {
                Root
            };
            turn += 1;
            out.push(Ev::new(p, len * 4 / 5, LOUD, what));
        }
    }
    // Two beats' walk in a waltz leaves the downbeat alone.
    for s in ctx.harmony.segments().iter().skip(1) {
        if s.at % ctx.bar == 0 && roll(ctx.seed, "walk-up", s.at, 0) < k.get("walkups") {
            let n = ctx.pulses(s.at).len() as i64;
            let one = ctx.pulses(s.at)[0].1;
            run_up(&mut out, s.at, (n - 1).clamp(1, 2), one, false);
        }
    }
    out.sort_by_key(|e| e.at);
    out
}

fn slap(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    let mut out = Vec::new();
    for (b, at, _) in ctx.each_bar() {
        for (i, x) in (0..ctx.bar).step_by(STEP as usize).enumerate() {
            let p = at + x;
            // Two bars to the phrase.
            let place = (b % 2) * 64 + i as i64;
            let ask = |what: &str| roll(ctx.seed, what, place, 0);
            let (what, oct, level) = match i % 4 {
                0 if i == 0 => (Root, 0, 0.98),
                0 if ask("thumb") < 0.55 => (Root, 0, LOUD),
                2 if ask("pop") < k.get("pops") => (Root, 1, 0.95),
                3 if ask("pop late") < k.get("pops") * 0.5 => (Root, 1, 0.88),
                1 if ask("thumb e") < 0.2 => (Root, 0, PLAIN),
                _ if ask("dead") < k.get("dead") * 0.6 => (Dead, 0, 0.34),
                _ => continue,
            };
            let what = if i % 4 != 0 && what == Root && ask("blue") < k.get("blue") {
                // Under the pop rather than over it, to stay on the string.
                [Seventh, Fifth, MinorThird][pick(ctx.seed, "blue note", place, 0, 3)]
            } else {
                what
            };
            let oct = if what == Root { oct } else { 0 };
            let len = if oct > 0 { STEP / 2 } else { STEP };
            out.push(Ev::new(p, len, level, what).up(oct));
        }
    }
    out
}

fn tresillo(ctx: &Ctx) -> Vec<Ev> {
    let k = ctx.knobs;
    // In eighths of half a bar.
    let cell: &[(i64, What)] = match k.count("pattern") {
        1 => &[(0, Root), (3, Fifth), (4, Root), (6, Fifth)],
        2 => &[(0, Root), (2, Root), (3, Fifth), (5, Fifth), (6, Root)],
        3 => &[(0, Root), (3, Root)],
        _ => &[(0, Root), (3, Fifth), (6, Root)],
    };
    let mut out = Vec::new();
    for (_, at, _) in ctx.each_bar() {
        let half = 8 * STEP;
        for x in (0..ctx.bar).step_by(half as usize) {
            for (i, &(n, what)) in cell.iter().enumerate() {
                let next = cell.get(i + 1).map_or(8, |c| c.0);
                let p = x + n * STEP;
                if p < ctx.bar {
                    let len = ((next - n) * STEP).min(ctx.bar - p);
                    let level = if n == 0 { LOUD } else { PLAIN };
                    out.push(Ev::new(at + p, len, level, what));
                }
            }
        }
    }
    lead_in(&mut out, ctx, k.get("approach"));
    out
}
