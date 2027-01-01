//! What a file says of a song, held to what a song can be.
//!
//! Commands refuse a pan of forty and a velocity of minus one, so nothing this
//! program writes has them. A file that was damaged, or made by hand or by
//! something else, may: and a level that comes to no number is silence from
//! there to the end of the chain, with nothing to say why. What is out of range
//! is brought to the end of it, and the rest of the song opens as it is.

use serde_json::Value;

use crate::automation::AutomationLane;
use crate::clip::{AudioClip, Clip};
use crate::document::Document;
use crate::list::List;
use crate::note::CHANNELS;
use crate::track::{Shelf, Shelves, Track, SHELF_DB};

/// Further than any number in a song goes, and still one in 32 bits.
const FAR: f64 = 1e30;

/// Bring every number that would be infinite in 32 bits, and then could not be
/// written down again, to one that is not.
pub(crate) fn numbers(value: &mut Value) {
    match value {
        Value::Number(n) if n.is_f64() => {
            if let Some(x) = n.as_f64().filter(|x| x.abs() > FAR) {
                *value = x.clamp(-FAR, FAR).into();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(numbers),
        Value::Object(all) => all.values_mut().for_each(numbers),
        _ => {}
    }
}

/// Decibels, as far as they come to a level: past either end nobody meant it.
fn level(db: &mut f32) {
    hold(db, -1000.0, 120.0);
}

/// Not written to where it is right already: what is shared stays shared.
fn hold(x: &mut f32, low: f32, high: f32) {
    if !(low..=high).contains(x) {
        *x = if x.is_nan() { 0.0 } else { x.clamp(low, high) };
    }
}

fn is_level(db: f32) -> bool {
    (-1000.0..=120.0).contains(&db)
}

/// Do `mend` to those of a list that are not as they `should` be.
fn each<T: Clone>(list: &mut List<T>, should: impl Fn(&T) -> bool, mend: impl Fn(&mut T)) {
    if !list.iter().all(&should) {
        list.iter_mut().filter(|t| !should(t)).for_each(mend);
    }
}

fn notes(clips: &mut List<Clip>) {
    let right = |c: &Clip| {
        let mut notes = c.notes.iter();
        notes.all(|n| {
            let known = n.pitch < 128 && n.expression.channel < CHANNELS;
            let release = (0.0..=1.0).contains(&n.expression.release);
            (0.0..=1.0).contains(&n.velocity) && known && release
        })
    };
    each(clips, right, |c| {
        for n in &mut c.notes {
            hold(&mut n.velocity, 0.0, 1.0);
            hold(&mut n.expression.release, 0.0, 1.0);
            n.pitch = n.pitch.min(127);
            n.expression.channel = n.expression.channel.min(CHANNELS - 1);
        }
    });
}

fn sounds(clips: &mut List<AudioClip>) {
    let warp = |c: &AudioClip| {
        applause_stretch::Warp {
            stretch: c.stretch,
            pitch_semitones: c.pitch_semitones,
        }
        .sanitized()
    };
    let right = |c: &AudioClip| {
        let to = warp(c);
        is_level(c.gain_db) && (to.stretch, to.pitch_semitones) == (c.stretch, c.pitch_semitones)
    };
    each(clips, right, |c| {
        let to = warp(c);
        (c.stretch, c.pitch_semitones) = (to.stretch, to.pitch_semitones);
        level(&mut c.gain_db);
    });
}

fn curves(lanes: &mut List<AutomationLane>) {
    let within = |l: &AutomationLane, v: f64| l.clamp(v) == v;
    let right = |l: &AutomationLane| {
        // What a plugin's knob goes to is not known here.
        let known = !l.target.needs_scale();
        !known || l.curve.points().iter().all(|p| within(l, p.value))
    };
    each(lanes, right, |l| {
        for mut p in l.curve.points().to_vec() {
            p.value = l.clamp(p.value);
            l.curve.put(p);
        }
    });
}

fn shelves(s: &mut Shelves) {
    hold(&mut s.low_db, -SHELF_DB, SHELF_DB);
    hold(&mut s.high_db, -SHELF_DB, SHELF_DB);
    let ((a, b), (c, d)) = (Shelf::Low.reach(), Shelf::High.reach());
    hold(&mut s.low_hz, a, b);
    hold(&mut s.high_hz, c, d);
}

fn track(t: &mut Track) {
    level(&mut t.gain_db);
    level(&mut t.input_trim_db);
    hold(&mut t.pan, -1.0, 1.0);
    hold(&mut t.width, 0.0, crate::track::WIDTH_MAX);
    shelves(&mut t.shelves);
    t.sends.iter_mut().for_each(|s| level(&mut s.level_db));
    for l in &mut t.loops {
        level(&mut l.gain_db);
        for layer in &mut l.layers {
            level(&mut layer.gain_db);
            hold(&mut layer.left, 0.0, 1.0);
        }
    }
    notes(&mut t.clips);
    notes(&mut t.midi_takes);
    sounds(&mut t.audio_clips);
    sounds(&mut t.takes);
    curves(&mut t.lanes);
    for v in &mut t.versions {
        notes(&mut v.clips);
        notes(&mut v.midi_takes);
        sounds(&mut v.audio_clips);
        sounds(&mut v.takes);
        curves(&mut v.lanes);
    }
}

impl Document {
    /// Bring what is out of range within it.
    pub(crate) fn settle_levels(&mut self) {
        self.strips_mut().for_each(track);
        let mixes = self.scenes.iter_mut().chain(self.other_mix.iter_mut().map(|o| &mut o.mix));
        for t in mixes.flat_map(|m| m.strips_mut()) {
            level(&mut t.gain_db);
            hold(&mut t.pan, -1.0, 1.0);
            hold(&mut t.width, 0.0, crate::track::WIDTH_MAX);
            shelves(&mut t.shelves);
            t.sends.iter_mut().for_each(|s| level(&mut s.level_db));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::document::Document;
    use crate::ids::{ClipId, NoteId, TrackId};
    use crate::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    #[test]
    fn a_song_with_impossible_numbers_opens_with_possible_ones() {
        let mut doc = Document::default();
        let id = TrackId(1);
        doc.apply(TrackCommand::Add {
            id,
            kind: TrackKind::Midi,
            name: "a".into(),
        });
        let (clip, len) = (ClipId(1), MusicalTime::BEAT);
        let mut c = crate::clip::Clip::new(clip, MusicalTime::ZERO, len);
        let note = crate::note::Note::plain(NoteId(1), 60, MusicalTime::ZERO, len, 0.5);
        c.notes.push(note);
        doc.tracks[0].clips.push(c);
        let good = crate::file::to_json(&doc);
        assert_eq!(crate::file::read_json(&good).unwrap().0, doc);

        let mut v: serde_json::Value = serde_json::from_str(&good).unwrap();
        let t = &mut v["document"]["tracks"][0];
        t["gain_db"] = 1e300.into();
        t["pan"] = (-7.5).into();
        t["clips"][0]["notes"][0]["velocity"] = (-1e300).into();
        t["clips"][0]["notes"][0]["pitch"] = 200.into();
        v["document"]["tempo"]["segments"] = serde_json::json!([]);
        let (read, _) = crate::file::read_json(&v.to_string()).unwrap();
        let t = &read.tracks[0];
        assert_eq!((t.gain_db, t.pan), (120.0, -1.0));
        let n = &t.clips[0].notes[0];
        assert_eq!((n.velocity, n.pitch), (0.0, 127));
        assert_eq!(read.tempo.bpm_at(0.0), 120.0);
        // And what was opened can be saved and opened.
        let again = crate::file::read_json(&crate::file::to_json(&read)).unwrap();
        assert_eq!(again.0, read);
    }
}
