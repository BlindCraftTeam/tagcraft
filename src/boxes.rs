//! A form's boxes: the parts a page is divided into by the lines drawn on it, in reading order
//! (rows from the top, and in a row the boxes from the left), so the words of one box aren't
//! read together with those of the box beside it. A line across that reaches from one side of a
//! part to the other divides it into rows; a line down from its top to its bottom divides it
//! into boxes, except beside a column that only holds each row's number or answer ("1a", "$",
//! "Yes"), which belongs with its row. On a page to fill in, text set in the margin beside the
//! rows ("Filing Status. Check only one box.") is a box too, though no line sets it apart.

use crate::content::{Kind, PageContent};
use crate::ruled::{joined, Rule};

/// The parts of a page. Together they cover it; a page without boxes is one part.
#[derive(Clone, Debug)]
pub struct Boxes {
    pub parts: Vec<Part>,
}

#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub rect: [f64; 4],
    /// It stands beside another part.
    pub beside: bool,
    /// It holds the heading of the column of text under it.
    pub heads: bool,
}

const ALL: [f64; 4] = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];

impl Boxes {
    /// The part a box is in, by its middle.
    pub fn of(&self, b: &[f64; 4]) -> usize {
        let (x, y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        self.parts.iter().position(|p| x >= p.rect[0] && x < p.rect[2] && y >= p.rect[1] && y < p.rect[3]).unwrap_or(0)
    }
    pub fn any(&self) -> bool {
        self.parts.len() > 1
    }
}

/// A text on the page: its box and its words.
#[derive(Clone, Debug)]
pub struct Text {
    pub bbox: [f64; 4],
    pub text: String,
}

/// The parts of a page. `whole` are boxes that stay in one piece (tables read as tables): the
/// lines in them don't count. `fill` says there is something to fill in on the page.
pub fn boxes(pc: &PageContent, whole: &[[f64; 4]], drawn: &std::collections::HashSet<usize>, fill: bool) -> Boxes {
    let inside = |b: &[f64; 4]| whole.iter().any(|w| b[0] >= w[0] - 5.0 && b[2] <= w[2] + 5.0 && b[1] >= w[1] - 3.0 && b[3] <= w[3] + 3.0);
    let mut texts: Vec<Text> = pc.items.iter().enumerate()
        .filter(|(i, it)| it.kind == Kind::Text && !drawn.contains(i) && !it.text.trim().is_empty() && !inside(&it.bbox))
        // text set sideways runs along several rows and is in none of them
        .filter(|(_, it)| !(it.text.trim().chars().count() > 3 && (it.bbox[3] - it.bbox[1]) > 2.0 * (it.bbox[2] - it.bbox[0])))
        .map(|(_, it)| {
            // without the spaces at its end
            let ends = it.text.chars().rev().take_while(|c| c.is_whitespace()).count() as f64;
            let b = it.bbox;
            let all = it.text.chars().count() as f64;
            let end = b[2] - (ends * 0.27 * it.font_size).min((b[2] - b[0]) * ends / all);
            Text { bbox: [b[0], b[1], end, b[3]], text: it.text.trim().to_string() }
        })
        .collect();
    texts.extend(whole.iter().map(|w| Text { bbox: *w, text: "a table read as a table".into() }));
    let rules: Vec<[f64; 4]> = pc.rules.iter().filter(|r| !inside(r)).copied().collect();
    divide(&texts, &rules, fill)
}

fn divide(texts: &[Text], rules: &[[f64; 4]], fill: bool) -> Boxes {
    // the sides of small squares to tick, one above another, are no line down the page
    let rules: Vec<[f64; 4]> = rules.iter().filter(|r| (r[2] - r[0]).max(r[3] - r[1]) > 11.5).copied().collect();
    let (across, down) = (joined(&rules, true), joined(&rules, false));
    let mut parts = vec![];
    let all: Vec<&Text> = texts.iter().collect();
    part(&all, &across, &down, fill, Part { rect: ALL, beside: false, heads: false }, 0, &mut parts);
    // rows one under the other with nothing beside them read as they always did
    if parts.iter().all(|p| !p.beside) {
        parts = vec![Part { rect: ALL, beside: false, heads: false }];
    }
    Boxes { parts }
}

fn around(ts: &[&Text]) -> [f64; 4] {
    ts.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |a, t| [a[0].min(t.bbox[0]), a[1].min(t.bbox[1]), a[2].max(t.bbox[2]), a[3].max(t.bbox[3])])
}

/// Lines of text: the boxes at one height, from the top.
fn rows<'a>(ts: &[&'a Text]) -> Vec<Vec<&'a Text>> {
    let mut v = ts.to_vec();
    v.sort_by(|a, b| b.bbox[1].total_cmp(&a.bbox[1]));
    let mut out: Vec<Vec<&Text>> = vec![];
    for t in v {
        match out.last_mut() {
            Some(r) if (r[0].bbox[1] - t.bbox[1]).abs() < 1.5 => r.push(t),
            _ => out.push(vec![t]),
        }
    }
    out
}

fn part(ts: &[&Text], across: &[Rule], down: &[Rule], fill: bool, me: Part, depth: usize, out: &mut Vec<Part>) {
    if ts.len() < 2 || depth > 40 {
        out.push(me);
        return;
    }
    let area = around(ts);
    let rect = me.rect;
    // a margin that no line across reaches into ("Sign Here" beside the rows to sign): its words
    // are read before the rows beside it
    if fill {
        let wide = area[2] - area[0];
        let lines: Vec<&Rule> = across.iter().filter(|r| r.at > area[1] && r.at < area[3] && r.to > area[0] && r.from < area[2] && r.to.min(area[2]) - r.from.max(area[0]) > 0.5 * wide).collect();
        let x = lines.iter().map(|r| r.from).fold(f64::MAX, f64::min) - 1.0;
        // (what stands over the first of those lines, from side to side, is read before them)
        let top = lines.iter().map(|r| r.at).fold(f64::MIN, f64::max);
        let through = |t: &&&Text| t.bbox[0] < x && t.bbox[2] > x;
        if lines.len() >= 3 && x - area[0] > 20.0 && x - area[0] < 0.25 * wide && ts.iter().any(|t| through(&t)) && ts.iter().filter(through).all(|t| mid(t) > top) && ts.iter().any(|t| mid(t) < top && middle(t) < x) {
            let (above, below): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| mid(t) >= top);
            part(&above, across, down, fill, Part { rect: [rect[0], top, rect[2], rect[3]], ..me }, depth + 1, out);
            part(&below, across, down, fill, Part { rect: [rect[0], rect[1], rect[2], top], ..me }, depth + 1, out);
            return;
        }
        let (left, right): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| middle(t) < x);
        if lines.len() >= 2 && x - area[0] > 20.0 && x - area[0] < 0.25 * wide && !left.is_empty() && !ts.iter().any(|t| t.bbox[0] < x && t.bbox[2] > x)
            && left.iter().all(|t| t.text.chars().filter(|c| c.is_alphabetic()).count() > 2) && rows(&left).len() < rows(&right).len()
            && lines.iter().any(|r| r.at > around(&left)[1] - 20.0 && r.at < around(&left)[3] + 20.0)
        {
            part(&left, across, down, fill, Part { rect: [rect[0], rect[1], x, rect[3]], beside: true, heads: me.heads }, depth + 1, out);
            part(&right, across, down, fill, Part { rect: [x, rect[1], rect[2], rect[3]], beside: true, heads: me.heads }, depth + 1, out);
            return;
        }
    }
    // rows, from the lines across
    let mut at: Vec<f64> = vec![];
    let mut k = 0;
    while k < across.len() {
        // the pieces of line at one height
        let mut end = k + 1;
        while end < across.len() && across[end].at - across[k].at < 1.2 {
            end += 1;
        }
        let y = across[k..end].iter().map(|r| r.at).sum::<f64>() / (end - k) as f64;
        if y > area[1] && y < area[3] && divides_rows(ts, &across[k..end], y, &area) && at.last().is_none_or(|l| ts.iter().any(|t| mid(t) > *l && mid(t) < y)) {
            at.push(y);
        }
        k = end;
    }
    if !at.is_empty() {
        let mut top = rect[3];
        let ys: Vec<f64> = at.iter().rev().copied().chain([rect[1]]).collect();
        let mut k = 0;
        while k < ys.len() {
            let y = ys[k];
            let here: Vec<&Text> = ts.iter().filter(|t| mid(t) >= y && mid(t) < top).copied().collect();
            // a row of headings over columns of text that the same lines down divide ("LIST A |
            // LIST B | LIST C", each over its own list): every heading is read with its column
            let under: Vec<&Text> = ys.get(k + 1).map(|low| ts.iter().filter(|t| mid(t) >= *low && mid(t) < y).copied().collect()).unwrap_or_default();
            if let Some(xs) = headed_columns(&here, &under, down) {
                let low = ys[k + 1];
                let mut from = rect[0];
                for x in xs.into_iter().chain([rect[2]]) {
                    let inside = |t: &&&Text| middle(t) >= from && middle(t) < x;
                    let head: Vec<&Text> = here.iter().filter(inside).copied().collect();
                    let body: Vec<&Text> = under.iter().filter(inside).copied().collect();
                    part(&head, across, down, fill, Part { rect: [from, y, x, top], beside: true, heads: !head.is_empty() && rows(&body).len() >= 4 }, depth + 1, out);
                    part(&body, across, down, fill, Part { rect: [from, low, x, y], beside: true, heads: false }, depth + 1, out);
                    from = x;
                }
                top = low;
                k += 2;
                continue;
            }
            part(&here, across, down, fill, Part { rect: [rect[0], y, rect[2], top], ..me }, depth + 1, out);
            top = y;
            k += 1;
        }
        return;
    }
    // the margin, then boxes, from the longest line down (a box beside two rows of them comes
    // apart from both before they do from each other)
    let mut at: Vec<f64> = if fill { margin(ts, &area).into_iter().collect() } else { vec![] };
    // a few lines from side to side, over or under rows with words in their margin
    if let Some(y) = (fill && at.is_empty()).then(|| beside_a_margin(ts)).flatten() {
        let (above, below): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| mid(t) >= y);
        part(&above, across, down, fill, Part { rect: [rect[0], y, rect[2], rect[3]], ..me }, depth + 1, out);
        part(&below, across, down, fill, Part { rect: [rect[0], rect[1], rect[2], y], ..me }, depth + 1, out);
        return;
    }
    if at.is_empty() {
        let lines: Vec<&Rule> = down.iter().filter(|r| r.at > area[0] && r.at < area[2] && divides_boxes(ts, r, &area)).collect();
        let longest = lines.iter().map(|r| r.to - r.from).fold(0.0, f64::max);
        for r in lines.into_iter().filter(|r| r.to - r.from > longest - 6.0) {
            let from = *at.last().unwrap_or(&f64::MIN);
            if ts.iter().any(|t| middle(t) >= from && middle(t) < r.at) {
                at.push(r.at);
            }
        }
    }
    // text over or under boxes that no line across sets apart from them
    if at.is_empty() {
        let ends = down.iter().filter(|r| r.at > area[0] && r.at < area[2]).flat_map(|r| [(r, r.from), (r, r.to)]);
        let y = ends.filter(|(_, y)| *y > area[1] && *y < area[3] && !ts.iter().any(|t| t.bbox[1] + 1.5 < *y && t.bbox[3] - 1.5 > *y)).find(|(r, y)| {
            let (above, below): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| mid(t) >= *y);
            let side = if *y == r.to { &below } else { &above };
            !above.is_empty() && !below.is_empty() && divides_boxes(side, r, &around(side))
        }).map(|(_, y)| y);
        if let Some(y) = y {
            let (above, below): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| mid(t) >= y);
            part(&above, across, down, fill, Part { rect: [rect[0], y, rect[2], rect[3]], ..me }, depth + 1, out);
            part(&below, across, down, fill, Part { rect: [rect[0], rect[1], rect[2], y], ..me }, depth + 1, out);
            return;
        }
    }
    // headings over boxes: a line down that ends at this part's foot divides the part under it,
    // and the headings stand over its two sides (a joining word, "AND", can stand on the line)
    if at.is_empty() {
        let joins = |t: &&Text| t.text.chars().filter(|c| c.is_alphabetic()).count() <= 3;
        at.extend(down.iter().filter(|r| r.at > area[0] && r.at < area[2] && (r.to - rect[1]).abs() < 2.0 && r.to - r.from > 50.0).find(|r| {
            let (left, right): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| middle(t) < r.at);
            ts.iter().filter(|t| t.bbox[0] < r.at - 1.5 && t.bbox[2] > r.at + 1.5).all(|t| joins(&t))
                && left.iter().any(|t| !joins(t)) && right.iter().any(|t| !joins(t))
                // (with a gap between them in every line: no sentence runs on over the line)
                && rows(ts).iter().all(|row| {
                    let end = row.iter().filter(|t| middle(t) < r.at).map(|t| t.bbox[2]).fold(f64::MIN, f64::max);
                    let start = row.iter().filter(|t| middle(t) >= r.at).map(|t| t.bbox[0]).fold(f64::MAX, f64::min);
                    end == f64::MIN || start == f64::MAX || start - end > row[0].bbox[3] - row[0].bbox[1]
                })
        }).map(|r| r.at));
    }
    if at.is_empty() {
        out.push(me);
        return;
    }
    let mut from = rect[0];
    for x in at.into_iter().chain([rect[2]]) {
        let here: Vec<&Text> = ts.iter().filter(|t| middle(t) >= from && middle(t) < x).copied().collect();
        part(&here, across, down, fill, Part { rect: [from, rect[1], x, rect[3]], beside: true, heads: me.heads }, depth + 1, out);
        from = x;
    }
}

/// Where the lines down divide a row of headings and the row of text under it into columns: two
/// columns or more with a short heading over at least four lines of text.
fn headed_columns(heads: &[&Text], under: &[&Text], down: &[Rule]) -> Option<Vec<f64>> {
    if heads.is_empty() || under.is_empty() {
        return None;
    }
    let both: Vec<&Text> = heads.iter().chain(under).copied().collect();
    let area = around(&both);
    let mut xs: Vec<f64> = vec![];
    // (a joining word, "AND", can stand on a line between two headings)
    let joins = |t: &&&Text| t.text.chars().filter(|c| c.is_alphabetic()).count() <= 3 && t.bbox[0] < area[2] && heads.iter().any(|h| std::ptr::eq(*h, **t));
    let plain: Vec<&Text> = both.iter().filter(|t| !joins(t)).copied().collect();
    for r in down.iter().filter(|r| r.at > area[0] && r.at < area[2] && divides_boxes(&plain, r, &area)) {
        if xs.last().is_none_or(|l| r.at - l > 1.5) {
            xs.push(r.at);
        }
    }
    let mut headed = 0;
    let mut from = f64::MIN;
    for x in xs.iter().copied().chain([f64::MAX]) {
        let inside = |t: &&&Text| middle(t) >= from && middle(t) < x;
        let head: Vec<&Text> = heads.iter().filter(inside).copied().collect();
        let body: Vec<&Text> = under.iter().filter(inside).copied().collect();
        if rows(&head).len() > 3 {
            return None;
        }
        headed += usize::from(!head.is_empty() && rows(&body).len() >= 4);
        from = x;
    }
    (headed >= 2).then_some(xs)
}

fn mid(t: &Text) -> f64 {
    (t.bbox[1] + t.bbox[3]) / 2.0
}
fn middle(t: &Text) -> f64 {
    (t.bbox[0] + t.bbox[2]) / 2.0
}

/// Whether the pieces of line at a height divide a part into rows: they run from side to side,
/// or reach both sides with nothing close above and below where they are broken off.
fn divides_rows(ts: &[&Text], line: &[Rule], y: f64, area: &[f64; 4]) -> bool {
    // text the line runs through (a line touches the tails of the letters above it)
    if ts.iter().any(|t| {
        let h = t.bbox[3] - t.bbox[1];
        y > t.bbox[1] + 0.3 * h && y < t.bbox[3] - 0.3 * h && line.iter().any(|r| r.from < t.bbox[2] && r.to > t.bbox[0])
    }) {
        return false;
    }
    let (above, below): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| mid(t) >= y);
    if above.is_empty() || below.is_empty() {
        return false;
    }
    let wide = (area[2] - area[0]).max(1.0);
    let mut ends: Vec<Rule> = line.to_vec();
    ends.sort_by(|a, b| a.from.total_cmp(&b.from));
    let (mut covered, mut at) = (0.0, area[0]);
    for r in &ends {
        covered += (r.to.min(area[2]) - r.from.max(at)).max(0.0);
        at = at.max(r.to);
    }
    // a line under words, as long as they are, underlines them
    let near = above.iter().filter(|t| t.bbox[1] - y < 4.0).copied().collect::<Vec<_>>();
    if let (false, [r]) = (near.is_empty(), line) {
        let a = around(&near);
        let inked: f64 = near.iter().map(|t| t.bbox[2] - t.bbox[0]).sum();
        if inked > 0.85 * (a[2] - a[0]) && (r.from - a[0]).abs() < 3.0 && (r.to - a[2]).abs() < 3.0 {
            return false;
        }
    }
    if covered >= 0.95 * wide {
        return true;
    }
    let first = line.iter().map(|r| r.from).fold(f64::MAX, f64::min);
    let last = line.iter().map(|r| r.to).fold(f64::MIN, f64::max);
    if covered < 0.6 * wide || first > area[0] + 0.03 * wide || last < area[2] - 0.03 * wide {
        return false;
    }
    ends.windows(2).all(|w| {
        let here = |t: &&&Text| t.bbox[2] > w[0].to && t.bbox[0] < w[1].from;
        let a: Vec<&Text> = above.iter().filter(here).copied().collect();
        let b: Vec<&Text> = below.iter().filter(here).copied().collect();
        if a.is_empty() || b.is_empty() {
            return true;
        }
        let (low, high) = (around(&a)[1], around(&b)[3]);
        low - high > 1.2 * (a[0].bbox[3] - a[0].bbox[1])
    })
}

/// Whether a line down divides a part into boxes: it runs beside all of its text and through none.
fn divides_boxes(ts: &[&Text], r: &Rule, area: &[f64; 4]) -> bool {
    let along = r.to.min(area[3]) - r.from.max(area[1]);
    if along < 0.9 * (area[3] - area[1]) || ts.iter().any(|t| t.bbox[0] < r.at - 1.5 && t.bbox[2] > r.at + 1.5) {
        return false;
    }
    let (left, right): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| middle(t) < r.at);
    !(left.is_empty() || right.is_empty() || of_the_rows(&left, &right) || of_the_rows(&right, &left))
}

/// A column that belongs to the rows beside it: every line of it is a row's number or a short
/// answer ("1a", "$", "Yes") at the height of a line on the other side.
fn of_the_rows(side: &[&Text], other: &[&Text]) -> bool {
    let theirs = rows(other);
    let mine = rows(side);
    let short = mine.iter().all(|r| {
        let t: String = r.iter().flat_map(|t| t.text.chars()).filter(|c| !c.is_whitespace()).collect();
        t.chars().count() <= 3 || t.chars().count() <= 6 && t.contains(|c: char| c.is_ascii_digit() || c == '$')
    });
    let level = mine.iter().filter(|r| theirs.iter().any(|o| (o[0].bbox[1] - r[0].bbox[1]).abs() < 2.5)).count();
    short && level * 2 > mine.len()
}

/// Where the text in the margin beside a form's rows ends: a gap from top to bottom, with lines
/// on its left that keep their own distance, not that of the lines on its right.
fn margin(ts: &[&Text], area: &[f64; 4]) -> Option<f64> {
    let wide = area[2] - area[0];
    let mut ends: Vec<(f64, f64)> = ts.iter().map(|t| (t.bbox[0], t.bbox[2])).collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut reach = f64::MIN;
    for (from, to) in ends {
        if reach > f64::MIN && from - reach > 3.5 && reach - area[0] < 0.25 * wide && reach - area[0] > 20.0 {
            let x = (from + reach) / 2.0;
            let (left, right): (Vec<&Text>, Vec<&Text>) = ts.iter().partition(|t| middle(t) < x);
            let (l, r) = (rows(&left), rows(&right));
            let level = l.iter().filter(|a| r.iter().any(|b| (a[0].bbox[1] - b[0].bbox[1]).abs() < 1.0)).count();
            let words = left.iter().filter(|t| t.text.chars().filter(|c| c.is_alphabetic()).count() > 2).count();
            // (two lines, the lower one level with a line on the right, under a line on the right
            // that stands above them both: a heading over a row's label, after the end of the
            // block above)
            let under = l.len() == 2 && r.iter().any(|b| (l[1][0].bbox[1] - b[0].bbox[1]).abs() < 1.5) && r.iter().any(|b| around(b)[1] >= around(&l[0])[3] - 0.5);
            if l.len() >= 2 && r.len() >= 2 && words >= 2 && (level * 2 <= l.len() || l.len() >= 4 && level * 4 <= 3 * l.len()) && !under {
                return Some(x);
            }
        }
        reach = reach.max(to);
    }
    None
}

/// The height that parts up to four lines set from side to side from the rows over or under them,
/// when those have words in their margin.
fn beside_a_margin(ts: &[&Text]) -> Option<f64> {
    let all = rows(ts);
    let area = around(ts);
    (1..=4.min(all.len().saturating_sub(4))).flat_map(|n| [(n, true), (n, false)]).find_map(|(n, over)| {
        let (first, second) = all.split_at(if over { n } else { all.len() - n });
        let (lines, others) = if over { (first, second) } else { (second, first) };
        let rest = others.concat();
        let x = margin(&rest, &around(&rest))?;
        let across = |r: &Vec<&Text>| (around(r)[0] - area[0]).abs() < 3.0;
        let through = lines.iter().flatten().any(|t| t.bbox[0] < x && t.bbox[2] > x);
        let (low, high) = (around(&first.concat())[1], around(&second.concat())[3]);
        // (set off from them, not one of their own lines)
        let apart = low - high > 0.25 * (first[0][0].bbox[3] - first[0][0].bbox[1]);
        (lines.iter().all(across) && through && apart).then_some((low + high) / 2.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(x: f64, y: f64, text: &str) -> Text {
        Text { bbox: [x, y, x + 5.0 * text.len() as f64, y + 10.0], text: text.into() }
    }
    /// The words of each part, in order.
    fn read(texts: &[Text], rules: &[[f64; 4]], fill: bool) -> Vec<Vec<String>> {
        let b = divide(texts, rules, fill);
        (0..b.parts.len()).map(|p| texts.iter().filter(|t| b.of(&t.bbox) == p).map(|t| t.text.clone()).collect()).collect()
    }

    #[test]
    fn rows_and_then_the_boxes_in_them() {
        let texts = [t(50.0, 700.0, "First name"), t(300.0, 700.0, "Last name"), t(50.0, 660.0, "I am aware that"), t(50.0, 648.0, "federal law"), t(300.0, 656.0, "Check one of these")];
        let rules = [[40.0, 680.0, 560.0, 680.5], [290.0, 640.0, 290.5, 720.0]];
        assert_eq!(read(&texts, &rules, false), [vec!["First name"], vec!["Last name"], vec!["I am aware that", "federal law"], vec!["Check one of these"]]);
    }

    #[test]
    fn a_tall_box_beside_two_rows_stays_whole() {
        let texts = [t(50.0, 700.0, "City"), t(50.0, 660.0, "Country"), t(300.0, 704.0, "Check here if you"), t(300.0, 692.0, "want three dollars"), t(300.0, 680.0, "to go to this fund")];
        let rules = [[40.0, 685.0, 290.0, 685.5], [290.0, 640.0, 290.5, 720.0]];
        assert_eq!(read(&texts, &rules, true), [vec!["City"], vec!["Country"], vec!["Check here if you", "want three dollars", "to go to this fund"]]);
    }

    #[test]
    fn the_numbers_of_the_rows_stay_with_them() {
        let texts = [t(50.0, 700.0, "Total amount from the form"), t(500.0, 700.0, "1a"), t(50.0, 685.0, "Household wages"), t(500.0, 685.0, "1b")];
        assert_eq!(read(&texts, &[[490.0, 670.0, 490.5, 720.0]], true).len(), 1);
    }

    #[test]
    fn words_in_the_margin_are_a_box_of_their_own() {
        let texts = [t(40.0, 700.0, "Filing Status"), t(40.0, 686.0, "Check only"), t(40.0, 676.0, "one box."),
            t(140.0, 698.0, "Single and married filing jointly"), t(140.0, 682.0, "Head of household"), t(140.0, 668.0, "Qualifying surviving spouse of the person")];
        assert_eq!(read(&texts, &[], true).len(), 2);
        assert_eq!(read(&texts, &[], false).len(), 1);
    }

    #[test]
    fn a_heading_over_a_rows_label_is_no_margin() {
        // a link under the last box of the block above, at the right, then a heading and a row's labels
        let texts = [t(470.0, 462.0, "(Look it up)"), t(36.0, 451.0, "Previous Address"), t(36.0, 434.0, "Street and number"), t(402.0, 433.0, "Apt."), t(462.0, 433.0, "Number")];
        assert_eq!(read(&texts, &[], true).len(), 1);
        // without the line above them both, words in the margin as before
        assert_eq!(read(&texts[1..], &[], true).len(), 1);
        let texts = [t(36.0, 451.0, "Amount"), t(36.0, 434.0, "You Owe"), t(202.0, 451.0, "Subtract line 33 from line 24"), t(202.0, 434.0, "Estimated tax penalty")];
        assert_eq!(read(&texts, &[], true).len(), 1);
        let texts = [t(36.0, 455.0, "Amount"), t(36.0, 434.0, "You Owe"), t(202.0, 446.0, "Subtract line 33 from line 24"), t(202.0, 434.0, "Estimated tax penalty")];
        assert_eq!(read(&texts, &[], true).len(), 2);
    }

    #[test]
    fn a_heading_is_read_with_the_column_under_it() {
        // a box with a row of headings and a line under it, and two columns of four lines each
        let mut texts = vec![t(40.0, 690.0, "LIST A"), t(230.0, 690.0, "AND"), t(260.0, 690.0, "LIST B")];
        for (k, y) in [660.0, 640.0, 620.0, 600.0].into_iter().enumerate() {
            texts.push(t(40.0, y, &format!("{}. A passport or a card", k + 1)));
            texts.push(t(260.0, y, &format!("{}. A licence or a record", k + 1)));
        }
        let rules = [[30.0, 710.0, 500.0, 710.0], [30.0, 680.0, 500.0, 680.0], [30.0, 590.0, 500.0, 590.0], [240.0, 590.0, 240.0, 710.0]];
        let parts: Vec<Vec<String>> = read(&texts, &rules, true).into_iter().filter(|p| !p.is_empty()).collect();
        assert_eq!(parts.iter().map(|p| p[0].as_str()).collect::<Vec<_>>(), ["LIST A", "1. A passport or a card", "LIST B", "1. A licence or a record"], "{parts:?}");
        // (the joining word on the line stays with the heading it is nearer to)
        assert_eq!(parts[0], ["LIST A", "AND"]);
        assert_eq!(divide(&texts, &rules, true).parts.iter().filter(|p| p.heads).count(), 2);
        // two rows of a form's boxes, one line of text in each, stay rows
        let texts = [t(40.0, 690.0, "First name"), t(260.0, 690.0, "Last name"), t(40.0, 660.0, "Street"), t(260.0, 660.0, "Town")];
        let rows: Vec<Vec<String>> = read(&texts, &rules, true).into_iter().filter(|p| !p.is_empty()).collect();
        assert_eq!(rows.iter().map(|p| p[0].as_str()).collect::<Vec<_>>(), ["First name", "Last name", "Street", "Town"]);
    }

    #[test]
    fn a_line_from_side_to_side_under_a_margin_is_a_part_of_its_own() {
        let texts = [t(40.0, 700.0, "Step 2:"), t(40.0, 686.0, "Multiple jobs"), t(40.0, 676.0, "or spouse works"),
            t(140.0, 698.0, "Complete this step if you hold more than one job"), t(140.0, 682.0, "Do only one of the following"), t(140.0, 668.0, "Use the worksheet on page four and enter it"),
            t(40.0, 652.0, "Complete the steps that follow on only one of these forms, for the job that pays most.")];
        let parts = read(&texts, &[], true);
        assert_eq!((parts.len(), parts[0].len(), parts[1].len(), parts[2].len()), (3, 3, 3, 1));
    }

    #[test]
    fn headings_stand_over_the_boxes_under_them() {
        // a line across under two headings, and a line down from it between two lists
        let texts = [t(60.0, 700.0, "List B"), t(60.0, 688.0, "Papers of identity"), t(160.0, 688.0, "AND"), t(200.0, 700.0, "List C"), t(200.0, 688.0, "Papers for work"),
            t(60.0, 660.0, "A driver's license"), t(60.0, 640.0, "A school card"), t(190.0, 660.0, "A birth certificate"), t(190.0, 640.0, "A tribal paper")];
        let rules = [[40.0, 680.0, 400.0, 680.5], [180.0, 620.0, 180.5, 680.0]];
        assert_eq!(read(&texts, &rules, false), [vec!["List B", "Papers of identity", "AND"], vec!["List C", "Papers for work"], vec!["A driver's license", "A school card"], vec!["A birth certificate", "A tribal paper"]]);
        // a sentence that runs on over where the line would be is left whole
        let texts = [t(60.0, 700.0, "At the time you file your"), t(186.0, 700.0, "return, are you a citizen?"), t(60.0, 660.0, "Yes, I am"), t(190.0, 660.0, "No, I am not")];
        assert_eq!(read(&texts, &rules, false).len(), 3);
    }

    #[test]
    fn words_in_a_margin_no_line_reaches_are_read_before_its_rows() {
        // a sentence from side to side, then three rows to sign with "Sign Here" in their margin
        let texts = [t(40.0, 150.0, "I declare that I am the person named on this form"), t(40.0, 74.0, "Sign"), t(40.0, 62.0, "Here"),
            t(70.0, 84.0, "Signature"), t(350.0, 84.0, "Date"), t(70.0, 58.0, "Title"), t(70.0, 37.0, "Spouse"), t(40.0, 20.0, "For the notice, see the next page of this form")];
        let rules = [[65.0, 95.0, 576.0, 95.5], [65.0, 69.0, 576.0, 69.5], [65.0, 48.0, 576.0, 48.5], [36.0, 32.0, 576.0, 32.5]];
        assert_eq!(read(&texts, &rules, true), [vec!["I declare that I am the person named on this form"], vec!["Sign", "Here"], vec!["Signature", "Date"], vec!["Title"], vec!["Spouse"],
            vec!["For the notice, see the next page of this form"]]);
    }

    #[test]
    fn lines_across_alone_leave_a_page_as_it_was() {
        let texts = [t(50.0, 700.0, "One"), t(50.0, 650.0, "Two")];
        assert_eq!(read(&texts, &[[40.0, 680.0, 560.0, 680.5]], true).len(), 1);
    }
}
