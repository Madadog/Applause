//! **Files let go over the window by another program**: a file manager, a browser.
//!
//! They land as what is dragged out of the browser at the side does. They are carried to
//! where the pointer is, and let go of there a frame later, so whatever takes the one takes
//! the other ([`crate::sidebar::dragging`], [`crate::drops`]).
//!
//! The system says that files were let go, and not where: it knows nothing of the pointer
//! while another program is dragging. It does as soon as that is over and the pointer is
//! over this window, so the files are held for that long ([`PATIENCE`]). If it still says
//! nothing, they are whoever's asks first, and then the song's.
//!
//! On Wayland nothing is said at all, and we ask ourselves, where they are included:
//! [`wayland`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use egui::{Context, Event, Pos2, RawInput, Ui, ViewportId};

use crate::sidebar::Dragged;
use crate::theme;

#[cfg(target_os = "linux")]
pub mod wayland;

/// How long to wait to be told where the pointer is, in seconds.
const PATIENCE: f64 = 0.5;

/// Files that were let go, until they have landed.
#[derive(Default)]
struct Held {
    paths: Vec<PathBuf>,
    /// The window they were let go over.
    over: Option<ViewportId>,
    since: f64,
    /// Where they are being carried, for the frame they are let go of in.
    carried: Option<(Arc<Dragged>, Pos2)>,
}

/// Files that another program is dragging over the main window, where the desktop says so
/// all the time and not only once they are let go.
#[derive(Clone, Debug)]
struct Over {
    /// Which drag it is.
    drag: u64,
    /// Where they are, in the desktop's points.
    at: (f64, f64),
    /// Which they are, once that is known.
    paths: Option<Vec<PathBuf>>,
    dropped: bool,
}

/// What is heard of files over the main window by whoever listens to the desktop, for the
/// next frame to find.
#[derive(Clone)]
pub struct Heard {
    now: Arc<Mutex<(u64, Option<Over>)>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Heard {
    fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { now: Arc::default(), wake: Arc::new(wake) }
    }

    fn lock(&self) -> MutexGuard<'_, (u64, Option<Over>)> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self, what: impl FnOnce(&mut Option<Over>)) {
        what(&mut self.lock().1);
        (self.wake)();
    }

    /// Files were brought over the window. A number to call them by.
    pub fn begin(&self, at: (f64, f64)) -> u64 {
        let mut now = self.lock();
        now.0 += 1;
        let drag = now.0;
        now.1 = Some(Over { drag, at, paths: None, dropped: false });
        drop(now);
        (self.wake)();
        drag
    }

    /// Which files those are.
    pub fn read(&self, drag: u64, paths: Vec<PathBuf>) {
        self.change(|over| {
            if let Some(over) = over.as_mut().filter(|o| o.drag == drag) {
                over.paths = Some(paths);
            }
        });
    }

    pub fn moved(&self, to: (f64, f64)) {
        self.change(|over| {
            if let Some(over) = over {
                over.at = to;
            }
        });
    }

    /// They were taken away again.
    pub fn gone(&self) {
        self.change(|over| *over = None);
    }

    pub fn let_go(&self) {
        self.change(|over| {
            if let Some(over) = over {
                over.dropped = true;
            }
        });
    }
}

#[derive(Default)]
struct Arrivals {
    /// What is heard of files before they are let go, where anything is.
    heard: Option<Heard>,
    /// The drag that is being shown, what it is once that is known, and where.
    shown: Option<(u64, Option<Arc<Dragged>>, Pos2)>,
    /// Where the pointer is in each window it is in.
    pointers: std::collections::HashMap<ViewportId, Pos2>,
    held: Held,
    /// To be carried in the pass that is beginning.
    begin: Option<Arc<Dragged>>,
}

/// What was let go of and nobody has taken.
fn key() -> egui::Id {
    egui::Id::new("files from outside that nobody took")
}

/// Somebody took what was let go of.
pub(crate) fn taken(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Arc<Dragged>>(key()));
}

/// What was let go of this frame where nobody took it, to be asked when everybody has had
/// the chance.
pub(crate) fn left(ctx: &Context) -> Option<Dragged> {
    let left = ctx.data(|d| d.get_temp::<Arc<Dragged>>(key()));
    if let Some(left) = left {
        taken(ctx);
        egui::DragAndDrop::clear_payload(ctx);
        return Some((*left).clone());
    }
    let files = ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
    let paths: Vec<PathBuf> = files.into_iter().filter_map(|f| f.path).collect();
    (!paths.is_empty()).then(|| Dragged::files(paths))
}

/// While files are over the window, what becomes of them.
pub(crate) fn hint(ui: &Ui) {
    let over: Vec<PathBuf> =
        ui.input(|i| i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect());
    if over.is_empty() {
        return;
    }
    let what = Dragged::files(over);
    let (name, rest) = match what.is_of_use() {
        true => (what.name(), "on a track, or below the tracks for a new one"),
        false => (what.name(), "nothing this program can open"),
    };
    let window = ui.ctx().content_rect();
    let layer = egui::LayerId::new(egui::Order::Tooltip, key());
    let p = ui.ctx().layer_painter(layer);
    let edge = egui::Stroke::new(2.0, theme::selected());
    p.rect_stroke(window.shrink(1.0), 3.0, edge, egui::StrokeKind::Inside);
    let font = egui::FontId::proportional(13.0);
    let words = p.layout_no_wrap(format!("{name}: {rest}"), font, theme::text());
    let at = egui::pos2(window.center().x - words.size().x * 0.5, window.max.y - 64.0);
    let plate = egui::Rect::from_min_size(at, words.size()).expand2(egui::vec2(10.0, 6.0));
    p.rect_filled(plate, 4.0, theme::row_focus());
    p.rect_stroke(plate, 4.0, edge, egui::StrokeKind::Inside);
    p.galley(at, words, theme::text());
}

/// To be told of files from now on. It may be asked every frame.
pub fn listen(ctx: &Context) {
    ctx.add_plugin(Arrivals::default());
}

/// The same, and what this returns is told of files while they are over the main window.
/// To be asked before the first frame.
pub fn heard(ctx: &Context) -> Heard {
    let woken = ctx.clone();
    let heard = Heard::new(move || woken.request_repaint_of(ViewportId::ROOT));
    ctx.add_plugin(Arrivals { heard: Some(heard.clone()), ..Arrivals::default() });
    heard
}

impl Arrivals {
    /// Carry what is over the main window to where it is now, or let go of it there.
    fn follow(&mut self, ctx: &Context, input: &mut RawInput) {
        let Some(heard) = &self.heard else { return };
        let over = {
            let mut now = heard.lock();
            let over = now.1.clone();
            // It is let go of here once it is known what it is.
            if over.as_ref().is_some_and(|o| o.dropped && o.paths.is_some()) {
                now.1 = None;
            }
            over
        };
        let Some(over) = over else {
            if self.shown.take().is_some() {
                egui::DragAndDrop::clear_payload(ctx);
                input.events.push(Event::PointerGone);
                self.pointers.remove(&ViewportId::ROOT);
            }
            return;
        };
        let zoom = f64::from(ctx.zoom_factor());
        let at = Pos2::new((over.at.0 / zoom) as f32, (over.at.1 / zoom) as f32);
        let shown = self.shown.take().filter(|s| s.0 == over.drag);
        let (mut what, before) = match shown {
            Some((_, what, before)) => (what, Some(before)),
            None => (None, None),
        };
        if let (None, Some(paths)) = (&what, over.paths) {
            let of = Arc::new(Dragged::files(paths));
            self.begin = Some(Arc::clone(&of));
            what = Some(of);
        }
        if before != Some(at) || over.dropped {
            input.events.push(Event::PointerMoved(at));
            self.pointers.insert(ViewportId::ROOT, at);
        }
        match (over.dropped, what) {
            (true, Some(what)) => {
                self.held.over = Some(ViewportId::ROOT);
                self.held.carried = Some((what, at));
                ctx.request_repaint_of(ViewportId::ROOT);
            }
            (_, what) => self.shown = Some((over.drag, what, at)),
        }
    }
}

impl egui::Plugin for Arrivals {
    fn debug_name(&self) -> &'static str {
        "files from outside"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let window = input.viewport_id;
        for event in &input.events {
            match event {
                Event::PointerMoved(at) | Event::PointerButton { pos: at, .. } => {
                    self.pointers.insert(window, *at);
                }
                Event::PointerGone => {
                    self.pointers.remove(&window);
                }
                _ => {}
            }
        }
        let now = input.time.unwrap_or_else(|| ctx.input_for(window, |i| i.time));
        let paths = input.dropped_files.iter().filter_map(|f| f.path.clone());
        let paths: Vec<PathBuf> = paths.collect();
        if !paths.is_empty() {
            input.dropped_files.clear();
            self.held.paths.extend(paths);
            self.held.over = Some(window);
            self.held.since = now;
            ctx.request_repaint_of(window);
        }
        if self.held.over != Some(window) {
            if window == ViewportId::ROOT {
                self.follow(ctx, input);
            }
            return;
        }
        ctx.request_repaint_of(window);
        if let Some((what, pos)) = self.held.carried.take() {
            self.held.over = None;
            let modifiers = input.modifiers;
            let button = egui::PointerButton::Primary;
            input.events.push(Event::PointerButton { pos, button, pressed: false, modifiers });
            ctx.data_mut(|d| d.insert_temp(key(), what));
            return;
        }
        match self.pointers.get(&window) {
            Some(at) => {
                let paths = std::mem::take(&mut self.held.paths);
                let what = Arc::new(Dragged::files(paths));
                self.begin = Some(Arc::clone(&what));
                self.held.carried = Some((what, *at));
            }
            None if now - self.held.since > PATIENCE => {
                let file = |path| egui::DroppedFile { path: Some(path), ..Default::default() };
                input.dropped_files = self.held.paths.drain(..).map(file).collect();
                self.held.over = None;
            }
            None => {}
        }
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        if let Some(what) = self.begin.take() {
            egui::DragAndDrop::set_payload(ui.ctx(), (*what).clone());
        }
    }
}
