//! Small PDFs built for tests, and behaviour checks of the checker and the repair tools: each
//! check makes a small PDF just below and just above a limit (or with and without a condition),
//! runs the checker or tool on it, and says whether TagCraft behaves as it should.

use crate::checks::{self, CheckSet, Report};
use crate::model::{InsertPos, PdfDoc};
use crate::util::*;
use crate::{extra, tools};
use crate::dump::strings_by_mcid;
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

// ----- building small test PDFs -----

/// A structure element for a test document.
pub struct E {
    s: &'static str,
    mcid: Option<(usize, i64)>,
    kids: Vec<E>,
    block: bool,
    alt: Option<&'static str>,
    /// Table attributes (RowSpan, ColSpan)
    span: Option<(i64, i64)>,
}

pub(crate) fn el(s: &'static str, kids: Vec<E>) -> E {
    E { s, mcid: None, kids, block: false, alt: None, span: None }
}
pub(crate) fn mc(s: &'static str, page: usize, mcid: i64) -> E {
    E { s, mcid: Some((page, mcid)), kids: vec![], block: false, alt: None, span: None }
}
impl E {
    fn block(mut self) -> E {
        self.block = true;
        self
    }
    fn span(mut self, rows: i64, cols: i64) -> E {
        self.span = Some((rows, cols));
        self
    }
    fn alt(mut self, a: &'static str) -> E {
        self.alt = Some(a);
        self
    }
}

fn dict(p: Vec<(&str, Object)>) -> Dictionary {
    let mut d = Dictionary::new();
    for (k, v) in p {
        d.set(k, v);
    }
    d
}

fn add_elem(doc: &mut Document, e: &E, parent: ObjectId, pages: &[ObjectId]) -> ObjectId {
    let id = doc.new_object_id();
    let mut d = dict(vec![("Type", name_obj("StructElem")), ("S", name_obj(e.s)), ("P", Object::Reference(parent))]);
    if let Some((p, m)) = e.mcid {
        d.set("Pg", Object::Reference(pages[p]));
        d.set("K", Object::Integer(m));
    } else {
        let kids: Vec<Object> = e.kids.iter().map(|k| Object::Reference(add_elem(doc, k, id, pages))).collect();
        d.set("K", Object::Array(kids));
    }
    let mut attrs = vec![];
    if e.block {
        attrs.push(Object::Dictionary(dict(vec![("O", name_obj("Layout")), ("Placement", name_obj("Block"))])));
    }
    if let Some((rs, cs)) = e.span {
        attrs.push(Object::Dictionary(dict(vec![("O", name_obj("Table")), ("RowSpan", Object::Integer(rs)), ("ColSpan", Object::Integer(cs))])));
    }
    match attrs.len() {
        0 => {}
        1 => d.set("A", attrs.pop().unwrap()),
        _ => d.set("A", Object::Array(attrs)),
    }
    if let Some(a) = e.alt {
        d.set("Alt", text_obj(a));
    }
    doc.objects.insert(id, Object::Dictionary(d));
    id
}

/// Every behaviour check (see `probe`).
pub const CHECKS: [&str; 37] = [
    "contrast ratio normal text", "contrast ratio large text", "large text size", "large text size bold", "artifacted body margin",
    "generated text pattern 1", "generated text pattern 2", "tagged to artifacted ratio check", "lowercase start check", "language syntax",
    "language primary subtag lists", "invalid parent set", "inappropriate parent set", "inline parent set", "document not root severity",
    "heading skip rule", "bookmarks without headings reported", "zoom steps", "pixels per point at 100 %", "tag selection rule", "undo depth",
    "placement enum Block", "block element in inline parent allowed when", "inline element in grouping parent allowed when",
    "remove all containers scope", "remove artifacts keeps content", "artifact non-tagged grouping", "fix placement targets",
    "insert spaces word-break characters", "insert spaces option range", "insert spaces defaults", "insert spaces without a font space",
    "fix cid to gid target", "toc links source elements", "insert spaces scope", "insert spaces decision", "contrast text rendering modes",
];

/// Checks on files with several cases on one page or across pages.
const FILE_CHECKS: [&str; 3] = ["reset zooms targets", "table regularity cases", "text rendering modes contrast"];

/// A document from page contents (fonts F1 Helvetica, F2 Helvetica-Bold, F3 Helvetica with no
/// space in its width table), an optional tag tree and an optional language.
pub fn build(pages: &[&str], tree: Option<Vec<E>>, lang: Option<&str>) -> PdfDoc {
    build_with(pages, tree, lang, false)
}

/// An embedded Type 2 CID font (DejaVu Sans when it's installed) as resource F4, without a
/// CIDToGIDMap: what Fix CID to GID Mapping repairs.
fn cid_font(doc: &mut Document) -> ObjectId {
    let ttf = ["/usr/share/fonts/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"].iter().find_map(|p| std::fs::read(p).ok()).unwrap_or_else(|| vec![0u8; 16]);
    let mut ff = Stream::new(dict(vec![("Length1", Object::Integer(ttf.len() as i64))]), ttf);
    let _ = ff.compress();
    let ff = doc.add_object(ff);
    let desc = doc.add_object(dict(vec![
        ("Type", name_obj("FontDescriptor")),
        ("FontName", name_obj("AAAAAA+DejaVuSans")),
        ("Flags", Object::Integer(32)),
        ("FontBBox", Object::Array(vec![(-1021).into(), (-463).into(), 1793.into(), 1232.into()])),
        ("ItalicAngle", Object::Integer(0)),
        ("Ascent", Object::Integer(928)),
        ("Descent", Object::Integer(-236)),
        ("CapHeight", Object::Integer(729)),
        ("StemV", Object::Integer(80)),
        ("FontFile2", Object::Reference(ff)),
    ]));
    let csi = dict(vec![("Registry", Object::string_literal("Adobe")), ("Ordering", Object::string_literal("Identity")), ("Supplement", Object::Integer(0))]);
    let cid = doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("CIDFontType2")), ("BaseFont", name_obj("AAAAAA+DejaVuSans")), ("CIDSystemInfo", Object::Dictionary(csi)), ("FontDescriptor", Object::Reference(desc)), ("DW", Object::Integer(600))]));
    let tu = doc.add_object(Stream::new(Dictionary::new(), b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Adobe-Identity-UCS def /CMapType 2 def 1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfrange <0024> <003D> <0041> endbfrange endcmap CMapName currentdict /CMap defineresource pop end end".to_vec()));
    doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("Type0")), ("BaseFont", name_obj("AAAAAA+DejaVuSans")), ("Encoding", name_obj("Identity-H")), ("DescendantFonts", Object::Array(vec![Object::Reference(cid)])), ("ToUnicode", Object::Reference(tu))]))
}

pub fn build_with(pages: &[&str], tree: Option<Vec<E>>, lang: Option<&str>, with_cid: bool) -> PdfDoc {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let f = |doc: &mut Document, base: &str| doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("Type1")), ("BaseFont", name_obj(base)), ("Encoding", name_obj("WinAnsiEncoding"))]));
    let (f1, f2) = (f(&mut doc, "Helvetica"), f(&mut doc, "Helvetica-Bold"));
    let f3 = doc.add_object(dict(vec![
        ("Type", name_obj("Font")),
        ("Subtype", name_obj("Type1")),
        ("BaseFont", name_obj("Helvetica")),
        ("FirstChar", Object::Integer(65)),
        ("LastChar", Object::Integer(122)),
        ("Widths", Object::Array(vec![Object::Integer(600); 58])),
    ]));
    let mut fonts = dict(vec![("F1", Object::Reference(f1)), ("F2", Object::Reference(f2)), ("F3", Object::Reference(f3))]);
    if with_cid {
        fonts.set("F4", Object::Reference(cid_font(&mut doc)));
    }
    let res = dict(vec![("Font", Object::Dictionary(fonts))]);
    let mut ids = vec![];
    for c in pages {
        let s = doc.add_object(Stream::new(Dictionary::new(), c.as_bytes().to_vec()));
        ids.push(doc.add_object(dict(vec![
            ("Type", name_obj("Page")),
            ("Parent", Object::Reference(pages_id)),
            ("MediaBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()])),
            ("Contents", Object::Reference(s)),
            ("Resources", Object::Dictionary(res.clone())),
        ])));
    }
    doc.objects.insert(pages_id, Object::Dictionary(dict(vec![("Type", name_obj("Pages")), ("Kids", Object::Array(ids.iter().map(|i| Object::Reference(*i)).collect())), ("Count", Object::Integer(ids.len() as i64))])));
    let mut cat = dict(vec![("Type", name_obj("Catalog")), ("Pages", Object::Reference(pages_id))]);
    if let Some(l) = lang {
        cat.set("Lang", text_obj(l));
    }
    if let Some(t) = &tree {
        let root = doc.new_object_id();
        let kids: Vec<Object> = t.iter().map(|e| Object::Reference(add_elem(&mut doc, e, root, &ids))).collect();
        doc.objects.insert(root, Object::Dictionary(dict(vec![("Type", name_obj("StructTreeRoot")), ("K", Object::Array(kids))])));
        cat.set("StructTreeRoot", Object::Reference(root));
        cat.set("MarkInfo", Object::Dictionary(dict(vec![("Marked", Object::Boolean(true))])));
    }
    let cat = doc.add_object(cat);
    doc.trailer.set("Root", Object::Reference(cat));
    let mut buf = vec![];
    doc.save_to(&mut buf).expect("test PDF");
    let mut d = PdfDoc::load(buf.clone(), None).expect("test PDF loads");
    if d.tree.root.is_some() {
        // a tagged test file gets its structural parent tree, like any real tagged PDF
        d.rebuild_parent_tree();
        let bytes = d.to_bytes().expect("saves");
        d = PdfDoc::load(bytes, None).expect("reloads");
    }
    d
}

fn report(d: &PdfDoc) -> Report {
    checks::run(d, checks::Options::default())
}
fn has(d: &PdfDoc, set: CheckSet, check: &str, msg_part: &str) -> bool {
    report(d).issues.iter().any(|i| i.set == set && i.check == check && i.msg.contains(msg_part))
}

/// sRGB grey level whose contrast with white is `ratio`.
fn grey_for(ratio: f64) -> f64 {
    let l = 1.05 / ratio - 0.05;
    if l <= 0.0031308 {
        12.92 * l
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

fn low_contrast(ratio: f64, size: i32, bold: bool) -> bool {
    let c = format!("/P <</MCID 0>> BDC BT /{} {size} Tf {:.4} g 50 700 Td (Contrast sample text) Tj ET EMC", if bold { "F2" } else { "F1" }, grey_for(ratio));
    let d = build(&[&c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
    has(&d, CheckSet::Wcag, "Text contrast", "")
}

/// 12 pt grey text at 2:1 on white, drawn with the given colour and rendering operators.
fn mode_line(ops: &str, y: i32, m: i64, text: &str) -> String {
    format!("/P <</MCID {m}>> BDC BT /F1 12 Tf {ops} 50 {y} Td ({text}) Tj ET EMC\n")
}

fn render_mode_lines() -> Vec<String> {
    let g = grey_for(2.0);
    vec![
        mode_line(&format!("{g:.4} g"), 700, 0, "Filled grey text"),
        mode_line(&format!("{g:.4} g 3 Tr"), 650, 1, "Invisible grey text"),
        mode_line(&format!("0 g {g:.4} G 1 Tr"), 600, 2, "Outlined grey text"),
        mode_line(&format!("{g:.4} g 7 Tr"), 550, 3, "Clipping grey text"),
    ]
}

/// Which of the four lines the WCAG contrast check reports, each on a page of its own.
fn render_mode_contrast() -> Vec<bool> {
    render_mode_lines()
        .iter()
        .map(|l| {
            let d = build(&[l.replace("MCID 1>>", "MCID 0>>").replace("MCID 2>>", "MCID 0>>").replace("MCID 3>>", "MCID 0>>").as_str()], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
            has(&d, CheckSet::Wcag, "Text contrast", "")
        })
        .collect()
}

fn page_text(d: &PdfDoc) -> Vec<String> {
    d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Text).map(|i| i.text.clone()).collect()
}


fn page_ops(d: &PdfDoc) -> Vec<lopdf::content::Operation> {
    Content::decode(&d.doc.get_page_content(d.pages[0])).map(|c| c.operations).unwrap_or_default()
}

// ----- the checks -----

/// (what was done, what was seen, whether TagCraft behaves as it should), or why the check
/// can't run.
type Probe = Result<(String, String, bool), String>;

fn probe(name: &str) -> Probe {
    let yes = |b: bool| if b { "reported" } else { "not reported" };
    Ok(match name {
        "contrast ratio normal text" => {
            let (a, b) = (low_contrast(4.4, 12, false), low_contrast(4.6, 12, false));
            ("12 pt grey text on white at contrast 4.4:1 and 4.6:1".into(), format!("4.4: {}, 4.6: {}", yes(a), yes(b)), a && !b)
        }
        "contrast text rendering modes" => {
            let got = render_mode_contrast();
            ("12 pt grey text at 2:1 drawn filled (Tr 0), invisible (Tr 3), outlined grey over a black fill (Tr 1) and as a clip (Tr 7)".into(), format!("reported: {got:?}"), got == vec![true, false, true, false])
        }
        "text rendering modes contrast" => {
            let c: String = render_mode_lines().concat();
            let d = build(&[&c], Some(vec![el("Document", vec![mc("P", 0, 0), mc("P", 0, 1), mc("P", 0, 2), mc("P", 0, 3)])]), Some("en-US"));
            let found: Vec<String> = report(&d).issues.iter().filter(|i| i.set == CheckSet::Wcag && i.check == "Text contrast").map(|i| i.msg.clone()).collect();
            ("the same four lines on one page".into(), found.join("; "), found.len() == 2)
        }
        "contrast ratio large text" => {
            let (a, b) = (low_contrast(2.9, 20, false), low_contrast(3.1, 20, false));
            ("20 pt text at 2.9:1 and 3.1:1".into(), format!("2.9: {}, 3.1: {}", yes(a), yes(b)), a && !b)
        }
        "large text size" => {
            let (a, b) = (low_contrast(3.2, 17, false), low_contrast(3.2, 18, false));
            ("regular text at 3.2:1, 17 pt and 18 pt".into(), format!("17 pt: {}, 18 pt: {}", yes(a), yes(b)), a && !b)
        }
        "large text size bold" => {
            let (a, b) = (low_contrast(3.2, 13, true), low_contrast(3.2, 14, true));
            ("bold text at 3.2:1, 13 pt and 14 pt".into(), format!("13 pt: {}, 14 pt: {}", yes(a), yes(b)), a && !b)
        }
        "artifacted body margin" => {
            let at = |y: i32| {
                let c = format!("/Artifact BMC BT /F1 10 Tf 50 {y} Td (Running text) Tj ET EMC");
                let d = build(&[&c], Some(vec![el("Document", vec![])]), Some("en-US"));
                has(&d, CheckSet::Quality, "Artifacted body text", "")
            };
            // page height 842: 15 % = 126 pt from the top and bottom edges
            let (top, inner, bottom) = (at(800), at(600), at(30));
            ("artifact text at 42 pt (5 %), 242 pt (29 %) from the top and 30 pt from the bottom of an 842 pt page".into(), format!("5 % from top: {}, 29 %: {}, bottom 4 %: {}", yes(top), yes(inner), yes(bottom)), !top && inner && !bottom)
        }
        "generated text pattern 1" | "generated text pattern 2" => {
            let alt_flag = |alt: &'static str| {
                let d = build(&["/Figure <</MCID 0>> BDC 50 600 100 100 re f EMC"], Some(vec![el("Document", vec![mc("Figure", 0, 0).alt(alt)])]), Some("en-US"));
                has(&d, CheckSet::Quality, "Generated alternative text", "")
            };
            if name.ends_with('1') {
                let (a, b, c) = (alt_flag("C:\\My Pictures\\garden view"), alt_flag("file:/home/me/garden view"), alt_flag("Garden view in spring"));
                ("alternative text 'C:\\My Pictures\\garden view', 'file:/home/me/garden view', 'Garden view in spring'".into(), format!("{}, {}, {}", yes(a), yes(b), yes(c)), a && b && !c)
            } else {
                let (a, b) = (alt_flag("image001.png"), alt_flag("Garden view.png"));
                ("alternative text 'image001.png' and 'Garden view.png' (has a space)".into(), format!("{}, {}", yes(a), yes(b)), a && !b)
            }
        }
        "tagged to artifacted ratio check" | "lowercase start check" | "bookmarks without headings reported" => {
            let d = build(&["/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (lowercase start, no headings) Tj ET EMC"], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
            let r = report(&d);
            let word = match name {
                "tagged to artifacted ratio check" => "ratio",
                "lowercase start check" => "lowercase",
                _ => "Bookmarks",
            };
            let found = if word == "Bookmarks" { r.issues.iter().any(|i| i.check == "Bookmarks") } else { r.ran.iter().any(|x| x.2.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == word)) };
            (format!("a document with lowercase text and no headings; looked for a '{word}' finding"), if found { "present".into() } else { "absent".into() }, !found)
        }
        "language syntax" => {
            let flag = |l: &str| {
                let d = build(&["/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC"], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some(l));
                report(&d).issues.iter().any(|i| i.check == "Document language" && i.set == CheckSet::PdfUa)
            };
            let (a, b, c) = (flag("en-US"), flag("en_US"), flag("x-klingon-tlhIngan-123456789"));
            ("document language 'en-US', 'en_US', and a 9-character subtag".into(), format!("{}, {}, {}", yes(a), yes(b), yes(c)), !a && b && c)
        }
        "language primary subtag lists" => {
            let flag = |l: &str| {
                let d = build(&["/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC"], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some(l));
                report(&d).issues.iter().any(|i| i.check == "Document language" && i.set == CheckSet::PdfUa)
            };
            let (a, b, c, z) = (flag("de"), flag("haw"), flag("yue"), flag("xq"));
            ("languages de (639-1), haw (639-2), yue (639-3) and xq (in none)".into(), format!("{}, {}, {}, {}", yes(a), yes(b), yes(c), yes(z)), !a && !b && !c && z)
        }
        "invalid parent set" => {
            let p = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Cell text) Tj ET EMC";
            let bad = build(&[p], Some(vec![el("Document", vec![el("Table", vec![mc("P", 0, 0)])])]), Some("en-US"));
            let good = build(&[p], Some(vec![el("Document", vec![el("Div", vec![mc("P", 0, 0)])])]), Some("en-US"));
            let (a, b) = (has(&bad, CheckSet::PdfUa, "Nesting of structure elements", "Invalid use of a \"P\""), has(&good, CheckSet::PdfUa, "Nesting of structure elements", "\"P\""));
            ("a P tag directly inside a Table, and inside a Div".into(), format!("in Table: {}, in Div: {}", yes(a), yes(b)), a && !b)
        }
        "inappropriate parent set" => {
            let p = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC";
            let d = build(&[p], Some(vec![el("Document", vec![el("H1", vec![mc("P", 0, 0)])])]), Some("en-US"));
            let r = report(&d);
            let found: Vec<String> = r.issues.iter().filter(|i| i.check == "Nesting of structure elements").map(|i| i.msg.clone()).collect();
            let a = found.iter().any(|m| m.contains("\"P\""));
            ("a P tag inside an H1".into(), if found.is_empty() { "nothing reported".into() } else { found.join("; ") }, a)
        }
        "inline parent set" | "block element in inline parent allowed when" => {
            let p = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC";
            let bad = build(&[p], Some(vec![el("Document", vec![el("Span", vec![mc("P", 0, 0)])])]), Some("en-US"));
            let ok = build(&[p], Some(vec![el("Document", vec![el("Span", vec![mc("P", 0, 0).block()])])]), Some("en-US"));
            let (a, b) = (has(&bad, CheckSet::PdfUa, "Nesting of structure elements", "\"P\""), has(&ok, CheckSet::PdfUa, "Nesting of structure elements", "\"P\""));
            // a block element in an inline parent is reported even with Placement Block
            let ok = if name == "inline parent set" { a } else { a && b };
            ("a P tag inside a Span, without and with Placement Block".into(), format!("without: {}, with Block: {}", yes(a), yes(b)), ok)
        }
        "reset zooms targets" => {
            // links on page 1 to page 2: an explicit XYZ Dest, a GoTo action with an XYZ D, a
            // named XYZ destination, a named FitH destination and an explicit Fit destination
            let p = "BT /F1 12 Tf 50 700 Td (Links) Tj ET";
            let mut d = build(&[p, p], None, Some("en-US"));
            let p2 = Object::Reference(d.pages[1]);
            let xyz = |top: i64, z: f32| Object::Array(vec![p2.clone(), name_obj("XYZ"), 0.into(), top.into(), Object::Real(z)]);
            let rect = |k: i64| Object::Array(vec![50.into(), (600 - 30 * k).into(), 150.into(), (620 - 30 * k).into()]);
            let link = |k: i64, extra: (&str, Object)| dict(vec![("Type", name_obj("Annot")), ("Subtype", name_obj("Link")), ("Rect", rect(k)), ("Border", Object::Array(vec![0.into(), 0.into(), 0.into()])), extra]);
            let links = vec![
                link(0, ("Dest", xyz(800, 2.0))),
                link(1, ("A", Object::Dictionary(dict(vec![("S", name_obj("GoTo")), ("D", xyz(700, 1.5))])))),
                link(2, ("Dest", Object::string_literal("chap1"))),
                link(3, ("Dest", Object::string_literal("chap2"))),
                link(4, ("Dest", Object::Array(vec![p2.clone(), name_obj("Fit")]))),
            ];
            let ids: Vec<Object> = links.into_iter().map(|l| Object::Reference(d.doc.add_object(l))).collect();
            let tree = d.doc.add_object(dict(vec![("Names", Object::Array(vec![Object::string_literal("chap1"), xyz(600, 3.0), Object::string_literal("chap2"), Object::Array(vec![p2.clone(), name_obj("FitH"), 500.into()])]))]));
            let names = d.doc.add_object(dict(vec![("Dests", Object::Reference(tree))]));
            d.set_catalog_entry("Names", Some(Object::Reference(names)));
            let pg = d.pages[0];
            if let Ok(pd) = d.doc.get_dictionary_mut(pg) {
                pd.set("Annots", Object::Array(ids));
            }
            let bytes = d.to_bytes().expect("saves");
            let mut d = PdfDoc::load(bytes, None).expect("loads");
            let msg = crate::tools::reset_zooms(&mut d);
            ("five links: explicit XYZ, GoTo XYZ, named XYZ, named FitH and explicit Fit destinations".into(), msg.clone(), msg.contains("on 3 link"))
        }
        "table regularity cases" => {
            // four tables (each cell a TH or TD with its own text): first row narrower than the
            // second; first row wider than the second; a RowSpan that fits; a RowSpan reaching
            // past the last row
            let mut c = String::new();
            let mut n = 0i64;
            let mut cell = |t: &'static str, y: i32, x: i32| {
                c.push_str(&format!("/{t} <</MCID {n}>> BDC BT /F1 10 Tf {x} {y} Td (c{n}) Tj ET EMC\n"));
                n += 1;
                mc(t, 0, n - 1)
            };
            let t1 = el("Table", vec![el("TR", vec![cell("TH", 800, 50), cell("TH", 800, 100)]), el("TR", vec![cell("TD", 785, 50), cell("TD", 785, 100), cell("TD", 785, 150)])]);
            let t2 = el("Table", vec![el("TR", vec![cell("TH", 740, 50), cell("TH", 740, 100), cell("TH", 740, 150)]), el("TR", vec![cell("TD", 725, 50), cell("TD", 725, 100)])]);
            let t3 = el("Table", vec![el("TR", vec![cell("TH", 680, 50).span(3, 1), cell("TD", 680, 100)]), el("TR", vec![cell("TD", 665, 100)]), el("TR", vec![cell("TD", 650, 100)])]);
            let t4 = el("Table", vec![el("TR", vec![cell("TH", 600, 50).span(3, 1), cell("TD", 600, 100)]), el("TR", vec![cell("TD", 585, 100)])]);
            let d = build(&[&c], Some(vec![el("Document", vec![t1, t2, t3, t4])]), Some("en-US"));
            let r = report(&d);
            let rows: Vec<String> = r.issues.iter().filter(|i| i.set == CheckSet::PdfUa && i.msg == "Irregular table row").map(|i| d.tree.nodes.get(&i.elem.unwrap()).map(|n| n.role().to_string()).unwrap_or_default()).collect();
            ("tables: narrow first row, wide first row, a fitting RowSpan, a RowSpan past the end".into(), format!("irregular on: {rows:?}"), rows == vec!["TR", "TR", "Table"])
        }
        "inline element in grouping parent allowed when" => {
            let p = "/Span <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC";
            let bad = build(&[p], Some(vec![el("Document", vec![el("Sect", vec![mc("Span", 0, 0)])])]), Some("en-US"));
            let ok = build(&[p], Some(vec![el("Document", vec![el("Sect", vec![mc("Span", 0, 0).block()])])]), Some("en-US"));
            let (a, b) = (has(&bad, CheckSet::PdfUa, "Nesting of structure elements", "\"Span\""), has(&ok, CheckSet::PdfUa, "Nesting of structure elements", "\"Span\""));
            ("a Span tag directly inside a Sect, without and with Placement Block".into(), format!("without: {}, with Block: {}", yes(a), yes(b)), a && !b)
        }
        "document not root severity" => {
            let p = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC";
            let d = build(&[p], Some(vec![el("Sect", vec![el("Document", vec![mc("P", 0, 0)])])]), Some("en-US"));
            let i = report(&d).issues.into_iter().find(|i| i.msg.contains("\"Document\" structure element found which is not a root element"));
            let sev = i.map(|i| if i.sev == checks::Sev::Warn { "warning" } else { "error" }).unwrap_or("not reported");
            ("a Document tag inside a Sect".into(), sev.to_string(), sev == "warning")
        }
        "heading skip rule" => {
            let c = "/H1 <</MCID 0>> BDC BT /F2 20 Tf 50 750 Td (One) Tj ET EMC /HX <</MCID 1>> BDC BT /F2 14 Tf 50 700 Td (Two) Tj ET EMC";
            let run = |second: &'static str| {
                let c = c.replace("/HX", &format!("/{second}"));
                let d = build(&[&c], Some(vec![el("Document", vec![mc("H1", 0, 0), mc(second, 0, 1)])]), Some("en-US"));
                has(&d, CheckSet::PdfUa, "Heading levels", "skips")
            };
            let (a, b, c2) = (run("H2"), run("H3"), run("H1"));
            ("H1 followed by H2, H3 and H1".into(), format!("H2: {}, H3: {}, H1: {}", yes(a), yes(b), yes(c2)), !a && b && !c2)
        }
        "zoom steps" => {
            let mut z = crate::app::ZOOM_STEPS[0];
            let mut seen = vec![z];
            loop {
                let n = crate::app::step_zoom(z, 1);
                if n == z {
                    break;
                }
                seen.push(n);
                z = n;
            }
            let s: Vec<String> = seen.iter().map(|v| format!("{v}")).collect();
            ("pressed Zoom In from the smallest step until it stopped".into(), format!("{} %", s.join(",")), s.join(",") == "10,25,50,75,100,125,150,200,400,500")
        }
        "pixels per point at 100 %" => ("read the page scale at 100 % zoom".into(), format!("{:.4}", crate::app::PX_PER_PT), (crate::app::PX_PER_PT - 1.0).abs() < 0.001),
        "tag selection rule" => {
            // "Box" is drawn at x 50, font 12: about 50..72 wide, 697..711 tall
            let c = "BT /F1 12 Tf 50 700 Td (Box) Tj ET";
            let run = |r: [f64; 4]| {
                let mut d = build(&[c], Some(vec![el("Document", vec![])]), Some("en-US"));
                d.tag_region(0, r, "P", false, None, InsertPos::After).map(|x| x.1).unwrap_or(0)
            };
            let (a, b, c) = (run([55.0, 698.0, 75.0, 712.0]), run([30.0, 690.0, 56.0, 720.0]), run([10.0, 690.0, 40.0, 720.0]));
            ("a box over the centre of the word, a box over its left edge only, a box beside it".into(), format!("centre: {a} object tagged, edge: {b}, beside: {c}"), a == 1 && b == 1 && c == 0)
        }
        "undo depth" => {
            let mut d = build(&["/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC"], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
            let p = *d.tree.order.iter().find(|i| d.tree.nodes[i].role() == "P").unwrap();
            for i in 0..40 {
                d.set_text(p, "T", Some(&format!("edit {i}")));
            }
            let mut n = 0;
            while d.undo() {
                n += 1;
            }
            ("made 40 changes, then pressed Undo until it stopped".into(), format!("{n} undos"), n == 30)
        }
        "placement enum Block" => {
            let mut d = build(&["/Figure <</MCID 0>> BDC 50 600 100 100 re f EMC"], Some(vec![el("Document", vec![el("Sect", vec![mc("Figure", 0, 0).alt("Square")])])]), Some("en-US"));
            tools::fix_placement(&mut d);
            let f = *d.tree.order.iter().find(|i| d.tree.nodes[i].role() == "Figure").unwrap();
            let v = d.attr(f, "Layout", b"Placement").and_then(|o| name_of(&o)).unwrap_or_default();
            ("Fix Placement on a Figure in a Sect; read the Placement it wrote".into(), format!("/{v}"), v == "Block")
        }
        "fix placement targets" => {
            let c = "/Figure <</MCID 0>> BDC 50 600 100 100 re f EMC /Figure <</MCID 1>> BDC 50 400 100 100 re f EMC";
            let mut d = build(&[c], Some(vec![el("Document", vec![el("Sect", vec![mc("Figure", 0, 0).alt("A")]), el("P", vec![mc("Figure", 0, 1).alt("B")])])]), Some("en-US"));
            let msg = tools::fix_placement(&mut d);
            let figs: Vec<ObjectId> = d.tree.order.iter().filter(|i| d.tree.nodes[i].role() == "Figure").copied().collect();
            let v: Vec<String> = figs.iter().map(|f| d.attr(*f, "Layout", b"Placement").and_then(|o| name_of(&o)).unwrap_or_else(|| "none".into())).collect();
            ("Fix Placement with a Figure in a Sect (grouping) and one in a P (not grouping)".into(), format!("{msg} In Sect: {}, in P: {}", v[0], v[1]), v[0] == "Block" && v[1] == "none")
        }
        "remove all containers scope" => {
            let mut d = build(&["/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC /Artifact BMC 50 650 m 200 650 l S EMC"], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
            let tags = d.tree.nodes.len();
            tools::remove_all_containers(&mut d);
            let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
            let left = page_ops(&d).iter().filter(|o| matches!(o.operator.as_str(), "BDC" | "BMC" | "EMC")).count();
            ("Remove All Containers on a page with one tagged and one artifact container".into(), format!("containers left: {left}, tags before/after: {tags}/{}, text kept: {:?}", d.tree.nodes.len(), page_text(&d)), left == 0 && tags == d.tree.nodes.len() && page_text(&d) == vec!["Text"])
        }
        "remove artifacts keeps content" => {
            let mut d = build(&["/Artifact BMC BT /F1 12 Tf 50 700 Td (Header) Tj ET EMC"], Some(vec![el("Document", vec![])]), Some("en-US"));
            tools::remove_artifacts(&mut d);
            let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
            let it = d.content[0].items.iter().find(|i| i.text == "Header");
            ("Remove Artifacts on an artifact text".into(), format!("text {}, artifact: {}", if it.is_some() { "kept" } else { "gone" }, it.map(|i| i.in_artifact).unwrap_or(false)), it.map(|i| !i.in_artifact).unwrap_or(false))
        }
        "artifact non-tagged grouping" => {
            let c = "BT /F1 12 Tf 50 700 Td (One) Tj ET BT /F1 12 Tf 50 680 Td (Two) Tj ET /P <</MCID 0>> BDC BT /F1 12 Tf 50 660 Td (Tagged) Tj ET EMC BT /F1 12 Tf 50 640 Td (Three) Tj ET";
            let mut d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
            tools::artifact_untagged_content(&mut d);
            let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
            let n = page_ops(&d).iter().filter(|o| o.operator == "BMC" && o.operands.first() == Some(&name_obj("Artifact"))).count();
            ("two untagged texts, a tagged one, then one more untagged".into(), format!("{n} Artifact containers"), n == 2)
        }
        "insert spaces word-break characters" => {
            // two tagged lines, each a TJ with a gap of 1.5 spaces: after "well-" (a hyphen) no
            // space; after "good" a space; "known" also gets one before the next line
            let c = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td [(well-) -417 (known)] TJ ET EMC /P <</MCID 1>> BDC BT /F1 12 Tf 50 650 Td [(good) -417 (day)] TJ ET EMC";
            let mut d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0), mc("P", 0, 1)])]), Some("en-US"));
            let msg = crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default());
            let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
            let strings: Vec<String> = page_ops(&d)
                .iter()
                .filter(|o| o.operator == "TJ")
                .flat_map(|o| as_list(&d.doc, &o.operands[0]))
                .filter_map(|p| if let Object::String(b, _) = p { Some(String::from_utf8_lossy(&b).into_owned()) } else { None })
                .collect();
            ("tagged text: a gap after 'well-' (hyphen), after 'good', and a line break after 'known'".into(), format!("{msg} Strings: {strings:?}"), strings == vec!["well-", "known ", "good ", "day"])
        }
        "insert spaces scope" => {
            // the same two pieces, 1.5 spaces apart: tagged, untagged, and inside an artifact
            let mk = |pre: &str, post: &str| format!("{pre} BT /F1 12 Tf 50 700 Td (Good) Tj ET BT /F1 12 Tf 84.356 700 Td (Morning) Tj ET {post}");
            let run = |c: String, tagged: bool| {
                let tree = if tagged { Some(vec![el("Document", vec![mc("P", 0, 0)])]) } else { Some(vec![el("Document", vec![])]) };
                let mut d = build(&[&c], tree, Some("en-US"));
                crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default()).starts_with("1 spaces")
            };
            let (t, u, a) = (run(mk("/P <</MCID 0>> BDC", "EMC"), true), run(mk("", ""), false), run(mk("/Artifact BMC", "EMC"), false));
            ("two pieces 1.5 spaces apart: tagged, untagged, artifact".into(), format!("tagged: {}, untagged: {}, artifact: {}", if t { "space" } else { "none" }, if u { "space" } else { "none" }, if a { "space" } else { "none" }), t && !u && !a)
        }
        "insert spaces decision" => {
            // the base line rule: the second piece 7 pt lower (58 % of 12 pt) gets a space even
            // when it starts right after the first; 5 pt lower (42 %) and no gap: none
            let run = |dy: f64| {
                let c = format!("/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Good) Tj ET BT /F1 12 Tf 79.352 {} Td (Morning) Tj ET EMC", 700.0 - dy);
                let mut d = build(&[&c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
                crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default()).starts_with("1 spaces")
            };
            let (a, b) = (run(7.0), run(5.0));
            ("second piece without a gap, 7 pt and 5 pt below the first (12 pt text)".into(), format!("7 pt: {}, 5 pt: {}", if a { "space" } else { "none" }, if b { "space" } else { "none" }), a && !b)
        }
        "insert spaces option range" => {
            let l = crate::spaces::LIMITS;
            ("read the limits of the four Insert Spaces options".into(), format!("0-{}, 0-{}, 0-{}, 0-{}", l[0], l[1], l[2], l[3]), l == [100.0, 100.0, 100.0, 1000.0])
        }
        "insert spaces defaults" => {
            let o = crate::spaces::SpaceOptions::default();
            // one P per gap (in space widths), then a line break inside one P
            let sw = 3.336;
            let good = 29.352;
            let mut c = String::new();
            let mut kids = vec![];
            for (k, g) in [0.5f64, 0.8, 1.5, 5.0, 7.0].iter().enumerate() {
                let y = 760 - 30 * k as i32;
                c.push_str(&format!("/P <</MCID {k}>> BDC BT /F1 12 Tf 50 {y} Td (Good) Tj ET BT /F1 12 Tf {:.3} {y} Td (Morning) Tj ET EMC\n", 50.0 + good + g * sw));
                kids.push(mc("P", 0, k as i64));
            }
            let mut d = build(&[&c], Some(vec![el("Document", kids)]), Some("en-US"));
            crate::spaces::insert_spaces(&mut d, o);
            let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
            let by = strings_by_mcid(&d);
            let got: Vec<bool> = (0..5).map(|k| by.get(&k).and_then(|v| v.first()).map(|s| s == "Good ").unwrap_or(false)).collect();
            (
                format!("defaults {}/{}/{}/{} %, built-in font {}; gaps of 0.5, 0.8, 1.5, 5 and 7 spaces", o.missing_width, o.baseline, o.truncation, o.extent, if o.force_font { "on" } else { "off" }),
                format!("space added: {got:?}"),
                (o.missing_width, o.baseline, o.truncation, o.extent, o.force_font) == (25.0, 50.0, 70.0, 500.0, false) && got == vec![false, true, true, true, false],
            )
        }
        "insert spaces without a font space" => {
            // F3's width table has no space: the space is 25 % of the height (3 pt); the gap is 4.5 pt
            let c = "/P <</MCID 0>> BDC BT /F3 12 Tf 50 700 Td (Good) Tj ET BT /F3 12 Tf 83.3 700 Td (Morning) Tj ET EMC";
            let mut d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
            let msg = crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default());
            let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
            let t = strings_by_mcid(&d).get(&0).cloned().unwrap_or_default();
            ("tagged text in a font whose width table has no space, 1.5 of its missing-space widths apart".into(), format!("{msg} Strings: {t:?}"), t.first().map(|s| s == "Good ").unwrap_or(false) && msg.starts_with("1 spaces"))
        }
        "fix cid to gid target" => {
            // the page shows "ABC" in an embedded Type 2 CID font without a CIDToGIDMap
            let mut doc = build_with(&["BT /F4 24 Tf 50 700 Td <002400250026> Tj ET"], None, None, true);
            let font = |d: &PdfDoc| {
                d.doc.objects.iter().find_map(|(_, o)| match o {
                    Object::Dictionary(x) if x.get(b"Subtype").ok().and_then(name_of).as_deref() == Some("CIDFontType2") => Some(x.get(b"CIDToGIDMap").ok().and_then(name_of).unwrap_or_else(|| "none".into())),
                    _ => None,
                })
            };
            let before = font(&doc).unwrap_or_default();
            extra::fix_cid_to_gid(&mut doc);
            let after = font(&doc).unwrap_or_default();
            ("Fix CID to GID Mapping on a page using an embedded CIDFontType2 without CIDToGIDMap".into(), format!("before: {before}, after: {after}"), before == "none" && after == "Identity")
        }
        "toc links source elements" => {
            let p = "/TOCI <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Intro 2) Tj ET EMC /TOCI <</MCID 1>> BDC BT /F1 12 Tf 50 680 Td (Loose 3) Tj ET EMC";
            let d = build(&[p], Some(vec![el("Document", vec![el("TOC", vec![el("TOC", vec![mc("TOCI", 0, 0)])]), el("Div", vec![mc("TOCI", 0, 1)])])]), Some("en-US"));
            let (rows, _) = extra::toc_rows(&d);
            let texts: Vec<String> = rows.iter().map(|r| r.text.clone()).collect();
            ("a TOCI inside a TOC inside a TOC, and a TOCI in a Div".into(), format!("found: {texts:?}"), texts == vec!["Intro 2".to_string()])
        }
        _ => return Err("no such check".into()),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_behaviour_check_passes() {
        let failed: Vec<String> = super::CHECKS.iter().chain(super::FILE_CHECKS.iter()).filter_map(|name| match std::panic::catch_unwind(|| super::probe(name)) {
            Ok(Ok((_, _, true))) => None,
            Ok(Ok((how, seen, false))) => Some(format!("{name}: {how} -> {seen}")),
            Ok(Err(why)) => Some(format!("{name}: {why}")),
            Err(_) => Some(format!("{name}: the check failed")),
        }).collect();
        assert!(failed.is_empty(), "{failed:#?}");
    }
}
