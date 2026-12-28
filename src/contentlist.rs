//! The Content list: every page's content as a screen reader user moves through it, so content
//! can be read, found and tagged from the keyboard instead of by drawing boxes on the page.
//!
//! Content comes in the file's order (the order the page draws it, which is the reading order
//! most programs write). Untagged text is grouped into lines, since PDFs often store a word or a
//! single letter as one piece; tagged text is grouped by its tag, so a tagged paragraph reads as
//! one entry. Pictures are entries of their own, and so is a drawing made in one piece (a chart
//! or diagram drawn as a form XObject). Other drawn lines and shapes are many and seldom matter,
//! so they're summed up in one entry per page unless asked for.

use crate::content::{Item, Kind, PageContent};
use crate::model::{Kid, PdfDoc};
use lopdf::ObjectId;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What an entry's content is, as far as tagging goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Untagged,
    /// Marked for the tag tree (it has an MCID) but no tag points to it.
    Unowned,
    Tagged(ObjectId),
    Artifact,
}

impl State {
    pub fn untagged(self) -> bool {
        matches!(self, State::Untagged | State::Unowned)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Text,
    Picture,
    /// A form field's widget (its details in `field`).
    Field,
    /// A place that looks like a form field but isn't one (its details in `blank`).
    Blank,
    /// Drawn lines and shapes: how many.
    Shapes(usize),
    /// A drawing made in one piece (a chart or diagram drawn as a form XObject): how many lines
    /// and shapes; the words in it are its `text`.
    Drawing(usize),
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub page: usize,
    pub what: What,
    pub state: State,
    /// The page items (indices into the page's `items`) it is made of, in the file's order.
    pub items: Vec<usize>,
    /// Its lines, when it has more than one (tagged text grouped by tag); each a list of items.
    pub lines: Vec<Vec<usize>>,
    pub bbox: [f64; 4],
    pub text: String,
    pub size: f64,
    pub bold: bool,
    /// Its text can't be read: the font has no map from its glyphs to letters.
    pub unreadable: bool,
    /// It starts with a bullet or number set as a piece of its own, as list markers are
    /// (a number at the start of a wrapped line, or an initial, is part of the text).
    pub list_marker: bool,
    /// A form field: the field, and the text that labels it on the page. A field's one item
    /// number lies past the page's content items, so it is known by it like any entry but
    /// never tagged as page content.
    pub field: Option<Box<crate::forms::Field>>,
    pub label: Option<String>,
    /// A blank (underscores, a line, a box) that isn't a form field yet; its item number lies
    /// past the fields'.
    pub blank: Option<Box<crate::forms::Blank>>,
}

/// Which tag owns each marked-content sequence: (page, content stream, MCID) to the tag.
pub fn owners(d: &PdfDoc) -> HashMap<(usize, Option<ObjectId>, i64), ObjectId> {
    let mut out = HashMap::new();
    for id in &d.tree.order {
        let n = &d.tree.nodes[id];
        for k in &n.kids {
            if let Kid::Mcr { mcid, pg, stm, .. } = k {
                if let Some(pi) = d.page_of_mcr(n, *pg) {
                    out.insert((pi, *stm, *mcid), *id);
                }
            }
        }
    }
    out
}

fn state_of(page: usize, it: &Item, owners: &HashMap<(usize, Option<ObjectId>, i64), ObjectId>) -> State {
    if it.in_artifact {
        return State::Artifact;
    }
    match it.mcid {
        None => State::Untagged,
        Some((stm, m)) => owners.get(&(page, stm, m)).map(|e| State::Tagged(*e)).unwrap_or(State::Unowned),
    }
}

fn blank(s: &str) -> bool {
    s.chars().all(|c| c.is_whitespace() || c == '\u{a0}')
}

/// Text that is mostly the replacement character, private-use code points or control
/// characters: what a font with no character map gives.
pub fn unreadable(s: &str) -> bool {
    let (mut bad, mut all) = (0, 0);
    for c in s.chars().filter(|c| !c.is_whitespace()) {
        all += 1;
        if c == '\u{fffd}' || ('\u{e000}'..='\u{f8ff}').contains(&c) || c.is_control() {
            bad += 1;
        }
    }
    all > 0 && bad * 2 >= all
}

/// Two pieces on the same line of text: they overlap by at least half the smaller height.
fn same_line(a: &[f64; 4], b: &[f64; 4]) -> bool {
    let ha = a[3] - a[1];
    let hb = b[3] - b[1];
    let overlap = a[3].min(b[3]) - a[1].max(b[1]);
    overlap > 0.5 * ha.min(hb).max(0.1)
}

/// The next piece carries on the line: on the same line, to the right, and not across a column
/// gap (more than twice the text size).
fn continues_line(prev: &Item, it: &Item) -> bool {
    let size = prev.font_size.max(it.font_size).max(1.0);
    same_line(&prev.bbox, &it.bbox) && it.bbox[0] >= prev.bbox[0] && it.bbox[0] - prev.bbox[2] <= 2.0 * size
}

fn join_text(pc: &PageContent, items: &[usize]) -> String {
    let mut s = String::new();
    let mut prev: Option<&Item> = None;
    for &i in items {
        let it = &pc.items[i];
        if it.text.is_empty() {
            continue;
        }
        if let Some(p) = prev {
            if crate::content::needs_space(p, it) && !s.ends_with(char::is_whitespace) && !it.text.starts_with(char::is_whitespace) {
                s.push(' ');
            }
        }
        s.push_str(&it.text);
        prev = Some(it);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `join_text` for the rows inside an entry, without control characters.
fn clean_text(pc: &PageContent, items: &[usize]) -> String {
    join_text(pc, items).chars().filter(|c| !c.is_control()).collect()
}

fn bbox_of(pc: &PageContent, items: &[usize]) -> [f64; 4] {
    let mut r: Option<[f64; 4]> = None;
    for &i in items {
        r = Some(crate::content::union(r, pc.items[i].bbox));
    }
    r.unwrap_or([0.0; 4])
}

fn text_entry(page: usize, pc: &PageContent, state: State, lines: Vec<Vec<usize>>) -> Entry {
    let items: Vec<usize> = lines.iter().flatten().copied().collect();
    let text = if lines.len() > 1 { lines.iter().map(|l| join_text(pc, l)).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ") } else { join_text(pc, &items) };
    let inked: Vec<&Item> = items.iter().map(|i| &pc.items[*i]).filter(|it| !blank(&it.text)).collect();
    let size = inked.iter().map(|it| it.font_size).fold(0.0, f64::max);
    let bold = !inked.is_empty() && inked.iter().all(|it| it.bold);
    let unreadable = unreadable(&text);
    // control characters (unmapped symbols in some fonts) aren't read out
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let list_marker = inked.len() > 1 && inked[0].text.trim() != "-" && crate::model::is_list_label(&inked[0].text);
    let lines = if lines.len() > 1 { lines } else { vec![] };
    Entry { page, what: What::Text, state, bbox: bbox_of(pc, &items), items, lines, text, size, bold, unreadable, list_marker, field: None, label: None, blank: None }
}

/// Tags page items as a table (see `table_rows` and `PdfDoc::tag_table`), as one undo step:
/// text that one operator draws across a column gap is first cut there, so each cell is a
/// piece of its own (as LaTeX draws a row's numbers).
pub fn tag_items_as_table(d: &mut PdfDoc, items: &[(usize, usize)], target: Option<ObjectId>, pos: crate::model::InsertPos) -> Result<(Option<ObjectId>, usize), String> {
    d.one_step(|d| {
        let mut by_page: BTreeMap<usize, HashSet<usize>> = BTreeMap::new();
        for (p, i) in items {
            by_page.entry(*p).or_default().insert(*i);
        }
        let mut now: Vec<(usize, usize)> = vec![];
        for (p, set) in by_page {
            match d.split_wide_text(p, Some(&set), 1000.0) {
                Some(map) => now.extend(set.iter().flat_map(|i| map.get(*i).cloned().unwrap_or_default()).map(|i| (p, i))),
                None => now.extend(set.into_iter().map(|i| (p, i))),
            }
        }
        let rows = table_rows(d, &now);
        d.tag_table(&rows, true, target, pos)
    })
}

/// Page items laid out as a table, as rows of cells: the text is grouped into lines (a row
/// each, top to bottom, a page at a time), and the columns are the stretches of the page that
/// some row's text covers, split where a gap wider than the text's height runs down through
/// every row. Each row is (page, cells), each cell the row's items in that column (possibly
/// none).
pub fn table_rows(d: &PdfDoc, items: &[(usize, usize)]) -> Vec<(usize, Vec<Vec<usize>>)> {
    let mut by_page: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (p, i) in items {
        if d.content.get(*p).and_then(|pc| pc.items.get(*i)).is_some_and(|it| it.kind == Kind::Text && !it.text.trim().is_empty()) {
            by_page.entry(*p).or_default().push(*i);
        }
    }
    // rows: the lines of each page, top to bottom
    let mut rows: Vec<(usize, Vec<usize>)> = vec![];
    for (p, mut v) in by_page {
        let pc = &d.content[p];
        v.sort_by(|a, b| pc.items[*b].bbox[3].total_cmp(&pc.items[*a].bbox[3]));
        let mut lines: Vec<Vec<usize>> = vec![];
        for i in v {
            match lines.iter_mut().find(|l| same_line(&pc.items[l[0]].bbox, &pc.items[i].bbox)) {
                Some(l) => l.push(i),
                None => lines.push(vec![i]),
            }
        }
        for mut l in lines {
            l.sort_by(|a, b| pc.items[*a].bbox[0].total_cmp(&pc.items[*b].bbox[0]));
            rows.push((p, l));
        }
    }
    if rows.is_empty() {
        return vec![];
    }
    // columns: what the rows' text covers across the page, joined where less than the text's
    // height apart
    let it = |p: usize, i: usize| &d.content[p].items[i];
    let mut spans: Vec<(f64, f64, f64)> = rows.iter().flat_map(|(p, l)| l.iter().map(move |i| (it(*p, *i).bbox[0], it(*p, *i).bbox[2], it(*p, *i).font_size.max(1.0)))).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cols: Vec<(f64, f64)> = vec![];
    for (x0, x1, size) in spans {
        match cols.last_mut() {
            Some(c) if x0 - c.1 < size => c.1 = c.1.max(x1),
            _ => cols.push((x0, x1)),
        }
    }
    let col_of = |x: f64| cols.iter().position(|c| x >= c.0 - 0.5 && x <= c.1 + 0.5).unwrap_or(cols.len().saturating_sub(1));
    rows.into_iter().map(|(p, l)| {
        let mut cells: Vec<Vec<usize>> = vec![vec![]; cols.len()];
        for i in l {
            let b = it(p, i).bbox;
            cells[col_of((b[0] + b[2]) / 2.0)].push(i);
        }
        (p, cells)
    }).collect()
}

/// What a page draws as one picture (a chart, a diagram), each as its items in the file's
/// order: what form XObjects draw (see `form_drawings`), and charts drawn straight onto the page
/// (see `page_charts`).
pub fn drawings(pc: &PageContent, page_box: &[f64; 4]) -> Vec<Vec<usize>> {
    let mut out = form_drawings(pc, page_box);
    out.extend(page_charts(pc, page_box));
    out
}

/// Charts drawn straight onto the page, as report generators draw them: a cluster of lines and
/// shapes (each within 6 points of the next), at least 50 by 40 points and under 60% of the
/// page, painted at least partly in colour (or, in black and white, looking like a chart: see
/// `plain_chart`), and with little text inside it: four or more shapes
/// with no more than three pieces of text inside (or one for every four shapes), or a few
/// shapes in three or more colours (a pie) with no more pieces of text inside than shapes, since
/// a table or a form holds text in its cells, and a coloured band holds a heading. Smaller
/// clusters within 24 points of a chart, or within 80 points in the chart's own colours (a
/// legend's swatches), are part of it, and so are short pieces of text (six words or fewer, no
/// larger than the page's body text) with their middle within 24 points of it: its labels.
/// Anything less sure stays as it is listed.
pub fn page_charts(pc: &PageContent, page_box: &[f64; 4]) -> Vec<Vec<usize>> {
    let page_area = ((page_box[2] - page_box[0]) * (page_box[3] - page_box[1])).max(1.0);
    let area = |b: &[f64; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let shapes: Vec<usize> = pc.items.iter().enumerate()
        .filter(|(_, it)| it.form.is_none() && matches!(it.kind, Kind::Path | Kind::Shading) && area(&it.bbox) < 0.6 * page_area)
        .map(|(i, _)| i)
        .collect();
    if shapes.len() < 4 {
        return vec![];
    }
    // clusters: shapes within 6 points of each other
    let near = |a: &[f64; 4], b: &[f64; 4]| a[0] - 6.0 <= b[2] && b[0] - 6.0 <= a[2] && a[1] - 6.0 <= b[3] && b[1] - 6.0 <= a[3];
    let mut group: Vec<usize> = (0..shapes.len()).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for a in 0..shapes.len() {
        for b in a + 1..shapes.len() {
            if near(&pc.items[shapes[a]].bbox, &pc.items[shapes[b]].bbox) {
                let (ra, rb) = (root(&mut group, a), root(&mut group, b));
                if ra != rb {
                    group[ra] = rb;
                }
            }
        }
    }
    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for k in 0..shapes.len() {
        let r = root(&mut group, k);
        clusters.entry(r).or_default().push(shapes[k]);
    }
    // the page's body text size: the size most characters are set in
    let mut sizes: HashMap<i64, usize> = HashMap::new();
    for it in pc.items.iter().filter(|it| it.kind == Kind::Text) {
        *sizes.entry((it.font_size * 2.0).round() as i64).or_default() += it.text.trim().chars().count();
    }
    let body = sizes.into_iter().max_by_key(|(s, n)| (*n, -*s)).map(|(s, _)| s as f64 / 2.0).unwrap_or(12.0);
    let colourful = |c: [f32; 3]| c.iter().cloned().fold(f32::MIN, f32::max) - c.iter().cloned().fold(f32::MAX, f32::min) >= 0.15;
    let texts: Vec<usize> = pc.items.iter().enumerate().filter(|(_, it)| it.form.is_none() && it.kind == Kind::Text && !it.text.trim().is_empty()).map(|(i, _)| i).collect();
    let centre = |t: &[f64; 4]| ((t[0] + t[2]) / 2.0, (t[1] + t[3]) / 2.0);
    let inside_of = |b: &[f64; 4]| texts.iter().filter(|i| {
        let (x, y) = centre(&pc.items[**i].bbox);
        x > b[0] && x < b[2] && y > b[1] && y < b[3]
    }).count();
    let clusters: Vec<Vec<usize>> = clusters.into_values().collect();
    let same = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 0.02);
    let chart = |c: &Vec<usize>| {
        let b = bbox_of(pc, c);
        let coloured = c.iter().filter(|i| colourful(pc.items[**i].fill)).count();
        let mut colours: Vec<[f32; 3]> = vec![];
        for i in c.iter().filter(|i| colourful(pc.items[**i].fill)) {
            if !colours.iter().any(|k| same(*k, pc.items[*i].fill)) {
                colours.push(pc.items[*i].fill);
            }
        }
        let inside = inside_of(&b);
        b[2] - b[0] >= 50.0 && b[3] - b[1] >= 40.0 && area(&b) < 0.6 * page_area && (coloured > 0 || plain_chart(pc, c, &b))
            && ((c.len() >= 4 && inside <= 3.max(c.len() / 4)) || (c.len() >= 2 && colours.len() >= 3 && inside <= c.len())
                || (coloured == 0 && c.len() == 3 && inside <= 3))
    };
    let m = 24.0;
    let within = |t: &[f64; 4], b: &[f64; 4]| t[0] >= b[0] - m && t[2] <= b[2] + m && t[1] >= b[1] - m && t[3] <= b[3] + m;
    let charts: Vec<usize> = (0..clusters.len()).filter(|k| chart(&clusters[*k])).collect();
    let mut taken: HashSet<usize> = charts.iter().copied().collect();
    let mut used: HashSet<usize> = HashSet::new();
    let mut out = vec![];
    for k in charts {
        let mut v = clusters[k].clone();
        let b = bbox_of(pc, &v);
        // smaller clusters beside it, and a legend's swatches in its colours
        let coloured = v.iter().any(|i| colourful(pc.items[*i].fill));
        let grey = |c: [f32; 3]| c.iter().all(|v| *v > 0.1 && *v < 0.95);
        let colours: Vec<[f32; 3]> = v.iter().map(|i| pc.items[*i].fill).filter(|c| colourful(*c) || (!coloured && grey(*c))).collect();
        let far = |t: &[f64; 4]| t[0] >= b[0] - 80.0 && t[2] <= b[2] + 80.0 && t[1] >= b[1] - 80.0 && t[3] <= b[3] + 80.0;
        for (j, o) in clusters.iter().enumerate() {
            let ob = bbox_of(pc, o);
            let legend = far(&ob) && o.iter().all(|i| colours.iter().any(|c| same(*c, pc.items[*i].fill)));
            if !taken.contains(&j) && (within(&ob, &b) || legend) {
                taken.insert(j);
                v.extend(o.iter().copied());
            }
        }
        let b = bbox_of(pc, &v);
        let labels: Vec<usize> = texts.iter().copied().filter(|i| {
            let it = &pc.items[*i];
            let (x, y) = centre(&it.bbox);
            !used.contains(i) && it.text.split_whitespace().count() <= 6 && it.font_size <= body * 1.1 && x >= b[0] - m && x <= b[2] + m && y >= b[1] - m && y <= b[3] + m
        }).collect();
        used.extend(labels.iter().copied());
        v.extend(labels);
        v.sort_unstable();
        v.dedup();
        out.push(v);
    }
    out
}

/// Whether shapes in black, white and grey look like a chart: curves or slanted lines running
/// over a good part of it (a line chart, a pie), or bars, three or more of one width standing on
/// one line with different heights (or lying, with three different lengths or more). A table's
/// or a form's lines and shaded cells are neither, and what stands in a table is left to it.
fn plain_chart(pc: &PageContent, shapes: &[usize], b: &[f64; 4]) -> bool {
    use crate::content::Shape;
    let of = |s: Shape| shapes.iter().map(|i| &pc.items[*i]).filter(|it| it.shape == s).map(|it| it.bbox).collect::<Vec<_>>();
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let free = of(Shape::Free);
    let long = free.iter().any(|f| f[2] - f[0] > 0.3 * w || f[3] - f[1] > 0.3 * h);
    let bars = of(Shape::Bar);
    // bars from the edge `on`, `width` across, as long as `length`: how many different lengths
    // the bars on one line have, when there are three or more of one width
    let lengths = |on: usize, width: fn(&[f64; 4]) -> f64, length: fn(&[f64; 4]) -> f64| bars.iter().map(|a| {
        let row: Vec<f64> = bars.iter().filter(|o| (o[on] - a[on]).abs() < 1.0 && (width(o) - width(a)).abs() < 1.0).map(length).collect();
        let mut kinds: Vec<f64> = vec![];
        for l in &row {
            if !kinds.iter().any(|k| (k - l).abs() < 2.0) {
                kinds.push(*l);
            }
        }
        if row.len() >= 3 { kinds.len() } else { 0 }
    }).max().unwrap_or(0);
    let across = |b: &[f64; 4]| b[2] - b[0];
    let up = |b: &[f64; 4]| b[3] - b[1];
    if !(long || lengths(1, across, up) >= 2 || lengths(0, up, across) >= 3) {
        return false;
    }
    // a table's cells stand among its lines
    let within = |i: &usize| {
        let t = pc.items[*i].bbox;
        let (x, y) = ((t[0] + t[2]) / 2.0, (t[1] + t[3]) / 2.0);
        x > b[0] && x < b[2] && y > b[1] && y < b[3]
    };
    !crate::ruled::tables(pc, |_, _| true).iter().any(|t| t.cells.iter().filter(|c| c.items.iter().any(within)).count() >= 2)
}

/// What form XObjects on a page draw as one picture (a chart, a diagram), each as its items in
/// the file's order: forms with lines, shapes or pictures in them, no running text (no piece of
/// text seven words long) and less than 60% of the page's area, so a form holding a page of
/// text stays text.
pub fn form_drawings(pc: &PageContent, page_box: &[f64; 4]) -> Vec<Vec<usize>> {
    let mut by: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, it) in pc.items.iter().enumerate() {
        if let Some(f) = it.form {
            by.entry(f).or_default().push(i);
        }
    }
    let page_area = ((page_box[2] - page_box[0]) * (page_box[3] - page_box[1])).max(1.0);
    by.into_values()
        .filter(|v| {
            let drawn = v.iter().any(|i| pc.items[*i].kind != Kind::Text);
            let prose = v.iter().any(|i| pc.items[*i].kind == Kind::Text && pc.items[*i].text.split_whitespace().count() >= 7);
            let b = bbox_of(pc, v);
            let area = (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
            drawn && !prose && area < 0.6 * page_area
        })
        .collect()
}

/// A drawing's entry: its words a piece at a time (pieces on one line joined), each once.
fn drawing_entry(page: usize, pc: &PageContent, state: State, items: &[usize]) -> Entry {
    let shapes = items.iter().filter(|i| matches!(pc.items[**i].kind, Kind::Path | Kind::Shading)).count();
    let mut runs: Vec<Vec<usize>> = vec![];
    for &i in items.iter().filter(|i| pc.items[**i].kind == Kind::Text && !pc.items[**i].text.is_empty()) {
        match runs.last_mut() {
            Some(r) if continues_line(&pc.items[*r.last().unwrap()], &pc.items[i]) => r.push(i),
            _ => runs.push(vec![i]),
        }
    }
    let mut words: Vec<String> = vec![];
    for r in &runs {
        let t = clean_text(pc, r);
        if t.chars().any(char::is_alphabetic) && !words.contains(&t) {
            words.push(t);
        }
    }
    let what = if shapes == 0 && items.iter().any(|i| pc.items[*i].kind == Kind::Image) { What::Picture } else { What::Drawing(shapes) };
    Entry { page, what, state, items: items.to_vec(), lines: vec![], bbox: bbox_of(pc, items), text: words.join(", "), size: 0.0, bold: false, unreadable: false, list_marker: false, field: None, label: None, blank: None }
}

/// A page's entries. With `shapes`, drawn lines and shapes are listed where they come (runs of
/// them as one entry); without, they're summed up in one entry at the end of the page. Shapes
/// that belong to a tag (a drawing tagged as a Figure) are always listed. A drawing made in one
/// piece is one entry, where it starts, when all of it is tagged the same way.
pub fn page_entries(d: &PdfDoc, page: usize, owners: &HashMap<(usize, Option<ObjectId>, i64), ObjectId>, shapes: bool) -> Vec<Entry> {
    let Some(pc) = d.content.get(page) else { return vec![] };
    let mut out: Vec<Entry> = vec![];
    let mut drawing_at: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut in_drawing: HashSet<usize> = HashSet::new();
    for g in drawings(pc, &page_box(d, page)) {
        let st = state_of(page, &pc.items[g[0]], owners);
        if g.iter().all(|i| state_of(page, &pc.items[*i], owners) == st) {
            in_drawing.extend(g.iter().copied());
            drawing_at.insert(g[0], g);
        }
    }
    // the text being gathered: its state and lines
    let mut cur: Option<(State, Vec<Vec<usize>>)> = None;
    let mut hidden: Vec<usize> = vec![];
    let flush = |cur: &mut Option<(State, Vec<Vec<usize>>)>, out: &mut Vec<Entry>| {
        if let Some((st, lines)) = cur.take() {
            let lines: Vec<Vec<usize>> = lines.into_iter().filter(|l| l.iter().any(|i| !blank(&pc.items[*i].text))).collect();
            if !lines.is_empty() {
                out.push(text_entry(page, pc, st, lines));
            }
        }
    };
    for (i, it) in pc.items.iter().enumerate() {
        let st = state_of(page, it, owners);
        if let Some(g) = drawing_at.get(&i) {
            flush(&mut cur, &mut out);
            out.push(drawing_entry(page, pc, st, g));
            continue;
        }
        if in_drawing.contains(&i) {
            continue;
        }
        match it.kind {
            Kind::Text => {
                if it.text.is_empty() {
                    continue;
                }
                let joins = match &mut cur {
                    Some((cst, lines)) if *cst == st => {
                        let last = *lines.last().and_then(|l| l.last()).unwrap();
                        if continues_line(&pc.items[last], it) {
                            lines.last_mut().unwrap().push(i);
                            true
                        } else if matches!(st, State::Tagged(_)) {
                            // tagged text stays together by tag, a line at a time
                            lines.push(vec![i]);
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                };
                if !joins {
                    if blank(&it.text) {
                        // a space between runs belongs to neither
                        continue;
                    }
                    flush(&mut cur, &mut out);
                    cur = Some((st, vec![vec![i]]));
                }
            }
            Kind::Image => {
                let b = it.bbox;
                if (b[2] - b[0]) < 2.0 || (b[3] - b[1]) < 2.0 {
                    continue;
                }
                flush(&mut cur, &mut out);
                out.push(Entry { page, what: What::Picture, state: st, items: vec![i], lines: vec![], bbox: b, text: String::new(), size: 0.0, bold: false, unreadable: false, list_marker: false, field: None, label: None, blank: None });
            }
            Kind::Path | Kind::Shading => {
                let tagged = matches!(st, State::Tagged(_));
                if !shapes && !tagged {
                    hidden.push(i);
                    continue;
                }
                // a run of shapes with the same state is one entry
                if let Some(last) = out.last_mut() {
                    if cur.is_none() && last.state == st && matches!(last.what, What::Shapes(_)) && i > 0 && last.items.last() == Some(&(i - 1)) {
                        last.items.push(i);
                        last.what = What::Shapes(last.items.len());
                        last.bbox = crate::content::union(Some(last.bbox), it.bbox);
                        continue;
                    }
                }
                flush(&mut cur, &mut out);
                out.push(Entry { page, what: What::Shapes(1), state: st, items: vec![i], lines: vec![], bbox: it.bbox, text: String::new(), size: 0.0, bold: false, unreadable: false, list_marker: false, field: None, label: None, blank: None });
            }
        }
    }
    flush(&mut cur, &mut out);
    if !hidden.is_empty() {
        let untagged = hidden.iter().any(|i| state_of(page, &pc.items[*i], owners).untagged());
        let st = if untagged { State::Untagged } else { State::Artifact };
        out.push(Entry { page, what: What::Shapes(hidden.len()), state: st, bbox: bbox_of(pc, &hidden), items: hidden, lines: vec![], text: String::new(), size: 0.0, bold: false, unreadable: false, list_marker: false, field: None, label: None, blank: None });
    }
    out
}

/// A page's entries with its form fields among them: each field right after the text that
/// labels it (else after the last entry above it), so it comes where it is read.
pub fn with_fields(d: &PdfDoc, page: usize, mut es: Vec<Entry>, fields: &[crate::forms::Field], blanks: &[crate::forms::Blank]) -> Vec<Entry> {
    use crate::forms::{label_for, Field};
    let base = d.content.get(page).map(|pc| pc.items.len()).unwrap_or(0);
    let lines: Vec<([f64; 4], String)> = es.iter().filter(|e| e.what == What::Text).map(|e| (e.bbox, e.text.clone())).collect();
    // the texts that label check boxes and radio buttons
    let rects: Vec<[f64; 4]> = fields.iter().filter(|f| matches!(f.kind, crate::forms::FieldKind::Check | crate::forms::FieldKind::Radio)).filter_map(|f| crate::forms::label_line(f, &lines, &[]).map(|l| l.0)).collect();
    // a radio group's question: from all its buttons on the page, leaving out their answers
    let mut questions: HashMap<ObjectId, Option<String>> = HashMap::new();
    for f in fields.iter().filter(|f| f.kind == crate::forms::FieldKind::Radio) {
        if questions.contains_key(&f.field) {
            continue;
        }
        let group: Vec<&Field> = fields.iter().filter(|g| g.field == f.field).collect();
        let boxes: Vec<[f64; 4]> = group.iter().map(|g| g.rect).collect();
        let answers: Vec<String> = group.iter().filter_map(|g| label_for(g, &lines, &rects)).collect();
        questions.insert(f.field, crate::forms::question_for(&boxes, &answers, &lines));
    }
    let placed: Vec<(usize, Entry)> = fields.iter().enumerate().map(|(k, f): (usize, &Field)| {
        let label = label_for(f, &lines, &rects);
        let mut f = f.clone();
        f.question = questions.get(&f.field).cloned().flatten();
        let f = &f;
        // after its label (the nearest text with its words); else after the text on its line before it ("Name: ____" holds the
        // line the field sits on); else after the last entry above it
        let after = label.as_ref().and_then(|l| es.iter().enumerate().filter(|(_, e)| e.what == What::Text && crate::forms::clean_label(&e.text) == *l).min_by(|a, b| apart(&a.1.bbox, &f.rect).total_cmp(&apart(&b.1.bbox, &f.rect))).map(|(i, _)| i))
            .or_else(|| es.iter().rposition(|e| e.what == What::Text && same_line(&e.bbox, &f.rect) && e.bbox[0] <= f.rect[0]))
            .or_else(|| es.iter().rposition(|e| e.what != What::Field && e.bbox[1] >= f.rect[3]));
        let state = match f.owner {
            Some(t) => State::Tagged(t),
            None => State::Untagged,
        };
        let e = Entry { page, what: What::Field, state, items: vec![base + k], lines: vec![], bbox: f.rect, text: f.tu.clone().unwrap_or_default(), size: 0.0, bold: false, unreadable: false, list_marker: false, field: Some(Box::new(f.clone())), label, blank: None };
        (after.map(|a| a + 1).unwrap_or(usize::MAX), e)
    }).collect();
    // blanks the same way, after the fields' item numbers
    let placed: Vec<(usize, Entry)> = placed.into_iter().chain(blanks.iter().enumerate().map(|(k, b)| {
        let label = crate::forms::blank_label(b, &lines);
        let after = label.as_ref().and_then(|l| es.iter().position(|e| e.what == What::Text && (crate::forms::clean_label(&e.text) == *l || l.starts_with(&crate::forms::clean_label(&e.text)))))
            .or_else(|| es.iter().rposition(|e| e.what == What::Text && e.bbox[1] >= b.rect[3]));
        let e = Entry { page, what: What::Blank, state: State::Untagged, items: vec![base + fields.len() + k], lines: vec![], bbox: b.rect, text: String::new(), size: 0.0, bold: false, unreadable: false, list_marker: false, field: None, label, blank: Some(Box::new(b.clone())) };
        (after.map(|a| a + 1).unwrap_or(usize::MAX), e)
    })).collect();
    // from the last place backwards, so earlier places stay put; entries at one place keep
    // their order
    let mut placed = placed;
    placed.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut group: Vec<Entry> = vec![];
    let mut at_now = None;
    for (at, e) in placed {
        if at_now.is_some() && at_now != Some(at) {
            let pos = at_now.unwrap().min(es.len());
            es.splice(pos..pos, std::mem::take(&mut group));
        }
        at_now = Some(at);
        group.push(e);
    }
    if let Some(at) = at_now {
        let pos = at.min(es.len());
        es.splice(pos..pos, group);
    }
    es
}

/// Every page's entries, form fields included.
pub fn all_entries(d: &PdfDoc, owners: &HashMap<(usize, Option<ObjectId>, i64), ObjectId>, shapes: bool) -> Vec<Vec<Entry>> {
    let fields = crate::forms::fields(d);
    (0..d.pages.len())
        .map(|p| {
            let f = fields.get(p).map(|v| v.as_slice()).unwrap_or(&[]);
            with_fields(d, p, page_entries(d, p, owners, shapes), f, &crate::forms::blanks(d, p, f))
        })
        .collect()
}

/// The body text size: the size most characters are set in, across the document.
pub fn body_size(d: &PdfDoc) -> f64 {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for pc in &d.content {
        // text set sideways (a margin stamp) isn't body text
        for it in pc.items.iter().filter(|it| it.kind == Kind::Text && !(it.text.trim().chars().count() > 3 && (it.bbox[3] - it.bbox[1]) > 2.0 * (it.bbox[2] - it.bbox[0]))) {
            let n = it.text.chars().filter(|c| !c.is_whitespace()).count();
            if n > 0 {
                *counts.entry((it.font_size * 2.0).round() as i64).or_default() += n;
            }
        }
    }
    counts.into_iter().max_by_key(|(s, n)| (*n, -*s)).map(|(s, _)| s as f64 / 2.0).unwrap_or(12.0)
}

/// Where a box sits on its page, in words: "top of page", "bottom left", "middle of page".
pub fn place_words(b: &[f64; 4], page: &[f64; 4]) -> String {
    let (w, h) = ((page[2] - page[0]).max(1.0), (page[3] - page[1]).max(1.0));
    let cy = ((b[1] + b[3]) / 2.0 - page[1]) / h;
    let cx = ((b[0] + b[2]) / 2.0 - page[0]) / w;
    let v = if cy > 2.0 / 3.0 { "top" } else if cy < 1.0 / 3.0 { "bottom" } else { "middle" };
    let narrow = (b[2] - b[0]) / w < 0.45;
    let hz = if !narrow { "" } else if cx < 0.4 { "left" } else if cx > 0.6 { "right" } else { "" };
    if hz.is_empty() {
        format!("{v} of page")
    } else {
        format!("{v} {hz}")
    }
}

fn picture_words(b: &[f64; 4], page: &[f64; 4]) -> &'static str {
    let f = (b[2] - b[0]) / (page[2] - page[0]).max(1.0);
    if f > 0.85 {
        "full width"
    } else if f > 0.4 {
        "large"
    } else if f > 0.15 {
        "medium"
    } else {
        "small"
    }
}

/// How a state reads: "untagged", "P tag", "artifact".
pub fn state_words(d: &PdfDoc, st: State) -> String {
    match st {
        State::Untagged => "untagged".into(),
        State::Unowned => "untagged (marked, but no tag points to it)".into(),
        State::Artifact => "artifact".into(),
        State::Tagged(e) => d.tree.nodes.get(&e).map(|n| format!("{} tag", n.s)).unwrap_or_else(|| "tagged".into()),
    }
}

/// What a screen reader says for an entry: its text first (that's what is looked for), then
/// whether and how it's tagged, then how it looks and where it is.
pub fn label(d: &PdfDoc, e: &Entry, hints: &Hints, page_box: &[f64; 4]) -> String {
    let base = base_label(d, e, hints.body_of(e.page), page_box);
    if e.blank.is_some() {
        return base;
    }
    if let Some(f) = &e.field {
        // a field without a name says what N would name it
        return match (&f.tu, crate::forms::offer(f, e.label.as_deref())) {
            (None, Some(n)) => {
                let n = n.trim_end();
                format!("{base} N names it: {n}{}", if n.ends_with(['.', '?', '!']) { "" } else { "." })
            }
            _ => base,
        };
    }
    if !e.state.untagged() {
        return base;
    }
    match hints.suggest(e, page_box) {
        (Suggest::Role("P"), _) => base,
        (s, why) => {
            let all = if hints.repeats_of(e).len() > 1 { " Shift+A marks every copy as an artifact." } else { "" };
            format!("{base} Looks like {} ({why}).{all}", suggest_words(s))
        }
    }
}

fn base_label(d: &PdfDoc, e: &Entry, body: f64, page_box: &[f64; 4]) -> String {
    let state = state_words(d, e.state);
    let place = place_words(&e.bbox, page_box);
    match e.what {
        What::Field => {
            let f = e.field.as_ref().unwrap();
            format!("{} {}. {}.", crate::forms::words(f, e.label.as_deref()), cap(&state), cap(&place))
        }
        What::Blank => format!("{} {}.", crate::forms::blank_words(e.blank.as_ref().unwrap(), e.label.as_deref()), cap(&place)),
        What::Text => {
            let mut look: Vec<&str> = vec![];
            if e.size >= body * 1.15 {
                look.push("large");
            } else if e.size > 0.0 && e.size <= body * 0.85 {
                look.push("small");
            }
            if e.bold {
                look.push("bold");
            }
            let text = if e.unreadable { "Text that can't be read (its font has no character map; O reads it with OCR)".to_string() } else { e.text.clone() };
            let look = if look.is_empty() { String::new() } else { format!("{}, ", look.join(", ")) };
            let stop = if text.ends_with(['.', '!', '?', ':']) { "" } else { "." };
            format!("{text}{stop} {}. {look}{place}.", cap(&state))
        }
        What::Picture => {
            let what = match alt_of(d, e) {
                Some(a) => format!("Picture: {a}"),
                None => "Picture".to_string(),
            };
            format!("{what}. {}. {}, {place}.", cap(&state), cap(picture_words(&e.bbox, page_box)))
        }
        What::Drawing(_) => {
            let what = match alt_of(d, e) {
                Some(a) => format!("Drawing: {a}"),
                None => drawing_words(e, 150),
            };
            let stop = if what.ends_with(['.', '!', '?']) { "" } else { "." };
            format!("{what}{stop} {}. {}, {place}.", cap(&state), cap(picture_words(&e.bbox, page_box)))
        }
        What::Shapes(n) => {
            let what = if n == 1 { "1 line or shape".to_string() } else { format!("{n} lines and shapes") };
            format!("{what}. {}.", cap(&state))
        }
    }
}

/// A tagged picture's or drawing's alternative text.
pub fn alt_of(d: &PdfDoc, e: &Entry) -> Option<String> {
    match e.state {
        State::Tagged(t) => d.tree.nodes.get(&t).and_then(|n| n.alt.clone()).filter(|a| !a.trim().is_empty()),
        _ => None,
    }
}

/// A drawing in words: "Drawing, 52 lines and shapes, with the words: …", the words cut to
/// about `most` characters.
pub fn drawing_words(e: &Entry, most: usize) -> String {
    let n = match e.what {
        What::Drawing(n) => n,
        _ => 0,
    };
    let shapes = if n == 1 { "1 line or shape".to_string() } else { format!("{n} lines and shapes") };
    if e.text.is_empty() {
        return format!("Drawing, {shapes}");
    }
    let words = if e.text.chars().count() > most { format!("{}…", e.text.chars().take(most).collect::<String>().trim_end()) } else { e.text.clone() };
    format!("Drawing, {shapes}, with the words: {words}")
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A page's crop box (else its media box), for placing entries on it.
pub fn page_box(d: &PdfDoc, page: usize) -> [f64; 4] {
    let pd = d.pages.get(page).and_then(|p| d.doc.get_dictionary(*p).ok()).cloned().unwrap_or_default();
    crate::checks::inherited_rect(d, &pd, b"CropBox").or_else(|| crate::checks::inherited_rect(d, &pd, b"MediaBox")).unwrap_or([0.0, 0.0, 612.0, 792.0])
}

/// A line's (or a single-line entry's pieces') text, for the rows inside an entry.
pub fn items_text(d: &PdfDoc, page: usize, items: &[usize]) -> String {
    d.content.get(page).map(|pc| clean_text(pc, items)).unwrap_or_default()
}

/// What an untagged entry looks like it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suggest {
    Role(&'static str),
    List,
    Artifact,
}

/// What suggestions are worked out from, for the whole document: the body text size, the
/// larger sizes (headings, largest first), and text repeated at the top or bottom of many pages
/// (each such entry, by page and first item, to all its copies).
pub struct Hints {
    pub body: f64,
    /// The body size of each page whose own text is larger than the document's (a form set larger
    /// than the pages of instructions after it).
    larger: HashMap<usize, f64>,
    heads: Vec<f64>,
    repeats: HashMap<(usize, usize), Vec<(usize, usize)>>,
    /// The numbers at the ends of a form's rows: on a page with fields, level with words on
    /// their left.
    row_numbers: HashSet<(usize, usize)>,
    /// Words beside the page number at the top of a page that stand at the top or foot of
    /// another page too: a running header, though on too few pages to count as repeated.
    headers: HashSet<(usize, usize)>,
}

const HEADS: [&str; 6] = ["H1", "H2", "H3", "H4", "H5", "H6"];

/// Text with its digits as # and its spaces closed up, so "Page 3" and "Page 4" read the same.
fn shape_of(t: &str) -> String {
    t.to_lowercase().chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).filter(|c| !c.is_whitespace()).collect()
}

/// A page number on its own: "3", "iv", "Page 3", "3 of 12", "- 3 -".
pub fn page_number_like(t: &str) -> bool {
    let t = t.trim().trim_matches(|c: char| c == '-' || c == '–' || c.is_whitespace()).to_lowercase();
    let t = t.strip_prefix("page").map(str::trim).unwrap_or(&t);
    let num = |x: &str| !x.is_empty() && (x.chars().all(|c| c.is_ascii_digit()) || (x.len() <= 6 && x.chars().all(|c| "ivxlc".contains(c))));
    match t.split_once(" of ") {
        Some((a, b)) => num(a.trim()) && num(b.trim()),
        None => num(t),
    }
}

/// Whether text has a word in it (two letters or more side by side), and not only signs, numbers
/// and dots, as the places to write in on a form do ("/ / /", "$", ". . . . 3b").
fn has_word(t: &str) -> bool {
    t.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 2)
}

/// Larger text that is signs and single letters, as a formula set on a line of its own
/// ("1 dca 8(x) t(x)"): no word of four letters, and under 55 letters in a hundred characters.
fn formula_like(t: &str) -> bool {
    let chars = t.chars().filter(|c| !c.is_whitespace()).count();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    !t.split(|c: char| !c.is_alphabetic()).any(|w| w.chars().count() >= 4) && letters * 100 < chars * 55
}

/// Text set sideways (taller than it is wide), as in a margin stamp.
fn vertical(e: &Entry) -> bool {
    e.what == What::Text && e.text.chars().count() > 3 && (e.bbox[3] - e.bbox[1]) > 2.0 * (e.bbox[2] - e.bbox[0])
}

pub fn hints(pages: &[Vec<Entry>], boxes: &[[f64; 4]], body: f64) -> Hints {
    let mut larger = HashMap::new();
    for (p, es) in pages.iter().enumerate() {
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for e in es.iter().filter(|e| e.what == What::Text && !vertical(e)) {
            *counts.entry((e.size * 2.0).round() as i64).or_default() += e.text.chars().filter(|c| !c.is_whitespace()).count();
        }
        // a page with little text (a title page) says nothing
        if let Some((s, _)) = counts.into_iter().max_by_key(|(s, n)| (*n, -*s)).filter(|(s, n)| *n >= 600 && *s as f64 / 2.0 > body) {
            larger.insert(p, s as f64 / 2.0);
        }
    }
    let body_of = |p: usize| larger.get(&p).copied().unwrap_or(body);
    // heading sizes: clearly above the body text (what the list calls "large")
    let mut heads: Vec<f64> = pages.iter().flatten().filter(|e| e.what == What::Text && !vertical(e) && e.size >= body_of(e.page) * 1.15).map(|e| (e.size * 2.0).round() / 2.0).collect();
    heads.sort_by(|a, b| b.total_cmp(a));
    heads.dedup();
    // text near the top or bottom of a page, by its shape and place, to the pages it is on
    let mut groups: HashMap<(String, bool, i64), Vec<(usize, usize)>> = HashMap::new();
    for (p, es) in pages.iter().enumerate() {
        let pb = boxes.get(p).copied().unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let h = (pb[3] - pb[1]).max(1.0);
        for e in es.iter().filter(|e| e.what == What::Text && e.lines.len() <= 1) {
            let top = (pb[3] - e.bbox[3]) / h < 0.12;
            let bottom = (e.bbox[1] - pb[1]) / h < 0.12;
            if !(top || bottom) {
                continue;
            }
            let y = if top { pb[3] - e.bbox[3] } else { e.bbox[1] - pb[1] };
            groups.entry((shape_of(&e.text), top, (y / 10.0).round() as i64)).or_default().push((p, e.items[0]));
        }
    }
    let need = 2usize.max((pages.len() as f64 * 0.3).ceil() as usize);
    let mut repeats = HashMap::new();
    for (_, v) in groups {
        let mut on: Vec<usize> = v.iter().map(|(p, _)| *p).collect();
        on.dedup();
        if on.len() >= need {
            for k in &v {
                repeats.insert(*k, v.clone());
            }
        }
    }
    let row_numbers = pages.iter().filter(|page| page.iter().any(|o| o.field.is_some())).flat_map(|page| {
        page.iter().filter(|e| e.what == What::Text && page_number_like(&e.text) && e.text.chars().filter(|c| c.is_alphabetic()).count() <= 1).filter(|e| {
            let y = (e.bbox[1] + e.bbox[3]) / 2.0;
            page.iter().any(|o| o.what == What::Text && o.bbox[2] <= e.bbox[0] && o.bbox[1] < y && o.bbox[3] > y && o.text.chars().filter(|c| c.is_alphabetic()).count() > 3)
        }).map(|e| (e.page, e.items[0]))
    }).collect();
    // ("Form 4506-T (Rev. 4-2025)" at the foot of page 1 and, with "Page 2", at the top of page 2)
    let edge_of = |p: usize, e: &Entry| {
        let pb = boxes.get(p).copied().unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let h = (pb[3] - pb[1]).max(1.0);
        ((pb[3] - e.bbox[3]) / h < 0.12, (e.bbox[1] - pb[1]) / h < 0.12)
    };
    let mut headers = HashSet::new();
    for (p, es) in pages.iter().enumerate() {
        for e in es.iter().filter(|e| e.what == What::Text && e.lines.len() <= 1 && edge_of(p, e).0 && !page_number_like(&e.text) && has_word(&e.text)) {
            let y = (e.bbox[1] + e.bbox[3]) / 2.0;
            let numbered = es.iter().any(|o| o.what == What::Text && page_number_like(&o.text) && o.bbox[1] < y && o.bbox[3] > y);
            let shape = shape_of(&e.text);
            let elsewhere = pages.iter().enumerate().any(|(q, os)| q != p && os.iter().any(|o| o.what == What::Text && (edge_of(q, o).0 || edge_of(q, o).1) && shape_of(&o.text) == shape));
            if numbered && elsewhere {
                headers.insert((p, e.items[0]));
            }
        }
    }
    Hints { body, larger, heads, repeats, row_numbers, headers }
}

impl Hints {
    /// The size of a page's body text.
    pub fn body_of(&self, page: usize) -> f64 {
        self.larger.get(&page).copied().unwrap_or(self.body)
    }

    /// The copies of a repeated header or footer, this one included (none when it isn't one).
    pub fn repeats_of(&self, e: &Entry) -> &[(usize, usize)] {
        self.repeats.get(&(e.page, e.items[0])).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// A number at the end of a form's row ("8" after the row's words and dots), low or high on
    /// the page.
    fn row_number(&self, e: &Entry) -> bool {
        self.row_numbers.contains(&(e.page, e.items[0]))
    }

    /// What an untagged entry looks like, and why: as Tag Text Automatically would see it.
    pub fn suggest(&self, e: &Entry, page_box: &[f64; 4]) -> (Suggest, String) {
        match e.what {
            What::Field | What::Blank => (Suggest::Role("Form"), "a form field".into()),
            What::Shapes(_) => (Suggest::Artifact, "decoration".into()),
            What::Picture => (Suggest::Role("Figure"), "a picture".into()),
            What::Drawing(_) if !e.text.is_empty() => (Suggest::Role("Figure"), "a drawing with words in it".into()),
            What::Drawing(_) => (Suggest::Artifact, "decoration".into()),
            What::Text => {
                let copies = self.repeats_of(e);
                let h = (page_box[3] - page_box[1]).max(1.0);
                let edge = (page_box[3] - e.bbox[3]) / h < 0.12 || (e.bbox[1] - page_box[1]) / h < 0.12;
                let mut pages: Vec<usize> = copies.iter().map(|(p, _)| *p).collect();
                pages.dedup();
                if pages.len() > 1 {
                    (Suggest::Artifact, format!("it repeats on {} pages", pages.len()))
                } else if vertical(e) {
                    (Suggest::Artifact, "text set sideways in the margin".into())
                } else if self.headers.contains(&(e.page, e.items[0])) {
                    (Suggest::Artifact, "a page header: its words stand on another page too".into())
                } else if edge && page_number_like(&e.text) && !self.row_number(e) {
                    (Suggest::Artifact, "a page number".into())
                } else if e.size >= self.body_of(e.page) * 1.15 && has_word(&e.text) && !formula_like(&e.text) {
                    // as Tag Text Automatically: the largest size H1, the next H2, the rest H3
                    // (a numbered heading, "1. Introduction", is a heading, not a list item)
                    let rounded = (e.size * 2.0).round() / 2.0;
                    let level = self.heads.iter().position(|s| *s <= rounded).unwrap_or(0).min(2);
                    (Suggest::Role(HEADS[level]), if e.bold { "larger, bold text".into() } else { "larger text".into() })
                } else if e.bold && names_a_part(&e.text) && !e.list_marker {
                    (Suggest::Role("H2"), "bold text that names a numbered part".into())
                } else if let (true, Some(h)) = (e.bold, numbered_heading(&e.text)) {
                    (Suggest::Role(h), "bold text that starts with a section's number".into())
                } else if e.list_marker {
                    (Suggest::List, "it starts with a bullet or number".into())
                } else {
                    (Suggest::Role("P"), String::new())
                }
            }
        }
    }
}

/// Words that name a numbered part of a document and say what it is ("SECTION II: CLAIM
/// INFORMATION", "Part 2. What you ask for").
pub fn names_a_part(text: &str) -> bool {
    let mut w = text.split_whitespace();
    let named = w.next().is_some_and(|k| ["section", "part", "chapter", "appendix", "article", "step"].contains(&k.to_lowercase().as_str()));
    let number = w.next().is_some_and(|n| {
        let n = n.split(['(', '—', '–']).next().unwrap_or("").trim_end_matches([':', '.']);
        !n.is_empty() && (n.chars().all(|c| c.is_ascii_digit()) || n.chars().all(|c| "IVXLC".contains(c)) || n.len() == 1 && n.chars().all(|c| c.is_ascii_uppercase()))
    });
    named && number && w.next().is_some()
}

/// The heading a short line is that starts with a section's number of two parts or more ("3.1
/// Encoder and Decoder Stacks", "3.2.1 Scaled Dot-Product Attention"): one level down for each part.
pub fn numbered_heading(text: &str) -> Option<&'static str> {
    let text = text.trim();
    // (the number can stand right before the words, where the space between them is only a gap)
    let (number, rest) = text.split_at(text.find(|c: char| !c.is_ascii_digit() && c != '.')?);
    let parts: Vec<&str> = number.trim_end_matches('.').split('.').collect();
    let numbers = parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()));
    let rest = rest.trim();
    let words = rest.starts_with(char::is_uppercase) && rest.chars().filter(|c| c.is_alphabetic()).count() > 2 && !rest.ends_with(['.', ',', ';', ':']);
    (numbers && words && text.chars().count() <= 80).then(|| ["H3", "H4", "H5", "H6"][(parts.len() - 2).min(3)])
}

/// How a suggestion reads: "heading 1", "a list item", "an artifact", "a figure".
pub fn suggest_words(s: Suggest) -> String {
    match s {
        Suggest::Role(r) if r.len() == 2 && r.starts_with('H') => format!("heading {}", &r[1..]),
        Suggest::Role("Figure") => "a figure".into(),
        Suggest::Role("P") => "a paragraph".into(),
        Suggest::Role(r) => format!("{r}"),
        Suggest::List => "a list item".into(),
        Suggest::Artifact => "an artifact".into(),
    }
}

/// How far apart two boxes lie: the gaps between them across and up, added.
fn apart(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let gap = |i: usize| (a[i] - b[i + 2]).max(b[i] - a[i + 2]).max(0.0);
    gap(0) + gap(1)
}

/// The element after this one under the same parent.
fn next_elem(d: &PdfDoc, e: ObjectId) -> Option<ObjectId> {
    let p = d.tree.nodes.get(&e)?.parent?;
    d.tree.nodes.get(&p)?.elem_kids().skip_while(|k| *k != e).nth(1)
}

/// The block an element sits in, for placing a new block next to it: the element itself, or
/// the ancestor of it whose parent is a grouping element (Document, Sect, Div…) or the top.
pub(crate) fn block_of(d: &PdfDoc, e: ObjectId) -> ObjectId {
    let mut cur = e;
    for _ in 0..400 {
        match d.tree.nodes.get(&cur).and_then(|n| n.parent) {
            Some(p) if !crate::checks::GROUPING_TYPES.contains(&d.tree.nodes[&p].role()) => cur = p,
            _ => break,
        }
    }
    cur
}

/// Where a new tag for content starting at `item` on `page` belongs in reading order: after
/// the block holding the nearest tagged content before it, or before the block holding the
/// nearest tagged content after it. (None, Inside) when nothing is tagged yet: the end of the
/// document, which is then also its start.
pub fn reading_order_place(d: &PdfDoc, page: usize, item: usize) -> (Option<ObjectId>, crate::model::InsertPos) {
    use crate::model::InsertPos;
    let o = owners(d);
    let owner = |p: usize, it: &Item| -> Option<ObjectId> {
        if it.in_artifact {
            return None;
        }
        it.mcid.and_then(|(stm, m)| o.get(&(p, stm, m)).copied())
    };
    // before it: this page from the item back, then the pages before from their ends
    for p in (0..=page).rev() {
        let Some(pc) = d.content.get(p) else { continue };
        let end = if p == page { item.min(pc.items.len()) } else { pc.items.len() };
        if let Some(t) = pc.items[..end].iter().rev().find_map(|it| owner(p, it)) {
            return (Some(block_of(d, t)), InsertPos::After);
        }
    }
    for p in page..d.content.len() {
        let pc = &d.content[p];
        let start = if p == page { (item + 1).min(pc.items.len()) } else { 0 };
        if let Some(t) = pc.items[start..].iter().find_map(|it| owner(p, it)) {
            return (Some(block_of(d, t)), InsertPos::Before);
        }
    }
    (None, InsertPos::Inside)
}

/// The gutter between two columns: the free x nearest the middle of the page with narrow boxes
/// (under 55% of the page width) on both sides, three or more each. When both sides hold lines
/// of text (a fifth of the page wide or more, as a rule), a box across counts only with column
/// text above and below it on both sides: a title, a line of authors or a page number set above
/// or below the columns doesn't stop them being found, and neither does a form set under or above
/// them when some eight lines of text (a third of the page wide, as a rule) stand in both columns
/// with nothing across, not even a drawn line (at the heights in `breaks`); there the columns are
/// only where they stand, and the form is read row by row. (A form's short answers at the right,
/// "Yes" and "No", are no column.) With it, the heights between which it runs.
fn gutter(boxes: &[[f64; 4]], breaks: &[f64], page_box: &[f64; 4]) -> Option<(f64, Vec<(f64, f64)>)> {
    let w = (page_box[2] - page_box[0]).max(1.0);
    let narrow: Vec<&[f64; 4]> = boxes.iter().filter(|b| b[2] - b[0] < 0.55 * w).collect();
    let mut gutter: Option<(f64, Vec<(f64, f64)>)> = None;
    let mut best = f64::MAX;
    let mut x = page_box[0] + 0.3 * w;
    while x <= page_box[0] + 0.7 * w {
        let lefts: Vec<&&[f64; 4]> = narrow.iter().filter(|b| b[2] <= x).collect();
        let rights: Vec<&&[f64; 4]> = narrow.iter().filter(|b| b[0] >= x).collect();
        let among = |b: &[f64; 4], side: &[&&[f64; 4]]| side.iter().any(|o| o[1] >= b[3]) && side.iter().any(|o| o[3] <= b[1]);
        let lines = |side: &[&&[f64; 4]]| !side.is_empty() && side.iter().map(|o| o[2] - o[0]).sum::<f64>() / side.len() as f64 >= 0.2 * w;
        let columns = lines(&lefts) && lines(&rights);
        let across: Vec<&&[f64; 4]> = narrow.iter().filter(|b| b[0] < x && b[2] > x && (!columns || (among(b, &lefts) && among(b, &rights)))).collect();
        let long: Vec<(f64, f64)> = {
            let mut at: Vec<f64> = boxes.iter().filter(|b| b[0] < x && b[2] > x).map(|b| (b[1] + b[3]) / 2.0).chain(breaks.iter().copied()).chain([f64::MIN, f64::MAX]).collect();
            at.sort_by(f64::total_cmp);
            // the height of the wide text (a box can hold a line, or a whole paragraph): eight
            // lines of small text make columns, and then two lines do beside them
            let prose = |side: &[&&[f64; 4]], y: &[f64]| side.iter().filter(|o| o[1] >= y[0] && o[3] <= y[1] && o[2] - o[0] >= 0.3 * w).map(|o| o[3] - o[1]).sum::<f64>();
            let both: Vec<(f64, (f64, f64))> = at.windows(2).map(|y| (prose(&lefts, y).min(prose(&rights, y)), (y[0], y[1]))).collect();
            if both.iter().any(|(h, _)| *h >= 64.0) { both.into_iter().filter(|(h, _)| *h >= 16.0).map(|(_, y)| y).collect() } else { vec![] }
        };
        let crossed = !across.is_empty() && long.is_empty();
        let left = lefts.len();
        let right = rights.len();
        let off = (x - (page_box[0] + w / 2.0)).abs();
        if !crossed && left >= 3 && right >= 3 && off < best {
            best = off;
            // in the middle of the gap it is in, so a line that ends in a space doesn't reach over it
            let from = lefts.iter().map(|b| b[2]).fold(f64::MIN, f64::max);
            let to = rights.iter().map(|b| b[0]).fold(f64::MAX, f64::min);
            gutter = Some(((from + to) / 2.0, if across.is_empty() { vec![(f64::MIN, f64::MAX)] } else { long }));
        }
        x += 2.0;
    }
    gutter
}

/// A page's columns: the gutters between them, from left to right, and the heights between which
/// they stand (all of the page, as a rule).
#[derive(Default)]
pub struct Columns {
    pub gutters: Vec<f64>,
    stretches: Vec<(f64, f64)>,
}

impl Columns {
    /// The column a box stands in, counted from 0, or none when it stands across a gutter or
    /// above or below the columns.
    pub fn of(&self, b: &[f64; 4]) -> Option<usize> {
        let y = (b[1] + b[3]) / 2.0;
        let c = self.gutters.iter().filter(|g| b[0] >= **g).count();
        (self.stretches.iter().any(|s| y > s.0 && y < s.1) && self.gutters.get(c).is_none_or(|g| b[2] <= *g)).then_some(c)
    }
}

/// The lines drawn over most of the page's width: each ends what stands above it.
pub fn breaks(rules: &[[f64; 4]], page_box: &[f64; 4]) -> Vec<crate::ruled::Rule> {
    crate::ruled::joined(rules, true).into_iter().filter(|r| r.to - r.from >= 0.7 * (page_box[2] - page_box[0])).collect()
}

/// The columns of a page: the gutter nearest its middle, and inside a column so found the next,
/// where text fills a quarter of the page's height on both sides of it and next to nothing
/// stands across (three columns or four).
pub fn columns(boxes: &[[f64; 4]], rules: &[[f64; 4]], page_box: &[f64; 4]) -> Columns {
    let breaks: Vec<f64> = breaks(rules, page_box).iter().map(|r| r.at).collect();
    let Some((g, stretches)) = gutter(boxes, &breaks, page_box) else { return Columns::default() };
    let mut out = vec![g];
    let high = 0.25 * (page_box[3] - page_box[1]);
    let mut look = vec![(page_box[0], g), (g, page_box[2])];
    while let Some((from, to)) = look.pop() {
        let here: Vec<&[f64; 4]> = boxes.iter().filter(|b| b[0] >= from && b[2] <= to).collect();
        let (lo, hi) = here.iter().fold((f64::MAX, f64::MIN), |(l, h), b| (l.min(b[0]), h.max(b[2])));
        let filled = |f: &dyn Fn(&[f64; 4]) -> bool| here.iter().filter(|b| f(b)).map(|b| b[3] - b[1]).sum::<f64>();
        let mut best: Option<(f64, f64)> = None;
        let mut x = lo + 0.25 * (hi - lo);
        while x < lo + 0.75 * (hi - lo) {
            let (left, right) = (filled(&|b| b[2] <= x), filled(&|b| b[0] >= x));
            let across = filled(&|b| b[0] < x && b[2] > x);
            let off = (x - (lo + hi) / 2.0).abs();
            if left >= high && right >= high && across <= 0.1 * (left + right) && best.is_none_or(|b| off < b.0) {
                best = Some((off, x));
            }
            x += 2.0;
        }
        if let Some((_, x)) = best {
            // in the middle of the gap it is in, so a line that ends in a space doesn't reach over it
            let left = here.iter().filter(|b| b[2] <= x).map(|b| b[2]).fold(f64::MIN, f64::max);
            let right = here.iter().filter(|b| b[0] >= x).map(|b| b[0]).fold(f64::MAX, f64::min);
            let x = (left + right) / 2.0;
            out.push(x);
            look.extend([(from, x), (x, to)]);
        }
    }
    out.sort_by(f64::total_cmp);
    Columns { gutters: out, stretches }
}

/// A page's entries top to bottom, column by column: a gap running down the middle part of
/// the page, crossed by no narrower entry, splits it into columns (see `columns`); entries wider
/// than a column (a title, a wide figure) start a new band, and inside a band the columns are read
/// from left to right. A form's boxes are read one after another (see `boxes`), each as a page of
/// its own. Drawn lines and shapes stay at the end. Returns indices into `es`.
pub fn visual_order(es: &[Entry], rules: &[[f64; 4]], page_box: &[f64; 4], parts: &crate::boxes::Boxes) -> Vec<usize> {
    let (content, rest): (Vec<usize>, Vec<usize>) = (0..es.len()).partition(|i| !matches!(es[*i].what, What::Shapes(_)));
    let mut out: Vec<usize> = vec![];
    for k in 0..parts.parts.len() {
        let here: Vec<usize> = content.iter().copied().filter(|i| parts.of(&es[*i].bbox) == k).collect();
        out.extend(part_order(es, here, rules, page_box, parts.parts[k].beside));
    }
    out.extend(rest);
    out
}

/// A page's boxes, when it is a form (see `boxes`).
pub fn page_boxes(d: &PdfDoc, page: usize, es: &[Entry], page_box: &[f64; 4]) -> crate::boxes::Boxes {
    let pc = &d.content[page];
    let filled: Vec<[f64; 4]> = es.iter().filter(|e| e.field.is_some() || e.blank.is_some()).map(|e| e.bbox).collect();
    let drawn: HashSet<usize> = drawings(pc, page_box).into_iter().flatten().collect();
    let whole: Vec<[f64; 4]> = crate::ruled::tables(pc, |i, it| it.kind == Kind::Text && !drawn.contains(&i)).into_iter().map(|t| t.bbox)
        .filter(|t| !filled.iter().any(|b| b[0] < t[2] && t[0] < b[2] && b[1] < t[3] && t[1] < b[3])).collect();
    crate::boxes::boxes(pc, &whole, &drawn, es.iter().any(|e| e.field.is_some()))
}

fn part_order(es: &[Entry], content: Vec<usize>, rules: &[[f64; 4]], page_box: &[f64; 4], beside: bool) -> Vec<usize> {
    let columns = if beside { Columns::default() } else { columns(&content.iter().map(|i| es[*i].bbox).collect::<Vec<_>>(), rules, page_box) };
    let top = |i: &usize| -es[*i].bbox[3];
    let by_top = |v: &mut Vec<usize>| v.sort_by(|a, b| top(a).total_cmp(&top(b)).then(es[*a].bbox[0].total_cmp(&es[*b].bbox[0])));
    // lines top to bottom (entries side by side form a line), left to right in a line; sorted in
    // two steps, as "same line" isn't an order a sort can use
    let by_line = |mut v: Vec<usize>| -> Vec<usize> {
        by_top(&mut v);
        let mut lines: Vec<Vec<usize>> = vec![];
        for i in v {
            match lines.last_mut() {
                Some(l) if same_line(&es[l[0]].bbox, &es[i].bbox) => l.push(i),
                _ => lines.push(vec![i]),
            }
        }
        for l in lines.iter_mut() {
            l.sort_by(|a, b| es[*a].bbox[0].total_cmp(&es[*b].bbox[0]));
        }
        lines.concat()
    };
    let mut out: Vec<usize> = vec![];
    match columns.gutters.len() {
        0 => out = by_line(content),
        n => {
            let wide = by_line(content.iter().copied().filter(|i| columns.of(&es[*i].bbox).is_none()).collect());
            let mut placed = vec![false; es.len()];
            let mut band_top = f64::MAX;
            for wi in wide.iter().copied().map(Some).chain(std::iter::once(None)) {
                // the band above this wide entry (or the rest of the page)
                let floor = wi.map(|i| es[i].bbox[3]).unwrap_or(f64::MIN);
                for side in 0..=n {
                    let mut col: Vec<usize> = content.iter().copied().filter(|i| !placed[*i] && *i != wi.unwrap_or(usize::MAX) && columns.of(&es[*i].bbox) == Some(side) && es[*i].bbox[3] <= band_top && es[*i].bbox[3] > floor).collect();
                    by_top(&mut col);
                    for i in col {
                        placed[i] = true;
                        out.push(i);
                    }
                }
                if let Some(i) = wi {
                    placed[i] = true;
                    out.push(i);
                    band_top = es[i].bbox[1];
                }
            }
            // anything left (in no band): in the file's order
            out.extend(content.iter().copied().filter(|i| !placed[*i]));
        }
    }
    out
}

/// How far the file's order is from the order on the page: the share of neighbouring entries
/// (in the file's order) that go backwards in `visual_order`. Above a quarter, the page is
/// drawn out of reading order.
pub fn out_of_order(es: &[Entry], v: &[usize]) -> f64 {
    let mut rank = vec![0usize; es.len()];
    for (r, i) in v.iter().enumerate() {
        rank[*i] = r;
    }
    // page content only: fields come where their labels are
    let content: Vec<usize> = (0..es.len()).filter(|i| matches!(es[*i].what, What::Text | What::Picture | What::Drawing(_))).collect();
    if content.len() < 4 {
        return 0.0;
    }
    let back = content.windows(2).filter(|w| rank[w[1]] < rank[w[0]]).count();
    back as f64 / (content.len() - 1) as f64
}

/// Where a new tag belongs among entries in a given order (the whole document, as the list
/// shows it): after the block of the nearest tagged entry before `at`, else before the block of
/// the nearest tagged entry after it.
pub fn place_among(d: &PdfDoc, states: &[State], at: usize) -> (Option<ObjectId>, crate::model::InsertPos) {
    use crate::model::InsertPos;
    if let Some(t) = states[..at.min(states.len())].iter().rev().find_map(|s| if let State::Tagged(t) = s { Some(*t) } else { None }) {
        return (Some(block_of(d, t)), InsertPos::After);
    }
    if let Some(t) = states.iter().skip(at + 1).find_map(|s| if let State::Tagged(t) = s { Some(*t) } else { None }) {
        return (Some(block_of(d, t)), InsertPos::Before);
    }
    (None, InsertPos::Inside)
}

/// What tagging from the list makes of its entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickTag<'a> {
    Role(&'a str),
    /// A table: rows of cells, the first row its column headers.
    Table,
    List,
    Artifact,
}

/// The tag a suggestion makes.
pub fn quick_for(s: Suggest) -> QuickTag<'static> {
    match s {
        Suggest::Role(r) => QuickTag::Role(r),
        Suggest::List => QuickTag::List,
        Suggest::Artifact => QuickTag::Artifact,
    }
}

/// What tagging from the list did: the new tag (none for artifacts), what it did in words, and
/// the last entry's page and item (where the list goes on from).
pub struct Tagged {
    pub id: Option<ObjectId>,
    pub what: String,
    pub last: (usize, usize),
}

/// What naming fields did: each field named (its entry and name), how many were put in a Form
/// tag, radio choices renamed, fields with nothing to name them from, fields that kept the name
/// they had, how many of those were put in a Form tag, and whether the entries held any field at all.
#[derive(Default)]
pub struct Named {
    pub named: Vec<(Entry, String)>,
    pub tagged: usize,
    pub renamed: usize,
    pub nothing: usize,
    pub kept: usize,
    pub placed: usize,
    pub no_fields: bool,
    /// Names that more than one field of a page has: the page and the name.
    pub alike: Vec<(usize, String)>,
    /// Fields that had a name another field of their page had too, and the name of its own each got.
    pub apart: Vec<(Entry, String)>,
}

/// What making fields from blanks did: each blank and its name, text fields and check boxes
/// made, blanks with no name, and blanks that couldn't be tagged.
#[derive(Default)]
pub struct Made {
    pub made: Vec<(crate::forms::Blank, String)>,
    pub texts: usize,
    pub boxes: usize,
    pub unnamed: usize,
    pub errors: usize,
}

/// The Content list of a whole document, worked out once: every page's entries, the hints that
/// suggest tags, each page's entries top to bottom by column and whether the file draws it out
/// of order, and the page boxes. The window and the MCP server both tag through it, so they
/// follow the same rules. Entries are known by key: (page, first item).
pub struct Listing {
    pub shapes: bool,
    pub hints: Hints,
    pub pages: Vec<Vec<Entry>>,
    pub visual: Vec<Vec<usize>>,
    pub scrambled: Vec<bool>,
    pub boxes: Vec<[f64; 4]>,
}

impl Listing {
    pub fn new(d: &PdfDoc, shapes: bool) -> Listing {
        let pages = all_entries(d, &owners(d), shapes);
        let boxes: Vec<[f64; 4]> = (0..d.pages.len()).map(|p| page_box(d, p)).collect();
        let hints = hints(&pages, &boxes, body_size(d));
        let visual: Vec<Vec<usize>> = pages.iter().zip(&boxes).enumerate().map(|(p, (es, b))| visual_order(es, &d.content[p].rules, b, &page_boxes(d, p, es, b))).collect();
        let scrambled = pages.iter().zip(&visual).map(|(es, v)| out_of_order(es, v) > 0.25).collect();
        Listing { shapes, hints, pages, visual, scrambled, boxes }
    }

    /// The entry with this key.
    pub fn entry(&self, k: (usize, usize)) -> Option<&Entry> {
        self.pages.get(k.0).and_then(|es| es.iter().find(|e| e.items[0] == k.1))
    }

    /// The entries with these keys, in list order (keys that match nothing are left out).
    pub fn entries(&self, keys: &[(usize, usize)]) -> Vec<Entry> {
        let mut out: Vec<Entry> = keys.iter().filter_map(|k| self.entry(*k)).cloned().collect();
        out.sort_by_key(|e| (e.page, e.items[0]));
        out.dedup_by_key(|e| (e.page, e.items[0]));
        out
    }

    /// The entries with these keys, and their items a page at a time (in reading order).
    pub fn parts(&self, keys: &[(usize, usize)]) -> Result<(Vec<(usize, Vec<usize>)>, Vec<Entry>), String> {
        let es = self.entries(keys);
        if es.is_empty() {
            return Err("Choose an entry first.".into());
        }
        let mut parts: Vec<(usize, Vec<usize>)> = vec![];
        for e in &es {
            match parts.last_mut() {
                Some((p, items)) if *p == e.page => items.extend(e.items.iter().copied()),
                _ => parts.push((e.page, e.items.clone())),
            }
        }
        for (_, items) in parts.iter_mut() {
            items.sort_unstable();
            items.dedup();
        }
        Ok((parts, es))
    }

    /// Where a new tag for the entry with this key belongs: among the entries top to bottom by
    /// column when `by_columns`, else by the file's order.
    /// Form fields count as the list places them (after their labels), so a label tagged after
    /// its field is made goes before the field's Form tag.
    pub fn place(&self, d: &PdfDoc, k: (usize, usize), by_columns: bool) -> (Option<ObjectId>, crate::model::InsertPos) {
        let mut states = vec![];
        let mut at = 0;
        for (p, es) in self.pages.iter().enumerate() {
            let order: Vec<usize> = if by_columns { self.visual[p].clone() } else { (0..es.len()).collect() };
            for i in &order {
                let e = &self.pages[p][*i];
                if (e.page, e.items[0]) == k {
                    at = states.len();
                }
                states.push(e.state);
            }
        }
        place_among(d, &states, at)
    }

    /// Where a field's Form tag goes: after the tag holding the text that labels it (in a list,
    /// inside the item the label is in), and after the Form tags of the fields before it that
    /// stand there already; else where its label (or the field itself) belongs in reading order.
    pub fn field_place(&self, d: &PdfDoc, e: &Entry, by_columns: bool) -> (Option<ObjectId>, crate::model::InsertPos) {
        use crate::model::InsertPos;
        // the text with the label's words that lies nearest the field
        let label = e.label.as_ref().and_then(|l| self.pages[e.page].iter().filter(|x| x.what == What::Text && crate::forms::clean_label(&x.text) == *l).min_by(|a, b| apart(&a.bbox, &e.bbox).total_cmp(&apart(&b.bbox, &e.bbox))));
        let Some(State::Tagged(mut t)) = label.map(|l| l.state) else {
            let at = label.map(|l| (l.page, l.items[0])).unwrap_or((e.page, e.items[0]));
            return self.place(d, at, by_columns);
        };
        // the Form tags of the fields read before this one
        let key = (e.page, e.items[0]);
        let earlier: HashSet<ObjectId> = self.pages.iter().flatten().take_while(|x| (x.page, x.items[0]) != key).filter_map(|x| x.field.as_ref().and_then(|f| f.owner)).collect();
        let role = |id: ObjectId| d.tree.nodes.get(&id).map(|n| n.role().to_string()).unwrap_or_default();
        if role(t) == "Lbl" {
            // the item's number or letter: the field goes with the item's text
            let body = d.tree.nodes.get(&t).and_then(|n| n.parent).and_then(|li| d.tree.nodes[&li].elem_kids().find(|k| role(*k) == "LBody"));
            t = body.unwrap_or(t);
        }
        if role(t) == "LBody" {
            // after the item's own text and the fields before this one, before what else it holds
            let next = d.tree.nodes[&t].elem_kids().find(|k| !earlier.contains(k));
            return match next {
                Some(k) => (Some(k), InsertPos::Before),
                None => (Some(t), InsertPos::Inside),
            };
        }
        let mut cur = t;
        for _ in 0..400 {
            match d.tree.nodes.get(&cur).and_then(|n| n.parent) {
                Some(p) if role(p) != "LBody" && !crate::checks::GROUPING_TYPES.contains(&role(p).as_str()) => cur = p,
                _ => break,
            }
        }
        while let Some(next) = next_elem(d, cur).filter(|n| earlier.contains(n)) {
            cur = next;
        }
        (Some(cur), InsertPos::After)
    }

    /// The suggestion for an entry.
    pub fn suggest(&self, e: &Entry) -> (Suggest, String) {
        self.hints.suggest(e, &self.boxes[e.page])
    }

    /// Tags the entries with these keys in one go, in reading order (artifacts need no place).
    /// One undo step.
    pub fn tag(&self, d: &mut PdfDoc, keys: &[(usize, usize)], how: QuickTag, by_columns: bool) -> Result<Tagged, String> {
        use crate::model::InsertPos;
        let (parts, es) = self.parts(keys)?;
        let last = parts.last().map(|(p, v)| (*p, *v.last().unwrap())).unwrap();
        let first = es.first().map(|e| (e.page, e.items[0])).unwrap();
        let (target, pos) = self.place(d, first, by_columns);
        let r = match how {
            QuickTag::Role(s) => d.tag_parts(&parts, s, false, target, pos),
            QuickTag::Artifact => d.tag_parts(&parts, "", true, None, InsertPos::Inside),
            QuickTag::List => {
                let lines: Vec<(usize, Vec<usize>)> = es.iter().flat_map(|e| if e.lines.len() > 1 { e.lines.iter().map(|l| (e.page, l.clone())).collect::<Vec<_>>() } else { vec![(e.page, e.items.clone())] }).collect();
                d.tag_list(&lines, target, pos)
            }
            QuickTag::Table => {
                let items: Vec<(usize, usize)> = parts.iter().flat_map(|(p, v)| v.iter().map(move |i| (*p, *i))).collect();
                tag_items_as_table(d, &items, target, pos)
            }
        };
        let (id, _) = r.map_err(|e| if e == crate::model::NOTHING_TO_TAG { "Nothing here can be tagged.".to_string() } else { e })?;
        let what = match how {
            QuickTag::Role(s) => format!("Tagged as {s}."),
            QuickTag::Artifact => "Marked as an artifact.".to_string(),
            QuickTag::List => format!("Tagged as a list of {} items.", es.iter().map(|e| e.lines.len().max(1)).sum::<usize>()),
            QuickTag::Table => {
                let (rows, cols) = id.and_then(|t| d.tree.nodes.get(&t)).map(|t| {
                    let trs: Vec<ObjectId> = t.elem_kids().collect();
                    let cols = trs.first().and_then(|r| d.tree.nodes.get(r)).map(|r| r.elem_kids().count()).unwrap_or(0);
                    (trs.len(), cols)
                }).unwrap_or((0, 0));
                format!("Tagged as a table of {rows} rows and {cols} columns; the first row is its column headers.")
            }
        };
        Ok(Tagged { id, what, last })
    }

    /// Names one field (an empty name takes it off) and puts it in a Form tag if it isn't in
    /// one, as one undo step. Returns whether it was put in a Form tag, None when the key isn't a
    /// field.
    pub fn set_field(&self, d: &mut PdfDoc, k: (usize, usize), name: &str, required: Option<bool>, by_columns: bool) -> Option<bool> {
        let e = self.entry(k)?;
        let f = e.field.as_ref()?;
        let (target, pos) = self.field_place(d, e, by_columns);
        d.one_step(|d| {
            d.snapshot();
            crate::forms::name_field(d, f.field, name, required);
            if f.owner.is_none() {
                crate::forms::tag_field(d, f.annot, f.page, target, pos);
            }
            d.touched();
        });
        Some(f.owner.is_none())
    }

    /// Names fields from what the form offers, else the text beside them, and puts each in a
    /// Form tag. With `all` (or several keys), fields that have a name keep it, and those in no
    /// Form tag are put in one. Radio buttons
    /// whose choices say nothing ("Choice1") are named after the text beside them, when every
    /// button in the group has one and they differ. One undo step.
    pub fn name_fields(&self, d: &mut PdfDoc, keys: &[(usize, usize)], all: bool, by_columns: bool) -> Named {
        /// The names that more than one field of a page has: the page and the name.
        fn alike<'a>(names: impl Iterator<Item = (usize, &'a str)>) -> Vec<(usize, String)> {
            let mut seen: HashMap<(usize, &str), usize> = HashMap::new();
            for (p, n) in names {
                *seen.entry((p, n.trim())).or_default() += 1;
            }
            let mut alike: Vec<(usize, String)> = seen.into_iter().filter(|(_, c)| *c > 1).map(|((p, n), _)| (p, n.to_string())).collect();
            alike.sort();
            alike
        }
        let es = self.entries(keys);
        let mut out = Named { no_fields: es.iter().all(|e| e.field.is_none()), ..Default::default() };
        let mut jobs: Vec<(Entry, Option<String>, (Option<ObjectId>, crate::model::InsertPos))> = vec![];
        for e in es.iter().filter(|e| e.field.is_some()) {
            let f = e.field.as_ref().unwrap();
            if f.tu.is_some() && (all || keys.len() > 1) {
                out.kept += 1;
                if f.owner.is_none() {
                    out.placed += 1;
                    jobs.push((e.clone(), None, self.field_place(d, e, by_columns)));
                }
                continue;
            }
            match crate::forms::offer(f, e.label.as_deref()) {
                Some(n) => jobs.push((e.clone(), Some(n), self.field_place(d, e, by_columns))),
                None => out.nothing += 1,
            }
        }
        // Fields of one kind side by side that the page's words gave one name: each takes the
        // words that set it apart, those on the left of each box to tick ("Spouse: Yes"), else
        // those over each one's column ("Dependent 2: Relationship"). Only when every one of
        // them gets words of its own; fields of one name in different rows are left, and told.
        let level = |a: &[f64; 4], b: &[f64; 4]| a[3].min(b[3]) - a[1].max(b[1]) > 0.4 * (a[3] - a[1]).min(b[3] - b[1]).max(1.0);
        let clean = |t: &Entry| crate::forms::clean_label(&t.text);
        let words = |page: usize| self.pages[page].iter().filter(|t| t.what == What::Text && t.text.chars().any(char::is_alphanumeric));
        let from_page: Vec<bool> = jobs.iter().map(|j| j.1.is_some() && j.0.field.as_ref().is_some_and(|f| f.offered.is_none() && f.kind != crate::forms::FieldKind::Radio)).collect();
        let kinds: Vec<crate::forms::FieldKind> = jobs.iter().map(|j| j.0.field.as_ref().unwrap().kind).collect();
        let kind = |k: usize| kinds[k];
        let at: Vec<(usize, [f64; 4])> = jobs.iter().map(|j| (j.0.page, j.0.bbox)).collect();
        let mut names: Vec<Option<String>> = jobs.iter().map(|j| j.1.clone()).collect();
        // the words over each of these fields' columns: none stands twice in its line, and all are level
        // (a box to tick and the words after it are one: "[ ] Full-time student")
        let answers: Vec<(usize, [f64; 4], String)> = jobs.iter().filter(|j| j.0.field.as_ref().is_some_and(|f| f.kind == crate::forms::FieldKind::Check)).filter_map(|j| Some((j.0.page, j.0.bbox, j.1.clone()?))).collect();
        let answer = |page: usize, t: &Entry| answers.iter().any(|(p, b, n)| *p == page && level(b, &t.bbox) && *n == clean(t));
        let heads = |ks: &[usize], name: &str, names: &[Option<String>]| -> Option<Vec<String>> {
            let page = at[ks[0]].0;
            let found: Vec<&Entry> = ks.iter().filter_map(|k| {
                let mut r = at[*k].1;
                if let Some(t) = words(page).find(|t| kind(*k) == crate::forms::FieldKind::Check && level(&t.bbox, &r) && t.bbox[0] >= r[2] - 2.0 && t.bbox[0] - r[2] < 30.0 && clean(t) == name) {
                    r[2] = t.bbox[2];
                }
                words(page).filter(|t| !names.iter().enumerate().any(|(o, n)| !ks.contains(&o) && at[o].0 == page && n.as_deref() == Some(clean(t).as_str())))
                    .filter(|t| t.bbox[1] >= r[3] - 2.0 && t.bbox[1] - r[3] < 120.0 && t.bbox[0] < r[2] && t.bbox[2] > r[0] && clean(t) != name && !clean(t).is_empty() && clean(t).chars().count() <= 120)
                    .filter(|t| !words(page).any(|o| o.items != t.items && level(&o.bbox, &t.bbox) && clean(o) == clean(t)))
                    .min_by(|a, b| (a.bbox[1] - r[3]).total_cmp(&(b.bbox[1] - r[3])))
            }).collect();
            let own = found.len() == ks.len() && found.iter().all(|t| level(&t.bbox, &found[0].bbox) && found.iter().filter(|o| o.items == t.items).count() == 1);
            own.then(|| found.iter().map(|t| clean(t)).collect())
        };
        // a row of three or more fields to write in after one label, with no words between them
        // ("(1) First name [  ] [  ] [  ] [  ]"): the label is each one's, under its column's words
        let mut rows: Vec<Vec<usize>> = vec![];
        for k in (0..jobs.len()).filter(|k| from_page[*k] && kind(*k) != crate::forms::FieldKind::Check) {
            match rows.iter_mut().find(|r| at[r[0]].0 == at[k].0 && kind(r[0]) == kind(k) && level(&at[r[0]].1, &at[k].1)) {
                Some(r) => r.push(k),
                None => rows.push(vec![k]),
            }
        }
        let mut led: Vec<(Vec<usize>, String, Vec<Option<String>>)> = vec![];
        for mut ks in rows.into_iter().filter(|r| r.len() >= 3) {
            ks.sort_by(|a, b| at[*a].1[0].total_cmp(&at[*b].1[0]));
            let (page, lead, last) = (at[ks[0]].0, at[ks[0]].1, at[ks[ks.len() - 1]].1);
            let name = names[ks[0]].clone().unwrap();
            let labelled = words(page).any(|t| level(&t.bbox, &lead) && t.bbox[2] <= lead[0] + 2.0 && clean(t) == name);
            let between = words(page).any(|t| level(&t.bbox, &lead) && t.bbox[2] > lead[0] + 2.0 && t.bbox[0] < last[2]);
            if labelled && !between {
                let before = ks.iter().map(|k| names[*k].replace(name.clone())).collect();
                led.push((ks, name, before));
            }
        }
        for (ks, name, before) in led {
            match heads(&ks, &name, &names) {
                Some(hs) => ks.iter().zip(hs).for_each(|(k, h)| names[*k] = Some(format!("{h}: {name}"))),
                None => ks.iter().zip(before).for_each(|(k, b)| names[*k] = b),
            }
        }
        let mut beside: HashMap<usize, String> = HashMap::new();
        for step in 0..2 {
            let mut sets: Vec<Vec<usize>> = vec![];
            for k in (0..jobs.len()).filter(|k| from_page[*k]) {
                let same = |o: usize| at[o].0 == at[k].0 && names[o] == names[k] && kind(o) == kind(k) && level(&at[o].1, &at[k].1);
                match sets.iter_mut().find(|s| same(s[0])) {
                    Some(s) => s.push(k),
                    None => sets.push(vec![k]),
                }
            }
            for ks in sets.into_iter().filter(|ks| ks.len() > 1) {
                let (page, name) = (at[ks[0]].0, names[ks[0]].clone().unwrap());
                // (words that run on through the fields are the whole row's: "Born MM [ ] DD [ ] YYYY [ ]")
                if words(page).any(|t| clean(t) == name && ks.iter().any(|k| level(&t.bbox, &at[*k].1) && t.bbox[0] < at[*k].1[0] && t.bbox[2] > at[*k].1[2])) {
                    continue;
                }
                if step == 1 {
                    if let Some(hs) = heads(&ks, &name, &names) {
                        for (k, h) in ks.iter().zip(hs) {
                            let with = beside.get(k).map(|b| format!("{b}: ")).unwrap_or_default();
                            names[*k] = Some(format!("{h}: {with}{name}"));
                        }
                    }
                    continue;
                }
                if kind(ks[0]) != crate::forms::FieldKind::Check {
                    continue;
                }
                let found: Vec<Option<String>> = ks.iter().map(|k| {
                    let r = at[*k].1;
                    words(page).filter(|t| !answer(page, t) && clean(t).chars().filter(|c| c.is_alphabetic()).count() > 1 && level(&t.bbox, &r) && t.bbox[2] <= r[0] + 2.0 && r[0] - t.bbox[2] < 220.0).min_by(|a, b| (r[0] - a.bbox[2]).total_cmp(&(r[0] - b.bbox[2])))
                        .map(clean).filter(|t| !t.is_empty() && t.chars().count() <= 120)
                }).collect();
                if found.iter().all(|c| c.as_ref().is_some_and(|c| found.iter().filter(|o| o.as_ref() == Some(c)).count() == 1)) {
                    for (k, c) in ks.iter().zip(&found) {
                        names[*k] = Some(format!("{}: {name}", c.as_ref().unwrap()));
                    }
                } else if let Some(s) = found[0].clone().filter(|_| found.iter().all(|c| *c == found[0])) {
                    for k in &ks {
                        beside.insert(*k, s.clone());
                    }
                }
            }
        }
        for (j, n) in jobs.iter_mut().zip(names) {
            j.1 = n;
        }
        // Fields of a page that still share a name (as a form can come with them: "Last name"
        // twice, "Check Yes" for every question) each get a name of their own, when every field
        // is named: with the words beside each when those differ ("b. Are you separated: Check
        // Yes"), else after the nearest field before it whose name no other has ("Last name,
        // after Your first name and middle initial"), else with its number among them. Groups
        // of radio buttons that share a name take the question each asks.
        struct One {
            page: usize,
            field: ObjectId,
            radio: bool,
            name: String,
            label: Option<String>,
            question: Option<String>,
            job: Option<usize>,
            entry: usize,
        }
        let mut ones: Vec<One> = vec![];
        for (ei, e) in es.iter().enumerate() {
            let Some(f) = e.field.as_ref() else { continue };
            let radio = f.kind == crate::forms::FieldKind::Radio;
            if radio && ones.iter().any(|o| o.field == f.field) {
                continue;
            }
            // (a job with no name only puts a field that has its name in a Form tag)
            let job = jobs.iter().position(|j| j.1.is_some() && j.0.field.as_ref().is_some_and(|g| g.annot == f.annot));
            let name = job.and_then(|k| jobs[k].1.clone()).or_else(|| f.tu.clone());
            if let Some(name) = name {
                ones.push(One { page: e.page, field: f.field, radio, name: name.trim().to_string(), label: e.label.as_deref().map(crate::forms::clean_label), question: f.question.clone(), job, entry: ei });
            }
        }
        let mut renames: Vec<(ObjectId, String)> = vec![];
        if all {
            let bare = |t: &str| t.trim().trim_end_matches(['.', ':']).to_lowercase();
            let mut sets: Vec<Vec<usize>> = vec![];
            for k in 0..ones.len() {
                match sets.iter_mut().find(|s| ones[s[0]].page == ones[k].page && ones[s[0]].radio == ones[k].radio && ones[s[0]].name == ones[k].name) {
                    Some(s) => s.push(k),
                    None => sets.push(vec![k]),
                }
            }
            let shared: Vec<bool> = (0..ones.len()).map(|k| sets.iter().any(|s| s.len() > 1 && s.contains(&k))).collect();
            let mut new: Vec<(usize, String)> = vec![];
            for ks in sets.iter().filter(|ks| ks.len() > 1) {
                let name = ones[ks[0]].name.clone();
                let distinct = |ws: &[Option<String>]| ws.iter().all(|w| w.as_ref().is_some_and(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3 && w.chars().count() <= 400 && bare(w) != bare(&name) && ws.iter().filter(|o| o.as_deref().map(bare) == Some(bare(w))).count() == 1));
                let plain = name.trim_end_matches(['.', ':']);
                let given: Vec<String> = if ones[ks[0]].radio {
                    let qs: Vec<Option<String>> = ks.iter().map(|k| ones[*k].question.clone()).collect();
                    // each takes its question when it has one no other has; the others their number
                    let own: Vec<bool> = qs.iter().map(|q| q.as_ref().is_some_and(|q| distinct(&[Some(q.clone())]) && qs.iter().filter(|o| o.as_ref().map(|o| bare(o)) == Some(bare(q))).count() == 1)).collect();
                    qs.into_iter().zip(own).enumerate().map(|(n, (q, own))| match q { Some(q) if own => q, _ => format!("{plain} ({} of {})", n + 1, ks.len()) }).collect()
                } else {
                    let labels: Vec<Option<String>> = ks.iter().map(|k| ones[*k].label.clone()).collect();
                    // the nearest field before it on the page with a name no other has
                    let before: Vec<Option<String>> = ks.iter().map(|k| (0..*k).rev().take_while(|o| ones[*o].page == ones[*k].page).find(|o| !shared[*o]).map(|o| ones[o].name.trim_end_matches(['.', ':']).to_string())).collect();
                    if distinct(&labels) {
                        labels.into_iter().flatten().map(|l| if l.ends_with(['?', '!', '.']) { format!("{l} {name}") } else { format!("{l}: {name}") }).collect()
                    } else if distinct(&before) {
                        before.into_iter().flatten().map(|b| format!("{plain}, after {b}")).collect()
                    } else {
                        (1..=ks.len()).map(|n| format!("{plain} ({n} of {})", ks.len())).collect()
                    }
                };
                new.extend(ks.iter().copied().zip(given));
            }
            for (k, n) in new {
                match ones[k].job {
                    Some(_) => {
                        let field = ones[k].field;
                        jobs.iter_mut().filter(|j| j.1.is_some() && j.0.field.as_ref().is_some_and(|g| g.field == field)).for_each(|j| j.1 = Some(n.clone()));
                    }
                    None => {
                        renames.push((ones[k].field, n.clone()));
                        out.apart.push((es[ones[k].entry].clone(), n.clone()));
                    }
                }
                ones[k].name = n;
            }
        }
        if jobs.is_empty() && renames.is_empty() {
            out.alike = alike(ones.iter().map(|o| (o.page, o.name.as_str())));
            return out;
        }
        // the radio groups named here: each button's widget, its choice and the text beside it
        let mut groups: Vec<(ObjectId, Vec<(ObjectId, String, String)>)> = vec![];
        // (and the groups that got a name of their own here)
        let renamed: Vec<&Entry> = ones.iter().filter(|o| o.radio && renames.iter().any(|(f, _)| *f == o.field)).map(|o| &es[o.entry]).collect();
        for e in jobs.iter().filter(|j| j.1.is_some()).map(|j| &j.0).chain(renamed) {
            let f = e.field.as_ref().unwrap();
            if f.kind != crate::forms::FieldKind::Radio || groups.iter().any(|(g, _)| *g == f.field) {
                continue;
            }
            let in_group = |x: &&Entry| x.field.as_ref().is_some_and(|g| g.field == f.field);
            let members: Vec<(ObjectId, String, String)> = self.pages.iter().flatten().filter(in_group).filter_map(|x| { let g = x.field.as_ref().unwrap(); Some((g.annot, g.choice.clone()?, x.label.clone()?)) }).collect();
            let count = self.pages.iter().flatten().filter(in_group).count();
            if members.len() == count && count > 1 {
                groups.push((f.field, members));
            }
        }
        d.one_step(|d| {
            d.snapshot();
            // a field that goes after the same tag as the field before it goes after that field
            let mut after: HashMap<ObjectId, ObjectId> = HashMap::new();
            for (e, n, (target, pos)) in &jobs {
                let f = e.field.as_ref().unwrap();
                if let Some(n) = n {
                    crate::forms::name_field(d, f.field, n, None);
                }
                if f.owner.is_none() {
                    let follows = target.filter(|_| *pos == crate::model::InsertPos::After);
                    let at = follows.and_then(|t| after.get(&t).copied()).or(*target);
                    let form = crate::forms::tag_field(d, f.annot, f.page, at, *pos);
                    if let Some(t) = follows {
                        after.insert(t, form);
                    }
                    out.tagged += n.is_some() as usize;
                }
            }
            for (field, n) in &renames {
                crate::forms::name_field(d, *field, n, None);
            }
            for (group, members) in &groups {
                let mut names: Vec<&str> = members.iter().map(|(_, _, l)| l.as_str()).collect();
                names.sort_unstable();
                names.dedup();
                if names.len() != members.len() {
                    continue;
                }
                for (annot, old, new) in members {
                    if crate::forms::choice_is_blank(old) && old != new {
                        crate::forms::rename_choice(d, *annot, *group, old, new);
                        out.renamed += 1;
                    }
                }
            }
            d.touched();
        });
        out.named = jobs.into_iter().filter_map(|(e, n, _)| Some((e, n?))).collect();
        // names that more than one of these fields on a page still has
        out.alike = alike(ones.iter().map(|o| (o.page, o.name.as_str())));
        out
    }

    /// Makes form fields from blanks: fillable fields, or fields of a printed form; each named
    /// from the text beside it (or, with `one`, the name given and whether it is a check box),
    /// in a Form tag after its label's. One undo step.
    pub fn make_fields(&self, d: &mut PdfDoc, keys: &[(usize, usize)], fillable: bool, one: Option<(String, bool)>, by_columns: bool) -> Made {
        use crate::forms::BlankKind;
        let mut out = Made::default();
        let mut jobs: Vec<(crate::forms::Blank, String, (Option<ObjectId>, crate::model::InsertPos))> = vec![];
        for e in self.entries(keys).iter().filter(|e| e.blank.is_some()) {
            let mut b = (**e.blank.as_ref().unwrap()).clone();
            let name = match &one {
                Some((n, check)) => {
                    b.kind = if *check { BlankKind::Box } else { BlankKind::Line };
                    n.clone()
                }
                None => e.label.clone().unwrap_or_default(),
            };
            if name.trim().is_empty() {
                out.unnamed += 1;
            }
            jobs.push((b, name, self.field_place(d, e, by_columns)));
        }
        if jobs.is_empty() {
            return out;
        }
        d.one_step(|d| {
            d.snapshot();
            for (b, n, (target, pos)) in &jobs {
                if fillable {
                    crate::forms::make_field(d, b, n, *target, *pos);
                } else if crate::forms::print_field(d, b, n, *target, *pos).is_err() {
                    out.errors += 1;
                }
            }
            d.refresh_content();
            d.touched();
        });
        out.texts = jobs.iter().filter(|j| j.0.kind == BlankKind::Line).count();
        out.boxes = jobs.iter().filter(|j| j.0.kind == BlankKind::Box).count();
        out.made = jobs.into_iter().map(|(b, n, _)| (b, n)).collect();
        out
    }
}

impl Made {
    /// What was made, in words: "a text field", "3 text fields and 1 check box".
    pub fn kinds(&self) -> String {
        let count = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        match (self.texts, self.boxes) {
            (1, 0) => "a text field".to_string(),
            (0, 1) => "a check box".to_string(),
            (t, 0) => count(t, "text field", "text fields"),
            (0, b) => count(b, "check box", "check boxes"),
            (t, b) => format!("{} and {}", count(t, "text field", "text fields"), count(b, "check box", "check boxes")),
        }
    }
}

/// How many entries on a page are still untagged, in words.
pub fn left_words(left: usize) -> String {
    match left {
        0 => "Nothing left untagged on this page.".to_string(),
        1 => "1 untagged entry left on this page.".to_string(),
        k => format!("{k} untagged entries left on this page."),
    }
}

/// The whole list as text, a page at a time (`tagcraft --content file.pdf`).
pub fn text(d: &PdfDoc) -> String {
    let l = Listing::new(d, false);
    let mut s = String::new();
    for (p, es) in l.pages.iter().enumerate() {
        let off = out_of_order(es, &l.visual[p]);
        s.push_str(&format!("== page {}{}\n", p + 1, if off > 0.25 { format!(" (drawn out of reading order: {:.0}% of steps go backwards)", off * 100.0) } else { String::new() }));
        for e in es {
            s.push_str(&format!("  {}\n", label(d, e, &l.hints, &l.boxes[p])));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{build, el, mc};

    fn texts(d: &PdfDoc, shapes: bool) -> Vec<(String, State)> {
        let o = owners(d);
        page_entries(d, 0, &o, shapes).into_iter().map(|e| (if e.text.is_empty() { format!("{:?}", e.what) } else { e.text }, e.state)).collect()
    }

    #[test]
    fn untagged_text_in_lines_and_columns() {
        // two words drawn as separate pieces on one line, a second line, and a second column
        // drawn after the first (the gap between columns is wide)
        let c = "BT /F1 12 Tf 50 700 Td (Annual) Tj ET BT /F1 12 Tf 95 700 Td (Report) Tj ET \
                 BT /F1 12 Tf 50 680 Td (Second line) Tj ET BT /F1 12 Tf 320 700 Td (Right column) Tj ET";
        let d = build(&[c], None, None);
        let t: Vec<String> = texts(&d, false).into_iter().map(|(t, _)| t).collect();
        assert_eq!(t, vec!["Annual Report", "Second line", "Right column"]);
    }

    #[test]
    fn tagged_text_groups_by_tag() {
        let c = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (First line) Tj ET BT /F1 12 Tf 50 686 Td (second line) Tj ET EMC \
                 BT /F1 12 Tf 50 650 Td (Loose) Tj ET /Artifact BMC BT /F1 9 Tf 50 30 Td (Page 1) Tj ET EMC \
                 /Span <</MCID 1>> BDC BT /F1 12 Tf 50 600 Td (Lost) Tj ET EMC";
        let d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
        let t = texts(&d, false);
        assert_eq!(t[0].0, "First line second line");
        assert!(matches!(t[0].1, State::Tagged(_)));
        assert_eq!(t[1], ("Loose".to_string(), State::Untagged));
        assert_eq!(t[2], ("Page 1".to_string(), State::Artifact));
        assert_eq!(t[3], ("Lost".to_string(), State::Unowned));
    }

    #[test]
    fn shapes_summed_up_or_listed() {
        let c = "BT /F1 12 Tf 50 700 Td (Text) Tj ET 50 650 m 200 650 l S 50 640 m 200 640 l S /Artifact BMC 50 30 m 500 30 l S EMC";
        let d = build(&[c], None, None);
        let t = texts(&d, false);
        assert_eq!(t.len(), 2);
        assert_eq!(t[1], ("Shapes(3)".to_string(), State::Untagged));
        let t = texts(&d, true);
        assert_eq!(t.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), vec!["Text", "Shapes(2)", "Shapes(1)"]);
    }

    #[test]
    fn new_tags_go_where_they_belong_in_reading_order() {
        use crate::model::InsertPos;
        // untagged text before, between and after two tagged paragraphs
        let c = "BT /F1 12 Tf 50 750 Td (Zero) Tj ET /P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (One) Tj ET EMC \
                 BT /F1 12 Tf 50 650 Td (Between) Tj ET /P <</MCID 1>> BDC BT /F1 12 Tf 50 600 Td (Two) Tj ET EMC \
                 BT /F1 12 Tf 50 550 Td (After) Tj ET";
        let mut d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0), mc("P", 0, 1)])]), Some("en-US"));
        let item = |d: &PdfDoc, t: &str| d.content[0].items.iter().position(|i| i.text == t).unwrap();
        let ps: Vec<ObjectId> = d.tree.order.iter().copied().filter(|i| d.tree.nodes[i].s == "P").collect();
        assert_eq!(reading_order_place(&d, 0, item(&d, "Zero")), (Some(ps[0]), InsertPos::Before));
        assert_eq!(reading_order_place(&d, 0, item(&d, "Between")), (Some(ps[0]), InsertPos::After));
        assert_eq!(reading_order_place(&d, 0, item(&d, "After")), (Some(ps[1]), InsertPos::After));
        // tagging "Between" there puts it between the two
        let (t, pos) = reading_order_place(&d, 0, item(&d, "Between"));
        let i = item(&d, "Between");
        d.tag_items(0, &[i], "H2", false, t, pos).unwrap();
        let order: Vec<String> = d.tree.order.iter().map(|i| d.tree.nodes[i].s.clone()).collect();
        assert_eq!(order, vec!["Document", "P", "H2", "P"]);
    }

    #[test]
    fn suggestions_as_tag_text_automatically_would() {
        // three pages, each with a running header, a page number, a heading on page 1, body
        // text and a bulleted line (the bullet a piece of its own)
        let page = |n: usize| format!(
            "BT /F1 9 Tf 50 770 Td (Annual Report 2026) Tj ET BT /F1 9 Tf 300 30 Td ({n}) Tj ET \
             BT /F1 20 Tf 50 700 Td (Chapter {n}) Tj ET BT /F1 12 Tf 50 650 Td (Body text that goes on.) Tj ET \
             BT /F1 12 Tf 50 600 Td (The second line of body text.) Tj ET BT /F1 12 Tf 50 550 Td (Third body line.) Tj ET \
             BT /F1 12 Tf 50 500 Td (\\225) Tj ET BT /F1 12 Tf 62 500 Td (A bulleted point) Tj ET");
        let pages: Vec<String> = (1..=3).map(page).collect();
        let refs: Vec<&str> = pages.iter().map(|s| s.as_str()).collect();
        let d = build(&refs, None, None);
        let o = owners(&d);
        let es: Vec<Vec<Entry>> = (0..3).map(|p| page_entries(&d, p, &o, false)).collect();
        let boxes: Vec<[f64; 4]> = (0..3).map(|p| page_box(&d, p)).collect();
        let h = hints(&es, &boxes, body_size(&d));
        let say = |t: &str| {
            let e = es[0].iter().find(|e| e.text == t).unwrap_or_else(|| panic!("{t} not found"));
            h.suggest(e, &boxes[0])
        };
        assert_eq!(say("Annual Report 2026"), (Suggest::Artifact, "it repeats on 3 pages".to_string()));
        assert_eq!(say("1").0, Suggest::Artifact);
        assert_eq!(say("Chapter 1").0, Suggest::Role("H1"));
        assert_eq!(say("Body text that goes on.").0, Suggest::Role("P"));
        assert_eq!(say("\u{2022} A bulleted point").0, Suggest::List);
        assert_eq!(h.repeats_of(es[0].iter().find(|e| e.text == "Annual Report 2026").unwrap()).len(), 3);
        assert!(page_number_like("Page 3 of 12") && page_number_like("iv") && page_number_like("- 7 -"));
        assert!(!page_number_like("2026 budget"));
        // two pages: a form's name at the foot of the first and, beside "Page 2", at the top of
        // the second is a header there; at the foot of the first it is read
        let one = "BT /F1 12 Tf 50 650 Td (Body text that goes on.) Tj ET BT /F1 9 Tf 450 30 Td (Form 12-A (Rev. 4-2025)) Tj ET \
                   BT /F2 12 Tf 50 600 Td (SECTION II: WHAT YOU ASK FOR) Tj ET BT /F1 12 Tf 50 560 Td (Section 12 of the law says so.) Tj ET";
        let two = "BT /F1 9 Tf 50 770 Td (Form 12-A (Rev. 4-2025)) Tj ET BT /F1 9 Tf 520 770 Td (Page 2) Tj ET BT /F1 12 Tf 50 650 Td (More body text.) Tj ET";
        let d = build(&[one, two], None, None);
        let o = owners(&d);
        let es: Vec<Vec<Entry>> = (0..2).map(|p| page_entries(&d, p, &o, false)).collect();
        let boxes: Vec<[f64; 4]> = (0..2).map(|p| page_box(&d, p)).collect();
        let h = hints(&es, &boxes, body_size(&d));
        let name = |p: usize| es[p].iter().find(|e| e.text.starts_with("Form 12-A")).unwrap();
        assert_eq!(h.suggest(name(1), &boxes[1]).0, Suggest::Artifact);
        assert_eq!(h.suggest(name(0), &boxes[0]).0, Suggest::Role("P"));
        // bold words in the text's own size that name a numbered part are a heading; plain ones are not
        let part = |t: &str| h.suggest(es[0].iter().find(|e| e.text.starts_with(t)).unwrap(), &boxes[0]).0;
        assert_eq!(part("SECTION II"), Suggest::Role("H2"));
        assert_eq!(part("Section 12"), Suggest::Role("P"));
    }

    #[test]
    fn two_columns_drawn_out_of_order() {
        // a title, then a two-column page drawn row by row (left, right, left, right…)
        let mut c = String::from("BT /F1 20 Tf 100 740 Td (A Title Across the Page) Tj ET ");
        for k in 0..4 {
            let y = 680 - k * 20;
            c.push_str(&format!("BT /F1 12 Tf 50 {y} Td (Left {k}) Tj ET BT /F1 12 Tf 320 {y} Td (Right {k}) Tj ET "));
        }
        let d = build(&[&c], None, None);
        let o = owners(&d);
        let es = page_entries(&d, 0, &o, false);
        let pb = page_box(&d, 0);
        let order: Vec<String> = visual_order(&es, &[], &pb, &page_boxes(&d, 0, &es, &pb)).into_iter().map(|i| es[i].text.clone()).collect();
        assert_eq!(order, vec!["A Title Across the Page", "Left 0", "Left 1", "Left 2", "Left 3", "Right 0", "Right 1", "Right 2", "Right 3"]);
        assert!(out_of_order(&es, &visual_order(&es, &[], &pb, &page_boxes(&d, 0, &es, &pb))) > 0.25);
    }

    #[test]
    fn columns_stand_beside_each_other_or_under_a_form() {
        let page = [0.0, 0.0, 612.0, 792.0];
        // lines of text, 12 points apart, from a height down
        let lines = |x: f64, w: f64, top: f64, n: usize| (0..n).map(move |k| [x, top - 12.0 * k as f64 - 9.0, x + w, top - 12.0 * k as f64]);
        // three columns down the page
        let three: Vec<[f64; 4]> = lines(36.0, 170.0, 700.0, 40).chain(lines(221.0, 170.0, 700.0, 40)).chain(lines(406.0, 170.0, 700.0, 40)).collect();
        let c = columns(&three, &[], &page);
        assert_eq!(c.gutters.len(), 2, "{:?}", c.gutters);
        assert_eq!([three[0], three[40], three[80]].map(|b| c.of(&b)), [Some(0), Some(1), Some(2)]);
        // a gutter is in the middle of its gap: a line that ends in a space, two points past the
        // others, is still in its column
        assert_eq!([[36.0, 300.0, 208.0, 309.0], [221.0, 300.0, 393.0, 309.0]].map(|b| c.of(&b)), [Some(0), Some(1)], "{:?}", c.gutters);
        // a form's rows, three of them with answers side by side, then a line across and two columns
        let form: Vec<[f64; 4]> = lines(36.0, 520.0, 700.0, 10).chain([500.0, 488.0, 476.0].into_iter().flat_map(|y| [[36.0, y, 120.0, y + 9.0], [200.0, y, 420.0, y + 9.0], [440.0, y, 480.0, y + 9.0]]))
            .chain(lines(36.0, 250.0, 400.0, 12)).chain(lines(320.0, 250.0, 400.0, 12)).collect();
        let c = columns(&form, &[[36.0, 450.0, 576.0, 450.5]], &page);
        assert_eq!(c.gutters.len(), 1);
        assert_eq!([form[0], form[10], form[12]].map(|b| c.of(&b)), [None, None, None], "the form is read row by row");
        assert_eq!([form[19], form[31]].map(|b| c.of(&b)), [Some(0), Some(1)]);
    }

    #[test]
    fn marked_content_no_tag_points_to_becomes_an_artifact() {
        // a tagged paragraph; shapes marked with MCIDs no tag points to (one with its
        // properties inline, one named in the page's Properties); and a marked sequence holding
        // a shape and text, of which only the shape is chosen
        let c = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Kept) Tj ET EMC \
                 /Span <</MCID 1>> BDC 50 650 m 200 650 l S EMC \
                 /Span /MC2 BDC 50 640 m 200 640 l S EMC \
                 /Span <</MCID 3>> BDC 50 600 m 200 600 l S BT /F1 12 Tf 50 580 Td (Mixed) Tj ET EMC";
        let mut d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
        let page = d.pages[0];
        let mut props = lopdf::Dictionary::new();
        props.set("MCID", lopdf::Object::Integer(2));
        let mut pd = d.doc.get_dictionary(page).unwrap().clone();
        let mut res = pd.get(b"Resources").unwrap().as_dict().unwrap().clone();
        res.set("Properties", lopdf::dictionary! { "MC2" => props });
        pd.set("Resources", res);
        d.doc.objects.insert(page, lopdf::Object::Dictionary(pd));
        let mut d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let l = Listing::new(&d, false);
        let shapes = l.pages[0].iter().find(|e| matches!(e.what, What::Shapes(3))).expect("the shapes summed up");
        assert_eq!(shapes.state, State::Untagged);
        let t = l.tag(&mut d, &[(0, shapes.items[0])], QuickTag::Artifact, false).unwrap();
        assert_eq!(t.what, "Marked as an artifact.");
        let es = page_entries(&d, 0, &owners(&d), true);
        let st = |text: &str| es.iter().find(|e| e.text == text).unwrap().state;
        assert!(matches!(st("Kept"), State::Tagged(_)));
        assert_eq!(st("Mixed"), State::Unowned, "a sequence with text that wasn't chosen stays as it was");
        let left: Vec<(What, State)> = es.iter().filter(|e| matches!(e.what, What::Shapes(_))).map(|e| (e.what, e.state)).collect();
        assert_eq!(left, vec![(What::Shapes(2), State::Artifact), (What::Shapes(1), State::Unowned)]);
        // undo puts it back
        d.undo();
        assert_eq!(Listing::new(&d, false).pages[0].iter().find(|e| matches!(e.what, What::Shapes(3))).unwrap().state, State::Untagged);
    }

    #[test]
    fn words_for_place_and_unreadable_text() {
        let page = [0.0, 0.0, 612.0, 792.0];
        assert_eq!(place_words(&[50.0, 700.0, 560.0, 720.0], &page), "top of page");
        assert_eq!(place_words(&[50.0, 30.0, 150.0, 40.0], &page), "bottom left");
        assert!(unreadable("\u{fffd}\u{fffd} \u{e001}"));
        assert!(!unreadable("Plain words"));
    }

    #[test]
    fn a_field_comes_after_the_label_on_its_line() {
        // "Name: ____" made into a field: the field sits on the label's own line
        let mut d = crate::tests::paper_form();
        let l = Listing::new(&d, false);
        let keys: Vec<(usize, usize)> = l.pages[0].iter().filter(|e| e.what == What::Blank).map(|e| (0, e.items[0])).collect();
        l.make_fields(&mut d, &keys, true, None, false);
        let es = &Listing::new(&d, false).pages[0];
        let at = es.iter().position(|e| e.what == What::Field && e.field.as_ref().and_then(|f| f.tu.clone()).as_deref() == Some("Name")).expect("the Name field");
        assert!(at > 0 && es[at - 1].what == What::Text && es[at - 1].text.starts_with("Name"), "{:?}", es.iter().map(|e| (e.what, e.text.clone())).collect::<Vec<_>>());
        // each Form tag placed as a block among the document's blocks
        let issues = crate::checks::run(&d, Default::default()).issues;
        assert!(!issues.iter().any(|i| i.msg.contains("use of a \"Form\"")), "{:?}", issues.iter().map(|i| &i.msg).collect::<Vec<_>>());
    }

    #[test]
    fn a_chart_drawn_on_the_page_is_one_entry_and_a_table_is_not() {
        // coloured bars on an axis with month labels and a title; below, a table with a blue
        // grid and text in its cells; then the same chart in grey
        let bars = |y: i64, colour: &str| format!(
            "{colour} rg 100 {y} 20 80 re f 130 {y} 20 60 re f 160 {y} 20 40 re f 190 {y} 20 90 re f \
             0 0 0 RG 95 {} m 230 {} l S 95 {} m 95 {} l S \
             BT /F1 8 Tf 102 {} Td (Jan) Tj ET BT /F1 8 Tf 132 {} Td (Feb) Tj ET BT /F1 8 Tf 162 {} Td (Mar) Tj ET BT /F1 8 Tf 192 {} Td (Apr) Tj ET \
             BT /F1 10 Tf 110 {} Td (Rain each month) Tj ET",
            y - 5, y - 5, y - 5, y + 95, y - 15, y - 15, y - 15, y - 15, y + 100);
        let table = "0.16 0.44 0.59 RG 100 300 m 300 300 l S 100 280 m 300 280 l S 100 260 m 300 260 l S 100 240 m 300 240 l S \
                     100 240 m 100 300 l S 200 240 m 200 300 l S 300 240 m 300 300 l S \
                     BT /F1 10 Tf 105 285 Td (Bed) Tj ET BT /F1 10 Tf 205 285 Td (Crop) Tj ET BT /F1 10 Tf 105 265 Td (North) Tj ET \
                     BT /F1 10 Tf 205 265 Td (Tomatoes) Tj ET BT /F1 10 Tf 105 245 Td (South) Tj ET BT /F1 10 Tf 205 245 Td (Beans) Tj ET";
        let body = "BT /F1 10 Tf 50 750 Td (A paragraph of body text above the chart, long enough to set the size.) Tj ET";
        let c = format!("{body} {} {table} {}", bars(560, "0.16 0.44 0.59"), bars(60, "0.5 0.5 0.5"));
        let d = build(&[c.as_str()], None, Some("en-US"));
        let es = Listing::new(&d, false).pages[0].clone();
        let drawings: Vec<&Entry> = es.iter().filter(|e| matches!(e.what, What::Drawing(_))).collect();
        assert_eq!(drawings.len(), 2, "{:?}", es.iter().map(|e| (e.what, e.text.clone())).collect::<Vec<_>>());
        assert!(drawings.iter().all(|e| e.text == "Jan, Feb, Mar, Apr, Rain each month"));
        let texts: Vec<String> = es.iter().filter(|e| e.what == What::Text).map(|e| e.text.clone()).collect();
        assert!(texts.iter().any(|t| t.contains("Tomatoes")) && texts.iter().any(|t| t.contains("South")), "the table's cells stay text: {texts:?}");
    }

    #[test]
    fn black_and_white_charts_are_drawings_and_forms_are_not() {
        let body = "BT /F1 10 Tf 50 750 Td (A paragraph of body text above it, long enough to set the size.) Tj ET 0 g 0 G";
        let drawn = |c: &str| {
            let d = build(&[&format!("{body} {c}")], None, Some("en-US"));
            let es = Listing::new(&d, false).pages[0].clone();
            es.iter().filter(|e| matches!(e.what, What::Drawing(_))).map(|e| e.text.clone()).collect::<Vec<_>>()
        };
        // a line chart: two axes, ticks and a line in black, with its numbers beside it
        let line = "100 400 m 300 400 l S 100 400 m 100 500 l S 97 450 m 100 450 l S 97 500 m 100 500 l S \
                    100 410 m 150 440 l 200 430 l 250 480 l 300 495 l S \
                    BT /F1 8 Tf 85 447 Td (50) Tj ET BT /F1 8 Tf 80 497 Td (100) Tj ET BT /F1 8 Tf 190 388 Td (Year) Tj ET";
        assert_eq!(drawn(line), ["Year"], "its numbers are in it, not in its words");
        // a form: boxes with rounded corners, and shaded rows to write in, all one length
        let form = "100 300 200 20 re S 100 330 200 20 re S 0.9 g 100 360 200 20 re f 100 390 200 20 re f 100 420 200 20 re f 0 g \
                    105 450 m 295 450 l 298 450 300 452 300 455 c 300 465 l 300 468 298 470 295 470 c 105 470 l 102 470 100 468 100 465 c 100 455 l 100 452 102 450 105 450 c S \
                    BT /F1 8 Tf 102 455 Td (Name) Tj ET";
        assert_eq!(drawn(form), Vec::<String>::new());
        // a table ruled in black, its cells shaded
        let table = "0.9 g 100 280 100 20 re f 100 240 100 20 re f 0 g 100 300 m 300 300 l S 100 280 m 300 280 l S 100 260 m 300 260 l S 100 240 m 300 240 l S \
                     100 240 m 100 300 l S 200 240 m 200 300 l S 300 240 m 300 300 l S \
                     BT /F1 10 Tf 105 285 Td (Bed) Tj ET BT /F1 10 Tf 205 285 Td (Crop) Tj ET BT /F1 10 Tf 105 265 Td (North) Tj ET BT /F1 10 Tf 105 245 Td (South) Tj ET";
        assert_eq!(drawn(table), Vec::<String>::new());
    }

    #[test]
    fn labels_tagged_after_their_fields_are_made_come_before_them() {
        let order = |d: &PdfDoc| -> Vec<String> {
            let root = d.tree.roots[0];
            d.tree.nodes[&root].elem_kids().map(|k| {
                let n = &d.tree.nodes[&k];
                if n.role() == "Form" { "Form".to_string() } else { d.full_text(k).split(':').next().unwrap_or("").trim().to_string() }
            }).collect()
        };
        // the fields first, then Tag Text Automatically for the text
        let mut d = crate::tests::paper_form();
        let l = Listing::new(&d, false);
        let keys: Vec<(usize, usize)> = l.pages[0].iter().filter(|e| e.what == What::Blank).map(|e| (0, e.items[0])).collect();
        l.make_fields(&mut d, &keys, true, None, false);
        d.one_step(crate::autotag::tag_text);
        let o = order(&d);
        assert_eq!(&o[..4], &["Name", "Form", "Address", "Form"], "{o:?}");
        // the fields first, then a label from the list
        let mut d = crate::tests::paper_form();
        let l = Listing::new(&d, false);
        let keys: Vec<(usize, usize)> = l.pages[0].iter().filter(|e| e.what == What::Blank).map(|e| (0, e.items[0])).collect();
        l.make_fields(&mut d, &keys, true, None, false);
        let l = Listing::new(&d, false);
        let addr = l.pages[0].iter().find(|e| e.what == What::Text && e.text.starts_with("Address")).map(|e| (0, e.items[0])).unwrap();
        l.tag(&mut d, &[addr], QuickTag::Role("P"), false).unwrap();
        let o = order(&d);
        let at = o.iter().position(|t| t == "Address").unwrap();
        assert_eq!((o[at - 1].as_str(), o[at + 1].as_str()), ("Form", "Form"), "after the Name field, before its own: {o:?}");
    }

    #[test]
    fn chosen_lines_become_a_table() {
        // a paragraph, a table of three rows and three columns (each cell its own piece, the
        // second row missing its middle cell), and a paragraph after
        let c = "BT /F1 10 Tf 50 720 Td (The beds and their crops.) Tj ET \
                 BT /F2 10 Tf 50 700 Td (Bed) Tj ET BT /F2 10 Tf 120 700 Td (Crop) Tj ET BT /F2 10 Tf 200 700 Td (Harvest) Tj ET \
                 BT /F1 10 Tf 50 686 Td (North) Tj ET BT /F1 10 Tf 200 686 Td (July 20) Tj ET \
                 BT /F1 10 Tf 50 672 Td (South) Tj ET BT /F1 10 Tf 120 672 Td (Beans) Tj ET BT /F1 10 Tf 200 672 Td (June 30) Tj ET \
                 BT /F1 10 Tf 50 640 Td (Thank you to everyone.) Tj ET";
        let mut d = build(&[c], None, Some("en-US"));
        let l = Listing::new(&d, false);
        let es = &l.pages[0];
        let first = es.iter().position(|e| e.text.starts_with("Bed")).unwrap();
        let last = es.iter().position(|e| e.text.contains("June")).unwrap();
        let keys: Vec<(usize, usize)> = es[first..=last].iter().map(|e| (0, e.items[0])).collect();
        let t = l.tag(&mut d, &keys, QuickTag::Table, false).unwrap();
        assert_eq!(t.what, "Tagged as a table of 3 rows and 3 columns; the first row is its column headers.");
        let table = t.id.unwrap();
        let grid: Vec<Vec<(String, String)>> = d.tree.nodes[&table].elem_kids().map(|tr| {
            d.tree.nodes[&tr].elem_kids().map(|c| (d.tree.nodes[&c].role().to_string(), d.full_text(c).trim().to_string())).collect()
        }).collect();
        let cell = |r: &str, t: &str| (r.to_string(), t.to_string());
        assert_eq!(grid, vec![
            vec![cell("TH", "Bed"), cell("TH", "Crop"), cell("TH", "Harvest")],
            vec![cell("TD", "North"), cell("TD", ""), cell("TD", "July 20")],
            vec![cell("TD", "South"), cell("TD", "Beans"), cell("TD", "June 30")],
        ]);
        let th = d.tree.nodes[&table].elem_kids().next().and_then(|tr| d.tree.nodes[&tr].elem_kids().next()).unwrap();
        assert_eq!(d.attr(th, "Table", b"Scope").and_then(|o| crate::util::name_of(&o)).as_deref(), Some("Column"));
        // in reading order between the paragraphs, and nothing about it for the checker to find
        let d2 = crate::model::PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let issues = crate::checks::run(&d2, Default::default()).issues;
        assert!(!issues.iter().any(|i| i.msg.contains("Table") || i.msg.contains("\"TD\"") || i.msg.contains("\"TH\"") || i.msg.contains("\"TR\"")), "{:?}", issues.iter().map(|i| &i.msg).collect::<Vec<_>>());
        let l = Listing::new(&d, false);
        let p_after = l.pages[0].iter().find(|e| e.text.starts_with("Thank")).map(|e| (0, e.items[0])).unwrap();
        l.tag(&mut d, &[p_after], QuickTag::Role("P"), false).unwrap();
        let p_before = Listing::new(&d, false).pages[0].iter().find(|e| e.text.starts_with("The beds")).map(|e| (0, e.items[0])).unwrap();
        Listing::new(&d, false).tag(&mut d, &[p_before], QuickTag::Role("P"), false).unwrap();
        let root = d.tree.roots[0];
        let order: Vec<String> = d.tree.nodes[&root].elem_kids().map(|k| d.tree.nodes[&k].role().to_string()).collect();
        assert_eq!(order, vec!["P", "Table", "P"]);
        // one undo step takes the table back
        let tables = |d: &PdfDoc| d.tree.order.iter().filter(|i| d.tree.nodes[i].role() == "Table").count();
        assert!(d.undo() && d.undo() && d.undo());
        assert_eq!(tables(&d), 0);
    }

    #[test]
    fn a_row_drawn_by_one_operator_is_cut_into_its_cells() {
        // as LaTeX draws a table: each row one TJ, its columns a big jump apart
        let c = "BT /F1 10 Tf 50 700 Td [(Bed) -6000 (Crop) -5000 (Harvest)] TJ ET \
                 BT /F1 10 Tf 50 686 Td [(North) -4700 (Tomatoes) -2300 (July 20)] TJ ET \
                 BT /F1 10 Tf 50 672 Td [(South) -4700 (Beans) -4200 (June 30)] TJ ET";
        let mut d = build(&[c], None, Some("en-US"));
        let before: Vec<[f64; 4]> = d.content[0].items.iter().map(|i| i.bbox).collect();
        let l = Listing::new(&d, false);
        let keys: Vec<(usize, usize)> = l.pages[0].iter().filter(|e| e.what == What::Text).map(|e| (0, e.items[0])).collect();
        let t = l.tag(&mut d, &keys, QuickTag::Table, false).unwrap();
        assert!(t.what.starts_with("Tagged as a table of 3 rows and 3 columns"), "{}", t.what);
        let table = t.id.unwrap();
        let grid: Vec<Vec<String>> = d.tree.nodes[&table].elem_kids().map(|tr| d.tree.nodes[&tr].elem_kids().map(|c| d.full_text(c).trim().to_string()).collect()).collect();
        assert_eq!(grid, vec![vec!["Bed", "Crop", "Harvest"], vec!["North", "Tomatoes", "July 20"], vec!["South", "Beans", "June 30"]]);
        // the same text in the same places: each row's pieces cover what its one piece did
        let after = &d.content[0].items;
        assert_eq!(after.len(), 9);
        for (k, b) in before.iter().enumerate() {
            let row: Vec<&crate::content::Item> = after.iter().filter(|i| (i.bbox[1] - b[1]).abs() < 0.01).collect();
            assert_eq!(row.len(), 3, "row {k}");
            assert!((row[0].bbox[0] - b[0]).abs() < 0.01 && (row[2].bbox[2] - b[2]).abs() < 0.01, "row {k}: {:?} vs {b:?}", row.iter().map(|i| i.bbox).collect::<Vec<_>>());
        }
        // one undo step puts the page back as it was
        assert!(d.undo());
        assert_eq!(d.content[0].items.len(), 3);
    }
}