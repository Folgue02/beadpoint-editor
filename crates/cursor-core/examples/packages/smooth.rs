//! Sets with smooth edges: the same seventeen drawings, dressed by a [`Look`].

use crate::{FRAMES, Set, shapes::*};
use cursor_core::Role;
use std::rc::Rc;

type Layers = Vec<Layer>;
type Hand = (Box<dyn Fn() -> Layers>, (u32, u32));
type Busy = Box<dyn Fn(P, f32, f32) -> Layers>;

pub struct Look {
    pub arrow: Shape,
    /// Rounds the corners of everything else.
    pub round: f32,
    pub fill: Rc<dyn Fn(P) -> Color>,
    pub line: Color,
    pub line_width: f32,
    /// Drawn under every shape: its shadow or glow.
    pub under: Box<dyn Fn(&Shape) -> Layers>,
    /// Drawn over every filled shape, such as a shine.
    pub over: Box<dyn Fn(&Shape) -> Layers>,
    /// Fill and line of the text and precision cursors.
    pub thin: (Color, Color),
    /// Fill and line of the question mark, pin and person.
    pub accent: (Color, Color),
    pub stop: Color,
    /// Centre, radius, and how far round from 0 to 1.
    pub busy: Busy,
    /// How far down the things beside the arrow go, to clear a wide arrow.
    pub beside: f32,
    /// Something extra next to the arrow.
    pub charm: Box<dyn Fn() -> Layers>,
    /// A hand of its own, and its hotspot.
    pub hand: Option<Hand>,
}

pub fn nothing(_: &Shape) -> Layers {
    vec![]
}

fn turned(points: &[P], degrees: f32) -> Vec<P> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let turn = |(x, y): &P| (16.0 + x * cos - y * sin, 16.0 + x * sin + y * cos);
    points.iter().map(turn).collect()
}
/// Points to both sides; `reach` is from the middle to each tip.
fn double_arrow(reach: f32, degrees: f32) -> Shape {
    let (neck, head, shaft) = (reach - 4.6, 4.4, 1.2);
    let points = [
        (-reach, 0.0),
        (-neck, -head),
        (-neck, -shaft),
        (neck, -shaft),
        (neck, -head),
        (reach, 0.0),
        (neck, head),
        (neck, shaft),
        (-neck, shaft),
        (-neck, head),
    ];
    polygon(&turned(&points, degrees))
}
fn finger(x: f32, top: f32) -> Shape {
    line(&[(x, top), (x, 17.0)], 3.4)
}

impl Look {
    fn dressed(
        &self,
        shape: &Shape,
        fill: impl Fn(P) -> Color + 'static,
        line: Color,
        width: f32,
    ) -> Layers {
        let mut out = (self.under)(shape);
        out.push(outline(shape, line, width));
        out.push(inked(
            shape,
            move |p, d| if d <= 0.0 { fill(p) } else { CLEAR },
        ));
        out
    }
    fn body(&self, shape: &Shape) -> Layers {
        let fill = self.fill.clone();
        let mut out = self.dressed(shape, move |p| fill(p), self.line, self.line_width);
        out.extend((self.over)(shape));
        out
    }
    fn rounded(&self, shape: Shape) -> Layers {
        self.body(&grown(shape, self.round))
    }
    fn thin(&self, lines: &[Shape]) -> Layers {
        let (fill, line) = self.thin;
        self.dressed(&union(lines), move |_| fill, line, 1.0)
    }
    fn badge(&self, shape: &Shape) -> Layers {
        let (fill, line) = self.accent;
        self.dressed(shape, move |_| fill, line, 1.0)
    }

    fn arrow_with(&self, more: Layers) -> Layers {
        let mut out = self.body(&self.arrow);
        out.extend(more);
        out
    }

    fn hand_with(&self, more: Layers) -> Layers {
        let mut out = if let Some((draw, _)) = &self.hand {
            draw()
        } else {
            let palm = polygon(&[
                (7.4, 14.6),
                (21.0, 14.6),
                (21.0, 19.5),
                (19.0, 23.0),
                (19.0, 25.5),
                (9.6, 25.5),
                (9.6, 23.4),
                (6.4, 19.0),
            ]);
            let whole = union(&[
                finger(9.2, 3.6),
                finger(12.8, 9.8),
                finger(16.2, 10.6),
                finger(19.4, 11.8),
                palm,
                line(&[(4.4, 14.4), (8.4, 19.4)], 3.4),
            ]);
            let mut hand = self.body(&whole);
            for (x, top) in [(11.0, 10.4), (14.5, 11.0), (17.8, 12.0)] {
                hand.push(solid(&line(&[(x, top), (x, 16.0)], 0.7), self.line));
            }
            hand
        };
        out.extend(more);
        out
    }

    fn pen(&self) -> Layers {
        let body = [
            (2.0, 2.0),
            (7.6, 4.0),
            (22.0, 18.4),
            (18.4, 22.0),
            (4.0, 7.6),
        ];
        let mut out = self.body(&polygon(&body));
        let tip = polygon(&[(2.0, 2.0), (4.8, 3.0), (3.0, 4.8)]);
        out.push(solid(&tip, self.line));
        for ends in [[(4.6, 7.4), (7.4, 4.6)], [(15.4, 18.2), (18.2, 15.4)]] {
            out.push(solid(&line(&ends, 0.8), self.line));
        }
        out
    }

    pub fn set(self) -> Set {
        let mut set = Set::default();
        let middle = (16, 16);
        let hand = self.hand.as_ref().map_or((9, 2), |h| h.1);
        let down = self.beside;
        let turn = |frame: usize| frame as f32 / FRAMES as f32;

        set.still(Role::Arrow, (1, 1), self.arrow_with((self.charm)()));
        set.still(Role::Link, hand, self.hand_with(vec![]));
        let serif = |x: f32, y: f32, bend: f32| {
            line(
                &[(16.0 + x * 3.4, y), (16.0 + x * 1.4, y), (16.0, y + bend)],
                1.4,
            )
        };
        let bars = [
            line(&[(16.0, 7.0), (16.0, 25.0)], 1.4),
            serif(-1.0, 6.0, 1.2),
            serif(1.0, 6.0, 1.2),
            serif(-1.0, 26.0, -1.2),
            serif(1.0, 26.0, -1.2),
        ];
        set.still(Role::Text, middle, self.thin(&bars));
        set.moving(Role::Wait, middle, |i| {
            (self.busy)((16.0, 16.0), 9.0, turn(i))
        });
        set.moving(Role::AppStarting, (1, 1), |i| {
            let mut beside = (self.charm)();
            beside.extend((self.busy)((21.8, 8.5 + down), 5.0, turn(i)));
            self.arrow_with(beside)
        });
        for (role, degrees) in [
            (Role::SizeWe, 0.0),
            (Role::SizeNs, 90.0),
            (Role::SizeNwse, 45.0),
            (Role::SizeNesw, -45.0),
        ] {
            set.still(role, middle, self.rounded(double_arrow(11.5, degrees)));
        }
        let both = union(&[double_arrow(12.5, 0.0), double_arrow(12.5, 90.0)]);
        set.still(Role::Move, middle, self.rounded(both));

        let sign = union(&[
            ring((16.0, 16.0), 8.5, 3.0),
            line(&[(10.3, 10.3), (21.7, 21.7)], 3.0),
        ]);
        let stop = self.stop;
        let sign = self.dressed(&sign, move |_| stop, self.accent.1, 1.0);
        set.still(Role::Unavailable, middle, sign);

        let cross = [
            line(&[(16.0, 6.0), (16.0, 26.0)], 1.4),
            line(&[(6.0, 16.0), (26.0, 16.0)], 1.4),
        ];
        set.still(Role::Crosshair, middle, self.thin(&cross));

        let hook = [
            (17.4, 6.2),
            (18.2, 4.2),
            (20.4, 3.2),
            (22.6, 4.0),
            (23.4, 6.0),
            (22.6, 8.0),
            (20.8, 9.4),
            (20.4, 11.6),
        ];
        let mark = union(&[line(&hook, 2.4), circle((20.4, 15.4), 1.5)]);
        let mark = self.badge(&moved(&mark, 0.6, down));
        set.still(Role::Help, (1, 1), self.arrow_with(mark));
        set.still(Role::Pen, (2, 2), self.pen());

        let up = polygon(&[
            (16.0, 3.0),
            (21.6, 9.6),
            (17.4, 9.6),
            (17.4, 26.0),
            (14.6, 26.0),
            (14.6, 9.6),
            (10.4, 9.6),
        ]);
        set.still(Role::UpArrow, (16, 3), self.rounded(up));

        let point = polygon(&[(21.8, 22.6), (28.2, 22.6), (25.0, 29.6)]);
        let mut pin = self.badge(&union(&[circle((25.0, 21.0), 3.6), point]));
        pin.push(solid(&circle((25.0, 21.0), 1.4), self.accent.1));
        set.still(Role::Pin, hand, self.hand_with(pin));
        let body = polygon(&[
            (21.0, 29.8),
            (21.4, 26.8),
            (23.2, 25.2),
            (26.8, 25.2),
            (28.6, 26.8),
            (29.0, 29.8),
        ]);
        let person = self.badge(&union(&[circle((25.0, 21.2), 2.6), body]));
        set.still(Role::Person, hand, self.hand_with(person));
        set
    }
}
