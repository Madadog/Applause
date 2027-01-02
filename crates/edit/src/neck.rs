//! How each track of a project is to be written, and what its tablature is
//! fingered on: its own instrument's strings if it has any, or the ones chosen
//! for it.

use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_model::prefs::Staff;
use applause_model::track::{Track, TrackKind};
use applause_session::strings::params::{param as p, Hands, Values, NECK_STRINGS};

use crate::score::{Clef, Neck, Setting, Tab, Want};

/// One track, as it is to be written.
pub fn want(doc: &Document, track: TrackId, staff: Staff) -> Want {
    let neck = staff.tab.zip(doc.track(track)).map(|(tab, t)| of(t, &tab));
    // A guitar and a bass are written on one staff, an octave up, whatever they
    // play.
    let usual = match neck.map(|n| (n.lowest(), n.highest())) {
        Some((..36, ..50)) => Some(Setting::One(Clef::BassLow)),
        Some((..46, 54..)) => Some(Setting::One(Clef::TrebleLow)),
        _ => None,
    };
    Want {
        track,
        setting: usual.filter(|_| staff.clef == Setting::Auto).unwrap_or(staff.clef),
        neck,
    }
}

/// The tracks of the whole score: every MIDI track not left out.
pub fn everyone(doc: &Document, staff: impl Fn(TrackId) -> Staff) -> Vec<Want> {
    (doc.tracks.iter())
        .filter(|t| t.kind == TrackKind::Midi && !staff(t.id).hidden)
        .map(|t| want(doc, t.id, staff(t.id)))
        .collect()
}

/// The neck a track's tablature is for.
pub fn of(t: &Track, tab: &Tab) -> Neck {
    (tab.neck().or_else(|| own(t))).unwrap_or_else(|| {
        let notes = t.clips.iter().filter(|c| !c.muted).flat_map(|c| &c.notes);
        Neck::suiting(&mut notes.map(|n| n.pitch).collect::<Vec<_>>())
    })
}

/// That of the track's own instrument, if it is one with a neck. The keys that
/// are played are what is fingered, so a transposed one has its strings as far
/// the other way.
pub fn own(t: &Track) -> Option<Neck> {
    let i = t.instrument.as_ref()?;
    if i.plugin != PluginRef::Builtin(BuiltinId::Strings) {
        return None;
    }
    let mut v = Values::default();
    for &(id, x) in &i.params {
        v.set(id, x as f32);
    }
    if v.hands() != Hands::Neck {
        return None;
    }
    let by = v.get(p::TRANSPOSE);
    let strings = (0..NECK_STRINGS as u32).map(|n| v.get(p::STRING + n)).filter(|s| *s > 0.0);
    let open: Vec<i16> = strings.map(|s| (s - by).round() as i16).collect();
    let (capo, frets) = (v.get(p::CAPO) as u8, v.get(p::FRETS) as u8);
    // The instrument's frets are counted from the capo.
    (!open.is_empty()).then(|| Neck::new(open, capo, frets + capo))
}
