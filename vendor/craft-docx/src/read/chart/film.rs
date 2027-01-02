//! TagCraft: the reel a chart is drawn on: how wide its words are in their own font, the pictures
//! that fill its parts, and what its items can't hold (colours that let through what is behind
//! them, pictures, soft shadows, slanted letters), which is put on films: pictures made of drawing
//! instructions ([`super::emf`]), as large as the chart and laid in their place among its items.
//!
//! Without a reel (a chart read only for its settings) everything is drawn as items alone.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use craft_wordmodel::effects::{Glow, Shadow, ShapeEffects};
use wordcraft_fonts::FontDb;
use wordcraft_fonts::word;

use super::emf::{Emf, Letters};
use super::ink::{Face, Paint, fill_with, flatten, ring_segs};
use super::{El, GraphicItem, PathSeg, Rgb, TextAlign, int, measure};
use crate::read::drawing_color::color_alpha;
use crate::read::shape_style::in_colour;
use crate::read::story::relief::{decoded, looks};
use word_shapes::relief::{Body, Depth, Looks, made};

/// Most films of one chart, and most bytes on all of them.
const MAX_FILMS: usize = 400;
const MAX_BYTES: usize = 96 << 20;
/// Most dots of one drawing made of dots, and of all of a chart's.
const MAX_DOTS: usize = 4_000_000;
const MAX_ALL_DOTS: usize = 20_000_000;
/// Most widths of words kept.
const MAX_WIDTHS: usize = 20_000;
/// Longest side of a picture that fills a part of a chart, dots.
const MAX_SIDE: u32 = 2400;

/// The file's pictures a chart may use, by their relationship's id.
pub(crate) type Pictures = HashMap<String, Arc<Vec<u8>>>;

/// What a chart is drawn with that isn't in its own part.
#[derive(Default)]
pub(crate) struct Stock {
    /// The document's own font.
    pub(crate) font: String,
    /// The theme's font for headings.
    pub(crate) heading: String,
    pub(crate) pictures: Pictures,
    /// The theme's fill styles, the plainest first.
    pub(crate) fills: Vec<El>,
    /// Its effect styles, and the width of its thinnest line, points.
    pub(crate) effects: Vec<El>,
    pub(crate) hair: Option<f32>,
    /// Its first line style.
    pub(crate) line: Option<El>,
    /// The part with the shapes laid over the chart (`c:userShapes`), and its pictures.
    pub(crate) shapes: Option<(Arc<El>, Pictures)>,
}

struct Reel {
    size: (f32, f32),
    stock: Stock,
    films: Vec<Emf>,
    dots: usize,
    /// How solid everything drawn just now is.
    solid: f32,
    /// How many points one of the value axis is (less than 0: across).
    unit: f64,
    widths: HashMap<(String, bool, bool, String), f32>,
}

thread_local! {
    static REEL: RefCell<Option<Reel>> = const { RefCell::new(None) };
}

/// Draws a chart `size` points large with `draw`: what it returns, and the films its
/// `GraphicItem::Image`s named `film 0`, `film 1`… stand for.
pub(crate) fn shoot<T>(size: (f32, f32), stock: Stock, draw: impl FnOnce() -> T) -> (T, Vec<Vec<u8>>) {
    /// Takes the reel away again even when a drawing fails half way.
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            REEL.with_borrow_mut(|r| *r = None);
        }
    }
    let reel = Reel { size, stock, films: Vec::new(), dots: 0, solid: 1.0, unit: 1.0, widths: HashMap::new() };
    REEL.with_borrow_mut(|r| *r = Some(reel));
    let _clear = Clear;
    let drawn = draw();
    let films = REEL.with_borrow_mut(Option::take).map(|r| r.films).unwrap_or_default();
    (drawn, films.into_iter().map(|f| f.done(size.0, size.1)).collect())
}

/// What `draw` finds out; nothing it draws is kept.
pub(super) fn trial<T>(draw: impl FnOnce() -> T) -> T {
    let before = REEL.with_borrow(|r| r.as_ref().map(|r| (r.films.len(), r.dots)));
    let found = draw();
    REEL.with_borrow_mut(|r| {
        if let (Some(r), Some((films, dots))) = (r.as_mut(), before) {
            r.films.truncate(films);
            r.dots = dots;
        }
    });
    found
}

/// The name of film `k` among a chart's items.
pub(crate) fn name(k: usize) -> String {
    format!("film {k}")
}

/// The theme's fill style `k` (0 the plainest, 2 the strongest) in `color`, when it is more than that
/// colour.
pub(super) fn styled(theme: &[Rgb], color: Rgb, k: usize) -> Option<Paint> {
    let style = REEL.with_borrow(|r| r.as_ref()?.stock.fills.get(k).cloned())?;
    Paint::themed(&style, theme, color)
}

/// The theme's effect style `k` (`a:effectStyle`) in `color`.
pub(super) fn effect_style(color: Rgb, k: usize) -> Option<El> {
    let style = REEL.with_borrow(|r| r.as_ref()?.stock.effects.get(k).cloned())?;
    let val = format!("{:02X}{:02X}{:02X}", color.0, color.1, color.2);
    Some(in_colour(&style, Some(&El { name: "a:srgbClr".into(), attrs: vec![("val".into(), val)], kids: Vec::new() }), 0))
}

/// A line of `color` in the theme's first line style, when that has only one colour.
pub(super) fn lined(theme: &[Rgb], color: Rgb) -> Option<Rgb> {
    let style = REEL.with_borrow(|r| r.as_ref()?.stock.line.clone())?;
    let fill = style.child("a:solidFill")?;
    match Paint::themed(fill, theme, color)? {
        Paint::Mixed(c) => Some(c),
        _ => None,
    }
}

/// The width of the theme's thinnest line, points.
pub(super) fn hair() -> Option<f32> {
    REEL.with_borrow(|r| r.as_ref()?.stock.hair)
}

/// The part with the shapes laid over the chart, and its pictures, once.
pub(super) fn shapes() -> Option<(Arc<El>, Pictures)> {
    REEL.with_borrow_mut(|r| r.as_mut()?.stock.shapes.take())
}

/// The theme's fill styles.
pub(super) fn fills() -> Vec<El> {
    REEL.with_borrow(|r| r.as_ref().map(|r| r.stock.fills.clone()).unwrap_or_default())
}

/// The theme's font for headings, when it has one.
pub(super) fn heading_font() -> Option<String> {
    REEL.with_borrow(|r| r.as_ref().map(|r| r.stock.heading.clone())).filter(|f| !f.is_empty())
}

/// Whether there is a reel.
pub(super) fn rolling() -> bool {
    REEL.with_borrow(Option::is_some)
}

fn picture(id: &str) -> Option<Arc<Vec<u8>>> {
    REEL.with_borrow(|r| r.as_ref()?.stock.pictures.get(id).cloned())
}

/// `draw` with other pictures in the place of the chart's (those of a part of its own).
pub(super) fn with_pictures<T>(pictures: Pictures, draw: impl FnOnce() -> T) -> T {
    let own = REEL.with_borrow_mut(|r| r.as_mut().map(|r| std::mem::replace(&mut r.stock.pictures, pictures)));
    let drawn = draw();
    if let Some(own) = own {
        REEL.with_borrow_mut(|r| {
            if let Some(r) = r {
                r.stock.pictures = own;
            }
        });
    }
    drawn
}

/// `draw` with everything in it only `solid` (0 to 1) solid.
pub(super) fn through<T>(solid: f32, draw: impl FnOnce() -> T) -> T {
    let set = |v: f32| REEL.with_borrow_mut(|r| r.as_mut().map_or(1.0, |r| std::mem::replace(&mut r.solid, v)));
    if solid >= 0.999 {
        return draw();
    }
    let was = set(solid);
    let drawn = draw();
    set(was);
    drawn
}

/// Sets how many points one of the value axis is, for pictures piled up in bars; less than 0 for
/// bars that lie.
pub(super) fn set_unit(v: f64) {
    REEL.with_borrow_mut(|r| {
        if let Some(r) = r {
            r.unit = v;
        }
    });
}

pub(super) fn unit() -> f64 {
    REEL.with_borrow(|r| r.as_ref().map_or(1.0, |r| r.unit))
}

/// How solid what is drawn just now is.
pub(super) fn solid() -> f32 {
    REEL.with_borrow(|r| r.as_ref().map_or(1.0, |r| r.solid))
}

/// Puts something on the last film when it is the last of `out`, else (`new`) on a new one. `false`
/// when it isn't on a film, and has to be drawn as an item.
fn on_film(out: &mut Vec<GraphicItem>, new: bool, shoot: impl FnOnce(&mut Emf)) -> bool {
    REEL.with_borrow_mut(|r| {
        let Some(r) = r else { return false };
        let open = match (out.last(), r.films.len().checked_sub(1)) {
            (Some(GraphicItem::Image { media, .. }), Some(k)) => *media == name(k),
            _ => false,
        };
        if r.films.iter().map(Emf::size).sum::<usize>() > MAX_BYTES {
            return false;
        }
        if !open {
            if !new || r.films.len() >= MAX_FILMS {
                return false;
            }
            out.push(GraphicItem::Image { rect: [0.0, 0.0, r.size.0, r.size.1], media: name(r.films.len()) });
            r.films.push(Emf::new());
        }
        r.films.last_mut().map(shoot).is_some()
    })
}

fn rgb(c: Rgb) -> (u8, u8, u8) {
    (c.0, c.1, c.2)
}

fn finite(segs: &[PathSeg]) -> bool {
    let near = |v: &[f32]| v.iter().all(|v| v.abs() < 30_000.0);
    segs.iter().all(|s| match *s {
        PathSeg::Move(x, y) | PathSeg::Line(x, y) => near(&[x, y]),
        PathSeg::Cubic(a, b, c, d, x, y) => near(&[a, b, c, d, x, y]),
        PathSeg::Close => true,
    })
}

/// Fills `segs` on a film, when it isn't wholly solid or the last film is still open.
pub(super) fn fill(out: &mut Vec<GraphicItem>, segs: &[PathSeg], color: Rgb, alpha: f32) -> bool {
    let alpha = alpha * solid();
    finite(segs) && on_film(out, alpha < 0.999, |f| f.fill(segs, rgb(color), alpha))
}

/// As [`fill`], a line.
pub(super) fn stroke(out: &mut Vec<GraphicItem>, segs: &[PathSeg], color: Rgb, alpha: f32, width: f32) -> bool {
    let alpha = alpha * solid();
    finite(segs) && on_film(out, alpha < 0.999, |f| f.stroke(segs, rgb(color), alpha, width))
}

/// How wide `s` is in letters of one point: in the font's own, and in another's for those it hasn't.
pub(crate) fn width(font: &str, bold: bool, italic: bool, s: &str) -> f32 {
    let own = word::resolve(font, bold, italic).face;
    let mut runs: Vec<(bool, String)> = Vec::new();
    for c in s.chars() {
        let has = own.covers(c);
        match runs.last_mut() {
            Some(last) if last.0 == has || c.is_whitespace() => last.1.push(c),
            _ => runs.push((has, c.to_string())),
        }
    }
    let wide = |f: &wordcraft_fonts::FontFace, s: &str| {
        let sum: f64 = wordcraft_fonts::shape(f, s, &[], |c| c).iter().map(|g| f64::from(g.x_advance as f32)).sum();
        (sum / f.upem.max(1.0)) as f32
    };
    let of = |(has, s): &(bool, String)| {
        let other = if *has { None } else { FontDb::global().fallback_for_run(&s.chars().collect::<Vec<_>>(), own.id(), bold, italic) };
        other.map_or_else(|| wide(own.get(), s), |f| wide(&f, s))
    };
    runs.iter().map(of).sum()
}

/// How wide `s` is in `face`, points; `None` without a reel.
pub(super) fn measured(face: &Face, s: &str) -> Option<f32> {
    REEL.with_borrow_mut(|r| {
        let r = r.as_mut()?;
        let key = (face.font.clone().unwrap_or_default(), face.bold, face.italic, s.to_string());
        if let Some(w) = r.widths.get(&key) {
            return Some(w * face.size);
        }
        let w = width(face.font.as_deref().unwrap_or(&r.stock.font), face.bold, face.italic, s);
        let w = if w.is_finite() { w } else { return None };
        if r.widths.len() < MAX_WIDTHS {
            r.widths.insert(key, w);
        }
        Some(w * face.size)
    })
}

/// Sets `s` on a film, as the layout sets a chart's own text: on one line in the middle of `rect`,
/// turned `angle` degrees about that middle.
pub(super) fn text(out: &mut Vec<GraphicItem>, face: &Face, [x, y, w, h]: [f32; 4], s: &str, align: TextAlign, angle: f32) -> bool {
    let Some(font) = REEL.with_borrow(|r| r.as_ref().map(|r| face.font.clone().unwrap_or_else(|| r.stock.font.clone()))) else { return false };
    let Some(wide) = measured(face, s) else { return false };
    let (mx, my) = (x + w / 2.0, y + h / 2.0);
    // A box turned a quarter round is as long as it was high.
    let w = if (angle.rem_euclid(180.0) - 90.0).abs() < 45.0 { h } else { w };
    let used = word::resolve(&font, face.bold, face.italic).face;
    let (up, down) = word::line_metrics(used.get());
    let drop = ((up - down) / used.upem.max(1.0)) as f32 * face.size / 2.0;
    let left = match align {
        TextAlign::Left => -w / 2.0,
        TextAlign::Center => -wide / 2.0,
        TextAlign::Right => w / 2.0 - wide,
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    let turn = [cos, sin, -sin, cos, mx, my];
    if !turn.iter().chain(&[left, drop, face.size]).all(|v| v.is_finite() && v.abs() < 30_000.0) {
        return false;
    }
    let alpha = face.alpha * solid();
    let art = face.art.as_deref();
    let shapes = art.map_or(Vec::new(), |_| outlines(face, &font, s, (left, drop), turn));
    if let Some(light) = art.and_then(|a| a.light.as_ref()).filter(|_| !shapes.is_empty()) {
        behind(out, &shapes, &light.round, None);
    }
    // Lines under and through the letters, as thick and as far from them as most fonts say.
    let line = |at: f32| {
        let on = |u: f32, v: f32| (mx + u * cos - v * sin, my + u * sin + v * cos);
        let (a, b) = (on(left, drop + at * face.size), on(left + wide, drop + at * face.size));
        [PathSeg::Move(a.0, a.1), PathSeg::Line(b.0, b.1)]
    };
    let set = on_film(out, true, |f| {
        let letters = Letters { family: &font, size: face.size, bold: face.bold, italic: face.italic };
        f.text(s, &letters, (left, drop), turn, rgb(face.color), alpha);
        for at in [face.under.then_some(0.12), face.strike.then_some(-0.27)].into_iter().flatten() {
            f.stroke(&line(at), rgb(face.color), alpha, face.size * 0.06);
        }
    });
    if let Some(art) = art.filter(|_| set && !shapes.is_empty()) {
        // Over the letters themselves, which stay words.
        if art.paint.is_some() {
            fill_with(out, shapes.clone(), face.color, art.paint.as_ref(), 1);
        }
        if let Some(edge) = &art.edge {
            edge.draw(out, shapes);
        }
    }
    set
}

/// The outlines of `s` from `at` on its baseline, then turned by `turn`.
fn outlines(face: &Face, font: &str, s: &str, at: (f32, f32), turn: [f32; 6]) -> Vec<PathSeg> {
    let own = word::resolve(font, face.bold, face.italic).face;
    let k = f64::from(face.size) / own.upem.max(1.0);
    let on = |x: f64, y: f64| {
        let (x, y) = (x as f32, y as f32);
        (turn[0] * x + turn[2] * y + turn[4], turn[1] * x + turn[3] * y + turn[5])
    };
    let mut out = Vec::new();
    let mut pen = f64::from(at.0);
    for g in wordcraft_fonts::shape(own.get(), s, &[], |c| c) {
        let (x, y) = (pen + f64::from(g.x_offset) * k, f64::from(at.1) - f64::from(g.y_offset) * k);
        let mut last = (0.0, 0.0);
        let seen = |p: word_shapes::kurbo::Point| (x + p.x * k, y + p.y * k);
        for el in FontDb::global().outline(&own, g.gid).elements() {
            use word_shapes::kurbo::PathEl;
            match *el {
                PathEl::MoveTo(p) => {
                    last = seen(p);
                    let p = on(last.0, last.1);
                    out.push(PathSeg::Move(p.0, p.1));
                }
                PathEl::LineTo(p) => {
                    last = seen(p);
                    let p = on(last.0, last.1);
                    out.push(PathSeg::Line(p.0, p.1));
                }
                PathEl::QuadTo(c, p) => {
                    let (c, p) = (seen(c), seen(p));
                    let third = |a: (f64, f64)| on(a.0 + (c.0 - a.0) * 2.0 / 3.0, a.1 + (c.1 - a.1) * 2.0 / 3.0);
                    let (a, b, e) = (third(last), third(p), on(p.0, p.1));
                    out.push(PathSeg::Cubic(a.0, a.1, b.0, b.1, e.0, e.1));
                    last = p;
                }
                PathEl::CurveTo(a, b, p) => {
                    last = seen(p);
                    let (a, b) = (seen(a), seen(b));
                    let (a, b, e) = (on(a.0, a.1), on(b.0, b.1), on(last.0, last.1));
                    out.push(PathSeg::Cubic(a.0, a.1, b.0, b.1, e.0, e.1));
                }
                PathEl::ClosePath => out.push(PathSeg::Close),
            }
        }
        pen += f64::from(g.x_advance) * k;
    }
    out
}

/// A rectangle as (left, top, right, bottom).
type Edges = (f32, f32, f32, f32);

fn edges(segs: &[PathSeg]) -> Option<Edges> {
    let b = flatten(segs).into_iter().flatten().fold((f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY), |b, p| {
        (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
    });
    (b.2 > b.0 && b.3 > b.1 && [b.0, b.1, b.2, b.3].iter().all(|v| v.abs() < 30_000.0)).then_some(b)
}

/// Dots over a part of the page.
struct Grid {
    at: Edges,
    /// Dots across, down, and to a point.
    w: usize,
    h: usize,
    fine: f32,
}

impl Grid {
    /// About `fine` dots to a point over `at`, as many as there may be; `None` when there may be no
    /// more in this chart.
    fn over(at: Edges, fine: f32) -> Option<Grid> {
        let (w, h) = (at.2 - at.0, at.3 - at.1);
        let fine = fine.min((MAX_DOTS as f32 / (w * h).max(1e-3)).sqrt());
        let (nx, ny) = (((w * fine).ceil() as usize).max(1), ((h * fine).ceil() as usize).max(1));
        let left = REEL.with_borrow_mut(|r| {
            let r = r.as_mut()?;
            r.dots = r.dots.saturating_add(nx.saturating_mul(ny));
            (r.dots <= MAX_ALL_DOTS).then_some(())
        });
        left.map(|()| Grid { at: (at.0, at.1, at.0 + nx as f32 / fine, at.1 + ny as f32 / fine), w: nx, h: ny, fine })
    }

    /// The middle of dot `k` across and `l` down.
    fn dot(&self, k: usize, l: usize) -> (f32, f32) {
        (self.at.0 + (k as f32 + 0.5) / self.fine, self.at.1 + (l as f32 + 0.5) / self.fine)
    }

    /// How far each dot is from the edge of `segs`, points: less than 0 inside. A `line` that wide
    /// in place of a shape.
    fn far(&self, segs: &[PathSeg], line: Option<f32>) -> Vec<f32> {
        let mut inside = vec![false; self.w * self.h];
        let rings = flatten(segs);
        if line.is_some() {
            for pair in rings.iter().flat_map(|r| r.windows(2)) {
                let (a, b) = (pair[0], pair[1]);
                let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) * self.fine).ceil().clamp(1.0, 20_000.0) as usize;
                for s in 0..=n {
                    let t = s as f32 / n as f32;
                    let (x, y) = (((a.0 + (b.0 - a.0) * t - self.at.0) * self.fine).floor(), ((a.1 + (b.1 - a.1) * t - self.at.1) * self.fine).floor());
                    if x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h {
                        inside[y as usize * self.w + x as usize] = true;
                    }
                }
            }
        } else {
            inside = word_shapes::dots::inside(&rings, self.w, self.h, |k, l| self.dot(k, l));
        }
        let (to_in, to_out) = (word_shapes::dots::nearest(&inside, true, self.w, self.h), word_shapes::dots::nearest(&inside, false, self.w, self.h));
        let half = line.unwrap_or(0.0) / 2.0;
        (0..inside.len())
            .map(|i| {
                let far = if inside[i] { 0.5 - to_out[i].sqrt() } else { to_in[i].sqrt() - 0.5 };
                if line.is_some() { to_in[i].sqrt() / self.fine - half } else { far / self.fine }
            })
            .collect()
    }
}

/// Red, green, blue and how solid, 0 to 1, at a point of the page.
pub(super) type Shade<'a> = &'a dyn Fn(f32, f32) -> (Rgb, f32);

/// Dots over `segs`, which reach to `at`, and how much of each is left when the outer `soft` points
/// fade away. There are dots all round it then, for its edges to be found by.
fn faded(segs: &[PathSeg], at: Edges, fine: f32, soft: f32) -> Option<(Grid, Option<Vec<f32>>)> {
    if soft <= 0.0 {
        return Some((Grid::over(at, fine)?, None));
    }
    let g = Grid::over((at.0 - 1.0, at.1 - 1.0, at.2 + 1.0, at.3 + 1.0), fine)?;
    let left = g.far(segs, None).into_iter().map(|f| (-f / soft).clamp(0.0, 1.0)).collect();
    Some((g, Some(left)))
}

/// Fills `segs` with dots coloured by `shade`, about `fine` to a point; with `soft`, the outer so
/// many points fade away.
pub(super) fn dotted(out: &mut Vec<GraphicItem>, segs: &[PathSeg], shade: Shade, fine: f32, soft: f32) -> bool {
    let Some(at) = edges(segs).filter(|_| rolling()) else { return false };
    let Some((g, fades)) = faded(segs, at, fine, soft) else { return false };
    let mut dots = Vec::with_capacity(g.w * g.h * 4);
    for l in 0..g.h {
        for k in 0..g.w {
            let (x, y) = g.dot(k, l);
            let (c, a) = shade(x, y);
            let fade = fades.as_ref().map_or(1.0, |f| f[l * g.w + k]);
            dots.extend([c.0, c.1, c.2, (a * fade * solid() * 255.0).round().clamp(0.0, 255.0) as u8]);
        }
    }
    on_film(out, true, |f| {
        if soft <= 0.0 {
            f.clip(segs);
        }
        f.dots(g.w as u32, g.h as u32, &dots);
        f.show([g.at.0, g.at.1, g.at.2 - g.at.0, g.at.3 - g.at.1]);
        if soft <= 0.0 {
            f.unclip();
        }
    })
}

/// The effects a part of a chart has.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Light {
    /// Its shadow, glow and soft edges, as ordinary shapes have them.
    pub(super) round: ShapeEffects,
    /// What lies on it: a raised edge and a shadow inside.
    pub(super) raised: Option<Looks>,
}

impl Light {
    /// Whether anything shows round it.
    pub(super) fn casts(&self) -> bool {
        self.round.shadow.is_some() || self.round.glow.is_some()
    }
}

/// The effects `sp` gives; `None` when there are none.
pub(super) fn effects(sp: Option<&El>, theme: &[Rgb]) -> Option<Arc<Light>> {
    let sp = sp?;
    let all = looks(sp.child("a:effectLst"), sp.child("a:scene3d"), sp.child("a:sp3d"), theme);
    let depth = all.depth.filter(|d| d.bevel.is_some()).map(|d| Depth { bevel: d.bevel, light: d.light, gloss: d.gloss, ..Depth::default() });
    let raised = (depth.is_some() || all.inner.is_some()).then(|| Looks { inner: all.inner, depth, ..Looks::default() });
    let round = sp.child("a:effectLst").map(|l| round(l, theme)).unwrap_or_default();
    (!round.is_empty() || raised.is_some()).then(|| Arc::new(Light { round, raised }))
}

fn round(l: &El, theme: &[Rgb]) -> ShapeEffects {
    let pt = |e: &El, n: &str| e.attr(n).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0);
    let ink = |e: &El, usual: Rgb| color_alpha(e, theme, None).unwrap_or((usual, 0.0));
    let shadow = l.child("a:outerShdw").map(|e| {
        let (color, transparency) = ink(e, Rgb::BLACK);
        let angle = e.attr("dir").and_then(int).map_or(0.0, |v| v.rem_euclid(21_600_000) as f32 / 60_000.0);
        Shadow { color, transparency, blur: pt(e, "blurRad"), distance: pt(e, "dist"), angle, rot_with_shape: false }
    });
    let glow = l.child("a:glow").map(|e| {
        let (color, transparency) = ink(e, Glow::default().color);
        Glow { color, size: pt(e, "rad"), transparency }
    });
    ShapeEffects { shadow, glow, soft_edge: l.child("a:softEdge").map(|e| pt(e, "rad")) }.sanitized()
}

/// The raised edge of `segs` and the shadow inside, to be drawn after it.
pub(super) fn raised(out: &mut Vec<GraphicItem>, segs: &[PathSeg], light: &Light) {
    let (Some(looks), Some((x, y, right, foot))) = (&light.raised, edges(segs).filter(|_| rolling())) else { return };
    let (w, h) = (right - x, foot - y);
    // (three dots to a point both ways)
    let dots = (w * h * 9.0) as usize;
    let room = REEL.with_borrow_mut(|r| r.as_mut().is_some_and(|r| {
        r.dots = r.dots.saturating_add(dots);
        r.dots <= MAX_ALL_DOTS
    }));
    if !room {
        return;
    }
    let rings = flatten(segs).into_iter().map(|r| r.into_iter().map(|p| (p.0 - x, p.1 - y)).collect()).collect();
    let body = Body { w, h, spin: Default::default(), rings, line: (0.0, Rgb::BLACK), square: false, picture: None, color: Rgb::BLACK };
    let Some(over) = made(&body, looks).and_then(|m| m.over) else { return };
    let Some(mut dots) = decoded(&over.png).map(|p| p.to_rgba8()) else { return };
    dots.pixels_mut().for_each(|p| p.0[3] = (f32::from(p.0[3]) * solid()).round() as u8);
    let [dx, dy, dw, dh] = over.at;
    on_film(out, true, |f| {
        f.clip(segs);
        f.dots(dots.width(), dots.height(), dots.as_raw());
        f.show([x + dx, y + dy, dw, dh]);
        f.unclip();
    });
}

/// The shadow and glow of something made of `rings`, wherever one of them covers the page.
pub(super) fn cast(out: &mut Vec<GraphicItem>, rings: &[Vec<(f32, f32)>], light: &Light) {
    let mut segs = Vec::new();
    for ring in rings.iter().filter(|r| r.len() > 2 && r.iter().all(|p| p.0.is_finite() && p.1.is_finite())) {
        // All go round the same way: where two meet is inside, not a hole.
        let twice: f32 = ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
        if twice < 0.0 {
            segs.extend(ring_segs(&ring.iter().rev().copied().collect::<Vec<_>>()));
        } else {
            segs.extend(ring_segs(ring));
        }
    }
    if !segs.is_empty() {
        behind(out, &segs, &light.round, None);
    }
}

/// The outline round all of `pts`, without a dent.
pub(super) fn hull(mut pts: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    pts.retain(|p| p.0.is_finite() && p.1.is_finite());
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup();
    let half = |pts: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut out: Vec<(f32, f32)> = Vec::new();
        for p in pts {
            while let [.., a, b] = out[..]
                && (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) <= 0.0
            {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut out = half(&mut pts.iter().copied());
    out.extend(half(&mut pts.iter().rev().copied()));
    out
}

/// The shadow and glow of `segs` (a `line` that wide, else a shape), to be drawn before it.
pub(super) fn behind(out: &mut Vec<GraphicItem>, segs: &[PathSeg], fx: &ShapeEffects, line: Option<f32>) {
    if !rolling() {
        return;
    }
    let round = |c: Rgb, clear: f32, (dx, dy): (f32, f32), from: f32, to: f32| {
        let pts = flatten(segs).into_iter().flatten();
        let b = pts.fold((f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY), |b: Edges, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
        let more = to.max(0.0) + line.unwrap_or(0.0) / 2.0 + 1.0;
        let at = (b.0 - more, b.1 - more, b.2 + more, b.3 + more);
        if !(at.0 > -30_000.0 && at.1 > -30_000.0 && at.2 < 30_000.0 && at.3 < 30_000.0) {
            return None;
        }
        let g = Grid::over(at, 2.0)?;
        let whole = (1.0 - clear / 100.0) * solid();
        let dots: Vec<u8> = g
            .far(segs, line)
            .into_iter()
            .flat_map(|d| {
                let a = if to - from > 0.25 { ((to - d) / (to - from)).clamp(0.0, 1.0) } else { ((to - d) * g.fine + 0.5).clamp(0.0, 1.0) };
                [c.0, c.1, c.2, (a * whole * 255.0).round() as u8]
            })
            .collect();
        Some((g, dots, dx, dy))
    };
    let mut lay = |r: Option<(Grid, Vec<u8>, f32, f32)>| {
        if let Some((g, dots, dx, dy)) = r {
            on_film(out, true, |f| {
                f.dots(g.w as u32, g.h as u32, &dots);
                f.show([g.at.0 + dx, g.at.1 + dy, g.at.2 - g.at.0, g.at.3 - g.at.1]);
            });
        }
    };
    if let Some(s) = fx.shadow {
        let (sin, cos) = s.angle.to_radians().sin_cos();
        lay(round(s.color, s.transparency, (s.distance * cos, s.distance * sin), -s.blur / 2.0, s.blur / 2.0));
    }
    if let Some(g) = fx.glow.filter(|g| g.size > 0.0) {
        lay(round(g.color, g.transparency, (0.0, 0.0), 0.0, g.size));
    }
}

/// How a picture lies in a part of a chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lie {
    /// Stretched over it, in from its edges by these shares.
    Stretch([f32; 4]),
    /// As large as it is times these, moved by these points, from this corner or middle (0, 0.5 or
    /// 1 each way), every second one turned over across and down.
    Tile { scale: (f32, f32), by: (f32, f32), from: (f32, f32), flip: (bool, bool) },
    /// One on the other from the bottom, each as wide as the part.
    Stack,
}

/// A picture that fills a part of a chart.
#[derive(Debug)]
pub(super) struct Picture {
    /// What is seen of it, corrected; `None` for a metafile, which is stretched as it is.
    dots: Option<image::RgbaImage>,
    file: Arc<Vec<u8>>,
    pub(super) lie: Lie,
    /// The colour it makes, for where it can't be drawn.
    pub(super) main: Rgb,
}

impl Picture {
    /// The picture of an `a:blipFill`; `None` when the file hasn't it, or it can't be read.
    pub(super) fn of(f: &El) -> Option<Picture> {
        let blip = f.child("a:blip")?;
        let file = picture(blip.attr("r:embed")?)?;
        let share = |v: &str| v.trim().strip_suffix('%').map_or_else(|| int(v).map(|v| v as f32 / 100_000.0), |p| p.parse::<f32>().ok().map(|p| p / 100.0));
        let sides = |r: Option<&El>| ["l", "t", "r", "b"].map(|s| r.and_then(|r| r.attr(s)).and_then(share).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-10.0, 10.0));
        let lie = f.child("a:tile").map_or_else(
            || Lie::Stretch(sides(f.child("a:stretch").and_then(|s| s.child("a:fillRect")))),
            |t| {
                let by = |n: &str| t.attr(n).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0).clamp(-10_000.0, 10_000.0);
                let scale = |n: &str| t.attr(n).and_then(share).unwrap_or(1.0).abs().clamp(0.01, 100.0);
                let corner = t.attr("algn").unwrap_or("tl");
                let along = |low: char, high: char| if corner.contains(low) { 0.0 } else if corner.contains(high) && corner != "ctr" { 1.0 } else { 0.5 };
                let flip = t.attr("flip").unwrap_or("none");
                let from = if corner == "ctr" { (0.5, 0.5) } else { (along('l', 'r'), if corner.starts_with('t') { 0.0 } else if corner.starts_with('b') { 1.0 } else { 0.5 }) };
                Lie::Tile { scale: (scale("sx"), scale("sy")), by: (by("tx"), by("ty")), from, flip: (flip.contains('x'), flip.contains('y')) }
            },
        );
        let meta = file.starts_with(&[1, 0, 0, 0]) || file.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]);
        if meta {
            return Some(Picture { dots: None, file, lie, main: Rgb(0xBF, 0xBF, 0xBF) });
        }
        let whole = decoded(&file)?;
        let [l, t, r, b] = sides(f.child("a:srcRect")).map(|v| v.clamp(0.0, 0.99));
        let (w, h) = (whole.width() as f32, whole.height() as f32);
        let cut = whole.crop_imm((l * w) as u32, (t * h) as u32, ((1.0 - l - r) * w).max(1.0) as u32, ((1.0 - t - b) * h).max(1.0) as u32);
        let seen = if cut.width().max(cut.height()) > MAX_SIDE { cut.thumbnail(MAX_SIDE, MAX_SIDE) } else { cut };
        let mut dots = seen.to_rgba8();
        let fx = crate::units::blip_fx(blip);
        if fx.changes_pixels() {
            fx.apply_rgba(&mut dots);
        }
        if fx.opacity() < 1.0 {
            dots.pixels_mut().for_each(|p| p.0[3] = (f32::from(p.0[3]) * fx.opacity()).round() as u8);
        }
        let one = image::imageops::thumbnail(&dots, 1, 1).get_pixel(0, 0).0;
        (dots.width() > 0 && dots.height() > 0).then(|| Picture { dots: Some(dots), file, lie, main: Rgb(one[0], one[1], one[2]) })
    }

    /// Fills `segs`, a shape that has been turned, with it: `back` finds from a point of the page
    /// where it is in the shape as it was, across and down from 0 to 1.
    pub(super) fn turned(&self, out: &mut Vec<GraphicItem>, segs: &[PathSeg], back: &dyn Fn(f32, f32) -> (f32, f32)) -> bool {
        let (Some(dots), Lie::Stretch([l, t, r, b])) = (&self.dots, self.lie) else { return self.fill(out, segs, None, None, 0.0) };
        let (w, h) = dots.dimensions();
        let shade = |x: f32, y: f32| {
            let (u, v) = back(x, y);
            let (u, v) = ((u - l) / (1.0 - l - r), (v - t) / (1.0 - t - b));
            if !((0.0..1.0).contains(&u) && (0.0..1.0).contains(&v)) {
                return (Rgb::WHITE, 0.0);
            }
            let p = dots.get_pixel(((u * w as f32) as u32).min(w - 1), ((v * h as f32) as u32).min(h - 1)).0;
            (Rgb(p[0], p[1], p[2]), f32::from(p[3]) / 255.0)
        };
        dotted(out, segs, &shade, 3.0, 0.0)
    }

    /// Its size where it isn't stretched: 96 dots to the inch, as Word takes a picture that doesn't say.
    fn size(&self) -> (f32, f32) {
        self.dots.as_ref().map_or((72.0, 72.0), |d| (d.width() as f32 * 0.75, d.height() as f32 * 0.75))
    }

    /// Fills `segs` with it, lying as `lie` says in place of its own way; `tall` is how high (long,
    /// in bars that lie) one of a stack is.
    pub(super) fn fill(&self, out: &mut Vec<GraphicItem>, segs: &[PathSeg], lie: Option<Lie>, tall: Option<f32>, soft: f32) -> bool {
        let Some((x0, y0, x1, y1)) = edges(segs) else { return false };
        let (w, h) = (x1 - x0, y1 - y0);
        let Some(dots) = &self.dots else {
            return finite(segs)
                && on_film(out, true, |f| {
                    f.clip(segs);
                    f.metafile(&self.file);
                    f.show([x0, y0, w, h]);
                    f.unclip();
                });
        };
        // One of it: how large, where the first is, whether there are more, whether they turn over.
        let own = self.size();
        let (size, at, many, flip) = match lie.unwrap_or(self.lie) {
            Lie::Stretch([l, t, r, b]) => (((w * (1.0 - l - r)), (h * (1.0 - t - b))), (x0 + w * l, y0 + h * t), false, (false, false)),
            Lie::Tile { scale, by, from, flip } => {
                let size = (own.0 * scale.0, own.1 * scale.1);
                (size, (x0 + (w - size.0) * from.0 + by.0, y0 + (h - size.1) * from.1 + by.1), true, flip)
            }
            Lie::Stack if unit() < 0.0 => {
                let long = tall.map_or(h * own.0 / own.1, f32::abs).max(0.5);
                ((long, h), (x0, y0), true, (false, false))
            }
            Lie::Stack => {
                let tall = tall.map_or(w * own.1 / own.0, f32::abs).max(0.5);
                ((w, tall), (x0, y1 - tall), true, (false, false))
            }
        };
        if !(size.0 > 0.0 && size.1 > 0.0) {
            return false;
        }
        // No more dots than the picture has, and three to a point at most.
        let fine = (dots.width() as f32 / size.0).max(dots.height() as f32 / size.1).clamp(0.5, 3.0);
        let small = |n: u32, len: f32| ((len * fine).ceil() as u32).clamp(1, n);
        let near = (small(dots.width(), size.0), small(dots.height(), size.1));
        let shrunk = (near != dots.dimensions()).then(|| image::imageops::thumbnail(dots, near.0, near.1));
        let dots = shrunk.as_ref().unwrap_or(dots);
        let shade = |x: f32, y: f32| {
            let (u, v) = ((x - at.0) / size.0, (y - at.1) / size.1);
            if !many && !((0.0..1.0).contains(&u) && (0.0..1.0).contains(&v)) {
                return (Rgb::WHITE, 0.0);
            }
            let turned = |u: f32, flip: bool| {
                let part = u - u.floor();
                if flip && (u.floor() as i64).rem_euclid(2) == 1 { 1.0 - part } else { part }
            };
            let (u, v) = (turned(u, flip.0), turned(v, flip.1));
            let p = dots.get_pixel(((u * near.0 as f32) as u32).min(near.0 - 1), ((v * near.1 as f32) as u32).min(near.1 - 1)).0;
            (Rgb(p[0], p[1], p[2]), f32::from(p[3]) / 255.0)
        };
        dotted(out, segs, &shade, fine, soft)
    }
}

#[cfg(test)]
mod tests {
    use super::super::canvas::rect_segs;
    use super::*;

    fn calibri() -> Stock {
        Stock { font: "Calibri".into(), ..Stock::default() }
    }

    #[test]
    fn dots_know_how_far_they_are_from_an_edge() {
        let (far, g) = shoot((50.0, 50.0), calibri(), || {
            let g = Grid::over((0.0, 0.0, 40.0, 40.0), 2.0).unwrap();
            (g.far(&rect_segs(10.0, 10.0, 30.0, 30.0), None), g)
        })
        .0;
        for (l, k) in [(20, 40), (40, 10), (40, 40), (5, 5), (40, 78)] {
            let (x, y) = g.dot(k, l);
            let (dx, dy) = ((x - 20.0).abs() - 10.0, (y - 20.0).abs() - 10.0);
            let want = if dx > 0.0 && dy > 0.0 { dx.hypot(dy) } else { dx.max(dy) };
            let got = far[l * g.w + k];
            assert!((got - want).abs() < 0.4, "{x} {y}: {got} for {want}");
        }
    }

    #[test]
    fn a_soft_edge_fades_on_every_side() {
        let segs = super::super::rect_segs(10.0, 10.0, 30.0, 40.0);
        shoot((100.0, 100.0), calibri(), || {
            let (g, left) = faded(&segs, edges(&segs).unwrap(), 2.0, 4.0).unwrap();
            let left = left.unwrap();
            let at = |x: f32, y: f32| left[((y - g.at.1) * g.fine) as usize * g.w + ((x - g.at.0) * g.fine) as usize];
            assert_eq!(at(20.0, 25.0), 1.0, "its middle is whole");
            for (x, y) in [(10.6, 25.0), (29.4, 25.0), (20.0, 10.6), (20.0, 39.4)] {
                assert!(at(x, y) < 0.3, "{x} {y}: {}", at(x, y));
            }
        });
    }

    #[test]
    fn what_comes_after_something_see_through_goes_on_its_film_until_an_item_is_between() {
        let (out, films) = shoot((100.0, 50.0), calibri(), || {
            let mut out = Vec::new();
            let square = rect_segs(0.0, 0.0, 10.0, 10.0);
            super::super::canvas::fill(&mut out, square.clone(), Rgb::BLACK);
            assert!(fill(&mut out, &square, Rgb::WHITE, 0.5));
            super::super::canvas::fill(&mut out, square.clone(), Rgb::BLACK);
            Face::new(9.0).put(&mut out, super::super::Rect { x: 0.0, y: 0.0, w: 50.0, h: 12.0 }, "a", TextAlign::Left, 0.0);
            through(0.5, || super::super::canvas::fill(&mut out, square.clone(), Rgb::BLACK));
            out
        });
        let kinds: Vec<&str> = out.iter().map(|i| match i { GraphicItem::Path { .. } => "path", GraphicItem::Text { .. } => "text", GraphicItem::Image { .. } => "film", _ => "?" }).collect();
        assert_eq!(kinds, ["path", "film", "text", "film"]);
        assert_eq!(films.len(), 2);
        for f in films {
            assert_eq!(f[..4], [1, 0, 0, 0]);
            assert_eq!(f.len(), u32::from_le_bytes(f[48..52].try_into().unwrap()) as usize);
        }
    }

    #[test]
    fn words_are_as_wide_as_their_letters_not_as_many() {
        shoot((100.0, 50.0), calibri(), || {
            let f = Face::new(10.0);
            assert!(f.w("WWWW") > 2.0 * f.w("iiii"));
        });
        assert_eq!(Face::new(10.0).w("WWWW"), Face::new(10.0).w("iiii"));
    }
}
