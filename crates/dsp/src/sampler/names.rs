//! **A map from what files are called**: which key, how hard, which of several
//! takes.
//!
//! `Piano_C#3_v2_rr1`, `EP mf 060`, `Celeste-A4-soft`: people who record
//! instruments write down what they recorded. A name is taken apart where its
//! letters, digits and marks meet, and each part looked at for a note, a number
//! that could be a key, a word or number for how hard, and one for which take.
//! Middle C is C4, as it is everywhere else in this program; a library whose
//! middle C is C3 gives itself away where the recordings' own pitch is known.
//!
//! What says none of that is a drum, or might as well be: one file to a key,
//! from C1 up.

use super::map::{Group, Info, Looped, Map, Shown, Zone};

/// The key the first pad is on: C1, where drums begin.
pub const FIRST_PAD: u8 = 36;

/// What is known of a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    /// Its name, without its folder or its ending.
    pub name: String,
    pub rate: u32,
    pub frames: u64,
    /// The key the file itself says it is, and the cents that put it right.
    pub root: Option<(u8, f32)>,
    /// What it sounds like: the same.
    pub heard: Option<(u8, f32)>,
    /// The loop in the file: from, the first sample after it, and whether it
    /// goes there and back.
    pub looped: Option<(u64, u64, bool)>,
}

impl About {
    pub fn info(&self) -> Info {
        Info {
            name: self.name.clone(),
            rate: self.rate,
            frames: self.frames,
        }
    }

    /// A zone that plays all of it across the keyboard, with what the file says
    /// of its note and its loop.
    pub fn zone(&self, sound: u16) -> Zone {
        let said = read(&self.name).key;
        let (root, tune) = match (self.root, said, self.heard) {
            (Some(root), _, _) => root,
            // A name says which note was meant, and the pitch how far off it is.
            (None, Some(key), Some((heard, tune))) if key % 12 == heard % 12 => {
                (nearest(key, heard), tune)
            }
            (None, Some(key), _) => (key, 0.0),
            (None, None, Some(heard)) => heard,
            (None, None, None) => (60, 0.0),
        };
        let mut zone = Zone {
            sound,
            root,
            tune,
            ..Zone::default()
        };
        if let Some((from, to, both)) = self.looped.filter(|l| l.0 + 1 < l.1) {
            zone.looped = if both { Looped::Both } else { Looped::Forward };
            zone.loop_start = from;
            zone.loop_end = to;
        }
        zone
    }
}

/// `said`, in the octave it was heard in if that is only an octave or so away.
fn nearest(said: u8, heard: u8) -> u8 {
    match said.abs_diff(heard) <= 24 {
        true => heard,
        false => said,
    }
}

/// How hard, as a name says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hard {
    /// A number: a layer, or a velocity.
    Number(u8),
    /// A word, softest first.
    Word(u8),
}

/// What a name says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub key: Option<u8>,
    pub hard: Option<Hard>,
    pub take: Option<u8>,
    /// A number on its own that could be a key.
    number: Option<u8>,
}

/// The parts of a name: runs of letters (with a sharp or a flat after them) and
/// of digits.
fn parts(name: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes: Vec<(usize, char)> = name.char_indices().collect();
    let kind = |c: char| match c {
        c if c.is_ascii_digit() => 1,
        c if c.is_alphabetic() || c == '#' || c == '♯' || c == '♭' => 2,
        _ => 0,
    };
    let mut k = 0;
    while k < bytes.len() {
        let from = k;
        let what = kind(bytes[k].1);
        while k < bytes.len() && kind(bytes[k].1) == what {
            k += 1;
        }
        let end = bytes.get(k).map_or(name.len(), |b| b.0);
        if what > 0 {
            out.push(&name[bytes[from].0..end]);
        } else if out.last() != Some(&"") {
            out.push("");
        }
    }
    out
}

/// A note by its letter, sharp or flat, as semitones over C.
fn letter(word: &str) -> Option<i32> {
    let mut chars = word.chars();
    let base = match chars.next()?.to_ascii_lowercase() {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' | 'h' => 11,
        _ => return None,
    };
    let rest = chars.as_str().to_lowercase();
    match rest.as_str() {
        "" => Some(base),
        "#" | "s" | "♯" | "sharp" | "is" => Some(base + 1),
        "b" | "♭" | "flat" | "es" => Some(base - 1),
        _ => None,
    }
}

/// A note as SFZ and people write it: a number, or `c#4`. `None` for anything
/// else.
pub fn note(text: &str) -> Option<i32> {
    let text = text.trim();
    if let Ok(n) = text.parse::<i32>() {
        return Some(n);
    }
    let split = text.find(|c: char| c.is_ascii_digit() || c == '-')?;
    let (word, octave) = text.split_at(split);
    let octave: i32 = octave.parse().ok()?;
    let at = letter(word)?;
    ((-3..=12).contains(&octave)).then(|| at + 12 * (octave + 1))
}

/// What `name` says of its sound.
pub fn read(name: &str) -> Read {
    let mut said = Read::default();
    let parts = parts(name);
    for (k, part) in parts.iter().enumerate() {
        let before = if k > 0 { parts[k - 1] } else { "" };
        let next = parts.get(k + 1).copied().unwrap_or("");
        let word = part.to_lowercase();
        let number = next.parse::<u32>().ok().filter(|_| !part.is_empty());
        // After a word that says what it is, a number may stand apart.
        let apart = || {
            parts
                .get(k + 2)
                .filter(|_| next.is_empty())
                .and_then(|n| n.parse().ok())
        };
        let said_number = number.or_else(apart);
        if let (Some(at), Some(octave)) = (letter(part), number) {
            // Not the end of another word, nor a year.
            if before.is_empty() && octave <= 9 && next.len() == 1 {
                said.key = u8::try_from(at + 12 * (octave as i32 + 1))
                    .ok()
                    .filter(|k| *k < 128);
                continue;
            }
        }
        match (word.as_str(), said_number) {
            ("v" | "vel" | "vl" | "velocity" | "layer" | "dyn", Some(n)) if n < 128 => {
                said.hard = Some(Hard::Number(n as u8));
            }
            ("rr" | "take" | "alt" | "var" | "round" | "robin" | "roundrobin", Some(n))
                if n < 100 =>
            {
                said.take = Some(n as u8);
            }
            ("key" | "note" | "midi" | "n" | "k", Some(n)) if n < 128 => said.key = Some(n as u8),
            _ => {}
        }
        let words = [
            &["ppp", "pianissimo"][..],
            &["pp", "ghost"],
            &["p", "soft", "quiet"],
            &["mp"],
            &["mf", "medium", "med", "mid"],
            &["f", "loud", "hard", "forte"],
            &["ff", "fortissimo", "hardest"],
            &["fff"],
        ];
        let rank = words.iter().position(|w| w.contains(&word.as_str()));
        if let (Some(rank), None, None) = (rank, number, said.hard) {
            said.hard = Some(Hard::Word(rank as u8));
        }
        if let (Ok(n), true) = (part.parse::<u32>(), part.len() >= 2 && part.len() <= 3) {
            // A number nobody has claimed.
            if before.is_empty() && next.is_empty() && n < 128 {
                said.number = Some(n as u8);
            }
        }
    }
    // Three digits by themselves are a key even in one name.
    if said.key.is_none() && parts.iter().any(|p| p.len() == 3 && p.starts_with('0')) {
        said.key = said.number;
    }
    said
}

/// How several files are to be laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lay {
    /// By their names, if those say; one to a key if they do not.
    #[default]
    Names,
    /// One to a key from C1.
    Pads,
}

/// Zones for `files`, the first of which is recording `first` in the project's
/// list; and how the map is best shown.
pub fn lay_out(files: &[About], first: u16, how: Lay) -> (Vec<Zone>, Shown) {
    let said: Vec<Read> = files.iter().map(|f| read(&f.name)).collect();
    let key = |k: usize| files[k].root.map(|r| r.0).or(said[k].key);
    let mut keys: Vec<Option<u8>> = (0..files.len()).map(key).collect();
    let most = |keys: &[Option<u8>]| keys.iter().flatten().count() * 2 > files.len();
    if !most(&keys) && files.len() > 1 {
        // Numbers on their own mean keys only if they are not all the same.
        let numbers: Vec<Option<u8>> = said.iter().map(|s| s.key.or(s.number)).collect();
        let mut several: Vec<u8> = numbers.iter().flatten().copied().collect();
        several.sort_unstable();
        several.dedup();
        let spans = several
            .last()
            .zip(several.first())
            .is_some_and(|(a, b)| a - b >= 5);
        if most(&numbers) && several.len() > 1 && spans && several[0] >= 12 {
            keys = numbers;
        }
    }
    if how == Lay::Pads || (files.len() > 1 && !most(&keys)) {
        return (pads(files, first), Shown::Pads);
    }
    let off = octaves(files, &keys);
    let zones: Vec<(Zone, Read)> = files
        .iter()
        .enumerate()
        .map(|(k, file)| {
            let mut zone = file.zone(first + k as u16);
            if let (Some(key), None) = (keys[k], file.root) {
                zone.root = (i32::from(key) + off).clamp(0, 127) as u8;
                zone.tune = match file.heard {
                    Some((heard, tune)) if heard % 12 == zone.root % 12 => tune,
                    _ => 0.0,
                };
            }
            (zone, said[k])
        })
        .collect();
    let shown = match files.len() {
        1 => Shown::Simple,
        _ => Shown::Zones,
    };
    (spread(zones), shown)
}

/// How far off the names' octaves are from what the recordings sound: where
/// most that can be heard agree, and it is a whole number of octaves.
fn octaves(files: &[About], keys: &[Option<u8>]) -> i32 {
    let mut off: Vec<i32> = files
        .iter()
        .zip(keys)
        .filter_map(|(f, k)| Some(i32::from(f.heard?.0) - i32::from((*k)?)))
        .collect();
    off.sort_unstable();
    let Some(&middle) = off.get(off.len() / 2) else {
        return 0;
    };
    let agree = off.iter().filter(|o| **o == middle).count();
    match middle % 12 == 0 && middle.abs() <= 24 && agree * 3 >= off.len() * 2 {
        true => middle,
        false => 0,
    }
}

/// Zones whose roots are known, each given the keys nearest to it, and shared
/// out by how hard and by which take.
fn spread(mut zones: Vec<(Zone, Read)>) -> Vec<Zone> {
    zones.sort_by_key(|(z, r)| (z.root, r.hard, r.take));
    let mut roots: Vec<u8> = zones.iter().map(|z| z.0.root).collect();
    roots.dedup();
    let half = |a: u8, b: u8| (u16::from(a) + u16::from(b)).div_ceil(2) as u8;
    let mut out = Vec::new();
    for (n, root) in roots.iter().enumerate() {
        let low = if n == 0 { 0 } else { half(roots[n - 1], *root) };
        let high = roots
            .get(n + 1)
            .map_or(127, |next| half(*root, *next).max(1) - 1);
        let mut here: Vec<(Zone, Read)> = zones
            .iter()
            .filter(|z| z.0.root == *root)
            .cloned()
            .collect();
        for (z, _) in &mut here {
            (z.low, z.high) = (low, high.max(low));
        }
        by_hardness(&mut here);
        by_take(&mut here);
        out.extend(here.into_iter().map(|h| h.0));
    }
    for (n, z) in out.iter_mut().enumerate() {
        z.id = n as u16;
    }
    out
}

/// Share the velocities out among the zones of one key.
fn by_hardness(here: &mut [(Zone, Read)]) {
    let mut hards: Vec<Hard> = here.iter().filter_map(|h| h.1.hard).collect();
    hards.sort_unstable();
    hards.dedup();
    let many = hards.len();
    if many < 2 {
        return;
    }
    // Numbers over what there could be layers of are velocities themselves.
    let top = match hards[many - 1] {
        Hard::Number(n) if usize::from(n) > many + 8 => Some(n),
        _ => None,
    };
    for (z, r) in here.iter_mut() {
        let Some(k) = r.hard.and_then(|h| hards.iter().position(|x| *x == h)) else {
            continue;
        };
        let edge = |k: usize| match (hards[k], top) {
            _ if k + 1 == many => 127,
            (Hard::Number(n), Some(_)) => n,
            _ => (127 * (k + 1) / many) as u8,
        };
        z.soft = if k == 0 { 0 } else { edge(k - 1).min(126) + 1 };
        z.hard = edge(k).max(z.soft);
    }
}

/// Let zones over the same keys and velocities take turns.
fn by_take(here: &mut [(Zone, Read)]) {
    for k in 0..here.len() {
        let range = |z: &Zone| (z.soft, z.hard);
        let mine = range(&here[k].0);
        let same: Vec<usize> = (0..here.len())
            .filter(|n| range(&here[*n].0) == mine)
            .collect();
        if same.len() > 1 {
            let at = same.iter().position(|n| *n == k).unwrap_or(0);
            here[k].0.turn = [at as u8 + 1, same.len().min(255) as u8];
        }
    }
}

/// Whether a name is a hi-hat's, whose drums stop each other.
fn is_hat(name: &str) -> bool {
    let name = name.to_lowercase();
    let parts = parts(&name);
    ["hihat", "hat", "hats", "hh", "ohh", "chh", "oh", "ch"]
        .iter()
        .any(|h| parts.contains(h))
        || name.contains("hihat")
        || name.contains("hi-hat")
        || name.contains("hi hat")
}

/// The group hats are put in, where there are any: see [`hats`].
pub const HATS: u8 = 1;

/// One file to a key from C1, each played as it was recorded.
fn pads(files: &[About], first: u16) -> Vec<Zone> {
    let hats = files.iter().filter(|f| is_hat(&f.name)).count() > 1;
    files
        .iter()
        .enumerate()
        .zip((FIRST_PAD..128).chain(0..FIRST_PAD))
        .map(|((n, file), key)| Zone {
            id: n as u16,
            sound: first + n as u16,
            group: if hats && is_hat(&file.name) { HATS } else { 0 },
            root: key,
            low: key,
            high: key,
            follow: 0.0,
            whole: true,
            ..Zone::default()
        })
        .collect()
}

/// A group of its own for hats, if any zone of `map` is in it and it is not
/// there.
pub fn hats(map: &mut Map) {
    if map.zones.iter().any(|z| z.group == HATS) && map.groups.len() <= usize::from(HATS) {
        *map.group_mut(HATS) = Group {
            name: "hats".into(),
            choke: 1,
            choked_by: 1,
            ..Group::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<About> {
        let each = |n: &&str| About {
            name: n.to_string(),
            rate: 48_000,
            frames: 1_000,
            ..About::default()
        };
        names.iter().map(each).collect()
    }

    #[test]
    fn notes_are_read_as_people_write_them() {
        for (text, key) in [
            ("60", 60),
            ("c4", 60),
            ("C#3", 49),
            ("Db3", 49),
            ("a-1", 9),
            ("c-1", 0),
            ("g9", 127),
            ("fs2", 42),
        ] {
            assert_eq!(note(text), Some(key), "{text}");
        }
        for text in ["", "x4", "c", "4c", "c4x", "c#", "é3", "c99"] {
            assert_eq!(note(text), None, "{text}");
        }
    }

    #[test]
    fn names_say_what_they_say_and_no_more() {
        let key = |name: &str| read(name).key;
        assert_eq!(key("Piano_C#3"), Some(49));
        assert_eq!(key("Rhodes A2 mf"), Some(45));
        assert_eq!(key("ep-Bb4-soft"), Some(70));
        assert_eq!(key("strings_060_v3"), Some(60));
        assert_eq!(key("Cello note 48"), Some(48));
        for none in [
            "kick",
            "Loop 120",
            "Snare2",
            "Amen Break 1969",
            "808 Bass",
            "Take 5",
        ] {
            assert_eq!(key(none), None, "{none}");
        }
        let said = read("Piano_C#3_v2_rr1");
        assert_eq!((said.hard, said.take), (Some(Hard::Number(2)), Some(1)));
        assert_eq!(read("EP ff A1").hard, Some(Hard::Word(6)));
        assert_eq!(read("EP_F2_p").hard, Some(Hard::Word(2)));
        assert_eq!(read("EP_F2_p").key, Some(41));
    }

    #[test]
    fn a_folder_of_notes_covers_the_keyboard_once() {
        let mut names = Vec::new();
        for note in ["C2", "G2", "C3", "G3", "C4"] {
            for v in 1..=3 {
                for rr in 1..=2 {
                    names.push(format!("Piano_{note}_v{v}_rr{rr}"));
                }
            }
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (zones, shown) = lay_out(&files(&names), 0, Lay::Names);
        assert_eq!((zones.len(), shown), (30, Shown::Zones));
        for key in 0..128 {
            for velocity in 1..128 {
                let here: Vec<_> = zones.iter().filter(|z| z.at(key, velocity) > 0.0).collect();
                assert_eq!(here.len(), 2, "{key} {velocity}");
                assert_eq!((here[0].turn, here[1].turn), ([1, 2], [2, 2]));
            }
        }
        // And the right one: C4 hard is the last pair.
        assert!(zones
            .iter()
            .filter(|z| z.at(60, 127) > 0.0)
            .all(|z| z.sound >= 28));
        // Each says which file it is.
        let top = zones.iter().find(|z| z.sound == 0).unwrap();
        assert_eq!((top.root, top.low, top.high, top.soft), (36, 0, 39, 0));
    }

    #[test]
    fn velocities_words_and_numbers_all_share_the_whole_range() {
        let (zones, _) = lay_out(
            &files(&["a C3 vel40", "a C3 vel90", "a C3 vel127"]),
            0,
            Lay::Names,
        );
        let ranges: Vec<_> = zones.iter().map(|z| (z.soft, z.hard)).collect();
        assert_eq!(ranges, [(0, 40), (41, 90), (91, 127)]);
        let (zones, _) = lay_out(&files(&["b C3 ff", "b C3 p", "b C3 mf"]), 0, Lay::Names);
        let order: Vec<_> = zones.iter().map(|z| z.sound).collect();
        assert_eq!(order, [1, 2, 0]);
        assert_eq!((zones[0].soft, zones[2].hard), (0, 127));
    }

    #[test]
    fn numbers_are_keys_when_they_are_all_different() {
        let (zones, shown) = lay_out(&files(&["fl 48", "fl 60", "fl 72"]), 5, Lay::Names);
        assert_eq!(shown, Shown::Zones);
        assert_eq!(
            zones.iter().map(|z| z.root).collect::<Vec<_>>(),
            [48, 60, 72]
        );
        assert_eq!(zones[0].sound, 5);
    }

    #[test]
    fn drums_go_one_to_a_key_and_hats_stop_each_other() {
        let names = ["01 Kick", "02 Snare", "03 Closed Hat", "04 Open Hat"];
        let (zones, shown) = lay_out(&files(&names), 0, Lay::Names);
        assert_eq!(shown, Shown::Pads);
        assert_eq!(
            zones.iter().map(|z| z.low).collect::<Vec<_>>(),
            [36, 37, 38, 39]
        );
        assert_eq!(
            zones.iter().map(|z| z.group).collect::<Vec<_>>(),
            [0, 0, 1, 1]
        );
        let mut map = Map {
            zones,
            ..Map::default()
        };
        hats(&mut map);
        assert_eq!(map.group(1).choke, 1);
    }

    #[test]
    fn a_library_an_octave_out_is_put_right_by_its_pitch() {
        let mut all = files(&["Pad C2", "Pad C3", "Pad C4"]);
        for (f, heard) in all.iter_mut().zip([48, 60, 72]) {
            f.heard = Some((heard, 4.0));
        }
        let (zones, _) = lay_out(&all, 0, Lay::Names);
        assert_eq!(
            zones.iter().map(|z| z.root).collect::<Vec<_>>(),
            [48, 60, 72]
        );
        assert_eq!(zones[0].tune, 4.0);
    }

    #[test]
    fn one_file_is_an_instrument_with_the_loop_it_came_with() {
        let mut one = files(&["Flute G4"]);
        one[0].looped = Some((100, 900, false));
        let (zones, shown) = lay_out(&one, 0, Lay::Names);
        assert_eq!(shown, Shown::Simple);
        assert_eq!((zones[0].root, zones[0].low, zones[0].high), (67, 0, 127));
        assert_eq!((zones[0].looped, zones[0].loop_end), (Looped::Forward, 900));
    }

    #[test]
    fn no_name_makes_it_fall_over() {
        let mut seed = 5u32;
        for _ in 0..20_000 {
            let name: String = (0..12)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let all = [
                        'C', '#', 'b', '4', '0', '_', ' ', 'v', 'r', '♭', 'é', '-', '9',
                    ];
                    all[(seed >> 16) as usize % all.len()]
                })
                .collect();
            let _ = (read(&name), note(&name));
            lay_out(&files(&[&name, "C3"]), 0, Lay::Names);
        }
    }
}
