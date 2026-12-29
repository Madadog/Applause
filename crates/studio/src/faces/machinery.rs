//! **The machinery's window**: both works on their shaft, turning as they do, in
//! the housing that rings round them.
//!
//! | page | |
//! |---|---|
//! | Works | what the two of them are, each with the four knobs its kind has; the hands; what comes out |
//! | Shaft and housing | what turns them, how soon and how heavily; what they are bolted to |
//!
//! What is drawn is in [`picture`].

pub mod picture;

use std::sync::LazyLock;

use applause_model::plugin::BuiltinId;
use applause_session::keys::knobs::Values;
use applause_session::machinery::params::{param as p, BY_KEY, BY_SONG, TABLE};
use applause_session::machinery::works::Kind;
use applause_session::machinery::{presets, watch};
use egui::{vec2, Color32, Sense, Ui};

use super::controls::KNOB;
use super::desk::{Desk, Unit};
use super::shelf::Shelf;
use super::signal::{Heard, Live};
use super::Head;

/// How wide it all is.
pub const WIDTH: f32 = 860.0;
const GAP: f32 = 6.0;
const HEIGHT: f32 = 196.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Works,
    Shaft,
}

pub const PAGES: [(Page, &str); 2] = [(Page::Works, "Works"), (Page::Shaft, "Shaft and housing")];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    turning: Turning,
}

/// How far round each is drawn: as it is while an eye can follow, and slower
/// than it is where none could.
#[derive(Default)]
struct Turning {
    at: [f32; 2],
    seen: f64,
}

/// More turns a second than this are not drawn as they are.
const FOLLOWED: f32 = 3.0;

static SHELF: LazyLock<Shelf> = LazyLock::new(|| {
    let own = &[p::VOLUME, p::TUNE, p::BEND];
    let params = Values::new(&TABLE).infos();
    Shelf::of(
        presets(),
        applause_session::machinery::presets::FAMILIES,
        &params,
        own,
    )
});

/// The row over the picture: from the right, the pages, and from the left which
/// sound it is, the one before and the one after.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.machinery;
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
    super::accent(BuiltinId::Machinery)
}

/// What the machine said last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub count: usize,
    /// How fast it goes, 1 being full speed.
    pub run: f32,
    /// How far round each works is as it is drawn, and how many turns a second
    /// it really makes.
    pub at: [f32; 2],
    pub turns: [f32; 2],
    /// How much the housing swings, and how loud all of it is, 0 to 1.
    pub swings: f32,
    pub loud: f32,
}

impl Now {
    fn read(live: &Live, turning: &mut Turning, time: f64) -> Now {
        let passed = (time - turning.seen).clamp(0.0, 0.1) as f32;
        turning.seen = time;
        let Some(row) = live.told.last().filter(|r| r.len() >= watch::WIDTH) else {
            return Now {
                at: turning.at,
                ..Now::default()
            };
        };
        let count = row[watch::COUNT] as usize;
        let turns = [row[watch::TURNS], row[watch::TURNS + 1]];
        for (n, at) in turning.at.iter_mut().enumerate() {
            if count == 0 || row[watch::RUN] <= 0.0 {
                continue;
            }
            *at = match turns[n] <= FOLLOWED {
                true => row[watch::FIRST + n],
                false => (*at + passed * FOLLOWED * (turns[n] / FOLLOWED).powf(0.2)).fract(),
            };
        }
        let db = |x: f32| 20.0 * x.max(1e-6).log10();
        Now {
            count,
            run: row[watch::RUN],
            at: turning.at,
            turns,
            swings: ((db(row[watch::SWINGS]) + 50.0) / 50.0).clamp(0.0, 1.0),
            loud: ((db(row[watch::PEAK]) + 50.0) / 50.0).clamp(0.0, 1.0),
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
    let state = &mut state.machinery;
    live.settles = 12;
    let v = values(desk);
    let now = Now::read(live, &mut state.turning, ui.input(|i| i.time));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let wide = WIDTH - 16.0;
        ui.set_width(wide);
        let (all, _) = ui.allocate_exact_size(vec2(wide, HEIGHT), Sense::hover());
        picture::show(ui, all, &v, &now);
        match state.page {
            Page::Works => both(desk, ui, &v),
            Page::Shaft => shaft(desk, ui, &v),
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

fn both(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    ui.horizontal_top(|ui| {
        works(desk, ui, v, p::FIRST, "First works");
        desk.section(ui, "Hands", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::TOUCH, "touch: loud", Unit::Share),
                    (p::TOUCH_LOAD, "touch: load", Unit::Share),
                    (p::BEND, "bend", Unit::Semis),
                ],
            );
            desk.choice(ui, p::WHEEL, "the wheel", 72.0);
        });
    });
    ui.horizontal_top(|ui| {
        works(desk, ui, v, p::SECOND, "Second works");
        desk.section(ui, "Out", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::DRIVE, "drive", Unit::Share),
                    (p::TONE, "tone", Unit::Db),
                    (p::TUNE, "tune", Unit::Cents),
                    (p::VOLUME, "volume", Unit::Db),
                ],
            );
        });
    });
}

/// One of the two: which it is, and the knobs that kind has.
fn works(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, base: u32, title: &str) {
    let kind = Kind::at(v.get(base + p::KIND));
    desk.section(ui, title, |desk, ui| {
        desk.choice(ui, base + p::KIND, "is", 92.0);
        desk.dim = kind == Kind::None;
        for (k, name) in kind.knobs().into_iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
            let say = |x: f32| {
                let said = kind.says(k, 0.01 * x);
                said.unwrap_or_else(|| format!("{x:.0} %"))
            };
            let param = base + p::KNOB + k as u32;
            desk.knob_saying(ui, rect, param, name, Unit::Share, &say);
        }
        knobs(
            desk,
            ui,
            &[
                (base + p::GEAR, "gear", Unit::Times),
                (base + p::PAN, "place", Unit::Side),
                (base + p::LEVEL, "level", Unit::Share),
            ],
        );
        desk.dim = false;
    });
}

fn shaft(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let by = v.pick(p::TURNS);
    ui.horizontal_top(|ui| {
        desk.section(ui, "Shaft", |desk, ui| {
            desk.choice(ui, p::TURNS, "turned by", 112.0);
            // What squeals goes round at its own speed, whatever turns the rest.
            let squeals = [p::FIRST, p::SECOND]
                .iter()
                .any(|base| Kind::at(v.get(base + p::KIND)) == Kind::Squeal);
            let own = by != BY_SONG && (by != BY_KEY || squeals);
            let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
            let say = |x: f32| format!("{x:.2} /s");
            desk.dim = !own;
            desk.knob_saying(ui, rect, p::SPEED, "speed", Unit::Plain, &say);
            desk.dim = by != BY_SONG;
            desk.choice(ui, p::BEATS, "a turn is", 66.0);
            desk.dim = false;
            knobs(
                desk,
                ui,
                &[
                    (p::RUN_UP, "run up", Unit::Seconds),
                    (p::RUN_DOWN, "run down", Unit::Seconds),
                    (p::FLYWHEEL, "flywheel", Unit::Share),
                    (p::LOAD, "load", Unit::Share),
                    (p::WEAR, "wear", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Keys", |desk, ui| {
            desk.choice(ui, p::KEYS, "have", 118.0);
            let one = v.on(p::KEYS);
            knobs_if(desk, ui, one, &[(p::CHANGE, "change", Unit::Seconds)]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Housing", |desk, ui| {
            desk.choice(ui, p::HOUSING, "is", 92.0);
            knobs_if(
                desk,
                ui,
                v.on(p::HOUSING),
                &[
                    (p::MIX, "of it", Unit::Share),
                    (p::HOUSING_TUNE, "tune", Unit::Tune),
                    (p::FOLLOW, "by key", Unit::Share),
                    (p::RING, "ring", Unit::Seconds),
                    (p::DULL, "dullness", Unit::Share),
                    (p::PLACE, "struck at", Unit::Share),
                    (p::RATTLE, "rattle", Unit::Share),
                    (p::WIDTH, "width", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Surge", |desk, ui| {
            knobs(desk, ui, &[(p::SURGE, "surge", Unit::Share)]);
            let on = v.on(p::SURGE) || v.pick(p::WHEEL) == 2;
            knobs_if(desk, ui, on, &[(p::SURGE_RATE, "rate", Unit::Hz)]);
        });
    });
}
