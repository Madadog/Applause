use super::*;

fn read(text: &str) -> Sfz {
    Sfz::read(text, &mut |_| None)
}

fn build(text: &str) -> Import {
    let sfz = read(text);
    let about: Vec<_> = sfz
        .files()
        .iter()
        .map(|f| {
            Some(About {
                name: f.clone(),
                rate: 44_100,
                frames: 50_000,
                ..About::default()
            })
        })
        .collect();
    sfz.build(&about)
}

#[test]
fn a_region_says_what_is_over_it_unless_it_says_otherwise() {
    let made = build(
        "<control> default_path=Samples\\
         <global> volume=-3 ampeg_release=0.4
         <group> lovel=1 hivel=64 pan=-50
         <region> sample=c4.wav lokey=c4 hikey=e4 pitch_keycenter=d4
         <region> sample=f4.wav key=f4 volume=2 tune=-10 transpose=1
         <group> lovel=65
         <region> sample=c4 hard.wav lokey=c4 hikey=e4 pitch_keycenter=62",
    );
    let z = &made.map.zones;
    assert_eq!(z.len(), 3);
    assert_eq!((z[0].low, z[0].high, z[0].root), (60, 64, 62));
    assert_eq!(
        (z[0].soft, z[0].hard, z[0].gain, z[0].pan),
        (1, 64, -3.0, -0.5)
    );
    assert_eq!((z[1].low, z[1].high, z[1].root), (65, 65, 65));
    assert_eq!((z[1].gain, z[1].tune, z[1].pan), (2.0, 90.0, -0.5));
    // A group starts again from the global.
    assert_eq!(
        (z[2].soft, z[2].hard, z[2].pan, z[2].sound),
        (65, 127, 0.0, 2)
    );
    assert_eq!(made.map.sounds[2].name, "Samples/c4 hard.wav");
    // What they all say is on the knobs and in no group.
    assert!(made.sets.contains(&(p::RELEASE, 0.4)));
    assert!(made
        .map
        .groups
        .iter()
        .all(|g| g.shape.is_none() && g.touch.is_none()));
}

#[test]
fn turns_chances_chokes_and_loops_come_across() {
    let made = build(
        "<group> group=7 off_by=9 off_mode=normal
         <region> sample=a.wav seq_length=3 seq_position=2 loop_mode=loop_continuous loop_start=100 loop_end=199 loop_crossfade=0.01
         <region> sample=b.wav lorand=0.25 hirand=0.5 loop_mode=one_shot trigger=release offset=10 end=99
         <group> group=9 off_by=7 cutoff=800 resonance=6 fil_type=lpf_4p ampeg_sustain=20
         <region> sample=c.wav loop_mode=loop_sustain amp_veltrack=50 pitch_keytrack=0 direction=reverse",
    );
    let (z, g) = (&made.map.zones, &made.map.groups);
    assert_eq!(
        (z[0].turn, z[0].looped, z[0].loop_start, z[0].loop_end),
        ([2, 3], Looped::Forward, 100, 200)
    );
    assert_eq!(z[0].cross, 441);
    assert_eq!(
        (z[1].chance, z[1].whole, z[1].on_release),
        ([0.25, 0.5], true, true)
    );
    assert_eq!((z[1].start, z[1].end), (10, 100));
    assert_eq!(
        (z[2].looped, z[2].follow, z[2].back),
        (Looped::Held, 0.0, true)
    );
    let (hat, other) = (&g[usize::from(z[0].group)], &g[usize::from(z[2].group)]);
    assert!(hat.gently && !other.gently);
    assert_eq!((hat.choke, hat.choked_by), (other.choked_by, other.choke));
    assert_eq!(other.sieve.unwrap().kind, FilterKind::Low24 as u8);
    assert_eq!(other.shape.unwrap().sustain, 0.2);
    assert_eq!(other.touch, Some(0.5));
}

#[test]
fn fades_between_velocities_become_fades() {
    let made = build(
        "<region> sample=a.wav xfout_lovel=40 xfout_hivel=80
         <region> sample=b.wav xfin_lovel=40 xfin_hivel=80",
    );
    let (a, b) = (&made.map.zones[0], &made.map.zones[1]);
    assert_eq!((a.soft, a.hard, a.vel_fade), (0, 80, [0, 40]));
    assert_eq!((b.soft, b.hard, b.vel_fade), (40, 127, [40, 0]));
}

#[test]
fn what_is_not_done_is_said() {
    let sfz = read(
        "<global> sw_default=24 cutoff_cc74=1200 cutoff_cc1=300
         <group> sw_last=24
         <region> sample=a.wav
         <group> sw_last=25
         <region> sample=b.wav
         <group>
         <region> sample=c.wav locc64=64
         <region> sample=*sine
         <region> sample=d.wav on_locc64=1 on_hicc64=127
         <region> sample=e.wav lfo01_freq=5
         <curve> v000=0
         <region>",
    );
    assert_eq!(sfz.files(), ["a.wav", "e.wav"]);
    assert_eq!(sfz.ignored.get("cutoff_ccN"), Some(&2));
    assert_eq!(sfz.ignored.get("lfo01_freq"), Some(&1));
    assert_eq!(sfz.ignored.get("<curve>"), Some(&1));
    assert_eq!(sfz.notes.len(), 4, "{:?}", sfz.notes);
}

#[test]
fn a_recording_that_loops_does_unless_it_is_told_not_to() {
    let sfz = read("<region> sample=a.wav <region> sample=a.wav loop_mode=no_loop");
    let about = About {
        root: Some((67, 5.0)),
        looped: Some((10, 500, false)),
        ..About::default()
    };
    let made = sfz.build(&[Some(about)]);
    let z = &made.map.zones;
    assert_eq!(
        (z[0].looped, z[0].loop_start, z[0].loop_end),
        (Looped::Forward, 10, 500)
    );
    assert_eq!((z[0].root, z[1].looped), (67, Looped::Off));
    // One that is not there keeps its place.
    assert_eq!(sfz.build(&[None]).map.sounds[0].name, "a.wav");
}

#[test]
fn nothing_written_in_one_makes_it_fall_over() {
    let whole = "<control> default_path=../S/ note_offset=12\n#define $X 60\n<global> ampeg_attack=0.1\n\
        <master> lokey=c2 hikey=$X\n<group> seq_length=4 group=1 off_by=1\n\
        <region> sample=a b.wav key=60 seq_position=3 loop_start=5 loop_end=900 loop_mode=loop_sustain\n\
        <region> sample=\u{e9}.wav xfin_lokey=1 xfin_hikey=20 cutoff=1e9 end=-1 /* x */ // y\n";
    let words = [
        "<",
        ">",
        "=",
        "$",
        "/*",
        "*/",
        "//",
        "#include \"x\"",
        "#define $",
        "-1",
        "1e99",
        "nan",
        "key=",
        "\n",
        "\u{1f3b9}",
        "<region>",
        "sample=",
        "loop_end=99999999999999999999",
        "$X",
    ];
    let mut seed = 11u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 12) as usize % n
    };
    let letters: Vec<char> = whole.chars().collect();
    for _ in 0..6_000 {
        let mut text = letters.clone();
        for _ in 0..next(8) + 1 {
            if text.is_empty() {
                break;
            }
            let at = next(text.len());
            match next(4) {
                0 => {
                    text.remove(at);
                }
                1 => text.truncate(at + 1),
                2 => {
                    let end = (at + next(30)).min(text.len());
                    let piece: Vec<char> = text[at..end].to_vec();
                    text.splice(at..at, piece);
                }
                _ => {
                    text.splice(at..at, words[next(words.len())].chars());
                }
            }
        }
        let text: String = text.into_iter().collect();
        let mut deep = 0;
        let sfz = Sfz::read(&text, &mut |_| {
            deep += 1;
            (deep < 50).then(|| text.clone())
        });
        let made = sfz.build(&vec![None; sfz.files().len()]);
        for z in &made.map.zones {
            assert!(z.low <= z.high && z.high <= 127 && z.tune.is_finite());
        }
        assert_eq!(Map::from_bytes(&made.map.to_bytes()), Some(made.map));
    }
}
