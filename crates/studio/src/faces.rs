//! **Faces** — what a built-in processor's window has in it instead of a list
//! of sliders: a picture of what it is doing to the sound, with its controls on
//! the picture where that is possible and under it where it is not.
//!
//! A face is a function. It is handed a [`Desk`] (the document, the
//! processor's parameters, and every way there is to change one) and a [`Live`]
//! (the sound on both sides of the processor, and what the processor says about
//! itself), draws, and leaves intents on the desk. Like any surface it changes
//! nothing itself, so undo, automation and MIDI learn are the same here as on a
//! slider, and by the same code: see [`desk`].
//!
//! | | |
//! |---|---|
//! | [`desk`] | a parameter's value, the gestures that change it, its menu, typing a number |
//! | [`controls`] | the knob, the switch, the choice and the labelled section |
//! | [`grid`] | steps and levels drawn with the mouse: a wave, an LFO, a sequence |
//! | [`shelf`], [`ways`], [`people`] | what the strings and the winds both have: which instrument it is, how it is played, and who sits where |
//! | [`note_graph`] | the graph inside a note: its boxes and its wires, whichever synthesiser it is of |
//! | [`plot`] | what a picture stands on: a dark well, a grid, a frequency axis with a keyboard |
//! | [`signal`] | what is heard and what is told, kept for as long as it is drawn |
//! | one file a processor | [`eq`], … |
//!
//! `docs/faces.md` in the repository's documentation says how to write one.
//!
//! # What it costs
//!
//! Nothing while the window is shut: the sound is asked for, and the processor
//! is [watched](applause_session::Watch), only by a face that was drawn in the
//! last frame. A face with sound in it asks for frames only while something in
//! it is still moving ([`Faces::moving`]).
//!
//! # Sliders
//!
//! The generic editor is never further away than the switch at the right of
//! every face, and which of the two a kind of processor opens in is remembered
//! on this machine ([`Remembered`]).

pub mod borrowed;
pub mod chooser;
pub mod chorus;
pub mod controls;
pub mod convolution;
pub mod deesser;
pub mod delay;
pub mod denoise;
pub mod desk;
pub mod drums;
pub mod dynamics;
pub mod electric;
pub mod envelopes;
pub mod eq;
pub mod external;
pub mod families;
pub mod filter;
pub mod fm;
pub mod glitch;
pub mod granular;
pub mod grid;
pub mod limiter;
pub mod machinery;
pub mod modular;
pub mod multiband;
pub mod note_graph;
pub mod organ;
pub mod people;
pub mod places;
pub mod plot;
pub mod presets;
pub mod retro;
pub mod reverb;
pub mod sampler;
pub mod saturator;
pub mod scope;
pub mod shapers;
pub mod shelf;
pub mod signal;
pub mod spectra;
pub mod spectral;
pub mod speech;
pub mod split;
pub mod stereo;
pub mod strings;
pub mod strip;
pub mod synth;
pub mod transient;
pub mod tune;
pub mod vocoder;
pub mod wavetable;
pub mod ways;
pub mod winds;
pub mod wires;

use std::collections::BTreeMap;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef, PluginSlot};
use applause_session::{Block, Session};
use egui::{pos2, Color32, Ui};
use serde::{Deserialize, Serialize};

use self::desk::Desk;
use self::signal::{Heard, Live};
use crate::inspector::Inspector;
use crate::intent::Intent;
use crate::theme;

/// The gap between two things on a face, and around them.
pub const GAP: f32 = 8.0;

/// How this machine's faces are set: whichever project is open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    /// The processors whose windows show sliders instead, by name.
    pub sliders: Vec<String>,
    pub eq: eq::Looks,
}

impl Remembered {
    fn name(id: BuiltinId) -> String {
        format!("{id:?}")
    }

    pub fn shows_sliders(&self, id: BuiltinId) -> bool {
        self.sliders.contains(&Self::name(id))
    }

    pub fn show_sliders(&mut self, id: BuiltinId, on: bool) {
        self.sliders.retain(|n| *n != Self::name(id));
        if on {
            self.sliders.push(Self::name(id));
        }
    }
}

/// What a window is given to draw a face with.
pub struct Given<'a> {
    pub faces: &'a mut Faces,
    pub remembered: &'a mut Remembered,
}

/// What one open face keeps between frames.
#[derive(Default)]
struct Open {
    /// Drawn since the last time anybody listened.
    drawn: bool,
    live: Live,
    state: State,
    /// The sound that was last put on it by name, changed since or not.
    was: Option<String>,
}

/// What a face remembers about itself while the project is open: what is
/// picked in it, not what it has heard.
#[derive(Default)]
pub struct State {
    pub eq: eq::State,
    pub delay: delay::State,
    pub retro: retro::State,
    pub speech: speech::State,
    pub reverb: reverb::State,
    pub saturator: saturator::State,
    pub filter: filter::State,
    pub borrowed: borrowed::State,
    pub chorus: chorus::State,
    pub stereo: stereo::State,
    pub synth: synth::State,
    pub drums: drums::State,
    pub strings: strings::State,
    pub winds: winds::State,
    pub modular: modular::State,
    pub spectral: spectral::State,
    pub fm: fm::State,
    pub wavetable: wavetable::State,
    pub sampler: sampler::State,
    pub electric: electric::State,
    pub organ: organ::State,
    pub limiter: limiter::State,
    pub multiband: multiband::State,
    pub split: split::State,
    pub transient: transient::State,
    pub convolution: convolution::State,
    pub granular: granular::State,
    pub glitch: glitch::State,
    pub tune: tune::State,
    pub vocoder: vocoder::State,
    pub machinery: machinery::State,
    pub external: external::State,
}

/// The faces of one project.
#[derive(Default)]
pub struct Faces {
    open: BTreeMap<ProcessorId, Open>,
    heard: Heard,
}

impl Faces {
    /// The zones that are picked in this sampler's window, by their numbers: none if it
    /// was never open.
    pub fn picked_in(&self, processor: ProcessorId) -> Vec<u16> {
        let Some(state) = self.open.get(&processor).map(|o| &o.state.sampler) else {
            return Vec::new();
        };
        match state.picked.is_empty() {
            true => state.zone().map(|z| z.id).into_iter().collect(),
            false => state.picked.clone(),
        }
    }

    /// Pick these in the window of this sampler. For a test.
    pub fn pick_in(&mut self, processor: ProcessorId, zones: Vec<u16>) {
        self.open.entry(processor).or_default().state.sampler.picked = zones;
    }

    /// A sound was put on it, or what it sounds like was given a name.
    pub fn is_called(&mut self, processor: ProcessorId, name: &str) {
        self.open.entry(processor).or_default().was = Some(name.to_string());
    }

    /// The name of the sound that was last put on it, changed since or not.
    pub fn called(&self, processor: ProcessorId) -> Option<&str> {
        self.open.get(&processor)?.was.as_deref()
    }

    /// Once a frame before anything is drawn: take in what has been said since
    /// the last, and let go of whatever was not drawn in it.
    pub fn listen(&mut self, session: &Session) {
        for (id, open) in &mut self.open {
            if !std::mem::take(&mut open.drawn) && open.live.wanted() {
                open.live = Live::default();
            }
            let watch = session.watch(*id).filter(|_| open.live.wanted());
            open.live.told.follow(watch);
            // Only these three have more to say than that.
            let works = session.desk(*id).filter(|_| open.live.wanted());
            open.state.speech.works = works.cloned();
            open.state.sampler.works = works.cloned();
            open.state.convolution.works = works.cloned();
            if open.state.external.drawn {
                open.state.external.look(session);
            }
        }
        // What was picked in a window that is shut is there when it opens
        // again; a processor that has gone takes it with it.
        let doc = session.document();
        self.open
            .retain(|id, open| open.live.wanted() || doc.processor(*id).is_some());
        let asked: Vec<(ProcessorId, u32)> = self
            .open
            .iter()
            .filter(|(_, open)| open.live.wanted())
            .map(|(id, open)| (*id, open.live.ask))
            .collect();
        session.look(&asked);
        let points: Vec<_> = self
            .open
            .values()
            .flat_map(|open| open.live.points.iter().copied())
            .collect();
        self.heard.keep(&points, session.config().sample_rate);
    }

    /// Take a block of what is being listened to.
    pub fn take(&mut self, block: &Block<'_>) {
        self.heard.take(block);
    }

    /// The project is being put aside.
    pub fn rest(&mut self, session: &Session) {
        for open in self.open.values_mut() {
            open.live = Live::default();
        }
        self.heard = Heard::default();
        session.look(&[]);
    }

    /// Whether another frame would look different.
    pub fn moving(&self) -> bool {
        let wanted = || self.open.values().filter(|open| open.live.wanted());
        (wanted().next().is_some() && self.heard.moving())
            || wanted().any(|open| open.live.told.moving(open.live.settles))
    }

    /// Keys a face wants before the keymap has them: Delete takes away what is
    /// picked in the picture that has the keyboard. `free` is whether nobody
    /// is typing.
    pub fn keys(&mut self, ctx: &egui::Context, free: bool) {
        let Some(focus) = ctx.memory(|m| m.focused()).filter(|_| free) else {
            return;
        };
        for open in self.open.values_mut().filter(|open| open.live.wanted()) {
            if open.live.keyboard == Some(focus) {
                open.live.delete = ctx.input_mut(|i| {
                    let none = egui::Modifiers::NONE;
                    i.consume_key(none, egui::Key::Delete)
                        || i.consume_key(none, egui::Key::Backspace)
                });
            }
        }
    }

    /// How a processor's face is, for a test and for `qa`.
    pub fn state(&mut self, processor: ProcessorId) -> &mut State {
        &mut self.open.entry(processor).or_default().state
    }

    /// What a processor's face has heard and been told.
    pub fn live(&mut self, processor: ProcessorId) -> &mut Live {
        &mut self.open.entry(processor).or_default().live
    }
}

/// Anything a face has of its own in the row over its picture.
pub type Head = fn(&mut Desk<'_, '_>, &mut Ui, &mut State);

/// How one kind of processor is drawn.
struct Face {
    /// How wide the window is.
    width: f32,
    draw: fn(&mut Desk<'_, '_>, &mut Ui, &mut Live, &mut State, &Heard),
    head: Option<Head>,
}

fn face(id: BuiltinId) -> Face {
    match id {
        BuiltinId::Eq => Face {
            width: eq::WIDTH,
            draw: eq::show,
            head: Some(eq::head),
        },
        BuiltinId::Compressor | BuiltinId::Gate => Face {
            width: dynamics::WIDTH,
            draw: dynamics::show,
            head: None,
        },
        BuiltinId::Delay => Face {
            width: delay::WIDTH,
            draw: delay::show,
            head: None,
        },
        BuiltinId::Reverb => Face {
            width: reverb::WIDTH,
            draw: reverb::show,
            head: None,
        },
        BuiltinId::Chorus | BuiltinId::Flanger => Face {
            width: chorus::WIDTH,
            draw: chorus::show,
            head: None,
        },
        BuiltinId::Filter | BuiltinId::LowPass => Face {
            width: filter::WIDTH,
            draw: filter::show,
            head: None,
        },
        BuiltinId::StereoUtil | BuiltinId::Gain => Face {
            width: stereo::WIDTH,
            draw: stereo::show,
            head: None,
        },
        BuiltinId::Saturator => Face {
            width: saturator::WIDTH,
            draw: saturator::show,
            head: None,
        },
        BuiltinId::PolySynth => Face {
            width: synth::WIDTH,
            draw: synth::show,
            head: Some(synth::head),
        },
        BuiltinId::Retro => Face {
            width: retro::WIDTH,
            draw: retro::show,
            head: Some(retro::head),
        },
        BuiltinId::Speech => Face {
            width: speech::WIDTH,
            draw: speech::show,
            head: Some(speech::head),
        },
        BuiltinId::DrumMachine => Face {
            width: drums::WIDTH,
            draw: drums::show,
            head: Some(drums::head),
        },
        BuiltinId::Strings => Face {
            width: strings::WIDTH,
            draw: strings::show,
            head: Some(strings::head),
        },
        BuiltinId::Winds => Face {
            width: winds::WIDTH,
            draw: winds::show,
            head: Some(winds::head),
        },
        BuiltinId::Modular => Face {
            width: modular::WIDTH,
            draw: modular::show,
            head: Some(modular::head),
        },
        BuiltinId::Spectral => Face {
            width: spectral::WIDTH,
            draw: spectral::show,
            head: Some(spectral::head),
        },
        BuiltinId::Machine(m) => Face {
            width: borrowed::WIDTH,
            draw: borrowed::machine(m),
            head: None,
        },
        BuiltinId::GuitarAmp => Face {
            width: strings::WIDTH,
            draw: borrowed::amp,
            head: None,
        },
        BuiltinId::Room => Face {
            width: borrowed::WIDTH,
            draw: borrowed::room,
            head: None,
        },
        BuiltinId::DrumBus => Face {
            width: borrowed::WIDTH,
            draw: borrowed::drums,
            head: None,
        },
        BuiltinId::Section => Face {
            width: borrowed::WIDTH,
            draw: borrowed::section,
            head: None,
        },
        BuiltinId::Fm => Face {
            width: fm::WIDTH,
            draw: fm::show,
            head: fm::HEAD,
        },
        BuiltinId::Wavetable => Face {
            width: wavetable::WIDTH,
            draw: wavetable::show,
            head: wavetable::HEAD,
        },
        BuiltinId::Sampler => Face {
            width: sampler::WIDTH,
            draw: sampler::show,
            head: sampler::HEAD,
        },
        BuiltinId::ElectricPiano => Face {
            width: electric::WIDTH,
            draw: electric::show,
            head: electric::HEAD,
        },
        BuiltinId::Organ => Face {
            width: organ::WIDTH,
            draw: organ::show,
            head: organ::HEAD,
        },
        BuiltinId::Limiter => Face {
            width: limiter::WIDTH,
            draw: limiter::show,
            head: limiter::HEAD,
        },
        BuiltinId::Multiband => Face {
            width: multiband::WIDTH,
            draw: multiband::show,
            head: multiband::HEAD,
        },
        BuiltinId::Split => Face {
            width: split::WIDTH,
            draw: split::show,
            head: split::HEAD,
        },
        BuiltinId::Transient => Face {
            width: transient::WIDTH,
            draw: transient::show,
            head: transient::HEAD,
        },
        BuiltinId::NoiseRemover => Face {
            width: denoise::WIDTH,
            draw: denoise::show,
            head: denoise::HEAD,
        },
        BuiltinId::DeEsser => Face {
            width: deesser::WIDTH,
            draw: deesser::show,
            head: deesser::HEAD,
        },
        BuiltinId::Convolution => Face {
            width: convolution::WIDTH,
            draw: convolution::show,
            head: convolution::HEAD,
        },
        BuiltinId::Granular => Face {
            width: granular::WIDTH,
            draw: granular::show,
            head: granular::HEAD,
        },
        BuiltinId::Glitch => Face {
            width: glitch::WIDTH,
            draw: glitch::show,
            head: glitch::HEAD,
        },
        BuiltinId::VocalTune => Face {
            width: tune::WIDTH,
            draw: tune::show,
            head: tune::HEAD,
        },
        BuiltinId::Vocoder => Face {
            width: vocoder::WIDTH,
            draw: vocoder::show,
            head: vocoder::HEAD,
        },
        BuiltinId::Machinery => Face {
            width: machinery::WIDTH,
            draw: machinery::show,
            head: machinery::HEAD,
        },
        BuiltinId::External => Face {
            width: external::WIDTH,
            draw: external::show,
            head: None,
        },
        BuiltinId::Shaper(id) => Face {
            width: shapers::WIDTH,
            draw: shapers::show(id),
            head: None,
        },
    }
}

/// The one colour of a processor's controls. Everything else on a face is the
/// sound, which is drawn in greys, or somebody else's track, in its own colour.
pub fn accent(id: BuiltinId) -> Color32 {
    crate::visualiser::tint(match id {
        BuiltinId::Eq => 0,
        BuiltinId::Compressor => 1,
        BuiltinId::Delay => 2,
        BuiltinId::Saturator => 3,
        BuiltinId::Gain | BuiltinId::StereoUtil => 4,
        BuiltinId::Reverb => 5,
        BuiltinId::Gate => 6,
        BuiltinId::Filter | BuiltinId::LowPass => 7,
        BuiltinId::Flanger => 8,
        BuiltinId::Chorus => 9,
        BuiltinId::Retro => 4,
        BuiltinId::Speech => 7,
        BuiltinId::PolySynth => 5,
        BuiltinId::DrumMachine => 1,
        BuiltinId::Strings => 3,
        BuiltinId::Winds => 6,
        BuiltinId::Modular => 2,
        BuiltinId::Spectral => 8,
        BuiltinId::Machine(m) => {
            use applause_model::plugin::MachineId as M;
            match m {
                M::JunoChorus | M::Dimension | M::StringEnsemble => 9,
                M::BbdFlanger | M::Phaser => 8,
                M::BbdDelay | M::TapeEcho => 2,
                M::SpringReverb | M::PlateReverb => 5,
                M::Rotary | M::RingMod | M::Shifter => 7,
                M::Drive => 3,
            }
        }
        BuiltinId::GuitarAmp => 3,
        BuiltinId::Room => 5,
        BuiltinId::DrumBus => 1,
        BuiltinId::Section => 9,
        BuiltinId::Fm => 5,
        BuiltinId::Wavetable => 8,
        BuiltinId::Sampler => 4,
        BuiltinId::ElectricPiano => 3,
        BuiltinId::Organ => 1,
        BuiltinId::Limiter => 1,
        BuiltinId::Multiband => 6,
        BuiltinId::Split => 0,
        BuiltinId::Transient => 0,
        BuiltinId::Convolution => 5,
        BuiltinId::Granular => 9,
        BuiltinId::Glitch => 7,
        BuiltinId::VocalTune => 2,
        BuiltinId::Vocoder => 7,
        BuiltinId::Machinery => 1,
        BuiltinId::External => 2,
        BuiltinId::DeEsser => 2,
        BuiltinId::NoiseRemover => 4,
        BuiltinId::Shaper(s) => {
            use applause_model::plugin::ShaperId as S;
            match s {
                S::Arpeggiator => 2,
                S::Chord => 5,
                S::Scale => 6,
                S::NoteEcho => 9,
                S::Velocity => 3,
                S::KeyRange => 8,
            }
        }
    })
}

/// Which of the instruments it is that one of the built-ins can be: a grand piano, a bass.
/// None for those that are one instrument with many sounds.
pub fn which(instance: &applause_model::plugin::PluginInstance) -> Option<&'static str> {
    match builtin(&instance.plugin)? {
        BuiltinId::Strings => Some(strings::called(&instance.params)),
        BuiltinId::Winds => Some(winds::called(&instance.params)),
        _ => None,
    }
}

fn builtin(plugin: &PluginRef) -> Option<BuiltinId> {
    match plugin {
        PluginRef::Builtin(id) => Some(*id),
        _ => None,
    }
}

/// How wide the window of `plugin` is for its face, if that is what it shows.
pub fn width(plugin: &PluginRef, remembered: &Remembered) -> Option<f32> {
    let id = builtin(plugin)?;
    let face = face(id);
    (!remembered.shows_sliders(id)).then_some(face.width)
}

/// What a window has in it, for a built-in processor: the row over
/// it, and the face if that is what is showing. Whether it was, so that the
/// sliders can be drawn if not.
pub(crate) fn show(
    ins: &mut Inspector<'_>,
    ui: &mut Ui,
    track: TrackId,
    slot: PluginSlot,
    instance: &PluginInstance,
    out: &mut Vec<Intent>,
) -> bool {
    let Some((id, face)) = builtin(&instance.plugin).map(|id| (id, face(id))) else {
        return false;
    };
    let processor = instance.id;
    let mut open = ins.given.faces.open.remove(&processor).unwrap_or_default();
    let mut sliders = ins.given.remembered.shows_sliders(id);
    let mut desk = Desk::new(ins, track, slot, instance, accent(id));
    desk.was = open.was.take();
    let top = ui.next_widget_position();

    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let switch = ui.selectable_label(sliders, egui::RichText::new("Sliders").size(10.5));
            if switch
                .on_hover_text("Every parameter as a slider, instead of the picture")
                .clicked()
            {
                sliders = !sliders;
            }
            if let Some(head) = face.head.filter(|_| !sliders) {
                head(&mut desk, ui, &mut open.state);
            }
        });
    });
    if !sliders {
        ui.add_space(2.0);
        open.drawn = true;
        open.live.drawn(desk.doc(), processor);
        let heard = std::mem::take(&mut desk.ins.given.faces.heard);
        let extra = std::mem::take(&mut open.live.extra);
        (face.draw)(&mut desk, ui, &mut open.live, &mut open.state, &heard);
        if !extra.is_empty() || !open.live.extra.is_empty() {
            let ear = crate::ears::Ear::Face(processor);
            let extra = open.live.extra.clone();
            desk.ins.ears.want(ear, &extra);
            open.live.points.extend(extra);
        }
        desk.ins.given.faces.heard = heard;
        let place = egui::Rect::from_min_max(pos2(ui.min_rect().min.x, top.y), ui.min_rect().max);
        ui.data_mut(|d| d.insert_temp(place_id(processor), place));
    }
    out.append(&mut desk.out);
    open.was = desk.was.take();
    ins.given.remembered.show_sliders(id, sliders);
    ins.given.faces.open.insert(processor, open);
    !sliders
}

fn place_id(processor: ProcessorId) -> egui::Id {
    egui::Id::new(("where a face is", processor.get()))
}

/// Where a processor's face was last drawn, row of presets and all, for a
/// script or a test to point at.
pub fn place(ctx: &egui::Context, processor: ProcessorId) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp(place_id(processor)))
}

/// The colour of the well a picture is drawn in: what is behind the light. In
/// the dark themes darker than the window, and in the light ones lighter, as
/// paper is.
pub fn well() -> Color32 {
    match theme::current().is_dark() {
        false => theme::roll_white(),
        true => theme::void(),
    }
}

/// What can be read on `colour`.
pub fn ink(colour: Color32) -> Color32 {
    let light =
        0.3 * f32::from(colour.r()) + 0.59 * f32::from(colour.g()) + 0.11 * f32::from(colour.b());
    match light > 130.0 {
        true => Color32::from_rgb(0x10, 0x14, 0x1c),
        false => Color32::from_rgb(0xfa, 0xfb, 0xfd),
    }
}
