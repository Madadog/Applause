//! **The words as they are sung**: each line of them and when it comes, for
//! whoever sings them from a screen.
//!
//! The lines are the notepad's, under the names of the song's sections or under a
//! place, as the chord sheet reads them ([`crate::chart`]); a chorus that is
//! written once comes as often as it is sung. When a line comes is a place at its
//! beginning, "bar 9 beat 3: Down by the river". Those without one share out the
//! time there is between their neighbours.

use applause_model::document::Document;
use applause_time::MusicalTime;

use crate::actions::edit::place;
use crate::chart::{self, Spoken};
use crate::ops::sections::{self, Section};

#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    /// Nothing, for a section in which nobody sings.
    pub text: String,
    pub at: MusicalTime,
    pub end: MusicalTime,
    /// Whether that is written, and not only shared out.
    pub set: bool,
    /// The name of the section it is the first line of.
    pub part: Option<String>,
    /// Which section that is, and from when to when.
    pub section: usize,
    pub within: (MusicalTime, MusicalTime),
    /// The byte its line begins at in the notepad.
    from: usize,
    /// How much later it is sung than it is written.
    later: MusicalTime,
}

/// The lines, in the order they are sung.
pub fn of(doc: &Document, spoken: &[Spoken]) -> Vec<Line> {
    let all = parts(doc, spoken);
    let mut words = chart::words(doc, &all, spoken);
    // Words alone, and nothing that says what is where: from the beginning.
    if words.iter().all(Vec::is_empty) && spoken.is_empty() && doc.markers.is_empty() {
        if let Some(first) = words.first_mut() {
            let mut from = 0;
            for text in doc.words.split('\n') {
                first.push(chart::Word { text: text.trim().into(), from, ..Default::default() });
                from += text.len() + 1;
            }
        }
    }
    let mut out: Vec<Line> = Vec::new();
    for (section, (s, words)) in all.iter().zip(words).enumerate() {
        let words: Vec<_> = words.into_iter().filter(|w| !w.text.is_empty()).collect();
        let times = times(&words, s);
        let name = (s.marker.is_some()).then(|| s.name.clone());
        let line = |text: String, at, set, from, later| Line {
            text,
            at,
            end: s.end,
            set,
            part: None,
            section,
            within: (s.start, s.end),
            from,
            later,
        };
        let first = out.len();
        if words.is_empty() && name.is_some() {
            out.push(line(String::new(), s.start, false, 0, MusicalTime::ZERO));
        }
        out.extend(words.into_iter().zip(times).map(|(w, at)| line(w.text, at, w.at.is_some(), w.from, w.later)));
        out[first..].sort_by_key(|l| l.at);
        if let Some(l) = out.get_mut(first) {
            l.part = name;
        }
    }
    for i in 1..out.len() {
        out[i - 1].end = out[i].at;
    }
    out
}

/// When each of them comes: where that is written then, and the rest between.
fn times(words: &[chart::Word], s: &Section) -> Vec<MusicalTime> {
    let mut out = Vec::with_capacity(words.len());
    while out.len() < words.len() {
        let i = out.len();
        let from = words[i].at.unwrap_or(s.start);
        let next = (i + 1..words.len()).find(|k| words[*k].at.is_some());
        let to = next.map_or(s.end, |k| words[k].at.unwrap_or(s.end)).max(from);
        let n = next.unwrap_or(words.len()) - i;
        out.extend((0..n).map(|k| from + MusicalTime((to - from).0 * k as i64 / n as i64)));
    }
    out
}

/// The song's sections, or all of it as one. It is at least as long as what is
/// written for it: the words can be there before the music.
fn parts(doc: &Document, spoken: &[Spoken]) -> Vec<Section> {
    let all = sections::sections(doc);
    if !all.is_empty() {
        return all;
    }
    let lines = doc.words.lines().filter(|l| !l.trim().is_empty()).count() as i64;
    if lines == 0 {
        return Vec::new();
    }
    let bar = doc.tempo.ticks_per_bar(MusicalTime::ZERO);
    let last = spoken.iter().map(|s| s.2).max();
    let end = match (chart::whole(doc).pop(), last) {
        (Some(s), None) => s.end,
        (Some(s), Some(last)) => s.end.max(last + bar * 2),
        (None, Some(last)) => last + bar * 2,
        (None, None) => bar * (2 * lines),
    };
    vec![Section { marker: None, name: String::new(), start: MusicalTime::ZERO, end }]
}

/// The line that is on at `now`: none before the first.
pub fn on(lines: &[Line], now: MusicalTime) -> Option<usize> {
    lines.iter().rposition(|l| l.at <= now)
}

/// The line that is said to come at `now` when that is said of none: of the section
/// that is played, the first that has no time yet, or if all have one the nearest.
pub fn next(lines: &[Line], now: MusicalTime) -> Option<usize> {
    let here = lines.iter().find(|l| l.within.0 <= now && now < l.within.1)?;
    let of = |section: usize| {
        let all = lines.iter().enumerate();
        all.filter(move |(_, l)| l.section == section && !l.text.is_empty())
    };
    let open = |section: usize| of(section).find(|(_, l)| !l.set);
    // Who comes in a little early means the section that is about to begin.
    let soon = here.within.1 - now <= MusicalTime::from_beats(2.0);
    let found = open(here.section).or_else(|| open(here.section + 1).filter(|_| soon));
    found.or_else(|| of(here.section).min_by_key(|(_, l)| (l.at - now).0.abs())).map(|(i, _)| i)
}

/// The notepad with it written in that `line` comes at `now`, on the nearest beat.
pub fn placed(doc: &Document, spoken: &[Spoken], line: &Line, now: MusicalTime) -> String {
    let beat = |at: MusicalTime| MusicalTime::note(u32::from(doc.tempo.time_sig_at_tick(at).1)).0.max(1);
    let bar = doc.tempo.start_of_bar(doc.tempo.bar_beat_at(now).bar);
    let one = beat(now);
    let mut at = bar + MusicalTime(((now - bar).0 + one / 2) / one * one);
    // What is sung just before the section is over is in it.
    if at >= line.within.1 {
        at = MusicalTime(at.0 - one);
    }
    let at = place(&doc.tempo, at.max(line.within.0) - line.later);
    let (head, rest) = doc.words.split_at(line.from);
    let was = spoken.iter().find(|s| s.0 == line.from).map_or(0, |s| s.1 - s.0);
    let colon = if was == 0 { ": " } else { "" };
    format!("{head}{at}{colon}{}", &rest[was..])
}

/// The notepad without the times of its lines. A place on a line of its own stays.
pub fn cleared(words: &str, spoken: &[Spoken]) -> String {
    let mut out = String::new();
    let mut from = 0;
    for line in words.split_inclusive('\n') {
        let place = spoken.iter().find(|s| s.0 == from);
        let rest = place.map_or("", |p| &line[p.1 - from..]);
        let text = rest.trim_start_matches(|c: char| !c.is_alphanumeric() && !"\"(\n".contains(c));
        out += if text.trim().is_empty() { line } else { text };
        from += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::IdAlloc;
    use applause_model::marker::MarkerCommand;

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    /// Verse, Chorus 1, Solo, Chorus 2 and an end: four bars each.
    fn song(words: &str) -> Document {
        let (mut d, mut ids) = (Document::default(), IdAlloc::new());
        for (i, name) in ["Verse", "Chorus 1", "Solo", "Chorus 2", "End"].iter().enumerate() {
            let (id, at) = (ids.marker(), BAR * (4 * i as i64));
            d.apply(MarkerCommand::Add { id, at, name: name.to_string() });
        }
        d.words = words.into();
        d
    }

    /// "bar 3 beat 2" at the beginning of a line, as the notepad reads them.
    fn spoken(d: &Document) -> Vec<Spoken> {
        let mut from = 0;
        let mut out = Vec::new();
        for line in d.words.split_inclusive('\n') {
            if let Some(rest) = line.strip_prefix("bar ") {
                let word = |s: &str| s.chars().take_while(char::is_ascii_digit).collect::<String>();
                let bar = word(rest);
                let beat = rest[bar.len()..].strip_prefix(" beat ").map(word);
                let long = 4 + bar.len() + beat.as_ref().map_or(0, |b| 6 + b.len());
                let n = |s: &str| s.parse::<i64>().unwrap() - 1;
                let at = BAR * n(&bar) + MusicalTime::from_beats(beat.map_or(0, |b| n(&b)) as f64);
                out.push((from, from + long, at));
            }
            from += line.len();
        }
        out
    }

    fn said(d: &Document) -> Vec<(String, f64, bool)> {
        let all = of(d, &spoken(d));
        all.into_iter().map(|l| (l.text, l.at.beats(), l.set)).collect()
    }

    const WORDS: &str = "To do\nVerse\none\ntwo\n\nChorus\nthree\nfour\n";

    #[test]
    fn each_line_has_its_share_of_its_section_and_a_chorus_comes_twice() {
        let d = song(WORDS);
        let want = [("one", 0.0), ("two", 8.0), ("three", 16.0), ("four", 24.0), ("", 32.0), ("three", 48.0), ("four", 56.0)];
        assert_eq!(said(&d), want.map(|(t, at)| (t.to_string(), at, false)));
        let all = of(&d, &[]);
        let parts: Vec<_> = all.iter().filter_map(|l| l.part.as_deref()).collect();
        assert_eq!(parts, ["Verse", "Chorus 1", "Solo", "Chorus 2"]);
        assert_eq!(all[3].end.beats(), 32.0);
        assert_eq!((on(&all, MusicalTime(0)), on(&all, BAR * 9)), (Some(0), Some(4)));
    }

    #[test]
    fn a_line_is_placed_as_it_is_sung_and_every_chorus_goes_by_the_first() {
        let mut d = song(WORDS);
        let mut tap = |beat: f64| {
            let (spoken, now) = (spoken(&d), MusicalTime::from_beats(beat));
            let all = of(&d, &spoken);
            let line = next(&all, now).map(|i| &all[i]);
            d.words = line.map_or(d.words.clone(), |l| placed(&d, &spoken, l, now));
        };
        tap(1.1);
        tap(4.9);
        // In the second chorus, and nobody sings in the solo.
        tap(34.0);
        tap(49.6);
        assert_eq!(d.words, "To do\nVerse\nbar 1 beat 2: one\nbar 2 beat 2: two\n\nChorus\nbar 5 beat 3: three\nfour\n");
        let all = said(&d);
        let at = |k: usize| (all[k].1, all[k].2);
        assert_eq!([at(0), at(1), at(2), at(3)], [(1.0, true), (5.0, true), (18.0, true), (25.0, false)]);
        assert_eq!([at(5), at(6)], [(50.0, true), (57.0, false)]);

        // All of them have a time: the nearest gets another.
        let spoken = spoken(&d);
        let lines = of(&d, &spoken);
        let now = MusicalTime::from_beats(6.0);
        d.words = placed(&d, &spoken, &lines[next(&lines, now).unwrap()], now);
        assert!(d.words.contains("\nbar 2 beat 3: two\n"), "{}", d.words);
        assert_eq!(cleared(&d.words, &self::spoken(&d)), WORDS);
    }

    #[test]
    fn words_without_a_song_begin_at_its_beginning() {
        let mut d = Document { words: "one\n\ntwo".into(), ..Document::default() };
        assert_eq!(said(&d), [("one".into(), 0.0, false), ("two".into(), 8.0, false)]);
        d.words = "To do\nbar 3: one\ntwo".into();
        assert_eq!(said(&d), [("one".into(), 8.0, true), ("two".into(), 12.0, false)]);
        d.words.clear();
        assert!(of(&d, &[]).is_empty());
    }
}
