//! Data labels: what each says and where it is drawn. Upstream drew the value alone; TagCraft
//! adds names, shares, bubble sizes, texts from cells and written by hand, legend keys, the
//! labels' own letters and boxes, and labels moved by hand.

use super::canvas::{KEY_GAP, Rect, rect_segs, seg, swatch};
use super::format::format_value;
use super::ink::{Face, Ink, fill_with};
use super::model::{DataLabel, Kind, LabelLook, LabelOpts, LabelPos};
use super::parse::category_text;
use super::{AXIS, Chart, GAP, GraphicItem, PathSeg, Rgb, TextAlign};

/// Longest label drawn, characters.
const MAX_TEXT: usize = 400;
/// The widest a label gets, as a share of the chart's width, and the room beside its words, points.
const WIDEST: f32 = 0.2;
const INSET: f32 = 3.0;
/// The room in a label's box left and right of its words, and above with below, points.
const BOX: f32 = 3.6;
/// How near its point a label needs no line to it, points.
const NEAR: f32 = 6.0;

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
        let number = |v: f64| fmt.map_or_else(|| general_value(v), |f| format_value(v, f, 0.0));
        let value = || number(shown);
        let share = share.map(|p| (p, self.whole_share(j, i).unwrap_or(p)));
        let percent = || {
            let code = o.fmt.as_ref().and_then(|f| f.as_deref()).filter(|f| f.contains('%') || o.val != Some(true));
            let code = code.filter(|c| !c.eq_ignore_ascii_case("General")).unwrap_or("0%");
            share.map(|(p, whole)| format_value(if code == "0%" { whole } else { p }, code, 0.01)).unwrap_or_default()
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
            // Word puts a share under what it is a share of.
            let under = o.pct == Some(true) && o.val != Some(true) && share.is_some();
            parts.join(o.sep.as_deref().unwrap_or(if under { "\n" } else { self.list_sep }))
        };
        let text: String = text.chars().take(MAX_TEXT).collect();
        if text.trim().is_empty() {
            return None;
        }
        let key = (o.key == Some(true)).then(|| self.key(j, Some(i)));
        let leader = o.leader == Some(true);
        // A slice's label has its line already.
        let lead = o.look.lead.filter(|_| !leader);
        let mut look = LabelLook { key, lead, ..o.look.clone() };
        // In the chart's own colour, on a bar or slice too.
        if look.text.color.is_none() {
            (look.text.color, look.text.alpha) = (Some(self.face.color), self.face.alpha);
        }
        let text = in_lines(&text, &look, &self.face, self.page.0, matches!(self.kind, Kind::Pie | Kind::Doughnut));
        Some(Tag { text, look, pos: o.pos, leader })
    }
}

impl Chart {
    /// Point `i`'s part of series `j` in whole hundredths that add up to 1, as Word writes them: those
    /// with the most left over are rounded up, the first ones first. 8.57% may be 8%.
    fn whole_share(&self, j: usize, i: usize) -> Option<f64> {
        let vals: Vec<f64> = self.series.get(j)?.raw.iter().take(MAX_SHARES + 1).map(|v| v.unwrap_or(0.0).abs()).collect();
        let total: f64 = vals.iter().sum();
        if vals.len() > MAX_SHARES || !(total > 0.0 && total.is_finite()) {
            return None;
        }
        let all: Vec<f64> = vals.iter().map(|v| v / total * 100.0).collect();
        let own = *all.get(i)?;
        let spare = (100.0 - all.iter().map(|p| p.floor()).sum::<f64>()).round();
        let left = |p: f64| p - p.floor();
        let before = all.iter().enumerate().filter(|(k, p)| left(**p) > left(own) + 1e-9 || (*k < i && (left(**p) - left(own)).abs() <= 1e-9)).count();
        Some((own.floor() + if (before as f64) < spare { 1.0 } else { 0.0 }) / 100.0)
    }
}

/// Most points whose shares are made to add up.
const MAX_SHARES: usize = 1000;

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
    (w + 4.0, f.line() * text.lines().count().max(1) as f32)
}

/// The label's text in lines no wider than Word makes them: a fifth of the chart's width, unless
/// the file gives the label a width of its own or keeps it on one line. In a pie a word too wide
/// for that is broken where the line is full.
fn in_lines(text: &str, look: &LabelLook, face: &Face, page: f32, pie: bool) -> String {
    if look.one_line == Some(true) {
        return text.to_string();
    }
    let f = look.text.on(face);
    let most = (page * look.wide.unwrap_or(WIDEST) - 2.0 * INSET).max(f.w("00"));
    let mut lines = Vec::new();
    for line in text.lines() {
        if f.w(line) <= most {
            lines.push(line.to_string());
            continue;
        }
        let mut cur = String::new();
        for word in line.split_whitespace() {
            let joined = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if f.w(&joined) <= most {
                cur = joined;
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            for c in word.chars() {
                if pie && !cur.is_empty() && f.w(&format!("{cur}{c}")) > most {
                    lines.push(std::mem::take(&mut cur));
                }
                cur.push(c);
            }
        }
        lines.push(cur);
    }
    lines.join("\n")
}

/// Moves the labels a pie's slices have no room for (`LabelPos::BestFit`) where one would cover
/// another or leave the chart: to the nearest place, in `area` where it can, clear of the labels and of the pie (`covered`
/// says so of a point), on the side its slice is on and where the line from the slice crosses
/// nothing (`from`: below 0 left, above 0 right, and where the line starts). Labels the file places stay.
pub(super) fn spread(labels: &mut [DataLabel], face: &Face, page: (f32, f32), area: Rect, from: &[(f32, (f32, f32))], covered: impl Fn(f32, f32) -> bool) {
    const MOST: usize = 100;
    let mut taken: Vec<Rect> = labels.iter().filter(|l| l.pos != LabelPos::BestFit).take(MOST).map(|l| label_rect(l, face, false, page).0).collect();
    let mut steps: Vec<(f32, f32)> = (-12..=12i8).flat_map(|i| (-24..=24i8).map(move |j| (f32::from(i) / 4.0, f32::from(j) / 4.0))).collect();
    for (l, (side, rim)) in labels.iter_mut().zip(from).filter(|(l, _)| l.pos == LabelPos::BestFit).take(MOST) {
        let (w, h) = label_size(&l.text, &l.look, face);
        let at = |(i, j): (f32, f32)| Rect { x: l.x - w / 2.0 + i * w, y: l.y - h / 2.0 + j * h, w, h };
        let far = |(i, j): &(f32, f32)| (i * w).hypot(j * h);
        steps.sort_by(|a, b| far(a).total_cmp(&far(b)));
        // Labels touch by a hair without covering a letter.
        let hits = |r: &Rect| taken.iter().any(|t| r.x < t.right() - 2.0 && t.x < r.right() - 2.0 && r.y < t.bottom() - 1.0 && t.y < r.bottom() - 1.0);
        let on_pie = |r: &Rect| (0..=8u8).any(|i| (0..=4u8).any(|j| covered(r.x + 2.0 + (r.w - 4.0) * f32::from(i) / 8.0, r.y + 2.0 + (r.h - 4.0) * f32::from(j) / 4.0)));
        // Clear of the title and the legend where there is room, else anywhere on the chart.
        let all = Rect { x: 0.0, y: 0.0, w: page.0, h: page.1 };
        let inside = |r: &Rect, of: &Rect| r.x >= of.x && r.right() <= of.right() && r.y >= of.y && r.bottom() <= of.bottom();
        let clear = |r: &Rect| {
            if apart(r, *rim) < NEAR {
                return true;
            }
            let to = nearest_side(r, *rim);
            (2..=16u8).map(|k| f32::from(k) / 16.0).all(|t| {
                let (x, y) = (rim.0 + (to.0 - rim.0) * t, rim.1 + (to.1 - rim.1) * t);
                !covered(x, y) && !taken.iter().any(|b| x > b.x && x < b.right() && y > b.y && y < b.bottom())
            })
        };
        let place = |of: Rect, side: f32, line: bool| {
            let fits = |s: &(f32, f32), r: &Rect| !hits(r) && inside(r, &of) && (*s == (0.0, 0.0) || !on_pie(r) && (!line || clear(r)));
            steps.iter().filter(|s| s.0 * side >= 0.0).map(|s| (*s, at(*s))).find(|(s, r)| fits(s, r))
        };
        let free = place(area, *side, true).or_else(|| place(area, 0.0, true)).or_else(|| place(all, *side, true)).or_else(|| place(all, 0.0, false));
        let r = free.map_or_else(|| at((0.0, 0.0)), |f| f.1);
        (l.x, l.y) = (r.x + w / 2.0, r.y + h / 2.0);
        taken.push(r);
    }
}

/// Where a label is drawn, moved by hand or not, and how its lines stand in that.
fn label_rect(l: &DataLabel, face: &Face, beside_right: bool, page: (f32, f32)) -> (Rect, TextAlign) {
    let (w, h) = label_size(&l.text, &l.look, face);
    // Its key is left of it.
    let key = key_room(l, face);
    let centred = |y: f32| (Rect { x: l.x - w / 2.0, y, w, h }, TextAlign::Center);
    let (mut rect, align) = if l.inside && l.off <= 0.0 {
        centred(l.y - h / 2.0)
    } else if l.off > 0.0 || l.pos != LabelPos::Above {
        let o = l.off;
        match l.pos {
            LabelPos::Left => (Rect { x: l.x - o - w, y: l.y - h / 2.0, w, h }, TextAlign::Right),
            LabelPos::Below => centred(l.y + o),
            LabelPos::Center | LabelPos::BestFit => centred(l.y - h / 2.0),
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
    rect.x = rect.x.min(page.0 - rect.w).max(key);
    rect.y = rect.y.min(page.1 - rect.h).max(0.0);
    // The lines of a wrapped label are centred on each other, as Word has them.
    (rect, if l.text.contains('\n') { TextAlign::Center } else { align })
}

/// Data labels over the drawn chart. Beside labels sit above their point, or right of it for
/// horizontal bars (`beside_right`). `page` is the chart's size, which labels moved by hand are
/// moved by shares of.
pub(super) fn draw_data_labels(out: &mut Vec<GraphicItem>, labels: &[DataLabel], face: &Face, beside_right: bool, page: (f32, f32)) {
    for l in labels {
        let own = Face { color: if l.inside { Rgb::WHITE } else { face.color }, ..face.clone() };
        let f = l.look.text.on(&own);
        let lh = f.line();
        let (rect, align) = label_rect(l, &own, beside_right, page);
        // Its box has room round the words.
        let words = rect.w - 4.0;
        let from = match align {
            TextAlign::Left => rect.x,
            TextAlign::Center => rect.x + 2.0,
            TextAlign::Right => rect.right() - words,
        };
        let around = Rect { x: from - BOX, y: rect.y - BOX / 2.0, w: words + 2.0 * BOX, h: rect.h + BOX };
        if l.look.lead == Some(true) && l.look.moved.is_some() {
            if let Some((ink, segs)) = line_to_box(l, (l.x, l.y), &rect, &own) {
                ink.draw(out, segs);
            }
        }
        if l.look.fill.is_some() || l.look.paint.is_some() {
            let segs = rect_segs(around.x, around.y, around.right(), around.bottom());
            fill_with(out, segs, l.look.fill.unwrap_or(Rgb::WHITE), l.look.paint.as_ref(), labels.len());
        }
        if let Some(ink) = &l.look.line {
            ink.draw(out, rect_segs(around.x, around.y, around.right(), around.bottom()));
        }
        if let Some(key) = &l.look.key {
            let wide = key.wide(f.size);
            let boxed = l.look.fill.is_some() || l.look.paint.is_some() || l.look.line.is_some();
            let end = if boxed { around.x } else { from };
            swatch(out, end - KEY_GAP - wide, rect.y, lh, wide, key);
        }
        for (k, line) in l.text.lines().enumerate() {
            f.put(out, Rect { y: rect.y + k as f32 * lh, h: lh, ..rect }, line, align, 0.0);
        }
    }
}

/// The line from a slice's edge at (`x`, `y`) to its label, when the label is away from it and not
/// over the pie (`over` says so of a point).
pub(super) fn leader(l: &DataLabel, (x, y): (f32, f32), face: &Face, page: (f32, f32), over: impl Fn(f32, f32) -> bool) -> Option<(Ink, Vec<PathSeg>)> {
    let (r, _) = label_rect(l, face, false, page);
    if over(r.x + r.w / 2.0, r.y + r.h / 2.0) { None } else { line_to_box(l, (x, y), &r, face) }
}

/// The line from (`x`, `y`) to the middle of the nearest side of the label's box `r`; it ends level where that
/// is the left or the right one, as Word has it. A label that stands at the point needs none.
fn line_to_box(l: &DataLabel, (x, y): (f32, f32), r: &Rect, face: &Face) -> Option<(Ink, Vec<PathSeg>)> {
    /// How long the level end is, points.
    const LEVEL: f32 = 4.5;
    if apart(r, (x, y)) < NEAR {
        return None;
    }
    // Round the words, and the key left of them.
    let (pad, key) = (BOX - 2.0, key_room(l, face));
    let r = Rect { x: r.x - pad - key, y: r.y - BOX / 2.0, w: r.w + 2.0 * pad + key, h: r.h + BOX };
    let to = nearest_side(&r, (x, y));
    let out = if to.0 <= r.x { -LEVEL } else if to.0 >= r.right() { LEVEL } else { 0.0 };
    let mut segs = seg(x, y, to.0 + out, to.1);
    if out != 0.0 {
        segs.push(PathSeg::Line(to.0, to.1));
    }
    Some((lead_ink(l), segs))
}

/// The room the key of a label takes left of it.
fn key_room(l: &DataLabel, face: &Face) -> f32 {
    l.look.key.as_ref().map_or(0.0, |k| k.wide(l.look.text.on(face).size) + KEY_GAP)
}

/// How far a point is from `r`.
fn apart(r: &Rect, (x, y): (f32, f32)) -> f32 {
    (r.x - x).max(x - r.right()).max(0.0).hypot((r.y - y).max(y - r.bottom()).max(0.0))
}

/// The middle of the side of `r` that is nearest to a point.
fn nearest_side(r: &Rect, (x, y): (f32, f32)) -> (f32, f32) {
    let (mx, my) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let far = |p: &(f32, f32)| (p.0 - x).hypot(p.1 - y);
    [(mx, r.y), (mx, r.bottom()), (r.x, my), (r.right(), my)].into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or((mx, my))
}

/// The line to a moved label: as the file has it, or a thin grey one.
fn lead_ink(l: &DataLabel) -> Ink {
    l.look.lead_ink.clone().unwrap_or_else(|| Ink::new(AXIS, 0.75))
}
