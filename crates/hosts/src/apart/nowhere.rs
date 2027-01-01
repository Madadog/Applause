//! The same names in a browser, where there are no processes: nothing is ever
//! made, so an [`ApartHandle`] is a thing there can never be one of, and
//! everything asked of one is answered by that.

use std::convert::Infallible;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Instant;

use applause_plugin::{ParamInfo, PluginRef};

use super::Trouble;
use crate::{GuiHome, GuiTick, HostWindow, Instantiated};

pub mod child {
    pub fn run_if_child() {}
}

pub fn live(_frames: usize, _rate: f32) -> Live {
    Live(())
}

pub struct Live(());

#[derive(Default)]
pub struct Lent(());

impl Lent {
    pub fn give(&self) {}
    pub fn take(&self) {}
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
}

#[derive(Default)]
pub struct Keeper(());

impl Keeper {
    pub fn like(&self) -> Self {
        Self(())
    }

    pub fn with_program(self, _: Program) -> Self {
        self
    }

    pub fn with_wake(self, _: impl Fn() + Send + Sync + 'static) -> Self {
        self
    }

    pub fn make(&self, _: &PluginRef, _: f32, _: usize, _: bool) -> Result<Instantiated, String> {
        Err("a browser has no processes to run a plugin in".into())
    }

    pub fn running(&self) -> Vec<(PluginRef, u32)> {
        Vec::new()
    }
}

pub struct ApartHandle(Infallible);

impl ApartHandle {
    pub fn trouble(&self) -> Option<Trouble> {
        match self.0 {}
    }

    pub fn lates(&self) -> u32 {
        match self.0 {}
    }

    pub fn kept(&self) -> Option<&[u8]> {
        match self.0 {}
    }

    pub(crate) fn gui_home(&mut self) -> Result<GuiHome, String> {
        match self.0 {}
    }

    pub(crate) fn open_gui(
        &mut self,
        _: Option<HostWindow>,
        _: &str,
        _: &[(u32, f32)],
    ) -> Result<Option<(u32, u32)>, String> {
        match self.0 {}
    }

    pub(crate) fn gui_visible(&self) -> bool {
        match self.0 {}
    }

    pub(crate) fn hide_gui(&mut self) -> bool {
        match self.0 {}
    }

    pub(crate) fn close_gui(&mut self) {
        match self.0 {}
    }

    pub(crate) fn pump_gui(&mut self) -> GuiTick {
        match self.0 {}
    }

    pub(crate) fn note_names(&mut self) -> Vec<(u8, String)> {
        match self.0 {}
    }

    pub(crate) fn param_list(&mut self) -> Option<Vec<ParamInfo>> {
        match self.0 {}
    }

    pub(crate) fn read_params(
        &mut self,
        _: &mut [ParamInfo],
        _: &dyn Fn(u32) -> bool,
        _: Instant,
    ) -> usize {
        match self.0 {}
    }

    pub(crate) fn push_param(&mut self, _: u32, _: f32) {
        match self.0 {}
    }

    pub(crate) fn save_state(&mut self) -> Option<Vec<u8>> {
        match self.0 {}
    }

    pub(crate) fn load_state(&mut self, _: &[u8]) -> bool {
        match self.0 {}
    }
}
