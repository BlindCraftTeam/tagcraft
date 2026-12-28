//! Tag Text Automatically (a TagCraft addition): for PDFs that have real text but no tags
//! (typical of "Save as PDF" from a word processor without accessibility options), every
//! untagged piece of text is given a tag: lines are found from the text's positions (a column
//! at a time on two-column pages, as the Content list finds them), neighbouring lines of the
//! same size make one paragraph (P), and each line takes the Content list's suggestion: larger
//! text a heading (H1, H2, H3 by size), and page numbers, running headers and footers and text
//! set sideways in the margin an artifact. Tables become Table tags with their header cells:
//! those drawn with ruled lines (see `ruled`) and those whose text alone shows rows and columns
//! (`find_tables`), but not a form's grid. A form is read a box at a time (see `boxes`), and in a
//! box the words beside each box to tick, each label over a place of its own and each numbered row
//! are paragraphs of their own (see `come_apart`). Lines with bullets or with numbers that follow each
//! other become lists (see `lists`), and links go in Link tags with their text. Untagged text
//! that is only blank space (filler such as the lines of a form) becomes an artifact too, as do a
//! form's rules written as text (rows of dashes, the slashes in a box for a date).
//! Pictures and drawings (charts, with the words in them) are left to be tagged as figures.

use crate::content::Kind;
use crate::contentlist::{Listing, Suggest};
use crate::model::{InsertPos, PdfDoc};
use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, Stream};

/// One untagged text object on a page.
#[derive(Clone, Debug)]
struct Piece {
    op: usize,
    /// Its item on the page.
    item: usize,
    /// What the Content list suggests for the entry it is in.
    hint: Option<Suggest>,
    /// Its column: 0 across the page (or no columns), 1 left, 2 right.
    col: u16,
    bbox: [f64; 4],
    size: f64,
    blank: bool,
    /// Set in a bold font.
    bold: bool,
    /// The link over it: its place among the page's links.
    link: Option<usize>,
    text: String,
}

impl Piece {
    /// Blank filler (a long run of spaces, as forms draw their writing lines), not a word space.
    fn filler(&self) -> bool {
        self.blank && (self.bbox[2] - self.bbox[0]) > 1.5 * self.size.max(1.0)
    }
    /// The dots that lead from a word to its number ("Soup . . . . $5"), or one of them.
    fn leader(&self) -> bool {
        !self.blank && self.text.chars().all(|c| c.is_whitespace() || ".…·".contains(c))
    }
    /// Text set sideways, as in a margin stamp (as the Content list tells it).
    fn sideways(&self) -> bool {
        self.text.trim().chars().count() > 3 && (self.bbox[3] - self.bbox[1]) > 2.0 * (self.bbox[2] - self.bbox[0])
    }
}

/// A line: pieces side by side.
#[derive(Clone, Debug)]
struct Line {
    /// Its place in reading order.
    id: usize,
    /// Its column, and the form's box it is in (see `lines_of`): lines with the same one are read
    /// one after another.
    col: u16,
    /// A part of a line with wide gaps in it (a table's row): read on its own, never joined.
    cell: bool,
    /// A table's cell: its table, row and column on the page.
    table: Option<(usize, usize, usize)>,
    /// Holds the place of a table drawn with lines, until its cells take it.
    holds: Option<usize>,
    /// On a page to fill in, a part of a line that stands apart from the rest of it (the words
    /// beside a box to tick, or text set at another height), and whether a box comes before it.
    apart: Option<bool>,
    /// In a list: the list, the item, and whether it is the item's bullet or number.
    list: Option<(usize, usize, bool)>,
    pieces: Vec<Piece>,
    top: f64,
    bottom: f64,
    size: f64,
}

impl Line {
    fn new(col: u16, top: f64, bottom: f64, size: f64, pieces: Vec<Piece>) -> Line {
        Line { id: 0, col, cell: false, table: None, holds: None, apart: None, list: None, pieces, top, bottom, size }
    }
}

/// A table's shape: its rows and columns, how many rows at the top hold column headers, whether
/// its first column holds row headers, and the cells that reach over several rows or columns.
#[derive(Clone, Debug, Default)]
struct Grid {
    rows: usize,
    columns: usize,
    heads: usize,
    row_heads: bool,
    spans: std::collections::HashMap<(usize, usize), (usize, usize)>,
}

impl Grid {
    /// The cell at a row and column is part of a larger one.
    fn covered(&self, r: usize, c: usize) -> bool {
        self.spans.iter().any(|((r0, c0), (rs, cs))| (r, c) != (*r0, *c0) && r >= *r0 && r < r0 + rs && c >= *c0 && c < c0 + cs)
    }
    fn role(&self, r: usize, c: usize) -> &'static str {
        if r < self.heads || (self.row_heads && c == 0) { "TH" } else { "TD" }
    }
}

/// Whether a page is a form (it has boxes, or something to fill in), and the `Line::col` of the
/// boxes that stand beside another.
struct Form {
    form: bool,
    beside: std::collections::HashSet<u16>,
    /// The `Line::col` of the boxes that hold the heading of the column under them.
    heads: std::collections::HashSet<u16>,
    /// The boxes to tick, on a page that is filled in.
    ticks: Vec<[f64; 4]>,
}

/// More than the columns a part of a page can have.
const COLUMNS: usize = 16;

/// The boxes of a page's links.
fn link_boxes(d: &PdfDoc, page: usize) -> Vec<[f64; 4]> {
    d.doc.get_dictionary(d.pages[page]).ok().and_then(|pd| pd.get(b"Annots").ok()).map(|a| as_list(&d.doc, a)).unwrap_or_default().iter()
        .filter_map(|a| match deref(&d.doc, a) {
            Object::Dictionary(ad) if get_name(&d.doc, ad, b"Subtype").as_deref() == Some("Link") => ad.get(b"Rect").ok().and_then(|r| rect_of(&d.doc, r)),
            _ => None,
        })
        .collect()
}

fn link_at(links: &[[f64; 4]], x: f64, y: f64) -> Option<usize> {
    links.iter().position(|r| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3])
}

/// Cuts a page's untagged text where a link starts or ends and after a list item's bullet or
/// number, so each can go in a tag of its own.
fn split_marks(d: &mut PdfDoc, page: usize) {
    let links = link_boxes(d, page);
    let starts: std::collections::HashMap<usize, usize> = d.content[page].items.iter()
        .filter(|it| it.kind == Kind::Text && it.mcid.is_none() && !it.in_artifact)
        .filter_map(|it| {
            let (op, _) = it.ops?;
            let blank = it.text.len() - it.text.trim_start().len();
            let m = crate::lists::marker(it.text.trim_start()).filter(|m| !it.text[blank + m.len..].trim().is_empty());
            Some((op, m.map_or(0, |m| blank + m.len)))
        })
        .collect();
    if links.is_empty() && starts.values().all(|n| *n == 0) {
        return;
    }
    let mut cuts: std::collections::HashMap<usize, Vec<(usize, usize)>> = std::collections::HashMap::new();
    for (op, letters) in crate::content::glyphs(&d.doc, d.pages[page]) {
        let Some(label) = starts.get(&op) else { continue };
        let mut at = vec![];
        let mut read = 0;
        let mut labelled = *label == 0;
        for (k, g) in letters.iter().enumerate() {
            let after_label = !labelled && read >= *label && !g.text.trim().is_empty();
            labelled |= after_label;
            read += g.text.len();
            let link = |g: &crate::content::Glyph| link_at(&links, g.mid.0, g.mid.1);
            if k > 0 && (after_label || link(g) != link(&letters[k - 1])) {
                at.push((g.part, g.code));
            }
        }
        if !at.is_empty() {
            cuts.insert(op, at);
        }
    }
    d.split_text(page, &cuts);
}

/// The places on a page that are filled in: a form's fields and drawn blanks.
fn filled_in(list: &Listing, page: usize) -> Vec<[f64; 4]> {
    list.pages[page].iter().filter(|e| e.field.is_some() || e.blank.is_some()).map(|e| e.bbox).collect()
}

/// Untagged text pieces of a page, in reading order (top to bottom, left to right; on a page in
/// two columns, the left column before the right between anything set across both), as lines; and the
/// tables drawn with lines, their cells in place among the lines; and what is known of it as a form.
/// A form's boxes (see `boxes`) are read one after another, each as a page of its own.
fn lines_of(d: &PdfDoc, page: usize, list: &Listing) -> (Vec<Line>, Vec<Grid>, Form) {
    let pb = list.boxes[page];
    let texts: Vec<&crate::contentlist::Entry> = list.pages[page].iter().filter(|e| e.what == crate::contentlist::What::Text).collect();
    // a drawing's words are its own (it is tagged as a Figure, with alternative text)
    let drawn: std::collections::HashSet<usize> = crate::contentlist::drawings(&d.content[page], &pb).into_iter().flatten().collect();
    let ours = |i: usize, it: &crate::content::Item| it.kind == Kind::Text && it.mcid.is_none() && !it.in_artifact && it.ops.is_some() && !drawn.contains(&i);
    // a form drawn as a grid isn't a table: its fields and blanks are filled in one by one
    let blanks = filled_in(list, page);
    let ruled: Vec<crate::ruled::Table> = crate::ruled::tables(&d.content[page], ours).into_iter()
        .filter(|t| !blanks.iter().any(|b| b[0] < t.bbox[2] && t.bbox[0] < b[2] && b[1] < t.bbox[3] && t.bbox[1] < b[3]))
        .collect();
    let in_table = |b: &[f64; 4]| {
        let (x, y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        ruled.iter().position(|t| x >= t.bbox[0] - 4.0 && x <= t.bbox[2] + 4.0 && y >= t.bbox[1] && y <= t.bbox[3])
    };
    // a table counts as one box, so its cells don't pass for the page's columns
    let whole: Vec<[f64; 4]> = ruled.iter().map(|t| t.bbox).collect();
    // something to fill in: fields, or a box to tick among the blanks of a form on paper (a line
    // drawn under a formula can pass for one blank)
    let fill = list.pages[page].iter().any(|e| e.field.is_some())
        || blanks.len() >= 4 && list.pages[page].iter().any(|e| e.blank.as_ref().is_some_and(|b| b.kind == crate::forms::BlankKind::Box));
    // a form's boxes, each read on its own; a part that stands beside no other can be set in columns
    let parts = crate::boxes::boxes(&d.content[page], &whole, &drawn, fill);
    let boxes: Vec<[f64; 4]> = texts.iter().map(|e| e.bbox).filter(|b| in_table(b).is_none()).chain(whole.iter().copied()).collect();
    let columns: Vec<crate::contentlist::Columns> = parts.parts.iter().enumerate().map(|(k, p)| {
        if p.beside {
            return Default::default();
        }
        let here: Vec<[f64; 4]> = boxes.iter().filter(|b| parts.of(b) == k).copied().collect();
        let columns = crate::contentlist::columns(&here, &d.content[page].rules, &pb);
        // a form's few labels at the left and right are no columns of text
        // and neither are the dots and numbers its rows end in
        let few = |c: usize| here.iter().filter(|b| columns.of(b) == Some(c) && b[2] - b[0] > 0.2 * (pb[2] - pb[0])).count() < 6;
        if fill && (0..=columns.gutters.len()).any(few) { Default::default() } else { columns }
    }).collect();
    let links = link_boxes(d, page);
    let hints: std::collections::HashMap<usize, Suggest> = texts.iter().filter(|e| e.state.untagged()).flat_map(|e| {
        let s = list.suggest(e).0;
        e.items.iter().map(move |i| (*i, s))
    }).collect();
    // 1 and up, or 0 for what stands across them (all of it, on a page without columns)
    let col_of = |b: &[f64; 4]| columns[parts.of(b)].of(b).map_or(0, |c| c as u16 + 1);
    let mut pieces: Vec<Piece> = d.content[page]
        .items
        .iter()
        .enumerate()
        .filter(|(i, it)| ours(*i, it))
        .map(|(i, it)| Piece { link: link_at(&links, (it.bbox[0] + it.bbox[2]) / 2.0, (it.bbox[1] + it.bbox[3]) / 2.0), op: it.ops.unwrap().0, item: i, hint: hints.get(&i).copied(), col: col_of(&it.bbox), bbox: it.bbox, size: it.font_size, blank: it.text.chars().all(|c| c.is_whitespace() || c == '\u{a0}'), bold: it.bold, text: it.text.clone() })
        .collect();
    // the ruled tables' cells, each a line of its own
    let mut grids: Vec<Grid> = vec![];
    let mut cells: Vec<Vec<Line>> = vec![];
    for (t, r) in ruled.iter().enumerate() {
        let col = col_of(&r.bbox);
        let (mine, rest): (Vec<Piece>, Vec<Piece>) = pieces.into_iter().partition(|p| in_table(&p.bbox) == Some(t));
        pieces = rest;
        let mut by_item: std::collections::HashMap<usize, Piece> = mine.iter().map(|p| (p.item, p.clone())).collect();
        let mut made: Vec<Line> = vec![];
        for c in &r.cells {
            let mut own: Vec<Piece> = c.items.iter().filter_map(|i| by_item.remove(i)).collect();
            // the spaces drawn between a cell's words are the cell's too
            let (first, last) = (c.items[0], c.items[c.items.len() - 1]);
            own.extend(mine.iter().filter(|p| p.blank && p.item > first && p.item < last).filter_map(|p| by_item.remove(&p.item)));
            own.sort_by_key(|p| p.item);
            let edge = |k: usize, f: fn(f64, f64) -> f64| own.iter().map(|p| p.bbox[k]).reduce(f).unwrap_or(0.0);
            let mut l = Line::new(col, edge(3, f64::max), edge(1, f64::min), own.iter().map(|p| p.size).fold(0.0, f64::max), own);
            (l.cell, l.table) = (true, Some((t, c.row, c.column)));
            made.push(l);
        }
        // blank text left over is filler
        for mut p in by_item.into_values() {
            p.blank = true;
            made.push(Line::new(col, p.bbox[3], p.bbox[1], 0.0, vec![p]));
        }
        cells.push(made);
        grids.push(Grid { rows: r.rows, columns: r.columns, heads: r.heads, row_heads: r.row_heads, spans: r.cells.iter().filter(|c| c.rows > 1 || c.columns > 1).map(|c| ((c.row, c.column), (c.rows, c.columns))).collect() });
    }
    // what the Content list takes for an artifact (a page number, a running header or footer, a
    // stamp set sideways) is a line of its own with nothing to read, and becomes an artifact
    // (a short word beside words set sideways, taller than it is wide, is set sideways with them)
    let turned: Vec<[f64; 4]> = pieces.iter().filter(|p| p.sideways()).map(|p| p.bbox).collect();
    let with_them = |p: &Piece| {
        let b = &p.bbox;
        p.text.trim().chars().count() > 1 && b[3] - b[1] > 1.2 * (b[2] - b[0])
            && turned.iter().any(|t| (t[0] - b[0]).abs() < 3.0 && (t[2] - b[2]).abs() < 3.0 && b[1] - t[3] < p.size && t[1] - b[3] < p.size)
    };
    let (sideways, pieces): (Vec<Piece>, Vec<Piece>) = pieces.into_iter().partition(|p| p.sideways() || with_them(p) || p.hint == Some(Suggest::Artifact));
    let stamps: Vec<Line> = sideways.into_iter().map(|mut p| {
        p.blank = true;
        Line::new(u16::MAX, p.bbox[3], p.bbox[1], 0.0, vec![p])
    }).collect();
    // the boxes to tick
    let ticks: Vec<[f64; 4]> = list.pages[page].iter()
        .filter(|e| e.field.as_ref().is_some_and(|f| matches!(f.kind, crate::forms::FieldKind::Check | crate::forms::FieldKind::Radio)) || e.blank.as_ref().is_some_and(|b| b.kind == crate::forms::BlankKind::Box))
        .map(|e| e.bbox).collect();
    let holders = |part: usize| -> Vec<Line> {
        ruled.iter().enumerate().filter(|(_, r)| parts.of(&r.bbox) == part)
            .map(|(t, r)| Line { holds: Some(t), ..Line::new(col_of(&r.bbox), r.bbox[3], r.bbox[1], 0.0, vec![]) }).collect()
    };
    let mut by_part: Vec<Vec<Piece>> = vec![vec![]; parts.parts.len()];
    for p in pieces {
        by_part[parts.of(&p.bbox)].push(p);
    }
    let lines: Vec<Line> = by_part.into_iter().enumerate().flat_map(|(k, ps)| {
        let mut lines = part_lines(ps, holders(k), columns[k].gutters.len(), fill.then_some((&ticks, &blanks)));
        // a number of its own for each column of each part
        lines.iter_mut().for_each(|l| l.col += (k * COLUMNS) as u16);
        lines
    }).collect();
    let mut lines: Vec<Line> = lines.into_iter().flat_map(|l| match l.holds {
        Some(t) => std::mem::take(&mut cells[t]),
        None => vec![l],
    }).collect();
    // a form's rules written as text (dashes leading to an arrow, the slashes printed in a box for
    // a date) have nothing to read, and become artifacts
    if parts.any() || fill {
        for l in lines.iter_mut().filter(|l| l.table.is_none() && rules_only(&l.text())) {
            l.pieces.iter_mut().for_each(|p| p.blank = true);
        }
    }
    lines.extend(stamps);
    let beside = parts.parts.iter().enumerate().filter(|(_, p)| p.beside).map(|(k, _)| (k * COLUMNS) as u16).collect();
    let heads = parts.parts.iter().enumerate().filter(|(_, p)| p.heads).map(|(k, _)| (k * COLUMNS) as u16).collect();
    (lines, grids, Form { form: parts.any() || fill, beside, heads, ticks: if fill { ticks } else { vec![] } })
}

/// The lines of text in a cell, from the top, each from the left.
fn rows_of<'a>(pieces: &[&'a Piece]) -> Vec<Vec<&'a Piece>> {
    let mut v: Vec<&Piece> = pieces.to_vec();
    v.sort_by(|a, b| b.bbox[3].total_cmp(&a.bbox[3]));
    let mut rows: Vec<Vec<&Piece>> = vec![];
    for p in v {
        let h = p.bbox[3] - p.bbox[1];
        match rows.last_mut().filter(|r| {
            let (top, bottom) = r.iter().fold((f64::MIN, f64::MAX), |(t, b), q| (t.max(q.bbox[3]), b.min(q.bbox[1])));
            p.bbox[3].min(top) - p.bbox[1].max(bottom) > 0.5 * h.min(top - bottom).max(0.1)
        }) {
            Some(r) => r.push(p),
            None => rows.push(vec![p]),
        }
    }
    rows.iter_mut().for_each(|r| r.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0])));
    rows
}

/// Text that only draws a rule: two or more dashes, slashes, underscores or arrows and nothing else,
/// or one long dash alone (the dash printed between the boxes of a number).
fn rules_only(t: &str) -> bool {
    let mut signs = t.chars().filter(|c| !c.is_whitespace() && *c != '\u{a0}');
    let n = signs.clone().count();
    n >= 2 && signs.clone().all(|c| "-‐‑–—_/→►▶".contains(c)) || n == 1 && signs.all(|c| "–—".contains(c))
}

/// Where a line's words start after a gap wider than their height, and where it starts itself.
fn stretches_of(l: &Line) -> Vec<f64> {
    let ink: Vec<&Piece> = l.pieces.iter().filter(|p| !p.blank && !p.leader()).collect();
    ink.iter().take(1).map(|p| p.bbox[0]).chain(ink.windows(2).filter(|w| w[1].bbox[0] - w[0].bbox[2] > l.size.max(1.0)).map(|w| w[1].bbox[0])).collect()
}

/// Whether a box to tick stands beside a line.
fn beside(l: &Line, t: &[f64; 4]) -> bool {
    let (y, size) = ((t[1] + t[3]) / 2.0, l.size.max(1.0));
    y > l.bottom - 0.3 * size && y < l.top + 0.3 * size
}

/// A form's line in the parts that stand apart in it: the words beside each box to tick ("Yes",
/// "No"), text a gap away set at another height, which is a line of something else, and labels
/// side by side that go on in the line below (`stacked`: where they start). `ticks` are the
/// middles of the boxes beside the line, and whether the words of each start in it; `fields` the
/// places to fill in: words over one of their own ("First name", "Last name") are its label.
fn come_apart(l: Line, ticks: &[(f64, bool)], stacked: &[f64], fields: &[[f64; 4]]) -> Vec<Line> {
    let mut parts: Vec<(bool, bool, Vec<Piece>)> = vec![(false, false, vec![])];
    let mut last: Option<Piece> = None;
    let base = |p: &Piece| p.bbox[1] + 0.21 * p.size;
    // words over a place of their own to fill in, beside words over another
    let over_its_own = |p: &Piece, q: &Piece, now: &[Piece], gap: f64, size: f64| {
        let start = now.iter().find(|n| !n.blank).unwrap_or(q).bbox[0];
        // (a box to tick can stand lower, and its words closer to the next)
        let small = |f: &[f64; 4]| f[2] - f[0] < 16.0 && (f[2] - f[0] - f[3] + f[1]).abs() < 3.0;
        let under: Vec<&[f64; 4]> = fields.iter().filter(|f| f[3] < l.bottom + 4.0 && f[3] > l.bottom - if small(f) { 2.2 } else { 1.2 } * size).collect();
        under.iter().filter(|f| (f[0] - start).abs() < 5.0 && f[2] < p.bbox[0] + 5.0).any(|f| {
            under.iter().any(|g| g[0] >= f[2] - 1.0 && (g[0] - p.bbox[0]).abs() < 5.0 && gap > if small(f) && small(g) { 0.05 } else { 0.2 } * size || g[0] >= f[2] - 1.0 && g[2] > p.bbox[0] && gap > 1.2 * size)
        })
    };
    // a row's number, or a box's: "4c", "(a)", "2"
    let number = |t: &str| {
        let t = t.trim().trim_start_matches('(').trim_end_matches(')');
        (1..=3).contains(&t.chars().count()) && (t.chars().any(|c| c.is_ascii_digit()) || t.chars().count() == 1) && t.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    };
    for (k, p) in l.pieces.iter().cloned().enumerate() {
        if !p.blank {
            let tick = ticks.iter().find(|(x, _)| *x < p.bbox[0] + 1.0 && last.as_ref().is_none_or(|q| *x > q.bbox[2] - 1.0)).map(|t| t.1);
            if let Some(q) = &last {
                let size = p.size.min(q.size).max(1.0);
                let gap = p.bbox[0] - q.bbox[2];
                let dots = p.leader() || q.leader();
                let now = &mut parts.last_mut().unwrap().2;
                let only_number = number(&now.iter().map(|n| n.text.as_str()).collect::<String>());
                // a row's number again at its end, after the box ("check here [ ] 35a"), or before
                // the place for its amount ("3f $")
                let rest: String = l.pieces[k..].iter().flat_map(|n| n.text.chars()).filter(|c| !c.is_whitespace()).collect();
                let ends = number(&rest) || rest.strip_suffix('$').is_some_and(|r| r.chars().any(|c| c.is_ascii_digit()) && number(r));
                // the number before a box ("1 [ ] Line 3a") is its own
                let k = now.iter().rposition(|n| !n.blank).unwrap_or(0);
                let before = now[..k].iter().rev().find(|n| !n.blank);
                let own = number(&now[k].text) && before.is_none_or(|b| now[k].bbox[0] - b.bbox[2] > 0.6 * size);
                if let Some(first) = tick.filter(|_| !ends || own && !only_number) {
                    if only_number {
                        parts.last_mut().unwrap().0 = true;
                    } else {
                        let moved = if own { now.split_off(k) } else { vec![] };
                        parts.push((first, true, moved));
                    }
                } else if only_number || dots || ends {
                } else if gap > 3.5 * size || over_its_own(&p, q, now, gap, size) {
                    parts.push((false, true, vec![]));
                } else if (p.size - q.size).abs() > 0.8 && gap > 0.8 * size {
                    parts.push((false, false, vec![]));
                } else if (base(&p) - base(q)).abs() > 1.5 && gap > if q.size - p.size > 2.0 { 0.3 } else { 1.0 } * size {
                    parts.push((false, false, vec![]));
                } else if gap > 1.2 * size && (!ticks.is_empty() || stacked.iter().any(|x| (x - p.bbox[0]).abs() < 0.01)) {
                    parts.push((false, true, vec![]));
                }
            } else if tick == Some(true) {
                parts[0].0 = true;
            }
            last = Some(p.clone());
        }
        parts.last_mut().unwrap().2.push(p);
    }
    // the number before the last box, with nothing after the box ("2 [ ] QCD  3 [ ] ____"), is its own too
    if let Some(q) = last.as_ref().filter(|q| number(&q.text) && ticks.iter().any(|(x, _)| *x > q.bbox[2] - 1.0)) {
        let several = parts.len() > 1;
        let now = &mut parts.last_mut().unwrap().2;
        let k = now.iter().rposition(|n| !n.blank).unwrap_or(0);
        let before = now[..k].iter().rev().find(|n| !n.blank);
        if before.is_some_and(|b| !number(&b.text) && q.bbox[0] - b.bbox[2] > 0.6 * q.size.max(1.0)) && several {
            let moved = now.split_off(k);
            parts.push((true, true, moved));
        }
    }
    // the first part is at the height of the others, unless one of those has a height of its own
    parts[0].1 = parts.iter().skip(1).all(|p| p.1);
    if parts.len() == 1 {
        return vec![Line { apart: parts[0].0.then_some(true), ..l }];
    }
    parts.into_iter().filter(|(_, _, ps)| !ps.is_empty()).map(|(tick, level, ps)| {
        let ink = |k: usize, f: fn(f64, f64) -> f64, or: f64| ps.iter().filter(|p| !p.blank).map(|p| p.bbox[k]).reduce(f).unwrap_or(or);
        // parts at one height keep the line's, and so their order
        let top = if level { l.top } else { ink(3, f64::max, l.top) };
        let size = ps.iter().filter(|p| !p.blank).map(|p| p.size).fold(0.0, f64::max);
        Line { apart: Some(tick), ..Line::new(l.col, top, ink(1, f64::min, l.bottom), size, ps) }
    }).collect()
}

/// The lines of a part of a page (a form's box, or all of the page), in reading order: `tables`
/// hold the places of the tables drawn with lines in it, and `fill` are the boxes to tick and all the
/// places to fill in, on a page that has them.
fn part_lines(mut pieces: Vec<Piece>, tables: Vec<Line>, gutters: usize, fill: Option<(&Vec<[f64; 4]>, &Vec<[f64; 4]>)>) -> Vec<Line> {
    pieces.sort_by(|a, b| b.bbox[3].partial_cmp(&a.bbox[3]).unwrap_or(std::cmp::Ordering::Equal));
    // a piece at the height of one set across the columns is in that line
    let across: Vec<[f64; 4]> = pieces.iter().filter(|p| p.col == 0).map(|p| p.bbox).collect();
    for p in pieces.iter_mut().filter(|p| p.col != 0) {
        let h = p.bbox[3] - p.bbox[1];
        if across.iter().any(|b| p.bbox[3].min(b[3]) - p.bbox[1].max(b[1]) > 0.5 * h.min(b[3] - b[1]).max(0.1)) {
            p.col = 0;
        }
    }
    let mut lines: Vec<Line> = vec![];
    // what stands between two braces ("Enter: { ... }") is read after the line it belongs to
    let choices: Vec<[f64; 4]> = if fill.is_none() { vec![] } else {
        pieces.iter().filter(|p| p.text.trim() == "{").filter_map(|a| {
            let b = pieces.iter().filter(|b| b.text.trim() == "}" && b.bbox[0] > a.bbox[2] && (b.bbox[1] - a.bbox[1]).abs() < 4.0).min_by(|x, y| x.bbox[0].total_cmp(&y.bbox[0]))?;
            // (the sign's box reaches over the rows above and below it)
            let h = a.bbox[3] - a.bbox[1];
            Some([a.bbox[2] - 1.0, a.bbox[1] + 0.05 * h, b.bbox[0] + 1.0, a.bbox[3] - 0.12 * h])
        }).collect()
    };
    let level = |c: &[f64; 4], b: &[f64; 4]| (b[1] + b[3]) / 2.0 > c[1] && (b[1] + b[3]) / 2.0 < c[3];
    let choice = |b: &[f64; 4]| choices.iter().position(|c| level(c, b) && b[0] >= c[0] && b[2] <= c[2]);
    // a brace beside several lines of a form only ties them together
    let brace = |p: &Piece| fill.is_some() && matches!(p.text.trim(), "{" | "}");
    for mut p in pieces {
        if brace(&p) {
            p.blank = true;
            lines.push(Line::new(p.col, p.bbox[3], p.bbox[1], 0.0, vec![p]));
            continue;
        }
        // large text beside two lines of small text doesn't make them one
        let over = |l: &Line| fill.is_some() && !p.blank && l.pieces.iter().any(|q| !q.blank && q.bbox[2].min(p.bbox[2]) - q.bbox[0].max(p.bbox[0]) > 3.0);
        // the same line: the pieces overlap by at least half the smaller height
        let h = p.bbox[3] - p.bbox[1];
        let found = lines.iter_mut().find(|l| {
            l.col == p.col && !l.pieces.iter().any(brace) && !over(l) && choice(&l.pieces[0].bbox) == choice(&p.bbox) && {
            let overlap = p.bbox[3].min(l.top) - p.bbox[1].max(l.bottom);
            overlap > 0.5 * h.min(l.top - l.bottom).max(0.1)
            }
        });
        match found {
            Some(l) => {
                l.top = l.top.max(p.bbox[3]);
                l.bottom = l.bottom.min(p.bbox[1]);
                if !p.blank {
                    l.size = l.size.max(p.size);
                }
                l.pieces.push(p);
            }
            None => {
                let size = if p.blank { 0.0 } else { p.size };
                lines.push(Line::new(p.col, p.bbox[3], p.bbox[1], size, vec![p]));
            }
        }
    }
    for l in lines.iter_mut() {
        l.pieces.sort_by(|a, b| a.bbox[0].partial_cmp(&b.bbox[0]).unwrap_or(std::cmp::Ordering::Equal));
    }
    for l in lines.iter_mut().filter(|l| l.pieces.iter().any(|p| !p.blank)) {
        let b = [l.pieces[0].bbox[0], l.bottom, l.pieces[0].bbox[2], l.top];
        if let (None, Some(c)) = (choice(&l.pieces[0].bbox), choices.iter().find(|c| level(c, &b))) {
            l.top = l.top.max(c[3] + 0.5);
        }
    }
    // a table's row is split into its cells, so each is read on its own: before a stretch of
    // text that comes after a gap wider than a letter's height and lines up (at its left, its
    // right or its middle: numbers are often set flush right) with such a stretch in the lines
    // around it, three lines in a row at least (a table's column runs down its rows; words
    // spread out in a line line up with the next only now and then); and only a row with two
    // such columns or more, or whose parts are all short (three words or fewer), as prose with
    // a gap that happens to line up has long parts
    let stretches: Vec<Vec<(f64, f64)>> = lines.iter().map(|l| {
        let mut v: Vec<(f64, f64)> = vec![];
        let mut cur: Option<(f64, f64)> = None;
        let mut after_gap = false;
        for p in l.pieces.iter().filter(|p| !p.blank && !p.leader()) {
            match cur {
                Some((a, e)) if p.bbox[0] - e > l.size.max(1.0) => {
                    if after_gap {
                        v.push((a, e));
                    }
                    cur = Some((p.bbox[0], p.bbox[2]));
                    after_gap = true;
                }
                Some((a, e)) => cur = Some((a, e.max(p.bbox[2]))),
                None => cur = Some((p.bbox[0], p.bbox[2])),
            }
        }
        if let (Some(c), true) = (cur, after_gap) {
            v.push(c);
        }
        v
    }).collect();
    let mut split: Vec<Line> = Vec::with_capacity(lines.len());
    for (k, l) in lines.iter().enumerate() {
        // the lines above and below it, nearest first, each within three letters' height of
        // the one before
        let step = 3.0 * l.size.max(1.0);
        let run = |up: bool| -> Vec<usize> {
            let mut out = vec![];
            let mut at = l.top;
            loop {
                let next = (0..lines.len()).filter(|o| *o != k && !out.contains(o) && lines[*o].col == l.col && if up { lines[*o].top > at } else { lines[*o].top < at })
                    .min_by(|a, b| (lines[*a].top - at).abs().total_cmp(&(lines[*b].top - at).abs()));
                match next {
                    Some(o) if (lines[o].top - at).abs() < step => {
                        out.push(o);
                        at = lines[o].top;
                    }
                    _ => break,
                }
            }
            out
        };
        let (above, below) = (run(true), run(false));
        let lines_up = |a: &(f64, f64), b: &(f64, f64)| (a.0 - b.0).abs() < 2.0 || (a.1 - b.1).abs() < 2.0 || ((a.0 + a.1) - (b.0 + b.1)).abs() < 4.0;
        let has = |o: usize, s: &(f64, f64)| stretches[o].iter().any(|t| lines_up(s, t));
        let rows = |side: &[usize], s: &(f64, f64)| side.iter().take_while(|o| has(**o, s)).count();
        let cuts: Vec<f64> = stretches[k].iter().filter(|s| 1 + rows(&above, s) + rows(&below, s) >= 3).map(|s| s.0).collect();
        let mut parts: Vec<Vec<Piece>> = vec![vec![]];
        for p in l.pieces.iter().cloned() {
            if !p.blank && cuts.iter().any(|x| (p.bbox[0] - x).abs() < 0.01) && !parts.last().unwrap().is_empty() {
                parts.push(vec![]);
            }
            parts.last_mut().unwrap().push(p);
        }
        let words = |ps: &Vec<Piece>| ps.iter().map(|p| p.text.split_whitespace().count()).sum::<usize>();
        if parts.len() == 2 && parts.iter().any(|ps| words(ps) > 3) {
            parts = vec![parts.concat()];
        }
        let cell = parts.len() > 1;
        for ps in parts {
            // each part has a size of its own: a heading can stand beside small text
            let size = ps.iter().filter(|p| !p.blank).map(|p| p.size).fold(0.0, f64::max);
            split.push(Line { cell, ..Line::new(l.col, l.top, l.bottom, size, ps) });
        }
    }
    let mut lines = match fill {
        Some((ticks, fields)) => {
            // each box to tick, and the line its words start in: the first it stands beside
            let starts: Vec<Option<usize>> = ticks.iter().map(|t| {
                split.iter().enumerate().filter(|(_, l)| beside(l, t) && l.pieces.iter().any(|p| !p.blank && p.bbox[0] > (t[0] + t[2]) / 2.0 && p.bbox[0] - t[2] < 2.0 * l.size))
                    .max_by(|a, b| a.1.top.total_cmp(&b.1.top)).map(|(k, _)| k)
            }).collect();
            // labels of two lines side by side ("Designee's / name", "Phone / no.")
            let runs: Vec<Vec<f64>> = split.iter().map(stretches_of).collect();
            let stacked: Vec<Vec<f64>> = split.iter().enumerate().map(|(k, l)| {
                let pairs = |o: usize| runs[k].iter().filter(|x| runs[o].iter().any(|y| (*x - y).abs() < 1.5)).copied().collect::<Vec<f64>>();
                (0..split.len()).filter(|o| *o != k && split[*o].col == l.col && (split[*o].bottom - l.bottom).abs() < 1.35 * l.size && (split[*o].size - l.size).abs() < 0.6)
                    .map(pairs).filter(|v| v.len() >= 2).flatten().collect()
            }).collect();
            split.into_iter().enumerate().flat_map(|(k, l)| {
                if l.cell {
                    return vec![l];
                }
                let here: Vec<(f64, bool)> = ticks.iter().zip(&starts).filter(|(t, _)| beside(&l, t)).map(|(t, s)| ((t[0] + t[2]) / 2.0, *s == Some(k))).collect();
                come_apart(l, &here, &stacked[k], fields)
            }).collect()
        }
        None => split,
    };
    lines.extend(tables);
    lines.sort_by(|a, b| b.top.partial_cmp(&a.top).unwrap_or(std::cmp::Ordering::Equal));
    if gutters > 0 {
        // bands between lines set across the columns: each column from the left, then the line
        // across
        let mut out: Vec<Line> = Vec::with_capacity(lines.len());
        let mut rest = lines;
        loop {
            let wide = rest.iter().position(|l| l.col == 0);
            let floor = wide.map(|w| rest[w].top).unwrap_or(f64::MIN);
            for side in 1..=gutters as u16 + 1 {
                let (band, keep): (Vec<Line>, Vec<Line>) = rest.into_iter().partition(|l| l.col == side && l.top > floor);
                out.extend(band);
                rest = keep;
            }
            match rest.iter().position(|l| l.col == 0) {
                Some(w) => out.push(rest.remove(w)),
                None => {
                    out.extend(rest);
                    break;
                }
            }
        }
        lines = out;
    }
    lines
}

/// Gives new headings levels that follow one another: the first is H1, and a smaller heading is
/// one level below the larger one it comes after, however many sizes lie between them, so no
/// level is skipped. Headings that were there before keep theirs.
fn heading_levels(d: &mut PdfDoc, new: &[lopdf::ObjectId]) {
    // the headings a place is under: the level its size gives each, and the level it has
    let mut over: Vec<(u8, u8)> = vec![];
    let mut change = vec![];
    for id in &d.tree.order {
        let Some(size) = d.tree.nodes[id].role().strip_prefix('H').and_then(|n| n.parse::<u8>().ok()) else { continue };
        while over.last().is_some_and(|o| o.0 >= size) {
            over.pop();
        }
        let level = if new.contains(id) { over.last().map_or(1, |o| o.1 + 1).min(6) } else { size };
        over.push((size, level));
        if level != size {
            change.push((*id, level));
        }
    }
    for (id, level) in change {
        if let Ok(e) = d.doc.get_dictionary_mut(id) {
            e.set("S", Object::Name(format!("H{level}").into_bytes()));
        }
    }
    d.refresh_tree();
}

/// The operators that only move or style text inside a text object: a run of text-showing
/// operators split by these can share one marked-content sequence.
fn positioning(o: &Operation) -> bool {
    matches!(o.operator.as_str(), "Td" | "TD" | "Tm" | "T*" | "Tf" | "Tc" | "Tw" | "Tz" | "TL" | "Ts" | "Tr" | "g" | "G" | "rg" | "RG" | "k" | "K" | "cs" | "CS" | "sc" | "SC" | "scn" | "SCN" | "gs")
}

impl Line {
    fn text(&self) -> String {
        self.pieces.iter().map(|p| p.text.as_str()).collect::<String>()
    }
    /// A form's field line ("Name: ____") or a label ending in a colon: never a heading.
    fn form_field(&self) -> bool {
        let t = self.text();
        let t = t.trim();
        t.contains("__") || t.ends_with(':') || self.pieces.iter().any(|p| p.filler())
    }
    /// A numbered row of a form ("1a   Total amount from ...", "b   Enter ..."): its number, then a gap wider than
    /// between words.
    fn numbered_row(&self) -> bool {
        let ink: Vec<&Piece> = self.pieces.iter().filter(|p| !p.blank).collect();
        let mut read = String::new();
        ink.windows(2).any(|w| {
            read.extend(w[0].text.chars().filter(|c| !c.is_whitespace()));
            let letters = read.trim_start_matches(|c: char| c.is_ascii_digit());
            let digits = read.len() - letters.len();
            let number = (1..=2).contains(&digits) && letters.is_empty() || digits <= 2 && letters.len() == 1 && letters.starts_with(|c: char| c.is_ascii_lowercase());
            number
                && w[1].bbox[0] - w[0].bbox[2] > 0.6 * self.size.max(1.0)
        })
    }
    /// Ends the sentence the line above began, though it is a label itself ("enter the name of /
    /// the person here:").
    fn ends(&self, above: &Line) -> bool {
        let (t, a) = (self.text(), above.text());
        let wide = above.pieces.iter().map(|p| p.bbox[2]).fold(f64::MIN, f64::max) - above.pieces.iter().map(|p| p.bbox[0]).fold(f64::MAX, f64::min);
        !t.contains("__") && !a.trim_end().ends_with(['.', ':', '?', '!']) && (t.trim_start().starts_with(|c: char| c.is_lowercase() || c == '(') || wide > 200.0)
    }
    /// A field line of a form (underscores or a label ending in a colon): a paragraph of its own.
    fn field_line(&self) -> bool {
        let t = self.text();
        let t = t.trim();
        t.contains("__") || t.ends_with(':')
    }
}

/// The operators a text-showing operator belongs to: its text object (BT..ET), and the q, cm
/// and Q around it when the text object is drawn on its own inside them (as macOS and many
/// other programs write every word), so neighbouring words can share one marked-content
/// sequence. Falls back to the operator itself.
fn span(ops: &[Operation], op: usize) -> (usize, usize) {
    let is = |i: usize, name: &str| ops.get(i).map(|o| o.operator == name).unwrap_or(false);
    let Some(bt) = (0..=op).rev().find(|i| is(*i, "BT") || is(*i, "ET")).filter(|i| is(*i, "BT")) else { return (op, op) };
    let Some(et) = (op..ops.len()).find(|i| is(*i, "ET") || is(*i, "BT")).filter(|i| is(*i, "ET")) else { return (op, op) };
    // q (cm | gs | colour)* BT ... ET Q
    let mut s0 = bt;
    while s0 > 0 && matches!(ops[s0 - 1].operator.as_str(), "cm" | "gs" | "cs" | "sc" | "scn" | "g" | "rg" | "k" | "CS" | "SC" | "SCN" | "G" | "RG" | "K") {
        s0 -= 1;
    }
    if s0 > 0 && is(s0 - 1, "q") && is(et + 1, "Q") {
        (s0 - 1, et + 1)
    } else {
        (bt, et)
    }
}

/// A page's tables without ruled lines, among its lines in reading order: a run of a table's rows (lines split
/// into cells), with the line just above as its header row when it sits close, is short and
/// spreads across two columns or more, laid out again as cells. The columns are the stretches
/// the rows' text covers, split where a gap wider than the text's height runs down through
/// every row (as the Content list's T finds them, so right-aligned numbers fall in their
/// column). A run is a table only when it surely is one: three rows split into cells or more,
/// two columns or more, every cell short (six words, 40 characters at most), no more than a
/// third of the cells empty, and fewer than a quarter of them starting with a little word
/// ("and", "the", "of"): prose whose gaps happen to line up has long parts, holes and little
/// words. Its first row is column headers unless it holds numbers and isn't bold. A run that is
/// no table has each line's parts put back together, to be read as prose. Returns the lines
/// (each cell a line of its own, `table` set); the tables are added to `tables`.
fn find_tables(d: &PdfDoc, page: usize, ticks: &[[f64; 4]], taken: &[[f64; 4]], lines: Vec<Line>, tables: &mut Vec<Grid>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    let n = lines.len();
    let mut k = 0;
    let lines: Vec<Option<Line>> = lines.into_iter().map(Some).collect();
    let mut lines = lines;
    while k < n {
        let is_cell = |l: &Option<Line>| l.as_ref().is_some_and(|l| l.cell && l.table.is_none());
        if !is_cell(&lines[k]) {
            if let Some(l) = lines[k].take() {
                out.push(l);
            }
            k += 1;
            continue;
        }
        let mut end = k;
        while end + 1 < n && is_cell(&lines[end + 1]) && lines[end + 1].as_ref().unwrap().col == lines[k].as_ref().unwrap().col {
            end += 1;
        }
        // rows: the parts of one line share its top
        let run: Vec<&Line> = (k..=end).map(|j| lines[j].as_ref().unwrap()).collect();
        let mut rows: Vec<Vec<&Line>> = vec![];
        for l in &run {
            match rows.last_mut() {
                Some(r) if (r[0].top - l.top).abs() < 0.5 => r.push(l),
                _ => rows.push(vec![l]),
            }
        }
        // the line just above as a header row: close, short and not a heading
        let size = run[0].size.max(1.0);
        let head_line: Option<&Line> = out.last().filter(|h| {
            h.col == run[0].col && !h.cell && h.table.is_none() && (h.bottom - rows[0][0].top) < 2.5 * size && (h.bottom - rows[0][0].top) > -0.5 * size
                && h.text().split_whitespace().count() <= 12 && h.pieces.iter().all(|p| !matches!(p.hint, Some(Suggest::Role(r)) if r.starts_with('H')))
        });
        // with that line as the header row if it makes one, else without it
        let t = tables.len();
        let found = head_line
            .and_then(|h| table_cells(d, page, taken, Some(h), &rows, size, t).map(|f| (f, true)))
            .or_else(|| table_cells(d, page, taken, None, &rows, size, t).map(|f| (f, false)))
            .map(|((made, nr, nc, header), had_head)| (made, nr, nc, header, had_head));
        match found {
            Some((made, nr, nc, header, had_head)) => {
                if had_head {
                    out.pop();
                }
                out.extend(made);
                tables.push(Grid { rows: nr, columns: nc, heads: header as usize, ..Default::default() });
                for j in k..=end {
                    lines[j] = None;
                }
            }
            // no table: the parts of each line go back together, to be read as prose
            None => {
                let mut whole: Vec<Line> = vec![];
                for j in k..=end {
                    let Some(l) = lines[j].take() else { continue };
                    match whole.last_mut() {
                        Some(w) if (w.top - l.top).abs() < 0.5 => {
                            w.pieces.extend(l.pieces);
                            w.pieces.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
                        }
                        _ => whole.push(Line { cell: false, ..l }),
                    }
                }
                // (choices in a row stay apart, each beside its box)
                out.extend(whole.into_iter().flat_map(|l| {
                    let here: Vec<(f64, bool)> = ticks.iter().filter(|t| beside(&l, t)).map(|t| ((t[0] + t[2]) / 2.0, true)).collect();
                    if here.is_empty() { vec![l] } else { come_apart(l, &here, &[], &[]) }
                }));
            }
        }
        k = end + 1;
    }
    out
}

/// A page's lists, among its lines in reading order (see `lists::find`): each item's bullet or
/// number becomes a line of its own, and `list` says which list and item a line is in. On a form an
/// asterisk marks what has to be filled in, and is no bullet. `body` is the page's body text size.
fn find_lists(d: &PdfDoc, page: usize, form: bool, body: f64, lines: Vec<Line>, carried: &[crate::lists::Marker], next: Option<&crate::lists::Marker>) -> (Vec<Line>, Vec<crate::lists::List>, Vec<crate::lists::Marker>) {
    let ink = |l: &Line| l.pieces.iter().filter(|p| !p.blank).cloned().collect::<Vec<Piece>>();
    let (mut lines, blank): (Vec<Line>, Vec<Line>) = lines.into_iter().partition(|l| l.pieces.iter().any(|p| !p.blank));
    let seen: Vec<crate::lists::Line> = lines.iter().map(|l| {
        let ps = ink(l);
        let text = l.text();
        let text = text.trim();
        // the marker is a piece of its own: `split_marks` cut the text after it
        let label = ps.get(1).and_then(|body| {
            let t = ps[0].text.trim();
            crate::lists::marker(t).filter(|m| m.len == t.len() && !(form && t == "*")).map(|m| (m, ps[0].bbox[2], body.bbox[0]))
        });
        // (the line itself is large: a suggestion is for all of an entry, a brace beside it too)
        let heading = l.size >= body * 1.15 && ps.iter().any(|p| matches!(p.hint, Some(Suggest::Role(r)) if r.starts_with('H')));
        // a table of contents' lines ("1. Scope ..... 3") are its own kind of list
        let contents = !form && text.contains("....") || !form && text.contains(". . .");
        crate::lists::Line {
            column: l.col,
            top: l.top,
            bottom: l.bottom,
            x0: ps[0].bbox[0],
            x1: ps[ps.len() - 1].bbox[2],
            never: l.cell || heading || contents || text.contains("__") || (label.is_none() && l.pieces.iter().any(|p| p.filler())),
            label,
            bold: ps.iter().all(|p| d.content[page].items[p.item].bold),
            lower_start: text.starts_with(char::is_lowercase),
            starred: text.split_whitespace().skip(1).any(|w| w.starts_with('*')),
            ends_sentence: text.ends_with(['.', ':', ';', '?', '!']),
        }
    }).collect();
    let (lists, of) = crate::lists::find(&seen, carried, next);
    // the lists the page ends in, for the next page to go on with
    let mut last = vec![];
    let mut at = of.last().copied().flatten();
    while let Some((t, i)) = at {
        if let Some((m, ..)) = lists[t].items.get(i).and_then(|k| seen[*k].label.clone()) {
            last.insert(0, m);
        }
        at = lists[t].inside;
    }
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    for (k, mut l) in lines.drain(..).enumerate() {
        let Some((t, i)) = of[k] else {
            out.push(l);
            continue;
        };
        if lists[t].items[i] == k {
            let first = l.pieces.iter().position(|p| !p.blank).unwrap_or(0);
            let body = l.pieces.split_off(first + 1);
            let label = Line { list: Some((t, i, true)), ..Line::new(l.col, l.top, l.bottom, l.size, std::mem::take(&mut l.pieces)) };
            out.push(label);
            l.pieces = body;
        }
        l.list = Some((t, i, false));
        out.push(l);
    }
    out.extend(blank);
    for (i, l) in out.iter_mut().enumerate() {
        l.id = i;
    }
    (out, lists, last)
}

/// A run of table rows (and maybe a header line above) laid out as cells, when it surely is a
/// table (see `find_tables`): the cells as lines, the rows, the columns and whether the first
/// row is column headers. `t` is the table's number on the page.
fn table_cells(d: &PdfDoc, page: usize, taken: &[[f64; 4]], head: Option<&Line>, rows: &[Vec<&Line>], size: f64, t: usize) -> Option<(Vec<Line>, usize, usize, bool)> {
    // a form's lines aren't a table's rows: its fields and blanks are filled in one by one
    let edge = |k: usize, f: fn(f64, f64) -> f64| rows.iter().flatten().flat_map(|l| &l.pieces).map(|p| p.bbox[k]).reduce(f).unwrap_or(0.0);
    let area = [edge(0, f64::min), edge(1, f64::min), edge(2, f64::max), edge(3, f64::max)];
    if taken.iter().any(|b| b[0] < area[2] && area[0] < b[2] && b[1] < area[3] && area[1] < b[3]) {
        return None;
    }
    let mut grid_rows: Vec<Vec<&Piece>> = vec![];
    if let Some(h) = head {
        grid_rows.push(h.pieces.iter().filter(|p| !p.blank).collect());
    }
    for r in rows {
        grid_rows.push(r.iter().flat_map(|l| l.pieces.iter().filter(|p| !p.blank)).collect());
    }
    // columns: what the rows cover, joined where less than the text's height apart
    let mut spans: Vec<(f64, f64)> = grid_rows.iter().flatten().filter(|p| !p.leader()).map(|p| (p.bbox[0], p.bbox[2])).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cols: Vec<(f64, f64)> = vec![];
    for (x0, x1) in spans {
        match cols.last_mut() {
            Some(c) if x0 - c.1 < size => c.1 = c.1.max(x1),
            _ => cols.push((x0, x1)),
        }
    }
    let col_of = |p: &Piece| {
        let cx = (p.bbox[0] + p.bbox[2]) / 2.0;
        if p.leader() {
            return cols.iter().rposition(|c| c.0 <= cx).unwrap_or(0);
        }
        cols.iter().position(|c| cx >= c.0 - 0.5 && cx <= c.1 + 0.5).unwrap_or(cols.len().saturating_sub(1))
    };
    let cells: Vec<Vec<Vec<&Piece>>> = grid_rows
        .iter()
        .map(|r| {
            let mut v: Vec<Vec<&Piece>> = vec![vec![]; cols.len()];
            for p in r {
                v[col_of(p)].push(*p);
            }
            v
        })
        .collect();
    let text = |c: &Vec<&Piece>| c.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    let short = cells.iter().flatten().all(|c| text(c).split_whitespace().count() <= 6 && text(c).chars().count() <= 40);
    let holes = cells.iter().flatten().filter(|c| c.is_empty()).count();
    let total = cells.len() * cols.len();
    // the header line counts only as a row of cells itself: across two columns or more
    let head_ok = head.is_none() || cells[0].iter().filter(|c| !c.is_empty()).count() >= 2;
    // prose cut up by gaps that happen to line up: its parts start with little words ("and",
    // "the", "of"), as a table's cells hardly ever do
    const LITTLE: [&str; 24] = ["the", "of", "and", "to", "a", "in", "is", "are", "by", "for", "with", "from", "that", "as", "on", "at", "it", "be", "or", "an", "which", "this", "its", "was"];
    let filled: Vec<String> = cells.iter().flatten().filter(|c| !c.is_empty()).map(text).collect();
    let prose = filled.iter().filter(|t| t.split_whitespace().next().is_some_and(|w| LITTLE.contains(&w))).count();
    if !(rows.len() >= 3 && head_ok && cols.len() >= 2 && short && holes * 3 <= total && prose * 4 < filled.len()) {
        return None;
    }
    let numbers = |r: &Vec<Vec<&Piece>>| r.iter().any(|c| crate::ruled::number(&text(c)));
    let bold = |r: &Vec<Vec<&Piece>>| r.iter().flatten().all(|p| d.content[page].items.get(p.item).is_some_and(|it| it.bold));
    // a table's first row is nearly always its headers: unless it holds numbers itself (and
    // isn't bold), as a table whose headers run down its first column does
    let header = bold(&cells[0]) || !numbers(&cells[0]);
    let row_lines: Vec<(f64, f64, f64, u16)> = head.iter().map(|h| (h.top, h.bottom, h.size, h.col)).chain(rows.iter().map(|r| (r[0].top, r[0].bottom, r[0].size, r[0].col))).collect();
    let mut made: Vec<Line> = vec![];
    for (ri, r) in cells.iter().enumerate() {
        for (ci, c) in r.iter().enumerate() {
            if c.is_empty() {
                continue;
            }
            let (top, bottom, size, col) = row_lines[ri];
            made.push(Line { cell: true, table: Some((t, ri, ci)), ..Line::new(col, top, bottom, size, c.iter().map(|p| (*p).clone()).collect()) });
        }
    }
    Some((made, cells.len(), cols.len(), header))
}

/// Tags every untagged text of every page. Returns the message for the status bar.
pub fn tag_text(d: &mut PdfDoc) -> String {
    // spaces that a font maps to several blank characters (macOS writes a space as tab, line
    // break, space and no-break space) become one plain space, so screen readers read them as
    // a space
    let mut fixed_fonts = 0;
    for f in crate::extra::fonts_and_codes(d) {
        let edits: Vec<(u32, String)> = f
            .codes
            .iter()
            .filter(|(_, t, _)| t.as_deref().map(|t| t.chars().count() > 1 && t.chars().all(|c| c.is_whitespace() || c == '\u{a0}')).unwrap_or(false))
            .map(|(c, _, _)| (*c, " ".to_string()))
            .collect();
        if !edits.is_empty() {
            crate::extra::set_unicode(d, f.id, &edits);
            fixed_fonts += 1;
        }
    }
    if fixed_fonts > 0 {
        d.refresh_content();
    }
    let mut msg = tag_text_inner(d);
    if fixed_fonts > 0 {
        msg.push_str(&format!(" Spaces in {fixed_fonts} fonts were mapped to several blank characters; they now read as one space."));
    }
    msg
}

fn tag_text_inner(d: &mut PdfDoc) -> String {
    let mut tags = 0;
    let mut heads: Vec<lopdf::ObjectId> = vec![];
    let mut blanks = 0;
    let mut pages_done = 0;
    crate::tools::unmark_lost_text(d);
    // text one operator draws across a wide gap (a table's columns, as LaTeX writes them) is
    // cut there first, so each side is a piece of its own; what the pages show doesn't change
    let fields = crate::forms::fields(d);
    for page in 0..d.pages.len() {
        let untagged: std::collections::HashSet<usize> = d.content[page].items.iter().enumerate().filter(|(_, it)| it.mcid.is_none() && !it.in_artifact).map(|(i, _)| i).collect();
        // (on a form at smaller gaps, where a box to tick can stand: "ARMY [ ] NAVY")
        let has_fields = fields.get(page).is_some_and(|f| !f.is_empty());
        d.split_wide_text(page, Some(&untagged), if has_fields { 500.0 } else { 1000.0 });
        // in a table drawn with lines, where columns can stand closer, at smaller gaps too (a
        // space between words is under 0.4)
        let free = |it: &crate::content::Item| it.kind == Kind::Text && it.mcid.is_none() && !it.in_artifact && it.ops.is_some();
        let in_tables: std::collections::HashSet<usize> = crate::ruled::tables(&d.content[page], |_, it| free(it)).into_iter().flat_map(|t| t.cells).flat_map(|c| c.items).collect();
        if !in_tables.is_empty() {
            d.split_wide_text(page, Some(&in_tables), 500.0);
        }
        split_marks(d, page);
    }
    let list = Listing::new(d, false);
    let taken: Vec<Vec<[f64; 4]>> = (0..d.pages.len()).map(|p| filled_in(&list, p)).collect();
    let all: Vec<(Vec<Line>, Vec<Grid>, Form)> = (0..d.pages.len()).map(|p| lines_of(d, p, &list)).collect();
    if all.iter().flat_map(|(l, ..)| l).all(|l| l.pieces.iter().all(|p| p.blank)) {
        return "There is no untagged text to tag.".into();
    }
    // the container for the new tags: the document's top tag, made when there is none
    let container = match d.tree.roots.first().copied() {
        Some(r) => r,
        None => {
            let id = d.insert_inner(None, InsertPos::Inside, "Document");
            d.refresh_tree();
            id
        }
    };
    let mut placed: Option<((Option<lopdf::ObjectId>, InsertPos), lopdf::ObjectId)> = None;
    let mut made_tables = 0;
    let mut made_lists = 0;
    // the lists the page before ended in: their last markers, and their tags
    let mut carried: (Vec<crate::lists::Marker>, Vec<lopdf::ObjectId>) = Default::default();
    // the paragraph the page before ended in, in the middle of a sentence: its page, tag and size
    let mut open: Option<(usize, lopdf::ObjectId, f64)> = None;
    for (page, (lines, mut tables, Form { form, beside, heads: heading_boxes, ticks })) in all.into_iter().enumerate() {
        if lines.is_empty() {
            continue;
        }
        // a part's name at the start of a line, bold where the words after it are not (or larger
        // than them), is a line of its own, and the part's heading ("Section 1. Employee Information and Attestation: Employees must ...")
        let lines: Vec<Line> = lines.into_iter().flat_map(|mut l| {
            let ink: Vec<usize> = (0..l.pieces.len()).filter(|k| !l.pieces[*k].blank).collect();
            let big = ink.first().map_or(0.0, |k| l.pieces[*k].size);
            let n = ink.iter().take_while(|k| l.pieces[**k].bold && (l.pieces[**k].size - big).abs() < 0.6).count();
            if l.table.is_some() || l.cell || n == 0 || n == ink.len() {
                return vec![l];
            }
            let small = ink[n..].iter().map(|k| l.pieces[*k].size).fold(0.0, f64::max);
            let name = ink[..n].iter().map(|k| l.pieces[*k].text.trim()).collect::<Vec<_>>().join(" ");
            if big < small - 0.6 || !crate::contentlist::names_a_part(&name) || !name.ends_with(':') {
                return vec![l];
            }
            let rest = l.pieces.split_off(ink[n]);
            let (top, bottom) = rest.iter().filter(|p| !p.blank).fold((f64::MIN, f64::MAX), |(t, b), p| (t.max(p.bbox[3]), b.min(p.bbox[1])));
            let rest = Line { apart: l.apart, ..Line::new(l.col, top, bottom, small, rest) };
            l.size = big;
            vec![l, rest]
        }).collect();
        let lines = find_tables(d, page, &ticks, &taken[page], lines, &mut tables);
        // the marker the next page starts with: a list's first item can stand alone at the foot of this one
        let next_marker = list.pages.get(page + 1).and_then(|es| es.iter().find(|e| e.what == crate::contentlist::What::Text && e.state.untagged() && list.suggest(e).0 != Suggest::Artifact))
            .and_then(|e| crate::lists::marker(e.text.trim_start()));
        let (lines, lists, markers) = find_lists(d, page, form, list.hints.body_of(page), lines, &carried.0, next_marker.as_ref());
        let page_id = d.pages[page];
        let Ok(mut ops) = Content::decode(&d.doc.get_page_content(page_id)).map(|c| c.operations) else { continue };
        let mut next = d.content[page].declared.iter().filter(|(s, _)| s.is_none()).map(|(_, m)| *m).max().map(|m| m + 1).unwrap_or(0);
        // a line drawn across the page between two lines of text parts them, as the rows of a form
        // are (it runs over most of both; one under a line of text, as long as it, only underlines it)
        let drawn = crate::contentlist::breaks(&d.content[page].rules, &list.boxes[page]);
        let edges = |l: &Line| l.pieces.iter().filter(|p| !p.blank).fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.bbox[0]), b.max(p.bbox[2])));
        let parted = |p: &Line, l: &Line| {
            let ((a, b), (c, e)) = (edges(p), edges(l));
            let (from, to) = (a.min(c), b.max(e));
            drawn.iter().filter(|r| r.to.min(to) - r.from.max(from) > 0.5 * (to - from)).any(|r| r.at < (p.top + p.bottom) / 2.0 && r.at > (l.top + l.bottom) / 2.0 && !((r.from - a).abs() < 3.0 && (r.to - b).abs() < 3.0))
        };
        // a line set in after the end of a sentence starts a paragraph, when the line after it
        // goes back to the margin
        let written: Vec<&Line> = lines.iter().filter(|l| l.pieces.iter().any(|p| !p.blank)).collect();
        let set_in = |p: &Line, l: &Line, next: Option<&&Line>| {
            let (margin, start, h) = (edges(p).0, edges(l).0, l.size.max(1.0));
            let back = next.is_some_and(|n| n.col == l.col && (edges(n).0 - margin).abs() < 2.0);
            back && start - margin > 0.5 * h && start - margin < 4.0 * h && p.text().trim_end().ends_with(['.', ':', '?', '!', ')', '\u{201d}'])
        };
        // in a list's item on a form, the words beside a box to tick and the labels in a row are
        // paragraphs of their own; the question they answer is the item's text
        // a paragraph of its own in an item's text: a new sentence after a gap ("7. A document issued by ... / For examples, see ...")
        let new_in_item = |l: &Line| matches!(l.list, Some((_, _, false))) && l.apart.is_none() && l.text().trim_start().starts_with(char::is_uppercase) && {
            let h = (l.top - l.bottom).max(1.0);
            written.iter().filter(|o| o.list == l.list && o.col == l.col && o.bottom > l.top - 0.2 * h).min_by(|a, b| a.bottom.total_cmp(&b.bottom))
                .is_some_and(|o| o.bottom - l.top > 0.5 * h && o.bottom - l.top < 3.0 * h && (edges(o).0 - edges(l).0).abs() < 3.0)
        };
        let own = |l: &Line| new_in_item(l) || form && match l.apart {
            Some(false) if !l.text().trim_start().starts_with(char::is_lowercase) => {
                let row: Vec<&&Line> = written.iter().filter(|o| o.col == l.col && o.apart.is_some() && (o.top - l.top).abs() < 0.5).collect();
                row.iter().any(|o| edges(o).0 < edges(l).0) || row.len() > 1 && row.iter().all(|o| o.apart == Some(false)) && l.text().trim_start().starts_with(char::is_uppercase)
            }
            // (a line that goes on under the item's text is not a box's words, though one is near)
            Some(true) => !(l.text().trim_start().starts_with(char::is_lowercase)
                && written.iter().any(|o| o.list == l.list && o.top > l.top && o.top - l.top < 1.6 * l.size && (-3.0..2.5 * l.size).contains(&(edges(o).0 - edges(l).0)))),
            _ => false,
        };
        // paragraphs: neighbouring lines of the same role and size, close together
        let mut paras: Vec<(&'static str, Vec<&Line>)> = vec![];
        let mut prev: Option<(&Line, usize)> = None;
        for (k, l) in written.iter().copied().enumerate() {
            // the line itself has to be large: a suggestion is for all of an entry, which can hold
            // small text set beside a heading
            let words = l.pieces.iter().filter(|p| p.text.chars().any(char::is_alphabetic)).map(|p| p.size).fold(0.0, f64::max);
            let large = words >= list.hints.body_of(page) * 1.15;
            let heading = l.pieces.iter().find_map(|p| match p.hint {
                Some(Suggest::Role(r)) if large && r.starts_with('H') => Some(r),
                _ => None,
            });
            // a bold line that names a numbered part of the document ("SECTION II: CLAIM INFORMATION") heads it,
            // in the size of the text too
            let heading = heading.or_else(|| {
                let bold = l.pieces.iter().filter(|q| !q.blank).all(|q| q.bold);
                if !bold || l.table.is_some() {
                    None
                } else if crate::contentlist::names_a_part(&l.text()) && l.list.is_none() {
                    Some("H2")
                } else if heading_boxes.contains(&(l.col - l.col % COLUMNS as u16)) && !written.iter().any(|o| o.col == l.col && o.top > l.top + 0.5) {
                    // the first line of a column's heading, over the lines that divide the columns ("LIST A")
                    Some("H2")
                } else {
                    // (and one that starts with a section's number: "3.1 Encoder and Decoder Stacks")
                    crate::contentlist::numbered_heading(&l.text())
                }
            });
            let h = (l.top - l.bottom).max(1.0);
            // (a line can change its size after its first words: "... WAS / SUBMITTED (If known)")
            let sized = |p: &Line| (p.size - l.size).abs() < 0.6
                || form && l.pieces.iter().find(|q| !q.blank).zip(p.pieces.iter().rfind(|q| !q.blank)).is_some_and(|(a, b)| (a.size - b.size).abs() < 0.6 && (p.size - l.size).abs() < 1.6);
            // (a large sign makes the line it starts taller: its words of this line's size, right over it)
            let signed = |p: &Line| p.size > l.size + 1.6 && p.pieces.iter().any(|q| !q.blank && q.text.chars().filter(|c| c.is_alphabetic()).count() > 3 && (q.size - l.size).abs() < 0.6
                && (q.bbox[1] - l.top) < 0.8 * h && (q.bbox[1] - l.top) > -0.5 * h && q.bbox[2] > edges(l).0);
            let near = |p: &Line| p.col == l.col && !p.cell && !l.cell && ((p.bottom - l.top) < 0.8 * h && (p.bottom - l.top) > -0.5 * h && sized(p) || signed(p)) && !parted(p, l);
            // under the line before it: from the same edge, or both set in the middle
            let lined_up = |p: &Line| (edges(l).0 - edges(p).0).abs() < 3.0 || ((edges(l).0 + edges(l).1) - (edges(p).0 + edges(p).1)).abs() < 6.0;
            // the line before it has not ended its sentence, and this one goes on in small letters
            let runs_on = |p: &Line| l.text().trim_start().starts_with(char::is_lowercase) && !p.text().trim_end().ends_with(['.', ':', '?', '!', ';']) && lined_up(p) && near(p);
            // (a label that only ends the heading over it is part of the heading: "... a document / listed above:")
            let ends_heading = heading.is_some() && prev.is_some_and(|(p, at): (&Line, usize)| paras[at].0 == heading.unwrap_or("P") && runs_on(p));
            // (a part's name that ends in a colon is no label of a field)
            let part = l.pieces.iter().filter(|q| !q.blank).all(|q| q.bold) && crate::contentlist::names_a_part(&l.pieces.iter().filter(|q| !q.blank).map(|q| q.text.trim()).collect::<Vec<_>>().join(" "));
            let role = if l.form_field() && !ends_heading && !part || l.text().trim().chars().count() > 120 { "P" } else { heading.unwrap_or("P") };
            // a form's lines are set as close as its rows, so what goes on is looked at closer
            let numbered = form && l.numbered_row();
            // the words after a larger start ("Section 2. Employer Review: Employers must ...")
            let goes_on = |p: &Line| form && p.col == l.col && !p.cell && !l.cell && (p.size - l.size).abs() < 1.6 && l.text().trim_start().starts_with(char::is_lowercase)
                && p.bottom - l.bottom > 0.3 * l.size && !p.text().trim_end().ends_with('.') && !parted(p, l);
            let close = |p: &Line| !form || p.bottom - l.bottom < 1.6 * l.size.max(1.0);
            // (a full line of a sentence can end in a colon too: "for the rest of the year if you: / are ...")
            let sentence = |p: &Line| form && p.text().trim().chars().count() > 60 && l.text().trim_start().starts_with(char::is_lowercase);
            let label = |p: &Line| if form { p.field_line() && !sentence(p) || (l.field_line() && !l.ends(p)) } else { l.field_line() && !runs_on(p) || p.field_line() };
            // text that stands apart in its line goes on under its own start
            let under = if l.list.is_some() || role != "P" || numbered || l.apart == Some(true) && !prev.is_some_and(|(p, _)| runs_on(p)) { None } else {
                paras.iter().enumerate().rev().take(12).find(|(_, (r, ls))| {
                    let q = ls[ls.len() - 1];
                    *r == "P" && q.list.is_none() && (l.apart.is_some() || q.apart.is_some() || form && !q.text().trim_end().ends_with(['.', ';'])) && near(q) && close(q) && !q.text().trim_end().ends_with(':') && {
                        // straight under it, or under the first line of a paragraph, which is set in
                        let out = edges(q).0 - edges(l).0;
                        out.abs() < 3.0 || ls.len() == 1 && out > 0.0 && out < 2.5 * l.size && l.text().trim_start().starts_with(char::is_lowercase)
                    }
                }).map(|(k, _)| k)
            };
            // a sentence that goes on at the top of the next column
            let over = |p: &Line| p.col != l.col && !p.cell && !l.cell && sized(p) && l.top > p.top + 4.0 * l.size && edges(l).0 > edges(p).0 + 4.0 * l.size
                && l.text().trim_start().starts_with(char::is_lowercase) && !p.text().trim_end().ends_with(['.', ':', '?', '!', ';']) && p.text().trim().chars().count() > 30;
            // a paragraph's start in bold after the end of a sentence ("... of your return. Line 1b. Enter your ...")
            let run_in = |p: &Line| {
                let mut head = String::new();
                let mut rest = false;
                for q in l.pieces.iter().filter(|q| !q.blank) {
                    if q.bold && !rest {
                        head += &q.text
                    } else {
                        // (the full stop after the bold words may be set in the text's own letters)
                        if !rest && q.text.starts_with(['.', ':', '?']) {
                            head.push('.');
                        }
                        rest = true
                    }
                }
                let head = head.trim();
                // (or the whole line is bold: "... see Pub. 505. / Step 4.")
                head.ends_with(['.', ':', '?']) && head.chars().filter(|c| c.is_alphabetic()).count() > 2 && head.starts_with(|c: char| c.is_uppercase())
                    && p.pieces.iter().rfind(|q| !q.blank).is_some_and(|q| !q.bold) && p.text().trim_end().ends_with(['.', '?', '!', ')'])
            };
            // a sentence that starts under a short line which had room for its first word and
            // ended no sentence (the last line of an address, then "Do not send the form ...")
            let starts_anew = |p: &Line| {
                let (text, before) = (l.text(), p.text());
                let (text, before) = (text.trim(), before.trim_end());
                let first = text.split_whitespace().next().map_or(0, |w| w.chars().count()) as f64;
                let room = edges(l).1 - edges(p).1 - (edges(l).1 - edges(l).0) * (first + 1.0) / text.chars().count().max(1) as f64;
                let sentence = text.split_whitespace().count() >= 4 && (text.contains(". ") || text.ends_with(['.', '?', '!'])
                    || written.get(k + 1).is_some_and(|n| n.col == l.col && n.text().trim_start().starts_with(char::is_lowercase)));
                p.col == l.col && room > 0.5 * l.size && text.starts_with(char::is_uppercase) && sentence
                    && before.ends_with(|c: char| c.is_alphanumeric()) && (edges(l).0 - edges(p).0).abs() < 3.0
            };
            // a short line all in bold after the end of a sentence in plain letters ("... residual learning. / MS COCO")
            let bold_line = |p: &Line| {
                let text = l.text();
                l.pieces.iter().filter(|q| !q.blank).all(|q| q.bold) && text.trim().chars().count() <= 60 && text.trim_start().starts_with(char::is_uppercase)
                    && p.pieces.iter().rfind(|q| !q.blank).is_some_and(|q| !q.bold) && p.text().trim_end().ends_with(['.', '?', '!'])
            };
            // a note under a table or at a page's foot: a small raised number, then its sentence ("1 See Form 1099. / 2 However, ...")
            let note = |p: &Line| {
                let mut ps = l.pieces.iter().filter(|q| !q.blank);
                let (mark, text) = (ps.next(), ps.next());
                mark.zip(text).is_some_and(|(m, t)| {
                    let n = m.text.trim();
                    // (or its star: "* Note: The grantor must also ...")
                    let raised = n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()) && m.size < 0.85 * t.size;
                    !n.is_empty() && (raised || n == "*" || n == "**") && t.text.trim_start().starts_with(char::is_uppercase)
                }) && p.text().trim_end().ends_with(['.', '?', '!', ')'])
            };
            let caption = |first: &Line| {
                let t = first.text();
                let mut w = t.split_whitespace();
                w.next().is_some_and(|k| ["figure", "fig.", "table"].contains(&k.to_lowercase().as_str())) && w.next().is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            };
            // (past a figure's or table's caption at the top of that column: the caption is read after the sentence)
            let past_caption = |at: usize| {
                let before = (0..at).rev().find(|k| !caption(paras[*k].1[0]))?;
                let q = paras[before].1[paras[before].1.len() - 1];
                (caption(paras[at].1[0]) && paras[before].0 == "P" && q.list.is_none() && q.apart.is_none() && over(q)).then_some(before)
            };
            let joins = match prev {
                Some((p, at)) if l.list.is_none() && l.apart.is_none() && p.apart.is_none() && role == "P" && matches!(paras[at].0, "P" | "LBody") && over(p) => Some(at),
                Some((_, at)) if l.list.is_none() && l.apart.is_none() && role == "P" && paras[at].0 == "P" && past_caption(at).is_some() => past_caption(at),
                Some((p, at)) if role == "P" && paras[at].0 == "P" && l.list.is_none() && p.list.is_none() && l.table.is_none() && !l.cell && starts_anew(p) => None,
                // an item's text is one piece, however its lines are set
                Some((p, _)) if (l.list.is_some() || p.list.is_some()) && (l.list != p.list || own(l)) => None,
                Some((p, at)) if l.list.is_some() => {
                    let text = paras.iter().rposition(|(_, ls)| ls[0].list == l.list && !own(ls[0])).or_else(|| paras.iter().position(|(_, ls)| ls[0].list == l.list));
                    let under = own(p) && (edges(l).0 - edges(p).0).abs() < 3.0 && text.is_some_and(|t| edges(l).0 - edges(paras[t].1[0]).0 > 3.0);
                    if under || new_in_item(paras[at].1[0]) && !new_in_item(l) { Some(at) } else { text }
                }
                _ if under.is_some() => under,
                // a heading runs over its lines until it ends ("Chart for individual transcripts / (Form 1040 series ...")
                // (or until the bracket it opened is closed: "(Submit this page ... to your claim. / If more space is needed ... application.)")
                Some((p, at)) if role != "P" && paras[at].0 == role && lined_up(p) && near(p) && close(p) && (form && (edges(l).0 - edges(p).0).abs() < 3.0 || !p.text().trim_end().ends_with(['.', ')', ':', '?', '!'])
                    || paras[at].1.iter().map(|q| q.text()).collect::<String>().chars().fold(0i32, |n, c| n + (c == '(') as i32 - (c == ')') as i32) > 0) => Some(at),
                // (a line set in under the words beside a box goes on with them)
                Some((p, _)) if l.apart.is_some() || p.apart.is_some() && !(edges(l).0 > edges(p).0 - 3.0 && edges(l).0 < edges(p).0 + 4.0 * l.size) => None,
                // (a figure's or table's caption stays one paragraph: "Figure 3. ... Left: ... / Right: ...")
                Some((p, at)) if role == "P" && l.list.is_none() && (run_in(p) || bold_line(p)) && !caption(paras[at].1[0]) => None,
                Some((p, _)) if role == "P" && l.list.is_none() && note(p) => None,
                // a row that ended in its number after its dots is over ("26 ... payments . . . 26 / If you made ...")
                Some((p, _)) if form && l.text().trim_start().starts_with(char::is_uppercase) && p.pieces.iter().any(|q| q.leader())
                    && p.pieces.iter().rfind(|q| !q.blank).is_some_and(|q| q.text.trim().chars().count() <= 4 && q.text.chars().any(|c| c.is_ascii_digit())) => None,
                Some((p, at)) if (paras[at].0 == role || paras[at].0 == "LBody" && p.list.is_none()) && role == "P" => ((near(p) || goes_on(p)) && close(p) && !label(p) && !numbered && !(set_in(p, l, written.get(k + 1)) && !(form && p.numbered_row()))).then_some(at),
                // a heading in a form's box runs over as many lines as the box is narrow
                Some((p, at)) if paras[at].0 == role && beside.contains(&l.col) => (near(p) && close(p)).then_some(at),
                _ => None,
            };
            let at = match joins {
                Some(at) => {
                    paras[at].1.push(l);
                    at
                }
                None => {
                    paras.push((match l.list {
                        Some((_, _, true)) => "Lbl",
                        Some(_) => "LBody",
                        None => role,
                    }, vec![l]));
                    paras.len() - 1
                }
            };
            prev = Some((l, at));
        }
        // two blocks of short lines side by side, with nothing to fill in among them (a form's
        // name in the middle of its head, its number and date at the right): one, then the other
        {
            let boxes: Vec<[f64; 4]> = fields.get(page).map(|f| f.iter().map(|f| f.rect).collect()).unwrap_or_default();
            let plain = |p: &(&str, Vec<&Line>)| p.1.iter().all(|l| l.list.is_none() && !l.cell && l.table.is_none()) && p.0 != "Lbl" && p.0 != "LBody";
            let mut s = 0;
            while s < paras.len() {
                // the blocks: their sides, top and bottom, and the paragraphs in them
                let mut blocks: Vec<([f64; 4], Vec<usize>)> = vec![];
                let mut count = [0, 0];
                let mut e = s;
                while e < paras.len() && plain(&paras[e]) {
                    let ls = &paras[e].1;
                    let (l, last) = (ls[0], ls[ls.len() - 1]);
                    let (from, to) = ls.iter().fold((f64::MAX, f64::MIN), |(a, b), l| (a.min(edges(l).0), b.max(edges(l).1)));
                    let hit: Vec<usize> = (0..blocks.len()).filter(|k| from < blocks[*k].0[2] + 20.0 && to > blocks[*k].0[0] - 20.0).collect();
                    match hit[..] {
                        [k] if blocks[k].0[1] - l.top < 1.6 * l.size.max(1.0) && !parted(paras[*blocks[k].1.last().unwrap()].1.last().unwrap(), l) => {
                            let b = &mut blocks[k];
                            b.0 = [b.0[0].min(from), last.bottom.min(b.0[1]), b.0[2].max(to), b.0[3].max(l.top)];
                            b.1.push(e);
                            count[k] += ls.len();
                        }
                        [] if blocks.len() < 2 => {
                            count[blocks.len()] = ls.len();
                            blocks.push(([from, last.bottom, to, l.top], vec![e]));
                        }
                        _ => break,
                    }
                    e += 1;
                }
                let two = blocks.len() == 2 && count.iter().all(|n| *n >= 2) && {
                    let (a, b) = (&blocks[0], &blocks[1]);
                    let shared = a.0[3].min(b.0[3]) - a.0[1].max(b.0[1]);
                    let all = [a.0[0].min(b.0[0]), a.0[1].min(b.0[1]), a.0[2].max(b.0[2]), a.0[3].max(b.0[3])];
                    // (read in turns as they stand; beside each other for most of their height)
                    a.1.iter().max() > b.1.iter().min() && shared > 0.5 * (a.0[3] - a.0[1]).min(b.0[3] - b.0[1])
                        && !boxes.iter().any(|f| f[1] < all[3] + 2.0 && f[3] > all[1] - 2.0)
                };
                if two {
                    blocks.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
                    let order: Vec<usize> = blocks.iter().flat_map(|b| b.1.iter().copied()).collect();
                    let moved: Vec<(&str, Vec<&Line>)> = order.iter().map(|k| paras[*k].clone()).collect();
                    paras.splice(s..e, moved);
                    s = e;
                } else {
                    s += 1;
                }
            }
        }
        // a whole sentence in larger letters is no heading ("All documents ... must be unexpired.")
        for (role, ls) in paras.iter_mut().filter(|(r, _)| r.starts_with('H')) {
            let text: String = ls.iter().map(|l| l.text()).collect::<Vec<_>>().join(" ");
            // (nor is the form's name at the foot of a page, with nothing under it)
            let foot = list.boxes[page][1] + 0.08 * (list.boxes[page][3] - list.boxes[page][1]);
            if text.trim_end().trim_end_matches(')').ends_with('.') && text.split_whitespace().count() >= 5 || ls.iter().all(|l| l.top < foot) {
                *role = "P";
            }
        }
        // a first page with no larger text: its first words, when they are bold and not all of the page is,
        // are the title
        if page == 0 && !paras.iter().any(|(r, _)| r.starts_with('H')) && written.iter().any(|l| l.pieces.iter().any(|q| !q.blank && !q.bold && q.text.chars().any(char::is_alphabetic))) {
            if let Some((role, ls)) = paras.first_mut().filter(|(r, ls)| *r == "P" && ls[0].list.is_none() && ls[0].table.is_none()) {
                let text: String = ls.iter().map(|l| l.text()).collect::<Vec<_>>().join(" ");
                let top = ls[0].top >= written.iter().map(|l| l.top).fold(f64::MIN, f64::max) - 3.0 * ls[0].size.max(1.0);
                if top && ls.iter().all(|l| !l.form_field() && l.pieces.iter().filter(|q| !q.blank).all(|q| q.bold)) && text.split_whitespace().count() >= 2 && text.trim().chars().count() <= 120 {
                    *role = "H1";
                }
            }
        }
        // larger lines one under the other that read on as one sentence, wide apart (a notice set
        // in large letters, line after line): one paragraph, not a heading each
        let mut k = 0;
        while k < paras.len() {
            let goes = |a: &(&str, Vec<&Line>), b: &(&str, Vec<&Line>)| {
                let (p, l) = (a.1[a.1.len() - 1], b.1[0]);
                // (its last line, which ends in a full stop, was no heading to begin with)
                a.0.starts_with('H') && (b.0 == a.0 || b.0 == "P" && b.1.len() == 1 && l.list.is_none() && l.table.is_none()) && (p.size - l.size).abs() < 0.6 && p.col == l.col && p.bottom - l.top < 2.5 * l.size.max(1.0) && p.bottom > l.top - 0.5 * l.size
                    && !p.text().trim_end().ends_with(['.', ':', '?', '!'])
            };
            let mut end = k;
            while end + 1 < paras.len() && goes(&paras[end], &paras[end + 1]) {
                end += 1;
            }
            // (a short line over them is their heading: "NOTICE")
            let wide = |p: &(&str, Vec<&Line>)| edges(p.1[0]).1 - edges(p.1[0]).0;
            let from = if end > k && paras[k].1.len() == 1 && wide(&paras[k]) < 0.5 * wide(&paras[k + 1]) { k + 1 } else { k };
            let letters: usize = paras[from..=end].iter().flat_map(|p| p.1.iter()).map(|l| l.text().trim().chars().count()).sum();
            if end >= from + 2 && letters > 120 {
                let lines: Vec<&Line> = paras.drain(from..=end).flat_map(|p| p.1).collect();
                paras.insert(from, ("P", lines));
                k = from;
            }
            k += 1;
        }
        // larger lines right under the title that head nothing: the names of those who wrote
        // it, the office a form comes from. (A heading stands over text of its own.)
        if page == 0 {
            let size_of = |p: &(&str, Vec<&Line>)| p.1[0].size;
            let title = paras.iter().enumerate().filter(|(_, p)| p.0.starts_with('H')).max_by(|a, b| size_of(a.1).total_cmp(&size_of(b.1)).then(b.0.cmp(&a.0))).map(|(k, _)| k);
            if let Some(t) = title {
                let mut k = t + 1;
                while k < paras.len() && paras[k].0.starts_with('H') && size_of(&paras[k]) < size_of(&paras[t]) - 0.6 {
                    // what it stands over: the text down to the next heading as large as it
                    let end = (k + 1..paras.len()).find(|j| paras[*j].0.starts_with('H') && size_of(&paras[*j]) > size_of(&paras[k]) - 0.6).unwrap_or(paras.len());
                    let under: usize = paras[k + 1..end].iter().filter(|p| !p.0.starts_with('H')).map(|p| p.1.iter().map(|l| l.text().trim().chars().count()).sum::<usize>()).sum();
                    let above = paras[k - 1].1[paras[k - 1].1.len() - 1];
                    let stacked = above.bottom - paras[k].1[0].top < paras[k].1[0].size.max(1.0) && above.col == paras[k].1[0].col;
                    if under >= 60 && !stacked {
                        break;
                    }
                    paras[k].0 = "P";
                    k += 1;
                }
            }
        }
        // each paragraph's table cell, if it is one
        let item_of: Vec<Option<(usize, usize, bool)>> = paras.iter().map(|(_, ls)| ls[0].list).collect();
        let own_of: Vec<bool> = paras.iter().map(|(_, ls)| own(ls[0])).collect();
        let cell_of: Vec<Option<(usize, usize, usize)>> = paras.iter().map(|(_, ls)| if ls.len() == 1 { ls[0].table } else { None }).collect();
        for (k, c) in cell_of.iter().enumerate() {
            if let Some((t, r, c)) = c {
                paras[k].0 = tables[*t].role(*r, *c);
            }
        }
        let markers_of: std::collections::HashMap<(usize, usize), crate::lists::Marker> = lines.iter().filter_map(|l| match l.list {
            Some((t, i, true)) => crate::lists::marker(l.text().trim()).map(|m| ((t, i), m)),
            _ => None,
        }).collect();
        // marked content: each run of neighbouring pieces of a line (as the content stream
        // draws them one after another) gets one MCID, so words split into pieces stay whole;
        // long blank filler becomes an artifact
        // a text object holding pieces of other lines (as LaTeX writes a whole block of text in
        // one) is marked inside, a run at a time; one holding a single line is marked whole, and
        // a link's text apart from the text around it
        let line_of: std::collections::HashMap<usize, (usize, Option<usize>)> = lines.iter().flat_map(|l| l.pieces.iter().map(move |p| (p.op, (l.id, p.link)))).collect();
        let span_of = |op: usize| {
            let (s0, e0) = span(&ops, op);
            let mine = line_of.get(&op);
            if (s0..=e0).all(|k| line_of.get(&k).is_none_or(|l| Some(l) == mine)) {
                (s0, e0)
            } else {
                (op, op)
            }
        };
        // a sentence that goes on over the page break: the page's first paragraph starts with a
        // small letter, and the last one of the page before (above its foot) ended without a stop
        let plain = |(r, ls): &(&str, Vec<&Line>)| *r == "P" && ls.iter().all(|l| l.list.is_none() && !l.cell && l.table.is_none() && l.apart.is_none());
        let words = |ls: &[&Line]| ls.iter().map(|l| l.text()).collect::<Vec<_>>().join(" ");
        // (a heading that only says the section goes on, "Specific Instructions (continued)", may stand before it)
        let lead = usize::from(paras.first().is_some_and(|f| f.0.starts_with('H') && words(&f.1).trim_end().to_lowercase().ends_with("(continued)")));
        let goes_on = open.filter(|(p, _, size)| p + 1 == page && paras.get(lead).is_some_and(|f| plain(f) && (f.1[0].size - size).abs() < 0.6 && words(&f.1).trim_start().starts_with(char::is_lowercase))).map(|o| o.1);
        let foot = list.boxes[page][1] + 0.08 * (list.boxes[page][3] - list.boxes[page][1]);
        let tail = paras.iter().rposition(|(_, ls)| ls.iter().any(|l| l.top >= foot)).filter(|k| {
            let text = words(&paras[*k].1);
            // (a list item's text can go on over the page break too)
            let item = paras[*k].0 == "LBody" && paras[*k].1.iter().all(|l| !l.cell && l.table.is_none());
            (plain(&paras[*k]) || item) && text.trim().chars().count() > 30 && !text.trim_end().ends_with(['.', ':', '?', '!', ';', ')'])
        }).map(|k| (k, paras[k].1[0].size));
        open = None;
        // (start, end, mcid or artifact)
        let mut marks: Vec<(usize, usize, Option<i64>)> = vec![];
        // (role, MCIDs, its first item)
        let mut plan: Vec<(&'static str, Vec<i64>, usize)> = vec![];
        for (role, ls) in &paras {
            let mut mcids = vec![];
            for l in ls {
                let mut pieces: Vec<&Piece> = l.pieces.iter().collect();
                pieces.sort_by_key(|p| p.op);
                // as they are drawn, unless that goes back over the line ("Ste. Number Flr. Apt.")
                let back = pieces.iter().filter(|p| !p.blank).collect::<Vec<_>>().windows(2).any(|w| w[1].bbox[2] < w[0].bbox[0] + 0.5);
                let back = form && back && !pieces.iter().any(|p| p.text.chars().any(|c| ('\u{590}'..='\u{8ff}').contains(&c) || ('\u{fb1d}'..='\u{fefc}').contains(&c)));
                if back {
                    pieces.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
                }
                // a form's cell: its lines from the top, each from the left, when the file draws them in
                // another order (not where tall signs stand beside several lines, as in a formula)
                let ink: Vec<f64> = pieces.iter().filter(|p| !p.blank).map(|p| p.bbox[3] - p.bbox[1]).collect();
                let even = ink.iter().copied().fold(0.0, f64::max) < 1.6 * ink.iter().copied().fold(f64::MAX, f64::min);
                let rows = if l.cell && form && even { rows_of(&l.pieces.iter().collect::<Vec<_>>()) } else { vec![] };
                let back = if rows.len() > 1 {
                    let read: Vec<&Piece> = rows.into_iter().flatten().collect();
                    let mut drawn = read.clone();
                    drawn.sort_by_key(|p| p.op);
                    let other = read.iter().zip(&drawn).any(|(a, b)| a.op != b.op);
                    let plain = !read.iter().any(|p| p.text.chars().any(|c| ('\u{590}'..='\u{8ff}').contains(&c) || ('\u{fb1d}'..='\u{fefc}').contains(&c)));
                    pieces = if other && plain { read } else { drawn };
                    other && plain
                } else {
                    back
                };
                // the dots that lead from words to their number ("Wages . . . . . 1a"), three or more: decoration,
                // an artifact, and then each piece of the line is marked by itself
                let dot = |p: &Piece| p.text.chars().filter(|c| ".…·".contains(*c)).count();
                let mut leaders: Vec<usize> = vec![];
                let mut k = 0;
                while k < pieces.len() {
                    let end = (k..pieces.len()).find(|j| !(pieces[*j].leader() || pieces[*j].blank)).unwrap_or(pieces.len());
                    if pieces[k..end].iter().map(|p| dot(p)).sum::<usize>() >= 3 {
                        leaders.extend(pieces[k..end].iter().filter(|p| p.leader()).map(|p| p.op));
                    }
                    k = end.max(k + 1);
                }
                let back = back || !leaders.is_empty();
                let mut run: Option<(usize, usize)> = None;
                let mut link = None;
                let mut close = |run: &mut Option<(usize, usize)>, marks: &mut Vec<(usize, usize, Option<i64>)>, mcids: &mut Vec<i64>| {
                    if let Some((s0, e0)) = run.take() {
                        marks.push((s0, e0, Some(next)));
                        mcids.push(next);
                        next += 1;
                    }
                };
                for p in pieces {
                    let (s0, e0) = if back { (p.op, p.op) } else { span_of(p.op) };
                    if p.filler() || leaders.contains(&p.op) {
                        close(&mut run, &mut marks, &mut mcids);
                        marks.push((s0, e0, None));
                        continue;
                    }
                    if p.link != link {
                        close(&mut run, &mut marks, &mut mcids);
                        link = p.link;
                    }
                    run = match run {
                        Some((rs, re)) if s0 == re + 1 || (s0 >= rs && s0 <= re) || (s0 > re && ops[re + 1..s0].iter().all(positioning)) => Some((rs, re.max(e0))),
                        Some(_) => {
                            close(&mut run, &mut marks, &mut mcids);
                            Some((s0, e0))
                        }
                        None => Some((s0, e0)),
                    };
                }
                close(&mut run, &mut marks, &mut mcids);
            }
            plan.push((role, mcids, ls[0].pieces[0].item));
        }
        for l in lines.iter().filter(|l| l.pieces.iter().all(|p| p.blank)) {
            for p in &l.pieces {
                let (s0, e0) = span_of(p.op);
                marks.push((s0, e0, None));
            }
        }
        // ranges that would overlap (pieces of different lines drawn in one text object) fall
        // back to marking just their own operator
        marks.sort_by_key(|m| (m.0, m.1));
        marks.dedup_by_key(|m| (m.0, m.1));
        let mut clean: Vec<(usize, usize, Option<i64>)> = vec![];
        for m in marks {
            if let Some(last) = clean.last() {
                if m.0 <= last.1 {
                    // overlap: give up on this one (its text stays untagged and the checker says so)
                    continue;
                }
            }
            clean.push(m);
        }
        for (s0, e0, m) in clean.iter().rev() {
            if *e0 >= ops.len() {
                continue;
            }
            ops.insert(e0 + 1, Operation::new("EMC", vec![]));
            match m {
                Some(m) => {
                    let mut props = Dictionary::new();
                    props.set("MCID", Object::Integer(*m));
                    let role = plan.iter().find(|(_, ms, _)| ms.contains(m)).map(|x| x.0).unwrap_or("P");
                    ops.insert(*s0, Operation::new("BDC", vec![name_obj(role), Object::Dictionary(props)]));
                }
                None => {
                    ops.insert(*s0, Operation::new("BMC", vec![name_obj("Artifact")]));
                    blanks += 1;
                }
            }
        }
        // MCIDs that were given up are taken out of their tags
        let kept: std::collections::HashSet<i64> = clean.iter().filter_map(|m| m.2).collect();
        for (_, ms, _) in plan.iter_mut() {
            ms.retain(|m| kept.contains(m));
        }
        let Ok(bytes) = (Content { operations: ops }).encode() else { continue };
        let mut st = Stream::new(Dictionary::new(), bytes);
        let _ = st.compress();
        let sid = d.doc.add_object(st);
        if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
            pd.set("Contents", Object::Reference(sid));
        }
        let mut grids: Vec<Option<Vec<Vec<Option<lopdf::ObjectId>>>>> = vec![None; tables.len()];
        // each list's tag, and the text (LBody) and tag (LI) of its items
        let mut list_tags: Vec<Option<lopdf::ObjectId>> = lists.iter().map(|l| l.goes_on.and_then(|g| carried.1.get(g).copied())).collect();
        let mut bodies: std::collections::HashMap<(usize, usize), lopdf::ObjectId> = Default::default();
        let mut items: std::collections::HashMap<(usize, usize), lopdf::ObjectId> = Default::default();
        for (k, (role, mcids, first)) in plan.into_iter().enumerate() {
            if mcids.is_empty() {
                continue;
            }
            // where the Content list places it among what is tagged already (a form's fields
            // included); paragraphs that go to the same place keep their order
            let key = list.pages[page].iter().find(|e| e.items.contains(&first)).map(|e| (page, e.items[0]));
            let anchor = key.map(|k| list.place(d, k, false)).unwrap_or((None, InsertPos::Inside));
            let (tgt, pos) = match placed {
                Some((a, last)) if a == anchor => (Some(last), InsertPos::After),
                _ => match anchor {
                    (Some(t), p) => (Some(t), p),
                    (None, _) => (Some(container), InsertPos::Inside),
                },
            };
            // a table's cell: the table is made at its first cell, with all its rows and cells
            if let Some((t, r, c)) = cell_of[k] {
                if grids[t].is_none() {
                    let table = d.insert_inner(tgt, pos, "Table");
                    placed = Some((anchor, table));
                    let shape = &tables[t];
                    let mut g = vec![];
                    for ri in 0..shape.rows {
                        let tr = d.insert_inner(Some(table), InsertPos::Inside, "TR");
                        let mut row = vec![];
                        for ci in 0..shape.columns {
                            if shape.covered(ri, ci) {
                                row.push(None);
                                continue;
                            }
                            let role = shape.role(ri, ci);
                            let cell = d.insert_inner(Some(tr), InsertPos::Inside, role);
                            if role == "TH" {
                                d.set_attr_inner(cell, "Table", "Scope", Some(name_obj(if ri < shape.heads { "Column" } else { "Row" })));
                            }
                            if let Some((rs, cs)) = shape.spans.get(&(ri, ci)) {
                                for (key, n) in [("RowSpan", *rs), ("ColSpan", *cs)] {
                                    if n > 1 {
                                        d.set_attr_inner(cell, "Table", key, Some(Object::Integer(n as i64)));
                                    }
                                }
                            }
                            row.push(Some(cell));
                        }
                        g.push(row);
                    }
                    grids[t] = Some(g);
                    made_tables += 1;
                }
                let Some(cell) = grids[t].as_ref().and_then(|g| g[r][c]) else { continue };
                let mut kids = d.k_items(cell);
                kids.extend(mcids.into_iter().map(Object::Integer));
                d.set_k(cell, kids);
                if let Ok(e) = d.doc.get_dictionary_mut(cell) {
                    e.set("Pg", Object::Reference(page_id));
                }
                continue;
            }
            // a list's item: the list is made at its first one, inside the item it belongs to
            if let Some((t, i, label)) = item_of[k] {
                let list = match list_tags[t] {
                    Some(l) => l,
                    None => {
                        let l = match lists[t].inside.and_then(|at| bodies.get(&at).copied()) {
                            Some(body) => d.insert_inner(Some(body), InsertPos::Inside, "L"),
                            None => {
                                let l = d.insert_inner(tgt, pos, "L");
                                placed = Some((anchor, l));
                                l
                            }
                        };
                        let marker = |n: usize| lists[t].items.get(n).and_then(|_| markers_of.get(&(t, n)));
                        let numbering = marker(0).map_or("Disc", |m| m.numbering(marker(1)));
                        d.set_attr_inner(l, "List", "ListNumbering", Some(name_obj(numbering)));
                        list_tags[t] = Some(l);
                        made_lists += 1;
                        l
                    }
                };
                let item = *items.entry((t, i)).or_insert_with(|| d.insert_inner(Some(list), InsertPos::Inside, "LI"));
                let id = match bodies.get(&(t, i)).filter(|_| !label) {
                    Some(b) if own_of[k] => d.insert_inner(Some(*b), InsertPos::Inside, "P"),
                    Some(b) => *b,
                    None => d.insert_inner(Some(item), InsertPos::Inside, role),
                };
                if !label && !bodies.contains_key(&(t, i)) {
                    bodies.insert((t, i), id);
                }
                let mut kids = d.k_items(id);
                kids.extend(mcids.into_iter().map(Object::Integer));
                d.set_k(id, kids);
                if let Ok(e) = d.doc.get_dictionary_mut(id) {
                    e.set("Pg", Object::Reference(page_id));
                }
                if let Some((_, size)) = tail.filter(|t| t.0 == k && !label) {
                    open = Some((page, id, size));
                }
                continue;
            }
            if let Some(id) = goes_on.filter(|_| k == lead) {
                let mut kids = d.k_items(id);
                kids.extend(mcids.into_iter().map(|m| {
                    let mut mcr = Dictionary::new();
                    mcr.set("Type", name_obj("MCR"));
                    mcr.set("Pg", Object::Reference(page_id));
                    mcr.set("MCID", Object::Integer(m));
                    Object::Dictionary(mcr)
                }));
                d.set_k(id, kids);
                if let Some((_, size)) = tail.filter(|t| t.0 == k) {
                    open = Some((page, id, size));
                }
                continue;
            }
            let id = d.insert_inner(tgt, pos, role);
            placed = Some((anchor, id));
            if let Ok(e) = d.doc.get_dictionary_mut(id) {
                e.set("Pg", Object::Reference(page_id));
                e.set("K", Object::Array(mcids.into_iter().map(Object::Integer).collect()));
            }
            if let Some((_, size)) = tail.filter(|t| t.0 == k) {
                open = Some((page, id, size));
            }
            tags += 1;
            if role != "P" {
                heads.push(id);
            }
        }
        // the lists the page ends in, for the next one
        let mut ends = vec![];
        let mut at = item_of.last().copied().flatten().map(|(t, i, _)| (t, i));
        while let Some((t, _)) = at {
            if let Some(l) = list_tags[t] {
                ends.insert(0, l);
            }
            at = lists[t].inside;
        }
        carried = if ends.len() == markers.len() { (markers, ends) } else { Default::default() };
        d.refresh_tree();
        pages_done += 1;
    }
    heading_levels(d, &heads);
    let heads = heads.len();
    d.rebuild_parent_tree();
    d.refresh_content();
    d.touched();
    d.content_changed = true;
    d.render_dirty = true;
    d.dirty = true;
    let (links, ..) = crate::tools::links_into_tags(d);
    d.refresh_content();
    // a space wherever words drawn apart (or a line break) have none, so screen readers don't
    // read them joined
    // (words a wide gap apart, as "Yes      No" in a form's heading row, too: PDF readers read
    // two marked pieces with no space between them as one word, however far apart)
    let spaces = crate::spaces::insert_spaces(d, crate::spaces::SpaceOptions { extent: 1e6, ..Default::default() });
    let mut msg = format!("Tagged the text on {pages_done} pages: {tags} tags ({heads} headings, {} paragraphs).", tags - heads);
    if made_lists > 0 {
        msg.push_str(&format!(" {made_lists} list{} made.", if made_lists == 1 { "" } else { "s" }));
    }
    if links > 0 {
        msg.push_str(&format!(" {links} link{} put in Link tags.", if links == 1 { "" } else { "s" }));
    }
    if made_tables > 0 {
        msg.push_str(&format!(" {made_tables} table{} made: check their header cells in the Table dialog.", if made_tables == 1 { "" } else { "s" }));
    }
    if !spaces.starts_with('0') && !spaces.starts_with("No ") {
        msg.push_str(&format!(" {spaces}"));
    }
    if blanks > 0 {
        msg.push_str(&format!(" {blanks} pieces of blank filler became artifacts."));
    }
    msg.push_str(" Check the tags and their order in Preview; pictures and drawings are still to be tagged.");
    if d.lang().map(|l| l.trim().is_empty()).unwrap_or(true) {
        msg.push_str(" The document has no language set yet: set it in Settings.");
    }
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untagged_text_becomes_headings_and_paragraphs() {
        let c = "BT /F1 24 Tf 50 760 Td (Release of Liability) Tj ET \
                 BT /F1 11 Tf 50 720 Td (I agree to the terms) Tj ET BT /F1 11 Tf 160 720 Td (of this waiver,) Tj ET \
                 BT /F1 11 Tf 50 706 Td (which I) Tj ET BT /F1 11 Tf 83 706 Td ( ) Tj ET BT /F1 11 Tf 86 706 Td (have read.) Tj ET \
                 BT /F1 11 Tf 50 660 Td (Name and date below.) Tj ET \
                 BT /F1 11 Tf 50 630 Td (                    ) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let msg = d.one_step(tag_text);
        assert!(msg.starts_with("Tagged the text on 1 pages: 3 tags (1 headings, 2 paragraphs)"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let roles: Vec<(String, String)> = d.tree.order.iter().map(|i| (d.tree.nodes[i].role().to_string(), d.full_text(*i))).collect();
        assert_eq!(roles[0].0, "Document");
        assert_eq!(roles[1].0, "H1");
        assert!(roles[1].1.contains("Release"));
        assert_eq!(roles[2].0, "P");
        assert!(roles[2].1.contains("I agree") && roles[2].1.contains("waiver") && roles[2].1.contains("which I") && roles[2].1.contains("have read"), "{roles:?}");
        assert_eq!(roles[3].0, "P");
        // nothing untagged is left, and the blank filler is an artifact
        let pc = &d.content[0];
        assert!(pc.items.iter().filter(|i| i.kind == Kind::Text).all(|i| i.mcid.is_some() || i.in_artifact));
        // the word space is tagged with its words; the long blank run is an artifact
        let space = pc.items.iter().find(|i| i.kind == Kind::Text && i.text == " ").unwrap();
        assert!(space.mcid.is_some(), "word space tagged");
        let filler = pc.items.iter().find(|i| i.kind == Kind::Text && i.text.len() > 10 && i.text.trim().is_empty()).unwrap();
        assert!(filler.in_artifact, "filler is an artifact");
        let r = crate::checks::run(&d, Default::default());
        assert!(!r.issues.iter().any(|i| i.msg.contains("Text object not tagged")), "untagged text left");
    }

    /// The tags made for a page's text, each with its text.
    fn tagged(c: &str) -> Vec<(String, String)> {
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        d.one_step(tag_text);
        d.tree.order.iter().skip(1).map(|i| (d.tree.nodes[i].role().to_string(), d.full_text(*i).trim().to_string())).collect()
    }

    #[test]
    fn signs_and_small_text_are_no_headings() {
        let c = "BT /F1 10 Tf 50 760 Td (A paragraph of body text that is long enough to set the size of the page.) Tj ET \
                 BT /F1 16 Tf 50 720 Td (Purpose of Form) Tj ET BT /F1 16 Tf 50 680 Td (/ / /) Tj ET BT /F1 16 Tf 50 640 Td (. . 3b $) Tj ET \
                 BT /F1 16 Tf 50 600 Td (1 dca 8\\(x\\) t\\(x\\)) Tj ET BT /F1 16 Tf 50 560 Td (2.1 Data) Tj ET BT /F1 16 Tf 50 520 Td (FAQ) Tj ET";
        let t = tagged(c);
        let roles: Vec<&str> = t.iter().map(|(r, _)| r.as_str()).collect();
        // (a formula on a line of its own is no heading; a numbered heading and a short one are)
        assert_eq!(roles, ["P", "H1", "P", "P", "P", "H1", "H1"], "{t:?}");
    }

    #[test]
    fn heading_levels_follow_one_another() {
        // small headings before the title, then headings of three sizes, one of them left out
        let mut c = String::from("BT /F1 10 Tf 50 100 Td (A paragraph of body text that is long enough to set the size of the page, as it has the most words.) Tj ET ");
        for (k, (size, t)) in [(12, "Department"), (12, "Service"), (20, "The Title"), (12, "Small one"), (12, "Small two"), (16, "Part one"), (12, "Small three"), (20, "The Annex")].iter().enumerate() {
            c += &format!("BT /F1 {size} Tf 50 {} Td ({t}) Tj ET ", 740 - 40 * k);
        }
        // (the first heading under the title stands over text of its own)
        c += "BT /F1 10 Tf 50 600 Td (The text under the first small heading, long enough to be a full line of it.) Tj ET ";
        let roles: Vec<String> = tagged(&c).into_iter().map(|t| t.0).collect();
        assert_eq!(roles, ["H1", "H1", "H1", "H2", "P", "H2", "H2", "H3", "H1", "P"]);
    }

    #[test]
    fn a_bold_line_that_names_a_numbered_section_is_a_heading() {
        let c = "BT /F1 16 Tf 50 760 Td (Application for a Permit) Tj ET \
                 BT /F2 10 Tf 50 720 Td (SECTION I: WHO YOU ARE) Tj ET BT /F1 10 Tf 50 700 Td (Write your name as it stands in your papers, and the names you had before.) Tj ET \
                 BT /F2 10 Tf 50 660 Td (Part 2. What you ask for) Tj ET BT /F1 10 Tf 50 640 Td (Section 12 of the law says what a permit is for, and who may ask for one.) Tj ET \
                 BT /F2 10 Tf 50 600 Td (Section leaders sign here) Tj ET BT /F2 10 Tf 50 560 Td (Part 3) Tj ET";
        let t = tagged(c);
        let roles: Vec<&str> = t.iter().map(|(r, _)| r.as_str()).collect();
        // (plain text that starts with such a word, bold words with no number, and a number with no name stay)
        assert_eq!(roles, ["H1", "H2", "P", "H2", "P", "P", "P"], "{t:?}");
    }

    #[test]
    fn large_lines_that_read_on_as_one_sentence_are_a_paragraph() {
        let mut c = String::from("BT /F1 10 Tf 50 760 Td (A paragraph of body text that is long enough to set the size of the page, as it has the most words in it.) Tj ET \
            BT /F1 10 Tf 50 748 Td (It has a second line too, so that the size of the body is the size of these lines and no other.) Tj ET \
            BT /F1 16 Tf 250 700 Td (NOTICE) Tj ET ");
        for (k, t) in ["THIS PAPER HAS BEEN COPIED FROM THE BEST", "COPY THAT THE OFFICE WAS GIVEN, THOUGH PARTS", "OF IT ARE HARD TO READ, SO THAT AS MUCH OF IT", "AS CAN BE READ IS THERE FOR ALL."].iter().enumerate() {
            c += &format!("BT /F1 16 Tf 60 {} Td ({t}) Tj ET ", 665 - 34 * k);
        }
        let t = tagged(&c);
        let roles: Vec<&str> = t.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(roles, ["P", "H1", "P"], "{t:?}");
        assert!(t[2].1.starts_with("THIS PAPER") && t[2].1.ends_with("FOR ALL."), "{t:?}");
    }

    #[test]
    fn larger_lines_under_the_title_that_head_nothing_are_paragraphs() {
        let body = "BT /F1 10 Tf 50 600 Td (The first section's text goes on for a full line and more, as a section's text does.) Tj ET \
            BT /F1 10 Tf 50 588 Td (It has a second line too, so that the page's own size is the size of these lines.) Tj ET ";
        // the title, the names of those who wrote it, where to write to them, and the first heading
        let c = format!("BT /F1 18 Tf 120 740 Td (A Study of Paper Forms) Tj ET BT /F1 13 Tf 150 700 Td (Ada Writer and Ben Author) Tj ET \
            BT /F1 10 Tf 170 680 Td (writers@example.org) Tj ET BT /F1 13 Tf 50 640 Td (Abstract) Tj ET {body}");
        let roles: Vec<String> = tagged(&c).into_iter().map(|t| t.0).collect();
        assert_eq!(roles, ["H1", "P", "P", "H2", "P"]);
        // a first heading right under the title, with its text, stays one
        let c = format!("BT /F1 18 Tf 120 740 Td (A Study of Paper Forms) Tj ET BT /F1 13 Tf 50 640 Td (Introduction) Tj ET {body}");
        let roles: Vec<String> = tagged(&c).into_iter().map(|t| t.0).collect();
        assert_eq!(roles, ["H1", "H2", "P"]);
    }

    #[test]
    fn a_heading_and_a_sentence_run_over_their_lines() {
        let body = "BT /F1 10 Tf 50 300 Td (A paragraph of body text that is long enough to set the size of the page, as it has the most words.) Tj ET ";
        let row = |size: i32, y: i32, t: &str| format!("BT /F1 {size} Tf 50 {y} Td ({t}) Tj ET ");
        // a heading of three lines, the last of them ending in a colon
        let t = tagged(&(body.to_string() + &row(14, 700, "Chart for the papers") + &row(14, 685, "of the first kind") + &row(14, 670, "and of the second:")));
        assert_eq!(t[0], ("H1".to_string(), "Chart for the papers of the first kind and of the second:".to_string()), "{t:?}");
        // whole sentences in larger letters are no headings
        let t = tagged(&(body.to_string() + &row(14, 700, "Every paper with a date on it must be in force.") + &row(14, 685, "Papers kept longer still count.")));
        assert_eq!(t.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["P", "P", "P"], "{t:?}");
        // a sentence that ends in a colon on its next line is one paragraph
        let t = tagged(&(row(10, 700, "You can send what you think of these times to us, and you can write") + &row(10, 688, "to:") + &row(10, 664, "The office of forms")));
        assert_eq!(t.len(), 2, "{t:?}");
    }

    #[test]
    fn a_sentence_goes_on_at_the_top_of_the_next_column() {
        let row = |x: i32, y: i32, t: &str| format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET ");
        let left: String = (0..8).map(|k| row(50, 700 - 12 * k, "The first column has lines of words that run on and on")).collect();
        let right: String = (0..8).map(|k| row(330, 700 - 12 * k, if k == 0 { "and they go on at the top of the second column." } else { "The second column has lines of its own to read." })).collect();
        let t = tagged(&(left.clone() + &right));
        assert!(t.iter().any(|(r, t)| r == "P" && t.contains("run on and on and they go on at the top")), "{t:?}");
        // a new sentence at the top of the second column starts its own paragraph
        let t = tagged(&(left + &right.replace("and they go on", "And they go on")));
        assert!(!t.iter().any(|(_, t)| t.contains("run on and on And they")), "{t:?}");
    }

    #[test]
    fn a_forms_name_at_the_foot_of_a_page_is_no_heading() {
        let body = "BT /F1 10 Tf 50 300 Td (A paragraph of body text that is long enough to set the size of the page, as it has the most words.) Tj ET ";
        let t = tagged(&(body.to_string() + "BT /F1 14 Tf 400 30 Td (Form 12 of 2026) Tj ET BT /F1 14 Tf 50 700 Td (Request for a Paper) Tj ET"));
        assert_eq!(t.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["H1", "P", "P"], "{t:?}");
    }

    #[test]
    fn a_bold_start_after_a_sentence_starts_a_paragraph() {
        let rows = |font: &str| format!("BT /F1 10 Tf 50 700 Td (The first paragraph ends its sentence on this line.) Tj ET \
            BT /{font} 10 Tf 50 688 Td (Line 3.) Tj ET BT /F1 10 Tf 90 688 Td (Enter the address that you have now.) Tj ET \
            BT /F1 10 Tf 50 676 Td (If you use a box at the post office, give its number.) Tj ET ");
        let t = tagged(&rows("F2"));
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[1].1.starts_with("Line 3.") && t[1].1.ends_with("give its number."), "{t:?}");
        assert_eq!(tagged(&rows("F1")).len(), 1);
        // the full stop after the bold words set in the plain letters that follow
        let stop = "BT /F1 10 Tf 50 700 Td (The first paragraph ends its sentence on this line.) Tj ET \
            BT /F2 10 Tf 50 688 Td (What is New) Tj ET BT /F1 10 Tf 112 688 Td (. The office mails each paper to your address.) Tj ET ";
        let t = tagged(stop);
        assert_eq!(t.len(), 2, "{t:?}");
        // a line all in bold that ends in a full stop, under the end of a sentence
        let whole = |font: &str| format!("BT /F1 10 Tf 50 700 Td (The first paragraph ends its sentence on this line.) Tj ET \
            BT /{font} 10 Tf 50 688 Td (Step 4.) Tj ET BT /F1 10 Tf 50 676 Td (Enter the address that you have now, as it stands in your papers.) Tj ET ");
        let t = tagged(&whole("F2"));
        assert!(t.len() == 2 && t[1].1.starts_with("Step 4."), "{t:?}");
        assert_eq!(tagged(&whole("F1")).len(), 1);
    }

    #[test]
    fn a_sentence_under_a_short_line_that_had_room_for_it_starts_a_paragraph() {
        let row = |y: i32, t: &str| format!("BT /F1 10 Tf 50 {y} Td ({t}) Tj ET ");
        let c = row(700, "If you have something to say about this form, you can write to:") + &row(680, "Office of Forms") + &row(668, "1111 Long Avenue") + &row(656, "Washington, DC 20224")
            + &row(644, "Do not send the form to this address. Instead, see where") + &row(632, "to file on this page.");
        let t = tagged(&c);
        assert_eq!(t.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>()[1..], ["Office of Forms 1111 Long Avenue Washington, DC 20224", "Do not send the form to this address. Instead, see where to file on this page."], "{t:?}");
        // a paragraph's lines that are full go on, whatever letter the next starts with
        let c = row(700, "The office reads each form that it gets and sends an answer to the") + &row(688, "Person who signed it. That takes about four weeks in most of the cases.");
        assert_eq!(tagged(&c).len(), 1);
    }

    #[test]
    fn a_bold_line_that_starts_with_a_sections_number_is_a_heading() {
        let body = |y: i32| format!("BT /F1 10 Tf 50 {y} Td (The text of the section runs on in the size of the page, line after line.) Tj ET ");
        let head = |font: &str, y: i32, t: &str| format!("BT /{font} 10 Tf 50 {y} Td ({t}) Tj ET ");
        let c = body(720) + &head("F2", 700, "3.2 Attention") + &body(688) + &head("F2", 668, "3.2.1 Scaled Attention") + &body(656) + &head("F1", 636, "3.3 Plain Words") + &body(624) + &head("F2", 604, "3.14 is a number that goes on.");
        let t = tagged(&c);
        let heads: Vec<(&str, &str)> = t.iter().filter(|(r, _)| r.starts_with('H')).map(|(r, t)| (r.as_str(), t.as_str())).collect();
        assert_eq!(heads, [("H1", "3.2 Attention"), ("H2", "3.2.1 Scaled Attention")], "{t:?}");
        assert_eq!(crate::contentlist::numbered_heading("3.2.1Scaled Dot-Product Attention"), Some("H4"));
        assert_eq!(crate::contentlist::numbered_heading("3 Model Architecture"), None);
        assert_eq!(crate::contentlist::numbered_heading("2.5 percent of them"), None);
    }

    #[test]
    fn a_short_bold_line_after_a_sentence_and_a_caption() {
        let row = |font: &str, y: i32, t: &str| format!("BT /{font} 10 Tf 50 {y} Td ({t}) Tj ET ");
        let c = row("F1", 700, "These gains come from the features and so from the learning.") + &row("F2", 688, "Second Set") + &row("F1", 676, "The second set of pictures has eighty kinds of things in it.");
        let t = tagged(&c);
        assert_eq!(t.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["These gains come from the features and so from the learning.", "Second Set", "The second set of pictures has eighty kinds of things in it."], "{t:?}");
        // a caption with bold words at the start of its second line stays one paragraph
        let c = row("F1", 700, "Figure 3. Two networks side by side. Left: the plain one with its layers.") + &row("F2", 688, "Right:") + &row("F1", 688, "         the one with shortcuts over its layers.");
        assert_eq!(tagged(&c).len(), 1, "{:?}", tagged(&c));
    }

    #[test]
    fn a_parts_bold_name_before_plain_words_is_its_heading() {
        let c = "BT /F1 10 Tf 50 720 Td (Some words stand over the first part of this page of the form.) Tj ET \
            BT /F2 10 Tf 50 700 Td (Section 1. Who You Are:) Tj ET BT /F1 10 Tf 170 700 Td (You must fill in and sign this part on your first day.) Tj ET \
            BT /F2 10 Tf 50 680 Td (Note:) Tj ET BT /F1 10 Tf 80 680 Td (You may be asked to show a document with your name on it.) Tj ET ";
        let t = tagged(c);
        // (the page's only heading: its first level)
        assert_eq!(t[1..], [("H1".to_string(), "Section 1. Who You Are:".to_string()), ("P".to_string(), "You must fill in and sign this part on your first day.".to_string()), ("P".to_string(), "Note: You may be asked to show a document with your name on it.".to_string())], "{t:?}");
    }

    #[test]
    fn leader_dots_are_no_text_to_read() {
        let c = "BT /F1 10 Tf 50 700 Td (Wages from the first form) Tj ET BT /F1 10 Tf 200 700 Td (. . . . . . . .) Tj ET BT /F1 10 Tf 300 700 Td (1a) Tj ET \
            BT /F1 10 Tf 50 680 Td (It ends here) Tj ET BT /F1 10 Tf 112 680 Td (.) Tj ET ";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        d.one_step(tag_text);
        let t: Vec<String> = d.tree.order.iter().skip(1).map(|i| d.full_text(*i).split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        // (one full stop drawn by itself stays)
        assert_eq!(t, ["Wages from the first form 1a It ends here ."], "{t:?}");
        assert!(d.content[0].items.iter().any(|it| it.in_artifact && it.text.contains(". . .")), "the dots are an artifact");
        assert!(d.content[0].items.iter().filter(|it| !it.text.trim().is_empty()).all(|it| it.in_artifact || it.mcid.is_some()), "nothing is left untagged");
    }

    #[test]
    fn a_notes_raised_number_or_star_starts_a_paragraph() {
        let note = |y: i32, mark: &str, size: i32, t: &str| format!("BT /F1 {size} Tf 50 {y} Td ({mark}) Tj ET BT /F1 8 Tf 60 {} Td ({t}) Tj ET ", y - if size < 8 { 3 } else { 0 });
        let c = "BT /F1 10 Tf 50 700 Td (The text of the page stands over the notes, and they are set smaller than it.) Tj ET ".to_string()
            + &note(660, "1", 5, "See the other form and what it says about this.") + &note(651, "2", 5, "However, these payments are not exempt.") + &note(642, "*", 8, "Note: The one who grants it must give a form too.");
        let t = tagged(&c);
        assert_eq!(t.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>()[1..], ["1 See the other form and what it says about this.", "2 However, these payments are not exempt.", "* Note: The one who grants it must give a form too."], "{t:?}");
        // a number in the text's own size at a line's start goes on
        let c = "BT /F1 8 Tf 50 700 Td (The office counted the forms that came in over the year.) Tj ET BT /F1 8 Tf 50 691 Td (12) Tj ET BT /F1 8 Tf 62 691 Td (Thousand of them were late.) Tj ET ";
        assert_eq!(tagged(c).len(), 1, "{:?}", tagged(c));
    }

    #[test]
    fn a_sentence_goes_on_past_a_caption_at_the_top_of_the_next_column() {
        let row = |x: i32, y: i32, t: &str| format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET ");
        let left: String = (0..8).map(|k| row(50, 700 - 12 * k, "The first column has lines of words that run on and on")).collect();
        let right: String = row(330, 700, "Figure 5. A picture of the two blocks.") + &(0..7).map(|k| row(330, 670 - 12 * k, if k == 0 { "and they go on under the picture in this column." } else { "The second column has lines of its own to read." })).collect::<String>();
        let t = tagged(&(left + &right));
        let at = |w: &str| t.iter().position(|(_, t)| t.contains(w)).unwrap();
        assert!(t.iter().any(|(r, t)| r == "P" && t.contains("run on and on and they go on under")), "{t:?}");
        assert!(at("Figure 5.") > at("and they go on under"), "{t:?}");
    }

    #[test]
    fn words_in_brackets_over_two_lines_are_one_paragraph() {
        let c = |open: &str| format!("BT /F1 10 Tf 50 720 Td (The body of this page is set in letters of this size, line after line.) Tj ET \
            BT /F1 10 Tf 50 708 Td (It goes on for a second line so that the page has a size of its own.) Tj ET \
            BT /F2 13 Tf 60 680 Td ({open}Send this page with the form if you have more to add.) Tj ET \
            BT /F2 13 Tf 60 665 Td (If you need more room, make copies of this page to send.\\)) Tj ET ");
        let t = tagged(&c("\\("));
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[1].1.starts_with("(Send this page") && t[1].1.ends_with("to send.)"), "{t:?}");
        assert_eq!(tagged(&c("")).len(), 3);
    }

    #[test]
    fn bold_first_words_are_the_title_where_no_text_is_larger() {
        let page = |font: &str| format!("BT /{font} 10 Tf 150 740 Td (Request for a Copy of a Paper) Tj ET \
            BT /F1 10 Tf 50 700 Td (Fill in each line of this form and send it to the office.) Tj ET BT /F1 10 Tf 50 660 Td (Thank you for your request.) Tj ET ");
        let roles = |c: &str| tagged(c).into_iter().map(|t| t.0).collect::<Vec<_>>();
        assert_eq!(roles(&page("F2")), ["H1", "P", "P"]);
        assert_eq!(roles(&page("F1")), ["P", "P", "P"]);
    }

    #[test]
    fn a_line_set_in_after_a_sentence_starts_a_paragraph() {
        let rows = |x: [i32; 4]| ["The first paragraph has a line of words that runs on", "and it ends here.", "The second one starts set in from the margin and has", "a second line."].iter().zip(x).enumerate()
            .map(|(k, (t, x))| format!("BT /F1 10 Tf {x} {} Td ({t}) Tj ET ", 700 - 12 * k)).collect::<String>();
        assert_eq!(tagged(&rows([60, 50, 60, 50])).len(), 2);
        assert_eq!(tagged(&rows([50, 50, 50, 50])).len(), 1);
    }

    #[test]
    fn a_line_drawn_across_parts_the_rows_of_a_form() {
        let row = |y: i32, t: &str| format!("BT /F1 10 Tf 50 {y} Td ({t}) Tj ET ");
        let text = row(700, "What is the occupation of the person who asks for this") + &row(688, "What was the occupation before that, if there was any at all");
        assert_eq!(tagged(&text).len(), 1);
        let t = tagged(&(text.clone() + "40 697 m 570 697 l S"));
        assert_eq!(t.len(), 2, "{t:?}");
    }

    #[test]
    fn a_text_object_in_two_columns_is_tagged_a_column_at_a_time() {
        // as LaTeX writes it: one text object for a title across the page and two columns
        let c = "BT /F1 20 Tf 1 0 0 1 60 760 Tm (A Title That Runs Across The Whole Page) Tj \
                 /F1 10 Tf 1 0 0 1 50 700 Tm (Left column line one) Tj 1 0 0 1 50 688 Tm (left column line two) Tj 1 0 0 1 50 676 Tm (left column line three.) Tj \
                 1 0 0 1 330 700 Tm (Right column line one) Tj 1 0 0 1 330 688 Tm (right column line two) Tj 1 0 0 1 330 676 Tm (right column line three.) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let msg = d.one_step(tag_text);
        assert!(msg.starts_with("Tagged the text on 1 pages: 3 tags (1 headings, 2 paragraphs)"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let roles: Vec<(String, String)> = d.tree.order.iter().skip(1).map(|i| (d.tree.nodes[i].role().to_string(), d.full_text(*i).split_whitespace().collect::<Vec<_>>().join(" "))).collect();
        assert_eq!(roles, vec![
            ("H1".to_string(), "A Title That Runs Across The Whole Page".to_string()),
            ("P".to_string(), "Left column line one left column line two left column line three.".to_string()),
            ("P".to_string(), "Right column line one right column line two right column line three.".to_string()),
        ]);
        let pc = &d.content[0];
        assert!(pc.items.iter().filter(|i| i.kind == Kind::Text).all(|i| i.mcid.is_some()), "every line tagged");
    }

    #[test]
    fn text_marked_for_tags_that_are_gone_is_tagged_again() {
        let c = "/P <</MCID 0>> BDC BT /F1 11 Tf 50 720 Td (First words.) Tj ET EMC \
                 /Span <</MCID 1 /Lang (de)>> BDC BT /F1 11 Tf 50 680 Td (Zweite Worte.) Tj ET EMC";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let msg = d.one_step(tag_text);
        assert!(msg.starts_with("Tagged the text on 1 pages: 2 tags"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let texts: Vec<String> = d.tree.order.iter().skip(1).map(|i| d.full_text(*i).trim().to_string()).collect();
        assert_eq!(texts, ["First words.", "Zweite Worte."]);
        let second = d.content[0].items.iter().find(|i| i.text.contains("Zweite")).unwrap();
        assert_eq!(second.lang.as_deref(), Some("de"), "the mark's language stays");
    }

    /// The tags under the document's, indented, each with its text.
    fn outline(d: &PdfDoc) -> Vec<String> {
        d.tree.order.iter().skip(1).map(|i| {
            let n = &d.tree.nodes[i];
            let leaf = n.elem_kids().next().is_none();
            let text = if leaf { d.full_text(*i).split_whitespace().collect::<Vec<_>>().join(" ") } else { String::new() };
            format!("{}{} {text}", " ".repeat(n.depth.saturating_sub(1)), n.role()).trim_end().to_string()
        }).collect()
    }

    #[test]
    fn a_forms_boxes_are_read_one_after_another() {
        // a statement beside a question, line by line at different heights, in a box each; under
        // them two labels in a row
        let text = |x: i32, y: i32, t: &str| format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET ");
        let c = [
            text(50, 700, "I am aware that the law"), text(50, 688, "provides for a fine for"), text(50, 676, "false statements."),
            text(230, 698, "Check one of these to say who you are:"), text(230, 680, "I am a citizen of the country"),
            "40 670 m 560 670 l S 40 640 m 560 640 l S 220 640 m 220 715 l S ".into(),
            text(50, 655, "First name"), text(230, 655, "Last name"),
        ].concat();
        let t: Vec<(String, String)> = tagged(&c).into_iter().map(|(r, t)| (r, t.split_whitespace().collect::<Vec<_>>().join(" "))).collect();
        let t: Vec<&str> = t.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(t, ["I am aware that the law provides for a fine for false statements.", "Check one of these to say who you are:", "I am a citizen of the country", "First name", "Last name"]);
    }

    /// A line of words at the places given, 10 points high.
    fn words_at(words: &[(f64, &str)]) -> Line {
        let pieces: Vec<Piece> = words.iter().enumerate().map(|(k, (x, t))| Piece { op: k, item: k, hint: None, col: 0, bbox: [*x, 100.0, x + 5.0 * t.len() as f64, 110.0], size: 10.0, blank: false, bold: false, link: None, text: t.to_string() }).collect();
        Line::new(0, 110.0, 100.0, 10.0, pieces)
    }
    fn apart(l: Line, ticks: &[(f64, bool)], fields: &[[f64; 4]]) -> Vec<String> {
        come_apart(l, ticks, &[], fields).iter().map(|l| l.pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn the_words_beside_each_box_to_tick_stand_apart() {
        let row = words_at(&[(50.0, "3c"), (70.0, "Check if"), (125.0, "1"), (145.0, "Line 3a"), (200.0, "2"), (220.0, "Line 3b")]);
        assert_eq!(apart(row, &[(138.0, true), (213.0, true)], &[]), ["3c Check if", "1 Line 3a", "2 Line 3b"]);
        // the number of the last box, with only a line to write on after the box
        let row = words_at(&[(50.0, "4c"), (70.0, "Check if"), (125.0, "1"), (145.0, "Rollover"), (200.0, "2"), (220.0, "QCD"), (260.0, "3")]);
        assert_eq!(apart(row, &[(138.0, true), (213.0, true), (273.0, true)], &[]), ["4c Check if", "1 Rollover", "2 QCD", "3"]);
        // the row's number again after its box is no answer
        let row = words_at(&[(50.0, "35a"), (75.0, "Check here"), (160.0, "35a")]);
        assert_eq!(apart(row, &[(145.0, true)], &[]), ["35a Check here 35a"]);
    }

    #[test]
    fn labels_over_their_own_fields_stand_apart() {
        let labels = [(50.0, "City"), (74.0, "State")];
        let fields = [[50.0, 80.0, 72.0, 98.0], [74.0, 80.0, 120.0, 98.0]];
        assert_eq!(apart(words_at(&labels), &[], &fields), ["City", "State"]);
        assert_eq!(apart(words_at(&labels), &[], &fields[..1]), ["City State"]);
    }

    #[test]
    fn a_numbered_row_starts_with_its_number_and_a_gap() {
        assert!(words_at(&[(50.0, "1"), (56.0, "a"), (80.0, "Total amount")]).numbered_row());
        assert!(!words_at(&[(50.0, "20"), (62.0, "days")]).numbered_row());
    }

    #[test]
    fn a_cells_lines_are_read_from_the_top() {
        // drawn in this order: both bullets, the second item, then the first
        let at = [(204.0, 306.0, "•"), (204.0, 281.0, "•"), (214.0, 281.0, "INCREASE:"), (209.0, 273.0, "for this issue"), (214.0, 306.0, "NEW:"), (210.0, 298.0, "issue before."), (240.0, 306.0, "never claimed")];
        let pieces: Vec<Piece> = at.iter().enumerate().map(|(k, (x, y, t))| Piece { op: k, item: k, hint: None, col: 0, bbox: [*x, *y, x + 5.0 * t.len() as f64, y + 9.5], size: 9.0, blank: false, bold: false, link: None, text: t.to_string() }).collect();
        let read: Vec<String> = rows_of(&pieces.iter().collect::<Vec<_>>()).iter().map(|r| r.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")).collect();
        assert_eq!(read, ["• NEW: never claimed", "issue before.", "• INCREASE:", "for this issue"]);
    }

    #[test]
    fn dashes_and_slashes_that_only_draw_a_rule_have_nothing_to_read() {
        for t in ["-- -- -- ---- -- →", "/ /", "/      /", "____", "– –", "–"] {
            assert!(rules_only(t), "{t}");
        }
        for t in ["-", "/", "", "  ", "a / b", "1-2", "$", "- 5", "N/A", "→ 7"] {
            assert!(!rules_only(t), "{t}");
        }
    }

    #[test]
    fn a_rows_number_before_its_amount_stays_with_the_row() {
        assert_eq!(apart(words_at(&[(50.0, "f"), (65.0, "Enter:"), (480.0, "3f"), (500.0, "$")]), &[], &[]), ["f Enter: 3f $"]);
        assert_eq!(apart(words_at(&[(50.0, "First name"), (480.0, "Last name")]), &[], &[]), ["First name", "Last name"]);
    }

    #[test]
    fn labels_with_their_boxes_under_them_stand_apart() {
        let boxes = [[50.0, 84.0, 60.0, 94.0], [71.0, 84.0, 81.0, 94.0]];
        assert_eq!(apart(words_at(&[(50.0, "Apt."), (71.0, "Ste.")]), &[], &boxes), ["Apt.", "Ste."]);
        assert_eq!(apart(words_at(&[(50.0, "Apt."), (71.0, "Ste.")]), &[], &[]), ["Apt. Ste."]);
    }

    #[test]
    fn a_new_sentence_after_a_gap_in_an_item_is_a_paragraph_in_it() {
        let text = |x: i32, y: i32, t: &str| format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET ");
        let c = text(50, 700, "1. A card from the office, unless it") + &text(61, 688, "says one of these things") + &text(61, 670, "For examples, see the handbook and") + &text(61, 658, "what it says of cards.")
            + &text(50, 640, "2. A record of birth from a town or") + &text(61, 628, "county with its seal.");
        let t: Vec<(String, String)> = tagged(&c).into_iter().filter(|(r, _)| !matches!(r.as_str(), "L" | "LI")).collect();
        let t: Vec<(&str, &str)> = t.iter().map(|(r, t)| (r.as_str(), t.as_str())).collect();
        // (the item's text holds its paragraph)
        assert_eq!(t, [("Lbl", "1."), ("LBody", "A card from the office, unless it says one of these things For examples, see the handbook and what it says of cards."), ("P", "For examples, see the handbook and what it says of cards."),
            ("Lbl", "2."), ("LBody", "A record of birth from a town or county with its seal.")]);
    }

    #[test]
    fn an_items_answers_are_paragraphs_of_their_own() {
        // "1. Are you working? / If No, go on.  [ ] Yes  [ ] No", then a second question like it
        let text = |x: i32, y: i32, t: &str| format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET ");
        let mut c = String::new();
        for (n, y) in [(1, 700), (2, 660)] {
            c += &text(50, y, &format!("{n}. Are you working at the moment?"));
            c += &text(61, y - 12, "If No, go on with the next.");
            for (x, t) in [(400, "Yes"), (450, "No")] {
                c += &format!("{} {} 10 10 re S ", x - 14, y - 14);
                c += &text(x, y - 12, t);
            }
        }
        let t: Vec<(String, String)> = tagged(&c).into_iter().filter(|(r, _)| !matches!(r.as_str(), "L" | "LI")).map(|(r, t)| (r, t.trim().to_string())).collect();
        let t: Vec<(&str, &str)> = t.iter().map(|(r, t)| (r.as_str(), t.as_str())).collect();
        // (the item's text holds its answers)
        let body = "Are you working at the moment? If No, go on with the next. Yes No";
        assert_eq!(t, [("Lbl", "1."), ("LBody", body), ("P", "Yes"), ("P", "No"), ("Lbl", "2."), ("LBody", body), ("P", "Yes"), ("P", "No")]);
    }

    #[test]
    fn bullets_and_numbers_become_lists() {
        let c = "BT /F1 11 Tf 50 720 Td (Bring with you:) Tj ET \
                 BT /F1 11 Tf 60 704 Td (1. a pen,) Tj ET BT /F1 11 Tf 60 690 Td (2. your card:) Tj ET \
                 BT /F1 11 Tf 80 676 Td (\\225 the blue one, or) Tj ET BT /F1 11 Tf 80 662 Td (\\225 the green one.) Tj ET \
                 BT /F1 11 Tf 50 630 Td (Thank you.) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let msg = d.one_step(tag_text);
        assert!(msg.contains("2 lists made"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        assert_eq!(outline(&d), [
            "P Bring with you:", "L",
            " LI", "  Lbl 1.", "  LBody a pen,",
            " LI", "  Lbl 2.", "  LBody", "   L",
            "    LI", "     Lbl \u{2022}", "     LBody the blue one, or",
            "    LI", "     Lbl \u{2022}", "     LBody the green one.",
            "P Thank you.",
        ].map(str::to_string));
        let kinds: Vec<String> = d.tree.order.iter().filter(|i| d.tree.nodes[i].role() == "L").filter_map(|i| d.attr(*i, "List", b"ListNumbering").and_then(|o| name_of(&o))).collect();
        assert_eq!(kinds, ["Decimal", "Disc"]);
    }

    #[test]
    fn a_links_text_goes_in_its_link_tag() {
        // one operator draws the whole line; the link is over two words of it
        let c = "BT /F1 10 Tf 50 720 Td (Read the manual first.) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let glyphs = crate::content::glyphs(&d.doc, d.pages[0]).into_values().next().unwrap();
        let edge = |k: usize| (glyphs[k - 1].mid.0 + glyphs[k].mid.0) / 2.0;
        let (x0, x1) = (edge(5), edge(15));
        let mut a = Dictionary::new();
        a.set("S", name_obj("URI"));
        a.set("URI", Object::string_literal("https://example.org"));
        let mut link = Dictionary::new();
        link.set("Type", name_obj("Annot"));
        link.set("Subtype", name_obj("Link"));
        link.set("Rect", Object::Array(vec![Object::Real(x0 as f32), 716.into(), Object::Real(x1 as f32), 730.into()]));
        link.set("A", Object::Dictionary(a));
        let link = d.doc.add_object(Object::Dictionary(link));
        let page = d.pages[0];
        d.doc.get_dictionary_mut(page).unwrap().set("Annots", Object::Array(vec![Object::Reference(link)]));
        let msg = d.one_step(tag_text);
        assert!(msg.contains("1 link put in"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let of = |role: &str| d.tree.order.iter().find(|i| d.tree.nodes[i].role() == role).map(|i| d.full_text(*i).split_whitespace().collect::<Vec<_>>().join(" "));
        assert_eq!(of("Link").as_deref(), Some("the manual"));
        assert_eq!(of("P").as_deref(), Some("Read the manual first."));
    }

    #[test]
    fn a_ruled_table_gets_its_header_cells_and_spans() {
        let text = |x: i32, y: i32, t: &str| format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET ");
        let line = |y: i32| format!("50 {y} m 400 {y} l S ");
        let c = [
            line(700), text(50, 688, "Model"), text(212, 688, "BLEU"), "180 684 m 262 684 l S ".into(), text(180, 672, "EN-DE"), text(232, 672, "EN-FR"), line(668),
            text(50, 656, "ByteNet"), text(180, 656, "23.75"), text(50, 644, "GNMT"), text(180, 644, "24.6"), text(232, 644, "39.92"), line(640),
            text(50, 600, "Words after the table."),
        ].concat();
        let mut d = crate::measure::build(&[&c], None, Some("en-US"));
        let msg = d.one_step(tag_text);
        assert!(msg.contains("1 table made"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        assert_eq!(outline(&d), [
            "Table", " TR", "  TH Model", "  TH BLEU", " TR", "  TH EN-DE", "  TH EN-FR",
            " TR", "  TH ByteNet", "  TD 23.75", "  TD", " TR", "  TH GNMT", "  TD 24.6", "  TD 39.92", "P Words after the table.",
        ].map(str::to_string));
        let cell = |t: &str| *d.tree.order.iter().find(|i| d.tree.nodes[i].role() == "TH" && d.full_text(**i).trim() == t).unwrap();
        assert_eq!(d.attr(cell("Model"), "Table", b"RowSpan").and_then(|o| o.as_i64().ok()), Some(2));
        assert_eq!(d.attr(cell("BLEU"), "Table", b"ColSpan").and_then(|o| o.as_i64().ok()), Some(2));
        assert_eq!(d.attr(cell("EN-FR"), "Table", b"Scope").and_then(|o| name_of(&o)).as_deref(), Some("Column"));
        let issues = crate::checks::run(&d, Default::default()).issues;
        assert!(!issues.iter().any(|i| i.msg.contains("able") && i.msg.contains("regular")), "{:?}", issues.iter().map(|i| &i.msg).collect::<Vec<_>>());
    }

    #[test]
    fn a_stamp_set_sideways_is_no_heading() {
        // arXiv's stamp: large text turned a quarter, beside the first column
        let c = "BT /F1 20 Tf 0 1 -1 0 30 300 Tm (arXiv:1512.03385v1 [cs.CV] 10 Dec 2015) Tj ET \
                 BT /F1 14 Tf 1 0 0 1 60 760 Tm (The Title) Tj ET \
                 BT /F1 10 Tf 1 0 0 1 60 700 Tm (Body text one) Tj ET BT /F1 10 Tf 1 0 0 1 60 688 Tm (body text two.) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        d.one_step(tag_text);
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let roles: Vec<String> = d.tree.order.iter().skip(1).map(|i| d.tree.nodes[i].role().to_string()).collect();
        assert_eq!(roles, vec!["H1", "P"]);
        let stamp = d.content[0].items.iter().find(|i| i.text.starts_with("arXiv")).unwrap();
        assert!(stamp.in_artifact, "the stamp is an artifact");
    }

    #[test]
    fn a_table_row_is_not_joined_and_lines_get_their_spaces() {
        // a paragraph over two lines with no space at the break, then a table's rows right under it
        // (its columns line up; "Bed" and "Crop" are closer than Insert Spaces' widest space)
        let c = "BT /F1 10 Tf 50 700 Td (The table lists when each bed was) Tj ET BT /F1 10 Tf 50 688 Td (planted and harvested.) Tj ET \
                 BT /F1 10 Tf 50 674 Td (Bed) Tj ET BT /F1 10 Tf 100 674 Td (Crop) Tj ET BT /F1 10 Tf 175 674 Td (Planted) Tj ET \
                 BT /F1 10 Tf 50 662 Td (North) Tj ET BT /F1 10 Tf 100 662 Td (Tomatoes) Tj ET BT /F1 10 Tf 175 662 Td (April 2) Tj ET \
                 BT /F1 10 Tf 50 650 Td (South) Tj ET BT /F1 10 Tf 100 650 Td (Beans) Tj ET BT /F1 10 Tf 175 650 Td (April 9) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let before = crate::checks::run(&d, Default::default());
        assert!(!before.issues.iter().any(|i| i.check == "Words run together"), "untagged text isn't counted");
        let msg = d.one_step(tag_text);
        assert!(msg.contains("spaces inserted"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        // the paragraph, then a table: its first row column headers
        let root = d.tree.roots[0];
        let top: Vec<lopdf::ObjectId> = d.tree.nodes[&root].elem_kids().collect();
        assert_eq!(top.iter().map(|k| d.tree.nodes[k].role()).collect::<Vec<_>>(), vec!["P", "Table"]);
        assert_eq!(d.full_text(top[0]).split_whitespace().collect::<Vec<_>>().join(" "), "The table lists when each bed was planted and harvested.");
        let grid: Vec<Vec<String>> = d.tree.nodes[&top[1]].elem_kids().map(|tr| d.tree.nodes[&tr].elem_kids().map(|c| format!("{} {}", d.tree.nodes[&c].role(), d.full_text(c).trim())).collect()).collect();
        assert_eq!(grid, vec![vec!["TH Bed", "TH Crop", "TH Planted"], vec!["TD North", "TD Tomatoes", "TD April 2"], vec!["TD South", "TD Beans", "TD April 9"]]);
        assert!(msg.contains("1 table made"), "{msg}");
        // the strings themselves carry the space at the line break, as a PDF reader reads them
        let strings: String = d.content[0].items.iter().map(|i| i.text.clone()).collect::<Vec<_>>().join("|");
        assert!(strings.contains("was |") || strings.contains("was|  ") || strings.contains("was "), "{strings}");
        let r = crate::checks::run(&d, Default::default());
        assert!(!r.issues.iter().any(|i| i.check == "Words run together"), "{:?}", r.issues.iter().filter(|i| i.check == "Words run together").map(|i| &i.msg).collect::<Vec<_>>());
    }

    #[test]
    fn the_checker_tells_of_words_run_together() {
        // two tagged lines of one paragraph with no space at the break
        let c = "/P <</MCID 0>> BDC BT /F1 10 Tf 50 700 Td (what we planted) Tj ET BT /F1 10 Tf 50 688 Td (and what grew.) Tj ET EMC";
        let mut d = crate::measure::build(&[c], Some(vec![crate::measure::el("Document", vec![crate::measure::mc("P", 0, 0)])]), Some("en-US"));
        let r = crate::checks::run(&d, Default::default());
        let found: Vec<&str> = r.issues.iter().filter(|i| i.check == "Words run together").map(|i| i.msg.as_str()).collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("1 places"), "{found:?}");
        crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default());
        let r = crate::checks::run(&d, Default::default());
        assert!(!r.issues.iter().any(|i| i.check == "Words run together"));
    }
}