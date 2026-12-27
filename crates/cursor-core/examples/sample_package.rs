//! Draws a small sample package.
//!
//! `cargo run --example sample_package -- <library folder> [contact-sheet.png]`

use cursor_core::{Bitmap, Cursor, Hotspot, Library, Package, Role, Variant};
use std::{collections::BTreeMap, sync::Arc};

const SIZE: i32 = 32;
const DARK: [u8; 4] = [74, 20, 40, 255];
const CORAL: [u8; 4] = [255, 111, 97, 255];
const LIGHT: [u8; 4] = [255, 190, 170, 255];

const ARROW: [&str; 18] = [
    "#",
    "##",
    "###",
    "####",
    "#####",
    "######",
    "#######",
    "########",
    "#########",
    "##########",
    "###########",
    "############",
    "#######",
    "### ####",
    "##  ####",
    "#    ####",
    "     ####",
    "      ##",
];
const HAND: [&str; 18] = [
    "    ##",
    "    ##",
    "    ##",
    "    ##",
    "    ## ##",
    "    ## ## ##",
    "    ## ## ## #",
    "##  ## ## ## ##",
    "### ###########",
    " ##############",
    " ##############",
    "  #############",
    "  #############",
    "   ############",
    "   ###########",
    "    ##########",
    "    #########",
    "    #########",
];

/// Colour what `inside` covers, lighter towards the top left, then outline it.
fn shape(b: &mut Bitmap, inside: impl Fn(i32, i32) -> bool) {
    for y in 0..SIZE {
        for x in 0..SIZE {
            let near = |r: i32| (-r..=r).any(|dy| (-r..=r).any(|dx| inside(x + dx, y + dy)));
            if inside(x, y) {
                let lit = !inside(x - 1, y) || !inside(x, y - 1);
                b.set(x, y, if lit { LIGHT } else { CORAL });
            } else if near(1) {
                b.set(x, y, DARK);
            }
        }
    }
}

fn from_rows(rows: &'static [&'static str], left: i32, top: i32) -> impl Fn(i32, i32) -> bool {
    move |x, y| {
        let row = usize::try_from(y - top).ok().and_then(|y| rows.get(y));
        let at = usize::try_from(x - left).ok();
        row.zip(at)
            .is_some_and(|(r, x)| r.as_bytes().get(x) == Some(&b'#'))
    }
}

/// A two-headed arrow; `t` runs along it and `p` across it.
fn double_arrow(t: i32, p: i32) -> bool {
    let (t, p) = (t.abs(), p.abs());
    if t >= 6 {
        t <= 11 && p <= 11 - t
    } else {
        p <= 1
    }
}

/// Smaller heads, so that two of these can cross.
fn slim_arrow(t: i32, p: i32) -> bool {
    let (t, p) = (t.abs(), p.abs());
    if t >= 9 {
        t <= 13 && p <= 13 - t
    } else {
        p <= 1
    }
}

/// Eight dots around a centre, the brightest one moving round.
fn spinner(b: &mut Bitmap, (cx, cy): (f32, f32), radius: f32, dot: f32, frame: usize) {
    for i in 0..8 {
        let angle = i as f32 * std::f32::consts::TAU / 8.0;
        let (x, y) = (cx + angle.sin() * radius, cy - angle.cos() * radius);
        let color = match (frame + 8 - i) % 8 {
            0 => LIGHT,
            1 | 2 => CORAL,
            _ => [150, 60, 70, 255],
        };
        for (py, px) in (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (y, x))) {
            let d = (px as f32 + 0.5 - x).hypot(py as f32 + 0.5 - y);
            if d <= dot {
                b.set(px, py, color);
            } else if d <= dot + 1.0 && b.get(px, py) == Some([0; 4]) {
                b.set(px, py, DARK);
            }
        }
    }
}

fn cursor(hotspot: (u32, u32), frames: usize, draw: impl Fn(&mut Bitmap, usize)) -> Cursor {
    let images = (0..frames).map(|i| {
        let mut b = Bitmap::new(SIZE as u32);
        draw(&mut b, i);
        Arc::new(b)
    });
    let variant = Variant {
        hotspot: Hotspot {
            x: hotspot.0,
            y: hotspot.1,
        },
        frames: images.collect(),
    };
    Cursor::new(vec![90; frames], BTreeMap::from([(SIZE as u32, variant)]))
        .expect("the sample is valid")
        .with_standard_sizes()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let library = args.next().ok_or("give the library folder")?;

    let arrow = from_rows(&ARROW, 1, 1);
    let still =
        |hotspot, inside: &dyn Fn(i32, i32) -> bool| cursor(hotspot, 1, |b, _| shape(b, inside));
    let c = 15;
    let ring = |x: i32, y: i32| {
        let (dx, dy) = (x - c, y - c);
        let d = dx * dx + dy * dy;
        (50..=122).contains(&d) || (d < 60 && (dx - dy).abs() <= 1)
    };
    // Diagonals step two pixels at a time along `t`, so halve both.
    let nwse = |x: i32, y: i32| {
        let (dx, dy) = (x - c, y - c);
        let corner = |dx: i32, dy: i32| dx <= 8 && dy <= 8 && dx + dy >= 10 && dx >= 0 && dy >= 0;
        ((dx - dy).abs() <= 1 && dx.abs() <= 8 && dy.abs() <= 8)
            || corner(dx, dy)
            || corner(-dx, -dy)
    };

    let mut p = Package::named("Coral sample");
    p.author = "Beadpoint".into();
    p.license = "Personal use only".into();
    p.cursors = BTreeMap::from([
        (Role::Arrow, still((1, 1), &arrow)),
        (Role::Link, still((9, 3), &from_rows(&HAND, 4, 3))),
        (
            Role::Text,
            still((15, 15), &|x, y| {
                let bar = (14..=15).contains(&x) && (5..=25).contains(&y);
                bar || ((11..=18).contains(&x) && matches!(y, 4 | 5 | 25 | 26))
            }),
        ),
        (
            Role::Wait,
            cursor((15, 15), 8, |b, i| spinner(b, (16.0, 16.0), 10.0, 2.6, i)),
        ),
        (
            Role::AppStarting,
            cursor((1, 1), 8, |b, i| {
                shape(b, &arrow);
                spinner(b, (23.0, 9.0), 5.5, 1.3, i);
            }),
        ),
        (
            Role::SizeWe,
            still((15, 15), &|x, y| double_arrow(x - c, y - c)),
        ),
        (
            Role::SizeNs,
            still((15, 15), &|x, y| double_arrow(y - c, x - c)),
        ),
        (Role::SizeNwse, still((15, 15), &nwse)),
        (Role::SizeNesw, still((15, 15), &|x, y| nwse(2 * c - x, y))),
        (
            Role::Move,
            still((15, 15), &|x, y| {
                slim_arrow(x - c, y - c) || slim_arrow(y - c, x - c)
            }),
        ),
        (Role::Unavailable, still((15, 15), &ring)),
        (
            Role::Crosshair,
            still((15, 15), &|x, y| {
                let (dx, dy) = ((x - c).abs(), (y - c).abs());
                (dx == 0 && (3..=11).contains(&dy)) || (dy == 0 && (3..=11).contains(&dx))
            }),
        ),
    ]);

    if let Some(sheet) = args.next() {
        let cursors: Vec<_> = Role::BY_USE
            .iter()
            .filter_map(|r| p.cursors.get(r))
            .collect();
        let mut img = image::RgbaImage::from_pixel(6 * 160, 320, image::Rgba([120, 126, 133, 255]));
        for (i, c) in cursors.iter().enumerate() {
            let art = c.frame(32, 0).expect("32 px exists").to_image();
            let art = image::imageops::resize(&art, 160, 160, image::imageops::Nearest);
            let (x, y) = (i as i64 % 6 * 160, i as i64 / 6 * 160);
            image::imageops::overlay(&mut img, &art, x, y);
        }
        img.save(sheet)?;
    }
    println!("{}", Library::open(library)?.add(&p)?.display());
    Ok(())
}
