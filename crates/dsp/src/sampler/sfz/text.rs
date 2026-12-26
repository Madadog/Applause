//! **The text of an SFZ file**, as a list of headers and of what is said under
//! each.
//!
//! The format is a plain one that grew: `<header>`s, and `opcode=value`s, any
//! number to a line. A value goes on to the next thing that looks like an
//! opcode, because a file's name may have spaces in it. `#include` puts another
//! file there, and `#define $NAME value` a value wherever its name is.
//!
//! It comes from anywhere, so all of it is bounded: how much text, how many
//! files, how deep they include each other.

/// The most text read, over all the files.
const MOST_TEXT: usize = 32 << 20;
/// The most files, and how deep.
const MOST_FILES: usize = 512;
const DEEPEST: usize = 16;

/// One thing said.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Header(String),
    Opcode(String, String),
}

/// Somewhere to read the text of an included file: by the name it is asked for.
pub type Fetch<'a> = dyn FnMut(&str) -> Option<String> + 'a;

struct Reader<'a> {
    fetch: &'a mut Fetch<'a>,
    /// Longest name first, so `$KEYS` is not `$KEY` and an S.
    defines: Vec<(String, String)>,
    text: usize,
    files: usize,
    notes: Vec<String>,
    said: Vec<Said>,
}

/// Everything `text` and what it includes say, and what was wrong with it.
pub fn read<'a>(text: &str, fetch: &'a mut Fetch<'a>) -> (Vec<Said>, Vec<String>) {
    let mut r = Reader {
        fetch,
        defines: Vec::new(),
        text: 0,
        files: 0,
        notes: Vec::new(),
        said: Vec::new(),
    };
    r.file(text, 0);
    (r.said, r.notes)
}

impl Reader<'_> {
    fn file(&mut self, text: &str, deep: usize) {
        self.text += text.len();
        self.files += 1;
        if self.text > MOST_TEXT || self.files > MOST_FILES {
            self.note("There is more text than one instrument could need; the rest was left out.");
            return;
        }
        let text = uncommented(text);
        for line in text.lines() {
            self.line(line, deep);
        }
    }

    fn note(&mut self, what: &str) {
        if self.notes.iter().all(|n| n != what) {
            self.notes.push(what.into());
        }
    }

    fn line(&mut self, line: &str, deep: usize) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("#include") {
            // Anything else on the line is not part of the name.
            let name = rest.trim().trim_start_matches('"');
            let name = self.fill(name.split('"').next().unwrap_or("").trim());
            if name.is_empty() {
                return;
            }
            if deep + 1 >= DEEPEST {
                self.note("Files that include each other too deeply were left out.");
                return;
            }
            match (self.files < MOST_FILES)
                .then(|| (self.fetch)(&name))
                .flatten()
            {
                Some(text) => self.file(&text, deep + 1),
                None => self.note(&format!("“{name}”, which it includes, could not be read.")),
            }
            return;
        }
        if let Some(rest) = line.strip_prefix("#define") {
            let mut words = rest.split_whitespace();
            if let (Some(name), Some(value)) = (words.next(), words.next()) {
                self.define(name, value);
            }
            // And what follows on the same line is as it would be on the next.
            let after = words.collect::<Vec<_>>().join(" ");
            if !after.is_empty() {
                self.line(&after, deep);
            }
            return;
        }
        self.plain(line);
    }

    fn define(&mut self, name: &str, value: &str) {
        if !name.starts_with('$') || name.len() < 2 || self.defines.len() >= 10_000 {
            return;
        }
        let value = self.fill(value);
        self.defines.retain(|d| d.0 != name);
        let long = |d: &(String, String)| d.0.len() < name.len();
        let at = self
            .defines
            .iter()
            .position(long)
            .unwrap_or(self.defines.len());
        self.defines.insert(at, (name.into(), value));
    }

    /// `text` with what was defined in the place of its names.
    fn fill(&self, text: &str) -> String {
        if !text.contains('$') {
            return text.into();
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            match self.defines.iter().find(|d| rest.starts_with(&d.0)) {
                Some((name, value)) => {
                    out.push_str(value);
                    rest = &rest[name.len()..];
                }
                None => {
                    out.push('$');
                    rest = &rest[1..];
                }
            }
            if out.len() > 4_096 {
                break;
            }
        }
        out.push_str(rest);
        out
    }

    /// A line of headers and opcodes.
    fn plain(&mut self, line: &str) {
        let mut rest = line;
        while !rest.is_empty() {
            if let Some(inner) = rest.strip_prefix('<') {
                let Some(end) = inner.find('>') else { return };
                let name = inner[..end].trim().to_lowercase();
                self.said.push(Said::Header(name));
                rest = inner[end + 1..].trim_start();
                continue;
            }
            let Some(at) = rest.find('=') else { return };
            // Words before the opcode are nothing: a stray one, or the end of a
            // comment.
            let name = rest[..at].split_whitespace().next_back().unwrap_or("");
            let after = &rest[at + 1..];
            let end = value_ends(after);
            let (name, value) = (self.fill(name), self.fill(after[..end].trim()));
            if !name.is_empty() && name.len() < 80 && !value.is_empty() {
                self.said.push(Said::Opcode(name.to_lowercase(), value));
            }
            rest = after[end..].trim_start();
        }
    }
}

/// Where the value that `text` begins with ends: at the next header, or before
/// the word of the next opcode.
fn value_ends(text: &str) -> usize {
    let mut word = None;
    for (at, c) in text.char_indices() {
        match c {
            '<' => return at,
            '=' => {
                if let Some(word) = word {
                    return word;
                }
            }
            c if c.is_whitespace() => word = None,
            c => {
                // The beginning of a word that could be an opcode's.
                let first = text[..at]
                    .chars()
                    .next_back()
                    .is_none_or(char::is_whitespace);
                if first && at > 0 && (c.is_ascii_alphabetic() || c == '$' || c == '_') {
                    word = Some(at);
                }
            }
        }
    }
    text.len()
}

/// `text` without its comments, line for line.
fn uncommented(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for line in text.lines() {
        let mut rest = line;
        loop {
            if inside {
                match rest.find("*/") {
                    Some(end) => {
                        inside = false;
                        rest = &rest[end + 2..];
                    }
                    None => break,
                }
                continue;
            }
            let (line_end, block) = (rest.find("//"), rest.find("/*"));
            match (line_end, block) {
                (Some(a), b) if b.is_none_or(|b| a < b) => {
                    out.push_str(&rest[..a]);
                    break;
                }
                (_, Some(b)) => {
                    out.push_str(&rest[..b]);
                    out.push(' ');
                    inside = true;
                    rest = &rest[b + 2..];
                }
                _ => {
                    out.push_str(rest);
                    break;
                }
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<Said> {
        read(text, &mut |_| None).0
    }

    fn op(name: &str, value: &str) -> Said {
        Said::Opcode(name.into(), value.into())
    }

    fn header(name: &str) -> Said {
        Said::Header(name.into())
    }

    #[test]
    fn a_line_says_any_number_of_things_and_names_have_spaces() {
        assert_eq!(
            all("<region> sample=My Piano/C 4.wav key=60 <region>sample=a.wav\nlokey=c#4 // or so\n"),
            [
                header("region"),
                op("sample", "My Piano/C 4.wav"),
                op("key", "60"),
                header("region"),
                op("sample", "a.wav"),
                op("lokey", "c#4"),
            ]
        );
        assert_eq!(all("a /* b=1\nc=2 */ d=3"), [op("d", "3")]);
        assert!(all("nothing here\n<unfinished\n=\n= =\n").is_empty());
    }

    #[test]
    fn what_is_defined_is_put_where_its_name_is_and_files_where_they_are_included() {
        let mut asked = Vec::new();
        let mut fetch = |name: &str| {
            asked.push(name.to_string());
            (name == "more/a.txt")
                .then(|| "<region> key=$KEY2 #\n#include \"more/a.txt\"".to_string())
        };
        let (said, notes) = read(
            "#define $KEY 6\n#define $KEY2 $KEY1\n#include \"more/a.txt\"\n#include \"gone.sfz\"\n",
            &mut fetch,
        );
        assert_eq!(said[..2], [header("region"), op("key", "61 #")]);
        assert_eq!(
            said.len(),
            2 * (DEEPEST - 1),
            "round and round, but not for ever"
        );
        assert_eq!(asked.last().unwrap(), "gone.sfz");
        assert_eq!(notes.len(), 2);
    }
}
