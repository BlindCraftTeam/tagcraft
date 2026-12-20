//! `tagcraft --dump file.pdf`: what matters for comparing tool results, as text: the tag tree
//! with attributes, each page's marked content and text strings in content order (form
//! XObjects included), annotations, and the font settings the Font tools change.

use crate::model::{Kid, PdfDoc};
use crate::util::*;
use lopdf::content::Content;
use lopdf::{Dictionary, Object, ObjectId};

fn attrs(d: &PdfDoc, id: ObjectId) -> String {
    let mut out = vec![];
    for (owner, key) in [("Layout", "Placement"), ("Layout", "BBox"), ("Table", "Scope")] {
        if let Some(v) = d.attr(id, owner, key.as_bytes()) {
            out.push(format!("{key}={}", name_of(&v).unwrap_or_else(|| format!("{v:?}"))));
        }
    }
    let n = &d.tree.nodes[&id];
    for (k, v) in [("Alt", &n.alt), ("ActualText", &n.actual), ("Lang", &n.lang), ("ID", &n.idstr)] {
        if let Some(v) = v {
            out.push(format!("{k}={v:?}"));
        }
    }
    out.join(" ")
}

fn tree(d: &PdfDoc, s: &mut String) {
    s.push_str("== tags\n");
    for id in &d.tree.order {
        let n = &d.tree.nodes[id];
        let kids: Vec<String> = n
            .kids
            .iter()
            .filter_map(|k| match k {
                Kid::Mcr { mcid, .. } => Some(format!("mcid {mcid}")),
                Kid::Objr { obj, .. } => Some(format!("annotation {:?}", obj.map(|o| o.0))),
                _ => None,
            })
            .collect();
        s.push_str(&format!("{}{} {} {}\n", "  ".repeat(n.depth), n.s, attrs(d, *id), kids.join(", ")));
    }
}

fn walk(d: &PdfDoc, data: &[u8], res: &Dictionary, depth: usize, s: &mut String, fonts: &mut Vec<Dictionary>) {
    let Ok(c) = Content::decode(data) else { return };
    let ind = "  ".repeat(depth + 1);
    for op in &c.operations {
        match op.operator.as_str() {
            "BMC" | "BDC" => {
                let tag = op.operands.first().and_then(name_of).unwrap_or_default();
                let mcid = match op.operands.get(1) {
                    Some(Object::Dictionary(p)) => p.get(b"MCID").ok().and_then(num_of),
                    _ => None,
                };
                s.push_str(&format!("{ind}{} {tag}{}\n", op.operator, mcid.map(|m| format!(" mcid {m}")).unwrap_or_default()));
            }
            "EMC" => s.push_str(&format!("{ind}EMC\n")),
            "Tf" => {
                if let Some(Object::Dictionary(fd)) = op.operands.first().and_then(name_of).and_then(|n| get_dict(&d.doc, res, b"Font").and_then(|f| f.get(n.as_bytes()).ok())).map(|v| deref(&d.doc, v)) {
                    if !fonts.contains(fd) {
                        fonts.push(fd.clone());
                    }
                }
            }
            "Tj" | "'" | "\"" | "TJ" => {
                let parts: Vec<String> = match op.operator.as_str() {
                    "TJ" => match op.operands.first() {
                        Some(Object::Array(a)) => a.iter().map(|p| match p {
                            Object::String(b, _) => format!("({})", String::from_utf8_lossy(b)),
                            o => num_of(o).map(|v| format!("{v}")).unwrap_or_default(),
                        }).collect(),
                        _ => vec![],
                    },
                    _ => op.operands.last().map(|o| match o {
                        Object::String(b, _) => format!("({})", String::from_utf8_lossy(b)),
                        _ => String::new(),
                    }).into_iter().collect(),
                };
                s.push_str(&format!("{ind}{} {}\n", op.operator, parts.join(" ")));
            }
            "Do" => {
                let name = op.operands.first().and_then(name_of).unwrap_or_default();
                s.push_str(&format!("{ind}Do {name}\n"));
                if depth < 4 {
                    if let Some(Object::Stream(st)) = get_dict(&d.doc, res, b"XObject").and_then(|x| x.get(name.as_bytes()).ok()).map(|v| deref(&d.doc, v)) {
                        if get_name(&d.doc, &st.dict, b"Subtype").as_deref() == Some("Form") {
                            let fres = get_dict(&d.doc, &st.dict, b"Resources").cloned().unwrap_or_else(|| res.clone());
                            let data = st.decompressed_content().unwrap_or_else(|_| st.content.clone());
                            walk(d, &data, &fres, depth + 1, s, fonts);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// A link's destination as text: from its GoTo action's D or its Dest, a named one followed
/// through Names > Dests, the page given by number.
fn link_dest(d: &PdfDoc, ad: &Dictionary) -> Option<String> {
    let raw = match get_dict(&d.doc, ad, b"A") {
        Some(a) if get_name(&d.doc, a, b"S").as_deref() == Some("GoTo") => get(&d.doc, a, b"D").cloned(),
        _ => get(&d.doc, ad, b"Dest").cloned(),
    }?;
    let (label, arr) = match deref(&d.doc, &raw) {
        Object::Array(a) => (String::new(), a.clone()),
        o => {
            let name = match o {
                Object::Name(n) => String::from_utf8_lossy(n).into_owned(),
                o => text_of(o).unwrap_or_default(),
            };
            let v = crate::tools::named_dests(d).into_iter().find(|(k, _)| *k == name).map(|x| x.1);
            let arr = match v {
                Some(Object::Array(a)) => a,
                Some(Object::Dictionary(x)) => get(&d.doc, &x, b"D").map(|o| as_list(&d.doc, o)).unwrap_or_default(),
                _ => vec![],
            };
            (format!("named {name:?} "), arr)
        }
    };
    let parts: Vec<String> = arr
        .iter()
        .map(|o| match o {
            Object::Reference(r) => d.page_index.get(r).map(|i| format!("page {}", i + 1)).unwrap_or_else(|| format!("{} {} R", r.0, r.1)),
            Object::Name(n) => format!("/{}", String::from_utf8_lossy(n)),
            Object::Integer(i) => i.to_string(),
            Object::Real(f) => format!("{}", (*f as f64 * 1000.0).round() / 1000.0),
            Object::Null => "null".into(),
            o => format!("{o:?}"),
        })
        .collect();
    Some(format!("{label}[{}]", parts.join(" ")))
}

pub fn text(d: &PdfDoc) -> String {
    let mut s = String::new();
    let mut fonts: Vec<Dictionary> = vec![];
    tree(d, &mut s);
    for (pi, p) in d.pages.iter().enumerate() {
        s.push_str(&format!("== page {}\n", pi + 1));
        let res = crate::content::page_resources(&d.doc, *p);
        walk(d, &d.doc.get_page_content(*p), &res, 0, &mut s, &mut fonts);
        if let Ok(pd) = d.doc.get_dictionary(*p) {
            if let Some(t) = get_name(&d.doc, pd, b"Tabs") {
                s.push_str(&format!("  Tabs {t}\n"));
            }
            for a in pd.get(b"Annots").map(|a| as_list(&d.doc, a)).unwrap_or_default() {
                if let Object::Dictionary(ad) = deref(&d.doc, &a) {
                    let dest = get(&d.doc, ad, b"Dest").map(|o| as_list(&d.doc, o)).unwrap_or_default();
                    let page = dest.first().and_then(|o| if let Object::Reference(r) = o { d.page_index.get(r).map(|i| i + 1) } else { None });
                    s.push_str(&format!(
                        "  annotation {} contents={:?} to page {:?} structparent {:?}\n",
                        get_name(&d.doc, ad, b"Subtype").unwrap_or_default(),
                        get_text(&d.doc, ad, b"Contents"),
                        page,
                        get_int(&d.doc, ad, b"StructParent")
                    ));
                    if let Some(t) = link_dest(d, ad) {
                        s.push_str(&format!("    destination {t}\n"));
                    }
                    if get_name(&d.doc, ad, b"Subtype").as_deref() == Some("Widget") {
                        let parent = get_dict(&d.doc, ad, b"Parent");
                        s.push_str(&format!(
                            "    field T={:?} TU={:?} FT={:?} parent T={:?} TU={:?}\n",
                            get_text(&d.doc, ad, b"T"),
                            get_text(&d.doc, ad, b"TU"),
                            get_name(&d.doc, ad, b"FT").or_else(|| parent.and_then(|p| get_name(&d.doc, p, b"FT"))),
                            parent.and_then(|p| get_text(&d.doc, p, b"T")),
                            parent.and_then(|p| get_text(&d.doc, p, b"TU")),
                        ));
                    }
                }
            }
        }
    }
    // the exact strings of each marked-content sequence (page 1): what Insert Spaces changes
    s.push_str("== strings by mcid\n");
    for (m, v) in strings_by_mcid(d) {
        s.push_str(&format!("  mcid {m}: {:?}\n", v.concat()));
    }
    // the fonts the text uses (with the CID font below a Type 0 font)
    s.push_str("== fonts used\n");
    for x in &fonts {
        let mut list = vec![x.clone()];
        if let Some(df) = get(&d.doc, x, b"DescendantFonts") {
            for c in as_list(&d.doc, df) {
                if let Object::Dictionary(cd) = deref(&d.doc, &c) {
                    list.push(cd.clone());
                }
            }
        }
        for f in list {
            let sub = get_name(&d.doc, &f, b"Subtype").unwrap_or_default();
            let map = f.get(b"CIDToGIDMap").ok().map(|v| name_of(v).unwrap_or_else(|| "stream".into()));
            s.push_str(&format!("  {sub} {} CIDToGIDMap={map:?} ToUnicode={}\n", get_name(&d.doc, &f, b"BaseFont").unwrap_or_default(), f.has(b"ToUnicode")));
        }
    }
    s
}

/// The strings written in each marked-content sequence of page 1, by MCID (exact bytes: no spaces
/// added for display).
pub(crate) fn strings_by_mcid(d: &PdfDoc) -> std::collections::BTreeMap<i64, Vec<String>> {
    let mut out: std::collections::BTreeMap<i64, Vec<String>> = Default::default();
    let mut stack: Vec<Option<i64>> = vec![];
    for op in Content::decode(&d.doc.get_page_content(d.pages[0])).map(|c| c.operations).unwrap_or_default() {
        match op.operator.as_str() {
            "BDC" => stack.push(match op.operands.get(1) {
                Some(Object::Dictionary(p)) => p.get(b"MCID").ok().and_then(num_of).map(|v| v as i64),
                _ => None,
            }),
            "BMC" => stack.push(None),
            "EMC" => {
                stack.pop();
            }
            "Tj" | "'" | "\"" | "TJ" => {
                if let Some(Some(m)) = stack.last() {
                    let parts: Vec<Object> = if op.operator == "TJ" { op.operands.first().map(|a| as_list(&d.doc, a)).unwrap_or_default() } else { op.operands.last().cloned().into_iter().collect() };
                    for p in parts {
                        if let Object::String(b, _) = p {
                            out.entry(*m).or_default().push(String::from_utf8_lossy(&b).into_owned());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}
