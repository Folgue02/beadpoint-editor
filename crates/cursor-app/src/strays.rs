//! Packages that an old helper of Claude saved in the folder from before the app was renamed.

use crate::bundled;
use cursor_core::library::fingerprint;
use cursor_core::{Library, LibraryEntry, Result};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Fingerprints of what the user already decided about.
const DONE_FILE: &str = "old-folder-done";

type Stamps = Vec<(PathBuf, Option<SystemTime>, u64)>;

pub struct Strays {
    /// The old folder, which needn't be there. `None` if it is the one in use.
    pub old_dir: Option<PathBuf>,
    data_dir: PathBuf,
    seen: Stamps,
    found: Vec<LibraryEntry>,
}

impl Strays {
    /// Not looking anywhere yet, so that tests never find the real one.
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            old_dir: None,
            data_dir,
            seen: Vec::new(),
            found: Vec::new(),
        }
    }

    pub fn names(&self) -> Vec<&str> {
        let names = self.found.iter().map(|e| e.package.name.as_str());
        names.collect()
    }

    /// The old library. Never makes the folder.
    fn old(&self) -> Option<Library> {
        let dir = self.old_dir.as_ref()?.join("library");
        dir.is_dir().then(|| Library::open(dir).ok()).flatten()
    }

    fn done(&self) -> Vec<u64> {
        let text = std::fs::read_to_string(self.data_dir.join(DONE_FILE)).unwrap_or_default();
        let prints = text.lines().filter_map(|l| u64::from_str_radix(l, 16).ok());
        prints.collect()
    }

    /// Look again if anything there has changed.
    pub fn look(&mut self, library: &Library) {
        let Some(old) = self.old() else {
            self.seen.clear();
            self.found.clear();
            return;
        };
        let stamps = old.stamps();
        if stamps == self.seen {
            return;
        }
        self.seen = stamps;
        let done = self.done();
        let old_dir = self.old_dir.as_ref().expect("the library is in it");
        let ours = bundled::given(&old_dir.join("bundled-packages"));
        // One that can't be read is left where it is.
        let all = old.load().map(|(all, _)| all).unwrap_or_default();
        let is_stray = |e: &LibraryEntry| {
            let Ok(bytes) = std::fs::read(&e.path) else {
                return false;
            };
            let print = fingerprint(&bytes);
            let known = done.contains(&print) || ours.contains(&print);
            !known && is_news(&e.path, &bytes, library)
        };
        self.found = all.into_iter().filter(is_stray).collect();
    }

    /// Copy them to the library, with what Claude needs to go on with them. The old folder
    /// stays as it is. Returns their names, and where they are now.
    pub fn bring(&mut self, library: &Library) -> Result<Vec<(String, PathBuf)>> {
        let Some(old) = self.old() else {
            return Ok(Vec::new());
        };
        self.copy_drawings()?;
        let mut out = Vec::new();
        while let Some(e) = self.found.first() {
            let to = library.bring(&old, &e.path)?;
            out.push((e.package.name.clone(), to.clone()));
            // As it was copied: Claude may have changed the old one since.
            self.note(&[fingerprint(&std::fs::read(to)?)])?;
            self.found.remove(0);
        }
        Ok(out)
    }

    /// Don't offer these again, unless they change.
    pub fn leave(&mut self) -> Result<()> {
        let files = self.found.iter().map(|e| std::fs::read(&e.path));
        let prints: Vec<_> = files.flatten().map(|b| fingerprint(&b)).collect();
        self.note(&prints)?;
        self.found.clear();
        Ok(())
    }

    fn note(&self, prints: &[u64]) -> Result<()> {
        let mut all = self.done();
        all.extend(prints);
        let text: String = all.iter().map(|p| format!("{p:016x}\n")).collect();
        Ok(std::fs::write(self.data_dir.join(DONE_FILE), text)?)
    }

    fn copy_drawings(&self) -> Result<()> {
        let from = self
            .old_dir
            .as_ref()
            .expect("looked in it")
            .join("drawings");
        let to = self.data_dir.join("drawings");
        let items = match std::fs::read_dir(from) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            items => items?,
        };
        std::fs::create_dir_all(&to)?;
        for item in items {
            let item = item?;
            // They are named after what they draw, so the same name is the same drawing.
            let there = to.join(item.file_name());
            if !there.exists() {
                std::fs::copy(item.path(), there)?;
            }
        }
        Ok(())
    }
}

/// Whether the library lacks this, or has an older one under that file name.
fn is_news(path: &Path, bytes: &[u8], library: &Library) -> bool {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let here = library.path_of(&name);
    let Ok(there) = std::fs::read(&here) else {
        return true;
    };
    let time = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    there != bytes && time(path) > time(&here)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cursor_core::{Package, package};

    fn named(name: &str) -> Package {
        Package {
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn brings_what_an_old_helper_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let (new_dir, old_dir) = (tmp.path().join("new"), tmp.path().join("old"));
        let library = Library::open(new_dir.join("library")).unwrap();
        let mut strays = Strays::new(new_dir.clone());
        strays.look(&library);
        strays.old_dir = Some(old_dir.clone());
        strays.look(&library);
        assert!(strays.names().is_empty() && !old_dir.exists());

        let old = Library::open(old_dir.join("library")).unwrap();
        let teal = old.add_working(&named("Teal")).unwrap();
        old.finish(&teal, "First").unwrap();
        // One of ours, and one that is here already.
        std::fs::write(old.path_of("amber"), bundled::PACKAGES[0].1).unwrap();
        let same = package::encode(&named("Same")).unwrap();
        for l in [&library, &old] {
            std::fs::write(l.path_of("same"), &same).unwrap();
        }
        std::fs::create_dir_all(old_dir.join("drawings")).unwrap();
        std::fs::write(old_dir.join("drawings/1.json"), "{}").unwrap();
        strays.look(&library);
        assert_eq!(strays.names(), ["Teal"]);

        let brought = strays.bring(&library).unwrap();
        assert_eq!(brought, [("Teal".to_owned(), library.path_of("teal"))]);
        assert!(strays.names().is_empty());
        assert_eq!(library.iterations(&brought[0].1).len(), 1);
        assert!(new_dir.join("drawings/1.json").exists() && teal.exists());
        // Not again, even once the user deletes it.
        library.remove(&brought[0].1).unwrap();
        strays.seen.clear();
        strays.look(&library);
        assert!(strays.names().is_empty());

        // A later edition never replaces the user's.
        library.add(&named("Teal")).unwrap();
        old.work(&named("Teal two"), &teal).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(&teal).unwrap();
        file.set_modified(later).unwrap();
        strays.look(&library);
        assert_eq!(strays.names(), ["Teal two"]);
        let brought = strays.bring(&library).unwrap();
        assert_eq!(brought[0].1, library.path_of("teal-2"));

        old.add(&named("Unwanted")).unwrap();
        strays.look(&library);
        assert_eq!(strays.names(), ["Unwanted"]);
        strays.leave().unwrap();
        strays.seen.clear();
        strays.look(&library);
        assert!(strays.names().is_empty());
    }
}
