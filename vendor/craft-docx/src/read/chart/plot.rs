use super::canvas::{Rect, clip_text, fill, point_segments, rect_segs, runs, seg, stroke};
use super::film;
use super::ink::{Ink, Paint, cut, fill_with, ring_segs};
use super::labels::{Tag, label_size};
use super::model::{Blanks, DataLabel, LabelPos, MarkFmt, Series, Symbol, UpDown};
use super::stage::Frame;
use super::style::Look;
use super::{Chart, El, GraphicItem, MAX_LABEL, MAX_TICKS, PathSeg, Rgb, ShapeKind, fill_colour, measure};

/// Line width of the stroked marker symbols (x, plus, star), points.
const MARKER_STROKE: f32 = 0.75;

pub(super) fn label(s: &str) -> String {
    s.chars().take(MAX_LABEL).collect()
}

/// Chart area: the chart space's fill and border, or the ones its style gives it.
pub(super) fn backdrop(out: &mut Vec<GraphicItem>, space: &El, theme: &[Rgb], look: &Look, w: f32, h: f32) {
    let ground = look.ground();
    let sp = space.child("c:spPr");
    let fill = match sp {
        Some(p) if p.child("a:noFill").is_some() => None,
        Some(p) => fill_colour(p, theme).or(Some(ground)),
        None => Some(ground),
    };
    let ln = sp.and_then(|p| p.child("a:ln"));
    let bare = ln.is_some_and(|l| l.child("a:noFill").is_some());
    let stroke = ln.and_then(|l| fill_colour(l, theme)).or_else(|| look.axis().filter(|_| !bare).map(|i| i.color));
    let stroke_width = ln.and_then(|l| l.attr("w")).and_then(|v| measure(v, 12_700.0)).unwrap_or(look.thin(0.75)).clamp(0.0, 20.0);
    // TagCraft: a fill that runs from colour to colour, or has a pattern or a picture; an outline
    // that isn't one solid line.
    let (paint, ink) = (Paint::of(sp, theme).filter(|_| fill.is_some()), Ink::given(sp, theme).or_else(|| stroke.map(|c| Ink::new(c, stroke_width))));
    // One the file says has round corners has them.
    let round = space.child("c:roundedCorners").is_some_and(super::more::on);
    if round || paint.is_some() || ink.as_ref().is_some_and(|i| i.alpha < 0.999 || !i.dash.is_empty()) {
        let edge = if round { round_segs(w, h, w.min(h) * CORNER) } else { rect_segs(0.0, 0.0, w, h) };
        if let Some(color) = fill {
            fill_with(out, edge.clone(), color, paint.as_ref(), 1);
        }
        if let Some(ink) = ink {
            ink.draw(out, edge);
        }
        return;
    }
    if fill.is_some() || stroke.is_some() {
        out.push(GraphicItem::Shape { rect: [0.0, 0.0, w, h], kind: ShapeKind::Rectangle, fill, stroke, stroke_width, alpha: 1.0 });
    }
}

/// TagCraft: how round the corners of a chart are, for its shorter side.
const CORNER: f32 = 0.04;

/// TagCraft: a box `w` by `h` with corners `r` round.
fn round_segs(w: f32, h: f32, r: f32) -> Vec<PathSeg> {
    let k = r * (1.0 - 0.552_285);
    vec![
        PathSeg::Move(r, 0.0),
        PathSeg::Line(w - r, 0.0),
        PathSeg::Cubic(w - k, 0.0, w, k, w, r),
        PathSeg::Line(w, h - r),
        PathSeg::Cubic(w, h - k, w - k, h, w - r, h),
        PathSeg::Line(r, h),
        PathSeg::Cubic(k, h, 0.0, h - k, 0.0, h - r),
        PathSeg::Line(0.0, r),
        PathSeg::Cubic(0.0, k, k, 0.0, r, 0.0),
        PathSeg::Close,
    ]
}

/// An axis scale: `lo` to `hi` in steps of `step`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scale {
    pub(super) lo: f64,
    pub(super) hi: f64,
    pub(super) step: f64,
}

impl Scale {
    pub(super) fn ticks(&self) -> Vec<f64> {
        let n = (((self.hi - self.lo) / self.step + 1e-9).floor().max(0.0) as usize).min(MAX_TICKS);
        (0..=n).map(|k| self.lo + k as f64 * self.step).filter(|t| *t <= self.hi + 1e-9).collect()
    }
}

/// A scale for data `dlo..dhi` (zero included when `zero`), as Excel and Word pick it: an end
/// away from zero sits 5% of the span beyond the data (an end at zero stays there), rounded out to
/// the least step of 1, 2 or 5 times a power of ten that makes ten steps at most (TagCraft: as
/// Word's own pictures of charts have them). `min`/`max`
/// from the file replace the ends.
pub(super) fn nice_scale(dlo: f64, dhi: f64, zero: bool, min: Option<f64>, max: Option<f64>) -> Scale {
    let (lo, hi) = loose_ends(dlo, dhi, zero, min, max);
    if !(hi > lo && hi.is_finite() && lo.is_finite()) {
        return Scale { lo: 0.0, hi: 1.0, step: 0.2 };
    }
    let raw = (hi - lo) / 10.0 * (1.0 - 1e-9);
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(10.0 * mag);
    let lo_r = if min.is_some() { lo } else { ((lo / step) + 1e-9).floor() * step };
    let hi_r = if max.is_some() { hi } else { ((hi / step) - 1e-9).ceil() * step };
    if !(step.is_finite() && step > 0.0 && lo_r.is_finite() && hi_r.is_finite() && hi_r > lo_r) {
        return Scale { lo: 0.0, hi: 1.0, step: 0.2 };
    }
    Scale { lo: lo_r, hi: hi_r, step }
}

/// The ends of [`nice_scale`] before they are rounded out to a step.
pub(super) fn loose_ends(dlo: f64, dhi: f64, zero: bool, min: Option<f64>, max: Option<f64>) -> (f64, f64) {
    // A single value stands on zero.
    let (dlo, dhi) = if dhi > dlo || (zero && dlo != 0.0) { (dlo, dhi) } else { (dlo, dlo + 1.0) };
    // With zero, the ends reach it: all-negative data still starts its bars at zero.
    let (ends_lo, ends_hi) = if zero { (dlo.min(0.0), dhi.max(0.0)) } else { (dlo, dhi) };
    let span = ends_hi - ends_lo;
    let auto_lo = if ends_lo < 0.0 { ends_lo - 0.05 * span } else { ends_lo };
    let auto_hi = if ends_hi > 0.0 { ends_hi + 0.05 * span } else { ends_hi };
    let (mut lo, mut hi) = (min.unwrap_or(auto_lo), max.unwrap_or(auto_hi));
    // A fixed end past all the data keeps its place: the automatic end moves to the data's width
    // beyond it, so the axis shows the fixed range and the points outside it aren't drawn.
    if hi <= lo {
        let width = auto_hi - auto_lo;
        match (min, max) {
            (Some(_), None) => hi = lo + width,
            (None, Some(_)) => lo = hi - width,
            _ => {}
        }
    }
    (lo, hi)
}

/// Data whose ends on an axis with zero, with the room [`loose_ends`] leaves past them, are
/// `dlo..dhi`.
pub(super) fn snug(dlo: f64, dhi: f64) -> (f64, f64) {
    let (lo, hi) = (dlo.min(0.0), dhi.max(0.0));
    let room = 0.05 * (hi - lo) / if lo < 0.0 && hi > 0.0 { 1.1 } else { 1.05 };
    (if dlo < 0.0 { dlo + room } else { dlo.min(dhi - room) }, if dhi > 0.0 { dhi - room } else { dhi })
}

/// [`nice_scale`] for data `dlo..dhi`, widened so that discs (centre in axis units, radius in
/// points) fit whole on an axis `len` points long: first the least room that fits them at the
/// data's own span, then, while one still sticks out of the rounded scale, room at that scale's
/// span, for a bounded number of rounds each. Discs nearly as large as the axis may still stick
/// out after them, and the drawing cuts them (what Word does there isn't recorded). An end the
/// file fixes (`min`, `max`) stays put; the drawing cuts what crosses it.
pub(super) fn fit_scale((dlo, dhi): (f64, f64), zero: bool, (min, max): (Option<f64>, Option<f64>), discs: &[(f64, f64)], len: f64) -> Scale {
    const ROUNDS: usize = 8;
    let plain = nice_scale(dlo, dhi, zero, min, max);
    if discs.is_empty() || !(len.is_finite() && len > 0.0) {
        return plain;
    }
    // The ends every disc needs when the axis spans `span` units.
    let room = |span: f64| {
        let k = span / len;
        discs.iter().fold((dlo, dhi), |(lo, hi), (v, r)| (lo.min(v - r * k), hi.max(v + r * k)))
    };
    let finite = |(l, h): (f64, f64)| l.is_finite() && h.is_finite();
    let (mut lo, mut hi) = (dlo, dhi);
    for _ in 0..ROUNDS {
        let next = room(hi - lo);
        if !finite(next) {
            return plain;
        }
        (lo, hi) = next;
    }
    let mut s = nice_scale(lo, hi, zero, min, max);
    for _ in 0..ROUNDS {
        let (l, h) = room(s.hi - s.lo);
        if !finite((l, h)) || ((min.is_some() || l >= s.lo) && (max.is_some() || h <= s.hi)) {
            break;
        }
        (lo, hi) = (lo.min(l), hi.max(h));
        s = nice_scale(lo, hi, zero, min, max);
    }
    s
}

/// Whether data `lo..hi` is a narrow band away from zero: its span is under a sixth of the end
/// farther from zero (the mirror image for negative data).
pub(super) fn narrow(lo: f64, hi: f64) -> bool {
    if lo > 0.0 {
        (hi - lo) / hi < 1.0 / 6.0
    } else if hi < 0.0 {
        (hi - lo) / lo.abs() < 1.0 / 6.0
    } else {
        false
    }
}

/// Lowest and highest value of the plot; stacked series add up per category.
pub(super) fn extent(c: &Chart) -> (f64, f64) {
    let mut pts: Vec<f64> = Vec::new();
    if c.stacked() {
        for i in 0..c.n {
            let (mut p, mut q) = (0.0, 0.0);
            for s in &c.series {
                match s.values.get(i).copied().flatten() {
                    Some(v) if v >= 0.0 => p += v,
                    Some(v) => q += v,
                    None => {}
                }
            }
            pts.push(p);
            pts.push(q);
        }
    } else {
        pts.extend(c.series.iter().flat_map(|s| s.values.iter().flatten().copied()));
    }
    // TagCraft: the axis has room for the error bars too.
    super::extras::error_ends(c, false, &mut pts);
    let lo = pts.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = pts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if lo.is_finite() && hi.is_finite() { (lo, hi) } else { (0.0, 0.0) }
}

/// Range of scatter x values (index + 1 where missing).
pub(super) fn x_extent(c: &Chart) -> (f64, f64) {
    let mut xs: Vec<f64> = c.series.iter().flat_map(|s| s.xs.iter().flatten().copied()).collect();
    super::extras::error_ends(c, true, &mut xs);
    let lo = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if lo.is_finite() && hi.is_finite() { (lo, hi) } else { (0.0, 1.0) }
}

/// How the bars of a chart share out a category's band: where series `j`'s bar starts, from the
/// band's start, and how thick it is.
pub(super) struct Slots {
    slots: usize,
    thick: f32,
    lead: f32,
    ov: f32,
    stacked: bool,
}

impl Slots {
    pub(super) fn of(c: &Chart, g: &Frame) -> Slots {
        let stacked = c.stacked();
        let slots = if stacked { 1 } else { c.series.len().max(1) };
        let ov = if stacked { 0.0 } else { c.overlap };
        let ns = slots as f32;
        let band = g.band();
        let thick = band / (ns - (ns - 1.0) * ov + c.gap);
        let group = thick * (ns - (ns - 1.0) * ov);
        Slots { slots, thick, lead: (band - group) / 2.0, ov, stacked }
    }

    /// The start and the thickness of point `i`'s bar in series `j`.
    pub(super) fn at(&self, g: &Frame, j: usize, i: usize) -> (f32, f32) {
        let slot = if self.stacked { 0 } else { j };
        // Bars run up from the bottom, so the first of a group is its lowest; an axis turned over
        // turns them too.
        let slot = (if g.flipped() { self.slots.saturating_sub(1 + slot) } else { slot }) as f32;
        (g.band_start(i) + self.lead + slot * self.thick * (1.0 - self.ov), self.thick)
    }
}

pub(super) fn bars(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame, labels: &mut Vec<DataLabel>) {
    let stacked = c.stacked();
    let slots = Slots::of(c, g);
    let mut pos = vec![0.0f64; c.n];
    let mut neg = vec![0.0f64; c.n];
    let long = if g.horiz { -g.plot.w } else { g.plot.h };
    film::set_unit(f64::from(long) / (g.vs.s.hi - g.vs.s.lo));
    let many = c.n.saturating_mul(c.series.len());
    for (j, s) in c.series.iter().enumerate().filter(|(_, s)| has_values(s)) {
        // TagCraft: the tops of a stacked series, for the lines that join them.
        let mut tops: Vec<Option<(f32, f32)>> = Vec::new();
        for i in 0..c.n {
            let Some(v) = s.values.get(i).copied().flatten() else { continue };
            let (v0, v1) = if !stacked {
                (g.base, v)
            } else if v >= 0.0 {
                let Some(p) = pos.get_mut(i) else { continue };
                let b = *p;
                *p += v;
                (b, *p)
            } else {
                let Some(q) = neg.get_mut(i) else { continue };
                let b = *q;
                *q += v;
                (b, *q)
            };
            let (a, thick) = slots.at(g, j, i);
            let (from, to) = (g.val(v0), g.val(v1));
            let (p0, p1) = (from.min(to), from.max(to));
            let segs = if g.horiz { rect_segs(p0, a, p1, a + thick) } else { rect_segs(a, p0, a + thick, p1) };
            let own = c.point(j, i);
            let hollow = own.is_some_and(|p| p.no_fill && p.fill.is_none()) || (s.no_fill && own.is_none_or(|p| p.fill.is_none()));
            if !hollow {
                fill_with(out, segs.clone(), c.point_colour(j, i), c.point_paint(j, i).as_ref(), many);
            }
            if c.joins.series.is_some() {
                tops.push(Some((a, to)));
                tops.push(Some((a + thick, to)));
            }
            // An explicit outline shows without a fill too, in the point's own line colour or the
            // series' (a varied accent only when neither sets one).
            if let Some(ink) = c.point_edge(j, i) {
                ink.draw(out, segs);
            } else if let (true, true, Some(w)) = (s.line, s.no_fill, s.line_w) {
                stroke(out, segs, s.outlines.get(i).copied().flatten().unwrap_or_else(|| c.point_colour(j, i)), w);
            }
            if let Some(tag) = c.tag(j, i, None) {
                let mid = a + thick / 2.0;
                labels.push(bar_label(tag, g, stacked, mid, (from, to), v >= g.base || (stacked && v >= 0.0)));
            }
        }
        if let Some(ink) = &c.joins.series
            && stacked
        {
            for pair in tops.get(1..).unwrap_or(&[]).chunks_exact(2) {
                if let [Some(p), Some(q)] = pair {
                    let line = if g.horiz { seg(p.1, p.0, q.1, q.0) } else { seg(p.0, p.1, q.0, q.1) };
                    ink.draw(out, line);
                }
            }
        }
    }
}

/// TagCraft: how far the letters of a label stay from the end of its bar, points, as Word has them.
const INSET: f32 = 3.5;

/// Where a bar's label goes: `mid` is the bar's middle across, `from` and `to` its ends along the
/// value axis. Without a place of its own, in the middle of a stacked bar and beyond the end of
/// others.
fn bar_label(tag: Tag, g: &Frame, stacked: bool, mid: f32, (from, to): (f32, f32), up: bool) -> DataLabel {
    let pos = tag.pos.unwrap_or(if stacked { LabelPos::Center } else { LabelPos::OutEnd });
    let along = |v: f32| if g.horiz { (v, mid) } else { (mid, v) };
    // Which way the bar runs on paper: on from `from`, or back.
    let onward = if to == from { up != g.vs.rev } else if g.horiz { to > from } else { to < from };
    // Beyond a bar's end and just inside it are the two sides of the same point.
    let side = |beyond: bool| match (g.horiz, onward == beyond) {
        (true, true) => LabelPos::Right,
        (true, false) => LabelPos::Left,
        (false, true) => LabelPos::Above,
        (false, false) => LabelPos::Below,
    };
    let (at, inside, pos, off) = match pos {
        LabelPos::Center => ((from + to) / 2.0, true, LabelPos::Above, 0.0),
        LabelPos::InEnd => (to, true, side(false), INSET),
        LabelPos::InBase => (from, true, side(true), INSET),
        // Upstream's place where the file names none.
        _ if onward || tag.pos.is_none() => (to, false, if g.horiz { LabelPos::Right } else { LabelPos::Above }, INSET),
        _ => (to, false, side(true), INSET),
    };
    let (x, y) = along(at);
    DataLabel { x, y, text: tag.text, inside, pos, off, look: tag.look }
}

/// Whether a series has any point to draw.
pub(super) fn has_values(s: &Series) -> bool {
    s.values.iter().any(Option::is_some)
}

/// Line series; stacked ones are drawn at the running total of the series up to them.
pub(super) fn lines(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame, labels: &mut Vec<DataLabel>) {
    // TagCraft: what joins the series goes under them.
    joined(out, c, g);
    let mut total = vec![0.0f64; c.n];
    for (j, s) in c.series.iter().enumerate().filter(|(_, s)| has_values(s)) {
        let pts: Vec<Option<(f32, f32)>> = (0..c.n)
            .map(|i| {
                let v = s.values.get(i).copied().flatten().or((c.blanks == Blanks::Zero).then_some(0.0))?;
                let y = match total.get_mut(i) {
                    Some(t) if c.stacked() => {
                        *t += v;
                        *t
                    }
                    _ => v,
                };
                Some((g.cat_x(i), g.val(y)))
            })
            .collect();
        point_tags(c, j, &pts, labels);
        if c.lined(j) {
            series_line(out, c, j, &pts);
        }
        if c.draws_markers(j) {
            markers(out, c, j, &pts);
        }
    }
}

/// The labels of series `j`'s points, beside their markers.
fn point_tags(c: &Chart, j: usize, pts: &[Option<(f32, f32)>], labels: &mut Vec<DataLabel>) {
    let Some(s) = c.series.get(j) else { return };
    let off = marker_half(s, c.draws_markers(j)) + 2.0;
    for (i, p) in pts.iter().enumerate() {
        if let (Some((x, y)), Some(tag)) = (p, c.tag(j, i, None)) {
            labels.push(DataLabel { x: *x, y: *y, text: tag.text, inside: false, pos: tag.pos.unwrap_or(LabelPos::Right), off, look: tag.look });
        }
    }
}

/// TagCraft: drop lines, high-low lines and up/down bars (`c:dropLines`, `c:hiLowLines`,
/// `c:upDownBars`).
fn joined(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame) {
    let j = &c.joins;
    if j.drop.is_none() && j.high_low.is_none() && j.up_down.is_none() {
        return;
    }
    let floor = g.val(g.base);
    for i in 0..c.n {
        let x = g.cat_x(i);
        // Where each line is: stacked ones stand on those before them.
        let mut run = 0.0;
        let at: Vec<Option<f64>> = c
            .series
            .iter()
            .map(|s| {
                let v = s.values.get(i).copied().flatten()?;
                run += v;
                Some(if c.stacked() { run } else { v })
            })
            .collect();
        let (lo, hi) = at.iter().flatten().copied().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
        if lo > hi {
            continue;
        }
        if let Some(ink) = &j.drop {
            ink.draw(out, seg(x, g.val(hi), x, floor));
        }
        if let Some(ink) = &j.high_low {
            ink.draw(out, seg(x, g.val(hi), x, g.val(lo)));
        }
        if let (Some(UpDown { gap, up, down }), Some(a), Some(b)) = (
            &j.up_down,
            at.first().copied().flatten(),
            at.last().copied().flatten(),
        ) {
            let w = g.band() / (1.0 + gap);
            let (p, q) = (g.val(a), g.val(b));
            let segs = rect_segs(x - w / 2.0, p.min(q), x + w / 2.0, p.max(q));
            let (color, paint, ink) = if b >= a { up } else { down };
            if let Some(color) = color {
                fill_with(out, segs.clone(), *color, paint.as_ref(), c.n);
            }
            if let Some(ink) = ink {
                ink.draw(out, segs);
            }
        }
    }
}

/// Series `j`'s line through `pts`: one path in the series colour, or, when the chart varies
/// colours by point or a point has its own line colour ([`Chart::segmented`]), one piece per
/// point (straight, or a piece of the smooth curve) in the line colour of the point it ends at.
fn series_line(out: &mut Vec<GraphicItem>, c: &Chart, j: usize, pts: &[Option<(f32, f32)>]) {
    let Some(s) = c.series.get(j) else { return };
    // TagCraft: over a gap, when the chart says so: the points there are, each still its own.
    let there: Vec<usize> = (0..pts.len()).filter(|i| pts.get(*i).is_some_and(Option::is_some)).collect();
    let span = c.blanks == Blanks::Span && there.len() < pts.len();
    let kept: Vec<Option<(f32, f32)>> = if span { there.iter().filter_map(|i| pts.get(*i).copied()).collect() } else { Vec::new() };
    let pts = if span { &kept[..] } else { pts };
    let own = |k: usize| if span { there.get(k).copied().unwrap_or(k) } else { k };
    if c.segmented(j) && s.smooth {
        for (to, piece) in smooth_pieces(pts) {
            c.line_ink(j, own(to)).draw(out, piece);
        }
    } else if c.segmented(j) {
        point_segments(out, pts, false, |i| c.line_ink(j, own(i)));
    } else {
        c.series_ink(j).draw(out, curve(pts.iter().copied(), s.smooth));
    }
}

/// Half a series' marker size, points; zero when it draws no markers.
fn marker_half(s: &Series, drawn: bool) -> f32 {
    if drawn { s.marker_size.filter(|v| v.is_finite()).unwrap_or(6.0).clamp(2.0, 72.0) / 2.0 } else { 0.0 }
}

/// TagCraft: one marker of a legend key.
pub(super) fn mark(out: &mut Vec<GraphicItem>, symbol: Symbol, at: (f32, f32), half: f32, color: Rgb) {
    draw_marks(out, symbol, half, std::iter::once((at, color)));
}

/// TagCraft: the marker of a legend key.
pub(super) fn key_mark(out: &mut Vec<GraphicItem>, symbol: Symbol, at: (f32, f32), half: f32, color: Rgb, look: &MarkFmt) {
    if look.paint.is_some() || look.hollow || look.edge.is_some() {
        dressed_mark(out, symbol, at, half, (color, look), 1);
    } else {
        mark(out, symbol, at, half, color);
    }
}

/// TagCraft: the outline of a marker, closed; `None` for those made of lines.
fn mark_segs(symbol: Symbol, (x, y): (f32, f32), h: f32) -> Option<Vec<PathSeg>> {
    let oval = |h: f32| {
        let k = h * 0.552_285;
        vec![
            PathSeg::Move(x + h, y),
            PathSeg::Cubic(x + h, y + k, x + k, y + h, x, y + h),
            PathSeg::Cubic(x - k, y + h, x - h, y + k, x - h, y),
            PathSeg::Cubic(x - h, y - k, x - k, y - h, x, y - h),
            PathSeg::Cubic(x + k, y - h, x + h, y - k, x + h, y),
            PathSeg::Close,
        ]
    };
    Some(match symbol {
        Symbol::Circle => oval(h),
        Symbol::Dot => oval(h / 2.0),
        Symbol::Square => rect_segs(x - h, y - h, x + h, y + h),
        Symbol::Dash => rect_segs(x - h, y - h / 3.0, x + h, y + h / 3.0),
        Symbol::Diamond => vec![PathSeg::Move(x, y - h), PathSeg::Line(x + h, y), PathSeg::Line(x, y + h), PathSeg::Line(x - h, y), PathSeg::Close],
        Symbol::Triangle => vec![PathSeg::Move(x, y - h), PathSeg::Line(x + h, y + h), PathSeg::Line(x - h, y + h), PathSeg::Close],
        Symbol::X | Symbol::Plus | Symbol::Star => return None,
    })
}

/// A series' point markers in the series' symbol and size, for lines and scatter charts. Missing
/// points have none.
pub(super) fn markers(out: &mut Vec<GraphicItem>, c: &Chart, j: usize, pts: &[Option<(f32, f32)>]) {
    let Some(s) = c.series.get(j) else { return };
    let h = marker_half(s, true);
    // TagCraft: those with a paint, an outline of another colour or no fill are drawn on their own.
    let dressed = |i: usize| -> Option<MarkFmt> {
        let m = c.mark_look(j, Some(i));
        let edged = m.edge.as_ref().is_some_and(|e| e.color != c.marker_colour(j, i) || e.alpha < 0.999);
        (m.paint.is_some() || m.hollow || edged).then_some(m)
    };
    let there = || pts.iter().enumerate().filter_map(|(i, p)| p.map(|p| (i, p)));
    let plain = there().filter(|(i, _)| dressed(*i).is_none()).map(|(i, p)| (p, c.marker_colour(j, i)));
    draw_marks(out, s.symbol, h, plain);
    for (i, at) in there() {
        let Some(m) = dressed(i) else { continue };
        dressed_mark(out, s.symbol, at, h, (c.marker_colour(j, i), &m), pts.len());
    }
}

/// TagCraft: a marker with its own paint and outline.
fn dressed_mark(out: &mut Vec<GraphicItem>, symbol: Symbol, at: (f32, f32), h: f32, (color, m): (Rgb, &MarkFmt), many: usize) {
    let Some(segs) = mark_segs(symbol, at, h) else {
        // A marker made of lines has only its outline.
        return draw_marks(out, symbol, h, std::iter::once((at, m.edge.as_ref().map_or(color, |e| e.color))));
    };
    if !m.hollow {
        fill_with(out, segs.clone(), color, m.paint.as_ref(), many);
    }
    if let Some(ink) = &m.edge {
        ink.draw(out, segs);
    }
}

/// Markers of half the size `h`, each filled or stroked in its colour.
fn draw_marks(out: &mut Vec<GraphicItem>, symbol: Symbol, h: f32, all: impl Iterator<Item = ((f32, f32), Rgb)>) {
    let size = h * 2.0;
    let shape = |out: &mut Vec<GraphicItem>, rect: [f32; 4], kind: ShapeKind, colour: Rgb| {
        // TagCraft: on the open film, or see-through, it is a path.
        let mid = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        if mark_segs(symbol, mid, h).is_some_and(|segs| film::fill(out, &segs, colour, 1.0)) {
            return;
        }
        out.push(GraphicItem::Shape { rect, kind, fill: Some(colour), stroke: None, stroke_width: 0.0, alpha: 1.0 });
    };
    // Stroked symbols (x, plus, star) of one colour in a row share a path.
    let mut strokes: Vec<PathSeg> = Vec::new();
    let mut stroke_colour = None;
    for ((x, y), colour) in all {
        match symbol {
            Symbol::Circle => shape(out, [x - h, y - h, size, size], ShapeKind::Ellipse, colour),
            Symbol::Square => shape(out, [x - h, y - h, size, size], ShapeKind::Rectangle, colour),
            Symbol::Dot => shape(out, [x - h / 2.0, y - h / 2.0, h, h], ShapeKind::Ellipse, colour),
            Symbol::Dash => shape(out, [x - h, y - size / 6.0, size, size / 3.0], ShapeKind::Rectangle, colour),
            Symbol::Diamond => fill(
                out,
                vec![PathSeg::Move(x, y - h), PathSeg::Line(x + h, y), PathSeg::Line(x, y + h), PathSeg::Line(x - h, y), PathSeg::Close],
                colour,
            ),
            Symbol::Triangle => {
                fill(out, vec![PathSeg::Move(x, y - h), PathSeg::Line(x + h, y + h), PathSeg::Line(x - h, y + h), PathSeg::Close], colour)
            }
            Symbol::X | Symbol::Plus | Symbol::Star => {
                if let Some(prev) = stroke_colour.filter(|c| *c != colour) {
                    stroke(out, std::mem::take(&mut strokes), prev, MARKER_STROKE);
                }
                stroke_colour = Some(colour);
                if symbol != Symbol::Plus {
                    strokes.extend(seg(x - h, y - h, x + h, y + h));
                    strokes.extend(seg(x - h, y + h, x + h, y - h));
                }
                if symbol != Symbol::X {
                    strokes.extend(seg(x - h, y, x + h, y));
                    strokes.extend(seg(x, y - h, x, y + h));
                }
            }
        }
    }
    if let Some(c) = stroke_colour {
        stroke(out, strokes, c, MARKER_STROKE);
    }
}

/// A polyline through `pts`, a smooth curve (Catmull-Rom pieces) when `smooth` and there are at
/// least three points in a row; gaps (`None`) end a run.
pub(super) fn curve(pts: impl Iterator<Item = Option<(f32, f32)>>, smooth: bool) -> Vec<PathSeg> {
    if !smooth {
        return runs(pts);
    }
    let pts: Vec<Option<(f32, f32)>> = pts.collect();
    let mut segs = Vec::new();
    let mut i = 0;
    while i < pts.len() {
        let Some(first) = pts[i] else {
            i += 1;
            continue;
        };
        // Collect one run of points.
        let mut run = vec![first];
        while let Some(p) = pts.get(i + 1).copied().flatten() {
            run.push(p);
            i += 1;
        }
        i += 1;
        if run.len() < 3 {
            segs.extend(runs(run.into_iter().map(Some)));
            continue;
        }
        segs.push(PathSeg::Move(run[0].0, run[0].1));
        segs.extend((0..run.len() - 1).map(|k| catmull_rom(&run, k)));
    }
    segs
}

/// The piece of a smooth curve through `run` from point `k` to point `k + 1`: Catmull-Rom, the
/// tangent at a point running from the point before it to the point after it (ends mirror their
/// own tangent).
fn catmull_rom(run: &[(f32, f32)], k: usize) -> PathSeg {
    let p0 = run[k.max(1) - 1];
    let p1 = run[k];
    let p2 = run[k + 1];
    let p3 = run.get(k + 2).copied().unwrap_or(p2);
    let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
    let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
    PathSeg::Cubic(c1.0, c1.1, c2.0, c2.1, p2.0, p2.1)
}

/// [`curve`] with `smooth` set, cut into one path per piece, each with the index of the point it
/// ends at, so a series that varies colours by point can draw each piece in its own colour. The
/// pieces are the same curves the single path draws; a run of two points is a straight segment.
fn smooth_pieces(pts: &[Option<(f32, f32)>]) -> Vec<(usize, Vec<PathSeg>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pts.len() {
        if pts[i].is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while pts.get(i + 1).copied().flatten().is_some() {
            i += 1;
        }
        let run: Vec<(f32, f32)> = pts[start..=i].iter().flatten().copied().collect();
        for k in 0..run.len() - 1 {
            let (p1, p2) = (run[k], run[k + 1]);
            let to = if run.len() >= 3 { catmull_rom(&run, k) } else { PathSeg::Line(p2.0, p2.1) };
            out.push((start + k + 1, vec![PathSeg::Move(p1.0, p1.1), to]));
        }
        i += 1;
    }
    out
}

pub(super) fn areas(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame, labels: &mut Vec<DataLabel>) {
    if c.n == 0 {
        return;
    }
    let mut base = vec![0.0f64; c.n];
    let many = c.n.saturating_mul(c.series.len());
    // TagCraft: an area stands on the category axis, wherever that crosses the values.
    if !c.stacked() {
        base.fill(g.base);
    }
    for (j, s) in c.series.iter().enumerate().filter(|(_, s)| has_values(s)) {
        let vals = (0..c.n).map(|i| s.values.get(i).copied().flatten().unwrap_or(0.0));
        let top: Vec<f64> = if c.stacked() { base.iter().zip(vals).map(|(b, v)| b + v).collect() } else { vals.collect() };
        let mut segs = Vec::with_capacity(2 * c.n + 1);
        for (i, t) in top.iter().enumerate() {
            let (x, y) = (g.cat_x(i), g.val(*t));
            segs.push(if i == 0 { PathSeg::Move(x, y) } else { PathSeg::Line(x, y) });
        }
        for (i, b) in base.iter().enumerate().rev() {
            segs.push(PathSeg::Line(g.cat_x(i), g.val(*b)));
        }
        segs.push(PathSeg::Close);
        if !s.no_fill {
            fill_with(out, segs.clone(), c.series_colour(j), c.series_paint(j).as_ref(), many);
        }
        if let Some(ink) = c.point_edge(j, usize::MAX) {
            ink.draw(out, segs);
        }
        for (i, (t, b)) in top.iter().zip(&base).enumerate() {
            if let Some(ink) = &c.joins.drop {
                ink.draw(out, seg(g.cat_x(i), g.val(*t), g.cat_x(i), g.val(g.base)));
            }
            if let Some(tag) = c.tag(j, i, None) {
                // Those at the ends stay whole within the plot.
                let half = super::labels::label_size(&tag.text, &tag.look, &c.face).0 / 2.0;
                let x = g.cat_x(i).min(g.plot.right() - half).max(g.plot.x + half);
                labels.push(DataLabel {
                    x,
                    y: g.val((t + b) / 2.0),
                    text: tag.text,
                    inside: true,
                    pos: LabelPos::Above,
                    off: 0.0,
                    look: tag.look,
                });
            }
        }
        if c.stacked() {
            base = top;
        }
    }
}

/// Scatter series as lines, and as small markers when the series asks for them.
pub(super) fn draw_scatter(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame, labels: &mut Vec<DataLabel>) {
    for (j, s) in c.series.iter().enumerate() {
        let pts: Vec<Option<(f32, f32)>> =
            s.xs.iter()
                .zip(&s.values)
                .map(|(x, y)| match (x, y) {
                    (Some(x), Some(y)) => Some((g.scat_x(*x), g.val(*y))),
                    _ => None,
                })
                .collect();
        point_tags(c, j, &pts, labels);
        if s.line {
            series_line(out, c, j, &pts);
        }
        if c.draws_markers(j) {
            markers(out, c, j, &pts);
        }
    }
}

/// How far inside the chart's edge Word measures a bubble chart's size from, points.
const BUBBLE_INSET: f32 = 5.0;
/// How many plot areas a chart's bubbles may cover, all told.
pub(super) const BUBBLE_COVER: f32 = 256.0;
/// How many corners a chart's cut bubbles may have, all told.
const MAX_CUT_CORNERS: usize = 200_000;
/// Width of a bubble's outline, points: Word draws it this thin whatever the line's `w` (measured
/// in its PDF export with 1.5 and 3 pt lines).
const BUBBLE_OUTLINE: f32 = 0.25;

/// A bubble to draw: point `i` of series `j`, centred on (`x`, `y`) in axis units, of size `v`
/// and `d` points across.
pub(super) struct Bubble {
    j: usize,
    i: usize,
    pub(super) x: f64,
    pub(super) y: f64,
    v: f64,
    pub(super) d: f32,
}

/// The bubbles of `c` in drawing order, sized as Word sizes bubbles (measured in Word for
/// Microsoft 365). The largest size of the chart gets a diameter of `L * 3s / (3s + 1000)`, where
/// `L` is the short side of the room the title and legend leave (the chart less 5 pt a side when
/// it has neither, `area` being [`PAD`] inside its edge) and `s` is the `c:bubbleScale`. Other
/// bubbles scale from the largest by area, or by width with `c:sizeRepresents="w"`. A size of 0
/// isn't drawn, nor a negative one unless `c:showNegBubbles` is on (then at its magnitude). Points
/// without a size, an x or a y are skipped, and don't count towards the largest (Word, measured
/// with a size-64 point missing its x or its y). A series with no `c:bubbleSize` at all sizes every
/// point 1 (not checked against Word); one whose `c:bubbleSize` has no cached values draws none.
pub(super) fn bubble_list(c: &Chart, area: Rect) -> Vec<Bubble> {
    let Some(opts) = c.bubble else { return Vec::new() };
    let size = |s: &Series, i: usize| s.sizes.as_ref().map_or(Some(1.0), |v| v.get(i).copied().flatten());
    let shown = |v: f64| v > 0.0 || (opts.negative && v < 0.0);
    let mut out = Vec::new();
    for (j, s) in c.series.iter().enumerate() {
        for (i, (x, y)) in s.xs.iter().zip(&s.values).enumerate() {
            if let (Some(x), Some(y), Some(v)) = (*x, *y, size(s, i))
                && x.is_finite()
                && y.is_finite()
                && v.is_finite()
                && shown(v)
            {
                out.push(Bubble { j, i, x, y, v, d: 0.0 });
            }
        }
    }
    let largest = out.iter().map(|b| b.v.abs()).fold(0.0, f64::max);
    let [left, top, right, bottom] = super::EDGES;
    let side = f64::from(((area.w + left + right).min(area.h + top + bottom) - 2.0 * BUBBLE_INSET).max(0.0));
    let d_max = side * 3.0 * opts.scale / (3.0 * opts.scale + 1000.0);
    if !(largest > 0.0 && largest.is_finite() && d_max > 0.0 && d_max.is_finite()) {
        return Vec::new();
    }
    for b in &mut out {
        let share = b.v.abs() / largest;
        b.d = (d_max * if opts.by_width { share } else { share.sqrt() }) as f32;
    }
    out.retain(|b| b.d.is_finite() && b.d > 0.0);
    out
}

/// Bubble series: a circle per point in [`bubble_list`], centred on its x and y.
///
/// Word keeps bubbles inside the plot area: automatic axes leave room for them (see
/// [`Axes::fitting`]), a bubble crossing an end the file fixes is cut at the plot's edge, and a
/// point outside a fixed range isn't drawn (all measured in Word's PDF export). A cut bubble is a
/// path, not an ellipse. Drawing stops once the bubbles cover [`BUBBLE_COVER`] plot areas, which
/// bounds the overdraw of a hostile file (100,000 points, each up to half the chart's short side),
/// and bubbles stop being cut after [`MAX_CUT_CORNERS`].
///
/// A bubble is outlined when its point or series has a visible line. A negative bubble is drawn
/// inverted, as Office always does (MS-OI29500 §21.2.2.86, whatever `c:invertIfNegative` says):
/// white, outlined in its line colour or else black.
pub(super) fn draw_bubbles(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame, bubbles: &[Bubble], labels: &mut Vec<DataLabel>) {
    let Some(xs) = &g.xs else { return };
    let (xs, vs) = (xs.s, g.vs.s);
    let plot = g.plot;
    let budget = f64::from(BUBBLE_COVER) * f64::from(plot.w) * f64::from(plot.h);
    let (mut covered, mut corners) = (0.0, 0);
    for b in bubbles {
        if b.x < xs.lo || b.x > xs.hi || b.y < vs.lo || b.y > vs.hi {
            continue;
        }
        let Some(s) = c.series.get(b.j) else { continue };
        let (cx, cy, d) = (g.scat_x(b.x), g.val(b.y), b.d);
        let line = s.outlines.get(b.i).copied().flatten();
        // A point's own fill or `a:noFill` wins; else a series with `a:noFill` leaves it hollow.
        let filled = match s.points.get(b.i) {
            Some(p) if p.fill.is_some() => true,
            Some(p) if p.no_fill => false,
            _ => !s.no_fill,
        };
        let (fill, stroke) =
            if b.v < 0.0 { (Some(Rgb::WHITE), Some(line.unwrap_or(Rgb::BLACK))) } else { (filled.then(|| c.point_colour(b.j, b.i)), line) };
        let paint = c.point_paint(b.j, b.i).filter(|_| b.v >= 0.0 && fill.is_some());
        // Only a bubble that paints something counts against the budget; an empty one may
        // still have a label.
        let paints = fill.is_some() || stroke.is_some();
        if paints {
            covered += std::f64::consts::FRAC_PI_4 * f64::from(b.d) * f64::from(b.d);
            if covered > budget {
                break;
            }
        }
        let r = d / 2.0;
        let whole = cx - r >= plot.x && cy - r >= plot.y && cx + r <= plot.right() && cy + r <= plot.bottom();
        if let (Some(paint), Some(color), true) = (&paint, fill, whole) {
            let segs = mark_segs(Symbol::Circle, (cx, cy), r).unwrap_or_default();
            fill_with(out, segs.clone(), color, Some(paint), bubbles.len());
            if let Some(col) = stroke {
                super::canvas::stroke(out, segs, col, BUBBLE_OUTLINE);
            }
        } else if paints && whole {
            let stroke_width = if stroke.is_some() { BUBBLE_OUTLINE } else { 0.0 };
            out.push(GraphicItem::Shape { rect: [cx - r, cy - r, d, d], kind: ShapeKind::Ellipse, fill, stroke, stroke_width, alpha: 1.0 });
        } else if paints {
            let ring = circle(cx, cy, r);
            corners += ring.len();
            if corners > MAX_CUT_CORNERS {
                continue;
            }
            let cut = clip_polygon(&ring, plot);
            if cut.len() < 3 {
                continue;
            }
            if let Some(fill) = fill {
                fill_with(out, ring_segs(&cut), fill, paint.as_ref(), bubbles.len());
            }
            if let Some(col) = stroke {
                super::canvas::stroke(out, clip_ring(&ring, plot), col, BUBBLE_OUTLINE);
            }
        }
        if let Some(Tag { mut text, look, pos, .. }) = c.tag(b.j, b.i, None) {
            // At the bubble's edge on the side `c:dLblPos` names (right when it names none, as Word
            // places them), or its centre. For a bubble the plot cuts, the whole label is kept
            // inside the plot: cut short to the plot's width, and left out when the plot can't
            // hold a line of it.
            let pos = pos.unwrap_or(LabelPos::Right);
            let (mut x, mut y) = match pos {
                LabelPos::Above => (cx, cy - r),
                LabelPos::Below => (cx, cy + r),
                LabelPos::Left => (cx - r, cy),
                LabelPos::Center => (cx, cy),
                _ => (cx + r, cy),
            };
            if !whole {
                // How far the label reaches left, right, up and down from (x, y), as
                // `draw_data_labels` places it.
                let face = look.text.on(&c.face);
                if label_size(&text, &look, &c.face).0 > plot.w {
                    text = clip_text(&text, plot.w - 4.0, &face);
                }
                let (w, lh) = label_size(&text, &look, &c.face);
                if lh > plot.h || text.is_empty() || w > plot.w {
                    continue;
                }
                let (l, rt, up, dn) = match pos {
                    LabelPos::Above => (w / 2.0, w / 2.0, lh, 0.0),
                    LabelPos::Below => (w / 2.0, w / 2.0, 0.0, lh),
                    LabelPos::Left => (w, 0.0, lh / 2.0, lh / 2.0),
                    LabelPos::Center => (w / 2.0, w / 2.0, lh / 2.0, lh / 2.0),
                    _ => (0.0, w, lh / 2.0, lh / 2.0),
                };
                x = x.min(plot.right() - rt).max(plot.x + l);
                y = y.min(plot.bottom() - dn).max(plot.y + up);
            }
            labels.push(DataLabel { x, y, text, inside: false, pos, off: 0.0, look });
        }
    }
}

/// A circle as a closed polygon, with enough corners that it strays under 0.1 pt from the circle.
fn circle(cx: f32, cy: f32, r: f32) -> Vec<(f32, f32)> {
    let n = ((r.max(0.0).sqrt() * 8.0).ceil() as usize).clamp(8, 256);
    (0..n)
        .map(|k| {
            let t = k as f32 / n as f32 * std::f32::consts::TAU;
            (cx + r * t.cos(), cy + r * t.sin())
        })
        .collect()
}

/// The part of the convex polygon `poly` inside `rect` (Sutherland-Hodgman).
fn clip_polygon(poly: &[(f32, f32)], rect: Rect) -> Vec<(f32, f32)> {
    let pts = cut(poly, |p| p.0 - rect.x);
    let pts = cut(&pts, |p| rect.right() - p.0);
    let pts = cut(&pts, |p| p.1 - rect.y);
    cut(&pts, |p| rect.bottom() - p.1)
}

/// The parts of the closed polygon `ring`'s outline inside `rect`, as open paths.
fn clip_ring(ring: &[(f32, f32)], rect: Rect) -> Vec<PathSeg> {
    let mut segs = Vec::new();
    let mut pen: Option<(f32, f32)> = None;
    for (k, &p) in ring.iter().enumerate() {
        let q = ring.get(k + 1).or(ring.first()).copied().unwrap_or(p);
        let Some((a, b)) = clip_segment(p, q, rect) else {
            pen = None;
            continue;
        };
        if pen != Some(a) {
            segs.push(PathSeg::Move(a.0, a.1));
        }
        segs.push(PathSeg::Line(b.0, b.1));
        pen = Some(b);
    }
    segs
}

/// The part of the segment `p`..`q` inside `rect` (Liang-Barsky), if any.
pub(super) fn clip_segment(p: (f32, f32), q: (f32, f32), rect: Rect) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (den, num) in [(-dx, p.0 - rect.x), (dx, rect.right() - p.0), (-dy, p.1 - rect.y), (dy, rect.bottom() - p.1)] {
        if den == 0.0 {
            if num < 0.0 {
                return None;
            }
            continue;
        }
        let t = num / den;
        if den < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
    }
    (t0 <= t1).then_some(((p.0 + t0 * dx, p.1 + t0 * dy), (p.0 + t1 * dx, p.1 + t1 * dy)))
}

