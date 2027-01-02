//! **The plugin manager** — the whole list, not the one row you are filling.
//!
//! The picker ([`crate::browser`]) answers "what goes in this slot": it is
//! modal about a track, it filters to what can fill that slot, and it closes
//! the moment you choose. This window answers the other questions, the ones
//! about the *machine* — what did the scan find, why is that plugin missing,
//! and please stop showing me the four hundred Airwindows effects.
//!
//! # What it can do that the picker cannot
//!
//! * **Search and filter across everything**, instruments and effects
//!   together, narrowed by format, with the hidden ones shown on request.
//! * **Hide a plugin.** The user's own list, kept in their config and applied
//!   to every picker (`applause_scan::ignore`). Hiding is not uninstalling —
//!   a project that already names the plugin still opens and still plays it.
//! * **Show what could not be loaded**, and why. The scan runs out of process
//!   and writes down what crashed or hung it.
//! * **Rescan**, which lets the quarantined ones try again.
//!
//! Nothing here is an edit, so, as with `crate::device`, the only thing in the
//! registry is the verb that opens the window.

use egui::{Align, Layout, RichText, Ui};

use applause_model::plugin::PluginRef;
use applause_session::catalogue::{Catalogue, Format, Offer};
use applause_session::{PluginKind, PluginScan};

use crate::theme;

/// The format chips, in the order the catalogue sorts by — so the buttons
/// along the top and the rows below them read in the same order.
const FORMATS: [Format; 4] = [Format::Builtin, Format::Clap, Format::Lv2, Format::Vst3];

/// What the window asked the app to do this frame. Data rather than a call, so
/// the app stays the one path to the session.
#[derive(Clone, PartialEq, Debug)]
pub enum Asked {
    /// Hide this plugin (`true`) or show it again (`false`).
    Hide(PluginRef, bool),
    /// Show every hidden plugin again.
    ShowAll,
    /// Let the quarantined ones out and look at the disk again.
    Rescan,
}

/// The window: whether it is open, and what it is being asked to show.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Manager {
    /// The app opens it (`audio.plugins`); the close button and Esc shut it.
    pub open: bool,
    filter: String,
    /// `None` is "every format" — the state the window opens in.
    format: Option<Format>,
    kind: Option<PluginKind>,
    /// Whether hidden plugins are in the list. Off by default: hiding one
    /// should make it go away, or it was not worth doing.
    show_hidden: bool,
}

impl Manager {
    /// Start with the hidden plugins listed — for the snapshot that shows what
    /// a hidden row looks like.
    pub fn set_show_hidden(&mut self, show: bool) {
        self.show_hidden = show;
    }

    /// The rows to draw, in catalogue order but for [`Offer::rank`]. Separate from the drawing so the
    /// filtering can be tested as a question about a list.
    pub fn rows<'a>(&self, catalogue: &'a Catalogue) -> Vec<&'a Offer> {
        let mut rows: Vec<&Offer> = catalogue
            .offers()
            .iter()
            .filter(|o| self.show_hidden || !o.ignored)
            .filter(|o| self.format.is_none_or(|f| o.format == f))
            .filter(|o| self.kind.is_none_or(|k| o.kind == k))
            .filter(|o| o.matches(&self.filter))
            .collect();
        rows.sort_by_key(|o| o.rank(&self.filter));
        rows
    }

    /// Draw it. Returns what it decided; the caller owns the window's
    /// existence, as with every other surface here.
    pub fn show(&mut self, ui: &mut Ui, catalogue: &Catalogue, scan: &PluginScan) -> Vec<Asked> {
        let mut out = Vec::new();
        if !self.open {
            return out;
        }
        let mut open = self.open;

        let screen = ui.ctx().viewport_rect();
        egui::Window::new("Plugins")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(screen.center() - egui::vec2(0.0, screen.height() * 0.35))
            .show(ui.ctx(), |ui| {
                self.head(ui, catalogue, scan, &mut out);
                ui.separator();
                self.list(ui, catalogue, &mut out);
                self.trouble(ui, catalogue, &mut out);
            });

        // Esc closes it, like every other window here. Checked after the
        // window so a text field inside it gets the key first.
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        self.open = open;
        out
    }

    /// The filter box, the chips, and the line that says what is on screen.
    fn head(
        &mut self,
        ui: &mut Ui,
        catalogue: &Catalogue,
        scan: &PluginScan,
        out: &mut Vec<Asked>,
    ) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("search")
                    .desired_width(240.0),
            );
            if ui.button("Rescan").clicked() {
                out.push(Asked::Rescan);
            }
            if catalogue.ignored() > 0 && ui.button("Show all").clicked() {
                out.push(Asked::ShowAll);
            }
        });

        ui.horizontal(|ui| {
            if ui.selectable_label(self.format.is_none(), "All").clicked() {
                self.format = None;
            }
            for f in FORMATS {
                if ui
                    .selectable_label(self.format == Some(f), f.tag())
                    .clicked()
                {
                    // Clicking the chip that is already on turns it off, so the
                    // way back to everything is the button you just pressed.
                    self.format = (self.format != Some(f)).then_some(f);
                }
            }
            ui.separator();
            if ui.selectable_label(self.kind.is_none(), "Both").clicked() {
                self.kind = None;
            }
            for (k, label) in [
                (PluginKind::Instrument, "Instruments"),
                (PluginKind::Effect, "Effects"),
            ] {
                if ui.selectable_label(self.kind == Some(k), label).clicked() {
                    self.kind = (self.kind != Some(k)).then_some(k);
                }
            }
        });

        ui.horizontal(|ui| {
            ui.checkbox(&mut self.show_hidden, "Show hidden");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(summary(catalogue, scan))
                        .small()
                        .color(theme::text_dim()),
                );
            });
        });
    }

    /// One row per plugin, with the button that hides it.
    fn list(&mut self, ui: &mut Ui, catalogue: &Catalogue, out: &mut Vec<Asked>) {
        let rows = self.rows(catalogue);
        if rows.is_empty() {
            ui.label(RichText::new("nothing matches").color(theme::text_dim()));
            return;
        }
        egui::ScrollArea::vertical()
            .max_height(380.0)
            .show(ui, |ui| {
                for offer in rows {
                    if let Some(asked) = row(ui, offer) {
                        out.push(asked);
                    }
                }
            });
    }

    /// The plugins that are installed and could not be loaded, at the bottom
    /// whenever there are any: this is where a user comes to ask "where is my
    /// plugin".
    fn trouble(&mut self, ui: &mut Ui, catalogue: &Catalogue, out: &mut Vec<Asked>) {
        if catalogue.skipped().is_empty() {
            return;
        }
        ui.separator();
        ui.label(
            RichText::new(format!(
                "{} could not be loaded — skipped until they change on disk:",
                catalogue.skipped().len()
            ))
            .small()
            .color(theme::text_dim()),
        );
        for s in catalogue.skipped() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&s.name).small());
                ui.label(RichText::new(&s.why).small().color(theme::text_dim()));
            });
        }
        if ui.button("Try them again").clicked() {
            out.push(Asked::Rescan);
        }
    }
}

/// One plugin: format tag, name, vendor, and the button that hides it.
///
/// The button says what pressing it does ("hide" / "show"); a checkbox
/// labelled "hidden" would read as a filter rather than a change.
fn row(ui: &mut Ui, offer: &Offer) -> Option<Asked> {
    let mut asked = None;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = if offer.ignored { "show" } else { "hide" };
            if ui.small_button(button).clicked() {
                asked = Some(Asked::Hide(offer.plugin.clone(), !offer.ignored));
            }
            ui.label(
                RichText::new(&offer.vendor)
                    .small()
                    .color(theme::text_dim()),
            );
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(
                    RichText::new(offer.format.tag())
                        .monospace()
                        .small()
                        .color(theme::text_dim()),
                );
                let name = RichText::new(&offer.name);
                // A hidden row is on screen only when asked for, and dimmed.
                ui.label(if offer.ignored {
                    name.color(theme::text_dim()).italics()
                } else {
                    name
                });
            });
        });
    });
    asked
}

/// The line that says what the window is showing: how many, how many hidden,
/// and — while a scan is running — what it is doing instead of a number that
/// is about to change.
fn summary(catalogue: &Catalogue, scan: &PluginScan) -> String {
    if let PluginScan::Scanning { .. } = scan {
        return crate::browser::looking(scan);
    }
    let hidden = catalogue.ignored();
    let mut s = format!("{} plugins", catalogue.offers().len());
    if hidden > 0 {
        s += &format!(", {hidden} hidden");
    }
    let formats = applause_session::hostable_formats();
    if formats.is_empty() {
        s += " — this build hosts no plugin formats";
    } else {
        s += &format!(" — {}", formats.join(" / "));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::plugin::BuiltinId;
    use applause_session::Catalogue as Cat;

    fn catalogue() -> Cat {
        Cat::builtins()
    }

    fn manager() -> Manager {
        Manager {
            open: true,
            ..Manager::default()
        }
    }

    #[test]
    fn searching_narrows_the_list_to_what_was_typed() {
        let c = catalogue();
        let mut m = manager();
        let all = m.rows(&c).len();
        assert!(all > 1);

        m.filter = "rev".into();
        let names: Vec<&str> = m.rows(&c).iter().map(|o| o.name.as_str()).collect();
        // By name first, then what has a sound of its own called that.
        assert_eq!(
            names[..4],
            [
                "Reverb",
                "Convolution Reverb",
                "Plate Reverb",
                "Spring Reverb"
            ]
        );
        assert!(!names.contains(&"PolySynth") && names.len() < all);

        m.filter = "zzzz".into();
        assert!(m.rows(&c).is_empty());
    }

    #[test]
    fn the_chips_filter_by_format_and_by_kind() {
        let c = catalogue();
        let mut m = manager();
        let all = m.rows(&c).len();

        m.format = Some(Format::Clap);
        assert!(
            m.rows(&c).is_empty(),
            "a catalogue of built-ins has no CLAP plugins in it"
        );
        m.format = Some(Format::Builtin);
        assert_eq!(m.rows(&c).len(), all);

        m.kind = Some(PluginKind::Instrument);
        let heads = m.rows(&c).len();
        assert!(heads > 0 && heads < all, "{heads} of {all}");
        assert!(m.rows(&c).iter().all(|o| o.kind == PluginKind::Instrument));
    }

    #[test]
    fn a_hidden_plugin_leaves_the_list_until_it_is_asked_for() {
        // Hiding must actually hide, and there must be a way back.
        let mut c = catalogue();
        let reverb = PluginRef::Builtin(BuiltinId::Reverb);
        c.hide(|p| *p == reverb);

        let mut m = manager();
        assert!(
            !m.rows(&c).iter().any(|o| o.plugin == reverb),
            "a hidden plugin was still listed"
        );

        m.show_hidden = true;
        let back = m.rows(&c);
        assert!(back.iter().any(|o| o.plugin == reverb && o.ignored));

        // And searching for it by name does not get around the hiding.
        m.show_hidden = false;
        m.filter = "reverb".into();
        assert!(!m.rows(&c).is_empty());
        assert!(m.rows(&c).iter().all(|o| o.plugin != reverb));
    }

    #[test]
    fn the_summary_counts_what_is_there_and_what_is_hidden() {
        let mut c = catalogue();
        let idle = PluginScan::Idle;
        assert!(
            // Every built-in, and nothing scanned.
            summary(&c, &idle).starts_with(&format!("{} plugins", BuiltinId::ALL.len())),
            "{}",
            summary(&c, &idle)
        );
        assert!(
            !summary(&c, &idle).contains("hidden"),
            "nothing is hidden yet"
        );

        c.hide(|p| matches!(p, PluginRef::Builtin(BuiltinId::Reverb)));
        assert!(
            summary(&c, &idle).contains("1 hidden"),
            "{}",
            summary(&c, &idle)
        );

        // While a scan is running the count is about to change, so the line
        // says what is happening instead of a number that will be wrong.
        let scanning = PluginScan::Scanning {
            done: 2,
            total: 9,
            now: "Surge XT".into(),
        };
        assert_eq!(summary(&c, &scanning), crate::browser::looking(&scanning));
    }
}
