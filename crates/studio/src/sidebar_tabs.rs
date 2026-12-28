//! **The browser's tabs, down the edge of the window it opens from.**
//!
//! They are there whether it is open or not, so any of them is one click away:
//! a click opens the browser at that tab, and a click on the one that is open
//! puts it away. The hand is then where the browser is.
//!
//! Their names, read from the bottom up, for as long as those fit: smaller if
//! need be, down to what can still be read. Below that a picture each, which is
//! named when pointed at, and to a screen reader always.

use egui::{pos2, vec2, Color32, FontId, Painter, Rect, Sense, Stroke, Ui};

use crate::sidebar::Tab;

/// How wide the edge with the tabs on it is.
pub const RAIL_W: f32 = 22.0;
/// The sizes of type to try, largest first.
const SIZES: [f32; 4] = [12.5, 12.0, 11.5, 11.0];
/// The least and the most room to leave before and after a name.
const PAD: (f32, f32) = (4.0, 11.0);
const GAP: f32 = 2.0;
/// A picture's place, where there is no room for names.
const PICTURE_H: f32 = 22.0;

/// The edge of the window with the tabs on it. `open` is the tab the browser
/// shows, if it is open; the one that was clicked comes back.
pub fn rail(ui: &mut Ui, open: Option<Tab>) -> Option<Tab> {
    let shown = egui::Panel::left("rail")
        .resizable(false)
        .exact_size(RAIL_W)
        .frame(egui::Frame::new().fill(ui.visuals().panel_fill))
        .show(ui, |ui| strip(ui, open));
    crate::calm::here(ui, shown.response.rect);
    shown.inner
}

/// Draw them one under another, and say which was clicked.
fn strip(ui: &mut Ui, open: Option<Tab>) -> Option<Tab> {
    let tabs = Tab::ALL;
    let room = ui.available_rect_before_wrap();
    let laid = |size: f32, name: &str| {
        let font = FontId::proportional(size);
        ui.painter()
            .layout_no_wrap(name.to_string(), font, Color32::PLACEHOLDER)
    };
    let gaps = GAP * (tabs.len() + 1) as f32;
    let fits = SIZES.into_iter().find_map(|size| {
        let names: Vec<_> = tabs.iter().map(|(_, n)| laid(size, n)).collect();
        let free = room.height() - gaps - names.iter().map(|n| n.size().x).sum::<f32>();
        let pad = free / (2 * tabs.len()) as f32;
        (pad >= PAD.0).then_some((names, pad.min(PAD.1)))
    });
    let mut clicked = None;
    let mut y = room.top() + GAP;
    for (i, (tab, name)) in tabs.iter().enumerate() {
        let tall = match &fits {
            Some((names, pad)) => names[i].size().x + 2.0 * pad,
            None => PICTURE_H,
        };
        let r = Rect::from_min_size(pos2(room.left() + 1.0, y), vec2(room.width() - 2.0, tall));
        y += tall + GAP;
        // In a window too short for all of them, what is past its foot is not
        // there to be clicked.
        if r.bottom() > room.bottom() + 0.5 {
            break;
        }
        let resp = ui.interact(r, tab_id(*tab), Sense::click());
        let on = open == Some(*tab);
        crate::a11y::toggle(&resp, format!("Browse {name}"), on);
        let visuals = ui.style().interact(&resp);
        let fill = match (on, resp.hovered()) {
            (true, _) => ui.visuals().selection.bg_fill,
            (false, true) => visuals.weak_bg_fill,
            (false, false) => Color32::TRANSPARENT,
        };
        let ink = match (on, resp.hovered()) {
            (true, _) => ui.visuals().selection.stroke.color,
            (false, true) => visuals.text_color(),
            (false, false) => crate::theme::text_dim(),
        };
        let p = ui.painter();
        p.rect_filled(r, 3.0, fill);
        match &fits {
            Some((names, pad)) => upwards(p, r, names[i].clone(), *pad, ink),
            None => icon(
                p,
                Rect::from_center_size(r.center(), vec2(13.0, 11.0)),
                *tab,
                ink,
            ),
        }
        let does = match on {
            true => "Click to put the browser away.",
            false => "Click to open it here.",
        };
        if resp
            .on_hover_text(format!("{}\n{does}  (Ctrl+B)", about(*tab)))
            .clicked()
        {
            clicked = Some(*tab);
        }
    }
    clicked
}

/// A line of text that reads from the foot of `r` to its top, in its middle.
fn upwards(p: &Painter, r: Rect, text: std::sync::Arc<egui::Galley>, pad: f32, ink: Color32) {
    let scale = p.pixels_per_point();
    let whole = |v: f32| (v * scale).round() / scale;
    // Turned about its own top-left corner, which is then its foot.
    let at = pos2(
        whole(r.center().x - text.size().y / 2.0),
        whole(r.bottom() - pad),
    );
    let turned = egui::epaint::TextShape::new(at, text, ink)
        .with_override_text_color(ink)
        .with_angle(-std::f32::consts::FRAC_PI_2);
    p.add(turned);
}

/// Absolute, so a test can ask where one was drawn.
pub fn tab_id(tab: Tab) -> egui::Id {
    egui::Id::new(("browser-tab", tab as usize))
}

/// What is behind a tab, in a line.
fn about(tab: Tab) -> &'static str {
    match tab {
        Tab::Projects => "Projects, to open or to look into",
        Tab::Samples => "Samples, to hear and to drag onto a track",
        Tab::Midi => "MIDI snippets, to hear and to drag onto a track",
        Tab::Loops => "Drums, bass lines, chords and whole bands, written to fit the song",
        Tab::Files => "Any folder, for audio, MIDI, SoundFonts and projects",
        Tab::Plugins => "Instruments and effects, to drag onto a track",
    }
}

/// What a tab is of, in a few lines.
fn icon(p: &Painter, r: Rect, tab: Tab, ink: Color32) {
    let line = Stroke::new(1.2, ink);
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let bar = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_filled(Rect::from_min_max(at(x, y), at(x + w, y + h)), 0.5, ink);
    };
    match tab {
        // An arrangement.
        Tab::Projects => {
            bar(0.0, 0.05, 0.6, 0.2);
            bar(0.3, 0.4, 0.7, 0.2);
            bar(0.1, 0.75, 0.5, 0.2);
        }
        // A waveform.
        Tab::Samples => {
            for (i, h) in [0.25f32, 0.7, 1.0, 0.5, 0.8, 0.3].into_iter().enumerate() {
                let x = 0.08 + i as f32 * 0.168;
                p.line_segment([at(x, 0.5 - h / 2.0), at(x, 0.5 + h / 2.0)], line);
            }
        }
        // A roll.
        Tab::Midi => {
            bar(0.0, 0.7, 0.35, 0.2);
            bar(0.33, 0.4, 0.3, 0.2);
            bar(0.62, 0.1, 0.38, 0.2);
        }
        // Round and round.
        Tab::Loops => {
            let c = r.center();
            let radius = r.height() * 0.46;
            let on = |a: f32| c + radius * vec2(a.cos(), a.sin());
            let arc = (0..=14).map(|i| on(-0.9 + i as f32 * 5.2 / 14.0)).collect();
            p.add(egui::Shape::line(arc, line));
            let tip = on(-0.9);
            p.line_segment([tip, tip + vec2(-4.0, -0.4)], line);
            p.line_segment([tip, tip + vec2(0.6, -3.8)], line);
        }
        Tab::Files => crate::gallery::draw_folder(p, r, ink),
        // A plug.
        Tab::Plugins => {
            bar(0.25, 0.35, 0.5, 0.35);
            for x in [0.36, 0.64] {
                p.line_segment([at(x, 0.0), at(x, 0.35)], line);
            }
            p.line_segment([at(0.5, 0.7), at(0.5, 1.0)], line);
        }
    }
}
