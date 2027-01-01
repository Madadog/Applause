//! Scala files: `.scl`, a scale, and `.kbm`, a keyboard mapping. Lines that begin
//! with `!` are remarks. What comes after the number on a line is one too.

use super::{Keys, Scale, Step, MOST_STEPS};

fn lines(text: &str) -> impl Iterator<Item = &str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines().map(str::trim).filter(|l| !l.starts_with('!'))
}

/// One step as it is written: cents if there is a point in it, and else a ratio or
/// a whole number.
pub(super) fn step(line: &str) -> Result<Step, String> {
    let wrong = || format!("`{line}` is not an interval: try 3/2, or 701.955 for cents");
    // A ratio may have spaces round its stroke.
    let joined = line.replace(" /", "/").replace("/ ", "/");
    let word = joined.split_whitespace().next().ok_or_else(wrong)?;
    if word.contains('.') {
        let cents: f64 = word.parse().map_err(|_| wrong())?;
        return Ok(Step::Cents(cents)).filter_fine(wrong);
    }
    let (n, d) = word.split_once('/').unwrap_or((word, "1"));
    match (n.parse::<u64>(), d.parse::<u64>()) {
        (Ok(n), Ok(d)) => Ok(Step::Ratio(n, d)).filter_fine(wrong),
        // Longer than a number can be kept whole: near enough, and then some.
        _ => match (n.parse::<f64>(), d.parse::<f64>()) {
            (Ok(n), Ok(d)) => Ok(Step::Cents(1200.0 * (n / d).log2())).filter_fine(wrong),
            _ => Err(wrong()),
        },
    }
}

trait Fine: Sized {
    fn filter_fine(self, or: impl Fn() -> String) -> Result<Step, String>;
}

impl Fine for Result<Step, String> {
    fn filter_fine(self, or: impl Fn() -> String) -> Result<Step, String> {
        self.and_then(|s| if s.is_fine() { Ok(s) } else { Err(or()) })
    }
}

impl Scale {
    /// Read a `.scl` file. `called` is its name if it does not say one.
    pub fn read(text: &str, called: &str) -> Result<Self, String> {
        let mut lines = lines(text);
        let name = lines.next().ok_or("there is nothing in the file")?;
        let many = lines.next().ok_or("it does not say how many steps there are")?;
        let many: usize = (many.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("`{many}` is not how many steps there are: this is not a Scala scale"))?;
        if many > MOST_STEPS {
            return Err(format!("a scale may have {MOST_STEPS} steps, this has {many}"));
        }
        let steps: Result<Vec<Step>, String> =
            lines.filter(|l| !l.is_empty()).take(many).map(step).collect();
        let steps = steps?;
        if steps.len() < many {
            return Err(format!("it says it has {many} steps, and {} are there", steps.len()));
        }
        let name = if name.is_empty() { called } else { name };
        let scale = Scale { name: name.to_string(), steps };
        scale.trouble().map_or(Ok(scale), Err)
    }

    /// As a `.scl` file.
    pub fn write(&self) -> String {
        let name = self.name.replace(['\n', '\r'], " ");
        // A name that begins as a remark does would be one.
        let name = name.trim().trim_start_matches('!');
        let mut out = format!("! Made by Applause\n!\n{name}\n {}\n!\n", self.steps.len());
        for s in &self.steps {
            out += &format!(" {}\n", s.written());
        }
        out
    }

    /// The steps as they are typed, one to a line or with commas between them.
    pub fn typed(name: &str, text: &str) -> Result<Self, String> {
        let each = text.split([',', ';', '\n']).map(str::trim).filter(|s| !s.is_empty());
        let steps: Result<Vec<Step>, String> = each.map(step).collect();
        let scale = Scale { name: name.to_string(), steps: steps? };
        scale.trouble().map_or(Ok(scale), Err)
    }
}

impl Keys {
    /// Read a `.kbm` file.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut lines = lines(text).filter(|l| !l.is_empty());
        let mut next = |what: &str| -> Result<f64, String> {
            let line = lines.next().ok_or_else(|| format!("the file ends before {what}"))?;
            let word = line.split_whitespace().next().unwrap_or_default();
            let n: f64 = word.parse().map_err(|_| format!("`{line}` is not {what}: this is not a keyboard mapping"))?;
            Ok(n)
        };
        let size = next("the size of the map")?;
        let first = next("the first key")?;
        let last = next("the last key")?;
        let root = next("the key of 1/1")?;
        let reference = next("the key that has the frequency")?;
        let hz = next("the frequency")?;
        let octave = next("the step that is the octave")?;
        if !(0.0..=MOST_STEPS as f64).contains(&size) || octave.abs() > MOST_STEPS as f64 {
            return Err("the map is too long".into());
        }
        let key = |k: f64, what: &str| match (0.0..=127.0).contains(&k) {
            true => Ok(k as u8),
            false => Err(format!("{what} is {k}, and keys are numbered 0 to 127")),
        };
        let size = size as usize;
        let map: Result<Vec<Option<i32>>, String> = lines
            .take(size)
            .map(|l| match l.split_whitespace().next() {
                Some("x" | "X") => Ok(None),
                Some(w) => w.parse().map(Some).map_err(|_| format!("`{l}` is not a step of the scale")),
                None => Ok(None),
            })
            .collect();
        let mut map = map?;
        // The ones at the end may be left off.
        map.resize(size, None);
        Ok(Keys {
            root: key(root, "the key of 1/1")?,
            reference: key(reference, "the key that has the frequency")?,
            hz,
            first: key(first, "the first key")?,
            last: key(last.min(127.0), "the last key")?,
            map,
            octave: if size == 0 { 0 } else { octave as i32 },
        })
    }

    /// As a `.kbm` file.
    pub fn write(&self, steps: usize) -> String {
        let octave = if self.octave == 0 { steps as i32 } else { self.octave };
        let mut out = format!(
            "! Made by Applause\n! Size of the map, 0 for one step a key\n{}\n\
             ! First and last key\n{}\n{}\n! The key of 1/1\n{}\n\
             ! The key that has the frequency\n{}\n! The frequency\n{:.6}\n\
             ! The step that is the octave\n{octave}\n! The map\n",
            self.map.len(),
            self.first,
            self.last,
            self.root,
            self.reference,
            self.hz,
        );
        for m in &self.map {
            out += &m.map_or("x\n".to_string(), |d| format!("{d}\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEANTONE: &str = "! meanquar.scl\n!\n1/4-comma meantone scale. Pietro Aaron's temperament (1523)\n 12\n!\n \
        76.04900\n 193.15686\n 310.26471\n 5/4\n 503.42157\n 579.47057\n 696.57843\n 25/16\n \
        889.73529\n 1006.84314\n 1082.89214\n 2/1\n";

    #[test]
    fn a_scale_is_read_as_scala_writes_it() {
        let s = Scale::read(MEANTONE, "x").unwrap();
        assert!(s.name.starts_with("1/4-comma"));
        assert_eq!((s.len(), s.steps[3]), (12, Step::Ratio(5, 4)));
        assert!((s.cents(12) - 1200.0).abs() < 1e-9 && (s.cents(7) - 696.57843).abs() < 1e-9);
        let again = Scale::read(&s.write(), "x").unwrap();
        assert_eq!(again, s);
    }

    #[test]
    fn what_people_put_on_the_lines_is_read_or_passed_over() {
        // A name left out, a whole number, a remark after the number, no newline at
        // the end, lines that end as Windows has them.
        let s = Scale::read("!\r\n\r\n4\r\n5/4 a third\r\n100.0 cents\r\n3/2\r\n2", "from the file").unwrap();
        assert_eq!(s.name, "from the file");
        assert_eq!(s.steps, [Step::Ratio(5, 4), Step::Cents(100.0), Step::Ratio(3, 2), Step::Ratio(2, 1)]);
        assert!(Scale::read("name\n3\n5/4\n2/1\n", "").unwrap_err().contains("2 are there"));
        assert!(Scale::read("name\nfive\n", "").is_err());
        assert!(Scale::read("", "").is_err());
        assert!(Scale::read("x\n1\n0/4\n", "").is_err());
        assert!(Scale::read("x\n1\n-5\n", "").is_err());
    }

    #[test]
    fn a_ratio_too_long_to_keep_is_kept_as_cents() {
        let s = step("36893488147419103232/18446744073709551616").unwrap();
        assert!((s.cents() - 1200.0).abs() < 1e-6, "{s:?}");
    }

    #[test]
    fn a_mapping_is_read_and_written() {
        let text = "! white.kbm\n12\n0\n127\n60\n69\n440.0\n7\n0\nx\n1\nx\n2\n3\nx\n4\nx\n5\nx\n6\n";
        let k = Keys::read(text).unwrap();
        assert_eq!((k.root, k.reference, k.hz, k.octave), (60, 69, 440.0, 7));
        assert_eq!(k.map[..3], [Some(0), None, Some(1)]);
        assert_eq!(Keys::read(&k.write(7)).unwrap(), k);
        // One step a key, which most of them are.
        let k = Keys::read("0\n0\n127\n60\n69\n432\n12\n").unwrap();
        assert!(k.map.is_empty());
        assert!(Keys::read("0\n0\n127\n").is_err());
        assert!(Keys::read("0\n0\n127\n200\n69\n440\n12\n").is_err());
    }

    #[test]
    fn steps_are_typed_on_lines_or_with_commas() {
        let s = Scale::typed("mine", "9/8, 5/4\n3/2 ; 2/1").unwrap();
        assert_eq!(s.len(), 4);
        assert!(Scale::typed("mine", "9/8, hello").is_err());
    }
}
