//! **What is heard in the browser is what is put in the song**: the same loop,
//! previewed and placed, and the two sounds held against each other.

use applause_edit_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::sync::Arc;
use std::time::Duration;

use applause_edit::harmony::Analysis;
use applause_edit::loops::hear::{band, Mix};
use applause_edit::loops::place::{place, Onto};
use applause_edit::loops::sound::Sounds;
use applause_edit::loops::{recipe::total, Changes, Ground, Recipe, HOME};
use applause_model::tempo::TempoCommand;
use applause_model::TransientCommand;
use applause_session::{Config, Preview, Session, Sound, Start};
use applause_time::MusicalTime;

const RATE: f32 = 48_000.0;
/// How long is listened to: six seconds of left and right.
const LONG: usize = 6 * 2 * RATE as usize;

/// A song with nothing in it at the tempo of `r`, and what `r` is written over
/// there.
fn empty(r: &Recipe) -> (Session, Ground) {
    let mut s = Session::new(Config {
        sample_rate: RATE,
        ..Config::default()
    });
    let bpm = r.tempo().map_or(110.0, |t| f64::from(t.0));
    s.edit(TempoCommand::Set { bpm });
    let (numer, denom) = r.meter().unwrap_or((4, 4));
    let at = MusicalTime::ZERO;
    s.edit(TempoCommand::SetTimeSignature { at, numer, denom });
    let nothing = Analysis {
        chords: vec![],
        keys: vec![],
        tracks: vec![],
    };
    let ground = Ground::new(&s.document().tempo, Arc::new(nothing));
    (s, ground)
}

/// The left and the right in turn, `len` of both together.
fn run(s: &mut Session, len: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < len {
        let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
        s.render(&mut l, &mut r);
        s.poll();
        out.extend(l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]));
    }
    out
}

fn previewed(r: &Recipe) -> Vec<f32> {
    run(&mut preview(r), LONG)
}

/// Something that is previewing `r`.
fn preview(r: &Recipe) -> Session {
    let (mut s, ground) = empty(r);
    let doc = s.document().clone();
    let at = MusicalTime::ZERO;
    let band = band("x", r, &doc, ground, at, &Sounds::Builtin, &Mix::default());
    s.preview(Preview {
        start: Start::Bar,
        looped: true,
        ..Preview::of(Sound::Band(Arc::new(band)))
    });
    s.settle_preview();
    s
}

fn placed(r: &Recipe) -> Vec<f32> {
    placed_for(r, LONG)
}

fn placed_for(r: &Recipe, long: usize) -> Vec<f32> {
    let (mut s, ground) = empty(r);
    let doc = s.document().clone();
    let at = MusicalTime::ZERO;
    let len = ground.bars(at, total(&ground.lap(r, at)));
    let put = place(
        &doc,
        &ground,
        r,
        (at, len),
        Onto::New,
        &Sounds::Builtin,
        s.ids(),
    )
    .unwrap();
    s.edit_all(put.commands);
    s.transport(TransientCommand::Play);
    run(&mut s, long)
}

fn db(x: &[f32]) -> f32 {
    let power: f32 = x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32;
    10.0 * power.max(1e-9).log10()
}

/// The left and the right of it, and how much changes from one sample to the
/// next, which is how bright it is: each in dB.
fn traits(x: &[f32]) -> [f32; 3] {
    let side = |k: usize| x.chunks(2).map(|f| f[k]).collect::<Vec<f32>>();
    let (l, r) = (side(0), side(1));
    let steps: Vec<f32> = l.windows(2).map(|w| w[1] - w[0]).collect();
    [db(&l), db(&r), db(&steps)]
}

/// One for every instrument there is a part on, and a whole section.
#[test]
fn a_loop_sounds_in_the_browser_as_it_does_in_the_song() {
    let all = [
        "bass/two-beat",
        "bass/polka",
        "bass/pop-eighths",
        "bass/steppers",
        "bass/trance",
        "comp/piano-pop",
        "comp/soul-keys",
        "comp/bubble",
        "comp/synth-arp",
        "comp/strings",
        "comp/staccato",
        "comp/funk-scratch",
        "comp/filter-chords",
        "section/rock",
    ];
    let mut wrong = Vec::new();
    for id in all {
        let mut r = Recipe::new(id);
        r.changes = Some(Changes::new("pop", HOME));
        let (heard, there) = (traits(&previewed(&r)), traits(&placed(&r)));
        println!("{id}: heard {heard:.1?}, there {there:.1?}");
        let far = |(a, b): (&f32, &f32)| (a - b).abs() > 0.7;
        if there[0] < -60.0 || heard.iter().zip(&there).any(far) {
            wrong.push(format!("{id}: heard {heard:.1?}, there {there:.1?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The bands that cost the most to hear, against the time there is for it.
#[test]
fn hearing_a_band_leaves_most_of_a_core_to_the_song() {
    for id in ["section/trailer", "section/downtempo", "section/doom"] {
        let mut r = Recipe::new(id);
        r.changes = Some(Changes::new("pop", HOME));
        let mut s = preview(&r);
        let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
        let blocks = LONG / 2 / l.len();
        let mut spent = Duration::ZERO;
        for _ in 0..blocks {
            let t = clock::now();
            s.render(&mut l, &mut r);
            spent += t.elapsed();
            s.poll();
        }
        let there_is = (blocks * l.len()) as f64 / f64::from(RATE);
        let share = spent.as_secs_f64() / there_is;
        println!("{id}: {:.1} % of a core", share * 100.0);
        assert!(share < 0.35, "{id}: {share:.2}");
    }
}

/// What is done to the notes does something: the filter of an acid line is
/// open in the sixth of its eight bars and not in the first, a held string
/// chord is louder past its middle than where it begins.
#[test]
fn a_hand_on_the_notes_is_heard() {
    let bar = |r: &Recipe| {
        let (s, ground) = empty(r);
        let bpm = s.document().tempo.bpm_at_tick(MusicalTime::ZERO);
        let beats = ground.bars(MusicalTime::ZERO, 1).0 as f64 / MusicalTime::BEAT.0 as f64;
        (beats * 60.0 / bpm * f64::from(RATE)) as usize * 2
    };
    let of = |id: &str, bars: usize| {
        let mut r = Recipe::new(id);
        r.changes = Some(Changes::new("pop", HOME));
        let bar = bar(&r);
        (placed_for(&r, bar * bars), bar)
    };
    let (acid, bar) = of("bass/acid", 8);
    let bright = |i: usize| {
        let [left, _, steps] = traits(&acid[bar * i..bar * (i + 1)]);
        steps - left
    };
    println!("bright: {:.1?}", (0..8).map(bright).collect::<Vec<_>>());
    assert!(bright(5) > bright(0) + 3.0);
    assert!(bright(7) < bright(5) - 1.0);

    let (chord, bar) = of("comp/strings", 1);
    let part = |a: usize, b: usize| db(&chord[bar * a / 8..bar * b / 8]);
    println!(
        "a chord: {:.1?}",
        (0..8).map(|i| part(i, i + 1)).collect::<Vec<_>>()
    );
    assert!(part(4, 5) > part(1, 2) + 3.0);
}
