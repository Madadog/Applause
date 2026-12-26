//! **The organ's window**: the drawbars, which are the sound, and the rotary
//! speaker it comes out of, from above.
//!
//! | page | |
//! |---|---|
//! | Organ | percussion and vibrato, the keys and what they work, the wheels and the preamp |
//! | Rotary | how fast it turns and how soon, where it is heard from, and what works it |
//!
//! Over both are the drawbars ([`drawbars`]) and the rotary ([`rotary`]).

pub mod drawbars;
pub mod rotary;

use std::sync::LazyLock;

use applause_model::plugin::BuiltinId;
use applause_session::keys::knobs::Values;
use applause_session::keys::organ::params::{param as p, TABLE};
use applause_session::keys::organ::{presets, scanner, watch};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::shelf::Shelf;
use super::signal::{Heard, Live};
use super::{ink, Head};
use crate::{a11y, theme};

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;
/// How high the pictures are, and how much of their width is the drawbars'.
const HEIGHT: f32 = 222.0;
const BARS: f32 = 570.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Organ,
    Rotary,
}

pub const PAGES: [(Page, &str); 2] = [(Page::Organ, "Organ"), (Page::Rotary, "Rotary")];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    /// What is being typed for the upper and the lower drawbars.
    typed: [Option<String>; 2],
}

static SHELF: LazyLock<Shelf> = LazyLock::new(|| {
    let own = &[p::VOLUME, p::TUNE, p::BEND, p::EXPRESSION, p::SPEED];
    let params = Values::new(&TABLE).infos();
    let families = &[
        "Loud",
        "Small combos",
        "Quiet",
        "Like something else",
        "Without the rotary",
    ];
    Shelf::of(presets(), families, &params, own)
});

/// The row over the picture: from the right, the pages, and from the left which
/// sound it is, the one before and the one after.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.organ;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let id = desk.id_of(("page", name));
        let on = state.page == *page;
        let said = format!("{name} page");
        if desk.press(ui, id, name, &said, on).clicked() {
            state.page = *page;
        }
    }
    let v = values(desk);
    SHELF.row(desk, ui, |id| v.get(id));
}

/// All of it as it stands.
fn values(desk: &Desk<'_, '_>) -> Values {
    let mut v = Values::new(&TABLE);
    for info in desk.ins.params {
        v.set(info.id, desk.value(info.id));
    }
    v
}

fn accent() -> Color32 {
    super::accent(BuiltinId::Organ)
}

/// What the organ said last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// How far round the horn and the drum are, and how fast they go, in turns
    /// and turns a second.
    pub at: [f32; 2],
    pub speed: [f32; 2],
    /// How much the percussion has left.
    pub charge: f32,
    pub loud: f32,
    pub sounds: bool,
}

impl Now {
    fn read(live: &Live) -> Now {
        let Some(row) = live.told.last().filter(|r| r.len() >= watch::WIDTH) else {
            return Now::default();
        };
        let db = 20.0 * row[watch::PEAK].max(1e-6).log10();
        Now {
            at: [row[watch::HORN], row[watch::DRUM]],
            speed: [row[watch::HORN_SPEED], row[watch::DRUM_SPEED]],
            charge: row[watch::CHARGE],
            loud: ((db + 50.0) / 50.0).clamp(0.0, 1.0),
            sounds: row[watch::SOUNDS] > 0.5,
        }
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.organ;
    live.settles = 12;
    let v = values(desk);
    let now = Now::read(live);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let wide = WIDTH - 16.0;
        ui.set_width(wide);
        let (all, _) = ui.allocate_exact_size(vec2(wide, HEIGHT), Sense::hover());
        let bars = Rect::from_min_size(all.min, vec2(BARS, HEIGHT));
        let beside = Rect::from_min_max(pos2(bars.max.x + GAP, all.min.y), all.max);
        drawbars::show(desk, ui, bars, &v, &mut state.typed);
        rotary::show(desk, ui, beside, &v, &now);
        match state.page {
            Page::Organ => organ(desk, ui, &v, &now),
            Page::Rotary => rotates(desk, ui, &v),
        }
    });
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui, knobs: &[Knob]) {
    for (id, name, unit) in knobs {
        desk.knob(ui, *id, name, *unit);
    }
}

/// The same, where they do nothing unless `on`.
fn knobs_if(desk: &mut Desk<'_, '_>, ui: &mut Ui, on: bool, all: &[Knob]) {
    desk.dim = !on;
    knobs(desk, ui, all);
    desk.dim = false;
}

/// How big a tablet is.
const TABLET: Vec2 = vec2(46.0, 52.0);

/// A tablet that rocks: what it does with either end down is written on that
/// end, and the one that is down is lit. `left` is how much of a light over it
/// is lit.
fn tablet(desk: &mut Desk<'_, '_>, ui: &mut Ui, param: u32, says: [&str; 2], left: Option<f32>) {
    let on = desk.is_on(param);
    let (rect, _) = ui.allocate_exact_size(TABLET, Sense::hover());
    let sense = match desk.dim {
        true => Sense::hover(),
        false => Sense::click(),
    };
    let resp = ui.interact(rect, desk.id(param), sense);
    a11y::toggle(&resp, &desk.info(param).name, on);
    desk.menu(&resp, param, Unit::Plain);
    if resp.clicked() {
        desk.set(&[(param, !on as u8 as f32)]);
    }
    let faint = |c: Color32| match desk.dim {
        true => c.gamma_multiply(0.4),
        false => c,
    };
    let p = ui.painter();
    let edge = Stroke::new(1.0, faint(theme::grid_bar()));
    let corners = CornerRadius::same(4);
    p.rect(
        rect,
        corners,
        faint(theme::slot()),
        edge,
        StrokeKind::Inside,
    );
    let ends = [
        rect.with_max_y(rect.center().y),
        rect.with_min_y(rect.center().y),
    ];
    for (k, (end, says)) in ends.into_iter().zip(says).enumerate() {
        let down = on == (k == 1);
        // What is off is not lit as what is on is.
        let (face, colour) = match (down, k) {
            (true, 1) => (Some(desk.accent), ink(desk.accent)),
            (true, _) => (Some(theme::row_focus()), theme::text()),
            _ if resp.hovered() => (None, theme::text()),
            _ => (None, theme::text_dim()),
        };
        if let Some(face) = face {
            p.rect_filled(end.shrink(2.0), 3.0, faint(face));
        }
        small(p, end.center(), Align2::CENTER_CENTER, says, faint(colour));
    }
    if let Some(left) = left.filter(|l| *l > 0.01) {
        let at = pos2(rect.max.x - 7.0, rect.min.y + 7.0);
        p.circle_filled(at, 2.5, desk.accent.gamma_multiply(left.min(1.0)));
    }
}

fn organ(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, now: &Now) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Percussion", |desk, ui| {
            down(ui, |ui| {
                let on = v.on(p::PERCUSSION);
                let left = on.then_some(now.charge * f32::from(now.sounds));
                tablet(desk, ui, p::PERCUSSION, ["off", "on"], left);
                desk.dim = !on;
                tablet(desk, ui, p::SOFT, ["normal", "soft"], None);
                tablet(desk, ui, p::FAST, ["slow", "fast"], None);
                tablet(desk, ui, p::HARMONIC, ["2nd", "3rd"], None);
                tablet(desk, ui, p::TAKES, ["", "takes 1′"], None);
                desk.dim = false;
            });
        });
        desk.section(ui, "Vibrato", |desk, ui| {
            down(ui, |ui| {
                tablet(desk, ui, p::VIBRATO_UPPER, ["", "upper"], None);
                tablet(desk, ui, p::VIBRATO_LOWER, ["", "lower"], None);
                desk.dim = !v.on(p::VIBRATO_UPPER) && !v.on(p::VIBRATO_LOWER);
                ui.vertical(|ui| {
                    ui.add_space(15.0);
                    desk.pills(ui, p::VIBRATO, scanner::DEPTHS);
                });
                desk.dim = false;
            });
        });
        desk.section(ui, "Preamp", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::EXPRESSION, "expression", Unit::Share),
                    (p::DRIVE, "drive", Unit::Share),
                    (p::TONE, "tone", Unit::Db),
                    (p::VOLUME, "volume", Unit::Db),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Keys", |desk, ui| {
            desk.choice(ui, p::MANUAL, "play", 72.0);
            let used = drawbars::used(v);
            for (below, name, octave, on) in [
                (p::LOWER_BELOW, "lower under", p::LOWER_OCTAVE, used[1]),
                (p::PEDALS_BELOW, "pedals under", p::PEDALS_OCTAVE, used[2]),
            ] {
                knobs(desk, ui, &[(below, name, Unit::Key)]);
                knobs_if(desk, ui, on, &[(octave, "octave", Unit::Semis)]);
            }
        });
        desk.section(ui, "Wheels", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::CLICK, "key click", Unit::Share),
                    (p::LEAK, "leakage", Unit::Share),
                    (p::DIRT, "dirt", Unit::Share),
                    (p::SHARE, "robbing", Unit::Share),
                    (p::TUNE, "tune", Unit::Cents),
                ],
            );
        });
    });
}

/// Tablets in the middle of the height there is.
fn down(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.add_space(9.0);
        ui.horizontal_top(add);
    });
}

fn rotates(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let on = v.on(p::ROTARY);
    ui.horizontal_top(|ui| {
        desk.section(ui, "Horn and drum", |desk, ui| {
            knobs_if(
                desk,
                ui,
                on,
                &[
                    (p::SLOW, "slow", Unit::Times),
                    (p::FASTEST, "fast", Unit::Times),
                    (p::RAMP, "ramp", Unit::Times),
                    (p::BALANCE, "drum to horn", Unit::Side),
                    (p::ROTARY_DRIVE, "drive", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Microphones", |desk, ui| {
            knobs_if(desk, ui, on, &[(p::ANGLE, "angle", Unit::Degrees)]);
            let (rect, _) = ui.allocate_exact_size(super::controls::KNOB, Sense::hover());
            let say = |v: f32| format!("{v:.2} m");
            desk.dim = !on;
            desk.knob_saying(ui, rect, p::DISTANCE, "distance", Unit::Plain, &say);
            desk.dim = false;
            knobs_if(desk, ui, on, &[(p::WALLS, "cabinet", Unit::Share)]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Hands and feet", |desk, ui| {
            desk.choice(ui, p::WHEEL, "the wheel does", 116.0);
            desk.choice(ui, p::PEDAL, "the pedal does", 160.0);
            knobs(desk, ui, &[(p::BEND, "bend", Unit::Semis)]);
        });
        desk.section(ui, "Preamp", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::EXPRESSION, "expression", Unit::Share),
                    (p::DRIVE, "drive", Unit::Share),
                    (p::VOLUME, "volume", Unit::Db),
                ],
            );
        });
    });
}
