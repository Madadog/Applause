//! **The sidebar's browsers of projects, samples and MIDI snippets** — three
//! shelves of the same cupboard.
//!
//! Each lists one kind of file in a folder: projects from the Projects folder
//! and everything below it, with the recent ones wherever they are; sounds from
//! the Imports folder; MIDI files from the Snippets folder, where *Save as
//! MIDI Snippet* puts them. Each has its own folder, order and view, and they
//! are this machine's ([`Remembered`], in the settings), so a browser opens
//! where it was left.
//!
//! The list itself — clicking, hearing, dragging, the arrow keys — is
//! [`crate::gallery`]. The files are found by [`applause_session::library`]
//! and pictured by [`applause_session::thumbs`], both on threads of their own:
//! nothing here waits for a disk, and nothing is looked for until its tab is
//! first on screen.
//!
//! A search is of everything below the folder, whether or not the list is. A
//! SoundFont is gone into like a folder ([`crate::banks`]), and then a search is
//! of what is in it.
//!
//! Sounds can also be in order of what they sound like: their tempo, their key, or how near
//! they are to one of them. [`Ears`] finds that out, only once somebody wants to know.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use applause_model::prefs::Scale;
use applause_model::TrackId;
use applause_session::ears::{self, Ears, Heard, Tuned};
use applause_session::library::{Item, Library, Listing, Part, Request, Shelf};
use applause_session::own_tempo::Fit;
use applause_session::stars::Stars;
use applause_session::thumbs::{self, Picture, Thumbs, Which};
use applause_session::{Preview, Previewing, Sound, Stage, Start, Through};
use egui::{Id, RichText, Ui};
use serde::{Deserialize, Serialize};

use crate::banks;
use crate::clicks::Twice as _;
use crate::gallery::{Asked, Cell, Gallery, Look, View};
use crate::intent::Intent;
use crate::sidebar::{self, Dragged, FileKind, Onto};
use crate::{stars, theme};

/// How loud a preview can be made, in decibels.
pub const VOLUME: std::ops::RangeInclusive<f32> = -36.0..=6.0;

/// What a list is in order of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Name,
    /// When the file was last written, newest first.
    Date,
    /// Shortest first.
    Length,
    /// Of sounds: slowest first.
    Tempo,
    /// Of sounds: those in the song's key first, and then by how many of their notes are not.
    Key,
}

impl Sort {
    pub const ALL: [Sort; 5] = [Sort::Name, Sort::Date, Sort::Length, Sort::Tempo, Sort::Key];

    /// Whether it is by what was heard, which only goes for sounds.
    pub fn is_heard(self) -> bool {
        matches!(self, Sort::Tempo | Sort::Key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Sort::Name => "Name",
            Sort::Date => "Date",
            Sort::Length => "Length",
            Sort::Tempo => "Tempo",
            Sort::Key => "Key",
        }
    }
}

/// How one browser was left.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// The folder it is in, if it is not where it starts.
    pub dir: Option<PathBuf>,
    pub sort: Sort,
    /// The other way round.
    pub reversed: bool,
    /// Whether it lists what is below the folder as well. Unset, projects do
    /// and the rest do not.
    pub deep: Option<bool>,
    pub view: View,
}

/// What this machine remembers about the browsers, in its settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    pub projects: Place,
    pub samples: Place,
    pub midi: Place,
    /// The Files tab, which keeps its own folder: only the view is read.
    pub files: Place,
    /// Play what the pointer rests on.
    pub autoplay: bool,
    /// How loud previews are.
    pub volume_db: f32,
    /// Begin on the next bar while the song plays, in step with it.
    pub in_time: bool,
    /// Play a sample that is a loop at the song's tempo, and have it so where it is dropped.
    pub fit: bool,
    /// And in its key, where it has one.
    pub fit_key: bool,
    /// Play notes round and round.
    pub looped: bool,
    /// Play notes on the selected track's instrument, rather than one of the
    /// preview's own.
    pub on_track: bool,
    /// Put each sound that is clicked or stepped to in the place of the one selected. Off at
    /// every start: it changes the song.
    #[serde(skip)]
    pub in_place: bool,
    /// Folders to have at hand.
    pub starred: Vec<PathBuf>,
    /// The library of loops.
    pub loops: crate::loops::Memory,
}

impl Default for Remembered {
    fn default() -> Self {
        Self {
            // The newest first, because the one wanted is usually the last
            // one worked on.
            projects: Place {
                sort: Sort::Date,
                ..Place::default()
            },
            samples: Place::default(),
            midi: Place::default(),
            files: Place::default(),
            autoplay: false,
            volume_db: -6.0,
            in_time: true,
            fit: true,
            fit_key: true,
            looped: true,
            on_track: false,
            in_place: false,
            starred: Vec::new(),
            loops: Default::default(),
        }
    }
}

impl Remembered {
    pub fn place(&self, shelf: Shelf) -> &Place {
        match shelf {
            Shelf::Projects => &self.projects,
            Shelf::Samples => &self.samples,
            Shelf::Midi => &self.midi,
        }
    }

    pub fn place_mut(&mut self, shelf: Shelf) -> &mut Place {
        match shelf {
            Shelf::Projects => &mut self.projects,
            Shelf::Samples => &mut self.samples,
            Shelf::Midi => &mut self.midi,
        }
    }

    /// What a sample loop is brought to, in a song in the key `scale`.
    pub fn fitting(&self, scale: Option<Scale>) -> Fit {
        match scale.filter(|_| self.fit_key) {
            _ if !self.fit => Fit::No,
            Some(scale) => Fit::Key(scale),
            None => Fit::Tempo,
        }
    }

    /// What to do for `sound` to be heard: on its own, or in the song if it was `meant`, and
    /// not only pointed at.
    pub fn hear(&self, sound: Sound, meant: bool, track: Option<TrackId>, scale: Option<Scale>) -> Intent {
        let file = match &sound {
            Sound::Audio(path) if self.in_place && meant => Some(path.clone()),
            _ => None,
        };
        let preview = self.preview(sound, track, scale);
        match file {
            Some(path) => Intent::InPlace(path, Box::new(preview)),
            None => Intent::Preview(Some(preview)),
        }
    }

    /// The request that plays `sound` the way these settings say, with `track`
    /// selected and the song in the key `scale`. Any browser of things to hear asks with this, so that one set
    /// of choices goes for all of them.
    pub fn preview(&self, sound: Sound, track: Option<TrackId>, scale: Option<Scale>) -> Preview {
        let notes = matches!(sound, Sound::Midi(_) | Sound::Phrase(_) | Sound::Band(_));
        // A project's few seconds are at its own tempo, from the middle of a
        // bar as often as not: there is nothing to line up.
        let in_time = self.in_time && !matches!(sound, Sound::Project(_));
        Preview {
            through: match track {
                Some(track) if notes && self.on_track => Through::Track {
                    track,
                    alone: false,
                },
                _ => Through::Own,
            },
            start: match in_time {
                true => Start::Bar,
                false => Start::Now,
            },
            looped: notes && self.looped,
            fit: match sound {
                Sound::Audio(_) => self.fitting(scale),
                _ => Fit::No,
            },
            gain_db: self.volume_db,
            ..Preview::of(sound)
        }
    }
}

/// What a browser is drawn against.
pub struct Live<'a> {
    pub remembered: &'a mut Remembered,
    /// Where this one starts, and whether that is a folder somebody chose for
    /// it rather than a guess.
    pub home: (PathBuf, bool),
    /// Other places to go, by name.
    pub places: &'a [(String, PathBuf)],
    /// The recent projects.
    pub recent: &'a [PathBuf],
    pub now: Option<&'a Previewing>,
    /// The selected track.
    pub track: Option<TrackId>,
    /// The song's key, if it was told one.
    pub scale: Option<Scale>,
}

/// The menu of a sound: what there is to do with it, each [`Onto`] of [`PUT`], and then a
/// look for others.
const SOUND: &[&str; 4] = &[
    "Put on a New Track",
    "Play It from a Sampler",
    "Cut into Pads at Its Hits",
    "More Like This",
];
pub(crate) const PUT: [Onto; 3] = [
    Onto::NewTrack { at: None },
    Onto::Sampler { cut: false },
    Onto::Sampler { cut: true },
];
/// The menu of a sound where there is no looking for others.
pub(crate) const TO_PUT: &[&str] = &[SOUND[0], SOUND[1], SOUND[2]];
/// How often a list is put in order anew while its sounds are being listened to, in seconds:
/// seldom enough to click on something.
const SETTLES: f64 = 1.5;

/// The order a listing is shown in: which listing, the search, and the sort.
type Ordering = (u64, String, Sort, bool, banks::Only, Option<Scale>, Option<Which>, u64);

/// The shelves' own state. What outlives the window is [`Remembered`].
#[derive(Default)]
pub struct Shelves {
    library: Library,
    listing: Option<Listing>,
    /// Counts listings, to know when the order is out of date.
    serial: u64,
    /// What was last looked for.
    asked: Option<Request>,
    /// Indices into the listing, as shown.
    order: Vec<usize>,
    ordered: Option<Ordering>,
    pub gallery: Gallery,
    /// The marked file, so the mark stays on it when the list changes.
    marked: Option<PathBuf>,
    /// What is known of the starred folders, for the Files tab as well.
    pub stars: Stars,
    /// Whether all of them are shown, when there are many.
    pub all_stars: bool,
    /// Which of what is in a SoundFont is listed, there as well.
    pub only: banks::Only,
    /// What the sounds are like.
    pub ears: Ears,
    /// The sound that the list is in order of being like, and its name.
    alike: Option<(Which, String)>,
    /// How much was heard when the list was last put in order, and when that was.
    settled: (u64, f64),
    /// The listing that was last given to be listened to, and the sound to be like.
    listened: Option<(u64, Option<Which>)>,
}

impl Shelves {
    /// Look at the folder again.
    pub fn refresh(&mut self) {
        self.asked = None;
        self.stars.again();
    }

    /// Whether a folder is still being read.
    pub fn is_busy(&self) -> bool {
        self.library.is_busy() || self.ears.waiting() > 0
    }

    /// Show everything below where the sounds are, in order of how like `which` it is.
    pub fn show_like(&mut self, which: Which, name: String) {
        self.alike = Some((which, name));
        self.settled = (0, f64::NEG_INFINITY);
        self.gallery.at = None;
        self.marked = None;
        self.gallery.top();
    }

    /// The names being shown, in order. For a test.
    pub fn shown(&self) -> Vec<String> {
        let Some(l) = &self.listing else {
            return Vec::new();
        };
        self.order
            .iter()
            .map(|&i| l.items[i].name.clone())
            .collect()
    }

    /// Draw `shelf`'s browser, below the tabs and the search.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        shelf: Shelf,
        search: &mut String,
        thumbs: &mut Thumbs,
        mut live: Live<'_>,
        out: &mut Vec<Intent>,
    ) {
        self.starred(ui, shelf, search, &mut live);
        self.header(ui, shelf, search, &mut live, out);
        if shelf != Shelf::Samples {
            self.alike = None;
        }
        let place = live.remembered.place(shelf).clone();
        let words = crate::sidebar::words(search);
        let at_home = place.dir.is_none();
        let dir = place.dir.clone().unwrap_or_else(|| live.home.0.clone());
        let is_bank = applause_session::banks::is_bank(&dir);
        let request = Request {
            shelf,
            deep: !is_bank
                && (!words.is_empty() || self.alike.is_some() || self.deep(shelf, &place, &live)),
            also: match shelf {
                Shelf::Projects if at_home => live.recent.to_vec(),
                _ => Vec::new(),
            },
            lengths: place.sort == Sort::Length,
            dir,
        };
        if self.asked.as_ref() != Some(&request) {
            // Another folder is another list; the same one read again, or
            // searched, is not.
            let same = |r: &Request| (r.shelf, &r.dir) == (request.shelf, &request.dir);
            if !self.asked.as_ref().is_none_or(same) {
                self.listing = None;
                self.ordered = None;
                self.marked = None;
                self.gallery.reset();
            }
            self.library.ask(request.clone());
            self.asked = Some(request);
        }
        if let Some(listing) = self.library.poll() {
            self.listing = Some(listing);
            self.serial += 1;
        }
        self.listen(ui, shelf, &place);
        self.arrange(search, &words, &place, live.scale);

        let count = self.order.len();
        let busy = self.library.is_busy();
        let hears = shelf == Shelf::Samples && (place.sort.is_heard() || self.alike.is_some());
        if hears && self.ears.waiting() > 1 {
            let text = format!("listening to {} more", self.ears.waiting());
            ui.label(RichText::new(text).small().color(theme::text_dim()))
                .on_hover_text("Each is listened to once. What it is like is then remembered on this machine");
        }
        let capped = self.listing.as_ref().is_some_and(|l| l.capped);
        if capped {
            let most = applause_session::library::MOST;
            let text = format!("the first {most} of more — search a folder further down");
            ui.label(RichText::new(text).small().color(theme::text_dim()));
        }
        // Where it starts may never have been made.
        let gone = !at_home && self.listing.as_ref().is_some_and(|l| l.gone);
        let wrong = self.listing.as_ref().and_then(|l| l.wrong.as_deref());
        let empty = match (busy, words.is_empty(), shelf) {
            (true, ..) => "looking…",
            _ if self.alike.is_some() && self.ears.waiting() > 0 => "listening…",
            _ if wrong.is_some() => wrong.unwrap_or_default(),
            _ if gone => "this folder is not there now: its disk may not be plugged in",
            (_, false, _) => "nothing matches",
            (_, _, Shelf::Projects) => "no projects here",
            (_, _, Shelf::Samples) => "no sounds here",
            (_, _, Shelf::Midi) => {
                "no MIDI files here — select some notes or a clip, and Save as MIDI Snippet"
            }
        };
        let items = self.listing.as_ref().map_or(&[][..], |l| &l.items);
        let order = &self.order;
        // Read once: a list is dated by one clock.
        let clock = SystemTime::now();
        let starred = &live.remembered.starred;
        let pointed = self.gallery.pointed();
        let ears = &mut self.ears;
        let mut cell = |i: usize| {
            let it = &items[order[i]];
            let mut cell = Cell {
                star: it.folder.then(|| starred.contains(&it.which.path)),
                ..describe(it, shelf, place.sort, clock, thumbs)
            };
            if shelf == Shelf::Samples && sounds(it) {
                // Resting on one is enough to want to know.
                let heard = match pointed == Some(cell.id) {
                    true => ears.get(&it.which),
                    false => ears.known(&it.which).cloned(),
                };
                if let Some(heard) = heard {
                    tell(&mut cell, &heard, place.sort);
                }
            }
            cell
        };
        let verbs = |i: usize| {
            let it = &items[order[i]];
            match it.folder {
                true => banks::verbs(&it.which.path, starred.contains(&it.which.path)),
                false if shelf == Shelf::Samples && sounds(it) => SOUND,
                false => &[],
            }
        };
        let look = Look {
            view: place.view,
            autoplay: live.remembered.autoplay,
            steps: live.remembered.in_place,
            now: live.now,
            empty,
            verbs: &verbs,
            open: None,
        };
        let asked = self.gallery.show(ui, "shelves", look, count, &mut cell);
        self.marked = self
            .gallery
            .at
            .and_then(|i| self.order.get(i))
            .map(|&i| items[i].which.path.clone());
        let (mut go, mut alike) = (None, None);
        for a in asked {
            match a {
                Asked::Verb(i, n) if !items[self.order[i]].folder => {
                    let it = &items[self.order[i]];
                    match PUT.get(n) {
                        Some(&onto) => out.push(Intent::Drop { what: dragged(it, shelf), onto }),
                        None => alike = Some((it.which.clone(), it.name.clone())),
                    }
                }
                Asked::Verb(i, 1) => {
                    let bank = items[self.order[i]].which.path.clone();
                    out.push(Intent::Unpack(bank));
                }
                Asked::Star(i) | Asked::Verb(i, _) => {
                    let dir = &items[self.order[i]].which.path;
                    stars::turn(&mut live.remembered.starred, dir);
                }
                Asked::Use(i) => {
                    let it = &items[self.order[i]];
                    match it.folder {
                        true => go = Some(it.which.path.clone()),
                        false => out.push(Intent::Drop {
                            what: dragged(it, shelf),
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
        if let Some((which, name)) = alike {
            search.clear();
            self.show_like(which, name);
        }
        if let Some(dir) = go {
            self.go(shelf, dir, search, live.remembered, &live.home.0);
        }
    }

    /// Have the sounds listened to, if the list is in order of anything that takes it.
    fn listen(&mut self, ui: &Ui, shelf: Shelf, place: &Place) {
        self.ears.poll();
        if shelf != Shelf::Samples {
            return;
        }
        let wanted = place.sort.is_heard() || self.alike.is_some();
        let asked = wanted.then(|| (self.serial, self.alike.as_ref().map(|(which, _)| which.clone())));
        if self.listened != asked {
            self.listened = asked;
            let items = self.listing.as_ref().filter(|_| wanted).map_or(&[][..], |l| &l.items);
            let first = self.alike.iter().map(|(which, _)| which.clone());
            let all = items.iter().filter(|it| sounds(it)).map(|it| it.which.clone());
            self.ears.ask(first.chain(all));
        }
        let now = ui.input(|i| i.time);
        let edition = self.ears.edition();
        if wanted && self.settled.0 != edition && (self.ears.waiting() == 0 || now - self.settled.1 > SETTLES) {
            self.settled = (edition, now);
        }
    }

    fn deep(&self, shelf: Shelf, place: &Place, live: &Live<'_>) -> bool {
        // A guess at where projects are is as likely as not the whole home
        // folder, which is not for walking without being asked.
        let (home, chosen) = &live.home;
        let chosen = match &place.dir {
            None => *chosen,
            Some(dir) => {
                (*chosen && dir.starts_with(home)) || live.remembered.starred.contains(dir)
            }
        };
        place.deep.unwrap_or(shelf == Shelf::Projects && chosen)
    }

    /// Show another folder.
    pub fn go(
        &mut self,
        shelf: Shelf,
        dir: PathBuf,
        search: &mut String,
        remembered: &mut Remembered,
        home: &Path,
    ) {
        search.clear();
        self.alike = None;
        remembered.place_mut(shelf).dir = (dir != home).then_some(dir);
    }

    /// The starred folders, and going to one.
    fn starred(&mut self, ui: &mut Ui, shelf: Shelf, search: &mut String, live: &mut Live<'_>) {
        let home = live.home.0.clone();
        let place = live.remembered.place(shelf);
        let here = place.dir.clone().unwrap_or_else(|| home.clone());
        let look = stars::Look {
            starred: &live.remembered.starred,
            here: &here,
            shelf: Some(shelf),
            home: (here != home).then(|| first(shelf)),
        };
        match stars::strip(ui, &look, &mut self.stars, &mut self.all_stars) {
            Some(stars::Asked::Go(dir)) => self.go(shelf, dir, search, live.remembered, &home),
            Some(stars::Asked::Home) => {
                self.go(shelf, home.clone(), search, live.remembered, &home);
            }
            Some(stars::Asked::Drop(dir)) => stars::turn(&mut live.remembered.starred, &dir),
            None => {}
        }
    }

    /// Where the list is, and how it is arranged.
    fn header(
        &mut self,
        ui: &mut Ui,
        shelf: Shelf,
        search: &mut String,
        live: &mut Live<'_>,
        out: &mut Vec<Intent>,
    ) {
        let home = live.home.0.clone();
        let place = live.remembered.place(shelf);
        let dir = place.dir.clone().unwrap_or_else(|| home.clone());
        let deep = self.deep(shelf, place, live);
        let bank = banks::opened(&dir);
        let mut to = None;
        ui.horizontal(|ui| {
            let up = ui.small_button("..").on_hover_text("Up one folder");
            if up.clicked() {
                to = dir.parent().map(Path::to_path_buf);
            }
            let starred = live.remembered.starred.contains(&dir);
            let room = ui.available_width() > 150.0;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if stars::button(ui, starred, room) {
                    stars::turn(&mut live.remembered.starred, &dir);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let name = theme::elide(&called(&dir), 20);
                    ui.menu_button(name, |ui| {
                        let mut offer = |ui: &mut Ui, name: &str, path: &Path| {
                            let here = path == dir;
                            let hint = path.display().to_string();
                            if ui
                                .selectable_label(here, name)
                                .on_hover_text(hint)
                                .clicked()
                            {
                                to = Some(path.to_path_buf());
                                ui.close();
                            }
                        };
                        offer(ui, first(shelf), &home);
                        for (name, path) in live.places.iter().filter(|(_, p)| *p != home) {
                            offer(ui, name, path);
                        }
                        if !live.remembered.starred.is_empty() {
                            ui.separator();
                        }
                        let starred = &live.remembered.starred;
                        for (path, name) in starred.iter().zip(stars::named(starred)) {
                            offer(ui, &name, path);
                        }
                    })
                    .response
                    .on_hover_text(dir.display().to_string());
                });
            });
        });
        if let Some(dir) = to {
            self.go(shelf, dir, search, live.remembered, &home);
        }
        if let Some((which, name)) = &self.alike {
            let text = RichText::new(format!("Like {}  ×", theme::elide(name, 24))).small();
            let back = ui
                .selectable_label(true, text)
                .on_hover_text(format!(
                    "The sounds below this folder, those most like {} first. Click for the list as it was",
                    which.path.display()
                ));
            if back.clicked() {
                self.alike = None;
            }
        }
        ui.horizontal(|ui| {
            let alike = self.alike.is_some();
            let place = live.remembered.place_mut(shelf);
            let small = |s: &str| RichText::new(s).small();
            let by = match alike {
                true => "By likeness".into(),
                false => format!("By {}", place.sort.name().to_lowercase()),
            };
            ui.menu_button(
                small(&by),
                |ui| {
                    for sort in Sort::ALL {
                        if sort.is_heard() && shelf != Shelf::Samples {
                            continue;
                        }
                        let is = place.sort == sort && !alike;
                        let hint = match (sort, live.scale) {
                            (Sort::Tempo, _) => "Slowest first. What has none comes last".into(),
                            (Sort::Key, Some(s)) => format!(
                                "Those in {}, the song's key, first, then by how many of their notes are not",
                                s.name()
                            ),
                            (Sort::Key, None) => "From C up, as the song has no key yet".into(),
                            _ => String::new(),
                        };
                        let mut row = ui.selectable_label(is, sort.name());
                        if !hint.is_empty() {
                            row = row.on_hover_text(hint);
                        }
                        if row.clicked() {
                            self.alike = None;
                            place.sort = sort;
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.checkbox(&mut place.reversed, "The other way round");
                },
            )
            .response
            .on_hover_text("What the list is in order of");
            if bank.is_none() {
                let below = ui
                    .selectable_label(deep, small("Subfolders"))
                    .on_hover_text("List everything below this folder, not only what is in it");
                if below.clicked() {
                    place.deep = Some(!deep);
                }
            }
            view_button(ui, &mut place.view);
            let again = ui
                .button(small("Refresh"))
                .on_hover_text("Read the folder again");
            if again.clicked() {
                self.refresh();
            }
        });
        if let Some(bank) = bank {
            banks::strip(ui, &bank, &mut self.only, out);
        }
        ui.separator();
    }

    /// Put the listing in the order it is to be shown in, if it is not.
    fn arrange(&mut self, search: &str, words: &[String], place: &Place, scale: Option<Scale>) {
        let (sort, reversed) = (place.sort, place.reversed);
        let alike = self.alike.as_ref().map(|(which, _)| which.clone());
        let heard = match sort.is_heard() || alike.is_some() {
            true => self.settled.0,
            false => 0,
        };
        let only = self.only;
        let ordering = (self.serial, search.to_owned(), sort, reversed, only, scale, alike, heard);
        if self.ordered.as_ref() == Some(&ordering) {
            return;
        }
        self.ordered = Some(ordering);
        let like = self.alike.as_ref().map(|(which, _)| {
            let of = |w: &Which| self.ears.known(w)?.like.as_ref();
            (of(which), which)
        });
        let items = self.listing.as_ref().map_or(&[][..], |l| &l.items);
        let far = |it: &Item| -> Option<f32> {
            let Some((like, which)) = &like else { return Some(0.0) };
            match it.which == **which {
                // Itself first of all.
                true => Some(-1.0),
                false => Some((*like)?.from(self.ears.known(&it.which)?.like.as_ref()?)),
            }
        };
        let heard = |it: &Item| self.ears.known(&it.which);
        // What has none comes last, whichever way round the rest is.
        let by_heard = |it: &Item| -> (bool, u32, f64) {
            match place.sort {
                Sort::Tempo => match heard(it).and_then(|h| h.tempo) {
                    Some(bpm) => (false, 0, bpm),
                    None => (true, 0, 0.0),
                },
                Sort::Key => match heard(it).and_then(|h| h.tuned) {
                    Some(t) => (false, scale.map_or(0, |s| t.outside(s)), in_order(t)),
                    None => (true, 0, 0.0),
                },
                _ => (false, 0, 0.0),
            }
        };
        // Worked out once each rather than once a comparison.
        let mut keyed: Vec<(String, usize, f32, (bool, u32, f64))> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| words.is_empty() || rank(it) != Rank::Folder)
            .filter(|(_, it)| self.only.takes(it.part))
            .filter(|(_, it)| like.is_none() || sounds(it))
            .filter_map(|(i, it)| Some((it.name.to_lowercase(), i, far(it)?, by_heard(it))))
            .filter(|(name, i, ..)| {
                words.is_empty() || {
                    let place = items[*i].below.to_lowercase();
                    let Item { which, part, .. } = &items[*i];
                    let is = |w: &String| {
                        let named = name.contains(w) || place.contains(w);
                        named || sidebar::of_kind(&which.path, w) || banks::is_said_of(*part, w)
                    };
                    words.iter().all(is)
                }
            })
            .collect();
        keyed.sort_by(|(a, i, far, heard), (b, j, further, other)| {
            let (x, y) = (&items[*i], &items[*j]);
            let by_name = a.cmp(b).then_with(|| x.which.path.cmp(&y.which.path));
            if like.is_some() {
                return far.total_cmp(further).then(by_name);
            }
            let within = match place.sort {
                Sort::Tempo | Sort::Key => {
                    let (x, y) = (heard, other);
                    x.1.cmp(&y.1).then(x.2.total_cmp(&y.2)).then(by_name)
                }
                Sort::Name => by_name,
                Sort::Date => y.which.modified.cmp(&x.which.modified).then(by_name),
                Sort::Length => {
                    let long = |it: &Item| it.seconds.unwrap_or(f32::INFINITY);
                    long(x).total_cmp(&long(y)).then(by_name)
                }
            };
            // Folders first, whichever way round the rest is.
            rank(x).cmp(&rank(y)).then(heard.0.cmp(&other.0)).then(match place.reversed {
                true => within.reverse(),
                false => within,
            })
        });
        self.order = keyed.into_iter().map(|(_, i, ..)| i).collect();
        let marked = self.marked.as_ref();
        self.gallery.at = marked.and_then(|m| {
            let mut shown = self.order.iter();
            shown.position(|&i| items[i].which.path == *m)
        });
    }
}

/// What comes before what in a list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Folder,
    Bank,
    Instrument,
    File,
}

fn rank(it: &Item) -> Rank {
    match it.part {
        Some(Part::Instrument(_)) => Rank::Instrument,
        _ if !it.folder => Rank::File,
        _ if applause_session::banks::is_bank(&it.which.path) => Rank::Bank,
        _ => Rank::Folder,
    }
}

/// Whether it is something to listen to: a recording, in a file or in a SoundFont.
fn sounds(it: &Item) -> bool {
    !it.folder && !matches!(it.part, Some(Part::Instrument(_)))
}

/// Where a note or a key comes among the others: by its root from C, the keys before the notes.
fn in_order(t: Tuned) -> f64 {
    let kind = match t {
        Tuned::Key(k) => f64::from(u8::from(k.minor)) * 0.1,
        Tuned::Note(note) => 0.2 + f64::from(note) / 1000.0,
    };
    f64::from(t.root()) + kind
}

/// Put what was heard on a cell: beside its name what the list is in order of, and the rest
/// under its picture.
fn tell(cell: &mut Cell, heard: &Heard, sort: Sort) {
    match sort {
        Sort::Tempo => cell.note = heard.tempo.map_or_else(String::new, |t| format!("{} bpm", ears::round(t))),
        Sort::Key => cell.note = heard.tuned.map_or_else(String::new, Tuned::short),
        _ => {}
    }
    let facts = heard.facts();
    cell.more = match (facts.is_empty(), cell.more.is_empty()) {
        (true, _) => return,
        (_, true) => facts,
        _ => format!("{facts}, {}", cell.more),
    };
}

/// The button that changes between rows and tiles.
pub fn view_button(ui: &mut Ui, view: &mut View) {
    let button = ui
        .button(RichText::new(view.name()).small())
        .on_hover_text("Change between a list, tiles and large tiles");
    if button.clicked() {
        *view = view.next();
    }
}

/// What the folder a browser starts in is called.
fn first(shelf: Shelf) -> &'static str {
    match shelf {
        Shelf::Projects => "Projects",
        Shelf::Samples => "Samples",
        Shelf::Midi => "Snippets",
    }
}

/// A folder by its own name, or by its whole path for one that has none.
pub(crate) fn called(dir: &Path) -> String {
    dir.file_name().map_or_else(
        || dir.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn dragged(it: &Item, shelf: Shelf) -> Dragged {
    Dragged::File {
        path: it.which.path.clone(),
        kind: match shelf {
            Shelf::Projects => FileKind::Project,
            Shelf::Samples if matches!(it.part, Some(Part::Instrument(_))) => FileKind::Instrument,
            Shelf::Samples => FileKind::Audio,
            Shelf::Midi => FileKind::Midi,
        },
    }
}

/// What a click on a file plays. A SoundFont is gone into instead, and what is
/// in it plays.
pub fn sound_of(path: &Path, kind: FileKind) -> Option<Sound> {
    let path = path.to_path_buf();
    Some(match kind {
        FileKind::Project => Sound::Project(path),
        FileKind::Audio => Sound::Audio(path),
        FileKind::Midi => Sound::Midi(path),
        FileKind::Instrument => Sound::Instrument(path),
        FileKind::SoundFont | FileKind::Sfz | FileKind::Foreign => return None,
    })
}

fn describe(it: &Item, shelf: Shelf, sort: Sort, clock: SystemTime, thumbs: &mut Thumbs) -> Cell {
    let id = Id::new(("shelf", &it.which.path));
    if it.folder {
        return match rank(it) {
            Rank::Bank => banks::bank(id, &it.which.path, &it.name),
            _ => Cell::folder(id, &it.name),
        };
    }
    if let Some(part) = it.part {
        let picture = thumbs.get(&it.which);
        return banks::cell(id, &it.which.path, &it.name, part, picture);
    }
    let what = dragged(it, shelf);
    let Dragged::File { path, kind } = &what else {
        unreachable!("a file was just made")
    };
    let sound = sound_of(path, *kind);
    let picture = thumbs.get(&it.which);
    let age = || {
        let t = it.which.modified?;
        Some(crate::recent::age(t, clock))
    };
    Cell {
        id,
        name: it.name.clone(),
        note: match sort {
            Sort::Date => age().unwrap_or_default(),
            _ => long(picture.as_deref()).unwrap_or_default(),
        },
        // The other shelves have one kind each.
        kind: match shelf {
            Shelf::Samples => sidebar::label(path, picture.as_deref()).into(),
            _ => "".into(),
        },
        more: it.below.clone(),
        folder: false,
        is_instrument: false,
        sound: match picture.as_deref() {
            // Nothing to play, and known not to be.
            Some(Picture::Song(s)) if !s.has_preview => None,
            Some(Picture::Broken(_)) => None,
            _ => sound,
        },
        picture,
        drag: Some(what),
        star: None,
    }
}

/// How long a thing is, in the least room that says so.
pub fn long(picture: Option<&Picture>) -> Option<String> {
    match picture? {
        Picture::Roll(r) => {
            let bars = r.beats / 4.0;
            Some(match bars <= 1.0 {
                true => "1 bar".into(),
                false => format!("{} bars", bars.ceil()),
            })
        }
        p => p.seconds().map(thumbs::length),
    }
}

/// The strip along the bottom of every tab that can be heard: what is playing,
/// and how things are played. A loop is always in time, and always goes round:
/// `loops` says it is those that are listed, and `sounds` that they can go in the place of one that is selected.
pub fn controls(
    ui: &mut Ui,
    remembered: &mut Remembered,
    loops: bool,
    sounds: bool,
    now: Option<&Previewing>,
    out: &mut Vec<Intent>,
) {
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        let playing = now.filter(|n| !matches!(n.stage, Stage::Failed(_)));
        let stop = ui
            .add_enabled(playing.is_some(), egui::Button::new("Stop").small())
            .on_hover_text("Stop the preview (Escape, or click what is playing again)");
        if stop.clicked() {
            out.push(Intent::Preview(None));
        }
        let name = |s: &Sound| match s {
            Sound::Audio(p) | Sound::Instrument(p) | Sound::Midi(p) | Sound::Project(p) => {
                called(p)
            }
            Sound::Phrase(_) => "a loop".into(),
            Sound::Band(b) => crate::loops::called(&b.name),
        };
        let (text, colour) = match now {
            None => (
                "click to hear, double-click to use".into(),
                theme::text_dim(),
            ),
            Some(n) => match &n.stage {
                Stage::Failed(why) => (why.clone(), theme::playhead()),
                Stage::Loading => (format!("reading {}", name(&n.sound)), theme::text_dim()),
                Stage::Waiting => (
                    format!("{} on the next bar", name(&n.sound)),
                    theme::text_dim(),
                ),
                Stage::Playing => match n.was {
                    Some(was) => {
                        let own = (was.bpm * 100.0).round() / 100.0;
                        let moved = was.in_words().map_or_else(String::new, |by| format!(", {by}"));
                        (format!("{}, {own} bpm, at the song's{moved}", name(&n.sound)), theme::text())
                    }
                    None => (name(&n.sound), theme::text()),
                },
            },
        };
        let label = egui::Label::new(RichText::new(text.clone()).small().color(colour));
        ui.add(label.truncate()).on_hover_text(text);
    });
    if sounds {
        ui.checkbox(&mut remembered.in_place, "Replace the selected one").on_hover_text(
            "Put each sound you click, or step to with the arrow keys, where the selected audio \
             clip has its own, or the pad picked in the sampler, to hear it in the song. However \
             many you try, one undo takes it back",
        );
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut remembered.autoplay, "Autoplay")
            .on_hover_text("Play whatever the pointer rests on");
        ui.menu_button(RichText::new("How…").small(), |ui| {
            if !loops {
                ui.checkbox(
                    &mut remembered.in_time,
                    "Start on the bar, in time with the song",
                )
                .on_hover_text("While the song plays. Stopped, a preview starts at once");
                ui.checkbox(&mut remembered.fit, "Sample loops at the song's tempo")
                    .on_hover_text(
                        "One whose name or file says its tempo, or that is heard to be some \
                         bars long, goes round at the song's tempo and its own pitch, and is \
                         like that where you drop it. Other sounds are left as they are",
                    );
                ui.add_enabled_ui(remembered.fit, |ui| {
                    ui.checkbox(&mut remembered.fit_key, "And in its key").on_hover_text(
                        "A loop that is in another key is moved to the song's, by as few semitones \
                         as will do. The song's key is the scale chosen in the piano roll, or else \
                         what its notes are in there. Drums, and what goes with the key already, \
                         stay as they are",
                    );
                });
                ui.checkbox(&mut remembered.looped, "Loop notes");
            }
            ui.checkbox(&mut remembered.on_track, "Play notes on the selected track")
                .on_hover_text(
                    "Through its instrument and effects, as they would sound there. \
                     Off, the drum machine for drums and a synth for the rest",
                );
        })
        .response
        .on_hover_text("How previews are played");
        ui.spacing_mut().slider_width = ui.available_width().min(80.0) - 4.0;
        let volume = egui::Slider::new(&mut remembered.volume_db, VOLUME).show_value(false);
        let resp = ui.add(volume);
        let says = format!("Preview volume: {:.1} dB", remembered.volume_db);
        crate::a11y::slider(&resp, "Preview volume", remembered.volume_db as f64);
        if resp.twice() {
            remembered.volume_db = Remembered::default().volume_db;
        }
        resp.on_hover_text(says);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_session::Phrase;
    use std::sync::Arc;

    #[test]
    fn one_set_of_choices_says_how_anything_is_heard() {
        let phrase = Sound::Phrase(Arc::new(Phrase::default()));
        let track = Some(TrackId(3));
        let mut r = Remembered::default();
        let p = r.preview(phrase.clone(), track, None);
        assert_eq!(
            (p.through, p.start, p.looped),
            (Through::Own, Start::Bar, true)
        );
        r.on_track = true;
        r.in_time = false;
        let p = r.preview(phrase.clone(), track, None);
        assert!(matches!(
            p.through,
            Through::Track {
                track: TrackId(3),
                ..
            }
        ));
        assert_eq!(p.start, Start::Now);
        assert_eq!(r.preview(phrase, None, None).through, Through::Own);
        // Audio is itself, and goes round only once.
        r.in_time = true;
        let p = r.preview(Sound::Audio("a.wav".into()), track, None);
        assert_eq!(
            (p.through, p.start, p.looped),
            (Through::Own, Start::Bar, false)
        );
        let p = r.preview(Sound::Project("a.applause".into()), track, None);
        assert_eq!(p.start, Start::Now);
    }

    #[test]
    fn what_is_remembered_survives_being_written_down_and_an_old_file() {
        let mut r = Remembered::default();
        r.midi.view = View::Large;
        r.samples.dir = Some("/samples".into());
        r.starred.push("/kits".into());
        let text = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Remembered>(&text).unwrap(), r);
        assert_eq!(
            serde_json::from_str::<Remembered>("{}").unwrap(),
            Remembered::default()
        );
    }
}
