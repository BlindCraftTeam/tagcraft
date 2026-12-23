//! Accessibility checker: PDF/UA (ISO 14289-1 / Matterhorn Protocol style checks), WCAG
//! criteria derived from them, and extra quality checks. Every finding points at the element
//! or page it concerns so the person can jump to it.

use crate::content::Kind;
use crate::model::{Kid, PdfDoc};
use crate::util::*;
use lopdf::{Dictionary, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Sev {
    Fail,
    Warn,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum CheckSet {
    PdfUa,
    Wcag,
    Quality,
}

impl CheckSet {
    pub fn label(&self) -> &'static str {
        match self {
            CheckSet::PdfUa => "PDF/UA",
            CheckSet::Wcag => "WCAG",
            CheckSet::Quality => "Quality",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub set: CheckSet,
    pub group: String,
    pub check: &'static str,
    pub sev: Sev,
    pub msg: String,
    pub stype: String,
    pub elem: Option<ObjectId>,
    pub page: Option<usize>,
    /// Running number of a finding reported once per object (several may share a message,
    /// element and page); 0 for the others.
    pub nth: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Summary {
    Passed,
    Warnings,
    Errors,
    NoTags,
    ParseErrors,
}

impl Summary {
    pub fn text(&self) -> &'static str {
        match self {
            Summary::Passed => "This PDF is technically accessible.",
            Summary::Warnings => "This PDF contains warnings: potential accessibility problems.",
            Summary::Errors => "This PDF contains errors: only partially accessible.",
            Summary::NoTags => "This PDF is not tagged: not accessible at all.",
            Summary::ParseErrors => "This PDF is corrupt: unusable.",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Options {
    pub pdfua: bool,
    pub wcag: bool,
    pub quality: bool,
    /// WCAG "With Contrast": run the text contrast check.
    pub contrast: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { pdfua: true, wcag: true, quality: true, contrast: true }
    }
}

#[derive(Clone)]
pub struct Report {
    pub issues: Vec<Issue>,
    /// Every check that ran: (set, group, check caption). Read by the behaviour checks.
    #[cfg_attr(not(test), allow(dead_code))]
    pub ran: Vec<(CheckSet, String, &'static str)>,
    pub summary: Summary,
}

/// Share of the page height at the top and bottom treated as header/footer area by the
/// artifacted-body-text check.
pub const ARTIFACT_MARGIN: f64 = 0.15;

/// Parents that make most elements invalid (tag set S8wNNoVUqaF, read by MRLdncY9v3x).
const CONTAINER: &[&str] = &["TOC", "Table", "TR", "THead", "TBody", "TFoot", "L", "Ruby", "Warichu"];
/// Parents that make an element possibly inappropriate (tag set H36NNIb7vMT, eMpdnZa69KL).
const HEADING_OR_P: &[&str] = &["H", "H1", "H2", "H3", "H4", "H5", "H6", "P"];
/// Tags checked by the inline-type rule class.
const INLINE_TYPES: &[&str] = &["Span", "Link", "Quote", "Code", "Note", "Reference", "BibEntry", "Annot", "Ruby", "Warichu", "Figure", "Formula", "Form"];
/// Grouping parents (tag set LjiNN2kw7S3, luxdnrGKKwo).
pub const GROUPING_TYPES: &[&str] = &["Document", "Part", "Art", "Sect", "Div", "BlockQuote", "Caption", "Index", "NonStruct", "Private"];
/// Inline parents (tag set QDQNNsWMbZT, HrednVqMABL): block elements there need Placement=Block.
const INLINE: &[&str] = &["Span", "Quote", "Note", "Reference", "BibEntry", "Code", "Link", "Annot", "Ruby", "Warichu", "RB", "RT", "RP", "WT", "WP"];
const HEADINGS: &[&str] = &["H", "H1", "H2", "H3", "H4", "H5", "H6"];

fn hlevel(t: &str) -> Option<u32> {
    t.strip_prefix('H').and_then(|n| n.parse().ok()).filter(|n| (1..=6).contains(n))
}

/// WCAG success criterion each PDF/UA check feeds.
fn wcag_of(check: &str) -> &'static str {
    match check {
        "Alternative text for figures" | "Alternative text for formulas" | "Alternative description for annotations" => "1.1.1 Non-text Content",
        "Title in metadata" | "DisplayDocTitle" => "2.4.2 Page Titled",
        "Tab order" => "2.4.3 Focus Order",
        "Document language" => "3.1.1 Language of Page",
        "Natural language of text" | "Natural language of alternative descriptions" => "3.1.2 Language of Parts",
        "Widget annotations in Form elements" | "Form fields" | "Link annotations in Link elements" => "4.1.2 Name, Role, Value",
        "PDF syntax" | "Corrupt structure elements" | "Parent keys" | "Structural parent tree" => "4.1.1 Parsing",
        _ => "1.3.1 Info and Relationships",
    }
}

struct Ctx<'a> {
    d: &'a PdfDoc,
    issues: Vec<Issue>,
    ran: Vec<(CheckSet, String, &'static str)>,
}

impl<'a> Ctx<'a> {
    fn ran(&mut self, set: CheckSet, group: &str, check: &'static str) {
        if !self.ran.iter().any(|(s, g, c)| *s == set && g == group && *c == check) {
            self.ran.push((set, group.to_string(), check));
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, set: CheckSet, group: &str, check: &'static str, sev: Sev, msg: impl Into<String>, elem: Option<ObjectId>, page: Option<usize>) {
        self.ran(set, group, check);
        let stype = elem.and_then(|e| self.d.tree.nodes.get(&e)).map(|n| n.s.clone()).unwrap_or_default();
        let page = page.or_else(|| elem.and_then(|e| self.d.first_page_of(e)));
        self.issues.push(Issue { set, group: group.to_string(), check, sev, msg: msg.into(), stype, elem, page, nth: 0 });
    }
    /// A finding reported once per object: kept even when another has the same message.
    fn ua_each(&mut self, group: &str, check: &'static str, sev: Sev, msg: impl Into<String>, elem: Option<ObjectId>, page: Option<usize>) {
        self.add(CheckSet::PdfUa, group, check, sev, msg, elem, page);
        let n = self.issues.len() as u32;
        if let Some(last) = self.issues.last_mut() {
            last.nth = n;
        }
    }
    fn ua(&mut self, group: &str, check: &'static str, sev: Sev, msg: impl Into<String>, elem: Option<ObjectId>, page: Option<usize>) {
        self.add(CheckSet::PdfUa, group, check, sev, msg, elem, page);
    }
    fn q_each(&mut self, group: &str, check: &'static str, sev: Sev, msg: impl Into<String>, elem: Option<ObjectId>, page: Option<usize>) {
        self.add(CheckSet::Quality, group, check, sev, msg, elem, page);
        let n = self.issues.len() as u32;
        if let Some(last) = self.issues.last_mut() {
            last.nth = n;
        }
    }
    fn q(&mut self, group: &str, check: &'static str, sev: Sev, msg: impl Into<String>, elem: Option<ObjectId>, page: Option<usize>) {
        self.add(CheckSet::Quality, group, check, sev, msg, elem, page);
    }
}

pub fn run(d: &PdfDoc, opt: Options) -> Report {
    let mut c = Ctx { d, issues: vec![], ran: vec![] };
    let doc = &d.doc;
    let cat = d.catalog();
    let tree = &d.tree;
    let role = |id: &ObjectId| tree.nodes.get(id).map(|n| n.role().to_string()).unwrap_or_default();

    // ---------- Basic requirements ----------
    let g = "Basic requirements";
    c.ran(CheckSet::PdfUa, g, "PDF syntax");
    for (i, pc) in d.content.iter().enumerate() {
        if pc.parse_error {
            c.ua(g, "PDF syntax", Sev::Fail, "Error while parsing the PDF document (content stream)", None, Some(i));
        }
    }
    c.ran(CheckSet::PdfUa, g, "Tagged PDF");
    let marked = get_dict(doc, &cat, b"MarkInfo").and_then(|m| get_bool(doc, m, b"Marked")).unwrap_or(false);
    if !marked {
        c.ua(g, "Tagged PDF", Sev::Fail, "Document is not marked as tagged", None, None);
    }
    if get_dict(doc, &cat, b"MarkInfo").and_then(|m| get_bool(doc, m, b"Suspects")).unwrap_or(false) {
        c.ua(g, "Tagged PDF", Sev::Fail, "\"Suspects\" entry is set", None, None);
    }
    c.ran(CheckSet::PdfUa, g, "Security settings");
    if let Some(enc) = get_dict(doc, &d.doc.trailer, b"Encrypt") {
        if let Some(p) = get_int(doc, enc, b"P") {
            if p & 512 == 0 {
                c.ua(g, "Security settings", Sev::Fail, "Security settings block assistive technologies from accessing the document's content", None, None);
            }
        }
    }
    c.ran(CheckSet::PdfUa, g, "PDF/UA identifier");
    if d.pdfua_part().is_none() {
        c.ua(g, "PDF/UA identifier", Sev::Fail, "PDF/UA identifier missing", None, None);
    }
    c.ran(CheckSet::PdfUa, g, "Dynamic XFA");
    if let Some(af) = get_dict(doc, &cat, b"AcroForm") {
        if af.has(b"XFA") && get_bool(doc, &cat, b"NeedsRendering").unwrap_or(false) {
            c.ua(g, "Dynamic XFA", Sev::Fail, "PDF contains a dynamic XFA form", None, None);
        }
    }

    // ---------- Metadata and settings ----------
    let g = "Metadata and Settings";
    c.ran(CheckSet::PdfUa, g, "Title in metadata");
    let xmp = d.xmp();
    if xmp.is_none() {
        c.ua(g, "Title in metadata", Sev::Fail, "XMP metadata missing in document", None, None);
    }
    let title = d.title();
    if title.is_none() {
        c.ua(g, "Title in metadata", Sev::Fail, "Title missing in document's XMP metadata", None, None);
    }
    c.ran(CheckSet::PdfUa, g, "DisplayDocTitle");
    let ddt = get_dict(doc, &cat, b"ViewerPreferences").and_then(|v| get_bool(doc, v, b"DisplayDocTitle")).unwrap_or(false);
    if !ddt {
        c.ua(g, "DisplayDocTitle", Sev::Fail, "\"DisplayDocTitle\" entry is not set", None, None);
    }
    c.ran(CheckSet::PdfUa, g, "Document language");
    // Document language
    match d.lang() {
        // no Lang entry, or an empty one: reported as a syntax error
        None => c.ua(g, "Document language", Sev::Fail, "Document language metadata contains a syntax error", None, None),
        Some(l) if l.trim().is_empty() => c.ua(g, "Document language", Sev::Fail, "Document language metadata contains a syntax error", None, None),
        Some(l) => {
            let first = l.split('-').next().unwrap_or("").to_string();
            let syntax = !first.is_empty() && first.len() <= 8 && first.chars().all(|c| c.is_ascii_alphabetic())
                && l.split('-').skip(1).all(|p| !p.is_empty() && p.len() <= 8 && p.chars().all(|c| c.is_ascii_alphanumeric()));
            let lower = first.to_ascii_lowercase();
            if !syntax {
                c.ua(g, "Document language", Sev::Fail, format!("Document language metadata contains a syntax error ({l})"), None, None);
            } else if lower == "i" {
                c.ua(g, "Document language", Sev::Warn, "IANA-defined registrations are not recommended for document language metadata", None, None);
            } else if lower == "x" {
                c.ua(g, "Document language", Sev::Fail, "Private use subtags are not allowed for document language metadata", None, None);
            } else {
                let known = match lower.len() {
                    2 => crate::langcodes::ISO639_1.binary_search(&lower.as_str()).is_ok(),
                    3 => crate::langcodes::ISO639_2.binary_search(&lower.as_str()).is_ok() || crate::langcodes::ISO639_3.binary_search(&lower.as_str()).is_ok(),
                    _ => false,
                };
                if !known {
                    c.ua(g, "Document language", Sev::Fail, format!("Document language metadata primary subtag is unknown ({first})"), None, None);
                }
            }
        }
    }

    // ---------- Optional content / embedded files ----------
    let g = "Optional Content";
    c.ran(CheckSet::PdfUa, g, "Optional content configurations");
    if let Some(ocp) = get_dict(doc, &cat, b"OCProperties") {
        let configs: Vec<Object> = get(doc, ocp, b"Configs").map(|o| as_list(doc, o)).unwrap_or_default();
        let mut all: Vec<Dictionary> = vec![];
        if let Some(dd) = get_dict(doc, ocp, b"D") {
            all.push(dd.clone());
        }
        for o in &configs {
            if let Object::Dictionary(cd) = deref(doc, o) {
                all.push(cd.clone());
            }
        }
        for cd in &all {
            if !configs.is_empty() && get_text(doc, cd, b"Name").map(|n| n.is_empty()).unwrap_or(true) {
                c.ua(g, "Optional content configurations", Sev::Fail, "Optional content configuration has no name though non-default configurations are present", None, None);
            }
            if cd.has(b"AS") {
                c.ua(g, "Optional content configurations", Sev::Fail, "Optional content configuration contains an AS key", None, None);
            }
        }
    }
    let g = "Embedded Files";
    c.ran(CheckSet::PdfUa, g, "File specifications");
    let mut filespecs: Vec<Dictionary> = vec![];
    if let Some(names) = get_dict(doc, &cat, b"Names") {
        if let Some(ef) = get_dict(doc, names, b"EmbeddedFiles") {
            collect_name_tree_values(doc, ef, &mut |o| {
                if let Object::Dictionary(fs) = deref(doc, o) {
                    filespecs.push(fs.clone());
                }
            });
        }
    }

    // ---------- Structure ----------
    let has_tree = tree.root.is_some();
    let g = "Structure tree";
    c.ran(CheckSet::PdfUa, g, "Structure tree present");
    // a missing tree is filed under the tagging checks, not here
    let _ = has_tree;
    c.ran(CheckSet::PdfUa, g, "Corrupt structure elements");
    c.ran(CheckSet::PdfUa, g, "Parent keys");
    c.ran(CheckSet::PdfUa, g, "Root element");
    if tree.root_content_kids > 0 {
        c.ua(g, "Corrupt structure elements", Sev::Fail, "Content found directly below the structure tree root", None, None);
    }
    for &r in &tree.roots {
        let t = role(&r);
        if t != "Document" {
            c.ua(g, "Root element", Sev::Warn, format!("\"{t}\" structure element used as root element"), Some(r), None);
        }
    }
    for id in &tree.order {
        let n = &tree.nodes[id];
        if !n.type_ok {
            c.ua(g, "Corrupt structure elements", Sev::Fail, "Type of structure element is not \"StructElem\"", Some(*id), None);
        }
        if n.s_missing {
            c.ua(g, "Corrupt structure elements", Sev::Fail, "Structure type missing in structure element", Some(*id), None);
        }
        for k in &n.kids {
            match k {
                Kid::Mcr { type_ok: false, .. } => c.ua(g, "Corrupt structure elements", Sev::Fail, "Type of marked content reference is not \"MCR\"", Some(*id), None),
                Kid::Mcr { type_missing: true, pg: Some(_), .. } => c.ua(g, "Corrupt structure elements", Sev::Fail, "Type missing in marked content reference", Some(*id), None),
                Kid::Objr { type_ok: false, .. } => c.ua(g, "Corrupt structure elements", Sev::Fail, "Type of object reference is not \"OBJR\"", Some(*id), None),
                Kid::Objr { type_missing: true, .. } => c.ua(g, "Corrupt structure elements", Sev::Fail, "Type missing in object reference", Some(*id), None),
                Kid::Objr { obj: None, .. } => c.ua(g, "Corrupt structure elements", Sev::Fail, "Object missing in object reference", Some(*id), None),
                Kid::BadMcr => c.ua(g, "Corrupt structure elements", Sev::Fail, "MCID missing in marked content reference", Some(*id), None),
                _ => {}
            }
        }
        let expected = n.parent.or(tree.root);
        match n.p_key {
            None => c.ua(g, "Parent keys", Sev::Fail, "Structure element has no parent", Some(*id), None),
            Some(p) if Some(p) != expected => c.ua(g, "Parent keys", Sev::Fail, "Structure element refers to a different parent than the actual parent", Some(*id), None),
            _ => {}
        }
        if n.parent.is_some() && role(id) == "Document" {
            c.ua(g, "Root element", Sev::Warn, "\"Document\" structure element found which is not a root element", Some(*id), None);
        }
    }

    // Parent tree
    let g = "Structure tree";
    c.ran(CheckSet::PdfUa, g, "Structural parent tree");
    let mut owner: HashMap<(usize, Option<ObjectId>, i64), ObjectId> = HashMap::new();
    let mut annot_owner: HashMap<ObjectId, ObjectId> = HashMap::new();
    for id in &tree.order {
        let n = &tree.nodes[id];
        for k in &n.kids {
            match k {
                Kid::Mcr { mcid, pg, stm, .. } => {
                    if let Some(pi) = d.page_of_mcr(n, *pg) {
                        owner.insert((pi, *stm, *mcid), *id);
                    }
                }
                Kid::Objr { obj: Some(o), .. } => {
                    annot_owner.insert(*o, *id);
                }
                _ => {}
            }
        }
    }
    let any_mcid = d.content.iter().any(|p| !p.declared.is_empty());
    if has_tree {
        match d.parent_tree() {
            None => {
                if any_mcid || !annot_owner.is_empty() {
                    c.ua(g, "Structural parent tree", Sev::Fail, "Structural parent tree not found", None, None);
                }
            }
            Some(pt) => {
                for (pi, page) in d.pages.iter().enumerate() {
                    let pd = doc.get_dictionary(*page).ok();
                    let sp = pd.and_then(|p| get_int(doc, p, b"StructParents"));
                    let page_mcids: Vec<i64> = d.content[pi].declared.iter().filter(|(s, _)| s.is_none()).map(|(_, m)| *m).collect();
                    if page_mcids.is_empty() {
                        continue;
                    }
                    let Some(sp) = sp else {
                        c.ua(g, "Structural parent tree", Sev::Fail, "\"StructParents\" key missing in page", None, Some(pi));
                        continue;
                    };
                    let Some(entry) = pt.get(&sp) else {
                        c.ua(g, "Structural parent tree", Sev::Fail, "Entry for given \"StructParents\" not found", None, Some(pi));
                        continue;
                    };
                    let arr = as_list(doc, entry);
                    let mut missing = 0;
                    let mut inconsistent = 0;
                    for m in page_mcids {
                        let v = arr.get(m as usize).cloned().unwrap_or(Object::Null);
                        match (v, owner.get(&(pi, None, m))) {
                            (Object::Reference(r), Some(o)) if r != *o => inconsistent += 1,
                            (Object::Reference(_), _) => {}
                            (_, Some(_)) => missing += 1,
                            _ => {}
                        }
                    }
                    if missing > 0 {
                        c.ua(g, "Structural parent tree", Sev::Fail, format!("Entry for given \"MCID\" missing ({missing})"), None, Some(pi));
                    }
                    if inconsistent > 0 {
                        c.ua(g, "Structural parent tree", Sev::Fail, format!("Inconsistent entry found ({inconsistent})"), None, Some(pi));
                    }
                }
                for (a, e) in &annot_owner {
                    if let Ok(ad) = doc.get_dictionary(*a) {
                        match get_int(doc, ad, b"StructParent") {
                            None => c.ua(g, "Structural parent tree", Sev::Fail, "\"StructParent\" entry missing in annotation", Some(*e), None),
                            Some(k) => {
                                if !matches!(pt.get(&k), Some(Object::Reference(r)) if r == e) {
                                    c.ua(g, "Structural parent tree", Sev::Fail, "Invalid entry in structural parent tree", Some(*e), None);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Role mapping
    let g = "Role mapping";
    c.ran(CheckSet::PdfUa, g, "Role mapping");
    let used: HashSet<String> = tree.nodes.values().map(|n| n.s.clone()).collect();
    for (a, b) in &tree.role_map {
        if crate::model::is_standard(a) && a != b {
            c.ua(g, "Role mapping", Sev::Fail, format!("Standard structure type \"{a}\" is remapped to \"{b}\""), None, None);
        }
    }
    let mut used: Vec<String> = used.into_iter().collect();
    used.sort();
    for s in &used {
        if s.is_empty() || crate::model::is_standard(s) {
            continue;
        }
        let mut cur = s.clone();
        let mut seen = HashSet::new();
        let mut result = "unmapped";
        while let Some((_, b)) = tree.role_map.iter().find(|(a, _)| *a == cur) {
            if !seen.insert(cur.clone()) {
                result = "circular";
                break;
            }
            if crate::model::is_standard(b) {
                result = "ok";
                break;
            }
            cur = b.clone();
        }
        let first = tree.order.iter().copied().find(|i| &tree.nodes[i].s == s);
        match result {
            "circular" => c.ua(g, "Role mapping", Sev::Fail, format!("Structure type \"{s}\" is mapped in a circular fashion"), first, None),
            "unmapped" => c.ua(g, "Role mapping", Sev::Fail, format!("Non-standard structure type \"{s}\" is  neither mapped to a standard structure type nor to another non-standard structure type"), first, None),
            _ => {}
        }
    }

    // Nesting: a rule for each structure type.
    let g = "Structure Elements";
    c.ran(CheckSet::PdfUa, g, "Nesting of structure elements");
    let nest = "Nesting of structure elements";
    for id in &tree.order {
        let n = &tree.nodes[id];
        let t = n.role().to_string();
        let parent_t = n.parent.map(|p| role(&p));
        let pt = parent_t.as_deref();
        let art = if t.starts_with(['A', 'E', 'I', 'O', 'U', 'H', 'L', 'R']) { "an" } else { "a" };
        // the wording for each structure type, else the same pattern
        let msg = |kind: &str, fallback: String| crate::check_captions::nesting_message(kind, &t).map(str::to_string).unwrap_or(fallback);
        let invalid = msg("invalid", format!("Invalid use of {art} \"{t}\" structure element"));
        let inappropriate = msg("inappropriate", format!("Possibly inappropriate use of {art} \"{t}\" structure element"));
        let as_root = msg("root", format!("\"{t}\" structure element used as root element"));
        // Placement values: Block, Inline, Start, End, Before; the rules test for Block
        let placement_block = d.attr(*id, "Layout", b"Placement").and_then(|o| name_of(&o)).as_deref() == Some("Block");
        match t.as_str() {
            "Document" => {} // DocumentTag: reported with the root checks
            // parent-only rules (rule-builder classes: LITag, LBodyTag, THTag/TDTag, TRTag, TOCITag, TBodyTag...)
            "LI" | "LBody" | "TH" | "TD" | "TR" | "TOCI" | "TBody" | "THead" | "TFoot" | "RB" | "RT" | "RP" | "WT" | "WP" => {
                let ok = match t.as_str() {
                    "LI" => pt == Some("L"),
                    "LBody" => pt == Some("LI"),
                    "TH" | "TD" => pt == Some("TR"),
                    "TR" => matches!(pt, Some("Table") | Some("THead") | Some("TBody") | Some("TFoot")),
                    "TOCI" => pt == Some("TOC"),
                    "TBody" | "THead" | "TFoot" => pt == Some("Table"),
                    "RB" | "RT" | "RP" => pt == Some("Ruby"),
                    _ => pt == Some("Warichu"),
                };
                if !ok {
                    c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None);
                } else if t == "THead" || t == "TFoot" {
                    // THead first (after an optional Caption), TFoot last (before an optional Caption)
                    let sibs: Vec<String> = tree.nodes[&n.parent.unwrap()].elem_kids().map(|k| role(&k)).collect();
                    let pos = tree.nodes[&n.parent.unwrap()].elem_kids().position(|k| k == *id).unwrap_or(0);
                    let ok_pos = if t == "THead" {
                        pos == 0 || (pos == 1 && sibs[0] == "Caption")
                    } else {
                        pos + 1 == sibs.len() || (pos + 2 == sibs.len() && sibs[pos + 1] == "Caption")
                    };
                    if !ok_pos {
                        c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None);
                    }
                }
            }
            "Part" => match pt {
                None => c.ua(g, nest, Sev::Warn, as_root.clone(), Some(*id), None),
                Some("Document") => {}
                Some(p) if CONTAINER.contains(&p) => c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None),
                Some(_) => c.ua(g, nest, Sev::Warn, inappropriate.clone(), Some(*id), None),
            },
            "Private" => {
                if matches!(pt, Some(p) if CONTAINER.contains(&p)) {
                    c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None);
                }
            }
            "Lbl" => match pt {
                None => c.ua(g, nest, Sev::Warn, as_root.clone(), Some(*id), None),
                Some(p) if CONTAINER.contains(&p) => c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None),
                _ => {}
            },
            "NonStruct" => {} // no rule
            // inline-type rule: Span, Link, Quote, Code, Note,
            // Reference, BibEntry, Annot, Ruby, Warichu, Figure, Formula, Form
            _ if INLINE_TYPES.contains(&t.as_str()) => match pt {
                None => c.ua(g, nest, Sev::Warn, as_root.clone(), Some(*id), None),
                Some(p) if CONTAINER.contains(&p) => c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None),
                Some(p) if GROUPING_TYPES.contains(&p) => {
                    if !placement_block {
                        c.ua(g, nest, Sev::Warn, inappropriate.clone(), Some(*id), None)
                    }
                }
                Some(p) if HEADING_OR_P.contains(&p) => {}
                Some(p) if INLINE.contains(&p) && placement_block => c.ua(g, nest, Sev::Warn, inappropriate.clone(), Some(*id), None),
                _ => {}
            },
            // block and grouping rules (Table, H, H1-H6, Index, L; P, TOC, Caption; and the grouping
            // types Sect, Div, Art, BlockQuote)
            _ if crate::model::is_standard(&t) => match pt {
                None => c.ua(g, nest, Sev::Warn, as_root.clone(), Some(*id), None),
                Some(p) if CONTAINER.contains(&p) => {
                    let allowed = match t.as_str() {
                        "TOC" => p == "TOC",
                        "L" => p == "L",
                        "Caption" => {
                            let kids: Vec<ObjectId> = tree.nodes[&n.parent.unwrap()].elem_kids().collect();
                            (p == "Table" || p == "L") && (kids.first() == Some(id) || kids.last() == Some(id))
                        }
                        _ => false,
                    };
                    if !allowed {
                        c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None);
                    }
                }
                Some(p) if HEADING_OR_P.contains(&p) => c.ua(g, nest, Sev::Warn, inappropriate.clone(), Some(*id), None),
                // Placement Block doesn't make it acceptable
                Some(p) if INLINE.contains(&p) && !(t == "P" && p == "Note") => {
                    c.ua(g, nest, Sev::Warn, inappropriate.clone(), Some(*id), None)
                }
                _ => {}
            },
            _ => {}
        }
        if t == "LI" {
            let bodies = n.elem_kids().filter(|k| role(k) == "LBody").count();
            if bodies != 1 {
                c.ua("Lists", "List items", Sev::Fail, "\"LI\" element must contain exactly one \"LBody\" element and may contain \"Lbl\" elements", Some(*id), None);
            }
        }
        if t == "Ruby" || t == "Warichu" {
            // RBTag/RTTag/RPTag/WTTag/WPTag sequences: Ruby = RB RT | RB RP RT RP; Warichu = WP WT WP
            let kids: Vec<String> = n.elem_kids().map(|k| role(&k)).collect();
            let ok = if t == "Ruby" { kids == ["RB", "RT"] || kids == ["RB", "RP", "RT", "RP"] } else { kids == ["WP", "WT", "WP"] };
            if !ok {
                c.ua(g, nest, Sev::Fail, invalid.clone(), Some(*id), None);
            }
        }
    }
    c.ran(CheckSet::PdfUa, "Lists", "List items");

    // Headings
    let g = "Headings";
    c.ran(CheckSet::PdfUa, g, "Heading levels");
    let heads: Vec<(ObjectId, String)> = tree.order.iter().filter(|i| HEADINGS.contains(&role(i).as_str())).map(|i| (*i, role(i))).collect();
    let has_h = heads.iter().any(|(_, t)| t == "H");
    let has_hn = heads.iter().any(|(_, t)| t != "H");
    if has_h && has_hn {
        c.ua(g, "Heading levels", Sev::Fail, "\"H\" and \"Hn\" structure elements found", None, None);
    }
    let mut prev = 0u32;
    for (id, t) in &heads {
        if let Some(l) = hlevel(t) {
            if prev > 0 && l > prev + 1 {
                c.ua(g, "Heading levels", Sev::Fail, format!("Numbered heading skips one or more heading levels (H{prev} → H{l})"), Some(*id), None);
            }
            prev = l;
        }
    }
    for id in &tree.order {
        let n = &tree.nodes[id];
        if n.elem_kids().filter(|k| role(k) == "H").count() > 1 {
            c.ua(g, "Heading levels", Sev::Fail, "More than one \"H\" structure element inside parent structure element", Some(*id), None);
        }
    }

    // Tables
    let g = "Tables";
    c.ran(CheckSet::PdfUa, g, "Table structure");
    for id in &tree.order {
        if role(id) != "Table" {
            continue;
        }
        let rows = table_rows(d, *id);
        let mut has_th = false;
        let mut has_td = false;
        // Regular tables: each TH/TD adds its ColSpan to
        // the width of its own row and of the RowSpan-1 rows below it; every row is compared
        // with the FIRST row's width; when no row differs, widths left over below the last
        // row (a RowSpan reaching past it) make one warning on the table
        let mut occ: BTreeMap<usize, i64> = BTreeMap::new();
        let mut first: Option<i64> = None;
        let mut flagged = false;
        for (i, r) in rows.iter().enumerate() {
            for cell in tree.nodes[r].elem_kids() {
                let ct = role(&cell);
                has_th |= ct == "TH";
                has_td |= ct == "TD";
                if ct != "TH" && ct != "TD" {
                    continue;
                }
                let cs = d.attr(cell, "Table", b"ColSpan").and_then(|o| num_of(&o)).unwrap_or(1.0) as i64;
                let rs = d.attr(cell, "Table", b"RowSpan").and_then(|o| num_of(&o)).unwrap_or(1.0) as i64;
                for k in 0..rs.max(0) as usize {
                    *occ.entry(i + k).or_insert(0) += cs;
                }
            }
            let w = occ.get(&i).copied().unwrap_or(0);
            match first {
                None => first = Some(w),
                Some(f) if w != f => {
                    flagged = true;
                    c.ua_each(g, "Table structure", Sev::Warn, "Irregular table row", Some(*r), None);
                }
                _ => {}
            }
        }
        if !flagged {
            if let Some(f) = first {
                if occ.values().any(|w| *w != f) {
                    c.ua_each(g, "Table structure", Sev::Warn, "Irregular table row", Some(*id), None);
                }
            }
        }
        if !(has_th && has_td) && !rows.is_empty() {
            c.ua(g, "Table structure", Sev::Warn, "\"Table\" structure is possibly incomplete due to a missing \"TH\" or \"TD\" element", Some(*id), None);
        }
    }

    // Notes
    let g = "Notes";
    c.ran(CheckSet::PdfUa, g, "Note IDs");
    let mut ids: HashMap<String, usize> = HashMap::new();
    for id in &tree.order {
        if role(id) == "Note" {
            match &tree.nodes[id].idstr {
                None => c.ua(g, "Note IDs", Sev::Fail, "ID missing in \"Note\" structure element", Some(*id), None),
                Some(s) => *ids.entry(s.clone()).or_default() += 1,
            }
        }
    }
    for id in &tree.order {
        if role(id) == "Note" {
            if let Some(s) = &tree.nodes[id].idstr {
                if ids.get(s).copied().unwrap_or(0) > 1 {
                    c.ua(g, "Note IDs", Sev::Fail, "ID entry in \"Note\" structure element is not unique", Some(*id), None);
                }
            }
        }
    }

    // Alternative descriptions
    let g = "Alternative Descriptions";
    c.ran(CheckSet::PdfUa, g, "Alternative text for figures");
    c.ran(CheckSet::PdfUa, g, "Alternative text for formulas");
    for id in &tree.order {
        let n = &tree.nodes[id];
        let t = n.role();
        let has_alt = n.alt.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) || n.actual.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);
        if t == "Figure" && !has_alt {
            c.ua(g, "Alternative text for figures", Sev::Fail, "Alternative text missing for \"Figure\" structure element", Some(*id), None);
        }
        if t == "Formula" && !has_alt {
            c.ua(g, "Alternative text for formulas", Sev::Fail, "Alternative text missing for \"Formula\" structure element", Some(*id), None);
        }
    }

    // Header cells with their data cells: each TH of a table needs a Scope, or an ID that
    // another cell of the same table (not of a nested one) lists in its Headers
    c.ran(CheckSet::PdfUa, "Tables", "Table header cells");
    for id in &tree.order {
        if role(id) != "Table" {
            continue;
        }
        let (mut ths, mut cells) = (vec![], vec![]);
        let mut stack: Vec<ObjectId> = tree.nodes[id].elem_kids().collect();
        while let Some(k) = stack.pop() {
            match role(&k).as_str() {
                "Table" => continue,
                "TH" => {
                    ths.push(k);
                    cells.push(k);
                }
                "TD" => cells.push(k),
                _ => {}
            }
            if let Some(n) = tree.nodes.get(&k) {
                stack.extend(n.elem_kids());
            }
        }
        for th in ths {
            let idstr = tree.nodes[&th].idstr.clone().filter(|s| !s.is_empty());
            let referenced = idstr.as_ref().map(|i| {
                cells.iter().filter(|c| **c != th).any(|c| {
                    d.attr(*c, "Table", b"Headers").map(|h| as_list(doc, &h).iter().filter_map(text_of).any(|x| &x == i)).unwrap_or(false)
                })
            });
            let scoped = d.attr(th, "Table", b"Scope").is_some();
            if referenced != Some(true) && !scoped {
                c.ua("Tables", "Table header cells", Sev::Fail, "Table header cell has no associated subcells", Some(th), None);
            }
        }
    }

    // Natural language
    let g = "Natural language";
    c.ran(CheckSet::PdfUa, g, "Natural language of text");
    c.ran(CheckSet::PdfUa, g, "Natural language of alternative descriptions");
    let doc_lang = d.lang().filter(|l| !l.trim().is_empty());
    if doc_lang.is_none() {
        let lang_of = |mut id: ObjectId| -> bool {
            for _ in 0..500 {
                let n = &tree.nodes[&id];
                if n.lang.as_deref().map(|l| !l.is_empty()).unwrap_or(false) {
                    return true;
                }
                match n.parent {
                    Some(p) => id = p,
                    None => return false,
                }
            }
            false
        };
        // one finding per string shown (a TJ can show several), artifacts and untagged text
        // included: text objects are counted by string (sample: 19 = every string)
        for (pi, pc) in d.content.iter().enumerate() {
            for it in &pc.items {
                if it.kind != Kind::Text || it.lang.is_some() {
                    continue;
                }
                let elem = it.mcid.and_then(|(s, m)| owner.get(&(pi, s, m))).copied();
                if elem.map(|e| lang_of(e)).unwrap_or(false) {
                    continue;
                }
                for _ in 0..it.strings {
                    c.ua_each(g, "Natural language of text", Sev::Fail, "Natural language for text object cannot be determined", elem, Some(pi));
                }
            }
        }
        for id in &tree.order {
            let n = &tree.nodes[id];
            if lang_of(*id) {
                continue;
            }
            if n.alt.is_some() {
                c.ua(g, "Natural language of alternative descriptions", Sev::Fail, "Natural language of alternative text cannot be determined", Some(*id), None);
            }
            if n.actual.is_some() {
                c.ua(g, "Natural language of alternative descriptions", Sev::Fail, "Natural language of actual text cannot be determined", Some(*id), None);
            }
            if n.e.is_some() {
                c.ua(g, "Natural language of alternative descriptions", Sev::Fail, "Natural language of expansion text cannot be determined", Some(*id), None);
            }
        }
        if get_dict(doc, &cat, b"Outlines").map(|o| o.has(b"First")).unwrap_or(false) {
            c.ua(g, "Natural language of text", Sev::Fail, "Natural language of a bookmark (outline item) cannot be determined", None, None);
        }
    }

    // Content
    let g = "Content";
    c.ran(CheckSet::PdfUa, g, "Content tagged or artifacted");
    c.ran(CheckSet::PdfUa, g, "Artifacts and tagged content");
    for (pi, pc) in d.content.iter().enumerate() {
        // one finding per untagged object (a TJ string counts once)
        for it in &pc.items {
            if it.mcid.is_none() && !it.in_artifact {
                let (msg, n) = match it.kind {
                    Kind::Text => ("Text object not tagged", it.strings),
                    Kind::Path | Kind::Shading => ("Path object not tagged", 1),
                    Kind::Image => ("Image object not tagged", 1),
                };
                for _ in 0..n {
                    c.ua_each(g, "Content tagged or artifacted", Sev::Fail, msg, None, Some(pi));
                }
            }
        }
        let ait = pc.sections.iter().filter(|s| s.artifact_in_tagged).count();
        if ait > 0 {
            c.ua(g, "Artifacts and tagged content", Sev::Fail, format!("Artifact present inside tagged content ({ait})"), None, Some(pi));
        }
        let tia = pc.sections.iter().filter(|s| s.tagged_in_artifact).count();
        if tia > 0 {
            c.ua(g, "Artifacts and tagged content", Sev::Fail, format!("Tagged content present inside an artifact ({tia})"), None, Some(pi));
        }
        let orphan = pc.declared.iter().filter(|k| has_tree && !pc.artifact_mcids.contains(*k) && !owner.contains_key(&(pi, k.0, k.1))).count();
        if orphan > 0 {
            c.ua(g, "Content tagged or artifacted", Sev::Fail, format!("Marked content not referenced by any structure element ({orphan} on page {})", pi + 1), None, Some(pi));
        }
    }
    c.ran(CheckSet::PdfUa, g, "Content inside page boundaries");
    for (pi, page) in d.pages.iter().enumerate() {
        let Ok(pd) = doc.get_dictionary(*page) else { continue };
        let crop = inherited_rect(d, pd, b"CropBox").or_else(|| inherited_rect(d, pd, b"MediaBox"));
        let Some(cb) = crop else { continue };
        let outside = d.content[pi].items.iter().filter(|it| it.mcid.is_some() && (it.bbox[2] < cb[0] || it.bbox[0] > cb[2] || it.bbox[3] < cb[1] || it.bbox[1] > cb[3])).count();
        if outside > 0 {
            c.ua(g, "Content inside page boundaries", Sev::Warn, format!("Tagged content exists outside of the page boundary ({outside})"), None, Some(pi));
        }
    }

    // Annotations
    let g = "Annotations";
    for ch in ["Annotations in structure", "Link annotations in Link elements", "Widget annotations in Form elements", "Alternative description for annotations", "Tab order", "Form fields"] {
        c.ran(CheckSet::PdfUa, g, ch);
    }
    for (pi, page) in d.pages.iter().enumerate() {
        let Ok(pd) = doc.get_dictionary(*page) else { continue };
        let annots = pd.get(b"Annots").map(|a| as_list(doc, a)).unwrap_or_default();
        let mut visible = 0;
        for a in &annots {
            let aid = if let Object::Reference(r) = a { Some(*r) } else { None };
            let Object::Dictionary(ad) = deref(doc, a) else { continue };
            let sub = get_name(doc, ad, b"Subtype").unwrap_or_default();
            let hidden = get_int(doc, ad, b"F").map(|f| f & 2 != 0).unwrap_or(false);
            if sub == "Popup" {
                continue;
            }
            if sub == "TrapNet" {
                c.ua_each(g, "Annotations in structure", Sev::Fail, "\"TrapNet\" annotation present", None, Some(pi));
                continue;
            }
            let owner_e = aid.and_then(|i| annot_owner.get(&i)).copied();
            if sub == "PrinterMark" {
                if owner_e.is_some() {
                    c.ua(g, "Annotations in structure", Sev::Fail, "\"PrinterMark\" annotation referenced by the logical structure", owner_e, Some(pi));
                }
                continue;
            }
            if hidden {
                continue;
            }
            visible += 1;
            let owner_t = owner_e.map(|e| role(&e));
            match sub.as_str() {
                "Link" => {
                    if owner_t.as_deref() != Some("Link") {
                        c.ua_each(g, "Link annotations in Link elements", Sev::Fail, "\"Link\" annotation is not nested inside a \"Link\" structure element", owner_e, Some(pi));
                    }
                    annot_alt(&mut c, ad, &sub, owner_e, pi);
                }
                "Widget" => {
                    if owner_t.as_deref() != Some("Form") {
                        c.ua_each(g, "Widget annotations in Form elements", Sev::Fail, "\"Widget\" annotation not nested inside a \"Form\" structure element", owner_e, Some(pi));
                    }
                    let field_tu = get_text(doc, ad, b"TU").or_else(|| get_dict(doc, ad, b"Parent").and_then(|p| get_text(doc, p, b"TU")));
                    if field_tu.is_none() {
                        let nm = get_text(doc, ad, b"T").or_else(|| get_dict(doc, ad, b"Parent").and_then(|p| get_text(doc, p, b"T"))).unwrap_or_default();
                        c.ua_each(g, "Form fields", Sev::Fail, format!("Alternate field name entry missing in form field \"{nm}\""), owner_e, Some(pi));
                    }
                }
                _ => {
                    if owner_t.as_deref() != Some("Annot") && !(sub == "FileAttachment" && owner_t.is_some()) {
                        c.ua_each(g, "Annotations in structure", Sev::Fail, format!("Annotation ({sub}) is not nested inside an \"Annot\" structure element"), owner_e, Some(pi));
                    }
                    annot_alt(&mut c, ad, &sub, owner_e, pi);
                    if sub == "FileAttachment" {
                        if let Some(fs) = get_dict(doc, ad, b"FS") {
                            filespecs.push(fs.clone());
                        }
                    }
                }
            }
        }
        if visible > 0 && get_name(doc, pd, b"Tabs").as_deref() != Some("S") {
            c.ua(g, "Tab order", Sev::Fail, "Tab order entry in page with annotations not set to \"S\" (structure)", None, Some(pi));
        }
    }
    for id in &tree.order {
        if role(id) == "Form" {
            let n = &tree.nodes[id];
            let has_widget = n.kids.iter().any(|k| matches!(k, Kid::Objr { .. }));
            if !has_widget && d.attr(*id, "PrintField", b"Role").is_none() {
                c.ua(g, "Form fields", Sev::Fail, "No role assigned to \"Form\" structure element", Some(*id), None);
            }
        }
    }
    for fs in &filespecs {
        if !(fs.has(b"F") && fs.has(b"UF")) {
            c.ua("Embedded Files", "File specifications", Sev::Fail, "\"F\" or \"UF\" key missing in file specification", None, None);
        }
    }

    // Fonts
    let g = "Fonts";
    for ch in ["Embedded fonts", "Font encodings", "Unicode mapping", "Glyph widths", "Glyph lists", "Glyphs defined"] {
        c.ran(CheckSet::PdfUa, g, ch);
    }
    // the fonts the text is drawn with: visible text only (a font used only for invisible
    // text, as an OCR layer is, isn't drawn), on the pages and in form XObjects (form fields'
    // appearances among them)
    let used_codes = crate::fontembed::used_codes(d);
    let drawn = |id: &ObjectId| used_codes.get(id).map(|v| !v.is_empty()).unwrap_or(false);
    let mut seen_fonts = HashSet::new();
    let check_one = |c: &mut Ctx, fid: Option<ObjectId>, fd: &Dictionary, pi: Option<usize>| {
        let name = get_name(doc, fd, b"BaseFont").unwrap_or_else(|| "(unnamed)".into());
        check_font(c, fd, &name, pi);
        for list in crate::fontembed::glyph_list_problems(doc, fd) {
            c.ua(g, "Glyph lists", Sev::Fail, format!("The {list} in the font descriptor doesn't list exactly the glyphs in the embedded font program ({name})"), None, pi);
        }
        // the embedded program has a glyph for each code the text shows, as wide as the
        // font dictionary says
        if let Some(gc) = fid.and_then(|i| used_codes.get(&i)).and_then(|codes| crate::fontembed::glyph_check(doc, fd, codes)) {
            let chars = |n: usize| if n == 1 { "character" } else { "characters" };
            if !gc.missing.is_empty() {
                let n = gc.missing.len();
                c.ua(g, "Glyphs defined", Sev::Fail, format!("The embedded font program has no glyph for characters the text shows ({name}: {n} {})", chars(n)), None, pi);
            }
            if !gc.widths.is_empty() {
                let n = gc.widths.len();
                c.ua(g, "Glyph widths", Sev::Fail, format!("Glyph widths in the font dictionary and the embedded font program differ ({name}: {n} {})", chars(n)), None, pi);
            }
        }
    };
    for (pi, page) in d.pages.iter().enumerate() {
        let res = crate::content::page_resources(doc, *page);
        let mut fonts: Vec<(Option<ObjectId>, Dictionary)> = vec![];
        collect_fonts_in(d, &doc.get_page_content(*page), &res, &mut fonts, 0);
        for (fid, fd) in fonts {
            if let Some(i) = fid {
                if !drawn(&i) || !seen_fonts.insert(i) {
                    continue;
                }
            }
            check_one(&mut c, fid, &fd, Some(pi));
        }
    }
    // fonts drawn only outside the pages' own content: form fields' appearances and the like
    let mut rest: Vec<ObjectId> = used_codes.keys().filter(|i| drawn(i) && !seen_fonts.contains(*i)).copied().collect();
    rest.sort();
    for i in rest {
        if let Ok(fd) = doc.get_dictionary(i) {
            let fd = fd.clone();
            check_one(&mut c, Some(i), &fd, None);
        }
    }

    // Figure bounding boxes: content on one page and no Layout BBox; filed under PDF/UA: Logical Structure > Structure Elements > Figures > Bounding boxes
    c.ran(CheckSet::PdfUa, "Figures", "Figure bounding boxes");
    for id in &tree.order {
        if tree.nodes[id].role() == "Figure" && d.bbox_attr(*id).is_none() && d.element_boxes(*id).len() == 1 {
            c.ua("Figures", "Figure bounding boxes", Sev::Fail, "\"Figure\" element on a single page with no bounding box", Some(*id), None);
        }
    }

    // ---------- Quality ----------
    if opt.quality {
        let g = "Quality";
        // Bookmarks: a heading anywhere and no outline dictionary
        c.ran(CheckSet::Quality, g, "Bookmarks");
        if !heads.is_empty() && get(doc, &cat, b"Outlines").is_none() {
            c.q(g, "Bookmarks", Sev::Fail, "Headings are present without bookmarks (document outline)", None, None);
        }
        // Complete tables: a Table whose own cells (not those of nested
        // tables) don't include both a TH and a TD
        c.ran(CheckSet::Quality, g, "Table completeness");
        for id in &tree.order {
            if role(id) != "Table" {
                continue;
            }
            let (mut th, mut td) = (false, false);
            let mut stack: Vec<ObjectId> = tree.nodes[id].elem_kids().collect();
            while let Some(k) = stack.pop() {
                match role(&k).as_str() {
                    "Table" => continue,
                    "TH" => th = true,
                    "TD" => td = true,
                    _ => {}
                }
                if let Some(n) = tree.nodes.get(&k) {
                    stack.extend(n.elem_kids());
                }
            }
            if !(th && td) {
                c.q(g, "Table completeness", Sev::Warn, "\"Table\" structure is possibly incomplete due to a missing \"TH\" or \"TD\" element", Some(*id), None);
            }
        }
        for ch in ["First heading level", "Generated alternative text", "Generated title", "Artifacted body text", "Whitespace-only tags", "Text with alternative text", "Captions", "Table of contents", "Notes", "Bookmark destinations", "Words run together"] {
            c.ran(CheckSet::Quality, g, ch);
        }
        // a tag's text going on to a new line with no space at the break: screen readers read
        // the two words as one
        for (pi, n) in crate::spaces::missing_spaces(d) {
            c.q(g, "Words run together", Sev::Warn, format!("{n} places in the tagged text have two words with no space between them (at a line break, or marked apart across a gap), so screen readers read them as one: Insert Spaces adds the spaces"), None, Some(pi));
        }
        // First heading: only the first numbered heading counts
        if let Some((id, t)) = heads.iter().find(|(_, t)| t != "H") {
            if t != "H1" {
                c.q(g, "First heading level", Sev::Fail, format!("First heading is not on the first level ({t})"), Some(*id), None);
            }
        }
        if heads.is_empty() {
            c.q(g, "First heading level", Sev::Warn, "Document does not contain headings", None, None);
        }
        for id in &tree.order {
            let n = &tree.nodes[id];
            if let Some(a) = &n.alt {
                // Generated alternative text: trimmed Alt matches a path or file-name pattern
                if looks_generated(a) {
                    c.q(g, "Generated alternative text", Sev::Warn, "Alternative text may have been automatically generated (path or file name)", Some(*id), None);
                }
                if ["P", "H", "H1", "H2", "H3", "H4", "H5", "H6", "Span", "Lbl", "LBody", "TD", "TH"].contains(&n.role()) {
                    c.q(g, "Text with alternative text", Sev::Warn, "Text has alternative text set", Some(*id), None);
                }
            }
            let txt = d.direct_text(n);
            if !txt.is_empty() && txt.trim().is_empty() && n.kids.iter().all(|k| !matches!(k, Kid::Elem(_))) {
                c.q(g, "Whitespace-only tags", Sev::Warn, "Tagged text consists of only whitespace", Some(*id), None);
            }
            if n.role() == "Table" || n.role() == "L" {
                let kids: Vec<ObjectId> = n.elem_kids().collect();
                if let Some(pos) = kids.iter().position(|k| role(k) == "Caption") {
                    if pos != 0 && pos != kids.len() - 1 {
                        c.q(g, "Captions", Sev::Warn, "\"Caption\" element is incorrectly positioned; must be the first child of the related \"Table\" or \"L\" element", Some(*id), None);
                    }
                }
            }
            if n.role() == "TOCI" {
                let direct = n.elem_kids().filter(|k| role(k) == "Link").count();
                let deep = count_desc(d, *id, "Link");
                if direct == 0 && deep == 0 {
                    c.q(g, "Table of contents", Sev::Fail, "\"TOCI\" element does not contain a \"Link\" element that points to another element", Some(*id), None);
                } else if direct == 0 {
                    c.q(g, "Table of contents", Sev::Fail, "\"TOCI\" element contains a \"Link\" element, but not as its immediate child", Some(*id), None);
                } else if direct > 1 {
                    c.q(g, "Table of contents", Sev::Fail, "\"TOCI\" element contains multiple \"Link\" elements", Some(*id), None);
                }
            }
            if n.role() == "Note" {
                if !n.elem_kids().any(|k| role(&k) == "Lbl") {
                    c.q(g, "Notes", Sev::Warn, "\"Note\" element does not contain a \"Lbl\" element", Some(*id), None);
                }
                if n.parent.map(|p| role(&p)).as_deref() == Some("P") {
                    c.q(g, "Notes", Sev::Warn, "\"Note\" element is a child of a \"P\" element", Some(*id), None);
                }
            }
        }
        // Generated document title: same two patterns on the title
        if let Some(t) = &title {
            if looks_generated(t) {
                c.q(g, "Generated title", Sev::Warn, "Document metadata title may have been automatically generated (path or file name)", None, None);
            }
        }
        // Artifacts in the body: artifact text inside the page body,
        // i.e. away from the top and bottom ARTIFACT_MARGIN of the page height
        // one warning per artifact text object that holds a letter and touches
        // the body band, unless it also touches the bounding box of a Figure on the same page
        let mut figures: Vec<(usize, [f64; 4])> = vec![];
        for id in &tree.order {
            if tree.nodes[id].role() == "Figure" {
                if let Some(b) = d.bbox_attr(*id) {
                    if let Some(pi) = d.element_boxes(*id).keys().next().copied().or_else(|| d.page_of_mcr(&tree.nodes[id], None)) {
                        figures.push((pi, b));
                    }
                }
            }
        }
        let touch = |a: &[f64; 4], b: &[f64; 4]| a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1];
        for (pi, pc) in d.content.iter().enumerate() {
            let Ok(pd) = doc.get_dictionary(d.pages[pi]) else { continue };
            let Some(mb) = inherited_rect(d, pd, b"CropBox").or_else(|| inherited_rect(d, pd, b"MediaBox")) else { continue };
            let h = mb[3] - mb[1];
            let band = [mb[0], mb[1] + h * ARTIFACT_MARGIN, mb[2], mb[3] - h * ARTIFACT_MARGIN];
            for it in pc.items.iter().filter(|it| it.kind == Kind::Text && it.in_artifact && it.text.chars().any(char::is_alphabetic) && touch(&it.bbox, &band)) {
                if figures.iter().any(|(fp, fb)| *fp == pi && touch(&it.bbox, fb)) {
                    continue;
                }
                c.q_each(g, "Artifacted body text", Sev::Warn, "The page body contains marked content that contains text and is tagged as an artifact.", None, Some(pi));
            }
        }
        if let Some(ol) = get_dict(doc, &cat, b"Outlines") {
            let mut missing = 0;
            walk_outline(d, ol, &mut |item| {
                if !item.has(b"Dest") && !item.has(b"A") {
                    missing += 1;
                }
            });
            if missing > 0 {
                c.q(g, "Bookmark destinations", Sev::Fail, format!("A bookmark (entry in the document outline) does not point to any destination ({missing})"), None, None);
            }
        }
    }

    // ---------- WCAG ----------
    let mut issues = c.issues.clone();
    let mut ran = c.ran.clone();
    if opt.wcag {
        let ua: Vec<Issue> = issues.iter().filter(|i| i.set == CheckSet::PdfUa).cloned().collect();
        for i in ua {
            let mut w = i.clone();
            w.set = CheckSet::Wcag;
            w.group = wcag_of(i.check).to_string();
            issues.push(w);
        }
        for (_s, _g, ch) in c.ran.iter().filter(|(s, _, _)| *s == CheckSet::PdfUa) {
            let crit = wcag_of(ch).to_string();
            if !ran.iter().any(|(s2, g2, c2)| *s2 == CheckSet::Wcag && g2 == &crit && c2 == ch) {
                ran.push((CheckSet::Wcag, crit, ch));
            }
        }
        // 1.4.3 contrast: text contrast, see contrast.rs
        let crit = "1.4.3 Contrast (Minimum)".to_string();
        ran.push((CheckSet::Wcag, crit.clone(), "Text contrast"));
        // one finding per text object
        let mut nth = 0u32;
        for (pi, low) in if opt.contrast { crate::contrast::low_contrast(d) } else { vec![] } {
            for _ in 0..low {
                nth += 1;
                issues.push(Issue { set: CheckSet::Wcag, group: crit.clone(), check: "Text contrast", sev: Sev::Fail, msg: "Text with insufficient contrast".into(), stype: String::new(), elem: None, page: Some(pi), nth });
            }
        }
        if d.lang().map(|l| l.trim().is_empty()).unwrap_or(true) {
            issues.push(Issue { set: CheckSet::Wcag, group: "3.1.1 Language of Page".into(), check: "Document language", sev: Sev::Fail, msg: "Document language missing (catalog \"Lang\" entry)".into(), stype: String::new(), elem: None, page: None, nth: 0 });
        }
    }
    if !opt.pdfua {
        issues.retain(|i| i.set != CheckSet::PdfUa);
        ran.retain(|r| r.0 != CheckSet::PdfUa);
    }
    if !opt.quality {
        issues.retain(|i| i.set != CheckSet::Quality);
        ran.retain(|r| r.0 != CheckSet::Quality);
    }

    // one finding per element and message: two rules that report the same thing (the root check
    // and the nesting check both see a non-Document root) count once
    let mut seen = HashSet::new();
    issues.retain(|i| seen.insert((i.set, i.msg.clone(), i.elem, i.page, i.nth)));

    let summary = if d.content.iter().any(|p| p.parse_error) {
        Summary::ParseErrors
    } else if !has_tree || !marked {
        Summary::NoTags
    } else if issues.iter().any(|i| i.sev == Sev::Fail) {
        Summary::Errors
    } else if issues.iter().any(|i| i.sev == Sev::Warn) {
        Summary::Warnings
    } else {
        Summary::Passed
    };
    Report { issues, ran, summary }
}

/// Alternative text for annotations: an element with Alt passes; Link, Movie,
/// Screen, Watermark and 3D annotations whose Contents and element text are both empty or blank
/// get the whitespace warning; any other with neither gets the missing error.
fn annot_alt(c: &mut Ctx, ad: &Dictionary, sub: &str, owner_e: Option<ObjectId>, pi: usize) {
    let d = c.d;
    let g = "Annotations";
    if owner_e.and_then(|e| d.tree.nodes.get(&e)).is_some_and(|n| n.alt.is_some()) {
        return;
    }
    let contents = get_text(&d.doc, ad, b"Contents");
    let elem_text = owner_e.and_then(|e| d.tree.nodes.get(&e)).and_then(|n| n.actual.clone());
    let blank = |t: &Option<String>| t.as_deref().map(|x| x.trim().is_empty()).unwrap_or(true);
    if matches!(sub, "Link" | "Movie" | "Screen" | "Watermark" | "3D") && blank(&contents) && blank(&elem_text) {
        c.ua_each(g, "Alternative description for annotations", Sev::Warn, "\"Contents\" entry on an annotation exists, but is only comprised of whitespace.", owner_e, Some(pi));
    } else if contents.is_none() && elem_text.is_none() {
        c.ua_each(g, "Alternative description for annotations", Sev::Fail, format!("Alternative description missing for an annotation ({sub})"), owner_e, Some(pi));
    }
}

fn check_font(c: &mut Ctx, fd: &Dictionary, name: &str, pi: Option<usize>) {
    let d = c.d;
    let doc = &d.doc;
    let g = "Fonts";
    let sub = get_name(doc, fd, b"Subtype").unwrap_or_default();
    let (desc, cid) = if sub == "Type0" {
        let df = get(doc, fd, b"DescendantFonts").map(|o| as_list(doc, o)).unwrap_or_default();
        let cid = df.first().and_then(|o| match deref(doc, o) {
            Object::Dictionary(x) => Some(x.clone()),
            _ => None,
        });
        (cid.as_ref().and_then(|x| get_dict(doc, x, b"FontDescriptor").cloned()), cid)
    } else {
        (get_dict(doc, fd, b"FontDescriptor").cloned(), None)
    };
    if sub != "Type3" {
        let embedded = desc.as_ref().map(|x| x.has(b"FontFile") || x.has(b"FontFile2") || x.has(b"FontFile3")).unwrap_or(false);
        if !embedded {
            c.ua_each(g, "Embedded fonts", Sev::Fail, format!("Font not embedded ({name})"), None, pi);
        }
    }
    if let Some(cid) = &cid {
        let csub = get_name(doc, cid, b"Subtype").unwrap_or_default();
        let embedded = desc.as_ref().map(|x| x.has(b"FontFile2")).unwrap_or(false);
        if csub == "CIDFontType2" && embedded {
            let ok = match get(doc, cid, b"CIDToGIDMap") {
                Some(Object::Name(n)) => n == b"Identity",
                Some(Object::Stream(_)) => true,
                _ => false,
            };
            if !ok {
                c.ua(g, "Font encodings", Sev::Fail, format!("Invalid \"CIDToGIDMap\" entry in Type 2 CID font ({name})"), None, pi);
            }
        }
        if !matches!(get(doc, fd, b"Encoding"), Some(Object::Stream(_)) | Some(Object::Name(_))) {
            c.ua(g, "Font encodings", Sev::Fail, format!("CMap is neither predefined nor embedded ({name})"), None, pi);
        }
        // the CID font's collection and its map's agree (Identity-H and -V go with any):
        // the same Registry and Ordering, and the font's Supplement no higher than the map's
        if let Some((reg, ord, sup)) = crate::fontembed::cmap_system_info(doc, fd) {
            let csi_font = get_dict(doc, cid, b"CIDSystemInfo");
            let text = |k: &[u8]| csi_font.and_then(|x| get_text(doc, x, k));
            if reg.is_none() || text(b"Registry") != reg {
                c.ua(g, "Font encodings", Sev::Fail, format!("Type 0 font has differing values for \"Registry\" entries ({name})"), None, pi);
            }
            if ord.is_none() || text(b"Ordering") != ord {
                c.ua(g, "Font encodings", Sev::Fail, format!("Type 0 font has differing values for \"Ordering\" entries ({name})"), None, pi);
            }
            match (csi_font.and_then(|x| get_int(doc, x, b"Supplement")), sup) {
                (Some(f), Some(m)) if f <= m => {}
                _ => c.ua(g, "Font encodings", Sev::Fail, format!("CMap \"Supplement\" entries are incompatible ({name})"), None, pi),
            }
        }
    }
    if sub == "TrueType" {
        let flags = desc.as_ref().and_then(|x| get_int(doc, x, b"Flags")).unwrap_or(32);
        let symbolic = flags & 4 != 0;
        let enc = get(doc, fd, b"Encoding").cloned();
        if symbolic {
            if enc.is_some() {
                c.ua(g, "Font encodings", Sev::Fail, format!("Symbolic TrueType font contains encoding entry ({name})"), None, pi);
            }
        } else {
            let base = match &enc {
                Some(Object::Name(n)) => Some(String::from_utf8_lossy(n).into_owned()),
                Some(Object::Dictionary(e)) => get_name(doc, e, b"BaseEncoding"),
                _ => None,
            };
            if !matches!(base.as_deref(), Some("MacRomanEncoding") | Some("WinAnsiEncoding")) {
                c.ua(g, "Font encodings", Sev::Fail, format!("Non-symbolic TrueType font contains invalid encoding ({name})"), None, pi);
            }
        }
    }
    let fi = crate::content::font_info(doc, fd);
    let has_tu = fd.has(b"ToUnicode");
    let cjk = cid.as_ref().and_then(|x| get_dict(doc, x, b"CIDSystemInfo")).and_then(|s| get_text(doc, s, b"Ordering")).map(|o| ["GB1", "CNS1", "Japan1", "Korea1"].contains(&o.as_str())).unwrap_or(false);
    let symbolic_tt = sub == "TrueType" && desc.as_ref().and_then(|x| get_int(doc, x, b"Flags")).map(|f| f & 4 != 0).unwrap_or(false);
    let unmappable = (sub == "Type0" && !has_tu && !cjk) || (fi.missing_unicode && !has_tu && sub != "Type0") || (symbolic_tt && !has_tu);
    if unmappable {
        c.ua(g, "Unicode mapping", Sev::Fail, format!("Characters in a text object cannot be mapped to Unicode ({name})"), None, pi);
    }
}

/// The fonts a content stream actually uses (selected with Tf), following the form XObjects
/// it paints; fonts that are only listed in resources aren't checked.
fn collect_fonts_in(d: &PdfDoc, data: &[u8], res: &Dictionary, out: &mut Vec<(Option<ObjectId>, Dictionary)>, depth: usize) {
    let doc = &d.doc;
    let Ok(content) = lopdf::content::Content::decode(data) else { return };
    for op in &content.operations {
        match (op.operator.as_str(), op.operands.first()) {
            ("Tf", Some(Object::Name(n))) => {
                if let Some(v) = get_dict(doc, res, b"Font").and_then(|f| f.get(n).ok()) {
                    let id = if let Object::Reference(r) = v { Some(*r) } else { None };
                    if let Object::Dictionary(fd) = deref(doc, v) {
                        if !out.iter().any(|(i, f)| (id.is_some() && *i == id) || (id.is_none() && f == fd)) {
                            out.push((id, fd.clone()));
                        }
                    }
                }
            }
            ("Do", Some(Object::Name(n))) if depth < 6 => {
                if let Some(Object::Stream(s)) = get_dict(doc, res, b"XObject").and_then(|x| x.get(n).ok()).map(|v| deref(doc, v)) {
                    if get_name(doc, &s.dict, b"Subtype").as_deref() == Some("Form") {
                        let fres = get_dict(doc, &s.dict, b"Resources").cloned().unwrap_or_else(|| res.clone());
                        let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                        collect_fonts_in(d, &data, &fres, out, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn inherited_rect(d: &PdfDoc, pd: &Dictionary, key: &[u8]) -> Option<[f64; 4]> {
    let doc = &d.doc;
    let mut cur = Some(pd.clone());
    for _ in 0..32 {
        let dd = cur?;
        if let Ok(o) = dd.get(key) {
            return rect_of(doc, o);
        }
        cur = ref_of(&dd, b"Parent").and_then(|p| doc.get_dictionary(p).ok()).cloned();
    }
    None
}

fn table_rows(d: &PdfDoc, table: ObjectId) -> Vec<ObjectId> {
    let mut rows = vec![];
    for k in d.tree.nodes[&table].elem_kids() {
        match d.tree.nodes.get(&k).map(|n| n.role().to_string()).as_deref() {
            Some("TR") => rows.push(k),
            Some("THead") | Some("TBody") | Some("TFoot") => {
                for r in d.tree.nodes[&k].elem_kids() {
                    if d.tree.nodes.get(&r).map(|n| n.role() == "TR").unwrap_or(false) {
                        rows.push(r);
                    }
                }
            }
            _ => {}
        }
    }
    rows
}

fn count_desc(d: &PdfDoc, id: ObjectId, t: &str) -> usize {
    let mut n = 0;
    let mut stack: Vec<ObjectId> = d.tree.nodes[&id].elem_kids().collect();
    while let Some(x) = stack.pop() {
        if let Some(node) = d.tree.nodes.get(&x) {
            if node.role() == t {
                n += 1;
            }
            stack.extend(node.elem_kids());
        }
    }
    n
}

/// Two regular expressions, applied to the trimmed text:
///   (?<DriveLetter>^[a-zA-Z]:\\)|(?<FileProtocol>^file:/+)|^(?<Computername>(?![-–—_])[a-zA-Z0-9-–—_]{1,15}(?<![-–—_]))\\\\
///   ^(?<AnythingButSpace>[^\s]*)\.(?<Extension>[a-zA-Z0-9]{3,4}$)
pub fn looks_generated(a: &str) -> bool {
    let t = a.trim();
    let ch: Vec<char> = t.chars().collect();
    // drive letter
    if ch.len() >= 3 && ch[0].is_ascii_alphabetic() && ch[1] == ':' && ch[2] == '\\' {
        return true;
    }
    if t.starts_with("file:/") {
        return true;
    }
    // computer name followed by two backslashes
    let namech = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '–' | '—' | '_');
    let dash = |c: char| matches!(c, '-' | '–' | '—' | '_');
    let mut n = 0;
    while n < ch.len() && namech(ch[n]) {
        n += 1;
    }
    for len in 1..=n.min(15) {
        if !dash(ch[0]) && !dash(ch[len - 1]) && ch.len() >= len + 2 && ch[len] == '\\' && ch[len + 1] == '\\' {
            return true;
        }
    }
    // single "word" ending in a 3-4 character extension
    if !t.chars().any(char::is_whitespace) {
        if let Some(dot) = t.rfind('.') {
            let ext = &t[dot + 1..];
            if (3..=4).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                return true;
            }
        }
    }
    false
}

fn rel_lum(c: [f32; 3]) -> f64 {
    let f = |v: f32| {
        let v = v as f64;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

/// WCAG contrast ratio between two colours.
pub fn contrast(a: [f32; 3], b: [f32; 3]) -> f64 {
    let (l1, l2) = (rel_lum(a), rel_lum(b));
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn collect_name_tree_values(doc: &lopdf::Document, node: &Dictionary, f: &mut dyn FnMut(&Object)) {
    let mut stack = vec![node.clone()];
    let mut guard = 0;
    while let Some(n) = stack.pop() {
        guard += 1;
        if guard > 10000 {
            break;
        }
        if let Some(Object::Array(names)) = get(doc, &n, b"Names") {
            for p in names.chunks(2) {
                if let Some(v) = p.get(1) {
                    f(v);
                }
            }
        }
        if let Some(Object::Array(kids)) = get(doc, &n, b"Kids") {
            for k in kids {
                if let Object::Dictionary(d) = deref(doc, k) {
                    stack.push(d.clone());
                }
            }
        }
    }
}

pub fn walk_outline(d: &PdfDoc, root: &Dictionary, f: &mut dyn FnMut(&Dictionary)) {
    let doc = &d.doc;
    let mut stack: Vec<Dictionary> = get_dict(doc, root, b"First").cloned().into_iter().collect();
    let mut guard = 0;
    while let Some(item) = stack.pop() {
        guard += 1;
        if guard > 20000 {
            break;
        }
        f(&item);
        if let Some(n) = get_dict(doc, &item, b"Next") {
            stack.push(n.clone());
        }
        if let Some(c) = get_dict(doc, &item, b"First") {
            stack.push(c.clone());
        }
    }
}

