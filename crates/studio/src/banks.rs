//! **SoundFonts, opened**: in the browsers a bank is gone into like a folder,
//! and what is in it are rows like any others ([`cell`]). When one is let go of
//! over a sampler, a window asks which of its instruments is meant
//! ([`picker`]).
//!
//! What they are rows of is a path into the bank
//! ([`applause_session::banks`]), so whatever takes a file takes one of them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_edit::ops::notes::pitch_name;
use applause_session::banks::is_bank;
use applause_session::library::Part;
use applause_session::thumbs::Picture;
use egui::{Id, RichText, Ui};

use crate::gallery::Cell;
use crate::intent::Intent;
use crate::shelves;
use crate::sidebar::{Dragged, FileKind};
use crate::{a11y, stars};

pub mod picker;

/// What the menus call it.
pub const UNPACK: &str = "Unpack All Samples…";

/// The rows of the menu a right click on a bank opens, by whether it has a
/// star. The first turns that.
pub const VERBS: [&[&str]; 2] = [
    &["Star This SoundFont", UNPACK],
    &[stars::VERBS[1][0], UNPACK],
];

/// The menu of something that can be gone into.
pub fn verbs(dir: &Path, is_starred: bool) -> &'static [&'static str] {
    match is_bank(dir) {
        true => VERBS[usize::from(is_starred)],
        false => stars::VERBS[usize::from(is_starred)],
    }
}

/// Which of what is in a bank is listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Only {
    #[default]
    All,
    Instruments,
    Samples,
}

impl Only {
    pub fn takes(self, part: Option<Part>) -> bool {
        match (self, part) {
            (Only::All, _) | (_, None) => true,
            (_, Some(Part::Instrument(_))) => self == Only::Instruments,
            (_, Some(Part::Recording { .. })) => self == Only::Samples,
        }
    }
}

/// Whether a word of a search says something of `part` other than its name: the
/// key it was recorded at, or that it goes round.
pub fn is_said_of(part: Option<Part>, word: &str) -> bool {
    match part {
        Some(Part::Recording { key, goes_round }) => {
            pitch_name(key).eq_ignore_ascii_case(word) || (goes_round && word == "looped")
        }
        _ => false,
    }
}

/// What kind of bank one is by its name: with plain samples, or packed ones.
pub fn label(bank: &Path) -> &'static str {
    let end = bank.extension().unwrap_or_default();
    match end.eq_ignore_ascii_case("sf3") {
        true => "SF3",
        false => "SF2",
    }
}

/// A bank itself: a place to go into that can be dragged as well.
pub fn bank(id: Id, path: &Path, name: &str) -> Cell {
    Cell {
        kind: label(path).into(),
        drag: Some(Dragged::File {
            path: path.to_path_buf(),
            kind: FileKind::SoundFont,
        }),
        ..Cell::folder(id, name)
    }
}

/// Something in a bank.
pub fn cell(id: Id, path: &Path, name: &str, part: Part, picture: Option<Arc<Picture>>) -> Cell {
    let (kind, says, of) = match part {
        Part::Instrument(_) => (FileKind::Instrument, String::new(), String::new()),
        Part::Recording { key, goes_round } => {
            let key = pitch_name(key);
            let says = match goes_round {
                true => format!("{key}, looped"),
                false => key.clone(),
            };
            (FileKind::Audio, says, key)
        }
    };
    let sound = match picture.as_deref() {
        Some(Picture::Broken(_)) => None,
        _ => shelves::sound_of(path, kind),
    };
    Cell {
        id,
        name: name.to_string(),
        note: shelves::long(picture.as_deref()).unwrap_or_default(),
        kind: of.into(),
        more: says,
        folder: false,
        is_instrument: kind == FileKind::Instrument,
        sound,
        drag: Some(Dragged::File {
            path: path.to_path_buf(),
            kind,
        }),
        star: None,
        picture,
    }
}

/// The row over what is in a bank: which of it is listed, and all of its samples
/// as files.
pub fn strip(ui: &mut Ui, bank: &Path, only: &mut Only, out: &mut Vec<Intent>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (which, name, says) in [
            (Only::All, "All", "Everything in this SoundFont"),
            (
                Only::Instruments,
                "Instruments",
                "What it plays. Drag one onto a MIDI track, or onto a sampler",
            ),
            (
                Only::Samples,
                "Samples",
                "The recordings they are made of. Drag one onto an audio track, or onto a sampler",
            ),
        ] {
            let on = *only == which;
            let resp = ui
                .selectable_label(on, RichText::new(name).small())
                .on_hover_text(says);
            if resp.clicked() {
                *only = which;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let resp = ui
                .button(RichText::new("Unpack…").small())
                .on_hover_text("Write all of its samples as WAV files, into a folder you choose");
            a11y::button(&resp, UNPACK);
            if resp.clicked() {
                out.push(Intent::Unpack(bank.to_path_buf()));
            }
        });
    });
}

/// What a new track for `path` is called.
pub fn title(path: &Path) -> String {
    let name = match FileKind::of(path) {
        // A full stop in its name is only that.
        Some(FileKind::Instrument) => path.file_name(),
        _ => path.file_stem(),
    };
    name.map_or_else(|| "Track".into(), |s| s.to_string_lossy().into_owned())
}

/// Whether a sampler has a use for it, as it is or for what is in it.
pub fn is_for_a_sampler(path: &Path) -> bool {
    use FileKind::{Audio, Instrument, Sfz, SoundFont};
    let kind = FileKind::of(path);
    matches!(kind, Some(Audio | Instrument | Sfz | SoundFont)) || path.is_dir()
}

/// The bank that is open where `dir` is, if one is.
pub fn opened(dir: &Path) -> Option<PathBuf> {
    (is_bank(dir) && dir.is_file()).then(|| dir.to_path_buf())
}
