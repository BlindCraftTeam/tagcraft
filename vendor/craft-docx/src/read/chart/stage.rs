//! What charts with axes are drawn on: the scales, the room the axes need, their lines, labels and
//! titles, gridlines and the data table. TagCraft made this from upstream's one chart with one
//! pair of axes, so that a plot area may hold several chart types on two pairs, and an axis may be
//! logarithmic, turned round, or stand somewhere else than at the plot's left and bottom.

use super::canvas::{KEY_GAP, Key, Rect, apart_turned, beneath, beside, clip_text, rect_segs, seg, slant, swatch, turn_to_fit, turned_size, widest, wrap, wrap_all};
use super::extras;
use super::format::format_value;
use super::ink::{Face, Ink, fill_with};
use super::labels::{draw_data_labels, general_value};
use super::model::{Axis, Cross, DataLabel, DataTable, Grouping, Kind, TickLabels, TickMarks};
use super::more::series_names;
use super::parse::category_text;
use super::plot::{Bubble, Scale, areas, bars, bubble_list, draw_bubbles, draw_scatter, extent, fit_scale, lines, loose_ends, narrow, snug, x_extent};
use super::{AXIS, Chart, GAP, GRID, GraphicItem, Rgb, TextAlign};

/// Most ticks on an axis whose steps the file sets.
const MAX_SET_TICKS: usize = 200;
/// Most lines drawn between the ticks.
const MAX_MINOR: usize = 1000;
/// How long a tick mark is on each side of its axis, points.
pub(super) const TICK: f32 = 3.0;
/// Most category labels drawn on one axis.
const MAX_CAT_LABELS: usize = 2000;

/// A value axis: its scale, whether that counts in powers, and which way it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Map {
    pub(super) s: Scale,
    pub(super) log: Option<f64>,
    pub(super) rev: bool,
    /// The file sets the step.
    set: bool,
}

impl Map {
    /// The axis for data `lo..hi`, as [`fit_scale`] finds it and as `a` changes it.
    fn of((lo, hi): (f64, f64), zero: bool, ends: (Option<f64>, Option<f64>), a: &Axis, discs: &[(f64, f64)], len: f64) -> Map {
        let rev = a.reversed;
        if let Some(b) = a.log
            && hi > 0.0
        {
            // Whole powers round the data; from 1 when it is all above that.
            let least = if lo > 0.0 { lo } else { hi / b.powi(3) };
            let low = ends.0.filter(|v| *v > 0.0).unwrap_or_else(|| b.powf((least.ln() / b.ln() + 1e-9).floor()).min(1.0));
            let high = ends.1.filter(|v| *v > low).unwrap_or_else(|| b.powf((hi.ln() / b.ln() - 1e-9).ceil()));
            let high = if high > low { high } else { low * b };
            if low.is_finite() && high.is_finite() && low > 0.0 {
                return Map { s: Scale { lo: low, hi: high, step: b }, log: Some(b), rev, set: false };
            }
        }
        let mut s = fit_scale((lo, hi), zero, ends, discs, len);
        let Some(mut step) = a.major else { return Map { s, log: None, rev, set: false } };
        let (l, h) = if discs.is_empty() { loose_ends(lo, hi, zero, ends.0, ends.1) } else { (s.lo, s.hi) };
        while (h - l) / step > MAX_SET_TICKS as f64 && step.is_finite() {
            step *= 10.0;
        }
        let l = if ends.0.is_some() { l } else { (l / step + 1e-9).floor() * step };
        let h = if ends.1.is_some() { h } else { (h / step - 1e-9).ceil() * step };
        if h > l && l.is_finite() && h.is_finite() {
            s = Scale { lo: l, hi: h, step };
        }
        Map { s, log: None, rev, set: true }
    }

    /// How far along the axis `v` is as drawn, 0 to 1, from the left or the bottom; past the ends
    /// outside that.
    pub(super) fn t(&self, v: f64) -> f64 {
        let t = match self.log {
            Some(_) if v <= 0.0 => -1.0,
            Some(_) => (v.ln() - self.s.lo.ln()) / (self.s.hi.ln() - self.s.lo.ln()),
            None => (v - self.s.lo) / (self.s.hi - self.s.lo),
        };
        if self.rev { 1.0 - t } else { t }
    }

    pub(super) fn ticks(&self) -> Vec<f64> {
        let Scale { lo, hi, step } = self.s;
        if self.log.is_some() {
            let n = ((hi.ln() - lo.ln()) / step.ln() + 1e-9).floor().clamp(0.0, 2000.0) as usize;
            let every = n / super::MAX_TICKS + 1;
            return (0..=n).step_by(every).map(|k| lo * step.powi(k as i32)).collect();
        }
        if self.set {
            let n = ((hi - lo) / step + 1e-9).floor().clamp(0.0, MAX_SET_TICKS as f64) as usize;
            return (0..=n).map(|k| lo + k as f64 * step).collect();
        }
        self.s.ticks()
    }

    /// The places between the ticks: every `unit`, else a fifth of a step, or each whole multiple
    /// of a power.
    fn between(&self, unit: Option<f64>) -> Vec<f64> {
        let Scale { lo, hi, step } = self.s;
        let mut out = Vec::new();
        if let Some(b) = self.log {
            for t in self.ticks() {
                let mut k = 2.0;
                while k < b && out.len() < MAX_MINOR {
                    out.push(t * k);
                    k += (b / 10.0).ceil().max(1.0);
                }
            }
        } else {
            let unit = unit.filter(|u| (hi - lo) / u <= MAX_MINOR as f64).unwrap_or(step / 5.0);
            let n = ((hi - lo) / unit + 1e-9).floor().clamp(0.0, MAX_MINOR as f64) as usize;
            out.extend((0..=n).map(|k| lo + k as f64 * unit));
        }
        out.retain(|v| *v <= hi * (1.0 + 1e-9) || *v <= hi + step * 1e-6);
        out
    }
}

/// The plot rectangle and the scales that map values and categories onto it.
pub(super) struct Frame<'a> {
    pub(super) plot: Rect,
    /// Values run along the paper: horizontal bars.
    pub(super) horiz: bool,
    /// Places for categories along the category axis.
    slots: usize,
    /// Places kept free before the first.
    ahead: usize,
    /// Which place each category has, when it isn't its number.
    place: Option<&'a [i64]>,
    /// The category axis runs the other way.
    back: bool,
    pub(super) vs: Map,
    pub(super) xs: Option<Map>,
    mid: bool,
    /// The value the category axis stands at, where bars start.
    pub(super) base: f64,
}

impl Frame<'_> {
    /// Width of one category band.
    pub(super) fn band(&self) -> f32 {
        let len = if self.horiz { self.plot.h } else { self.plot.w };
        len / self.slots.max(1) as f32
    }

    /// Whether the bars of a group stand in the order opposite to their series', going right or
    /// down.
    pub(super) fn flipped(&self) -> bool {
        self.horiz != self.back
    }

    fn slot(&self, i: usize) -> usize {
        self.ahead + self.place.map_or(i, |p| p.get(i).map_or(0, |p| usize::try_from(*p).unwrap_or(0)))
    }

    /// Start of category `i`'s band: its left edge, or for bars its top edge (category 0 at the
    /// bottom).
    pub(super) fn band_start(&self, i: usize) -> f32 {
        let k = self.slot(i) as f32;
        match (self.horiz, self.back) {
            (true, false) => self.plot.bottom() - (k + 1.0) * self.band(),
            (true, true) => self.plot.y + k * self.band(),
            (false, false) => self.plot.x + k * self.band(),
            (false, true) => self.plot.right() - (k + 1.0) * self.band(),
        }
    }

    /// A value's position along the value direction: y for columns, x for bars.
    pub(super) fn val(&self, v: f64) -> f32 {
        let t = self.vs.t(v).clamp(0.0, 1.0) as f32;
        if self.horiz { self.plot.x + t * self.plot.w } else { self.plot.bottom() - t * self.plot.h }
    }

    /// [`Frame::val`] for a value that may be past the ends.
    pub(super) fn val_loose(&self, v: f64) -> f32 {
        let t = self.vs.t(v).clamp(-1e4, 1e4) as f32;
        if self.horiz { self.plot.x + t * self.plot.w } else { self.plot.bottom() - t * self.plot.h }
    }

    /// Where the middle of place `k` (counted from the first category, not only whole ones) is
    /// along the category axis: x, or y for bars.
    pub(super) fn along(&self, k: f64) -> f32 {
        let k = (k + self.ahead as f64) as f32;
        let t = if !self.mid {
            (k + 0.5) / self.slots.max(1) as f32
        } else if self.slots <= 1 {
            0.5
        } else {
            k / (self.slots - 1) as f32
        };
        if self.horiz {
            if self.back { self.plot.y + t * self.plot.h } else { self.plot.bottom() - t * self.plot.h }
        } else if self.back {
            self.plot.right() - t * self.plot.w
        } else {
            self.plot.x + t * self.plot.w
        }
    }

    /// x of category `i` for line and area points.
    pub(super) fn cat_x(&self, i: usize) -> f32 {
        self.along(self.slot(i) as f64 - self.ahead as f64)
    }

    /// x of a scatter point.
    pub(super) fn scat_x(&self, x: f64) -> f32 {
        self.xs.map_or(self.plot.x, |s| self.plot.x + s.t(x).clamp(0.0, 1.0) as f32 * self.plot.w)
    }

    /// [`Frame::scat_x`] for an x that may be past the ends.
    pub(super) fn scat_loose(&self, x: f64) -> f32 {
        self.xs.map_or(self.plot.x, |s| self.plot.x + s.t(x).clamp(-1e4, 1e4) as f32 * self.plot.w)
    }
}

/// The value scale and, for scatter charts, the x scale, with their ticks and tick texts.
pub(super) struct Axes {
    pub(super) vs: Map,
    pub(super) vticks: Vec<(f64, String)>,
    xs: Option<Map>,
    xticks: Vec<(f64, String)>,
}

impl Axes {
    /// The value scale of `c` and, for scatter and bubble charts, its x scale, with their ticks and
    /// tick texts.
    pub(super) fn of(c: &Chart) -> Axes {
        Axes::fitting(c, &[], &[], 0.0, 0.0)
    }

    /// TagCraft: the axes several charts share.
    pub(super) fn shared(all: &[Chart]) -> Axes {
        let with: Vec<&Chart> = all.iter().skip(1).collect();
        Axes::fitting(&all[0], &with, &[], 0.0, 0.0)
    }

    /// [`Axes::of`] for `c` and the charts `with` it on the same axes, with automatic axis ends
    /// widened so that `bubbles` fit whole in a plot
    /// `w` x `h` points ([`fit_scale`] says when they may not), as Word widens them (measured: x 1..3 with sizes 1, 4 and 16 at
    /// 432 x 252 gets 0..3.5, and data 1..10 with the largest bubble at the top gets y -2..12).
    fn fitting(c: &Chart, with: &[&Chart], bubbles: &[Bubble], w: f32, h: f32) -> Axes {
        let all = || std::iter::once(c).chain(with.iter().copied());
        let ends = all().map(extent).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or((0.0, 0.0));
        let (dlo, dhi) = ends;
        let (vmin, vmax) = if all().all(|c| c.grouping == Grouping::Percent) {
            (c.val.min.or(Some(if dlo < 0.0 { -1.0 } else { 0.0 })), c.val.max.or(Some(1.0)))
        } else {
            (c.val.min, c.val.max)
        };
        // Lines, scatters and bubbles don't need zero for a narrow range: 1000..1050 stays on its
        // own scale, on both axes of a bubble chart too (Word). Otherwise Word's bubble charts
        // take zero on both axes, and for a single value too (x = 3 gets 0..3.5).
        let bubble = c.kind == Kind::Bubble;
        let zero_for = |lo: f64, hi: f64| (bubble && lo == hi) || !narrow(lo, hi);
        // TagCraft: columns, bars and areas are the same, and a single value stands on zero.
        let zero = dlo == dhi || zero_for(dlo, dhi);
        // A chart with depth ends at its highest value's step: it has no room over that.
        let (dlo, dhi) = if zero && dhi > dlo && vmin.is_none() && vmax.is_none() && c.view().is_some() { snug(dlo, dhi) } else { (dlo, dhi) };
        // The start is a twentieth of the span below the least value, but for scatters and bubbles.
        let dlo = if !zero && dlo > 0.0 && dhi > dlo && !all().all(|c| c.kind.xy()) { dlo - (dhi - dlo) / 20.0 } else { dlo };
        let radius = |b: &Bubble| f64::from(b.d) / 2.0;
        let ys: Vec<(f64, f64)> = bubbles.iter().map(|b| (b.y, radius(b))).collect();
        let vs = Map::of((dlo, dhi), zero, (vmin, vmax), &c.val, &ys, f64::from(h));
        let vticks = ticks(&vs, &c.val, |t, step| format_value(t, &c.val_fmt, step));
        let xs = c.kind.xy().then(|| {
            let (xl, xh) = all().map(x_extent).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or((0.0, 1.0));
            // Room for what the trendlines look ahead over.
            let trends = || all().flat_map(|c| &c.series).flat_map(|s| &s.trends);
            let out = |v: Option<f64>| v.unwrap_or(0.0).clamp(0.0, (xh - xl).max(1.0) * 10.0);
            let (xl, xh) = trends().fold((xl, xh), |(l, h), t| (l.min(xl - out(t.line.backward)), h.max(xh + out(t.line.forward))));
            let xs: Vec<(f64, f64)> = bubbles.iter().map(|b| (b.x, radius(b))).collect();
            Map::of((xl, xh), zero_for(xl, xh), (c.cat.min, c.cat.max), &c.cat, &xs, f64::from(w))
        });
        // Scatter x values show in the axis's own format, else their cache's (dates included).
        let xfmt = c.cat.fmt.clone().or_else(|| c.series.iter().find_map(|s| s.x_fmt.clone())).unwrap_or_else(|| "General".to_string());
        let xticks = xs.map(|s| ticks(&s, &c.cat, |t, step| category_text(t, &xfmt, step, c.date1904))).unwrap_or_default();
        Axes { vs, vticks, xs, xticks }
    }
}

impl Axes {
    /// TagCraft: gives the value axis longer steps while its labels touch in `plot`, unless the file sets
    /// them. Whether it did.
    fn widen_steps(&mut self, c: &Chart, plot: Rect) -> bool {
        self.widen(c, if c.horizontal { plot.w } else { plot.h })
    }

    /// [`Axes::widen_steps`] for an axis `len` points long.
    pub(super) fn widen(&mut self, c: &Chart, len: f32) -> bool {
        let (m, a) = (&mut self.vs, &c.val);
        if m.log.is_some() || m.set || a.deleted || !a.labels || a.turn.is_some() {
            return false;
        }
        let face = a.text.on(&c.face);
        let mut done = false;
        for _ in 0..8 {
            // Side by side Word leaves numbers more room than that.
            let need = if c.horizontal { self.vticks.iter().map(|(_, s)| face.w(s)).fold(0.0, f32::max) + 2.0 * face.size } else { face.size * 1.4 };
            let Scale { lo, hi, step } = m.s;
            if !(len > 0.0 && step > 0.0) || (hi - lo) / step <= 1.0 + 1e-9 || f64::from(len) * step / (hi - lo) >= f64::from(need) {
                break;
            }
            let mag = 10f64.powf((step.log10() + 1e-9).floor());
            let step = [2.0, 5.0, 10.0].iter().map(|k| k * mag).find(|s| *s > step * 1.001).unwrap_or(step * 2.0);
            let lo = if c.val.min.is_some() { lo } else { (lo / step + 1e-9).floor() * step };
            let hi = if c.val.max.is_some() || c.grouping == Grouping::Percent { hi } else { (hi / step - 1e-9).ceil() * step };
            if !(step.is_finite() && lo.is_finite() && hi.is_finite() && hi > lo) {
                break;
            }
            m.s = Scale { lo, hi, step };
            self.vticks = ticks(m, a, |t, step| format_value(t, &c.val_fmt, step));
            done = true;
        }
        done
    }
}

/// The ticks of an axis with their texts, in the units the axis shows.
fn ticks(m: &Map, a: &Axis, text: impl Fn(f64, f64) -> String) -> Vec<(f64, String)> {
    let by = a.units.as_ref().map_or(1.0, |u| u.0);
    let general = |t: f64| m.log.is_some() && t.abs() < 1.0;
    m.ticks()
        .into_iter()
        .map(|t| {
            let s = text(t / by, m.s.step / by);
            // A tenth on an axis of powers keeps its decimals in a format that has none.
            (t, if general(t) && s.trim_start_matches(['0', '.']).is_empty() { general_value(t / by) } else { s })
        })
        .collect()
}

/// The value the category axis of `c` stands at, where bars start.
pub(super) fn base(c: &Chart, s: Scale) -> f64 {
    match c.cat.crosses {
        // Upstream's bars start at zero, or at the end nearest it.
        Cross::Unsaid | Cross::Zero => 0.0,
        Cross::Min => s.lo,
        Cross::Max => s.hi,
        Cross::At(v) => v,
    }
}

/// The charts that share a pair of axes.
struct Group<'a> {
    c: &'a Chart,
    with: Vec<&'a Chart>,
    ax: Axes,
    bubbles: Vec<Bubble>,
    ahead: usize,
    slots: usize,
}

impl<'a> Group<'a> {
    fn new(c: &'a Chart, with: Vec<&'a Chart>, area: Rect) -> Group<'a> {
        let ax = Axes::fitting(c, &with, &[], 0.0, 0.0);
        let bubbles = if c.kind == Kind::Bubble { bubble_list(c, area) } else { Vec::new() };
        let all = || std::iter::once(c).chain(with.iter().copied());
        let (before, after) = all().map(extras::ahead).fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        let n = c.dated.as_ref().map_or_else(|| all().map(|c| c.n).max().unwrap_or(0), |d| d.slots);
        Group { c, with, ax, bubbles, ahead: before, slots: n + before + after }
    }

    fn charts(&self) -> impl Iterator<Item = &'a Chart> + '_ {
        std::iter::once(self.c).chain(self.with.iter().copied())
    }

    /// The value the category axis stands at.
    fn base(&self) -> f64 {
        base(self.c, self.ax.vs.s)
    }

    fn frame(&self, plot: Rect) -> Frame<'a> {
        Frame {
            plot,
            horiz: self.c.horizontal,
            slots: self.slots,
            ahead: self.ahead,
            place: self.c.dated.as_ref().map(|d| d.at.as_slice()),
            back: self.c.cat.reversed && !self.c.kind.xy(),
            vs: self.ax.vs,
            xs: self.ax.xs,
            mid: self.c.val.mid && !self.charts().any(|c| c.kind == Kind::Bar),
            base: self.base(),
        }
    }

    /// Where the value axis stands along the category axis, 0 at the left (or the bottom) to 1.
    fn val_at(&self) -> f32 {
        let c = self.c;
        let how = match c.val.crosses {
            Cross::Unsaid if c.second => Cross::Max,
            other => other,
        };
        if let Some(xs) = &self.ax.xs {
            return match how {
                Cross::Unsaid if !xs.rev => 0.0,
                Cross::Unsaid | Cross::Min => xs.t(xs.s.lo),
                Cross::Zero => xs.t(if xs.log.is_some() { xs.s.lo } else { 0.0 }),
                Cross::Max => xs.t(xs.s.hi),
                Cross::At(v) => xs.t(v),
            }
            .clamp(0.0, 1.0) as f32;
        }
        let t = match how {
            Cross::Max => 1.0,
            // The number of the category it crosses at.
            Cross::At(k) => {
                let (k, n) = (k - 1.0 + self.ahead as f64, self.slots as f64);
                if self.frame(Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }).mid { k / (n - 1.0).max(1.0) } else { k / n.max(1.0) }
            }
            _ => 0.0,
        }
        .clamp(0.0, 1.0) as f32;
        if c.cat.reversed { 1.0 - t } else { t }
    }

    /// Where the category axis stands along the value axis.
    fn cat_at(&self) -> f32 {
        let vs = &self.ax.vs;
        let t = match self.c.cat.crosses {
            Cross::Unsaid => vs.t(vs.s.lo),
            Cross::Zero if vs.log.is_some() => vs.t(vs.s.lo),
            _ => vs.t(self.base()),
        };
        t.clamp(0.0, 1.0) as f32
    }
}

/// One axis as it is drawn: where its line and its labels are and the room they need.
struct Side<'a> {
    axis: &'a Axis,
    group: usize,
    /// A value axis: ticks at values. Else categories.
    ticks: Option<&'a [(f64, String)]>,
    /// Drawn up the paper.
    upright: bool,
    /// Where along the axis it crosses the line is, and the labels.
    at: f32,
    labels_at: f32,
    /// The labels are on the far side, right of the axis or above it.
    far: bool,
    face: Face,
    title_face: Face,
    /// The room its labels take, its units and its title.
    labels: f32,
    units: f32,
    title: f32,
    /// Room other axes on the same side take first.
    off: f32,
    cats: CatLabels,
}

/// Category labels in lines, each with the place of its category.
#[derive(Default)]
struct CatLabels {
    items: Vec<(f64, Vec<String>)>,
    skip: usize,
    /// The room outer levels of categories take.
    levels: f32,
    /// How they are turned.
    turn: Option<f32>,
}

/// TagCraft: the room an axis's title takes besides its lines, and left and right of one kept level beside an
/// upright axis, points, as Word leaves it.
const TITLE_ROOM: f32 = 10.0;
const FLAT_TITLE: (f32, f32) = (7.0, 4.5);

/// TagCraft: how far the labels beside an upright axis are from it.
fn away(face: &Face) -> f32 {
    face.size * 0.92
}

/// TagCraft: how far the labels of a level axis are from it, a little more where it has marks.
fn below(s: &Side) -> f32 {
    s.face.size * 0.62 + if s.axis.ticks.outside { 0.7 } else { 0.0 }
}

/// The most of the chart's height names under a level axis take when they are turned.
const TURNED: f32 = 0.45;

impl Side<'_> {
    fn room(&self) -> f32 {
        self.labels + self.units + self.title
    }

    fn turn(&self) -> Option<f32> {
        self.axis.turn.or(self.cats.turn)
    }
}

/// Where labels go on an axis at `at` that crosses one turned round when `rev`.
fn label_side(a: &Axis, at: f32, rev: bool) -> (f32, bool) {
    let end = |high: bool| if high != rev { 1.0 } else { 0.0 };
    let t = match a.place {
        TickLabels::Next => at,
        TickLabels::Low => end(false),
        TickLabels::High => end(true),
    };
    (t, t > 0.999)
}

/// The wrapped lines of an upright axis's title when the file keeps it horizontal (`rot="0"`).
fn flat_title(a: &Axis, area_w: f32, face: &Face) -> Option<Vec<String>> {
    let r = a.title_rot?.rem_euclid(360.0);
    // Only near-zero rotations fit the horizontal strip; non-finite rotations do not.
    if !r.is_finite() || (1.0..=359.0).contains(&r) {
        return None;
    }
    let width = if area_w.is_finite() { (area_w * 0.18).max(1.0) } else { 1.0 };
    a.title.as_ref().map(|t| wrap_all(t, width, face))
}

/// TagCraft: the lines of an axis's title along its axis: Word breaks one longer than four fifths of the chart.
fn title_lines(a: &Axis, (w, h): (f32, f32), upright: bool, face: &Face) -> Vec<String> {
    let along = if upright { h } else { w };
    let long = if along.is_finite() { (along * 0.8).max(1.0) } else { f32::MAX };
    a.title.as_ref().map(|t| wrap_all(t, long, face)).unwrap_or_default()
}

/// The axes of `groups` that show, and the room each needs in `area`.
fn sides<'a>(groups: &'a [Group<'a>], area: Rect, table: bool) -> Vec<Side<'a>> {
    let mut out: Vec<Side> = Vec::new();
    for (k, g) in groups.iter().enumerate() {
        let c = g.c;
        for value in [true, false] {
            let (axis, at, rev) = if value { (&c.val, g.val_at(), c.cat.reversed) } else { (&c.cat, g.cat_at(), c.val.reversed) };
            if axis.deleted {
                continue;
            }
            let upright = value != c.horizontal;
            let (labels_at, far) = label_side(axis, at, rev);
            let face = axis.text.on(&c.face);
            let plain = Face { bold: true, ..c.face.clone() };
            let title_face = axis.title_text.on(&plain);
            let ticks = if value { Some(g.ax.vticks.as_slice()) } else { c.kind.xy().then_some(g.ax.xticks.as_slice()) };
            let mut side = Side {
                axis,
                group: k,
                ticks,
                upright,
                at,
                labels_at,
                far,
                units: axis.units.as_ref().and_then(|u| u.1.as_ref()).map_or(0.0, |_| face.line()),
                title: 0.0,
                labels: 0.0,
                off: 0.0,
                face,
                title_face,
                cats: CatLabels::default(),
            };
            // A title moved by hand leaves the room it had.
            if axis.title.is_some() {
                side.title = match flat_title(axis, area.w, &side.title_face).filter(|_| upright) {
                    Some(lines) => widest(&lines, &side.title_face).min((area.w * 0.25).max(0.0)) + FLAT_TITLE.0 + FLAT_TITLE.1,
                    None => title_lines(axis, c.page, upright, &side.title_face).len() as f32 * side.title_face.line() + TITLE_ROOM,
                };
                // At the edge of the chart, but further in than its room begins.
                if let (Some((x, y)), false) = (axis.title_at, far) {
                    let (reach, most) = if upright {
                        (x * c.page.0 + side.title - area.x, area.w * 0.25)
                    } else {
                        (area.bottom() - y * c.page.1, area.h * 0.25)
                    };
                    if reach <= most {
                        side.title = side.title.max(reach);
                    }
                }
            }
            if axis.labels && upright {
                // How wide the words are as they are turned.
                let across = |s: &String| {
                    let w = side.face.w(s);
                    axis.turn.map_or(w, |t| turned_size(t, w + 2.0, side.face.line()).0)
                };
                side.labels = match ticks {
                    Some(t) => t.iter().map(|(_, s)| across(s)).fold(0.0, f32::max) + away(&side.face),
                    None => c.cats.iter().map(across).fold(0.0, f32::max).min(area.w * 0.4) + away(&side.face),
                };
                if ticks.is_none() {
                    side.cats.levels = c.levels.iter().map(|_| side.face.line()).sum();
                    side.labels += side.cats.levels;
                }
            }
            out.push(side);
        }
    }
    // Axes on the same side of the plot stand one outside the other.
    stack(&mut out, true);
    let (left, right) = margins(&out, true, area.w);
    let width = (area.w - left - right).max(1.0);
    for s in out.iter_mut().filter(|s| s.axis.labels) {
        let g = &groups[s.group];
        let lh = s.face.line();
        if s.ticks.is_none() {
            let band = if s.upright { s.labels - s.cats.levels - away(&s.face) + GAP } else { width / g.slots.max(1) as f32 };
            let levels = s.cats.levels;
            s.cats = cat_labels(g, s, band, width, area.h);
            s.cats.levels = levels;
        }
        if s.upright {
            continue;
        }
        let turned = s.turn().map(|r| r.to_radians().sin_cos());
        let deep = |s: &str, face: &Face| turned.map(|(sin, cos)| (sin.abs() * face.w(s) + cos * lh).min(area.h * TURNED));
        s.labels = if table && s.ticks.is_none() { 0.0 } else { below(s) }
            + match s.ticks {
                Some(t) => t.iter().filter_map(|(_, x)| deep(x, &s.face)).fold(lh, f32::max),
                None if table => 0.0,
                None => {
                    s.cats.levels = g.c.levels.len() as f32 * lh;
                    let lines = s.cats.items.iter().map(|(_, l)| l.len()).max().unwrap_or(1) as f32;
                    let flat = lines * lh;
                    s.cats.levels + if turned.is_some() { s.cats.items.iter().flat_map(|(_, l)| l).filter_map(|l| deep(l, &s.face)).fold(0.0, f32::max) } else { flat }
                }
            };
    }
    stack(&mut out, false);
    out
}

/// Sets how far out each axis starts, after those already on its side.
fn stack(sides: &mut [Side], upright: bool) {
    let (mut near, mut far) = (0.0, 0.0);
    for s in sides.iter_mut().filter(|s| s.upright == upright) {
        if s.far {
            s.off = far;
            far += s.room();
        } else if s.labels_at <= 0.001 {
            s.off = near;
            near += s.room();
        }
    }
}

/// The room the upright axes need left and right of the plot, or the others below and above it.
/// `len` is about how long the plot is that way: an axis inside it has some of that.
fn margins(sides: &[Side], upright: bool, len: f32) -> (f32, f32) {
    sides.iter().filter(|s| s.upright == upright).fold((0.0f32, 0.0f32), |(near, far), s| {
        if s.far { (near, far.max(s.off + s.room())) } else { (near.max(s.off + s.room() - s.labels_at * len), far) }
    })
}

/// The category labels of `s`: every one in a band `band` wide that has room, or the dates of a
/// date axis.
fn cat_labels(g: &Group, s: &Side, band: f32, width: f32, height: f32) -> CatLabels {
    let c = g.c;
    let face = &s.face;
    let own = s.axis.turn;
    // Office turns them where they have no room, unless the file says not to.
    let free = own.is_none() && !s.upright && !s.axis.flat;
    if let Some(d) = &c.dated {
        let sample = face.w(&d.text(0, c.date1904)) + GAP;
        // How long a day (or month, or year) is, and how many of them a label needs.
        let per = (if s.upright { height * 0.9 } else { width }) / d.slots.max(1) as f32;
        let flat = if s.upright { face.line() } else { sample };
        let leaning = apart_turned(own.unwrap_or(-45.0), face);
        let need = match own {
            Some(_) if !s.upright => leaning,
            None if free && per < sample => if per >= apart_turned(-90.0, face) { per } else { leaning },
            _ => flat,
        };
        let marks = d.marks((need / per).ceil().max(1.0) as usize, c.date1904);
        let gap = marks.get(1).map_or(width, |k| *k as f32 * per);
        let turn = own.or((free && sample > gap).then(|| slant(gap, face)));
        let items = marks.into_iter().take(MAX_CAT_LABELS).map(|k| (k as f64, vec![d.text(k, c.date1904)])).collect();
        return CatLabels { items, skip: 1, levels: 0.0, turn };
    }
    let each = band * if s.upright { 1.0 } else { s.axis.label_skip.unwrap_or(1) as f32 };
    let shown: Vec<String> = c.cats.iter().step_by(s.axis.label_skip.unwrap_or(1).max(1)).cloned().collect();
    let turn = own.or_else(|| if free && c.levels.is_empty() { turn_to_fit(&shown, each - GAP, face) } else { None });
    let lines = |t: &str| match turn {
        Some(t45) if !s.upright && t45.abs() > 80.0 => {
            // Upright names break where the room under the axis ends, in the lines a band holds.
            let most = ((each / face.line()) as usize).clamp(1, 3);
            let deep = height * TURNED - face.line();
            let mut all = wrap_all(t, deep.max(1.0), face);
            if all.len() > most {
                let rest = all.split_off(most - 1).join(" ");
                all.push(clip_text(&rest, deep.max(1.0), face));
            }
            all
        }
        Some(_) => vec![clip_text(t, 200.0, face)],
        None => wrap(t, each - GAP, face),
    };
    let items: Vec<(f64, Vec<String>)> = c.cats.iter().enumerate().map(|(i, t)| (i as f64, lines(t))).collect();
    let widest_line = items.iter().flat_map(|(_, l)| l).map(|t| face.w(t)).fold(0.0, f32::max);
    let skip = match turn {
        // Beside an upright axis, so many that they don't run into each other.
        Some(t) if s.upright => turned_size(t, widest_line, face.line()).1 / (height * 0.9 / g.slots.max(1) as f32),
        None if s.upright => 1.0,
        Some(t) => apart_turned(t, face) / band,
        None => widest_line / band,
    };
    let skip = (skip.ceil() as usize).max(1);
    CatLabels { items, skip: s.axis.label_skip.unwrap_or(skip), levels: 0.0, turn }
}

/// Where the file puts a plot area: the plot itself, or with its labels round it.
pub(super) enum Placed {
    Plot(Rect),
    Around(Rect),
}

/// The bar, column, line, area, scatter and bubble charts of a plot area in `area`: gridlines,
/// series, axes, then labels.
pub(super) fn cartesian(out: &mut Vec<GraphicItem>, charts: &[Chart], area: Rect, placed: Option<Placed>) {
    cartesian_with(out, charts, area, placed, None);
}

/// Draws series in a way of its own on the first pair of axes.
pub(super) type Body<'a> = &'a dyn Fn(&mut Vec<GraphicItem>, &Frame, &mut Vec<DataLabel>);

/// [`cartesian`], with `body` in place of the first chart's own series when there is one.
pub(super) fn cartesian_with(out: &mut Vec<GraphicItem>, charts: &[Chart], area: Rect, placed: Option<Placed>, body: Option<Body>) {
    let area = if let Some(Placed::Around(r)) = placed { r } else { area };
    let mut groups: Vec<Group> = Vec::new();
    let mut left: Vec<&Chart> = charts.iter().filter(|c| c.n > 0 && !matches!(c.kind, Kind::Pie | Kind::Doughnut | Kind::Radar)).collect();
    while !left.is_empty() {
        let c = left.remove(0);
        let (with, rest) = left.into_iter().partition(|o| o.val_id == c.val_id && o.kind.xy() == c.kind.xy() && o.horizontal == c.horizontal);
        left = rest;
        groups.push(Group::new(c, with, area));
    }
    let Some(first) = groups.first().map(|g| g.c) else { return };
    let table = first.table.as_ref().filter(|_| !first.kind.xy());
    let page = first.page;
    // Under a chart with a table its categories are in the table.
    let in_table = table.is_some() && !first.horizontal;
    let table_room = table.map(|t| table_size(t, charts, area));
    let plot_for = |groups: &[Group]| {
        let all = sides(groups, area, in_table);
        let (l, r) = margins(&all, true, area.w);
        let (b, t) = margins(&all, false, area.h);
        // Half a line above the highest value's label.
        let over = all.iter().filter(|s| s.upright && s.ticks.is_some() && s.axis.labels).map(|s| s.face.line() / 2.0).fold(0.0, f32::max);
        let (l, b) = (l.max(table_room.map_or(0.0, |t| t.0)), b + table_room.map_or(0.0, |t| t.1));
        let t = t.max(over);
        Rect { x: area.x + l, y: area.y + t, w: area.w - l - r, h: area.h - t - b }
    };
    let mut plot = plot_for(&groups);
    // Room for the bubbles at this plot's size, then the margins the new tick labels need, until
    // the plot keeps its size (a few rounds; what still crosses the plot's edge is cut).
    let mut fitted = (0.0, 0.0);
    for _ in 0..if groups.iter().all(|g| g.bubbles.is_empty()) { 0 } else { 4 } {
        if (plot.w, plot.h) == fitted {
            break;
        }
        fitted = (plot.w, plot.h);
        for g in &mut groups {
            g.ax = Axes::fitting(g.c, &g.with, &g.bubbles, plot.w, plot.h);
        }
        plot = plot_for(&groups);
    }
    if let Some(Placed::Plot(r)) = placed {
        plot = r;
    }
    // TagCraft: an axis too short for its labels takes longer steps.
    let mut longer = false;
    for g in &mut groups {
        longer |= g.ax.widen_steps(g.c, plot);
    }
    if longer && !matches!(placed, Some(Placed::Plot(_))) {
        plot = plot_for(&groups);
    }
    if !(plot.w >= 1.0 && plot.h >= 1.0) {
        return;
    }
    let sides = sides(&groups, area, in_table);
    let frames: Vec<Frame> = groups.iter().map(|g| g.frame(plot)).collect();
    if first.plot_fill.is_some() || first.plot_paint.is_some() {
        let segs = rect_segs(plot.x, plot.y, plot.right(), plot.bottom());
        fill_with(out, segs, first.plot_fill.unwrap_or(Rgb::WHITE), first.plot_paint.as_ref(), 1);
    }
    for (g, f) in groups.iter().zip(&frames) {
        gridlines(out, g, f);
    }
    let mut labels = Vec::new();
    for (g, f) in groups.iter().zip(&frames) {
        for c in g.charts() {
            let mut own = Vec::new();
            if let Some(draw) = body.filter(|_| std::ptr::eq(c, first)) {
                draw(out, f, &mut own);
                labels.push((own, false, c.face.clone()));
                continue;
            }
            match c.kind {
                Kind::Bar => bars(out, c, f, &mut own),
                Kind::Line => lines(out, c, f, &mut own),
                Kind::Area => areas(out, c, f, &mut own),
                Kind::Scatter => draw_scatter(out, c, f, &mut own),
                Kind::Bubble => draw_bubbles(out, c, f, &g.bubbles, &mut own),
                Kind::Pie | Kind::Doughnut | Kind::Radar => {}
            }
            extras::error_bars(out, c, f);
            extras::trendlines(out, c, f, &c.face);
            labels.push((own, f.horiz && c.kind == Kind::Bar, c.face.clone()));
        }
    }
    axis_lines(out, &sides, &groups, &frames, first.plot_border);
    for (own, beside, face) in &labels {
        draw_data_labels(out, own, face, *beside, page);
    }
    if let Some(t) = table {
        draw_table(out, t, charts, frames[0].plot, area);
    }
    for s in &sides {
        let hidden = in_table && s.ticks.is_none();
        if s.axis.labels && !hidden {
            side_labels(out, s, &groups[s.group], &frames[s.group]);
        }
    }
    for s in &sides {
        let below = if s.upright { 0.0 } else { table_room.filter(|_| !s.far).map_or(0.0, |t| t.1) };
        side_title(out, s, plot, area, below, page);
    }
}

/// The gridlines of a pair of axes: at the value ticks and between them, and along the category
/// axis across the plot at each category's centre (where line and area points sit, on the tick
/// marks when the axis crosses "midCat"), or at the x ticks of a scatter chart.
fn gridlines(out: &mut Vec<GraphicItem>, g: &Group, f: &Frame) {
    let (c, plot) = (g.c, f.plot);
    let line = |out: &mut Vec<GraphicItem>, ink: &Option<Ink>, own: Rgb, p: f32, level: bool| {
        let segs = if level { seg(plot.x, p, plot.right(), p) } else { seg(p, plot.y, p, plot.bottom()) };
        ink.clone().unwrap_or(Ink::new(own, 0.75)).draw(out, segs);
    };
    if c.val.minor_grid && c.val.minor_ink.is_some() {
        for t in g.ax.vs.between(c.val.minor) {
            line(out, &c.val.minor_ink, GRID, f.val(t), !f.horiz);
        }
    }
    if let (true, true, Some(xs)) = (c.cat.minor_grid, c.cat.minor_ink.is_some(), &g.ax.xs) {
        for t in xs.between(c.cat.minor) {
            line(out, &c.cat.minor_ink, GRID, f.scat_x(t), false);
        }
    }
    if c.val.grid {
        for (t, _) in &g.ax.vticks {
            line(out, &c.val.grid_ink, GRID, f.val(*t), !f.horiz);
        }
    }
    if !c.cat.grid {
        return;
    }
    if c.kind.xy() {
        for (t, _) in &g.ax.xticks {
            line(out, &c.cat.grid_ink, GRID, f.scat_x(*t), false);
        }
        return;
    }
    for i in 0..c.n {
        // Bars stay in their bands; only line and area points move onto the ticks.
        let p = if matches!(c.kind, Kind::Line | Kind::Area) { f.cat_x(i) } else { f.band_start(i) + f.band() / 2.0 };
        line(out, &c.cat.grid_ink, GRID, p, f.horiz);
    }
}

/// The category axis lines, the plot area's outline and the value axis lines, as the file shows
/// them, with their tick marks.
fn axis_lines(out: &mut Vec<GraphicItem>, sides: &[Side], groups: &[Group], frames: &[Frame], border: Option<Rgb>) {
    let draw = |out: &mut Vec<GraphicItem>, s: &Side| {
        if !s.axis.line {
            return;
        }
        let f = &frames[s.group];
        let plot = f.plot;
        let ink = s.axis.line_ink.clone().unwrap_or(Ink::new(AXIS, 0.75));
        // Along the axis `p`, across it `d` points outwards.
        let cross = if s.upright { plot.x + s.at * plot.w } else { plot.bottom() - s.at * plot.h };
        ink.draw(out, if s.upright { seg(cross, plot.y, cross, plot.bottom()) } else { seg(plot.x, cross, plot.right(), cross) });
        // Left of an upright axis and under a level one, or the other side at the far end.
        let out_way = if s.upright == (s.at > 0.999) { 1.0 } else { -1.0 };
        let mut marks = |at: Vec<f32>, m: TickMarks, len: f32| {
            if !(m.inside || m.outside) {
                return;
            }
            let (a, b) = (if m.inside { -len * out_way } else { 0.0 }, if m.outside { len * out_way } else { 0.0 });
            let mut segs = Vec::new();
            for p in at {
                segs.extend(if s.upright { seg(cross + a, p, cross + b, p) } else { seg(p, cross + a, p, cross + b) });
            }
            if !segs.is_empty() {
                Ink { dash: Vec::new(), ..ink.clone() }.draw(out, segs);
            }
        };
        let g = &groups[s.group];
        if let Some(t) = s.ticks {
            let value = s.axis as *const Axis == &g.c.val as *const Axis;
            let place = |v: f64| if value { f.val(v) } else { f.scat_x(v) };
            let map = if value { Some(&g.ax.vs) } else { g.ax.xs.as_ref() };
            marks(t.iter().map(|(v, _)| place(*v)).collect(), s.axis.ticks, TICK);
            if s.axis.minor_ticks != TickMarks::default() {
                marks(map.map(|m| m.between(s.axis.minor)).unwrap_or_default().into_iter().map(place).collect(), s.axis.minor_ticks, TICK * 0.6);
            }
        } else {
            // Between the categories, or at them when the points stand on the marks.
            let n = g.slots;
            let step = s.axis.mark_skip.unwrap_or(1).max(n / 500 + 1);
            let at = |k: usize| f.along(k as f64 - g.ahead as f64 - if f.mid { 0.0 } else { 0.5 });
            marks((0..n + usize::from(!f.mid)).step_by(step).map(at).collect(), s.axis.ticks, TICK);
        }
    };
    for s in sides.iter().filter(|s| !std::ptr::eq(s.axis, &groups[s.group].c.val)) {
        draw(out, s);
    }
    if let (Some(color), Some(f)) = (border, frames.first()) {
        let p = f.plot;
        Ink::new(color, 0.75).draw(out, rect_segs(p.x, p.y, p.right(), p.bottom()));
    }
    for s in sides.iter().filter(|s| std::ptr::eq(s.axis, &groups[s.group].c.val)) {
        draw(out, s);
    }
}

/// The tick labels of an axis: values at their ticks, categories at their bands (every
/// `skip`-th), beside an upright axis or under a level one.
fn side_labels(out: &mut Vec<GraphicItem>, s: &Side, g: &Group, f: &Frame) {
    let (plot, face, lh) = (f.plot, &s.face, s.face.line());
    let edge = if s.upright { plot.x + s.labels_at * plot.w } else { plot.bottom() - s.labels_at * plot.h };
    let items: Vec<(f32, Vec<String>)> = match s.ticks {
        Some(t) => {
            let value = std::ptr::eq(s.axis, &g.c.val);
            t.iter().map(|(v, x)| (if value { f.val(*v) } else { f.scat_x(*v) }, vec![x.clone()])).collect()
        }
        None => s.cats.items.iter().step_by(s.cats.skip.max(1)).map(|(k, l)| (f.along(*k), l.clone())).collect(),
    };
    let inner = s.labels - s.cats.levels;
    if s.upright {
        let gap = away(face);
        let w = inner - gap;
        let x = if s.far { edge + s.off + gap } else { edge - s.off - inner };
        for (p, lines) in &items {
            if let (Some(turn), Some(l)) = (s.axis.turn, lines.first()) {
                let room = (w + lh) / turn.to_radians().cos().abs().max(0.05);
                let near = if s.far { x } else { x + w };
                beside(out, face, &clip_text(l, room, face), turn, (near, *p), s.far);
                continue;
            }
            let top = p - lines.len() as f32 * lh / 2.0;
            for (k, l) in lines.iter().enumerate() {
                let l = if s.ticks.is_some() { l.clone() } else { clip_text(l, w + 0.01, face) };
                let align = if s.far { TextAlign::Left } else { TextAlign::Right };
                face.put(out, Rect { x, y: top + k as f32 * lh, w, h: lh }, &l, align, 0.0);
            }
        }
    } else {
        let band = f.band() * if g.c.dated.is_some() { 1e3 } else { 1.0 };
        for (p, lines) in &items {
            if let Some(turn) = s.turn() {
                let y = if s.far { edge - s.off - below(s) } else { edge + s.off + below(s) };
                let (longest, mid) = (widest(lines, face), (lines.len() as f32 - 1.0) / 2.0);
                for (k, l) in lines.iter().enumerate() {
                    let l = clip_text(l, (inner - below(s)).max(lh) / turn.to_radians().sin().abs().max(0.05) + lh, face);
                    // Several lines stand side by side, each in the middle of the longest.
                    let (across, down) = ((k as f32 - mid) * lh * -turn.signum(), ((longest - face.w(&l)) / 2.0).max(0.0));
                    beneath(out, face, &l, turn, (p + across, if s.far { y - down } else { y + down }), s.far);
                }
                continue;
            }
            let top = if s.far { edge - s.off - below(s) - lines.len() as f32 * lh } else { edge + s.off + below(s) };
            for (k, l) in lines.iter().enumerate() {
                let w = if s.ticks.is_some() || g.c.dated.is_some() { face.w(l) + 4.0 } else { band };
                face.put(out, Rect { x: p - w / 2.0, y: top + k as f32 * lh, w, h: lh }, l, TextAlign::Center, 0.0);
            }
        }
    }
    if s.ticks.is_none() && !g.c.levels.is_empty() {
        outer_levels(out, s, g, f, edge);
    }
    if let Some((_, Some(words))) = &s.axis.units {
        // At the high end of the axis, outside its labels.
        let w = face.w(words) + 4.0;
        if s.upright {
            let x = if s.far { edge + s.off + s.labels } else { edge - s.off - s.labels - lh };
            face.put(out, Rect { x: x + (lh - w) / 2.0, y: plot.y + (w - lh) / 2.0, w, h: lh }, words, TextAlign::Center, -90.0);
        } else {
            let y = if s.far { edge - s.off - s.labels - lh } else { edge + s.off + s.labels };
            face.put(out, Rect { x: plot.right() - w, y, w, h: lh }, words, TextAlign::Right, 0.0);
        }
    }
}

/// The outer levels of categories: each name once for the categories under it, with lines between.
fn outer_levels(out: &mut Vec<GraphicItem>, s: &Side, g: &Group, f: &Frame, edge: f32) {
    let (face, lh) = (&s.face, s.face.line());
    let ink = s.axis.line_ink.clone().unwrap_or(Ink::new(AXIS, 0.75));
    let inner = s.labels - s.cats.levels;
    for (k, names) in g.c.levels.iter().enumerate() {
        let from = s.off + inner + k as f32 * lh;
        let mut starts: Vec<usize> = (0..names.len()).filter(|i| *i == 0 || !names[*i].is_empty()).collect();
        starts.push(g.c.n);
        for pair in starts.windows(2) {
            let (a, b) = (f.along(pair[0] as f64 - 0.5), f.along(pair[1] as f64 - 0.5));
            let (lo, hi) = (a.min(b), a.max(b));
            let mark = |p: f32| {
                if s.upright {
                    let x = if s.far { edge + from + lh } else { edge - from - lh };
                    seg(edge, p, x, p)
                } else {
                    let y = if s.far { edge - from - lh } else { edge + from + lh };
                    seg(p, edge, p, y)
                }
            };
            ink.draw(out, mark(lo));
            ink.draw(out, mark(hi));
            let Some(name) = names.get(pair[0]).filter(|n| !n.is_empty()) else { continue };
            let t = clip_text(name, hi - lo, face);
            let (w, mid) = (face.w(&t) + 4.0, (lo + hi) / 2.0);
            if s.upright {
                let x = if s.far { edge + from + lh / 2.0 } else { edge - from - lh / 2.0 };
                face.put(out, Rect { x: x - w / 2.0, y: mid - lh / 2.0, w, h: lh }, &t, TextAlign::Center, -90.0);
            } else {
                let y = if s.far { edge - from - lh } else { edge + from };
                face.put(out, Rect { x: mid - w / 2.0, y, w, h: lh }, &t, TextAlign::Center, 0.0);
            }
        }
    }
}

/// An axis's title: turned 90° beside an upright axis, or under a level one; past the labels, and
/// `below` points further for a data table.
fn side_title(out: &mut Vec<GraphicItem>, s: &Side, plot: Rect, area: Rect, below: f32, page: (f32, f32)) {
    if s.axis.title.is_none() {
        return;
    }
    let (face, lh) = (&s.title_face, s.title_face.line());
    let past = s.off + s.labels + s.units + below;
    // What the file puts behind the words, `w` points long about the middle of `r`.
    let ground = |out: &mut Vec<GraphicItem>, r: Rect, w: f32, turned: bool| {
        if let Some(g) = &s.axis.title_box {
            let (w, h) = if turned { (r.w, w) } else { (w, r.h) };
            g.draw(out, Rect { x: r.x + (r.w - w) / 2.0, y: r.y + (r.h - h) / 2.0, w, h });
        }
    };
    let flat = flat_title(s.axis, area.w, face).filter(|_| s.upright);
    let lines = title_lines(s.axis, page, s.upright, face);
    let (long, thick) = (widest(&lines, face) + 4.0, lines.len() as f32 * lh);
    // The lines in `r`: one under the other, or beside each other when they are turned.
    let write = |out: &mut Vec<GraphicItem>, r: Rect, turn: f32| {
        for (k, l) in lines.iter().enumerate() {
            let k = k as f32 * lh;
            let r = if turn == 0.0 {
                Rect { y: r.y + k, h: lh, ..r }
            } else if turn < 0.0 {
                Rect { x: r.x + k, w: lh, ..r }
            } else {
                Rect { x: r.right() - lh - k, w: lh, ..r }
            };
            face.put(out, r, l, TextAlign::Center, turn);
        }
    };
    // The corner the file gives, as shares of the chart.
    if let Some((x, y)) = s.axis.title_at {
        let (x, y) = (x * page.0, y * page.1);
        let turned = s.upright && flat.is_none();
        let r = if turned { Rect { x, y, w: thick, h: long } } else { Rect { x, y, w: long, h: thick } };
        ground(out, r, long, turned);
        write(out, r, if turned { -90.0 } else { 0.0 });
        return;
    }
    // Outside the plot's edge, not the axis: an axis inside the plot has its title outside it.
    if !s.upright {
        let y = if s.far { plot.y - past - TITLE_ROOM / 2.0 - thick } else { plot.bottom() + past + TITLE_ROOM / 2.0 };
        // About the middle of the plot, but within the chart.
        let w = long.max(plot.w);
        let r = Rect { x: (plot.x + (plot.w - w) / 2.0).min(area.right() - w).max(area.x), y, w, h: thick };
        ground(out, r, long, false);
        write(out, r, 0.0);
        return;
    }
    if let Some(lines) = flat {
        let strip = (s.title - FLAT_TITLE.0 - FLAT_TITLE.1).max(1.0);
        let x = if s.far { plot.right() + past + FLAT_TITLE.1 } else { plot.x - past - FLAT_TITLE.1 - strip };
        let top = plot.y + plot.h / 2.0 - lines.len() as f32 * lh / 2.0;
        ground(out, Rect { x, y: top, w: strip, h: lines.len() as f32 * lh }, widest(&lines, face).min(strip) + 4.0, false);
        for (k, l) in lines.iter().enumerate() {
            let l = clip_text(l, strip, face);
            face.put(out, Rect { x, y: top + k as f32 * lh, w: strip, h: lh }, &l, TextAlign::Center, 0.0);
        }
        return;
    }
    // Word turns the vertical axis's title counter-clockwise (reading upwards) unless the file
    // turns it the other way or keeps it horizontal (`rot="0"`, wrapped in its own strip); any
    // other rotation would not fit the strip and is read as counter-clockwise.
    let up = if s.axis.title_rot.is_some_and(|r| (r.rem_euclid(360.0) - 90.0).abs() < 1.0) { 90.0 } else { -90.0 };
    let x = if s.far { plot.right() + past + 3.0 } else { plot.x - past - 3.0 - thick };
    let h = long.max(plot.h);
    let r = Rect { x, y: (plot.y + (plot.h - h) / 2.0).min(area.bottom() - h).max(area.y), w: thick, h };
    ground(out, r, long, true);
    write(out, r, up);
}

/// The series of every chart, with their legend keys; those that stand one on the other with the highest first.
fn rows(charts: &[Chart]) -> Vec<(String, Key, &super::Series, &Chart)> {
    charts
        .iter()
        .flat_map(|c| {
            let mut own: Vec<_> = series_names(&c.series).into_iter().enumerate().filter_map(|(j, n)| Some((n, c.key(j, None), c.series.get(j)?, c))).collect();
            if c.stacked() && !c.horizontal && matches!(c.kind, Kind::Bar | Kind::Area) {
                own.reverse();
            }
            own
        })
        .collect()
}

/// The room in a cell of a data table besides its letters, points.
const CELL: f32 = 3.3;

/// How wide the names left of a data table are, and how tall the table is.
pub(super) fn table_size(t: &DataTable, charts: &[Chart], area: Rect) -> (f32, f32) {
    let rows = rows(charts);
    let names: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let w = widest(&names, &t.face) + 2.0 * CELL + if t.keys { keys_w(&rows, t.face.size) + KEY_GAP } else { 0.0 };
    (w.min(area.w * 0.35), ((rows.len() + 1) as f32 * (t.face.line() + CELL)).min(area.h * 0.7))
}

fn keys_w(rows: &[(String, Key, &super::Series, &Chart)], size: f32) -> f32 {
    rows.iter().map(|r| r.1.wide(size)).fold(0.0, f32::max)
}

/// The table of the chart's values under the plot, a column under each category.
pub(super) fn draw_table(out: &mut Vec<GraphicItem>, t: &DataTable, charts: &[Chart], plot: Rect, area: Rect) {
    let rows = rows(charts);
    let Some(c) = charts.first() else { return };
    let (names_w, tall) = table_size(t, charts, area);
    let lh = t.face.line() + CELL;
    let shown = rows.len().min(((tall / lh + 0.01).floor() as usize).saturating_sub(1));
    let top = plot.bottom() + if c.horizontal { lh + GAP } else { 0.0 };
    let (left, right, bottom) = (plot.x - names_w, plot.right(), top + (shown + 1) as f32 * lh);
    let band = plot.w / c.n.max(1) as f32;
    let cell = |i: usize| plot.x + if c.cat.reversed && !c.horizontal { (c.n - 1 - i) as f32 } else { i as f32 } * band;
    let mut segs = Vec::new();
    if t.outline {
        segs.extend(seg(plot.x, top, right, top));
        segs.extend(seg(left, top + lh, left, bottom));
        segs.extend(seg(right, top, right, bottom));
        segs.extend(seg(left, bottom, right, bottom));
        segs.extend(seg(left, top + lh, plot.x, top + lh));
    }
    if t.across {
        for k in 1..=shown {
            segs.extend(seg(left, top + k as f32 * lh, right, top + k as f32 * lh));
        }
    }
    if t.down {
        for i in 0..c.n.min(500) {
            segs.extend(seg(cell(i), top, cell(i), bottom));
        }
    }
    if !segs.is_empty() {
        t.line.draw(out, segs);
    }
    let fits = |s: &str| clip_text(s, band - 1.0, &t.face);
    for (i, name) in c.cats.iter().enumerate().take(500) {
        t.face.put(out, Rect { x: cell(i), y: top, w: band, h: lh }, &fits(name), TextAlign::Center, 0.0);
    }
    for (k, (name, key, s, of)) in rows.iter().take(shown).enumerate() {
        let y = top + (k + 1) as f32 * lh;
        let mut x = left + CELL;
        if t.keys {
            let wide = keys_w(&rows, t.face.size);
            swatch(out, x, y + CELL / 2.0, t.face.line(), wide, key);
            x += wide + KEY_GAP;
        }
        let w = plot.x - x - CELL / 2.0;
        t.face.put(out, Rect { x, y, w, h: lh }, &clip_text(name, w, &t.face), TextAlign::Left, 0.0);
        let fmt = s.fmt.as_deref().filter(|f| !f.eq_ignore_ascii_case("General"));
        for i in 0..of.n.min(500) {
            let v = if s.raw.is_empty() { s.values.get(i) } else { s.raw.get(i) };
            let Some(v) = v.copied().flatten() else { continue };
            let words = fmt.map_or_else(|| general_value(v), |f| format_value(v, f, 0.0));
            t.face.put(out, Rect { x: cell(i), y, w: band, h: lh }, &fits(&words), TextAlign::Center, 0.0);
        }
    }
}
