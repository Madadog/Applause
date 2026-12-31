//! Several people playing: that they are several.

use super::measure::*;
use super::play::*;
use crate::strings::params::param as p;
use applause_plugin::NoteEvent;

/// When each of them first has something to hear, in seconds.
fn entries(s: &mut Song, seconds: f64) -> Vec<f64> {
    let mut at: Vec<Option<f64>> = Vec::new();
    s.watched(seconds, 16, |n, s| {
        let each = s.each();
        at.resize(each.len(), None);
        for (at, strings) in at.iter_mut().zip(&each) {
            if at.is_none() && strings.iter().any(|x| x.2 > 1e-3) {
                *at = Some(n as f64 / RATE);
            }
        }
    });
    at.into_iter()
        .map(|t| t.expect("everybody plays"))
        .collect()
}

fn deviation(x: &[f64]) -> f64 {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    (x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

#[test]
fn nobody_begins_with_anybody_else_unless_they_are_machines() {
    let entries = |sets: &[(u32, f32)]| {
        let mut s = Song::of(named("Violin Section"), sets);
        entries(s.note(0.0, 67, 0.7, 0.5), 0.5)
    };
    let mut people = entries(&[]);
    let apart = 1000.0 * deviation(&people);
    assert!((8.0..45.0).contains(&apart), "{apart} ms: {people:?}");
    people.sort_by(f64::total_cmp);
    assert!(people.windows(2).all(|w| w[1] > w[0]), "{people:?}");
    assert!(people[7] < 0.15, "{people:?}");
    let machines = entries(&[(p::LOOSE, 0.0), (p::DEPTH, 0.0)]);
    assert!(1000.0 * deviation(&machines) < 1.0, "{machines:?}");
    let amateurs = entries(&[(p::LOOSE, 100.0)]);
    assert!(deviation(&amateurs) > 1.5 * deviation(&people));
}

/// How alike two lines are, about their means: 1 if they go together.
fn alike(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let of =
        |f: &dyn Fn(f64, f64) -> f64| a.iter().zip(b).map(|(x, y)| f(x - ma, y - mb)).sum::<f64>();
    of(&|x, y| x * y) / (of(&|x, _| x * x) * of(&|_, y| y * y)).sqrt()
}

#[test]
fn every_hand_shakes_by_itself_and_nobody_is_quite_in_tune() {
    let mut pitches = vec![Vec::new(); 8];
    let mut s = Song::of(named("Violin Section"), &[]);
    // Long enough that two who happen to begin alike have come apart.
    s.note(0.0, 67, 0.7, 10.0).watched(9.5, 240, |n, s| {
        if n > 72_000 {
            for (to, strings) in pitches.iter_mut().zip(s.each()) {
                assert_eq!(strings.len(), 1);
                to.push(f64::from(strings[0].1));
            }
        }
    });
    let mut sum = 0.0;
    for a in 0..8 {
        for b in 0..a {
            let r = alike(&pitches[a], &pitches[b]).abs();
            assert!(r < 0.7, "{a} and {b} shake together: {r}");
            sum += r / 28.0;
        }
        let deep = 100.0 * deviation(&pitches[a]);
        assert!((3.0..30.0).contains(&deep), "{a} shakes by {deep} cents");
    }
    assert!(sum < 0.25, "{sum}");
    let mean = |x: &Vec<f64>| x.iter().sum::<f64>() / x.len() as f64;
    let means: Vec<f64> = pitches.iter().map(mean).collect();
    let cents = 100.0 * deviation(&means);
    assert!((1.0..9.0).contains(&cents), "{cents}");
}

#[test]
fn four_violins_play_twelve_notes() {
    let chord = [55u8, 59, 62, 65, 69, 72, 76, 79, 83, 86, 89, 93];
    let mut s = Song::of(named("Violin Section"), &[(p::PLAYERS, 4.0)]);
    s.chord(0.0, &chord, 0.7, 1.5);
    let mut there = Vec::new();
    s.watched(1.2, 4_800, |n, s| {
        if n == 48_000 {
            there = s.each();
        }
    });
    for key in chord {
        let on = there.iter().flatten();
        let has = on.filter(|x| (x.1 - f32::from(key)).abs() < 0.6 && x.2 > 0.01);
        assert_eq!(has.count(), 1, "{key}: {there:?}");
    }
    assert!(there.iter().all(|s| s.len() <= 4));
    // And they can be heard: a note that is left out is missed.
    let loud = |keys: &[u8], at: u8| {
        let mut s = Song::of(named("Violin Section"), &[(p::PLAYERS, 4.0)]);
        let x = s.chord(0.0, keys, 0.7, 1.5).heard(1.2);
        let x = &x[36_000..];
        let near = |c: i32| hertz(at.into()) * (f64::from(c) / 480.0).exp2();
        let all = (-24..=24).map(|c| level(x, RATE, near(c)));
        db(all.fold(0.0, f64::max) / rms(x))
    };
    for key in [59, 65, 72] {
        let others: Vec<u8> = chord.iter().copied().filter(|k| *k != key).collect();
        let (with, without) = (loud(&chord, key), loud(&others, key));
        assert!(with > without + 10.0, "{key}: {with:.1}, {without:.1}");
    }
}

#[test]
fn a_melody_over_a_chord_leaves_the_chord_where_it_is() {
    // As somebody plays it, who cannot say how long a note will last, with
    // enough players for it; and from a clip, with one for every note.
    melody(8.0, false);
    melody(4.0, true);
}

fn melody(players: f32, known: bool) {
    let mut s = Song::of(named("Violin Section"), &[(p::PLAYERS, players)]);
    s.chord(0.0, &[60, 64, 67], 0.6, 4.0);
    for (n, key) in [76u8, 77, 79, 81].into_iter().enumerate() {
        let at = 1.0 + 0.6 * n as f64;
        if known {
            let length = NoteEvent::Length {
                frame: 0,
                pitch: key,
                samples: 29_760,
            };
            s.event(at, length);
        }
        s.note(at, key, 0.8, 0.62);
    }
    let held = |s: &crate::strings::StringPlayer, key: f32| {
        let on =
            |x: &Vec<(usize, f32, f32)>| x.iter().any(|x| (x.1 - key).abs() < 0.7 && x.2 > 0.02);
        let each = s.each();
        (0..each.len())
            .filter(|k| on(&each[*k]))
            .collect::<Vec<_>>()
    };
    let mut seen = Vec::new();
    s.watched(3.6, 4_800, |n, s| {
        if n >= 62_400 && n % 28_800 == 4_800 {
            let chord = [60.0, 64.0, 67.0].map(|k| held(s, k));
            let line = [76.0, 77.0, 79.0, 81.0].map(|k| held(s, k)).concat();
            seen.push((n, chord, line));
        }
    });
    assert!(seen.len() >= 3);
    for (n, chord, line) in &seen {
        assert!(chord.iter().all(|c| !c.is_empty()), "{n}: {chord:?}");
        assert_eq!((chord, line), (&seen[0].1, &seen[0].2), "at {n}");
        assert!(!line.is_empty(), "{n}");
    }
}

/// How wide the partial at `f` is, in cents either side of its middle.
fn wide(x: &[f32], f: f64) -> f64 {
    let at = |c: f64| level(x, RATE, f * (c / 1200.0).exp2()).powi(2);
    // Closer than two seconds can tell apart.
    let all: Vec<(f64, f64)> = (-120..=120)
        .map(|c| 0.35 * f64::from(c))
        .map(|c| (c, at(c)))
        .collect();
    let sum: f64 = all.iter().map(|x| x.1).sum();
    let mean = all.iter().map(|(c, p)| c * p).sum::<f64>() / sum;
    let of = all.iter().map(|(c, p)| (c - mean).powi(2) * p);
    (of.sum::<f64>() / sum).sqrt()
}

#[test]
fn a_partial_of_a_section_is_a_band_and_that_of_one_player_is_a_line() {
    let wide = |sets: &[(u32, f32)]| {
        // Without the vibrato, which is wide for anybody.
        let sets = [&[(p::VIBRATO, 0.0)], sets].concat();
        let mut s = Song::of(named("Violin Section"), &sets);
        let x = s.note(0.0, 67, 0.7, 4.0).heard(3.5);
        wide(&x[72_000..], 6.0 * hertz(67.0))
    };
    let (one, eight) = (wide(&[(p::PLAYERS, 1.0)]), wide(&[]));
    let more = wide(&[(p::PLAYERS, 4.0), (p::EACH, 2.0)]);
    println!("{one:.1} cents alone, {eight:.1} with eight, {more:.1} with four heard as eight");
    assert!(eight > 1.8 * one, "{one} alone, {eight} together");
    assert!(more > 1.8 * one, "{one} alone, {more} together");
}

#[test]
fn both_sides_together_are_the_same_however_wide_they_sit() {
    for name in ["Violin Section", "String Orchestra", "Guitar Orchestra"] {
        let heard = |width: f32| {
            // Dry: a room says where they sit, which is not the same from
            // everywhere.
            let mut s = Song::of(named(name), &[(p::WIDTH, width), (p::ROOM, 0.0)]);
            s.chord(0.0, &[52, 59, 67], 0.7, 0.8).play(0.8)
        };
        let ([a, b], [c, d]) = (heard(0.0), heard(100.0));
        assert_eq!(a, b, "{name} folded to the middle");
        let most = peak(&a);
        let differs = |x: &[f32], y: &[f32]| {
            x.iter()
                .zip(y)
                .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
        };
        assert!(differs(&c, &d) > 0.1 * most, "{name} is not wide");
        let mono =
            |x: &[f32], y: &[f32]| -> Vec<f32> { x.iter().zip(y).map(|(x, y)| x + y).collect() };
        let off = differs(&mono(&a, &b), &mono(&c, &d));
        assert!(off < 1e-3 * most, "{name}: {off} of {most}");
    }
}

/// Takes of the same on electric guitars, with some of them not heard.
fn takes(name: &str, aside: u32) -> [Vec<f32>; 2] {
    let mut s = Song::of(named(name), &[(p::WIDTH, 100.0)]);
    s.s.set_aside(aside);
    s.chord(0.0, &[40, 47, 52], 0.9, 0.5).play(0.6)
}

#[test]
fn two_takes_have_nothing_of_each_other() {
    let [l, r] = takes("Electric, Double-Tracked", 0b10);
    assert!(peak(&l) > 0.01, "{}", peak(&l));
    assert!(r.iter().all(|x| *x == 0.0), "{}", peak(&r));
}

/// However well they play together, how each stroke comes out is each hand's own.
#[test]
fn no_two_hands_are_dealt_the_same_chance() {
    let sets = [(p::PLAYERS, 4.0), (p::LOOSE, 0.0), (p::UNLIKE, 0.0)];
    let mut s = Song::of(named("Electric, Double-Tracked"), &sets);
    for n in 0..16 {
        s.note(0.4 * f64::from(n), 45, 0.7, 0.1);
    }
    let mut loud = vec![vec![0.0f64; 16]; 4];
    s.watched(6.4, 240, |n, s| {
        for (to, strings) in loud.iter_mut().zip(s.each()) {
            let k = (n as f64 / RATE / 0.4) as usize;
            let now = strings.iter().fold(0.0f32, |a, x| a.max(x.2));
            to[k.min(15)] = to[k.min(15)].max(f64::from(now));
        }
    });
    for a in 0..4 {
        assert!(deviation(&loud[a]) > 0.0);
        for b in 0..a {
            let r = alike(&loud[a], &loud[b]);
            assert!(r < 0.75, "{a} and {b} are one hand: {r}");
        }
    }
}

#[test]
fn every_take_has_an_amplifier_of_its_own() {
    // What is bent is not bent by what another plays: each by itself, added up,
    // is all of them.
    let name = "Electric, Four Takes";
    let all = takes(name, 0);
    let each = [0b1110, 0b1101, 0b1011, 0b0111].map(|aside| takes(name, aside));
    for side in 0..2 {
        let most = peak(&all[side]);
        for (n, x) in all[side].iter().enumerate() {
            let sum: f32 = each.iter().map(|e| e[side][n]).sum();
            assert!((x - sum).abs() < 1e-3 * most, "{n}: {x}, {sum}");
        }
    }
    // Which no one amplifier would do.
    let one = |aside| {
        let mut s = Song::of(named(name), &[(p::SEATING, 0.0), (p::WIDTH, 0.0)]);
        s.s.set_aside(aside);
        let [l, _] = s.chord(0.0, &[40, 47, 52], 0.9, 0.5).play(0.6);
        l
    };
    let (both, a, b) = (one(0), one(0b1100), one(0b0011));
    let off = both
        .iter()
        .zip(a.iter().zip(&b))
        .map(|(x, (a, b))| (x - a - b).abs());
    assert!(off.fold(0.0f32, f32::max) > 0.05 * peak(&both));
}

#[test]
fn everybody_sits_where_they_are_heard() {
    use crate::strings::{params::Values, seats};
    let of = |name: &str| {
        let mut v = Values::default();
        named(name)
            .params()
            .iter()
            .for_each(|(id, x)| _ = v.set(*id, *x));
        seats(&v)
    };
    let alone = of("Nylon Guitar");
    assert_eq!((alone.len(), alone[0].across), (1, 0.0));
    let two = of("Electric, Double-Tracked");
    assert_eq!((two[0].across, two[1].across), (-1.0, 1.0));
    let all = of("String Orchestra");
    assert_eq!(all.len(), 28);
    assert_eq!(all.iter().filter(|s| s.made).count(), 14);
    let middle = |part: &str| {
        let of: Vec<_> = all.iter().filter(|s| s.part == part).collect();
        let n = of.len() as f32;
        let sum = |f: fn(&crate::strings::Sits) -> f32| of.iter().map(|s| f(s)).sum::<f32>() / n;
        (sum(|s| s.across), sum(|s| s.back))
    };
    let (first, bass) = (middle("First violins"), middle("Double basses"));
    assert!(first.0 < -0.4 && bass.0 > 0.6, "{first:?} {bass:?}");
    assert!(bass.1 > first.1 + 1.0, "{first:?} {bass:?}");
}

#[test]
fn it_is_the_same_whatever_is_asked_for_at_once() {
    for name in [
        "Violin Section",
        "Mandolin Orchestra",
        "Electric, Four Takes",
    ] {
        let heard = |block: usize| {
            let mut s = Song::of(named(name), &[]);
            s.chord(0.1, &[52, 59, 64], 0.7, 0.4);
            s.note(0.45, 67, 0.8, 0.3).cc(0.5, 1, 90);
            s.watched(0.9, block, |_, _| {})
        };
        let (a, b) = (heard(64), heard(448));
        for side in 0..2 {
            let off = a[side]
                .iter()
                .zip(&b[side])
                .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
            assert!(off < 1e-4, "{name}: {off}");
        }
    }
}

#[test]
fn a_note_held_into_the_next_is_slurred_by_everybody() {
    let mut s = Song::of(named("Violin Section"), &[]);
    s.note(0.0, 67, 0.7, 1.05).note(1.0, 69, 0.7, 1.0);
    let mut least = f32::MAX;
    let mut end = Vec::new();
    s.watched(1.6, 480, |n, s| {
        if n > 43_200 {
            let all = s.each();
            least = all
                .iter()
                .map(|x| x.iter().map(|x| x.2).sum::<f32>())
                .fold(least, f32::min);
            end = all;
        }
    });
    assert!(least > 0.01, "somebody stopped: {least}");
    for (k, strings) in end.iter().enumerate() {
        let on = strings
            .iter()
            .any(|x| (x.1 - 69.0).abs() < 0.7 && x.2 > 0.01);
        assert!(on, "{k}: {strings:?}");
    }
}

#[test]
fn an_orchestra_gives_a_note_to_those_it_is_for() {
    let mut s = Song::of(named("String Orchestra"), &[]);
    s.chord(0.0, &[33, 48, 60, 84], 0.7, 1.0);
    let mut there = Vec::new();
    s.watched(0.6, 4_800, |_, s| there = s.each());
    let lowest = |key: f32| {
        let has = |x: &&Vec<(usize, f32, f32)>| x.iter().any(|x| (x.1 - key).abs() < 0.7);
        (0..there.len())
            .filter(|k| has(&&there[*k]))
            .collect::<Vec<_>>()
    };
    let kind = &crate::strings::parts::KINDS[1];
    let parts = |key: f32| -> Vec<&str> {
        let n = there.len();
        let mut names: Vec<&str> = lowest(key)
            .iter()
            .map(|k| kind.part(*k, n).0.name)
            .collect();
        names.dedup();
        names
    };
    assert_eq!(parts(33.0), ["Double basses"], "{there:?}");
    assert!(parts(48.0).contains(&"Cellos"), "{:?}", parts(48.0));
    let top = parts(84.0);
    assert!(top.iter().all(|p| p.contains("violins")), "{top:?}");
    assert!(!lowest(60.0).is_empty());
}

#[test]
fn a_project_from_before_has_as_many_as_it_says() {
    // The section as it was saved: any hands, four strands of one string.
    let old = [
        (p::HANDS, 2.0),
        (p::PLAYERS, 4.0),
        (p::APART, 13.0),
        (p::WIDTH, 85.0),
        (p::SYMPATHY, 0.0),
    ];
    let mut s = Song::of(named("Violin"), &old);
    s.chord(0.0, &[55, 62, 71, 79, 83, 86], 0.7, 0.8);
    let mut there = Vec::new();
    let [l, r] = s.watched(1.0, 4_800, |n, s| {
        if n == 28_800 {
            there = s.each();
        }
    });
    assert_eq!(there.len(), 4);
    assert!(there.iter().all(|s| s.len() == 6), "{there:?}");
    assert!((0.02..1.0).contains(&peak(&l)) && peak(&r) > 0.02);
}

/// How much of a held note of `name` is above 3 kHz, in dB, and how loud it is.
fn bright(name: &str, velocity: f32, wheel: u8) -> (f64, f64) {
    use crate::strings::StringPlayer;
    use applause_plugin::{NoteEvent, Plugin};
    let mut s = StringPlayer::new();
    for (id, v) in crate::strings::instruments::Instrument::named(name)
        .unwrap()
        .params()
    {
        s.set_param(id, v);
    }
    s.prepare(48_000.0, 256);
    let begin = [
        NoteEvent::Cc {
            frame: 0,
            controller: 1,
            value: wheel,
            channel: 0,
        },
        NoteEvent::On {
            frame: 0,
            pitch: 64,
            velocity,
            channel: 0,
        },
    ];
    // Three times over, or most of what is under 3 kHz would count too.
    let (mut low, mut all, mut high) = ([0.0f64; 3], 0.0f64, 0.0f64);
    let a = 1.0 - (-std::f64::consts::TAU * 3000.0 / 48_000.0).exp();
    for block in 0..280 {
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        s.process(&mut l, &mut r, if block == 0 { &begin } else { &[] });
        for (l, r) in l.iter().zip(&r) {
            let x = f64::from(l + r);
            let over = low.iter_mut().fold(x, |x, low| {
                *low += a * (x - *low);
                x - *low
            });
            if block > 140 {
                all += x * x;
                high += over * over;
            }
        }
    }
    (10.0 * (high / all).log10(), 10.0 * all.log10())
}

#[test]
fn a_section_is_brighter_the_louder_it_plays_and_swells_with_the_wheel() {
    for name in ["String Orchestra", "First Violins"] {
        let (soft, quiet) = bright(name, 0.2, 0);
        let (loud, much) = bright(name, 1.0, 0);
        println!("{name}: {soft:.1} dB of highs soft, {loud:.1} loud");
        assert!(loud > soft + 2.0 && much > quiet + 10.0, "{name}");
        let (_, before) = bright(name, 0.5, 0);
        let (_, after) = bright(name, 0.5, 127);
        assert!(
            (6.0..14.0).contains(&(after - before)),
            "{name}: {}",
            after - before
        );
    }
}
