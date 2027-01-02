//! TagCraft: what the parts of a chart are drawn with: lines with their widths and dashes, fills
//! that run from colour to colour or have a pattern, and letters as the file sets them.
//!
//! A chart's items have paths of one colour only, so a gradient is drawn as strips laid one over
//! the other and a hatch as lines cut to the shape. What isn't wholly solid, pictures and shadows go
//! on a film ([`super::film`]).

use std::sync::Arc;

use craft_wordmodel::effects::ShapeEffects;
use super::film::Light;
use craft_wordmodel::fill::{Fill, Gradient, GradientKind, PathShape};

use super::canvas::{Rect, fill, stroke};
use super::film::{self, Lie, Picture};
use super::{El, GraphicItem, LINE, PathSeg, Rgb, TEXT, TextAlign, fill_colour, int, measure};
use crate::read::drawing_color;

/// Most strips one gradient is drawn in.
const MAX_STRIPS: usize = 48;
/// More shapes than this in one chart are drawn in their gradient's main colour.
const MAX_PAINTED: usize = 1000;
/// Most lines one hatched shape is drawn with.
const MAX_HATCH: usize = 400;
/// How far above the middle of its line Word has a line of letters, for their size.
const UP: f32 = 0.1;
/// Most pieces a line that runs from colour to colour is drawn in.
const MAX_PIECES: usize = 200;
/// Most dashes one line is cut into.
const MAX_DASHES: usize = 4000;

/// A line: its colour, width in points and dashes (lengths in points, on and off in turn).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ink {
    pub(super) color: Rgb,
    pub(super) w: f32,
    pub(super) dash: Vec<f32>,
    /// How solid it is, 0 to 1.
    pub(super) alpha: f32,
    /// Its shadow and glow.
    pub(super) fx: Option<Arc<Light>>,
    /// The colours it runs through.
    pub(super) run: Option<Arc<Gradient>>,
}

impl Ink {
    pub(super) fn new(color: Rgb, w: f32) -> Ink {
        Ink { color, w, dash: Vec::new(), alpha: 1.0, fx: None, run: None }
    }

    /// The line `sp` (a `c:spPr`) gives, in `color` and `w` points where it doesn't say; `None`
    /// when it says there is none.
    pub(super) fn of(sp: Option<&El>, theme: &[Rgb], color: Rgb, w: f32) -> Option<Ink> {
        let Some(ln) = sp.and_then(|p| p.child("a:ln")) else { return Some(Ink::new(color, w)) };
        if ln.child("a:noFill").is_some() {
            return None;
        }
        let w = ln.attr("w").and_then(|v| measure(v, 12_700.0)).unwrap_or(w).clamp(0.0, 20.0);
        let clear = ln.child("a:solidFill").and_then(|f| drawing_color::color_alpha(f, theme, None)).map_or(0.0, |c| c.1);
        let run = ln.child("a:gradFill").and_then(|f| match drawing_color::fill(f, theme, None)? {
            Fill::Gradient(g) => Some(g),
            Fill::Solid { .. } => None,
        });
        Some(Ink { color: fill_colour(ln, theme).unwrap_or(color), dash: dashes(ln, w), alpha: 1.0 - clear / 100.0, run, ..Ink::new(color, w) })
    }

    /// The line `sp` gives, only when it gives a colour of its own.
    pub(super) fn given(sp: Option<&El>, theme: &[Rgb]) -> Option<Ink> {
        let ln = sp?.child("a:ln")?;
        fill_colour(ln, theme)?;
        Ink::of(sp, theme, Rgb::BLACK, 0.75)
    }

    /// The line with the shadow and glow `sp` gives what it draws.
    pub(super) fn lit(self, sp: Option<&El>, theme: &[Rgb]) -> Ink {
        Ink { fx: film::effects(sp, theme), ..self }
    }

    pub(super) fn draw(&self, out: &mut Vec<GraphicItem>, segs: Vec<PathSeg>) {
        let segs = if self.dash.is_empty() { segs } else { dashed(&segs, &self.dash) };
        if let Some(fx) = self.fx.as_ref().filter(|_| !segs.is_empty()) {
            film::behind(out, &segs, &fx.round, Some(self.w));
        }
        if let Some(g) = &self.run
            && self.run_through(out, &segs, g)
        {
            return;
        }
        if self.alpha < 0.999 && !segs.is_empty() && film::stroke(out, &segs, self.color, self.alpha, self.w) {
            return;
        }
        stroke(out, segs, self.color, self.w);
    }

    /// Draws `segs` in short pieces, each in the colour the gradient `g` has there. Whether it did.
    fn run_through(&self, out: &mut Vec<GraphicItem>, segs: &[PathSeg], g: &Gradient) -> bool {
        let lines = flatten(segs);
        let all: Vec<(f32, f32)> = lines.iter().flatten().copied().collect();
        let (x0, y0, x1, y1) = bounds(&all);
        let half = self.w.max(0.1) / 2.0;
        let Some(shade) = shaded(&super::canvas::rect_segs(x0 - half, y0 - half, x1 + half, y1 + half), g) else { return false };
        let long: f32 = lines.iter().flat_map(|l| l.windows(2)).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum();
        if !long.is_finite() || all.len() > MAX_PIECES {
            return false;
        }
        let step = (long / MAX_PIECES as f32).max(2.0);
        for pair in lines.iter().flat_map(|l| l.windows(2)) {
            let (a, b) = (pair[0], pair[1]);
            let n = ((b.0 - a.0).hypot(b.1 - a.1) / step).ceil().max(1.0);
            let at = |k: f32| (a.0 + (b.0 - a.0) * k / n, a.1 + (b.1 - a.1) * k / n);
            for k in 0..n as usize {
                let (p, mid, q) = (at(k as f32), at(k as f32 + 0.5), at(k as f32 + 1.0));
                let (color, solid) = shade(mid.0, mid.1);
                let piece = vec![PathSeg::Move(p.0, p.1), PathSeg::Line(q.0, q.1)];
                if solid * self.alpha > 0.999 || !film::stroke(out, &piece, color, solid * self.alpha, self.w) {
                    stroke(out, piece, color, self.w);
                }
            }
        }
        true
    }
}

/// The dashes of an `a:ln`, points (ECMA-376 Part 1 §20.1.10.48, in line widths).
pub(super) fn dashes(ln: &El, w: f32) -> Vec<f32> {
    let of = |name: &str| -> &'static [f32] {
        match name {
            "dot" => &[1.0, 3.0],
            "sysDot" => &[1.0, 1.0],
            "dash" => &[4.0, 3.0],
            "sysDash" => &[3.0, 1.0],
            "lgDash" => &[8.0, 3.0],
            "dashDot" => &[4.0, 3.0, 1.0, 3.0],
            "lgDashDot" => &[8.0, 3.0, 1.0, 3.0],
            "lgDashDotDot" => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
            "sysDashDot" => &[3.0, 1.0, 1.0, 1.0],
            "sysDashDotDot" => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            _ => &[],
        }
    };
    ln.child("a:prstDash").and_then(|d| d.attr("val")).map(|v| of(v).iter().map(|d| d * w.max(0.5)).collect()).unwrap_or_default()
}

/// The points of a path, one list for each of its pieces; curves in short straight steps.
pub(super) fn flatten(segs: &[PathSeg]) -> Vec<Vec<(f32, f32)>> {
    const STEPS: usize = 12;
    let mut out: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut start = (0.0, 0.0);
    for s in segs {
        match *s {
            PathSeg::Move(x, y) => {
                start = (x, y);
                out.push(vec![start]);
            }
            PathSeg::Line(x, y) => {
                if let Some(l) = out.last_mut() {
                    l.push((x, y));
                }
            }
            PathSeg::Cubic(ax, ay, bx, by, x, y) => {
                if let Some(l) = out.last_mut()
                    && let Some(&(px, py)) = l.last()
                {
                    for k in 1..=STEPS {
                        let t = k as f32 / STEPS as f32;
                        let u = 1.0 - t;
                        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        l.push((a * px + b * ax + c * bx + d * x, a * py + b * ay + c * by + d * y));
                    }
                }
            }
            PathSeg::Close => {
                if let Some(l) = out.last_mut() {
                    l.push(start);
                }
            }
        }
    }
    out
}

/// `segs` cut into dashes.
fn dashed(segs: &[PathSeg], dash: &[f32]) -> Vec<PathSeg> {
    if dash.iter().any(|d| !(d.is_finite() && *d > 0.0)) {
        return segs.to_vec();
    }
    let mut out = Vec::new();
    for line in flatten(segs) {
        let (mut k, mut left) = (0, dash[0]);
        let mut pieces = 0;
        let Some(&first) = line.first() else { continue };
        out.push(PathSeg::Move(first.0, first.1));
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            if !(len.is_finite() && len > 0.0) {
                continue;
            }
            let mut at = 0.0;
            while len - at > left && pieces < MAX_DASHES {
                at += left;
                let p = (a.0 + (b.0 - a.0) * at / len, a.1 + (b.1 - a.1) * at / len);
                out.push(if k % 2 == 0 { PathSeg::Line(p.0, p.1) } else { PathSeg::Move(p.0, p.1) });
                k = (k + 1) % dash.len();
                left = dash[k];
                pieces += 1;
            }
            left -= len - at;
            if k % 2 == 0 {
                out.push(PathSeg::Line(b.0, b.1));
            }
        }
    }
    out
}

/// A fill that isn't one colour.
#[derive(Clone, Debug)]
pub(super) enum Paint {
    Gradient(Arc<Gradient>),
    /// Lines (degrees, points apart, points thick) in `fore` over `back`.
    Hatch { fore: Rgb, back: Rgb, lines: Vec<(f32, f32, f32)> },
    /// A pattern of dots, as the colour they make together.
    Mixed(Rgb),
    /// One colour, so solid (0 to 1).
    Clear(Rgb, f32),
    Picture(Arc<Picture>, Pile),
    /// A shadow, a glow, soft or raised edges, of the fill (`None`: the one colour the shape would have).
    Lit(Arc<Light>, Option<Arc<Paint>>),
    /// A gradient on one piece of something larger, which reaches over all of it: left, top, right,
    /// bottom.
    Part(Arc<Gradient>, (f32, f32, f32, f32)),
}

/// How a picture fills a bar (`c:pictureOptions`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Pile {
    /// As its own fill says.
    #[default]
    No,
    /// One on the other, in its own shape.
    Up,
    /// One on the other, each as high as so much of the value axis.
    Each(f64),
}

impl Paint {
    /// The fill of a `c:spPr` that isn't just one colour; `None` for a plain fill or none.
    pub(super) fn of(sp: Option<&El>, theme: &[Rgb]) -> Option<Paint> {
        let own = Paint::bare(sp, theme);
        match film::effects(sp, theme) {
            Some(fx) => Some(Paint::Lit(fx, own.map(Arc::new))),
            None => own,
        }
    }

    /// The colour to draw it in where only one can be.
    pub(super) fn main(&self) -> Option<Rgb> {
        match self {
            Paint::Gradient(g) | Paint::Part(g, _) => Some(Fill::Gradient(g.clone()).main_color()),
            Paint::Hatch { fore, back, .. } => Some(mix(*fore, *back, 0.5)),
            Paint::Mixed(c) | Paint::Clear(c, _) => Some(*c),
            Paint::Picture(p, _) => Some(p.main),
            Paint::Lit(_, p) => p.as_ref().and_then(|p| p.main()),
        }
    }

    /// The colour a fade ends in.
    pub(super) fn end(&self) -> Option<Rgb> {
        match self {
            Paint::Gradient(g) | Paint::Part(g, _) => g.stops.iter().max_by(|a, b| a.pos.total_cmp(&b.pos)).map(|s| s.color),
            Paint::Lit(_, p) => p.as_ref()?.end(),
            _ => None,
        }
    }

    /// Whether it is a picture.
    pub(super) fn pictured(&self) -> bool {
        matches!(self, Paint::Picture(..)) || matches!(self, Paint::Lit(_, Some(p)) if p.pictured())
    }

    /// How solid it is all over.
    pub(super) fn solid(&self) -> f32 {
        match self {
            Paint::Clear(_, a) => *a,
            Paint::Gradient(g) => 1.0 - g.stops.iter().map(|s| s.transparency).sum::<f32>() / g.stops.len().max(1) as f32 / 100.0,
            Paint::Lit(_, Some(p)) => p.solid(),
            _ => 1.0,
        }
    }

    /// The paint with its picture, if it is one, put on bars as `pile` says.
    pub(super) fn piled(self, pile: Pile) -> Paint {
        match self {
            Paint::Picture(p, _) => Paint::Picture(p, pile),
            Paint::Lit(fx, Some(p)) => Paint::Lit(fx, Some(Arc::new((*p).clone().piled(pile)))),
            other => other,
        }
    }

    /// What it is on a side of a solid that is in another light: each of its colours as `light`
    /// makes it. How see-through it is, is the solid's as a whole.
    pub(super) fn toned(&self, light: &dyn Fn(Rgb) -> Rgb) -> Option<Paint> {
        match self {
            Paint::Gradient(g) => {
                let mut g = (**g).clone();
                g.stops.iter_mut().for_each(|s| (s.color, s.transparency) = (light(s.color), 0.0));
                Some(Paint::Gradient(Arc::new(g)))
            }
            Paint::Hatch { fore, back, lines } => Some(Paint::Hatch { fore: light(*fore), back: light(*back), lines: lines.clone() }),
            Paint::Lit(_, Some(p)) => p.toned(light),
            _ => None,
        }
    }

    /// The paint for one piece of something round or long that reaches over `whole`.
    pub(super) fn part(self, whole: (f32, f32, f32, f32)) -> Paint {
        match self {
            Paint::Gradient(g) => Paint::Part(g, whole),
            other => other,
        }
    }

    /// The paint alone, without any effect.
    pub(super) fn flat(self) -> Option<Paint> {
        match self {
            Paint::Lit(_, own) => own.map(|p| (*p).clone()),
            other => Some(other),
        }
    }

    /// The paint with `fill` where it has effects alone.
    pub(super) fn filled_by(self, fill: impl FnOnce() -> Option<Paint>) -> Paint {
        match self {
            Paint::Lit(fx, None) => Paint::Lit(fx, fill().map(Arc::new)),
            other => other,
        }
    }

    /// The effects it has.
    pub(super) fn light(&self) -> Option<&Arc<Light>> {
        match self {
            Paint::Lit(light, _) => Some(light),
            _ => None,
        }
    }

    /// The paint without its shadow and glow, and those.
    pub(super) fn unlit(self) -> (Option<Paint>, Option<Arc<Light>>) {
        match self {
            Paint::Lit(fx, own) => match fx.round.soft_edge.is_some() || fx.raised.is_some() {
                true => {
                    let round = ShapeEffects { shadow: None, glow: None, ..fx.round.clone() };
                    (Some(Paint::Lit(Arc::new(Light { round, raised: fx.raised }), own)), Some(fx))
                }
                false => (own.map(|p| (*p).clone()), Some(fx)),
            },
            other => (Some(other), None),
        }
    }

    /// A theme's fill style in `color`; `None` when that is all it is.
    pub(super) fn themed(style: &El, theme: &[Rgb], color: Rgb) -> Option<Paint> {
        match drawing_color::fill(style, theme, Some((color, 0.0)))? {
            Fill::Gradient(g) => Some(Paint::Gradient(g)),
            Fill::Solid { color: own, .. } => (own != color).then_some(Paint::Mixed(own)),
        }
    }

    fn bare(sp: Option<&El>, theme: &[Rgb]) -> Option<Paint> {
        let f = sp?.els().find(|c| matches!(c.name.as_str(), "a:solidFill" | "a:gradFill" | "a:pattFill" | "a:noFill" | "a:blipFill"))?;
        match f.name.as_str() {
            "a:gradFill" => match drawing_color::fill(f, theme, None)? {
                Fill::Gradient(g) => Some(Paint::Gradient(g)),
                Fill::Solid { color, transparency } => (transparency > 0.0).then_some(Paint::Clear(color, 1.0 - transparency / 100.0)),
            },
            "a:solidFill" => {
                let (color, clear) = drawing_color::color_alpha(f, theme, None)?;
                (clear > 0.0).then_some(Paint::Clear(color, 1.0 - clear / 100.0))
            }
            "a:blipFill" => Picture::of(f).map(|p| Paint::Picture(Arc::new(p), Pile::No)),
            "a:pattFill" => {
                let fore = f.child("a:fgClr").and_then(|c| drawing_color::color(c, theme)).unwrap_or(Rgb::BLACK);
                let back = f.child("a:bgClr").and_then(|c| drawing_color::color(c, theme)).unwrap_or(Rgb::WHITE);
                Some(pattern(f.attr("prst").unwrap_or("pct50"), fore, back))
            }
            _ => None,
        }
    }
}

/// Preset pattern `name`: those of lines as lines, those of dots as the colour they make.
fn pattern(name: &str, fore: Rgb, back: Rgb) -> Paint {
    // Word's patterns are 8 dots of 0.75 pt across: a line every 8 is 6 pt from the next.
    let lines: Vec<(f32, f32, f32)> = match name {
        "horz" => vec![(0.0, 6.0, 0.75)],
        "vert" => vec![(90.0, 6.0, 0.75)],
        "ltHorz" => vec![(0.0, 3.0, 0.75)],
        "ltVert" => vec![(90.0, 3.0, 0.75)],
        "dkHorz" => vec![(0.0, 3.0, 1.5)],
        "dkVert" => vec![(90.0, 3.0, 1.5)],
        "narHorz" => vec![(0.0, 1.5, 0.75)],
        "narVert" => vec![(90.0, 1.5, 0.75)],
        "cross" | "lgGrid" => vec![(0.0, 6.0, 0.75), (90.0, 6.0, 0.75)],
        "smGrid" => vec![(0.0, 3.0, 0.75), (90.0, 3.0, 0.75)],
        "dnDiag" => vec![(45.0, 4.24, 0.75)],
        "upDiag" => vec![(-45.0, 4.24, 0.75)],
        "ltDnDiag" => vec![(45.0, 2.12, 0.53)],
        "ltUpDiag" => vec![(-45.0, 2.12, 0.53)],
        "dkDnDiag" => vec![(45.0, 2.12, 1.06)],
        "dkUpDiag" => vec![(-45.0, 2.12, 1.06)],
        "wdDnDiag" => vec![(45.0, 4.24, 1.6)],
        "wdUpDiag" => vec![(-45.0, 4.24, 1.6)],
        "diagCross" | "openDmnd" | "trellis" => vec![(45.0, 4.24, 0.75), (-45.0, 4.24, 0.75)],
        _ => Vec::new(),
    };
    if !lines.is_empty() {
        return Paint::Hatch { fore, back, lines };
    }
    let share = name.strip_prefix("pct").and_then(|p| p.parse::<f32>().ok()).unwrap_or(match name {
        "dotGrid" | "dotDmnd" | "divot" | "dashHorz" | "dashVert" | "dashDnDiag" | "dashUpDiag" => 12.0,
        "smConfetti" | "horzBrick" | "diagBrick" | "shingle" | "wave" | "zigZag" => 25.0,
        "weave" | "lgConfetti" | "solidDmnd" => 40.0,
        _ => 50.0,
    });
    Paint::Mixed(mix(back, fore, (share / 100.0).clamp(0.0, 1.0)))
}

/// The colour `t` of the way from `a` to `b`.
pub(super) fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round().clamp(0.0, 255.0) as u8;
    Rgb(ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

/// `segs` filled in `color`, or with `paint` when there is one. `many` is how many shapes the chart
/// has: past [`MAX_PAINTED`] each takes its paint's main colour.
pub(super) fn fill_with(out: &mut Vec<GraphicItem>, segs: Vec<PathSeg>, color: Rgb, paint: Option<&Paint>, many: usize) {
    if segs.is_empty() {
        return;
    }
    match paint {
        None => fill(out, segs, color),
        Some(Paint::Mixed(c)) => fill(out, segs, *c),
        Some(Paint::Clear(_, solid)) if *solid < 0.002 => {}
        Some(Paint::Clear(c, solid)) => {
            if !film::fill(out, &segs, *c, *solid) {
                fill(out, segs, *c);
            }
        }
        Some(Paint::Lit(fx, own)) if many <= MAX_PAINTED => {
            film::behind(out, &segs, &fx.round, None);
            match fx.round.soft_edge.filter(|r| *r > 0.0) {
                Some(soft) if soft_fill(out, &segs, color, own.as_deref(), soft) => {}
                _ => {
                    fill_with(out, segs.clone(), color, own.as_deref(), many);
                    film::raised(out, &segs, fx);
                }
            }
        }
        Some(Paint::Lit(_, own)) => fill_with(out, segs, color, own.as_deref(), many),
        Some(Paint::Picture(p, pile)) => {
            if many > MAX_PAINTED || !picture(out, &segs, p, *pile, 0.0) {
                fill(out, segs, p.main);
            }
        }
        Some(Paint::Gradient(g)) if many <= MAX_PAINTED => {
            // Strips follow one outline: a shape with holes is drawn in dots too.
            let clear = g.stops.iter().any(|s| s.transparency > 0.0) || flatten(&segs).len() > 1;
            if !clear || !shaded(&segs, g).is_some_and(|shade| film::dotted(out, &segs, &shade, 2.0, 0.0)) {
                gradient(out, &segs, g, color, None);
            }
        }
        Some(Paint::Part(g, whole)) => gradient(out, &segs, g, color, Some(*whole)),
        Some(Paint::Gradient(g)) => fill(out, segs, Fill::Gradient(g.clone()).main_color()),
        Some(Paint::Hatch { fore, back, lines }) => {
            let rings = flatten(&segs);
            fill(out, segs, *back);
            if many <= MAX_PAINTED {
                for (turn, apart, thick) in lines {
                    stroke(out, hatch(&rings, *turn, *apart), *fore, *thick);
                }
            }
        }
    }
}

fn picture(out: &mut Vec<GraphicItem>, segs: &[PathSeg], p: &Picture, pile: Pile, soft: f32) -> bool {
    match pile {
        Pile::No => p.fill(out, segs, None, None, soft),
        Pile::Up => p.fill(out, segs, Some(Lie::Stack), None, soft),
        Pile::Each(v) => p.fill(out, segs, Some(Lie::Stack), Some((v * film::unit()) as f32), soft),
    }
}

/// `segs` filled with its outer `soft` points fading away.
fn soft_fill(out: &mut Vec<GraphicItem>, segs: &[PathSeg], color: Rgb, paint: Option<&Paint>, soft: f32) -> bool {
    match paint {
        Some(Paint::Gradient(g)) => shaded(segs, g).is_some_and(|shade| film::dotted(out, segs, &shade, 2.0, soft)),
        Some(Paint::Picture(p, pile)) => picture(out, segs, p, *pile, soft),
        Some(Paint::Clear(c, solid)) => film::dotted(out, segs, &|_, _| (*c, *solid), 2.0, soft),
        Some(Paint::Lit(..)) => false,
        other => {
            let color = other.and_then(Paint::main).unwrap_or(color);
            film::dotted(out, segs, &|_, _| (color, 1.0), 2.0, soft)
        }
    }
}

/// The colour of gradient `g` over `segs` at every point, and how solid it is there.
fn shaded<'a>(segs: &[PathSeg], g: &'a Gradient) -> Option<impl Fn(f32, f32) -> (Rgb, f32) + use<'a>> {
    let ring: Vec<(f32, f32)> = flatten(segs).into_iter().flatten().collect();
    let (x0, y0, x1, y1) = bounds(&ring);
    if ring.len() < 3 || !(x1 > x0 && y1 > y0) || g.stops.len() < 2 {
        return None;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
    Some(move |x: f32, y: f32| {
        let t = match g.kind {
            GradientKind::Linear { angle, .. } => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let along = |p: (f32, f32)| p.0 * cos + p.1 * sin;
                let ends = corners.map(along);
                let (lo, hi) = (ends.iter().copied().fold(f32::INFINITY, f32::min), ends.iter().copied().fold(f32::NEG_INFINITY, f32::max));
                (along((x, y)) - lo) / (hi - lo)
            }
            GradientKind::Path { shape, focus } => {
                let (l, u, r, d) = (x0 + w * focus[0] / 100.0, y0 + h * focus[1] / 100.0, x1 - w * focus[2] / 100.0, y1 - h * focus[3] / 100.0);
                let mid = ((l + r) / 2.0, (u + d) / 2.0);
                if shape == PathShape::Circle {
                    let far = |p: (f32, f32)| (p.0 - mid.0).hypot(p.1 - mid.1);
                    far((x, y)) / corners.map(far).into_iter().fold(0.0, f32::max)
                } else {
                    let part = |from: f32, to: f32, v: f32| if (to - from).abs() < 1e-3 { 0.0 } else { (v - from) / (to - from) };
                    part(l, x0, x).max(part(r, x1, x)).max(part(u, y0, y)).max(part(d, y1, y))
                }
            }
        };
        let p = t.clamp(0.0, 1.0) * 100.0;
        let k = g.stops.iter().position(|s| s.pos >= p).unwrap_or(g.stops.len() - 1);
        let (a, b) = (&g.stops[k.saturating_sub(1)], &g.stops[k]);
        let t = if b.pos - a.pos <= 0.0 { 1.0 } else { ((p - a.pos) / (b.pos - a.pos)).clamp(0.0, 1.0) };
        (mix(a.color, b.color, t), 1.0 - (a.transparency + (b.transparency - a.transparency) * t) / 100.0)
    })
}

/// The smallest rectangle round `pts` as (x0, y0, x1, y1).
fn bounds(pts: &[(f32, f32)]) -> (f32, f32, f32, f32) {
    pts.iter().fold((f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY), |b, p| {
        (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
    })
}

/// Lines `apart` points from each other, turned `turn` degrees, inside the polygons `rings`.
fn hatch(rings: &[Vec<(f32, f32)>], turn: f32, apart: f32) -> Vec<PathSeg> {
    let (sin, cos) = turn.to_radians().sin_cos();
    // Along the lines, and across them.
    let turned = |ring: &Vec<(f32, f32)>| -> Vec<(f32, f32)> { ring.iter().map(|p| (p.0 * cos + p.1 * sin, p.1 * cos - p.0 * sin)).collect() };
    let flat: Vec<Vec<(f32, f32)>> = rings.iter().filter(|r| r.len() >= 3).map(turned).collect();
    let (_, lo, _, hi) = bounds(&flat.concat());
    if !(lo.is_finite() && hi.is_finite()) {
        return Vec::new();
    }
    let mut segs = Vec::new();
    let mut y = (lo / apart).ceil() * apart;
    for _ in 0..MAX_HATCH {
        if y > hi {
            break;
        }
        let sides = flat.iter().flat_map(|r| (0..r.len()).map(move |k| (r[k], r[(k + 1) % r.len()])));
        let mut cuts: Vec<f32> =
            sides.filter(|(a, b)| (a.1 <= y) != (b.1 <= y)).map(|(a, b)| a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1)).collect();
        cuts.sort_by(f32::total_cmp);
        for c in cuts.chunks_exact(2) {
            segs.push(PathSeg::Move(c[0] * cos - y * sin, c[0] * sin + y * cos));
            segs.push(PathSeg::Line(c[1] * cos - y * sin, c[1] * sin + y * cos));
        }
        y += apart;
    }
    segs
}

/// The part of polygon `ring` where `inside` is not negative.
pub(super) fn cut(ring: &[(f32, f32)], inside: impl Fn((f32, f32)) -> f32) -> Vec<(f32, f32)> {
    let Some(&last) = ring.last() else { return Vec::new() };
    let mut out = Vec::with_capacity(ring.len() + 2);
    let mut prev = last;
    for &p in ring {
        let (a, b) = (inside(prev), inside(p));
        if (a >= 0.0) != (b >= 0.0) {
            let t = a / (a - b);
            out.push((prev.0 + t * (p.0 - prev.0), prev.1 + t * (p.1 - prev.1)));
        }
        if b >= 0.0 {
            out.push(p);
        }
        prev = p;
    }
    out
}

pub(super) fn ring_segs(ring: &[(f32, f32)]) -> Vec<PathSeg> {
    let mut segs: Vec<PathSeg> = ring.iter().enumerate().map(|(k, p)| if k == 0 { PathSeg::Move(p.0, p.1) } else { PathSeg::Line(p.0, p.1) }).collect();
    segs.push(PathSeg::Close);
    segs
}

/// `segs` filled with a gradient: strips from its start to its end, each laid over the rest of the
/// shape, so no line shows between them. It reaches over `whole` when `segs` is a piece of that.
fn gradient(out: &mut Vec<GraphicItem>, segs: &[PathSeg], g: &Gradient, color: Rgb, whole: Option<(f32, f32, f32, f32)>) {
    let ring = flatten(segs).into_iter().next().unwrap_or_default();
    let (x0, y0, x1, y1) = whole.unwrap_or_else(|| bounds(&ring));
    if ring.len() < 3 || !(x1 > x0 && y1 > y0) || g.stops.len() < 2 {
        return fill(out, segs.to_vec(), color);
    }
    let at = |t: f32| -> Rgb {
        let p = t * 100.0;
        let k = g.stops.iter().position(|s| s.pos >= p).unwrap_or(g.stops.len() - 1);
        let (a, b) = (&g.stops[k.saturating_sub(1)], &g.stops[k]);
        if b.pos - a.pos <= 0.0 { b.color } else { mix(a.color, b.color, ((p - a.pos) / (b.pos - a.pos)).clamp(0.0, 1.0)) }
    };
    let far = |a: Rgb, b: Rgb| [a.0.abs_diff(b.0), a.1.abs_diff(b.1), a.2.abs_diff(b.2)].into_iter().max().unwrap_or(0) as usize;
    let change: usize = g.stops.windows(2).map(|w| far(w[0].color, w[1].color)).sum();
    // Steps show in something large.
    let large = (x1 - x0).hypot(y1 - y0) > 150.0;
    let n = if large { change.clamp(2, 2 * MAX_STRIPS) } else { (change / 5).clamp(2, MAX_STRIPS) };
    match g.kind {
        GradientKind::Linear { angle, .. } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let along = |p: (f32, f32)| p.0 * cos + p.1 * sin;
            let ends = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(along);
            let (lo, hi) = (ends.iter().copied().fold(f32::INFINITY, f32::min), ends.iter().copied().fold(f32::NEG_INFINITY, f32::max));
            // The strips a piece of something larger lies in.
            let strip = |v: f32| (((v - lo) / (hi - lo) * n as f32).floor().max(0.0) as usize).min(n - 1);
            let near = ring.iter().map(|p| along(*p)).fold(f32::INFINITY, f32::min);
            let far = ring.iter().map(|p| along(*p)).fold(f32::NEG_INFINITY, f32::max);
            let first = strip(near);
            fill(out, segs.to_vec(), at((first as f32 + 0.5) / n as f32));
            for k in first + 1..=strip(far) {
                let from = lo + (hi - lo) * k as f32 / n as f32;
                let part = cut(&ring, |p| along(p) - from);
                if part.len() >= 3 {
                    fill(out, ring_segs(&part), at((k as f32 + 0.5) / n as f32));
                }
            }
        }
        GradientKind::Path { shape, focus } => {
            let (w, h) = (x1 - x0, y1 - y0);
            let inner = (x0 + w * focus[0] / 100.0, y0 + h * focus[1] / 100.0, x1 - w * focus[2] / 100.0, y1 - h * focus[3] / 100.0);
            let mid = ((inner.0 + inner.2) / 2.0, (inner.1 + inner.3) / 2.0);
            let reach = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().map(|p| (p.0 - mid.0).hypot(p.1 - mid.1)).fold(0.0, f32::max);
            fill(out, segs.to_vec(), at(1.0 - 0.5 / n as f32));
            for k in (0..n - 1).rev() {
                let t = (k + 1) as f32 / n as f32;
                let part = if shape == PathShape::Circle {
                    // Every side of a many-sided ring round the middle cuts the shape once.
                    let sides = if large { 90 } else { 32 };
                    (0..sides).fold(ring.clone(), |r, j| {
                        let (sin, cos) = (j as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
                        cut(&r, |p| reach * t - (p.0 - mid.0) * cos - (p.1 - mid.1) * sin)
                    })
                } else {
                    let to = |a: f32, b: f32| a + (b - a) * t;
                    let (l, u, r, d) = (to(inner.0, x0), to(inner.1, y0), to(inner.2, x1), to(inner.3, y1));
                    let part = cut(&ring, |p| p.0 - l);
                    let part = cut(&part, |p| p.1 - u);
                    let part = cut(&part, |p| r - p.0);
                    cut(&part, |p| d - p.1)
                };
                if part.len() >= 3 {
                    fill(out, ring_segs(&part), at((k as f32 + 0.5) / n as f32));
                }
            }
        }
    }
}

/// How the file sets letters; each `None` that it doesn't say.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextFmt {
    pub(super) size: Option<f32>,
    pub(super) color: Option<Rgb>,
    pub(super) bold: Option<bool>,
    pub(super) font: Option<String>,
    pub(super) italic: Option<bool>,
    pub(super) under: Option<bool>,
    pub(super) strike: Option<bool>,
    /// How solid the colour is.
    pub(super) alpha: f32,
    pub(super) art: Option<Arc<Art>>,
}

/// What letters have beside one colour.
#[derive(Clone, Debug)]
pub(super) struct Art {
    pub(super) light: Option<Arc<Light>>,
    pub(super) paint: Option<Paint>,
    /// The line round them.
    pub(super) edge: Option<Ink>,
}

impl PartialEq for Art {
    fn eq(&self, other: &Art) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Art {
    /// The art of an `a:rPr`.
    fn of(r: &El, theme: &[Rgb]) -> Option<Arc<Art>> {
        let paint = Paint::bare(Some(r), theme).filter(|p| !matches!(p, Paint::Clear(..)));
        let light = film::effects(Some(r), theme).filter(|l| l.casts());
        let edge = Ink::given(Some(r), theme);
        (paint.is_some() || light.is_some() || edge.is_some()).then(|| Arc::new(Art { light, paint, edge }))
    }
}

impl Default for TextFmt {
    fn default() -> TextFmt {
        TextFmt { size: None, color: None, bold: None, font: None, italic: None, under: None, strike: None, alpha: 1.0, art: None }
    }
}

impl TextFmt {
    /// The letters of a `c:txPr` or `c:rich`: its first run's, over its paragraph's.
    pub(super) fn of(e: Option<&El>, theme: &[Rgb]) -> TextFmt {
        let Some(e) = e else { return TextFmt::default() };
        let read = |name: &str| {
            e.find(name).map(|r| TextFmt {
                size: r.attr("sz").and_then(int).map(|v| (v as f32 / 100.0).clamp(4.0, 96.0)),
                color: fill_colour(r, theme),
                bold: r.attr("b").map(|b| matches!(b, "1" | "true")),
                font: r
                    .child("a:latin")
                    .and_then(|l| l.attr("typeface"))
                    .filter(|t| !t.is_empty() && t.chars().count() <= 100)
                    .and_then(|t| if t.starts_with("+mj") { film::heading_font() } else { Some(t.to_string()).filter(|_| !t.starts_with('+')) }),
                italic: r.attr("i").map(|b| matches!(b, "1" | "true")),
                under: r.attr("u").map(|u| u != "none"),
                strike: r.attr("strike").map(|u| u != "noStrike"),
                alpha: r.child("a:solidFill").and_then(|f| drawing_color::color_alpha(f, theme, None)).map_or(1.0, |c| 1.0 - c.1 / 100.0),
                art: Art::of(r, theme),
            })
        };
        read("a:rPr").unwrap_or_default().over(&read("a:defRPr").unwrap_or_default())
    }

    /// These letters, and `under`'s where these don't say.
    pub(super) fn over(&self, under: &TextFmt) -> TextFmt {
        TextFmt {
            size: self.size.or(under.size),
            color: self.color.or(under.color),
            bold: self.bold.or(under.bold),
            font: self.font.clone().or_else(|| under.font.clone()),
            italic: self.italic.or(under.italic),
            under: self.under.or(under.under),
            strike: self.strike.or(under.strike),
            alpha: if self.color.is_some() { self.alpha } else { under.alpha },
            art: self.art.clone().or_else(|| under.art.clone()),
        }
    }

    /// `face` with what these letters say in its place.
    pub(super) fn on(&self, face: &Face) -> Face {
        Face {
            size: self.size.unwrap_or(face.size),
            color: self.color.unwrap_or(face.color),
            bold: self.bold.unwrap_or(face.bold),
            font: self.font.clone().or_else(|| face.font.clone()),
            italic: self.italic.unwrap_or(face.italic),
            under: self.under.unwrap_or(face.under),
            strike: self.strike.unwrap_or(face.strike),
            alpha: if self.color.is_some() { self.alpha } else { face.alpha },
            art: self.art.clone().or_else(|| face.art.clone()),
        }
    }
}

/// Letters as they are drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Face {
    pub(super) size: f32,
    pub(super) color: Rgb,
    pub(super) bold: bool,
    pub(super) font: Option<String>,
    pub(super) italic: bool,
    pub(super) under: bool,
    pub(super) strike: bool,
    pub(super) alpha: f32,
    pub(super) art: Option<Arc<Art>>,
}

impl Face {
    pub(super) fn new(size: f32) -> Face {
        Face { size, color: TEXT, bold: false, font: None, italic: false, under: false, strike: false, alpha: 1.0, art: None }
    }

    /// The height of a line.
    pub(super) fn line(&self) -> f32 {
        self.size * LINE
    }

    pub(super) fn w(&self, s: &str) -> f32 {
        film::measured(self, s).unwrap_or_else(|| super::text_w(s, self.size))
    }

    /// `s` in `rect`, turned `angle` degrees clockwise about its middle.
    pub(super) fn put(&self, out: &mut Vec<GraphicItem>, rect: Rect, s: &str, align: TextAlign, angle: f32) {
        // Word has the letters a little above the middle of their line.
        let (sin, cos) = angle.to_radians().sin_cos();
        let up = self.size * UP;
        let rect = Rect { x: rect.x + up * sin, y: rect.y - up * cos, ..rect };
        // An item's letters are upright and wholly solid.
        if (self.italic || self.under || self.strike || self.art.is_some() || self.alpha * film::solid() < 0.999) && film::text(out, self, rect.arr(), s, align, angle) {
            return;
        }
        out.push(GraphicItem::Text {
            rect: rect.arr(),
            text: s.to_string(),
            size: self.size,
            color: self.color,
            bold: self.bold,
            align,
            font: self.font.clone(),
            angle,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_wordmodel::fill::GradientFlip;
    use craft_wordmodel::wordart::GradStop;

    fn square() -> Vec<PathSeg> {
        super::super::canvas::rect_segs(0.0, 0.0, 10.0, 10.0)
    }

    fn stop(pos: f32, color: Rgb) -> GradStop {
        GradStop { pos, color, transparency: 0.0 }
    }

    #[test]
    fn a_gradient_runs_from_its_first_colour_to_its_last() {
        for kind in [
            GradientKind::Linear { angle: 90.0, scaled: false },
            GradientKind::Path { shape: PathShape::Circle, focus: [50.0; 4] },
            GradientKind::Path { shape: PathShape::Rect, focus: [50.0; 4] },
        ] {
            let stops = vec![stop(0.0, Rgb(255, 0, 0)), stop(100.0, Rgb(0, 0, 255))];
            let g = Gradient { stops, kind, tile: None, rot_with_shape: false, flip: GradientFlip::None };
            let mut out = Vec::new();
            fill_with(&mut out, square(), Rgb::BLACK, Some(&Paint::Gradient(Arc::new(g))), 1);
            let colours: Vec<Rgb> = out.iter().filter_map(|i| if let GraphicItem::Path { fill, .. } = i { *fill } else { None }).collect();
            assert!(colours.len() > 10 && colours.len() <= MAX_STRIPS, "{kind:?}: {}", colours.len());
            let (first, last) = (colours[0], colours[colours.len() - 1]);
            // A path gradient is drawn from the outside, where its last colour is.
            let (red, blue) = if matches!(kind, GradientKind::Linear { .. }) { (first, last) } else { (last, first) };
            assert!(red.0 > 240 && blue.2 > 240, "{kind:?}: {first:?} {last:?}");
        }
    }

    #[test]
    fn a_hatch_stays_inside_its_shape_and_dashes_are_as_long_as_asked() {
        for turn in [0.0, 45.0, 90.0, -45.0] {
            let ring = flatten(&square()).remove(0);
            let lines = hatch(std::slice::from_ref(&ring), turn, 3.0);
            assert!(!lines.is_empty(), "{turn}");
            for s in lines {
                let (PathSeg::Move(x, y) | PathSeg::Line(x, y)) = s else { panic!("only lines") };
                assert!((-0.01..=10.01).contains(&x) && (-0.01..=10.01).contains(&y), "{turn}: {x} {y}");
            }
        }
        let cut = dashed(&[PathSeg::Move(0.0, 0.0), PathSeg::Line(10.0, 0.0)], &[3.0, 1.0]);
        let xs: Vec<f32> = cut.iter().map(|s| if let PathSeg::Move(x, _) | PathSeg::Line(x, _) = s { *x } else { -1.0 }).collect();
        assert_eq!(xs, [0.0, 3.0, 4.0, 7.0, 8.0, 10.0]);
    }
}
