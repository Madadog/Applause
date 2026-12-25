//! **applause-tracker** — a terminal pattern/step sequencer, built on
//! [`applause_session::Session`].
//!
//! Each of the four channels is a MIDI track with a built-in PolySynth; the
//! pattern grid is a MIDI clip per track and a filled step is a note. A
//! dedicated audio track records the input while the transport is recording.
//!
//! # What this frontend is for
//!
//! Making a tracker, and — because it is a client other than the studio —
//! proving that the seam is real. It reaches for `applause-session` and
//! `applause-model` and nothing below them: no engine, no plugin hosting, no
//! device layer. Devices, the audio thread and saving are [`Session`]'s, so no
//! two frontends each assemble a DAW out of the same parts.
//!
//! Flags:
//!
//! ```text
//! tracker                                  run the TUI (default output device)
//! tracker --list-inputs                    list input devices, then exit
//! tracker --input <substr> --channel <n>   initial input device/channel (1-based)
//! tracker --load <project>                 open a saved project
//! ```
//!
//! NOTE: the ratatui TUI cannot be exercised in a non-TTY sandbox; the grid ↔
//! document mapping is headless-tested (see `seq`), but rendering and key
//! handling must be confirmed with `cargo run -p applause-tracker` on a real
//! terminal.
#![allow(dead_code)]

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

mod app;
mod pattern;
mod seq;
mod ui;

use std::path::PathBuf;
use std::time::Duration;

use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton,
    MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;

use applause_model::tempo::TempoCommand;
use applause_model::track::TrackCommand;
use applause_model::TransientCommand;
use applause_session::{Config, DeviceRequest, InputRequest, Session};

use app::{App, Picker};
use pattern::{hex, piano, Cell, Note, Pattern, N_CHANNELS, N_ROWS, SUBCOLS};

const DEFAULT_BPM: f32 = 125.0;
const DEFAULT_SPEED: u32 = 6;

/// The one project slot the prototype has — no chooser yet, which is enough to
/// exercise save and load by ear.
fn project_path() -> PathBuf {
    PathBuf::from("applause-tracker-project.applause")
}

fn demo_pattern() -> Pattern {
    let mut p = pattern::empty_pattern();
    for r in (0..N_ROWS).step_by(16) {
        p[r][0].note = Note::On(60);
    }
    for r in (0..N_ROWS).step_by(32) {
        p[r][2].note = Note::On(72);
    }
    let bass = [36, 36, 43, 43, 41, 41, 38, 38];
    for (i, &n) in bass.iter().enumerate() {
        p[i * 8][1].note = Note::On(n);
    }
    p
}

fn main() -> anyhow::Result<()> {
    // Before anything else: this may be a process started to scan for plugins,
    // or to hold one.
    applause_session::scan_worker_hook();

    let args: Vec<String> = std::env::args().collect();

    let mut input = InputRequest::default();
    let mut channel = 0usize;
    let mut load_path: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list-inputs" => return list_inputs(),
            "--input" => {
                i += 1;
                input.device = args.get(i).cloned();
            }
            "--channel" => {
                i += 1;
                if let Some(n) = args.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    channel = n.saturating_sub(1);
                }
            }
            "--load" => {
                i += 1;
                load_path = args.get(i).cloned();
            }
            _ => {}
        }
        i += 1;
    }

    run_tui(input, channel, load_path)?;
    applause_session::leave(0)
}

fn list_inputs() -> anyhow::Result<()> {
    println!("input devices:");
    for (i, (name, channels)) in applause_session::input_devices().into_iter().enumerate() {
        println!("  [{i}] {name}  ({channels} ch)");
    }
    println!("pick with: --input <name-substring> --channel <n>  (1-based), or press D in the TUI");
    Ok(())
}

/// Where an opened archive is unpacked. It must outlive the session, because the
/// document's audio paths point into it.
fn work_dir() -> PathBuf {
    std::env::temp_dir().join(format!("applause-tracker-{}", std::process::id()))
}

fn run_tui(input: InputRequest, channel: usize, load_path: Option<String>) -> anyhow::Result<()> {
    let mut session = Session::new(Config::default());
    // An application on this machine: its recordings go in the user's cache.
    session.adopt_machine();
    let mut app = App::new(demo_pattern(), DEFAULT_BPM, DEFAULT_SPEED);

    // The device is opened before the project is seeded, so the seed compiles
    // once at the rate the stream will really run — a plugin prepared at 48 k
    // and played at 96 k is in tune with nothing.
    let request = DeviceRequest {
        input: Some(InputRequest {
            channels: Some(channel + 1),
            ..input
        }),
        ..DeviceRequest::default()
    };
    match session.open_device(request) {
        Ok(device) => {
            // Capture the chosen channel; `channels` above sized the engine's
            // input for it. A device that offers fewer falls back to the first.
            let take = (channel as u32).min(device.input_channels.saturating_sub(1) as u32);
            session.set_inputs(vec![take]);
        }
        Err(e) => eprintln!("audio disabled: {e}"),
    }

    match load_path.as_deref() {
        Some(path) => match session.open(std::path::Path::new(path), &work_dir()) {
            Ok(_) => sync_grid(&mut app, &session),
            Err(e) => {
                eprintln!("failed to load {path}: {e}; starting from the demo");
                seed_from_grid(&mut session, &app);
            }
        },
        None => seed_from_grid(&mut session, &app),
    }

    let mut terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let res = run_ui(&mut terminal, &mut app, &mut session);
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    let _ = std::fs::remove_dir_all(work_dir());
    res
}

/// Build the document from the current grid, as one undo step.
fn seed_from_grid(session: &mut Session, app: &App) {
    session.edit_all(seq::setup_commands(&app.pattern, app.bpm, app.speed));
}

/// Re-derive the editing surface from the document — after a load, an undo, or
/// anything else that moved the music out from under the grid.
fn sync_grid(app: &mut App, session: &Session) {
    app.bpm = session.document().tempo.bpm_at(0.0) as f32;
    app.pattern = seq::document_to_pattern(session.document(), app.speed);
}

/// What the UI needs from the running engine each frame.
struct ReadBack {
    play_row: usize,
    playing: bool,
    recording: bool,
    audio_rows: u64,
}

fn read_back(session: &Session, app: &App) -> ReadBack {
    let transient = session.transient();
    ReadBack {
        play_row: match transient.playing {
            true => seq::time_to_row(transient.playhead, app.speed),
            false => app.cursor_row,
        },
        playing: transient.playing,
        recording: transient.recording,
        audio_rows: seq::audio_rows(session.document(), app.speed),
    }
}

fn run_ui(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    session: &mut Session,
) -> anyhow::Result<()> {
    loop {
        // One call, once a frame: follow the playhead the audio thread is
        // actually at, retry anything the engine refused, and put finished takes
        // on the timeline. A take that lands here changes the document, which is
        // where the audio lane is read from.
        if !session.poll().is_empty() {
            app.pattern = seq::document_to_pattern(session.document(), app.speed);
        }
        let rb = read_back(session, app);
        terminal
            .draw(|f| ui::render(f, app, rb.play_row, rb.playing, rb.audio_rows, rb.recording))?;

        if event::poll(Duration::from_millis(33))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if handle_key(key.code, app, session) {
                        break;
                    }
                }
                Event::Mouse(me) => handle_mouse(me, app),
                _ => {}
            }
        }
    }
    Ok(())
}

fn handle_mouse(me: MouseEvent, app: &mut App) {
    match me.kind {
        MouseEventKind::ScrollDown => app.cursor_row = (app.cursor_row + 1) % N_ROWS,
        MouseEventKind::ScrollUp => app.cursor_row = (app.cursor_row + N_ROWS - 1) % N_ROWS,
        MouseEventKind::Down(MouseButton::Left) => {
            let g = app.geom.get();
            if me.row > g.grid_y && me.row + 1 < g.grid_y + g.grid_h {
                let actual = g.view_start + (me.row - g.grid_y - 1) as usize;
                if actual < N_ROWS {
                    app.cursor_row = actual;
                }
                if me.column >= g.chan0_x && g.chan_w > 0 {
                    let ch = ((me.column - g.chan0_x) / g.chan_w) as usize;
                    if ch < N_CHANNELS {
                        app.cursor_col = ch * SUBCOLS;
                    }
                }
            }
        }
        _ => {}
    }
}

/// Returns `true` to quit.
fn handle_key(code: KeyCode, app: &mut App, session: &mut Session) -> bool {
    if app.picker.is_some() {
        handle_picker_key(code, app, session);
        return false;
    }

    let cols = app.cols();
    match code {
        KeyCode::Esc => return true,
        KeyCode::Char(' ') => toggle_play(app, session),
        KeyCode::Char('R') => {
            app.armed = !app.armed;
            // Arming is the *track's* (an edit, and undoable); whether a pass is
            // being recorded at all is the transport's. Both, because pressing
            // record on a tracker means both.
            session.edit(TrackCommand::SetArm {
                id: seq::audio_track_id(),
                arm: app.armed,
            });
            session.transport(TransientCommand::SetRecording {
                recording: app.armed,
            });
        }
        KeyCode::Char('S') => {
            if let Err(e) = session.save(&project_path()) {
                eprintln!("save failed: {e}");
            }
        }
        KeyCode::Char('L') => {
            if let Err(e) = session.open(&project_path(), &work_dir()) {
                eprintln!("load failed: {e}");
            } else {
                sync_grid(app, session);
            }
        }
        KeyCode::Char('u') => {
            session.undo();
            sync_grid(app, session);
        }
        KeyCode::Char('U') => {
            session.redo();
            sync_grid(app, session);
        }
        KeyCode::Char('D') => {
            app.picker = Some(Picker {
                devices: applause_session::input_devices(),
                dev_idx: 0,
                channel: 0,
            });
        }
        KeyCode::Up => app.cursor_row = (app.cursor_row + N_ROWS - 1) % N_ROWS,
        KeyCode::Down => app.cursor_row = (app.cursor_row + 1) % N_ROWS,
        KeyCode::Left => app.cursor_col = (app.cursor_col + cols - 1) % cols,
        KeyCode::Right => app.cursor_col = (app.cursor_col + 1) % cols,
        KeyCode::Tab => app.cursor_col = ((app.cursor_col / SUBCOLS + 1) % N_CHANNELS) * SUBCOLS,
        KeyCode::Char('[') => app.octave = (app.octave - 1).clamp(0, 8),
        KeyCode::Char(']') => app.octave = (app.octave + 1).clamp(0, 8),
        KeyCode::Char('-') => {
            app.bpm = (app.bpm - 5.0).max(20.0);
            session.edit(TempoCommand::Set {
                bpm: app.bpm as f64,
            });
        }
        KeyCode::Char('=') | KeyCode::Char('+') => {
            app.bpm = (app.bpm + 5.0).min(400.0);
            session.edit(TempoCommand::Set {
                bpm: app.bpm as f64,
            });
        }
        KeyCode::Delete | KeyCode::Backspace | KeyCode::Char('.') => {
            let (row, chan) = (app.cursor_row, app.cursor_col / SUBCOLS);
            app.pattern[row][chan] = Cell::default();
            rebuild_channel(app, session, chan);
        }
        KeyCode::Char(c) => handle_char(c, app, session),
        _ => {}
    }
    false
}

/// Toggle transport: locate to the cursor row and play, or stop.
fn toggle_play(app: &App, session: &mut Session) {
    if session.transient().playing {
        session.transport(TransientCommand::Stop);
    } else {
        session.transport(TransientCommand::Locate {
            at: seq::row_to_time(app.cursor_row, app.speed),
        });
        session.transport(TransientCommand::Play);
    }
}

/// A character key in the grid: note entry in sub-column 0, hex effect entry in
/// the effect sub-columns. On a change, rebuild the edited channel's clip and
/// advance the cursor (note entry only).
fn handle_char(c: char, app: &mut App, session: &mut Session) {
    let chan = app.cursor_col / SUBCOLS;
    let sub = app.cursor_col % SUBCOLS;
    let row = app.cursor_row;
    let mut cell = app.pattern[row][chan];
    let mut changed = false;

    if sub == 0 {
        if c == '`' {
            cell.note = Note::Off;
            changed = true;
        } else if let Some((semi, shift)) = piano(c) {
            let midi = ((app.octave + shift + 1) * 12 + semi).clamp(0, 127) as u8;
            cell.note = Note::On(midi);
            changed = true;
        }
    } else if let Some(h) = hex(c) {
        match sub {
            1 => cell.effect.cmd = h,
            2 => cell.effect.param = (cell.effect.param & 0x0F) | (h << 4),
            _ => cell.effect.param = (cell.effect.param & 0xF0) | h,
        }
        changed = true;
    }

    if changed {
        app.pattern[row][chan] = cell;
        rebuild_channel(app, session, chan);
        if sub == 0 {
            app.cursor_row = (app.cursor_row + app.step) % N_ROWS;
        }
    }
}

/// Re-derive channel `chan`'s clip from the grid and apply it as one undo step.
fn rebuild_channel(app: &App, session: &mut Session, chan: usize) {
    session.edit_all(seq::channel_clip_commands(&app.pattern, chan, app.speed));
}

fn handle_picker_key(code: KeyCode, app: &mut App, session: &mut Session) {
    match code {
        KeyCode::Esc => app.picker = None,
        KeyCode::Up => {
            if let Some(p) = app.picker.as_mut() {
                p.dev_idx = p.dev_idx.saturating_sub(1);
                p.channel = 0;
            }
        }
        KeyCode::Down => {
            if let Some(p) = app.picker.as_mut() {
                if p.dev_idx + 1 < p.devices.len() {
                    p.dev_idx += 1;
                    p.channel = 0;
                }
            }
        }
        KeyCode::Left => {
            if let Some(p) = app.picker.as_mut() {
                p.channel = p.channel.saturating_sub(1);
            }
        }
        KeyCode::Right => {
            if let Some(p) = app.picker.as_mut() {
                let maxch = p
                    .devices
                    .get(p.dev_idx)
                    .map(|(_, c)| *c as usize)
                    .unwrap_or(1);
                if p.channel + 1 < maxch {
                    p.channel += 1;
                }
            }
        }
        KeyCode::Enter => {
            if let Some(picker) = app.picker.take() {
                if let Some((name, _)) = picker.devices.get(picker.dev_idx) {
                    switch_input(session, name, picker.channel);
                }
            }
        }
        _ => {}
    }
}

/// Reopen the device with a different input, keeping the output as it was.
/// One session call: the stream, its rings and the audio thread are the
/// session's business.
fn switch_input(session: &mut Session, device: &str, channel: usize) {
    let request = DeviceRequest {
        input: Some(InputRequest {
            device: Some(device.to_string()),
            channels: Some(channel + 1),
        }),
        ..session.device_request().clone()
    };
    match session.open_device(request) {
        Ok(device) => {
            let take = (channel as u32).min(device.input_channels.saturating_sub(1) as u32);
            session.set_inputs(vec![take]);
        }
        Err(e) => eprintln!("input switch failed: {e}"),
    }
}
