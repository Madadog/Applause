//! **The strip over a plugin's own editor**: what every other plugin window has
//! at its top and its bottom, on a window whose middle is somebody else's.
//!
//! How loud the plugin is, its bypass, the presets saved for it and, for an
//! instrument, the keys it is being played. They are the same pieces the
//! generic window is made of ([`crate::plate`], [`crate::clavier`]), drawn by
//! an egui of their own, one to a strip, with the processor
//! ([`crate::raster`]) and sent to the window as pixels
//! ([`crate::native::Windows::paint`]). The plugin has a window inside, under
//! the strip, and nothing here touches it.
//!
//! # What it costs
//!
//! A strip is drawn when something on it has changed, at most
//! [`RATE`] times a second, and only where it has: that is also all that is
//! sent. One on which nothing moves costs a comparison a frame.
//!
//! # Not on a floating editor
//!
//! A plugin that opens a window of its own has one that is not ours to put
//! anything in, and on Wayland nobody will say where it is, so nothing can be
//! kept beside it either. It goes without: its level is on its track and its
//! presets and bypass are in the rack.

use std::collections::BTreeMap;
use std::rc::Rc;

use egui::{pos2, vec2, Rect};

use applause_edit::drums::Kit;
use applause_model::ids::TrackId;
use applause_model::plugin::{PluginInstance, PluginSlot};

use crate::clavier::{self, Boards, Place};
use crate::gauges::Gauges;
use crate::intent::{Intent, Preset};
use crate::native::Touch;
use crate::raster::{Area, Canvas};
use crate::theme::{self, Theme};

/// The most often a strip is drawn, a second.
const RATE: f64 = 30.0;
/// The height of the row of switches, in points, and what is round the edge.
const ROW_H: f32 = 24.0;
const MARGIN: f32 = 3.0;
/// A window narrower than this has the meter and nothing else.
const SWITCHES_FROM: f32 = 190.0;
/// And the presets from here.
const PRESETS_FROM: f32 = 340.0;

/// What a strip shows, as the app knows it.
pub struct Showing<'a> {
    pub track: TrackId,
    pub place: String,
    pub slot: PluginSlot,
    pub instance: &'a PluginInstance,
    pub kit: Option<Rc<Kit>>,
    /// Whether it has keys: an instrument, and they are wanted.
    pub keys: bool,
    pub presets: Option<&'a crate::presets::Library>,
    pub gauges: &'a mut Gauges,
    pub boards: &'a mut Boards,
}

/// How high the strip is on a window `width` wide, both in pixels, at `scale`.
pub fn height(width: u32, scale: f32, keys: bool, track: TrackId, kit: Option<&Kit>) -> u32 {
    let room = width as f32 / scale - 2.0 * MARGIN;
    let keys = match keys {
        true => clavier::height(track, kit, room) + MARGIN,
        false => 0.0,
    };
    ((ROW_H + keys) * scale).ceil() as u32
}

/// What there is of a strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Much {
    Nothing,
    /// The switches and the meter.
    Row,
    /// And the keys.
    Keys,
}

/// For a window manager's title and a panel, in pixels.
const ROUND: u32 = 60;

/// How much of a strip to have over a plugin that asked to be `plugin` high, on
/// a screen `screen` high, where each would be as high as `high` says.
///
/// A plugin nearly as high as the screen would have its foot pushed off it, and
/// its own controls come first: the keys go, and then the row. One that does
/// not fit by itself is cut off anyway, and keeps the row.
pub fn much(keys: bool, plugin: u32, screen: u32, high: impl Fn(bool) -> u32) -> (Much, u32) {
    let fits = |strip: u32| plugin.saturating_add(strip + ROUND) <= screen;
    let (row, all) = (high(false), high(true));
    match () {
        _ if keys && fits(all) => (Much::Keys, all),
        _ if fits(row) || !fits(0) => (Much::Row, row),
        _ => (Much::Nothing, 0),
    }
}

/// What a strip looked like when it was last drawn: while it is this, there is
/// nothing to draw.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    size: (u32, u32),
    scale: f32,
    theme: Theme,
    bypass: bool,
    deaf: bool,
    place: String,
    preset: Option<String>,
    keys: bool,
    held: u128,
    kit: Option<Rc<Kit>>,
}

/// One strip.
pub struct Strip {
    ctx: egui::Context,
    canvas: Canvas,
    look: Option<Look>,
    events: Vec<egui::Event>,
    pointer: egui::Pos2,
    /// What is being held down, said again at every tick until it is let go.
    holding: Option<Intent>,
    /// The preset last put on from here, and those there are.
    preset: Option<String>,
    names: Option<Vec<String>>,
    /// When it was last drawn, and whether it wants to be again.
    at: f64,
    more: bool,
    frames: u64,
}

/// A piece of the strip that has changed, and where it goes.
#[derive(Debug, PartialEq)]
pub struct Patch {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    /// As [`Windows::paint`](crate::native::Windows::paint) takes them.
    pub pixels: Vec<u8>,
}

impl Default for Strip {
    fn default() -> Self {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // A tip would be cut off at the strip's edge.
        ctx.all_styles_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
        Self {
            ctx,
            canvas: Canvas::default(),
            look: None,
            events: Vec::new(),
            pointer: pos2(-1.0, -1.0),
            holding: None,
            preset: None,
            names: None,
            at: f64::NEG_INFINITY,
            more: false,
            frames: 0,
        }
    }
}

impl Strip {
    /// How often it has been drawn.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    fn touched(&mut self, touches: Vec<Touch>, scale: f32) {
        for touch in touches {
            let event = match touch {
                Touch::Moved(x, y) => {
                    self.pointer = pos2(x / scale, y / scale);
                    egui::Event::PointerMoved(self.pointer)
                }
                Touch::Button(x, y, pressed) => {
                    self.pointer = pos2(x / scale, y / scale);
                    egui::Event::PointerButton {
                        pos: self.pointer,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }
                }
                Touch::Wheel(x, y) => egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(x, y),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                },
                Touch::Left => {
                    // Somebody may have saved one since it was last here.
                    self.names = None;
                    egui::Event::PointerGone
                }
                Touch::Exposed => {
                    self.canvas.forget();
                    self.look = None;
                    continue;
                }
            };
            self.events.push(event);
        }
    }

    /// Bring it up to `now`. What was done on it, and the pixels to send.
    /// `size` is the strip's, in pixels.
    pub fn tick(
        &mut self,
        touches: Vec<Touch>,
        mut showing: Showing<'_>,
        size: (u32, u32),
        scale: f32,
        now: f64,
    ) -> (Vec<Intent>, Vec<Patch>) {
        self.touched(touches, scale);
        let mut out: Vec<Intent> = self.holding.iter().cloned().collect();
        let processor = showing.instance.id;
        let (fading, held) = match showing.keys {
            true => showing.boards.look(processor),
            false => (false, 0),
        };
        let look = Look {
            size,
            scale,
            theme: theme::current(),
            bypass: showing.instance.bypass,
            deaf: showing.gauges.deaf(processor),
            place: showing.place.clone(),
            preset: self.preset.clone(),
            keys: showing.keys,
            held,
            kit: showing.kit.clone().filter(|_| showing.keys),
        };
        let moves = fading || showing.gauges.moves(processor) || self.more;
        let changed = self.look.as_ref() != Some(&look);
        // A press is answered at once: a key has to sound when it is struck.
        let pressed = !self.events.is_empty();
        let due = now - self.at >= 1.0 / RATE - 0.001;
        if !pressed && !(due && (moves || changed)) {
            return (out, Vec::new());
        }
        let themed = self.look.as_ref().map(|l| l.theme) != Some(look.theme);
        if themed {
            theme::set(&self.ctx, look.theme);
            self.ctx
                .all_styles_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
        }
        self.look = Some(look);
        self.at = now;
        self.frames += 1;

        let points = vec2(size.0 as f32, size.1 as f32) / scale;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), points)),
            time: Some(now),
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(scale);
        let mut did = Vec::new();
        let ctx = self.ctx.clone();
        let drawn = ctx.run_ui(input, |ui| did = self.contents(ui, &mut showing));
        let wait = drawn.viewport_output.get(&egui::ViewportId::ROOT);
        self.more = wait.is_some_and(|v| v.repaint_delay.as_secs_f64() < 0.5);
        self.holding = (did.iter())
            .find(|i| matches!(i, Intent::Audition(_)))
            .cloned();
        // What it held before this is not what it holds now.
        out.retain(|i| !matches!(i, Intent::Audition(_)));
        out.extend(did);

        self.canvas.resize(size.0 as usize, size.1 as usize);
        let places = self.canvas.show(&ctx, drawn, theme::row());
        (out, places.into_iter().map(|a| self.patch(a)).collect())
    }

    /// Let go of anything held: the window has gone off screen.
    pub fn let_go(&mut self) {
        self.holding = None;
        self.events.clear();
        self.events.push(egui::Event::PointerGone);
        self.look = None;
        self.canvas.forget();
    }

    fn patch(&self, place: Area) -> Patch {
        let mut pixels = Vec::with_capacity(place.width() * place.height() * 4);
        for y in place.y0..place.y1 {
            for p in &self.canvas.pixels[y * self.canvas.width..][place.x0..place.x1] {
                pixels.extend_from_slice(&[p.b(), p.g(), p.r(), 0xff]);
            }
        }
        Patch {
            x: place.x0 as u32,
            y: place.y0 as u32,
            width: place.width() as u32,
            pixels,
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui, s: &mut Showing<'_>) -> Vec<Intent> {
        let mut out = Vec::new();
        let processor = s.instance.id;
        let frame = egui::Frame::NONE
            .fill(theme::row())
            .inner_margin(egui::Margin::symmetric(MARGIN as i8, 0));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let wide = ui.available_width();
            let row = vec2(wide, ROW_H);
            let middle = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(row, middle, |ui| {
                ui.set_min_height(ROW_H);
                if wide >= SWITCHES_FROM {
                    out.extend(crate::plate::bypass(ui, s.track, s.slot, s.instance));
                }
                if wide >= PRESETS_FROM {
                    out.extend(self.presets(ui, s));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let room = ui.available_width();
                    let named = wide >= PRESETS_FROM + 160.0;
                    let for_name = if named { 100.0 } else { 0.0 };
                    crate::plate::meters(ui, s.gauges, processor, room - for_name);
                    if named {
                        crate::plate::place(ui, &s.place);
                    }
                });
            });
            if s.keys {
                out.extend(
                    s.boards
                        .show(ui, Place::Strip, processor, s.track, s.kit.as_deref()),
                );
            }
        });
        out
    }

    /// The presets, one after another: a list would be cut off at the edge of
    /// the strip.
    fn presets(&mut self, ui: &mut egui::Ui, s: &Showing<'_>) -> Option<Intent> {
        let library = s.presets?;
        let names = self
            .names
            .get_or_insert_with(|| library.names(&s.instance.plugin));
        if names.is_empty() {
            return None;
        }
        let at = (self.preset.as_ref()).and_then(|p| names.iter().position(|n| n == p));
        let mut to = None;
        let last = names.len() - 1;
        if ui.small_button("‹").clicked() {
            to = Some(at.map_or(last, |i| i.checked_sub(1).unwrap_or(last)));
        }
        let shown = at.map_or("presets", |i| names[i].as_str());
        let word = egui::Label::new(egui::RichText::new(shown).small()).truncate();
        ui.add_sized(vec2(90.0, 16.0), word);
        if ui.small_button("›").clicked() {
            to = Some(at.map_or(0, |i| (i + 1) % names.len()));
        }
        let name = names[to?].clone();
        self.preset = Some(name.clone());
        Some(Intent::Preset(Preset::Load(s.instance.id, name)))
    }
}

/// The strips of the editors on screen.
pub type Strips = BTreeMap<applause_model::ids::ProcessorId, Strip>;

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{BuiltinId, PluginRef};

    struct Desk {
        app: crate::App,
        strip: Strip,
        now: f64,
    }

    const SIZE: (u32, u32) = (500, 73);

    impl Desk {
        fn new() -> Self {
            let mut app = crate::App::new();
            app.session.edit_all([
                applause_model::track::TrackCommand::Add {
                    id: TrackId(1),
                    kind: applause_model::track::TrackKind::Midi,
                    name: "Keys".into(),
                }
                .into(),
                applause_model::plugin::PluginCommand::Insert {
                    track: TrackId(1),
                    slot: PluginSlot::Instrument,
                    id: ProcessorId(5),
                    plugin: PluginRef::Builtin(BuiltinId::PolySynth),
                }
                .into(),
            ]);
            Self {
                app,
                strip: Strip::default(),
                now: 0.0,
            }
        }

        fn tick(&mut self, touches: Vec<Touch>) -> (Vec<Intent>, Vec<Patch>) {
            self.now += 0.05;
            self.app
                .boards
                .keep(&mut self.app.session, &[ProcessorId(5)], self.now);
            let t = &self.app.session.document().tracks[0];
            let showing = Showing {
                track: t.id,
                place: "Keys".into(),
                slot: PluginSlot::Instrument,
                instance: t.instrument.as_ref().unwrap(),
                kit: None,
                keys: true,
                presets: None,
                gauges: &mut self.app.gauges,
                boards: &mut self.app.boards,
            };
            self.strip.tick(touches, showing, SIZE, 1.0, self.now)
        }
    }

    #[test]
    fn it_is_drawn_when_something_changes_and_is_left_alone_when_nothing_does() {
        let mut d = Desk::new();
        let (_, all) = d.tick(vec![]);
        assert_eq!(all.len(), 1, "the first time, all of it");
        assert_eq!((all[0].x, all[0].y, all[0].width), (0, 0, SIZE.0));
        assert_eq!(all[0].pixels.len(), (SIZE.0 * SIZE.1 * 4) as usize);
        for _ in 0..20 {
            d.tick(vec![]);
        }
        let drawn = d.strip.frames();
        for _ in 0..20 {
            assert_eq!(d.tick(vec![]), (vec![], vec![]));
        }
        assert_eq!(d.strip.frames(), drawn);
        // What was drawn there is lost, and is sent again.
        assert_eq!(d.tick(vec![Touch::Exposed]).1.len(), 1);
        // A key lights: only the rows with keys in them.
        let held = applause_session::Audition {
            track: TrackId(1),
            pitch: 60,
            velocity: 0.9,
            channel: 0,
        };
        d.app.session.audition(Some(held));
        d.app.session.render(&mut [0.0; 64], &mut [0.0; 64]);
        let lit = d.tick(vec![]).1;
        assert!(!lit.is_empty() && lit.iter().all(|p| p.y as f32 >= ROW_H - 2.0));
        let sent: usize = lit.iter().map(|p| p.pixels.len()).sum();
        assert!(sent < 60 * 60 * 4, "a key, and not the keyboard: {sent}");
    }

    #[test]
    fn a_key_pressed_on_it_is_held_until_it_is_let_go() {
        let mut d = Desk::new();
        d.tick(vec![]);
        let (x, y) = (250.0, 65.0);
        d.tick(vec![Touch::Moved(x, y)]);
        let (did, _) = d.tick(vec![Touch::Button(x, y, true)]);
        assert!(matches!(did[..], [Intent::Audition(_)]), "{did:?}");
        // Every tick, drawn or not.
        for _ in 0..5 {
            let (again, _) = d.tick(vec![]);
            assert!(matches!(again[..], [Intent::Audition(_)]), "{again:?}");
        }
        let (did, _) = d.tick(vec![Touch::Button(x, y, false)]);
        assert_eq!(did, []);
        assert_eq!(d.tick(vec![]).0, []);
        // And a window put away while a key is down lets go of it.
        d.tick(vec![Touch::Button(x, y, true)]);
        d.strip.let_go();
        assert_eq!(d.tick(vec![]).0, []);
    }

    #[test]
    fn the_bypass_on_it_is_the_bypass() {
        let mut d = Desk::new();
        d.tick(vec![]);
        let (x, y) = (20.0, 12.0);
        d.tick(vec![Touch::Moved(x, y)]);
        d.tick(vec![Touch::Button(x, y, true)]);
        let (did, _) = d.tick(vec![Touch::Button(x, y, false)]);
        assert!(matches!(did[..], [Intent::Command(_)]), "{did:?}");
    }

    #[test]
    fn it_gives_way_to_a_plugin_that_needs_the_screen() {
        let of = |keys, plugin| much(keys, plugin, 1080, |keys| if keys { 73 } else { 24 }).0;
        assert_eq!(of(true, 600), Much::Keys);
        assert_eq!(of(false, 600), Much::Row);
        assert_eq!(of(true, 960), Much::Row);
        assert_eq!(of(true, 1010), Much::Nothing);
        assert_eq!(of(true, 1400), Much::Row);
    }

    #[test]
    fn it_is_as_high_as_what_is_on_it() {
        let h = |keys, scale| height(400, scale, keys, TrackId(1), None);
        assert_eq!(h(false, 1.0), 24);
        assert_eq!(h(true, 1.0), 24 + clavier::KEYS_H as u32 + 3);
        assert_eq!(h(false, 2.0), 48);
    }
}
