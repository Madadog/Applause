//! Standard MIDI File (SMF) import/export, in quarter-note **beats**.
//!
//! Pure functions over `midly`. [`read`] turns `.mid` bytes into note tracks
//! and the tempo map (ticks → beats via the file's ticks-per-quarter), and
//! [`write`](fn@write) does the reverse, putting the tempo map in a conductor
//! track of its own. Positions and lengths are `f64` beats (a quarter = 1
//! beat); velocity is `0.0..=1.0`. [`import`] and [`export`] are the same for
//! notes alone.
use midly::num::{u15, u24, u28, u4, u7};
use midly::{Format, Header, MetaMessage, MidiMessage, PitchBend, Smf, Timing, TrackEvent, TrackEventKind};

/// A note read from / written to an SMF, positioned in beats.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfNote {
    pub pitch: u8,
    pub start_beats: f64,
    pub len_beats: f64,
    pub velocity: f32,
    /// Counted from 0.
    pub channel: u8,
    /// How fast its key came up, `[0, 1]`; 0 if nobody said.
    pub release: f32,
    /// How hard its key was pressed while it was down: beats from its start, and
    /// `[0, 1]` from then on.
    pub pressed: Vec<(f64, f32)>,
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
    /// The pedals and wheels that were moved, and the sounds that were chosen.
    pub controls: Vec<SmfControl>,
}

/// One controller, and where it was put when.
#[derive(Clone, Debug, PartialEq)]
pub struct SmfControl {
    pub what: SmfWhat,
    /// The channel it is for, counted from 0, or `None` for all that the track's
    /// notes are on.
    pub channel: Option<u8>,
    /// Beats, and the value from then on.
    pub moves: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmfWhat {
    /// A controller by its number: 0 to 127.
    Controller(u8),
    /// The pitch wheel: -8192 to 8191.
    Bend,
    /// How hard the keys that are down are leaned on: 0 to 127.
    Pressure,
    /// Which of its 128 sounds a channel plays, counted from 0.
    Program,
}

/// What one channel of a track plays.
struct Part {
    channel: u8,
    /// The notes that are down, by their key, and when each was struck.
    active: [Option<(u64, SmfNote)>; 128],
    notes: Vec<SmfNote>,
    controls: Vec<SmfControl>,
    /// The number of the setting that is being changed, as far as it was given.
    setting: (u8, u8),
}

impl Default for Part {
    fn default() -> Self {
        Self {
            channel: 0,
            active: [const { None }; 128],
            notes: Vec::new(),
            controls: Vec::new(),
            setting: (127, 127),
        }
    }
}

impl Part {
    /// Take in what was played at `abs`. Whether it says that this is one player
    /// with a channel for each note.
    fn hear(&mut self, message: MidiMessage, abs: u64, beats: &impl Fn(u64) -> f64) -> bool {
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                // Struck again while it is down: the one before ends there.
                self.release(key.as_int(), 0, abs, beats);
                let note = SmfNote {
                    pitch: key.as_int(),
                    start_beats: beats(abs),
                    velocity: f32::from(vel.as_int()) / 127.0,
                    channel: self.channel,
                    ..SmfNote::default()
                };
                self.active[usize::from(key.as_int())] = Some((abs, note));
            }
            // note-off, or note-on with velocity 0 (the running-status convention)
            MidiMessage::NoteOff { key, vel } | MidiMessage::NoteOn { key, vel } => {
                self.release(key.as_int(), vel.as_int(), abs, beats);
            }
            MidiMessage::Aftertouch { key, vel } => {
                let Some((on, note)) = &mut self.active[usize::from(key.as_int())] else {
                    return false;
                };
                let (at, value) = (beats(abs - *on), f32::from(vel.as_int()) / 127.0);
                match note.pressed.last_mut() {
                    // It is at rest until it is pressed.
                    None if value == 0.0 => {}
                    Some(last) if last.0 == at => last.1 = value,
                    Some(last) if last.1 == value => {}
                    _ => note.pressed.push((at, value)),
                }
            }
            MidiMessage::ProgramChange { program } => {
                self.put(SmfWhat::Program, beats(abs), f64::from(program.as_int()));
            }
            MidiMessage::Controller { controller, value } => {
                let value = value.as_int();
                match controller.as_int() {
                    101 => self.setting.0 = value,
                    100 => self.setting.1 = value,
                    // How many channels the notes are given out over.
                    6 => return self.setting == (0, 6) && value > 0,
                    // The settings, and commands.
                    38 | 96..=99 | 120.. => {}
                    // Which bank a sound is from: most files say the first of
                    // every channel, which it is anyway.
                    n @ (0 | 32) if value == 0 && !self.moved(SmfWhat::Controller(n)) => {}
                    n => self.put(SmfWhat::Controller(n), beats(abs), f64::from(value)),
                }
            }
            MidiMessage::PitchBend { bend } => {
                self.put(SmfWhat::Bend, beats(abs), f64::from(bend.as_int()));
            }
            MidiMessage::ChannelAftertouch { vel } => {
                self.put(SmfWhat::Pressure, beats(abs), f64::from(vel.as_int()));
            }
        }
        false
    }

    /// A key comes up. A keyboard that does not know how fast says 64, or
    /// nothing.
    fn release(&mut self, key: u8, speed: u8, abs: u64, beats: &impl Fn(u64) -> f64) {
        if let Some((on, note)) = self.active[usize::from(key)].take() {
            self.notes.push(SmfNote {
                len_beats: beats((abs - on).max(1)),
                release: match speed {
                    64 => 0.0,
                    speed => f32::from(speed) / 127.0,
                },
                ..note
            });
        }
    }

    fn moved(&self, what: SmfWhat) -> bool {
        self.controls.iter().any(|c| c.what == what)
    }

    fn put(&mut self, what: SmfWhat, at: f64, value: f64) {
        let at_all = self.controls.iter().position(|c| c.what == what);
        let k = at_all.unwrap_or_else(|| {
            let moves = Vec::new();
            let channel = (what == SmfWhat::Program).then_some(self.channel);
            self.controls.push(SmfControl { what, channel, moves });
            self.controls.len() - 1
        });
        let moves = &mut self.controls[k].moves;
        match moves.last_mut() {
            Some(last) if last.0 == at => last.1 = value,
            // Said again, which it is by some on every beat.
            Some(last) if last.1 == value => {}
            _ => moves.push((at, value)),
        }
    }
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
///
/// A file of a single track has a whole band on it, told apart by channel, and
/// is read as a track for each, and every note keeps the channel it was on. Unless it is one player on an instrument that
/// gives every note a channel of its own (MPE), which says so.
pub fn read(bytes: &[u8]) -> Result<SmfSong, String> {
    let smf = Smf::parse(bytes).map_err(|e| e.to_string())?;
    // One timed by a film's clock has its ticks in seconds, whatever tempo it may
    // name as well: read as 120 beats a minute, each falls where it did.
    let clock = match smf.header.timing {
        Timing::Metrical(_) => None,
        Timing::Timecode(fps, sub) => Some(f64::from(fps.as_f32()) * f64::from(sub)),
    };
    let ppq = match (smf.header.timing, clock) {
        (Timing::Metrical(t), _) => t.as_int() as f64,
        (_, clock) => clock.unwrap_or_default() / 2.0,
    }
    .max(1.0);

    let mut out = Vec::new();
    let mut changes: Vec<(u64, Change)> = Vec::new();
    let beats = |tick: u64| tick as f64 / ppq;
    for track in &smf.tracks {
        let mut name = String::new();
        let mut abs: u64 = 0;
        let mut lyrics = Vec::new();
        // Each channel is an instrument of its own, and a key held on one is
        // not let go of on another.
        let mut parts: [Part; 16] = std::array::from_fn(|channel| Part {
            channel: channel as u8,
            ..Part::default()
        });
        let mut one_player = smf.header.format != Format::SingleTrack;
        let mut a_channel_a_note = false;
        for ev in track {
            abs += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(bytes)) => {
                    name = String::from_utf8_lossy(bytes).into_owned();
                }
                TrackEventKind::Meta(MetaMessage::Lyric(bytes)) => {
                    lyrics.push((beats(abs), text_of(bytes)));
                }
                TrackEventKind::Meta(MetaMessage::Tempo(us)) if clock.is_none() => {
                    let us = f64::from(us.as_int().max(1));
                    changes.push((abs, Change::Bpm(60_000_000.0 / us)));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(numer, pow, _, _)) => {
                    let denom = 1u8.checked_shl(u32::from(pow)).unwrap_or(4);
                    changes.push((abs, Change::Meter(numer.max(1), denom.max(1))));
                }
                TrackEventKind::Midi { channel, message } => {
                    let part = &mut parts[usize::from(channel.as_int())];
                    a_channel_a_note |= part.hear(message, abs, &beats);
                }
                _ => {}
            }
        }
        // Notes still held at the end of the track end with it, rather than
        // being dropped.
        for part in &mut parts {
            for key in 0..128 {
                part.release(key, 0, abs, &beats);
            }
        }
        one_player |= a_channel_a_note;
        let mut lyrics = joined(lyrics);
        let mut played: Vec<(usize, Part)> = (parts.into_iter().enumerate())
            .filter(|(_, part)| !part.notes.is_empty())
            .collect();
        if one_player && played.len() > 1 {
            // Each channel's controllers stay that channel's. Where every note
            // has a channel, they are what a finger did to one note and the next
            // to use its channel, and no lane anybody could read.
            let mut whole = Part::default();
            for (channel, part) in played {
                whole.notes.extend(part.notes);
                let theirs = part.controls.into_iter().filter(|_| !a_channel_a_note);
                whole.controls.extend(theirs.map(|c| SmfControl {
                    channel: Some(channel as u8),
                    ..c
                }));
            }
            played = vec![(0, whole)];
        }
        let split = played.len() > 1;
        // Nothing says whose the words are: most likely the one's that has a
        // note at each.
        let sung = |part: &Part| {
            let words = lyrics.iter();
            let at = |b: f64| part.notes.iter().any(|n| (n.start_beats - b).abs() < 0.02);
            words.filter(|(b, _)| at(*b)).count()
        };
        let all = played.iter().rev();
        let sings = all
            .max_by_key(|(_, part)| sung(part))
            .map_or(0, |(k, _)| *k);
        for (channel, mut part) in played {
            part.notes
                .sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
            let of_channel = match channel {
                9 => "Drums".to_string(),
                _ => format!("Channel {}", channel + 1),
            };
            let name = match (split, name.trim()) {
                (false, _) => name.clone(),
                (true, "") => of_channel,
                (true, name) => format!("{name}: {of_channel}"),
            };
            out.push(SmfTrack {
                name,
                notes: part.notes,
                lyrics: match channel == sings {
                    true => std::mem::take(&mut lyrics),
                    false => Vec::new(),
                },
                controls: part.controls,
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
        let midi = |n: &SmfNote, message| TrackEventKind::Midi {
            channel: u4::new(n.channel & 15),
            message,
        };
        // (abs tick, order within it, what) flattened, then sorted: at one tick
        // the notes that end, what is turned, the words, the notes that begin,
        // and how hard they are pressed.
        let mut evs: Vec<(u64, u8, TrackEventKind)> = Vec::new();
        for n in &t.notes {
            let on = (n.start_beats * pf).round().max(0.0) as u64;
            let off = ((n.start_beats + n.len_beats) * pf).round() as u64;
            let vel = (n.velocity.clamp(0.0, 1.0) * 127.0).round() as u8;
            let key = u7::new(n.pitch.min(127));
            let vel = u7::new(vel.max(1));
            evs.push((on, 5, midi(n, MidiMessage::NoteOn { key, vel })));
            for (at, value) in &n.pressed {
                let at = (((n.start_beats + at) * pf).round().max(0.0) as u64).max(on);
                let vel = u7::new((value.clamp(0.0, 1.0) * 127.0).round() as u8);
                evs.push((at, 6, midi(n, MidiMessage::Aftertouch { key, vel })));
            }
            let vel = u7::new((n.release.clamp(0.0, 1.0) * 127.0).round() as u8);
            let off = off.max(on + 1);
            evs.push((off, 0, midi(n, MidiMessage::NoteOff { key, vel })));
        }
        for (at, text) in &t.lyrics {
            let tick = (at * pf).round().max(0.0) as u64;
            let words = TrackEventKind::Meta(MetaMessage::Lyric(text.as_bytes()));
            evs.push((tick, 4, words));
        }
        let mut used: Vec<u8> = t.notes.iter().map(|n| n.channel & 15).collect();
        used.sort_unstable();
        used.dedup();
        for c in &t.controls {
            let on = match c.channel {
                Some(channel) => vec![channel & 15],
                None => used.clone(),
            };
            for (at, value) in &c.moves {
                let tick = (at * pf).round().max(0.0) as u64;
                // Which bank a sound is from is said before the sound is.
                let (order, message) = said(c.what, *value);
                evs.extend(on.iter().map(|&channel| {
                    let channel = u4::new(channel);
                    (tick, order, TrackEventKind::Midi { channel, message })
                }));
            }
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

/// The message that puts `what` at `value`, and where it goes among those of one
/// tick.
fn said(what: SmfWhat, value: f64) -> (u8, MidiMessage) {
    let seven = u7::new(value.round().clamp(0.0, 127.0) as u8);
    match what {
        SmfWhat::Controller(n) => {
            let controller = u7::new(n.min(127));
            let order = if matches!(n, 0 | 32) { 1 } else { 3 };
            (order, MidiMessage::Controller { controller, value: seven })
        }
        SmfWhat::Bend => {
            let bend = PitchBend::from_int(value.round().clamp(-8192.0, 8191.0) as i16);
            (3, MidiMessage::PitchBend { bend })
        }
        SmfWhat::Pressure => (3, MidiMessage::ChannelAftertouch { vel: seven }),
        SmfWhat::Program => (2, MidiMessage::ProgramChange { program: seven }),
    }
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
            controls: Vec::new(),
            notes: vec![
                SmfNote {
                    pitch: 60,
                    start_beats: 0.0,
                    len_beats: 1.0,
                    velocity: 0.8,
                    channel: 0,
                    ..SmfNote::default()
                },
                SmfNote {
                    pitch: 64,
                    start_beats: 1.0,
                    len_beats: 0.5,
                    velocity: 1.0,
                    channel: 0,
                    ..SmfNote::default()
                },
                SmfNote {
                    pitch: 67,
                    start_beats: 2.0,
                    len_beats: 2.0,
                    velocity: 0.5,
                    channel: 0,
                    ..SmfNote::default()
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
                controls: Vec::new(),
                notes: vec![SmfNote {
                    pitch: 40,
                    start_beats: 8.0,
                    len_beats: 1.5,
                    velocity: 1.0,
                    channel: 0,
                    ..SmfNote::default()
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
            channel: 0,
            ..SmfNote::default()
        };
        let track = SmfTrack {
            name: "voice".into(),
            notes: vec![note(0.0), note(1.0), note(2.0)],
            lyrics: vec![(0.0, "hel-".into()), (2.0, "\u{266a}".into())],
            controls: Vec::new(),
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

    /// Bytes of a file with these tracks: `(delta, status, data)` each.
    fn file(format: u16, division: [u8; 2], tracks: &[&[(u8, &[u8])]]) -> Vec<u8> {
        let mut out = b"MThd\0\0\0\x06".to_vec();
        out.extend(format.to_be_bytes());
        out.extend((tracks.len() as u16).to_be_bytes());
        out.extend(division);
        for t in tracks {
            let mut body: Vec<u8> = Vec::new();
            for (delta, message) in t.iter() {
                body.push(*delta);
                body.extend(*message);
            }
            body.extend([0, 0xFF, 0x2F, 0]);
            out.extend(b"MTrk");
            out.extend((body.len() as u32).to_be_bytes());
            out.extend(body);
        }
        out
    }

    const QUARTER: [u8; 2] = [0, 96];

    #[test]
    fn a_key_is_held_on_a_channel_and_struck_again_begins_again() {
        // The same key on two channels, one let go of while the other sounds.
        let band: &[(u8, &[u8])] = &[
            (0, &[0x90, 60, 100]),
            (48, &[0x91, 60, 50]),
            (48, &[0x80, 60, 0]),
            (96, &[0x81, 60, 0]),
            (0, &[0x90, 62, 100]),
            (96, &[0x90, 62, 90]),
            (96, &[0x80, 62, 0]),
        ];
        let mut song = read(&file(0, QUARTER, &[band])).unwrap();
        assert_eq!(song.tracks.len(), 2);
        assert_eq!(song.tracks[0].name, "Channel 1");
        let at = |t: &SmfTrack| -> Vec<_> {
            let notes = t.notes.iter();
            notes
                .map(|n| (n.pitch, n.start_beats, n.len_beats))
                .collect()
        };
        assert_eq!(
            at(&song.tracks[0]),
            [(60, 0.0, 1.0), (62, 2.0, 1.0), (62, 3.0, 1.0)]
        );
        assert_eq!(at(&song.tracks[1]), [(60, 0.5, 1.5)]);
        // On a track of its own it is one track still, with all of them.
        song = read(&file(1, QUARTER, &[band])).unwrap();
        assert_eq!((song.tracks.len(), song.tracks[0].notes.len()), (1, 4));
    }

    #[test]
    fn a_player_with_a_channel_a_note_is_one_track() {
        let said: &[(u8, &[u8])] = &[
            (0, &[0xB0, 101, 0]),
            (0, &[0xB0, 100, 6]),
            (0, &[0xB0, 6, 15]),
            (0, &[0x91, 60, 100]),
            (0, &[0x92, 64, 100]),
            (96, &[0x81, 60, 0]),
            (0, &[0x82, 64, 0]),
        ];
        let song = read(&file(0, QUARTER, &[said])).unwrap();
        assert_eq!((song.tracks.len(), song.tracks[0].notes.len()), (1, 2));
        assert!(song.tracks[0].controls.is_empty());
    }

    #[test]
    fn pedals_and_wheels_come_with_the_channel_they_are_on() {
        let track: &[(u8, &[u8])] = &[
            (0, &[0x90, 60, 100]),
            (0, &[0x99, 36, 100]),
            (0, &[0xB0, 64, 127]),
            (48, &[0xE0, 0, 96]),
            (0, &[0xD0, 30]),
            (0, &[0xB0, 0, 3]), // a bank
            (48, &[0xB0, 64, 127]),
            (0, &[0xB0, 64, 0]),
            (0, &[0x80, 60, 0]),
            (0, &[0x89, 36, 0]),
        ];
        let song = read(&file(0, QUARTER, &[track])).unwrap();
        assert_eq!(song.tracks[1].name, "Drums");
        assert!(song.tracks[1].controls.is_empty());
        let had: Vec<_> = (song.tracks[0].controls.iter())
            .map(|c| (c.what, c.moves.clone()))
            .collect();
        assert_eq!(
            had,
            [
                (SmfWhat::Controller(64), vec![(0.0, 127.0), (1.0, 0.0)]),
                (SmfWhat::Bend, vec![(0.5, 4096.0)]),
                (SmfWhat::Pressure, vec![(0.5, 30.0)]),
                (SmfWhat::Controller(0), vec![(0.5, 3.0)]),
            ]
        );
    }

    #[test]
    fn a_file_on_a_films_clock_keeps_its_seconds() {
        // 25 frames of 40 ticks: a thousand to the second.
        let track: &[(u8, &[u8])] = &[
            (0, &[0xFF, 0x51, 3, 0x0F, 0x42, 0x40]), // 60 a minute, not counted by
            (125, &[0x90, 60, 100]),
            (125, &[0x80, 60, 0]),
        ];
        let song = read(&file(0, [(-25i8) as u8, 40], &[track])).unwrap();
        let n = &song.tracks[0].notes[0];
        assert_eq!(
            (n.start_beats, n.len_beats),
            (0.25, 0.25),
            "at 120 a minute"
        );
        assert!(song.tempo.is_empty());
    }
}
