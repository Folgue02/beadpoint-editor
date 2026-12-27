//! Draws the cursor packages that come with the app, and the app's icon.
//!
//! `cargo run --release --example packages -- assets/packages assets [contact sheet folder]`

mod pixel;
mod shapes;
mod smooth;

use cursor_core::{Cursor, CursorSet, Hotspot, Package, Role, Style, Variant, package};
use shapes::*;
use smooth::{Look, nothing};
use std::{collections::BTreeMap, path::Path, rc::Rc, sync::Arc};

/// Frames in every animation.
pub const FRAMES: usize = 12;
/// The app makes the other common size, 96, from the largest when it is needed.
const SIZES: [u32; 4] = [32, 48, 64, 128];

const WHITE: Color = rgb(0xFFFFFF);
const BLACK: Color = rgb(0x000000);
const RED: Color = rgb(0xD91C24);

#[derive(Default)]
pub struct Set(BTreeMap<Role, Cursor>);

impl Set {
    fn add(&mut self, role: Role, (x, y): (u32, u32), pictures: Vec<Vec<Layer>>) {
        let variant = |size: u32| Variant {
            hotspot: Hotspot { x, y }.scaled(32, size),
            frames: pictures.iter().map(|l| Arc::new(paint(l, size))).collect(),
        };
        let variants = SIZES.into_iter().map(|s| (s, variant(s)));
        let cursor = Cursor::new(vec![70; pictures.len()], variants.collect());
        self.0.insert(role, cursor.expect("the drawing is valid"));
    }
    pub fn still(&mut self, role: Role, hotspot: (u32, u32), picture: Vec<Layer>) {
        self.add(role, hotspot, vec![picture]);
    }
    pub fn moving(&mut self, role: Role, hotspot: (u32, u32), f: impl Fn(usize) -> Vec<Layer>) {
        self.add(role, hotspot, (0..FRAMES).map(f).collect());
    }
}

// ---- parts shared by several looks ----

fn arrow() -> Shape {
    polygon(&[
        (1.5, 1.8),
        (1.5, 18.4),
        (5.3, 14.8),
        (7.9, 20.8),
        (10.5, 19.7),
        (7.9, 13.8),
        (13.2, 13.8),
    ])
}
fn shadow(shape: &Shape) -> Vec<Layer> {
    vec![glow(&moved(shape, 0.9, 1.5), alpha(BLACK, 0.4), 3.2)]
}
/// A bright head chasing its fading tail round a ring.
fn comet(center: P, radius: f32, width: f32, turn: f32, tail: Color, head: Color) -> Layer {
    inked(&ring(center, radius, width), move |p, d| {
        if d > 0.0 {
            return CLEAR;
        }
        let behind = (turn * 360.0 - angle(center, p)).rem_euclid(360.0) / 360.0;
        mix(head, tail, behind * 1.5)
    })
}

// ---- the sets ----

struct Classic {
    fill: Color,
    line: Color,
    ring: [Color; 2],
}
fn classic(c: Classic) -> Set {
    let [ring_color, light] = c.ring;
    Look {
        arrow: arrow(),
        round: 0.0,
        fill: Rc::new(move |_| c.fill),
        line: c.line,
        line_width: 1.0,
        under: Box::new(nothing),
        over: Box::new(nothing),
        thin: (BLACK, WHITE),
        accent: (ring_color, WHITE),
        stop: RED,
        busy: Box::new(move |c, r, turn| {
            let width = r * 0.46;
            vec![
                outline(&ring(c, r, width), WHITE, 0.6),
                solid(&ring(c, r, width), ring_color),
                solid(&arc(c, r, width, turn * 360.0, 96.0), light),
            ]
        }),
        beside: 0.0,
        charm: Box::new(Vec::new),
        hand: None,
    }
    .set()
}

struct Glass {
    /// Top and bottom of the glass, and its edge.
    glass: [Color; 3],
    accent: Color,
    /// The ring's glow, its dark side and its bright side.
    ring: [Color; 3],
}
/// Glossy with soft shadows, and a glowing ring.
fn glass(g: Glass) -> Set {
    let [top, bottom, edge] = g.glass;
    let [shine, dark, bright] = g.ring;
    Look {
        arrow: grown(arrow(), 0.15),
        round: 0.2,
        fill: Rc::new(move |p| mix(top, bottom, (p.1 - 5.0) / 17.0)),
        line: edge,
        line_width: 0.8,
        under: Box::new(shadow),
        over: Box::new(nothing),
        thin: (rgb(0x1B2A3A), WHITE),
        accent: (g.accent, WHITE),
        stop: rgb(0xD8262C),
        busy: Box::new(move |c, r, turn| {
            let width = r * 0.5;
            let band = ring(c, r, width);
            vec![
                glow(&band, alpha(shine, 0.65), r * 0.42),
                comet(c, r, width, turn, dark, bright),
                // The shine along the inner edge.
                solid(&ring(c, r + width * 0.22, width * 0.16), alpha(WHITE, 0.45)),
            ]
        }),
        beside: 0.0,
        charm: Box::new(Vec::new),
        hand: None,
    }
    .set()
}

/// A smooth curve through all points.
fn curve(points: &[P]) -> Vec<P> {
    let at = |i: usize| points[i.min(points.len() - 1)];
    let mut out = Vec::new();
    for i in 0..points.len() - 1 {
        let (a, b, c, d) = (at(i.saturating_sub(1)), at(i), at(i + 1), at(i + 2));
        for step in 0..6 {
            let t = step as f32 / 6.0;
            let blend = |a: f32, b: f32, c: f32, d: f32| {
                let cubic = (3.0 * b - a - 3.0 * c + d) * t + 2.0 * a - 5.0 * b + 4.0 * c - d;
                b + 0.5 * t * (c - a + t * cubic)
            };
            out.push((blend(a.0, b.0, c.0, d.0), blend(a.1, b.1, c.1, d.1)));
        }
    }
    out.push(at(points.len() - 1));
    out
}

/// The white glove: a leaning finger, three curled ones, and seams on its back. It has
/// no shadow.
fn pointing_glove((fill, ink): (Color, Color)) -> Vec<Layer> {
    // Each part is a curve; they meet in corners. Drawn ten times as large.
    let parts: [&[P]; 9] = [
        &[
            (177., 235.),
            (171., 205.),
            (160., 165.),
            (157., 138.),
            (163., 121.),
            (175., 117.),
            (188., 122.),
            (197., 145.),
            (204., 178.),
        ],
        &[
            (204., 178.),
            (212., 171.),
            (225., 169.),
            (239., 174.),
            (246., 188.),
        ],
        &[
            (246., 188.),
            (253., 176.),
            (266., 172.),
            (281., 178.),
            (289., 196.),
        ],
        &[
            (289., 196.),
            (298., 188.),
            (311., 187.),
            (321., 196.),
            (321., 225.),
            (317., 253.),
            (305., 280.),
            (293., 299.),
            (290., 330.),
        ],
        &[(290., 330.), (277., 330.), (268., 325.), (255., 309.)],
        &[(255., 309.), (245., 325.), (235., 330.), (191., 330.)],
        &[(191., 330.), (190., 315.), (178., 300.), (158., 285.)],
        &[
            (158., 285.),
            (140., 257.),
            (121., 232.),
            (117., 215.),
            (128., 202.),
            (143., 203.),
        ],
        &[(143., 203.), (160., 215.), (177., 235.)],
    ];
    let place = |(x, y): P| ((x - 117.0) * 0.1 + 3.2, (y - 117.0) * 0.1 + 2.6);
    let edge: Vec<P> = parts.iter().flat_map(|p| curve(p)).map(place).collect();
    let hand = polygon(&edge);
    let stroke = |points: &[P]| line(&points.iter().copied().map(place).collect::<Vec<_>>(), 1.0);
    let seams = union(&[
        stroke(&[(204., 178.), (207., 205.)]),
        stroke(&[(246., 188.), (246., 205.)]),
        stroke(&[(289., 196.), (289., 206.)]),
        stroke(&[(218., 241.), (218., 290.)]),
        stroke(&[(245., 241.), (246., 290.)]),
        stroke(&[(274., 241.), (274., 290.)]),
    ]);
    vec![
        solid(&grown(hand.clone(), 0.6), ink),
        solid(&grown(hand, -0.4), fill),
        solid(&seams, ink),
    ]
}

/// Flat with a contrasting edge, and a spinning colour wheel.
fn orchard(fill: Color, line: Color, accent: Color, glove: (Color, Color)) -> Set {
    let arrow = polygon(&[
        (2.0, 2.2),
        (2.0, 17.6),
        (5.6, 14.3),
        (8.1, 20.2),
        (10.7, 19.1),
        (8.2, 13.3),
        (13.2, 13.0),
    ]);
    Look {
        arrow,
        round: 0.0,
        fill: Rc::new(move |_| fill),
        line,
        line_width: 1.2,
        under: Box::new(shadow),
        over: Box::new(nothing),
        thin: (rgb(0x0A0A0A), WHITE),
        accent: (accent, WHITE),
        stop: rgb(0xFF3B30),
        busy: Box::new(|c, r, turn| {
            let radius = r * 1.12;
            let ball = circle(c, radius);
            let mut out = shadow(&ball);
            out.push(inked(&ball, move |p, d| {
                if d > 0.0 {
                    return CLEAR;
                }
                const WHEEL: [u32; 6] =
                    [0xFF453A, 0xFF9F0A, 0xFFD60A, 0x32D74B, 0x0A84FF, 0xBF5AF2];
                // Curved slices: the angle shifts with the distance from the middle.
                let out = 1.0 + d / radius;
                let a = (angle(c, p) - turn * 360.0 + out * 50.0).rem_euclid(360.0);
                let slice = rgb(WHEEL[(a / 60.0) as usize % 6]);
                let light = 1.0 - (p.1 - c.1 + radius) / (2.0 * radius);
                mix(mix(slice, BLACK, 0.12), WHITE, light * 0.35)
            }));
            out
        }),
        beside: 0.0,
        charm: Box::new(Vec::new),
        hand: Some((Box::new(move || pointing_glove(glove)), (9, 2))),
    }
    .set()
}

struct Amber {
    fill: Color,
    line: Color,
    thin: (Color, Color),
    accent: Color,
    /// The brightest and the faintest dot.
    dots: [Color; 2],
}
/// Round, with dots that chase each other.
fn amber(a: Amber) -> Set {
    let arrow = polygon(&[(3.4, 3.6), (3.4, 18.2), (7.4, 14.2), (14.2, 13.9)]);
    let [bright, faint] = a.dots;
    Look {
        arrow: grown(arrow, 1.7),
        round: 0.7,
        fill: Rc::new(move |_| a.fill),
        line: a.line,
        line_width: 1.2,
        under: Box::new(|s| vec![glow(&moved(s, 0.4, 0.9), alpha(BLACK, 0.5), 3.4)]),
        over: Box::new(nothing),
        thin: a.thin,
        accent: (a.accent, WHITE),
        stop: rgb(0xE5392F),
        busy: Box::new(move |c, r, turn| {
            let mut out = vec![];
            for i in 0..8 {
                let behind = (turn - i as f32 / 8.0).rem_euclid(1.0);
                let size = r * (0.27 - 0.15 * behind);
                let dot = circle(on_circle(c, r * 0.95, i as f32 * 45.0), size);
                out.push(glow(&dot, alpha(BLACK, 0.35), 2.0));
                out.push(outline(&dot, a.line, 0.7));
                out.push(solid(&dot, mix(bright, faint, behind * 1.2)));
            }
            out
        }),
        beside: 12.0,
        charm: Box::new(Vec::new),
        hand: None,
    }
    .set()
}

struct Gem {
    light: Color,
    deep: Color,
    edge: Color,
    accent: Color,
    /// The light caught by the arrow, and by the ring.
    shine: [Color; 2],
}
/// See-through coloured glass.
fn gem(g: Gem) -> Set {
    let [lit, ring_lit] = g.shine;
    Look {
        arrow: grown(arrow(), 0.3),
        round: 0.5,
        fill: Rc::new(move |p| alpha(mix(g.light, g.deep, (p.0 + p.1 - 8.0) / 26.0), 0.74)),
        line: g.edge,
        line_width: 0.75,
        under: Box::new(|s| vec![glow(&moved(s, 1.2, 1.8), alpha(BLACK, 0.3), 2.8)]),
        // Light caught just inside the edge, strongest at the upper left.
        over: Box::new(move |s| {
            let offset = moved(s, 0.9, 0.9);
            vec![inked(s, move |p, d| {
                if d <= -0.25 && offset(p) > -0.35 {
                    alpha(lit, 0.85)
                } else {
                    CLEAR
                }
            })]
        }),
        thin: (g.accent, WHITE),
        accent: (g.accent, WHITE),
        stop: rgb(0xC80F24),
        busy: Box::new(move |c, r, turn| {
            let band = ring(c, r, r * 0.5);
            vec![
                glow(&moved(&band, 0.8, 1.2), alpha(BLACK, 0.25), 2.4),
                outline(&band, g.edge, 0.7),
                comet(c, r, r * 0.5, turn, alpha(g.deep, 0.62), ring_lit),
            ]
        }),
        beside: 0.0,
        charm: Box::new(Vec::new),
        hand: None,
    }
    .set()
}

/// Lit tubes on near black, in two colours.
fn neon(main: Color, second: Color) -> Set {
    let dart = polygon(&[(2.2, 2.2), (7.0, 19.6), (10.0, 10.0), (19.6, 7.0)]);
    let night = rgb(0x0B0620);
    let shade = mix(night, second, 0.13);
    Look {
        arrow: grown(dart, 0.2),
        round: 0.2,
        fill: Rc::new(move |_| alpha(night, 0.88)),
        line: main,
        line_width: 1.1,
        under: Box::new(move |s| vec![glow(s, alpha(main, 0.65), 4.0)]),
        over: Box::new(nothing),
        thin: (night, main),
        accent: (shade, second),
        stop: shade,
        busy: Box::new(move |c, r, turn| {
            let mut out = vec![];
            for (radius, spin, color) in [(r, 360.0, main), (r * 0.52, -360.0, second)] {
                let track = ring(c, radius, r * 0.2);
                let tube = arc(c, radius, r * 0.2, turn * spin, 200.0);
                out.push(solid(&track, alpha(night, 0.7)));
                out.push(glow(&tube, alpha(color, 0.75), r * 0.4));
                out.push(solid(&tube, color));
                out.push(solid(&grown(tube, -r * 0.065), mix(color, WHITE, 0.75)));
            }
            out
        }),
        beside: 12.5,
        charm: Box::new(Vec::new),
        hand: None,
    }
    .set()
}

#[derive(Clone, Copy)]
struct Cat {
    fur: Color,
    line: Color,
    pad: Color,
    stripe: Color,
    /// The ball of wool, its dark threads and its light ones.
    wool: [Color; 3],
}

fn paw_print(cat: Cat) -> Vec<Layer> {
    let toes = [(15.6, 20.4), (18.3, 18.7), (21.2, 19.4)].map(|c| circle(c, 1.15));
    let pad = [(18.9, 22.8), (17.6, 23.8), (20.6, 23.5)].map(|c| circle(c, 1.6));
    let print = union(&[union(&toes), union(&pad)]);
    vec![outline(&print, cat.line, 0.7), solid(&print, cat.pad)]
}
fn paw(cat: Cat) -> Vec<Layer> {
    let toes = [(9.9, 9.6), (13.9, 6.4), (18.3, 6.4), (22.3, 9.6)];
    let arm = line(&[(16.1, 14.0), (16.1, 25.0)], 11.4);
    let whole = union(&[
        union(&toes.map(|c| circle(c, 2.9))),
        circle((16.1, 13.8), 6.9),
        arm,
    ]);
    let pad = [(16.1, 13.6), (14.2, 15.4), (18.0, 15.4)].map(|c| circle(c, 2.1));
    let mut out = vec![outline(&whole, cat.line, 1.0), solid(&whole, cat.fur)];
    out.push(solid(&union(&toes.map(|c| circle(c, 1.4))), cat.pad));
    out.push(solid(&union(&pad), cat.pad));
    for y in [22.0, 25.4] {
        for (from, to) in [(10.6, 13.2), (21.6, 19.0)] {
            let stripe = line(&[(from, y), (to, y + 0.7)], 1.3);
            out.push(solid(&stripe, cat.stripe));
        }
    }
    out
}
/// A ball of wool that rolls on the spot, with a loose end.
fn wool(cat: Cat, c: P, r: f32, turn: f32) -> Vec<Layer> {
    let [color, dark, light] = cat.wool;
    let ball = circle(c, r);
    let sway = (turn * std::f32::consts::TAU).sin() * r * 0.12;
    let end = line(
        &[
            (c.0 + r * 0.3, c.1 + r * 0.95),
            (c.0 + r * 0.8, c.1 + r * 1.15 + sway),
            (c.0 + r * 1.25, c.1 + r * 0.95 - sway),
        ],
        r * 0.1,
    );
    let mut out = vec![
        outline(&end, cat.line, r * 0.07),
        solid(&end, color),
        outline(&ball, cat.line, 0.9),
        solid(&ball, color),
    ];
    // Threads are arcs of big circles, cut to the ball.
    for group in [0.0, 120.0, 240.0] {
        for k in 0..3 {
            let from = on_circle(c, r * 1.35, turn * 360.0 + group);
            let thread = ring(from, r * (0.72 + 0.3 * k as f32), r * 0.09);
            let ball = ball.clone();
            out.push(inked(&thread, move |p, d| {
                if d <= 0.0 && ball(p) <= -r * 0.05 {
                    if k == 1 { light } else { dark }
                } else {
                    CLEAR
                }
            }));
        }
    }
    out
}

/// A cat's idea of a cursor.
fn paws(cat: Cat) -> Set {
    let pale = mix(cat.fur, WHITE, 0.6);
    let thin = if cat.fur[0] < 0.5 {
        (cat.fur, WHITE)
    } else {
        (rgb(0x5B3A29), pale)
    };
    Look {
        arrow: grown(arrow(), 0.2),
        round: 0.6,
        fill: Rc::new(move |_| cat.fur),
        line: cat.line,
        line_width: 1.0,
        under: Box::new(nothing),
        over: Box::new(nothing),
        thin,
        accent: (cat.pad, cat.line),
        stop: rgb(0xE5485D),
        busy: Box::new(move |c, r, turn| wool(cat, c, r, turn)),
        beside: 0.0,
        charm: Box::new(move || paw_print(cat)),
        hand: Some((Box::new(move || paw(cat)), (16, 4))),
    }
    .set()
}

/// The pixel pointers of a grey-box PC.
fn hourglass(fill: Color, line: Color, accent: Color) -> Set {
    pixel::Look {
        arrow: pixel::ARROW,
        fill,
        line,
        thin: (BLACK, WHITE),
        accent: (accent, WHITE),
        stop: rgb(0xC00000),
        cross_out: false,
        busy: pixel::Busy::Hourglass,
    }
    .set()
}
/// The pixel pointers of Unix machines, with their wristwatch.
fn workstation(fill: Color, line: Color, accent: Color) -> Set {
    pixel::Look {
        arrow: pixel::SLIM_ARROW,
        fill,
        line,
        thin: (fill, line),
        accent: (accent, line),
        stop: fill,
        cross_out: true,
        busy: pixel::Busy::Watch,
    }
    .set()
}

type Draw = fn() -> Set;
/// Every package and its variants. The first variant stands for the package in lists.
const PACKAGES: &[(&str, &[(&str, Draw)])] = &[
    (
        "Classic",
        &[
            ("White", || {
                classic(Classic {
                    fill: WHITE,
                    line: BLACK,
                    ring: [rgb(0x0078D6), rgb(0x9ED9FF)],
                })
            }),
            ("Black", || {
                classic(Classic {
                    fill: BLACK,
                    line: WHITE,
                    ring: [rgb(0x2B2B2B), rgb(0xBDBDBD)],
                })
            }),
        ],
    ),
    (
        "Glass",
        &[
            ("Clear", || {
                glass(Glass {
                    glass: [WHITE, rgb(0xB9CCDD), rgb(0x2A3B4F)],
                    accent: rgb(0x1F8FE0),
                    ring: [rgb(0x39C0FF), rgb(0x0B4F94), rgb(0xD8FAFF)],
                })
            }),
            ("Smoke", || {
                glass(Glass {
                    glass: [rgb(0x7A8592), rgb(0x14181D), rgb(0xE9EEF3)],
                    accent: rgb(0x2F9E44),
                    ring: [rgb(0x7CF29A), rgb(0x0F5B2A), rgb(0xE4FFE9)],
                })
            }),
        ],
    ),
    (
        "Hourglass",
        &[
            ("White", || hourglass(WHITE, BLACK, rgb(0x008080))),
            ("Black", || hourglass(BLACK, WHITE, rgb(0x000080))),
            ("Hot dog", || {
                hourglass(rgb(0xFFE600), rgb(0xC00000), rgb(0xE00000))
            }),
        ],
    ),
    (
        "Orchard",
        &[
            ("Black", || {
                orchard(rgb(0x0A0A0A), WHITE, rgb(0x0A7AFF), (WHITE, BLACK))
            }),
            ("White", || {
                orchard(WHITE, rgb(0x1C1C1E), rgb(0x0A7AFF), (WHITE, rgb(0x1C1C1E)))
            }),
            ("Blueberry", || {
                orchard(rgb(0x1E6FE0), WHITE, rgb(0xFF7A1A), (WHITE, rgb(0x1E6FE0)))
            }),
        ],
    ),
    (
        "Workstation",
        &[
            ("Black", || workstation(BLACK, WHITE, rgb(0xB02020))),
            ("White", || workstation(WHITE, BLACK, rgb(0xB02020))),
            ("Green screen", || {
                workstation(rgb(0x062B12), rgb(0x3CFF6B), rgb(0x0B6B2A))
            }),
        ],
    ),
    (
        "Amber",
        &[
            ("Amber", || {
                amber(Amber {
                    fill: rgb(0xFF9E0F),
                    line: WHITE,
                    thin: (rgb(0xE07F00), WHITE),
                    accent: rgb(0x33302C),
                    dots: [rgb(0xFF9E0F), rgb(0x33302C)],
                })
            }),
            ("Night", || {
                amber(Amber {
                    fill: rgb(0x1B1B1F),
                    line: WHITE,
                    thin: (rgb(0x1B1B1F), WHITE),
                    accent: rgb(0xFF9E0F),
                    dots: [rgb(0x1B1B1F), rgb(0xA9A9B2)],
                })
            }),
            ("Ice", || {
                amber(Amber {
                    fill: WHITE,
                    line: rgb(0x1B1B1F),
                    thin: (rgb(0x1B1B1F), WHITE),
                    accent: rgb(0x2C8FD6),
                    dots: [WHITE, rgb(0x5FB4E8)],
                })
            }),
        ],
    ),
    (
        "Ruby",
        &[
            ("Ruby", || {
                gem(Gem {
                    light: rgb(0xFF3344),
                    deep: rgb(0x9C0016),
                    edge: rgb(0x5A000C),
                    accent: rgb(0xC80F24),
                    shine: [rgb(0xFFD9DC), rgb(0xFFC2C8)],
                })
            }),
            ("Sapphire", || {
                gem(Gem {
                    light: rgb(0x3D8BFF),
                    deep: rgb(0x06309C),
                    edge: rgb(0x03194F),
                    accent: rgb(0x1150C8),
                    shine: [rgb(0xDCEBFF), rgb(0xC2DBFF)],
                })
            }),
            ("Emerald", || {
                gem(Gem {
                    light: rgb(0x22CC77),
                    deep: rgb(0x00653A),
                    edge: rgb(0x00331D),
                    accent: rgb(0x078A4C),
                    shine: [rgb(0xD9FFEA), rgb(0xBDF7D6)],
                })
            }),
        ],
    ),
    (
        "Neon",
        &[
            ("Cyan", || neon(rgb(0x19F0FF), rgb(0xFF2BD6))),
            ("Pink", || neon(rgb(0xFF2BD6), rgb(0x19F0FF))),
            ("Lime", || neon(rgb(0x9DFF1F), rgb(0xFF8A1F))),
        ],
    ),
    (
        "Paws",
        &[
            ("Cream", || {
                paws(Cat {
                    fur: rgb(0xFFF3E0),
                    line: rgb(0x5B3A29),
                    pad: rgb(0xFF8FA3),
                    stripe: rgb(0xE8A15C),
                    wool: [rgb(0xF0668A), rgb(0xB93A60), rgb(0xFFC4D3)],
                })
            }),
            ("Black cat", || {
                paws(Cat {
                    fur: rgb(0x2B2830),
                    line: rgb(0xF4F0EC),
                    pad: rgb(0xFF9DB0),
                    stripe: rgb(0x4A4552),
                    wool: [rgb(0x5B8DEF), rgb(0x2F56A8), rgb(0xCFE0FF)],
                })
            }),
            ("Ginger", || {
                paws(Cat {
                    fur: rgb(0xF7A24B),
                    line: rgb(0x5E2F12),
                    pad: rgb(0xFFD3C2),
                    stripe: rgb(0xC9641B),
                    wool: [rgb(0x4DB08A), rgb(0x237255), rgb(0xCDF3E2)],
                })
            }),
        ],
    ),
];

/// The app's icon: the arrow on a teal tile.
fn app_icon(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let square = polygon(&[(6.0, 6.0), (26.0, 6.0), (26.0, 26.0), (6.0, 26.0)]);
    let pointer = arrow();
    let pointer: Shape = Rc::new(move |(x, y)| pointer(((x - 7.4) / 1.15, (y - 3.4) / 1.15)));
    let layers = [
        solid(&grown(square, 5.0), rgb(0x178C78)),
        outline(&pointer, rgb(0x052E26), 1.0),
        solid(&pointer, WHITE),
    ];
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut images = Vec::new();
    for size in sizes {
        images.push(paint(&layers, size).to_png()?);
    }
    let mut out = Vec::new();
    for v in [0u16, 1, sizes.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut offset = 6 + 16 * sizes.len();
    for (size, png) in sizes.iter().zip(&images) {
        // 0 stands for 256.
        out.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((png.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += png.len();
    }
    out.extend(images.concat());
    std::fs::write(folder.join("icon.ico"), out)?;
    std::fs::write(folder.join("icon.png"), &images[images.len() - 1])?;
    Ok(())
}

/// Each cursor at 64 px doubled, with its real 32 px self in the corner. Then the frames
/// of the busy cursor.
fn contact_sheet(cursors: &CursorSet, file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut img = image::RgbaImage::from_pixel(6 * 160, 560, image::Rgba([133, 140, 148, 255]));
    // The right half is light, to check that edges stand out there too.
    for (x, _, px) in img.enumerate_pixels_mut() {
        if x >= 480 {
            *px = image::Rgba([238, 240, 243, 255]);
        }
    }
    for (i, role) in Role::BY_USE.iter().enumerate() {
        let c = &cursors[role];
        let (x, y) = (i as i64 % 6 * 160, i as i64 / 6 * 160);
        let big = c.frame(64, 0).expect("drawn").to_image();
        let big = image::imageops::resize(&big, 128, 128, image::imageops::Nearest);
        image::imageops::overlay(&mut img, &big, x + 4, y + 4);
        let real = c.frame(32, 0).expect("drawn").to_image();
        image::imageops::overlay(&mut img, &real, x + 126, y + 126);
    }
    for i in 0..FRAMES {
        let frame = cursors[&Role::Wait].frame(64, i).expect("drawn").to_image();
        image::imageops::overlay(&mut img, &frame, i as i64 * 80 + 8, 488);
    }
    Ok(img.save(file)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [packages, assets, ..] = args.as_slice() else {
        return Err("give the packages folder and the assets folder".into());
    };
    let sheets = args.get(2);
    std::fs::create_dir_all(packages)?;
    let draw = |(name, looks): (&str, &[(&str, Draw)])| {
        let mut styles = looks.iter().map(|(look, draw)| {
            let cursors = draw().0;
            assert_eq!(cursors.len(), Role::ALL.len(), "every state is drawn");
            if let Some(folder) = sheets {
                let file = format!("{name}-{look}.png")
                    .to_lowercase()
                    .replace(' ', "-");
                contact_sheet(&cursors, &Path::new(folder).join(file)).expect("saved");
            }
            Style {
                name: (*look).into(),
                cursors,
            }
        });
        let first = styles.next().expect("each has a variant");
        let mut p = Package::named(name);
        p.author = "Beadpoint".into();
        p.license = "Personal use only".into();
        p.style_name = first.name;
        p.cursors = first.cursors;
        p.more_styles = styles.collect();
        let bytes = package::encode(&p).expect("the package is valid");
        println!("{name}: {} KB", bytes.len() / 1024);
        let file = format!("{}.{}", name.to_lowercase(), package::EXTENSION);
        std::fs::write(Path::new(packages).join(file), bytes).expect("saved");
    };
    // Four at a time, to leave the computer usable.
    let next = std::sync::Mutex::new(PACKAGES.iter());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(package) = { next.lock().expect("not poisoned").next() } {
                    draw(*package);
                }
            });
        }
    });
    app_icon(Path::new(assets))
}
