//! The folder of packages installed in the app.

use crate::{Error, Package, Result, activity, package};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Most iterations kept of each package. The oldest go first, except the very first.
const MAX_ITERATIONS: usize = 30;

/// Whom an iteration is by.
pub const CLAUDE: &str = "Claude";
pub const USER: &str = "You";

pub struct Library {
    dir: PathBuf,
    /// Beside the library: a folder for each package that Claude worked on, by its file
    /// name. It holds `<number>.cursorpack` and `<number>.json` for every iteration, and
    /// `working` with the fingerprint of what Claude last wrote.
    history: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// Seconds since 1970.
    pub when: u64,
    pub by: String,
    pub text: String,
    /// Of the package file.
    #[serde(default)]
    print: u64,
}

/// A package as it was when Claude finished a round of work, or before it changed
/// something of the user's.
#[derive(Clone, Debug, PartialEq)]
pub struct Iteration {
    /// 0 is what the package was before Claude, if it was there.
    pub number: u32,
    pub note: Note,
}

#[derive(Clone, Debug)]
pub struct LibraryEntry {
    pub path: PathBuf,
    pub package: Package,
}

impl Library {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let history = dir.with_file_name("history");
        Ok(Self { dir, history })
    }

    /// Every package file with its time and length, to notice changes from outside.
    pub fn stamps(&self) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
        let items = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        let mut out: Vec<_> = items
            .map(|i| (i.path(), i.metadata()))
            .filter(|(p, _)| p.extension().is_some_and(|e| e == package::EXTENSION))
            .filter_map(|(p, m)| m.ok().map(|m| (p, m.modified().ok(), m.len())))
            .collect();
        out.sort();
        out
    }

    /// Every readable package by name, plus the files that couldn't be read.
    pub fn load(&self) -> Result<(Vec<LibraryEntry>, Vec<String>)> {
        let (mut entries, mut failed) = (Vec::new(), Vec::new());
        for item in std::fs::read_dir(&self.dir)? {
            let path = item?.path();
            if path.extension().is_none_or(|e| e != package::EXTENSION) {
                continue;
            }
            match std::fs::read(&path)
                .map_err(Into::into)
                .and_then(|b| package::decode(&b))
            {
                Ok(package) => entries.push(LibraryEntry { path, package }),
                Err(e) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    failed.push(format!("{name}: {e}"));
                }
            }
        }
        entries.sort_by_key(|e| (e.package.name.to_lowercase(), e.path.clone()));
        Ok((entries, failed))
    }

    /// Add as a new package. Never replaces an existing one.
    pub fn add(&self, package: &Package) -> Result<PathBuf> {
        let path = self.free(&slug(&package.name));
        export(package, &path)?;
        Ok(path)
    }

    /// A path for a new package, by this name if it can be.
    fn free(&self, slug: &str) -> PathBuf {
        (1..)
            .map(|i| {
                if i == 1 {
                    slug.to_owned()
                } else {
                    format!("{slug}-{i}")
                }
            })
            .map(|s| self.dir.join(format!("{s}.{}", package::EXTENSION)))
            .find(|p| !p.exists() && !self.history_of(p).exists())
            .expect("some name is free")
    }

    /// Copy a package from another library, with its iterations. Never replaces one.
    pub fn bring(&self, from: &Library, path: &Path) -> Result<PathBuf> {
        let bytes = std::fs::read(path)?;
        let to = self.free(&path.file_stem().unwrap_or_default().to_string_lossy());
        if let Ok(items) = std::fs::read_dir(from.history_of(path)) {
            std::fs::create_dir_all(self.history_of(&to))?;
            for item in items {
                let item = item?;
                std::fs::copy(item.path(), self.history_of(&to).join(item.file_name()))?;
            }
        }
        write_whole(&to, &bytes)?;
        Ok(to)
    }

    /// Where a package file of this name would be.
    pub fn path_of(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.{}", package::EXTENSION))
    }

    /// Delete a package and all its iterations.
    pub fn remove(&self, entry: &Path) -> Result<()> {
        std::fs::remove_file(entry)?;
        match std::fs::remove_dir_all(self.history_of(entry)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Replace a package with the user's edition of it.
    pub fn save(&self, package: &Package, path: &Path) -> Result<()> {
        // Don't lose what Claude was in the middle of.
        if let Some(there) = read_if_there(path)?
            && self.is_working(path, &there)
        {
            self.keep(path, &there)?;
        }
        export(package, path)
    }

    // ---- Claude's iterations ----

    /// Add a new package for Claude to work on.
    pub fn add_working(&self, package: &Package) -> Result<PathBuf> {
        let path = self.add(package)?;
        self.mark_working(&path, &package::encode(package)?)?;
        Ok(path)
    }

    /// Replace a package with a step of Claude's work, which isn't an iteration yet. What
    /// the user had before is kept as one.
    pub fn work(&self, package: &Package, path: &Path) -> Result<()> {
        let bytes = package::encode(package)?;
        if let Some(there) = read_if_there(path)?
            && !self.is_working(path, &there)
        {
            self.keep(path, &there)?;
        }
        write_whole(path, &bytes)?;
        self.mark_working(path, &bytes)
    }

    /// Keep the package as it is now as an iteration, and return its number.
    pub fn finish(&self, path: &Path, text: &str) -> Result<u32> {
        let bytes = std::fs::read(path)?;
        if let Some(same) = self.which(path, &bytes) {
            let text = format!("Nothing has changed since iteration {same}");
            return Err(Error::Other(text));
        }
        self.record(path, &bytes, CLAUDE, text)
    }

    /// Oldest first.
    pub fn iterations(&self, path: &Path) -> Vec<Iteration> {
        let Ok(items) = std::fs::read_dir(self.history_of(path)) else {
            return Vec::new();
        };
        let mut out: Vec<Iteration> = items
            .flatten()
            .map(|i| i.path())
            .filter(|p| p.extension().is_some_and(|e| e == package::EXTENSION))
            .filter_map(|p| {
                let number = p.file_stem()?.to_str()?.parse().ok()?;
                let note = std::fs::read(p.with_extension("json")).ok();
                let note = note.and_then(|n| serde_json::from_slice(&n).ok());
                let mut note: Note = note.unwrap_or_default();
                if note.print == 0 {
                    note.print = fingerprint(&std::fs::read(&p).ok()?);
                }
                Some(Iteration { number, note })
            })
            .collect();
        out.sort_by_key(|v| v.number);
        out
    }

    pub fn iteration(&self, path: &Path, number: u32) -> Result<Package> {
        package::decode(&self.iteration_bytes(path, number)?)
    }

    /// Which iteration the package is now. `None` while something is unfinished.
    pub fn current(&self, path: &Path) -> Option<u32> {
        self.which(path, &std::fs::read(path).ok()?)
    }

    /// Whether the package is exactly as Claude left it.
    pub fn is_claudes(&self, path: &Path) -> bool {
        std::fs::read(path).is_ok_and(|b| self.is_working(path, &b))
    }

    /// Whether Claude has worked on a package.
    pub fn has_iterations(&self, path: &Path) -> bool {
        self.history_of(path).exists()
    }

    /// Make an iteration the current package again. Anything unfinished is kept as one.
    pub fn go_back(&self, path: &Path, number: u32) -> Result<()> {
        let bytes = self.iteration_bytes(path, number)?;
        if let Some(there) = read_if_there(path)? {
            self.keep(path, &there)?;
        }
        write_whole(path, &bytes)
    }

    fn history_of(&self, path: &Path) -> PathBuf {
        self.history.join(path.file_stem().unwrap_or_default())
    }
    fn iteration_file(&self, path: &Path, number: u32) -> PathBuf {
        self.history_of(path)
            .join(format!("{number}.{}", package::EXTENSION))
    }
    fn iteration_bytes(&self, path: &Path, number: u32) -> Result<Vec<u8>> {
        read_if_there(&self.iteration_file(path, number))?
            .ok_or_else(|| Error::Other(format!("There is no iteration {number}")))
    }
    fn which(&self, path: &Path, bytes: &[u8]) -> Option<u32> {
        let print = fingerprint(bytes);
        let all = self.iterations(path).into_iter().rev();
        all.map(|v| (v.number, v.note.print))
            .find(|v| v.1 == print)
            .map(|v| v.0)
    }

    fn working_file(&self, path: &Path) -> PathBuf {
        self.history_of(path).join("working")
    }
    fn mark_working(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        std::fs::create_dir_all(self.history_of(path))?;
        let print = fingerprint(bytes).to_string();
        Ok(std::fs::write(self.working_file(path), print)?)
    }
    fn is_working(&self, path: &Path, bytes: &[u8]) -> bool {
        let mark = std::fs::read_to_string(self.working_file(path));
        mark.is_ok_and(|m| m == fingerprint(bytes).to_string())
    }

    /// Make an iteration of what is there, if it isn't one.
    fn keep(&self, path: &Path, there: &[u8]) -> Result<()> {
        if self.which(path, there).is_some() {
            return Ok(());
        }
        let (by, text) = if self.is_working(path, there) {
            (CLAUDE, "Not finished")
        } else if self.iterations(path).is_empty() {
            (USER, "Before Claude")
        } else {
            (USER, "Your edits")
        };
        self.record(path, there, by, text).map(|_| ())
    }

    fn record(&self, path: &Path, bytes: &[u8], by: &str, text: &str) -> Result<u32> {
        std::fs::create_dir_all(self.history_of(path))?;
        let old = self.iterations(path);
        let first = u32::from(by == CLAUDE);
        let number = old.last().map_or(first, |v| v.number + 1);
        let file = self.iteration_file(path, number);
        let note = Note {
            when: activity::now(),
            by: by.into(),
            text: text.into(),
            print: fingerprint(bytes),
        };
        std::fs::write(file.with_extension("json"), serde_json::to_vec(&note)?)?;
        write_whole(&file, bytes)?;
        let extra = (old.len() + 1).saturating_sub(MAX_ITERATIONS);
        for v in old.iter().skip(1).take(extra) {
            let file = self.iteration_file(path, v.number);
            // Best effort: one too many is harmless.
            let _ = std::fs::remove_file(file.with_extension("json"));
            let _ = std::fs::remove_file(file);
        }
        Ok(number)
    }
}

fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Tells whether a file is exactly a known one (FNV-1a).
pub fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Write a package to a file outside the library.
pub fn export(package: &Package, path: &Path) -> Result<()> {
    write_whole(path, &package::encode(package)?)
}

/// Write to a temporary file first, so a crash can't leave half a package.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, bytes)?;
    Ok(std::fs::rename(&temp, path)?)
}

/// Device names Windows won't allow as file names.
pub(crate) fn is_reserved(name: &str) -> bool {
    let n = name.to_lowercase();
    ["con", "prn", "aux", "nul"].contains(&n.as_str())
        || (n.len() == 4
            && (n.starts_with("com") || n.starts_with("lpt"))
            && n.ends_with(|c: char| c.is_ascii_digit()))
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars().take(60) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() || is_reserved(out) {
        format!("package-{out}").trim_end_matches('-').into()
    } else {
        out.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, Library) {
        let tmp = tempfile::tempdir().unwrap();
        let l = Library::open(tmp.path().join("library")).unwrap();
        (tmp, l)
    }
    fn notes(l: &Library, path: &Path) -> Vec<(u32, String)> {
        let all = l.iterations(path).into_iter();
        all.map(|v| (v.number, v.note.text)).collect()
    }
    fn by(name: &str) -> Package {
        Package {
            author: name.into(),
            ..Package::named("Frost")
        }
    }

    #[test]
    fn only_finished_rounds_of_claude_are_iterations() {
        let (_tmp, l) = library();
        let path = l.add_working(&by("")).unwrap();
        l.work(&by("a"), &path).unwrap();
        l.work(&by("b"), &path).unwrap();
        assert!(l.iterations(&path).is_empty() && l.current(&path).is_none());
        assert_eq!(l.finish(&path, "First").unwrap(), 1);
        assert!(l.finish(&path, "Again").is_err());
        l.work(&by("c"), &path).unwrap();
        assert_eq!(l.current(&path), None);
        assert_eq!(l.finish(&path, "Second").unwrap(), 2);
        let expected = [(1, "First".to_owned()), (2, "Second".into())];
        assert_eq!(notes(&l, &path), expected);

        // Going back and on from there loses nothing, and adds nothing by itself.
        l.go_back(&path, 1).unwrap();
        assert_eq!(l.current(&path), Some(1));
        assert_eq!(l.load().unwrap().0[0].package, by("b"));
        l.work(&by("d"), &path).unwrap();
        assert_eq!(notes(&l, &path), expected);
        l.go_back(&path, 2).unwrap();
        assert_eq!(notes(&l, &path)[2], (3, "Not finished".into()));
        assert_eq!(l.iteration(&path, 3).unwrap(), by("d"));
        assert!(l.go_back(&path, 9).is_err());
        l.remove(&path).unwrap();
        assert!(!l.has_iterations(&path) && !path.exists());
    }

    #[test]
    fn the_users_own_work_is_safe_from_claude() {
        let (_tmp, l) = library();
        let path = l.add(&by("me")).unwrap();
        l.save(&by("me again"), &path).unwrap();
        // Saving in the app keeps no iterations.
        assert!(!l.has_iterations(&path));
        l.work(&by("claude"), &path).unwrap();
        assert_eq!(l.iteration(&path, 0).unwrap(), by("me again"));
        // Saving over unfinished work keeps that, too.
        l.save(&by("mine"), &path).unwrap();
        l.save(&by("mine 2"), &path).unwrap();
        l.work(&by("claude 2"), &path).unwrap();
        l.finish(&path, "Done").unwrap();
        let all = ["Before Claude", "Not finished", "Your edits", "Done"];
        let all: Vec<_> = (0..).zip(all.map(String::from)).collect();
        assert_eq!(notes(&l, &path), all);
        assert_eq!(l.iteration(&path, 2).unwrap(), by("mine 2"));
    }

    #[test]
    fn the_first_and_the_latest_iterations_are_kept() {
        let (tmp, l) = library();
        let path = l.add(&by("me")).unwrap();
        for i in 0..MAX_ITERATIONS + 4 {
            l.work(&by(&i.to_string()), &path).unwrap();
            l.finish(&path, "").unwrap();
        }
        let kept = l.iterations(&path);
        assert_eq!((kept.len(), kept[0].number), (MAX_ITERATIONS, 0));
        assert_eq!(kept.last().unwrap().number as usize, MAX_ITERATIONS + 4);
        let files = std::fs::read_dir(tmp.path().join("history/frost")).unwrap();
        assert_eq!(files.count(), MAX_ITERATIONS * 2 + 1);
    }
}
