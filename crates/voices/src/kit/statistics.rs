//! Tiny voices of the statistical kind, whose every sound is one average.

use std::f64::consts::{PI, TAU};

use super::VOWELS;

pub(crate) const RATE: u32 = 16_000;
pub(crate) const ALPHA: f64 = 0.42;

/// What each of their sounds is like: the numbers of a spectrum and whether it
/// has a voice.
pub(crate) fn sounds(order: usize) -> Vec<(&'static str, Vec<f32>, bool)> {
    let vowel = |v: usize, loud: f64| {
        mel(order, |hz| {
            let peaks = VOWELS[v].iter().zip([80.0, 100.0, 140.0]);
            let (re, im) = peaks.fold((0.0, 0.0), |(re, im), (&f, b)| {
                let f = f64::from(f);
                let (x, y) = (f * f - hz * hz, b * hz);
                let all = x * x + y * y;
                (re + 4e5 * x / all, im - 4e5 * y / all)
            });
            loud * re.hypot(im)
        })
    };
    let hiss = |loud: f64| mel(order, |hz| loud * (0.1 + hz / 4000.0));
    vec![
        ("aa", vowel(0, 60.0), true),
        ("iy", vowel(1, 60.0), true),
        ("n", vowel(2, 20.0), true),
        ("s", hiss(400.0), false),
        ("t", hiss(200.0), false),
        ("pau", hiss(1.0), false),
    ]
}

/// The first few numbers of a spectrum on the bent scale.
fn mel(order: usize, loud: impl Fn(f64) -> f64) -> Vec<f32> {
    const MANY: usize = 512;
    let one = |m: usize| {
        let sum: f64 = (0..MANY)
            .map(|i| {
                let w = PI * (i as f64 + 0.5) / MANY as f64;
                let even = w - 2.0 * (ALPHA * w.sin() / (1.0 + ALPHA * w.cos())).atan();
                let hz = even * f64::from(RATE) / TAU;
                loud(hz).ln() * (m as f64 * w).cos()
            })
            .sum();
        (sum / MANY as f64 * if m == 0 { 1.0 } else { 2.0 }) as f32
    };
    (0..order).map(one).collect()
}

/// One of Flite's: 25 numbers to a spectrum, and bands for the buzz if `bands`.
pub(crate) fn flite(bands: bool) -> Vec<u8> {
    const ORDER: usize = 25;
    let taps = if bands { 5 } else { 0 };
    let wide = 2 * (2 + 2 * ORDER + taps);
    let sounds = sounds(ORDER);
    let mut b = b"CMU_FLITE_CG_VOXDATA-v2.0\0".to_vec();
    let number = |b: &mut Vec<u8>, n: usize| b.extend((n as u32).to_le_bytes());
    let decimal = |b: &mut Vec<u8>, v: f32| b.extend(v.to_le_bytes());
    let text = |b: &mut Vec<u8>, t: &str| {
        let long = (t.len() + 1).next_multiple_of(4);
        b.extend((long as u32).to_le_bytes());
        b.extend(t.bytes());
        b.resize(b.len() + long - t.len(), 0);
    };
    let leaf = |b: &mut Vec<u8>, v: f32| {
        b.extend([255, 255, 0, 0, 3, 0]);
        b.extend(v.to_le_bytes());
    };
    number(&mut b, 1);
    for (name, value) in [
        ("num_param_models", "1"),
        ("num_f0_models", "1"),
        ("num_dur_models", "1"),
        ("model_shape", "1"),
        ("end_of_features", "end_of_features"),
    ] {
        text(&mut b, name);
        text(&mut b, value);
    }
    text(&mut b, "stand-in");
    let third = |name: &str, k: usize| format!("{name}_{}", k + 1);
    let thirds = || (0..sounds.len()).flat_map(|s| (0..3).map(move |k| (s, k)));
    number(&mut b, sounds.len() * 3);
    thirds().for_each(|(s, k)| text(&mut b, &third(sounds[s].0, k)));
    number(&mut b, sounds.len() * 3);
    number(&mut b, RATE as usize);
    decimal(&mut b, 120.0);
    decimal(&mut b, 20.0);
    // Accented syllables are higher.
    number(&mut b, sounds.len() * 3);
    for _ in thirds() {
        number(&mut b, 3);
        b.extend([0, 0, 2, 0, 5, 0]);
        text(&mut b, "1");
        leaf(&mut b, 150.0);
        leaf(&mut b, 120.0);
        number(&mut b, 1);
        text(
            &mut b,
            "R:mcep_link.parent.R:segstate.parent.R:SylStructure.parent.accented",
        );
    }
    number(&mut b, sounds.len() * 3);
    for (s, _) in thirds() {
        number(&mut b, 1);
        leaf(&mut b, s as f32);
        number(&mut b, 0);
    }
    number(&mut b, 0);
    let rows: Vec<Vec<f32>> = sounds
        .iter()
        .map(|(_, mel, voice)| {
            let v = f32::from(*voice);
            let still = mel.iter().flat_map(|c| [*c, 0.3]);
            let moves = mel.iter().flat_map(|_| [0.0, 0.03]);
            let mut row: Vec<f32> = [120.0, 10.0]
                .into_iter()
                .chain(still)
                .chain(moves)
                .collect();
            row.extend([v, 0.1].repeat(taps));
            row.extend([v, 0.1]);
            row
        })
        .collect();
    number(&mut b, wide);
    number(&mut b, rows.len());
    number(&mut b, rows.len());
    for row in &rows {
        number(&mut b, wide * 2);
        for v in row {
            b.extend((((v + 20.0) / 200.0 * 65_535.0) as u16).to_le_bytes());
        }
    }
    for v in [-20.0f32, 200.0] {
        number(&mut b, wide * 4);
        (0..wide).for_each(|_| decimal(&mut b, v));
    }
    decimal(&mut b, 0.005);
    number(&mut b, sounds.len() * 3);
    for (s, k) in thirds() {
        decimal(&mut b, 0.04);
        decimal(&mut b, 0.01);
        text(&mut b, &third(sounds[s].0, k));
    }
    number(&mut b, 1);
    leaf(&mut b, 1.0);
    number(&mut b, 0);
    number(&mut b, sounds.len());
    for (name, ..) in &sounds {
        number(&mut b, 4);
        text(&mut b, name);
        (0..3).for_each(|k| text(&mut b, &third(name, k)));
    }
    number(&mut b, 1);
    number(&mut b, 12);
    for v in [-0.5, 0.0, 0.5] {
        decimal(&mut b, v);
    }
    number(&mut b, 3);
    decimal(&mut b, ALPHA as f32);
    decimal(&mut b, 0.4);
    number(&mut b, 0);
    number(&mut b, usize::from(bands));
    number(&mut b, taps);
    number(&mut b, 9);
    number(&mut b, taps);
    for k in 0..taps {
        // Five that make a click together.
        number(&mut b, 9 * 8);
        (0..9).for_each(|i| b.extend((if i == 4 && k < 5 { 0.2f64 } else { 0.0 }).to_le_bytes()));
    }
    number(&mut b, 0);
    decimal(&mut b, 1.5);
    b
}

/// One of the HTS kind, with three states to a sound and few questions.
pub(crate) fn hts(japanese: bool) -> Vec<u8> {
    const ORDER: usize = 30;
    const TAPS: usize = 5;
    let mut sounds = sounds(ORDER);
    let quiet = if japanese { "sil" } else { "pau" };
    for s in &mut sounds {
        s.0 = match s.0 {
            "pau" => quiet,
            "aa" if japanese => "a",
            "iy" if japanese => "i",
            name => name,
        };
    }
    // Which sound is it? One question after another.
    let questions: String = sounds
        .iter()
        .map(|(name, ..)| format!("QS C-{name} {{ \"*-{name}+*\" }}\n"))
        .collect();
    let many = sounds.len();
    let tree = |kind: &str, state: usize| {
        let mut text = format!("{{*}}[{state}]\n{{\n");
        for (i, (name, ..)) in sounds[..many - 1].iter().enumerate() {
            let no = match i + 2 == many {
                true => format!("\"{kind}_s{state}_{many}\""),
                false => format!("-{}", i + 1),
            };
            let yes = format!("\"{kind}_s{state}_{}\"", i + 1);
            text += &format!(" {:>3} C-{name}  {no}  {yes}\n", -(i as i32));
        }
        text + "}\n\n"
    };
    let trees = |kind: &str| {
        let each: String = (2..5).map(|s| tree(kind, s)).collect();
        (questions.clone() + &each).into_bytes()
    };
    let numbers = |trees: usize, rows: Vec<Vec<f32>>| {
        let mut b: Vec<u8> = Vec::new();
        (0..trees).for_each(|_| b.extend((rows.len() as u32).to_le_bytes()));
        for v in (0..trees).flat_map(|_| rows.iter().flatten()) {
            b.extend(v.to_le_bytes());
        }
        b
    };
    let each = |row: &dyn Fn(&[f32], bool) -> Vec<f32>| {
        sounds
            .iter()
            .map(|(_, mel, voice)| row(mel, *voice))
            .collect::<Vec<_>>()
    };
    let spectrum = |mel: &[f32], _| {
        let mut row = mel.to_vec();
        row.resize(2 * ORDER, 0.0);
        row.extend([0.05; ORDER]);
        row.extend([0.002; ORDER]);
        row
    };
    let low = [0.05f32, 0.2, 0.5, 0.2, 0.05];
    let parts: Vec<(&str, Vec<u8>)> = vec![
        (
            "DURATION_PDF",
            numbers(1, vec![vec![10.0, 12.0, 10.0, 4.0, 40.0, 4.0]]),
        ),
        ("DURATION_TREE", b"{*}[2]\n   \"dur_s2_1\"\n".to_vec()),
        ("STREAM_WIN[MCP]", b"1 1.0\n".to_vec()),
        ("", b"3 -0.5 0.0 0.5\n".to_vec()),
        ("STREAM_WIN[LF0]", b"1 1.0\n".to_vec()),
        ("STREAM_WIN[LPF]", b"1 1.0\n".to_vec()),
        ("STREAM_PDF[MCP]", numbers(3, each(&spectrum))),
        (
            "STREAM_PDF[LF0]",
            numbers(3, each(&|_, v| vec![130f32.ln(), 0.01, f32::from(v)])),
        ),
        (
            "STREAM_PDF[LPF]",
            numbers(3, each(&|_, _| [low, [0.01; TAPS]].concat())),
        ),
        ("STREAM_TREE[MCP]", trees("mgc")),
        ("STREAM_TREE[LF0]", trees("lf0")),
        ("STREAM_TREE[LPF]", trees("lpf")),
        ("GV_PDF[MCP]", numbers(1, vec![[0.5; 2 * ORDER].to_vec()])),
        ("GV_TREE[MCP]", b"{*}[2]\n   \"gv_mgc_1\"\n".to_vec()),
    ];
    let mut data = Vec::new();
    let mut places = String::new();
    for (name, bytes) in parts {
        let place = format!("{}-{}", data.len(), data.len() + bytes.len() - 1);
        match name {
            "" => places = format!("{},{place}\n", places.trim_end()),
            name => places += &format!("{name}:{place}\n"),
        }
        data.extend(bytes);
    }
    let language = if japanese { "JPN" } else { "ENG" };
    let mut out = format!(
        "[GLOBAL]\nHTS_VOICE_VERSION:1.0\nSAMPLING_FREQUENCY:{RATE}\nFRAME_PERIOD:80\n\
         NUM_STATES:3\nNUM_STREAMS:3\nSTREAM_TYPE:MCP,LF0,LPF\n\
         FULLCONTEXT_FORMAT:HTS_TTS_{language}\nFULLCONTEXT_VERSION:1.0\n\
         GV_OFF_CONTEXT:\"*-{quiet}+*\"\nCOMMENT:\n[STREAM]\n\
         VECTOR_LENGTH[MCP]:{ORDER}\nVECTOR_LENGTH[LF0]:1\nVECTOR_LENGTH[LPF]:{TAPS}\n\
         IS_MSD[MCP]:0\nIS_MSD[LF0]:1\nIS_MSD[LPF]:0\n\
         NUM_WINDOWS[MCP]:2\nNUM_WINDOWS[LF0]:1\nNUM_WINDOWS[LPF]:1\n\
         USE_GV[MCP]:1\nUSE_GV[LF0]:0\nUSE_GV[LPF]:0\n\
         OPTION[MCP]:ALPHA={ALPHA}\nOPTION[LF0]:\nOPTION[LPF]:\n\
         [POSITION]\n{places}[DATA]\n"
    )
    .into_bytes();
    out.extend(data);
    out
}
