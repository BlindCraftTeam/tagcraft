//! The text of a story (the document's, a header's, a note's or a box's) as it is read: its letters
//! gathered into runs, runs into paragraphs, and paragraphs into the cells of tables.

use super::tables::{Letters, Line, Para, Shade, Tables, apart, color, escaped};
use std::collections::BTreeMap;

/// One cell as its row defines it.
#[derive(Clone, Debug, Default)]
pub struct CellDef {
    pub right: i32,
    pub lines: BTreeMap<&'static str, Line>,
    pub shade: Shade,
    pub merge: u8,
    pub down: u8,
    pub align: &'static str,
    pub flow: &'static str,
    pub pads: BTreeMap<&'static str, i32>,
    pub no_wrap: bool,
    pub fit: bool,
    pub width: (i32, i32),
}

/// A row as the file defines it (`\trowd`).
#[derive(Clone, Debug, Default)]
pub struct RowDef {
    pub cells: Vec<CellDef>,
    /// The cell being defined.
    pub next: CellDef,
    pub gap: i32,
    pub left: i32,
    pub indent: Option<i32>,
    pub height: i32,
    pub header: bool,
    pub whole: bool,
    pub align: &'static str,
    pub rtl: bool,
    /// Whether its columns grow and shrink with what is in them.
    pub auto: bool,
    pub lines: BTreeMap<&'static str, Line>,
    pub pads: BTreeMap<&'static str, i32>,
    pub apart: i32,
    pub width: (i32, i32),
    pub place: BTreeMap<&'static str, String>,
    pub no_overlap: bool,
}

/// A table being read, one inside the other.
#[derive(Default)]
struct Level {
    cell: String,
    cells: Vec<String>,
    rows: Vec<(RowDef, Vec<String>)>,
}

#[derive(Default)]
pub struct Story {
    blocks: String,
    runs: String,
    text: String,
    set: Option<Letters>,
    levels: Vec<Level>,
    /// Whether a paragraph has ended since the last text.
    pub ended: bool,
    /// Where the paragraph that ended the last section begins and ends, and that section's settings.
    section: Option<(usize, usize, String)>,
}

/// An edge of a table this close to another is the same one, twentieths of a point.
const NEAR: i32 = 12;

impl Story {
    /// Adds text set as `l`.
    pub fn say(&mut self, s: &str, l: &Letters, base: &Para, t: &Tables) {
        if self.set.as_ref() != Some(l) {
            self.flush(base, t);
            self.set = Some(l.clone());
        }
        self.text.push_str(s);
        self.ended = false;
    }

    /// Adds what is not text (a tab, a field's mark, a picture) in a run set as `l`.
    pub fn put(&mut self, xml: &str, l: &Letters, base: &Para, t: &Tables) {
        self.flush(base, t);
        self.set = Some(l.clone());
        self.runs.push_str(&run(xml, l, base, t));
        self.ended = false;
    }

    /// Adds what stands between runs.
    pub fn between(&mut self, xml: &str, base: &Para, t: &Tables) {
        self.flush(base, t);
        self.runs.push_str(xml);
    }

    /// Where the next run goes, to put something there later.
    pub fn mark(&mut self, base: &Para, t: &Tables) -> usize {
        self.flush(base, t);
        self.runs.len()
    }

    /// Puts `xml` into the beginning of the field that ended at `at`, if that is still in this paragraph.
    pub fn insert(&mut self, at: usize, xml: &str) {
        let end = "</w:fldChar>";
        if let Some(k) = self.runs.get(..at).filter(|r| r.contains(end)).and_then(|r| r.rfind(end)) {
            self.runs.insert_str(k, xml);
        }
    }

    fn flush(&mut self, base: &Para, t: &Tables) {
        let text = std::mem::take(&mut self.text);
        if let (false, Some(l)) = (text.is_empty(), &self.set) {
            let tag = if l.change == 2 { "delText" } else { "t" };
            let x = run(&format!(r#"<w:{tag} xml:space="preserve">{}</w:{tag}>"#, escaped(&text)), l, base, t);
            self.runs.push_str(&x);
        }
    }

    /// The settings of the last section, when nothing follows its end: that end is the document's.
    pub fn last_section(&mut self) -> Option<String> {
        let (from, to, more) = self.section.take()?;
        if self.has_text() || self.blocks.len() != to || !self.levels.is_empty() {
            return None;
        }
        let whole = self.blocks.split_off(from);
        if whole.contains("<w:r>") || self.blocks.is_empty() {
            self.blocks.push_str(&whole.replacen(&more, "", 1));
        }
        Some(more)
    }

    /// Takes back the mark of a note, written just before it: all the raised text, or one letter.
    pub fn own_mark(&mut self, l: &Letters) -> String {
        if self.set.as_ref() != Some(l) {
            return String::new();
        }
        let from = if l.set.contains_key("vertAlign") { 0 } else { self.text.char_indices().next_back().map_or(0, |c| c.0) };
        self.text.split_off(from)
    }

    pub fn has_text(&self) -> bool {
        !self.runs.is_empty() || !self.text.is_empty()
    }

    fn deep(p: &Para) -> usize {
        if p.deep > 0 { p.deep } else { usize::from(p.in_table) }.min(40)
    }

    /// Ends the paragraph; `more` goes with its settings (a section's end).
    pub fn end_para(&mut self, p: &Para, mark: &Letters, more: &str, t: &Tables) {
        self.flush(p, t);
        let own = Style0::of(p, t);
        let mut set = t.para(p);
        let list = p.list.filter(|l| l.0 != 0);
        if list.is_some() && !set.contains_key("ind") {
            set.insert("ind", r#"<w:ind w:left="0" w:right="0" w:firstLine="0"/>"#.into());
        }
        let mut x = String::from("<w:p><w:pPr>");
        if p.style != 0 {
            x.push_str(&format!(r#"<w:pStyle w:val="P{}"/>"#, p.style));
        }
        let base = t.para(own.para);
        // Inside a list its own indents go before the style's: a paragraph says its own.
        if let (Some(_), Some(i)) = (list, set.get("ind")) {
            x.push_str(i);
        }
        x.push_str(&apart(&set, &base));
        x.push_str(&Tables::tabs(p, own.para));
        match (list, own.para.list.filter(|l| l.0 != 0)) {
            (Some((id, level)), _) => x.push_str(&format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{id}"/></w:numPr>"#)),
            (None, Some(_)) => x.push_str(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="0"/></w:numPr>"#),
            _ => {}
        }
        let mark = props(mark, p, t);
        x.push_str(&format!("<w:rPr>{mark}</w:rPr>{more}</w:pPr>{}</w:p>", std::mem::take(&mut self.runs)));
        self.set = None;
        let mut deep = Self::deep(p);
        // A paragraph between the cells of a row is in the table, whatever it says itself.
        if deep == 0 && more.is_empty() && self.levels.first().is_some_and(|l| !l.cells.is_empty()) {
            deep = 1;
        }
        self.reach(deep, t);
        if !more.is_empty() && self.levels.is_empty() {
            self.section = Some((self.blocks.len(), self.blocks.len() + x.len(), more.to_string()));
        }
        match self.levels.last_mut() {
            Some(l) => l.cell.push_str(&x),
            None => self.blocks.push_str(&x),
        }
        self.ended = true;
    }

    /// Goes `deep` tables in, closing those further in.
    fn reach(&mut self, deep: usize, t: &Tables) {
        while self.levels.len() > deep {
            let Some(mut l) = self.levels.pop() else { return };
            // Text after the last whole row that no row ever claimed.
            if !l.cells.is_empty() || !l.cell.is_empty() {
                l.cells.push(std::mem::take(&mut l.cell));
            }
            let mut xml = table(&l.rows, t);
            xml.push_str(&l.cells.concat());
            match self.levels.last_mut() {
                Some(up) => up.cell.push_str(&xml),
                None => self.blocks.push_str(&xml),
            }
        }
        while self.levels.len() < deep {
            self.levels.push(Level::default());
        }
    }

    pub fn end_cell(&mut self, deep: usize, p: &Para, mark: &Letters, t: &Tables) {
        let p = Para { deep, in_table: true, ..p.clone() };
        self.end_para(&p, mark, "", t);
        if let Some(l) = self.levels.last_mut() {
            let cell = std::mem::take(&mut l.cell);
            l.cells.push(cell);
        }
    }

    pub fn end_row(&mut self, deep: usize, row: &RowDef, t: &Tables) {
        self.reach(deep, t);
        if let Some(l) = self.levels.last_mut() {
            l.cell.clear();
            let cells = std::mem::take(&mut l.cells);
            l.rows.push((row.clone(), cells));
        }
    }

    /// The story as it stands, all its tables closed; `last` ends a paragraph still open.
    pub fn done(mut self, p: &Para, mark: &Letters, t: &Tables) -> String {
        if self.has_text() || (self.blocks.is_empty() && self.levels.is_empty()) {
            self.end_para(p, mark, "", t);
        }
        self.reach(0, t);
        self.blocks
    }
}

/// The style a paragraph is set in.
struct Style0<'a> {
    para: &'a Para,
    letters: &'a Letters,
}

impl<'a> Style0<'a> {
    fn of(p: &Para, t: &'a Tables) -> Style0<'a> {
        static NO_PARA: std::sync::OnceLock<Para> = std::sync::OnceLock::new();
        static NO_LETTERS: std::sync::OnceLock<Letters> = std::sync::OnceLock::new();
        match t.style(0, p.style) {
            Some(s) => Style0 { para: &s.para, letters: &s.letters },
            None => Style0 { para: NO_PARA.get_or_init(Para::default), letters: NO_LETTERS.get_or_init(Letters::default) },
        }
    }
}

/// The settings of a run in a paragraph set as `base`.
fn props(l: &Letters, base: &Para, t: &Tables) -> String {
    let mut under = t.letters(Style0::of(base, t).letters);
    let mut x = String::new();
    if let Some(cs) = l.style.and_then(|n| Some((n, t.style(1, n)?))) {
        x.push_str(&format!(r#"<w:rStyle w:val="C{}"/>"#, cs.0));
        under.extend(t.letters(&cs.1.letters));
    }
    x + &apart(&t.letters(l), &under)
}

fn run(inner: &str, l: &Letters, base: &Para, t: &Tables) -> String {
    let props = props(l, base, t);
    let props = if props.is_empty() { props } else { format!("<w:rPr>{props}</w:rPr>") };
    let r = format!("<w:r>{props}{inner}</w:r>");
    match l.change {
        1 => format!(r#"<w:ins w:id="0" w:author="">{r}</w:ins>"#),
        2 => format!(r#"<w:del w:id="0" w:author="">{r}</w:del>"#),
        _ => r,
    }
}

/// A table of these rows. Each row says where its own cells end: the grid has every place one does.
fn table(rows: &[(RowDef, Vec<String>)], t: &Tables) -> String {
    let Some((first, _)) = rows.first() else { return String::new() };
    let mut edges: Vec<i32> = rows.iter().flat_map(|(r, _)| std::iter::once(r.left).chain(r.cells.iter().map(|c| c.right))).collect();
    edges.sort_unstable();
    edges.dedup_by(|b, a| *b - *a < NEAR);
    let at = |x: i32| edges.iter().rposition(|e| *e <= x + NEAR / 2).unwrap_or(0);
    let sides = |m: &BTreeMap<&'static str, Line>, names: &[&'static str]| names.iter().filter_map(|n| Some(m.get(n)?.xml(n, &t.colors))).collect::<String>();
    let pads = |m: &BTreeMap<&'static str, i32>| ["top", "left", "bottom", "right"].iter().filter_map(|n| Some(format!(r#"<w:{n} w:w="{}" w:type="dxa"/>"#, m.get(n)?))).collect::<String>();
    let width = |(kind, w): (i32, i32), tag: &str| match kind {
        2 => format!(r#"<w:{tag} w:w="{w}" w:type="pct"/>"#),
        3 => format!(r#"<w:{tag} w:w="{w}" w:type="dxa"/>"#),
        1 => format!(r#"<w:{tag} w:w="0" w:type="auto"/>"#),
        _ => String::new(),
    };
    let table_props = |r: &RowDef| {
        let mut own = r.pads.clone();
        let gap = own.get("left").copied().unwrap_or(r.gap);
        own.entry("left").or_insert(r.gap);
        own.entry("right").or_insert(r.gap);
        let mut x = String::new();
        if !r.place.is_empty() {
            x.push_str(&format!("<w:tblpPr{}/>", r.place.iter().map(|(k, v)| format!(r#" w:{k}="{v}""#)).collect::<String>()));
        }
        if r.no_overlap {
            x.push_str(r#"<w:tblOverlap w:val="never"/>"#);
        }
        if r.rtl {
            x.push_str("<w:bidiVisual/>");
        }
        x.push_str(&width(r.width, "tblW"));
        if !r.align.is_empty() {
            x.push_str(&format!(r#"<w:jc w:val="{}"/>"#, r.align));
        }
        if r.apart > 0 {
            x.push_str(&format!(r#"<w:tblCellSpacing w:w="{}" w:type="dxa"/>"#, r.apart));
        }
        x.push_str(&format!(r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, r.indent.unwrap_or(r.left + gap)));
        let lines = sides(&r.lines, &["top", "left", "bottom", "right", "insideH", "insideV"]);
        if !lines.is_empty() {
            x.push_str(&format!("<w:tblBorders>{lines}</w:tblBorders>"));
        }
        if !r.auto {
            x.push_str(r#"<w:tblLayout w:type="fixed"/>"#);
        }
        x + &format!("<w:tblCellMar>{}</w:tblCellMar>", pads(&own))
    };
    let shared = table_props(first);
    let mut x = format!("<w:tbl><w:tblPr>{shared}</w:tblPr><w:tblGrid>");
    for w in edges.windows(2) {
        x.push_str(&format!(r#"<w:gridCol w:w="{}"/>"#, w[1] - w[0]));
    }
    x.push_str("</w:tblGrid>");
    for (r, texts) in rows {
        let own = table_props(r);
        x.push_str("<w:tr>");
        if own != shared {
            x.push_str(&format!("<w:tblPrEx>{own}</w:tblPrEx>"));
        }
        x.push_str("<w:trPr>");
        let before = at(r.left);
        let after = (edges.len() - 1).saturating_sub(at(r.cells.last().map_or(r.left, |c| c.right)).max(before));
        if before > 0 {
            x.push_str(&format!(r#"<w:gridBefore w:val="{before}"/><w:wBefore w:w="{}" w:type="dxa"/>"#, edges[before] - edges[0]));
        }
        if after > 0 {
            x.push_str(&format!(r#"<w:gridAfter w:val="{after}"/><w:wAfter w:w="{}" w:type="dxa"/>"#, edges[edges.len() - 1] - edges[edges.len() - 1 - after]));
        }
        if r.whole {
            x.push_str("<w:cantSplit/>");
        }
        if r.height != 0 {
            x.push_str(&format!(r#"<w:trHeight w:val="{}" w:hRule="{}"/>"#, r.height.saturating_abs(), if r.height < 0 { "exact" } else { "atLeast" }));
        }
        if r.header {
            x.push_str("<w:tblHeader/>");
        }
        x.push_str("</w:trPr>");
        let mut from = r.left;
        let mut texts = texts.iter();
        let mut k = 0;
        while k < r.cells.len() {
            let c = &r.cells[k];
            let mut text = texts.next().cloned().unwrap_or_default();
            // Cells joined to this one: one cell as wide as all of them.
            let mut right = c.right;
            while c.merge == 1 && r.cells.get(k + 1).is_some_and(|n| n.merge == 2) {
                k += 1;
                right = r.cells[k].right;
                let more = texts.next().cloned().unwrap_or_default();
                if more.contains("<w:t") {
                    text.push_str(&more);
                }
            }
            k += 1;
            let (a, b) = (at(from), at(right));
            // One too narrow to see, with nothing in it, only marks the table's edge.
            let shows = ["<w:t ", "<w:sym", "<w:pict", "<w:drawing", "<w:tbl>", "<w:object", "<m:"].iter().any(|e| text.contains(e));
            if right > from && b <= a && !shows {
                continue;
            }
            x.push_str("<w:tc><w:tcPr>");
            x.push_str(&format!(r#"<w:tcW w:w="{}" w:type="dxa"/>"#, (right - from).max(0)));
            if b > a + 1 {
                x.push_str(&format!(r#"<w:gridSpan w:val="{}"/>"#, b - a));
            }
            match c.down {
                1 => x.push_str(r#"<w:vMerge w:val="restart"/>"#),
                2 => x.push_str("<w:vMerge/>"),
                _ => {}
            }
            let lines = sides(&c.lines, &["top", "left", "bottom", "right", "tl2br", "tr2bl"]);
            if !lines.is_empty() {
                x.push_str(&format!("<w:tcBorders>{lines}</w:tcBorders>"));
            }
            if let Some(s) = c.shade.xml(&t.colors) {
                x.push_str(&s);
            }
            if c.no_wrap {
                x.push_str("<w:noWrap/>");
            }
            if !c.pads.is_empty() {
                x.push_str(&format!("<w:tcMar>{}</w:tcMar>", pads(&c.pads)));
            }
            if !c.flow.is_empty() {
                x.push_str(&format!(r#"<w:textDirection w:val="{}"/>"#, c.flow));
            }
            if c.fit {
                x.push_str("<w:tcFitText/>");
            }
            if !c.align.is_empty() {
                x.push_str(&format!(r#"<w:vAlign w:val="{}"/>"#, c.align));
            }
            x.push_str(&format!("</w:tcPr>{}</w:tc>", if text.is_empty() { "<w:p/>" } else { &text }));
            from = right;
        }
        x.push_str("</w:tr>");
    }
    x + "</w:tbl>"
}

/// A colour of the file, for elements outside this module.
pub fn hex(t: &Tables, n: i32) -> String {
    color(&t.colors, n)
}
