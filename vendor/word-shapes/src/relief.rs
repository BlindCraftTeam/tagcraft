//! Looks that need dots: pictures whose edges fade, shadows and glows round what is seen of a
//! see-through picture, slanted and inner shadows, and depth (bevels, thickness, and shapes seen
//! from the side, `a:scene3d` and `a:sp3d`). They are made as pictures laid behind and over the
//! shape, each with the shape's own middle, so that they turn with it.

use crate::dots;
use crate::edge::Corner;
use craft_wordmodel::connector::ShapeExtra;
use craft_wordmodel::effects::{Shadow, ShapeEffects};
use craft_wordmodel::fill::Fill;
use craft_wordmodel::freeform::{FreePath, Freeform};
use craft_wordmodel::geom::Spin;
use craft_wordmodel::para::{Float, GroupChild, InlineObject, ShapeKind};
use craft_wordmodel::picfx::PicFx;
use craft_wordmodel::props::Rgb;
use std::sync::Arc;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{Rgba, RgbaImage, imageops};

/// Most dots of one picture made here.
const MAX_DOTS: f32 = 3_000_000.0;
/// Dots to a point: of pictures at most (300 to the inch), of edges and of shadows.
const FINE: f32 = 300.0 / 72.0;
const EDGE_FINE: f32 = 3.0;
const SOFT_FINE: f32 = 1.5;
/// Most slices the thickness of a shape is drawn in.
const SLICES: f32 = 64.0;
/// Largest length taken from a file, points.
const FAR: f32 = 2_000.0;

/// A shadow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast {
    pub color: Rgb,
    /// Of 1.
    pub opacity: f32,
    pub blur: f32,
    /// How far, and where to (degrees clockwise from the right).
    pub distance: f32,
    pub angle: f32,
    pub turns: bool,
    /// How large it is, of the shape's size, and how it leans (degrees), from this point of the
    /// shape (0 to 1 across and down).
    pub scale: [f32; 2],
    pub lean: [f32; 2],
    pub from: [f32; 2],
}

impl Cast {
    /// Whether it is more than the shape moved and blurred.
    pub fn is_bent(&self) -> bool {
        self.scale != [1.0; 2] || self.lean != [0.0; 2]
    }

    /// Where it falls, in the shape's own directions.
    fn way(&self, spin: Spin) -> (f32, f32) {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let (x, y) = (within(self.distance, 0.0, FAR) * cos, within(self.distance, 0.0, FAR) * sin);
        if self.turns { (x, y) } else { spin.unapply(0.0, 0.0, x, y) }
    }
}

/// How an edge rises.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rise {
    Round,
    Slope,
    Steps,
    /// Up and down again.
    Ridge,
}

impl Rise {
    /// By its name in DrawingML (`a:bevelT/@prst`).
    pub fn named(name: &str) -> Rise {
        match name {
            "angle" | "slope" | "coolSlant" | "hardEdge" => Rise::Slope,
            "artDeco" | "riblet" | "cross" => Rise::Steps,
            "relaxedInset" | "divot" => Rise::Ridge,
            _ => Rise::Round,
        }
    }

    /// How steep it is, `t` (0 to 1) of the way in.
    fn steep(self, t: f32) -> f32 {
        match self {
            Rise::Round => ((1.0 - t) / (1.0 - (1.0 - t).powi(2)).max(0.02).sqrt()).min(6.0),
            Rise::Slope => 1.0,
            Rise::Steps => if (0.35..0.65).contains(&t) { 0.0 } else { 1.5 },
            Rise::Ridge => 2.5 * (1.0 - 2.0 * t),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bevel {
    pub width: f32,
    pub height: f32,
    pub rise: Rise,
}

/// Where a shape is seen from: turned (degrees) about the line upwards, the line across and the line
/// of sight, one after the other.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    pub lat: f32,
    pub lon: f32,
    pub rev: f32,
    /// How far away it is, points; `None`: things don't grow smaller with distance.
    pub distance: Option<f32>,
    /// How far something behind the paper is moved, of how far behind it is.
    pub slant: [f32; 2],
}

/// The view distances of DrawingML's cameras, points.
const USUAL: Option<f32> = Some(1_090.0);
const CLOSE: Option<f32> = Some(538.0);

impl Camera {
    /// By its name in DrawingML (`a:camera/@prst`).
    pub fn named(name: &str) -> Camera {
        let flat = |lat, lon, rev| Camera { lat, lon, rev, ..Camera::default() };
        let seen = |lat, lon, rev| Camera { distance: USUAL, ..flat(lat, lon, rev) };
        match name {
            "isometricBottomDown" => flat(35.4, 314.7, 299.8),
            "isometricBottomUp" => flat(35.4, 45.3, 60.2),
            "isometricLeftDown" => flat(35.0, 45.0, 0.0),
            "isometricLeftUp" => flat(325.0, 45.0, 0.0),
            "isometricOffAxis1Left" => flat(18.0, 64.0, 0.0),
            "isometricOffAxis1Right" => flat(18.0, 334.0, 0.0),
            "isometricOffAxis1Top" => flat(301.3, 306.5, 57.6),
            "isometricOffAxis2Left" => flat(18.0, 26.0, 0.0),
            "isometricOffAxis2Right" => flat(18.0, 296.0, 0.0),
            "isometricOffAxis2Top" => flat(301.3, 53.5, 302.4),
            "isometricOffAxis3Bottom" => flat(58.7, 306.5, 302.4),
            "isometricOffAxis3Left" => flat(342.0, 64.0, 0.0),
            "isometricOffAxis3Right" => flat(342.0, 334.0, 0.0),
            "isometricOffAxis4Bottom" => flat(58.7, 53.5, 57.6),
            "isometricOffAxis4Left" => flat(342.0, 26.0, 0.0),
            "isometricOffAxis4Right" => flat(342.0, 296.0, 0.0),
            "isometricRightDown" => flat(325.0, 315.0, 0.0),
            "isometricRightUp" => flat(35.0, 315.0, 0.0),
            "isometricTopDown" => flat(324.6, 45.3, 299.8),
            "isometricTopUp" => flat(324.6, 314.7, 60.2),
            "perspectiveFront" => seen(0.0, 0.0, 0.0),
            "perspectiveAbove" => seen(340.0, 0.0, 0.0),
            "perspectiveBelow" => seen(20.0, 0.0, 0.0),
            "perspectiveLeft" => seen(0.0, 20.0, 0.0),
            "perspectiveRight" => seen(0.0, 340.0, 0.0),
            "perspectiveAboveLeftFacing" => seen(39.3, 14.3, 341.1),
            "perspectiveAboveRightFacing" => seen(39.3, 345.7, 18.9),
            "perspectiveContrastingLeftFacing" => seen(10.4, 43.9, 356.4),
            "perspectiveContrastingRightFacing" => seen(10.4, 316.1, 3.6),
            "perspectiveHeroicLeftFacing" => seen(349.0, 14.3, 2.6),
            "perspectiveHeroicRightFacing" => seen(349.0, 345.7, 357.4),
            "perspectiveHeroicExtremeLeftFacing" => Camera { distance: CLOSE, ..flat(8.1, 34.5, 357.1) },
            "perspectiveHeroicExtremeRightFacing" => Camera { distance: CLOSE, ..flat(8.1, 325.5, 2.9) },
            "perspectiveRelaxed" => seen(309.6, 0.0, 0.0),
            "perspectiveRelaxedModerately" => seen(324.8, 0.0, 0.0),
            _ => {
                // `obliqueTopLeft`, and the older cameras' `legacyObliqueTopLeft`.
                let slant = name.split_once("blique").map_or([0.0; 2], |(_, to)| {
                    let along = |low: &str, high: &str| f32::from(u8::from(to.contains(high))) - f32::from(u8::from(to.contains(low)));
                    [along("Left", "Right"), along("Top", "Bottom")].map(|v| v * if name.starts_with("legacy") { 0.5 } else { 0.3 })
                });
                Camera { slant, ..Camera::default() }
            }
        }
    }

    /// The same camera with a field of view of `degrees`.
    pub fn wide(self, degrees: f32) -> Camera {
        let distance = self.distance.map(|_| 452.9 / (degrees.clamp(0.5, 179.5) / 2.0).to_radians().tan());
        Camera { distance, ..self }
    }

    fn is_turned(&self) -> bool {
        [self.lat, self.lon, self.rev].iter().any(|v| v.rem_euclid(360.0) != 0.0)
    }

    /// Where a point of the shape goes, from its middle, `z` in front of the paper: rows of a
    /// projective map of (x, y, 1).
    fn map(&self, spin: Spin, z: f32) -> [[f32; 3]; 3] {
        let [(sa, ca), (so, co), (sr, cr)] = [self.lat, self.lon, self.rev].map(|v| v.to_radians().sin_cos());
        let turn = |p: [f32; 3]| {
            let [x, y, z] = p;
            let [x, z] = [co * x - so * z, so * x + co * z];
            let [y, z] = [ca * y + sa * z, ca * z - sa * y];
            let [x, y] = [cr * x + sr * y, cr * y - sr * x];
            [x - self.slant[0] * z, y - self.slant[1] * z, z]
        };
        let own = if self.is_turned() || self.distance.is_some() { spin } else { Spin::default() };
        let (ax, ay) = own.apply(0.0, 0.0, 1.0, 0.0);
        let (bx, by) = own.apply(0.0, 0.0, 0.0, 1.0);
        let (a, b, c) = (turn([ax, ay, 0.0]), turn([bx, by, 0.0]), turn([0.0, 0.0, z]));
        let near = self.distance.map_or(0.0, |d| 1.0 / d.max(1.0));
        [[a[0], b[0], c[0]], [a[1], b[1], c[1]], [-a[2] * near, -b[2] * near, 1.0 - c[2] * near]]
    }
}

/// What makes a shape look solid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Depth {
    pub camera: Camera,
    /// Where the light comes from, degrees clockwise from the right.
    pub light: f32,
    /// How far in front of the paper it is, and how thick.
    pub z: f32,
    pub thick: f32,
    /// The colour of its sides; its own, without.
    pub side: Option<Rgb>,
    pub rim: Option<(f32, Rgb)>,
    pub bevel: Option<Bevel>,
    /// How strongly light and shade show, of 1.
    pub gloss: f32,
}

/// All of these looks one shape has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Looks {
    pub shadow: Option<Cast>,
    /// Its colour, its opacity and how wide it is.
    pub glow: Option<(Rgb, f32, f32)>,
    pub soft: f32,
    pub inner: Option<Cast>,
    pub depth: Option<Depth>,
}

impl Looks {
    /// Whether the shape is drawn as it is seen from the side.
    pub fn is_turned(&self) -> bool {
        self.depth.is_some_and(|d| {
            let c = d.camera;
            c.is_turned() || c.slant != [0.0; 2] && d.z != 0.0 || c.distance.is_some() && d.z != 0.0
        })
    }

    fn has_depth(&self) -> bool {
        self.depth.is_some_and(|d| d.bevel.is_some() || d.rim.is_some() || d.thick > 0.0) || self.is_turned()
    }
}

/// A picture as it is on the page: what is cropped off its left, top, right and bottom (of 1), and its
/// opacity.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub picture: &'a RgbaImage,
    pub crop: [f32; 4],
    pub opacity: f32,
}

/// What the looks are of.
pub struct Body<'a> {
    pub w: f32,
    pub h: f32,
    pub spin: Spin,
    /// Its outline, points from its top left; none: its whole rectangle.
    pub rings: Vec<Vec<(f32, f32)>>,
    /// How far its line reaches past that, and its colour.
    pub line: (f32, Rgb),
    /// Whether the corners of the line round a whole rectangle are square.
    pub square: bool,
    pub picture: Option<Seen<'a>>,
    /// Its colour where it is no picture.
    pub color: Rgb,
}

/// A picture made here: a PNG, and where it lies from the shape's top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub png: Vec<u8>,
    pub at: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    /// Behind it, the lowest first.
    pub behind: Vec<Layer>,
    /// The picture as it is to be shown, its line too when `turned`.
    pub face: Option<Layer>,
    pub over: Option<Layer>,
    /// The outline as it is seen, when `turned`.
    pub rings: Vec<Vec<(f32, f32)>>,
    /// Whether the shape's own turn is in all of this already.
    pub turned: bool,
}

fn within(v: f32, low: f32, high: f32) -> f32 {
    if v.is_finite() { v.clamp(low, high) } else { low }
}

/// Dots with their colours made as strong as they are solid.
type Dots = Vec<[f32; 4]>;

fn solid(Rgb(r, g, b): Rgb, a: f32) -> [f32; 4] {
    [f32::from(r) / 255.0 * a, f32::from(g) / 255.0 * a, f32::from(b) / 255.0 * a, a]
}

fn over(top: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| top[i] + under[i] * (1.0 - top[3]))
}

/// The shape from the front: `pad` dots round `w` × `h` of them.
struct Flat {
    w: usize,
    h: usize,
    pad: usize,
    /// Dots to a point, across and down.
    fine: [f32; 2],
    size: [f32; 2],
}

impl Flat {
    fn across(&self) -> usize {
        self.w + 2 * self.pad
    }

    fn down(&self) -> usize {
        self.h + 2 * self.pad
    }

    /// The dot of a point from the shape's middle, and what `dots` show there.
    fn sample<const N: usize>(&self, dots: &[[f32; N]], (x, y): (f32, f32)) -> [f32; N] {
        let k = (x + self.size[0] / 2.0) * self.fine[0] + self.pad as f32 - 0.5;
        let l = (y + self.size[1] / 2.0) * self.fine[1] + self.pad as f32 - 0.5;
        let mut out = [0.0; N];
        if !(k > -1.0 && l > -1.0 && k < self.across() as f32 && l < self.down() as f32) {
            return out;
        }
        let (k0, l0) = (k.floor(), l.floor());
        for (dl, part_l) in [(0.0, 1.0 - (l - l0)), (1.0, l - l0)] {
            for (dk, part_k) in [(0.0, 1.0 - (k - k0)), (1.0, k - k0)] {
                let (k, l) = (k0 + dk, l0 + dl);
                if k >= 0.0 && l >= 0.0 && (k as usize) < self.across() && (l as usize) < self.down() {
                    let d = &dots[l as usize * self.across() + k as usize];
                    (0..N).for_each(|i| out[i] += d[i] * part_k * part_l);
                }
            }
        }
        out
    }
}

/// Dots over the page round the shape's middle.
struct Page {
    w: usize,
    h: usize,
    fine: f32,
}

impl Page {
    /// `hx` and `hy` points each way from the middle.
    fn over(hx: f32, hy: f32, fine: f32) -> Page {
        let fine = fine.min((MAX_DOTS / (4.0 * hx * hy).max(1e-3)).sqrt());
        Page { w: ((2.0 * hx * fine).ceil() as usize).max(1), h: ((2.0 * hy * fine).ceil() as usize).max(1), fine }
    }

    fn dot(&self, k: usize, l: usize) -> (f32, f32) {
        ((k as f32 + 0.5 - self.w as f32 / 2.0) / self.fine, (l as f32 + 0.5 - self.h as f32 / 2.0) / self.fine)
    }

    fn each<T>(&self, mut f: impl FnMut((f32, f32)) -> T) -> Vec<T> {
        (0..self.h).flat_map(|l| (0..self.w).map(move |k| (k, l))).map(|(k, l)| f(self.dot(k, l))).collect()
    }

    /// The nearest of `dots` to a point.
    fn at(&self, dots: &[f32], (x, y): (f32, f32)) -> f32 {
        let (k, l) = ((x * self.fine + self.w as f32 / 2.0).floor(), (y * self.fine + self.h as f32 / 2.0).floor());
        if k >= 0.0 && l >= 0.0 && k < self.w as f32 && l < self.h as f32 { dots[l as usize * self.w + k as usize] } else { 0.0 }
    }

    fn layer(&self, dots: &[[f32; 4]], (w, h): (f32, f32)) -> Option<Layer> {
        if dots.iter().all(|d| d[3] < 0.004) {
            return None;
        }
        let png = png(dots, self.w, self.h)?;
        let size = (self.w as f32 / self.fine, self.h as f32 / self.fine);
        Some(Layer { png, at: [(w - size.0) / 2.0, (h - size.1) / 2.0, size.0, size.1] })
    }
}

fn png(dots: &[[f32; 4]], w: usize, h: usize) -> Option<Vec<u8>> {
    let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let image = RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let [r, g, b, a] = dots[y as usize * w + x as usize];
        if a <= 0.0 { Rgba([0; 4]) } else { Rgba([byte(r / a), byte(g / a), byte(b / a), byte(a)]) }
    });
    // (it is packed better in the PDF)
    let mut out = Vec::new();
    image.write_with_encoder(PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub)).ok()?;
    Some(out)
}

/// `dots` blurred `reach` dots each way.
fn blurred(dots: Vec<f32>, w: usize, h: usize, reach: f32) -> Vec<f32> {
    // Three plain averages are as good as a true blur to the eye.
    let r = (reach / 3.0).round().clamp(0.0, 2_000.0) as usize;
    if r == 0 {
        return dots;
    }
    let run = |from: &[f32], n: usize, step: usize, start: usize, to: &mut [f32]| {
        let get = |i: isize| if i >= 0 && (i as usize) < n { f64::from(from[start + i as usize * step]) } else { 0.0 };
        let (r, width) = (r as isize, (2 * r + 1) as f64);
        let mut sum: f64 = (-r..=r).map(get).sum();
        for i in 0..n as isize {
            to[start + i as usize * step] = (sum / width) as f32;
            sum += get(i + r + 1) - get(i - r);
        }
    };
    let (mut a, mut b) = (dots, vec![0.0; w * h]);
    for _ in 0..3 {
        (0..h).for_each(|l| run(&a, w, 1, l * w, &mut b));
        (0..w).for_each(|k| run(&b, h, w, k, &mut a));
    }
    a
}

fn applied(m: &[[f32; 3]; 3], (x, y): (f32, f32)) -> Option<(f32, f32)> {
    let [a, b, c] = m.map(|r| r[0] * x + r[1] * y + r[2]);
    let p = (a / c, b / c);
    (c > 0.05 && p.0.is_finite() && p.1.is_finite()).then_some(p)
}

fn inverse(m: &[[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !(det.abs() > 1e-4 && det.is_finite()) {
        return None;
    }
    let rows = [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ];
    Some(rows.map(|r| r.map(|v| v / det)))
}

/// The outline `path` as rings of points.
pub fn rings(path: &kurbo::BezPath) -> Vec<Vec<(f32, f32)>> {
    let mut out: Vec<Vec<(f32, f32)>> = Vec::new();
    kurbo::flatten(path.iter(), 0.05, |el| match el {
        kurbo::PathEl::MoveTo(p) => out.push(vec![(p.x as f32, p.y as f32)]),
        kurbo::PathEl::LineTo(p) => {
            if let Some(r) = out.last_mut() {
                r.push((p.x as f32, p.y as f32));
            }
        }
        _ => {}
    });
    out
}

/// The pictures that give `body` its `looks`; `None` when it can't be drawn so.
pub fn made(body: &Body, looks: &Looks) -> Option<Made> {
    let (w, h) = (body.w, body.h);
    if !(w > 0.5 && h > 0.5 && w <= FAR && h <= FAR) {
        return None;
    }
    let depth = looks.depth.unwrap_or_default();
    let turned = looks.is_turned();
    let grow = within(body.line.0, 0.0, 200.0);
    let rim = depth.rim.map(|(v, c)| (within(v, 0.0, 200.0), c)).filter(|(v, _)| *v > 0.0);
    let reach = grow + rim.map_or(0.0, |(v, _)| v);

    // The shape from the front.
    let seen = body.picture.as_ref().map(|p| {
        let (iw, ih) = (p.picture.width() as f32, p.picture.height() as f32);
        let [l, t, r, b] = p.crop.map(|v| within(v, 0.0, 0.99));
        [l * iw, t * ih, ((1.0 - l - r) * iw).max(1.0), ((1.0 - t - b) * ih).max(1.0)]
    });
    let fine = seen.map_or(EDGE_FINE, |[_, _, iw, ih]| (iw / w).max(ih / h).clamp(EDGE_FINE / 2.0, FINE));
    let fine = fine.min((MAX_DOTS / ((w + 2.0 * reach + 2.0) * (h + 2.0 * reach + 2.0))).sqrt());
    let (pw, ph) = (((w * fine).round() as usize).max(1), ((h * fine).round() as usize).max(1));
    let flat = Flat { w: pw, h: ph, pad: (reach * fine).ceil() as usize + 2, fine: [pw as f32 / w, ph as f32 / h], size: [w, h] };
    let (across, down) = (flat.across(), flat.down());
    let whole = vec![vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]];
    let rings = if body.rings.is_empty() { &whole } else { &body.rings };
    let spot = |k: usize, l: usize| ((k as f32 + 0.5 - flat.pad as f32) / flat.fine[0], (l as f32 + 0.5 - flat.pad as f32) / flat.fine[1]);
    let mut edge = dots::far(&dots::inside(rings, across, down, spot), across, down);
    if body.square && body.rings.is_empty() {
        for (i, far) in edge.iter_mut().enumerate().filter(|(_, far)| **far > 0.0) {
            let (x, y) = spot(i % across, i / across);
            *far = (-x).max(x - w).max(-y).max(y - h) * fine;
        }
    }
    let picture = body.picture.as_ref().zip(seen).map(|(p, [x, y, iw, ih])| {
        let cut = imageops::crop_imm(p.picture, x as u32, y as u32, iw as u32, ih as u32).to_image();
        (imageops::resize(&cut, pw as u32, ph as u32, imageops::FilterType::Triangle), within(p.opacity, 0.0, 1.0))
    });
    let cover = |far: f32| (0.5 - far).clamp(0.0, 1.0);
    let mut face: Dots = Vec::with_capacity(across * down);
    for (i, far) in edge.iter().enumerate() {
        let (k, l) = (i % across, i / across);
        let line = if grow > 0.0 { cover(far - grow * fine) } else { 0.0 };
        let dot = match &picture {
            Some((image, opacity)) => {
                let inside = k >= flat.pad && l >= flat.pad && k < flat.pad + pw && l < flat.pad + ph;
                let p = if inside { image.get_pixel((k - flat.pad) as u32, (l - flat.pad) as u32).0 } else { [0; 4] };
                let seen = cover(*far);
                let own = solid(Rgb(p[0], p[1], p[2]), f32::from(p[3]) / 255.0 * opacity * seen);
                over(own, solid(body.line.1, line * (1.0 - seen)))
            }
            None => solid(body.color, line.max(cover(*far))),
        };
        face.push(dot);
    }
    let shown: Vec<bool> = face.iter().map(|d| d[3] >= 0.5).collect();
    let mut far = dots::far(&shown, across, down);
    far.iter_mut().for_each(|v| *v /= fine);
    let soft = within(looks.soft, 0.0, w.min(h) / 2.0);
    if soft > 0.0 {
        face.iter_mut().zip(&far).for_each(|(d, far)| *d = d.map(|v| v * (-far / soft).clamp(0.0, 1.0)));
    }
    let round: Dots = match rim {
        Some((v, c)) => far.iter().map(|far| solid(c, cover((far - v) * fine))).collect(),
        None => Vec::new(),
    };
    let own: Vec<[f32; 1]> = face.iter().map(|d| [d[3]]).collect();
    let body_of: Vec<[f32; 1]> = face.iter().enumerate().map(|(i, d)| [d[3].max(round.get(i).map_or(0.0, |r| r[3]))]).collect();

    // Light and shade on it.
    let mut shine: Dots = Vec::new();
    if let Some(inner) = looks.inner {
        let (dx, dy) = inner.way(body.spin);
        let gone = blurred(face.iter().map(|d| 1.0 - d[3]).collect(), across, down, within(inner.blur, 0.0, FAR) / 2.0 * fine);
        shine = (0..face.len())
            .map(|i| {
                let (k, l) = ((i % across) as f32 - dx * fine, (i / across) as f32 - dy * fine);
                let outside = !(k >= 0.0 && l >= 0.0 && k < across as f32 && l < down as f32);
                let dark = if outside { 1.0 } else { gone[l as usize * across + k as usize] };
                solid(inner.color, dark * within(inner.opacity, 0.0, 1.0) * face[i][3])
            })
            .collect();
    }
    if let Some(b) = depth.bevel.filter(|b| b.width > 0.0 && b.height > 0.0) {
        let (wide, high) = (within(b.width, 0.1, FAR), within(b.height, 0.0, FAR));
        let (sin, cos) = depth.light.to_radians().sin_cos();
        let (lx, ly) = body.spin.unapply(0.0, 0.0, cos, sin);
        let flat_light = std::f32::consts::FRAC_1_SQRT_2;
        shine.resize(face.len(), [0.0; 4]);
        for i in 0..face.len() {
            let (k, l) = (i % across, i / across);
            let t = -far[i] / wide;
            if !(face[i][3] > 0.0 && t < 1.0) || k == 0 || l == 0 || k + 1 == across || l + 1 == down {
                continue;
            }
            let (gx, gy) = ((far[i + 1] - far[i - 1]) * fine / 2.0, (far[i + across] - far[i - across]) * fine / 2.0);
            // (the edge falls towards the outside, where `far` grows)
            let steep = high / wide * b.rise.steep(t.max(0.0));
            let (nx, ny) = (gx * steep, gy * steep);
            let lit = ((nx * lx + ny * ly + 1.0) * flat_light / (nx * nx + ny * ny + 1.0).sqrt() - flat_light) * within(depth.gloss, 0.0, 1.0);
            let light = if lit > 0.0 { solid(Rgb::WHITE, (lit * 2.4).min(0.85)) } else { solid(Rgb::BLACK, (-lit * 0.9).min(0.7)) };
            shine[i] = over(light.map(|v| v * face[i][3]), shine[i]);
        }
    }

    // As it is seen.
    let front = depth.camera.map(body.spin, within(depth.z, -FAR, FAR));
    let back = inverse(&front)?;
    let thick = within(depth.thick, 0.0, FAR);
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (f32, f32)| (x * (w / 2.0 + reach + 0.5), y * (h / 2.0 + reach + 0.5)));
    let behind = depth.camera.map(body.spin, within(depth.z, -FAR, FAR) - thick);
    let mut half = (0.0f32, 0.0f32);
    let mut long = 0.0f32;
    for c in corners {
        let (a, b) = (applied(&front, c)?, applied(&behind, c)?);
        for p in [a, b] {
            half = (half.0.max(p.0.abs()), half.1.max(p.1.abs()));
        }
        long = long.max((a.0 - b.0).hypot(a.1 - b.1));
    }
    if !(half.0 < 2.0 * FAR && half.1 < 2.0 * FAR) {
        return None;
    }
    let mut out = Made { turned, ..Made::default() };
    let drawn = |dots: &Dots, fine: f32| {
        let page = Page::over(half.0, half.1, fine);
        let seen = page.each(|p| applied(&back, p).map_or([0.0; 4], |p| flat.sample(dots, p)));
        page.layer(&seen, (w, h))
    };
    // From the front nothing needs moving.
    let plain = |dots: &Dots| {
        let at = [-(flat.pad as f32) / flat.fine[0], -(flat.pad as f32) / flat.fine[1], across as f32 / flat.fine[0], down as f32 / flat.fine[1]];
        dots.iter().any(|d| d[3] >= 0.004).then(|| png(dots, across, down)).flatten().map(|png| Layer { png, at })
    };
    let lay = |dots: &Dots, fine: f32| if turned { drawn(dots, fine) } else { plain(dots) };

    let slices: Vec<[[f32; 3]; 3]> = if thick > 0.0 && long > 0.2 {
        let n = (long * EDGE_FINE).ceil().clamp(1.0, SLICES) as usize;
        (1..=n).filter_map(|i| inverse(&depth.camera.map(body.spin, within(depth.z, -FAR, FAR) - thick * i as f32 / n as f32))).collect()
    } else {
        Vec::new()
    };
    let sides = |p: (f32, f32)| {
        slices.iter().filter_map(|m| applied(m, p)).map(|p| (p, flat.sample(&own, p)[0])).fold(((0.0, 0.0), 0.0), |a: ((f32, f32), f32), b| if b.1 > a.1 + 0.05 { b } else { a })
    };

    // What it casts.
    if looks.shadow.is_some() || looks.glow.is_some() {
        let shadow = looks.shadow.filter(|s| s.opacity > 0.0);
        let glow = looks.glow.map(|(c, a, v)| (c, a, within(v, 0.0, 500.0))).filter(|g| g.1 > 0.0 && g.2 > 0.0);
        let blur = shadow.map_or(0.0, |s| within(s.blur, 0.0, 500.0));
        let near = Page::over(half.0 + blur.max(glow.map_or(0.0, |g| g.2)) + 1.0, half.1 + blur.max(glow.map_or(0.0, |g| g.2)) + 1.0, SOFT_FINE.max(if blur < 2.0 { EDGE_FINE } else { 0.0 }));
        let seen = near.each(|p| applied(&back, p).map_or(0.0, |p| flat.sample(&body_of, p)[0]).max(sides(p).1));
        if let Some(s) = shadow {
            let soft = blurred(seen.clone(), near.w, near.h, blur / 2.0 * near.fine);
            let (dx, dy) = s.way(if turned { Spin::default() } else { body.spin });
            let (fx, fy) = ((s.from[0] - 0.5) * w, (s.from[1] - 0.5) * h);
            let [sx, sy] = s.scale.map(|v| if v.is_finite() { v.clamp(-10.0, 10.0) } else { 1.0 });
            let [kx, ky] = s.lean.map(|v| within(v, -80.0, 80.0).to_radians().tan());
            let bend = [[sx, kx, fx + dx - sx * fx - kx * fy], [ky, sy, fy + dy - ky * fx - sy * fy], [0.0, 0.0, 1.0]];
            if let Some(from) = inverse(&bend) {
                let reach = (near.w as f32 / near.fine / 2.0, near.h as f32 / near.fine / 2.0);
                let far = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().filter_map(|(x, y)| applied(&bend, (x * reach.0, y * reach.1)));
                let (hx, hy) = far.fold((1.0f32, 1.0f32), |h, p| (h.0.max(p.0.abs()), h.1.max(p.1.abs())));
                let page = Page::over(hx, hy, near.fine);
                let dots = page.each(|p| solid(s.color, applied(&from, p).map_or(0.0, |p| near.at(&soft, p)) * within(s.opacity, 0.0, 1.0)));
                out.behind.extend(page.layer(&dots, (w, h)));
            }
        }
        if let Some((color, opacity, size)) = glow {
            let far = dots::far(&seen.iter().map(|v| *v >= 0.5).collect::<Vec<_>>(), near.w, near.h);
            let dots: Dots = far.iter().map(|d| solid(color, (1.0 - d.max(0.0) / near.fine / size).clamp(0.0, 1.0) * within(opacity, 0.0, 1.0))).collect();
            out.behind.extend(near.layer(&dots, (w, h)));
        }
    }
    if !slices.is_empty() {
        let page = Page::over(half.0, half.1, EDGE_FINE);
        let dots = page.each(|p| {
            let (at, a) = sides(p);
            // Its sides are in half shade.
            let shade = |[r, g, b, _]: [f32; 4], k: f32| [r * k, g * k, b * k, a];
            match depth.side {
                Some(c) => shade(solid(c, a), 0.8),
                None => {
                    let d = flat.sample(&face, at);
                    if d[3] > 0.01 { shade(d.map(|v| v / d[3] * a), 0.7) } else { shade(solid(body.color, a), 0.7) }
                }
            }
        });
        out.behind.extend(page.layer(&dots, (w, h)));
    }
    if !round.is_empty() {
        out.behind.extend(lay(&round, EDGE_FINE));
    }
    if body.picture.is_some() && (turned || soft > 0.0) {
        out.face = lay(&face, fine);
    }
    if !shine.is_empty() {
        out.over = lay(&shine, EDGE_FINE);
    }
    if turned {
        let (cx, cy) = (w / 2.0, h / 2.0);
        out.rings = rings.iter().map(|r| r.iter().filter_map(|(x, y)| applied(&front, (x - cx, y - cy))).map(|(x, y)| (x + cx, y + cy)).collect()).collect();
    }
    Some(out)
}

/// Whether `looks` can only be drawn here for a shape: one that is no picture has soft edges, shadows
/// and glows of its own.
pub fn needed(looks: &Looks) -> bool {
    looks.has_depth() || looks.inner.is_some() || looks.shadow.is_some_and(|s| s.is_bent())
}

/// The depth of an older shape (VML's `o:extrusion`, [MS-ODRAW] §2.3.15 and §2.3.16), with what they
/// take where the file doesn't say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// Seen from far away, leaning to `skew` degrees by `amount` of its depth.
    pub parallel: bool,
    pub skew: f32,
    pub amount: f32,
    /// Points behind and in front of the paper.
    pub back: f32,
    pub front: f32,
    pub color: Option<Rgb>,
    /// Turned about the line across and the line upwards, degrees.
    pub turn: [f32; 2],
    /// Where it is seen from, points from this point of the shape (from its middle, of its size).
    pub view: [f32; 3],
    pub origin: [f32; 2],
}

impl Default for Block {
    fn default() -> Block {
        Block { parallel: true, skew: -135.0, amount: 0.5, back: 36.0, front: 0.0, color: None, turn: [0.0; 2], view: [98.4, -98.4, 708.7], origin: [0.5, -0.5] }
    }
}

impl Block {
    /// How far each point of depth moves what is there.
    fn slant(&self, w: f32, h: f32) -> [f32; 2] {
        if self.parallel {
            let (sin, cos) = self.skew.to_radians().sin_cos();
            return [-cos * self.amount, sin * self.amount];
        }
        let far = self.view[2].max(1.0);
        [(self.view[0] + self.origin[0] * w) / far, (self.view[1] + self.origin[1] * h) / far]
    }

    pub fn looks(&self, w: f32, h: f32) -> Looks {
        let camera = Camera { lat: self.turn[0], lon: self.turn[1], rev: 0.0, distance: (!self.parallel).then_some(self.view[2]), slant: self.slant(w, h) };
        let depth = Depth { camera, light: 270.0, z: self.front, thick: self.back + self.front, side: self.color, rim: None, bevel: None, gloss: 1.0 };
        Looks { depth: Some(depth), ..Looks::default() }
    }

    /// The sides of letters in `ink`, kept as a shadow, of which letters have one ([`is_block`]).
    pub fn of_letters(&self, ink: Rgb, w: f32, h: f32) -> Shadow {
        let [x, y] = self.slant(w, h).map(|v| within(v * (self.back + self.front), -FAR, FAR));
        let Rgb(r, g, b) = self.color.unwrap_or(ink);
        let shade = |v: u8| (f32::from(v) * 0.7) as u8;
        Shadow { color: Rgb(shade(r), shade(g), shade(b)), transparency: BLOCK, blur: 0.0, distance: x.hypot(y), angle: y.atan2(x).to_degrees(), rot_with_shape: true }
    }
}

/// A transparency no file gives.
const BLOCK: f32 = 1.0 / (1u64 << 40) as f32;

/// Whether a shadow this see-through is the sides of thick letters.
pub fn is_block(transparency: f32) -> bool {
    transparency == BLOCK
}

/// What `path` covers on its way to `by`: what is left of it at the end, and all it passes.
pub fn swept(path: &kurbo::BezPath, by: (f64, f64)) -> [kurbo::BezPath; 2] {
    use kurbo::{Point, Shape, Vec2};
    let way = Vec2::new(by.0, by.1);
    let end = kurbo::Affine::translate(way) * path.clone();
    let mut sides = kurbo::BezPath::new();
    let mut side = |a: Point, b: Point| {
        let mut p = kurbo::BezPath::from_vec(vec![kurbo::PathEl::MoveTo(a), kurbo::PathEl::LineTo(b), kurbo::PathEl::LineTo(b + way), kurbo::PathEl::LineTo(a + way), kurbo::PathEl::ClosePath]);
        // All wound the same way, so that they add up.
        if p.area() < 0.0 {
            p = p.reverse_subpaths();
        }
        if p.area() > 1e-6 {
            sides.extend(p.iter());
        }
    };
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    kurbo::flatten(path.iter(), 0.05, |el| match el {
        kurbo::PathEl::MoveTo(p) => (first, last) = (p, p),
        kurbo::PathEl::LineTo(p) => {
            side(last, p);
            last = p;
        }
        _ => {
            side(last, first);
            last = first;
        }
    });
    [end, sides]
}

/// The picture `media` made here, lying `at` its place: decoration.
pub fn laid([x, y, w, h]: [f32; 4], media: String) -> GroupChild {
    let mut float = Float::default();
    float.alt.decorative = true;
    GroupChild { link: None, x, y, obj: InlineObject::Image { media, w, h, alt: String::new(), float, crop: [0.0; 4], fx: PicFx::default(), ole: None } }
}

/// Whether the corners of a shape's line are square.
pub fn square(extra: &ShapeExtra) -> bool {
    !matches!(extra.odf_geometry.as_deref().and_then(|n| Corner::of_note(n)), Some(Corner::Round | Corner::Bevel))
}

/// The outline of a shape `w` × `h` points, as [`Body::rings`]; `None` for a line.
pub fn outline(kind: ShapeKind, freeform: Option<&Freeform>, extra: &ShapeExtra, w: f32, h: f32) -> Option<Vec<Vec<(f32, f32)>>> {
    let of = |p: crate::Preset| p.faces(w, h).iter().filter(|f| f.fill == Some(0.0)).flat_map(|f| rings(&f.path)).collect::<Vec<_>>();
    let adjusted = |name: &str, usual: u32| crate::Preset { adj: vec![f64::from(extra.corner.unwrap_or(usual))], ..crate::Preset::new(name) };
    match kind {
        _ if kind.is_open() => None,
        ShapeKind::Freeform => Some(match freeform {
            Some(f) => {
                let paths = f.placed(0.0, 0.0, w, h);
                paths.iter().filter(|(_, closed)| *closed).flat_map(|(pts, _)| crate::apart(pts)).map(|p| p.iter().map(|[x, y]| (*x, *y)).collect()).collect()
            }
            None => extra.odf_geometry.as_deref().and_then(|n| crate::Preset::from_note(n)).map(of).unwrap_or_default(),
        })
        .filter(|r| !r.is_empty()),
        ShapeKind::Ellipse => Some(of(crate::Preset::new("ellipse"))),
        ShapeKind::RoundedRectangle => Some(of(adjusted("roundRect", 16_667))),
        ShapeKind::Frame => Some(of(adjusted("frame", 12_500))),
        _ => Some(Vec::new()),
    }
}

/// `shape` with its `looks` that need dots, `keep` holding a picture under the name it gives. It may be
/// a group: a shape filled with a picture ([`crate::framed::filled`]).
pub fn relieved(shape: InlineObject, looks: Looks, keep: &mut dyn FnMut(Vec<u8>) -> Option<String>) -> InlineObject {
    // Soft edges a shape has itself.
    let mut looks = Looks { soft: 0.0, ..looks };
    if !needed(&looks) {
        return shape;
    }
    let mut lay = |l: Layer| keep(l.png).map(|media| laid(l.at, media));
    let all = looks.is_turned() || looks.shadow.is_some_and(|s| s.is_bent()) || looks.depth.is_some_and(|d| d.thick > 0.0);
    if !all {
        (looks.shadow, looks.glow) = (None, None);
    }
    let part = |obj| GroupChild { link: None, x: 0.0, y: 0.0, obj };
    match shape {
        InlineObject::Shape { kind, w, h, fill, stroke, stroke_width, float, story, freeform, effects, extra } => {
            let whole = |float, effects| InlineObject::Shape { kind, w, h, fill: fill.clone(), stroke, stroke_width, float, story, freeform: freeform.clone(), effects, extra: extra.clone() };
            if fill.is_none() {
                // Its line alone is seen: turned, and no more.
                looks = Looks { depth: looks.depth.map(|d| Depth { bevel: None, rim: None, thick: 0.0, ..d }), ..Looks::default() };
            }
            let Some(rings) = outline(kind, freeform.as_deref(), &extra, w, h).filter(|_| needed(&looks)) else { return whole(float, effects) };
            let color = fill.as_ref().map_or(Rgb::WHITE, |f| match f {
                Fill::Solid { color, .. } => *color,
                Fill::Gradient(g) => g.stops.first().map_or(Rgb::WHITE, |s| s.color),
            });
            let line = (if stroke.is_some() { stroke_width.max(0.0) / 2.0 } else { 0.0 }, stroke.unwrap_or(Rgb::BLACK));
            let spin = Spin::new(float.rot, float.flip_h, float.flip_v);
            let Some(made) = made(&Body { w, h, spin, rings, line, square: square(&extra), picture: None, color }, &looks) else { return whole(float, effects) };
            let effects = if all { ShapeEffects { shadow: None, glow: None, ..effects } } else { effects };
            let mut float = float;
            let mut children: Vec<GroupChild> = made.behind.into_iter().filter_map(&mut lay).collect();
            let mut face = whole(Float::default(), effects);
            if let InlineObject::Shape { kind, story, freeform, extra, .. } = &mut face {
                *story = None;
                if made.turned {
                    float.set_spin(Spin::default());
                    let paths = made.rings.iter().map(|r| FreePath { pts: r.iter().map(|(x, y)| [*x, *y]).collect(), closed: true }).collect();
                    *kind = ShapeKind::Freeform;
                    *freeform = Some(Arc::new(Freeform { w, h, paths: crate::with_holes(paths), alpha: 1.0, ink: None, order: None }.sanitized()));
                    // (the first line of the note is the ready-made shape's name)
                    extra.odf_geometry = extra.odf_geometry.take().and_then(|n| n.split_once('\n').map(|(_, rest)| Arc::new(format!("\n{rest}"))));
                }
            }
            children.push(part(face));
            children.extend(made.over.and_then(&mut lay));
            if story.is_some() {
                let mut words = whole(Float::default(), ShapeEffects::default());
                if let InlineObject::Shape { fill, stroke, extra, .. } = &mut words {
                    (*fill, *stroke) = (None, None);
                    // Its reflection is drawn already.
                    extra.odf_geometry = extra.odf_geometry.take().map(|n| crate::framed::Reflection::of(&n).map_or(n.clone(), |(_, rest)| Arc::new(rest)));
                }
                children.push(part(words));
            }
            InlineObject::Group { w, h, float, ch_w: w, ch_h: h, children, canvas: None }
        }
        InlineObject::Group { w, h, float, ch_w, ch_h, mut children, canvas: None } if !looks.is_turned() => {
            let rings = children.last().and_then(|c| match &c.obj {
                InlineObject::Shape { kind, freeform, extra, .. } => outline(*kind, freeform.as_deref(), extra, w, h),
                _ => None,
            });
            let spin = Spin::new(float.rot, float.flip_h, float.flip_v);
            let made = rings.and_then(|rings| made(&Body { w, h, spin, rings, line: (0.0, Rgb::BLACK), square: true, picture: None, color: Rgb::WHITE }, &looks));
            if let Some(made) = made {
                if all && let Some(InlineObject::Shape { effects, .. }) = children.first_mut().map(|c| &mut c.obj) {
                    *effects = ShapeEffects::default();
                }
                if let Some(l) = made.over.and_then(&mut lay) {
                    children.insert(children.len().saturating_sub(1), l);
                }
                let behind: Vec<GroupChild> = made.behind.into_iter().filter_map(&mut lay).collect();
                children.splice(0..0, behind);
            }
            InlineObject::Group { w, h, float, ch_w, ch_h, children, canvas: None }
        }
        shape => shape,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(picture: Option<Seen>) -> Body {
        Body { w: 60.0, h: 40.0, spin: Spin::default(), rings: Vec::new(), line: (0.0, Rgb::BLACK), square: true, picture, color: Rgb(0, 0, 200) }
    }

    fn at(l: &Layer, x: f32, y: f32) -> [u8; 4] {
        let image = image::load_from_memory(&l.png).unwrap().to_rgba8();
        let (k, l) = ((x - l.at[0]) / l.at[2] * image.width() as f32, (y - l.at[1]) / l.at[3] * image.height() as f32);
        if k < 0.0 || l < 0.0 { [0; 4] } else { image.get_pixel_checked(k as u32, l as u32).map_or([0; 4], |p| p.0) }
    }

    fn cast() -> Cast {
        Cast { color: Rgb::BLACK, opacity: 1.0, blur: 0.0, distance: 10.0, angle: 0.0, turns: false, scale: [1.0; 2], lean: [0.0; 2], from: [0.5, 1.0] }
    }

    #[test]
    fn a_shadow_follows_what_is_seen_of_a_picture() {
        // Its left half can be seen through.
        let half = RgbaImage::from_fn(60, 40, |x, _| Rgba([200, 0, 0, if x < 30 { 0 } else { 255 }]));
        let seen = Seen { picture: &half, crop: [0.0; 4], opacity: 1.0 };
        let made = made(&body(Some(seen)), &Looks { shadow: Some(cast()), ..Looks::default() }).unwrap();
        let shadow = &made.behind[0];
        assert_eq!(at(shadow, 20.0, 20.0)[3], 0);
        assert_eq!(at(shadow, 65.0, 20.0)[3], 255);
        assert!(made.face.is_none() && !made.turned);
    }

    #[test]
    fn soft_edges_fade_in_from_the_edge() {
        let red = RgbaImage::from_pixel(60, 40, Rgba([200, 0, 0, 255]));
        let seen = Seen { picture: &red, crop: [0.0; 4], opacity: 1.0 };
        let face = made(&body(Some(seen)), &Looks { soft: 10.0, ..Looks::default() }).unwrap().face.unwrap();
        let [edge, part, middle] = [0.5, 5.0, 30.0].map(|x| at(&face, x, 20.0)[3]);
        assert!(edge < 30 && (90..170).contains(&part) && middle == 255, "{edge} {part} {middle}");
    }

    #[test]
    fn a_raised_edge_is_light_where_the_light_comes_from() {
        let bevel = Some(Bevel { width: 6.0, height: 6.0, rise: Rise::Round });
        let looks = Looks { depth: Some(Depth { light: 270.0, bevel, gloss: 1.0, ..Depth::default() }), ..Looks::default() };
        let over = made(&body(None), &looks).unwrap().over.unwrap();
        assert_eq!(at(&over, 30.0, 2.0)[..3], [255; 3]);
        assert_eq!(at(&over, 30.0, 38.0)[..3], [0; 3]);
        assert_eq!(at(&over, 30.0, 20.0)[3], 0);
        // The light stays where it is when the shape is turned upside down.
        let over = made(&Body { spin: Spin::new(180.0, false, false), ..body(None) }, &looks).unwrap().over.unwrap();
        assert_eq!(at(&over, 30.0, 2.0)[..3], [0; 3]);
    }

    #[test]
    fn a_shape_leaning_back_is_narrower_at_its_top() {
        let depth = Depth { camera: Camera::named("perspectiveRelaxedModerately"), ..Depth::default() };
        let made = made(&body(None), &Looks { depth: Some(depth), ..Looks::default() }).unwrap();
        assert!(made.turned);
        let ring = &made.rings[0];
        let (top, bottom) = (ring[1].0 - ring[0].0, ring[2].0 - ring[3].0);
        assert!(top < bottom && ring[0].1 > 3.0, "{ring:?}");
    }

    #[test]
    fn thickness_shows_where_the_shape_is_seen_from() {
        let depth = Depth { camera: Camera::named("obliqueTopRight"), thick: 30.0, side: Some(Rgb(0, 255, 0)), ..Depth::default() };
        let made = made(&body(None), &Looks { depth: Some(depth), ..Looks::default() }).unwrap();
        assert!(!made.turned);
        let side = &made.behind[0];
        assert!(at(side, 64.0, 5.0)[3] > 200 && at(side, 64.0, 38.0)[3] < 60, "{:?} {:?}", at(side, 64.0, 5.0), at(side, 64.0, 38.0));
    }

    #[test]
    fn letters_are_swept_to_their_back() {
        let square = kurbo::BezPath::from_svg("M0 0H10V10H0ZM3 3V7H7V3Z").unwrap();
        let [end, sides] = swept(&square, (5.0, 0.0));
        let at = |p: &kurbo::BezPath, x, y| kurbo::Shape::winding(p, kurbo::Point::new(x, y)) != 0;
        assert!(at(&end, 14.0, 1.0) && !at(&end, 10.0, 5.0));
        assert!(at(&sides, 12.0, 5.0) && at(&sides, 5.0, 5.0) && !at(&sides, 16.0, 5.0));
        assert!(is_block(Block::default().of_letters(Rgb::WHITE, 10.0, 10.0).sanitized().transparency));
    }

    #[test]
    fn an_older_shape_shows_its_depth_at_its_top_right() {
        let made = made(&body(None), &Block::default().looks(60.0, 40.0)).unwrap();
        assert!(at(&made.behind[0], 70.0, 0.0)[3] > 200 && at(&made.behind[0], -5.0, 45.0)[3] == 0);
    }

    #[test]
    fn a_shadow_can_lie_on_the_ground() {
        let flat = Cast { distance: 0.0, scale: [1.0, -0.5], ..cast() };
        let made = made(&body(None), &Looks { shadow: Some(flat), ..Looks::default() }).unwrap();
        assert_eq!(at(&made.behind[0], 30.0, 50.0)[3], 255);
        assert_eq!(at(&made.behind[0], 30.0, 30.0)[3], 0);
    }

    #[test]
    fn wild_numbers_draw_nothing_or_something() {
        for v in [f32::NAN, f32::INFINITY, -1e30, 1e30, 0.0] {
            let cast = Cast { blur: v, distance: v, angle: v, scale: [v; 2], lean: [v; 2], from: [v; 2], opacity: v, ..cast() };
            let camera = Camera { lat: v, lon: v, rev: v, distance: Some(v), slant: [v; 2] };
            let bevel = Some(Bevel { width: v, height: v, rise: Rise::Ridge });
            let depth = Depth { camera, light: v, z: v, thick: v, rim: Some((v, Rgb::BLACK)), bevel, gloss: v, side: None };
            let looks = Looks { shadow: Some(cast), glow: Some((Rgb::BLACK, v, v)), soft: v, inner: Some(cast), depth: Some(depth) };
            made(&body(None), &looks);
            made(&Body { w: v, h: v, ..body(None) }, &looks);
            made(&body(None), &Looks { depth: None, ..looks });
        }
    }
}
