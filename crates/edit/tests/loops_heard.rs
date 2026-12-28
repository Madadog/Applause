//! **What is heard in the browser is what is put in the song**: the same loop,
//! previewed and placed, and the two sounds held against each other.

use applause_edit_shared as _;

use std::sync::Arc;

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
/// How long is listened to, in seconds.
const LONG: usize = 6;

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

fn run(s: &mut Session) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < 2 * LONG * RATE as usize {
        let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
        s.render(&mut l, &mut r);
        s.poll();
        out.extend(l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]));
    }
    out
}

fn previewed(r: &Recipe) -> Vec<f32> {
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
    run(&mut s)
}

fn placed(r: &Recipe) -> Vec<f32> {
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
    run(&mut s)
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
