use super::*;
#[path = "../../tests/measure/clock.rs"]
mod clock;

use crate::{biquad_coeffs, run_biquad, BiquadState, FilterMode};

const SR: f32 = 48_000.0;

/// A machine at rest, with nothing random about it but the noise.
fn machine(sr: f32) -> DrumMachine {
    let mut d = DrumMachine::new();
    d.prepare(sr, MAX_BLOCK);
    d.set_param(param::HUMANISE, 0.0);
    d
}

fn on(frame: usize, pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::On {
        frame: frame as u32,
        pitch,
        velocity,
        channel: 0,
    }
}

/// Render `secs`, with `hits` as `(sample, note, velocity)`, in `block`s.
fn render(
    d: &mut DrumMachine,
    secs: f32,
    hits: &[(usize, u8, f32)],
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let len = (secs * d.sr) as usize;
    let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
    for at in (0..len).step_by(block) {
        let end = (at + block).min(len);
        let events: Vec<NoteEvent> = hits
            .iter()
            .filter(|h| (at..end).contains(&h.0))
            .map(|&(t, note, vel)| on(t - at, note, vel))
            .collect();
        d.process(&mut l[at..end], &mut r[at..end], &events);
    }
    (l, r)
}

/// One hit, alone, as one channel: the two added so that a drum in the middle
/// and one at the side measure the same.
fn hit(d: &mut DrumMachine, note: u8, secs: f32) -> Vec<f32> {
    let (l, r) = render(d, secs, &[(0, note, 1.0)], MAX_BLOCK);
    l.iter()
        .zip(&r)
        .map(|(l, r)| (l * l + r * r).sqrt().copysign(l + r))
        .collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn to_db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The loudest twentieth of a second, weighted roughly as an ear does.
fn loudness(x: &[f32], sr: f32) -> f32 {
    let mut x = x.to_vec();
    for c in [
        biquad_coeffs(FilterMode::HighPass, sr, 38.0, 0.5, 0.0),
        biquad_coeffs(FilterMode::HighShelf, sr, 1_500.0, 0.7, 4.0),
    ] {
        run_biquad(&c, &mut BiquadState::default(), &mut x);
    }
    let w = (0.05 * sr) as usize;
    x.windows(w).step_by(w / 8).map(rms).fold(0.0, f32::max)
}

/// Samples until it last passes `db` below its own peak, in seconds.
fn until(x: &[f32], db: f32, sr: f32) -> f32 {
    let floor = peak(x) * db2lin(-db);
    let last = x.iter().rposition(|v| v.abs() > floor).unwrap_or(0);
    last as f32 / sr
}

/// Where the energy is, as a crude centroid: the rate of zero crossings,
/// weighted by level, in hertz.
fn brightness(x: &[f32], sr: f32) -> f32 {
    // The ratio of the slope's energy to the signal's is the mean square
    // frequency, which is all "brighter" has to mean here.
    let slope: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    let level: f32 = x.iter().map(|v| v * v).sum();
    (slope / level.max(1e-12)).sqrt() * sr / std::f32::consts::TAU
}

/// Every note with every model of its slot: `(note, piece, slot, model)`.
fn every_model() -> impl Iterator<Item = (Piece, Slot, u8)> {
    Piece::ALL.iter().flat_map(|&p| {
        let slot = Slot::of(p);
        (1..slot.info().models.len() as u8).map(move |m| (p, slot, m))
    })
}

fn plain(slot: Slot, model: u8, sr: f32) -> DrumMachine {
    let mut d = machine(sr);
    d.set_param(param::of(slot, param::MODEL), model as f32);
    d
}

/// `(peak, loudness)` of a recipe as it stands, in dB.
fn measure(piece: Piece, slot: Slot, model: u8) -> (f32, f32) {
    let mut d = plain(slot, model, SR);
    let x = hit(&mut d, piece.gm(), 0.7);
    (to_db(peak(&x)), to_db(loudness(&x, SR)))
}

/// What to add to each recipe's trim, by note and model.
fn corrections() -> Vec<(u8, u8, f32)> {
    let all: Vec<_> = every_model()
        .map(|(p, slot, m)| (p, slot, m, measure(p, slot, m)))
        .collect();
    all.iter()
        .map(|&(p, slot, m, (peak, loud))| {
            let want = to_db(slot.info().peak);
            // How far under its peak a drum of this slot usually sounds.
            let mut under: Vec<f32> = all
                .iter()
                .filter(|a| a.1 == slot && a.2 <= acoustic::machines(slot))
                .map(|a| a.3 .0 - a.3 .1)
                .collect();
            under.sort_by(f32::total_cmp);
            let by_peak = want - peak;
            let by_loudness = want - under[under.len() / 2] - loud;
            let half = (by_peak + by_loudness) / 2.0;
            (p.gm(), m, half.min(by_peak + 2.0))
        })
        .collect()
}

/// `cargo test -p applause-dsp print_the_trims -- --ignored --nocapture`, and
/// paste what it prints over the table in `trims.rs`.
#[test]
#[ignore = "prints a table; run it after changing a recipe"]
fn print_the_trims() {
    let all = corrections();
    println!("static TRIMS: [&[f32]; 48] = [");
    for &p in Piece::ALL {
        let row: Vec<String> = all
            .iter()
            .filter(|c| c.0 == p.gm())
            .map(|&(note, m, by)| {
                // The machines' numbers are part of how projects sound.
                let by = if m <= acoustic::machines(Slot::of(p)) {
                    0.0
                } else {
                    by
                };
                format!("{:.1}", trims::db(note, m) + by)
            })
            .collect();
        println!("    &[{}], // {}", row.join(", "), p.name());
    }
    println!("];");
}

#[test]
fn the_trims_are_current() {
    let off: Vec<_> = corrections()
        .into_iter()
        .filter(|c| c.2.abs() > 1.0)
        .collect();
    assert!(
        off.is_empty(),
        "recipes have moved away from their trims (note, model, dB); \
         run print_the_trims: {off:?}"
    );
}

// --- what is saved -----------------------------------------------------------

/// Ids, model numbers and kit numbers are in saved projects. This is the list
/// of them; a change here that is not an addition breaks a project.
#[test]
fn every_number_a_project_stores_is_where_it_was() {
    let infos = DrumMachine::new().params();
    let id = |name: &str| infos.iter().find(|p| p.name == name).map(|p| p.id);
    for (name, want) in [
        ("kit", 0),
        ("volume", 1),
        ("tune", 2),
        ("decay", 3),
        ("drive", 4),
        ("glue", 5),
        ("room", 6),
        ("room size", 7),
        ("velocity", 8),
        ("humanise", 9),
        ("overheads", 10),
        ("snare buzz", 11),
        ("Kick model", 16),
        ("Kick level", 17),
        ("Kick pan", 18),
        ("Kick tune", 19),
        ("Kick decay", 20),
        ("Kick tone", 21),
        ("Kick click", 22),
        ("Kick drive", 23),
        ("Kick sweep", 24),
        ("Kick sweep time", 25),
        ("Kick 2 model", 32),
        ("Snare model", 48),
        ("Snare wires", 56),
        ("Snare wire decay", 57),
        ("Snare 2 model", 64),
        ("Rim model", 80),
        ("Clap model", 96),
        ("Closed Hat model", 112),
        ("Open Hat model", 128),
        ("Open Hat choke", 137),
        ("Low Tom model", 144),
        ("Mid Tom model", 160),
        ("High Tom model", 176),
        ("Crash model", 192),
        ("Ride model", 208),
        ("Splash/China model", 224),
        ("Bells model", 240),
        ("Shakers model", 256),
        ("Hand Drums model", 272),
        ("Latin model", 288),
        ("Latin depth", 297),
        ("Kick beater", 26),
        ("Kick size", 27),
        ("Kick front head", 28),
        ("Snare position", 58),
        ("Snare size", 59),
        ("Snare lower head", 60),
        ("Closed Hat open", 122),
        ("Open Hat open", 138),
        ("Open Hat size", 139),
        ("Low Tom position", 154),
        ("Crash size", 203),
        ("Ride edge", 218),
        ("Ride size", 219),
        ("Splash/China size", 235),
        ("Hand Drums position", 282),
        ("Kick mute", 29),
        ("Kick solo", 30),
        ("Latin solo", 302),
    ] {
        assert_eq!(id(name), Some(want), "{name}");
    }
    assert_eq!(infos.len(), (10 + 18 * 10 - 2) + 2 + 30 + 2 * 18);
    let mut ids: Vec<u32> = infos.iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), infos.len(), "no two knobs share an id");

    let kits: Vec<(u32, &str)> = KITS.iter().map(|k| (k.id, k.name)).collect();
    let want = [
        (0, "808"),
        (1, "909"),
        (2, "606"),
        (3, "CR-78"),
        (16, "Acoustic"),
        (17, "Rock"),
        (18, "Jazz Brushes"),
        (19, "Latin"),
        (20, "Studio"),
        (21, "Big Rock"),
        (22, "Jazz"),
        (23, "Brushes"),
        (24, "Dry Funk"),
        (25, "Percussion"),
        (32, "Techno"),
        (33, "House"),
        (34, "Trap"),
        (35, "Dubstep"),
        (36, "Electro"),
        (37, "Synthwave"),
        (38, "Industrial"),
        (39, "Hardcore"),
        (48, "Lo-Fi"),
        (49, "8-Bit"),
        (50, "FM"),
        (51, "Minimal"),
    ];
    assert_eq!(kits, want);

    use models::*;
    let lists: [(&[&str], &str); 12] = [
        (
            KICKS,
            "Kit 808 909 FM Sub Hardcore Acoustic Lo-Fi Techno Electro 8-Bit Studio Big Jazz Dry",
        ),
        (
            SNARES,
            "Kit 808 909 Acoustic FM Noise Tight Gated Brush Metal 8-Bit Studio Big Jazz Dry Rimshot Brush Tap Brush Swirl",
        ),
        (RIMS, "Kit 808 909 Cross Stick FM 8-Bit Studio"),
        (CLAPS, "Kit 808 909 Hands Snap Gated 8-Bit"),
        (HATS, "Kit 808 606 909 CR-78 Noise FM Acoustic 8-Bit Studio Dark"),
        (TOMS, "Kit 808 909 Acoustic FM Hexagon 8-Bit Studio Big Jazz Dry"),
        (CYMBALS, "Kit 808 909 Acoustic FM Noise 8-Bit Studio Dark"),
        (RIDES, "Kit 808 909 Acoustic FM 8-Bit Studio Dark"),
        (BELLS, "Kit 808 Struck FM 8-Bit Studio"),
        (SHAKERS, "Kit 808 Beads Metal 8-Bit Studio"),
        (HANDS, "Kit 808 Skin FM 8-Bit Studio"),
        (LATINS, "Kit 808 Wood FM 8-Bit"),
    ];
    for (list, want) in lists {
        assert_eq!(list.join(" "), want);
    }
}

#[test]
fn a_knob_reads_back_what_it_was_set_to_and_keeps_to_its_range() {
    let mut d = DrumMachine::new();
    for info in d.params() {
        assert!(
            (info.min..=info.max).contains(&info.default),
            "{}",
            info.name
        );
        assert_eq!(info.value, info.default, "{} starts at rest", info.name);
        assert!(info.section.is_some(), "{} has a heading", info.name);
        d.set_param(info.id, info.at(0.75));
        d.set_param(info.id, f32::NAN);
    }
    for (a, b) in d.params().iter().zip(DrumMachine::new().params()) {
        assert_eq!(a.value, b.at(0.75), "{}", a.name);
    }
    for info in d.params() {
        d.set_param(info.id, 1e9);
        d.set_param(9_999, 1.0);
    }
    assert!(d.params().iter().all(|p| p.value == p.max));
}

// --- every drum --------------------------------------------------------------

/// The piece a slot is named for.
fn first_of(slot: Slot) -> Piece {
    let mut ours = Piece::ALL.iter().filter(|p| Slot::of(**p) == slot);
    *ours.next().unwrap()
}

/// Loud enough to hear, no louder than full scale, and somewhere near what its
/// slot is in the mix.
#[test]
fn every_drum_of_every_kit_is_at_its_place_in_the_mix() {
    for kit in &KITS {
        for info in &INFO {
            let piece = first_of(info.slot);
            let mut d = machine(SR);
            d.set_param(param::KIT, kit.id as f32);
            let db = to_db(peak(&hit(&mut d, piece.gm(), 0.12)));
            let want = to_db(info.peak);
            assert!(
                db > want - 9.0 && db < (want + 7.0).min(0.0),
                "{} {} peaks at {db:.1} dB, its slot's own is {want:.1}",
                kit.name,
                piece.name()
            );
        }
    }
}

/// Every slot of a kit at once, and then silence: no steady offset, and in the
/// end real zeros, with no voice left running and the bus gone to sleep.
#[test]
fn every_kit_stops() {
    for kit in &KITS {
        let mut d = machine(SR);
        d.set_param(param::KIT, kit.id as f32);
        let mut events: Vec<_> = INFO
            .iter()
            .map(|i| on(0, first_of(i.slot).gm(), 0.6))
            .collect();
        let mut heard = Vec::new();
        loop {
            let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
            d.process(&mut l, &mut r, &events);
            events.clear();
            heard.extend(l.iter().zip(&r).map(|(l, r)| l + r));
            let ringing = d.voices.iter().any(|v| v.active);
            if !ringing && l == [0.0; 512] && r == [0.0; 512] {
                break;
            }
            assert!(heard.len() < 12 * SR as usize, "{} never stops", kit.name);
        }
        assert!(heard.iter().all(|x| x.is_finite()), "{}", kit.name);
        let dc = heard.iter().sum::<f32>() / heard.len() as f32;
        assert!(dc.abs() < 1e-3, "{} leans by {dc}", kit.name);
    }
}

#[test]
fn every_general_midi_note_sounds_with_every_model() {
    for (piece, slot, model) in every_model() {
        let mut d = plain(slot, model, SR);
        let x = hit(&mut d, piece.gm(), 0.1);
        let what = format!("{} as {}", piece.name(), slot.info().models[model as usize]);
        assert!(x.iter().all(|v| v.is_finite()), "{what}");
        assert!(peak(&x) > 0.04, "{what} peaks at {}", peak(&x));
    }
    let mut d = machine(SR);
    for note in (0..35).chain(83..128) {
        assert_eq!(peak(&hit(&mut d, note, 0.02)), 0.0, "{note} names no drum");
    }
}

/// How a hit's energy lies: octave bands down, three stretches of time across.
fn fingerprint(x: &[f32]) -> Vec<f32> {
    let total = rms(x).max(1e-9);
    let cut = [0, 960, 4_800, x.len()];
    let mut out = Vec::new();
    for octave in 0..9 {
        let c = biquad_coeffs(FilterMode::BandPass, SR, 60.0 * 2f32.powi(octave), 1.4, 0.0);
        let mut y = x.to_vec();
        // Three times over: a kick is so much louder at the bottom that a
        // gentle slope would hear nothing else in any band.
        for _ in 0..3 {
            run_biquad(&c, &mut BiquadState::default(), &mut y);
        }
        for w in cut.windows(2) {
            let share = rms(&y[w[0]..w[1]]) / total;
            out.push(to_db(share).max(-60.0));
        }
    }
    out
}

/// A different model is a different sound, and not by a hair: it differs from
/// its neighbours more than two hits of the same one do.
#[test]
fn the_models_of_a_slot_are_different_drums() {
    let apart = |a: &[f32], b: &[f32]| {
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32
    };
    let mut alike = Vec::new();
    for info in &INFO {
        let piece = first_of(info.slot);
        let prints: Vec<_> = (1..info.models.len())
            .map(|m| {
                let mut d = plain(info.slot, m as u8, SR);
                // The half of them that are noise, or struck, are only
                // themselves on the average of a few hits.
                let mut usual = || {
                    let hits: Vec<_> = (0..4)
                        .map(|_| fingerprint(&hit(&mut d, piece.gm(), 0.35)))
                        .collect();
                    let mean = |i: usize| hits.iter().map(|h| h[i]).sum::<f32>() / 4.0;
                    (0..hits[0].len()).map(mean).collect::<Vec<_>>()
                };
                (info.models[m], usual(), usual())
            })
            .collect();
        for (i, (name, a, again)) in prints.iter().enumerate() {
            let same = apart(a, again);
            for (other, b, _) in &prints[i + 1..] {
                let diff = apart(a, b);
                if diff < 1.5 || diff < same * 1.25 {
                    alike.push(format!(
                        "{}: {name} and {other} are {diff:.2} dB apart; two {name}s are {same:.2}",
                        info.name
                    ));
                }
            }
        }
    }
    assert!(alike.is_empty(), "{alike:#?}");
}

/// Turning any knob all the way does something, on every model there is.
#[test]
fn no_knob_is_dead() {
    let mut dead = Vec::new();
    for info in &INFO {
        // The piece a knob is most likely to mean something on.
        let piece = match info.slot {
            Slot::ClosedHat => Piece::HatPedal,
            Slot::Shakers => Piece::Tambourine,
            Slot::Latin => Piece::GuiroShort,
            slot => first_of(slot),
        };
        for model in 1..info.models.len() as u8 {
            let rest = hit(&mut plain(info.slot, model, SR), piece.gm(), 0.2);
            for knob in param::LEVEL..param::KNOBS {
                // The open hat's last knob is how it is cut off, tested below.
                let unused = match knob {
                    param::X => info.x.is_empty(),
                    param::Y => info.y.is_empty() || info.slot == Slot::OpenHat,
                    param::STRIKE => info.strike.is_empty(),
                    param::SIZE => info.size.is_empty(),
                    param::HEAD => info.head.is_empty(),
                    _ => false,
                };
                let machine = model <= acoustic::machines(info.slot);
                if unused || (machine && knob >= param::STRIKE) {
                    continue;
                }
                let (min, max, _) = slot_range(info, knob);
                // Only the knobs about length have to be waited for.
                let late = [param::SLOT_DECAY, param::Y].contains(&knob);
                let secs = if late { 0.2 } else { 0.06 };
                for to in [min, max] {
                    // Nothing is cleaner than clean.
                    if knob == param::SLOT_DRIVE && to == min {
                        continue;
                    }
                    let mut d = plain(info.slot, model, SR);
                    d.set_param(param::of(info.slot, knob), to);
                    let (l, r) = render(&mut d, secs, &[(0, piece.gm(), 1.0)], 512);
                    let moved = l
                        .iter()
                        .zip(&r)
                        .zip(&rest)
                        .map(|((l, r), was)| {
                            let was = was / 2f32.sqrt();
                            (l - was).abs().max((r - was).abs())
                        })
                        .fold(0.0, f32::max);
                    if moved < 0.03 * peak(&rest) {
                        let name = info.models[model as usize];
                        dead.push(format!("{} / {name}: knob {knob} at {to}", info.name));
                    }
                }
            }
        }
    }
    assert!(dead.is_empty(), "{dead:#?}");
}

#[test]
fn a_drum_is_the_same_drum_at_any_sample_rate() {
    for (slot, model, note) in [
        (Slot::Kick, 1, 36),
        (Slot::Kick, 6, 36),
        (Slot::Snare, 1, 38),
        (Slot::Snare, 3, 38),
        (Slot::Clap, 1, 39),
        (Slot::ClosedHat, 1, 42),
        (Slot::OpenHat, 7, 46),
        (Slot::MidTom, 4, 47),
        (Slot::Crash, 1, 49),
        (Slot::Bells, 2, 56),
        (Slot::Latin, 2, 74),
    ] {
        let at = |sr: f32| {
            let x = hit(&mut plain(slot, model, sr), note, 1.0);
            let x = {
                // Compare what can be heard.
                let mut x = x;
                let c = biquad_coeffs(FilterMode::LowPass, sr, 12_000.0, 0.7, 0.0);
                run_biquad(&c, &mut BiquadState::default(), &mut x);
                x
            };
            (
                to_db(loudness(&x, sr)),
                until(&x, 20.0, sr),
                brightness(&x, sr),
            )
        };
        let (loud, long, bright) = at(48_000.0);
        for sr in [44_100.0, 96_000.0] {
            let (l, t, b) = at(sr);
            let what = format!("note {note} model {model} at {sr}");
            assert!(
                (l - loud).abs() < 2.0,
                "{what}: {l:.1} dB against {loud:.1}"
            );
            assert!(
                (t / long - 1.0).abs() < 0.35,
                "{what}: {t:.3} s against {long:.3}"
            );
            assert!(
                (b / bright - 1.0).abs() < 0.25,
                "{what}: {b:.0} Hz against {bright:.0}"
            );
        }
    }
}

// --- kits and knobs ----------------------------------------------------------

#[test]
fn a_model_chosen_by_name_is_the_same_in_every_kit() {
    let kick = |kit: f32| {
        let mut d = machine(SR);
        d.set_param(param::KIT, kit);
        d.set_param(param::of(Slot::Kick, param::MODEL), 2.0);
        for bus in [param::DRIVE, param::GLUE, param::ROOM] {
            d.set_param(bus, -100.0);
        }
        hit(&mut d, 36, 0.3)
    };
    let here = kick(0.0);
    assert!(peak(&here) > 0.1);
    for kit in [1.0, 16.0, 32.0, 39.0, 51.0] {
        assert!(kick(kit) == here, "kit {kit}");
    }
}

#[test]
fn changing_the_kit_moves_no_other_knob() {
    let mut d = DrumMachine::new();
    d.set_param(param::of(Slot::Snare, param::SLOT_TUNE), 3.0);
    let before: Vec<f32> = d.params().iter().skip(1).map(|p| p.value).collect();
    d.set_param(param::KIT, 17.0);
    let after: Vec<f32> = d.params().iter().skip(1).map(|p| p.value).collect();
    assert_eq!(before, after);
    // A value between two kits is the one below, as the chooser shows it.
    assert_eq!(kit_at(17.6).name, "Rock");
    assert_eq!(kit_at(19.9).name, "Latin");
    assert_eq!(kit_at(30.0).name, "Percussion");
    assert_eq!(kit_at(99.0).name, "Minimal");
}

#[test]
fn tune_and_decay_do_what_they_say() {
    // Upward zero crossings in the stretch after the sweep is over.
    let pitch = |d: &mut DrumMachine| {
        let x = hit(d, 36, 0.4);
        let x = &x[(0.1 * SR) as usize..(0.3 * SR) as usize];
        let ups: Vec<usize> = (1..x.len())
            .filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0)
            .collect();
        (ups.len() - 1) as f32 * SR / (ups[ups.len() - 1] - ups[0]) as f32
    };
    let at_rest = pitch(&mut machine(SR));
    for id in [param::TUNE, param::of(Slot::Kick, param::SLOT_TUNE)] {
        let mut d = machine(SR);
        d.set_param(id, 12.0);
        let ratio = pitch(&mut d) / at_rest;
        assert!((ratio - 2.0).abs() < 0.05, "an octave up is {ratio}");
    }
    let long = |percent: f32| {
        let mut d = machine(SR);
        d.set_param(param::of(Slot::Kick, param::SLOT_DECAY), percent);
        until(&hit(&mut d, 36, 2.0), 30.0, SR)
    };
    let ratio = long(200.0) / long(100.0);
    assert!((ratio - 2.0).abs() < 0.15, "twice as long is {ratio}");
}

#[test]
fn a_slot_turned_all_the_way_down_is_off_and_pan_moves_it() {
    let mut d = machine(SR);
    d.set_param(param::of(Slot::Snare, param::LEVEL), OFF_DB);
    assert_eq!(peak(&hit(&mut d, 38, 0.1)), 0.0);
    let mut d = machine(SR);
    d.set_param(param::of(Slot::Snare, param::PAN), 100.0);
    let (l, r) = render(&mut d, 0.1, &[(0, 38, 1.0)], 512);
    assert!(peak(&l) < 1e-3 * peak(&r), "{} {}", peak(&l), peak(&r));
}

#[test]
fn a_softer_hit_is_quieter_and_duller_unless_told_not_to_be() {
    let strike = |sens: f32, velocity: f32| {
        let mut d = machine(SR);
        d.set_param(param::KIT, 16.0);
        d.set_param(param::ROOM, -100.0);
        d.set_param(param::VELOCITY, sens);
        render(&mut d, 0.2, &[(0, 36, velocity)], 512).0
    };
    let (hard, soft) = (strike(75.0, 1.0), strike(75.0, 0.4));
    let fall = to_db(peak(&hard) / peak(&soft));
    assert!((8.0..25.0).contains(&fall), "fell {fall:.1} dB");
    assert!(brightness(&soft, SR) < 0.9 * brightness(&hard, SR));
    assert!(strike(0.0, 1.0) == strike(0.0, 0.4), "sensitivity off");
}

// --- time --------------------------------------------------------------------

#[test]
fn a_hit_starts_on_the_sample_it_was_written_on() {
    for note in [36, 38, 42, 47, 56] {
        for frame in [0, 1, 100, 511, 700] {
            let (l, _) = render(&mut machine(SR), 0.05, &[(frame, note, 1.0)], 512);
            let first = l.iter().position(|x| *x != 0.0).unwrap();
            // A sine leaves from zero, so its first sample says nothing.
            assert!(
                (frame..=frame + 1).contains(&first),
                "{note} at {frame}: {first}"
            );
        }
    }
}

/// Two bars with a bit of everything, off the block grid.
fn beat() -> Vec<(usize, u8, f32)> {
    let mut hits = Vec::new();
    for i in 0..16usize {
        let at = i * 4_987;
        hits.push((at, [42, 46, 42, 44][i % 4], 0.5 + 0.03 * i as f32));
        hits.push((at + 11, [36, 41, 38, 63][i % 4], 0.9));
        if i % 5 == 0 {
            hits.push((at + 11, 49, 0.7));
        }
    }
    hits
}

#[test]
fn a_render_does_not_depend_on_the_block_size() {
    for kit in [0.0, 16.0, 37.0, 38.0] {
        let play = |block: usize| {
            let mut d = DrumMachine::new();
            d.prepare(SR, 512);
            d.set_param(param::KIT, kit);
            render(&mut d, 2.0, &beat(), block)
        };
        let whole = play(512);
        assert!(play(512) == whole, "two renders are the same");
        assert!(play(64) == whole, "in 64s, kit {kit}");
        assert!(play(77) == whole, "in 77s, kit {kit}");
    }
}

#[test]
fn playing_it_again_after_a_stop_is_the_same_render() {
    let mut d = DrumMachine::new();
    d.prepare(SR, 512);
    d.set_param(param::KIT, 17.0);
    let first = render(&mut d, 2.0, &beat(), 512);
    // Somebody plays a few notes, then stops.
    render(&mut d, 0.3, &[(0, 38, 1.0), (900, 49, 1.0)], 512);
    d.all_notes_off();
    render(&mut d, 4.0, &[], 512);
    assert!(render(&mut d, 2.0, &beat(), 512) == first);
}

#[test]
fn no_two_hits_are_quite_alike() {
    let mut d = DrumMachine::new();
    d.prepare(SR, 512);
    let first = hit(&mut d, 36, 1.5);
    let second = hit(&mut d, 36, 1.5);
    assert!(first != second);
    let apart = to_db(peak(&first) / peak(&second)).abs();
    assert!(apart < 1.5, "but near enough: {apart} dB");
    // With the knob down only the noise differs, and this kick has none.
    let mut d = machine(SR);
    assert!(hit(&mut d, 36, 2.0) == hit(&mut d, 36, 2.0));
}

// --- one drum at a time ------------------------------------------------------

#[test]
fn a_closed_hat_cuts_an_open_one_and_so_on() {
    for (long, short) in [(46, 42), (46, 44), (81, 80), (79, 78), (72, 71), (74, 73)] {
        let late = |hits: &[(usize, u8, f32)]| {
            let x = render(&mut machine(SR), 0.6, hits, 512).0;
            rms(&x[12_000..16_000])
        };
        // Short ones are over by then; only a long one left alone is heard.
        let alone = late(&[(0, long, 1.0)]);
        let cut = late(&[(0, long, 1.0), (2_400, short, 1.0)]);
        let only = late(&[(2_400, short, 1.0)]);
        assert!(
            cut - only < 0.1 * alone,
            "{long} after {short}: {cut} of {alone}"
        );
    }
    // But a kick leaves a crash alone.
    let late =
        |hits: &[(usize, u8, f32)]| rms(&render(&mut machine(SR), 0.6, hits, 512).0[24_000..]);
    assert!(late(&[(0, 49, 1.0), (2_400, 37, 1.0)]) > 0.9 * late(&[(0, 49, 1.0)]));
}

#[test]
fn the_choke_knob_is_how_fast_an_open_hat_closes() {
    let after = |knob: f32| {
        let mut d = machine(SR);
        d.set_param(param::of(Slot::OpenHat, param::Y), knob);
        d.set_param(param::of(Slot::ClosedHat, param::LEVEL), OFF_DB);
        let x = render(&mut d, 0.4, &[(0, 46, 1.0), (2_400, 42, 1.0)], 512).0;
        rms(&x[2_900..5_000])
    };
    let (fast, rest, slow) = (after(-100.0), after(0.0), after(100.0));
    assert!(
        fast < 0.3 * rest && rest < 0.7 * slow,
        "{fast} {rest} {slow}"
    );
}

/// The biggest step between two samples of a fast roll is the biggest step of
/// a slow one: nothing is cut off sharply to make way.
#[test]
fn a_fast_roll_does_not_click() {
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    };
    for (kit, note) in [(0.0, 36), (34.0, 36), (33.0, 35), (16.0, 47), (49.0, 41)] {
        let roll = |every: usize| {
            let mut d = machine(SR);
            d.set_param(param::KIT, kit);
            let hits: Vec<_> = (0..30).map(|i| (i * every, note, 1.0)).collect();
            step(&render(&mut d, (30 * every) as f32 / SR, &hits, 512).0)
        };
        let (slow, fast) = (roll(9_600), roll(1_237));
        assert!(
            fast < slow * 1.3,
            "kit {kit} note {note}: {fast} against {slow}"
        );
    }
}

#[test]
fn more_hits_than_voices_steal_without_a_bang() {
    let mut d = machine(SR);
    d.set_param(param::DECAY, 500.0);
    // Every drum there is, four times over in a tenth of a second.
    let hits: Vec<_> = (0..4 * 48)
        .map(|i| (i * 25, 35 + (i % 48) as u8, 0.3))
        .collect();
    let (l, r) = render(&mut d, 0.5, &hits, 512);
    assert!(l.iter().chain(&r).all(|x| x.is_finite()));
    assert!(peak(&l) < 2.0, "{}", peak(&l));
    assert!(d.voices.iter().filter(|v| v.active).count() <= N_VOICES);
}

#[test]
fn a_note_off_means_nothing_and_all_notes_off_means_it() {
    let play = |then: Option<NoteEvent>| {
        let mut d = machine(SR);
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        d.process(&mut l, &mut r, &[on(0, 36, 1.0)]);
        d.process(&mut l, &mut r, then.as_slice());
        render(&mut d, 0.3, &[], 512).0
    };
    let left = play(None);
    let off = NoteEvent::Off {
        frame: 5,
        pitch: 36,
        channel: 0,
    };
    assert!(play(Some(off)) == left);
    let cc = NoteEvent::Cc {
        frame: 5,
        controller: 123,
        value: 0,
        channel: 0,
    };
    assert!(rms(&play(Some(cc))[6_000..]) < 1e-4 && rms(&left[6_000..]) > 1e-2);
    // A note-on at no velocity is a note-off, as everywhere in MIDI.
    assert_eq!(
        peak(&render(&mut machine(SR), 0.1, &[(0, 36, 0.0)], 512).0),
        0.0
    );
}

#[test]
fn a_bend_moves_every_drum_and_a_notes_own_bend_moves_that_one() {
    let play = |e: Option<NoteEvent>| {
        let mut d = machine(SR);
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        d.process(&mut l, &mut r, &[on(0, 41, 1.0)]);
        d.process(&mut l, &mut r, e.as_slice());
        let x = render(&mut d, 0.15, &[], 512).0;
        brightness(&x, SR)
    };
    let still = play(None);
    let up = play(Some(NoteEvent::PitchBend {
        frame: 0,
        value: 8_191,
        channel: 0,
    }));
    assert!(
        (up / still - 1.122).abs() < 0.03,
        "two semitones: {}",
        up / still
    );
    let tuned = |pitch| {
        play(Some(NoteEvent::Expression {
            frame: 0,
            pitch,
            which: NoteExpr::Tuning,
            value: 12.0,
        }))
    };
    assert!((tuned(41) / still - 2.0).abs() < 0.1);
    assert!((tuned(42) / still - 1.0).abs() < 0.01, "somebody else's");
}

/// A busy bar of the heaviest kit, in this debug build, in well under the time
/// it takes to play. (Optimised it is about nine times
/// cheaper: 1.6 % when this was written.)
#[test]
fn a_busy_pattern_keeps_up_with_time() {
    let hits: Vec<_> = (0..64usize)
        .flat_map(|i| {
            let at = i * 6_000 / 4;
            [
                (at, 42, 0.8),
                (at, [36, 38, 49, 51][i % 4], 0.9),
                (at, 70, 0.5),
            ]
        })
        .collect();
    let secs = 2.0;
    // The best of three: the question is what it costs, not what else this
    // computer is doing.
    let best = (0..3)
        .map(|_| {
            let mut d = machine(SR);
            d.set_param(param::KIT, 17.0);
            // (The time this thread was given: with every other test of the
            // crate running beside it, the clock on the wall says more about
            // them.)
            let t = clock::now();
            render(&mut d, secs, &hits, 512);
            t.elapsed().as_secs_f32()
        })
        .fold(f32::MAX, f32::min);
    eprintln!("busy pattern: {:.1}% of real time", 100.0 * best / secs);
    assert!(best < secs * 0.6, "{best} s for {secs} s");
}
