//! Scales to begin with: equal divisions of any number, and the few that are asked
//! for by name. Everything else there is a Scala file of.

use super::{Scale, Step};

/// A scale by its name, and a line on it.
pub struct Preset {
    /// What a verb is given for it.
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    steps: &'static str,
}

impl Preset {
    pub fn scale(&self) -> Scale {
        Scale::typed(self.name, self.steps).unwrap_or_else(|_| equal(12, Step::Ratio(2, 1)))
    }
}

/// `n` equal steps to `of`, which is mostly the octave.
pub fn equal(n: u32, of: Step) -> Scale {
    let n = n.max(1);
    let each = of.cents() / f64::from(n);
    let steps = (1..n).map(|k| Step::Cents(each * f64::from(k))).chain([of]).collect();
    let name = match of {
        Step::Ratio(2, 1) => format!("{n} equal steps to the octave"),
        of => format!("{n} equal steps to {}", of.written()),
    };
    Scale { name, steps }
}

/// The scales that have names.
pub fn library() -> &'static [Preset] {
    &[
        Preset {
            id: "just",
            name: "Just, 5-limit",
            about: "Thirds and fifths of C, F and G major are exact",
            steps: "16/15, 9/8, 6/5, 5/4, 4/3, 45/32, 3/2, 8/5, 5/3, 9/5, 15/8, 2/1",
        },
        Preset {
            id: "centaur",
            name: "Centaur, 7-limit",
            about: "Kraig Grady's twelve notes with the seventh harmonic in them",
            steps: "21/20, 9/8, 7/6, 5/4, 4/3, 7/5, 3/2, 14/9, 5/3, 7/4, 15/8, 2/1",
        },
        Preset {
            id: "pythagorean",
            name: "Pythagorean",
            about: "Every fifth but one is exact, and the thirds are wide",
            steps: "2187/2048, 9/8, 32/27, 81/64, 4/3, 729/512, 3/2, 6561/4096, 27/16, 16/9, 243/128, 2/1",
        },
        Preset {
            id: "meantone",
            name: "Quarter-comma meantone",
            about: "Exact major thirds in the keys near C; the Renaissance's",
            steps: "76.049, 193.15686, 310.26471, 5/4, 503.42157, 579.47057, 696.57843, 25/16, \
                    889.73529, 1006.84314, 1082.89214, 2/1",
        },
        Preset {
            id: "werckmeister",
            name: "Werckmeister III",
            about: "Every key can be played, and each has a colour of its own",
            steps: "90.225, 192.18, 294.135, 390.225, 498.045, 588.27, 696.09, 792.18, 888.27, \
                    996.09, 1092.18, 2/1",
        },
        Preset {
            id: "kirnberger",
            name: "Kirnberger III",
            about: "An exact third on C, and every key can be played",
            steps: "90.225, 193.157, 294.135, 5/4, 498.045, 590.224, 696.578, 792.18, 889.735, \
                    996.09, 1088.269, 2/1",
        },
        Preset {
            id: "vallotti",
            name: "Vallotti",
            about: "The gentlest of the old ones: purer near C, never rough",
            steps: "94.135, 196.09, 298.045, 392.18, 501.955, 592.18, 698.045, 796.09, 894.135, \
                    1000.0, 1090.225, 2/1",
        },
        Preset {
            id: "young",
            name: "Well-Tuned Piano",
            about: "La Monte Young's: fifths and sevenths, and no thirds",
            steps: "567/512, 9/8, 147/128, 21/16, 1323/1024, 189/128, 3/2, 49/32, 7/4, 441/256, \
                    63/32, 2/1",
        },
        Preset {
            id: "harmonics-8",
            name: "Harmonics 8 to 16",
            about: "Eight notes: one octave of the harmonic series",
            steps: "9/8, 10/8, 11/8, 12/8, 13/8, 14/8, 15/8, 2/1",
        },
        Preset {
            id: "harmonics-16",
            name: "Harmonics 16 to 32",
            about: "Sixteen notes: the octave of the harmonic series above that",
            steps: "17/16, 18/16, 19/16, 20/16, 21/16, 22/16, 23/16, 24/16, 25/16, 26/16, 27/16, \
                    28/16, 29/16, 30/16, 31/16, 2/1",
        },
        Preset {
            id: "partch",
            name: "Partch, 43 notes",
            about: "Harry Partch's ratios up to 11",
            steps: "81/80, 33/32, 21/20, 16/15, 12/11, 11/10, 10/9, 9/8, 8/7, 7/6, 32/27, 6/5, \
                    11/9, 5/4, 14/11, 9/7, 21/16, 4/3, 27/20, 11/8, 7/5, 10/7, 16/11, 40/27, 3/2, \
                    32/21, 14/9, 11/7, 8/5, 18/11, 5/3, 27/16, 12/7, 7/4, 16/9, 9/5, 20/11, 11/6, \
                    15/8, 40/21, 64/33, 160/81, 2/1",
        },
        Preset {
            id: "bohlen-pierce",
            name: "Bohlen-Pierce",
            about: "Thirteen equal steps to 3/1, and no octave",
            steps: "146.304231, 292.608462, 438.912693, 585.216923, 731.521154, 877.825385, \
                    1024.129616, 1170.433847, 1316.738078, 1463.042309, 1609.346539, 1755.65077, 3/1",
        },
        Preset {
            id: "alpha",
            name: "Carlos Alpha",
            about: "Steps of 78 cents, and no octave: near exact thirds and fifths",
            steps: "77.965",
        },
        Preset {
            id: "beta",
            name: "Carlos Beta",
            about: "Steps of 64 cents, and no octave",
            steps: "63.833",
        },
        Preset {
            id: "gamma",
            name: "Carlos Gamma",
            about: "Steps of 35 cents, and no octave: thirds and fifths all but exact",
            steps: "35.099",
        },
    ]
}

/// A scale as it is asked for: the name or the id of one of the [`library`], or
/// equal steps, `31` or `31 edo`, and `13 ed3` for steps of something else.
pub fn named(typed: &str) -> Option<Scale> {
    let t = typed.trim().to_lowercase();
    if let Some(p) = library().iter().find(|p| p.id == t || p.name.to_lowercase() == t) {
        return Some(p.scale());
    }
    let digits = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let n: u32 = t[..digits].parse().ok().filter(|n| (1..=super::MOST_STEPS as u32).contains(n))?;
    let of = match t[digits..].trim_start_matches([' ', '-']) {
        "" | "edo" | "equal" | "tet" | "ed2" | "et" => Step::Ratio(2, 1),
        rest => {
            let of = super::scala::step(rest.strip_prefix("ed")?).ok()?;
            Some(of).filter(|of| of.cents() > 0.0)?
        }
    };
    Some(equal(n, of))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuning::Tuning;

    #[test]
    fn every_scale_there_is_can_be_played_and_goes_up() {
        for p in library() {
            let s = Scale::typed(p.name, p.steps).unwrap_or_else(|why| panic!("{}: {why}", p.id));
            let t = Tuning::new(s);
            assert_eq!(t.trouble(), None, "{}", p.id);
            let n = t.scale.len() as i32;
            // Young's F# is under his F.
            let up = |d| t.scale.cents(d) < t.scale.cents(d + 1);
            assert!(p.id == "young" || (0..n).all(up), "{} goes up", p.id);
        }
        assert_eq!(library().iter().find(|p| p.id == "partch").unwrap().scale().len(), 43);
    }

    /// The old temperaments are fifths, each narrowed or not: a slip in one number
    /// of a list would be a fifth that is neither.
    #[test]
    fn the_temperaments_are_rounds_of_fifths() {
        for (id, allowed) in [
            ("werckmeister", &[701.955, 696.09][..]),
            ("vallotti", &[701.955, 698.045]),
            ("meantone", &[696.578, 737.637]),
            ("pythagorean", &[701.955, 678.495]),
            ("kirnberger", &[701.955, 696.578, 700.0]),
        ] {
            let s = named(id).unwrap();
            for d in 0..12 {
                let fifth = s.cents(d + 7) - s.cents(d);
                let near = allowed.iter().map(|a| (a - fifth).abs()).fold(f64::MAX, f64::min);
                assert!(near < 0.06, "{id}: the fifth on {d} is {fifth}");
            }
        }
    }

    #[test]
    fn equal_steps_are_asked_for_by_their_number() {
        for (typed, n, period) in [("31", 31, 1200.0), ("19 edo", 19, 1200.0), ("13ed3", 13, 1901.955)] {
            let s = named(typed).unwrap();
            assert_eq!(s.len(), n);
            assert!((s.period() - period).abs() < 1e-3);
        }
        assert!(named("just").is_some() && named("Carlos Alpha").is_some());
        for bad in ["", "0", "x", "5000", "12 apples"] {
            assert!(named(bad).is_none(), "{bad}");
        }
    }
}
