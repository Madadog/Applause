//! **The command registry** — what a command *is*, apart from what it does.
//!
//! Every user-visible operation in the DAW is a command: a value that can be
//! applied, undone, logged, sent over a wire, bound to a key, listed in a
//! palette, or typed at a CLI. That last group needs something the value itself
//! doesn't carry — a stable id, a human title, a category, and a description of
//! its arguments. This module is that description; [`Commands`] generates it.
//!
//! # Ids are format
//!
//! A [`CommandMeta::id`] is referenced by keymaps, scripts and saved
//! preferences. It outlives the variant name it was derived from, so renaming
//! `SetGain` to `SetFader` must **not** silently change `track.set-gain` — hence
//! `#[cmd(id = "…")]`, and hence `tests/command_ids.rs`, which pins the full id
//! list per domain. A rename then shows up as a diff to approve rather than a
//! binding that quietly stops working.

use serde::{Deserialize, Serialize};

use crate::ids::TrackId;

pub use applause_model_derive::Commands;

/// Where a command is filed in a palette.
///
/// Deliberately coarse. This is a grouping for humans scanning a list, not a
/// taxonomy — the domain module a command lives in is the real classification,
/// and it is already in the id.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Category {
    Transport,
    Tempo,
    Track,
    Routing,
    Plugin,
    Clip,
    Note,
    Automation,
    Take,
    Marker,
    Project,
}

/// Stable, enumerable metadata for one command kind, independent of any
/// instance's payload.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CommandMeta {
    /// A stable dotted id, e.g. `"track.set-gain"`. **Keep these forever.**
    pub id: &'static str,
    /// A human-readable label, e.g. `"Set Gain"`.
    pub title: &'static str,
    pub category: Category,
}

/// What one of a command's arguments is.
///
/// # Why `Opaque` instead of a variant per domain type
///
/// A variant per non-primitive type would mean one more variant for every new
/// domain type, and none of them is form-buildable anyway: choosing a plugin
/// is a browser, not a text field.
///
/// So the non-primitive cases carry their type's *name*. A palette that knows
/// how to edit a `Route` matches on `Opaque("Route")`; one that doesn't shows
/// the command without an inline form, which is what it would have done
/// anyway.
///
/// **`Serialize` but not `Deserialize`**, here and on [`ParamSpec`]: a schema
/// is generated at compile time and can be *published* (to a client, to
/// documentation, to a shell completion), but reading one back in would mean
/// accepting a description of commands this binary might not have. The
/// authority is the code.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
pub enum ParamType {
    Bool,
    /// Free text — a name, a comment.
    Text,
    /// A position in an ordered list (a reorder target).
    Index,
    Int {
        min: Option<i64>,
        max: Option<i64>,
    },
    Float {
        min: Option<f64>,
        max: Option<f64>,
    },
    /// A musical position or duration
    /// ([`MusicalTime`](applause_time::MusicalTime)).
    Ticks,
    /// A count of audio frames.
    Samples,
    /// A tempo in BPM.
    Tempo,
    /// An id of the named thing — `Id("Track")` for a `TrackId`. A palette
    /// reads this as "offer a picker of these".
    Id(&'static str),
    /// One of a closed set of strings.
    Enum {
        options: &'static [&'static str],
    },
    /// Several of the inner type.
    List(&'static ParamType),
    /// A domain type, named. See the type-level note.
    Opaque(&'static str),
}

/// One argument: the name of the field it comes from, and its type.
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
pub struct ParamSpec {
    /// **The field's own name.** Generated, so it cannot drift from the variant
    /// it describes.
    pub name: &'static str,
    pub ty: ParamType,
    /// The field is an `Option`: the command is valid without it.
    pub optional: bool,
}

/// What `#[derive(Commands)]` implements — the registry, reached generically.
///
/// A palette, a keymap or a CLI wants "every command in the program" without
/// naming each domain enum. This is the shape that lets a caller fold them
/// together.
pub trait CommandSet {
    type Kind: Copy + 'static;

    fn kind(&self) -> Self::Kind;
    fn all() -> &'static [Self::Kind];
    fn meta_of(kind: Self::Kind) -> CommandMeta;
    fn params_of(kind: Self::Kind) -> &'static [ParamSpec];

    /// Whether any of its fields is this track: what it is done to, what it
    /// moves something onto, what it listens to.
    fn names(&self, track: TrackId) -> bool;

    /// This command set's registry entries, in declaration order.
    fn registry() -> Vec<CommandMeta> {
        Self::all().iter().map(|&k| Self::meta_of(k)).collect()
    }

    /// This command's own metadata.
    fn meta(&self) -> CommandMeta {
        Self::meta_of(self.kind())
    }

    /// This command's argument schema.
    fn params(&self) -> &'static [ParamSpec] {
        Self::params_of(self.kind())
    }
}

/// Assert a command set's ids are unique and stable.
///
/// `tests/command_ids.rs` calls this once per domain with the full expected id
/// list. Duplicate ids are the failure that matters most: two commands answering
/// to one name means a keymap binds to whichever the lookup happens to find.
pub fn check_ids<C: CommandSet>(expected: &[&str]) {
    let ids: Vec<&str> = C::registry().iter().map(|m| m.id).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    let before = sorted.len();
    sorted.dedup();
    assert_eq!(before, sorted.len(), "two commands share an id: {ids:?}");
    assert_eq!(
        ids, expected,
        "command ids changed.\n\
         These are referenced by keymaps, scripts and saved preferences, so a \
         change here is a format change: approve it deliberately by updating \
         this list, or keep the old id by pinning the variant part with \
         #[cmd(id = \"…\")] (the domain prefix is added for you)."
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::MusicalTime;

    /// A stand-in for a real domain enum, exercising every inference rule the
    /// derive has, so the *macro* is tested by something that cannot change
    /// under it.
    #[derive(Commands)]
    #[commands(domain = "demo", category = Track)]
    #[allow(dead_code)]
    enum DemoCommand {
        /// Unit variant: no arguments at all.
        Play,

        Rename {
            id: TrackId,
            name: String,
        },

        #[cmd(title = "Set Fader")]
        SetGain {
            id: TrackId,
            #[param(min = -60.0, max = 24.0)]
            db: f64,
        },

        #[cmd(id = "legacy-name")]
        Renamed {
            flag: bool,
        },

        Positions {
            at: MusicalTime,
            len: Option<MusicalTime>,
            each: Vec<MusicalTime>,
        },

        Mixed {
            slot: usize,
            count: u32,
            #[param(kind = Samples)]
            offset: u64,
            #[param(options("Resample", "Wsola"))]
            algo: String,
            route: Route,
            #[param(skip)]
            _internal: u8,
        },
    }

    // Minimal stand-ins so the fixture compiles on its own.
    #[derive(Clone, Copy, Debug)]
    struct Route;

    #[test]
    fn ids_default_to_the_kebab_cased_variant_under_the_domain() {
        check_ids::<DemoCommand>(&[
            "demo.play",
            "demo.rename",
            "demo.set-gain",
            "demo.legacy-name",
            "demo.positions",
            "demo.mixed",
        ]);
    }

    #[test]
    fn titles_default_to_the_spaced_variant_and_can_be_overridden() {
        let by_id = |id: &str| {
            DemoCommand::registry()
                .into_iter()
                .find(|m| m.id == id)
                .unwrap()
        };
        assert_eq!(by_id("demo.set-gain").title, "Set Fader");
        assert_eq!(by_id("demo.rename").title, "Rename");
        assert_eq!(by_id("demo.legacy-name").title, "Renamed");
        assert_eq!(by_id("demo.play").category, Category::Track);
    }

    #[test]
    fn the_kind_tag_ignores_the_payload() {
        // The point of the tag: two commands of the same kind with different
        // arguments compare equal as kinds, which is what a keymap binds to.
        let a = DemoCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        };
        let b = DemoCommand::SetGain {
            id: TrackId(9),
            db: 0.0,
        };
        assert_eq!(a.kind(), b.kind());
        assert_ne!(a.kind(), DemoCommand::Play.kind());
        assert_eq!(a.meta().id, "demo.set-gain");
    }

    #[test]
    fn a_command_knows_which_tracks_it_names() {
        let c = DemoCommand::SetGain {
            id: TrackId(1),
            db: 0.0,
        };
        assert!(c.names(TrackId(1)));
        assert!(!c.names(TrackId(2)));
        assert!(!DemoCommand::Play.names(TrackId(1)));
        // Whatever the field is called, and in every one there is.
        let from = crate::looper::LoopCommand::Move {
            track: TrackId(3),
            id: crate::ids::LoopId(1),
            to: TrackId(4),
            slot: 0,
        };
        assert!(from.names(TrackId(3)) && from.names(TrackId(4)));
        assert!(!from.names(TrackId(5)));
    }

    #[test]
    fn every_kind_is_reachable_from_all_and_in_declaration_order() {
        assert_eq!(DemoCommandKind::ALL.len(), 6);
        assert_eq!(DemoCommandKind::ALL[0], DemoCommandKind::Play);
        assert_eq!(DemoCommandKind::ALL[5], DemoCommandKind::Mixed);
    }

    #[test]
    fn parameter_names_come_from_the_fields_so_they_cannot_drift() {
        let names: Vec<&str> = DemoCommandKind::Rename
            .params()
            .iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, vec!["id", "name"]);
        assert!(
            DemoCommandKind::Play.params().is_empty(),
            "a unit variant has no arguments"
        );
    }

    #[test]
    fn primitive_types_are_inferred_and_bounds_come_from_the_attribute() {
        let p = DemoCommandKind::SetGain.params();
        assert_eq!(
            p[0].ty,
            ParamType::Id("Track"),
            "a `…Id` type is an id of that thing"
        );
        assert_eq!(
            p[1].ty,
            ParamType::Float {
                min: Some(-60.0),
                max: Some(24.0)
            }
        );
        assert_eq!(DemoCommandKind::Rename.params()[1].ty, ParamType::Text);
        assert_eq!(DemoCommandKind::Renamed.params()[0].ty, ParamType::Bool);
    }

    #[test]
    fn option_marks_a_parameter_optional_and_vec_makes_it_a_list() {
        let p = DemoCommandKind::Positions.params();
        assert_eq!((p[0].ty, p[0].optional), (ParamType::Ticks, false));
        assert_eq!(
            (p[1].ty, p[1].optional),
            (ParamType::Ticks, true),
            "Option<T> is the same parameter, allowed to be absent"
        );
        assert_eq!(p[2].ty, ParamType::List(&ParamType::Ticks));
    }

    #[test]
    fn attributes_override_inference_and_skip_removes_a_field() {
        let p = DemoCommandKind::Mixed.params();
        let names: Vec<&str> = p.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            vec!["slot", "count", "offset", "algo", "route"],
            "`skip` drops `_internal`"
        );
        assert_eq!(p[0].ty, ParamType::Index, "usize is a position in a list");
        assert_eq!(
            p[1].ty,
            ParamType::Int {
                min: None,
                max: None
            }
        );
        assert_eq!(
            p[2].ty,
            ParamType::Samples,
            "`kind = Samples` beats the u64 default"
        );
        assert_eq!(
            p[3].ty,
            ParamType::Enum {
                options: &["Resample", "Wsola"]
            }
        );
        assert_eq!(
            p[4].ty,
            ParamType::Opaque("Route"),
            "a domain type is carried by name rather than needing its own variant"
        );
    }

    #[test]
    fn the_registry_can_be_walked_without_naming_the_enum() {
        // What a palette actually does: fold every domain's registry together.
        fn titles<C: CommandSet>() -> Vec<&'static str> {
            C::registry().into_iter().map(|m| m.title).collect()
        }
        assert!(titles::<DemoCommand>().contains(&"Set Fader"));
    }
}
