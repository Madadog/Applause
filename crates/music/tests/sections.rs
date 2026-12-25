//! Whether the three of them are playing the same song, and whether anybody
//! can find it.

use applause_music::catalogue::{self, Kind};
use applause_music::grooves::{self, PartKind};
use applause_music::harmony::progression;
use applause_music::param::Params;
use applause_music::section::{self, Section, SectionParams, Take};
use applause_music::{bass, comp, Key, Mode, Pattern, PitchClass};
use applause_time::PPQN;
use std::collections::BTreeSet;

fn key_of(s: &Section) -> Key {
    let minor = s.progression().minor;
    Key::new(PitchClass(0), if minor { Mode::Minor } else { Mode::Major })
}

fn straight() -> SectionParams {
    SectionParams {
        all: Params::of(&[("humanise", 0.0)]),
        ..Default::default()
    }
}

/// Four bars all of one part.
fn part(s: &Section, kind: PartKind) -> Take {
    let backing = s.backing(key_of(s), 4).with_plan(vec![(kind, 4)]);
    s.play(&backing, &straight())
}

fn places(p: &Pattern) -> Vec<(i64, u8)> {
    p.notes.iter().map(|n| (n.at.0, n.pitch)).collect()
}

#[test]
fn every_section_is_made_of_people_who_exist() {
    let mut ids = BTreeSet::new();
    for s in section::sections() {
        assert!(ids.insert(s.id), "{} twice", s.id);
        assert!(s.id.starts_with("section/"), "{}", s.id);
        assert!(grooves::find(s.groove).is_some(), "{}: {}", s.id, s.groove);
        assert!(bass::find(s.bass).is_some(), "{}: {}", s.id, s.bass);
        assert!(comp::find(s.comp).is_some(), "{}: {}", s.id, s.comp);
        assert!(bass::find(s.bridge.0).is_some(), "{}: {}", s.id, s.bridge.0);
        assert!(comp::find(s.bridge.1).is_some(), "{}: {}", s.id, s.bridge.1);
        assert!(
            progression(s.progression).is_some(),
            "{}: {}",
            s.id,
            s.progression
        );
    }
    assert!(ids.len() >= 60, "{}", ids.len());
}

#[test]
fn everybody_plays_and_everybody_ends_together() {
    for s in section::sections() {
        let backing = s.backing(key_of(s), 8);
        let take = s.play(&backing, &SectionParams::default());
        for (who, p) in [
            ("drums", &take.drums),
            ("bass", &take.bass),
            ("comp", &take.comp),
        ] {
            assert_eq!(p.len, backing.len, "{}: {who}", s.id);
            assert_eq!(p.meter, backing.meter, "{}: {who}", s.id);
            assert!(!p.notes.is_empty(), "{}: {who} is silent", s.id);
            let inside = |n: &applause_music::PatternNote| {
                n.at.0 >= 0 && n.at.0 + n.len.0 <= p.len.0 && n.pitch < 128
            };
            assert!(p.notes.iter().all(inside), "{}: {who}", s.id);
        }
        assert_eq!(
            take,
            s.play(&backing, &SectionParams::default()),
            "{}",
            s.id
        );
    }
}

#[test]
fn the_bass_and_the_chords_change_in_the_bridge_the_break_and_the_fill() {
    let mut same = Vec::new();
    for s in section::sections() {
        let main = part(s, PartKind::Main);
        for kind in [PartKind::Bridge, PartKind::Break, PartKind::Fill] {
            let other = part(s, kind);
            for (who, a, b) in [
                ("drums", &main.drums, &other.drums),
                ("bass", &main.bass, &other.bass),
                ("comp", &main.comp, &other.comp),
            ] {
                // A chord held for half a bar is as still as a break gets.
                let struck: BTreeSet<i64> = a.notes.iter().map(|n| n.at.0 * 2 / PPQN).collect();
                let still = kind != PartKind::Bridge && struck.len() <= 8;
                if places(a) == places(b) && !still {
                    same.push((s.id, kind, who));
                }
            }
        }
    }
    assert!(same.is_empty(), "nothing changes: {same:#?}");
}

#[test]
fn a_bridge_in_the_middle_leaves_the_bars_around_it_alone() {
    let s = section::find("section/rock").unwrap();
    let plain = s.backing(key_of(s), 3).with_plan(vec![(PartKind::Main, 3)]);
    let plan = [PartKind::Main, PartKind::Bridge, PartKind::Main];
    let bridged = plain.clone().with_plan(plan.map(|p| (p, 1)).to_vec());
    let (a, b) = (s.play(&plain, &straight()), s.play(&bridged, &straight()));
    let bar = |p: &Pattern, n: i64| -> Vec<(i64, u8)> {
        let mine = |x: &(i64, u8)| x.0 / (4 * PPQN) == n;
        places(p).into_iter().filter(mine).collect()
    };
    assert_eq!(bar(&a.bass, 0), bar(&b.bass, 0));
    assert_ne!(bar(&a.bass, 1), bar(&b.bass, 1));
    assert_eq!(bar(&a.comp, 0), bar(&b.comp, 0));
    assert_ne!(bar(&a.comp, 1), bar(&b.comp, 1));
}

#[test]
fn one_swing_dial_moves_all_three() {
    let s = section::find("section/funk").unwrap();
    let backing = s.backing(key_of(s), 2).with_plan(vec![(PartKind::Main, 2)]);
    let of = |swing: f32| {
        let mut p = straight();
        p.all.set("swing", swing);
        s.play(&backing, &p)
    };
    let onsets = |p: &Pattern, on_beat: bool| -> BTreeSet<i64> {
        let all = p.notes.iter().map(|n| n.at.0);
        all.filter(|t| (t % PPQN == 0) == on_beat).collect()
    };
    let (straight, swung) = (of(50.0), of(66.0));
    for (a, b) in [
        (&straight.drums, &swung.drums),
        (&straight.bass, &swung.bass),
        (&straight.comp, &swung.comp),
    ] {
        assert_ne!(
            onsets(a, false),
            onsets(b, false),
            "{} stayed straight",
            a.name
        );
        assert_eq!(onsets(a, true), onsets(b, true), "{} lost the beat", a.name);
    }
}

#[test]
fn a_knob_turned_for_one_of_them_leaves_the_others_alone() {
    let s = section::find("section/funk").unwrap();
    let backing = s.backing(key_of(s), 4);
    let mut own = straight();
    own.bass.set("octaves", 2.0);
    let (a, b) = (s.play(&backing, &straight()), s.play(&backing, &own));
    assert_eq!(a.drums, b.drums);
    assert_eq!(a.comp, b.comp);
    assert!(b.bass.notes.len() > a.bass.notes.len());
}

#[test]
fn a_section_can_be_played_in_another_meter_and_over_other_changes() {
    let key = Key::new(PitchClass(7), Mode::Major);
    for meter in [(3, 4), (6, 8), (7, 8)] {
        for s in section::sections() {
            let chords = progression("folk").unwrap().over(key, meter, 4);
            let backing = applause_music::harmony::Backing::new(key, meter, 4).with_chords(chords);
            let take = s.play(&backing, &SectionParams::default());
            assert_eq!(take.drums.len, backing.len, "{} in {meter:?}", s.id);
            assert!(!take.drums.notes.is_empty(), "{} in {meter:?}", s.id);
            assert!(!take.bass.notes.is_empty(), "{} in {meter:?}", s.id);
        }
    }
}

// ---- finding things ----

#[test]
fn everything_is_in_the_catalogue_once() {
    let n = grooves::library().len()
        + bass::presets().len()
        + comp::presets().len()
        + section::sections().len();
    assert_eq!(catalogue::entries().len(), n);
    assert_eq!(catalogue::search(None, "").len(), n);
    let ids: BTreeSet<_> = catalogue::entries()
        .iter()
        .map(|e| (e.kind, e.id))
        .collect();
    assert_eq!(ids.len(), n);
}

#[test]
fn a_thing_is_found_by_its_name_genre_tags_or_id_in_any_order() {
    let first = |text: &str| catalogue::search(Some(Kind::Bass), text)[0].id;
    assert_eq!(first("walking"), "bass/walking");
    assert_eq!(first("WALK jazz"), "bass/walking");
    assert_eq!(first("Two-Beat"), "bass/two-beat");
    let all = catalogue::search(None, "bossa");
    let kinds: BTreeSet<Kind> = all.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds.len(),
        4,
        "drums, bass, chords and all of them together"
    );
    assert!(catalogue::search(None, "bossa xylophone-orchestra").is_empty());
    assert!(!catalogue::search(None, "r&b").is_empty());
}

#[test]
fn every_family_in_the_list_has_something_in_it() {
    for kind in Kind::ALL {
        let families = catalogue::families(Some(kind));
        assert!(families.len() >= 12, "{kind:?}");
        let count: usize = families
            .iter()
            .map(|f| catalogue::in_genre(Some(kind), f).len())
            .sum();
        assert_eq!(count, catalogue::search(Some(kind), "").len());
    }
    let punk = catalogue::in_genre(None, "Rock/Punk");
    assert!(punk.len() >= 4 && punk.iter().all(|e| e.genre == "Rock/Punk"));
}

#[test]
fn the_three_of_a_section_could_be_found_under_its_genre() {
    // A drummer's genre need not be spelt the way the section's is, but the
    // families have to be the ones a browser lists.
    let known: BTreeSet<&str> = catalogue::families(Some(Kind::Groove))
        .into_iter()
        .collect();
    let strange: Vec<_> = section::sections()
        .iter()
        .filter(|s| !known.contains(s.family()))
        .map(|s| s.genre)
        .collect();
    assert!(strange.is_empty(), "no drums for {strange:?}");
}
