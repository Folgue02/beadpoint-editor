use crate::{AtLogin, Error, Result};
use cursor_core::{Package, Role, import, windows_pack};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_SETCURSORS, SPIF_UPDATEINIFILE, SystemParametersInfoW,
};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

const LIVE_KEY: &str = r"Control Panel\Cursors";
const SCHEME_SOURCE: &str = "Scheme Source";

/// Where Windows Settings keeps the position of its own pointer size slider.
const LIVE_ACCESSIBILITY_KEY: &str = r"Software\Microsoft\Accessibility";
const SLIDER: &str = "CursorSize";
/// The pointer's size in pixels, before display scaling.
const BASE_SIZE: &str = "CursorBaseSize";
/// Changes the pointer's size at once, as Settings does. Microsoft doesn't document it.
const SPI_SET_CURSOR_SIZE: u32 = 0x2029;

const TEST_KEY: &str = r"Software\BeadpointTest";

/// The registry values we change, exactly as they were. `None` means absent.
#[derive(Serialize, Deserialize)]
struct Backup {
    values: Vec<(String, Option<SavedValue>)>,
}

#[derive(Serialize, Deserialize)]
struct SavedValue {
    kind: u32,
    bytes: Vec<u8>,
}

pub struct Desktop {
    key: String,
    accessibility_key: String,
    data_dir: PathBuf,
    /// Tests use a scratch key and must not make Windows reload cursors.
    live: bool,
}

/// Role values, the scheme name (the key's default value) and its source.
fn touched_values() -> impl Iterator<Item = &'static str> {
    Role::ALL
        .into_iter()
        .map(Role::registry_name)
        .chain(["", SCHEME_SOURCE])
}

impl Desktop {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            key: LIVE_KEY.into(),
            accessibility_key: LIVE_ACCESSIBILITY_KEY.into(),
            data_dir,
            live: true,
        }
    }

    /// For tests: works on a throwaway registry key, removed when this is dropped, and
    /// never touches the real cursors. `name` must be unique within the test program.
    pub fn pretend(data_dir: PathBuf, name: &str) -> Self {
        let key = format!(r"{TEST_KEY}\{}-{name}", std::process::id());
        Self {
            accessibility_key: format!(r"{key}\Accessibility"),
            key,
            data_dir,
            live: false,
        }
    }

    /// The pointer's size, from 1 (normal) to 15, as in Windows Settings. `None` if this
    /// system has no such setting.
    pub fn pointer_size(&self) -> Option<u32> {
        let pixels = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(&self.key)
            .and_then(|key| key.get_value::<u32, _>(BASE_SIZE))
            .unwrap_or(32);
        Some((pixels.saturating_sub(32) + 8) / 16 + 1).map(|s| s.min(crate::MAX_POINTER_SIZE))
    }

    /// Change the pointer's size, whichever cursors are in use.
    pub fn set_pointer_size(&self, size: u32) -> Result<()> {
        let size = size.clamp(1, crate::MAX_POINTER_SIZE);
        let pixels = crate::pointer_pixels(size);
        let key = self.open()?;
        let old = key.get_value::<u32, _>(BASE_SIZE).ok();
        key.set_value(BASE_SIZE, &pixels)?;
        if let Err(e) = self.resize_now(pixels).and_then(|()| self.refresh()) {
            // Don't let the size change by surprise at the next sign-in.
            let _ = match old {
                Some(old) => key.set_value(BASE_SIZE, &old),
                None => key.delete_value(BASE_SIZE),
            };
            return Err(e);
        }
        let (slider, _) =
            RegKey::predef(HKEY_CURRENT_USER).create_subkey(&self.accessibility_key)?;
        Ok(slider.set_value(SLIDER, &size)?)
    }

    /// The pointer's size in pixels, on a display without scaling.
    pub fn pixel_size(&self) -> Option<u32> {
        self.pointer_size().map(crate::pointer_pixels)
    }
    /// Change the pointer's size to the nearest that Windows has.
    pub fn set_pixel_size(&self, pixels: u32) -> Result<()> {
        self.set_pointer_size((pixels.saturating_sub(16) + 8) / 16)
    }

    fn resize_now(&self, pixels: u32) -> Result<()> {
        if !self.live {
            return Ok(());
        }
        let value = pixels as usize as *mut std::ffi::c_void;
        // SAFETY: the size is passed by value, in place of the pointer.
        let ok =
            unsafe { SystemParametersInfoW(SPI_SET_CURSOR_SIZE, 0, value, SPIF_UPDATEINIFILE) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }

    fn open(&self) -> Result<RegKey> {
        let access = KEY_READ | KEY_WRITE;
        Ok(RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(&self.key, access)?
            .0)
    }
    fn backup_path(&self) -> PathBuf {
        self.data_dir.join("original-cursors.json")
    }
    fn applied_dir(&self) -> PathBuf {
        self.data_dir.join("applied")
    }

    pub fn at_login(&self) -> AtLogin {
        AtLogin::NotNeeded
    }
    /// Does nothing: it isn't needed here.
    pub fn set_at_login(&self, _on: bool) -> Result<()> {
        Ok(())
    }
    /// Does nothing: other programs don't change the cursors here.
    pub fn set_now(&self) -> Result<()> {
        Ok(())
    }
    pub fn can_restore(&self) -> bool {
        self.backup_path().exists()
    }

    /// Make `package` the desktop's cursors. Roles it lacks keep the user's own.
    pub fn apply(&self, package: &Package) -> Result<()> {
        if package.cursors.is_empty() {
            return Err(Error::Other(
                "This package has no cursors to apply yet".into(),
            ));
        }
        let key = self.open()?;
        // Keep the first backup while our cursors are active. If the user has since
        // picked others in Windows settings, those are the originals now.
        if !self.can_restore() || !self.is_ours(&key) {
            self.save_backup(&key)?;
        }
        let backup = self.load_backup()?;

        // A new folder each time: Windows may still have the old files open.
        let applied = self.applied_dir();
        let dir = (1..)
            .map(|i| applied.join(i.to_string()))
            .find(|p| !p.exists())
            .unwrap();
        let files = windows_pack::write_cursors(package, &dir)?;

        let write = || -> Result<()> {
            write_values(&key, &backup)?;
            for (role, path) in &files {
                key.set_value(role.registry_name(), &path.as_os_str())?;
            }
            key.set_value("", &package.name)?;
            key.set_value(SCHEME_SOURCE, &1u32)?;
            self.refresh()
        };
        if let Err(e) = write() {
            // Don't leave a half-applied set behind.
            let _ = write_values(&key, &backup);
            let _ = self.refresh();
            return Err(e);
        }
        self.remove_applied_except(Some(&dir));
        Ok(())
    }

    /// Put back exactly what was there before the first apply.
    pub fn restore(&self) -> Result<()> {
        let key = self.open()?;
        write_values(&key, &self.load_backup()?)?;
        self.refresh()?;
        std::fs::remove_file(self.backup_path())?;
        self.remove_applied_except(None);
        Ok(())
    }

    /// Whether the desktop is using cursors this app applied.
    pub fn is_applied(&self) -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(&self.key)
            .is_ok_and(|key| self.is_ours(&key))
    }

    /// The cursors in use now, as an editable package.
    pub fn current(&self) -> Result<Package> {
        let key = self.open()?;
        read_cursors("My current cursors", |r| {
            key.get_value(r.registry_name()).ok()
        })
    }

    /// The user's own cursors, whether or not a package is applied over them.
    pub fn originals(&self) -> Result<Package> {
        if !self.can_restore() || !self.is_applied() {
            return self.current();
        }
        let saved = self.load_backup()?.values;
        read_cursors("My original cursors", |r| {
            let (_, value) = saved.iter().find(|(n, _)| n == r.registry_name())?;
            // Registry text is UTF-16 with a closing zero.
            let bytes = &value.as_ref()?.bytes;
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            Some(
                String::from_utf16_lossy(&units)
                    .trim_end_matches('\0')
                    .to_owned(),
            )
        })
    }

    /// Something the user should know after applying, if anything.
    pub fn note(&self) -> Option<String> {
        None
    }

    fn is_ours(&self, key: &RegKey) -> bool {
        let applied = self.applied_dir();
        Role::ALL.iter().any(|r| {
            key.get_value::<String, _>(r.registry_name())
                .is_ok_and(|p| Path::new(&p).starts_with(&applied))
        })
    }

    fn save_backup(&self, key: &RegKey) -> Result<()> {
        let mut values = Vec::new();
        for name in touched_values() {
            let saved = match key.get_raw_value(name) {
                Ok(v) => Some(SavedValue {
                    kind: v.vtype as u32,
                    bytes: v.bytes.to_vec(),
                }),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            values.push((name.to_owned(), saved));
        }
        std::fs::create_dir_all(&self.data_dir)?;
        let temp = self.backup_path().with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&Backup { values })?)?;
        Ok(std::fs::rename(temp, self.backup_path())?)
    }

    fn load_backup(&self) -> Result<Backup> {
        Ok(serde_json::from_slice(&std::fs::read(self.backup_path())?)?)
    }

    fn remove_applied_except(&self, keep: Option<&Path>) {
        let Ok(items) = std::fs::read_dir(self.applied_dir()) else {
            return;
        };
        for path in items
            .flatten()
            .map(|i| i.path())
            .filter(|p| Some(p.as_path()) != keep)
        {
            // Best effort: a leftover folder is harmless.
            let _ = std::fs::remove_dir_all(path);
        }
    }

    fn refresh(&self) -> Result<()> {
        if !self.live {
            return Ok(());
        }
        // SAFETY: SPI_SETCURSORS takes no parameters; it re-reads the registry.
        let ok = unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, std::ptr::null_mut(), 0) };
        if ok == 0 {
            Err(std::io::Error::last_os_error().into())
        } else {
            Ok(())
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if !self.live {
            let root = RegKey::predef(HKEY_CURRENT_USER);
            let _ = root.delete_subkey_all(&self.key);
            // Only succeeds once no other test is using it.
            let _ = root.delete_subkey(TEST_KEY);
        }
    }
}

fn read_cursors(name: &str, path_of: impl Fn(Role) -> Option<String>) -> Result<Package> {
    let mut package = Package::named(name);
    for role in Role::ALL {
        let Some(path) = path_of(role) else { continue };
        if let Ok(cursor) = import::cursor_from_file(Path::new(&expand_env(&path))) {
            package.cursors.insert(role, cursor);
        }
    }
    if package.cursors.is_empty() {
        return Err(Error::Other(
            "Windows is using its built-in cursors, which aren't files that can be copied".into(),
        ));
    }
    Ok(package)
}

fn write_values(key: &RegKey, backup: &Backup) -> Result<()> {
    for (name, saved) in &backup.values {
        match saved {
            Some(v) => {
                let vtype = match v.kind {
                    1 => REG_SZ,
                    2 => REG_EXPAND_SZ,
                    3 => REG_BINARY,
                    4 => REG_DWORD,
                    k => return Err(Error::Other(format!("Unexpected registry type {k}"))),
                };
                key.set_raw_value(
                    name,
                    &RegValue {
                        vtype,
                        bytes: v.bytes.as_slice().into(),
                    },
                )?;
            }
            None => match key.delete_value(name) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            },
        }
    }
    Ok(())
}

/// Expand `%NAME%` parts, as cursor paths often start with `%SystemRoot%`.
fn expand_env(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after.split_once('%') {
            Some((name, tail)) if std::env::var(name).is_ok() => {
                out.push_str(&std::env::var(name).unwrap());
                rest = tail;
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use cursor_core::Cursor;
    use winreg::types::ToRegValue;

    /// A desktop backed by a throwaway key; the real cursor key is never opened.
    struct Scratch {
        desktop: Desktop,
        _tmp: tempfile::TempDir,
    }
    impl Scratch {
        fn new(name: &str) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let desktop = Desktop::pretend(tmp.path().into(), name);
            Self { desktop, _tmp: tmp }
        }
        fn state(&self) -> Vec<Option<(u32, Vec<u8>)>> {
            let key = self.desktop.open().unwrap();
            touched_values()
                .map(|n| {
                    key.get_raw_value(n)
                        .ok()
                        .map(|v| (v.vtype as u32, v.bytes.to_vec()))
                })
                .collect()
        }
    }

    fn expandable(s: &str) -> RegValue<'static> {
        let bytes = s.to_reg_value().bytes.into_owned();
        RegValue {
            vtype: REG_EXPAND_SZ,
            bytes: bytes.into(),
        }
    }
    fn arrow_only() -> Package {
        let mut p = Package::named("Test");
        p.cursors.insert(Role::Arrow, Cursor::blank(32));
        p
    }

    #[test]
    fn apply_then_restore_is_exact() {
        let s = Scratch::new("exact");
        let key = s.desktop.open().unwrap();
        key.set_raw_value("Arrow", &expandable(r"%SystemRoot%\cursors\aero_arrow.cur"))
            .unwrap();
        key.set_raw_value("Hand", &expandable(r"C:\mine\link.cur"))
            .unwrap();
        key.set_value("", &"Windows Aero").unwrap();
        key.set_value(SCHEME_SOURCE, &2u32).unwrap();
        key.set_value("CursorBaseSize", &48u32).unwrap();
        let before = s.state();

        s.desktop.apply(&arrow_only()).unwrap();
        let arrow: String = key.get_value("Arrow").unwrap();
        assert!(Path::new(&arrow).exists());
        // Roles the package lacks keep the user's own cursor.
        assert_eq!(
            key.get_value::<String, _>("Hand").unwrap(),
            r"C:\mine\link.cur"
        );

        // A second apply must not mistake our cursors for the originals.
        s.desktop.apply(&arrow_only()).unwrap();
        s.desktop.restore().unwrap();
        assert_eq!(s.state(), before);
        assert_eq!(key.get_value::<u32, _>("CursorBaseSize").unwrap(), 48);
        assert!(!s.desktop.can_restore());
        assert!(!Path::new(&arrow).exists());
    }

    #[test]
    fn pointer_size_matches_the_slider_in_settings() {
        let s = Scratch::new("size");
        assert_eq!(s.desktop.pointer_size(), Some(1));
        let key = s.desktop.open().unwrap();
        for (size, pixels) in [(3, 64), (15, 256), (99, 256), (0, 32)] {
            s.desktop.set_pointer_size(size).unwrap();
            assert_eq!(key.get_value::<u32, _>(BASE_SIZE).unwrap(), pixels);
            let slider = key.open_subkey("Accessibility").unwrap();
            let slider: u32 = slider.get_value(SLIDER).unwrap();
            assert_eq!(s.desktop.pointer_size(), Some(slider));
            assert_eq!(slider, size.clamp(1, 15));
        }
        // Set to something in between, or too small, by another program.
        for (pixels, size) in [(50, 2), (16, 1), (900, 15)] {
            key.set_value(BASE_SIZE, &(pixels as u32)).unwrap();
            assert_eq!(s.desktop.pointer_size(), Some(size));
        }
    }

    #[test]
    fn originals_stay_readable_while_applied() {
        let s = Scratch::new("originals");
        let key = s.desktop.open().unwrap();
        let arrow = expandable(r"%SystemRoot%\cursors\aero_arrow.cur");
        key.set_raw_value("Arrow", &arrow).unwrap();
        let before = s.desktop.originals().unwrap();
        assert!(!s.desktop.is_applied());

        s.desktop.apply(&arrow_only()).unwrap();
        assert!(s.desktop.is_applied());
        assert_eq!(s.desktop.originals().unwrap().cursors, before.cursors);
        s.desktop.restore().unwrap();
        assert!(!s.desktop.is_applied());
    }

    #[test]
    fn switching_packages_does_not_leak_roles() {
        let s = Scratch::new("switch");
        let mut both = arrow_only();
        both.cursors.insert(Role::Link, Cursor::blank(32));
        s.desktop.apply(&both).unwrap();
        s.desktop.apply(&arrow_only()).unwrap();
        assert!(s.desktop.open().unwrap().get_raw_value("Hand").is_err());
    }

    #[test]
    fn cursors_chosen_elsewhere_become_the_originals() {
        let s = Scratch::new("elsewhere");
        s.desktop.apply(&arrow_only()).unwrap();
        let key = s.desktop.open().unwrap();
        key.set_value("Arrow", &r"C:\new\choice.cur").unwrap();
        s.desktop.apply(&arrow_only()).unwrap();
        s.desktop.restore().unwrap();
        assert_eq!(
            key.get_value::<String, _>("Arrow").unwrap(),
            r"C:\new\choice.cur"
        );
    }

    #[test]
    fn reads_current_cursors_through_variables() {
        let s = Scratch::new("current");
        let key = s.desktop.open().unwrap();
        key.set_raw_value("Arrow", &expandable(r"%SystemRoot%\cursors\aero_arrow.cur"))
            .unwrap();
        assert_eq!(s.desktop.current().unwrap().cursors.len(), 1);
        assert_eq!(expand_env("100% %NOPE_X% a"), "100% %NOPE_X% a");
    }

    /// Our files must be valid to Windows, not just to our own decoder. Loading
    /// a cursor only creates a handle in this process; nothing on screen changes.
    #[test]
    fn windows_accepts_our_files() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DestroyCursor, IMAGE_CURSOR, LR_LOADFROMFILE, LoadImageW,
        };
        let tmp = tempfile::tempdir().unwrap();
        let standard = &[32, 48, 64, 96, 128][..];
        let with_256 = &[32, 48, 64, 96, 128, 256];
        let sets = [
            standard,
            with_256,
            &[32],
            &[256],
            &[200],
            &[255],
            &[178],
            &[180],
            &[128, 180],
            &[126, 128],
            &[120, 128],
            &[48, 64, 96, 128],
            &[64, 96, 128, 256],
            &[16, 24, 100, 140],
            &[16, 24, 32, 40, 48, 56, 64, 72, 80, 88],
        ];
        for sizes in sets {
            // Opaque noise doesn't compress, so it is the worst case.
            let mut c = Cursor::blank(sizes[0]);
            let mut seed = 1u32;
            for i in 0..sizes[0] * sizes[0] {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let [_, r, g, b] = seed.to_le_bytes();
                let (x, y) = ((i % sizes[0]) as i32, (i / sizes[0]) as i32);
                c.frame_mut(sizes[0], 0).unwrap().set(x, y, [r, g, b, 255]);
            }
            sizes.iter().for_each(|s| c.add_size(*s));
            for frames in 1..=2 {
                let (ext, bytes) = windows_pack::encode_native(&c).unwrap();
                let path = tmp.path().join(format!("test.{ext}"));
                std::fs::write(&path, bytes).unwrap();
                let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                for size in [32, 48, 96, 128] {
                    let null = std::ptr::null_mut();
                    // SAFETY: `wide` is null-terminated and outlives the call.
                    let handle = unsafe {
                        LoadImageW(
                            null,
                            wide.as_ptr(),
                            IMAGE_CURSOR,
                            size,
                            size,
                            LR_LOADFROMFILE,
                        )
                    };
                    assert!(
                        !handle.is_null(),
                        "{sizes:?} as .{ext} at {size}, {frames} frames"
                    );
                    // SAFETY: the handle was just created here and isn't used again.
                    unsafe { DestroyCursor(handle) };
                }
                c.duplicate_frame(0);
            }
        }
    }
}
