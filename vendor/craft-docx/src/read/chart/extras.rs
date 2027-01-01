//! TagCraft: what is drawn over a series: its trendlines and its error bars.

use craft_drawingml::chart::{SeriesStats, TrendlineType};

use super::canvas::{Rect, seg};
use super::ink::{Face, Ink};
use super::model::{Kind, Series, Trend};
use super::plot::{Slots, clip_segment};
use super::stage::Frame;
use super::{Chart, GraphicItem, PathSeg};

/// Half the width of the line that ends an error bar, points.
const CAP: f32 = 2.5;
/// Width of a trendline that has none of its own.
const TREND_W: f32 = 1.5;
/// Most categories a trendline looks ahead or back over.
const MAX_AHEAD: f64 = 1000.0;

/// The ends of every error bar of `c` along its x values or its values, added to `pts`.
pub(super) fn error_ends(c: &Chart, along_x: bool, pts: &mut Vec<f64>) {
    for (j, s) in c.series.iter().enumerate() {
        for e in s.errors.iter().filter(|e| (e.along_x && c.kind.xy()) == along_x) {
            let stats = SeriesStats::of(if along_x { &s.xs } else { &s.values });
            for i in 0..c.n {
                let v = if along_x { s.xs.get(i).copied().flatten() } else { s.values.get(i).copied().flatten() };
                if let Some((lo, hi)) = v.and_then(|v| e.bars.range_in(&stats, i, v)) {
                    let under = if along_x { 0.0 } else { stack_under(c, j, i) };
                    pts.extend([lo + under, hi + under]);
                }
            }
        }
    }
}

/// How high the stack is that point `i` of series `j` stands on.
fn stack_under(c: &Chart, j: usize, i: usize) -> f64 {
    if !c.stacked() {
        return 0.0;
    }
    let at = |s: &Series| s.values.get(i).copied().flatten();
    let up = c.series.get(j).and_then(at).unwrap_or(0.0) >= 0.0;
    // Bars pile up and down from zero apart; lines and areas on one another.
    c.series.iter().take(j).filter_map(at).filter(|v| c.kind != Kind::Bar || (*v >= 0.0) == up).sum()
}

/// The error bars of `c`.
pub(super) fn error_bars(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame) {
    let slots = Slots::of(c, g);
    for (j, s) in c.series.iter().enumerate() {
        for e in &s.errors {
            let Some(ink) = &e.ink else { continue };
            let along_x = e.along_x && c.kind.xy();
            let stats = SeriesStats::of(if along_x { &s.xs } else { &s.values });
            let mut segs = Vec::new();
            for i in 0..c.n {
                let Some(v) = s.values.get(i).copied().flatten() else { continue };
                let x = s.xs.get(i).copied().flatten();
                let Some((lo, hi)) = (if along_x { x } else { Some(v) }).and_then(|v| e.bars.range_in(&stats, i, v)) else { continue };
                let under = stack_under(c, j, i);
                // Both ends as drawn, the way across and which ends have a cap.
                let (a, b, flat) = if along_x {
                    let y = g.val(v);
                    ((g.scat_x(lo), y), (g.scat_x(hi), y), true)
                } else {
                    let mid = match c.kind {
                        Kind::Bar => {
                            let (a, thick) = slots.at(g, j, i);
                            a + thick / 2.0
                        }
                        Kind::Scatter | Kind::Bubble => match x {
                            Some(x) => g.scat_x(x),
                            None => continue,
                        },
                        _ => g.cat_x(i),
                    };
                    let (p, q) = (g.val(lo + under), g.val(hi + under));
                    if g.horiz { ((p, mid), (q, mid), true) } else { ((mid, p), (mid, q), false) }
                };
                segs.extend(seg(a.0, a.1, b.0, b.1));
                if e.bars.end_cap {
                    for (end, on) in [(a, e.bars.bar_type != "plus"), (b, e.bars.bar_type != "minus")] {
                        if on {
                            segs.extend(if flat { seg(end.0, end.1 - CAP, end.0, end.1 + CAP) } else { seg(end.0 - CAP, end.1, end.0 + CAP, end.1) });
                        }
                    }
                }
            }
            if !segs.is_empty() {
                ink.draw(out, segs);
            }
        }
    }
}

/// How many categories the trendlines of `c` need before its first and after its last.
pub(super) fn ahead(c: &Chart) -> (usize, usize) {
    if c.kind.xy() {
        return (0, 0);
    }
    // Half a category of room is there already.
    let room = |v: Option<f64>| (v.unwrap_or(0.0).clamp(0.0, MAX_AHEAD) - 0.5).ceil().max(0.0) as usize;
    let all = c.series.iter().flat_map(|s| &s.trends);
    all.fold((0, 0), |(b, f), t| (b.max(room(t.line.backward)), f.max(room(t.line.forward))))
}

/// The points a series' trendlines are worked out from; categories count from 1.
fn points(c: &Chart, s: &Series) -> (Vec<f64>, Vec<f64>) {
    let x = |i: usize| match (&c.dated, c.kind.xy()) {
        (_, true) => s.xs.get(i).copied().flatten(),
        (Some(d), _) => d.at.get(i).map(|p| *p as f64 + 1.0),
        _ => Some((i + 1) as f64),
    };
    (0..s.values.len()).filter_map(|i| Some((x(i)?, s.values.get(i).copied().flatten()?))).unzip()
}

/// What a trendline is called in the legend.
pub(super) fn trend_name(t: &Trend, series: &str) -> String {
    if let Some(n) = &t.line.name {
        return n.clone();
    }
    let kind = match t.line.kind {
        TrendlineType::Exp => "Expon.".to_string(),
        TrendlineType::Linear => "Linear".to_string(),
        TrendlineType::Log => "Log.".to_string(),
        TrendlineType::MovingAvg => format!("{} per. Mov. Avg.", t.line.period.unwrap_or(2)),
        TrendlineType::Poly => "Poly.".to_string(),
        TrendlineType::Power => "Power".to_string(),
    };
    format!("{kind} ({series})")
}

/// The colour of a trendline: its own, else its series'.
pub(super) fn trend_ink(c: &Chart, j: usize, t: &Trend) -> Option<Ink> {
    let own = t.ink.as_ref()?;
    // No width: the file gives the line no look of its own.
    Some(if own.w > 0.0 { own.clone() } else { Ink::new(c.series_colour(j), TREND_W) })
}

/// The trendlines of `c`, with their equations.
pub(super) fn trendlines(out: &mut Vec<GraphicItem>, c: &Chart, g: &Frame, face: &Face) {
    if c.stacked() {
        return;
    }
    for (j, s) in c.series.iter().enumerate().filter(|(_, s)| !s.trends.is_empty()) {
        let (xs, ys) = points(c, s);
        for t in &s.trends {
            let (Some(fit), Some(ink)) = (t.line.fit(&xs, &ys), trend_ink(c, j, t)) else { continue };
            let (x0, x1) = fit.span(t.line.forward, t.line.backward);
            let place = |(x, y): (f64, f64)| {
                let (a, v) = (if c.kind.xy() { g.scat_loose(x) } else { g.along(x - 1.0) }, g.val_loose(y));
                if g.horiz { (v, a) } else { (a, v) }
            };
            let line: Vec<(f32, f32)> = fit.samples(x0, x1).into_iter().map(place).collect();
            let mut segs: Vec<PathSeg> = Vec::new();
            let mut pen = None;
            for pair in line.windows(2) {
                if let [p, q] = pair
                    && [p.0, p.1, q.0, q.1].iter().all(|v| v.is_finite())
                    && let Some((a, b)) = clip_segment(*p, *q, g.plot)
                {
                    if pen != Some(a) {
                        segs.push(PathSeg::Move(a.0, a.1));
                    }
                    segs.push(PathSeg::Line(b.0, b.1));
                    pen = Some(b);
                } else {
                    pen = None;
                }
            }
            ink.draw(out, segs);
            let words = t.written.clone().unwrap_or_else(|| t.line.caption(&fit));
            if words.is_empty() || !(t.line.disp_eq || t.line.disp_r_sqr) {
                continue;
            }
            // Above the line's far end, inside the plot.
            let Some(end) = line.iter().rev().find(|p| p.0.is_finite() && p.1.is_finite()) else { continue };
            let lines: Vec<&str> = words.lines().collect();
            let w = lines.iter().map(|l| face.w(l)).fold(0.0, f32::max) + 4.0;
            let h = face.line() * lines.len() as f32;
            let x = (end.0 - w).clamp(g.plot.x, (g.plot.right() - w).max(g.plot.x));
            let y = (end.1 - h - 2.0).clamp(g.plot.y, (g.plot.bottom() - h).max(g.plot.y));
            for (k, l) in lines.iter().enumerate() {
                face.put(out, Rect { x, y: y + k as f32 * face.line(), w, h: face.line() }, l, super::TextAlign::Right, 0.0);
            }
        }
    }
}
