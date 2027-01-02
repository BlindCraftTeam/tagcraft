use super::film;
use super::ink::{Face, Ink, Paint, fill_with};
use super::model::{MarkFmt, Pos, Symbol};
use super::more::Place;
use super::{CHAR_W, El, GraphicItem, LEGEND_SHARE, LINE, MAX_LEGEND_ROWS, PAD, PathSeg, Rgb, ShapeKind, TEXT, TextAlign, fill_colour};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

impl Rect {
    pub(super) fn right(self) -> f32 {
        self.x + self.w
    }
    pub(super) fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub(super) fn arr(self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h]
    }
}

/// Estimated text width, points: text is placed before it's shaped, at [`CHAR_W`] a character.
pub(in super::super) fn text_w(s: &str, size: f32) -> f32 {
    s.chars().count() as f32 * size * CHAR_W
}

/// `s`, cut short with an ellipsis to fit `width` points in `face` (by the [`text_w`] estimate
/// where the font can't be measured).
pub(super) fn clip_text(s: &str, width: f32, face: &Face) -> String {
    // TagCraft: as wide as it is in its font.
    if film::rolling() {
        if face.w(s) <= width {
            return s.to_string();
        }
        let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        let short = |n: usize| format!("{}…", s[..ends[n]].trim_end());
        // The longest beginning that fits.
        let fits = ends.partition_point(|end| face.w(&format!("{}…", &s[..*end])) <= width);
        return short(fits.saturating_sub(1));
    }
    let fit = (width / (face.size * CHAR_W)).floor().max(0.0) as usize;
    if s.chars().count() <= fit {
        return s.to_string();
    }
    let mut out: String = s.chars().take(fit.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub(super) fn widest(items: &[String], face: &Face) -> f32 {
    items.iter().map(|s| face.w(s)).fold(0.0, f32::max)
}

/// Text in `rect`; `angle` degrees clockwise turns it about the rect's centre (axis titles).
pub(super) fn text(out: &mut Vec<GraphicItem>, rect: Rect, s: &str, size: f32, align: TextAlign, bold: bool) {
    text_angle(out, rect, s, size, align, bold, 0.0);
}

pub(super) fn text_angle(out: &mut Vec<GraphicItem>, rect: Rect, s: &str, size: f32, align: TextAlign, bold: bool, angle: f32) {
    out.push(GraphicItem::Text { rect: rect.arr(), text: s.to_string(), size, color: TEXT, bold, align, font: None, angle });
}

pub(super) fn fill(out: &mut Vec<GraphicItem>, segs: Vec<PathSeg>, color: Rgb) {
    if !segs.is_empty() && !film::fill(out, &segs, color, 1.0) {
        out.push(GraphicItem::Path { segs, fill: Some(color), stroke: None, stroke_width: 0.0 });
    }
}

pub(super) fn stroke(out: &mut Vec<GraphicItem>, segs: Vec<PathSeg>, color: Rgb, width: f32) {
    if !segs.is_empty() && !film::stroke(out, &segs, color, 1.0, width) {
        out.push(GraphicItem::Path { segs, fill: None, stroke: Some(color), stroke_width: width });
    }
}

/// A line through `pts` drawn one segment at a time, each in the colour of the point it ends at
/// (`line(i)` for the segment into point `i`), as Word draws a series that varies colours by
/// point. A missing point breaks the line. `close` adds the segment from the last point back to
/// the first, in the first point's colour (radar). Word draws that one first, so with two points
/// it lies under the segment from the first point to the second.
pub(super) fn point_segments(out: &mut Vec<GraphicItem>, pts: &[Option<(f32, f32)>], close: bool, line: impl Fn(usize) -> Ink) {
    let n = pts.len();
    let mut segment = |from: usize, to: usize| {
        if let (Some(Some((x0, y0))), Some(Some((x1, y1)))) = (pts.get(from), pts.get(to)) {
            line(to).draw(out, vec![PathSeg::Move(*x0, *y0), PathSeg::Line(*x1, *y1)]);
        }
    };
    if close && n >= 2 {
        segment(n - 1, 0);
    }
    for k in 1..n {
        segment(k - 1, k);
    }
}

/// TagCraft: what the file puts behind a title.
#[derive(Clone, Debug)]
pub(super) struct Ground {
    fill: Option<Rgb>,
    paint: Option<Paint>,
    line: Option<Ink>,
}

impl Ground {
    /// `None` when `sp` gives neither a fill nor an outline.
    pub(super) fn of(sp: Option<&El>, theme: &[Rgb]) -> Option<Ground> {
        let g = Ground { fill: sp.and_then(|p| fill_colour(p, theme)), paint: Paint::of(sp, theme), line: Ink::given(sp, theme) };
        (g.fill.is_some() || g.paint.is_some() || g.line.is_some()).then_some(g)
    }

    /// What stands behind a legend of this look.
    pub(super) fn like(look: &LegendLook) -> Ground {
        Ground { fill: look.fill, paint: look.paint.clone(), line: look.line.clone() }
    }

    pub(super) fn draw(&self, out: &mut Vec<GraphicItem>, r: Rect) {
        let segs = rect_segs(r.x, r.y, r.right(), r.bottom());
        if self.fill.is_some() || self.paint.is_some() {
            fill_with(out, segs.clone(), self.fill.unwrap_or(Rgb::WHITE), self.paint.as_ref(), 1);
        }
        if let Some(ink) = &self.line {
            ink.draw(out, segs);
        }
    }
}

/// Draws `key` with its left at `x`, in the middle of a line `lh` high from `y`, `wide` points of
/// room for it.
pub(super) fn swatch(out: &mut Vec<GraphicItem>, x: f32, y: f32, lh: f32, wide: f32, key: &Key) {
    let mid = y + lh / 2.0;
    let line = key.line.as_ref().filter(|_| film::rolling());
    if let Some(ink) = line {
        ink.draw(out, seg(x, mid, x + wide, mid));
    }
    if let Some((symbol, size, color, look)) = key.mark.as_ref().filter(|_| film::rolling()) {
        super::plot::key_mark(out, *symbol, (x + wide / 2.0, mid), size.min(lh).min(9.0) / 2.0, *color, look);
        return;
    }
    if line.is_some() {
        return;
    }
    // As large as its letters, whose line is `lh` high, make it.
    let side = lh / LINE * SWATCH;
    let (x, y) = (x + (wide - side) / 2.0, mid - side / 2.0);
    let square = rect_segs(x, y, x + side, y + side);
    if key.paint.is_some() {
        fill_with(out, square.clone(), key.color, key.paint.as_ref(), 1);
    } else {
        out.push(GraphicItem::Shape {
            rect: [x, y, side, side],
            kind: ShapeKind::Rectangle,
            fill: Some(key.color),
            stroke: None,
            stroke_width: 0.0,
            alpha: 1.0,
        });
    }
    if let Some(ink) = &key.edge {
        Ink { w: ink.w.min(1.0), ..ink.clone() }.draw(out, square);
    }
}

/// How far a line of text `w` wide and `lh` high reaches across and down when it is turned.
pub(super) fn turned_size(turn: f32, w: f32, lh: f32) -> (f32, f32) {
    let (sin, cos) = turn.to_radians().sin_cos();
    (cos.abs() * w + sin.abs() * lh, sin.abs() * w + cos.abs() * lh)
}

/// TagCraft: how category names under a level axis are turned where the file leaves that to the
/// program: not at all when each fits its band in three lines, else by 45 degrees, or upright when
/// the bands are too narrow for that.
pub(super) fn turn_to_fit(names: &[String], band: f32, face: &Face) -> Option<f32> {
    let fits = |s: &String| {
        let lines = wrap_all(s, band, face);
        lines.len() <= 3 && lines.iter().all(|l| face.w(l) <= band)
    };
    (!names.iter().all(fits)).then(|| slant(band, face))
}

/// 45 degrees when lines of text so turned stand clear of each other `band` apart, 90 when only
/// that does; when neither does and some are left out, 45 again.
pub(super) fn slant(band: f32, face: &Face) -> f32 {
    if (apart_turned(-90.0, face)..apart_turned(-45.0, face)).contains(&band) { -90.0 } else { -45.0 }
}

/// How far apart lines of text turned by `turn` stand at least along a level axis: Word leaves a
/// little between them.
pub(super) fn apart_turned(turn: f32, face: &Face) -> f32 {
    face.line() * 1.08 / turn.to_radians().sin().abs().max(0.2)
}

/// Puts `s`, turned, beside an upright axis at `x` (`far`: right of it) with the end nearest the
/// axis at `y`, or the middle there when it is turned about a quarter.
pub(super) fn beside(out: &mut Vec<GraphicItem>, face: &Face, s: &str, turn: f32, (x, y): (f32, f32), far: bool) {
    let (w, lh) = (face.w(s) + 2.0, face.line());
    let half = turned_size(turn, w, lh).0 / 2.0;
    let shift = if turn.abs() > 80.0 { 0.0 } else { turn.to_radians().sin() * w / 2.0 };
    let (cx, cy) = if far { (x + half, y + shift) } else { (x - half, y - shift) };
    face.put(out, Rect { x: cx - w / 2.0, y: cy - lh / 2.0, w, h: lh }, s, TextAlign::Center, turn);
}

/// Puts `s`, turned, under a level axis at `y` (`far`: over it), its end nearest the axis at `x`.
pub(super) fn beneath(out: &mut Vec<GraphicItem>, face: &Face, s: &str, turn: f32, (x, y): (f32, f32), far: bool) {
    let (w, lh) = (face.w(s) + 4.0, face.line());
    let (sin, cos) = turn.to_radians().sin_cos();
    let deep = sin.abs() * w / 2.0 + cos * lh / 2.0;
    // The end of the text nearest the axis is at its tick.
    let steep = turn.abs() > 80.0;
    let shift = if steep { 0.0 } else { cos * w / 2.0 * if (turn > 0.0) != far { 1.0 } else { -1.0 } };
    let y = if far { y - deep } else { y + deep };
    face.put(out, Rect { x: x + shift - w / 2.0, y: y - lh / 2.0, w, h: lh }, s, TextAlign::Center, turn);
}

pub(super) fn seg(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<PathSeg> {
    vec![PathSeg::Move(x0, y0), PathSeg::Line(x1, y1)]
}

pub(super) fn rect_segs(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<PathSeg> {
    vec![PathSeg::Move(x0, y0), PathSeg::Line(x1, y0), PathSeg::Line(x1, y1), PathSeg::Line(x0, y1), PathSeg::Close]
}

/// Polyline pieces: a gap (`None`) starts a new sub-path.
pub(super) fn runs(pts: impl Iterator<Item = Option<(f32, f32)>>) -> Vec<PathSeg> {
    let mut segs = Vec::new();
    let mut open = false;
    for p in pts {
        match p {
            Some((x, y)) => {
                segs.push(if open { PathSeg::Line(x, y) } else { PathSeg::Move(x, y) });
                open = true;
            }
            None => open = false,
        }
    }
    segs
}

/// Words of `s` in lines of at most `width` points (a word wider than that keeps its own line).
pub(super) fn wrap(s: &str, width: f32, face: &Face) -> Vec<String> {
    let mut lines = wrap_all(s, width, face);
    // TagCraft: a sign that words are left out.
    if lines.len() > 3 {
        lines.truncate(3);
        lines.iter_mut().skip(2).for_each(|l| l.push('…'));
    }
    lines
}

/// TagCraft: `s` in as many lines as it needs.
pub(super) fn wrap_all(s: &str, width: f32, face: &Face) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let joined = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if cur.is_empty() || face.w(&joined) <= width {
            cur = joined;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// How large the square of a legend entry is, for its letters, and the space between it and them, points.
const SWATCH: f32 = 0.55;
pub(super) const KEY_GAP: f32 = 2.3;

/// Space between legend entries in a row, points.
const SEP: f32 = 10.5;

/// TagCraft: as Word leaves it between a legend and the plot: beside it, and between two entries of a
/// column for the height of a line.
const BESIDE: f32 = 15.7;
const BETWEEN: f32 = 0.47;

/// TagCraft: how long the key of a line is, points.
const LINE_KEY: f32 = 19.2;

/// TagCraft: the key of a legend entry: a square, or the line and the marker of a series that has
/// them.
#[derive(Clone, Debug)]
pub(super) struct Key {
    pub(super) color: Rgb,
    pub(super) paint: Option<Paint>,
    /// The outline of the square.
    pub(super) edge: Option<Ink>,
    pub(super) line: Option<Ink>,
    /// A marker: its shape, size and colour, and what more it has.
    pub(super) mark: Option<(Symbol, f32, Rgb, MarkFmt)>,
    /// Letters of the entry's own.
    pub(super) text: Option<Face>,
}

impl From<Rgb> for Key {
    fn from(color: Rgb) -> Key {
        Key { color, paint: None, edge: None, line: None, mark: None, text: None }
    }
}

impl From<Ink> for Key {
    fn from(ink: Ink) -> Key {
        Key { line: Some(ink.clone()), ..Key::from(ink.color) }
    }
}

impl Key {
    /// How wide it is beside letters `size` points large.
    pub(super) fn wide(&self, size: f32) -> f32 {
        if (self.line.is_some() || self.mark.is_some()) && film::rolling() { LINE_KEY } else { size * SWATCH }
    }

    /// The letters of its entry in a legend with these.
    fn face<'a>(&'a self, usual: &'a Face) -> &'a Face {
        self.text.as_ref().unwrap_or(usual)
    }
}

/// How wide the widest key of `entries` is.
fn keys(entries: &[Entry], size: f32) -> f32 {
    entries.iter().map(|e| e.1.wide(size)).fold(size * SWATCH, f32::max)
}

/// A legend entry: its text and its key.
pub(super) type Entry = (String, Key);

/// TagCraft: how the file wants the legend.
pub(super) struct LegendLook {
    pub(super) face: Face,
    /// Over the plot, which keeps its room.
    pub(super) over: bool,
    /// In the top right corner.
    pub(super) corner: bool,
    /// Where it stands along its side: 0 at the start, 1 at the end.
    pub(super) lean: f32,
    /// Entries left out, by their number.
    pub(super) gone: Vec<usize>,
    /// The letters of entries that have their own.
    pub(super) own: Vec<(usize, Face)>,
    pub(super) fill: Option<Rgb>,
    pub(super) paint: Option<Paint>,
    pub(super) line: Option<Ink>,
    pub(super) place: Option<Place>,
}

impl LegendLook {
    pub(super) fn plain(face: Face) -> LegendLook {
        LegendLook { face, over: false, corner: false, lean: 0.5, gone: Vec::new(), own: Vec::new(), fill: None, paint: None, line: None, place: None }
    }

    /// The box behind the entries, when the file gives it a look.
    fn ground(&self, out: &mut Vec<GraphicItem>, r: Rect) {
        let segs = rect_segs(r.x - 2.0, r.y, r.right() + 2.0, r.bottom());
        if self.fill.is_some() || self.paint.is_some() {
            fill_with(out, segs.clone(), self.fill.unwrap_or(Rgb::WHITE), self.paint.as_ref(), 1);
        }
        if let Some(ink) = &self.line {
            ink.draw(out, segs);
        }
    }
}

/// Legend in the given side of `area`, or in the rectangle `at` the file puts it; returns the area left for the plot.
pub(super) fn legend(out: &mut Vec<GraphicItem>, entries: &[Entry], pos: Pos, area: Rect, look: &LegendLook, at: Option<Rect>) -> Rect {
    if entries.is_empty() {
        return area;
    }
    let whole = entries;
    // Entry texts are cut to a share of the chart, so a long name can't push the legend out.
    let entries: Vec<Entry> = entries.iter().map(|(s, c)| (clip_text(s, area.w * LEGEND_SHARE, c.face(&look.face)), c.clone())).collect();
    let beside = |out: &mut Vec<GraphicItem>| match pos {
        Pos::Right | Pos::Left => side_legend(out, whole, pos == Pos::Left, area, look),
        Pos::Top | Pos::Bottom => row_legend(out, &entries, pos == Pos::Top, area, look),
    };
    if let Some(r) = at {
        // Rows as wide as the file's rectangle, or all in one column when it is taller than wide.
        let side = matches!(pos, Pos::Right | Pos::Left);
        let r = Rect { w: if r.w > 1.0 { r.w } else { area.w }, h: if r.h > 1.0 { r.h } else { area.h }, ..r };
        let inside = LegendLook { face: look.face.clone(), corner: true, ..LegendLook::plain(look.face.clone()) };
        look.ground(out, r);
        // TagCraft: a column at the side made so wide that all fit in a row is one.
        let one_row = legend_rows(&entries, r.w, &look.face, keys(&entries, look.face.size), 1).iter().map(Vec::len).sum::<usize>() == entries.len();
        let long = side && whole.iter().any(|(s, c)| c.wide(look.face.size) + KEY_GAP + c.face(&look.face).w(s) > r.w * 1.1);
        if long || side && !(one_row && entries.len() > 1) && r.h >= look.face.line() * entries.len() as f32 * 0.8 {
            side_legend(out, whole, true, r, &inside);
        } else {
            row_legend(out, &entries, true, r, &inside);
        }
        // The plot still makes room on that side, as far as the legend reaches.
        // TagCraft: a legend moved across the chart leaves the plot the room it had, and so does one drawn
        // tall at the top or foot, or wide at a side: it stands over a corner of the plot.
        let turned = if side { r.w > area.w * 0.5 } else { r.h > area.h * 0.25 && r.w < area.w * 0.5 };
        if turned && r.w < area.w * 0.95 {
            return beside(&mut Vec::new());
        }
        let left = match pos {
            Pos::Right => Rect { w: (r.x - PAD - area.x).clamp(1.0, area.w), ..area },
            Pos::Bottom => Rect { h: (r.y - PAD - area.y).clamp(1.0, area.h), ..area },
            Pos::Left => {
                let x = (r.right() + PAD).clamp(area.x, area.right() - 1.0);
                Rect { x, w: area.right() - x, ..area }
            }
            Pos::Top => {
                let y = (r.bottom() + PAD).clamp(area.y, area.bottom() - 1.0);
                Rect { y, h: area.bottom() - y, ..area }
            }
        };
        return if left.w * left.h < area.w * area.h * 0.4 { beside(&mut Vec::new()) } else { left };
    }
    beside(out)
}

/// A legend in a column at the left or right of `area`, keeping only the entries that fit above
/// its bottom; returns the area left for the plot. Beside the plot a name goes on in more lines
/// where it is wider than a third of the chart.
fn side_legend(out: &mut Vec<GraphicItem>, entries: &[Entry], left: bool, area: Rect, look: &LegendLook) -> Rect {
    let (lh, key) = (look.face.line(), keys(entries, look.face.size));
    // One the file gives it has a little room at its sides.
    let inset = if look.corner { 3.3 } else { 0.0 };
    let most = (if look.corner { area.w - inset - 1.0 } else { area.w * LEGEND_SHARE } - key - KEY_GAP).max(1.0);
    let room = ((area.h / lh + if look.corner { 0.3 } else { 0.01 }).floor() as usize).max(1);
    let mut names: Vec<(Vec<String>, &Key)> = Vec::new();
    for (s, c) in entries.iter().take(room) {
        let face = c.face(&look.face);
        // A word a little too long is not cut in a rectangle the file made for it.
        names.push((if look.corner && face.w(s) <= most + 1.0 { vec![s.clone()] } else { wrap_all(s, most, face) }, c));
    }
    // The longest name gives up lines until all fit.
    while names.iter().map(|n| n.0.len()).sum::<usize>() > room {
        let Some(longest) = names.iter_mut().map(|n| &mut n.0).max_by_key(|n| n.len()).filter(|n| n.len() > 1) else { break };
        let rest = longest.pop().unwrap_or_default();
        if let Some(last) = longest.last_mut() {
            *last = format!("{last} {rest}");
        }
    }
    for (name, c) in &mut names {
        name.iter_mut().for_each(|l| *l = clip_text(l, most * 1.02, c.face(&look.face)));
    }
    let lines: usize = names.iter().map(|n| n.0.len()).sum();
    if names.is_empty() {
        return area;
    }
    let tw = names.iter().flat_map(|(l, c)| l.iter().map(|s| c.face(&look.face).w(s))).fold(0.0, f32::max);
    let block_w = key + KEY_GAP + tw;
    // Every entry has the room of the longest, where there is enough.
    let n = names.len() as f32;
    let tallest = names.iter().map(|e| e.0.len()).max().unwrap_or(1) as f32 * lh;
    let even = tallest * n <= area.h;
    let text_h = if even { tallest * n } else { lh * lines as f32 };
    // In a rectangle of its own they are spread over its height, as Word has them.
    let gap = (area.h - text_h).max(0.0) / n;
    let gap = if look.corner { gap } else { gap.min(lh * BETWEEN) };
    let block_h = text_h + gap * n;
    let x = if left { area.x + inset } else { area.right() - block_w };
    let y0 = area.y + if look.corner { 0.0 } else { ((area.h - block_h) * look.lean).max(0.0) };
    look.ground(out, Rect { x, y: y0, w: block_w, h: block_h });
    let mut top = y0 + gap / 2.0;
    for (name, c) in &names {
        swatch(out, x, top, lh, key, c);
        for (k, line) in name.iter().enumerate() {
            c.face(&look.face).put(out, Rect { x: x + key + KEY_GAP, y: top + k as f32 * lh, w: tw + 2.0, h: lh }, line, TextAlign::Left, 0.0);
        }
        top += gap + if even { tallest } else { name.len() as f32 * lh };
    }
    let used = block_w + BESIDE;
    let mut area = area;
    area.w = (area.w - used).max(1.0);
    if left {
        area.x += used;
    }
    area
}

/// A legend in centred rows the width of `area` above or below it (at most
/// [`MAX_LEGEND_ROWS`], and half its height); returns the area left for the plot.
fn row_legend(out: &mut Vec<GraphicItem>, entries: &[Entry], top: bool, area: Rect, look: &LegendLook) -> Rect {
    let (lh, key) = (look.face.line(), keys(entries, look.face.size));
    // A rectangle of the legend's own is all for its rows.
    let max_rows = if look.corner { (area.h / lh + 0.3).floor() } else { (area.h / 2.0 / lh).floor().min(MAX_LEGEND_ROWS as f32) }.max(1.0) as usize;
    // Word made that rectangle for all the entries: letters a little wider here don't push one out.
    let packed = |more: f32| legend_rows(entries, area.w * more, &look.face, key, max_rows);
    let all = |rows: &Vec<Vec<(String, Key, f32)>>| rows.iter().map(Vec::len).sum::<usize>() == entries.len();
    let wider = [1.1, 1.2, 1.3].into_iter().filter(|_| look.corner).map(packed).find(all);
    let rows = Some(packed(1.0)).filter(all).or(wider).unwrap_or_else(|| packed(1.0));
    // By itself it stands a little in from the edge.
    let off = if look.corner { 0.0 } else { 4.0 };
    let y0 = if top { area.y + off } else { area.bottom() - off - lh * rows.len() as f32 };
    let wide = |row: &[(String, Key, f32)]| row.iter().map(|(_, _, w)| key + KEY_GAP + w).sum::<f32>() + SEP * row.len().saturating_sub(1) as f32;
    let widest = rows.iter().map(|r| wide(r)).fold(0.0, f32::max);
    look.ground(out, Rect { x: area.x + ((area.w - widest) * look.lean).max(0.0), y: y0, w: widest, h: lh * rows.len() as f32 });
    let step = if look.corner { (area.h / rows.len() as f32).max(lh) } else { lh };
    for (r, row) in rows.iter().enumerate() {
        let mut x = area.x + ((area.w - wide(row)) * look.lean).max(0.0);
        let y = y0 + step * r as f32 + (step - lh) / 2.0;
        for (s, c, w) in row {
            swatch(out, x, y, lh, key, c);
            c.face(&look.face).put(out, Rect { x: x + key + KEY_GAP, y, w: w + 2.0, h: lh }, s, TextAlign::Left, 0.0);
            x += key + KEY_GAP + w + SEP;
        }
    }
    let used = lh * rows.len() as f32 + off + if look.corner { PAD } else { look.face.size };
    let mut area = area;
    area.h = (area.h - used).max(1.0);
    if top {
        area.y += used;
    }
    area
}

/// Legend entries (text, key, text width) packed into at most `max_rows` rows of `width`
/// points; the entries past the last row are left out.
fn legend_rows(entries: &[Entry], width: f32, face: &Face, key: f32, max_rows: usize) -> Vec<Vec<(String, Key, f32)>> {
    let mut rows: Vec<Vec<(String, Key, f32)>> = Vec::new();
    let mut row_w = 0.0;
    for (s, c) in entries {
        let w = c.face(face).w(s);
        let entry_w = key + KEY_GAP + w;
        let fits = !rows.is_empty() && row_w + SEP + entry_w <= width;
        if fits {
            row_w += SEP + entry_w;
        } else if rows.len() < max_rows {
            rows.push(Vec::new());
            row_w = entry_w;
        } else {
            break;
        }
        if let Some(row) = rows.last_mut() {
            row.push((s.clone(), c.clone(), w));
        }
    }
    rows
}
