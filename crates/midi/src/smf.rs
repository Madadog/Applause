//! Standard MIDI File (SMF) import/export, in quarter-note **beats**.
//!
//! Pure functions over `midly`. [`read`] turns `.mid` bytes into note tracks
//! and the tempo map (ticks → beats via the file's ticks-per-quarter), and
//! [`write`](fn@write) does the reverse, putting the tempo map in a conductor
//! track of its own. Positions and lengths are `f64` beats (a quarter = 1
//! beat); velocity is `0.0..=1.0`. [`import`] and [`export`] are the same for
//! notes alone.
use midly::num::{u15, u24, u28, u4, u7};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

/// A note read from / written to an SMF, positioned in beats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmfNote {
    pub pitch: u8,
    pub start_beats: f64,
    pub len_beats: f64,
    pub velocity: f32,
}

/// One named track of notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfTrack {
    pub name: String,
    pub notes: Vec<SmfNote>,
    /// Words, and the beats they are written at: each belongs to whatever note
    /// begins there. A syllable that is not the end of its word ends in a
    /// hyphen, however the file says so.
    pub lyrics: Vec<(f64, String)>,
}

impl SmfTrack {
    /// What is written at a beat, if anything is: files put a lyric on the very
    /// tick of its note, or a hair to either side.
    pub fn lyric_at(&self, beats: f64) -> Option<&str> {
        const NEAR: f64 = 1.0 / 48.0;
        let from = self.lyrics.partition_point(|(at, _)| *at < beats - NEAR);
        self.lyrics[from..]
            .iter()
            .take_while(|(at, _)| *at <= beats + NEAR)
            .min_by(|a, b| (a.0 - beats).abs().total_cmp(&(b.0 - beats).abs()))
            .map(|(_, text)| text.as_str())
    }
}

/// A track's lyrics as they are written here. There are two customs for where a
/// word ends: a hyphen on every syllable but its last, or a space after that
/// one, and then the syllables without a space are the ones that go on.
fn joined(raw: Vec<(f64, String)>) -> Vec<(f64, String)> {
    let hyphens = raw.iter().any(|(_, t)| t.trim_end().ends_with('-'));
    let spaced = !hyphens && raw.iter().any(|(_, t)| t.ends_with(' '));
    let n = raw.len();
    let words = raw.into_iter().enumerate().filter_map(|(i, (at, text))| {
        let word = text.trim_matches(|c: char| c.is_whitespace() || c.is_control());
        let goes_on = spaced
            && i + 1 < n
            && !text.ends_with(|c: char| c.is_whitespace())
            && word.ends_with(|c: char| c.is_alphabetic());
        let word = match goes_on {
            true => format!("{word}-"),
            false => word.to_string(),
        };
        (!word.is_empty()).then_some((at, word))
    });
    words.collect()
}

/// Text in a file that does not say how it is encoded: the modern way if it can
/// be that, and otherwise the way Western files were written before it.
fn text_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// A tempo and meter, in force from a beat until the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmfTempo {
    pub start_beats: f64,
    /// Quarter notes a minute.
    pub bpm: f64,
    pub numer: u8,
    pub denom: u8,
}

/// A whole file: its tracks of notes, and its tempo map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfSong {
    pub tracks: Vec<SmfTrack>,
    /// Sorted by beat. Empty when the file states no tempo at all, which a
    /// reader takes as 120 bpm in 4/4.
    pub tempo: Vec<SmfTempo>,
}

/// A change to the tempo map, read from wherever in the file it was found.
enum Change {
    Bpm(f64),
    Meter(u8, u8),
}

/// Parse SMF bytes into note tracks (only tracks that contain notes are returned).
/// SMPTE-timed files (rare) fall back to a 480-PPQ assumption.
pub fn import(bytes: &[u8]) -> Result<Vec<SmfTrack>, String> {
    read(bytes).map(|song| song.tracks)
}

/// Whether most of a file's notes are on channel 10, which is where General
/// MIDI keeps the drums.
pub fn on_drum_channel(bytes: &[u8]) -> bool {
    let Ok(smf) = Smf::parse(bytes) else {
        return false;
    };
    let (mut drums, mut all) = (0usize, 0usize);
    for ev in smf.tracks.iter().flatten() {
        if let TrackEventKind::Midi {
            channel,
            message: MidiMessage::NoteOn { vel, .. },
        } = ev.kind
        {
            if vel > 0 {
                all += 1;
                drums += usize::from(channel == 9);
            }
        }
    }
    drums * 2 > all
}

/// Parse SMF bytes into note tracks and the tempo map. Tempo and time
/// signature events are taken from any track, as files disagree about where
/// they go.
pub fn read(bytes: &[u8]) -> Result<SmfSong, String> {
    let smf = Smf::parse(bytes).map_err(|e| e.to_string())?;
    let ppq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int() as f64,
        _ => 480.0,
    }
    .max(1.0);

    let mut out = Vec::new();
    let mut changes: Vec<(u64, Change)> = Vec::new();
    for track in &smf.tracks {
        let mut name = String::new();
        let mut abs: u64 = 0;
        let mut active: [Option<(u64, f32)>; 128] = [None; 128];
        let mut notes = Vec::new();
        let mut lyrics = Vec::new();
        for ev in track {
            abs += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(bytes)) => {
                    name = String::from_utf8_lossy(bytes).into_owned();
                }
                TrackEventKind::Meta(MetaMessage::Lyric(bytes)) => {
                    lyrics.push((abs as f64 / ppq, text_of(bytes)));
                }
                TrackEventKind::Meta(MetaMessage::Tempo(us)) => {
                    let us = f64::from(us.as_int().max(1));
                    changes.push((abs, Change::Bpm(60_000_000.0 / us)));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(numer, pow, _, _)) => {
                    let denom = 1u8.checked_shl(u32::from(pow)).unwrap_or(4);
                    changes.push((abs, Change::Meter(numer.max(1), denom.max(1))));
                }
                TrackEventKind::Midi { message, .. } => match message {
                    MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                        active[key.as_int() as usize] = Some((abs, vel.as_int() as f32 / 127.0));
                    }
                    // note-off, or note-on with velocity 0 (the running-status convention)
                    MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
                        let k = key.as_int() as usize;
                        if let Some((on, v)) = active[k].take() {
                            let start_beats = on as f64 / ppq;
                            let len_beats = ((abs - on) as f64 / ppq).max(1.0 / ppq);
                            notes.push(SmfNote {
                                pitch: k as u8,
                                start_beats,
                                len_beats,
                                velocity: v,
                            });
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        // Flush notes still held at end-of-track (missing NoteOff, or released via
        // an All-Notes-Off CC) — clamp their length to the track end rather than
        // dropping them. (Same-pitch overlaps use a single voice slot, so the
        // newest on wins — acceptable for the prototype.)
        for (k, slot) in active.iter_mut().enumerate() {
            if let Some((on, v)) = slot.take() {
                let start_beats = on as f64 / ppq;
                let len_beats = ((abs - on) as f64 / ppq).max(1.0 / ppq);
                notes.push(SmfNote {
                    pitch: k as u8,
                    start_beats,
                    len_beats,
                    velocity: v,
                });
            }
        }
        if !notes.is_empty() {
            notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
            let lyrics = joined(lyrics);
            out.push(SmfTrack {
                name,
                notes,
                lyrics,
            });
        }
    }

    // One entry per position anything changed at, carrying the whole state —
    // a tempo change in 3/4 is still in 3/4.
    changes.sort_by_key(|(tick, _)| *tick);
    let (mut bpm, mut numer, mut denom) = (120.0, 4, 4);
    let mut tempo: Vec<SmfTempo> = Vec::new();
    for (tick, change) in changes {
        match change {
            Change::Bpm(b) => bpm = b,
            Change::Meter(n, d) => (numer, denom) = (n, d),
        }
        let start_beats = tick as f64 / ppq;
        let now = SmfTempo {
            start_beats,
            bpm,
            numer,
            denom,
        };
        match tempo.last_mut() {
            Some(last) if last.start_beats == start_beats => *last = now,
            _ => tempo.push(now),
        }
    }
    Ok(SmfSong { tracks: out, tempo })
}

/// Write note tracks to SMF bytes (parallel multi-track, metrical `ppq`).
pub fn export(tracks: &[SmfTrack], ppq: u16) -> Vec<u8> {
    write(
        &SmfSong {
            tracks: tracks.to_vec(),
            tempo: Vec::new(),
        },
        ppq,
    )
}

/// Write a song to SMF bytes: a conductor track with the tempo map first, when
/// there is one, then a track per note track.
pub fn write(song: &SmfSong, ppq: u16) -> Vec<u8> {
    let ppq = ppq.max(1);
    let pf = ppq as f64;

    let mut out_tracks: Vec<Vec<TrackEvent>> = Vec::new();
    if !song.tempo.is_empty() {
        out_tracks.push(conductor(&song.tempo, pf));
    }
    for t in &song.tracks {
        let channel = u4::new(0);
        let midi = |message| TrackEventKind::Midi { channel, message };
        // (abs tick, order within it, what) flattened, then sorted: at one tick
        // the notes that end, the words, and then the notes that begin.
        let mut evs: Vec<(u64, u8, TrackEventKind)> = Vec::new();
        for n in &t.notes {
            let on = (n.start_beats * pf).round().max(0.0) as u64;
            let off = ((n.start_beats + n.len_beats) * pf).round() as u64;
            let vel = (n.velocity.clamp(0.0, 1.0) * 127.0).round() as u8;
            let key = u7::new(n.pitch.min(127));
            let vel = u7::new(vel.max(1));
            evs.push((on, 2, midi(MidiMessage::NoteOn { key, vel })));
            let vel = u7::new(0);
            let off = off.max(on + 1);
            evs.push((off, 0, midi(MidiMessage::NoteOff { key, vel })));
        }
        for (at, text) in &t.lyrics {
            let tick = (at * pf).round().max(0.0) as u64;
            let words = TrackEventKind::Meta(MetaMessage::Lyric(text.as_bytes()));
            evs.push((tick, 1, words));
        }
        evs.sort_by_key(|(tick, order, _)| (*tick, *order));

        let mut track: Vec<TrackEvent> = Vec::new();
        track.push(TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::TrackName(t.name.as_bytes())),
        });
        let mut prev = 0u64;
        for (tick, _, kind) in evs {
            let delta = u28::new((tick - prev) as u32);
            track.push(TrackEvent { delta, kind });
            prev = tick;
        }
        track.push(TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        out_tracks.push(track);
    }

    let header = Header::new(Format::Parallel, Timing::Metrical(u15::new(ppq)));
    let smf = Smf {
        header,
        tracks: out_tracks,
    };
    let mut buf = Vec::new();
    let _ = smf.write(&mut buf);
    buf
}

/// The tempo map as a track of meta events: a time signature where the meter
/// changes, a tempo where the speed does.
///
/// A meter's denominator has to be a power of two in a MIDI file; any other is
/// written as the next one up.
fn conductor(tempo: &[SmfTempo], pf: f64) -> Vec<TrackEvent<'static>> {
    let mut track = vec![TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::TrackName(b"tempo")),
    }];
    let mut prev = 0u64;
    let (mut meter, mut speed) = (None, None);
    let mut push = |track: &mut Vec<TrackEvent<'static>>, tick: u64, kind| {
        track.push(TrackEvent {
            delta: u28::new(tick.saturating_sub(prev) as u32),
            kind,
        });
        prev = tick.max(prev);
    };
    for t in tempo {
        let tick = (t.start_beats * pf).round().max(0.0) as u64;
        if meter != Some((t.numer, t.denom)) {
            meter = Some((t.numer, t.denom));
            let pow = t.denom.max(1).next_power_of_two().trailing_zeros() as u8;
            let kind = TrackEventKind::Meta(MetaMessage::TimeSignature(t.numer, pow, 24, 8));
            push(&mut track, tick, kind);
        }
        if speed != Some(t.bpm) {
            speed = Some(t.bpm);
            let kind = TrackEventKind::Meta(MetaMessage::Tempo(u24::new(micros(t.bpm))));
            push(&mut track, tick, kind);
        }
    }
    track.push(TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    track
}

/// A tempo as a file has it: the microseconds of a quarter note, whole ones and
/// as many as there is room for.
pub fn micros(bpm: f64) -> u32 {
    let most = f64::from(u32::from(u24::max_value()));
    (60_000_000.0 / bpm.max(1.0)).round().min(most) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_then_import_round_trips_notes() {
        let track = SmfTrack {
            name: "lead".into(),
            lyrics: Vec::new(),
            notes: vec![
                SmfNote {
                    pitch: 60,
                    start_beats: 0.0,
                    len_beats: 1.0,
                    velocity: 0.8,
                },
                SmfNote {
                    pitch: 64,
                    start_beats: 1.0,
                    len_beats: 0.5,
                    velocity: 1.0,
                },
                SmfNote {
                    pitch: 67,
                    start_beats: 2.0,
                    len_beats: 2.0,
                    velocity: 0.5,
                },
            ],
        };
        let bytes = export(std::slice::from_ref(&track), 480);
        let back = import(&bytes).expect("re-import");
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name, "lead");
        assert_eq!(back[0].notes.len(), 3);
        for (a, b) in track.notes.iter().zip(&back[0].notes) {
            assert_eq!(a.pitch, b.pitch);
            assert!(
                (a.start_beats - b.start_beats).abs() < 1e-3,
                "{} vs {}",
                a.start_beats,
                b.start_beats
            );
            assert!(
                (a.len_beats - b.len_beats).abs() < 1e-3,
                "{} vs {}",
                a.len_beats,
                b.len_beats
            );
            assert!(
                (a.velocity - b.velocity).abs() < 0.02,
                "{} vs {}",
                a.velocity,
                b.velocity
            );
        }
    }

    #[test]
    fn a_song_round_trips_its_tempo_map() {
        let song = SmfSong {
            tracks: vec![SmfTrack {
                name: "bass".into(),
                lyrics: Vec::new(),
                notes: vec![SmfNote {
                    pitch: 40,
                    start_beats: 8.0,
                    len_beats: 1.5,
                    velocity: 1.0,
                }],
            }],
            tempo: vec![
                SmfTempo {
                    start_beats: 0.0,
                    bpm: 128.0,
                    numer: 4,
                    denom: 4,
                },
                // A meter change alone, then a tempo change alone: each entry
                // still carries the other's value.
                SmfTempo {
                    start_beats: 8.0,
                    bpm: 128.0,
                    numer: 7,
                    denom: 8,
                },
                SmfTempo {
                    start_beats: 11.5,
                    bpm: 92.5,
                    numer: 7,
                    denom: 8,
                },
            ],
        };
        let back = read(&write(&song, 1920)).expect("read");
        assert_eq!(back.tracks, song.tracks, "exact at 1920 per quarter");
        assert_eq!(back.tempo.len(), 3);
        for (a, b) in song.tempo.iter().zip(&back.tempo) {
            assert_eq!(a.start_beats, b.start_beats);
            assert_eq!((a.numer, a.denom), (b.numer, b.denom));
            assert!((a.bpm - b.bpm).abs() < 1e-3, "{} vs {}", a.bpm, b.bpm);
        }
    }

    #[test]
    fn a_file_without_a_tempo_has_an_empty_map() {
        let bytes = export(&[], 480);
        assert!(read(&bytes).unwrap().tempo.is_empty());
    }

    #[test]
    fn import_rejects_garbage() {
        assert!(import(b"not a midi file").is_err());
    }

    #[test]
    fn import_keeps_a_note_that_has_no_note_off() {
        // a track with NoteOn(60) but no NoteOff — released only by end-of-track.
        let track = vec![
            TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Meta(MetaMessage::TrackName(b"x")),
            },
            TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Midi {
                    channel: u4::new(0),
                    message: MidiMessage::NoteOn {
                        key: u7::new(60),
                        vel: u7::new(100),
                    },
                },
            },
            TrackEvent {
                delta: u28::new(960),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            },
        ];
        let smf = Smf {
            header: Header::new(Format::SingleTrack, Timing::Metrical(u15::new(480))),
            tracks: vec![track],
        };
        let mut bytes = Vec::new();
        smf.write(&mut bytes).unwrap();
        let back = import(&bytes).expect("import");
        assert_eq!(back.len(), 1);
        assert_eq!(
            back[0].notes.len(),
            1,
            "the hung note is flushed at track end, not dropped"
        );
        assert!(
            (back[0].notes[0].len_beats - 2.0).abs() < 1e-3,
            "len clamped to EOT (960 ticks = 2 beats)"
        );
    }

    /// A track that says these lyrics, a note to each, as somebody else wrote
    /// them.
    fn sung(words: &[&[u8]]) -> Vec<u8> {
        let mut track = Vec::new();
        let midi = |message| TrackEventKind::Midi {
            channel: u4::new(0),
            message,
        };
        let mut push = |delta: u32, kind| {
            track.push(TrackEvent {
                delta: u28::new(delta),
                kind,
            })
        };
        let (key, vel) = (u7::new(60), u7::new(90));
        for word in words {
            push(0, TrackEventKind::Meta(MetaMessage::Lyric(word)));
            push(0, midi(MidiMessage::NoteOn { key, vel }));
            push(480, midi(MidiMessage::NoteOff { key, vel }));
        }
        push(0, TrackEventKind::Meta(MetaMessage::EndOfTrack));
        let header = Header::new(Format::SingleTrack, Timing::Metrical(u15::new(480)));
        let smf = Smf {
            header,
            tracks: vec![track],
        };
        let mut out = Vec::new();
        smf.write(&mut out).unwrap();
        out
    }

    fn read_back(words: &[&[u8]]) -> Vec<String> {
        let track = import(&sung(words)).unwrap().remove(0);
        let beats = (0..words.len()).map(|b| b as f64);
        beats
            .map(|b| track.lyric_at(b).unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn syllables_are_joined_however_the_file_says_so() {
        assert_eq!(read_back(&[b"hel-", b"lo", b"you"]), ["hel-", "lo", "you"]);
        assert_eq!(
            read_back(&[b"Dai", b"sy, ", b"give ", b"me "]),
            ["Dai-", "sy,", "give", "me"]
        );
        // Line ends are not words, and one word to a note needs no joining.
        assert_eq!(
            read_back(&[b"one", b"\rtwo", b"\r", b"three"]),
            ["one", "two", "", "three"]
        );
        assert_eq!(read_back(&[b"f\xfcr"]), ["f\u{fc}r"], "before UTF-8");
    }

    #[test]
    fn words_go_out_before_their_notes_and_come_back() {
        let note = |start_beats| SmfNote {
            pitch: 60,
            start_beats,
            len_beats: 1.0,
            velocity: 1.0,
        };
        let track = SmfTrack {
            name: "voice".into(),
            notes: vec![note(0.0), note(1.0), note(2.0)],
            lyrics: vec![(0.0, "hel-".into()), (2.0, "\u{266a}".into())],
        };
        let bytes = export(std::slice::from_ref(&track), 480);
        assert_eq!(import(&bytes).unwrap(), std::slice::from_ref(&track));
        assert_eq!(track.lyric_at(1.0), None);
        assert_eq!(track.lyric_at(0.01), Some("hel-"), "near enough");
        let smf = Smf::parse(&bytes).unwrap();
        let first = |f: fn(&TrackEventKind) -> bool| {
            let mut events = smf.tracks[0].iter();
            events.position(|e| f(&e.kind)).unwrap()
        };
        let word = first(|k| matches!(k, TrackEventKind::Meta(MetaMessage::Lyric(_))));
        assert!(word < first(|k| matches!(k, TrackEventKind::Midi { .. })));
    }
}
