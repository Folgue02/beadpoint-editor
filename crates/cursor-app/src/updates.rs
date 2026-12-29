//! Finding out whether there is a newer version. Nothing is downloaded or installed.

use crate::claude::quiet;
use cursor_core::{activity, library};
use cursor_platform::{VERSION, versions};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Drafts and trial versions aren't in it.
const LATEST: &str = "https://api.github.com/repos/Folgue02/beadpoint-editor/releases/latest";
const PAGE: &str = "https://github.com/Folgue02/beadpoint-editor/releases/tag/v";
const DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    off: bool,
    /// Seconds since 1970.
    checked: u64,
    latest: String,
    /// The user has seen this one and wants to hear no more of it.
    hidden: String,
}

pub struct Updates {
    /// Whether it may use the network. Only the real app does, never a test.
    pub live: bool,
    file: PathBuf,
    saved: Saved,
    asking: Option<Receiver<Option<String>>>,
}

impl Updates {
    pub fn new(file: PathBuf) -> Self {
        let bytes = std::fs::read(&file).unwrap_or_default();
        Self {
            live: false,
            saved: serde_json::from_slice(&bytes).unwrap_or_default(),
            file,
            asking: None,
        }
    }

    pub fn is_on(&self) -> bool {
        !self.saved.off
    }
    pub fn set_on(&mut self, on: bool) -> cursor_core::Result<()> {
        self.saved.off = !on;
        self.save()
    }

    /// A newer version that the user hasn't put aside.
    pub fn available(&self) -> Option<&str> {
        let latest = &self.saved.latest;
        let news = versions::is_newer(latest, VERSION) && *latest != self.saved.hidden;
        (self.is_on() && news).then_some(latest)
    }
    pub fn hide(&mut self) -> cursor_core::Result<()> {
        self.saved.hidden = self.saved.latest.clone();
        self.save()
    }

    fn save(&self) -> cursor_core::Result<()> {
        library::write_whole(&self.file, &serde_json::to_vec(&self.saved)?)
    }

    fn is_due(&self, now: u64) -> bool {
        // A time in the future comes from a clock that was wrong.
        let recent = self.saved.checked <= now && now - self.saved.checked < DAY;
        self.is_on() && !recent
    }

    /// Ask once a day, and take in the answer.
    pub fn tick(&mut self) {
        let answer = self.asking.as_ref().map(Receiver::try_recv);
        match answer {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(Some(tag))) => self.heard(&tag),
            // Without a network, tomorrow will do.
            Some(_) => {}
            None => {
                let now = activity::now();
                if self.live && self.is_due(now) {
                    self.saved.checked = now;
                    // If it can't be saved, it only asks again sooner.
                    let _ = self.save();
                    let (tell, answer) = channel();
                    std::thread::spawn(move || tell.send(ask()));
                    self.asking = Some(answer);
                }
                return;
            }
        }
        self.asking = None;
    }

    /// Take in the newest version's tag, such as v1.2.3.
    pub fn heard(&mut self, tag: &str) {
        let version = tag.strip_prefix('v').unwrap_or(tag);
        // It becomes part of an address, so take nothing else.
        if versions::parse(version).is_some() {
            self.saved.latest = version.into();
            let _ = self.save();
        }
    }
}

pub fn page(version: &str) -> String {
    format!("{PAGE}{version}")
}

/// Every system we run on comes with curl, which knows its certificates and proxies.
fn ask() -> Option<String> {
    let mut curl = quiet("curl".as_ref());
    curl.args(["-fsSL", "--proto", "=https", "--max-time", "20"]);
    curl.args([
        "-A",
        "Beadpoint",
        "-H",
        "Accept: application/vnd.github+json",
    ]);
    let out = curl.arg(LATEST).output().ok()?;
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    Some(answer["tag_name"].as_str()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_of_a_newer_version_until_it_is_put_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let open = || Updates::new(tmp.path().join("updates.json"));
        let mut u = open();
        assert!(u.is_on() && u.available().is_none());
        for tag in [
            "v0.0.1",
            &format!("v{VERSION}"),
            "v99.0.0/../../evil",
            "beta",
        ] {
            u.heard(tag);
            assert_eq!(u.available(), None, "{tag}");
        }
        u.heard("v99.0.0");
        assert_eq!(open().available(), Some("99.0.0"));
        u.set_on(false).unwrap();
        assert_eq!(open().available(), None);
        u.set_on(true).unwrap();
        u.hide().unwrap();
        assert_eq!(open().available(), None);
        u.heard("v99.0.1");
        assert_eq!(open().available(), Some("99.0.1"));
    }

    #[test]
    fn asks_once_a_day() {
        let tmp = tempfile::tempdir().unwrap();
        let mut u = Updates::new(tmp.path().join("updates.json"));
        assert!(u.is_due(DAY * 100));
        u.saved.checked = DAY * 100;
        assert!(!u.is_due(DAY * 100 + 5) && u.is_due(DAY * 101) && u.is_due(DAY * 99));
        u.set_on(false).unwrap();
        assert!(!u.is_due(DAY * 200));
        // Not live, so it never asks here.
        u.set_on(true).unwrap();
        u.tick();
        assert!(u.asking.is_none());
    }
}
