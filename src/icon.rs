//! The app icon, drawn in code so the window, taskbar and menu entry share one design
//! (packaging/tagcraft.svg is the same drawing as a vector file):
//! a blue-to-violet app tile with one large white tag (TagCraft tags PDFs) carrying an
//! accessibility figure, and a red "PDF" sticker: tagging PDFs for accessibility.

/// Draws the icon as straight RGBA at `size` x `size` pixels (4x4 supersampled).
pub fn rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let ss = 4u32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let u = (x as f32 + (sx as f32 + 0.5) / ss as f32) / s * 64.0;
                    let v = (y as f32 + (sy as f32 + 0.5) / ss as f32) / s * 64.0;
                    let c = sample(u, v);
                    // premultiplied accumulation
                    acc[0] += c[0] * c[3];
                    acc[1] += c[1] * c[3];
                    acc[2] += c[2] * c[3];
                    acc[3] += c[3];
                }
            }
            let n = (ss * ss) as f32;
            let a = acc[3] / n;
            let o = ((y * size + x) * 4) as usize;
            if a > 0.0 {
                out[o] = (acc[0] / acc[3] * 255.0).round() as u8;
                out[o + 1] = (acc[1] / acc[3] * 255.0).round() as u8;
                out[o + 2] = (acc[2] / acc[3] * 255.0).round() as u8;
            }
            out[o + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

fn rounded_rect(u: f32, v: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if u < x0 || u > x1 || v < y0 || v > y1 {
        return false;
    }
    let cx = u.clamp(x0 + r, x1 - r);
    let cy = v.clamp(y0 + r, y1 - r);
    (u - cx).powi(2) + (v - cy).powi(2) <= r * r
}

/// Distance from (u, v) to the segment a-b.
fn seg(u: f32, v: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((u - ax) * dx + (v - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((u - ax - t * dx).powi(2) + (v - ay - t * dy).powi(2)).sqrt()
}

fn hex(c: u32) -> [f32; 4] {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0]
}

fn shade(c: [f32; 4], k: f32) -> [f32; 4] {
    [c[0] * k, c[1] * k, c[2] * k, c[3]]
}

// Geometry on a 64x64 grid (keep in step with packaging/tagcraft.svg).
/// The tag's direction (from its tip to its body), in degrees clockwise from "right".
const TAG_ANGLE: f32 = 40.0;
const TAG_CENTER: (f32, f32) = (31.0, 30.0);
/// Where the figure stands, along the tag from its centre.
const FIGURE_ALONG: f32 = 5.0;
/// The PDF sticker: x0, y0, x1, y1.
const STICKER: (f32, f32, f32, f32) = (35.0, 46.0, 58.0, 57.0);

fn tag_local(u: f32, v: f32) -> (f32, f32) {
    let (s, c) = TAG_ANGLE.to_radians().sin_cos();
    let (dx, dy) = (u - TAG_CENTER.0, v - TAG_CENTER.1);
    (dx * c + dy * s, -dx * s + dy * c)
}

fn tag_point(along: f32) -> (f32, f32) {
    let (s, c) = TAG_ANGLE.to_radians().sin_cos();
    (TAG_CENTER.0 + along * c, TAG_CENTER.1 + along * s)
}

/// The tag: a pointed end with a hole, and a rounded body.
fn in_tag(u: f32, v: f32) -> bool {
    let (x, y) = tag_local(u, v);
    let point = (-20.0..=-10.0).contains(&x) && y.abs() <= 3.5 + (x + 20.0) * 0.9;
    let body = rounded_rect(x, y, -10.5, -12.5, 20.0, 12.5, 4.0);
    let hole = (x + 13.0).powi(2) + y * y <= 2.2 * 2.2;
    (point || body) && !hole
}

/// The accessibility figure (head, open arms, body, legs), standing upright on the tag.
fn figure(u: f32, v: f32) -> bool {
    let (cx, cy) = tag_point(FIGURE_ALONG);
    let head = ((u - cx).powi(2) + (v - (cy - 7.8)).powi(2)).sqrt() <= 2.6;
    let arms = seg(u, v, cx - 8.6, cy - 3.8, cx, cy - 2.3).min(seg(u, v, cx, cy - 2.3, cx + 8.6, cy - 3.8)) <= 1.4;
    let body = seg(u, v, cx, cy - 2.7, cx, cy + 2.8) <= 1.8;
    let legs = seg(u, v, cx, cy + 2.6, cx - 3.9, cy + 9.6).min(seg(u, v, cx, cy + 2.6, cx + 3.9, cy + 9.6)) <= 1.45;
    head || arms || body || legs
}

/// The letters P, D and F on the sticker, as strokes (designed on a 15 x 5.2 box, scaled).
fn letters(u: f32, v: f32) -> bool {
    let (x0, y0, x1, y1) = STICKER;
    let k = 1.2;
    let (u, v) = ((u - (x0 + x1) / 2.0) / k + 24.1, (v - (y0 + y1) / 2.0) / k + 45.0);
    let (t, m, b) = (42.4, 45.0, 47.6);
    let p = seg(u, v, 16.6, t, 16.6, b).min(seg(u, v, 16.6, t, 19.2, t)).min(seg(u, v, 19.2, t, 20.1, t + 0.9)).min(seg(u, v, 20.1, t + 0.9, 20.1, m - 0.9)).min(seg(u, v, 20.1, m - 0.9, 19.2, m)).min(seg(u, v, 19.2, m, 16.6, m));
    let d = seg(u, v, 22.4, t, 22.4, b).min(seg(u, v, 22.4, t, 24.6, t)).min(seg(u, v, 24.6, t, 25.9, t + 1.3)).min(seg(u, v, 25.9, t + 1.3, 25.9, b - 1.3)).min(seg(u, v, 25.9, b - 1.3, 24.6, b)).min(seg(u, v, 24.6, b, 22.4, b));
    let f = seg(u, v, 28.2, t, 28.2, b).min(seg(u, v, 28.2, t, 31.6, t)).min(seg(u, v, 28.2, m, 30.9, m));
    p.min(d).min(f) <= 0.75
}

/// The rounded-square app tile (a superellipse, like other app icons).
fn in_tile(u: f32, v: f32) -> bool {
    let (x, y) = (((u - 32.0) / 30.0).abs(), ((v - 32.0) / 30.0).abs());
    x.powi(5) + y.powi(5) <= 1.0
}

/// Colour at a point of the 64x64 design grid.
fn sample(u: f32, v: f32) -> [f32; 4] {
    let (x0, y0, x1, y1) = STICKER;
    // red PDF sticker with a white edge, on top
    if rounded_rect(u, v, x0, y0, x1, y1, 3.0) {
        if !rounded_rect(u, v, x0 + 1.2, y0 + 1.2, x1 - 1.2, y1 - 1.2, 2.0) {
            return hex(0xffffff);
        }
        return if letters(u, v) { hex(0xffffff) } else { hex(0xe53935) };
    }
    if in_tag(u, v) {
        return if figure(u, v) { hex(0x2a3f9e) } else { hex(0xffffff) };
    }
    if !in_tile(u, v) {
        return [0.0, 0.0, 0.0, 0.0];
    }
    // tile: diagonal blue-to-violet gradient
    let t = (((u - 2.0) + (v - 2.0)) / 120.0).clamp(0.0, 1.0);
    let (a, b) = (hex(0x3b7be8), hex(0x5b34a8));
    let mut c = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, 1.0];
    // the tag's string, from its hole up to the corner
    let (hx, hy) = tag_point(-13.0);
    if seg(u, v, hx, hy, hx - 4.0, hy - 7.5).min(seg(u, v, hx - 4.0, hy - 7.5, hx - 0.5, hy - 12.5)) <= 0.8 {
        return hex(0xf3f0ff);
    }
    // soft shadows of the tag and the sticker
    if in_tag(u - 1.2, v - 2.0) || rounded_rect(u - 0.8, v - 1.6, x0, y0, x1, y1, 3.0) {
        c = shade(c, 0.7);
    }
    c
}

/// Writes PNG icons in the usual sizes into `dir` (for the menu entry).
pub fn write_pngs(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for size in [16u32, 24, 32, 48, 64, 128, 256, 512] {
        let path = dir.join(format!("tagcraft-{size}.png"));
        image::save_buffer(&path, &rgba(size), size, size, image::ColorType::Rgba8).map_err(|e| e.to_string())?;
    }
    Ok(())
}
