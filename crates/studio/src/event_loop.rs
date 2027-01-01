//! **The event loop**: eframe's, inside one of ours.
//!
//! eframe asks for a redraw and then has the loop turn without a pause until
//! the redraw comes (`ControlFlow::Poll`, `check_redraw_requests` in its
//! `native/run.rs`, 0.35). On Wayland winit holds it back until the compositor
//! wants a frame, as it should. So the loop spun from each frame to the next,
//! and Applause used a whole core whenever anything moved: the pointer, a
//! dragged clip, the playhead. And a compositor wants no frames of a window that
//! is minimised or on another desktop: out of sight it used a core for nothing,
//! and every plugin's editor stood still, because an editor is pumped from a
//! frame and there was none.
//!
//! Both are put right around eframe, which is not changed:
//!
//! - **Told to turn without a pause, the loop sleeps.** A redraw comes as an
//!   event, and any event wakes it.
//! - **An editor on screen is pumped without a frame** while the main window has
//!   none to draw, or has been promised one and not had it for [`GRACE`]. With no
//!   editor on screen nothing wakes the loop.
//! - **The meters and the controls bound to hardware are looked at without a
//!   frame**, and one is drawn if there is anything to show.
//!
//! The same goes for a minimised window on X11, which eframe asks for ten
//! frames a second.
//!
//! - **A move of the pointer that changes nothing draws nothing.** egui draws a
//!   frame for each. One that [`crate::calm`] says would be the same picture is
//!   kept back ([`Held`]) until something else happens or the pointer comes to
//!   rest. Nothing is late for it: any other event takes the move ahead of it, and
//!   a move that changes something is passed on as it comes.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui_wgpu::RenderState;
use eframe::{EframeWinitApplication, UserEvent};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceEvent, DeviceId, ElementState, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand as _;
use winit::window::WindowId;

use crate::app::{App, APP_ID};
use crate::costs::Costs;

/// Between two pumps of an editor, or looks at the meters, with no frame to do
/// it in.
const TICK: Duration = Duration::from_micros(16_667);

/// The same while the pointer is not over the main window, and so may be turning
/// a knob in the editor: some hear of it only when they are pumped, which was
/// every frame of a fast screen.
const QUICK: Duration = Duration::from_millis(7);

/// How long after a frame the next, having been asked for, may take before it is
/// not coming. Longer than a slow frame, so that the two do not both pump.
const GRACE: Duration = Duration::from_millis(50);

/// How long after the last move the pointer has come to rest. A mouse moving at
/// all reports eight times in this.
const REST: Duration = Duration::from_millis(30);

/// How long egui may go without word of a pointer that is moving: well under the
/// half second after which it takes one for still.
const WORD: Duration = Duration::from_millis(250);

/// Open a window around the app `build` makes, and return when it is closed.
/// With `costs`, say what it costs ([`crate::costs`]).
pub fn run(
    options: eframe::NativeOptions,
    costs: bool,
    build: impl FnOnce(&egui::Context, Option<RenderState>) -> App,
) -> eframe::Result<()> {
    let shared = Rc::new(RefCell::new(None));
    let made = Rc::clone(&shared);
    let mut events = EventLoop::with_user_event().build()?;
    // Files dragged over the window, where winit says nothing of them. It has to be gone
    // before the loop is, whose connection to the desktop it listens to.
    #[cfg(target_os = "linux")]
    let listening = Rc::new(RefCell::new(None));
    #[cfg(target_os = "linux")]
    let listens = Rc::clone(&listening);
    let creator: eframe::AppCreator<'_> = Box::new(move |cc| {
        let mut app = build(&cc.egui_ctx, cc.wgpu_render_state.clone());
        app.watched = true;
        #[cfg(target_os = "linux")]
        listens.replace(files_over(cc));
        *made.borrow_mut() = Some(Shared {
            app,
            ctx: cc.egui_ctx.clone(),
            pace: Pace::new(Instant::now()),
            ui: None,
            window: None,
            glanced: Instant::now(),
        });
        Ok(Box::new(Window(made)))
    });
    let mut around = Around {
        eframe: eframe::create_native(APP_ID, options, creator, &events),
        app: Rc::clone(&shared),
        theirs: ControlFlow::Wait,
        focused: None,
        over: false,
        held: Held::nothing(Instant::now()),
        pressed: false,
        drew: false,
        costs: costs.then(|| Costs::new(Instant::now())),
    };
    let ran = events.run_app_on_demand(&mut around);
    #[cfg(target_os = "linux")]
    drop(listening.take());
    ran?;
    let made = shared.borrow().is_some();
    match made {
        true => Ok(()),
        // eframe keeps the reason to itself when it is run like this, and logs
        // it: see `main`.
        false => Err(eframe::Error::AppCreation("no window".into())),
    }
}

/// Be told of files that another program drags over the window, if this is Wayland.
#[cfg(target_os = "linux")]
fn files_over(cc: &eframe::CreationContext<'_>) -> Option<crate::arrivals::wayland::Listening> {
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    use winit::raw_window_handle::{RawDisplayHandle, RawWindowHandle};

    let (display, window) = (cc.display_handle().ok()?, cc.window_handle().ok()?);
    match (display.as_raw(), window.as_raw()) {
        (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) => {
            let heard = crate::arrivals::heard(&cc.egui_ctx);
            let (display, window) = (display.display.as_ptr(), window.surface.as_ptr());
            // SAFETY: both are winit's own, and its loop outlives what this returns: see
            // `run`.
            unsafe { crate::arrivals::wayland::Listening::to(display, window, heard) }
        }
        _ => None,
    }
}

/// The app, which eframe draws and this pumps. One thread, and never both at
/// once.
struct Shared {
    app: App,
    ctx: egui::Context,
    pace: Pace,
    /// What the app's own code took of the frame being drawn, for the costs.
    /// A redraw of a popped-out window only asks for one of the main window,
    /// and leaves this empty.
    ui: Option<Duration>,
    /// The main window, once it has drawn.
    window: Option<WindowId>,
    /// When the meters were last looked at.
    glanced: Instant,
}

impl Shared {
    /// Do what is due without a frame, `coming` being whether one has been asked
    /// for, and say when there will be more to do.
    fn between(
        &mut self,
        now: Instant,
        coming: bool,
        tick: Duration,
        focused: bool,
    ) -> Option<Instant> {
        let mut next = None;
        if self.app.editor_on_screen() {
            if self.pace.pump(now, coming, tick) {
                let since = now - self.pace.drew;
                self.app.away(&self.ctx, since.as_secs_f64(), focused);
            }
            next = Some(self.pace.due(coming, tick));
        }
        if self.app.watches() && !coming {
            if now >= self.glanced + TICK {
                self.glanced = now;
                let since = (now - self.pace.drew).as_secs_f64();
                if self.app.stirring(self.ctx.input(|i| i.time) + since) {
                    self.ctx.request_repaint();
                }
            }
            next = sooner(next, Some(self.glanced + TICK));
        }
        next
    }

    /// Whether the main window would look the same with the pointer at
    /// `position`, in its pixels.
    fn calm(&self, position: PhysicalPosition<f64>) -> bool {
        let scale = self.ctx.viewport_for(egui::ViewportId::ROOT, |v| {
            f64::from(v.input.pixels_per_point())
        });
        let (x, y) = (position.x / scale, position.y / scale);
        crate::calm::same(&self.ctx, egui::pos2(x as f32, y as f32))
    }
}

type Handle = Rc<RefCell<Option<Shared>>>;

/// eframe's side of it.
struct Window(Handle);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if let Some(shared) = &mut *self.0.borrow_mut() {
            let began = Instant::now();
            shared.app.ui(ui, frame);
            let now = Instant::now();
            shared.ui = Some(now - began);
            shared.pace.drew(now);
            shared.window = frame.winit_window().map(|w| w.id());
        }
    }

    fn on_exit(&mut self) {
        if let Some(shared) = &mut *self.0.borrow_mut() {
            shared.app.on_exit();
        }
    }
}

/// When to pump the editors, as opposed to letting a frame do it.
struct Pace {
    /// The last frame, or pump.
    last: Instant,
    /// Whether that was a pump: no frame is coming.
    away: bool,
    /// The last frame.
    drew: Instant,
}

impl Pace {
    fn new(now: Instant) -> Self {
        Self {
            last: now,
            away: false,
            drew: now,
        }
    }

    fn drew(&mut self, now: Instant) {
        *self = Self::new(now);
    }

    /// When the next pump is due, `coming` being whether a frame has been asked
    /// for that would do it.
    fn due(&self, coming: bool, tick: Duration) -> Instant {
        self.last + if coming && !self.away { GRACE } else { tick }
    }

    /// Whether it is, in which case it counts as done.
    fn pump(&mut self, now: Instant, coming: bool, tick: Duration) -> bool {
        let due = now >= self.due(coming, tick);
        if due {
            self.last = now;
            self.away = true;
        }
        due
    }
}

/// A move of the pointer that changes nothing, and has not been passed on.
struct Held<T> {
    kept: Option<(T, Instant)>,
    /// When one last was passed on.
    passed: Instant,
}

impl<T> Held<T> {
    fn nothing(now: Instant) -> Self {
        Self {
            kept: None,
            passed: now,
        }
    }

    /// The pointer moved. The move, if it is to be passed on now; it stands for
    /// any that was kept before it.
    fn moved(&mut self, it: T, calm: bool, now: Instant) -> Option<T> {
        self.kept = Some((it, now));
        match calm {
            true => None,
            false => self.release(now),
        }
    }

    /// Something else is about to happen, and the move was first.
    fn release(&mut self, now: Instant) -> Option<T> {
        let (it, _) = self.kept.take()?;
        self.passed = now;
        Some(it)
    }

    /// A frame is about to be drawn for some other reason. It would look the
    /// same without the move, and passing it on would have egui ask for
    /// another; but now and then it has to hear that the pointer is not still,
    /// or it opens a tooltip under it.
    fn drawing(&mut self, now: Instant) -> Option<T> {
        match now - self.passed >= WORD {
            true => self.release(now),
            false => None,
        }
    }

    /// The pointer has been still a while. A tooltip waits for that, and it is
    /// egui that has to know it.
    fn rested(&mut self, now: Instant) -> Option<T> {
        self.due().filter(|due| *due <= now)?;
        self.release(now)
    }

    fn due(&self) -> Option<Instant> {
        self.kept.as_ref().map(|(_, at)| *at + REST)
    }
}

/// The first of two times, either of which may be never.
fn sooner(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    a.into_iter().chain(b).min()
}

/// How long to sleep, given what eframe asked for and when a pump is due.
fn sleep(theirs: ControlFlow, pump: Option<Instant>) -> ControlFlow {
    match (theirs, pump) {
        (ControlFlow::WaitUntil(a), Some(b)) => ControlFlow::WaitUntil(a.min(b)),
        (ControlFlow::WaitUntil(a), None) => ControlFlow::WaitUntil(a),
        (ControlFlow::Poll | ControlFlow::Wait, Some(b)) => ControlFlow::WaitUntil(b),
        (ControlFlow::Poll | ControlFlow::Wait, None) => ControlFlow::Wait,
    }
}

struct Around<'a> {
    eframe: EframeWinitApplication<'a>,
    app: Handle,
    /// What eframe last asked for, which it has to find as it left it: it says
    /// so only when it changes its mind.
    theirs: ControlFlow,
    /// Which of our windows has the keyboard. The app's own answer is from its
    /// last frame.
    focused: Option<WindowId>,
    /// Whether the pointer is over one of them.
    over: bool,
    /// A move of the pointer over the main window.
    held: Held<(WindowId, WindowEvent)>,
    /// Whether a mouse button is down that egui may not have heard of yet.
    pressed: bool,
    /// Whether a frame was drawn this turn: what is under a pointer whose last
    /// move was kept may be something else by now.
    drew: bool,
    costs: Option<Costs>,
}

impl Around<'_> {
    /// Whether this is a move that would change nothing. Not with a button
    /// down: a drag is passed on as it comes, every point of it.
    fn calm(&self, window: WindowId, event: &WindowEvent) -> bool {
        let WindowEvent::CursorMoved { position, .. } = event else {
            return false;
        };
        let app = self.app.borrow();
        let main = app.as_ref().filter(|s| s.window == Some(window));
        !self.pressed && main.is_some_and(|s| s.calm(*position))
    }

    /// Hand eframe an event, and count it.
    fn pass(&mut self, events: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        let input = matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
        );
        let began = Instant::now();
        self.eframe.window_event(events, window, event);
        self.count(input, began);
    }

    /// Pass on a move that was kept, if it matters now or the pointer is still.
    fn settle(&mut self, events: &ActiveEventLoop) {
        let drew = std::mem::take(&mut self.drew);
        let matters = match &self.held.kept {
            Some(((window, event), _)) => drew && !self.calm(*window, event),
            None => return,
        };
        let now = Instant::now();
        let moved = match matters {
            true => self.held.release(now),
            false => self.held.rested(now),
        };
        if let Some((window, event)) = moved {
            self.pass(events, window, event);
        }
    }

    /// Count an event that has been dealt with, and the frame it drew, if
    /// anybody is counting.
    fn count(&mut self, input: bool, began: Instant) {
        let drawn = self.app.borrow_mut().as_mut().and_then(|s| s.ui.take());
        self.drew |= drawn.is_some();
        let Some(costs) = &mut self.costs else { return };
        if input {
            costs.input(began);
        }
        if let Some(ui) = drawn {
            costs.frame(began, ui, Instant::now());
        }
    }
}

impl ApplicationHandler<UserEvent> for Around<'_> {
    /// The first thing of every turn.
    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        events.set_control_flow(self.theirs);
        self.eframe.new_events(events, cause);
    }

    /// The last.
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(line) = self.costs.as_mut().and_then(|c| c.turn(Instant::now())) {
            eprintln!("{line}");
        }
        self.settle(events);
        self.eframe.about_to_wait(events);
        self.theirs = events.control_flow();
        // Told to turn without a pause, it has been asked for a frame.
        let coming = self.theirs == ControlFlow::Poll;
        let focused = self.focused.is_some();
        let tick = if self.over { TICK } else { QUICK };
        let between = (self.app.borrow_mut().as_mut())
            .and_then(|shared| shared.between(Instant::now(), coming, tick, focused));
        let pump = sooner(between, self.held.due());
        events.set_control_flow(sleep(self.theirs, pump));
    }

    fn window_event(&mut self, events: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::Focused(true) => self.focused = Some(window),
            WindowEvent::Focused(false) | WindowEvent::Destroyed => {
                self.focused = self.focused.filter(|w| *w != window);
            }
            WindowEvent::CursorMoved { .. } => self.over = true,
            WindowEvent::CursorLeft { .. } => self.over = false,
            _ => {}
        }
        let now = Instant::now();
        let first = match event {
            WindowEvent::CursorMoved { .. } => {
                let calm = self.calm(window, &event);
                if let Some((window, event)) = self.held.moved((window, event), calm, now) {
                    self.pass(events, window, event);
                }
                return;
            }
            WindowEvent::RedrawRequested => self.held.drawing(now),
            // X11 says every move twice, and the second time is this.
            WindowEvent::AxisMotion { .. } => None,
            _ => self.held.release(now),
        };
        if let WindowEvent::MouseInput { state, .. } = event {
            self.pressed = state == ElementState::Pressed;
        }
        if let Some((window, moved)) = first {
            self.pass(events, window, moved);
        }
        self.pass(events, window, event);
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.eframe.resumed(events);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: UserEvent) {
        self.eframe.user_event(events, event);
    }

    fn device_event(&mut self, events: &ActiveEventLoop, device: DeviceId, event: DeviceEvent) {
        // The mouse's own account of a move that comes as a `CursorMoved` as
        // well, and egui draws for either. It is for dragging past the edge of
        // the screen.
        if matches!(event, DeviceEvent::MouseMotion { .. }) && !self.pressed {
            return;
        }
        self.eframe.device_event(events, device, event);
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.eframe.suspended(events);
    }

    fn exiting(&mut self, events: &ActiveEventLoop) {
        self.eframe.exiting(events);
    }

    fn memory_warning(&mut self, events: &ActiveEventLoop) {
        self.eframe.memory_warning(events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turn the loop as winit does for `time`, with eframe asking for
    /// `theirs` and frames arriving every `frames`. How often it turned, and
    /// how often the editors were pumped out of a frame.
    fn run(
        time: Duration,
        theirs: ControlFlow,
        editor: bool,
        frames: Option<Duration>,
    ) -> (u32, u32) {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        let (mut now, mut turns, mut pumps) = (start, 0, 0);
        let mut frame = frames.map(|every| start + every);
        while now < start + time && turns < 100_000 {
            turns += 1;
            if frame.is_some_and(|at| at <= now) {
                pace.drew(now);
                frame = frames.map(|every| now + every);
            }
            let mut pump = None;
            if editor {
                let coming = theirs == ControlFlow::Poll;
                pumps += u32::from(pace.pump(now, coming, TICK));
                pump = Some(pace.due(coming, TICK));
            }
            let wake = match sleep(theirs, pump) {
                ControlFlow::Poll => Some(now),
                ControlFlow::Wait => None,
                ControlFlow::WaitUntil(at) => Some(at),
            };
            let wake = [wake, frame].into_iter().flatten().min();
            now = wake.unwrap_or(start + time);
        }
        (turns, pumps)
    }

    const SECOND: Duration = Duration::from_secs(1);

    /// A mouse that reports a thousand times a second, for a second, over a
    /// place where its moves are `calm` or not, with a frame now and then for
    /// some other reason. How many of its moves egui hears of by the end, and
    /// how many once it has come to rest.
    fn flood(calm: bool, frames: Option<u32>) -> (u32, u32) {
        let start = Instant::now();
        let mut held = Held::nothing(start);
        let (mut heard, mut last) = (0, 0);
        for ms in 1..=1000u32 {
            let now = start + Duration::from_millis(ms.into());
            heard += u32::from(held.moved(ms, calm, now).is_some());
            if frames.is_some_and(|every| ms % every == 0) {
                heard += u32::from(held.drawing(now).is_some());
            }
            assert!(held.rested(now).is_none(), "not while it moves");
            last = ms;
        }
        let moving = heard;
        for ms in 1001..=1100u32 {
            if let Some(at) = held.rested(start + Duration::from_millis(ms.into())) {
                assert_eq!(at, last, "where it ended up");
                heard += 1;
            }
        }
        (moving, heard)
    }

    #[test]
    fn a_flood_of_moves_over_nothing_is_one_move_once_it_is_over() {
        assert_eq!(flood(true, None), (0, 1));
        // Drawing sixty times a second, for the playhead: a few, for tooltips.
        let (moving, _) = flood(true, Some(16));
        assert!((3..=4).contains(&moving), "{moving}");
    }

    #[test]
    fn a_move_that_changes_something_is_never_kept() {
        assert_eq!(flood(false, None), (1000, 1000));
        let now = Instant::now();
        let mut held = Held::nothing(now);
        assert_eq!(held.moved(1, true, now), None);
        assert_eq!(
            held.moved(2, false, now),
            Some(2),
            "and stands for the last"
        );
        assert_eq!(held.release(now), None);
        // A press goes after the move that brought the pointer to it.
        assert_eq!(held.moved(3, true, now), None);
        assert_eq!(held.release(now), Some(3));
    }

    #[test]
    fn a_redraw_that_does_not_come_is_not_waited_for_awake() {
        // What eframe leaves behind when the window is minimised.
        assert_eq!(run(SECOND, ControlFlow::Poll, false, None), (1, 0));
        assert_eq!(run(SECOND, ControlFlow::Wait, false, None), (1, 0));
    }

    /// What a whole core went on while the pointer moved, a clip was dragged or
    /// the song played: eframe would have the loop turn from one frame to the
    /// next.
    #[test]
    fn between_two_frames_the_loop_sleeps() {
        for hz in [60, 180] {
            let (turns, _) = run(SECOND, ControlFlow::Poll, false, Some(SECOND / hz));
            assert!(turns <= hz + 2, "{hz}: {turns} turns");
        }
    }

    #[test]
    fn an_editor_is_pumped_sixty_times_a_second_with_no_frame_to_do_it_in() {
        let (turns, pumps) = run(SECOND, ControlFlow::Poll, true, None);
        assert!((56..=61).contains(&pumps), "{pumps}");
        assert!(turns <= pumps + 2, "{turns} turns");
    }

    #[test]
    fn an_editor_does_not_need_the_main_window_to_draw() {
        // Nothing asked for: nothing is happening over there.
        let (turns, pumps) = run(SECOND, ControlFlow::Wait, true, None);
        assert!((58..=61).contains(&pumps), "{pumps}");
        assert!(turns <= pumps + 2, "{turns} turns");
    }

    #[test]
    fn a_knob_in_an_editor_is_heard_of_within_a_frame_of_a_fast_screen() {
        let now = Instant::now();
        let mut pace = Pace::new(now);
        // The song plays, and its frames are further apart than that.
        assert!(pace.due(false, QUICK) < now + crate::pace::STEP);
        assert!(pace.pump(now + QUICK, false, QUICK));
        assert!(QUICK <= SECOND / 140);
    }

    #[test]
    fn while_frames_come_they_do_the_pumping() {
        for hz in [30, 60, 144] {
            let frames = SECOND / hz;
            let (turns, pumps) = run(SECOND, ControlFlow::Poll, true, Some(frames));
            assert_eq!(pumps, 0, "{hz}");
            assert!(turns <= hz + 2, "{hz}: {turns} turns");
        }
        // A covered window may be given one now and then, which is not enough.
        let (_, pumps) = run(SECOND, ControlFlow::Poll, true, Some(SECOND / 2));
        assert!(pumps > 50, "{pumps}");
    }

    #[test]
    fn what_eframe_is_waiting_for_still_wakes_it() {
        let now = Instant::now();
        let (soon, late) = (now + TICK, now + SECOND);
        for (theirs, pump, want) in [
            (soon, Some(late), soon),
            (late, Some(soon), soon),
            (late, None, late),
        ] {
            let got = sleep(ControlFlow::WaitUntil(theirs), pump);
            assert_eq!(got, ControlFlow::WaitUntil(want));
        }
    }
}
