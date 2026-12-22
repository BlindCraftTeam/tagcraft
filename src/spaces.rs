//! Insert Spaces: the tagged text of each page is taken piece by piece (every
//! string of a Tj, ', " or TJ) in content order, and between two pieces a space is added when
//!   * the second piece's base line is further than "acceptable base line displacement"
//!     (% of the text height) from the first one's: a new line, or
//!   * the gap is wider than "max. truncation" % of a space but narrower than a space plus
//!     "max. extent" % of a space,
//! unless the first piece already ends, or the second starts, with a space-like character.
//! The gap is measured with the space width of the font whose text space makes it smaller (both
//! when the sizes are equal: the second piece's); a font without a space glyph counts its space
//! as "missing space width" % of the text height. The space goes at the end of the first piece
//! and the spacing after it is adjusted, so no text moves. Untagged text and artifacts are left
//! as they are.

use crate::content::{font_info, page_resources, FontInfo};
use crate::extra::is_break;
use crate::model::PdfDoc;
use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, Stream};
use std::collections::HashMap;

/// The options, with their defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceOptions {
    /// Missing space width (% of height): the space of a font without one.
    pub missing_width: f64,
    /// Acceptable base line displacement (% of height).
    pub baseline: f64,
    /// Max. truncation of space (% of space width).
    pub truncation: f64,
    /// Max. extent of space (% of space width).
    pub extent: f64,
    /// Always write the space with TagCraft's own space font.
    pub force_font: bool,
}

/// Highest value of each option, in the dialog's order (missing width, base line, truncation,
/// extent).
pub const LIMITS: [f64; 4] = [100.0, 100.0, 100.0, 1000.0];

impl Default for SpaceOptions {
    fn default() -> Self {
        SpaceOptions { missing_width: 25.0, baseline: 50.0, truncation: 70.0, extent: 500.0, force_font: false }
    }
}

type M = [f64; 6];
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
fn mul(a: &M, b: &M) -> M {
    [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]]
}
fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
}

/// One string shown on the page.
struct Piece {
    op: usize,
    /// Index in the TJ array (0 for Tj, ', ").
    part: usize,
    start: (f64, f64),
    end: (f64, f64),
    /// Text height in points.
    height: f64,
    /// Space width in points.
    space: f64,
    /// Space glyph: its code bytes and width (thousandths of the font size), if the font has one.
    space_code: Option<(Vec<u8>, f64)>,
    text: String,
    tagged: bool,
    /// The innermost marked content's MCID.
    mcid: Option<i64>,
    font_name: Vec<u8>,
    font_size: f64,
}

fn std14_space(base: &str) -> f64 {
    if base.contains("courier") {
        600.0
    } else if base.contains("times") || base.contains("symbol") {
        250.0
    } else {
        278.0
    }
}

/// The font's space: its code and width, as Insert Spaces writes it.
fn space_of(f: &FontInfo) -> Option<(Vec<u8>, f64)> {
    let mut codes: Vec<u32> = f.to_unicode.iter().filter(|(_, u)| u.as_str() == " ").map(|(c, _)| *c).collect();
    codes.sort();
    let code = match codes.first() {
        Some(c) => *c,
        // a simple font gets byte 32 even when its width table has no space
        None if !f.two_byte => 32,
        None => return None,
    };
    let w = f.widths.get(&code).copied().unwrap_or(if f.two_byte { f.default_w } else { 0.0 });
    let bytes = if f.two_byte { vec![(code >> 8) as u8, code as u8] } else { vec![code as u8] };
    Some((bytes, w))
}

fn decode(f: &FontInfo, b: &[u8]) -> (Vec<u32>, String) {
    let codes: Vec<u32> = if f.two_byte { b.chunks(2).map(|c| if c.len() == 2 { (c[0] as u32) << 8 | c[1] as u32 } else { c[0] as u32 }).collect() } else { b.iter().map(|&x| x as u32).collect() };
    let text = codes
        .iter()
        .map(|c| {
            if let Some(u) = f.to_unicode.get(c) {
                u.clone()
            } else if let Some(ch) = f.enc.get(c) {
                ch.to_string()
            } else if !f.two_byte {
                crate::content::win_ansi(*c).to_string()
            } else {
                "\u{FFFD}".into()
            }
        })
        .collect();
    (codes, text)
}

fn pieces(d: &PdfDoc, ops: &[Operation], res: &Dictionary, opt: &SpaceOptions) -> Vec<Piece> {
    let doc = &d.doc;
    let fonts = get_dict(doc, res, b"Font").cloned().unwrap_or_default();
    let props = get_dict(doc, res, b"Properties").cloned().unwrap_or_default();
    let mut cache: HashMap<Vec<u8>, FontInfo> = HashMap::new();
    let mut out = vec![];
    let (mut ctm, mut stack): (M, Vec<M>) = (ID, vec![]);
    let (mut tm, mut tlm) = (ID, ID);
    let (mut tc, mut tw, mut th, mut tl, mut ts, mut fs) = (0.0, 0.0, 1.0, 0.0, 0.0, 0.0f64);
    let mut font = FontInfo { default_w: 500.0, ..Default::default() };
    let mut font_name: Vec<u8> = vec![];
    // marked content: (its MCID, is artifact)
    let mut marks: Vec<(Option<i64>, bool)> = vec![];
    let n = |o: &Object| num_of(o).unwrap_or(0.0);
    for (oi, op) in ops.iter().enumerate() {
        let a = &op.operands;
        match op.operator.as_str() {
            "q" => stack.push(ctm),
            "Q" => ctm = stack.pop().unwrap_or(ID),
            "cm" if a.len() == 6 => ctm = mul(&[n(&a[0]), n(&a[1]), n(&a[2]), n(&a[3]), n(&a[4]), n(&a[5])], &ctm),
            "BMC" => marks.push((None, a.first().and_then(name_of).as_deref() == Some("Artifact"))),
            "BDC" => {
                let art = a.first().and_then(name_of).as_deref() == Some("Artifact");
                let mcid = match a.get(1) {
                    Some(Object::Dictionary(p)) => get_int(doc, p, b"MCID"),
                    Some(Object::Name(nm)) => get_dict(doc, &props, nm).and_then(|p| get_int(doc, p, b"MCID")),
                    _ => None,
                };
                marks.push((mcid, art));
            }
            "EMC" => {
                marks.pop();
            }
            "BT" => {
                tm = ID;
                tlm = ID;
            }
            "Tf" if a.len() == 2 => {
                if let Some(nm) = name_of(&a[0]) {
                    font_name = nm.as_bytes().to_vec();
                    if !cache.contains_key(&font_name) {
                        let fi = match get_dict(doc, &fonts, nm.as_bytes()) {
                            Some(fd) => {
                                let mut fi = font_info(doc, fd);
                                if fi.widths.is_empty() && !fi.two_byte {
                                    let base = get_name(doc, fd, b"BaseFont").unwrap_or_default().to_lowercase();
                                    fi.widths.insert(32, std14_space(&base));
                                }
                                fi
                            }
                            None => FontInfo { default_w: 500.0, ..Default::default() },
                        };
                        cache.insert(font_name.clone(), fi);
                    }
                    font = cache[&font_name].clone();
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
                let tagged = marks.iter().any(|m| m.0.is_some()) && !marks.iter().any(|m| m.1);
                let mcid = marks.iter().rev().find_map(|m| m.0);
                let parts: Vec<(usize, Object)> = match op.operator.as_str() {
                    "TJ" => match a.first() {
                        Some(Object::Array(v)) => v.iter().cloned().enumerate().collect(),
                        _ => vec![],
                    },
                    _ => a.last().cloned().map(|o| (0, o)).into_iter().collect(),
                };
                let m = mul(&tm, &ctm);
                let height = (m[2] * m[2] + m[3] * m[3]).sqrt() * fs;
                let sc = space_of(&font);
                let space_w = match &sc {
                    Some((_, w)) if *w > 0.0 => w / 1000.0 * height,
                    _ => height * opt.missing_width / 100.0,
                };
                let mut x = 0.0;
                for (k, p) in parts {
                    match p {
                        Object::String(bytes, _) => {
                            let (codes, text) = decode(&font, &bytes);
                            let start = apply(&mul(&[1.0, 0.0, 0.0, 1.0, x, ts], &tm), 0.0, 0.0);
                            for c in &codes {
                                let w = font.widths.get(c).copied().unwrap_or(font.default_w);
                                x += ((w / 1000.0) * fs + tc + if !font.two_byte && *c == 32 { tw } else { 0.0 }) * th;
                            }
                            let end = apply(&mul(&[1.0, 0.0, 0.0, 1.0, x, ts], &tm), 0.0, 0.0);
                            out.push(Piece {
                                op: oi,
                                part: k,
                                start: apply(&ctm, start.0, start.1),
                                end: apply(&ctm, end.0, end.1),
                                height,
                                space: space_w,
                                space_code: sc.clone(),
                                text,
                                tagged,
                                mcid,
                                font_name: font_name.clone(),
                                font_size: fs,
                            });
                        }
                        o => x -= n(&o) / 1000.0 * fs * th,
                    }
                }
                tm = mul(&[1.0, 0.0, 0.0, 1.0, x, 0.0], &tm);
            }
            _ => {}
        }
    }
    out
}

/// The decision for two pieces of text.
fn needs_space(a: &Piece, b: &Piece, opt: &SpaceOptions) -> bool {
    let dy = b.start.1 - a.end.1;
    let limit = (a.height * opt.baseline / 100.0).max(b.height * opt.baseline / 100.0);
    if dy.abs() > limit {
        return true;
    }
    let gap = b.start.0 - a.end.0;
    // the gap in each font's own text space; the smaller one decides, with that font's space
    let (ga, gb) = (gap / a.height.max(1e-6), gap / b.height.max(1e-6));
    let sw = if ga < gb { a.space } else { b.space };
    if gap < sw {
        gap > sw * opt.truncation / 100.0
    } else {
        gap < sw + sw * opt.extent / 100.0
    }
}

const SPACE_FONT: &[u8] = b"TCSpace";

/// TagCraft's own space font: one invisible glyph, mapped to U+0020 (an empty glyph needs no
/// font program).
fn space_font(doc: &mut lopdf::Document) -> lopdf::ObjectId {
    let glyph = doc.add_object(Stream::new(Dictionary::new(), b"278 0 d0".to_vec()));
    let mut procs = Dictionary::new();
    procs.set("space", Object::Reference(glyph));
    let mut enc = Dictionary::new();
    enc.set("Type", name_obj("Encoding"));
    enc.set("Differences", Object::Array(vec![Object::Integer(32), name_obj("space")]));
    let tu = doc.add_object(Stream::new(Dictionary::new(), b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /TagCraft-Space def /CMapType 2 def 1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfchar <20> <0020> endbfchar endcmap CMapName currentdict /CMap defineresource pop end end".to_vec()));
    let mut f = Dictionary::new();
    f.set("Type", name_obj("Font"));
    f.set("Subtype", name_obj("Type3"));
    f.set("Name", name_obj("TCSpace"));
    f.set("FontBBox", Object::Array(vec![0.into(), 0.into(), 0.into(), 0.into()]));
    f.set("FontMatrix", Object::Array(vec![Object::Real(0.001), 0.into(), 0.into(), Object::Real(0.001), 0.into(), 0.into()]));
    f.set("CharProcs", Object::Dictionary(procs));
    f.set("Encoding", Object::Dictionary(enc));
    f.set("FirstChar", Object::Integer(32));
    f.set("LastChar", Object::Integer(32));
    f.set("Widths", Object::Array(vec![Object::Integer(278)]));
    f.set("Resources", Object::Dictionary(Dictionary::new()));
    f.set("ToUnicode", Object::Reference(tu));
    doc.add_object(Object::Dictionary(f))
}

/// Where one tag's text runs two words together: a line ends with no space before the next
/// line's first word, or two pieces marked apart sit a gap apart with no space between them
/// (Insert Spaces adds one). The count on each page that has any, as (page, count). PDF readers
/// read such words joined. (Words a gap apart in one marked piece, as LaTeX sets a line, are
/// read apart; so are words in two tags.)
pub fn missing_spaces(d: &PdfDoc) -> Vec<(usize, usize)> {
    let opt = SpaceOptions::default();
    let owners = crate::contentlist::owners(d);
    let mut out = vec![];
    for pi in 0..d.pages.len() {
        let page = d.pages[pi];
        // only pages with tagged text can have any
        if d.content.get(pi).is_none_or(|pc| !pc.items.iter().any(|it| it.mcid.is_some() && it.kind == crate::content::Kind::Text)) {
            continue;
        }
        let Ok(c) = Content::decode(&d.doc.get_page_content(page)) else { continue };
        let res = page_resources(&d.doc, page);
        let ps = pieces(d, &c.operations, &res, &opt);
        let tagged: Vec<&Piece> = ps.iter().filter(|p| p.tagged && !p.text.is_empty()).collect();
        let owner = |p: &Piece| p.mcid.and_then(|m| owners.get(&(pi, None, m)));
        let n = tagged.windows(2).filter(|w| {
            let (a, b) = (w[0], w[1]);
            if owner(a).is_none() || owner(a) != owner(b) {
                return false;
            }
            let new_line = (b.start.1 - a.end.1).abs() > (a.height * opt.baseline / 100.0).max(b.height * opt.baseline / 100.0);
            let ends = a.text.chars().last().map(is_break).unwrap_or(true);
            let starts = b.text.chars().next().map(is_break).unwrap_or(true);
            let apart = a.mcid != b.mcid && (b.start.0 - a.end.0) > a.space.max(b.space) * opt.truncation / 100.0;
            !ends && !starts && ((new_line && needs_space(a, b, &opt)) || (!new_line && apart))
        }).count();
        if n > 0 {
            out.push((pi, n));
        }
    }
    out
}

pub fn insert_spaces(d: &mut PdfDoc, opt: SpaceOptions) -> String {
    d.snapshot();
    let (mut added, mut no_space, mut pages) = (0usize, 0usize, 0usize);
    let mut space_font_id = None;
    for pi in 0..d.pages.len() {
        let page = d.pages[pi];
        let Ok(c) = Content::decode(&d.doc.get_page_content(page)) else { continue };
        let mut ops = c.operations;
        let res = page_resources(&d.doc, page);
        let ps = pieces(d, &ops, &res, &opt);
        let tagged: Vec<&Piece> = ps.iter().filter(|p| p.tagged && !p.text.is_empty()).collect();
        // what to do, applied from the end of the page backwards so operator positions stay valid
        enum Act {
            /// Add the font's own space to string `part` of operator `op`, taking its width back.
            Str(usize, usize, Vec<u8>, f64),
            /// Show TagCraft's space font right after operator `op`, then switch back to the font.
            Forced(usize, Vec<u8>, f64),
        }
        let mut acts: Vec<((usize, usize), Act)> = vec![];
        for w in tagged.windows(2) {
            let (a, b) = (w[0], w[1]);
            let ends = a.text.chars().last().map(is_break).unwrap_or(true);
            let starts = b.text.chars().next().map(is_break).unwrap_or(true);
            if ends || starts || !needs_space(a, b, &opt) {
                continue;
            }
            match (&a.space_code, opt.force_font) {
                (Some((bytes, w)), false) => acts.push(((a.op, a.part), Act::Str(a.op, a.part, bytes.clone(), *w))),
                _ => {
                    // the space font can only follow the operator's last string
                    let last = ps.iter().filter(|p| p.op == a.op).map(|p| p.part).max() == Some(a.part);
                    if last {
                        acts.push(((a.op, usize::MAX), Act::Forced(a.op, a.font_name.clone(), a.font_size)));
                    } else {
                        no_space += 1;
                    }
                }
            }
        }
        if acts.is_empty() {
            continue;
        }
        acts.sort_by(|x, y| y.0.cmp(&x.0));
        let mut uses_space_font = false;
        for (_, act) in acts {
            match act {
                Act::Str(oi, part, bytes, w) => {
                    let op = &mut ops[oi];
                    if op.operator == "TJ" {
                        if let Some(Object::Array(v)) = op.operands.first_mut() {
                            if let Some(Object::String(s, _)) = v.get_mut(part) {
                                s.extend_from_slice(&bytes);
                            }
                            // take the space's advance back, so what follows stays put
                            if w != 0.0 {
                                match v.get_mut(part + 1) {
                                    Some(o) if num_of(o).is_some() => *o = Object::Real((num_of(o).unwrap() + w) as f32),
                                    _ => v.insert(part + 1, Object::Real(w as f32)),
                                }
                            }
                        }
                    } else if let Some(Object::String(mut s, f)) = op.operands.last().cloned() {
                        // Tj, ', ": the string becomes a TJ ending with the space and its width
                        // taken back (' and " keep their move to the next line as T*, Tw, Tc)
                        s.extend_from_slice(&bytes);
                        let mut arr = vec![Object::String(s, f)];
                        if w != 0.0 {
                            arr.push(Object::Real(w as f32));
                        }
                        let (aw, ac) = (op.operands.first().cloned(), op.operands.get(1).cloned());
                        let kind = op.operator.clone();
                        *op = Operation::new("TJ", vec![Object::Array(arr)]);
                        if kind == "'" || kind == "\"" {
                            ops.insert(oi, Operation::new("T*", vec![]));
                            if kind == "\"" {
                                if let (Some(aw), Some(ac)) = (aw, ac) {
                                    ops.insert(oi, Operation::new("Tc", vec![ac]));
                                    ops.insert(oi, Operation::new("Tw", vec![aw]));
                                }
                            }
                        }
                    }
                }
                Act::Forced(oi, fname, fsz) => {
                    let r = |v: f64| Object::Real(v as f32);
                    let at = (oi + 1).min(ops.len());
                    let ins = [
                        Operation::new("Tf", vec![Object::Name(SPACE_FONT.to_vec()), r(fsz)]),
                        Operation::new("TJ", vec![Object::Array(vec![Object::string_literal(" "), Object::Integer(278)])]),
                        Operation::new("Tf", vec![Object::Name(fname), r(fsz)]),
                    ];
                    for (k, o) in ins.into_iter().enumerate() {
                        ops.insert(at + k, o);
                    }
                    uses_space_font = true;
                }
            }
            added += 1;
        }
        if uses_space_font {
            let fid = *space_font_id.get_or_insert_with(|| space_font(&mut d.doc));
            let mut res2 = res.clone();
            let mut fonts = get_dict(&d.doc, &res, b"Font").cloned().unwrap_or_default();
            fonts.set(SPACE_FONT.to_vec(), Object::Reference(fid));
            res2.set("Font", Object::Dictionary(fonts));
            if let Ok(pd) = d.doc.get_dictionary_mut(page) {
                pd.set("Resources", Object::Dictionary(res2));
            }
        }
        if let Ok(bytes) = (Content { operations: ops }).encode() {
            let mut s = Stream::new(Dictionary::new(), bytes);
            let _ = s.compress();
            let sid = d.doc.add_object(Object::Stream(s));
            if let Ok(pd) = d.doc.get_dictionary_mut(page) {
                pd.set("Contents", Object::Reference(sid));
            }
            d.content_changed = true;
            d.render_dirty = true;
            pages += 1;
        }
    }
    d.refresh_content();
    d.dirty = true;
    let mut msg = if added == 0 { "No missing spaces were found.".to_string() } else { format!("{added} spaces inserted on {pages} pages.") };
    if no_space > 0 {
        msg.push_str(&format!(" {no_space} gaps were left: their font doesn't provide a space character (use the built-in space font option)."));
    }
    msg
}
