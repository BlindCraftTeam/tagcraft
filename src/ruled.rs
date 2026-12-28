//! Tables drawn with ruled lines, found from the lines: three or so across the page with the
//! same ends (as papers and reports set them: one above, one under the headers, one below), or a
//! grid. The lines say where a table is, so its cells can be sparse, long or spread over several
//! columns or rows, which text alone can't tell from prose (see `autotag::find_tables` for tables
//! without lines).

use crate::content::{Item, Kind, PageContent};
use std::collections::HashSet;

/// A cell with something in it: where it starts, how far it reaches, and its text on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    pub items: Vec<usize>,
}

/// A table found on a page.
#[derive(Clone, Debug)]
pub struct Table {
    pub bbox: [f64; 4],
    pub rows: usize,
    pub columns: usize,
    /// How many rows at the top hold column headers.
    pub heads: usize,
    /// Its first column says what each row is about: where no row holds column headers, or the
    /// table is read both ways.
    pub row_heads: bool,
    pub cells: Vec<Cell>,
}

/// A line across the page or down it: where it is, and from where to where.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub at: f64,
    pub from: f64,
    pub to: f64,
}

/// A stretch of text in one line of a table, with no wide gap or ruled line in it.
#[derive(Clone, Debug)]
struct Atom {
    line: usize,
    x0: f64,
    x1: f64,
    items: Vec<usize>,
    text: String,
    /// The lines down the page it sits between.
    room: (f64, f64),
    /// The columns it covers.
    columns: (usize, usize),
}

/// A line of text in a table, between two of its ruled lines.
#[derive(Clone, Debug)]
struct TextLine {
    band: usize,
    top: f64,
    bottom: f64,
    size: f64,
}

const LITTLE: f64 = 4.0;

/// The lines in one direction, pieces of one line (a table's cells often draw their own edges)
/// joined.
pub fn joined(rules: &[[f64; 4]], across: bool) -> Vec<Rule> {
    let mut v: Vec<Rule> = rules.iter().filter(|b| (b[2] - b[0] > b[3] - b[1]) == across).map(|b| {
        if across { Rule { at: (b[1] + b[3]) / 2.0, from: b[0], to: b[2] } } else { Rule { at: (b[0] + b[2]) / 2.0, from: b[1], to: b[3] } }
    }).collect();
    v.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out: Vec<Rule> = vec![];
    let mut k = 0;
    while k < v.len() {
        let mut end = k + 1;
        while end < v.len() && v[end].at - v[end - 1].at < 1.2 {
            end += 1;
        }
        let mut same = v[k..end].to_vec();
        same.sort_by(|a, b| a.from.total_cmp(&b.from));
        let first = out.len();
        for r in same {
            match out[first..].last_mut() {
                Some(l) if r.from - l.to <= LITTLE => l.to = l.to.max(r.to),
                _ => out.push(r),
            }
        }
        k = end;
    }
    out
}

/// Whether text is a number: mostly digits and the signs around them ("28.07", "2.5M", "$40"),
/// not a word with a digit in it ("top-1 err.").
pub fn number(t: &str) -> bool {
    let chars: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
    let digits = chars.iter().filter(|c| c.is_ascii_digit()).count();
    let signs = chars.iter().filter(|c| ".,%$€£+-–×·()/±".contains(**c)).count();
    let letters = chars.iter().filter(|c| c.is_alphabetic()).count();
    let word = t.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() > 3);
    !word && letters <= digits && digits > 0 && (digits + signs) * 2 >= chars.len()
}

fn words(t: &str) -> usize {
    t.split_whitespace().count()
}

/// A line of text that names a table or figure, or an algorithm's title.
fn names_a_figure(t: &str) -> bool {
    let mut w = t.split_whitespace();
    let first = w.next().unwrap_or("").trim_end_matches('.').to_lowercase();
    matches!(first.as_str(), "table" | "figure" | "fig" | "algorithm" | "listing") && w.next().is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit() || "IVX".contains(c)))
}

/// The ruled tables on a page, among the items `usable` allows (text that can be tagged, not
/// part of a drawing). A table that also holds text it doesn't allow is left alone.
pub fn tables(pc: &PageContent, usable: impl Fn(usize, &Item) -> bool) -> Vec<Table> {
    let across = joined(&pc.rules, true);
    let down = joined(&pc.rules, false);
    // lines across with the same ends, from the top of the page down
    let mut groups: Vec<Vec<Rule>> = vec![];
    for r in across.iter().rev().filter(|r| r.to - r.from >= 40.0) {
        match groups.iter_mut().find(|g| (g[0].from - r.from).abs() < LITTLE && (g[0].to - r.to).abs() < LITTLE) {
            Some(g) => g.push(*r),
            None => groups.push(vec![*r]),
        }
    }
    let mut out: Vec<(f64, Table)> = vec![];
    let make = |run: &[Rule], out: &mut Vec<(f64, Table)>| {
        let mut run = run.to_vec();
        run.splice(0..0, header_above(pc, &down, &run, &usable));
        let size = (run[0].to - run[0].from) * (run[0].at - run[run.len() - 1].at);
        let mut from = 0;
        for k in second_tables(pc, &down, &run).into_iter().chain([run.len() - 1]) {
            out.extend(Region::new(pc, &down, &run[from..=k]).table(pc, &across, &usable).map(|t| (size, t)));
            from = k;
        }
    };
    for g in groups.iter().filter(|g| g.len() >= 2) {
        // stretches of the group where every gap between two lines holds a table's rows
        let mut run: Vec<Rule> = vec![g[0]];
        // whether the rows before had a line down each side
        let mut framed = false;
        for r in &g[1..] {
            let last = run[run.len() - 1];
            let band = Region::new(pc, &down, &[last, *r]);
            // what stands between two grids, with no line down its sides, is no row of either
            if band.is_table_part(last.at - r.at) && (band.framed() || !framed) {
                framed = band.framed();
                run.push(*r);
            } else {
                make(&run, &mut out);
                run = vec![*r];
                framed = false;
            }
        }
        make(&run, &mut out);
    }
    // of two that overlap (a table inside a frame), the one whose lines take more room
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<Table> = vec![];
    for (_, t) in out {
        if !kept.iter().any(|k| k.bbox[0] < t.bbox[2] && t.bbox[0] < k.bbox[2] && k.bbox[1] < t.bbox[3] && t.bbox[1] < k.bbox[3]) {
            kept.push(t);
        }
    }
    kept.sort_by(|a, b| b.bbox[3].total_cmp(&a.bbox[3]));
    kept
}

/// What stands over a table's first line and belongs to it: bold headers, one or more over its
/// columns each, with or without a first row between them and the line. The lines to put above
/// the headers and under them, as if they were drawn there.
fn header_above(pc: &PageContent, down: &[Rule], run: &[Rule], usable: &impl Fn(usize, &Item) -> bool) -> Vec<Rule> {
    if run.len() < 2 {
        return vec![];
    }
    let columns = Region::new(pc, down, run).columns();
    let first = run[0];
    let mut above: Vec<(usize, &Item)> = pc.items.iter().enumerate().filter(|(_, it)| {
        let x = (it.bbox[0] + it.bbox[2]) / 2.0;
        it.kind == Kind::Text && it.render_mode != 3 && !it.text.trim().is_empty() && x > first.from - LITTLE && x < first.to + LITTLE && it.bbox[1] > first.at - 1.0
    }).collect();
    above.sort_by(|a, b| a.1.bbox[1].total_cmp(&b.1.bbox[1]));
    let mut hit: HashSet<usize> = HashSet::new();
    let mut top = first.at;
    let mut size = None;
    let mut under = None;
    for (i, it) in above {
        let over = columns.iter().enumerate().filter(|(_, c)| it.bbox[0] < c.1 - 0.5 && it.bbox[2] > c.0 + 0.5).map(|(c, _)| c).collect::<Vec<_>>();
        let gap = it.bbox[1] - top;
        let same = size.is_none_or(|s: f64| (s - it.font_size).abs() < 0.6);
        if !usable(i, it) || over.len() != 1 || gap > 1.6 * it.font_size || (!it.bold && !hit.is_empty()) || (!hit.is_empty() && (!same || gap > 0.8 * it.font_size)) {
            break;
        }
        if it.bold {
            if hit.is_empty() {
                size = Some(it.font_size);
                under = (top > first.at + 2.0).then_some((top + it.bbox[1]) / 2.0);
            }
            hit.insert(over[0]);
        }
        top = top.max(it.bbox[3]);
    }
    if columns.len() < 2 || hit.len() < 2 {
        return vec![];
    }
    [Some(top + 0.5), under].into_iter().flatten().map(|at| Rule { at, ..first }).collect()
}

/// Where a second table starts under the same lines: a title across on its own, and the first
/// one's headers again under it.
fn second_tables(pc: &PageContent, down: &[Rule], run: &[Rule]) -> Vec<usize> {
    let text = |k: usize| run.get(k + 1).map(|_| Region::new(pc, down, &run[k..=k + 1])).map(|r| (r.atoms.len(), r.atoms.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(" ")));
    let Some((1, _)) = text(0) else { return vec![] };
    let Some(heads) = text(1).filter(|t| t.0 > 1) else { return vec![] };
    (2..run.len().saturating_sub(1)).filter(|k| text(*k).is_some_and(|t| t.0 == 1) && text(k + 1).as_ref() == Some(&heads)).collect()
}

/// The part of a page between some lines across it with the same ends: its text in lines, and
/// each line in stretches.
struct Region {
    bbox: [f64; 4],
    rules: Vec<Rule>,
    /// The lines down through it.
    down: Vec<Rule>,
    lines: Vec<TextLine>,
    atoms: Vec<Atom>,
    items: Vec<usize>,
}

impl Region {
    fn new(pc: &PageContent, down: &[Rule], rules: &[Rule]) -> Region {
        let (first, last) = (rules[0], rules[rules.len() - 1]);
        let bbox = [first.from, last.at, first.to, first.at];
        let down: Vec<Rule> = down.iter().filter(|v| v.at > bbox[0] - LITTLE && v.at < bbox[2] + LITTLE && v.from < bbox[3] - 1.0 && v.to > bbox[1] + 1.0).copied().collect();
        let middle = |b: &[f64; 4]| ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let items: Vec<usize> = pc.items.iter().enumerate().filter(|(_, it)| {
            let (x, y) = middle(&it.bbox);
            it.kind == Kind::Text && it.render_mode != 3 && !it.text.trim().is_empty() && x > bbox[0] - LITTLE && x < bbox[2] + LITTLE && y > bbox[1] && y < bbox[3]
        }).map(|(i, _)| i).collect();
        let band_of = |y: f64| rules.windows(2).position(|w| y <= w[0].at && y > w[1].at).unwrap_or(0);
        let mut by_height = items.clone();
        by_height.sort_by(|a, b| pc.items[*b].bbox[3].total_cmp(&pc.items[*a].bbox[3]));
        let mut lines: Vec<TextLine> = vec![];
        let mut in_line: Vec<Vec<usize>> = vec![];
        for i in by_height {
            let b = pc.items[i].bbox;
            let band = band_of(middle(&b).1);
            let same = lines.iter().position(|l| l.band == band && b[3].min(l.top) - b[1].max(l.bottom) > 0.5 * (b[3] - b[1]).min(l.top - l.bottom).max(0.1));
            match same {
                Some(l) => {
                    // the line is as high as its largest text: a small raised figure joins it but
                    // doesn't stretch it into the next
                    if pc.items[i].font_size > lines[l].size {
                        lines[l] = TextLine { band, top: b[3], bottom: b[1], size: pc.items[i].font_size };
                    }
                    in_line[l].push(i);
                }
                None => {
                    lines.push(TextLine { band, top: b[3], bottom: b[1], size: pc.items[i].font_size });
                    in_line.push(vec![i]);
                }
            }
        }
        let mut atoms: Vec<Atom> = vec![];
        for (l, v) in in_line.iter_mut().enumerate() {
            v.sort_by(|a, b| pc.items[*a].bbox[0].total_cmp(&pc.items[*b].bbox[0]));
            let y = (lines[l].top + lines[l].bottom) / 2.0;
            let walls: Vec<f64> = down.iter().filter(|w| w.from <= y && w.to >= y).map(|w| w.at).collect();
            let room = |x: f64| (walls.iter().filter(|w| **w <= x).cloned().fold(bbox[0], f64::max), walls.iter().filter(|w| **w > x).cloned().fold(bbox[2], f64::min));
            for i in v.iter() {
                let it = &pc.items[*i];
                if it.sign_part {
                    continue;
                }
                let (x0, x1) = (it.bbox[0], it.bbox[2]);
                let here = room((x0 + x1) / 2.0);
                match atoms.last_mut() {
                    // a sign between two numbers ("× 3", a control character where the font
                    // doesn't say which sign it draws) goes with the one before it
                    Some(a) if a.line == l && a.room == here && x0 - a.x1 <= lines[l].size.max(1.0) * if it.text.starts_with(|c: char| c.is_control() || "×±·=".contains(c)) && a.text.trim_end().ends_with(|c: char| c.is_ascii_digit()) { 4.0 } else { 0.5 } => {
                        if x0 - a.x1 > 0.15 * lines[l].size {
                            a.text.push(' ');
                        }
                        a.text.push_str(&it.text);
                        a.x1 = a.x1.max(x1);
                        a.items.push(*i);
                    }
                    _ => atoms.push(Atom { line: l, x0, x1, items: vec![*i], text: it.text.clone(), room: here, columns: (0, 0) }),
                }
            }
        }
        // a long cell can reach close to the next: a stretch is cut where three lines or more
        // have another one start after a gap
        let starts: Vec<f64> = atoms.windows(2).filter(|w| w[0].line == w[1].line).map(|w| w[1].x0).collect();
        let mut k = 0;
        while k < atoms.len() {
            let a = &atoms[k];
            let cut = (1..a.items.len()).find(|n| {
                let (before, it) = (&pc.items[a.items[n - 1]], &pc.items[a.items[*n]]);
                it.bbox[0] - before.bbox[2] > 0.15 * it.font_size && starts.iter().filter(|x| (**x - it.bbox[0]).abs() < 1.0).count() >= 3
            });
            if let Some(n) = cut {
                let part = |items: &[usize]| Atom {
                    x0: pc.items[items[0]].bbox[0],
                    x1: items.iter().map(|i| pc.items[*i].bbox[2]).fold(f64::MIN, f64::max),
                    items: items.to_vec(),
                    text: items.iter().map(|i| pc.items[*i].text.as_str()).collect::<Vec<_>>().join(" "),
                    ..a.clone()
                };
                let two = [part(&a.items[..n]), part(&a.items[n..])];
                atoms.splice(k..=k, two);
            }
            k += 1;
        }
        for a in &mut atoms {
            a.text = a.text.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        Region { bbox, rules: rules.to_vec(), down, lines, atoms, items }
    }

    /// A line down each of its sides, from its top to its bottom.
    fn framed(&self) -> bool {
        let side = |x: f64| self.down.iter().any(|v| (v.at - x).abs() < LITTLE && v.from <= self.bbox[1] + 1.0 && v.to >= self.bbox[3] - 1.0);
        side(self.bbox[0]) && side(self.bbox[2])
    }

    /// Whether the lines down divide it into boxes that each have their own lines across, at
    /// heights of their own: lists set side by side in one frame, not a table's rows.
    fn lists_side_by_side(&self, part: &[Rule]) -> bool {
        let high = self.bbox[3] - self.bbox[1];
        let mut walls: Vec<f64> = self.down.iter().filter(|v| v.at > self.bbox[0] + 8.0 && v.at < self.bbox[2] - 8.0 && v.to.min(self.bbox[3]) - v.from.max(self.bbox[1]) > 0.85 * high).map(|v| v.at).collect();
        walls.sort_by(f64::total_cmp);
        let room = |r: &Rule| walls.iter().filter(|w| **w < (r.from + r.to) / 2.0).count();
        let inside: Vec<Vec<f64>> = (0..=walls.len()).map(|k| part.iter().filter(|r| room(r) == k && walls.iter().all(|w| r.from > *w - LITTLE || r.to < *w + LITTLE)).map(|r| r.at).collect()).collect();
        let full: Vec<&Vec<f64>> = inside.iter().filter(|v| v.len() >= 3).collect();
        full.iter().enumerate().any(|(k, a)| full[k + 1..].iter().any(|b| {
            let level = a.iter().filter(|y| b.iter().any(|o| (**y - *o).abs() < 2.0)).count();
            level * 2 < a.len().min(b.len())
        }))
    }

    /// Lines down inside it, not only at its sides.
    fn walled(&self) -> bool {
        self.down.iter().any(|v| v.at > self.bbox[0] + 8.0 && v.at < self.bbox[2] - 8.0)
    }

    /// Whether what stands between two lines can be a table's rows: not a paragraph or a caption
    /// between two tables, nor a stretch of empty page.
    fn is_table_part(&self, height: f64) -> bool {
        if self.items.is_empty() {
            return height < 20.0;
        }
        let first = self.atoms.first().map(|a| a.text.as_str()).unwrap_or("");
        if names_a_figure(first) {
            return false;
        }
        let one_sided = (0..self.lines.len()).filter(|l| self.atoms.iter().filter(|a| a.line == *l).count() < 2).count();
        self.walled() || self.atoms.iter().all(|a| words(&a.text) <= 10) && (one_sided <= 1.max(self.lines.len() / 2) || self.gap_down())
    }

    /// Whether a gap runs down through all its text, with three lines or more on both sides of it:
    /// a long cell beside a short one.
    fn gap_down(&self) -> bool {
        let gaps = self.atoms.windows(2).filter(|w| w[0].line == w[1].line).map(|w| w[1].x0 - 0.1);
        gaps.into_iter().any(|g| {
            let on = |l: usize, right: bool| self.atoms.iter().any(|a| a.line == l && if right { a.x0 >= g } else { a.x1 <= g });
            self.atoms.iter().all(|a| a.x1 <= g || a.x0 >= g) && (0..self.lines.len()).filter(|l| on(*l, false) && on(*l, true)).count() >= 3
        })
    }

    /// The table drawn here, if it is one.
    fn table(mut self, pc: &PageContent, across: &[Rule], usable: &impl Fn(usize, &Item) -> bool) -> Option<Table> {
        if self.rules.len() < 2 || self.lines.len() < 2 || self.items.iter().any(|i| !usable(*i, &pc.items[*i])) {
            return None;
        }
        let columns = self.columns();
        self.cut(pc, &columns);
        if columns.len() < 2 {
            return None;
        }
        // lines across part of it (under a header that stands over several columns)
        let part: Vec<Rule> = across.iter().filter(|r| r.at < self.bbox[3] - 1.0 && r.at > self.bbox[1] + 1.0 && r.from > self.bbox[0] - LITTLE && r.to < self.bbox[2] + LITTLE && !self.rules.iter().any(|f| (f.at - r.at).abs() < 1.2)).copied().collect();
        if self.lists_side_by_side(&part) {
            return None;
        }
        self.reach(&columns, &part);
        let (row_of, bands) = self.rows(&part, &columns);
        let rows = row_of.iter().max()? + 1;
        // cells: the stretches that share a row and a column
        let mut cells: Vec<Cell> = vec![];
        for a in &self.atoms {
            let row = row_of[a.line];
            match cells.iter_mut().find(|c| c.row == row && c.column <= a.columns.1 && a.columns.0 < c.column + c.columns) {
                Some(c) => {
                    let end = (c.column + c.columns).max(a.columns.1 + 1);
                    c.column = c.column.min(a.columns.0);
                    c.columns = end - c.column;
                    c.items.extend(a.items.iter().copied());
                }
                None => cells.push(Cell { row, column: a.columns.0, rows: 1, columns: a.columns.1 - a.columns.0 + 1, items: a.items.clone() }),
            }
        }
        // a bracket drawn in parts goes with the cell beside it
        for i in self.items.iter().filter(|i| pc.items[**i].sign_part) {
            let b = pc.items[*i].bbox;
            let far = |c: &Cell| c.items.iter().filter(|j| !pc.items[**j].sign_part).map(|j| {
                let o = pc.items[*j].bbox;
                (o[0] - b[2]).max(b[0] - o[2]).max(0.0) + (o[1] - b[3]).max(b[1] - o[3]).max(0.0)
            }).fold(f64::MAX, f64::min);
            if let Some(c) = (0..cells.len()).min_by(|x, y| far(&cells[*x]).total_cmp(&far(&cells[*y]))) {
                cells[c].items.push(*i);
            }
        }
        for c in &mut cells {
            c.items.sort_unstable();
        }
        // numbers or bullets in a column of their own, each before its words, are a list with a
        // line drawn after every item
        let marks = |c: &Cell| {
            let t: String = c.items.iter().map(|i| pc.items[*i].text.as_str()).collect();
            crate::lists::marker(t.trim()).is_some_and(|m| m.len >= t.trim().len())
        };
        if columns.len() == 2 && cells.iter().filter(|c| c.column == 0).all(marks) && cells.iter().any(|c| c.column == 0) {
            return None;
        }
        let filled = |r: usize| cells.iter().filter(|c| c.row == r).count();
        let long = self.atoms.iter().any(|a| words(&a.text) > 12);
        // two lines of text between two lines drawn across are a form's line to sign, not a table
        if rows < 2 || (self.rules.len() == 2 && rows < 3) || cells.len() < 4 || (0..rows).filter(|r| filled(*r) >= 2).count() * 2 < rows || (long && !self.walled()) {
            return None;
        }
        // headers: the rows above the first inner line, when rows under it stand together; in a
        // table ruled after every row, its first row unless it holds numbers and isn't bold
        let text = |c: &Cell| c.items.iter().map(|i| pc.items[*i].text.as_str()).collect::<String>();
        let numbers = |r: usize| cells.iter().any(|c| c.row == r && number(&text(c)));
        let bold = |r: usize| cells.iter().filter(|c| c.row == r).all(|c| c.items.iter().all(|i| pc.items[*i].bold));
        let in_band = |b: usize| (0..rows).filter(|r| bands[*r] == b).count();
        let above = in_band(bands[0]);
        let grouped = above <= 3 && above < rows && (0..rows).any(|r| bands[r] != bands[0] && in_band(bands[r]) > above.max(1));
        let heads = if grouped { above } else if bold(0) || !numbers(0) { if above <= 3 && above < rows { above } else { 1 } } else { 0 };
        // under a header over several columns come the headers of each
        let mut heads = heads;
        while heads > 0 && heads < rows - 1 && heads < 4 && cells.iter().any(|c| c.row == heads - 1 && (c.column > 0 || c.columns == columns.len()) && c.columns > 1 && cells.iter().filter(|o| o.row == heads && o.column >= c.column && o.column < c.column + c.columns).map(|o| o.columns).sum::<usize>() > 1) {
            heads += 1;
        }
        // under column headers too, where the table is read both ways: every row starts with words
        // of its own, and all its other cells are numbers ("$10,000 - 19,999 | 380 | 1,380 | ...")
        let starts: Vec<String> = cells.iter().filter(|c| c.column == 0 && c.row >= heads).map(|c| text(c).split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        let both_ways = heads > 0 && columns.len() >= 3 && starts.len() >= 2 && starts.len() == rows - heads && starts.iter().all(|t| !t.is_empty())
            && starts.iter().collect::<std::collections::HashSet<_>>().len() == starts.len()
            && cells.iter().filter(|c| c.row >= heads && c.column > 0).all(|c| text(c).trim().is_empty() || number(&text(c)))
            && cells.iter().any(|c| c.row >= heads && c.column > 0 && number(&text(c)));
        let row_heads = both_ways || heads == 0 && cells.iter().filter(|c| c.column == 0).all(|c| !number(&text(c)));
        self.tall(&mut cells, &part, &bands, &row_of, rows, &columns);
        Some(Table { bbox: self.bbox, rows, columns: columns.len(), heads, row_heads, cells })
    }

    /// The columns, as stretches across the page. The narrowest text sets them; a wider stretch
    /// that covers two of them stands over both when some line has text in each, and else makes
    /// them one.
    fn columns(&self) -> Vec<(f64, f64)> {
        let mut order: Vec<usize> = (0..self.atoms.len()).collect();
        order.sort_by(|a, b| (self.atoms[*a].x1 - self.atoms[*a].x0).total_cmp(&(self.atoms[*b].x1 - self.atoms[*b].x0)));
        let mut cols: Vec<(f64, f64)> = vec![];
        let mut over: HashSet<usize> = HashSet::new();
        let touches = |a: &Atom, c: &(f64, f64)| a.x0 < c.1 - 0.5 && a.x1 > c.0 + 0.5;
        for k in order {
            let a = &self.atoms[k];
            let hit: Vec<(f64, f64)> = cols.iter().filter(|c| touches(a, c)).copied().collect();
            let apart = |l: usize| {
                let mut in_cols: Vec<usize> = self.atoms.iter().enumerate().filter(|(j, o)| o.line == l && *j != k && !over.contains(j)).filter_map(|(_, o)| hit.iter().position(|c| touches(o, c))).collect();
                in_cols.sort_unstable();
                in_cols.dedup();
                in_cols.len() >= 2
            };
            if hit.len() >= 2 && (0..self.lines.len()).any(apart) {
                over.insert(k);
                continue;
            }
            let one = hit.iter().fold((a.x0, a.x1), |u, c| (u.0.min(c.0), u.1.max(c.1)));
            cols.retain(|c| !hit.contains(c));
            cols.push(one);
        }
        cols.sort_by(|a, b| a.0.total_cmp(&b.0));
        // two side by side that no line has text in both of are one (a header set left over
        // numbers set right), unless a line runs down between them
        let used = |l: usize, c: &(f64, f64)| self.atoms.iter().enumerate().any(|(k, a)| a.line == l && !over.contains(&k) && touches(a, c));
        let mut k = 0;
        while k + 1 < cols.len() {
            let (a, b) = (cols[k], cols[k + 1]);
            let wall = self.down.iter().any(|v| v.at > a.1 - 2.0 && v.at < b.0 + 2.0);
            if !wall && !(0..self.lines.len()).any(|l| used(l, &a) && used(l, &b)) {
                cols[k] = (a.0, b.1);
                cols.remove(k + 1);
            } else {
                k += 1;
            }
        }
        cols
    }

    /// Cuts a stretch that stands over several columns where a gap wider than a space between
    /// words falls between two of them: two narrow headers close together.
    fn cut(&mut self, pc: &PageContent, columns: &[(f64, f64)]) {
        let col = |i: usize| {
            let b = pc.items[i].bbox;
            let mut hit = (0..columns.len()).filter(|c| b[0] < columns[*c].1 - 0.5 && b[2] > columns[*c].0 + 0.5);
            hit.next().filter(|_| hit.next().is_none())
        };
        let mut out: Vec<Atom> = vec![];
        for a in self.atoms.drain(..) {
            let gap = 0.4 * self.lines[a.line].size;
            let at = (1..a.items.len()).find(|k| {
                let (p, n) = (a.items[k - 1], a.items[*k]);
                pc.items[n].bbox[0] - pc.items[p].bbox[2] > gap && matches!((col(p), col(n)), (Some(x), Some(y)) if x != y)
            });
            let Some(at) = at else {
                out.push(a);
                continue;
            };
            for part in [&a.items[..at], &a.items[at..]] {
                let edge = |k: usize, f: fn(f64, f64) -> f64| part.iter().map(|i| pc.items[*i].bbox[k]).reduce(f).unwrap_or(0.0);
                let text = part.iter().map(|i| pc.items[*i].text.trim()).collect::<Vec<_>>().join(" ");
                out.push(Atom { x0: edge(0, f64::min), x1: edge(2, f64::max), items: part.to_vec(), text, ..a.clone() });
            }
        }
        self.atoms = out;
    }

    /// The columns each stretch covers: the ones it stands over, and as far as the lines down on
    /// both sides of it, or the short line under it, reach.
    fn reach(&mut self, columns: &[(f64, f64)], part: &[Rule]) {
        let middle = |c: &(f64, f64)| (c.0 + c.1) / 2.0;
        let sides = (self.bbox[0], self.bbox[2]);
        let mut count: std::collections::HashMap<(usize, u64), usize> = Default::default();
        for a in &self.atoms {
            *count.entry((a.line, a.room.0.to_bits())).or_default() += 1;
        }
        let lone: HashSet<(usize, u64)> = count.into_iter().filter(|(_, n)| *n == 1).map(|(k, _)| k).collect();
        // text that shares its line between two lines down with more: it stands in its column
        let set: Vec<(usize, f64, f64)> = self.atoms.iter().filter(|a| !lone.contains(&(a.line, a.room.0.to_bits()))).map(|a| (a.line, a.x0, a.x1)).collect();
        let alone_in_band: HashSet<usize> = self.lines.iter().map(|l| l.band).filter(|b| self.atoms.iter().filter(|a| self.lines[a.line].band == *b).count() == 1).collect();
        for a in &mut self.atoms {
            let l = &self.lines[a.line];
            let mut from = a.x0;
            let mut to = a.x1;
            let own: Vec<usize> = (0..columns.len()).filter(|c| a.x0 < columns[*c].1 - 0.5 && a.x1 > columns[*c].0 + 0.5).collect();
            // alone and in the middle between two lines down, and not in line with a column's own
            // text: over all the columns there
            let middle_of = |x: &(f64, f64)| (x.0 + x.1) / 2.0;
            let alone = lone.contains(&(a.line, a.room.0.to_bits())) && a.room != sides && (middle_of(&(a.x0, a.x1)) - middle_of(&a.room)).abs() < 2.0;
            let in_line = own.len() == 1 && set.iter().any(|(line, x0, x1)| *line != a.line && ((x0 + x1) / 2.0 - (a.x0 + a.x1) / 2.0).abs() < 0.6);
            // alone between two lines across, in the middle of the table: over all of it
            let title = a.room == sides && alone_in_band.contains(&l.band) && (middle_of(&(a.x0, a.x1)) - middle_of(&sides)).abs() < 3.0;
            if title || (alone && !in_line) || (a.room != sides && own.len() > 1) {
                from = from.min(a.room.0);
                to = to.max(a.room.1);
            }
            if let Some(r) = part.iter().filter(|r| r.at < l.bottom + 3.0 && r.at > l.bottom - 1.5 * l.size && r.from < a.x0 + 2.0 && r.to > a.x1 - 2.0).max_by(|x, y| x.at.total_cmp(&y.at)) {
                from = from.min(r.from);
                to = to.max(r.to);
            }
            let inside: Vec<usize> = (0..columns.len()).filter(|c| own.contains(c) || (middle(&columns[*c]) > from && middle(&columns[*c]) < to)).collect();
            a.columns = (inside.first().copied().unwrap_or(0), inside.last().copied().unwrap_or(0));
        }
        // two side by side share no column: a long label that runs a little into the next one
        // leaves it to the text that stands there (a line's stretches are in order)
        for k in 1..self.atoms.len() {
            let (a, b) = (self.atoms[k - 1].clone(), self.atoms[k].clone());
            if a.line == b.line && a.columns.1 >= b.columns.0 {
                if b.columns.0 > a.columns.0 {
                    self.atoms[k - 1].columns.1 = b.columns.0 - 1;
                } else if b.columns.1 > a.columns.1 {
                    self.atoms[k].columns.0 = a.columns.1 + 1;
                }
            }
        }
    }

    /// The table's row each line of text is in, and the band between two full lines each row is
    /// in.
    fn rows(&self, part: &[Rule], columns: &[(f64, f64)]) -> (Vec<usize>, Vec<usize>) {
        let mut order: Vec<usize> = (0..self.lines.len()).collect();
        order.sort_by(|a, b| self.lines[*b].top.total_cmp(&self.lines[*a].top));
        let bands: HashSet<usize> = self.lines.iter().map(|l| l.band).collect();
        let first = self.lines[order[0]].band;
        let has_number = |l: usize| self.atoms.iter().any(|a| a.line == l && number(&a.text));
        let in_first: Vec<usize> = order.iter().copied().filter(|l| self.lines[*l].band == first).collect();
        // a header set on two or three lines is one row
        let one_head = bands.len() > 1 && in_first.len() <= 3 && !in_first.iter().any(|l| has_number(*l));
        let between = |a: &TextLine, b: &TextLine| part.iter().any(|r| r.at < (a.top + a.bottom) / 2.0 && r.at > (b.top + b.bottom) / 2.0);
        // lines that run into each other in one column (a formula set beside its factor, a
        // bracket's parts): what stands between two ruled lines there is one row
        let meet = |a: usize, b: usize| self.atoms.iter().filter(|x| x.line == a).any(|x| self.atoms.iter().any(|y| y.line == b && x.columns.0 <= y.columns.1 && y.columns.0 <= x.columns.1));
        let into = |a: usize, b: usize| self.lines[b].top - self.lines[a].bottom > 0.2 * self.lines[a].size.min(self.lines[b].size);
        // each line's stretch of the band, counted down between the short lines across it
        let mut stretch: Vec<usize> = vec![0; self.lines.len()];
        for w in order.windows(2) {
            stretch[w[1]] = stretch[w[0]] + usize::from(self.lines[w[0]].band != self.lines[w[1]].band || between(&self.lines[w[0]], &self.lines[w[1]]));
        }
        let solid: HashSet<usize> = order.windows(2).filter(|w| stretch[w[0]] == stretch[w[1]] && into(w[0], w[1]) && meet(w[0], w[1])).map(|w| stretch[w[0]]).collect();
        // rows that are numbered: words with no number, alone in the first column, go on with the
        // row above them
        let more = |l: usize| self.atoms.iter().filter(|a| a.line == l).all(|a| a.columns == (0, 0) && !number(&a.text) && crate::lists::marker(&a.text).is_none());
        let marks: Vec<crate::lists::Marker> = order.iter().filter_map(|l| self.atoms.iter().find(|a| a.line == *l && a.columns.0 == 0)).filter_map(|a| crate::lists::marker(&a.text)).collect();
        let counted = marks.windows(2).filter(|m| m[0].then(&m[1])).count() >= 3;
        let whole = self.whole_bands(&order, first, part, columns);
        let mut row_of = vec![0; self.lines.len()];
        let mut row_bands: Vec<usize> = vec![first];
        for w in order.windows(2) {
            let (a, b) = (&self.lines[w[0]], &self.lines[w[1]]);
            // a label set halfway down several rows has a line of its own between two of them
            let row = row_bands.len() - 1;
            let clash = |x: &Atom| self.atoms.iter().any(|y| y.line != w[1] && row_of[y.line] == row && order.iter().take_while(|l| **l != w[1]).any(|l| *l == y.line) && y.columns.0 <= x.columns.1 && x.columns.0 <= y.columns.1);
            let beside = b.top - a.bottom > 0.2 * a.size.min(b.size) && !self.atoms.iter().any(|x| x.line == w[1] && clash(x));
            let same = a.band == b.band && whole.contains(&a.band) || a.band == b.band && !between(a, b) && ((counted && row_of[w[0]] > 0 && more(w[1])) || (one_head && a.band == first) || solid.contains(&stretch[w[0]]) || beside || self.goes_on(w[0], w[1], columns));
            if !same {
                row_bands.push(b.band);
            }
            row_of[w[1]] = row_bands.len() - 1;
        }
        (row_of, row_bands)
    }

    /// The bands that hold one row each, however many lines of text are in them: all of them
    /// in a table with a line drawn between its rows (its cells' words run on over several
    /// lines, and no band holds rows of its own: numbers under each other, or lines that start
    /// anew in the first column), and one whose columns are set each on their own, their lines
    /// at different heights.
    fn whole_bands(&self, order: &[usize], first: usize, part: &[Rule], columns: &[(f64, f64)]) -> HashSet<usize> {
        let bands: HashSet<usize> = self.lines.iter().map(|l| l.band).collect();
        let at = |l: usize, c: usize| self.atoms.iter().find(|a| a.line == l && a.columns == (c, c));
        let mut runs_on = false;
        let mut rows_inside = false;
        let mut out: HashSet<usize> = HashSet::new();
        for b in &bands {
            let lines: Vec<usize> = order.iter().copied().filter(|l| self.lines[*l].band == *b).collect();
            let mut starts = 0;
            for c in 0..columns.len() {
                let own: Vec<&Atom> = lines.iter().filter_map(|l| at(*l, c)).collect();
                rows_inside |= *b != first && own.iter().filter(|a| number(&a.text)).count() >= 2;
                for (k, a) in own.iter().enumerate() {
                    let on = k > 0 && self.words_go_on(own[k - 1], a, columns);
                    runs_on |= on && (*b != first || bands.len() == 2);
                    let bullet = crate::lists::marker(&a.text).is_some_and(|m| m.bullet());
                    let beside = self.atoms.iter().any(|o| o.line == a.line && o.columns.0 > 0);
                    starts += usize::from(c == 0 && beside && !on && !(k > 0 && bullet));
                }
            }
            // (a line or two in a long cell can stop short)
            let long = lines.iter().filter(|l| at(**l, 0).is_some()).count();
            rows_inside |= *b != first && starts >= 2 && starts * 4 > long;
            let past_first = |l: usize| self.atoms.iter().any(|a| a.line == l && a.columns.0 > 0);
            let apart = lines.iter().enumerate().flat_map(|(k, x)| lines[k + 1..].iter().map(move |y| (*x, *y))).filter(|(x, y)| {
                let (p, q) = (&self.lines[*x], &self.lines[*y]);
                past_first(*x) && past_first(*y) && q.top - p.bottom > 0.2 * p.size.min(q.size)
            }).count();
            // (a line drawn under more than half of it has rows above and below)
            let halved = part.iter().any(|r| r.to - r.from > 0.5 * (self.bbox[2] - self.bbox[0]) && lines.iter().any(|l| self.lines[*l].bottom > r.at) && lines.iter().any(|l| self.lines[*l].top < r.at));
            // a cell's one line set halfway down the lines of the cell beside it, level with none
            // of them, is no row of its own
            let middle = |l: usize| (self.lines[l].top + self.lines[l].bottom) / 2.0;
            let in_column = |c: usize| lines.iter().copied().filter(|l| at(*l, c).is_some()).collect::<Vec<usize>>();
            let halfway = lines.len() >= 3 && !halved && lines.iter().all(|l| self.atoms.iter().filter(|a| a.line == *l).all(|a| a.columns.0 == a.columns.1)) && (0..columns.len()).any(|c| {
                let block = in_column(c);
                block.len() >= 2 && block.len() + 1 == lines.len() && lines.iter().filter(|l| !block.contains(l)).all(|l| {
                    let size = self.lines[*l].size.max(1.0);
                    let centre = (self.lines[block[0]].top + self.lines[block[block.len() - 1]].bottom) / 2.0;
                    (middle(*l) - centre).abs() < 0.6 * size && block.iter().all(|o| (middle(*o) - middle(*l)).abs() > 0.25 * size)
                })
            });
            if apart >= 3 && !halved || halfway {
                out.insert(*b);
            }
        }
        if bands.len() >= 2 && runs_on && !rows_inside {
            out.extend(bands);
        }
        out
    }

    /// Whether `m`'s words go on from `over`'s, on the line above it in the same cell: no room
    /// was left there for the next word, or it stops at a comma.
    fn words_go_on(&self, over: &Atom, m: &Atom, columns: &[(f64, f64)]) -> bool {
        let next = m.text.split_whitespace().next().unwrap_or("").chars().count() as f64;
        let letter = (m.x1 - m.x0) / m.text.chars().count().max(1) as f64;
        let wall = if self.walled() { m.room.1 } else { columns[m.columns.1].1 };
        !number(&m.text) && words(&over.text) >= 2 && (over.text.ends_with(',') || over.x1 + (next + 1.0) * letter > wall - 2.0)
    }

    /// Whether a line only goes on with the cells of the line above it.
    fn goes_on(&self, above: usize, line: usize, columns: &[(f64, f64)]) -> bool {
        let (a, b) = (&self.lines[above], &self.lines[line]);
        if a.bottom - b.top > 0.6 * b.size {
            return false;
        }
        let mine: Vec<&Atom> = self.atoms.iter().filter(|x| x.line == line).collect();
        mine.iter().all(|m| {
            let Some(over) = self.atoms.iter().find(|x| x.line == above && x.columns.0 <= m.columns.1 && m.columns.0 <= x.columns.1) else { return false };
            self.words_go_on(over, m, columns)
        })
    }

    /// Cells that reach down over several rows: a header with no line under it beside one that
    /// stands over its own columns, and a label alone in its column between two full lines.
    fn tall(&self, cells: &mut Vec<Cell>, part: &[Rule], bands: &[usize], row_of: &[usize], rows: usize, columns: &[(f64, f64)]) {
        let middles = |r: usize| self.lines.iter().enumerate().filter(move |(l, _)| row_of[*l] == r).map(|(_, l)| (l.top + l.bottom) / 2.0);
        let edge = |r: usize| (middles(r).fold(f64::MIN, f64::max), middles(r + 1).fold(f64::MAX, f64::min));
        // the line between two rows runs under column c
        let ruled = |r: usize, c: usize| {
            let (above, below) = edge(r);
            let x = (columns[c].0 + columns[c].1) / 2.0;
            part.iter().any(|p| p.at < above && p.at > below && p.from < x && p.to > x)
        };
        let any = |r: usize| (0..columns.len()).any(|c| ruled(r, c));
        for k in 0..cells.len() {
            let c = cells[k].clone();
            let free = |r: usize, cells: &[Cell]| !cells.iter().enumerate().any(|(j, o)| j != k && r >= o.row && r < o.row + o.rows && o.column < c.column + c.columns && c.column < o.column + o.columns);
            let band: Vec<usize> = (0..rows).filter(|r| bands[*r] == bands[c.row]).collect();
            let (mut top, mut end) = (c.row, c.row);
            if c.column == 0 && c.columns == 1 && bands[0] != bands[rows - 1] && bands[c.row] != bands[0] && band.len() > 1 && band.iter().all(|r| *r == c.row || free(*r, cells)) && !band.iter().any(|r| *r != band[band.len() - 1] && any(*r)) {
                (top, end) = (band[0], band[band.len() - 1]);
            } else {
                while end + 1 < rows && bands[end + 1] == bands[end] && any(end) && !(c.column..c.column + c.columns).any(|x| ruled(end, x)) && free(end + 1, cells) {
                    end += 1;
                }
                while top > 0 && bands[top - 1] == bands[top] && any(top - 1) && !(c.column..c.column + c.columns).any(|x| ruled(top - 1, x)) && free(top - 1, cells) {
                    top -= 1;
                }
            }
            cells[k].row = top;
            cells[k].rows = end - top + 1;
        }
        cells.sort_by_key(|c| (c.row, c.column));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables on a page with these contents, each as rows of its cells' text: a header with
    /// a star before it, a cell over several columns with their number after it.
    fn found(c: &str) -> Vec<Vec<String>> {
        let d = crate::measure::build(&[c], None, None);
        let pc = &d.content[0];
        tables(pc, |_, _| true).iter().map(|t| (0..t.rows).map(|r| {
            t.cells.iter().filter(|c| c.row == r).map(|c| {
                let words = c.items.iter().map(|i| pc.items[*i].text.trim()).collect::<Vec<_>>().join(" ");
                let head = if r < t.heads || (t.row_heads && c.column == 0) { "*" } else { "" };
                let span = if c.columns > 1 { format!(" /{}", c.columns) } else { String::new() } + &if c.rows > 1 { format!(" |{}", c.rows) } else { String::new() };
                format!("{head}{words}{span}")
            }).collect::<Vec<_>>().join("; ")
        }).collect()).collect()
    }

    /// Text at a place, in Helvetica (F1) or Helvetica Bold (F2), 10 points high.
    fn at(font: &str, x: i32, y: i32, t: &str) -> String {
        format!("BT /{font} 10 Tf {x} {y} Td ({t}) Tj ET ")
    }

    fn across(y: i32) -> String {
        format!("50 {y} m 400 {y} l S ")
    }

    #[test]
    fn three_lines_and_a_header_over_two_columns() {
        let c = [
            across(700), at("F1", 50, 688, "Model"), at("F1", 212, 688, "BLEU"), "180 684 m 262 684 l S ".into(),
            at("F1", 180, 672, "EN-DE"), at("F1", 232, 672, "EN-FR"), at("F1", 330, 672, "Cost"), across(668),
            at("F1", 50, 656, "ByteNet"), at("F1", 180, 656, "23.75"), at("F1", 330, 656, "3.3"),
            at("F1", 50, 644, "GNMT"), at("F1", 180, 644, "24.6"), at("F1", 232, 644, "39.92"), at("F1", 330, 644, "2.3"), across(640),
        ].concat();
        assert_eq!(found(&c), [["*Model |2; *BLEU /2; *Cost |2", "*EN-DE; *EN-FR", "*ByteNet; 23.75; 3.3", "*GNMT; 24.6; 39.92; 2.3"]]);
    }

    #[test]
    fn a_table_read_both_ways_has_row_headers_too() {
        let rows = |last: &str| [
            across(700), at("F2", 50, 688, "Wages"), at("F2", 180, 688, "$0 - 9,999"), at("F2", 260, 688, "$10,000 - 19,999"), across(684),
            at("F1", 50, 672, "$0 - 9,999"), at("F1", 180, 672, "$0"), at("F1", 260, 672, "$380"),
            at("F1", 50, 660, "$10,000 - 19,999"), at("F1", 180, 660, "380"), at("F1", 260, 660, last), across(656),
        ].concat();
        assert_eq!(found(&rows("1,380")), [["*Wages; *$0 - 9,999; *$10,000 - 19,999", "*$0 - 9,999; $0; $380", "*$10,000 - 19,999; 380; 1,380"]]);
        // words in its other cells: the first column is a cell like them
        assert_eq!(found(&rows("see page 4")), [["*Wages; *$0 - 9,999; *$10,000 - 19,999", "$0 - 9,999; $0; $380", "$10,000 - 19,999; 380; see page 4"]]);
    }

    #[test]
    fn a_grid_whose_cells_run_on_has_a_row_between_two_lines() {
        let c = [
            across(700), at("F2", 50, 688, "If you live in:"), at("F2", 220, 688, "Mail to:"), across(684),
            at("F1", 50, 672, "Alabama, Arizona, Arkansas,"), at("F1", 220, 672, "The tax office"),
            at("F1", 50, 660, "Florida, Georgia,"), at("F1", 220, 660, "Stop 6716"),
            at("F1", 50, 648, "Louisiana"), across(644),
            at("F1", 50, 632, "Alaska, California, Colorado,"), at("F1", 220, 632, "P.O. Box 9941"),
            at("F1", 50, 620, "Hawaii"), across(616),
        ].concat();
        assert_eq!(found(&c), [[
            "*If you live in:; *Mail to:",
            "Alabama, Arizona, Arkansas, Florida, Georgia, Louisiana; The tax office Stop 6716",
            "Alaska, California, Colorado, Hawaii; P.O. Box 9941",
        ]]);
    }

    #[test]
    fn bold_headers_over_the_first_line_are_the_tables() {
        let c = [
            at("F2", 50, 704, "Bed"), at("F2", 220, 704, "Crop"), across(700),
            at("F1", 50, 688, "North"), at("F1", 220, 688, "Beans"), across(684),
            at("F1", 50, 672, "South"), at("F1", 220, 672, "Peas"), across(668),
        ].concat();
        assert_eq!(found(&c), [["*Bed; *Crop", "North; Beans", "South; Peas"]]);
    }

    #[test]
    fn a_long_cell_close_to_a_short_one_is_a_cell_of_its_own() {
        // each of the long cell's lines is one piece of text that ends near the next column,
        // where the short cell's lines start
        let mut c = [across(700), at("F2", 50, 688, "If you live in:"), at("F2", 220, 688, "Mail to:"), across(684)].concat();
        for (k, t) in ["Alabama, Alaska, Arizona, Iowa,", "Colorado, Florida, Hawaii, Ohio,", "Idaho, Kansas, Louisiana, Utah,", "Minnesota, Mississippi, Texas,", "Montana, Nebraska, Nevada, or", "a foreign country or a territory"].iter().enumerate() {
            c += &at("F1", 50, 672 - 12 * k as i32, t);
        }
        for (k, t) in ["The tax office", "P.O. Box 9941", "Ogden, UT 84409"].iter().enumerate() {
            c += &at("F1", 220, 672 - 12 * k as i32, t);
        }
        c += &across(604);
        let t = found(&c);
        assert_eq!(t.len(), 1, "{t:?}");
        assert_eq!(t[0][0], "*If you live in:; *Mail to:");
        assert_eq!(t[0].len(), 2, "{t:?}");
        assert!(t[0][1].ends_with("a foreign country or a territory; The tax office P.O. Box 9941 Ogden, UT 84409"), "{t:?}");
    }

    #[test]
    fn a_title_and_the_headers_again_start_a_second_table() {
        let half = |y: i32, title: &str| [
            at("F2", 225 - title.len() as i32 * 3, y - 12, title), across(y - 16), at("F1", 50, y - 28, "Pay"), at("F1", 220, y - 28, "Tax"), across(y - 32),
            at("F1", 50, y - 44, "100"), at("F1", 220, y - 44, "10"), at("F1", 50, y - 56, "200"), at("F1", 220, y - 56, "20"), across(y - 60),
        ].concat();
        let c = across(700) + &half(700, "Single") + &half(640, "Married");
        let t = found(&c);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0][0].contains("Single") && t[1][0].contains("Married"), "{t:?}");
        assert_eq!(t[0][1..], ["*Pay; *Tax", "100; 10", "200; 20"]);
    }

    #[test]
    fn lines_around_prose_or_a_line_to_sign_are_no_table() {
        let prose = across(700) + &at("F1", 50, 688, "A paragraph between two lines drawn across the page, as a pull quote is.") + &at("F1", 50, 676, "It has a second line of words that run on in the same way.") + &across(660);
        assert_eq!(found(&prose), Vec::<Vec<String>>::new());
        let sign = across(700) + &at("F2", 50, 688, "Sign") + &at("F1", 120, 688, "Signature of") + &at("F2", 50, 676, "Here") + &at("F1", 120, 676, "U.S. person") + &at("F1", 330, 676, "Date") + &across(670);
        assert_eq!(found(&sign), Vec::<Vec<String>>::new());
    }

    fn down(x: i32, from: i32, to: i32) -> String {
        format!("{x} {from} m {x} {to} l S ")
    }

    #[test]
    fn two_grids_with_a_title_between_them_are_two_tables() {
        // a grid of two rows whose second cell has four lines beside one line set halfway down
        // them; a title with no line down its sides; a second grid
        let c = [
            across(700), at("F2", 60, 688, "Mail to"), at("F2", 260, 688, "Online"), across(684),
            at("F1", 60, 672, "Department"), at("F1", 60, 660, "Intake Center"), at("F1", 60, 648, "PO Box 4444"), at("F1", 60, 636, "Janesville"), at("F1", 260, 654, "www.example.org"), across(630),
            down(50, 630, 700), down(240, 630, 700), down(400, 630, 700),
            at("F2", 50, 612, "Common forms:"),
            across(600), at("F2", 60, 588, "If you claim"), at("F2", 160, 588, "See the form"), across(584),
            at("F1", 60, 572, "Housing"), at("F1", 160, 572, "Form 26"), across(568),
            at("F1", 60, 556, "Dependents"), at("F1", 160, 556, "Form 21"), across(552),
            down(50, 552, 600), down(150, 552, 600), down(400, 552, 600),
        ].concat();
        assert_eq!(found(&c), [
            vec!["*Mail to; *Online", "Department Intake Center PO Box 4444 Janesville; www.example.org"],
            vec!["*If you claim; *See the form", "Housing; Form 26", "Dependents; Form 21"],
        ]);
    }

    #[test]
    fn a_numbered_list_with_a_line_after_every_item_is_no_table() {
        let c = [across(700), at("F1", 56, 688, "3."), at("F1", 70, 688, "School card with a photograph"), across(684),
            at("F1", 56, 672, "4."), at("F1", 70, 672, "Voter's registration card"), across(668),
            at("F1", 56, 656, "5."), at("F1", 70, 656, "Military card or draft record"), across(652), down(50, 652, 700), down(400, 652, 700)].concat();
        assert!(found(&c).is_empty(), "{:?}", found(&c));
    }

    #[test]
    fn lists_side_by_side_in_one_frame_are_no_table() {
        // two boxes with a line down between them, each with its own lines across at its own heights
        let left = |y: i32| format!("50 {y} m 220 {y} l S ");
        let right = |y: i32| format!("220 {y} m 400 {y} l S ");
        let c = [across(700), at("F2", 60, 688, "List A"), at("F2", 230, 688, "List B"), across(684),
            at("F1", 60, 672, "Passport"), left(668), at("F1", 60, 656, "Resident card"), left(652), at("F1", 60, 640, "Foreign passport"), left(636), at("F1", 60, 624, "Work document"),
            at("F1", 230, 668, "Driver's license"), at("F1", 230, 656, "from a state"), right(650), at("F1", 230, 638, "School card"), right(632), at("F1", 230, 620, "Voter's card"), right(614), at("F1", 230, 602, "Military card"),
            across(596), down(50, 596, 700), down(220, 596, 700), down(400, 596, 700)].concat();
        assert!(found(&c).is_empty(), "{:?}", found(&c));
    }

    #[test]
    fn numbers_and_words() {
        for t in ["28.07", "$1,020", "2.5M", "6.43 (6.61\u{b1}0.16)", "855-587-9604"] {
            assert!(number(t), "{t}");
        }
        for t in ["top-1 err.", "P.O. Box 9941", "Stop 6705 S-2", "VOC 07 test", "-", ""] {
            assert!(!number(t), "{t}");
        }
    }
}
