//! **Sessions to draw**, built from commands rather than written by hand.
//!
//! `tests/perf.rs` needs something big enough that a missing cull shows up as
//! a stall, and the snapshot suite needs something whose picture is stable
//! frame to frame and machine to machine. So this is deterministic — no clock,
//! no RNG, no filesystem — and it goes through [`Document::apply`], so a
//! fixture can never contain a project the model would refuse.
//!
//! [`Shape::big`] is the performance ceiling: 50 tracks, 510 clips, 6 120
//! notes — comfortably past any session made by hand. [`Shape::demo`] is what
//! `--demo` opens and most snapshots show.

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::marker::MarkerCommand;
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::{MusicalTime, PPQN};

/// How much project to make.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub tracks: usize,
    pub clips_per_track: usize,
    pub notes_per_clip: usize,
}

impl Shape {
    /// The perf ceiling: 50 tracks and 510 clips. Fifteen clips per track
    /// because a third of the tracks are buses and carry none.
    ///
    /// Every one of these clips is on the timeline at once, so a painter that
    /// loops over the document instead of the window misses its frame budget —
    /// which is the failure the perf tests have to be able to see.
    pub fn big() -> Self {
        Self {
            tracks: 50,
            clips_per_track: 15,
            notes_per_clip: 24,
        }
    }

    /// A small session for snapshots: four tracks, legible at a glance, and
    /// small enough that a picture of it fits in a review diff.
    pub fn demo() -> Self {
        Self {
            tracks: 4,
            clips_per_track: 3,
            notes_per_clip: 8,
        }
    }

    pub fn clips(&self) -> usize {
        self.tracks * self.clips_per_track
    }
}

/// One bar at the fixture's 4/4.
const BAR: MusicalTime = MusicalTime(4 * PPQN);

/// Build the document, and hand back the allocator so a caller can keep
/// minting ids that do not collide with it.
///
/// Tracks alternate MIDI / audio / bus so every code path in the painter is
/// exercised by every fixture; a bus has no clips, which is also a case the
/// row painter has to survive.
pub fn build(shape: Shape) -> (Document, IdAlloc) {
    let mut doc = Document::default();
    let mut ids = IdAlloc::new();

    let mut rejected = Vec::new();
    for cmd in commands(&mut ids, shape) {
        for ev in doc.apply(cmd) {
            if let applause_model::document::Event::Rejected { reason } = ev {
                rejected.push(reason);
            }
        }
    }
    assert!(
        rejected.is_empty(),
        "the fixture built an illegal project: {rejected:?}"
    );

    (doc, ids)
}

/// Put the fixture into a live session, through the session.
///
/// The way in a frontend must use: the session owns the id allocator and the
/// history, so a `Document` built behind its back would hand out ids the
/// session would later mint again. Lands as one history entry.
pub fn populate(session: &mut applause_session::Session, shape: Shape) {
    let mut ids = session.ids().clone();
    let cmds = commands(&mut ids, shape);
    *session.ids() = ids;
    session.edit_all(cmds);
    audio(session, shape);
}

/// Put a piece that is **hard to write out** into a live session: what the
/// sheet view is looked at with, and its tests. Dense sixteenths, triplets,
/// two voices in one hand, chords with seconds and a fistful of accidentals,
/// two bars of 7/8, a change of key, grace notes, drums, and a flute that is
/// never quite on the beat.
pub fn recital(session: &mut applause_session::Session) {
    let q = PPQN;
    let (e, s, t) = (q / 2, q / 4, q / 3);
    // Where each bar starts: the fifth and sixth are of seven eighths.
    let mut bars = vec![0i64];
    for b in 1..=10 {
        bars.push(bars[b - 1] + if b == 5 || b == 6 { e * 7 } else { q * 4 });
    }
    let at = |bar: usize, beat: i64| bars[bar - 1] + beat;
    let mut piano: Vec<(i64, i64, u8)> = Vec::new();
    let mut flute = piano.clone();
    let mut bass = piano.clone();
    let mut drums = piano.clone();

    // 1 and 2: sixteenths over spread chords.
    let run = [
        60, 64, 67, 72, 76, 72, 67, 64, 62, 65, 69, 74, 77, 74, 69, 65,
    ];
    for b in [1, 2] {
        for (i, p) in run.iter().enumerate() {
            piano.push((at(b, i as i64 * s), s, p + 7 * (b as u8 - 1)));
        }
        for (i, chord) in [[36u8, 43, 52], [38, 45, 53]].iter().enumerate() {
            piano.extend(chord.map(|p| (at(b, i as i64 * q * 2), q * 2, p)));
        }
    }
    // 3: triplets against eighths.
    for i in 0..12 {
        let p = [72, 74, 76, 77, 76, 74, 72, 71, 69, 67, 69, 71][i as usize];
        piano.push((at(3, i * t), t, p));
    }
    for i in 0..8 {
        piano.push((
            at(3, i * e),
            e,
            [48, 55, 52, 55, 45, 52, 48, 52][i as usize],
        ));
    }
    // 4: a tune held over moving notes in the same hand.
    piano.extend([(at(4, 0), q * 3, 79), (at(4, q * 3), q, 77)]);
    for i in 0..8 {
        piano.push((
            at(4, i * e),
            e,
            [71, 67, 69, 67, 71, 67, 69, 65][i as usize],
        ));
    }
    piano.extend([(at(4, 0), q * 4, 43), (at(4, 0), q * 4, 50)]);
    // 5 and 6: sevens, as 2 + 2 + 3.
    for b in [5, 6] {
        for i in 0..7 {
            piano.push((at(b, i * e), e, [64, 67, 64, 69, 64, 67, 71][i as usize]));
        }
        for (i, len) in [(0, 2), (2, 2), (4, 3)] {
            piano.push((at(b, i * e), len * e, 45));
        }
    }
    // 7 to 10, in another key: clusters, and everything sharp and flat at
    // once.
    for (b, chords) in [
        (7, [[60u8, 61, 64, 66, 70], [59, 62, 63, 66, 69]]),
        (8, [[63, 65, 67, 68, 72], [62, 63, 68, 70, 74]]),
        (9, [[61, 63, 66, 67, 71], [60, 62, 66, 69, 71]]),
        (10, [[63, 67, 70, 72, 74], [63, 65, 67, 70, 75]]),
    ] {
        for (i, chord) in chords.iter().enumerate() {
            let len = if b == 9 { q + e } else { q * 2 };
            piano.extend(chord.map(|p| (at(b, i as i64 * q * 2), len, p)));
            let low = chord[0] - 24;
            piano.push((at(b, i as i64 * q * 2), q * 2, low));
            piano.push((at(b, i as i64 * q * 2), q * 2, low + 7));
        }
    }

    // The flute: long notes tied over, dotted ones, ornaments.
    let tune: [(usize, i64, i64, u8); 22] = [
        (1, 0, q + e, 79),
        (1, q + e, e, 81),
        (1, q * 2, q * 3, 83),
        (2, q, e + s, 81),
        (2, q + e + s, s, 79),
        (2, q * 2 - 110, 90, 77),
        (2, q * 2, q * 2, 76),
        (3, 0, q * 2, 74),
        (3, q * 2, t, 76),
        (3, q * 2 + t, t, 77),
        (3, q * 2 + t * 2, t, 78),
        (3, q * 3, q, 79),
        (4, 0, q * 4, 81),
        (5, 0, q, 76),
        (5, q, q, 79),
        (5, q * 2, q + e, 81),
        (6, 0, e * 7, 83),
        (7, 0, q * 2, 84),
        (7, q * 2, q + e, 82),
        (7, q * 3 + e, e, 80),
        (8, 0, q * 6, 79),
        (9, q * 2, q * 6, 75),
    ];
    // Out by up to some twenty milliseconds, but the same way every time.
    for (i, (b, from, len, p)) in tune.into_iter().enumerate() {
        let out = [0, 61, -44, 25, -70, 38, 12, -33][i % 8];
        let short = [90, 30, 160, 0, 70][i % 5];
        flute.push(((at(b, from) + out).max(0), (len - short).max(60), p));
    }

    for (b, root) in [36u8, 38, 41, 43, 45, 45, 44, 39, 42, 39]
        .iter()
        .enumerate()
    {
        let b = b + 1;
        let (from, len) = (at(b, 0), bars[b] - at(b, 0));
        bass.push((from, q + e, *root));
        bass.push((from + q + e, len - q - e, root + 7));
    }

    for (b, end) in bars.iter().enumerate().skip(1) {
        let len = end - at(b, 0);
        for i in 0..len / e {
            drums.push((at(b, i * e), 120, if i == 7 { 46 } else { 42 }));
        }
        let kicks: &[i64] = if len == q * 4 { &[0, 3, 4] } else { &[0, 4] };
        drums.extend(kicks.iter().map(|k| (at(b, k * e), 120, 36)));
        let snares: &[i64] = if len == q * 4 { &[2, 6] } else { &[2, 5] };
        drums.extend(snares.iter().map(|k| (at(b, k * e), 120, 38)));
        if b == 4 || b == 10 {
            let fill = [50, 50, 48, 48, 45, 45, 41, 41];
            let hits = fill.iter().enumerate();
            drums.extend(hits.map(|(i, p)| (at(b, q * 2 + i as i64 * s), 100, *p)));
        }
        if b == 1 || b == 5 {
            drums.push((at(b, 0), 200, 49));
        }
    }

    let mut cmds: Vec<Command> = vec![
        meter(bars[4], 7, 8),
        meter(bars[6], 4, 4),
        key(0, bars[6], "C major"),
        key(bars[6], bars[10] - bars[6], "Eb major"),
    ];
    let mut ids = session.ids().clone();
    for (name, notes) in [
        ("Flute", flute),
        ("Piano", piano),
        ("Bass", bass),
        ("Drums", drums),
    ] {
        part(&mut cmds, &mut ids, name, bars[10], &notes);
    }
    for (at, name) in [(0, "Opening"), (bars[4], "Sevens"), (bars[6], "Close")] {
        cmds.push(
            MarkerCommand::Add {
                id: ids.marker(),
                at: MusicalTime(at),
                name: name.into(),
            }
            .into(),
        );
    }
    *session.ids() = ids;
    session.edit_all(cmds);
}

fn meter(at: i64, numer: u8, denom: u8) -> Command {
    let at = MusicalTime(at);
    applause_model::tempo::TempoCommand::SetTimeSignature { at, numer, denom }.into()
}

fn key(at: i64, len: i64, name: &str) -> Command {
    applause_model::harmony::HarmonyCommand::PinKey {
        at: MusicalTime(at),
        len: MusicalTime(len),
        key: applause_model::harmony::Key::parse(name).expect("a key"),
    }
    .into()
}

/// A MIDI track with one clip on it.
fn part(
    cmds: &mut Vec<Command>,
    ids: &mut IdAlloc,
    name: &str,
    len: i64,
    notes: &[(i64, i64, u8)],
) {
    let (track, clip) = (ids.track(), ids.clip());
    cmds.push(
        TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: name.into(),
        }
        .into(),
    );
    cmds.push(
        ClipCommand::AddMidi {
            track,
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime(len),
        }
        .into(),
    );
    cmds.extend(notes.iter().map(|(at, len, pitch)| {
        NoteCommand::Add {
            track,
            clip,
            note: ids.note(),
            pitch: *pitch,
            start: MusicalTime(*at),
            len: MusicalTime(*len),
            velocity: 0.8,
        }
        .into()
    }));
}

/// Put a small **song** into a live session: sixteen bars with chords, a key,
/// and a change of key half way, which the figure [`populate`] writes has none
/// of. Five tracks, each a different thing to whatever reads the harmony: the
/// chords themselves, a bass on their roots, a tune with ornaments and one
/// blue note in it, a pad of a single held note, and drums.
pub fn song(session: &mut applause_session::Session) {
    let mut ids = session.ids().clone();
    // Root, third, fifth and seventh of each bar; two chords in the fourth.
    let verse: [&[(i64, [u8; 4])]; 4] = [
        &[(0, [48, 52, 55, 59])],
        &[(0, [45, 48, 52, 55])],
        &[(0, [41, 45, 48, 52])],
        &[(0, [50, 53, 57, 60]), (2, [43, 47, 50, 53])],
    ];
    // Each note: where in the four bars and for how long, in sixteenths, and
    // its pitch.
    let tune: [(i64, i64, u8); 15] = [
        (0, 6, 76),
        (6, 1, 77),
        (7, 1, 78),
        (8, 8, 79),
        (16, 4, 76),
        (20, 2, 74),
        (22, 2, 72),
        (24, 8, 69),
        (32, 8, 72),
        (40, 4, 75),
        (44, 4, 76),
        (48, 4, 77),
        (52, 4, 74),
        (56, 2, 71),
        (58, 6, 74),
    ];
    let q = PPQN / 4;
    let mut parts: [Vec<(i64, i64, u8)>; 5] = Default::default();
    for four in 0..4i64 {
        let at = four * 64;
        // The second half is a tone and a half up: C, then Eb.
        let up = if four < 2 { 0 } else { 3 };
        for (b, bar) in verse.iter().enumerate() {
            let bar_at = at + b as i64 * 16;
            for (beat, chord) in bar.iter() {
                let len = 16 / bar.len() as i64;
                let from = bar_at + beat * 4;
                for p in chord {
                    parts[0].push((from, len, p + 12 + up));
                }
                parts[1].push((from, len / 2, chord[0] - 12 + up));
                parts[1].push((from + len / 2, len / 2, chord[0] - 12 + up));
            }
            for beat in 0..4 {
                parts[4].push((bar_at + beat * 4, 1, if beat % 2 == 0 { 36 } else { 38 }));
                parts[4].push((bar_at + beat * 4 + 2, 1, 42));
            }
        }
        parts[2].extend(tune.map(|(a, l, p)| (at + a, l, p + up)));
        parts[3].push((at, 64, 55 + up));
    }
    let names = ["Chords", "Bass", "Tune", "Pad", "Drums"];
    let mut cmds: Vec<Command> = Vec::new();
    for (name, notes) in names.into_iter().zip(parts) {
        let track = ids.track();
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind: TrackKind::Midi,
                name: name.into(),
            }
            .into(),
        );
        // One clip for each eight bars.
        for half in 0..2 {
            let clip = ids.clip();
            let (start, len) = (BAR * 8 * half, BAR * 8);
            cmds.push(
                ClipCommand::AddMidi {
                    track,
                    clip,
                    start,
                    len,
                }
                .into(),
            );
            for (at, l, pitch) in &notes {
                let at = MusicalTime(at * q) - start;
                if at < MusicalTime::ZERO || at >= len {
                    continue;
                }
                cmds.push(
                    NoteCommand::Add {
                        track,
                        clip,
                        note: ids.note(),
                        pitch: *pitch,
                        start: at,
                        len: MusicalTime(l * q),
                        velocity: 0.8,
                    }
                    .into(),
                );
            }
        }
    }
    *session.ids() = ids;
    session.edit_all(cmds);
}

/// The [`song`] as a **mix**: something to listen to and to look at. Every
/// track has an instrument and a chain, the chords and the pad go through a
/// bus, and two tracks are sent to a reverb.
pub fn mix(session: &mut applause_session::Session) {
    song(session);
    let song: Vec<TrackId> = session.document().tracks.iter().map(|t| t.id).collect();
    let [chords, bass, tune, pad, drums] = song[..] else {
        return;
    };
    let mut ids = session.ids().clone();
    let (keys, verb) = (ids.track(), ids.track());
    let mut cmds: Vec<Command> = Vec::new();
    for (id, name) in [(keys, "Keys bus"), (verb, "Reverb")] {
        let name = name.into();
        let kind = TrackKind::Bus;
        cmds.push(TrackCommand::Add { id, kind, name }.into());
    }

    // Wave, attack, decay, sustain, release, cutoff and level.
    const SYNTHS: [[f64; 7]; 4] = [
        [1.0, 0.01, 0.5, 0.5, 0.3, 2_400.0, 0.35],
        [1.0, 0.005, 0.3, 0.6, 0.1, 500.0, 0.8],
        [2.0, 0.01, 0.2, 0.6, 0.2, 6_000.0, 0.3],
        [3.0, 0.4, 1.0, 0.8, 1.0, 3_000.0, 0.4],
    ];
    let synths = song.iter().zip(SYNTHS).map(|(track, synth)| {
        let params = (0u32..).zip(synth).collect();
        (*track, PluginSlot::Instrument, BuiltinId::PolySynth, params)
    });
    // The drums are written for a kit: on a synth they are four low notes.
    let machine = vec![(0, 1.0)]; // The 909.
    let kit = (
        drums,
        PluginSlot::Instrument,
        BuiltinId::DrumMachine,
        machine,
    );
    // By the number of each control: see `applause-dsp`. The EQ scoops the
    // middle out of the chords, for a difference with a shape to it.
    let scoop = vec![(1, -9.0), (2, 900.0), (3, -8.0), (4, 1.2), (6, 6.0)];
    let chain = [
        (chords, 0, BuiltinId::Eq, scoop),
        (chords, 1, BuiltinId::Chorus, vec![]),
        (bass, 0, BuiltinId::Saturator, vec![(0, 12.0), (2, -6.0)]),
        (bass, 1, BuiltinId::Compressor, vec![(0, -24.0), (1, 4.0)]),
        (tune, 0, BuiltinId::Delay, vec![(2, 0.25)]),
        (pad, 0, BuiltinId::Filter, vec![(0, 1.0), (1, 300.0)]),
        (drums, 0, BuiltinId::Compressor, vec![(0, -20.0), (4, 6.0)]),
        (verb, 0, BuiltinId::Reverb, vec![(0, 0.8), (3, 1.0)]),
    ]
    .map(|(track, at, plugin, params)| (track, PluginSlot::Fx(at), plugin, params));
    for (track, slot, plugin, params) in synths.chain([kit]).chain(chain) {
        cmds.push(
            PluginCommand::Insert {
                track,
                slot,
                id: ids.processor(),
                plugin: PluginRef::Builtin(plugin),
            }
            .into(),
        );
        cmds.extend(params.into_iter().map(|(param, value)| {
            PluginCommand::SetParam {
                track,
                slot,
                param,
                value,
            }
            .into()
        }));
    }

    for id in [chords, pad] {
        let route = Route::Track(keys);
        cmds.push(RoutingCommand::SetRoute { id, route }.into());
    }
    for (id, level_db) in [(tune, -8.0), (chords, -12.0)] {
        cmds.push(
            RoutingCommand::AddSend {
                id,
                dest: verb,
                level_db,
                pre: false,
            }
            .into(),
        );
    }
    for (id, db) in [(bass, -4.0), (tune, -9.0), (drums, -3.0)] {
        cmds.push(TrackCommand::SetGain { id, db }.into());
    }
    for (id, pan) in [(tune, 0.3), (pad, -0.4)] {
        cmds.push(TrackCommand::SetPan { id, pan }.into());
    }
    *session.ids() = ids;
    session.edit_all(cmds);
}

/// Give the fixture's audio clips something to *be*, so they have waveforms
/// and sound. One take per clip index, shared by every track, which is how the
/// document refers to them.
fn audio(session: &mut applause_session::Session, shape: Shape) {
    let rate = session.config().sample_rate;
    // One bar at the fixture's 120 bpm, which is what a clip is long.
    let frames = (rate * 2.0) as usize;
    for c in 0..shape.clips_per_track {
        session.adopt_take(c as u64, vec![hits(c, frames, rate)]);
    }
}

/// Four decaying tone bursts in a bar: something with a *shape*, so a picture
/// of the fixture shows whether a waveform is drawn the right way up and in the
/// right place.
fn hits(index: usize, frames: usize, rate: f32) -> Vec<f32> {
    let hz = 110.0 * 1.5f32.powi(index as i32 % 4);
    let per = frames / 4;
    (0..frames)
        .map(|i| {
            let into = (i % per.max(1)) as f32;
            let decay = (-into / (rate * 0.12)).exp();
            let phase = i as f32 / rate * hz * std::f32::consts::TAU;
            0.85 * decay * phase.sin()
        })
        .collect()
}

/// The commands that make the fixture. The single source both entry points
/// share, so a document built either way is the same project.
fn commands(ids: &mut IdAlloc, shape: Shape) -> Vec<Command> {
    let mut cmds: Vec<Command> = Vec::new();
    let mut made: Vec<(TrackId, TrackKind)> = Vec::new();

    for t in 0..shape.tracks {
        let track = ids.track();
        let (kind, label) = match t % 3 {
            0 => (TrackKind::Midi, "Keys"),
            1 => (TrackKind::Audio, "Gtr"),
            _ => (TrackKind::Bus, "Bus"),
        };
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind,
                name: format!("{label} {}", t + 1),
            }
            .into(),
        );
        made.push((track, kind));

        // The first track carries automation, so every surface that draws a
        // lane has something to draw. The first track only: a lane is
        // invisible until its track is opened.
        if t == 0 {
            cmds.extend(automation(ids, track));
        }
        cmds.extend(processors(ids, track, kind, t));

        if kind == TrackKind::Bus {
            continue;
        }

        for c in 0..shape.clips_per_track {
            let clip = ids.clip();
            // Stagger each track's clips by a beat so they do not all share an
            // edge: a painter bug that snaps everything to the same x is
            // invisible against a grid of identical starts.
            let start = MusicalTime(BAR.0 * 2 * c as i64 + (t as i64 % 4) * PPQN);
            let len = BAR;
            if kind == TrackKind::Midi {
                cmds.push(
                    ClipCommand::AddMidi {
                        track,
                        clip,
                        start,
                        len,
                    }
                    .into(),
                );
                for n in 0..shape.notes_per_clip {
                    cmds.push(
                        NoteCommand::Add {
                            track,
                            clip,
                            note: ids.note(),
                            // A rising figure that wraps: legible as a shape,
                            // and it covers the pitch range the body painter
                            // has to scale into a row.
                            pitch: 48 + ((n * 5 + t) % 36) as u8,
                            start: MusicalTime(
                                len.0 * n as i64 / shape.notes_per_clip.max(1) as i64,
                            ),
                            len: MusicalTime(PPQN / 2),
                            velocity: 0.5 + (n % 5) as f32 * 0.1,
                        }
                        .into(),
                    );
                }
            } else {
                cmds.push(
                    ClipCommand::AddAudio {
                        track,
                        clip,
                        source: AudioSource::Take(c as u64),
                        start,
                        len,
                        offset_samples: 0,
                    }
                    .into(),
                );
            }
            // Every fourth clip muted, so the muted body colour is always in
            // frame and never has to be arranged for.
            if c % 4 == 3 {
                cmds.push(
                    ClipCommand::SetMuted {
                        track,
                        clip,
                        muted: true,
                    }
                    .into(),
                );
            }
        }
    }

    cmds.extend(wiring(&made));

    for m in 0..4 {
        cmds.push(
            MarkerCommand::Add {
                id: ids.marker(),
                at: MusicalTime(BAR.0 * 8 * m),
                name: format!("Section {}", (b'A' + m as u8) as char),
            }
            .into(),
        );
    }

    cmds
}

/// Where the fixture's signal goes.
///
/// The tracks come in threes — keys, guitar, bus — so each group's two players
/// go into its bus, and the odd track left at the end keeps its output on
/// master and reaches the first bus by an aux **send** instead: one of every
/// state the routing matrix draws.
fn wiring(made: &[(TrackId, TrackKind)]) -> Vec<Command> {
    let mut cmds: Vec<Command> = Vec::new();
    for (t, (id, kind)) in made.iter().enumerate() {
        if *kind == TrackKind::Bus {
            continue;
        }
        // The bus of this group of three, if the fixture is big enough to have
        // reached it.
        if let Some((dest, TrackKind::Bus)) = made.get(t - t % 3 + 2) {
            cmds.push(
                RoutingCommand::SetRoute {
                    id: *id,
                    route: Route::Track(*dest),
                }
                .into(),
            );
        }
    }
    let unrouted = made.iter().enumerate().find(|(t, (_, kind))| {
        *kind != TrackKind::Bus && !matches!(made.get(t - t % 3 + 2), Some((_, TrackKind::Bus)))
    });
    let bus = made.iter().find(|(_, kind)| *kind == TrackKind::Bus);
    if let (Some((_, (id, _))), Some((dest, _))) = (unrouted, bus) {
        cmds.push(
            RoutingCommand::AddSend {
                id: *id,
                dest: *dest,
                level_db: -6.0,
                pre: false,
            }
            .into(),
        );
    }
    cmds
}

/// What a track's processor box has in it.
///
/// Every MIDI track gets an instrument. The insert chains are deliberately
/// *uneven* — nought, one and three — because the box's height comes from the
/// longest chain in the session, and equal chains could not tell a right
/// answer from `fx.len()`.
///
/// One track's second insert is bypassed, so the bypassed colour is always in
/// frame; one carries a parameter the user has moved, so the inspector's
/// "document first, plugin second" rule has something to show.
fn processors(ids: &mut IdAlloc, track: TrackId, kind: TrackKind, t: usize) -> Vec<Command> {
    let mut cmds: Vec<Command> = Vec::new();
    if kind == TrackKind::Midi {
        cmds.push(
            PluginCommand::Insert {
                track,
                slot: PluginSlot::Instrument,
                id: ids.processor(),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
        );
    }
    let chain: &[BuiltinId] = match t % 3 {
        0 => &[BuiltinId::Eq, BuiltinId::Compressor, BuiltinId::Reverb],
        1 => &[BuiltinId::Saturator],
        _ => &[],
    };
    for (i, builtin) in chain.iter().enumerate() {
        cmds.push(
            PluginCommand::Insert {
                track,
                slot: PluginSlot::Fx(i),
                id: ids.processor(),
                plugin: PluginRef::Builtin(*builtin),
            }
            .into(),
        );
    }
    if t == 0 && chain.len() > 1 {
        cmds.push(
            PluginCommand::SetBypass {
                track,
                slot: PluginSlot::Fx(1),
                bypass: true,
            }
            .into(),
        );
        cmds.push(
            PluginCommand::SetParam {
                track,
                slot: PluginSlot::Fx(0),
                param: 0,
                value: 220.0,
            }
            .into(),
        );
    }
    cmds
}

/// A gain lane with a shaped ride on it, and an empty pan lane.
///
/// Two lanes, so the row layout has a stack to lay out. The pan lane is left
/// empty on purpose: a lane with nothing on it has its own picture (a dashed
/// line where the control rests).
fn automation(ids: &mut IdAlloc, track: TrackId) -> Vec<Command> {
    let gain = ids.lane();
    let mut cmds: Vec<Command> = vec![AutomationCommand::AddLane {
        track,
        lane: gain,
        target: AutomationTarget::TrackGain,
        default: 0.0,
        scale: None,
    }
    .into()];
    // A fade in, a step, a bent ramp and a curve home — one of each shape, so
    // every way a line is drawn is in every picture of a lane.
    for (beat, value, interp, tension) in [
        (0i64, -40.0, Interp::Linear, 0.0),
        (4, 0.0, Interp::Hold, 0.0),
        (8, -12.0, Interp::Linear, 0.45),
        (14, 6.0, Interp::Smooth, 0.0),
        (16, 0.0, Interp::Linear, 0.0),
    ] {
        cmds.push(
            AutomationCommand::SetPoint {
                track,
                lane: gain,
                at: MusicalTime(beat * PPQN),
                value,
                interp,
                tension,
            }
            .into(),
        );
    }
    cmds.push(
        AutomationCommand::AddLane {
            track,
            lane: ids.lane(),
            target: AutomationTarget::TrackPan,
            default: 0.0,
            scale: None,
        }
        .into(),
    );
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_has_automation_to_draw() {
        let (doc, _) = build(Shape::demo());
        let lanes = &doc.tracks[0].lanes;
        assert_eq!(lanes.len(), 2, "a gain lane and a pan lane");
        assert_eq!(lanes[0].curve.points().len(), 5);
        assert!(lanes[0].drives());
        assert!(
            !lanes[1].drives(),
            "an empty lane is a state worth drawing too"
        );
        assert!(
            doc.tracks.iter().skip(1).all(|t| t.lanes.is_empty()),
            "only the first track, so no other picture changes"
        );
    }

    #[test]
    fn the_fixture_has_a_processor_box_worth_drawing() {
        let (doc, _) = build(Shape::demo());
        // Uneven on purpose: the box's height is the longest chain.
        let chains: Vec<usize> = doc.tracks.iter().map(|t| t.fx.len()).collect();
        assert_eq!(chains, vec![3, 1, 0, 3]);
        assert!(
            doc.tracks
                .iter()
                .all(|t| (t.kind == TrackKind::Midi) == t.instrument.is_some()),
            "a MIDI track has an instrument and nothing else may"
        );
        assert!(
            doc.tracks[0].fx[1].bypass,
            "the bypassed colour needs to be in frame"
        );
        assert_eq!(
            doc.tracks[0].fx[0].params,
            vec![(0, 220.0)],
            "and a moved parameter, for the inspector"
        );
    }

    #[test]
    fn the_big_fixture_is_the_size_it_claims() {
        let shape = Shape::big();
        let (doc, _) = build(shape);
        assert_eq!(doc.tracks.len(), 50);

        let clips: usize = doc
            .tracks
            .iter()
            .map(|t| t.clips.len() + t.audio_clips.len())
            .sum();
        let notes: usize = doc
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.notes.len())
            .sum();
        // Every third track is a bus and carries nothing, so the count is the
        // shape minus those.
        assert_eq!(clips, 510, "clips actually on the timeline");
        assert_eq!(notes, 6_120);
    }

    #[test]
    fn the_drums_of_the_mix_are_played_by_a_kit() {
        let app = crate::App::mix();
        let doc = app.session.document();
        let drums = doc.tracks.iter().find(|t| t.name == "Drums").unwrap();
        let instrument = drums.instrument.as_ref().unwrap();
        assert_eq!(
            instrument.plugin,
            PluginRef::Builtin(BuiltinId::DrumMachine),
            "a synth plays a kick, a snare and a hat as the same low note"
        );
        let kit = applause_edit::drums::Kit::of(doc, drums.id).unwrap();
        assert!(
            kit.lanes.iter().filter(|l| l.hits > 0).all(|l| l.known),
            "every note is a drum of the kit"
        );
        assert!(
            applause_edit::drums::Kit::shown(doc, drums.id).is_none(),
            "and the roll opens as keys, as every track's does"
        );
    }

    #[test]
    fn a_fixture_is_the_same_project_every_time() {
        // Snapshots and perf numbers both depend on this.
        let (a, _) = build(Shape::demo());
        let (b, _) = build(Shape::demo());
        assert_eq!(a, b);
    }
}
