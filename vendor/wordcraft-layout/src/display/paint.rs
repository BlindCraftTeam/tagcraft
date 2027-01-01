use super::{BezPath, Rect, Rgb, Spin};
use kurbo::{Affine, Point, Shape as _};

/// A gradient's stops: offset (0..1), colour, opacity.
type Stops = Vec<(f32, Rgb, f32)>;

/// How an area is painted: one colour or a gradient (page points), opacities 0..1.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Rgb, f32),
    /// A linear gradient from `p0` to `p1`; stops are (offset 0..1, colour, opacity).
    Linear {
        p0: (f32, f32),
        p1: (f32, f32),
        stops: Stops,
    },
    /// A circular gradient out from `c` to radius `r`; stops as [`Paint::Linear`]'s.
    Radial {
        c: (f32, f32),
        r: f32,
        stops: Stops,
    },
    /// TagCraft: a gradient out from the rectangle `inner` to `outer`: as rectangles, or as copies of
    /// `outline` (which lies in `outer`). `place` takes all of it to where it is painted.
    Outward {
        outline: Option<BezPath>,
        outer: kurbo::Rect,
        inner: kurbo::Rect,
        stops: Stops,
        place: Affine,
    },
    /// TagCraft: a gradient repeated over the area, each time in a place of its own.
    Tiles(Vec<(BezPath, Paint)>),
}

/// TagCraft: a part of what [`Paint::pieces`] gives, painted over those before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub path: BezPath,
    pub paint: Paint,
}

/// The colour and opacity of `stops` at `t`: blended, padded past the ends.
fn blend(stops: &[(f32, Rgb, f32)], t: f32) -> (Rgb, f32) {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else { return (Rgb::BLACK, 0.0) };
    let t = if t.is_finite() { t } else { 0.0 };
    let Some(i) = stops.iter().position(|s| s.0 >= t) else { return (last.1, last.2) };
    let Some(a) = i.checked_sub(1).and_then(|j| stops.get(j)) else { return (first.1, first.2) };
    let b = &stops[i];
    let f = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 0.0 };
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * f).round().clamp(0.0, 255.0) as u8;
    (Rgb(mix(a.1.0, b.1.0), mix(a.1.1, b.1.1), mix(a.1.2, b.1.2)), a.2 + (b.2 - a.2) * f)
}

fn at_of(p: (f32, f32)) -> Point {
    Point::new(f64::from(p.0), f64::from(p.1))
}

fn polygon(points: &[(f64, f64)]) -> BezPath {
    let mut path = BezPath::new();
    for (i, p) in points.iter().enumerate() {
        if i == 0 { path.move_to(*p) } else { path.line_to(*p) }
    }
    path.close_path();
    path
}

impl Paint {
    /// Opaque `c`.
    pub fn solid(c: Rgb) -> Paint {
        Paint::Solid(c, 1.0)
    }
    /// This paint with each of its colours and opacities changed by `to`.
    fn recoloured(&self, to: &dyn Fn(Rgb, f32) -> (Rgb, f32)) -> Paint {
        let all = |s: &Stops| -> Stops {
            s.iter()
                .map(|(o, c, x)| {
                    let (c, x) = to(*c, *x);
                    (*o, c, x)
                })
                .collect()
        };
        match self {
            Paint::Solid(c, x) => {
                let (c, x) = to(*c, *x);
                Paint::Solid(c, x)
            }
            Paint::Linear { p0, p1, stops } => Paint::Linear { p0: *p0, p1: *p1, stops: all(stops) },
            Paint::Radial { c, r, stops } => Paint::Radial { c: *c, r: *r, stops: all(stops) },
            Paint::Outward { outline, outer, inner, stops, place } => {
                Paint::Outward { outline: outline.clone(), outer: *outer, inner: *inner, stops: all(stops), place: *place }
            }
            Paint::Tiles(tiles) => Paint::Tiles(tiles.iter().map(|(area, p)| (area.clone(), p.recoloured(to))).collect()),
        }
    }
    /// This paint with every opacity times `a` (soft edges' bands).
    pub fn faded(&self, a: f32) -> Paint {
        self.recoloured(&|c, x| (c, x * a))
    }
    /// TagCraft: this paint this much lighter (above 0) or darker (below): the faces of a solid shape.
    pub fn shaded(&self, by: f32) -> Paint {
        let one = |v: u8| (if by < 0.0 { f32::from(v) * (1.0 + by) } else { f32::from(v) + (255.0 - f32::from(v)) * by }).round().clamp(0.0, 255.0) as u8;
        self.recoloured(&|c, x| (Rgb(one(c.0), one(c.1), one(c.2)), x))
    }
    /// TagCraft: this paint turned, mirrored or moved by `by`, which stretches nothing.
    fn placed(&self, by: Affine) -> Paint {
        let to = |p: (f32, f32)| {
            let p = by * at_of(p);
            (p.x as f32, p.y as f32)
        };
        match self {
            Paint::Solid(..) => self.clone(),
            Paint::Linear { p0, p1, stops } => Paint::Linear { p0: to(*p0), p1: to(*p1), stops: stops.clone() },
            Paint::Radial { c, r, stops } => Paint::Radial { c: to(*c), r: *r, stops: stops.clone() },
            Paint::Outward { outline, outer, inner, stops, place } => {
                Paint::Outward { outline: outline.clone(), outer: *outer, inner: *inner, stops: stops.clone(), place: by * *place }
            }
            Paint::Tiles(tiles) => Paint::Tiles(tiles.iter().map(|(area, p)| (by * area.clone(), p.placed(by))).collect()),
        }
    }
    /// TagCraft: what draws this paint, for one that is not a colour or a gradient a PDF has: areas
    /// painted one over the other, to be cut to what is painted; the last at a point is its colour
    /// there, so one that lets something through is drawn by its [`Self::veil`].
    pub fn pieces(&self) -> Option<Vec<Piece>> {
        /// How far one goes under the next, so that no line shows between them.
        const UNDER: f64 = 0.4;
        /// The copies of an outline a gradient is drawn in.
        const COPIES: usize = 96;
        match self {
            Paint::Solid(..) | Paint::Linear { .. } | Paint::Radial { .. } => None,
            Paint::Tiles(tiles) => Some(tiles.iter().map(|(path, paint)| Piece { path: path.clone(), paint: paint.clone() }).collect()),
            Paint::Outward { outline, outer: o, inner: i, stops, place } => {
                let (o, i) = (*o, *i);
                let mut out = Vec::new();
                let mut push = |path: BezPath, paint: Paint| out.push(Piece { path: *place * path, paint: paint.placed(*place) });
                let (first, last) = (blend(stops, 0.0), blend(stops, 1.0));
                // Past its end, as far as a line round the shape reaches.
                push(o.inset(o.width().max(o.height()) + 200.0).to_path(0.1), Paint::Solid(last.0, last.1));
                let Some(outline) = outline else {
                    if i.width() > 0.0 && i.height() > 0.0 {
                        push(i.inset(UNDER).to_path(0.1), Paint::Solid(first.0, first.1));
                    }
                    let mut side = |points: [(f64, f64); 4], p0: (f64, f64), p1: (f64, f64)| {
                        if at_of((p0.0 as f32, p0.1 as f32)).distance(at_of((p1.0 as f32, p1.1 as f32))) > 1e-3 {
                            let f = |p: (f64, f64)| (p.0 as f32, p.1 as f32);
                            push(polygon(&points), Paint::Linear { p0: f(p0), p1: f(p1), stops: stops.clone() });
                        }
                    };
                    // Above and below, reaching under those at the sides.
                    let u = UNDER;
                    side([(o.x0 - u, o.y0), (o.x1 + u, o.y0), (i.x1 + u, i.y0), (i.x0 - u, i.y0)], (i.x0, i.y0), (i.x0, o.y0));
                    side([(o.x0 - u, o.y1), (o.x1 + u, o.y1), (i.x1 + u, i.y1), (i.x0 - u, i.y1)], (i.x0, i.y1), (i.x0, o.y1));
                    side([(o.x0, o.y0), (i.x0, i.y0), (i.x0, i.y1), (o.x0, o.y1)], (i.x0, i.y0), (o.x0, i.y0));
                    side([(o.x1, o.y0), (i.x1, i.y0), (i.x1, i.y1), (o.x1, o.y1)], (i.x1, i.y0), (o.x1, i.y0));
                    return Some(out);
                };
                // Copies of the outline, each smaller than the last.
                let copy = |t: f64| {
                    let mix = |a: f64, b: f64| a + (b - a) * t;
                    let to = kurbo::Rect::new(mix(i.x0, o.x0), mix(i.y0, o.y0), mix(i.x1, o.x1), mix(i.y1, o.y1));
                    let (kx, ky) = (to.width() / o.width().max(1e-6), to.height() / o.height().max(1e-6));
                    Affine::new([kx, 0.0, 0.0, ky, to.x0 - o.x0 * kx, to.y0 - o.y0 * ky]) * outline.clone()
                };
                for k in (0..COPIES).rev() {
                    let (color, alpha) = blend(stops, (k as f32 + 0.5) / COPIES as f32);
                    push(copy((k + 1) as f64 / COPIES as f64), Paint::Solid(color, alpha));
                }
                Some(out)
            }
        }
    }
    /// TagCraft: a paint drawn in pieces that lets something through, as two that do not: its colours,
    /// and how much of them there is, in greys from none (black) to all (white).
    pub fn veil(&self) -> Option<(Paint, Paint)> {
        let Paint::Outward { stops, .. } = self else { return None };
        if stops.iter().all(|s| s.2 >= 1.0) {
            return None;
        }
        let grey = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u8;
        Some((self.recoloured(&|c, _| (c, 1.0)), self.recoloured(&|_, x| (Rgb(grey(x), grey(x), grey(x)), 1.0))))
    }
    /// Inset soft-edge paints. Solid bands composite to the fill's target opacity.
    pub fn soft_bands(&self, radius: f32) -> Vec<(f32, Paint)> {
        match self {
            Paint::Solid(color, alpha) => {
                let alpha = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
                wordcraft_doc::effects::bands(-radius, 0.0, alpha).into_iter().map(|(grow, band)| (grow, Paint::Solid(*color, band))).collect()
            }
            _ => wordcraft_doc::effects::bands(-radius, 0.0, 1.0).into_iter().map(|(grow, alpha)| (grow, self.faded(alpha))).collect(),
        }
    }
    /// The colour and opacity this paint gives the point (`x`, `y`): stops blended, padded past
    /// the ends.
    pub fn at(&self, x: f32, y: f32) -> (Rgb, f32) {
        match self {
            Paint::Solid(c, a) => (*c, *a),
            Paint::Linear { p0, p1, stops } => {
                let d = (p1.0 - p0.0, p1.1 - p0.1);
                blend(stops, ((x - p0.0) * d.0 + (y - p0.1) * d.1) / (d.0 * d.0 + d.1 * d.1).max(1e-6))
            }
            Paint::Radial { c, r, stops } => blend(stops, (x - c.0).hypot(y - c.1) / r.max(1e-6)),
            _ => {
                let p = at_of((x, y));
                let pieces = self.pieces().unwrap_or_default();
                pieces.iter().rev().find(|q| q.path.winding(p) != 0).map_or((Rgb::BLACK, 0.0), |q| q.paint.at(x, y))
            }
        }
    }
}

/// How shape fill `fill` paints the shape's frame `frame` (#1500). A linear gradient runs across
/// the frame at its angle (`scaled`: the angle of the frame squashed to a square); a path
/// gradient runs from the centre of its focus rectangle out to the farthest corner. `None` for no
/// fill.
///
/// TagCraft: a path gradient runs out as its path says: in circles, in rectangles or in copies of the
/// shape's `outline` (upstream drew them all in circles); one with an area of its own (`tileRect`)
/// fills that, repeated, mirrored or not, where it is smaller than the shape; and one that does not
/// turn with its shape lies upright in what a shape turned by `spin` covers.
pub fn paint_for(fill: &wordcraft_doc::fill::Fill, frame: Rect, outline: &dyn Fn() -> BezPath, spin: Spin) -> Option<Paint> {
    use wordcraft_doc::fill::{Fill, GradientFlip};
    let g = match fill.sanitized()? {
        Fill::Solid { color, transparency } => return Some(Paint::Solid(color, 1.0 - transparency / 100.0)),
        Fill::Gradient(g) => g,
    };
    let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
    let turn = Affine::new(spin.matrix(cx, cy).map(f64::from));
    let still = !g.rot_with_shape && !spin.is_identity();
    let shape = frame;
    let frame = if still { spin.bounds(frame) } else { frame };
    let outline = || if still { turn * outline() } else { outline() };
    // Where the gradient lies: the whole of the shape, unless it says.
    let whole = kurbo::Rect::new(f64::from(frame.x), f64::from(frame.y), f64::from(frame.right()), f64::from(frame.bottom()));
    let tile = g.tile.map(|t| inside(whole, t)).filter(|t| t.width() > 0.5 && t.height() > 0.5).unwrap_or(whole);
    let covers = tile.x0 <= whole.x0 + 0.01 && tile.y0 <= whole.y0 + 0.01 && tile.x1 >= whole.x1 - 0.01 && tile.y1 >= whole.y1 - 0.01;
    let paint = if covers {
        gradient(&g, whole, tile, shape, &outline)
    } else {
        let (fx, fy) = (matches!(g.flip, GradientFlip::X | GradientFlip::Xy), matches!(g.flip, GradientFlip::Y | GradientFlip::Xy));
        let one = gradient(&g, tile, tile, shape, &outline);
        // The tiles, counted from the first, that reach from one side of the shape to the other.
        let span = |lo: f64, hi: f64, from: f64, size: f64| ((lo - from) / size + 1e-6).floor() as i64..((hi - from) / size - 1e-6).ceil() as i64;
        let (across, down) = (span(whole.x0, whole.x1, tile.x0, tile.width()), span(whole.y0, whole.y1, tile.y0, tile.height()));
        const MOST: usize = 1024;
        if across.clone().count().saturating_mul(down.clone().count()) > MOST {
            one
        } else {
            let mut tiles = Vec::new();
            // Each reaches a little over the one before, so that no line shows between them.
            let over = if g.stops.iter().all(|s| s.transparency <= 0.0) { 0.3 } else { 0.0 };
            for (row, col) in down.flat_map(|r| across.clone().map(move |c| (r, c))) {
                let (mx, my) = (fx && col % 2 != 0, fy && row % 2 != 0);
                let c = tile.center();
                let mirror = Affine::translate(c.to_vec2()) * Affine::scale_non_uniform(if mx { -1.0 } else { 1.0 }, if my { -1.0 } else { 1.0 }) * Affine::translate(-c.to_vec2());
                let by = Affine::translate((col as f64 * tile.width(), row as f64 * tile.height())) * mirror;
                tiles.push((by * tile.inset(over).to_path(0.1), one.placed(by)));
            }
            Paint::Tiles(tiles)
        }
    };
    Some(if still { paint.placed(turn.inverse()) } else { paint })
}

/// `r` drawn in from its edges by `by` percent (left, top, right, bottom).
fn inside(r: kurbo::Rect, by: [f32; 4]) -> kurbo::Rect {
    let [l, t, right, b] = by.map(|v| f64::from(v) / 100.0);
    kurbo::Rect { x0: r.x0 + r.width() * l, y0: r.y0 + r.height() * t, x1: r.x1 - r.width() * right, y1: r.y1 - r.height() * b }
}

/// Gradient `g` over `area`, its focus reckoned in `frame`.
fn gradient(g: &wordcraft_doc::fill::Gradient, frame: kurbo::Rect, area: kurbo::Rect, shape: Rect, outline: &dyn Fn() -> BezPath) -> Paint {
    use wordcraft_doc::fill::{GradientKind, PathShape};
    let stops: Stops = g.stops.iter().map(|s| (s.pos / 100.0, s.color, 1.0 - s.transparency / 100.0)).collect();
    match g.kind {
        GradientKind::Linear { angle, scaled } => {
            let (s, c) = f64::from(angle).to_radians().sin_cos();
            // Scaled: the isolines of the square's gradient stretched with the frame.
            let (dx, dy) = if scaled && area.width() > 0.0 && area.height() > 0.0 { (c / area.width(), s / area.height()) } else { (c, s) };
            let len = dx.hypot(dy);
            let (dx, dy) = if len > 0.0 && len.is_finite() { (dx / len, dy / len) } else { (1.0, 0.0) };
            let half = (area.width() * dx.abs() + area.height() * dy.abs()) / 2.0;
            let m = area.center();
            Paint::Linear { p0: ((m.x - dx * half) as f32, (m.y - dy * half) as f32), p1: ((m.x + dx * half) as f32, (m.y + dy * half) as f32), stops }
        }
        GradientKind::Path { shape: path, focus } => {
            let f = inside(frame, focus);
            // Sides that pass each other meet halfway.
            let meet = |a: f64, b: f64| if a > b { ((a + b) / 2.0, (a + b) / 2.0) } else { (a, b) };
            let ((x0, x1), (y0, y1)) = (meet(f.x0, f.x1), meet(f.y0, f.y1));
            let inner = kurbo::Rect::new(x0, y0, x1, y1);
            let outward = |outline: Option<BezPath>, outer: kurbo::Rect| {
                // The gradient ends where it ends, on whichever side its focus is.
                let clamp = |v: f64, lo: f64, hi: f64| v.max(lo).min(hi);
                let inner = kurbo::Rect::new(
                    clamp(inner.x0, outer.x0, outer.x1),
                    clamp(inner.y0, outer.y0, outer.y1),
                    clamp(inner.x1, outer.x0, outer.x1),
                    clamp(inner.y1, outer.y0, outer.y1),
                );
                Paint::Outward { outline, outer, inner, stops: stops.clone(), place: Affine::IDENTITY }
            };
            match path {
                PathShape::Rect => outward(None, area),
                PathShape::Shape => {
                    let path = outline();
                    let own = path.bounding_box();
                    if path.elements().is_empty() || own.width() < 0.01 || own.height() < 0.01 || shape.w <= 0.0 {
                        outward(None, area)
                    } else {
                        outward(Some(path), own)
                    }
                }
                PathShape::Circle => {
                    let c = inner.center();
                    let corners = [(area.x0, area.y0), (area.x1, area.y0), (area.x0, area.y1), (area.x1, area.y1)];
                    let r = corners.iter().map(|p| c.distance(Point::from(*p))).fold(0.0, f64::max);
                    Paint::Radial { c: (c.x as f32, c.y as f32), r: (r as f32).max(0.01), stops }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    Solid,
    Dotted,
    Dashed,
    Double,
    /// Three thin lines side by side (a `triple` border).
    Triple,
    Wave,
    /// Word's border patterns (paragraph, cell and table borders): dots one width on, one off;
    /// dashes three on, one off; dash and dot.
    BorderDotted,
    BorderDashed,
    BorderDotDash,
    /// TagCraft: a dash and two dots.
    BorderDotDotDash,
}

impl Stroke {
    /// Dash and gap lengths, alternately, in line widths; `None` for the strokes that aren't
    /// dashed.
    pub fn dashes(self) -> Option<&'static [f32]> {
        match self {
            Stroke::Dotted => Some(&[1.0, 2.0]),
            Stroke::Dashed => Some(&[4.0, 2.0]),
            Stroke::BorderDotted => Some(&[1.0, 1.0]),
            Stroke::BorderDashed => Some(&[3.0, 1.0]),
            Stroke::BorderDotDash => Some(&[3.0, 1.0, 1.0, 1.0]),
            Stroke::BorderDotDotDash => Some(&[3.0, 1.0, 1.0, 1.0, 1.0, 1.0]),
            Stroke::Solid | Stroke::Double | Stroke::Triple | Stroke::Wave => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use wordcraft_doc::fill::{Fill, Gradient, GradientFlip, GradientKind, PathShape};
    use wordcraft_doc::wordart::GradStop;

    const RED: Rgb = Rgb(255, 0, 0);
    const BLUE: Rgb = Rgb(0, 0, 255);

    fn fade(kind: GradientKind, tile: Option<[f32; 4]>, flip: GradientFlip, rot_with_shape: bool, clear: f32) -> Fill {
        let stop = |pos, color| GradStop { pos, color, transparency: clear };
        Fill::Gradient(Arc::new(Gradient { stops: vec![stop(0.0, RED), stop(100.0, BLUE)], kind, tile, rot_with_shape, flip }))
    }

    fn paint(f: &Fill, spin: Spin) -> Paint {
        let round = || kurbo::Ellipse::new((50.0, 25.0), (50.0, 25.0), 0.0).to_path(0.01);
        paint_for(f, Rect::new(0.0, 0.0, 100.0, 50.0), &round, spin).unwrap()
    }

    fn near(a: (Rgb, f32), b: Rgb) -> bool {
        a.0.0.abs_diff(b.0) < 12 && a.0.2.abs_diff(b.2) < 12
    }

    #[test]
    fn fades_run_out_as_their_path_says() {
        let middle = [50.0; 4];
        for clear in [0.0, 40.0] {
            let of = |shape| paint(&fade(GradientKind::Path { shape, focus: middle }, None, GradientFlip::None, true, clear), Spin::default());
            let (square, round) = (of(PathShape::Rect), of(PathShape::Shape));
            for p in [&square, &round] {
                assert!(near(p.at(50.0, 25.1), RED) && near(p.at(50.0, 0.4), BLUE) && near(p.at(0.8, 25.1), BLUE), "{:?}", p.at(50.0, 25.1));
                assert!(near(p.at(75.0, 25.1), Rgb(128, 0, 128)));
                assert!((p.at(75.0, 25.1).1 - (1.0 - clear / 100.0)).abs() < 1e-3);
            }
            // Off the middle, a rectangle's corner is as far along as its sides; an ellipse is further.
            assert!(near(square.at(75.0, 37.2), Rgb(128, 0, 128)) && round.at(75.0, 37.2).0.0 < 100);
        }
        // From a corner.
        let corner = paint(&fade(GradientKind::Path { shape: PathShape::Rect, focus: [100.0, 100.0, 0.0, 0.0] }, None, GradientFlip::None, true, 0.0), Spin::default());
        assert!(near(corner.at(99.5, 49.7), RED) && near(corner.at(0.3, 40.0), BLUE) && near(corner.at(50.0, 45.0), Rgb(128, 0, 128)));
    }

    #[test]
    fn fades_with_an_area_of_their_own_repeat() {
        let across = GradientKind::Linear { angle: 0.0, scaled: false };
        // The left half, twice; then mirrored.
        let half = Some([0.0, 0.0, 50.0, 0.0]);
        let plain = paint(&fade(across, half, GradientFlip::None, true, 0.0), Spin::default());
        let mirrored = paint(&fade(across, half, GradientFlip::X, true, 0.0), Spin::default());
        assert!(near(plain.at(2.0, 25.0), RED) && near(plain.at(48.5, 25.0), BLUE) && near(plain.at(52.0, 25.0), RED));
        assert!(near(mirrored.at(48.5, 25.0), BLUE) && near(mirrored.at(51.5, 25.0), BLUE) && near(mirrored.at(98.5, 25.0), RED));
        // Twice as wide as the shape: only half of it shows.
        let wide = paint(&fade(across, Some([0.0, 0.0, -100.0, 0.0]), GradientFlip::None, true, 0.0), Spin::default());
        assert!(near(wide.at(99.5, 25.0), Rgb(128, 0, 128)));
    }

    #[test]
    fn a_fade_that_does_not_turn_stays_upright() {
        let down = GradientKind::Linear { angle: 90.0, scaled: false };
        let quarter = Spin::new(90.0, false, false);
        let turns = paint(&fade(down, None, GradientFlip::None, true, 0.0), quarter);
        let stays = paint(&fade(down, None, GradientFlip::None, false, 0.0), quarter);
        // On the page the shape's left end is at the top.
        assert!(near(turns.at(50.0, 0.5), RED) && near(stays.at(0.5, 25.0), RED) && near(stays.at(99.5, 25.0), BLUE));
    }

    #[test]
    fn hostile_fades_are_drawn_or_left_out() {
        for tile in [[f32::NAN; 4], [1000.0; 4], [-1000.0; 4], [49.9999; 4], [100.0, 0.0, 0.0, 0.0]] {
            for shape in [PathShape::Rect, PathShape::Shape, PathShape::Circle] {
                let f = fade(GradientKind::Path { shape, focus: tile }, Some(tile), GradientFlip::Xy, false, 10.0);
                let p = paint_for(&f, Rect::new(0.0, 0.0, 0.0, 1e6), &BezPath::new, Spin::new(33.0, true, false)).unwrap();
                assert!(p.pieces().is_none_or(|p| p.len() <= 1024));
            }
        }
    }
}
