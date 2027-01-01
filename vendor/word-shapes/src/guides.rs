//! The guides of a shape drawn by its points: small formulas over its adjust values and size, which
//! its points can stand for. VML writes them as text (`v:f eqn="sum width 0 #0"`, ECMA-376 Part 4
//! §14.1.2.6), a .doc file as numbers ([MS-ODRAW] §2.2.58 SG); the operations are the same. Angles
//! are in 65536ths of a degree.

/// Most guides one shape has.
const MAX_GUIDES: usize = 1_024;
/// How deep guides may lean on one another.
const MAX_DEPTH: usize = 128;
/// One degree.
const DEGREE: f64 = 65_536.0;

/// A guide's operation, in the order of [MS-ODRAW]'s numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Sum,
    Product,
    Mid,
    Abs,
    Min,
    Max,
    If,
    Mod,
    Atan2,
    Sin,
    Cos,
    CosAtan2,
    SinAtan2,
    Sqrt,
    SumAngle,
    Ellipse,
    Tan,
}

const OPS: [Op; 17] = [
    Op::Sum,
    Op::Product,
    Op::Mid,
    Op::Abs,
    Op::Min,
    Op::Max,
    Op::If,
    Op::Mod,
    Op::Atan2,
    Op::Sin,
    Op::Cos,
    Op::CosAtan2,
    Op::SinAtan2,
    Op::Sqrt,
    Op::SumAngle,
    Op::Ellipse,
    Op::Tan,
];

/// What a guide works on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arg {
    Number(f64),
    Adjust(usize),
    Guide(usize),
    Left,
    Top,
    Right,
    Bottom,
    Width,
    Height,
    XCenter,
    YCenter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub op: Op,
    pub args: [Arg; 3],
}

impl Guide {
    /// A guide as VML writes it. `None` for an operation there is none of.
    pub fn parse(eqn: &str) -> Option<Guide> {
        let mut words = eqn.split_ascii_whitespace();
        let op = match words.next()?.to_ascii_lowercase().as_str() {
            "val" | "sum" => Op::Sum,
            "prod" | "product" => Op::Product,
            "mid" => Op::Mid,
            "abs" => Op::Abs,
            "min" => Op::Min,
            "max" => Op::Max,
            "if" => Op::If,
            "mod" => Op::Mod,
            "atan2" => Op::Atan2,
            "sin" => Op::Sin,
            "cos" => Op::Cos,
            "cosatan2" => Op::CosAtan2,
            "sinatan2" => Op::SinAtan2,
            "sqrt" => Op::Sqrt,
            "sumangle" => Op::SumAngle,
            "ellipse" => Op::Ellipse,
            "tan" => Op::Tan,
            _ => return None,
        };
        // what a product is divided by is 1 when it isn't given
        let mut args = [Arg::Number(0.0), Arg::Number(0.0), Arg::Number(if op == Op::Product { 1.0 } else { 0.0 })];
        for (slot, word) in args.iter_mut().zip(words) {
            let number = |s: &str| s.parse().ok();
            *slot = match word.to_ascii_lowercase().as_str() {
                "width" | "pixelwidth" | "emuwidth" => Arg::Width,
                "height" | "pixelheight" | "emuheight" => Arg::Height,
                "xcenter" => Arg::XCenter,
                "ycenter" => Arg::YCenter,
                "hasfill" | "hasstroke" | "pixellinewidth" => Arg::Number(1.0),
                w => match (w.strip_prefix('#'), w.strip_prefix('@')) {
                    (Some(n), _) => number(n).map(Arg::Adjust)?,
                    (_, Some(n)) => number(n).map(Arg::Guide)?,
                    _ => Arg::Number(w.parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.0)),
                },
            };
        }
        Some(Guide { op, args })
    }

    /// A guide as a .doc file holds it: the operation's number, a flag for each of the three
    /// numbers after it that stands for something else, and those numbers.
    pub fn from_sg(sg: [u16; 4]) -> Option<Guide> {
        let [head, given @ ..] = sg;
        let op = *OPS.get((head & 0x1FFF) as usize)?;
        let mut args = [Arg::Number(0.0); 3];
        for (i, (slot, v)) in args.iter_mut().zip(given).enumerate() {
            *slot = match v {
                _ if head & (0x2000 << i) == 0 => Arg::Number((v as i16) as f64),
                0x0140 => Arg::Left,
                0x0141 => Arg::Top,
                0x0142 => Arg::Right,
                0x0143 => Arg::Bottom,
                0x0147..=0x0150 => Arg::Adjust((v - 0x0147) as usize),
                0x0400..=0x047F => Arg::Guide((v - 0x0400) as usize),
                _ => Arg::Number(0.0),
            };
        }
        Some(Guide { op, args })
    }
}

/// The room a shape's points are in: left, top, right, bottom.
pub type Frame = [f64; 4];

struct Work<'a> {
    guides: &'a [Option<Guide>],
    adjust: &'a [f64],
    frame: Frame,
    done: Vec<Option<f64>>,
}

impl Work<'_> {
    fn arg(&mut self, a: Arg, depth: usize) -> f64 {
        let [left, top, right, bottom] = self.frame;
        match a {
            Arg::Number(v) => v,
            Arg::Adjust(n) => self.adjust.get(n).copied().unwrap_or(0.0),
            Arg::Guide(n) => self.guide(n, depth + 1),
            Arg::Left => left,
            Arg::Top => top,
            Arg::Right => right,
            Arg::Bottom => bottom,
            Arg::Width => right - left,
            Arg::Height => bottom - top,
            Arg::XCenter => (left + right) / 2.0,
            Arg::YCenter => (top + bottom) / 2.0,
        }
    }

    fn guide(&mut self, n: usize, depth: usize) -> f64 {
        if let Some(Some(v)) = self.done.get(n) {
            return *v;
        }
        let Some(Some(g)) = self.guides.get(n).copied() else { return 0.0 };
        if depth > MAX_DEPTH {
            return 0.0;
        }
        // one that leans on itself is nothing
        self.done[n] = Some(0.0);
        let [a, b, c] = g.args.map(|x| self.arg(x, depth));
        let angle = |v: f64| (v / DEGREE).to_radians();
        let v = match g.op {
            Op::Sum => a + b - c,
            Op::Product => a * b / if c == 0.0 { 1.0 } else { c },
            Op::Mid => (a + b) / 2.0,
            Op::Abs => a.abs(),
            Op::Min => a.min(b),
            Op::Max => a.max(b),
            Op::If => {
                if a > 0.0 {
                    b
                } else {
                    c
                }
            }
            Op::Mod => (a * a + b * b + c * c).sqrt(),
            Op::Atan2 => b.atan2(a).to_degrees() * DEGREE,
            Op::Sin => a * angle(b).sin(),
            Op::Cos => a * angle(b).cos(),
            Op::CosAtan2 => a * c.atan2(b).cos(),
            Op::SinAtan2 => a * c.atan2(b).sin(),
            Op::Sqrt => a.max(0.0).sqrt(),
            Op::SumAngle => a + (b - c) * DEGREE,
            Op::Ellipse => c * (1.0 - (a / if b == 0.0 { 1.0 } else { b }).powi(2)).max(0.0).sqrt(),
            Op::Tan => a * angle(b).tan(),
        };
        let v = if v.is_finite() { v } else { 0.0 };
        self.done[n] = Some(v);
        v
    }
}

/// What each guide comes to.
pub fn values(guides: &[Option<Guide>], adjust: &[f64], frame: Frame) -> Vec<f64> {
    let guides = &guides[..guides.len().min(MAX_GUIDES)];
    let mut work = Work { guides, adjust, frame, done: vec![None; guides.len()] };
    (0..guides.len()).map(|n| work.guide(n, 0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(eqns: &[&str], adjust: &[f64]) -> Vec<f64> {
        values(&eqns.iter().map(|e| Guide::parse(e)).collect::<Vec<_>>(), adjust, [0.0, 0.0, 21_600.0, 10_800.0])
    }

    #[test]
    fn a_vml_shapes_formulas_come_to_numbers() {
        // the first ones of Word's own right arrow
        assert_eq!(of(&["val #0", "val #1", "sum height 0 #1", "sum 10800 0 #1", "sum width 0 #0", "prod @4 @3 10800"], &[16_200.0, 5_400.0]), [
            16_200.0, 5_400.0, 5_400.0, 5_400.0, 5_400.0, 2_700.0
        ]);
        assert_eq!(of(&["mid width height", "if 0 1 2", "abs -3", "ellipse 3 5 10", "prod 7 3", "bend 1"], &[]), [16_200.0, 2.0, 3.0, 8.0, 21.0, 0.0]);
        let round = of(&["sumangle 0 90 0", "sin 100 @0", "cosatan2 10 3 4", "atan2 1 1"], &[]);
        assert!((round[1] - 100.0).abs() < 1e-9 && (round[2] - 6.0).abs() < 1e-9 && (round[3] - 45.0 * DEGREE).abs() < 1e-6, "{round:?}");
    }

    #[test]
    fn a_guide_that_leans_on_itself_comes_to_an_end() {
        assert_eq!(of(&["sum @1 1 0", "sum @0 1 0"], &[]).len(), 2);
        let long: Vec<String> = (0..2_000).map(|i| format!("sum @{} 1 0", i + 1)).collect();
        assert_eq!(of(&long.iter().map(String::as_str).collect::<Vec<_>>(), &[]).len(), MAX_GUIDES);
    }

    #[test]
    fn a_doc_files_guide_is_read_from_its_numbers() {
        // right edge less the first adjust value; half of it
        let g = [Guide::from_sg([0xA000, 0x0142, 0, 0x0147]), Guide::from_sg([0x2001, 0x0400, 1, 2]), Guide::from_sg([99, 0, 0, 0])];
        assert_eq!(values(&g, &[1_600.0], [0.0, 0.0, 21_600.0, 21_600.0]), [20_000.0, 10_000.0, 0.0]);
    }
}
