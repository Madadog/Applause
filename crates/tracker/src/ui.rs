//! ratatui rendering: status bar, the scrolling pattern grid (note channels +
//! an audio-clip lane), and a key-help footer. Also records the grid geometry
//! into `app.geom` so mouse clicks can hit-test cells.
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::{App, Geom, Picker};
use crate::pattern::{effect_str, note_str, N_CHANNELS, N_ROWS, SUBCOLS};

const BLOCKS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

pub fn render(
    f: &mut Frame,
    app: &App,
    play_row: usize,
    playing: bool,
    audio_rows: u64,
    recording: bool,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(3),
        ])
        .split(f.area());

    let rec = if recording {
        "REC"
    } else if app.armed {
        "ARM"
    } else {
        "---"
    };
    let status = format!(
        " APPLAUSE   BPM {:.0}   speed {}   oct {}   [{}]   row {:02}   audio:{}",
        app.bpm,
        app.speed,
        app.octave,
        if playing { "PLAYING" } else { "STOPPED" },
        play_row,
        rec,
    );
    f.render_widget(
        Paragraph::new(status).block(Block::default().borders(Borders::ALL).title("status")),
        chunks[0],
    );

    // --- grid ---
    let area = chunks[1];
    let window = (area.height as usize).saturating_sub(2).max(1);
    let anchor = if playing { play_row } else { app.cursor_row };
    let mut start = anchor.saturating_sub(window / 2);
    if start + window > N_ROWS {
        start = N_ROWS.saturating_sub(window);
    }

    // record geometry for mouse hit-testing: rownum is 3 wide, each channel 10.
    app.geom.set(Geom {
        grid_y: area.y,
        grid_h: area.height,
        view_start: start,
        chan0_x: area.x + 1 + 3 + 1,
        chan_w: 10,
    });

    let cur_chan = app.cursor_col / SUBCOLS;
    let cur_sub = app.cursor_col % SUBCOLS;

    let mut lines: Vec<Line> = Vec::with_capacity(window);
    for r in start..(start + window).min(N_ROWS) {
        let mut spans = vec![Span::styled(
            format!("{r:02} "),
            Style::default().fg(Color::DarkGray),
        )];
        for ch in 0..N_CHANNELS {
            spans.push(Span::raw("|"));
            let cell = app.pattern[r][ch];
            let on_cell = r == app.cursor_row && ch == cur_chan;
            spans.push(Span::styled(
                format!(" {} ", note_str(cell.note)),
                cell_style(on_cell && cur_sub == 0),
            ));
            spans.push(Span::styled(
                format!("{} ", effect_str(cell.effect)),
                cell_style(on_cell && cur_sub != 0),
            ));
        }
        // The audio-clip lane: presence, not a waveform (see `seq::audio_rows`).
        spans.push(Span::raw("‖"));
        let has_clip = (audio_rows >> r) & 1 == 1;
        let bar = if has_clip { "▄" } else { " " };
        let rec_here = recording && playing && r == play_row;
        spans.push(Span::styled(
            format!("  {bar}  "),
            audio_style(has_clip, rec_here),
        ));

        let mut line = Line::from(spans);
        if playing && r == play_row {
            line.style = Style::default().bg(Color::Rgb(30, 50, 90));
        }
        lines.push(line);
    }

    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .title("pattern 00   |notes|  ‖audio‖"),
        ),
        area,
    );

    let help = " space play  R rec-arm  S save  L load  D device  u/U undo/redo  mouse move  [ ] oct  - = bpm  esc quit";
    f.render_widget(
        Paragraph::new(help).block(Block::default().borders(Borders::ALL).title("keys")),
        chunks[2],
    );

    if let Some(picker) = &app.picker {
        render_picker(f, picker);
    }
}

fn render_picker(f: &mut Frame, p: &Picker) {
    let height = (p.devices.len() as u16 + 4).clamp(5, 20);
    let area = centered_rect(60, height, f.area());
    f.render_widget(Clear, area);

    let mut lines: Vec<Line> = Vec::new();
    if p.devices.is_empty() {
        lines.push(Line::raw("  (no input devices found)"));
    }
    for (i, (name, ch)) in p.devices.iter().enumerate() {
        let selected = i == p.dev_idx;
        let marker = if selected { "▶ " } else { "  " };
        let style = if selected {
            Style::default().fg(Color::Black).bg(Color::Cyan)
        } else {
            Style::default().fg(Color::White)
        };
        lines.push(Line::styled(format!("{marker}{name}  ({ch} ch)"), style));
    }
    let maxch = p
        .devices
        .get(p.dev_idx)
        .map(|(_, c)| *c)
        .unwrap_or(1)
        .max(1);
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        format!(
            "channel {} / {}     ↑↓ device   ←→ channel   enter apply   esc cancel",
            p.channel + 1,
            maxch
        ),
        Style::default().fg(Color::DarkGray),
    ));

    f.render_widget(
        Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title("input device")),
        area,
    );
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn cell_style(cursor: bool) -> Style {
    if cursor {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::White)
    }
}

fn audio_style(has_clip: bool, rec_here: bool) -> Style {
    if rec_here {
        Style::default().fg(Color::White).bg(Color::Red)
    } else if has_clip {
        Style::default().fg(Color::Green)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}
