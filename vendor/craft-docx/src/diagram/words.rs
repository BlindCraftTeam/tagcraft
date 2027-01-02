//! The words in the boxes of a diagram: their levels, and whether they fit.

use super::tree::Tree;
use crate::xml::El;

/// How wide words are and how high a line of them is, as parts of the size of their letters.
pub(crate) trait Measure {
    /// `font` is `None` for the theme's own.
    fn width(&self, font: Option<&str>, bold: bool, words: &str) -> f64;
    fn line(&self, font: Option<&str>) -> f64;
}

/// Lines stand this much closer than their fonts ask for.
const CLOSER: f64 = 0.9;

pub(super) struct Run<'a> {
    pub el: &'a El,
    font: Option<&'a str>,
    bold: bool,
    words: String,
    /// The size set by hand, points.
    pub size: Option<f64>,
}

pub(super) struct Para<'a> {
    pub el: &'a El,
    /// As the drawing numbers it: 0 for the words of the box's own point.
    pub level: usize,
    pub bullet: bool,
    /// Among the first of the box's words, which have its larger letters.
    pub first: bool,
    pub runs: Vec<Run<'a>>,
    /// Keeps the sizes of its runs.
    pub by_hand: bool,
}

/// The paragraphs of the box `n`.
pub(super) fn paragraphs<'a>(tree: &Tree<'a>, n: usize) -> Vec<Para<'a>> {
    let cell = &tree.cells[n];
    let depth = |p: usize| tree.data.points[p].depth;
    let Some(top) = cell.text.iter().map(|p| depth(*p)).min() else { return Vec::new() };
    let from = cell.params.get("stBulletLvl").and_then(|v| v.parse::<usize>().ok()).unwrap_or(2);
    let by_hand = |el: &El| {
        el.child("dgm:prSet").is_some_and(|s| matches!(s.attr("custT"), Some("1" | "true"))) || cell.custom.is_some_and(|s| matches!(s.attr("custT"), Some("1" | "true")))
    };
    let mut out = Vec::new();
    for p in &cell.text {
        let el = tree.data.points[*p].el;
        let Some(t) = el.child("dgm:t") else { continue };
        for para in t.children("a:p") {
            let size = |r: &El| r.child("a:rPr").and_then(|p| p.attr("sz")).and_then(|s| s.parse::<f64>().ok()).map(|s| s / 100.0);
            let runs = para.els().filter(|r| matches!(r.name.as_str(), "a:r" | "a:br" | "a:fld"));
            let runs = runs
                .map(|r| Run {
                    el: r,
                    font: r.child("a:rPr").and_then(|p| p.child("a:latin")).and_then(|f| f.attr("typeface")).filter(|f| !f.starts_with('+')),
                    bold: r.child("a:rPr").and_then(|p| p.attr("b")).is_some_and(|b| matches!(b, "1" | "true")),
                    words: if r.name == "a:br" { "\n".into() } else { r.child("a:t").map(|t| t.text()).unwrap_or_default() },
                    size: size(r).filter(|_| by_hand(el)),
                })
                .collect();
            out.push(Para {
                el: para,
                level: depth(*p).saturating_sub(depth(cell.point)),
                bullet: depth(*p) + 1 - top >= from,
                first: depth(*p) == top,
                runs,
                by_hand: by_hand(el),
            });
        }
    }
    out
}

/// How far in a paragraph with a bullet stands for letters of `size` points, points.
pub(super) fn hang(size: f64) -> f64 {
    4.5 * match size {
        s if s < 12.0 => 1.0,
        s if s < 16.0 => 2.0,
        s if s < 20.0 => 3.0,
        s if s < 28.0 => 4.0,
        _ => 5.0,
    }
}

/// How wide the longest word of the paragraphs is and how high they are `width` points wide, with
/// letters of `first` and `then` points. With `split`, words too wide for a line go on in the next.
pub(super) fn extent(paras: &[Para], sizes: (f64, f64), width: f64, split: bool, m: &dyn Measure) -> (f64, f64) {
    let (mut widest, mut high): (f64, f64) = (0.0, 0.0);
    for (i, p) in paras.iter().enumerate() {
        let size = if p.first { sizes.0 } else { sizes.1 };
        let indent = if p.bullet { hang(size) * p.level.max(1) as f64 } else { 0.0 };
        let room = width - indent;
        // words, each with the room before it and its height
        let (mut at, mut space, mut tall): (f64, f64, f64) = (0.0, 0.0, 0.0);
        let mut lines = 0.0;
        let mut end = |at: &mut f64, tall: &mut f64, usual: f64| {
            lines += if *tall > 0.0 { *tall } else { usual };
            (*at, *tall) = (0.0, 0.0);
        };
        let usual = size * m.line(None);
        let mut word = 0.0;
        for r in &p.runs {
            let size = r.size.unwrap_or(size);
            let line = size * m.line(r.font);
            for piece in r.words.split_inclusive([' ', '\n', '-']) {
                let (solid, after) = match piece.strip_suffix([' ', '\n']) {
                    Some(s) => (s, piece.chars().last()),
                    // a line may also end after a hyphen
                    None => (piece, piece.ends_with('-').then_some('-')),
                };
                let mut w = size * m.width(r.font, r.bold, solid);
                if split && w > room {
                    if at > 0.0 || word > 0.0 {
                        end(&mut at, &mut tall, usual);
                        (space, word) = (0.0, 0.0);
                    }
                    let mut so_far = 0.0;
                    for c in solid.chars() {
                        let one = size * m.width(r.font, r.bold, c.encode_utf8(&mut [0; 4]));
                        if so_far > 0.0 && so_far + one > room {
                            tall = tall.max(line);
                            end(&mut at, &mut tall, usual);
                            so_far = 0.0;
                        }
                        so_far += one;
                    }
                    w = so_far;
                }
                word += w;
                widest = widest.max(word + indent);
                if at > 0.0 && at + space + word > room + 0.01 {
                    end(&mut at, &mut tall, usual);
                    space = 0.0;
                }
                tall = tall.max(line);
                if let Some(c) = after {
                    at += space + word;
                    word = 0.0;
                    space = if c == '-' { 0.0 } else { size * m.width(r.font, r.bold, " ") };
                    if c == '\n' {
                        end(&mut at, &mut tall, line);
                        space = 0.0;
                    }
                }
            }
        }
        end(&mut at, &mut tall, usual);
        high += lines * CLOSER;
        if i + 1 < paras.len() {
            high += size * m.line(None) * if p.level == 0 { 0.35 } else { 0.15 };
        }
    }
    (widest, high)
}
