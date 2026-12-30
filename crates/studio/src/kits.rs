//! **Which tracks are drums**, worked out once for a document rather than once
//! a frame.
//!
//! Telling may mean reading every note of a track
//! ([`applause_edit::drums`]), and the rolls, the arrangement and the mixer all
//! ask, so the answers are kept until the document is another one.
//!
//! And the little of it the arrangement and the mixer show: a sign on the
//! tracks that share a kit, and the Drums part of a track's menu.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Rect, Sense, Ui};

use applause_edit::action::Edit;
use applause_edit::drums::Kit;
use applause_edit::{Focus, Selection};
use applause_model::ids::{KitId, TrackId};
use applause_model::track::Track;
use applause_model::Document;
use applause_session::Session;

use crate::intent::Intent;

/// What is known of the document at one revision.
#[derive(Default)]
struct Known {
    of: Option<(u64, u64)>,
    kits: HashMap<TrackId, Option<Rc<Kit>>>,
    shown: HashMap<TrackId, Option<Rc<Kit>>>,
    signs: Option<Rc<Signs>>,
}

/// The answers so far. One per open project.
#[derive(Default)]
pub struct Kits(RefCell<Known>);

/// For each track that shares a kit with another, which kit of the song that
/// is, counted from 1 — what its header and its strip show.
pub type Signs = HashMap<TrackId, usize>;

impl Kits {
    /// The kit a roll on `track` is a drum roll of, or `None` if it is a piano
    /// roll — see [`Kit::shown`].
    pub fn shown(&self, session: &Session, track: TrackId) -> Option<Rc<Kit>> {
        self.fresh(session);
        if let Some(known) = self.0.borrow().shown.get(&track) {
            return known.clone();
        }
        let kit = Kit::shown(session.document(), track).map(Rc::new);
        self.0.borrow_mut().shown.insert(track, kit.clone());
        kit
    }

    /// The kit `track` plays, whether it was said to or only looks like it, for
    /// the pads under an instrument.
    pub fn of(&self, session: &Session, track: TrackId) -> Option<Rc<Kit>> {
        self.fresh(session);
        if let Some(known) = self.0.borrow().kits.get(&track) {
            return known.clone();
        }
        let kit = Kit::of(session.document(), track).map(Rc::new);
        let mut known = self.0.borrow_mut();
        // The others of the kit are in the same one.
        for id in kit.iter().flat_map(|k| k.tracks()) {
            known.kits.insert(id, kit.clone());
        }
        known.kits.insert(track, kit.clone());
        kit
    }

    pub fn signs(&self, session: &Session) -> Rc<Signs> {
        self.fresh(session);
        let mut known = self.0.borrow_mut();
        let signs = known
            .signs
            .get_or_insert_with(|| Rc::new(signs(session.document())));
        signs.clone()
    }

    /// Forget everything if the document has changed since.
    fn fresh(&self, session: &Session) {
        let now = (session.identity(), session.revision());
        let mut known = self.0.borrow_mut();
        if known.of != Some(now) {
            *known = Known {
                of: Some(now),
                ..Default::default()
            };
        }
    }
}

/// The kits of several tracks, numbered in the order of the track list.
pub fn signs(doc: &Document) -> Signs {
    let mut tracks: Vec<(KitId, Vec<TrackId>)> = Vec::new();
    for t in &doc.tracks {
        let Some(d) = &t.drums else { continue };
        match tracks.iter_mut().find(|(k, _)| *k == d.kit) {
            Some((_, v)) => v.push(t.id),
            None => tracks.push((d.kit, vec![t.id])),
        }
    }
    let shared = tracks.into_iter().filter(|(_, v)| v.len() > 1);
    let numbered = shared.enumerate();
    numbered
        .flat_map(|(i, (_, v))| v.into_iter().map(move |id| (id, i + 1)))
        .collect()
}

/// What a track of kit `n` has in place of its kind: which one, if the song has
/// several.
pub fn label(signs: &Signs, n: usize) -> String {
    match signs.values().any(|k| *k > 1) {
        true => format!("KIT {n}"),
        false => "KIT".into(),
    }
}

/// That sign, drawn at `rect`, as a button that selects every track of the kit.
/// `home` is the surface it is on.
pub fn sign(ui: &Ui, rect: Rect, t: &Track, signs: &Signs, home: Focus) -> Vec<Intent> {
    let Some(n) = signs.get(&t.id) else {
        return Vec::new();
    };
    let tracks = signs.values().filter(|k| *k == n).count();
    let id = ui.id().with(("kit-sign", t.id.get()));
    let resp = ui
        .interact(rect.expand(2.0), id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "One of the {tracks} tracks of a drum kit, edited together in the drum roll. \
             Click to select them all"
        ));
    crate::a11y::button(&resp, format!("Kit of {}", t.name));
    if !resp.clicked() {
        return Vec::new();
    }
    let mut sel = Selection::new();
    sel.select_track(t.id);
    vec![
        Intent::cursor(Edit::Focus(home)),
        Intent::cursor(Edit::Selection(sel)),
        Intent::act("drums.select-kit"),
    ]
}

/// The Drums part of a track's menu.
pub fn menu(ui: &mut Ui, doc: &Document, t: &Track, sel: &Selection, mut run: impl FnMut(&str)) {
    let kit = Kit::of(doc, t.id);
    let many = kit.as_ref().is_some_and(|k| k.parts.len() > 1);
    let chosen = sel.tracks().len() > 1 && sel.tracks().contains(t.id);
    let roll = match Kit::shown(doc, t.id).is_some() {
        true => "Show as Piano Roll",
        false => "Show as Drum Roll",
    };
    for (label, verb, on) in [
        (roll, "drums.toggle-roll", true),
        ("Set Map…", "drums.set-map", true),
        ("Retarget Map…", "drums.retarget", kit.is_some()),
        ("", "", true),
        (
            "Split, One Track per Drum",
            "drums.split-each",
            kit.is_some(),
        ),
        (
            "Split, One Track per Family",
            "drums.split-families",
            kit.is_some(),
        ),
        ("Merge Tracks", "drums.merge", many || chosen),
        ("", "", true),
        ("Group as Drum Kit", "drums.group", chosen),
        ("Select Its Tracks", "drums.select-kit", many),
        ("Take Out of Kit", "drums.leave-kit", many),
        ("Ungroup", "drums.ungroup", many),
    ] {
        if label.is_empty() {
            ui.separator();
        } else if ui.add_enabled(on, egui::Button::new(label)).clicked() {
            run(verb);
            ui.close();
        }
    }
}
