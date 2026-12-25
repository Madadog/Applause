//! **What an electric instrument has instead of a body**: the coil its strings
//! are heard by.
//!
//! Where the pickup is along the string is the string's own business (see
//! [`Course`](super::course::Course)). Here is the rest: the coil rings with
//! its cable at two to six kilohertz and hears little above that, and the tone
//! knob lowers it (Jungmann 1994; Helmuth Lemme's measurements). What comes
//! after it, the pedals, the amplifier and its loudspeaker, is in
//! [`rig`](super::rig).

use crate::effects::common::{biquad_coeffs, Biquad, FilterMode};

/// **Permanent order.**
pub const COILS: &[(&str, f32, f32)] = &[
    // Name, resonance in hertz, its Q.
    ("None: its own bridge", 0.0, 0.0),
    ("Single coil", 4300.0, 2.4),
    ("Humbucker", 2700.0, 1.6),
    ("Wide single coil", 3400.0, 1.9),
    ("Bass", 2900.0, 1.1),
    ("Piezo", 14000.0, 0.7),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Coil {
    /// Which of [`COILS`].
    pub kind: usize,
    /// 0 to 1, open at the top.
    pub tone: f32,
}

pub struct Electric {
    rate: f32,
    coil: Option<Coil>,
    filters: [Biquad; 2],
    all: usize,
}

impl Electric {
    pub fn new(rate: f32) -> Self {
        Electric {
            rate,
            coil: None,
            filters: Default::default(),
            all: 0,
        }
    }

    pub fn set(&mut self, coil: Coil) {
        if self.coil == Some(coil) {
            return;
        }
        self.coil = Some(coil);
        let rate = self.rate;
        let mut n = 0;
        let mut add = |list: &mut [Biquad; 2], mode, f: f32, q, db| {
            if f < 0.45 * rate {
                list[n].set(biquad_coeffs(mode, rate, f, q, db));
                n += 1;
            }
            n
        };
        let f = &mut self.filters;
        let (_, hz, q) = COILS[coil.kind.min(COILS.len() - 1)];
        self.all = 0;
        if hz > 0.0 {
            // Turning the tone down flattens the resonance first, then moves it.
            let hz = hz * (0.16 + 0.84 * coil.tone);
            let q = 0.7 + (q - 0.7) * coil.tone;
            self.all = add(f, FilterMode::LowPass, hz, q, 0.0);
            self.all = add(f, FilterMode::HighPass, 35.0, 0.7, 0.0);
        }
    }

    pub fn clear(&mut self) {
        self.filters.iter_mut().for_each(Biquad::reset);
    }

    /// Whether it does anything.
    pub fn on(&self) -> bool {
        self.all > 0
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        for f in &mut self.filters[..self.all] {
            f.process(l, r);
        }
    }
}
