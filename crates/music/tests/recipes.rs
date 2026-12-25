//! A recipe: an entry of the library and what somebody did to it.

use applause_music::catalogue::{entries, Kind};
use applause_music::grooves::generate::GENERATORS;
use applause_music::grooves::PartKind;
use applause_music::harmony::Backing;
use applause_music::recipe::{total, Chair, Changes, Form, Recipe};
use applause_music::{Key, Mode, Pattern, Piece, PitchClass};
use applause_time::MusicalTime;

fn c_major() -> Key {
    Key::new(PitchClass::of(0), Mode::Major)
}

/// `bars` bars of "I V vi IV", and what comes after them.
fn pop(bars: u32) -> Backing {
    let changes = Changes::new("pop", c_major());
    Backing::new(c_major(), (4, 4), bars).with_chords(changes.over((4, 4), 0, bars + 1))
}

fn played(r: &Recipe, over: &Backing, chair: Chair) -> Pattern {
    let all = r.play(over, 0);
    let found = all.into_iter().find(|(c, _)| *c == chair);
    found
        .unwrap_or_else(|| panic!("no {chair:?} in {}", r.id))
        .1
}

fn all() -> Vec<Recipe> {
    let library = entries().iter().map(|e| Recipe::new(e.id));
    library
        .chain(GENERATORS.iter().map(Recipe::of_generator))
        .collect()
}

#[test]
fn every_entry_of_the_library_is_a_recipe_and_plays() {
    for r in all() {
        assert!(r.kind().is_some(), "{}", r.id);
        assert_ne!(r.name(), r.id);
        assert!(!r.genre().is_empty());
        let meter = r.meter().unwrap_or((4, 4));
        let n = total(&r.lap(None));
        assert!((1..=32).contains(&n), "{} is {n} bars", r.id);
        let over = Backing::new(c_major(), meter, n);
        let played = r.play(&over, 0);
        let chairs: Vec<Chair> = played.iter().map(|p| p.0).collect();
        assert_eq!(chairs, r.chairs(), "{}", r.id);
        for (chair, p) in &played {
            assert!(!p.notes.is_empty(), "{} {chair:?}", r.id);
            assert_eq!(p.len, over.len);
            assert!(p.notes.iter().all(|n| n.at + n.len <= p.len && n.len.0 > 0));
        }
    }
}

#[test]
fn a_recipe_reads_back_as_it_was_and_says_nothing_it_need_not() {
    let plain = Recipe::new("bass/walking");
    let text = serde_json::to_string(&plain).unwrap();
    assert_eq!(text, r#"{"id":"bass/walking"}"#);
    let mut r = Recipe::new("section/bossa");
    r.knobs.bass.set("octaves", 2.0);
    r.form = Form::Song(vec![(PartKind::Intro, 2), (PartKind::Main, 8)]);
    r.without = vec![Piece::Kick];
    r.changes = Some(Changes::new("bossa", c_major()));
    r.chair = Some(Chair::Bass);
    let text = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<Recipe>(&text).unwrap(), r, "{text}");
}

#[test]
fn an_entry_nobody_knows_plays_nothing_and_still_has_a_name() {
    let r = Recipe::new("bass/from-the-future");
    assert_eq!((r.kind(), r.name()), (None, "bass/from-the-future"));
    assert!(r.play(&pop(4), 0).is_empty());
    assert!(r.specs(None).is_empty());
}

#[test]
fn bar_nine_of_eight_is_bar_one() {
    let mut r = Recipe::new("rock/eighths");
    r.form = Form::Song(vec![
        (PartKind::Intro, 2),
        (PartKind::Main, 4),
        (PartKind::Fill, 1),
        (PartKind::Outro, 1),
    ]);
    assert_eq!(total(&r.lap(None)), 8);
    assert_eq!(
        r.plan(None, 5, 5),
        [
            (PartKind::Main, 1),
            (PartKind::Fill, 1),
            (PartKind::Outro, 1),
            (PartKind::Intro, 2),
        ]
    );
    assert_eq!(r.plan(None, -8, 8), r.plan(None, 0, 8));
    // The second time round the drummer may pick another fill or variation; the
    // intro is the intro.
    let whole = played(&r, &pop(16), Chair::Drums);
    let bar = Pattern::bar((4, 4)).0;
    let of = |from: i64| -> Vec<(i64, u8)> {
        let bars = from * bar..(from + 2) * bar;
        let mine = whole.notes.iter().filter(|n| bars.contains(&n.at.0));
        mine.map(|n| (n.at.0 - from * bar, n.pitch)).collect()
    };
    assert_eq!(of(0), of(8));
    assert_ne!(of(0), of(2));
}

#[test]
fn a_plan_says_where_its_own_fills_are() {
    let mut r = Recipe::new("rock/eighths");
    r.form = Form::Song(vec![(PartKind::Main, 8), (PartKind::Fill, 1)]);
    assert_eq!(r.lap(None), [(PartKind::Main, 8), (PartKind::Fill, 1)]);
    // Asked for, they go in: but never two in a row.
    r.knobs.all.set("fill_every", 2.0);
    assert_eq!(
        r.lap(None),
        [
            (PartKind::Main, 3),
            (PartKind::Fill, 1),
            (PartKind::Main, 4),
            (PartKind::Fill, 1)
        ]
    );
}

#[test]
fn a_lap_holds_a_whole_number_of_choruses() {
    let r = Recipe::new("bass/blues-shuffle");
    assert_eq!(total(&r.lap(Some(12))), 12);
    assert_eq!(total(&r.lap(Some(4))), 8);
    assert_eq!(total(&r.lap(None)), 8);
}

#[test]
fn changes_go_round_from_any_bar() {
    let c = Changes::new("pop", c_major());
    let names = |from, bars| -> Vec<String> {
        let all = c.over((4, 4), from, bars);
        all.iter().map(|c| c.chord.name(Some(c_major()))).collect()
    };
    assert_eq!(names(0, 4), ["C", "G", "Am", "F"]);
    assert_eq!(names(2, 4), ["Am", "F", "C", "G"]);
    assert_eq!(names(-1, 2), ["F", "C"]);
    assert_eq!(c.over((4, 4), 3, 1)[0].at, MusicalTime::ZERO);
}

#[test]
fn the_last_bar_leads_into_the_chord_after_it() {
    // A walking line's last note is a step from the next root. With the next
    // chord known it is the next chord's.
    let r = Recipe::new("bass/walking");
    let bar = Pattern::bar((4, 4));
    let over = pop(4);
    let last = *played(&r, &over, Chair::Bass).notes.last().unwrap();
    let long = played(&r, &pop(5), Chair::Bass);
    let there = long.notes.iter().rfind(|n| n.at < bar * 4).unwrap();
    assert_eq!((last.at, last.pitch), (there.at, there.pitch));
}

#[test]
fn one_drum_can_be_pulled_out_or_left_out() {
    let mut r = Recipe::new("rock/eighths");
    let all = r.pieces();
    assert!(all.contains(&Piece::Kick) && all.contains(&Piece::HatClosed));
    r.without = all
        .iter()
        .copied()
        .filter(|p| *p != Piece::HatClosed)
        .collect();
    let only = played(&r, &pop(8), Chair::Drums);
    assert_eq!(only.pieces(), [Piece::HatClosed]);
    assert_eq!(r.pieces(), all, "what there is does not change");
}

#[test]
fn each_fill_can_be_asked_for() {
    let mut r = Recipe::new("rock/eighths");
    let parts = r.parts();
    let fills = &parts.iter().find(|p| p.0 == PartKind::Fill).unwrap().1;
    assert!(fills.len() > 1, "{fills:?}");
    let mut heard = Vec::new();
    for n in 0..fills.len() {
        r.form = Form::Only(PartKind::Fill, n as u8);
        let bars = total(&r.lap(None));
        heard.push(played(&r, &pop(bars), Chair::Drums).notes);
    }
    assert_ne!(heard[0], heard[1]);
    // And in a section the drummer plays the one that was asked for.
    let mut s = Recipe::new("section/rock");
    s.form = Form::Only(PartKind::Fill, 1);
    let bars = total(&s.lap(None));
    assert_eq!(played(&s, &pop(bars), Chair::Drums).notes, heard[1]);
}

#[test]
fn randomising_changes_the_part_and_leaves_it_itself() {
    for id in [
        "funk/ghosts",
        "bass/two-beat",
        "comp/neo-soul",
        "section/funk",
        "make/euclid",
    ] {
        let plain = Recipe::new(id);
        let mut different = 0;
        for seed in 1..=10 {
            let mut r = plain.clone();
            r.randomise(seed);
            let mut again = plain.clone();
            again.randomise(seed);
            assert_eq!(r, again, "the same seed is the same answer");
            assert_eq!(r.seed(), seed);
            let (a, b) = (plain.play(&pop(8), 0), r.play(&pop(8), 0));
            assert!(b.iter().all(|p| !p.1.notes.is_empty()), "{id} {seed}");
            different += (a != b) as u32;
            r.restore();
            assert_eq!(r, plain);
        }
        assert!(
            different >= 8,
            "{id}: only {different} of 10 were different"
        );
    }
}

#[test]
fn one_of_three_is_still_one_take() {
    let whole = Recipe::new("section/bossa");
    let bass = Recipe {
        chair: Some(Chair::Bass),
        ..whole.clone()
    };
    assert_eq!(bass.chairs(), [Chair::Bass]);
    assert!(whole.same_take(&bass));
    assert_eq!(
        played(&bass, &pop(8), Chair::Bass),
        played(&whole, &pop(8), Chair::Bass)
    );
    let mut other = bass.clone();
    other.knobs.all.set("density", 0.5);
    assert!(!whole.same_take(&other));
}

#[test]
fn what_matters_comes_first() {
    use applause_music::recipe::comes_first;
    let first = |id: &str, kind| -> Vec<&'static str> {
        let specs = Recipe::new(id).specs(None);
        let mine = specs.into_iter().filter(|s| comes_first(s, kind));
        mine.map(|s| s.id).collect()
    };
    assert!(first("bass/stride", Kind::Bass).contains(&"stride"));
    assert!(first("bass/country-fours", Kind::Bass).contains(&"loosen"));
    let drums = first("rock/eighths", Kind::Groove);
    assert!(
        drums.contains(&"swing") && !drums.contains(&"seed"),
        "{drums:?}"
    );
    assert!(first("make/euclid", Kind::Groove).contains(&"kick_k"));
    for r in all() {
        let n = first(&r.id, r.kind().unwrap()).len();
        assert!((3..=24).contains(&n), "{}: {n} knobs to start with", r.id);
    }
}
