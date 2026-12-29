//! How the app and Claude's helper notice that they are of different versions. Each leaves
//! its own in the data folder, as Claude may go on with a helper from before an update.

use crate::VERSION;
use std::path::{Path, PathBuf};

const APP_FILE: &str = "app-version";

/// How Claude was connected, which decides how to bring its helper up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// By the app, in the settings of Claude for desktop.
    Desktop,
    /// By a file that holds a copy of the helper.
    Extension,
    Code,
    /// Without saying how.
    Other,
}

impl Via {
    pub const ALL: [Self; 4] = [Self::Desktop, Self::Extension, Self::Code, Self::Other];

    /// The option that the helper is started with.
    pub fn option(self) -> Option<&'static str> {
        match self {
            Self::Desktop => Some(crate::FOR_DESKTOP),
            Self::Extension => Some("--for-extension"),
            Self::Code => Some("--for-code"),
            Self::Other => None,
        }
    }

    /// Where the helper writes its version when Claude starts it.
    pub fn seen_file(self, data_dir: &Path) -> PathBuf {
        data_dir.join(match self {
            Self::Desktop => crate::DESKTOP_SEEN,
            Self::Extension => "claude-seen-extension",
            Self::Code => "claude-seen-code",
            Self::Other => "claude-seen-other",
        })
    }

    /// What the user does to get the new helper.
    pub fn fix(self) -> &'static str {
        match self {
            Self::Desktop => {
                "Quit Claude completely, as closing its window isn't enough. Then open it again."
            }
            Self::Extension => {
                "In Beadpoint, choose Make with Claude > Other ways to connect > Save extension \
                 file, and install that file in Claude again."
            }
            Self::Code => {
                "Start Claude Code again. If that doesn't help, run the command that Beadpoint \
                 shows under Make with Claude > Other ways to connect."
            }
            Self::Other => {
                "Restart Claude. If that doesn't help, connect it again: in Beadpoint, choose \
                 Make with Claude."
            }
        }
    }
}

/// Note the version of the app that the user has. Its file keeps the time of the update.
pub fn note_app(data_dir: &Path) -> std::io::Result<()> {
    if app(data_dir).as_deref() == Some(VERSION) {
        return Ok(());
    }
    std::fs::write(app_file(data_dir), VERSION)
}

/// The version of the app that was opened last.
pub fn app(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(app_file(data_dir)).ok()
}

pub fn app_file(data_dir: &Path) -> PathBuf {
    data_dir.join(APP_FILE)
}

/// The three numbers of a version.
pub fn parse(version: &str) -> Option<[u64; 3]> {
    let numbers: Option<Vec<u64>> = version.split('.').map(|n| n.parse().ok()).collect();
    numbers?.try_into().ok()
}

/// Whether `a` is newer than `b`. Something that isn't a version is older than all.
pub fn is_newer(a: &str, b: &str) -> bool {
    parse(a) > parse(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("0.9.0", "0.9.0"));
        assert!(is_newer("0.0.1", ""));
        for odd in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.3/../x"] {
            assert_eq!(parse(odd), None, "{odd}");
        }
        assert!(parse(VERSION).is_some());
    }

    #[test]
    fn the_app_notes_its_version_once() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(app(tmp.path()), None);
        std::fs::write(app_file(tmp.path()), "0.0.1").unwrap();
        note_app(tmp.path()).unwrap();
        assert_eq!(app(tmp.path()).as_deref(), Some(VERSION));
        let time = || app_file(tmp.path()).metadata().unwrap().modified().unwrap();
        let before = time();
        note_app(tmp.path()).unwrap();
        assert_eq!(time(), before);
    }
}
