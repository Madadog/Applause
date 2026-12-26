//! **What a pickup makes of what swings in front of it**, which is where most
//! of the sound of an electric piano is.
//!
//! A tine swings across the end of a magnet with a coil round it. What goes
//! through the coil is greatest with the tine in front of the magnet and falls
//! away to both sides, a bell as wide as the tine is far; and what comes out of
//! the coil is how fast that changes. So it is not the tine that is heard but
//! the tine read off a curve:
//!
//! * straight in front, every swing passes the top twice, and what is heard is
//!   the octave;
//! * to one side it is on the slope, and what is heard is the note, until it
//!   swings far enough to go over the top or run out on the flat, when it barks;
//! * and the nearer the magnet, the narrower the bell, and the sooner it does.
//!
//! A reed is one plate of a capacitor and swings in a slot in the other. The
//! closer it comes to either edge the more there is between them, and by more
//! than it came closer: `1 / gap`, until it is past the edge and out at the other
//! side. In the middle of the slot both edges do the same, and that is the
//! octave again. (Münster and Pfeifle 2014 for both;
//! Gabrielli et al. 2020 for the tine.)
//!
//! Both curves are smooth all the way out, so the harmonics they make die away
//! geometrically and can be worked out at a few times the rate ([`half`]
//! (crate::keys::half)) with nothing folded back that is heard.

/// What it is that swings.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Tine,
    Reed,
    String,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Tine, Kind::Reed, Kind::String];

    pub fn at(v: f32) -> Kind {
        Self::ALL[(v.max(0.0) as usize).min(2)]
    }
}

/// How a pickup stands, in mm at the middle of the keyboard. Lower down there is
/// more room, because the tine needs it, and higher up less.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Field {
    /// How far to the side of the middle what swings rests.
    pub aside: f32,
    /// How wide the bell is, or half the gap.
    pub wide: f32,
    /// What makes it as loud as any other.
    pub gain: f32,
}

/// How far a tine swings that is struck about as hard as people do, in mm at
/// the middle of the keyboard: what a [`Field`] is made as loud for.
const USUAL: f32 = 0.4;

/// How far a reed goes by an edge as it passes it, in gaps: it never touches.
const BY: f32 = 0.2;

impl Field {
    /// `position` is from 0, in the middle, to 1; `distance` in mm.
    pub fn new(kind: Kind, position: f32, distance: f32) -> Field {
        let position = position.clamp(0.0, 1.0);
        let distance = distance.clamp(0.2, 8.0);
        let mut field = match kind {
            // As wide as the magnet's tip is, however near.
            Kind::Tine => Field {
                aside: 1.6 * position,
                wide: (0.35 * 0.35 + distance * distance * 0.7).sqrt(),
                gain: 1.0,
            },
            Kind::Reed => Field {
                aside: 0.8 * position * (0.35 + 0.65 * distance),
                wide: 0.35 + 0.65 * distance,
                gain: 1.0,
            },
            // A string is on the slope, where it was put.
            Kind::String => {
                let wide = 0.5 + 1.4 * distance;
                Field {
                    aside: 0.6 * wide,
                    wide,
                    gain: 1.0,
                }
            }
        };
        field.gain = 1.0 / field.loud(kind, USUAL).max(1e-3).powf(0.9);
        field
    }

    /// How loud a swing of `far` comes out: the root of the mean square of what
    /// changes in a turn.
    pub fn loud(&self, kind: Kind, far: f32) -> f32 {
        const AT: usize = 48;
        let mut sum = 0.0;
        let mut was = flux(kind, far, self);
        for k in 1..=AT {
            let turn = k as f32 / AT as f32 * std::f32::consts::TAU;
            let is = flux(kind, far * turn.cos(), self);
            sum += (is - was).powi(2);
            was = is;
        }
        (sum * AT as f32).sqrt() / std::f32::consts::TAU
    }
}

/// `1 / gap` for a reed `x` gaps from an edge, passing by it.
#[inline(always)]
fn near(x: f32) -> f32 {
    1.0 / (x * x + BY * BY).sqrt()
}

/// What goes through the coil, or is held on the plates, with what swings `far`
/// mm from where it rests.
#[inline(always)]
pub fn flux(kind: Kind, far: f32, f: &Field) -> f32 {
    let u = (far + f.aside) / f.wide;
    match kind {
        Kind::Reed => near(1.0 - u) + near(1.0 + u),
        _ => 1.0 / (1.0 + u * u),
    }
}

/// `y`, in mm, to what the pickup makes of it, with everything in `scale` times
/// the room there is at the middle of the keyboard; nothing for a tine at rest.
#[inline(always)]
fn through(y: &mut [f32], kind: Kind, f: Field, scale: f32, loud: f32) {
    let loud = loud * f.gain;
    let rest = flux(kind, 0.0, &f);
    let by = 1.0 / (f.wide * scale);
    let at = f.aside / f.wide;
    match kind {
        Kind::Reed => {
            for y in y {
                let u = *y * by + at;
                *y = loud * (near(1.0 - u) + near(1.0 + u) - rest);
            }
        }
        _ => {
            for y in y {
                let u = *y * by + at;
                *y = loud * (1.0 / (1.0 + u * u) - rest);
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn through_by_eight(y: &mut [f32], kind: Kind, f: Field, scale: f32, loud: f32) {
    through(y, kind, f, scale, loud);
}

/// See [`through`]; `wide` is what [`bank::wide`](super::bank::wide) said.
pub fn hear(y: &mut [f32], kind: Kind, f: Field, scale: f32, loud: f32, wide: bool) {
    #[cfg(target_arch = "x86_64")]
    if wide {
        // SAFETY: only where the processor said it has them.
        return unsafe { through_by_eight(y, kind, f, scale, loud) };
    }
    let _ = wide;
    through(y, kind, f, scale, loud);
}

/// The same while the pickup is being moved: from `f` at the first of them, by
/// so much a sample.
pub fn hear_moving(y: &mut [f32], kind: Kind, f: Field, by: Field, scale: f32, loud: f32) {
    let mut f = f;
    for y in y {
        let far = *y / scale;
        *y = loud * f.gain * (flux(kind, far, &f) - flux(kind, 0.0, &f));
        f.aside += by.aside;
        f.wide += by.wide;
        f.gain += by.gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_the_middle_it_is_the_octave_and_to_the_side_it_is_the_note() {
        for kind in [Kind::Tine, Kind::Reed] {
            for (position, octave) in [(0.0, true), (0.5, false)] {
                let f = Field::new(kind, position, 1.3);
                let part = |n: f32| {
                    let (mut re, mut im) = (0.0f32, 0.0f32);
                    for k in 0..64 {
                        let t = k as f32 / 64.0 * std::f32::consts::TAU;
                        let y = flux(kind, 0.3 * t.cos(), &f);
                        re += y * (n * t).cos();
                        im += y * (n * t).sin();
                    }
                    n * re.hypot(im)
                };
                assert_eq!(part(2.0) > part(1.0), octave, "{kind:?} at {position}");
            }
        }
    }

    #[test]
    fn moving_it_changes_what_it_sounds_like_and_not_how_loud() {
        for kind in Kind::ALL {
            for position in [0.0, 0.3, 1.0] {
                for distance in [0.4, 1.3, 4.0] {
                    let f = Field::new(kind, position, distance);
                    let db = 20.0 * (f.gain * f.loud(kind, USUAL)).log10();
                    assert!(db.abs() < 6.0, "{kind:?} {position} {distance}: {db:.1}");
                }
            }
        }
    }

    #[test]
    fn standing_still_and_moving_by_nothing_are_the_same_and_eight_as_four() {
        for kind in Kind::ALL {
            let f = Field::new(kind, 0.4, 0.9);
            let y: Vec<f32> = (0..64).map(|k| (k as f32 * 0.2).sin()).collect();
            let (mut a, mut b, mut c) = (y.clone(), y.clone(), y);
            hear(&mut a, kind, f, 1.2, 0.7, false);
            hear(&mut b, kind, f, 1.2, 0.7, super::super::bank::wide());
            let none = Field {
                aside: 0.0,
                wide: 0.0,
                gain: 0.0,
            };
            hear_moving(&mut c, kind, f, none, 1.2, 0.7);
            assert_eq!(a, b);
            for (a, c) in a.iter().zip(&c) {
                assert!((a - c).abs() < 1e-4 * (1.0 + a.abs()), "{a} {c}");
            }
        }
    }
}
