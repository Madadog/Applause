//! **Telling an instrument what is coming**, for one that cannot work it out in
//! time once it is asked to play it: see [`TakesState::foretell`].
//!
//! Read off the compiled track rather than the document, so that what it was
//! told is what it will be sent, to the sample: clips that cover each other,
//! muted ones and changes of tempo have been dealt with by then.

use applause_engine::Event;
use applause_plugin::{Foretold, Marks, NoteEvent};

/// The notes among `events`, which are in order, as an instrument that looks
/// ahead is told of them.
pub(crate) fn coming(events: &[Event]) -> Vec<Foretold> {
    let mut marks = Marks::default();
    let mut on = 0;
    let mut slurred = Vec::new();
    let mut out = Vec::new();
    for e in events {
        // Every event here is on frame 0, so a mark is told from one at another
        // time by having been forgotten in between.
        if e.at != on {
            marks.forget();
            slurred.clear();
            on = e.at;
        }
        marks.hear(&e.ev);
        if let NoteEvent::Slur { pitch, .. } = e.ev {
            slurred.push(pitch);
        }
        if let NoteEvent::On { pitch, .. } = e.ev {
            out.push(Foretold {
                at: e.at,
                pitch,
                samples: marks.length(0, pitch).unwrap_or(0),
                mark: marks.of(0, pitch).to_string(),
                slurred: slurred.contains(&pitch),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::mark_events;

    fn note(at: u64, pitch: u8, samples: u32, mark: &str) -> Vec<Event> {
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 1.0,
            channel: 0,
        };
        let lasts = NoteEvent::Length {
            frame: 0,
            pitch,
            samples,
        };
        let events = mark_events(pitch, mark).chain([lasts, on]);
        events.map(|ev| Event { at, ev }).collect()
    }

    #[test]
    fn every_note_is_told_of_with_its_own_mark() {
        let mut events = note(0, 60, 900, "hel-");
        events.extend(note(1_000, 60, 900, ""));
        events.extend(note(1_000, 64, 500, "lo"));
        let said: Vec<_> = coming(&events)
            .into_iter()
            .map(|f| (f.at, f.pitch, f.samples, f.mark))
            .collect();
        assert_eq!(
            said,
            [
                (0, 60, 900, "hel-".to_string()),
                (1_000, 60, 900, String::new()),
                (1_000, 64, 500, "lo".to_string()),
            ]
        );
    }
}
