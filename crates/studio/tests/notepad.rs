//! **The song's notepad**, written in as a person would.

use applause_studio_shared as _;

use applause_model::transport::TransientCommand;
use applause_studio::fixture::Shape;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{vec2, Key, Modifiers};
use egui_kittest::{kittest::Queryable, Harness};

type Rig = Harness<'static, App>;

fn rig() -> Rig {
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), App::demo(Shape::demo()));
    h.state_mut().dispatch(vec![Intent::act("view.toggle-notepad")]);
    h.run_steps(4);
    h
}

fn write(h: &mut Rig, text: &str) {
    for c in text.chars() {
        h.input_mut().events.push(match c {
            '\n' => egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            c => egui::Event::Text(c.into()),
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn words(h: &Rig) -> &str {
    &h.state().session.document().words
}

#[test]
fn what_is_typed_is_the_songs_and_one_step_of_undo() {
    let mut h = rig();
    let steps = h.state().session.history().depth().0;
    h.get_by_label("The song's words and remarks").click();
    h.run_steps(2);
    // Letters that are shortcuts, and notes on the keyboard, are only letters here.
    write(&mut h, "Double the bass\n");
    assert_eq!(words(&h), "Double the bass\n");
    assert_eq!(h.state().session.history().depth().0, steps + 1);

    let at = MusicalTime::from_beats(16.0);
    h.state_mut().dispatch(vec![Intent::Live(TransientCommand::Locate { at })]);
    h.run_steps(2);
    h.get_by_label("+ Place").click();
    h.run_steps(3);
    write(&mut h, "\nDown by the river\nI was waiting for you\n\nbar 9 Chorus\nAgain and again");
    assert_eq!(
        words(&h),
        "Double the bass\nbar 5\nDown by the river\nI was waiting for you\n\nbar 9 Chorus\nAgain and again"
    );

    h.state_mut().dispatch(vec![Intent::Live(TransientCommand::Play)]);
    // No device is open, so nothing plays but what is asked for.
    let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
    (0..4).for_each(|_| h.state_mut().session.render(&mut l, &mut r));
    h.run_steps(2);
    h.snapshot("notepad");
    h.state_mut().dispatch(vec![Intent::Live(TransientCommand::Stop)]);

    // A place is gone to.
    let field = h.get_by_label("The song's words and remarks").rect();
    let line = field.top() + 2.0 + 17.0 * 5.4;
    let at = egui::pos2(field.left() + 20.0, line);
    for pressed in [true, false] {
        h.input_mut().modifiers = Modifiers::COMMAND;
        h.input_mut().events.extend([
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::COMMAND,
            },
        ]);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(h.state().session.transient().playhead, MusicalTime::from_beats(32.0));
    while !words(&h).is_empty() {
        let before = words(&h).len();
        h.state_mut().session.undo();
        assert!(words(&h).len() < before);
    }
    assert_eq!(h.state().session.history().depth().0, steps);
}
