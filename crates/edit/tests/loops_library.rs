//! **Every loop there is, as notes and as sound**: what somebody listening to
//! all of them would complain about.
//!
//! The notes are looked at every time, and how soon they are heard. All of the
//! sound takes minutes, so that is ignored and run by hand:
//!
//! ```text
//! cargo test -p applause-edit --test loops_library -- --ignored --nocapture
//! ```

use applause_edit_shared as _;

use std::collections::BTreeMap;
use std::sync::Arc;

use applause_edit::loops::cast::{cast, preset, rows};
use applause_edit::loops::catalogue::entries;
use applause_edit::loops::place::{place, Onto};
use applause_edit::loops::sound::Sounds;
use applause_edit::loops::{
    Chair, Changes, Form, Ground, Kind, PartKind, PatternNote, Recipe, HOME,
};
use applause_model::document::{Command, Document};
use applause_model::harmony::Key;
use applause_model::note::NoteCommand;
use applause_model::plugin::BuiltinId;
use applause_model::tempo::TempoCommand;
use applause_model::TransientCommand;
use applause_session::{strings, winds, Config, Session};
use applause_time::{MusicalTime, TempoMap};

/// A song in the meter of the recipe, at a tempo it is for.
fn song(r: &Recipe) -> Document {
    let mut doc = Document::default();
    let (numer, denom) = r.meter().unwrap_or((4, 4));
    doc.apply(TempoCommand::Set { bpm: tempo(r) });
    doc.apply(TempoCommand::SetTimeSignature {
        at: MusicalTime::ZERO,
        numer,
        denom,
    });
    doc
}

/// The middle of the tempos it is for: for somebody on their own, those of the
/// first section they are in.
fn tempo(r: &Recipe) -> f64 {
    let own = r.tempo().or_else(|| {
        let who = |r: &Recipe, c| r.player(c).map(|p| p.id);
        let mut sections = entries().iter().filter(|e| e.kind == Kind::Section);
        sections.find_map(|e| {
            let s = Recipe::new(e.id);
            let theirs = [Chair::Bass, Chair::Chords].map(|c| who(&s, c));
            theirs.contains(&who(r, r.chairs()[0])).then(|| s.tempo())?
        })
    });
    own.map_or(110.0, |(a, b)| f64::from(a + b) / 2.0)
}

fn over(r: &Recipe, key: &str) -> Recipe {
    let key = Key::parse(key).unwrap_or(HOME);
    let mut r = r.clone();
    r.changes = Some(Changes::new(r.suits(key.mode.is_minor()), key));
    assert_eq!(r.changes.as_ref().unwrap().key(), key);
    r
}

fn ground(tempo: &TempoMap) -> Ground {
    let nothing = applause_edit::harmony::Analysis {
        chords: vec![],
        keys: vec![],
        tracks: vec![],
    };
    Ground::new(tempo, Arc::new(nothing))
}

/// Twice round, and where it ends.
fn played(r: &Recipe) -> (Vec<(Chair, Vec<PatternNote>)>, Ground, MusicalTime) {
    let doc = song(r);
    let g = ground(&doc.tempo);
    let bars: u32 = g.lap(r, MusicalTime::ZERO).iter().map(|p| p.1).sum();
    let end = g.bars(MusicalTime::ZERO, bars * 2);
    let notes = g.write(r, MusicalTime::ZERO, MusicalTime::ZERO, end);
    (notes, g, end)
}

/// What is wrong with the notes of one entry.
fn complaints(r: &Recipe) -> Vec<String> {
    let mut out = Vec::new();
    let (parts, g, end) = played(r);
    let bar = g.bars(MusicalTime::ZERO, 1).0;
    let bars = end.0 / bar;
    for (chair, notes) in &parts {
        let who = chair.name();
        if notes.is_empty() {
            out.push(format!("{who}: silent"));
            continue;
        }
        if let Some(n) = notes.iter().find(|n| n.len.0 < 30) {
            out.push(format!("{who}: a note of {} ticks", n.len.0));
        }
        if notes.iter().any(|n| n.at + n.len > end) {
            out.push(format!("{who}: a note goes on past the end"));
        }
        if notes.iter().any(|n| !(0.02..=1.0).contains(&n.velocity)) {
            out.push(format!("{who}: a note nobody can hear, or too loud"));
        }
        // The same note struck twice at once, or before it is let go.
        let mut held: BTreeMap<u8, MusicalTime> = BTreeMap::new();
        let mut twice = 0;
        for n in notes.iter().filter(|_| *chair != Chair::Drums) {
            if held.get(&n.pitch).is_some_and(|to| *to > n.at) {
                twice += 1;
            }
            held.insert(n.pitch, n.at + n.len);
        }
        if twice > 0 {
            out.push(format!("{who}: {twice} notes struck while they are held"));
        }
        let (lo, hi) = notes
            .iter()
            .fold((127, 0), |(l, h), n| (n.pitch.min(l), n.pitch.max(h)));
        match chair {
            Chair::Drums => {
                if !(35..=87).contains(&lo) || hi > 87 {
                    out.push(format!("{who}: {lo}..{hi} are not all drums"));
                }
            }
            Chair::Bass => {
                // A five-string's B up to a guitar's middle.
                if lo < 23 || hi > 67 {
                    out.push(format!("{who}: {lo}..{hi}"));
                }
            }
            Chair::Chords => {
                // A piano's left hand up to a synth lead.
                if lo < 33 || hi > 96 {
                    out.push(format!("{who}: {lo}..{hi}"));
                }
            }
        }
        let quiet = (0..bars)
            .filter(|b| {
                let (a, z) = (b * bar, (b + 1) * bar);
                !notes.iter().any(|n| n.at.0 < z && (n.at + n.len).0 > a)
            })
            .count() as i64;
        if quiet * 4 > bars {
            out.push(format!("{who}: nothing in {quiet} bars of {bars}"));
        }
    }
    let part = |c: Chair| parts.iter().find(|p| p.0 == c).map(|p| &p.1);
    if let (Some(bass), Some(chords)) = (part(Chair::Bass), part(Chair::Chords)) {
        // A semitone (or a ninth) between them, for longer than a passing note.
        let mut clash = 0;
        for b in bass {
            for c in chords {
                let long = (b.at + b.len).min(c.at + c.len) - b.at.max(c.at);
                if long.0 >= 1440 && (c.pitch as i32 - b.pitch as i32).rem_euclid(12) == 1 {
                    clash += long.0;
                }
            }
        }
        if clash * 20 > end.0 {
            let share = clash * 100 / end.0;
            out.push(format!(
                "bass and chords a semitone apart for {share}% of it"
            ));
        }
    }
    out
}

/// Whether the bar after each fill lands: something low or loud on its first
/// beat.
fn lands(r: &Recipe) -> Vec<String> {
    let (parts, g, _) = played(r);
    let Some((_, drums)) = parts.iter().find(|p| p.0 == Chair::Drums) else {
        return vec![];
    };
    let bar = g.bars(MusicalTime::ZERO, 1).0;
    let lap = g.lap(r, MusicalTime::ZERO);
    let mut at = 0;
    let mut out = Vec::new();
    for (kind, bars) in &lap {
        at += i64::from(*bars) * bar;
        if *kind == PartKind::Fill {
            let hit = drums.iter().any(|n| (n.at.0 - at).abs() < 240);
            if !hit {
                out.push(format!(
                    "nothing on the beat after the fill at bar {}",
                    at / bar
                ));
            }
        }
    }
    out
}

/// Nothing that is wrong with any of them. Over changes in several keys,
/// because what is in range in C may not be in B.
#[test]
fn every_entry_is_something_a_band_could_play() {
    let mut wrong: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in entries() {
        let r = Recipe::new(e.id);
        let keys: &[&str] = match e.kind {
            Kind::Groove => &["C"],
            _ => &["C", "F#", "Bb", "B", "Am", "Ebm", "G#m"],
        };
        for key in keys {
            let r = over(&r, key);
            let mut said = complaints(&r);
            if *key == keys[0] {
                said.extend(lands(&r));
            }
            for s in said {
                wrong
                    .entry(format!("{}: {s}", e.id))
                    .or_default()
                    .push(key.to_string());
            }
        }
    }
    for (what, keys) in &wrong {
        println!("{what} ({})", keys.join(" "));
    }
    assert!(wrong.is_empty(), "{} complaints", wrong.len());
}

/// The lowest and the highest note an instrument with a preset on it has a
/// string or a key for.
fn compass(instrument: BuiltinId, sets: &[(u32, f32)]) -> (u8, u8) {
    match instrument {
        BuiltinId::Strings => {
            let mut v = strings::params::Values::default();
            for &(id, x) in sets {
                v.set(id, x);
            }
            match v.hands() {
                strings::params::Hands::Neck => {
                    // One above the last fret is that one bent, unless the key
                    // says how to play and is no note.
                    let bent = v.highest() + 1;
                    let says = strings::ways::switches(&v).any(|s| s.0 == bent);
                    (v.lowest(), bent - u8::from(says))
                }
                _ => (v.lowest(), 127),
            }
        }
        BuiltinId::Winds => winds::params::Values::of(sets).range(),
        _ => (0, 127),
    }
}

/// There is a row for every bass line and chord part and for nothing else, and
/// none of them is a preset that may still be changed out of recognition.
#[test]
fn everybody_is_cast_once() {
    let mut ids: Vec<&str> = rows().map(|r| r.0).collect();
    let players = |k| matches!(k, Kind::Bass | Kind::Comp);
    let mut want: Vec<&str> = entries()
        .iter()
        .filter(|e| players(e.kind))
        .map(|e| e.id)
        .collect();
    ids.sort_unstable();
    want.sort_unstable();
    assert_eq!(ids, want);
    for (id, _, name, _) in rows() {
        let left_out = ["Razor Wing", "Hard Snare", "Shut Hat", "Between Stations"];
        assert!(!left_out.contains(name), "{id}: {name}");
    }
}

/// Every bass line and every chord part is played on a preset that is there,
/// which has every note that is written for it, by itself and in whatever
/// section it is the player of.
#[test]
fn everybody_has_an_instrument_that_reaches_every_note() {
    const KEYS: [&str; 24] = [
        "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B", "Cm", "C#m", "Dm", "Ebm",
        "Em", "Fm", "F#m", "Gm", "G#m", "Am", "Bbm", "Bm",
    ];
    let mut wrong = Vec::new();
    for e in entries().iter().filter(|e| e.kind != Kind::Groove) {
        let r = Recipe::new(e.id);
        for chair in r.chairs().into_iter().filter(|c| *c != Chair::Drums) {
            let who = r.player(chair).unwrap().id;
            let Some((on, name, _)) = cast(who) else {
                wrong.push(format!("{who} is played on nothing"));
                continue;
            };
            let Some((sets, _)) = preset(on, name) else {
                wrong.push(format!("{who}: there is no {on:?} called {name}"));
                continue;
            };
            let (low, high) = compass(on, &sets);
            for key in KEYS {
                let (parts, ..) = played(&over(&r, key));
                let part = parts.iter().find(|p| p.0 == chair);
                let out = part.map(|p| p.1.iter().filter(|n| !(low..=high).contains(&n.pitch)));
                if let Some(n) = out.and_then(|mut out| out.next()) {
                    let pitch = n.pitch;
                    wrong.push(format!(
                        "{} in {key}: {name} goes from {low} to {high}, and here is {pitch}",
                        e.id
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What [`render`] found.
struct Heard {
    peak: f32,
    /// Over the whole, in LUFS.
    loud: f32,
    /// Two seconds after the last note.
    after: f32,
    out: Vec<f32>,
}

/// An entry, put in a song of its own and played from the top, offline.
fn render(r: &Recipe, sounds: &Sounds) -> Heard {
    let rate = 48_000.0;
    let mut s = Session::new(Config {
        sample_rate: rate,
        ..Config::default()
    });
    let doc = song(r);
    s.edit(TempoCommand::Set { bpm: tempo(r) });
    let (numer, denom) = r.meter().unwrap_or((4, 4));
    let at = MusicalTime::ZERO;
    s.edit(TempoCommand::SetTimeSignature { at, numer, denom });
    let g = ground(&doc.tempo);
    let bars = g.lap(r, at).iter().map(|p| p.1).sum();
    let len = g.bars(at, bars);
    let placed = place(&doc, &g, r, (at, len), Onto::New, sounds, s.ids()).unwrap();
    s.edit_all(placed.commands);
    s.transport(TransientCommand::Play);
    let frames = doc.tempo.ticks_to_samples(len, rate as u32) as usize;
    let mut out = Vec::new();
    let mut after = 0.0f32;
    let mut loud = f32::MIN;
    while out.len() / 2 < frames + 4 * rate as usize {
        let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
        s.render(&mut l, &mut r);
        s.poll();
        if out.len() / 2 > frames + 3 * rate as usize {
            after = l.iter().chain(&r).fold(after, |p, s| p.max(s.abs()));
        }
        if out.len() / 2 < frames {
            loud = s.loudness().2;
        }
        out.extend(l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]));
    }
    let peak = out.iter().fold(0.0f32, |p, s| p.max(s.abs()));
    Heard {
        peak,
        loud,
        after,
        out,
    }
}

/// How loud an entry of a kind is, in LUFS, over its own changes.
///
/// A bass by itself is at 25 below full scale and the chords a little under
/// it, at 26.5; one that the style hangs on, a sub or a wall of guitars, is a
/// decibel or so over that. Drums are as dense as the groove is, from a ballad
/// with brushes to a blast beat.
fn kinds_level(kind: Kind) -> std::ops::RangeInclusive<f32> {
    match kind {
        Kind::Bass => -26.0..=-23.0,
        Kind::Comp => -27.5..=-24.0,
        Kind::Section => -24.0..=-16.0,
        Kind::Groove => -40.0..=-14.0,
    }
}

/// The bands that come nearest to it, each in the key where it is nearest: out of
/// all of them in three keys.
#[test]
fn the_fullest_bands_do_not_clip() {
    let fullest = [
        ("section/idm", "Am"),
        ("section/cha-cha", "Am"),
        ("section/slap", "F#"),
        ("section/disco", "F#"),
        ("section/second-line", "C"),
    ];
    for (id, key) in fullest {
        let h = render(&over(&Recipe::new(id), key), &Sounds::Builtin);
        println!("{id} in {key}: peak {:.2}, {:.1} LUFS", h.peak, h.loud);
        assert!(h.peak < 0.98, "{id} in {key}: {:.2}", h.peak);
        assert!(kinds_level(Kind::Section).contains(&h.loud));
    }
}

#[test]
#[ignore = "takes minutes: see the module"]
fn every_entry_sounds() {
    let mut wrong = Vec::new();
    let mut loud: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for e in entries() {
        let r = over(&Recipe::new(e.id), "C");
        let h = render(&r, &Sounds::Builtin);
        let group = match e.kind {
            Kind::Groove => format!("drums {}", e.family()),
            _ => format!("{:?}", e.kind),
        };
        loud.entry(group).or_default().push(h.loud);
        let mut say = |s: String| wrong.push(format!("{}: {s}", e.id));
        if !kinds_level(e.kind).contains(&h.loud) {
            say(format!("{:.1} LUFS", h.loud));
        }
        if h.peak > 1.0 {
            say(format!("clips: peak {:.2}", h.peak));
        }
        // A ride that is still dying away is let be.
        if h.after > 0.003 {
            say(format!(
                "still sounding three seconds after it ended: {:.3}",
                h.after
            ));
        }
        if !h.out.iter().all(|s| s.is_finite()) {
            say("not a number".into());
        }
    }
    for (group, all) in &loud {
        let mean = all.iter().sum::<f32>() / all.len() as f32;
        let lo = all.iter().copied().fold(f32::MAX, f32::min);
        let hi = all.iter().copied().fold(f32::MIN, f32::max);
        println!(
            "{group}: {} of them, {mean:.1} LUFS ({lo:.1} to {hi:.1})",
            all.len()
        );
    }
    for w in &wrong {
        println!("{w}");
    }
    assert!(wrong.is_empty(), "{} complaints", wrong.len());
}

/// How many milliseconds one note of an entry takes to be half as loud as it
/// gets, and how many it lasts in the part. The note is the one of middling
/// length, as it is placed, and is held for a second here.
fn speaks(r: &Recipe) -> (f64, f64) {
    let rate = 48_000.0;
    let mut s = Session::new(Config {
        sample_rate: rate,
        ..Config::default()
    });
    let doc = song(r);
    let at = MusicalTime::ZERO;
    let g = ground(&doc.tempo);
    let bars = g.lap(r, at).iter().map(|p| p.1).sum();
    let span = (at, g.bars(at, bars));
    let placed = place(&doc, &g, r, span, Onto::New, &Sounds::Builtin, s.ids()).unwrap();
    s.edit_all(placed.commands);
    s.edit(TempoCommand::Set { bpm: tempo(r) });
    let (track, clip) = placed.clips[0];
    let mut notes: Vec<_> = s.document().tracks[0].clips[0]
        .notes
        .iter()
        .cloned()
        .collect();
    notes.sort_by_key(|n| (n.len, n.pitch));
    let one = notes.swap_remove(notes.len() / 2);
    let mut only: Vec<Command> = (notes.iter())
        .map(|n| {
            NoteCommand::Remove {
                track,
                clip,
                note: n.id,
            }
            .into()
        })
        .collect();
    let second = MusicalTime((MusicalTime::BEAT.0 as f64 * tempo(r) / 60.0) as i64);
    let (note, len) = (one.id, second);
    let (pitch, start) = (one.pitch, at);
    only.push(
        NoteCommand::Move {
            track,
            clip,
            note,
            pitch,
            start,
        }
        .into(),
    );
    only.push(
        NoteCommand::Resize {
            track,
            clip,
            note,
            len,
        }
        .into(),
    );
    s.edit_all(only);
    s.transport(TransientCommand::Play);
    let mut power = Vec::new();
    while power.len() < rate as usize {
        let (mut l, mut r) = ([0.0f32; 480], [0.0f32; 480]);
        s.render(&mut l, &mut r);
        s.poll();
        power.extend(l.iter().zip(&r).map(|(l, r)| l * l + r * r));
    }
    // In windows of twenty-five milliseconds, every five.
    let loud = |w: &[f32]| (w.iter().sum::<f32>() / w.len() as f32).sqrt();
    let loud: Vec<f32> = power.windows(1200).step_by(240).map(loud).collect();
    let most = loud.iter().fold(0.0f32, |a, b| a.max(*b));
    let half = loud.iter().position(|v| *v > 0.5 * most).unwrap();
    let lasts = one.len.0 as f64 / MusicalTime::BEAT.0 as f64 * 60_000.0 / tempo(r);
    (half as f64 * 5.0 + 12.5, lasts)
}

/// A slow bow or a pad that swells is no use for sixteenths: everybody is well
/// under way before a note of theirs is over.
#[test]
fn everybody_speaks_before_the_note_is_over() {
    let mut all: Vec<(f64, String)> = Vec::new();
    for e in entries() {
        if matches!(e.kind, Kind::Bass | Kind::Comp) {
            let (takes, lasts) = speaks(&over(&Recipe::new(e.id), "C"));
            let said = format!("{}: {takes:.0} ms of a note of {lasts:.0}", e.id);
            all.push((takes / lasts, said));
        }
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, said) in &all[..12] {
        println!("{said}");
    }
    assert!(all[0].0 < 0.65, "{}", all[0].1);
}

/// A dozen to listen to: `LOOPS_OUT=/some/folder`, and the same test.
#[test]
#[ignore = "writes files: see the module"]
fn write_some_to_listen_to() {
    let Some(dir) = std::env::var_os("LOOPS_OUT").map(std::path::PathBuf::from) else {
        return;
    };
    use PartKind::*;
    let song = |parts: &[(PartKind, u32)]| Form::Song(parts.to_vec());
    let full = song(&[
        (Intro, 1),
        (Main, 7),
        (Fill, 1),
        (Bridge, 4),
        (Main, 7),
        (Fill, 1),
    ]);
    let broken = song(&[(Main, 7), (Fill, 1), (Break, 2), (Build, 2), (Main, 8)]);
    let list: Vec<(&str, &str, Form)> = entries()
        .iter()
        .filter(|e| e.kind == Kind::Section)
        .filter_map(|e| {
            let (key, form) = match e.genre {
                "Country/Two-step" => ("G", full.clone()),
                "Jazz/Swing" => ("F", Form::Main),
                "Jazz/Stride" => ("Bb", Form::Main),
                "Funk/Classic" => ("Em", broken.clone()),
                "Hip Hop/Boom Bap" => ("Dm", Form::Main),
                "House/Classic" => ("Am", broken.clone()),
                "Drum & Bass/Liquid" => ("Fm", broken.clone()),
                "Reggae/Roots" => ("A", full.clone()),
                "Latin/Salsa" => ("Cm", full.clone()),
                "Brazilian/Bossa Nova" => ("D", Form::Main),
                "Rock/Punk" => ("E", full.clone()),
                "Metal/Thrash" => ("Em", broken.clone()),
                "Soul/Motown" => ("Eb", full.clone()),
                "Afro/Highlife" => ("C", full.clone()),
                _ => return None,
            };
            Some((e.id, key, form))
        })
        .collect();
    let mut index = String::new();
    let mut seen: Vec<&str> = vec![];
    for (id, key, form) in list {
        let mut r = over(&Recipe::new(id), key);
        if seen.contains(&r.genre()) {
            continue;
        }
        r.form = form;
        let genre = r.genre().to_string();
        let h = render(&r, &Sounds::Builtin);
        let name = format!("{}.wav", id.replace('/', "-"));
        let (l, rr): (Vec<f32>, Vec<f32>) = h.out.chunks(2).map(|c| (c[0], c[1])).unzip();
        applause_session_wav(&dir.join(&name), &l, &rr);
        let what: Vec<String> = g_lap(&r)
            .iter()
            .map(|(k, n)| format!("{} {n}", k.name()))
            .collect();
        index += &format!(
            "{name}\n    {} ({genre}), in {key} over {}, {:.0} bpm\n    {}\n",
            r.name(),
            r.changes.as_ref().unwrap().progression().name,
            tempo(&r),
            what.join(", "),
        );
        seen.push(entries().iter().find(|e| e.id == id).unwrap().genre);
    }
    std::fs::write(dir.join("index.txt"), index).unwrap();
}

fn g_lap(r: &Recipe) -> Vec<(PartKind, u32)> {
    ground(&song(r).tempo).lap(r, MusicalTime::ZERO)
}

/// Sixteen-bit stereo, with nothing to depend on.
fn applause_session_wav(path: &std::path::Path, l: &[f32], r: &[f32]) {
    let mut out = Vec::with_capacity(44 + l.len() * 4);
    let bytes = (l.len() * 4) as u32;
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    for v in [1u16, 2] {
        out.extend(v.to_le_bytes());
    }
    for v in [48_000u32, 48_000 * 4] {
        out.extend(v.to_le_bytes());
    }
    for v in [4u16, 16] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for (l, r) in l.iter().zip(r) {
        for s in [l, r] {
            out.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, out).unwrap();
}
