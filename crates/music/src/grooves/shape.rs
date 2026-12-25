//! The knobs every groove has.
//!
//! All of them work on the written strokes, in this order: which strokes there
//! are (density, ghosts, kick variation, substitutions), then how loud, then
//! where: swing, pocket, and last of all human error. Nothing here is random
//! from one call to the next; see the `dice` module.

use super::{Groove, Stroke};
use crate::dice::{roll, wobble};
use crate::drums::{Family, Piece};
use crate::param::{Knobs, ParamSpec, Params, OFF_ON};
use crate::pattern::{Pattern, PatternNote};
use applause_time::{MusicalTime, PPQN};

pub const SWING: ParamSpec = ParamSpec::dial(
    "swing",
    "Swing",
    (50.0, 75.0),
    50.0,
    "Where the second of each pair of notes falls: 50 is straight, 67 a triplet, 75 a dotted note.",
);
pub const HUMANISE: ParamSpec = ParamSpec::dial(
    "humanise",
    "Humanise",
    (0.0, 1.0),
    0.0,
    "Small errors of timing and touch, the same ones every time for one seed.",
);
pub const SEED: ParamSpec = ParamSpec::count(
    "seed",
    "Seed",
    (0, 999),
    1,
    "Which of the many possible answers the other knobs give.",
);
pub const ACCENT: ParamSpec = ParamSpec::dial(
    "accent",
    "Accents",
    (0.0, 2.0),
    1.0,
    "How far loud and soft notes are apart: 0 is all the same, 1 as written.",
);
pub const TIME: ParamSpec = ParamSpec::choice(
    "time",
    "Time",
    &["Half-time", "As written", "Double-time"],
    1,
    "Moves the backbeat to half or twice as often; the cymbals keep their own pace.",
);
pub const FILL_EVERY: ParamSpec = ParamSpec::choice(
    "fill_every",
    "Fill every",
    &["Never", "2 bars", "4 bars", "8 bars", "16 bars"],
    2,
    "How often an arrangement puts a fill in.",
);

/// What the hats can be swapped for.
pub const HATS: &[&str] = &[
    "As written",
    "Closed hats",
    "Ride",
    "Ride bell",
    "Open off-beats",
    "Shaker",
    "Tambourine",
    "Pedal hat",
    "Floor tom",
    "None",
];

/// What the snare can be swapped for.
pub const SNARES: &[&str] = &["As written", "Side stick", "Clap", "Snare and clap"];

/// Every knob, resting where it changes nothing. For one groove's own resting
/// places (its swing) ask [`Groove::knobs`].
pub const SPECS: &[ParamSpec] = &[
    SWING,
    ParamSpec::dial(
        "density",
        "Density",
        (-1.0, 1.0),
        0.0,
        "Left takes strokes away, ghost notes first; right fills in between.",
    ),
    ParamSpec::dial(
        "ghosts",
        "Ghost notes",
        (-1.0, 1.0),
        0.0,
        "Left fades the ghost notes out; right adds quiet snare strokes around the backbeat.",
    ),
    ParamSpec::dial(
        "kick",
        "Kick variation",
        (0.0, 1.0),
        0.0,
        "Moves, drops and adds kicks, differently in each bar. The downbeat stays.",
    ),
    ParamSpec::choice(
        "hats",
        "Hats",
        HATS,
        0,
        "Plays the timekeeping on something else.",
    ),
    ParamSpec::choice(
        "snare",
        "Snare",
        SNARES,
        0,
        "Plays the backbeat on something else.",
    ),
    TIME,
    ParamSpec::dial(
        "pocket",
        "Pocket",
        (-1.0, 1.0),
        0.0,
        "Left pushes the snare and hats ahead of the kick; right lays them back.",
    ),
    ACCENT,
    HUMANISE,
    FILL_EVERY,
    ParamSpec::choice(
        "crash",
        "Crash after fills",
        OFF_ON,
        1,
        "Marks the bar after a fill, and the start of a section.",
    ),
    ParamSpec::dial(
        "variety",
        "Variety",
        (0.0, 1.0),
        0.5,
        "How readily an arrangement plays the variation in place of the main beat.",
    ),
    SEED,
];

impl Groove {
    /// The knobs, resting where this groove has them.
    pub fn knobs(&self) -> Vec<ParamSpec> {
        SPECS
            .iter()
            .map(|s| match s.id {
                "swing" => s.with_default(self.swing.amount),
                _ => *s,
            })
            .collect()
    }

    pub(crate) fn read(&self, params: &Params) -> Knobs {
        Knobs::new(&self.knobs(), params)
    }

    /// Everything the knobs do to strokes laid out from bar 0, and the result
    /// as notes. `len` is in ticks.
    pub(crate) fn shaped(
        &self,
        name: (String, MusicalTime),
        mut strokes: Vec<Stroke>,
        knobs: &Knobs,
    ) -> Pattern {
        let (name, len) = name;
        let seed = knobs.seed();
        let step = self.step();
        kick_variation(&mut strokes, knobs.get("kick"), seed, step, self);
        ghosts(&mut strokes, knobs.get("ghosts"), seed, step, self);
        density(&mut strokes, knobs.get("density"), seed, step, self);
        hats(&mut strokes, knobs.count("hats"));
        snares(&mut strokes, knobs.count("snare"));
        accents(&mut strokes, knobs.get("accent"));

        let swing = knobs.get("swing");
        let turned = swing - self.swing.amount;
        let pocket = knobs.get("pocket");
        let human = knobs.get("humanise");
        let notes = strokes
            .iter()
            .map(|s| {
                let amount = match s.swing {
                    Some(own) => (own as f32 + turned).clamp(50.0, 75.0),
                    None => swing,
                };
                let mut at = self.swing.warp(s.at, self.meter, amount) + s.nudge as i64;
                let end = self.swing.warp(s.at + s.len as i64, self.meter, amount) + s.nudge as i64;
                let length = (end - at).max(30);
                let pitch = s.piece.gm();
                // 45 ticks is about 12 ms at 120: the snare sits on the far
                // side of the beat and the hats half way there.
                at += (pocket
                    * match s.piece.family() {
                        Family::Snare => 60.0,
                        Family::Kick => 0.0,
                        _ => 28.0,
                    }) as i64;
                at += (wobble(seed, "late", s.at, pitch as i64) * human * 45.0) as i64;
                let touch = wobble(seed, "touch", s.at, pitch as i64) * human * 0.18;
                PatternNote {
                    at: MusicalTime(at.clamp(0, (len.0 - 1).max(0))),
                    len: MusicalTime(length),
                    pitch,
                    velocity: (s.velocity + touch).clamp(0.05, 1.0),
                }
            })
            .collect();
        tidy(Pattern::new(name, self.meter, len, notes))
    }
}

/// One drum cannot be struck twice at once, and a note that runs into the next
/// one of its pitch is a nuisance in an editor.
pub(crate) fn tidy(mut pattern: Pattern) -> Pattern {
    let end = pattern.len.0;
    let mut kept: Vec<PatternNote> = Vec::with_capacity(pattern.notes.len());
    // Where the last note of each pitch went.
    let mut last = [usize::MAX; 128];
    for n in pattern.notes.drain(..) {
        let seen = &mut last[n.pitch.min(127) as usize];
        if let Some(before) = kept.get_mut(*seen) {
            if n.at.0 - before.at.0 < 12 {
                before.velocity = before.velocity.max(n.velocity);
                before.len = before.len.max(n.len);
                continue;
            }
            before.len.0 = before.len.0.min(n.at.0 - before.at.0);
        }
        *seen = kept.len();
        kept.push(n);
    }
    for n in &mut kept {
        n.len.0 = n.len.0.min(end - n.at.0).max(1);
    }
    pattern.notes = kept;
    pattern
}

/// How easily a stroke could be done without, `0.0..1.0`. Grace and ghost
/// notes go first, then what falls between the eighths, then the off-beats;
/// beats themselves and the backbeat are never offered.
fn expendable(s: &Stroke, seed: u64, g: &Groove) -> Option<f32> {
    let bar = g.bar();
    let beat = super::beat(g.meter);
    let step = g.step();
    let in_beat = s.at.rem_euclid(beat);
    let jitter = roll(seed, "thin", s.at, s.piece.gm() as i64) * 0.2;
    if s.is_ghost() || in_beat % step != 0 {
        return Some(0.02 + jitter);
    }
    if in_beat == 0 {
        // A run of toms or kicks on every beat can thin; hats on the beat,
        // the backbeat and the downbeat cannot.
        let first = s.at.rem_euclid(bar) == 0;
        return match s.piece.family() {
            Family::Toms | Family::Percussion if !first => Some(0.78 + jitter),
            _ => None,
        };
    }
    let loud = if s.velocity > 0.9 { 0.12 } else { 0.0 };
    let half = beat / 2;
    let rank = if step == PPQN / 4 && in_beat % half != 0 {
        0.25
    } else {
        0.55
    };
    Some(rank + loud + jitter)
}

fn density(strokes: &mut Vec<Stroke>, amount: f32, seed: u64, step: i64, g: &Groove) {
    if amount < -0.001 {
        strokes.retain(|s| expendable(s, seed, g).is_none_or(|e| e > -amount));
        return;
    }
    if amount <= 0.001 {
        return;
    }
    let Some(keeper) = timekeeper(strokes) else {
        return;
    };
    let taken = Taken::new(strokes, step);
    let like = of(strokes, keeper).next().copied();
    let kept: Vec<i64> = of(strokes, keeper).map(|s| s.at).collect();
    let spacing = kept
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d >= step)
        .min()
        .unwrap_or(step);
    let reach = (spacing / step).max(1);
    let hands = bit(Piece::Kick) | bit(Piece::Snare) | bit(Piece::Clap);
    let mut more = Vec::new();
    for (i, at) in taken.steps() {
        // An open hat would be choked by a stroke on the step or two after it.
        let open = (0..2).any(|n| taken.has(i - n, bit(Piece::HatOpen)));
        // The timekeeper doubles up only where it was already keeping time.
        let running = (-reach..=reach).any(|n| taken.has(i + n, bit(keeper)));
        let free = !taken.has(i, bit(keeper));
        if running && free && !open && roll(seed, "more", at, 1) < amount * 0.85 {
            more.push(Stroke {
                at,
                len: step as i32,
                piece: keeper,
                velocity: 0.42 + 0.1 * roll(seed, "soft", at, 1),
                swing: like.and_then(|s| s.swing),
                nudge: like.map_or(0, |s| s.nudge),
            });
        }
        // A pick-up kick: the step before one that is there.
        let lead = taken.has(i + 1, bit(Piece::Kick)) && !taken.has(i, hands);
        if lead && roll(seed, "pickup", at, 2) < amount * 0.35 {
            more.push(plain(at, step, Piece::Kick, 0.6));
        }
    }
    strokes.append(&mut more);
    sort(strokes);
}

fn plain(at: i64, len: i64, piece: Piece, velocity: f32) -> Stroke {
    Stroke {
        at,
        len: len as i32,
        piece,
        velocity,
        swing: None,
        nudge: 0,
    }
}

const fn bit(p: Piece) -> u64 {
    1 << p as u64
}

/// The drums of some families, a bit each.
fn bits(families: &[Family]) -> u64 {
    let of_them = Piece::ALL.iter().filter(|p| families.contains(&p.family()));
    of_them.fold(0, |all, p| all | bit(*p))
}

/// What is struck at each step, a bit to a drum: so that "is there a kick
/// beside this?" does not go through every stroke to find out.
struct Taken {
    step: i64,
    cells: Vec<u64>,
}

impl Taken {
    fn new(strokes: &[Stroke], step: i64) -> Self {
        Self::of(strokes, step, |_| true)
    }

    fn of(strokes: &[Stroke], step: i64, want: impl Fn(&Stroke) -> bool) -> Self {
        let last = strokes.iter().map(|s| s.at).max().unwrap_or(0);
        let mut cells = vec![0; ((last + step / 2) / step + 1) as usize];
        for s in strokes.iter().filter(|s| want(s)) {
            cells[((s.at + step / 2) / step) as usize] |= bit(s.piece);
        }
        Self { step, cells }
    }

    /// Whether any of these drums is struck at step `i`; none is, outside.
    fn has(&self, i: i64, drums: u64) -> bool {
        usize::try_from(i).is_ok_and(|i| self.cells.get(i).is_some_and(|c| c & drums != 0))
    }

    /// Every step up to the last stroke, with its position.
    fn steps(&self) -> impl Iterator<Item = (i64, i64)> {
        let step = self.step;
        (0..self.cells.len() as i64).map(move |i| (i, i * step))
    }
}

fn ghosts(strokes: &mut Vec<Stroke>, amount: f32, seed: u64, step: i64, g: &Groove) {
    if amount < 0.0 {
        for s in strokes.iter_mut().filter(|s| s.is_ghost()) {
            s.velocity *= 1.0 + amount;
        }
        strokes.retain(|s| s.velocity > 0.06);
        return;
    }
    if amount <= 0.001 {
        return;
    }
    let taken = Taken::new(strokes, step);
    let loud = Taken::of(strokes, step, |s| !s.is_ghost());
    let busy = bits(&[Family::Kick, Family::Snare, Family::Toms]);
    let beat = super::beat(g.meter);
    let mut more = Vec::new();
    for (i, at) in taken.steps() {
        if at % beat == 0 || taken.has(i, busy) {
            continue;
        }
        // Just before a backbeat, just after it, or three steps on.
        let snare = bit(Piece::Snare);
        let beside = [1, -1, -3].iter().any(|n| loud.has(i + n, snare));
        let chance = if beside { 0.8 } else { 0.25 };
        if roll(seed, "ghost", at, 0) < amount * chance {
            let soft = 0.2 + 0.12 * roll(seed, "ghost soft", at, 0);
            more.push(plain(at, step, Piece::Snare, soft));
        }
    }
    strokes.append(&mut more);
    sort(strokes);
}

fn kick_variation(strokes: &mut Vec<Stroke>, amount: f32, seed: u64, step: i64, g: &Groove) {
    if amount <= 0.001 {
        return;
    }
    let bar = g.bar();
    let taken = Taken::new(strokes, step);
    let backbeat = Taken::of(strokes, step, |s| !s.is_ghost());
    let snares = bits(&[Family::Snare]);
    strokes.retain(|s| {
        s.piece != Piece::Kick
            || s.at.rem_euclid(bar) == 0
            || roll(seed, "drop", s.at, 0) >= amount * 0.3
    });
    let kick = bit(Piece::Kick);
    for (i, at) in taken.steps() {
        let on_beat = at % super::beat(g.meter) == 0;
        if on_beat || taken.has(i, kick) || backbeat.has(i, snares) {
            continue;
        }
        // Just after or before a kick that was there is where a drummer's foot
        // would go; elsewhere, less often.
        let beside = [-2, -1, 1, 2].iter().any(|n| taken.has(i + n, kick));
        let chance = if beside { 0.3 } else { 0.08 };
        if roll(seed, "kick", at, 0) < amount * chance {
            strokes.push(plain(at, step, Piece::Kick, 0.68));
        }
    }
    sort(strokes);
}

fn is_timekeeping(p: Piece) -> bool {
    matches!(
        p,
        Piece::HatClosed | Piece::HatOpen | Piece::Ride | Piece::RideAlt | Piece::RideBell
    )
}

fn hats(strokes: &mut Vec<Stroke>, choice: i64) {
    if choice <= 0 {
        return;
    }
    let to = |s: &Stroke| -> Option<Piece> {
        Some(match HATS[choice as usize] {
            "Closed hats" => match s.piece {
                Piece::HatOpen => Piece::HatOpen,
                _ => Piece::HatClosed,
            },
            "Ride" => Piece::Ride,
            "Ride bell" => {
                // The bell on the beats and the bow between them.
                if s.at % PPQN == 0 {
                    Piece::RideBell
                } else {
                    Piece::Ride
                }
            }
            "Open off-beats" => {
                let off = s.at.rem_euclid(PPQN);
                if off == PPQN / 2 || off == PPQN * 2 / 3 {
                    Piece::HatOpen
                } else {
                    Piece::HatClosed
                }
            }
            "Shaker" => Piece::Shaker,
            "Tambourine" => Piece::Tambourine,
            "Pedal hat" => Piece::HatPedal,
            "Floor tom" => Piece::TomFloorLow,
            _ => return None,
        })
    };
    strokes.retain_mut(|s| {
        if !is_timekeeping(s.piece) {
            return true;
        }
        match to(s) {
            Some(p) => {
                s.piece = p;
                true
            }
            None => false,
        }
    });
    sort(strokes);
}

fn snares(strokes: &mut Vec<Stroke>, choice: i64) {
    if choice <= 0 {
        return;
    }
    let is_snare = |p: Piece| {
        matches!(
            p,
            Piece::Snare | Piece::SnareAlt | Piece::Clap | Piece::SideStick
        )
    };
    let mut more = Vec::new();
    strokes.retain_mut(|s| {
        if !is_snare(s.piece) {
            return true;
        }
        match SNARES[choice as usize] {
            "Side stick" => s.piece = Piece::SideStick,
            // Nobody claps a ghost note.
            "Clap" if s.is_ghost() => return false,
            "Clap" => s.piece = Piece::Clap,
            _ => {
                if !s.is_ghost() {
                    more.push(Stroke {
                        piece: Piece::Clap,
                        velocity: s.velocity * 0.85,
                        ..*s
                    });
                }
                s.piece = Piece::Snare;
            }
        }
        true
    });
    strokes.append(&mut more);
    sort(strokes);
}

fn accents(strokes: &mut [Stroke], amount: f32) {
    if (amount - 1.0).abs() < 0.001 {
        return;
    }
    for s in strokes {
        s.velocity = (0.7 + (s.velocity - 0.7) * amount).clamp(0.08, 1.0);
    }
}

/// The drum that says where the time is: whichever cymbal or shaker is struck
/// most often.
pub(crate) fn timekeeper(strokes: &[Stroke]) -> Option<Piece> {
    let mut struck = [0usize; 64];
    for s in strokes {
        struck[s.piece as usize] += 1;
    }
    let mut best: Option<(usize, Piece)> = None;
    for &p in Piece::ALL {
        let keeps = match p.family() {
            Family::Hats | Family::Cymbals => true,
            Family::Percussion => matches!(
                p,
                Piece::Shaker | Piece::Maracas | Piece::Cabasa | Piece::Tambourine
            ),
            _ => false,
        };
        let n = struck[p as usize];
        if keeps && n > best.map_or(0, |(m, _)| m) {
            best = Some((n, p));
        }
    }
    best.map(|(_, p)| p)
}

pub(crate) fn of(strokes: &[Stroke], piece: Piece) -> impl Iterator<Item = &Stroke> {
    strokes.iter().filter(move |s| s.piece == piece)
}

pub(crate) fn sort(strokes: &mut [Stroke]) {
    strokes.sort_by_key(|s| (s.at, s.piece));
}
