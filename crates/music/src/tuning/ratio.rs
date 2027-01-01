//! Intervals as ratios of whole numbers: two notes whose frequencies are as 3 to 2
//! are an exact fifth apart.

/// `n` to `d`, in its lowest terms.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Ratio {
    pub n: u32,
    pub d: u32,
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 {
        a.max(1)
    } else {
        common(b, a % b)
    }
}

impl Ratio {
    /// `None` of nothing, or to nothing.
    pub fn new(n: u32, d: u32) -> Option<Self> {
        if n == 0 || d == 0 {
            return None;
        }
        let c = common(n, d);
        Some(Self { n: n / c, d: d / c })
    }

    pub fn cents(self) -> f64 {
        1200.0 * (f64::from(self.n) / f64::from(self.d)).log2()
    }

    /// The same, `octaves` up or down.
    pub fn octaves(self, octaves: i32) -> Option<Self> {
        let by = 1u32.checked_shl(octaves.unsigned_abs()).filter(|b| *b > 0)?;
        match octaves >= 0 {
            true => Self::new(self.n.checked_mul(by)?, self.d),
            false => Self::new(self.n, self.d.checked_mul(by)?),
        }
    }
}

impl std::fmt::Display for Ratio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.n, self.d)
    }
}

fn odd(mut n: u32) -> u32 {
    while n.is_multiple_of(2) {
        n /= 2;
    }
    n
}

/// Every ratio from 1/1 up to the octave, the octave left out, with no odd number
/// in it above `limit`: 5 is the thirds, fourths, fifths and sixths of common
/// chords, 7 has the sevenths of the harmonic series too, and so on. Lowest first.
pub fn by_odd_limit(limit: u32) -> Vec<Ratio> {
    let mut out = Vec::new();
    for a in (1..=limit).step_by(2) {
        for b in (1..=limit).step_by(2) {
            // Brought between 1/1 and the octave.
            let (mut n, mut d) = (a, b);
            while n < d {
                n *= 2;
            }
            while n >= 2 * d {
                d *= 2;
            }
            if let Some(r) = Ratio::new(n, d).filter(|r| !out.contains(r)) {
                out.push(r);
            }
        }
    }
    out.sort_by(|a: &Ratio, b| a.cents().total_cmp(&b.cents()));
    out
}

/// The simplest ratio that an interval of `cents` is, if it is one to within half a
/// cent: no odd number in it above 15, up to four octaves either way.
pub fn name_of(cents: f64) -> Option<Ratio> {
    if !cents.is_finite() || cents.abs() > 4800.5 {
        return None;
    }
    let octaves = (cents / 1200.0).floor();
    let within = cents - octaves * 1200.0;
    let (octaves, near) = match within > 1199.5 {
        true => (octaves + 1.0, Ratio { n: 1, d: 1 }),
        false => {
            let all = by_odd_limit(15);
            let off = |r: &Ratio| (r.cents() - within).abs();
            let near = all.into_iter().filter(|r| off(r) <= 0.5);
            (octaves, near.min_by_key(|r| odd(r.n).max(odd(r.d)))?)
        }
    };
    near.octaves(octaves as i32)
}

/// An interval as somebody reads it: its ratio, or cents.
pub fn cents_said(cents: f64) -> String {
    match name_of(cents) {
        Some(r) => r.to_string(),
        None => format!("{cents:+.0}¢"),
    }
}

/// Intervals as they are typed, in cents above a note: `3/2`, `7` for the seventh
/// harmonic, `386.3` for cents, `4:5:6:7` for a chord on it, `-3/2` for down.
/// Several have spaces or commas between them.
pub fn chord(typed: &str) -> Result<Vec<f64>, String> {
    let mut out: Vec<f64> = Vec::new();
    for word in typed.split([' ', ',', ';', '\n']).filter(|w| !w.is_empty()) {
        let wrong = || format!("`{word}` is not a ratio: try 3/2, 7/4, or 4:5:6:7 for a chord");
        let (down, bare) = match word.strip_prefix('-') {
            Some(rest) => (-1.0, rest),
            None => (1.0, word),
        };
        let whole = |s: &str| s.parse::<u32>().ok().filter(|n| (1..=100_000).contains(n)).ok_or_else(wrong);
        if bare.contains(':') {
            let all: Result<Vec<u32>, String> = bare.split(':').map(whole).collect();
            let all = all?;
            for n in &all[1..] {
                out.push(down * Ratio::new(*n, all[0]).ok_or_else(wrong)?.cents());
            }
        } else if bare.contains('.') {
            let cents: f64 = bare.parse().map_err(|_| wrong())?;
            out.push(down * cents);
        } else {
            let (n, d) = bare.split_once('/').unwrap_or((bare, "1"));
            out.push(down * Ratio::new(whole(n)?, whole(d)?).ok_or_else(wrong)?.cents());
        }
    }
    if out.is_empty() {
        return Err("no ratio given: try 3/2, 7/4, or 4:5:6:7 for a chord".into());
    }
    if out.iter().any(|c| !c.is_finite() || c.abs() > 12_000.0) {
        return Err("that is further than ten octaves away".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(limit: u32) -> Vec<String> {
        by_odd_limit(limit).iter().map(|r| r.to_string()).collect()
    }

    #[test]
    fn the_ratios_up_to_a_limit() {
        assert_eq!(said(5), ["1/1", "6/5", "5/4", "4/3", "3/2", "8/5", "5/3"]);
        let seven = said(7);
        assert!(["8/7", "7/6", "7/5", "10/7", "12/7", "7/4"].iter().all(|r| seven.contains(&r.to_string())));
        assert!(!seven.contains(&"9/8".to_string()));
        assert_eq!(said(9).len(), 19);
    }

    #[test]
    fn an_interval_has_the_name_of_the_ratio_it_is() {
        for (n, d) in [(3, 2), (5, 4), (7, 4), (1, 1), (2, 1), (1, 2), (3, 1), (2, 3), (11, 8), (7, 8)] {
            let r = Ratio::new(n, d).unwrap();
            assert_eq!(name_of(r.cents()), Some(r));
            assert_eq!(name_of(f64::from(r.cents() as f32) + 0.01), Some(r));
        }
        assert_eq!(name_of(400.0), None, "a third of the keyboard is no exact one");
        assert_eq!(cents_said(400.0), "+400¢");
        assert_eq!(cents_said(-701.955), "2/3");
    }

    #[test]
    fn chords_are_typed_as_their_harmonics() {
        let c = chord("4:5:6:7").unwrap();
        let want = [386.314, 701.955, 968.826];
        assert!(c.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3) && c.len() == 3);
        assert_eq!(chord("3, 2/1").unwrap().len(), 2);
        assert!((chord("-3/2").unwrap()[0] + 701.955).abs() < 1e-3);
        assert_eq!(chord("50.5").unwrap(), [50.5]);
        for bad in ["", "x", "3/0", "4:", "0", "1/2/3"] {
            assert!(chord(bad).is_err(), "{bad}");
        }
    }
}
