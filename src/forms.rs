//! Form fields (AcroForm widgets): what each one is, what it is called for screen readers (its
//! TU), the text that labels it on the page, and the tag that holds it; and naming and tagging
//! them, so a form can be made accessible from the Content list.

use crate::model::{InsertPos, Kid, PdfDoc};
use crate::util::*;
use lopdf::{dictionary, Dictionary, Object, ObjectId};
use std::collections::{HashMap, HashSet};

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
pub fn label_for(f: &Field, lines: &[([f64; 4], String)], taken: &[[f64; 4]]) -> Option<String> {
    label_line(f, lines, taken).map(|(_, t)| clean_label(t)).filter(|t| !t.is_empty())
}

/// The text entry that labels a field, as `label_for` picks it. `taken` are the texts that
/// label a check box or radio button: one of those further than 30 points to the left of a
/// field to write in is the button's alone ("Yes ( ) No ( )" before the next question's line).
pub fn label_line<'a>(f: &Field, lines: &'a [([f64; 4], String)], taken: &[[f64; 4]]) -> Option<&'a ([f64; 4], String)> {
    let r = f.rect;
    let h = (r[3] - r[1]).max(4.0);
    let same_line = |b: &[f64; 4]| {
        let overlap = r[3].min(b[3]) - r[1].max(b[1]);
        overlap > 0.4 * h.min(b[3] - b[1]).max(1.0)
    };
    let usable = |t: &str| t.chars().any(|c| c.is_alphanumeric());
    let between = |b: &[f64; 4]| !f.kind.label_right() && r[0] - b[2] > 30.0 && taken.contains(b);
    let left = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[2] <= r[0] + 2.0 && r[0] - b[2] < 220.0 && !between(b)).min_by(|a, b| (r[0] - a.0[2]).total_cmp(&(r[0] - b.0[2])));
    let right = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[0] >= r[2] - 2.0 && b[0] - r[2] < 160.0).min_by(|a, b| (a.0[0] - r[2]).total_cmp(&(b.0[0] - r[2])));
    let above = || lines.iter().filter(|(b, t)| usable(t) && b[1] >= r[3] - 2.0 && b[1] - r[3] < 30.0 && b[0] < r[2] && b[2] > r[0]).min_by(|a, b| (a.0[1] - r[3]).total_cmp(&(b.0[1] - r[3])));
    // a tall block of text on the left (a paragraph beside the field) gives way to words just above
    let tall = |l: &&([f64; 4], String)| l.0[3] - l.0[1] > 2.5 * h;
    // words on the left that are not level with the field ("Step 1:" a little higher, beside a row of boxes)
    // give way to a caption that sits right on the field, from its left edge on
    let level = |l: &&([f64; 4], String)| ((l.0[1] + l.0[3]) / 2.0 - (r[1] + r[3]) / 2.0).abs() <= 0.35 * h.max(l.0[3] - l.0[1]);
    let caption = || above().filter(|a| a.0[1] - r[3] < 0.6 * h && a.0[0] >= r[0] - 2.0);
    // a box to tick that stands in its own words ("1 [ ] Rollover": the number before it, the word after)
    let around = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[0] < r[0] && b[2] > r[2] && b[3] - b[1] < 2.5 * h && r[0] - b[0] < 30.0).min_by(|a, b| (r[0] - a.0[0]).total_cmp(&(r[0] - b.0[0])));
    let found = if f.kind.label_right() { around().or_else(right).or_else(left).or_else(above) } else { left().filter(|l| !tall(l) && (level(l) || caption().is_none())).or_else(above).or_else(left).or_else(right) };
    // else the text whose lines the field stands in (a box at the end of its paragraph), else
    // the nearest text on the left of its line however far (the last box of a row of boxes)
    let within = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[0] < r[0] && b[2] > r[0] + 2.0).min_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let far = || lines.iter().filter(|(b, t)| usable(t) && same_line(b) && b[2] <= r[0] + 2.0).min_by(|a, b| (r[0] - a.0[2]).total_cmp(&(r[0] - b.0[2])));
    found.or_else(within).or_else(far)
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
    // (not the answers, and not a bare number or letter before the question: "1.", "a.", "(2)")
    let candidates: Vec<([f64; 4], String)> = lines.iter().filter(|(_, t)| !answers.iter().any(|a| clean_label(t) == *a) && t.chars().filter(|c| c.is_alphabetic()).count() >= 3).cloned().collect();
    let probe = |r: [f64; 4]| Field { annot: (0, 0), field: (0, 0), page: 0, rect: r, kind: FieldKind::Text, name: String::new(), tu: None, choice: None, required: false, read_only: false, checked: None, value: None, owner: None, offered: None, question: None };
    // on the left of the first button, else above the whole group
    let h = first[3] - first[1];
    let left = candidates.iter().filter(|(b, t)| t.chars().any(char::is_alphanumeric) && b[2] <= first[0] + 2.0 && first[0] - b[2] < 220.0 && (first[3].min(b[3]) - first[1].max(b[1])) > 0.4 * h.min(b[3] - b[1]).max(1.0)).min_by(|a, b| (first[0] - a.0[2]).total_cmp(&(first[0] - b.0[2]))).map(|(_, t)| clean_label(t));
    left.or_else(|| label_for(&probe([all[0], all[3] - 1.0, all[2], all[3]]), &candidates, &[]).filter(|_| true)).filter(|t| !t.is_empty())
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
    d.lay_out(form);
    form
}

/// How a field reads in the Content list: its kind, its name (or that it has none), its state,
/// whether it is required, and the text beside it when that isn't its name.
pub fn words(f: &Field, label: Option<&str>) -> String {
    let mut s = String::from(f.kind.words());
    match (&f.tu, f.kind) {
        // a name set over several lines reads as one line
        (Some(tu), _) => s.push_str(&format!(": {}", tu.split_whitespace().collect::<Vec<_>>().join(" "))),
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

// ---- blanks: forms that only look like forms ----------------------------------------------

/// What a blank on the page is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlankKind {
    /// A line to write on: a text field.
    Line,
    /// A box to tick: a check box.
    Box,
}

/// A place on a page that looks like a form field but isn't one: a run of underscores, a
/// drawn line with a label beside it, a box character (☐) or a small drawn square.
#[derive(Clone, Debug)]
pub struct Blank {
    pub page: usize,
    pub kind: BlankKind,
    /// Where a field for it goes.
    pub rect: [f64; 4],
    /// How it is drawn: "underscores", "a drawn line", "a box character", "a drawn box".
    pub how: &'static str,
    /// The page items that draw it.
    pub items: Vec<usize>,
    /// Those items draw the blank and nothing else (so they can become artifacts).
    pub only_blank: bool,
    /// Its label when the same text draws both ("Name: ______").
    pub own_label: Option<String>,
}

const BOX_CHARS: [char; 6] = ['☐', '□', '❑', '◻', '▢', '⬜'];

/// The start of the annotation name (NM) of a field TagCraft made from a blank.
const MADE: &str = "tagcraft-blank-";

/// The x range of characters `a..b` of an item's text, by their share of its width.
fn char_span(it: &crate::content::Item, a: usize, b: usize) -> (f64, f64) {
    let n = it.text.chars().count().max(1) as f64;
    let w = it.bbox[2] - it.bbox[0];
    (it.bbox[0] + w * a as f64 / n, it.bbox[0] + w * b as f64 / n)
}

/// The blanks on a page. A page with form fields that came with the form isn't looked at: its
/// lines and boxes are what those fields sit on. (Fields TagCraft made from blanks don't count:
/// the page's other blanks are still waiting.)
pub fn blanks(d: &PdfDoc, page: usize, fields: &[Field]) -> Vec<Blank> {
    use crate::content::Kind;
    let Some(pc) = d.content.get(page) else { return vec![] };
    let made = |f: &Field| d.doc.get_dictionary(f.annot).ok().and_then(|a| get_text(&d.doc, a, b"NM")).is_some_and(|n| n.starts_with(MADE));
    if fields.iter().any(|f| !made(f)) {
        return vec![];
    }
    let mut out: Vec<Blank> = vec![];
    let texts: Vec<&crate::content::Item> = pc.items.iter().filter(|it| it.kind == Kind::Text && it.text.chars().any(char::is_alphanumeric)).collect();
    let words = |t: &crate::content::Item| t.text.chars().any(char::is_alphabetic);
    // small squares, to tell a chart's touching cells from a form's separate boxes
    let squares: Vec<[f64; 4]> = pc.items.iter().filter(|it| it.kind == Kind::Path).map(|it| it.bbox).filter(|b| (4.0..=24.0).contains(&(b[2] - b[0])) && (4.0..=24.0).contains(&(b[3] - b[1]))).collect();
    // links (their underlines aren't lines to write on)
    let links: Vec<[f64; 4]> = d.doc.get_dictionary(d.pages[page]).ok().and_then(|pd| pd.get(b"Annots").ok()).map(|a| as_list(&d.doc, a)).unwrap_or_default().iter()
        .filter_map(|a| if let Object::Reference(r) = a { d.doc.get_dictionary(*r).ok() } else { None })
        .filter(|ad| get_name(&d.doc, ad, b"Subtype").as_deref() == Some("Link"))
        .filter_map(|ad| ad.get(b"Rect").ok().and_then(|r| rect_of(&d.doc, r)))
        .collect();
    // a chart's lines and boxes aren't places to write
    let drawn: HashSet<usize> = crate::contentlist::drawings(pc, &crate::contentlist::page_box(d, page)).into_iter().flatten().collect();
    for (i, it) in pc.items.iter().enumerate() {
        if drawn.contains(&i) {
            continue;
        }
        match it.kind {
            Kind::Text => {
                let chars: Vec<char> = it.text.chars().collect();
                let h = (it.bbox[3] - it.bbox[1]).max(8.0);
                // runs of three or more underscores
                let mut k = 0;
                while k < chars.len() {
                    if chars[k] == '_' {
                        let start = k;
                        while k < chars.len() && chars[k] == '_' {
                            k += 1;
                        }
                        if k - start >= 3 {
                            let (x0, x1) = char_span(it, start, k);
                            let only = it.text.trim().chars().all(|c| c == '_');
                            let before: String = chars[..start].iter().collect::<String>().rsplit("__").next().unwrap_or("").to_string();
                            let own = Some(clean_label(&before)).filter(|t| t.chars().any(char::is_alphanumeric));
                            out.push(Blank { page, kind: BlankKind::Line, rect: [x0, it.bbox[1], x1, it.bbox[1] + h.max(14.0)], how: "underscores", items: vec![i], only_blank: only, own_label: own });
                        }
                    } else {
                        k += 1;
                    }
                }
                // box characters
                for (k, c) in chars.iter().enumerate() {
                    if BOX_CHARS.contains(c) {
                        let (x0, x1) = char_span(it, k, k + 1);
                        let side = (x1 - x0).max(h * 0.7);
                        let cy = (it.bbox[1] + it.bbox[3]) / 2.0;
                        let only = it.text.trim().chars().count() == 1;
                        let after: String = chars[k + 1..].iter().collect();
                        let own = Some(clean_label(after.split(BOX_CHARS).next().unwrap_or(""))).filter(|t| t.chars().any(char::is_alphanumeric));
                        out.push(Blank { page, kind: BlankKind::Box, rect: [x0, cy - side / 2.0, x0 + side, cy + side / 2.0], how: "a box character", items: vec![i], only_blank: only, own_label: own });
                    }
                }
            }
            Kind::Path => {
                let b = it.bbox;
                let (w, h) = (b[2] - b[0], b[3] - b[1]);
                if h < 2.5 && w >= 36.0 {
                    // a line to write on: its label ends just before it, at its height, and
                    // the space above it is empty (a table's rule has its cells' text above)
                    let labelled = texts.iter().any(|t| words(t) && t.bbox[2] <= b[0] + 2.0 && b[0] - t.bbox[2] < 24.0 && (t.bbox[1] - b[1]).abs() < 6.0);
                    let room = !texts.iter().any(|t| t.bbox[0] < b[2] && t.bbox[2] > b[0] && t.bbox[1] >= b[1] - 1.0 && t.bbox[1] - b[3] < 12.0);
                    let link = links.iter().any(|l| b[0] >= l[0] - 3.0 && b[2] <= l[2] + 3.0 && b[1] >= l[1] - 4.0 && b[3] <= l[3] + 4.0);
                    if labelled && room && !link {
                        out.push(Blank { page, kind: BlankKind::Line, rect: [b[0], b[3], b[2], b[3] + 14.0], how: "a drawn line", items: vec![i], only_blank: true, own_label: None });
                    }
                } else if (6.0..=20.0).contains(&w) && (6.0..=20.0).contains(&h) && (w - h).abs() <= 0.35 * w.max(h) {
                    // a small empty square: a box to tick
                    let empty = !texts.iter().any(|t| {
                        let (x, y) = ((t.bbox[0] + t.bbox[2]) / 2.0, (t.bbox[1] + t.bbox[3]) / 2.0);
                        x > b[0] && x < b[2] && y > b[1] && y < b[3]
                    });
                    // with a label close on its right, or (in a form laid out as a table) a row
                    // label on its left and a column heading above it
                    let same = |t: &[f64; 4]| b[3].min(t[3]) - b[1].max(t[1]) > 0.4 * h.min(t[3] - t[1]).max(1.0);
                    let right = texts.iter().any(|t| words(t) && same(&t.bbox) && t.bbox[0] >= b[2] - 2.0 && t.bbox[0] - b[2] < 30.0);
                    let row = texts.iter().any(|t| words(t) && same(&t.bbox) && t.bbox[2] <= b[0] && t.text.split_whitespace().count() <= 8);
                    // a chart's cells touch their neighbours; a form's boxes stand apart
                    let touching = squares.iter().any(|o| o != &b && o[0] <= b[2] + 3.0 && o[2] >= b[0] - 3.0 && o[1] <= b[3] + 3.0 && o[3] >= b[1] - 3.0);
                    let cx = (b[0] + b[2]) / 2.0;
                    let col = texts.iter().any(|t| t.bbox[1] >= b[3] && t.bbox[1] - b[3] < 120.0 && t.bbox[0] - 4.0 <= cx && t.bbox[2] + 4.0 >= cx && t.text.split_whitespace().count() <= 4);
                    if empty && !touching && (right || (row && col)) {
                        out.push(Blank { page, kind: BlankKind::Box, rect: b, how: "a drawn box", items: vec![i], only_blank: true, own_label: None });
                    }
                }
            }
            _ => {}
        }
    }
    // a box drawn twice (fill and outline) or a line under underscores: one blank
    let mut kept: Vec<Blank> = vec![];
    for b in out {
        let c = ((b.rect[0] + b.rect[2]) / 2.0, (b.rect[1] + b.rect[3]) / 2.0);
        let inside = |r: &[f64; 4]| c.0 > r[0] && c.0 < r[2] && c.1 > r[1] - 4.0 && c.1 < r[3] + 4.0;
        if fields.iter().any(|f| inside(&f.rect)) {
            continue;
        }
        match kept.iter_mut().find(|k| k.kind == b.kind && inside(&k.rect)) {
            Some(k) => k.items.extend(b.items),
            None => kept.push(b),
        }
    }
    kept
}

/// What labels a blank: as for a field (left or above for a line, right for a box). A box
/// with no text close on its right, in a form laid out as a table, is named by its row (the
/// text on its left) and its column (the heading above it): "Owns a car: Yes".
pub fn blank_label(b: &Blank, lines: &[([f64; 4], String)]) -> Option<String> {
    if b.own_label.is_some() {
        return b.own_label.clone();
    }
    let probe = Field { annot: (0, 0), field: (0, 0), page: b.page, rect: b.rect, kind: if b.kind == BlankKind::Box { FieldKind::Check } else { FieldKind::Text }, name: String::new(), tu: None, choice: None, required: false, read_only: false, checked: None, value: None, owner: None, offered: None, question: None };
    if b.kind == BlankKind::Line {
        return label_for(&probe, lines, &[]);
    }
    let r = b.rect;
    let h = (r[3] - r[1]).max(4.0);
    let same_line = |x: &[f64; 4]| r[3].min(x[3]) - r[1].max(x[1]) > 0.4 * h.min(x[3] - x[1]).max(1.0);
    let usable = |t: &str| t.chars().any(char::is_alphanumeric);
    let close_right = lines.iter().filter(|(x, t)| usable(t) && same_line(x) && x[0] >= r[2] - 2.0 && x[0] - r[2] < 30.0).min_by(|a, c| a.0[0].total_cmp(&c.0[0]));
    if let Some((_, t)) = close_right {
        return Some(clean_label(t)).filter(|t| !t.is_empty());
    }
    let row = lines.iter().filter(|(x, t)| usable(t) && same_line(x) && x[2] <= r[0] + 2.0 && r[0] - x[2] < 300.0).min_by(|a, c| (r[0] - a.0[2]).total_cmp(&(r[0] - c.0[2]))).map(|(_, t)| clean_label(t));
    let cx = (r[0] + r[2]) / 2.0;
    let col = lines.iter().filter(|(x, t)| usable(t) && x[1] >= r[3] && x[1] - r[3] < 250.0 && x[0] - 4.0 <= cx && x[2] + 4.0 >= cx).min_by(|a, c| a.0[1].total_cmp(&c.0[1])).map(|(_, t)| clean_label(t));
    match (row, col) {
        (Some(r), Some(c)) => Some(format!("{r}: {c}")),
        (r, c) => r.or(c).or_else(|| label_for(&probe, lines, &[])),
    }
}

/// How a blank reads in the Content list.
pub fn blank_words(b: &Blank, label: Option<&str>) -> String {
    let what = match b.kind {
        BlankKind::Line => "Blank to fill in",
        BlankKind::Box => "Box to tick",
    };
    let next = label.map(|l| format!(", next to \u{201c}{l}\u{201d}")).unwrap_or_default();
    let make = match b.kind {
        BlankKind::Line => "M makes it a text field",
        BlankKind::Box => "M makes it a check box",
    };
    format!("{what} ({}){next}. Not a form field. {make}.", b.how)
}

/// A field name for T (the form's own name, not what is read): the label's letters and
/// digits, made unique among the form's fields.
pub(crate) fn field_t(d: &PdfDoc, label: &str) -> String {
    let base: String = label.split_whitespace().take(4).collect::<Vec<_>>().join("_").chars().filter(|c| c.is_alphanumeric() || *c == '_').collect();
    let base = if base.is_empty() { "field".to_string() } else { base };
    let taken: std::collections::HashSet<String> = fields(d).into_iter().flatten().map(|f| f.name).collect();
    if !taken.contains(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}_{n}")).find(|n| !taken.contains(n)).unwrap()
}

/// The form (AcroForm) of the document, made when there is none, with the fonts its fields
/// use: Helvetica for text, ZapfDingbats for check marks.
pub(crate) fn acroform(d: &mut PdfDoc) -> ObjectId {
    let root = d.doc.trailer.get(b"Root").ok().and_then(|r| r.as_reference().ok());
    if let Some(root) = root {
        if let Ok(cat) = d.doc.get_dictionary(root) {
            if let Some(af) = ref_of(cat, b"AcroForm") {
                return af;
            }
        }
    }
    let helv = d.doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let zadb = d.doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ZapfDingbats" });
    let af = d.doc.add_object(dictionary! {
        "Fields" => Vec::<Object>::new(),
        "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv, "ZaDb" => zadb } },
    });
    if let Some(root) = root {
        if let Ok(cat) = d.doc.get_dictionary_mut(root) {
            cat.set("AcroForm", Object::Reference(af));
        }
    }
    af
}

/// An appearance stream of a field's size.
fn appearance(d: &mut PdfDoc, w: f64, h: f64, ops: &str, zadb: bool) -> ObjectId {
    let mut dict = dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![Object::Integer(0), Object::Integer(0), Object::Real(w as f32), Object::Real(h as f32)] };
    if zadb {
        let font = d.doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "ZapfDingbats" });
        dict.set("Resources", dictionary! { "Font" => dictionary! { "ZaDb" => font } });
    }
    d.doc.add_object(lopdf::Stream::new(dict, ops.as_bytes().to_vec()))
}

/// Makes a real form field where a blank is: a text field over a line to write on, a check
/// box over a box to tick, named `name` (what screen readers say), in a Form tag at
/// target/pos (the page's Tab order then follows the tags). The blank's own drawing becomes an
/// artifact when it draws nothing else. Returns the widget. The caller makes it one undo step.
pub fn make_field(d: &mut PdfDoc, b: &Blank, name: &str, target: Option<ObjectId>, pos: InsertPos) -> ObjectId {
    let page_id = d.pages[b.page];
    let af = acroform(d);
    let t = field_t(d, name);
    let r = b.rect;
    let (w, h) = (r[2] - r[0], r[3] - r[1]);
    let rect: Vec<Object> = r.iter().map(|v| Object::Real(*v as f32)).collect();
    let mut widget = dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "F" => 4, "P" => page_id, "Rect" => rect,
        "T" => Object::string_literal(t.as_str()), "TU" => text_obj(name.trim()),
        "NM" => Object::string_literal(format!("{MADE}{t}")),
    };
    match b.kind {
        BlankKind::Line => {
            let ap = appearance(d, w, h, "/Tx BMC EMC", false);
            widget.set("FT", "Tx");
            widget.set("DA", Object::string_literal("/Helv 0 Tf 0 g"));
            widget.set("AP", dictionary! { "N" => ap });
        }
        BlankKind::Box => {
            // a check mark (ZapfDingbats "4") when on, nothing when off
            let size = (h * 0.8).max(4.0);
            let on = appearance(d, w, h, &format!("q 0 g BT /ZaDb {size:.1} Tf {:.1} {:.1} Td (4) Tj ET Q", (w - size * 0.75) / 2.0, (h - size * 0.7) / 2.0), true);
            let off = appearance(d, w, h, "", false);
            widget.set("FT", "Btn");
            widget.set("DA", Object::string_literal("/ZaDb 0 Tf 0 g"));
            widget.set("MK", dictionary! { "CA" => Object::string_literal("4") });
            widget.set("AP", dictionary! { "N" => dictionary! { "Yes" => on, "Off" => off } });
            widget.set("AS", "Off");
            widget.set("V", "Off");
        }
    }
    let wid = d.doc.add_object(widget);
    // on the page, and in the form
    if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
        let mut annots = match pd.get(b"Annots") {
            Ok(Object::Array(a)) => a.clone(),
            _ => vec![],
        };
        annots.push(Object::Reference(wid));
        pd.set("Annots", annots);
    }
    if let Ok(x) = d.doc.get_dictionary_mut(af) {
        let mut list = match x.get(b"Fields") {
            Ok(Object::Array(a)) => a.clone(),
            _ => vec![],
        };
        list.push(Object::Reference(wid));
        x.set("Fields", list);
    }
    // the blank's drawing (underscores, the line, the box) is decoration now
    if b.only_blank {
        let _ = d.tag_items_inner(b.page, &b.items, "", true, None, InsertPos::Inside);
    }
    tag_field(d, wid, b.page, target, pos);
    d.refresh_content();
    wid
}

/// Tags a blank as a field of a printed form (a Form tag with PrintField attributes: its role,
/// text field or check box, and its name), for a form meant to be filled in on paper. The
/// blank's drawing (and, when the same text draws it, its label) goes in the tag.
pub fn print_field(d: &mut PdfDoc, b: &Blank, name: &str, target: Option<ObjectId>, pos: InsertPos) -> Result<ObjectId, String> {
    let (id, _) = d.tag_items_inner(b.page, &b.items, "Form", false, target, pos)?;
    let id = id.ok_or("No tag was made.")?;
    let role = if b.kind == BlankKind::Box { "cb" } else { "tv" };
    let mut attrs = dictionary! { "O" => "PrintField", "Role" => role, "Desc" => text_obj(name.trim()) };
    if b.kind == BlankKind::Box {
        attrs.set("checked", "off");
    }
    if let Ok(x) = d.doc.get_dictionary_mut(id) {
        x.set("A", Object::Dictionary(attrs));
    }
    d.touched();
    Ok(id)
}

/// Whether the form has an XFA part: None without one, Some(true) for a hybrid form (XFA
/// and a regular form, as the IRS makes them), Some(false) for an XFA-only form.
pub fn xfa_kind(d: &PdfDoc) -> Option<bool> {
    let cat = d.doc.catalog().ok()?;
    let af = get_dict(&d.doc, cat, b"AcroForm")?;
    if !af.has(b"XFA") {
        return None;
    }
    let regular = fields(d).iter().any(|p| !p.is_empty());
    Some(regular)
}

/// Removes a hybrid form's XFA part, keeping the regular form (its fields, names and tags).
/// A field with no name of its own first takes the one the XFA part gives it, so no name is
/// lost with it. Returns how many did, or None when there was no XFA part.
pub fn remove_xfa(d: &mut PdfDoc) -> Option<usize> {
    let mut unnamed: Vec<(ObjectId, String)> = vec![];
    for f in fields(d).into_iter().flatten() {
        if let Some(n) = f.offered.filter(|_| f.tu.is_none() && !unnamed.iter().any(|(id, _)| *id == f.field)) {
            unnamed.push((f.field, n));
        }
    }
    let removed = drop_xfa(d);
    if removed {
        for (field, name) in &unnamed {
            name_field(d, *field, name, None);
        }
    }
    removed.then_some(unnamed.len())
}

/// What `remove_xfa` did, in words.
pub fn xfa_removed(named: Option<usize>) -> String {
    match named {
        None => "This form has no XFA part.".into(),
        Some(0) => "The XFA part was removed; the regular form is kept.".into(),
        Some(1) => "The XFA part was removed; the regular form is kept. 1 field without a name took its name from the XFA part.".into(),
        Some(n) => format!("The XFA part was removed; the regular form is kept. {n} fields without a name took their names from the XFA part."),
    }
}

fn drop_xfa(d: &mut PdfDoc) -> bool {
    let Some(root) = d.doc.trailer.get(b"Root").ok().and_then(|r| r.as_reference().ok()) else { return false };
    let af = d.doc.get_dictionary(root).ok().and_then(|c| ref_of(c, b"AcroForm"));
    let mut removed = false;
    match af {
        Some(af) => {
            if let Ok(x) = d.doc.get_dictionary_mut(af) {
                removed = x.remove(b"XFA").is_some();
            }
        }
        None => {
            if let Ok(Object::Dictionary(x)) = d.doc.get_dictionary_mut(root).map(|c| c.get_mut(b"AcroForm")).and_then(|r| r) {
                removed = x.remove(b"XFA").is_some();
            }
        }
    }
    if let Ok(c) = d.doc.get_dictionary_mut(root) {
        c.remove(b"NeedsRendering");
    }
    if removed {
        drop_xfa_version_check(d, root);
    }
    d.dirty = true;
    removed
}

/// The scripts a form designer puts beside an XFA part ("!ADBE::0100_VersChkStrings" and the
/// like) tell the reader the form needs a newer program when its XFA part can't be shown.
/// With that part gone the message is false, so they go with it.
fn drop_xfa_version_check(d: &mut PdfDoc, root: ObjectId) {
    let Some(names) = d.doc.get_dictionary(root).ok().and_then(|c| c.get(b"Names").ok()).cloned() else { return };
    let Some(scripts) = (match &names {
        Object::Reference(id) => d.doc.get_dictionary(*id).ok(),
        Object::Dictionary(n) => Some(n),
        _ => None,
    })
    .and_then(|n| n.get(b"JavaScript").ok())
    .cloned() else { return };
    let mut seen = HashSet::new();
    let (scripts, left) = without_version_check(d, scripts, &mut seen, 0);
    let set = |n: &mut Dictionary| {
        if left == 0 {
            n.remove(b"JavaScript");
        } else {
            n.set("JavaScript", scripts.clone());
        }
    };
    match names {
        Object::Reference(id) => {
            if let Ok(n) = d.doc.get_dictionary_mut(id) {
                set(n);
            }
        }
        _ => {
            if let Ok(Object::Dictionary(n)) = d.doc.get_dictionary_mut(root).map(|c| c.get_mut(b"Names")).and_then(|r| r) {
                set(n);
            }
        }
    }
}

/// A node of the scripts' name tree without the version check's entries, and how many scripts
/// it still holds.
fn without_version_check(d: &mut PdfDoc, node: Object, seen: &mut HashSet<ObjectId>, depth: usize) -> (Object, usize) {
    let id = node.as_reference().ok();
    if depth > 32 || id.is_some_and(|id| !seen.insert(id)) {
        return (node, 1);
    }
    let Some(mut dict) = (match id {
        Some(id) => d.doc.get_dictionary(id).ok().cloned(),
        None => node.as_dict().ok().cloned(),
    }) else { return (node, 1) };
    let mut left = 0;
    if let Some(pairs) = get(&d.doc, &dict, b"Names").and_then(|o| o.as_array().ok()).cloned() {
        let kept: Vec<Object> = pairs
            .chunks(2)
            .filter(|p| !matches!(&p[0], Object::String(s, _) if s.starts_with(b"!ADBE::") && s.windows(7).any(|w| w == b"VersChk")))
            .flatten()
            .cloned()
            .collect();
        left += kept.len() / 2;
        // a node below the root says which names it runs from and to
        if depth > 0 && kept.len() >= 2 && kept.len() != pairs.len() {
            dict.set("Limits", Object::Array(vec![kept[0].clone(), kept[kept.len() - 2].clone()]));
        }
        dict.set("Names", Object::Array(kept));
    }
    if let Some(kids) = get(&d.doc, &dict, b"Kids").and_then(|o| o.as_array().ok()).cloned() {
        let mut kept = Vec::new();
        for kid in kids {
            let (kid, n) = without_version_check(d, kid, seen, depth + 1);
            if n > 0 {
                kept.push(kid);
                left += n;
            }
        }
        dict.set("Kids", Object::Array(kept));
    }
    match id {
        Some(id) => {
            if let Ok(x) = d.doc.get_dictionary_mut(id) {
                *x = dict;
            }
            (node, left)
        }
        None => (Object::Dictionary(dict), left),
    }
}
