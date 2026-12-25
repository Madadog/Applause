//! **A long list, seen all at once**: what a box opens where there is more to
//! pick from than fits under each other. Every family stands under its name, in
//! as many columns as that takes.

use egui::{FontId, RichText, TextStyle, Ui};

use super::controls::NAME;
use crate::theme;

/// The size of what is picked, where there is much of it.
const SIZE: f32 = 11.5;
const ROW: f32 = 15.5;

/// Pick one of `all`, each a family and a name, with no more than `deep` rows in
/// a column if the next family can begin another. `order` is how the families
/// stand, and `at` the one it is now.
pub fn pick(
    ui: &mut Ui,
    deep: usize,
    order: &[&str],
    all: &[(&str, &str)],
    at: Option<usize>,
) -> Option<usize> {
    let mut to = None;
    let font = FontId::proportional(SIZE);
    ui.style_mut()
        .text_styles
        .insert(TextStyle::Button, font.clone());
    // What a box opens is never higher than 400, whatever it is asked to be.
    let space = ui.spacing_mut();
    space.item_spacing = egui::vec2(6.0, 0.0);
    space.interact_size.y = ROW;
    space.button_padding.y = 0.0;
    let of = |family| {
        let all = all.iter().enumerate();
        all.filter(move |(_, x)| x.0 == family)
    };
    let mut columns: Vec<(usize, Vec<&str>)> = Vec::new();
    for family in order {
        let rows = of(*family).count() + 1;
        match columns.last_mut() {
            Some((had, families)) if *had + rows <= deep => {
                *had += rows;
                families.push(family);
            }
            _ => columns.push((rows, vec![family])),
        }
    }
    let wide = |ui: &Ui, text: &str| {
        let text = text.to_owned();
        let galley = ui
            .painter()
            .layout_no_wrap(text, font.clone(), theme::text());
        galley.size().x
    };
    ui.horizontal_top(|ui| {
        for (_, families) in columns {
            let pad = 2.0 * ui.spacing().button_padding.x + 2.0;
            let names = families.iter().flat_map(|f| of(*f)).map(|(_, x)| x.1);
            let most = names.fold(0.0f32, |a, name| a.max(wide(ui, name)));
            ui.vertical(|ui| {
                ui.set_width(most + pad);
                for (k, family) in families.into_iter().enumerate() {
                    if k > 0 {
                        ui.add_space(5.0);
                    }
                    ui.label(RichText::new(family).size(NAME).color(theme::text_dim()));
                    for (n, (_, name)) in of(family) {
                        if ui.selectable_label(at == Some(n), *name).clicked() {
                            to = Some(n);
                        }
                    }
                }
            });
        }
    });
    to
}
