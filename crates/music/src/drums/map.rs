//! **Drum maps**: which note number plays which drum, on this kit.
//!
//! A map is a list of [`Lane`]s: a note number, the name this kit gives it, and
//! the [`Piece`] it is. The order is the one to show them in, kick first, so a
//! drum grid and a percussion staff can both be drawn from a map and neither
//! has to know whose kit it is.
//!
//! # Pieces and ways of striking them
//!
//! General MIDI names one snare; a sampled kit has a dozen notes for one. All
//! of those lanes are the same `Piece`, and all but the plain hit are marked
//! [`alt`](Lane::alt). A pattern from elsewhere is only ever written to the
//! plain one ([`DrumMap::note_for`]), unless both maps have a lane of the same
//! name.
//!
//! # From one kit to another
//!
//! [`DrumMap::translate`] goes by piece, then by the nearest piece the other kit
//! does have ([`Piece::instead`]). A note neither can place is left on its
//! number rather than dropped: it may be silent there, but it is still in the
//! song and still on the screen.
//!
//! # The file
//!
//! [`DrumMap::write`] makes a REAPER note-name file, one `36 Kick` to a line in
//! display order, so a map can be carried to another program as it is. What
//! REAPER has no word for is in comments it skips: the map's name on the first
//! line, and `#: Snare alt` above a lane whose name does not already say it.
//! [`DrumMap::read`] takes that, any other REAPER file, and a Cubase `.drm`.
//! The built-in maps are files of the same kind, in `maps/`.

use std::collections::HashSet;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use super::{guess, Family, Piece};

/// One note of a kit.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Lane {
    pub note: u8,
    pub name: String,
    /// The drum it is, if it is one that has a name here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piece: Option<Piece>,
    /// Another way of striking `piece`, rather than the plain hit.
    #[serde(default, skip_serializing_if = "is_false")]
    pub alt: bool,
    /// Left out of the grid unless something is written on it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Lane {
    /// A lane whose piece is whatever its name says.
    pub fn named(note: u8, name: impl Into<String>) -> Lane {
        let name = name.into();
        let (piece, alt) = match guess(&name) {
            Some((p, alt)) => (Some(p), alt),
            None => (None, false),
        };
        Lane {
            note,
            name,
            piece,
            alt,
            hidden: false,
        }
    }

    pub fn family(&self) -> Option<Family> {
        self.piece.map(Piece::family)
    }
}

/// Which note plays which drum, in the order to show them. No note is listed
/// twice.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct DrumMap {
    pub name: String,
    pub lanes: Vec<Lane>,
}

/// Where a note goes on another kit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Landing {
    /// The same drum.
    Same(u8),
    /// The nearest drum that kit has.
    Near(u8, Piece),
    /// Nothing like it: the number it had.
    Kept(u8),
}

impl Landing {
    pub fn note(self) -> u8 {
        match self {
            Landing::Same(n) | Landing::Near(n, _) | Landing::Kept(n) => n,
        }
    }
}

impl DrumMap {
    /// The map a list of notes and names amounts to, as a plugin gives one.
    pub fn of_names(name: &str, names: impl IntoIterator<Item = (u8, String)>) -> DrumMap {
        let mut map = DrumMap {
            name: one_line(name),
            lanes: Vec::new(),
        };
        let mut seen = HashSet::new();
        for (note, name) in names {
            push(&mut map, &mut seen, Lane::named(note, one_line(&name)));
        }
        map
    }

    pub fn lane(&self, note: u8) -> Option<&Lane> {
        self.lanes.iter().find(|l| l.note == note)
    }

    pub fn piece(&self, note: u8) -> Option<Piece> {
        self.lane(note)?.piece
    }

    /// The note that plays a drum plainly: the first lane that is it, and only
    /// failing that the first that is some way of striking it.
    pub fn note_for(&self, piece: Piece) -> Option<u8> {
        let of = |alt: bool| {
            let mut all = self.lanes.iter();
            all.find(|l| l.piece == Some(piece) && l.alt == alt)
        };
        of(false).or_else(|| of(true)).map(|l| l.note)
    }

    /// The note that plays a drum, or the nearest this kit has to it.
    pub fn nearest(&self, piece: Piece) -> Option<(u8, Piece)> {
        let all = [piece];
        let mut tries = all.iter().chain(piece.instead()).copied();
        tries.find_map(|p| Some((self.note_for(p)?, p)))
    }

    /// Where a note written for this kit goes on `to`.
    pub fn translate(&self, note: u8, to: &DrumMap) -> Landing {
        let Some(lane) = self.lane(note) else {
            return Landing::Kept(note);
        };
        let twin = |l: &&Lane| l.piece == lane.piece && plain(&l.name) == plain(&lane.name);
        if let Some(l) = to.lanes.iter().find(twin) {
            return Landing::Same(l.note);
        }
        match lane.piece.and_then(|p| Some((p, to.nearest(p)?))) {
            Some((p, (note, q))) if p == q => Landing::Same(note),
            Some((_, (note, q))) => Landing::Near(note, q),
            None => Landing::Kept(note),
        }
    }

    /// The REAPER note-name file that says this map. See the module note.
    pub fn write(&self) -> String {
        let mut out = format!("# Drum map: {}\n", self.name.trim());
        for l in &self.lanes {
            let guessed = guess(&l.name);
            let said = match guessed {
                Some((p, alt)) => l.piece == Some(p) && l.alt == alt,
                None => l.piece.is_none() && !l.alt,
            };
            if !said || l.hidden {
                let piece = l.piece.map_or("-".into(), |p| format!("{p:?}"));
                let alt = if l.alt { " alt" } else { "" };
                let hidden = if l.hidden { " hidden" } else { "" };
                out += &format!("#: {piece}{alt}{hidden}\n");
            }
            out += &format!("{} {}\n", l.note, one_line(&l.name));
        }
        out
    }

    /// Read a map out of a file: one this wrote, a REAPER note-name file, or a
    /// Cubase drum map. `name` is what to call it if the file does not say.
    pub fn read(text: &str, name: &str) -> Result<DrumMap, String> {
        let map = match text.contains("<DrumMap") {
            true => cubase(text, name),
            false => reaper(text, name),
        };
        match map.lanes.is_empty() {
            true => Err("there are no note names in that file".into()),
            false => Ok(map),
        }
    }

    /// The same map with a lane added, at the end if its note is new to it and
    /// in place of the old one if not.
    pub fn put(&mut self, lane: Lane) {
        match self.lanes.iter_mut().find(|l| l.note == lane.note) {
            Some(l) => *l = lane,
            None => self.lanes.push(lane),
        }
    }
}

/// A name with nothing but its letters and digits, to compare by.
fn plain(name: &str) -> String {
    let kept = name.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

fn one_line(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Add a lane unless its note is taken: the first name for a note stands.
fn push(map: &mut DrumMap, seen: &mut HashSet<u8>, lane: Lane) {
    if lane.note <= 127 && !lane.name.is_empty() && seen.insert(lane.note) {
        map.lanes.push(lane);
    }
}

fn reaper(text: &str, name: &str) -> DrumMap {
    let mut map = DrumMap {
        name: name.into(),
        lanes: Vec::new(),
    };
    let mut seen = HashSet::new();
    let mut said: Option<String> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("#:") {
            said = Some(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = line.strip_prefix("# Drum map:") {
            map.name = rest.trim().to_string();
            continue;
        }
        // Anything that is not "36 Kick" is a comment, a blank, or a
        // controller's name, which REAPER keeps in the same file as "CC1 …".
        let mut fields = line.splitn(2, char::is_whitespace);
        let note = fields.next().and_then(|n| n.parse::<u8>().ok());
        let Some((note, called)) = note.zip(fields.next()) else {
            continue;
        };
        let mut lane = Lane::named(note, one_line(called));
        if let Some(said) = said.take() {
            let mut words = said.split_whitespace();
            lane.piece = words.next().and_then(spelled);
            let rest: Vec<&str> = words.collect();
            lane.alt = rest.contains(&"alt");
            lane.hidden = rest.contains(&"hidden");
        }
        push(&mut map, &mut seen, lane);
    }
    map
}

/// A piece by its own spelling, `HatClosed`.
fn spelled(word: &str) -> Option<Piece> {
    Piece::ALL
        .iter()
        .copied()
        .find(|p| format!("{p:?}") == word)
}

/// Cubase's `.drm`: XML with an `<item>` for each of the 128 notes and a list
/// of the order they are shown in. `ONote` is the number that is sent, which is
/// the one a kit answers to. A scan rather than a parser, because it is three
/// fields out of one fixed shape.
fn cubase(text: &str, name: &str) -> DrumMap {
    let value = |part: &str, key: &str| -> Option<String> {
        let at = part.find(&format!("name=\"{key}\""))?;
        let rest = &part[at..];
        let open = rest.find("value=\"")? + 7;
        let len = rest[open..].find('"')?;
        Some(unescape(&rest[open..open + len]))
    };
    let (head, body) = text.split_once("name=\"Map\"").unwrap_or(("", text));
    let (items, order) = body.split_once("name=\"Order\"").unwrap_or((body, ""));
    let mut map = DrumMap {
        name: value(head, "Name")
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| name.into()),
        lanes: Vec::new(),
    };
    let mut lanes: Vec<(u8, Lane)> = Vec::new();
    for item in items.split("<item>").skip(1) {
        let number = |key: &str| value(item, key).and_then(|v| v.parse::<u8>().ok());
        let (Some(row), Some(called)) = (number("INote"), value(item, "Name")) else {
            continue;
        };
        let called = one_line(&called);
        if !called.is_empty() {
            let sent = number("ONote").unwrap_or(row);
            lanes.push((row, Lane::named(sent, called)));
        }
    }
    let shown: Vec<u8> = order
        .split("value=\"")
        .skip(1)
        .filter_map(|v| v.split('"').next()?.parse().ok())
        .collect();
    let place = |row: u8| shown.iter().position(|r| *r == row).unwrap_or(usize::MAX);
    lanes.sort_by_key(|(row, _)| (place(*row), *row));
    let mut seen = HashSet::new();
    for (_, lane) in lanes {
        push(&mut map, &mut seen, lane);
    }
    map
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

// ---------------------------------------------------------------------------
// The maps that come with it
// ---------------------------------------------------------------------------

/// A map that is always there, under a name a file can hold.
#[derive(PartialEq, Debug)]
pub struct Builtin {
    /// **Stable**: a saved project stores it.
    pub id: &'static str,
    pub map: DrumMap,
}

macro_rules! builtins {
    ($($id:literal),+ $(,)?) => {
        const FILES: &[(&str, &str)] = &[$(($id, include_str!(concat!("maps/", $id, ".txt"))),)+];
    };
}

// The order a menu lists them in.
builtins! {
    "gm", "gm2", "gs", "xg", "vdrums", "pads", "mpc", "addictive", "superior", "bfd3", "ssd5",
    "mtpower", "hydrogen", "drumgizmo", "avl",
}

static BUILTINS: LazyLock<Vec<Builtin>> = LazyLock::new(|| {
    let read = |(id, text): &(&'static str, &str)| Builtin {
        id,
        map: reaper(text, id),
    };
    FILES.iter().map(read).collect()
});

/// Every map that comes with it, General MIDI first.
pub fn builtins() -> &'static [Builtin] {
    &BUILTINS
}

pub fn builtin(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.id == id)
}

/// General MIDI's, which is what a kit nobody has described is taken to be.
pub fn general() -> &'static DrumMap {
    &BUILTINS[0].map
}

/// The built-in map a product uses, from any text that names it: a plugin's
/// file, its id, a kit's name.
pub fn for_product(text: &str) -> Option<&'static Builtin> {
    let text = plain(text);
    let found = [
        ("addictivedrums", "addictive"),
        ("superiordrummer", "superior"),
        ("ezdrummer", "superior"),
        ("bfd3", "bfd3"),
        ("bfdplayer", "bfd3"),
        ("ssdsampler", "ssd5"),
        ("stevenslatedrums", "ssd5"),
        ("ssd5", "ssd5"),
        ("mtpowerdrumkit", "mtpower"),
        ("drumgizmo", "drumgizmo"),
        ("avldrum", "avl"),
        ("blackpearldrumkit", "avl"),
        ("redzeppelindrumkit", "avl"),
        ("battery4", "pads"),
        ("sitala", "pads"),
        ("drumrack", "pads"),
    ];
    let (_, id) = found.iter().find(|(word, _)| text.contains(word))?;
    builtin(id)
}

/// The built-in map that best explains a part, from how often it plays each
/// note. `None` if it is empty, or if no kit plays most of it.
///
/// Every number is *some* drum on most kits, so what tells them apart is what
/// the part would then be: a beat that keeps time on the hat, or one that keeps
/// time on the side stick. Each map is scored by how usual the drums it makes
/// of the notes are. General MIDI wins unless another is clearly better: it is
/// what most parts are written for, and the wrong guess that does least harm.
pub fn fitting(hits: &[u32; 128]) -> Option<&'static Builtin> {
    /// How much better another map has to be, in the score's own units.
    const MARGIN: f32 = 0.5;
    let total: u32 = hits.iter().sum();
    if total == 0 {
        return None;
    }
    let score = |map: &DrumMap| -> f32 {
        let notes = hits.iter().enumerate().filter(|(_, n)| **n > 0);
        let each = notes.map(|(note, &n)| n as f32 * usual(map.lane(note as u8)).ln());
        each.sum::<f32>() / total as f32
    };
    let (best, s) =
        BUILTINS
            .iter()
            .map(|b| (b, score(&b.map)))
            .reduce(|a, b| if b.1 > a.1 { b } else { a })?;
    let found = match s > score(general()) + MARGIN {
        true => best,
        false => &BUILTINS[0],
    };
    let known = |(note, n): (usize, &u32)| found.map.lane(note as u8).map_or(0, |_| *n);
    let played: u32 = hits.iter().enumerate().map(known).sum();
    (played * 2 > total).then_some(found)
}

/// About how many of the hits in an ordinary beat are on a lane like this one.
/// `None` is a note the map does not have.
fn usual(lane: Option<&Lane>) -> f32 {
    use Piece as P;
    let Some(lane) = lane else { return 0.0005 };
    let of = match lane.piece {
        Some(P::HatClosed) => 0.3,
        Some(P::Kick) => 0.2,
        Some(P::Snare) => 0.15,
        Some(P::Ride) => 0.1,
        Some(P::HatOpen | P::HatPedal) => 0.05,
        Some(P::SideStick | P::Clap) => 0.03,
        Some(p) if p.family() == Family::Toms => 0.02,
        Some(P::Crash | P::RideBell | P::KickAlt | P::SnareAlt) => 0.02,
        Some(_) => 0.03,
        None => 0.002,
    };
    of * if lane.alt { 0.15 } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn the(id: &str) -> &'static DrumMap {
        &builtin(id).expect(id).map
    }

    #[test]
    fn every_built_in_map_is_a_whole_kit_written_the_way_one_is_saved() {
        for (b, (id, text)) in builtins().iter().zip(FILES) {
            assert_eq!(b.id, *id);
            assert_eq!(b.map.write(), *text, "{id} is not as `write` has it");
            assert_ne!(b.map.name, b.id, "{id} has no name");
            let mut notes: Vec<u8> = b.map.lanes.iter().map(|l| l.note).collect();
            notes.sort_unstable();
            notes.dedup();
            assert_eq!(notes.len(), b.map.lanes.len(), "{id} lists a note twice");
            for p in [Piece::Kick, Piece::Snare, Piece::HatClosed, Piece::Ride] {
                assert!(b.map.note_for(p).is_some(), "{id} has no {}", p.name());
            }
            // The plain hit is listed before the other ways of striking it.
            for l in b.map.lanes.iter().filter(|l| !l.alt && l.piece.is_some()) {
                assert_eq!(
                    b.map.note_for(l.piece.unwrap()),
                    Some(l.note),
                    "{id} {}",
                    l.name
                );
            }
        }
    }

    #[test]
    fn general_midi_is_the_numbers_the_pieces_have() {
        for &p in Piece::ALL {
            assert_eq!(general().note_for(p), Some(p.gm()), "{}", p.name());
        }
    }

    #[test]
    fn a_beat_moves_to_another_kit_by_drum_and_not_by_number() {
        let (gm, bfd, ad) = (general(), the("bfd3"), the("addictive"));
        assert_eq!(gm.translate(36, bfd), Landing::Same(24));
        assert_eq!(gm.translate(42, ad), Landing::Same(51));
        assert_eq!(ad.translate(77, gm), Landing::Same(49));
        // The same name on both is the same hit, not just the same drum.
        assert_eq!(ad.translate(37, the("ssd5")), Landing::Same(40));
        // No clap on Addictive Drums: the snare.
        assert_eq!(gm.translate(39, ad), Landing::Near(38, Piece::Snare));
        // Nothing like a whistle, and nothing known about 4: they stay.
        assert_eq!(gm.translate(71, ad), Landing::Kept(71));
        assert_eq!(gm.translate(4, ad), Landing::Kept(4));
    }

    #[test]
    fn every_drum_of_a_kit_has_somewhere_to_go_on_every_other() {
        for a in builtins() {
            for b in builtins() {
                for l in &a.map.lanes {
                    let Some(p) = l.piece.filter(|p| p.family() != Family::Percussion) else {
                        continue;
                    };
                    let to = a.map.translate(l.note, &b.map);
                    assert!(
                        !matches!(to, Landing::Kept(_)),
                        "{} ({}) of {} has nowhere to go on {}",
                        l.name,
                        p.name(),
                        a.id,
                        b.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_map_written_out_and_read_back_is_the_same_map() {
        let mut map = the("superior").clone();
        map.name = "My  Kit".into();
        map.lanes.swap(0, 5);
        map.lanes[2].hidden = true;
        map.put(Lane::named(100, "Anvil"));
        map.put(Lane {
            alt: true,
            ..Lane::named(101, "Thing")
        });
        assert_eq!(DrumMap::read(&map.write(), "x").unwrap(), map);
    }

    #[test]
    fn a_reaper_file_is_read_whatever_else_is_in_it() {
        let text = "// my kit\n# notes\n\n36\tBD\n38 Snare  Top\nCC1 Mod\n36 Again\n200 No\n42 HH Closed\n";
        let map = DrumMap::read(text, "Mine").unwrap();
        assert_eq!(map.name, "Mine");
        let got: Vec<_> = (map.lanes.iter())
            .map(|l| (l.note, l.name.as_str(), l.piece))
            .collect();
        assert_eq!(
            got,
            [
                (36, "BD", Some(Piece::Kick)),
                (38, "Snare Top", Some(Piece::Snare)),
                (42, "HH Closed", Some(Piece::HatClosed)),
            ]
        );
        assert!(DrumMap::read("nothing here", "x").is_err());
    }

    #[test]
    fn a_cubase_map_is_read_in_the_order_it_shows() {
        let item = |i: u8, o: u8, n: &str| {
            format!(
                r#"<item><int name="INote" value="{i}"/><int name="ONote" value="{o}"/>
                <string name="Name" value="{n}" wide="true"/></item>"#
            )
        };
        let text = format!(
            r#"<?xml version="1.0"?><DrumMap><string name="Name" value="R&amp;B" wide="true"/>
            <list name="Quantize" type="list"><item><int name="Grid" value="4"/></item></list>
            <list name="Map" type="list">{}{}{}</list>
            <list name="Order" type="int"><item value="38"/><item value="36"/></list></DrumMap>"#,
            item(36, 24, "Kick"),
            item(37, 37, ""),
            item(38, 26, "Snare")
        );
        let map = DrumMap::read(&text, "x").unwrap();
        assert_eq!(map.name, "R&B");
        let got: Vec<_> = map.lanes.iter().map(|l| (l.note, &l.name[..])).collect();
        assert_eq!(
            got,
            [(26, "Snare"), (24, "Kick")],
            "the numbers the kit answers to"
        );
    }

    #[test]
    fn a_part_is_fitted_to_the_kit_it_was_written_for() {
        let beat = |map: &DrumMap| {
            let mut hits = [0u32; 128];
            for (p, n) in [
                (Piece::Kick, 40),
                (Piece::Snare, 32),
                (Piece::HatClosed, 120),
                (Piece::HatOpen, 8),
                (Piece::TomHigh, 4),
                (Piece::Crash, 4),
                (Piece::Ride, 30),
            ] {
                hits[map.note_for(p).unwrap() as usize] += n;
            }
            fitting(&hits).map(|b| b.id)
        };
        assert_eq!(beat(general()), Some("gm"));
        assert_eq!(beat(the("bfd3")), Some("bfd3"));
        assert_eq!(beat(the("addictive")), Some("addictive"));
        // A V-Drums part is a General MIDI part.
        assert_eq!(beat(the("vdrums")), Some("gm"));
        assert_eq!(fitting(&[0; 128]), None);
        let mut odd = [0; 128];
        odd[100] = 50;
        assert_eq!(fitting(&odd), None, "one high note is nobody's drum");
    }

    /// Every groove in the library, written for one kit and then guessed at.
    #[test]
    fn the_kit_a_groove_was_written_for_is_found_in_the_notes() {
        let guessed = |to: &DrumMap| {
            let mut got: Vec<&str> = Vec::new();
            for g in crate::grooves::library() {
                let mut hits = [0u32; 128];
                for s in g.parts.iter().flat_map(|p| &p.strokes) {
                    hits[general().translate(s.piece.gm(), to).note() as usize] += 1;
                }
                got.push(fitting(&hits).map_or("none", |b| b.id));
            }
            got
        };
        let gm = guessed(general());
        assert!(gm.iter().all(|id| *id == "gm"), "{gm:?}");
        let bfd = guessed(the("bfd3"));
        let right = bfd.iter().filter(|g| **g == "bfd3").count();
        assert!(right * 10 >= bfd.len() * 9, "{right} of {}", bfd.len());
        // Addictive Drums' closed hat is General MIDI's ride, so a plain beat
        // is a good one on either and nothing in it says which. It is never
        // taken for a third.
        let ad = guessed(the("addictive"));
        assert!(ad.iter().all(|g| ["addictive", "gm"].contains(g)), "{ad:?}");
    }

    #[test]
    fn a_plugins_names_make_a_map_with_drums_in_it() {
        let names = [
            (60, "Kick 1"),
            (62, " Snare\tRim "),
            (60, "Again"),
            (70, "FX 3"),
        ];
        let map = DrumMap::of_names("My Kit", names.map(|(n, s)| (n, s.to_string())));
        let lanes: Vec<_> = (map.lanes.iter()).map(|l| (l.note, l.piece)).collect();
        assert_eq!(map.piece(60), Some(Piece::Kick));
        assert_eq!(lanes.len(), 3, "a note is one drum: {lanes:?}");
        assert_eq!(map.piece(70), None, "a lane all the same");
        assert_eq!(DrumMap::read(&map.write(), "").unwrap(), map);
    }

    #[test]
    fn a_product_is_known_by_its_file() {
        for (text, id) in [
            ("/usr/lib/vst3/Addictive Drums 2.vst3", "addictive"),
            ("EZdrummer 3.vst3", "superior"),
            ("MT-PowerDrumKit.vst3", "mtpower"),
            ("http://gareus.org/oss/lv2/avldrums#BlackPearl", "avl"),
        ] {
            assert_eq!(for_product(text).map(|b| b.id), Some(id), "{text}");
        }
        assert!(for_product("Diva.clap").is_none());
    }
}
