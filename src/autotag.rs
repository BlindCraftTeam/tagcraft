//! Tag Text Automatically (a TagCraft addition): for PDFs that have real text but no tags
//! (typical of "Save as PDF" from a word processor without accessibility options), every
//! untagged piece of text is given a tag: lines are found from the text's positions,
//! neighbouring lines of the same size make one paragraph (P), and clearly larger text becomes
//! a heading (H1, H2, H3 by size). Untagged text that is only blank space (filler such as the
//! lines of a form) becomes an artifact. Pictures and drawings are left as they are.

use crate::content::Kind;
use crate::model::{InsertPos, PdfDoc};
use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, Stream};

/// One untagged text object on a page.
#[derive(Clone, Debug)]
struct Piece {
    op: usize,
    bbox: [f64; 4],
    size: f64,
    blank: bool,
    text: String,
}

impl Piece {
    /// Blank filler (a long run of spaces, as forms draw their writing lines), not a word space.
    fn filler(&self) -> bool {
        self.blank && (self.bbox[2] - self.bbox[0]) > 1.5 * self.size.max(1.0)
    }
}

/// A line: pieces side by side.
#[derive(Clone, Debug)]
struct Line {
    pieces: Vec<Piece>,
    top: f64,
    bottom: f64,
    size: f64,
}

/// Untagged text pieces of a page, in reading order (top to bottom, left to right), as lines.
fn lines_of(d: &PdfDoc, page: usize) -> Vec<Line> {
    let mut pieces: Vec<Piece> = d.content[page]
        .items
        .iter()
        .filter(|it| it.kind == Kind::Text && it.mcid.is_none() && !it.in_artifact && it.ops.is_some())
        .map(|it| Piece { op: it.ops.unwrap().0, bbox: it.bbox, size: it.font_size, blank: it.text.chars().all(|c| c.is_whitespace() || c == '\u{a0}'), text: it.text.clone() })
        .collect();
    pieces.sort_by(|a, b| b.bbox[3].partial_cmp(&a.bbox[3]).unwrap_or(std::cmp::Ordering::Equal));
    let mut lines: Vec<Line> = vec![];
    for p in pieces {
        // the same line: the pieces overlap by at least half the smaller height
        let h = p.bbox[3] - p.bbox[1];
        let found = lines.iter_mut().find(|l| {
            let overlap = p.bbox[3].min(l.top) - p.bbox[1].max(l.bottom);
            overlap > 0.5 * h.min(l.top - l.bottom).max(0.1)
        });
        match found {
            Some(l) => {
                l.top = l.top.max(p.bbox[3]);
                l.bottom = l.bottom.min(p.bbox[1]);
                if !p.blank {
                    l.size = l.size.max(p.size);
                }
                l.pieces.push(p);
            }
            None => {
                let size = if p.blank { 0.0 } else { p.size };
                lines.push(Line { top: p.bbox[3], bottom: p.bbox[1], size, pieces: vec![p] });
            }
        }
    }
    for l in lines.iter_mut() {
        l.pieces.sort_by(|a, b| a.bbox[0].partial_cmp(&b.bbox[0]).unwrap_or(std::cmp::Ordering::Equal));
    }
    lines.sort_by(|a, b| b.top.partial_cmp(&a.top).unwrap_or(std::cmp::Ordering::Equal));
    lines
}

impl Line {
    fn text(&self) -> String {
        self.pieces.iter().map(|p| p.text.as_str()).collect::<String>()
    }
    /// A form's field line ("Name: ____") or a label ending in a colon: never a heading.
    fn form_field(&self) -> bool {
        let t = self.text();
        let t = t.trim();
        t.contains("__") || t.ends_with(':') || self.pieces.iter().any(|p| p.filler())
    }
    /// A field line of a form (underscores or a label ending in a colon): a paragraph of its own.
    fn field_line(&self) -> bool {
        let t = self.text();
        let t = t.trim();
        t.contains("__") || t.ends_with(':')
    }
}

/// The tag type for each text size: the most common (by pieces) is body text; sizes clearly
/// above it (a fifth or more) are headings, the largest H1.
fn roles(lines: &[Line]) -> impl Fn(f64) -> &'static str {
    let mut counts: Vec<(i64, usize)> = vec![];
    for l in lines.iter().filter(|l| l.size > 0.0) {
        let k = (l.size * 2.0).round() as i64;
        match counts.iter_mut().find(|c| c.0 == k) {
            Some(c) => c.1 += l.pieces.iter().filter(|p| !p.blank).count(),
            None => counts.push((k, l.pieces.iter().filter(|p| !p.blank).count())),
        }
    }
    let body = counts.iter().max_by_key(|c| c.1).map(|c| c.0 as f64 / 2.0).unwrap_or(12.0);
    let mut bigger: Vec<i64> = counts.iter().map(|c| c.0).filter(|k| *k as f64 / 2.0 >= body * 1.2).collect();
    bigger.sort_by(|a, b| b.cmp(a));
    move |size: f64| {
        if size < body * 1.2 {
            return "P";
        }
        match bigger.iter().position(|k| *k == (size * 2.0).round() as i64) {
            Some(0) => "H1",
            Some(1) => "H2",
            _ => "H3",
        }
    }
}

/// The operators a text-showing operator belongs to: its text object (BT..ET), and the q, cm
/// and Q around it when the text object is drawn on its own inside them (as macOS and many
/// other programs write every word), so neighbouring words can share one marked-content
/// sequence. Falls back to the operator itself.
fn span(ops: &[Operation], op: usize) -> (usize, usize) {
    let is = |i: usize, name: &str| ops.get(i).map(|o| o.operator == name).unwrap_or(false);
    let Some(bt) = (0..=op).rev().find(|i| is(*i, "BT") || is(*i, "ET")).filter(|i| is(*i, "BT")) else { return (op, op) };
    let Some(et) = (op..ops.len()).find(|i| is(*i, "ET") || is(*i, "BT")).filter(|i| is(*i, "ET")) else { return (op, op) };
    // q (cm | gs | colour)* BT ... ET Q
    let mut s0 = bt;
    while s0 > 0 && matches!(ops[s0 - 1].operator.as_str(), "cm" | "gs" | "cs" | "sc" | "scn" | "g" | "rg" | "k" | "CS" | "SC" | "SCN" | "G" | "RG" | "K") {
        s0 -= 1;
    }
    if s0 > 0 && is(s0 - 1, "q") && is(et + 1, "Q") {
        (s0 - 1, et + 1)
    } else {
        (bt, et)
    }
}

/// Tags every untagged text of every page. Returns the message for the status bar.
pub fn tag_text(d: &mut PdfDoc) -> String {
    // spaces that a font maps to several blank characters (macOS writes a space as tab, line
    // break, space and no-break space) become one plain space, so screen readers read them as
    // a space
    let mut fixed_fonts = 0;
    for f in crate::extra::fonts_and_codes(d) {
        let edits: Vec<(u32, String)> = f
            .codes
            .iter()
            .filter(|(_, t, _)| t.as_deref().map(|t| t.chars().count() > 1 && t.chars().all(|c| c.is_whitespace() || c == '\u{a0}')).unwrap_or(false))
            .map(|(c, _, _)| (*c, " ".to_string()))
            .collect();
        if !edits.is_empty() {
            crate::extra::set_unicode(d, f.id, &edits);
            fixed_fonts += 1;
        }
    }
    if fixed_fonts > 0 {
        d.refresh_content();
    }
    let mut msg = tag_text_inner(d);
    if fixed_fonts > 0 {
        msg.push_str(&format!(" Spaces in {fixed_fonts} fonts were mapped to several blank characters; they now read as one space."));
    }
    msg
}

fn tag_text_inner(d: &mut PdfDoc) -> String {
    let mut tags = 0;
    let mut heads = 0;
    let mut blanks = 0;
    let mut pages_done = 0;
    let all: Vec<Vec<Line>> = (0..d.pages.len()).map(|p| lines_of(d, p)).collect();
    let flat: Vec<Line> = all.iter().flatten().cloned().collect();
    let role_of = roles(&flat);
    if flat.iter().all(|l| l.pieces.iter().all(|p| p.blank)) {
        return "There is no untagged text to tag.".into();
    }
    // the container for the new tags: the document's top tag, made when there is none
    let container = match d.tree.roots.first().copied() {
        Some(r) => r,
        None => {
            let id = d.insert_inner(None, InsertPos::Inside, "Document");
            d.refresh_tree();
            id
        }
    };
    for (page, lines) in all.into_iter().enumerate() {
        if lines.is_empty() {
            continue;
        }
        let page_id = d.pages[page];
        let Ok(mut ops) = Content::decode(&d.doc.get_page_content(page_id)).map(|c| c.operations) else { continue };
        let mut next = d.content[page].declared.iter().filter(|(s, _)| s.is_none()).map(|(_, m)| *m).max().map(|m| m + 1).unwrap_or(0);
        // paragraphs: neighbouring lines of the same role and size, close together
        let mut paras: Vec<(&'static str, Vec<&Line>)> = vec![];
        let mut prev: Option<&Line> = None;
        for l in lines.iter().filter(|l| l.pieces.iter().any(|p| !p.blank)) {
            let role = if l.form_field() || l.text().trim().chars().count() > 120 { "P" } else { role_of(l.size) };
            let h = (l.top - l.bottom).max(1.0);
            let joins = match (prev, paras.last()) {
                (Some(p), Some((r, _))) => *r == role && role == "P" && !l.field_line() && !p.field_line() && (p.bottom - l.top) < 0.8 * h && (p.size - l.size).abs() < 0.6,
                _ => false,
            };
            if joins {
                paras.last_mut().unwrap().1.push(l);
            } else {
                paras.push((role, vec![l]));
            }
            prev = Some(l);
        }
        // marked content: each run of neighbouring pieces of a line (as the content stream
        // draws them one after another) gets one MCID, so words split into pieces stay whole;
        // long blank filler becomes an artifact
        let span_of = |op: usize| span(&ops, op);
        // (start, end, mcid or artifact)
        let mut marks: Vec<(usize, usize, Option<i64>)> = vec![];
        let mut plan: Vec<(&'static str, Vec<i64>)> = vec![];
        for (role, ls) in &paras {
            let mut mcids = vec![];
            for l in ls {
                let mut pieces: Vec<&Piece> = l.pieces.iter().collect();
                pieces.sort_by_key(|p| p.op);
                let mut run: Option<(usize, usize)> = None;
                let mut close = |run: &mut Option<(usize, usize)>, marks: &mut Vec<(usize, usize, Option<i64>)>, mcids: &mut Vec<i64>| {
                    if let Some((s0, e0)) = run.take() {
                        marks.push((s0, e0, Some(next)));
                        mcids.push(next);
                        next += 1;
                    }
                };
                for p in pieces {
                    let (s0, e0) = span_of(p.op);
                    if p.filler() {
                        close(&mut run, &mut marks, &mut mcids);
                        marks.push((s0, e0, None));
                        continue;
                    }
                    run = match run {
                        Some((rs, re)) if s0 == re + 1 || (s0 >= rs && s0 <= re) => Some((rs, re.max(e0))),
                        Some(_) => {
                            close(&mut run, &mut marks, &mut mcids);
                            Some((s0, e0))
                        }
                        None => Some((s0, e0)),
                    };
                }
                close(&mut run, &mut marks, &mut mcids);
            }
            plan.push((role, mcids));
        }
        for l in lines.iter().filter(|l| l.pieces.iter().all(|p| p.blank)) {
            for p in &l.pieces {
                let (s0, e0) = span_of(p.op);
                marks.push((s0, e0, None));
            }
        }
        // ranges that would overlap (pieces of different lines drawn in one text object) fall
        // back to marking just their own operator
        marks.sort_by_key(|m| (m.0, m.1));
        marks.dedup_by_key(|m| (m.0, m.1));
        let mut clean: Vec<(usize, usize, Option<i64>)> = vec![];
        for m in marks {
            if let Some(last) = clean.last() {
                if m.0 <= last.1 {
                    // overlap: give up on this one (its text stays untagged and the checker says so)
                    continue;
                }
            }
            clean.push(m);
        }
        for (s0, e0, m) in clean.iter().rev() {
            if *e0 >= ops.len() {
                continue;
            }
            ops.insert(e0 + 1, Operation::new("EMC", vec![]));
            match m {
                Some(m) => {
                    let mut props = Dictionary::new();
                    props.set("MCID", Object::Integer(*m));
                    let role = plan.iter().find(|(_, ms)| ms.contains(m)).map(|x| x.0).unwrap_or("P");
                    ops.insert(*s0, Operation::new("BDC", vec![name_obj(role), Object::Dictionary(props)]));
                }
                None => {
                    ops.insert(*s0, Operation::new("BMC", vec![name_obj("Artifact")]));
                    blanks += 1;
                }
            }
        }
        // MCIDs that were given up are taken out of their tags
        let kept: std::collections::HashSet<i64> = clean.iter().filter_map(|m| m.2).collect();
        for (_, ms) in plan.iter_mut() {
            ms.retain(|m| kept.contains(m));
        }
        let Ok(bytes) = (Content { operations: ops }).encode() else { continue };
        let mut st = Stream::new(Dictionary::new(), bytes);
        let _ = st.compress();
        let sid = d.doc.add_object(st);
        if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
            pd.set("Contents", Object::Reference(sid));
        }
        for (role, mcids) in plan {
            if mcids.is_empty() {
                continue;
            }
            let id = d.insert_inner(Some(container), InsertPos::Inside, role);
            if let Ok(e) = d.doc.get_dictionary_mut(id) {
                e.set("Pg", Object::Reference(page_id));
                e.set("K", Object::Array(mcids.into_iter().map(Object::Integer).collect()));
            }
            tags += 1;
            if role != "P" {
                heads += 1;
            }
        }
        d.refresh_tree();
        pages_done += 1;
    }
    d.rebuild_parent_tree();
    d.refresh_content();
    d.touched();
    d.content_changed = true;
    d.render_dirty = true;
    d.dirty = true;
    let mut msg = format!("Tagged the text on {pages_done} pages: {tags} tags ({heads} headings, {} paragraphs).", tags - heads);
    if blanks > 0 {
        msg.push_str(&format!(" {blanks} pieces of blank filler became artifacts."));
    }
    msg.push_str(" Check the tags and their order in Preview; tables and lists need their own tags.");
    if d.lang().map(|l| l.trim().is_empty()).unwrap_or(true) {
        msg.push_str(" The document has no language set yet: set it in Settings.");
    }
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untagged_text_becomes_headings_and_paragraphs() {
        let c = "BT /F1 24 Tf 50 760 Td (Release of Liability) Tj ET \
                 BT /F1 11 Tf 50 720 Td (I agree to the terms) Tj ET BT /F1 11 Tf 160 720 Td (of this waiver,) Tj ET \
                 BT /F1 11 Tf 50 706 Td (which I) Tj ET BT /F1 11 Tf 83 706 Td ( ) Tj ET BT /F1 11 Tf 86 706 Td (have read.) Tj ET \
                 BT /F1 11 Tf 50 660 Td (Name and date below.) Tj ET \
                 BT /F1 11 Tf 50 630 Td (                    ) Tj ET";
        let mut d = crate::measure::build(&[c], None, Some("en-US"));
        let msg = d.one_step(tag_text);
        assert!(msg.starts_with("Tagged the text on 1 pages: 3 tags (1 headings, 2 paragraphs)"), "{msg}");
        let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
        let roles: Vec<(String, String)> = d.tree.order.iter().map(|i| (d.tree.nodes[i].role().to_string(), d.full_text(*i))).collect();
        assert_eq!(roles[0].0, "Document");
        assert_eq!(roles[1].0, "H1");
        assert!(roles[1].1.contains("Release"));
        assert_eq!(roles[2].0, "P");
        assert!(roles[2].1.contains("I agree") && roles[2].1.contains("waiver") && roles[2].1.contains("which I") && roles[2].1.contains("have read"), "{roles:?}");
        assert_eq!(roles[3].0, "P");
        // nothing untagged is left, and the blank filler is an artifact
        let pc = &d.content[0];
        assert!(pc.items.iter().filter(|i| i.kind == Kind::Text).all(|i| i.mcid.is_some() || i.in_artifact));
        // the word space is tagged with its words; the long blank run is an artifact
        let space = pc.items.iter().find(|i| i.kind == Kind::Text && i.text == " ").unwrap();
        assert!(space.mcid.is_some(), "word space tagged");
        let filler = pc.items.iter().find(|i| i.kind == Kind::Text && i.text.len() > 10 && i.text.trim().is_empty()).unwrap();
        assert!(filler.in_artifact, "filler is an artifact");
        let r = crate::checks::run(&d, Default::default());
        assert!(!r.issues.iter().any(|i| i.msg.contains("Text object not tagged")), "untagged text left");
    }
}
