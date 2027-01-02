//! What joins the boxes of a diagram: arrows and lines (`conn`), and the room for words in a shape.

use super::Laid;
use super::place::Box4;
use super::tree::{Kind, Tree};
use super::values::Values;
use crate::xml::El;

/// An arrow or line between two boxes.
pub(super) enum Link {
    /// A ready-made shape, its adjustments, its box, and how far it is turned, degrees.
    Shape(&'static str, Vec<(&'static str, i64)>, Box4, f64),
    /// A shape the layout gives, its box, and how far it is turned.
    Own(String, Box4, f64),
    /// A line through points, curved or not, with heads at its start and end.
    Line(Vec<(f64, f64)>, bool, [bool; 2]),
}

/// Whether an adjustment of a ready-made shape is an angle.
fn angular(shape: &str, i: usize) -> bool {
    match shape {
        "pie" | "arc" | "chord" => i <= 2,
        "blockArc" => i <= 2,
        "circularArrow" | "leftCircularArrow" | "leftRightCircularArrow" => (2..=4).contains(&i),
        _ => false,
    }
}

/// The name and adjustments of the shape of a box.
pub(super) fn preset(shape: &El) -> (String, Vec<(String, i64)>) {
    let name = shape.attr("type").unwrap_or("").to_string();
    let adjust = shape.child("dgm:adjLst").into_iter().flat_map(|l| l.children("dgm:adj")).filter_map(|a| {
        let (i, val) = (a.attr("idx")?.parse::<usize>().ok()?, a.attr("val")?.parse::<f64>().ok()?);
        let val = if angular(&name, i) { val.rem_euclid(360.0) * 60_000.0 } else { val * 100_000.0 };
        Some((format!("adj{i}"), val.round() as i64))
    });
    let mut adjust: Vec<_> = adjust.collect();
    if let [(only, _)] = &mut adjust[..]
        && word_shapes::adjusts(&name) == 1
    {
        *only = "adj".into();
    }
    (name, adjust)
}

/// The name and adjustments of a shape put on a box by hand.
fn given(geometry: &El) -> Option<(String, Vec<(String, i64)>)> {
    let name = geometry.attr("prst")?.to_string();
    let adjust = geometry.child("a:avLst").into_iter().flat_map(|l| l.children("a:gd"));
    Some((name, adjust.filter_map(|g| Some((g.attr("name")?.to_string(), g.attr("fmla")?.strip_prefix("val ")?.trim().parse().ok()?))).collect()))
}

/// How far in from the sides of a box `w` by `h` its words start, for its shape.
pub(super) fn text_room(tree: &Tree, n: usize, w: f64, h: f64) -> [f64; 4] {
    let Some(shape) = tree.cells[n].shape else { return [0.0; 4] };
    let by_hand = tree.cells[n].look.and_then(|l| l.child("a:prstGeom")).and_then(given);
    let (name, adjust) = by_hand.unwrap_or_else(|| preset(shape));
    if name.is_empty()
        || name == "none"
        || name == "conn"
        || name == "rect"
        || matches!(super::place::pyramid_part(tree, n), Some((_, super::place::Part::Beside | super::place::Part::Words)))
    {
        return [0.0; 4];
    }
    // turned over, a pentagon keeps its whole width for words
    if name == "homePlate" && shape.attr("rot").and_then(|r| r.parse::<f64>().ok()).is_some_and(|r| r.abs() == 180.0) {
        return [0.0; 4];
    }
    let turned = quarter(shape);
    let (a, b) = if turned != 0 { (h, w) } else { (w, h) };
    let p = word_shapes::Preset::named(&name, |k| adjust.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
    let [l, t, r, d] = p.text(a.max(0.0) as f32, b.max(0.0) as f32).map(f64::from);
    match turned {
        1 => [d, l, t, r],
        -1 => [t, r, d, l],
        _ => [l, t, r, d],
    }
}

/// Which way the words of a box lie on their side with it.
pub(super) fn words_turned(tree: &Tree, n: usize) -> i8 {
    let c = &tree.cells[n];
    if matches!(c.params.get("autoTxRot"), Some(&("none" | "grav"))) { c.shape.map_or(0, quarter) } else { 0 }
}

/// Which way a shape that fills its box lying on its side is turned.
pub(super) fn quarter(shape: &El) -> i8 {
    match shape.attr("rot").and_then(|r| r.parse::<f64>().ok()).map(|r| r.rem_euclid(360.0)) {
        Some(r) if (r - 90.0).abs() < 0.5 => 1,
        Some(r) if (r - 270.0).abs() < 0.5 => -1,
        _ => 0,
    }
}

fn middle(b: &Box4) -> (f64, f64) {
    (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0)
}

/// How far from the middle of a box its side is that way.
fn reach(b: &Box4, round: bool, (x, y): (f64, f64)) -> f64 {
    let (x, y) = (x.abs().max(1.0e-9), y.abs().max(1.0e-9));
    if round { 0.5 / ((x / b[2].max(0.01)).powi(2) + (y / b[3].max(0.01)).powi(2)).sqrt() } else { (b[2] / 2.0 / x).min(b[3] / 2.0 / y) }
}

/// Where the words of an arrow stand, and how they are turned.
pub(super) fn arrow_words(link: &Link) -> Option<(Box4, f64)> {
    let Link::Shape(name, adjust, b, angle) = link else { return None };
    let p = word_shapes::Preset::named(name, |k| adjust.iter().find(|(n, _)| *n == k).map(|(_, v)| *v));
    let [l, t, r, d] = p.text(b[2] as f32, b[3] as f32).map(f64::from);
    // the words in an arrow that points back are not upside down
    let over = (90.01..270.01).contains(angle) && !name.ends_with("ircularArrow");
    Some((turned_about(b, [b[0] + l, b[1] + t, b[2] - l - r, b[3] - t - d], *angle), if over { angle + 180.0 } else { *angle }))
}

/// Where a box in another goes when that is turned about its middle.
fn turned_about(whole: &Box4, b: Box4, angle: f64) -> Box4 {
    let ((cx, cy), (x, y)) = (middle(whole), middle(&b));
    let (x, y) = (x - cx, y - cy);
    let (s, c) = angle.to_radians().sin_cos();
    [cx + x * c - y * s - b[2] / 2.0, cy + x * s + y * c - b[3] / 2.0, b[2], b[3]]
}

pub(super) struct Links<'a, 't, 'l> {
    pub tree: &'t Tree<'a>,
    pub v: &'l Values<'a, 't>,
    pub laid: &'l Laid,
}

impl<'a> Links<'a, '_, '_> {
    fn is_box(&self, n: usize) -> bool {
        let c = &self.tree.cells[n];
        c.alg != "conn" && c.shape.and_then(|s| s.attr("type")).is_some_and(|t| !t.is_empty() && t != "none") && self.laid.at[n][2] > 0.0
    }

    /// The first box drawn in a part of the diagram, or the one of a name.
    fn inside(&self, n: usize, name: Option<&str>) -> Option<usize> {
        let all = || std::iter::once(n).chain(self.v.under(n));
        match name {
            Some(name) => all().find(|k| self.tree.cells[*k].name == name),
            None => all().find(|k| self.is_box(*k)).or(Some(n)),
        }
    }

    /// The boxes a link stands between.
    fn ends(&self, n: usize) -> Option<(usize, usize)> {
        let cells = &self.tree.cells;
        let c = &cells[n];
        let parent = c.parent?;
        let (src, dst) = (c.params.get("srcNode").copied(), c.params.get("dstNode").copied());
        let beside = &cells[parent].kids;
        let here = beside.iter().position(|k| *k == n)?;
        let solid = |k: &&usize| cells[**k].alg != "conn" && (cells[**k].alg != "sp" || self.is_box(**k));
        let family = matches!(cells[parent].alg, "hierChild" | "hierRoot") && self.tree.data.points[c.point].kind == Kind::Parent;
        let (from, to) = if family {
            // from the box above to the one this step leads to
            let root = std::iter::successors(Some(parent), |p| cells[*p].parent).find(|p| cells[*p].alg == "hierRoot").unwrap_or(parent);
            (Some(root), beside[here + 1..].iter().find(solid).copied())
        } else {
            let after = beside[here + 1..].iter().find(solid).or_else(|| if cells[parent].alg == "cycle" { beside.iter().find(solid) } else { None });
            (beside[..here].iter().rev().find(solid).copied(), after.copied())
        };
        let named = |name: &str, near: Option<usize>| {
            near.and_then(|k| self.inside(k, Some(name))).or_else(|| {
                // the one of that name nearest after it, then before
                let all: Vec<usize> = std::iter::successors(Some(parent), |p| cells[*p].parent).find_map(|p| {
                    let found: Vec<usize> = self.v.under(p).into_iter().filter(|k| cells[*k].name == name).collect();
                    (!found.is_empty()).then_some(found)
                })?;
                all.iter().find(|k| **k > n).or(all.last()).copied()
            })
        };
        let from = match src {
            Some(name) => named(name, from),
            None => from.and_then(|k| self.inside(k, None)),
        };
        let beside = to.and_then(|k| self.inside(k, None));
        let to = match dst {
            Some(name) => named(name, to),
            None => beside,
        };
        // one that would lead back to where it starts leads to the box beside it
        let to = if to == from { beside } else { to };
        Some((from?, to?)).filter(|(a, b)| a != b)
    }

    pub fn link(&self, n: usize) -> Option<Link> {
        let c = &self.tree.cells[n];
        let (from, to) = self.ends(n)?;
        let (a, b) = (self.laid.at[from], self.laid.at[to]);
        let param = |name: &str, usual: &'a str| c.params.get(name).copied().unwrap_or(usual);
        let round = |k: usize| self.tree.cells[k].shape.and_then(|s| s.attr("type")) == Some("ellipse");
        let heads = [param("begSty", "noArr") == "arr", param("endSty", "arr") == "arr"];
        let bare = heads == [false; 2];
        let (route, begin, end) = (param("connRout", "stra"), param("begPts", "auto"), param("endPts", "auto"));
        let flat = param("dim", "2D") == "1D";
        let (ma, mb) = (middle(&a), middle(&b));
        let aim = {
            let d = (mb.0 - ma.0, mb.1 - ma.1);
            let long = d.0.hypot(d.1).max(1.0e-6);
            (d.0 / long, d.1 / long)
        };
        let free = |p: &str| matches!(p, "auto" | "radial" | "");
        let edge = |bx: &Box4, k: usize, m: (f64, f64), way: (f64, f64)| {
            let r = reach(bx, round(k), way);
            (m.0 + way.0 * r, m.1 + way.1 * r)
        };
        // the nearest two of the points each end may have
        let spots = |names: &str, bx: &Box4| -> Vec<((f64, f64), (f64, f64))> { names.split_whitespace().filter_map(|p| spot(p, bx)).collect() };
        let firsts = if free(begin) { vec![(edge(&a, from, ma, aim), aim)] } else { spots(begin, &a) };
        let seconds = if free(end) { vec![(edge(&b, to, mb, (-aim.0, -aim.1)), (-aim.0, -aim.1))] } else { spots(end, &b) };
        let far = |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).hypot(p.1 - q.1);
        let (p, q) = firsts.iter().flat_map(|p| seconds.iter().map(move |q| (*p, *q))).min_by(|x, y| far(x.0.0, x.1.0).total_cmp(&far(y.0.0, y.1.0)))?;
        let dist = far(p.0, q.0);
        let pad = |t: &'static str, usual: f64| {
            let Some(own) = c.constraints.iter().rev().find(|k| k.attr("type") == Some(t) && matches!(k.attr("for"), None | Some("self"))) else {
                return if self.v.has(n, t) { self.v.get(n, t) } else { usual * dist };
            };
            if own.attr("refType") == Some("connDist") { super::values::number(own, "fact").unwrap_or(1.0) * dist } else { self.v.get(n, t) }
        };
        let (before, after) = (pad("begPad", 0.22), pad("endPad", 0.25));
        if flat {
            if route == "bend" {
                return Some(Link::Line(self.bent(n, p, q), false, heads));
            }
            let d = ((q.0.0 - p.0.0) / dist.max(1.0e-6), (q.0.1 - p.0.1) / dist.max(1.0e-6));
            let (s, e) = ((p.0.0 + d.0 * before, p.0.1 + d.1 * before), (q.0.0 - d.0 * after, q.0.1 - d.1 * after));
            if matches!(route, "curve" | "longCurve") {
                // round the middle of what they stand in
                let m = c.parent.map(|k| middle(&self.laid.at[k])).unwrap_or(((s.0 + e.0) / 2.0, (s.1 + e.1) / 2.0));
                return Some(Link::Line(arc(s, e, m), true, heads));
            }
            return Some(Link::Line(vec![s, e], false, heads));
        }
        let thick = self.v.get(n, "h").abs();
        if matches!(route, "curve" | "longCurve")
            && let Some(l) = self.around(n, p.0, q.0, bare)
        {
            return Some(l);
        }
        let d = ((q.0.0 - p.0.0) / dist.max(1.0e-6), (q.0.1 - p.0.1) / dist.max(1.0e-6));
        let long = (dist - before - after).max(0.0);
        let m = (p.0.0 + d.0 * (before + long / 2.0), p.0.1 + d.1 * (before + long / 2.0));
        // a shape of its own, as large as the layout has it
        if let Some(own) = c.shape.filter(|s| !matches!(s.attr("type"), None | Some("" | "conn"))) {
            let by = own.attr("rot").and_then(|r| r.parse::<f64>().ok()).unwrap_or(0.0);
            let along = self.v.get(n, "w").abs().min(long);
            let (w, h) = if quarter(own) != 0 { (thick, along) } else { (along, thick) };
            return Some(Link::Own(
                own.attr("type").unwrap_or("rect").to_string(),
                [m.0 - w / 2.0, m.1 - h / 2.0, w, h],
                (d.1.atan2(d.0).to_degrees() + by).rem_euclid(360.0),
            ));
        }
        let (shape, adjust) = match heads {
            [true, true] => ("leftRightArrow", vec![("adj1", 60_000), ("adj2", 50_000)]),
            [true, false] => ("leftArrow", vec![("adj1", 60_000), ("adj2", 50_000)]),
            [false, true] => ("rightArrow", vec![("adj1", 60_000), ("adj2", 50_000)]),
            _ => ("rect", Vec::new()),
        };
        Some(Link::Shape(shape, adjust, [m.0 - long / 2.0, m.1 - thick / 2.0, long, thick], d.1.atan2(d.0).to_degrees().rem_euclid(360.0)))
    }

    /// An arrow on a ring, or only a line (`bare`): `diam` across, as thick as `h` and with a head as wide as `hArH`.
    fn around(&self, n: usize, p: (f64, f64), q: (f64, f64), bare: bool) -> Option<Link> {
        let given = self.v.get(n, "diam");
        let across = given.abs();
        let half = (p.0 - q.0).hypot(p.1 - q.1) / 2.0;
        if across <= 0.0 || half <= 0.01 {
            return None;
        }
        let r = (across / 2.0).max(half * 1.001);
        let back = given < 0.0;
        let m = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let d = ((q.0 - p.0) / (2.0 * half), (q.1 - p.1) / (2.0 * half));
        let rise = (r * r - half * half).sqrt() * if back { -1.0 } else { 1.0 };
        let c = (m.0 - d.1 * rise, m.1 + d.0 * rise);
        let angle = |p: (f64, f64)| (p.1 - c.1).atan2(p.0 - c.0).to_degrees().rem_euclid(360.0);
        let turn = |a: f64| (a.rem_euclid(360.0) * 60_000.0).round() as i64;
        if bare {
            const THIN: f64 = 1.7;
            let side = 2.0 * r + THIN / 2.0;
            let (from, to) = if back { (q, p) } else { (p, q) };
            let adjust = vec![("adj1", turn(angle(from))), ("adj2", turn(angle(to))), ("adj3", (THIN / side * 100_000.0).round() as i64)];
            return Some(Link::Shape("blockArc", adjust, [c.0 - side / 2.0, c.1 - side / 2.0, side, side], 0.0));
        }
        let stem = {
            let s = self.v.get(n, "stemThick");
            if s > 0.0 { s } else { self.v.get(n, "h") * 0.6 }
        };
        let head = {
            let h = self.v.get(n, "hArH");
            if h > 0.0 { h } else { self.v.get(n, "h") }
        }
        .max(stem);
        let side = 2.0 * r + head;
        let part = |v: f64| (v / side * 100_000.0).round() as i64;
        let tip = (head / r / 2.0).to_degrees().clamp(0.1, 80.0);
        let (from, to) = (angle(p), angle(q));
        let adjust = vec![
            ("adj1", part(stem)),
            ("adj2", (tip * 60_000.0).round() as i64),
            ("adj3", turn(if back { to + tip } else { to - tip })),
            ("adj4", turn(from)),
            ("adj5", part(head / 2.0)),
        ];
        Some(Link::Shape(if back { "leftCircularArrow" } else { "circularArrow" }, adjust, [c.0 - side / 2.0, c.1 - side / 2.0, side, side], 0.0))
    }

    /// A line with corners between two points, leaving each the way it faces.
    fn bent(&self, n: usize, (p, out): ((f64, f64), (f64, f64)), (q, back): ((f64, f64), (f64, f64))) -> Vec<(f64, f64)> {
        let c = &self.tree.cells[n];
        let upright = |w: (f64, f64)| w.1.abs() > w.0.abs();
        let own = if self.v.has(n, "bendDist") { Some(self.v.get(n, "bendDist")).filter(|d| *d > 0.0) } else { None };
        match (upright(out), upright(back)) {
            (true, true) => {
                let whole = q.1 - p.1;
                let bend = own.map_or(whole.abs() / 2.0, |d| d.min(whole.abs())) * whole.signum();
                let y = if c.params.get("bendPt") == Some(&"end") {
                    q.1 - bend
                } else if c.params.get("bendPt") == Some(&"beg") {
                    p.1 + bend
                } else {
                    p.1 + whole / 2.0
                };
                if (p.0 - q.0).abs() < 0.05 { vec![p, q] } else { vec![p, (p.0, y), (q.0, y), q] }
            }
            (false, false) => {
                let whole = q.0 - p.0;
                let bend = own.map_or(whole.abs() / 2.0, |d| d.min(whole.abs())) * whole.signum();
                let x = if c.params.get("bendPt") == Some(&"end") {
                    q.0 - bend
                } else if c.params.get("bendPt") == Some(&"beg") {
                    p.0 + bend
                } else {
                    p.0 + whole / 2.0
                };
                if (p.1 - q.1).abs() < 0.05 { vec![p, q] } else { vec![p, (x, p.1), (x, q.1), q] }
            }
            (true, false) => vec![p, (p.0, q.1), q],
            (false, true) => vec![p, (q.0, p.1), q],
        }
    }
}

/// A point on the edge of a box by its name, and the way out of the box there.
fn spot(name: &str, b: &Box4) -> Option<((f64, f64), (f64, f64))> {
    let (x, y) = middle(b);
    let (r, d) = (b[0] + b[2], b[1] + b[3]);
    Some(match name {
        "bCtr" => ((x, d), (0.0, 1.0)),
        "tCtr" => ((x, b[1]), (0.0, -1.0)),
        "midL" => ((b[0], y), (-1.0, 0.0)),
        "midR" => ((r, y), (1.0, 0.0)),
        "bL" => ((b[0], d), (0.0, 1.0)),
        "bR" => ((r, d), (0.0, 1.0)),
        "tL" => ((b[0], b[1]), (0.0, -1.0)),
        "tR" => ((r, b[1]), (0.0, -1.0)),
        "ctr" => ((x, y), (0.0, 1.0)),
        _ => return None,
    })
}

/// Points of a curve from `s` to `e` round `m`: the two between them steer it.
fn arc(s: (f64, f64), e: (f64, f64), m: (f64, f64)) -> Vec<(f64, f64)> {
    let (a, b) = ((s.1 - m.1).atan2(s.0 - m.0), (e.1 - m.1).atan2(e.0 - m.0));
    let (ra, rb) = ((s.0 - m.0).hypot(s.1 - m.1), (e.0 - m.0).hypot(e.1 - m.1));
    let mut turn = b - a;
    if turn > std::f64::consts::PI {
        turn -= std::f64::consts::TAU;
    } else if turn < -std::f64::consts::PI {
        turn += std::f64::consts::TAU;
    }
    let k = 4.0 / 3.0 * (turn / 4.0).tan();
    vec![s, (s.0 - ra * k * a.sin(), s.1 + ra * k * a.cos()), (e.0 + rb * k * b.sin(), e.1 - rb * k * b.cos()), e]
}
