//! **What a page of sheet music costs a frame**: at rest, scrolling, playing
//! and while a note is dragged, beside the piano roll on the same notes.
//!
//! The numbers are a benchmark, run by hand:
//! `cargo test -p applause-studio --test sheet_speed -- --ignored --nocapture`.
//! The tests beside it hold what makes them small, counted rather than timed.
//! What the notation itself costs is in `applause-music`'s `notation_speed`.

use applause_studio_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_edit::action::Edit;
use applause_edit::score::name_of;
use applause_edit::Selection;
use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_studio::app::Layout;
use applause_studio::sheet::Spot;
use applause_studio::{theme, App, Intent};
use applause_time::{MusicalTime, PPQN};
use egui::{pos2, vec2, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect};

/// `tracks` tracks of `bars` bars, one clip each: comping, sixteenths and
/// triplets, a bass, and a tune, none of it quite in time.
fn song(tracks: usize, bars: i64) -> App {
    let mut session = Session::new(Config::default());
    session.set_catalogue(applause_session::Catalogue::builtins_only());
    let mut ids = session.ids().clone();
    let mut cmds: Vec<Command> = Vec::new();
    let chords = [[0u8, 4, 7], [9, 12, 16], [5, 9, 12], [7, 11, 14]];
    for t in 0..tracks {
        let (track, clip) = (ids.track(), ids.clip());
        let (name, kind) = (format!("Track {t}"), TrackKind::Midi);
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind,
                name,
            }
            .into(),
        );
        let (start, len) = (MusicalTime::ZERO, MusicalTime(PPQN * 4 * bars));
        cmds.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start,
                len,
            }
            .into(),
        );
        let mut n = 0i64;
        let mut put = |at: i64, len: i64, pitch: u8| {
            n += 1;
            cmds.push(
                NoteCommand::Add {
                    track,
                    clip,
                    note: ids.note(),
                    pitch,
                    start: MusicalTime(at + n * 7919 % 97),
                    len: MusicalTime(len - 60),
                    velocity: 0.8,
                }
                .into(),
            )
        };
        for b in 0..bars {
            let (at, c, e) = (b * PPQN * 4, chords[b as usize % 4], PPQN / 2);
            match t % 4 {
                0 => (0..4).for_each(|i| c.iter().for_each(|p| put(at + i * PPQN, PPQN, 60 + p))),
                1 if b % 3 == 2 => {
                    (0..12).for_each(|i| put(at + i * PPQN / 3, PPQN / 3, 60 + c[i as usize % 3]))
                }
                1 => (0..16).for_each(|i| put(at + i * e / 2, e / 2, 60 + c[i as usize % 3])),
                2 => (0..8).for_each(|i| put(at + i * e, e, 36 + c[0])),
                _ => (0..6).for_each(|i| put(at + i * e, e, 73 + c[i as usize % 3])),
            }
        }
    }
    *session.ids() = ids;
    session.edit_all(cmds);
    let mut app = App::with_session(session);
    app.mixer = false;
    app
}

/// What is on the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Show {
    Roll,
    Sheet,
    Score,
    Pages,
}

struct Bench {
    ctx: egui::Context,
    app: App,
    time: f64,
    shapes: usize,
    vertices: usize,
}

impl Bench {
    /// The second track (the sixteenths) open alone, or the whole score.
    fn new(mut app: App, show: Show) -> Self {
        let t = &app.session.document().tracks[1];
        let mut sel = Selection::default();
        sel.select_clip(t.id, t.clips[0].id);
        app.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
        app.layout = match show {
            Show::Roll | Show::Sheet => Layout::Piano,
            Show::Score | Show::Pages => Layout::Score,
        };
        app.sheet.on = show == Show::Sheet;
        app.sheet.pages = show == Show::Pages;
        app.roll_view.px_per_beat = 40.0;
        app.sheet.view.px_per_beat = 40.0;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut b = Bench {
            ctx,
            app,
            time: 0.0,
            shapes: 0,
            vertices: 0,
        };
        for _ in 0..600 {
            b.frame(Vec::new());
            if !b.app.harmony.heard().chords.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..5 {
            b.frame(Vec::new());
        }
        b
    }

    fn frame(&mut self, events: Vec<Event>) -> Duration {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0))),
            time: Some(self.time),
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

    fn spot(&self) -> &Spot {
        match self.app.layout {
            Layout::Score => &self.app.sheet.score,
            _ => &self.app.sheet.roll,
        }
    }

    /// Where the open clip's first note is.
    fn note(&self) -> Pos2 {
        let a = &self.app;
        let clip = &a.session.document().tracks[1].clips[0];
        let n = &clip.notes[0];
        if a.layout == Layout::Score || a.sheet.on {
            return self.spot().place_of(name_of(clip.id, n.id)).unwrap();
        }
        let top = 61.0
            + applause_studio::piano::STRIP_H
            + applause_studio::piano::RULER_H
            + applause_studio::chord_lane::CHORDS_H;
        let x = 16.0 + applause_studio::arrange::HEADER_W + a.roll_time().x_of(n.start) + 6.0;
        let y = top + a.pitch().y_of(n.pitch, a.roll_height()) + a.pitch().key_h * 0.5;
        pos2(x, y)
    }

    fn scroll(&mut self, by: egui::Vec2) -> Duration {
        self.frame(vec![
            Event::PointerMoved(pos2(900.0, 400.0)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: by,
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ])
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

#[test]
fn a_page_costs_what_is_on_it_and_not_the_song() {
    for show in [Show::Sheet, Show::Score] {
        let short = Bench::new(song(4, 48), show);
        let long = Bench::new(song(4, 240), show);
        assert_eq!(
            (short.shapes, short.vertices),
            (long.shapes, long.vertices),
            "{show:?}"
        );
        assert!(short.spot().heads().count() > 100, "and it is a page");
    }
    // Down a page the lines break the same way, whatever comes after them.
    let heads = |bars| {
        Bench::new(song(4, bars), Show::Pages)
            .spot()
            .heads()
            .count()
    };
    assert_eq!(heads(48), heads(240));
}

#[test]
fn a_frame_in_which_nothing_moved_reads_and_engraves_nothing() {
    for show in [Show::Sheet, Show::Score, Show::Pages] {
        let mut b = Bench::new(song(4, 48), show);
        let was = (b.spot().score.reads, b.spot().plan.inked);
        for _ in 0..5 {
            b.frame(Vec::new());
        }
        assert_eq!((b.spot().score.reads, b.spot().plan.inked), was, "{show:?}");

        // A fader is an edit, and still none of it is written out again.
        let id = b.app.session.document().tracks[0].id;
        b.app.session.edit(TrackCommand::SetGain { id, db: -3.0 });
        b.frame(Vec::new());
        assert_eq!((b.spot().score.reads, b.spot().plan.inked), was, "{show:?}");
    }
}

#[test]
fn a_dragged_note_is_written_out_once_when_it_lands() {
    let mut b = Bench::new(song(4, 48), Show::Score);
    let was = (b.spot().score.reads, b.spot().plan.inked);
    let at = b.note();
    b.frame(vec![Event::PointerMoved(at)]);
    b.frame(vec![button(at, true)]);
    for i in 0..10 {
        b.frame(vec![Event::PointerMoved(at - vec2(0.0, 4.0 + i as f32))]);
    }
    assert_eq!((b.spot().score.reads, b.spot().plan.inked), was);
    let revision = b.app.session.revision();
    b.frame(vec![button(at - vec2(0.0, 14.0), false)]);
    b.frame(Vec::new());
    assert!(b.app.session.revision() > revision, "the note never moved");
    assert_eq!(b.spot().score.reads, was.0 + 1, "one track is read");
    let inked = b.spot().plan.inked - was.1;
    assert!((1..=3).contains(&inked), "{inked} bars");
}

#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn what_it_costs() {
    for (name, tracks, bars) in [("song 12x4min", 12, 120), ("huge 50x10min", 50, 300)] {
        for show in [Show::Roll, Show::Sheet, Show::Score, Show::Pages] {
            let mut b = Bench::new(song(tracks, bars), show);
            let rest = median((0..30).map(|_| b.frame(Vec::new())).collect());
            let drawn = (b.shapes, b.vertices);
            let by = match show {
                Show::Pages => vec2(0.0, -40.0),
                _ => vec2(-40.0, 0.0),
            };
            let scrolls: Vec<Duration> = (0..60).map(|_| b.scroll(by)).collect();
            let worst = *scrolls.iter().max().unwrap();
            let scroll = median(scrolls);

            let mut b = Bench::new(song(tracks, bars), show);
            b.app.follow = true;
            b.app.dispatch(vec![Intent::act("transport.play")]);
            let play = median(
                (0..30)
                    .map(|_| {
                        b.app.session.render(&mut [0.0; 735], &mut [0.0; 735]);
                        b.frame(Vec::new())
                    })
                    .collect(),
            );

            let mut b = Bench::new(song(tracks, bars), show);
            let at = b.note();
            b.frame(vec![Event::PointerMoved(at)]);
            b.frame(vec![button(at, true)]);
            let drag = median(
                (0..30)
                    .map(|i| b.frame(vec![Event::PointerMoved(at - vec2(0.0, 8.0 + i as f32))]))
                    .collect(),
            );
            let was = b.app.session.revision();
            let drop = b.frame(vec![button(at - vec2(0.0, 24.0), false)]);
            assert!(b.app.session.revision() > was, "the note was never held");
            let after = (0..8).map(|_| b.frame(Vec::new())).max().unwrap();
            println!(
                "{name} {show:?}: rest {rest:?} ({} shapes, {} vertices), scroll {scroll:?} \
                 (worst {worst:?}), play {play:?}, drag {drag:?}, dropped {drop:?}, \
                 worst after {after:?}",
                drawn.0, drawn.1
            );
        }
    }
}
