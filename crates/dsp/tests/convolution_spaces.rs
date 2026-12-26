//! **The spaces it comes with are what they say**: they die away in the time
//! they are said to, band by band, are about as loud as one another, and do not
//! fall apart in mono.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::convolution::shape::{Picture, Sound, CENTRES};
use applause_dsp::effects::convolution::spaces;
use measure::*;

/// Seconds to fall 60 dB, going by how long −5 to −35 takes, with only what is
/// about `hz` listened to, and backwards, so that the filter's own ringing is
/// not taken for the room's.
fn rings(x: &[f32], hz: f32) -> f32 {
    let mut x: Vec<f32> = x.iter().rev().copied().collect();
    let w = std::f32::consts::TAU * hz / RATE;
    let alpha = w.sin() / (2.0 * 1.4);
    let a0 = 1.0 + alpha;
    let (b0, a1, a2) = (alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    for _ in 0..2 {
        let mut m = [0.0f32; 4];
        for x in &mut x {
            let y = b0 * (*x - m[1]) - a1 * m[2] - a2 * m[3];
            m = [*x, m[0], y, m[2]];
            *x = y;
        }
    }
    let mut sum = 0.0f64;
    let left: Vec<f32> = x
        .iter()
        .map(|x| {
            sum += f64::from(x * x);
            10.0 * sum.max(1e-30).log10() as f32
        })
        .collect();
    let top = left[left.len() - 1];
    let at = |db: f32| {
        let k = left.iter().rposition(|x| *x < top + db).unwrap_or(0);
        left.len() - k
    };
    (at(-35.0) - at(-5.0)) as f32 / RATE * 2.0
}

/// The left and the right of what a click on the left makes, at the level it is
/// played at.
fn ears(sound: &Sound) -> [Vec<f32>; 2] {
    let picture = Picture::of(&sound.sides, sound.rate, 240);
    let gain = picture.loudness().sqrt().recip();
    [0, 1].map(|s| {
        let side = &sound.sides[s % sound.sides.len()];
        side.iter().map(|x| x * gain).collect()
    })
}

/// Within an eighth, or a few hundredths of a second.
fn agrees(got: f32, said: f32) -> bool {
    (0.86..1.15).contains(&(got / said)) || (got - said).abs() < 0.05
}

#[test]
fn every_room_dies_away_in_the_time_it_says_in_every_octave() {
    let mut furthest = 1.0f32;
    for space in spaces::all() {
        let Some(said) = space.times() else { continue };
        // Nothing comes back from the sky, so what is said is only the walls'.
        if space.name == "Courtyard" {
            continue;
        }
        let sound = space.make();
        for (hz, said) in CENTRES.iter().zip(said) {
            // Both ears, and both sources: more to go by.
            let each = sound.sides.iter().map(|s| rings(s, *hz));
            let got = each.sum::<f32>() / sound.sides.len() as f32;
            let by = (got / said).max(said / got);
            if *said > 0.4 {
                furthest = furthest.max(by);
            }
            assert!(
                agrees(got, *said),
                "{}, {hz} Hz: {got} s of {said}",
                space.name
            );
        }
    }
    println!("at most {:.0} % off", 100.0 * (furthest - 1.0));
}

#[test]
fn none_of_them_falls_apart_in_mono() {
    for space in spaces::all() {
        let [l, r] = ears(&space.make());
        let mono: Vec<f32> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)).collect();
        // Two that have nothing to do with one another lose 3 dB, and two that
        // are at odds lose more.
        let both = |f: &dyn Fn(&[f32]) -> f32| 0.5 * (f(&l) + f(&r));
        let lost = both(&|x| db(rms(x))) - db(rms(&mono));
        assert!(lost < 3.7, "{} loses {lost} dB", space.name);
        for hz in CENTRES {
            let of = |x: &[f32]| db(band(x, hz));
            let lost = both(&of) - of(&mono);
            // A spring is few echoes, so there is more chance in it.
            assert!(lost < 8.0, "{} loses {lost} dB at {hz} Hz", space.name);
        }
    }
}

/// How much of `x` is about `hz`.
fn band(x: &[f32], hz: f32) -> f32 {
    let w = std::f32::consts::TAU * hz / RATE;
    let alpha = w.sin() / (2.0 * 1.4);
    let a0 = 1.0 + alpha;
    let (b0, a1, a2) = (alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let mut m = [0.0f32; 4];
    let mut sum = 0.0f64;
    for x in x {
        let y = b0 * (x - m[1]) - a1 * m[2] - a2 * m[3];
        m = [*x, m[0], y, m[2]];
        sum += f64::from(y * y);
    }
    sum.sqrt() as f32
}

#[test]
fn they_are_the_same_every_time() {
    for space in spaces::all().iter().step_by(5) {
        assert!(space.make().sides == space.make().sides, "{}", space.name);
    }
}

#[test]
fn every_one_has_a_name_and_a_number_and_a_heading_of_its_own() {
    let all = spaces::all();
    for (a, b) in all.iter().zip(&all[1..]) {
        assert!(a.number < b.number, "{} is out of order", b.name);
    }
    for space in all {
        assert_eq!(spaces::called(space.name).unwrap().number, space.number);
        assert!(!space.about.is_empty());
        let about = space.about.to_lowercase();
        let claims = ["recorded", "sampled", "captured"];
        assert!(claims.iter().all(|c| !about.contains(c)), "{}", space.name);
    }
}

/// ```text
/// cargo test -p applause-dsp --test convolution_spaces what_they -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a measurement"]
fn what_they_are() {
    let out = std::env::var("OUT").ok();
    for space in spaces::all() {
        let began = clock::now();
        let sound = space.make();
        let took = began.elapsed().as_secs_f64() * 1e3;
        let picture = Picture::of(&sound.sides, sound.rate, 240);
        let gain = picture.loudness().sqrt().recip();
        let (times, _) = picture.times();
        let [l, r] = ears(&sound);
        let mono: Vec<f32> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)).collect();
        let folds = db(rms(&mono)) - 0.5 * (db(rms(&l)) + db(rms(&r)));
        print!(
            "{:>3} {:<20} {took:>5.0} ms {:>5.2} s {:>4.1} MB gain {:>6.1} dB peak {:>5.1} mono {folds:>5.1} |",
            space.number,
            space.name,
            sound.seconds(),
            sound.bytes() as f32 / 1e6,
            db(gain),
            db(peak(&l)),
        );
        for (b, hz) in CENTRES.iter().enumerate() {
            let said = space.times().map_or(0.0, |t| t[b]);
            print!(" {:.2}/{:.2}/{said:.2}", rings(&l, *hz), times[b]);
        }
        println!();
        if let Some(out) = &out {
            let scale = 0.7 / peak(&l).max(peak(&r));
            let [l, r] = [&l, &r].map(|x| x.iter().map(|x| x * scale).collect::<Vec<f32>>());
            let path = format!("{out}/{:03}.wav", space.number);
            applause_audio_file::write_f32(path.as_ref(), &[&l, &r], 48_000).unwrap();
        }
    }
}
