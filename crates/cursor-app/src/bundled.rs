//! The packages that come with the app.
//!
//! Drawn by `cargo run --release --example packages -- assets/packages`.

use cursor_core::library::{self, fingerprint};
use cursor_core::{Library, Result};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

macro_rules! bundled {
    ($($name:literal),* $(,)?) => {
        &[$((
            $name,
            include_bytes!(concat!("../../../assets/packages/", $name, ".cursorpack")),
        )),*]
    };
}

pub const PACKAGES: &[(&str, &[u8])] = bundled![
    "amber",
    "classic",
    "glass",
    "hourglass",
    "neon",
    "orchard",
    "paws",
    "ruby",
    "workstation",
];

/// What was given out before fingerprints were noted down.
const FIRST_EDITION: &[(&str, u64)] = &[
    ("amber", 0x428712ca0b9ae9e9),
    ("classic", 0xda8dddf6fd83ff41),
    ("glass", 0x126401f798ad99cb),
    ("hourglass", 0x13357cfe75e085ea),
    ("neon", 0x3989fda6bd67e0c6),
    ("orchard", 0x43cf0932bf73860f),
    ("paws", 0x0f68c3377da0f511),
    ("ruby", 0xf61509bfda7f8a05),
    ("workstation", 0x6aace44a4f74fb4e),
    ("classic", 0x715b29928e6c91f0),
];

/// Put the packages in the library and keep them up to date. `given_file` lists what was
/// added before, so one that the user deleted stays gone, and one that they changed is
/// left alone.
pub fn update(library: &Library, given_file: &Path) -> Result<()> {
    let mut given: BTreeMap<String, Option<u64>> = match std::fs::read_to_string(given_file) {
        Ok(text) => text.lines().map(parse).collect(),
        Err(e) if e.kind() == ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e.into()),
    };
    for (name, bytes) in PACKAGES {
        let new = fingerprint(bytes);
        let before = given.get(*name).copied();
        if before == Some(Some(new)) {
            continue;
        }
        let path = library.path_of(name);
        let there = match std::fs::read(&path) {
            Ok(file) => Some(fingerprint(&file)),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let write = match (before, there) {
            (None, there) => there.is_none(),
            (Some(_), None) => false,
            (Some(Some(ours)), Some(there)) => ours == there,
            (Some(None), Some(there)) => FIRST_EDITION.contains(&(*name, there)),
        };
        if write {
            library::write_whole(&path, bytes)?;
        }
        given.insert((*name).into(), Some(new));
        let lines = given.iter().map(|(name, print)| match print {
            Some(print) => format!("{name} {print:016x}\n"),
            None => format!("{name}\n"),
        });
        std::fs::write(given_file, lines.collect::<String>())?;
    }
    Ok(())
}

/// Fingerprints of the packages that came with the app, now and as `given_file` lists them.
pub fn given(given_file: &Path) -> Vec<u64> {
    let text = std::fs::read_to_string(given_file).unwrap_or_default();
    let listed = text.lines().filter_map(|l| parse(l).1);
    let first = FIRST_EDITION.iter().map(|p| p.1);
    let now = PACKAGES.iter().map(|p| fingerprint(p.1));
    listed.chain(first).chain(now).collect()
}

fn parse(line: &str) -> (String, Option<u64>) {
    match line.split_once(' ') {
        Some((name, print)) => (name.into(), u64::from_str_radix(print, 16).ok()),
        None => (line.into(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_only_what_the_user_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let library = Library::open(tmp.path().join("library")).unwrap();
        let given = tmp.path().join("given");
        let old = b"an older edition";
        let put = |name: &str, bytes: &[u8]| std::fs::write(library.path_of(name), bytes).unwrap();
        // Amber is as we gave it, classic was edited, glass was deleted, and hourglass is
        // from before fingerprints and unknown. The rest are new.
        put("amber", old);
        put("classic", b"edited");
        put("hourglass", b"edited too");
        let print = fingerprint(old);
        let text =
            format!("amber {print:016x}\nclassic {print:016x}\nglass {print:016x}\nhourglass\n");
        std::fs::write(&given, text).unwrap();

        // The second time, nothing changes.
        for _ in 0..2 {
            update(&library, &given).unwrap();
            let read = |name: &str| std::fs::read(library.path_of(name)).ok();
            let shipped = |name: &str| PACKAGES.iter().find(|p| p.0 == name).unwrap().1.to_vec();
            assert_eq!(read("amber"), Some(shipped("amber")));
            assert_eq!(read("classic"), Some(b"edited".to_vec()));
            assert_eq!(read("glass"), None);
            assert_eq!(read("hourglass"), Some(b"edited too".to_vec()));
            assert_eq!(read("paws"), Some(shipped("paws")));
        }
    }
}
