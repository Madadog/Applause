//! **A wave from a formula**: `sin(x) + 0.5 * sin(3 * x) * t`.
//!
//! What can be written:
//!
//! | | |
//! |---|---|
//! | `x` | how far round the cycle it is, 0 to 1 |
//! | `t` | how far through the table the frame is, 0 to 1 |
//! | `pi`, and any number | |
//! | `+ - * / % ^`, `< >`, brackets | a comparison is 1 where it holds and 0 where not |
//! | `sin cos tri saw square` | waves, one turn to each 1, −1 to 1 |
//! | `abs sqrt exp log floor round sign tanh frac` | |
//! | `min max mod` with two, `clamp` with three | |
//! | `noise(n)` | chance, −1 to 1, always the same for the same whole number |
//!
//! `sin(x)` is one turn of a sine over the cycle and `sin(3 * x)` its third
//! harmonic, with no π to remember.
//!
//! It is safe to give this anything: a formula has at most [`LONGEST`] letters
//! and brackets in brackets [`DEEPEST`] deep, it does as many sums for each
//! sample as it has things in it, and what cannot be worked out, such as one
//! over nothing, is 0.

use std::f32::consts::{PI, TAU};

/// The most letters.
pub const LONGEST: usize = 240;
/// The most brackets inside one another.
const DEEPEST: usize = 24;

/// What is wrong with a formula, and at which letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub at: usize,
    pub what: String,
}

#[derive(Clone, Copy, Debug)]
enum Do {
    Number(f32),
    X,
    T,
    One(fn(f32) -> f32),
    Two(fn(f32, f32) -> f32),
    Three(fn(f32, f32, f32) -> f32),
}

/// A formula that has been read, ready to be worked out.
#[derive(Clone, Debug)]
pub struct Formula {
    /// What to do, in order: each takes what it needs from the top of a pile
    /// and leaves one thing there.
    steps: Vec<Do>,
}

impl Formula {
    pub fn new(text: &str) -> Result<Self, Trouble> {
        let letters: Vec<char> = text.chars().collect();
        if letters.len() > LONGEST {
            return Err(Trouble {
                at: LONGEST,
                what: format!("longer than {LONGEST} letters"),
            });
        }
        let mut r = Reading {
            letters: &letters,
            at: 0,
            deep: 0,
            steps: Vec::new(),
        };
        r.compared()?;
        r.space();
        match r.letters.get(r.at) {
            None => Ok(Self { steps: r.steps }),
            Some(c) => Err(r.trouble(format!("did not expect “{c}”"))),
        }
    }

    pub fn at(&self, x: f32, t: f32) -> f32 {
        let mut pile = [0.0f32; LONGEST + 4];
        let mut top = 0;
        for step in &self.steps {
            let y = match *step {
                Do::Number(n) => n,
                Do::X => x,
                Do::T => t,
                Do::One(f) => {
                    top -= 1;
                    f(pile[top])
                }
                Do::Two(f) => {
                    top -= 2;
                    f(pile[top], pile[top + 1])
                }
                Do::Three(f) => {
                    top -= 3;
                    f(pile[top], pile[top + 1], pile[top + 2])
                }
            };
            pile[top] = if y.is_finite() { y } else { 0.0 };
            top += 1;
        }
        pile[0]
    }

    /// `n` samples of the cycle at `t`. One that goes over the top is made
    /// softer, and one that does not is left as it is.
    pub fn wave(&self, n: usize, t: f32) -> Vec<f32> {
        let mut wave: Vec<f32> = (0..n).map(|k| self.at(k as f32 / n as f32, t)).collect();
        super::waves::fit(&mut wave);
        wave
    }
}

struct Reading<'a> {
    letters: &'a [char],
    at: usize,
    deep: usize,
    steps: Vec<Do>,
}

type Read = Result<(), Trouble>;

impl Reading<'_> {
    fn trouble(&self, what: impl Into<String>) -> Trouble {
        Trouble {
            at: self.at,
            what: what.into(),
        }
    }

    fn space(&mut self) {
        while self.letters.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    /// Whether what comes next is one of `these`, which is then behind us.
    fn next(&mut self, these: &[char]) -> Option<char> {
        self.space();
        let c = *self.letters.get(self.at)?;
        these.contains(&c).then(|| {
            self.at += 1;
            c
        })
    }

    fn want(&mut self, c: char) -> Read {
        match self.next(&[c]) {
            Some(_) => Ok(()),
            None => Err(self.trouble(format!("expected “{c}”"))),
        }
    }

    fn compared(&mut self) -> Read {
        self.sum()?;
        while let Some(c) = self.next(&['<', '>']) {
            self.sum()?;
            self.steps.push(Do::Two(match c {
                '<' => |a, b| f32::from(u8::from(a < b)),
                _ => |a, b| f32::from(u8::from(a > b)),
            }));
        }
        Ok(())
    }

    fn sum(&mut self) -> Read {
        self.product()?;
        while let Some(c) = self.next(&['+', '-', '−']) {
            self.product()?;
            self.steps
                .push(Do::Two(if c == '+' { |a, b| a + b } else { |a, b| a - b }));
        }
        Ok(())
    }

    fn product(&mut self) -> Read {
        self.sign()?;
        while let Some(c) = self.next(&['*', '/', '%', '×', '÷']) {
            self.sign()?;
            self.steps.push(Do::Two(match c {
                '*' | '×' => |a, b| a * b,
                '%' => f32::rem_euclid,
                _ => |a, b| a / b,
            }));
        }
        Ok(())
    }

    fn sign(&mut self) -> Read {
        let mut less = false;
        while let Some(c) = self.next(&['-', '−', '+']) {
            less ^= c != '+';
        }
        self.power()?;
        if less {
            self.steps.push(Do::One(|x| -x));
        }
        Ok(())
    }

    fn power(&mut self) -> Read {
        self.thing()?;
        if self.next(&['^']).is_some() {
            // To the right first, and what is raised to may be under nought.
            self.inside(Self::sign)?;
            self.steps.push(Do::Two(f32::powf));
        }
        Ok(())
    }

    /// Something in something else, but not for ever.
    fn inside(&mut self, what: fn(&mut Self) -> Read) -> Read {
        if self.deep >= DEEPEST {
            return Err(self.trouble("too many brackets in one another"));
        }
        self.deep += 1;
        what(self)?;
        self.deep -= 1;
        Ok(())
    }

    fn thing(&mut self) -> Read {
        self.space();
        let Some(c) = self.letters.get(self.at).copied() else {
            return Err(self.trouble("it stops too soon"));
        };
        if c == '(' {
            self.at += 1;
            self.inside(Self::compared)?;
            return self.want(')');
        }
        if c.is_ascii_digit() || c == '.' {
            return self.number();
        }
        if c.is_ascii_alphabetic() {
            return self.word();
        }
        Err(self.trouble(format!("did not expect “{c}”")))
    }

    /// The letters from here that are `so`.
    fn run(&mut self, so: fn(&char) -> bool) -> String {
        let run: String = self.letters[self.at..]
            .iter()
            .take_while(|c| so(c))
            .collect();
        self.at += run.chars().count();
        run
    }

    fn number(&mut self) -> Read {
        let from = self.at;
        let run = self.run(|c| c.is_ascii_digit() || *c == '.');
        let number = run.parse().ok().filter(|n: &f32| n.is_finite());
        let Some(n) = number else {
            self.at = from;
            return Err(self.trouble(format!("“{run}” is no number")));
        };
        self.steps.push(Do::Number(n));
        Ok(())
    }

    fn word(&mut self) -> Read {
        let from = self.at;
        let word = self.run(|c| c.is_ascii_alphanumeric()).to_ascii_lowercase();
        let plain = match word.as_str() {
            "x" => Some(Do::X),
            "t" => Some(Do::T),
            "pi" => Some(Do::Number(PI)),
            _ => None,
        };
        if let Some(step) = plain {
            self.steps.push(step);
            return Ok(());
        }
        let Some((step, many)) = named(&word) else {
            self.at = from;
            return Err(self.trouble(format!("“{word}” is not known")));
        };
        self.want('(')?;
        for k in 0..many {
            if k > 0 {
                self.want(',')?;
            }
            self.inside(Self::compared)?;
        }
        self.want(')')?;
        self.steps.push(step);
        Ok(())
    }
}

/// How far on it is in its turn, 0 to 1.
fn part(x: f32) -> f32 {
    x - x.floor()
}

/// What is known by name, and how many things it wants.
fn named(word: &str) -> Option<(Do, usize)> {
    let one: fn(f32) -> f32 = match word {
        "sin" => |x| (TAU * part(x)).sin(),
        "cos" => |x| (TAU * part(x)).cos(),
        "tri" => |x| 1.0 - 4.0 * (part(x + 0.25) - 0.5).abs(),
        "saw" => |x| 1.0 - 2.0 * part(x),
        "square" => |x| if part(x) < 0.5 { 1.0 } else { -1.0 },
        "abs" => f32::abs,
        "sqrt" => |x| x.max(0.0).sqrt(),
        "exp" => f32::exp,
        "log" => f32::ln,
        "floor" => f32::floor,
        "round" => f32::round,
        "sign" => |x| f32::from(i8::from(x > 0.0) - i8::from(x < 0.0)),
        "tanh" => f32::tanh,
        "frac" => part,
        "noise" => |x| crate::synth::fast::chance(x.floor() as i32 as u32),
        _ => {
            return match word {
                "min" => Some((Do::Two(f32::min), 2)),
                "max" => Some((Do::Two(f32::max), 2)),
                "mod" => Some((Do::Two(f32::rem_euclid), 2)),
                "clamp" => Some((Do::Three(|x, a, b| x.max(a).min(b)), 3)),
                _ => None,
            }
        }
    };
    Some((Do::One(one), 1))
}

/// Some to begin with, by what they are.
pub const EXAMPLES: [(&str, &str); 8] = [
    ("Folding sine", "sin(0.25 * sin(x) * (1 + 7 * t))"),
    ("Pulse closing", "(x < 0.5 - 0.47 * t) * 2 - 1"),
    ("Sine pushed by its fifth", "sin(x + 0.4 * t * sin(5 * x))"),
    ("Formant going up", "sin((1 + 15 * t) * x) * (1 - x) ^ 2"),
    ("Steps", "round(sin(x) * (8 - 7 * t)) / (8 - 7 * t)"),
    ("Two saws parting", "0.5 * saw(x) + 0.5 * saw(x + t / 2)"),
    ("Drive", "tanh(sin(x) * (1 + 12 * t))"),
    ("Chance", "noise(x * (4 + 60 * t))"),
];
