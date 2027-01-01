//! Data labels: what each says and where it is drawn. Upstream drew the value alone; TagCraft
//! adds names, shares, bubble sizes, texts from cells and written by hand, legend keys, the
//! labels' own letters and boxes, and labels moved by hand.

use super::canvas::{Rect, rect_segs, seg, swatch};
use super::format::format_value;
use super::ink::{Face, Ink, fill_with};
use super::model::{DataLabel, LabelLook, LabelOpts, LabelPos};
use super::parse::category_text;
use super::{AXIS, Chart, GAP, GraphicItem, Rgb, TextAlign};

/// What stands between the parts of a label where the file doesn't say.
const SEPARATOR: &str = "; ";
/// Longest label drawn, characters.
const MAX_TEXT: usize = 400;

/// What one data label says, how it looks and where the file puts it.
pub(super) struct Tag {
    pub(super) text: String,
    pub(super) look: LabelLook,
    pub(super) pos: Option<LabelPos>,
    /// A line leads to the label when it has been moved away.
    pub(super) leader: bool,
}

impl Chart {
    /// The label of point `i` of series `j`, when it shows one: the value as the file has it, in
    /// the labels' own number format, else the series' one, with whatever else is asked for.
    /// `share` is the point's part of its whole (pies), 0 to 1.
    pub(super) fn tag(&self, j: usize, i: usize, share: Option<f64>) -> Option<Tag> {
        let s = self.series.get(j)?;
        let own = s.own_labels.get(&i).map(|l| l.under(&s.opts));
        let o: &LabelOpts = own.as_ref().unwrap_or(&s.opts);
        if !o.shows() {
            return None;
        }
        let v = s.raw.get(i).copied().flatten()?;
        // An axis in thousands has its labels in thousands too.
        let shown = v / self.val.units.as_ref().map_or(1.0, |u| u.0);
        let fmt = o.fmt.as_ref().map_or(s.fmt.as_deref(), |f| f.as_deref().or(s.fmt.as_deref())).filter(|f| !f.eq_ignore_ascii_case("General"));
        let number = |v: f64| fmt.map_or_else(|| general_value(v), |f| format_value(v, f, 1.0));
        let value = || number(shown);
        let percent = || {
            let code = o.fmt.as_ref().and_then(|f| f.as_deref()).filter(|f| f.contains('%') || o.val != Some(true));
            share.map(|p| format_value(p, code.filter(|c| !c.eq_ignore_ascii_case("General")).unwrap_or("0%"), 0.01)).unwrap_or_default()
        };
        let category = || {
            if self.kind.xy() {
                let x = s.xs.get(i).copied().flatten().unwrap_or((i + 1) as f64);
                category_text(x, s.x_fmt.as_deref().unwrap_or("General"), 0.0, self.date1904)
            } else {
                self.cats.get(i).cloned().unwrap_or_default()
            }
        };
        let size = || s.sizes.as_ref().and_then(|z| z.get(i).copied().flatten()).map(general_value).unwrap_or_default();
        let cell = || s.cells.get(i).cloned().unwrap_or_default();
        let text = if let Some(w) = &o.written {
            let mut t = w.clone();
            for (field, what) in [
                ("[CATEGORY]", &category as &dyn Fn() -> String),
                ("[SERIES]", &|| s.name.clone()),
                ("[VALUE]", &value),
                ("[PERCENT]", &percent),
                ("[SIZE]", &size),
                ("[CELL]", &cell),
            ] {
                if t.contains(field) {
                    t = t.replace(field, &what());
                }
            }
            t
        } else {
            let mut parts: Vec<String> = Vec::new();
            let mut add = |on: Option<bool>, what: &dyn Fn() -> String| {
                if on == Some(true) {
                    parts.push(what());
                }
            };
            add(o.cells, &cell);
            add(o.ser, &|| s.name.clone());
            add(o.cat, &category);
            add(o.val, &value);
            add(o.pct.filter(|_| share.is_some()), &percent);
            add(o.size.filter(|_| s.sizes.is_some()), &size);
            parts.retain(|p| !p.is_empty());
            parts.join(o.sep.as_deref().unwrap_or(SEPARATOR))
        };
        let text: String = text.chars().take(MAX_TEXT).collect();
        if text.trim().is_empty() {
            return None;
        }
        let key = (o.key == Some(true)).then(|| self.key(j, Some(i)));
        let leader = o.leader == Some(true);
        // A slice's label has its line already.
        let lead = o.look.lead.filter(|_| !leader);
        Some(Tag { text, look: LabelLook { key, lead, ..o.look.clone() }, pos: o.pos, leader })
    }
}

/// A value in the `General` format: whole numbers without decimals, others with up to six.
pub(super) fn general_value(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{v:.0}");
    }
    if v.abs() < 1e-4 {
        return tiny(v);
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_string() } else { s.to_string() }
}

/// A number too small for six decimals, as Office writes it: 1.5E-07.
pub(super) fn tiny(v: f64) -> String {
    let s = format!("{v:.5e}");
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let m = m.trim_end_matches('0').trim_end_matches('.');
    format!("{m}E-{:0>2}", e.trim_start_matches('-'))
}

/// How wide a label is and how tall, points.
pub(super) fn label_size(text: &str, look: &LabelLook, face: &Face) -> (f32, f32) {
    let f = look.text.on(face);
    let w = text.lines().map(|l| f.w(l)).fold(0.0, f32::max);
    (w + 4.0 + look.key.as_ref().map_or(0.0, |k| k.wide() + GAP), f.line() * text.lines().count().max(1) as f32)
}

/// Moves the labels outside a pie apart where one would cover another: those above it up, those
/// below it down, those beside it away from its middle `cy`. Labels moved by hand stay.
pub(super) fn spread(labels: &mut [DataLabel], face: &Face, cy: f32, page: (f32, f32)) {
    const MOST: usize = 200;
    let mut taken: Vec<Rect> = Vec::new();
    for l in labels.iter_mut().filter(|l| !l.inside && l.look.moved.is_none()).take(MOST) {
        let (w, h) = label_size(&l.text, &l.look, face);
        let at = |y: f32| match l.pos {
            LabelPos::Left => Rect { x: l.x - l.off - w, y: y - h / 2.0, w, h },
            LabelPos::Right => Rect { x: l.x + l.off, y: y - h / 2.0, w, h },
            LabelPos::Below => Rect { x: l.x - w / 2.0, y: y + l.off, w, h },
            _ => Rect { x: l.x - w / 2.0, y: y - l.off - h, w, h },
        };
        let up = matches!(l.pos, LabelPos::Above) || (l.pos != LabelPos::Below && l.y < cy);
        let step = if up { -h / 2.0 } else { h / 2.0 };
        // Labels touch by a hair without covering a letter.
        let hits = |r: &Rect| taken.iter().any(|t| r.x < t.right() - 2.0 && t.x < r.right() - 2.0 && r.y < t.bottom() - 1.0 && t.y < r.bottom() - 1.0);
        let free = (0..24).map(|k| l.y + k as f32 * step).find(|y| {
            let r = at(*y);
            r.y >= 0.0 && r.bottom() <= page.1 && !hits(&r)
        });
        if let Some(y) = free {
            l.y = y;
        }
        taken.push(at(l.y));
    }
}

/// Data labels over the drawn chart. Beside labels sit above their point, or right of it for
/// horizontal bars (`beside_right`). `page` is the chart's size, which labels moved by hand are
/// moved by shares of.
pub(super) fn draw_data_labels(out: &mut Vec<GraphicItem>, labels: &[DataLabel], face: &Face, beside_right: bool, page: (f32, f32)) {
    for l in labels {
        let own = Face { color: if l.inside { Rgb::WHITE } else { face.color }, ..face.clone() };
        let f = l.look.text.on(&own);
        let lh = f.line();
        let (w, h) = label_size(&l.text, &l.look, &own);
        let centred = |y: f32| (Rect { x: l.x - w / 2.0, y, w, h }, TextAlign::Center);
        let (mut rect, align) = if l.inside && l.off <= 0.0 {
            centred(l.y - h / 2.0)
        } else if l.off > 0.0 || l.pos != LabelPos::Above {
            let o = l.off;
            match l.pos {
                LabelPos::Left => (Rect { x: l.x - o - w, y: l.y - h / 2.0, w, h }, TextAlign::Right),
                LabelPos::Below => centred(l.y + o),
                LabelPos::Center => centred(l.y - h / 2.0),
                LabelPos::Above => centred(l.y - o - h),
                _ => (Rect { x: l.x + o, y: l.y - h / 2.0, w, h }, TextAlign::Left),
            }
        } else if beside_right {
            (Rect { x: l.x + GAP / 2.0, y: l.y - h / 2.0, w, h }, TextAlign::Left)
        } else {
            centred(l.y - h)
        };
        if let Some((dx, dy)) = l.look.moved {
            rect.x += dx * page.0;
            rect.y += dy * page.1;
        }
        // No label leaves the chart.
        rect.x = rect.x.min(page.0 - rect.w).max(0.0);
        rect.y = rect.y.min(page.1 - rect.h).max(0.0);
        if l.look.lead == Some(true) && l.look.moved.is_some() {
            lead_to(out, l, &rect);
        }
        if l.look.fill.is_some() || l.look.paint.is_some() {
            let segs = rect_segs(rect.x, rect.y, rect.right(), rect.bottom());
            fill_with(out, segs, l.look.fill.unwrap_or(Rgb::WHITE), l.look.paint.as_ref(), labels.len());
        }
        if let Some(ink) = &l.look.line {
            ink.draw(out, rect_segs(rect.x, rect.y, rect.right(), rect.bottom()));
        }
        if let Some(key) = &l.look.key {
            let wide = key.wide();
            swatch(out, rect.x + 2.0, rect.y, lh, wide, key);
            rect.x += wide + GAP;
            rect.w -= wide + GAP;
        }
        for (k, line) in l.text.lines().enumerate() {
            f.put(out, Rect { y: rect.y + k as f32 * lh, h: lh, ..rect }, line, align, 0.0);
        }
    }
}

/// The line from a slice at (`x`, `y`) to its label, when the label was moved away from it.
pub(super) fn leader(out: &mut Vec<GraphicItem>, l: &DataLabel, (x, y): (f32, f32), page: (f32, f32)) {
    if let Some((dx, dy)) = l.look.moved {
        let to = (l.x + dx * page.0, l.y + dy * page.1);
        if (to.0 - x).hypot(to.1 - y) > 12.0 {
            lead_ink(l).draw(out, seg(x, y, to.0, to.1));
        }
    }
}

/// The line from a point of a chart without slices to its label, when that was moved away: to the
/// middle of the label's nearest side.
fn lead_to(out: &mut Vec<GraphicItem>, l: &DataLabel, r: &Rect) {
    let (mx, my) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let far = |p: &(f32, f32)| (p.0 - l.x).hypot(p.1 - l.y);
    let sides = [(mx, r.y), (mx, r.bottom()), (r.x, my), (r.right(), my)];
    if let Some(to) = sides.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
        && far(&to) > 12.0
    {
        lead_ink(l).draw(out, seg(l.x, l.y, to.0, to.1));
    }
}

/// The line to a moved label: as the file has it, or a thin grey one.
fn lead_ink(l: &DataLabel) -> Ink {
    l.look.lead_ink.clone().unwrap_or_else(|| Ink::new(AXIS, 0.75))
}
