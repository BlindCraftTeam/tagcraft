//! TagCraft: a freeform shape's geometry ([MS-ODRAW] §2.3.6: `pVertices`, `pSegmentInfo`,
//! `shapePath` and the `geoLeft`…`geoBottom` coordinate space), as the document model's paths of
//! straight lines. Logos and diagrams drawn in Word are groups of these.
//!
//! How parts of ellipses turn is as LibreOffice draws them: [MS-ODRAW] names the segments, and a
//! document with each of them, saved as Word 97-2003 by LibreOffice, was the measure.
//!
//! The model fills each path by itself, so a path and the holes in it (the counter of a letter)
//! are joined into one ([`word_shapes::with_holes`]), which the layout takes apart to draw.

use craft_wordmodel::freeform::{FreePath, Freeform, MAX_PATHS, MAX_POINTS};
use word_shapes::guides::{self, Guide};
use word_shapes::pieces;

use crate::officeart::Props;

/// Most points and path segments read from one shape.
pub(crate) const MAX_VERTICES: usize = 200_000;
/// Most paths read from one shape: more than one freeform keeps, so such a shape is several.
const MAX_SHAPE_PATHS: usize = 8 * MAX_PATHS;
/// A point this far out is no place. From 0x80000000 on it stands for one of the shape's guides.
const NO_PLACE: i32 = 0x4000_0000;
const GUIDES: std::ops::RangeInclusive<u32> = 0x8000_0000..=0x8000_007F;
/// Largest measure the document model keeps of a freeform's room. Word 2007 and later write a shape's
/// points in 914400ths of an inch, which are more for all but a small shape.
const MAX_ROOM: f32 = 1.0e5;

/// The shape's points, taken in turn: as places in the shape's own space, or as the bare numbers
/// an ellipse's size and angles are given in.
struct Points<'a> {
    left: f64,
    top: f64,
    rest: std::slice::Iter<'a, [i32; 2]>,
}

impl Points<'_> {
    fn raw(&mut self) -> Option<[i32; 2]> {
        self.rest.next().copied()
    }
    fn pt(&mut self) -> Option<[f32; 2]> {
        self.raw().map(|[x, y]| [(x as f64 - self.left) as f32, (y as f64 - self.top) as f32])
    }
}

/// An angle of an ellipse, in degrees: a whole number as LibreOffice writes it, or the fixed
/// point number (16 bits after the point) Word writes, which is told by its size.
fn degrees(v: i32) -> (f64, bool) {
    if v.unsigned_abs() >= 0x1_0000 { (v as f64 / 65536.0, true) } else { (v as f64, false) }
}

/// A point as the shapes crate takes it.
fn wide(p: [f32; 2]) -> pieces::Pt {
    p.map(f64::from)
}

/// Points of the shapes crate as the document model keeps them.
fn narrow(pts: impl IntoIterator<Item = pieces::Pt>) -> impl Iterator<Item = [f32; 2]> {
    pts.into_iter().map(|p| p.map(|v| v as f32))
}

/// The elements of an `IMsoArray` (`nElems`, `nElemsAlloc`, `cbElem`, then the elements), and
/// their size. A `cbElem` of 0xFFF0 means elements of four bytes.
pub(crate) fn array(data: &[u8]) -> Option<(usize, &[u8])> {
    let n = u16::from_le_bytes([*data.first()?, *data.get(1)?]) as usize;
    let size = element_size(u16::from_le_bytes([*data.get(4)?, *data.get(5)?]));
    let body = data.get(6..)?;
    let n = n.min(MAX_VERTICES).min(body.len().checked_div(size)?);
    Some((size, body.get(..n * size)?))
}

/// The size of an array's elements from its `cbElem`: a negative one is its quarter, made positive.
pub(crate) fn element_size(cb: u16) -> usize {
    let signed = cb as i16;
    if signed < 0 { (signed.unsigned_abs() as usize) >> 2 } else { cb as usize }
}

/// The points of a `pVertices` array: two 16-bit or two 32-bit numbers each.
pub(crate) fn points(data: &[u8]) -> Vec<[i32; 2]> {
    let Some((size, body)) = array(data) else { return Vec::new() };
    let i16_at = |b: &[u8], at: usize| b.get(at..at + 2).map(|v| i16::from_le_bytes([v[0], v[1]]) as i32);
    let i32_at = |b: &[u8], at: usize| b.get(at..at + 4).and_then(|v| v.try_into().ok()).map(i32::from_le_bytes);
    match size {
        4 => body.chunks_exact(4).filter_map(|c| Some([i16_at(c, 0)?, i16_at(c, 2)?])).collect(),
        8 => body.chunks_exact(8).filter_map(|c| Some([i32_at(c, 0)?, i32_at(c, 4)?])).collect(),
        _ => Vec::new(),
    }
}

/// The guides of a `pGuides` array.
pub(crate) fn formulas(data: &[u8]) -> Vec<Option<Guide>> {
    match array(data) {
        Some((8, body)) => body.as_chunks::<8>().0.iter().map(|&[a, b, c, d, e, f, g, h]| Guide::from_sg([[a, b], [c, d], [e, f], [g, h]].map(u16::from_le_bytes))).collect(),
        _ => Vec::new(),
    }
}

/// The shape's points, those that stand for a guide as what it comes to.
fn placed(p: &Props, frame: guides::Frame) -> Vec<[i32; 2]> {
    if !p.vertices.iter().flatten().any(|v| GUIDES.contains(&(*v as u32))) {
        return p.vertices.clone();
    }
    let adjust = p.adjust.map(|v| f64::from(v.unwrap_or(0)));
    let known = guides::values(&p.guides, &adjust, frame);
    let of = |v: i32| if GUIDES.contains(&(v as u32)) { known.get((v as u32 & 0x7F) as usize).map_or(v, |g| *g as i32) } else { v };
    p.vertices.iter().map(|pt| pt.map(of)).collect()
}

/// The entries of a `pSegmentInfo` array.
pub(crate) fn segments(data: &[u8]) -> Vec<u16> {
    match array(data) {
        Some((2, body)) => body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect(),
        _ => Vec::new(),
    }
}

/// The shape's paths, when its properties hold a geometry this reads: one freeform, or several
/// to be drawn one over the other where the shape has more paths than one freeform keeps.
/// `no_line` says the shape has no outline. Such a shape is only its filling, which closes every
/// path.
pub(crate) fn read(p: &Props, no_line: bool) -> Vec<Freeform> {
    let [left, top, right, bottom] = [p.geo[0].unwrap_or(0), p.geo[1].unwrap_or(0), p.geo[2].unwrap_or(21_600), p.geo[3].unwrap_or(21_600)];
    let (w, h) = ((right as f64 - left as f64) as f32, (bottom as f64 - top as f64) as f32);
    let vertices = placed(p, [left, top, right, bottom].map(f64::from));
    if vertices.len() < 2 || w <= 0.0 || h <= 0.0 || vertices.iter().flatten().any(|v| v.unsigned_abs() >= NO_PLACE.unsigned_abs()) {
        return Vec::new();
    }
    let steps = pieces::per_curve(vertices.len() / 3);
    let mut points = Points { left: left as f64, top: top as f64, rest: vertices.iter() };
    let mut paths: Vec<FreePath> = Vec::new();
    let mut now = FreePath::default();
    let end = |now: &mut FreePath, paths: &mut Vec<FreePath>| {
        let mut done = std::mem::take(now);
        if done.pts.len() > MAX_POINTS {
            // more points than a path keeps: every second, third… one, the last one kept
            let every = done.pts.len().div_ceil(MAX_POINTS - 1);
            let last = done.pts.last().copied();
            done.pts = done.pts.iter().copied().step_by(every).chain(last).collect();
        }
        if done.pts.len() >= 2 && paths.len() < MAX_SHAPE_PATHS {
            paths.push(done);
        }
    };
    let curve = |now: &mut FreePath, c1: [f32; 2], c2: [f32; 2], to: [f32; 2]| {
        let Some(&from) = now.pts.last() else { return };
        now.pts.extend(narrow(pieces::curve(wide(from), wide(c1), wide(c2), wide(to), steps)));
    };
    if p.segments.is_empty() {
        // No segments: the points are joined in one way (`shapePath`; closed lines when not said).
        let (curved, closed) = match p.shape_path.unwrap_or(1) {
            0 => (false, false),
            1 => (false, true),
            2 => (true, false),
            3 => (true, true),
            _ => return Vec::new(),
        };
        now.pts.extend(points.pt());
        while let Some(a) = points.pt() {
            match curved {
                false => now.pts.push(a),
                true => {
                    let (Some(b), Some(c)) = (points.pt(), points.pt()) else { break };
                    curve(&mut now, a, b, c);
                }
            }
        }
        now.closed = closed;
        end(&mut now, &mut paths);
    }
    for seg in &p.segments {
        let (kind, count) = (seg >> 13, (seg & 0x1FFF) as usize);
        match kind {
            // lines, each to one more point
            0 => {
                for _ in 0..count.max(1) {
                    let Some(to) = points.pt() else { break };
                    now.pts.push(to);
                }
            }
            // curves, each with two control points and its end
            1 => {
                for _ in 0..count.max(1) {
                    let (Some(a), Some(b), Some(c)) = (points.pt(), points.pt(), points.pt()) else { break };
                    curve(&mut now, a, b, c);
                }
            }
            // a new path starts
            2 => {
                end(&mut now, &mut paths);
                now.pts.extend(points.pt());
            }
            3 => now.closed = true,
            4 => end(&mut now, &mut paths),
            // Escapes, each with its own count of points: parts of ellipses and curves with one
            // control point. "No fill" (10), "no line" (11) and what kind of point comes next
            // for someone editing the shape (12 to 20) hold no points and are passed by.
            _ => {
                let (escape, count) = ((seg >> 8) & 0x1F, (seg & 0xFF) as usize);
                match escape {
                    // lines (as LibreOffice reads it)
                    0 => {
                        for _ in 0..count {
                            let Some(to) = points.pt() else { break };
                            now.pts.push(to);
                        }
                    }
                    // Part of an ellipse given by its centre, its two radii and the angles it
                    // starts and ends at, clockwise on the page. 2 starts a new path with it.
                    1 | 2 => {
                        for _ in 0..count / 3 {
                            let (Some(centre), Some(radii), Some(angles)) = (points.pt(), points.raw(), points.raw()) else { break };
                            let ((mut start, _), (mut stop, fixed)) = (degrees(angles[0]), degrees(angles[1]));
                            if fixed {
                                // Word gives how far it goes, not where it ends
                                stop += start;
                                if stop < 0.0 {
                                    std::mem::swap(&mut start, &mut stop);
                                }
                            }
                            if escape == 2 {
                                end(&mut now, &mut paths);
                            }
                            now.pts.extend(narrow(pieces::arc_between(wide(centre), radii.map(f64::from), start, stop, steps)));
                        }
                    }
                    // Part of the ellipse inside a box (two corners), from where the line from
                    // its centre to one point meets it to where the line to another does:
                    // against the clock (3, 4) or with it (5, 6). 4 and 6 start a new path.
                    3..=6 => {
                        for _ in 0..count / 4 {
                            let (Some(a), Some(b), Some(from), Some(to)) = (points.pt(), points.pt(), points.pt(), points.pt()) else { break };
                            let Some(pts) = pieces::arc_in_box([wide(a), wide(b)], wide(from), wide(to), escape >= 5, steps) else { continue };
                            if matches!(escape, 4 | 6) {
                                end(&mut now, &mut paths);
                            }
                            now.pts.extend(narrow(pts));
                        }
                    }
                    // Quarters of ellipses, each to one more point: the first leaves along the
                    // page's width (7) or its height (8), and they take turns after it.
                    7 | 8 => {
                        for i in 0..count {
                            let (Some(to), Some(&from)) = (points.pt(), now.pts.last()) else { break };
                            let [a, b] = pieces::quarter(wide(from), wide(to), (escape == 7) == (i % 2 == 0));
                            now.pts.extend(narrow(pieces::curve(wide(from), a, b, wide(to), steps)));
                        }
                    }
                    // curves with one control point and their end
                    9 => {
                        for _ in 0..count / 2 {
                            let (Some(control), Some(to), Some(&from)) = (points.pt(), points.pt(), now.pts.last()) else { break };
                            let [a, b] = pieces::with_two(wide(from), wide(control), wide(to));
                            now.pts.extend(narrow(pieces::curve(wide(from), a, b, wide(to), steps)));
                        }
                    }
                    10..=20 => {}
                    _ => return Vec::new(),
                }
            }
        }
    }
    end(&mut now, &mut paths);
    if no_line {
        paths.iter_mut().filter(|q| q.pts.len() >= 3).for_each(|q| q.closed = true);
    }
    // a room larger than the model keeps, made smaller with the points in it
    let less = [w, h].map(|side| (side / MAX_ROOM).max(1.0));
    paths.iter_mut().flat_map(|q| &mut q.pts).for_each(|pt| *pt = [pt[0] / less[0], pt[1] / less[1]]);
    let (w, h) = (w / less[0], h / less[1]);
    let paths = word_shapes::with_holes(paths);
    paths.chunks(MAX_PATHS).map(|some| Freeform { w, h, paths: some.to_vec(), ..Freeform::default() }.sanitized()).filter(|f| !f.paths.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Straight pieces of a curve in a shape of few of them.
    const STEPS: usize = 24;

    /// An `IMsoArray` of two 16-bit numbers a point, as Word writes `pVertices`.
    fn vertices(pts: &[[i16; 2]]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((pts.len() as u16).to_le_bytes());
        out.extend((pts.len() as u16).to_le_bytes());
        out.extend(0xFFF0u16.to_le_bytes());
        for [x, y] in pts {
            out.extend(x.to_le_bytes());
            out.extend(y.to_le_bytes());
        }
        out
    }

    fn props(pts: &[[i16; 2]], segments: &[u16], size: i32) -> Props {
        Props { vertices: points(&vertices(pts)), segments: segments.to_vec(), geo: [None, None, Some(size), Some(size)], ..Props::default() }
    }

    const MOVE: u16 = 2 << 13;
    const CLOSE: u16 = 3 << 13;
    const END: u16 = 4 << 13;

    #[test]
    fn a_shape_measured_in_very_small_units_keeps_its_proportions() {
        // three inches by one, as Word 2007 and later write it
        let p = Props { vertices: vec![[0, 914_400], [1_371_600, 0], [2_743_200, 914_400]], geo: [None, None, Some(2_743_200), Some(914_400)], ..Props::default() };
        let f = &read(&p, false)[0];
        let at: Vec<[f32; 2]> = f.placed(0.0, 0.0, 216.0, 72.0)[0].0.iter().map(|p| p.map(f32::round)).collect();
        assert_eq!(at, [[0.0, 72.0], [108.0, 0.0], [216.0, 72.0]]);
    }

    #[test]
    fn lines_moves_and_closes_make_paths_in_the_shapes_own_space() {
        let square = [[0, 0], [100, 0], [100, 100], [0, 100]];
        let p = props(&square, &[MOVE, 3, CLOSE, END], 200);
        let f = read(&p, true).pop().expect("a freeform");
        assert_eq!((f.w, f.h), (200.0, 200.0));
        assert_eq!(f.paths, vec![FreePath { pts: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]], closed: true }]);
        // with no segments the points are joined by lines and closed
        let p = props(&square, &[], 200);
        assert_eq!(read(&p, true)[0].paths.len(), 1);
        assert!(read(&p, true)[0].paths[0].closed);
    }

    #[test]
    fn a_curve_is_drawn_with_straight_pieces_that_end_where_it_ends() {
        let p = props(&[[0, 0], [0, 50], [50, 100], [100, 100]], &[MOVE, (1 << 13) | 1, END], 100);
        let f = read(&p, false).pop().expect("a freeform");
        assert_eq!(f.paths.len(), 1);
        assert_eq!(f.paths[0].pts.len(), 1 + STEPS);
        assert_eq!(f.paths[0].pts.last(), Some(&[100.0, 100.0]));
        assert!(!f.paths[0].closed);
        // with no outline the shape is its filling, which closes the path
        assert!(read(&p, true)[0].paths[0].closed);
    }

    #[test]
    fn a_hole_is_joined_to_its_outline_and_turned_against_it() {
        // a square with a square hole, both drawn the same way round
        let pts = [[0, 0], [100, 0], [100, 100], [0, 100], [40, 40], [60, 40], [60, 60], [40, 60]];
        let p = props(&pts, &[MOVE, 3, CLOSE, MOVE, 3, CLOSE, END], 100);
        // whether or not the shape has an outline
        for no_line in [true, false] {
            let f = read(&p, no_line).pop().expect("a freeform");
            assert_eq!(f.paths.len(), 1);
            let parts = word_shapes::apart(&f.paths[0].pts);
            assert_eq!((parts.len(), parts[1].len()), (2, 4));
            // turned the other way round: its second corner is below its first, not beside it
            assert_eq!((parts[1][0], parts[1][1]), ([40.0, 60.0], [60.0, 60.0]));
        }
        // two squares side by side are two shapes, not a shape with a hole
        let apart = [[0, 0], [10, 0], [10, 10], [0, 10], [40, 40], [60, 40], [60, 60], [40, 60]];
        assert_eq!(read(&props(&apart, &[MOVE, 3, CLOSE, MOVE, 3, CLOSE, END], 100), true)[0].paths.len(), 2);
    }

    #[test]
    fn a_shape_of_more_paths_than_one_freeform_keeps_is_several_freeforms() {
        // 300 small squares in a row
        let mut pts = Vec::new();
        let mut segs = Vec::new();
        for n in 0..300i16 {
            pts.extend([[n * 10, 0], [n * 10 + 5, 0], [n * 10 + 5, 5], [n * 10, 5]]);
            segs.extend([MOVE, 3, CLOSE]);
        }
        segs.push(END);
        let all = read(&props(&pts, &segs, 3000), true);
        assert_eq!(all.iter().map(|f| f.paths.len()).collect::<Vec<_>>(), [MAX_PATHS, 300 - MAX_PATHS]);
        assert!(all.iter().all(|f| (f.w, f.h) == (3000.0, 3000.0)));
    }

    #[test]
    fn a_path_of_too_many_points_keeps_its_shape_with_fewer() {
        let n = MAX_POINTS as i16 * 2;
        let pts: Vec<[i16; 2]> = (0..n).map(|i| [i, (i % 7) * 3]).collect();
        let f = read(&props(&pts, &[MOVE, 5000, (n - 5001) as u16, END], 30_000), false).pop().expect("a freeform");
        assert!(f.paths[0].pts.len() <= MAX_POINTS && f.paths[0].pts.len() > MAX_POINTS / 2);
        assert_eq!(f.paths[0].pts.first(), Some(&[0.0, 0.0]));
        assert_eq!(f.paths[0].pts.last().map(|p| p[0]), Some((n - 1) as f32));
    }

    #[test]
    fn geometry_that_is_not_read_gives_no_shape() {
        // an escape that is not known
        let p = props(&[[0, 0], [100, 0], [100, 100], [0, 100]], &[MOVE, (5 << 13) | (25 << 8) | 2, END], 100);
        assert_eq!(read(&p, true), Vec::new());
        // a point that stands for a formula of the shape
        let formula = Props { vertices: vec![[0, 0], [i32::MIN + 3, 0], [100, 100]], geo: [None, None, Some(100), Some(100)], ..Props::default() };
        assert_eq!(read(&formula, true), Vec::new());
        // and with the formula: the right edge less a quarter of it
        let guides = vec![None, None, None, Guide::from_sg([0x6000, 0x0142, 0x0400 + 4, 0]), Guide::from_sg([0x2001, 0x0142, 1, 4])];
        let known = read(&Props { guides, ..formula }, true);
        assert!(near(known[0].paths[0].pts[1], 125.0, 0.0), "{known:?}");
        // "no fill", "no line" and the kinds of point (as Word writes them: 0xAC00, 0xAF00) are passed by
        let p = props(&[[0, 0], [100, 0], [100, 100]], &[MOVE, 0xAC00, 1, 0xAF00, 1, CLOSE, (5 << 13) | (10 << 8), (5 << 13) | (11 << 8), END], 100);
        assert_eq!(read(&p, true).iter().map(|f| f.paths.len()).collect::<Vec<_>>(), [1]);
        // no points, or a space with no size
        assert_eq!(read(&Props::default(), true), Vec::new());
        assert_eq!(read(&props(&[[0, 0], [1, 1]], &[], 0), true), Vec::new());
    }

    /// An escape segment: its kind and how many points it takes.
    fn escape(kind: u16, points: u16) -> u16 {
        (5 << 13) | (kind << 8) | points
    }

    fn near(p: [f32; 2], x: f32, y: f32) -> bool {
        (p[0] - x).abs() < 0.5 && (p[1] - y).abs() < 0.5
    }

    /// The path's first, middle and last point.
    fn ends(f: &[Freeform]) -> [[f32; 2]; 3] {
        let pts = &f[0].paths[0].pts;
        [pts[0], pts[pts.len() / 2], pts[pts.len() - 1]]
    }

    #[test]
    fn part_of_an_ellipse_in_a_box_goes_against_the_clock_or_with_it() {
        let quarter = (50.0f32 * 0.5f32.sqrt(), 50.0 - 50.0 * 0.5f32.sqrt());
        // a new path: from the right end to the top, against the clock, through the upper right
        let p = props(&[[0, 0], [100, 100], [100, 50], [50, 0]], &[escape(4, 4), END], 100);
        let [first, middle, last] = ends(&read(&p, false));
        assert!(near(first, 100.0, 50.0) && near(last, 50.0, 0.0), "{first:?} {last:?}");
        assert!(near(middle, 50.0 + quarter.0, quarter.1), "{middle:?}");
        // with the clock from the left end to the top, joined to the path by a line
        let p = props(&[[0, 100], [0, 0], [100, 100], [0, 50], [50, 0]], &[MOVE, escape(5, 4), END], 100);
        let f = read(&p, false);
        let pts = &f[0].paths[0].pts;
        assert!(near(pts[0], 0.0, 100.0) && near(pts[1], 0.0, 50.0) && near(pts[pts.len() - 1], 50.0, 0.0), "{pts:?}");
        assert!(near(pts[1 + (pts.len() - 1) / 2], quarter.1, quarter.1), "{pts:?}");
        // the same point twice is the whole ellipse
        let p = props(&[[0, 0], [100, 100], [100, 50], [100, 50]], &[escape(6, 4), END], 100);
        let [first, middle, last] = ends(&read(&p, false));
        assert!(near(first, 100.0, 50.0) && near(middle, 0.0, 50.0) && near(last, 100.0, 50.0), "{first:?} {middle:?} {last:?}");
    }

    #[test]
    fn part_of_an_ellipse_by_its_angles_goes_with_the_clock() {
        // centre, radii, then from 0 to 270 degrees: right end, bottom, left end, top
        let p = Props { vertices: vec![[50, 50], [40, 20], [0, 270]], segments: vec![escape(2, 3), END], geo: [None, None, Some(100), Some(100)], ..Props::default() };
        let f = read(&p, false);
        let pts = &f[0].paths[0].pts;
        assert!(near(pts[0], 90.0, 50.0) && near(pts[pts.len() - 1], 50.0, 30.0), "{pts:?}");
        assert!(pts.iter().any(|q| near(*q, 50.0, 70.0)) && pts.iter().any(|q| near(*q, 10.0, 50.0)), "{pts:?}");
        // an angle between the ends: where the line from the centre at that angle meets it
        let slanted = Props { vertices: vec![[50, 50], [40, 20], [45, 90]], ..p.clone() };
        let [first, _, last] = ends(&read(&slanted, false));
        assert!(near(first, 50.0 + 320.0f32.sqrt(), 50.0 + 320.0f32.sqrt()) && near(last, 50.0, 70.0), "{first:?} {last:?}");
        // as Word writes angles: where it starts and how far it goes, 16 bits after the point
        let word = Props { vertices: vec![[50, 50], [40, 20], [90 << 16, 90 << 16]], ..p.clone() };
        let [first, _, last] = ends(&read(&word, false));
        assert!(near(first, 50.0, 70.0) && near(last, 10.0, 50.0), "{first:?} {last:?}");
        // an end before the start goes on round to it
        let back = Props { vertices: vec![[50, 50], [40, 40], [90, -120]], ..p };
        let [first, middle, last] = ends(&read(&back, false));
        assert!(near(first, 50.0, 90.0) && near(last, 30.0, 50.0 - 40.0 * 0.75f32.sqrt()), "{first:?} {last:?}");
        assert!(middle[0] < 20.0, "{middle:?}");
    }

    #[test]
    fn quarters_of_ellipses_take_turns_and_a_curve_with_one_control_point_ends_at_its_end() {
        // from the left end to the top leaving along the width, then on to the right end
        let p = props(&[[0, 50], [50, 0], [100, 50]], &[MOVE, escape(7, 2), END], 100);
        let f = read(&p, false);
        let pts = &f[0].paths[0].pts;
        let bend = 50.0 * 0.5f32.sqrt();
        assert_eq!(pts.len(), 1 + 2 * STEPS);
        assert!(near(pts[STEPS / 2], bend, bend) && near(pts[STEPS], 50.0, 0.0), "{pts:?}");
        assert!(near(pts[STEPS + STEPS / 2], 100.0 - bend, bend) && near(pts[2 * STEPS], 100.0, 50.0), "{pts:?}");
        // one control point: half way along, the curve is half way to it
        let p = props(&[[0, 100], [50, 0], [100, 100]], &[MOVE, escape(9, 2), END], 100);
        let [first, middle, last] = ends(&read(&p, false));
        assert!(near(first, 0.0, 100.0) && near(middle, 50.0, 50.0) && near(last, 100.0, 100.0), "{first:?} {middle:?} {last:?}");
    }
}
