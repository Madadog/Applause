//! **The browser down the left of the window**: files and plugins, to pick
//! up and drop where they are wanted.
//!
//! Six tabs, on the edge of the window beside it ([`crate::sidebar_tabs`]).
//!
//! - **Projects**, **Samples** and **MIDI** — one kind of file each, found off
//!   the frame and pictured, with an order and a folder that are remembered:
//!   [`crate::shelves`].
//! - **Files** — a folder at a time, starting in the Projects folder (see
//!   [`crate::settings::Folder`]), with a button for each default folder and
//!   for the open project's own. It lists what this program can do something
//!   with — projects, audio, MIDI files and SoundFonts — and the folders
//!   that lead to them; a search narrows the folder being shown. A SoundFont is
//!   gone into like a folder: [`crate::banks`].
//!
//! Those and the loops are drawn by [`crate::gallery`], as rows or as tiles, and what is
//! in them can be **heard before it is used**: a click, or the pointer resting
//! there with Autoplay on, plays it outside the song. What to play and how is
//! an [`Intent::Preview`]; the strip along the bottom
//! ([`crate::shelves::controls`]) is the same for all of them.
//!
//! - **Loops** — the library that comes with it: drums, bass lines, chord parts
//!   and whole bands, written to fit the song: [`crate::loops`].
//! - **Plugins** — the catalogue, instruments then effects, with the same
//!   substring filter as the plugin picker.
//!
//! # What a drop does
//!
//! Every row can be dragged, and so can files from another program ([`crate::arrivals`]). What is dragged is a [`Dragged`]; where it lands
//! is an [`Onto`]; the pair travels as one [`Intent::Drop`] and the app
//! resolves it — one rule, [`accepts`], says which pairs make sense, so a
//! surface can light up only the targets that will take it.
//!
//! | dragged | onto a track | below the tracks |
//! |---|---|---|
//! | audio file | an audio track: a clip where it was dropped | a new audio track with the clip |
//! | MIDI file | a MIDI track: one clip where it was dropped | new MIDI tracks, as Import MIDI |
//! | SoundFont | a MIDI track: plays it | a new MIDI track that plays it |
//! | instrument in a SoundFont | a MIDI track: plays that one | a new MIDI track that plays it |
//! | sample in a SoundFont | as an audio file | as an audio file |
//! | instrument | a MIDI track: its instrument | a new MIDI track with it |
//! | effect | any track: the end of its chain | — |
//! | loop | a MIDI track that can play it: a clip on the bar | new tracks with instruments that suit it |
//! | several files | the sounds one after another on an audio track; the rest as below | each a track of its own |
//! | project | — opens it, as Open, wherever it is dropped — | |
//!
//! Double-clicking a row does the same with the **selected** track, so a
//! keyboard-and-mouse user who would rather not drag loses nothing.
//!
//! None of it is the project: the sidebar's tab is this window's state, what
//! the browsers remember is this machine's, and nothing in it is saved with
//! the song.

use std::path::{Path, PathBuf};

use egui::{Id, RichText, Sense, Ui};

use applause_model::ids::TrackId;
use applause_model::plugin::PluginRef;
use applause_model::track::TrackKind;
use applause_session::banks as fonts;
use applause_session::catalogue::Catalogue;
use applause_session::library::{self, Part, Shelf};
use applause_session::samples::{self, is_recording};
use applause_session::stars::Found;
use applause_session::thumbs::{Picture, Thumbs, Which};
use applause_session::{PluginKind, PluginScan, Previewing, Stage};
use applause_time::MusicalTime;

use crate::banks;
use crate::clicks::Twice as _;
use crate::gallery::{Asked, Cell, Gallery, Look};
use crate::intent::Intent;
use crate::shelves::{self, Remembered, Shelves};
use crate::{stars, theme};

/// How wide the sidebar opens.
pub const WIDTH: f32 = 240.0;

/// The kinds of file the sidebar offers, by extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Project,
    /// A song of another program's: a `.dawproject`.
    Foreign,
    Audio,
    Midi,
    SoundFont,
    Sfz,
    /// One of those in a SoundFont. Its samples are audio.
    Instrument,
}

impl FileKind {
    /// What a file is, from its name — `None` for one this program has no
    /// use for, which the listing leaves out.
    pub fn of(path: &Path) -> Option<Self> {
        if let Some((_, what)) = fonts::inside(path) {
            return Some(match what {
                fonts::Inside::Instrument(_) => Self::Instrument,
                fonts::Inside::Sound(_) => Self::Audio,
            });
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "applause" => Self::Project,
            "dawproject" => Self::Foreign,
            "mid" | "midi" => Self::Midi,
            _ if fonts::is_bank(path) => Self::SoundFont,
            "sfz" => Self::Sfz,
            _ if is_recording(path) => Self::Audio,
            _ => return None,
        })
    }
}

/// What kind of file one is, in a few capitals: what was found in it, if
/// somebody has looked, and what its name says until then.
pub fn label(path: &Path, picture: Option<&Picture>) -> &'static str {
    if let Some(Picture::Wave(w)) = picture {
        return w.info.kind.label();
    }
    match FileKind::of(path) {
        Some(FileKind::Audio) => samples::Kind::of(path).map_or("", |k| k.label()),
        Some(FileKind::Project) => "SONG",
        Some(FileKind::Foreign) => "DAW",
        Some(FileKind::Midi) => "MIDI",
        Some(FileKind::SoundFont) => crate::banks::label(path),
        Some(FileKind::Sfz) => "SFZ",
        Some(FileKind::Instrument) | None => "",
    }
}

/// Whether a word of a search is a kind of file, and `path` is one of those:
/// `mp3` or `.mp3`, and `.aiff` for one that ends in `.aif`.
pub(crate) fn of_kind(path: &Path, word: &str) -> bool {
    let bare = word.trim_start_matches('.');
    let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    let called = match FileKind::of(path) {
        // "Song" is sooner a part of a name.
        Some(FileKind::Project) | None => "",
        Some(_) => label(path, None),
    };
    ending.as_deref() == Some(bare) || (!bare.is_empty() && called.eq_ignore_ascii_case(bare))
}

/// What is being dragged out of the sidebar. The drag-and-drop payload.
#[derive(Clone, Debug, PartialEq)]
pub enum Dragged {
    File {
        path: PathBuf,
        kind: FileKind,
    },
    /// Several files from another program, or some of no use here.
    Files(Vec<PathBuf>),
    Plugin {
        plugin: PluginRef,
        kind: PluginKind,
        name: String,
    },
    /// Something from the library of loops. `recipe` is `None` for one as it
    /// comes, to be looked up by `id`.
    Loop {
        id: String,
        recipe: Option<Box<applause_edit::loops::Recipe>>,
        name: String,
    },
}

impl Dragged {
    /// These files. A folder is what is in it that is of use, by name.
    pub fn files(paths: Vec<PathBuf>) -> Self {
        let mut all = Vec::with_capacity(paths.len());
        for path in paths {
            if FileKind::of(&path).is_some() || !path.is_dir() {
                all.push(path);
                continue;
            }
            let found = std::fs::read_dir(&path).into_iter().flatten().flatten();
            let mut found: Vec<PathBuf> = found.map(|e| e.path()).collect();
            found.retain(|p| FileKind::of(p).is_some());
            found.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
            all.extend(found);
        }
        match (&all[..], all.first().and_then(|p| FileKind::of(p))) {
            ([path], Some(kind)) => Self::File { path: path.clone(), kind },
            _ => Self::Files(all),
        }
    }

    /// Whether anything can be done with it at all.
    pub fn is_of_use(&self) -> bool {
        match self {
            Self::Files(all) => all.iter().any(|p| FileKind::of(p).is_some()),
            _ => true,
        }
    }

    /// What the row is called, for the label that follows the pointer and the
    /// status line.
    pub fn name(&self) -> String {
        match self {
            Dragged::File { path, .. } => path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            Dragged::Files(all) => match &all[..] {
                [] => "nothing".into(),
                [one] => one.file_name().map_or_else(String::new, |n| n.to_string_lossy().into()),
                _ => format!("{} files", all.len()),
            },
            Dragged::Plugin { name, .. } | Dragged::Loop { name, .. } => name.clone(),
        }
    }
}

/// Where a [`Dragged`] was let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Onto {
    /// A track — its row in the arrangement (with the time under the pointer)
    /// or its mixer strip (with none).
    Track {
        track: TrackId,
        at: Option<MusicalTime>,
    },
    /// Below the last track, where a new one would go.
    NewTrack { at: Option<MusicalTime> },
    /// A slot of the looper: see [`crate::looper`].
    Slot { track: TrackId, slot: usize },
    /// Nowhere in particular: a double-click, meaning the selected track.
    Selected,
    /// A sampler on a new track that plays it, or cut at its hits plays the pieces.
    Sampler { cut: bool },
}

/// Whether dropping `what` on a track of `kind` — `None` for a new track —
/// does anything. The one rule every drop target asks before it lights up.
pub fn accepts(what: &Dragged, kind: Option<TrackKind>) -> bool {
    match what {
        Dragged::File { kind: f, .. } => match f {
            FileKind::Project | FileKind::Foreign => true,
            FileKind::Audio => matches!(kind, None | Some(TrackKind::Audio)),
            FileKind::Midi | FileKind::SoundFont | FileKind::Sfz | FileKind::Instrument => {
                matches!(kind, None | Some(TrackKind::Midi))
            }
        },
        Dragged::Files(all) => all.iter().any(|path| {
            let file = |file| Dragged::File { path: path.clone(), kind: file };
            FileKind::of(path).is_some_and(|f| accepts(&file(f), kind))
        }),
        Dragged::Plugin { kind: p, .. } => match p {
            PluginKind::Instrument => matches!(kind, None | Some(TrackKind::Midi)),
            PluginKind::Effect => kind.is_some(),
        },
        // Which of them plays drums is asked when it lands.
        Dragged::Loop { .. } => matches!(kind, None | Some(TrackKind::Midi)),
    }
}

/// Whether `what` can be a loop on a track of `kind`.
pub fn loops(what: &Dragged, kind: TrackKind) -> bool {
    let fits = match what {
        Dragged::File { kind, .. } => matches!(kind, FileKind::Audio | FileKind::Midi),
        Dragged::Loop { .. } => true,
        Dragged::Plugin { .. } | Dragged::Files(_) => false,
    };
    fits && accepts(what, Some(kind))
}

/// The payload being dragged right now, if it is one of ours.
pub fn dragging(ctx: &egui::Context) -> Option<std::sync::Arc<Dragged>> {
    egui::DragAndDrop::payload::<Dragged>(ctx)
}

/// If the pointer was let go this frame over a target, take the payload. Call
/// only when the pointer is over the target that would take it.
pub fn released(ctx: &egui::Context) -> Option<Dragged> {
    if !ctx.input(|i| i.pointer.any_released()) {
        return None;
    }
    let what = egui::DragAndDrop::take_payload::<Dragged>(ctx)?;
    crate::arrivals::taken(ctx);
    Some((*what).clone())
}

/// Which tab is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Projects,
    Samples,
    Midi,
    #[default]
    Files,
    Plugins,
    Loops,
}

impl Tab {
    /// The verb that opens the browser at it.
    pub fn verb(self) -> &'static str {
        match self {
            Tab::Projects => "view.browse-projects",
            Tab::Samples => "view.browse-samples",
            Tab::Midi => "view.browse-midi",
            Tab::Files => "view.browse-files",
            Tab::Plugins => "view.browse-plugins",
            Tab::Loops => "view.browse-loops",
        }
    }

    pub const ALL: [(Tab, &'static str); 6] = [
        (Tab::Projects, "Projects"),
        (Tab::Samples, "Samples"),
        (Tab::Midi, "MIDI"),
        (Tab::Loops, "Loops"),
        (Tab::Files, "Files"),
        (Tab::Plugins, "Plugins"),
    ];

    /// The browser behind it, for the three that are one.
    pub fn shelf(self) -> Option<Shelf> {
        match self {
            Tab::Projects => Some(Shelf::Projects),
            Tab::Samples => Some(Shelf::Samples),
            Tab::Midi => Some(Shelf::Midi),
            Tab::Files | Tab::Plugins | Tab::Loops => None,
        }
    }
}

/// One row of a folder's listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// `None` for a folder to go into.
    pub kind: Option<FileKind>,
    /// Which version of the file this is, for its picture.
    which: Which,
    /// What it is of the SoundFont it is in.
    part: Option<Part>,
}

/// The sidebar's own state: whether it is open, which tab, which folder, and
/// what the search says.
#[derive(Default)]
pub struct Sidebar {
    pub open: bool,
    pub tab: Tab,
    pub search: String,
    /// The folder the Files tab is showing. `None` until it is first shown,
    /// when it starts in the first of the places.
    pub dir: Option<PathBuf>,
    /// The folder's listing, read when the folder changes or on Refresh —
    /// not every frame, which would be a disk walk per repaint.
    listing: Option<(PathBuf, Vec<Entry>)>,
    /// Why there is nothing in it, for a SoundFont that cannot be read.
    wrong: Option<String>,
    /// The listing's entries that match a search, and which search.
    found: Option<(String, Vec<usize>)>,
    gallery: Gallery,
    pub shelves: Shelves,
    pub loops: crate::loops::Loops,
    /// Where its right edge was last drawn.
    pub width: f32,
    /// Pictures of files, for every tab that lists them.
    thumbs: Thumbs,
    /// Whether the search has the keyboard.
    searching: bool,
}

/// What the sidebar is drawn against.
pub struct Live<'a> {
    /// The default folders that are set, and the open project's own, by name.
    pub places: &'a [(String, PathBuf)],
    pub catalogue: &'a Catalogue,
    pub scan: &'a PluginScan,
    /// The open project's path, to start beside when no folder is set.
    pub project: Option<&'a Path>,
    /// What the browsers remember, which they change in place: the app writes
    /// it down once the frame is over.
    pub remembered: &'a mut Remembered,
    /// Where the browser that is showing starts — see [`shelves::Live::home`].
    pub home: Option<(PathBuf, bool)>,
    pub recent: &'a [PathBuf],
    /// What is being previewed.
    pub now: Option<&'a Previewing>,
    /// The selected track.
    pub track: Option<TrackId>,
    /// The song's key.
    pub scale: Option<applause_model::prefs::Scale>,
}

impl Sidebar {
    /// Show `dir` in the Files tab.
    pub fn go(&mut self, dir: PathBuf) {
        self.dir = Some(dir);
        self.listing = None;
        self.search.clear();
        self.gallery.reset();
    }

    /// Show the sounds that are most like this one, in the Samples tab.
    pub fn look_like(&mut self, which: applause_session::thumbs::Which, name: String) {
        self.search.clear();
        self.shelves.show_like(which, name);
        self.shelves.gallery.keys = true;
    }

    /// Show `tab`.
    pub fn turn_to(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.search.clear();
            self.list().reset();
        }
    }

    /// Whether a folder is still being read, or a picture being made.
    pub fn is_busy(&self) -> bool {
        self.thumbs.is_busy() || self.shelves.is_busy()
    }

    /// Read the folders again: something has been written to one.
    pub fn refresh(&mut self) {
        self.listing = None;
        self.shelves.refresh();
    }

    /// The list that is showing.
    fn list(&mut self) -> &mut Gallery {
        match self.tab {
            Tab::Loops => &mut self.loops.gallery,
            _ if self.tab.shelf().is_some() => &mut self.shelves.gallery,
            _ => &mut self.gallery,
        }
    }

    /// Take what keys are the browser's, ahead of the shortcuts: Escape, while
    /// something is being previewed, and the arrows and Enter while a list has
    /// them. `free` is whether nothing else has the keyboard.
    pub fn keys(
        &mut self,
        ctx: &egui::Context,
        now: Option<&Previewing>,
        free: bool,
    ) -> Vec<Intent> {
        let playing = now.is_some_and(|n| !matches!(n.stage, Stage::Failed(_)));
        let escape = |i: &egui::InputState| i.key_pressed(egui::Key::Escape);
        if playing && (free || self.searching) && ctx.input(escape) {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            return vec![Intent::Preview(None)];
        }
        if self.open && free {
            self.list().take_keys(ctx);
        }
        Vec::new()
    }

    /// The listing of the folder being shown, reading it if it has not been.
    pub fn entries(&mut self) -> &[Entry] {
        let Some(dir) = self.dir.clone() else {
            return &[];
        };
        if self.listing.as_ref().is_none_or(|(d, _)| *d != dir) {
            let read = match banks::opened(&dir) {
                Some(bank) => read_bank(&bank),
                None => Ok(read(&dir)),
            };
            self.wrong = read.as_ref().err().cloned();
            self.listing = Some((dir.clone(), read.unwrap_or_default()));
            self.found = None;
        }
        &self.listing.as_ref().expect("just filled").1
    }

    /// Draw it, into the panel the app gave it.
    pub fn show(&mut self, ui: &mut Ui, mut live: Live<'_>) -> Vec<Intent> {
        let mut out = Vec::new();
        self.thumbs.poll();
        self.width = ui.max_rect().right() + 8.0;
        let dir = match self.tab {
            Tab::Samples => live.remembered.samples.dir.as_deref(),
            _ => self.dir.as_deref(),
        };
        let in_bank = dir.is_some_and(fonts::is_bank);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(match self.tab {
                    Tab::Projects => "search projects",
                    Tab::Samples | Tab::Files if in_bank => "search this SoundFont",
                    Tab::Samples => "search samples: kick, mp3…",
                    Tab::Midi => "search MIDI files",
                    Tab::Loops => "search loops: funk, walking…",
                    Tab::Files => "search this folder",
                    Tab::Plugins => "search plugins",
                })
                .desired_width(f32::INFINITY),
        );
        self.searching = search.has_focus();
        // Down from the search is into what it found.
        if self.searching && ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            search.surrender_focus();
            self.searching = false;
            let list = self.list();
            list.keys = true;
            list.at = list.at.or(Some(0));
        }
        if self.tab == Tab::Plugins {
            self.plugins(ui, &live, &mut out);
            return out;
        }
        egui::Panel::bottom("sidebar-preview")
            .resizable(false)
            .show(ui, |ui| {
                let loops = self.tab == Tab::Loops;
                let sounds = matches!(self.tab, Tab::Samples | Tab::Files);
                shelves::controls(ui, live.remembered, loops, sounds, live.now, &mut out);
            });
        match (self.tab.shelf(), live.home.take()) {
            _ if self.tab == Tab::Loops => {
                let (search, remembered) = (&self.search, live.remembered);
                self.loops.show(ui, search, remembered, live.now, &mut out);
            }
            (Some(shelf), Some(home)) => self.shelves.show(
                ui,
                shelf,
                &mut self.search,
                &mut self.thumbs,
                shelves::Live {
                    remembered: live.remembered,
                    home,
                    places: live.places,
                    recent: live.recent,
                    now: live.now,
                    track: live.track,
                    scale: live.scale,
                },
                &mut out,
            ),
            _ => self.files(ui, &mut live, &mut out),
        }
        // Fed from other threads, which do not wake a frame. A folder being read
        // is not worth a hundred frames a second.
        if self.is_busy() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(40));
        }
        // And a line that follows the preview, slowly.
        if live
            .now
            .is_some_and(|n| !matches!(n.stage, Stage::Failed(_)))
        {
            crate::pace::next(ui.ctx(), 0.0);
        }
        out
    }

    fn files(&mut self, ui: &mut Ui, live: &mut Live<'_>, out: &mut Vec<Intent>) {
        if self.dir.is_none() {
            let start = live
                .places
                .first()
                .map(|(_, p)| p.clone())
                .unwrap_or_else(|| crate::files::start_dir(live.project));
            self.go(start);
        }
        // The places, as buttons: one click to the Projects folder from
        // wherever the browsing went.
        ui.horizontal_wrapped(|ui| {
            for (name, path) in live.places {
                let here = self.dir.as_deref() == Some(path.as_path());
                if ui
                    .selectable_label(here, name)
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    self.go(path.clone());
                }
            }
        });
        self.starred(ui, live.remembered);
        let dir = self.dir.clone().expect("set above");
        ui.horizontal(|ui| {
            if ui
                .small_button("..")
                .on_hover_text("Up one folder")
                .clicked()
            {
                if let Some(up) = dir.parent() {
                    self.go(up.to_path_buf());
                }
            }
            if ui
                .small_button(RichText::new("Refresh").small())
                .on_hover_text("Read the folder again")
                .clicked()
            {
                self.listing = None;
                self.shelves.stars.again();
            }
            shelves::view_button(ui, &mut live.remembered.files.view);
            let shown = dir.file_name().map_or_else(
                || dir.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let starred = live.remembered.starred.contains(&dir);
                if stars::button(ui, starred, ui.available_width() > 130.0) {
                    stars::turn(&mut live.remembered.starred, &dir);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let name = RichText::new(shown).small().color(theme::text_dim());
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(dir.display().to_string());
                });
            });
        });
        if let Some(bank) = banks::opened(&dir) {
            let was = self.shelves.only;
            banks::strip(ui, &bank, &mut self.shelves.only, out);
            if self.shelves.only != was {
                self.found = None;
            }
        }
        ui.separator();

        self.entries();
        if self.found.as_ref().is_none_or(|(of, _)| *of != self.search) {
            let words = words(&self.search);
            let only = self.shelves.only;
            let of = self.entries().iter().enumerate();
            let of = of.filter(|(_, e)| only.takes(e.part));
            let found = of.filter(|(_, e)| matches(e, &words));
            let found = found.map(|(i, _)| i).collect();
            self.found = Some((self.search.clone(), found));
            self.gallery.at = None;
        }
        let (Some((_, entries)), Some((_, found))) = (&self.listing, &self.found) else {
            return;
        };
        let thumbs = &mut self.thumbs;
        let starred = &live.remembered.starred;
        let mut cell = |i: usize| {
            let e = &entries[found[i]];
            let id = Id::new(("sb-file", &e.path));
            let kind = match e.kind {
                None | Some(FileKind::SoundFont) => {
                    return Cell {
                        star: Some(starred.contains(&e.path)),
                        ..match e.kind {
                            None => Cell::folder(id, &e.name),
                            Some(_) => banks::bank(id, &e.path, &e.name),
                        }
                    }
                }
                Some(kind) => kind,
            };
            if let Some(part) = e.part {
                let picture = thumbs.get(&e.which);
                return banks::cell(id, &e.path, &e.name, part, picture);
            }
            let pictured = kind != FileKind::Sfz;
            let picture = pictured.then(|| thumbs.get(&e.which)).flatten();
            Cell {
                note: shelves::long(picture.as_deref()).unwrap_or_default(),
                kind: label(&e.path, picture.as_deref()).into(),
                more: String::new(),
                folder: false,
                is_instrument: false,
                sound: shelves::sound_of(&e.path, kind),
                star: None,
                drag: Some(Dragged::File {
                    path: e.path.clone(),
                    kind,
                }),
                picture,
                name: e.name.clone(),
                id,
            }
        };
        let look = Look {
            view: live.remembered.files.view,
            autoplay: live.remembered.autoplay,
            steps: live.remembered.in_place,
            now: live.now,
            empty: match (self.shelves.stars.of(&dir), &self.wrong) {
                (_, Some(why)) => why,
                _ if !words(&self.search).is_empty() => "nothing matches",
                (Found::Gone, _) => "this folder is not there now: its disk may not be plugged in",
                _ => "nothing here to use",
            },
            verbs: &|i| {
                let e = &entries[found[i]];
                match e.kind {
                    None | Some(FileKind::SoundFont) => {
                        banks::verbs(&e.path, starred.contains(&e.path))
                    }
                    Some(FileKind::Audio) => crate::shelves::TO_PUT,
                    Some(_) => &[],
                }
            },
            open: None,
        };
        let asked = self.gallery.show(ui, "files", look, found.len(), &mut cell);
        let mut go = None;
        for a in asked {
            match a {
                Asked::Verb(i, n) if entries[found[i]].kind == Some(FileKind::Audio) => {
                    let path = entries[found[i]].path.clone();
                    let what = Dragged::File { path, kind: FileKind::Audio };
                    out.push(Intent::Drop { what, onto: crate::shelves::PUT[n] });
                }
                Asked::Verb(i, 1) => out.push(Intent::Unpack(entries[found[i]].path.clone())),
                Asked::Star(i) | Asked::Verb(i, _) => {
                    stars::turn(&mut live.remembered.starred, &entries[found[i]].path);
                }
                Asked::Use(i) => {
                    let e = &entries[found[i]];
                    match e.kind {
                        None | Some(FileKind::SoundFont) => go = Some(e.path.clone()),
                        Some(kind) => out.push(Intent::Drop {
                            what: Dragged::File {
                                path: e.path.clone(),
                                kind,
                            },
                            onto: Onto::Selected,
                        }),
                    }
                }
                Asked::Play(sound) => {
                    let meant = !self.gallery.by_hover();
                    out.push(live.remembered.hear(sound, meant, live.track, live.scale));
                }
                Asked::Stop => out.push(Intent::Preview(None)),
            }
        }
        if let Some(dir) = go {
            self.go(dir);
        }
    }

    /// The starred folders, and going to one.
    fn starred(&mut self, ui: &mut Ui, remembered: &mut Remembered) {
        let look = stars::Look {
            starred: &remembered.starred,
            here: self.dir.as_deref().unwrap_or(Path::new("")),
            shelf: None,
            home: None,
        };
        let shelves = &mut self.shelves;
        match stars::strip(ui, &look, &mut shelves.stars, &mut shelves.all_stars) {
            Some(stars::Asked::Go(dir)) => self.go(dir),
            Some(stars::Asked::Drop(dir)) => stars::turn(&mut remembered.starred, &dir),
            Some(stars::Asked::Home) | None => {}
        }
    }

    fn plugins(&mut self, ui: &mut Ui, live: &Live<'_>, out: &mut Vec<Intent>) {
        if !live.catalogue.is_scanned() {
            ui.label(
                RichText::new(crate::browser::looking(live.scan))
                    .small()
                    .color(theme::text_dim()),
            );
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (kind, heading) in [
                    (PluginKind::Instrument, "Instruments"),
                    (PluginKind::Effect, "Effects"),
                ] {
                    let offers = live.catalogue.matching(&self.search, Some(kind));
                    egui::CollapsingHeader::new(format!("{heading} ({})", offers.len()))
                        .id_salt(heading)
                        .default_open(true)
                        .show(ui, |ui| {
                            for offer in offers {
                                let what = Dragged::Plugin {
                                    plugin: offer.plugin.clone(),
                                    kind,
                                    name: offer.name.clone(),
                                };
                                let id = Id::new(("sb-plugin", format!("{:?}", offer.plugin)));
                                if row(
                                    ui,
                                    id,
                                    offer.format.tag(),
                                    &offer.name,
                                    &offer.vendor,
                                    what.clone(),
                                ) {
                                    out.push(Intent::Drop {
                                        what,
                                        onto: Onto::Selected,
                                    });
                                }
                            }
                        });
                }
            });
    }
}

/// One draggable row: a tag, the name, and a dim note on the right. Returns
/// whether it was double-clicked.
///
/// One response for the whole row, sensing both clicks and drags. (egui's
/// `dnd_drag_source` puts a drag-only widget over the row, which takes the
/// double-click away from whatever is under it.) While it is dragged, its name
/// follows the pointer.
fn row(ui: &mut Ui, id: Id, tag: &str, name: &str, note: &str, what: Dragged) -> bool {
    let label = what.name();
    let drawn = ui
        .horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(tag)
                        .monospace()
                        .small()
                        .color(theme::text_dim()),
                )
                .selectable(false),
            );
            ui.add(egui::Label::new(name).selectable(false).truncate());
            if !note.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(note).small().color(theme::text_dim()))
                        .selectable(false)
                        .truncate(),
                );
            }
        })
        .response;
    let resp = ui
        .interact(drawn.rect, id, Sense::click_and_drag())
        .on_hover_text("Drag onto a track, or double-click for the selected track");
    crate::a11y::button(&resp, format!("Browse {label}"));
    if resp.hovered() || resp.dragged() {
        ui.painter().rect_filled(
            drawn.rect.expand(1.0),
            2.0,
            theme::selected().gamma_multiply(0.10),
        );
    }
    resp.dnd_set_drag_payload(what);
    if resp.dragged() {
        carry(ui, id, &label);
    }
    resp.twice()
}

/// The name of what is being dragged, beside the pointer.
pub(crate) fn carry(ui: &Ui, id: Id, label: &str) {
    let Some(p) = ui.input(|i| i.pointer.latest_pos()) else {
        return;
    };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        id.with("dragging"),
    ));
    let font = egui::FontId::proportional(12.0);
    let galley = painter.layout_no_wrap(label.to_owned(), font, theme::text());
    let at = p + egui::vec2(12.0, 4.0);
    let r = egui::Rect::from_min_size(at, galley.size()).expand(4.0);
    painter.rect_filled(r, 3.0, theme::row_focus());
    painter.rect_stroke(
        r,
        3.0,
        egui::Stroke::new(1.0, theme::selected()),
        egui::StrokeKind::Inside,
    );
    painter.galley(at, galley, theme::text());
}

/// The search, split into lowercase words.
pub(crate) fn words(search: &str) -> Vec<String> {
    search.split_whitespace().map(str::to_lowercase).collect()
}

/// Whether every word is in its name, or is the kind of file it is.
fn matches(e: &Entry, words: &[String]) -> bool {
    let name = e.name.to_lowercase();
    let is = |w: &String| {
        name.contains(w.as_str()) || of_kind(&e.path, w) || banks::is_said_of(e.part, w)
    };
    words.iter().all(is)
}

/// What is in a SoundFont, as though it were a folder.
fn read_bank(bank: &Path) -> Result<Vec<Entry>, String> {
    let items = library::of_bank(bank)?;
    let entry = |it: library::Item| Entry {
        path: it.which.path.clone(),
        name: it.name,
        kind: FileKind::of(&it.which.path),
        which: it.which,
        part: it.part,
    };
    Ok(items.into_iter().map(entry).collect())
}

/// A folder's listing: the folders in it, then the files this program can use,
/// each alphabetically. Hidden entries are left out. A project saved as a
/// folder (`Song.applause/`) is a project, not a folder to go into.
pub fn read(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let path = e.path();
            let folder = e.file_type().is_ok_and(|t| t.is_dir());
            let kind = FileKind::of(&path);
            match (folder, kind) {
                (true, Some(FileKind::Project)) | (false, Some(_)) => Some(Entry {
                    which: Which::of(&path),
                    path,
                    name,
                    kind,
                    part: None,
                }),
                (true, _) => Some(Entry {
                    which: Which {
                        path: path.clone(),
                        size: 0,
                        modified: None,
                    },
                    path,
                    name,
                    kind: None,
                    part: None,
                }),
                (false, None) => None,
            }
        })
        .collect();
    out.sort_by_key(|e| (e.kind.is_some(), e.name.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_its_folders_then_what_can_be_used() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "b.wav",
            "a.MID",
            "song.applause",
            "notes.txt",
            ".hidden.wav",
            "bank.sf2",
        ] {
            std::fs::write(dir.path().join(f), b"x").unwrap();
        }
        std::fs::create_dir(dir.path().join("Loops")).unwrap();
        std::fs::create_dir(dir.path().join("Old.applause")).unwrap();
        let names: Vec<_> = read(dir.path())
            .into_iter()
            .map(|e| (e.name, e.kind))
            .collect();
        assert_eq!(
            names,
            [
                ("Loops".to_string(), None),
                ("a.MID".into(), Some(FileKind::Midi)),
                ("b.wav".into(), Some(FileKind::Audio)),
                ("bank.sf2".into(), Some(FileKind::SoundFont)),
                ("Old.applause".into(), Some(FileKind::Project)),
                ("song.applause".into(), Some(FileKind::Project)),
            ]
        );
    }

    #[test]
    fn a_drop_is_taken_only_where_it_means_something() {
        let file = |kind| Dragged::File {
            path: "x".into(),
            kind,
        };
        let plugin = |kind| Dragged::Plugin {
            plugin: PluginRef::Builtin(applause_model::plugin::BuiltinId::PolySynth),
            kind,
            name: "x".into(),
        };
        use TrackKind::*;
        let audio = file(FileKind::Audio);
        assert!(accepts(&audio, Some(Audio)) && accepts(&audio, None));
        assert!(!accepts(&audio, Some(Midi)) && !accepts(&audio, Some(Bus)));
        let sf2 = file(FileKind::SoundFont);
        assert!(accepts(&sf2, Some(Midi)) && !accepts(&sf2, Some(Audio)));
        let inst = plugin(PluginKind::Instrument);
        assert!(accepts(&inst, Some(Midi)) && accepts(&inst, None) && !accepts(&inst, Some(Bus)));
        let fx = plugin(PluginKind::Effect);
        assert!(accepts(&fx, Some(Bus)) && accepts(&fx, Some(Audio)));
        assert!(!accepts(&fx, None), "an effect needs a track to go on");
        assert!(accepts(&file(FileKind::Project), Some(Audio)));
    }

    #[test]
    fn the_search_wants_every_word() {
        let entry = |name: &str| Entry {
            path: name.into(),
            name: name.into(),
            kind: None,
            which: Which::of(Path::new(name)),
            part: None,
        };
        let matches = |name: &str, w: &str| matches(&entry(name), &words(w));
        assert!(matches("kick_01.wav", "Kick  WAV"));
        assert!(!matches("snare.wav", "Kick  WAV"));
        assert!(matches("anything", ""));
    }

    #[test]
    fn a_kind_of_file_is_found_by_what_it_is_called() {
        let is = |name: &str, word: &str| of_kind(Path::new(name), word);
        for word in ["mp3", ".mp3"] {
            assert!(is("a.MP3", word));
            assert!(!is("a.wav", word));
        }
        assert!(is("a.aif", ".aiff") && is("a.aif", "aif") && is("a.mid", "midi"));
        assert!(!is("a.wav", "wave"), "which is in the name of many a sound");
        assert!(!is("a", ".") && !is("a.wav", ".") && !is("a.applause", "song"));
    }

    #[test]
    fn each_kind_of_file_has_its_label() {
        for (name, says) in [
            ("a.wav", "WAV"),
            ("a.BWF", "WAV"),
            ("a.aif", "AIFF"),
            ("a.flac", "FLAC"),
            ("a.mp3", "MP3"),
            ("a.ogg", "OGG"),
            ("a.opus", "OPUS"),
            ("a.mp4", "M4A"),
            ("a.caf", "CAF"),
            ("a.sf2", "SF2"),
            ("a.SF3", "SF3"),
            ("a.txt", ""),
        ] {
            assert_eq!(label(Path::new(name), None), says, "{name}");
        }
    }
}
