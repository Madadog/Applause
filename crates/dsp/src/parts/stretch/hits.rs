//! **Where something is struck** in a recording that is all there to be looked
//! at.
//!
//! A hit is a moment from which some part of the spectrum is louder than it has
//! been for the last thirty milliseconds. That long, because the pulses of a low
//! voice are as sudden as a drum and a hundredth of a second apart: against the
//! moment before each of them is a hit, against the last thirty milliseconds only
//! the first. In bands, because a hat under a chord is nothing to the loudness of
//! the whole and everything to the loudness over 6 kHz.
//!
//! What is hardly louder than what was there is a hit if it *stays* louder, and if the
//! sound does not go up and down as much all the time: noise does not do the first, and a
//! tremolo does the second.
//!
//! Then, to the sample: where in the few milliseconds about there what did not follow
//! from the sound before (`foretold`) has made two fifths of its
//! climb. That is a fraction of a millisecond before what one would point at, which is
//! the right side to be off on for whoever wants to cut there.

use super::foretold::Foretold;
use super::hands;
use super::pair::{Bins, Lens};

/// The window that is looked through, at 48 kHz, and how many looks to a window.
const WINDOW: usize = 512;
const LOOKS: usize = 8;
/// Bands, as bins of that window: 94 Hz each at the bottom and a third of an octave
/// further up.
const EDGES: [usize; 23] = [
    0, 1, 2, 3, 4, 5, 6, 8, 10, 13, 16, 20, 25, 32, 40, 51, 64, 81, 102, 128, 161, 203, 257,
];
const BANDS: usize = EDGES.len() - 1;
/// Where the four parts of the spectrum meet, each of which can be struck alone.
const PARTS: [f32; 3] = [350.0, 1600.0, 6000.0];
/// How long ago what it is compared with was, in seconds: from this…
const RECENT: f32 = 0.004;
/// …to this.
const LONG_AGO: f32 = 0.032;
/// By how many dB, on average over the bands of a part, it has to be louder.
const RISE: f32 = 5.0;
/// A little hit has to be louder by this much…
const LITTLE: f32 = 1.7;
/// …and by so many times what nine looks of ten do not come to, in so many seconds before and
/// after it…
const ABOVE: f32 = 3.0;
const ABOUT: f32 = 0.4;
/// …and, on average over so many seconds, by this much still.
const LASTS: f32 = 0.016;
const STILL: f32 = 1.0;
/// One band counts for this many at most.
const MOST: f32 = 18.0;
/// Nor is anything a hit that is this far under the loudest there is.
const FAINT: f32 = -55.0;
/// Two hits in one part are at least this far apart, in seconds.
const APART: f32 = 0.040;
/// What is struck in several parts this close together is one hit.
const TOGETHER: f32 = 0.018;
/// Nor is the beginning a hit, or the end, or anything this close to them or to the hit before,
/// in samples at 48 kHz.
const MARGIN: f32 = 300.0;

/// The places in `sides`, in samples, at which something is struck, in order.
pub fn find(sides: &[&[f32]], rate: f32) -> Vec<usize> {
    let long = sides.iter().map(|s| s.len()).max().unwrap_or(0);
    found(hands::there_are(long, rate), sides, rate)
}

/// [`find`], with so many cores at work.
pub(super) fn found(hands: usize, sides: &[&[f32]], rate: f32) -> Vec<usize> {
    let long = sides.iter().map(|s| s.len()).max().unwrap_or(0);
    let scale = super::scale(rate);
    let n = (WINDOW as f32 * scale) as usize;
    let hop = n / LOOKS;
    if long < 2 * n {
        return Vec::new();
    }
    let looks = long / hop + 1;
    let levels = levels(hands, sides, n, hop, looks);
    let loudest = levels.iter().flatten().fold(0.0f32, |m, &e| m.max(e));
    if loudest <= 0.0 {
        return Vec::new();
    }
    let marks = marks(&levels, loudest, rate, hop);
    let near = (TOGETHER * rate / hop as f32) as usize;
    let margin = (MARGIN * scale) as usize;
    // What is seen in several parts at nearly the same time is looked for once.
    let mut abouts: Vec<[usize; 2]> = Vec::new();
    let mut next = 0;
    while let Some(&first) = marks.get(next) {
        next = marks.partition_point(|&u| u <= first + near);
        abouts.push([first * hop, marks[next - 1] * hop]);
    }
    let fine = (rate / 48_000.0).max(0.25);
    let mut askers: Vec<Foretold> = (0..hands).map(|_| Foretold::default()).collect();
    let places = hands::each(&mut askers, abouts, |foretold, about| {
        exactly(foretold, sides, about, fine)
    });
    let mut hits: Vec<usize> = Vec::new();
    for at in places {
        let inside = at > margin && at + margin < long;
        if inside && hits.last().is_none_or(|&h| at > h + margin) {
            hits.push(at);
        }
    }
    hits
}

/// How loud each band is at each look.
fn levels(hands: usize, sides: &[&[f32]], n: usize, hop: usize, looks: usize) -> Vec<[f32; BANDS]> {
    let some = looks.div_ceil(hands);
    let parts: Vec<_> = (0..hands)
        .map(|i| (i * some).min(looks)..((i + 1) * some).min(looks))
        .collect();
    let parts = hands::each(&mut vec![Lens::new(n); hands], parts, |lens, looks| {
        let window = lens.window.clone();
        let mut bins = Bins::default();
        let mut power = vec![0.0; n / 2 + 1];
        let look = |u: usize| -> [f32; BANDS] {
            power.fill(0.0);
            for pair in sides.chunks(2) {
                lens.look(pair, (u * hop) as i64, &window, &mut bins);
                lens.power(&bins, &mut power);
            }
            std::array::from_fn(|b| {
                let end = EDGES[b + 1].min(power.len());
                power[EDGES[b].min(end)..end].iter().sum()
            })
        };
        looks.map(look).collect::<Vec<_>>()
    });
    parts.concat()
}

/// The looks at which some part has become louder, in order.
fn marks(levels: &[[f32; BANDS]], loudest: f32, rate: f32, hop: usize) -> Vec<usize> {
    let floor = loudest * 1e-7;
    let db: Vec<[f32; BANDS]> = levels
        .iter()
        .map(|e| e.map(|e| 10.0 * (e + floor).log10()))
        .collect();
    let looks = |seconds: f32| (seconds * rate / hop as f32) as usize;
    let (from, to) = (looks(RECENT).max(1), looks(LONG_AGO));
    let part_of = |b: usize| {
        let middle = (EDGES[b] + EDGES[b + 1]) as f32 / 2.0 * rate / (hop * LOOKS) as f32;
        PARTS.iter().filter(|&&p| middle >= p).count()
    };
    let part: [usize; BANDS] = std::array::from_fn(part_of);
    // The loudest each band was lately. What the recording begins with was there before.
    let before = |u: usize| -> [f32; BANDS] {
        let end = (u + 1).saturating_sub(from).max(from).min(db.len());
        let since = &db[(u + 1).saturating_sub(to).min(end - 1)..end];
        (since.iter()).fold([f32::MIN; BANDS], |m, d| {
            std::array::from_fn(|b| m[b].max(d[b]))
        })
    };
    // As loud as it would be heard to be, about.
    let weight = |u: usize, b: usize| {
        let share = levels[u][b] / loudest;
        if share > 1e-6 {
            share.sqrt().sqrt()
        } else {
            0.0
        }
    };
    // Whether a part is still louder a little later than it was before.
    let stays = |u: usize, p: usize| {
        let before = before(u);
        let then = &db[u..(u + looks(LASTS).max(1)).min(db.len())];
        let (mut sum, mut all) = (0.0, 0.02);
        for b in (0..BANDS).filter(|&b| part[b] == p) {
            let mean = then.iter().map(|d| d[b]).sum::<f32>() / then.len() as f32;
            sum += weight(u, b) * (mean - before[b]).min(MOST);
            all += weight(u, b);
        }
        sum / all >= STILL
    };

    let mut found: [Vec<(f32, usize)>; PARTS.len() + 1] = Default::default();
    let mut rises: [Vec<f32>; PARTS.len() + 1] = Default::default();
    for u in 0..db.len() {
        let mut sums = [[0.0f32; 3]; PARTS.len() + 1];
        let before = before(u);
        for b in 0..BANDS {
            let weight = weight(u, b);
            let sum = &mut sums[part[b]];
            sum[0] += weight * (db[u][b] - before[b]).clamp(0.0, MOST);
            sum[1] += weight;
            sum[2] += levels[u][b];
        }
        let each = found.iter_mut().zip(&mut rises).zip(sums);
        for ((found, rises), [rise, weight, power]) in each {
            let rise = rise / (weight + 0.02);
            rises.push(rise);
            if rise >= LITTLE && 10.0 * (power / loudest + 1e-12).log10() > FAINT {
                found.push((rise, u));
            }
        }
    }
    let apart = looks(APART);
    let mut marks = Vec::new();
    for (p, (mut found, rises)) in found.into_iter().zip(&rises).enumerate() {
        let usual = usual(rises, looks(ABOUT));
        found.retain(|&(rise, u)| rise >= RISE || rise >= ABOVE * usual(u) && stays(u, p));
        // The greatest first, and nothing else near it.
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut taken = vec![false; db.len()];
        for (_, u) in found {
            if !taken[u] {
                marks.push(u);
                let end = (u + apart).min(taken.len());
                taken[(u + 1).saturating_sub(apart)..end].fill(true);
            }
        }
    }
    marks.sort_unstable();
    marks
}

/// What nine tenths of `rises` do not come to, `about` so many looks before and after one.
fn usual(rises: &[f32], about: usize) -> impl Fn(usize) -> f32 {
    let cell = (about / 4).max(1);
    let of = |c: usize| {
        let near = (c * cell).saturating_sub(about)..((c + 1) * cell + about).min(rises.len());
        let mut near = rises[near].to_vec();
        let nine = near.len() * 9 / 10;
        *near.select_nth_unstable_by(nine, f32::total_cmp).1
    };
    let all: Vec<f32> = (0..rises.len().div_ceil(cell)).map(of).collect();
    move |u| all[u / cell]
}

/// The sample from which it rises, for a hit that was seen at the first of `about` and up to
/// the second. `fine` is how many samples there are for one at 48 kHz.
fn exactly(foretold: &mut Foretold, sides: &[&[f32]], about: [usize; 2], fine: f32) -> usize {
    let [near, last] = about;
    let of = |samples: f32| (samples * fine).round() as usize;
    let (short, long) = (of(24.0).max(2), of(200.0));
    let from = near.saturating_sub(of(460.0));
    let to = last + of(180.0);
    let mut moved: Vec<f32> = vec![0.0; to - from];
    if !foretold.surprise(sides, from, fine, &mut moved) {
        // Too little before it to tell anything by. What moves counts more than where it is,
        // so that a click on a bass is seen.
        for side in sides {
            let at = |i: usize| side.get(i).copied().unwrap_or(0.0);
            for (k, m) in moved.iter_mut().enumerate() {
                let (i, x) = (from + k, at(from + k));
                let was = if i > 0 { at(i - 1) } else { x };
                *m += (x - was).abs() + 0.02 * x.abs();
            }
        }
    }
    // The mean of each half millisecond, by where that begins.
    let mut sum = 0.0f64;
    let sums: Vec<f64> = std::iter::once(0.0)
        .chain(moved.iter().map(|m| {
            sum += f64::from(m * m);
            sum
        }))
        .collect();
    let loud: Vec<f32> = (0..=moved.len() - short)
        .map(|t| ((sums[t + short] - sums[t]) / short as f64) as f32)
        .collect();
    let floor = loud.iter().fold(0.0f32, |m, &l| m.max(l)) * 1e-4 + 1e-30;
    let first = (long + short + of(10.0)).min(near - from);
    let climb = |t: usize| {
        let end = (t + 1).saturating_sub(short).max(1);
        let before = loud[end.saturating_sub(long)..end]
            .iter()
            .fold(0.0f32, |m, &l| m.max(l));
        ((loud[t] + floor) / (before + floor)).ln()
    };
    let climbs: Vec<f32> = (first..loud.len()).map(climb).collect();
    // Back down from the top of the greatest: there may be lesser ones before it, such as the
    // pulses of a bass.
    let higher = |m: usize, t: usize| if climbs[t] > climbs[m] { t } else { m };
    let top = (0..climbs.len()).fold(0, higher);
    let under = climbs[..top].iter().rposition(|&c| c <= 0.4 * climbs[top]);
    from + first + under.map_or(0, |t| t + 1)
}
