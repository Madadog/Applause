//! **Waiting for the voices** that need longer to work a phrase out than the
//! phrase lasts. While the song plays, one that is not ready is silent and the
//! song goes on; in a file that silence would stay.

use std::time::{Duration, Instant};

use super::Session;

/// How long nothing may come of it before it is given up: many times what the
/// longest phrase takes on a slow machine.
pub(super) const PATIENCE: Duration = Duration::from_secs(120);

/// Wait until each of these has what a parameter asked of it in the block just
/// rendered. See [`TakesState::catching_up`](applause_plugin::TakesState::catching_up).
pub(crate) fn catch_up(
    desks: &[std::sync::Arc<dyn applause_plugin::TakesState>],
    patience: Duration,
) {
    for desk in desks {
        let began = Instant::now();
        while desk.catching_up() && began.elapsed() < patience {
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

impl Session {
    /// Wait until every instrument that works its sound out beforehand has done
    /// that for the whole song. However long it takes, as long as it gets on;
    /// if it does not, this says whose voice it is.
    pub fn get_ready(&mut self) -> Result<(), String> {
        self.want_engine();
        self.publish();
        self.catch_up();
        self.wait_for_voices(PATIENCE)
    }

    pub(super) fn wait_for_voices(&mut self, patience: Duration) -> Result<(), String> {
        let mut since = Instant::now();
        let mut last = usize::MAX;
        loop {
            let waiting = self.plugins.waiting();
            let Some(&(id, left)) = waiting.first() else {
                return Ok(());
            };
            let all = waiting.iter().map(|(_, left)| left).sum();
            if all != last {
                (since, last) = (Instant::now(), all);
            }
            if since.elapsed() > patience {
                let tracks = &self.history.document().tracks;
                let plays = |p: &applause_model::plugin::PluginInstance| p.id == id;
                let its = tracks
                    .iter()
                    .find(|t| t.instrument.as_ref().is_some_and(plays));
                let name = its.map_or("an instrument", |t| &t.name);
                let parts = match left {
                    1 => "a part".to_string(),
                    n => format!("{n} parts"),
                };
                return Err(format!(
                    "the voice on “{name}” never got ready: {parts} of the song would be silent"
                ));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::Arc;

    use applause_engine::Config;
    use applause_model::ids::{ProcessorId, TrackId};
    use applause_model::plugin::{PluginCommand, PluginSlot};
    use applause_model::track::{TrackCommand, TrackKind};
    use applause_plugin::{BuiltinId, PluginRef, TakesState};
    use applause_time::MusicalTime;

    use super::*;

    /// One that gets a part done each time it is looked at, down to `stuck`.
    struct Slow {
        left: AtomicUsize,
        stuck: usize,
    }

    impl TakesState for Slow {
        fn put_state(&self, _: Option<&[u8]>) {}

        fn waiting(&self) -> usize {
            let was = self.left.load(SeqCst);
            self.left.store(was.max(self.stuck + 1) - 1, SeqCst);
            was
        }
    }

    fn with(left: usize, stuck: usize) -> (Session, Arc<Slow>) {
        let mut s = Session::new(Config::default());
        let track = TrackId(1);
        s.edit(TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "Choir".into(),
        });
        let id = ProcessorId(7);
        s.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Instrument,
            id,
            plugin: PluginRef::Builtin(BuiltinId::Retro),
        });
        let slow = Arc::new(Slow {
            left: AtomicUsize::new(left),
            stuck,
        });
        s.plugins.seat(id, slow.clone());
        (s, slow)
    }

    #[test]
    fn a_render_to_a_file_waits_for_what_is_being_worked_out() {
        let (mut s, slow) = with(40, 0);
        let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT);
        assert!(!l.is_empty());
        assert_eq!(slow.left.load(SeqCst), 0);
        assert_eq!(s.get_ready(), Ok(()));
    }

    #[test]
    fn one_that_never_gets_there_is_named() {
        let (mut s, _) = with(5, 2);
        let why = s.wait_for_voices(Duration::from_millis(30)).unwrap_err();
        assert!(why.contains("2 parts of the song would be silent"), "{why}");
        assert!(why.contains("“Choir”"), "{why}");
    }
}
