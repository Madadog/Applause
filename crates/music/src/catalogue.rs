//! One list of everything there is to choose from.
//!
//! Grooves, bass lines, comping styles and rhythm sections are different
//! things to play and the same thing to look for: a name, a genre, some words.
//! A browser shows [`search`]'s answer and, when something is picked, asks the
//! module its [`Kind`] names for the id.

use crate::{bass, comp, grooves, section};
use std::sync::OnceLock;

/// What an entry is, and so where its id is good.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Kind {
    /// [`grooves::find`]
    Groove,
    /// [`bass::find`]
    Bass,
    /// [`comp::find`]
    Comp,
    /// [`section::find`]
    Section,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Groove, Kind::Bass, Kind::Comp, Kind::Section];

    pub const fn name(self) -> &'static str {
        match self {
            Kind::Groove => "Drums",
            Kind::Bass => "Bass",
            Kind::Comp => "Chords",
            Kind::Section => "Rhythm section",
        }
    }
}

/// Something that can be chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    pub id: &'static str,
    pub name: &'static str,
    /// "Rock/Punk".
    pub genre: &'static str,
    pub tags: Vec<&'static str>,
    /// The tempos it is for, where it has an opinion.
    pub tempo: Option<(u16, u16)>,
    /// The name and everything else, as [`plain`] text, for searching.
    words: (String, String),
}

impl Entry {
    /// The broad end of the genre.
    pub fn family(&self) -> &'static str {
        self.genre.split('/').next().unwrap_or(self.genre)
    }
}

/// Lower case, words kept apart and everything that is not a letter or a digit
/// left out of them: "Two-beat" is "twobeat" and "R&B" is "rb", however
/// somebody types them.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c.is_whitespace() || c == '/' {
            out.push(' ');
        }
    }
    out
}

/// Everything, kind by kind, in the order the library has it. Made the first
/// time it is asked for.
pub fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let entry = |kind, id, name, genre, tags: Vec<&'static str>, tempo| {
            let rest = format!("{genre} {id} {}", tags.join(" "));
            Entry {
                kind,
                id,
                name,
                genre,
                words: (plain(name), plain(&rest)),
                tags,
                tempo,
            }
        };
        let grooves = grooves::library().iter().map(|g| {
            let tags = g.tags.iter().map(String::as_str).collect();
            entry(Kind::Groove, &g.id, &g.name, &g.genre, tags, Some(g.tempo))
        });
        let players = |kind, list: &'static [crate::player::Preset]| {
            list.iter()
                .map(move |p| entry(kind, p.id, p.name, p.genre, p.tags().collect(), None))
        };
        let sections = section::sections().iter().map(|s| {
            let tempo = Some(s.groove().tempo);
            entry(
                Kind::Section,
                s.id,
                s.name,
                s.genre,
                s.tags().collect(),
                tempo,
            )
        });
        grooves
            .chain(players(Kind::Bass, bass::presets()))
            .chain(players(Kind::Comp, comp::presets()))
            .chain(sections)
            .collect()
    })
}

/// What has every word of `text` in its name, genre, tags or id; the ones with
/// more of them in the name come first, and first of all whatever is called
/// exactly that. No text finds everything.
pub fn search(kind: Option<Kind>, text: &str) -> Vec<&'static Entry> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(plain)
        .filter(|w| !w.is_empty())
        .collect();
    let whole = plain(text.trim());
    let mut found: Vec<(usize, &Entry)> = entries()
        .iter()
        .filter(|e| kind.is_none_or(|k| e.kind == k))
        .filter_map(|e| {
            // Called exactly that, then that and more, then something else.
            let mut elsewhere = (e.words.0 != whole) as usize;
            for w in &words {
                if !e.words.0.contains(w.as_str()) {
                    if !e.words.1.contains(w.as_str()) {
                        return None;
                    }
                    elsewhere += 1;
                }
            }
            Some((elsewhere, e))
        })
        .collect();
    found.sort_by_key(|(elsewhere, _)| *elsewhere);
    found.into_iter().map(|(_, e)| e).collect()
}

/// The families of genres there is something of a kind in, in library order:
/// what a browser's first column shows.
pub fn families(kind: Option<Kind>) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for e in entries()
        .iter()
        .filter(|e| kind.is_none_or(|k| e.kind == k))
    {
        if !out.contains(&e.family()) {
            out.push(e.family());
        }
    }
    out
}

/// Everything of a kind in one family, or in one genre of it ("Rock/Punk").
pub fn in_genre(kind: Option<Kind>, genre: &str) -> Vec<&'static Entry> {
    let mine =
        |e: &&Entry| kind.is_none_or(|k| e.kind == k) && (e.genre == genre || e.family() == genre);
    entries().iter().filter(mine).collect()
}
