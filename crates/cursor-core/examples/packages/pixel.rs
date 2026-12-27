//! Sets in chunky pixels: no smoothing, every shape sits on a 32 x 32 grid.

use crate::{FRAMES, Set, shapes::*};
use cursor_core::Role;
use std::rc::Rc;

#[derive(Clone)]
struct Grid(Vec<Color>);

impl Grid {
    fn new() -> Self {
        Self(vec![CLEAR; 32 * 32])
    }
    fn get(&self, x: i32, y: i32) -> Color {
        if (0..32).contains(&x) && (0..32).contains(&y) {
            self.0[(y * 32 + x) as usize]
        } else {
            CLEAR
        }
    }
    fn set(&mut self, x: i32, y: i32, c: Color) {
        if (0..32).contains(&x) && (0..32).contains(&y) {
            self.0[(y * 32 + x) as usize] = c;
        }
    }
    /// Fill wherever `inside` says so, given the position from (cx, cy).
    fn area(mut self, (cx, cy): (i32, i32), c: Color, inside: impl Fn(i32, i32) -> bool) -> Self {
        for y in 0..32 {
            for x in 0..32 {
                if inside(x - cx, y - cy) {
                    self.set(x, y, c);
                }
            }
        }
        self
    }
    /// `o` is the fill, `x` the line colour.
    fn art(mut self, (x0, y0): (i32, i32), rows: &str, fill: Color, line: Color) -> Self {
        for (y, row) in rows.split_whitespace().enumerate() {
            for (x, c) in row.chars().enumerate() {
                let at = (x0 + x as i32, y0 + y as i32);
                match c {
                    'o' => self.set(at.0, at.1, fill),
                    'x' => self.set(at.0, at.1, line),
                    _ => {}
                }
            }
        }
        self
    }
    /// A one pixel line around everything drawn so far.
    fn lined(self, c: Color) -> Self {
        let mut out = self.clone();
        for y in 0..32 {
            for x in 0..32 {
                let near = [(1, 0), (-1, 0), (0, 1), (0, -1)];
                let near = near.map(|(dx, dy)| self.get(x + dx, y + dy)[3]);
                if self.get(x, y)[3] == 0.0 && near.iter().any(|a| *a > 0.0) {
                    out.set(x, y, c);
                }
            }
        }
        out
    }
    fn under(mut self, top: &Grid) -> Self {
        for (a, b) in self.0.iter_mut().zip(&top.0) {
            if b[3] > 0.0 {
                *a = *b;
            }
        }
        self
    }
    fn layers(self) -> Vec<Layer> {
        let anywhere: Shape = Rc::new(|_| 0.0);
        vec![inked(&anywhere, move |p, _| {
            self.get(p.0.floor() as i32, p.1.floor() as i32)
        })]
    }
}

pub const ARROW: &str = "
o............
oo...........
ooo..........
oooo.........
ooooo........
oooooo.......
ooooooo......
oooooooo.....
ooooooooo....
oooooooooo...
oooooo.......
oo.ooo.......
o...ooo......
....ooo......
.....ooo.....
.....ooo.....";
/// The same with a tail two pixels wide.
pub const SLIM_ARROW: &str = "
o............
oo...........
ooo..........
oooo.........
ooooo........
oooooo.......
ooooooo......
oooooooo.....
ooooooooo....
oooooooooo...
ooooo........
oo.oo........
o...oo.......
....oo.......
.....oo......
.....oo......";
const HAND: &str = "
....oo.........
....oo.........
....oo.........
....oo.........
....ooxoo......
....ooxooxoo...
....ooxooxooxoo
....ooxooxooxoo
oo..ooxooxooxoo
ooo.ooooooooooo
.oooooooooooooo
..ooooooooooooo
..ooooooooooooo
...oooooooooooo
...ooooooooooo.
....oooooooooo.
....ooooooooo..
....ooooooooo..";
const QUESTION: &str = "
.oooo.
oo..oo
oo..oo
....oo
...oo.
..oo..
..oo..
......
..oo..
..oo..";
const PIN: &str = "
.ooooo.
ooooooo
ooxxxoo
ooxxxoo
ooooooo
.ooooo.
..ooo..
..ooo..
...o...";
const PERSON: &str = "
..ooo..
.ooooo.
.ooooo.
..ooo..
.......
.ooooo.
ooooooo
ooooooo";

pub struct Look {
    pub arrow: &'static str,
    pub fill: Color,
    pub line: Color,
    pub thin: (Color, Color),
    pub accent: (Color, Color),
    pub stop: Color,
    /// An X, like the bare desktop of old Unix machines, instead of a road sign.
    pub cross_out: bool,
    pub busy: Busy,
}
#[derive(Clone, Copy)]
pub enum Busy {
    Hourglass,
    Watch,
}

/// Sand runs down, frame by frame.
fn hourglass(at: (i32, i32), w: i32, h: i32, turn: f32, look: &Look) -> Grid {
    let half = move |y: i32| (y.abs() as f32 / h as f32 * w as f32 * 1.5).min(w as f32) as i32;
    let sand = rgb(0xE0A030);
    let gone = (turn * (h - 2) as f32).round() as i32;
    let mut g = Grid::new()
        .area(at, look.fill, |x, y| y.abs() < h && x.abs() <= half(y))
        .area(at, sand, |x, y| {
            let top = y < 0 && y > -h + 1 + gone;
            let bottom = y > 0 && y >= h - 1 - gone;
            (top || bottom) && y.abs() < h && x.abs() <= (half(y) - 1).max(0)
        });
    if turn < 0.95 {
        g = g.area(at, sand, |x, y| x == 0 && (0..h).contains(&y));
    }
    g = g.lined(look.line);
    g = g.area(at, look.accent.0, |x, y| {
        (y.abs() == h || y.abs() == h + 1) && x.abs() <= w + 1
    });
    g.lined(look.line)
}

fn watch(at: (i32, i32), r: i32, turn: f32, look: &Look) -> Grid {
    let disc = |r: i32| move |x: i32, y: i32| x * x + y * y <= r * r + r;
    let strap = r / 2 + 1;
    let mut g = Grid::new()
        .area(at, look.fill, |x, y| x.abs() <= strap && y.abs() <= r + 5)
        .area(at, look.line, |x, y| {
            x.abs() < strap && (y.abs() == r + 3 || y.abs() == r + 2)
        })
        .area(at, look.fill, disc(r))
        .area(at, look.line, disc(r - 1));
    let mut hand = |length: i32, degrees: f32, c: Color| {
        for i in 0..=length {
            let (x, y) = on_circle((0.0, 0.0), i as f32, degrees);
            g.set(at.0 + x.round() as i32, at.1 + y.round() as i32, c);
        }
    };
    hand((r - 3).max(2) * 2 / 3, 60.0, look.fill);
    hand(r - 2, turn * 360.0, look.accent.0);
    g.lined(look.line)
}

impl Look {
    fn drawn(&self, at: (i32, i32), rows: &str) -> Grid {
        Grid::new()
            .art(at, rows, self.fill, self.line)
            .lined(self.line)
    }
    fn badge(&self, at: (i32, i32), rows: &str) -> Grid {
        let (fill, line) = self.accent;
        Grid::new().art(at, rows, fill, line).lined(line)
    }
    fn body(&self, inside: impl Fn(i32, i32) -> bool) -> Vec<Layer> {
        let g = Grid::new().area((16, 16), self.fill, inside);
        g.lined(self.line).layers()
    }
    fn thin(&self, inside: impl Fn(i32, i32) -> bool) -> Vec<Layer> {
        let g = Grid::new().area((16, 16), self.thin.0, inside);
        g.lined(self.thin.1).layers()
    }
    fn busy(&self, at: (i32, i32), small: bool, frame: usize) -> Grid {
        let turn = frame as f32 / FRAMES as f32;
        match (self.busy, small) {
            (Busy::Hourglass, false) => hourglass(at, 6, 9, turn, self),
            (Busy::Hourglass, true) => hourglass(at, 3, 5, turn, self),
            (Busy::Watch, false) => watch(at, 8, turn, self),
            (Busy::Watch, true) => watch(at, 5, turn, self),
        }
    }

    pub fn set(self) -> Set {
        let mut set = Set::default();
        let middle = (16, 16);
        let arrow = self.drawn((1, 1), self.arrow);
        let hand = self.drawn((5, 2), HAND);
        // Heads four pixels deep on a thin shaft.
        let across = |x: i32, y: i32, reach: i32| {
            let from_tip = reach - x.abs();
            from_tip >= 0 && (y == 0 || (from_tip <= 4 && y.abs() <= from_tip))
        };
        let slanted = |x: i32, y: i32| {
            let corner = |x: i32, y: i32| x >= -7 && y >= -7 && x + y <= -7;
            corner(x, y) || corner(-x, -y) || ((x - y).abs() <= 1 && x.abs().max(y.abs()) <= 6)
        };

        set.still(Role::Arrow, (1, 1), arrow.clone().layers());
        set.still(Role::Link, (9, 2), hand.clone().layers());
        set.still(
            Role::Text,
            middle,
            self.thin(|x, y| {
                (x == 0 && y.abs() <= 8) || (y.abs() == 9 && (1..=3).contains(&x.abs()))
            }),
        );
        set.moving(Role::Wait, middle, |i| {
            self.busy((16, 16), false, i).layers()
        });
        set.moving(Role::AppStarting, (1, 1), |i| {
            let at = if matches!(self.busy, Busy::Watch) {
                (22, 14)
            } else {
                (21, 9)
            };
            arrow.clone().under(&self.busy(at, true, i)).layers()
        });
        set.still(Role::SizeWe, middle, self.body(|x, y| across(x, y, 10)));
        set.still(Role::SizeNs, middle, self.body(|x, y| across(y, x, 10)));
        set.still(Role::SizeNwse, middle, self.body(slanted));
        set.still(Role::SizeNesw, middle, self.body(|x, y| slanted(-x, y)));
        set.still(
            Role::Move,
            middle,
            self.body(|x, y| across(x, y, 11) || across(y, x, 11)),
        );
        let stop = if self.cross_out {
            self.body(|x, y| (x.abs() - y.abs()).abs() <= 1 && x.abs().max(y.abs()) <= 8)
        } else {
            let g = Grid::new().area((16, 16), self.stop, |x, y| {
                let d = x * x + y * y;
                (42..=90).contains(&d) || (d < 42 && (x - y).abs() <= 1)
            });
            g.lined(self.accent.1).layers()
        };
        set.still(Role::Unavailable, middle, stop);
        set.still(
            Role::Crosshair,
            middle,
            self.thin(|x, y| (x == 0 || y == 0) && x.abs().max(y.abs()) <= 10 && (x, y) != (0, 0)),
        );
        let mark = self.badge((18, 3), QUESTION);
        set.still(Role::Help, (1, 1), arrow.under(&mark).layers());
        let pen = Grid::new()
            .area((2, 2), self.fill, |x, y| {
                (x - y).abs() <= 2 && (8..=34).contains(&(x + y))
            })
            .area((2, 2), self.line, |x, y| {
                let along = x + y;
                ((0..8).contains(&along) && (x - y).abs() <= along / 3)
                    || (along == 28 && (x - y).abs() <= 2)
            });
        set.still(Role::Pen, (2, 2), pen.lined(self.line).layers());
        set.still(
            Role::UpArrow,
            (16, 5),
            self.body(|x, y| {
                let from_tip = y + 11;
                (0..=5).contains(&from_tip) && x.abs() <= from_tip
                    || (x.abs() <= 1 && (0..=20).contains(&from_tip))
            }),
        );
        let pin = self.badge((20, 17), PIN);
        set.still(Role::Pin, (9, 2), hand.clone().under(&pin).layers());
        let person = self.badge((20, 18), PERSON);
        set.still(Role::Person, (9, 2), hand.under(&person).layers());
        set
    }
}
