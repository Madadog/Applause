//! **The app in a browser's page** instead of a window: what [`crate::event_loop`]
//! and eframe are elsewhere.
//!
//! The program is the same one, built for Emscripten with threads: it has a
//! thread of its own (not the page's, which may never wait), the session's
//! workers are real threads, and files are files, in the page's memory and kept
//! by the browser. So this is only a canvas to draw on and events to hear of.
//! What has to happen on the page's own thread is JavaScript, in `web/window.js`.
//!
//! `web/build.sh` builds it and says what it needs.

mod painter;

pub mod files;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect, ViewportCommand};

use crate::fixture::Shape;
use crate::sidebar::{Dragged, FileKind};
use crate::{app, App};
use painter::Painter;

/// Between two looks at the meters with nothing else to draw.
const TICK: Duration = Duration::from_micros(16_667);
/// How long after its last move the pointer has come to rest: see
/// [`crate::event_loop`], which keeps moves that change nothing the same way.
const REST: Duration = Duration::from_millis(30);

/// What the page tells of. `web/window.js` calls [`heard`] with one of these.
mod says {
    pub const SIZE: c_int = 0;
    pub const MOVED: c_int = 1;
    pub const BUTTON: c_int = 2;
    pub const GONE: c_int = 3;
    pub const WHEEL: c_int = 4;
    pub const KEY: c_int = 5;
    pub const TEXT: c_int = 6;
    pub const PASTE: c_int = 7;
    pub const FOCUS: c_int = 8;
    pub const HOVER: c_int = 9;
    pub const DROP: c_int = 10;
    pub const TOUCH: c_int = 11;
    pub const COPY: c_int = 12;
    pub const CUT: c_int = 13;
    use std::ffi::c_int;
}

extern "C" {
    fn emscripten_set_main_loop(frame: extern "C" fn(), fps: c_int, forever: bool);
    fn emscripten_set_canvas_element_size(canvas: *const c_char, w: c_int, h: c_int) -> c_int;

    fn applause_window_open(heard: extern "C" fn(c_int, f64, f64, c_int, c_int, *const c_char));
    fn applause_window_ready();
    fn applause_window_cursor(css: *const c_char);
    fn applause_window_title(title: *const c_char);
    fn applause_window_unsaved(is: bool);
    fn applause_window_copy(text: *const c_char);
    fn applause_window_visit(url: *const c_char);
}

/// The page's canvas, by the selector Emscripten hands it to this thread under.
const CANVAS: &CStr = c"#canvas";

/// What has happened and has not been drawn yet. Written on the page's thread.
static INBOX: Mutex<Inbox> = Mutex::new(Inbox::new());

/// When a frame was asked for from outside of one, in microseconds after
/// [`began`]. Never is as far off as there is.
static WANTED: AtomicU64 = AtomicU64::new(u64::MAX);

struct Inbox {
    events: Vec<Event>,
    /// Nothing in `events` but moves of the pointer.
    only_moves: bool,
    last: Option<Instant>,
    /// In points, and pixels to one.
    size: (f64, f64, f64),
    modifiers: Modifiers,
    focused: bool,
    pointer: Pos2,
    pressed: bool,
    hovering: usize,
    /// Files let go of over the page, and where.
    dropped: VecDeque<(PathBuf, Pos2)>,
}

impl Inbox {
    const fn new() -> Self {
        Self {
            events: Vec::new(),
            only_moves: true,
            last: None,
            size: (0.0, 0.0, 1.0),
            modifiers: Modifiers::NONE,
            focused: true,
            pointer: Pos2::ZERO,
            pressed: false,
            hovering: 0,
            dropped: VecDeque::new(),
        }
    }

    fn hear(&mut self, kind: c_int, a: f64, b: f64, c: c_int, d: c_int, text: &str) {
        self.last = Some(Instant::now());
        self.only_moves &= kind == says::MOVED;
        if !matches!(
            kind,
            says::SIZE | says::FOCUS | says::GONE | says::HOVER | says::PASTE
        ) {
            self.modifiers = modifiers(d);
        }
        let modifiers = self.modifiers;
        let at = pos2(a as f32, b as f32);
        match kind {
            says::SIZE => self.size = (a, b, f64::from(c) / 1000.0),
            says::MOVED => {
                self.pointer = at;
                self.events.push(Event::PointerMoved(at));
            }
            says::BUTTON => {
                let Some(button) = button(c & 0xff) else {
                    return;
                };
                let pressed = c & 0x100 != 0;
                self.pointer = at;
                self.pressed = pressed;
                self.events.push(Event::PointerButton {
                    pos: at,
                    button,
                    pressed,
                    modifiers,
                });
            }
            says::GONE => self.events.push(Event::PointerGone),
            says::WHEEL => self.events.push(Event::MouseWheel {
                unit: match c {
                    0 => egui::MouseWheelUnit::Point,
                    1 => egui::MouseWheelUnit::Line,
                    _ => egui::MouseWheelUnit::Page,
                },
                delta: vec2(a as f32, b as f32),
                phase: egui::TouchPhase::Move,
                modifiers,
            }),
            says::KEY => {
                // What is printed on it, and where it is.
                let (key, place) = text.split_once('\n').unwrap_or((text, ""));
                let physical_key = named(place);
                if let Some(key) = Key::from_name(key).or(physical_key) {
                    self.events.push(Event::Key {
                        key,
                        physical_key,
                        pressed: c & 1 != 0,
                        repeat: c & 2 != 0,
                        modifiers,
                    });
                }
            }
            says::TEXT => self.events.push(Event::Text(text.into())),
            says::PASTE => self.events.push(Event::Paste(text.replace("\r\n", "\n"))),
            says::COPY => self.events.push(Event::Copy),
            says::CUT => self.events.push(Event::Cut),
            says::FOCUS => {
                self.focused = c != 0;
                self.events.push(Event::WindowFocused(self.focused));
                if !self.focused {
                    self.modifiers = Modifiers::NONE;
                }
            }
            says::HOVER => self.hovering = c as usize,
            says::DROP => {
                self.hovering = 0;
                self.dropped
                    .extend(text.lines().map(|path| (path.into(), at)));
            }
            says::TOUCH => {
                let phase = match c & 0xff {
                    0 => egui::TouchPhase::Start,
                    1 => egui::TouchPhase::Move,
                    2 => egui::TouchPhase::End,
                    _ => egui::TouchPhase::Cancel,
                };
                self.events.push(Event::Touch {
                    device_id: egui::TouchDeviceId(0),
                    id: egui::TouchId((c >> 8) as u64),
                    phase,
                    pos: at,
                    force: None,
                });
            }
            _ => {}
        }
    }
}

/// A key by its place on the keyboard, as a page names it: `KeyA`.
fn named(place: &str) -> Option<Key> {
    let place = match place {
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "NumpadAdd" => "+",
        "NumpadSubtract" => "-",
        "NumpadDecimal" => ".",
        "NumpadDivide" => "/",
        "NumpadEnter" => "Enter",
        _ => place.strip_prefix("Key").unwrap_or(place),
    };
    Key::from_name(place)
}

fn modifiers(bits: c_int) -> Modifiers {
    Modifiers {
        alt: bits & 1 != 0,
        ctrl: bits & 2 != 0,
        shift: bits & 4 != 0,
        mac_cmd: bits & 8 != 0,
        command: bits & 16 != 0,
    }
}

fn button(number: c_int) -> Option<PointerButton> {
    Some(match number {
        0 => PointerButton::Primary,
        1 => PointerButton::Middle,
        2 => PointerButton::Secondary,
        3 => PointerButton::Extra1,
        4 => PointerButton::Extra2,
        _ => return None,
    })
}

extern "C" fn heard(kind: c_int, a: f64, b: f64, c: c_int, d: c_int, text: *const c_char) {
    let text = match text.is_null() {
        true => "".into(),
        // SAFETY: a string of `window.js`'s, there until this returns.
        false => unsafe { CStr::from_ptr(text) }.to_string_lossy(),
    };
    let mut inbox = INBOX.lock().unwrap_or_else(|e| e.into_inner());
    inbox.hear(kind, a, b, c, d, &text);
}

fn c(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// The app and what it is drawn with, on the one thread that touches either.
struct Page {
    ctx: egui::Context,
    app: App,
    painter: Painter,
    began: Instant,
    /// When egui wants its next frame.
    next: Option<Instant>,
    /// When the meters were last looked at, and the app last drawn.
    glanced: Instant,
    drew: Instant,
    /// In pixels.
    size: (i32, i32),
    cursor: egui::CursorIcon,
    unsaved: bool,
    /// Where a file from outside is to be let go of at the next frame.
    carried: Option<Pos2>,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Open the app in the page and return: the page calls for each frame.
///
/// The command line is what `web/index.html` made of the page's address.
pub fn main() {
    let began = Instant::now();
    let given = |flag: &str| std::env::args().any(|a| a == flag);
    let painter = match Painter::new(CANVAS) {
        Ok(painter) => painter,
        // To the console, and `web/index.html` shows it.
        Err(why) => panic!("no graphics to draw with: {why}"),
    };
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(true);
    ctx.set_request_repaint_callback(move |info| {
        let at = (began.elapsed() + info.delay.min(Duration::from_secs(86_400))).as_micros();
        WANTED.fetch_min(at as u64, Ordering::Relaxed);
    });
    app::setup(&ctx);
    let mut app = match () {
        () if given("--big") => App::demo(Shape::big()),
        () if given("--demo") => App::demo(Shape::demo()),
        () if given("--mix") => App::mix(),
        () => App::new(),
    };
    app.session.begin_here();
    app.watched = true;
    app.adopt_machine();
    app.enable_autosave();
    app.enable_audio();

    let now = Instant::now();
    PAGE.set(Some(Page {
        ctx,
        app,
        painter,
        began,
        next: Some(now),
        glanced: now,
        drew: now,
        size: (0, 0),
        cursor: egui::CursorIcon::Default,
        unsaved: false,
        carried: None,
    }));
    // SAFETY: both are functions that last as long as the program.
    unsafe {
        applause_window_open(heard);
        emscripten_set_main_loop(frame, 0, false);
    }
}

/// Called as often as the screen is drawn, by the browser.
extern "C" fn frame() {
    PAGE.with_borrow_mut(|page| {
        if let Some(page) = page {
            page.turn(Instant::now());
        }
    });
}

impl Page {
    /// Draw a frame, if there is any reason to.
    fn turn(&mut self, now: Instant) {
        let input = {
            let mut inbox = INBOX.lock().unwrap_or_else(|e| e.into_inner());
            if inbox.size.0 < 1.0 || inbox.size.1 < 1.0 {
                return;
            }
            if !self.due(now) && !self.moved(&inbox, now) {
                return;
            }
            self.input(&mut inbox, now)
        };
        self.draw(input, now);
    }

    /// Whether a frame is due that nothing the user did has asked for.
    fn due(&mut self, now: Instant) -> bool {
        let at = WANTED.load(Ordering::Relaxed);
        if at <= (now - self.began).as_micros() as u64 {
            WANTED.store(u64::MAX, Ordering::Relaxed);
            return true;
        }
        if self.next.is_some_and(|next| next <= now) {
            return true;
        }
        if self.app.watches() && now >= self.glanced + TICK {
            self.glanced = now;
            let since = (now - self.drew).as_secs_f64();
            return self.app.stirring(self.ctx.input(|i| i.time) + since);
        }
        false
    }

    /// Whether what the user did asks for one. A move of the pointer that
    /// changes nothing waits until it has come to rest.
    fn moved(&self, inbox: &Inbox, now: Instant) -> bool {
        let Some(last) = inbox.last else { return false };
        !inbox.only_moves
            || inbox.pressed
            || now - last >= REST
            || !crate::calm::same(&self.ctx, inbox.pointer)
    }

    fn input(&mut self, inbox: &mut Inbox, now: Instant) -> egui::RawInput {
        let (w, h, scale) = inbox.size;
        let size = ((w * scale).round() as i32, (h * scale).round() as i32);
        if self.size != size {
            self.size = size;
            // SAFETY: a name, and two numbers.
            unsafe { emscripten_set_canvas_element_size(CANVAS.as_ptr(), size.0, size.1) };
        }
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32));
        let mut input = egui::RawInput {
            screen_rect: Some(screen / self.ctx.zoom_factor()),
            max_texture_side: Some(self.painter.max_texture_side()),
            time: Some((now - self.began).as_secs_f64()),
            modifiers: inbox.modifiers,
            events: std::mem::take(&mut inbox.events),
            // A page is not told what is being carried over it, only that
            // something is.
            hovered_files: vec![egui::HoveredFile::default(); inbox.hovering],
            focused: inbox.focused,
            ..Default::default()
        };
        let zoom = self.ctx.zoom_factor();
        if zoom != 1.0 {
            input
                .events
                .iter_mut()
                .for_each(|e| scale_event(e, 1.0 / zoom));
        }
        inbox.only_moves = true;
        inbox.last = None;
        self.carry(inbox, zoom, &mut input.events);
        let view = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        view.native_pixels_per_point = Some(scale as f32);
        view.inner_rect = Some(screen);
        view.focused = Some(inbox.focused);
        input
    }

    /// A file from outside lands as one from the browser at the side does: it is
    /// carried to where it was let go of, and let go of there a frame later. So
    /// whatever takes the one takes the other.
    fn carry(&mut self, inbox: &mut Inbox, zoom: f32, events: &mut Vec<Event>) {
        let again = || WANTED.store(0, Ordering::Relaxed);
        if let Some(pos) = self.carried.take() {
            events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: inbox.modifiers,
            });
            again();
        } else if let Some((path, at)) = inbox.dropped.pop_front() {
            let at = (at.to_vec2() / zoom).to_pos2();
            if let Some(kind) = FileKind::of(&path) {
                events.push(Event::PointerMoved(at));
                egui::DragAndDrop::set_payload(&self.ctx, Dragged::File { path, kind });
                self.carried = Some(at);
            }
            again();
        }
    }

    fn draw(&mut self, input: egui::RawInput, now: Instant) {
        let first = self.ctx.cumulative_frame_nr() == 0;
        let output = self.ctx.run_ui(input, |ui| self.app.frame(ui));
        self.drew = now;
        self.next = None;
        for (id, view) in &output.viewport_output {
            if *id != egui::ViewportId::ROOT {
                continue;
            }
            self.next = now.checked_add(view.repaint_delay);
            for command in &view.commands {
                if let ViewportCommand::Title(title) = command {
                    // SAFETY: a string that is read before this returns.
                    unsafe { applause_window_title(c(title).as_ptr()) };
                }
            }
        }
        let shapes = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.painter.paint(
            self.size,
            output.pixels_per_point,
            &shapes,
            &output.textures_delta,
        );
        self.answer(output.platform_output);
        if first {
            // SAFETY: tells, and passes nothing.
            unsafe { applause_window_ready() };
        }
        files::tend(&self.app);
        let unsaved = self.app.would_lose();
        if self.unsaved != unsaved {
            self.unsaved = unsaved;
            // SAFETY: a yes or a no.
            unsafe { applause_window_unsaved(unsaved) };
        }
    }

    fn answer(&mut self, output: egui::PlatformOutput) {
        if self.cursor != output.cursor_icon {
            self.cursor = output.cursor_icon;
            // SAFETY: a string that is read before this returns.
            unsafe { applause_window_cursor(c(&css(self.cursor)).as_ptr()) };
        }
        for command in output.commands {
            match command {
                // SAFETY: as above, and below.
                egui::OutputCommand::CopyText(text) => unsafe {
                    applause_window_copy(c(&text).as_ptr());
                },
                egui::OutputCommand::OpenUrl(open) => unsafe {
                    applause_window_visit(c(&open.url).as_ptr());
                },
                egui::OutputCommand::CopyImage(_) => {}
            }
        }
    }
}

/// Where an event was, on a page the app has made larger or smaller.
fn scale_event(event: &mut Event, by: f32) {
    match event {
        Event::PointerMoved(pos) | Event::PointerButton { pos, .. } | Event::Touch { pos, .. } => {
            *pos = (pos.to_vec2() * by).to_pos2()
        }
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            ..
        } => *delta *= by,
        _ => {}
    }
}

/// A cursor as a style sheet names it, which is egui's own name for it but for
/// those that point somewhere.
fn css(cursor: egui::CursorIcon) -> String {
    use egui::CursorIcon as C;
    match cursor {
        C::PointingHand => "pointer".into(),
        C::ResizeHorizontal => "ew-resize".into(),
        C::ResizeVertical => "ns-resize".into(),
        C::ResizeNeSw => "nesw-resize".into(),
        C::ResizeNwSe => "nwse-resize".into(),
        C::ResizeEast => "e-resize".into(),
        C::ResizeSouthEast => "se-resize".into(),
        C::ResizeSouth => "s-resize".into(),
        C::ResizeSouthWest => "sw-resize".into(),
        C::ResizeWest => "w-resize".into(),
        C::ResizeNorthWest => "nw-resize".into(),
        C::ResizeNorth => "n-resize".into(),
        C::ResizeNorthEast => "ne-resize".into(),
        C::ResizeColumn => "col-resize".into(),
        C::ResizeRow => "row-resize".into(),
        other => {
            let mut out = String::new();
            for letter in format!("{other:?}").chars() {
                if letter.is_uppercase() && !out.is_empty() {
                    out.push('-');
                }
                out.extend(letter.to_lowercase());
            }
            out
        }
    }
}
