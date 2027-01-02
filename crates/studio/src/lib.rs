//! **Studio** — the egui frontend.
//!
//! A DAW drawn on [`applause_session`] and [`applause_edit`], and on nothing
//! below them: the session *is* the DAW, the edit layer *is* the cursor, and
//! this crate paints them and turns gestures back into [`intent::Intent`]s.
//! `crates/boundaries` fails the build if `applause-engine`, `applause-hosts`,
//! `applause-io` or `applause-scan` ever appear in the manifest.
//!
//! # The parts
//!
//! | | |
//! |---|---|
//! | [`app`] | the session, the cursor, and the one dispatcher. |
//! | [`a11y`] | names for the controls this crate paints rather than builds. |
//! | [`intent`] | the only vocabulary a surface has for saying what happened. |
//! | [`view`] | ticks to pixels, zoom about a point, and what is on screen. |
//! | [`rows`] | the vertical axis: tracks, and the lanes under them. |
//! | [`takes`] | a comp group's stashed takes, laid out as rows under the track. |
//! | [`grid`] | the visible grid lines, at the density the zoom earns. |
//! | [`upright`] | many upright lines, a waveform's or the grid's, as one shape. |
//! | [`arrange`] | track headers, ruler, and the timeline canvas. |
//! | [`overview`] | the whole song in a strip under the timeline, which scrolls and zooms it. |
//! | [`edge`] | a drag that reaches the side of a canvas scrolls it. |
//! | [`offer`] | a right-click menu's row, with its key beside it. |
//! | [`sections_lane`] | the parts of the song under the ruler, dragged into another order. |
//! | [`tempo_lane`] | the tempo map under the ruler: drawn, dragged, retyped. |
//! | [`chord_lane`] | the chords and the key under the ruler: read, and corrected. |
//! | [`harmony`] | one project's chords and key, and how the roll shows them. |
//! | [`piano`] | the roll — one surface, three placements. |
//! | [`sheet`] | notes as sheet music: the roll's clips, or the whole score. |
//! | [`pitch`] | the roll's vertical axis. |
//! | [`auto`] | an automation lane: a curve, its points, and the mouse. |
//! | [`autosave`] | unsaved work written aside, and offered back after a crash. |
//! | [`mixer`] | fader, pan, meter and toggles, per track. |
//! | [`rack`] | the processor box: a track's instrument and its insert chain. |
//! | [`matrix`] | the routing matrix: outputs and sends, in one grid. |
//! | [`graph`] | a channel's chain, or the project's routing, as boxes and wires. |
//! | [`visualiser`] | what each track adds to a mix and each plugin does to a track, as pictures. |
//! | [`export`] | the song as a file: what of it, of what kind, how loud. |
//! | [`chart`] | the song's chord sheet, in a window and as a PDF. |
//! | [`form`] | a song made of a loop: which track plays in which part. |
//! | [`sound_lane`] | a lane drawn from what a track sounds like. |
//! | [`locations`] | the loop, every marker and every mixer scene, listed. |
//! | [`loops`] | the library of drums, bass lines, chords and bands, in the browser, and the window on one of them. |
//! | [`browser`] | the plugin picker, over the session's catalogue. |
//! | [`manager`] | the whole plugin list: search, filter, hide, rescan. |
//! | [`inspector`] | a slider per parameter, for a plugin with no GUI of its own. |
//! | [`presets`] | a plugin's sound kept by name on this machine, and put back. |
//! | [`native`] | the X11 window a plugin's *own* editor draws into. |
//! | [`backend`] | which windowing system the app itself talks to. |
//! | [`device`] | the soundcard: the dialog, and whether there is any sound. |
//! | [`files`] | the file browser, over whatever shape of path an action wants. |
//! | [`guard`] | the question that stands between unsaved work and losing it. |
//! | [`rename`] | a track renamed in place, in the header or the mixer strip. |
//! | [`track_menu`] | a track's right-click menu: colour, rename, duplicate, move, remove. |
//! | [`settings`] | this machine's settings file: keymap, UI scale, default instrument. |
//! | [`prefs_ui`] | the Preferences window, over both settings stores. |
//! | [`transport`] | the top bar: where the song is, how it goes, and how it is recorded. |
//! | [`foot`] | the bar along the foot: what the window shows, and what was just done. |
//! | [`notepad`] | the song's words and remarks, at the right of the arrangement. |
//! | [`prompter`] | the words in large letters, as they are sung. |
//! | [`sidebar_tabs`] | the browser's tabs, down the edge it opens from. |
//! | [`command_bar`] | the palette and the menu bar, both off the registry. |
//! | [`verbs`] | this frontend's own `view.*` actions. |
//! | [`keys`] | egui's keyboard in the edit layer's vocabulary. |
//! | [`theme`] | the colours, named for what they mean. |
//! | [`fixture`] | deterministic sessions for the demo, the perf tests and the snapshots. |
//! | [`qa`] | driving the running app from a script: input, screenshots, state. |
//! | [`clicks`] | telling a double-click from the end of a triple one. |
//! | [`calm`] | where the pointer can move without a frame being drawn for it. |
//! | [`pace`] | how often a playing project is drawn. |
//! | [`costs`] | what the window costs, a line a second. |
//! | [`headless`] | the app with no window, which is how a script runs it. |
//! | [`link`] | what a script and the app say to each other. |
//! | `web` | the app in a browser's page, built for that alone. |
//!
//! # Testing
//!
//! Every surface runs headlessly under `egui_kittest`. `tests/interaction.rs`
//! presses keys and drags the mouse and then asks the session what happened;
//! `tests/snapshot.rs` renders through wgpu and fails on a changed pixel
//! (`UPDATE_SNAPSHOTS=1` re-baselines); `tests/perf.rs` holds every canvas to
//! a frame budget and to a shape count that must not grow with the project.
//!
//! # Running it
//!
//! `cargo run -p applause-studio` opens an empty session. The flags exist
//! mostly to check by hand what no headless test can see:
//!
//! | | |
//! |---|---|
//! | `--demo`, `--big` | open the four-track or the fifty-track fixture |
//! | `--mix` | open a small song, mixed: instruments, chains, a bus and a reverb |
//! | `--open <project>` | open a project file |
//! | `--silent` | do not open a soundcard |
//! | `--no-soundcard` | run the audio without one: everything plays, into nothing |
//! | `--soundcard` | with `--script`: play and record on the real one; a script with no window has none otherwise |
//! | `--devices` | open the audio dialog on this machine's real device lists |
//! | `--plugin <name>` | insert a hosted plugin and open its own editor |
//! | `--midi <port>` | open a MIDI input and arm something to play |
//! | `--record <seconds>` | arm, roll and stop again, making a take |
//! | `--act <verb>` | run one registry action before the first frame |
//! | `--act-in <seconds>` | hold `--act` and `--plugin` back until the app is idle |
//! | `--script <file>` | drive the app from a script, with no window and in throwaway settings — see [`qa`] |
//! | `--show` | with `--script`: in a real window, to watch it |
//! | `--costs` | say once a second how many frames were drawn, how long each took and how late — see [`costs`] |
//! | `--scale <n>` | with `--script`: pixels to the point in its screenshots (1.5) |
//!
//! On a Wayland desktop the app is a native Wayland client and each plugin
//! editor is an XWayland window it owns — see [`backend`] and [`native`].
//! `APPLAUSE_FORCE_X11=1` puts the whole app through XWayland.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod a11y;
pub mod abbrev;
pub mod apart;
pub mod app;
pub mod arrange;
pub mod arrivals;
pub mod auto;
pub mod autosave;
#[cfg(not(target_os = "emscripten"))]
pub mod backend;
pub mod banks;
mod beside;
pub mod browser;
pub mod calm;
pub mod chains;
pub mod chart;
pub mod choices;
pub mod chord_lane;
pub mod clavier;
pub mod clicks;
pub mod command_bar;
pub mod costs;
pub mod delay;
pub mod device;
pub mod drops;
pub mod ears;
pub mod edge;
#[cfg(not(target_os = "emscripten"))]
pub mod event_loop;
pub mod export;
pub mod sound_lane;
pub mod faces;
pub mod fake;
pub mod files;
pub mod foot;
pub mod form;
pub mod fixture;
pub mod gallery;
pub mod gauges;
pub mod graph;
pub mod grid;
pub mod grids;
pub mod growing;
pub mod guard;
pub mod harmony;
pub mod header;
#[cfg(not(target_os = "emscripten"))]
pub mod headless;
pub mod history;
pub mod hold;
pub mod inputs;
pub mod inspector;
pub mod intent;
pub mod keys;
pub mod kits;
pub mod link;
pub mod locations;
pub mod looper;
pub mod loops;
pub mod manager;
pub mod matrix;
pub mod meter;
pub mod mixer;
#[cfg_attr(target_os = "emscripten", path = "web/native.rs")]
pub mod native;
mod naming;
pub mod modulation;
pub mod notepad;
pub mod prompter;
pub mod offer;
pub mod outs;
pub mod over;
pub mod overview;
pub mod pace;
pub mod pane;
pub mod pdf;
pub mod piano;
pub mod pitch;
pub mod plate;
pub mod prefs_ui;
pub mod presets;
pub mod punch;
#[cfg(not(target_os = "emscripten"))]
pub mod qa;
pub mod quiet;
pub mod rack;
pub mod raster;
pub mod recent;
pub mod rename;
pub mod rows;
pub mod settings;
pub mod sheet;
pub mod shelves;
pub mod sidebar;
pub mod sidebar_tabs;
pub mod stars;
pub mod strip;
pub mod tabs;
pub mod takes;
pub mod taps;
pub mod tempo_drag;
pub mod sections_lane;
pub mod tempo_lane;
pub mod theme;
pub mod thumb;
pub mod track_menu;
pub mod transport;
pub mod tuner;
pub mod upright;
pub mod verbs;
pub mod view;
pub mod visualiser;
pub mod voice_roll;
#[cfg(target_os = "emscripten")]
pub mod web;

pub use app::App;
pub use arrange::Arrange;
pub use intent::Intent;
pub use piano::Roll;
pub use view::View;
