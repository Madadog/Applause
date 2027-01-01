//! **What is written down with the song**: its words, who plays what, what is still to
//! be done. Plain text, the song's own, and no part of how it sounds.

use serde::{Deserialize, Serialize};

use crate::command::Commands;
use crate::diff::emit;
use crate::document::{Document, Event};

/// Writing in the song's notepad.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "words", category = Marker)]
pub enum WordsCommand {
    /// All of the text, which is how it is kept.
    Set { text: String },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum WordsEvent {
    Changed { text: String },
}

impl Document {
    pub(crate) fn apply_words(&mut self, cmd: WordsCommand) -> Vec<Event> {
        let WordsCommand::Set { text } = cmd;
        self.words.clone_from(&text);
        vec![WordsEvent::Changed { text }.into()]
    }

    pub(crate) fn fold_words(&mut self, ev: &WordsEvent) {
        let WordsEvent::Changed { text } = ev;
        self.words.clone_from(text);
    }
}

pub(crate) fn diff_words(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.words != new.words {
        let text = new.words.clone();
        emit(events, work, WordsEvent::Changed { text }.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_kept_and_nothing_is_said_of_none() {
        let mut d = Document::default();
        assert!(!serde_json::to_string(&d).unwrap().contains("words"));
        let text = "bar 5\nDown by the river…\n".to_string();
        d.apply(WordsCommand::Set { text: text.clone() });
        let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!((&back, &back.words), (&d, &text));
    }
}
