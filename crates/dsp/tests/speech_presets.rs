//! The voices that come with the speech synth: each can be heard and is set
//! only to what there is.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::speech::params::{about, param as p};
use applause_dsp::speech::presets::{Sound, SOUNDS};
use applause_dsp::speech::throat::GENERATORS;
use speaking::{said, Stage, Sung};

fn loud(y: &[f32]) -> f64 {
    let sum: f64 = y.iter().map(|v| f64::from(*v).powi(2)).sum();
    10.0 * (sum / y.len() as f64).max(1e-12).log10()
}

#[test]
fn every_one_sets_what_there_is_to_where_it_can_go() {
    for (k, s) in SOUNDS.iter().enumerate() {
        assert_eq!(Sound::named(s.name).map(|s| s.name), Some(s.name));
        assert!(!SOUNDS[..k].iter().any(|o| o.name == s.name), "{}", s.name);
        let generator = (s.sets.iter()).find(|(id, _)| *id == p::GENERATOR);
        let generator = generator.map_or(0, |(_, v)| *v as u32);
        for &(id, v) in s.sets {
            let k = about(id).unwrap_or_else(|| panic!("{}: there is no {id}", s.name));
            assert!((k.min..=k.max).contains(&v), "{}: {} {v}", s.name, k.name);
            if let Some(own) = id.checked_sub(p::OWN_FIRST) {
                assert_eq!(own / p::OWN_EACH, generator, "{}: {}", s.name, k.name);
            }
        }
    }
    // One for every machine.
    for g in GENERATORS {
        let sets = |s: &&Sound| s.params().contains(&(p::GENERATOR, g.number as f32));
        assert!(SOUNDS.iter().any(|s| sets(&s)), "{}", g.name);
    }
}

#[test]
fn every_one_speaks_and_sings_about_as_loud_as_the_others() {
    for s in SOUNDS {
        let mut params = s.params();
        let y = said(44_100.0, &params, "Hello, how are you today?");
        let spoken = loud(&y);
        let seconds = y.len() as f64 / 44_100.0;
        params.push((p::MODE, 1.0));
        let y = Stage {
            rate: 44_100.0,
            long: 1.6,
            ..Stage::default()
        }
        .play(&params, &[Sung(0.2, 1.0, 57, "love")]);
        let sung = loud(&y);
        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!(
            "{:20} speaks {spoken:6.1} dB in {seconds:4.1} s, sings {sung:6.1} dB, {peak:.2} at most",
            s.name
        );
        assert!((-46.0..-20.0).contains(&spoken), "{}: {spoken}", s.name);
        assert!((-40.0..-15.0).contains(&sung), "{}: {sung}", s.name);
        assert!((1.6..5.0).contains(&seconds), "{}: {seconds}", s.name);
    }
}
