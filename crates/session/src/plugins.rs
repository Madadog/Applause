//! **The plugin park** — where live plugin instances are kept.
//!
//! The document holds a [`PluginRef`]: a *key*, not a plugin. Something has to
//! turn that key into a running processor, keep it running across the hundreds
//! of recompiles an editing session performs, and let go of it when the plugin
//! is removed. That is this.
//!
//! # A hosted plugin has two halves, and they live in different places
//!
//! `applause-hosts` returns both: a `Box<dyn Plugin>` — the thing the audio
//! thread calls — and, for CLAP and VST3, a **main-thread handle**. The
//! processor half is *given away*: [`Cells`] takes
//! ownership and the engine never gives it back except to the disposal thread.
//! The handle half stays here, and it is what makes two things possible that
//! would otherwise be impossible once the engine owns the processor:
//!
//! * **Saving a patch.** A CLAP plugin's state is a blob only the plugin can
//!   produce, and only from the main thread. [`PluginPark::capture`] asks.
//! * **Opening its window.** A plugin GUI is a main-thread object bound to the
//!   same instance.
//!
//! Handles are keyed by [`ProcessorId`], which a chain reorder does not change.
//!
//! # Failure is remembered
//!
//! A plugin that won't load — a `.clap` bundle deleted since the project was
//! saved — must not be retried on every recompile, because that is a `dlopen`
//! per fader move. The failure is recorded, the slot stays empty (the engine
//! passes audio through a processor it has no instance for), and
//! [`PluginPark::missing`] can tell the user which plugin their mix is missing
//! rather than leaving them to wonder why it sounds wrong.
//!
//! One that runs in a process of its own can also end later, while it plays
//! ([`PluginPark::troubles`]). It is carried all the same, for the same reason,
//! until somebody has it started again ([`crate::Session::restart_plugin`]).
//!
//! # Oversampled only where the song is exported
//!
//! Such a plugin is made twice for as long as an export takes: the one that is
//! played is put by, with its window and everything in it, and another at the
//! higher rate, with the same patch, has its place. The park tells the engine of
//! the other one, and asks everything else of the first. What puts it by is the
//! [`Home`] it is lent out with: the engine lets go of it, and there it is.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_dsp::oversampled::{self, Home, Oversampled};
use applause_engine::{Cells, Config, NodeId, Program};
use applause_hosts::apart::{Keeper, Trouble};
use applause_hosts::{
    instantiate_plugin_ref, load_handle_state, save_handle_state, GuiHome, GuiTick, HostWindow,
    PluginHandle,
};
use applause_model::clip::AudioSource;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginInstance, PluginRef, PluginSlot, State};
use applause_model::{Document, Event};
use applause_plugin::{Out, ParamInfo, Plugin, PluginKind, Recording, Watch, MAX_BLOCK};
use applause_scan::Apart;

use crate::foretell::coming;

/// How long reading plugins' parameter values may hold up the main thread at a
/// time: in building one, and in a frame. Enough for thousands from all but the
/// slowest to answer.
const PARAM_BUDGET: Duration = Duration::from_millis(1);

/// And reading those the document holds, once a preset was loaded in a plugin's
/// window: it has just done more than that itself.
const HELD_BUDGET: Duration = Duration::from_millis(50);

/// The outputs of the instruments from elsewhere that have more than one, without their
/// first, by the plugin's own names for them.
pub type Offers = BTreeMap<ProcessorId, Vec<Out>>;

/// What an instrument was told is coming.
#[derive(Default)]
struct Told {
    /// The events it was read from, if it has been told anything: the same
    /// ones say the same.
    from: Option<Arc<[applause_engine::Event]>>,
    notes: Vec<applause_plugin::Foretold>,
}

/// One parked plugin: what it is, its main-thread half, and what it costs.
struct Parked {
    /// The key it was built from. A different key at the same id means rebuild.
    plugin: PluginRef,
    /// Where a running built-in takes a new chunk, if it can. One that can is
    /// never rebuilt for it, and its notes go on sounding; and since the
    /// document holds all the state it has, no chunk *is* a blank one to it.
    desk: Option<std::sync::Arc<dyn applause_plugin::TakesState>>,
    /// What it was last told is coming, for one that
    /// [looks ahead](applause_plugin::TakesState::looks_ahead); `None` for the
    /// rest.
    told: Option<Told>,
    /// CLAP/VST3 only. Built-ins and LV2 keep their whole state in parameters.
    handle: Option<PluginHandle>,
    /// Its state when it was last looked at, once its editor has been open.
    seen: Option<State>,
    /// Latency in samples, read once after the patch was restored.
    latency: u32,
    /// Whether it has the notes of its side-chain's source too.
    hears: bool,
    /// The parameter it is made anew for: [`Plugin::settled`].
    settled: Option<u32>,
    /// What the plugin says its parameters are, read once at build time.
    ///
    /// Kept here because it cannot be asked for later: the `Box<dyn Plugin>` is
    /// **given away** to the engine and only the audio thread may touch it
    /// afterwards. A parameter list is static for the life of an instance, so
    /// reading it on the way past costs one allocation per plugin and is the
    /// only chance there is. This is what an inspector draws.
    ///
    /// Each `value` is what the plugin held **before** the document's own
    /// parameters were put on it: the patch in its state chunk, or the one it
    /// starts with. That is what a parameter goes back to when the document
    /// drops it, and is often not its `default` (Surge XT starts with 401 of
    /// 775 elsewhere).
    params: Vec<ParamInfo>,
    /// How many of `params`, from the front, have had that value read; the rest
    /// are still at their default. See [`PARAM_BUDGET`].
    read: usize,
    /// The document's parameter values as of the last time this instance was
    /// synced with it.
    ///
    /// The park is the only thing that knows whether the engine needs telling
    /// about a parameter, because it is the only thing that knows whether the
    /// instance was **carried** or freshly built. A fresh one already has the
    /// values (see [`PluginPark::build`]); a carried one has whatever it had
    /// before, and the difference between these and the document is exactly
    /// what has to travel.
    applied: Vec<(u32, f64)>,
    /// Why there is no instance, if it failed to load.
    failure: Option<String>,
    /// The state chunk this instance was built from or last gave up. A
    /// document naming a *different* one — a preset loaded, or one undone —
    /// rebuilds the instance from it, because a chunk is loaded into a plugin
    /// before it starts, not into one that is running. See
    /// [`carries`](PluginPark::carries).
    state: Option<State>,
    /// The recordings it was last given to play, and which of them could be
    /// read: one that could not be then may be there now.
    sounds: Vec<(AudioSource, bool)>,
    /// Where it can be watched at work, asked for on the way past like
    /// `params`.
    watch: Option<Arc<Watch>>,
    /// It was made in a process of its own, or was meant to be.
    apart: bool,
    kind: PluginKind,
    /// How many times the project's rate it was made for.
    times: usize,
    /// It was made with every output awake: see [`Fit::outs`].
    awake: bool,
    /// Where it comes back to when the engine lets go of it, for one that
    /// another stands in for while the song is exported.
    home: Option<Home>,
    /// The engine does not have it: it is there, or on its way.
    away: bool,
}

/// How a plugin is to be made: how many times the project's rate it is run at,
/// whether it is to be had back, and whether its outputs past the first are heard, for
/// one that has to know.
#[derive(Clone, Copy, PartialEq)]
struct Fit {
    times: usize,
    lent: bool,
    outs: bool,
}

impl Parked {
    fn fit(&self) -> Fit {
        Fit {
            times: self.times,
            lent: self.home.is_some(),
            outs: self.awake,
        }
    }

    /// Whether what is settled when it is made is as `params` have it.
    fn is_settled(&self, params: &[(u32, f64)]) -> bool {
        let Some(id) = self.settled else {
            return true;
        };
        let of = |all: &[(u32, f64)]| {
            let set = all.iter().find(|p| p.0 == id).map(|p| p.1 as f32);
            set.or_else(|| self.params.iter().find(|i| i.id == id).map(|i| i.value))
        };
        of(params) == of(&self.applied)
    }
}

/// Where a recording is asked for, and by which plugin: `None` is one that
/// could not be read.
pub type Hear<'a> = dyn Fn(&PluginRef, &AudioSource) -> Option<Arc<dyn Recording>> + 'a;

/// A recording at a multiple of the project's rate, for a plugin that is run
/// there and takes it to be at its own.
struct Faster(Vec<Vec<f32>>);

impl Faster {
    /// `sound` as it is for one that is told at what rate it was recorded.
    fn of(sound: Arc<dyn Recording>, times: usize) -> Arc<dyn Recording> {
        if times == 1 || sound.rate() > 0.0 {
            return sound;
        }
        // Only what the one is to the other counts.
        let times = times as u32;
        let each = (0..sound.channels())
            .map(|c| applause_audio_file::resample(sound.channel(c), 48_000, 48_000 * times));
        Arc::new(Faster(each.collect()))
    }
}

impl Recording for Faster {
    fn channels(&self) -> usize {
        self.0.len()
    }

    fn frames(&self) -> usize {
        self.0.first().map_or(0, Vec::len)
    }

    fn channel(&self, c: usize) -> &[f32] {
        self.0.get(c).map_or(&[], |c| c)
    }
}

/// The recordings `instance` plays at `times` the project's rate, as
/// [`Parked::sounds`] remembers them and as a desk is given them.
fn given(
    instance: &PluginInstance,
    times: usize,
    hear: &Hear<'_>,
) -> (Vec<(AudioSource, bool)>, Vec<Option<Arc<dyn Recording>>>) {
    let each = instance.sounds.iter().map(|source| {
        let sound = hear(&instance.plugin, source).map(|s| Faster::of(s, times));
        ((source.clone(), sound.is_some()), sound)
    });
    each.unzip()
}

/// Where hosted plugins run: which in processes of their own, and who has those.
#[derive(Clone, Default)]
pub(crate) struct Hosting {
    pub apart: Apart,
    pub keeper: Arc<Keeper>,
}

/// The live plugin instances of one session.
#[derive(Default)]
pub struct PluginPark {
    parked: BTreeMap<ProcessorId, Parked>,
    /// What the engine has instead of some of them while the song is exported:
    /// see the [module](self).
    standing_in: BTreeMap<ProcessorId, Parked>,
    /// The next program is for writing the song to a file.
    pub(crate) exporting: bool,
    pub(crate) hosting: Hosting,
    sample_rate: f32,
    max_block: usize,
    /// What the last captures replaced, for the states there are to undo to:
    /// see [`moved_on`](Self::moved_on).
    moved_on: Vec<(ProcessorId, State, State)>,
    /// How often one was made, or was tried to be.
    pub(crate) tries: u64,
    offers: Offers,
    /// The instruments one of whose outputs is on a track of its own.
    heard_apart: Vec<ProcessorId>,
}

impl PluginPark {
    /// A park that will build its plugins for `cfg`.
    pub fn new(cfg: &Config) -> Self {
        Self {
            parked: BTreeMap::new(),
            standing_in: BTreeMap::new(),
            exporting: false,
            hosting: Hosting::default(),
            sample_rate: cfg.sample_rate,
            max_block: cfg.max_block,
            moved_on: Vec::new(),
            tries: 0,
            offers: Offers::new(),
            heard_apart: Vec::new(),
        }
    }

    /// An empty one that will run plugins where this one does.
    pub(crate) fn emptied(&self) -> Self {
        Self {
            parked: BTreeMap::new(),
            standing_in: BTreeMap::new(),
            exporting: false,
            hosting: self.hosting.clone(),
            sample_rate: self.sample_rate,
            max_block: self.max_block,
            moved_on: Vec::new(),
            tries: 0,
            offers: Offers::new(),
            heard_apart: Vec::new(),
        }
    }

    /// Bring the park in line with `document`, returning the instances the
    /// engine must be handed.
    ///
    /// Everything already running and unchanged is **absent** from the result,
    /// which is how [`Cells::for_program`] is told to carry it: a hole means
    /// "you already have this one". That is the whole reason an editing session
    /// doesn't re-instantiate its plugins on every keystroke.
    ///
    /// `hear` is where the recordings a plugin plays are asked for.
    pub fn reconcile(&mut self, document: &Document, hear: &Hear<'_>) -> Handover {
        let mut fresh = BTreeMap::new();
        let mut moved = Vec::new();
        let mut wanted = Vec::new();

        for track in document.strips() {
            for instance in track.instrument.iter().chain(&track.fx) {
                wanted.push(instance.id);
                if self.is_stood_in_for(instance) {
                    fresh.extend(self.stand_in(instance, hear).map(|p| (instance.id, p)));
                    continue;
                }
                self.standing_in.remove(&instance.id);
                if self.parked.get(&instance.id).is_some_and(|p| p.away) {
                    let back = self.bring_back(instance, hear);
                    fresh.extend(back.map(|p| (instance.id, p)));
                    continue;
                }
                if self.carries(instance) {
                    self.sync_state(instance, hear);
                    self.sync_params(instance, &mut moved);
                    continue;
                }
                if let Some(plugin) = self.build(instance, hear) {
                    fresh.insert(instance.id, plugin);
                }
            }
        }

        // A processor the document no longer has is gone for good, and its
        // editor goes now. The plugin itself is taken apart later, when the
        // engine has let go of it as well (`applause_hosts::tidy`).
        for (id, p) in self.parked.iter_mut() {
            if !wanted.contains(id) {
                if let Some(h) = p.handle.as_mut() {
                    h.close_gui();
                }
            }
        }
        self.parked.retain(|id, _| wanted.contains(id));
        self.offers.retain(|id, _| wanted.contains(id));
        self.standing_in.retain(|id, _| wanted.contains(id));
        Handover { fresh, moved }
    }

    /// How `instance` is to be made for playing.
    fn fit(&self, instance: &PluginInstance) -> Fit {
        let told = matches!(instance.plugin, PluginRef::Vst3 { .. });
        let over = &instance.oversampling;
        Fit {
            times: over.at(self.sample_rate, false),
            lent: over.at(self.sample_rate, true) != over.at(self.sample_rate, false),
            outs: told && self.heard_apart.contains(&instance.id),
        }
    }

    /// Whether another has the place of `instance` in the program to come.
    fn is_stood_in_for(&self, instance: &PluginInstance) -> bool {
        self.exporting && self.fit(instance).lent
    }

    /// Have another made in the place of `instance`, as it is at this moment, for
    /// as long as the song is exported. `None` if there is one, or cannot be: the
    /// engine keeps what it has then, and [`unfit`](Self::unfit) says so.
    fn stand_in(
        &mut self,
        instance: &PluginInstance,
        hear: &Hear<'_>,
    ) -> Option<Box<dyn Plugin>> {
        if self.standing_in.contains_key(&instance.id) {
            return None;
        }
        // One that was never played goes straight to where it is put by.
        if !self.carries(instance) {
            drop(self.build(instance, hear));
            self.parked.get_mut(&instance.id)?.away = true;
        }
        if self.parked.get(&instance.id)?.failure.is_some() {
            return None;
        }
        let mut now = instance.clone();
        now.state = self.capture(instance.id).or(now.state);
        let fit = Fit {
            times: instance.oversampling.at(self.sample_rate, true),
            lent: false,
            outs: self.fit(instance).outs,
        };
        let (parked, plugin) = self.make(&now, hear, fit);
        self.standing_in.insert(instance.id, parked);
        if plugin.is_some() {
            self.parked.get_mut(&instance.id)?.away = true;
        }
        plugin
    }

    /// Have the engine play the one again that was put by, as it was left but for
    /// what has been edited since.
    fn bring_back(
        &mut self,
        instance: &PluginInstance,
        hear: &Hear<'_>,
    ) -> Option<Box<dyn Plugin>> {
        let p = self.parked.get(&instance.id)?;
        let inner = p.home.as_ref().and_then(|home| {
            let mut home = home.lock().unwrap_or_else(|e| e.into_inner());
            home.take()
        });
        let Some(inner) = inner.filter(|_| self.carries(instance)) else {
            // What is in it is all there is to go by, if the document says no other.
            let mut now = instance.clone();
            if self.carries(instance) {
                now.state = self.capture(instance.id).or(now.state);
            }
            self.close_gui(instance.id);
            let plugin = self.build(&now, hear);
            self.parked.get_mut(&instance.id)?.state = instance.state.clone();
            return plugin;
        };
        let p = self.parked.get_mut(&instance.id)?;
        p.away = false;
        let plugin = Oversampled::new(inner, 1, self.sample_rate);
        let mut plugin = plugin.with_home(p.home.clone()?);
        // Nothing of what it played before the export is to be heard after it.
        plugin.all_notes_off();
        plugin.prepare(self.sample_rate, self.max_block);
        self.sync_state(instance, hear);
        let mut moved = Vec::new();
        self.sync_params(instance, &mut moved);
        for m in moved {
            plugin.set_param(m.param, m.value);
        }
        Some(Box::new(plugin))
    }

    /// Whether anything is there only for an export.
    pub(crate) fn stands_in(&self) -> bool {
        !self.standing_in.is_empty()
    }

    /// Why the first plugin that is to be oversampled in an export cannot be.
    pub(crate) fn unfit(&self) -> Option<String> {
        self.standing_in.values().find_map(|p| {
            let why = p.failure.as_ref()?;
            let name = p.plugin.called();
            let rate = self.sample_rate * p.times as f32 / 1000.0;
            Some(format!("{name} could not be run at {rate} kHz: {why}"))
        })
    }

    /// Note which instruments have outputs on tracks of their own in `document`, which is
    /// part of how some are made. First of all, before [`misfits`](Self::misfits).
    pub(crate) fn hear_apart(&mut self, document: &Document) {
        let heard = document.tracks.iter().filter_map(|t| t.hears);
        let from = heard.filter_map(|of| document.track(of.track)?.instrument.as_ref());
        self.heard_apart = from.map(|i| i.id).collect();
    }

    /// What there is to be had apart.
    pub fn offers(&self) -> &Offers {
        &self.offers
    }

    /// The plugins with an inside of their own that run at another rate than
    /// `document` says by now.
    pub(crate) fn misfits(&self, document: &Document) -> Vec<ProcessorId> {
        let all = document.strips().flat_map(|t| t.instrument.iter().chain(&t.fx));
        let misfit = |i: &&PluginInstance| {
            let p = self.parked.get(&i.id).filter(|p| p.plugin == i.plugin);
            p.is_some_and(|p| p.handle.is_some() && p.fit() != self.fit(i))
        };
        all.filter(misfit).map(|i| i.id).collect()
    }

    /// The one the engine has for `id`, or is about to.
    fn playing(&self, id: ProcessorId) -> Option<&Parked> {
        let other = self.standing_in.get(&id).filter(|p| p.failure.is_none());
        other.or_else(|| self.parked.get(&id))
    }

    /// Tell the instruments that look ahead what `program` will send them, where
    /// that is not what they were told last time.
    pub fn foretell(&mut self, document: &Document, program: &Program) {
        for track in &document.tracks {
            let Some(id) = track.instrument.as_ref().map(|i| i.id) else {
                continue;
            };
            let other = self.standing_in.get_mut(&id);
            let Some(p) = other.or_else(|| self.parked.get_mut(&id)) else {
                continue;
            };
            let (Some(told), Some(desk)) = (&mut p.told, &p.desk) else {
                continue;
            };
            let node = program.node_index(NodeId(track.id.get()));
            let events = node.map(|i| &program.nodes()[i].events);
            if let (Some(a), Some(b)) = (&told.from, events) {
                if Arc::ptr_eq(a, b) {
                    continue;
                }
            }
            let mut coming = coming(events.map_or(&[], |e| &e[..]));
            for note in &mut coming {
                note.at *= p.times as u64;
                note.samples = note.samples.saturating_mul(p.times as u32);
            }
            told.from = events.cloned();
            if told.notes != coming {
                desk.foretell(&coming);
                told.notes = coming;
            }
        }
    }

    /// The instruments that have not worked out yet what they were foretold, and
    /// how much of it is left.
    pub fn waiting(&self) -> Vec<(ProcessorId, usize)> {
        let left = |p: &Parked| p.desk.as_ref().map_or(0, |d| d.waiting());
        let all = self.parked.iter().chain(&self.standing_in);
        let all = all.map(|(id, p)| (*id, left(p)));
        all.filter(|(_, left)| *left > 0).collect()
    }

    /// Wait until every plugin has what a parameter asked of it in the block just
    /// rendered. See [`TakesState::catching_up`](applause_plugin::TakesState::catching_up).
    pub fn catch_up(&self, patience: Duration) {
        crate::session::catch_up(&self.desks(), patience);
    }

    /// Where every plugin that has one takes what it is given, for whoever renders
    /// with them on another thread.
    pub fn desks(&self) -> Vec<Arc<dyn applause_plugin::TakesState>> {
        self.parked
            .values()
            .chain(self.standing_in.values())
            .filter_map(|p| p.desk.clone())
            .collect()
    }

    /// Put `desk` in the place of the one the processor has.
    #[cfg(test)]
    pub(crate) fn seat(&mut self, id: ProcessorId, desk: Arc<dyn applause_plugin::TakesState>) {
        self.parked.get_mut(&id).expect("it is parked").desk = Some(desk);
    }

    /// Hand a **carried** instance the chunk the document has now, if it has
    /// a [`desk`](Parked::desk) to leave it on and has not got it.
    fn sync_state(&mut self, instance: &PluginInstance, hear: &Hear<'_>) {
        let Some(p) = self.parked.get_mut(&instance.id) else {
            return;
        };
        let Some(desk) = &p.desk else { return };
        let given = (!instance.sounds.is_empty() || !p.sounds.is_empty())
            .then(|| given(instance, p.times, hear))
            .filter(|(told, _)| *told != p.sounds);
        if let Some((told, sounds)) = &given {
            desk.put_sounds(sounds);
            p.sounds.clone_from(told);
        }
        if given.is_some() || p.state != instance.state {
            desk.put_state(instance.state.as_deref());
            p.state = instance.state.clone();
        }
    }

    /// The parameter moves a **carried** instance has not heard yet.
    ///
    /// Only carried ones, and that is the whole design. A fresh instance was
    /// built with the document's values already on it, so it needs no message —
    /// which is also what makes it impossible to emit a move for a processor
    /// the engine has not been given yet, and what keeps opening a project from
    /// putting hundreds of redundant messages into a 64-slot ring.
    ///
    /// It is the coalescer too: a value that has not changed since the last
    /// reconcile is not a move, so a slider dragged for a second sends about
    /// sixty messages rather than sixty per parameter the plugin has.
    fn sync_params(&mut self, instance: &PluginInstance, moved: &mut Vec<Move>) {
        let Some(p) = self.parked.get_mut(&instance.id) else {
            return;
        };
        if p.applied == instance.params {
            return;
        }
        for &(param, value) in &instance.params {
            if p.applied.iter().any(|&(q, v)| q == param && v == value) {
                continue;
            }
            moved.push(Move {
                processor: instance.id,
                param,
                value: value as f32,
            });
        }
        // A parameter the document *dropped* — undoing the first tweak of a
        // knob, which is what `ParamsReplaced` does. No value means whatever
        // the plugin had, which the park knows and the document does not.
        for &(param, _) in &p.applied {
            if instance.params.iter().any(|&(q, _)| q == param) {
                continue;
            }
            if let Some(info) = p.params.iter().find(|i| i.id == param) {
                moved.push(Move {
                    processor: instance.id,
                    param,
                    value: info.value,
                });
            }
        }
        p.applied = instance.params.clone();
        // The plugin's *own* window, if it has one open, so a value changed in
        // the generic editor is not contradicted by the knob beside it. These
        // are the document's moves only; an automation lane moves a parameter
        // on the audio thread, and the handle hears of that for itself.
        let pushes: Vec<(u32, f32)> = moved
            .iter()
            .filter(|m| m.processor == instance.id)
            .map(|m| (m.param, m.value))
            .collect();
        for (param, value) in pushes {
            self.push_param(instance.id, param, value);
        }
    }

    /// Rebuild **everything**, for a sample-rate or block-size change.
    ///
    /// Every id survives; every instance must not, because `prepare` is how a
    /// plugin sizes its buffers and a plugin prepared for 48 kHz will produce
    /// something at 96 that is merely wrong rather than obviously broken. The
    /// engine expresses this without a special case: the cells are all `Some`.
    pub fn rebuild(&mut self, document: &Document, cfg: &Config, hear: &Hear<'_>) -> Handover {
        self.retune(cfg);
        self.reconcile(document, hear)
    }

    /// Point the park at a new [`Config`] and forget every instance, **without**
    /// building the replacements.
    ///
    /// For a caller whose next act is a publish anyway: the reconcile that
    /// publish does is what rebuilds them, and it is the one whose handover
    /// actually reaches the engine. Doing it here as well would leave the park
    /// believing it had handed over instances that went into a `Handover`
    /// nobody sent — so the *real* publish would carry cells the new engine has
    /// never seen, which is a reconcile fault and a silent track.
    pub fn retune(&mut self, cfg: &Config) {
        self.sample_rate = cfg.sample_rate;
        self.max_block = cfg.max_block;
        // Every instance is about to be forgotten, so every editor bound to one
        // must go first — see the same rule in [`reconcile`](Self::reconcile).
        self.close_all_guis();
        self.parked.clear();
        self.standing_in.clear();
    }

    /// Whether the running instance for `instance` can be carried as-is.
    ///
    /// Not when the document names a state chunk other than the one the
    /// instance holds, unless it takes one while it runs. A document with *no* chunk is carried, though: that
    /// means "nothing captured yet", not "a blank patch", and is what every
    /// undo snapshot from before the first save holds — rebuilding on it
    /// would reset a plugin whenever an old edit was undone.
    ///
    /// And not when a parameter has moved that is settled when it is made, or it
    /// is to run at another rate.
    fn carries(&self, instance: &PluginInstance) -> bool {
        match self.parked.get(&instance.id) {
            // A failed load is "carried" too: there is nothing to hand over, and
            // retrying every recompile is a `dlopen` per fader move.
            Some(p) if p.failure.is_some() => {
                p.plugin == instance.plugin
                    && (p.times, p.awake) == (self.fit(instance).times, self.fit(instance).outs)
            }
            Some(p) => {
                p.plugin == instance.plugin
                    && p.fit() == self.fit(instance)
                    && (instance.state.is_none() || p.state == instance.state || p.desk.is_some())
                    && p.is_settled(&instance.params)
            }
            None => false,
        }
    }

    /// Instantiate `instance` and restore its patch, parking the main-thread
    /// half. `None` if it could not be loaded.
    fn build(&mut self, instance: &PluginInstance, hear: &Hear<'_>) -> Option<Box<dyn Plugin>> {
        let (parked, plugin) = self.make(instance, hear, self.fit(instance));
        self.parked.insert(instance.id, parked);
        plugin
    }

    /// Both halves of `instance`, the second if it could be made.
    fn make(
        &mut self,
        instance: &PluginInstance,
        hear: &Hear<'_>,
        fit: Fit,
    ) -> (Parked, Option<Box<dyn Plugin>>) {
        self.tries += 1;
        let apart = self.hosting.apart.wants(&instance.plugin);
        let times = fit.times;
        let (plugin, rate) = (&instance.plugin, self.sample_rate * times as f32);
        let block = match times {
            1 => self.max_block,
            _ => MAX_BLOCK,
        };
        let built = match (apart, self.fell_over(plugin, times)) {
            (false, _) => instantiate_plugin_ref(plugin, rate, block, fit.outs),
            (true, None) => self.hosting.keeper.make(plugin, rate, block, fit.outs),
            (true, Some(why)) => Err(why.into()),
        };
        let mut built = match built {
            Ok(built) => built,
            Err(why) => {
                let parked = Parked {
                    plugin: instance.plugin.clone(),
                    desk: None,
                    told: None,
                    handle: None,
                    seen: None,
                    latency: 0,
                    hears: false,
                    settled: None,
                    params: Vec::new(),
                    read: 0,
                    applied: Vec::new(),
                    failure: Some(why),
                    state: None,
                    sounds: Vec::new(),
                    watch: None,
                    apart,
                    kind: PluginKind::Effect,
                    times,
                    awake: fit.outs,
                    home: None,
                    away: false,
                };
                return (parked, None);
            }
        };

        // The state chunk **first**, then the parameters: a chunk is a whole
        // patch and would otherwise overwrite the individual values the document
        // holds — which are the ones the user last moved, and the ones an
        // automation lane was written against.
        if let (Some(chunk), Some(handle)) = (&instance.state, built.handle.as_mut()) {
            load_handle_state(handle, chunk);
        }
        let desk = built.plugin.takes_state();
        let mut sounds = Vec::new();
        if let Some(desk) = &desk {
            if !instance.sounds.is_empty() {
                let (told, heard) = given(instance, times, hear);
                desk.put_sounds(&heard);
                sounds = told;
            }
            if instance.state.is_some() || !sounds.is_empty() {
                desk.put_state(instance.state.as_deref());
            }
        }
        // Between the two: see [`Parked::params`].
        let (params, read) = match built.handle.as_mut() {
            Some(handle) => {
                let mut list = handle.param_list().unwrap_or_else(|| built.plugin.params());
                let until = Instant::now() + PARAM_BUDGET;
                let read = handle.read_params(&mut list, &|_| false, until);
                (list, read)
            }
            None => {
                let list = built.plugin.params();
                let read = list.len();
                (list, read)
            }
        };
        for &(param, value) in &instance.params {
            built.plugin.set_param(param, value as f32);
        }

        match built.plugin.outs() {
            outs if outs.is_empty() => drop(self.offers.remove(&instance.id)),
            outs => drop(self.offers.insert(instance.id, outs)),
        }
        // Around it last of all, when it is as late as it is going to be.
        let mut plugin = built.plugin;
        let home = fit.lent.then(Home::default);
        if times > 1 || fit.lent {
            let around = Oversampled::new(plugin, times, self.sample_rate);
            plugin = Box::new(match &home {
                Some(home) => around.with_home(home.clone()),
                None => around,
            });
        }

        let parked = Parked {
            plugin: instance.plugin.clone(),
            told: desk
                .as_ref()
                .filter(|d| d.looks_ahead())
                .map(|_| Told::default()),
            desk,
            handle: built.handle,
            // Read *after* the patch: a plugin's latency can depend on its
            // settings (a linear-phase EQ, an oversampling saturator), and
            // reading it before would compensate for the wrong amount.
            seen: None,
            latency: plugin.latency(),
            hears: plugin.hears_notes(),
            settled: plugin.settled(),
            params,
            read,
            // What was just set on it, so the first reconcile after
            // this one reports nothing rather than every value again.
            applied: instance.params.clone(),
            failure: None,
            state: instance.state.clone(),
            sounds,
            watch: plugin.watch(),
            apart,
            kind: plugin.kind(),
            times,
            awake: fit.outs,
            home,
            away: false,
        };
        (parked, Some(plugin))
    }

    /// Why another copy of `plugin` could not be made in a process of its own, at
    /// that many times the rate.
    /// Each try starts one, and may wait for it as long as that is allowed to
    /// take: not once for every copy in a project.
    fn fell_over(&self, plugin: &PluginRef, times: usize) -> Option<&str> {
        let all = self.parked.values().chain(self.standing_in.values());
        let mut all = all.filter(|p| p.apart && p.times == times);
        all.find_map(|p| p.failure.as_deref().filter(|_| p.plugin == *plugin))
    }

    /// The plugins whose process has ended under them, or does not answer, and
    /// what is known about that.
    pub fn troubles(&self) -> Vec<(ProcessorId, String)> {
        let trouble = |p: &Parked| match &p.handle {
            Some(PluginHandle::Apart(h)) => h.trouble(),
            _ => None,
        };
        let all = self.parked.iter();
        all.filter_map(|(id, p)| {
            let why = match trouble(p)? {
                Trouble::Ended(how) => how,
                Trouble::Quiet => "it plays, but answers nothing else".into(),
            };
            Some((*id, why))
        })
        .collect()
    }

    /// Whether `processor` was made, or was to be, in a process of its own.
    pub fn is_apart(&self, processor: ProcessorId) -> bool {
        self.parked.get(&processor).is_some_and(|p| p.apart)
    }

    /// The processors that run somewhere else than they should by now.
    pub(crate) fn misplaced(&self) -> Vec<ProcessorId> {
        let all = self.parked.iter();
        all.filter(|(_, p)| p.apart != self.hosting.apart.wants(&p.plugin))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Every copy of the plugin that `processor` is one of.
    pub(crate) fn copies(&self, processor: ProcessorId) -> Vec<ProcessorId> {
        let Some(plugin) = self.parked.get(&processor).map(|p| &p.plugin) else {
            return Vec::new();
        };
        let all = self.parked.iter();
        all.filter(|(_, p)| p.plugin == *plugin)
            .map(|(id, _)| *id)
            .collect()
    }

    /// What `processor`'s parameters are — name, range, default, whether the
    /// steps are discrete.
    ///
    /// Empty for a processor that failed to load, and empty for one this park
    /// has never built. Both are the same answer to a UI: there is nothing to
    /// draw a slider for.
    pub fn params(&self, processor: ProcessorId) -> &[ParamInfo] {
        self.parked.get(&processor).map_or(&[], |p| &p.params)
    }

    /// Where `processor` can be watched at work, if it is one that shows
    /// anything.
    pub fn watch(&self, processor: ProcessorId) -> Option<&Arc<Watch>> {
        self.parked.get(&processor)?.watch.as_ref()
    }

    pub fn desk(&self, processor: ProcessorId) -> Option<&Arc<dyn applause_plugin::TakesState>> {
        self.parked.get(&processor)?.desk.as_ref()
    }

    /// Watch exactly `these`, asking each for what goes with it, and nobody
    /// else.
    pub fn look(&self, these: &[(ProcessorId, u32)]) {
        for (id, p) in &self.parked {
            let Some(watch) = &p.watch else { continue };
            let asked = these.iter().find(|(p, _)| p == id).map(|(_, a)| *a);
            watch.look(asked.is_some(), asked.unwrap_or(0));
        }
    }

    /// What `param` was at when `processor` was built, and so is still at if
    /// the document has no opinion and nobody has touched it. `None` if it has
    /// not been read (yet).
    pub fn at_rest(&self, processor: ProcessorId, param: u32) -> Option<f32> {
        let p = self.parked.get(&processor)?;
        let read = &p.params[..p.read];
        read.iter().find(|i| i.id == param).map(|i| i.value)
    }

    /// Whether `processor` has the notes of its side-chain's source.
    pub fn hears(&self, processor: ProcessorId) -> bool {
        self.playing(processor).is_some_and(|p| p.hears)
    }

    /// The latency the engine should compensate for `processor`.
    pub fn latency(&self, processor: ProcessorId) -> u32 {
        self.playing(processor).map_or(0, |p| p.latency)
    }

    /// That of every one the engine has.
    pub(crate) fn latencies(&self) -> impl Iterator<Item = (ProcessorId, u32)> + '_ {
        self.parked.keys().map(|id| (*id, self.latency(*id)))
    }

    /// The plugin's own state blob, if it has one to give.
    ///
    /// `None` for a built-in or an LV2 plugin — their state *is* their
    /// parameters, which the document already holds.
    pub fn capture(&mut self, processor: ProcessorId) -> Option<State> {
        save_handle_state(self.parked.get_mut(&processor)?.handle.as_mut()?).map(State::from)
    }

    /// Fold one live plugin's state blob into `document`, as
    /// [`capture_all`](Self::capture_all) does for every one. `None` when it
    /// has no blob, or the document already held this one.
    pub fn capture_one(
        &mut self,
        document: &mut Document,
        track: TrackId,
        slot: PluginSlot,
        processor: ProcessorId,
    ) -> Option<Event> {
        let chunk = self.capture(processor)?;
        if let Some(p) = self.parked.get_mut(&processor) {
            let was = p.state.replace(chunk.clone());
            if let Some(was) = was.filter(|was| *was != chunk) {
                self.moved_on.push((processor, was, chunk.clone()));
            }
            p.seen = p.seen.take().map(|_| chunk.clone());
        }
        document.capture_plugin_state(track, slot, Some(chunk))
    }

    /// The plugins whose state turned out to be another one than was known when
    /// it was captured, with the two. For
    /// [`History::state_moved`](applause_model::History::state_moved).
    pub fn moved_on(&mut self) -> Vec<(ProcessorId, State, State)> {
        std::mem::take(&mut self.moved_on)
    }

    /// Fold every live plugin's state blob into `document`, ready to save, and
    /// return the events a second client folds to agree.
    ///
    /// Deliberately not part of an edit: a state chunk is kilobytes, and putting
    /// one on the undo stack for every knob turn is how an undo history becomes
    /// a memory leak. The model agrees — no *command* produces a state event.
    pub fn capture_all(&mut self, document: &mut Document) -> Vec<Event> {
        // Where each parked processor sits, read before the document is
        // borrowed: the model addresses a patch by slot, and the park knows only
        // ids (which is the point — a reorder doesn't disturb it).
        let mut sites = Vec::new();
        for track in document.strips() {
            if let Some(instrument) = &track.instrument {
                sites.push((track.id, PluginSlot::Instrument, instrument.id));
            }
            for (n, fx) in track.fx.iter().enumerate() {
                sites.push((track.id, PluginSlot::Fx(n), fx.id));
            }
        }

        // `None` from a capture means "has no blob", not "its blob is empty" —
        // a built-in or an LV2 plugin — and is skipped: passing it on would
        // *clear* a chunk the document is rightly holding.
        sites
            .into_iter()
            .filter_map(|(track, slot, id)| self.capture_one(document, track, slot, id))
            .collect()
    }

    /// The plugins this session could not load, and why — a list a UI shows
    /// rather than a silence a user has to diagnose.
    pub fn missing(&self) -> Vec<(ProcessorId, &str)> {
        self.parked
            .iter()
            .filter_map(|(id, p)| p.failure.as_deref().map(|why| (*id, why)))
            .collect()
    }

    /// Those of them whose plugin is one of `these`.
    pub(crate) fn failed(&self, these: impl Fn(&PluginRef) -> bool) -> Vec<ProcessorId> {
        let all = self.parked.iter();
        all.filter(|(_, p)| p.failure.is_some() && these(&p.plugin))
            .map(|(id, _)| *id)
            .collect()
    }

    /// The main-thread handle for `processor`, for opening its window.
    pub fn handle(&mut self, processor: ProcessorId) -> Option<&mut PluginHandle> {
        self.parked.get_mut(&processor)?.handle.as_mut()
    }

    // --- the plugin's own editor -------------------------------------------
    //
    // The park is where these belong for the same reason `capture` is: the
    // handle is the main-thread half, this is where it lives, and a frontend
    // asking for it by hand would be one convenience away from owning a
    // plugin's lifetime (boundary law 2). What crosses is a window id and a
    // tick — plain data, no host types.

    /// Where `processor`'s editor wants to live, or why it has none.
    ///
    /// The frontend asks this *first*: [`GuiHome::Embedded`] means it must
    /// build a window before [`open_gui`](Self::open_gui) can be called, and
    /// building one for a plugin that turns out to own its own window is a
    /// stray empty window on the user's desktop.
    pub fn gui_home(&mut self, processor: ProcessorId) -> Result<GuiHome, String> {
        match self.parked.get_mut(&processor) {
            Some(p) => match p.handle.as_mut() {
                Some(h) => h.gui_home(),
                // A built-in has no editor of its own and never will: the
                // generic parameter box *is* its editor.
                None => Err("this plugin has no editor of its own".into()),
            },
            None => Err("no such plugin".into()),
        }
    }

    /// Open `processor`'s editor, into `window` when its home is embedded.
    /// Returns the size it asked to be, if it asked.
    pub fn open_gui(
        &mut self,
        processor: ProcessorId,
        window: Option<HostWindow>,
        title: &str,
    ) -> Result<Option<(u32, u32)>, String> {
        let Some(p) = self.parked.get_mut(&processor) else {
            return Err("no such plugin".into());
        };
        // A UI that cannot read the instance is seeded from what the park read
        // on the way past, so an LV2 editor comes up on the saved patch rather
        // than on the plugin's defaults — and from the document over that,
        // because what the park read was true when the plugin was built.
        let initial: Vec<(u32, f32)> = p
            .params
            .iter()
            .map(|i| match p.applied.iter().find(|(id, _)| *id == i.id) {
                Some(&(id, value)) => (id, value as f32),
                None => (i.id, i.value),
            })
            .collect();
        match p.handle.as_mut() {
            Some(h) => h.open_gui(window, title, &initial),
            None => Err("this plugin has no editor of its own".into()),
        }
    }

    /// Remember what `processor`'s state is, now that its editor is open.
    pub fn remember_state(&mut self, processor: ProcessorId) {
        let state = self.capture(processor);
        if let Some(p) = self.parked.get_mut(&processor) {
            p.seen = state;
        }
    }

    /// Whether a plugin whose editor has been open, or only `one`, has another
    /// state than when this was last asked, or it was opened or saved.
    pub fn states_changed(&mut self, one: Option<ProcessorId>) -> bool {
        let watched: Vec<ProcessorId> = (self.parked.iter())
            .filter(|(id, p)| p.seen.is_some() && one.is_none_or(|one| one == **id))
            .map(|(id, _)| *id)
            .collect();
        let mut changed = false;
        for id in watched {
            let now = self.capture(id);
            let Some(p) = self.parked.get_mut(&id) else { continue };
            if now.is_some() && now != p.seen {
                p.seen = now;
                changed = true;
            }
        }
        changed
    }

    /// Whether `processor`'s editor is open and on screen.
    pub fn gui_visible(&self, processor: ProcessorId) -> bool {
        self.parked
            .get(&processor)
            .and_then(|p| p.handle.as_ref())
            .is_some_and(|h| h.gui_visible())
    }

    /// Whether any plugin has an editor on screen: one in a window we lent it,
    /// or one in a window of its own, which no frontend has a record of.
    pub fn any_gui_visible(&self) -> bool {
        self.parked
            .values()
            .any(|p| p.handle.as_ref().is_some_and(|h| h.gui_visible()))
    }

    /// Hide `processor`'s editor without destroying it, for a host about to
    /// unmap its window. `false` means there was nothing to hide and the caller
    /// should [`close_gui`](Self::close_gui) instead.
    pub fn hide_gui(&mut self, processor: ProcessorId) -> bool {
        self.parked
            .get_mut(&processor)
            .and_then(|p| p.handle.as_mut())
            .is_some_and(|h| h.hide_gui())
    }

    /// Destroy `processor`'s editor. Idempotent.
    pub fn close_gui(&mut self, processor: ProcessorId) {
        if let Some(h) = self
            .parked
            .get_mut(&processor)
            .and_then(|p| p.handle.as_mut())
        {
            h.close_gui();
        }
    }

    /// Drive every open editor for one tick and report what they did.
    ///
    /// Called every frame, and between frames while an editor is on screen
    /// ([`any_gui_visible`](Self::any_gui_visible)): a plugin GUI runs on
    /// host-provided timers, so a host that pumps only when it has something to
    /// draw itself is a host whose plugin windows freeze.
    ///
    /// Removed plugins are taken apart here too. With no editor open and nothing
    /// to draw that waits for the next frame, and costs no more than the memory.
    ///
    /// Also where the parameter values there was no time for when a plugin was
    /// built are read, a few a frame.
    ///
    /// A plugin that says its latency is another now has it looked up
    /// ([`latency`](Self::latency)), and the tick says so. One that says its own
    /// values have all changed, a preset loaded in its window, has those the
    /// document holds read back into the tick's `values`: the document's would
    /// be put over the preset when the project is opened again.
    pub fn pump_guis(&mut self) -> Vec<(ProcessorId, GuiTick)> {
        applause_hosts::tidy();
        let mut until = None;
        self.parked
            .iter_mut()
            .filter_map(|(id, p)| {
                let h = p.handle.as_mut()?;
                if p.read < p.params.len() {
                    let until = *until.get_or_insert_with(|| Instant::now() + PARAM_BUDGET);
                    if Instant::now() < until {
                        // One the document holds has been moved already.
                        let held = |id| p.applied.iter().any(|&(q, _)| q == id);
                        p.read += h.read_params(&mut p.params[p.read..], &held, until);
                    }
                }
                let mut tick = h.pump_gui();
                if let Some(latency) = tick.latency {
                    // It counts in samples of its own.
                    let latency = oversampled::latency(p.times, p.kind, latency);
                    tick.latency = (latency != p.latency).then_some(latency);
                    p.latency = latency;
                }
                // Only with its window open. Many say the same as they take in
                // the chunk they were built with, when what the document holds
                // may not have reached them yet.
                if std::mem::take(&mut tick.stale) && h.gui_visible() {
                    let held = |id| p.applied.iter().any(|&(q, _)| q == id);
                    let (at, mut all): (Vec<_>, Vec<_>) = (p.params.iter().cloned())
                        .enumerate()
                        .filter(|(_, i)| held(i.id))
                        .unzip();
                    let until = Instant::now() + HELD_BUDGET;
                    let mut read = 0;
                    while read < all.len() && Instant::now() < until {
                        match h.read_params(&mut all[read..], &|_| false, until) {
                            0 => break,
                            n => read += n,
                        }
                    }
                    for (at, info) in at.into_iter().zip(&all).take(read) {
                        p.params[at].value = info.value;
                        tick.values.push((info.id, f64::from(info.value)));
                    }
                    // The rest have other values to go back to as well.
                    p.read = 0;
                }
                (tick != GuiTick::default()).then_some((*id, tick))
            })
            .collect()
    }

    /// Tell `processor`'s open editor that a parameter moved somewhere else.
    ///
    /// An LV2 UI is a separate library with its own copy of every knob; without
    /// this, a value changed in the generic editor or by a second client leaves
    /// the plugin's own window showing the old one.
    pub fn push_param(&mut self, processor: ProcessorId, param: u32, value: f32) {
        if let Some(h) = self
            .parked
            .get_mut(&processor)
            .and_then(|p| p.handle.as_mut())
        {
            h.push_param(param, value);
        }
    }

    /// Close every editor. At teardown, and before anything that drops handles:
    /// a plugin's GUI must be destroyed while its instance is still there.
    pub fn close_all_guis(&mut self) {
        for p in self.parked.values_mut() {
            if let Some(h) = p.handle.as_mut() {
                h.close_gui();
            }
        }
    }

    /// A handover never reached the engine: have the next reconcile make these
    /// again, or get them from where they were put by.
    ///
    /// The park's whole carry-or-build decision rests on "what I built last
    /// time is running"; if an update was refused, that is false, and leaving
    /// it uncorrected leaves a processor the engine has no instance for and the
    /// park believes it does — which the engine handles by silently passing
    /// audio through.
    pub(crate) fn unsent(&mut self, processors: &[ProcessorId]) {
        for id in processors {
            let stood_in = self.standing_in.remove(id).is_some();
            match self.parked.get_mut(id).map(|p| (p.home.clone(), p)) {
                // Where it goes as the handover is dropped, unless the engine has
                // it still.
                Some((Some(home), p)) => {
                    let there = home.lock().unwrap_or_else(|e| e.into_inner()).is_some();
                    p.away = !stood_in || there;
                }
                _ => self.forget(&[*id]),
            }
        }
    }

    /// Un-park these processors, so the next reconcile builds them again.
    pub fn forget(&mut self, processors: &[ProcessorId]) {
        for id in processors {
            self.close_gui(*id); // as in `reconcile`: the window cannot outlive the handle
            self.parked.remove(id);
            self.standing_in.remove(id);
        }
    }
}

/// The instances one reconcile decided the engine needs.
///
/// Consumed by [`Handover::cells`], which is the only way it should be spent:
/// the vectors it fills must be exactly parallel to the program's id-sorted
/// arrays, and building them by hand is the kind of mistake that shows up as one
/// plugin inheriting another's voices.
pub struct Handover {
    fresh: BTreeMap<ProcessorId, Box<dyn Plugin>>,
    moved: Vec<Move>,
}

/// One parameter of one processor, on its way to an instance the engine is
/// already running. See [`Control::SetParam`](applause_engine::Control).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub processor: ProcessorId,
    pub param: u32,
    pub value: f32,
}

impl Handover {
    /// Build the cells for `program`, taking the fresh instances and leaving a
    /// hole for everything already running.
    ///
    /// `running` answers "is this node already in the engine?" — the session
    /// knows, because it published the last program.
    pub fn cells(
        mut self,
        program: &Program,
        cfg: &Config,
        running: impl Fn(applause_engine::NodeId) -> bool,
    ) -> Cells {
        Cells::for_program(program, cfg, running, |id| {
            self.fresh.remove(&ProcessorId(id.0))
        })
    }

    /// Which processors this handover carries — what to
    /// call [`unsent`](PluginPark::unsent) if it never arrives.
    pub fn ids(&self) -> Vec<ProcessorId> {
        self.fresh.keys().copied().collect()
    }

    /// The parameter moves for instances the engine is **carrying**.
    ///
    /// A carried plugin keeps its own state across a swap — that is the point
    /// of carrying it — so a value the document changed reaches it by message
    /// or not at all.
    pub fn moved(&self) -> &[Move] {
        &self.moved
    }

    /// How many instances were built. For a test, and for a log line that makes
    /// "why did that edit take 300 ms" answerable.
    pub fn len(&self) -> usize {
        self.fresh.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fresh.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl PluginPark {
        /// Where no plugin plays a recording.
        fn settle(&mut self, document: &Document) -> Handover {
            self.reconcile(document, &|_, _| None)
        }
    }
    use applause_model::ids::TrackId;
    use applause_model::track::{Track, TrackKind};
    use applause_plugin::BuiltinId;

    fn document(plugins: &[(u64, BuiltinId)]) -> Document {
        let mut track = Track::new(TrackId(1), TrackKind::Midi, "t".into());
        for &(id, builtin) in plugins {
            track.fx.push(PluginInstance::new(
                ProcessorId(id),
                PluginRef::Builtin(builtin),
            ));
        }
        Document {
            tracks: vec![track].into(),
            ..Document::default()
        }
    }

    #[test]
    fn a_new_plugin_is_built_and_a_running_one_is_carried() {
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let doc = document(&[(1, BuiltinId::Reverb)]);

        assert_eq!(park.settle(&doc).len(), 1, "nothing was running yet");
        assert_eq!(
            park.settle(&doc).len(),
            0,
            "the same document builds nothing"
        );

        // Adding a second plugin builds only the second.
        let doc = document(&[(1, BuiltinId::Reverb), (2, BuiltinId::Compressor)]);
        assert_eq!(park.settle(&doc).len(), 1, "only the new one");
    }

    /// An instrument that looks ahead is told what the song will send it, again
    /// when that changes, and not when it does not.
    #[test]
    fn what_is_coming_is_told_once_for_each_change_of_it() {
        use applause_model::clip::Clip;
        use applause_model::ids::{ClipId, NoteId};
        use applause_model::note::Note;
        use applause_plugin::{Foretold, TakesState};
        use applause_time::MusicalTime;
        use std::sync::Mutex;

        #[derive(Default)]
        struct Seer(Mutex<Vec<Vec<Foretold>>>);
        impl TakesState for Seer {
            fn put_state(&self, _: Option<&[u8]>) {}
            fn foretell(&self, notes: &[Foretold]) {
                self.0.lock().unwrap().push(notes.to_vec());
            }
        }

        let beat = MusicalTime::BEAT;
        let mut note = Note::plain(NoteId(1), 60, beat, beat, 0.8);
        note.expression.mark = "la".into();
        let mut clip = Clip::new(ClipId(1), beat, beat * 4);
        clip.notes.push(note);
        let mut doc = document(&[]);
        doc.tracks[0].clips.push(clip);
        let synth = PluginRef::Builtin(BuiltinId::Retro);
        doc.tracks[0].instrument = Some(PluginInstance::new(ProcessorId(1), synth));

        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&doc);
        let seer = Arc::new(Seer::default());
        let parked = park.parked.get_mut(&ProcessorId(1)).unwrap();
        assert!(parked.told.is_none(), "the chip synth takes it as it comes");
        parked.desk = Some(seer.clone());
        parked.told = Some(Told::default());

        struct Nothing;
        impl crate::compile::Resources for Nothing {
            fn source(
                &self,
                _: &applause_model::clip::AudioSource,
            ) -> Option<Arc<applause_engine::Source>> {
                None
            }
        }
        let mut publish = |doc: &Document| {
            let ctx = crate::compile::Compile::new(48_000, 1, &Nothing);
            let program = crate::compile::compile(doc, &ctx).unwrap();
            park.foretell(doc, &program);
            seer.0.lock().unwrap().clone()
        };
        let told = publish(&doc);
        let half = 24_000;
        let expected = Foretold {
            at: u64::from(half) * 2,
            pitch: 60,
            samples: half,
            mark: "la".into(),
            slurred: false,
        };
        assert_eq!(told, [vec![expected]]);
        doc.tracks[0].name = "renamed".into();
        assert_eq!(publish(&doc).len(), 1, "it has heard that already");
        doc.tracks[0].clips[0].notes[0].expression.mark = "di".into();
        let told = publish(&doc);
        assert_eq!((told.len(), &*told[1][0].mark), (2, "di"));
        doc.tracks[0].clips.clear();
        assert_eq!(publish(&doc)[2], [], "and that there is nothing left");
    }

    #[test]
    fn a_parked_plugins_parameters_outlive_the_handover() {
        // The whole reason the list is captured at build time: the handover
        // *moves* the `Box<dyn Plugin>` out, and after that only the audio
        // thread may ask it anything. If the park did not keep a copy, an
        // inspector would have nothing to draw the moment the engine took the
        // plugin — which is one frame after it was inserted.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let doc = document(&[(1, BuiltinId::Compressor)]);

        let handover = park.settle(&doc);
        assert_eq!(handover.len(), 1);
        drop(handover); // the engine now owns the processor half

        let params = park.params(ProcessorId(1));
        assert!(!params.is_empty(), "a compressor has knobs");
        assert!(
            params.iter().all(|p| p.max > p.min),
            "a slider needs a range to travel"
        );
        assert!(
            park.params(ProcessorId(99)).is_empty(),
            "a processor nobody built has none"
        );
    }

    #[test]
    fn what_a_parameter_resets_to_is_not_what_the_document_made_it() {
        // The inspector marks it on the slider and a double-click goes there.
        // Read after the document's own values were put on, a built-in gave the
        // document's, and the knob of an opened project reset to where it was.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let mut doc = document(&[(1, BuiltinId::Eq)]);
        park.settle(&doc);
        let fresh = park.params(ProcessorId(1))[0].default;

        doc.tracks[0].fx[0].params = vec![(0, 220.0)];
        let mut park = PluginPark::new(&cfg);
        park.settle(&doc);
        let opened = &park.params(ProcessorId(1))[0];
        assert_ne!(fresh, 220.0);
        assert_eq!((opened.default, opened.value), (fresh, fresh));
    }

    #[test]
    fn a_latency_that_can_be_chosen_is_read_again_when_it_is() {
        use applause_dsp::tune::params::param;
        let mut park = PluginPark::new(&Config::default());
        let mut doc = document(&[(1, BuiltinId::VocalTune)]);
        assert_eq!(park.settle(&doc).len(), 1);
        assert!(park.hears(ProcessorId(1)), "it can follow another track");
        let mixing = park.latency(ProcessorId(1));

        // A knob is only turned; and saying what it was already is no change.
        doc.tracks[0].fx[0].params = vec![(param::SPEED, 3.0), (param::LATENCY, 0.0)];
        assert_eq!(park.settle(&doc).len(), 0);
        doc.tracks[0].fx[0].params = vec![(param::SPEED, 3.0), (param::LATENCY, 1.0)];
        assert_eq!(park.settle(&doc).len(), 1, "made anew");
        let live = park.latency(ProcessorId(1));
        assert!(live > 0 && live < mixing, "{live} of {mixing}");
        assert_eq!(park.settle(&doc).len(), 0, "and that is that");
        doc.tracks[0].fx[0].params.clear();
        assert_eq!(park.settle(&doc).len(), 1);
        assert_eq!(park.latency(ProcessorId(1)), mixing);
    }

    #[test]
    fn a_plugin_that_would_not_load_has_no_parameters_rather_than_stale_ones() {
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let mut track = Track::new(TrackId(1), TrackKind::Midi, "t".into());
        track.fx.push(PluginInstance::new(
            ProcessorId(7),
            PluginRef::Clap {
                bundle: "/nowhere/x.clap".into(),
                id: "nope".into(),
            },
        ));
        park.settle(&Document {
            tracks: vec![track].into(),
            ..Document::default()
        });

        assert_eq!(park.missing().len(), 1, "the failure is recorded");
        assert!(
            park.params(ProcessorId(7)).is_empty(),
            "and there is nothing to draw"
        );
    }

    #[test]
    fn changing_the_plugin_at_an_id_rebuilds_it() {
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document(&[(1, BuiltinId::Reverb)]));
        // Same id, different plugin: the instance cannot be carried.
        assert_eq!(park.settle(&document(&[(1, BuiltinId::Delay)])).len(), 1);
    }

    #[test]
    fn a_different_state_chunk_rebuilds_and_no_chunk_carries() {
        // A chunk is loaded into a plugin before it starts, so a document
        // naming another one — a preset, or undoing one — needs a new instance.
        // A document naming none ("nothing captured yet", every undo snapshot
        // from before the first save) must not reset what is playing.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let with = |state: Option<Vec<u8>>| {
            let mut doc = document(&[(1, BuiltinId::Reverb)]);
            doc.tracks[0].fx[0].state = state.map(Into::into);
            doc
        };
        park.settle(&with(Some(vec![1])));
        assert_eq!(
            park.settle(&with(Some(vec![1]))).len(),
            0,
            "the same chunk carries"
        );
        assert_eq!(
            park.settle(&with(Some(vec![2]))).len(),
            1,
            "another rebuilds"
        );
        assert_eq!(park.settle(&with(None)).len(), 0, "none carries");
        assert_eq!(
            park.settle(&with(Some(vec![2]))).len(),
            0,
            "and the instance still holds the chunk it was built from"
        );
    }

    /// Recordings are handed over when they are not what they were, one that
    /// cannot be read keeping its place, and the state always after them.
    #[test]
    fn a_plugin_is_given_what_it_plays_before_what_to_do_with_it() {
        use applause_engine::Source;
        use applause_plugin::TakesState;
        use std::sync::Mutex;

        #[derive(Default)]
        struct Player(Mutex<Vec<String>>);
        impl TakesState for Player {
            fn put_state(&self, state: Option<&[u8]>) {
                self.0.lock().unwrap().push(format!("{state:?}"));
            }
            fn put_sounds(&self, sounds: &[Option<Arc<dyn Recording>>]) {
                let each = sounds.iter().map(|s| s.as_ref().map(|s| s.frames()));
                let told = format!("{:?}", each.collect::<Vec<_>>());
                self.0.lock().unwrap().push(told);
            }
        }

        let mut park = PluginPark::new(&Config::default());
        let mut doc = document(&[(1, BuiltinId::Reverb)]);
        park.settle(&doc);
        let desk = Arc::new(Player::default());
        park.seat(ProcessorId(1), desk.clone());
        let told = |park: &mut PluginPark, doc: &Document, there: bool| {
            park.reconcile(doc, &|_, source| match source {
                AudioSource::Take(n) if there || *n < 5 => {
                    Some(Source::mono(vec![0.0; *n as usize]) as Arc<dyn Recording>)
                }
                _ => None,
            });
            std::mem::take(&mut *desk.0.lock().unwrap())
        };
        assert!(told(&mut park, &doc, false).is_empty(), "it plays nothing");
        doc.tracks[0].fx[0].sounds = vec![AudioSource::Take(5), AudioSource::Take(3)];
        doc.tracks[0].fx[0].state = Some([1].into());
        assert_eq!(told(&mut park, &doc, false), ["[None, Some(3)]", "Some([1])"]);
        assert!(told(&mut park, &doc, false).is_empty(), "nothing is new");
        assert_eq!(
            told(&mut park, &doc, true),
            ["[Some(5), Some(3)]", "Some([1])"],
            "it is there now"
        );
        doc.tracks[0].fx[0].state = None;
        assert_eq!(told(&mut park, &doc, true), ["None"], "only that is new");
        doc.tracks[0].fx[0].sounds.clear();
        assert_eq!(told(&mut park, &doc, true), ["[]", "None"]);
    }

    #[test]
    fn a_removed_plugin_lets_go_of_its_handle() {
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document(&[(1, BuiltinId::Reverb), (2, BuiltinId::Delay)]));
        park.settle(&document(&[(2, BuiltinId::Delay)]));
        assert!(park.parked.contains_key(&ProcessorId(2)));
        assert!(
            !park.parked.contains_key(&ProcessorId(1)),
            "the removed one is let go"
        );

        // …and coming back is a rebuild, not a resurrection.
        assert_eq!(
            park.settle(&document(&[(1, BuiltinId::Reverb), (2, BuiltinId::Delay)]))
                .len(),
            1
        );
    }

    #[test]
    fn a_rate_change_rebuilds_everything_even_though_no_id_changed() {
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let doc = document(&[(1, BuiltinId::Reverb), (2, BuiltinId::Delay)]);
        park.settle(&doc);

        let cfg = Config {
            sample_rate: 96_000.0,
            ..cfg
        };
        assert_eq!(
            park.rebuild(&doc, &cfg, &|_, _| None).len(),
            2,
            "every instance must be prepared for the new rate"
        );
    }

    #[test]
    fn a_plugin_that_will_not_load_is_recorded_once_and_not_retried() {
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let mut track = Track::new(TrackId(1), TrackKind::Audio, "t".into());
        track.fx.push(PluginInstance::new(
            ProcessorId(1),
            PluginRef::Clap {
                bundle: "/nowhere/ghost.clap".into(),
                id: "ghost".into(),
            },
        ));
        let doc = Document {
            tracks: vec![track].into(),
            ..Document::default()
        };

        assert_eq!(park.settle(&doc).len(), 0, "nothing to hand over");
        assert_eq!(
            park.missing().len(),
            1,
            "and the session can say which: {:?}",
            park.missing()
        );

        // The retry is what would cost a `dlopen` per recompile.
        assert_eq!(park.settle(&doc).len(), 0);
        assert_eq!(park.missing().len(), 1);
    }

    #[test]
    fn a_parameter_in_the_document_reaches_the_instance() {
        // The park's whole job in one assertion: the document's numbers are on
        // the plugin before the engine ever sees it.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let mut instance = PluginInstance::new(ProcessorId(1), PluginRef::Builtin(BuiltinId::Gain));
        let params = applause_dsp::make(BuiltinId::Gain).params();
        let target = params.first().expect("gain has a parameter").id;
        instance.params.push((target, -12.0));

        let mut track = Track::new(TrackId(1), TrackKind::Audio, "t".into());
        track.fx.push(instance);
        let doc = Document {
            tracks: vec![track].into(),
            ..Document::default()
        };

        let handover = park.settle(&doc);
        let built = handover.fresh.get(&ProcessorId(1)).expect("built");
        let got = built
            .params()
            .iter()
            .find(|p| p.id == target)
            .expect("param")
            .value;
        assert!(
            (got - -12.0).abs() < 1e-3,
            "the document's value was applied: {got}"
        );
    }

    #[test]
    fn a_built_in_has_no_state_blob_to_capture() {
        // Its state *is* its parameters, which the document already holds — so
        // asking is not an error, it just has nothing to add.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let mut doc = document(&[(1, BuiltinId::Reverb)]);
        park.settle(&doc);

        assert_eq!(park.capture(ProcessorId(1)), None);
        park.capture_all(&mut doc);
        assert_eq!(doc.tracks[0].fx[0].state, None);
    }
    #[test]
    fn a_built_in_has_no_editor_of_its_own_and_says_so_rather_than_failing_to_open_one() {
        // The frontend asks this *before* it builds a window. "No editor" and
        // "no such plugin" are both refusals with a reason, because the caller
        // does the same thing with either: draw the box of sliders instead.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document(&[(1, BuiltinId::Reverb)]));

        assert!(
            park.gui_home(ProcessorId(1)).is_err(),
            "a built-in has no window to open"
        );
        assert!(
            park.gui_home(ProcessorId(9)).is_err(),
            "and neither has a plugin that is not here"
        );
        assert!(!park.gui_visible(ProcessorId(1)));
        assert!(park.open_gui(ProcessorId(1), None, "Reverb").is_err());
    }

    #[test]
    fn closing_an_editor_that_was_never_open_is_not_an_error() {
        // Every teardown path calls this unconditionally — a reconcile that
        // drops a processor, a retune, the app's exit — so it has to be safe on
        // a park full of plugins that never had a window.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document(&[
            (1, BuiltinId::Reverb),
            (2, BuiltinId::Compressor),
        ]));

        park.close_gui(ProcessorId(1));
        park.close_gui(ProcessorId(404));
        park.close_all_guis();
        assert!(
            park.pump_guis().is_empty(),
            "nothing open, nothing to report"
        );
    }

    #[test]
    fn a_processor_that_leaves_the_document_has_its_editor_closed_first() {
        // The ordering itself cannot be asserted with a built-in. What can is
        // that the reconcile still drops the processor: the close is on the way
        // past, not instead.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document(&[(1, BuiltinId::Reverb)]));

        park.settle(&document(&[]));
        assert!(
            park.params(ProcessorId(1)).is_empty(),
            "the processor is gone"
        );
        assert!(
            park.gui_home(ProcessorId(1)).is_err(),
            "and so is any editor it had"
        );
    }

    /// One plugin for `document_with`: its id, which built-in, and its params.
    type Spec = (u64, BuiltinId, Vec<(u32, f64)>);

    /// A document with `plugins`, each carrying `params`.
    fn document_with(plugins: &[Spec]) -> Document {
        let mut track = Track::new(TrackId(1), TrackKind::Midi, "t".into());
        for (id, builtin, params) in plugins {
            let mut inst = PluginInstance::new(ProcessorId(*id), PluginRef::Builtin(*builtin));
            inst.params = params.clone();
            track.fx.push(inst);
        }
        Document {
            tracks: vec![track].into(),
            ..Document::default()
        }
    }

    #[test]
    fn a_parameter_change_on_a_carried_plugin_is_reported_as_a_move() {
        // The park is the only thing that can answer this, because it is the
        // only thing that knows the instance was carried rather than rebuilt —
        // and a carried instance is one the program cannot reach.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document_with(&[(1, BuiltinId::Gain, vec![])]));

        let moved = park.settle(&document_with(&[(1, BuiltinId::Gain, vec![(0, -12.0)])]));
        assert_eq!(moved.len(), 0, "nothing was rebuilt");
        assert_eq!(
            moved.moved(),
            [Move {
                processor: ProcessorId(1),
                param: 0,
                value: -12.0
            }]
        );
    }

    #[test]
    fn a_freshly_built_plugin_reports_no_moves() {
        // The ordering guarantee, asserted where it is made: `build` applies the
        // document's values itself, so a move for an instance the engine has not
        // been given yet is not merely unnecessary — it is impossible to emit.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let handover = park.settle(&document_with(&[(1, BuiltinId::Gain, vec![(0, -12.0)])]));
        assert_eq!(handover.len(), 1, "it was built");
        assert!(
            handover.moved().is_empty(),
            "and told nothing, because it was built knowing"
        );
    }

    #[test]
    fn an_unchanged_document_reports_no_moves() {
        // The coalescer. A republish happens sixty times a second while a fader
        // is dragged, and every one of them walks every plugin's parameters.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        let doc = document_with(&[(1, BuiltinId::Gain, vec![(0, -12.0)])]);
        park.settle(&doc);
        for _ in 0..8 {
            assert!(park.settle(&doc).moved().is_empty());
        }
    }

    #[test]
    fn a_parameter_the_document_dropped_goes_back_to_the_plugins_default() {
        // Undoing the first tweak of a knob removes the entry rather than
        // setting it back — the document has no value to state, and "no value"
        // means the plugin's own default. Which the park knows and the document
        // does not, so it has to be answered here or not at all.
        let cfg = Config::default();
        let mut park = PluginPark::new(&cfg);
        park.settle(&document_with(&[(1, BuiltinId::Gain, vec![])]));
        park.settle(&document_with(&[(1, BuiltinId::Gain, vec![(0, -12.0)])]));

        let moved = park.settle(&document_with(&[(1, BuiltinId::Gain, vec![])]));
        assert_eq!(moved.moved().len(), 1);
        assert_eq!(moved.moved()[0].param, 0);
        assert_eq!(moved.moved()[0].value, 0.0, "the Gain's default is unity");
    }
}
