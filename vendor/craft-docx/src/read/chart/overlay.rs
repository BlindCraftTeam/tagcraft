//! TagCraft: the shapes, text boxes and pictures laid over a chart (`c:userShapes`, a part of its
//! own: ECMA-376 Part 1 §21.3). Its elements are in a namespace the reader has no prefix for, so
//! they are known by their local names.

use craft_wordmodel::connector::{ArrowSize, arrow_unit};
use word_shapes::Preset;

#[path = "overlay_table.rs"]
mod table;

use super::ink::{Face, Ink, Paint, TextFmt, fill_with, mix, ring_segs};
use super::{El, GraphicItem, LINE, PathSeg, Rect, Rgb, TextAlign, fill_colour, film, int, measure, slot};
use crate::read::drawing_color::color_alpha;
use crate::read::freeform::cust_geom;
use crate::read::story::auto_number;
use craft_wordmodel::section::NumFormat;

/// Most shapes drawn over one chart, and how deep groups go.
const MAX_SHAPES: usize = 2000;
const MAX_DEEP: usize = 16;
/// Most characters of one shape.
const MAX_LETTERS: usize = 20_000;
/// Size of letters that say none: what Word shows such a box with.
const SIZE: f32 = 11.0;
/// Widths of the theme's three lines, points (as other shapes here take them).
const LINES: [f32; 3] = [0.5, 1.0, 1.5];

/// Where a point goes: x' = `[0]`x + `[2]`y + `[4]`, y' = `[1]`x + `[3]`y + `[5]`.
type Way = [f32; 6];

fn go(m: &Way, (x, y): (f32, f32)) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// First `b`, then `a`.
fn then(a: &Way, b: &Way) -> Way {
    let (x, y, o) = (go(a, (b[0], b[1])), go(a, (b[2], b[3])), go(a, (b[4], b[5])));
    [x.0 - a[4], x.1 - a[5], y.0 - a[4], y.1 - a[5], o.0, o.1]
}

fn back(m: &Way) -> Option<Way> {
    let d = m[0] * m[3] - m[1] * m[2];
    let r = [m[3] / d, -m[1] / d, -m[2] / d, m[0] / d, 0.0, 0.0];
    let o = go(&r, (m[4], m[5]));
    let r = [r[0], r[1], r[2], r[3], -o.0, -o.1];
    r.iter().all(|v| v.is_finite()).then_some(r)
}

fn local<'a>(e: &'a El, name: &str) -> Option<&'a El> {
    e.els().find(|c| c.local() == name)
}

fn number(e: &El, name: &str) -> Option<f32> {
    local(e, name)?.text().trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(-10.0, 10.0))
}

/// How a shape is turned: degrees clockwise, and turned over across and down.
fn spin(x: Option<&El>) -> (f32, bool, bool) {
    let on = |n: &str| x.and_then(|x| x.attr(n)).is_some_and(|v| matches!(v, "1" | "true"));
    (x.and_then(|x| x.attr("rot")).and_then(int).map_or(0.0, |v| v.rem_euclid(21_600_000) as f32 / 60_000.0), on("flipH"), on("flipV"))
}

/// The two measures of `x`'s child `name`, points.
fn pair(x: Option<&El>, name: &str, a: &str, b: &str) -> Option<(f32, f32)> {
    let e = x?.child(name)?;
    let of = |n: &str| e.attr(n).and_then(|v| measure(v, 12_700.0)).filter(|v| v.is_finite());
    Some((of(a)?, of(b)?))
}

struct Draw<'a> {
    theme: &'a [Rgb],
    fills: Vec<El>,
    left: usize,
}

/// Where a member is drawn: how the space it is in, in points of the page from `from`, lies on the
/// page, how many of those points one of its own is, how far it is turned, and the properties of
/// the group it is in. A shape in a group that is stretched is as tall and wide as that makes it,
/// but stays square however it is turned.
#[derive(Clone, Copy)]
struct Within<'a> {
    way: Way,
    from: (f32, f32),
    each: (f32, f32),
    turn: f32,
    group: Option<&'a El>,
    deep: usize,
}

/// Where an anchor's member stands on a chart of `w` by `h` points.
fn place(a: &El, w: f32, h: f32) -> Option<Rect> {
    let end = |name: &str| local(a, name).and_then(|p| Some((number(p, "x")? * w, number(p, "y")? * h)));
    let (x0, y0) = end("from")?;
    let size = |e: &El| Some((e.attr("cx").and_then(|v| measure(v, 12_700.0))?, e.attr("cy").and_then(|v| measure(v, 12_700.0))?));
    let (x1, y1) = end("to").or_else(|| local(a, "ext").and_then(size).map(|(cx, cy)| (x0 + cx, y0 + cy)))?;
    Some(Rect { x: x0.min(x1), y: y0.min(y1), w: (x1 - x0).abs(), h: (y1 - y0).abs() })
}

/// The space an anchor's member is in.
const WHOLE: Within = Within { way: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], from: (0.0, 0.0), each: (1.0, 1.0), turn: 0.0, group: None, deep: 0 };

/// What is drawn of `e`, where it is an `mc:AlternateContent`: what stands in is drawn by what is
/// known here.
fn kept(e: &El) -> Option<&El> {
    e.child("mc:Fallback").filter(|f| f.els().next().is_some()).or_else(|| e.child("mc:Choice"))
}

/// How a member lies on the page: its space from its top left corner, its size, and how far its
/// words are turned.
struct Stand {
    way: Way,
    size: (f32, f32),
    turn: f32,
}

/// Where a member with the `a:xfrm` `x` stands: in the place `at` (an anchor's), or in its own.
/// With it, the space its own members are in.
fn stand<'a>(x: Option<&El>, within: Within<'a>, at: Option<Rect>) -> Option<(Stand, Within<'a>)> {
    let (rot, over, down) = spin(x);
    // The anchor of a shape that is turned about a quarter is as if it lay down.
    let lying = (45.0..135.0).contains(&rot) || (225.0..315.0).contains(&rot);
    let place = at.map(|r| {
        if lying { Rect { x: r.x + (r.w - r.h) / 2.0, y: r.y + (r.h - r.w) / 2.0, w: r.h, h: r.w } } else { r }
    });
    let own = || pair(x, "a:off", "x", "y").zip(pair(x, "a:ext", "cx", "cy")).map(|(o, s)| Rect { x: o.0, y: o.1, w: s.0, h: s.1 });
    let r = place.or_else(own).filter(|r| r.w >= 0.0 && r.h >= 0.0)?;
    let each = within.each;
    let (cx, cy) = ((r.x + r.w / 2.0 - within.from.0) * each.0, (r.y + r.h / 2.0 - within.from.1) * each.1);
    let (w, h) = if lying { (r.w * each.1, r.h * each.0) } else { (r.w * each.0, r.h * each.1) };
    if !(w < 30_000.0 && h < 30_000.0) {
        return None;
    }
    // The space it is in, turned and turned over about its middle; from its top left corner.
    let (sin, cos) = rot.to_radians().sin_cos();
    let (fx, fy) = (if over { -1.0 } else { 1.0 }, if down { -1.0 } else { 1.0 });
    let spun = then(&within.way, &[cos * fx, sin * fx, -sin * fy, cos * fy, cx, cy]);
    let way = then(&spun, &[1.0, 0.0, 0.0, 1.0, -w / 2.0, -h / 2.0]);
    if !way.iter().all(|v| v.is_finite()) {
        return None;
    }
    // What it is in turns the other way round when that is turned over.
    let turned_over = within.way[0] * within.way[3] < within.way[1] * within.way[2];
    let turn = within.turn + if turned_over { -rot } else { rot } + if down { 180.0 } else { 0.0 };
    // Its members' space, laid over its own.
    let from = pair(x, "a:chOff", "x", "y").unwrap_or((r.x, r.y));
    let size = pair(x, "a:chExt", "cx", "cy").filter(|s| s.0 > 0.0 && s.1 > 0.0).unwrap_or((r.w.max(0.01), r.h.max(0.01)));
    let inside = Within { way, from, each: (w / size.0, h / size.1), turn, group: within.group, deep: within.deep + 1 };
    Some((Stand { way, size: (w, h), turn }, inside))
}

/// The charts and diagrams laid over a chart of `w` by `h` points, those in groups too, each with
/// its place (x, y, w, h).
pub(crate) fn frames_over(part: &El, w: f32, h: f32) -> Vec<([f32; 4], &El)> {
    fn look<'a>(out: &mut Vec<([f32; 4], &'a El)>, left: &mut usize, e: &'a El, within: Within, at: Option<Rect>) {
        if *left == 0 || within.deep > MAX_DEEP {
            return;
        }
        *left -= 1;
        match e.local() {
            "AlternateContent" => kept(e).into_iter().flat_map(El::els).for_each(|e| look(out, left, e, within, at)),
            "grpSp" => {
                let Some((_, inside)) = stand(local(e, "grpSpPr").and_then(|p| p.child("a:xfrm")), within, at) else { return };
                e.els().for_each(|m| look(out, left, m, inside, None));
            }
            "graphicFrame" => {
                let Some((s, _)) = stand(local(e, "xfrm"), within, at) else { return };
                // It stays upright however its group is turned.
                let (mid, (w, h)) = (go(&s.way, (s.size.0 / 2.0, s.size.1 / 2.0)), s.size);
                if (1.0..30_000.0).contains(&w) && (1.0..30_000.0).contains(&h) {
                    out.push(([mid.0 - w / 2.0, mid.1 - h / 2.0, w, h], e));
                }
            }
            _ => {}
        }
    }
    let (mut out, mut left) = (Vec::new(), MAX_SHAPES);
    for a in part.els().filter(|a| matches!(a.local(), "relSizeAnchor" | "absSizeAnchor")) {
        let Some(at) = place(a, w, h) else { continue };
        a.els().for_each(|e| look(&mut out, &mut left, e, WHOLE, Some(at)));
    }
    out
}

/// `item`, further along by `dx` and down by `dy`.
pub(crate) fn moved(mut item: GraphicItem, dx: f32, dy: f32) -> GraphicItem {
    match &mut item {
        GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } | GraphicItem::Image { rect, .. } => {
            rect[0] += dx;
            rect[1] += dy;
        }
        GraphicItem::Path { segs, .. } => {
            for s in segs {
                *s = match *s {
                    PathSeg::Move(x, y) => PathSeg::Move(x + dx, y + dy),
                    PathSeg::Line(x, y) => PathSeg::Line(x + dx, y + dy),
                    PathSeg::Cubic(a, b, c, d, x, y) => PathSeg::Cubic(a + dx, b + dy, c + dx, d + dy, x + dx, y + dy),
                    PathSeg::Close => PathSeg::Close,
                };
            }
        }
    }
    item
}

/// Draws what the chart has over it, `w` by `h` points.
pub(super) fn draw(out: &mut Vec<GraphicItem>, theme: &[Rgb], w: f32, h: f32) {
    let Some((part, pictures)) = film::shapes() else { return };
    let mut d = Draw { theme, fills: film::fills(), left: MAX_SHAPES };
    film::with_pictures(pictures, || {
        for a in part.els().filter(|a| matches!(a.local(), "relSizeAnchor" | "absSizeAnchor")) {
            let Some(at) = place(a, w, h) else { continue };
            a.els().for_each(|e| d.member(out, e, WHOLE, Some(at)));
        }
    });
}

impl Draw<'_> {
    /// Draws `e`, in the place `at` (an anchor's), or in its own.
    fn member(&mut self, out: &mut Vec<GraphicItem>, e: &El, within: Within, at: Option<Rect>) {
        if e.name == "mc:AlternateContent" {
            return kept(e).into_iter().flat_map(El::els).for_each(|e| self.member(out, e, within, at));
        }
        let (group, table) = (e.local() == "grpSp", (e.local() == "graphicFrame").then(|| e.find("a:tbl")).flatten());
        if !(group || table.is_some() || matches!(e.local(), "sp" | "cxnSp" | "pic")) || self.left == 0 || within.deep > MAX_DEEP {
            return;
        }
        self.left -= 1;
        let sp = local(e, if group { "grpSpPr" } else { "spPr" });
        let x = if table.is_some() { local(e, "xfrm") } else { sp.and_then(|p| p.child("a:xfrm")) };
        let Some((Stand { way, size: (w, h), turn }, inside)) = stand(x, within, at) else { return };
        if group {
            let filled = sp.filter(|p| p.child("a:grpFill").is_none()).or(within.group);
            return e.els().for_each(|m| self.member(out, m, Within { group: filled, ..inside }, None));
        }
        if let Some(t) = table {
            return self.table(out, t, way, (w, h), turn);
        }
        self.shape(out, e, sp, way, (w, h), within.group);
        if let Some(body) = local(e, "txBody") {
            self.words(out, e, sp, body, go(&way, (w / 2.0, h / 2.0)), (w, h), turn);
        }
    }

    /// The fill and outline of `e`.
    fn shape(&self, out: &mut Vec<GraphicItem>, e: &El, sp: Option<&El>, way: Way, (w, h): (f32, f32), group: Option<&El>) {
        let style = |name: &str| {
            let r = local(e, "style")?.child(name)?;
            Some((r.attr("idx").and_then(int).filter(|i| *i > 0)?, r))
        };
        // Where a line is, the fill of a shape says nothing.
        let own = if e.local() == "pic" { Some(e) } else { sp };
        let own = if sp.is_some_and(|p| p.child("a:grpFill").is_some()) { group } else { own };
        let mut paint = if e.local() == "pic" { local(e, "blipFill").and_then(film::Picture::of).map(|p| Paint::Picture(p.into(), Default::default())) } else { Paint::of(own, self.theme) };
        let mut color = own.and_then(|p| fill_colour(p, self.theme));
        if e.local() == "sp" && !super::more::filled(own) && own.is_some_and(|p| p.child("a:grpFill").is_none()) {
            if let Some((c, clear)) = style("a:fillRef").and_then(|(_, r)| color_alpha(r, self.theme, None)) {
                color = Some(c);
                let strong = style("a:fillRef").and_then(|(i, _)| self.fills.get(usize::try_from(i - 1).ok()?)).and_then(|f| Paint::themed(f, self.theme, c));
                let strong = strong.or((clear > 0.0).then_some(Paint::Clear(c, 1.0 - clear / 100.0)));
                paint = match paint {
                    Some(Paint::Lit(fx, None)) => Some(Paint::Lit(fx, strong.map(Into::into))),
                    _ => strong,
                };
            }
        }
        if color.is_none() && matches!(paint, Some(Paint::Lit(_, None))) {
            paint = None;
        }
        let filled = color.is_some() || paint.is_some();
        let lined = style("a:lnRef").and_then(|(i, r)| Some((color_alpha(r, self.theme, None)?.0, LINES[(i.min(3) - 1) as usize])));
        let ink = match lined {
            Some((c, thick)) => Ink::of(sp, self.theme, c, thick),
            None => Ink::given(sp, self.theme),
        };
        let ink = ink.map(|i| if filled { i } else { i.lit(sp, self.theme) });
        let rings = |list: Vec<Vec<(f32, f32)>>| -> Vec<Vec<(f32, f32)>> { list.into_iter().map(|r| r.into_iter().map(|p| go(&way, p)).collect()).collect() };
        // Each part of the outline: its lines, the shade of its fill, whether it is drawn round.
        let mut parts: Vec<(Vec<Vec<(f32, f32)>>, Option<f32>, bool)> = Vec::new();
        if let Some(f) = sp.and_then(|p| cust_geom(p, w, h)) {
            for p in &f.paths {
                let list = word_shapes::apart(&p.pts).into_iter().map(|part| {
                    let mut l: Vec<(f32, f32)> = part.iter().map(|q| (q[0], q[1])).collect();
                    if p.closed && l.first() != l.last() {
                        l.extend(l.first().copied());
                    }
                    l
                });
                parts.push((rings(list.collect()), p.closed.then_some(0.0), true));
            }
        } else {
            let geom = sp.and_then(|p| p.child("a:prstGeom"));
            let value = |name: &str| {
                let g = geom?.child("a:avLst")?.children("a:gd").find(|g| g.attr("name") == Some(name))?;
                g.attr("fmla")?.trim().strip_prefix("val")?.trim().parse::<i64>().ok()
            };
            let name = geom.and_then(|g| g.attr("prst")).unwrap_or(if e.local() == "cxnSp" { "line" } else { "rect" });
            for f in Preset::named(name, value).faces(w, h) {
                parts.push((rings(word_shapes::stretches(&f.path, &[])), f.fill, f.stroke));
            }
            if parts.is_empty() {
                parts.push((rings(vec![vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h), (0.0, 0.0)]]), Some(0.0), true));
            }
        }
        let upright = way[1].abs() < 1e-4 && way[2].abs() < 1e-4 && way[0] > 0.0 && way[3] > 0.0;
        let there = back(&way);
        for (k, (list, shade, round)) in parts.iter().enumerate() {
            if let (Some(shade), true) = (shade, filled) {
                let segs = path(list);
                let paint = match &paint {
                    // One shadow for the whole shape.
                    Some(Paint::Lit(_, own)) if k > 0 => own.as_deref(),
                    p => p.as_ref(),
                };
                let to = if *shade < 0.0 { Rgb::BLACK } else { Rgb::WHITE };
                match (paint, &there) {
                    (Some(Paint::Picture(p, _)), Some(m)) if !upright => {
                        let find = |x: f32, y: f32| {
                            let q = go(m, (x, y));
                            (q.0 / w.max(1e-3), q.1 / h.max(1e-3))
                        };
                        if !p.turned(out, &segs, &find) {
                            fill_with(out, segs, p.main, None, 1);
                        }
                    }
                    (Some(p), _) => fill_with(out, segs, color.unwrap_or(Rgb::WHITE), Some(p), 1),
                    (None, _) => fill_with(out, segs, mix(color.unwrap_or(Rgb::WHITE), to, shade.abs()), None, 1),
                }
            }
            if let (Some(ink), true) = (&ink, round) {
                ink.draw(out, path(list));
                let ln = sp.and_then(|p| p.child("a:ln"));
                for l in list.iter().filter(|l| l.len() > 1 && l.first() != l.last()) {
                    head(out, ln.and_then(|n| n.child("a:headEnd")), ink, l.iter().copied());
                    head(out, ln.and_then(|n| n.child("a:tailEnd")), ink, l.iter().rev().copied());
                }
            }
        }
    }

    /// The words of a shape `w` by `h` points about `mid`, turned `turn` degrees. Returns how tall a
    /// shape they need.
    #[allow(clippy::too_many_arguments)]
    fn words(&self, out: &mut Vec<GraphicItem>, e: &El, sp: Option<&El>, body: &El, mid: (f32, f32), (w, h): (f32, f32), turn: f32) -> f32 {
        let b = body.child("a:bodyPr");
        let attr = |n: &str| b.and_then(|b| b.attr(n));
        let inset = |n: &str, usual: f32| attr(n).and_then(|v| measure(v, 12_700.0)).filter(|v| v.is_finite()).unwrap_or(usual).clamp(-1000.0, 1000.0);
        let preset = sp.and_then(|p| p.child("a:prstGeom")).and_then(|g| g.attr("prst")).filter(|n| *n != "rect");
        let own = preset.map_or([0.0; 4], |n| Preset::named(n, |_| None).text(w, h));
        // Its room, from its middle.
        let (left, top) = (own[0] + inset("lIns", 7.2) - w / 2.0, own[1] + inset("tIns", 3.6) - h / 2.0);
        let (right, low) = (w / 2.0 - own[2] - inset("rIns", 7.2), h / 2.0 - own[3] - inset("bIns", 3.6));
        // Words that run up or down take the room lying on its side.
        let quarter = match attr("vert") {
            Some("vert" | "eaVert" | "mongolianVert") => 90.0,
            Some("vert270") => -90.0,
            _ => 0.0,
        };
        let (left, top, right, low) = match quarter {
            90.0 => (top, -right, low, -left),
            -90.0 => (-low, left, -top, right),
            _ => (left, top, right, low),
        };
        let turn = turn + quarter + attr("rot").and_then(int).map_or(0.0, |v| v as f32 / 60_000.0 % 360.0);
        let usual = local(e, "style").and_then(|s| s.child("a:fontRef")).and_then(|f| color_alpha(f, self.theme, None)).map_or(slot(self.theme, 0), |c| c.0);
        let scale = b.and_then(|b| b.child("a:normAutofit")).and_then(|f| f.attr("fontScale")).and_then(int).map_or(1.0, |v| (v as f32 / 100_000.0).clamp(0.1, 1.0));
        let base = Face { color: usual, ..Face::new(SIZE) };
        let wraps = attr("wrap") != Some("none");
        // Letters one below the other.
        let piled = attr("vert").filter(|v| v.starts_with("wordArtVert"));
        let wraps = wraps && piled.is_none();
        let (mut lines, mut letters): (Vec<Line>, usize) = (Vec::new(), MAX_LETTERS);
        // The last number at each level, and the kind of list it is of.
        let mut numbers: [Option<(&'static str, NumFormat, u32)>; 9] = Default::default();
        for p in body.children("a:p") {
            let pr = p.child("a:pPr");
            let level = pr.and_then(|p| p.attr("lvl")).and_then(int).unwrap_or(0).clamp(0, 8) + 1;
            let list = body.child("a:lstStyle").and_then(|l| l.child(&format!("a:lvl{level}pPr")));
            let say = |n: &str| pr.and_then(|p| p.attr(n)).or_else(|| list.and_then(|p| p.attr(n)));
            let held = |n: &str| pr.and_then(|p| p.child(n)).or_else(|| list.and_then(|p| p.child(n)));
            let face = TextFmt::of(pr, self.theme).over(&TextFmt::of(list, self.theme)).on(&base);
            let sized = |f: Face| Face { size: f.size * scale, ..f };
            let align = match say("algn") {
                Some("ctr") => TextAlign::Center,
                Some("r") => TextAlign::Right,
                _ => TextAlign::Left,
            };
            let far = |n: &str| say(n).and_then(|v| measure(v, 12_700.0)).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-500.0, 500.0);
            let (margin, first) = (far("marL"), far("indent"));
            // Points before or after, or shares of a line.
            let gap = |n: &str, size: f32| {
                held(n).map_or(0.0, |g| {
                    let pts = g.child("a:spcPts").and_then(|v| v.attr("val")).and_then(int).map(|v| v as f32 / 100.0);
                    let pct = g.child("a:spcPct").and_then(|v| v.attr("val")).and_then(int).map(|v| v as f32 / 100_000.0 * size * LINE);
                    pts.or(pct).unwrap_or(0.0).clamp(0.0, 1000.0)
                })
            };
            let tall = held("a:lnSpc").and_then(|g| g.child("a:spcPct")).and_then(|v| v.attr("val")).and_then(int).map_or(1.0, |v| (v as f32 / 100_000.0).clamp(0.1, 10.0));
            let exact = held("a:lnSpc").and_then(|g| g.child("a:spcPts")).and_then(|v| v.attr("val")).and_then(int).map(|v| (v as f32 / 100.0).clamp(1.0, 1000.0));
            let from = lines.len();
            let new = |indent: f32, size: f32| Line { parts: Vec::new(), w: 0.0, h: size * LINE, over: 0.0, under: 0.0, indent, align };
            let mut line = new(margin + first, face.size * scale);
            let marked = p.els().any(|r| r.name == "a:r");
            let at = level as usize - 1;
            if marked {
                numbers[at + 1..].fill(None);
            }
            let number = held("a:buAutoNum").filter(|_| marked && held("a:buChar").is_none()).map(|b| {
                let (format, text, start) = auto_number(b);
                let n = numbers[at].filter(|(t, f, _)| *t == text && *f == format).map_or(start, |(.., n)| n.saturating_add(1));
                numbers[at] = Some((text, format, n));
                text.replace("%1", &format.format(n))
            });
            if marked && number.is_none() {
                numbers[at] = None;
            }
            let mark = held("a:buChar").and_then(|b| b.attr("char")).filter(|_| marked).map(str::to_string).or(number);
            if let Some(mark) = mark {
                let f = sized(face.clone());
                let wide = f.w(&mark);
                line.parts.push((f, mark, 0.0));
                line.w = wide.max(-first);
            }
            let mut size = None::<f32>;
            for r in p.els() {
                if r.name == "a:br" {
                    let next = new(margin, line.h / LINE);
                    lines.push(std::mem::replace(&mut line, next));
                    continue;
                }
                if !matches!(r.name.as_str(), "a:r" | "a:fld") {
                    continue;
                }
                let own = r.child("a:rPr").map(|_| TextFmt::of(Some(r), self.theme)).unwrap_or_default();
                let f = sized(own.on(&face));
                size = Some(size.unwrap_or(0.0).max(f.size));
                let text: String = r.child("a:t").map(|t| t.text()).unwrap_or_default().chars().take(letters).collect();
                letters -= text.chars().count().min(letters);
                for word in text.split_inclusive(char::is_whitespace) {
                    let tab = word.ends_with('\t');
                    let word = word.trim_end_matches('\t').replace(['\n', '\r'], " ");
                    let wide = f.w(word.trim_end());
                    if wraps && line.w > 0.0 && line.w + wide > right - left - line.indent + 0.01 {
                        let next = new(margin, f.size);
                        lines.push(std::mem::replace(&mut line, next));
                    }
                    let whole = f.w(&word);
                    match line.parts.last_mut() {
                        Some((last, s, at)) if *last == f => {
                            s.push_str(&word);
                            line.w = *at + f.w(s);
                        }
                        _ => {
                            line.parts.push((f.clone(), word, line.w));
                            line.w += whole;
                        }
                    }
                    line.h = line.h.max(f.size * LINE);
                    if tab {
                        let now = line.indent + line.w;
                        let stops = held("a:tabLst").into_iter().flat_map(|l| l.children("a:tab")).filter_map(|t| measure(t.attr("pos")?, 12_700.0));
                        let every = say("defTabSz").and_then(|v| measure(v, 12_700.0)).filter(|v| *v >= 1.0).unwrap_or(72.0);
                        let next = stops.filter(|s| *s > now + 0.5).fold(f32::INFINITY, f32::min);
                        let next = if next.is_finite() { next } else { ((now + 0.5) / every).floor() * every + every };
                        line.w = (next - line.indent).min(4000.0);
                        line.parts.push((f.clone(), String::new(), line.w));
                    }
                }
            }
            lines.push(line);
            let size = size.unwrap_or(face.size * scale);
            let n = lines.len();
            for l in &mut lines[from..] {
                l.h = exact.unwrap_or(l.h * tall);
            }
            lines[from].over = if from > 0 { gap("a:spcBef", size) } else { 0.0 };
            lines[n - 1].under = gap("a:spcAft", size);
        }
        if lines.iter().all(|l| l.parts.is_empty()) {
            return 0.0;
        }
        if let Some(way) = piled {
            pile(out, &lines, way.ends_with("Rtl"), (left, top, right, low), mid, turn);
            return 0.0;
        }
        let (tall, room) = (lines.iter().map(|l| l.over + l.h + l.under).sum::<f32>(), low - top);
        // Words that don't fit start where the box does, unless they are in its middle.
        let mut y = match attr("anchor") {
            Some("ctr") => top + (room - tall) / 2.0,
            Some("b") => low - tall,
            _ => top,
        };
        // Words kept on one line stand about the middle when the shape says so.
        let centred = attr("anchorCtr").is_some_and(|v| matches!(v, "1" | "true"));
        let widest = lines.iter().map(|l| l.w + l.indent).fold(0.0, f32::max);
        let (left, right) = if centred { ((left + right - widest) / 2.0, (left + right + widest) / 2.0) } else { (left, right) };
        let (sin, cos) = turn.to_radians().sin_cos();
        for l in &lines {
            y += l.over;
            let end = l.parts.last().map_or(0.0, |(f, s, at)| at + f.w(s.trim_end()));
            let mut x = match l.align {
                TextAlign::Left => left + l.indent,
                TextAlign::Center => (left + l.indent + right - end) / 2.0,
                TextAlign::Right => right - end,
            };
            let from = x;
            let big = l.parts.iter().map(|p| p.0.size).fold(0.0, f32::max);
            for (f, s, at) in &l.parts {
                x = from + at;
                let wide = f.w(s);
                // Letters of all sizes on one line stand on the same ground.
                let (mx, my) = (x + wide / 2.0, y + l.h - big * LINE / 2.0 + (big - f.size) * 0.35);
                let (px, py) = (mid.0 + mx * cos - my * sin, mid.1 + mx * sin + my * cos);
                if !s.trim().is_empty() && px.is_finite() && py.is_finite() {
                    let r = Rect { x: px - wide / 2.0, y: py - f.line() / 2.0, w: wide, h: f.line() };
                    f.put(out, r, s, TextAlign::Left, turn);
                }
            }
            y += l.h + l.under;
        }
        // Words lying on their side make nothing taller.
        if quarter == 0.0 { h - room + tall } else { 0.0 }
    }
}

/// Draws `lines` as columns of upright letters, the first at the left, or at the right (`rtl`), in the
/// room (left, top, right, bottom) about `mid`, turned `turn` degrees.
fn pile(out: &mut Vec<GraphicItem>, lines: &[Line], rtl: bool, (left, top, right, low): (f32, f32, f32, f32), mid: (f32, f32), turn: f32) {
    let (sin, cos) = turn.to_radians().sin_cos();
    let mut x = if rtl { right } else { left };
    let step = if rtl { -1.0 } else { 1.0 };
    for l in lines {
        let mut y = top;
        for (f, s, _) in &l.parts {
            for c in s.chars() {
                if y > top && y + f.line() > low + 0.01 {
                    (x, y) = (x + step * l.h, top);
                }
                let (mx, my) = (x + step * l.h / 2.0, y + f.line() / 2.0);
                let (px, py) = (mid.0 + mx * cos - my * sin, mid.1 + mx * sin + my * cos);
                if !c.is_whitespace() && px.is_finite() && py.is_finite() {
                    let r = Rect { x: px - f.size, y: py - f.line() / 2.0, w: f.size * 2.0, h: f.line() };
                    f.put(out, r, &c.to_string(), TextAlign::Center, turn);
                }
                y += f.line();
            }
        }
        x += step * l.h;
    }
}

/// A line of a shape's words: each stretch of one look with where it starts, and how it stands.
struct Line {
    parts: Vec<(Face, String, f32)>,
    w: f32,
    h: f32,
    /// Room over and under it.
    over: f32,
    under: f32,
    indent: f32,
    align: TextAlign,
}

fn path(rings: &[Vec<(f32, f32)>]) -> Vec<PathSeg> {
    let mut segs = Vec::new();
    for r in rings {
        let closed = r.len() > 2 && r.first() == r.last();
        let pts = if closed { &r[..r.len() - 1] } else { &r[..] };
        segs.extend(pts.iter().enumerate().map(|(k, p)| if k == 0 { PathSeg::Move(p.0, p.1) } else { PathSeg::Line(p.0, p.1) }));
        if closed {
            segs.push(PathSeg::Close);
        }
    }
    segs
}

/// The arrowhead `e` at the start of the line `pts`.
fn head(out: &mut Vec<GraphicItem>, e: Option<&El>, ink: &Ink, mut pts: impl Iterator<Item = (f32, f32)>) {
    let Some((e, kind)) = e.and_then(|e| Some((e, e.attr("type").filter(|t| *t != "none")?))) else { return };
    let Some(tip) = pts.next() else { return };
    let times = |n: &str| ArrowSize::from_ooxml(e.attr(n).unwrap_or("med")).factor();
    let (long, wide) = (times("len") * arrow_unit(ink.w), times("w") * arrow_unit(ink.w));
    // Which way the line comes to its end: from where it leaves the head.
    let mut from = tip;
    for p in pts {
        from = p;
        if (p.0 - tip.0).hypot(p.1 - tip.1) >= long {
            break;
        }
    }
    let d = (from.0 - tip.0).hypot(from.1 - tip.1);
    if d < 1e-3 {
        return;
    }
    let (ux, uy) = ((from.0 - tip.0) / d, (from.1 - tip.1) / d);
    let on = |along: f32, across: f32| (tip.0 + ux * along - uy * across, tip.1 + uy * along + ux * across);
    let half = wide / 2.0;
    let ring: Vec<(f32, f32)> = match kind {
        "arrow" => {
            let segs = path(&[vec![on(long, half), on(0.0, 0.0), on(long, -half)]]);
            return Ink { dash: Vec::new(), fx: None, ..ink.clone() }.draw(out, segs);
        }
        "stealth" => vec![on(0.0, 0.0), on(long, half), on(long * 0.6, 0.0), on(long, -half)],
        "diamond" => vec![on(-long / 2.0, 0.0), on(0.0, half), on(long / 2.0, 0.0), on(0.0, -half)],
        "oval" => (0..24).map(|k| (k as f32 * 15.0).to_radians().sin_cos()).map(|(s, c)| on(c * long / 2.0, s * half)).collect(),
        _ => vec![on(0.0, 0.0), on(long, half), on(long, -half)],
    };
    let clear = Paint::Clear(ink.color, ink.alpha);
    fill_with(out, ring_segs(&ring), ink.color, (ink.alpha < 0.999).then_some(&clear), 1);
}
