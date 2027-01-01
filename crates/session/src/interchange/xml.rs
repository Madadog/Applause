//! As much of XML as a song needs: written in order, and read into a tree.

use std::fmt::Write;

/// Text being written, and the elements that are open.
pub struct Writer {
    out: String,
    open: Vec<&'static str>,
}

impl Writer {
    pub fn new() -> Self {
        let out = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n".into();
        Self { out, open: Vec::new() }
    }

    fn start(&mut self, name: &str, with: &[(&str, String)]) {
        let deep = self.open.len() * 2;
        let _ = write!(self.out, "{:deep$}<{name}", "");
        for (key, value) in with {
            let _ = write!(self.out, " {key}=\"{}\"", escaped(value));
        }
    }

    /// An element with nothing in it.
    pub fn leaf(&mut self, name: &str, with: &[(&str, String)]) {
        self.start(name, with);
        self.out.push_str("/>\n");
    }

    /// One with these words in it.
    pub fn words(&mut self, name: &str, words: &str) {
        self.start(name, &[]);
        let _ = writeln!(self.out, ">{}</{name}>", escaped(words));
    }

    /// One that is open until [`shut`](Self::shut).
    pub fn open(&mut self, name: &'static str, with: &[(&str, String)]) {
        self.start(name, with);
        self.out.push_str(">\n");
        self.open.push(name);
    }

    pub fn shut(&mut self) {
        let name = self.open.pop().expect("something is open");
        let deep = self.open.len() * 2;
        let _ = writeln!(self.out, "{:deep$}</{name}>", "");
    }

    pub fn done(self) -> String {
        debug_assert!(self.open.is_empty(), "left open: {:?}", self.open);
        self.out
    }
}

/// Without what would be read as something else, or is not allowed at all.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' | '\r' => {
                let _ = write!(out, "&#{};", c as u32);
            }
            c if c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

/// An element that was read. Words between elements are not kept: nothing in a song is
/// said that way.
#[derive(Debug, Default)]
pub struct Element {
    pub name: String,
    pub with: Vec<(String, String)>,
    pub children: Vec<Element>,
}

/// How deep elements may be in one another: far deeper than any song.
const DEEPEST: usize = 200;

impl Element {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.with.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// A number, if it is one.
    pub fn number(&self, key: &str) -> Option<f64> {
        let x: f64 = self.get(key)?.trim().parse().ok()?;
        x.is_finite().then_some(x)
    }

    pub fn is(&self, key: &str) -> Option<bool> {
        match self.get(key)?.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The root of `text`.
    pub fn read(text: &str) -> Result<Element, String> {
        let mut rest = text.trim_start_matches('\u{feff}');
        // What is open, the outermost first. The first of them holds the root.
        let mut open = vec![Element::default()];
        loop {
            let Some(at) = rest.find('<') else {
                break;
            };
            rest = &rest[at..];
            if let Some(body) = rest.strip_prefix("<!--") {
                rest = after(body, "-->")?;
            } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
                rest = after(body, "]]>")?;
            } else if rest.starts_with("<?") || rest.starts_with("<!") {
                rest = after(rest, ">")?;
            } else if let Some(body) = rest.strip_prefix("</") {
                let name = body.split('>').next().unwrap_or_default().trim();
                let done = open.pop().filter(|e| e.name == local(name));
                let (Some(done), Some(parent)) = (done, open.last_mut()) else {
                    return Err(format!("</{name}> closes nothing"));
                };
                parent.children.push(done);
                rest = after(body, ">")?;
            } else {
                let (element, closed, left) = tag(&rest[1..])?;
                rest = left;
                match closed {
                    true => open.last_mut().expect("the outermost").children.push(element),
                    false if open.len() < DEEPEST => open.push(element),
                    false => return Err("it is too deep".into()),
                }
            }
        }
        match (open.len(), open.pop().and_then(|mut all| all.children.pop())) {
            (1, Some(root)) => Ok(root),
            _ => Err("it ends in the middle".into()),
        }
    }
}

fn after<'a>(text: &'a str, what: &str) -> Result<&'a str, String> {
    let at = text.find(what).ok_or("it ends in the middle")?;
    Ok(&text[at + what.len()..])
}

/// A name without the namespace it is from.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// What is after a `<`: the element, whether it is closed already, and what follows it.
fn tag(text: &str) -> Result<(Element, bool, &str), String> {
    let ends = |c: char| c.is_whitespace() || c == '>' || c == '/' || c == '=';
    let word = |text: &str| text.find(ends).unwrap_or(text.len());
    let (name, mut rest) = text.split_at(word(text));
    let mut out = Element { name: local(name).into(), ..Element::default() };
    loop {
        rest = rest.trim_start();
        if let Some(left) = rest.strip_prefix("/>") {
            return Ok((out, true, left));
        }
        if let Some(left) = rest.strip_prefix('>') {
            return Ok((out, false, left));
        }
        let (key, left) = rest.split_at(word(rest));
        let left = left.trim_start().strip_prefix('=').map(str::trim_start);
        let quoted = left.and_then(|l| Some((l, l.chars().next().filter(|c| "\"'".contains(*c))?)));
        let (Some((left, quote)), false) = (quoted, key.is_empty()) else {
            return Err(format!("<{name}> cannot be read"));
        };
        let end = left[1..].find(quote).ok_or("it ends in the middle")?;
        out.with.push((local(key).into(), plain(&left[1..=end])));
        rest = &left[end + 2..];
    }
}

/// With what stands for a character as that character.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e < 12);
        let is = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            code => {
                let code = code.strip_prefix('#')?;
                let number = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => code.parse(),
                };
                char::from_u32(number.ok()?)
            }
        });
        match (is, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_back() {
        let name = "Ol' \"Bass\" <& Drüms>\n2";
        let mut w = Writer::new();
        w.open("Project", &[("version", "1.0".into())]);
        w.open("Track", &[("name", name.into())]);
        w.leaf("Channel", &[("solo", "true".into()), ("x", "0.25".into())]);
        w.shut();
        w.words("Title", "a & b");
        w.shut();
        let root = Element::read(&w.done()).unwrap();
        assert_eq!((root.name.as_str(), root.children.len()), ("Project", 2));
        let track = root.child("Track").unwrap();
        assert_eq!(track.get("name"), Some(name));
        let channel = track.child("Channel").unwrap();
        assert_eq!((channel.is("solo"), channel.number("x")), (Some(true), Some(0.25)));
        assert_eq!(channel.number("none"), None);
    }

    #[test]
    fn others_write_it_in_other_ways() {
        let text = "\u{feff}<?xml version='1.0'?>\n<!DOCTYPE x>\n<!-- a <b> -->\n<d:P a = '1'\n  \
                    b='x&#xe9;&apos;&unknown;'><![CDATA[<no>]]>words<Q/></d:P >";
        let root = Element::read(text).unwrap();
        assert_eq!((root.get("a"), root.get("b")), (Some("1"), Some("xé'&unknown;")));
        assert_eq!(root.children[0].name, "Q");
    }

    #[test]
    fn what_is_broken_is_said_to_be() {
        for text in ["", "no", "<a>", "<a", "<a b>", "<a b='>", "<a></b>", "</a>", "<a><b></a>"] {
            assert!(Element::read(text).is_err(), "{text}");
        }
        assert!(Element::read(&"<a>".repeat(100_000)).is_err());
    }
}
