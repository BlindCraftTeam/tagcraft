//! A Word document's form fields as PDF form fields. The PDF writer says where each field is,
//! leaves a Form tag where it is read, and draws what it shows (its text, its check mark) as a
//! group of its own in an artifact of type Page. Here each field gets its widget, named and in
//! its Form tag, and what it shows moves from the page into the widget's appearance, so it is
//! drawn with the document's own embedded font and goes when the field's value changes.

use crate::content::page_resources;
use crate::model::PdfDoc;
use crate::util::*;
use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Object, ObjectId, Stream};
use std::collections::HashMap;
use wordcraft_pdf::{FormField, FormKind};

type M = [f64; 6];

fn mul(a: &M, b: &M) -> M {
    [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]]
}

/// Something a field shows, taken off its page: the group that draws it, the matrix it was drawn
/// with, and the field's piece it was drawn for (in the page's own space).
struct Look {
    xobject: ObjectId,
    ctm: M,
    piece: [f64; 4],
}

/// Takes what the fields of a page show out of the page's content.
fn take_looks(d: &mut PdfDoc, page: usize) -> Vec<Look> {
    let Some(&page_id) = d.pages.get(page) else { return vec![] };
    let Ok(content) = Content::decode(&d.doc.get_page_content(page_id)) else { return vec![] };
    let res = page_resources(&d.doc, page_id);
    let props = |o: &Object| -> Option<Dictionary> {
        match o {
            Object::Dictionary(x) => Some(x.clone()),
            Object::Name(n) => get_dict(&d.doc, &res, b"Properties").and_then(|p| get_dict(&d.doc, p, n)).cloned(),
            _ => None,
        }
    };
    let xobject = |o: &Object| -> Option<ObjectId> {
        let Object::Name(n) = o else { return None };
        get_dict(&d.doc, &res, b"XObject").and_then(|x| ref_of(x, n))
    };
    let mut ctm: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut saved: Vec<M> = vec![];
    // the artifact being read: where it starts, its piece, what it draws, how deep in q it is
    let mut open: Option<(usize, [f64; 4], Option<(ObjectId, M)>, usize)> = None;
    let mut cut: Vec<(usize, usize)> = vec![];
    let mut looks = vec![];
    for (i, op) in content.operations.iter().enumerate() {
        match op.operator.as_str() {
            "q" => saved.push(ctm),
            "Q" => ctm = saved.pop().unwrap_or(ctm),
            "cm" => {
                let v: Vec<f64> = op.operands.iter().filter_map(num_of).collect();
                if let [a, b, c, e, f, g] = v[..] {
                    ctm = mul(&[a, b, c, e, f, g], &ctm);
                }
            }
            "BDC" if open.is_none() => {
                let is_artifact = op.operands.first().and_then(name_of).is_some_and(|n| n == "Artifact");
                let Some(p) = op.operands.get(1).filter(|_| is_artifact).and_then(props) else { continue };
                let piece = p.get(b"BBox").ok().and_then(|b| rect_of(&d.doc, b));
                if let (Some("Page"), Some(piece)) = (get_name(&d.doc, &p, b"Type").as_deref(), piece) {
                    open = Some((i, piece, None, saved.len()));
                }
            }
            "Do" => {
                if let Some((_, _, drawn, _)) = &mut open {
                    *drawn = op.operands.first().and_then(xobject).map(|x| (x, ctm));
                }
            }
            "EMC" => {
                // only a whole one goes: what it saved of the graphics state, it gave back
                if let Some((start, piece, drawn, depth)) = open.take() {
                    if depth == saved.len() {
                        cut.push((start, i));
                        looks.extend(drawn.map(|(xobject, ctm)| Look { xobject, ctm, piece }));
                    }
                }
            }
            _ => {}
        }
    }
    if cut.is_empty() {
        return vec![];
    }
    let mut ops = content.operations;
    for (a, b) in cut.into_iter().rev() {
        ops.drain(a..=b);
    }
    if let Ok(bytes) = (Content { operations: ops }).encode() {
        let mut s = Stream::new(Dictionary::new(), bytes);
        let _ = s.compress();
        let sid = d.doc.add_object(Object::Stream(s));
        if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
            pd.set("Contents", Object::Reference(sid));
        }
        d.content_changed = true;
        d.render_dirty = true;
    }
    looks
}

fn real(v: f64) -> Object {
    Object::Real(v as f32)
}

/// An appearance the size of the field that draws `looks` where the page drew them. `text` marks
/// it as a field's text, which a PDF reader replaces when the value changes.
fn appearance(d: &mut PdfDoc, rect: [f64; 4], looks: &[&Look], text: bool) -> ObjectId {
    let mut xobjects = Dictionary::new();
    let mut ops = String::new();
    if text {
        ops.push_str("/Tx BMC\n");
    }
    for (i, l) in looks.iter().enumerate() {
        xobjects.set(format!("L{i}"), Object::Reference(l.xobject));
        let m = l.ctm;
        ops.push_str(&format!("q {:.5} {:.5} {:.5} {:.5} {:.4} {:.4} cm /L{i} Do Q\n", m[0], m[1], m[2], m[3], m[4], m[5]));
    }
    if text {
        ops.push_str("EMC");
    }
    let mut dict = dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => rect.iter().map(|v| real(*v)).collect::<Vec<Object>>() };
    if !xobjects.is_empty() {
        dict.set("Resources", dictionary! { "XObject" => xobjects });
    }
    d.doc.add_object(Stream::new(dict, ops.into_bytes()))
}

const FF_READ_ONLY: i64 = 1;
const FF_MULTILINE: i64 = 1 << 12;
const FF_PASSWORD: i64 = 1 << 13;
const FF_NO_TOGGLE_OFF: i64 = 1 << 14;
const FF_RADIO: i64 = 1 << 15;
const FF_COMBO: i64 = 1 << 17;
const FF_EDIT: i64 = 1 << 18;

/// Makes the document's form fields. Returns how many were made.
pub fn place(d: &mut PdfDoc, fields: &[FormField]) -> usize {
    if fields.is_empty() {
        return 0;
    }
    let mut looks: HashMap<usize, Vec<Look>> = HashMap::new();
    for page in fields.iter().flat_map(|f| f.rects.iter().map(|(p, _)| *p)) {
        if !looks.contains_key(&page) {
            let found = take_looks(d, page);
            looks.insert(page, found);
        }
    }
    // each field's Form tag, by its ID
    let by_id: HashMap<Vec<u8>, ObjectId> = d
        .tree
        .order
        .iter()
        .filter_map(|id| match d.doc.get_dictionary(*id).ok()?.get(b"ID").ok()? {
            Object::String(s, _) => Some((s.clone(), *id)),
            _ => None,
        })
        .collect();
    let af = crate::forms::acroform(d);
    let mut made: Vec<(ObjectId, &FormField)> = vec![];
    // the questions option buttons answer, by their groups: the field, and how many buttons it has
    let mut questions: HashMap<&str, (ObjectId, usize)> = HashMap::new();
    for f in fields {
        let (Some(&(page, _)), Some(&form)) = (f.rects.first(), by_id.get(&f.id)) else { continue };
        let Some(&page_id) = d.pages.get(page) else { continue };
        // the pieces on the field's first page, in the page's own space (y up)
        let h = f.page_height as f64;
        let pieces: Vec<[f64; 4]> = f.rects.iter().filter(|(p, _)| *p == page).map(|(_, r)| [r[0] as f64, h - r[3] as f64, r[2] as f64, h - r[1] as f64]).collect();
        let rect = pieces.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |a, r| [a[0].min(r[0]), a[1].min(r[1]), a[2].max(r[2]), a[3].max(r[3])]);
        if rect[2] - rect[0] < 0.5 || rect[3] - rect[1] < 0.5 {
            continue;
        }
        let none = vec![];
        let mine: Vec<&Look> = looks
            .get(&page)
            .unwrap_or(&none)
            .iter()
            .filter(|l| {
                let (cx, cy) = ((l.piece[0] + l.piece[2]) / 2.0, (l.piece[1] + l.piece[3]) / 2.0);
                pieces.iter().any(|p| p[0] - 0.5 <= cx && cx <= p[2] + 0.5 && p[1] - 0.5 <= cy && cy <= p[3] + 0.5)
            })
            .collect();
        let label = [&f.name, &f.title, &f.hint].into_iter().find(|t| !t.trim().is_empty()).cloned().unwrap_or_default();
        let radio = matches!(f.kind, FormKind::Radio { .. });
        // the question has the name, not each of its buttons
        let t = if radio { String::new() } else { crate::forms::field_t(d, &label) };
        let mut widget = dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "F" => 4, "P" => page_id,
            "Rect" => rect.iter().map(|v| real(*v)).collect::<Vec<Object>>(),
        };
        if !radio {
            widget.set("T", Object::string_literal(t.as_str()));
        }
        let mut flags = 0i64;
        if let Some(dress) = f.dress {
            if dress.read_only {
                flags |= FF_READ_ONLY;
            }
            if !matches!(f.kind, FormKind::Check { .. } | FormKind::Radio { .. }) {
                // drawn under a new answer
                widget.set("MK", dictionary! { "BG" => dress.fill.iter().map(|c| real(*c as f64 / 255.0)).collect::<Vec<Object>>() });
            }
        }
        let mut owner = af;
        // what the document calls it, else the words of its own paragraph that label it
        if let Some(said) = [&f.title, &f.label].into_iter().map(|t| t.trim()).find(|t| !t.is_empty() && !radio) {
            widget.set("TU", text_obj(said));
        }
        let [r, g, b] = f.color.map(|c| c as f64 / 255.0);
        let da = format!("/Helv {:.1} Tf {r:.3} {g:.3} {b:.3} rg", f.size);
        match &f.kind {
            FormKind::Text { value, max_len, multi_line } => {
                let ap = appearance(d, rect, &mine, true);
                widget.set("FT", "Tx");
                widget.set("DA", Object::string_literal(da));
                widget.set("AP", dictionary! { "N" => ap });
                if !value.is_empty() {
                    widget.set("V", text_obj(value));
                    widget.set("DV", text_obj(value));
                }
                if let Some(n) = max_len {
                    widget.set("MaxLen", *n as i64);
                }
                if *multi_line || pieces.len() > 1 {
                    flags |= FF_MULTILINE;
                }
                if f.dress.is_some_and(|x| x.password) {
                    flags |= FF_PASSWORD;
                    // a password is never written into the PDF
                    widget.remove(b"V");
                    widget.remove(b"DV");
                }
            }
            FormKind::Check { checked, off_drawn } => {
                let (off, on): (&[&Look], &[&Look]) = match (off_drawn, mine.len()) {
                    (true, 2..) => (&mine[..1], &mine[1..2]),
                    _ => (&[], &mine[..mine.len().min(1)]),
                };
                let (on, off) = (appearance(d, rect, on, false), appearance(d, rect, off, false));
                let state = if *checked { "Yes" } else { "Off" };
                widget.set("FT", "Btn");
                widget.set("DA", Object::string_literal("/ZaDb 0 Tf 0 g"));
                widget.set("MK", dictionary! { "CA" => Object::string_literal("8") });
                widget.set("AP", dictionary! { "N" => dictionary! { "Yes" => on, "Off" => off } });
                widget.set("AS", state);
                widget.set("V", state);
            }
            FormKind::Radio { checked, group } => {
                let off = appearance(d, rect, mine.get(..1).unwrap_or(&[]), false);
                let on = appearance(d, rect, mine.get(1..2).unwrap_or(&[]), false);
                let (question, count) = *questions.entry(group.as_str()).or_insert_with(|| {
                    let t = crate::forms::field_t(d, if group.trim().is_empty() { "Choice" } else { group });
                    let q = d.doc.add_object(dictionary! {
                        "FT" => "Btn", "Ff" => FF_RADIO | FF_NO_TOGGLE_OFF, "V" => "Off", "T" => Object::string_literal(t.as_str()),
                        "Kids" => Object::Array(vec![]),
                    });
                    if let Ok(x) = d.doc.get_dictionary_mut(af) {
                        let mut list = x.get(b"Fields").and_then(|l| l.as_array()).cloned().unwrap_or_default();
                        list.push(Object::Reference(q));
                        x.set("Fields", list);
                    }
                    (q, 0)
                });
                questions.insert(group.as_str(), (question, count + 1));
                // its answer is called by the words beside it, unless another of the question's is
                let words = f.title.split_whitespace().collect::<Vec<_>>().join(" ");
                let taken = made.iter().any(|(_, o)| matches!(&o.kind, FormKind::Radio { group: g, .. } if g == group) && o.title.split_whitespace().eq(f.title.split_whitespace()));
                let choice = if words.is_empty() || words == "Off" || taken { format!("Choice{}", count + 1) } else { words };
                if let (true, Ok(q)) = (*checked, d.doc.get_dictionary_mut(question)) {
                    q.set("V", name_obj(&choice));
                }
                widget.set("DA", Object::string_literal("/ZaDb 0 Tf 0 g"));
                widget.set("MK", dictionary! { "CA" => Object::string_literal("l") });
                widget.set("AP", dictionary! { "N" => dictionary! { choice.as_str() => on, "Off" => off } });
                widget.set("AS", name_obj(if *checked { &choice } else { "Off" }));
                widget.set("Parent", question);
                owner = question;
                flags = 0;
            }
            FormKind::Choice { options, value, editable } => {
                let ap = appearance(d, rect, &mine, true);
                let opt: Vec<Object> = options.iter().map(|(shown, stored)| if shown == stored { text_obj(shown) } else { Object::Array(vec![text_obj(stored), text_obj(shown)]) }).collect();
                widget.set("FT", "Ch");
                if !f.dress.is_some_and(|x| x.open) {
                    flags |= if *editable { FF_COMBO | FF_EDIT } else { FF_COMBO };
                }
                widget.set("Opt", opt);
                widget.set("DA", Object::string_literal(da));
                widget.set("AP", dictionary! { "N" => ap });
                if !value.is_empty() {
                    let stored = options.iter().find(|(shown, _)| shown == value).map_or(value.as_str(), |(_, stored)| stored.as_str());
                    widget.set("V", text_obj(stored));
                    widget.set("DV", text_obj(stored));
                }
            }
        }
        if flags != 0 {
            widget.set("Ff", flags);
        }
        let wid = d.doc.add_object(widget);
        let push = |d: &mut PdfDoc, owner: ObjectId, key: &str| {
            if let Ok(x) = d.doc.get_dictionary_mut(owner) {
                let mut list = match x.get(key.as_bytes()) {
                    Ok(Object::Array(a)) => a.clone(),
                    _ => vec![],
                };
                list.push(Object::Reference(wid));
                x.set(key, list);
            }
        };
        push(d, page_id, "Annots");
        push(d, owner, if owner == af { "Fields" } else { "Kids" });
        if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
            pd.set("Tabs", name_obj("S"));
        }
        // in its Form tag
        d.set_k(form, vec![Object::Dictionary(dictionary! { "Type" => "OBJR", "Obj" => wid, "Pg" => page_id })]);
        if let Ok(x) = d.doc.get_dictionary_mut(form) {
            x.set("Pg", Object::Reference(page_id));
        }
        made.push((wid, f));
    }
    d.touched();
    d.rebuild_parent_tree();
    d.refresh_tree();
    d.refresh_content();
    name(d, &made);
    made.len()
}

/// Names the fields nothing in the document named: each from the text beside it on its page, else
/// from what else the document says of it (the words an empty control shows, its tag, a legacy
/// field's bookmark name), else by what it is.
fn name(d: &mut PdfDoc, made: &[(ObjectId, &FormField)]) {
    let listing = crate::contentlist::Listing::new(d, false);
    let keys: Vec<(usize, usize)> = listing.pages.iter().flatten().filter(|e| e.what == crate::contentlist::What::Field).map(|e| (e.page, e.items[0])).collect();
    listing.name_fields(d, &keys, true, false);
    for (widget, f) in made {
        if let FormKind::Radio { group, .. } = &f.kind {
            // the question, where the page says none, and the button by the words beside it
            let question = d.doc.get_dictionary(*widget).ok().and_then(|w| ref_of(w, b"Parent"));
            if let Some(q) = question.filter(|q| d.doc.get_dictionary(*q).is_ok_and(|q| !q.has(b"TU"))) {
                let said = Some(group.trim()).filter(|g| !g.is_empty()).unwrap_or("Choose one");
                crate::forms::name_field(d, q, said, None);
            }
            let own = [&f.title, &f.label, &f.hint].into_iter().map(|t| t.trim()).find(|t| !t.is_empty());
            if let Some(own) = own {
                crate::forms::name_field(d, *widget, own, None);
            }
            continue;
        }
        if d.doc.get_dictionary(*widget).is_ok_and(|w| w.has(b"TU")) {
            continue;
        }
        let what = match f.kind {
            FormKind::Text { .. } => crate::forms::FieldKind::Text,
            FormKind::Check { .. } => crate::forms::FieldKind::Check,
            FormKind::Radio { .. } => crate::forms::FieldKind::Radio,
            FormKind::Choice { .. } => crate::forms::FieldKind::Combo,
        };
        let hint = Some(f.hint.trim()).filter(|h| !h.is_empty()).unwrap_or(what.words());
        crate::forms::name_field(d, *widget, hint, None);
    }
}
