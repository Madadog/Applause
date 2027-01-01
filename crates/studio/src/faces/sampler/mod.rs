//! **The sampler's window**: the recording, large, and what is done to it.
//!
//! What is over the knobs is the map shown one of four ways, which the project
//! remembers ([`Shown`]):
//!
//! | | |
//! |---|---|
//! | Simple | one recording, its beginning and end and its loop ([`wave`]) |
//! | Zones | the keys and the velocities, and the zones over them ([`zones`]) |
//! | Pads | sixteen at a time ([`pads`]) |
//! | Slices | one recording and where it is cut ([`slices`]) |
//!
//! They are ways of looking and nothing else: the same map is behind all of
//! them, so turning from one to another and back changes nothing. A new sampler
//! is shown as the first, and one with several recordings cannot be.
//!
//! Under it is what is set ([`pages`]): of what is picked, of its group, or of
//! the sound of all of it. One recording by itself is a single page, with what
//! there is to it in the row over its picture. The window is as high whichever
//! page is open, and what a page leaves is the picture's.
//!
//! What moves what is as in the synthesisers: a chip is dragged on to a knob
//! ([`super::wires`]).
//!
//! Recordings come in by being let go over the window, or by the buttons, whose
//! prompts are the file browser's; both are the actions' own request, so the
//! same thing happens to them (`applause_session::samples`).

mod book;
mod dial;
mod pads;
mod pages;
mod pictures;
mod slices;
mod wave;
mod zones;

use std::sync::Arc;

use applause_edit::action::Request;
use applause_model::clip::AudioSource;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand};
use applause_session::sampler::board::board;
use applause_session::sampler::made;
use applause_session::sampler::map::{Map, Shown, Zone};
use applause_session::sampler::matrix::{Dest, Source};
use applause_session::sampler::params::{param as p, Values};
use applause_session::sampler::play;
use applause_session::sampler::presets::FAMILIES;
use applause_session::sampler::synth::watch as told;
use applause_session::samples::Place;
use applause_session::{Recording, TakesState};
use egui::{
    pos2, vec2, Align, Align2, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
};

use super::controls::{small, NAME};
use super::desk::Desk;
use super::places::GAP;
use super::signal::{Heard, Live};
use super::wires::{self, Wires};
use super::{plot, spectra, Head};
use crate::intent::{Intent, Preset};
use crate::sidebar::FileKind;
use crate::{banks, drops, theme};

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const INNER: f32 = WIDTH - 16.0;
/// The row over the picture.
const TOP: f32 = 20.0;
/// The picture where everything else is on the page too, and under the map of
/// zones the recording of the one that is picked.
const PICTURE: f32 = 176.0;
const SMALL_WAVE: f32 = 84.0;
/// What every page has under the row at the top.
const BODY: f32 = PICTURE + SOUND + 3.0 * GAP + 2.0 * wires::ROW;
const SOUND: f32 = pages::SHAPED + pages::PLAYED + GAP + pages::TIMED;

/// What has a chip at the bottom: what is not set anywhere, but played, and what
/// is heard of it.
const HANDS: [usize; 8] = [
    Source::Velocity as usize,
    Source::Key as usize,
    Source::Wheel as usize,
    Source::Pressure as usize,
    Source::Random as usize,
    Source::Note as usize,
    Source::Sound as usize,
    Source::Filtered as usize,
];
/// How wide each of those is.
const CHIP: f32 = 50.0;

pub const HEAD: Option<Head> = Some(head);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    /// What is picked in the picture.
    Zone,
    Group,
    #[default]
    Sound,
}

/// What the window remembers while the project is open.
pub struct State {
    pub page: Page,
    /// The zones that are picked, by their own numbers.
    pub picked: Vec<u16>,
    /// What the sampler's own recordings are kept in, for a picture of them.
    pub(super) works: Option<Arc<dyn TakesState>>,
    book: book::Book,
    seen: wave::Seen,
    view: wave::View,
    grab: Option<zones::Grab>,
    hits: Option<slices::Hits>,
    sensitivity: f32,
    bank: usize,
    /// Which tab is open of what moves by itself: the two envelopes, and then
    /// the LFOs.
    pub mover: usize,
    /// The slot of the wire the pointer is on the tag of.
    lit: Option<u32>,
    top: spectra::Top,
    /// Where the pads were drawn, the map, and all of it.
    pads: Rect,
    field: Rect,
    face: Rect,
}

impl Default for State {
    fn default() -> Self {
        Self {
            page: Page::default(),
            picked: Vec::new(),
            works: None,
            book: book::Book::default(),
            seen: wave::Seen::default(),
            view: wave::View::default(),
            grab: None,
            hits: None,
            sensitivity: 0.5,
            bank: pads::first(),
            mover: 0,
            lit: None,
            top: spectra::Top::default(),
            pads: Rect::NOTHING,
            field: Rect::NOTHING,
            face: Rect::NOTHING,
        }
    }
}

impl State {
    fn desk(&self) -> Option<&play::Desk> {
        self.works.as_ref()?.any()?.downcast_ref()
    }

    fn recording(&self, n: u16) -> Option<Arc<dyn Recording>> {
        self.desk()?.sound(n)
    }

    /// Whether a recording was found, as far as is known.
    fn is_there(&self, n: u16) -> bool {
        self.desk().is_none_or(|d| d.sound(n).is_some())
    }

    /// The zone whose settings are shown: the first that is picked, or the only
    /// one there is.
    pub fn zone(&self) -> Option<&Zone> {
        let map = &self.book.map;
        let picked = self.picked.first().and_then(|id| map.zone(*id));
        let only = map.zones.len() == 1 || map.shown == Shown::Simple;
        picked.or(map.zones.first().filter(|_| only))
    }

    /// Do something to each zone that is picked.
    fn each(&self, map: &mut Map, mut change: impl FnMut(&mut Zone)) {
        let shown = self.zone().map(|z| z.id);
        for z in &mut map.zones {
            if self.picked.contains(&z.id) || shown == Some(z.id) {
                change(z);
            }
        }
    }

    /// The recordings that were not found, by name.
    fn missing(&self) -> Vec<&str> {
        let all = self.book.map.sounds.iter().enumerate();
        all.filter(|(n, _)| !self.is_there(*n as u16))
            .map(|(_, i)| i.name.as_str())
            .collect()
    }
}

/// A note that is sounding.
struct Sounding {
    zone: u16,
    /// How far through its recording, 0 to 1.
    at: f32,
    loud: f32,
}

fn heads(row: &[f32]) -> impl Iterator<Item = Sounding> + '_ {
    let all = row[told::HEADS_AT..told::SOURCES].chunks_exact(4);
    all.filter(|h| h[0] >= 0.0).map(|h| Sounding {
        zone: h[0] as u16,
        at: h[1],
        loud: h[2],
    })
}

/// The keys that are down or sounding, the lowest the lowest bit.
fn keys(row: Option<&[f32]>) -> u128 {
    let Some(row) = row else { return 0 };
    let parts = row[told::KEYS..told::CUTOFF].iter().enumerate();
    parts.fold(0, |all, (n, part)| all | (*part as u128) << (24 * n))
}

/// What a key is called.
fn said(key: u8) -> String {
    pads::name(key)
}

/// The row over it all: from the right the ways to look at it, and from the left
/// which sound it is, the one before and the one after.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.sampler;
    state.book.follow(desk);
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    let map = state.book.map.clone();
    for (shown, name) in Shown::ALL.iter().zip(Shown::NAMES).rev() {
        let on = map.shown == *shown;
        // One recording is all there is room for in it.
        desk.dim = *shown == Shown::Simple && !on && state.book.own && !map.is_simple();
        let id = desk.id_of(("shown", name));
        let why = match desk.dim {
            true => "There is more than one zone",
            false => "",
        };
        let resp = desk.press(ui, id, name, &format!("{name} view"), on);
        let resp = match why {
            "" => resp,
            why => resp.on_hover_text(why),
        };
        if resp.clicked() && !on {
            let map = state.book.shown(*shown);
            book::put(desk, &map);
            state.page = match shown {
                Shown::Zones | Shown::Pads | Shown::Slices => Page::Zone,
                Shown::Simple => Page::Sound,
            };
        }
        desk.dim = false;
    }
    let own = state.book.own && !map.zones.is_empty();
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        sounds(desk, ui);
        if own {
            ui.add_space(6.0);
            similar(desk, ui);
        }
    });
}

/// To the sounds in the browser that are most like the one that is picked.
fn similar(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let said = "Find the sounds most like the one that is picked, and try them in its place";
    let id = desk.id_of("similar");
    let resp = desk.press(ui, id, "Similar…", said, false).on_hover_text(said);
    if resp.clicked() {
        act(desk, "clip.sounds-like-this");
    }
}

/// The presets: the one before, the one after, and all of them in a list.
fn sounds(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let all = applause_session::shelf::presets(BuiltinId::Sampler);
    let count = all.len();
    let mut v = Values::default();
    for info in desk.ins.params {
        v.set(info.id, desk.value(info.id));
    }
    let is = |sets: &[(u32, f32)]| {
        let mut of = Values::default();
        sets.iter().for_each(|(id, v)| {
            of.set(*id, *v);
        });
        of == v
    };
    let now = all.iter().position(|preset| is(&preset.sets));
    let mut to = None;
    let last = desk.id_of("last");
    if desk.press(ui, last, "<", "Last sound", false).clicked() {
        to = Some(now.map_or(count - 1, |n| (n + count - 1) % count));
    }
    let said = now.map_or("Its own", |n| all[n].name);
    let list = egui::ComboBox::from_id_salt(desk.id_of("sound"))
        .selected_text(RichText::new(said).size(NAME + 0.5))
        .width(180.0)
        .height(460.0)
        .show_ui(ui, |ui| {
            let names: Vec<_> = all.iter().map(|p| (p.family, p.name)).collect();
            to = super::families::pick(ui, 16, &FAMILIES, &names, now).or(to);
        });
    super::retro::named(&list.response, "Which sound", said);
    let next = desk.id_of("next");
    if desk.press(ui, next, ">", "Next sound", false).clicked() {
        to = Some(now.map_or(0, |n| (n + 1) % count));
    }
    if let Some(n) = to {
        let name = all[n].name.into();
        let load = Preset::Load(desk.instance.id, name);
        desk.out.push(Intent::Preset(load));
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.sampler;
    desk.many = true;
    state.book.follow(desk);
    let map = state.book.map.clone();
    state.picked.retain(|id| map.zone(*id).is_some());
    spectra::listen(live, heard, 0.12);
    live.settles = 8;
    state.top.follow(live);
    let row = live.told.last().filter(|r| r.len() == told::WIDTH);
    let now = row.filter(|r| r[told::VOICES] > 0.0).map(<[f32]>::to_vec);
    let now = now.as_deref();
    let simple = map.shown == Shown::Simple;
    if let Some(head) = now.and_then(|r| heads(r).next()) {
        // Of several shown as one, the one that is heard.
        if simple && map.zones.len() > 1 {
            state.picked = vec![head.zone];
        }
    }
    let drop = dropped(ui, state);
    let wires = wired(desk, now, state.lit);
    let page = match state.page {
        Page::Zone | Page::Group if simple => Page::Sound,
        page => page,
    };
    let all = ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(INNER);
        over_it(desk, ui, state, page);
        let mut block = |high: f32| ui.allocate_exact_size(vec2(INNER, high), Sense::hover()).0;
        if page == Page::Sound {
            let (high, low) = (block(PICTURE), block(SOUND + GAP));
            picture(desk, ui, high, live, state, now);
            pages::sound(desk, ui, low, live, now, state, &wires);
            state.lit = wires.strip_beside(desk, ui, INNER, (&HANDS, CHIP), 2..=2);
            return;
        }
        let (high, low) = (block(BODY - GAP - pages::PICKED), block(pages::PICKED));
        picture(desk, ui, high, live, state, now);
        match page {
            Page::Group => pages::group(desk, ui, low, state),
            _ => pages::zone(desk, ui, low, state),
        }
    });
    state.face = all.response.rect;
    if let Some(over) = drop {
        landing(desk, ui, state, over);
    }
}

/// The slots, the knob that is a wire of its own, and where everything is that
/// is in one.
fn wired(desk: &Desk<'_, '_>, now: Option<&[f32]>, lit: Option<u32>) -> Wires<'static> {
    let mut at: Vec<_> = now.map_or(Vec::new(), |r| {
        r[told::SOURCES..].iter().map(|v| Some(*v)).collect()
    });
    // What goes at the speed of sound is on average nowhere.
    if let Some(all) = at.get_mut(Source::Sound as usize..) {
        all.fill(Some(0.0));
    }
    let mut wires = Wires::read(desk, board(), at, lit);
    let (from, to) = (Source::Envelope as usize, Dest::Cutoff as usize);
    wires.own(from, to, desk.value(p::ENV_CUTOFF));
    wires
}

/// The map, shown one of the four ways.
fn picture(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &mut Live,
    state: &mut State,
    now: Option<&[f32]>,
) {
    let map = state.book.map.clone();
    match map.shown {
        Shown::Simple => match state.zone().cloned() {
            Some(zone) => one(desk, ui, rect, state, &zone, now),
            None => nothing(desk, ui, rect),
        },
        Shown::Zones => {
            let mut field = rect;
            // With room to spare, the recording of the one that is picked too.
            if rect.height() > PICTURE + SMALL_WAVE {
                field.max.y -= SMALL_WAVE + GAP;
                let wave = rect.with_min_y(field.max.y + GAP);
                match state.zone().cloned() {
                    Some(zone) => one(desk, ui, wave, state, &zone, now),
                    None => empty(ui, wave, "Pick a zone to see its recording"),
                }
            }
            state.field = field;
            zones::show(desk, ui, field, live, state, now);
        }
        Shown::Pads => pads::show(desk, ui, rect, state, now),
        Shown::Slices => slices::show(desk, ui, rect, state, now),
    }
}

/// One zone's recording, with its marks.
fn one(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    rect: Rect,
    state: &mut State,
    zone: &Zone,
    now: Option<&[f32]>,
) {
    let id = desk.id_of("wave");
    let picture = wave::draw(desk, ui, rect, state, zone, id);
    if picture.sound.is_some() {
        wave::marks(desk, ui, state, &picture, zone);
    }
    wave::heads(ui, &picture.axis, now, |z| z == zone.id);
    let back = if zone.back { ", backwards" } else { "" };
    wave::title(ui, &picture, &format!(", root {}{back}", said(zone.root)));
    plot::rim(&ui.painter_at(rect), rect);
}

/// A well with nothing in it but what to do about that.
fn empty(ui: &Ui, rect: Rect, text: &str) {
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    let font = FontId::proportional(13.0);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        theme::text_dim(),
    );
    plot::rim(&p, rect);
}

/// What a sampler that has nothing to play shows: that a sound can be dropped
/// there, and the ones that are built in.
fn nothing(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect) {
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    let middle = rect.center() - vec2(0.0, 26.0);
    let font = FontId::proportional(18.0);
    p.text(
        middle,
        Align2::CENTER_CENTER,
        "Drop a sound here",
        font,
        theme::text(),
    );
    let more = "one recording, several, a folder of them, an .sfz or a SoundFont";
    small(
        &p,
        middle + vec2(0.0, 20.0),
        Align2::CENTER_CENTER,
        more,
        theme::text_dim(),
    );
    small(
        &p,
        middle + vec2(0.0, 50.0),
        Align2::CENTER_CENTER,
        "or play one that is built in",
        theme::text_dim(),
    );
    plot::rim(&p, rect);
    let names = &made::NAMES[1..];
    let wide: f32 = names
        .iter()
        .map(|n| {
            ui.fonts_mut(|f| {
                f.layout_no_wrap(n.to_string(), FontId::proportional(10.5), theme::text())
                    .size()
                    .x
            }) + 20.0
        })
        .sum();
    let row = Rect::from_center_size(middle + vec2(0.0, 72.0), vec2(wide, 20.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(row));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (n, name) in names.iter().enumerate() {
            let id = desk.id_of(("made", n));
            if desk
                .press(ui, id, name, &format!("Play {name}"), false)
                .clicked()
            {
                desk.set(&[(p::SOUND, n as f32 + 1.0)]);
            }
        }
    });
}

/// The row over the picture: which page, or of one recording by itself what
/// there is to that; what has gone wrong; and how a recording is brought in.
fn over_it(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, page: Page) {
    let (rect, _) = ui.allocate_exact_size(vec2(INNER, TOP), Sense::hover());
    let shown = state.book.map.shown;
    super::places::row(ui, rect, Align::Min, |ui| {
        let first = match shown {
            Shown::Simple => None,
            Shown::Zones => Some("Zone"),
            Shown::Pads => Some("Pad"),
            Shown::Slices => Some("Slices"),
        };
        match first {
            None if state.zone().is_some() => pages::one_sample(desk, ui, state),
            None => {}
            Some(first) => {
                for (to, name) in [
                    (Page::Zone, first),
                    (Page::Group, "Group"),
                    (Page::Sound, "Sound"),
                ] {
                    let id = desk.id_of(("page", name));
                    let long = format!("{name} page");
                    if desk.press(ui, id, name, &long, page == to).clicked() {
                        state.page = to;
                    }
                }
            }
        }
        if shown == Shown::Zones && page != Page::Sound {
            ui.add_space(10.0);
            zones::buttons(desk, ui, state);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            files(desk, ui, state);
            let gone = state.missing();
            if !gone.is_empty() && first.is_some() {
                let some = gone[..gone.len().min(3)].join(", ");
                let more = match gone.len() {
                    0..=3 => String::new(),
                    n => format!(" and {} more", n - 3),
                };
                let text = format!("Not found: {some}{more}");
                let said = RichText::new(&text).size(NAME + 0.5).color(theme::meter_hot());
                let label = egui::Label::new(said).truncate();
                ui.add(label).on_hover_text(format!(
                    "{text}. The rest plays. Put the files back, or point the project at them, and they sound again"
                ));
            }
        });
    });
}

fn files(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let all = [
        (
            "Instrument…",
            "Play a whole instrument: an .sfz, or one out of a SoundFont (.sf2, .sf3)",
            "plugin.import-sfz",
        ),
        (
            "Folder…",
            "Play a folder of recordings, each on the keys its name says",
            "plugin.sampler-folder",
        ),
        (
            "Add…",
            "Put another recording beside what there is",
            "plugin.sampler-add",
        ),
        (
            "Open…",
            "Play a recording of your own",
            "plugin.sampler-open",
        ),
    ];
    for (text, said, action) in all {
        if action == "plugin.sampler-add" && !state.book.own {
            continue;
        }
        let id = desk.id_of(action);
        let resp = desk.press(ui, id, text, said, false).on_hover_text(said);
        if resp.clicked() {
            act(desk, action);
        }
    }
}

/// Do an action of the app's, aimed at this track.
fn act(desk: &mut Desk<'_, '_>, id: &str) {
    let mut sel = applause_edit::Selection::new();
    sel.select_track(desk.track);
    let select = applause_edit::action::Edit::Selection(sel);
    desk.out.push(Intent::cursor(select));
    desk.out.push(Intent::act(id));
}

/// `map` without the recordings that nothing plays any longer, and the ones that
/// are left.
fn let_go(desk: &Desk<'_, '_>, mut map: Map) -> (Map, Vec<AudioSource>) {
    let stay = map.tidy();
    let had = &desk.instance.sounds;
    let sounds = stay.iter().filter_map(|n| had.get(*n).cloned()).collect();
    (map, sounds)
}

/// Put a map there with other recordings.
fn replace(desk: &mut Desk<'_, '_>, map: Map, sounds: Vec<AudioSource>) {
    let patch = Patch {
        params: desk.instance.params.clone(),
        state: Some(map.to_bytes().into()),
        sounds,
    };
    let put = PluginCommand::SetPatch {
        track: desk.track,
        slot: desk.slot,
        patch,
    };
    desk.out.push(Intent::Command(vec![put.into()]));
}

/// Files over the window, or let go on it.
fn dropped(ui: &Ui, state: &State) -> Option<drops::Over> {
    state
        .face
        .is_positive()
        .then(|| drops::target(ui, state.face, &banks::is_for_a_sampler))
        .flatten()
}

/// Say what letting them go would do, or do it.
fn landing(desk: &mut Desk<'_, '_>, ui: &Ui, state: &mut State, over: drops::Over) {
    let map = &state.book.map;
    let is = |kinds: &[FileKind]| {
        let mut all = over.paths.iter().filter_map(|p| FileKind::of(p));
        all.any(|k| kinds.contains(&k))
    };
    let whole = is(&[FileKind::Sfz, FileKind::Instrument]);
    let bank = is(&[FileKind::SoundFont]);
    let key = match map.shown {
        _ if whole => None,
        Shown::Pads => pads::key_at(state, over.at),
        Shown::Zones => zones::key_at(state.field, over.at),
        _ => None,
    };
    let beside = state.book.own && matches!(map.shown, Shown::Zones | Shown::Pads) && !whole;
    let (place, text) = match key {
        Some(key) => (Place::Keys(key), format!("Put it on {}", said(key))),
        None if beside => (Place::Beside, "Put it beside what there is".into()),
        None => (Place::Anew, "Play this".into()),
    };
    // Where it goes is for what will be chosen of it, if that is a recording.
    let text = match bank {
        true => "Choose what to play from it".into(),
        false => text,
    };
    if over.dropped {
        state.picked.clear();
        desk.out.push(Intent::Ask(Request::Sample {
            track: desk.track,
            paths: over.paths,
            place,
        }));
        return;
    }
    let p = ui.painter();
    let line = Stroke::new(2.0, desk.accent);
    p.rect(
        state.face,
        5.0,
        desk.accent.gamma_multiply(0.08),
        line,
        StrokeKind::Inside,
    );
    let at = pos2(over.at.x, over.at.y - 18.0);
    let galley = p.layout_no_wrap(text, FontId::proportional(13.0), theme::text());
    let under = Rect::from_center_size(at, galley.size() + vec2(14.0, 8.0));
    let under = under.translate(vec2(
        (state.face.min.x - under.min.x).max(0.0) - (under.max.x - state.face.max.x).max(0.0),
        (state.face.min.y - under.min.y).max(0.0),
    ));
    p.rect(
        under,
        4.0,
        theme::slot(),
        Stroke::new(1.0, desk.accent),
        StrokeKind::Inside,
    );
    p.galley(under.min + vec2(7.0, 4.0), galley, theme::text());
}
