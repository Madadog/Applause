//! **The chord sheet**: a song on a page, as a band plays from it. Its parts one
//! under the other, the bars of each in rows with the chords in them, and the
//! words that are sung there.
//!
//! The parts are the song's sections, the chords those of the chord lane, and the
//! words what the notepad has under the name of a part or under a bar in it.
//! Bars that go round are written once, with how often.

use applause_model::document::Document;
use applause_music::detect::Analysis;
use applause_music::{Chord, Key};
use applause_time::MusicalTime;

use crate::ops::sections;

/// How the chords are written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Writing {
    /// The fret a capo is at: the chords are those to play, and sound this much
    /// higher.
    pub capo: u8,
    /// By the step of the key each is on, as in Nashville, and not by letters.
    pub numbers: bool,
    pub words: bool,
}

impl Default for Writing {
    fn default() -> Self {
        Self { capo: 0, numbers: false, words: true }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Chart {
    /// What is said under the title: the key, the tempo, the meter, the capo.
    pub about: String,
    pub parts: Vec<Part>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Part {
    pub name: String,
    /// The bar it begins at, counted from 1, and how many it has.
    pub from: u32,
    pub long: u32,
    /// Once round, and how often.
    pub bars: Vec<Bar>,
    pub times: u32,
    pub words: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Bar {
    /// Each chord, and how far into the bar it begins: 0 at its start, 1 at its end.
    pub chords: Vec<(f32, String)>,
    /// A meter that is new here.
    pub meter: Option<(u8, u8)>,
    /// A key that is new here, as it is played.
    pub key: Option<String>,
}

/// Nobody plays a chord here.
pub const NONE: &str = "N.C.";

/// Where text of the notepad speaks of a place: the byte its line begins at, the
/// byte after the place, and when that is.
pub type Spoken = (usize, usize, MusicalTime);

/// The chord sheet of a song. `heard` is its chords and keys.
pub fn of(doc: &Document, heard: &Analysis, how: &Writing, spoken: &[Spoken]) -> Chart {
    let all = sections::sections(doc);
    let all = match all.is_empty() {
        false => all,
        true => whole(doc),
    };
    let first = all.first().map_or(MusicalTime::ZERO, |s| s.start);
    let key = heard.key_at(first).or(heard.keys.first()).map(|k| k.key);
    let mut meter = doc.tempo.time_sig_at_tick(first);
    let mut about = Vec::new();
    if let Some(key) = key {
        about.push(match how.capo {
            0 => format!("Key of {}", key.name()),
            n => format!("Key of {}, capo {n}: play in {}", key.name(), down(key, n).name()),
        });
    }
    about.push(format!("{} bpm", doc.tempo.bpm_at_tick(first).round()));
    about.push(format!("{}/{}", meter.0, meter.1));

    let mut words = match how.words {
        true => words(doc, &all, spoken),
        false => vec![Vec::new(); all.len()],
    };
    let mut last = key;
    let parts = all.iter().enumerate().map(|(i, s)| {
        let mut bars = Vec::new();
        let mut at = s.start;
        while at < s.end {
            let end = doc.tempo.next_bar(at).min(s.end);
            let now = doc.tempo.time_sig_at_tick(at);
            let new = (now != meter).then_some(now);
            meter = now;
            let key = heard.key_at(at).map(|k| k.key).filter(|k| Some(*k) != last);
            last = key.or(last);
            bars.push(Bar {
                chords: chords(heard, (at, end), how),
                meter: new,
                key: key.map(|k| down(k, how.capo).name()),
            });
            at = end;
        }
        let long = bars.len() as u32;
        let times = rounds(&bars);
        bars.truncate(bars.len() / times);
        Part {
            name: match s.marker {
                Some(_) => s.name.clone(),
                None => String::new(),
            },
            from: doc.tempo.bar_beat_at(s.start).bar,
            long,
            bars,
            times: times as u32,
            words: std::mem::take(&mut words[i]).into_iter().map(|w| w.text).collect(),
        }
    });
    Chart { parts: parts.collect(), about: about.join("  ·  ") }
}

/// A song without markers is one part without a name.
pub(crate) fn whole(doc: &Document) -> Vec<sections::Section> {
    let clips = doc.tracks.iter().filter(|t| t.in_song()).flat_map(|t| {
        let notes = t.clips.iter().map(|c| c.start + c.len);
        notes.chain(t.audio_clips.iter().map(|c| c.start + c.len))
    });
    let Some(end) = clips.max().filter(|e| *e > MusicalTime::ZERO) else {
        return Vec::new();
    };
    vec![sections::Section {
        marker: None,
        name: String::new(),
        start: MusicalTime::ZERO,
        end: doc.tempo.next_bar(end - MusicalTime(1)),
    }]
}

/// How many times the same bars are played, if they are all of it. In fours where
/// that can be, and never by ones and twos: eight bars of one chord are twice four.
fn rounds(bars: &[Bar]) -> usize {
    let n = bars.len();
    let same = |one: &usize| {
        n.is_multiple_of(*one) && bars.iter().zip(&bars[*one..]).all(|(a, b)| a == b)
    };
    let fours = (4..n).step_by(4).find(same);
    fours.or_else(|| (3..n).find(same)).map_or(1, |one| n / one)
}

/// What is played in a bar. A chord that is over before it is heard is none.
fn chords(heard: &Analysis, (from, to): (MusicalTime, MusicalTime), how: &Writing) -> Vec<(f32, String)> {
    let long = (to - from).0 as f32;
    let brief = MusicalTime((to - from).0 / 12);
    let mut out: Vec<(f32, String)> = Vec::new();
    for s in &heard.chords {
        let (a, b) = (s.at.max(from), (s.at + s.len).min(to));
        if b - a <= brief {
            continue;
        }
        let key = heard.key_at(a).map(|k| k.key);
        let name = written(s.chord, key, how);
        if out.last().is_none_or(|(_, last)| *last != name) {
            let at = (a - from).0 as f32 / long;
            // What is struck a hair late is struck on the beat.
            out.push((if at < 0.05 { 0.0 } else { at }, name));
        }
    }
    if out.is_empty() {
        out.push((0.0, NONE.into()));
    }
    out
}

fn down(key: Key, capo: u8) -> Key {
    Key { tonic: key.tonic.up(-i32::from(capo)), ..key }
}

/// A chord as it is written.
fn written(chord: Chord, key: Option<Key>, how: &Writing) -> String {
    if let (true, Some(key)) = (how.numbers, key) {
        const STEPS: [&str; 12] = ["1", "b2", "2", "b3", "3", "4", "b5", "5", "b6", "6", "b7", "7"];
        let step = |p: applause_music::PitchClass| STEPS[usize::from(p.above(key.tonic)) % 12];
        let mut out = format!("{}{}", step(chord.root), chord.quality.suffix());
        if let Some(bass) = chord.bass {
            out = format!("{out}/{}", step(bass));
        }
        return out;
    }
    let by = -i32::from(how.capo);
    let chord = Chord { root: chord.root.up(by), bass: chord.bass.map(|b| b.up(by)), ..chord };
    chord.name(key.map(|k| down(k, how.capo)))
}

/// A name without what it is counted by, in small letters: *Verse 2* is a verse.
fn base(name: &str) -> String {
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
    name.trim().to_lowercase()
}

/// A line that is the name of a part, and nothing else: "Verse 1", "[Chorus]",
/// "Bridge:".
fn heading(line: &str) -> String {
    let all = |c: char| matches!(c, '[' | ']' | '(' | ')' | ':' | '#' | '*') || c.is_whitespace();
    line.trim_matches(all).to_lowercase()
}

/// A line of the notepad that is sung in a section.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Word {
    pub text: String,
    /// The byte its line begins at there.
    pub from: usize,
    /// When it is sung, where that is written before it.
    pub at: Option<MusicalTime>,
    /// How much later that is here than it is written: the words of a chorus are
    /// written once, with the times of the first.
    pub later: MusicalTime,
}

/// The words of each section, out of the notepad. A line that is nothing but a
/// place has said what it is for, and an empty one is left in its stead.
pub(crate) fn words(doc: &Document, all: &[sections::Section], spoken: &[Spoken]) -> Vec<Vec<Word>> {
    let mut out = vec![Vec::new(); all.len()];
    // Said under a name without a number: for every part of that name that has
    // none of its own.
    let mut shared: Vec<(String, Vec<Word>)> = Vec::new();
    let named = |s: &sections::Section, name: &str| s.marker.is_some() && base(&s.name) == name;
    let first = |name: &str| all.iter().position(|s| named(s, name));
    #[derive(Clone, Copy)]
    enum To {
        Nobody,
        Part(usize),
        Shared(usize),
    }
    let mut to = To::Nobody;
    let mut begins = 0;
    for line in doc.words.split('\n') {
        let start = begins;
        begins += line.len() + 1;
        let place = spoken.iter().find(|(l, _, _)| *l == start);
        let mut said = line;
        if let Some((_, end, at)) = place {
            let part = all.iter().position(|s| s.contains(*at));
            to = match (part, to) {
                // When a line of all the choruses is sung is said of the first.
                (Some(i), To::Shared(k)) if first(&shared[k].0) == Some(i) => to,
                (Some(i), _) => To::Part(i),
                (None, _) => To::Nobody,
            };
            said = line.get(end - start..).unwrap_or("");
            said = said.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '"' && c != '(');
        }
        let head = heading(said);
        if !head.is_empty() {
            let called = |s: &sections::Section| s.marker.is_some() && s.name.to_lowercase() == head;
            if let Some(i) = all.iter().position(called) {
                if place.is_none() {
                    to = To::Part(i);
                }
                continue;
            }
            if first(&head).is_some() {
                if place.is_none() {
                    shared.push((head, Vec::new()));
                    to = To::Shared(shared.len() - 1);
                }
                continue;
            }
        }
        let word = Word {
            text: said.trim_end().to_string(),
            from: start,
            at: place.map(|p| p.2),
            later: MusicalTime::ZERO,
        };
        match to {
            To::Nobody => {}
            To::Part(i) => out[i].push(word),
            To::Shared(i) => shared[i].1.push(word),
        }
    }
    for lines in out.iter_mut().chain(shared.iter_mut().map(|s| &mut s.1)) {
        tidy(lines);
    }
    for (s, own) in all.iter().zip(&mut out) {
        if own.is_empty() {
            let of = shared.iter().find(|(name, lines)| *name == base(&s.name) && !lines.is_empty());
            let Some((name, lines)) = of else { continue };
            let later = first(name).map_or(MusicalTime::ZERO, |i| s.start - all[i].start);
            own.extend(lines.iter().map(|w| Word {
                // A shorter one has no time for what is sung late in the first.
                at: w.at.map(|at| at + later).filter(|at| s.contains(*at)),
                later,
                ..w.clone()
            }));
        }
    }
    out
}

/// No empty lines round it, and never two together.
fn tidy(lines: &mut Vec<Word>) {
    lines.dedup_by(|a, b| a.text.is_empty() && b.text.is_empty());
    while lines.last().is_some_and(|l| l.text.is_empty()) {
        lines.pop();
    }
    if lines.first().is_some_and(|l| l.text.is_empty()) {
        lines.remove(0);
    }
}

impl Chart {
    /// As plain text, for a message: the bars with lines between them, and the
    /// words under them.
    pub fn text(&self, title: &str) -> String {
        let mut out = format!("{title}\n{}\n", self.about.replace("  ·  ", ", "));
        for part in &self.parts {
            out.push('\n');
            if !part.name.is_empty() {
                out += &format!("[{}]\n", part.name);
            }
            let rows = part.bars.chunks(4);
            let last = rows.len().saturating_sub(1);
            for (i, row) in rows.enumerate() {
                for bar in row {
                    if let Some(key) = &bar.key {
                        out += &format!("| ({key}) ");
                    }
                    let meter = bar.meter.map(|(n, d)| format!("({n}/{d}) ")).unwrap_or_default();
                    let names: Vec<&str> = bar.chords.iter().map(|c| c.1.as_str()).collect();
                    let line = if bar.key.is_some() { "" } else { "| " };
                    out += &format!("{line}{meter}{} ", names.join(" "));
                }
                out.push('|');
                if i == last && part.times > 1 {
                    out += &format!(" x{}", part.times);
                }
                out.push('\n');
            }
            for line in &part.words {
                out += line;
                out.push('\n');
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::IdAlloc;
    use applause_model::marker::MarkerCommand;
    use applause_music::ChordSpan;
    use applause_music::detect::Analysis;

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    /// Verse 1, Chorus 1, Verse 2, Chorus 2: four bars each of G C D Em, the last
    /// with two chords in its third bar.
    fn song() -> (Document, Analysis) {
        let (mut d, mut ids) = (Document::default(), IdAlloc::new());
        let track = ids.track();
        let kind = applause_model::track::TrackKind::Midi;
        d.apply(applause_model::track::TrackCommand::Add { id: track, kind, name: "a".into() });
        let (clip, len) = (ids.clip(), BAR * 16);
        let start = MusicalTime::ZERO;
        d.apply(applause_model::clip::ClipCommand::AddMidi { track, clip, start, len });
        for (i, name) in ["Verse 1", "Chorus 1", "Verse 2", "Chorus 2"].iter().enumerate() {
            let (id, at) = (ids.marker(), BAR * (4 * i as i64));
            d.apply(MarkerCommand::Add { id, at, name: name.to_string() });
        }
        let mut heard = Analysis::default();
        let names = ["G", "C", "D", "Em"];
        for i in 0..16 {
            let chord = Chord::parse(names[i as usize % 4]).unwrap();
            heard.chords.push(ChordSpan { at: BAR * i, len: BAR, chord });
        }
        let half = MusicalTime(BAR.0 / 2);
        heard.chords[14].len = half;
        let (at, chord) = (BAR * 14 + half, Chord::parse("D/F#").unwrap());
        heard.chords.insert(15, ChordSpan { at, len: half, chord });
        let key = Key::parse("G major").unwrap();
        heard.keys.push(applause_music::KeySpan { at: start, len: BAR * 16, key });
        (d, heard)
    }

    fn row(p: &Part) -> Vec<String> {
        let bar = |b: &Bar| b.chords.iter().map(|c| c.1.clone()).collect::<Vec<_>>().join(" ");
        p.bars.iter().map(bar).collect()
    }

    #[test]
    fn a_part_has_its_bars_and_the_chords_where_they_come() {
        let (d, heard) = song();
        let c = of(&d, &heard, &Writing::default(), &[]);
        assert_eq!(c.about, "Key of G major  ·  120 bpm  ·  4/4");
        assert_eq!(c.parts.len(), 4);
        assert_eq!((c.parts[1].name.as_str(), c.parts[1].from, c.parts[1].long), ("Chorus 1", 5, 4));
        assert_eq!(row(&c.parts[0]), ["G", "C", "D", "Em"]);
        assert_eq!(row(&c.parts[3]), ["G", "C", "D D/F#", "Em"]);
        assert_eq!(c.parts[3].bars[2].chords[1].0, 0.5);
    }

    #[test]
    fn with_a_capo_they_are_those_to_play_and_as_numbers_the_steps_of_the_key() {
        let (d, heard) = song();
        let capo = of(&d, &heard, &Writing { capo: 2, ..Writing::default() }, &[]);
        assert_eq!(row(&capo.parts[3]), ["F", "Bb", "C C/E", "Dm"]);
        assert!(capo.about.starts_with("Key of G major, capo 2: play in F major"), "{}", capo.about);
        let numbers = of(&d, &heard, &Writing { numbers: true, ..Writing::default() }, &[]);
        assert_eq!(row(&numbers.parts[3]), ["1", "4", "5 5/7", "6m"]);
    }

    #[test]
    fn a_new_key_is_said_at_the_bar_it_begins_in() {
        let (d, mut heard) = song();
        heard.keys[0].len = BAR * 9;
        let key = Key::parse("A minor").unwrap();
        heard.keys.push(applause_music::KeySpan { at: BAR * 9, len: BAR * 7, key });
        let c = of(&d, &heard, &Writing::default(), &[]);
        let said: Vec<_> = c.parts.iter().flat_map(|p| &p.bars).map(|b| b.key.clone()).collect();
        assert_eq!(said.iter().flatten().count(), 1);
        assert_eq!(said[9].as_deref(), Some("A minor"));
        assert!(c.text("Song").contains("| G | (A minor) C | D"), "{}", c.text("Song"));
    }

    #[test]
    fn what_goes_round_is_written_once() {
        let (mut d, heard) = song();
        for m in d.markers.clone().iter().skip(1).filter(|m| m.at != BAR * 12) {
            d.apply(MarkerCommand::Remove { id: m.id });
        }
        let c = of(&d, &heard, &Writing::default(), &[]);
        assert_eq!((c.parts[0].times, c.parts[0].long, c.parts[0].bars.len()), (3, 12, 4));
        assert!(c.text("Song").contains("| G | C | D | Em | x3"), "{}", c.text("Song"));
        // One chord for eight bars is twice four.
        let bar = Bar { chords: vec![(0.0, "A".into())], meter: None, key: None };
        assert_eq!(rounds(&vec![bar.clone(); 8]), 2);
        assert_eq!(rounds(&vec![bar.clone(); 2]), 1);
        assert_eq!(rounds(&vec![bar; 6]), 2);
    }

    #[test]
    fn the_words_are_those_under_a_name_or_a_bar() {
        let (mut d, heard) = song();
        d.words = "Ask Jo about the bass\n\nVerse 1\nRain on the road\nand none on me\n\n\
                   [Chorus]\nSing it\n\nbar 9 - Second time\nSun on the road\n"
            .into();
        let at = d.words.find("bar 9").unwrap();
        let spoken = [(at, at + 5, BAR * 8)];
        let c = of(&d, &heard, &Writing::default(), &spoken);
        assert_eq!(c.parts[0].words, ["Rain on the road", "and none on me"]);
        assert_eq!(c.parts[1].words, ["Sing it"]);
        assert_eq!(c.parts[2].words, ["Second time", "Sun on the road"]);
        assert_eq!(c.parts[3].words, ["Sing it"], "both choruses");
        let none = of(&d, &heard, &Writing { words: false, ..Writing::default() }, &spoken);
        assert!(none.parts.iter().all(|p| p.words.is_empty()));
    }

    #[test]
    fn a_song_without_markers_is_one_part_and_an_empty_one_is_none() {
        let (mut d, heard) = song();
        for m in d.markers.clone() {
            d.apply(MarkerCommand::Remove { id: m.id });
        }
        let c = of(&d, &heard, &Writing::default(), &[]);
        assert_eq!((c.parts.len(), c.parts[0].long), (1, 16));
        let none = of(&Document::default(), &Analysis::default(), &Writing::default(), &[]);
        assert!(none.parts.is_empty());
    }
}
