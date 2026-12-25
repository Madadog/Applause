//! **Where a punch is, in words**: bars and beats, as somebody counting the
//! song says them.

use applause_time::{MusicalTime, TempoMap};

/// A place in the song: `bar 5`, `bar 5 beat 3`, and with what is left of a
/// beat where it is not on one, `bar 5 beat 3.5`.
pub fn place(tempo: &TempoMap, at: MusicalTime) -> String {
    let b = tempo.bar_beat_at(at);
    match (b.beat, b.tick) {
        (1, 0) => format!("bar {}", b.bar),
        (beat, 0) => format!("bar {} beat {beat}", b.bar),
        (beat, tick) => {
            // Part of a beat, as a musician would say it: "beat 3.5", and
            // "3.25" for a sixteenth on. Ticks are nobody's unit.
            let part = tick as f64 / MusicalTime::BEAT.0 as f64;
            let said = format!("{:.3}", beat as f64 + part);
            let said = said.trim_end_matches('0').trim_end_matches('.');
            format!("bar {} beat {said}", b.bar)
        }
    }
}

/// A stretch of it: `bar 5 to bar 9`.
pub fn stretch(tempo: &TempoMap, (from, until): (MusicalTime, MusicalTime)) -> String {
    format!("{} to {}", place(tempo, from), place(tempo, until))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_said_as_it_is_counted() {
        let tempo = TempoMap::default();
        let beat = MusicalTime::BEAT;
        assert_eq!(place(&tempo, MusicalTime::ZERO), "bar 1");
        assert_eq!(place(&tempo, beat * 4), "bar 2");
        assert_eq!(place(&tempo, beat * 6), "bar 2 beat 3");
        assert_eq!(place(&tempo, beat * 6 + MusicalTime(beat.0 / 2)), "bar 2 beat 3.5");
        assert_eq!(place(&tempo, beat * 6 + MusicalTime(beat.0 / 4)), "bar 2 beat 3.25");
        assert_eq!(stretch(&tempo, (beat * 16, beat * 32)), "bar 5 to bar 9");
    }
}
