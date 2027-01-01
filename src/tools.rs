//! Repair tools from the ribbon: each returns a short message saying what it changed.

use crate::model::{is_standard, Kid, PdfDoc};
use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn apply_standard_tags(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut n = 0;
    for id in d.tree.order.clone() {
        let node = &d.tree.nodes[&id];
        if !is_standard(&node.s) {
            if let Some(std) = node.std.clone() {
                if let Ok(dict) = d.doc.get_dictionary_mut(id) {
                    dict.set("S", name_obj(&std));
                    n += 1;
                }
            }
        }
    }
    d.touched();
    format!("{n} tags were changed to their standard type.")
}

pub fn rename_tags(d: &mut PdfDoc, map: &[(String, String)]) -> String {
    d.snapshot();
    let mut n = 0;
    for id in d.tree.order.clone() {
        let s = d.tree.nodes[&id].s.clone();
        if let Some((_, new)) = map.iter().find(|(a, b)| *a == s && !b.is_empty() && a != b) {
            if let Ok(dict) = d.doc.get_dictionary_mut(id) {
                dict.set("S", name_obj(new));
                n += 1;
            }
        }
    }
    d.touched();
    format!("{n} tags were renamed.")
}

/// Deletes elements of the chosen types that hold no content (repeated until none is left).
pub fn delete_empty_tags(d: &mut PdfDoc, types: &std::collections::BTreeSet<String>, non_standard: bool, keep_alt: bool, keep_actual: bool) -> String {
    d.snapshot();
    let mut total = 0;
    loop {
        let mut victim = None;
        for id in d.tree.order.iter().rev() {
            let n = &d.tree.nodes[id];
            let selected = types.contains(n.role()) || (non_standard && !is_standard(&n.s));
            if !selected || !n.kids.is_empty() {
                continue;
            }
            if keep_alt && n.alt.is_some() || keep_actual && n.actual.is_some() {
                continue;
            }
            victim = Some(*id);
            break;
        }
        match victim {
            Some(v) => {
                remove_elem(d, v, false);
                d.refresh_tree();
                total += 1;
            }
            None => break,
        }
        if total > 100000 {
            break;
        }
    }
    d.touched();
    format!("{total} empty tags were deleted.")
}

fn remove_elem(d: &mut PdfDoc, id: ObjectId, keep_children: bool) {
    // shares the model's logic without taking another undo snapshot each time
    let parent = d.tree.nodes.get(&id).and_then(|n| n.parent).or(d.tree.root);
    let Some(par) = parent else { return };
    let items: Vec<Object> = d.doc.get_dictionary(par).ok().and_then(|x| x.get(b"K").ok().cloned()).map(|k| match k {
        Object::Array(a) => a,
        o => vec![o],
    }).unwrap_or_default();
    let Some(i) = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == id)) else { return };
    let mut items = items;
    items.remove(i);
    if keep_children {
        let pg = d.doc.get_dictionary(id).ok().and_then(|x| ref_of(x, b"Pg"));
        let kids: Vec<Object> = d.doc.get_dictionary(id).ok().and_then(|x| x.get(b"K").ok().cloned()).map(|k| match k {
            Object::Array(a) => a,
            o => vec![o],
        }).unwrap_or_default();
        let par_is_root = Some(par) == d.tree.root;
        let mut moved = vec![];
        for k in kids {
            match &k {
                Object::Reference(r) if crate::model::is_elem(&d.doc, *r) => {
                    if let Ok(x) = d.doc.get_dictionary_mut(*r) {
                        x.set("P", Object::Reference(par));
                    }
                    moved.push(k);
                }
                _ if par_is_root => {}
                Object::Integer(m) => {
                    let mut mcr = Dictionary::new();
                    mcr.set("Type", name_obj("MCR"));
                    mcr.set("MCID", Object::Integer(*m));
                    if let Some(p) = pg {
                        mcr.set("Pg", Object::Reference(p));
                    }
                    moved.push(Object::Dictionary(mcr));
                }
                Object::Dictionary(md) if !md.has(b"Pg") => {
                    let mut md = md.clone();
                    if let Some(p) = pg {
                        md.set("Pg", Object::Reference(p));
                    }
                    moved.push(Object::Dictionary(md));
                }
                _ => moved.push(k),
            }
        }
        for (j, m) in moved.into_iter().enumerate() {
            items.insert(i + j, m);
        }
    }
    d.doc.objects.remove(&id);
    if let Ok(x) = d.doc.get_dictionary_mut(par) {
        if items.is_empty() {
            x.remove(b"K");
        } else {
            x.set("K", Object::Array(items));
        }
    }
}

/// Remove All Containers:
/// walks every page's content and unwraps every marked-content container (BMC/BDC ... EMC),
/// keeping what is inside. The logical structure is left as it is. (Graphics-state groups q/Q are
/// kept here: in this program's operator-level model unwrapping them would change the drawing.)
pub fn remove_all_containers(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut total = 0;
    for pi in 0..d.pages.len() {
        total += rewrite_page(d, pi, |ops| {
            let before = ops.len();
            let out: Vec<Operation> = ops.into_iter().filter(|op| !matches!(op.operator.as_str(), "BMC" | "BDC" | "EMC")).collect();
            let n = (before - out.len()) / 2;
            (out, n)
        });
    }
    d.refresh_content();
    d.dirty = true;
    format!("{total} marked-content containers were unwrapped; the page content was kept.")
}

/// Takes the marks off text that was marked for the tag tree but that no tag points to (what
/// removing the logical structure leaves), so it can be tagged again. A mark that also says
/// something about its text (a language, replacement text) stays, without its number. Returns
/// how many marks were taken off.
pub(crate) fn unmark_lost_text(d: &mut PdfDoc) -> usize {
    let owners = crate::contentlist::owners(d);
    let mut total = 0;
    for pi in 0..d.pages.len() {
        let lost: HashSet<i64> = d.content[pi].items.iter().filter(|it| it.kind == crate::content::Kind::Text && !it.in_artifact).filter_map(|it| it.mcid).filter(|(stm, m)| stm.is_none() && !owners.contains_key(&(pi, None, *m))).map(|(_, m)| m).collect();
        if lost.is_empty() {
            continue;
        }
        let named: std::collections::HashMap<Vec<u8>, Dictionary> = {
            let res = crate::content::page_resources(&d.doc, d.pages[pi]);
            match get_dict(&d.doc, &res, b"Properties") {
                Some(p) => p.iter().filter_map(|(k, _)| get_dict(&d.doc, p, k).map(|v| (k.clone(), v.clone()))).collect(),
                None => Default::default(),
            }
        };
        total += rewrite_page(d, pi, |ops| {
            let mut out = Vec::with_capacity(ops.len());
            // for each open mark, whether it was taken off
            let mut open: Vec<bool> = vec![];
            let mut n = 0;
            for mut op in ops {
                match op.operator.as_str() {
                    "BMC" => open.push(false),
                    "BDC" => {
                        let props = match op.operands.get(1) {
                            Some(Object::Dictionary(x)) => Some(x.clone()),
                            Some(Object::Name(k)) => named.get(k).cloned(),
                            _ => None,
                        };
                        let mine = props.filter(|x| x.get(b"MCID").ok().and_then(|m| m.as_i64().ok()).is_some_and(|m| lost.contains(&m)));
                        let off = match mine {
                            Some(mut x) => {
                                n += 1;
                                x.remove(b"MCID");
                                let bare = x.is_empty();
                                if !bare {
                                    op.operands[1] = Object::Dictionary(x);
                                }
                                bare
                            }
                            None => false,
                        };
                        open.push(off);
                        if off {
                            continue;
                        }
                    }
                    "EMC" => {
                        if open.pop() == Some(true) {
                            continue;
                        }
                    }
                    _ => {}
                }
                out.push(op);
            }
            (out, n)
        });
    }
    if total > 0 {
        d.refresh_content();
        d.dirty = true;
    }
    total
}

pub fn flag_as_tagged(d: &mut PdfDoc) -> String {
    let cat = d.catalog();
    let mut mi = get_dict(&d.doc, &cat, b"MarkInfo").cloned().unwrap_or_default();
    mi.set("Marked", Object::Boolean(true));
    d.set_catalog_entry("MarkInfo", Some(Object::Dictionary(mi)));
    "The document is now flagged as tagged.".into()
}

pub fn remove_suspect_flag(d: &mut PdfDoc) -> String {
    let cat = d.catalog();
    let mut mi = get_dict(&d.doc, &cat, b"MarkInfo").cloned().unwrap_or_default();
    mi.remove(b"Suspects");
    d.set_catalog_entry("MarkInfo", Some(Object::Dictionary(mi)));
    "The \"Suspects\" flag was removed.".into()
}

pub fn remove_logical_structure(d: &mut PdfDoc) -> String {
    d.snapshot();
    d.set_catalog_entry("StructTreeRoot", None);
    let cat = d.catalog();
    let mut mi = get_dict(&d.doc, &cat, b"MarkInfo").cloned().unwrap_or_default();
    mi.set("Marked", Object::Boolean(false));
    d.set_catalog_entry("MarkInfo", Some(Object::Dictionary(mi)));
    for p in d.pages.clone() {
        if let Ok(pd) = d.doc.get_dictionary_mut(p) {
            pd.remove(b"StructParents");
        }
    }
    for (_, o) in d.doc.objects.iter_mut() {
        if let Object::Dictionary(x) = o {
            x.remove(b"StructParent");
        }
    }
    d.structure_changed = false;
    d.refresh_tree();
    d.dirty = true;
    "The logical structure was removed.".into()
}

pub fn repair_parent_keys(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut n = 0;
    for id in d.tree.order.clone() {
        let node = &d.tree.nodes[&id];
        let expected = node.parent.or(d.tree.root);
        if node.p_key != expected {
            if let (Some(e), Ok(x)) = (expected, d.doc.get_dictionary_mut(id)) {
                x.set("P", Object::Reference(e));
                n += 1;
            }
        }
    }
    d.touched();
    format!("{n} parent keys were repaired.")
}

/// Removes marked-content references whose MCID doesn't exist on its page, and object
/// references to missing objects.
pub fn remove_broken_mcrs(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut n = 0;
    for id in d.tree.order.clone() {
        let node = d.tree.nodes[&id].clone();
        let items: Vec<Object> = d.doc.get_dictionary(id).ok().and_then(|x| x.get(b"K").ok().cloned()).map(|k| match k {
            Object::Array(a) => a,
            o => vec![o],
        }).unwrap_or_default();
        let mut keep = vec![];
        let mut changed = false;
        for (o, k) in items.into_iter().zip(node.kids.iter().cloned().chain(std::iter::repeat(Kid::BadMcr))) {
            let ok = match &k {
                Kid::Mcr { mcid, pg, stm, .. } => match d.page_of_mcr(&node, *pg) {
                    Some(pi) => d.content[pi].declared.contains(&(*stm, *mcid)),
                    None => false,
                },
                Kid::Objr { obj, .. } => obj.map(|o| d.doc.objects.contains_key(&o)).unwrap_or(false),
                Kid::BadMcr => false,
                Kid::Elem(_) => true,
            };
            if ok {
                keep.push(o);
            } else {
                changed = true;
                n += 1;
            }
        }
        if changed {
            if let Ok(x) = d.doc.get_dictionary_mut(id) {
                x.set("K", Object::Array(keep));
            }
        }
    }
    d.touched();
    format!("{n} broken content references were removed.")
}

pub fn remove_corrupt_elements(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut n = 0;
    // fix types first
    for id in d.tree.order.clone() {
        let node = d.tree.nodes[&id].clone();
        if !node.type_ok {
            if let Ok(x) = d.doc.get_dictionary_mut(id) {
                x.set("Type", name_obj("StructElem"));
                n += 1;
            }
        }
        if let Ok(x) = d.doc.get_dictionary_mut(id) {
            if let Ok(Object::Array(items)) = x.get_mut(b"K") {
                for it in items.iter_mut() {
                    if let Object::Dictionary(md) = it {
                        if md.has(b"MCID") && md.get_type().map(|t| t != b"MCR").unwrap_or(true) {
                            md.set("Type", name_obj("MCR"));
                            n += 1;
                        } else if md.has(b"Obj") && md.get_type().map(|t| t != b"OBJR").unwrap_or(true) {
                            md.set("Type", name_obj("OBJR"));
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    d.refresh_tree();
    loop {
        let victim = d.tree.order.iter().copied().find(|id| d.tree.nodes[id].s_missing);
        match victim {
            Some(v) => {
                remove_elem(d, v, true);
                d.refresh_tree();
                n += 1;
            }
            None => break,
        }
        if n > 100000 {
            break;
        }
    }
    d.touched();
    format!("{n} corrupt elements were repaired or removed.")
}

pub fn rebuild_parent_tree(d: &mut PdfDoc) -> String {
    d.snapshot();
    d.refresh_tree();
    d.rebuild_parent_tree();
    d.refresh_tree();
    "The structural parent tree was rebuilt.".into()
}

#[derive(Clone, Copy)]
pub struct RemoveIn {
    pub structure: bool,
    pub tagged_content: bool,
    pub untagged_content: bool,
}

/// Removes one kind of accessibility property (Alt, ActualText, E or Lang).
pub fn remove_property(d: &mut PdfDoc, key: &str, opt: RemoveIn) -> String {
    d.snapshot();
    let mut n = 0;
    if opt.structure {
        for id in d.tree.order.clone() {
            if let Ok(x) = d.doc.get_dictionary_mut(id) {
                if x.remove(key.as_bytes()).is_some() {
                    n += 1;
                }
            }
        }
        if key == "Lang" {
            if let Some(c) = d.catalog_mut() {
                if c.remove(b"Lang").is_some() {
                    n += 1;
                }
            }
        }
    }
    if opt.tagged_content || opt.untagged_content {
        for pi in 0..d.pages.len() {
            n += rewrite_page(d, pi, |ops| {
                let mut out = Vec::with_capacity(ops.len());
                let mut count = 0;
                let mut depth_tagged: Vec<bool> = vec![];
                for mut op in ops {
                    if op.operator == "BDC" {
                        let is_tagged = match op.operands.get(1) {
                            Some(Object::Dictionary(p)) => p.has(b"MCID"),
                            _ => false,
                        } || depth_tagged.iter().any(|t| *t);
                        depth_tagged.push(is_tagged);
                        let target = if is_tagged { opt.tagged_content } else { opt.untagged_content };
                        if target {
                            if let Some(Object::Dictionary(p)) = op.operands.get_mut(1) {
                                if p.remove(key.as_bytes()).is_some() {
                                    count += 1;
                                }
                                if p.is_empty() {
                                    let tag = op.operands[0].clone();
                                    op = Operation::new("BMC", vec![tag]);
                                }
                            }
                        }
                    } else if op.operator == "BMC" {
                        depth_tagged.push(depth_tagged.iter().any(|t| *t));
                    } else if op.operator == "EMC" {
                        depth_tagged.pop();
                    }
                    out.push(op);
                }
                (out, count)
            });
        }
        d.refresh_content();
    }
    d.touched();
    format!("{n} entries were removed.")
}

/// Rewrites one page's content stream. The closure returns the new operations and a count.
fn rewrite_page(d: &mut PdfDoc, pi: usize, f: impl FnOnce(Vec<Operation>) -> (Vec<Operation>, usize)) -> usize {
    let page = d.pages[pi];
    let data = d.doc.get_page_content(page);
    let Ok(c) = Content::decode(&data) else { return 0 };
    let (ops, n) = f(c.operations);
    if n == 0 {
        return 0;
    }
    let Ok(bytes) = (Content { operations: ops }).encode() else { return 0 };
    let mut s = Stream::new(Dictionary::new(), bytes);
    let _ = s.compress();
    let sid = d.doc.add_object(Object::Stream(s));
    if let Ok(pd) = d.doc.get_dictionary_mut(page) {
        pd.set("Contents", Object::Reference(sid));
    }
    d.content_changed = true;
    d.render_dirty = true;
    n
}

fn is_paint(op: &str) -> bool {
    matches!(op, "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n")
}
fn is_path_start(op: &str) -> bool {
    matches!(op, "m" | "re")
}
fn is_text_show(op: &str) -> bool {
    matches!(op, "Tj" | "TJ" | "'" | "\"")
}

/// Artifact non-tagged content:
/// each run of consecutive content objects that sit outside any marked content goes into ONE
/// /Artifact container; graphics groups (q ... Q) and text objects (BT ... ET) that hold marked
/// content are entered and handled the same way inside, and so are form XObjects that hold
/// marked content: their own content stream is processed (once, however often it's painted).
pub fn artifact_untagged_content(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut total = 0;
    let mut forms: Vec<ObjectId> = vec![];
    for pi in 0..d.pages.len() {
        let res = crate::content::page_resources(&d.doc, d.pages[pi]);
        let enter = forms_with_marked(d, &res, &mut forms);
        total += rewrite_page(d, pi, |ops| {
            let mut count = 0;
            let out = artifact_level(&ops, false, &mut count, &enter);
            (out, count)
        });
    }
    // the forms themselves, nested ones included (each once)
    let mut done = HashSet::new();
    while let Some(fid) = forms.pop() {
        if !done.insert(fid) {
            continue;
        }
        let Ok(Object::Stream(st)) = d.doc.get_object(fid).cloned() else { continue };
        let data = st.decompressed_content().unwrap_or_else(|_| st.content.clone());
        let Ok(c) = Content::decode(&data) else { continue };
        let res = get_dict(&d.doc, &st.dict, b"Resources").cloned().unwrap_or_default();
        let enter = forms_with_marked(d, &res, &mut forms);
        let mut count = 0;
        let out = artifact_level(&c.operations, false, &mut count, &enter);
        if count > 0 {
            if let Ok(bytes) = (Content { operations: out }).encode() {
                let mut dict = st.dict.clone();
                let _ = dict.remove(b"Filter");
                let _ = dict.remove(b"DecodeParms");
                let mut ns = Stream::new(dict, bytes);
                let _ = ns.compress();
                d.doc.objects.insert(fid, Object::Stream(ns));
                total += count;
                d.content_changed = true;
                d.render_dirty = true;
            }
        }
    }
    d.refresh_content();
    d.dirty = true;
    format!("{total} runs of untagged content were marked as artifacts.")
}

/// Names (in `res`) of form XObjects whose content holds marked content; their ids are added
/// to `forms` to be processed.
fn forms_with_marked(d: &PdfDoc, res: &Dictionary, forms: &mut Vec<ObjectId>) -> HashSet<Vec<u8>> {
    let mut names = HashSet::new();
    if let Some(xo) = get_dict(&d.doc, res, b"XObject") {
        for (n, v) in xo.iter() {
            let Object::Reference(id) = v else { continue };
            if let Ok(Object::Stream(st)) = d.doc.get_object(*id) {
                if get_name(&d.doc, &st.dict, b"Subtype").as_deref() == Some("Form") {
                    let data = st.decompressed_content().unwrap_or_else(|_| st.content.clone());
                    if Content::decode(&data).map(|c| has_marked(&c.operations)).unwrap_or(false) {
                        names.insert(n.clone());
                        forms.push(*id);
                    }
                }
            }
        }
    }
    names
}

#[derive(Clone, Copy, PartialEq)]
enum El {
    Marked,
    Group,
    Text,
    Paint,
    State,
}

/// Splits a balanced operator list into top-level elements: (kind, first, last).
fn elements(ops: &[Operation], in_text: bool) -> Vec<(El, usize, usize)> {
    let close = |i: usize, open: &[&str], end: &str| -> usize {
        let mut depth = 0i32;
        for (j, op) in ops.iter().enumerate().skip(i) {
            let o = op.operator.as_str();
            if open.contains(&o) {
                depth += 1;
            } else if o == end {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
        }
        ops.len() - 1
    };
    let mut out = vec![];
    let mut i = 0;
    while i < ops.len() {
        let o = ops[i].operator.as_str();
        let (kind, end) = match o {
            "BMC" | "BDC" => (El::Marked, close(i, &["BMC", "BDC"], "EMC")),
            "q" if !in_text => (El::Group, close(i, &["q"], "Q")),
            "BT" if !in_text => (El::Text, close(i, &["BT"], "ET")),
            _ if !in_text && is_path_start(o) => {
                let mut j = i;
                while j + 1 < ops.len() && !is_paint(ops[j].operator.as_str()) {
                    j += 1;
                }
                (El::Paint, j)
            }
            _ if is_text_show(o) || matches!(o, "Do" | "BI" | "sh") => (El::Paint, i),
            _ => (El::State, i),
        };
        out.push((kind, i, end));
        i = end + 1;
    }
    out
}

fn has_marked(ops: &[Operation]) -> bool {
    ops.iter().any(|o| matches!(o.operator.as_str(), "BMC" | "BDC"))
}

fn paints(ops: &[Operation]) -> bool {
    ops.iter().any(|o| {
        let n = o.operator.as_str();
        (is_paint(n) && n != "n") || is_text_show(n) || matches!(n, "Do" | "BI" | "sh")
    })
}

fn artifact_level(ops: &[Operation], in_text: bool, count: &mut usize, enter: &HashSet<Vec<u8>>) -> Vec<Operation> {
    fn flush(run: &mut Vec<Operation>, out: &mut Vec<Operation>, count: &mut usize) {
        if paints(run) {
            out.push(Operation::new("BMC", vec![name_obj("Artifact")]));
            out.append(run);
            out.push(Operation::new("EMC", vec![]));
            *count += 1;
        } else {
            out.append(run);
        }
    }
    let mut out = Vec::with_capacity(ops.len() + 8);
    let mut run: Vec<Operation> = vec![];
    for (kind, a, b) in elements(ops, in_text) {
        let slice = &ops[a..=b];
        match kind {
            El::Marked => {
                flush(&mut run, &mut out, count);
                out.extend_from_slice(slice);
            }
            El::Group | El::Text if has_marked(slice) && slice.len() >= 2 => {
                flush(&mut run, &mut out, count);
                out.push(slice[0].clone());
                out.extend(artifact_level(&slice[1..slice.len() - 1], kind == El::Text, count, enter));
                out.push(slice[slice.len() - 1].clone());
            }
            // a form with marked content inside: its own stream is processed instead
            El::Paint if slice.len() == 1 && slice[0].operator == "Do" && matches!(slice[0].operands.first(), Some(Object::Name(n)) if enter.contains(n)) => {
                flush(&mut run, &mut out, count);
                out.push(slice[0].clone());
            }
            _ => run.extend_from_slice(slice),
        }
    }
    flush(&mut run, &mut out, count);
    out
}

/// Removes artifact marking (the content stays and becomes untagged, ready to be tagged).
pub fn remove_artifacts(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut total = 0;
    for pi in 0..d.pages.len() {
        total += rewrite_page(d, pi, |ops| {
            let mut out = Vec::with_capacity(ops.len());
            let mut stack: Vec<bool> = vec![];
            let mut count = 0;
            for op in ops {
                match op.operator.as_str() {
                    "BMC" | "BDC" => {
                        let art = op.operands.first().and_then(name_of).as_deref() == Some("Artifact");
                        stack.push(art);
                        if art {
                            count += 1;
                        } else {
                            out.push(op);
                        }
                    }
                    "EMC" => {
                        if !stack.pop().unwrap_or(false) {
                            out.push(op);
                        }
                    }
                    _ => out.push(op),
                }
            }
            (out, count)
        });
    }
    d.refresh_content();
    d.dirty = true;
    format!("{total} artifacts were unmarked; their content is now untagged.")
}

pub fn set_tab_order(d: &mut PdfDoc) -> String {
    let mut n = 0;
    for p in d.pages.clone() {
        let has_annots = d.doc.get_dictionary(p).map(|x| x.has(b"Annots")).unwrap_or(false);
        if let Ok(pd) = d.doc.get_dictionary_mut(p) {
            if has_annots || true {
                pd.set("Tabs", name_obj("S"));
                n += 1;
            }
        }
    }
    d.dirty = true;
    format!("Tab order set to \"structure\" on {n} pages.")
}

fn annot_owners(d: &PdfDoc) -> HashMap<ObjectId, ObjectId> {
    let mut m = HashMap::new();
    for id in &d.tree.order {
        for k in &d.tree.nodes[id].kids {
            if let Kid::Objr { obj: Some(o), .. } = k {
                m.insert(*o, *id);
            }
        }
    }
    m
}

pub fn set_link_contents(d: &mut PdfDoc) -> String {
    let owners = annot_owners(d);
    let mut n = 0;
    let mut updates: Vec<(ObjectId, String)> = vec![];
    for p in &d.pages {
        let Ok(pd) = d.doc.get_dictionary(*p) else { continue };
        for a in pd.get(b"Annots").map(|a| as_list(&d.doc, a)).unwrap_or_default() {
            let Object::Reference(aid) = a else { continue };
            let Ok(ad) = d.doc.get_dictionary(aid) else { continue };
            if get_name(&d.doc, ad, b"Subtype").as_deref() != Some("Link") || get_text(&d.doc, ad, b"Contents").map(|s| !s.trim().is_empty()).unwrap_or(false) {
                continue;
            }
            let text = owners.get(&aid).map(|e| d.full_text(*e)).filter(|t| !t.trim().is_empty());
            let uri = get_dict(&d.doc, ad, b"A").and_then(|a| get_text(&d.doc, a, b"URI"));
            let label = text.map(|t| t.trim().to_string()).or(uri).unwrap_or_else(|| "Link".into());
            updates.push((aid, label));
        }
    }
    for (aid, label) in updates {
        if let Ok(ad) = d.doc.get_dictionary_mut(aid) {
            ad.set("Contents", text_obj(&label));
            n += 1;
        }
    }
    d.dirty = true;
    format!("Contents set on {n} link annotations.")
}

/// Puts each link annotation the tag tree doesn't hold into a Link tag, as PDF/UA asks: inside
/// the tag that holds the text under the link, right after that text. Text marked on its own
/// that lies wholly under the link moves into the Link with it. A link with no description gets
/// its text (else its web address) as one. Links over untagged content are left, and counted.
pub fn tag_links(d: &mut PdfDoc) -> String {
    d.snapshot();
    let (made, moved, untagged) = links_into_tags(d);
    let mut msg = format!("{made} link{} put in Link tags", if made == 1 { "" } else { "s" });
    if moved > 0 {
        msg.push_str(&format!(", {moved} piece{} of their text with them", if moved == 1 { "" } else { "s" }));
    }
    msg.push('.');
    if untagged > 0 {
        msg.push_str(&format!(" {untagged} links are over content that isn't tagged yet: tag it, then run this again."));
    }
    msg
}

/// Puts each link that is in no tag into a Link tag, with its text, inside the tag that holds the
/// text. Returns how many links, how many pieces of text went with them, and how many links are
/// over nothing tagged.
pub(crate) fn links_into_tags(d: &mut PdfDoc) -> (usize, usize, usize) {
    use crate::content::Kind;
    let held = annot_owners(d);
    let owners = crate::contentlist::owners(d);
    let (mut made, mut moved, mut untagged) = (0, 0, 0);
    for pi in 0..d.pages.len() {
        let page = d.pages[pi];
        let annots: Vec<(ObjectId, [f64; 4])> = d.doc.get_dictionary(page).ok().and_then(|pd| pd.get(b"Annots").ok()).map(|a| as_list(&d.doc, a)).unwrap_or_default().into_iter()
            .filter_map(|a| if let Object::Reference(r) = a { Some(r) } else { None })
            .filter(|r| !held.contains_key(r))
            .filter_map(|r| d.doc.get_dictionary(r).ok().filter(|ad| get_name(&d.doc, ad, b"Subtype").as_deref() == Some("Link")).and_then(|ad| ad.get(b"Rect").ok().and_then(|x| rect_of(&d.doc, x))).map(|rect| (r, rect)))
            .collect();
        // in the order their text is read (the page's list of links can be in any order), so
        // links after the same text keep that order
        let first_under = |r: &[f64; 4]| d.content.get(pi).and_then(|pc| pc.items.iter().enumerate().find(|(_, it)| {
            let cy = (it.bbox[1] + it.bbox[3]) / 2.0;
            it.kind == Kind::Text && !it.text.trim().is_empty() && cy >= r[1] && cy <= r[3] && it.bbox[0] < r[2] && it.bbox[2] > r[0]
        }).map(|(i, _)| i)).unwrap_or(usize::MAX);
        let mut annots = annots;
        annots.sort_by(|a, b| first_under(&a.1).cmp(&first_under(&b.1)).then(a.1[0].total_cmp(&b.1[0])));
        let mut new_links: HashSet<ObjectId> = HashSet::new();
        for (aid, r) in annots {
            let Some(pc) = d.content.get(pi) else { continue };
            // the text under the link: pieces whose middle height is inside it and that reach into it
            let under: Vec<usize> = pc.items.iter().enumerate().filter(|(_, it)| {
                let cy = (it.bbox[1] + it.bbox[3]) / 2.0;
                it.kind == Kind::Text && !it.text.trim().is_empty() && cy >= r[1] && cy <= r[3] && it.bbox[0] < r[2] && it.bbox[2] > r[0]
            }).map(|(i, _)| i).collect();
            let mut words = String::new();
            let mut before: Option<&crate::content::Item> = None;
            for &i in &under {
                let it = &pc.items[i];
                // a space between pieces, unless one goes straight on where the other ends on the
                // same line ("Section 1" and its "3" in another font are "Section 13")
                let joined = before.is_some_and(|b| {
                    let size = b.font_size.max(it.font_size).max(1.0);
                    (it.bbox[0] - b.bbox[2]).abs() < 0.12 * size && (it.bbox[1] - b.bbox[1]).abs() < 0.5 * size && !b.text.ends_with(char::is_whitespace) && !it.text.starts_with(char::is_whitespace)
                });
                if words.ends_with('\u{AD}') {
                    words.pop(); // the hyphen of a word broken at the line's end
                } else if before.is_some() && !joined {
                    words.push(' ');
                }
                before = Some(it);
                let n = it.text.chars().count().max(1) as f64;
                let w = it.bbox[2] - it.bbox[0];
                for (k, c) in it.text.chars().enumerate() {
                    let mid = it.bbox[0] + w * (k as f64 + 0.5) / n;
                    if mid >= r[0] - 0.5 && mid <= r[2] + 0.5 {
                        words.push(c);
                    }
                }
            }
            // the words, without the comma or bracket the link's box also covers ("22 ," is "22")
            let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
            let words = words.trim_matches(|c: char| c.is_whitespace() || ",;[]()".contains(c)).to_string();
            let Some((m, owner)) = under.iter().find_map(|i| match pc.items[*i].mcid {
                Some((None, m)) => owners.get(&(pi, None, m)).map(|o| (m, *o)),
                _ => None,
            }) else {
                untagged += 1;
                continue;
            };
            // marked text wholly under the link goes into it
            let inside = |b: &[f64; 4]| b[2].min(r[2] + 1.0) - b[0].max(r[0] - 1.0) >= 0.9 * (b[2] - b[0]) && (b[1] + b[3]) / 2.0 >= r[1] && (b[1] + b[3]) / 2.0 <= r[3];
            let mut take: Vec<i64> = under.iter().filter_map(|i| match pc.items[*i].mcid {
                Some((None, m)) if owners.get(&(pi, None, m)) == Some(&owner) && pc.by_mcid.get(&(None, m)).is_some_and(|v| v.iter().all(|j| inside(&pc.items[*j].bbox))) => Some(m),
                _ => None,
            }).collect();
            take.sort_unstable();
            take.dedup();
            let opg = d.doc.get_dictionary(owner).ok().and_then(|x| ref_of(x, b"Pg"));
            let is = |o: &Object, want: i64| match o {
                Object::Integer(k) => *k == want && opg == Some(page),
                Object::Dictionary(x) => get_int(&d.doc, x, b"MCID") == Some(want) && ref_of(x, b"Pg").or(opg) == Some(page) && !x.has(b"Stm"),
                _ => false,
            };
            let kids = d.k_items(owner);
            let taken: Vec<bool> = kids.iter().map(|o| take.iter().any(|t| is(o, *t))).collect();
            let Some(at) = kids.iter().position(|o| is(o, m)) else {
                untagged += 1;
                continue;
            };
            let link = d.new_elem("Link", owner);
            let mut lk: Vec<Object> = vec![];
            let mut rest: Vec<Object> = vec![];
            let mut place = None;
            for (k, o) in kids.into_iter().enumerate() {
                if taken[k] {
                    place.get_or_insert(rest.len());
                    lk.push(d.explicit(o, opg));
                } else {
                    rest.push(o);
                }
                if k == at && place.is_none() {
                    place = Some(rest.len());
                }
            }
            moved += lk.len();
            let mut objr = Dictionary::new();
            objr.set("Type", name_obj("OBJR"));
            objr.set("Obj", Object::Reference(aid));
            objr.set("Pg", Object::Reference(page));
            lk.push(Object::Dictionary(objr));
            d.set_k(link, lk);
            if let Ok(x) = d.doc.get_dictionary_mut(link) {
                x.set("Pg", Object::Reference(page));
            }
            // after the links already put after the same text
            let mut at_place = place.unwrap_or(rest.len()).min(rest.len());
            while at_place < rest.len() && matches!(&rest[at_place], Object::Reference(x) if new_links.contains(x)) {
                at_place += 1;
            }
            rest.insert(at_place, Object::Reference(link));
            new_links.insert(link);
            d.set_k(owner, rest);
            // a description for the link
            let uri = d.doc.get_dictionary(aid).ok().and_then(|ad| get_dict(&d.doc, ad, b"A")).and_then(|a| get_text(&d.doc, a, b"URI"));
            if let Ok(ad) = d.doc.get_dictionary_mut(aid) {
                let empty = match ad.get(b"Contents") {
                    Ok(Object::String(b, _)) => String::from_utf8_lossy(b).trim().is_empty(),
                    Ok(_) => false,
                    Err(_) => true,
                };
                if empty {
                    let label = if words.is_empty() { uri.unwrap_or_else(|| "Link".into()) } else { words.clone() };
                    ad.set("Contents", text_obj(&label));
                }
            }
            made += 1;
        }
    }
    d.touched();
    d.rebuild_parent_tree();
    d.refresh_tree();
    d.dirty = true;
    (made, moved, untagged)
}

pub fn delete_unreferenced_link_annots(d: &mut PdfDoc) -> String {
    d.snapshot();
    let owners = annot_owners(d);
    let mut n = 0;
    for p in d.pages.clone() {
        let Ok(pd) = d.doc.get_dictionary(p) else { continue };
        let list = pd.get(b"Annots").map(|a| as_list(&d.doc, a)).unwrap_or_default();
        if list.is_empty() {
            continue;
        }
        let keep: Vec<Object> = list.iter().filter(|a| {
            let is_link = matches!(deref(&d.doc, a), Object::Dictionary(ad) if get_name(&d.doc, ad, b"Subtype").as_deref() == Some("Link"));
            let referenced = matches!(a, Object::Reference(r) if owners.contains_key(r));
            !is_link || referenced
        }).cloned().collect();
        n += list.len() - keep.len();
        if let Ok(pd) = d.doc.get_dictionary_mut(p) {
            pd.set("Annots", Object::Array(keep));
        }
    }
    d.dirty = true;
    format!("{n} link annotations not referenced by the structure were deleted.")
}

#[derive(Clone, Copy)]
pub struct BookmarkLevel {
    pub on: bool,
    pub bold: bool,
    pub italic: bool,
    pub color: [f32; 3],
    pub open: bool,
}

impl Default for BookmarkLevel {
    fn default() -> Self {
        BookmarkLevel { on: true, bold: false, italic: false, color: [0.0, 0.0, 0.0], open: true }
    }
}

fn dest_for(d: &PdfDoc, id: ObjectId) -> Option<Object> {
    let boxes = d.element_boxes(id);
    let (pi, b) = boxes.iter().next().map(|(p, b)| (*p, Some(*b))).or_else(|| d.first_page_of(id).map(|p| (p, None)))?;
    let page = d.pages[pi];
    let (left, top) = b.map(|b| (Object::Real(b[0] as f32), Object::Real(b[3] as f32))).unwrap_or((Object::Null, Object::Null));
    Some(Object::Array(vec![Object::Reference(page), name_obj("XYZ"), left, top, Object::Integer(0)]))
}

/// Creates bookmarks (document outline) from the headings, replacing existing bookmarks.
pub fn create_bookmarks(d: &mut PdfDoc, levels: &[BookmarkLevel; 6]) -> String {
    d.snapshot();
    let mut heads: Vec<(ObjectId, usize, String)> = vec![];
    for id in &d.tree.order {
        let r = d.tree.nodes[id].role().to_string();
        let lvl = match r.as_str() {
            "H" => Some(1),
            s if s.len() == 2 && s.starts_with('H') => s[1..].parse::<usize>().ok(),
            _ => None,
        };
        if let Some(l) = lvl {
            if (1..=6).contains(&l) && levels[l - 1].on {
                let t = d.full_text(*id).trim().to_string();
                let t = if t.is_empty() { format!("Heading {l}") } else { t };
                heads.push((*id, l, t));
            }
        }
    }
    let root = d.doc.new_object_id();
    let mut items: Vec<(ObjectId, usize, Dictionary)> = vec![];
    for (id, l, t) in &heads {
        let oid = d.doc.new_object_id();
        let mut it = Dictionary::new();
        it.set("Title", text_obj(t));
        if let Some(dest) = dest_for(d, *id) {
            it.set("Dest", dest);
        }
        let lv = levels[l - 1];
        let flags = (lv.italic as i64) | ((lv.bold as i64) << 1);
        if flags != 0 {
            it.set("F", Object::Integer(flags));
        }
        if lv.color != [0.0, 0.0, 0.0] {
            it.set("C", Object::Array(lv.color.iter().map(|c| Object::Real(*c)).collect()));
        }
        items.push((oid, *l, it));
    }
    // link items into a tree by level
    let mut parent_of: Vec<ObjectId> = vec![];
    let mut stack: Vec<(ObjectId, usize)> = vec![];
    for (oid, l, _) in &items {
        while stack.last().map(|(_, sl)| *sl >= *l).unwrap_or(false) {
            stack.pop();
        }
        parent_of.push(stack.last().map(|(p, _)| *p).unwrap_or(root));
        stack.push((*oid, *l));
    }
    let mut children: BTreeMap<ObjectId, Vec<usize>> = BTreeMap::new();
    for (i, p) in parent_of.iter().enumerate() {
        children.entry(*p).or_default().push(i);
    }
    let level_of: HashMap<ObjectId, usize> = items.iter().map(|(o, l, _)| (*o, *l)).collect();
    let mut dicts: HashMap<ObjectId, Dictionary> = items.iter().map(|(o, _, dd)| (*o, dd.clone())).collect();
    let mut root_d = Dictionary::new();
    root_d.set("Type", name_obj("Outlines"));
    for (p, kids) in &children {
        let ids: Vec<ObjectId> = kids.iter().map(|i| items[*i].0).collect();
        for (j, k) in ids.iter().enumerate() {
            let x = dicts.get_mut(k).unwrap();
            x.set("Parent", Object::Reference(*p));
            if j > 0 {
                x.set("Prev", Object::Reference(ids[j - 1]));
            }
            if j + 1 < ids.len() {
                x.set("Next", Object::Reference(ids[j + 1]));
            }
        }
        let (first, last) = (ids[0], *ids.last().unwrap());
        let count = ids.len() as i64;
        if *p == root {
            root_d.set("First", Object::Reference(first));
            root_d.set("Last", Object::Reference(last));
            root_d.set("Count", Object::Integer(count));
        } else {
            let open = levels[level_of[p] - 1].open;
            let x = dicts.get_mut(p).unwrap();
            x.set("First", Object::Reference(first));
            x.set("Last", Object::Reference(last));
            x.set("Count", Object::Integer(if open { count } else { -count }));
        }
    }
    for (oid, dd) in dicts {
        d.doc.objects.insert(oid, Object::Dictionary(dd));
    }
    d.doc.objects.insert(root, Object::Dictionary(root_d));
    d.set_catalog_entry("Outlines", Some(Object::Reference(root)));
    if !heads.is_empty() {
        d.set_catalog_entry("PageMode", Some(name_obj("UseOutlines")));
    }
    format!("{} bookmarks were created from the headings.", heads.len())
}

/// Which elements get named destinations.
#[derive(Clone, Copy, Default)]
pub struct DestKinds {
    pub headings: bool,
    pub captions: bool,
    pub links: bool,
    pub lists: bool,
    pub notes: bool,
    pub pages: bool,
    pub references: bool,
    pub tables: bool,
}

/// Reset Zooms: every Link annotation's
/// destination, from its GoTo action's D or else its Dest, explicit or named (Names > Dests), gets
/// a zoom of 0 (keep the reader's zoom) when it is an XYZ destination. Named destinations of
/// other kinds are left as they are.
pub fn reset_zooms(d: &mut PdfDoc) -> String {
    // where each destination array lives: an object of its own, or a key of a dictionary object
    let mut objs: Vec<ObjectId> = vec![];
    let mut keys: Vec<(ObjectId, Vec<Vec<u8>>)> = vec![];
    let mut names: HashSet<String> = HashSet::new();
    for p in d.pages.clone() {
        let Ok(pd) = d.doc.get_dictionary(p) else { continue };
        for a in pd.get(b"Annots").map(|a| as_list(&d.doc, a)).unwrap_or_default() {
            let Object::Reference(aid) = a else { continue };
            let Ok(ad) = d.doc.get_dictionary(aid) else { continue };
            if get_name(&d.doc, ad, b"Subtype").as_deref() != Some("Link") {
                continue;
            }
            let goto = get_dict(&d.doc, ad, b"A").is_some_and(|x| get_name(&d.doc, x, b"S").as_deref() == Some("GoTo"));
            // (dictionary object holding it, path of keys to the destination)
            let (holder, path): (ObjectId, Vec<Vec<u8>>) = match (goto, ad.get(b"A")) {
                (true, Ok(Object::Reference(r))) => (*r, vec![b"D".to_vec()]),
                (true, _) => (aid, vec![b"A".to_vec(), b"D".to_vec()]),
                _ => (aid, vec![b"Dest".to_vec()]),
            };
            let Ok(hd) = d.doc.get_dictionary(holder) else { continue };
            let mut cur: Option<&Object> = None;
            let mut dict = hd;
            for (i, k) in path.iter().enumerate() {
                match dict.get(k) {
                    Ok(Object::Dictionary(x)) if i + 1 < path.len() => dict = x,
                    Ok(o) if i + 1 == path.len() => cur = Some(o),
                    _ => {
                        cur = None;
                        break;
                    }
                }
            }
            match cur {
                Some(Object::Array(_)) => keys.push((holder, path)),
                Some(Object::Reference(r)) => {
                    if matches!(d.doc.get_object(*r), Ok(Object::Array(_))) {
                        objs.push(*r);
                    }
                }
                Some(Object::Name(n)) => {
                    names.insert(String::from_utf8_lossy(n).into_owned());
                }
                Some(o @ Object::String(..)) => {
                    if let Some(t) = text_of(o) {
                        names.insert(t);
                    }
                }
                _ => {}
            }
        }
    }
    let mut n = 0;
    for (holder, path) in keys {
        let Ok(x) = d.doc.get_dictionary_mut(holder) else { continue };
        let arr = if path.len() == 2 {
            match x.get_mut(&path[0]) {
                Ok(Object::Dictionary(y)) => y.get_mut(&path[1]).ok(),
                _ => None,
            }
        } else {
            x.get_mut(&path[0]).ok()
        };
        if let Some(Object::Array(a)) = arr {
            n += zoom_to_zero(a) as usize;
        }
    }
    n += reset_named(d, &names, &mut objs);
    objs.sort();
    objs.dedup();
    for r in objs {
        if let Ok(Object::Array(a)) = d.doc.get_object_mut(r) {
            n += zoom_to_zero(a) as usize;
        }
    }
    if n > 0 {
        d.dirty = true;
        format!("Zoom reset on {n} link destinations: following a link now keeps the reader's zoom.")
    } else {
        "No link destination had a zoom to reset.".into()
    }
}

/// Zoom 0 on an XYZ destination array; true when it changed.
fn zoom_to_zero(a: &mut [Object]) -> bool {
    if a.len() > 4 && matches!(a.get(1), Some(Object::Name(n)) if n == b"XYZ") && !matches!(a[4], Object::Integer(0)) && !matches!(a[4], Object::Real(z) if z == 0.0) {
        a[4] = Object::Real(0.0);
        true
    } else {
        false
    }
}

/// The named destinations links use, in the Dests name tree: arrays written in the tree are
/// changed there; ones that are objects of their own are added to `objs`.
fn reset_named(d: &mut PdfDoc, wanted: &HashSet<String>, objs: &mut Vec<ObjectId>) -> usize {
    if wanted.is_empty() {
        return 0;
    }
    let cat = d.catalog();
    let Some(names) = get_dict(&d.doc, &cat, b"Names") else { return 0 };
    let start = match names.get(b"Dests") {
        Ok(Object::Reference(r)) => *r,
        _ => return 0,
    };
    let mut n = 0;
    let mut stack = vec![start];
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(node) = d.doc.get_dictionary(id) else { continue };
        stack.extend(node.get(b"Kids").map(|k| as_list(&d.doc, k)).unwrap_or_default().into_iter().filter_map(|k| if let Object::Reference(r) = k { Some(r) } else { None }));
        // values that are objects of their own
        if let Ok(Object::Array(list)) = node.get(b"Names").cloned() {
            for pair in list.chunks(2) {
                let (Some(k), Some(Object::Reference(r))) = (pair.first().and_then(text_of), pair.get(1)) else { continue };
                if !wanted.contains(&k) {
                    continue;
                }
                match d.doc.get_object(*r) {
                    Ok(Object::Array(_)) => objs.push(*r),
                    Ok(Object::Dictionary(x)) => match x.get(b"D") {
                        Ok(Object::Reference(a)) => objs.push(*a),
                        Ok(Object::Array(_)) => {
                            if let Ok(Object::Dictionary(x)) = d.doc.get_object_mut(*r) {
                                if let Ok(Object::Array(a)) = x.get_mut(b"D") {
                                    n += zoom_to_zero(a) as usize;
                                }
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        // values written in the tree
        let Ok(node) = d.doc.get_dictionary_mut(id) else { continue };
        let Ok(Object::Array(list)) = node.get_mut(b"Names") else { continue };
        for pair in list.chunks_mut(2) {
            let [k, v] = pair else { continue };
            if !text_of(k).is_some_and(|k| wanted.contains(&k)) {
                continue;
            }
            match v {
                Object::Array(a) => n += zoom_to_zero(a) as usize,
                Object::Dictionary(x) => {
                    if let Ok(Object::Array(a)) = x.get_mut(b"D") {
                        n += zoom_to_zero(a) as usize;
                    }
                }
                _ => {}
            }
        }
    }
    n
}

pub fn named_dests(d: &PdfDoc) -> Vec<(String, Object)> {
    let cat = d.catalog();
    let mut out = vec![];
    if let Some(names) = get_dict(&d.doc, &cat, b"Names") {
        if let Some(dests) = get_dict(&d.doc, names, b"Dests") {
            let mut stack = vec![dests.clone()];
            while let Some(n) = stack.pop() {
                if let Some(Object::Array(a)) = get(&d.doc, &n, b"Names") {
                    for p in a.chunks(2) {
                        if let (Some(k), Some(v)) = (p.first().and_then(|k| text_of(deref(&d.doc, k))), p.get(1)) {
                            out.push((k, deref(&d.doc, v).clone()));
                        }
                    }
                }
                if let Some(Object::Array(kids)) = get(&d.doc, &n, b"Kids") {
                    for k in kids {
                        if let Object::Dictionary(x) = deref(&d.doc, k) {
                            stack.push(x.clone());
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn create_destinations(d: &mut PdfDoc, k: DestKinds) -> String {
    d.snapshot();
    let mut entries: BTreeMap<String, Object> = named_dests(d).into_iter().collect();
    let before = entries.len();
    let mut counters: HashMap<String, usize> = HashMap::new();
    for id in d.tree.order.clone() {
        let r = d.tree.nodes[&id].role().to_string();
        let want = match r.as_str() {
            "H" | "H1" | "H2" | "H3" | "H4" | "H5" | "H6" => k.headings,
            "Caption" => k.captions,
            "Link" => k.links,
            "L" => k.lists,
            "Note" => k.notes,
            "Reference" => k.references,
            "Table" => k.tables,
            _ => false,
        };
        if !want {
            continue;
        }
        let c = counters.entry(r.clone()).or_default();
        *c += 1;
        let name = format!("{}_{}", r, c);
        if let Some(dest) = dest_for(d, id) {
            entries.insert(name, dest);
        }
    }
    if k.pages {
        for (i, p) in d.pages.clone().iter().enumerate() {
            entries.insert(format!("Page_{}", i + 1), Object::Array(vec![Object::Reference(*p), name_obj("XYZ"), Object::Null, Object::Null, Object::Integer(0)]));
        }
    }
    write_dests(d, &entries);
    format!("{} named destinations were created.", entries.len().saturating_sub(before))
}

fn write_dests(d: &mut PdfDoc, entries: &BTreeMap<String, Object>) {
    let mut arr = vec![];
    for (k, v) in entries {
        arr.push(Object::String(k.as_bytes().to_vec(), lopdf::StringFormat::Literal));
        arr.push(v.clone());
    }
    let mut dests = Dictionary::new();
    dests.set("Names", Object::Array(arr));
    let did = d.doc.add_object(Object::Dictionary(dests));
    let cat = d.catalog();
    let mut names = get_dict(&d.doc, &cat, b"Names").cloned().unwrap_or_default();
    names.set("Dests", Object::Reference(did));
    d.set_catalog_entry("Names", Some(Object::Dictionary(names)));
}

pub fn delete_destination(d: &mut PdfDoc, name: &str) {
    d.snapshot();
    let mut entries: BTreeMap<String, Object> = named_dests(d).into_iter().collect();
    entries.remove(name);
    write_dests(d, &entries);
}

/// Gives every Note element a unique ID and records them in the structure's ID tree.
pub fn add_note_ids(d: &mut PdfDoc) -> String {
    d.snapshot();
    let mut used: HashSet<String> = d.tree.nodes.values().filter_map(|n| n.idstr.clone()).collect();
    let mut n = 0;
    let mut k = 1;
    let mut seen_ids: HashSet<String> = HashSet::new();
    for id in d.tree.order.clone() {
        let node = &d.tree.nodes[&id];
        if node.role() != "Note" {
            continue;
        }
        let dup = node.idstr.as_ref().map(|s| !seen_ids.insert(s.clone())).unwrap_or(false);
        if node.idstr.is_none() || dup {
            let mut new = format!("Note_{k}");
            while used.contains(&new) {
                k += 1;
                new = format!("Note_{k}");
            }
            used.insert(new.clone());
            seen_ids.insert(new.clone());
            if let Ok(x) = d.doc.get_dictionary_mut(id) {
                x.set("ID", Object::String(new.into_bytes(), lopdf::StringFormat::Literal));
                n += 1;
            }
        }
    }
    d.refresh_tree();
    // rebuild the ID tree
    let mut pairs: BTreeMap<String, ObjectId> = BTreeMap::new();
    for (id, node) in &d.tree.nodes {
        if let Some(s) = &node.idstr {
            pairs.insert(s.clone(), *id);
        }
    }
    if let Some(root) = d.tree.root {
        let mut arr = vec![];
        for (k, v) in &pairs {
            arr.push(Object::String(k.as_bytes().to_vec(), lopdf::StringFormat::Literal));
            arr.push(Object::Reference(*v));
        }
        let mut idt = Dictionary::new();
        idt.set("Names", Object::Array(arr));
        let iid = d.doc.add_object(Object::Dictionary(idt));
        if let Ok(x) = d.doc.get_dictionary_mut(root) {
            x.set("IDTree", Object::Reference(iid));
        }
    }
    d.touched();
    format!("{n} notes got an ID.")
}

/// Fix Placement: walks
/// the structure tree; a Figure, Formula, Form or Note whose parent is a grouping element
/// (Document, Part, Art, Sect, Div, BlockQuote, Caption, Index, NonStruct, Private) and that has
/// no Placement yet gets Placement = Block. The walk doesn't go inside those four types.
pub fn fix_placement(d: &mut PdfDoc) -> String {
    let mut targets = vec![];
    let mut stack: Vec<ObjectId> = d.tree.roots.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let node = &d.tree.nodes[&id];
        if ["Figure", "Formula", "Form", "Note"].contains(&node.role()) {
            let parent_grouping = node.parent.map(|p| crate::checks::GROUPING_TYPES.contains(&d.tree.nodes[&p].role())).unwrap_or(false);
            if parent_grouping && d.attr(id, "Layout", b"Placement").is_none() {
                targets.push(id);
            }
            continue;
        }
        let kids: Vec<ObjectId> = node.elem_kids().collect();
        stack.extend(kids.into_iter().rev());
    }
    let n = targets.len();
    for id in targets {
        d.set_attr(id, "Layout", "Placement", Some(name_obj("Block")));
    }
    format!("Placement set to Block on {n} elements.")
}

/// Reads the page layout/mode and viewer preferences shown in the Settings panel.
pub fn page_mode(d: &PdfDoc) -> String {
    get_name(&d.doc, &d.catalog(), b"PageMode").unwrap_or_else(|| "UseNone".into())
}
pub fn page_layout(d: &PdfDoc) -> String {
    get_name(&d.doc, &d.catalog(), b"PageLayout").unwrap_or_else(|| "SinglePage".into())
}
