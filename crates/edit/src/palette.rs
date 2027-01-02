//! **The command palette** — matching, ranking and the prompt state machine,
//! with no widget in sight.
//!
//! Everything here is a value. A frontend draws [`Palette::matches`] as a list,
//! forwards keystrokes to [`type_char`](Palette::type_char) and friends, and
//! acts on the [`Step`] that [`accept`](Palette::accept) returns. There is no
//! layout, no font, no window — which is why "the palette offers an action that
//! panics on an empty selection" and "Escape closes the whole palette instead of
//! backing out of the prompt" are unit tests here rather than things you find by
//! using the program.
//!
//! # Two states, and Escape backs out of one at a time
//!
//! A palette is a list you filter, and then — for the actions that need a value
//! — a field you type into. [`Mode`] names the two states and
//! [`cancel`](Palette::cancel) steps back through them, so Escape from a
//! half-typed argument keeps the action you chose.
//!
//! # The palette does not parse arguments
//!
//! It captures a line of text and hands it over. Whether `"bus, -12"` is a
//! destination and a level is the *action's* business —
//! [`Value::fields`](crate::action::Value::fields) — so the palette knows
//! nothing about sends.
//!
//! # `enabled` is still checked exactly once
//!
//! A disabled action is **shown**, greyed, and accepting it is allowed. The
//! refusal comes back from [`Registry::resolve`](crate::action::Registry::resolve)
//! with a reason a status bar can print. Hiding it instead would mean a user
//! searching for "freeze" concludes the feature does not exist, and checking
//! `enabled` here as well would be the second copy that drifts.

use crate::action::{Ctx, Prompt, Registry, Value};
use crate::keymap::{KeyChord, Keymap};

/// What the palette is doing.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Mode {
    #[default]
    Closed,
    /// Filtering the list.
    Listing,
    /// Capturing a value for an action already chosen.
    Prompting {
        action: &'static str,
        prompt: Prompt,
    },
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub id: &'static str,
    pub title: &'static str,
    /// Whether the current context can satisfy it. A row that is `false` is
    /// drawn greyed — not hidden. See the module note.
    pub enabled: bool,
    /// The key it is on, for the right-hand column.
    pub chord: Option<KeyChord>,
    /// Higher is a better match. Exposed so a frontend can show it while
    /// tuning, and so the ranking is assertable.
    pub score: i32,
}

/// What accepting produced.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Nothing to accept — an empty list.
    Nothing,
    /// The action needs a value first; the palette is now
    /// [`Mode::Prompting`] and the frontend should show this.
    Ask(Prompt),
    /// Run it. The palette has closed itself.
    Run {
        action: &'static str,
        value: Option<Value>,
    },
    /// The palette closed without running anything.
    Closed,
}

/// The palette's whole state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette {
    pub mode: Mode,
    /// What has been typed into the filter.
    pub query: String,
    /// The highlighted row, as an index into [`Palette::matches`]. Clamped on
    /// read rather than on write, because the list changes under it as the
    /// query does.
    pub cursor: usize,
    /// What has been typed into the prompt.
    pub input: String,
    /// Whether what is asked was asked from outside the list: by a key, a menu or
    /// a click on the thing.
    alone: bool,
}

impl Palette {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.mode != Mode::Closed
    }

    /// Whether keystrokes are being captured as text — what a keymap's `typing`
    /// flag should be while the palette is up. Both states capture: the filter
    /// is a text field too.
    pub fn is_typing(&self) -> bool {
        self.is_open()
    }

    /// Open it, empty. Re-opening always starts fresh: a palette that
    /// remembered the last query would make the first keystroke of the next
    /// search append to something you cannot see.
    pub fn open(&mut self) {
        *self = Self::default();
        self.mode = Mode::Listing;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn toggle(&mut self) {
        match self.is_open() {
            true => self.close(),
            false => self.open(),
        }
    }

    /// A character typed into whichever field is live.
    pub fn type_char(&mut self, c: char) {
        match self.mode {
            Mode::Closed => {}
            Mode::Listing => {
                self.query.push(c);
                // A new query is a new list; keeping the old index would leave
                // the highlight on whatever happened to land in that slot.
                self.cursor = 0;
            }
            Mode::Prompting { .. } => self.input.push(c),
        }
    }

    pub fn backspace(&mut self) {
        match self.mode {
            Mode::Closed => {}
            Mode::Listing => {
                self.query.pop();
                self.cursor = 0;
            }
            Mode::Prompting { .. } => {
                self.input.pop();
            }
        }
    }

    pub fn down(&mut self) {
        self.cursor = self.cursor.saturating_add(1);
    }

    pub fn up(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// Escape: back out of the prompt, or close.
    ///
    /// One level at a time, so abandoning a mistyped argument returns you to
    /// the list with your query intact rather than to the arrangement. What a
    /// key or a menu asked had no list behind it, and is just closed.
    pub fn cancel(&mut self) -> Step {
        match self.mode {
            Mode::Prompting { .. } if !self.alone => {
                self.mode = Mode::Listing;
                self.input.clear();
                Step::Nothing
            }
            _ => {
                self.close();
                Step::Closed
            }
        }
    }

    /// The ranked list for the current query.
    ///
    /// Every action is offered; the query only orders and filters them. Pass
    /// `&Keymap::empty()` if there is no keymap to annotate with.
    pub fn matches(&self, registry: &Registry, ctx: &Ctx, keys: &Keymap) -> Vec<Match> {
        let needle = self.query.trim().to_ascii_lowercase();
        let mut out: Vec<Match> = registry
            .all()
            .iter()
            .filter_map(|a| {
                let score = match needle.is_empty() {
                    true => 0,
                    false => rank(&needle, a.title, a.id)?,
                };
                Some(Match {
                    id: a.id,
                    title: a.title,
                    enabled: (a.enabled)(ctx),
                    chord: keys.chord_for_in(a.id, ctx.edit.focus),
                    score,
                })
            })
            .collect();
        // Best first; among equals, the ones you can actually use, then
        // alphabetically by id so the order never depends on registration.
        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(b.enabled.cmp(&a.enabled))
                .then(a.id.cmp(b.id))
        });
        out
    }

    /// The highlighted row, with the cursor clamped to the list.
    pub fn selected(&self, matches: &[Match]) -> Option<usize> {
        match matches.is_empty() {
            true => None,
            false => Some(self.cursor.min(matches.len() - 1)),
        }
    }

    /// Enter.
    ///
    /// From the list: run the highlighted action, or move to its prompt.
    /// From a prompt: run it with what was typed.
    pub fn accept(&mut self, registry: &Registry, ctx: &Ctx, keys: &Keymap) -> Step {
        match self.mode.clone() {
            Mode::Closed => Step::Nothing,

            Mode::Prompting { action, prompt } => {
                let text = match self.input.is_empty() {
                    // An untouched prompt means "the default you showed me".
                    true => prompt.initial.clone(),
                    false => self.input.clone(),
                };
                let value = match prompt.numeric {
                    true => match text.trim().parse::<f64>() {
                        Ok(n) => Value::Number(n),
                        // Not a refusal: the action gets the text and says why.
                        // A palette that validated numbers would be the second
                        // place that knows what an action wants.
                        Err(_) => Value::Text(text),
                    },
                    false => Value::Text(text),
                };
                self.close();
                Step::Run {
                    action,
                    value: Some(value),
                }
            }

            Mode::Listing => {
                let matches = self.matches(registry, ctx, keys);
                let Some(i) = self.selected(&matches) else {
                    return Step::Nothing;
                };
                let id = matches[i].id;
                let Some(action) = registry.get(id) else {
                    return Step::Nothing;
                };
                match action.prompt(ctx) {
                    Some(prompt) => {
                        self.input.clear();
                        self.mode = Mode::Prompting {
                            action: id,
                            prompt: prompt.clone(),
                        };
                        Step::Ask(prompt)
                    }
                    None => {
                        self.close();
                        Step::Run {
                            action: id,
                            value: None,
                        }
                    }
                }
            }
        }
    }

    /// Jump straight to an action, skipping the list — what a menu item or a
    /// shortcut does when the action needs a value.
    ///
    /// Returns [`Step::Run`] immediately for the ones that do not, so a caller
    /// has one path for both.
    pub fn invoke(&mut self, registry: &Registry, ctx: &Ctx, id: &str) -> Step {
        let Some(action) = registry.get(id) else {
            return Step::Nothing;
        };
        match action.prompt(ctx) {
            Some(prompt) => {
                self.alone |= !self.is_open();
                self.mode = Mode::Prompting {
                    action: action.id,
                    prompt: prompt.clone(),
                };
                self.query.clear();
                self.input.clear();
                Step::Ask(prompt)
            }
            None => Step::Run {
                action: action.id,
                value: None,
            },
        }
    }
}

/// Score `needle` against an action's title and id, or `None` if it does not
/// match at all.
///
/// A subsequence match — typing `stp` finds "Split at Playhead" — with bonuses
/// for the things that make a guess feel right: a run of characters, a match at
/// the start of a word, and a hit in the title rather than only in the id.
fn rank(needle: &str, title: &str, id: &str) -> Option<i32> {
    let in_title = subsequence(needle, &title.to_ascii_lowercase());
    let in_id = subsequence(needle, &id.to_ascii_lowercase());
    let best = match (in_title, in_id) {
        // The title is what the user is reading, so a title hit outranks an id
        // hit of the same quality.
        (Some(t), Some(i)) => t.max(i - 10) + 10,
        (Some(t), None) => t + 10,
        (None, Some(i)) => i,
        (None, None) => return None,
    };
    // A short title that matches is more likely to be the thing meant than a
    // long one containing the same letters.
    Some(best - (title.len() as i32) / 8)
}

/// Greedy subsequence match with position bonuses, or `None`.
fn subsequence(needle: &str, hay: &str) -> Option<i32> {
    let hay: Vec<char> = hay.chars().collect();
    let mut score = 0;
    let mut at = 0usize;
    let mut last: Option<usize> = None;
    for c in needle.chars() {
        if c == ' ' {
            continue;
        }
        let found = hay[at..].iter().position(|h| *h == c)? + at;
        let word_start =
            found == 0 || matches!(hay.get(found - 1), Some(' ' | '.' | '-' | '/' | '('));
        score += match (last, word_start) {
            // A hit on the first letter of a word is the strongest signal
            // there is — it is how people abbreviate. A run of consecutive
            // characters is next. Anything else is a coincidence of letters
            // and is worth almost nothing.
            (_, true) => 16,
            (Some(p), _) if found == p + 1 => 12,
            _ => 1,
        };
        last = Some(found);
        at = found + 1;
    }
    // Reaching the end of a short haystack with everything matched is worth
    // something on its own.
    Some(score + (needle.chars().count() as i32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EditState;
    use applause_model::document::Document;
    use applause_model::ids::IdAlloc;

    fn ranked(query: &str) -> Vec<&'static str> {
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.open();
        for c in query.chars() {
            p.type_char(c);
        }
        p.matches(&registry, &ctx, &Keymap::empty())
            .iter()
            .take(5)
            .map(|m| m.id)
            .collect()
    }

    #[test]
    fn typing_the_initials_finds_the_action() {
        assert_eq!(ranked("split")[0], "clip.split-at-playhead");
        assert_eq!(ranked("humanize")[0], "note.humanize");
        // Two actions are called "Quantize …" and neither deserves to win on
        // the word alone; typing one more word separates them.
        let q = ranked("quantize");
        assert!(
            q.contains(&"note.quantize") && q.contains(&"automation.quantize-points"),
            "{q:?}"
        );
        assert_eq!(ranked("quantize notes")[0], "note.quantize");
        assert_eq!(ranked("quantize points")[0], "automation.quantize-points");
        assert!(
            ranked("bounce").contains(&"file.export-wav"),
            "{:?}",
            ranked("bounce")
        );
        // A subsequence, not a substring: this is the whole reason a palette
        // beats a menu.
        assert_eq!(ranked("splt")[0], "clip.split-at-playhead");
        assert_eq!(ranked("expwav")[0], "file.export-wav");
        // And the id is searchable too, for people who know it.
        assert!(
            ranked("track.add").contains(&"track.add-midi"),
            "{:?}",
            ranked("track.add")
        );
    }

    #[test]
    fn a_query_that_matches_nothing_gives_nothing() {
        assert!(ranked("zzzzzz").is_empty());
        // An empty query offers everything, in registration-independent order.
        let all = Registry::standard().len();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let p = Palette::new();
        assert_eq!(
            p.matches(&Registry::standard(), &ctx, &Keymap::empty())
                .len(),
            all
        );
    }

    #[test]
    fn a_disabled_action_is_offered_and_greyed() {
        // Hiding it would tell a user searching for "freeze" that the feature
        // does not exist. Showing it disabled tells them it needs a track.
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.open();
        for c in "freeze".chars() {
            p.type_char(c);
        }
        let matches = p.matches(&registry, &ctx, &Keymap::empty());
        let freeze = matches
            .iter()
            .find(|m| m.id == "track.freeze-selected")
            .expect("offered");
        assert!(!freeze.enabled, "with no track selected");

        // Accepting it anyway is allowed, and the *registry* is what refuses —
        // the one place `enabled` is checked.
        p.cursor = matches
            .iter()
            .position(|m| m.id == freeze.id)
            .expect("in the list");
        let step = p.accept(&registry, &ctx, &Keymap::empty());
        assert_eq!(
            step,
            Step::Run {
                action: "track.freeze-selected",
                value: None
            }
        );
        let mut ctx = Ctx::new(&edit, &doc, &mut ids);
        let out = registry
            .resolve("track.freeze-selected", &mut ctx)
            .expect("registered");
        assert!(out.is_empty());
        assert!(out.status.is_some(), "and it says why");
    }

    #[test]
    fn an_action_that_needs_a_value_asks_before_it_runs() {
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.open();
        for c in "set tempo".chars() {
            p.type_char(c);
        }
        assert_eq!(
            p.matches(&registry, &ctx, &Keymap::empty())[0].id,
            "tempo.set"
        );

        let Step::Ask(prompt) = p.accept(&registry, &ctx, &Keymap::empty()) else {
            panic!("expected a prompt")
        };
        assert_eq!(prompt.label, "Tempo (bpm)");
        assert_eq!(prompt.initial, "120", "prefilled from the project");
        assert!(prompt.numeric);
        assert!(matches!(
            p.mode,
            Mode::Prompting {
                action: "tempo.set",
                ..
            }
        ));

        for c in "140".chars() {
            p.type_char(c);
        }
        let step = p.accept(&registry, &ctx, &Keymap::empty());
        assert_eq!(
            step,
            Step::Run {
                action: "tempo.set",
                value: Some(Value::Number(140.0))
            }
        );
        assert!(!p.is_open(), "and it closed itself");
    }

    #[test]
    fn an_untouched_prompt_means_the_default_it_showed_you() {
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        assert!(matches!(
            p.invoke(&registry, &ctx, "tempo.set"),
            Step::Ask(_)
        ));
        let step = p.accept(&registry, &ctx, &Keymap::empty());
        assert_eq!(
            step,
            Step::Run {
                action: "tempo.set",
                value: Some(Value::Number(120.0))
            }
        );
    }

    /// Nobody who pressed a key for the tempo and changed their mind asked for a list
    /// of commands.
    #[test]
    fn escape_from_a_question_asked_by_itself_closes_it() {
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        assert!(matches!(p.invoke(&registry, &ctx, "tempo.set"), Step::Ask(_)));
        assert_eq!(p.cancel(), Step::Closed);
        assert!(!p.is_open());

        // The next one, out of the list, goes back to it as ever.
        p.open();
        assert!(matches!(p.invoke(&registry, &ctx, "tempo.set"), Step::Ask(_)));
        assert_eq!(p.cancel(), Step::Nothing);
        assert!(p.is_open());
    }

    #[test]
    fn escape_backs_out_of_the_prompt_and_keeps_the_query() {
        // Backing out of the prompt keeps both the action and the query.
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.open();
        for c in "tempo".chars() {
            p.type_char(c);
        }
        p.accept(&registry, &ctx, &Keymap::empty());
        for c in "14".chars() {
            p.type_char(c);
        }
        assert_eq!(p.input, "14");

        assert_eq!(p.cancel(), Step::Nothing, "the first Escape backs out");
        assert_eq!(p.mode, Mode::Listing);
        assert_eq!(p.query, "tempo", "and the search survives");
        assert_eq!(p.input, "", "the half-typed value does not");

        assert_eq!(p.cancel(), Step::Closed, "the second closes it");
        assert!(!p.is_open());
    }

    #[test]
    fn a_non_numeric_answer_reaches_the_action_rather_than_being_eaten() {
        // The palette does not validate. It captures a line and the action
        // decides — which is what keeps "what does this action want" in one
        // place.
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.invoke(&registry, &ctx, "tempo.set");
        p.input = "soon".into();
        let step = p.accept(&registry, &ctx, &Keymap::empty());
        assert_eq!(
            step,
            Step::Run {
                action: "tempo.set",
                value: Some(Value::Text("soon".into()))
            }
        );

        let mut ctx = Ctx::new(&edit, &doc, &mut ids);
        ctx.value = Some(Value::Text("soon".into()));
        let out = registry.resolve("tempo.set", &mut ctx).expect("registered");
        assert!(out.commands.is_empty());
        assert_eq!(out.status.as_deref(), Some("no tempo given"));
    }

    #[test]
    fn the_cursor_survives_the_list_shrinking_under_it() {
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.open();
        for _ in 0..50 {
            p.down();
        }
        let matches = p.matches(&registry, &ctx, &Keymap::empty());
        assert_eq!(p.selected(&matches), Some(50));

        // Past the end: the highlight is the last row, not an index nothing
        // can draw and `accept` would panic indexing.
        p.cursor = 9_999;
        assert_eq!(p.selected(&matches), Some(matches.len() - 1));
        let last = matches[matches.len() - 1].id;
        let mut q = p.clone();
        // It must be *that* row, not a panic and not row 9999. It takes a
        // parameter, so that is what it is asked for.
        let step = q.accept(&registry, &ctx, &Keymap::empty());
        let Some(crate::ActionParam::Text { prompt, .. }) = registry.get(last).and_then(|a| a.param.as_ref()) else {
            panic!("{last} takes no text")
        };
        assert!(
            matches!(&step, Step::Ask(p) if p.label == *prompt),
            "accepting past the end runs the last row: {step:?}"
        );
        p.cursor = 50;

        // Type until almost nothing matches: the highlight must land on a real
        // row, not index 50 of a three-row list.
        for c in "humanize".chars() {
            p.type_char(c);
        }
        let matches = p.matches(&registry, &ctx, &Keymap::empty());
        assert_eq!(p.cursor, 0, "and typing resets it anyway");
        assert!(p.selected(&matches).is_some_and(|i| i < matches.len()));

        // An empty list has nothing to highlight rather than index zero.
        for c in "zzz".chars() {
            p.type_char(c);
        }
        assert_eq!(
            p.selected(&p.matches(&registry, &ctx, &Keymap::empty())),
            None
        );
        assert_eq!(p.accept(&registry, &ctx, &Keymap::empty()), Step::Nothing);
    }

    #[test]
    fn re_opening_starts_a_fresh_search() {
        // A palette that remembered the last query would make the first
        // keystroke of the next search append to something you cannot see —
        // and the list would already be filtered before you typed anything.
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let mut p = Palette::new();
        p.open();
        for c in "humanize".chars() {
            p.type_char(c);
        }
        p.down();

        // Opening an already-open palette — Ctrl+P pressed twice, or the menu
        // item hit while it is up — is the case that matters: `close` resets
        // everything, so this is the only path a stale query can survive.
        p.open();
        assert_eq!(p.query, "");
        assert_eq!(p.cursor, 0);
        assert_eq!(
            p.matches(&registry, &ctx, &Keymap::empty()).len(),
            registry.len(),
            "everything is offered again"
        );
    }

    #[test]
    fn a_hit_on_the_start_of_a_word_beats_a_hit_in_the_middle_of_one() {
        // How people abbreviate: "mt" means Move To, not ForMat Time. Asserted
        // on the scorer directly because it is the property the ranking rests
        // on, and an end-to-end ordering assertion would pass by accident.
        let word_start = rank("mt", "Move to Playhead", "a.b").expect("matches");
        let mid_word = rank("mt", "Format Time", "a.b").expect("matches");
        assert!(word_start > mid_word, "{word_start} vs {mid_word}");

        // And a run of characters beats the same letters scattered.
        let run = rank("quan", "Quantize Notes", "a.b").expect("matches");
        let scattered = rank("quan", "Unique Fan", "a.b").expect("matches");
        assert!(run > scattered, "{run} vs {scattered}");
    }

    #[test]
    fn the_list_shows_the_key_an_action_is_on() {
        let registry = Registry::standard();
        let doc = Document::default();
        let edit = EditState::new();
        let mut ids = IdAlloc::new();
        let ctx = Ctx::new(&edit, &doc, &mut ids);
        let keys = Keymap::standard();
        let mut p = Palette::new();
        p.open();
        for c in "undo".chars() {
            p.type_char(c);
        }
        let m = &p.matches(&registry, &ctx, &keys)[0];
        assert_eq!(m.id, "edit.undo");
        assert_eq!(m.chord.map(|c| c.to_string()).as_deref(), Some("ctrl+z"));
    }
}
