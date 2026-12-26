//! **The settings as they were put**, by number: held to what each may be, and
//! told again to an editor as they are.

use applause_plugin::ParamInfo;

pub struct Panel {
    infos: Vec<ParamInfo>,
    values: Vec<f32>,
    /// Where each number is in the list.
    at: [u8; 160],
}

impl Panel {
    pub fn new(infos: Vec<ParamInfo>) -> Self {
        let mut at = [u8::MAX; 160];
        for (k, info) in infos.iter().enumerate() {
            at[info.id as usize] = k as u8;
        }
        Self {
            values: infos.iter().map(|i| i.value).collect(),
            infos,
            at,
        }
    }

    /// As an editor is to be told them.
    pub fn told(&self) -> Vec<ParamInfo> {
        let all = self.infos.iter().zip(&self.values);
        all.map(|(i, v)| ParamInfo {
            value: *v,
            ..i.clone()
        })
        .collect()
    }

    /// Put one somewhere. Whether that is somewhere else than it was.
    pub fn put(&mut self, id: u32, value: f32) -> bool {
        let at = self.at.get(id as usize).copied();
        let Some(k) = at.filter(|k| *k != u8::MAX && value.is_finite()) else {
            return false;
        };
        let info = &self.infos[k as usize];
        let value = value.clamp(info.min, info.max);
        let value = if info.stepped { value.round() } else { value };
        std::mem::replace(&mut self.values[k as usize], value) != value
    }

    pub fn get(&self, id: u32) -> f32 {
        self.values[self.at[id as usize] as usize]
    }
}
