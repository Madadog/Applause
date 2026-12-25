//! **The app with no window** — what `--script` runs in, so a check of the GUI
//! never puts anything on the person's screen.
//!
//! eframe is a window, an event loop and a swap chain around `App::frame`. A
//! script needs none of them: its input comes from [`crate::qa`] and its
//! screenshots were always drawn offscreen. So this is the loop alone. Each
//! turn hands egui an empty input of the size the window would have had, draws
//! the app, keeps the renderer's textures up to date and does what the app
//! asked of its window, where that means something here (a size, a close).
//!
//! The popped-out mixer and roll are egui *viewports*, which eframe gives a
//! window each. Here each is a size and a pass of its own inside the main
//! one's, exactly as eframe nests them, so a script reaches them as before.
//!
//! **Nothing can open a window by accident**, because the binary takes the
//! display out of the environment first ([`crate::backend::leave_the_desktop`]):
//! a plugin's own editor included, which has nowhere to be and gets our
//! parameter sliders instead. A script about a plugin's own editor needs a
//! display, so it names a private one (`APPLAUSE_QA_DISPLAY`) or asks to be
//! shown (`--show`).
//!
//! Frames run as fast as they draw, not at sixty a second, so a script takes
//! its `wait`s and little more. The clock is the real one: a plugin scan or a
//! waveform summary on another thread takes the time it takes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{self, RenderState};
use egui::{
    vec2, Context, FullOutput, RawInput, Rect, Vec2, ViewportCommand, ViewportEvent, ViewportId,
    ViewportInfo,
};

use crate::qa::Link;
use crate::App;

/// The least time a frame takes. Without one, an app waiting for something
/// off-thread would spin a core.
const FRAME: Duration = Duration::from_millis(2);

/// The size a popped-out window gets when it does not ask for one.
const DEFAULT_SIZE: Vec2 = vec2(900.0, 600.0);

/// What each window is: its size, and what happened to it since its last pass.
struct Windows {
    scale: f32,
    began: Instant,
    size: HashMap<ViewportId, Vec2>,
    events: HashMap<ViewportId, Vec<ViewportEvent>>,
}

impl Windows {
    /// The input window `id` starts its next pass with: nothing but its size,
    /// the time, and the news that it has the keyboard.
    fn input(&mut self, id: ViewportId) -> RawInput {
        let size = self.size[&id];
        let viewports = self
            .size
            .iter()
            .map(|(&v, &size)| {
                let rect = Rect::from_min_size(Default::default(), size);
                let info = ViewportInfo {
                    native_pixels_per_point: Some(self.scale),
                    inner_rect: Some(rect),
                    outer_rect: Some(rect),
                    focused: Some(v == id),
                    events: match v == id {
                        true => self.events.remove(&v).unwrap_or_default(),
                        false => Vec::new(),
                    },
                    ..Default::default()
                };
                (v, info)
            })
            .collect();
        RawInput {
            viewport_id: id,
            viewports,
            screen_rect: Some(Rect::from_min_size(Default::default(), size)),
            time: Some(self.began.elapsed().as_secs_f64()),
            focused: true,
            ..Default::default()
        }
    }

    /// Do what `output` asked of its windows. Returns whether the main one is
    /// to go: a close that the app's next pass did not take back.
    fn obey(&mut self, output: &FullOutput, closing: &mut bool) -> bool {
        let was_closing = std::mem::take(closing);
        let mut kept = false;
        for (&id, out) in &output.viewport_output {
            for cmd in &out.commands {
                match cmd {
                    ViewportCommand::InnerSize(size) => {
                        self.size.insert(id, *size);
                    }
                    ViewportCommand::Close => {
                        self.events
                            .entry(id)
                            .or_default()
                            .push(ViewportEvent::Close);
                        *closing |= id == ViewportId::ROOT;
                    }
                    ViewportCommand::CancelClose => kept |= id == ViewportId::ROOT,
                    _ => {}
                }
            }
        }
        was_closing && !kept
    }
}

/// Give the renderer this pass's new textures, and take back the old ones.
/// Nothing is drawn: only a `shot` draws, and it has to find the font atlas.
fn keep_textures(render: &RenderState, output: &FullOutput) {
    let mut renderer = render.renderer.write();
    for (id, delta) in &output.textures_delta.set {
        renderer.update_texture(&render.device, &render.queue, *id, delta);
    }
    for id in &output.textures_delta.free {
        renderer.free_texture(id);
    }
}

/// A renderer with no surface to present to.
fn renderer() -> Result<RenderState, String> {
    let config = egui_wgpu::WgpuConfiguration {
        wgpu_setup: egui_wgpu::WgpuSetup::without_display_handle(),
        ..Default::default()
    };
    let instance = pollster::block_on(config.wgpu_setup.new_instance());
    pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        egui_wgpu::RendererOptions::default(),
    ))
    .map_err(|e| format!("no graphics to draw with: {e}"))
}

/// Run the app until its script is over or it closes itself.
///
/// `size` is the window's, in points, at `scale` pixels to the point. `build`
/// makes the app, given what eframe would have given it.
pub fn run(
    size: Vec2,
    scale: f32,
    link: Arc<Mutex<Link>>,
    build: impl FnOnce(&Context, Option<RenderState>) -> App,
) -> Result<(), String> {
    let render = renderer()?;
    let ctx = Context::default();
    let windows = Rc::new(RefCell::new(Windows {
        scale,
        began: Instant::now(),
        size: HashMap::from([(ViewportId::ROOT, size)]),
        events: HashMap::new(),
    }));

    ctx.set_embed_viewports(false);
    {
        let (windows, render) = (Rc::clone(&windows), render.clone());
        Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            // No borrow is held across the pass: it may open another window.
            let input = {
                let mut w = windows.borrow_mut();
                w.size
                    .entry(id)
                    .or_insert(viewport.builder.inner_size.unwrap_or(DEFAULT_SIZE));
                w.input(id)
            };
            let output = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
            keep_textures(&render, &output);
            windows.borrow_mut().obey(&output, &mut false);
        });
    }

    let mut app = build(&ctx, Some(render.clone()));
    let mut closing = false;
    loop {
        let began = Instant::now();
        let input = windows.borrow_mut().input(ViewportId::ROOT);
        let output = ctx.run_ui(input, |ui| app.frame(ui));
        keep_textures(&render, &output);
        let gone = windows.borrow_mut().obey(&output, &mut closing);
        if gone || link.lock().unwrap_or_else(|e| e.into_inner()).finished {
            break;
        }
        std::thread::sleep(FRAME.saturating_sub(began.elapsed()));
    }
    eframe::App::on_exit(&mut app);
    Ok(())
}
