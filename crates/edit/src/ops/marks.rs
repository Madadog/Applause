//! **Writing on notes**: words for a voice, ways of playing for a string.
//!
//! One short text to a note ([`Expression::mark`]), read by whichever
//! instrument plays it. Nothing here knows what any of it means.
//!
//! [`Expression::mark`]: applause_model::note::Expression::mark

use std::collections::BTreeMap;

use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::note::{Note, NoteCommand, MARK_MAX};
use applause_speech::ways;
use applause_time::MusicalTime;

use super::clips;
use super::notes::{all_in, Group};

/// The command that has `n` say `mark`, unless it does already.
fn set(g: &Group, n: &Note, mark: &str) -> Option<Command> {
    let mark = mark.trim();
    (n.expression.mark != mark).then(|| {
        NoteCommand::SetMark {
            track: g.track,
            clip: g.clip,
            note: n.id,
            mark: mark.to_string(),
        }
        .into()
    })
}

/// The same on every one of them; nothing at all rubs out what is there.
pub fn write(groups: &[Group], mark: &str) -> Vec<Command> {
    let each = groups
        .iter()
        .flat_map(|g| g.notes.iter().map(move |n| (g, n)));
    each.filter_map(|(g, n)| set(g, n, mark)).collect()
}

/// The words of a mark. Somebody may have put commas between them.
pub fn words(mark: &str) -> impl Iterator<Item = &str> {
    mark.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '+'))
        .filter(|w| !w.is_empty())
}

/// What of a mark is worth reading at a glance: not how a syllable is said or
/// sung, where the syllable itself is there as well.
pub fn glance(mark: &str) -> &str {
    let mark = match ways::split(mark) {
        ("", _) => mark,
        (syllable, _) => syllable,
    };
    match mark.split_once('[') {
        Some((word, _)) if !word.trim().is_empty() => word.trim_end(),
        _ => mark,
    }
}

/// What is written on a note made of two, one after the other: a word whose
/// syllables they were, or both, or the one if they say the same. What there is
/// no room for is left out.
pub fn joined(first: &str, then: &str) -> String {
    // How the first was sung is how the one note is.
    let (first, how) = ways::split(first);
    let both = put_together(first, ways::split(then).0);
    let with = beside(&both, how);
    match with.len() <= MARK_MAX {
        true => with,
        false => both,
    }
}

/// A syllable, and after it how it is sung.
fn beside(syllable: &str, how: &str) -> String {
    let between = if syllable.is_empty() || how.is_empty() {
        ""
    } else {
        " "
    };
    format!("{syllable}{between}{how}")
}

fn put_together(first: &str, then: &str) -> String {
    let said = |w: &str| words(first).any(|f| f == w);
    // A dash alone carries the vowel on, which one note does by itself.
    if words(then).all(|w| w == "-" || said(w)) {
        return first.to_string();
    }
    let both = match first.strip_suffix('-') {
        _ if first.is_empty() || first == "-" => then.to_string(),
        Some(syllable) => format!("{syllable}{then}"),
        None => format!("{first} {then}"),
    };
    match both.len() <= MARK_MAX {
        true => both,
        false => first.to_string(),
    }
}

/// Whether two words are the same way of playing: one of singing may have a
/// number after it that says how much.
fn is_same(a: &str, b: &str) -> bool {
    a == b || ways::is_way(a) && ways::bare(a) == ways::bare(b)
}

/// Whether every one of the notes has this word on it.
pub fn all_have(groups: &[Group], word: &str) -> bool {
    let mut notes = groups.iter().flat_map(|g| &g.notes).peekable();
    notes.peek().is_some() && notes.all(|n| words(&n.expression.mark).any(|w| is_same(w, word)))
}

/// Add a word to what is on the notes, or take it off them if they all have
/// it: one way of playing among several.
pub fn toggle(groups: &[Group], word: &str) -> Result<Vec<Command>, String> {
    let off = all_have(groups, word);
    let mut out = Vec::new();
    for g in groups {
        for n in &g.notes {
            let others = words(&n.expression.mark).filter(|w| !is_same(w, word));
            let mark: Vec<&str> = others.chain((!off).then_some(word)).collect();
            let mark = mark.join(" ");
            if mark.len() > MARK_MAX {
                return Err("there is no room for more on one of those notes".into());
            }
            out.extend(set(g, n, &mark));
        }
    }
    Ok(out)
}

/// The notes a line of words goes on, in the order they are sung: the selected
/// ones, or, where only one is, that one and all that follow it in its clip.
pub fn singing(doc: &Document, groups: &[Group]) -> Vec<Group> {
    if let [g] = groups {
        if let [first] = &g.notes[..] {
            let all = all_in(doc, g.track, g.clip);
            let after = |n: &Note| (n.start, n.id) >= (first.start, first.id);
            return all
                .map(|mut g| {
                    g.notes.retain(after);
                    g
                })
                .into_iter()
                .collect();
        }
    }
    groups.to_vec()
}

/// Every note of the clip the one selected note is in, if nothing is sung there yet.
/// The one written last is the one selected, so a line too long for what follows it is
/// for the whole tune.
pub fn from_the_top(doc: &Document, groups: &[Group]) -> Option<Vec<Group>> {
    let [g] = groups else { return None };
    let [_] = g.notes[..] else { return None };
    let all = all_in(doc, g.track, g.clip)?;
    let sung = |n: &Note| !ways::split(&n.expression.mark).0.is_empty();
    (!all.notes.iter().any(sung)).then(|| vec![all])
}

/// Every moment at which a track has notes beginning, in order. The notes of a
/// chord sing one syllable, and each track sings the whole line.
type Moments<'a> = BTreeMap<TrackId, BTreeMap<MusicalTime, Vec<(&'a Group, &'a Note)>>>;

fn moments<'a>(doc: &Document, groups: &'a [Group]) -> Moments<'a> {
    let mut out = Moments::new();
    for g in groups {
        let start = clips::find(doc, g.clip).map_or(MusicalTime::ZERO, |r| r.start);
        for n in &g.notes {
            let track = out.entry(g.track).or_default();
            track.entry(start + n.start).or_default().push((g, n));
        }
    }
    out
}

/// Put `marks` on the notes, one to each moment, and say how many were left
/// over. Notes past the last of them keep what they have, and each keeps how it
/// is sung unless its mark says that too.
pub fn share(doc: &Document, groups: &[Group], marks: &[String]) -> (Vec<Command>, usize) {
    let mut out = Vec::new();
    let mut left = 0;
    for track in moments(doc, groups).values() {
        left = left.max(marks.len().saturating_sub(track.len()));
        for (notes, mark) in track.values().zip(marks) {
            out.extend(notes.iter().filter_map(|(g, n)| {
                let how = ways::split(&n.expression.mark).1;
                let with = beside(mark, how);
                let keeps = ways::split(mark).1.is_empty() && with.len() <= MARK_MAX;
                set(g, n, if keeps { &with } else { mark })
            }));
        }
    }
    (out, left)
}

/// What is sung on the notes as one line, to be changed and put back: of the
/// first track that has anything.
pub fn line(doc: &Document, groups: &[Group]) -> String {
    let of = |track: &BTreeMap<_, Vec<(&Group, &Note)>>| {
        let marks = track.values().filter_map(|notes| {
            let mut marks = notes.iter().map(|(_, n)| ways::split(&n.expression.mark).0);
            marks.find(|m| !m.is_empty())
        });
        marks.collect::<Vec<_>>().join(" ")
    };
    let mut lines = moments(doc, groups).into_values().map(|t| of(&t));
    lines.find(|l| !l.is_empty()).unwrap_or_default()
}
