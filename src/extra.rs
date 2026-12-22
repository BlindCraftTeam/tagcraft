//! The Font tools and the "Add Links to Table of Content" tool:
//! Fix CID to GID Mapping, Flatten FormXObjects, Insert Spaces, Edit Unicode Mapping and
//! linking TOCI entries to their headings. Written from the PDF and PDF/UA specifications.

use crate::content::{font_info, page_resources, win_ansi, FontInfo};
use crate::model::PdfDoc;
use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashSet};

/// Characters Insert Spaces treats as a word break already: spaces of every width, the soft hyphen and the hyphen-minus.
pub fn is_break(c: char) -> bool {
    matches!(c, '\u{20}' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200b}' | '\u{202f}' | '\u{3000}' | '\u{ad}' | '-')
}

fn page_ops(d: &PdfDoc, pi: usize) -> Option<Vec<Operation>> {
    let data = d.doc.get_page_content(d.pages[pi]);
    Content::decode(&data).ok().map(|c| c.operations)
}

fn write_page(d: &mut PdfDoc, pi: usize, ops: Vec<Operation>, resources: Option<Dictionary>) -> bool {
    let page = d.pages[pi];
    let Ok(bytes) = (Content { operations: ops }).encode() else { return false };
    let mut s = Stream::new(Dictionary::new(), bytes);
    let _ = s.compress();
    let sid = d.doc.add_object(Object::Stream(s));
    if let Ok(pd) = d.doc.get_dictionary_mut(page) {
        pd.set("Contents", Object::Reference(sid));
        if let Some(r) = resources {
            pd.set("Resources", Object::Dictionary(r));
        }
    }
    d.content_changed = true;
    d.render_dirty = true;
    true
}

fn string_codes(f: &FontInfo, bytes: &[u8]) -> Vec<u32> {
    if f.two_byte {
        bytes.chunks(2).map(|c| if c.len() == 2 { (c[0] as u32) << 8 | c[1] as u32 } else { c[0] as u32 }).collect()
    } else {
        bytes.iter().map(|&b| b as u32).collect()
    }
}

/// The Unicode text a code shows, as the checker and the page reader decode it.
fn code_text(f: &FontInfo, c: u32) -> Option<String> {
    if let Some(u) = f.to_unicode.get(&c) {
        return Some(u.clone());
    }
    if let Some(ch) = f.enc.get(&c) {
        return Some(ch.to_string());
    }
    if !f.two_byte {
        return Some(win_ansi(c).to_string());
    }
    None
}

fn decode(f: &FontInfo, bytes: &[u8]) -> String {
    string_codes(f, bytes).into_iter().map(|c| code_text(f, c).unwrap_or_else(|| "\u{FFFD}".into())).collect()
}

// ---------------------------------------------------------------------------------------------
// Fix CID to GID Mapping: walks every font, and for Type 2 CID fonts sets the mapping. PDF/UA-1 7.21.3.2: an embedded Type 2 CIDFont needs a CIDToGIDMap that is
// a stream or the name Identity.

fn cid_needs_map(doc: &lopdf::Document, cid: &Dictionary) -> bool {
    if get_name(doc, cid, b"Subtype").as_deref() != Some("CIDFontType2") {
        return false;
    }
    let embedded = get_dict(doc, cid, b"FontDescriptor").map(|fd| fd.has(b"FontFile2")).unwrap_or(false);
    let ok = match get(doc, cid, b"CIDToGIDMap") {
        Some(Object::Name(n)) => n == b"Identity",
        Some(Object::Stream(_)) => true,
        _ => false,
    };
    embedded && !ok
}

pub fn fix_cid_to_gid(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut by_ref: Vec<ObjectId> = vec![];
    let mut direct: Vec<ObjectId> = vec![];
    for (id, o) in &d.doc.objects {
        let Object::Dictionary(x) = o else { continue };
        if cid_needs_map(&d.doc, x) {
            by_ref.push(*id);
        }
        if get_name(&d.doc, x, b"Subtype").as_deref() == Some("Type0") {
            if let Ok(Object::Array(df)) = x.get(b"DescendantFonts") {
                if df.iter().any(|o| matches!(o, Object::Dictionary(c) if cid_needs_map(&d.doc, c))) {
                    direct.push(*id);
                }
            }
        }
    }
    let mut n = 0;
    for id in by_ref {
        if let Ok(x) = d.doc.get_dictionary_mut(id) {
            x.set("CIDToGIDMap", name_obj("Identity"));
            n += 1;
        }
    }
    for id in direct {
        let doc_snapshot = d.doc.clone();
        if let Ok(x) = d.doc.get_dictionary_mut(id) {
            if let Ok(Object::Array(df)) = x.get_mut(b"DescendantFonts") {
                for o in df.iter_mut() {
                    if let Object::Dictionary(c) = o {
                        if cid_needs_map(&doc_snapshot, c) {
                            c.set("CIDToGIDMap", name_obj("Identity"));
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    d.dirty = true;
    d.render_dirty = n > 0;
    if n == 0 {
        "Every embedded Type 2 CID font already has a valid CIDToGIDMap.".into()
    } else {
        format!("CIDToGIDMap set to Identity in {n} Type 2 CID font{}.", if n == 1 { "" } else { "s" })
    }
}

// ---------------------------------------------------------------------------------------------
// Flatten FormXObjects: the drawing of each form a page paints is
// put into the page's own content, with the form's matrix and clip, and its resources copied to
// the page under new names. Forms holding tagged content (MCIDs) or transparency groups are left
// as they are, so the tag tree and the look stay right.

fn form_has_mcid(doc: &lopdf::Document, ops: &[Operation], res: &Dictionary) -> bool {
    ops.iter().any(|op| {
        op.operator == "BDC"
            && match op.operands.get(1) {
                Some(Object::Dictionary(p)) => p.has(b"MCID"),
                Some(Object::Name(n)) => get_dict(doc, res, b"Properties").and_then(|pr| get_dict(doc, pr, n)).map(|p| p.has(b"MCID")).unwrap_or(false),
                _ => false,
            }
    })
}

struct Flatten<'a> {
    doc: &'a lopdf::Document,
    out_res: BTreeMap<Vec<u8>, Dictionary>,
    inlined: usize,
    kept: usize,
    serial: usize,
    /// The page's resource names, so new names never take one (a page flattened before has
    /// F1_ names already).
    taken: Vec<Vec<u8>>,
}

impl<'a> Flatten<'a> {
    fn new(doc: &'a lopdf::Document, res: &Dictionary) -> Self {
        let taken = res.iter().filter_map(|(_, v)| match deref(doc, v) {
            Object::Dictionary(k) => Some(k.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()),
            _ => None,
        }).flatten().collect();
        Flatten { doc, out_res: BTreeMap::new(), inlined: 0, kept: 0, serial: 0, taken }
    }

    /// The resources of `res` with everything the inlined forms use under their new names.
    fn resources(&mut self, res: &Dictionary) -> Dictionary {
        let mut new_res = res.clone();
        for (kind, entries) in std::mem::take(&mut self.out_res) {
            let mut k = get_dict(self.doc, res, &kind).cloned().unwrap_or_default();
            for (n, v) in entries.iter() {
                k.set(n.clone(), v.clone());
            }
            new_res.set(kind, Object::Dictionary(k));
        }
        new_res
    }

    fn add_res(&mut self, kind: &[u8], name: &[u8], obj: Object) {
        self.out_res.entry(kind.to_vec()).or_default().set(name.to_vec(), obj);
    }

    /// Rewrites `ops` (drawn with `res`) so their resource names carry `prefix`, inlining forms.
    fn expand(&mut self, ops: Vec<Operation>, res: &Dictionary, prefix: &str, depth: usize) -> Vec<Operation> {
        let doc = self.doc;
        let rename = |n: &[u8]| -> Vec<u8> { if prefix.is_empty() { n.to_vec() } else { [prefix.as_bytes(), n].concat() } };
        let mut out = Vec::with_capacity(ops.len());
        for mut op in ops {
            let kind: Option<(&[u8], usize)> = match op.operator.as_str() {
                "Tf" => Some((b"Font", 0)),
                "Do" => Some((b"XObject", 0)),
                "gs" => Some((b"ExtGState", 0)),
                "sh" => Some((b"Shading", 0)),
                "cs" | "CS" => Some((b"ColorSpace", 0)),
                "scn" | "SCN" => op.operands.len().checked_sub(1).map(|i| (b"Pattern".as_slice(), i)),
                "BDC" | "DP" => Some((b"Properties", 1)),
                _ => None,
            };
            let Some((kind, idx)) = kind else {
                out.push(op);
                continue;
            };
            let Some(Object::Name(name)) = op.operands.get(idx).cloned() else {
                out.push(op);
                continue;
            };
            if kind == b"ColorSpace" && matches!(name.as_slice(), b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern") {
                out.push(op);
                continue;
            }
            let entry = get_dict(doc, res, kind).and_then(|k| k.get(&name).ok()).cloned();
            // a form painted here: inline it when that is safe
            if kind == b"XObject" && depth < 6 {
                if let Some(Object::Stream(s)) = entry.as_ref().map(|e| deref(doc, e).clone()) {
                    if get_name(doc, &s.dict, b"Subtype").as_deref() == Some("Form") {
                        let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                        let form_ops = Content::decode(&data).map(|c| c.operations).ok();
                        let form_res = get_dict(doc, &s.dict, b"Resources").cloned();
                        let group = get_dict(doc, &s.dict, b"Group").is_some();
                        if let Some(form_ops) = form_ops {
                            let fres = form_res.clone().unwrap_or_else(|| res.clone());
                            if !group && !form_has_mcid(doc, &form_ops, &fres) {
                                let p = if form_res.is_some() {
                                    loop {
                                        self.serial += 1;
                                        let p = format!("{prefix}F{}_", self.serial);
                                        if !self.taken.iter().any(|n| n.starts_with(p.as_bytes())) {
                                            break p;
                                        }
                                    }
                                } else {
                                    prefix.to_string()
                                };
                                out.push(Operation::new("q", vec![]));
                                if let Some(Object::Array(m)) = get(doc, &s.dict, b"Matrix").cloned() {
                                    if m.len() == 6 {
                                        out.push(Operation::new("cm", m));
                                    }
                                }
                                if let Some(b) = get(doc, &s.dict, b"BBox").and_then(|b| rect_of(doc, b)) {
                                    let r = |v: f64| Object::Real(v as f32);
                                    out.push(Operation::new("re", vec![r(b[0]), r(b[1]), r(b[2] - b[0]), r(b[3] - b[1])]));
                                    out.push(Operation::new("W", vec![]));
                                    out.push(Operation::new("n", vec![]));
                                }
                                let inner = self.expand(form_ops, &fres, &p, depth + 1);
                                out.extend(inner);
                                out.push(Operation::new("Q", vec![]));
                                self.inlined += 1;
                                continue;
                            }
                            self.kept += 1;
                        }
                    }
                }
            }
            if let Some(e) = entry {
                let new = rename(&name);
                self.add_res(kind, &new, e);
                op.operands[idx] = Object::Name(new);
            }
            out.push(op);
        }
        out
    }
}

pub fn flatten_forms(d: &mut PdfDoc) -> String {
    d.snapshot();
    let (mut inlined, mut kept, mut pages) = (0, 0, 0);
    for pi in 0..d.pages.len() {
        let Some(ops) = page_ops(d, pi) else { continue };
        if !ops.iter().any(|o| o.operator == "Do") {
            continue;
        }
        let res = page_resources(&d.doc, d.pages[pi]);
        let mut f = Flatten::new(&d.doc, &res);
        let new_ops = f.expand(ops, &res, "", 0);
        kept += f.kept;
        if f.inlined == 0 {
            continue;
        }
        inlined += f.inlined;
        let new_res = f.resources(&res);
        if write_page(d, pi, new_ops, Some(new_res)) {
            pages += 1;
        }
    }
    d.refresh_content();
    d.dirty = true;
    let mut msg = if inlined == 0 { "No form XObjects could be flattened.".to_string() } else { format!("{inlined} form XObjects flattened on {pages} pages.") };
    if kept > 0 {
        msg.push_str(&format!(" {kept} were kept because they hold tagged content or a transparency group."));
    }
    msg
}

/// Flattens the forms painted by these Do operators of a page (indices into its content), for
/// tagging part of what a form draws. Returns how many were inlined; the caller reads the page
/// content again.
pub(crate) fn flatten_at(d: &mut PdfDoc, pi: usize, at: &HashSet<usize>) -> usize {
    let Some(ops) = page_ops(d, pi) else { return 0 };
    let res = page_resources(&d.doc, d.pages[pi]);
    let mut f = Flatten::new(&d.doc, &res);
    let mut out = Vec::with_capacity(ops.len());
    for (k, op) in ops.into_iter().enumerate() {
        if at.contains(&k) && op.operator == "Do" {
            out.extend(f.expand(vec![op], &res, "", 0));
        } else {
            out.push(op);
        }
    }
    let n = f.inlined;
    if n > 0 {
        let new_res = f.resources(&res);
        write_page(d, pi, out, Some(new_res));
    }
    n
}

// ---------------------------------------------------------------------------------------------
// Insert Spaces lives in spaces.rs.

/// The font resource name in force at each operator (following q/Q).
fn fonts_per_op(ops: &[Operation]) -> Vec<Option<Vec<u8>>> {
    let mut cur: Option<Vec<u8>> = None;
    let mut stack = vec![];
    ops.iter()
        .map(|op| {
            match op.operator.as_str() {
                "q" => stack.push(cur.clone()),
                "Q" => cur = stack.pop().unwrap_or(None),
                "Tf" => {
                    if let Some(Object::Name(n)) = op.operands.first() {
                        cur = Some(n.clone());
                    }
                }
                _ => {}
            }
            cur.clone()
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Edit Unicode Mapping (dialog RlCjjeSpJpQiTBWQTpe): every font the pages use, the character
// codes they show with the Unicode text each one maps to, and the font's ToUnicode CMap
// rewritten with the corrections.

#[derive(Clone)]
pub struct FontCodes {
    pub id: ObjectId,
    pub name: String,
    pub two_byte: bool,
    /// code, current Unicode text (None: no mapping), an example of where it's used
    pub codes: Vec<(u32, Option<String>, String)>,
}

impl FontCodes {
    pub fn unmapped(&self) -> usize {
        self.codes.iter().filter(|c| c.1.as_deref().map(|t| t.is_empty() || t.contains('\u{FFFD}')).unwrap_or(true)).count()
    }
}

pub fn fonts_and_codes(d: &PdfDoc) -> Vec<FontCodes> {
    let mut out: BTreeMap<ObjectId, (FontCodes, FontInfo)> = BTreeMap::new();
    for pi in 0..d.pages.len() {
        let Some(ops) = page_ops(d, pi) else { continue };
        let res = page_resources(&d.doc, d.pages[pi]);
        let Some(fonts) = get_dict(&d.doc, &res, b"Font").cloned() else { continue };
        let names = fonts_per_op(&ops);
        for (oi, op) in ops.iter().enumerate() {
            if !matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"") {
                continue;
            }
            let Some(n) = &names[oi] else { continue };
            let Ok(Object::Reference(fid)) = fonts.get(n) else { continue };
            let Ok(fd) = d.doc.get_dictionary(*fid) else { continue };
            let entry = out.entry(*fid).or_insert_with(|| {
                let fi = font_info(&d.doc, fd);
                let name = get_name(&d.doc, fd, b"BaseFont").unwrap_or_else(|| String::from_utf8_lossy(n).into_owned());
                (FontCodes { id: *fid, name, two_byte: fi.two_byte, codes: vec![] }, fi)
            });
            let strings: Vec<&Vec<u8>> = match op.operator.as_str() {
                "TJ" => match op.operands.first() {
                    Some(Object::Array(p)) => p.iter().filter_map(|o| if let Object::String(b, _) = o { Some(b) } else { None }).collect(),
                    _ => vec![],
                },
                _ => op.operands.last().and_then(|o| if let Object::String(b, _) = o { Some(b) } else { None }).into_iter().collect(),
            };
            let sample: String = short(&strings.iter().map(|b| decode(&entry.1, b)).collect::<String>(), 40);
            for b in strings {
                for c in string_codes(&entry.1, b) {
                    if !entry.0.codes.iter().any(|x| x.0 == c) && entry.0.codes.len() < 4000 {
                        let cur = code_text(&entry.1, c);
                        entry.0.codes.push((c, cur, format!("page {}: {}", pi + 1, sample)));
                    }
                }
            }
        }
    }
    out.into_values()
        .map(|(mut f, _)| {
            f.codes.sort_by_key(|c| c.0);
            f
        })
        .collect()
}

fn utf16_hex(s: &str) -> String {
    s.encode_utf16().map(|u| format!("{u:04X}")).collect()
}

/// Writes the font's ToUnicode CMap: its existing mappings with `edits` applied (code -> text;
/// an empty text removes a mapping).
pub fn set_unicode(d: &mut PdfDoc, font: ObjectId, edits: &[(u32, String)]) -> String {
    let Ok(fd) = d.doc.get_dictionary(font) else { return "That font is no longer in the document.".into() };
    let fi = font_info(&d.doc, fd);
    let mut map: BTreeMap<u32, String> = fi.to_unicode.iter().map(|(k, v)| (*k, v.clone())).collect();
    if map.is_empty() && !fi.two_byte {
        // keep what the font's encoding already showed, so the new CMap doesn't lose it
        for c in 0..=255u32 {
            if let Some(t) = code_text(&fi, c) {
                if fi.widths.is_empty() || fi.widths.contains_key(&c) {
                    map.insert(c, t);
                }
            }
        }
    }
    for (c, t) in edits {
        if t.is_empty() {
            map.remove(c);
        } else {
            map.insert(*c, t.clone());
        }
    }
    d.snapshot();
    let w = if fi.two_byte { 4 } else { 2 };
    let mut s = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n");
    s.push_str(&if fi.two_byte { "<0000> <FFFF>\n".to_string() } else { "<00> <FF>\n".to_string() });
    s.push_str("endcodespacerange\n");
    let entries: Vec<(&u32, &String)> = map.iter().collect();
    for chunk in entries.chunks(100) {
        s.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (c, t) in chunk {
            s.push_str(&format!("<{:0w$X}> <{}>\n", c, utf16_hex(t), w = w));
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let mut st = Stream::new(Dictionary::new(), s.into_bytes());
    let _ = st.compress();
    let sid = d.doc.add_object(Object::Stream(st));
    if let Ok(fd) = d.doc.get_dictionary_mut(font) {
        fd.set("ToUnicode", Object::Reference(sid));
    }
    d.refresh_content();
    d.dirty = true;
    format!("Unicode mapping saved: {} codes changed, {} mapped in total.", edits.len(), map.len())
}

// ---------------------------------------------------------------------------------------------
// Add Links to Table of Content: every TOCI inside TOC elements is paired with its target
// heading. Each TOCI gets a Link
// element as its immediate child holding its content and a link annotation that jumps to the
// heading: what the checker's "Table of contents" rules ask for.

fn norm(s: &str) -> String {
    let t: String = s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let mut words: Vec<&str> = t.split_whitespace().collect();
    // drop a trailing page number
    while words.last().map(|w| w.chars().all(|c| c.is_ascii_digit())).unwrap_or(false) && words.len() > 1 {
        words.pop();
    }
    words.join(" ")
}

pub struct TocRow {
    pub toci: ObjectId,
    pub text: String,
    pub target: Option<ObjectId>,
    pub linked: bool,
}

/// Every TOCI with its best-matching heading, and the headings to choose from.
pub fn toc_rows(d: &PdfDoc) -> (Vec<TocRow>, Vec<(ObjectId, String)>) {
    let heads: Vec<(ObjectId, String)> = d
        .tree
        .order
        .iter()
        .filter(|id| {
            let r = d.tree.nodes[*id].role();
            r == "H" || (r.len() == 2 && r.starts_with('H') && r.as_bytes()[1].is_ascii_digit())
        })
        .map(|id| (*id, format!("{} {}", d.tree.nodes[id].role(), short(d.full_text(*id).trim(), 60))))
        .collect();
    let mut used: Vec<ObjectId> = vec![];
    let mut rows = vec![];
    for id in &d.tree.order {
        let n = &d.tree.nodes[id];
        // only TOCI entries inside a TOC (TOCs inside TOCs included)
        let mut in_toc = false;
        let mut cur = n.parent;
        while let Some(p) = cur {
            let pn = &d.tree.nodes[&p];
            if pn.role() == "TOC" {
                in_toc = true;
                break;
            }
            cur = pn.parent;
        }
        if n.role() != "TOCI" || !in_toc {
            continue;
        }
        let text = d.full_text(*id).trim().to_string();
        let linked = n.elem_kids().any(|k| d.tree.nodes.get(&k).map(|c| c.role() == "Link").unwrap_or(false));
        let t = norm(&text);
        let pick = |exact: bool| {
            heads.iter().map(|h| h.0).find(|h| {
                let ht = norm(&d.full_text(*h));
                !used.contains(h) && !ht.is_empty() && if exact { ht == t } else { t.contains(&ht) || ht.contains(&t) }
            })
        };
        let target = if t.is_empty() { None } else { pick(true).or_else(|| pick(false)) };
        if let Some(h) = target {
            used.push(h);
        }
        rows.push(TocRow { toci: *id, text, target, linked });
    }
    (rows, heads)
}

pub fn link_toc(d: &mut PdfDoc, pairs: &[(ObjectId, ObjectId)]) -> String {
    d.snapshot();
    let mut made = 0;
    let mut skipped = 0;
    for (toci, head) in pairs {
        let (Some(tp), Some(hp)) = (d.first_page_of(*toci), d.first_page_of(*head)) else {
            skipped += 1;
            continue;
        };
        let Some(rect) = d.element_boxes(*toci).get(&tp).copied() else {
            skipped += 1;
            continue;
        };
        let htop = d.element_boxes(*head).get(&hp).map(|b| b[3]);
        let (tpage, hpage) = (d.pages[tp], d.pages[hp]);
        let r = |v: f64| Object::Real(v as f32);
        let mut a = Dictionary::new();
        a.set("Type", name_obj("Annot"));
        a.set("Subtype", name_obj("Link"));
        a.set("Rect", Object::Array(vec![r(rect[0]), r(rect[1]), r(rect[2]), r(rect[3])]));
        a.set("Border", Object::Array(vec![Object::Integer(0), Object::Integer(0), Object::Integer(0)]));
        a.set("Dest", Object::Array(vec![Object::Reference(hpage), name_obj("XYZ"), Object::Null, htop.map(|y| r(y + 4.0)).unwrap_or(Object::Null), Object::Null]));
        a.set("Contents", text_obj(&format!("Go to {}", short(d.full_text(*head).trim(), 80))));
        a.set("P", Object::Reference(tpage));
        let aid = d.doc.add_object(Object::Dictionary(a));
        // add it to the page's annotations (an array on the page or one it refers to)
        let annots = d.doc.get_dictionary(tpage).ok().and_then(|p| p.get(b"Annots").ok().cloned());
        match annots {
            Some(Object::Reference(arr)) => {
                if let Ok(Object::Array(v)) = d.doc.get_object_mut(arr) {
                    v.push(Object::Reference(aid));
                }
            }
            Some(Object::Array(mut v)) => {
                v.push(Object::Reference(aid));
                if let Ok(p) = d.doc.get_dictionary_mut(tpage) {
                    p.set("Annots", Object::Array(v));
                }
            }
            _ => {
                if let Ok(p) = d.doc.get_dictionary_mut(tpage) {
                    p.set("Annots", Object::Array(vec![Object::Reference(aid)]));
                }
            }
        }
        // TOCI > Link > (what the TOCI held, then the link annotation)
        let pg = d.doc.get_dictionary(*toci).ok().and_then(|x| ref_of(x, b"Pg"));
        let kids: Vec<Object> = d.k_items(*toci).into_iter().map(|o| d.explicit(o, pg)).collect();
        let link = d.new_elem("Link", *toci);
        for k in &kids {
            if let Object::Reference(c) = k {
                if let Ok(x) = d.doc.get_dictionary_mut(*c) {
                    if x.has(b"S") {
                        x.set("P", Object::Reference(link));
                    }
                }
            }
        }
        let mut objr = Dictionary::new();
        objr.set("Type", name_obj("OBJR"));
        objr.set("Obj", Object::Reference(aid));
        objr.set("Pg", Object::Reference(tpage));
        let mut lk = kids;
        lk.push(Object::Dictionary(objr));
        d.set_k(link, lk);
        if let Ok(x) = d.doc.get_dictionary_mut(link) {
            x.set("Pg", Object::Reference(tpage));
        }
        d.set_k(*toci, vec![Object::Reference(link)]);
        made += 1;
    }
    d.touched();
    d.rebuild_parent_tree();
    d.refresh_tree();
    let mut msg = format!("{made} table of contents entries linked to their headings.");
    if skipped > 0 {
        msg.push_str(&format!(" {skipped} were skipped: their entry or heading has no content on a page."));
    }
    msg
}

#[cfg(test)]
#[path = "extra_tests.rs"]
mod tests;
