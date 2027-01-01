//! The open document: PDF objects, the logical structure (tag) tree built from them,
//! page content analysis, and every editing operation on the tree.

use crate::content::{self, PageContent};
use crate::util::*;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// How many changes Undo can take back.
pub const UNDO_DEPTH: usize = 30;

/// Standard structure types of ISO 32000-1 (PDF 1.7).
pub const STANDARD_TYPES: &[&str] = &[
    "Document", "Part", "Art", "Sect", "Div", "BlockQuote", "Caption", "TOC", "TOCI", "Index",
    "NonStruct", "Private", "H", "H1", "H2", "H3", "H4", "H5", "H6", "P", "L", "LI", "Lbl",
    "LBody", "Table", "TR", "TH", "TD", "THead", "TBody", "TFoot", "Span", "Quote", "Note",
    "Reference", "BibEntry", "Code", "Link", "Annot", "Ruby", "RB", "RT", "RP", "Warichu", "WT",
    "WP", "Figure", "Formula", "Form",
];

pub fn is_standard(s: &str) -> bool {
    STANDARD_TYPES.contains(&s)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kid {
    Elem(ObjectId),
    Mcr { mcid: i64, pg: Option<ObjectId>, stm: Option<ObjectId>, type_ok: bool, type_missing: bool },
    Objr { obj: Option<ObjectId>, pg: Option<ObjectId>, type_ok: bool, type_missing: bool },
    /// MCR dictionary without an MCID.
    BadMcr,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Node {
    pub id: ObjectId,
    pub s: String,
    /// Standard type after following the role map (None when it doesn't lead to one).
    pub std: Option<String>,
    pub parent: Option<ObjectId>,
    pub p_key: Option<ObjectId>,
    pub kids: Vec<Kid>,
    pub pg: Option<ObjectId>,
    pub depth: usize,
    pub t: Option<String>,
    pub alt: Option<String>,
    pub actual: Option<String>,
    pub e: Option<String>,
    pub lang: Option<String>,
    pub idstr: Option<String>,
    pub type_ok: bool,
    pub s_missing: bool,
}

impl Node {
    pub fn role(&self) -> &str {
        self.std.as_deref().unwrap_or(&self.s)
    }
    pub fn elem_kids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.kids.iter().filter_map(|k| if let Kid::Elem(e) = k { Some(*e) } else { None })
    }
}

#[derive(Default, Clone)]
pub struct StructTree {
    pub root: Option<ObjectId>,
    pub roots: Vec<ObjectId>,
    pub nodes: HashMap<ObjectId, Node>,
    /// Elements in reading (pre-)order.
    pub order: Vec<ObjectId>,
    pub role_map: Vec<(String, String)>,
    /// Direct kids of the root that are content, not elements (invalid).
    pub root_content_kids: usize,
}

impl StructTree {
    pub fn resolve(&self, s: &str) -> Option<String> {
        if is_standard(s) {
            return Some(s.to_string());
        }
        let mut cur = s.to_string();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(cur.clone()) {
                return None;
            }
            match self.role_map.iter().find(|(a, _)| a == &cur) {
                Some((_, b)) => {
                    if is_standard(b) {
                        return Some(b.clone());
                    }
                    cur = b.clone()
                }
                None => return if is_standard(&cur) { Some(cur) } else { None },
            }
        }
    }
    pub fn is_ancestor(&self, a: ObjectId, mut b: ObjectId) -> bool {
        for _ in 0..10000 {
            match self.nodes.get(&b).and_then(|n| n.parent) {
                Some(p) if p == a => return true,
                Some(p) => b = p,
                None => return false,
            }
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InsertPos {
    Before,
    After,
    Inside,
}

/// A list item's bullet or number: a bullet character, or a number, letter or roman numeral
/// followed by "." or ")" or in brackets ("1.", "a)", "(iv)"). Numbers have three digits at
/// most, so a year ending a sentence isn't taken for one.
pub fn is_list_label(t: &str) -> bool {
    let t = t.trim();
    if t.chars().count() == 1 && "•◦▪▫‣⁃–-*·●○■□➢►✓✔".contains(t) {
        return true;
    }
    let inner = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')).or_else(|| t.strip_suffix('.')).or_else(|| t.strip_suffix(')'));
    match inner {
        Some(x) if !x.is_empty() && x.len() <= 5 => (x.len() <= 3 && x.chars().all(|c| c.is_ascii_digit())) || (x.chars().count() == 1 && x.chars().all(|c| c.is_ascii_alphabetic())) || x.chars().all(|c| "ivxlcIVXLC".contains(c)),
        _ => false,
    }
}

/// `tag_items`' error when none of the items can be tagged.
pub const NOTHING_TO_TAG: &str = "Nothing that can be tagged was found.";

pub struct PdfDoc {
    pub doc: Document,
    pub path: Option<PathBuf>,
    /// The Word file this PDF was made from, while the PDF has no file of its own yet: it gives
    /// the document its name and the place Save offers.
    pub made_from: Option<PathBuf>,
    pub bytes: Arc<Vec<u8>>,
    pub pages: Vec<ObjectId>,
    pub page_index: HashMap<ObjectId, usize>,
    pub tree: StructTree,
    pub content: Vec<PageContent>,
    pub dirty: bool,
    pub structure_changed: bool,
    pub content_changed: bool,
    /// The page pictures are out of date: page content, fonts or resources changed since the
    /// pages were last drawn (the window redraws them from a fresh copy of the file).
    pub render_dirty: bool,
    pub undo: Vec<Document>,
}

impl PdfDoc {
    pub fn load(bytes: Vec<u8>, path: Option<PathBuf>) -> Result<PdfDoc, String> {
        let doc = Document::load_mem(&bytes).map_err(|e| format!("The document cannot be opened due to an error.\n\n{e}"))?;
        if doc.is_encrypted() && doc.trailer.get(b"Encrypt").is_ok() {
            // lopdf decrypts documents with an empty user password; anything else is refused.
        }
        let mut d = PdfDoc {
            doc,
            path,
            made_from: None,
            bytes: Arc::new(bytes),
            pages: vec![],
            page_index: HashMap::new(),
            tree: StructTree::default(),
            content: vec![],
            dirty: false,
            structure_changed: false,
            content_changed: false,
            render_dirty: false,
            undo: vec![],
        };
        d.normalize();
        d.refresh_pages();
        d.refresh_content();
        d.refresh_tree();
        Ok(d)
    }

    pub fn title_for_window(&self) -> String {
        let name = |p: &PathBuf| p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        self.path.as_ref().map(name).or_else(|| self.save_as_offer().as_ref().map(name)).unwrap_or_else(|| "Sample document".into())
    }

    /// Where Save offers to put a PDF made from a Word file: beside the Word file, under its name.
    pub fn save_as_offer(&self) -> Option<PathBuf> {
        self.made_from.as_ref().map(|w| w.with_extension("pdf"))
    }

    pub fn refresh_pages(&mut self) {
        self.pages = self.doc.get_pages().values().copied().collect();
        self.page_index = self.pages.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    }

    pub fn refresh_content(&mut self) {
        self.content = self.pages.iter().map(|p| content::analyze_page(&self.doc, *p)).collect();
    }

    pub fn catalog(&self) -> Dictionary {
        self.doc.catalog().cloned().unwrap_or_default()
    }

    pub fn catalog_mut(&mut self) -> Option<&mut Dictionary> {
        let id = ref_of(&self.doc.trailer, b"Root")?;
        self.doc.get_dictionary_mut(id).ok()
    }

    pub fn struct_root_id(&self) -> Option<ObjectId> {
        ref_of(&self.catalog(), b"StructTreeRoot")
    }

    /// Makes the structure tree root and every structure element indirect objects so they can
    /// be addressed and edited one by one. The document's meaning doesn't change.
    fn normalize(&mut self) {
        let Some(cat_id) = ref_of(&self.doc.trailer, b"Root") else { return };
        let cat = match self.doc.get_dictionary(cat_id) {
            Ok(c) => c.clone(),
            Err(_) => return,
        };
        if let Ok(Object::Dictionary(d)) = cat.get(b"StructTreeRoot") {
            let id = self.doc.add_object(Object::Dictionary(d.clone()));
            if let Ok(c) = self.doc.get_dictionary_mut(cat_id) {
                c.set("StructTreeRoot", Object::Reference(id));
            }
        }
        let Some(root) = self.struct_root_id() else { return };
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Ok(d) = self.doc.get_dictionary(id) else { continue };
            let Ok(k) = d.get(b"K").cloned() else { continue };
            let mut items = match k {
                Object::Array(a) => a,
                o => vec![o],
            };
            let mut changed = false;
            for it in items.iter_mut() {
                match it {
                    Object::Dictionary(kd) if kd.has(b"S") || kd.get_type().map(|t| t == b"StructElem").unwrap_or(false) => {
                        let mut kd = kd.clone();
                        kd.set("P", Object::Reference(id));
                        let nid = self.doc.add_object(Object::Dictionary(kd));
                        *it = Object::Reference(nid);
                        stack.push(nid);
                        changed = true;
                    }
                    Object::Reference(r) => stack.push(*r),
                    _ => {}
                }
            }
            if changed {
                if let Ok(d) = self.doc.get_dictionary_mut(id) {
                    d.set("K", Object::Array(items));
                }
            }
        }
    }

    pub fn refresh_tree(&mut self) {
        let doc = &self.doc;
        let mut t = StructTree::default();
        let Some(root) = self.struct_root_id() else {
            self.tree = t;
            return;
        };
        t.root = Some(root);
        let Ok(rd) = doc.get_dictionary(root) else {
            self.tree = t;
            return;
        };
        if let Some(Object::Dictionary(rm)) = get(doc, rd, b"RoleMap") {
            for (k, v) in rm.iter() {
                if let Some(v) = name_of(deref(doc, v)) {
                    t.role_map.push((String::from_utf8_lossy(k).into_owned(), v));
                }
            }
        }
        let root_kids = rd.get(b"K").map(|k| as_list(doc, k)).unwrap_or_default();
        let mut seen = HashSet::new();
        for k in &root_kids {
            match k {
                Object::Reference(id) if is_elem(doc, *id) => {
                    t.roots.push(*id);
                }
                _ => t.root_content_kids += 1,
            }
        }
        // depth-first, keeping document order
        let mut stack: Vec<(ObjectId, Option<ObjectId>, usize)> = t.roots.iter().rev().map(|r| (*r, None, 0)).collect();
        while let Some((id, parent, depth)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Ok(d) = doc.get_dictionary(id) else { continue };
            let s = get_name(doc, d, b"S");
            let pg = ref_of(d, b"Pg");
            let mut kids = vec![];
            for k in d.get(b"K").map(|k| as_list(doc, k)).unwrap_or_default() {
                kids.push(parse_kid(doc, &k));
            }
            let node = Node {
                id,
                s: s.clone().unwrap_or_default(),
                std: None,
                parent,
                p_key: ref_of(d, b"P"),
                pg,
                depth,
                t: get_text(doc, d, b"T"),
                alt: get_text(doc, d, b"Alt"),
                actual: get_text(doc, d, b"ActualText"),
                e: get_text(doc, d, b"E"),
                lang: get_text(doc, d, b"Lang"),
                idstr: get_text(doc, d, b"ID"),
                type_ok: d.get(b"Type").map(|o| name_of(o).as_deref() == Some("StructElem")).unwrap_or(true),
                s_missing: s.is_none(),
                kids,
            };
            for k in node.kids.iter().rev() {
                if let Kid::Elem(c) = k {
                    stack.push((*c, Some(id), depth + 1));
                }
            }
            t.order.push(id);
            t.nodes.insert(id, node);
        }
        let ids: Vec<ObjectId> = t.nodes.keys().copied().collect();
        for id in ids {
            let s = t.nodes[&id].s.clone();
            let std = t.resolve(&s);
            t.nodes.get_mut(&id).unwrap().std = std;
        }
        self.tree = t;
    }

    // ----- reading helpers -----

    pub fn page_of_mcr(&self, node: &Node, pg: Option<ObjectId>) -> Option<usize> {
        pg.or(node.pg).and_then(|p| self.page_index.get(&p).copied())
    }

    /// Text of the content directly under an element (not its child elements).
    pub fn direct_text(&self, node: &Node) -> String {
        let mut s = String::new();
        for k in &node.kids {
            if let Kid::Mcr { mcid, pg, stm, .. } = k {
                if let Some(pi) = self.page_of_mcr(node, *pg) {
                    let t = self.content[pi].text_of((*stm, *mcid));
                    if !t.is_empty() {
                        content::join(&mut s, &t, true);
                    }
                }
            }
        }
        s
    }

    pub fn full_text(&self, id: ObjectId) -> String {
        let mut s = String::new();
        self.collect_text(id, &mut s, 0);
        s
    }

    fn collect_text(&self, id: ObjectId, s: &mut String, depth: usize) {
        let Some(n) = self.tree.nodes.get(&id) else { return };
        if depth > 200 || s.len() > 4000 {
            return;
        }
        let sep = |s: &mut String| {
            if !s.is_empty() && !s.ends_with(char::is_whitespace) {
                s.push(' ');
            }
        };
        for k in &n.kids {
            match k {
                Kid::Elem(c) => {
                    let r = self.tree.nodes.get(c).map(|x| x.role().to_string()).unwrap_or_default();
                    if !["Span", "Link", "Quote", "Reference", "Code", "Annot", "Note"].contains(&r.as_str()) {
                        sep(s);
                    }
                    self.collect_text(*c, s, depth + 1)
                }
                Kid::Mcr { mcid, pg, stm, .. } => {
                    if let Some(pi) = self.page_of_mcr(n, *pg) {
                        let t = self.content[pi].text_of((*stm, *mcid));
                        if !t.is_empty() {
                            content::join(s, &t, true);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Bounding boxes, per page, of everything an element (and its descendants) marks.
    pub fn element_boxes(&self, id: ObjectId) -> BTreeMap<usize, [f64; 4]> {
        let mut out = BTreeMap::new();
        let mut stack = vec![id];
        let mut guard = 0;
        while let Some(i) = stack.pop() {
            guard += 1;
            if guard > 20000 {
                break;
            }
            let Some(n) = self.tree.nodes.get(&i) else { continue };
            if let Some(b) = self.bbox_attr(i) {
                if let Some(pi) = n.pg.and_then(|p| self.page_index.get(&p)) {
                    let e = out.get(pi).copied();
                    out.insert(*pi, content::union(e, b));
                }
            }
            for k in &n.kids {
                match k {
                    Kid::Elem(c) => stack.push(*c),
                    Kid::Mcr { mcid, pg, stm, .. } => {
                        if let Some(pi) = self.page_of_mcr(n, *pg) {
                            if let Some(b) = self.content[pi].bbox_of((*stm, *mcid)) {
                                let e = out.get(&pi).copied();
                                out.insert(pi, content::union(e, b));
                            }
                        }
                    }
                    Kid::Objr { obj: Some(o), pg, .. } => {
                        let Ok(ad) = self.doc.get_dictionary(*o) else { continue };
                        let page = pg.or(ref_of(ad, b"P")).or(n.pg).and_then(|p| self.page_index.get(&p).copied());
                        if let (Some(pi), Some(r)) = (page, ad.get(b"Rect").ok().and_then(|r| rect_of(&self.doc, r))) {
                            let e = out.get(&pi).copied();
                            out.insert(pi, content::union(e, r));
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    pub fn first_page_of(&self, id: ObjectId) -> Option<usize> {
        self.element_boxes(id).keys().next().copied().or_else(|| self.tree.nodes.get(&id).and_then(|n| n.pg).and_then(|p| self.page_index.get(&p).copied()))
    }

    /// Finds the deepest element whose content covers a point on a page.
    pub fn element_at(&self, page: usize, x: f64, y: f64) -> Option<ObjectId> {
        let pc = self.content.get(page)?;
        let mut best: Option<((Option<ObjectId>, i64), f64)> = None;
        for it in &pc.items {
            let b = it.bbox;
            if let Some(k) = it.mcid {
                if x >= b[0] - 1.0 && x <= b[2] + 1.0 && y >= b[1] - 1.0 && y <= b[3] + 1.0 {
                    let area = (b[2] - b[0]) * (b[3] - b[1]);
                    if best.map(|(_, a)| area < a).unwrap_or(true) {
                        best = Some((k, area));
                    }
                }
            }
        }
        let (key, _) = best?;
        let page_id = self.pages[page];
        self.tree.order.iter().copied().find(|id| {
            let n = &self.tree.nodes[id];
            n.kids.iter().any(|k| matches!(k, Kid::Mcr { mcid, pg, stm, .. } if *mcid == key.1 && *stm == key.0 && pg.or(n.pg) == Some(page_id)))
        })
    }

    pub fn attr(&self, id: ObjectId, owner: &str, key: &[u8]) -> Option<Object> {
        let d = self.doc.get_dictionary(id).ok()?;
        for a in d.get(b"A").map(|a| as_list(&self.doc, a)).unwrap_or_default() {
            if let Object::Dictionary(ad) = deref(&self.doc, &a) {
                if get_name(&self.doc, ad, b"O").as_deref() == Some(owner) {
                    if let Some(v) = get(&self.doc, ad, key) {
                        return Some(v.clone());
                    }
                }
            }
        }
        None
    }

    pub fn bbox_attr(&self, id: ObjectId) -> Option<[f64; 4]> {
        self.attr(id, "Layout", b"BBox").and_then(|o| rect_of(&self.doc, &o))
    }

    // ----- editing -----

    pub fn snapshot(&mut self) {
        if self.undo.len() >= UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.undo.push(self.doc.clone());
    }

    /// Run a tool as one undo step, however many snapshots it takes (or none): the document
    /// as it was before is what Undo brings back, when the tool changed anything.
    pub fn one_step<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.doc.clone();
        let stack = std::mem::take(&mut self.undo);
        let was_dirty = self.dirty;
        self.dirty = false;
        let r = f(self);
        let changed = self.dirty || !self.undo.is_empty();
        self.undo = stack;
        self.dirty |= was_dirty;
        if changed {
            if self.undo.len() >= UNDO_DEPTH {
                self.undo.remove(0);
            }
            self.undo.push(saved);
        }
        r
    }

    pub fn undo(&mut self) -> bool {
        if let Some(d) = self.undo.pop() {
            self.doc = d;
            self.refresh_pages();
            self.refresh_content();
            self.refresh_tree();
            self.dirty = true;
            self.structure_changed = true;
            self.render_dirty = true;
            true
        } else {
            false
        }
    }

    pub fn touched(&mut self) {
        self.dirty = true;
        self.structure_changed = true;
        self.refresh_tree();
    }

    pub(crate) fn k_items(&self, parent: ObjectId) -> Vec<Object> {
        self.doc.get_dictionary(parent).ok().and_then(|d| d.get(b"K").ok().cloned()).map(|k| match k {
            Object::Array(a) => a,
            Object::Null => vec![],
            o => vec![o],
        }).unwrap_or_default()
    }

    pub(crate) fn set_k(&mut self, parent: ObjectId, items: Vec<Object>) {
        if let Ok(d) = self.doc.get_dictionary_mut(parent) {
            if items.is_empty() {
                d.remove(b"K");
            } else {
                d.set("K", Object::Array(items));
            }
        }
    }

    fn parent_or_root(&self, id: ObjectId) -> Option<ObjectId> {
        self.tree.nodes.get(&id).and_then(|n| n.parent).or(self.tree.root)
    }

    /// Makes integer MCIDs explicit MCR dictionaries carrying their page, so content can move
    /// between elements with different pages.
    pub(crate) fn explicit(&self, o: Object, elem_pg: Option<ObjectId>) -> Object {
        match o {
            Object::Integer(m) => {
                let mut d = Dictionary::new();
                d.set("Type", name_obj("MCR"));
                d.set("MCID", Object::Integer(m));
                if let Some(p) = elem_pg {
                    d.set("Pg", Object::Reference(p));
                }
                Object::Dictionary(d)
            }
            Object::Dictionary(mut d) if !d.has(b"Pg") && (d.has(b"MCID") || d.has(b"Obj")) => {
                if let Some(p) = elem_pg {
                    d.set("Pg", Object::Reference(p));
                }
                Object::Dictionary(d)
            }
            o => o,
        }
    }

    pub fn ensure_struct_root(&mut self) -> ObjectId {
        if let Some(r) = self.struct_root_id() {
            return r;
        }
        let mut d = Dictionary::new();
        d.set("Type", name_obj("StructTreeRoot"));
        d.set("K", Object::Array(vec![]));
        let id = self.doc.add_object(Object::Dictionary(d));
        if let Some(c) = self.catalog_mut() {
            c.set("StructTreeRoot", Object::Reference(id));
            let mut mi = Dictionary::new();
            mi.set("Marked", Object::Boolean(true));
            c.set("MarkInfo", Object::Dictionary(mi));
        }
        self.refresh_tree();
        id
    }

    pub fn new_elem(&mut self, s: &str, parent: ObjectId) -> ObjectId {
        let mut d = Dictionary::new();
        d.set("Type", name_obj("StructElem"));
        d.set("S", name_obj(s));
        d.set("P", Object::Reference(parent));
        d.set("K", Object::Array(vec![]));
        self.doc.add_object(Object::Dictionary(d))
    }

    pub fn insert(&mut self, target: Option<ObjectId>, pos: InsertPos, s: &str) -> ObjectId {
        self.snapshot();
        self.insert_inner(target, pos, s)
    }

    pub(crate) fn insert_inner(&mut self, target: Option<ObjectId>, pos: InsertPos, s: &str) -> ObjectId {
        let root = self.ensure_struct_root();
        let (parent, index) = match (target, pos) {
            (None, _) => (root, usize::MAX),
            (Some(t), InsertPos::Inside) => (t, usize::MAX),
            (Some(t), p) => {
                let par = self.parent_or_root(t).unwrap_or(root);
                let items = self.k_items(par);
                let i = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == t)).unwrap_or(items.len());
                (par, if p == InsertPos::Before { i } else { i + 1 })
            }
        };
        let id = self.new_elem(s, parent);
        let mut items = self.k_items(parent);
        let index = index.min(items.len());
        items.insert(index, Object::Reference(id));
        self.set_k(parent, items);
        self.touched();
        id
    }

    pub fn delete(&mut self, id: ObjectId, keep_children: bool) {
        self.snapshot();
        self.delete_no_snapshot(id, keep_children);
        self.touched();
    }

    pub(crate) fn delete_no_snapshot(&mut self, id: ObjectId, keep_children: bool) {
        let Some(par) = self.parent_or_root(id) else { return };
        let my_pg = self.doc.get_dictionary(id).ok().and_then(|d| ref_of(d, b"Pg"));
        let par_is_root = Some(par) == self.tree.root;
        let mut items = self.k_items(par);
        let Some(i) = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == id)) else { return };
        items.remove(i);
        if keep_children {
            let kids = self.k_items(id);
            let mut moved = vec![];
            for k in kids {
                if let Object::Reference(r) = &k {
                    if is_elem(&self.doc, *r) {
                        if let Ok(d) = self.doc.get_dictionary_mut(*r) {
                            d.set("P", Object::Reference(par));
                        }
                        moved.push(k);
                        continue;
                    }
                }
                if par_is_root {
                    continue; // content can't sit directly under the root
                }
                moved.push(self.explicit(k, my_pg));
            }
            for (j, m) in moved.into_iter().enumerate() {
                items.insert(i + j, m);
            }
        } else {
            let mut stack = vec![id];
            while let Some(x) = stack.pop() {
                for k in self.k_items(x) {
                    if let Object::Reference(r) = k {
                        if is_elem(&self.doc, r) {
                            stack.push(r);
                        }
                    }
                }
                self.doc.objects.remove(&x);
            }
        }
        if keep_children {
            self.doc.objects.remove(&id);
        }
        self.set_k(par, items);
    }

    /// Moves an element (or its position among siblings) up (-1) or down (+1).
    pub fn move_sibling(&mut self, id: ObjectId, dir: i32) {
        let Some(par) = self.parent_or_root(id) else { return };
        let mut items = self.k_items(par);
        let Some(i) = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == id)) else { return };
        let j = i as i64 + dir as i64;
        if j < 0 || j as usize >= items.len() {
            return;
        }
        self.snapshot();
        items.swap(i, j as usize);
        self.set_k(par, items);
        self.touched();
    }

    /// Moves an element into its previous sibling element (as last child).
    pub fn indent(&mut self, id: ObjectId) {
        let Some(par) = self.parent_or_root(id) else { return };
        let items = self.k_items(par);
        let Some(i) = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == id)) else { return };
        let prev = items[..i].iter().rev().find_map(|o| match o {
            Object::Reference(r) if is_elem(&self.doc, *r) => Some(*r),
            _ => None,
        });
        if let Some(p) = prev {
            self.snapshot();
            self.reparent(id, p, usize::MAX);
            self.touched();
        }
    }

    /// Moves an element out of its parent, right after it.
    pub fn outdent(&mut self, id: ObjectId) {
        let Some(par) = self.tree.nodes.get(&id).and_then(|n| n.parent) else { return };
        let Some(gp) = self.parent_or_root(par) else { return };
        let gitems = self.k_items(gp);
        let Some(pi) = gitems.iter().position(|o| matches!(o, Object::Reference(r) if *r == par)) else { return };
        self.snapshot();
        self.reparent(id, gp, pi + 1);
        self.touched();
    }

    /// Moves `id` under `new_parent` at `index` (usize::MAX = end). Caller refreshes.
    pub fn reparent(&mut self, id: ObjectId, new_parent: ObjectId, index: usize) {
        if id == new_parent || self.tree.is_ancestor(id, new_parent) {
            return;
        }
        if let Some(old) = self.parent_or_root(id) {
            let mut items = self.k_items(old);
            items.retain(|o| !matches!(o, Object::Reference(r) if *r == id));
            self.set_k(old, items);
        }
        let mut items = self.k_items(new_parent);
        let index = index.min(items.len());
        items.insert(index, Object::Reference(id));
        self.set_k(new_parent, items);
        if let Ok(d) = self.doc.get_dictionary_mut(id) {
            d.set("P", Object::Reference(new_parent));
        }
    }

    /// Drag and drop: put `id` before, after or inside `target`.
    pub fn move_to(&mut self, id: ObjectId, target: ObjectId, pos: InsertPos) {
        if id == target || self.tree.is_ancestor(id, target) {
            return;
        }
        self.snapshot();
        match pos {
            InsertPos::Inside => self.reparent(id, target, usize::MAX),
            _ => {
                let Some(par) = self.parent_or_root(target) else { return };
                // remove first so the index is computed on the final list
                if let Some(old) = self.parent_or_root(id) {
                    let mut items = self.k_items(old);
                    items.retain(|o| !matches!(o, Object::Reference(r) if *r == id));
                    self.set_k(old, items);
                }
                let items = self.k_items(par);
                let i = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == target)).unwrap_or(items.len());
                let idx = if pos == InsertPos::Before { i } else { i + 1 };
                let mut items = items;
                items.insert(idx.min(items.len()), Object::Reference(id));
                self.set_k(par, items);
                if let Ok(d) = self.doc.get_dictionary_mut(id) {
                    d.set("P", Object::Reference(par));
                }
            }
        }
        self.touched();
    }

    /// Puts the given elements under one new element of type `s`, placed where the first of
    /// them was. `selection_order` keeps the order they were picked in; otherwise tag order.
    pub fn enclose(&mut self, ids: &[ObjectId], s: &str, selection_order: bool) -> Option<ObjectId> {
        if ids.is_empty() {
            return None;
        }
        let mut ids: Vec<ObjectId> = ids.to_vec();
        // drop elements whose ancestor is also selected
        let all = ids.clone();
        ids.retain(|i| !all.iter().any(|a| a != i && self.tree.is_ancestor(*a, *i)));
        if !selection_order {
            let pos: HashMap<ObjectId, usize> = self.tree.order.iter().enumerate().map(|(i, x)| (*x, i)).collect();
            ids.sort_by_key(|i| pos.get(i).copied().unwrap_or(usize::MAX));
        }
        self.snapshot();
        let first_in_order = {
            let pos: HashMap<ObjectId, usize> = self.tree.order.iter().enumerate().map(|(i, x)| (*x, i)).collect();
            *ids.iter().min_by_key(|i| pos.get(i).copied().unwrap_or(usize::MAX)).unwrap()
        };
        let par = self.parent_or_root(first_in_order)?;
        let items = self.k_items(par);
        let index = items.iter().position(|o| matches!(o, Object::Reference(r) if *r == first_in_order)).unwrap_or(items.len());
        let new_id = self.new_elem(s, par);
        let mut items = items;
        items.insert(index, Object::Reference(new_id));
        self.set_k(par, items);
        for id in &ids {
            self.reparent(*id, new_id, usize::MAX);
        }
        self.touched();
        Some(new_id)
    }

    pub fn set_type(&mut self, id: ObjectId, s: &str) {
        self.snapshot();
        if let Ok(d) = self.doc.get_dictionary_mut(id) {
            d.set("S", name_obj(s));
        }
        self.touched();
    }

    /// Sets (or with None / empty text removes) a text entry of an element: T, Lang, Alt,
    /// ActualText, E or ID.
    pub fn set_text(&mut self, id: ObjectId, key: &str, val: Option<&str>) {
        self.snapshot();
        if let Ok(d) = self.doc.get_dictionary_mut(id) {
            match val {
                Some(v) if !v.is_empty() => d.set(key, text_obj(v)),
                _ => {
                    d.remove(key.as_bytes());
                }
            }
        }
        self.touched();
    }

    /// Sets an attribute (owner Table, List, Layout...) of an element; None removes it.
    pub fn set_attr(&mut self, id: ObjectId, owner: &str, key: &str, val: Option<Object>) {
        self.snapshot();
        self.set_attr_inner(id, owner, key, val);
        self.touched();
    }

    /// `set_attr` without an undo step or a tree refresh of its own, for tools.
    pub(crate) fn set_attr_inner(&mut self, id: ObjectId, owner: &str, key: &str, val: Option<Object>) {
        let doc = &self.doc;
        let Ok(d) = doc.get_dictionary(id) else { return };
        let mut list: Vec<Object> = match d.get(b"A") {
            Ok(a) => as_list(doc, a).into_iter().filter(|o| !matches!(o, Object::Integer(_))).map(|o| deref(doc, &o).clone()).collect(),
            Err(_) => vec![],
        };
        let mut done = false;
        for a in list.iter_mut() {
            if let Object::Dictionary(ad) = a {
                if get_name(doc, ad, b"O").as_deref() == Some(owner) {
                    match &val {
                        Some(v) => ad.set(key, v.clone()),
                        None => {
                            ad.remove(key.as_bytes());
                        }
                    }
                    done = true;
                    break;
                }
            }
        }
        if !done {
            if let Some(v) = val {
                let mut ad = Dictionary::new();
                ad.set("O", name_obj(owner));
                ad.set(key, v);
                list.push(Object::Dictionary(ad));
            }
        }
        list.retain(|a| matches!(a, Object::Dictionary(ad) if ad.len() > 1));
        if let Ok(d) = self.doc.get_dictionary_mut(id) {
            match list.len() {
                0 => {
                    d.remove(b"A");
                }
                1 => d.set("A", list.pop().unwrap()),
                _ => d.set("A", Object::Array(list)),
            }
        }
    }

    /// A new Figure's, Formula's or Form's layout, as PDF/UA's checks ask: Placement Block when
    /// it stands among blocks (in a Document, Sect, Div…), and for a Figure or Formula its
    /// bounding box when it is on one page.
    pub(crate) fn lay_out(&mut self, id: ObjectId) {
        self.lay_out_all(&[id]);
    }

    /// [`Self::lay_out`] for several elements at once.
    pub(crate) fn lay_out_all(&mut self, ids: &[ObjectId]) {
        for &id in ids {
            let boxes = self.element_boxes(id);
            let pictured = self.tree.nodes.get(&id).is_some_and(|n| matches!(n.role(), "Figure" | "Formula"));
            if pictured && boxes.len() == 1 {
                let b = boxes.values().next().copied().unwrap();
                self.set_attr_inner(id, "Layout", "BBox", Some(Object::Array(b.iter().map(|v| Object::Real(*v as f32)).collect())));
            }
            let parent = self.tree.nodes.get(&id).and_then(|n| n.parent).and_then(|p| self.tree.nodes.get(&p)).map(|p| p.role().to_string());
            if parent.is_some_and(|r| crate::checks::GROUPING_TYPES.contains(&r.as_str())) {
                self.set_attr_inner(id, "Layout", "Placement", Some(name_obj("Block")));
            }
        }
        self.refresh_tree();
    }

    pub fn set_role_map(&mut self, map: &[(String, String)]) {
        self.snapshot();
        let root = self.ensure_struct_root();
        if let Ok(d) = self.doc.get_dictionary_mut(root) {
            if map.is_empty() {
                d.remove(b"RoleMap");
            } else {
                let mut rm = Dictionary::new();
                for (a, b) in map {
                    if !a.is_empty() && !b.is_empty() {
                        rm.set(a.as_str(), name_obj(b));
                    }
                }
                d.set("RoleMap", Object::Dictionary(rm));
            }
        }
        self.touched();
    }

    /// Tags what is drawn inside a rectangle of a page (PDF user space): untagged content gets
    /// new marked-content sections, already tagged content moves over, and one new element of
    /// type `s` (placed relative to `target`) owns it all. With `artifact`, untagged content in
    /// the rectangle is marked as an artifact instead. Returns the new element and a count.
    pub fn tag_region(&mut self, page: usize, r: [f64; 4], s: &str, artifact: bool, target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        let pc = self.content.get(page).ok_or("No such page")?;
        // every object whose bounds touch the box, even partly
        let inside = |b: &[f64; 4]| b[0] <= r[2] && b[2] >= r[0] && b[1] <= r[3] && b[3] >= r[1];
        let items: Vec<usize> = pc.items.iter().enumerate().filter(|(_, it)| inside(&it.bbox)).map(|(i, _)| i).collect();
        self.tag_items(page, &items, s, artifact, target, pos).map_err(|e| if e == NOTHING_TO_TAG { "Nothing that can be tagged was found in the selected area.".to_string() } else { e })
    }

    /// Tags page items (indices into the page's content items) as one new element `s`, or marks
    /// them as artifacts: untagged items get marked content of their own, and items already
    /// tagged move into the new element. Artifacts are left as they are. With no target the new
    /// element goes at the end of the document.
    pub fn tag_items(&mut self, page: usize, items: &[usize], s: &str, artifact: bool, target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        if self.content.get(page).is_none() {
            return Err("No such page".into());
        }
        self.snapshot();
        let r = self.tag_items_inner(page, items, s, artifact, target, pos);
        if r.is_err() {
            self.undo.pop();
        }
        r
    }

    /// `tag_items` without an undo step of its own, for tools that make several elements at once.
    pub(crate) fn tag_items_inner(&mut self, page: usize, items: &[usize], s: &str, artifact: bool, target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        self.tag_parts_inner(&[(page, items.to_vec())], s, artifact, target, pos)
    }

    /// Tags content on several pages as one element (a paragraph that runs onto the next page),
    /// or marks it all as artifacts, as one undo step. `parts` are (page, items) in reading order.
    pub fn tag_parts(&mut self, parts: &[(usize, Vec<usize>)], s: &str, artifact: bool, target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        self.snapshot();
        let r = self.tag_parts_inner(parts, s, artifact, target, pos);
        if r.is_err() {
            // anything half done goes back
            self.undo();
        }
        r
    }

    pub(crate) fn tag_parts_inner(&mut self, parts: &[(usize, Vec<usize>)], s: &str, artifact: bool, target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        let mut marked: Vec<(usize, Vec<(usize, i64)>)> = vec![];
        let mut count = 0;
        for (page, items) in parts {
            match self.mark_page(*page, items, s, artifact) {
                Ok((kids, n)) => {
                    count += n;
                    marked.push((*page, kids));
                }
                Err(e) if e == NOTHING_TO_TAG => {}
                Err(e) => return Err(e),
            }
        }
        if count == 0 {
            return Err(NOTHING_TO_TAG.into());
        }
        if artifact {
            self.refresh_content();
            self.dirty = true;
            return Ok((None, count));
        }
        let tgt = match target {
            Some(t) => Some(t),
            None => self.document_root(),
        };
        let p = if target.is_none() { InsertPos::Inside } else { pos };
        let id = self.insert_inner(tgt, p, s);
        // the element's page is the first; content on other pages is pointed to with its page
        let first = marked.iter().find(|(_, k)| !k.is_empty()).map(|(p, _)| *p).unwrap_or(parts[0].0);
        let mut k: Vec<Object> = vec![];
        for (page, kids) in &marked {
            for (_, m) in kids {
                if *page == first {
                    k.push(Object::Integer(*m));
                } else {
                    let mut mcr = Dictionary::new();
                    mcr.set("Type", name_obj("MCR"));
                    mcr.set("Pg", Object::Reference(self.pages[*page]));
                    mcr.set("MCID", Object::Integer(*m));
                    k.push(Object::Dictionary(mcr));
                }
            }
        }
        let first_id = self.pages[first];
        if let Ok(d) = self.doc.get_dictionary_mut(id) {
            d.set("Pg", Object::Reference(first_id));
            d.set("K", Object::Array(k));
        }
        self.refresh_content();
        self.touched();
        if matches!(s, "Figure" | "Formula" | "Form") {
            self.lay_out(id);
        }
        Ok((Some(id), count))
    }

    /// Gives page items marked content: untagged items a new MCID each (or, for `artifact`, an
    /// Artifact sequence each), and takes items already tagged away from their owners. Chosen
    /// items inside an artifact are taken out of it: the artifact sequence is opened up, and
    /// whatever else was in it is marked as an artifact again on its own. Returns the MCIDs for
    /// the new element (by item, in the file's order) and how many content objects it touched.
    /// The caller reads the page content again.
    fn mark_page(&mut self, page: usize, items: &[usize], s: &str, artifact: bool) -> Result<(Vec<(usize, i64)>, usize), String> {
        use lopdf::content::{Content, Operation};
        let pc = self.content.get(page).ok_or("No such page")?.clone();
        let page_id = self.pages[page];
        let chosen: HashSet<usize> = items.iter().copied().collect();
        let mut wrap: Vec<(usize, (usize, usize))> = vec![];
        let mut tagged: Vec<(usize, i64)> = vec![];
        let mut from_artifact: Vec<usize> = vec![];
        // what form XObjects draw (a chart): a form whose whole drawing was chosen is marked as
        // one, around the page's Do; a form only part of which was chosen goes into the page's
        // own content first, as Flatten FormXObjects does, so its pieces can be marked
        let plain = |it: &content::Item| it.mcid.is_none() && !it.in_artifact;
        let shows = |it: &content::Item| it.kind != content::Kind::Text || !it.text.trim().is_empty();
        let mut forms: Vec<usize> = items.iter().filter_map(|i| pc.items.get(*i)).filter(|it| plain(it) && it.ops.is_none()).filter_map(|it| it.form).collect();
        forms.sort_unstable();
        forms.dedup();
        let mut split: HashSet<usize> = HashSet::new();
        for f in forms {
            let of: Vec<(usize, &content::Item)> = pc.items.iter().enumerate().filter(|(_, it)| it.form == Some(f)).collect();
            if of.iter().all(|(_, it)| plain(it)) && of.iter().all(|(j, it)| chosen.contains(j) || !shows(it)) {
                wrap.push((of[0].0, (f, f)));
            } else {
                split.insert(f);
            }
        }
        if !split.is_empty() {
            let kept = |k: &[u8]| self.doc.get_dictionary(page_id).ok().and_then(|p| p.get(k).ok().cloned());
            let (contents, resources) = (kept(b"Contents"), kept(b"Resources"));
            if crate::extra::flatten_at(self, page, &split) > 0 {
                let again = content::analyze_page(&self.doc, page_id);
                // the same pieces in the same order, now in the page's own content
                if again.items.len() == pc.items.len() && again.items.iter().zip(&pc.items).all(|(a, b)| a.kind == b.kind && a.text == b.text) {
                    self.content[page] = again;
                    return self.mark_page(page, items, s, artifact);
                }
                if let Ok(pd) = self.doc.get_dictionary_mut(page_id) {
                    for (k, v) in [(&b"Contents"[..], contents), (&b"Resources"[..], resources)] {
                        match v {
                            Some(v) => pd.set(k.to_vec(), v),
                            None => {
                                pd.remove(k);
                            }
                        }
                    }
                }
                return Err("Part of this drawing can't be tagged on its own: choose all of it.".into());
            }
        }
        for &i in items {
            let Some(it) = pc.items.get(i) else { continue };
            match (it.mcid, it.in_artifact, it.ops) {
                (None, false, Some(o)) => wrap.push((i, o)),
                (Some((None, m)), false, _) if !artifact => tagged.push((i, m)),
                (_, true, Some(_)) if !artifact => from_artifact.push(i),
                _ => {}
            }
        }
        // marked content no tag points to (an MCID left behind): as an artifact, its whole
        // marked sequence becomes one, when everything in it that shows was chosen
        let mut unowned: HashSet<i64> = HashSet::new();
        if artifact {
            let owned: HashSet<i64> = crate::contentlist::owners(self).into_keys().filter(|(p, stm, _)| *p == page && stm.is_none()).map(|(_, _, m)| m).collect();
            unowned = items.iter().filter_map(|i| pc.items.get(*i)).filter(|it| !it.in_artifact).filter_map(|it| match it.mcid {
                Some((None, m)) if !owned.contains(&m) => Some(m),
                _ => None,
            }).collect();
            let shows = |it: &content::Item| it.kind != content::Kind::Text || !it.text.trim().is_empty();
            unowned.retain(|m| pc.items.iter().enumerate().all(|(j, it)| it.mcid != Some((None, *m)) || chosen.contains(&j) || !shows(it)));
        }
        let unowned_items = items.iter().filter(|i| pc.items.get(**i).is_some_and(|it| !it.in_artifact && matches!(it.mcid, Some((None, m)) if unowned.contains(&m)))).count();
        let mut ops: Option<Vec<Operation>> = None;
        let mut deleted: HashSet<usize> = HashSet::new();
        let mut rewrap: Vec<(usize, (usize, usize))> = vec![];
        if !from_artifact.is_empty() {
            let data = self.doc.get_page_content(page_id);
            let o = Content::decode(&data).map_err(|e| format!("The page content can't be read: {e}"))?.operations;
            // the page's artifact sequences: (opening, closing operator)
            let is_artifact = |op: &Operation| matches!(op.operator.as_str(), "BMC" | "BDC") && op.operands.first() == Some(&name_obj("Artifact"));
            let mut stack: Vec<usize> = vec![];
            let mut pairs: Vec<(usize, usize)> = vec![];
            for (k, op) in o.iter().enumerate() {
                match op.operator.as_str() {
                    "BMC" | "BDC" => stack.push(k),
                    "EMC" => {
                        if let Some(a) = stack.pop() {
                            if is_artifact(&o[a]) {
                                pairs.push((a, k));
                            }
                        }
                    }
                    _ => {}
                }
            }
            let innermost = |x: usize| pairs.iter().filter(|(a, b)| *a < x && x < *b).min_by_key(|(a, b)| b - a).copied();
            for &i in &from_artifact {
                let r = pc.items[i].ops.unwrap();
                let Some((a, b)) = innermost(r.0) else { continue };
                if deleted.insert(a) {
                    deleted.insert(b);
                    // the rest of that artifact stays an artifact, a piece at a time
                    for (j, it) in pc.items.iter().enumerate() {
                        if let Some(rj) = it.ops {
                            if rj.0 > a && rj.1 < b && !chosen.contains(&j) && it.mcid.is_none() && innermost(rj.0) == Some((a, b)) {
                                rewrap.push((j, rj));
                            }
                        }
                    }
                }
                wrap.push((i, r));
            }
            ops = Some(o);
        }
        // one entry per operator range, no overlaps
        let dedup = |v: &mut Vec<(usize, (usize, usize))>| {
            v.sort_by_key(|(_, o)| o.0);
            let mut out: Vec<(usize, (usize, usize))> = vec![];
            for (i, o) in v.drain(..) {
                if out.last().map(|(_, l)| o.0 <= l.1).unwrap_or(false) {
                    continue;
                }
                out.push((i, o));
            }
            *v = out;
        };
        dedup(&mut wrap);
        dedup(&mut rewrap);
        let mut moved: Vec<i64> = tagged.iter().map(|(_, m)| *m).collect();
        moved.sort();
        moved.dedup();
        if wrap.is_empty() && moved.is_empty() && unowned.is_empty() {
            return Err(NOTHING_TO_TAG.into());
        }
        let mut next = pc.declared.iter().filter(|(st, _)| st.is_none()).map(|(_, m)| *m).max().map(|m| m + 1).unwrap_or(0);
        let mut new_mcids: Vec<(usize, i64)> = vec![];
        if !wrap.is_empty() || !unowned.is_empty() {
            let ops = match ops {
                Some(o) => o,
                None => {
                    let data = self.doc.get_page_content(page_id);
                    Content::decode(&data).map_err(|e| format!("The page content can't be read: {e}"))?.operations
                }
            };
            // the BDC operators that open the sequences becoming artifacts (their MCID inline or
            // in the page's Properties)
            let retag: HashSet<usize> = if unowned.is_empty() {
                HashSet::new()
            } else {
                let res = content::page_resources(&self.doc, page_id);
                let props = get_dict(&self.doc, &res, b"Properties");
                ops.iter().enumerate().filter(|(_, op)| op.operator == "BDC").filter_map(|(k, op)| {
                    let m = match op.operands.get(1)? {
                        Object::Dictionary(d) => get_int(&self.doc, d, b"MCID"),
                        Object::Name(n) => props.and_then(|p| get_dict(&self.doc, p, n)).and_then(|d| get_int(&self.doc, d, b"MCID")),
                        _ => None,
                    }?;
                    unowned.contains(&m).then_some(k)
                }).collect()
            };
            // what goes before and after which operator, built into a new list in one pass
            let mut before: HashMap<usize, Vec<Operation>> = HashMap::new();
            let mut after: HashMap<usize, Vec<Operation>> = HashMap::new();
            for (i, (a, b)) in &wrap {
                if *b >= ops.len() {
                    continue;
                }
                if artifact {
                    before.entry(*a).or_default().push(Operation::new("BMC", vec![name_obj("Artifact")]));
                } else {
                    let mut props = Dictionary::new();
                    props.set("MCID", Object::Integer(next));
                    before.entry(*a).or_default().push(Operation::new("BDC", vec![name_obj(s), Object::Dictionary(props)]));
                    new_mcids.push((*i, next));
                    next += 1;
                }
                after.entry(*b).or_default().push(Operation::new("EMC", vec![]));
            }
            for (_, (a, b)) in &rewrap {
                if *b >= ops.len() || wrap.iter().any(|(_, w)| w.0 <= *b && *a <= w.1) {
                    continue;
                }
                before.entry(*a).or_default().push(Operation::new("BMC", vec![name_obj("Artifact")]));
                after.entry(*b).or_default().push(Operation::new("EMC", vec![]));
            }
            let mut out: Vec<Operation> = Vec::with_capacity(ops.len() + 2 * wrap.len());
            for (k, op) in ops.into_iter().enumerate() {
                if let Some(v) = before.remove(&k) {
                    out.extend(v);
                }
                if retag.contains(&k) {
                    out.push(Operation::new("BMC", vec![name_obj("Artifact")]));
                } else if !deleted.contains(&k) {
                    out.push(op);
                }
                if let Some(v) = after.remove(&k) {
                    out.extend(v);
                }
            }
            let bytes = (Content { operations: out }).encode().map_err(|e| e.to_string())?;
            let mut st = Stream::new(Dictionary::new(), bytes);
            let _ = st.compress();
            let sid = self.doc.add_object(Object::Stream(st));
            if let Ok(pd) = self.doc.get_dictionary_mut(page_id) {
                pd.set("Contents", Object::Reference(sid));
            }
            self.content_changed = true;
            self.render_dirty = true;
        }
        let count = wrap.len() + moved.len() + unowned_items;
        // take already tagged content away from its current owners
        if !moved.is_empty() {
            let set: HashSet<i64> = moved.iter().copied().collect();
            for id in self.tree.order.clone() {
                let pg = self.tree.nodes[&id].pg;
                let items = self.k_items(id);
                let keep: Vec<Object> = items.iter().filter(|o| {
                    let (m, p, stm) = match o {
                        Object::Integer(m) => (Some(*m), pg, None),
                        Object::Dictionary(d) => (get_int(&self.doc, d, b"MCID"), ref_of(d, b"Pg").or(pg), ref_of(d, b"Stm")),
                        _ => (None, None, None),
                    };
                    !(m.map(|m| set.contains(&m)).unwrap_or(false) && p == Some(page_id) && stm.is_none())
                }).cloned().collect();
                if keep.len() != items.len() {
                    self.set_k(id, keep);
                }
            }
        }
        let mut kids: Vec<(usize, i64)> = tagged;
        kids.extend(new_mcids);
        kids.sort();
        let mut seen = HashSet::new();
        kids.retain(|(_, m)| seen.insert(*m));
        Ok((kids, count))
    }

    /// Tags lines as a list: an L, with an LI for each line holding an LBody with the line's
    /// content; a bullet or number that is a piece of its own ("•", "1.", "a)") becomes the LI's
    /// Lbl. Lines are (page, items), so a list can run onto the next page. One undo step.
    /// Returns the L and how many content objects were tagged.
    pub fn tag_list(&mut self, lines: &[(usize, Vec<usize>)], target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        // each line's bullet or number (when it is a piece of its own) and the rest, worked out
        // first: tagging doesn't change which item is which
        let text = |page: usize, i: usize| self.content.get(page).and_then(|pc| pc.items.get(i)).map(|it| it.text.clone()).unwrap_or_default();
        let lines: Vec<(usize, Option<usize>, Vec<usize>)> = lines
            .iter()
            .map(|(p, l)| (*p, l.iter().copied().filter(|i| !text(*p, *i).trim().is_empty()).collect::<Vec<_>>()))
            .filter(|(_, l)| !l.is_empty())
            .map(|(p, l)| match l.split_first() {
                Some((first, rest)) if !rest.is_empty() && is_list_label(&text(p, *first)) => (p, Some(*first), rest.to_vec()),
                _ => (p, None, l),
            })
            .collect();
        if lines.is_empty() {
            return Err(NOTHING_TO_TAG.into());
        }
        let marks: Vec<crate::lists::Marker> = lines.iter().filter_map(|(p, l, _)| l.map(|l| text(*p, l))).filter_map(|t| crate::lists::marker(t.trim())).collect();
        self.snapshot();
        let tgt = match target {
            Some(t) => Some(t),
            None => self.document_root(),
        };
        let p = if target.is_none() { InsertPos::Inside } else { pos };
        let list = self.insert_inner(tgt, p, "L");
        if let Some(first) = marks.first() {
            self.set_attr_inner(list, "List", "ListNumbering", Some(name_obj(first.numbering(marks.get(1)))));
        }
        let mut count = 0;
        for (page, lbl, body) in &lines {
            let li = self.insert_inner(Some(list), InsertPos::Inside, "LI");
            if let Some(l) = lbl {
                count += self.tag_items_inner(*page, &[*l], "Lbl", false, Some(li), InsertPos::Inside).map(|r| r.1).unwrap_or(0);
            }
            count += self.tag_items_inner(*page, body, "LBody", false, Some(li), InsertPos::Inside).map(|r| r.1).unwrap_or(0);
        }
        self.refresh_content();
        self.touched();
        Ok((Some(list), count))
    }

    /// Splits the TJ operators of a page's own content at gaps of `gap` thousandths of the text's
    /// size or more (1000: a letter's height, as LaTeX writes the gap between a table's columns:
    /// a number of -1000 or less between two strings), so the text on each side is a piece of its own. `only`: the page's items to split
    /// (None: all). Returns what `split_text` does.
    pub(crate) fn split_wide_text(&mut self, page: usize, only: Option<&HashSet<usize>>, gap: f64) -> Option<Vec<Vec<usize>>> {
        let pc = self.content.get(page)?;
        let ops = lopdf::content::Content::decode(&self.doc.get_page_content(self.pages[page])).ok()?.operations;
        let mut cuts: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
        for (i, it) in pc.items.iter().enumerate() {
            if it.kind != content::Kind::Text || only.is_some_and(|s| !s.contains(&i)) {
                continue;
            }
            let Some((o, _)) = it.ops else { continue };
            let Some(Object::Array(v)) = ops.get(o).filter(|op| op.operator == "TJ").and_then(|op| op.operands.first()) else { continue };
            // before each wide gap with a string on both sides
            let is_str = |x: &Object| matches!(x, Object::String(..));
            let at: Vec<(usize, usize)> = (1..v.len()).filter(|j| num_of(&v[*j]).is_some_and(|n| n <= -gap) && v[..*j].iter().any(is_str) && v[*j + 1..].iter().any(is_str)).map(|j| (j, 0)).collect();
            if !at.is_empty() {
                cuts.insert(o, at);
            }
        }
        self.split_text(page, &cuts)
    }

    /// Cuts text-showing operators of a page's own content in two or more, so each part is a
    /// piece of its own. `cuts`: for an operator, the places to cut before, in order: a string or
    /// number (its place in the TJ's array, 0 for the other operators) and a character code in it
    /// (0: before all of it). What the page shows doesn't change: each part goes on where the
    /// one before ended. Returns, for each item as it was, the items it is now (the page is read
    /// again); None when nothing was split.
    pub(crate) fn split_text(&mut self, page: usize, cuts: &HashMap<usize, Vec<(usize, usize)>>) -> Option<Vec<Vec<usize>>> {
        use lopdf::content::{Content, Operation};
        if cuts.is_empty() {
            return None;
        }
        let pc = self.content.get(page)?.clone();
        let page_id = self.pages[page];
        let ops = Content::decode(&self.doc.get_page_content(page_id)).ok()?.operations;
        // how many bytes a character code takes, for each operator to cut
        let resources = content::page_resources(&self.doc, page_id);
        let fonts = get_dict(&self.doc, &resources, b"Font").cloned().unwrap_or_default();
        let two_byte = |name: &str| get_dict(&self.doc, &fonts, name.as_bytes()).is_some_and(|f| get_name(&self.doc, f, b"Subtype").as_deref() == Some("Type0"));
        let mut width = 1;
        let mut out: Vec<Operation> = Vec::with_capacity(ops.len() + cuts.len());
        let mut parts_of: HashMap<usize, usize> = HashMap::new();
        for (k, mut op) in ops.into_iter().enumerate() {
            if op.operator == "Tf" {
                width = if op.operands.first().and_then(name_of).is_some_and(|n| two_byte(&n)) { 2 } else { 1 };
            }
            let Some(at) = cuts.get(&k) else {
                out.push(op);
                continue;
            };
            let array: Vec<Object> = match op.operands.last() {
                Some(Object::Array(v)) if op.operator == "TJ" => v.clone(),
                Some(s @ Object::String(..)) => vec![s.clone()],
                _ => vec![],
            };
            let mut parts: Vec<Vec<Object>> = vec![vec![]];
            for (j, o) in array.into_iter().enumerate() {
                if at.contains(&(j, 0)) && !parts[parts.len() - 1].is_empty() {
                    parts.push(vec![]);
                }
                let inside: Vec<usize> = at.iter().filter(|c| c.0 == j && c.1 > 0).map(|c| c.1 * width).collect();
                match o {
                    Object::String(bytes, format) if !inside.is_empty() => {
                        let mut from = 0;
                        for to in inside.into_iter().filter(|b| *b < bytes.len()) {
                            parts.last_mut()?.push(Object::String(bytes[from..to].to_vec(), format.clone()));
                            parts.push(vec![]);
                            from = to;
                        }
                        parts.last_mut()?.push(Object::String(bytes[from..].to_vec(), format));
                    }
                    o => parts.last_mut()?.push(o),
                }
            }
            if parts.len() < 2 {
                out.push(op);
                continue;
            }
            parts_of.insert(k, parts.len());
            for (n, part) in parts.into_iter().enumerate() {
                // ' and " also go to the next line: the first part keeps doing that
                match (n, part.first().cloned()) {
                    (0, Some(first)) if op.operator != "TJ" => {
                        if let Some(l) = op.operands.last_mut() {
                            *l = first;
                        }
                        out.push(op.clone());
                    }
                    _ => out.push(Operation::new("TJ", vec![Object::Array(part)])),
                }
            }
        }
        if parts_of.is_empty() {
            return None;
        }
        let old = (self.doc.get_dictionary(page_id).ok()?.get(b"Contents").ok()?.clone(), pc.items.len());
        let bytes = (Content { operations: out }).encode().ok()?;
        let mut st = Stream::new(Dictionary::new(), bytes);
        let _ = st.compress();
        let sid = self.doc.add_object(Object::Stream(st));
        if let Ok(pd) = self.doc.get_dictionary_mut(page_id) {
            pd.set("Contents", Object::Reference(sid));
        }
        let again = content::analyze_page(&self.doc, page_id);
        // each old item, and the pieces it was cut into
        let mut map: Vec<Vec<usize>> = Vec::with_capacity(old.1);
        let mut next = 0;
        for it in &pc.items {
            let n = match it.ops {
                Some((o, _)) if it.kind == content::Kind::Text => parts_of.get(&o).copied().unwrap_or(1),
                _ => 1,
            };
            map.push((next..next + n).collect());
            next += n;
        }
        if next != again.items.len() {
            // the pieces didn't come out as counted: put the page back as it was
            if let Ok(pd) = self.doc.get_dictionary_mut(page_id) {
                pd.set("Contents", old.0);
            }
            return None;
        }
        self.content[page] = again;
        self.content_changed = true;
        self.render_dirty = true;
        self.dirty = true;
        Some(map)
    }

    /// Tags rows of cells as a table: a Table with a TR for each row and a TH (with Scope Column)
    /// or TD for each cell, the first row's cells TH when `header`. Rows are (page, cells), each
    /// cell its page items; rows with fewer cells than the widest get empty TDs, so every row
    /// has the same number of columns. One undo step. Returns the Table and how many content
    /// objects were tagged.
    pub fn tag_table(&mut self, rows: &[(usize, Vec<Vec<usize>>)], header: bool, target: Option<ObjectId>, pos: InsertPos) -> Result<(Option<ObjectId>, usize), String> {
        let rows: Vec<&(usize, Vec<Vec<usize>>)> = rows.iter().filter(|(_, cells)| cells.iter().any(|c| !c.is_empty())).collect();
        if rows.is_empty() {
            return Err(NOTHING_TO_TAG.into());
        }
        let width = rows.iter().map(|(_, c)| c.len()).max().unwrap_or(0);
        self.snapshot();
        let tgt = match target {
            Some(t) => Some(t),
            None => self.document_root(),
        };
        let p = if target.is_none() { InsertPos::Inside } else { pos };
        let table = self.insert_inner(tgt, p, "Table");
        let mut count = 0;
        for (r, (page, cells)) in rows.iter().enumerate() {
            let tr = self.insert_inner(Some(table), InsertPos::Inside, "TR");
            for k in 0..width {
                let th = header && r == 0;
                let items = cells.get(k).cloned().unwrap_or_default();
                let cell = match self.tag_items_inner(*page, &items, if th { "TH" } else { "TD" }, false, Some(tr), InsertPos::Inside) {
                    Ok((Some(c), n)) => {
                        count += n;
                        c
                    }
                    // an empty cell (or nothing taggable in it) keeps its place in the row
                    _ => self.insert_inner(Some(tr), InsertPos::Inside, if th { "TH" } else { "TD" }),
                };
                if th {
                    self.set_attr_inner(cell, "Table", "Scope", Some(name_obj("Column")));
                }
            }
        }
        if let Ok(t) = self.doc.get_dictionary_mut(table) {
            t.set("Pg", Object::Reference(self.pages[rows[0].0]));
        }
        self.refresh_content();
        self.touched();
        Ok((Some(table), count))
    }

    /// The element that holds the whole document, to add new elements at its end: the single
    /// grouping element at the top (Document, Part, Sect…), or a new Document when there are no
    /// tags yet. None when the top holds other elements: new ones then go at the top too.
    pub(crate) fn document_root(&mut self) -> Option<ObjectId> {
        match self.tree.roots.first() {
            None => {
                // insert_inner reads the tree again
                Some(self.insert_inner(None, InsertPos::Inside, "Document"))
            }
            Some(r) if crate::checks::GROUPING_TYPES.contains(&self.tree.nodes[r].role()) => Some(*r),
            Some(_) => None,
        }
    }

    // ----- parent tree -----

    /// Rebuilds the structural parent tree (and page StructParents / annotation StructParent
    /// keys) from the logical structure, so every marked content and annotation points back to
    /// the element that owns it.
    pub fn rebuild_parent_tree(&mut self) {
        let Some(root) = self.tree.root else { return };
        let mut page_mcids: BTreeMap<usize, BTreeMap<i64, ObjectId>> = BTreeMap::new();
        let mut stream_mcids: BTreeMap<ObjectId, BTreeMap<i64, ObjectId>> = BTreeMap::new();
        let mut objrs: Vec<(ObjectId, ObjectId)> = vec![];
        for id in &self.tree.order {
            let n = &self.tree.nodes[id];
            for k in &n.kids {
                match k {
                    Kid::Mcr { mcid, pg, stm: Some(s), .. } => {
                        let _ = pg;
                        stream_mcids.entry(*s).or_default().insert(*mcid, *id);
                    }
                    Kid::Mcr { mcid, pg, stm: None, .. } => {
                        if let Some(pi) = self.page_of_mcr(n, *pg) {
                            page_mcids.entry(pi).or_default().insert(*mcid, *id);
                        }
                    }
                    Kid::Objr { obj: Some(o), .. } => objrs.push((*o, *id)),
                    _ => {}
                }
            }
        }
        let mut nums: Vec<Object> = vec![];
        let mut key: i64 = 0;
        for (pi, page) in self.pages.clone().into_iter().enumerate() {
            let entry = page_mcids.get(&pi);
            if let Ok(pd) = self.doc.get_dictionary_mut(page) {
                match entry {
                    Some(m) => {
                        pd.set("StructParents", Object::Integer(key));
                        let max = *m.keys().max().unwrap_or(&0);
                        let arr: Vec<Object> = (0..=max.max(0)).map(|i| m.get(&i).map(|r| Object::Reference(*r)).unwrap_or(Object::Null)).collect();
                        nums.push(Object::Integer(key));
                        nums.push(Object::Array(arr));
                        key += 1;
                    }
                    None => {
                        pd.remove(b"StructParents");
                    }
                }
            }
        }
        for (s, m) in stream_mcids {
            if let Ok(Object::Stream(st)) = self.doc.get_object_mut(s) {
                st.dict.set("StructParents", Object::Integer(key));
                let max = *m.keys().max().unwrap_or(&0);
                let arr: Vec<Object> = (0..=max.max(0)).map(|i| m.get(&i).map(|r| Object::Reference(*r)).unwrap_or(Object::Null)).collect();
                nums.push(Object::Integer(key));
                nums.push(Object::Array(arr));
                key += 1;
            }
        }
        for (o, e) in objrs {
            let ok = match self.doc.get_object_mut(o) {
                Ok(Object::Dictionary(d)) => {
                    d.set("StructParent", Object::Integer(key));
                    true
                }
                Ok(Object::Stream(s)) => {
                    s.dict.set("StructParent", Object::Integer(key));
                    true
                }
                _ => false,
            };
            if ok {
                nums.push(Object::Integer(key));
                nums.push(Object::Reference(e));
                key += 1;
            }
        }
        let mut pt = Dictionary::new();
        pt.set("Nums", Object::Array(nums));
        let pt_id = self.doc.add_object(Object::Dictionary(pt));
        if let Ok(d) = self.doc.get_dictionary_mut(root) {
            d.set("ParentTree", Object::Reference(pt_id));
            d.set("ParentTreeNextKey", Object::Integer(key));
        }
        self.dirty = true;
    }

    /// Reads the structural parent tree into key -> value.
    pub fn parent_tree(&self) -> Option<BTreeMap<i64, Object>> {
        let root = self.doc.get_dictionary(self.tree.root?).ok()?;
        let pt = get_dict(&self.doc, root, b"ParentTree")?;
        let mut out = BTreeMap::new();
        let mut stack = vec![pt.clone()];
        let mut guard = 0;
        while let Some(n) = stack.pop() {
            guard += 1;
            if guard > 100000 {
                break;
            }
            if let Some(Object::Array(nums)) = get(&self.doc, &n, b"Nums") {
                for c in nums.chunks(2) {
                    if let (Some(Object::Integer(k)), Some(v)) = (c.first(), c.get(1)) {
                        out.insert(*k, v.clone());
                    }
                }
            }
            if let Some(Object::Array(kids)) = get(&self.doc, &n, b"Kids") {
                for k in kids {
                    if let Object::Dictionary(d) = deref(&self.doc, k) {
                        stack.push(d.clone());
                    }
                }
            }
        }
        Some(out)
    }

    // ----- metadata -----

    pub fn xmp(&self) -> Option<String> {
        let cat = self.catalog();
        match get(&self.doc, &cat, b"Metadata") {
            Some(Object::Stream(s)) => {
                let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                Some(String::from_utf8_lossy(&data).into_owned())
            }
            _ => None,
        }
    }

    pub fn set_xmp(&mut self, xml: &str) {
        let mut d = Dictionary::new();
        d.set("Type", name_obj("Metadata"));
        d.set("Subtype", name_obj("XML"));
        let id = self.doc.add_object(Object::Stream(Stream::new(d, xml.as_bytes().to_vec())));
        if let Some(c) = self.catalog_mut() {
            c.set("Metadata", Object::Reference(id));
        }
        self.dirty = true;
    }

    pub fn title(&self) -> Option<String> {
        self.xmp().and_then(|x| xmp_title(&x))
    }

    pub fn info_title(&self) -> Option<String> {
        let info = ref_of(&self.doc.trailer, b"Info").and_then(|i| self.doc.get_dictionary(i).ok())?;
        get_text(&self.doc, info, b"Title")
    }

    pub fn set_title(&mut self, title: &str) {
        let xml = self.xmp().unwrap_or_else(new_xmp);
        let xml = xmp_set_title(&xml, title);
        self.set_xmp(&xml);
        let info_id = match ref_of(&self.doc.trailer, b"Info") {
            Some(i) => i,
            None => {
                let i = self.doc.add_object(Object::Dictionary(Dictionary::new()));
                self.doc.trailer.set("Info", Object::Reference(i));
                i
            }
        };
        if let Ok(d) = self.doc.get_dictionary_mut(info_id) {
            d.set("Title", text_obj(title));
        }
    }

    pub fn pdfua_part(&self) -> Option<i64> {
        self.xmp().and_then(|x| xmp_pdfua(&x))
    }

    pub fn add_pdfua_identifier(&mut self) {
        let xml = self.xmp().unwrap_or_else(new_xmp);
        if xmp_pdfua(&xml).is_none() {
            let block = "<rdf:Description rdf:about=\"\" xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\"><pdfuaid:part>1</pdfuaid:part></rdf:Description>";
            let xml = insert_description(&xml, block);
            self.set_xmp(&xml);
        }
    }

    pub fn lang(&self) -> Option<String> {
        get_text(&self.doc, &self.catalog(), b"Lang")
    }

    pub fn set_catalog_entry(&mut self, key: &str, val: Option<Object>) {
        if let Some(c) = self.catalog_mut() {
            match val {
                Some(v) => c.set(key, v),
                None => {
                    c.remove(key.as_bytes());
                }
            }
        }
        self.dirty = true;
    }

    pub fn viewer_pref(&self, key: &[u8]) -> Option<Object> {
        let cat = self.catalog();
        let vp = get_dict(&self.doc, &cat, b"ViewerPreferences")?;
        get(&self.doc, vp, key).cloned()
    }

    pub fn set_viewer_pref(&mut self, key: &str, val: Option<Object>) {
        let cat = self.catalog();
        let mut vp = get_dict(&self.doc, &cat, b"ViewerPreferences").cloned().unwrap_or_default();
        match val {
            Some(v) => vp.set(key, v),
            None => {
                vp.remove(key.as_bytes());
            }
        }
        self.set_catalog_entry("ViewerPreferences", if vp.is_empty() { None } else { Some(Object::Dictionary(vp)) });
    }

    // ----- saving -----

    pub fn to_bytes(&mut self) -> Result<Vec<u8>, String> {
        if self.structure_changed && self.tree.root.is_some() {
            self.rebuild_parent_tree();
        }
        self.drop_usage_rights();
        let mut buf = vec![];
        self.doc.save_to(&mut buf).map_err(|e| format!("The document could not be saved due to an error.\n\n{e}"))?;
        Ok(complete_xref(buf))
    }

    /// Takes out the usage rights signature Adobe adds to forms (ISO 32000-1, 12.8.2.3), which
    /// signs the whole file as it was: in a changed file it no longer matches, and Acrobat Reader
    /// then lets nobody fill in the form. A certifying signature (DocMDP) stays.
    fn drop_usage_rights(&mut self) {
        let cat = self.catalog();
        let Some(perms) = get_dict(&self.doc, &cat, b"Perms") else { return };
        let mut perms = perms.clone();
        let rights: Vec<Object> = [&b"UR3"[..], b"UR"].iter().filter_map(|k| perms.remove(k)).collect();
        if rights.is_empty() {
            return;
        }
        // the signature, and the dictionary itself where it is an object of its own
        for id in rights.iter().filter_map(|r| r.as_reference().ok()).chain(ref_of(&cat, b"Perms")) {
            self.doc.objects.remove(&id);
        }
        let val = if perms.is_empty() { None } else { Some(Object::Dictionary(perms)) };
        if let Some(c) = self.catalog_mut() {
            match val {
                Some(v) => c.set("Perms", v),
                None => {
                    c.remove(b"Perms");
                }
            }
        }
    }

    pub fn save(&mut self, path: PathBuf) -> Result<(), String> {
        let buf = self.to_bytes()?;
        std::fs::write(&path, &buf).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "The document cannot be saved in the given location because it is locked or read-only. Please save it under a different name.".to_string()
            } else {
                format!("The document could not be saved due to an error.\n\n{e}")
            }
        })?;
        self.path = Some(path);
        self.made_from = None;
        self.bytes = Arc::new(buf);
        self.dirty = false;
        self.structure_changed = false;
        self.content_changed = false;
        Ok(())
    }
}

/// Lists every object number from 0 up in the file's cross-reference stream, the unused ones as
/// free (ISO 32000-1, 7.5.4 and 7.5.8). lopdf leaves object 0 and the unused numbers out, and
/// readers such as poppler report the missing entry 0. A file with a classic table stays as it is.
fn complete_xref(buf: Vec<u8>) -> Vec<u8> {
    complete_xref_stream(&buf).unwrap_or(buf)
}

fn complete_xref_stream(buf: &[u8]) -> Option<Vec<u8>> {
    const ENTRY: usize = 7; // lopdf writes /W[1 4 2]
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let tail = &buf[buf.len().saturating_sub(64)..];
    let tail = &tail[find(tail, b"startxref")?..];
    let start: usize = std::str::from_utf8(tail).ok()?.split_whitespace().nth(1)?.parse().ok()?;
    let xref = buf.get(start..)?;
    let index_at = find(xref, b"/Index[")?;
    let index_end = index_at + find(&xref[index_at..], b"]")? + 1;
    let index: Vec<usize> = std::str::from_utf8(&xref[index_at + 7..index_end - 1]).ok()?.split_whitespace().map(|n| n.parse().ok()).collect::<Option<_>>()?;
    find(xref, b"/W[1 4 2]")?;

    let used: usize = index.chunks(2).map(|c| c.get(1).copied().unwrap_or(0)).sum();
    let old_length = format!("/Length {}", used * ENTRY);
    let length_at = find(xref, old_length.as_bytes())?;
    let data_at = find(xref, b"stream\n")? + 7;
    let data = xref.get(data_at..data_at + used * ENTRY)?;

    let size = index.chunks(2).map(|c| c.iter().sum::<usize>()).max()?;
    let mut entries: Vec<Option<&[u8]>> = vec![None; size];
    let numbers = index.chunks(2).flat_map(|c| c[0]..c.iter().sum());
    for (number, entry) in numbers.zip(data.chunks(ENTRY)) {
        entries[number] = Some(entry);
    }
    // each free entry names the next free object, the last one object 0
    let mut full = vec![0; size * ENTRY];
    let mut next_free = 0u32;
    for (number, entry) in entries.iter().enumerate().rev() {
        let out = &mut full[number * ENTRY..][..ENTRY];
        match entry {
            Some(e) if number > 0 => out.copy_from_slice(e),
            _ => {
                out[1..5].copy_from_slice(&next_free.to_be_bytes());
                if number == 0 {
                    out[5..].copy_from_slice(&u16::MAX.to_be_bytes());
                }
                next_free = number as u32;
            }
        }
    }

    let mut parts = [(index_at, index_end, format!("/Index[0 {size}]")), (length_at, length_at + old_length.len(), format!("/Length {}", full.len()))];
    parts.sort();
    let mut out = buf[..start].to_vec();
    let mut at = 0;
    for (from, to, text) in parts {
        out.extend(&xref[at..from]);
        out.extend(text.as_bytes());
        at = to;
    }
    out.extend(&xref[at..data_at]);
    out.extend(full);
    out.extend(&xref[data_at + data.len()..]);
    Some(out)
}

pub fn is_elem(doc: &Document, id: ObjectId) -> bool {
    match doc.get_dictionary(id) {
        Ok(d) => {
            let ty = d.get_type().ok();
            !(matches!(ty, Some(b"MCR") | Some(b"OBJR")) || (!d.has(b"S") && (d.has(b"MCID") || d.has(b"Obj"))))
        }
        Err(_) => false,
    }
}

fn parse_kid(doc: &Document, k: &Object) -> Kid {
    match k {
        Object::Integer(m) => Kid::Mcr { mcid: *m, pg: None, stm: None, type_ok: true, type_missing: false },
        Object::Reference(id) if is_elem(doc, *id) => Kid::Elem(*id),
        other => {
            let d = match deref(doc, other) {
                Object::Dictionary(d) => d.clone(),
                _ => return Kid::BadMcr,
            };
            let ty = d.get(b"Type").ok().and_then(name_of);
            if d.has(b"Obj") || ty.as_deref() == Some("OBJR") {
                Kid::Objr {
                    obj: ref_of(&d, b"Obj"),
                    pg: ref_of(&d, b"Pg"),
                    type_ok: ty.as_deref().map(|t| t == "OBJR").unwrap_or(true),
                    type_missing: ty.is_none(),
                }
            } else {
                match get_int(doc, &d, b"MCID") {
                    Some(m) => Kid::Mcr {
                        mcid: m,
                        pg: ref_of(&d, b"Pg"),
                        stm: ref_of(&d, b"Stm"),
                        type_ok: ty.as_deref().map(|t| t == "MCR").unwrap_or(true),
                        type_missing: ty.is_none(),
                    },
                    None => Kid::BadMcr,
                }
            }
        }
    }
}

// ----- XMP helpers -----

pub fn new_xmp() -> String {
    "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>".to_string()
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn xmp_title(x: &str) -> Option<String> {
    let start = x.find("<dc:title")?;
    let end = x[start..].find("</dc:title>")? + start;
    let inner = &x[start..end];
    let li = inner.find("<rdf:li")?;
    let gt = inner[li..].find('>')? + li + 1;
    if inner[li..gt].ends_with("/>") {
        return None;
    }
    let close = inner[gt..].find("</rdf:li>")? + gt;
    let t = xml_unescape(inner[gt..close].trim());
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

fn insert_description(x: &str, block: &str) -> String {
    match x.rfind("</rdf:RDF>") {
        Some(i) => format!("{}{}\n{}", &x[..i], block, &x[i..]),
        None => {
            let base = new_xmp();
            let i = base.rfind("</rdf:RDF>").unwrap();
            format!("{}{}\n{}", &base[..i], block, &base[i..])
        }
    }
}

pub fn xmp_set_title(x: &str, title: &str) -> String {
    let alt = format!("<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>", xml_escape(title));
    if let Some(start) = x.find("<dc:title") {
        if let Some(e) = x[start..].find("</dc:title>") {
            let end = start + e + "</dc:title>".len();
            return format!("{}{}{}", &x[..start], alt, &x[end..]);
        }
        if let Some(e) = x[start..].find("/>") {
            let end = start + e + 2;
            return format!("{}{}{}", &x[..start], alt, &x[end..]);
        }
    }
    let block = format!("<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{alt}</rdf:Description>");
    insert_description(x, &block)
}

pub fn xmp_pdfua(x: &str) -> Option<i64> {
    let i = x.find("pdfuaid:part")?;
    let rest = &x[i + "pdfuaid:part".len()..];
    let digits: String = rest.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}
