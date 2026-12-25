//! **A search path, read the way the plugin formats' own code reads it.**
//!
//! `LV2_PATH` and `CLAP_PATH` are lists of directories, and what is in them is
//! whatever a login file put there. A shell would have expanded `~` and
//! `$HOME` on the way; `/etc/environment` and its relatives do not, so
//! `LV2_PATH=$HOME/.lv2:/usr/lib/lv2` reaches a program exactly as written —
//! and lilv, which hands each entry to `wordexp`, finds the plugins anyway.
//! This is the same expansion, so that what this crate lists is what lilv
//! loads. (It did not: on such a machine the user's own LV2 folder was missing
//! from the fingerprint that says whether the cached scan is still true, and a
//! plugin installed there went unseen until a manual rescan.)

use std::path::PathBuf;

/// Every directory `list` names, in order, with `~`, `$NAME` and `${NAME}`
/// filled in from `var`. Empty entries, and ones that need a home when there
/// is none, are left out.
pub(crate) fn directories(list: &str, var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    list.split(':')
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| expand(entry, var))
        .collect()
}

/// One entry. `None` only for a leading `~` with no `HOME` to stand for it;
/// any other variable that is not set expands to nothing, as in a shell.
fn expand(entry: &str, var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let mut out = String::new();
    let mut rest = entry;
    if let Some(after) = entry.strip_prefix('~') {
        if after.is_empty() || after.starts_with('/') {
            out.push_str(&var("HOME")?);
            rest = after;
        }
    }
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let (name, after) = match tail.strip_prefix('{') {
            Some(braced) => match braced.find('}') {
                Some(end) => (&braced[..end], &braced[end + 1..]),
                None => ("", tail),
            },
            None => {
                let end = tail
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(tail.len());
                (&tail[..end], &tail[end..])
            }
        };
        match name {
            // A `$` that names nothing is a `$`.
            "" => out.push('$'),
            name => out.push_str(&var(name).unwrap_or_default()),
        }
        rest = after;
    }
    out.push_str(rest);
    Some(PathBuf::from(out))
}

/// The process's own environment, as [`directories`] wants it.
pub(crate) fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_home(name: &str) -> Option<String> {
        match name {
            "HOME" => Some("/home/a".into()),
            "XDG_DATA_HOME" => Some("/data".into()),
            _ => None,
        }
    }

    fn dirs(list: &str) -> Vec<String> {
        directories(list, &at_home)
            .iter()
            .map(|p| p.display().to_string())
            .collect()
    }

    #[test]
    fn a_home_is_a_home_however_it_was_written() {
        // The three spellings that turn up in login files. The second is the
        // one a shell never sees and a program does.
        assert_eq!(
            dirs("~/.lv2:$HOME/.lv2:${HOME}/.lv2:~"),
            ["/home/a/.lv2", "/home/a/.lv2", "/home/a/.lv2", "/home/a"]
        );
    }

    #[test]
    fn other_variables_are_filled_in_and_plain_paths_are_left_alone() {
        assert_eq!(
            dirs("/usr/lib/lv2:$XDG_DATA_HOME/lv2::/opt/a~b/$UNSET/lv2"),
            ["/usr/lib/lv2", "/data/lv2", "/opt/a~b//lv2"]
        );
        // Not variables: a `$` at the end, one before a `/`, an unclosed brace.
        assert_eq!(dirs("/a$:/b/$/c:/d/${HOME"), ["/a$", "/b/$/c", "/d/${HOME"]);
        // Somebody else's home is not ours to guess.
        assert_eq!(dirs("~bob/.lv2"), ["~bob/.lv2"]);
    }

    #[test]
    fn with_no_home_the_entries_that_need_one_are_skipped() {
        let nowhere = |_: &str| None;
        let found = directories("~/.lv2:/usr/lib/lv2:$HOME/.lv2", &nowhere);
        assert_eq!(
            found,
            [PathBuf::from("/usr/lib/lv2"), PathBuf::from("/.lv2")],
            "`~` is dropped; an unset variable is empty, as in a shell"
        );
    }
}
