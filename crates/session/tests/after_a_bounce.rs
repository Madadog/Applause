//! **A render leaves the transport alone**: with a device open the engine is
//! taken for it, and has to come back as it went.

use applause_session_shared as _;

use std::path::PathBuf;

use applause_engine::Config;
use applause_model::TransientCommand;
use applause_session::{Player, Point, Session};
use applause_time::MusicalTime;

struct Rig {
    s: Session,
    player: Player,
}

impl Rig {
    fn run(&mut self, blocks: usize) -> MusicalTime {
        let mut out = [0.0f32; 1024];
        for _ in 0..blocks {
            self.player.play(&mut out, 2, 48_000.0);
            self.s.poll();
        }
        self.s.transient().playhead
    }
}

type Render<'a> = &'a dyn Fn(&mut Session, &PathBuf);

#[test]
fn play_goes_on_from_where_it_was_after_every_kind_of_render() {
    let dir = std::env::temp_dir().join(format!("applause-after-{}", std::process::id()));
    let (from, until) = (MusicalTime::BEAT * 8, MusicalTime::BEAT * 16);
    let bounce = |s: &mut Session, _: &PathBuf| drop(s.bounce(from, until));
    let probe = |s: &mut Session, _: &PathBuf| drop(s.render_points(&[Point::Master], from, until));
    let stems = |s: &mut Session, dir: &PathBuf| {
        std::fs::create_dir_all(dir).unwrap();
        s.export_stems(dir, from, until).unwrap();
    };
    let renders: [Render; 3] = [&bounce, &probe, &stems];
    for render in renders {
        let mut s = Session::new(Config::default());
        let (player, _) = s.open_device_by_hand(Config::default());
        let mut rig = Rig { s, player };
        rig.run(4);
        render(&mut rig.s, &dir);
        rig.s.transport(TransientCommand::Play);
        assert!(rig.run(4) < MusicalTime::BEAT, "stopped, it stayed put");
        let before = rig.run(1);
        render(&mut rig.s, &dir);
        let after = rig.run(1);
        assert!(after > before && after < before + MusicalTime::BEAT);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whoever_plays_by_hand_can_tell_when_the_device_is_closed() {
    let mut s = Session::new(Config::default());
    let (player, _) = s.open_device_by_hand(Config::default());
    assert!(!player.closed());
    s.close_device();
    assert!(player.closed());
}
