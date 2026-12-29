//! What Claude is doing, as its helper notes it down and the app shows it.

use crate::{Result, library};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "claude-activity.json";
const OPEN_FILE: &str = "open-package";
/// Most steps kept.
const MAX_STEPS: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Looked,
    Changed,
    /// An iteration is ready for the user.
    Finished,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Seconds since 1970.
    pub when: u64,
    pub kind: Kind,
    /// The package's file name without extension. Empty if it is about none.
    pub package: String,
    pub text: String,
    /// Of the helper that wrote it. Empty if that was before 0.9.0.
    #[serde(default)]
    pub version: String,
}

pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |t| t.as_secs())
}

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

/// Note which package the user has in front of them, so that Claude knows what they mean
/// by "this package". It is given by file name without extension.
pub fn note_open(data_dir: &Path, package: &str) -> Result<()> {
    Ok(std::fs::write(data_dir.join(OPEN_FILE), package)?)
}

pub fn last_open(data_dir: &Path) -> Option<String> {
    std::fs::read_to_string(data_dir.join(OPEN_FILE)).ok()
}

/// Oldest first.
pub fn read(data_dir: &Path) -> Vec<Step> {
    let bytes = std::fs::read(file(data_dir)).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn add(data_dir: &Path, kind: Kind, package: &str, text: &str) -> Result<()> {
    let mut steps = read(data_dir);
    steps.push(Step {
        when: now(),
        kind,
        package: package.into(),
        text: text.into(),
        version: env!("CARGO_PKG_VERSION").into(),
    });
    let extra = steps.len().saturating_sub(MAX_STEPS);
    steps.drain(..extra);
    library::write_whole(&file(data_dir), &serde_json::to_vec(&steps)?)
}
