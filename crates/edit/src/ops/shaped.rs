//! Writing down what a track's effects for notes play: an arpeggio as its notes,
//! to be changed by hand.

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{Clip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_session::shaped::{shaped, shaping, Shaped};
use applause_time::MusicalTime;

use super::notes::{express, Group};

/// Put what the effects for notes on `track` make of its clips, in a song that
/// ends at `end`, in those clips, in place of what is there; and switch the
/// effects off. With how many notes it came to. Nothing at all if it makes none.
///
/// A note goes in the clip that is heard where it begins. What comes after the
/// last, or in a gap between two, goes in the one before it, which is made longer
/// for it. Clips that were linked are not any more: an arpeggio need not be the
/// same in each. What is muted stays as it is written.
pub fn write(
    doc: &Document,
    track: TrackId,
    end: MusicalTime,
    ids: &mut IdAlloc,
) -> (Vec<Command>, usize) {
    let Some(t) = doc.track(track) else {
        return Default::default();
    };
    let notes = shaped(doc, track, end);
    let clips: Vec<&Clip> = (t.clips.iter())
        .filter(|c| !c.muted && c.len > MusicalTime::ZERO)
        .collect();
    let mut into: Vec<Vec<&Shaped>> = vec![Vec::new(); clips.len()];
    for note in &notes {
        // The last in the list is on top, and so the one that is heard.
        let here = clips.iter().rposition(|c| c.start <= note.start && note.start < c.start + c.len);
        let before = || {
            let gone = clips.iter().enumerate().filter(|(_, c)| c.start + c.len <= note.start);
            gone.max_by_key(|(_, c)| c.start + c.len).map(|(k, _)| k)
        };
        if let Some(k) = here.or_else(before) {
            into[k].push(note);
        }
    }
    let many = into.iter().map(Vec::len).sum();
    if many == 0 {
        return Default::default();
    }

    let mut cmds: Vec<Command> = Vec::new();
    for (clip, notes) in clips.iter().zip(&into) {
        let id = clip.id;
        if clip.link.is_some() {
            cmds.push(ClipCommand::SetLink { track, clip: id, link: None }.into());
        }
        for n in clip.notes.iter().filter(|n| !n.expression.muted && !t.hushed.contains(&n.pitch)) {
            cmds.push(NoteCommand::Remove { track, clip: id, note: n.id }.into());
        }
        let stops = clip.start + clip.len;
        // As far as its last note goes, and not over the clip after it.
        let after = clips.iter().filter(|c| c.start >= stops).map(|c| c.start).min();
        let tail = notes.iter().filter(|n| n.start >= stops).map(|n| n.start + n.len).max();
        if let Some(to) = tail {
            let to = after.map_or(to, |a| to.min(a));
            cmds.push(ClipCommand::Resize { track, clip: id, len: to - clip.start }.into());
        }
        let group = Group { track, clip: id, start: clip.start, notes: Vec::new() };
        for n in notes {
            let note = ids.note();
            let (start, len) = (n.start - clip.start, n.len);
            let (pitch, velocity) = (n.pitch, n.velocity);
            cmds.push(
                NoteCommand::Add { track, clip: id, note, pitch, start, len, velocity }.into(),
            );
            cmds.extend(express(&group, &Note::plain(note, pitch, start, len, velocity), &n.expression));
        }
    }
    for (k, p) in t.fx.iter().enumerate().filter(|(_, p)| shaping(t).any(|s| s.id == p.id)) {
        let target = AutomationTarget::PluginBypass { processor: p.id };
        for lane in t.lanes.iter().filter(|l| l.target == target && !l.bypass) {
            cmds.push(
                AutomationCommand::SetLaneBypass { track, lane: lane.id, bypass: true }.into(),
            );
        }
        if !p.bypass {
            let slot = PluginSlot::Fx(k);
            cmds.push(PluginCommand::SetBypass { track, slot, bypass: true }.into());
        }
    }
    (cmds, many)
}
