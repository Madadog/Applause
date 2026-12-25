//! Two voices on one staff, where one will not do.
//!
//! Notes that start together and end together are a chord. Where they do not,
//! some have to be written stem up and some stem down, and which is the
//! question: the cheapest answer over the whole bar, where it costs to cut a
//! held note short, to cross the voices, and to leap.

/// A note's share of one bar, with what decides its voice.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub from: i64,
    pub to: i64,
    pub step: i16,
    /// The note's place in whatever list it came from.
    pub i: u32,
    /// In the lower voice.
    pub under: bool,
}

/// One way of having got this far.
#[derive(Clone)]
struct Path {
    cost: f32,
    /// Of the upper voice and the lower: where its last note ends, and how
    /// high it was.
    voice: [(i64, i16); 2],
    /// How many notes of each chord went to the upper voice.
    taken: Vec<u8>,
}

/// How many ways are kept in mind at once.
const KEPT: usize = 6;

/// Decide each note's voice, `spans` being in order of time and then from the
/// top down. Returns whether there are two.
pub(super) fn part(spans: &mut [Span]) -> bool {
    if fits(spans) {
        return false;
    }
    let beat = super::metre::WHOLE as f32 / 4.0;
    let mut paths = vec![Path {
        cost: 0.0,
        voice: [(i64::MIN, 42), (i64::MIN, 36)],
        taken: Vec::new(),
    }];
    let mut i = 0;
    while i < spans.len() {
        let from = spans[i].from;
        let n = spans[i..].partition_point(|s| s.from == from);
        let chord = &spans[i..i + n];
        let mut next: Vec<Path> = Vec::with_capacity(paths.len() * (n + 1));
        for p in &paths {
            for k in 0..=n {
                let mut q = p.clone();
                q.taken.push(k as u8);
                for (v, notes) in [&chord[..k], &chord[k..]].into_iter().enumerate() {
                    let held = p.voice[v];
                    if notes.is_empty() {
                        continue;
                    }
                    // One voice has one length, so the others are cut to it.
                    let end = notes.iter().map(|s| s.to).max().unwrap_or(from);
                    for s in notes {
                        q.cost += (end - s.to) as f32 / beat * 3.0;
                    }
                    if held.0 > from {
                        q.cost += 2.0 + (held.0 - from) as f32 / beat * 3.0;
                    }
                    let mid = (notes[0].step + notes[notes.len() - 1].step) / 2;
                    q.cost += (mid - held.1).abs() as f32 * 0.08;
                    let other = p.voice[1 - v];
                    let crosses = match v {
                        0 => other.1 >= notes[notes.len() - 1].step,
                        _ => other.1 <= notes[0].step,
                    };
                    if other.0 > from && crosses {
                        q.cost += 4.0;
                    }
                    q.voice[v] = (end, mid);
                }
                // A tune by itself is the upper voice's.
                if k == 0 {
                    q.cost += 0.4;
                }
                next.push(q);
            }
        }
        next.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        next.truncate(KEPT);
        paths = next;
        i += n;
    }
    let Some(best) = paths.first() else {
        return false;
    };
    let mut i = 0;
    for k in &best.taken {
        let from = spans[i].from;
        let n = spans[i..].partition_point(|s| s.from == from);
        for s in &mut spans[i + *k as usize..i + n] {
            s.under = true;
        }
        i += n;
    }
    // Everything went one way after all.
    let under = spans.iter().filter(|s| s.under).count();
    if under == 0 || under == spans.len() {
        spans.iter_mut().for_each(|s| s.under = false);
        return false;
    }
    true
}

/// Whether one voice will do: every chord ends together, before the next.
fn fits(spans: &[Span]) -> bool {
    spans.windows(2).all(|w| match w[0].from == w[1].from {
        true => w[0].to == w[1].to,
        false => w[0].to <= w[1].from,
    })
}
