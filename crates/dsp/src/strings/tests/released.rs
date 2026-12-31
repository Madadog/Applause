//! Every key that comes up lets go of its string, however it was played: from
//! a keyboard, everything that happened between one block and the next lands on
//! the first sample of the next, so a quick tap is a note that begins and ends
//! at once.

use applause_plugin::{mark_events, NoteEvent, Plugin};

use super::play::*;
use crate::strings::instruments::INSTRUMENTS;
use crate::strings::params::param as p;
use crate::strings::StringPlayer;

const BLOCK: usize = 512;

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    }
}

fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame: 0, pitch, channel: 0 }
}

/// `name` with `sets`, played a block at a time and then left alone for a
/// second: what it still takes to be held.
fn played(name: &str, sets: &[(u32, f32)], blocks: &[Vec<NoteEvent>]) -> (usize, usize) {
    after(name, sets, blocks).holding()
}

/// The same, and whatever else it still does as if a key were down.
fn left(name: &str, sets: &[(u32, f32)], blocks: &[Vec<NoteEvent>]) -> Vec<String> {
    let s = after(name, sets, blocks);
    let mut left = s.left_on(1e-4);
    if s.holding() != (0, 0) {
        left.push(format!("holding {:?}", s.holding()));
    }
    left
}

fn after(name: &str, sets: &[(u32, f32)], blocks: &[Vec<NoteEvent>]) -> StringPlayer {
    let mut s = StringPlayer::new();
    let mut all = named(name).params();
    all.extend(sets);
    s.load(&all);
    s.prepare(RATE as f32, BLOCK);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    for b in blocks {
        s.process(&mut l, &mut r, b);
    }
    for _ in 0..RATE as usize / BLOCK {
        s.process(&mut l, &mut r, &[]);
    }
    s
}

#[test]
fn a_quick_tap_lets_go_and_so_does_what_is_played_after_it() {
    for overlap in [1.0, 2.0] {
        // The tap; then a note played over another, which went back to the
        // tapped key as if it were still down, and stayed there.
        let blocks = [
            vec![on(52), off(52)],
            vec![],
            vec![on(48)],
            vec![on(50)],
            vec![off(50)],
            vec![off(48)],
        ];
        let held = played("Electric, Neck Pickup", &[(p::OVERLAP, overlap)], &blocks);
        assert_eq!(held, (0, 0), "overlap {overlap}");
    }
}

/// The same few tricks, at random, on every instrument there is and in every
/// way it can take notes that overlap.
#[test]
fn nothing_is_left_held_by_anything_a_keyboard_can_say() {
    let mut dice = 0x2545_F491_4F6C_DD1Du64;
    let mut roll = |n: u64| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        dice % n
    };
    let mut stuck = Vec::new();
    for i in INSTRUMENTS {
        let (low, high) = range(&values(i));
        let (low, high) = (low.max(21), high.clamp(low.max(21) + 1, 108));
        for overlap in [None, Some(0.0), Some(1.0), Some(2.0)] {
            let mut blocks = vec![Vec::new(); 96];
            let mut down: Vec<u8> = Vec::new();
            for (k, b) in blocks.iter_mut().enumerate().take(80) {
                let key = low + roll(u64::from(high - low)) as u8;
                match roll(6) {
                    // A tap.
                    0 => b.extend([on(key), off(key)]),
                    // Up, and down again at once.
                    1 if !down.is_empty() => {
                        let k = down[roll(down.len() as u64) as usize];
                        b.extend([off(k), on(k)]);
                    }
                    // Down again before it was up.
                    2 if !down.is_empty() => {
                        let k = down[roll(down.len() as u64) as usize];
                        b.extend([on(k), off(k), on(k)]);
                    }
                    3 if !down.contains(&key) => {
                        b.push(on(key));
                        down.push(key);
                    }
                    _ if !down.is_empty() => {
                        let k = down.remove(roll(down.len() as u64) as usize);
                        b.push(off(k));
                    }
                    _ => {}
                }
                if k % 16 == 15 {
                    b.extend(down.drain(..).map(off));
                }
            }
            blocks[80].extend(down.drain(..).map(off));
            let sets: Vec<_> = overlap.map(|o| (p::OVERLAP, o)).into_iter().collect();
            let held = played(i.name, &sets, &blocks);
            if held != (0, 0) {
                stuck.push(format!("{} {overlap:?}: {held:?}", i.name));
            }
        }
    }
    assert!(stuck.is_empty(), "{stuck:#?}");
}

#[test]
fn the_strings_knocked_beside_a_note_are_not_held() {
    // Those of a metal rhythm guitar: each stroke knocks the next string too.
    let blocks = [vec![on(40)], vec![], vec![], vec![off(40)]];
    assert_eq!(played("Thrash Rhythm", &[], &blocks), (0, 0));
}

#[test]
fn a_riff_played_again_after_the_rate_changes_goes_on() {
    // A riff goes down again if there was time to since the last stroke: that
    // was counted from before the count began again, and did not go.
    let mut s = StringPlayer::new();
    s.load(&named("Hard Rock Crunch").params());
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    for rate in [RATE, 44_100.0] {
        s.prepare(rate as f32, BLOCK);
        for b in [
            vec![on(40)],
            vec![],
            vec![off(40)],
            vec![on(45)],
            vec![off(45)],
        ] {
            s.process(&mut l, &mut r, &b);
        }
    }
    assert_eq!(s.holding(), (0, 0));
}

/// `key` down with `mark` written on it.
fn marked(key: u8, mark: &str) -> Vec<NoteEvent> {
    let mut all: Vec<NoteEvent> = mark_events(key, mark).collect();
    all.push(on(key));
    all
}

#[test]
fn the_strings_raked_on_the_way_to_a_note_are_not_held() {
    // They are muted, and fall silent before they would be let go of.
    for key in [52, 57, 64] {
        let blocks = [marked(key, "rake"), vec![], vec![], vec![off(key)]];
        assert_eq!(
            played("Electric, Neck Pickup", &[], &blocks),
            (0, 0),
            "{key}"
        );
    }
}

#[test]
fn a_magnet_lets_go_of_a_string_whenever_the_note_ends() {
    // Let go of before it had pushed the string as far as it was to and let
    // ring, written short, falling off the neck, lifted as the next string of
    // a sweep sounds, and stopped by everybody stopping.
    let cc = |controller| NoteEvent::Cc {
        frame: 0,
        controller,
        value: 0,
        channel: 0,
    };
    let quick = [marked(52, "ring"), vec![off(52)]];
    let short = [
        marked(52, "short"),
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![off(52)],
    ];
    let falls = [marked(57, "fall"), vec![], vec![], vec![off(57)]];
    let mut stopped = vec![vec![]; 30];
    (stopped[0], stopped[20], stopped[29]) = (marked(52, ""), vec![cc(123)], vec![off(52)]);
    let mut sweep = vec![vec![]; 30];
    sweep[0] = [
        marked(52, "sweep"),
        marked(55, "sweep"),
        marked(59, "sweep"),
    ]
    .concat();
    sweep[29] = vec![off(52), off(55), off(59)];
    let mut stuck = Vec::new();
    for blocks in [&quick[..], &short, &falls, &sweep, &stopped] {
        let left = left("Everlasting Guitar", &[], blocks);
        if !left.is_empty() {
            stuck.push(format!("{left:?} after {blocks:?}"));
        }
    }
    assert!(stuck.is_empty(), "{stuck:#?}");
}

#[test]
fn a_harmonic_under_the_bar_stays_where_the_bar_has_it() {
    // A harmonic is steered from where its string is stopped. Where that was
    // moved to, as a long way down is, the bar was taken again from there.
    let mut s = StringPlayer::new();
    let mut all = named("Shred Lead").params();
    all.push((p::WHEEL, 6.0));
    s.load(&all);
    s.prepare(RATE as f32, BLOCK);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let wheel = |value| NoteEvent::Cc {
        frame: 0,
        controller: 1,
        value,
        channel: 0,
    };
    s.process(&mut l, &mut r, &marked(64, "harmonic"));
    let mut lowest = f32::MAX;
    for b in 0..200 {
        let e = [wheel(if b % 40 < 20 { 127 } else { 0 })];
        s.process(&mut l, &mut r, &e);
        for (_, pitch, _) in s.all_there_is() {
            lowest = lowest.min(pitch);
        }
    }
    s.process(&mut l, &mut r, &[off(64)]);
    // An octave under the string, and the bar down an octave or two from there.
    assert!(lowest > 64.0 - 12.0 - 36.0, "{lowest}");
}

#[test]
fn nothing_pushes_a_string_for_a_note_that_another_has_taken_it_from() {
    // A magnet, and a loudspeaker, push a string for its note: struck again
    // short and with a pick, that note is gone, and so is what pushed it.
    let mut stuck = Vec::new();
    for (name, wait) in [("Everlasting Guitar", 4), ("Feedback, Drifting", 60)] {
        let mut blocks = vec![vec![]; wait + 40];
        blocks[0] = marked(52, "");
        blocks[wait] = marked(52, "pick short");
        blocks[wait + 39] = vec![off(52)];
        // Let go of soon after, as it is, so a second is time enough.
        let left = left(name, &[(p::RELEASE, 0.1)], &blocks);
        if !left.is_empty() {
            stuck.push(format!("{name}: {left:?}"));
        }
    }
    assert!(stuck.is_empty(), "{stuck:#?}");
}

#[test]
fn a_string_slapped_against_the_frets_is_let_go_of_as_soon_as_any() {
    // Slapped again and again it swings far enough to go on knocking against
    // the frets, and what knocks there is out of reach of the hand laid on it.
    let mut blocks = vec![vec![]; 40];
    blocks[0] = mark_events(40, "tremolo").collect();
    blocks[0].push(NoteEvent::On {
        frame: 0,
        pitch: 40,
        velocity: 1.0,
        channel: 0,
    });
    blocks.push(vec![off(40)]);
    assert_eq!(left("Slap Bass", &[], &blocks), Vec::<String>::new());
}

#[test]
fn a_bow_leaves_a_string_that_another_note_stops() {
    // A note tapped in a sweep lifts the finger before it, and a scrape stops
    // every string: what was bowed there is no longer anybody's to let go of.
    let mut stuck = Vec::new();
    for (key, mark) in [(69, "sweep tap"), (55, "scrape")] {
        let mut blocks = vec![vec![]; 40];
        blocks[0] = marked(62, "");
        blocks[10] = marked(key, mark);
        blocks[39] = vec![off(62), off(key)];
        let left = left("Violin", &[], &blocks);
        if !left.is_empty() {
            stuck.push(format!("{mark}: {left:?}"));
        }
    }
    assert!(stuck.is_empty(), "{stuck:#?}");
}

#[test]
fn a_chord_held_while_another_instrument_is_put_on_is_let_go_of() {
    // As the app puts one on: what it names, and everything else back where it
    // rests. What it does not name, Kotos would leave let ring.
    let mut s = StringPlayer::new();
    s.prepare(RATE as f32, BLOCK);
    let rest: Vec<(u32, f32)> = s.params().iter().map(|i| (i.id, i.value)).collect();
    for (id, x) in named("Kotos").params() {
        s.set_param(id, x);
    }
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let chord = [60, 64, 67];
    s.process(&mut l, &mut r, &chord.map(on));
    for _ in 0..6 {
        s.process(&mut l, &mut r, &[]);
    }
    let next = named("Hard Rock Crunch").params();
    let unnamed = rest.iter().filter(|r| next.iter().all(|n| n.0 != r.0));
    for &(id, x) in next.iter().chain(unnamed) {
        s.set_param(id, x);
    }
    for _ in 0..6 {
        s.process(&mut l, &mut r, &[]);
    }
    s.process(&mut l, &mut r, &chord.map(off));
    let mut loudest = 0.0f32;
    for _ in 0..RATE as usize / BLOCK {
        s.process(&mut l, &mut r, &[]);
        loudest = l.iter().chain(&r).fold(0.0, |m, x| m.max(x.abs()));
    }
    assert_eq!(s.left_on(1e-4), Vec::<String>::new());
    assert_eq!(s.holding(), (0, 0));
    assert!(loudest < 1e-4, "{loudest}");
}
