//! Tag Text Automatically (a TagCraft addition): for PDFs that have real text but no tags
//! (typical of "Save as PDF" from a word processor without accessibility options), every
//! untagged piece of text is given a tag: lines are found from the text's positions (a column
//! at a time on two-column pages, as the Content list finds them), neighbouring lines of the
//! same size make one paragraph (P), and each line takes the Content list's suggestion: larger
//! text a heading (H1, H2, H3 by size), and page numbers, running headers and footers and text
//! set sideways in the margin an artifact. Untagged text that is only blank space (filler such
//! as the lines of a form) becomes an artifact too. Pictures and drawings (charts, with the
//! words in them) are left to be tagged as figures.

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
    col: u8,
    bbox: [f64; 4],
    size: f64,
    blank: bool,
    text: String,
}

impl Piece {
    /// Blank filler (a long run of spaces, as forms draw their writing lines), not a word space.
    fn filler(&self) -> bool {
        self.blank && (self.bbox[2] - self.bbox[0]) > 1.5 * self.size.max(1.0)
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
    col: u8,
    /// A part of a line with wide gaps in it (a table's row): read on its own, never joined.
    cell: bool,
    /// A table's cell: its table, row and column on the page.
    table: Option<(usize, usize, usize)>,
    pieces: Vec<Piece>,
    top: f64,
    bottom: f64,
    size: f64,
}

/// Untagged text pieces of a page, in reading order (top to bottom, left to right; on a page in
/// two columns, the left column before the right between anything set across both), as lines.
fn lines_of(d: &PdfDoc, page: usize, list: &Listing) -> Vec<Line> {
    let pb = list.boxes[page];
    let texts: Vec<&crate::contentlist::Entry> = list.pages[page].iter().filter(|e| e.what == crate::contentlist::What::Text).collect();
    let boxes: Vec<[f64; 4]> = texts.iter().map(|e| e.bbox).collect();
    let gutter = crate::contentlist::gutter(&boxes, &pb);
    // a drawing's words are its own (it is tagged as a Figure, with alternative text)
    let drawn: std::collections::HashSet<usize> = crate::contentlist::drawings(&d.content[page], &pb).into_iter().flatten().collect();
    let hints: std::collections::HashMap<usize, Suggest> = texts.iter().filter(|e| e.state.untagged()).flat_map(|e| {
        let s = list.suggest(e).0;
        e.items.iter().map(move |i| (*i, s))
    }).collect();
    let col_of = |b: &[f64; 4]| match gutter {
        Some(g) if b[2] <= g => 1,
        Some(g) if b[0] >= g => 2,
        _ => 0,
    };
    let mut pieces: Vec<Piece> = d.content[page]
        .items
        .iter()
        .enumerate()
        .filter(|(i, it)| it.kind == Kind::Text && it.mcid.is_none() && !it.in_artifact && it.ops.is_some() && !drawn.contains(i))
        .map(|(i, it)| Piece { op: it.ops.unwrap().0, item: i, hint: hints.get(&i).copied(), col: col_of(&it.bbox), bbox: it.bbox, size: it.font_size, blank: it.text.chars().all(|c| c.is_whitespace() || c == '\u{a0}'), text: it.text.clone() })
        .collect();
    pieces.sort_by(|a, b| b.bbox[3].partial_cmp(&a.bbox[3]).unwrap_or(std::cmp::Ordering::Equal));
    // a piece at the height of one set across the columns is in that line
    let across: Vec<[f64; 4]> = pieces.iter().filter(|p| p.col == 0).map(|p| p.bbox).collect();
    for p in pieces.iter_mut().filter(|p| p.col != 0) {
        let h = p.bbox[3] - p.bbox[1];
        if across.iter().any(|b| p.bbox[3].min(b[3]) - p.bbox[1].max(b[1]) > 0.5 * h.min(b[3] - b[1]).max(0.1)) {
            p.col = 0;
        }
    }
    // what the Content list takes for an artifact (a page number, a running header or footer, a
    // stamp set sideways) is a line of its own with nothing to read, and becomes an artifact
    let (sideways, pieces): (Vec<Piece>, Vec<Piece>) = pieces.into_iter().partition(|p| p.sideways() || p.hint == Some(Suggest::Artifact));
    let stamps: Vec<Line> = sideways.into_iter().map(|mut p| {
        p.blank = true;
        Line { id: 0, cell: false, table: None, col: 9, top: p.bbox[3], bottom: p.bbox[1], size: 0.0, pieces: vec![p] }
    }).collect();
    let mut lines: Vec<Line> = vec![];
    for p in pieces {
        // the same line: the pieces overlap by at least half the smaller height
        let h = p.bbox[3] - p.bbox[1];
        let found = lines.iter_mut().find(|l| {
            l.col == p.col && {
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
                lines.push(Line { id: 0, cell: false, table: None, col: p.col, top: p.bbox[3], bottom: p.bbox[1], size, pieces: vec![p] });
            }
        }
    }
    for l in lines.iter_mut() {
        l.pieces.sort_by(|a, b| a.bbox[0].partial_cmp(&b.bbox[0]).unwrap_or(std::cmp::Ordering::Equal));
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
        for p in l.pieces.iter().filter(|p| !p.blank) {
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
            split.push(Line { id: 0, cell, table: None, col: l.col, top: l.top, bottom: l.bottom, size: l.size, pieces: ps });
        }
    }
    let mut lines = split;
    lines.sort_by(|a, b| b.top.partial_cmp(&a.top).unwrap_or(std::cmp::Ordering::Equal));
    if gutter.is_some() {
        // bands between lines set across both columns: the left column, the right, then the
        // line across
        let mut out: Vec<Line> = Vec::with_capacity(lines.len());
        let mut rest = lines;
        loop {
            let wide = rest.iter().position(|l| l.col == 0);
            let floor = wide.map(|w| rest[w].top).unwrap_or(f64::MIN);
            for side in [1, 2] {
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
    lines.extend(stamps);
    for (i, l) in lines.iter_mut().enumerate() {
        l.id = i;
    }
    lines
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

/// Tags every untagged text of every page. Returns the message for the status bar.
/// A page's tables, among its lines in reading order: a run of a table's rows (lines split
/// into cells), with the line just above as its header row when it sits close, is short and
/// spreads across two columns or more, laid out again as cells. The columns are the stretches
/// the rows' text covers, split where a gap wider than the text's height runs down through
/// every row (as the Content list's T finds them, so right-aligned numbers fall in their
/// column). A run is a table only when it surely is one: three rows split into cells or more,
/// two columns or more, every cell short (six words, 40 characters at most), no more than a
/// third of the cells empty, and fewer than a quarter of them starting with a little word
/// ("and", "the", "of"): prose whose gaps happen to line up has long parts, holes and little
/// words. Its first row is column headers unless it holds numbers and isn't bold. A run that is no table has each line's parts put back together, to be read as
/// prose. Returns the lines (each cell a line of its own, `table` set) and, for each table, its
/// rows, columns and whether it has a header row.
fn find_tables(d: &PdfDoc, page: usize, lines: Vec<Line>) -> (Vec<Line>, Vec<(usize, usize, bool)>) {
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    let mut tables: Vec<(usize, usize, bool)> = vec![];
    let n = lines.len();
    let mut k = 0;
    let lines: Vec<Option<Line>> = lines.into_iter().map(Some).collect();
    let mut lines = lines;
    while k < n {
        let is_cell = |l: &Option<Line>| l.as_ref().is_some_and(|l| l.cell);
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
            .and_then(|h| table_cells(d, page, Some(h), &rows, size, t).map(|f| (f, true)))
            .or_else(|| table_cells(d, page, None, &rows, size, t).map(|f| (f, false)))
            .map(|((made, nr, nc, header), had_head)| (made, nr, nc, header, had_head));
        match found {
            Some((made, nr, nc, header, had_head)) => {
                if had_head {
                    out.pop();
                }
                out.extend(made);
                tables.push((nr, nc, header));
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
                out.extend(whole);
            }
        }
        k = end + 1;
    }
    for (i, l) in out.iter_mut().enumerate() {
        l.id = i;
    }
    (out, tables)
}

/// A run of table rows (and maybe a header line above) laid out as cells, when it surely is a
/// table (see `find_tables`): the cells as lines, the rows, the columns and whether the first
/// row is column headers. `t` is the table's number on the page.
fn table_cells(d: &PdfDoc, page: usize, head: Option<&Line>, rows: &[Vec<&Line>], size: f64, t: usize) -> Option<(Vec<Line>, usize, usize, bool)> {
    let mut grid_rows: Vec<Vec<&Piece>> = vec![];
    if let Some(h) = head {
        grid_rows.push(h.pieces.iter().filter(|p| !p.blank).collect());
    }
    for r in rows {
        grid_rows.push(r.iter().flat_map(|l| l.pieces.iter().filter(|p| !p.blank)).collect());
    }
    // columns: what the rows cover, joined where less than the text's height apart
    let mut spans: Vec<(f64, f64)> = grid_rows.iter().flatten().map(|p| (p.bbox[0], p.bbox[2])).collect();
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
    // a cell that is a number: mostly digits and the signs around them ("28.07", "2.5M", "$40"),
    // not a word with a digit in it ("top-1 err.")
    let number = |t: &str| {
        let chars: Vec<char> = t.chars().filter(|c| !c.is_whitespace()).collect();
        let digits = chars.iter().filter(|c| c.is_ascii_digit()).count();
        let signs = chars.iter().filter(|c| ".,%$€£+-–×·()/±".contains(**c)).count();
        digits > 0 && (digits + signs) * 2 >= chars.len()
    };
    let numbers = |r: &Vec<Vec<&Piece>>| r.iter().any(|c| number(&text(c)));
    let bold = |r: &Vec<Vec<&Piece>>| r.iter().flatten().all(|p| d.content[page].items.get(p.item).is_some_and(|it| it.bold));
    // a table's first row is nearly always its headers: unless it holds numbers itself (and
    // isn't bold), as a table whose headers run down its first column does
    let header = bold(&cells[0]) || !numbers(&cells[0]);
    let row_lines: Vec<(f64, f64, f64, u8)> = head.iter().map(|h| (h.top, h.bottom, h.size, h.col)).chain(rows.iter().map(|r| (r[0].top, r[0].bottom, r[0].size, r[0].col))).collect();
    let mut made: Vec<Line> = vec![];
    for (ri, r) in cells.iter().enumerate() {
        for (ci, c) in r.iter().enumerate() {
            if c.is_empty() {
                continue;
            }
            let (top, bottom, size, col) = row_lines[ri];
            made.push(Line { id: 0, cell: true, table: Some((t, ri, ci)), col, top, bottom, size, pieces: c.iter().map(|p| (*p).clone()).collect() });
        }
    }
    Some((made, cells.len(), cols.len(), header))
}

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
    let mut heads = 0;
    let mut blanks = 0;
    let mut pages_done = 0;
    // text one operator draws across a wide gap (a table's columns, as LaTeX writes them) is
    // cut there first, so each side is a piece of its own; what the pages show doesn't change
    for page in 0..d.pages.len() {
        let untagged: std::collections::HashSet<usize> = d.content[page].items.iter().enumerate().filter(|(_, it)| it.mcid.is_none() && !it.in_artifact).map(|(i, _)| i).collect();
        d.split_wide_text(page, Some(&untagged));
    }
    let list = Listing::new(d, false);
    let all: Vec<Vec<Line>> = (0..d.pages.len()).map(|p| lines_of(d, p, &list)).collect();
    let flat: Vec<Line> = all.iter().flatten().cloned().collect();
    if flat.iter().all(|l| l.pieces.iter().all(|p| p.blank)) {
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
    for (page, lines) in all.into_iter().enumerate() {
        if lines.is_empty() {
            continue;
        }
        let (lines, tables) = find_tables(d, page, lines);
        let page_id = d.pages[page];
        let Ok(mut ops) = Content::decode(&d.doc.get_page_content(page_id)).map(|c| c.operations) else { continue };
        let mut next = d.content[page].declared.iter().filter(|(s, _)| s.is_none()).map(|(_, m)| *m).max().map(|m| m + 1).unwrap_or(0);
        // paragraphs: neighbouring lines of the same role and size, close together
        let mut paras: Vec<(&'static str, Vec<&Line>)> = vec![];
        let mut prev: Option<&Line> = None;
        for l in lines.iter().filter(|l| l.pieces.iter().any(|p| !p.blank)) {
            let heading = l.pieces.iter().find_map(|p| match p.hint {
                Some(Suggest::Role(r)) if r.starts_with('H') => Some(r),
                _ => None,
            });
            let role = if l.form_field() || l.text().trim().chars().count() > 120 { "P" } else { heading.unwrap_or("P") };
            let h = (l.top - l.bottom).max(1.0);
            let joins = match (prev, paras.last()) {
                (Some(p), Some((r, _))) => *r == role && role == "P" && p.col == l.col && !p.cell && !l.cell && !l.field_line() && !p.field_line() && (p.bottom - l.top) < 0.8 * h && (p.bottom - l.top) > -0.5 * h && (p.size - l.size).abs() < 0.6,
                _ => false,
            };
            if joins {
                paras.last_mut().unwrap().1.push(l);
            } else {
                paras.push((role, vec![l]));
            }
            prev = Some(l);
        }
        // each paragraph's table cell, if it is one
        let cell_of: Vec<Option<(usize, usize, usize)>> = paras.iter().map(|(_, ls)| if ls.len() == 1 { ls[0].table } else { None }).collect();
        for (k, c) in cell_of.iter().enumerate() {
            if let Some((t, r, _)) = c {
                paras[k].0 = if *r == 0 && tables[*t].2 { "TH" } else { "TD" };
            }
        }
        // marked content: each run of neighbouring pieces of a line (as the content stream
        // draws them one after another) gets one MCID, so words split into pieces stay whole;
        // long blank filler becomes an artifact
        // a text object holding pieces of other lines (as LaTeX writes a whole block of text in
        // one) is marked inside, a run at a time; one holding a single line is marked whole
        let line_of: std::collections::HashMap<usize, usize> = lines.iter().flat_map(|l| l.pieces.iter().map(move |p| (p.op, l.id))).collect();
        let span_of = |op: usize| {
            let (s0, e0) = span(&ops, op);
            let mine = line_of.get(&op);
            if (s0..=e0).all(|k| line_of.get(&k).is_none_or(|l| Some(l) == mine)) {
                (s0, e0)
            } else {
                (op, op)
            }
        };
        // (start, end, mcid or artifact)
        let mut marks: Vec<(usize, usize, Option<i64>)> = vec![];
        // (role, MCIDs, its first item)
        let mut plan: Vec<(&'static str, Vec<i64>, usize)> = vec![];
        for (role, ls) in &paras {
            let mut mcids = vec![];
            for l in ls {
                let mut pieces: Vec<&Piece> = l.pieces.iter().collect();
                pieces.sort_by_key(|p| p.op);
                let mut run: Option<(usize, usize)> = None;
                let mut close = |run: &mut Option<(usize, usize)>, marks: &mut Vec<(usize, usize, Option<i64>)>, mcids: &mut Vec<i64>| {
                    if let Some((s0, e0)) = run.take() {
                        marks.push((s0, e0, Some(next)));
                        mcids.push(next);
                        next += 1;
                    }
                };
                for p in pieces {
                    let (s0, e0) = span_of(p.op);
                    if p.filler() {
                        close(&mut run, &mut marks, &mut mcids);
                        marks.push((s0, e0, None));
                        continue;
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
        let mut grids: Vec<Option<Vec<Vec<lopdf::ObjectId>>>> = vec![None; tables.len()];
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
                    let (nr, nc, header) = tables[t];
                    let mut g = vec![];
                    for ri in 0..nr {
                        let tr = d.insert_inner(Some(table), InsertPos::Inside, "TR");
                        let mut row = vec![];
                        for _ in 0..nc {
                            let th = ri == 0 && header;
                            let cell = d.insert_inner(Some(tr), InsertPos::Inside, if th { "TH" } else { "TD" });
                            if th {
                                d.set_attr_inner(cell, "Table", "Scope", Some(name_obj("Column")));
                            }
                            row.push(cell);
                        }
                        g.push(row);
                    }
                    grids[t] = Some(g);
                    made_tables += 1;
                }
                let cell = grids[t].as_ref().unwrap()[r][c];
                let mut kids = d.k_items(cell);
                kids.extend(mcids.into_iter().map(Object::Integer));
                d.set_k(cell, kids);
                if let Ok(e) = d.doc.get_dictionary_mut(cell) {
                    e.set("Pg", Object::Reference(page_id));
                }
                continue;
            }
            let id = d.insert_inner(tgt, pos, role);
            placed = Some((anchor, id));
            if let Ok(e) = d.doc.get_dictionary_mut(id) {
                e.set("Pg", Object::Reference(page_id));
                e.set("K", Object::Array(mcids.into_iter().map(Object::Integer).collect()));
            }
            tags += 1;
            if role != "P" {
                heads += 1;
            }
        }
        d.refresh_tree();
        pages_done += 1;
    }
    d.rebuild_parent_tree();
    d.refresh_content();
    d.touched();
    d.content_changed = true;
    d.render_dirty = true;
    d.dirty = true;
    // a space wherever words drawn apart (or a line break) have none, so screen readers don't
    // read them joined
    // (words a wide gap apart, as "Yes      No" in a form's heading row, too: PDF readers read
    // two marked pieces with no space between them as one word, however far apart)
    let spaces = crate::spaces::insert_spaces(d, crate::spaces::SpaceOptions { extent: 1e6, ..Default::default() });
    let mut msg = format!("Tagged the text on {pages_done} pages: {tags} tags ({heads} headings, {} paragraphs).", tags - heads);
    if made_tables > 0 {
        msg.push_str(&format!(" {made_tables} table{} made: check their header cells in the Table dialog.", if made_tables == 1 { "" } else { "s" }));
    }
    if !spaces.starts_with('0') && !spaces.starts_with("No ") {
        msg.push_str(&format!(" {spaces}"));
    }
    if blanks > 0 {
        msg.push_str(&format!(" {blanks} pieces of blank filler became artifacts."));
    }
    msg.push_str(" Check the tags and their order in Preview; tables and lists need their own tags.");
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