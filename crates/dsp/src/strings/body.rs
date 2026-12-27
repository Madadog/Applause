//! **What the strings shake**: the box, or the skin, or the board.
//!
//! A string by itself is nearly silent. What is heard is what it makes a body
//! do, and that body has its own few notes low down, where they are far enough
//! apart to tell which is which, and above those so many that they run
//! together. So it is made of two parts:
//!
//! * the low ones one at a time, as [`Wood::modes`]: where they are, how sharp
//!   (`Q`) and how loud, from measurements where there are any, and after them
//!   some more as close together as they should be ([`Wood::more`]);
//! * the rest as what is left of the sound itself, sent past a handful of
//!   echoes closer together than two milliseconds, whose comb is as uneven as a
//!   real one, with a hill where the bridge has one and a slope above.
//!
//! The two sides hear the same notes with different strengths, as two
//! microphones would.
//!
//! # Where the numbers come from
//!
//! * Violin: A0, CBR, B1-, A1 and B1+ within the ranges of strad3d.org (Zygmuntowicz
//!   and Bissinger); the hill about 2.4 kHz (Bissinger 2008).
//! * Cello: air at 104 Hz (Bynum and Rossing), body at 176 and 196 Hz (Firth,
//!   *The wolf in the cello*, has it at 196). Viola and double bass: the same modes moved
//!   down by as much as makers say their boxes are larger, which is less than
//!   their strings are lower (Hutchins).
//! * Classical and steel guitar: air about 100 Hz, top about 190, then 230,
//!   270, 370 (Fletcher and Rossing, *The Physics of Musical Instruments*,
//!   chapter 9; Woodhouse 2004).
//! * Banjo: the nine modes of its head in Stephey and Moore, JASA 124 (2008),
//!   table II, the lowest broad and the others less than 10 Hz wide.
//! * Piano: the soundboard from 49 Hz, some 25 Hz apart (Suzuki 1986; Conklin
//!   1996).
//! * The others have no table that could be found and are scaled from the
//!   nearest that does. They are marked so, and no test claims them.

use crate::effects::common::{biquad_coeffs, db2lin, Biquad, FilterMode};
use crate::parts::wide::{self, on_path, Path};

use super::course::TICK;
use super::pointers::{self, Eight};
use super::touch::Hiss;

/// The most modes a body has, in eights.
const EIGHTS: usize = 7;
const ECHOES: usize = 7;
/// Room for the echoes: 8 ms at 192 kHz.
const PAST: usize = 2048;

/// Some more modes than were measured one by one.
#[derive(Clone, Copy)]
pub struct More {
    pub from: f32,
    pub to: f32,
    /// Hertz from one to the next, about.
    pub apart: f32,
    pub q: f32,
    pub db: f32,
}

pub struct Wood {
    pub name: &'static str,
    /// Whether [`modes`](Self::modes) were measured on one.
    pub measured: bool,
    /// Hertz, `Q`, and dB over what runs together.
    pub modes: &'static [(f32, f32, f32)],
    pub more: More,
    /// Nothing below this comes out but by the modes.
    pub low: f32,
    /// A hill, and the slope after it: hertz, `Q`, dB; hertz, dB.
    pub hill: (f32, f32, f32),
    pub slope: (f32, f32),
    /// How strong the echoes are, and over how many milliseconds.
    pub echo: (f32, f32),
    /// All of it up or down, so that another body is not another loudness.
    pub trim: f32,
    /// How long a top that rings holds a wave back, beside a classical
    /// guitar's: see [`Smear`].
    pub held: f32,
    /// Nothing under this comes out at all, in hertz: the board is too small
    /// to move that much air. 0 for a body that has no such limit.
    pub cut: f32,
    /// What a board the size of a piano's does above its lowest notes.
    pub board: Option<Board>,
}

/// A board so large that above its lowest notes what it does is not a few
/// echoes but a ringing: a wave sent into it comes back from every edge and
/// every rib, soon so many of them that none is heard by itself. That is what
/// makes a blow on it a knock, and it is why the wave of a bass string, which
/// passes the bridge as one sharp bend eighty times a second, is not heard as
/// a buzz.
///
/// A handful of delays that feed each other (Jot and Chaigne 1991), each as
/// long as a wave takes across some of the board, losing the highs sooner: the
/// wood of a soundboard loses about two parts in a hundred a turn, so it rings
/// a third of a second at 300 Hz and a thirtieth at 4 kHz (Suzuki 1986; Ege,
/// Boutillon and Rébillat 2013).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Board {
    /// Milliseconds a wave takes across it and back, about.
    pub across: f32,
    /// Seconds it rings, low down and at 4 kHz.
    pub ring: (f32, f32),
    /// Only what is above this is its business, in hertz.
    pub from: f32,
    /// dB beside what comes straight from the bridge, and how much of that
    /// is left: a board has no way out for a wave but through itself.
    pub db: f32,
    pub direct: f32,
    /// A hollow in all of it: hertz, `Q`, dB.
    pub hollow: (f32, f32, f32),
}

const NO_MORE: More = More {
    from: 0.0,
    to: 0.0,
    apart: 1.0,
    q: 1.0,
    db: 0.0,
};

/// **Permanent order**: a project keeps the number. Add at the end.
pub static WOODS: &[Wood] = &[
    Wood {
        name: "None",
        measured: false,
        modes: &[],
        more: NO_MORE,
        low: 20.0,
        hill: (1000.0, 1.0, 0.0),
        slope: (8000.0, 0.0),
        echo: (0.0, 1.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Classical guitar",
        measured: true,
        modes: &[
            (101.0, 18.0, 5.0),
            (193.0, 22.0, 9.0),
            (228.0, 28.0, 3.0),
            (272.0, 30.0, 2.0),
            (371.0, 32.0, 4.0),
            (415.0, 34.0, 2.0),
            (460.0, 34.0, 0.0),
        ],
        more: More {
            from: 510.0,
            to: 1900.0,
            apart: 58.0,
            q: 38.0,
            db: -1.0,
        },
        low: 150.0,
        hill: (2600.0, 0.8, 1.5),
        slope: (4200.0, -7.0),
        echo: (0.32, 1.6),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Steel guitar",
        measured: true,
        modes: &[
            (103.0, 20.0, 5.0),
            (186.0, 24.0, 8.0),
            (221.0, 28.0, 3.0),
            (263.0, 30.0, 2.0),
            (349.0, 32.0, 3.0),
            (393.0, 34.0, 1.0),
            (446.0, 34.0, 1.0),
        ],
        more: More {
            from: 500.0,
            to: 2100.0,
            apart: 62.0,
            q: 42.0,
            db: -1.0,
        },
        low: 130.0,
        hill: (3400.0, 0.7, 2.0),
        slope: (6000.0, -5.0),
        echo: (0.3, 1.7),
        trim: 0.0,
        held: 0.5,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Small guitar (ukulele)",
        measured: false,
        modes: &[
            (192.0, 14.0, 6.0),
            (385.0, 18.0, 8.0),
            (505.0, 22.0, 3.0),
            (640.0, 24.0, 3.0),
        ],
        more: More {
            from: 760.0,
            to: 3000.0,
            apart: 110.0,
            q: 28.0,
            db: -1.0,
        },
        low: 260.0,
        hill: (2900.0, 0.9, 2.0),
        slope: (5200.0, -7.0),
        echo: (0.3, 0.9),
        trim: 0.0,
        held: 0.45,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Lute",
        measured: false,
        modes: &[
            (132.0, 16.0, 6.0),
            (245.0, 20.0, 7.0),
            (318.0, 24.0, 4.0),
            (442.0, 26.0, 4.0),
            (560.0, 28.0, 2.0),
        ],
        more: More {
            from: 640.0,
            to: 2600.0,
            apart: 85.0,
            q: 32.0,
            db: -1.0,
        },
        low: 190.0,
        hill: (2500.0, 0.9, 3.0),
        slope: (5200.0, -6.0),
        echo: (0.32, 1.2),
        trim: 0.0,
        held: 0.8,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Mandolin",
        measured: false,
        modes: &[
            (197.0, 18.0, 5.0),
            (332.0, 22.0, 7.0),
            (427.0, 26.0, 4.0),
            (573.0, 30.0, 4.0),
            (700.0, 30.0, 2.0),
        ],
        more: More {
            from: 800.0,
            to: 3400.0,
            apart: 105.0,
            q: 36.0,
            db: -1.0,
        },
        low: 250.0,
        hill: (3600.0, 0.8, 3.0),
        slope: (7000.0, -5.0),
        echo: (0.3, 0.9),
        trim: 0.0,
        held: 0.45,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Banjo",
        measured: true,
        modes: &[
            (277.0, 3.0, 5.0),
            (550.0, 40.0, 5.0),
            (580.0, 42.0, 4.0),
            (831.0, 55.0, 4.0),
            (842.0, 55.0, 3.0),
            (978.0, 60.0, 5.0),
            (1084.0, 65.0, 3.0),
            (1320.0, 70.0, 3.0),
            (1549.0, 75.0, 3.0),
            (1771.0, 80.0, 2.0),
            (1991.0, 85.0, 2.0),
        ],
        more: More {
            from: 2200.0,
            to: 4600.0,
            apart: 170.0,
            q: 80.0,
            db: 1.0,
        },
        low: 280.0,
        hill: (3000.0, 0.7, 4.0),
        slope: (7000.0, -4.0),
        echo: (0.4, 1.3),
        trim: 0.0,
        held: 0.4,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Skin box (shamisen)",
        measured: false,
        modes: &[
            (310.0, 5.0, 5.0),
            (505.0, 14.0, 6.0),
            (690.0, 18.0, 5.0),
            (905.0, 22.0, 4.0),
            (1180.0, 25.0, 4.0),
        ],
        more: More {
            from: 1380.0,
            to: 4200.0,
            apart: 190.0,
            q: 30.0,
            db: 1.0,
        },
        low: 260.0,
        hill: (2700.0, 0.8, 5.0),
        slope: (6000.0, -5.0),
        echo: (0.42, 1.0),
        trim: 0.0,
        held: 0.4,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Violin",
        measured: true,
        modes: &[
            (280.0, 20.0, 6.5),
            (403.0, 30.0, 0.0),
            (460.0, 32.0, 3.5),
            (474.0, 32.0, 2.0),
            (541.0, 36.0, 7.5),
            (700.0, 32.0, 0.0),
            (865.0, 32.0, 2.0),
        ],
        more: More {
            from: 960.0,
            to: 2900.0,
            apart: 92.0,
            q: 34.0,
            db: 0.0,
        },
        low: 330.0,
        hill: (2400.0, 1.0, 7.0),
        slope: (3900.0, -12.0),
        echo: (0.36, 0.8),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Viola",
        measured: false,
        modes: &[
            (221.0, 18.0, 6.5),
            (318.0, 28.0, 0.0),
            (363.0, 30.0, 3.5),
            (427.0, 34.0, 7.5),
            (560.0, 30.0, 1.0),
            (690.0, 30.0, 2.0),
        ],
        more: More {
            from: 770.0,
            to: 2500.0,
            apart: 76.0,
            q: 32.0,
            db: 0.0,
        },
        low: 250.0,
        hill: (1900.0, 1.0, 6.0),
        slope: (3300.0, -12.0),
        echo: (0.36, 1.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Cello",
        measured: true,
        modes: &[
            (104.0, 16.0, 4.0),
            (176.0, 26.0, 3.0),
            (196.0, 30.0, 4.0),
            (226.0, 26.0, 1.0),
            (290.0, 28.0, 2.0),
            (360.0, 28.0, 2.0),
            (430.0, 28.0, 1.0),
        ],
        more: More {
            from: 490.0,
            to: 1900.0,
            apart: 52.0,
            q: 30.0,
            db: 0.0,
        },
        low: 120.0,
        hill: (1200.0, 0.9, 5.0),
        slope: (2600.0, -13.0),
        echo: (0.36, 2.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Double bass",
        measured: false,
        modes: &[
            (62.0, 14.0, 5.0),
            (98.0, 20.0, 5.0),
            (112.0, 22.0, 3.0),
            (158.0, 24.0, 3.0),
            (202.0, 26.0, 2.0),
            (256.0, 26.0, 2.0),
        ],
        more: More {
            from: 295.0,
            to: 1300.0,
            apart: 34.0,
            q: 28.0,
            db: 0.0,
        },
        low: 70.0,
        hill: (800.0, 0.9, 4.0),
        slope: (1900.0, -13.0),
        echo: (0.36, 3.2),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Harp",
        measured: false,
        modes: &[
            (94.0, 14.0, 4.0),
            (149.0, 20.0, 6.0),
            (172.0, 22.0, 6.0),
            (243.0, 26.0, 4.0),
            (329.0, 28.0, 3.0),
        ],
        more: More {
            from: 390.0,
            to: 1900.0,
            apart: 41.0,
            q: 34.0,
            db: 0.0,
        },
        low: 85.0,
        hill: (1500.0, 0.7, 2.0),
        slope: (3600.0, -7.0),
        echo: (0.34, 3.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Piano soundboard",
        measured: true,
        modes: &[
            (49.0, 16.0, 2.0),
            (67.0, 18.0, 3.0),
            (89.0, 20.0, 4.0),
            (112.0, 22.0, 4.0),
            (130.0, 24.0, 4.0),
            (161.0, 26.0, 3.0),
        ],
        more: More {
            from: 184.0,
            to: 1500.0,
            apart: 27.0,
            q: 34.0,
            db: 0.0,
        },
        low: 45.0,
        hill: (1700.0, 0.5, 1.0),
        slope: (3800.0, -6.0),
        echo: (0.36, 5.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Harpsichord",
        measured: false,
        modes: &[
            (61.0, 16.0, 2.0),
            (98.0, 20.0, 4.0),
            (131.0, 24.0, 4.0),
            (176.0, 28.0, 4.0),
        ],
        more: More {
            from: 215.0,
            to: 1900.0,
            apart: 35.0,
            q: 44.0,
            db: 0.0,
        },
        low: 70.0,
        hill: (2400.0, 0.6, 2.0),
        slope: (6500.0, -4.0),
        echo: (0.36, 3.6),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Long zither (koto)",
        measured: false,
        modes: &[
            (85.0, 16.0, 5.0),
            (127.0, 20.0, 6.0),
            (184.0, 24.0, 5.0),
            (262.0, 28.0, 4.0),
            (345.0, 28.0, 3.0),
        ],
        more: More {
            from: 420.0,
            to: 2200.0,
            apart: 62.0,
            q: 34.0,
            db: 0.0,
        },
        low: 110.0,
        hill: (2100.0, 0.7, 2.0),
        slope: (4800.0, -6.0),
        echo: (0.34, 3.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Gourd and wood (sitar)",
        measured: false,
        modes: &[
            (116.0, 14.0, 4.0),
            (196.0, 18.0, 5.0),
            (287.0, 22.0, 5.0),
            (422.0, 24.0, 4.0),
            (561.0, 26.0, 3.0),
        ],
        more: More {
            from: 660.0,
            to: 3200.0,
            apart: 100.0,
            q: 32.0,
            db: 0.0,
        },
        low: 170.0,
        hill: (2800.0, 0.7, 4.0),
        slope: (6500.0, -5.0),
        echo: (0.34, 2.2),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Skin gourd (kora)",
        measured: false,
        modes: &[
            (118.0, 6.0, 7.0),
            (214.0, 12.0, 6.0),
            (296.0, 16.0, 5.0),
            (391.0, 18.0, 4.0),
            (520.0, 20.0, 3.0),
        ],
        more: More {
            from: 640.0,
            to: 2800.0,
            apart: 120.0,
            q: 24.0,
            db: 0.0,
        },
        low: 120.0,
        hill: (2200.0, 0.7, 3.0),
        slope: (4600.0, -7.0),
        echo: (0.36, 2.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Snakeskin tube (erhu)",
        measured: false,
        modes: &[
            (395.0, 8.0, 4.5),
            (702.0, 14.0, 2.5),
            (865.0, 16.0, 0.5),
            (1210.0, 18.0, 1.5),
            (1530.0, 20.0, 0.5),
        ],
        more: More {
            from: 1750.0,
            to: 4300.0,
            apart: 230.0,
            q: 26.0,
            db: 1.0,
        },
        low: 330.0,
        hill: (2900.0, 1.0, 5.0),
        slope: (4600.0, -10.0),
        echo: (0.38, 0.8),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Open gourd (berimbau)",
        measured: false,
        modes: &[(148.0, 9.0, 9.0), (312.0, 14.0, 3.0), (640.0, 16.0, 0.0)],
        more: NO_MORE,
        low: 140.0,
        hill: (2600.0, 0.8, 2.0),
        slope: (5200.0, -5.0),
        echo: (0.25, 1.2),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: None,
    },
    Wood {
        name: "Grand piano",
        measured: true,
        modes: &[
            (49.0, 14.0, -9.0),
            (67.0, 16.0, -4.0),
            (89.0, 18.0, 3.0),
            (112.0, 20.0, 5.0),
            (130.0, 22.0, 5.0),
            (161.0, 24.0, 4.0),
        ],
        more: More {
            from: 184.0,
            to: 1100.0,
            apart: 19.0,
            q: 30.0,
            db: 1.0,
        },
        low: 420.0,
        hill: (2000.0, 1.4, 6.0),
        slope: (3000.0, 2.0),
        echo: (0.30, 6.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: Some(Board {
            across: 9.0,
            ring: (0.40, 0.02),
            from: 250.0,
            db: 5.0,
            direct: 0.6,
            hollow: (750.0, 0.9, -7.0),
        }),
    },
    Wood {
        name: "Upright piano",
        measured: false,
        modes: &[
            (62.0, 12.0, 2.0),
            (84.0, 14.0, 4.0),
            (108.0, 16.0, 5.0),
            (137.0, 18.0, 5.0),
            (166.0, 20.0, 5.0),
            (198.0, 22.0, 4.0),
        ],
        more: More {
            from: 225.0,
            to: 1250.0,
            apart: 21.0,
            q: 26.0,
            db: 1.0,
        },
        low: 480.0,
        hill: (1500.0, 0.6, 2.5),
        slope: (3600.0, -6.0),
        echo: (0.34, 4.0),
        trim: 0.0,
        held: 1.0,
        cut: 0.0,
        board: Some(Board {
            across: 6.5,
            ring: (0.30, 0.018),
            from: 300.0,
            db: 5.0,
            direct: 0.6,
            hollow: (750.0, 0.9, -4.0),
        }),
    },
    // The same with what a board no taller than a door cannot do: a recorded
    // upright's lowest octave has its fundamental 15 to 23 dB further under its
    // next five partials than this had without it.
    Wood {
        name: "Upright piano, small board",
        measured: false,
        modes: &[
            (62.0, 12.0, 2.0),
            (84.0, 14.0, 4.0),
            (108.0, 16.0, 5.0),
            (137.0, 18.0, 5.0),
            (166.0, 20.0, 5.0),
            (198.0, 22.0, 4.0),
        ],
        more: More {
            from: 225.0,
            to: 1250.0,
            apart: 21.0,
            q: 26.0,
            db: 1.0,
        },
        low: 480.0,
        hill: (1500.0, 0.6, 2.5),
        slope: (3600.0, -6.0),
        echo: (0.34, 4.0),
        trim: 0.0,
        held: 1.0,
        cut: 70.0,
        board: Some(Board {
            across: 6.5,
            ring: (0.30, 0.018),
            from: 300.0,
            db: 5.0,
            direct: 0.6,
            hollow: (750.0, 0.9, -4.0),
        }),
    },
];

/// Eight side by side, added up.
#[inline(always)]
fn sum(x: &[f32; 8]) -> f32 {
    let a = [x[0] + x[4], x[1] + x[5], x[2] + x[6], x[3] + x[7]];
    (a[0] + a[2]) + (a[1] + a[3])
}

/// How many delays a [`Board`] is.
const LINES: usize = 8;
/// Room in each: 21 ms at 192 kHz.
const LINE: usize = 4096;
/// How long each is, as a part of the longest: no two with a common measure.
const LONG: [f32; LINES] = [0.223, 0.309, 0.424, 0.525, 0.640, 0.770, 0.871, 1.0];

/// What does a [`Board`].
struct Ring {
    on: bool,
    buf: Box<[[f32; LINES]]>,
    at: usize,
    len: [usize; LINES],
    /// What each loses a turn: `y = g x + p y`.
    g: [f32; LINES],
    p: [f32; LINES],
    lost: [f32; LINES],
    /// What is under the board's business is taken out first.
    cut: f32,
    low: f32,
    into: [f32; LINES],
    out: [[f32; LINES]; 2],
}

impl Ring {
    fn new() -> Self {
        Ring {
            on: false,
            buf: vec![[0.0; LINES]; LINE].into_boxed_slice(),
            at: 0,
            len: [1; LINES],
            g: [0.0; LINES],
            p: [0.0; LINES],
            lost: [0.0; LINES],
            cut: 0.0,
            low: 0.0,
            into: [0.0; LINES],
            out: [[0.0; LINES]; 2],
        }
    }

    fn set(&mut self, board: Option<Board>, shape: &Shape, rate: f32) {
        let Some(b) = board.filter(|_| shape.amount > 0.0) else {
            self.on = false;
            return;
        };
        self.on = true;
        let across = 0.001 * b.across * shape.size * rate;
        let (low, high) = (b.ring.0 * shape.ring, b.ring.1 * shape.ring);
        let w = std::f32::consts::TAU * (4000.0 / shape.size).min(0.4 * rate) / rate;
        let mut kept = 0.0;
        for i in 0..LINES {
            let len = ((across * LONG[i]) as usize).clamp(2, LINE - 1);
            self.len[i] = len;
            let gain = |ring: f32| 10f32.powf(-3.0 * len as f32 / (rate * ring.max(1e-3)));
            let (g0, gh) = (gain(low), gain(high.min(low)));
            let r = (gh / g0).powi(2).min(0.999_999);
            let b = 1.0 - r * w.cos();
            let p = ((b - (b * b - (1.0 - r) * (1.0 - r)).max(0.0).sqrt()) / (1.0 - r))
                .clamp(0.0, 0.98);
            (self.g[i], self.p[i]) = (g0 * (1.0 - p), p);
            kept += g0 * g0;
        }
        // As loud as what comes straight through when all of it has come
        // round: what is put in is as much less as it is kept longer.
        let kept = kept / LINES as f32;
        let level = db2lin(b.db) * shape.amount * (1.0 - kept).max(1e-4).sqrt();
        let each = 1.0 / (LINES as f32).sqrt();
        const SIGNS: [[f32; LINES]; 3] = [
            [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0],
            [-1.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0],
        ];
        self.into = SIGNS[0].map(|s| s * each * level);
        self.out = [SIGNS[1].map(|s| s * each), SIGNS[2].map(|s| s * each)];
        self.cut = 1.0 - (-std::f32::consts::TAU * b.from / shape.size / rate).exp();
    }

    fn clear(&mut self) {
        if self.on {
            self.buf.fill([0.0; LINES]);
        }
        (self.lost, self.low) = ([0.0; LINES], 0.0);
    }

    /// Shake it with `x` and add what it does to either side; `one` for what
    /// is between them on both.
    #[inline(always)]
    fn run(&mut self, x: &[f32], l: &mut [f32], r: &mut [f32], wet: f32, one: bool) {
        let mask = LINE - 1;
        let (len, g, p, into) = (self.len, self.g, self.p, self.into);
        let out = match one {
            true => {
                let mid: [f32; LINES] =
                    std::array::from_fn(|i| 0.5 * (self.out[0][i] + self.out[1][i]));
                [mid, mid]
            }
            false => self.out,
        };
        let (mut lost, mut low, mut at) = (self.lost, self.low, self.at);
        for ((x, l), r) in x.iter().zip(l).zip(r) {
            low += self.cut * (x - low);
            let x = x - low;
            let mut back = [0.0f32; LINES];
            for i in 0..LINES {
                back[i] = self.buf[at.wrapping_sub(len[i]) & mask][i];
            }
            let (mut a, mut b, mut all) = (0.0, 0.0, 0.0);
            for i in 0..LINES {
                a += out[0][i] * back[i];
                b += out[1][i] * back[i];
                lost[i] = g[i] * back[i] + p[i] * lost[i];
                all += lost[i];
            }
            let all = all * (2.0 / LINES as f32);
            let now = &mut self.buf[at & mask];
            for i in 0..LINES {
                now[i] = lost[i] - all + into[i] * x;
            }
            *l += wet * a;
            *r += wet * b;
            at = at.wrapping_add(1);
        }
        for v in &mut lost {
            if v.abs() < 1e-15 {
                *v = 0.0;
            }
        }
        if low.abs() < 1e-15 {
            low = 0.0;
        }
        (self.lost, self.low, self.at) = (lost, low, at);
    }
}

const STAGES: usize = 6;
/// Room in each: 10 ms at 192 kHz.
const STAGE: usize = 2048;
/// Milliseconds each holds a wave back in a guitar, no two with a common
/// measure: 12 ms in all, which is the period of a guitar's lowest string.
const HELD: [f32; STAGES] = [0.53, 0.89, 1.37, 2.11, 2.93, 4.19];

/// **A top that rings**, for a box small enough to carry.
///
/// A guitar's top and back have a mode every twenty hertz or so from a few
/// hundred up, each some tens of hertz wide, and what a string does to the
/// bridge is heard through all of them. So a pluck is not heard as one sharp
/// bend going by once a period, which is what the string does and what a few
/// modes and a few echoes let through: it is spread over the time the wood
/// rings, and a recorded guitar's first twenty milliseconds are a rush with
/// the note already in it.
///
/// So many modes one by one put every tenth note 10 dB up or down, since each
/// is either on a note or beside it, and wood that takes that much from a
/// string takes the string's ring with it, which nothing here does. What is
/// here instead holds every frequency back by another time and loses none of
/// any: delays that feed themselves and take as much off as they feed
/// (Schroeder 1962), one after another. Every note is as loud as its
/// neighbour to the last decimal, and the wood rings.
struct Smear {
    on: bool,
    /// Both sides of every stage, at each moment.
    buf: Box<[[[f32; 2]; STAGES]]>,
    at: usize,
    len: [usize; STAGES],
    g: f32,
    /// Seconds after the last of the sound that nothing of it is left.
    rings: f32,
    empty: bool,
}

impl Smear {
    fn new() -> Self {
        Smear {
            on: false,
            buf: vec![[[0.0; 2]; STAGES]; STAGE].into_boxed_slice(),
            at: 0,
            len: [1; STAGES],
            g: 0.0,
            rings: 0.0,
            empty: true,
        }
    }

    fn set(&mut self, on: bool, held: f32, shape: &Shape, rate: f32) {
        self.on = on;
        if !on {
            return;
        }
        for (len, ms) in self.len.iter_mut().zip(HELD) {
            *len = ((0.001 * ms * held * shape.size * rate) as usize).clamp(1, STAGE - 1);
        }
        // Twice as long a ring is as much left after twice as many turns.
        self.g = 0.55f32.powf(1.0 / shape.ring.clamp(0.1, 4.0)) * shape.amount.clamp(0.0, 1.0);
        let turns = (1e-9f32).ln() / self.g.max(1e-3).ln();
        self.rings = turns * self.len[STAGES - 1] as f32 / rate;
    }

    fn clear(&mut self) {
        if !self.empty {
            self.buf.fill([[0.0; 2]; STAGES]);
            self.empty = true;
        }
    }

    #[inline(always)]
    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mask = STAGE - 1;
        let (len, g, mut at) = (self.len, self.g, self.at);
        self.empty = false;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let mut x = [*l, *r];
            for (i, len) in len.iter().enumerate() {
                let back = self.buf[at.wrapping_sub(*len) & mask][i];
                let now = [x[0] + g * back[0], x[1] + g * back[1]];
                self.buf[at & mask][i] = now;
                x = [back[0] - g * now[0], back[1] - g * now[1]];
            }
            (*l, *r) = (x[0], x[1]);
            at = at.wrapping_add(1);
        }
        self.at = at;
    }
}

/// What can be turned on a body.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub kind: usize,
    /// How much of the sound goes through it.
    pub amount: f32,
    /// 1 as it was made, 2 twice as large.
    pub size: f32,
    /// 1 as it was made: how long it rings.
    pub ring: f32,
    /// dB, the highs against the lows.
    pub tilt: f32,
    /// A mute on the bridge, 0 to 1.
    pub mute: f32,
    /// The top rings as a [`Smear`], where there is no [`Board`].
    pub top: bool,
}

pub struct Body {
    path: Path,
    rate: f32,
    shape: Option<Shape>,
    eights: [Eight; EIGHTS],
    used: usize,
    /// The modes are driven by this much.
    wet: f32,
    dry: f32,
    /// What comes straight from the bridge, where a board takes most of it.
    straight: f32,
    low: Biquad,
    low_flat: bool,
    tone: [Biquad; 6],
    toned: usize,
    past: Box<[[f32; 2]]>,
    at: usize,
    /// How long ago, how loud on either side.
    echo: [(usize, f32, f32); ECHOES],
    quiet: u32,
    ring: Box<Ring>,
    smear: Box<Smear>,
    /// Seconds after the last of the sound that there is still some of it.
    rings: f32,
}

impl Body {
    pub fn new(rate: f32) -> Self {
        Body {
            path: Path::best(),
            rate,
            shape: None,
            eights: Default::default(),
            used: 0,
            wet: 0.0,
            dry: 1.0,
            straight: 1.0,
            low: Biquad::default(),
            low_flat: true,
            tone: Default::default(),
            toned: 0,
            past: vec![[0.0; 2]; PAST].into_boxed_slice(),
            at: 0,
            echo: [(1, 0.0, 0.0); ECHOES],
            quiet: u32::MAX,
            ring: Box::new(Ring::new()),
            smear: Box::new(Smear::new()),
            rings: 1.5,
        }
    }

    pub fn set(&mut self, shape: Shape) {
        if self.shape == Some(shape) {
            return;
        }
        self.shape = Some(shape);
        let wood = &WOODS[shape.kind.min(WOODS.len() - 1)];
        let rate = self.rate;
        self.ring.set(wood.board, &shape, rate);
        self.rings = 1.5f32.max(wood.board.map_or(0.0, |b| 2.5 * b.ring.0 * shape.ring));
        let trim = db2lin(wood.trim);
        self.wet = shape.amount * trim;
        let none = wood.modes.is_empty();
        // A top that rings is for a box: a piano's board rings its own way.
        let top = shape.top && !none && wood.board.is_none() && shape.amount > 0.0;
        if !top {
            self.smear.clear();
        }
        self.smear.set(top, wood.held, &shape, rate);
        self.dry = if none { 1.0 } else { trim };
        self.straight = match wood.board {
            Some(b) => self.dry * (1.0 + (b.direct - 1.0) * shape.amount),
            None => self.dry,
        };
        // The same for the same body, every time.
        let mut dice = Hiss(0x5EED_0001 ^ (shape.kind as u32).wrapping_mul(0x9E37_79B9));
        let mut k = 0;
        let mut add = |eights: &mut [Eight; EIGHTS], hz: f32, q: f32, db: f32, wide: f32| {
            let f = hz / shape.size;
            if f > 0.4 * rate || k >= 8 * EIGHTS {
                return;
            }
            let w = std::f32::consts::TAU * f / rate;
            let shrink = (-0.5 * w / (q * shape.ring)).exp();
            let (a, b) = (dice.draw(), dice.draw());
            // Beside a top that rings every mode is with what comes straight
            // from the bridge and never against it, and no more than a
            // little over it: a hollow between two is a note that is missing,
            // and a tall one a note twice as loud as the next.
            let sign = if a > 0.0 || top { 1.0 } else { -1.0 };
            let db = if top { 0.5 * db.min(6.0) - 10.0 } else { db };
            let g = 2.0 * (1.0 - shrink) * db2lin(db) * sign * shape.ring.sqrt();
            let e = &mut eights[k / 8];
            let i = k % 8;
            (e.c[i], e.s[i]) = (shrink * w.cos(), shrink * w.sin());
            (e.l[i], e.r[i]) = (g * (1.0 + wide * b), g * (1.0 - wide * b));
            k += 1;
        };
        self.eights.iter_mut().for_each(|e| {
            (e.l, e.r) = ([0.0; 8], [0.0; 8]);
            (e.c, e.s) = ([0.0; 8], [0.0; 8]);
        });
        if shape.amount > 0.0 {
            for (n, &(f, q, db)) in wood.modes.iter().enumerate() {
                add(&mut self.eights, f, q, db, (0.12 * n as f32).min(0.5));
            }
            let m = wood.more;
            let mut f = if top { m.to } else { m.from };
            let mut places = Hiss(0xB0D1_E500 ^ shape.kind as u32);
            while f < m.to {
                let off = places.draw();
                add(
                    &mut self.eights,
                    f + 0.35 * m.apart * off,
                    m.q,
                    m.db + 3.0 * places.draw(),
                    0.7,
                );
                f += m.apart;
            }
        }
        self.used = k.div_ceil(8);

        let share = shape.amount;
        self.low_flat = none || share <= 0.0;
        // With less of the body more of the string comes straight through.
        let low = if top { wood.low.min(85.0) } else { wood.low };
        let cut = (low / shape.size * share).max(15.0);
        self.low
            .set(biquad_coeffs(FilterMode::HighPass, rate, cut, 0.6, 0.0));
        let mut t = 0;
        if wood.cut > 0.0 && share > 0.0 {
            let f = (wood.cut / shape.size).min(0.4 * rate);
            self.tone[t].set(biquad_coeffs(FilterMode::HighPass, rate, f, 0.7, 0.0));
            t += 1;
        }
        let mut tone = |list: &mut [Biquad; 6], mode, f: f32, q, db: f32| {
            if db.abs() > 0.05 && f < 0.45 * rate {
                list[t].set(biquad_coeffs(mode, rate, f, q, db));
                t += 1;
            }
        };
        let (f, q, db) = wood.hill;
        tone(
            &mut self.tone,
            FilterMode::Peak,
            f / shape.size,
            q,
            db * share,
        );
        let (f, db) = wood.slope;
        tone(
            &mut self.tone,
            FilterMode::HighShelf,
            f / shape.size,
            0.6,
            db * share,
        );
        if let Some(b) = wood.board {
            let (f, q, db) = b.hollow;
            tone(
                &mut self.tone,
                FilterMode::Peak,
                f / shape.size,
                q,
                db * share,
            );
        }
        tone(
            &mut self.tone,
            FilterMode::HighShelf,
            1400.0,
            0.5,
            shape.tilt,
        );
        // A mute is a weight on the bridge: it takes the hill away and leaves
        // the low modes (Hacklinger 1978).
        tone(
            &mut self.tone,
            FilterMode::HighShelf,
            1300.0,
            0.7,
            -14.0 * shape.mute,
        );
        self.toned = t;

        let (strong, long) = wood.echo;
        let strong = if top { 0.0 } else { strong * share };
        for (n, e) in self.echo.iter_mut().enumerate() {
            let t = (n as f32 + 0.6 + 0.35 * dice.draw()) / ECHOES as f32;
            let ago = (t * long * shape.size * 0.001 * rate) as usize;
            let g = strong * (1.0 - 0.6 * t);
            let (a, b) = (dice.draw(), dice.draw());
            let side = |x: f32| g * (0.5 + 0.5 * x.abs()).copysign(x);
            *e = (ago.clamp(1, PAST - TICK - 1), side(a), side(b));
        }
    }

    pub fn clear(&mut self) {
        for e in &mut self.eights {
            (e.re, e.im) = ([0.0; 8], [0.0; 8]);
        }
        self.low.reset();
        self.tone.iter_mut().for_each(Biquad::reset);
        self.past.fill([0.0; 2]);
        self.ring.clear();
        self.smear.clear();
        self.quiet = u32::MAX;
    }

    /// In place, up to [`TICK`] samples; whether there is anything left of it.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        self.through(l, r, false)
    }

    /// The same as it is heard from one place: both sides come in alike, and go
    /// out as what is between what they would have been.
    pub fn run_one(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        self.through(l, r, true)
    }

    fn through(&mut self, l: &mut [f32], r: &mut [f32], one: bool) -> bool {
        #[inline(always)]
        fn work<E: wide::Eight>(
            body: &mut Body,
            l: &mut [f32],
            r: &mut [f32],
            one: bool,
            left: &mut bool,
        ) {
            *left = body.through_by::<E>(l, r, one);
        }
        let (path, body, mut left) = (self.path, self, false);
        let to = &mut left;
        on_path!(
            path,
            work(body: &mut Body, l: &mut [f32], r: &mut [f32], one: bool, to: &mut bool)
        );
        left
    }

    #[inline(always)]
    fn through_by<E: wide::Eight>(&mut self, l: &mut [f32], r: &mut [f32], one: bool) -> bool {
        let n = l.len();
        let loud = l.iter().chain(r.iter()).any(|x| x.abs() > 1e-7);
        if loud {
            self.quiet = 0;
        } else if self.quiet as f32 > self.rings * self.rate {
            // Rung out.
            if self.quiet != u32::MAX {
                self.clear();
            }
            return false;
        } else {
            self.quiet += n as u32;
        }
        if self.smear.on && !loud && self.quiet as f32 > self.smear.rings * self.rate {
            self.smear.clear();
        }
        let (mut wl, mut wr) = ([[0.0f32; 8]; TICK], [[0.0f32; 8]; TICK]);
        let (wl, wr) = (&mut wl[..n], &mut wr[..n]);
        let mut mid = [0.0f32; TICK];
        for (m, (a, b)) in mid.iter_mut().zip(l.iter().zip(r.iter())) {
            *m = 0.5 * (a + b);
        }
        let more = (!one).then_some(&mut *wr);
        pointers::run_apart::<E>(&mut self.eights[..self.used], &mid[..n], wl, more);
        if !self.low_flat {
            self.low.process(l, r);
            let mask = PAST - 1;
            for (j, (l, r)) in l.iter().zip(r.iter()).enumerate() {
                self.past[(self.at + j) & mask] = [*l, *r];
            }
            for &(ago, a, b) in &self.echo {
                // Heard alike on both sides, what they add is between the two.
                let [a, b] = if one { [0.5 * (a + b); 2] } else { [a, b] };
                let from = self.at.wrapping_sub(ago) & mask;
                let first = (PAST - from).min(n);
                let mut add = |at: usize, past: &[[f32; 2]]| {
                    let (l, r) = (&mut l[at..], &mut r[at..]);
                    for ((l, r), p) in l.iter_mut().zip(r).zip(past) {
                        *l += a * p[0];
                        *r += b * p[1];
                    }
                };
                add(0, &self.past[from..from + first]);
                add(first, &self.past[..n - first]);
            }
            self.at = self.at.wrapping_add(n);
        }
        let wr = if one { &*wl } else { &*wr };
        for j in 0..n {
            l[j] = self.straight * l[j] + self.wet * sum(&wl[j]);
            r[j] = self.straight * r[j] + self.wet * sum(&wr[j]);
        }
        // The modes with it: they are the same wood, and what comes of them
        // is with what comes straight from the bridge at every pitch.
        if self.smear.on && (loud || !self.smear.empty) {
            self.smear.run(l, r);
        }
        if self.ring.on {
            self.ring.run(&mid[..n], l, r, self.dry, one);
        }
        Biquad::chain(&mut self.tone[..self.toned], l, r);
        true
    }
}
