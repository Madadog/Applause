//! **The master strip** — where everything ends up: the effects the whole mix
//! goes through, the fader, the meters, and what you hear of it.
//!
//! The same rack, fader and drop as any other strip, handed the strip the
//! document keeps for it ([`TrackId::MASTER`]). What a channel has and this has
//! not is not drawn rather than drawn dead: there is nothing to record from,
//! nowhere to send, and a muted master is a mute nobody can find again.

use super::*;

impl Mixer<'_> {
    /// The master strip, laid out by the channels' [`Geometry`], so every fader
    /// and every processor box in the row starts at the same height.
    pub(super) fn master(&self, ui: &mut Ui) -> Asked {
        let mut out = Asked::default();
        let g = self.geom;
        let t = &self.doc.master.strip;
        let (alloc, _) = ui.allocate_exact_size(vec2(g.pitch, g.total), Sense::hover());
        let rect = Rect::from_min_size(alloc.min, vec2(g.w, alloc.height()));
        let p = ui.painter_at(rect);
        let fill = match self.sel.has_strip(t.id) {
            true => theme::row_focus(),
            false => theme::row(),
        };
        p.rect_filled(rect, 3.0, fill);
        out.absorb(self.masters_name(ui, rect));
        out.intents.extend(self.apart(ui, rect));
        out.absorb(self.rack(ui, t.id, rect));
        out.rows = self.split(ui, t, rect);

        let top = rect.min.y + g.fader_y;
        let (meter_w, fader_h) = (self.z(METER_W), g.fader_h);
        let fader = Rect::from_min_size(
            pos2(rect.min.x + 8.0, top),
            vec2((g.w - meter_w * 1.4 - 22.0).max(6.0), fader_h),
        );
        let meter = Rect::from_min_size(pos2(fader.max.x + 4.0, top), vec2(meter_w, fader_h));
        // Loudness beside the peaks, on its own scale and narrower: it is a
        // number to read, the peaks are what clips.
        let lufs = Rect::from_min_size(
            pos2(meter.max.x + 2.0, top),
            vec2((meter_w * 0.4).max(3.0), fader_h),
        );
        let id = ui.id().with("master-fader");
        let moved = (self.controls()).gain(ui, t, fader, id, Along::Up, "Fader");
        out.intents.extend(moved);
        crate::meter::draw(&p, meter, &self.meters.master, db_to_travel);
        draw_lufs(&p, lufs, self.master_lufs);
        ui.interact(lufs, id.with("lufs-tip"), Sense::hover())
            .on_hover_text(crate::abbrev::LUFS.with("Momentary (400 ms), on its own scale"));
        p.text(
            pos2(fader.center().x, top + fader_h + 1.0),
            Align2::CENTER_TOP,
            applause_model::automation::db_text(f64::from(t.gain_db)),
            FontId::monospace(self.z(10.0).clamp(7.0, 12.0)),
            theme::text_dim(),
        );
        let master = self.meters.master;
        self.max_readout(ui, None, &master, rect.max.x - 3.0, top + fader_h + 2.0);
        let reading = p.text(
            pos2(rect.center().x, top + fader_h + DB_H),
            Align2::CENTER_TOP,
            if self.master_lufs <= LUFS_MIN {
                "— LUFS".to_string()
            } else {
                format!("{:.1} LUFS", self.master_lufs)
            },
            FontId::monospace(self.z(9.0).clamp(7.0, 11.0)),
            theme::text_dim(),
        );
        ui.interact(reading, id.with("lufs-reading-tip"), Sense::hover())
            .on_hover_text(crate::abbrev::LUFS.text());
        out.intents
            .extend(self.monitor(ui, foot(rect, top + fader_h)));
        out.intents.extend(self.dropped_on(ui, rect, t));
        out
    }

    /// Its name: a click picks it, for the verbs about a chain, and the menu
    /// has those of them that are of the whole strip.
    fn masters_name(&self, ui: &Ui, strip: Rect) -> Asked {
        let mut out = Asked::default();
        let t = &self.doc.master.strip;
        let name = Rect::from_min_size(
            strip.min + vec2(3.0, PAD),
            vec2(strip.width() - 6.0, NAME_H),
        );
        let click = ui.interact(name, master_id(), Sense::click());
        crate::a11y::toggle(&click, "Strip Master", self.sel.has_strip(t.id));
        ui.painter_at(name).text(
            name.left_center() + vec2(3.0, 0.0),
            Align2::LEFT_CENTER,
            &t.name,
            FontId::proportional(self.z(11.0).clamp(8.0, 14.0)),
            theme::text(),
        );
        let here = |out: &mut Asked| {
            out.intents.push(self.controls().picked(ui, t));
            let mixer = Edit::Focus(applause_edit::Focus::Mixer);
            out.intents.push(Intent::cursor(mixer));
        };
        click.context_menu(|ui| {
            if ui.button("Insert Effect…").clicked() {
                out.intents.push(Intent::Fill(t.id, PluginSlot::Fx(t.fx.len())));
                ui.close();
            }
            ui.separator();
            for (ok, label, verb) in [
                (!t.fx.is_empty(), "Automate…", "automation.pick"),
                (true, "See the Chain", "visualiser.track"),
            ] {
                if crate::offer::row_if(ui, ok, label, verb, "There is nothing here for it to work on") {
                    here(&mut out);
                    out.intents.push(Intent::act(verb));
                }
            }
        });
        if click.clicked() {
            here(&mut out);
        }
        click.on_hover_text("Everything goes through here. Click to pick it: its effects are then what the plugin verbs are about.");
        out
    }

    /// Where a channel has its input, and this has none: the button that puts
    /// the mixer in a window of its own, or back.
    fn apart(&self, ui: &Ui, strip: Rect) -> Option<Intent> {
        let r = Rect::from_min_size(
            strip.min + vec2(3.0, self.geom.input_y),
            vec2(self.geom.w - 6.0, INPUT_H),
        );
        let (label, tip) = match self.detached {
            true => ("Dock", "Put the mixer back under the arrangement"),
            false => ("Pop Out", "Move the mixer into a window of its own"),
        };
        let resp = ui.interact(r, egui::Id::new("mx-apart"), Sense::click());
        crate::a11y::button(&resp, label);
        let p = ui.painter_at(r);
        let fill = match resp.hovered() {
            true => chip_fill(false, true),
            false => theme::row_alt(),
        };
        p.rect_filled(r, 2.0, fill);
        let font = FontId::proportional(8.5);
        p.text(r.center(), Align2::CENTER_CENTER, label, font, chip_text(false));
        resp.on_hover_text(tip).clicked().then(|| Intent::act("view.detach-mixer"))
    }

    /// The monitor section, at the foot of the master strip where a channel
    /// has its route: what you **hear**, never what is mixed or bounced.
    fn monitor(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(rect);
        let w = (rect.width() - 2.0) / 3.0;
        let prefs = self.prefs;
        for (i, (label, on, action, says)) in [
            (
                "mono",
                prefs.monitor_mono,
                "monitor.toggle-mono",
                "Fold what you hear to mono",
            ),
            (
                "dim",
                prefs.monitor_dim,
                "monitor.toggle-dim",
                "Turn what you hear down",
            ),
            (
                "cut",
                prefs.monitor_mute,
                "monitor.toggle-mute",
                "Silence what you hear",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(
                pos2(rect.min.x + i as f32 * (w + 1.0), rect.min.y),
                vec2(w, rect.height()),
            );
            let resp = ui
                .interact(r, monitor_id(i), Sense::click())
                .on_hover_text(format!("{says}. The mix and a bounce are untouched."));
            crate::a11y::toggle(&resp, format!("Monitor {label}"), on);
            // The master strip is a shade darker than a channel's, so its
            // switches are a shade lighter than a channel's at rest.
            let fill = match (on, resp.hovered()) {
                (false, false) => theme::row_alt(),
                (on, hovered) => chip_fill(on, hovered),
            };
            p.rect_filled(r, 2.0, fill);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(8.5),
                chip_text(on),
            );
            if resp.clicked() {
                out.push(Intent::act(action));
            }
        }
        out
    }
}

/// The master strip's name, to click.
pub fn master_id() -> egui::Id {
    egui::Id::new("mx-master-name")
}

/// The loudness range the master meter spans. `-60` is silence for practical
/// purposes and `0` is the ceiling nothing should reach.
const LUFS_MIN: f32 = -60.0;

/// The master's momentary loudness, with the −23 LUFS broadcast reference
/// drawn across it to read it against.
fn draw_lufs(p: &egui::Painter, rect: Rect, lufs: f32) {
    p.rect_filled(rect, 1.0, theme::void());
    let travel = ((lufs.clamp(LUFS_MIN, 0.0) - LUFS_MIN) / -LUFS_MIN).clamp(0.0, 1.0);
    p.rect_filled(
        Rect::from_min_max(
            pos2(rect.min.x, rect.max.y - travel * rect.height()),
            rect.max,
        ),
        0.0,
        if lufs > -9.0 {
            theme::meter_clip()
        } else if lufs > -14.0 {
            theme::meter_hot()
        } else {
            theme::meter()
        },
    );
    let reference = rect.max.y - ((-23.0 - LUFS_MIN) / -LUFS_MIN) * rect.height();
    p.line_segment(
        [pos2(rect.min.x, reference), pos2(rect.max.x, reference)],
        Stroke::new(1.0, theme::grid_bar()),
    );
}
