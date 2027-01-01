//! Curves as straight pieces: the document model's freeforms have only lines. The readers of .docx
//! and .doc files draw the same curves, so both use these.

use std::f64::consts::{FRAC_PI_2, TAU};

pub type Pt = [f64; 2];

/// How far a quarter circle's control points are from its ends, as a part of the radius.
const QUARTER: f64 = 0.552_284_749_8;

/// How many pieces each curve of a shape is drawn with: a shape of very many curves has small ones.
pub fn per_curve(curves: usize) -> usize {
    match curves {
        0..=200 => 24,
        201..=500 => 8,
        501..=2000 => 4,
        _ => 2,
    }
}

/// The curve from `from` to `to` with two control points; the points after the first.
pub fn curve(from: Pt, c1: Pt, c2: Pt, to: Pt, steps: usize) -> impl Iterator<Item = Pt> {
    (1..=steps).map(move |step| {
        let t = step as f64 / steps as f64;
        let u = 1.0 - t;
        let at = |i: usize| u * u * u * from[i] + 3.0 * u * u * t * c1[i] + 3.0 * u * t * t * c2[i] + t * t * t * to[i];
        [at(0), at(1)]
    })
}

/// The two control points that draw a curve given with one.
pub fn with_two(from: Pt, control: Pt, to: Pt) -> [Pt; 2] {
    [from, to].map(|p| [p[0] + (control[0] - p[0]) * 2.0 / 3.0, p[1] + (control[1] - p[1]) * 2.0 / 3.0])
}

/// The control points of a quarter of an ellipse between two points, leaving the first along the
/// page's width or its height.
pub fn quarter(from: Pt, to: Pt, along_width: bool) -> [Pt; 2] {
    let corner = if along_width { [to[0], from[1]] } else { [from[0], to[1]] };
    [from, to].map(|p| [p[0] + QUARTER * (corner[0] - p[0]), p[1] + QUARTER * (corner[1] - p[1])])
}

/// Part of an ellipse. Angles are in radians and go clockwise on the page from the ellipse's right
/// end; `sweep` below zero goes the other way.
fn arc(centre: Pt, radii: Pt, from: f64, sweep: f64, steps: usize) -> Vec<Pt> {
    let pieces = ((sweep.abs() / FRAC_PI_2 * steps as f64).ceil() as usize).clamp(1, 4 * steps);
    let at = |i: usize| from + sweep * i as f64 / pieces as f64;
    (0..=pieces).map(|i| [centre[0] + radii[0] * at(i).cos(), centre[1] + radii[1] * at(i).sin()]).collect()
}

/// Part of an ellipse given by the angles it starts and stops at, in degrees, clockwise on the page.
/// An angle is that of the line from the centre, which meets an ellipse that is no circle at another
/// place than a circle's.
pub fn arc_between(centre: Pt, radii: Pt, start: f64, stop: f64, steps: usize) -> Vec<Pt> {
    let on_ellipse = |degrees: f64| (degrees.to_radians().sin() * radii[0]).atan2(degrees.to_radians().cos() * radii[1]);
    let whole = (stop - start).rem_euclid(360.0) == 0.0;
    let sweep = match (on_ellipse(stop) - on_ellipse(start)).rem_euclid(TAU) {
        part if whole || part == 0.0 => TAU,
        part => part,
    };
    arc(centre, radii, on_ellipse(start), sweep, steps)
}

/// Part of the ellipse inside a box (two corners), from where the line from its centre to one point
/// meets it to where the line to another does, clockwise on the page or against it. `None` for a box
/// with no room in it.
pub fn arc_in_box(corners: [Pt; 2], mut from: Pt, mut to: Pt, clockwise: bool, steps: usize) -> Option<Vec<Pt>> {
    let [a, b] = corners;
    let centre = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let radii = [(b[0] - a[0]).abs() / 2.0, (b[1] - a[1]).abs() / 2.0];
    if radii[0] <= 0.0 || radii[1] <= 0.0 {
        return None;
    }
    // a box turned over one way turns the ellipse over
    if (a[0] > b[0]) != (a[1] > b[1]) {
        std::mem::swap(&mut from, &mut to);
    }
    let angle = |p: Pt| ((p[1] - centre[1]) * radii[0]).atan2((p[0] - centre[0]) * radii[1]);
    let (start, stop) = (angle(from), angle(to));
    let far = |v: f64| match v.rem_euclid(TAU) {
        0.0 => TAU,
        part => part,
    };
    let sweep = if clockwise { far(stop - start) } else { -far(start - stop) };
    Some(arc(centre, radii, start, sweep, steps))
}
