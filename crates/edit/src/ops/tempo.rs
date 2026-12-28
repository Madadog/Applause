//! **Changes of tempo**, put somewhere: one that is there, and one that comes
//! gradually.

use std::ops::Range;

use applause_model::tempo::TempoCommand;
use applause_time::{MusicalTime, TempoMap, TempoSegment};

/// The commands that have `at` change what `s` changes: the tempo, the meter,
/// and whether it goes gradually from there to the next.
pub fn put(map: &TempoMap, s: &TempoSegment, at: MusicalTime) -> Vec<TempoCommand> {
    let (bpm, numer, denom) = (s.bpm, s.numer, s.denom);
    let mut out = vec![
        TempoCommand::SetSegment { at, bpm },
        TempoCommand::SetTimeSignature { at, numer, denom },
    ];
    // What is put into a ramp goes on with it unless told not to.
    if map.segments().iter().any(|s| s.ramp) {
        out.push(TempoCommand::SetRamp { at, on: s.ramp });
    }
    out
}

/// The commands that have the tempo go evenly from `from` to `to` over `span`,
/// and stay there until the next change. The tempos that were set on the way go;
/// a meter that changes on the way still does.
pub fn gradually(
    map: &TempoMap,
    span: Range<MusicalTime>,
    from: f64,
    to: f64,
) -> Vec<TempoCommand> {
    let mut out = vec![
        TempoCommand::SetSegment {
            at: span.start,
            bpm: from,
        },
        TempoCommand::SetRamp {
            at: span.start,
            on: true,
        },
    ];
    let mut meter = map.time_sig_at_tick(span.start);
    let mut goes_on = false;
    for s in map.segments() {
        let at = MusicalTime::from_beats(s.start_beat);
        goes_on |= at == span.end && s.ramp;
        if at <= span.start || at >= span.end {
            continue;
        }
        if meter == (s.numer, s.denom) {
            out.push(TempoCommand::RemoveSegment { at });
            continue;
        }
        meter = (s.numer, s.denom);
        let part = (at - span.start).beats() / (span.end - span.start).beats();
        let bpm = from + (to - from) * part;
        out.push(TempoCommand::SetSegment { at, bpm });
        out.push(TempoCommand::SetRamp { at, on: true });
    }
    out.push(TempoCommand::SetSegment {
        at: span.end,
        bpm: to,
    });
    out.push(TempoCommand::SetRamp {
        at: span.end,
        on: goes_on,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::document::Document;

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    fn song(changes: &[(i64, f64)]) -> Document {
        let mut d = Document::default();
        for &(bar, bpm) in changes {
            d.apply(TempoCommand::SetSegment { at: BAR * bar, bpm });
        }
        d
    }

    fn after(doc: &Document, cmds: Vec<TempoCommand>) -> Vec<(f64, f64, (u8, u8), bool)> {
        let mut doc = doc.clone();
        for c in cmds {
            doc.apply(c);
        }
        let all = doc.tempo.segments().iter();
        all.map(|s| (s.start_beat / 4.0, s.bpm, (s.numer, s.denom), s.ramp))
            .collect()
    }

    #[test]
    fn a_ramp_takes_the_place_of_the_tempos_on_its_way_and_keeps_the_meters() {
        let mut doc = song(&[(3, 90.0), (4, 100.0), (8, 70.0)]);
        let (at, four) = (BAR * 4, (4, 4));
        doc.apply(TempoCommand::SetTimeSignature {
            at,
            numer: 3,
            denom: 4,
        });
        let got = after(&doc, gradually(&doc.tempo, BAR * 2..BAR * 6, 120.0, 140.0));
        assert_eq!(
            got,
            [
                (0.0, 120.0, four, false),
                (2.0, 120.0, four, true),
                (4.0, 130.0, (3, 4), true),
                (6.0, 140.0, (3, 4), false),
                (8.0, 70.0, four, false),
            ]
        );
    }

    #[test]
    fn a_ramp_up_to_another_leaves_that_one_going() {
        let mut doc = song(&[(2, 100.0), (4, 60.0)]);
        doc.apply(TempoCommand::SetRamp {
            at: BAR * 2,
            on: true,
        });
        let got = after(&doc, gradually(&doc.tempo, BAR..BAR * 2, 120.0, 90.0));
        let ramps: Vec<_> = got.iter().map(|g| (g.0, g.1, g.3)).collect();
        assert_eq!(
            ramps,
            [
                (0.0, 120.0, false),
                (1.0, 120.0, true),
                (2.0, 90.0, true),
                (4.0, 60.0, false)
            ]
        );
    }

    #[test]
    fn a_change_put_into_a_ramp_is_told_whether_it_goes_on() {
        let mut doc = song(&[(4, 60.0), (6, 90.0)]);
        doc.apply(TempoCommand::SetRamp {
            at: MusicalTime::ZERO,
            on: true,
        });
        let s = doc.tempo.segments()[2];
        let mut cmds = vec![TempoCommand::RemoveSegment { at: BAR * 6 }];
        cmds.extend(put(&doc.tempo, &s, BAR * 2));
        let got = after(&doc, cmds);
        assert_eq!(got[1], (2.0, 90.0, (4, 4), false));
        // A song without one is not told.
        let plain = TempoMap::constant(120.0);
        assert_eq!(put(&plain, &s, BAR).len(), 2);
    }
}
