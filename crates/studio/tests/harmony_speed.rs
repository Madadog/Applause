//! **What showing the harmony costs**, in frames: at rest, while a note is
//! dragged, on the frame after an edit, and while something else streams edits.
//!
//! The numbers are a benchmark, run by hand:
//! `cargo test -p applause-studio --test harmony_speed -- --ignored --nocapture`.
//! The tests beside it hold what makes them small, counted rather than timed.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_edit::action::Edit;
use applause_edit::Selection;
use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::ids::TrackId;
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_studio::app::Layout;
use applause_studio::harmony::Showing;
use applause_studio::{theme, App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect};

const ON: Showing = Showing {
    lane: true,
    roll: true,
};
const OFF: Showing = Showing {
    lane: false,
    roll: false,
};

/// `tracks` tracks of `bars` bars in clips of eight: comping, arpeggios, bass,
/// and a tune, round and round.
fn song(tracks: usize, bars: i64) -> App {
    let mut session = Session::new(Config::default());
    session.set_catalogue(applause_session::Catalogue::builtins_only());
    let mut ids = session.ids().clone();
    let mut cmds: Vec<Command> = Vec::new();
    let s = MusicalTime::BEAT / 4;
    let chords = [[0u8, 4, 7], [9, 12, 16], [5, 9, 12], [7, 11, 14]];
    for t in 0..tracks {
        let track = ids.track();
        let name = format!("Track {t}");
        let kind = TrackKind::Midi;
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind,
                name,
            }
            .into(),
        );
        for at in (0..bars).step_by(8) {
            let clip = ids.clip();
            let (start, len) = (MusicalTime::BEAT * 4 * at, MusicalTime::BEAT * 32);
            cmds.push(
                ClipCommand::AddMidi {
                    track,
                    clip,
                    start,
                    len,
                }
                .into(),
            );
            let mut put = |at: i64, len: i64, pitch: u8| {
                cmds.push(
                    NoteCommand::Add {
                        track,
                        clip,
                        note: ids.note(),
                        pitch,
                        start: s * at,
                        len: s * len,
                        velocity: 0.8,
                    }
                    .into(),
                )
            };
            for b in 0..8i64 {
                let (at, c) = (b * 16, chords[b as usize % 4]);
                match t % 4 {
                    0 => (0..4).for_each(|i| c.iter().for_each(|p| put(at + i * 4, 3, 60 + p))),
                    1 => (0..16).for_each(|i| put(at + i, 1, 60 + c[i as usize % 3])),
                    2 => (0..8).for_each(|i| put(at + i * 2, 2, 36 + c[0])),
                    _ => (0..8).for_each(|i| put(at + i * 2, 2, 72 + c[i as usize % 3] + 1)),
                }
            }
        }
    }
    *session.ids() = ids;
    session.edit_all(cmds);
    let mut app = App::with_session(session);
    app.mixer = false;
    app
}

/// The app over egui and nothing else, stepped a frame at a time.
struct Bench {
    ctx: egui::Context,
    app: App,
    /// What the last frame drew.
    shapes: usize,
    vertices: usize,
}

impl Bench {
    /// The first clip of the last track open in a roll, the harmony heard.
    fn new(mut app: App, showing: Showing, layout: Layout) -> Self {
        app.settings.harmony = showing;
        // The strip that draws the whole song on purpose; `perf.rs` has its cost.
        app.settings.overview = false;
        let t = app.session.document().tracks.last().unwrap();
        let mut sel = Selection::default();
        sel.select_clip(t.id, t.clips[0].id);
        app.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
        app.layout = layout;
        app.view.px_per_beat = 40.0;
        app.roll_view.px_per_beat = 40.0;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut b = Bench {
            ctx,
            app,
            shapes: 0,
            vertices: 0,
        };
        b.settle();
        b
    }

    fn frame(&mut self, events: Vec<Event>) -> Duration {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0))),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let from = clock::now();
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        self.shapes = out.shapes.len();
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let took = from.elapsed();
        self.vertices = prims
            .iter()
            .map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum();
        took
    }

    /// Frames until a long song has been heard.
    fn settle(&mut self) {
        for _ in 0..400 {
            self.frame(Vec::new());
            let on = self.app.settings.harmony != OFF;
            if !on || !self.app.harmony.heard().chords.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..3 {
            self.frame(Vec::new());
        }
    }

    /// The middle of the roll's first note.
    fn note(&self) -> Pos2 {
        let a = &self.app;
        let n = &a.session.document().tracks.last().unwrap().clips[0].notes[0];
        let chords = match a.settings.harmony.lane {
            true => applause_studio::chord_lane::CHORDS_H,
            false => 0.0,
        };
        let top =
            61.0 + applause_studio::piano::STRIP_H + applause_studio::piano::RULER_H + chords;
        let x = 16.0 + applause_studio::arrange::HEADER_W + a.roll_time().x_of(n.start) + 6.0;
        let y = top + a.pitch().y_of(n.pitch, a.roll_height()) + a.pitch().key_h * 0.5;
        pos2(x, y)
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn median(mut d: Vec<Duration>) -> Duration {
    d.sort();
    d[d.len() / 2]
}

/// The tune's labels, as the roll is handed them.
fn labels(b: &mut Bench) -> std::sync::Arc<applause_edit::harmony::Labels> {
    let doc = b.app.session.document().clone();
    b.app
        .harmony
        .labels(&doc, doc.tracks.last().unwrap().id)
        .clone()
}

#[test]
fn the_song_is_not_read_while_a_note_is_held() {
    let mut b = Bench::new(song(4, 8), ON, Layout::Piano);
    let (was, revision) = (b.app.harmony.changes(), b.app.session.revision());
    let at = b.note();
    b.frame(vec![Event::PointerMoved(at)]);
    b.frame(vec![button(at, true)]);
    // Some gestures write as they go (a velocity does), and then the hand stays
    // still with the button down.
    let t = b.app.session.document().tracks.last().unwrap();
    let (track, clip, note) = (t.id, t.clips[0].id, t.clips[0].notes[1].id);
    b.app
        .session
        .edit(NoteCommand::Remove { track, clip, note });
    for i in 0..20 {
        let to = at + vec2(8.0 + (i / 4) as f32, 12.0);
        b.frame(vec![Event::PointerMoved(to)]);
        assert_eq!(b.app.harmony.changes(), was, "read on frame {i} of a drag");
    }
    b.frame(vec![button(at + vec2(40.0, 12.0), false)]);
    b.settle();
    assert!(b.app.session.revision() > revision, "the note never moved");
    assert_eq!(b.app.harmony.changes(), was + 1, "and once, when it landed");
}

#[test]
fn a_fader_makes_no_label_again() {
    // A control surface moves a fader an edit a frame. No note has moved, so
    // what each one is has not changed, however many there are.
    let mut b = Bench::new(song(4, 8), ON, Layout::Piano);
    let (was, heard) = (labels(&mut b), b.app.harmony.heard());
    let id = b.app.session.document().tracks[0].id;
    for i in 0..10 {
        let db = -(i as f32);
        b.app.session.edit(TrackCommand::SetGain { id, db });
        b.frame(Vec::new());
    }
    b.settle();
    assert!(std::sync::Arc::ptr_eq(&was, &labels(&mut b)));
    assert!(std::sync::Arc::ptr_eq(&heard, &b.app.harmony.heard()));
}

#[test]
fn with_none_of_it_shown_the_song_is_not_read() {
    let mut b = Bench::new(song(4, 8), OFF, Layout::Split);
    assert_eq!(b.app.harmony.changes(), 0);
    // And what is shown is heard as soon as it is.
    b.app.settings.harmony.lane = true;
    b.settle();
    assert_eq!(b.app.harmony.changes(), 1);
    assert!(!b.app.harmony.heard().chords.is_empty());
}

#[test]
fn the_geometry_is_the_windows_and_not_the_songs() {
    // Vertices and not only shapes: the roll's rows are one mesh, so a chord
    // off screen would be drawn without a shape to show for it.
    for layout in [Layout::Piano, Layout::Split] {
        let short = Bench::new(song(4, 64), ON, layout);
        let long = Bench::new(song(4, 320), ON, layout);
        assert_eq!(
            (short.shapes, short.vertices),
            (long.shapes, long.vertices),
            "{layout:?}"
        );
    }
}

#[test]
fn a_whole_song_on_one_screen_is_not_a_block_for_every_chord() {
    // Four hundred chords in fourteen hundred points: too narrow to read, so
    // the lane says where there are chords, and the rows show the key.
    let cost = |showing: Showing| {
        let mut b = Bench::new(song(4, 400), showing, Layout::Piano);
        b.app.view.px_per_beat = 0.85;
        b.app.roll_view.px_per_beat = 0.85;
        b.frame(Vec::new());
        b.frame(Vec::new());
        b.vertices
    };
    let (on, off) = (cost(ON), cost(OFF));
    assert!(on < off + 2000, "{on} vertices with it, {off} without");
}

#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn what_it_costs() {
    for (name, tracks, bars) in [("song 12x4min", 12, 120), ("huge 50x10min", 50, 300)] {
        for (which, showing) in [("off", OFF), ("on ", ON)] {
            let mut b = Bench::new(song(tracks, bars), showing, Layout::Split);
            let rest = median((0..30).map(|_| b.frame(Vec::new())).collect());
            let (shapes, vertices) = (b.shapes, b.vertices);
            println!(
                "{name} {which} split at rest: {rest:?}, {shapes} shapes, {vertices} vertices"
            );

            let mut b = Bench::new(song(tracks, bars), showing, Layout::Piano);
            let rest = median((0..30).map(|_| b.frame(Vec::new())).collect());
            let (shapes, vertices) = (b.shapes, b.vertices);
            println!(
                "{name} {which} roll at rest:  {rest:?}, {shapes} shapes, {vertices} vertices"
            );

            let at = b.note();
            b.frame(vec![Event::PointerMoved(at)]);
            b.frame(vec![button(at, true)]);
            let drag = median(
                (0..30)
                    .map(|i| {
                        let to = at + vec2(8.0 + i as f32, 12.0);
                        b.frame(vec![Event::PointerMoved(to)])
                    })
                    .collect(),
            );
            let was = b.app.session.revision();
            let drop = b.frame(vec![button(at + vec2(40.0, 12.0), false)]);
            assert!(b.app.session.revision() > was, "the note was never held");
            let after: Vec<Duration> = (0..3).map(|_| b.frame(Vec::new())).collect();
            println!(
                "{name} {which} note drag: {drag:?} a frame, dropped {drop:?}, next {after:?}"
            );

            let id: TrackId = b.app.session.document().tracks[0].id;
            let stream = median(
                (0..30)
                    .map(|i| {
                        let db = -(i as f32) * 0.1;
                        b.app.session.edit(TrackCommand::SetGain { id, db });
                        b.frame(Vec::new())
                    })
                    .collect(),
            );
            println!("{name} {which} a fader moving by itself: {stream:?} a frame");
        }
    }
}
