//! **The winds' window**: the tube itself, with the air seen to stand in it, and
//! the few knobs most worth turning. Everything else is a page further on.
//!
//! | page | |
//! |---|---|
//! | Play | the tube ([`picture`]), or everybody if they are of several kinds, the ways of playing ([`keys`]), and under them what matters most |
//! | Mouth | what it is blown with and how, how a note begins and ends, and the vibrato |
//! | Tube | the column of air, what makes it shorter, the bell and what is in it |
//! | Hands | how notes follow each other, and who listens to what |
//! | Players | how many of them there are, who sits where ([`people`]) and how far they are from being one |
//! | Room | where it is heard, and how loud |
//!
//! What it has in common with the strings' window is shared with it.

pub mod keys;
pub mod picture;

use std::sync::LazyLock;

use applause_model::plugin::BuiltinId;
use applause_session::winds::instruments::{FAMILIES, INSTRUMENTS};
use applause_session::winds::params::{param as p, Values};
use applause_session::winds::seats;
use applause_session::winds::tube::{Blown, Bore};
use applause_session::winds::ways::{kinds, Kinds, WAYS};
use egui::{vec2, Ui};

use super::desk::{Desk, Unit};
use super::people::{self, Plays};
use super::shelf::{Set, Shelf};
use super::signal::{Heard, Live};

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Play,
    Mouth,
    Tube,
    Hands,
    Players,
    Room,
}

/// The pages, and what they are called.
pub const PAGES: [(Page, &str); 6] = [
    (Page::Play, "Play"),
    (Page::Mouth, "Mouth"),
    (Page::Tube, "Tube"),
    (Page::Hands, "Hands"),
    (Page::Players, "Players"),
    (Page::Room, "Room"),
];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    pub moving: picture::Moving,
}

/// What each instrument sets, by name: worked out once, because each is written
/// as what it has that another has not.
pub static SETS: LazyLock<Vec<Set>> =
    LazyLock::new(|| INSTRUMENTS.iter().map(|i| (i.name, i.params())).collect());

static SHELF: LazyLock<Shelf> = LazyLock::new(|| Shelf {
    families: FAMILIES,
    all: INSTRUMENTS.iter().map(|i| (i.family, i.name)).collect(),
    stands: SETS
        .iter()
        .map(|(_, sets)| {
            let v = Values::of(sets);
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

/// All of it as it stands.
fn values(desk: &Desk<'_, '_>) -> Values {
    let mut v = Values::default();
    for info in desk.ins.params {
        v.set(info.id, desk.value(info.id));
    }
    v
}

/// The row over the pages: from the right, the pages, and from the left which
/// instrument it is, the one before and the one after.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.winds;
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

/// Whether they are not all of one kind.
fn mixed(v: &Values) -> bool {
    v.get(p::KIND) > 0.5 && v.get(p::PLAYERS) > 1.0
}

/// The page that is turned to.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.winds;
    let v = values(desk);
    live.settles = 30;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDTH - 16.0);
        state.moving.follow(live, &v, ui.input(|i| i.time));
        keys::tell(desk, ui, &v, &state.moving);
        match state.page {
            Page::Play => {
                match mixed(&v) {
                    true => everybody(ui, &v, &state.moving),
                    false => picture::show(desk, ui, &v, &state.moving),
                }
                keys::show(ui, &v, &state.moving);
                keys::ways(desk, ui, &v, &state.moving);
                play(desk, ui, &v);
            }
            Page::Mouth => mouth(desk, ui, &v),
            Page::Tube => tube(desk, ui, &v),
            Page::Hands => hands(desk, ui, &v),
            Page::Players => {
                everybody(ui, &v, &state.moving);
                players(desk, ui, &v);
            }
            Page::Room => room(desk, ui, &v),
        }
    });
}

/// Who sits where, and what they play.
fn everybody(ui: &mut Ui, v: &Values, moving: &picture::Moving) {
    let one = |s: &picture::Blowing| Plays {
        who: s.who,
        pitch: s.pitch,
        loud: s.loud,
    };
    let on: Vec<Plays> = moving.on.iter().map(one).collect();
    people::show(ui, WIDTH - 16.0, &seats(v), &on, accent());
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui, knobs: &[Knob]) {
    for (id, name, unit) in knobs {
        desk.knob(ui, *id, name, *unit);
    }
}

const BLOWS: Knob = (p::BLOWS, "harder", Unit::Share);
const AIR: Knob = (p::AIR, "breath", Unit::Share);
const HISS: Knob = (p::HISS, "hiss", Unit::Share);
const ATTACK: Knob = (p::ATTACK, "speaks in", Unit::Ms);
const TONGUE: Knob = (p::TONGUE, "tongue", Unit::Share);
const RELEASE: Knob = (p::RELEASE, "ends in", Unit::Ms);
const RATE: Knob = (p::VIBRATO_RATE, "rate", Unit::Hz);
const BRASSY: Knob = (p::BRASSY, "blare", Unit::Share);
const SLUR: Knob = (p::SLUR, "slur", Unit::Ms);
const CLICKS: Knob = (p::CLICKS, "key noise", Unit::Share);
const TONE: Knob = (p::TONE, "tone", Unit::Side);
const HAND: Knob = (p::HAND, "hand open", Unit::Share);
const GROWL: Knob = (p::GROWL, "growl", Unit::Share);
const FLUTTER: Knob = (p::FLUTTER, "flutter", Unit::Share);
const SUBTONE: Knob = (p::SUBTONE, "subtone", Unit::Share);
const TOUCH: Knob = (p::TOUCH, "brighter", Unit::Share);
const DYNAMICS: Knob = (p::DYNAMICS, "velocity", Unit::Share);
const VOLUME: Knob = (p::VOLUME, "volume", Unit::Db);
const TOGETHER: Knob = (p::TOGETHER, "chord within", Unit::Ms);
const PLAYERS: Knob = (p::PLAYERS, "players", Unit::Plain);
const APART: Knob = (p::APART, "out of tune", Unit::Cents);
const ROOM_AMOUNT: Knob = (p::ROOM_AMOUNT, "amount", Unit::Share);

/// The way it is played, of the ways this instrument has: nobody puts a mute in
/// a flute.
fn way(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let kinds = kinds(v);
    let can = |n: f32| WAYS.get(n as usize).is_some_and(|w| w.kinds.meets(kinds));
    desk.choice_among(ui, p::WAY, "way", 96.0, &can);
}

/// Whether a mute has a bell to go into, and whether it is one for a hand.
fn muted(v: &Values) -> (bool, bool) {
    let bell = kinds(v).meets(Kinds::BELL);
    (bell, bell && matches!(v.get(p::MUTE) as u32, 4 | 6))
}

/// What is in the bell, and the hand over it.
fn mute(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let (bell, hand) = muted(v);
    let was = desk.dim;
    desk.dim = was || !bell;
    desk.choice(ui, p::MUTE, "mute", 132.0);
    desk.dim = was || !hand;
    knobs(desk, ui, &[HAND]);
    desk.dim = was;
}

/// What matters of it, under the picture.
fn play(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Played", |desk, ui| {
            ui.vertical(|ui| {
                way(desk, ui, v);
                desk.choice(ui, p::OVERLAP, "notes that overlap", 118.0);
            });
            knobs(desk, ui, &[DYNAMICS, TOUCH]);
        });
        desk.section(ui, "Mouth", |desk, ui| {
            knobs(desk, ui, &[BLOWS, AIR, HISS, ATTACK, TONGUE]);
        });
        desk.section(ui, "Vibrato", |desk, ui| {
            knobs(desk, ui, &[(p::VIBRATO, "depth", Unit::Cents), RATE]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Tube", |desk, ui| knobs(desk, ui, &[SLUR, CLICKS]));
        desk.section(ui, "Bell", |desk, ui| {
            // What a tube with no bell has no use for is on the Tube page.
            match muted(v).0 {
                true => {
                    mute(desk, ui, v);
                    knobs(desk, ui, &[BRASSY, TONE]);
                }
                false => {
                    let reed = v.blown() == Blown::Reed;
                    knobs(desk, ui, if reed { &[GROWL, SUBTONE] } else { &[FLUTTER] });
                    knobs(desk, ui, &[TONE]);
                }
            }
        });
        desk.section(ui, "Players", |desk, ui| {
            knobs(desk, ui, &[PLAYERS]);
            desk.dim = v.get(p::PLAYERS) < 1.5;
            knobs(desk, ui, &[APART]);
            desk.dim = false;
        });
        desk.section(ui, "Out", |desk, ui| {
            knobs(desk, ui, &[VOLUME]);
        });
    });
}

fn mouth(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    let blown = v.blown();
    ui.horizontal_top(|ui| {
        desk.section(ui, "Blown", |desk, ui| {
            desk.choice(ui, p::BLOWN, "with", 128.0);
            knobs(desk, ui, &[BLOWS, (p::OPENING, "open", Unit::Share)]);
            desk.dim = blown != Blown::Reed;
            knobs(desk, ui, &[(p::STIFF, "reed sings", Unit::Hz)]);
            desk.dim = blown != Blown::Edge;
            knobs(desk, ui, &[(p::EDGE, "past the edge", Unit::Share)]);
            desk.dim = false;
            knobs(desk, ui, &[(p::HOLD, "held", Unit::Share)]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Breath", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::AIR, "in the note", Unit::Share),
                    (p::HISS, "beside it", Unit::Share),
                ],
            );
        });
        desk.section(ui, "How a note begins and ends", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    ATTACK,
                    TONGUE,
                    (p::CHIFF, "chiff", Unit::Share),
                    (p::BELOW, "from below", Unit::Cents),
                    RELEASE,
                    (p::SHARP, "sharp loud", Unit::Cents),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Vibrato", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::VIBRATO, "of the pitch", Unit::Cents),
                    (p::VIBRATO_LOUD, "of the breath", Unit::Span),
                    RATE,
                    (p::VIBRATO_WAIT, "after", Unit::Seconds),
                    (p::VIBRATO_GROW, "grows", Unit::Seconds),
                ],
            );
        });
        desk.section(ui, "Always", |desk, ui| {
            knobs(desk, ui, &[FLUTTER]);
            desk.dim = blown == Blown::Edge;
            knobs(desk, ui, &[GROWL]);
            desk.dim = blown != Blown::Reed;
            knobs(desk, ui, &[SUBTONE]);
            desk.dim = false;
        });
    });
}

fn tube(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    ui.horizontal_top(|ui| {
        desk.section(ui, "The column of air", |desk, ui| {
            desk.choice(ui, p::BORE, "tube", 132.0);
            desk.dim = v.bore() != Bore::Cone;
            knobs(desk, ui, &[(p::CONE, "cone sings", Unit::Hz)]);
            desk.dim = false;
            knobs(
                desk,
                ui,
                &[
                    (p::KEEPS, "wave kept", Unit::Share),
                    (p::CUTOFF, "lets out from", Unit::Hz),
                    BRASSY,
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Longer and shorter", |desk, ui| {
            desk.choice(ui, p::MOVES, "with", 96.0);
            knobs(
                desk,
                ui,
                &[
                    (p::TUBE, "all shut", Unit::Key),
                    (p::SPAN, "shorter by", Unit::Semis),
                    SLUR,
                    CLICKS,
                ],
            );
        });
        desk.section(ui, "Keys it has", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::LOWEST, "lowest", Unit::Key),
                    (p::HIGHEST, "highest", Unit::Key),
                    (p::BALANCE, "louder up", Unit::Db),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "What is loud whatever the note", |desk, ui| {
            let names = ["1 at", "1", "2 at", "2", "3 at", "3"];
            for (k, name) in names.into_iter().enumerate() {
                let unit = if k % 2 == 0 { Unit::Hz } else { Unit::Db };
                knobs(desk, ui, &[(p::HILL + k as u32, name, unit)]);
            }
            knobs(desk, ui, &[(p::NARROW, "narrow", Unit::Plain), TONE]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "In the bell", |desk, ui| mute(desk, ui, v));
        desk.section(ui, "Skin", |desk, ui| {
            knobs(desk, ui, &[(p::BUZZ, "buzzes", Unit::Share)]);
        });
    });
}

fn hands(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    ui.horizontal_top(|ui| {
        desk.section(ui, "One note and the next", |desk, ui| {
            desk.choice(ui, p::OVERLAP, "notes that overlap", 128.0);
            // Where everybody has a note of their own a chord needs no telling.
            desk.dim = v.get(p::OVERLAP) > 1.5;
            knobs(desk, ui, &[TOGETHER]);
            desk.dim = false;
            knobs(desk, ui, &[SLUR, (p::SLIDE, "slide", Unit::Seconds)]);
        });
        desk.section(ui, "Ways of playing", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::SHORT, "short is", Unit::Ms),
                    (p::REPEAT, "double tongue", Unit::Hz),
                    (p::TRILL, "trill", Unit::Hz),
                    (p::FALL, "falls by", Unit::Semis),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Who listens to what", |desk, ui| {
            ui.vertical(|ui| {
                way(desk, ui, v);
            });
            ui.vertical(|ui| {
                desk.choice(ui, p::WHEEL, "wheel", 138.0);
                desk.choice(ui, p::PRESSURE, "pressure", 138.0);
            });
            knobs(
                desk,
                ui,
                &[
                    (p::BEND_RANGE, "bend range", Unit::Semis),
                    DYNAMICS,
                    TOUCH,
                    (p::HUMAN, "uneven", Unit::Share),
                    (p::SWITCH_FROM, "keys from", Unit::Key),
                ],
            );
            desk.switch(ui, p::SWITCHES, "Key switches");
        });
    });
}

/// Who they are, under the picture of them.
fn players(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let several = v.get(p::PLAYERS) > 1.0;
    let more = several || v.get(p::EACH) > 1.0;
    ui.horizontal_top(|ui| {
        desk.section(ui, "How many", |desk, ui| {
            knobs(desk, ui, &[PLAYERS, (p::EACH, "heard as", Unit::Plain)]);
        });
        desk.dim = !several;
        desk.section(ui, "What they play", |desk, ui| {
            desk.choice(ui, p::KIND, "they are", 138.0);
        });
        desk.dim = !more;
        desk.section(ui, "Who", |desk, ui| {
            let unlike = (p::UNLIKE, "unlike", Unit::Share);
            knobs(desk, ui, &[(p::WHO, "which", Unit::Plain), unlike]);
        });
        desk.section(ui, "Together", |desk, ui| {
            knobs(desk, ui, &[(p::LOOSE, "loose", Unit::Share), APART]);
        });
        desk.dim = false;
    });
    ui.horizontal_top(|ui| {
        desk.dim = !more;
        desk.section(ui, "Where they sit", |desk, ui| {
            desk.choice(ui, p::SEATING, "seating", 112.0);
            let deep = (p::DEPTH, "front to back", Unit::Share);
            knobs(desk, ui, &[(p::WIDTH, "width", Unit::Share), deep]);
        });
        desk.dim = false;
        desk.section(ui, "Out", |desk, ui| knobs(desk, ui, &[VOLUME]));
    });
}

fn room(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Room", |desk, ui| {
            desk.choice(ui, p::ROOM, "room", 96.0);
            desk.dim = v.get(p::ROOM) < 0.5;
            knobs(
                desk,
                ui,
                &[
                    ROOM_AMOUNT,
                    (p::ROOM_RING, "rings", Unit::Share),
                    (p::ROOM_FAR, "far off", Unit::Share),
                ],
            );
            desk.dim = false;
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Out", |desk, ui| {
            knobs(
                desk,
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
    super::accent(BuiltinId::Winds)
}
