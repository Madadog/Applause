//! **The main thread's half of a plugin that runs in another process.** Each
//! thing a [`PluginHandle`](crate::PluginHandle) can be asked is asked of the one
//! over there, with a limit on how long it may take.
//!
//! What is only read is kept here: an editor's state, and the plugin's, which
//! its process sends now and then ([`super::child`]), so that there is something
//! to go back to when it ends without warning.

use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_plugin::ParamInfo;

use super::process::{Berth, NONSENSE};
use super::wire::{say, In, Out};
use crate::{GuiHome, GuiTick, HostWindow};

/// How long each thing may take. The window stands still for it, as it would
/// have if the plugin had been in here, only not for ever.
const SHORT: Duration = Duration::from_secs(2);
const STATE: Duration = Duration::from_secs(10);
const EDITOR: Duration = Duration::from_secs(10);

/// The most parameters asked about at once.
const SOME: usize = 4096;

/// What there is of an editor.
#[derive(Clone, Copy, PartialEq)]
enum Gui {
    None,
    Shown,
    Hidden,
}

pub struct ApartHandle {
    berth: Arc<Berth>,
    /// Its state is its parameters, which are all in the document.
    stateless: bool,
    gui: Gui,
    /// The state it was last known to have.
    kept: Option<Vec<u8>>,
}

/// What is wrong with a plugin in a process of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Its process has ended, and how. It is silent, or lets its input by.
    Ended(String),
    /// It plays, but nothing else can be asked of it now.
    Quiet,
}

impl ApartHandle {
    pub(super) fn new(berth: Arc<Berth>, stateless: bool) -> Self {
        Self {
            berth,
            stateless,
            gui: Gui::None,
            kept: None,
        }
    }

    fn ask(&self, kind: u8, body: &Out, limit: Duration) -> Result<Vec<u8>, String> {
        let berth = &self.berth;
        berth.process.ask(berth.number, kind, &body.0, None, limit)
    }

    /// What is wrong with it, if anything is.
    pub fn trouble(&self) -> Option<Trouble> {
        match self.berth.process.ended() {
            Some(how) => Some(Trouble::Ended(how.into())),
            None => self.berth.process.is_quiet().then_some(Trouble::Quiet),
        }
    }

    /// How many blocks it was not there for in time.
    pub fn lates(&self) -> u32 {
        self.berth.lates()
    }

    /// The last of its state that is known, for one that has ended.
    pub fn kept(&self) -> Option<&[u8]> {
        self.kept.as_deref()
    }

    pub(crate) fn gui_home(&mut self) -> Result<GuiHome, String> {
        let said = self.ask(say::GUI_HOME, &Out::default(), SHORT)?;
        let embedded = In(&said).outcome(|said| said.yes()).ok_or(NONSENSE)??;
        Ok(match embedded {
            true => GuiHome::Embedded,
            false => GuiHome::Floating,
        })
    }

    pub(crate) fn open_gui(
        &mut self,
        window: Option<HostWindow>,
        title: &str,
        initial: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        if self.gui == Gui::Shown {
            return Ok(None);
        }
        let mut body = Out::default();
        body.yes(window.is_some());
        if let Some(w) = window {
            body.u64(w.x11).f64(w.scale.unwrap_or(0.0));
        }
        body.text(title).u32(initial.len() as u32);
        for &(id, value) in initial {
            body.u32(id).f32(value);
        }
        let said = self.ask(say::GUI_OPEN, &body, EDITOR);
        let said = said.inspect_err(|_| {
            // It may open yet, in a window that is about to go.
            let berth = &self.berth;
            berth.process.tell(berth.number, say::GUI_CLOSE, &[]);
        })?;
        let size = In(&said).outcome(|said| said.size()).ok_or(NONSENSE)??;
        self.gui = Gui::Shown;
        Ok(size)
    }

    pub(crate) fn gui_visible(&self) -> bool {
        self.gui == Gui::Shown
    }

    pub(crate) fn hide_gui(&mut self) -> bool {
        if self.gui != Gui::Shown {
            return false;
        }
        let said = self.ask(say::GUI_HIDE, &Out::default(), SHORT);
        let hidden = said.is_ok_and(|said| In(&said).yes() == Some(true));
        if hidden {
            self.gui = Gui::Hidden;
        }
        hidden
    }

    /// Answered only when it is done: the window it was in goes next.
    pub(crate) fn close_gui(&mut self) {
        if std::mem::replace(&mut self.gui, Gui::None) != Gui::None {
            let _ = self.ask(say::GUI_CLOSE, &Out::default(), SHORT);
        }
    }

    pub(crate) fn pump_gui(&mut self) -> GuiTick {
        let mut tick = GuiTick::default();
        if let Some(news) = self.berth.process.news(self.berth.number) {
            if news.state.is_some() {
                self.kept = news.state;
            }
            tick.closed = news.closed;
            tick.resize = news.resize;
            tick.edits = news.edits;
            tick.stale = news.stale;
            tick.latency = news.latency;
        }
        if self.gui != Gui::None && self.berth.process.ended().is_some() {
            // Its windows went with it. Ours is still there.
            self.gui = Gui::None;
            tick.closed = true;
        }
        tick
    }

    pub(crate) fn note_names(&mut self) -> Vec<(u8, String)> {
        let Ok(said) = self.ask(say::NOTE_NAMES, &Out::default(), SHORT) else {
            return Vec::new();
        };
        let mut said = In(&said);
        let n = said.u32().unwrap_or(0);
        (0..n)
            .map_while(|_| Some((said.u32()? as u8, said.text()?)))
            .collect()
    }

    pub(crate) fn param_list(&mut self) -> Option<Vec<ParamInfo>> {
        let said = self.ask(say::PARAM_LIST, &Out::default(), STATE).ok()?;
        let mut said = In(&said);
        match said.yes()? {
            true => said.params(),
            false => None,
        }
    }

    pub(crate) fn read_params(
        &mut self,
        params: &mut [ParamInfo],
        skip: &dyn Fn(u32) -> bool,
        until: Instant,
    ) -> usize {
        if self.stateless || self.berth.process.ended().is_some() {
            return params.len();
        }
        let some = params.len().min(SOME);
        let mut body = Out::default();
        let left = until.saturating_duration_since(Instant::now());
        body.u32(left.as_micros() as u32).u32(some as u32);
        for p in &params[..some] {
            body.u32(p.id).f32(p.value).yes(skip(p.id));
        }
        let Ok(said) = self.ask(say::READ_PARAMS, &body, SHORT) else {
            return 0; // ask again later
        };
        let mut said = In(&said);
        let n = (said.u32().unwrap_or(0) as usize).min(some);
        for p in &mut params[..n] {
            p.value = said.f32().unwrap_or(p.value);
        }
        n
    }

    pub(crate) fn push_param(&mut self, param: u32, value: f32) {
        let mut body = Out::default();
        body.u32(param).f32(value);
        let berth = &self.berth;
        berth.process.tell(berth.number, say::PUSH_PARAM, &body.0);
    }

    /// Its state, or the last that is known if it cannot say any more.
    pub(crate) fn save_state(&mut self) -> Option<Vec<u8>> {
        if self.stateless {
            return None;
        }
        if let Ok(said) = self.ask(say::SAVE, &Out::default(), STATE) {
            let mut said = In(&said);
            if said.yes() != Some(true) {
                return None; // it has none to give
            }
            self.kept = said.bytes().map(<[u8]>::to_vec);
        }
        self.kept.clone()
    }

    pub(crate) fn load_state(&mut self, chunk: &[u8]) -> bool {
        if self.stateless {
            return false;
        }
        let mut body = Out::default();
        body.bytes(chunk);
        let said = self.ask(say::LOAD, &body, STATE);
        let taken = said.is_ok_and(|said| In(&said).yes() == Some(true));
        if taken {
            self.kept = Some(chunk.to_vec());
        }
        taken
    }
}

impl Drop for ApartHandle {
    fn drop(&mut self) {
        self.close_gui();
        let berth = &self.berth;
        berth.process.tell(berth.number, say::LET_GO, &[]);
    }
}
