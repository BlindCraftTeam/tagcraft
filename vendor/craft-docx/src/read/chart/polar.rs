use super::canvas::{Rect, clip_text, point_segments, widest};
use super::format::format_value;
use super::ink::{Ink, fill_with};
use super::labels::{draw_data_labels, label_size, leader, spread};
use super::model::{DataLabel, Kind, LabelPos};
use super::plot::{has_values, markers};
use super::stage::Axes;
use super::{Chart, FRAC_PI_2, GAP, GRID, GraphicItem, LINE, PathSeg, ShapeKind, TAU, TextAlign, film};

/// How far slice `i` of series `j` is pulled out, as a share of the radius.
pub(super) fn pulled(c: &Chart, j: usize, i: usize) -> f64 {
    let s = c.series.get(j);
    c.point(j, i).and_then(|p| p.explosion).or(s.map(|s| s.explosion)).unwrap_or(0.0) / 100.0
}

/// The widest and the tallest of the labels that stand outside the pie.
pub(super) fn outside_labels(c: &Chart, vals: &[f64], total: f64, area: Rect) -> (f32, f32) {
    let outside = |i: usize| {
        let t = c.tag(0, i, Some(vals[i] / total))?;
        let (w, h) = label_size(&t.text, &t.look, &c.face);
        let out = match t.pos {
            Some(LabelPos::OutEnd) => true,
            Some(LabelPos::BestFit) | None => !fits(vals[i] / total, area.w.min(area.h) as f64 / 2.0, w, h),
            _ => false,
        };
        out.then_some((w, h))
    };
    (0..vals.len()).filter(|i| vals[*i] > 0.0).filter_map(outside).fold((0.0f32, 0.0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)))
}

/// The room the labels outside a flat pie need round it.
fn label_room(c: &Chart, vals: &[f64], total: f64, area: Rect) -> f64 {
    let (w, h) = outside_labels(c, vals, total, area);
    // The pie is as tall as its area at most: the labels at its sides have what is left over.
    let spare = ((area.w - area.h) / 2.0).max(0.0);
    f64::from((w - spare).max(h).max(0.0).min(area.w.min(area.h) * 0.25))
}

/// Whether a label `w` x `h` points has room inside a slice that is `share` of a pie of radius `r`.
pub(super) fn fits(share: f64, r: f64, w: f32, h: f32) -> bool {
    let across = 2.0 * r * 0.65 * (share * TAU / 2.0).min(FRAC_PI_2).sin();
    f64::from(w.max(h)) <= across && f64::from(w) <= r * 0.7
}

/// A slice's label: inside it (`at` from the middle), or outside past `r`, about the angle `t`.
pub(super) fn slice_label(tag: super::labels::Tag, (cx, cy): (f64, f64), r: f64, at: f64, t: f64, inside: bool) -> DataLabel {
    let (x, y) = polar(cx, cy, if inside { at } else { r + 2.0 }, t);
    let (sin, cos) = t.sin_cos();
    let pos = if inside {
        LabelPos::Above
    } else if sin.abs() < 0.3 {
        if cos > 0.0 { LabelPos::Above } else { LabelPos::Below }
    } else if sin > 0.0 {
        LabelPos::Right
    } else {
        LabelPos::Left
    };
    DataLabel { x: x as f32, y: y as f32, text: tag.text, inside, pos, off: if inside { 0.0 } else { 1.0 }, look: tag.look }
}

/// TagCraft: most slices with shadows of their own.
const MAX_LIT: usize = 100;

/// A pie or doughnut chart in `area`: one pie, or a ring for each series, the first the inmost.
pub(super) fn pie(out: &mut Vec<GraphicItem>, c: &Chart, area: Rect, whole: bool) {
    let rings = if c.kind == Kind::Doughnut { c.series.len().clamp(1, MAX_RINGS) } else { 1 };
    let full = (area.w.min(area.h) / 2.0 - 2.0) as f64;
    let (cx, cy) = ((area.x + area.w / 2.0) as f64, (area.y + area.h / 2.0) as f64);
    let mut labels = Vec::new();
    for j in 0..rings {
        let Some(s) = c.series.get(j) else { break };
        let vals: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
        let total: f64 = vals.iter().sum();
        if !(total > 0.0 && total.is_finite() && full >= 1.0) {
            continue;
        }
        let last = j + 1 == rings;
        let room = if c.kind == Kind::Pie && !whole { label_room(c, &vals, total, area) } else { 0.0 };
        // The slice pulled out furthest still has room: the pie shrinks for it, as Word's does.
        let most = (0..vals.len()).filter(|i| vals[*i] > 0.0).map(|i| pulled(c, rings - 1, i)).fold(0.0, f64::max);
        let whole = (full - room) / (1.0 + most);
        let hole = if c.kind == Kind::Doughnut { whole * c.hole as f64 } else { 0.0 };
        let wide = (whole - hole) / rings as f64;
        let (r, inner) = if rings == 1 { (whole, hole) } else { (hole + wide * (j + 1) as f64, hole + wide * j as f64) };
        let mut a = c.first_angle.to_radians();
        // TagCraft: the shadows and glows of all slices are under all of them.
        let lit = |i: usize| c.point_paint(j, i).filter(|_| vals.len() <= MAX_LIT).and_then(|p| p.unlit().1);
        let mut from = a;
        for (i, v) in vals.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let to = from + v / total * TAU;
            if let Some(fx) = lit(i) {
                let (cx, cy) = if last { polar(cx, cy, whole * pulled(c, j, i), (from + to) / 2.0) } else { (cx, cy) };
                film::behind(out, &slice(cx, cy, r, inner, from, to), &fx.round, None);
            }
            from = to;
        }
        for (i, v) in vals.iter().enumerate() {
            if *v <= 0.0 {
                continue;
            }
            let b = a + v / total * TAU;
            let mid = (a + b) / 2.0;
            let (cx, cy) = if last { polar(cx, cy, whole * pulled(c, j, i), mid) } else { (cx, cy) };
            let segs = slice(cx, cy, r, inner, a, b);
            let own = c.point(j, i);
            if !(own.is_some_and(|p| p.no_fill && p.fill.is_none()) || (s.no_fill && own.is_none_or(|p| p.fill.is_none()))) {
                fill_with(out, segs.clone(), c.point_colour(j, i), c.point_paint(j, i).and_then(|p| p.unlit().0).as_ref(), vals.len());
            }
            if let Some(ink) = c.point_edge(j, i) {
                ink.draw(out, segs);
            }
            if let Some(tag) = c.tag(j, i, Some(v / total)) {
                // Halfway across the ring (pie: two thirds out from the centre).
                let at = if inner > 0.0 { (r + inner) / 2.0 } else { r * 0.65 };
                let (w, h) = label_size(&tag.text, &tag.look, &c.face);
                let (at, inside) = match tag.pos.filter(|_| c.kind == Kind::Pie) {
                    Some(LabelPos::OutEnd) => (at, false),
                    Some(LabelPos::InEnd) => ((r - f64::from(w.max(h)) / 2.0).max(at), true),
                    Some(LabelPos::BestFit) => (at, fits(v / total, r, w, h)),
                    // Word's own choice for a pie, where the file has none.
                    None if c.kind == Kind::Pie => (at, fits(v / total, r, w, h)),
                    _ => (at, true),
                };
                let to = tag.leader;
                let l = slice_label(tag, (cx, cy), r, at, mid, inside);
                if to {
                    let (x, y) = polar(cx, cy, r, mid);
                    leader(out, &l, (x as f32, y as f32), c.page);
                }
                labels.push(l);
            }
            a = b;
        }
    }
    if c.kind == Kind::Pie {
        spread(&mut labels, &c.face, cy as f32, c.page);
    }
    draw_data_labels(out, &labels, &c.face, false, c.page);
}

/// Most rings of a doughnut chart.
const MAX_RINGS: usize = 50;

/// The outline of a slice between the angles `a` and `b`, or of a piece of a ring round `inner`.
pub(super) fn slice(cx: f64, cy: f64, r: f64, inner: f64, a: f64, b: f64) -> Vec<PathSeg> {
    let mut segs = Vec::new();
    if inner > 0.0 {
        segs.push(pt(polar(cx, cy, r, a)));
        arc(&mut segs, (cx, cy, r), a, b);
        segs.push(line_to(polar(cx, cy, inner, b)));
        arc(&mut segs, (cx, cy, inner), b, a);
    } else {
        segs.push(pt((cx, cy)));
        segs.push(line_to(polar(cx, cy, r, a)));
        arc(&mut segs, (cx, cy, r), a, b);
    }
    segs.push(PathSeg::Close);
    segs
}

/// A radar chart in `area`: category spokes from the centre, concentric grid polygons at the value
/// ticks, one polygon per series (filled, or outlined with markers) and the category labels at the
/// spoke ends. The lowest tick is the centre.
pub(super) fn radar(out: &mut Vec<GraphicItem>, c: &Chart, area: Rect) {
    const MARKER: f32 = 5.0;
    if c.n == 0 {
        return;
    }
    let lh = c.text_size * LINE;
    let map = Axes::of(c).vs;
    let vs = map.s;
    let face = c.val.text.on(&c.face);
    let names = c.cat.text.on(&c.face);
    let labelled = c.cats.iter().any(|s| !s.is_empty());
    let side = if labelled { widest(&c.cats, &names).min(area.w * 0.25) + GAP + 2.0 } else { 0.0 };
    let vert = if labelled { lh + GAP } else { 0.0 };
    let r = ((area.w / 2.0 - side).min(area.h / 2.0 - vert) - 2.0) as f64;
    if r.is_nan() || r < 8.0 {
        return;
    }
    let (cx, cy) = ((area.x + area.w / 2.0) as f64, (area.y + area.h / 2.0) as f64);
    let angle = |i: usize| i as f64 / c.n as f64 * TAU;
    let at = |v: f64, i: usize| {
        let t = map.t(v).clamp(0.0, 1.0);
        polar(cx, cy, r * t, angle(i))
    };
    let ticks = map.ticks();
    let grid = c.val.grid_ink.clone().unwrap_or(Ink::new(GRID, 0.75));
    if c.val.grid {
        for t in ticks.iter().skip(1) {
            let mut segs: Vec<PathSeg> = (0..c.n).map(|i| if i == 0 { pt(at(*t, i)) } else { line_to(at(*t, i)) }).collect();
            segs.push(PathSeg::Close);
            grid.draw(out, segs);
        }
    }
    for i in 0..c.n {
        let end = polar(cx, cy, r, angle(i));
        grid.draw(out, vec![pt((cx, cy)), line_to(end)]);
    }
    let mut labels = Vec::new();
    for (j, s) in c.series.iter().enumerate().filter(|(_, s)| has_values(s)) {
        let col = c.series_colour(j);
        // A missing value counts as the centre, as Word draws it.
        let ring: Vec<(f64, f64)> = (0..c.n).map(|i| at(s.values.get(i).copied().flatten().unwrap_or(vs.lo), i)).collect();
        let mut segs: Vec<PathSeg> = ring.iter().enumerate().map(|(i, p)| if i == 0 { pt(*p) } else { line_to(*p) }).collect();
        segs.push(PathSeg::Close);
        if c.radar_fill {
            fill_with(out, segs.clone(), col, c.series_paint(j).as_ref(), c.series.len());
        }
        let pts: Vec<Option<(f32, f32)>> = ring.iter().map(|p| Some((p.0 as f32, p.1 as f32))).collect();
        if c.segmented(j) && s.line {
            point_segments(out, &pts, true, |i| c.line_ink(j, i));
        } else if s.line {
            c.series_ink(j).draw(out, segs);
        }
        // TagCraft: markers as the file has them; upstream's dots where nothing measures them.
        if c.draws_markers(j) && film::rolling() {
            let there: Vec<_> = pts.iter().enumerate().map(|(i, p)| p.filter(|_| s.values.get(i).copied().flatten().is_some())).collect();
            markers(out, c, j, &there);
        }
        for (i, p) in ring.iter().enumerate() {
            if c.draws_markers(j) && !film::rolling() && s.values.get(i).copied().flatten().is_some() {
                let rect = [p.0 as f32 - MARKER / 2.0, p.1 as f32 - MARKER / 2.0, MARKER, MARKER];
                out.push(GraphicItem::Shape {
                    rect,
                    kind: ShapeKind::Ellipse,
                    fill: Some(c.point(j, i).and_then(|p| p.marker).or(s.marker_color).unwrap_or_else(|| c.auto_point_colour(j, i))),
                    stroke: None,
                    stroke_width: 0.0,
                    alpha: 1.0,
                });
            }
            if let Some(tag) = c.tag(j, i, None) {
                let (x, y) = (p.0 as f32, p.1 as f32);
                labels.push(DataLabel { x, y, text: tag.text, inside: false, pos: LabelPos::Above, off: 0.0, look: tag.look });
            }
        }
    }
    draw_data_labels(out, &labels, &c.face, false, c.page);
    if !c.val.deleted && c.val.labels {
        for t in &ticks {
            let y = at(*t, 0).1 as f32;
            let by = c.val.units.as_ref().map_or(1.0, |u| u.0);
            let s = format_value(*t / by, &c.val_fmt, vs.step / by);
            let w = face.w(&s) + 4.0;
            face.put(out, Rect { x: cx as f32 - GAP / 2.0 - w, y: y - lh / 2.0, w, h: lh }, &s, TextAlign::Right, 0.0);
        }
    }
    if labelled {
        for (i, s) in c.cats.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let a = angle(i);
            let (x, y) = polar(cx, cy, r + GAP as f64, a);
            let (x, y) = (x as f32, y as f32);
            let w = side - GAP;
            let txt = clip_text(s, w, &names);
            let (sx, sy) = (a.sin(), a.cos());
            let (rect, align) = if sx > 0.2 {
                (Rect { x, y: y - lh / 2.0, w, h: lh }, TextAlign::Left)
            } else if sx < -0.2 {
                (Rect { x: x - w, y: y - lh / 2.0, w, h: lh }, TextAlign::Right)
            } else {
                let cw = (names.w(&txt) + 4.0).max(1.0);
                (Rect { x: x - cw / 2.0, y: if sy > 0.0 { y - lh } else { y }, w: cw, h: lh }, TextAlign::Center)
            };
            names.put(out, rect, &txt, align, 0.0);
        }
    }
}

/// A point at clockwise angle `t` (radians from 12 o'clock) on a circle of radius `r`.
pub(super) fn polar(cx: f64, cy: f64, r: f64, t: f64) -> (f64, f64) {
    (cx + r * t.sin(), cy - r * t.cos())
}

fn pt(p: (f64, f64)) -> PathSeg {
    PathSeg::Move(p.0 as f32, p.1 as f32)
}

fn line_to(p: (f64, f64)) -> PathSeg {
    PathSeg::Line(p.0 as f32, p.1 as f32)
}

/// Cubic segments along a circle from angle `a` to `b` (the current point is at `a`). Each piece
/// spans at most a quarter turn.
fn arc(segs: &mut Vec<PathSeg>, (cx, cy, r): (f64, f64, f64), a: f64, b: f64) {
    let n = (((b - a).abs() / FRAC_PI_2).ceil() as usize).clamp(1, 16);
    let d = (b - a) / n as f64;
    let k = 4.0 / 3.0 * (d / 4.0).tan();
    for j in 0..n {
        let t0 = a + d * j as f64;
        let t1 = t0 + d;
        let p0 = polar(cx, cy, r, t0);
        let p1 = polar(cx, cy, r, t1);
        let c1 = (p0.0 + k * r * t0.cos(), p0.1 + k * r * t0.sin());
        let c2 = (p1.0 - k * r * t1.cos(), p1.1 - k * r * t1.sin());
        segs.push(PathSeg::Cubic(c1.0 as f32, c1.1 as f32, c2.0 as f32, c2.1 as f32, p1.0 as f32, p1.1 as f32));
    }
}
