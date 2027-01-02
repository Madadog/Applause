//! How far apart things stand along a line of music.
//!
//! A bar is a row of columns, one for every moment something is written at, and
//! every staff shares them, so that what sounds together stands together. A
//! column is a *rod*, as wide as its widest accidentals and heads. Between
//! columns are *springs*, longer for longer notes but not in proportion: a half
//! note gets a half again the room of a quarter, not twice.
//!
//! A bar is set either by its springs, stretched to fill a line, or against
//! the clock, each column as near as it can stand to the moment it sounds.

use super::metre::WHOLE;

/// All measurements are in staff spaces: the distance between two lines.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Col {
    /// From the start of the bar.
    pub at: i64,
    /// How far what stands there reaches to either side of it.
    pub left: f32,
    pub right: f32,
}

/// Clear space after a bar line, and before one.
pub const PAD: (f32, f32) = (0.9, 0.5);
/// Clear space between two columns however tight the line.
const GAP: f32 = 0.35;

/// The room a note of this length would like.
pub fn spring(ticks: i64) -> f32 {
    let doublings = (ticks.max(1) as f32 / (WHOLE / 16) as f32).log2();
    (2.1 * 1.42f32.powf(doublings)).clamp(1.5, 12.0)
}

/// Add one staff's columns to those of the staves before it.
pub fn merge(into: &mut Vec<Col>, cols: &[Col]) {
    if into.is_empty() {
        into.extend_from_slice(cols);
        return;
    }
    let mut i = 0;
    for c in cols {
        while i < into.len() && into[i].at < c.at {
            i += 1;
        }
        match into.get_mut(i).filter(|x| x.at == c.at) {
            Some(x) => {
                x.left = x.left.max(c.left);
                x.right = x.right.max(c.right);
            }
            None => into.insert(i, *c),
        }
    }
}

fn rods(cols: &[Col]) -> impl Iterator<Item = f32> + '_ {
    cols.windows(2).map(|w| w[0].right + w[1].left + GAP)
}

/// The narrowest a bar can be, its lead (clefs, signatures) included.
pub fn least(cols: &[Col], lead: f32) -> f32 {
    let ends = cols.first().map_or(0.0, |c| c.left) + cols.last().map_or(0.0, |c| c.right);
    lead + PAD.0 + ends + rods(cols).sum::<f32>() + PAD.1
}

/// The width a bar would like, from where things start in it: what lines are
/// broken by, before anything has been written out.
pub fn rough(starts: &[i64], len: i64) -> f32 {
    let ends = starts.iter().skip(1).copied().chain([len]);
    let springs: f32 = starts.iter().zip(ends).map(|(a, b)| spring(b - a)).sum();
    PAD.0 + PAD.1 + 0.6 + springs.max(4.0)
}

/// Where each column stands in a bar `width` wide. `clock` sets it against the
/// clock; otherwise by its springs.
pub fn set(cols: &[Col], len: i64, lead: f32, width: f32, clock: bool) -> Vec<f32> {
    if cols.is_empty() {
        return Vec::new();
    }
    let first = lead + PAD.0 + cols[0].left;
    let last = width - PAD.1 - cols[cols.len() - 1].right;
    let from = lead + PAD.0 + if clock { 0.0 } else { cols[0].left };
    let room = (width - from).max(0.0);
    let mut x: Vec<f32> = match clock {
        true => (cols.iter())
            .map(|c| from + c.at as f32 / len.max(1) as f32 * room)
            .collect(),
        false => {
            let ends = cols.iter().skip(1).map(|c| c.at).chain([len]);
            let want: Vec<f32> = (cols.iter().zip(ends))
                .map(|(c, e)| spring(e - c.at))
                .collect();
            let k = (room - PAD.1) / want.iter().sum::<f32>().max(0.1);
            let mut at = from;
            (want.iter())
                .map(|w| {
                    let x = at;
                    at += w * k;
                    x
                })
                .collect()
        }
    };
    let rods: Vec<f32> = rods(cols).collect();
    let tight: f32 = rods.iter().sum();
    if first + tight >= last {
        // No slack at all: share out what there is.
        let k = ((last - first) / tight.max(0.01)).clamp(0.0, 1.0);
        let mut at = first;
        x[0] = at;
        for (i, r) in rods.iter().enumerate() {
            at += r * k;
            x[i + 1] = at;
        }
        return x;
    }
    // Push right until nothing touches, then back from the bar line.
    x[0] = x[0].max(first);
    for (i, r) in rods.iter().enumerate() {
        x[i + 1] = x[i + 1].max(x[i] + r);
    }
    let end = x.len() - 1;
    x[end] = x[end].min(last);
    for (i, r) in rods.iter().enumerate().rev() {
        x[i] = x[i].min(x[i + 1] - r);
    }
    x
}

/// Break bars into lines no wider than `room`, given how wide each would like
/// to be. `head` is what the clef and signatures take at the start of a line.
pub fn lines(widths: &[f32], head: f32, room: f32) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut sum = head;
    for (i, w) in widths.iter().enumerate() {
        // A line may be pressed a little: better than a hole at its end. What takes
        // no room is part of what is before it.
        if i > from && *w > 0.0 && (sum + w) * 0.92 > room {
            out.push(from..i);
            from = i;
            sum = head;
        }
        sum += w;
    }
    if from < widths.len() {
        out.push(from..widths.len());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(at: i64, left: f32, right: f32) -> Col {
        Col { at, left, right }
    }

    #[test]
    fn a_longer_note_gets_more_room_but_not_twice_as_much() {
        let (q, h) = (spring(WHOLE / 4), spring(WHOLE / 2));
        assert!(h > q * 1.3 && h < q * 1.6);
    }

    #[test]
    fn nothing_touches_however_it_is_set() {
        let cols = [
            col(0, 0.1, 1.2),
            col(240, 1.4, 1.2),
            col(480, 2.0, 1.6),
            col(3000, 0.1, 1.2),
        ];
        for clock in [true, false] {
            for width in [12.0, 20.0, 60.0] {
                let x = set(&cols, WHOLE, 0.0, width, clock);
                for (i, w) in x.windows(2).enumerate() {
                    let rod = cols[i].right + cols[i + 1].left;
                    assert!(w[1] - w[0] >= rod, "{clock} {width}: {x:?}");
                }
                assert!(x[3] + cols[3].right <= width, "{clock} {width}: {x:?}");
            }
        }
    }

    #[test]
    fn with_room_to_spare_the_clock_is_kept() {
        let cols: Vec<Col> = (0..4).map(|i| col(i * WHOLE / 4, 0.0, 1.2)).collect();
        let x = set(&cols, WHOLE, 0.0, 100.0, true);
        for (i, x) in x.iter().enumerate() {
            let clock = i as f32 * 25.0;
            assert!((x - clock).abs() <= PAD.0 + 0.01, "{i}: {x}");
        }
    }

    #[test]
    fn lines_are_filled_and_every_bar_is_on_one() {
        let l = lines(&[10.0; 10], 5.0, 40.0);
        assert_eq!(l, [0..3, 3..6, 6..9, 9..10]);
        assert_eq!(lines(&[100.0, 10.0], 5.0, 40.0), [0..1, 1..2]);
    }
}
