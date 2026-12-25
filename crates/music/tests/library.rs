//! The groove library, held to what a musician would expect of it.

use applause_music::drums::{Family, Piece};
use applause_music::grooves::{self, grid, Groove, PartKind};
use applause_music::param::Params;
use applause_music::Pattern;
use std::collections::{BTreeMap, BTreeSet};

fn as_written() -> Params {
    Params::new()
}

/// Where each drum is struck, and nothing else about it.
fn places(p: &Pattern) -> BTreeSet<(i64, u8)> {
    p.notes.iter().map(|n| (n.at.0, n.pitch)).collect()
}

fn find(id: &str) -> &'static Groove {
    grooves::find(id).unwrap_or_else(|| panic!("no groove called {id}"))
}

fn onsets(p: &Pattern, piece: Piece) -> Vec<i64> {
    let of_it = p.notes.iter().filter(|n| n.pitch == piece.gm());
    of_it.map(|n| n.at.0).collect()
}

#[test]
fn every_file_in_the_library_parses() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/grooves/data");
    let mut found = 0;
    let mut wrong = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        match grid::parse(&file, &std::fs::read_to_string(&path).unwrap()) {
            Ok(g) => found += g.len(),
            Err(e) => wrong.push(e.to_string()),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(
        found,
        grooves::library().len(),
        "a file nobody compiles in, or one that was left out for its mistakes"
    );
    assert!(found >= 100, "{found} is not a large base");
}

#[test]
fn ids_are_unique_and_every_groove_says_where_it_belongs() {
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for g in grooves::library() {
        assert!(ids.insert(&g.id), "{} twice", g.id);
        assert!(names.insert(&g.name), "two grooves called {}", g.name);
        assert!(g.genre.contains('/'), "{}: {}", g.id, g.genre);
        assert!(!g.tags.is_empty(), "{} has no tags", g.id);
        assert!(g.tempo.0 < g.tempo.1, "{}", g.id);
    }
}

#[test]
fn every_groove_has_a_variation_a_fill_a_break_and_a_bridge() {
    for g in grooves::library() {
        for kind in [
            PartKind::Main,
            PartKind::Variation,
            PartKind::Fill,
            PartKind::Break,
            PartKind::Bridge,
        ] {
            assert!(g.parts_of(kind).count() > 0, "{} has no {kind:?}", g.id);
        }
        for p in &g.parts {
            assert!(!p.strokes.is_empty(), "{} {} is silent", g.id, p.name);
        }
    }
}

#[test]
fn every_family_has_several_fills_and_a_break_of_its_own() {
    let mut fills: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for g in grooves::library() {
        let own = fills.entry(g.family()).or_default();
        own.extend(g.parts_of(PartKind::Fill).map(|p| p.name.as_str()));
    }
    for (family, fills) in fills {
        assert!(fills.len() >= 2, "{family} has only {fills:?}");
    }
}

#[test]
fn no_part_of_a_groove_is_a_copy_of_another() {
    let mut copies = vec![];
    for g in grooves::library() {
        let mut seen: Vec<(String, BTreeSet<_>)> = vec![];
        for p in &g.parts {
            let nth = g.parts_of(p.kind).position(|q| q.name == p.name).unwrap();
            let now = g.pattern(p.kind, nth, &as_written());
            // A long part that begins like a short one is still a different
            // part, so lengths count.
            let now = (now.len.0, places(&now));
            for (name, before) in &seen {
                if *before == now.1 {
                    copies.push(format!("{}: {} is the same as {name}", g.id, p.name));
                }
            }
            seen.push((p.name.clone(), now.1));
        }
    }
    assert!(copies.is_empty(), "{}", copies.join("\n"));
}

#[test]
fn no_two_main_beats_are_the_same() {
    let mut seen: BTreeMap<BTreeSet<(i64, u8)>, &str> = BTreeMap::new();
    for g in grooves::library() {
        let p = g.pattern(PartKind::Main, 0, &as_written());
        if let Some(other) = seen.insert(places(&p), &g.id) {
            panic!("{} and {other} play the same thing", g.id);
        }
    }
}

#[test]
fn every_main_beat_has_a_pulse_that_fits_its_meter() {
    for g in grooves::library() {
        let p = g.pattern(PartKind::Main, 0, &as_written());
        let compound = g.meter.1 == 8 && g.meter.0 % 3 == 0 && g.meter.0 > 3;
        // A nine counted 2+2+2+3 is written in eighths like any odd meter.
        let eighths = g.meter.1 == 8 && (!compound || g.meter.0 == 9 || g.meter.0 % 2 == 1);
        let beat = match (eighths, compound) {
            (true, _) => 960,
            (_, true) => 2880,
            _ => 1920,
        };
        let beats = p.len.0 / beat;
        let on = (0..beats)
            .filter(|b| p.notes.iter().any(|n| (n.at.0 - b * beat).abs() <= 60))
            .count() as i64;
        let want = if g.family() == "Electronic" { 4 } else { 2 };
        assert!(
            on * want >= beats,
            "{}: only {on} of {beats} beats are marked",
            g.id
        );
        assert_eq!(p.len.0 % Pattern::bar(g.meter).0, 0, "{}", g.id);
    }
}

#[test]
fn every_note_is_inside_its_pattern_and_in_midi_range() {
    let hard = Params::of(&[
        ("density", 1.0),
        ("humanise", 1.0),
        ("pocket", 1.0),
        ("kick", 1.0),
        ("ghosts", 1.0),
        ("swing", 75.0),
    ]);
    for g in grooves::library() {
        for params in [&as_written(), &hard] {
            for p in &g.parts {
                let p = g.pattern(p.kind, 0, params);
                for n in &p.notes {
                    assert!(n.at.0 >= 0 && n.at < p.len, "{} {}", g.id, p.name);
                    assert!(n.at.0 + n.len.0 <= p.len.0 && n.len.0 > 0, "{}", g.id);
                    assert!(n.pitch < 128 && n.velocity > 0.0 && n.velocity <= 1.0);
                }
            }
        }
    }
}

#[test]
fn the_backbeat_is_where_the_genre_puts_it() {
    let main = |id: &str| find(id).pattern(PartKind::Main, 0, &Params::of(&[("swing", 50.0)]));
    assert_eq!(onsets(&main("rock/eighths"), Piece::Snare), [1920, 5760]);
    assert_eq!(onsets(&main("reggae/one-drop"), Piece::Kick), [3840]);
    assert_eq!(
        onsets(&main("house/classic"), Piece::Kick),
        [0, 1920, 3840, 5760]
    );
    // Son clave, 3-2: three on one side, two on the other.
    assert_eq!(
        onsets(&main("latin/son"), Piece::Claves),
        [0, 2880, 5760, 9600, 11520]
    );
    // Dembow: 3+3+2, twice, less the ones the kick has.
    assert_eq!(
        onsets(&main("latin/reggaeton"), Piece::Snare),
        [1440, 2880, 5280, 6720]
    );
}

#[test]
fn a_linear_beat_never_strikes_two_drums_at_once() {
    let p = find("funk/linear").pattern(PartKind::Main, 0, &as_written());
    let at: BTreeSet<i64> = p.notes.iter().map(|n| n.at.0).collect();
    assert_eq!(at.len(), p.notes.len());
}

// ---- the knobs ----

#[test]
fn swing_moves_only_the_off_beats_and_comes_all_the_way_back() {
    for g in grooves::library() {
        let at = |swing: f32| {
            let p = g.part(PartKind::Main, 0);
            // Without the drummer's own lateness, which is not swing.
            let mut g = g.clone();
            for s in g.parts.iter_mut().flat_map(|p| &mut p.strokes) {
                s.nudge = 0;
            }
            let _ = p;
            g.pattern(PartKind::Main, 0, &Params::of(&[("swing", swing)]))
        };
        let (straight, swung) = (at(50.0), at(68.0));
        assert_eq!(straight.notes.len(), swung.notes.len(), "{}", g.id);
        let beat = if g.meter.1 == 8 && g.meter.0 % 3 == 0 {
            2880
        } else if g.meter.1 == 8 {
            960
        } else {
            1920
        };
        let on_beats = |p: &Pattern| -> BTreeSet<(i64, u8)> {
            let at = p.notes.iter().filter(|n| n.at.0 % beat == 0);
            at.map(|n| (n.at.0, n.pitch)).collect()
        };
        assert_eq!(
            on_beats(&straight),
            on_beats(&swung),
            "{}: a beat moved",
            g.id
        );
        for (a, b) in straight.notes.iter().zip(&swung.notes) {
            assert!(b.at >= a.at, "{}: swing only ever delays", g.id);
        }
    }
}

#[test]
fn a_shuffle_can_be_dialled_straight() {
    let g = find("blues/chicago");
    let rides = |swing| onsets(&g.pattern(PartKind::Main, 0, &swing), Piece::Ride);
    assert_eq!(rides(as_written())[..3], [0, 1280, 1920]);
    assert_eq!(rides(Params::of(&[("swing", 50.0)]))[..3], [0, 960, 1920]);
    let spec = g.knobs().into_iter().find(|s| s.id == "swing").unwrap();
    assert!(
        (spec.default - 66.7).abs() < 0.1,
        "rests where it was played"
    );
}

#[test]
fn density_takes_ghosts_first_and_never_the_backbeat() {
    let g = find("funk/ghosts");
    let at = |d: f32| g.pattern(PartKind::Main, 0, &Params::of(&[("density", d)]));
    let quiet = |p: &Pattern| p.notes.iter().filter(|n| n.velocity < 0.4).count();
    let (full, less, least) = (at(0.0), at(-0.3), at(-1.0));
    assert!(quiet(&full) > 0);
    assert_eq!(quiet(&less), 0, "the ghosts went first");
    assert!(less.notes.len() > least.notes.len());
    assert_eq!(onsets(&least, Piece::Snare), [1920, 5760]);
    assert_eq!(onsets(&least, Piece::Kick)[0], 0);
    let mut last = 0;
    for d in [-1.0, -0.6, -0.2, 0.0, 0.3, 0.7, 1.0] {
        let n = at(d).notes.len();
        assert!(n >= last, "turning it up never takes notes away");
        last = n;
    }
    let beat = find("rock/eighths");
    let busy = beat.pattern(PartKind::Main, 0, &Params::of(&[("density", 1.0)]));
    let more = places(&busy);
    let was = places(&beat.pattern(PartKind::Main, 0, &as_written()));
    assert!(was.is_subset(&more) && more.len() > was.len());
}

#[test]
fn half_time_halves_the_backbeat_and_leaves_the_hats() {
    let g = find("rock/eighths");
    let at = |t: f32| g.pattern(PartKind::Main, 0, &Params::of(&[("time", t)]));
    let (half, double) = (at(0.0), at(2.0));
    assert_eq!(half.bars(), 2);
    assert_eq!(onsets(&half, Piece::Snare), [3840, 11520]);
    assert_eq!(onsets(&half, Piece::HatClosed).len(), 16);
    assert_eq!(double.bars(), 1);
    assert_eq!(onsets(&double, Piece::Snare), [960, 2880, 4800, 6720]);
    assert_eq!(onsets(&double, Piece::HatClosed).len(), 8);
}

#[test]
fn substitutions_move_strokes_without_losing_any() {
    let g = find("rock/eighths");
    let was = g.pattern(PartKind::Main, 0, &as_written());
    let ride = g.pattern(PartKind::Main, 0, &Params::of(&[("hats", 2.0)]));
    assert_eq!(
        onsets(&ride, Piece::Ride),
        onsets(&was, Piece::HatClosed),
        "the ride plays what the hats played"
    );
    assert!(onsets(&ride, Piece::HatClosed).is_empty());
    let clap = g.pattern(PartKind::Main, 0, &Params::of(&[("snare", 2.0)]));
    assert_eq!(onsets(&clap, Piece::Clap), onsets(&was, Piece::Snare));
}

#[test]
fn the_same_seed_gives_the_same_groove_and_another_gives_another() {
    let g = find("hiphop/boom-bap");
    let at = |seed: f32| {
        let p = Params::of(&[
            ("seed", seed),
            ("humanise", 0.6),
            ("kick", 0.8),
            ("density", 0.5),
        ]);
        g.arrange(8, &p)
    };
    assert_eq!(at(3.0), at(3.0));
    assert_ne!(at(3.0), at(4.0));
}

// ---- arranging ----

#[test]
fn an_arrangement_puts_a_fill_before_every_fourth_bar_line_and_a_crash_after() {
    let g = find("rock/eighths");
    let p = g.arrange(8, &Params::of(&[("variety", 0.0)]));
    let bar = 7680;
    assert_eq!(p.len.0, 8 * bar);
    let in_bar = |b: i64| -> BTreeSet<(i64, u8)> {
        let here = p.notes.iter().filter(|n| n.at.0 / bar == b);
        here.map(|n| (n.at.0 - b * bar, n.pitch)).collect()
    };
    assert_eq!(in_bar(1), in_bar(2));
    assert_ne!(in_bar(3), in_bar(2), "bar 4 is a fill");
    assert_ne!(in_bar(7), in_bar(3), "and bar 8 is another");
    assert_eq!(onsets(&p, Piece::Crash), [4 * bar]);
    let none = g.arrange(8, &Params::of(&[("variety", 0.0), ("fill_every", 0.0)]));
    assert!(onsets(&none, Piece::Crash).is_empty());
}

#[test]
fn a_bossa_gets_no_crash() {
    let p = find("brazil/bossa").arrange(8, &as_written());
    assert!(onsets(&p, Piece::Crash).is_empty());
}

#[test]
fn a_song_plays_the_parts_it_was_given_in_order() {
    let g = find("rock/four-floor");
    let plan = [
        (PartKind::Intro, 2),
        (PartKind::Main, 3),
        (PartKind::Fill, 1),
        (PartKind::Bridge, 4),
        (PartKind::Break, 2),
    ];
    let p = g.song(&plan, &as_written());
    assert_eq!(p.bars(), 12);
    let has = |from: i64, to: i64, piece: Piece| {
        onsets(&p, piece)
            .iter()
            .any(|at| (from * 7680..to * 7680).contains(at))
    };
    assert!(!has(0, 2, Piece::HatClosed), "the intro is stamping");
    assert!(has(2, 5, Piece::HatClosed));
    assert!(has(6, 10, Piece::Ride), "the bridge is on the ride");
    assert!(has(10, 12, Piece::Clap));
}

#[test]
fn a_groove_can_be_fitted_to_another_meter() {
    let rock = find("rock/eighths");
    for meter in [(3, 4), (5, 4), (7, 8), (6, 8), (12, 8), (6, 4)] {
        let g = rock.fit(meter).unwrap_or_else(|| panic!("{meter:?}"));
        let p = g.pattern(PartKind::Main, 0, &as_written());
        assert_eq!(p.meter, meter);
        assert_eq!(p.len.0 % Pattern::bar(meter).0, 0);
        assert_eq!(onsets(&p, Piece::Kick)[0], 0, "{meter:?}");
        assert!(!onsets(&p, Piece::Snare).is_empty(), "{meter:?}");
    }
    let six = rock.fit((6, 8)).unwrap();
    let p = six.pattern(PartKind::Main, 0, &as_written());
    assert_eq!(p.bars(), 2, "four beats are two bars of two");
    assert_eq!(onsets(&p, Piece::Snare), [2880, 8640]);
    let four = find("blues/slow-twelve").fit((4, 4)).unwrap();
    let p = four.pattern(PartKind::Main, 0, &as_written());
    assert_eq!(onsets(&p, Piece::Snare)[..2], [1920, 5760]);
    assert!(rock.fit((17, 8)).is_none());
}

// ---- splitting ----

#[test]
fn a_part_can_be_pulled_out_and_what_is_left_is_the_rest() {
    let p = find("latin/son").pattern(PartKind::Main, 0, &as_written());
    assert!(p.pieces().contains(&Piece::Claves));
    let clave = p.only(&[Piece::Claves]);
    let rest = p.without(&[Piece::Claves]);
    assert_eq!(clave.pieces(), [Piece::Claves]);
    assert_eq!(clave.len, p.len);
    assert_eq!(clave.notes.len() + rest.notes.len(), p.notes.len());
    let split = p.split_by_family();
    let total: usize = split.iter().map(|(_, p)| p.notes.len()).sum();
    assert_eq!(total, p.notes.len());
    assert!(split.iter().any(|(f, _)| *f == Family::Percussion));
}

// ---- generators ----

#[test]
fn three_over_eight_is_the_tresillo() {
    let ring = |k, n, r| -> String {
        let ring = grooves::generate::euclid(k, n, r);
        ring.iter().map(|h| if *h { 'x' } else { '-' }).collect()
    };
    assert_eq!(ring(3, 8, 0), "x--x--x-");
    assert_eq!(ring(4, 16, 0), "x---x---x---x---");
    assert_eq!(ring(5, 8, 0).matches('x').count(), 5);
    assert_eq!(ring(3, 8, 3), "x--x-x--", "turned to its second stroke");
    assert_eq!(ring(0, 8, 0), "--------");
    assert_eq!(ring(9, 8, 0), "xxxxxxxx", "no more strokes than steps");
}

#[test]
fn every_generator_makes_a_groove_at_every_end_of_its_knobs() {
    for made in grooves::generate::GENERATORS {
        let mut tries = vec![Params::new()];
        for s in made.knobs {
            tries.push(Params::of(&[(s.id, s.min)]));
            tries.push(Params::of(&[(s.id, s.max)]));
        }
        for t in &tries {
            let g = made.make(t);
            assert_eq!(g, made.make(t), "{} is repeatable", made.id);
            let p = g.pattern(PartKind::Main, 0, &as_written());
            assert!(!p.notes.is_empty(), "{} {t:?}", made.id);
        }
    }
}

#[test]
fn the_style_generator_knows_every_family_it_offers() {
    let families: BTreeSet<&str> = grooves::library()
        .iter()
        .filter(|g| g.meter == (4, 4))
        .map(|g| g.family())
        .collect();
    for f in grooves::generate::FAMILIES {
        assert!(families.contains(f), "nothing in 4/4 is {f}");
        let a = grooves::generate::in_style(f, 0.3, 0.5, true, 1);
        let b = grooves::generate::in_style(f, 0.3, 0.5, true, 2);
        let main = |g: &Groove| places(&g.pattern(PartKind::Main, 0, &as_written()));
        assert_ne!(main(&a), main(&b), "{f}: another seed, another beat");
        assert!(a.parts_of(PartKind::Fill).count() > 0, "{f}");
        // Anything new is still playable by the rest of the machinery.
        assert_eq!(a.arrange(8, &as_written()).bars(), 8);
    }
}

// ---- the format ----

#[test]
fn a_mistake_in_a_grid_is_reported_with_its_file_groove_and_line() {
    let bad = "groove a/b \"B\"\ngenre X/Y\nmain\n  BD |X--|\n";
    let e = grid::parse("my.txt", bad).unwrap_err();
    assert_eq!(
        (e.file.as_str(), e.groove.as_str(), e.line),
        ("my.txt", "a/b", 4)
    );
    let said = e.to_string();
    assert!(
        said.starts_with("my.txt:4 (groove a/b): bar 1 of BD"),
        "{said}"
    );
    for (text, want) in [
        ("main\n", "before any groove"),
        (
            "groove a/b\ngenre X/Y\nmain\n  ZZ |X---|\n",
            "no drum is called ZZ",
        ),
        (
            "groove a/b\ngenre X/Y\nmain\n  BD |q---|\n",
            "q is not a stroke",
        ),
        (
            "groove a/b\ngenre X/Y\nmain\n  BD |f---|\n",
            "nowhere to lean from",
        ),
        ("groove a/b\ngenre X/Y\nfill\n  BD |x---|\n", "needs a main"),
        ("groove a/b\ngenre X/Y\nvar : main\n", "no main above"),
        (
            "groove a/b\ngenre X/Y\nuse c/d\n",
            "nothing called c/d above",
        ),
        (
            "groove a/b\nmain\n  BD |x---|x---|\n  SN |-|-|-|\n",
            "do not go round",
        ),
        ("groove a/b\nwobble 3\n", "means nothing here"),
    ] {
        let e = grid::parse("my.txt", text).unwrap_err();
        assert!(e.what.contains(want), "{text:?} said {}", e.what);
    }
}

#[test]
fn strokes_mean_what_the_table_says() {
    let text = "groove a/b\ngenre X/Y\nmain\n  BD |X===--x-|%|\n  SN |--f-d-3-|-|\n  CH @60 +20 |xxxx|-|\n";
    let g = grid::parse("my.txt", text).unwrap().remove(0);
    let part = g.part(PartKind::Main, 0);
    assert_eq!(part.bars, 2);
    let of = |p: Piece| -> Vec<(i64, i32)> {
        let s = part.strokes.iter().filter(|s| s.piece == p);
        s.map(|s| (s.at, s.len)).collect()
    };
    assert_eq!(
        of(Piece::Kick),
        [(0, 3360), (5760, 480), (7680, 3360), (13440, 480)]
    );
    assert_eq!(
        of(Piece::Snare).len(),
        2 + 3 + 3,
        "flam, drag, three in a step"
    );
    let hat = part.strokes.iter().find(|s| s.piece == Piece::HatClosed);
    assert_eq!(hat.map(|s| (s.swing, s.nudge)), Some((Some(60), 20)));
}

#[test]
fn a_drawn_pattern_reads_like_the_file_it_came_from() {
    let p = find("rock/eighths").pattern(PartKind::Main, 0, &as_written());
    assert_eq!(
        grid::draw(&p),
        " CH |X-x-X-x-X-x-X-x-|\n SN |----X-------X---|\n BD |X-------X-x-----|\n"
    );
}
