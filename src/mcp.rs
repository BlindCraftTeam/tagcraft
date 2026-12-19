//! TagCraft as an MCP (Model Context Protocol) server: `tagcraft --mcp` speaks JSON-RPC 2.0 over
//! standard input and output, one message per line, so AI assistants (Claude Code, Claude Desktop
//! and other MCP clients) can open a PDF, read its tags and check results, fix it with the same
//! tools as the window, and save it. Nothing but protocol messages is written to stdout.

use crate::checks::{self, CheckSet, Sev};
use crate::model::PdfDoc;
use crate::util::*;
use crate::{extra, tools};
use lopdf::{Object, ObjectId};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Tools that need no options, by the name an assistant uses.
const SIMPLE_TOOLS: [(&str, fn(&mut PdfDoc) -> String, &str); 21] = [
    ("apply_standard_tags", tools::apply_standard_tags, "Rename custom tags to the standard tag they are role-mapped to"),
    ("remove_all_containers", tools::remove_all_containers, "Unwrap every marked-content container in the page content (cuts content from its tags: only before re-tagging)"),
    ("flag_as_tagged", tools::flag_as_tagged, "Mark the document as a tagged PDF"),
    ("remove_suspect_flag", tools::remove_suspect_flag, "Clear the 'tags may be wrong' flag"),
    ("fix_placement", tools::fix_placement, "Set Placement Block on Figure/Formula/Form/Note directly inside grouping tags"),
    ("rebuild_parent_tree", tools::rebuild_parent_tree, "Rebuild the structural parent tree"),
    ("repair_parent_keys", tools::repair_parent_keys, "Repair the parent (/P) keys of structure elements"),
    ("remove_broken_mcrs", tools::remove_broken_mcrs, "Remove marked-content references that point to nothing"),
    ("remove_corrupt_elements", tools::remove_corrupt_elements, "Remove corrupt structure elements"),
    ("remove_logical_structure", tools::remove_logical_structure, "Delete every tag (the page content stays)"),
    ("artifact_untagged_content", tools::artifact_untagged_content, "Mark all untagged page content as artifacts (do this last)"),
    ("remove_artifacts", tools::remove_artifacts, "Turn artifacts back into normal, taggable content"),
    ("set_tab_order", tools::set_tab_order, "Set every page's tab order to follow the structure"),
    ("set_link_contents", tools::set_link_contents, "Give every link annotation a description from its text"),
    ("delete_unreferenced_link_annotations", tools::delete_unreferenced_link_annots, "Delete link annotations that aren't in the tag tree"),
    ("add_note_ids", tools::add_note_ids, "Give every Note tag a unique ID"),
    ("tag_text_automatically", crate::autotag::tag_text, "Tag every untagged text: paragraphs (P) and headings for larger text; blank filler becomes an artifact (for PDFs with real text but no tags)"),
    ("reset_zooms", tools::reset_zooms, "Set the zoom of every link's XYZ destination to 0, so following a link keeps the reader's zoom"),
    ("fix_cid_to_gid_mapping", extra::fix_cid_to_gid, "Set CIDToGIDMap Identity on embedded Type 2 CID fonts that lack a valid one"),
    ("flatten_form_xobjects", extra::flatten_forms, "Draw form XObjects into the page content (forms with tagged content are kept)"),
    ("add_pdfua_identifier", add_pdfua, "Write the PDF/UA identifier into the XMP metadata"),
];

fn add_pdfua(d: &mut PdfDoc) -> String {
    if d.pdfua_part().is_some() {
        return "The PDF/UA identifier is already there.".into();
    }
    d.snapshot();
    d.add_pdfua_identifier();
    "PDF/UA identifier added to the XMP metadata.".into()
}

fn tool_list() -> Value {
    let id_prop = json!({"type": "string", "description": "A tag's id as list_tags shows it, e.g. \"12 0\""});
    let mut list = vec![
        json!({"name": "open_pdf", "description": "Open a PDF file (absolute path). Only one document is open at a time; opening another replaces it, unsaved changes are lost.", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}}),
        json!({"name": "document_info", "description": "Pages, title, language, PDF/UA identifier, tagged flag, number of tags, unsaved changes, and the pages that look scanned: scanned_pages (pictures, no text: run ocr) and hidden_text_layer_pages (only a scanner's untagged hidden text).", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "check", "description": "Run the accessibility checker (PDF/UA, WCAG, Quality) and list the problems with the tag id each one points at. Starts by naming pages that look scanned and need ocr.", "inputSchema": {"type": "object", "properties": {"sets": {"type": "array", "items": {"type": "string", "enum": ["pdfua", "wcag", "quality"]}, "description": "Which rule sets (default all)"}, "limit": {"type": "integer", "description": "Most problems listed (default 200)"}}}}),
        json!({"name": "list_tags", "description": "The tag tree in reading order: id, type (and the standard role it maps to), text, alternative text.", "inputSchema": {"type": "object", "properties": {"offset": {"type": "integer"}, "limit": {"type": "integer", "description": "Default 300"}}}}),
        json!({"name": "get_tag", "description": "One tag: type, role, parent, children, page, full text and all its properties.", "inputSchema": {"type": "object", "properties": {"id": id_prop}, "required": ["id"]}}),
        json!({"name": "set_tag_property", "description": "Set or clear (empty value) a tag's Alt (alternative text), ActualText, E (expansion), Lang, T (title) or ID.", "inputSchema": {"type": "object", "properties": {"id": id_prop, "key": {"type": "string", "enum": ["Alt", "ActualText", "E", "Lang", "T", "ID"]}, "value": {"type": "string"}}, "required": ["id", "key", "value"]}}),
        json!({"name": "set_tag_type", "description": "Change a tag's structure type (e.g. P to H2).", "inputSchema": {"type": "object", "properties": {"id": id_prop, "type": {"type": "string"}}, "required": ["id", "type"]}}),
        json!({"name": "set_table_cell", "description": "Make a table cell a header (TH) or data cell (TD), optionally with Scope Row, Column or Both.", "inputSchema": {"type": "object", "properties": {"id": id_prop, "header": {"type": "boolean"}, "scope": {"type": "string", "enum": ["Row", "Column", "Both"]}}, "required": ["id", "header"]}}),
        json!({"name": "set_document", "description": "Set document title, language (e.g. en-US) and/or whether viewers show the title instead of the file name.", "inputSchema": {"type": "object", "properties": {"title": {"type": "string"}, "language": {"type": "string"}, "display_title": {"type": "boolean"}}}}),
        json!({"name": "reading_order", "description": "The document as a screen reader would read it, in tag order, one tag per line.", "inputSchema": {"type": "object", "properties": {"limit": {"type": "integer", "description": "Most lines (default 400)"}}}}),
        json!({"name": "run_tool", "description": "Run one of TagCraft's repair tools that need no options.", "inputSchema": {"type": "object", "properties": {"tool": {"type": "string", "enum": SIMPLE_TOOLS.iter().map(|t| t.0).collect::<Vec<_>>(), "description": SIMPLE_TOOLS.iter().map(|t| format!("{}: {}", t.0, t.2)).collect::<Vec<_>>().join("; ")}}, "required": ["tool"]}}),
        json!({"name": "delete_empty_tags", "description": "Delete tags that hold no content (Figure, Formula, Form, Link, Annot and Document are kept; tags with alternative or actual text are kept).", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "insert_spaces", "description": "Add space characters between pieces of tagged text separated only by a gap or a line break (the original's Insert Spaces; defaults as there).", "inputSchema": {"type": "object", "properties": {"missing_width": {"type": "number", "description": "Missing space width, % of height (default 25)"}, "baseline": {"type": "number", "description": "Acceptable base line displacement, % of height (default 50)"}, "truncation": {"type": "number", "description": "Max. truncation of space, % of space width (default 70)"}, "extent": {"type": "number", "description": "Max. extent of space, % of space width (default 500)"}, "force_font": {"type": "boolean", "description": "Write spaces with TagCraft's own space font (default false)"}}}}),
        json!({"name": "ocr", "description": "Read the text in pictures (scanned pages, text drawn as an image) with the Tesseract OCR program. mode 'tags' (default) writes it as invisible text over the picture, one P tag per paragraph, and makes the picture an artifact; mode 'alt' makes it the alternative text of the picture's Figure tag. One Undo step.", "inputSchema": {"type": "object", "properties": {"scope": {"type": "string", "enum": ["page", "all", "figures"], "description": "page: the pictures on one page; all: on every page (default); figures: every Figure tag"}, "page": {"type": "integer", "description": "Page number for scope page (1 = first)"}, "language": {"type": "string", "description": "Tesseract language code such as eng or deu (default: from the document language)"}, "mode": {"type": "string", "enum": ["tags", "alt"]}, "read_again": {"type": "boolean", "description": "Also read pictures that already have an untagged text layer (often a scanner's OCR); that old text becomes an artifact"}}}}),
        json!({"name": "link_table_of_contents", "description": "Link every table-of-contents entry (TOCI) to the heading whose text matches it.", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "create_bookmarks", "description": "Create bookmarks from headings H1 to the given level (existing bookmarks are replaced).", "inputSchema": {"type": "object", "properties": {"levels": {"type": "integer", "description": "1-6, default 6"}}}}),
        json!({"name": "list_fonts", "description": "Each font the pages use, with its character codes and the Unicode text each reads as (null: no mapping).", "inputSchema": {"type": "object", "properties": {"only_unmapped": {"type": "boolean"}}}}),
        json!({"name": "set_unicode_mapping", "description": "Correct what a font's character codes read as. mappings: code in hex (as list_fonts shows) -> text.", "inputSchema": {"type": "object", "properties": {"font_id": {"type": "string"}, "mappings": {"type": "object", "additionalProperties": {"type": "string"}}}, "required": ["font_id", "mappings"]}}),
        json!({"name": "undo", "description": "Undo the last change.", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "save_pdf", "description": "Save the document (to `path`, an absolute path; to the opened file when omitted).", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}}}),
    ];
    for t in list.iter_mut() {
        t["inputSchema"]["additionalProperties"] = json!(false);
    }
    Value::Array(list)
}

fn parse_id(v: &Value) -> Result<ObjectId, String> {
    let s = v.as_str().ok_or("id must be a string like \"12 0\"")?;
    let mut it = s.split_whitespace();
    let n: u32 = it.next().and_then(|x| x.parse().ok()).ok_or(format!("not a tag id: {s}"))?;
    let g: u16 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    Ok((n, g))
}

/// The lines `check` starts with when pages look scanned (empty when none do).
fn scan_note(d: &PdfDoc) -> String {
    let h = crate::ocr::scan_hints(d);
    let mut out = String::new();
    let pages = |p: &[usize]| format!("page{} {}", if p.len() > 1 { "s" } else { "" }, crate::ocr::page_list(p));
    if !h.pictures_only.is_empty() {
        out.push_str(&format!("Pictures but no text on {} (scanned, or text drawn as a picture): a screen reader finds nothing to read there. Run ocr to read them.\n", pages(&h.pictures_only)));
    }
    if !h.hidden_layer.is_empty() {
        out.push_str(&format!("Hidden untagged text over pictures on {} (usually a scanner's own OCR, which can have mistakes): run_tool tag_text_automatically tags it as it is, or ocr with read_again reads the pages again.\n", pages(&h.hidden_layer)));
    }
    out
}

fn show_id(id: ObjectId) -> String {
    format!("{} {}", id.0, id.1)
}

struct Server {
    doc: Option<PdfDoc>,
}

impl Server {
    fn doc(&mut self) -> Result<&mut PdfDoc, String> {
        self.doc.as_mut().ok_or_else(|| "No document is open: call open_pdf first.".to_string())
    }

    fn tag(&mut self, args: &Value) -> Result<(ObjectId, &mut PdfDoc), String> {
        let id = parse_id(&args["id"])?;
        let d = self.doc()?;
        if !d.tree.nodes.contains_key(&id) {
            return Err(format!("There is no tag {}.", show_id(id)));
        }
        Ok((id, d))
    }

    fn call(&mut self, name: &str, args: &Value) -> Result<String, String> {
        match name {
            "open_pdf" => {
                let path = std::path::PathBuf::from(args["path"].as_str().ok_or("path is required")?);
                let bytes = std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
                let d = PdfDoc::load(bytes, Some(path.clone()))?;
                let msg = format!("Opened {} ({} pages, {} tags).", path.display(), d.pages.len(), d.tree.nodes.len());
                self.doc = Some(d);
                Ok(msg)
            }
            "document_info" => {
                let d = self.doc()?;
                let marked = get_dict(&d.doc, &d.catalog(), b"MarkInfo").and_then(|m| get_bool(&d.doc, m, b"Marked")).unwrap_or(false);
                let display = d.viewer_pref(b"DisplayDocTitle").map(|o| matches!(o, Object::Boolean(true))).unwrap_or(false);
                let scan = crate::ocr::scan_hints(d);
                Ok(json!({
                    "file": d.path.as_ref().map(|p| p.display().to_string()),
                    "pages": d.pages.len(),
                    "title": d.title().or_else(|| d.info_title()),
                    "language": d.lang(),
                    "display_title": display,
                    "pdfua_part": d.pdfua_part(),
                    "tagged": marked,
                    "tags": d.tree.nodes.len(),
                    "role_map": d.tree.role_map,
                    "unsaved_changes": d.dirty,
                    "scanned_pages": scan.pictures_only.iter().map(|p| p + 1).collect::<Vec<_>>(),
                    "hidden_text_layer_pages": scan.hidden_layer.iter().map(|p| p + 1).collect::<Vec<_>>(),
                })
                .to_string())
            }
            "check" => {
                let d = self.doc()?;
                let sets: Vec<String> = args["sets"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_lowercase)).collect()).unwrap_or_default();
                let all = sets.is_empty();
                let opt = checks::Options { pdfua: all || sets.iter().any(|s| s == "pdfua"), wcag: all || sets.iter().any(|s| s == "wcag"), quality: all || sets.iter().any(|s| s == "quality"), contrast: true };
                let r = checks::run(d, opt);
                let limit = args["limit"].as_u64().unwrap_or(200) as usize;
                let count = |s: CheckSet, v: Sev| r.issues.iter().filter(|i| i.set == s && i.sev == v).count();
                let mut out = format!("{}\nPDF/UA: {} errors, {} warnings. WCAG: {} errors, {} warnings. Quality: {} errors, {} warnings.\n", r.summary.text(), count(CheckSet::PdfUa, Sev::Fail), count(CheckSet::PdfUa, Sev::Warn), count(CheckSet::Wcag, Sev::Fail), count(CheckSet::Wcag, Sev::Warn), count(CheckSet::Quality, Sev::Fail), count(CheckSet::Quality, Sev::Warn));
                out.push_str(&scan_note(d));
                for i in r.issues.iter().take(limit) {
                    out.push_str(&format!(
                        "[{}] {} {} / {}: {}{}{}\n",
                        i.set.label(),
                        if i.sev == Sev::Fail { "error" } else { "warning" },
                        i.group,
                        i.check,
                        i.msg,
                        i.elem.map(|e| format!(" (tag {})", show_id(e))).unwrap_or_default(),
                        i.page.map(|p| format!(" (page {})", p + 1)).unwrap_or_default()
                    ));
                }
                if r.issues.len() > limit {
                    out.push_str(&format!("… {} more (raise limit to see them)\n", r.issues.len() - limit));
                }
                Ok(out)
            }
            "list_tags" => {
                let d = self.doc()?;
                let (off, lim) = (args["offset"].as_u64().unwrap_or(0) as usize, args["limit"].as_u64().unwrap_or(300) as usize);
                let mut out = String::new();
                for id in d.tree.order.iter().skip(off).take(lim) {
                    let n = &d.tree.nodes[id];
                    let role = if n.role() != n.s { format!(" → {}", n.role()) } else { String::new() };
                    let text = short(d.direct_text(n).trim(), 60);
                    out.push_str(&format!("{}[{}] {}{}", "  ".repeat(n.depth), show_id(*id), n.s, role));
                    if !text.is_empty() {
                        out.push_str(&format!(" \"{text}\""));
                    }
                    if let Some(a) = &n.alt {
                        out.push_str(&format!(" alt=\"{}\"", short(a, 60)));
                    }
                    out.push('\n');
                }
                let total = d.tree.order.len();
                if off + lim < total {
                    out.push_str(&format!("… {} more tags (offset {})\n", total - off - lim, off + lim));
                }
                if total == 0 {
                    out.push_str("This document has no tags.\n");
                }
                Ok(out)
            }
            "get_tag" => {
                let (id, d) = self.tag(args)?;
                let n = &d.tree.nodes[&id];
                Ok(json!({
                    "id": show_id(id), "type": n.s, "role": n.role(), "parent": n.parent.map(show_id),
                    "children": n.elem_kids().map(show_id).collect::<Vec<_>>(),
                    "page": d.first_page_of(id).map(|p| p + 1),
                    "text": d.full_text(id),
                    "Alt": n.alt, "ActualText": n.actual, "E": n.e, "Lang": n.lang, "T": n.t, "ID": n.idstr,
                    "Placement": d.attr(id, "Layout", b"Placement").and_then(|o| name_of(&o)),
                    "Scope": d.attr(id, "Table", b"Scope").and_then(|o| name_of(&o)),
                })
                .to_string())
            }
            "set_tag_property" => {
                let key = args["key"].as_str().ok_or("key is required")?.to_string();
                if !["Alt", "ActualText", "E", "Lang", "T", "ID"].contains(&key.as_str()) {
                    return Err(format!("Unknown property {key}."));
                }
                let value = args["value"].as_str().unwrap_or("").to_string();
                let (id, d) = self.tag(args)?;
                d.set_text(id, &key, if value.is_empty() { None } else { Some(&value) });
                Ok(if value.is_empty() { format!("{key} removed from tag {}.", show_id(id)) } else { format!("{key} of tag {} set.", show_id(id)) })
            }
            "set_tag_type" => {
                let t = args["type"].as_str().ok_or("type is required")?.trim().to_string();
                if t.is_empty() || t.contains(char::is_whitespace) {
                    return Err("type must be one word, like P or H2.".into());
                }
                let (id, d) = self.tag(args)?;
                d.set_type(id, &t);
                Ok(format!("Tag {} is now {t}.", show_id(id)))
            }
            "set_table_cell" => {
                let header = args["header"].as_bool().ok_or("header is required")?;
                let scope = args["scope"].as_str().map(str::to_string);
                let (id, d) = self.tag(args)?;
                d.set_type(id, if header { "TH" } else { "TD" });
                if let Some(s) = &scope {
                    d.set_attr(id, "Table", "Scope", Some(name_obj(s)));
                }
                Ok(format!("Tag {} is now a {} cell{}.", show_id(id), if header { "header" } else { "data" }, scope.map(|s| format!(" with scope {s}")).unwrap_or_default()))
            }
            "set_document" => {
                let d = self.doc()?;
                let mut done = vec![];
                if let Some(t) = args["title"].as_str() {
                    d.snapshot();
                    d.set_title(t);
                    done.push("title");
                }
                if let Some(l) = args["language"].as_str() {
                    if !l.is_empty() && !lang_syntax_ok(l) {
                        return Err(format!("\"{l}\" doesn't look like a language tag (expected e.g. en-US)."));
                    }
                    d.snapshot();
                    d.set_catalog_entry("Lang", if l.is_empty() { None } else { Some(text_obj(l)) });
                    done.push("language");
                }
                if let Some(b) = args["display_title"].as_bool() {
                    d.snapshot();
                    d.set_viewer_pref("DisplayDocTitle", Some(Object::Boolean(b)));
                    done.push("display title");
                }
                d.dirty = true;
                Ok(if done.is_empty() { "Nothing to change.".into() } else { format!("Set: {}.", done.join(", ")) })
            }
            "reading_order" => {
                let d = self.doc()?;
                let lim = args["limit"].as_u64().unwrap_or(400) as usize;
                let mut out = String::new();
                for id in d.tree.order.iter().take(lim) {
                    let n = &d.tree.nodes[id];
                    let text = match (&n.alt, &n.actual) {
                        (Some(a), _) => format!("[{a}]"),
                        (_, Some(a)) => a.clone(),
                        _ => d.direct_text(n).trim().to_string(),
                    };
                    if text.is_empty() && n.role() != "Figure" {
                        continue;
                    }
                    let text = if text.is_empty() { "[Figure without alternative text]".to_string() } else { text };
                    out.push_str(&format!("{}: {}\n", n.role(), text));
                }
                Ok(if out.is_empty() { "Nothing to read: the document has no tagged text.".into() } else { out })
            }
            "run_tool" => {
                let t = args["tool"].as_str().ok_or("tool is required")?;
                let f = SIMPLE_TOOLS.iter().find(|x| x.0 == t).ok_or(format!("Unknown tool {t}."))?.1;
                Ok(self.doc()?.one_step(f))
            }
            "delete_empty_tags" => {
                let d = self.doc()?;
                let types = crate::model::STANDARD_TYPES.iter().filter(|t| !["Figure", "Formula", "Form", "Annot", "Link", "Document"].contains(t)).map(|s| s.to_string()).collect();
                Ok(tools::delete_empty_tags(d, &types, true, true, true))
            }
            "ocr" => {
                let d = self.doc()?;
                let target = match args["scope"].as_str().unwrap_or("all") {
                    "page" => {
                        let p = args["page"].as_u64().unwrap_or(1).max(1) as usize - 1;
                        if p >= d.pages.len() {
                            return Err(format!("The document has {} pages.", d.pages.len()));
                        }
                        crate::ocr::Target::Page(p)
                    }
                    "figures" => crate::ocr::Target::Elements(d.tree.order.iter().copied().filter(|i| d.tree.nodes[i].role() == "Figure").collect()),
                    _ => crate::ocr::Target::AllPages,
                };
                let code = args["language"].as_str().map(String::from).unwrap_or_else(|| crate::ocr::language_for(d.lang().as_deref()).to_string());
                let mode = if args["mode"].as_str() == Some("alt") { crate::ocr::Mode::AltText } else { crate::ocr::Mode::TextTags };
                let redo = args["read_again"].as_bool().unwrap_or(false);
                d.one_step(|d| crate::ocr::run(d, &target, &code, mode, redo))
            }
            "insert_spaces" => {
                let mut o = crate::spaces::SpaceOptions::default();
                let get = |k: &str, max: f64, d: f64| args[k].as_f64().unwrap_or(d).clamp(0.0, max);
                o.missing_width = get("missing_width", 100.0, o.missing_width);
                o.baseline = get("baseline", 100.0, o.baseline);
                o.truncation = get("truncation", 100.0, o.truncation);
                o.extent = get("extent", 1000.0, o.extent);
                o.force_font = args["force_font"].as_bool().unwrap_or(false);
                Ok(crate::spaces::insert_spaces(self.doc()?, o))
            }
            "link_table_of_contents" => {
                let d = self.doc()?;
                let (rows, _) = extra::toc_rows(d);
                if rows.is_empty() {
                    return Ok("This document has no table of contents entries (TOCI tags).".into());
                }
                let pairs: Vec<(ObjectId, ObjectId)> = rows.iter().filter(|r| !r.linked).filter_map(|r| r.target.map(|h| (r.toci, h))).collect();
                let unmatched: Vec<String> = rows.iter().filter(|r| !r.linked && r.target.is_none()).map(|r| format!("{} \"{}\"", show_id(r.toci), short(&r.text, 40))).collect();
                let mut msg = if pairs.is_empty() { "No entries could be matched to a heading.".to_string() } else { extra::link_toc(d, &pairs) };
                if !unmatched.is_empty() {
                    msg.push_str(&format!(" No matching heading for: {}.", unmatched.join(", ")));
                }
                Ok(msg)
            }
            "create_bookmarks" => {
                let n = args["levels"].as_u64().unwrap_or(6).clamp(1, 6) as usize;
                let mut levels = [tools::BookmarkLevel::default(); 6];
                for (i, l) in levels.iter_mut().enumerate() {
                    l.on = i < n;
                }
                Ok(tools::create_bookmarks(self.doc()?, &levels))
            }
            "list_fonts" => {
                let d = self.doc()?;
                let only = args["only_unmapped"].as_bool().unwrap_or(false);
                let fonts: Vec<Value> = extra::fonts_and_codes(d)
                    .iter()
                    .map(|f| {
                        let codes: serde_json::Map<String, Value> = f
                            .codes
                            .iter()
                            .filter(|c| !only || c.1.as_deref().map(|t| t.is_empty() || t.contains('\u{FFFD}')).unwrap_or(true))
                            .map(|(c, t, _)| (if f.two_byte { format!("{c:04X}") } else { format!("{c:02X}") }, json!(t)))
                            .collect();
                        json!({"font_id": show_id(f.id), "name": f.name, "without_unicode": f.unmapped(), "codes": codes})
                    })
                    .collect();
                Ok(Value::Array(fonts).to_string())
            }
            "set_unicode_mapping" => {
                let fid = parse_id(&args["font_id"])?;
                let map = args["mappings"].as_object().ok_or("mappings must be an object of hex code -> text")?;
                let mut edits = vec![];
                for (k, v) in map {
                    let c = u32::from_str_radix(k.trim_start_matches("0x"), 16).map_err(|_| format!("not a hex code: {k}"))?;
                    edits.push((c, v.as_str().unwrap_or("").to_string()));
                }
                Ok(extra::set_unicode(self.doc()?, fid, &edits))
            }
            "undo" => {
                let d = self.doc()?;
                Ok(if d.undo() { "Undone.".into() } else { "Nothing to undo.".into() })
            }
            "save_pdf" => {
                let d = self.doc()?;
                let path = match args["path"].as_str() {
                    Some(p) => std::path::PathBuf::from(p),
                    None => d.path.clone().ok_or("This document has no file yet: give a path.")?,
                };
                d.save(path.clone())?;
                Ok(format!("Saved {}.", path.display()))
            }
            _ => Err(format!("Unknown tool {name}.")),
        }
    }

    fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("");
        let result: Result<Value, (i64, String)> = match method {
            "initialize" => {
                let asked = msg["params"]["protocolVersion"].as_str().unwrap_or(VERSIONS[0]);
                let v = if VERSIONS.contains(&asked) { asked } else { VERSIONS[0] };
                Ok(json!({
                    "protocolVersion": v,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "tagcraft", "title": "TagCraft PDF accessibility editor", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Open a PDF with open_pdf, look at check and list_tags, fix it with the other tools, then save_pdf. Scanned pages (check and document_info name them) have no text until ocr reads them. Tag ids look like \"12 0\". Changes stay in memory until save_pdf."
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tool_list()})),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
                let r = self.call(name, &args);
                let (text, err) = match r {
                    Ok(t) => (t, false),
                    Err(e) => (e, true),
                };
                Ok(json!({"content": [{"type": "text", "text": text}], "isError": err}))
            }
            m if m.starts_with("notifications/") => return None,
            _ => Err((-32601, format!("Method not found: {method}"))),
        };
        let id = id?; // a message without an id is a notification: no answer
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
        })
    }
}

/// Answers one line of input (used by the server loop and the tests).
fn answer(server: &mut Server, line: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Array(batch)) => {
            let out: Vec<Value> = batch.iter().filter_map(|m| server.handle(m)).collect();
            (!out.is_empty()).then_some(Value::Array(out))
        }
        Ok(m) => server.handle(&m),
        Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("Parse error: {e}")}})),
    }
}

pub fn run() {
    let mut server = Server { doc: None };
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    eprintln!("TagCraft MCP server ready (stdio).");
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = answer(&mut server, &line) {
            if writeln!(stdout, "{reply}").and_then(|_| stdout.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(s: &mut Server, v: Value) -> Value {
        answer(s, &v.to_string()).expect("an answer")
    }

    fn call(s: &mut Server, id: i64, name: &str, args: Value) -> (String, bool) {
        let r = ask(s, json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}));
        (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"].as_bool().unwrap())
    }

    #[test]
    fn mcp_session_fixes_and_saves_a_pdf() {
        let dir = std::env::temp_dir().join(format!("tagcraft-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("in.pdf");
        let output = dir.join("out.pdf");
        std::fs::write(&input, crate::sample::sample_pdf()).unwrap();
        let mut s = Server { doc: None };
        let init = ask(&mut s, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(answer(&mut s, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let tools = ask(&mut s, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        assert!(tools["result"]["tools"].as_array().unwrap().len() >= 19);
        // no document yet: a tool error, not a protocol error
        let (t, err) = call(&mut s, 3, "check", json!({}));
        assert!(err && t.contains("open_pdf"));
        let (t, err) = call(&mut s, 4, "open_pdf", json!({"path": input.to_str().unwrap()}));
        assert!(!err, "{t}");
        let (before, _) = call(&mut s, 5, "check", json!({"sets": ["pdfua"]}));
        assert!(before.contains("Alternative text missing for \"Figure\""), "{before}");
        let (tags, _) = call(&mut s, 6, "list_tags", json!({}));
        let fig = tags.lines().find(|l| l.contains("] Figure")).unwrap();
        let id = fig[fig.find('[').unwrap() + 1..fig.find(']').unwrap()].to_string();
        let (t, err) = call(&mut s, 7, "set_tag_property", json!({"id": id, "key": "Alt", "value": "Green hills"}));
        assert!(!err, "{t}");
        call(&mut s, 8, "set_document", json!({"title": "Spring at the Garden", "language": "en-GB", "display_title": true}));
        let (t, _) = call(&mut s, 9, "run_tool", json!({"tool": "add_pdfua_identifier"}));
        assert!(t.contains("added"));
        let (after, _) = call(&mut s, 10, "check", json!({"sets": ["pdfua"]}));
        assert!(!after.contains("Alternative text missing for \"Figure\""));
        let (order, _) = call(&mut s, 11, "reading_order", json!({}));
        assert!(order.contains("Figure: [Green hills]"), "{order}");
        let (t, err) = call(&mut s, 12, "save_pdf", json!({"path": output.to_str().unwrap()}));
        assert!(!err, "{t}");
        let saved = PdfDoc::load(std::fs::read(&output).unwrap(), None).unwrap();
        assert_eq!(saved.lang().as_deref(), Some("en-GB"));
        assert!(saved.pdfua_part().is_some());
        let unknown = ask(&mut s, json!({"jsonrpc": "2.0", "id": 13, "method": "nope"}));
        assert_eq!(unknown["error"]["code"], -32601);
        std::fs::remove_file(&input).ok();
        std::fs::remove_file(&output).ok();
        std::fs::remove_dir(&dir).ok();
    }
}
