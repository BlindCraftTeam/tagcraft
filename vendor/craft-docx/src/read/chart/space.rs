//! TagCraft: how a chart with depth is seen: the box it stands in, turned and tilted as
//! `c:view3D` says, on the flat page. x runs right, y up and z away from the reader.
//!
//! What stands in the box is drawn from the back to the front, only the sides that face the
//! reader, so nothing needs to be hidden afterwards.

use super::canvas::{Rect, fill, stroke};
use super::ink::{Paint, fill_with, mix, ring_segs};
use super::model::View;
use super::{GraphicItem, Rgb, film};

pub(super) type P3 = [f64; 3];

/// Width of the line drawn round each side in its own colour, so no gap shows between two.
const SEAM: f32 = 0.35;

pub(super) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn mean(p: &[P3]) -> P3 {
    let n = p.len().max(1) as f64;
    let s = p.iter().fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
    [s[0] / n, s[1] / n, s[2] / n]
}

/// The box of a chart with depth on the page.
#[derive(Clone, Copy)]
pub(super) struct Space {
    /// Width, height and depth of the box.
    pub(super) size: P3,
    /// From the box to the reader.
    to_eye: P3,
    /// The reader's place; `None` when far away (right angle axes).
    eye: Option<P3>,
    right: P3,
    up: P3,
    /// Depth drawn aslant: how far right and up one unit of it goes.
    slant: Option<(f64, f64)>,
    /// Points on the page for a unit, and where the box's corner (or middle) is.
    scale: f64,
    at: (f64, f64),
}

impl Space {
    /// The box `w` wide and `d` deep in `plot`, as high as `v` says or as there is room for.
    pub(super) fn fitting(v: &View, w: f64, d: f64, plot: Rect) -> Space {
        let mut s = Space::of(v, [w, w, d]);
        let shape = f64::from(plot.h / plot.w);
        if let Some(h) = v.height {
            s = Space::of(v, [w, w * h, d]);
        } else {
            // The height at which the whole box is as tall for its width as the plot is.
            let (mut lo, mut hi) = (0.02 * w, 20.0 * w);
            for _ in 0..40 {
                let mid = (lo * hi).sqrt();
                s = Space::of(v, [w, mid, d]);
                let (x0, y0, x1, y1) = s.reach();
                if (y1 - y0) / (x1 - x0).max(1e-9) > shape { hi = mid } else { lo = mid }
            }
        }
        let (x0, y0, x1, y1) = s.reach();
        let scale = (f64::from(plot.w) / (x1 - x0).max(1e-9)).min(f64::from(plot.h) / (y1 - y0).max(1e-9));
        s.at = (
            f64::from(plot.x) + (f64::from(plot.w) - (x1 - x0) * scale) / 2.0 - x0 * scale,
            f64::from(plot.y) + (f64::from(plot.h) - (y1 - y0) * scale) / 2.0 - y0 * scale,
        );
        s.scale = scale;
        s
    }

    fn of(v: &View, size: P3) -> Space {
        let ((sx, cx), (sy, cy)) = (v.rot_x.to_radians().sin_cos(), v.rot_y.to_radians().sin_cos());
        let mut s = Space { size, to_eye: [sy * cx, sx, -cy * cx], eye: None, right: [cy, 0.0, sy], up: [-sy * sx, cx, cy * sx], slant: None, scale: 1.0, at: (0.0, 0.0) };
        if v.right_angles {
            // Turned further than a side view the box would be inside out: such a turn is drawn as
            // far as it goes.
            let (kx, ky) = (sy, sx);
            s.slant = Some((kx, ky));
            s.to_eye = [kx, ky, -1.0];
        } else {
            let mid = size.map(|v| v / 2.0);
            let round = dot(mid, mid).sqrt();
            let far = round / (v.field.clamp(0.1, 120.0) / 2.0).to_radians().sin();
            s.eye = Some([0, 1, 2].map(|k| mid[k] + s.to_eye[k] * far));
        }
        s
    }

    /// The smallest rectangle round the box as drawn: left, top, right, bottom.
    fn reach(&self) -> (f64, f64, f64, f64) {
        let [w, h, d] = self.size;
        let mut b = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for x in [0.0, w] {
            for y in [0.0, h] {
                for z in [0.0, d] {
                    let (px, py) = self.flat([x, y, z]);
                    b = (b.0.min(px), b.1.min(py), b.2.max(px), b.3.max(py));
                }
            }
        }
        b
    }

    fn flat(&self, p: P3) -> (f64, f64) {
        let (x, y) = if let Some((kx, ky)) = self.slant {
            (p[0] + p[2] * kx, -(p[1] + p[2] * ky))
        } else {
            let mid = self.size.map(|v| v / 2.0);
            let q = sub(p, mid);
            // Nearer things are larger.
            let near = self.eye.map_or(1.0, |e| {
                let far = dot(sub(e, mid), self.to_eye);
                far / (far - dot(q, self.to_eye)).max(far * 0.01)
            });
            (dot(q, self.right) * near, -dot(q, self.up) * near)
        };
        (self.at.0 + x * self.scale, self.at.1 + y * self.scale)
    }

    /// Where a point of the box is on the page.
    pub(super) fn on(&self, p: P3) -> (f32, f32) {
        let (x, y) = self.flat(p);
        (x as f32, y as f32)
    }

    /// The smallest rectangle on the page round these points of the box: left, top, right, bottom.
    pub(super) fn about<'a>(&self, points: impl Iterator<Item = &'a P3>) -> (f32, f32, f32, f32) {
        points.map(|p| self.on(*p)).fold((f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY), |b, p| {
            (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
        })
    }

    /// Whether the reader is on the high side of the middle of axis `k`.
    pub(super) fn high(&self, k: usize) -> bool {
        self.to_eye[k] > 0.0
    }

    /// The order to draw things in that stand at `at` along axis `k`: the farthest first.
    pub(super) fn far_first(&self, k: usize, at: &[f64]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..at.len()).collect();
        match self.eye {
            Some(e) => order.sort_by(|a, b| (at[*b] - e[k]).abs().total_cmp(&(at[*a] - e[k]).abs())),
            None if self.high(k) => order.sort_by(|a, b| at[*a].total_cmp(&at[*b])),
            None => order.sort_by(|a, b| at[*b].total_cmp(&at[*a])),
        }
        order
    }

    /// The way side `p` looks, away from `within`; `None` when it has no size.
    fn normal(&self, p: &[P3], within: P3) -> Option<P3> {
        let mut n = [0.0; 3];
        for k in 0..p.len() {
            // Newell's way: right for a side whose first points are on one line too.
            let (a, b) = (p[k], p[(k + 1) % p.len()]);
            n[0] += (a[1] - b[1]) * (a[2] + b[2]);
            n[1] += (a[2] - b[2]) * (a[0] + b[0]);
            n[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        let len = dot(n, n).sqrt();
        if !(len > 1e-12) {
            return None;
        }
        let n = n.map(|v| v / len);
        Some(if dot(n, sub(mean(p), within)) < 0.0 { n.map(|v| -v) } else { n })
    }

    fn faces(&self, n: P3, p: &[P3]) -> bool {
        self.eye.map_or(dot(n, self.to_eye), |e| dot(n, sub(e, mean(p)))) > 1e-9
    }

    /// Draws side `p` of something round `within` in `color`, shaded by the way it looks; nothing
    /// when it looks away from the reader.
    pub(super) fn side(&self, out: &mut Vec<GraphicItem>, p: &[P3], within: P3, color: Rgb) {
        self.dressed(out, p, within, color, None);
    }

    /// [`Space::side`] in a paint of several colours, which reaches over a rectangle on the page.
    pub(super) fn dressed(&self, out: &mut Vec<GraphicItem>, p: &[P3], within: P3, color: Rgb, paint: Option<(&Paint, (f32, f32, f32, f32))>) {
        if let Some(n) = self.normal(p, within)
            && self.faces(n, p)
        {
            self.sheet(out, p, shaded(color, n), SEAM);
            if let Some(paint) = paint.and_then(|(q, whole)| Some(q.toned(&|c| shaded(c, n))?.part(whole))) {
                self.painted(out, p, color, Some(&paint));
            }
        }
    }

    /// The outline on the page round these points of the box.
    pub(super) fn outline<'a>(&self, points: impl Iterator<Item = &'a P3>) -> Vec<(f32, f32)> {
        film::hull(points.map(|p| self.on(*p)).collect())
    }

    /// The raised edge of side `p` of something round `within`, and the shadow inside it.
    pub(super) fn raised(&self, out: &mut Vec<GraphicItem>, p: &[P3], within: P3, light: Option<&film::Light>) {
        if let Some(light) = light.filter(|l| l.raised.is_some())
            && self.normal(p, within).is_some_and(|n| self.faces(n, p))
        {
            film::raised(out, &ring_segs(&p.iter().map(|q| self.on(*q)).collect::<Vec<_>>()), light);
        }
    }

    /// Draws a piece of a surface in `color`, lit from above on the reader's right, as Word lights it.
    pub(super) fn lit(&self, out: &mut Vec<GraphicItem>, p: &[P3], color: Rgb) {
        const LIGHT: P3 = [0.64, 0.71, 0.3];
        if let Some(n) = self.normal(p, [mean(p)[0], -1e6, mean(p)[2]]) {
            let n = if self.faces(n, p) { n } else { n.map(|v| -v) };
            let seen = [dot(n, self.right), n[1], n[0] * self.right[2] - n[2] * self.right[0]];
            let light = (0.37 + 0.7 * dot(seen, LIGHT).max(0.0)) as f32;
            let color = if light > 1.0 { mix(color, Rgb::WHITE, light - 1.0) } else { mix(Rgb::BLACK, color, light) };
            self.sheet(out, p, color, SEAM);
        }
    }

    /// Draws a sheet seen from both sides, shaded.
    pub(super) fn ribbon(&self, out: &mut Vec<GraphicItem>, p: &[P3], color: Rgb) {
        if let Some(n) = self.normal(p, [mean(p)[0], -1e6, mean(p)[2]]) {
            let n = if self.faces(n, p) { n } else { n.map(|v| -v) };
            self.sheet(out, p, shaded(color, n), SEAM);
        }
    }

    /// Fills `p` in `color`, or with `paint`.
    pub(super) fn painted(&self, out: &mut Vec<GraphicItem>, p: &[P3], color: Rgb, paint: Option<&Paint>) {
        let ring: Vec<(f32, f32)> = p.iter().map(|q| self.on(*q)).collect();
        if ring.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
            fill_with(out, ring_segs(&ring), color, paint, 1);
        }
    }

    /// Fills `p` in `color`.
    pub(super) fn sheet(&self, out: &mut Vec<GraphicItem>, p: &[P3], color: Rgb, seam: f32) {
        let ring: Vec<(f32, f32)> = p.iter().map(|q| self.on(*q)).collect();
        if ring.iter().all(|q| q.0.is_finite() && q.1.is_finite()) {
            fill(out, ring_segs(&ring), color);
            // Two layers of a colour that lets through what is behind it would show as a line.
            if seam > 0.0 && film::solid() > 0.998 {
                stroke(out, ring_segs(&ring), color, seam);
            }
        }
    }
}

/// `color` on a side that looks the way `n`: the front as it is, the top a little darker, the
/// sides more.
pub(super) fn shaded(color: Rgb, n: P3) -> Rgb {
    let top = if n[1] > 0.0 { 0.88 } else { 0.6 };
    let light = n[2] * n[2] + n[0] * n[0] * 0.74 + n[1] * n[1] * top;
    mix(Rgb::BLACK, color, light.clamp(0.0, 1.0) as f32)
}

/// Something that stands along the y axis (x when `level`) with the same outline all the way:
/// from `from` to `to`, as wide at each end as `wide` says.
pub(super) struct Post {
    /// The middle of its outline across: x (y when `level`) and z.
    pub(super) mid: (f64, f64),
    /// Half its size each way.
    pub(super) half: (f64, f64),
    pub(super) round: usize,
    pub(super) level: bool,
}

impl Post {
    fn ring(&self, at: f64, wide: f64) -> Vec<P3> {
        let point = |u: f64, v: f64| {
            let (a, z) = (self.mid.0 + u * self.half.0 * wide, self.mid.1 + v * self.half.1 * wide);
            if self.level { [at, a, z] } else { [a, at, z] }
        };
        if self.round == 0 {
            return [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(u, v)| point(u, v)).to_vec();
        }
        (0..self.round)
            .map(|k| {
                let (s, c) = (k as f64 / self.round as f64 * std::f64::consts::TAU).sin_cos();
                point(c, s)
            })
            .collect()
    }

    /// Its outline on the page, from `from` to `to`.
    pub(super) fn outline(&self, s: &Space, (from, to): (f64, f64), wide: (f64, f64)) -> Vec<(f32, f32)> {
        s.outline(self.ring(from, wide.0).iter().chain(&self.ring(to, wide.1)))
    }

    /// Draws it from `from` to `to`, its outline `wide.0` and `wide.1` times its full size there. A
    /// picture is on the side of a box that looks to the front, and all over what is seen of the
    /// side of something round; a paint of several colours is on
    /// all its sides (once round something round), but its ends have one colour.
    pub(super) fn draw(&self, out: &mut Vec<GraphicItem>, s: &Space, (from, to): (f64, f64), wide: (f64, f64), color: Rgb, paint: Option<&Paint>) {
        let light = paint.and_then(Paint::light).map(|l| &**l);
        let front = paint.filter(|p| p.pictured());
        // Where the picture isn't, it is in the picture's own colour.
        let color = front.and_then(Paint::main).unwrap_or(color);
        let (a, b) = (self.ring(from, wide.0), self.ring(to, wide.1));
        let whole = s.about(a.iter().chain(&b));
        let within = mean(&[mean(&a), mean(&b)]);
        let n = a.len();
        let side = |k: usize, l: usize| [a[k % n], a[l % n], b[l % n], b[k % n]];
        let seen = |k: usize| s.normal(&side(k, k + 1), within).filter(|n| s.faces(*n, &side(k, k + 1)));
        // From the first side seen after one that isn't, each a little under the next: between
        // sides that only touch, a viewer shows a pale line.
        let first = (0..n).find(|k| seen(*k).is_some() && seen(k + n - 1).is_none()).unwrap_or(0);
        let wrapped = paint.filter(|p| self.round > 0 && p.pictured());
        if let Some(p) = wrapped {
            fill_with(out, ring_segs(&s.outline(a.iter().chain(&b))), color, p.clone().flat().as_ref(), 1);
        }
        for k in first..first + n {
            if let Some(look) = seen(k).filter(|_| wrapped.is_none()) {
                let wide = if self.round > 0 && seen(k + 1).is_some() { 2 } else { 1 };
                if front.is_some() && look[2].abs() > 0.7 {
                    s.painted(out, &side(k, k + wide), color, front.and_then(|p| p.clone().flat()).as_ref());
                    s.raised(out, &side(k, k + wide), within, light);
                    continue;
                }
                s.sheet(out, &side(k, k + wide), shaded(color, look), SEAM);
                if let Some(p) = paint.and_then(|p| p.toned(&|c| shaded(c, look))).map(|p| if self.round > 0 { p.part(whole) } else { p }) {
                    s.painted(out, &side(k, k + wide), color, Some(&p));
                }
                if self.round == 0 {
                    s.raised(out, &side(k, k + wide), within, light);
                }
            }
        }
        for (ring, wide) in [(&a, wide.0), (&b, wide.1)] {
            if wide > 1e-6 {
                s.side(out, ring, within, color);
                s.raised(out, ring, within, light);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{Solid, Wall};
    use super::*;

    fn view(right_angles: bool, rot_x: f64, rot_y: f64, height: Option<f64>) -> View {
        let wall = Wall::default;
        View {
            rot_x,
            rot_y,
            right_angles,
            field: 15.0,
            depth: 1.0,
            height,
            gap_depth: 1.5,
            deep: false,
            shape: Solid::Box,
            shapes: Vec::new(),
            floor: wall(),
            side: wall(),
            back: wall(),
        }
    }

    #[test]
    fn the_box_stays_in_the_plot_however_it_is_turned() {
        let plot = Rect { x: 10.0, y: 20.0, w: 300.0, h: 150.0 };
        for right in [true, false] {
            for x in [-90.0, -30.0, 0.0, 15.0, 90.0] {
                for y in [0.0, 20.0, 90.0, 180.0, 250.0, 340.0] {
                    for h in [None, Some(0.05), Some(5.0)] {
                        let s = Space::fitting(&view(right, x, y, h), 1.0, 0.4, plot);
                        let (x0, y0, x1, y1) = s.reach();
                        let ok = x0 > 9.9 && y0 > 19.9 && x1 < 310.1 && y1 < 170.1;
                        assert!(ok, "right angles {right}, {x} {y} {h:?}: {x0} {y0} {x1} {y1}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_box_shows_its_front_top_and_one_side() {
        let plot = Rect { x: 0.0, y: 0.0, w: 300.0, h: 200.0 };
        for right in [true, false] {
            let s = Space::fitting(&view(right, 15.0, 20.0, None), 1.0, 0.4, plot);
            let mut out = Vec::new();
            let post = Post { mid: (0.5, 0.2), half: (0.1, 0.1), round: 0, level: false };
            post.draw(&mut out, &s, (0.0, 0.3), (1.0, 1.0), Rgb(200, 100, 0), None);
            // Each side is a fill and the line that closes its edge.
            assert_eq!(out.len(), 6, "{out:?}");
        }
    }

    #[test]
    fn what_is_behind_is_drawn_first() {
        let plot = Rect { x: 0.0, y: 0.0, w: 300.0, h: 200.0 };
        let s = Space::fitting(&view(true, 15.0, 20.0, None), 1.0, 0.4, plot);
        assert_eq!(s.far_first(2, &[0.1, 0.2, 0.3]), [2, 1, 0]);
        assert_eq!(s.far_first(0, &[0.1, 0.2, 0.3]), [0, 1, 2]);
    }
}
