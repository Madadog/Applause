//! **Where every knob stands**, by its number: what a processor with a hundred
//! of them has instead of a field each.

use applause_plugin::ParamInfo;

#[derive(Clone, Copy)]
struct Span {
    min: f32,
    max: f32,
    stepped: bool,
}

/// Every parameter's value, within what it spans.
#[derive(Clone)]
pub(crate) struct Board {
    at: Vec<f32>,
    spans: Vec<Option<Span>>,
}

impl Board {
    /// All of them at rest.
    pub fn new(infos: &[ParamInfo]) -> Self {
        let count = infos.iter().map(|p| p.id as usize + 1).max().unwrap_or(0);
        let mut board = Board {
            at: vec![0.0; count],
            spans: vec![None; count],
        };
        for p in infos {
            board.at[p.id as usize] = p.default;
            board.spans[p.id as usize] = Some(Span {
                min: p.min,
                max: p.max,
                stepped: p.stepped,
            });
        }
        board
    }

    #[inline]
    pub fn get(&self, id: u32) -> f32 {
        self.at[id as usize]
    }

    pub fn is(&self, id: u32) -> bool {
        self.get(id) >= 0.5
    }

    /// One of a list.
    pub fn pick(&self, id: u32) -> usize {
        self.get(id).max(0.0) as usize
    }

    /// Put `id` at `value`, or as near as it goes. Whether that moved it: what
    /// is not a number, or not a parameter, does not.
    pub fn set(&mut self, id: u32, value: f32) -> bool {
        let Some(Some(span)) = self.spans.get(id as usize) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = value.clamp(span.min, span.max);
        let value = if span.stepped { value.round() } else { value };
        let was = std::mem::replace(&mut self.at[id as usize], value);
        was != value
    }

    /// `infos`, saying where each stands.
    pub fn tell(&self, infos: &[ParamInfo]) -> Vec<ParamInfo> {
        infos
            .iter()
            .map(|p| ParamInfo {
                value: self.get(p.id),
                ..p.clone()
            })
            .collect()
    }
}
