//! Writing packages as native Windows cursor files.

use crate::{Cursor, Package, Result, Role, ani, cur};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Encode for Windows, returning the matching file extension.
pub fn encode_native(cursor: &Cursor) -> Result<(&'static str, Vec<u8>)> {
    Ok(if cursor.is_animated() {
        ("ani", ani::encode(cursor)?)
    } else {
        ("cur", cur::encode(cursor)?)
    })
}

/// Write every cursor into `dir`, with all common sizes filled in.
pub fn write_cursors(package: &Package, dir: &Path) -> Result<BTreeMap<Role, PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut out = BTreeMap::new();
    for (role, cursor) in &package.cursors {
        let (ext, data) = encode_native(&cursor.with_standard_sizes())?;
        let path = dir.join(format!("{}.{ext}", role.key()));
        std::fs::write(&path, data)?;
        out.insert(*role, path);
    }
    Ok(out)
}

/// Write a folder that anyone can install without this app: right-click
/// `install.inf`, then Install. Returns the new folder.
pub fn export_folder(package: &Package, parent: &Path) -> Result<PathBuf> {
    let name = inf_safe(&package.name);
    let dir = (1..)
        .map(|i| {
            parent.join(if i == 1 {
                name.clone()
            } else {
                format!("{name} ({i})")
            })
        })
        .find(|p| !p.exists())
        .expect("some name is free");
    let files = write_cursors(package, &dir)?;
    std::fs::write(dir.join("install.inf"), inf(&name, &files))?;
    Ok(dir)
}

/// Package names come from other people, so keep INF syntax and odd characters out
/// of file names made from them.
pub(crate) fn inf_safe(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || " -_".contains(*c))
        .take(60)
        .collect();
    let kept = kept.trim();
    if kept.is_empty() || crate::library::is_reserved(kept) {
        format!("Cursors {kept}").trim().to_owned()
    } else {
        kept.to_owned()
    }
}

fn inf(name: &str, files: &BTreeMap<Role, PathBuf>) -> String {
    let file = |role: &Role| {
        files.get(role).map(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
    };
    let scheme: Vec<String> = Role::ALL
        .iter()
        .map(|r| file(r).map_or(String::new(), |f| format!("%10%\\Cursors\\{name}\\{f}")))
        .collect();
    let names: Vec<String> = Role::ALL.iter().filter_map(file).collect();
    [
        "[Version]",
        "signature=\"$CHICAGO$\"",
        "",
        "[DefaultInstall]",
        "CopyFiles=Scheme.Cur",
        "AddReg=Scheme.Reg",
        "",
        "[DestinationDirs]",
        &format!("Scheme.Cur=10,\"Cursors\\{name}\""),
        "",
        "[Scheme.Reg]",
        &format!(
            "HKCU,\"Control Panel\\Cursors\\Schemes\",\"{name}\",0x20000,\"{}\"",
            scheme.join(",")
        ),
        "",
        "[Scheme.Cur]",
        &names.join("\r\n"),
        "",
    ]
    .join("\r\n")
}
