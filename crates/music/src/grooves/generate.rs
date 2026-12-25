//! Grooves nobody wrote.
//!
//! [`euclid`] spreads strokes as evenly as a bar allows, which turns out to be
//! how a good part of the world's rhythms are made. [`in_style`] listens to
//! the library instead: it learns where each drum tends to fall in a genre and
//! deals new main beats, fills and breaks from that.
//!
//! Both come as a [`Generator`]: a name, some knobs, and a groove back, which
//! then has all the knobs any other groove has.

use super::shape::{of, sort, timekeeper, SEED};
use super::{library, Groove, Part, PartKind, Stroke, Swing, SwingUnit};
use crate::dice::{pick, roll};
use crate::drums::{Family, Piece};
use crate::param::{Knobs, ParamSpec, Params, OFF_ON};
use crate::pattern::Pattern;
use applause_time::PPQN;

/// Something that makes grooves from knobs.
pub struct Generator {
    pub id: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// A genre to give the result and to file the generator under, or "".
    pub knobs: &'static [ParamSpec],
    make: fn(&Knobs) -> Groove,
}

impl Generator {
    /// The groove these knobs stand for; always the same one.
    pub fn make(&self, params: &Params) -> Groove {
        (self.make)(&Knobs::new(self.knobs, params))
    }
}

/// Every generator.
pub const GENERATORS: &[Generator] = &[
    Generator {
        id: "euclid",
        name: "Euclidean",
        help: "Spreads strokes evenly over a cycle of steps, one cycle per drum.",
        knobs: EUCLID,
        make: make_euclid,
    },
    Generator {
        id: "style",
        name: "In the style of",
        help: "Deals a new groove from where a genre's drummers put things.",
        knobs: STYLE,
        make: make_style,
    },
];

/// `k` strokes over `n` steps, as evenly as they go, starting `rotation` steps
/// in. `euclid(3, 8, 0)` is the tresillo.
pub fn euclid(k: usize, n: usize, rotation: i64) -> Vec<bool> {
    if n == 0 {
        return vec![];
    }
    let k = k.min(n);
    (0..n as i64)
        .map(|i| {
            let i = (i + rotation).rem_euclid(n as i64) as usize;
            (i * k) % n < k
        })
        .collect()
}

/// One drum going round its own cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    pub piece: Piece,
    pub hits: usize,
    pub steps: usize,
    pub rotation: i64,
    /// Every how many strokes one is accented; 0 for none.
    pub accent_every: usize,
}

/// A groove of [`Cycle`]s, each step `step` ticks. With `fit` every cycle is
/// stretched over one bar; without, each goes round at its own length and they
/// drift against one another.
pub fn euclid_groove(cycles: &[Cycle], meter: (u8, u8), bars: u32, step: i64, fit: bool) -> Groove {
    let bar = Pattern::bar(meter).0;
    let long = bar * bars.max(1) as i64;
    let mut strokes = Vec::new();
    for c in cycles.iter().filter(|c| c.hits > 0 && c.steps > 0) {
        let ring = euclid(c.hits, c.steps, c.rotation);
        let step = if fit { bar / c.steps as i64 } else { step };
        let mut struck = 0;
        for i in 0..(long / step.max(1)) {
            if !ring[i as usize % c.steps] {
                continue;
            }
            let accent = c.accent_every > 0 && struck % c.accent_every == 0;
            struck += 1;
            strokes.push(Stroke {
                at: i * step,
                len: step.min(480) as i32,
                piece: c.piece,
                velocity: if accent { 0.95 } else { 0.68 },
                swing: None,
                nudge: 0,
            });
        }
    }
    sort(&mut strokes);
    Groove {
        id: "made/euclid".into(),
        name: "Euclidean".into(),
        genre: "Generated/Euclidean".into(),
        tags: vec!["euclidean".into(), "generated".into()],
        tempo: (90, 140),
        meter,
        swing: Swing {
            unit: SwingUnit::Sixteenth,
            ..Swing::STRAIGHT
        },
        parts: vec![Part {
            kind: PartKind::Main,
            name: "Main".into(),
            bars: bars.max(1),
            strokes,
        }],
    }
}

/// The drums the fourth cycle can be.
const EXTRAS: &[(&str, Piece)] = &[
    ("Clap", Piece::Clap),
    ("Side stick", Piece::SideStick),
    ("Conga", Piece::CongaHigh),
    ("Cowbell", Piece::Cowbell),
    ("Claves", Piece::Claves),
    ("Low tom", Piece::TomLow),
    ("Tambourine", Piece::Tambourine),
    ("Ride bell", Piece::RideBell),
];

macro_rules! cycle {
    ($k:literal, $n:literal, $r:literal, $name:literal, $hits:literal, $steps:literal, $rot:literal) => {
        [
            ParamSpec::count(
                $k,
                concat!($name, " hits"),
                (0, 16),
                $hits,
                "How many strokes.",
            ),
            ParamSpec::count(
                $n,
                concat!($name, " steps"),
                (1, 16),
                $steps,
                "Over how many steps.",
            ),
            ParamSpec::count(
                $r,
                concat!($name, " turn"),
                (0, 15),
                $rot,
                "How far round the cycle starts.",
            ),
        ]
    };
}

const K: [ParamSpec; 3] = cycle!("kick_k", "kick_n", "kick_r", "Kick", 4, 16, 0);
const S: [ParamSpec; 3] = cycle!("snare_k", "snare_n", "snare_r", "Snare", 2, 16, 4);
const H: [ParamSpec; 3] = cycle!("hat_k", "hat_n", "hat_r", "Hat", 7, 16, 0);
const X: [ParamSpec; 3] = cycle!("extra_k", "extra_n", "extra_r", "Extra", 3, 8, 0);

const EUCLID: &[ParamSpec] = &[
    K[0],
    K[1],
    K[2],
    S[0],
    S[1],
    S[2],
    H[0],
    H[1],
    H[2],
    X[0],
    X[1],
    X[2],
    ParamSpec::choice(
        "extra",
        "Extra drum",
        &[
            "Clap",
            "Side stick",
            "Conga",
            "Cowbell",
            "Claves",
            "Low tom",
            "Tambourine",
            "Ride bell",
        ],
        1,
        "What the fourth cycle is played on.",
    ),
    ParamSpec::count(
        "accents",
        "Accent every",
        (0, 8),
        3,
        "Every how many strokes one is louder; 0 for none.",
    ),
    ParamSpec::choice(
        "step",
        "Step",
        &["Eighth", "Sixteenth", "Fill the bar"],
        1,
        "How long a step is. Cycles that do not fill the bar drift against it.",
    ),
    ParamSpec::count("bars", "Bars", (1, 8), 2, "How long the groove is."),
];

fn make_euclid(knobs: &Knobs) -> Groove {
    let accents = knobs.count("accents") as usize;
    let cycle = |piece, k, n, r| Cycle {
        piece,
        hits: knobs.count(k) as usize,
        steps: knobs.count(n) as usize,
        rotation: knobs.count(r),
        accent_every: accents,
    };
    let extra = EXTRAS[(knobs.count("extra") as usize).min(EXTRAS.len() - 1)].1;
    let cycles = [
        cycle(Piece::Kick, "kick_k", "kick_n", "kick_r"),
        cycle(Piece::Snare, "snare_k", "snare_n", "snare_r"),
        cycle(Piece::HatClosed, "hat_k", "hat_n", "hat_r"),
        cycle(extra, "extra_k", "extra_n", "extra_r"),
    ];
    let step = knobs.count("step");
    let ticks = if step == 0 { PPQN / 2 } else { PPQN / 4 };
    euclid_groove(
        &cycles,
        (4, 4),
        knobs.count("bars") as u32,
        ticks,
        step == 2,
    )
}

/// The genres the style generator knows: every family in the library, sorted.
pub const FAMILIES: &[&str] = &[
    "Afro",
    "Blues",
    "Brazilian",
    "Country",
    "Drum & Bass",
    "Electronic",
    "Folk",
    "Funk",
    "Hip Hop",
    "House",
    "Jazz",
    "Latin",
    "Metal",
    "Pop",
    "R&B",
    "Reggae",
    "Rock",
    "Soul",
    "Techno",
];

const STYLE: &[ParamSpec] = &[
    ParamSpec::choice("genre", "Genre", FAMILIES, 16, "Whose habits to go by."),
    ParamSpec::dial(
        "wild",
        "Wildness",
        (0.0, 1.0),
        0.25,
        "Left keeps to what everybody plays; right takes the rare choices too.",
    ),
    ParamSpec::dial(
        "busy",
        "Busyness",
        (0.0, 1.0),
        0.5,
        "How many strokes to deal.",
    ),
    ParamSpec::choice(
        "percussion",
        "Percussion",
        OFF_ON,
        1,
        "Lets in the percussion the genre uses.",
    ),
    SEED,
];

fn make_style(knobs: &Knobs) -> Groove {
    let genre = FAMILIES[(knobs.count("genre") as usize).min(FAMILIES.len() - 1)];
    let seed = knobs.seed();
    in_style(
        genre,
        knobs.get("wild"),
        knobs.get("busy"),
        knobs.on("percussion"),
        seed,
    )
}

/// How often a genre strikes each drum at each place in the bar, learnt from
/// the grooves the library has.
struct Habits {
    /// `(piece, step)` to the share of bars that have it, and how loud.
    seen: Vec<(Piece, i64, f32, f32)>,
}

impl Habits {
    fn learn(grooves: &[&Groove], kinds: &[PartKind], step: i64) -> Habits {
        let mut seen: Vec<(Piece, i64, f32, f32)> = Vec::new();
        let mut bars = 0u32;
        for g in grooves {
            let bar = g.bar();
            for p in g.parts.iter().filter(|p| kinds.contains(&p.kind)) {
                bars += p.bars;
                for s in &p.strokes {
                    let at = s.at.rem_euclid(bar);
                    if at % step != 0 {
                        continue;
                    }
                    match seen.iter_mut().find(|e| e.0 == s.piece && e.1 == at) {
                        Some(e) => {
                            e.2 += 1.0;
                            e.3 += s.velocity;
                        }
                        None => seen.push((s.piece, at, 1.0, s.velocity)),
                    }
                }
            }
        }
        for e in &mut seen {
            e.3 /= e.2;
            e.2 /= bars.max(1) as f32;
        }
        Habits { seen }
    }

    fn chance(&self, piece: Piece, at: i64) -> f32 {
        self.seen
            .iter()
            .find(|e| e.0 == piece && e.1 == at)
            .map_or(0.0, |e| e.2)
    }
}

/// A new groove in the style of one family of the library ("Funk").
///
/// The timekeeping and the backbeat are borrowed whole, each from a groove
/// that has them: those are what make a genre sound like itself, and dealing
/// them note by note makes porridge. The kick and the decoration are dealt
/// from the genre's habits. Fills take their first half from one fill and
/// their second from another.
pub fn in_style(family: &str, wild: f32, busy: f32, percussion: bool, seed: u64) -> Groove {
    let mut of_family: Vec<&Groove> = library()
        .iter()
        .filter(|g| g.family() == family && g.meter == (4, 4))
        .collect();
    if of_family.is_empty() {
        of_family = library().iter().filter(|g| g.meter == (4, 4)).collect();
    }
    // One of them says how it swings, and the rest have to be written the same
    // way to be mixed with it.
    let lead = of_family[pick(seed, "lead", 0, 0, of_family.len())];
    let pool: Vec<&Groove> = of_family
        .into_iter()
        .filter(|g| g.step() == lead.step())
        .collect();
    let step = lead.step();
    let bar = lead.bar();
    let hands = pool[pick(seed, "hands", 0, 0, pool.len())];
    let back = pool[pick(seed, "back", 0, 0, pool.len())];
    let main_habits = Habits::learn(&pool, &[PartKind::Main, PartKind::Variation], step);

    let deal = |kind: PartKind, salt: i64| -> Part {
        let bars = 2u32;
        let mut strokes = Vec::new();
        let from = hands.part(kind, 0);
        let keeper = timekeeper(&from.strokes);
        let backbeat = back.part(kind, 0);
        for b in 0..bars {
            let start = b as i64 * bar;
            let mut take = |part: &Part, want: &dyn Fn(&Stroke) -> bool| {
                let src = (b % part.bars) as i64 * bar;
                strokes.extend(
                    part.strokes
                        .iter()
                        .filter(|s| s.at >= src && s.at < src + bar && want(s))
                        .map(|s| Stroke {
                            at: s.at - src + start,
                            ..*s
                        }),
                );
            };
            take(from, &|s| {
                Some(s.piece) == keeper
                    || matches!(s.piece.family(), Family::Hats)
                    || (percussion && s.piece.family() == Family::Percussion)
            });
            take(backbeat, &|s| {
                s.piece.family() == Family::Snare && (!s.is_ghost() || busy > 0.3)
            });
            for at in (0..bar).step_by(step as usize) {
                let common = main_habits.chance(Piece::Kick, at);
                // Wildness flattens the odds; busyness raises all of them.
                let odds = common.powf(1.6 - wild) * (0.6 + busy) + wild * 0.06;
                let sure = common > 0.6 && wild < 0.8;
                if sure || roll(seed, "deal kick", at, salt * 16 + b as i64) < odds {
                    strokes.push(Stroke {
                        at: start + at,
                        len: step.min(480) as i32,
                        piece: Piece::Kick,
                        velocity: if at % PPQN == 0 { 0.85 } else { 0.7 },
                        swing: None,
                        nudge: 0,
                    });
                }
            }
        }
        // Where the genre has no kick to deal, take the groove's own low end.
        if of(&strokes, Piece::Kick).next().is_none() {
            let low = lead.part(kind, 0);
            strokes.extend(
                low.strokes
                    .iter()
                    .filter(|s| matches!(s.piece.family(), Family::Kick | Family::Toms))
                    .copied(),
            );
        }
        sort(&mut strokes);
        Part {
            kind,
            name: kind.name().into(),
            bars,
            strokes,
        }
    };

    let mut parts = vec![deal(PartKind::Main, 0), deal(PartKind::Variation, 1)];
    let fills: Vec<&Part> = pool
        .iter()
        .flat_map(|g| g.parts_of(PartKind::Fill))
        .collect();
    for n in 0..3 {
        if fills.is_empty() {
            break;
        }
        let a = fills[pick(seed, "fill a", n, 0, fills.len())];
        let b = fills[pick(seed, "fill b", n, 0, fills.len())];
        parts.push(splice(a, b, bar, n));
    }
    for kind in [PartKind::Break, PartKind::Bridge] {
        let with: Vec<&Part> = pool.iter().flat_map(|g| g.parts_of(kind)).collect();
        if !with.is_empty() {
            parts.push(with[pick(seed, "other", kind as i64, 0, with.len())].clone());
        }
    }
    Groove {
        id: format!("made/{}-{seed}", family.to_lowercase().replace(' ', "-")),
        name: format!("{family} {seed}"),
        genre: format!("{family}/Generated"),
        tags: vec!["generated".into()],
        tempo: lead.tempo,
        meter: lead.meter,
        swing: lead.swing,
        parts,
    }
}

/// The first half of one fill's last bar and the second half of another's.
fn splice(a: &Part, b: &Part, bar: i64, n: i64) -> Part {
    let mut strokes = Vec::new();
    for (part, half) in [(a, 0..bar / 2), (b, bar / 2..bar)] {
        let last = (part.bars as i64 - 1) * bar;
        strokes.extend(
            part.strokes
                .iter()
                .filter(|s| half.contains(&(s.at - last)))
                .map(|s| Stroke {
                    at: s.at - last,
                    ..*s
                }),
        );
    }
    sort(&mut strokes);
    Part {
        kind: PartKind::Fill,
        name: format!("Fill {}", n + 1),
        bars: 1,
        strokes,
    }
}
