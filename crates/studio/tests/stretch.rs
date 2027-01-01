//! **Stretching a recording by hand**: the grips at the foot of a clip, the badge it
//! wears and its menu, driven as a hand does, and what they look like.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_edit::action::Edit;
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_studio::arrange::stretch::badge_id;
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui::{pos2, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

/// One device for every harness here: see `gpu` in `tests/snapshot.rs`.
fn gpu() -> WgpuSetupExisting {
    static GPU: OnceLock<WgpuSetupExisting> = OnceLock::new();
    GPU.get_or_init(|| {
        let mut setup = egui_kittest::wgpu::default_wgpu_setup();
        if let WgpuSetup::CreateNew(new) = &mut setup {
            let backends = &mut new.instance_descriptor.backends;
            backends.remove(eframe::wgpu::Backends::GL);
        }
        let instance = pollster::block_on(setup.new_instance());
        let cfg = WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        };
        let options = RendererOptions::PREDICTABLE;
        let state = pollster::block_on(RenderState::create(&cfg, &instance, None, options));
        let state = state.expect("something to draw the snapshots with");
        WgpuSetupExisting {
            instance,
            adapter: state.adapter,
            device: state.device,
            queue: state.queue,
        }
    })
    .clone()
}

/// Where the arrangement's canvas begins in the window. See `ARR_X0` in
/// `tests/interaction.rs`.
const X0: f32 = 184.0 + applause_studio::sidebar_tabs::RAIL_W;
const Y0: f32 = 61.0 + applause_studio::arrange::top_h(true, true, true);

/// Half a beat at 120 BPM.
const HALF: usize = 12_000;

const DRUMS: TrackId = TrackId(1);
const VOICE: TrackId = TrackId(2);
const ORGAN: TrackId = TrackId(3);

/// A loop of two bars cut into three pieces, a voice of 5.8 beats that begins in bar 2,
/// and an organ with a long clip.
const PIECES: [ClipId; 3] = [ClipId(11), ClipId(12), ClipId(13)];
const VOX: ClipId = ClipId(21);
const PAD: ClipId = ClipId(31);

fn beats(n: f64) -> MusicalTime {
    MusicalTime::from_beats(n)
}

/// A hit every half beat, every other one quieter.
fn hits(seconds: f32) -> Vec<f32> {
    let one = |i: usize| {
        let since = (i % HALF) as f32 / 48_000.0;
        let loud = if (i / HALF) % 2 == 0 { 0.9 } else { 0.4 };
        (since * 1_300.0).sin() * (-since * 14.0).exp() * loud
    };
    (0..(seconds * 48_000.0) as usize).map(one).collect()
}

/// Something that swells and ebbs.
fn swell(seconds: f32) -> Vec<f32> {
    let one = |i: usize| {
        let t = i as f32 / 48_000.0;
        (t * 700.0).sin() * (0.15 + 0.6 * (t * 3.0).sin().abs())
    };
    (0..(seconds * 48_000.0) as usize).map(one).collect()
}

struct Rig {
    h: Harness<'static, App>,
}

impl Rig {
    fn new() -> Self {
        Self::of(Theme::Dark, 64.0, 60.0)
    }

    fn of(theme: Theme, row_h: f32, px_per_beat: f32) -> Self {
        let mut a = App::new();
        a.settings.theme = theme;
        a.mixer = false;
        a.freeze_meters = true;
        a.session.adopt_take(1, vec![hits(4.0)]);
        a.session.adopt_take(2, vec![swell(6.0)]);
        a.session.adopt_take(3, vec![swell(12.0)]);
        let add = |id, name: &str| -> Command {
            let (kind, name) = (TrackKind::Audio, name.into());
            TrackCommand::Add { id, kind, name }.into()
        };
        let clip = |track, clip, take, from: f64, long: f64, read: f64| -> Command {
            ClipCommand::AddAudio {
                track,
                clip,
                source: AudioSource::Take(take),
                start: beats(from),
                len: beats(long),
                offset_samples: (read * 24_000.0) as i64,
            }
            .into()
        };
        let name = |track, clip, name: &str| -> Command {
            let name = Some(name.into());
            ClipCommand::SetName { track, clip, name }.into()
        };
        a.session.edit_all([
            add(DRUMS, "Drums"),
            add(VOICE, "Voice"),
            add(ORGAN, "Organ"),
            clip(DRUMS, PIECES[0], 1, 0.0, 2.0, 0.0),
            clip(DRUMS, PIECES[1], 1, 2.0, 1.0, 2.0),
            clip(DRUMS, PIECES[2], 1, 3.0, 5.0, 3.0),
            clip(VOICE, VOX, 2, 4.0, 5.8, 0.0),
            clip(ORGAN, PAD, 3, 0.0, 12.0, 0.0),
            name(DRUMS, PIECES[0], "Break 98bpm"),
            name(VOICE, VOX, "First verse"),
            name(ORGAN, PAD, "Organ"),
        ]);
        a.view.row_h = row_h;
        a.view.px_per_beat = px_per_beat;
        let h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu_setup(WgpuSetup::Existing(gpu()))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        let mut rig = Self { h };
        rig.h.run_steps(3);
        rig
    }

    fn clip(&self, id: ClipId) -> AudioClip {
        let doc = self.h.state().session.document();
        let mut all = doc.tracks.iter().flat_map(|t| &t.audio_clips);
        all.find(|c| c.id == id).expect("the clip").clone()
    }

    fn row(&self, id: ClipId) -> usize {
        let doc = self.h.state().session.document();
        let has = |t: &applause_model::track::Track| t.audio_clips.iter().any(|c| c.id == id);
        doc.tracks.iter().position(has).unwrap()
    }

    /// Where the grip at the left or the right end of a clip is.
    fn grip(&self, id: ClipId, left: bool) -> Pos2 {
        let c = self.clip(id);
        let x = |at| X0 + self.h.state().view.x_of(at);
        let x = match left {
            true => x(c.start) + 24.0,
            false => x(c.start + c.len) - 15.0,
        };
        pos2(x, self.foot(id) - 9.0)
    }

    fn foot(&self, id: ClipId) -> f32 {
        Y0 + self.h.state().view.row_h * (self.row(id) + 1) as f32 - 1.0
    }

    /// The middle of a clip.
    fn on(&self, id: ClipId) -> Pos2 {
        let c = self.clip(id);
        let x = X0
            + self
                .h
                .state()
                .view
                .x_of(c.start + beats(c.len.beats() * 0.5));
        pos2(x, self.foot(id) - self.h.state().view.row_h * 0.5)
    }

    fn px(&self, beats: f64) -> f32 {
        (beats * f64::from(self.h.state().view.px_per_beat)) as f32
    }

    /// Take hold of something and go somewhere with it, and stay there.
    fn hold(&mut self, from: Pos2, to: Pos2) {
        self.h.hover_at(from);
        self.h.step();
        self.h.drag_at(from);
        self.h.step();
        for part in [0.5, 1.0] {
            self.h.hover_at(from + (to - from) * part);
            self.h.step();
        }
    }

    fn drop_at(&mut self, at: Pos2) {
        self.h.drop_at(at);
        self.h.step();
        self.h.step();
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.hold(from, to);
        self.drop_at(to);
    }

    /// Drag an end of a clip by so many beats.
    fn pull(&mut self, id: ClipId, left: bool, by: f64) {
        let from = self.grip(id, left);
        self.drag(from, from + egui::vec2(self.px(by), 0.0));
    }

    fn click(&mut self, at: Pos2, button: PointerButton, times: usize) {
        self.h.hover_at(at);
        self.h.step();
        for pressed in [true, false].repeat(times) {
            let modifiers = Modifiers::NONE;
            self.h.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers,
            });
        }
        self.h.run_steps(3);
    }

    fn select(&mut self, clips: &[ClipId]) {
        let mut sel = applause_edit::Selection::new();
        for id in clips {
            let track = self.h.state().session.document().tracks[self.row(*id)].id;
            sel.add_clip(track, *id);
        }
        let app = self.h.state_mut();
        app.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
        self.h.run_steps(2);
    }

    fn undone(&mut self) {
        self.h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        self.h.run_steps(2);
    }

    fn depth(&self) -> usize {
        self.h.state().session.history().depth().0
    }

    /// Until what was stretched is there to be heard.
    fn settle(&mut self) {
        while self.h.state().session.stretching() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.h.step();
        }
        self.h.run_steps(2);
    }

    /// Press the badge of a clip.
    fn badge(&mut self, id: ClipId) {
        let track = self.h.state().session.document().tracks[self.row(id)].id;
        let r = self.h.ctx.read_response(badge_id(track, id));
        let at = r.expect("a badge").rect.center();
        self.click(at, PointerButton::Primary, 1);
    }

    fn has_badge(&self, id: ClipId) -> bool {
        let track = self.h.state().session.document().tracks[self.row(id)].id;
        self.h.ctx.read_response(badge_id(track, id)).is_some()
    }

    fn press(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.h.run_steps(3);
    }
}

fn is(c: &AudioClip, start: f64, long: f64, stretch: f64) {
    let near = |a: MusicalTime, b: f64| (a - beats(b)).0.abs() <= 1;
    assert!(
        near(c.start, start) && near(c.len, long) && (c.stretch - stretch).abs() < 1e-3,
        "{} at {} for {}, stretched {}",
        c.id.get(),
        c.start.beats(),
        c.len.beats(),
        c.stretch
    );
}

#[test]
fn the_grip_at_the_right_makes_the_sound_longer_onto_the_grid_at_the_same_pitch() {
    let mut r = Rig::new();
    let depth = r.depth();
    // Not quite to bar 4: the end lands on it, for it is nearest.
    r.pull(VOX, false, 2.25);
    is(&r.clip(VOX), 4.0, 8.0, 8.0 / 5.8);
    assert_eq!(r.clip(VOX).algo, StretchAlgo::Spectral);
    assert_eq!(r.clip(VOX).offset_samples, 0);
    assert_eq!(r.depth(), depth + 1, "one step");
    r.undone();
    is(&r.clip(VOX), 4.0, 5.8, 1.0);
    assert_eq!(r.clip(VOX).algo, StretchAlgo::Resample);
}

#[test]
fn the_grip_at_the_left_leaves_the_end_where_it_is() {
    let mut r = Rig::new();
    r.pull(PAD, false, -4.0);
    is(&r.clip(PAD), 0.0, 8.0, 8.0 / 12.0);
    let mut r = Rig::new();
    r.pull(VOX, true, 1.0);
    is(&r.clip(VOX), 5.0, 4.8, 4.8 / 5.8);
    assert_eq!(
        r.clip(VOX).offset_samples,
        0,
        "it begins with what it began with"
    );
}

#[test]
fn the_ends_still_trim_down_to_the_foot() {
    let mut r = Rig::new();
    let (at, foot) = (r.grip(PAD, false), r.foot(PAD));
    for dy in [3.0, 9.0, 30.0, 50.0] {
        let from = pos2(at.x + 13.0, foot - dy);
        r.drag(from, from - egui::vec2(r.px(1.0), 0.0));
        is(&r.clip(PAD), 0.0, 11.0, 1.0);
        r.undone();
    }
}

#[test]
fn with_alt_the_end_goes_where_the_hand_does() {
    let mut r = Rig::new();
    let from = r.grip(PAD, false);
    let to = from - egui::vec2(r.px(1.37), 0.0);
    for step in 0..4 {
        r.h.input_mut().modifiers = Modifiers::ALT;
        match step {
            0 => r.h.hover_at(from),
            1 => r.h.drag_at(from),
            2 => r.h.hover_at(to),
            _ => r.h.drop_at(to),
        }
        r.h.step();
    }
    r.h.input_mut().modifiers = Modifiers::NONE;
    r.h.step();
    let long = r.clip(PAD).len.beats();
    assert!((long - 10.63).abs() < 0.03, "{long}");
}

#[test]
fn escape_puts_it_back() {
    let mut r = Rig::new();
    let depth = r.depth();
    let from = r.grip(VOX, false);
    r.hold(from, from + egui::vec2(120.0, 0.0));
    r.h.key_press(Key::Escape);
    r.h.step();
    r.drop_at(from + egui::vec2(120.0, 0.0));
    is(&r.clip(VOX), 4.0, 5.8, 1.0);
    assert_eq!(r.depth(), depth);
}

#[test]
fn nothing_is_changed_or_rendered_before_the_hand_lets_go() {
    let mut r = Rig::new();
    let from = r.grip(VOX, false);
    let was = r.h.state().session.revision();
    r.hold(from, from + egui::vec2(150.0, 0.0));
    r.h.run_steps(3);
    assert_eq!(r.h.state().session.revision(), was);
    is(&r.clip(VOX), 4.0, 5.8, 1.0);
}

#[test]
fn it_catches_at_the_recordings_own_speed_and_the_grid_goes_before_if_it_is_nearer() {
    let mut r = Rig::new();
    r.pull(VOX, false, 2.2);
    is(&r.clip(VOX), 4.0, 8.0, 8.0 / 5.8);
    // Its own length ends at 9.8, which is on no line. Within a few points it is caught.
    r.pull(VOX, false, -2.17);
    let c = r.clip(VOX);
    is(&c, 4.0, 5.8, 1.0);
    assert_eq!((c.stretch, c.len), (1.0, beats(5.8)), "exactly");
    assert!(!r.has_badge(VOX));
    // The line at 9.75 is nearer to the hand than 9.8 is, though that is near as well.
    r.pull(VOX, false, 2.2);
    r.pull(VOX, false, -2.245);
    is(&r.clip(VOX), 4.0, 5.75, 5.75 / 5.8);
}

#[test]
fn a_double_click_on_a_grip_goes_back_to_its_own_speed() {
    for left in [false, true] {
        let mut r = Rig::new();
        r.pull(VOX, false, 4.2);
        is(&r.clip(VOX), 4.0, 10.0, 10.0 / 5.8);
        let at = r.grip(VOX, left);
        r.click(at, PointerButton::Primary, 2);
        // The end that was not double-clicked stays.
        is(&r.clip(VOX), if left { 8.2 } else { 4.0 }, 5.8, 1.0);
        r.undone();
        is(&r.clip(VOX), 4.0, 10.0, 10.0 / 5.8);
    }
}

#[test]
fn the_pieces_of_a_loop_are_stretched_as_one_by_any_of_them() {
    // By the last piece's end, and by the end of the one in the middle.
    for (piece, by) in [(2, 4.0), (1, 1.5)] {
        let mut r = Rig::of(Theme::Dark, 64.0, 80.0);
        r.select(&PIECES);
        let depth = r.depth();
        r.pull(PIECES[piece], false, by);
        is(&r.clip(PIECES[0]), 0.0, 3.0, 1.5);
        is(&r.clip(PIECES[1]), 3.0, 1.5, 1.5);
        is(&r.clip(PIECES[2]), 4.5, 7.5, 1.5);
        assert_eq!(r.depth(), depth + 1, "one step");
        // The others are not theirs to change.
        is(&r.clip(PAD), 0.0, 12.0, 1.0);
    }
}

#[test]
fn the_time_they_were_picked_out_with_and_their_lanes_go_along() {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::curve::Interp;
    use applause_model::ids::LaneId;
    use applause_model::prefs::PrefsCommand;
    let mut r = Rig::new();
    let (track, lane) = (DRUMS, LaneId(77));
    let point = |at: f64, value: f64| -> Command {
        AutomationCommand::SetPoint {
            track,
            lane,
            at: beats(at),
            value,
            interp: Interp::Linear,
            tension: 0.0,
        }
        .into()
    };
    let add = AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackGain,
        default: 0.0,
        scale: None,
    };
    let app = r.h.state_mut();
    app.session
        .edit_all([add.into(), point(2.0, -3.0), point(6.0, -9.0)]);
    app.dispatch(vec![Intent::Prefs(PrefsCommand::SetLanesFollow {
        on: true,
    })]);
    r.select(&PIECES);
    let mut sel = r.h.state().driver.edit.selection.clone();
    sel.set_span(Some((beats(2.0), beats(8.0))));
    let app = r.h.state_mut();
    app.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
    r.h.run_steps(2);

    r.pull(PIECES[2], false, 4.0);
    is(&r.clip(PIECES[2]), 4.5, 7.5, 1.5);
    let app = r.h.state();
    assert_eq!(
        app.driver.edit.selection.span(),
        Some((beats(3.0), beats(12.0)))
    );
    let curve = &app.session.document().tracks[0].lanes[0].curve;
    for (at, value) in [(3.0, -3.0), (9.0, -9.0)] {
        let there = curve.point_at(beats(at)).map(|p| p.value);
        assert_eq!(there, Some(value), "at beat {at}");
    }
}

#[test]
fn a_loop_cut_into_pieces_too_narrow_for_grips_has_them_as_a_whole() {
    let mut r = Rig::of(Theme::Dark, 64.0, 20.0);
    // One of them alone is moved by its foot, as it always was.
    let from = r.grip(PIECES[1], false) + egui::vec2(10.0, 0.0);
    r.drag(
        from - egui::vec2(6.0, 0.0),
        from + egui::vec2(r.px(20.0), 0.0),
    );
    is(&r.clip(PIECES[1]), 22.25, 1.0, 1.0);
    r.undone();
    r.select(&PIECES);
    r.pull(PIECES[0], true, 2.0);
    is(&r.clip(PIECES[0]), 2.0, 1.5, 0.75);
    is(&r.clip(PIECES[1]), 3.5, 0.75, 0.75);
    is(&r.clip(PIECES[2]), 4.25, 3.75, 0.75);
}

#[test]
fn a_clip_that_is_not_selected_is_stretched_alone() {
    let mut r = Rig::new();
    r.select(&PIECES);
    r.pull(PAD, false, -4.0);
    is(&r.clip(PAD), 0.0, 8.0, 8.0 / 12.0);
    is(&r.clip(PIECES[2]), 3.0, 5.0, 1.0);
}

#[test]
fn the_limit_is_as_far_as_it_goes() {
    let mut r = Rig::of(Theme::Dark, 64.0, 10.0);
    // A tenth of twelve beats is as short as it gets, and no hand gets it shorter.
    r.pull(PAD, false, -11.9);
    is(&r.clip(PAD), 0.0, 1.2, 0.1);
}

#[test]
fn low_rows_and_narrow_clips_are_moved_and_trimmed_as_ever() {
    let mut r = Rig::of(Theme::Dark, 40.0, 60.0);
    let from = r.grip(PAD, false) + egui::vec2(0.0, 4.0);
    r.drag(from, from + egui::vec2(r.px(1.0), 0.0));
    is(&r.clip(PAD), 1.0, 12.0, 1.0);
}

#[test]
fn like_tape_is_chosen_on_the_badge_and_is_the_way_of_the_next_clip() {
    let mut r = Rig::new();
    assert!(!r.has_badge(VOX) && !r.has_badge(PAD));
    r.pull(VOX, false, 2.2);
    r.badge(VOX);
    assert!(r.h.query_by_label("Fit to 2 Bars").is_some());
    r.press("Like Tape");
    let c = r.clip(VOX);
    assert_eq!(c.algo, StretchAlgo::Resample);
    is(&c, 4.0, 8.0, 8.0 / 5.8);
    assert!(!r.h.state().settings.keep_pitch);

    r.pull(PAD, false, -4.0);
    let c = r.clip(PAD);
    assert_eq!(c.algo, StretchAlgo::Resample);
    is(&c, 0.0, 8.0, 8.0 / 12.0);

    // One that has a way keeps it.
    r.badge(VOX);
    r.press("Keep the Pitch");
    assert!(r.h.state().settings.keep_pitch);
    r.pull(PAD, false, 1.0);
    assert_eq!(r.clip(PAD).algo, StretchAlgo::Resample);
}

#[test]
fn the_voice_is_kept_from_the_badge_and_it_says_so() {
    let mut r = Rig::new();
    r.pull(VOX, false, 2.2);
    r.badge(VOX);
    r.press("Keep the Pitch and the Voice");
    let c = r.clip(VOX);
    assert_eq!(c.algo, StretchAlgo::Voice);
    is(&c, 4.0, 8.0, 8.0 / 5.8);
    assert!(r.h.state().settings.keep_pitch);
    // Pulled on, it keeps its way.
    r.pull(VOX, false, -1.0);
    assert_eq!(r.clip(VOX).algo, StretchAlgo::Voice);
    r.badge(VOX);
    r.press("Keep the Pitch");
    assert_eq!(r.clip(VOX).algo, StretchAlgo::Spectral);
}

#[test]
fn the_badges_menu_fits_to_bars_and_goes_back() {
    let mut r = Rig::new();
    r.pull(VOX, false, 1.2);
    r.badge(VOX);
    r.press("Fit to 4 Bars");
    is(&r.clip(VOX), 4.0, 16.0, 16.0 / 5.8);
    r.badge(VOX);
    r.press("Back to Its Own Speed");
    is(&r.clip(VOX), 4.0, 5.8, 1.0);
    assert!(!r.has_badge(VOX));
}

#[test]
fn the_right_click_menu_has_the_same_and_knows_a_tempo_that_the_name_says() {
    let mut r = Rig::new();
    r.select(&PIECES);
    let at = r.on(PIECES[0]);
    r.click(at, PointerButton::Secondary, 1);
    r.h.get_by_label_contains("Stretch").click();
    r.h.run_steps(3);
    assert!(r.h.query_by_label("Match the Song's Tempo…").is_some());
    assert!(r.h.query_by_label("Match the Song's Tempo by Ear").is_some());
    assert!(r.h.query_by_label("Set the Song's Tempo from It").is_some());
    r.press("Match the Song's Tempo: 98 to 120 BPM");
    let long = 8.0 * 98.0 / 120.0;
    is(&r.clip(PIECES[0]), 0.0, long / 4.0, 98.0 / 120.0);
    is(
        &r.clip(PIECES[2]),
        long * 3.0 / 8.0,
        long * 5.0 / 8.0,
        98.0 / 120.0,
    );
}

#[test]
fn the_badge_says_so_while_the_sound_is_being_made() {
    let mut r = Rig::new();
    r.pull(PAD, false, 4.0);
    let making = |r: &Rig| r.h.query_by_label_contains("133 %, stretching…").is_some();
    // On a fast machine it may be there already.
    if r.h.state().session.waveforms().on_its_way(PAD) {
        assert!(making(&r));
    }
    r.settle();
    assert!(!making(&r));
    assert!(r.h.query_by_label_contains("133 %, pitch kept").is_some());
}

#[test]
fn a_drag_that_begins_on_the_badge_moves_the_clip() {
    let mut r = Rig::new();
    r.pull(VOX, false, 2.2);
    let track = r.h.state().session.document().tracks[1].id;
    let at =
        r.h.ctx
            .read_response(badge_id(track, VOX))
            .unwrap()
            .rect
            .center();
    r.drag(at, at + egui::vec2(r.px(1.0), 0.0));
    is(&r.clip(VOX), 5.0, 8.0, 8.0 / 5.8);
}

// --- what it looks like -------------------------------------------------------

/// The window while a voice that has been stretched is stretched further, with a loop
/// that is selected as a whole.
fn stretching(theme: Theme, row_h: f32) -> Rig {
    let mut r = Rig::of(theme, row_h, 60.0);
    r.pull(PAD, false, -4.0);
    r.settle();
    r.select(&PIECES);
    let from = r.grip(VOX, false);
    r.hold(from, from + egui::vec2(r.px(2.2), 0.0));
    r.h.run_steps(2);
    r
}

#[test]
fn a_stretch_under_way_in_the_dark() {
    stretching(Theme::Dark, 64.0).h.snapshot("stretch-dark");
}

#[test]
fn a_stretch_under_way_in_the_light() {
    stretching(Theme::Light, 110.0).h.snapshot("stretch-light");
}

#[test]
fn a_badge_and_its_menu() {
    let mut r = Rig::new();
    r.pull(VOX, false, 2.2);
    r.settle();
    r.badge(VOX);
    r.h.snapshot("stretch-menu");
}
