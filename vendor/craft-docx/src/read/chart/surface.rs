//! TagCraft: surface charts (`c:surface3DChart`, and `c:surfaceChart` seen from above): the values
//! of the series as a sheet over the categories and the series, coloured by bands of value.

use super::canvas::{Entry, Key, Rect, clip_text, seg, widest};
use super::ink::{Ink, Paint, mix, ring_segs};
use super::model::Surface;
use super::more::series_names;
use super::solid::Room;
use super::space::P3;
use super::stage::{Axes, Map};
use super::{Chart, GAP, GRID, GraphicItem, Rgb, TextAlign, film};

/// Most cells of the sheet that are drawn; a finer one is drawn from every second point or fewer.
const MAX_CELLS_DRAWN: usize = 10_000;
/// Most pieces the sheet is cut into.
const MAX_FACES: usize = 200_000;
/// Width of the lines of a wireframe, and of those between a sheet's cells.
const WIRE: f32 = 1.0;
const MESH: f32 = 0.35;

/// The bands of a surface's value axis: from one tick to the next.
struct Bands {
    ticks: Vec<f64>,
    /// The colour of each band and how solid it is.
    colors: Vec<(Rgb, f32)>,
    paints: Vec<Option<Paint>>,
}

impl Bands {
    fn of(c: &Chart, s: &Surface, m: &Map) -> Bands {
        let mut ticks = m.ticks();
        if let Some(last) = ticks.last().copied().filter(|t| *t < m.s.hi - 1e-9 * m.s.step.abs()) {
            ticks.push(m.s.hi.max(last));
        }
        let n = ticks.len().saturating_sub(1).max(1);
        // Kept apart from the series' own colours: a band is coloured by its number.
        let colors = (0..n).map(|k| s.bands.get(&k).copied().unwrap_or_else(|| (c.auto_colour(k, n), 1.0))).collect();
        Bands { ticks, colors, paints: (0..n).map(|k| s.paints.get(&k).cloned()).collect() }
    }

    fn color(&self, k: usize) -> Rgb {
        self.colors.get(k).map_or(Rgb::BLACK, |c| c.0)
    }

    fn solid(&self, k: usize) -> f32 {
        self.colors.get(k).map_or(1.0, |c| c.1)
    }

    fn key(&self, k: usize) -> Key {
        let paint = self.paints.get(k).cloned().flatten().or_else(|| Some(self.solid(k)).filter(|a| *a < 0.999).map(|a| Paint::Clear(self.color(k), a)));
        Key { paint, ..Key::from(self.color(k)) }
    }
}

/// The legend of a surface chart: its bands with their colours, the lowest first.
pub(super) fn legend_bands(c: &Chart, s: &Surface) -> Vec<Entry> {
    let ax = Axes::of(c);
    let b = Bands::of(c, s, &ax.vs);
    let text = |k: usize| ax.vticks.get(k).map(|t| t.1.clone()).unwrap_or_default();
    (0..b.ticks.len().saturating_sub(1)).map(|k| (format!("{}-{}", text(k), text(k + 1)), b.key(k))).collect()
}

/// A corner of the sheet: where it is along the categories and the rows, and its value.
type Corner = [f64; 3];

/// The part of a flat piece of the sheet with values from `lo` to `hi`.
fn between(ring: &[Corner], lo: f64, hi: f64) -> Vec<Corner> {
    let half = |ring: &[Corner], inside: &dyn Fn(f64) -> f64| {
        let mut out: Vec<Corner> = Vec::with_capacity(ring.len() + 2);
        let Some(mut prev) = ring.last().copied() else { return out };
        for &p in ring {
            let (a, b) = (inside(prev[2]), inside(p[2]));
            if (a >= 0.0) != (b >= 0.0) {
                // Halved first, so that even the largest numbers have a difference.
                let t = (a / 4.0) / (a / 4.0 - b / 4.0);
                out.push([0, 1, 2].map(|k| prev[k] * (1.0 - t) + p[k] * t));
            }
            if b >= 0.0 {
                out.push(p);
            }
            prev = p;
        }
        out
    };
    half(&half(ring, &|v| v - lo), &|v| hi - v)
}

/// The cells of the sheet, each with its four corners in turn, and how many there are each way.
struct Sheet {
    cols: Vec<usize>,
    rows: Vec<usize>,
}

impl Sheet {
    fn of(c: &Chart) -> Sheet {
        let every = |n: usize, step: usize| {
            let mut v: Vec<usize> = (0..n).step_by(step).collect();
            if v.last().is_some_and(|l| *l + 1 != n) {
                v.push(n - 1);
            }
            v
        };
        let mut step = 1;
        while (c.n / step).saturating_mul((c.series.len() / step).max(1)) > MAX_CELLS_DRAWN {
            step += 1;
        }
        Sheet { cols: every(c.n, step), rows: every(c.series.len(), step.min(c.series.len().max(2) - 1).max(1)) }
    }

    /// The corners of the cell after column `i` and row `j`, when all four have values.
    fn cell(&self, c: &Chart, i: usize, j: usize) -> Option<[Corner; 4]> {
        let at = |i: usize, j: usize| {
            let v = c.series.get(j)?.values.get(i).copied().flatten()?;
            Some([i as f64, j as f64, v])
        };
        let ((i0, i1), (j0, j1)) = ((*self.cols.get(i)?, *self.cols.get(i + 1)?), (*self.rows.get(j)?, *self.rows.get(j + 1)?));
        Some([at(i0, j0)?, at(i1, j0)?, at(i1, j1)?, at(i0, j1)?])
    }
}

/// The two triangles of a cell, folded along the higher of its diagonals, as Word folds it.
fn triangles(q: &[Corner; 4]) -> [[Corner; 3]; 2] {
    if q[0][2] / 2.0 + q[2][2] / 2.0 >= q[1][2] / 2.0 + q[3][2] / 2.0 { [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] } else { [[q[0], q[1], q[3]], [q[1], q[2], q[3]]] }
}

/// The sheet in its room.
pub(super) fn sheet(out: &mut Vec<GraphicItem>, r: &Room, s: &Surface) {
        let c = r.c;
        let bands = Bands::of(c, s, &r.vs);
        let sheet = Sheet::of(c);
        let place = |p: Corner| -> P3 { r.at(r.cat(p[0]), r.val(p[2]), r.row(p[1])) };
        let mids = |v: &[usize], at: &dyn Fn(f64) -> f64, size: f64| -> Vec<f64> {
            v.windows(2).map(|w| at((w[0] + w[1]) as f64 / 2.0) * size).collect()
        };
        let cols = r.s.far_first(0, &mids(&sheet.cols, &|k| r.cat(k), r.s.size[0]));
        let rows = r.s.far_first(2, &mids(&sheet.rows, &|k| r.row(k), r.s.size[2]));
        let mut faces = 0;
        for &j in &rows {
            for &i in &cols {
                let Some(q) = sheet.cell(c, i, j) else { continue };
                if s.wire {
                    wires(out, r, &q, &bands, &place);
                    continue;
                }
                let (lo, hi) = q.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p[2]), b.1.max(p[2])));
                let mut order = triangles(&q).map(|t| (depth_of(r, &t, &place), t));
                order.sort_by(|a, b| b.0.total_cmp(&a.0));
                for (k, w) in bands.ticks.windows(2).enumerate().filter(|(_, w)| w[1] >= lo && w[0] <= hi) {
                    for (_, t) in &order {
                        let part = between(t, w[0], w[1]);
                        faces += 1;
                        if part.len() >= 3 && faces <= MAX_FACES {
                            let ring: Vec<P3> = part.into_iter().map(place).collect();
                            film::through(bands.solid(k), || r.s.lit(out, &ring, bands.color(k)));
                        }
                    }
                }
                if s.mesh {
                    let ring = q.map(|p| r.s.on(place(p)));
                    Ink::new(mix(Rgb::BLACK, Rgb::WHITE, 0.35), MESH).draw(out, ring_segs(&ring));
                }
            }
        }
}

/// How far away a triangle is, along the row and column its cell shares.
fn depth_of(r: &Room, t: &[Corner; 3], place: &dyn Fn(Corner) -> P3) -> f64 {
    let p = t.map(place);
    let mid = [0, 2].map(|k| p.iter().map(|q| q[k]).sum::<f64>() / 3.0);
    let side = if r.s.high(0) { -1.0 } else { 1.0 };
    let deep = if r.s.high(2) { -1.0 } else { 1.0 };
    mid[1] * deep + mid[0] * side
}

/// The edges of a cell, each stretch in the colour of its band.
fn wires(out: &mut Vec<GraphicItem>, r: &Room, q: &[Corner; 4], bands: &Bands, place: &dyn Fn(Corner) -> P3) {
    for k in 0..4 {
        let (a, b) = (q[k], q[(k + 1) % 4]);
        for (n, w) in bands.ticks.windows(2).enumerate() {
            // The stretch of the edge whose values are in the band.
            let at = |v: f64| if a[2] == b[2] { if v > a[2] { 1.0 } else { 0.0 } } else { ((v / 4.0 - a[2] / 4.0) / (b[2] / 4.0 - a[2] / 4.0)).clamp(0.0, 1.0) };
            let (from, to) = (at(w[0]), at(w[1]));
            if from != to {
                let on = |t: f64| r.s.on(place([0, 1, 2].map(|k| a[k] * (1.0 - t) + b[k] * t)));
                let (p, e) = (on(from), on(to));
                if (p.0 - e.0).hypot(p.1 - e.1) > 0.01 {
                    Ink::new(bands.color(n), WIRE).draw(out, seg(p.0, p.1, e.0, e.1));
                }
            }
        }
    }
}

/// A surface seen from straight above: bands of colour, or (wireframe) the lines between them.
pub(super) fn contour(out: &mut Vec<GraphicItem>, c: &Chart, s: &Surface, area: Rect) {
    if c.n == 0 {
        return;
    }
    let ax = Axes::of(c);
    let bands = Bands::of(c, s, &ax.vs);
    let names = series_names(&c.series);
    let (cat, deep) = (c.cat.text.on(&c.face), c.depth.text.on(&c.face));
    let (cat_on, deep_on) = (!c.cat.deleted && c.cat.labels, !c.depth.deleted && c.depth.labels);
    let title = c.cat.title.as_ref().filter(|_| !c.cat.deleted);
    let title_face = c.cat.title_text.on(&c.face);
    let right = if deep_on { widest(&names, &deep).min(area.w * 0.3) + GAP } else { 0.0 };
    let bottom = if cat_on { cat.line() + GAP } else { 0.0 } + title.map_or(0.0, |_| title_face.line());
    let plot = Rect { x: area.x + 4.0, y: area.y + 4.0, w: area.w - right - 8.0, h: area.h - bottom - 8.0 };
    if !(plot.w >= 4.0 && plot.h >= 4.0) {
        return;
    }
    let share = |k: f64, n: usize, back: bool| {
        let t = if n > 1 { k / (n - 1) as f64 } else { 0.5 };
        (if back { 1.0 - t } else { t }) as f32
    };
    // The first series at the bottom, nearest the reader.
    let place = |p: Corner| {
        (plot.x + share(p[0], c.n, c.cat.reversed) * plot.w, plot.bottom() - share(p[1], c.series.len(), c.depth.reversed) * plot.h)
    };
    let sheet = Sheet::of(c);
    let mut faces = 0;
    for j in 0..sheet.rows.len().saturating_sub(1) {
        for i in 0..sheet.cols.len().saturating_sub(1) {
            let Some(q) = sheet.cell(c, i, j) else { continue };
            for t in triangles(&q) {
                let (lo, hi) = t.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p[2]), b.1.max(p[2])));
                for (k, w) in bands.ticks.windows(2).enumerate().filter(|(_, w)| w[1] >= lo && w[0] <= hi) {
                    faces += 1;
                    if faces > MAX_FACES {
                        return;
                    }
                    let ring = between(&t, w[0], w[1]);
                    if s.wire {
                        // The line where the band above this one begins.
                        let on: Vec<Corner> = ring.iter().copied().filter(|p| (p[2] - w[1]).abs() < 1e-9 * w[1].abs().max(1.0)).collect();
                        if let [a, b, ..] = on[..] {
                            let (a, b) = (place(a), place(b));
                            Ink::new(bands.color(k), WIRE).draw(out, seg(a.0, a.1, b.0, b.1));
                        }
                    } else if ring.len() >= 3 {
                        let ring: Vec<(f32, f32)> = ring.into_iter().map(place).collect();
                        film::through(bands.solid(k), || super::canvas::fill(out, ring_segs(&ring), bands.color(k)));
                        if bands.solid(k) > 0.998 {
                            super::canvas::stroke(out, ring_segs(&ring), bands.color(k), MESH);
                        }
                    }
                }
            }
        }
    }
    // The categories and the series as lines across.
    let grid = Ink::new(mix(GRID, Rgb::BLACK, 0.25), 0.5);
    let (top_row, last) = ((c.series.len().max(1) - 1) as f64, (c.n - 1) as f64);
    for i in &sheet.cols {
        let (a, b) = (place([*i as f64, 0.0, 0.0]), place([*i as f64, top_row, 0.0]));
        grid.draw(out, seg(a.0, a.1, b.0, b.1));
    }
    for j in &sheet.rows {
        let (a, b) = (place([0.0, *j as f64, 0.0]), place([last, *j as f64, 0.0]));
        grid.draw(out, seg(a.0, a.1, b.0, b.1));
    }
    if cat_on {
        let step = plot.w / (c.n.max(2) - 1) as f32;
        let every = ((widest(&c.cats, &cat).min(120.0) / step).ceil() as usize).max(1);
        for (i, name) in c.cats.iter().enumerate().step_by(c.cat.label_skip.unwrap_or(every)) {
            let x = place([i as f64, 0.0, 0.0]).0;
            let name = clip_text(name, 120.0, &cat);
            // The first and the last stay on the page.
            let w = cat.w(&name) + 4.0;
            let x = (x - w / 2.0).clamp(area.x, (area.right() - w).max(area.x));
            cat.put(out, Rect { x, y: plot.bottom() + GAP, w, h: cat.line() }, &name, TextAlign::Center, 0.0);
        }
    }
    if deep_on {
        let step = plot.h / (c.series.len().max(2) - 1) as f32;
        let every = ((deep.line() / step).ceil() as usize).max(1);
        for (j, name) in names.iter().enumerate().step_by(c.depth.label_skip.unwrap_or(every)) {
            let y = place([0.0, j as f64, 0.0]).1;
            let r = Rect { x: plot.right() + GAP, y: y - deep.line() / 2.0, w: right, h: deep.line() };
            deep.put(out, r, &clip_text(name, right - GAP + 0.01, &deep), TextAlign::Left, 0.0);
        }
    }
    if let Some(t) = title {
        let r = Rect { x: plot.x, y: area.bottom() - title_face.line(), w: plot.w, h: title_face.line() };
        title_face.put(out, r, &clip_text(t, plot.w, &title_face), TextAlign::Center, 0.0);
    }
}
