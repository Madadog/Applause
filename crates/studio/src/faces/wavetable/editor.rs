//! stub
use super::super::desk::Desk;
use super::super::wires::Wires;
use super::State as Whole;
use applause_session::wavetable::own::Own;
use egui::{Rect, Ui};
#[derive(Default)]
pub struct State {
    pub osc: usize,
}
pub fn show(
    _: &mut Desk<'_, '_>,
    _: &mut Ui,
    _: Rect,
    _: Option<&[f32]>,
    _: &Own,
    _: &mut Whole,
    _: &Wires<'_>,
) {
}
