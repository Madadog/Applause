//! **The library in the browser**: every groove, bass line, chord part and
//! whole band there is, to be heard with the song, changed and put in it.
//!
//! What it all is, and how it comes to fit a song, is
//! [`applause_edit::loops`]'s. Here is the list ([`Loops::show`]), drawn by the
//! same [`crate::gallery`] as files are, and what it and the window beside it
//! ([`editor`]) ask for: an [`Ask`], which [`crate::app`] carries out. The
//! user's own versions are in [`mine`].
//!
//! What is listed is found again only when the search or a filter changes, and
//! a picture is made the first time its tile is on screen: five hundred loops
//! cost a frame what fifteen do.

pub mod editor;
pub mod mine;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Id, RichText, Ui};
use serde::{Deserialize, Serialize};

use applause_edit::harmony::Analysis;
use applause_edit::loops::catalogue::{self, Entry};
use applause_edit::loops::sound::Sounds;
use applause_edit::loops::{
    Chair, Changes, Ground, Key, Kind, Mode, PatternNote, PitchClass, Recipe,
};
use applause_session::thumbs::{Mark, Picture, Roll};
use applause_session::{Band, Previewing, Sound};
use applause_time::{MusicalTime, TempoMap};

use crate::app::Seen;
use crate::gallery::{Asked, Cell, Gallery, Look, View};
use crate::intent::Intent;
use crate::shelves::{view_button, Remembered};
use crate::sidebar::{Dragged, Onto};
use crate::theme;
use editor::Editing;
use mine::Mine;

/// Which kind is listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shown {
    #[default]
    All,
    Drums,
    Bass,
    Chords,
    Bands,
    /// The user's own.
    Mine,
}

impl Shown {
    const ALL: [(Shown, &'static str); 6] = [
        (Shown::All, "All"),
        (Shown::Drums, "Drums"),
        (Shown::Bass, "Bass"),
        (Shown::Chords, "Chords"),
        (Shown::Bands, "Bands"),
        (Shown::Mine, "Mine"),
    ];

    fn kind(self) -> Option<Kind> {
        match self {
            Shown::All | Shown::Mine => None,
            Shown::Drums => Some(Kind::Groove),
            Shown::Bass => Some(Kind::Bass),
            Shown::Chords => Some(Kind::Comp),
            Shown::Bands => Some(Kind::Section),
        }
    }
}

/// What this machine remembers about the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub view: View,
    pub shown: Shown,
    /// "Rock", or any.
    pub family: Option<String>,
    pub only_starred: bool,
    /// By id.
    pub starred: BTreeSet<String>,
    pub sounds: Sounds,
    /// What to play over instead of the song's own chords.
    pub over: Option<Changes>,
}

/// What is asked of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Let this one be heard, by id.
    Hear(String),
    /// Open its editor.
    Edit(String),
    /// What is in the editor: let it be heard, or stop.
    HearEdited(bool),
    /// What is in the editor has been changed. `true` while a control is held,
    /// after the first of it: the same step of the history.
    Turned(bool),
    /// The mix has been, which only a preview has.
    Mixed,
    /// Put it in the song.
    Put {
        recipe: Box<Recipe>,
        onto: Onto,
        /// With a track for every drum.
        apart: bool,
    },
    /// Play the song at its tempo, or in its meter.
    Tempo(f64),
    Meter(u8, u8),
    /// The clips the editor is of follow the song's chords again.
    Follow,
    /// Keep what is in the editor under this name.
    Keep(String),
    /// Throw one of the user's own away.
    Discard(String),
}

/// What the id of one of the user's own starts with.
pub const MINE: &str = "mine/";

/// The rows before the library's, which make something rather than being it.
const MAKERS: [&str; 2] = ["make/euclid", "make/style"];

/// One thing in the list.
#[derive(Clone, Copy)]
enum Row {
    Maker(&'static str),
    Entry(&'static Entry),
    Own(usize),
}

/// What a listing was made for.
#[derive(Clone, PartialEq)]
struct Listing {
    search: String,
    shown: Shown,
    family: Option<String>,
    starred: Option<BTreeSet<String>>,
    mine: u64,
}

/// The list's own state, and the editor's. What outlives the window is
/// [`Memory`].
#[derive(Default)]
pub struct Loops {
    pub gallery: Gallery,
    rows: Vec<Row>,
    listed: Option<Listing>,
    pictures: HashMap<String, Arc<Picture>>,
    pub mine: Mine,
    pub editing: Option<Editing>,
    /// What is being heard, and where its first bar is.
    pub hearing: Option<(String, MusicalTime)>,
    /// The song as the preview and the editor see it.
    pub ground: Option<Seen>,
    /// How many grounds there have been.
    pub grounds: u64,
    /// The editor is in a window of its own.
    pub detached: bool,
    /// SoundFonts to choose from, by name, and the folder they were found in.
    fonts: Vec<(String, PathBuf)>,
    fonts_in: Option<PathBuf>,
}

impl Loops {
    /// Find the SoundFonts in `dir`, and in the folders in it, unless that has
    /// been done.
    pub fn look_for_fonts(&mut self, dir: Option<&Path>) {
        if self.fonts_in.as_deref() == dir {
            return;
        }
        self.fonts_in = dir.map(Path::to_path_buf);
        let list = |d: &Path| -> Vec<PathBuf> {
            let files = std::fs::read_dir(d).into_iter().flatten().flatten();
            files.map(|f| f.path()).collect()
        };
        let here = dir.map(list).unwrap_or_default();
        let within = here.iter().filter(|p| p.is_dir()).flat_map(|d| list(d));
        let is_font = |p: &PathBuf| {
            let ext = p.extension().and_then(|e| e.to_str());
            ext.is_some_and(|e| e.eq_ignore_ascii_case("sf2"))
        };
        self.fonts = (here.iter().cloned().chain(within))
            .filter(is_font)
            .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
            .collect();
        self.fonts.sort();
    }

    /// One of the user's own is not what it was.
    pub fn forget(&mut self, name: &str) {
        self.pictures.remove(&format!("{MINE}{name}"));
    }

    /// What an id means: an entry, a maker, or one of the user's own.
    pub fn recipe(&self, id: &str) -> Option<Recipe> {
        if let Some(name) = id.strip_prefix(MINE) {
            return self.mine.find(name).map(|o| o.recipe.clone());
        }
        let r = Recipe::new(id);
        (r.kind().is_some()).then_some(r)
    }

    /// The names being shown, in order. For a test.
    pub fn shown(&self) -> Vec<String> {
        (self.rows.iter()).map(|r| self.title(*r)).collect()
    }

    fn id(&self, row: Row) -> String {
        match row {
            Row::Maker(id) => id.into(),
            Row::Entry(e) => e.id.into(),
            Row::Own(i) => format!("{MINE}{}", self.mine.all()[i].name),
        }
    }

    fn title(&self, row: Row) -> String {
        match row {
            Row::Own(i) => self.mine.all()[i].name.clone(),
            Row::Entry(e) => e.name.into(),
            Row::Maker(id) => Recipe::new(id).name().into(),
        }
    }

    /// Find again what is listed, if it would be something else.
    fn list(&mut self, search: &str, m: &Memory) {
        let asked = Listing {
            search: search.trim().to_string(),
            shown: m.shown,
            family: m.family.clone(),
            starred: m.only_starred.then(|| m.starred.clone()),
            mine: self.mine.serial,
        };
        if self.listed.as_ref() == Some(&asked) {
            return;
        }
        let words = crate::sidebar::words(search);
        let says = |text: String| {
            let text = text.to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        };
        let family = m.family.as_deref();
        let kind = m.shown.kind();
        let mut rows = Vec::new();
        for (i, own) in self.mine.all().iter().enumerate() {
            let r = &own.recipe;
            let of = kind.is_none_or(|k| r.kind() == Some(k))
                && family.is_none_or(|f| r.genre().split('/').next() == Some(f));
            if of && says(format!("{} {} {}", own.name, r.name(), r.genre())) {
                rows.push(Row::Own(i));
            }
        }
        if m.shown != Shown::Mine {
            if matches!(m.shown, Shown::All | Shown::Drums) && family.is_none() {
                let all = MAKERS.into_iter();
                let found = all.filter(|id| says(format!("{} generator", Recipe::new(id).name())));
                rows.extend(found.map(Row::Maker));
            }
            let found = catalogue::search(kind, search);
            let of = found
                .into_iter()
                .filter(|e| family.is_none_or(|f| e.family() == f));
            rows.extend(of.map(Row::Entry));
        }
        if let Some(starred) = &asked.starred {
            let ids: Vec<String> = rows.iter().map(|r| self.id(*r)).collect();
            let mut ids = ids.iter();
            rows.retain(|_| ids.next().is_some_and(|id| starred.contains(id)));
        }
        self.rows = rows;
        // Something kept is not another list.
        let same = |l: &Listing| {
            (&l.search, l.shown, &l.family) == (&asked.search, asked.shown, &asked.family)
        };
        if !self.listed.as_ref().is_some_and(same) {
            self.gallery.reset();
        }
        self.listed = Some(asked);
    }

    /// Draw the list, below the tabs and the search.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        search: &str,
        remembered: &mut Remembered,
        now: Option<&Previewing>,
        out: &mut Vec<Intent>,
    ) {
        self.header(ui, &mut remembered.loops);
        self.list(search, &remembered.loops);
        egui::Panel::bottom("loops-foot")
            .resizable(false)
            .show(ui, |ui| self.foot(ui, &mut remembered.loops, out));

        let m = &mut remembered.loops;
        let rows = &self.rows;
        let verbs = |i: usize| -> &'static [&'static str] {
            const ALL: &[&str] = &[
                "Edit…",
                "Insert at Playhead",
                "Insert on New Tracks",
                "Insert with a Track for Each Drum",
                "Delete This Version",
            ];
            match rows[i] {
                Row::Own(_) => ALL,
                _ => &ALL[..4],
            }
        };
        let look = Look {
            view: m.view,
            autoplay: remembered.autoplay,
            now,
            empty: match (m.shown, m.only_starred) {
                (_, true) => "nothing starred here: the star is at the end of a row",
                (Shown::Mine, _) => {
                    "nothing of your own yet: open a loop, turn its knobs and keep it"
                }
                _ => "nothing by that name",
            },
            verbs: &verbs,
            open: (self.editing.as_ref())
                .filter(|_| !self.detached)
                .map(|e| Id::new(("loop", &e.id))),
        };
        // Pictures are made as they come on screen, a few to a frame: the rest
        // are a frame away. In a list of names, only for the one that is
        // pointed at.
        let pointed = self.gallery.pointed();
        let began = std::time::Instant::now();
        let mut late = false;
        let pictures = &mut self.pictures;
        let mine = &self.mine;
        let wants_pictures = m.view != View::Rows;
        // Half a name and half a genre is neither: the name, and the genre in
        // what pops up beside it.
        let narrow = m.view == View::Rows && ui.available_width() < 190.0;
        let starred = &m.starred;
        let asked = self.gallery.show(ui, "loops", look, rows.len(), &mut |i| {
            let (id, name, recipe, entry) = match rows[i] {
                Row::Maker(id) => (id.to_string(), None, None, None),
                Row::Entry(e) => (e.id.to_string(), Some(e.name), None, Some(e)),
                Row::Own(i) => {
                    let o = &mine.all()[i];
                    (
                        format!("{MINE}{}", o.name),
                        Some(&*o.name),
                        Some(&o.recipe),
                        None,
                    )
                }
            };
            let made = || recipe.cloned().unwrap_or_else(|| Recipe::new(&id));
            let picture = match pictures.get(&id) {
                Some(p) => Some(p.clone()),
                None if (wants_pictures && began.elapsed().as_millis() < 4)
                    || pointed == Some(Id::new(("loop", &id))) =>
                {
                    let p = Arc::new(picture(&made()));
                    pictures.insert(id.clone(), p.clone());
                    Some(p)
                }
                None => {
                    late |= wants_pictures;
                    None
                }
            };
            let (name, note, more) = match entry {
                // Among everything, what it is: three things are "Bossa Nova".
                Some(e) if m.shown == Shown::All => {
                    let note = format!("{}, {}", what(e.kind), e.family());
                    (e.name.to_string(), note, about(e))
                }
                Some(e) => (e.name.to_string(), e.genre.into(), about(e)),
                None => {
                    let r = made();
                    let note = match recipe {
                        Some(_) => r.name().to_string(),
                        None => "make one".into(),
                    };
                    let name = name.map_or_else(|| r.name().to_string(), str::to_string);
                    (name, note, r.genre().to_string())
                }
            };
            Cell {
                sound: Some(Sound::Band(Arc::new(Band::named(&id)))),
                // Made in full only for the one that is dragged.
                drag: Some(Dragged::Loop {
                    id: id.clone(),
                    recipe: None,
                    name: name.clone(),
                }),
                star: Some(starred.contains(&id)),
                id: Id::new(("loop", &id)),
                name,
                note: if narrow { String::new() } else { note },
                kind: "",
                more,
                folder: false,
                picture,
            }
        });
        if late {
            ui.ctx().request_repaint();
        }
        for a in asked {
            self.answer(a, m, out);
        }
    }

    fn answer(&mut self, asked: Asked, m: &mut Memory, out: &mut Vec<Intent>) {
        let id = |this: &Self, i: usize| this.rows.get(i).map(|r| this.id(*r));
        let put = |this: &Self, i: usize, onto: Onto, apart: bool| {
            let recipe = this.recipe(&id(this, i)?)?;
            Some(Intent::Loop(Ask::Put {
                recipe: Box::new(recipe),
                onto,
                apart,
            }))
        };
        match asked {
            Asked::Stop => out.push(Intent::Preview(None)),
            Asked::Play(Sound::Band(b)) => {
                let id = b.name.to_string();
                // The window follows what is being listened to.
                let follow = self
                    .editing
                    .as_ref()
                    .is_some_and(|e| !e.is_linked() && e.id != id);
                if follow && !self.editing.as_ref().is_some_and(Editing::is_changed) {
                    out.push(Intent::Loop(Ask::Edit(id.clone())));
                }
                out.push(Intent::Loop(Ask::Hear(id)));
            }
            Asked::Play(_) => {}
            Asked::Use(i) => out.extend(put(self, i, Onto::Selected, false)),
            Asked::Star(i) => {
                let Some(id) = id(self, i) else { return };
                if !m.starred.remove(&id) {
                    m.starred.insert(id);
                }
            }
            Asked::Verb(i, 0) => out.extend(id(self, i).map(|id| Intent::Loop(Ask::Edit(id)))),
            Asked::Verb(i, 1) => out.extend(put(self, i, Onto::Selected, false)),
            Asked::Verb(i, 4) => {
                let name = id(self, i).and_then(|id| Some(id.strip_prefix(MINE)?.to_string()));
                out.extend(name.map(|n| Intent::Loop(Ask::Discard(n))));
            }
            Asked::Verb(i, n) => {
                let onto = Onto::NewTrack { at: None };
                out.extend(put(self, i, onto, n == 3));
            }
        }
    }

    /// What is marked in the list.
    pub fn marked(&self) -> Option<String> {
        let row = self.rows.get(self.gallery.at?)?;
        Some(self.id(*row))
    }

    fn header(&mut self, ui: &mut Ui, m: &mut Memory) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            ui.spacing_mut().button_padding.x = 4.0;
            for (shown, name) in Shown::ALL {
                let text = RichText::new(name).size(11.5);
                if ui.selectable_label(m.shown == shown, text).clicked() {
                    m.shown = shown;
                }
            }
        });
        ui.horizontal(|ui| {
            let families = catalogue::families(m.shown.kind());
            if m.family.as_deref().is_some_and(|f| !families.contains(&f)) {
                m.family = None;
            }
            let star = ui.spacing().interact_size.y;
            let wide = (ui.available_width() - star - 70.0).max(60.0);
            let combo = egui::ComboBox::from_id_salt("loop family")
                .width(wide)
                .height(420.0)
                .truncate()
                .selected_text(RichText::new(m.family.as_deref().unwrap_or("Every genre")).small());
            combo.show_ui(ui, |ui| {
                ui.selectable_value(&mut m.family, None, "Every genre");
                for f in families {
                    ui.selectable_value(&mut m.family, Some(f.to_string()), f);
                }
            });
            let (rect, resp) =
                ui.allocate_exact_size(egui::Vec2::splat(star), egui::Sense::click());
            crate::a11y::button(&resp, "Only the starred");
            if resp.clicked() {
                m.only_starred = !m.only_starred;
            }
            let colour = match m.only_starred {
                true => theme::marker(),
                false => theme::text_dim(),
            };
            crate::gallery::draw_star(ui.painter(), rect, colour, m.only_starred);
            resp.on_hover_text("Only the starred ones");
            view_button(ui, &mut m.view);
        });
        let filtered = m.family.is_some() || m.only_starred || m.shown != Shown::All;
        if self.rows.is_empty() && filtered && ui.small_button("Look everywhere").clicked() {
            (m.family, m.only_starred, m.shown) = (None, false, Shown::All);
        }
    }

    /// What goes for all of them: what is played over, and on what.
    fn foot(&mut self, ui: &mut Ui, m: &mut Memory, out: &mut Vec<Intent>) {
        let before = (m.sounds.clone(), m.over.clone());
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            let at = self.marked();
            let there = at.is_some();
            let edit = egui::Button::new(RichText::new("Edit…").small());
            if ui
                .add_enabled(there, edit)
                .on_hover_text("Its knobs, its parts and who plays")
                .clicked()
            {
                out.extend(at.clone().map(|id| Intent::Loop(Ask::Edit(id))));
            }
            let insert = egui::Button::new(RichText::new("Insert").small());
            if ui
                .add_enabled(there, insert)
                .on_hover_text(
                    "At the playhead, or filling the loop region. The same as a double-click",
                )
                .clicked()
            {
                if let Some(recipe) = at.and_then(|id| self.recipe(&id)) {
                    out.push(Intent::Loop(Ask::Put {
                        recipe: Box::new(recipe),
                        onto: Onto::Selected,
                        apart: false,
                    }));
                }
            }
            sounds(ui, &mut m.sounds, &self.fonts);
        });
        ui.horizontal(|ui| {
            let follows = self.ground.as_ref().is_some_and(|s| s.ground.has_chords());
            over(ui, &mut m.over, follows);
        });
        if before != (m.sounds.clone(), m.over.clone()) {
            out.push(Intent::Loop(Ask::Mixed));
        }
    }
}

/// What plays them.
fn sounds(ui: &mut Ui, s: &mut Sounds, fonts: &[(String, PathBuf)]) {
    let called = |p: &Path| p.file_stem().map(|n| n.to_string_lossy().into_owned());
    let name = match s {
        Sounds::Builtin => "Built-in sounds".to_string(),
        Sounds::Font(p) => called(p).unwrap_or_default(),
    };
    let wide = ui.available_width().max(40.0);
    egui::ComboBox::from_id_salt("loop sounds")
        .width(wide)
        .truncate()
        .selected_text(RichText::new(name).small())
        .show_ui(ui, |ui| {
            ui.selectable_value(s, Sounds::Builtin, "Built-in sounds");
            for (name, path) in fonts {
                ui.selectable_value(s, Sounds::Font(path.clone()), name);
            }
            if fonts.is_empty() {
                ui.label(
                    RichText::new(
                        "General MIDI SoundFonts in the SoundFonts folder are listed here",
                    )
                    .small()
                    .color(theme::text_dim()),
                );
            }
        })
        .response
        .on_hover_text("What plays a loop that has no track yet");
}

/// What a part goes over: the song's own chords, or some others. `follows` is
/// whether the song has any.
pub fn over(ui: &mut Ui, over: &mut Option<Changes>, follows: bool) -> bool {
    let before = over.clone();
    let name = match over {
        Some(c) => c.progression().name.to_string(),
        None if follows => "The song's chords".into(),
        None => "Chords that suit it".into(),
    };
    let wide = (ui.available_width() - 52.0).clamp(60.0, 170.0);
    egui::ComboBox::from_id_salt("loop over")
        .width(wide)
        .height(420.0)
        .truncate()
        .selected_text(RichText::new(name).small())
        .show_ui(ui, |ui| {
            let own = match follows {
                true => "The song's chords",
                false => "Chords that suit it",
            };
            ui.selectable_value(over, None, own);
            let key = before
                .as_ref()
                .map_or(Key::new(PitchClass::of(0), Mode::Major), |c| c.key);
            for p in applause_edit::loops::PROGRESSIONS {
                let this = Some(Changes::new(p.id, key));
                let on = over.as_ref().is_some_and(|o| o.id == p.id);
                if ui.selectable_label(on, p.name).clicked() {
                    *over = this;
                }
            }
        })
        .response
        .on_hover_text("What bass lines and chords go over while you listen");
    if let Some(c) = over {
        key(ui, c);
    }
    *over != before
}

/// What key some changes are in.
fn key(ui: &mut Ui, c: &mut Changes) {
    let shown = c.key().name();
    egui::ComboBox::from_id_salt("loop key")
        .width(48.0)
        .height(420.0)
        .truncate()
        .selected_text(RichText::new(short(c.key())).small())
        .show_ui(ui, |ui| {
            for pitch in 0..12 {
                let mut this = c.clone();
                this.key = Key::new(PitchClass::of(pitch), c.key.mode);
                let on = this.key.tonic == c.key.tonic;
                if ui.selectable_label(on, this.key().name()).clicked() {
                    c.key = this.key;
                }
            }
        })
        .response
        .on_hover_text(format!("The key: {shown}"));
}

/// "Am", "C".
fn short(key: Key) -> String {
    let name = key.name();
    let tonic = name.split(' ').next().unwrap_or(&name).to_string();
    match key.mode.is_minor() {
        true => format!("{tonic}m"),
        false => tonic,
    }
}

fn what(kind: Kind) -> &'static str {
    match kind {
        Kind::Groove => "Drums",
        Kind::Bass => "Bass",
        Kind::Comp => "Chords",
        Kind::Section => "Band",
    }
}

/// A sentence about an entry.
fn about(e: &Entry) -> String {
    let r = Recipe::new(e.id);
    let mut out = e.genre.to_string();
    if let Some((a, b)) = e.tempo {
        out += &format!(", {a} to {b}");
    }
    if let Some((n, d)) = r.meter().filter(|m| *m != (4, 4)) {
        out += &format!(", in {n}/{d}");
    }
    out
}

/// What something by this id is called, for a line that says it is playing.
pub fn called(id: &str) -> String {
    match id.strip_prefix(MINE) {
        Some(name) => name.to_string(),
        None => Recipe::new(id).name().to_string(),
    }
}

/// A recipe with something to go over: what it was told to, or the song's own
/// chords if it has any, or changes that suit it, in the song's key if that is
/// known.
pub fn fitted(recipe: &Recipe, over: &Option<Changes>, ground: &Ground, at: MusicalTime) -> Recipe {
    let mut r = recipe.clone();
    if over.is_some() {
        r.changes = over.clone();
    } else if r.changes.is_none() && !ground.has_chords() {
        let key = ground.key(at).unwrap_or(applause_edit::loops::HOME);
        r.changes = Some(Changes::new(r.suits(key.mode.is_minor()), key));
    }
    r
}

/// A ground with nothing on it but bars: for a picture.
pub fn bare(meter: (u8, u8)) -> Ground {
    let mut tempo = TempoMap::constant(120.0);
    tempo.set_meter_at(MusicalTime::ZERO, meter.0, meter.1);
    Ground::new(
        &tempo,
        Arc::new(Analysis {
            chords: vec![],
            keys: vec![],
            tracks: vec![],
        }),
    )
}

/// A small picture of what a recipe plays: its first bars, over something in C.
/// A band has its chords at the top, its bass under them and its drums along
/// the bottom, as it would in an arrangement.
pub fn picture(recipe: &Recipe) -> Picture {
    let mut r = recipe.clone();
    if r.changes.is_none() {
        let home = applause_edit::loops::HOME;
        r.changes = Some(Changes::new(r.suits(false), home));
    }
    let g = bare(r.meter().unwrap_or((4, 4)));
    let bars = match r.players().len() {
        1 if r.players()[0] == Chair::Drums => 2,
        _ => 4,
    };
    let end = g.bars(MusicalTime::ZERO, bars);
    let parts = g.write(&r, MusicalTime::ZERO, MusicalTime::ZERO, end);
    let whole = end.0.max(1) as f32;
    let alone = parts.len() == 1;
    let mut marks = Vec::new();
    let mut below = 0u32;
    for (chair, notes) in &parts {
        let drums = *chair == Chair::Drums;
        let (rows, row) = rows_of(notes, drums, alone);
        marks.extend(notes.iter().map(|n| Mark {
            at: n.at.0 as f32 / whole,
            // A hit is a tick of the clock, however long the key was down.
            len: if drums { 200.0 } else { n.len.0 as f32 } / whole,
            row: below + row(n.pitch),
            velocity: n.velocity,
        }));
        below += rows + !alone as u32 * 2;
    }
    Picture::Roll(Roll {
        notes: marks.len(),
        marks,
        rows: below.max(1),
        beats: end.beats(),
        drums: alone && parts.first().is_some_and(|p| p.0 == Chair::Drums),
    })
}

/// How many rows some notes take, and which row a pitch is in: a row a drum, or
/// a row a semitone.
fn rows_of(notes: &[PatternNote], drums: bool, alone: bool) -> (u32, impl Fn(u8) -> u32) {
    let mut pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable();
    pitches.dedup();
    let low = pitches.first().copied().unwrap_or(60);
    let high = pitches.last().copied().unwrap_or(60);
    let spare = if alone {
        12u32.saturating_sub(u32::from(high - low))
    } else {
        0
    };
    let rows = match drums {
        true => (pitches.len() as u32).max(1),
        false => u32::from(high - low) + spare + 1,
    };
    let row = move |pitch: u8| match drums {
        true => pitches.partition_point(|&p| p < pitch) as u32,
        false => u32::from(pitch.saturating_sub(low)) + spare / 2,
    };
    (rows, row)
}
