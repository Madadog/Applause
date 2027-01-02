//! The score as MusicXML 4.0, which MuseScore, Dorico and Sibelius all open.
//!
//! It is written from the same bars the screen is drawn from, so what arrives
//! there is what was seen here: the same voices, the same ties, the same names
//! for the same notes.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;

use super::clef::Clef;
use super::dynamics::Signs;
use super::engrave::Shaped;
use super::kit::Shape;
use super::metre::{bar_at, Bar, WHOLE};
use super::part::Part;
use super::write::{Head, Item, Voice};
use super::NoteRef;
use crate::theory::{ChordSpan, Quality};

/// A whole score, borrowed.
pub struct Score<'a> {
    pub title: &'a str,
    pub bars: &'a [Bar],
    /// Each part, with its name.
    pub parts: Vec<(String, &'a mut Part)>,
    /// The chord symbols over the first part.
    pub chords: &'a [ChordSpan],
    /// Names of places, over the first part: where, and what.
    pub words: &'a [(i64, String)],
    pub swing: bool,
    /// Words to the notes: a syllable each, with a hyphen after it if its word
    /// goes on.
    pub lyrics: &'a BTreeMap<NoteRef, String>,
    /// How loud each part is and its slurs, in the order of the parts. One without has
    /// none.
    pub signs: &'a [Signs],
}

/// Write it. Lines end in a newline, so it reads well in a diff.
pub fn write(score: Score) -> String {
    let Score {
        title,
        bars,
        mut parts,
        chords,
        words,
        swing,
        lyrics,
        signs,
    } = score;
    let mut out = String::with_capacity(64 * 1024);
    out.push_str(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" ",
        "\"http://www.musicxml.org/dtds/partwise.dtd\">\n",
        "<score-partwise version=\"4.0\">\n",
    ));
    let _ = writeln!(out, "<work><work-title>{}</work-title></work>", esc(title));
    out.push_str("<identification><encoding><software>Applause</software></encoding></identification>\n<part-list>\n");
    for (i, (name, _)) in parts.iter().enumerate() {
        let _ = writeln!(
            out,
            "<score-part id=\"P{}\"><part-name>{}</part-name></score-part>",
            i + 1,
            esc(name)
        );
    }
    out.push_str("</part-list>\n");
    for (i, (_, part)) in parts.iter_mut().enumerate() {
        let _ = writeln!(out, "<part id=\"P{}\">", i + 1);
        let none = Signs::default();
        let signs = signs.get(i).unwrap_or(&none);
        let mut bows: Bows = BTreeMap::new();
        for (k, s) in signs.slurs.iter().enumerate() {
            let ends = [s.notes.first(), s.notes.last()];
            for (id, type_) in ends.into_iter().zip(["start", "stop"]) {
                bows.extend(id.map(|id| (*id, (type_, k % 6 + 1))));
            }
        }
        let mut song = Song {
            lyrics,
            inside: false,
            bar: BTreeMap::new(),
        };
        for (b, bar) in bars.iter().enumerate() {
            let _ = writeln!(out, "<measure number=\"{}\">", bar.n);
            attributes(&mut out, b, bar, part);
            if i == 0 {
                above(&mut out, b, bars, chords, words, swing);
            }
            loudness(&mut out, bar, signs, part.clefs().len() > 1);
            measure(&mut out, b, bars, part, &mut song, &bows);
            out.push_str("</measure>\n");
        }
        out.push_str("</part>\n");
    }
    out.push_str("</score-partwise>\n");
    out
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn attributes(out: &mut String, b: usize, bar: &Bar, part: &Part) {
    let first = b == 0;
    if !first && bar.was.is_none() && !bar.new_metre {
        return;
    }
    out.push_str("<attributes>");
    if first {
        let _ = write!(out, "<divisions>{}</divisions>", WHOLE / 4);
    }
    if first || bar.was.is_some() {
        let _ = write!(out, "<key><fifths>{}</fifths></key>", bar.fifths);
    }
    if first || bar.new_metre {
        let (n, d) = (bar.metre.numer, bar.metre.denom);
        let _ = write!(
            out,
            "<time><beats>{n}</beats><beat-type>{d}</beat-type></time>"
        );
    }
    if first {
        let clefs = part.clefs();
        if clefs.len() > 1 {
            let _ = write!(out, "<staves>{}</staves>", clefs.len());
        }
        for (i, c) in clefs.iter().enumerate() {
            let (sign, line, octave) = match c {
                Clef::Treble => ("G", 2, 0),
                Clef::TrebleLow => ("G", 2, -1),
                Clef::TrebleHigh => ("G", 2, 1),
                Clef::Alto => ("C", 3, 0),
                Clef::Tenor => ("C", 4, 0),
                Clef::Bass => ("F", 4, 0),
                Clef::BassLow => ("F", 4, -1),
                Clef::Percussion => ("percussion", 2, 0),
            };
            let _ = write!(
                out,
                "<clef number=\"{}\"><sign>{sign}</sign><line>{line}</line>",
                i + 1
            );
            if octave != 0 {
                let _ = write!(out, "<clef-octave-change>{octave}</clef-octave-change>");
            }
            out.push_str("</clef>");
        }
    }
    out.push_str("</attributes>\n");
}

/// Tempo, section names and chords, each at its own distance into the bar.
fn above(
    out: &mut String,
    b: usize,
    bars: &[Bar],
    chords: &[ChordSpan],
    words: &[(i64, String)],
    swing: bool,
) {
    let bar = &bars[b];
    let offset = |at: i64| match at - bar.at {
        0 => String::new(),
        n => format!("<offset>{n}</offset>"),
    };
    if b == 0 || bars[b - 1].bpm != bar.bpm {
        let _ = writeln!(
            out,
            "<direction placement=\"above\"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{0}</per-minute></metronome></direction-type><sound tempo=\"{0}\"/></direction>",
            (bar.bpm * 100.0).round() / 100.0
        );
    }
    if b == 0 && swing {
        out.push_str("<direction placement=\"above\"><direction-type><words>Swing</words></direction-type></direction>\n");
    }
    for (at, text) in words.iter().filter(|(at, _)| bar_at(bars, *at) == b) {
        let _ = writeln!(
            out,
            "<direction placement=\"above\"><direction-type><rehearsal>{}</rehearsal></direction-type>{}</direction>",
            esc(text),
            offset(*at)
        );
    }
    let from = chords.partition_point(|c| c.at.0 < bar.at);
    for c in chords[from..].iter().take_while(|c| c.at.0 < bar.end()) {
        let name = |text: &str| -> (char, i32) {
            let mut chars = text.chars();
            let letter = chars.next().unwrap_or('C');
            let bend = chars.map(|c| match c {
                '#' => 1,
                'b' => -1,
                _ => 0,
            });
            (letter, bend.sum())
        };
        let alter = |tag: &str, n: i32| match n {
            0 => String::new(),
            n => format!("<{tag}-alter>{n}</{tag}-alter>"),
        };
        let (root, bend) = name(c.chord.root_name(bar.key));
        let _ = write!(
            out,
            "<harmony><root><root-step>{root}</root-step>{}</root><kind text=\"{}\">{}</kind>",
            alter("root", bend),
            esc(c.chord.quality.suffix()),
            kind(c.chord.quality)
        );
        if let Some(bass) = c.chord.bass {
            let (step, bend) = name(&c.chord.spell(bass, bar.key));
            let _ = write!(
                out,
                "<bass><bass-step>{step}</bass-step>{}</bass>",
                alter("bass", bend)
            );
        }
        let _ = writeln!(out, "{}</harmony>", offset(c.at.0));
    }
}

/// Dynamics and hairpins, each at its own distance into the bar.
fn loudness(out: &mut String, bar: &Bar, signs: &Signs, staves: bool) {
    let mut say = |at: i64, what: &str| {
        if !(bar.at..bar.end()).contains(&at) {
            return;
        }
        let offset = match at - bar.at {
            0 => String::new(),
            n => format!("<offset>{n}</offset>"),
        };
        let staff = if staves { "<staff>1</staff>" } else { "" };
        let _ = writeln!(
            out,
            "<direction placement=\"below\"><direction-type>{what}</direction-type>{offset}{staff}</direction>"
        );
    };
    for h in &signs.hairpins {
        let type_ = if h.louder { "crescendo" } else { "diminuendo" };
        say(h.from, &format!("<wedge type=\"{type_}\"/>"));
        say(h.to, "<wedge type=\"stop\"/>");
    }
    for (at, level) in &signs.levels {
        say(*at, &format!("<dynamics><{}/></dynamics>", level.name()));
    }
}

fn kind(q: Quality) -> &'static str {
    // By what is in it, so that a quality added later is at worst "other".
    match q.intervals() {
        [0, 4, 7] => "major",
        [0, 3, 7] => "minor",
        [0, 3, 6] => "diminished",
        [0, 4, 8] => "augmented",
        [0, 2, 7] => "suspended-second",
        [0, 5, 7] => "suspended-fourth",
        [0, 7] => "power",
        [0, 4, 7, 10] => "dominant",
        [0, 4, 7, 11] => "major-seventh",
        [0, 3, 7, 10] => "minor-seventh",
        [0, 3, 7, 11] => "major-minor",
        [0, 3, 6, 9] => "diminished-seventh",
        [0, 3, 6, 10] => "half-diminished",
        [0, 4, 7, 9] => "major-sixth",
        [0, 3, 7, 9] => "minor-sixth",
        [0, 4, 7, 10, 14] => "dominant-ninth",
        [0, 4, 7, 11, 14] => "major-ninth",
        [0, 3, 7, 10, 14] => "minor-ninth",
        _ => "other",
    }
}

/// The notes a slur begins or ends at: which of the two, and the slur's number.
type Bows = BTreeMap<NoteRef, (&'static str, usize)>;

/// The words to a part, and how far they have got.
struct Song<'a> {
    lyrics: &'a BTreeMap<NoteRef, String>,
    /// In the middle of a word.
    inside: bool,
    /// What is sung in this bar, on which heads.
    bar: BTreeMap<NoteRef, String>,
}

impl Song<'_> {
    /// Find the words of a bar. They are one line however many voices and
    /// staves there are, so they are read in order of time, and a moment has
    /// one syllable.
    fn turn(&mut self, staves: &[Arc<Shaped>]) {
        self.bar.clear();
        if self.lyrics.is_empty() {
            return;
        }
        let mut here: Vec<(i64, NoteRef, &String)> = Vec::new();
        for item in (staves.iter()).flat_map(|s| s.written.voices.iter().flat_map(|v| &v.items)) {
            // Not again where a note is tied over.
            for h in item.heads.iter().filter(|h| !h.tied_in) {
                here.extend(self.lyrics.get(&h.id).map(|text| (item.at, h.id, text)));
            }
        }
        here.sort_by_key(|(at, ..)| *at);
        here.dedup_by_key(|(at, ..)| *at);
        for (_, id, text) in here {
            let said = self.say(text);
            self.bar.insert(id, said);
        }
    }

    fn say(&mut self, text: &str) -> String {
        if matches!(text, "-" | "_") {
            return "<lyric><extend/></lyric>".into();
        }
        let (word, goes_on) = match text.strip_suffix('-') {
            Some(word) => (word, true),
            None => (text, false),
        };
        let part = match (std::mem::replace(&mut self.inside, goes_on), goes_on) {
            (false, false) => "single",
            (false, true) => "begin",
            (true, true) => "middle",
            (true, false) => "end",
        };
        let word = esc(word);
        format!("<lyric><syllabic>{part}</syllabic><text>{word}</text></lyric>")
    }
}

fn measure(out: &mut String, b: usize, bars: &[Bar], part: &mut Part, song: &mut Song, bows: &Bows) {
    let staves = part.clefs().len();
    let drums = part.is_drums();
    let strings = part.neck().map_or(0, |n| n.strings());
    let len = bars[b].len;
    let mut written = false;
    let shown: Vec<_> = (0..staves).map(|s| part.bar(b, s, bars)).collect();
    song.turn(&shown);
    let part = &*part;
    for (staff, bar) in shown.iter().enumerate() {
        for (v, voice) in bar.written.voices.iter().enumerate() {
            if std::mem::replace(&mut written, true) {
                let _ = writeln!(out, "<backup><duration>{len}</duration></backup>");
            }
            let who = Who {
                voice: staff * 4 + v + 1,
                staff: (staves > 1).then_some(staff + 1),
                drums,
                part,
                strings,
                bows,
            };
            for i in 0..voice.items.len() {
                let end = voice.items.get(i + 1).map_or(len, |n| n.at);
                item(out, voice, i, end - voice.items[i].at, &who, song);
            }
        }
    }
}

struct Who<'a> {
    voice: usize,
    staff: Option<usize>,
    drums: bool,
    part: &'a Part,
    /// How many strings it is played on, if it is tablature too.
    strings: usize,
    bows: &'a Bows,
}

fn item(out: &mut String, voice: &Voice, i: usize, ticks: i64, who: &Who, song: &Song) {
    let item = &voice.items[i];
    for g in &item.graces {
        out.push_str("<note><grace slash=\"yes\"/>");
        pitch(out, g, who);
        let _ = writeln!(
            out,
            "<voice>{}</voice><type>eighth</type></note>",
            who.voice
        );
    }
    if item.is_rest() {
        let hidden = if item.hidden {
            " print-object=\"no\""
        } else {
            ""
        };
        let whole = if item.whole_bar {
            " measure=\"yes\""
        } else {
            ""
        };
        let _ = write!(
            out,
            "<note{hidden}><rest{whole}/><duration>{ticks}</duration>"
        );
        tail(out, voice, i, who, None, "");
        return;
    }
    for (k, h) in item.heads.iter().enumerate() {
        out.push_str(if k == 0 { "<note>" } else { "<note><chord/>" });
        pitch(out, h, who);
        let _ = write!(out, "<duration>{ticks}</duration>");
        if h.tied_in && !who.drums {
            out.push_str("<tie type=\"stop\"/>");
        }
        if h.tied_out && !who.drums {
            out.push_str("<tie type=\"start\"/>");
        }
        let sung = song.bar.get(&h.id).map_or("", String::as_str);
        tail(out, voice, i, who, Some((k, h)), sung);
    }
}

fn pitch(out: &mut String, h: &Head, who: &Who) {
    if who.drums {
        let step = super::spell::Spelled {
            step: h.pos + Clef::Treble.bottom(),
            alter: 0,
        };
        let _ = write!(
            out,
            "<unpitched><display-step>{}</display-step><display-octave>{}</display-octave></unpitched>",
            step.letter(),
            step.octave()
        );
        return;
    }
    let _ = write!(out, "<pitch><step>{}</step>", h.name.letter());
    if h.name.alter != 0 {
        let _ = write!(out, "<alter>{}</alter>", h.name.alter);
    }
    let _ = write!(out, "<octave>{}</octave></pitch>", h.name.octave());
}

/// Everything after a note's length: its voice, its value, how it is joined to
/// the others. `head` is which head of a chord, or none for a rest.
fn tail(
    out: &mut String,
    voice: &Voice,
    i: usize,
    who: &Who,
    head: Option<(usize, &Head)>,
    sung: &str,
) {
    const TYPES: [&str; 7] = ["whole", "half", "quarter", "eighth", "16th", "32nd", "64th"];
    let item: &Item = &voice.items[i];
    let first = head.is_none_or(|(k, _)| k == 0);
    let _ = write!(out, "<voice>{}</voice>", who.voice);
    if !item.whole_bar {
        let _ = write!(out, "<type>{}</type>", TYPES[item.value.log as usize]);
        for _ in 0..item.value.dots {
            out.push_str("<dot/>");
        }
    }
    if let Some(s) = head.and_then(|(_, h)| h.sign) {
        let name = match s.alter {
            -2 => "flat-flat",
            -1 => "flat",
            1 => "sharp",
            2 => "double-sharp",
            _ => "natural",
        };
        let aside = if s.courtesy {
            " parentheses=\"yes\""
        } else {
            ""
        };
        let _ = write!(out, "<accidental{aside}>{name}</accidental>");
    }
    let bracket = voice.brackets.iter().find(|b| b.items.contains(&i));
    if let Some(b) = bracket {
        let _ = write!(
            out,
            "<time-modification><actual-notes>{}</actual-notes><normal-notes>{}</normal-notes></time-modification>",
            b.n, b.m
        );
    }
    if head.is_some() && item.value.log > 0 {
        let _ = write!(
            out,
            "<stem>{}</stem>",
            if item.down { "down" } else { "up" }
        );
    }
    if let Some((_, h)) = head {
        let shape = match h.shape {
            Shape::Round => None,
            Shape::Cross => Some("x"),
            Shape::Ringed => Some("circle-x"),
            Shape::Diamond => Some("diamond"),
            Shape::Triangle => Some("triangle"),
        };
        if let Some(s) = shape {
            let _ = write!(out, "<notehead>{s}</notehead>");
        }
    }
    if let Some(s) = who.staff {
        let _ = write!(out, "<staff>{s}</staff>");
    }
    if let Some(b) = voice.beams.iter().find(|b| first && b.contains(&i)) {
        if head.is_some() {
            beams(out, voice, b, i);
        }
    }
    let mut says = String::new();
    if let Some((_, h)) = head.filter(|_| !who.drums) {
        if h.tied_in {
            says.push_str("<tied type=\"stop\"/>");
        }
        if h.tied_out {
            says.push_str("<tied type=\"start\"/>");
        }
    }
    if let Some(b) = bracket.filter(|_| first) {
        if i == b.items.start {
            says.push_str("<tuplet type=\"start\"/>");
        }
        if i + 1 == b.items.end {
            says.push_str("<tuplet type=\"stop\"/>");
        }
    }
    if let Some((_, h)) = head {
        match who.bows.get(&h.id) {
            Some((type_ @ "start", n)) if !h.tied_in => {
                let _ = write!(says, "<slur type=\"{type_}\" number=\"{n}\"/>");
            }
            Some((type_ @ "stop", n)) if !h.tied_out => {
                let _ = write!(says, "<slur type=\"{type_}\" number=\"{n}\"/>");
            }
            _ => {}
        }
    }
    if (item.short || item.accent) && first {
        says.push_str("<articulations>");
        says.push_str(if item.accent { "<accent/>" } else { "" });
        says.push_str(if item.short { "<staccato/>" } else { "" });
        says.push_str("</articulations>");
    }
    // The first string is the one that sounds highest, as they lie.
    if let Some(p) = head.and_then(|(_, h)| who.part.place(h.id).filter(|_| !h.tied_in)) {
        let (string, fret) = (who.strings - p.string as usize, p.fret);
        let _ = write!(
            says,
            "<technical><string>{string}</string><fret>{fret}</fret></technical>"
        );
    }
    if !says.is_empty() {
        let _ = write!(out, "<notations>{says}</notations>");
    }
    out.push_str(sung);
    out.push_str("</note>\n");
}

fn beams(out: &mut String, voice: &Voice, run: &std::ops::Range<usize>, i: usize) {
    let tails = |k: usize| match run.contains(&k) {
        true => voice.items[k].value.tails(),
        false => 0,
    };
    for level in 1..=tails(i) {
        let before = i > run.start && tails(i - 1) >= level;
        let after = tails(i + 1) >= level;
        let what = match (before, after) {
            (true, true) => "continue",
            (false, true) => "begin",
            (true, false) => "end",
            (false, false) if i == run.start => "forward hook",
            (false, false) => "backward hook",
        };
        let _ = write!(out, "<beam number=\"{level}\">{what}</beam>");
    }
}
