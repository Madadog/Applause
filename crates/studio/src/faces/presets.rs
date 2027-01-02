//! **The presets that come with the built-ins**, and the button that lists
//! them beside the ones saved here.
//!
//! A preset that comes with Applause is the parameters it sets and nothing
//! else; everything it does not name is where it rests. It is loaded the way a
//! saved one is ([`crate::presets`]): one undoable edit.

use applause_model::ids::TrackId;
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot,
};
use applause_session::effects::eq::{param, Field as F, Kind, Place};
use applause_session::spectral::presets as spectral;
use applause_session::strings::instruments::{FAMILIES, INSTRUMENTS};
use applause_session::synth;
use applause_session::winds::instruments as winds;
use egui::Ui;

use crate::intent::{Intent, Preset};
use crate::presets::Library;

/// What one sets.
type Sets = Vec<(u32, f32)>;

/// The presets that come with `plugin`, by name, in the order they are listed.
pub fn factory(plugin: &PluginRef) -> Vec<(&'static str, Sets)> {
    match plugin {
        PluginRef::Builtin(id) => builtin(*id),
        _ => Vec::new(),
    }
}

/// A sound that comes with a built-in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound {
    pub of: BuiltinId,
    /// The heading it is under, if it has one.
    pub family: &'static str,
    pub name: &'static str,
}

/// Every sound of every built-in, as they are listed. Gathered once.
pub fn sounds() -> &'static [Sound] {
    static ALL: std::sync::OnceLock<Vec<Sound>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let of_one = |of: BuiltinId| {
            let plugin = PluginRef::Builtin(of);
            let families = families(&plugin);
            let under = move |name: &str| {
                let it = families.iter().find(|(_, names)| names.contains(&name));
                it.map_or("", |(family, _)| *family)
            };
            builtin(of).into_iter().map(move |(name, _)| Sound { of, family: under(name), name })
        };
        BuiltinId::ALL.into_iter().flat_map(of_one).collect()
    })
}

/// One of them, as a patch.
pub fn patch(plugin: &PluginRef, name: &str) -> Option<Patch> {
    let (_, sets) = factory(plugin).into_iter().find(|(n, _)| *n == name)?;
    let on_the_shelf = shelf(plugin).iter().find(|p| p.name == name);
    Some(Patch {
        params: sets.into_iter().map(|(id, v)| (id, v.into())).collect(),
        state: on_the_shelf.and_then(|p| p.state.clone()).map(Into::into),
        sounds: Vec::new(),
    })
}

/// `patch`, one of these, as it is put on `instance`: a sampler keeps the
/// recordings it has, and gets what the preset does to them.
pub fn over(instance: &PluginInstance, patch: Patch) -> Patch {
    let is = |id| instance.plugin == PluginRef::Builtin(id);
    let sampler = is(BuiltinId::Sampler) && !instance.sounds.is_empty();
    // So does what has learned a noise, and it keeps that.
    match sampler || is(BuiltinId::NoiseRemover) {
        true => Patch {
            params: patch.params,
            state: instance.state.clone(),
            sounds: instance.sounds.clone(),
        },
        false => patch,
    }
}

/// The ones that say for themselves what they come with.
fn shelf(plugin: &PluginRef) -> &'static [applause_session::shelf::Preset] {
    super::builtin(plugin).map_or(&[], applause_session::shelf::presets)
}

fn builtin(id: BuiltinId) -> Vec<(&'static str, Sets)> {
    let shelf = applause_session::shelf::presets(id);
    if !shelf.is_empty() {
        return shelf.iter().map(|p| (p.name, p.sets.clone())).collect();
    }
    match id {
        BuiltinId::Eq => eq(),
        BuiltinId::Compressor => compressor(),
        BuiltinId::Gate => gate(),
        BuiltinId::Delay => delay(),
        BuiltinId::Reverb => reverb(),
        BuiltinId::Saturator => saturator(),
        BuiltinId::Filter => filter(),
        BuiltinId::StereoUtil => stereo(),
        BuiltinId::Chorus => chorus(),
        BuiltinId::Flanger => flanger(),
        BuiltinId::PolySynth => {
            let all = synth::presets::all().iter();
            all.map(|p| (p.name, p.sets.clone())).collect()
        }
        BuiltinId::Strings => super::strings::SETS.clone(),
        BuiltinId::Winds => super::winds::SETS.clone(),
        BuiltinId::Modular => {
            let all = applause_session::modular::presets::all().iter();
            all.map(|p| (p.name, p.sets.clone())).collect()
        }
        BuiltinId::Spectral => spectral::PRESETS
            .iter()
            .map(|p| (p.name, p.sets.clone()))
            .collect(),
        id => super::borrowed::presets(id),
    }
}

/// What the ones that come with `plugin` are for, where there are too many for
/// one list: each heading, and which are under it.
pub fn families(plugin: &PluginRef) -> Vec<(&'static str, Vec<&'static str>)> {
    let shelf = shelf(plugin);
    if !shelf.is_empty() {
        let mut out: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
        for p in shelf {
            match out.iter_mut().find(|(f, _)| *f == p.family) {
                Some((_, names)) => names.push(p.name),
                None => out.push((p.family, vec![p.name])),
            }
        }
        // All under one heading are under none.
        out.retain(|(_, names)| names.len() < shelf.len());
        return out;
    }
    if *plugin == PluginRef::Builtin(BuiltinId::Strings) {
        let of = |f| INSTRUMENTS.iter().filter(move |i| i.family == f);
        let named = |f: &&'static str| (*f, of(*f).map(|i| i.name).collect());
        return FAMILIES.iter().map(named).collect();
    }
    if *plugin == PluginRef::Builtin(BuiltinId::Winds) {
        let of = |f| winds::INSTRUMENTS.iter().filter(move |i| i.family == f);
        let named = |f: &&'static str| (*f, of(*f).map(|i| i.name).collect());
        return winds::FAMILIES.iter().map(named).collect();
    }
    if *plugin == PluginRef::Builtin(BuiltinId::Modular) {
        use applause_session::modular::presets::{all, FAMILIES};
        let of = |f| all().iter().filter(move |p| p.family == f).map(|p| p.name);
        return FAMILIES.iter().map(|f| (*f, of(*f).collect())).collect();
    }
    if *plugin == PluginRef::Builtin(BuiltinId::Spectral) {
        let of = |f| spectral::PRESETS.iter().filter(move |p| p.family == f);
        let named = |f: &&'static str| (*f, of(*f).map(|p| p.name).collect());
        return spectral::FAMILIES.iter().map(named).collect();
    }
    if *plugin != PluginRef::Builtin(BuiltinId::PolySynth) {
        return Vec::new();
    }
    let all = synth::presets::all();
    let of = |f| all.iter().filter(move |p| p.family == f).map(|p| p.name);
    let each = synth::presets::Family::ALL.into_iter();
    each.map(|f| (f.name(), of(f).collect())).collect()
}

/// An equalizer band, on.
fn band(n: usize, kind: Kind, freq: f32, gain: f32, q: f32) -> Sets {
    let mut out = vec![(param(n, F::Freq), freq), (param(n, F::Gain), gain)];
    // A band that is there from the start says only what is different.
    if n != 1 || q != 0.7 {
        out.push((param(n, F::Q), q));
    }
    if n > 2 {
        out.push((param(n, F::On), 1.0));
        out.push((param(n, F::Kind), kind as u8 as f32));
    }
    out
}

fn low_cut(freq: f32, slope: u32) -> Sets {
    let mut out = band(3, Kind::HighPass, freq, 0.0, 0.707);
    out.push((param(3, F::Slope), slope as f32));
    out
}

fn eq() -> Vec<(&'static str, Sets)> {
    use Kind::*;
    let on = |n: usize, range: f32, threshold: f32| {
        vec![
            (param(n, F::Range), range),
            (param(n, F::Threshold), threshold),
        ]
    };
    vec![
        ("Clean Low End", low_cut(35.0, 3)),
        (
            "Vocal",
            [
                low_cut(90.0, 3),
                band(1, Bell, 320.0, -2.5, 1.1),
                band(4, Bell, 3_200.0, 2.0, 0.9),
                band(5, Bell, 6_800.0, 0.0, 2.5),
                on(5, -5.0, -34.0),
                band(2, HighShelf, 11_000.0, 2.5, 0.707),
            ]
            .concat(),
        ),
        (
            "Kick",
            [
                low_cut(28.0, 3),
                band(4, Bell, 58.0, 3.5, 1.2),
                band(1, Bell, 350.0, -4.0, 1.0),
                band(5, Bell, 3_500.0, 3.0, 1.2),
            ]
            .concat(),
        ),
        (
            "Bass",
            [
                low_cut(30.0, 1),
                band(0, LowShelf, 90.0, 2.0, 0.707),
                band(1, Bell, 260.0, -3.0, 1.0),
                band(4, Bell, 900.0, 2.0, 1.0),
            ]
            .concat(),
        ),
        (
            "Guitar Room",
            [
                low_cut(80.0, 1),
                band(1, Bell, 240.0, -2.0, 1.0),
                band(4, Bell, 2_600.0, 1.5, 0.8),
                band(2, HighShelf, 9_000.0, 1.5, 0.707),
            ]
            .concat(),
        ),
        ("Air", band(2, HighShelf, 12_000.0, 4.0, 0.5)),
        ("Warm Tilt", band(3, Tilt, 900.0, -3.0, 1.0)),
        (
            "Wide and Tight",
            [
                vec![(param(3, F::Place), Place::Side as u8 as f32)],
                low_cut(120.0, 1),
                band(4, HighShelf, 7_000.0, 2.0, 0.707),
                vec![(param(4, F::Place), Place::Side as u8 as f32)],
            ]
            .concat(),
        ),
        (
            "Telephone",
            [
                low_cut(350.0, 4),
                band(4, LowPass, 3_200.0, 0.0, 0.707),
                vec![(param(4, F::Slope), 4.0)],
                band(1, Bell, 1_400.0, 6.0, 0.9),
            ]
            .concat(),
        ),
        (
            "Tame the Harshness",
            [
                band(4, Bell, 2_800.0, 0.0, 1.4),
                on(4, -6.0, -36.0),
                band(5, Bell, 5_200.0, 0.0, 1.8),
                on(5, -5.0, -40.0),
            ]
            .concat(),
        ),
    ]
}

fn compressor() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::Compressor as C;
    // Threshold, ratio, attack, release and knee, and whatever else.
    let set = |[threshold, ratio, attack, release, knee]: [f32; 5], more: &[(u32, f32)]| {
        let mut out = vec![
            (C::THRESHOLD, threshold),
            (C::RATIO, ratio),
            (C::ATTACK, attack),
            (C::RELEASE, release),
            (C::KNEE, knee),
        ];
        out.extend(more);
        out
    };
    let auto = (C::AUTO_MAKEUP, 1.0);
    let average = (C::DETECTOR, 1.0);
    vec![
        (
            "Gentle Glue",
            set(
                [-16.0, 2.0, 30.0, 180.0, 10.0],
                &[average, (C::KEY_LOW, 90.0)],
            ),
        ),
        ("Vocal", set([-24.0, 3.0, 6.0, 90.0, 8.0], &[auto])),
        ("Bass", set([-24.0, 5.0, 18.0, 140.0, 4.0], &[auto])),
        ("Drum Punch", set([-20.0, 5.0, 28.0, 70.0, 3.0], &[auto])),
        (
            "Parallel Crush",
            set(
                [-38.0, 12.0, 1.0, 80.0, 6.0],
                &[(C::MIX, 0.35), (C::MAKEUP, 12.0)],
            ),
        ),
        ("Pump to a Key", set([-32.0, 10.0, 1.0, 220.0, 4.0], &[])),
        (
            "De-ess",
            set(
                [-34.0, 5.0, 0.6, 50.0, 6.0],
                &[(C::KEY_LOW, 2_000.0), (C::MIX, 0.8)],
            ),
        ),
        ("Catch the Peaks", set([-6.0, 20.0, 0.1, 50.0, 0.0], &[])),
    ]
}

fn gate() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::Gate as G;
    // Threshold, hysteresis, range, attack, hold and release.
    let set = |[threshold, shuts, range, attack, hold, release]: [f32; 6], more: &[(u32, f32)]| {
        let mut out = vec![
            (G::THRESHOLD, threshold),
            (G::HYSTERESIS, shuts),
            (G::RANGE, range),
            (G::ATTACK, attack),
            (G::HOLD, hold),
            (G::RELEASE, release),
        ];
        out.extend(more);
        out
    };
    vec![
        (
            "Tight Drums",
            set([-28.0, 6.0, -60.0, 0.2, 30.0, 60.0], &[]),
        ),
        (
            "Kick Only",
            set(
                [-24.0, 6.0, -70.0, 0.3, 40.0, 90.0],
                &[(G::KEY_HIGH, 200.0)],
            ),
        ),
        (
            "Snare Only",
            set(
                [-26.0, 6.0, -50.0, 0.2, 60.0, 120.0],
                &[(G::KEY_LOW, 250.0)],
            ),
        ),
        (
            "Quiet the Room",
            set(
                [-46.0, 8.0, -12.0, 4.0, 120.0, 350.0],
                &[(G::KEY_LOW, 80.0)],
            ),
        ),
        (
            "Guitar Hum",
            set([-52.0, 6.0, -40.0, 1.0, 80.0, 250.0], &[]),
        ),
        (
            "Chop to a Key",
            set([-30.0, 3.0, -80.0, 1.0, 10.0, 30.0], &[]),
        ),
    ]
}

fn delay() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::delay::DIVISIONS;
    use applause_session::effects::Delay as D;
    let long = |name: &str| {
        let at = DIVISIONS.iter().position(|(n, _)| *n == name);
        at.unwrap_or(0) as f32
    };
    let synced = |length: &str, more: &[(u32, f32)]| {
        let mut out = vec![(D::SYNC, 1.0), (D::DIVISION, long(length))];
        out.extend(more);
        out
    };
    vec![
        (
            "Ping-pong Eighths",
            synced(
                "1/8",
                &[
                    (D::PATTERN, 1.0),
                    (D::FEEDBACK, 0.5),
                    (D::MIX, 0.28),
                    (D::LOW_CUT, 180.0),
                    (D::HIGH_CUT, 7_000.0),
                ],
            ),
        ),
        (
            "Dotted Guitar",
            synced(
                "1/8.",
                &[(D::FEEDBACK, 0.4), (D::HIGH_CUT, 5_000.0), (D::DUCK, 6.0)],
            ),
        ),
        (
            "Slapback",
            vec![
                (D::TIME, 0.11),
                (D::FEEDBACK, 0.0),
                (D::MIX, 0.25),
                (D::HIGH_CUT, 6_000.0),
                (D::DRIVE, 0.25),
            ],
        ),
        (
            "Worn Tape",
            synced(
                "1/4",
                &[
                    (D::FEEDBACK, 0.6),
                    (D::LOW_CUT, 120.0),
                    (D::HIGH_CUT, 3_200.0),
                    (D::DRIVE, 0.5),
                    (D::SWAY, 0.35),
                    (D::SWAY_RATE, 0.7),
                ],
            ),
        ),
        (
            "Vocal Throw",
            synced(
                "1/4",
                &[
                    (D::FEEDBACK, 0.45),
                    (D::LOW_CUT, 300.0),
                    (D::HIGH_CUT, 4_500.0),
                    (D::DUCK, 14.0),
                    (D::WIDTH, 1.3),
                ],
            ),
        ),
        (
            "Uneven Sides",
            synced(
                "1/8.",
                &[
                    (D::APART, 1.0),
                    (D::DIVISION_R, long("1/4")),
                    (D::FEEDBACK, 0.45),
                    (D::PATTERN, 2.0),
                    (D::HIGH_CUT, 8_000.0),
                ],
            ),
        ),
        (
            "Wide Double",
            vec![
                (D::TIME, 0.017),
                (D::APART, 1.0),
                (D::TIME_R, 0.029),
                (D::FEEDBACK, 0.0),
                (D::SWAY, 0.15),
                (D::SWAY_RATE, 0.3),
                (D::MIX, 0.4),
            ],
        ),
        (
            "Dub",
            synced(
                "1/4.",
                &[
                    (D::FEEDBACK, 0.85),
                    (D::LOW_CUT, 250.0),
                    (D::HIGH_CUT, 2_200.0),
                    (D::DRIVE, 0.7),
                    (D::MIX, 0.35),
                ],
            ),
        ),
        // On the way to a reverb.
        (
            "Echoes in Fog",
            synced(
                "1/4",
                &[
                    (D::MORPH, 0.3),
                    (D::FEEDBACK, 0.55),
                    (D::LOW_CUT, 200.0),
                    (D::HIGH_CUT, 7_000.0),
                    (D::MIX, 0.3),
                ],
            ),
        ),
        (
            "Dissolving Ping-pong",
            synced(
                "1/8.",
                &[
                    (D::MORPH, 0.45),
                    (D::PATTERN, 1.0),
                    (D::FEEDBACK, 0.65),
                    (D::LOW_CUT, 150.0),
                    (D::HIGH_CUT, 8_000.0),
                    (D::MIX, 0.3),
                ],
            ),
        ),
        (
            "Hall in Time",
            synced(
                "1/4",
                &[
                    (D::MORPH, 1.0),
                    (D::FEEDBACK, 0.55),
                    (D::LOW_CUT, 120.0),
                    (D::HIGH_CUT, 9_000.0),
                    (D::MIX, 0.25),
                ],
            ),
        ),
    ]
}

fn reverb() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::reverb::Mode;
    use applause_session::effects::Reverb as R;
    // Size, decay, damping, pre-delay and how much of it.
    let set = |mode: Mode, [size, decay, damp, pre, mix]: [f32; 5], more: &[(u32, f32)]| {
        let mut out = vec![
            (R::MODE, mode as u8 as f32),
            (R::ROOM, size),
            (R::DECAY, decay),
            (R::DAMP, damp),
            (R::PRE_DELAY, pre),
            (R::MIX, mix),
        ];
        out.extend(more);
        out
    };
    let low = |hz: f32| (R::LOW_CUT, hz);
    vec![
        (
            "Small Room",
            set(Mode::Room, [0.25, 0.4, 0.5, 2.0, 0.2], &[(R::EARLY, 0.6)]),
        ),
        (
            "Drum Room",
            set(
                Mode::Room,
                [0.6, 0.8, 0.35, 6.0, 0.22],
                &[(R::BASS, 0.7), low(120.0)],
            ),
        ),
        (
            "Vocal Plate",
            set(
                Mode::Plate,
                [0.5, 1.8, 0.35, 35.0, 0.18],
                &[low(220.0), (R::EARLY, 0.3)],
            ),
        ),
        (
            "Bright Plate",
            set(Mode::Plate, [0.65, 2.6, 0.1, 15.0, 0.22], &[low(160.0)]),
        ),
        (
            "Concert Hall",
            set(Mode::Hall, [0.6, 2.8, 0.55, 28.0, 0.25], &[(R::BASS, 1.2)]),
        ),
        (
            "Cathedral",
            set(
                Mode::Hall,
                [1.0, 8.0, 0.6, 45.0, 0.35],
                &[(R::BASS, 1.35), (R::EARLY, 0.25)],
            ),
        ),
        (
            "Ambient Wash",
            set(
                Mode::Hall,
                [0.9, 14.0, 0.4, 0.0, 0.45],
                &[(R::EARLY, 0.0), (R::SWAY, 0.9), low(150.0)],
            ),
        ),
        (
            "Dark Chamber",
            set(
                Mode::Room,
                [0.8, 1.6, 0.85, 12.0, 0.25],
                &[(R::HIGH_CUT, 5_000.0)],
            ),
        ),
        (
            "Piano in Tune",
            set(
                Mode::Smooth,
                [0.55, 3.2, 0.45, 12.0, 0.25],
                &[(R::EARLY, 0.35), low(90.0)],
            ),
        ),
        (
            "Endless Strings",
            set(
                Mode::Smooth,
                [0.9, 12.0, 0.5, 0.0, 0.4],
                &[(R::EARLY, 0.0), (R::SWAY, 0.7), low(140.0)],
            ),
        ),
        (
            "Church Next Door",
            set(
                Mode::Rooms,
                [0.6, 0.7, 0.4, 8.0, 0.3],
                &[(R::DOOR, 0.45), (R::BEYOND, 7.0)],
            ),
        ),
        (
            "Snare Down the Hall",
            set(
                Mode::Rooms,
                [0.35, 0.35, 0.3, 0.0, 0.35],
                &[
                    (R::DOOR, 0.7),
                    (R::BEYOND, 2.4),
                    (R::EARLY, 0.6),
                    low(180.0),
                ],
            ),
        ),
        (
            "Live Room",
            set(
                Mode::Box,
                [0.4, 0.6, 0.45, 0.0, 0.25],
                &[(R::ROUGH, 0.7), (R::SHAPE, 0.15), (R::FAR, 0.3)],
            ),
        ),
        (
            "Bare Corridor",
            set(
                Mode::Box,
                [0.4, 1.6, 0.3, 0.0, 0.3],
                &[(R::ROUGH, 0.2), (R::SHAPE, 0.9), (R::FAR, 0.6)],
            ),
        ),
    ]
}

fn saturator() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::saturator::Curve;
    use applause_session::effects::Saturator as S;
    let set = |curve: Curve, drive: f32, mix: f32, more: &[(u32, f32)]| {
        let mut out = vec![
            (S::CURVE, curve as u8 as f32),
            (S::DRIVE, drive),
            (S::MIX, mix),
            (S::CLEAN, 1.0),
            (S::AUTO, 1.0),
        ];
        out.extend(more);
        out
    };
    let (tone, above) = (|v| (S::TONE, v), |hz| (S::ABOVE, hz));
    vec![
        ("Warm Tape", set(Curve::Tape, 2.2, 1.0, &[tone(-0.12)])),
        ("Tube Glow", set(Curve::Tube, 2.0, 0.6, &[])),
        (
            "Bass You Can Hear",
            set(Curve::Tube, 7.0, 0.45, &[above(110.0)]),
        ),
        ("Drum Smash", set(Curve::Clip, 6.0, 0.4, &[tone(0.1)])),
        (
            "Vocal Edge",
            set(Curve::Soft, 5.0, 0.25, &[above(300.0), tone(0.2)]),
        ),
        (
            "Loud and Square",
            set(Curve::Clip, 14.0, 1.0, &[tone(-0.3)]),
        ),
        ("Folded", set(Curve::Fold, 8.0, 0.7, &[tone(-0.35)])),
    ]
}

fn filter() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::lfo::{Shape, ROUNDS};
    use applause_session::effects::Filter as F;
    let set = |mode: f32, hz: f32, q: f32, more: &[(u32, f32)]| {
        let mut out = vec![(F::MODE, mode), (F::CUTOFF, hz), (F::Q, q)];
        out.extend(more);
        out
    };
    let round = |name: &str| {
        let at = ROUNDS.iter().position(|(n, _)| *n == name);
        (F::DIVISION, at.unwrap_or(0) as f32)
    };
    let shape = |s: Shape| (F::SHAPE, s as u8 as f32);
    let (steep, synced) = ((F::SLOPE, 1.0), (F::SYNC, 1.0));
    vec![
        ("Clean Low Cut", set(1.0, 90.0, 0.707, &[steep])),
        (
            "Telephone",
            set(2.0, 1_200.0, 0.9, &[steep, (F::DRIVE, 12.0)]),
        ),
        (
            "Auto Wah",
            set(
                2.0,
                350.0,
                3.5,
                &[(F::FOLLOW, 3.5), (F::ATTACK, 8.0), (F::RELEASE, 180.0)],
            ),
        ),
        (
            "Bass Pluck",
            set(
                0.0,
                160.0,
                2.0,
                &[
                    steep,
                    (F::FOLLOW, 4.0),
                    (F::ATTACK, 1.0),
                    (F::RELEASE, 120.0),
                    (F::DRIVE, 6.0),
                ],
            ),
        ),
        (
            "Slow Sweep",
            set(
                0.0,
                900.0,
                2.0,
                &[
                    steep,
                    (F::SWEEP, 2.0),
                    synced,
                    round("4 bars"),
                    (F::SPREAD, 30.0),
                ],
            ),
        ),
        (
            "Eighth Note Chop",
            set(
                0.0,
                900.0,
                0.9,
                &[
                    steep,
                    (F::SWEEP, 3.0),
                    synced,
                    round("1/8"),
                    shape(Shape::Square),
                ],
            ),
        ),
        (
            "Chance Steps",
            set(
                2.0,
                900.0,
                4.0,
                &[
                    (F::SWEEP, 1.8),
                    synced,
                    round("1/16"),
                    shape(Shape::Chance),
                    (F::MIX, 0.8),
                ],
            ),
        ),
    ]
}

fn chorus() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::Chorus as C;
    // Voices, how late and how much later, how fast, and how much of it.
    let set = |voices: f32, time: f32, depth: f32, rate: f32, mix: f32| {
        vec![
            (C::VOICES, voices),
            (C::TIME, time),
            (C::DEPTH, depth),
            (C::RATE, rate),
            (C::MIX, mix),
        ]
    };
    let and = |mut to: Sets, more: &[(u32, f32)]| {
        to.extend(more);
        to
    };
    vec![
        (
            "Gentle",
            and(set(2.0, 10.0, 2.5, 0.5, 0.35), &[(C::LOW_CUT, 120.0)]),
        ),
        ("Four Strings", set(4.0, 14.0, 4.5, 0.45, 0.5)),
        (
            "Wide and Slow",
            and(
                set(3.0, 16.0, 6.0, 0.18, 0.5),
                &[(C::APART, 180.0), (C::WIDTH, 1.5), (C::LOW_CUT, 180.0)],
            ),
        ),
        (
            "Bass Thickener",
            and(
                set(2.0, 8.0, 2.0, 0.35, 0.4),
                &[(C::LOW_CUT, 350.0), (C::HIGH_CUT, 6_000.0)],
            ),
        ),
        ("Leslie, Nearly", set(1.0, 3.0, 1.2, 5.0, 0.5)),
        (
            "Seasick",
            and(set(1.0, 6.0, 9.0, 0.9, 1.0), &[(C::APART, 0.0)]),
        ),
    ]
}

fn flanger() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::lfo::{Shape, ROUNDS};
    use applause_session::effects::Flanger as F;
    let set = |time: f32, depth: f32, rate: f32, feedback: f32, more: &[(u32, f32)]| {
        let mut out = vec![
            (F::TIME, time),
            (F::DEPTH, depth),
            (F::RATE, rate),
            (F::FEEDBACK, feedback),
        ];
        out.extend(more);
        out
    };
    let bars = ROUNDS.iter().position(|(n, _)| *n == "4 bars");
    vec![
        (
            "Jet",
            set(
                0.3,
                5.0,
                0.12,
                0.75,
                &[(F::SHAPE, Shape::Triangle as u8 as f32)],
            ),
        ),
        (
            "Four Bars Round",
            set(
                0.4,
                4.0,
                0.12,
                0.6,
                &[(F::SYNC, 1.0), (F::DIVISION, bars.unwrap_or(0) as f32)],
            ),
        ),
        ("Hollow", set(0.8, 2.0, 0.2, -0.7, &[])),
        (
            "Shimmer",
            set(0.2, 0.8, 0.6, 0.3, &[(F::LOW_CUT, 600.0), (F::WIDTH, 1.5)]),
        ),
        ("Robot", set(6.0, 0.0, 0.3, 0.85, &[(F::APART, 0.0)])),
    ]
}

fn stereo() -> Vec<(&'static str, Sets)> {
    use applause_session::effects::StereoUtil as S;
    vec![
        ("Mono Bass", vec![(S::BASS, 120.0)]),
        ("Wider", vec![(S::WIDTH, 1.4), (S::BASS, 150.0)]),
        ("Narrower", vec![(S::WIDTH, 0.6)]),
        ("Check in Mono", vec![(S::MONO, 1.0)]),
        ("Only the Sides", vec![(S::LISTEN, 2.0)]),
        (
            "Room for a Voice",
            vec![(S::MID, -2.5), (S::SIDE, 1.5), (S::BASS, 120.0)],
        ),
    ]
}

/// The preset a processor is set to exactly, if it is one that comes with it.
pub fn current(instance: &PluginInstance) -> Option<&'static str> {
    if instance.params.is_empty() {
        return None;
    }
    let same = |sets: &Sets| {
        sets.len() == instance.params.len()
            && sets.iter().all(|(id, v)| {
                let set = instance.params.iter().find(|(i, _)| i == id);
                set.is_some_and(|(_, w)| (*w as f32 - v).abs() < 1e-4)
            })
    };
    let mut all = factory(&instance.plugin).into_iter();
    all.find(|(_, sets)| same(sets)).map(|(name, _)| name)
}

/// Whether `instance` sounds as it did when `patch` was saved.
pub fn is(instance: &PluginInstance, patch: &Patch) -> bool {
    let set = |id: u32| patch.params.iter().find(|(i, _)| *i == id).map(|p| p.1);
    let near = |(id, v): &(u32, f64)| set(*id).is_some_and(|w| (v - w).abs() < 1e-4);
    instance.params.len() == patch.params.len()
        && instance.params.iter().all(near)
        && instance.state == patch.state
        && instance.sounds == patch.sounds
}

/// The saved preset a built-in is set to exactly, if it is one. Nobody knows
/// that of another plugin, which keeps its sound to itself.
pub fn saved(library: Option<&Library>, instance: &PluginInstance) -> Option<String> {
    super::builtin(&instance.plugin)?;
    let kept = library?.kept(&instance.plugin);
    let mut all = kept.iter().filter(|(_, patch)| is(instance, patch));
    all.next().map(|(name, _)| name.clone())
}

/// What a new `plugin` is told as it is put into a project.
fn fresh(plugin: &PluginRef) -> Vec<(u32, f64)> {
    let told = super::builtin(plugin).map(applause_session::fresh);
    let told = told.unwrap_or_default().into_iter();
    told.map(|(id, v)| (id, v.into())).collect()
}

/// Whether nothing has been set since it was put there.
pub fn untouched(instance: &PluginInstance) -> bool {
    instance.params.is_empty() || instance.params == fresh(&instance.plugin)
}

/// What is in the menu of presets: the ones that come with the plugin, the ones
/// saved on this machine, and saving another. The same wherever it is opened
/// from.
pub fn menu(
    ui: &mut Ui,
    instance: &PluginInstance,
    library: Option<&Library>,
    out: &mut Vec<Intent>,
) {
    let mut load = |ui: &mut Ui, name: &str| {
        if ui.button(name).clicked() {
            out.push(Intent::Preset(Preset::Load(instance.id, name.into())));
            ui.close();
        }
    };
    let own = factory(&instance.plugin);
    let families = families(&instance.plugin);
    for (family, names) in &families {
        ui.menu_button(*family, |ui| {
            for name in names {
                load(ui, name);
            }
        });
    }
    for (name, _) in own.iter().filter(|_| families.is_empty()) {
        load(ui, name);
    }
    let Some(library) = library else { return };
    if !own.is_empty() {
        ui.separator();
    }
    out.extend(library.menu(ui, instance));
}

/// The button in a window's top row that opens it, named for the preset that is
/// on; nothing, where there can be none.
pub(crate) fn button(
    ui: &mut Ui,
    library: Option<&Library>,
    track: TrackId,
    slot: PluginSlot,
    instance: &PluginInstance,
) -> Vec<Intent> {
    let mut out = Vec::new();
    if library.is_none() && factory(&instance.plugin).is_empty() {
        return out;
    }
    let name = saved(library, instance);
    let name = name.as_deref().or(current(instance)).unwrap_or("presets");
    ui.menu_button(name, |ui| {
        menu(ui, instance, library, &mut out);
        if super::builtin(&instance.plugin).is_some() && !untouched(instance) {
            ui.separator();
            if ui.button("Reset Everything").clicked() {
                let patch = PluginCommand::SetPatch {
                    track,
                    slot,
                    patch: Patch {
                        params: fresh(&instance.plugin),
                        ..Patch::default()
                    },
                };
                out.push(Intent::Command(vec![patch.into()]));
                ui.close();
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_names_parameters_there_are_within_their_ranges() {
        for id in BuiltinId::ALL {
            let infos = applause_dsp::make(id).params();
            let mut names = std::collections::BTreeSet::new();
            for (name, sets) in builtin(id) {
                assert!(names.insert(name), "{id:?} has two called {name}");
                let mut seen = std::collections::BTreeSet::new();
                for (param, v) in sets {
                    let info = infos.iter().find(|p| p.id == param);
                    let info = info.unwrap_or_else(|| panic!("{id:?}, {name}: {param}"));
                    assert!(seen.insert(param), "{id:?}, {name}: {} twice", info.name);
                    assert!(
                        (info.min..=info.max).contains(&v),
                        "{id:?}, {name}: {} at {v}",
                        info.name
                    );
                    assert!(!info.stepped || v == v.round(), "{name}: {}", info.name);
                }
            }
        }
    }
}
