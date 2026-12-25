//! **Plugins in processes of their own**, as a session sees them: which ones, what
//! became of them, and having one started again.
//!
//! How it works is `applause_hosts::apart`, and what the user chose is
//! `applause_scan::Apart`. Here the two meet a project. A plugin that is to run
//! somewhere else, or again, is one that is made again: what it has in it is put
//! in the document, as a save does, the park forgets it, and the next publish
//! makes it from the document and hands it to the engine. Nothing else plays
//! differently meanwhile, and neither is an edit.

use std::sync::Arc;

use applause_hosts::apart::{Keeper, Program};
use applause_model::ids::ProcessorId;
use applause_model::plugin::PluginRef;
use applause_scan::Apart;

use crate::Session;

/// A plugin that is not there, or not all there.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub processor: ProcessorId,
    /// In words for the user, starting in the middle of a sentence.
    pub why: String,
    /// It ran until now, in a process of its own, rather than never.
    pub ended: bool,
    /// Whether [`Session::restart_plugin`] can be of any use.
    pub restart: bool,
}

impl Session {
    /// Take up this machine's choice of plugins to run in processes of their
    /// own, and nothing else of what [`adopt_machine`](Self::adopt_machine)
    /// does: for a render, which should survive the same plugins.
    pub fn adopt_apart(&mut self) {
        self.set_apart(Apart::load(Apart::default_path()));
    }

    /// Run the plugins that `apart` says in processes of their own, and no
    /// others. What is running already is moved, with its patch.
    pub fn set_apart(&mut self, apart: Apart) {
        self.plugins.hosting.apart = apart;
        self.move_over();
    }

    /// What was chosen about that.
    pub fn apart(&self) -> &Apart {
        &self.plugins.hosting.apart
    }

    /// Have `plugin` run in a process of its own, or here again. Whether that
    /// changed anything. Saved at once, like a [hidden](Self::set_plugin_ignored)
    /// plugin.
    pub fn set_plugin_apart(&mut self, plugin: &PluginRef, apart: bool) -> bool {
        let changed = self.plugins.hosting.apart.set(plugin, apart);
        self.chose(changed)
    }

    /// Have every plugin run in a process of its own, or only those chosen.
    pub fn set_every_plugin_apart(&mut self, every: bool) -> bool {
        let changed = self.plugins.hosting.apart.set_every(every);
        self.chose(changed)
    }

    fn chose(&mut self, changed: bool) -> bool {
        if changed {
            if let Err(e) = self.plugins.hosting.apart.save() {
                eprintln!("could not save which plugins run apart: {e}");
            }
            self.move_over();
        }
        changed
    }

    /// Make every plugin again that runs somewhere else than it should.
    fn move_over(&mut self) {
        let these = self.plugins.misplaced();
        self.make_again(&these);
    }

    /// Whether `processor` was made in a process of its own.
    pub fn runs_apart(&self, processor: ProcessorId) -> bool {
        self.plugins.is_apart(processor)
    }

    /// Start `processor`'s plugin again after its process has ended, and every
    /// other copy that went with it. Each has its knobs where the document has
    /// them and the rest as it was when it was last heard of. How many came
    /// back.
    pub fn restart_plugin(&mut self, processor: ProcessorId) -> usize {
        let troubled = self.troubles();
        let mut these = self.plugins.copies(processor);
        these.retain(|id| troubled.iter().any(|t| t.processor == *id && t.restart));
        self.make_again(&these);
        let left = self.troubles();
        these.retain(|id| !left.iter().any(|t| t.processor == *id));
        these.len()
    }

    /// Make `these` again, with what they have in them now. One that cannot be is
    /// among the [`troubles`](Self::troubles), and the engine plays what it has
    /// until it is given another.
    fn make_again(&mut self, these: &[ProcessorId]) {
        if these.is_empty() {
            return;
        }
        for &id in these {
            self.capture_state(id);
            if self.plugins.gui_visible(id) {
                self.unseated.push(id);
            }
        }
        self.plugins.forget(these);
        self.publish();
    }

    /// The plugins that had their own editor open when they were made again, which
    /// shut it, since this was last asked. The windows are the frontend's, to take
    /// away and to open again.
    pub fn unseated(&mut self) -> Vec<ProcessorId> {
        std::mem::take(&mut self.unseated)
    }

    /// Every plugin of the project that is not playing as it should: those that
    /// could not be loaded and those whose process has ended.
    pub fn troubles(&self) -> Vec<Trouble> {
        let failed = self.plugins.missing().into_iter().map(|(id, why)| Trouble {
            processor: id,
            why: why.into(),
            ended: false,
            restart: self.plugins.is_apart(id),
        });
        let ended = self.plugins.troubles().into_iter();
        failed
            .chain(ended.map(|(processor, why)| Trouble {
                processor,
                why,
                ended: true,
                restart: true,
            }))
            .collect()
    }

    /// The processes there are, by the plugin each is for, and their numbers.
    pub fn plugin_processes(&self) -> Vec<(PluginRef, u32)> {
        self.plugins.hosting.keeper.running()
    }

    /// Call `wake` when a plugin's process ends that was not told to, from some
    /// thread: for a frontend that draws nothing until something happens.
    pub fn wake_on_trouble(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.keep(|keeper| keeper.with_wake(wake));
    }

    /// Start something else than this program for a plugin's process, which is
    /// for a test: it is not the program the plugins are for.
    pub fn set_plugin_program(&mut self, program: Program) {
        self.keep(|keeper| keeper.with_program(program));
    }

    /// Only for a session with nothing running apart yet: what runs already
    /// stays with the keeper it has.
    fn keep(&mut self, with: impl FnOnce(Keeper) -> Keeper) {
        let keeper = self.plugins.hosting.keeper.like();
        self.plugins.hosting.keeper = Arc::new(with(keeper));
    }
}
