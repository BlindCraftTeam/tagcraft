//! TagCraft: pie of pie and bar of pie charts (`c:ofPieChart`): a pie whose small slices are
//! together one slice, "Other", and are drawn apart in a second pie or bar beside it.

use super::canvas::{Rect, rect_segs, seg};
use super::ink::fill_with;
use super::labels::{Tag, draw_data_labels, general_value, label_size, leader};
use super::model::{DataLabel, LabelPos, OfPie, Split};
use super::polar::{polar, pulled, slice, slice_label};
use super::solid::plain;
use super::{Chart, FRAC_PI_2, GraphicItem, TAU};

/// What the slice of the first pie that stands for the second is called.
const OTHER: &str = "Other";

/// Which points are in the second plot.
fn split(o: &OfPie, vals: &[f64], total: f64) -> Vec<bool> {
    let n = vals.len();
    match &o.split {
        Split::Last(k) => {
            // A third of them, rounded up, where the file doesn't say ([MS-OI29500] on splitType).
            let k = k.unwrap_or(n.div_ceil(3)).min(n);
            (0..n).map(|i| i >= n - k).collect()
        }
        Split::Percent(p) => vals.iter().map(|v| v / total * 100.0 < *p).collect(),
        Split::Value(x) => vals.iter().map(|v| v < x).collect(),
        Split::Points(at) => (0..n).map(|i| at.contains(&i)).collect(),
    }
}

pub(super) fn draw(out: &mut Vec<GraphicItem>, c: &Chart, o: &OfPie, area: Rect) {
    let Some(s) = c.series.first() else { return };
    let vals: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
    let total: f64 = vals.iter().sum();
    if !(total > 0.0 && total.is_finite()) {
        return;
    }
    let apart = split(o, &vals, total);
    let rest: f64 = vals.iter().zip(&apart).filter(|(_, a)| **a).map(|(v, _)| v).sum();
    // The width of the second plot and the gap before it, in radii of the first pie.
    let second_w = if o.bar { o.size } else { 2.0 * o.size };
    let bar_label = |i: usize| c.tag(0, i, Some(vals[i] / total)).filter(|t| t.pos == Some(LabelPos::OutEnd)).map(|t| label_size(&t.text, &t.look, &c.face).0);
    let beside = if o.bar && rest > 0.0 { (0..vals.len()).filter(|i| apart[*i]).filter_map(bar_label).fold(0.0, f32::max) } else { 0.0 };
    let area = Rect { w: area.w - beside.min(area.w * 0.3), ..area };
    let across = 2.0 + if rest > 0.0 { o.gap * o.size + second_w } else { 0.0 };
    let outside = matches!(s.opts.pos, Some(LabelPos::OutEnd)) && s.opts.shows();
    let room = if outside { f64::from(c.face.line() * 1.5) } else { 0.0 };
    let r = ((f64::from(area.w) - 4.0 - 2.0 * room) / across).min((f64::from(area.h) - 4.0 - 2.0 * room) / 2.0 / o.size.max(1.0));
    if !(r >= 1.0) {
        return;
    }
    let left = f64::from(area.x) + (f64::from(area.w) - across * r) / 2.0;
    let (cx, cy) = (left + r, f64::from(area.y + area.h / 2.0));
    let mut labels: Vec<DataLabel> = Vec::new();
    // The labels with a line to their slice, and where on its edge that starts.
    let mut lines: Vec<(usize, (f64, f64))> = Vec::new();
    let mut label = |tag: Tag, mid: (f64, f64), r: f64, t: f64, labels: &mut Vec<DataLabel>| {
        let out_end = tag.pos == Some(LabelPos::OutEnd);
        if tag.leader {
            lines.push((labels.len(), polar(mid.0, mid.1, r, t)));
        }
        labels.push(slice_label(tag, mid, r, r * 0.65, t, !out_end));
    };
    // "Other" lies towards the second plot; the slices follow it round.
    let half = rest / total * TAU / 2.0;
    let mut a = FRAC_PI_2 + half;
    for (i, v) in vals.iter().enumerate().filter(|(i, v)| !apart[*i] && **v > 0.0) {
        let b = a + v / total * TAU;
        let t = (a + b) / 2.0;
        let mid = polar(cx, cy, r * pulled(c, 0, i).min(0.5), t);
        piece(out, c, i, slice(mid.0, mid.1, r, 0.0, a, b), vals.len());
        if let Some(tag) = c.tag(0, i, Some(v / total)) {
            label(tag, mid, r, t, &mut labels);
        }
        a = b;
    }
    if rest > 0.0 {
        let color = if c.vary { c.auto_colour(vals.len(), vals.len() + 1) } else { c.series_colour(0) };
        let paint = c.series_paint(0).filter(|_| !c.vary);
        fill_with(out, slice(cx, cy, r, 0.0, FRAC_PI_2 - half, FRAC_PI_2 + half), color, paint.as_ref(), vals.len());
        if let Some(ink) = c.point_edge(0, usize::MAX) {
            ink.draw(out, slice(cx, cy, r, 0.0, FRAC_PI_2 - half, FRAC_PI_2 + half));
        }
        if s.opts.shows() {
            let mut words = Vec::new();
            if s.opts.cat == Some(true) {
                words.push(OTHER.to_string());
            }
            if s.opts.val == Some(true) {
                words.push(general_value(rest));
            }
            if s.opts.pct == Some(true) {
                words.push(format!("{:.0}%", rest / total * 100.0));
            }
            if !words.is_empty() {
                let mut l = plain((cx + r * 0.65) as f32, cy as f32, words.join(s.opts.sep.as_deref().unwrap_or("; ")), true);
                l.look = super::model::LabelLook { key: None, moved: None, ..s.opts.look.clone() };
                labels.push(l);
            }
        }
        let r2 = r * o.size;
        let x = cx + r + r * o.gap * o.size;
        // The lines from the slice's corners to the second plot's.
        if let Some(ink) = &o.lines {
            let to = if o.bar { x } else { x + r2 };
            for (t, y) in [(FRAC_PI_2 - half, cy - r2), (FRAC_PI_2 + half, cy + r2)] {
                let from = polar(cx, cy, r, t);
                ink.draw(out, seg(from.0 as f32, from.1 as f32, to as f32, y as f32));
            }
        }
        let small = || vals.iter().enumerate().filter(|(i, v)| apart[*i] && **v > 0.0);
        if o.bar {
            let mut y = cy - r2;
            for (i, v) in small() {
                let h = v / rest * 2.0 * r2;
                piece(out, c, i, rect_segs(x as f32, y as f32, (x + second_w * r) as f32, (y + h) as f32), vals.len());
                if let Some(tag) = c.tag(0, i, Some(v / total)) {
                    let inside = tag.pos != Some(LabelPos::OutEnd);
                    let (w, _) = label_size(&tag.text, &tag.look, &c.face);
                    let at = if inside { x + second_w * r / 2.0 } else { x + second_w * r + f64::from(w) / 2.0 + 2.0 };
                    let mut l = plain(at as f32, (y + h / 2.0) as f32, tag.text, inside);
                    (l.look, l.pos) = (tag.look, LabelPos::Center);
                    labels.push(l);
                }
                y += h;
            }
        } else {
            let mut a = 0.0;
            for (i, v) in small() {
                let b = a + v / rest * TAU;
                piece(out, c, i, slice(x + r2, cy, r2, 0.0, a, b), vals.len());
                if let Some(tag) = c.tag(0, i, Some(v / total)) {
                    label(tag, (x + r2, cy), r2, (a + b) / 2.0, &mut labels);
                }
                a = b;
            }
        }
    }
    for (k, (x, y)) in lines {
        if let Some(l) = labels.get(k) {
            leader(out, l, (x as f32, y as f32), c.page);
        }
    }
    draw_data_labels(out, &labels, &c.face, false, c.page);
}

/// Draws point `i`, whose outline is `segs`.
fn piece(out: &mut Vec<GraphicItem>, c: &Chart, i: usize, segs: Vec<super::PathSeg>, many: usize) {
    if !c.point(0, i).is_some_and(|p| p.no_fill && p.fill.is_none()) {
        fill_with(out, segs.clone(), c.point_colour(0, i), c.point_paint(0, i).as_ref(), many);
    }
    if let Some(ink) = c.point_edge(0, i) {
        ink.draw(out, segs);
    }
}
