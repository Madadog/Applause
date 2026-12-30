//! [`Windows`] in a browser, where no plugin has an editor of its own and so
//! there are never any: the same names as the real one, `native.rs`, for the
//! app to be written once.

use std::convert::Infallible;

use applause_model::ids::ProcessorId;

pub struct Shut {
    pub processor: ProcessorId,
    pub gone: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Moved(f32, f32),
    Button(f32, f32, bool),
    Wheel(f32, f32),
    Left,
    Exposed,
}

#[derive(Default)]
pub struct Windows(Vec<Infallible>);

impl Windows {
    pub fn open(
        &mut self,
        _: ProcessorId,
        _: &str,
        _: Option<(u32, u32)>,
    ) -> Result<u64, String> {
        Err("a browser has no windows to give a plugin".into())
    }

    pub fn resize(&mut self, _: ProcessorId, _: u32, _: u32) {}

    pub fn strip(&mut self, _: ProcessorId, _: u32) {}

    pub fn strip_size(&self, _: ProcessorId) -> Option<(u32, u32)> {
        None
    }

    pub fn heights(&self, _: ProcessorId) -> Option<(u32, u32)> {
        None
    }

    pub fn visible(&self) -> Vec<ProcessorId> {
        Vec::new()
    }

    pub fn touches(&mut self, _: ProcessorId) -> Vec<Touch> {
        Vec::new()
    }

    pub fn paint(&mut self, _: ProcessorId, _: (u32, u32), _: u32, _: &[u8]) {}

    pub fn hide(&mut self, _: ProcessorId) {}

    pub fn close_all(&mut self) {}

    pub fn close(&mut self, _: ProcessorId) {}

    pub fn has(&self, _: ProcessorId) -> bool {
        false
    }

    pub fn any_visible(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn closed_by_user(&mut self) -> Vec<Shut> {
        Vec::new()
    }

    pub fn keep_above(&mut self, _: bool) {}

    pub fn active(&self) -> Option<ProcessorId> {
        None
    }

    pub fn is_above(&self, _: ProcessorId) -> Option<bool> {
        None
    }
}
