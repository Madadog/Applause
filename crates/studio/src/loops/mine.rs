//! **The user's own versions** of what is in the library, kept by name on this
//! machine: a [`Recipe`] each, in a small JSON file of its own, so that one can
//! be copied to another machine or deleted by hand.
//!
//! Never part of a project: a clip made from one has the whole recipe, and
//! opens on a machine that has never heard of it.

use std::path::{Path, PathBuf};

use applause_edit::loops::Recipe;

/// One of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub name: String,
    pub recipe: Recipe,
}

/// All of them, and the folder they are in.
#[derive(Clone, Debug, Default)]
pub struct Mine {
    /// `None` where nobody has said: then nothing can be kept.
    root: Option<PathBuf>,
    all: Vec<Own>,
    /// Counts changes, for whoever has made something of the list.
    pub serial: u64,
}

impl Mine {
    /// Keep them in `root`, and read what is there.
    pub fn keep_in(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.read();
    }

    /// Read the folder again. A file that is not a recipe is left alone.
    pub fn read(&mut self) {
        let files = (self.root.iter())
            .filter_map(|r| std::fs::read_dir(r).ok())
            .flatten()
            .flatten();
        self.all = files.filter_map(|f| read(&f.path())).collect();
        self.all.sort_by_key(|o| o.name.to_lowercase());
        self.serial += 1;
    }

    pub fn all(&self) -> &[Own] {
        &self.all
    }

    pub fn find(&self, name: &str) -> Option<&Own> {
        self.all.iter().find(|o| o.name == name)
    }

    /// Keep `recipe` as `name`, in place of one of that name. The name it was
    /// kept under: without what a file system would object to.
    pub fn save(&mut self, name: &str, recipe: &Recipe) -> Result<String, String> {
        let root = self.root.as_ref().ok_or("nothing can be kept here")?;
        let name: String = name
            .trim()
            .trim_start_matches('.')
            .chars()
            .map(|c| {
                if r#"/\:*?"<>|"#.contains(c) || c.is_control() {
                    '-'
                } else {
                    c
                }
            })
            .take(60)
            .collect();
        if name.is_empty() {
            return Err("it needs a name".into());
        }
        // What it is, and not where it was heard.
        let mut kept = recipe.clone();
        kept.changes = None;
        let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
        let file = root.join(format!("{name}.json"));
        std::fs::create_dir_all(root)
            .and_then(|()| std::fs::write(&file, text))
            .map_err(|e| format!("{}: {e}", file.display()))?;
        self.read();
        Ok(name)
    }

    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        let root = self.root.as_ref().ok_or("nothing is kept here")?;
        let file = root.join(format!("{name}.json"));
        std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        self.read();
        Ok(())
    }
}

fn read(path: &Path) -> Option<Own> {
    if path.extension()? != "json" {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let recipe: Recipe = serde_json::from_str(&text).ok()?;
    Some(Own {
        name: path.file_stem()?.to_string_lossy().into_owned(),
        recipe,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_kept_by_name_and_found_and_thrown_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut mine = Mine::default();
        let mut r = Recipe::new("bass/walking");
        r.knobs.all.set("swing", 70.0);
        assert!(mine.save("Lazy", &r).is_err(), "nowhere to keep it");
        mine.keep_in(dir.path().join("loops"));
        assert_eq!(mine.save(" Lazy/walk ", &r).unwrap(), "Lazy-walk");
        assert_eq!(mine.save("a", &r).unwrap(), "a");
        std::fs::write(dir.path().join("loops/x.json"), "not one").unwrap();
        let mut again = Mine::default();
        again.keep_in(dir.path().join("loops"));
        let names: Vec<&str> = again.all().iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["a", "Lazy-walk"]);
        assert_eq!(again.find("Lazy-walk").unwrap().recipe, r);
        again.delete("a").unwrap();
        assert!(again.find("a").is_none() && again.delete("a").is_err());
        assert!(again.save("  ", &r).is_err());
    }
}
