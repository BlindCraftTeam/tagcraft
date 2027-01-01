//! The small pictures Word can make a page border of, drawn here (these are not Word's own pictures,
//! only drawings of the same things). Each is told by a few words on a square of 100 by 100, right way up,
//! or, for a pattern that runs round the page, as it is along the top with the paper's edge above it.

use kurbo::{Affine, BezPath, Point, Shape, Vec2};

/// How a picture goes round the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The right way up on every side.
    Upright,
    /// Turned with the side, each one against the next.
    Turned,
}

/// A colour of a picture: its own, or the border's, this much of it (the rest white).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Own([u8; 3]),
    Border(f32),
}

impl Ink {
    /// The colour as red, green and blue, of a border in `border`.
    pub fn color(self, border: [u8; 3]) -> [u8; 3] {
        match self {
            Ink::Own(c) => c,
            Ink::Border(of) => border.map(|v| (255.0 - (255.0 - f32::from(v)) * of).round().clamp(0.0, 255.0) as u8),
        }
    }
}

/// One part of a picture, on the square of 100 by 100: filled, or a line this wide.
#[derive(Clone, Debug)]
pub struct Part {
    pub path: BezPath,
    pub ink: Ink,
    pub line: Option<f32>,
}

/// The number of the picture a .docx file names: the .doc one's, less 0x40 ([MS-DOC] §2.9.17 BrcType).
pub fn number(name: &str) -> Option<u8> {
    // The names the ISO version of the format has for some.
    let name = match name {
        "triangle1" => "tribal1",
        "triangle2" => "tribal2",
        "triangleCircle1" => "tribal3",
        "triangleCircle2" => "tribal4",
        "shapes1" => "tribal5",
        "shapes2" => "tribal6",
        name => name,
    };
    ART.iter().position(|(own, ..)| own.eq_ignore_ascii_case(name)).and_then(|i| u8::try_from(i).ok())
}

/// How picture `number` goes round, if there is one.
pub fn way(number: u8) -> Option<Way> {
    ART.get(usize::from(number)).map(|(_, way, ..)| *way)
}

/// What picture `number` is made of, back to front; at a corner of the page (the top left one, before
/// it is turned) if `corner`.
pub fn parts(number: u8, corner: bool) -> Vec<Part> {
    let Some((_, way, tile, bend)) = ART.get(usize::from(number)) else { return Vec::new() };
    if !corner || *way == Way::Upright || *bend == "=" {
        return read(tile, false);
    }
    // The lines that run along the side turn the corner; what else is there is told apart.
    let mut out = read(tile, true);
    out.extend(read(bend, false));
    out
}

/// The parts `told` tells of; only the lines running along the side, as they turn a corner, if `bend`.
fn read(told: &str, bend: bool) -> Vec<Part> {
    let mut ink = Ink::Border(1.0);
    let mut out = Vec::new();
    for word in told.split(';') {
        let mut words = word.split_whitespace().peekable();
        let turns = words.peek().and_then(|w| w.strip_suffix('*')).and_then(|n| n.parse::<u32>().ok());
        if turns.is_some() {
            words.next();
        }
        let Some(what) = words.next() else { continue };
        if let Some(color) = what.strip_prefix('f') {
            ink = colour(color);
            continue;
        }
        let n: Vec<f64> = words.filter_map(|w| w.parse().ok()).collect();
        if (what == "L") != bend && bend {
            continue;
        }
        let Some((path, line)) = part(what, &n, bend) else { continue };
        for k in 0..turns.unwrap_or(1) {
            let turned = Affine::rotate_about(f64::from(k) * std::f64::consts::TAU / f64::from(turns.unwrap_or(1)), Point::new(50.0, 50.0)) * path.clone();
            out.push(Part { path: turned, ink, line: line.map(|w| w as f32) });
        }
    }
    out
}

/// `*` for the border's colour, `*50` for half of it, or a colour in three figures.
fn colour(told: &str) -> Ink {
    if let Some(of) = told.strip_prefix('*') {
        return Ink::Border(of.parse::<f32>().map_or(1.0, |v| v / 100.0));
    }
    let v = u16::from_str_radix(told, 16).unwrap_or(0);
    let one = |shift: u16| ((v >> shift) & 15) as u8 * 17;
    Ink::Own([one(8), one(4), one(0)])
}

/// A part's outline, and how wide it is drawn if it is a line.
fn part(what: &str, n: &[f64], bend: bool) -> Option<(BezPath, Option<f64>)> {
    let points = |n: &[f64]| n.chunks_exact(2).map(|p| Point::new(p[0], p[1])).collect::<Vec<_>>();
    let at = |i: usize| n.get(i).copied();
    let oval = |x: f64, y: f64, rx: f64, ry: f64, deg: f64| kurbo::Ellipse::new((x, y), (rx, ry), deg.to_radians()).to_path(0.05);
    let round = |x: f64, y: f64, r: f64, from: f64, to: f64| kurbo::Arc::new((x, y), (r, r), from.to_radians(), (to - from).to_radians(), 0.0);
    Some(match what {
        "c" => (oval(at(0)?, at(1)?, at(2)?, at(2)?, 0.0), None),
        "e" => (oval(at(0)?, at(1)?, at(2)?, at(3)?, at(4).unwrap_or(0.0)), None),
        "r" => (kurbo::Rect::new(at(0)?, at(1)?, at(0)? + at(2)?, at(1)? + at(3)?).to_path(0.1), None),
        "p" => (straight(&points(n), true), None),
        "b" => (smooth(&points(n), true), None),
        "l" => (straight(&points(n.get(1..)?), false), at(0)),
        "w" => (smooth(&points(n.get(1..)?), false), at(0)),
        // a ring, and a part of a disc
        "o" => (oval(at(1)?, at(2)?, at(3)?, at(3)?, 0.0), at(0)),
        "d" => {
            let mut p = round(at(0)?, at(1)?, at(2)?, at(3)?, at(4)?).to_path(0.05);
            p.line_to((at(0)?, at(1)?));
            p.close_path();
            (p, None)
        }
        // a star: its middle, how far its points and what is between them are, how many
        "s" => (straight(&star(n)?, true), None),
        // one half of each of a star's points
        "F" => {
            let (star, middle) = (star(n)?, (at(0)?, at(1)?));
            let mut p = BezPath::new();
            for half in star.chunks_exact(2) {
                p.move_to(middle);
                p.line_to(half[0]);
                p.line_to(half[1]);
                p.close_path();
            }
            (p, None)
        }
        // petals: how many, round where, how far out their middles are, how long and wide
        "P" => {
            let mut p = BezPath::new();
            for k in 0..at(0)? as u32 {
                let turn = at(6).unwrap_or(0.0) + 360.0 * f64::from(k) / at(0)?;
                let (sin, cos) = turn.to_radians().sin_cos();
                p.extend(oval(at(1)? + cos * at(3)?, at(2)? + sin * at(3)?, at(4)?, at(5)?, turn).iter());
            }
            (p, None)
        }
        "h" => {
            let (x, y, w, h) = (at(0)?, at(1)?, at(2)? / 2.0, at(3)? / 2.0);
            let mut p = BezPath::new();
            p.move_to((x, y + h));
            for side in [-1.0, 1.0] {
                let to = |a: f64, b: f64| Point::new(x + side * a * w, y + b * h);
                if side < 0.0 {
                    p.curve_to(to(0.35, 0.55), to(1.0, 0.1), to(1.0, -0.42));
                    p.curve_to(to(1.0, -1.1), to(0.2, -1.2), to(0.0, -0.55));
                } else {
                    p.curve_to(to(0.2, -1.2), to(1.0, -1.1), to(1.0, -0.42));
                    p.curve_to(to(1.0, 0.1), to(0.35, 0.55), to(0.0, 1.0));
                }
            }
            p.close_path();
            (p, None)
        }
        // a spiral: its middle, how far out it goes, how many times round
        "W" => {
            let steps = (at(4)? * 12.0) as u32;
            let on = |k: u32| {
                let part = f64::from(k) / f64::from(steps);
                let (sin, cos) = (part * at(4).unwrap_or(1.0) * std::f64::consts::TAU).sin_cos();
                Point::new(at(1).unwrap_or(0.0) + cos * part * at(3).unwrap_or(0.0), at(2).unwrap_or(0.0) + sin * part * at(3).unwrap_or(0.0))
            };
            (smooth(&(0..=steps).map(on).collect::<Vec<_>>(), false), at(0))
        }
        // a line along the side: how far down its middle is, how wide
        "L" => {
            let (y, w) = (at(0)?, at(1)? / 2.0);
            let corner = [(100.0, y - w), (y - w, y - w), (y - w, 100.0), (y + w, 100.0), (y + w, y + w), (100.0, y + w)];
            let side = [(0.0, y - w), (100.0, y - w), (100.0, y + w), (0.0, y + w)];
            let points: Vec<Point> = if bend { corner.map(Point::from).to_vec() } else { side.map(Point::from).to_vec() };
            (straight(&points, true), None)
        }
        _ => return None,
    })
}

fn star(n: &[f64]) -> Option<Vec<Point>> {
    let [x, y, far, near, points, ..] = *n else { return None };
    Some(
        (0..2 * points as u32)
            .map(|k| Point::new(x, y) + Vec2::from_angle(std::f64::consts::PI * f64::from(k) / points - std::f64::consts::FRAC_PI_2) * if k % 2 == 0 { far } else { near })
            .collect(),
    )
}

fn straight(points: &[Point], closed: bool) -> BezPath {
    let mut p = BezPath::new();
    for (i, at) in points.iter().enumerate() {
        if i == 0 { p.move_to(*at) } else { p.line_to(*at) }
    }
    if closed {
        p.close_path();
    }
    p
}

/// A curve through `points`.
fn smooth(points: &[Point], closed: bool) -> BezPath {
    let n = points.len();
    let mut p = BezPath::new();
    if n < 2 {
        return p;
    }
    let at = |i: isize| if closed { points[i.rem_euclid(n as isize) as usize] } else { points[i.clamp(0, n as isize - 1) as usize] };
    p.move_to(points[0]);
    for i in 0..(if closed { n } else { n - 1 }) as isize {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        p.curve_to(b + (c - a) / 6.0, c - (d - b) / 6.0, c);
    }
    if closed {
        p.close_path();
    }
    p
}

use Way::{Turned as T, Upright as U};

/// Each picture's name, how it goes round, what it is, and what a pattern has at a corner beside the
/// lines that run along it (`=`: the same as elsewhere). In the order of their numbers.
#[rustfmt::skip]
const ART: &[(&str, Way, &str, &str)] = &[
    ("apples", U, "fc22;b 50 28 68 20 88 32 90 58 74 86 60 92 50 88 40 92 26 86 10 58 12 32 32 20;f630;w 5 50 30 52 16 60 6;f3a3;b 56 18 70 6 86 10 74 22;ffff;e 26 46 5 11 20", ""),
    ("mapleMuffins", U, "fc84;p 22 52 78 52 70 92 30 92;f963;l 2 38 54 41 90;l 2 50 54 50 90;l 2 62 54 59 90;fa52;b 14 52 16 32 34 16 50 12 66 16 84 32 86 52 68 58 50 56 32 58;f630;c 36 34 5;c 56 28 5;c 66 44 5;c 44 46 4", ""),
    ("cakeSlice", U, "ffe9;p 8 52 92 40 92 84 8 90;fe7a;p 8 52 92 40 92 48 8 60;p 8 70 92 62 92 68 8 76;ffbd;p 8 52 60 22 92 40;fc22;c 62 22 9;f3a3;w 3 63 14 68 4", ""),
    ("candyCorn", U, "ffd2;b 12 82 30 92 70 92 88 82 80 66 20 66;ff82;p 20 70 80 70 64 36 36 36;ffeb;b 36 37 50 36 64 37 56 14 50 8 44 14", ""),
    ("iceCreamCones", U, "fd95;p 26 46 74 46 50 96;fa62;l 2 36 46 56 84;l 2 52 46 62 74;l 2 64 46 44 84;l 2 48 46 38 74;ffab;b 22 48 20 26 36 8 50 5 64 8 80 26 78 48 64 44 50 52 36 44", ""),
    ("champagneBottle", U, "f263;p 38 96 38 50 45 38 45 16 55 16 55 38 62 50 62 96;fdb4;p 44 16 56 16 56 32 44 32;ffec;r 38 60 24 20;fb84;r 45 6 10 9;fdb4;c 70 12 4;c 80 24 3;c 30 10 3;c 22 22 4", ""),
    ("partyGlass", U, "f9cf;p 14 14 86 14 50 52;f358;l 4 10 12 90 12 50 54 10 12;l 4 50 54 50 90;l 5 30 92 70 92;f3a3;c 54 26 8;fc22;c 56 26 3;l 2 30 6 62 34", ""),
    ("christmasTree", U, "f852;r 44 82 12 14;f184;p 50 8 72 36 62 36 82 60 68 60 92 84 8 84 32 60 18 60 38 36 28 36;ffd2;s 50 10 10 4 5;fd33;c 46 42 4;c 60 56 4;c 34 72 4;c 72 76 4;f7bf;c 52 70 4;c 56 30 3;c 40 56 3", ""),
    ("trees", U, "f852;r 45 64 10 32;f2a3;b 50 4 76 16 88 40 76 64 50 70 24 64 12 40 24 16;f5c5;b 40 16 52 20 48 34 32 38 26 28", ""),
    ("palmsColor", U, "fdb6;e 48 94 36 4;fa62;w 7 46 94 48 70 56 42;f2a3;b 56 42 34 26 10 38 30 34;b 56 42 40 16 18 14 40 22;b 56 42 58 14 76 4 66 22;b 56 42 78 26 94 36 74 34;b 56 42 74 44 84 66 68 52;b 56 42 38 44 24 62 42 50", ""),
    ("balloons3Colors", U, "f666;w 1.5 28 52 36 74 50 96;w 1.5 52 40 50 70 50 96;w 1.5 76 52 64 74 50 96;fd33;e 28 36 17 21;f36d;e 74 36 17 21;ffc2;e 51 24 17 21;ffff;e 22 28 3 6 20;e 68 28 3 6 20;e 45 16 3 6 20", ""),
    ("balloonsHotAir", U, "fd33;b 50 4 78 14 86 38 72 60 58 72 42 72 28 60 14 38 22 14;ffd2;b 50 4 60 20 62 44 54 72 46 72 38 44 40 20;f852;l 2 42 72 44 84;l 2 58 72 56 84;r 41 82 18 13", ""),
    ("partyFavor", U, "fd33;p 8 88 60 26 78 44;ffd2;p 24 69 37 53 50 69 34 77;f36d;e 69 35 6 14 -45;f3a3;w 3 74 30 80 12 92 16 84 26;fd3d;w 3 76 40 94 44 92 60 82 52", ""),
    ("confettiStreamers", U, "fd33;w 5 6 20 24 36 40 14 58 34 74 12 94 28;f36d;w 5 6 60 26 44 44 66 62 46 80 66 94 52;f3a3;w 5 8 90 28 74 46 92 64 74 92 88;ffc2;c 18 8 4;c 88 78 4;c 50 54 4;fd3d;c 88 8 4;c 14 44 3", ""),
    ("hearts", U, "fd23;h 50 50 84 80", ""),
    ("heartBalloon", U, "f666;w 2 50 70 44 84 54 98;fd23;h 50 38 72 66;ffff;e 28 26 4 9 30", ""),
    ("stars3D", U, "ffd2;s 50 54 47 18 5;fb80;F 50 54 47 18 5", ""),
    ("starsShadowed", U, "f999;s 57 58 41 16 5;ffc2;s 46 47 41 16 5", ""),
    ("stars", U, "ffc2;s 50 54 48 19 5", ""),
    ("sun", U, "ff92;s 50 50 47 28 12;ffd2;c 50 50 26;f630;c 42 45 3;c 58 45 3;w 3 40 57 50 63 60 57", ""),
    ("earth2", U, "f39d;c 50 50 45;f3a3;b 38 12 58 10 60 26 48 36 52 46 40 48 30 38 22 40 18 26;b 50 50 66 54 70 66 58 86 50 88 46 68;b 78 26 90 40 92 58 82 52 74 38", ""),
    ("earth1", U, "f39d;c 50 50 45;f3a3;b 44 10 70 12 84 28 76 40 58 36 46 30 36 22;b 48 40 68 42 74 56 64 76 56 84 50 66 40 54", ""),
    ("peopleHats", U, "fd33;b 50 52 70 56 84 78 84 96 16 96 16 78 30 56;ffcb;c 50 36 18;f36d;p 32 27 68 27 50 4;ffd2;c 50 6 5;f333;c 44 35 2.5;c 56 35 2.5;w 2.5 42 43 50 47 58 43", ""),
    ("sombrero", U, "fda5;b 50 14 62 22 68 52 94 50 98 62 76 78 50 82 24 78 2 62 6 50 32 52 38 22;fd33;w 5 33 52 50 58 67 52;f3a3;w 3 8 62 28 72 50 75 72 72 92 62", ""),
    ("pencils", U, "ffc2;p 14 72 66 20 80 34 28 86;ffdb;p 14 72 28 86 6 94;f333;p 6 94 9 85 15 91;fbbb;p 66 20 72 14 86 28 80 34;fe78;b 72 14 80 8 92 20 86 28;fd92;l 2 21 79 73 27", ""),
    ("packages", U, "f36d;r 12 40 76 52;f25b;r 8 28 84 16;ffd2;r 44 28 12 64;b 50 28 34 26 22 14 32 6 44 14;b 50 28 66 26 78 14 68 6 56 14", ""),
    ("clocks", U, "fda3;c 50 50 46;ffff;c 50 50 38;f333;4* l 3 50 14 50 21;l 5 50 50 50 26;l 5 50 50 66 58;c 50 50 4", ""),
    ("firecrackers", U, "fd22;r 36 30 28 64;ffd2;r 36 40 28 8;r 36 76 28 8;f777;w 3 50 30 52 18 64 14;ff92;s 72 14 14 5 8", ""),
    ("rings", U, "fdb3;o 7 36 60 25;o 7 64 60 25;f7be;p 36 34 24 20 31 10 41 10 48 20", ""),
    ("mapPins", U, "f888;p 47 56 53 56 50 96;fd33;c 50 32 26;ffaa;e 42 24 6 8 30", ""),
    ("confetti", U, "fd33;r 10 12 14 14;f36d;c 50 20 8;ffc2;p 76 8 92 20 72 26;f3a3;p 12 52 28 44 26 64;fd3d;r 44 48 13 13;ff82;c 82 56 8;f36d;p 10 82 26 78 22 94;fd33;c 52 86 7;f3a3;r 76 78 13 13", ""),
    ("creaturesButterfly", U, "ff92;b 48 48 34 14 10 8 6 30 20 48;b 52 48 66 14 90 8 94 30 80 48;fd52;b 48 50 22 52 14 72 26 88 42 74;b 52 50 78 52 86 72 74 88 58 74;f333;e 50 50 4 26;w 2 49 26 42 12 36 8;w 2 51 26 58 12 64 8;ffff;c 20 24 5;c 80 24 5", ""),
    ("creaturesLadyBug", U, "f222;c 50 22 15;l 3 42 12 34 4;l 3 58 12 66 4;l 4 12 40 88 40;l 4 8 62 92 62;l 4 14 84 86 84;fd22;e 50 58 34 38;f222;l 3 50 20 50 96;c 34 46 6;c 66 46 6;c 34 70 6;c 66 70 6", ""),
    ("creaturesFish", U, "fe62;p 34 32 52 10 62 38;ff92;p 66 50 94 26 94 74;b 6 50 24 28 50 26 74 44 74 56 50 74 24 72;ffff;c 24 46 6;f222;c 23 46 3;fd62;w 3 38 36 44 50 38 64", ""),
    ("birdsFlight", U, "f579;b 50 56 36 36 14 30 4 44 22 42 40 62 50 70 60 62 78 42 96 44 86 30 64 36", ""),
    ("scaredCat", U, "f222;b 16 40 8 30 14 26 24 30 34 24 56 16 74 24 80 44 80 70 82 94 74 94 70 66 56 54 40 60 38 94 30 94 28 60 20 48;p 8 32 8 16 16 26;p 16 26 24 16 26 32;w 6 78 36 90 26 88 8;ffd2;c 13 34 2.5;c 21 35 2.5", ""),
    ("bats", U, "f333;b 50 40 58 34 74 20 96 28 86 40 80 56 70 50 62 62 50 78 38 62 30 50 20 56 14 40 4 28 26 20 42 34;p 43 42 43 26 50 36;p 50 36 57 26 57 42;fd33;c 47 44 2;c 53 44 2", ""),
    ("flowersRoses", U, "f3a3;b 50 70 22 62 8 78 28 88;b 50 70 78 62 92 78 72 88;fd45;c 50 42 33;ffab;w 4 50 42 56 38 58 46 48 52 40 44 44 32 60 30 68 42 62 58;fb23;w 3 28 36 24 50 34 64 52 68", ""),
    ("flowersRedRose", U, "f3a3;w 4 50 44 52 70 46 96;b 51 68 70 56 84 62 68 74;b 49 80 32 68 20 74 34 84;fd22;b 50 6 68 10 74 28 62 46 50 50 38 46 26 28 32 10;f911;w 3 40 16 50 24 60 16;w 3 36 28 50 38 64 28", ""),
    ("poinsettias", U, "f283;P 4 50 50 32 15 9 45;fd22;P 8 50 50 27 20 8 22.5;fe55;P 5 50 50 14 13 6 -90;ffd2;c 46 47 4;c 54 47 4;c 50 55 4", ""),
    ("holly", U, "f183;b 48 52 36 48 30 36 18 36 8 18 24 20 34 10 44 22 52 38;b 52 52 64 48 70 36 82 36 92 18 76 20 66 10 56 22 48 38;fd22;c 41 66 12;c 61 66 12;c 51 82 12;ffaa;c 37 62 3;c 57 62 3;c 47 78 3", ""),
    ("flowersTiny", U, "f3a3;w 3 50 58 50 94;b 50 84 62 72 74 72 64 84;fd6d;P 5 50 36 18 14 11 -90;ffd2;c 50 36 9", ""),
    ("flowersPansy", U, "f62a;e 34 28 20 22;e 66 28 20 22;fa6d;e 26 56 20 18;e 74 56 20 18;ffd2;e 50 72 24 22;f314;c 50 52 9;w 2 50 56 44 74;w 2 50 56 56 74;w 2 50 56 50 78", ""),
    ("flowersModern2", U, "f36d;P 6 50 50 27 19 12;ffc2;c 50 50 13;f3a3;c 50 50 6", ""),
    ("flowersModern1", U, "f3a3;P 4 50 50 36 10 5;fd33;P 4 50 50 25 22 17 45;ff92;c 50 50 14", ""),
    ("whiteFlowers", U, "f888;P 5 50 52 25 21 18 -90;ffff;P 5 50 52 25 19 16 -90;ffc2;c 50 52 11", ""),
    ("vine", T, "f3a3;w 4 0 50 25 30 50 50 75 70 100 50;b 25 32 34 8 50 10 42 28;b 75 68 66 92 50 90 58 72;f83a;c 14 62 6;c 24 66 6;c 18 74 6;c 82 36 5;c 90 30 5", "f3a3;w 4 100 50 72 34 40 40 34 72 50 100;b 40 40 20 34 14 14 34 20;f83a;c 62 62 6;c 72 66 6;c 66 74 6"),
    ("flowersDaisies", U, "f888;P 12 50 50 30 17 7;ffff;P 12 50 50 30 15 5.5;ffc2;c 50 50 14", ""),
    ("flowersBlockPrint", U, "f246;r 4 4 92 92;ffff;P 4 50 50 22 18 12;fd33;P 4 50 50 22 18 8 45;ffd2;c 50 50 8", ""),
    ("decoArchColor", T, "f269;r 0 0 100 100;fc84;d 50 100 46 180 360;f269;d 50 100 34 180 360;fd33;d 50 100 24 180 360", "f269;r 0 0 100 100;fc84;d 100 100 86 180 270;f269;d 100 100 66 180 270;fd33;d 100 100 46 180 270"),
    ("fans", U, "fd33;d 50 82 58 215 325;ffd2;l 2 50 82 11 55;l 2 50 82 25 36;l 2 50 82 50 25;l 2 50 82 75 36;l 2 50 82 89 55;d 50 82 21 215 325;f630;c 50 82 5", ""),
    ("film", T, "f222;r 0 10 100 80;ffff;r 6 15 12 9;r 31 15 12 9;r 56 15 12 9;r 81 15 12 9;r 6 76 12 9;r 31 76 12 9;r 56 76 12 9;r 81 76 12 9;fbbb;r 6 32 88 36", "f222;p 10 10 100 10 100 90 90 90 90 100 10 100;fbbb;r 34 34 34 34"),
    ("lightning1", U, "ffd2;p 58 4 20 54 44 54 30 96 82 40 54 40 76 4;fc90;l 2 58 4 20 54 44 54 30 96 82 40 54 40 76 4 58 4", ""),
    ("compass", U, "f36d;c 50 50 46;ffff;c 50 50 39;fd33;p 50 12 58 50 42 50;f333;p 50 88 58 50 42 50;f999;p 12 50 50 43 50 57;p 88 50 50 43 50 57;ffd2;c 50 50 5", ""),
    ("doubleD", U, "f36d;d 8 50 44 270 450;ffff;d 18 50 24 270 450;fd33;d 54 50 44 270 450;ffff;d 64 50 24 270 450", ""),
    ("classicalWave", T, "f258;L 92 10;b 0 90 10 50 36 20 66 22 82 40 76 58 62 60 56 50 66 46 64 38 50 36 38 56 48 78 100 90", "f258;c 46 46 24;ffff;c 46 46 12"),
    ("shadowedSquares", U, "f999;r 26 26 68 68;f36d;r 8 8 68 68", ""),
    ("twistedLines1", T, "fd33;w 9 0 50 25 20 50 50 75 80 100 50;f36d;w 9 0 50 25 80 50 50 75 20 100 50", "fd33;w 9 100 50 72 22 34 34 22 72 50 100;f36d;w 9 100 50 82 70 74 74 70 82 50 100"),
    ("waveline", T, "f36d;w 10 0 50 25 25 50 50 75 75 100 50", "f36d;w 10 100 50 66 34 34 66 50 100"),
    ("quadrants", U, "fd33;d 50 50 45 180 270;f36d;d 50 50 45 270 360;ffc2;d 50 50 45 0 90;f3a3;d 50 50 45 90 180", ""),
    ("checkedBarColor", T, "fd33;r 0 10 50 40;r 50 50 50 40;f36d;r 50 10 50 40;r 0 50 50 40", "fd33;p 10 10 100 10 100 90 90 90 90 100 10 100;f36d;r 10 10 40 40;r 50 50 40 40"),
    ("swirligig", U, "fd33;W 8 50 50 44 2.5;f36d;c 50 50 7", ""),
    ("pushPinNote1", U, "f999;r 18 22 72 72;ffe8;r 12 16 72 72;f999;l 2 22 44 74 44;l 2 22 58 74 58;l 2 22 72 60 72;fd33;c 48 18 9;ffaa;c 45 15 3", ""),
    ("pushPinNote2", U, "f999;p 20 26 88 16 94 84 26 94;fbdf;p 14 20 82 10 88 78 20 88;f579;l 2 26 42 76 35;l 2 28 56 78 49;l 2 30 70 66 65;f3a3;c 48 16 9;fcfc;c 45 13 3", ""),
    ("pumpkin1", U, "f*;b 50 26 70 20 92 36 92 66 74 88 50 90 26 88 8 66 8 36 30 20;w 7 50 28 52 14 62 8;ffff;p 26 50 42 50 34 37;p 58 50 74 50 66 37;p 46 60 54 60 50 52;b 20 62 36 70 50 72 64 70 80 62 66 80 50 84 34 80", ""),
    ("eggsBlack", U, "f*;b 50 6 70 22 82 52 76 80 50 94 24 80 18 52 30 22;ffff;w 5 22 44 36 52 50 44 64 52 78 44;w 5 22 64 36 72 50 64 64 72 78 64;c 50 26 5;c 38 32 4;c 62 32 4", ""),
    ("cup", U, "f*;p 14 30 72 30 64 84 22 84;o 6 72 52 15;w 3 32 24 28 14 34 6;w 3 50 24 46 14 52 6;r 6 88 74 6", ""),
    ("heartGray", U, "f*50;h 50 50 84 80", ""),
    ("gingerbreadMan", U, "f*;c 50 22 18;b 50 34 62 40 88 38 90 50 66 56 66 68 76 88 64 96 50 76 36 96 24 88 34 68 34 56 10 50 12 38 38 40;ffff;c 44 20 3;c 56 20 3;w 2.5 42 28 50 32 58 28;c 50 48 3;c 50 60 3", ""),
    ("babyPacifier", U, "f*;e 50 24 16 20;e 50 50 38 10;o 6 50 76 17;ffff;e 45 20 4 8", ""),
    ("babyRattle", U, "f*;c 62 34 29;l 10 44 54 18 84;c 16 86 10;ffff;c 62 34 21;f*;c 54 30 6;c 70 28 6;c 63 43 6", ""),
    ("cabins", U, "f*;r 70 12 10 26;p 50 8 96 48 4 48;r 14 48 72 46;ffff;r 42 64 16 30;r 22 60 12 12;r 66 60 12 12", ""),
    ("houseFunky", U, "f*;p 20 40 84 34 78 94 26 94;p 8 44 56 6 96 34;ffff;p 42 62 58 60 57 94 43 94;c 34 52 6;c 70 49 6", ""),
    ("starsBlack", U, "f*;s 50 54 48 19 5", ""),
    ("snowflakes", U, "f*;6* l 5 50 50 50 5;6* l 4 37 9 50 22 63 9;6* l 4 41 25 50 34 59 25", ""),
    ("snowflakeFancy", U, "f*;8* l 3 50 50 50 8;8* p 50 3 56 13 50 23 44 13;8* l 3 42 27 50 35 58 27;o 4 50 50 13;c 50 50 5", ""),
    ("skyrocket", U, "f*;p 50 6 62 26 62 66 38 66 38 26;p 38 46 22 74 38 66;p 62 46 78 74 62 66;b 42 70 58 70 54 84 50 96 46 84;ffff;c 50 36 6", ""),
    ("seattle", U, "f*;p 47 24 53 24 58 96 42 96;e 50 26 22 5;p 34 22 66 22 56 14 44 14;l 2 50 14 50 2;r 4 62 16 34;r 22 50 14 46;r 66 56 14 40;r 82 68 14 28", ""),
    ("musicNotes", U, "f*;e 28 80 15 11 -20;e 74 70 15 11 -20;r 37 20 6 60;r 83 10 6 60;p 37 20 89 8 89 24 37 36", ""),
    ("palmsBlack", U, "f*;e 48 94 36 4;w 7 46 94 48 70 56 42;b 56 42 34 26 10 38 30 34;b 56 42 40 16 18 14 40 22;b 56 42 58 14 76 4 66 22;b 56 42 78 26 94 36 74 34;b 56 42 74 44 84 66 68 52;b 56 42 38 44 24 62 42 50", ""),
    ("mapleLeaf", U, "f*;p 50 4 59 22 70 17 66 42 80 30 84 38 96 36 90 50 96 56 70 74 72 82 53 78 53 97 47 97 47 78 28 82 30 74 4 56 10 50 4 36 16 38 20 30 34 42 30 17 41 22", ""),
    ("paperClips", U, "f*;w 5 40 30 40 68 50 78 60 68 60 24 48 10 34 24 34 76 51 94 69 76 69 34", ""),
    ("shorebirdTracks", U, "f*;l 6 50 92 50 10;l 6 50 68 20 28;l 6 50 68 80 28;c 50 90 6", ""),
    ("people", U, "f*;c 50 18 13;p 34 36 66 36 72 62 62 62 62 96 52 96 52 68 48 68 48 96 38 96 38 62 28 62", ""),
    ("peopleWaving", U, "f*;c 50 20 13;l 9 62 42 84 12;l 9 38 42 18 62;p 34 38 66 38 63 96 53 96 50 68 47 96 37 96", ""),
    ("eclipsingSquares2", U, "f*;r 6 6 58 58;f*50;r 36 36 58 58;ffff;r 36 36 28 28", ""),
    ("hypnotic", U, "f*;o 6 50 50 44;o 6 50 50 31;o 6 50 50 18;c 50 50 7", ""),
    ("diamondsGray", U, "f*50;p 50 4 96 50 50 96 4 50;f*;p 50 28 72 50 50 72 28 50", ""),
    ("decoArch", T, "f*;r 0 0 100 100;ffff;d 50 100 46 180 360;f*;d 50 100 34 180 360;ffff;d 50 100 20 180 360", "f*;r 0 0 100 100;ffff;d 100 100 86 180 270;f*;d 100 100 66 180 270;ffff;d 100 100 46 180 270"),
    ("decoBlocks", T, "f*;r 4 8 42 84;ffff;r 14 20 22 26;f*;r 54 8 42 38;f*50;r 54 54 42 38", "f*;r 8 8 84 84;ffff;r 24 24 52 52;f*50;r 36 36 28 28"),
    ("circlesLines", T, "f*;L 50 5;ffff;c 50 50 30;f*;o 6 50 50 28;c 50 50 10", "ffff;c 50 50 38;f*;o 6 50 50 36;c 50 50 16"),
    ("papyrus", U, "f*;w 5 50 96 52 74 50 50;l 3 50 52 12 42;l 3 50 52 18 22;l 3 50 52 32 9;l 3 50 52 50 4;l 3 50 52 68 9;l 3 50 52 82 22;l 3 50 52 88 42;c 12 42 4;c 18 22 4;c 32 9 4;c 50 5 4;c 68 9 4;c 82 22 4;c 88 42 4;d 50 60 18 200 340", ""),
    ("woodwork", T, "f*;r 2 10 96 80;ffff;w 2 6 28 30 32 60 26 94 30;w 2 6 50 24 44 50 40 76 46 94 50;w 2 6 72 40 76 70 70 94 72;w 2 38 50 50 46 62 50 50 54 38 50", "f*;p 10 10 100 10 100 90 90 90 90 100 10 100;ffff;l 3 10 10 90 90"),
    ("weavingBraid", T, "f*;w 14 0 28 25 50 50 72 75 50 100 28;ffff;w 22 25 50 50 28 75 50;w 22 0 72 25 50;w 22 75 50 100 72;f*;w 14 0 72 25 50 50 28 75 50 100 72", "f*;w 14 100 28 60 24 24 60 28 100;w 14 100 72 80 76 76 80 72 100"),
    ("weavingRibbon", T, "f*50;p 50 20 100 20 50 80 0 80;f*;p 0 20 50 20 100 80 50 80", "f*;p 20 20 100 20 100 80 80 80 80 100 20 100"),
    ("weavingAngles", T, "f*;p 0 10 20 10 60 50 20 90 0 90 40 50;f*50;p 50 10 70 10 100 40 100 60 70 90 50 90 90 50", "f*;p 10 10 90 10 10 90;f*50;p 90 24 90 90 24 90"),
    ("archedScallops", T, "f*;L 92 10;d 50 90 48 180 360;ffff;d 50 90 34 180 360;f*;d 50 90 20 180 360", "f*;d 88 88 80 180 270;ffff;d 88 88 62 180 270;f*;d 88 88 44 180 270"),
    ("safari", T, "f*;L 6 6;L 94 6;b 4 10 22 10 34 50 20 90 6 90 18 50;b 40 10 54 10 68 52 60 90 46 90 50 50;b 76 10 92 10 98 40 88 90 78 90 84 46", "f*;b 20 20 44 20 90 60 90 84 50 60;b 20 34 34 50 70 90 40 90 22 70;b 60 14 90 14 90 40"),
    ("celticKnotwork", T, "f*;w 18 0 50 25 20 50 50 75 80 100 50;ffff;w 8 0 50 25 20 50 50 75 80 100 50;f*;w 18 0 50 25 80 50 50 75 20 100 50;ffff;w 8 0 50 25 80 50 50 75 20 100 50", "f*;w 18 100 50 70 20 26 26 20 70 50 100;ffff;w 8 100 50 70 20 26 26 20 70 50 100;f*;w 18 100 50 78 74 74 78 50 100;ffff;w 8 100 50 78 74 74 78 50 100;f*;o 5 50 50 12"),
    ("crazyMaze", T, "f*;l 7 0 12 88 12 88 62 36 62 36 40 62 40;l 7 100 88 12 88 12 34", "f*;l 7 100 12 12 12 12 100;l 7 100 88 88 88 88 100;l 7 64 64 36 64 36 36 64 36"),
    ("eclipsingSquares1", U, "f*;r 4 4 72 72;ffff;r 14 14 52 52;f*;r 28 28 68 68;ffff;r 38 38 48 48", ""),
    ("birds", U, "f*;b 8 36 20 22 34 26 44 42 66 52 94 60 74 66 54 74 34 70 22 54;p 2 38 14 31 14 42;l 3 44 72 42 90;l 3 52 72 52 90;ffff;c 22 32 2.5;w 3 40 52 54 60 68 58", ""),
    ("flowersTeacup", U, "f*;p 20 56 80 56 70 90 30 90;r 16 91 68 5;o 5 80 68 10;P 5 34 40 11 8 6;P 5 66 40 11 8 6;P 5 50 22 11 8 6;ffff;c 34 40 4;c 66 40 4;c 50 22 4", ""),
    ("northwest", U, "f*;b 4 50 24 18 76 18 96 50 76 82 24 82;ffff;b 14 50 32 28 68 28 86 50 68 72 32 72;f*;c 50 50 17;ffff;c 50 50 7", ""),
    ("southwest", T, "f*;L 95 6;p 0 88 0 74 14 74 14 56 28 56 28 38 42 38 42 14 58 14 58 38 72 38 72 56 86 56 86 74 100 74 100 88;ffff;r 42 56 16 18", "f*;p 14 14 88 14 88 88 14 88;ffff;p 51 30 72 51 51 72 30 51;f*;p 51 40 62 51 51 62 40 51"),
    ("tribal6", T, "f*;L 92 10;p 4 14 30 14 17 78;p 37 14 63 14 50 78;p 70 14 96 14 83 78", "f*;p 14 14 82 40 40 82"),
    ("tribal4", U, "f*;p 50 4 96 50 50 96 4 50;ffff;c 50 50 21;f*;c 50 50 10", ""),
    ("tribal3", T, "f*;L 8 7;L 92 7;o 7 50 50 24;c 50 50 9", "f*;o 7 50 50 24;c 50 50 9"),
    ("tribal2", T, "f*;L 8 7;L 92 7;p 8 20 92 20 50 48;p 8 80 92 80 50 52", "f*;p 22 22 78 22 22 78;p 82 36 82 82 36 82"),
    ("tribal5", T, "f*;L 10 11;l 8 -2 84 25 30 50 80 75 30 102 84", "f*;l 8 100 80 36 36 80 100"),
    ("xIllusions", U, "f*;r 4 4 92 92;ffff;p 4 4 50 40 96 4 60 50 96 96 50 60 4 96 40 50", ""),
    ("zanyTriangles", U, "f*;p 8 12 52 20 20 56;p 60 8 94 44 62 50;p 40 56 78 62 44 94;f*50;p 6 66 30 72 12 94;p 82 62 94 92 66 88", ""),
    ("pyramids", U, "f*;p 50 10 50 90 4 90;f*50;p 50 10 96 90 50 90", ""),
    ("pyramidsAbove", U, "f*25;p 6 6 94 6 50 50;f*50;p 94 6 94 94 50 50;f*;p 94 94 6 94 50 50;f*75;p 6 94 6 6 50 50", ""),
    ("confettiGrays", U, "f*;r 10 12 14 14;f*50;c 50 20 8;f*75;p 76 8 92 20 72 26;f*50;p 12 52 28 44 26 64;f*25;r 44 48 13 13;f*;c 82 56 8;f*50;p 10 82 26 78 22 94;f*75;c 52 86 7;f*50;r 76 78 13 13", ""),
    ("confettiOutline", U, "f*;l 2 10 12 24 12 24 26 10 26 10 12;o 2 50 20 8;l 2 76 8 92 20 72 26 76 8;l 2 12 52 28 44 26 64 12 52;l 2 44 48 57 48 57 61 44 61 44 48;o 2 82 56 8;l 2 10 82 26 78 22 94 10 82;o 2 52 86 7;l 2 76 78 89 78 89 91 76 91 76 78", ""),
    ("confettiWhite", T, "f*;r 0 0 100 100;ffff;r 10 12 14 14;c 50 20 8;p 76 8 92 20 72 26;p 12 52 28 44 26 64;r 44 48 13 13;c 82 56 8;p 10 82 26 78 22 94;c 52 86 7;r 76 78 13 13", "="),
    ("mosaic", T, "f*;r 3 3 28 28;r 69 36 28 28;r 36 69 28 28;f*50;r 36 3 28 28;r 3 36 28 28;r 69 69 28 28;f*25;r 69 3 28 28;r 36 36 28 28;r 3 69 28 28", "="),
    ("lightning2", U, "f*;p 58 4 20 54 44 54 30 96 82 40 54 40 76 4", ""),
    ("heebieJeebies", U, "f*;w 6 10 20 30 8 40 30 20 44 34 60 60 50 58 26 80 16 90 40 72 56 84 78 60 92 36 82 16 92", ""),
    ("lightBulb", U, "f*;c 50 34 29;p 34 54 66 54 60 72 40 72;r 40 75 20 6;r 42 84 16 6;ffff;w 3 42 60 42 32 50 42 58 32 58 60", ""),
    ("gradient", T, "f*;L 10 20;f*80;L 30 20;f*60;L 50 20;f*40;L 70 20;f*20;L 90 20", ""),
    ("triangleParty", U, "f*;p 50 6 96 88 4 88;ffff;p 50 28 78 78 22 78;f*;p 50 46 64 71 36 71", ""),
    ("twistedLines2", T, "f*;w 7 0 50 25 20 50 50 75 80 100 50;w 7 0 50 25 80 50 50 75 20 100 50", "f*;w 7 100 50 72 22 34 34 22 72 50 100;w 7 100 50 82 70 74 74 70 82 50 100"),
    ("moons", U, "f*;b 64 5 36 8 14 28 9 54 22 82 48 95 76 88 90 70 66 74 46 62 42 40 50 18", ""),
    ("ovals", U, "f*;e 50 50 47 32;ffff;e 50 50 35 21;f*;e 50 50 22 10", ""),
    ("doubleDiamonds", U, "f*;p 28 14 53 50 28 86 3 50;p 72 14 97 50 72 86 47 50;ffff;p 28 34 39 50 28 66 17 50;p 72 34 83 50 72 66 61 50", ""),
    ("chainLink", T, "f*;r 0 44 26 12;r 74 44 26 12;e 50 50 36 24;ffff;e 50 50 25 13", "f*;p 44 44 100 44 100 56 56 56 56 100 44 100;c 50 50 26;ffff;c 50 50 14"),
    ("triangles", T, "f*;p 0 90 50 10 100 90", "f*;p 10 10 100 90 90 90 90 100"),
    ("tribal1", T, "f*;L 8 7;L 92 7;p 50 20 94 80 6 80", "f*;p 22 22 82 50 50 82"),
    ("marqueeToothed", T, "f*;r 0 22 100 68;p 0 24 12.5 6 25 24;p 25 24 37.5 6 50 24;p 50 24 62.5 6 75 24;p 75 24 87.5 6 100 24;ffff;c 25 56 15;c 75 56 15", "f*;p 22 22 100 22 100 90 90 90 90 100 22 100;p 24 24 36 6 48 24;p 48 24 61 6 74 24;p 74 24 87 6 100 24;p 24 24 6 36 24 48;p 24 48 6 61 24 74;p 24 74 6 87 24 100;ffff;c 56 56 16"),
    ("sharksTeeth", T, "f*;p 0 8 100 8 50 92", "f*;p 8 8 100 8 8 100"),
    ("sawtooth", T, "f*;p 0 90 100 10 100 90", "f*;p 10 10 100 90 90 90 90 100"),
    ("sawtoothGray", T, "f*50;p 0 90 100 10 100 90", "f*50;p 10 10 100 90 90 90 90 100"),
    ("postageStamp", T, "f*;r 0 36 100 54;ffff;d 0 36 16 0 90;d 50 36 16 0 180;d 100 36 16 90 180", "f*;p 36 36 100 36 100 90 90 90 90 100 36 100;ffff;c 36 36 16;d 100 36 16 90 180;d 36 100 16 270 360"),
    ("weavingStrips", T, "f*;r 0 10 50 20;r 0 40 50 20;r 0 70 50 20;r 55 10 11 80;r 70 10 11 80;r 85 10 11 80", "f*;r 10 10 80 20;r 10 40 80 20;r 10 70 80 20"),
    ("zigZag", T, "f*;l 14 -3 81.6 50 18 103 81.6", "f*;l 14 100 78 24 24 78 100"),
    ("crossStitch", T, "f*;l 9 8 8 42 42;l 9 42 8 8 42;l 9 58 8 92 42;l 9 92 8 58 42;l 9 8 58 42 92;l 9 42 58 8 92;l 9 58 58 92 92;l 9 92 58 58 92", "="),
    ("gems", U, "f*;p 26 14 74 14 96 40 50 94 4 40;ffff;l 3 4 40 96 40;l 3 26 14 36 40 50 94;l 3 74 14 64 40 50 94;l 3 36 40 50 14 64 40", ""),
    ("circlesRectangles", T, "f*;r 4 26 44 48;c 76 50 22;ffff;r 14 38 24 24;c 76 50 10", "f*;c 50 50 36;ffff;c 50 50 19"),
    ("cornerTriangles", U, "f*;p 6 6 46 6 6 46;p 94 94 54 94 94 54;f*50;p 94 6 94 46 54 6;p 6 94 6 54 46 94", ""),
    ("creaturesInsects", U, "f*;c 50 20 10;e 50 41 8 12;e 50 73 14 21;l 3 46 38 16 24;l 3 54 38 84 24;l 3 46 43 12 48;l 3 54 43 88 48;l 3 46 48 18 78;l 3 54 48 82 78;w 2.5 46 12 38 6 30 6;w 2.5 54 12 62 6 70 6", ""),
    ("zigZagStitch", T, "f*;L 6 5;L 94 5;l 6 -2 82 25 22 50 78 75 22 102 82", "f*;l 6 100 78 28 28 78 100"),
    ("checkered", T, "f*;r 0 0 25 25;r 50 0 25 25;r 25 25 25 25;r 75 25 25 25;r 0 50 25 25;r 50 50 25 25;r 25 75 25 25;r 75 75 25 25", "="),
    ("checkedBarBlack", T, "f*;L 10 4;L 90 4;r 0 10 50 40;r 50 50 50 40", "f*;r 10 10 40 40;r 50 50 40 40;r 90 10 10 40;r 10 90 40 10"),
    ("marquee", T, "f*;L 50 80;ffff;c 25 50 15;c 75 50 15", "ffff;c 50 50 16"),
    ("basicWhiteDots", T, "f*;L 50 100;ffff;c 25 50 14;c 75 50 14", "ffff;c 50 50 14"),
    ("basicWideMidline", T, "f*;L 50 100;ffff;L 50 14", ""),
    ("basicWideOutline", T, "f*;L 50 100;ffff;L 20 10", ""),
    ("basicWideInline", T, "f*;L 50 100;ffff;L 80 10", ""),
    ("basicThinLines", T, "f*;L 10 8;L 36 8;L 63 8;L 90 8", ""),
    ("basicWhiteDashes", T, "f*;L 50 100;ffff;r 20 42 60 16", "ffff;r 42 42 16 16"),
    ("basicWhiteSquares", T, "f*;L 50 100;ffff;r 13 38 24 24;r 63 38 24 24", "ffff;r 38 38 24 24"),
    ("basicBlackSquares", T, "f*;r 10 35 30 30;r 60 35 30 30", "f*;r 35 35 30 30"),
    ("basicBlackDashes", T, "f*;r 15 38 70 24", "f*;p 38 38 85 38 85 62 62 62 62 85 38 85"),
    ("basicBlackDots", T, "f*;c 25 50 17;c 75 50 17", "f*;c 50 50 17"),
    ("starsTop", U, "f*;r 2 2 96 96;ffff;s 50 54 42 17 5", ""),
    ("certificateBanner", T, "f*;L 5 6;L 95 6;w 3 0 50 25 20 50 50 75 80 100 50;w 3 0 50 25 80 50 50 75 20 100 50;w 3 0 20 25 50 50 80 75 50 100 20;w 3 0 80 25 50 50 20 75 50 100 80", "f*;o 3 52 52 32;P 8 52 52 16 14 5;ffff;c 52 52 7"),
    ("handmade1", T, "f*;b 4 26 40 18 94 26 97 42 50 38 6 46;b 3 62 50 54 96 64 92 80 46 74 8 82", "f*;b 20 24 60 18 94 26 97 42 60 40 44 44 42 70 46 97 26 94 18 60;b 64 62 96 62 92 80 80 84 80 94 62 96"),
    ("handmade2", U, "f*;b 12 14 50 8 90 14 94 52 86 90 48 94 10 88 6 48;ffff;b 28 30 52 26 72 32 74 54 68 72 46 74 28 68 26 48;f*;b 42 44 56 42 58 56 46 58", ""),
    ("tornPaper", T, "f*20;p 0 20 100 20 100 60 88 50 76 62 62 50 50 64 38 52 26 62 12 50 0 60;f*;l 3 0 60 12 50 26 62 38 52 50 64 62 50 76 62 88 50 100 60", "f*20;p 20 20 100 20 100 60 86 50 72 64 60 60 64 72 50 86 60 100 20 100;f*;l 3 100 60 86 50 72 64 60 60 64 72 50 86 60 100"),
    ("tornPaperBlack", T, "f*;p 0 10 100 10 100 60 88 50 76 62 62 50 50 64 38 52 26 62 12 50 0 60", "f*;p 10 10 100 10 100 60 86 50 72 64 60 60 64 72 50 86 60 100 10 100"),
    ("couponCutoutDashes", T, "f*;r 15 45 70 10", "f*;p 45 45 85 45 85 55 55 55 55 85 45 85"),
    ("couponCutoutDots", T, "f*;c 17 50 8;c 50 50 8;c 83 50 8", "f*;c 50 50 8"),
    // Only in the ISO version of the format, and in no .doc file.
    ("earth3", U, "f39d;c 50 50 45;f3a3;b 20 18 48 10 74 16 80 34 62 42 50 36 34 44 22 34;b 62 60 80 58 84 70 70 78 60 70;b 40 50 48 54 46 62 38 56", ""),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_is_told_in_words_that_are_understood() {
        // [MS-DOC] gives the pictures 0x40 to 0xE3
        assert_eq!((ART.len(), number("apples"), number("couponCutoutDots")), (0xE3 - 0x40 + 2, Some(0), Some(0xE3 - 0x40)));
        for (i, (name, way, tile, bend)) in ART.iter().enumerate() {
            assert_eq!(number(name), Some(i as u8), "{name}");
            assert!(*way == Way::Turned || bend.is_empty(), "{name}: an upright picture has no corner of its own");
            for told in [tile, bend] {
                for word in told.split(';').filter(|w| !w.is_empty() && *w != "=") {
                    let mut words = word.split_whitespace().skip_while(|w| w.ends_with('*') && !w.starts_with('f'));
                    let what = words.next().unwrap_or_default();
                    if let Some(c) = what.strip_prefix('f') {
                        assert!(c.starts_with('*') || (c.len() == 3 && u16::from_str_radix(c, 16).is_ok()), "{name}: {word}");
                        continue;
                    }
                    let n: Vec<f64> = words.map(|w| w.parse().unwrap_or_else(|_| panic!("{name}: {word}"))).collect();
                    assert!(part(what, &n, false).is_some(), "{name}: {word}");
                    assert!(!matches!(what, "p" | "b") || n.len() % 2 == 0, "{name}: {word}");
                    assert!(!matches!(what, "l" | "w") || n.len() % 2 == 1, "{name}: {word}");
                }
            }
            for corner in [false, true] {
                let parts = parts(i as u8, corner);
                assert!(!parts.is_empty(), "{name}");
                for p in &parts {
                    let b = p.path.bounding_box();
                    assert!(p.path.is_finite() && b.x0 >= -8.0 && b.y0 >= -8.0 && b.x1 <= 108.0 && b.y1 <= 108.0, "{name}: {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_line_along_the_side_turns_the_corner() {
        let n = number("basicThinLines").expect("a picture");
        let corner = parts(n, true);
        assert_eq!((way(n), corner.len()), (Some(Way::Turned), 4));
        // the outermost: across at the top, and down on the left
        let line = &corner[0].path;
        assert!(line.winding(Point::new(80.0, 10.0)) != 0 && line.winding(Point::new(10.0, 80.0)) != 0 && line.winding(Point::new(50.0, 50.0)) == 0);
        assert_eq!((number("triangleCircle2"), number("stars3d"), number("no such picture"), way(200)), (number("tribal4"), number("stars3D"), None, None));
        assert_eq!(Ink::Border(0.5).color([0; 3]), [128; 3]);
    }
}
