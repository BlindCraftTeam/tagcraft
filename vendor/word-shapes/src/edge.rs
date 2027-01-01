//! The line round WordArt's letters: its fade, dashes, corners, and lines side by side. The model
//! keeps only one colour, a width and a transparency.

use std::sync::{Arc, Mutex};

use craft_wordmodel::connector::{LineCap, ShapeExtra};
use craft_wordmodel::line_dash::LineDash;
pub use craft_wordmodel::props::Rgb;
pub use craft_wordmodel::wordart::TextFill;
pub use craft_wordmodel::wordart::TextOutline;
use kurbo::{BezPath, PathEl, Point, Vec2};

use crate::framed::Compound;

/// How the corners of the line look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Corner {
    #[default]
    Round,
    Bevel,
    /// Pointed, up to this many times the line's half width.
    Miter(f32),
}

const CORNER_NOTE: &str = "corner ";

impl Corner {
    /// `line` with such corners.
    pub fn on(self, line: kurbo::Stroke) -> kurbo::Stroke {
        match self {
            Corner::Round => line.with_join(kurbo::Join::Round),
            Corner::Bevel => line.with_join(kurbo::Join::Bevel),
            Corner::Miter(limit) => line.with_join(kurbo::Join::Miter).with_miter_limit(f64::from(limit.clamp(1.0, 100.0))),
        }
    }

    /// By its name in a VML line (`joinstyle`).
    pub fn named(name: &str) -> Option<Corner> {
        Some(match name {
            "round" => Corner::Round,
            "bevel" => Corner::Bevel,
            "miter" => Corner::Miter(8.0),
            _ => return None,
        })
    }

    /// Keep it with a shape, whose note may hold a preset.
    pub fn keep(self, extra: &mut ShapeExtra) {
        let shape = extra.odf_geometry.as_deref().map(String::as_str).unwrap_or("");
        let corner = match self {
            Corner::Round => "round".to_string(),
            Corner::Bevel => "bevel".to_string(),
            Corner::Miter(limit) => format!("miter {limit}"),
        };
        extra.odf_geometry = Some(Arc::new(format!("{shape}\n{CORNER_NOTE}{corner}")));
    }

    /// The one a shape's note tells of.
    pub fn of_note(note: &str) -> Option<Corner> {
        let kept = note.lines().skip(1).find_map(|l| l.strip_prefix(CORNER_NOTE))?;
        match kept.strip_prefix("miter ") {
            Some(limit) => limit.parse().ok().map(Corner::Miter),
            None => Corner::named(kept),
        }
    }
}

/// The line's look beside its colour and width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    /// Its own fade, instead of the one colour.
    pub fade: Option<TextFill>,
    pub transparency: f32,
    pub dash: LineDash,
    pub cap: LineCap,
    pub corner: Corner,
    pub compound: Option<Compound>,
    /// How wide the light and the shade on the letters' own edges is, points: letters that look raised.
    pub raised: f32,
    /// The rim round the letters (`w14:contourClr`): how far it reaches, points, and its colour.
    pub rim: Option<(f32, Rgb)>,
}

/// The looks met so far: a file has a handful.
static KEPT: Mutex<Vec<Edge>> = Mutex::new(Vec::new());
const MOST: usize = 1 << 16;
/// A transparency this small is none a file can give (they are in 1000ths of a percent): it says which look.
const STEP: f32 = 1.0 / (1u64 << 41) as f32;
/// How far a bend may be from the true curve, in points.
const CLOSE: f64 = 0.02;

/// A line in `color`, `width` points wide, that looks like `edge`.
pub fn outline(color: Option<Rgb>, width: f32, edge: Edge) -> TextOutline {
    let plain = Edge { transparency: edge.transparency, ..Edge::default() };
    let transparency = if edge == plain || color.is_none() && edge.raised <= 0.0 && edge.rim.is_none() { None } else { number(&edge) };
    TextOutline { color, width, transparency: transparency.unwrap_or(edge.transparency) }
}

fn number(edge: &Edge) -> Option<f32> {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let at = kept.iter().position(|e| e == edge).or_else(|| {
        (kept.len() < MOST).then(|| {
            kept.push(edge.clone());
            kept.len() - 1
        })
    })?;
    Some((at + 1) as f32 * STEP)
}

/// `line`, on letters raised by `raised` points at their edges, with a `rim` round them.
pub fn raise(line: Option<TextOutline>, raised: f32, rim: Option<(f32, Rgb)>) -> TextOutline {
    let line = line.unwrap_or(TextOutline { color: None, width: 0.0, transparency: 0.0 });
    let edge = of(line.transparency).unwrap_or(Edge { transparency: line.transparency, corner: Corner::Round, ..Edge::default() });
    outline(line.color, line.width, Edge { raised, rim, ..edge })
}

/// The look [`outline`] put in a line's transparency, if it did.
pub fn of(transparency: f32) -> Option<Edge> {
    let n = transparency / STEP;
    if !(1.0..=MOST as f32).contains(&n) {
        return None;
    }
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).get(n as usize - 1).cloned()
}

impl Edge {
    /// The area that the line round `path` covers when it is `width` points wide.
    pub fn area(&self, path: &BezPath, width: f32) -> BezPath {
        let one = |path: &BezPath, wide: f32| {
            let cap = match self.cap {
                LineCap::Flat => kurbo::Cap::Butt,
                LineCap::Square => kurbo::Cap::Square,
                LineCap::Round => kurbo::Cap::Round,
            };
            let line = kurbo::Stroke::new(f64::from(wide)).with_caps(cap);
            let line = self.corner.on(line);
            let mut dash = self.dash.pattern(width);
            if self.cap != LineCap::Flat {
                // Its ends reach half a width past each dash.
                dash.iter_mut().enumerate().for_each(|(i, v)| *v = if i % 2 == 0 { (*v - width).max(0.01) } else { *v + width });
            }
            let line = if dash.is_empty() { line } else { line.with_dashes(0.0, dash.iter().map(|v| f64::from(*v))) };
            kurbo::stroke(path, &line, &kurbo::StrokeOpts::default(), CLOSE)
        };
        let Some(compound) = self.compound else { return one(path, width) };
        let rings = rings(path);
        // The letters' outsides go round one way and their holes the other.
        let turns = rings.iter().map(|r| turning(r)).fold(0.0, |most: f64, t| if t.abs() > most.abs() { t } else { most });
        let mut out = BezPath::new();
        for (at, part) in compound.lines() {
            let by = f64::from(width * (0.5 - at)) * turns.signum();
            let mut beside = BezPath::new();
            for ring in &rings {
                moved(ring, by).into_iter().enumerate().for_each(|(i, p)| if i == 0 { beside.move_to(p) } else { beside.line_to(p) });
                beside.close_path();
            }
            out.extend(one(&beside, width * part));
        }
        out
    }
}

/// The closed parts of `path`, as points without one twice in a row.
fn rings(path: &BezPath) -> Vec<Vec<Point>> {
    let mut rings: Vec<Vec<Point>> = Vec::new();
    kurbo::flatten(path, CLOSE, |el| match el {
        PathEl::MoveTo(p) => rings.push(vec![p]),
        PathEl::LineTo(p) => {
            if let Some(ring) = rings.last_mut()
                && ring.last().is_some_and(|last| last.distance(p) > 1e-6)
            {
                ring.push(p);
            }
        }
        _ => {}
    });
    for ring in &mut rings {
        while ring.len() > 1 && ring[0].distance(ring[ring.len() - 1]) <= 1e-6 {
            ring.pop();
        }
    }
    rings.retain(|r| r.len() > 2);
    rings
}

/// Twice the area inside `ring`: above nothing when it goes clockwise on the page.
fn turning(ring: &[Point]) -> f64 {
    ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.x * b.y - b.x * a.y).sum()
}

/// `ring` with every side `by` further out (for one that goes clockwise on the page).
fn moved(ring: &[Point], by: f64) -> Vec<Point> {
    let n = ring.len();
    let out = |a: Point, b: Point| {
        let d = (b - a).normalize();
        Vec2::new(d.y, -d.x)
    };
    (0..n)
        .map(|i| {
            let (before, after) = (out(ring[(i + n - 1) % n], ring[i]), out(ring[i], ring[(i + 1) % n]));
            // Where the two moved sides meet, and no further than twice as far at a sharp corner.
            let both = before + after;
            let reach = (both.hypot2() / 2.0).max(0.5);
            ring[i] + both * (by / reach)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    fn square() -> BezPath {
        kurbo::Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1)
    }

    #[test]
    fn a_plain_line_stays_as_it_was_and_others_keep_their_look() {
        let plain = outline(Some(Rgb::BLACK), 1.0, Edge { transparency: 40.0, ..Edge::default() });
        assert_eq!((plain.transparency, of(plain.transparency)), (40.0, None));
        let dashed = Edge { dash: LineDash::Dash, transparency: 40.0, ..Edge::default() };
        let double = Edge { compound: Some(Compound::Double), ..Edge::default() };
        for edge in [dashed, double] {
            let line = outline(Some(Rgb::BLACK), 1.0, edge.clone());
            assert!(line.transparency > 0.0 && line.transparency < 0.000_001);
            assert_eq!(outline(Some(Rgb::BLACK), 2.0, edge.clone()).transparency, line.transparency, "kept once");
            assert_eq!(of(line.transparency), Some(edge));
        }
        for none in [0.0, 0.001, 100.0, f32::NAN, -1.0] {
            assert_eq!(of(none), None, "{none}");
        }
    }

    #[test]
    fn the_heavier_of_two_lines_is_outside_whichever_way_the_letter_goes_round() {
        let edge = Edge { compound: Some(Compound::ThickThin), corner: Corner::Miter(10.0), ..Edge::default() };
        for path in [square(), square().reverse_subpaths()] {
            let area = edge.area(&path, 10.0);
            let on = |x: f64| area.winding(Point::new(x, 50.0)) != 0;
            // 6 points of line, 2 of nothing, 2 of line, from 5 outside to 5 inside
            assert_eq!([-5.5, -4.5, 0.5, 1.5, 2.5, 3.5, 4.5, 5.5].map(on), [false, true, true, false, false, true, true, false]);
        }
    }

    #[test]
    fn dashes_leave_gaps() {
        let edge = Edge { dash: LineDash::SystemDash, ..Edge::default() };
        let area = edge.area(&square(), 2.0);
        let on = |x: f64| area.winding(Point::new(x, 0.5)) != 0;
        assert_eq!([3.0, 7.0, 11.0, 15.0].map(on), [true, false, true, false]);
        assert!(edge.area(&BezPath::new(), 2.0).elements().is_empty());
    }
}
