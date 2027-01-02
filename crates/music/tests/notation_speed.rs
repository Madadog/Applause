//! **What writing music out costs**: reading a whole song, engraving all of
//! it, and what an edit asks for again.
//!
//! The numbers are a benchmark, run by hand:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-music --test
//! notation_speed -- --ignored --nocapture`.
//! The test beside it holds what makes an edit cheap, counted rather than
//! timed.

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_music::notation::engrave::{ink, Around};
use applause_music::notation::space::{least, merge, rough, set};
use applause_music::notation::{bars, Bar, NoteRef, Options, Part, Played};
use applause_time::{MusicalTime, TempoMap, PPQN};

/// One part of a song: comping, arpeggios in sixteenths and triplets, a bass,
/// and a tune with gaps, none of it quite in time.
fn part(t: u64, bars: i64) -> Vec<Played> {
    let mut out = Vec::new();
    let mut put = |at: i64, len: i64, pitch: u8| {
        let i = out.len() as u64;
        let sloppy = (i * 7919 + t * 131) % 97;
        out.push(Played {
            id: NoteRef { clip: t, note: i },
            at: MusicalTime(at + sloppy as i64),
            len: MusicalTime((len - 60).max(40)),
            pitch,
            string: None,
        });
    };
    let chords = [[0u8, 4, 7], [9, 12, 16], [5, 9, 12], [7, 11, 14]];
    for b in 0..bars {
        let (at, c) = (b * PPQN * 4, chords[b as usize % 4]);
        let s = PPQN / 4;
        match t % 4 {
            0 => (0..4).for_each(|i| c.iter().for_each(|p| put(at + i * PPQN, PPQN, 60 + p))),
            1 if b % 3 == 2 => {
                (0..12).for_each(|i| put(at + i * PPQN / 3, PPQN / 3, 60 + c[i as usize % 3]))
            }
            1 => (0..16).for_each(|i| put(at + i * s, s, 60 + c[i as usize % 3])),
            2 => (0..8).for_each(|i| put(at + i * s * 2, s * 2, 36 + c[0])),
            _ => (0..6).for_each(|i| put(at + i * s * 2, s * 2, 73 + c[i as usize % 3])),
        }
    }
    out.sort_by_key(|n| (n.at, n.pitch));
    out
}

fn song_bars(n: i64) -> Vec<Bar> {
    bars(&TempoMap::default(), &[], MusicalTime(PPQN * 4 * n - 1))
}

/// Everything drawing one bar of one part takes, at a width of its own.
fn engrave(p: &mut Part, b: usize, bars: &[Bar]) -> usize {
    let mut cols = Vec::new();
    let shaped: Vec<_> = (0..p.clefs().len()).map(|s| p.bar(b, s, bars)).collect();
    shaped.iter().for_each(|s| merge(&mut cols, &s.cols));
    let width = least(&cols, 0.0) * 1.3;
    let x = set(&cols, bars[b].len, 0.0, width, true);
    let (mut marks, mut heads) = (Vec::new(), Vec::new());
    let around = Around {
        width,
        ..Default::default()
    };
    for s in &shaped {
        let own: Vec<f32> = (s.cols.iter())
            .map(|c| x[cols.partition_point(|m| m.at < c.at)])
            .collect();
        ink(s, &own, around, &mut marks, &mut heads);
    }
    marks.len()
}

#[test]
fn an_edited_note_has_its_own_bar_written_again_and_no_other() {
    let bars = song_bars(64);
    let mut notes = part(1, 64);
    let mut p = Part::default();
    p.read(&notes, &bars, &[], &Options::default());
    (0..64).for_each(|b| {
        engrave(&mut p, b, &bars);
    });
    let was = p.written;
    assert!(was >= 64);
    let i = notes.iter().position(|n| n.at.0 > PPQN * 4 * 30).unwrap();
    notes[i + 5].pitch += 2;
    p.read(&notes, &bars, &[], &Options::default());
    (0..64).for_each(|b| {
        engrave(&mut p, b, &bars);
    });
    // Its bar, and the next if an accidental there changed: on either staff.
    assert!(p.written - was <= 4, "{} bars", p.written - was);
}

#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn what_it_costs() {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    for (name, tracks, n) in [
        ("song   5 x 16 bars", 5, 16),
        ("song  12 x  4 min ", 12, 120),
        ("huge  50 x 10 min ", 50, 300),
    ] {
        let bars = song_bars(n);
        let songs: Vec<Vec<Played>> = (0..tracks).map(|t| part(t, n)).collect();
        let count: usize = songs.iter().map(Vec::len).sum();
        let mut parts: Vec<Part> = (0..tracks).map(|_| Part::default()).collect();

        let from = clock::now();
        for (p, notes) in parts.iter_mut().zip(&songs) {
            p.read(notes, &bars, &[], &Options::default());
        }
        let read = from.elapsed();

        let from = clock::now();
        let mut starts = Vec::new();
        let mut wide = 0.0;
        for (b, bar) in bars.iter().enumerate() {
            starts.clear();
            parts.iter().for_each(|p| p.starts(b, bar, &mut starts));
            starts.sort_unstable();
            starts.dedup();
            wide += rough(&starts, bar.len);
        }
        assert!(wide > 0.0);
        let breaks = from.elapsed();

        let from = clock::now();
        let mut marks = 0;
        for p in &mut parts {
            marks += (0..bars.len()).map(|b| engrave(p, b, &bars)).sum::<usize>();
        }
        let all = from.elapsed();

        let mut notes = songs[1].clone();
        let mid = notes.len() / 2;
        notes[mid].pitch += 1;
        let bar = (notes[mid].at.0 / (PPQN * 4)) as usize;
        let from = clock::now();
        parts[1].read(&notes, &bars, &[], &Options::default());
        let again = from.elapsed();
        (bar.saturating_sub(5)..(bar + 5).min(bars.len())).for_each(|b| {
            engrave(&mut parts[1], b, &bars);
        });
        let edit = from.elapsed();
        println!(
            "{name} {count:6} notes: read {:6.2} ms, line breaks {:5.2} ms, engrave all \
             {:7.2} ms ({marks} marks); one edit {:.3} ms, of which reading {:.3} ms",
            ms(read),
            ms(breaks),
            ms(all),
            ms(edit),
            ms(again),
        );
    }
}

/// The fingering goes through the whole part after every edit, so ten minutes of
/// a busy one has to be worked out in about a frame.
#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn what_tablature_costs() {
    use applause_music::notation::Tab;
    let bars = song_bars(300);
    let neck = Tab::of(&[40, 45, 50, 55, 59, 64], 0).neck();
    for (name, t) in [("chords", 0), ("sixteenths", 1), ("bass line", 2)] {
        let notes = part(t, 300);
        for neck in [None, neck] {
            let how = Options { neck, ..Options::default() };
            let start = std::time::Instant::now();
            Part::default().read(&notes, &bars, &[], &how);
            let took = start.elapsed().as_secs_f64() * 1000.0;
            println!("{name}, {} notes, tablature {}: {took:.1} ms", notes.len(), neck.is_some());
        }
    }
}
