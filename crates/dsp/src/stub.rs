//! What stands where a processor is being built: it passes on what it is given,
//! or is silent.

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind};

pub struct Stub {
    kind: PluginKind,
    name: &'static str,
    level: f32,
}

impl Stub {
    pub fn new(kind: PluginKind, name: &'static str) -> Self {
        let level = 0.0;
        Self { kind, name, level }
    }
}

impl Plugin for Stub {
    fn kind(&self) -> PluginKind {
        self.kind
    }

    fn name(&self) -> &str {
        self.name
    }

    fn prepare(&mut self, _sr: f32, _block: usize) {}

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if self.kind == PluginKind::Instrument {
            l.fill(0.0);
            r.fill(0.0);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let info = ParamInfo::new(0, "output dB", -24.0, 24.0, self.level);
        vec![info.with_default(0.0)]
    }

    fn set_param(&mut self, _id: u32, value: f32) {
        self.level = value;
    }
}
