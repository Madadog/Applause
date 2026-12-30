//! **The drums a saved project already has sound as they did.** A kit or a
//! model that a project may have chosen is measured here against what it
//! measured when the struck drums came in, to a fiftieth of a decibel. The
//! numbers were taken from the machine as it was before that, and it was also
//! compared with itself sample for sample then; this is the part of it that
//! keeps on every computer.
//!
//! A change that fails this changes songs. Add a model or a kit instead.

use applause_dsp_shared as _;

use applause_dsp::drums::{param, DrumMachine, INFO};
use applause_music::Piece;
use applause_plugin::{NoteEvent, Plugin};

const SR: f32 = 48_000.0;

/// How loud, and how loud its slope is, which is the same for the top end. In
/// hundredths of a decibel.
fn measure(d: &mut DrumMachine, hits: &[(usize, u8, f32)], len: usize) -> [i32; 2] {
    let (mut sum, mut slope, mut last) = (0.0f64, 0.0f64, 0.0f64);
    for block in 0..len.div_ceil(480) {
        let (mut l, mut r) = ([0.0f32; 480], [0.0f32; 480]);
        let events: Vec<_> = hits
            .iter()
            .filter(|h| h.0 / 480 == block)
            .map(|&(at, pitch, velocity)| NoteEvent::On {
                frame: (at % 480) as u32,
                pitch,
                velocity,
                channel: 0,
            })
            .collect();
        d.process(&mut l, &mut r, &events);
        for (l, r) in l.iter().zip(&r) {
            let x = *l as f64 + 0.7 * *r as f64;
            sum += x * x;
            slope += (x - last) * (x - last);
            last = x;
        }
    }
    [sum, slope].map(|s| (1_000.0 * (s / len as f64).max(1e-12).log10()).round() as i32)
}

fn machine() -> DrumMachine {
    let mut d = DrumMachine::new();
    d.prepare(SR, 480);
    d
}

/// Every note there is, one every twenty milliseconds, loud and soft.
fn kit(id: u32) -> [i32; 2] {
    let mut d = machine();
    d.set_param(param::KIT, id as f32);
    let hits: Vec<_> = (0..48usize)
        .map(|i| (i * 960, 35 + (i * 7 % 48) as u8, [1.0, 0.45, 0.8][i % 3]))
        .collect();
    measure(&mut d, &hits, 72_000)
}

/// The notes of a slot, one after the other, through one of its models.
fn model(slot: usize, model: usize) -> [i32; 2] {
    let info = &INFO[slot];
    let mut d = machine();
    d.set_param(param::of(info.slot, param::MODEL), model as f32);
    let notes = Piece::ALL
        .iter()
        .filter(|p| applause_dsp::drums::Slot::of(**p) == info.slot);
    let hits: Vec<_> = notes
        .enumerate()
        .map(|(i, p)| (i * 7_200, p.gm(), 0.9))
        .collect();
    measure(&mut d, &hits, hits.len() * 7_200 + 4_800)
}

/// By the number a project stores.
const KITS: &[(u32, [i32; 2])] = &[
    (0, [-1481, -2818]),
    (1, [-1498, -2842]),
    (2, [-1672, -2821]),
    (3, [-1739, -2836]),
    (16, [-1437, -2611]),
    (17, [-1275, -2617]),
    (18, [-1663, -2516]),
    (19, [-1489, -2632]),
    (32, [-1324, -2629]),
    (33, [-1402, -2675]),
    (34, [-989, -2784]),
    (35, [-1143, -2590]),
    (36, [-1343, -2731]),
    (37, [-1303, -2758]),
    (38, [-1061, -2314]),
    (39, [-1064, -2380]),
    (48, [-1357, -2676]),
    (49, [-1618, -2439]),
    (50, [-1552, -2627]),
    (51, [-1574, -2693]),
];

/// By slot, then by the number a project stores, from 1.
const MODELS: &[&[[i32; 2]]] = &[
    &[
        [-1069, -5237],
        [-1336, -4935],
        [-1445, -4624],
        [-915, -5315],
        [-871, -3753],
        [-1482, -4593],
        [-1547, -4584],
        [-1318, -4416],
        [-1833, -5192],
        [-1722, -3962],
    ],
    &[
        [-1135, -5292],
        [-1402, -4980],
        [-1511, -4698],
        [-979, -5374],
        [-933, -3818],
        [-1557, -4689],
        [-1660, -4739],
        [-1371, -4423],
        [-1910, -5231],
        [-1785, -4014],
    ],
    &[
        [-2410, -3381],
        [-2334, -2955],
        [-2330, -3010],
        [-2356, -3199],
        [-2639, -3162],
        [-2398, -2798],
        [-1828, -2336],
        [-2580, -2548],
        [-2098, -3109],
        [-2471, -2932],
    ],
    &[
        [-2379, -3387],
        [-2326, -2965],
        [-2307, -3012],
        [-2301, -3151],
        [-2532, -3130],
        [-2372, -2808],
        [-1812, -2319],
        [-2444, -2409],
        [-2085, -3067],
        [-2455, -2873],
    ],
    &[
        [-3140, -4565],
        [-3130, -4866],
        [-3305, -4983],
        [-3255, -4490],
        [-3253, -4204],
    ],
    &[
        [-2891, -3906],
        [-2891, -3327],
        [-3013, -3677],
        [-3220, -3779],
        [-2111, -2653],
        [-2562, -3015],
    ],
    &[
        [-3935, -3934],
        [-4016, -3791],
        [-3765, -3664],
        [-3752, -3857],
        [-3823, -3558],
        [-3793, -3921],
        [-3808, -3715],
        [-3750, -3452],
    ],
    &[
        [-3309, -3281],
        [-3346, -3116],
        [-3092, -2969],
        [-3288, -3322],
        [-3277, -2997],
        [-3117, -3197],
        [-2997, -2804],
        [-3165, -2851],
    ],
    &[
        [-1574, -5287],
        [-1665, -4914],
        [-1579, -4958],
        [-1645, -4729],
        [-1526, -4371],
        [-1734, -4240],
    ],
    &[
        [-1774, -5190],
        [-1867, -4865],
        [-1822, -4940],
        [-1851, -4621],
        [-1740, -4401],
        [-1906, -4316],
    ],
    &[
        [-1879, -4964],
        [-1965, -4675],
        [-1927, -4778],
        [-1977, -4414],
        [-1814, -4267],
        [-1980, -4240],
    ],
    &[
        [-2392, -2722],
        [-2537, -2555],
        [-2268, -2211],
        [-2334, -2329],
        [-2438, -2282],
        [-2299, -2315],
    ],
    &[
        [-2897, -3430],
        [-2813, -3431],
        [-2694, -3242],
        [-2596, -2846],
        [-2920, -3267],
    ],
    &[
        [-2630, -3060],
        [-2757, -2814],
        [-2387, -2494],
        [-2549, -2652],
        [-2632, -2532],
        [-2608, -2662],
    ],
    &[
        [-2926, -3198],
        [-2693, -3274],
        [-2537, -2952],
        [-2547, -3397],
    ],
    &[
        [-3383, -3200],
        [-3483, -3464],
        [-3433, -3575],
        [-3352, -3235],
    ],
    &[
        [-2132, -4895],
        [-2290, -4571],
        [-2186, -4272],
        [-2322, -4305],
    ],
    &[
        [-2173, -3257],
        [-2221, -3308],
        [-2233, -3256],
        [-2129, -2727],
    ],
];

fn near(now: [i32; 2], was: [i32; 2]) -> bool {
    now.iter().zip(was).all(|(a, b)| (a - b).abs() <= 2)
}

#[test]
fn every_kit_sounds_as_it_did() {
    let off: Vec<_> = KITS
        .iter()
        .map(|&(id, was)| (id, was, kit(id)))
        .filter(|(_, was, now)| !near(*now, *was))
        .collect();
    assert!(off.is_empty(), "(kit, was, is): {off:?}");
}

#[test]
fn every_model_sounds_as_it_did() {
    let mut off = Vec::new();
    for (slot, models) in MODELS.iter().enumerate() {
        for (i, was) in models.iter().enumerate() {
            let now = model(slot, i + 1);
            if !near(now, *was) {
                off.push((INFO[slot].name, INFO[slot].models[i + 1], *was, now));
            }
        }
    }
    assert!(off.is_empty(), "(slot, model, was, is): {off:?}");
}

#[test]
#[ignore = "prints the tables above, for a machine that is known to be right"]
fn print_the_tables() {
    for id in (0..4).chain(16..20).chain(32..40).chain(48..52) {
        println!("K    ({id}, {:?}),", kit(id));
    }
    // As many as there were.
    let counts = [10, 10, 10, 10, 5, 6, 8, 8, 6, 6, 6, 6, 5, 6, 4, 4, 4, 4];
    for (slot, n) in counts.into_iter().enumerate() {
        let row: Vec<_> = (1..=n).map(|m| format!("{:?}", model(slot, m))).collect();
        println!("M    &[{}],", row.join(", "));
    }
}
