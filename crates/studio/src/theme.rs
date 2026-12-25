//! **The colours**, in one place and named for what they mean — plus
//! [`elide`], how every surface cuts a name to fit.
//!
//! Every surface asks for `theme::clip_midi()` rather than inventing a shade,
//! so a track body and its automation lane cannot drift apart — and so a
//! [`Theme`] can change all of them at once.
//!
//! # Three palettes, one set of names
//!
//! A [`Palette`] is every colour the app draws with, by meaning. [`Theme`]
//! picks one: the original dark scheme, a light one for a bright room, and a
//! deeper navy one. Each accessor (`theme::text()`, `theme::row()`, …) reads
//! the palette of the theme in force.
//!
//! **The theme in force is per thread.** The app draws on one thread, so that
//! is the app's theme; and the tests draw on many at once, each its own app,
//! where a process-wide switch would let one test's light theme leak into
//! another's snapshot. A new thread starts on [`Theme::Dark`], which is what
//! every snapshot is taken in unless it asks otherwise.
//!
//! Choose a colour against the *lightest* background it will be drawn on, not
//! the darkest — and in the light palette, against the darkest.

use std::cell::Cell;

use applause_model::track::Colour;
use egui::Color32;
use serde::{Deserialize, Serialize};

/// Which palette the app is drawn in. Saved with this machine's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// The scheme Applause has always had.
    #[default]
    Dark,
    /// Dark text on pale grey, for a bright room or a projector.
    Light,
    /// Deeper and bluer than Dark, with brighter text and accents.
    Midnight,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Dark, Theme::Light, Theme::Midnight];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
            Theme::Midnight => "Midnight",
        }
    }

    pub fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
            Theme::Midnight => &MIDNIGHT,
        }
    }

    /// Whether egui's own widgets should be drawn from its dark visuals.
    fn is_dark(self) -> bool {
        !matches!(self, Theme::Light)
    }
}

thread_local! {
    static CURRENT: Cell<Theme> = const { Cell::new(Theme::Dark) };
}

/// The theme this thread is drawing in.
pub fn current() -> Theme {
    CURRENT.with(Cell::get)
}

/// The palette this thread is drawing in.
pub fn palette() -> &'static Palette {
    current().palette()
}

/// Draw in `theme` from now on: this thread's colours, and egui's own visuals
/// on `ctx`, so the widgets and the painted surfaces change together.
pub fn set(ctx: &egui::Context, theme: Theme) {
    CURRENT.with(|c| c.set(theme));
    style_both(ctx, visuals(theme));
}

/// Declares [`Palette`], one field per colour, and an accessor of the same
/// name that reads it from the theme in force.
macro_rules! colours {
    ($( $(#[$doc:meta])* $name:ident ),+ $(,)?) => {
        /// Every colour the app draws with, named for what it means.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Palette {
            $( $(#[$doc])* pub $name: Color32, )+
        }

        $(
            $(#[$doc])*
            #[inline]
            pub fn $name() -> Color32 {
                palette().$name
            }
        )+
    };
}

colours! {
    // -- chrome ---------------------------------------------------------------

    /// Behind the arrangement, where no track is.
    void,
    /// A track row's background.
    row,
    /// Every other track row, so fifty of them can be counted by eye.
    row_alt,
    /// The row of the track holding the selection.
    row_focus,

    /// Beat lines.
    grid,
    /// The snap grid's subdivisions — where a drag will actually land.
    ///
    /// Between [`roll_white`] and [`grid`]: visible on the piano roll, and
    /// subordinate to the beat lines it sits between.
    grid_sub,
    /// Bar lines — brighter, because the bar is the unit people count in.
    grid_bar,

    text,
    text_dim,

    // -- the timeline ---------------------------------------------------------

    clip_midi,
    clip_audio,
    /// A muted clip, of either kind.
    clip_muted,
    /// The waveform inside an audio clip: the clip's own colour, lightened. Not
    /// white — a waveform is *part of* its clip, and a high-contrast one reads as a
    /// separate object sitting on top of it.
    wave,

    /// The controls drawn *on* an audio clip: its fade curves, their handles and
    /// its gain slider.
    ///
    /// One colour for the three, because they are one family — the clip's mix —
    /// and a warm off-white rather than [`selected`], which they would otherwise be
    /// confused with on a clip that is both.
    clip_mix,
    /// Every clip's edge: dark, so clips end to end — or a clip on a row of its
    /// own colour — read as separate things.
    clip_edge,
    /// The outline a selected clip gets. Deliberately not a fill change: selection
    /// must survive on top of mute, and two fills cannot.
    selected,
    /// Note rectangles inside a MIDI clip body.
    note,

    playhead,

    // -- the piano roll -------------------------------------------------------

    /// A white key in the gutter, and the row it belongs to in the canvas.
    key_white,
    key_black,
    /// The canvas rows behind the notes. Much closer together than the keys — the
    /// gutter is a picture of a keyboard, the rows only need to be countable.
    roll_white,
    roll_black,
    /// A scale's root, in the roll: a row to find the key by.
    roll_root,
    /// A selected note. A fill rather than an outline, because a note three points
    /// wide has no room for a two-point border.
    note_selected,
    /// A note in the piano roll. The same as [`note`] where the rows are
    /// dark; on pale rows a pale note would vanish, so the light palette's is
    /// a deeper blue.
    roll_note,
    /// The edge and the name drawn on a note in the roll — dark, so two notes
    /// end to end read as two and the name reads on either fill.
    note_ink,
    /// Velocity stalks in the lane under the roll.
    velocity,
    /// Over the parts of the timeline the edited clip does not cover.
    outside,
    loop_region,
    /// The loop's own bar along the bottom of the ruler, and its two brackets.
    /// Opaque where [`loop_region`] is a wash: this is the thing you aim at, and a
    /// target you can see through reads as a tint rather than a control.
    loop_bar,
    marker,
    /// An input trim's bar, warm where the pan's is cool, so the two bars on a
    /// strip are not read for each other.
    trim,
    /// A send's level bar.
    send,
    /// A tempo or meter change, on the tempo lane.
    tempo,
    /// A stretch of the song in one key, on the chord lane.
    key_band,
    /// A chord, on the chord lane. Quiet, because there is one in every bar:
    /// the lane is read, not watched.
    chord_block,
    /// In the roll, the rows of the notes in the chord sounding there.
    roll_chord,
    /// The mark on a note outside the key.
    accidental,

    // -- automation lanes -----------------------------------------------------

    /// A lane's band. Darker than a track row, because a lane is a detail of the
    /// track above it and should not compete with it for the eye.
    lane,
    /// A lane belonging to the selected track.
    lane_focus,
    /// The resting value, where no automation clip covers.
    lane_rest,
    /// The window an automation clip covers — the lane really is different there,
    /// and the fill is what says so.
    lane_clip,
    lane_curve,
    lane_point,
    /// A lane armed to record but not recording yet.
    mode_armed,

    // -- strips ---------------------------------------------------------------

    mute_on,
    solo_on,
    arm_on,
    meter,
    /// Above −6 dBFS, where a mix engineer starts caring.
    meter_hot,
    meter_clip,
    meter_input,

    // -- the processor box ----------------------------------------------------

    /// An empty insert slot: the box's own background.
    slot,
    /// A slot with an effect in it.
    slot_fx,
    /// A slot with the track's instrument in it — a different colour because it is
    /// a different *kind* of thing, not a first effect: it sounds the notes, and
    /// nothing can be inserted above it.
    slot_instrument,
    /// A bypassed slot. Like a muted clip: the shape stays, the colour goes.
    slot_bypass,
    /// A plugin the project names that this build could not load.
    slot_missing,
    /// Where a dragged insert would land.
    slot_drop,
}

/// The scheme Applause has always had.
pub const DARK: Palette = Palette {
    void: Color32::from_rgb(0x16, 0x17, 0x1a),
    row: Color32::from_rgb(0x1e, 0x1f, 0x24),
    row_alt: Color32::from_rgb(0x22, 0x23, 0x29),
    row_focus: Color32::from_rgb(0x2a, 0x2c, 0x36),
    grid: Color32::from_rgb(0x2c, 0x2e, 0x35),
    grid_sub: Color32::from_rgb(0x29, 0x2b, 0x32),
    grid_bar: Color32::from_rgb(0x3d, 0x40, 0x4a),
    text: Color32::from_rgb(0xd8, 0xda, 0xe0),
    text_dim: Color32::from_rgb(0x8a, 0x8d, 0x98),
    clip_midi: Color32::from_rgb(0x3f, 0x6d, 0xa8),
    clip_audio: Color32::from_rgb(0x3f, 0x8f, 0x76),
    clip_muted: Color32::from_rgb(0x44, 0x47, 0x4e),
    wave: Color32::from_rgb(0xa8, 0xe0, 0xcc),
    clip_mix: Color32::from_rgb(0xf2, 0xee, 0xd8),
    clip_edge: Color32::from_rgba_premultiplied(0x0a, 0x0b, 0x0e, 0xb0),
    selected: Color32::from_rgb(0xf0, 0xc1, 0x54),
    note: Color32::from_rgb(0xbd, 0xd6, 0xf2),
    playhead: Color32::from_rgb(0xe8, 0x5d, 0x5d),
    key_white: Color32::from_rgb(0xcf, 0xd2, 0xd8),
    key_black: Color32::from_rgb(0x30, 0x33, 0x3a),
    roll_white: Color32::from_rgb(0x23, 0x25, 0x2b),
    roll_black: Color32::from_rgb(0x1b, 0x1d, 0x22),
    roll_root: Color32::from_rgb(0x34, 0x2c, 0x3a),
    note_selected: Color32::from_rgb(0xf0, 0xc1, 0x54),
    roll_note: Color32::from_rgb(0xbd, 0xd6, 0xf2),
    note_ink: Color32::from_rgb(0x16, 0x17, 0x1a),
    velocity: Color32::from_rgb(0x6f, 0x9d, 0xd0),
    outside: Color32::from_rgba_premultiplied(0x08, 0x08, 0x0a, 0x90),
    loop_region: Color32::from_rgba_premultiplied(0x1a, 0x30, 0x22, 0x30),
    loop_bar: Color32::from_rgb(0x4c, 0x9e, 0x6b),
    marker: Color32::from_rgb(0xc8, 0x9b, 0x3c),
    trim: Color32::from_rgb(0xb0, 0x8c, 0x4c),
    send: Color32::from_rgb(0x46, 0x6a, 0x8a),
    tempo: Color32::from_rgb(0x9a, 0x8c, 0xd8),
    key_band: Color32::from_rgb(0x25, 0x2a, 0x33),
    chord_block: Color32::from_rgb(0x34, 0x3d, 0x49),
    roll_chord: Color32::from_rgb(0x2b, 0x33, 0x3d),
    accidental: Color32::from_rgb(0xb4, 0x4a, 0x2c),
    lane: Color32::from_rgb(0x1a, 0x1b, 0x20),
    lane_focus: Color32::from_rgb(0x23, 0x25, 0x2d),
    lane_rest: Color32::from_rgb(0x39, 0x3c, 0x45),
    lane_clip: Color32::from_rgb(0x28, 0x30, 0x3c),
    lane_curve: Color32::from_rgb(0x7f, 0xb2, 0xe0),
    lane_point: Color32::from_rgb(0xc4, 0xdc, 0xf4),
    mode_armed: Color32::from_rgb(0xc8, 0x8a, 0x2c),
    mute_on: Color32::from_rgb(0xc8, 0x8a, 0x2c),
    solo_on: Color32::from_rgb(0x4c, 0xa8, 0x62),
    arm_on: Color32::from_rgb(0xcc, 0x44, 0x44),
    meter: Color32::from_rgb(0x5e, 0xc0, 0x86),
    meter_hot: Color32::from_rgb(0xd6, 0xb0, 0x44),
    meter_clip: Color32::from_rgb(0xe0, 0x50, 0x50),
    meter_input: Color32::from_rgb(0x5a, 0xa8, 0xe6),
    slot: Color32::from_rgb(0x18, 0x19, 0x1d),
    slot_fx: Color32::from_rgb(0x2e, 0x3a, 0x44),
    slot_instrument: Color32::from_rgb(0x3a, 0x33, 0x4c),
    slot_bypass: Color32::from_rgb(0x27, 0x28, 0x2d),
    slot_missing: Color32::from_rgb(0x4a, 0x2a, 0x2a),
    slot_drop: Color32::from_rgb(0x7f, 0xb2, 0xe0),
};

/// Dark text on pale grey. The clips keep their colours, a shade deeper so
/// they stand off the rows; the selection is amber rather than yellow, which
/// would vanish on white.
pub const LIGHT: Palette = Palette {
    void: Color32::from_rgb(0xcb, 0xce, 0xd5),
    row: Color32::from_rgb(0xee, 0xef, 0xf2),
    row_alt: Color32::from_rgb(0xe5, 0xe7, 0xec),
    row_focus: Color32::from_rgb(0xd8, 0xdf, 0xee),
    grid: Color32::from_rgb(0xcf, 0xd2, 0xda),
    grid_sub: Color32::from_rgb(0xdc, 0xdf, 0xe5),
    grid_bar: Color32::from_rgb(0xa6, 0xab, 0xb7),
    text: Color32::from_rgb(0x1d, 0x20, 0x27),
    text_dim: Color32::from_rgb(0x5a, 0x5f, 0x6b),
    clip_midi: Color32::from_rgb(0x4a, 0x7c, 0xc0),
    clip_audio: Color32::from_rgb(0x3b, 0x95, 0x7a),
    clip_muted: Color32::from_rgb(0xaf, 0xb3, 0xbb),
    wave: Color32::from_rgb(0xd6, 0xf2, 0xe8),
    clip_mix: Color32::from_rgb(0xff, 0xfb, 0xea),
    clip_edge: Color32::from_rgba_premultiplied(0x0a, 0x0b, 0x0e, 0x80),
    selected: Color32::from_rgb(0xd9, 0x84, 0x00),
    note: Color32::from_rgb(0xe8, 0xf1, 0xfc),
    playhead: Color32::from_rgb(0xd6, 0x36, 0x36),
    key_white: Color32::from_rgb(0xfb, 0xfb, 0xfc),
    key_black: Color32::from_rgb(0x3a, 0x3d, 0x45),
    roll_white: Color32::from_rgb(0xf3, 0xf4, 0xf7),
    roll_black: Color32::from_rgb(0xe2, 0xe4, 0xea),
    roll_root: Color32::from_rgb(0xe9, 0xdd, 0xf0),
    note_selected: Color32::from_rgb(0xe8, 0x96, 0x10),
    roll_note: Color32::from_rgb(0x6a, 0x9a, 0xd8),
    note_ink: Color32::from_rgb(0x0e, 0x18, 0x2a),
    velocity: Color32::from_rgb(0x3c, 0x70, 0xb4),
    outside: Color32::from_rgba_premultiplied(0x10, 0x11, 0x14, 0x38),
    loop_region: Color32::from_rgba_premultiplied(0x0c, 0x26, 0x14, 0x28),
    loop_bar: Color32::from_rgb(0x3a, 0x96, 0x5c),
    marker: Color32::from_rgb(0xb3, 0x80, 0x1c),
    trim: Color32::from_rgb(0xa0, 0x76, 0x2c),
    send: Color32::from_rgb(0x3c, 0x6c, 0x98),
    tempo: Color32::from_rgb(0x6c, 0x5c, 0xbe),
    key_band: Color32::from_rgb(0xd9, 0xe0, 0xec),
    chord_block: Color32::from_rgb(0xc3, 0xd0, 0xe3),
    roll_chord: Color32::from_rgb(0xdd, 0xe9, 0xf6),
    accidental: Color32::from_rgb(0xb0, 0x2e, 0x12),
    lane: Color32::from_rgb(0xe7, 0xe9, 0xee),
    lane_focus: Color32::from_rgb(0xdc, 0xe2, 0xef),
    lane_rest: Color32::from_rgb(0xb6, 0xbb, 0xc6),
    lane_clip: Color32::from_rgb(0xd2, 0xdb, 0xea),
    lane_curve: Color32::from_rgb(0x2c, 0x6c, 0xae),
    lane_point: Color32::from_rgb(0x15, 0x46, 0x7c),
    mode_armed: Color32::from_rgb(0xc0, 0x76, 0x10),
    mute_on: Color32::from_rgb(0xd8, 0x90, 0x1c),
    solo_on: Color32::from_rgb(0x3c, 0x9e, 0x56),
    arm_on: Color32::from_rgb(0xcc, 0x38, 0x38),
    meter: Color32::from_rgb(0x30, 0xa6, 0x62),
    meter_hot: Color32::from_rgb(0xcf, 0x9c, 0x1c),
    meter_clip: Color32::from_rgb(0xd8, 0x3c, 0x3c),
    meter_input: Color32::from_rgb(0x2a, 0x7f, 0xc8),
    slot: Color32::from_rgb(0xdf, 0xe1, 0xe7),
    slot_fx: Color32::from_rgb(0xc6, 0xd6, 0xe6),
    slot_instrument: Color32::from_rgb(0xd7, 0xcd, 0xea),
    slot_bypass: Color32::from_rgb(0xd2, 0xd3, 0xd8),
    slot_missing: Color32::from_rgb(0xec, 0xc6, 0xc6),
    slot_drop: Color32::from_rgb(0x2c, 0x6c, 0xae),
};

/// Navy rather than grey, darker behind the tracks, with brighter text and
/// accents: more contrast than Dark, for a dim room.
pub const MIDNIGHT: Palette = Palette {
    void: Color32::from_rgb(0x08, 0x0c, 0x16),
    row: Color32::from_rgb(0x10, 0x18, 0x28),
    row_alt: Color32::from_rgb(0x13, 0x1d, 0x30),
    row_focus: Color32::from_rgb(0x1b, 0x2a, 0x44),
    grid: Color32::from_rgb(0x1c, 0x29, 0x3f),
    grid_sub: Color32::from_rgb(0x17, 0x22, 0x36),
    grid_bar: Color32::from_rgb(0x2d, 0x3e, 0x5c),
    text: Color32::from_rgb(0xe6, 0xed, 0xf8),
    text_dim: Color32::from_rgb(0x8c, 0x9c, 0xb8),
    clip_midi: Color32::from_rgb(0x38, 0x62, 0xba),
    clip_audio: Color32::from_rgb(0x2a, 0x8c, 0x88),
    clip_muted: Color32::from_rgb(0x33, 0x3a, 0x48),
    wave: Color32::from_rgb(0xa2, 0xe6, 0xe2),
    clip_mix: Color32::from_rgb(0xf6, 0xf2, 0xde),
    clip_edge: Color32::from_rgba_premultiplied(0x04, 0x06, 0x0c, 0xc0),
    selected: Color32::from_rgb(0xff, 0xcf, 0x5a),
    note: Color32::from_rgb(0xc8, 0xdc, 0xff),
    playhead: Color32::from_rgb(0xff, 0x6b, 0x6b),
    key_white: Color32::from_rgb(0xd3, 0xdc, 0xed),
    key_black: Color32::from_rgb(0x22, 0x30, 0x4a),
    roll_white: Color32::from_rgb(0x12, 0x1c, 0x2e),
    roll_black: Color32::from_rgb(0x0d, 0x15, 0x24),
    roll_root: Color32::from_rgb(0x26, 0x1f, 0x40),
    note_selected: Color32::from_rgb(0xff, 0xcf, 0x5a),
    roll_note: Color32::from_rgb(0xc8, 0xdc, 0xff),
    note_ink: Color32::from_rgb(0x08, 0x0c, 0x16),
    velocity: Color32::from_rgb(0x6a, 0x9c, 0xf2),
    outside: Color32::from_rgba_premultiplied(0x03, 0x05, 0x0a, 0xa0),
    loop_region: Color32::from_rgba_premultiplied(0x0e, 0x2c, 0x28, 0x30),
    loop_bar: Color32::from_rgb(0x3c, 0xb4, 0x98),
    marker: Color32::from_rgb(0xd8, 0xa8, 0x40),
    trim: Color32::from_rgb(0xc2, 0x96, 0x4a),
    send: Color32::from_rgb(0x4a, 0x7a, 0xae),
    tempo: Color32::from_rgb(0xa6, 0x96, 0xf2),
    key_band: Color32::from_rgb(0x16, 0x22, 0x3a),
    chord_block: Color32::from_rgb(0x24, 0x35, 0x55),
    roll_chord: Color32::from_rgb(0x18, 0x2a, 0x45),
    accidental: Color32::from_rgb(0xc0, 0x4c, 0x30),
    lane: Color32::from_rgb(0x0c, 0x14, 0x22),
    lane_focus: Color32::from_rgb(0x14, 0x20, 0x38),
    lane_rest: Color32::from_rgb(0x2a, 0x3a, 0x56),
    lane_clip: Color32::from_rgb(0x18, 0x27, 0x40),
    lane_curve: Color32::from_rgb(0x7c, 0xb8, 0xf6),
    lane_point: Color32::from_rgb(0xd0, 0xe4, 0xff),
    mode_armed: Color32::from_rgb(0xd8, 0x94, 0x2c),
    mute_on: Color32::from_rgb(0xd8, 0x94, 0x2c),
    solo_on: Color32::from_rgb(0x44, 0xb8, 0x6a),
    arm_on: Color32::from_rgb(0xe0, 0x48, 0x48),
    meter: Color32::from_rgb(0x4c, 0xd0, 0x8e),
    meter_hot: Color32::from_rgb(0xe8, 0xbe, 0x3e),
    meter_clip: Color32::from_rgb(0xf0, 0x58, 0x58),
    meter_input: Color32::from_rgb(0x6a, 0xb8, 0xff),
    slot: Color32::from_rgb(0x0b, 0x12, 0x1f),
    slot_fx: Color32::from_rgb(0x1c, 0x30, 0x48),
    slot_instrument: Color32::from_rgb(0x2b, 0x2a, 0x52),
    slot_bypass: Color32::from_rgb(0x15, 0x1f, 0x32),
    slot_missing: Color32::from_rgb(0x44, 0x20, 0x2c),
    slot_drop: Color32::from_rgb(0x7c, 0xb8, 0xf6),
};

/// The fill for a track's clips: muted grey, else the track's own colour,
/// else its kind's.
pub fn clip_body(colour: Option<Colour>, is_audio: bool, muted: bool) -> Color32 {
    match (muted, colour, is_audio) {
        (true, ..) => clip_muted(),
        (false, Some(c), _) => rgb(c),
        (false, None, true) => clip_audio(),
        (false, None, false) => clip_midi(),
    }
}

/// The waveform inside a clip of a track coloured `colour`: [`wave`] for the
/// kind's own colour, and the track's lightened the same way otherwise.
pub fn wave_for(colour: Option<Colour>) -> Color32 {
    match colour {
        Some(c) => rgb(c).lerp_to_gamma(Color32::WHITE, 0.6),
        None => wave(),
    }
}

/// A track colour as egui draws it.
pub fn rgb(c: Colour) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

/// Apply the whole scheme to a context — this thread's theme, and the fonts.
/// Called once at startup and again by the kittest harness, so a snapshot and
/// the running app cannot disagree.
pub fn install(ctx: &egui::Context) {
    set(ctx, current());
    ctx.set_fonts(fonts());
}

/// egui's own visuals for `theme`, coloured from its palette.
///
/// Given to egui as *both* its dark and its light style, because egui picks
/// between those by the desktop's preference: a desktop in light mode would
/// otherwise draw a Dark app's widgets from egui's own, uncoloured light
/// style.
fn visuals(theme: Theme) -> egui::Visuals {
    let p = theme.palette();
    let mut visuals = match theme.is_dark() {
        true => egui::Visuals::dark(),
        false => egui::Visuals::light(),
    };
    visuals.panel_fill = p.row;
    visuals.window_fill = p.row;
    // Behind a text field. The void is darker than a row in the dark
    // palettes, which is what a field should be; in the light one it is
    // darker too, and a field should be *lighter*, as paper is.
    visuals.extreme_bg_color = match theme.is_dark() {
        true => p.void,
        false => Color32::WHITE,
    };
    visuals.override_text_color = Some(p.text);
    visuals
}

/// Put `visuals` into both of egui's styles, with the one change every
/// style here has.
fn style_both(ctx: &egui::Context, visuals: egui::Visuals) {
    for which in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.set_visuals_of(which, visuals.clone());
    }
    ctx.all_styles_mut(|style| {
        // A list that goes on past its box says so. egui's scroll bars float
        // over the content and are invisible until the pointer is on the list,
        // which left a menu, the shortcuts table and the file browser each
        // ending in half a row and nothing else to say there was more.
        style.spacing.scroll.dormant_handle_opacity = 0.35;
    });
}

/// egui's own fonts, with one change: text falls back to the monospace face.
///
/// The default chain for ordinary text is Ubuntu, then two emoji fonts; Hack
/// is only reached by text that asked for monospace. But Hack is the one with
/// the arrows and the small triangles, so "→" in a status line, the rack's
/// "▴ ▾" and the follow button's "⇥" were all drawn as empty boxes — in the
/// source they looked fine, and nothing but the screen said otherwise.
/// `everything_the_ui_says_can_be_drawn` is that something else.
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let monospace = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .and_then(|faces| faces.first().cloned());
    if let (Some(face), Some(text)) = (
        monospace,
        fonts.families.get_mut(&egui::FontFamily::Proportional),
    ) {
        if !text.contains(&face) {
            text.push(face);
        }
    }
    crate::sheet::font::install(&mut fonts);
    fonts
}

/// Cut `s` to at most `max` characters, ending in an ellipsis when it was cut,
/// so a long name cannot paint over its neighbour and a truncation is visible
/// as one.
pub fn elide(s: &str, max: usize) -> String {
    match s.chars().count() > max {
        true => s.chars().take(max.saturating_sub(1)).collect::<String>() + "…",
        false => s.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every string literal in the crates that put words on the screen, as
    /// `(file, line, text)`. A deliberately small reader: comments are dropped,
    /// a file is read down to its test module, and what is left between double
    /// quotes is taken to be something a person might be shown.
    fn literals() -> Vec<(String, usize, String)> {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let mut out = Vec::new();
        let mut dirs: Vec<std::path::PathBuf> = ["studio", "edit", "session", "model", "time"]
            .iter()
            .map(|c| crates.join(c).join("src"))
            .collect();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("a source folder") {
                let path = entry.expect("a readable entry").path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("readable source");
                for (n, line) in text.lines().enumerate() {
                    if line.trim() == "#[cfg(test)]" {
                        break;
                    }
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    // Odd pieces of a line split on quotes are inside them.
                    // (An escaped quote splits a literal in two, which loses
                    // nothing: both halves are still looked at.)
                    for (i, piece) in line.split('"').enumerate() {
                        if i % 2 == 1 && !piece.is_ascii() {
                            let file = path.strip_prefix(&crates).unwrap_or(&path);
                            out.push((file.display().to_string(), n + 1, piece.to_string()));
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn everything_the_ui_says_can_be_drawn() {
        // A character none of the bundled fonts has is drawn as an empty box,
        // and nothing says so: it compiles, the tests that look for the label
        // find it, and the snapshot faithfully records a box. The follow
        // button was one for months.
        let ctx = egui::Context::default();
        install(&ctx);
        let _ = ctx.run_ui(Default::default(), |_| {});

        let found = literals();
        assert!(
            found.iter().any(|(_, _, text)| text.contains('…')),
            "the reader found none of the UI's strings — it is looking in the wrong place"
        );
        let mut boxes = Vec::new();
        for (file, line, text) in &found {
            for c in text.chars().filter(|c| !c.is_ascii()) {
                if !drawn(&ctx, c) {
                    boxes.push(format!(
                        "  {file}:{line}  `{c}` (U+{:04X}) in \"{text}\"",
                        c as u32
                    ));
                }
            }
        }
        assert!(
            boxes.is_empty(),
            "no bundled font has these, so they are drawn as empty boxes:\n{}",
            boxes.join("\n")
        );
    }

    /// Where in the font atlas the glyph drawn for `c` lives.
    fn glyph(ctx: &egui::Context, font: egui::FontId, c: char) -> ([u16; 2], [u16; 2]) {
        let galley = ctx.fonts_mut(|f| f.layout_no_wrap(c.to_string(), font, Color32::WHITE));
        let glyph = galley
            .rows
            .iter()
            .flat_map(|row| row.glyphs.iter())
            .next()
            .expect("one character is one glyph");
        (glyph.uv_rect.min, glyph.uv_rect.max)
    }

    /// Whether `c` has a glyph of its own in both of the families the UI uses.
    ///
    /// By what is actually drawn: a character no face has gets the replacement
    /// glyph, which is the same patch of the atlas a codepoint no font will
    /// ever map (a Unicode noncharacter) gets. `Fonts::has_glyph` would be the
    /// obvious question to ask, and answers no for every character that lives
    /// in the same face as the replacement glyph — which is all of Hack.
    fn drawn(ctx: &egui::Context, c: char) -> bool {
        const NOBODYS: char = '\u{FDD0}';
        [
            egui::FontId::proportional(14.0),
            egui::FontId::monospace(14.0),
        ]
        .into_iter()
        .all(|font| glyph(ctx, font.clone(), c) != glyph(ctx, font, NOBODYS))
    }

    #[test]
    fn text_falls_back_to_the_monospace_face_for_its_symbols() {
        let ctx = egui::Context::default();
        install(&ctx);
        let _ = ctx.run_ui(Default::default(), |_| {});
        for c in ['→', '⇥', '▴', '▾', '…', '🔁', 'é'] {
            assert!(drawn(&ctx, c), "`{c}` would be a box in a label");
        }
        // And the check can tell: no bundled font has this small capital.
        assert!(!drawn(&ctx, 'ᴀ'));

        // Without the fallback, the arrows are boxes in ordinary text — which
        // is the bug, reproduced.
        let plain = egui::Context::default();
        let _ = plain.run_ui(Default::default(), |_| {});
        let font = egui::FontId::proportional(14.0);
        assert_eq!(
            glyph(&plain, font.clone(), '⇥'),
            glyph(&plain, font, '\u{FDD0}'),
            "egui's own text fonts have grown this glyph; the fallback may no longer be needed"
        );
    }

    #[test]
    fn a_name_too_long_for_its_space_says_so() {
        assert_eq!(elide("Kick", 11), "Kick");
        assert_eq!(elide("Overheads Left", 11), "Overheads …");
        assert_eq!(elide("Backing Vocals", 14), "Backing Vocals");
        assert_eq!(
            elide("Överheads Löft", 11),
            "Överheads …",
            "and it counts characters, not bytes"
        );
    }
}
