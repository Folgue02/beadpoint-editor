//! macOS: cursors are registered by name with the window server, which is what draws the
//! pointer. Apple has no public way to do that, so these are private functions. They are
//! looked up when needed, as an update of macOS may remove them.
//!
//! The window server forgets everything when the user logs out. A helper, which is this
//! program again, starts at login and applies the package once more.

use crate::mac_images::{self, Native, POINTS, Strip};
use crate::{AtLogin, Error, Result};
use cursor_core::{Package, Role, import, library};
use serde::{Deserialize, Serialize};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// The option that starts the helper.
pub const KEEP: &str = "--keep-cursors";
const LABEL: &str = "beadpoint.keep-cursors";
/// The user's own cursors are kept under their name with this in front. That lasts for as
/// long as our cursors do: both are gone after logging out.
const OWN: &str = "beadpoint.own.";
const ARROW: &CStr = c"com.apple.coregraphics.Arrow";
/// These have to be put back one by one. macOS reloads all the others by itself.
const CORE: [&CStr; 11] = [
    ARROW,
    c"com.apple.coregraphics.ArrowS",
    c"com.apple.coregraphics.ArrowCtx",
    c"com.apple.coregraphics.IBeam",
    c"com.apple.coregraphics.IBeamS",
    c"com.apple.coregraphics.IBeamXOR",
    c"com.apple.coregraphics.Alias",
    c"com.apple.coregraphics.Copy",
    c"com.apple.coregraphics.Move",
    c"com.apple.coregraphics.Wait",
    c"com.apple.coregraphics.Empty",
];
/// How many numbered cursors there are, `com.apple.cursor.<number>`.
const NUMBERED: isize = 45;

// ---- the system's functions ----

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Pair {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    origin: Pair,
    size: Pair,
}
type Ref = *const c_void;
type Connection = c_int;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    static kCFRunLoopDefaultMode: Ref;
    fn CFRelease(it: Ref);
    fn CFRetain(it: Ref) -> Ref;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
    fn CFArrayCreate(allocator: Ref, items: *const Ref, count: isize, calls: Ref) -> Ref;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFRunLoopRunInMode(mode: Ref, seconds: f64, once: u8) -> i32;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGDataProviderCreateWithCFData(data: Ref) -> Ref;
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: Ref,
        info: u32,
        provider: Ref,
        decode: *const f64,
        interpolate: bool,
        intent: i32,
    ) -> Ref;
    fn CGImageGetWidth(image: Ref) -> usize;
    fn CGImageGetHeight(image: Ref) -> usize;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: Ref,
        info: u32,
    ) -> Ref;
    fn CGContextDrawImage(context: Ref, at: Rect, image: Ref);
    fn CGDisplayRegisterReconfigurationCallback(
        call: extern "C" fn(u32, u32, *mut c_void),
        info: *mut c_void,
    ) -> i32;
}
unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn getuid() -> u32;
}
/// Look in every library that is loaded.
const ANYWHERE: *mut c_void = -2isize as *mut c_void;
/// RGBA bytes, with the colours multiplied by the opacity.
const PREMULTIPLIED: u32 = 1;

/// Something of the system's that is ours to release.
struct Owned(Ref);
impl Owned {
    fn new(it: Ref) -> Option<Self> {
        (!it.is_null()).then_some(Self(it))
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: never null, and owned by us.
        unsafe { CFRelease(self.0) }
    }
}

type Register = unsafe extern "C" fn(
    Connection,
    *const c_char,
    bool, // for every program
    bool, // now
    Pair, // size
    Pair, // hotspot
    usize,
    f64,
    Ref,
    *mut c_int,
) -> c_int;
type Copy = unsafe extern "C" fn(
    Connection,
    *const c_char,
    *mut Pair,
    *mut Pair,
    *mut usize,
    *mut f64,
    *mut Ref,
) -> c_int;
type CopyNumbered = unsafe extern "C" fn(
    Connection,
    isize,
    *mut Ref,
    *mut Pair,
    *mut Pair,
    *mut usize,
    *mut f64,
) -> c_int;

struct Api {
    connection: Connection,
    register: Register,
    copy: Copy,
    copy_numbered: CopyNumbered,
    data_size: unsafe extern "C" fn(Connection, *const c_char, *mut usize) -> c_int,
    remove: unsafe extern "C" fn(Connection, *const c_char, bool) -> c_int,
    reload_numbered: unsafe extern "C" fn(Connection) -> c_int,
    set_numbered: unsafe extern "C" fn(Connection, isize) -> c_int,
    get_scale: unsafe extern "C" fn(Connection, *mut c_void) -> c_int,
    set_scale: *mut c_void,
}
// SAFETY: these are addresses of functions, which don't change.
unsafe impl Send for Api {}
// SAFETY: as above; the window server takes calls one at a time.
unsafe impl Sync for Api {}

/// A cursor as the system hands it out, with its images untouched.
struct Registered {
    size: Pair,
    hotspot: Pair,
    frames: usize,
    seconds: f64,
    images: Owned,
}

impl Api {
    fn get() -> Result<&'static Self> {
        static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();
        API.get_or_init(|| Self::find().map_err(|name| name.to_owned()))
            .as_ref()
            .map_err(|name| {
                Error::Other(format!(
                    "This version of macOS doesn't let apps change the cursors (no {name})"
                ))
            })
    }

    fn find() -> std::result::Result<Self, &'static str> {
        let find = |name: &'static str| {
            let c = CString::new(name).expect("no zero in it");
            // SAFETY: the name is a valid string. These come with CoreGraphics.
            let at = unsafe { dlsym(ANYWHERE, c.as_ptr()) };
            if at.is_null() { Err(name) } else { Ok(at) }
        };
        // SAFETY: the types are those of the functions, as other programs call them.
        unsafe {
            use std::mem::transmute as cast;
            let connect: unsafe extern "C" fn() -> Connection = cast(find("CGSMainConnectionID")?);
            let connection = connect();
            if connection == 0 {
                return Err("window server connection");
            }
            Ok(Self {
                connection,
                register: cast::<*mut c_void, Register>(find("CGSRegisterCursorWithImages")?),
                copy: cast::<*mut c_void, Copy>(find("CGSCopyRegisteredCursorImages")?),
                copy_numbered: cast::<*mut c_void, CopyNumbered>(find("CoreCursorCopyImages")?),
                data_size: cast(find("CGSGetRegisteredCursorDataSize")?),
                remove: cast(find("CGSRemoveRegisteredCursor")?),
                reload_numbered: cast(find("CoreCursorUnregisterAll")?),
                set_numbered: cast(find("CoreCursorSet")?),
                get_scale: cast(find("CGSGetCursorScale")?),
                set_scale: find("CGSSetCursorScale")?,
            })
        }
    }

    fn is_registered(&self, name: &CStr) -> bool {
        let mut size = 0;
        // SAFETY: valid pointers.
        let error = unsafe { (self.data_size)(self.connection, name.as_ptr(), &mut size) };
        error == 0 && size > 0
    }

    fn read(&self, name: &CStr) -> Option<Registered> {
        let (mut size, mut hotspot) = (Pair::default(), Pair::default());
        let (mut frames, mut seconds, mut images) = (0, 0.0, null());
        let number = name.to_str().ok()?.strip_prefix("com.apple.cursor.");
        // SAFETY: valid pointers of the right types; the images are ours to release.
        let error = unsafe {
            match number.and_then(|n| n.parse().ok()) {
                Some(number) => (self.copy_numbered)(
                    self.connection,
                    number,
                    &mut images,
                    &mut size,
                    &mut hotspot,
                    &mut frames,
                    &mut seconds,
                ),
                None if self.is_registered(name) => (self.copy)(
                    self.connection,
                    name.as_ptr(),
                    &mut size,
                    &mut hotspot,
                    &mut frames,
                    &mut seconds,
                    &mut images,
                ),
                None => return None,
            }
        };
        let images = Owned::new(images)?;
        // SAFETY: a valid array.
        let any = unsafe { CFArrayGetCount(images.0) } > 0;
        (error == 0 && any).then_some(Registered {
            size,
            hotspot,
            frames,
            seconds,
            images,
        })
    }

    fn register(&self, name: &CStr, cursor: &Registered) -> Result<()> {
        let mut seed = 0;
        // SAFETY: valid pointers of the right types; the system keeps its own copy.
        let error = unsafe {
            (self.register)(
                self.connection,
                name.as_ptr(),
                true,
                true,
                cursor.size,
                cursor.hotspot,
                cursor.frames,
                cursor.seconds,
                cursor.images.0,
                &mut seed,
            )
        };
        let name = name.to_string_lossy();
        (error == 0)
            .then_some(())
            .ok_or_else(|| Error::Other(format!("macOS refused the cursor {name} ({error})")))
    }

    /// The pointer's scale, and whether this macOS counts it in 64 bits rather than 32.
    fn scale(&self) -> Option<(f64, bool)> {
        let mut bytes = [0u8; 8];
        // SAFETY: room for either.
        let error = unsafe { (self.get_scale)(self.connection, bytes.as_mut_ptr().cast()) };
        let wide = f64::from_le_bytes(bytes);
        let narrow = f64::from(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        // Read the wrong way, a sensible scale is next to nothing.
        let sensible = |v: &f64| (0.1..=64.0).contains(v);
        let found = Some((wide, true)).filter(|w| sensible(&w.0));
        let found = found.or(Some((narrow, false)).filter(|n| sensible(&n.0)));
        found.filter(|_| error == 0)
    }

    fn set_scale(&self, scale: f64) -> Result<()> {
        let no = || Error::Other("Couldn't change the pointer size".into());
        let (_, wide) = self.scale().ok_or_else(no)?;
        // SAFETY: called with the type that it was found to use.
        let error = unsafe {
            use std::mem::transmute as cast;
            if wide {
                let set: unsafe extern "C" fn(Connection, f64) -> c_int = cast(self.set_scale);
                set(self.connection, scale)
            } else {
                let set: unsafe extern "C" fn(Connection, f32) -> c_int = cast(self.set_scale);
                set(self.connection, scale as f32)
            }
        };
        (error == 0).then_some(()).ok_or_else(no)
    }

    /// Whether our cursors are on, or were in this login.
    fn has_own(&self) -> bool {
        self.is_registered(&own(ARROW))
    }

    /// Keep the user's own cursors, unless that was done already.
    fn keep_own(&self) -> Result<()> {
        if self.has_own() {
            return Ok(());
        }
        // The arrow goes last: it tells that all of them are there.
        for name in CORE.into_iter().rev() {
            if let Some(cursor) = self.read(name) {
                self.register(&own(name), &cursor)?;
            }
        }
        self.has_own().then_some(()).ok_or_else(|| {
            Error::Other("Couldn't keep your own cursors, so nothing changed".into())
        })
    }

    /// Put the user's own cursors back.
    fn put_own_back(&self) -> Result<()> {
        let mut result = Ok(());
        for name in CORE.into_iter().rev() {
            let own = own(name);
            let Some(cursor) = self.read(&own) else {
                continue;
            };
            match self.register(name, &cursor) {
                // SAFETY: a valid name.
                Ok(()) => _ = unsafe { (self.remove)(self.connection, own.as_ptr(), false) },
                Err(e) => result = Err(e),
            }
        }
        // SAFETY: plain numbers.
        unsafe {
            if (self.reload_numbered)(self.connection) != 0 {
                result = Err(Error::Other("Couldn't bring back every cursor".into()));
            }
            for number in 0..NUMBERED {
                (self.set_numbered)(self.connection, number);
            }
        }
        result
    }

    /// Turn on a package's cursors over the user's own.
    fn put_on(&self, package: &Package) -> Result<()> {
        self.keep_own()?;
        for (role, cursor) in &package.cursors {
            let names = mac_images::names(*role);
            if names.is_empty() {
                continue;
            }
            let cursor = to_registered(&mac_images::to_native(cursor))
                .ok_or_else(|| Error::Other("Couldn't hand the images to macOS".into()))?;
            for name in names {
                let name = CString::new(*name).expect("no zero in it");
                // Not every version of macOS has all of these.
                let core = CORE.contains(&name.as_c_str());
                if !core || self.is_registered(&name) {
                    self.register(&name, &cursor)?;
                }
            }
        }
        Ok(())
    }

    fn package(&self, label: &str, own_ones: bool) -> Result<Package> {
        let mut package = Package::named(label);
        for role in Role::ALL {
            let Some(name) = mac_images::names(role).first() else {
                continue;
            };
            let name = CString::new(*name).expect("no zero in it");
            let kept = own_ones.then(|| self.read(&own(&name))).flatten();
            let cursor = kept.or_else(|| self.read(&name));
            let cursor = cursor.and_then(|c| to_native(&c));
            if let Some(cursor) = cursor.and_then(|n| mac_images::from_native(&n)) {
                package.cursors.insert(role, cursor);
            }
        }
        if package.cursors.is_empty() {
            return Err(Error::Other("macOS didn't share its cursors".into()));
        }
        Ok(package)
    }
}

fn own(name: &CStr) -> CString {
    CString::new(format!("{OWN}{}", name.to_string_lossy())).expect("no zero in it")
}

fn to_registered(n: &Native) -> Option<Registered> {
    let images: Option<Vec<Owned>> = n.strips.iter().map(to_image).collect();
    let images = images?;
    let refs: Vec<Ref> = images.iter().map(|i| i.0).collect();
    // SAFETY: valid images, which the array keeps.
    let array = unsafe {
        let calls = (&raw const kCFTypeArrayCallBacks).cast();
        CFArrayCreate(null(), refs.as_ptr(), refs.len() as isize, calls)
    };
    Some(Registered {
        size: Pair {
            x: n.size.0,
            y: n.size.1,
        },
        hotspot: Pair {
            x: n.hotspot.0,
            y: n.hotspot.1,
        },
        frames: n.frames,
        seconds: n.frame_seconds,
        images: Owned::new(array)?,
    })
}

fn srgb() -> Option<Owned> {
    // SAFETY: a constant of the system's.
    Owned::new(unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) })
}

fn to_image(s: &Strip) -> Option<Owned> {
    let bytes = mac_images::premultiplied(&s.rgba);
    let space = srgb()?;
    // SAFETY: the data is copied, and is as long as the sides say.
    unsafe {
        let data = Owned::new(CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize))?;
        let provider = Owned::new(CGDataProviderCreateWithCFData(data.0))?;
        Owned::new(CGImageCreate(
            s.width,
            s.height,
            8,
            32,
            4 * s.width,
            space.0,
            PREMULTIPLIED,
            provider.0,
            null(),
            false,
            0,
        ))
    }
}

fn from_image(image: Ref) -> Option<Strip> {
    let space = srgb()?;
    // SAFETY: a valid image, drawn into memory that is as large as it.
    unsafe {
        let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
        let mut bytes = vec![0u8; width * height * 4];
        let context = Owned::new(CGBitmapContextCreate(
            bytes.as_mut_ptr().cast(),
            width,
            height,
            8,
            4 * width,
            space.0,
            PREMULTIPLIED,
        ))?;
        let size = Pair {
            x: width as f64,
            y: height as f64,
        };
        let origin = Pair::default();
        CGContextDrawImage(context.0, Rect { origin, size }, image);
        drop(context);
        let rgba = mac_images::straight(&bytes);
        Some(Strip {
            width,
            height,
            rgba,
        })
    }
}

fn to_native(c: &Registered) -> Option<Native> {
    // SAFETY: a valid array of images, each retained while in use.
    let strips = unsafe {
        (0..CFArrayGetCount(c.images.0))
            .map(|i| Owned(CFRetain(CFArrayGetValueAtIndex(c.images.0, i))))
            .map(|image| from_image(image.0))
            .collect::<Option<Vec<_>>>()?
    };
    Some(Native {
        size: (c.size.x, c.size.y),
        hotspot: (c.hotspot.x, c.hotspot.y),
        frames: c.frames,
        frame_seconds: c.seconds,
        strips,
    })
}

// ---- the desktop ----

/// What to do again at the next login.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct State {
    applied: bool,
    /// The pointer's scale, if it was changed here.
    scale: Option<f64>,
    /// The scale before that.
    own_scale: Option<f64>,
}

pub struct Desktop {
    data_dir: PathBuf,
    /// Tests keep notes, and leave the real desktop alone.
    live: bool,
}

impl Desktop {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            live: true,
        }
    }
    /// For tests: never touches the real desktop.
    pub fn pretend(data_dir: PathBuf, name: &str) -> Self {
        Self {
            data_dir: data_dir.join(format!("mac-{name}")),
            live: false,
        }
    }

    fn state_path(&self) -> PathBuf {
        self.data_dir.join("mac-cursors.json")
    }
    fn package_path(&self) -> PathBuf {
        self.data_dir.join("mac-applied.cursorpack")
    }
    fn state(&self) -> State {
        let text = std::fs::read(self.state_path()).ok();
        text.and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default()
    }
    fn set_state(&self, state: &State) -> Result<()> {
        if *state == State::default() {
            _ = std::fs::remove_file(self.state_path());
            _ = std::fs::remove_file(self.package_path());
            return Ok(());
        }
        std::fs::create_dir_all(&self.data_dir)?;
        library::write_whole(&self.state_path(), &serde_json::to_vec_pretty(state)?)?;
        Ok(())
    }

    fn scale(&self) -> Option<f64> {
        match self.live {
            true => Some(Api::get().ok()?.scale()?.0),
            false => Some(self.state().scale.unwrap_or(1.0)),
        }
    }

    /// The pointer's size, from 1 (normal), on the same scale as Windows.
    pub fn pointer_size(&self) -> Option<u32> {
        let pixels = self.pixel_size()?;
        Some(((pixels.saturating_sub(16) + 8) / 16).clamp(1, crate::MAX_POINTER_SIZE))
    }
    pub fn set_pointer_size(&self, size: u32) -> Result<()> {
        self.set_pixel_size(crate::pointer_pixels(size))
    }
    /// How large our cursors are on screen, in points.
    pub fn pixel_size(&self) -> Option<u32> {
        Some((self.scale()? * f64::from(POINTS)).round() as u32)
    }
    /// macOS goes up to four times the normal size.
    pub fn set_pixel_size(&self, pixels: u32) -> Result<()> {
        let scale = (f64::from(pixels) / f64::from(POINTS)).clamp(0.5, 4.0);
        let mut state = self.state();
        if state.own_scale.is_none() {
            state.own_scale = self.scale();
        }
        if self.live {
            Api::get()?.set_scale(scale)?;
        }
        state.scale = Some(scale);
        self.set_state(&state)?;
        if self.live {
            // Without it the size only lasts until logging out, which `note` tells.
            _ = install_helper();
        }
        Ok(())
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
        self.state().applied
    }
    /// Also true before the helper has had its turn after logging in.
    pub fn is_applied(&self) -> bool {
        self.state().applied
    }

    pub fn apply(&self, package: &Package) -> Result<()> {
        let ours = |r: &Role| !mac_images::names(*r).is_empty();
        if !package.cursors.keys().any(ours) {
            return Err(Error::Other(
                "This package has no cursors that macOS uses yet".into(),
            ));
        }
        std::fs::create_dir_all(&self.data_dir)?;
        if self.live {
            let api = Api::get()?;
            // From the user's own, so that nothing stays of an earlier package.
            if api.has_own() {
                api.put_own_back()?;
            }
            if let Err(e) = api.put_on(package) {
                // Don't leave a half-applied set behind.
                _ = api.put_own_back();
                let state = State {
                    applied: false,
                    ..self.state()
                };
                _ = self.set_state(&state);
                return Err(e);
            }
        }
        library::export(package, &self.package_path())?;
        self.set_state(&State {
            applied: true,
            ..self.state()
        })?;
        if self.live {
            _ = install_helper();
        }
        Ok(())
    }

    pub fn restore(&self) -> Result<()> {
        let state = self.state();
        if !state.applied {
            return Err(Error::Other("There is nothing to put back".into()));
        }
        if self.live {
            let api = Api::get()?;
            // After logging in anew the user's own are on already.
            if api.has_own() {
                api.put_own_back()?;
            }
            if let Some(scale) = state.own_scale {
                api.set_scale(scale)?;
            }
        }
        self.set_state(&State::default())?;
        if self.live {
            remove_helper();
        }
        Ok(())
    }

    pub fn current(&self) -> Result<Package> {
        self.read("My current cursors", false)
    }
    pub fn originals(&self) -> Result<Package> {
        // The numbered ones can't be read while ours are over them.
        self.read("My original cursors", true)
    }
    fn read(&self, label: &str, own: bool) -> Result<Package> {
        if !self.live {
            return Ok(import::package_from_path(&self.package_path())?);
        }
        let api = Api::get()?;
        let mut package = api.package(label, own)?;
        if own && api.has_own() {
            let kept = |r: &Role| {
                let name = mac_images::names(*r).first();
                name.is_some_and(|n| CORE.iter().any(|c| c.to_bytes() == n.as_bytes()))
            };
            let ours = import::package_from_path(&self.package_path()).ok();
            package.cursors.retain(|r, _| {
                kept(r) || !ours.as_ref().is_some_and(|p| p.cursors.contains_key(r))
            });
        }
        Ok(package)
    }

    pub fn note(&self) -> Option<String> {
        if !self.live {
            return None;
        }
        let moved = std::env::current_exe().is_ok_and(|p| is_translocated(&p));
        if moved {
            let tip = "To keep it after you log in again, move Beadpoint to Applications, \
                       open it from there and apply once more";
            return Some(tip.into());
        }
        (!is_loaded()).then(|| "It will be gone after you log out".into())
    }
}

// ---- the helper ----

/// macOS runs downloaded apps from a temporary place until they are moved.
fn is_translocated(exe: &Path) -> bool {
    exe.components()
        .any(|c| c.as_os_str() == "AppTranslocation")
}

fn agent_path() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    Some(home.join(format!("Library/LaunchAgents/{LABEL}.plist")))
}

fn launchctl(arguments: &[&str]) -> bool {
    let mut command = Command::new("/bin/launchctl");
    let quiet = command
        .args(arguments)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    quiet.status().is_ok_and(|s| s.success())
}

fn domain() -> String {
    // SAFETY: always works.
    format!("gui/{}", unsafe { getuid() })
}

fn is_loaded() -> bool {
    launchctl(&["print", &format!("{}/{LABEL}", domain())])
}

/// Have the helper start now, and at every login.
fn install_helper() -> Result<()> {
    let no = || Error::Other("Couldn't set up the helper that keeps the cursors".into());
    let exe = std::env::current_exe()?;
    if is_translocated(&exe) {
        return Err(no());
    }
    let path = agent_path().ok_or_else(no)?;
    let escaped = exe.to_str().ok_or_else(no)?;
    let escaped = escaped.replace('&', "&amp;").replace('<', "&lt;");
    let text = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array><string>{escaped}</string><string>{KEEP}</string></array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
    <key>ProcessType</key><string>Background</string>
</dict>
</plist>
"#
    );
    let same = std::fs::read_to_string(&path).is_ok_and(|old| old == text);
    if same && is_loaded() {
        // It may have ended after an earlier restore.
        launchctl(&["kickstart", &format!("{}/{LABEL}", domain())]);
        return Ok(());
    }
    launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
    std::fs::create_dir_all(path.parent().ok_or_else(no)?)?;
    library::write_whole(&path, text.as_bytes())?;
    let path = path.to_str().ok_or_else(no)?;
    // The old one may need a moment to go.
    for _ in 0..10 {
        if launchctl(&["bootstrap", &domain(), path]) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(no())
}

fn remove_helper() {
    launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
    if let Some(path) = agent_path() {
        _ = std::fs::remove_file(path);
    }
}

static DISPLAYS_CHANGED: AtomicBool = AtomicBool::new(false);
extern "C" fn displays_changed(_display: u32, _flags: u32, _info: *mut c_void) {
    DISPLAYS_CHANGED.store(true, Ordering::Relaxed);
}

/// The helper: applies the package after logging in, and again when macOS drops it, which
/// it can do on waking up or when a display comes or goes. Ends once there is nothing to keep.
pub fn keep_cursors(data_dir: PathBuf) -> Result<()> {
    const LOOK_EVERY: Duration = Duration::from_secs(2);
    let desktop = Desktop::new(data_dir);
    let api = Api::get()?;
    // SAFETY: the function lives as long as the program.
    unsafe { CGDisplayRegisterReconfigurationCallback(displays_changed, null_mut()) };
    let mut looked = SystemTime::now();
    // Right after logging in, macOS may not be ready yet.
    let mut tries = 30;
    loop {
        let state = desktop.state();
        if state == State::default() {
            return Ok(());
        }
        let slept = looked.elapsed().is_ok_and(|t| t > 5 * LOOK_EVERY);
        looked = SystemTime::now();
        let changed = DISPLAYS_CHANGED.swap(false, Ordering::Relaxed);
        if slept || changed || (state.applied && tries == 0 && !api.has_own()) {
            tries = 30;
        }
        if tries > 0 {
            let package = import::package_from_path(&desktop.package_path());
            let on = !state.applied || package.is_ok_and(|p| api.put_on(&p).is_ok());
            let sized = state.scale.is_none_or(|s| api.set_scale(s).is_ok());
            tries = if on && sized { 0 } else { tries - 1 };
        }
        // Waits while hearing about displays, or returns at once if there is nothing to hear.
        let started = SystemTime::now();
        // SAFETY: a constant of the system's.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, LOOK_EVERY.as_secs_f64(), 0) };
        let left = LOOK_EVERY.saturating_sub(started.elapsed().unwrap_or(LOOK_EVERY));
        std::thread::sleep(left);
    }
}

// ---- checking a new version of macOS ----

/// Try everything without changing what the user sees, and tell how it went.
pub fn check() -> Result<String> {
    use std::fmt::Write;
    let api = Api::get()?;
    let mut out = String::from("All the functions are there.\n");
    let numbered = (0..NUMBERED).map(|n| CString::new(format!("com.apple.cursor.{n}")).unwrap());
    for name in CORE.map(CString::from).into_iter().chain(numbered) {
        let text = name.to_string_lossy();
        _ = match api.read(&name).as_ref().map(|c| (c, to_native(c))) {
            None => writeln!(out, "{text}: none"),
            Some((_, None)) => writeln!(out, "{text}: its images can't be read"),
            Some((c, Some(n))) => {
                let sides: Vec<_> = n.strips.iter().map(|s| (s.width, s.height)).collect();
                let ours = mac_images::from_native(&n).is_some();
                writeln!(
                    out,
                    "{text}: {}x{} at {},{} frames {} x {:.3}s images {sides:?} usable {ours}",
                    c.size.x, c.size.y, c.hotspot.x, c.hotspot.y, c.frames, c.seconds,
                )
            }
        };
    }
    _ = writeln!(out, "Pointer scale (and in 64 bits): {:?}", api.scale());
    _ = writeln!(out, "Applied in this login: {}", api.has_own());

    // Under a name that nothing shows.
    let mut cursor = cursor_core::Cursor::blank(64);
    let drawing = cursor.frame_mut(64, 0).expect("it has a frame");
    drawing.set(10, 20, [255, 0, 0, 255]);
    drawing.set(40, 50, [0, 128, 255, 255]);
    cursor.set_hotspot(64, 10, 20);
    let name = c"beadpoint.check";
    let given = to_registered(&mac_images::to_native(&cursor));
    let given = given.ok_or_else(|| Error::Other("Couldn't make images".into()))?;
    api.register(name, &given)?;
    let back = api.read(name).and_then(|c| to_native(&c));
    let back = back.and_then(|n| mac_images::from_native(&n));
    // SAFETY: a valid name.
    let removed = unsafe { (api.remove)(api.connection, name.as_ptr(), false) };
    let same = back.is_some_and(|b| b.variant(64) == cursor.variant(64));
    _ = writeln!(out, "A made-up cursor came back the same: {same}");
    _ = writeln!(
        out,
        "It was removed: {}",
        removed == 0 && !api.is_registered(name)
    );
    Ok(out)
}
