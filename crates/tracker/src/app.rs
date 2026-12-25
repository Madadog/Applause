//! UI-side **ephemeral** state — everything that is *not* the session.
//!
//! Only client-local edit state lives here: the editable [`Pattern`] grid the
//! user types into (a view of the document's clips and notes, re-derived
//! whenever the document moves under it), the cursor, entry settings (octave,
//! step), the record-arm mirror, the tempo and speed the grid is laid out at,
//! and the last-rendered geometry for mouse hit-testing. None of it is the
//! source of truth for the music — the session's document is.
use std::cell::Cell;

use crate::pattern::{Pattern, N_CHANNELS, SUBCOLS};

/// Input-device picker overlay state.
pub struct Picker {
    pub devices: Vec<(String, u16)>, // (name, channel count)
    pub dev_idx: usize,
    pub channel: usize, // 0-based
}

/// Geometry of the last-rendered pattern grid, so mouse clicks map to cells.
#[derive(Clone, Copy, Default)]
pub struct Geom {
    pub grid_y: u16,       // top border row of the grid block
    pub grid_h: u16,       // height of the grid block
    pub view_start: usize, // first pattern row shown
    pub chan0_x: u16,      // x of channel 0's note column
    pub chan_w: u16,       // width of one channel column
}

pub struct App {
    /// The editable grid — the client-side edit surface, mirrored into the
    /// document's clips and notes on every edit (see [`crate::seq`]).
    pub pattern: Pattern,
    pub cursor_row: usize,
    pub cursor_col: usize, // 0 .. N_CHANNELS * SUBCOLS
    pub octave: i32,
    /// Tempo (BPM) — mirrors the document's for display and entry; an edit
    /// issues `TempoCommand::Set`.
    pub bpm: f32,
    /// Row→beat granularity (classic tracker "speed"); editor-only (not persisted).
    pub speed: u32,
    pub step: usize,
    /// Record-arm mirror: when set, the audio track is armed and the transport
    /// is recording, so a pass captures the input while it plays.
    pub armed: bool,
    pub geom: Cell<Geom>,
    pub picker: Option<Picker>,
}

impl App {
    pub fn new(pattern: Pattern, bpm: f32, speed: u32) -> Self {
        Self {
            pattern,
            cursor_row: 0,
            cursor_col: 0,
            octave: 4,
            bpm,
            speed,
            step: 1,
            armed: false,
            geom: Cell::new(Geom::default()),
            picker: None,
        }
    }

    pub fn cols(&self) -> usize {
        N_CHANNELS * SUBCOLS
    }
}
