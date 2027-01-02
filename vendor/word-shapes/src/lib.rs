//! Word's ready-made shapes as outlines. The document model has a kind of its own for only a few of
//! them (rectangle, ellipse, line, connectors), and the readers of .docx and .doc files drew every
//! other one as the nearest of those. A reader now keeps such a shape's name and adjust values with
//! it ([`Preset`], as a note in the shape's `odf_geometry`, which holds what another program says of
//! a shape's outline), and the layout draws it from them ([`Preset::faces`]): `craft-drawingml` knows
//! the geometry of every DrawingML preset. [`old`] says which preset an older shape is ([MS-ODRAW]
//! §2.4.24 MSOSPT, the `o:spt` of VML) and what its adjust values are in the preset's own terms.
//!
//! [`with_holes`] and [`apart`] are for freeforms, whose paths the model fills one by one;
//! [`pieces`] draws their curves and [`guides`] works out points given by formulas.

use craft_drawingml::preset::{FillMode, adjust_defaults, build, info};
pub use kurbo;
use kurbo::{Affine, BezPath, PathEl, Point, Shape};

pub mod apart;
pub mod art;
pub mod borderart;
pub mod capital;
pub mod codes;
pub mod controls;
pub mod dates;
pub mod dots;
pub mod edge;
pub mod fades;
pub mod framed;
pub mod guides;
mod holes;
pub mod letters;
pub mod lines;
mod mso;
mod own;
pub mod numbers;
pub mod patterns;
pub mod pieces;
pub mod relief;
pub mod shade;
pub mod spelled;
pub mod unwrapped;

/// WordArt's bends.
pub use craft_drawingml::warp as bends;
pub use holes::{apart, with_holes};
pub use mso::{old, warp};

/// What a preset's note starts with (an ODF custom shape's is markup).
const NOTE: &str = "preset ";
/// Most adjust values a preset has.
const MAX_ADJ: usize = 8;
/// How much lighter or darker the faces of a shape are drawn, as LibreOffice draws them.
const SHADE: f32 = 0.4;
const SHADE_LESS: f32 = 0.2;

/// A ready-made shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    /// Its DrawingML name.
    pub name: String,
    /// Its adjust values; those missing are the preset's own.
    pub adj: Vec<f64>,
    /// Upside down: some of Word's older shapes are a preset turned over, their text not.
    pub flip_v: bool,
}

/// One part of a shape's outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub path: BezPath,
    /// Filled, in the shape's own colour made this much lighter (above 0) or darker (below).
    pub fill: Option<f32>,
    /// Drawn with the shape's line.
    pub stroke: bool,
}

/// Whether the model draws preset `name` itself, exactly: such a shape keeps its kind.
pub fn has_kind(name: &str) -> bool {
    matches!(name, "rect" | "textBox" | "flowChartProcess" | "roundRect" | "ellipse" | "flowChartConnector" | "line" | "straightConnector1" | "frame")
}

/// The connectors of more than one piece: the library's gallery leaves some of them out.
fn is_connector(name: &str) -> bool {
    name.starts_with("bentConnector") || name.starts_with("curvedConnector")
}

/// How many adjust values preset `name` has.
pub fn adjusts(name: &str) -> usize {
    adjust_defaults(name).len()
}

impl Preset {
    pub fn new(name: &str) -> Preset {
        Preset { name: name.to_string(), adj: Vec::new(), flip_v: false }
    }

    /// The preset `name` with the adjust values a file gives by name (`adj`, or `adj1`, `adj2`…).
    pub fn named(name: &str, value: impl Fn(&str) -> Option<i64>) -> Preset {
        let own = adjust_defaults(name);
        let adj = own.iter().enumerate().map(|(i, v)| value(&format!("adj{}", i + 1)).or_else(|| value("adj").filter(|_| i == 0)).map_or(*v, |v| v as f64)).collect();
        Preset { name: name.to_string(), adj, flip_v: false }
    }

    /// Whether the shape needs drawing from here: a preset there is, that the model has no kind for.
    pub fn is_outline(&self) -> bool {
        !has_kind(&self.name) && (info(&self.name).is_some() || is_connector(&self.name))
    }

    /// The shape as a note to keep with it.
    pub fn note(&self) -> String {
        let values: String = self.adj.iter().take(MAX_ADJ).map(|v| format!(" {}", v.round())).collect();
        format!("{NOTE}{} {}{values}", self.name, if self.flip_v { "over" } else { "up" })
    }

    /// The shape a note tells of.
    /// Keep it with a shape, beside what its note says of its line.
    pub fn keep(&self, extra: &mut craft_wordmodel::connector::ShapeExtra) {
        let line = extra.odf_geometry.as_deref().and_then(|n| n.split_once('\n')).map_or(String::new(), |(_, line)| format!("\n{line}"));
        extra.odf_geometry = Some(std::sync::Arc::new(self.note() + &line));
    }

    pub fn from_note(note: &str) -> Option<Preset> {
        // How its line is drawn may stand on a line of its own ([`framed::Compound`]).
        let mut words = note.lines().next()?.strip_prefix(NOTE)?.split(' ');
        let (name, way) = (words.next()?, words.next()?);
        let adj = words.take(MAX_ADJ).map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite())).collect::<Option<Vec<f64>>>()?;
        Some(Preset { name: name.to_string(), adj, flip_v: way == "over" })
    }

    fn geometry(&self, w: f32, h: f32) -> Option<craft_drawingml::preset::Geometry> {
        if !(w.is_finite() && h.is_finite()) {
            return None;
        }
        let own = adjust_defaults(&self.name);
        let adj: Vec<f64> = own.iter().enumerate().map(|(i, v)| self.adj.get(i).copied().unwrap_or(*v)).collect();
        build(&self.name, f64::from(w).max(0.01), f64::from(h).max(0.01), &adj)
    }

    /// What to draw, `w` × `h` points, in order.
    pub fn faces(&self, w: f32, h: f32) -> Vec<Face> {
        if let Some(own) = own::faces(&self.name, f64::from(w), f64::from(h), &self.adj).filter(|f| f.iter().all(|f| f.path.is_finite())) {
            return own;
        }
        let Some(g) = self.geometry(w, h) else { return Vec::new() };
        let over = if self.flip_v { Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, f64::from(h)]) } else { Affine::IDENTITY };
        g.paths
            .into_iter()
            .filter(|p| p.path.is_finite() && !p.path.elements().is_empty())
            .map(|p| {
                let fill = match p.fill {
                    FillMode::None => None,
                    FillMode::Norm => Some(0.0),
                    FillMode::Lighten => Some(SHADE),
                    FillMode::LightenLess => Some(SHADE_LESS),
                    FillMode::Darken => Some(-SHADE),
                    FillMode::DarkenLess => Some(-SHADE_LESS),
                };
                let path = over * p.path;
                Face { path: if p.even_odd { wound(&path) } else { path }, fill, stroke: p.stroke }
            })
            .collect()
    }

    /// How far in from the frame's left, top, right and bottom the shape's text goes, points.
    pub fn text(&self, w: f32, h: f32) -> [f32; 4] {
        let Some(g) = self.geometry(w, h) else { return [0.0; 4] };
        let r = g.text_rect;
        let [l, t, r, b] = [r.x0, r.y0, f64::from(w) - r.x1, f64::from(h) - r.y1].map(|v| if v.is_finite() { v.max(0.0) as f32 } else { 0.0 });
        if self.flip_v { [l, b, r, t] } else { [l, t, r, b] }
    }
}

/// A path filled where it is crossed an odd number of times, as one filled wherever it winds round:
/// each subpath inside an odd number of others is turned against them.
fn wound(path: &BezPath) -> BezPath {
    let mut subs: Vec<BezPath> = Vec::new();
    for el in path.elements() {
        match (el, subs.last_mut()) {
            (PathEl::MoveTo(_), _) | (_, None) => subs.push(BezPath::from_vec(vec![*el])),
            (_, Some(sub)) => sub.push(*el),
        }
    }
    let start = |s: &BezPath| s.elements().first().and_then(|e| e.end_point()).unwrap_or(Point::ZERO);
    let mut out = BezPath::new();
    for (i, sub) in subs.iter().enumerate() {
        let depth = subs.iter().enumerate().filter(|(o, other)| *o != i && other.winding(start(sub)) != 0).count();
        if (sub.area() > 0.0) == depth.is_multiple_of(2) { out.extend(sub.iter()) } else { out.extend(sub.reverse_subpaths().iter()) }
    }
    out
}

/// The lines a pen draws along `path`, as points close enough together to look curved: one line for each
/// dash where there are dashes and gaps, `dash` being their lengths.
pub fn stretches(path: &kurbo::BezPath, dash: &[f32]) -> Vec<Vec<(f32, f32)>> {
    let good = !dash.is_empty() && dash.iter().all(|d| d.is_finite() && *d >= 0.0) && dash.iter().sum::<f32>() > 0.05;
    let dashes: Vec<f64> = dash.iter().map(|d| f64::from(*d)).collect();
    let path: kurbo::BezPath = if good { kurbo::dash(path.iter(), 0.0, &dashes).collect() } else { path.clone() };
    let mut out: Vec<Vec<(f32, f32)>> = Vec::new();
    kurbo::flatten(path.iter(), 0.05, |el| match el {
        kurbo::PathEl::MoveTo(p) => out.push(vec![(p.x as f32, p.y as f32)]),
        kurbo::PathEl::LineTo(p) => out.last_mut().into_iter().for_each(|l| l.push((p.x as f32, p.y as f32))),
        kurbo::PathEl::ClosePath => out.last_mut().into_iter().for_each(|l| l.extend(l.first().copied())),
        _ => {}
    });
    out.retain(|l| l.len() > 1);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_the_model_has_no_kind_for_has_an_outline_at_any_size() {
        for name in ["bentConnector2", "bentConnector4", "curvedConnector5"] {
            let p = Preset::new(name);
            assert!(p.is_outline() && p.faces(50.0, 40.0).iter().all(|f| f.fill.is_none() && f.stroke), "{name}");
        }
        assert!(!Preset::new("rect").is_outline() && !Preset::new("no such shape").is_outline());
        for p in craft_drawingml::preset::CATALOG.iter().map(|p| Preset::new(p.name)).filter(Preset::is_outline) {
            for (w, h) in [(120.0, 60.0), (10.0, 300.0), (0.0, 40.0)] {
                let faces = p.faces(w, h);
                assert!(faces.iter().any(|f| f.stroke) && faces.iter().all(|f| f.path.is_finite()), "{} at {w} by {h}", p.name);
            }
        }
    }

    #[test]
    fn a_shape_comes_back_from_its_note() {
        let p = Preset { name: "wave".into(), adj: vec![12_500.0, -3000.0], flip_v: true };
        assert_eq!(p.note(), "preset wave over 12500 -3000");
        assert_eq!(Preset::from_note(&p.note()), Some(p));
        assert_eq!(Preset::from_note("<draw:enhanced-geometry/>"), None);
        assert_eq!(Preset::from_note("preset wave over x"), None);
        // values by their names in a file, the preset's own for those it does not give
        assert_eq!(Preset::named("wave", |n| (n == "adj2").then_some(5)).adj, [12_500.0, 5.0]);
        assert_eq!(Preset::named("hexagon", |n| (n == "adj").then_some(7)).adj[0], 7.0);
    }

    #[test]
    fn a_ring_has_its_hole_and_a_shape_turned_over_its_text_the_right_way_up() {
        let ring = &Preset::new("donut").faces(100.0, 100.0)[0].path;
        assert!(ring.winding(Point::new(50.0, 50.0)) == 0 && ring.winding(Point::new(10.0, 50.0)) != 0);
        // the "not allowed" sign: a ring joined to the bar across it
        let sign = &Preset::new("noSmoking").faces(100.0, 60.0)[0].path;
        let filled = |x, y| sign.winding(Point::new(x, y)) != 0;
        assert!(filled(50.0, 30.0) && filled(3.0, 30.0) && filled(22.0, 13.0) && filled(78.0, 47.0) && !filled(65.0, 20.0) && !filled(35.0, 40.0));
        let up = Preset::new("triangle").text(100.0, 80.0);
        let over = Preset { flip_v: true, ..Preset::new("triangle") }.text(100.0, 80.0);
        assert!(up[1] > 30.0 && up[3] < 1.0 && over[3] == up[1] && over[1] == up[3], "{up:?} {over:?}");
    }
}
