//! Shapes drawn here instead of from `craft-drawingml`, which only sketches them: its action buttons
//! for help and information are both a plain circle, its scrolls have no rolled ends, and the bar
//! across its "not allowed" sign lies on the ring instead of joining it.

use craft_drawingml::preset::build;
use kurbo::{Affine, Arc, BezPath, Circle, Ellipse, Point, Rect, Shape, Vec2};

use crate::{Face, SHADE};

const TOLERANCE: f64 = 0.01;
const QUARTER: f64 = std::f64::consts::FRAC_PI_2;

/// A path drawn on with lines and parts of circles.
struct Pen(BezPath);

impl Pen {
    fn at(x: f64, y: f64) -> Pen {
        let mut p = BezPath::new();
        p.move_to((x, y));
        Pen(p)
    }
    fn to(mut self, x: f64, y: f64) -> Pen {
        self.0.line_to((x, y));
        self
    }
    /// Along the circle of radius `r` about (`x`, `y`), from `from` quarters of a turn (clockwise from
    /// the right) for `by` quarters; a line leads to where it starts.
    fn round(mut self, x: f64, y: f64, r: f64, from: f64, by: f64) -> Pen {
        let arc = Arc::new((x, y), Vec2::new(r, r), from * QUARTER, by * QUARTER, 0.0);
        self.0.line_to(Point::new(x, y) + Vec2::from_angle(from * QUARTER) * r);
        self.0.extend(arc.append_iter(TOLERANCE));
        self
    }
    fn close(mut self) -> BezPath {
        self.0.close_path();
        self.0
    }
}

fn face(path: BezPath, fill: f32, stroke: bool) -> Face {
    Face { path, fill: Some(fill), stroke }
}

fn line(path: BezPath) -> Face {
    Face { path, fill: None, stroke: true }
}

/// The faces of preset `name`, when it is drawn here.
pub(crate) fn faces(name: &str, w: f64, h: f64, adj: &[f64]) -> Option<Vec<Face>> {
    match name {
        "verticalScroll" => Some(scroll(w, h, adj)),
        // The same scroll lying on its side.
        "horizontalScroll" => {
            let across = Affine::new([0.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
            Some(scroll(h, w, adj).into_iter().map(|f| Face { path: across * f.path, ..f }).collect())
        }
        "noSmoking" => Some(vec![not_allowed(w, h, adj)]),
        _ => button(name.strip_prefix("actionButton")?, w, h, adj),
    }
}

/// A ring with a bar across it, from the top left to the bottom right: what is left of the inside is
/// two holes.
fn not_allowed(w: f64, h: f64, adj: &[f64]) -> Face {
    let thick = w.min(h) * adj.first().copied().unwrap_or(18_750.0).clamp(0.0, 50_000.0) / 100_000.0;
    let (rx, ry) = (w / 2.0 - thick, h / 2.0 - thick);
    let centre = Point::new(w / 2.0, h / 2.0);
    let mut path = Ellipse::new(centre, (w / 2.0, h / 2.0), 0.0).to_path(TOLERANCE);
    if rx > 0.0 && ry > 0.0 {
        let along = h.atan2(w);
        // the inside's edge in the bar's direction, and how far round it half the bar's width reaches
        let edge = rx * ry / (ry * along.cos()).hypot(rx * along.sin());
        let half = (thick / 2.0).atan2(edge);
        // where on the inner ellipse a direction from the centre is
        let round = |way: f64| (way.sin() * rx).atan2(way.cos() * ry);
        for way in [along, along - 2.0 * QUARTER] {
            let (from, to) = (round(way - half), round(way + half - 2.0 * QUARTER));
            // against the outside's turn, so it is a hole
            let sweep = -(from - to).rem_euclid(4.0 * QUARTER);
            path.extend(Arc::new(centre, (rx, ry), from, sweep, 0.0).path_elements(TOLERANCE));
            path.close_path();
        }
    }
    face(path, 0.0, true)
}

/// A sheet of paper, its top end rolled forward and its bottom end back.
fn scroll(w: f64, h: f64, adj: &[f64]) -> Vec<Face> {
    let d = w.min(h) * adj.first().copied().unwrap_or(12_500.0).clamp(0.0, 25_000.0) / 100_000.0;
    let r = d / 2.0;
    let sheet = Pen::at(d, h - d)
        .round(d + r, r, r, 2.0, 1.0)
        .round(w - r, r, r, 3.0, 2.0)
        .to(w - d, d)
        .round(w - d - r, h - r, r, 0.0, 1.0)
        .round(r, h - r, r, 1.0, 2.0)
        .close();
    let top = Pen::at(d + r, 0.0).round(d + r, r, r, 3.0, 2.0).round(d + r, r * 1.5, r / 2.0, 1.0, 2.0).to(2.0 * d, r);
    let bottom = Pen::at(r, h).round(r, h - r, r, 1.0, -1.0).to(r, h - r).round(r, h - r / 2.0, r / 2.0, 3.0, -2.0).close();
    vec![
        face(sheet, 0.0, true),
        face(top.close(), -SHADE, true),
        face(bottom, -SHADE, true),
        line(Pen::at(d + r, d).to(w - d, d).0),
        line(Pen::at(d, h - d).to(d, h - r).0),
    ]
}

/// An action button: its box, with raised sides as Word's older ones have where `adj` says how
/// wide, and its symbol.
fn button(what: &str, w: f64, h: f64, adj: &[f64]) -> Option<Vec<Face>> {
    let mut faces = match adj.first() {
        Some(side) => crate::Preset { adj: vec![*side], ..crate::Preset::new("bevel") }.faces(w as f32, h as f32),
        None => vec![face(Rect::new(0.0, 0.0, w, h).to_path(TOLERANCE), 0.0, true)],
    };
    // the symbol is drawn from -1 to 1 each way
    let size = w.min(h) * 3.0 / 8.0;
    let place = Affine::translate((w / 2.0, h / 2.0)) * Affine::scale(size);
    let mut draw = |path: BezPath, shade: f32| faces.push(face(place * path, shade, true));
    let dark = -SHADE;
    let bar = |x0: f64, y0: f64, x1: f64, y1: f64| Rect::new(x0, y0, x1, y1).to_path(TOLERANCE);
    let disc = |x: f64, y: f64, r: f64| Circle::new((x, y), r).to_path(TOLERANCE);
    match what {
        "Help" => {
            draw(Pen::at(-0.62, -0.4).round(0.0, -0.4, 0.6, 2.0, 2.6).to(0.15, 0.45).to(-0.15, 0.45).round(0.0, -0.4, 0.28, 0.9, -2.9).close(), dark);
            draw(disc(0.0, 0.8, 0.18), dark);
        }
        "Information" => {
            draw(disc(0.0, 0.0, 1.0), dark);
            draw(disc(0.0, -0.6, 0.2), SHADE);
            draw(Pen::at(-0.3, -0.25).to(0.17, -0.25).to(0.17, 0.6).to(0.33, 0.6).to(0.33, 0.76).to(-0.33, 0.76).to(-0.33, 0.6).to(-0.17, 0.6).to(-0.17, -0.09).to(-0.3, -0.09).close(), SHADE);
        }
        "Home" => {
            draw(bar(0.4, -0.85, 0.65, -0.3), -SHADE / 2.0);
            draw(bar(-0.7, 0.0, 0.7, 1.0), -SHADE / 2.0);
            draw(Pen::at(0.0, -1.0).to(1.0, 0.0).to(-1.0, 0.0).close(), dark);
            draw(bar(-0.15, 0.45, 0.15, 1.0), dark);
        }
        "Return" => draw(
            Pen::at(-1.0, -0.55).to(-0.5, -0.55).round(-0.2, 0.2, 0.3, 2.0, -1.0).round(0.0, 0.2, 0.3, 1.0, -1.0).to(0.3, -0.5).to(0.0, -0.5).to(0.5, -1.0).to(1.0, -0.5).to(0.75, -0.5).round(0.0, 0.2, 0.75, 0.0, 1.0).round(-0.25, 0.2, 0.75, 1.0, 1.0).close(),
            dark,
        ),
        "Document" => {
            draw(Pen::at(-0.7, -1.0).to(0.25, -1.0).to(0.7, -0.55).to(0.7, 1.0).to(-0.7, 1.0).close(), -SHADE / 2.0);
            draw(Pen::at(0.25, -1.0).to(0.7, -0.55).to(0.25, -0.55).close(), dark);
        }
        "Sound" => {
            draw(Pen::at(-1.0, -0.35).to(-0.5, -0.35).to(0.15, -1.0).to(0.15, 1.0).to(-0.5, 0.35).to(-1.0, 0.35).close(), dark);
            for (y0, y1) in [(-0.35, -0.7), (0.0, 0.0), (0.35, 0.7)] {
                faces.push(line(place * Pen::at(0.4, y0).to(1.0, y1).0));
            }
        }
        // The others are drawn well: the library's symbol, without its box.
        "Blank" => {}
        _ => faces.extend(build(&format!("actionButton{what}"), w, h, &[])?.paths.into_iter().skip(1).map(|p| face(p.path, dark, p.stroke))),
    }
    Some(faces)
}
