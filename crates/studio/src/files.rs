//! **The file browser** — choosing a path with the mouse.
//!
//! # The action says what shape the answer is
//!
//! An action that wants a path declares an
//! [`applause_edit::action::Picking`]: existing or new, file or directory,
//! these extensions, this button label. A client with one text field ignores
//! it and still works — the CLI does — and this one draws a browser. So no list
//! of action ids lives here: a new path verb opens this window, with the right
//! filter and button, as soon as it is registered.
//!
//! # One field, two jobs
//!
//! The name field at the bottom is also the *typed path* field. Clicking a row
//! fills it in; typing an absolute path into it overrides the listing entirely.
//! There is only one thing to read to know what Enter will do.
//!
//! # A directory is usually a place and sometimes an answer
//!
//! A `.applause` package is a zip *or* a folder with the same name, so a folder
//! called `Song.applause` must be openable, not enterable. The rule is
//! [`Picking::matches`] and it needs no special case for projects: a directory
//! whose extension is one the action asked for is a thing to choose, and every
//! other directory is a place to look in.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::{Key, RichText, Ui};

use applause_edit::action::Picking;

use crate::clicks::Twice as _;
use crate::guard::Pending;
use crate::theme;

/// How wide the window opens. Wide enough for a long path, narrow enough to
/// leave the arrangement visible behind it.
const WIDTH: f32 = 560.0;
/// How tall the listing gets before it scrolls.
const LIST_H: f32 = 300.0;

/// One thing in the listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// A directory that is itself the answer — see the module note.
    pub project: bool,
}

/// A browser that is open, and what it is choosing for.
pub struct Files {
    /// The action waiting for a path. Run again with the answer as its value.
    pub action: String,
    /// The window's title — the action's own, so "Bounce to WAV" is what the
    /// menu said it would be.
    pub title: String,
    pub picking: Picking,
    /// Where the listing is looking.
    dir: PathBuf,
    /// The name field, which is also the typed-path field.
    pub name: String,
    /// The name a save started with. Restored whenever navigating consumes the
    /// field, because entering a folder to save into must not leave the
    /// *folder's* name in the box for the file about to be written.
    proposal: String,
    /// The listing, read when [`Self::dir`] changes and **not** every frame.
    entries: Vec<Entry>,
    /// The others that are chosen besides, where several can be: rows of the listing.
    others: BTreeSet<String>,
    /// Why the last thing the user tried did not work.
    error: Option<String>,
    /// What to do once the action this window is for has succeeded. Set when
    /// the browser was opened by [`crate::guard`], for "save, then close".
    pub then: Option<Pending>,
    /// Folders to jump to in one click, by name: the default folders set in
    /// Preferences.
    pub places: Vec<(String, PathBuf)>,
    /// Set when the browser is choosing one of those default folders, from
    /// Preferences, rather than a path for an action.
    pub setting: Option<crate::settings::Folder>,
    /// Set when it is choosing a recording for this processor to play.
    pub sound: Option<applause_model::ids::ProcessorId>,
    /// Set when it is choosing the file for this: see
    /// [`crate::intent::Intent::AskWithFile`].
    pub ask: Option<applause_edit::action::Request>,
    /// Set when it is choosing where the samples of this SoundFont go.
    pub unpack: Option<PathBuf>,
    /// The song is to be written there — see [`crate::export`].
    pub export: Option<applause_session::Export>,
    /// It is the cover of what is exported.
    pub cover: bool,
    /// Whether what is saved in the browser is downloaded as well.
    #[cfg(target_os = "emscripten")]
    download: bool,
}

/// What the browser decided this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Chose {
    /// Still open.
    Nothing,
    /// Closed without choosing.
    Cancelled,
    /// Run the action with this.
    Path(PathBuf),
    /// Run it with these, for one that takes several.
    Many(Vec<PathBuf>),
}

impl Files {
    /// Open a browser for `action`, starting where `near` is (its parent, if it
    /// names a file) and offering `stem` as the name of a new file.
    pub fn new(
        action: &str,
        title: &str,
        picking: Picking,
        near: Option<&Path>,
        stem: &str,
    ) -> Self {
        let dir = start_dir(near);
        let name = match (
            picking.saving,
            picking.directory,
            picking.extensions.first(),
        ) {
            // Naming a file: offer this project's name with the right extension
            // on it, so Save As on `Song.applause` proposes `Song.wav` for a
            // bounce rather than an empty field.
            (true, false, Some(ext)) => format!("{stem}.{ext}"),
            _ => String::new(),
        };
        let mut files = Self {
            action: action.to_string(),
            title: title.trim_end_matches('…').to_string(),
            picking,
            dir,
            proposal: name.clone(),
            name,
            entries: Vec::new(),
            others: BTreeSet::new(),
            error: None,
            then: None,
            places: Vec::new(),
            setting: None,
            sound: None,
            ask: None,
            unpack: None,
            export: None,
            cover: false,
            #[cfg(target_os = "emscripten")]
            download: true,
        };
        files.reread();
        files
    }

    /// Offer `stem` as the name of a new file instead, as far as a file can be
    /// called that.
    pub fn propose(&mut self, stem: &str) {
        if let Some(ext) = self.picking.extensions.first() {
            self.proposal = format!("{}.{ext}", stem.replace(['/', '\\', ':'], "_"));
            self.name = self.proposal.clone();
        }
    }

    /// Start in `dir` instead, if it is a folder that is there. A default
    /// folder that has since been deleted is not an error worth a window: the
    /// browser stays where it would have been.
    pub fn start_in(&mut self, dir: &Path) {
        if dir.is_dir() {
            self.go(dir.to_path_buf());
        }
    }

    /// The directory being listed.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Look in `dir` instead, and put the name field back to what it proposes —
    /// the row that was clicked belongs to the directory being left.
    ///
    /// An absolute name is kept: it is a path the user typed, and it means the
    /// same thing wherever the listing happens to be pointing.
    pub fn go(&mut self, dir: PathBuf) {
        self.dir = dir;
        if !Path::new(&self.name).is_absolute() {
            self.name = self.proposal.clone();
        }
        self.error = None;
        self.others.clear();
        self.reread();
    }

    /// A row pressed, where several can be chosen: with Ctrl one more or one less, with
    /// Shift all from the last one to it, else it alone.
    pub fn choose(&mut self, name: &str, more: bool, all_to: bool) {
        let files: Vec<&str> = self.entries.iter().filter(|e| !e.dir).map(|e| &*e.name).collect();
        let place = |n: &str| files.iter().position(|f| *f == n);
        let (was, here) = (place(&self.name), place(name));
        match (was, here) {
            (Some(a), Some(b)) if all_to => {
                let all = files[a.min(b)..=a.max(b)].iter().map(|f| f.to_string());
                self.others = all.filter(|f| *f != self.name).collect();
            }
            // The one in the field is let go of, and another is put there.
            (Some(_), Some(_)) if more && self.name == name => {
                self.name = self.others.pop_first().unwrap_or_default();
            }
            (Some(_), Some(_)) if more => {
                if !self.others.remove(name) {
                    self.others.insert(name.into());
                }
            }
            _ => {
                self.others.clear();
                self.name = name.into();
            }
        }
        self.error = None;
    }

    /// Every file of the listing.
    pub fn choose_all(&mut self) {
        let mut files = self.entries.iter().filter(|e| !e.dir).map(|e| e.name.clone());
        self.name = files.next().unwrap_or_default();
        self.others = files.collect();
    }

    /// All that are chosen, in the order of the listing.
    fn chosen(&self) -> Vec<PathBuf> {
        let all = self.entries.iter().filter(|e| e.name == self.name || self.others.contains(&e.name));
        all.map(|e| self.dir.join(&e.name)).collect()
    }

    /// Up one level. The root is its own parent, so this is a no-op there
    /// rather than an empty listing.
    pub fn up(&mut self) {
        if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
            self.go(parent);
        }
    }

    /// What the name field currently names, before any rule is applied to it.
    ///
    /// One join covers every case: `join` with an **absolute** path returns
    /// that path, so typing a full one overrides the listing, and joining an
    /// **empty** name gives the directory itself — "this folder" to a
    /// directory pick.
    fn resolved(&self) -> PathBuf {
        self.dir.join(self.name.trim())
    }

    /// The file that would be written or read: with the extension the action
    /// asked for, if it was left off.
    fn target(&self) -> PathBuf {
        let target = self.resolved();
        match self.picking.saving {
            true if !self.picking.matches(self.name.trim()) => {
                match self.picking.extensions.first() {
                    Some(ext) => target.with_file_name(format!("{}.{ext}", file_name(&target))),
                    None => target,
                }
            }
            // Opening `Song` when `Song.applause` is what is there. Only when
            // the plain name is not itself a file, so a real extensionless file
            // still wins.
            false if !target.exists() => extended(&target, self.picking.extensions),
            _ => target,
        }
    }

    /// Try to accept what is in the field.
    ///
    /// Three rules, in order:
    ///
    /// 1. A **directory that is not the kind of thing being picked** is a place:
    ///    go there. So double-clicking a folder navigates and double-clicking
    ///    `Song.applause/` opens it.
    /// 2. A **save** gets the extension the action asked for if it has none,
    ///    so `Song` is saved as a file the browser will list again.
    /// 3. An **open** must name something that is there — refused here, with
    ///    the listing still on screen.
    pub fn accept(&mut self) -> Option<PathBuf> {
        let name = self.name.trim().to_string();
        if self.picking.directory {
            // An empty name resolves to the directory being listed — see
            // [`Self::resolved`].
            let target = self.resolved();
            if !target.is_dir() {
                self.error = Some(format!("{} is not a directory", show(&target)));
                return None;
            }
            return Some(target);
        }
        if name.is_empty() {
            self.error = Some("nothing chosen".into());
            return None;
        }

        let target = self.resolved();
        if target.is_dir() && !self.picking.matches(&name) {
            self.go(target);
            return None;
        }
        let target = self.target();
        if !self.picking.saving && !target.exists() {
            self.error = Some(format!("{} is not there", show(&target)));
            return None;
        }
        Some(target)
    }

    /// Whether accepting would write over something that is already there.
    pub fn overwrites(&self) -> bool {
        let named = !self.name.trim().is_empty();
        let folder = self.resolved().is_dir() && !self.picking.matches(self.name.trim());
        self.picking.saving && !self.picking.directory && named && !folder && self.target().exists()
    }

    /// Whether something is made that could be downloaded: not when it is only a
    /// folder that is chosen, and not the many samples of a SoundFont.
    #[cfg(target_os = "emscripten")]
    fn gives(&self) -> bool {
        self.picking.saving && self.setting.is_none() && self.unpack.is_none()
    }

    /// In a browser these are the page's own files, so here is the way from the
    /// computer's and to them.
    #[cfg(target_os = "emscripten")]
    fn computer(&mut self, ui: &mut Ui) {
        use crate::web::files;
        if self.picking.saving {
            if self.gives() {
                let what = if self.picking.directory { "them" } else { "it" };
                let label = format!("Download {what} to this computer too");
                ui.checkbox(&mut self.download, label);
            }
            return;
        }
        let new = files::arrived();
        if !new.is_empty() {
            self.reread();
            self.error = None;
            if let [only] = &new[..] {
                self.name = only.clone();
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Add from This Computer…").clicked() {
                files::fetch(&self.dir, self.picking.extensions);
            }
            let chosen = self.target();
            let there = !self.name.trim().is_empty() && chosen.is_file();
            if ui.add_enabled(there, egui::Button::new("Download")).clicked() {
                files::give(&chosen);
            }
        });
    }

    /// Read the directory. Directories first, then files the action would take,
    /// each alphabetically and case-insensitively; dotfiles are not shown.
    fn reread(&mut self) {
        self.entries.clear();
        let read = match std::fs::read_dir(&self.dir) {
            Ok(read) => read,
            Err(e) => {
                self.error = Some(format!("{}: {e}", show(&self.dir)));
                return;
            }
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let dir = entry.file_type().is_ok_and(|t| t.is_dir());
            let wanted = self.picking.extensions.is_empty() || self.picking.matches(&name);
            // In directory mode the files are noise: nothing about them can be
            // chosen and they would bury the folders.
            if !dir && (self.picking.directory || !wanted) {
                continue;
            }
            let project = dir && wanted && !self.picking.directory;
            self.entries.push(Entry { name, dir, project });
        }
        self.entries
            .sort_by_key(|e| (!e.dir, e.name.to_lowercase()));
    }

    /// Draw it. The caller owns whether the window exists, as everywhere else
    /// in this crate.
    pub fn show(&mut self, ui: &mut Ui) -> Chose {
        let mut out = Chose::Nothing;
        let mut open = true;
        let screen = ui.ctx().viewport_rect();

        egui::Window::new(&self.title)
            // Its title can be that of the window it was asked for from.
            .id(egui::Id::new("files"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .min_width(WIDTH)
            .max_width(WIDTH)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(screen.center() - egui::vec2(0.0, screen.height() * 0.35))
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    // `..`, not an arrow glyph: `↑`, `📁` and `📦` are not in
                    // egui's bundled fonts and render as tofu.
                    if ui.button("..").on_hover_text("up one folder").clicked() {
                        self.up();
                    }
                    let mut jump = None;
                    for (name, dir) in &self.places {
                        let here = *dir == self.dir;
                        if ui
                            .selectable_label(here, name.as_str())
                            .on_hover_text(show(dir))
                            .clicked()
                        {
                            jump = Some(dir.clone());
                        }
                    }
                    if let Some(dir) = jump {
                        self.start_in(&dir);
                    }
                    ui.label(
                        RichText::new(show(&self.dir))
                            .monospace()
                            .small()
                            .color(theme::text_dim()),
                    );
                });
                ui.separator();

                let mut navigate = None;
                let mut accept = false;
                egui::ScrollArea::vertical()
                    .max_height(LIST_H)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for entry in &self.entries {
                            // A trailing `/` means "you can go in here", as
                            // with `ls -F`. A package *folder* does not get
                            // one: it is a thing to choose, like the
                            // single-file form it could equally have been.
                            let label = match entry.dir && !entry.project {
                                true => format!("{}/", entry.name),
                                false => entry.name.clone(),
                            };
                            let selected = self.name == entry.name || self.others.contains(&entry.name);
                            let resp = ui.selectable_label(selected, RichText::new(label));
                            if resp.clicked() {
                                navigate = Some(entry.name.clone());
                            }
                            // One click fills the field, two accept it (and
                            // accepting a plain folder enters it).
                            if resp.twice() {
                                navigate = Some(entry.name.clone());
                                // To write over a file takes the button that
                                // says so.
                                accept = !self.picking.saving || entry.dir && !entry.project;
                            }
                        }
                        if self.entries.is_empty() {
                            ui.label(
                                RichText::new("nothing here to open").color(theme::text_dim()),
                            );
                        }
                    });
                if let Some(name) = navigate {
                    let held = ui.input(|i| i.modifiers);
                    let many = self.picking.many && !accept;
                    self.choose(&name, many && held.command, many && held.shift);
                }
                let files = self.entries.iter().filter(|e| !e.dir).count();
                if self.picking.many && files > 1 {
                    ui.horizontal(|ui| {
                        if ui.button("Choose All").clicked() {
                            self.choose_all();
                        }
                        let said = match self.others.len() {
                            0 => "Ctrl or Shift chooses several: each goes on a track of its own".into(),
                            n => format!("{} files, each on a track of its own", n + 1),
                        };
                        ui.label(RichText::new(said).small().color(theme::text_dim()));
                    });
                }

                ui.separator();
                ui.horizontal(|ui| {
                    let written = egui::TextEdit::singleline(&mut self.name)
                        .desired_width(WIDTH - 160.0)
                        .hint_text(match self.picking.directory {
                            true => "this folder",
                            false => "name",
                        })
                        .font(egui::TextStyle::Monospace)
                        .show(ui);
                    let field = written.response;
                    if field.changed() {
                        self.others.clear();
                    }
                    // Kept focused, as in the plugin picker, which also keeps
                    // the keymap from firing while a name is typed.
                    if !field.has_focus() {
                        field.request_focus();
                        // A name that is only offered is written over by typing one, all
                        // but its ending.
                        if self.picking.saving && self.name == self.proposal {
                            let stem = self.name.rfind('.').filter(|n| *n > 0).unwrap_or(self.name.len());
                            let to = self.name[..stem].chars().count();
                            let [from, to] = [0, to].map(egui::text::CCursor::new);
                            let mut state = written.state;
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(from, to)));
                            state.store(ui.ctx(), field.id);
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        out = Chose::Cancelled;
                    }
                    let verb = match self.overwrites() {
                        true => "Overwrite",
                        false => self.picking.verb,
                    };
                    if ui.button(verb).clicked() {
                        accept = true;
                    }
                });

                #[cfg(target_os = "emscripten")]
                self.computer(ui);

                if let Some(why) = &self.error {
                    ui.label(RichText::new(why).small().color(theme::meter_clip()));
                } else if self.overwrites() {
                    ui.label(
                        RichText::new(format!("{} is already there", file_name(&self.target())))
                            .small()
                            .color(theme::arm_on()),
                    );
                }

                let (enter, esc) =
                    ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                if esc {
                    out = Chose::Cancelled;
                    return;
                }
                if (enter || accept) && out == Chose::Nothing && !self.others.is_empty() {
                    out = Chose::Many(self.chosen());
                }
                if (enter || accept) && out == Chose::Nothing {
                    if let Some(path) = self.accept() {
                        #[cfg(target_os = "emscripten")]
                        if self.gives() && self.download {
                            crate::web::files::owe(&path);
                        }
                        out = Chose::Path(path);
                    }
                }
            });

        match (out, open) {
            (Chose::Nothing, false) => Chose::Cancelled,
            (out, _) => out,
        }
    }
}

/// Where to start looking: beside the project if there is one, else home, else
/// wherever the process happens to be.
pub(crate) fn start_dir(near: Option<&Path>) -> PathBuf {
    // The *parent*, whether the project is a file or a folder: a folder-form
    // package is a project, and looking inside one shows `audio/`.
    near.and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|p| p.is_dir())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
        })
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `Song.applause` for `/home/you/Song.applause`, and `/` for the root.
fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn show(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `Song` → `Song.applause`, if that is a thing that exists.
fn extended(target: &Path, extensions: &[&str]) -> PathBuf {
    for ext in extensions {
        let with = target.with_file_name(format!("{}.{ext}", file_name(target)));
        if with.exists() {
            return with;
        }
    }
    target.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &[&str] = &["applause"];

    /// A folder of this test's own, removed as its thread ends.
    fn tmp(name: &str) -> PathBuf {
        thread_local! {
            static ROOT: tempfile::TempDir = tempfile::Builder::new()
                .prefix("applause-files-")
                .tempdir()
                .expect("a scratch folder");
        }
        let dir = ROOT.with(|root| root.path().join(name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn browser(dir: &Path, picking: Picking) -> Files {
        let mut files = Files::new("project.open", "Open Project…", picking, None, "Untitled");
        files.go(dir.to_path_buf());
        files
    }

    #[test]
    fn a_folder_is_entered_and_a_project_is_opened() {
        // An unpacked package is a directory, and it is the answer, not a
        // place to look.
        let dir = tmp("kinds");
        std::fs::create_dir_all(dir.join("Music")).unwrap();
        std::fs::create_dir_all(dir.join("Song.applause")).unwrap();

        let mut files = browser(&dir, Picking::open("Open", PROJECT));
        files.name = "Music".into();
        assert_eq!(
            files.accept(),
            None,
            "an ordinary folder is a place to look"
        );
        assert_eq!(
            files.dir(),
            dir.join("Music"),
            "and looking in it is what happened"
        );

        files.go(dir.clone());
        files.name = "Song.applause".into();
        assert_eq!(
            files.accept(),
            Some(dir.join("Song.applause")),
            "a package is chosen"
        );
    }

    #[test]
    fn a_name_without_its_extension_is_known_to_write_over_the_file_that_has_it() {
        let dir = tmp("over");
        std::fs::write(dir.join("Song.applause"), b"x").unwrap();
        let mut files = browser(&dir, Picking::save("Save", PROJECT));
        for (name, over) in [
            ("Song", true),
            ("Song.applause", true),
            ("Other", false),
            ("", false),
        ] {
            files.name = name.into();
            assert_eq!(files.overwrites(), over, "{name:?}");
        }
    }

    #[test]
    fn a_saved_name_gets_the_extension_the_action_asked_for() {
        // Otherwise "Song" would be saved as a package no browser lists.
        let dir = tmp("ext");
        let mut files = browser(&dir, Picking::save("Save", PROJECT));
        files.name = "Song".into();
        assert_eq!(files.accept(), Some(dir.join("Song.applause")));

        // One that already has it is left alone, whatever its case.
        files.name = "Song.APPLAUSE".into();
        assert_eq!(files.accept(), Some(dir.join("Song.APPLAUSE")));
    }

    #[test]
    fn navigating_puts_the_name_back_to_what_it_proposed() {
        // Entering a folder is done *through* the name field, so without this
        // the box would keep the folder's name and Save would write
        // `Albums/Albums.applause`.
        let dir = tmp("proposal");
        std::fs::create_dir_all(dir.join("Albums")).unwrap();
        let mut files = Files::new(
            "project.save-as",
            "Save As…",
            Picking::save("Save", PROJECT),
            None,
            "Song",
        );
        files.go(dir.clone());
        assert_eq!(
            files.name, "Song.applause",
            "the proposal is the project's name"
        );

        files.name = "Albums".into();
        assert_eq!(files.accept(), None, "a folder is a place");
        assert_eq!(files.dir(), dir.join("Albums"));
        assert_eq!(
            files.name, "Song.applause",
            "the folder's name stayed in the box"
        );
    }

    #[test]
    fn a_typed_absolute_path_beats_the_listing() {
        // Someone who knows the path types it, wherever the browser points.
        let dir = tmp("typed");
        let other = tmp("typed-elsewhere");
        std::fs::create_dir_all(other.join("Far.applause")).unwrap();

        let mut files = browser(&dir, Picking::open("Open", PROJECT));
        files.name = other.join("Far.applause").to_string_lossy().into_owned();
        assert_eq!(files.accept(), Some(other.join("Far.applause")));
    }

    #[test]
    fn opening_something_that_is_not_there_is_refused_here() {
        // With the listing still on screen, which is where it can be fixed.
        let dir = tmp("missing");
        let mut files = browser(&dir, Picking::open("Open", PROJECT));
        files.name = "Gone.applause".into();
        assert_eq!(files.accept(), None);
        assert!(files.error.is_some(), "and it says why");

        // A save of the same name is fine.
        let mut saving = browser(&dir, Picking::save("Save", PROJECT));
        saving.name = "Gone.applause".into();
        assert_eq!(saving.accept(), Some(dir.join("Gone.applause")));
    }

    #[test]
    fn the_listing_shows_what_can_be_chosen_and_the_places_to_look() {
        let dir = tmp("listing");
        std::fs::create_dir_all(dir.join("Albums")).unwrap();
        std::fs::create_dir_all(dir.join("Old.applause")).unwrap();
        std::fs::write(dir.join("Song.applause"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join(".hidden.applause"), b"x").unwrap();

        let files = browser(&dir, Picking::open("Open", PROJECT));
        let names: Vec<&str> = files.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["Albums", "Old.applause", "Song.applause"],
            "{names:?}"
        );
        assert!(
            files.entries()[1].project,
            "a package folder is marked as one"
        );
        assert!(!files.entries()[0].project, "an ordinary folder is not");
    }

    #[test]
    fn several_are_chosen_with_ctrl_and_shift_and_come_in_the_order_they_are_listed() {
        let dir = tmp("several");
        for name in ["a.wav", "b.wav", "c.wav", "d.wav", "notes.txt"] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let mut f = browser(&dir, Picking::open("Import", &["wav"]).many());
        let names = |f: &Files| -> String { f.chosen().iter().map(|p| file_name(p)[..1].to_string()).collect() };
        f.choose("d.wav", false, false);
        f.choose("b.wav", true, false);
        assert_eq!(names(&f), "bd");
        // Once more and it is let go of, also the one in the field.
        f.choose("d.wav", true, false);
        assert_eq!((names(&f), &*f.name), ("b".into(), "b.wav"));
        f.choose("d.wav", false, true);
        assert_eq!(names(&f), "bcd");
        f.choose_all();
        assert_eq!(names(&f), "abcd");
        f.choose("c.wav", false, false);
        assert_eq!(names(&f), "c");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_directory_pick_answers_with_the_folder_it_is_looking_at() {
        // Stems go into a directory: the one navigated to.
        let dir = tmp("stems");
        std::fs::create_dir_all(dir.join("Bounces")).unwrap();
        std::fs::write(dir.join("Song.applause"), b"x").unwrap();

        let mut files = browser(&dir, Picking::directory("Export"));
        assert!(
            files.entries().iter().all(|e| e.dir),
            "files cannot be chosen here, so they are not shown"
        );
        assert_eq!(
            files.accept(),
            Some(dir.clone()),
            "an empty name means this folder"
        );
        files.name = "Bounces".into();
        assert_eq!(files.accept(), Some(dir.join("Bounces")));
    }

    #[test]
    fn an_overwrite_is_announced_before_it_happens() {
        let dir = tmp("over");
        std::fs::write(dir.join("Song.applause"), b"x").unwrap();
        let mut files = browser(&dir, Picking::save("Save", PROJECT));
        files.name = "Song.applause".into();
        assert!(files.overwrites());
        files.name = "Other.applause".into();
        assert!(!files.overwrites());
    }

    #[test]
    fn the_root_is_its_own_parent() {
        // `up` from `/` must leave the browser somewhere, not nowhere.
        let mut files = browser(Path::new("/"), Picking::open("Open", PROJECT));
        files.up();
        assert_eq!(files.dir(), Path::new("/"));
    }
}
