//! LV2 hosting via [`livi`] (which wraps the system lilv).
//!
//! The shape mirrors `clap_host` but is much smaller because LV2's model maps
//! almost 1:1 onto ours:
//!
//!   * The lilv **world** (every installed bundle's Turtle metadata) is scanned
//!     once into a process-global `Lv2World`; a plugin's key is its URI.
//!   * A [`livi::Instance`] is `Send`, so the whole hosted plugin lives on the
//!     audio thread inside [`Lv2Plugin`]. The parked handle holds only its
//!     editor and the editor's end of the wire to it ([`crate::lv2_link`]):
//!     what the plugin says on its control and atom outputs goes out that way
//!     after each block, and what the editor writes comes in before the next.
//!   * Params *are* LV2 control-input ports: `set_param` writes the port value
//!     (livi clamps to the port's range) and the model's param list is the
//!     persistent state. What a plugin keeps besides, by the LV2 `state`
//!     extension (samplers, mostly), is a chunk: [`crate::lv2_state`].
//!   * Plugins that schedule non-realtime work (`work:schedule` — fluidsynth,
//!     drumkv1) get it run by one shared background worker thread that drains
//!     [`livi::WorkerManager`] every couple of milliseconds.
//!
//! Audio adaptation: the engine is stereo-in/stereo-out. A mono plugin gets the
//! stereo bus downmixed (equal-gain) into its one input and its one output
//! duplicated to both sides; extra ports beyond two are fed silence / ignored.

use std::ffi::CStr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use livi::event::{LV2AtomEventBuilder, LV2AtomSequence};
use livi::{PortIndex, PortType};

use crate::ending::{Home, Remains};
use crate::held::{seven, Held};
use crate::lv2_lent::{Address, ExtensionData, Running};
use crate::lv2_link::{self, DspEnd, Ports};
use crate::song::{Clock, TimeUrids, Told, POSITION};
use crate::{Instantiated, PluginDesc, PluginKey};
use applause_plugin::{NoteEvent, NoteExpr, Out, Outs, ParamInfo, Plugin, PluginKind, SongPosition};

/// The block-size ceiling advertised to plugins (LV2 `bufsz` options). Must be
/// ≥ every block the engine will ever run (`mixer::MAX_BLOCK` is 512 today);
/// generous so an engine block-size bump doesn't silently break hosting.
const LV2_MAX_BLOCK: usize = 4096;

/// Byte capacity kept for notes in each atom input (MIDI events per block),
/// and the least any atom buffer is given. A port that declares
/// `rsz:minimumSize` gets at least that: a plugin that draws a spectrum says
/// so there, and writes nothing at all into a buffer too small for one.
const ATOM_CAPACITY: usize = 8192;

/// The largest `rsz:minimumSize` believed.
const ATOM_CEILING: usize = 4 * 1024 * 1024;

struct Lv2World {
    world: livi::World,
    features: Arc<livi::Features>,
}

/// The shared livi world, for sibling modules that need lilv metadata beyond
/// what this host surfaces (today: `lv2_ui`'s X11UI discovery).
pub(crate) fn livi_world() -> &'static livi::World {
    &lv2_world().world
}

/// The id of `uri` in **the** URID registry: the one every instance was given,
/// and so the one an editor must be given too. Atoms carry these numbers across
/// between the two, and a second registry would number them differently.
pub(crate) fn urid(uri: &CStr) -> u32 {
    lv2_world().features.urid(uri)
}

/// The way back. The pointer stays good: the registry never forgets a URI, nor
/// moves one.
pub(crate) fn uri_of(urid: u32) -> *const std::ffi::c_char {
    match lv2_world().features.uri(urid) {
        // The text of a `CString` in the registry, so its NUL is behind it.
        Some(uri) => uri.as_ptr().cast(),
        None => std::ptr::null(),
    }
}

/// How many bytes `port` wants its atom buffer to be, by its own account.
fn minimum_size(plugin: &livi::Plugin, port: PortIndex) -> usize {
    let key = livi_world()
        .raw()
        .new_uri("http://lv2plug.in/ns/ext/resize-port#minimumSize");
    plugin
        .raw()
        .port_by_index(port.0)
        .and_then(|p| p.get(&key))
        .and_then(|n| n.as_int())
        .map_or(0, |n| (n.max(0) as usize).min(ATOM_CEILING))
}

/// Whether `port` says it takes `time:Position`s.
fn takes_positions(plugin: &livi::Plugin, port: u32) -> bool {
    let position = livi_world()
        .raw()
        .new_uri("http://lv2plug.in/ns/ext/time#Position");
    plugin
        .raw()
        .port_by_index(port as usize)
        .is_some_and(|p| p.supports_event(&position))
}

/// Whether the plugin says that it can be given a state while it runs.
pub(crate) fn takes_state_running(uri: &str) -> bool {
    let world = livi_world();
    let says = "http://lv2plug.in/ns/ext/state#threadSafeRestore";
    let says = world.raw().new_uri(says);
    let plugin = world.plugin_by_uri(uri);
    plugin.is_some_and(|p| p.raw().has_feature(&says))
}

/// The process-global lilv world + features, built on first use (parsing every
/// installed bundle's metadata takes a moment, so callers scan lazily). Also
/// spawns the single non-realtime worker thread that services `work:schedule`
/// plugins for the life of the process.
fn lv2_world() -> &'static Lv2World {
    static WORLD: OnceLock<Lv2World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let world = livi::World::new();
        let features = world.build_features(livi::FeaturesBuilder {
            min_block_length: 1,
            max_block_length: LV2_MAX_BLOCK,
        });
        let manager = features.worker_manager().clone();
        std::thread::Builder::new()
            .name("lv2-worker".into())
            .spawn(move || loop {
                manager.run_workers();
                std::thread::sleep(std::time::Duration::from_millis(2));
            })
            .expect("spawn lv2 worker thread");
        Lv2World { world, features }
    })
}

/// Whether this plugin can sit in one of our slots at all: it must produce
/// audio. (Pure MIDI processors / analyzers with no audio output don't fit the
/// instrument-or-effect mixer model yet.)
fn usable(counts: &livi::PortCounts) -> bool {
    counts.audio_outputs > 0
}

/// Instrument-vs-effect for our mixer: trust the declared class, then fall back
/// to the shape (consumes events, produces audio, takes no audio in ⇒ synth).
fn kind_of(plugin: &livi::Plugin) -> PluginKind {
    let c = plugin.port_counts();
    if plugin.is_instrument()
        || (c.audio_inputs == 0 && c.atom_sequence_inputs > 0 && c.audio_outputs > 0)
    {
        PluginKind::Instrument
    } else {
        PluginKind::Effect
    }
}

/// Every installed `*.lv2` bundle directory, found by reading `LV2_PATH` (or
/// lilv's defaults) — **metadata only, nothing loaded**.
///
/// LV2 is the odd format out for `applause-scan`: lilv discovers plugins by
/// parsing Turtle, so [`scan_lv2`] never `dlopen`s anything and is one
/// indivisible unit rather than a bundle at a time (livi builds a whole world
/// or nothing). What the scanner needs from here is therefore not a work list
/// but a **fingerprint**: the set of installed bundles and their mtimes, which
/// is what says whether the cached LV2 answer is still the true one.
pub fn lv2_bundle_dirs() -> Vec<std::path::PathBuf> {
    // lilv's own default search path when LV2_PATH is unset, minus the macOS
    // entries. Kept here rather than asked of lilv because lilv has no API for
    // "which directories did you look in".
    const DEFAULTS: &str =
        "~/.lv2:/usr/lib/lv2:/usr/local/lib/lv2:/usr/lib64/lv2:/usr/local/lib64/lv2";
    let path = std::env::var("LV2_PATH").unwrap_or_else(|_| DEFAULTS.to_string());

    let mut out = Vec::new();
    // Expanded as lilv expands it, or this lists fewer folders than lilv
    // loads from — see `search_path`.
    for dir in crate::search_path::directories(&path, &crate::search_path::env) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        out.extend(entries.flatten().map(|e| e.path()).filter(|p| {
            p.extension()
                .map(|x| x.eq_ignore_ascii_case("lv2"))
                .unwrap_or(false)
        }));
    }
    out.sort();
    out.dedup();
    out
}

/// Every usable LV2 plugin the lilv world found (system + user `LV2_PATH`).
/// First call builds the world (slow-ish); later calls are cheap.
pub fn scan_lv2() -> Vec<PluginDesc> {
    let w = lv2_world();
    w.world
        .iter_plugins()
        .filter(|p| usable(p.port_counts()))
        .map(|p| PluginDesc {
            key: PluginKey::Lv2 { uri: p.uri() },
            name: p.name(),
            vendor: String::new(), // lilv author metadata is spotty; the URI's host names the vendor well enough
            kind: kind_of(&p),
        })
        .collect()
}

/// The folder `uri` is installed in, editor and all, if it is installed.
pub fn bundle_of(uri: &str) -> Option<PathBuf> {
    let plugin = lv2_world().world.plugin_by_uri(uri)?;
    let (_, path) = plugin.raw().bundle_uri().path()?;
    Some(path.into())
}

/// Instantiate the plugin with URI `uri` at `sr`, ready for blocks ≤ `block`.
/// Runs off the audio thread; the returned [`Lv2Plugin`] is `Send` and crosses
/// to the engine whole (`handle: None` — nothing to park).
pub fn instantiate_lv2(uri: &str, sr: f32, block: usize) -> Result<Instantiated, String> {
    if block > LV2_MAX_BLOCK {
        return Err(format!(
            "engine block {block} exceeds LV2 host maximum {LV2_MAX_BLOCK}"
        ));
    }
    let w = lv2_world();
    let plugin = w
        .world
        .plugin_by_uri(uri)
        .ok_or_else(|| format!("LV2 plugin not installed: {uri}"))?;
    let counts = *plugin.port_counts();
    if !usable(&counts) {
        return Err(format!(
            "LV2 plugin {uri} has no audio output — not hostable in a mixer slot"
        ));
    }

    let heard: Vec<String> =
        plugin.ports_with_type(PortType::AudioOutput).map(|p| p.name.clone()).collect();
    let pair = |names: &[String]| names.join(" / ");
    let outs = crate::outs_named(kind_of(&plugin), heard.chunks(2).map(pair));

    let clean = crate::clean::memory();
    // SAFETY: running third-party native plugin code; trusted install dirs.
    let instance = unsafe { plugin.instantiate(w.features.clone(), sr.max(1.0) as f64) }
        .map_err(|e| format!("instantiate {uri}: {e:?}"))?;
    drop(clean);

    // lilv unloads the binary with the last instance of it; see `load_lib`.
    let library = plugin.raw().library_uri().and_then(|uri| uri.path());
    let binary = library.map_or_else(|| uri.into(), |(_, path)| PathBuf::from(path));
    let _ = crate::lv2_ui::load_lib(&binary);
    let home = Home::new(binary);

    // Control-input ports become our params, keyed by overall port index (stable
    // for a given plugin version — same identity lilv itself uses).
    let mut params = Vec::new();
    for p in plugin.ports_with_type(PortType::ControlInput) {
        let default = p.default_value;
        let min = p.min_value.unwrap_or_else(|| default.min(0.0));
        let mut max = p.max_value.unwrap_or_else(|| default.max(1.0));
        // `partial_cmp` rather than `<=`, so a NaN bound is widened too.
        if max.partial_cmp(&min) != Some(std::cmp::Ordering::Greater) {
            max = min + 1.0; // degenerate/missing range — widen so UI sliders work
        }
        let value = instance.control_input(p.index).unwrap_or(default);
        params.push(
            ParamInfo::new(p.index.0 as u32, p.name.clone(), min, max, value)
                .with_default(default.clamp(min, max)),
        );
    }

    // The `latency` control-output port, when declared (`lv2:reportsLatency` —
    // by convention symbol "latency"): the mixer reads it for delay compensation.
    let latency_port = plugin
        .ports_with_type(PortType::ControlOutput)
        .find(|p| p.symbol == "latency" || p.name == "latency")
        .map(|p| p.index);

    // --- the wire to its editor ---
    let index = |p: livi::Port| p.index.0 as u32;
    let mut controls: Vec<u32> = plugin
        .ports_with_type(PortType::ControlInput)
        .chain(plugin.ports_with_type(PortType::ControlOutput))
        .map(index)
        .collect();
    controls.sort_unstable();
    let sizes = |kind| -> Vec<(u32, usize)> {
        plugin
            .ports_with_type(kind)
            .map(|p| (p.index.0 as u32, minimum_size(&plugin, p.index)))
            .map(|(port, least)| (port, least.max(ATOM_CAPACITY)))
            .collect()
    };
    let (atom_in, atom_out) = (
        sizes(PortType::AtomSequenceInput),
        sizes(PortType::AtomSequenceOutput),
    );
    let (wire, editor_end) = lv2_link::link(
        Ports {
            controls: &controls,
            atom_out: atom_out.iter().map(|(_, n)| n).sum(),
            atom_in: &atom_in,
        },
        sr,
    );
    let slots = |values: Vec<PortIndex>| -> Vec<(PortIndex, usize)> {
        values
            .into_iter()
            .filter_map(|p| Some((p, wire.slot(p.0 as u32)?)))
            .collect()
    };
    let control_in = slots(
        instance
            .iter_control_inputs()
            .map(|c| c.port_index)
            .collect(),
    );
    let control_out = slots(
        instance
            .iter_control_outputs()
            .map(|c| c.port_index)
            .collect(),
    );

    // Neither moves with the `livi::Instance`, which only holds pointers.
    let raw = instance.raw().instance();
    let address = Address {
        handle: raw.handle().cast(),
        // SAFETY: the same C function pointer, or null, declared differently.
        extension_data: raw.descriptor().and_then(|d| unsafe {
            std::mem::transmute::<_, Option<ExtensionData>>(d.extension_data)
        }),
    };
    let instance = Running::new(instance, address, home);
    let desk = instance.desk();

    let kind = kind_of(&plugin);
    let lv2 = Lv2Plugin {
        name: plugin.name(),
        kind,
        instance,
        counts,
        midi_urid: w.features.midi_urid(),
        time_urids: TimeUrids::new(|uri| w.features.urid(uri)),
        time_ports: (0..atom_in.len())
            .filter(|&i| takes_positions(&plugin, atom_in[i].0))
            .collect(),
        song: Told::new(),
        clock: Clock::default(),
        sample_rate: f64::from(sr.max(1.0)),
        sequence_urid: w.features.urid(c"http://lv2plug.in/ns/ext/atom#Sequence"),
        // The editor's share, then room for notes behind it.
        atom_in: atom_in
            .iter()
            .map(|(_, n)| LV2AtomSequence::new(&w.features, n + ATOM_CAPACITY))
            .collect(),
        atom_out: atom_out
            .iter()
            .map(|(_, n)| LV2AtomSequence::new(&w.features, *n))
            .collect(),
        atom_in_ports: atom_in,
        atom_out_ports: atom_out.into_iter().map(|(port, _)| port).collect(),
        wire,
        control_in,
        control_out,
        audio_in: vec![vec![0.0; LV2_MAX_BLOCK]; counts.audio_inputs],
        audio_out: vec![vec![0.0; LV2_MAX_BLOCK]; counts.audio_outputs],
        outs,
        cv_in: vec![vec![0.0; LV2_MAX_BLOCK]; counts.cv_inputs],
        cv_out: vec![vec![0.0; LV2_MAX_BLOCK]; counts.cv_outputs],
        params,
        latency_port,
        held: Held::default(),
        pending_all_off: false,
        dead: false,
    };
    // The handle carries no instance — an LV2 X11 UI is instantiated from the
    // *URI* and talks to the plugin through port writes, not through a pointer
    // to it (see `lv2_ui`). It exists so the editor has somewhere to live for
    // as long as the plugin does, which is the same job it does for the other
    // two formats.
    Ok(Instantiated {
        plugin: Box::new(lv2),
        handle: Some(crate::PluginHandle::Lv2 {
            uri: uri.to_string(),
            ui: None,
            link: editor_end,
            desk,
        }),
    })
}

/// A hosted LV2 plugin: the `Send` audio-thread half (which here is the *whole*
/// plugin — see the module docs).
pub struct Lv2Plugin {
    name: String,
    kind: PluginKind,
    instance: Running<livi::Instance>,
    counts: livi::PortCounts,
    midi_urid: u32, // lv2_raw::LV2Urid (a u32; avoids a direct lv2_raw dep)
    sequence_urid: u32,
    time_urids: TimeUrids,
    /// Which of `atom_in` want to be told where the song is.
    time_ports: Vec<usize>,
    /// Where it is, for the next block, and what the plugin makes of what it
    /// was last told.
    song: Told,
    clock: Clock,
    sample_rate: f64,
    atom_in: Vec<LV2AtomSequence>,
    atom_out: Vec<LV2AtomSequence>,
    /// Port index of each `atom_in`, and how much of it an editor may fill.
    atom_in_ports: Vec<(u32, usize)>,
    atom_out_ports: Vec<u32>,
    /// This end of the wire to the plugin's editor, if it has one open.
    wire: DspEnd,
    /// Each control port, and where the wire keeps its value.
    control_in: Vec<(PortIndex, usize)>,
    control_out: Vec<(PortIndex, usize)>,
    audio_in: Vec<Vec<f32>>,
    audio_out: Vec<Vec<f32>>,
    /// The pairs of `audio_out` past the first, for a track that wants one. LV2 says of
    /// no two outputs that they are one in stereo, and instruments have them in pairs.
    outs: Vec<Out>,
    cv_in: Vec<Vec<f32>>,
    cv_out: Vec<Vec<f32>>,
    /// Snapshot of the control-input ports at instantiate time (names/ranges are
    /// static; `value` is refreshed from the live port on read).
    params: Vec<ParamInfo>,
    latency_port: Option<PortIndex>,
    /// Which pitches have an outstanding note-on (so all-notes-off can release
    /// exactly those even if the plugin ignores CC 123).
    held: Held,
    pending_all_off: bool,
    /// Set when `run` failed — the plugin is left alone from then on (silence
    /// for an instrument, passthrough for an effect) rather than hammering a
    /// broken instance every block.
    dead: bool,
}

impl Remains for livi::Instance {
    /// It comes whole: no part of it stays with the engine.
    fn alone(&mut self) -> bool {
        true
    }
}

impl Lv2Plugin {
    fn push_midi(seq: &mut LV2AtomSequence, urid: u32, frame: i64, data: &[u8]) {
        // Capacity overflow just drops the event (never blocks the audio thread).
        let _ = seq.push_midi_event::<3>(frame, urid, data);
    }

    /// What the editor wrote since the last block, into the cleared inputs.
    fn hear_editor(&mut self) {
        let (seqs, ports) = (&mut self.atom_in, &self.atom_in_ports);
        self.wire.receive(|port, atom| {
            let found = ports.iter().position(|(p, _)| *p == port);
            let Some((seq, (_, limit))) = found.and_then(|i| seqs.get_mut(i).zip(ports.get(i)))
            else {
                return true; // nowhere to put it
            };
            let len = seq.capacity() + std::mem::size_of::<[u64; 2]>();
            // SAFETY: livi's buffer is its capacity plus the 16-byte sequence
            // header, allocated zeroed, and `seq` is borrowed mutably.
            let bytes = unsafe { std::slice::from_raw_parts_mut(seq.as_mut_ptr().cast(), len) };
            lv2_link::offer(bytes, *limit, atom)
        });
    }

    /// Say where the song is, as far as the plugin could not tell, up to frame
    /// `until`, from number `next` of what the engine said. Returns the number
    /// of the next after that.
    fn push_song(&mut self, mut next: usize, until: u32) -> usize {
        while let Some(at) = self.song.all().get(next).filter(|at| at.frame <= until) {
            if self.clock.news(at, self.sample_rate) {
                let atom = LV2AtomEventBuilder::<POSITION>::new_full(
                    i64::from(at.frame),
                    self.time_urids.object,
                    self.time_urids.position(at),
                );
                for &port in &self.time_ports {
                    let _ = self.atom_in[port].push_event(&atom);
                }
            }
            next += 1;
        }
        next
    }

    /// What the plugin has to show, if anybody is looking.
    fn tell_editor(&mut self) {
        if !self.wire.open() {
            return;
        }
        // Walked beside the instance's own list, which they were made from:
        // asking it for each port by number is a search apiece.
        let outputs = self.instance.iter_control_outputs().zip(&self.control_out);
        let inputs = self.instance.iter_control_inputs().zip(&self.control_in);
        for (control, &(port, slot)) in outputs.chain(inputs) {
            if control.port_index == port {
                self.wire.publish(slot, control.value);
            }
        }
        for (seq, &port) in self.atom_out.iter().zip(&self.atom_out_ports) {
            let len = seq.capacity() + std::mem::size_of::<[u64; 2]>();
            // SAFETY: as in `hear_editor`.
            let bytes = unsafe { std::slice::from_raw_parts(seq.as_ptr().cast::<u8>(), len) };
            self.wire.send(port, bytes, self.sequence_urid);
        }
    }

    fn push_note(&mut self, ev: &NoteEvent) {
        if let Some((channel, turned)) = self.held.hear(ev) {
            for ev in turned.each(ev.frame(), channel) {
                self.push_on(&ev, channel);
            }
        }
        for channel in self.held.channels(ev) {
            self.push_on(ev, channel);
        }
    }

    /// One event, on one channel.
    fn push_on(&mut self, ev: &NoteEvent, channel: u8) {
        let Some(seq) = self.atom_in.first_mut() else {
            return;
        };
        let urid = self.midi_urid;
        match *ev {
            NoteEvent::On {
                frame,
                pitch,
                velocity,
                ..
            } => {
                let vel = (velocity.clamp(0.0, 1.0) * 127.0).round().max(1.0) as u8;
                Self::push_midi(seq, urid, frame as i64, &[0x90 | channel, pitch & 127, vel]);
            }
            NoteEvent::Off { frame, pitch, .. } => {
                // The middle is what a keyboard that does not know says.
                let speed = self.held.lifted(channel, pitch).map_or(64, seven);
                Self::push_midi(seq, urid, frame as i64, &[0x80 | channel, pitch & 127, speed]);
            }
            NoteEvent::Cc {
                frame,
                controller,
                value,
                ..
            } => {
                Self::push_midi(
                    seq,
                    urid,
                    frame as i64,
                    &[0xB0 | channel, controller & 127, value & 127],
                );
            }
            NoteEvent::PitchBend { frame, value, .. } => {
                let u = (value as i32 + 8192).clamp(0, 16383) as u16;
                Self::push_midi(
                    seq,
                    urid,
                    frame as i64,
                    &[0xE0 | channel, (u & 0x7F) as u8, (u >> 7) as u8],
                );
            }
            NoteEvent::ProgramChange { frame, program, .. } => {
                Self::push_midi(seq, urid, frame as i64, &[0xC0 | channel, program & 127]);
            }
            NoteEvent::ChannelPressure { frame, value, .. } => {
                Self::push_midi(seq, urid, frame as i64, &[0xD0 | channel, value & 127]);
            }
            NoteEvent::Expression {
                frame,
                pitch,
                which: NoteExpr::Pressure,
                value,
            } => {
                let pressed = [0xA0 | channel, pitch & 127, seven(value)];
                Self::push_midi(seq, urid, frame as i64, &pressed);
            }
            // LV2 speaks MIDI 1.0, which has no per-note bend outside MPE.
            NoteEvent::Expression { .. } => {}
            // Writing for the built-in instruments: no format has a place for it.
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => {}
            // Said with its off.
            NoteEvent::Lift { .. } => {}
        }
    }
}

impl Plugin for Lv2Plugin {
    fn kind(&self) -> PluginKind {
        self.kind
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn prepare(&mut self, _sr: f32, _block: usize) {
        // Instantiated at the engine's sample rate already; buffers are sized to
        // LV2_MAX_BLOCK (≥ any engine block), so nothing to re-negotiate.
    }

    /// Only a plugin that says one of its inputs takes them.
    fn follows_song(&self) -> bool {
        !self.time_ports.is_empty()
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        self.song.set(song);
    }

    fn outs(&self) -> Vec<Out> {
        self.outs.clone()
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        let n = l.len().min(r.len()).min(LV2_MAX_BLOCK);
        if self.dead {
            if self.kind == PluginKind::Instrument {
                l[..n].iter_mut().for_each(|s| *s = 0.0);
                r[..n].iter_mut().for_each(|s| *s = 0.0);
            }
            return;
        }

        // --- events in ---
        for seq in &mut self.atom_in {
            seq.clear();
        }
        self.hear_editor();
        let mut change = self.push_song(0, 0);
        if self.pending_all_off {
            self.pending_all_off = false;
            for ev in self.held.release() {
                self.push_note(&ev);
            }
            // Belt and braces for plugins that track their own voices.
            if let Some(seq) = self.atom_in.first_mut() {
                for channel in self.held.in_use() {
                    let on = 0xB0 | channel;
                    Self::push_midi(seq, self.midi_urid, 0, &[on, 123, 0]); // all notes off
                    Self::push_midi(seq, self.midi_urid, 0, &[on, 120, 0]); // all sound off
                }
            }
        }
        for ev in notes {
            change = self.push_song(change, ev.frame());
            self.push_note(ev);
        }
        self.push_song(change, u32::MAX);
        self.song.clear();
        self.clock.run(n as u32, self.sample_rate);
        for seq in &mut self.atom_out {
            seq.clear_as_chunk();
        }

        // --- audio in: stereo bus → the plugin's input width ---
        match self.counts.audio_inputs {
            0 => {}
            1 => {
                let b = &mut self.audio_in[0];
                for i in 0..n {
                    b[i] = (l[i] + r[i]) * 0.5;
                }
            }
            _ => {
                self.audio_in[0][..n].copy_from_slice(&l[..n]);
                self.audio_in[1][..n].copy_from_slice(&r[..n]);
                for b in self.audio_in.iter_mut().skip(2) {
                    b[..n].iter_mut().for_each(|s| *s = 0.0);
                }
            }
        }

        // --- run ---
        self.instance.begin();
        let ports = livi::EmptyPortConnections::new()
            .with_audio_inputs(self.audio_in.iter().map(|b| &b[..n]))
            .with_audio_outputs(self.audio_out.iter_mut().map(|b| &mut b[..n]))
            .with_atom_sequence_inputs(self.atom_in.iter())
            .with_atom_sequence_outputs(self.atom_out.iter_mut())
            .with_cv_inputs(self.cv_in.iter().map(|b| &b[..n]))
            .with_cv_outputs(self.cv_out.iter_mut().map(|b| &mut b[..n]));
        // SAFETY: third-party plugin code; port connections match the instance's
        // port counts by construction (all vecs were sized from `counts`).
        if unsafe { self.instance.run(n, ports) }.is_err() {
            self.dead = true;
            if self.kind == PluginKind::Instrument {
                l[..n].iter_mut().for_each(|s| *s = 0.0);
                r[..n].iter_mut().for_each(|s| *s = 0.0);
            }
            return;
        }
        self.tell_editor();

        for (place, &id) in outs.ids().iter().enumerate() {
            let [l, r] = outs.at(place);
            let first = 2 * usize::from(id);
            if let Some(left) = self.audio_out.get(first) {
                let right = self.audio_out.get(first + 1).unwrap_or(left);
                l[..n].copy_from_slice(&left[..n]);
                r[..n].copy_from_slice(&right[..n]);
            }
        }

        // --- audio out: plugin width → stereo bus ---
        match self.counts.audio_outputs {
            0 => {} // filtered out at scan/instantiate, but harmless: passthrough
            1 => {
                l[..n].copy_from_slice(&self.audio_out[0][..n]);
                r[..n].copy_from_slice(&self.audio_out[0][..n]);
            }
            _ => {
                l[..n].copy_from_slice(&self.audio_out[0][..n]);
                r[..n].copy_from_slice(&self.audio_out[1][..n]);
            }
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        // Names/ranges were captured at instantiate; refresh the live values.
        let mut out = self.params.clone();
        for p in &mut out {
            if let Some(v) = self.instance.control_input(PortIndex(p.id as usize)) {
                p.value = v;
            }
        }
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        // livi clamps to the port's declared range; unknown ids are ignored.
        let _ = self
            .instance
            .set_control_input(PortIndex(id as usize), value);
    }

    fn all_notes_off(&mut self) {
        self.pending_all_off = true;
    }

    fn latency(&self) -> u32 {
        self.latency_port
            .and_then(|p| self.instance.control_output(p))
            .map(|v| v.max(0.0) as u32)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;
    const BLOCK: usize = 256;

    /// Scan finds installed plugins (skips silently on a bare machine) and every
    /// offered desc has a usable shape.
    #[test]
    fn scan_offers_usable_plugins() {
        let _alone = crate::real_plugins::alone();
        let found = scan_lv2();
        if found.is_empty() {
            eprintln!("no LV2 plugins installed — skipping");
            return;
        }
        for d in &found {
            assert!(!d.name.is_empty());
            assert!(matches!(&d.key, PluginKey::Lv2 { uri } if !uri.is_empty()));
        }
        eprintln!("{} LV2 plugins found", found.len());
    }

    /// Every one installed that keeps anything keeps the same when another of it
    /// has been given it.
    #[test]
    fn what_a_real_plugin_keeps_goes_to_another_of_it() {
        let _alone = crate::real_plugins::alone();
        for d in scan_lv2() {
            let PluginKey::Lv2 { uri } = &d.key else {
                continue;
            };
            let make = || instantiate_lv2(uri, SR, BLOCK).ok()?.handle;
            let (Some(mut one), Some(mut two)) = (make(), make()) else {
                continue;
            };
            let Some(state) = crate::save_handle_state(&mut one) else {
                continue;
            };
            assert!(crate::load_handle_state(&mut two, &state), "{uri}");
            let again = crate::save_handle_state(&mut two).map(|s| s.len());
            eprintln!("{uri} keeps {} bytes, then {again:?}", state.len());
        }
    }

    /// Host a real LV2 instrument end-to-end: instantiate by URI, feed a note,
    /// get audio. Skips when none is installed.
    #[test]
    fn hosts_a_real_lv2_instrument_if_present() {
        let _alone = crate::real_plugins::alone();
        let found = scan_lv2();
        let Some(inst) = found
            .iter()
            .find(|d| matches!(&d.key, PluginKey::Lv2 { uri } if uri.contains("mda/EPiano")))
            .or_else(|| found.iter().find(|d| d.kind == PluginKind::Instrument))
        else {
            eprintln!("no LV2 instrument installed — skipping");
            return;
        };
        let PluginKey::Lv2 { uri } = &inst.key else {
            unreachable!()
        };
        let mut got = instantiate_lv2(uri, SR, BLOCK).expect("instantiate");
        // That there is a handle does not mean that there is a chunk: of most,
        // the state is the control ports, which the model holds, and a caller
        // that took it for one would write an empty blob over a good one.
        let handle = got
            .handle
            .as_mut()
            .expect("an LV2 plugin parks a handle for its editor");
        let state = crate::save_handle_state(handle);
        assert!(state.is_none_or(|s| crate::load_handle_state(handle, &s)));
        let p = &mut got.plugin;
        assert_eq!(p.kind(), PluginKind::Instrument);

        let mut peak = 0.0f32;
        for b in 0..16 {
            let mut l = [0.0f32; BLOCK];
            let mut r = [0.0f32; BLOCK];
            let notes: &[NoteEvent] = if b == 0 {
                &[NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 1.0,
                    channel: 0,
                }]
            } else {
                &[]
            };
            p.process(&mut l, &mut r, notes);
            for s in l.iter().chain(r.iter()) {
                peak = peak.max(s.abs());
            }
        }
        assert!(
            peak > 0.01,
            "'{}' should be audible after a note-on, peak={peak}",
            inst.name
        );
    }

    /// The complaint that started `lv2_link`: a tuner whose window showed
    /// nothing, because what it heard never left the audio thread.
    #[test]
    fn a_real_tuner_tells_its_editor_what_it_hears() {
        const TUNER: &str = "http://gareus.org/oss/lv2/tuna#one";
        const FREQUENCY: u32 = 7;
        let _alone = crate::real_plugins::alone();
        if lv2_world().world.plugin_by_uri(TUNER).is_none() {
            eprintln!("x42 tuner not installed — skipping");
            return;
        }
        let mut got = instantiate_lv2(TUNER, SR, BLOCK).expect("instantiate");
        let Some(crate::PluginHandle::Lv2 { link, .. }) = &got.handle else {
            unreachable!()
        };
        let mut heard = |link: &crate::lv2_link::UiEnd, hz: f32| {
            for b in 0..200 {
                let mut l: [f32; BLOCK] = std::array::from_fn(|i| {
                    let t = (b * BLOCK + i) as f32 / SR;
                    (t * hz * std::f32::consts::TAU).sin() * 0.4
                });
                let mut r = l;
                let (_, report) =
                    applause_rt::alloc::count_allocs(|| got.plugin.process(&mut l, &mut r, &[]));
                assert_eq!(report.count, 0, "{report}");
            }
            let mut frequency = None;
            link.levels(|port, value| {
                if port == FREQUENCY {
                    frequency = Some(value);
                }
            });
            frequency
        };
        assert_eq!(heard(link, 440.0), None, "nobody is looking");
        link.open();
        let a = heard(link, 440.0).expect("a reading");
        assert!((a - 440.0).abs() < 1.0, "{a}");
        let e = heard(link, 330.0).expect("a new reading");
        assert!((e - 330.0).abs() < 1.0, "{e}");
        link.close();
    }

    /// Params mirror control ports: they enumerate with sane ranges and a set
    /// round-trips through the live port (with livi clamping to range).
    #[test]
    fn params_are_control_ports_and_round_trip() {
        let _alone = crate::real_plugins::alone();
        let found = scan_lv2();
        let Some((desc, uri)) = found.iter().find_map(|d| match &d.key {
            PluginKey::Lv2 { uri } => (!d.name.is_empty()).then(|| (d, uri.clone())),
            _ => None,
        }) else {
            eprintln!("no LV2 plugins installed — skipping");
            return;
        };
        let mut got = instantiate_lv2(&uri, SR, BLOCK).expect("instantiate");
        let params = got.plugin.params();
        if params.is_empty() {
            eprintln!("'{}' has no control ports — skipping round-trip", desc.name);
            return;
        }
        for p in &params {
            assert!(p.min < p.max, "param {} range inverted", p.name);
            assert!(
                p.default >= p.min && p.default <= p.max,
                "param {} default outside range",
                p.name
            );
        }
        let target = &params[0];
        let mid = (target.min + target.max) * 0.5;
        got.plugin.set_param(target.id, mid);
        let read_back = got
            .plugin
            .params()
            .into_iter()
            .find(|p| p.id == target.id)
            .expect("param still enumerable");
        assert!(
            (read_back.value - mid).abs() < 1e-4,
            "set {} to {mid}, read back {}",
            target.name,
            read_back.value
        );
    }

    /// Through the one plugin a tempo reaches here and through one it has no
    /// business with: the tuner never asked.
    #[test]
    fn only_a_plugin_that_asks_is_told_where_the_song_is() {
        let _alone = crate::real_plugins::alone();
        let make = |uri: &str| {
            let there = lv2_world().world.plugin_by_uri(uri).is_some();
            there.then(|| instantiate_lv2(uri, SR, BLOCK).expect("instantiate"))
        };
        match make("http://gareus.org/oss/lv2/tuna#one") {
            Some(tuner) => assert!(!tuner.plugin.follows_song()),
            None => eprintln!("no tuner — skipping"),
        }
        let Some(mut delay) = make("urn:ardour:a-delay") else {
            eprintln!("no a-Delay — skipping");
            return;
        };
        assert!(delay.plugin.follows_song());
        let mut at = SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: 0,
            beat: 0.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        };
        let (mut l, mut r) = ([0.1; BLOCK], [0.1; BLOCK]);
        for block in 0..50 {
            let jump = SongPosition {
                frame: 100,
                sample: 0,
                beat: 0.0,
                ..at
            };
            let (_, report) = applause_rt::alloc::count_allocs(|| {
                delay.plugin.set_song(&[at, jump]);
                delay.plugin.process(&mut l, &mut r, &[]);
            });
            assert_eq!(report.count, 0, "block {block}: {report}");
            at = jump.after((BLOCK - 100) as u32, f64::from(SR));
            at.frame = 0;
        }
    }
}
