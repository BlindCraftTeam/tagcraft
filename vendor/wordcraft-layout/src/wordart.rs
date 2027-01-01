//! WordArt drawing: text effects as paint layers, and text warps.
//!
//! Text with effects is drawn from its glyph outlines ([`glyph_path`]) as a [`Draw::Art`]
//! (crate::display::Draw::Art), which [`art_layers`] turns into plain fills and strokes for the
//! raster and PDF back ends: reflection, shadow, glow, fill, outline, in that order. A warped
//! text box's outlines are bent by a [`Bend`] before that. Blurs are approximated with
//! [`wordcraft_doc::effects::bands`], as for shapes.

use kurbo::{Affine, BezPath, PathEl, Point, Shape};
use wordcraft_doc::effects::Shadow;
use wordcraft_doc::fill::{Fill, Gradient, GradientKind, PathShape};
use wordcraft_doc::props::Rgb;
use wordcraft_doc::resolve::ResolvedChar;
use wordcraft_doc::wordart::{TextEffects, TextFill, TextOutline, TextWarp};
use wordcraft_fonts::FaceRef;
use wordcraft_geom::Rect;
use word_shapes::bends as warp;

use crate::display::Paint;

/// One fill (`stroke: None`) or stroke (its width, points) of a path.
#[derive(Clone, Debug)]
pub struct ArtLayer {
    pub path: BezPath,
    pub paint: Paint,
    pub stroke: Option<f32>,
    /// The letters themselves (fill, outline), not a shadow, glow or reflection of them: a dark
    /// page inks these against the text's background.
    pub letters: bool,
    /// TagCraft: what is seen of it; its path is then filled where it is crossed an odd number of times.
    pub clip: Option<BezPath>,
}

/// The outlines of `glyphs` (glyph id, pen x, baseline y in page points) of `face` at `size`, as
/// one path in page coordinates (slanted for synthetic italics, and TagCraft: `x_scale` times as wide).
pub fn glyph_path(face: &FaceRef, size: f32, glyphs: &[(u32, f32, f32)], synth_italic: bool, x_scale: f32) -> BezPath {
    let db = wordcraft_fonts::FontDb::global();
    let k = f64::from(size) / face.upem.max(1.0);
    let skew = if synth_italic { Affine::new([1.0, 0.0, -0.21, 1.0, 0.0, 0.0]) } else { Affine::IDENTITY };
    let wide = if x_scale.is_finite() && x_scale > 0.0 { f64::from(x_scale) } else { 1.0 };
    let mut out = BezPath::new();
    for &(gid, x, y) in glyphs {
        if !(x.is_finite() && y.is_finite()) {
            continue;
        }
        let m = Affine::translate((f64::from(x), f64::from(y))) * skew * Affine::scale_non_uniform(k * wide, k);
        for el in db.outline(face, gid).elements() {
            out.push(m * *el);
        }
    }
    out
}

fn bbox(path: &BezPath) -> Option<kurbo::Rect> {
    if path.elements().is_empty() {
        return None;
    }
    let b = path.bounding_box();
    (b.x0.is_finite() && b.y0.is_finite() && b.x1.is_finite() && b.y1.is_finite()).then_some(b)
}

/// The layers that draw `path` (text outlines, page coordinates) with effects `fx` (sanitized
/// here); `color` is the run's own colour (the fill when `fx` sets none), `alpha` an overall
/// opacity. TagCraft: `bold` is how wide a rim in the fill's own gradient makes the letters bold
/// ([`embolden`]).
pub fn art_layers(path: &BezPath, fx: &TextEffects, color: Rgb, alpha: f32, bold: f32) -> Vec<ArtLayer> {
    let fx = fx.sanitized();
    let alpha = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 1.0 };
    let Some(b) = bbox(path) else { return Vec::new() };
    let mut out = Vec::new();
    let fill = fx.fill.clone().unwrap_or(TextFill::Solid { color, transparency: 0.0 });
    let paint_of = |fill: &TextFill, path: &BezPath| -> Option<Paint> {
        match fill {
            TextFill::None => None,
            TextFill::Solid { color, transparency } => Some(Paint::Solid(*color, alpha * (1.0 - transparency / 100.0))),
            TextFill::Gradient { stops, angle } => {
                let b = bbox(path)?;
                // TagCraft: across the letters or outward, as a shape's (see `paint_for`).
                let kind = match word_shapes::art::runs_outward(*angle) {
                    // (the readers' model and this one are two copies of the same)
                    Some((shape, focus)) => {
                        use word_shapes::art::PathShape as Kept;
                        let shape = match shape {
                            Kept::Circle => PathShape::Circle,
                            // Letters have no one outline to follow.
                            Kept::Rect | Kept::Shape => PathShape::Rect,
                        };
                        GradientKind::Path { shape, focus }
                    }
                    None => GradientKind::Linear { angle: *angle, scaled: false },
                };
                let shade = Gradient { stops: stops.clone(), kind, tile: None, rot_with_shape: true, flip: Default::default() };
                let frame = Rect::new(b.x0 as f32, b.y0 as f32, b.width() as f32, b.height() as f32);
                let paint = crate::display::paint_for(&Fill::Gradient(shade.into()), frame, &|| path.clone(), Default::default())?;
                Some(paint.faded(alpha))
            }
        }
    };
    // TagCraft: the line's own fade, dashes and corners.
    let edge = fx.outline.and_then(|o| word_shapes::edge::of(o.transparency));
    let clear = |o: &TextOutline| edge.as_ref().map_or(o.transparency, |e| e.transparency);
    let outline = fx.outline.and_then(|o| o.color.map(|c| (c, o.width.max(0.25), alpha * (1.0 - clear(&o) / 100.0))));
    // A colour standing for the letters (shadows and reflections of hollow text use the outline's).
    let ink = fill.main_color().or(outline.map(|o| o.0)).unwrap_or(color);
    if let Some(r) = fx.reflection {
        // Mirrored about the letters' bottom edge, `distance` below it, fading out downwards.
        let gap = f64::from(r.distance);
        let m = Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 2.0 * b.y1 + gap]);
        let mirror = m * path.clone();
        let top = (b.y1 + gap) as f32;
        let bottom = top + (b.height() as f32) * (r.size / 100.0).max(0.01);
        let x = b.x0 as f32;
        let a = alpha * (1.0 - r.transparency / 100.0);
        // TagCraft: with soft edges, like the shadow's.
        for (g, a) in wordcraft_doc::effects::bands(0.0, r.blur / 2.0, a) {
            let paint = Paint::Linear { p0: (x, top), p1: (x, bottom), stops: vec![(0.0, ink, a), (1.0, ink, 0.0)] };
            out.push(ArtLayer { path: mirror.clone(), paint: paint.clone(), stroke: None, letters: false, clip: None });
            if g > 0.05 {
                out.push(ArtLayer { path: mirror.clone(), paint, stroke: Some(2.0 * g), letters: false, clip: None });
            }
        }
    }
    if let Some(sh) = fx.shadow.filter(|s| word_shapes::relief::is_block(s.transparency)) {
        // TagCraft: the sides of thick letters.
        let (dx, dy) = sh.offset();
        for path in word_shapes::relief::swept(path, (f64::from(dx), f64::from(dy))) {
            out.push(ArtLayer { path, paint: Paint::Solid(sh.color, alpha), stroke: None, letters: false, clip: None });
        }
    } else if let Some(sh) = fx.shadow {
        let (dx, dy) = sh.offset();
        let moved = Affine::translate((f64::from(dx), f64::from(dy))) * path.clone();
        for (g, a) in wordcraft_doc::effects::bands(0.0, sh.blur / 2.0, sh.opacity() * alpha) {
            let paint = Paint::Solid(sh.color, a);
            out.push(ArtLayer { path: moved.clone(), paint: paint.clone(), stroke: None, letters: false, clip: None });
            if g > 0.05 {
                out.push(ArtLayer { path: moved.clone(), paint, stroke: Some(2.0 * g), letters: false, clip: None });
            }
        }
    }
    if let Some(gl) = fx.glow {
        for (g, a) in wordcraft_doc::effects::bands(0.0, gl.size, gl.opacity() * alpha) {
            if g > 0.05 {
                out.push(ArtLayer { path: path.clone(), paint: Paint::Solid(gl.color, a), stroke: Some(2.0 * g), letters: false, clip: None });
            }
        }
    }
    if let Some((wide, color)) = edge.as_ref().and_then(|e| e.rim).filter(|_| !matches!(fill, TextFill::None)) {
        // TagCraft: the rim round letters with depth, outside them and their line.
        let line = outline.map_or(0.0, |o| o.1);
        out.push(ArtLayer { path: path.clone(), paint: Paint::Solid(Rgb(color.0, color.1, color.2), alpha), stroke: Some(2.0 * wide + line + bold), letters: false, clip: None });
    }
    if let Some(p) = paint_of(&fill, path) {
        if bold > 0.0 {
            out.push(ArtLayer { path: path.clone(), paint: p.clone(), stroke: Some(bold), letters: true, clip: None });
        }
        out.push(ArtLayer { path: path.clone(), paint: p, stroke: None, letters: true, clip: None });
    }
    if let Some(raised) = edge.as_ref().map(|e| e.raised).filter(|r| *r > 0.0 && !matches!(fill, TextFill::None)) {
        // TagCraft: light on the upper edges of raised letters, and shade on the lower ones: what is
        // left of the letters when they are moved away from there.
        let by = f64::from(raised.min(b.height() as f32 / 12.0)) / 2.0;
        for (step, way, color, strong) in [(0.5, by, Rgb::WHITE, 0.3), (1.0, by, Rgb::WHITE, 0.3), (0.5, -by, Rgb::BLACK, 0.2), (1.0, -by, Rgb::BLACK, 0.2)] {
            let mut both = path.clone();
            both.extend((Affine::translate((0.0, way * step)) * path.clone()).iter());
            out.push(ArtLayer { path: both, paint: Paint::Solid(color, strong * alpha), stroke: None, letters: true, clip: Some(path.clone()) });
        }
    }
    if let Some((c, w, a)) = outline {
        let solid = Paint::Solid(c, a);
        out.push(match &edge {
            // The area the line covers.
            Some(edge) => {
                let area = edge.area(path, w);
                let paint = edge.fade.as_ref().and_then(|f| paint_of(&same_fill(f), &area)).unwrap_or(solid);
                ArtLayer { path: area, paint, stroke: None, letters: true, clip: None }
            }
            None => ArtLayer { path: path.clone(), paint: solid, stroke: Some(w), letters: true, clip: None },
        });
    }
    out
}

/// TagCraft: a fill of the readers' model in this one: two copies of the same.
fn same_fill(fill: &word_shapes::edge::TextFill) -> TextFill {
    use word_shapes::edge::TextFill as Kept;
    let color = |c: word_shapes::edge::Rgb| Rgb(c.0, c.1, c.2);
    match fill {
        Kept::None => TextFill::None,
        Kept::Solid { color: c, transparency } => TextFill::Solid { color: color(*c), transparency: *transparency },
        Kept::Gradient { stops, angle } => TextFill::Gradient {
            stops: stops.iter().map(|s| wordcraft_doc::wordart::GradStop { pos: s.pos, color: color(s.color), transparency: s.transparency }).collect(),
            angle: *angle,
        },
    }
}

/// The effects a run is drawn with: its WordArt effects on top of the legacy font effects
/// (`w:outline`, `w:shadow`, `w:emboss`, `w:imprint`, ECMA-376 §17.3.2), as Word's PDFs draw
/// them: hollow letters outlined in `color`; a sharp grey copy behind, down-right (shadow,
/// emboss) or up-left (imprint). `None`: plain text. Without `wordart` (tracked text shown in
/// revision colours) only the legacy effects apply.
pub fn run_effects(rc: &ResolvedChar, color: Rgb, wordart: bool) -> Option<TextEffects> {
    let w14 = rc.text_effects.as_deref().filter(|_| wordart);
    if !(rc.outline || rc.shadow || rc.emboss || rc.engrave) {
        return w14.cloned();
    }
    let mut fx = TextEffects::default();
    if rc.outline {
        fx.fill = Some(TextFill::None);
        fx.outline = Some(TextOutline { color: Some(color), width: 0.5, transparency: 0.0 });
    }
    if rc.shadow || rc.emboss || rc.engrave {
        let distance = (rc.size / 20.0).clamp(0.5, 6.0);
        let angle = if rc.engrave { 225.0 } else { 45.0 };
        fx.shadow = Some(Shadow { color: Rgb(128, 128, 128), transparency: 0.0, blur: 0.0, distance, angle, rot_with_shape: false });
    }
    if let Some(w) = w14 {
        fx.overlay(w);
    }
    Some(fx)
}

/// Synthetic bold for text drawn from its outlines: the letters' outline widened by `size` × 0.03
/// (the raster glyphs' synthetic-bold stroke), or such an outline in a solid fill's colour and
/// transparency (`color` for the default fill) when there is none. TagCraft: gives how wide a rim
/// is still to be drawn in the fill's own paint: a gradient's.
pub fn embolden(fx: &mut TextEffects, color: Rgb, size: f32) -> f32 {
    let w = if size.is_finite() { (size * 0.03).clamp(0.0, wordcraft_doc::wordart::MAX_OUTLINE) } else { 0.0 };
    match &mut fx.outline {
        Some(o) if o.color.is_some() => o.width += w,
        _ => {
            if matches!(fx.fill, Some(TextFill::Gradient { .. })) {
                return w;
            }
            let rim = match &fx.fill {
                None => Some((color, 0.0)),
                Some(TextFill::Solid { color, transparency }) => Some((*color, *transparency)),
                Some(TextFill::None | TextFill::Gradient { .. }) => None,
            };
            if let Some((c, transparency)) = rim {
                let (raised, round) = fx.outline.and_then(|o| word_shapes::edge::of(o.transparency)).map_or((0.0, None), |e| (e.raised, e.rim));
                fx.outline = Some(TextOutline { color: Some(c), width: w, transparency });
                if raised > 0.0 || round.is_some() {
                    let line = word_shapes::edge::TextOutline { color: Some(word_shapes::edge::Rgb(c.0, c.1, c.2)), width: w, transparency };
                    fx.outline = Some(TextOutline { color: Some(c), width: w, transparency: word_shapes::edge::raise(Some(line), raised, round).transparency });
                }
            }
        }
    }
    0.0
}

/// TagCraft: whether the letters fill the whole of their box, as those of Word before 2010 do.
pub fn fills(w: &TextWarp) -> bool {
    word_shapes::art::fills(w.adj.iter().map(|(name, value)| (name.as_str(), *value)))
}
/// TagCraft: `w` for letters in a box turned by `degrees` (kept with its adjust values, in thousandths).
pub fn turned(mut w: TextWarp, degrees: f32) -> TextWarp {
    let degrees = degrees.rem_euclid(360.0);
    if degrees > 0.0 {
        w.set_adj(TURNS, (degrees * 1000.0) as i64);
    }
    w
}
/// TagCraft: how many degrees the box of [`turned`] letters is turned.
pub fn turn_of(w: &TextWarp) -> f32 {
    w.adj_value(TURNS).unwrap_or(0) as f32 / 1000.0
}
const TURNS: &str = "turns";

/// TagCraft: one line of a bent text box as it was laid out, before it is bent (points).
#[derive(Clone, Copy, Debug)]
pub struct BendLine {
    /// The box round its ink, if it has any.
    pub ink: Option<kurbo::Rect>,
    /// Where its text starts and ends.
    pub extent: (f64, f64),
    pub baseline: f64,
}

/// TagCraft: a text box's bend, fitted to its frame and its lines: any of Word's, by
/// `craft-drawingml`'s guides (upstream bent twelve of them, each its own way).
#[derive(Clone, Debug)]
pub struct Bend {
    warp: warp::Warp,
    lines: Vec<warp::WarpLine>,
    inner: kurbo::Rect,
    /// The letters are made this much larger first.
    grow: f64,
}

impl Bend {
    /// The bend `w` over `frame` for `lines`, laid out in `inner`. `None` when there is nothing to bend.
    pub fn new(w: &TextWarp, frame: Rect, inner: Rect, lines: &[BendLine]) -> Option<Bend> {
        let rect = |r: Rect| kurbo::Rect::new(f64::from(r.x), f64::from(r.y), f64::from(r.right()), f64::from(r.bottom()));
        if !(frame.w > 0.5 && frame.h > 0.5 && frame.w.is_finite() && frame.h.is_finite()) || lines.iter().all(|l| l.ink.is_none()) {
            return None;
        }
        // Missing values take the preset's own.
        let adjust: Vec<f64> = (0..warp::adjust_count(&w.preset))
            .map(|i| w.adj_value(&format!("adj{}", i + 1)).or_else(|| w.adj_value("adj").filter(|_| i == 0)).map_or(f64::NAN, |v| v as f64))
            .collect();
        let bent = warp::warp(&w.preset, &adjust, rect(frame))?;
        let grow = if fills(w) { grown(&bent, lines, f64::from(frame.w.min(frame.h))) } else { 1.0 };
        let sized = |r: kurbo::Rect| kurbo::Rect::new(r.x0 * grow, r.y0 * grow, r.x1 * grow, r.y1 * grow);
        let lines = lines
            .iter()
            .map(|l| warp::WarpLine { ink: l.ink.map(sized), extent: (l.extent.0 * grow, l.extent.1 * grow), ref_y: l.baseline * grow })
            .collect();
        Some(Bend { warp: bent, lines, inner: sized(rect(inner)), grow })
    }

    /// What bends the lines' paths.
    pub fn bender(&self) -> Bender<'_> {
        let mapper = self.warp.mapper(&self.lines, self.inner);
        let zoom = mapper.zoom() * self.grow.max(1.0);
        Bender { mapper, grow: self.grow, zoom }
    }
}

/// How much larger letters that fill their box are along a guide: as long as it, but no thicker
/// than the box has room for.
fn grown(bent: &warp::Warp, lines: &[BendLine], room: f64) -> f64 {
    let mut grow = f64::INFINITY;
    for (b, band) in bent.bands.iter().enumerate() {
        if !matches!(band, warp::Band::Follow { .. }) {
            continue;
        }
        let on = |i: usize| warp::band_of_line(i, lines.len(), bent.bands.len()) == b;
        let own = || lines.iter().enumerate().filter(|(i, _)| on(*i)).map(|(_, l)| l);
        let wide = own().map(|l| l.extent.1 - l.extent.0).fold(0.0, f64::max);
        let ink = own().filter_map(|l| l.ink).reduce(|a, b| a.union(b));
        if let Some(ink) = ink.filter(|r| wide > 1e-6 && r.height() > 1e-6) {
            grow = grow.min(band.length() / wide).min(0.3 * room / ink.height());
        }
    }
    if grow.is_finite() && grow > 1e-3 { grow.min(1e3) } else { 1.0 }
}

/// TagCraft: bends paths of a [`Bend`]'s lines.
pub struct Bender<'a> {
    mapper: warp::Mapper<'a>,
    grow: f64,
    zoom: f64,
}

impl Bender<'_> {
    /// Where point `p` of line `line` goes. `pivot`: the middle of the letter it is of, for the bends
    /// that stand whole letters on a curve.
    pub fn map(&self, line: usize, pivot: Option<f64>, p: Point) -> Point {
        let to = |v: Point| Point::new(v.x * self.grow, v.y * self.grow);
        match pivot {
            Some(x) => self.mapper.map_rigid(line, x * self.grow, to(p)),
            None => self.mapper.map(line, to(p)),
        }
    }

    /// `path` of line `line`, bent. Curves are flattened and long lines cut short so they bend smoothly.
    pub fn path(&self, line: usize, pivot: Option<f64>, path: &BezPath, out: &mut BezPath) {
        let step = (2.0 / self.zoom).max(0.05);
        let to = |p: Point| self.map(line, pivot, p);
        let mut last: Option<Point> = None;
        // Bounded: a hostile path can't make it endless (each line cut in at most 256 pieces).
        kurbo::flatten(path.elements().iter().copied(), (0.03 / self.zoom).max(1e-4), |el| match el {
            PathEl::MoveTo(p) => {
                out.move_to(to(p));
                last = Some(p);
            }
            PathEl::LineTo(p) => {
                if let Some(a) = last {
                    // Up and down a letter nothing bends.
                    let n = (((p.x - a.x).abs() / step).ceil() as usize).clamp(1, 256);
                    for i in 1..=n {
                        out.line_to(to(a.lerp(p, i as f64 / n as f64)));
                    }
                } else {
                    out.move_to(to(p));
                }
                last = Some(p);
            }
            PathEl::ClosePath => out.close_path(),
            _ => {}
        });
    }
}

/// TagCraft: the area a drawn line covers, drawn as the page draws one, so that it bends with its letters.
pub fn line_path((x0, y0, x1, y1): (f32, f32, f32, f32), width: f32, style: crate::display::Stroke) -> BezPath {
    use crate::display::Stroke as S;
    let w = if width.is_finite() { f64::from(width.clamp(0.1, 100.0)) } else { 0.5 };
    let (a, b) = (Point::new(f64::from(x0), f64::from(y0)), Point::new(f64::from(x1), f64::from(y1)));
    let long = a.distance(b);
    if !long.is_finite() || !(1e-3..20_000.0).contains(&long) {
        return BezPath::new();
    }
    let along = (b - a) / long;
    let across = kurbo::Vec2::new(-along.y, along.x);
    let mut out = BezPath::new();
    // `w` thick, `off` to the side, from `from` to `to` along it.
    let mut bar = |off: f64, w: f64, from: f64, to: f64| {
        let (p, q) = (a + across * off + along * from, a + across * off + along * to);
        let half = across * (w / 2.0);
        out.move_to(p - half);
        out.line_to(q - half);
        out.line_to(q + half);
        out.line_to(p + half);
        out.close_path();
    };
    match style {
        S::Double => [0.9, -0.9].into_iter().for_each(|k| bar(k * w, w * 0.6, 0.0, long)),
        S::Triple => [1.8, 0.0, -1.8].into_iter().for_each(|k| bar(k * w, w * 0.6, 0.0, long)),
        S::Wave => {
            let amp = (w * 1.2).max(0.8);
            let mut wave = BezPath::new();
            wave.move_to(a);
            let (mut t, mut side) = (0.0, -1.0);
            while t < long {
                let next = (t + amp * 2.0).min(long);
                wave.quad_to(a + along * ((t + next) / 2.0) + across * (amp * side), a + along * next);
                (t, side) = (next, -side);
            }
            return kurbo::stroke(wave, &kurbo::Stroke::new(w * 0.8), &kurbo::StrokeOpts::default(), 0.02);
        }
        _ => match style.dashes() {
            None => bar(0.0, w, 0.0, long),
            Some(dashes) => {
                let mut t = 0.0;
                for (i, d) in dashes.iter().cycle().enumerate().take(20_000) {
                    let next = (t + f64::from(*d) * w).min(long);
                    if i % 2 == 0 {
                        bar(0.0, w, t, next);
                    }
                    t = next;
                    if t >= long {
                        break;
                    }
                }
            }
        },
    }
    out
}

/// The box of `path`, if it has one.
pub fn path_box(path: &BezPath) -> Option<kurbo::Rect> {
    bbox(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(x0: f64, x1: f64, y: f64) -> BendLine {
        BendLine { ink: Some(kurbo::Rect::new(x0, y - 10.0, x1, y)), extent: (x0, x1), baseline: y }
    }

    #[test]
    fn letters_stand_on_their_arch() {
        crate::test_fonts();
        let frame = Rect::new(10.0, 20.0, 200.0, 100.0);
        let lines = [line(60.0, 160.0, 70.0)];
        let up = Bend::new(&TextWarp::new("textArchUp").unwrap(), frame, frame, &lines).unwrap();
        let b = up.bender();
        for x in [60.0, 90.0, 110.0, 140.0, 160.0] {
            let p = b.map(0, None, Point::new(x, 70.0));
            let off = ((p.x - 110.0) / 100.0).hypot((p.y - 70.0) / 50.0);
            assert!((off - 1.0).abs() < 1e-2 && p.y < 70.0, "{p:?}");
        }
        // Left to right, the middle at the top; a letter there stands up from the curve at its own size.
        let [l, m, r] = [60.0, 110.0, 160.0].map(|x| b.map(0, Some(x), Point::new(x, 70.0)));
        assert!(l.x < m.x && m.x < r.x && m.y < l.y && m.y < r.y);
        assert!((b.map(0, Some(110.0), Point::new(110.0, 60.0)).y - (m.y - 10.0)).abs() < 1e-2);
        let down = Bend::new(&TextWarp::new("textArchDown").unwrap(), frame, frame, &lines).unwrap();
        assert!(down.bender().map(0, None, Point::new(110.0, 70.0)).y > 119.0);
        // Older WordArt is made as long as its curve.
        let mut old = TextWarp::new("textArchUp").unwrap();
        old.set_adj("fillsItsBox", 1);
        old.set_adj("adj", 10_800_000);
        let old = Bend::new(&old, frame, frame, &[line(60.0, 160.0, 70.0)]).unwrap();
        assert!(old.bender().map(0, None, Point::new(60.0, 70.0)).x < l.x);
    }

    /// #2534: the legacy font effects become text effects, under any WordArt effects.
    #[test]
    fn legacy_font_effects_are_drawn_as_text_effects() {
        crate::test_fonts();
        use wordcraft_doc::CharProps;
        let rc = |c: CharProps| wordcraft_doc::styles::StyleSheet::default().resolve_char(None, &CharProps { size: Some(20.0), ..c });
        let red = Rgb(200, 0, 0);
        assert_eq!(run_effects(&rc(CharProps::default()), red, true), None);
        let o = run_effects(&rc(CharProps { outline: Some(true), ..Default::default() }), red, true).unwrap();
        assert_eq!(o.fill, Some(TextFill::None));
        assert_eq!(o.outline.and_then(|l| l.color), Some(red));
        assert!(o.shadow.is_none());
        let off = |c: CharProps| run_effects(&rc(c), red, true).and_then(|f| f.shadow).map(|s| s.offset()).unwrap();
        let (sx, sy) = off(CharProps { shadow: Some(true), ..Default::default() });
        assert!(sx > 0.5 && sy > 0.5, "down-right {sx} {sy}");
        assert_eq!(off(CharProps { emboss: Some(true), ..Default::default() }), (sx, sy));
        let (ix, iy) = off(CharProps { engrave: Some(true), ..Default::default() });
        assert!(ix < -0.5 && iy < -0.5, "up-left {ix} {iy}");
        // WordArt effects win over the legacy ones.
        let fill = TextFill::Solid { color: red, transparency: 0.0 };
        let fx = TextEffects { fill: Some(fill.clone()), ..Default::default() };
        let both = run_effects(&rc(CharProps { outline: Some(true), text_effects: Some(Box::new(fx)), ..Default::default() }), red, true).unwrap();
        assert_eq!(both.fill, Some(fill.clone()));
        // Tracked text in revision colours drops the WordArt effects but keeps the legacy ones.
        let wa = TextEffects { fill: Some(fill.clone()), ..Default::default() };
        let tracked =
            run_effects(&rc(CharProps { outline: Some(true), text_effects: Some(Box::new(wa.clone())), ..Default::default() }), red, false).unwrap();
        assert_eq!(tracked.fill, Some(TextFill::None));
        assert_eq!(tracked.outline.and_then(|l| l.color), Some(red));
        assert_eq!(run_effects(&rc(CharProps { text_effects: Some(Box::new(wa)), ..Default::default() }), red, false), None);
        // Every layer is a plain fill or stroke of the letters.
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((10.0, 0.0));
        p.line_to((10.0, 10.0));
        p.close_path();
        assert_eq!(art_layers(&p, &o, red, 1.0, 0.0).len(), 1, "outline only: one stroke, no fill");
    }

    /// #2534: synthetic bold widens the outline, or adds one in the fill's colour.
    #[test]
    fn embolden_widens_or_adds_the_outline() {
        crate::test_fonts();
        let red = Rgb(200, 0, 0);
        let mut plain = TextEffects::default();
        embolden(&mut plain, red, 20.0);
        assert_eq!(plain.outline, Some(TextOutline { color: Some(red), width: 20.0 * 0.03, transparency: 0.0 }));
        let mut hollow = TextEffects { fill: Some(TextFill::None), outline: Some(TextOutline::default()), ..Default::default() };
        embolden(&mut hollow, red, 20.0);
        assert_eq!(hollow.outline.map(|o| o.width), Some(0.75 + 20.0 * 0.03));
        let mut nothing = TextEffects { fill: Some(TextFill::None), ..Default::default() };
        embolden(&mut nothing, red, f32::NAN);
        assert_eq!(nothing.outline, None);
        // A translucent fill gets an equally translucent rim; a gradient its own.
        let mut glass = TextEffects { fill: Some(TextFill::Solid { color: red, transparency: 40.0 }), ..Default::default() };
        embolden(&mut glass, Rgb::BLACK, 20.0);
        assert_eq!(glass.outline, Some(TextOutline { color: Some(red), width: 20.0 * 0.03, transparency: 40.0 }));
        let stops = vec![wordcraft_doc::wordart::GradStop { pos: 0.0, color: red, transparency: 0.0 }];
        let mut grad = TextEffects { fill: Some(TextFill::Gradient { stops, angle: 0.0 }), ..Default::default() };
        let rim = embolden(&mut grad, red, 20.0);
        assert!(grad.outline.is_none() && rim > 0.0);
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((10.0, 0.0));
        p.line_to((10.0, 10.0));
        p.close_path();
        let layers = art_layers(&p, &grad, red, 1.0, rim);
        assert!(layers.len() == 2 && layers[0].stroke == Some(rim) && layers[0].paint == layers[1].paint);
    }

    /// #2534: tracked insertions keep their effects (in the revision's bold mark); turned text
    /// draws its glyphs plainly.
    #[test]
    fn effects_on_tracked_and_turned_text() {
        crate::test_fonts();
        use crate::display::{DisplayOptions, Draw, InsertMark, page_display};
        use wordcraft_doc::props::TextDirection;
        use wordcraft_doc::{CharProps, Document, Paragraph, Revision, RevisionKind, para_block};
        let mut d = Document::new();
        d.revisions.push(Revision { kind: RevisionKind::Insert, author: "Ada".into(), date: String::new(), move_name: None, date_utc: None });
        let cp = CharProps { outline: Some(true), size: Some(20.0), ins: Some(0), ..Default::default() };
        d.body = vec![para_block(Paragraph::with_text("Inserted", cp))];
        let mut opts = DisplayOptions { markup: true, ..Default::default() };
        opts.revisions.insert_mark = InsertMark::Bold;
        let arts = |d: &Document, opts: &DisplayOptions| {
            let l = crate::layout(d, &mut crate::LayoutCache::new(), &crate::LayoutOptions::default());
            // Turned text's draws are inside its `Draw::Turned`.
            page_display(d, &l.pages[0], opts)
                .into_iter()
                .flat_map(|x| match x {
                    Draw::Turned { items, .. } => items,
                    x => vec![x],
                })
                .filter_map(|x| match x {
                    Draw::Art { fx, .. } => fx.outline.map(|o| o.width),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(arts(&d, &opts), vec![0.5 + 20.0 * 0.03], "outlined and emboldened");
        // Top to bottom: WordArt without upright characters keeps its effects; ideographs, drawn
        // upright, are drawn from their glyphs.
        d.last_section.text_direction = TextDirection::Down;
        let fx = TextEffects { outline: Some(TextOutline::default()), ..Default::default() };
        let art = CharProps { size: Some(20.0), text_effects: Some(Box::new(fx)), ..Default::default() };
        d.body = vec![para_block(Paragraph::with_text("WordArt", art.clone()))];
        assert_eq!(arts(&d, &opts), vec![0.75], "turned WordArt keeps its effects");
        d.body = vec![para_block(Paragraph::with_text("日本語", art))];
        assert!(arts(&d, &opts).is_empty(), "upright ideographs are drawn from their glyphs");
    }

    #[test]
    fn every_bend_of_words_keeps_letters_by_their_frame() {
        crate::test_fonts();
        let frame = Rect::new(0.0, 0.0, 100.0, 50.0);
        let lines = [line(0.0, 40.0, 20.0), line(0.0, 30.0, 35.0), line(0.0, 20.0, 50.0)];
        for preset in wordcraft_doc::wordart::WARP_PRESETS {
            for adj in [None, Some(i64::MAX), Some(i64::MIN), Some(0)] {
                let mut t = TextWarp::new(preset).unwrap();
                if let Some(v) = adj {
                    ["adj", "adj1", "adj2"].iter().for_each(|n| t.set_adj(n, v));
                }
                let bend = Bend::new(&t, frame, frame, &lines);
                assert_eq!(bend.is_none(), preset == "textNoShape", "{preset}");
                let Some(bend) = bend else { continue };
                let b = bend.bender();
                for (i, l) in lines.iter().enumerate() {
                    for (x, y) in [(l.extent.0, l.baseline - 10.0), (l.extent.1, l.baseline), (f64::NAN, l.baseline)] {
                        let p = b.map(i, None, Point::new(x, y));
                        assert!(x.is_nan() || (-60.0..=160.0).contains(&p.x) && (-60.0..=110.0).contains(&p.y), "{preset} {adj:?} {p:?}");
                    }
                }
            }
        }
        assert!(Bend::new(&TextWarp::new("textCanUp").unwrap(), frame, frame, &[]).is_none());
    }

    #[test]
    fn lines_cover_what_the_page_draws() {
        crate::test_fonts();
        use crate::display::Stroke as S;
        let area = |s| line_path((0.0, 0.0, 60.0, 0.0), 1.0, s).area().abs();
        assert!((area(S::Solid) - 60.0).abs() < 1e-6 && (area(S::Double) - 72.0).abs() < 1e-3);
        assert!(area(S::Dotted) < area(S::Dashed) && area(S::Dashed) < area(S::Solid));
        assert!(!line_path((0.0, 0.0, 60.0, 0.0), 1.0, S::Wave).elements().is_empty());
        assert!(line_path((0.0, 0.0, f32::NAN, 0.0), 1.0, S::Solid).elements().is_empty());
    }
}
