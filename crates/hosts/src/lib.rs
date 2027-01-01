//! **Audio plugin hosting for CLAP, VST3 and LV2 — behind one trait.**
//!
//! Scan the system for plugins, instantiate one, run it, read and write its
//! parameters and state, and open its GUI. Whatever format it turned out to
//! be, what you get back is a [`Box<dyn Plugin>`](applause_plugin::Plugin) —
//! your audio code cannot tell the three apart, and neither can Applause's
//! mixer, which is what this crate was built for.
//!
//! ```no_run
//! # fn main() -> Result<(), String> {
//! for desc in applause_hosts::scan_all() {
//!     println!("{} — {} ({:?})", desc.name, desc.vendor, desc.kind);
//! }
//!
//! let desc = &applause_hosts::scan_all()[0];
//! let mut inst = applause_hosts::instantiate_desc(desc, 48_000.0, 512)?;
//! let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
//! inst.plugin.process(&mut l, &mut r, &[]);
//! # Ok(())
//! # }
//! ```
//!
//! # The two halves of a plugin
//!
//! Hosting has an awkward shape that this crate makes explicit rather than
//! hiding. A live plugin is **two objects with different thread affinities**:
//!
//! * the **processor** — `Box<dyn Plugin>`, `Send`, handed to the audio
//!   thread and run in the callback;
//! * the **handle** — [`PluginHandle`], which is *not* `Send` for CLAP (the
//!   format's main-thread contract) and holds COM references for VST3. A
//!   frontend must park it on the main thread for as long as the plugin
//!   lives; it is what GUI open/close and state save/load go through.
//!
//! [`instantiate_desc`] and [`instantiate_plugin_ref`] return both, in
//! [`Instantiated`]. [`instantiate`] is the convenience entry that drops the
//! handle for callers that never need a GUI or state capture.
//!
//! # Keys, not handles
//!
//! A [`PluginKey`] (host-side, from a picker) or an
//! [`applause_plugin::PluginRef`] (serializable, from a saved document) names
//! a plugin without hosting it. That separation is what lets a document model
//! reference plugins while building with every format feature switched off —
//! and it is why this crate is the *only* place a hosting dependency appears.
//!
//! # Features
//!
//! `clap`, `vst3`, `lv2` — each pulls in that format's backend, and each is
//! off by default. With all three off, the crate still builds and hosts the
//! built-ins, so a downstream crate can compile format-free.
//!
//! # Platform
//!
//! Linux/X11 is what's exercised. Plugin GUIs use X11 embedding (VST3
//! `IPlugView` + `IRunLoop`; LV2 X11UI); Wayland is a known follow-up.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use std::path::PathBuf;

use applause_plugin::{BuiltinId, ParamInfo, Plugin, PluginKind, PluginRef};
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
use applause_plugin::Out;

pub mod apart;
#[cfg(feature = "clap")]
pub mod clap_host;
#[cfg(feature = "clap")]
mod clap_ports;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
mod clean;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
mod ending;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
mod held;
#[cfg(feature = "lv2")]
pub mod lv2_host;
#[cfg(feature = "lv2")]
mod lv2_lent;
#[cfg(feature = "lv2")]
mod lv2_link;
#[cfg(feature = "lv2")]
mod lv2_state;
#[cfg(feature = "lv2")]
pub mod lv2_ui;
#[cfg(any(feature = "lv2", feature = "vst3"))]
mod mirror;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
mod numbers;
#[cfg(any(feature = "clap", feature = "lv2"))]
mod search_path;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
mod shown;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
mod song;
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
pub mod trial;
#[cfg(feature = "vst3")]
mod vst3_end;
#[cfg(feature = "vst3")]
pub mod vst3_host;
#[cfg(feature = "vst3")]
mod vst3_link;
#[cfg(feature = "vst3")]
mod vst3_notes;

/// Counts for the tests that hold the audio thread's ends of those wires to
/// allocating nothing.
#[cfg(test)]
#[global_allocator]
static ALLOC: applause_rt::alloc::CountingAllocator =
    applause_rt::alloc::CountingAllocator::system();

mod soundfonts;
pub use soundfonts::{soundfont_dirs, soundfonts, soundfonts_in};

// --- the format-independent offer/park types --------------------------------

/// How to instantiate a plugin the UI offered. Mirrors [`PluginRef`] (the
/// serialized model key) but is the host-side currency a picker hands around.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PluginKey {
    Builtin(BuiltinId),
    Clap { bundle: PathBuf, id: String },
    Lv2 { uri: String },
    Vst3 { module: PathBuf, uid: String },
    SoundFont { path: PathBuf },
}

impl PluginKey {
    /// The serializable form of this key — what a *command* carries.
    ///
    /// A picker offers a [`PluginDesc`], and inserting one has to name the
    /// plugin in something the document can hold and a project can be saved
    /// with. The two enums are deliberately the same shape (see the type's own
    /// note), so this is the whole of the crossing and it belongs here rather
    /// than being written out again by every caller that owns a picker.
    pub fn plugin_ref(&self) -> PluginRef {
        match self {
            PluginKey::Builtin(id) => PluginRef::Builtin(*id),
            PluginKey::Clap { bundle, id } => PluginRef::Clap {
                bundle: bundle.clone(),
                id: id.clone(),
            },
            PluginKey::Lv2 { uri } => PluginRef::Lv2 { uri: uri.clone() },
            PluginKey::Vst3 { module, uid } => PluginRef::Vst3 {
                module: module.clone(),
                uid: uid.clone(),
            },
            PluginKey::SoundFont { path } => PluginRef::SoundFont { path: path.clone() },
        }
    }

    /// The way back: a saved or transmitted [`PluginRef`] as a host-side key.
    ///
    /// The crossing [`plugin_ref`](Self::plugin_ref) makes has a return leg now
    /// that a scan can happen in **another process** — `applause-scan` sends a
    /// child's findings home as `PluginRef`s, because that is the half of the
    /// pair that serializes, and the parent turns them back into descs here. A
    /// round trip through the two is lossless, which is a property the tests at
    /// the bottom of this file hold to.
    pub fn from_ref(r: &PluginRef) -> Self {
        match r {
            PluginRef::Builtin(id) => PluginKey::Builtin(*id),
            PluginRef::Clap { bundle, id } => PluginKey::Clap {
                bundle: bundle.clone(),
                id: id.clone(),
            },
            PluginRef::Lv2 { uri } => PluginKey::Lv2 { uri: uri.clone() },
            PluginRef::Vst3 { module, uid } => PluginKey::Vst3 {
                module: module.clone(),
                uid: uid.clone(),
            },
            PluginRef::SoundFont { path } => PluginKey::SoundFont { path: path.clone() },
        }
    }
}

/// A plugin the UI can offer in a picker.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PluginDesc {
    pub key: PluginKey,
    pub name: String,
    pub vendor: String,
    pub kind: PluginKind,
}

/// The main-thread half of a hosted plugin, parked by the frontend for the
/// plugin's lifetime. CLAP handles are `!Send` (clack's main-thread contract);
/// VST3 handles hold COM refs used for save-time state capture. An LV2 plugin
/// has no state chunk (its state *is* its control ports, mirrored in the model)
/// but it does have an editor, and an editor is a main-thread object — so it is
/// parked here too, and the frontend has one kind of thing to keep.
pub enum PluginHandle {
    #[cfg(feature = "clap")]
    Clap(crate::clap_host::ClapHandle),
    #[cfg(feature = "vst3")]
    Vst3(crate::vst3_host::Vst3Handle),
    /// The plugin's URI, plus its X11 UI once one is open. An LV2 UI is
    /// instantiated from the *URI*, not from the running instance (see
    /// [`lv2_ui`]), which is why this variant holds no instance — only `link`,
    /// the near end of the wire to it, and `desk`, where an editor that insists
    /// on the instance itself can borrow it.
    #[cfg(feature = "lv2")]
    Lv2 {
        uri: String,
        ui: Option<crate::lv2_ui::Lv2UiHandle>,
        link: std::sync::Arc<crate::lv2_link::UiEnd>,
        desk: std::sync::Arc<crate::lv2_lent::Desk<livi::Instance>>,
    },
    /// Any of them, in a process of its own.
    Apart(apart::ApartHandle),
}

/// Where a plugin's editor lives, which decides what the host must build
/// before it can be opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuiHome {
    /// The plugin owns a top-level window. The host provides nothing and gets
    /// told when the user closes it.
    Floating,
    /// The plugin draws into a window the host provides, and the host owns that
    /// window's title bar, size and close button.
    Embedded,
}

/// The host window an embedded editor is opened into: an X11 window id, and
/// the scale the host is drawing at.
///
/// A plain integer rather than a `raw-window-handle` type on purpose — this is
/// what crosses from a frontend, through the session, to here, and a number
/// keeps every layer in between free of a windowing dependency.
#[derive(Clone, Copy, Debug)]
pub struct HostWindow {
    pub x11: std::os::raw::c_ulong,
    pub scale: Option<f64>,
}

/// What one tick of an open editor reported. Every field is something the host
/// must act on, and all three formats can produce all three.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct GuiTick {
    /// The editor says it is done: a floating window the user closed, or a UI
    /// that asked to go away. The host tears it down.
    pub closed: bool,
    /// The editor wants its host window this big (physical pixels).
    pub resize: Option<(u32, u32)>,
    /// Parameters the user moved *in the editor*: `(param id, value)` in the
    /// plugin's own units. These have not reached the document — the host turns
    /// them into edits, or the project saves without them.
    ///
    /// VST3 and LV2 fill this from their handles, on the main thread. CLAP's
    /// arrive by a different road (see [`PluginHandle::pump_gui`]) and are
    /// merged in by `applause_session`, so a consumer of this field does not
    /// have to know which format it is looking at.
    pub edits: Vec<(u32, f64)>,
    /// The plugin says that its parameters are not at what they were, without
    /// saying at what: it has loaded a preset. For the session, which answers
    /// it with `values`, as it does `latency`: a frontend sees none of the three.
    pub stale: bool,
    /// Where parameters were found to be, for that.
    pub values: Vec<(u32, f64)>,
    /// What the plugin's latency is, if it says that it is another.
    pub latency: Option<u32>,
}

impl GuiTick {
    /// Nothing happened — the common case, and the answer for a handle with no
    /// editor open.
    fn quiet() -> Self {
        Self::default()
    }
}

/// Take apart a plugin that has been let go of, if one is due to be. On the
/// thread that makes them, every frame: that is the only one it can be done on.
pub fn tidy() {
    #[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
    ending::tidy();
}

/// End the program here, with `status`, when everything that matters is done.
///
/// For a `main` to end with instead of returning. Returning runs the static
/// destructors of every plugin library that was ever loaded, with whatever
/// order and threads are left, and some abort there or never finish: the work
/// is saved, and the program still ends as a crash.
pub fn leave(status: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    // SAFETY: takes a status and does not return.
    unsafe { libc::_exit(status) }
}

impl PluginHandle {
    /// The CLAP handle inside, if this is a CLAP plugin's handle (borrow form,
    /// for the frontend's parked-handle maps and GUI plumbing).
    #[cfg(feature = "clap")]
    pub fn as_clap_mut(&mut self) -> Option<&mut crate::clap_host::ClapHandle> {
        #[allow(unreachable_patterns, irrefutable_let_patterns)] // other variants are feature-gated
        if let PluginHandle::Clap(h) = self {
            return Some(h);
        }
        #[allow(unreachable_code)]
        None
    }

    /// The CLAP handle inside, by value.
    #[cfg(feature = "clap")]
    pub fn into_clap(self) -> Option<crate::clap_host::ClapHandle> {
        #[allow(unreachable_patterns, irrefutable_let_patterns)]
        if let PluginHandle::Clap(h) = self {
            return Some(h);
        }
        #[allow(unreachable_code)]
        None
    }

    /// The VST3 handle inside, by value.
    #[cfg(feature = "vst3")]
    pub fn into_vst3(self) -> Option<crate::vst3_host::Vst3Handle> {
        #[allow(unreachable_patterns, irrefutable_let_patterns)]
        if let PluginHandle::Vst3(h) = self {
            return Some(h);
        }
        #[allow(unreachable_code)]
        None
    }

    // --- the editor, in one shape for all three formats ---------------------
    //
    // Everything above this line is format-specific by necessity. Everything
    // below it deliberately is not: a caller that has to ask "is this a VST3?"
    // before it can open a window is a caller that will get it wrong for the
    // format added next, and the session above this crate is not allowed to
    // ask in the first place.

    /// Where this plugin's editor wants to live — or why it has none.
    ///
    /// Asked *before* anything is opened, because the answer decides whether
    /// the host has to build a window first. CLAP negotiates (some plugins own
    /// their window, most want ours); VST3 and LV2 X11 UIs always want ours.
    pub fn gui_home(&mut self) -> Result<GuiHome, String> {
        #[allow(unreachable_patterns)] // `_` is the no-hosting-features fallback
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => {
                if !h.has_gui() {
                    return Err("this plugin has no editor".into());
                }
                h.plan_gui().map(|p| {
                    if p.floating {
                        GuiHome::Floating
                    } else {
                        GuiHome::Embedded
                    }
                })
            }
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => {
                if h.has_gui() {
                    Ok(GuiHome::Embedded)
                } else {
                    Err("this plugin has no editor".into())
                }
            }
            #[cfg(feature = "lv2")]
            PluginHandle::Lv2 { uri, .. } => {
                crate::lv2_ui::x11_ui_home(uri).map(|()| GuiHome::Embedded)
            }
            PluginHandle::Apart(h) => h.gui_home(),
            _ => Err("this build cannot open that plugin's editor".into()),
        }
    }

    /// Open the editor, into `window` when [`gui_home`](Self::gui_home) said
    /// [`GuiHome::Embedded`]. Returns the size the plugin asked to be, if it
    /// asked — the host resizes its window to match, or the editor is clipped.
    ///
    /// `initial` seeds a UI that cannot read the running instance for itself
    /// (LV2: the UI is a separate library that knows only the URI), so the
    /// knobs come up where the document says they are rather than at the
    /// plugin's defaults.
    ///
    /// Idempotent: opening an already-open editor is `Ok(None)`. A *hidden*
    /// embedded editor is re-shown rather than rebuilt — see
    /// [`hide_gui`](Self::hide_gui) for why that distinction is load-bearing.
    ///
    /// # Safety
    ///
    /// Safe to call, but `window.x11` must name a live X11 window that outlives
    /// the editor: the plugin parents a child into it and will draw into it
    /// until [`close_gui`](Self::close_gui). Destroying it first is a use-after-
    /// free inside somebody else's toolkit.
    pub fn open_gui(
        &mut self,
        window: Option<HostWindow>,
        title: &str,
        initial: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        #[allow(irrefutable_let_patterns)] // in a build that hosts no format
        if let PluginHandle::Apart(h) = self {
            return h.open_gui(window, title, initial); // the rest is done there
        }
        #[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
        if window.is_some() {
            numbers::fresh();
        }
        let size = self.open_gui_in(window, title, initial)?;
        #[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
        if let Some(w) = window {
            numbers::note(w.x11 as u32);
            shown::opened(w.x11 as u32);
        }
        Ok(size)
    }

    #[allow(unused_variables)] // every parameter is consumed only by a format arm
    fn open_gui_in(
        &mut self,
        window: Option<HostWindow>,
        title: &str,
        initial: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => {
                if h.show_gui() {
                    return Ok(None); // hidden-and-reused, not rebuilt
                }
                let plan = h.plan_gui()?;
                if plan.floating {
                    return h.open_gui_floating(plan, title).map(|()| None);
                }
                let w = window.ok_or("this editor needs a window to draw into")?;
                // SAFETY: the caller's contract, above — `w.x11` is live and
                // outlives the editor.
                unsafe { h.open_gui_embedded(plan, w.x11, w.scale) }
                    .map(|size| size.map(|s| (s.width, s.height)))
            }
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => {
                let w = window.ok_or("this editor needs a window to draw into")?;
                // SAFETY: as above.
                unsafe { h.open_gui_embedded(w.x11, w.scale) }
            }
            #[cfg(feature = "lv2")]
            PluginHandle::Lv2 {
                uri,
                ui,
                link,
                desk,
            } => {
                if ui.is_some() {
                    return Ok(None);
                }
                let w = window.ok_or("this editor needs a window to draw into")?;
                // SAFETY: as above.
                let (handle, size) =
                    unsafe { crate::lv2_ui::open_x11_ui(uri, w.x11, initial, link, desk) }?;
                *ui = Some(handle);
                Ok(size)
            }
            _ => Err("this build cannot open that plugin's editor".into()),
        }
    }

    /// Whether an editor is open **and on screen**. A hidden-and-kept embedded
    /// editor is not: nothing is visible, and the host window is unmapped.
    pub fn gui_visible(&self) -> bool {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => h.gui_visible(),
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => h.gui_open(),
            #[cfg(feature = "lv2")]
            PluginHandle::Lv2 { ui, .. } => ui.is_some(),
            PluginHandle::Apart(h) => h.gui_visible(),
            _ => false,
        }
    }

    /// Hide an embedded editor without destroying it, for a host that is about
    /// to unmap its window.
    ///
    /// Returns whether anything was hidden — `false` means the caller must
    /// [`close_gui`](Self::close_gui) instead. Closing by `destroy` and
    /// reopening by `create` leaves several CLAP plugins drawing nothing at all
    /// into the new window, so the close path hides and the reopen path shows,
    /// and a real destroy happens only when the plugin itself goes away.
    pub fn hide_gui(&mut self) -> bool {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => h.hide_gui(),
            PluginHandle::Apart(h) => h.hide_gui(),
            // VST3 and LV2 have no such call: their editors are destroyed and
            // built again. See [`numbers`] for what keeps those from coming up
            // blank.
            _ => false,
        }
    }

    /// Destroy the editor's resources. Idempotent, and safe at teardown — a
    /// plugin's GUI must go before its instance does.
    pub fn close_gui(&mut self) {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => h.close_gui(),
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => h.close_gui(),
            #[cfg(feature = "lv2")]
            PluginHandle::Lv2 { ui, .. } => {
                if let Some(mut ui) = ui.take() {
                    ui.close();
                }
            }
            PluginHandle::Apart(h) => h.close_gui(),
            _ => {}
        }
    }

    /// Drive an open editor for one host tick, and collect what it did.
    ///
    /// **Must be called every frame while an editor is open.** A plugin GUI
    /// runs its own event loop through host-provided timers and file
    /// descriptors; a host that stops pumping is a plugin GUI that stops
    /// redrawing.
    ///
    /// CLAP contributes no [`edits`](GuiTick::edits) **here**, and that is a
    /// statement about this function rather than about CLAP: a CLAP plugin
    /// reports its own parameter changes on the *audio* thread's output event
    /// queue, which no main-thread handle can reach. They are collected where
    /// they arrive — [`Plugin::take_param_edits`], drained by the engine after
    /// every block — and rejoin the other formats' at the session, which merges
    /// both into one [`GuiTick`] so a frontend has one rule.
    ///
    /// [`Plugin::take_param_edits`]: applause_plugin::Plugin::take_param_edits
    pub fn pump_gui(&mut self) -> GuiTick {
        let tick = self.pump_gui_in();
        #[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
        shown::tick();
        tick
    }

    fn pump_gui_in(&mut self) -> GuiTick {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => GuiTick {
                closed: h.pump_gui(),
                resize: h.take_requested_resize(),
                stale: h.take_stale(),
                latency: h.take_latency(),
                ..GuiTick::default()
            },
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => {
                h.pump_gui();
                GuiTick {
                    closed: false,
                    resize: h.take_requested_resize(),
                    edits: h.take_gui_edits(),
                    stale: h.take_stale(),
                    latency: h.take_latency(),
                    ..GuiTick::default()
                }
            }
            #[cfg(feature = "lv2")]
            PluginHandle::Lv2 { ui: Some(ui), .. } => GuiTick {
                closed: ui.idle(),
                resize: ui.take_requested_resize(),
                edits: ui
                    .take_writes()
                    .into_iter()
                    .map(|(id, v)| (id, v as f64))
                    .collect(),
                ..GuiTick::default()
            },
            PluginHandle::Apart(h) => h.pump_gui(),
            _ => GuiTick::quiet(),
        }
    }

    /// What a CLAP plugin calls its notes. Nothing for the other formats, which
    /// this does not ask.
    pub fn note_names(&mut self) -> Vec<(u8, String)> {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => h.note_names(),
            PluginHandle::Apart(h) => h.note_names(),
            _ => Vec::new(),
        }
    }

    /// What a CLAP plugin says its parameters are, each at its default. `None`
    /// for the other formats, whose running half has the list
    /// ([`Plugin::params`]).
    ///
    /// Ask after a state chunk has been loaded.
    pub fn param_list(&mut self) -> Option<Vec<ParamInfo>> {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => Some(h.param_list()),
            PluginHandle::Apart(h) => h.param_list(),
            _ => None,
        }
    }

    /// Read what the plugin's parameters are at now into the `value`s of
    /// `params`, skipping those `skip` names. Stops once it is `until`, having
    /// read one at least; returns how many it got through, for the caller to
    /// come back for the rest.
    ///
    /// The running half of a VST3 plugin has the values from before a state
    /// chunk was loaded, and of a CLAP plugin none. LV2 has no chunk, so what
    /// came with the list is right.
    #[allow(unused_variables)]
    pub fn read_params(
        &mut self,
        params: &mut [ParamInfo],
        skip: &dyn Fn(u32) -> bool,
        until: std::time::Instant,
    ) -> usize {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "clap")]
            PluginHandle::Clap(h) => h.read_params(params, skip, until),
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => h.read_params(params, skip),
            PluginHandle::Apart(h) => h.read_params(params, skip, until),
            _ => params.len(),
        }
    }

    /// Tell an editor the host moved a parameter: an undo, the generic
    /// editor, another client. Not an automation lane, which moves it on the
    /// audio thread: that comes back from the plugin itself at the next
    /// [`pump_gui`](Self::pump_gui).
    ///
    /// An LV2 UI and a VST3 controller each keep values of their own and need
    /// telling. A CLAP editor reads its own instance.
    #[allow(unused_variables)]
    pub fn push_param(&mut self, param: u32, value: f32) {
        #[allow(unreachable_patterns)]
        match self {
            #[cfg(feature = "lv2")]
            PluginHandle::Lv2 { ui: Some(ui), .. } => ui.push_param(param, value),
            #[cfg(feature = "vst3")]
            PluginHandle::Vst3(h) => h.push_param(param, value),
            PluginHandle::Apart(h) => h.push_param(param, value),
            _ => {}
        }
    }
}

/// The two halves of a hosted plugin: the engine's `Plugin` and (CLAP/VST3)
/// the main-thread handle to park.
pub struct Instantiated {
    pub plugin: Box<dyn Plugin>,
    pub handle: Option<PluginHandle>,
}

/// The built-in plugins — cheap, no `dlopen`, always available.
pub fn builtins() -> Vec<PluginDesc> {
    BuiltinId::ALL
        .iter()
        .map(|&id| PluginDesc {
            key: PluginKey::Builtin(id),
            name: id.display_name().to_string(),
            vendor: "Applause".into(),
            kind: id.kind(),
        })
        .collect()
}

/// Scan every install root for every enabled format: `CLAP_PATH`, `~/.clap`
/// and `/usr/lib/clap` (CLAP), the lilv world (LV2), and the `.vst3` roots
/// (VST3).
///
/// **Not cheap, and not for a startup path** — each backend `dlopen`s or
/// parses third-party code, and a plugin is free to be slow about it. Call it
/// once, lazily (the first time a picker opens), and keep the result. Formats
/// whose feature is off contribute nothing, so this always compiles.
///
/// [`builtins`] is the cheap counterpart: no `dlopen`, always available, safe
/// to call eagerly.
pub fn scan_all() -> Vec<PluginDesc> {
    #[allow(unused_mut)] // nothing extends it when every format feature is off
    let mut all = builtins();
    #[cfg(feature = "clap")]
    all.extend(clap_host::scan_clap());
    #[cfg(feature = "lv2")]
    all.extend(lv2_host::scan_lv2());
    #[cfg(feature = "vst3")]
    all.extend(vst3_host::scan_vst3());
    all
}

/// Capture a hosted plugin's opaque state chunk from its parked handle (CLAP
/// `clap.state` / VST3 component+controller streams). `None` when the format
/// has no chunk (or the plugin refused) — a built-in's state, and that of most
/// LV2 plugins, is in the model's param list instead.
pub fn save_handle_state(handle: &mut PluginHandle) -> Option<Vec<u8>> {
    #[allow(unreachable_patterns)] // `_` is the no-hosting-features fallback
    match handle {
        #[cfg(feature = "clap")]
        PluginHandle::Clap(h) => crate::clap_host::save_state(h),
        #[cfg(feature = "vst3")]
        PluginHandle::Vst3(h) => crate::vst3_host::save_state(h),
        // Of most, the state *is* the control ports, which the document already
        // holds as parameters. `None` here means "has no blob", and a caller
        // that treated it as "its blob is empty" would clear one.
        #[cfg(feature = "lv2")]
        PluginHandle::Lv2 { desk, .. } => desk.hold(|at, _| crate::lv2_state::save(at))?,
        PluginHandle::Apart(h) => h.save_state(),
        _ => None,
    }
}

/// Restore a saved state chunk into a freshly instantiated plugin's handle.
/// Returns whether the plugin accepted it.
#[allow(unused_variables)] // `chunk` is consumed only by the format arms below
pub fn load_handle_state(handle: &mut PluginHandle, chunk: &[u8]) -> bool {
    #[allow(unreachable_patterns)] // `_` is the no-hosting-features fallback
    match handle {
        #[cfg(feature = "clap")]
        PluginHandle::Clap(h) => crate::clap_host::load_state(h, chunk),
        #[cfg(feature = "vst3")]
        PluginHandle::Vst3(h) => crate::vst3_host::load_state(h, chunk),
        #[cfg(feature = "lv2")]
        PluginHandle::Lv2 { uri, desk, .. } => {
            let ready = |begun: bool| !begun || crate::lv2_host::takes_state_running(uri);
            let give = |at, begun| ready(begun) && crate::lv2_state::restore(at, chunk);
            desk.hold(give).unwrap_or(false)
        }
        PluginHandle::Apart(h) => h.load_state(chunk),
        _ => false,
    }
}

/// The outputs of an instrument past its first, by the names it has for them.
#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
fn outs_named(kind: PluginKind, names: impl Iterator<Item = String>) -> Vec<Out> {
    if kind != PluginKind::Instrument {
        return Vec::new();
    }
    let out = |(at, name): (usize, String)| Out {
        id: at as u16,
        name: match name.trim() {
            "" => format!("Output {}", at + 1),
            name => name.into(),
        },
    };
    names.enumerate().skip(1).take(usize::from(u16::MAX)).map(out).collect()
}

// --- instantiation dispatch --------------------------------------------------

/// Instantiate a picker offering for `sr`/`block` (off the audio thread),
/// dispatching on the key's format. Built-ins and LV2 return `handle: None`;
/// CLAP/VST3 return the handle the frontend must retain.
pub fn instantiate_desc(desc: &PluginDesc, sr: f32, block: usize) -> Result<Instantiated, String> {
    match &desc.key {
        PluginKey::Builtin(id) => {
            let mut p = applause_dsp::make(*id);
            p.prepare(sr, block);
            Ok(Instantiated {
                plugin: p,
                handle: None,
            })
        }
        #[cfg(feature = "clap")]
        PluginKey::Clap { bundle, id } => {
            crate::clap_host::instantiate_clap(bundle, id, &desc.name, desc.kind, sr, block)
        }
        #[cfg(feature = "lv2")]
        PluginKey::Lv2 { uri } => crate::lv2_host::instantiate_lv2(uri, sr, block),
        #[cfg(feature = "vst3")]
        PluginKey::Vst3 { module, uid } => {
            crate::vst3_host::instantiate_vst3(module, uid, &desc.name, desc.kind, sr, block, false)
        }
        #[allow(unreachable_patterns)] // reachable only with a hosting feature off
        other => Err(format!("hosting feature disabled for plugin key {other:?}")),
    }
}

/// Resolve a model-level [`PluginRef`] into a live plugin — the **server-side
/// instantiation half** that gives the command layer ownership of plugin
/// lifecycle. Formats that need name/kind metadata recover it by re-scanning
/// their module (the ref is a pure key). Returns the parked-handle half too;
/// callers that don't retain handles should use [`instantiate`].
///
/// With `outs`, one that has to be told beforehand is told that its outputs past the first
/// are wanted too: a VST3 plugin, which may play everything into the first until it is.
pub fn instantiate_plugin_ref(
    r: &PluginRef,
    sr: f32,
    block: usize,
    outs: bool,
) -> Result<Instantiated, String> {
    let _ = outs;
    match r {
        PluginRef::Builtin(id) => {
            let mut p = applause_dsp::make(*id);
            p.prepare(sr, block);
            Ok(Instantiated {
                plugin: p,
                handle: None,
            })
        }
        // Built-in, but built from a file: reading it is the slow part (a GM
        // bank is ~100 MB), and it happens here, off the audio thread.
        PluginRef::SoundFont { path } => {
            let mut p = applause_dsp::soundfont::SoundFontPlayer::open(path)?;
            p.prepare(sr, block);
            Ok(Instantiated {
                plugin: Box::new(p),
                handle: None,
            })
        }
        #[cfg(feature = "clap")]
        PluginRef::Clap { .. } => crate::clap_host::instantiate_plugin_ref(r, sr, block),
        #[cfg(feature = "lv2")]
        PluginRef::Lv2 { uri } => crate::lv2_host::instantiate_lv2(uri, sr, block),
        #[cfg(feature = "vst3")]
        PluginRef::Vst3 { module, uid } => {
            crate::vst3_host::instantiate_vst3_by_uid(module, uid, sr, block, outs)
        }
        #[allow(unreachable_patterns)] // reachable only with a hosting feature off
        other => Err(format!(
            "cannot instantiate {other:?}: its hosting feature is not enabled in this build"
        )),
    }
}

/// Resolve `r` into a live, prepared plugin for `sample_rate`/`block`,
/// dropping any main-thread handle. The instance lasts as long as the half that
/// is returned (see [`ending`]).
pub fn instantiate(
    r: &PluginRef,
    sample_rate: f32,
    block: usize,
) -> Result<Box<dyn Plugin>, String> {
    instantiate_plugin_ref(r, sample_rate, block, false).map(|i| i.plugin)
}

/// **For the tests that load whatever plugins this machine has installed.**
///
/// They are the only tests here whose outcome depends on somebody else's code,
/// and two things about that code made the whole workspace's `cargo test` stop
/// at this crate on a machine with the wrong plugin on it:
///
/// - **Plugins are not written to be hosted from several threads at once**, and
///   the test harness runs tests side by side. Two tests instantiating real
///   plugins concurrently crashed inside them about two runs in three. So a
///   test takes [`real_plugins::alone`] first and holds it to its end.
/// - **No library is ever unloaded** (see the format modules), which leaves the
///   static destructors for `exit` to call on the way out. Some crash there, after every test has passed, and
///   cargo reads the abort as a failed test binary. Exit handlers run
///   last-registered first, so one registered when a test *finishes* runs
///   before the destructors of everything that test loaded; it ends the
///   process on the spot with the status the harness chose, so a failing test
///   still fails.
///
/// Which plugins do either is a fact about the machine, not about this host —
/// the app meets the same ones in a scan process it can afford to lose.
#[cfg(all(test, any(feature = "clap", feature = "lv2", feature = "vst3")))]
pub(crate) mod real_plugins {
    use std::sync::{Mutex, MutexGuard};

    /// Held by one real-plugin test at a time; see the module docs.
    pub(crate) struct Alone(#[allow(dead_code)] MutexGuard<'static, ()>);

    /// Take the turn. Bind it for the whole test: `let _alone = alone();`.
    pub(crate) fn alone() -> Alone {
        static TURN: Mutex<()> = Mutex::new(());
        // A test that failed while holding it left nothing behind to protect.
        Alone(TURN.lock().unwrap_or_else(|e| e.into_inner()))
    }

    impl Drop for Alone {
        fn drop(&mut self) {
            leave_before_plugin_destructors();
        }
    }

    /// `on_exit` is glibc's; elsewhere this does nothing and the tests behave
    /// as they always did. It also means nothing else registered for exit runs
    /// in this test binary — a coverage tool's flush, say.
    fn leave_before_plugin_destructors() {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            use std::ffi::{c_int, c_void};
            extern "C" {
                fn on_exit(f: extern "C" fn(c_int, *mut c_void), arg: *mut c_void) -> c_int;
                fn _exit(status: c_int) -> !;
            }
            extern "C" fn leave(status: c_int, _: *mut c_void) {
                // SAFETY: takes no pointers and is async-signal-safe.
                unsafe { _exit(status) }
            }
            // SAFETY: `leave` has the signature `on_exit` wants and uses no
            // state; the null argument is never read.
            unsafe { on_exit(leave, std::ptr::null_mut()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::{BuiltinId, NoteEvent, PluginKind};

    const SR: f32 = 48_000.0;
    const BLOCK: usize = 512;

    #[test]
    fn soundfonts_are_found_in_the_xdg_data_folders() {
        let env = |k: &str| match k {
            "HOME" => Some("/home/u".to_string()),
            "XDG_DATA_DIRS" => Some("/opt/share:/usr/share".to_string()),
            _ => None,
        };
        let dirs = soundfont_dirs(&env);
        let want: Vec<PathBuf> = [
            "/home/u/.local/share/soundfonts",
            "/home/u/.local/share/sounds/sf2",
            "/home/u/.local/share/sounds/sf3",
            "/opt/share/soundfonts",
            "/opt/share/sounds/sf2",
            "/opt/share/sounds/sf3",
            "/usr/share/soundfonts",
            "/usr/share/sounds/sf2",
            "/usr/share/sounds/sf3",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(dirs, want);
    }

    #[test]
    fn a_soundfont_folder_lists_its_banks_once_each_by_name() {
        let root = tempfile::tempdir().unwrap();
        let (a, b) = (root.path().join("a"), root.path().join("b"));
        std::fs::create_dir_all(a.join("gm/deep")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("Zebra.sf2"), b"").unwrap();
        std::fs::write(a.join("gm/deep/organ.SF2"), b"").unwrap();
        std::fs::write(a.join("vorbis.sf3"), b"").unwrap();
        std::fs::write(a.join("notes.txt"), b"").unwrap();
        // The same file reached by a second folder is one bank.
        std::os::unix::fs::symlink(a.join("Zebra.sf2"), b.join("Zebra.sf2")).unwrap();
        let found = soundfonts_in(&[a.clone(), b, root.path().join("absent")]);
        let names: Vec<&str> = found.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["organ", "vorbis", "Zebra"], "sorted, strays left out");
        assert!(found.iter().all(|d| d.kind == PluginKind::Instrument));
        assert_eq!(
            found[0].key.plugin_ref(),
            PluginRef::soundfont(a.join("gm/deep/organ.SF2"))
        );
    }

    #[test]
    fn a_soundfont_key_instantiates_its_file_or_says_why_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bank.sf2");
        applause_dsp::soundfont::testing::basic(&path).unwrap();
        let ok = instantiate_plugin_ref(&PluginRef::soundfont(&path), SR, BLOCK, false).unwrap();
        assert_eq!(ok.plugin.kind(), PluginKind::Instrument);
        assert!(ok.handle.is_none(), "a built-in has no main-thread half");
        let err =
            instantiate_plugin_ref(&PluginRef::soundfont(dir.path().join("x.sf2")), SR, BLOCK, false)
                .err()
                .unwrap();
        assert!(err.contains("x.sf2"), "{err}");
        // A key survives the trip through the host-side mirror.
        let r = PluginRef::soundfont(&path);
        assert_eq!(PluginKey::from_ref(&r).plugin_ref(), r);
    }

    /// Everything a picker offers must be insertable, which means every key
    /// must have a ref. Asserted over the whole catalogue rather than one
    /// variant, so a format added to `PluginKey` without a `plugin_ref` arm is
    /// a compile error here and a missing entry there.
    #[test]
    fn every_offer_names_a_plugin_a_document_can_hold() {
        for desc in builtins() {
            let r = desc.key.plugin_ref();
            assert!(
                instantiate(&r, SR, BLOCK).is_ok(),
                "{} offered a key that does not resolve",
                desc.name
            );
        }
    }

    /// The two enums are the same shape on purpose; a crossing that dropped a
    /// field would resolve to a *different* plugin, silently.
    #[test]
    fn a_key_keeps_its_whole_identity_across_the_crossing() {
        let clap = PluginKey::Clap {
            bundle: std::path::PathBuf::from("/x/y.clap"),
            id: "com.acme.synth".into(),
        };
        assert_eq!(
            clap.plugin_ref(),
            PluginRef::Clap {
                bundle: std::path::PathBuf::from("/x/y.clap"),
                id: "com.acme.synth".into()
            }
        );
        let vst3 = PluginKey::Vst3 {
            module: "/x/y.vst3".into(),
            uid: "ab".repeat(16),
        };
        assert_eq!(
            vst3.plugin_ref(),
            PluginRef::Vst3 {
                module: "/x/y.vst3".into(),
                uid: "ab".repeat(16)
            }
        );
    }

    /// And the return leg, which is what an out-of-process scan's findings come
    /// home as. A `from_ref` that dropped a field would mean the plugin the
    /// child *found* and the plugin the parent later *loads* are two different
    /// plugins — and the picker row would look right either way.
    #[test]
    fn a_key_survives_the_round_trip_home() {
        let keys = [
            PluginKey::Builtin(BuiltinId::Reverb),
            PluginKey::Clap {
                bundle: std::path::PathBuf::from("/x/y.clap"),
                id: "com.acme.synth".into(),
            },
            PluginKey::Lv2 {
                uri: "urn:acme:filter".into(),
            },
            PluginKey::Vst3 {
                module: "/x/y.vst3".into(),
                uid: "ab".repeat(16),
            },
        ];
        for key in keys {
            let r = key.plugin_ref();
            assert_eq!(
                PluginKey::from_ref(&r).plugin_ref(),
                r,
                "{key:?} did not survive the crossing and back"
            );
        }
    }

    /// Every built-in resolves from its `PluginRef` and is prepared.
    #[test]
    fn builtins_resolve_from_their_ref() {
        for id in BuiltinId::ALL {
            let r = PluginRef::Builtin(id);
            let p = instantiate(&r, SR, BLOCK).expect("builtin instantiates");
            assert_eq!(p.kind(), id.kind(), "{id:?} kind mismatch");
        }
    }

    /// The resolved built-in instrument is non-silent when fed a note, and the
    /// resolved Gain effect passes audio through — proving the instance is live
    /// and prepared, not a stub.
    #[test]
    fn resolved_builtin_instrument_is_audible_and_effect_processes() {
        // instrument: PolySynth must make sound on a held note
        let mut synth = instantiate(&PluginRef::Builtin(BuiltinId::PolySynth), SR, BLOCK)
            .expect("synth instantiates");
        assert_eq!(synth.kind(), PluginKind::Instrument);
        let mut peak = 0.0f32;
        for b in 0..8 {
            let mut l = [0.0f32; BLOCK];
            let mut r = [0.0f32; BLOCK];
            let notes: &[NoteEvent] = if b == 0 {
                &[NoteEvent::On {
                    frame: 0,
                    pitch: 69,
                    velocity: 1.0,
                    channel: 0,
                }]
            } else {
                &[]
            };
            synth.process(&mut l, &mut r, notes);
            for s in l.iter().chain(r.iter()) {
                peak = peak.max(s.abs());
            }
        }
        assert!(
            peak > 0.05,
            "resolved instrument should be audible, peak={peak}"
        );

        // effect: Gain at -6 dB scales a unit signal toward ~0.5
        let mut gain =
            instantiate(&PluginRef::Builtin(BuiltinId::Gain), SR, 4).expect("gain instantiates");
        assert_eq!(gain.kind(), PluginKind::Effect);
        gain.set_param(applause_dsp::Gain::DB, -6.0);
        let mut l = [1.0f32; 4];
        let mut r = [1.0f32; 4];
        gain.process(&mut l, &mut r, &[]);
        assert!((l[0] - 0.501).abs() < 0.01, "-6 dB ~= 0.501, got {}", l[0]);
    }

    /// Without a hosting feature, its ref errors clearly rather than panicking.
    /// (With the features on, real instantiation is covered by the host module
    /// tests.)
    #[cfg(not(feature = "clap"))]
    #[test]
    fn clap_ref_errors_when_feature_disabled() {
        let r = PluginRef::Clap {
            bundle: std::path::PathBuf::from("/x/y.clap"),
            id: "com.acme.synth".into(),
        };
        // `Box<dyn Plugin>` isn't `Debug`, so match rather than `unwrap_err`.
        match instantiate(&r, SR, BLOCK) {
            Err(e) => assert!(!e.is_empty(), "expected a clear error"),
            Ok(_) => panic!("a Clap ref must not resolve without the clap feature"),
        }
    }

    #[cfg(not(feature = "lv2"))]
    #[test]
    fn lv2_ref_errors_when_feature_disabled() {
        let r = PluginRef::Lv2 {
            uri: "http://example.org/x".into(),
        };
        match instantiate(&r, SR, BLOCK) {
            Err(e) => assert!(!e.is_empty(), "expected a clear error"),
            Ok(_) => panic!("an Lv2 ref must not resolve without the lv2 feature"),
        }
    }

    #[cfg(not(feature = "vst3"))]
    #[test]
    fn vst3_ref_errors_when_feature_disabled() {
        let r = PluginRef::Vst3 {
            module: std::path::PathBuf::from("/x/y.vst3"),
            uid: "00".repeat(16),
        };
        match instantiate(&r, SR, BLOCK) {
            Err(e) => assert!(!e.is_empty(), "expected a clear error"),
            Ok(_) => panic!("a Vst3 ref must not resolve without the vst3 feature"),
        }
    }
}
