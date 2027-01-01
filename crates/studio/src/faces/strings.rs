//! **The strings' window**: the strings themselves, which are seen to move, and
//! the few knobs most worth turning. Everything else is a page further on.
//!
//! | page | |
//! |---|---|
//! | Play | the strings ([`picture`]), the keys that choose how it is played ([`keys`]), and under them what it is played with, its strings and its body |
//! | Strings | the tuning, what a string is, what buzzes and what rings along |
//! | Hands | everything about how it is played |
//! | Strum | the right hand of somebody who is given chords: strokes, patterns and keys of its own ([`strum`]) |
//! | Riffs | what the hands of somebody with an amplifier do by themselves ([`riffs`]) |
//! | Players | how many of them there are, who sits where ([`people`](super::people)) and how far they are from being one |
//! | Body | everything after the bridge |
//! | Amp | the pedals, the amplifier, the cabinet and the microphone ([`amp`]) |
//!
//! What stands over the pages, which instrument it is and the pages' names, is
//! in the row every face has at its top ([`head`]).

pub mod amp;
pub mod keys;
pub mod picture;
pub mod riffs;
pub mod strum;

use std::sync::LazyLock;

use applause_model::plugin::BuiltinId;
use applause_session::strings::instruments::{FAMILIES, INSTRUMENTS};
use applause_session::strings::params::{param as p, Hands, Values, NECK_STRINGS};
use applause_session::strings::seats;
use applause_session::strings::tunings::{Tuning, TUNINGS};
use applause_session::strings::ways::{kinds, Tool, WAYS};
use egui::{vec2, RichText, Ui};

use super::controls::NAME;
use super::desk::{Desk, Unit};
use super::people::{self, Plays};
use super::shelf::{Set, Shelf};
use super::signal::{Heard, Live};
use crate::theme;

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Play,
    Strings,
    Hands,
    Strum,
    Riffs,
    Players,
    Body,
    Amp,
}

const PAGES: [(Page, &str); 8] = [
    (Page::Play, "Play"),
    (Page::Strings, "Strings"),
    (Page::Hands, "Hands"),
    (Page::Strum, "Strum"),
    (Page::Riffs, "Riffs"),
    (Page::Players, "Players"),
    (Page::Body, "Body"),
    (Page::Amp, "Amp"),
];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    pub moving: picture::Moving,
    /// Which of the things a string has to itself the Strings page shows.
    pub each: Each,
}

/// What one string of a neck has that the others have not.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Each {
    #[default]
    Note,
    Cents,
    Level,
    Age,
    Side,
}

const EACH: [(Each, &str, &str); 5] = [
    (Each::Note, "note", "What each string is tuned to"),
    (Each::Cents, "cents", "How far each string is off its note"),
    (
        Each::Level,
        "level",
        "How loud each string is beside the others",
    ),
    (
        Each::Age,
        "age",
        "How old each string is: a dead one is dull and short",
    ),
    (
        Each::Side,
        "side",
        "Where each string is heard from, left to right",
    ),
];

/// What each instrument sets, by name: worked out once, because each is written
/// as what it has that another has not.
pub static SETS: LazyLock<Vec<Set>> =
    LazyLock::new(|| INSTRUMENTS.iter().map(|i| (i.name, i.params())).collect());

/// All of it as it stands.
fn values(desk: &Desk<'_, '_>) -> Values {
    let mut v = Values::default();
    for info in desk.ins.params {
        v.set(info.id, desk.value(info.id));
    }
    v
}

/// The page of the pedals and the amplifier, for whatever else has its
/// parameters.
pub fn rig(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let v = values(desk);
    amp::show(desk, ui, &v);
}

static SHELF: LazyLock<Shelf> = LazyLock::new(|| Shelf {
    families: FAMILIES,
    all: INSTRUMENTS.iter().map(|i| (i.family, i.name)).collect(),
    stands: SETS
        .iter()
        .map(|(_, sets)| {
            let mut v = Values::default();
            for (id, x) in sets {
                v.set(*id, *x);
            }
            (0..p::COUNT as u32).map(|id| v.get(id)).collect()
        })
        .collect(),
    own: &[p::VOLUME, p::PAN, p::WIDTH, p::TUNE, p::WAY],
});

/// The instrument it is, or was before somebody turned something: the one with
/// the fewest numbers that are others, and whether there are any.
pub fn nearest(v: &Values) -> (usize, bool) {
    SHELF.nearest(|id| v.get(id))
}

/// What one of these is called, by its parameters.
pub fn called(params: &[(u32, f64)]) -> &'static str {
    let mut v = Values::default();
    for (id, value) in params {
        v.set(*id, *value as f32);
    }
    INSTRUMENTS[nearest(&v).0].name
}

/// The row over the pages: from the right, the pages, and from the left which
/// instrument it is, the one before and the one after.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.strings;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let on = state.page == *page;
        let id = desk.id_of(("page", name));
        if desk
            .press(ui, id, name, &format!("{name} page"), on)
            .clicked()
        {
            state.page = *page;
        }
    }
    let v = values(desk);
    SHELF.row(desk, ui, |id| v.get(id));
}

/// The page that is turned to.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.strings;
    let v = values(desk);
    live.settles = 30;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDTH - 16.0);
        state.moving.follow(live, ui.input(|i| i.time));
        keys::tell(desk, ui, &v, &state.moving);
        match state.page {
            Page::Play => {
                picture::show(desk, ui, &v, &state.moving);
                if v.get(p::PLAYERS) > 1.0 {
                    together(desk, ui, &v);
                }
                keys::show(ui, &v, &state.moving);
                keys::ways(desk, ui, &v, &state.moving);
                play(desk, ui, &v);
            }
            Page::Strings => strings(desk, ui, &v, &mut state.each),
            Page::Hands => hands(desk, ui, &v),
            Page::Strum => strum::show(desk, ui, &v),
            Page::Riffs => riffs::show(desk, ui, &v),
            Page::Players => {
                let on = state.moving.on.iter().filter(|s| !s.along);
                let one = |s: &picture::Sounding| Plays {
                    who: s.who,
                    pitch: s.pitch,
                    loud: s.loud,
                };
                let on: Vec<Plays> = on.map(one).collect();
                people::show(ui, WIDTH - 16.0, &seats(&v), &on, accent());
                players(desk, ui, &v);
            }
            Page::Body => body(desk, ui, &v),
            Page::Amp => amp::show(desk, ui, &v),
        }
    });
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

impl Desk<'_, '_> {
    fn knobs(&mut self, ui: &mut Ui, knobs: &[Knob]) {
        for (id, name, unit) in knobs {
            self.knob(ui, *id, name, *unit);
        }
    }
}

const PLACE: Knob = (p::PLACE, "where", Unit::Share);
const HARD: Knob = (p::HARD, "hardness", Unit::Share);
const RING: Knob = (p::RING, "ring", Unit::Seconds);
/// On a piano strung key by key it is not how long a note is heard: it is how
/// long the last of middle C takes to go, the quiet ringing that is left when
/// the bridge has taken what a key's strings have in common, which is most of
/// it and gone in a few seconds.
const AFTER: Knob = (p::RING, "aftersound", Unit::Seconds);

fn ring(v: &Values) -> Knob {
    match v.get(p::STRUNG) > 0.5 {
        true => AFTER,
        false => RING,
    }
}
const HIGHS: Knob = (p::HIGHS, "highs", Unit::Seconds);
const RELEASE: Knob = (p::RELEASE, "release", Unit::Seconds);
const SYMPATHY: Knob = (p::SYMPATHY, "ring along", Unit::Share);
const VOLUME: Knob = (p::VOLUME, "volume", Unit::Db);
const KNOCK: Knob = (p::KNOCK, "knock", Unit::Share);
const PEDAL_NOISE: Knob = (p::PEDAL_NOISE, "pedal noise", Unit::Share);
const UNISONS: Knob = (p::SPLIT, "unisons", Unit::Plain);
const TOGETHER: Knob = (p::SLUR_TOGETHER, "chord within", Unit::Ms);
const SLUR_BELOW: Knob = (p::SLUR_BELOW, "slur under", Unit::Share);
const AGE: Knob = (p::AGE, "age", Unit::Share);
const BOW: [Knob; 4] = [
    (p::BOW_SPEED, "speed", Unit::Plain),
    (p::BOW_PRESSURE, "pressure", Unit::Share),
    (p::BITE, "bite", Unit::Share),
    (p::SWELL, "attack", Unit::Seconds),
];

/// The way it is played, of the ways this instrument has: nobody bows a
/// piano, and a harp has no frets to tap.
fn way(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let kinds = kinds(v);
    let can = |n: f32| WAYS.get(n as usize).is_some_and(|w| w.kinds.meets(kinds));
    desk.choice_among(ui, p::WAY, "way", 96.0, &can);
}

/// What matters of it, under the picture.
/// What one wants to hand of several players at once, wherever else each of it
/// is: how many, how well together, how they swell, and where they are heard.
fn together(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Ensemble", |desk, ui| {
            desk.knob(ui, p::PLAYERS, "players", Unit::Plain);
            desk.knob(ui, p::LOOSE, "loose", Unit::Share)
                .on_hover_text("How far apart in time and touch they play");
            desk.knob(ui, p::WIDTH, "width", Unit::Share);
            if v.tool() == Tool::Bow {
                desk.knob(ui, p::BOW_SOFT, "soft is dark", Unit::Share)
                    .on_hover_text("How much darker it is played softly than loud");
                desk.choice(ui, p::WHEEL, "the wheel", 104.0);
            }
        });
        desk.section(ui, "Where they are", |desk, ui| {
            desk.choice(ui, p::ROOM, "room", 104.0);
            desk.dim = v.get(p::ROOM) < 0.5;
            desk.knob(ui, p::ROOM_AMOUNT, "amount", Unit::Share);
            desk.knob(ui, p::ROOM_FAR, "far off", Unit::Share)
                .on_hover_text("How far away whoever listens is");
            desk.dim = false;
        });
    });
}

fn play(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let neck = v.hands() == Hands::Neck;
    ui.horizontal_top(|ui| {
        desk.section(ui, "Played", |desk, ui| {
            ui.vertical(|ui| {
                way(desk, ui, v);
                desk.choice(ui, p::TOOL, "with", 96.0);
            });
            desk.knobs(ui, &[PLACE, HARD]);
        });
        match v.tool() {
            Tool::Bow => desk.section(ui, "Bow", |desk, ui| desk.knobs(ui, &BOW)),
            _ => desk.section(ui, "Right hand", |desk, ui| {
                let touch = (p::TOUCH, "by velocity", Unit::Share);
                let strum = (p::STRUM, "strum", Unit::Ms);
                let again = (p::REPEAT, "tremolo", Unit::Hz);
                desk.knobs(ui, &[touch, strum, again]);
            }),
        }
        if v.get(p::STRUNG) > 0.5 {
            // A piano has pedals where others have a left hand.
            desk.section(ui, "Piano", |desk, ui| {
                ui.vertical(|ui| {
                    desk.choice(ui, p::STRUNG, "strung as", 118.0);
                    desk.choice(ui, p::PEDALLING, "right pedal", 118.0);
                });
                desk.knobs(ui, &[KNOCK, PEDAL_NOISE, UNISONS]);
            });
            return;
        }
        desk.section(ui, "Left hand", |desk, ui| {
            if neck {
                ui.vertical(|ui| {
                    desk.choice(ui, p::OVERLAP, "notes that overlap", 108.0);
                    desk.choice(ui, p::NECK, "neck", 108.0);
                });
            }
            let vibrato = (p::VIBRATO, "vibrato", Unit::Cents);
            desk.knobs(ui, &[vibrato]);
            if neck {
                desk.knobs(ui, &[(p::SLIDE, "slide", Unit::Seconds)]);
                // What decides between a line and a chord, where it is decided.
                desk.dim = v.get(p::OVERLAP) < 0.5;
                desk.knobs(ui, &[TOGETHER]);
                // A bow's own knobs leave room for one of the two here; the
                // other is on the Hands page.
                if v.tool() != Tool::Bow {
                    desk.knobs(ui, &[SLUR_BELOW]);
                }
                desk.dim = false;
            }
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Strings", |desk, ui| {
            if neck {
                tuning(desk, ui, v);
            }
            desk.knobs(ui, &[ring(v), HIGHS, RELEASE, SYMPATHY]);
        });
        desk.section(ui, "Body", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::BODY, "body", 124.0);
                desk.choice(ui, p::PICKUP, "pickup", 124.0);
            });
            let amount = (p::BODY_AMOUNT, "amount", Unit::Share);
            match v.get(p::PICKUP) > 0.5 {
                true => desk.knobs(
                    ui,
                    &[
                        (p::TONE, "tone", Unit::Share),
                        (p::DRIVE, "drive", Unit::Share),
                    ],
                ),
                false => desk.knobs(ui, &[amount, (p::BODY_SIZE, "size", Unit::Share)]),
            }
        });
        desk.section(ui, "Out", |desk, ui| {
            desk.knobs(ui, &[VOLUME]);
            if v.get(p::STRUNG) > 0.5 {
                // What only a piano has to say about where it is heard from
                // and about the keys that are down.
                ui.vertical(|ui| {
                    desk.choice(ui, p::VIEW, "heard from", 118.0);
                    desk.choice(ui, p::HELD_RING, "held keys ring along", 118.0);
                });
            }
        });
    });
}

/// How the strings are tuned: by name, and what each is.
fn tuning(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let open = v.strings();
    let now = Tuning::of(&open.open[..open.n]);
    let mut to = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let dim = |text: &str| RichText::new(text).size(NAME).color(theme::text_dim());
        ui.label(dim("tuning"));
        let said = now.map_or("Its own", |t| t.name);
        let list = egui::ComboBox::from_id_salt(desk.id_of("tuning"))
            .selected_text(RichText::new(said).size(NAME + 0.5))
            .width(118.0)
            .height(380.0)
            .show_ui(ui, |ui| {
                let mut above = "";
                for t in TUNINGS {
                    if above != t.on {
                        above = t.on;
                        ui.label(dim(above));
                    }
                    let on = now.is_some_and(|n| std::ptr::eq(n, t));
                    if ui.selectable_label(on, t.name).clicked() {
                        to = Some(t);
                    }
                }
            });
        super::retro::named(&list.response, "Tuning", said);
        ui.add_space(4.0);
        let names: Vec<String> = open.open[..open.n]
            .iter()
            .map(|s| applause_edit::ops::notes::pitch_name(*s as u8))
            .collect();
        ui.label(dim(&names.join(" ")));
    });
    if let Some(t) = to {
        let sets: Vec<(u32, f32)> = t.params().collect();
        desk.set(&sets);
    }
}

fn strings(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, each: &mut Each) {
    let neck = v.hands() == Hands::Neck;
    desk.many = true;
    ui.horizontal_top(|ui| {
        desk.section(ui, "One string", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    ring(v),
                    (p::RING_KEY, "shorter up", Unit::Share),
                    HIGHS,
                    (p::STIFF, "stiffness", Unit::Plain),
                    (p::STIFF_KEY, "stiffer up", Unit::Share),
                    (p::STOPPED, "stopped", Unit::Share),
                    (p::SWING, "two ways", Unit::Share),
                    (p::GIVE, "sharp hard", Unit::Cents),
                    AGE,
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Strings to a note", |desk, ui| {
            if !neck {
                desk.choice(ui, p::STRUNG, "strung as", 118.0);
            }
            desk.knobs(
                ui,
                &[
                    (p::STRANDS, "how many", Unit::Plain),
                    (p::SPLIT, "apart", Unit::Cents),
                    (p::OCTAVES, "octaves", Unit::Plain),
                    (p::JOIN, "joined", Unit::Share),
                    (p::SINGLE_BELOW, "one below", Unit::Plain),
                ],
            );
        });
        desk.section(ui, "Buzz and bolt", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    (p::BUZZ, "buzz", Unit::Share),
                    (p::BUZZ_PLACE, "at", Unit::Share),
                    (p::BUZZ_GAP, "within", Unit::Plain),
                    (p::BOLT, "bolt", Unit::Share),
                    (p::BOLT_PLACE, "bolt at", Unit::Share),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        let title = if neck { "Each string" } else { "Tuned to" };
        desk.section(ui, title, |desk, ui| {
            if neck {
                ui.vertical(|ui| {
                    tuning(desk, ui, v);
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (which, name, says) in EACH {
                            let id = desk.id_of(("each", name));
                            let resp = desk.lamp(ui, id, name, *each == which);
                            crate::a11y::toggle(
                                &resp,
                                format!("Each string's {name}"),
                                *each == which,
                            );
                            if resp.on_hover_text(says).clicked() {
                                *each = which;
                            }
                        }
                    });
                });
                let n = v.strings().n.clamp(3, 9);
                let (from, unit) = match *each {
                    Each::Note => (p::STRING, Unit::Key),
                    Each::Cents => (p::STRING_CENTS, Unit::Cents),
                    Each::Level => (p::STRING_LEVEL, Unit::Db),
                    Each::Age => (p::STRING_AGE, Unit::Share),
                    Each::Side => (p::STRING_PAN, Unit::Side),
                };
                // One more than there are, to add a string with; only what a
                // string is tuned to can make one.
                let more = usize::from(*each == Each::Note);
                for k in 0..(n + more).min(NECK_STRINGS) as u32 {
                    let name = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"][k as usize];
                    desk.knobs(ui, &[(from + k, name, unit)]);
                }
            } else {
                desk.knobs(
                    ui,
                    &[
                        (p::LOWEST, "lowest", Unit::Key),
                        (p::HIGHEST, "highest", Unit::Key),
                        (p::STRETCH, "stretched", Unit::Cents),
                    ],
                );
            }
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Strings that ring along", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    SYMPATHY,
                    (p::EXTRA, "others", Unit::Plain),
                    (p::EXTRA_FROM, "from", Unit::Plain),
                ],
            );
            desk.choice(ui, p::EXTRA_SCALE, "tuned to", 118.0);
            desk.knobs(
                ui,
                &[
                    (p::EXTRA_RING, "ring", Unit::Seconds),
                    (p::EXTRA_LEVEL, "level", Unit::Share),
                    (p::EXTRA_BUZZ, "buzz", Unit::Share),
                ],
            );
            if neck {
                desk.knobs(ui, &[(p::DRONES, "drones", Unit::Plain)]);
            }
        });
    });
}

fn hands(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let neck = v.hands() == Hands::Neck;
    desk.many = true;
    ui.horizontal_top(|ui| {
        desk.section(ui, "Played with", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::TOOL, "with", 96.0);
                desk.choice(ui, p::HANDS, "notes find", 96.0);
            });
            desk.knobs(
                ui,
                &[
                    PLACE,
                    (p::PLACE_KEY, "nearer up", Unit::Share),
                    HARD,
                    (p::HARD_KEY, "quicker up", Unit::Share),
                    (p::SCRAPE, "scrape", Unit::Share),
                    (p::WEIGHT, "weight", Unit::Plain),
                    (p::WEIGHT_KEY, "heavier up", Unit::Share),
                    (p::ACTION, "action", Unit::Plain),
                    (p::CLATTER, "let go", Unit::Share),
                    KNOCK,
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.dim = v.tool() != Tool::Bow;
        desk.section(ui, "Bow", |desk, ui| {
            desk.knobs(ui, &BOW);
            let more = [
                (p::HAIR, "hair", Unit::Share),
                (p::BOW_SOFT, "soft is dark", Unit::Share),
                (p::LIFT, "lift", Unit::Seconds),
            ];
            desk.knobs(ui, &more);
        });
        desk.dim = false;
        desk.section(ui, "Damping", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    RELEASE,
                    (p::UNDAMPED, "none from", Unit::Plain),
                    (p::PALM, "palm", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Again", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    (p::REPEAT, "tremolo", Unit::Hz),
                    (p::TRILL, "trill", Unit::Semis),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.dim = !neck;
        desk.section(ui, "Neck", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::NECK, "neck", 108.0);
                desk.choice(ui, p::OVERLAP, "notes that overlap", 108.0);
            });
            desk.knobs(
                ui,
                &[
                    (p::FRETS, "frets", Unit::Plain),
                    (p::CAPO, "capo", Unit::Plain),
                    (p::SLIDE, "slide", Unit::Seconds),
                ],
            );
        });
        desk.dim = false;
        desk.section(ui, "Vibrato", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    (p::VIBRATO, "depth", Unit::Cents),
                    (p::VIBRATO_RATE, "rate", Unit::Hz),
                    (p::VIBRATO_WAIT, "after", Unit::Seconds),
                    (p::VIBRATO_GROW, "grows", Unit::Seconds),
                    (p::VIBRATO_MOST, "by hand", Unit::Cents),
                ],
            );
            desk.choice(ui, p::VIBRATO_WAY, "goes", 78.0);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Who listens to what", |desk, ui| {
            ui.vertical(|ui| {
                way(desk, ui, v);
                desk.choice(ui, p::STROKE, "strokes", 96.0);
            });
            ui.vertical(|ui| {
                desk.choice(ui, p::WHEEL, "wheel", 110.0);
                desk.choice(ui, p::PRESSURE, "pressure", 110.0);
            });
            desk.knobs(
                ui,
                &[
                    (p::BEND_RANGE, "bend range", Unit::Semis),
                    (p::DYNAMICS, "velocity", Unit::Share),
                    (p::TOUCH, "brighter", Unit::Share),
                    (p::HUMAN, "uneven", Unit::Share),
                    (p::STRUM, "strum", Unit::Ms),
                    (p::SWITCH_FROM, "keys from", Unit::Plain),
                ],
            );
            desk.switch(ui, p::SWITCHES, "Key switches");
        });
    });
    ui.horizontal_top(|ui| {
        desk.dim = !neck || v.get(p::OVERLAP) < 0.5;
        desk.section(ui, "A line or a chord", |desk, ui| {
            let reach = (p::SLUR_REACH, "slur reach", Unit::Semis);
            desk.knobs(ui, &[TOGETHER, SLUR_BELOW, reach]);
        });
        desk.dim = neck;
        desk.section(ui, "Pedals", |desk, ui| {
            desk.choice(ui, p::PEDALLING, "right pedal", 118.0);
            desk.knobs(ui, &[PEDAL_NOISE]);
        });
        desk.dim = false;
    });
}

/// Who they are, under the picture of them.
fn players(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let several = v.get(p::PLAYERS) > 1.0;
    let more = several || v.get(p::EACH) > 1.0;
    ui.horizontal_top(|ui| {
        desk.section(ui, "How many", |desk, ui| {
            let each = (p::EACH, "heard as", Unit::Plain);
            desk.knobs(ui, &[(p::PLAYERS, "players", Unit::Plain), each]);
        });
        desk.dim = !several;
        desk.section(ui, "What they play", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::KIND, "they are", 138.0);
                desk.choice(ui, p::DIVIDE, "of a chord", 138.0);
            });
        });
        desk.dim = !more;
        desk.section(ui, "Who", |desk, ui| {
            let unlike = (p::UNLIKE, "unlike", Unit::Share);
            desk.knobs(ui, &[(p::WHO, "which", Unit::Plain), unlike]);
        });
        desk.dim = false;
    });
    ui.horizontal_top(|ui| {
        desk.dim = !more;
        desk.section(ui, "Together", |desk, ui| {
            let loose = (p::LOOSE, "loose", Unit::Share);
            desk.knobs(ui, &[loose, (p::APART, "out of tune", Unit::Cents)]);
        });
        desk.section(ui, "Where they sit", |desk, ui| {
            desk.choice(ui, p::SEATING, "seating", 112.0);
            let deep = (p::DEPTH, "front to back", Unit::Share);
            desk.knobs(ui, &[(p::WIDTH, "width", Unit::Share), deep]);
        });
        desk.dim = false;
        desk.section(ui, "Out", |desk, ui| desk.knobs(ui, &[VOLUME]));
    });
}

fn body(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    ui.horizontal_top(|ui| {
        desk.section(ui, "Body", |desk, ui| {
            desk.choice(ui, p::BODY, "body", 140.0);
            desk.choice(ui, p::TOP, "top", 150.0);
            desk.knobs(
                ui,
                &[
                    (p::BODY_AMOUNT, "amount", Unit::Share),
                    (p::BODY_SIZE, "size", Unit::Share),
                    (p::BODY_RING, "ring", Unit::Share),
                    (p::TILT, "highs", Unit::Db),
                    (p::MUTE, "mute", Unit::Share),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Electric", |desk, ui| {
            desk.choice(ui, p::PICKUP, "pickup", 124.0);
            desk.dim = v.get(p::PICKUP) < 0.5;
            desk.knobs(
                ui,
                &[
                    (p::PICKUP_1, "1 at", Unit::Share),
                    (p::PICKUP_2, "2 at", Unit::Share),
                    (p::PICKUP_MIX, "1 or 2", Unit::Share),
                    (p::TONE, "tone", Unit::Share),
                ],
            );
            desk.dim = false;
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Room", |desk, ui| {
            desk.choice(ui, p::ROOM, "room", 96.0);
            desk.dim = v.get(p::ROOM) < 0.5;
            desk.knobs(
                ui,
                &[
                    (p::ROOM_AMOUNT, "amount", Unit::Share),
                    (p::ROOM_RING, "rings", Unit::Share),
                    (p::ROOM_FAR, "far off", Unit::Share),
                ],
            );
            desk.dim = false;
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Out", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    VOLUME,
                    (p::PAN, "pan", Unit::Side),
                    (p::WIDTH, "width", Unit::Share),
                    (p::TUNE, "tune", Unit::Cents),
                    (p::TRANSPOSE, "transpose", Unit::Semis),
                    (p::BALANCE, "louder up", Unit::Db),
                ],
            );
        });
    });
}

/// The colour of it.
fn accent() -> egui::Color32 {
    super::accent(BuiltinId::Strings)
}
