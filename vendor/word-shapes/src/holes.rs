//! Freeforms with holes: see [`with_holes`].

use craft_wordmodel::freeform::{FreePath, MAX_POINTS};

/// Twice the area of a closed path, positive one way round and negative the other.
fn turn(pts: &[[f32; 2]]) -> f64 {
    let n = pts.len();
    (0..n).map(|i| (pts[i][0] as f64) * (pts[(i + 1) % n][1] as f64) - (pts[(i + 1) % n][0] as f64) * (pts[i][1] as f64)).sum()
}

/// The smallest upright box round a path: left, top, right, bottom.
fn bounds(pts: &[[f32; 2]]) -> [f32; 4] {
    pts.iter().fold([f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

/// Whether a point is inside a closed path (crossings counted: odd is inside).
fn inside(pt: [f32; 2], pts: &[[f32; 2]]) -> bool {
    let n = pts.len();
    let mut odd = false;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        if (a[1] > pt[1]) != (b[1] > pt[1]) && pt[0] < (b[0] - a[0]) * (pt[1] - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
    }
    odd
}

/// Each closed path joined with the holes in it into one path, since the model fills every path by
/// itself. A path lying inside an odd number of the others is a hole, of the smallest path round it,
/// and is turned against that one. The parts follow each other, each ending with its first point
/// given twice; [`apart`] tells them from each other again. A path that is not closed stays as it is,
/// and so does a path whose holes are too many points for one path.
pub fn with_holes(paths: Vec<FreePath>) -> Vec<FreePath> {
    if paths.len() < 2 {
        return paths;
    }
    let boxes: Vec<[f32; 4]> = paths.iter().map(|p| bounds(&p.pts)).collect();
    let holds = |outer: usize, inner: usize| -> bool {
        let (o, i, pt) = (boxes[outer], boxes[inner], paths[inner].pts[0]);
        outer != inner && paths[outer].closed && paths[outer].pts.len() >= 3 && o[0] <= i[0] && o[1] <= i[1] && o[2] >= i[2] && o[3] >= i[3] && inside(pt, &paths[outer].pts)
    };
    // the paths round each path
    let round: Vec<Vec<usize>> = (0..paths.len()).map(|i| if paths[i].closed { (0..paths.len()).filter(|o| holds(*o, i)).collect() } else { Vec::new() }).collect();
    // a hole's outline: of the paths round it, the one with one fewer round itself
    let outline_of = |i: usize| -> Option<usize> {
        (round[i].len() % 2 == 1).then(|| round[i].iter().copied().find(|o| round[*o].len() + 1 == round[i].len())).flatten()
    };
    let outlines: Vec<Option<usize>> = (0..paths.len()).map(outline_of).collect();
    let mut out: Vec<FreePath> = Vec::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        if outlines[i].is_some() {
            // a hole: drawn with its outline
            continue;
        }
        let holes: Vec<usize> = (0..paths.len()).filter(|h| outlines[*h] == Some(i)).collect();
        let total: usize = path.pts.len() + 2 + holes.iter().map(|h| paths[*h].pts.len() + 2).sum::<usize>();
        if holes.is_empty() || total > MAX_POINTS {
            out.push(path.clone());
            // holes too many to join are left out: a filled hole would hide what the shape shows
            continue;
        }
        let mut all: Vec<[f32; 2]> = Vec::with_capacity(total);
        for (n, member) in std::iter::once(i).chain(holes).enumerate() {
            let mut pts = paths[member].pts.clone();
            if (turn(&pts) > 0.0) != (n == 0) {
                pts.reverse();
            }
            let first = pts[0];
            all.extend(pts);
            all.extend([first, first]);
        }
        out.push(FreePath { pts: all, closed: true });
    }
    out
}

/// The parts of a path that [`with_holes`] joined; any other path is one part.
pub fn apart(pts: &[[f32; 2]]) -> Vec<&[[f32; 2]]> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut i = 1;
    while i + 1 < pts.len() {
        if pts[i] == pts[from] && pts[i + 1] == pts[from] {
            out.push(&pts[from..i]);
            from = i + 2;
            i = from + 1;
        } else {
            i += 1;
        }
    }
    if from < pts.len() {
        out.push(&pts[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(a: f32, b: f32) -> FreePath {
        FreePath { pts: vec![[a, a], [b, a], [b, b], [a, b]], closed: true }
    }

    #[test]
    fn a_hole_is_joined_to_its_outline_and_turned_against_it() {
        // a square with a hole, an island in the hole, and another square beside them
        let got = with_holes(vec![square(0.0, 100.0), square(20.0, 80.0), square(40.0, 60.0), square(200.0, 300.0)]);
        assert_eq!(got.len(), 3);
        let parts = apart(&got[0].pts);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], square(0.0, 100.0).pts);
        assert!(turn(parts[0]) > 0.0 && turn(parts[1]) < 0.0 && parts[1].len() == 4);
        assert_eq!((apart(&got[1].pts).len(), got[2].pts.len()), (1, 4));
        // a path that only passes through its first point again is one
        assert_eq!(apart(&[[0.0, 0.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0]]).len(), 1);
    }
}
