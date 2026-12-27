//! Shapes as distance functions, and layers that colour them. Units: a 32 x 32 cursor.

use cursor_core::Bitmap;
use std::rc::Rc;

pub type P = (f32, f32);
pub type Color = [f32; 4];
/// Distance to the edge, negative inside.
pub type Shape = Rc<dyn Fn(P) -> f32>;

/// Paints every point, given the point and its distance to some shape.
pub struct Layer {
    shape: Shape,
    ink: Box<dyn Fn(P, f32) -> Color>,
}

pub const CLEAR: Color = [0.0; 4];

pub const fn rgb(hex: u32) -> Color {
    [
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
        1.0,
    ]
}
pub fn alpha(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], c[3] * a]
}
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

// ---- layers ----

pub fn inked(shape: &Shape, ink: impl Fn(P, f32) -> Color + 'static) -> Layer {
    Layer {
        shape: shape.clone(),
        ink: Box::new(ink),
    }
}
pub fn solid(shape: &Shape, color: Color) -> Layer {
    inked(shape, move |_, d| if d <= 0.0 { color } else { CLEAR })
}
/// A line around the outside.
pub fn outline(shape: &Shape, color: Color, width: f32) -> Layer {
    inked(
        shape,
        move |_, d| {
            if d > 0.0 && d <= width { color } else { CLEAR }
        },
    )
}
/// Light (or shade) fading out over `width`.
pub fn glow(shape: &Shape, color: Color, width: f32) -> Layer {
    inked(shape, move |_, d| {
        let t = (1.0 - d.max(0.0) / width).max(0.0);
        alpha(color, t * t)
    })
}

// ---- shapes ----

fn to_segment((x, y): P, a: P, b: P) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let along = ((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy).max(1e-6);
    let t = along.clamp(0.0, 1.0);
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
}

pub fn polygon(points: &[P]) -> Shape {
    let points = points.to_vec();
    Rc::new(move |p| {
        let (mut distance, mut inside) = (f32::MAX, false);
        let mut a = points[points.len() - 1];
        for &b in &points {
            distance = distance.min(to_segment(p, a, b));
            let crosses = (a.1 > p.1) != (b.1 > p.1);
            if crosses && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                inside = !inside;
            }
            a = b;
        }
        if inside { -distance } else { distance }
    })
}
/// A round-ended line through some points.
pub fn line(points: &[P], width: f32) -> Shape {
    let points = points.to_vec();
    Rc::new(move |p| {
        let near = points.windows(2).map(|w| to_segment(p, w[0], w[1]));
        near.fold(f32::MAX, f32::min) - width / 2.0
    })
}
pub fn circle(center: P, radius: f32) -> Shape {
    Rc::new(move |p| (p.0 - center.0).hypot(p.1 - center.1) - radius)
}
pub fn ring(center: P, radius: f32, width: f32) -> Shape {
    let edge = circle(center, radius);
    Rc::new(move |p| edge(p).abs() - width / 2.0)
}
/// Part of a circle; angles in degrees, clockwise from the top.
pub fn arc(center: P, radius: f32, width: f32, from: f32, sweep: f32) -> Shape {
    let points: Vec<P> = (0..=16)
        .map(|i| on_circle(center, radius, from + sweep * i as f32 / 16.0))
        .collect();
    line(&points, width)
}
pub fn on_circle(center: P, radius: f32, degrees: f32) -> P {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (center.0 + sin * radius, center.1 - cos * radius)
}
/// Degrees clockwise from the top, 0 to 360.
pub fn angle(center: P, p: P) -> f32 {
    let a = (p.0 - center.0).atan2(center.1 - p.1).to_degrees();
    a.rem_euclid(360.0)
}
pub fn union(shapes: &[Shape]) -> Shape {
    let shapes = shapes.to_vec();
    Rc::new(move |p| shapes.iter().map(|s| s(p)).fold(f32::MAX, f32::min))
}
/// Bigger by `by`, with round corners.
pub fn grown(shape: Shape, by: f32) -> Shape {
    Rc::new(move |p| shape(p) - by)
}
pub fn moved(shape: &Shape, dx: f32, dy: f32) -> Shape {
    let shape = shape.clone();
    Rc::new(move |p| shape((p.0 - dx, p.1 - dy)))
}

// ---- painting ----

/// Smooth edges come from averaging many points in each pixel.
pub fn paint(layers: &[Layer], size: u32) -> Bitmap {
    const N: i32 = 6;
    let mut out = Bitmap::new(size);
    let unit = 32.0 / size as f32;
    for y in 0..size as i32 {
        for x in 0..size as i32 {
            // Colours are multiplied by their opacity while they are being added up.
            let mut sum = CLEAR;
            for i in 0..N * N {
                let at = |v: i32, sub: i32| (v as f32 + (sub as f32 + 0.5) / N as f32) * unit;
                let p = (at(x, i % N), at(y, i / N));
                let mut dot = CLEAR;
                for l in layers {
                    let [r, g, b, a] = (l.ink)(p, (l.shape)(p));
                    if a > 0.0 {
                        let top = [r * a, g * a, b * a, a];
                        (0..4).for_each(|k| dot[k] = top[k] + dot[k] * (1.0 - a));
                    }
                }
                (0..4).for_each(|k| sum[k] += dot[k]);
            }
            let a = sum[3] / (N * N) as f32;
            if a > 1.0 / 255.0 {
                let [r, g, b] = [0, 1, 2].map(|k| (sum[k] / sum[3] * 255.0).round() as u8);
                out.set(x, y, [r, g, b, (a * 255.0).round() as u8]);
            }
        }
    }
    out
}
