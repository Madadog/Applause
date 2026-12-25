//! **An editor is tried out before it is opened here**, once for every version
//! of a plugin, in the process that scans for plugins.
//!
//! Some editors cannot be opened in any host, and which is not known until it
//! is tried. Tried here it takes the project with it. So the first time, a
//! child opens it into a window nobody sees. What came of it is kept where the
//! scan keeps what it learned, under the same rule: an updated plugin is tried
//! again, and so is everything after "rescan plugins".

use applause_model::ProcessorId;
use applause_plugin::PluginRef;
use applause_scan::{Running, Scanner, Unit};

use crate::Session;

/// Whether an editor can be opened in this process.
#[derive(Clone, Debug, PartialEq)]
pub enum Trial {
    /// Not known yet: ask again next frame.
    Running,
    /// Nothing against it.
    Fine,
    /// It is not to be opened, and what to tell the user about that.
    Refused(String),
}

/// What has been asked about, by a program that means to open editors at all.
/// `None` in a session that has not been [told](Session::adopt_machine) what
/// machine it is on: everything is fine there.
#[derive(Default)]
pub(crate) struct Trials(pub(crate) Option<Vec<(PluginRef, Asked)>>);

pub(crate) enum Asked {
    Running(Running),
    Said(Trial),
}

impl Trials {
    fn ask(&mut self, plugin: &PluginRef, scanner: &Scanner) -> Trial {
        let Some(known) = &mut self.0 else {
            return Trial::Fine;
        };
        let at = known.iter().position(|(p, _)| p == plugin);
        let at = at.unwrap_or_else(|| {
            let unit = vec![Unit::Editor(plugin.clone())];
            // Only ever in the child: here is where it must not be.
            let trial = scanner.clone().units(unit).fallback_in_process(false);
            known.push((plugin.clone(), Asked::Running(trial.spawn())));
            known.len() - 1
        });
        let asked = &mut known[at].1;
        if let Asked::Running(trial) = asked {
            let Some(report) = trial.poll() else {
                return Trial::Running;
            };
            *asked = Asked::Said(match report.skipped.first() {
                Some(bad) => Trial::Refused(format!(
                    "this plugin's own editor {} when it was tried out, so here are its \
                     knobs instead. \u{201c}Rescan plugins\u{201d} tries it again, and in a \
                     process of its own it can do no harm",
                    bad.why
                )),
                None => Trial::Fine,
            });
        }
        match asked {
            Asked::Said(trial) => trial.clone(),
            Asked::Running(_) => Trial::Running,
        }
    }

    /// Why `plugin`'s editor is not to be opened, if that is known already.
    fn refused(&self, plugin: &PluginRef) -> Option<&str> {
        let known = self.0.as_ref()?;
        known.iter().find_map(|(p, asked)| match asked {
            Asked::Said(Trial::Refused(why)) if p == plugin => Some(&**why),
            _ => None,
        })
    }

    /// Ask again about everything.
    pub(crate) fn forget(&mut self) {
        if let Some(known) = &mut self.0 {
            known.clear();
        }
    }
}

impl Session {
    /// Whether `processor`'s editor can be opened, which the first time takes a
    /// second to find out. Only for an editor that lives in a window of ours
    /// ([`GuiHome::Embedded`](crate::GuiHome)).
    pub fn try_plugin_editor(&mut self, processor: ProcessorId) -> Trial {
        let tracks = &self.document().tracks;
        let mut all = tracks.iter().flat_map(|t| t.instrument.iter().chain(&t.fx));
        let Some(plugin) = all.find(|p| p.id == processor).map(|p| p.plugin.clone()) else {
            return Trial::Fine;
        };
        if self.runs_apart(processor) {
            return Trial::Fine; // it would take nothing with it
        }
        self.trials.ask(&plugin, &self.scanner)
    }

    /// Why `processor`'s own editor was not opened here when it was asked for.
    pub fn refused_editor(&self, processor: ProcessorId) -> Option<&str> {
        if self.runs_apart(processor) {
            return None;
        }
        let plugin = &self.document().processor(processor)?.plugin;
        self.trials.refused(plugin)
    }
}
