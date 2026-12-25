//! **What the child says** — one line per event, and every line is a fact the
//! parent can act on before the next one arrives.
//!
//! The protocol is shaped by the thing it has to survive: the child may die at
//! any moment, mid-sentence. So there is no "here is the result" message at the
//! end — the child announces each unit *before* loading it ([`Record::Begin`]),
//! reports what it found, and closes it ([`Record::Done`]). If the pipe ends
//! anywhere in between, the parent knows exactly which plugin was in its hands,
//! which is the whole diagnosis. Every line is flushed as it is written for the
//! same reason: a buffered `Begin` still sitting in the child when it segfaults
//! is a crash with no name on it.
//!
//! # Why lines are marked
//!
//! The child's stdout is not the child's alone. Plugins print — banners,
//! licence notices, ALSA warnings, whole stack traces — and they print to the
//! same file descriptor. So each of our records carries [`MARK`], and the
//! parser looks for it *within* the line rather than at the start: a plugin
//! that wrote "loading…" without a newline first would otherwise take the
//! record after it down with it. Anything unmarked is somebody else's noise
//! and is dropped.

use applause_hosts::{PluginDesc, PluginKey};
use applause_plugin::{PluginKind, PluginRef};
use serde::{Deserialize, Serialize};

/// What marks a line as ours. Chosen to be something no plugin would print,
/// and to be greppable when a scan is being debugged by eye.
pub const MARK: &str = "@applause-scan@ ";

/// The protocol's version, sent in [`Record::Hello`]. Bumped when the meaning
/// of a record changes; a parent that meets a child speaking a different
/// version refuses it rather than half-understanding it — which matters
/// because the worker can be *any* binary the user points
/// `APPLAUSE_SCAN_WORKER` at.
pub const PROTOCOL: u32 = 1;

/// One plugin the child found. The serializable half of a [`PluginDesc`]:
/// [`PluginRef`] is the form of a plugin key that survives being written down,
/// which is what makes it the form that survives a pipe.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub plugin: PluginRef,
    pub name: String,
    pub vendor: String,
    /// Instrument or effect, as a bool because that is what the distinction
    /// is and because `PluginKind` is not a serializable type.
    pub instrument: bool,
}

impl Finding {
    /// What the child saw, on its way into a line.
    pub fn of(desc: &PluginDesc) -> Self {
        Finding {
            plugin: desc.key.plugin_ref(),
            name: desc.name.clone(),
            vendor: desc.vendor.clone(),
            instrument: desc.kind == PluginKind::Instrument,
        }
    }

    /// What the parent hands on — indistinguishable from a desc the parent had
    /// scanned itself, which is the point: `applause-scan` is a drop-in for
    /// [`applause_hosts::scan_all`], minus the dying.
    pub fn desc(&self) -> PluginDesc {
        PluginDesc {
            key: PluginKey::from_ref(&self.plugin),
            name: self.name.clone(),
            vendor: self.vendor.clone(),
            kind: if self.instrument {
                PluginKind::Instrument
            } else {
                PluginKind::Effect
            },
        }
    }
}

/// One line of the child's report.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "r", rename_all = "lowercase")]
pub enum Record {
    /// "I am a scan worker, and I speak version `v`." Always first, always
    /// before anything is loaded — this is how the parent tells a worker from
    /// an ordinary binary that ignored the flag and is busy opening a window.
    Hello { v: u32 },
    /// About to load this unit. The line a crash is diagnosed by.
    Begin { unit: String },
    /// Found a plugin in the unit currently open.
    Found { unit: String, found: Finding },
    /// Finished with this unit, and survived it.
    Done { unit: String },
}

impl Record {
    /// The record as the child writes it: marked, JSON, one line.
    pub fn line(&self) -> String {
        // A record that cannot be serialized is a bug in this file, not a
        // runtime condition — but a panic in the child reads as a crash to the
        // parent, so it degrades to a line the parent will simply ignore.
        match serde_json::to_string(self) {
            Ok(json) => format!("{MARK}{json}"),
            Err(_) => String::new(),
        }
    }

    /// The record in a line, if there is one. See the module docs for why this
    /// searches rather than matching a prefix.
    pub fn parse(line: &str) -> Option<Record> {
        let at = line.rfind(MARK)? + MARK.len();
        serde_json::from_str(line[at..].trim_end()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding() -> Finding {
        Finding {
            plugin: PluginRef::Clap {
                bundle: "/home/a/.clap/Surge XT.clap".into(),
                id: "org.surge-synth-team.surge-xt".into(),
            },
            name: "Surge XT".into(),
            vendor: "Surge Synth Team".into(),
            instrument: true,
        }
    }

    #[test]
    fn every_record_survives_the_pipe() {
        for r in [
            Record::Hello { v: PROTOCOL },
            Record::Begin {
                unit: "clap:/home/a/.clap/Surge XT.clap".into(),
            },
            Record::Found {
                unit: "clap:/home/a/.clap/Surge XT.clap".into(),
                found: finding(),
            },
            Record::Done {
                unit: "clap:/home/a/.clap/Surge XT.clap".into(),
            },
        ] {
            assert_eq!(Record::parse(&r.line()), Some(r.clone()), "{r:?}");
        }
    }

    #[test]
    fn a_finding_is_the_same_plugin_at_both_ends() {
        // The parent instantiates what this desc names. If the crossing lost
        // the bundle path or the id, the picker would offer a row that inserts
        // something else — or nothing.
        let desc = finding().desc();
        assert_eq!(desc.name, "Surge XT");
        assert_eq!(desc.kind, PluginKind::Instrument);
        assert_eq!(Finding::of(&desc), finding());
    }

    #[test]
    fn a_plugin_printing_over_our_line_does_not_eat_it() {
        // The case this protocol is designed around: plugins write to the same
        // stdout, and they do not always end with a newline.
        let r = Record::Done {
            unit: "lv2:".into(),
        };
        let noisy = format!(
            "JUCE v6.1.2\rALSA lib pcm.c: unable to open slave{}",
            r.line()
        );
        assert_eq!(Record::parse(&noisy), Some(r));

        // Noise that is only noise stays dropped, however JSON-shaped it is.
        assert_eq!(Record::parse("loading plugins…"), None);
        assert_eq!(Record::parse(r#"{"r":"done","unit":"lv2:"}"#), None);
        assert_eq!(Record::parse(&format!("{MARK}not json")), None);
    }
}
