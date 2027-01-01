//! How far dots are from the edge of what they show: for edges that fade, shadows, glows and edges
//! that look cut or raised.

/// The square of the way from each of `w` × `h` dots to the nearest one that is `what`, in dots.
pub fn nearest(dots: &[bool], what: bool, w: usize, h: usize) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let mut d: Vec<f32> = dots.iter().map(|v| if *v == what { 0.0 } else { FAR }).collect();
    // Felzenszwalb and Huttenlocher's way: one direction after the other, each the lower edge of a
    // row of parabolas.
    let pass = |f: &[f32]| -> Vec<f32> {
        let n = f.len();
        let (mut v, mut z) = (vec![0usize; n], vec![0.0f32; n + 1]);
        let mut k = 0;
        (z[0], z[1]) = (f32::NEG_INFINITY, f32::INFINITY);
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                if s > z[k] {
                    k += 1;
                }
                v[k] = q;
                z[k] = if k == 0 { f32::NEG_INFINITY } else { s };
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
        k = 0;
        (0..n)
            .map(|q| {
                while z[k + 1] < q as f32 {
                    k += 1;
                }
                let p = v[k];
                (q.abs_diff(p) as f32).powi(2) + f[p]
            })
            .collect()
    };
    if w == 0 || h == 0 || dots.len() < w * h {
        return d;
    }
    for x in 0..w {
        let col = pass(&(0..h).map(|y| d[y * w + x]).collect::<Vec<_>>());
        for (y, v) in col.into_iter().enumerate() {
            d[y * w + x] = v;
        }
    }
    for y in 0..h {
        let row = pass(&d[y * w..(y + 1) * w]);
        d[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    d
}

/// How far each dot is from the edge of what is `inside`, in dots: less than 0 inside.
pub fn far(inside: &[bool], w: usize, h: usize) -> Vec<f32> {
    let (to_in, to_out) = (nearest(inside, true, w, h), nearest(inside, false, w, h));
    inside.iter().zip(to_in.iter().zip(&to_out)).map(|(on, (i, o))| if *on { 0.5 - o.sqrt() } else { i.sqrt() - 0.5 }).collect()
}

/// Which of `w` × `h` dots lie in `rings` (filled wherever they wind round), the middle of the dot
/// `k` across and `l` down being at `at(k, l)`.
pub fn inside(rings: &[Vec<(f32, f32)>], w: usize, h: usize, at: impl Fn(usize, usize) -> (f32, f32)) -> Vec<bool> {
    let mut out = vec![false; w * h];
    let mut cuts: Vec<(f32, i32)> = Vec::new();
    for l in 0..h {
        let y = at(0, l).1;
        cuts.clear();
        for r in rings {
            for k in 0..r.len() {
                let (a, b) = (r[k], r[(k + 1) % r.len()]);
                if (a.1 <= y) != (b.1 <= y) {
                    cuts.push((a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1), if b.1 > a.1 { 1 } else { -1 }));
                }
            }
        }
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut next, mut round) = (0, 0);
        for k in 0..w {
            let x = at(k, l).0;
            while next < cuts.len() && cuts[next].0 <= x {
                round += cuts[next].1;
                next += 1;
            }
            out[l * w + k] = round != 0;
        }
    }
    out
}
