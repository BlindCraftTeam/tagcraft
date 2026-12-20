//! Form fields (AcroForm widgets): what each one is, what it is called for screen readers (its
//! TU), the text that labels it on the page, and the tag that holds it; and naming and tagging
//! them, so a form can be made accessible from the Content list.

use crate::model::{InsertPos, Kid, PdfDoc};
use crate::util::*;
use lopdf::{Dictionary, Object, ObjectId};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Check,
    Radio,
    Combo,
    List,
    Button,
    Signature,
}

impl FieldKind {
    pub fn words(self) -> &'static str {
        match self {
            FieldKind::Text => "Text field",
            FieldKind::Check => "Check box",
            FieldKind::Radio => "Radio button",
            FieldKind::Combo => "Drop-down list",
            FieldKind::List => "List box",
            FieldKind::Button => "Button",
            FieldKind::Signature => "Signature field",
        }
    }
    /// Its label is on its right (check boxes and radio buttons) rather than its left or above.
    fn label_right(self) -> bool {
        matches!(self, FieldKind::Check | FieldKind::Radio)
    }
}

/// One widget of a form field, on a page.
#[derive(Clone, Debug)]
pub struct Field {
    /// The widget annotation.
    pub annot: ObjectId,
    /// The field dictionary that holds its name (the widget itself, or its parent when the
    /// field has several widgets, as a group of radio buttons does).
    pub field: ObjectId,
    pub page: usize,
    pub rect: [f64; 4],
    pub kind: FieldKind,
    /// The field's full name (its T and its parents'), as the form knows it: "f1_01[0]".
    pub name: String,
    /// What screen readers call it (TU).
    pub tu: Option<String>,
    /// A radio button's or check box's own choice (its "on" appearance), for one of several.
    pub choice: Option<String>,
    pub required: bool,
    pub read_only: bool,
    /// Checked (check boxes, radio buttons), or the value typed or chosen.
    pub checked: Option<bool>,
    pub value: Option<String>,
    /// The tag holding the widget, if any.
    pub owner: Option<ObjectId>,
    /// A name the form itself offers: from its XFA part (spoken text, tooltip or caption).
    pub offered: Option<String>,
    /// For a radio button: the question its group asks, as the page shows it (the text left
    /// of or above the group; the text beside each button is that button's answer).
    pub question: Option<String>,
}

const FF_READ_ONLY: i64 = 1;
const FF_REQUIRED: i64 = 2;
const FF_RADIO: i64 = 1 << 15;
const FF_PUSH: i64 = 1 << 16;
const FF_COMBO: i64 = 1 << 17;

/// A value looked up the field's parents when the field doesn't have it.
fn inherited<'a>(d: &'a PdfDoc, start: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut cur = Some(start);
    for _ in 0..32 {
        let dict = cur?;
        if let Ok(v) = dict.get(key) {
            return Some(deref(&d.doc, v));
        }
        cur = get_dict(&d.doc, dict, b"Parent");
    }
    None
}

fn full_name(d: &PdfDoc, field: &Dictionary) -> String {
    let mut parts = vec![];
    let mut cur = Some(field);
    for _ in 0..32 {
        let Some(dict) = cur else { break };
        if let Some(t) = get_text(&d.doc, dict, b"T") {
            parts.push(t);
        }
        cur = get_dict(&d.doc, dict, b"Parent");
    }
    parts.reverse();
    parts.join(".")
}

/// Every page's form field widgets, in the order the page lists them.
pub fn fields(d: &PdfDoc) -> Vec<Vec<Field>> {
    let doc = &d.doc;
    // which tag holds each annotation
    let mut owner: HashMap<ObjectId, ObjectId> = HashMap::new();
    for id in &d.tree.order {
        for k in &d.tree.nodes[id].kids {
            if let Kid::Objr { obj: Some(o), .. } = k {
                owner.insert(*o, *id);
            }
        }
    }
    let offered = xfa_names(d);
    let mut out = vec![];
    for (pi, p) in d.pages.iter().enumerate() {
        let mut list = vec![];
        let annots = doc.get_dictionary(*p).ok().and_then(|pd| pd.get(b"Annots").ok()).map(|a| as_list(doc, a)).unwrap_or_default();
        for a in annots {
            let Object::Reference(aid) = a else { continue };
            let Ok(ad) = doc.get_dictionary(aid) else { continue };
            if get_name(doc, ad, b"Subtype").as_deref() != Some("Widget") {
                continue;
            }
            // the field: the widget when it carries the field's entries, else its parent
            let (field_id, fd) = if ad.has(b"T") || ad.has(b"FT") || ref_of(ad, b"Parent").is_none() {
                (aid, ad)
            } else {
                let pid = ref_of(ad, b"Parent").unwrap();
                match doc.get_dictionary(pid) {
                    Ok(pd) => (pid, pd),
                    Err(_) => (aid, ad),
                }
            };
            let ft = inherited(d, fd, b"FT").and_then(name_of).unwrap_or_default();
            let ff = inherited(d, fd, b"Ff").and_then(|o| if let Object::Integer(i) = o { Some(*i) } else { None }).unwrap_or(0);
            let kind = match ft.as_str() {
                "Btn" if ff & FF_PUSH != 0 => FieldKind::Button,
                "Btn" if ff & FF_RADIO != 0 => FieldKind::Radio,
                "Btn" => FieldKind::Check,
                "Ch" if ff & FF_COMBO != 0 => FieldKind::Combo,
                "Ch" => FieldKind::List,
                "Sig" => FieldKind::Signature,
                _ => FieldKind::Text,
            };
            // a check box's or radio button's "on" appearance names its choice
            let choice = get_dict(doc, ad, b"AP").and_then(|ap| get_dict(doc, ap, b"N")).and_then(|n| n.iter().map(|(k, _)| String::from_utf8_lossy(k).to_string()).find(|k| k != "Off"));
            let state = get_name(doc, ad, b"AS");
            let v = inherited(d, fd, b"V");
            let checked = match kind {
                FieldKind::Check | FieldKind::Radio => Some(state.as_deref().is_some_and(|s| s != "Off")),
                _ => None,
            };
            let value = match (kind, v) {
                (FieldKind::Text | FieldKind::Combo | FieldKind::List, Some(o)) => text_of(o).or_else(|| name_of(o)).filter(|s| !s.is_empty()),
                _ => None,
            };
            let rect = ad.get(b"Rect").ok().and_then(|r| rect_of(doc, r)).unwrap_or([0.0; 4]);
            let name = full_name(d, fd);
            list.push(Field {
                annot: aid,
                field: field_id,
                page: pi,
                rect: [rect[0].min(rect[2]), rect[1].min(rect[3]), rect[0].max(rect[2]), rect[1].max(rect[3])],
                kind,
                tu: get_text(doc, fd, b"TU").filter(|t| !t.trim().is_empty()),
                choice: if field_id != aid || kind == FieldKind::Radio { choice } else { None },
                required: ff & FF_REQUIRED != 0,
                read_only: ff & FF_READ_ONLY != 0,
                checked,
                value,
                owner: owner.get(&aid).copied(),
                offered: offered.get(&strip_indices(&name)).cloned(),
                question: None,
                name,
            });
        }
        out.push(list);
    }
    out
}

/// A field's full name without its unnamed "#subform" parts, as XFA paths are made; every
/// part keeps its "[n]" (siblings of one name are told apart by it). A part with no "[n]" is
/// the first, [0].
fn strip_indices(name: &str) -> String {
    name.split('.').filter(|p| !p.starts_with('#')).map(|p| if p.contains('[') { p.to_string() } else { format!("{p}[0]") }).collect::<Vec<_>>().join(".")
}

/// Names the form's XFA part gives its fields (a hybrid form, as the IRS makes them): each
/// field's spoken text, else its tooltip, else its caption (the label printed with it), by the
/// field's path ("topmostSubform.Page1.f1_01").
pub fn xfa_names(d: &PdfDoc) -> HashMap<String, String> {
    let doc = &d.doc;
    let mut out = HashMap::new();
    let Some(cat) = doc.catalog().ok() else { return out };
    let Some(af) = get_dict(doc, cat, b"AcroForm") else { return out };
    let Ok(xfa) = af.get(b"XFA") else { return out };
    let streams: Vec<Object> = match deref(doc, xfa) {
        Object::Array(a) => {
            // name, stream, name, stream…: the template
            let mut v = vec![];
            for pair in a.chunks(2) {
                if pair.len() == 2 && text_of(deref(doc, &pair[0])).as_deref() == Some("template") {
                    v.push(pair[1].clone());
                }
            }
            v
        }
        o => vec![o.clone()],
    };
    for s in streams {
        if let Object::Stream(st) = deref(doc, &s) {
            let data = st.decompressed_content().unwrap_or_else(|_| st.content.clone());
            parse_template(&String::from_utf8_lossy(&data), &mut out);
        }
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let i = tag.find(&key)? + key.len();
    let j = tag[i..].find('"')? + i;
    Some(tag[i..j].to_string())
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(j) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let ent = &tail[1..j];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=j]),
        }
        rest = &tail[j + 1..];
    }
    out.push_str(rest);
    out
}

/// Walks an XFA template, collecting each field's (and radio group's) spoken text, tooltip
/// and caption, by its path of named subforms.
fn parse_template(xml: &str, out: &mut HashMap<String, String>) {
    // open elements: (tag name, its name with its index among same-named siblings for
    // subforms, fields and radio groups, how many children of each name it has had)
    let mut stack: Vec<(String, Option<String>, HashMap<String, usize>)> = vec![];
    // what is being read: where in the field (speak, toolTip, caption), and what was read
    let mut texts: Vec<(usize, HashMap<&'static str, String>)> = vec![];
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        let text = &rest[..i];
        if let Some((_, got)) = texts.last_mut() {
            let inside = stack.iter().rev().map(|(t, _, _)| t.as_str()).take_while(|t| *t != "field" && *t != "exclGroup").find(|t| matches!(*t, "speak" | "toolTip" | "caption"));
            if let Some(kind) = inside {
                let key: &'static str = match kind { "speak" => "speak", "toolTip" => "toolTip", _ => "caption" };
                got.entry(key).or_default().push_str(&unescape(text));
            }
        }
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map(|j| &rest[j + 3..]).unwrap_or("");
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = rest.find('>').map(|j| &rest[j + 1..]).unwrap_or("");
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(close) = tag.strip_prefix('/') {
            let close = close.trim();
            if let Some(pos) = stack.iter().rposition(|(t, _, _)| t == close) {
                if close == "field" || close == "exclGroup" {
                    if let Some((depth, got)) = texts.pop() {
                        if depth == pos {
                            let path: Vec<&str> = stack[..=pos].iter().filter_map(|(_, n, _)| n.as_deref()).collect();
                            let pick = ["speak", "toolTip", "caption"].iter().find_map(|k| got.get(k).map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty()));
                            if let Some(t) = pick {
                                out.insert(path.join("."), t);
                            }
                        }
                    }
                }
                stack.truncate(pos);
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_string();
        if self_closing {
            continue;
        }
        let named = matches!(name.as_str(), "subform" | "field" | "exclGroup").then(|| attr(tag, "name")).flatten().map(|n| {
            // its index among the named siblings so far ("c1_1[3]")
            let i = stack.iter_mut().rev().find(|(_, nm, _)| nm.is_some()).map(|(_, _, counts)| {
                let c = counts.entry(n.clone()).or_default();
                *c += 1;
                *c - 1
            }).unwrap_or(0);
            format!("{n}[{i}]")
        });
        if name == "field" || name == "exclGroup" {
            texts.push((stack.len(), HashMap::new()));
        }
        stack.push((name, named, HashMap::new()));
    }
}

/// The text that labels a field on its page: on its left on the same line, or just above it
/// (for check boxes and radio buttons, on its right first). `lines` are the page's text
/// entries: (box, text).
pub fn label_for(f: &Field, lines: &[([f64; 4], String)]) -> Option<String> {
    let r = f.rect;
    let h = (r[3] - r[1]).max(4.0);
    let same_line = |b: &[f64; 4]| {
        let overlap = r[3].min(b[3]) - r[1].max(b[1]);
        overlap > 0.4 * h.min(b[3] - b[1]).max(1.0)
    };
    let usable = |t: &str| t.chars().any(|c| c.is_alphanumeric());
    let left = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[2] <= r[0] + 2.0 && r[0] - b[2] < 220.0).min_by(|a, b| (r[0] - a.0[2]).total_cmp(&(r[0] - b.0[2])));
    let right = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[0] >= r[2] - 2.0 && b[0] - r[2] < 160.0).min_by(|a, b| (a.0[0] - r[2]).total_cmp(&(b.0[0] - r[2])));
    let above = || lines.iter().filter(|(b, t)| usable(t) && b[1] >= r[3] - 2.0 && b[1] - r[3] < 30.0 && b[0] < r[2] && b[2] > r[0]).min_by(|a, b| (a.0[1] - r[3]).total_cmp(&(b.0[1] - r[3])));
    let found = if f.kind.label_right() { right().or_else(left).or_else(above) } else { left().or_else(above).or_else(right) };
    found.map(|(_, t)| clean_label(t)).filter(|t| !t.is_empty())
}

/// A label as a field name: no fill-in line, no colon at the end.
pub fn clean_label(t: &str) -> String {
    let t = t.trim().trim_end_matches(|c: char| c == '_' || c == '.' || c == ':' || c.is_whitespace());
    let t = t.trim_end_matches(|c: char| c == ':' || c.is_whitespace());
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name to offer for a field: the form's own (XFA), else its label on the page. A radio
/// button's name is its group's, so for one it is the question the group asks.
pub fn offer(f: &Field, label: Option<&str>) -> Option<String> {
    let page = if f.kind == FieldKind::Radio { f.question.clone() } else { label.map(str::to_string) };
    f.offered.clone().or(page).filter(|s| !s.trim().is_empty())
}

/// The question a group of radio buttons asks, as the page shows it: the text on the left of
/// the group's first button, else just above the group. `boxes` are the group's buttons;
/// `answers` the texts beside them, which are left out.
pub fn question_for(boxes: &[[f64; 4]], answers: &[String], lines: &[([f64; 4], String)]) -> Option<String> {
    let first = boxes.iter().min_by(|a, b| b[3].total_cmp(&a[3]).then(a[0].total_cmp(&b[0])))?;
    let all = boxes.iter().fold(*first, |u, b| [u[0].min(b[0]), u[1].min(b[1]), u[2].max(b[2]), u[3].max(b[3])]);
    let candidates: Vec<([f64; 4], String)> = lines.iter().filter(|(_, t)| !answers.iter().any(|a| clean_label(t) == *a)).cloned().collect();
    let probe = |r: [f64; 4]| Field { annot: (0, 0), field: (0, 0), page: 0, rect: r, kind: FieldKind::Text, name: String::new(), tu: None, choice: None, required: false, read_only: false, checked: None, value: None, owner: None, offered: None, question: None };
    // on the left of the first button, else above the whole group
    let h = first[3] - first[1];
    let left = candidates.iter().filter(|(b, t)| t.chars().any(char::is_alphanumeric) && b[2] <= first[0] + 2.0 && first[0] - b[2] < 220.0 && (first[3].min(b[3]) - first[1].max(b[1])) > 0.4 * h.min(b[3] - b[1]).max(1.0)).min_by(|a, b| (first[0] - a.0[2]).total_cmp(&(first[0] - b.0[2]))).map(|(_, t)| clean_label(t));
    left.or_else(|| label_for(&probe([all[0], all[3] - 1.0, all[2], all[3]]), &candidates).filter(|_| true)).filter(|t| !t.is_empty())
}

/// A choice name that says nothing to a listener: "Choice1", "Option 2", "On", "0".
pub fn choice_is_blank(c: &str) -> bool {
    let low = c.to_lowercase();
    let stem = low.trim_end_matches(|ch: char| ch.is_ascii_digit() || ch == ' ' || ch == '_');
    stem.is_empty() || matches!(stem, "choice" | "option" | "opt" | "on" | "radio" | "button" | "btn" | "kid" | "value")
}

/// Renames a radio button's (or check box's) "on" choice, as a form designer does: in its
/// normal and pressed appearances, its current state, and the field's value when it is on.
pub fn rename_choice(d: &mut PdfDoc, annot: ObjectId, field: ObjectId, old: &str, new: &str) {
    let rename = |dict: &mut Dictionary| {
        if let Ok(v) = dict.remove(old.as_bytes()).ok_or(()) {
            dict.set(new, v);
        }
    };
    // the appearance dictionaries may be objects of their own
    let mut targets: Vec<ObjectId> = vec![];
    if let Ok(ad) = d.doc.get_dictionary(annot) {
        if let Some(ap) = get_dict(&d.doc, ad, b"AP") {
            for k in [b"N".as_slice(), b"D".as_slice()] {
                if let Some(Object::Reference(r)) = ap.get(k).ok() {
                    targets.push(*r);
                }
            }
        }
    }
    for t in targets {
        if let Ok(x) = d.doc.get_dictionary_mut(t) {
            rename(x);
        }
    }
    if let Ok(ad) = d.doc.get_dictionary_mut(annot) {
        if let Ok(Object::Dictionary(ap)) = ad.get_mut(b"AP") {
            for k in [b"N".as_slice(), b"D".as_slice()] {
                if let Ok(Object::Dictionary(x)) = ap.get_mut(k) {
                    rename(x);
                }
            }
        }
        if matches!(ad.get(b"AS"), Ok(Object::Name(n)) if n.as_slice() == old.as_bytes()) {
            ad.set("AS", name_obj(new));
        }
    }
    if let Ok(fd) = d.doc.get_dictionary_mut(field) {
        if matches!(fd.get(b"V"), Ok(Object::Name(n)) if n.as_slice() == old.as_bytes()) {
            fd.set("V", name_obj(new));
        }
    }
    d.dirty = true;
}

/// Gives a field its name for screen readers (TU), and marks it required or not.
pub fn name_field(d: &mut PdfDoc, field: ObjectId, name: &str, required: Option<bool>) {
    if let Ok(fd) = d.doc.get_dictionary_mut(field) {
        let name = name.trim();
        if name.is_empty() {
            fd.remove(b"TU");
        } else {
            fd.set("TU", text_obj(name));
        }
        if let Some(req) = required {
            let ff = match fd.get(b"Ff") {
                Ok(Object::Integer(i)) => *i,
                _ => 0,
            };
            let ff = if req { ff | FF_REQUIRED } else { ff & !FF_REQUIRED };
            if ff == 0 {
                fd.remove(b"Ff");
            } else {
                fd.set("Ff", Object::Integer(ff));
            }
        }
    }
    d.dirty = true;
}

/// Puts a widget in a Form tag of its own (with an object reference to it), placed at
/// target/pos, and sets the page's Tab order to follow the tags. A widget already in a Form
/// tag is left there. Returns the Form tag.
pub fn tag_field(d: &mut PdfDoc, annot: ObjectId, page: usize, target: Option<ObjectId>, pos: InsertPos) -> ObjectId {
    let owner = d.tree.order.iter().copied().find(|id| d.tree.nodes[id].kids.iter().any(|k| matches!(k, Kid::Objr { obj: Some(o), .. } if *o == annot)));
    if let Some(o) = owner {
        if d.tree.nodes[&o].role() == "Form" {
            return o;
        }
        // in another tag (a P, say): taken out of it, into a Form tag of its own
        let items: Vec<Object> = d.k_items(o).into_iter().filter(|k| !matches!(k, Object::Dictionary(x) if ref_of(x, b"Obj") == Some(annot))).collect();
        d.set_k(o, items);
    }
    let page_id = d.pages[page];
    let tgt = match target {
        Some(t) => Some(t),
        None => d.document_root(),
    };
    let p = if target.is_none() { InsertPos::Inside } else { pos };
    let form = d.insert_inner(tgt, p, "Form");
    let mut objr = Dictionary::new();
    objr.set("Type", name_obj("OBJR"));
    objr.set("Obj", Object::Reference(annot));
    objr.set("Pg", Object::Reference(page_id));
    d.set_k(form, vec![Object::Dictionary(objr)]);
    if let Ok(x) = d.doc.get_dictionary_mut(form) {
        x.set("Pg", Object::Reference(page_id));
    }
    if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
        pd.set("Tabs", name_obj("S"));
    }
    d.touched();
    d.rebuild_parent_tree();
    d.refresh_tree();
    form
}

/// How a field reads in the Content list: its kind, its name (or that it has none), its state,
/// whether it is required, and the text beside it when that isn't its name.
pub fn words(f: &Field, label: Option<&str>) -> String {
    let mut s = String::from(f.kind.words());
    match (&f.tu, f.kind) {
        (Some(tu), _) => s.push_str(&format!(": {tu}")),
        (None, FieldKind::Radio) => s.push_str(", its group has no name"),
        (None, _) => s.push_str(", no name"),
    }
    if let Some(c) = &f.choice {
        if f.kind == FieldKind::Radio || f.field != f.annot {
            s.push_str(&format!(" (choice \u{201c}{c}\u{201d})"));
        }
    }
    let mut state = vec![];
    match f.checked {
        Some(true) => state.push("checked".to_string()),
        Some(false) => state.push("not checked".to_string()),
        None => {}
    }
    if let Some(v) = &f.value {
        state.push(format!("value \u{201c}{v}\u{201d}"));
    }
    if f.required {
        state.push("required".into());
    }
    if f.read_only {
        state.push("read only".into());
    }
    if !state.is_empty() {
        s.push_str(&format!(", {}", state.join(", ")));
    }
    s.push('.');
    if let Some(l) = label {
        if f.tu.as_deref() != Some(l) {
            s.push_str(&format!(" Next to: \u{201c}{l}\u{201d}."));
        }
    }
    s
}
