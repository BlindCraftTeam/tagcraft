use super::canvas::{Rect, clip_text, point_segments, widest};
use super::format::format_value;
use super::ink::{Face, Ink, fill_with};
use super::labels::{Tag, draw_data_labels, label_size, leader, spread};
use super::model::{DataLabel, Kind, LabelPos};
use super::plot::{has_values, markers};
use super::stage::Axes;
use super::{Chart, FRAC_PI_2, GAP, GRID, GraphicItem, LINE, PathSeg, ShapeKind, TAU, TextAlign, film};

/// How far slice `i` of series `j` is pulled out, as a share of the radius.
pub(super) fn pulled(c: &Chart, j: usize, i: usize) -> f64 {
    let s = c.series.get(j);
    c.point(j, i).and_then(|p| p.explosion).or(s.map(|s| s.explosion)).unwrap_or(0.0) / 100.0
}

/// A slice from the angle `a` to `b` of a pie of radius `r` about `mid`, for the place of its label:
/// seen at a tilt (`flat` is 1 from straight above), `drop` points thick.
#[derive(Clone, Copy)]
pub(super) struct Wedge {
    pub(super) mid: (f64, f64),
    pub(super) r: f64,
    pub(super) a: f64,
    pub(super) b: f64,
    pub(super) flat: f64,
    pub(super) drop: f64,
}

/// Room Word keeps round a label's words, points: both sides together, and above with below.
const ROUND: (f64, f64) = (3.2, 3.6);

impl Wedge {
    fn on(&self, far: f64, t: f64) -> (f64, f64) {
        (self.mid.0 + far * t.sin(), self.mid.1 - far * t.cos() * self.flat)
    }

    /// The middle of its outer edge.
    pub(super) fn rim(&self) -> (f64, f64) {
        self.on(self.r, (self.a + self.b) / 2.0)
    }

    /// Whether the point (`x`, `y`) is in this slice.
    fn holds(&self, (x, y): (f64, f64)) -> bool {
        let (x, y) = (x - self.mid.0, (y - self.mid.1) / self.flat);
        let turn = (x.atan2(-y) - self.a).rem_euclid(TAU);
        x.hypot(y) <= self.r * 1.01 && (self.b - self.a > TAU - 1e-6 || turn <= self.b - self.a + 0.02 || turn > TAU - 0.02)
    }

    /// The middle of a label of `w` x `h` points that ends at the slice's edge.
    fn end(&self, (w, h): (f64, f64)) -> (f64, f64) {
        let t = (self.a + self.b) / 2.0;
        self.on((self.r - (w / 2.0 * t.sin().abs() + h / 2.0 / self.flat * t.cos().abs())).max(0.0), t)
    }

    /// Whether the slice has room for that label: its corners are between the slice's sides.
    fn fits(&self, (w, h): (f64, f64)) -> bool {
        let t = (self.a + self.b) / 2.0;
        let (x, y) = self.end((w, h));
        let far = self.r - (w / 2.0 * t.sin().abs() + h / 2.0 / self.flat * t.cos().abs());
        let long = Wedge { r: self.r * 2.0, ..*self };
        // Word's own margin round the words may stand over the side.
        let (w, h) = (w - ROUND.0 - 4.0, h - ROUND.1);
        far > 0.0 && [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().all(|(i, j)| long.holds((x + i * w / 2.0, y + j * h / 2.0)))
    }

    /// The middle of the label `tag` of `w` x `h` points, and whether it is in the slice: where the
    /// file puts it, else at the slice's outer end where it fits in there, else beyond the edge.
    /// Word moves a label by hand from beyond the edge, unless its place is another.
    pub(super) fn seat(&self, tag: &Tag, (w, h): (f32, f32)) -> ((f64, f64), bool) {
        let size = (f64::from(w) + ROUND.0, f64::from(h) + ROUND.1);
        let t = (self.a + self.b) / 2.0;
        let (fixed, inside) = match tag.pos {
            Some(LabelPos::OutEnd) => (true, None),
            Some(LabelPos::InEnd) => (true, Some(self.end(size))),
            Some(LabelPos::BestFit) | None if tag.look.moved.is_some() => (true, None),
            Some(LabelPos::BestFit) | None => (false, self.fits(size).then(|| self.end(size))),
            _ => (true, Some(self.on(self.r * 0.5, t))),
        };
        if let Some(at) = inside {
            return (at, true);
        }
        let (sin, cos) = t.sin_cos();
        let (x, y) = self.rim();
        // Over or under a slice that points straight up or down, else beside it.
        let side = if sin.abs() < if fixed { 0.09 } else { 0.3 } { 0.0 } else { sin.signum() };
        let up = if side == 0.0 { cos.signum() } else { cos };
        ((x + side * size.0 / 2.0, y - up * size.1 / 2.0 + if cos < 0.0 { self.drop } else { 0.0 }), false)
    }

    /// The label `tag` in its place.
    pub(super) fn label(&self, tag: Tag, face: &Face) -> DataLabel {
        let ((x, y), inside) = self.seat(&tag, label_size(&tag.text, &tag.look, face));
        let free = !inside && tag.look.moved.is_none() && matches!(tag.pos, Some(LabelPos::BestFit) | None);
        let pos = if free { LabelPos::BestFit } else { LabelPos::Center };
        DataLabel { x: x as f32, y: y as f32, text: tag.text, inside, pos, off: 0.0, look: tag.look }
    }
}

/// The largest radius up to `full` at which the labels beside the slices `wedges` makes of it are
/// inside `area`; no less than half of `full`.
pub(super) fn with_room(c: &Chart, vals: &[f64], total: f64, full: f64, area: Rect, wedges: impl Fn(f64) -> Vec<(usize, Wedge)>) -> f64 {
    let tags: Vec<_> = (0..vals.len().min(MAX_LIT)).map(|i| c.tag(0, i, Some(vals[i] / total)).map(|t| (label_size(&t.text, &t.look, &c.face), t))).collect();
    let all_in = |r: f64| {
        wedges(r).iter().filter_map(|(i, s)| Some((s, tags.get(*i)?.as_ref()?))).all(|(s, ((w, h), t))| {
            let ((x, y), inside) = s.seat(t, (*w, *h));
            let (x, y, w, h) = (x as f32, y as f32, w + ROUND.0 as f32, h + ROUND.1 as f32);
            inside || (x - w / 2.0 >= area.x && x + w / 2.0 <= area.right() && y - h / 2.0 >= area.y && y + h / 2.0 <= area.bottom())
        })
    };
    (0..=20).map(|k| full * (1.0 - f64::from(k) / 40.0)).find(|r| all_in(*r)).unwrap_or(full / 2.0)
}

/// The lines from slices' edges to the labels of a pie that are away from them, then the labels.
pub(super) fn slice_labels(out: &mut Vec<GraphicItem>, c: &Chart, labels: Vec<(DataLabel, bool, Wedge)>, area: Rect) {
    let (mut set, rest): (Vec<DataLabel>, Vec<(bool, Wedge)>) = labels.into_iter().map(|(l, line, s)| (l, (line, s))).unzip();
    for l in set.iter_mut().filter(|l| !l.inside && l.look.moved.is_none()) {
        // One that would be cut off finds another place too.
        let (w, h) = label_size(&l.text, &l.look, &c.face);
        if l.x < w / 2.0 || l.x + w / 2.0 > c.page.0 || l.y < h / 2.0 || l.y + h / 2.0 > c.page.1 {
            l.pos = LabelPos::BestFit;
        }
    }
    let on_pie = |x: f32, y: f32| rest.iter().any(|(_, s)| s.holds((f64::from(x), f64::from(y))));
    let side = |s: &Wedge| ((s.a + s.b) / 2.0).sin();
    let from: Vec<(f32, (f32, f32))> = rest.iter().map(|(_, s)| (if side(s).abs() > 0.3 { side(s) as f32 } else { 0.0 }, { let (x, y) = s.rim(); (x as f32, y as f32) })).collect();
    spread(&mut set, &c.face, c.page, area, &from, on_pie);
    // Those drawn alike are one shape, over which a gradient runs once.
    let mut lines: Vec<(Ink, Vec<PathSeg>)> = Vec::new();
    for (l, (_, s)) in set.iter().zip(&rest).filter(|(l, (line, _))| *line && !l.inside) {
        let (x, y) = s.rim();
        let Some((ink, segs)) = leader(l, (x as f32, y as f32), &c.face, c.page, on_pie) else { continue };
        match lines.iter_mut().find(|(i, _)| *i == ink) {
            Some((_, all)) => all.extend(segs),
            None => lines.push((ink, segs)),
        }
    }
    for (ink, segs) in lines {
        ink.draw(out, segs);
    }
    draw_data_labels(out, &set, &c.face, false, c.page);
}

/// TagCraft: most slices with shadows of their own.
const MAX_LIT: usize = 100;

/// A pie or doughnut chart in `area`: one pie, or a ring for each series, the first the inmost.
pub(super) fn pie(out: &mut Vec<GraphicItem>, c: &Chart, area: Rect, whole: bool) {
    let rings = if c.kind == Kind::Doughnut { c.series.len().clamp(1, MAX_RINGS) } else { 1 };
    let full = (area.w.min(area.h) / 2.0 - 2.0) as f64;
    let (cx, cy) = ((area.x + area.w / 2.0) as f64, (area.y + area.h / 2.0) as f64);
    let (mut labels, mut beside) = (Vec::new(), Vec::new());
    for j in 0..rings {
        let Some(s) = c.series.get(j) else { break };
        let vals: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
        let total: f64 = vals.iter().sum();
        if !(total > 0.0 && total.is_finite() && full >= 1.0) {
            continue;
        }
        let last = j + 1 == rings;
        // The slice pulled out furthest still has room: the pie shrinks for it, as Word's does.
        let most = (0..vals.len()).filter(|i| vals[*i] > 0.0).map(|i| pulled(c, rings - 1, i)).fold(0.0, f64::max);
        let full = full / (1.0 + most);
        let wedges = |r: f64| {
            let mut a = c.first_angle.to_radians();
            let of = |(i, v): (usize, &f64)| {
                let (from, to) = (a, a + v / total * TAU);
                a = to;
                (i, Wedge { mid: polar(cx, cy, r * pulled(c, j, i), (from + to) / 2.0), r, a: from, b: to, flat: 1.0, drop: 0.0 })
            };
            vals.iter().enumerate().filter(|(_, v)| **v > 0.0).map(of).collect()
        };
        let whole = if c.kind == Kind::Pie && !whole { with_room(c, &vals, total, full, area, wedges) } else { full };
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
                if c.kind == Kind::Pie {
                    let line = tag.leader;
                    let wedge = Wedge { mid: (cx, cy), r, a, b, flat: 1.0, drop: 0.0 };
                    beside.push((wedge.label(tag, &c.face), line, wedge));
                } else {
                    // Halfway across the ring.
                    let (x, y) = polar(cx, cy, (r + inner) / 2.0, mid);
                    labels.push(DataLabel { x: x as f32, y: y as f32, text: tag.text, inside: true, pos: LabelPos::Center, off: 0.0, look: tag.look });
                }
            }
            a = b;
        }
    }
    slice_labels(out, c, beside, area);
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
    let mut ax = Axes::of(c);
    let face = c.val.text.on(&c.face);
    let names = c.cat.text.on(&c.face);
    let labelled = c.cats.iter().any(|s| !s.is_empty());
    let side = if labelled { widest(&c.cats, &names).min(area.w * 0.25) + GAP + 2.0 } else { 0.0 };
    let vert = if labelled { lh + GAP } else { 0.0 };
    let r = ((area.w / 2.0 - side).min(area.h / 2.0 - vert) - 2.0) as f64;
    if r.is_nan() || r < 8.0 {
        return;
    }
    ax.widen(c, r as f32);
    let map = ax.vs;
    let vs = map.s;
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
