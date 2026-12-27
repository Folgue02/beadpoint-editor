use cursor_core::*;
use std::path::Path;

fn painted(size: u32, color: [u8; 4]) -> Cursor {
    let mut c = Cursor::blank(size);
    let b = c.frame_mut(size, 0).unwrap();
    b.line((0, 0), (size as i32 - 1, size as i32 - 1), 1, color);
    b.set(1, 0, [10, 20, 30, 128]);
    c.set_hotspot(size, 3, 4);
    c
}

fn animated() -> Cursor {
    let mut c = painted(32, [255, 0, 0, 255]);
    c.duplicate_frame(0);
    c.frame_mut(32, 1).unwrap().set(5, 9, [0, 255, 0, 255]);
    c.set_duration(0, 100);
    c.set_duration(1, 250);
    c
}

fn sample() -> Package {
    let mut p = Package::named("My \"Pack\" 1");
    p.author = "Someone".into();
    p.cursors.insert(Role::Arrow, painted(32, [1, 2, 3, 255]));
    p.cursors.insert(Role::Wait, animated());
    p
}

#[test]
fn cur_round_trips_every_size() {
    let mut c = painted(32, [200, 100, 50, 255]);
    for s in [48, 64, 256] {
        c.add_size(s);
    }
    assert_eq!(cur::decode(&cur::encode(&c).unwrap()).unwrap(), c);
}

#[test]
fn ani_round_trips_frames_and_timing() {
    let c = animated();
    assert_eq!(ani::decode(&ani::encode(&c).unwrap()).unwrap(), c);
}

#[test]
fn ordinary_animations_keep_every_size() {
    let mut c = animated().with_standard_sizes();
    c.add_size(256);
    assert_eq!(ani::decode(&ani::encode(&c).unwrap()).unwrap(), c);
}

#[test]
fn package_round_trips() {
    let mut p = sample();
    assert_eq!(package::decode(&package::encode(&p).unwrap()).unwrap(), p);
    // A wide picture ends up centred, and travels with the package.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wide.png");
    image::RgbaImage::from_pixel(600, 300, image::Rgba([9, 8, 7, 255]))
        .save(&file)
        .unwrap();
    let icon = import::picture_from_file(&file).unwrap();
    assert_eq!((icon.size(), icon.get(128, 10)), (256, Some([0; 4])));
    assert_eq!(icon.get(128, 128), Some([9, 8, 7, 255]));
    p.icon = Some(std::sync::Arc::new(icon));
    assert_eq!(package::decode(&package::encode(&p).unwrap()).unwrap(), p);
}

#[test]
fn damaged_files_error_instead_of_panicking() {
    let files = [
        cur::encode(&painted(32, [9; 4])).unwrap(),
        ani::encode(&animated()).unwrap(),
        package::encode(&sample()).unwrap(),
    ];
    for file in &files {
        for cut in (0..file.len()).step_by(7) {
            let _ = import::cursor_from_bytes(&file[..cut]);
            let _ = package::decode(&file[..cut]);
        }
        // Corrupt each of the header bytes with values that provoke overflow.
        for at in 0..file.len().min(160) {
            for v in [0, 0x7F, 0xFF] {
                let mut bad = file.clone();
                bad[at] = v;
                let _ = import::cursor_from_bytes(&bad);
                let _ = package::decode(&bad);
            }
        }
    }
}

#[test]
fn resizing_keeps_colour_and_hotspot() {
    let mut c = Cursor::blank(32);
    let b = c.frame_mut(32, 0).unwrap();
    for y in 0..16 {
        b.line((0, y), (15, y), 1, [255, 0, 0, 255]);
    }
    c.set_hotspot(32, 16, 8);
    c.add_size(48);
    let v = c.variant(48).unwrap();
    assert_eq!((v.hotspot.x, v.hotspot.y), (24, 12));
    // Soft edges must stay red, not fade to black.
    for p in v.frames[0].data().chunks(4).filter(|p| p[3] > 0) {
        assert_eq!(&p[..3], &[255, 0, 0]);
    }
}

#[test]
fn exported_windows_folder_imports_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = windows_pack::export_folder(&sample(), tmp.path()).unwrap();
    let back = import::package_from_path(&dir).unwrap();
    assert_eq!(back.name, "My Pack 1");
    assert_eq!(
        back.cursors.keys().collect::<Vec<_>>(),
        [&Role::Arrow, &Role::Wait]
    );
    assert_eq!(back.cursors[&Role::Wait].frame_count(), 2);
    assert_eq!(
        back.cursors[&Role::Arrow].sizes().collect::<Vec<_>>(),
        STANDARD_SIZES
    );
}

#[test]
fn library_never_overwrites_and_survives_a_bad_file() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = Library::open(tmp.path().join("library")).unwrap();
    let a = lib.add(&sample()).unwrap();
    let b = lib.add(&sample()).unwrap();
    assert_ne!(a, b);
    lib.add(&Package::named("CON")).unwrap();
    std::fs::write(lib.path_of("bad"), b"nope").unwrap();
    let (entries, failed) = lib.load().unwrap();
    assert_eq!((entries.len(), failed.len()), (3, 1));
    lib.remove(&a).unwrap();
    assert_eq!(lib.load().unwrap().0.len(), 2);
}

#[test]
fn role_names_are_guessed() {
    for (name, role) in [
        ("aero_busy", Some(Role::Wait)),
        ("aero_working", Some(Role::AppStarting)),
        ("aero_nesw", Some(Role::SizeNesw)),
        ("Handwriting", Some(Role::Pen)),
        ("Link Select", Some(Role::Link)),
        ("aero_up", Some(Role::UpArrow)),
        ("spinning", None),
    ] {
        assert_eq!(Role::guess(name), role, "{name}");
    }
}

#[test]
fn animation_picks_frame_by_time() {
    let c = animated();
    assert_eq!(
        [0, 99, 100, 349, 350].map(|t| c.frame_at(t)),
        [0, 0, 1, 1, 0]
    );
}

/// Every cursor Windows ships must decode. Read-only.
#[cfg(windows)]
#[test]
fn reads_all_windows_cursors() {
    let mut count = 0;
    for e in std::fs::read_dir(Path::new(r"C:\Windows\Cursors")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|e| e == "cur" || e == "ani") {
            let c = import::cursor_from_file(&p).unwrap_or_else(|e| panic!("{p:?}: {e}"));
            let (_, bytes) = windows_pack::encode_native(&c).unwrap();
            assert_eq!(import::cursor_from_bytes(&bytes).unwrap(), c, "{p:?}");
            count += 1;
        }
    }
    assert!(count > 100, "only {count}");
}

#[test]
fn variants_round_trip_and_stay_separate() {
    let mut p = sample();
    let version = |p: &Package| {
        let zip = package::encode(p).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        let manifest = zip.by_name("manifest.json").unwrap();
        let v: serde_json::Value = serde_json::from_reader(manifest).unwrap();
        v["format_version"].as_u64().unwrap()
    };
    // Older apps can still open packages that have no variants.
    assert_eq!(version(&p), 1);
    p.style_name = "Day".into();
    let night = p.add_style("Night".into(), p.cursors.clone());
    p.style_mut(night)
        .insert(Role::Arrow, painted(32, [9, 9, 9, 255]));
    p.style_mut(night).remove(&Role::Wait);
    assert_eq!(version(&p), 2);
    let back = package::decode(&package::encode(&p).unwrap()).unwrap();
    assert_eq!(back, p);
    assert_ne!(back.style(0), back.style(1));

    let only = p.only_style(night);
    assert_eq!((only.style_count(), only.cursors.len()), (1, 1));
    assert!(only.name.ends_with(" - Night"));

    // Removing the first makes the next one first, and the last always stays.
    p.remove_style(0);
    p.remove_style(0);
    assert_eq!((p.style_count(), p.style_label(0)), (1, "Night"));
    assert_eq!(p.cursors, only.cursors);
}
