//! Reads page content streams: what is painted where, and which marked-content section
//! (MCID or artifact) each painted object belongs to. Used for highlighting, text preview,
//! and the content checks.

use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Path,
    Image,
    Shading,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub bbox: [f64; 4],
    pub text: String,
    /// Innermost MCID section holding this item, with the stream it lives in (None = page).
    pub mcid: Option<(Option<ObjectId>, i64)>,
    pub in_artifact: bool,
    /// The colour it is painted in: a text's or shape's fill, a line's stroke.
    pub fill: [f32; 3],
    pub font_size: f64,
    pub lang: Option<String>,
    /// Bold font (name, weight or ForceBold flag): large text starts at 14 pt instead of 18 pt.
    pub bold: bool,
    /// Operator index range (first, last) in the page content stream; None inside forms.
    pub ops: Option<(usize, usize)>,
    /// Inside a form XObject: the page's operator (a Do) that paints the form.
    pub form: Option<usize>,
    /// Strings a text item shows (a TJ can show several): the checker counts text objects so.
    pub strings: usize,
    /// Text rendering mode (Tr): 0 fill, 1 stroke, 2 fill and stroke, 3 invisible, 4-7 clip.
    pub render_mode: u8,
    /// Painted fully see-through: the words of letters that are drawn as shapes.
    pub clear: bool,
    /// In a font of the parts of large signs (TeX's cmex: a tall bracket is drawn in pieces),
    /// whose codes aren't the characters they look like.
    pub sign_part: bool,
    pub shape: Shape,
}

/// What a painted path looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shape {
    /// Lines straight across or down, the outline of a box, or a box filled white: what tables
    /// and forms are drawn with (and anything that isn't a path).
    #[default]
    Ruled,
    /// A filled box, as a bar of a chart is.
    Bar,
    /// Curves or slanted lines.
    Free,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Section {
    pub tag: String,
    pub mcid: Option<i64>,
    pub artifact: bool,
    /// An artifact opened while inside a tagged (MCID) section.
    pub artifact_in_tagged: bool,
    /// A tagged (MCID) section opened while inside an artifact.
    pub tagged_in_artifact: bool,
    pub lang: Option<String>,
    pub actual_text: Option<String>,
}

#[derive(Default, Clone, Debug)]
pub struct PageContent {
    pub items: Vec<Item>,
    pub sections: Vec<Section>,
    /// (stream, MCID) -> item indexes.
    pub by_mcid: BTreeMap<(Option<ObjectId>, i64), Vec<usize>>,
    /// MCIDs declared in the page stream (even if nothing is painted inside).
    pub declared: HashSet<(Option<ObjectId>, i64)>,
    /// MCIDs declared on artifacts (some producers number their artifacts too): never
    /// structure content, so not missing from the structure tree.
    pub artifact_mcids: HashSet<(Option<ObjectId>, i64)>,
    /// The straight lines drawn on the page, across and down: thin strokes, thin filled boxes
    /// and the edges of stroked boxes.
    pub rules: Vec<[f64; 4]>,
    pub parse_error: bool,
}

impl PageContent {
    pub fn text_of(&self, key: (Option<ObjectId>, i64)) -> String {
        let mut s = String::new();
        let mut prev: Option<&Item> = None;
        if let Some(ix) = self.by_mcid.get(&key) {
            for &i in ix {
                let it = &self.items[i];
                if it.text.is_empty() {
                    continue;
                }
                join(&mut s, &it.text, prev.is_some_and(|p| needs_space(p, it)));
                prev = Some(it);
            }
        }
        s
    }
    pub fn bbox_of(&self, key: (Option<ObjectId>, i64)) -> Option<[f64; 4]> {
        let ix = self.by_mcid.get(&key)?;
        let mut r: Option<[f64; 4]> = None;
        for &i in ix {
            r = Some(union(r, self.items[i].bbox));
        }
        r
    }
}

/// Adds `next` to the text before it, after a space when it stands `apart` from it. A soft hyphen
/// at the end of a line only shows where a word was broken: the word goes on with no space.
pub(crate) fn join(s: &mut String, next: &str, apart: bool) {
    if s.ends_with('\u{AD}') && next.starts_with(char::is_alphanumeric) {
        s.pop();
    } else if apart && !next.starts_with('\u{AD}') && !s.is_empty() && !s.ends_with(char::is_whitespace) && !next.starts_with(char::is_whitespace) {
        s.push(' ');
    }
    s.push_str(next);
}

/// Whether two text runs read as separate words: on another line, or with a visible gap.
pub(crate) fn needs_space(a: &Item, b: &Item) -> bool {
    let h = (a.bbox[3] - a.bbox[1]).max(1.0);
    let overlap = a.bbox[3].min(b.bbox[3]) - a.bbox[1].max(b.bbox[1]);
    if overlap < h * 0.5 {
        return true;
    }
    b.bbox[0] - a.bbox[2] > h * 0.15
}

pub fn union(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    match a {
        None => b,
        Some(a) => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
    }
}

type M = [f64; 6];
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn mul(a: &M, b: &M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}

fn bbox_pts(m: &M, pts: &[(f64, f64)]) -> [f64; 4] {
    let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(x, y) in pts {
        let (a, b) = apply(m, x, y);
        r = [r[0].min(a), r[1].min(b), r[2].max(a), r[3].max(b)];
    }
    r
}

/// What the program needs to know about a font to measure and read its text.
#[derive(Clone, Default)]
pub struct FontInfo {
    pub two_byte: bool,
    pub widths: HashMap<u32, f64>,
    pub default_w: f64,
    pub to_unicode: HashMap<u32, String>,
    pub enc: HashMap<u32, char>,
    pub missing_unicode: bool,
    pub bold: bool,
    /// See `Item::sign_part`.
    pub sign_parts: bool,
}

pub fn font_info(doc: &Document, fd: &Dictionary) -> FontInfo {
    let mut f = FontInfo { default_w: 500.0, ..Default::default() };
    let sub = get_name(doc, fd, b"Subtype").unwrap_or_default();
    {
        let base = get_name(doc, fd, b"BaseFont").unwrap_or_default().to_lowercase();
        let desc = get_dict(doc, fd, b"FontDescriptor").cloned().or_else(|| {
            get(doc, fd, b"DescendantFonts").map(|o| as_list(doc, o)).and_then(|l| l.first().cloned()).and_then(|o| match deref(doc, &o) {
                Object::Dictionary(c) => get_dict(doc, c, b"FontDescriptor").cloned(),
                _ => None,
            })
        });
        let weight = desc.as_ref().and_then(|x| get_num(doc, x, b"FontWeight")).unwrap_or(0.0);
        let force = desc.as_ref().and_then(|x| get_int(doc, x, b"Flags")).map(|fl| fl & 0x40000 != 0).unwrap_or(false);
        // (bold fonts whose names don't say so: URW's Nimbus "Medi", "Demi", and TeX's Computer Modern bold, "CMBX10")
        let name = base.rsplit('+').next().unwrap_or("");
        let named = name.starts_with("nimbus") && name.contains("-medi") || name.contains("-demi")
            || ["cmbx", "cmssbx", "sfbx"].iter().any(|p| name.starts_with(p)) || name.strip_prefix("cmb").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
        f.bold = base.contains("bold") || base.contains("black") || base.contains("heavy") || weight >= 700.0 || force || named;
        f.sign_parts = base.rsplit('+').next().is_some_and(|n| n.starts_with("cmex"));
    }
    if let Some(tu) = get(doc, fd, b"ToUnicode") {
        if let Object::Stream(s) = tu {
            if let Ok(data) = s.decompressed_content().or_else(|_| Ok::<_, ()>(s.content.clone())) {
                f.to_unicode = parse_cmap(&data);
            }
        }
    }
    if sub == "Type0" {
        f.two_byte = true;
        f.default_w = 1000.0;
        if let Some(Object::Array(df)) = get(doc, fd, b"DescendantFonts") {
            if let Some(Object::Dictionary(cid)) = df.first().map(|o| deref(doc, o)) {
                if let Some(dw) = get_num(doc, cid, b"DW") {
                    f.default_w = dw;
                }
                if let Some(Object::Array(w)) = get(doc, cid, b"W") {
                    let w: Vec<Object> = w.iter().map(|o| deref(doc, o).clone()).collect();
                    let mut i = 0;
                    while i < w.len() {
                        let c = num_of(&w[i]).unwrap_or(0.0) as u32;
                        match w.get(i + 1) {
                            Some(Object::Array(ws)) => {
                                for (k, v) in ws.iter().enumerate() {
                                    if let Some(v) = num_of(deref(doc, v)) {
                                        f.widths.insert(c + k as u32, v);
                                    }
                                }
                                i += 2;
                            }
                            Some(o) => {
                                let hi = num_of(o).unwrap_or(0.0) as u32;
                                let v = w.get(i + 2).and_then(num_of).unwrap_or(f.default_w);
                                for code in c..=hi.min(c + 65535) {
                                    f.widths.insert(code, v);
                                }
                                i += 3;
                            }
                            None => break,
                        }
                    }
                }
            }
        }
        if f.to_unicode.is_empty() {
            f.missing_unicode = true;
        }
    } else {
        let first = get_int(doc, fd, b"FirstChar").unwrap_or(0) as u32;
        if let Some(Object::Array(w)) = get(doc, fd, b"Widths") {
            for (k, v) in w.iter().enumerate() {
                if let Some(v) = num_of(deref(doc, v)) {
                    f.widths.insert(first + k as u32, v);
                }
            }
        }
        if let Some(Object::Dictionary(e)) = get(doc, fd, b"Encoding") {
            if let Some(Object::Array(diff)) = get(doc, e, b"Differences") {
                let mut code = 0u32;
                for o in diff {
                    match deref(doc, o) {
                        Object::Integer(i) => code = *i as u32,
                        Object::Name(n) => {
                            if let Some(c) = glyph_char(&String::from_utf8_lossy(n)) {
                                f.enc.insert(code, c);
                            }
                            code += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
        // a standard 14 font (or a common alias) without a width table: Adobe's metrics
        if f.widths.is_empty() && sub != "Type3" {
            if let Some(fi) = std14_index(&get_name(doc, fd, b"BaseFont").unwrap_or_default()) {
                let enc_name = match get(doc, fd, b"Encoding") {
                    Some(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
                    Some(Object::Dictionary(e)) => get_name(doc, e, b"BaseEncoding").unwrap_or_default(),
                    _ => String::new(),
                };
                let base: &[&str; 256] = if enc_name == "WinAnsiEncoding" { &crate::std14::WIN_ANSI } else { &crate::std14::STANDARD };
                let mut names: Vec<String> = base.iter().map(|s| s.to_string()).collect();
                if let Some(Object::Dictionary(e)) = get(doc, fd, b"Encoding") {
                    if let Some(Object::Array(diff)) = get(doc, e, b"Differences") {
                        let mut code = 0usize;
                        for o in diff {
                            match deref(doc, o) {
                                Object::Integer(i) => code = *i as usize,
                                Object::Name(n) => {
                                    if code < 256 {
                                        names[code] = String::from_utf8_lossy(n).into_owned();
                                    }
                                    code += 1;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                for (code, n) in names.iter().enumerate() {
                    if !n.is_empty() {
                        if let Some(w) = crate::std14::width(fi, n) {
                            f.widths.insert(code as u32, w);
                        }
                    }
                }
                f.default_w = 250.0;
            }
        }
        if sub == "Type3" && f.to_unicode.is_empty() && f.enc.is_empty() {
            f.missing_unicode = true;
        }
    }
    f
}

/// Which standard 14 font a BaseFont name stands for (index into std14::FONTS), following the
/// usual aliases (Arial = Helvetica, Times New Roman = Times, Courier New = Courier) and
/// ignoring a subset prefix ("ABCDEF+").
fn std14_index(base: &str) -> Option<usize> {
    let b = base.rsplit('+').next().unwrap_or(base).to_lowercase().replace([' ', '-', ','], "");
    let bold = b.contains("bold");
    let ital = b.contains("italic") || b.contains("oblique");
    let style = |r: usize| r + if bold && ital { 3 } else if ital { 2 } else if bold { 1 } else { 0 };
    if b.starts_with("helvetica") || b.starts_with("arial") {
        Some(style(0))
    } else if b.starts_with("times") {
        // Times: Roman, Bold, Italic, BoldItalic
        Some(4 + if bold && ital { 3 } else if ital { 2 } else if bold { 1 } else { 0 })
    } else if b.starts_with("courier") {
        Some(style(8))
    } else if b == "symbol" || b.starts_with("symbolmt") {
        Some(12)
    } else if b.starts_with("zapfdingbats") {
        Some(13)
    } else {
        None
    }
}

fn glyph_char(n: &str) -> Option<char> {
    let c = match n {
        "space" => ' ', "period" => '.', "comma" => ',', "hyphen" => '-', "colon" => ':',
        "semicolon" => ';', "quoteright" => '’', "quoteleft" => '‘', "quotedbl" => '"',
        "parenleft" => '(', "parenright" => ')', "slash" => '/', "question" => '?',
        "exclam" => '!', "endash" => '–', "emdash" => '—', "bullet" => '•', "ampersand" => '&',
        "zero" => '0', "one" => '1', "two" => '2', "three" => '3', "four" => '4', "five" => '5',
        "six" => '6', "seven" => '7', "eight" => '8', "nine" => '9', "fi" => 'ﬁ', "fl" => 'ﬂ',
        "adieresis" => 'ä', "odieresis" => 'ö', "udieresis" => 'ü', "Adieresis" => 'Ä',
        "Odieresis" => 'Ö', "Udieresis" => 'Ü', "germandbls" => 'ß', "eacute" => 'é',
        _ => {
            if n.chars().count() == 1 {
                n.chars().next()?
            } else if let Some(h) = n.strip_prefix("uni") {
                char::from_u32(u32::from_str_radix(h.get(0..4)?, 16).ok()?)?
            } else {
                return None;
            }
        }
    };
    Some(c)
}

/// Reads bfchar / bfrange entries of a ToUnicode CMap.
pub fn parse_cmap(data: &[u8]) -> HashMap<u32, String> {
    let text = String::from_utf8_lossy(data);
    let mut toks: Vec<String> = vec![];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => {
                let mut h = String::new();
                for d in chars.by_ref() {
                    if d == '>' {
                        break;
                    }
                    if !d.is_whitespace() {
                        h.push(d);
                    }
                }
                toks.push(format!("<{h}"));
            }
            '[' | ']' => toks.push(c.to_string()),
            c if c.is_whitespace() => {}
            _ => {
                let mut w = c.to_string();
                while let Some(&d) = chars.peek() {
                    if d.is_whitespace() || d == '<' || d == '[' || d == ']' {
                        break;
                    }
                    w.push(d);
                    chars.next();
                }
                toks.push(w);
            }
        }
    }
    fn hexv(t: &str) -> Option<u32> {
        u32::from_str_radix(t.strip_prefix('<')?, 16).ok()
    }
    fn hexs(t: &str) -> String {
        let h = t.trim_start_matches('<');
        let units: Vec<u16> = (0..h.len() / 4).filter_map(|i| u16::from_str_radix(&h[i * 4..i * 4 + 4], 16).ok()).collect();
        if units.is_empty() && h.len() == 2 {
            return u8::from_str_radix(h, 16).map(|b| (b as char).to_string()).unwrap_or_default();
        }
        String::from_utf16_lossy(&units)
    }
    let mut map = HashMap::new();
    let mut i = 0;
    while i < toks.len() {
        if toks[i] == "beginbfchar" {
            i += 1;
            while i + 1 < toks.len() && toks[i] != "endbfchar" {
                if let Some(c) = hexv(&toks[i]) {
                    map.insert(c, hexs(&toks[i + 1]));
                }
                i += 2;
            }
        } else if toks[i] == "beginbfrange" {
            i += 1;
            while i + 2 < toks.len() && toks[i] != "endbfrange" {
                let (lo, hi) = (hexv(&toks[i]), hexv(&toks[i + 1]));
                if toks[i + 2] == "[" {
                    let mut j = i + 3;
                    let mut c = lo.unwrap_or(0);
                    while j < toks.len() && toks[j] != "]" {
                        map.insert(c, hexs(&toks[j]));
                        c += 1;
                        j += 1;
                    }
                    i = j + 1;
                } else {
                    if let (Some(lo), Some(hi)) = (lo, hi) {
                        let base = hexs(&toks[i + 2]);
                        let mut units: Vec<u16> = base.encode_utf16().collect();
                        for c in lo..=hi.min(lo + 65535) {
                            map.insert(c, String::from_utf16_lossy(&units));
                            if let Some(l) = units.last_mut() {
                                *l = l.wrapping_add(1);
                            }
                        }
                    }
                    i += 3;
                }
            }
        }
        i += 1;
    }
    map
}

pub fn win_ansi(c: u32) -> char {
    match c {
        0x80 => '€', 0x82 => '‚', 0x84 => '„', 0x85 => '…', 0x91 => '‘', 0x92 => '’',
        0x93 => '“', 0x94 => '”', 0x95 => '•', 0x96 => '–', 0x97 => '—', 0x99 => '™',
        0xAD => '\u{AD}',
        _ => char::from_u32(c).unwrap_or('?'),
    }
}

/// Inherited page resources.
pub fn page_resources(doc: &Document, page: ObjectId) -> Dictionary {
    let mut cur = doc.get_dictionary(page).ok();
    for _ in 0..32 {
        let Some(d) = cur else { break };
        if let Some(r) = get_dict(doc, d, b"Resources") {
            return r.clone();
        }
        cur = ref_of(d, b"Parent").and_then(|p| doc.get_dictionary(p).ok());
    }
    Dictionary::new()
}

#[derive(Clone)]
struct GState {
    ctm: M,
    fill: [f32; 3],
    stroke: [f32; 3],
    /// text rendering mode (part of the graphics state, saved by q/Q)
    tr: u8,
    /// what is filled is fully see-through
    clear: bool,
    /// what shows at most: the box round the clipping path
    clip: Option<[f64; 4]>,
}

impl GState {
    /// Where a picture shows: the unit square, or as much of it as isn't clipped.
    fn shown(&self) -> [f64; 4] {
        let b = bbox_pts(&self.ctm, &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
        let Some(c) = self.clip else { return b };
        let cut = [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])];
        // One clipped away altogether keeps its place.
        if cut[0] < cut[2] && cut[1] < cut[3] { cut } else { b }
    }
}

struct Marked {
    tag: String,
    mcid: Option<i64>,
    artifact: bool,
    lang: Option<String>,
    /// What is said in place of its text, and how many items the page had before it.
    said: Option<(String, usize)>,
}

struct Interp<'a> {
    doc: &'a Document,
    out: PageContent,
    fonts: HashMap<ObjectId, FontInfo>,
    stack: Vec<Marked>,
    depth: usize,
    /// The page's Do operator whose form is being read.
    top_do: Option<usize>,
    /// The letters of the page's own text, when they're wanted (see `glyphs`).
    glyphs: Option<HashMap<usize, Vec<Glyph>>>,
}

/// One letter (one character code) a text-showing operator of the page draws.
pub struct Glyph {
    /// The string it is in (its place in a TJ's array, 0 for the other operators) and its place
    /// in that string, counted in character codes.
    pub part: usize,
    pub code: usize,
    pub text: String,
    /// Its middle on the page.
    pub mid: (f64, f64),
}

/// The letters each text-showing operator in a page's own content draws.
pub fn glyphs(doc: &Document, page: ObjectId) -> HashMap<usize, Vec<Glyph>> {
    let mut it = Interp { doc, out: PageContent::default(), fonts: HashMap::new(), stack: vec![], depth: 0, top_do: None, glyphs: Some(HashMap::new()) };
    if let Ok(c) = Content::decode(&doc.get_page_content(page)) {
        it.run(&c.operations, &page_resources(doc, page), ID, None);
    }
    it.glyphs.unwrap_or_default()
}

/// The straight lines among a painted path's pieces (see `PageContent::rules`).
fn rules_of(m: &M, lines: &[[f64; 4]], boxes: &[[f64; 4]], stroked: bool, out: &mut Vec<[f64; 4]>) {
    const THIN: f64 = 3.0;
    let mut add = |b: [f64; 4]| {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if (h <= THIN && w > 5.0) || (w <= THIN && h > 5.0) {
            out.push(b);
        }
    };
    let on_page = |b: &[f64; 4]| bbox_pts(m, &[(b[0], b[1]), (b[2], b[3])]);
    if stroked {
        for l in lines {
            let (a, b) = (apply(m, l[0], l[1]), apply(m, l[2], l[3]));
            if (a.0 - b.0).abs() < 0.5 || (a.1 - b.1).abs() < 0.5 {
                add([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]);
            }
        }
    }
    for b in boxes.iter().map(on_page) {
        if stroked && b[2] - b[0] > THIN && b[3] - b[1] > THIN {
            for e in [[b[0], b[1], b[2], b[1]], [b[0], b[3], b[2], b[3]], [b[0], b[1], b[0], b[3]], [b[2], b[1], b[2], b[3]]] {
                add(e);
            }
        } else {
            add(b);
        }
    }
    // a thin box drawn with lines and filled
    if !stroked && !lines.is_empty() {
        let pts: Vec<(f64, f64)> = lines.iter().flat_map(|l| [(l[0], l[1]), (l[2], l[3])]).collect();
        add(bbox_pts(m, &pts));
    }
}

/// What a painted path looks like: its straight lines, its curves (the box around each) and its
/// boxes, on the page. A box's rounded corners don't make it a curve.
fn shape_of(m: &M, bbox: &[f64; 4], lines: &[[f64; 4]], curves: &[[f64; 4]], boxes: usize, filled: Option<[f32; 3]>) -> Shape {
    let size = |b: &[f64; 4]| (b[2] - b[0], b[3] - b[1]);
    let (w, h) = size(bbox);
    let curved = curves.iter().any(|c| {
        let (cw, ch) = size(&bbox_pts(m, &[(c[0], c[1]), (c[2], c[3])]));
        cw > 0.25 * w && cw > 1.0 || ch > 0.25 * h && ch > 1.0
    });
    let slanted: f64 = lines.iter().map(|l| {
        let (a, b) = (apply(m, l[0], l[1]), apply(m, l[2], l[3]));
        let (dx, dy) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
        if dx > 0.2 && dy > 0.2 { dx.hypot(dy) } else { 0.0 }
    }).sum();
    if curved || slanted > 10.0 {
        Shape::Free
    } else if filled.is_some_and(|c| c.iter().any(|v| *v < 0.97)) && (boxes == 1 || (boxes == 0 && lines.len() >= 3)) && w > 3.0 && h > 0.5 {
        Shape::Bar
    } else {
        Shape::Ruled
    }
}

pub fn analyze_page(doc: &Document, page: ObjectId) -> PageContent {
    let mut it = Interp { doc, out: PageContent::default(), fonts: HashMap::new(), stack: vec![], depth: 0, top_do: None, glyphs: None };
    let data = doc.get_page_content(page);
    let res = page_resources(doc, page);
    match Content::decode(&data) {
        Ok(c) => it.run(&c.operations, &res, ID, None),
        Err(_) => it.out.parse_error = !data.is_empty(),
    }
    it.out
}

impl<'a> Interp<'a> {
    fn current_mcid(&self, stm: Option<ObjectId>) -> Option<(Option<ObjectId>, i64)> {
        self.stack.iter().rev().find_map(|m| m.mcid.map(|i| (stm, i)))
    }
    fn in_artifact(&self) -> bool {
        self.stack.iter().any(|m| m.artifact)
    }
    fn lang(&self) -> Option<String> {
        self.stack.iter().rev().find_map(|m| m.lang.clone())
    }

    #[allow(clippy::too_many_arguments)]
    fn push_item(&mut self, kind: Kind, bbox: [f64; 4], text: String, fill: [f32; 3], fs: f64, stm: Option<ObjectId>, ops: (usize, usize)) {
        self.push_item_b(kind, bbox, text, fill, fs, stm, ops, false)
    }
    #[allow(clippy::too_many_arguments)]
    fn push_item_b(&mut self, kind: Kind, bbox: [f64; 4], text: String, fill: [f32; 3], fs: f64, stm: Option<ObjectId>, ops: (usize, usize), bold: bool) {
        let mcid = self.current_mcid(stm);
        let idx = self.out.items.len();
        let (ops, form) = if self.depth == 0 { (Some(ops), None) } else { (None, self.top_do) };
        self.out.items.push(Item { kind, bbox, text, mcid, in_artifact: self.in_artifact(), fill, font_size: fs, lang: self.lang(), bold, ops, form, strings: 1, render_mode: 0, clear: false, sign_part: false, shape: Shape::Ruled });
        if let Some(k) = mcid {
            self.out.by_mcid.entry(k).or_default().push(idx);
        }
    }

    fn font(&mut self, res: &Dictionary, name: &str) -> FontInfo {
        let doc = self.doc;
        let Some(fonts) = get_dict(doc, res, b"Font") else { return FontInfo { default_w: 500.0, ..Default::default() } };
        let Ok(o) = fonts.get(name.as_bytes()) else { return FontInfo { default_w: 500.0, ..Default::default() } };
        if let Object::Reference(id) = o {
            if let Some(f) = self.fonts.get(id) {
                return f.clone();
            }
            let f = match doc.get_dictionary(*id) {
                Ok(d) => font_info(doc, d),
                Err(_) => FontInfo { default_w: 500.0, ..Default::default() },
            };
            self.fonts.insert(*id, f.clone());
            return f;
        }
        match deref(doc, o) {
            Object::Dictionary(d) => font_info(doc, d),
            _ => FontInfo { default_w: 500.0, ..Default::default() },
        }
    }

    fn run(&mut self, ops: &[Operation], res: &Dictionary, base: M, stm: Option<ObjectId>) {
        let doc = self.doc;
        let mut gs = GState { ctm: base, fill: [0.0; 3], stroke: [0.0; 3], tr: 0, clear: false, clip: None };
        let mut gstack: Vec<GState> = vec![];
        // text state
        let (mut tm, mut tlm) = (ID, ID);
        let (mut tc, mut tw, mut th, mut tl, mut ts, mut fs) = (0.0, 0.0, 1.0, 0.0, 0.0, 0.0f64);
        let mut font = FontInfo { default_w: 500.0, ..Default::default() };
        let mut path: Vec<(f64, f64)> = vec![];
        let mut path_start: usize = 0;
        // the path becomes the clipping path once it is painted
        let mut clips = false;
        // the path's straight pieces and boxes, and where it is
        let (mut lines, mut curves, mut boxes): (Vec<[f64; 4]>, Vec<[f64; 4]>, Vec<[f64; 4]>) = (vec![], vec![], vec![]);
        let (mut from, mut at) = ((0.0, 0.0), (0.0, 0.0));
        let n = |o: &Object| num_of(o).unwrap_or(0.0);

        for (oi, op) in ops.iter().enumerate() {
            if matches!(op.operator.as_str(), "m" | "re") && path.is_empty() {
                path_start = oi;
            }
            let a = &op.operands;
            if std::mem::take(&mut clips) && !path.is_empty() {
                let [x0, y0, x1, y1] = path.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
                let c = bbox_pts(&gs.ctm, &[(x0, y0), (x1, y0), (x0, y1), (x1, y1)]);
                gs.clip = Some(gs.clip.map_or(c, |b| [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])]));
            }
            match op.operator.as_str() {
                "W" | "W*" => clips = true,
                "q" => gstack.push(gs.clone()),
                "Q" => {
                    if let Some(g) = gstack.pop() {
                        gs = g
                    }
                }
                "cm" if a.len() == 6 => {
                    let m = [n(&a[0]), n(&a[1]), n(&a[2]), n(&a[3]), n(&a[4]), n(&a[5])];
                    gs.ctm = mul(&m, &gs.ctm);
                }
                "g" if a.len() == 1 => gs.fill = [n(&a[0]) as f32; 3],
                "G" if a.len() == 1 => gs.stroke = [n(&a[0]) as f32; 3],
                "RG" if a.len() == 3 => gs.stroke = [n(&a[0]) as f32, n(&a[1]) as f32, n(&a[2]) as f32],
                "K" if a.len() == 4 => {
                    let (c, m, y, k) = (n(&a[0]), n(&a[1]), n(&a[2]), n(&a[3]));
                    gs.stroke = [((1.0 - c) * (1.0 - k)) as f32, ((1.0 - m) * (1.0 - k)) as f32, ((1.0 - y) * (1.0 - k)) as f32];
                }
                "SC" | "SCN" => {
                    let v: Vec<f64> = a.iter().filter_map(num_of).collect();
                    gs.stroke = match v.len() {
                        1 => [v[0] as f32; 3],
                        3 => [v[0] as f32, v[1] as f32, v[2] as f32],
                        4 => [((1.0 - v[0]) * (1.0 - v[3])) as f32, ((1.0 - v[1]) * (1.0 - v[3])) as f32, ((1.0 - v[2]) * (1.0 - v[3])) as f32],
                        _ => gs.stroke,
                    };
                }
                "Tr" if a.len() == 1 => gs.tr = n(&a[0]).clamp(0.0, 7.0) as u8,
                "rg" if a.len() == 3 => gs.fill = [n(&a[0]) as f32, n(&a[1]) as f32, n(&a[2]) as f32],
                "k" if a.len() == 4 => {
                    let (c, m, y, k) = (n(&a[0]), n(&a[1]), n(&a[2]), n(&a[3]));
                    gs.fill = [((1.0 - c) * (1.0 - k)) as f32, ((1.0 - m) * (1.0 - k)) as f32, ((1.0 - y) * (1.0 - k)) as f32];
                }
                "sc" | "scn" => {
                    let v: Vec<f64> = a.iter().filter_map(num_of).collect();
                    gs.fill = match v.len() {
                        1 => [v[0] as f32; 3],
                        3 => [v[0] as f32, v[1] as f32, v[2] as f32],
                        4 => [((1.0 - v[0]) * (1.0 - v[3])) as f32, ((1.0 - v[1]) * (1.0 - v[3])) as f32, ((1.0 - v[2]) * (1.0 - v[3])) as f32],
                        _ => gs.fill,
                    };
                }
                "BT" => {
                    tm = ID;
                    tlm = ID;
                }
                "Tf" if a.len() == 2 => {
                    if let Some(nm) = name_of(&a[0]) {
                        font = self.font(res, &nm);
                    }
                    fs = n(&a[1]);
                }
                "Tc" if a.len() == 1 => tc = n(&a[0]),
                "Tw" if a.len() == 1 => tw = n(&a[0]),
                "Tz" if a.len() == 1 => th = n(&a[0]) / 100.0,
                "TL" if a.len() == 1 => tl = n(&a[0]),
                "Ts" if a.len() == 1 => ts = n(&a[0]),
                "Td" if a.len() == 2 => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, n(&a[0]), n(&a[1])], &tlm);
                    tm = tlm;
                }
                "TD" if a.len() == 2 => {
                    tl = -n(&a[1]);
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, n(&a[0]), n(&a[1])], &tlm);
                    tm = tlm;
                }
                "Tm" if a.len() == 6 => {
                    tlm = [n(&a[0]), n(&a[1]), n(&a[2]), n(&a[3]), n(&a[4]), n(&a[5])];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -tl], &tlm);
                    tm = tlm;
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if op.operator == "'" || op.operator == "\"" {
                        if op.operator == "\"" && a.len() == 3 {
                            tw = n(&a[0]);
                            tc = n(&a[1]);
                        }
                        tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -tl], &tlm);
                        tm = tlm;
                    }
                    let parts: Vec<Object> = match op.operator.as_str() {
                        "TJ" => match a.first() {
                            Some(Object::Array(v)) => v.clone(),
                            _ => vec![],
                        },
                        _ => a.last().cloned().into_iter().collect(),
                    };
                    let start = tm;
                    let mut x = 0.0f64;
                    // where the first letter starts: a TJ can begin with a move (as a row of a
                    // table cut at its column gaps does), which is no part of what it shows
                    let mut first_x: Option<f64> = None;
                    let mut text = String::new();
                    for (part, p) in parts.iter().enumerate() {
                        match p {
                            Object::String(bytes, _) => {
                                if !bytes.is_empty() {
                                    first_x.get_or_insert(x);
                                }
                                let codes: Vec<u32> = if font.two_byte {
                                    bytes.chunks(2).map(|c| if c.len() == 2 { (c[0] as u32) << 8 | c[1] as u32 } else { c[0] as u32 }).collect()
                                } else {
                                    bytes.iter().map(|&b| b as u32).collect()
                                };
                                for (code, c) in codes.into_iter().enumerate() {
                                    let w = font.widths.get(&c).copied().unwrap_or(font.default_w);
                                    let space = !font.two_byte && c == 32;
                                    let had = text.len();
                                    let before = x;
                                    x += ((w / 1000.0) * fs + tc + if space { tw } else { 0.0 }) * th;
                                    if let Some(u) = font.to_unicode.get(&c) {
                                        text.push_str(u);
                                    } else if let Some(ch) = font.enc.get(&c) {
                                        text.push(*ch);
                                    } else if !font.two_byte {
                                        text.push(win_ansi(c));
                                    } else {
                                        text.push('\u{FFFD}');
                                    }
                                    if let Some(g) = self.glyphs.as_mut().filter(|_| self.depth == 0) {
                                        let mid = apply(&mul(&start, &gs.ctm), (before + x) / 2.0, ts + 0.34 * fs);
                                        g.entry(oi).or_default().push(Glyph { part, code, text: text[had..].to_string(), mid });
                                    }
                                }
                            }
                            o => {
                                if let Some(v) = num_of(o) {
                                    x -= v / 1000.0 * fs * th;
                                    // a gap of more than 0.16 em is a word space: kerning stays
                                    // well inside that (measured on LaTeX and Word output, where
                                    // kerning runs to about -0.1 em and word gaps from -0.2 em)
                                    if v < -160.0 && !text.is_empty() && !text.ends_with(' ') {
                                        text.push(' ');
                                    }
                                }
                            }
                        }
                    }
                    let m = mul(&start, &gs.ctm);
                    let x0 = first_x.unwrap_or(0.0);
                    let bbox = bbox_pts(&m, &[(x0, ts - 0.22 * fs), (x, ts - 0.22 * fs), (x0, ts + 0.9 * fs), (x, ts + 0.9 * fs)]);
                    // rendered size in points: the font size times the vertical scale of text matrix and CTM
                    let scale = (m[2] * m[2] + m[3] * m[3]).sqrt() * fs;
                    tm = mul(&[1.0, 0.0, 0.0, 1.0, x, 0.0], &tm);
                    // stroked text (modes 1 and 2) is seen in its stroke colour
                    let colour = if gs.tr == 1 || gs.tr == 2 { gs.stroke } else { gs.fill };
                    self.push_item_b(Kind::Text, bbox, text, colour, scale, stm, (oi, oi), font.bold);
                    let nstr = parts.iter().filter(|p| matches!(p, Object::String(..))).count();
                    if let Some(last) = self.out.items.last_mut() {
                        if last.kind == Kind::Text {
                            last.strings = nstr.max(1);
                            last.render_mode = gs.tr;
                            last.clear = gs.clear;
                            last.sign_part = font.sign_parts;
                        }
                    }
                }
                "gs" => {
                    let state = a.first().and_then(|o| o.as_name().ok()).and_then(|name| get_dict(doc, get_dict(doc, res, b"ExtGState")?, name));
                    if let Some(opacity) = state.and_then(|s| get_num(doc, s, b"ca")) {
                        gs.clear = opacity <= 0.0;
                    }
                }
                "m" | "l" if a.len() == 2 => {
                    let p = (n(&a[0]), n(&a[1]));
                    path.push(p);
                    if op.operator == "m" {
                        from = p;
                    } else {
                        lines.push([at.0, at.1, p.0, p.1]);
                    }
                    at = p;
                }
                "h" => {
                    lines.push([at.0, at.1, from.0, from.1]);
                    at = from;
                }
                "c" if a.len() == 6 => {
                    path.push((n(&a[0]), n(&a[1])));
                    path.push((n(&a[2]), n(&a[3])));
                    path.push((n(&a[4]), n(&a[5])));
                    let end = (n(&a[4]), n(&a[5]));
                    curves.push([at.0.min(end.0), at.1.min(end.1), at.0.max(end.0), at.1.max(end.1)]);
                    at = end;
                }
                "v" | "y" if a.len() == 4 => {
                    path.push((n(&a[0]), n(&a[1])));
                    path.push((n(&a[2]), n(&a[3])));
                    let end = (n(&a[2]), n(&a[3]));
                    curves.push([at.0.min(end.0), at.1.min(end.1), at.0.max(end.0), at.1.max(end.1)]);
                    at = end;
                }
                "re" if a.len() == 4 => {
                    let (x, y, w, h) = (n(&a[0]), n(&a[1]), n(&a[2]), n(&a[3]));
                    path.extend([(x, y), (x + w, y + h)]);
                    boxes.push([x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]);
                }
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                    if !path.is_empty() {
                        let bbox = bbox_pts(&gs.ctm, &path);
                        // a line only stroked shows the stroke colour
                        let colour = if matches!(op.operator.as_str(), "S" | "s") { gs.stroke } else { gs.fill };
                        self.push_item(Kind::Path, bbox, String::new(), colour, 0.0, stm, (path_start, oi));
                        if matches!(op.operator.as_str(), "s" | "b" | "b*") {
                            lines.push([at.0, at.1, from.0, from.1]);
                        }
                        let filled = !matches!(op.operator.as_str(), "S" | "s");
                        let shape = shape_of(&gs.ctm, &bbox, &lines, &curves, boxes.len(), filled.then_some(gs.fill));
                        if let Some(it) = self.out.items.last_mut() {
                            it.shape = shape;
                        }
                        rules_of(&gs.ctm, &lines, &boxes, !op.operator.eq_ignore_ascii_case("f") && op.operator != "f*", &mut self.out.rules);
                    }
                    path.clear();
                    lines.clear();
                    curves.clear();
                    boxes.clear();
                }
                "n" => {
                    path.clear();
                    lines.clear();
                    curves.clear();
                    boxes.clear();
                }
                "sh" => {
                    let bbox = bbox_pts(&gs.ctm, &[(0.0, 0.0), (1.0, 1.0)]);
                    self.push_item(Kind::Shading, bbox, String::new(), gs.fill, 0.0, stm, (oi, oi));
                }
                "BI" => {
                    self.push_item(Kind::Image, gs.shown(), String::new(), gs.fill, 0.0, stm, (oi, oi));
                }
                "Do" if a.len() == 1 => {
                    let Some(nm) = name_of(&a[0]) else { continue };
                    let Some(xo) = get_dict(doc, res, b"XObject") else { continue };
                    let xref = ref_of(xo, nm.as_bytes());
                    let Some(Object::Stream(s)) = xo.get(nm.as_bytes()).ok().map(|o| deref(doc, o)) else { continue };
                    let sub = get_name(doc, &s.dict, b"Subtype").unwrap_or_default();
                    if sub == "Image" {
                        self.push_item(Kind::Image, gs.shown(), String::new(), gs.fill, 0.0, stm, (oi, oi));
                    } else if sub == "Form" && self.depth < 8 {
                        let m = match get(doc, &s.dict, b"Matrix") {
                            Some(Object::Array(v)) if v.len() == 6 => {
                                [n(&v[0]), n(&v[1]), n(&v[2]), n(&v[3]), n(&v[4]), n(&v[5])]
                            }
                            _ => ID,
                        };
                        let fres = get_dict(doc, &s.dict, b"Resources").cloned().unwrap_or_else(|| res.clone());
                        let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                        if let Ok(c) = Content::decode(&data) {
                            if self.depth == 0 {
                                self.top_do = Some(oi);
                            }
                            self.depth += 1;
                            // Marked content inside a form with its own StructParents belongs to that stream.
                            let own = s.dict.has(b"StructParents");
                            let sub_stm = if own { xref } else { stm };
                            self.run(&c.operations, &fres, mul(&m, &gs.ctm), sub_stm);
                            self.depth -= 1;
                        }
                    }
                }
                "BMC" | "BDC" => {
                    let tag = a.first().and_then(name_of).unwrap_or_default();
                    let props: Option<Dictionary> = match a.get(1) {
                        Some(Object::Dictionary(d)) => Some(d.clone()),
                        Some(Object::Name(pn)) => get_dict(doc, res, b"Properties")
                            .and_then(|p| get_dict(doc, p, pn))
                            .cloned(),
                        _ => None,
                    };
                    let mcid = props.as_ref().and_then(|p| get_int(doc, p, b"MCID"));
                    let lang = props.as_ref().and_then(|p| get_text(doc, p, b"Lang"));
                    let actual = props.as_ref().and_then(|p| get_text(doc, p, b"ActualText"));
                    let artifact = tag == "Artifact";
                    let in_tagged = self.stack.iter().any(|m| m.mcid.is_some());
                    let in_art = self.in_artifact();
                    if let Some(i) = mcid {
                        self.out.declared.insert((stm, i));
                        if artifact {
                            self.out.artifact_mcids.insert((stm, i));
                        }
                    }
                    self.out.sections.push(Section {
                        tag: tag.clone(),
                        mcid,
                        artifact,
                        artifact_in_tagged: artifact && in_tagged,
                        tagged_in_artifact: mcid.is_some() && in_art,
                        lang: lang.clone(),
                        actual_text: actual.clone(),
                    });
                    let said = actual.filter(|t| !t.trim().is_empty()).map(|t| (t, self.out.items.len()));
                    self.stack.push(Marked { tag, mcid, artifact, lang, said });
                }
                "EMC" => {
                    // characters drawn as shapes have only a space for text: where what is said has
                    // all of the text and more, it is the text
                    if let Some((said, from)) = self.stack.pop().and_then(|m| m.said) {
                        let items = self.out.items.get_mut(from..).unwrap_or_default();
                        let letters = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<Vec<char>>();
                        let (all, shown) = (letters(&said), items.iter().flat_map(|i| letters(&i.text)).collect::<Vec<char>>());
                        let mut rest = all.iter();
                        if shown.len() < all.len() && shown.iter().all(|c| rest.any(|r| r == c)) {
                            let mut said = Some(said);
                            for i in items.iter_mut().filter(|i| i.kind == Kind::Text) {
                                i.text = said.take().unwrap_or_default();
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let _ = &self.stack.last().map(|m| &m.tag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_fonts_whose_names_do_not_say_bold() {
        let doc = Document::new();
        let bold = |name: &str| {
            let mut fd = Dictionary::new();
            fd.set("BaseFont", Object::Name(name.as_bytes().to_vec()));
            font_info(&doc, &fd).bold
        };
        for name in ["RCUMTF+NimbusRomNo9L-Medi", "NimbusRomNo9L-MediItal", "CYUPTR+CMBX10", "CMB10", "URWGothicL-Demi", "Helvetica-Bold"] {
            assert!(bold(name), "{name}");
        }
        for name in ["AECCXO+NimbusRomNo9L-Regu", "FUIULY+CMR10", "HelveticaNeue-Medium", "Times-Roman"] {
            assert!(!bold(name), "{name}");
        }
    }
}
