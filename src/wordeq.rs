//! Word's `EQ` fields: equations written as switches (`EQ \f(1,2)`), as files older than Word's
//! equation editor have them, and phonetic guides, which Word 97-2003 files keep as one.

use wordcraft_doc::InlineObject;
use wordcraft_doc::math::{Arg, ColJc, FracKind, LimLoc, MNode, MRun, Math, ScriptKind, to_linear};
use wordcraft_doc::para::RubyAlign;

/// Switches in switches past this depth are left out.
const MAX_DEPTH: usize = 24;

/// A piece of the field's code.
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    /// `\f(1,2)`: the switch's letter, its options, and what is in its brackets.
    Switch { letter: char, options: Vec<Opt>, args: Vec<Vec<Piece>> },
}

#[derive(Clone, Debug, PartialEq)]
struct Opt {
    name: String,
    value: Option<f32>,
    /// The character an option such as `\lc\{` gives.
    sign: Option<char>,
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    /// What separates the pieces in brackets: a comma, or a semicolon where the file's Word was set
    /// up so.
    separator: char,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn number(&mut self) -> Option<f32> {
        let from = self.at;
        self.skip_spaces();
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || (c == '.' && self.at > start) || (c == '-' && self.at == start)) {
            self.at += 1;
        }
        let n = self.chars.get(start..self.at)?.iter().collect::<String>().parse().ok();
        if n.is_none() {
            self.at = from;
        }
        n
    }

    /// Pieces up to a separator or a closing bracket (in brackets), or to the end.
    fn pieces(&mut self, in_brackets: bool, depth: usize) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::new();
        let text = |out: &mut Vec<Piece>, c: char| match out.last_mut() {
            Some(Piece::Text(t)) => t.push(c),
            _ => out.push(Piece::Text(c.to_string())),
        };
        let mut open = 0usize;
        while let Some(c) = self.peek() {
            match c {
                '\\' => {
                    let next = self.chars.get(self.at + 1).copied();
                    match next.map(|n| n.to_ascii_lowercase()) {
                        Some(letter) if "abdfiloprsx".contains(letter) => {
                            self.at += 2;
                            out.push(self.switch(letter, depth));
                        }
                        // `\* MERGEFORMAT`
                        Some('*') => {
                            self.at += 2;
                            self.skip_spaces();
                            let quoted = self.peek() == Some('"');
                            self.at += usize::from(quoted);
                            while self.peek().is_some_and(|c| if quoted { c != '"' } else { !c.is_whitespace() && c != '\\' }) {
                                self.at += 1;
                            }
                            self.at += usize::from(quoted);
                        }
                        Some(sign) => {
                            self.at += 2;
                            text(&mut out, next.unwrap_or(sign));
                        }
                        None => self.at += 1,
                    }
                }
                ')' if in_brackets && open == 0 => break,
                c if in_brackets && open == 0 && c == self.separator => break,
                c => {
                    match c {
                        '(' => open += 1,
                        ')' => open = open.saturating_sub(1),
                        _ => {}
                    }
                    self.at += 1;
                    text(&mut out, c);
                }
            }
        }
        out
    }

    /// A switch's options and what is in its brackets; its letter has been read.
    fn switch(&mut self, letter: char, depth: usize) -> Piece {
        let mut options = Vec::new();
        loop {
            self.skip_spaces();
            let name: String = match self.chars.get(self.at..self.at + 3) {
                Some(['\\', a, b]) if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() => [*a, *b].iter().collect::<String>().to_ascii_lowercase(),
                _ => break,
            };
            self.at += 3;
            // the signs a bracket or an integral is drawn with: `\lc\{`
            let sign = matches!(name.as_str(), "lc" | "rc" | "bc" | "fc" | "vc").then(|| {
                self.skip_spaces();
                self.at += usize::from(self.peek() == Some('\\'));
                let sign = self.peek();
                self.at += 1;
                sign
            });
            let value = if sign.is_none() { self.number() } else { None };
            options.push(Opt { name, value, sign: sign.flatten() });
        }
        let mut args = Vec::new();
        if self.peek() == Some('(') && depth < MAX_DEPTH {
            loop {
                self.at += 1; // the bracket or the separator
                args.push(self.pieces(true, depth + 1));
                if self.peek() != Some(self.separator) {
                    break;
                }
            }
            self.at += usize::from(self.peek() == Some(')'));
        }
        Piece::Switch { letter, options, args }
    }
}

fn pieces(code: &str) -> Vec<Piece> {
    let chars: Vec<char> = code.chars().take(20_000).collect();
    // A semicolon in the outermost brackets that isn't written `\;` separates only where it is the
    // file's separator; a comma then is a decimal one.
    let mut depth = 0i32;
    let mut separator = ',';
    let mut escaped = false;
    for c in &chars {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            ';' if depth > 0 => separator = ';',
            _ => {}
        }
    }
    Reader { chars, at: 0, separator }.pieces(false, 0)
}

/// What the code after `EQ` stands for, in text of `size` points: a phonetic guide or an equation.
/// `None` for characters set on top of one another (`\o`), which the layout draws itself.
pub fn read(code: &str, size: f32) -> Option<InlineObject> {
    let pieces = pieces(code);
    let real: Vec<&Piece> = pieces.iter().filter(|p| !matches!(p, Piece::Text(t) if t.trim().is_empty())).collect();
    if let [Piece::Switch { letter: 'o', args, .. }] = real.as_slice() {
        return ruby(code, args, size);
    }
    if real.is_empty() {
        return None;
    }
    let nodes = arg(&pieces);
    let linear = to_linear(&nodes).replace(char::is_control, "");
    (!nodes.is_empty()).then(|| InlineObject::Equation { linear, display: false, math: Math { nodes, ..Default::default() } })
}

/// `\* jc2 \* "Font:MS Mincho" \* hps10 \o\ad(\s\up 9(とう),東)`: small text over its base.
fn ruby(code: &str, args: &[Vec<Piece>], base_size: f32) -> Option<InlineObject> {
    let setting = |name: &str| {
        let after = code.split("\\*").skip(1).find_map(|s| s.trim_start().strip_prefix(name))?;
        after.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u16>().ok()
    };
    let half_points = setting("hps")?;
    let [over, base] = args else { return None };
    let [Piece::Switch { letter: 's', options, args: over }] = over.as_slice() else { return None };
    let raise = options.iter().find(|o| o.name == "up")?.value.unwrap_or(base_size);
    let align = match setting("jc").unwrap_or(0) {
        1 => RubyAlign::DistributeLetter,
        2 => RubyAlign::DistributeSpace,
        3 => RubyAlign::Left,
        4 => RubyAlign::Right,
        5 => RubyAlign::RightVertical,
        _ => RubyAlign::Center,
    };
    let font = code.split("\\*").find_map(|s| s.trim_start().strip_prefix("\"Font:")).and_then(|s| s.split('"').next()).filter(|f| !f.is_empty());
    let props = wordcraft_doc::CharProps { font: font.map(str::to_string), font_ea: font.map(str::to_string), ..Default::default() };
    Some(InlineObject::Ruby {
        base: plain(base),
        ruby: over.first().map(|a| plain(a)).filter(|r| !r.is_empty())?,
        align,
        size: f32::from(half_points) / 2.0,
        raise,
        base_size,
        lang: String::new(),
        props: Box::new(props),
    })
}

fn plain(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|p| match p {
            Piece::Text(t) => t.clone(),
            Piece::Switch { args, .. } => args.iter().map(|a| plain(a)).collect(),
        })
        .collect()
}

fn run(text: &str) -> MNode {
    // The field's text is set as the text round it is, not as mathematics.
    MNode::Run(MRun { nor: true, ..MRun::new(text) })
}

fn arg(pieces: &[Piece]) -> Arg {
    let mut out: Arg = Vec::new();
    for p in pieces {
        match p {
            Piece::Text(t) => out.push(run(t)),
            Piece::Switch { letter, options, args } => switch(&mut out, *letter, options, args),
        }
    }
    out
}

/// What a script stands at: the last character before it, taken off `out`.
fn base_of(out: &mut Arg) -> Arg {
    match out.pop() {
        Some(MNode::Run(mut r)) => {
            let last = r.text.pop().filter(|c| !c.is_whitespace());
            let Some(last) = last else {
                out.push(MNode::Run(r));
                return Vec::new();
            };
            let mut base = r.clone();
            base.text = last.to_string();
            if !r.text.is_empty() {
                out.push(MNode::Run(r));
            }
            vec![MNode::Run(base)]
        }
        Some(node) => vec![node],
        None => Vec::new(),
    }
}

/// What the layout (vendor/wordcraft-layout, `math/nodes.rs`) takes for parts set on top of one
/// another, by where the narrower ones stand, and for a place moved along the line: control
/// characters, which no Word file's equation can hold.
const IN_MIDDLE: char = '\0';
const AT_LEFT: char = '\u{1}';
const AT_RIGHT: char = '\u{2}';
const MOVED: char = '\u{3}';

fn switch(out: &mut Arg, letter: char, options: &[Opt], args: &[Vec<Piece>]) {
    let has = |name: &str| options.iter().any(|o| o.name == name);
    let value = |name: &str| options.iter().find(|o| o.name == name).and_then(|o| o.value);
    let sign = |name: &str| options.iter().find(|o| o.name == name).and_then(|o| o.sign);
    let nth = |i: usize| args.get(i).map(|a| arg(a)).unwrap_or_default();
    match letter {
        'f' => out.push(MNode::Frac { kind: FracKind::Bar, num: nth(0), den: nth(1) }),
        'r' => {
            // `\r(3,x)`: the root's degree comes first
            let deg = if args.len() > 1 { nth(0) } else { Vec::new() };
            out.push(MNode::Rad { deg_hide: deg.is_empty(), deg, e: nth(usize::from(args.len() > 1)) });
        }
        's' => match (args.len(), has("do")) {
            (0, _) => {}
            // two or more, set over one another
            (2.., _) => {
                let base = base_of(out);
                out.push(MNode::Script { kind: ScriptKind::SubSup, base, sub: nth(1), sup: nth(0) });
            }
            (_, down) => {
                let kind = if down { ScriptKind::Sub } else { ScriptKind::Sup };
                // a subscript right after a superscript belongs to the same base
                if let Some(MNode::Script { kind: was, sub, sup, .. }) = out.last_mut() {
                    if *was != kind && matches!(was, ScriptKind::Sup | ScriptKind::Sub) {
                        *was = ScriptKind::SubSup;
                        *(if down { sub } else { sup }) = nth(0);
                        return;
                    }
                }
                let base = base_of(out);
                let (sub, sup) = if down { (nth(0), Vec::new()) } else { (Vec::new(), nth(0)) };
                out.push(MNode::Script { kind, base, sub, sup });
            }
        },
        'b' => {
            let closing = |c: char| match c {
                '(' => ')',
                '[' => ']',
                '{' => '}',
                '<' => '>',
                c => c,
            };
            let (beg, end) = match (sign("bc"), sign("lc"), sign("rc")) {
                (Some(c), _, _) => (Some(c), Some(closing(c))),
                (None, None, None) => (Some('('), Some(')')),
                (None, l, r) => (l, r),
            };
            out.push(MNode::Delim { beg, end, sep: None, grow: true, shp_match: false, elems: vec![nth(0)] });
        }
        'i' => {
            let chr = sign("fc").or(sign("vc")).unwrap_or(if has("su") {
                '∑'
            } else if has("pr") {
                '∏'
            } else {
                '∫'
            });
            let (sub, sup) = (nth(0), nth(1));
            out.push(MNode::Nary {
                chr,
                lim_loc: Some(if has("in") { LimLoc::SubSup } else { LimLoc::UndOvr }),
                grow: true,
                sub_hide: sub.is_empty(),
                sup_hide: sup.is_empty(),
                sub,
                sup,
                e: nth(2),
            });
        }
        'a' => {
            let columns = value("co").map_or(1, |c| c.clamp(1.0, 64.0) as usize);
            let jc = if has("ar") {
                ColJc::Right
            } else if has("ac") {
                ColJc::Center
            } else {
                ColJc::Left
            };
            let cells: Vec<Arg> = args.iter().map(|a| arg(a)).collect();
            let rows = cells.chunks(columns).map(|r| r.iter().cloned().chain(std::iter::repeat(Vec::new())).take(columns).collect()).collect();
            out.push(MNode::Matrix { rows, col_jc: vec![jc; columns] });
        }
        'x' => {
            let sides = ["to", "bo", "le", "ri"].map(has);
            let all = !sides.contains(&true);
            out.push(MNode::BorderBox { hide: sides.map(|s| !(s || all)), strike: [false; 4], e: args.iter().flat_map(|a| arg(a)).collect() });
        }
        // a list: its pieces with commas between them
        'l' => {
            for i in 0..args.len() {
                if i > 0 {
                    out.push(run(","));
                }
                out.extend(nth(i));
            }
        }
        // Moved along the line, on or back, by points; `\li` draws a line under the room it leaves.
        'd' => {
            let room = value("fo").unwrap_or(0.0) - value("ba").unwrap_or(0.0);
            if has("li") && room > 0.0 {
                // a no-break space is about 3 points wide
                let spaces = (room / 3.0).round().clamp(1.0, 200.0) as usize;
                out.push(MNode::BorderBox { hide: [true, false, true, true], strike: [false; 4], e: vec![run(&"\u{A0}".repeat(spaces))] });
            } else if room != 0.0 {
                out.push(MNode::GroupChr { chr: MOVED, top: false, e: vec![run(&room.to_string())] });
            }
            args.iter().for_each(|a| out.extend(arg(a)));
        }
        // Set on top of one another: an accent where the second is one.
        'o' => {
            let accent = args.get(1).map(|a| plain(a)).and_then(|t| {
                Some(match t.trim() {
                    "¯" | "‾" | "ˉ" | "—" | "–" | "-" | "_" => '\u{305}',
                    "^" | "ˆ" => '\u{302}',
                    "~" | "˜" => '\u{303}',
                    "→" => '\u{20D7}',
                    "." | "˙" => '\u{307}',
                    "¨" => '\u{308}',
                    _ => return None,
                })
            });
            match accent {
                Some(chr) if args.len() == 2 => out.push(MNode::Acc { chr, e: nth(0) }),
                _ => {
                    let side = if has("al") { AT_LEFT } else if has("ar") { AT_RIGHT } else { IN_MIDDLE };
                    out.push(MNode::GroupChr { chr: side, top: false, e: args.iter().map(|a| MNode::Boxed { e: arg(a) }).collect() });
                }
            }
        }
        _ => args.iter().for_each(|a| out.extend(arg(a))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(code: &str) -> String {
        match read(code, 10.0) {
            Some(InlineObject::Equation { linear, .. }) => linear.replace(['"', ' '], ""),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn switches_become_an_equation() {
        assert_eq!(linear("\\f(1,2)"), "1/2");
        assert_eq!(linear("x = \\f(-b \\(a\\),2a) \\* MERGEFORMAT"), "x=(-b(a))/2a");
        assert_eq!(linear("\\r(3,x)"), "√(3&x)");
        // where a semicolon separates, a comma is a decimal one
        assert_eq!(linear("\\f(1,5;2)"), "1,5/2");
        let Some(InlineObject::Equation { math, .. }) = read("ab\\s\\up8(2)\\s\\do4(i)", 10.0) else { panic!("no equation") };
        assert!(matches!(math.nodes.as_slice(), [MNode::Run(a), MNode::Script { kind: ScriptKind::SubSup, base, .. }]
            if a.text == "a" && matches!(base.as_slice(), [MNode::Run(b)] if b.text == "b")));
        let Some(InlineObject::Equation { math, .. }) = read("\\b\\bc\\{(\\a\\ac\\co2(1,2,3,4))", 10.0) else { panic!("no equation") };
        assert!(matches!(math.nodes.as_slice(), [MNode::Delim { beg: Some('{'), end: Some('}'), elems, .. }]
            if matches!(elems[0].as_slice(), [MNode::Matrix { rows, .. }] if rows.len() == 2 && rows[0].len() == 2)));
        let Some(InlineObject::Equation { math, .. }) = read("\\i\\su(i=1,n,x)", 10.0) else { panic!("no equation") };
        assert!(matches!(math.nodes.as_slice(), [MNode::Nary { chr: '∑', lim_loc: Some(LimLoc::UndOvr), .. }]));
    }

    #[test]
    fn overstruck_signs_and_movement_are_the_layouts_to_draw() {
        let nodes = |code: &str| match read(code, 10.0) {
            Some(InlineObject::Equation { math, linear, .. }) => {
                assert!(!linear.contains(char::is_control), "{linear:?}");
                math.nodes
            }
            other => panic!("{other:?}"),
        };
        assert!(matches!(nodes("1+\\o\\al(=,/)").as_slice(), [MNode::Run(_), MNode::GroupChr { chr: AT_LEFT, e, .. }] if e.len() == 2));
        assert!(matches!(nodes("a\\d\\ba4()b").as_slice(), [MNode::Run(_), MNode::GroupChr { chr: MOVED, e, .. }, MNode::Run(_)]
            if matches!(e.as_slice(), [MNode::Run(points)] if points.text == "-4")));
        assert!(matches!(nodes("a\\d\\fo30\\li()b").as_slice(), [_, MNode::BorderBox { hide: [true, false, true, true], .. }, _]));
    }

    #[test]
    fn a_phonetic_guide_is_one() {
        let Some(InlineObject::Ruby { base, ruby, align, size, raise, .. }) = read("\\* jc2 \\* \"Font:MS Mincho\" \\* hps10 \\o\\ad(\\s\\up 9(とう),東)", 10.5) else {
            panic!("no phonetic guide")
        };
        assert_eq!((base.as_str(), ruby.as_str(), align, size, raise), ("東", "とう", RubyAlign::DistributeSpace, 5.0, 9.0));
        // characters on top of one another stay the layout's to draw
        assert_eq!(read("\\o\\ac(○,字)", 10.0), None);
    }

    #[test]
    fn a_broken_code_loses_no_text() {
        assert_eq!(linear("\\f(1,2"), "1/2");
        assert_eq!(linear("\\x("), "Equation".replace("Equation", &linear("\\x()")));
        assert!(linear("a\\").contains('a'));
        assert!(read(&"\\f(".repeat(5000), 10.0).is_some());
    }
}
