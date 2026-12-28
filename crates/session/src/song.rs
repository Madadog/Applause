//! The tempo map, as the engine tells it to hosted plugins.

use applause_engine::{SongMap, SongStretch};
use applause_time::{TempoMap, PPQN};

/// The whole map, in samples at `rate`. One walk of it, on every compile.
pub(crate) fn song_map(tempo: &TempoMap, rate: u32) -> SongMap {
    let stretch = |s: applause_time::Stretch| SongStretch {
        start: s.start,
        beat: s.beat,
        tempo: s.bpm,
        meter: (u16::from(s.numer), u16::from(s.denom)),
        bar: s.bar.clamp(0, i64::from(i32::MAX)) as i32,
        bar_start: s.bar_start,
    };
    let stretches = tempo.stretches(rate).into_iter().map(stretch).collect();
    SongMap::new(rate, PPQN as u32, stretches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::{MusicalTime, TempoSegment};

    #[test]
    fn a_plugin_reads_the_clock_the_user_does() {
        let s = |start_beat, bpm, numer, denom| TempoSegment {
            start_beat,
            bpm,
            numer,
            denom,
            ramp: false,
        };
        let tempo = TempoMap::new(vec![
            s(0.0, 121.7, 4, 4),
            s(6.0, 93.1, 4, 4),
            s(16.0, 93.1, 6, 8),
            s(17.0, 140.0, 7, 8),
        ]);
        let rate = 44_100;
        let map = song_map(&tempo, rate);
        // Every sixteenth for twenty bars, on the sample a note there plays.
        for n in 0..320 {
            let at = MusicalTime(n * PPQN / 4);
            let told = map.at(tempo.ticks_to_samples(at, rate) as i64);
            let clock = tempo.bar_beat_at(at);
            assert_eq!(told.beat, at.beats());
            assert_eq!(told.bar + 1, clock.bar as i32, "at beat {}", at.beats());
            assert_eq!(told.tempo, tempo.bpm_at_tick(at));
            let (numer, denom) = tempo.time_sig_at_tick(at);
            assert_eq!(told.meter, (u16::from(numer), u16::from(denom)));
            let into = (told.beat - told.bar_start) * f64::from(denom) / 4.0;
            assert_eq!(into.floor() as u32 + 1, clock.beat);
        }
    }

    #[test]
    fn a_plugin_is_told_of_a_ramp_as_it_goes() {
        let mut tempo = TempoMap::constant(100.0);
        tempo.set_tempo_at(MusicalTime::BEAT * 4, 100.0);
        tempo.set_tempo_at(MusicalTime::BEAT * 20, 180.0);
        tempo.set_ramp_at(MusicalTime::BEAT * 4, true);
        let map = song_map(&tempo, 48_000);
        for n in 0..400 {
            let at = MusicalTime(n * PPQN / 16);
            let told = map.at(tempo.ticks_to_samples(at, 48_000) as i64);
            assert_eq!(told.beat, at.beats());
            // Five to a beat, so a third of one to a step.
            assert!((told.tempo - tempo.bpm_at_tick(at)).abs() < 0.33);
        }
    }
}
