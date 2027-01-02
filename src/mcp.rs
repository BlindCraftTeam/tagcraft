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
const SIMPLE_TOOLS: [(&str, fn(&mut PdfDoc) -> String, &str); 24] = [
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
    ("tag_links", tools::tag_links, "Put every link annotation in a Link tag, inside the tag holding its text (tag the text first); links without a description get their text"),
    ("set_link_contents", tools::set_link_contents, "Give every link annotation a description from its text"),
    ("delete_unreferenced_link_annotations", tools::delete_unreferenced_link_annots, "Delete link annotations that aren't in the tag tree"),
    ("add_note_ids", tools::add_note_ids, "Give every Note tag a unique ID"),
    ("tag_text_automatically", crate::autotag::tag_text, "Tag every untagged text: headings for larger text, paragraphs, lists, tables with their header cells, and links in Link tags; blank filler becomes an artifact (for PDFs with real text but no tags). Pictures and drawings stay untagged. It goes by how the page looks: check the tags and their order after it"),
    ("reset_zooms", tools::reset_zooms, "Set the zoom of every link's XYZ destination to 0, so following a link keeps the reader's zoom"),
    ("fix_cid_to_gid_mapping", extra::fix_cid_to_gid, "Set CIDToGIDMap Identity on embedded Type 2 CID fonts that lack a valid one"),
    ("fix_font_glyph_lists", crate::fontembed::fix_glyph_lists, "Remove each font's CIDSet or CharSet that doesn't list exactly the glyphs its embedded font has (both are optional)"),
    ("flatten_form_xobjects", extra::flatten_forms, "Draw form XObjects into the page content (forms with tagged content are kept)"),
    ("add_pdfua_identifier", add_pdfua, "Write the PDF/UA identifier into the XMP metadata"),
    ("keep_only_regular_form", keep_regular_form, "For a hybrid form (an XFA part and a regular form, as the IRS makes them): remove the XFA part, which can't meet PDF/UA, and keep the regular form with its fields, names and tags; a field without a name first takes the name the XFA part gives it"),
];

fn add_pdfua(d: &mut PdfDoc) -> String {
    if d.pdfua_part().is_some() {
        return "The PDF/UA identifier is already there.".into();
    }
    d.snapshot();
    d.add_pdfua_identifier();
    "PDF/UA identifier added to the XMP metadata.".into()
}

fn keep_regular_form(d: &mut PdfDoc) -> String {
    match crate::forms::xfa_kind(d) {
        None => "This document has no XFA form.".into(),
        Some(false) => "This form is XFA only: it has no regular form to keep, so the XFA part stays. An XFA form can't meet PDF/UA; the form has to be made again as a regular form.".into(),
        Some(true) => {
            d.snapshot();
            crate::forms::xfa_removed(crate::forms::remove_xfa(d))
        }
    }
}

/// Tools that only read: the Content list worked out for them stays good.
const READ_ONLY: [&str; 9] = ["document_info", "check", "list_tags", "get_tag", "reading_order", "list_fonts", "find_fonts", "list_content", "save_pdf"];
/// Tools that keep the Content list up to date themselves.
const CONTENT_TOOLS: [&str; 4] = ["tag_content", "name_field", "name_all_fields", "make_fields"];
/// Tools after which list_content's ids still name the same content: tagging and naming don't
/// renumber the page's items. Every other change may (OCR and Insert Spaces add text, make_fields
/// turns blanks into fields, Undo can take any of them back), so ids have to be listed again.
const KEEP_IDS: [&str; 16] = ["document_info", "check", "list_tags", "get_tag", "reading_order", "list_fonts", "find_fonts", "embed_fonts", "list_content", "save_pdf", "tag_content", "name_field", "name_all_fields", "set_tag_property", "set_tag_type", "set_table_cell"];

/// An entry's id as the content tools show it: "page:item", the page counted from 1.
fn show_key(k: (usize, usize)) -> String {
    format!("{}:{}", k.0 + 1, k.1)
}

fn parse_key(v: &Value) -> Result<(usize, usize), String> {
    let s = v.as_str().ok_or("ids are strings like \"3:12\", as list_content shows them")?;
    let (p, i) = s.trim().trim_matches(['[', ']']).split_once(':').ok_or(format!("not a content id: {s} (ids look like \"3:12\")"))?;
    let p: usize = p.trim().parse().ok().filter(|p| *p > 0).ok_or(format!("not a content id: {s}"))?;
    let i: usize = i.trim().parse().map_err(|_| format!("not a content id: {s}"))?;
    Ok((p - 1, i))
}

fn parse_keys(v: &Value) -> Result<Vec<(usize, usize)>, String> {
    let a = v.as_array().ok_or("ids must be a list of ids like [\"3:12\", \"3:15\"]")?;
    if a.is_empty() {
        return Err("ids is empty: give at least one id from list_content.".into());
    }
    a.iter().map(parse_key).collect()
}

/// One Content list entry as an assistant reads it: its id, what it is, its state, how it looks
/// and where it is, and for untagged content what it looks like it should be.
fn entry_line(d: &PdfDoc, l: &crate::contentlist::Listing, e: &crate::contentlist::Entry) -> String {
    use crate::contentlist::{place_words, state_words, suggest_words, State, Suggest, What};
    let pb = &l.boxes[e.page];
    let place = place_words(&e.bbox, pb);
    let state = match e.state {
        State::Tagged(t) => format!("{} (tag {})", state_words(d, e.state), show_id(t)),
        s => state_words(d, s),
    };
    let mut s = format!("[{}] ", show_key((e.page, e.items[0])));
    match e.what {
        What::Text => {
            if e.unreadable {
                s.push_str("Text that can't be read (its font has no character map; ocr on the page reads it)");
            } else {
                s.push_str(&format!("\"{}\"", short(&e.text, 160)));
            }
            let mut look = vec![];
            if e.size >= l.hints.body_of(e.page) * 1.15 {
                look.push("large".to_string());
            } else if e.size > 0.0 && e.size <= l.hints.body_of(e.page) * 0.85 {
                look.push("small".to_string());
            }
            if e.bold {
                look.push("bold".into());
            }
            look.push(place);
            s.push_str(&format!(" | {state} | {}", look.join(", ")));
            if e.lines.len() > 1 {
                s.push_str(&format!(", {} lines", e.lines.len()));
            }
        }
        What::Picture => {
            let alt = match e.state {
                State::Tagged(t) => d.tree.nodes.get(&t).and_then(|n| n.alt.clone()).filter(|a| !a.trim().is_empty()),
                _ => None,
            };
            s.push_str(&alt.map(|a| format!("Picture, alt \"{}\"", short(&a, 120))).unwrap_or_else(|| "Picture".into()));
            let w = (e.bbox[2] - e.bbox[0]) / (pb[2] - pb[0]).max(1.0);
            s.push_str(&format!(" | {state} | {:.0}% of the page width, {place}", w * 100.0));
        }
        What::Field => {
            let f = e.field.as_ref().unwrap();
            s.push_str(&format!("{} | {state} | {place}", crate::forms::words(f, e.label.as_deref()).trim_end_matches('.')));
            if f.tu.is_none() {
                match crate::forms::offer(f, e.label.as_deref()) {
                    Some(n) => s.push_str(&format!(" | name_field would name it \"{}\"", n.trim())),
                    None => s.push_str(" | nothing to name it from: give name_field a name"),
                }
            }
            return s;
        }
        What::Blank => {
            let b = e.blank.as_ref().unwrap();
            let (what, makes) = match b.kind {
                crate::forms::BlankKind::Line => ("Blank to fill in", "a text field"),
                crate::forms::BlankKind::Box => ("Box to tick", "a check box"),
            };
            s.push_str(&format!("{what} ({}){} | not a form field yet: make_fields makes it {makes} | {place}", b.how, e.label.as_ref().map(|l| format!(", next to \"{l}\"")).unwrap_or_default()));
            return s;
        }
        What::Shapes(n) => {
            s.push_str(&format!("{n} line{} and shape{} | {state}", if n == 1 { "" } else { "s" }, if n == 1 { "" } else { "s" }));
        }
        What::Drawing(_) => {
            let what = match crate::contentlist::alt_of(d, e) {
                Some(a) => format!("Drawing, alt \"{}\"", short(&a, 120)),
                None => crate::contentlist::drawing_words(e, 200),
            };
            let w = (e.bbox[2] - e.bbox[0]) / (pb[2] - pb[0]).max(1.0);
            s.push_str(&format!("{what} | {state} | {:.0}% of the page width, {place}", w * 100.0));
        }
    }
    if e.state.untagged() {
        let (sg, why) = l.suggest(e);
        let repeats = {
            let mut on: Vec<usize> = l.hints.repeats_of(e).iter().map(|k| k.0).collect();
            on.dedup();
            on.len()
        };
        match sg {
            Suggest::Role("P") => s.push_str(" | looks like a paragraph"),
            Suggest::Artifact if repeats > 1 => s.push_str(&format!(" | looks like an artifact: it repeats on {repeats} pages (all_copies marks every copy)")),
            _ => s.push_str(&format!(" | looks like {} ({why})", suggest_words(sg))),
        }
    }
    s
}

/// The next untagged entry after the one holding `last` (page, item), in list order.
fn next_untagged(l: &crate::contentlist::Listing, last: (usize, usize), by_columns: bool) -> Option<&crate::contentlist::Entry> {
    let order = |p: usize| -> Vec<usize> { if by_columns { l.visual[p].clone() } else { (0..l.pages[p].len()).collect() } };
    let mut after = false;
    for p in last.0..l.pages.len() {
        for i in order(p) {
            let e = &l.pages[p][i];
            if after && e.state.untagged() {
                return Some(e);
            }
            after |= p == last.0 && e.items.contains(&last.1);
        }
        // later pages count from their start
        after = true;
    }
    None
}

fn tool_list() -> Value {
    let id_prop = json!({"type": "string", "description": "A tag's id as list_tags shows it, e.g. \"12 0\""});
    let mut list = vec![
        json!({"name": "open_pdf", "description": "Open a PDF file, or a Word file (.docx, .docm, .dotx, .dotm, .doc, .dot, .rtf, .xml), which is made into a tagged PDF with no file of its own until save_pdf is given a path (absolute path); the answer names the Word file's fonts that are not on the computer, with the font drawn instead. Only one document is open at a time; opening another replaces it, unsaved changes are lost.", "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "password": {"type": "string", "description": "For a Word file protected with a password: the password that opens it."}}, "required": ["path"]}}),
        json!({"name": "document_info", "description": "Pages, title, language, PDF/UA identifier, tagged flag, number of tags, unsaved changes, and the pages that look scanned: scanned_pages (pictures, no text: run ocr) and hidden_text_layer_pages (only a scanner's untagged hidden text).", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "check", "description": "Run the accessibility checker (PDF/UA, WCAG, Quality) and list the problems with the tag id each one points at. Starts by naming pages that look scanned and need ocr.", "inputSchema": {"type": "object", "properties": {"sets": {"type": "array", "items": {"type": "string", "enum": ["pdfua", "wcag", "quality"]}, "description": "Which rule sets (default all)"}, "limit": {"type": "integer", "description": "Most problems listed (default 200)"}}}}),
        json!({"name": "list_tags", "description": "The tag tree in reading order: id, type (and the standard role it maps to), text, alternative text.", "inputSchema": {"type": "object", "properties": {"offset": {"type": "integer"}, "limit": {"type": "integer", "description": "Default 300"}}}}),
        json!({"name": "get_tag", "description": "One tag: type, role, parent, children, page, full text and all its properties.", "inputSchema": {"type": "object", "properties": {"id": id_prop}, "required": ["id"]}}),
        json!({"name": "set_tag_property", "description": "Set or clear (empty value) a tag's Alt (alternative text), ActualText, E (expansion), Lang, T (title) or ID.", "inputSchema": {"type": "object", "properties": {"id": id_prop, "key": {"type": "string", "enum": ["Alt", "ActualText", "E", "Lang", "T", "ID"]}, "value": {"type": "string"}}, "required": ["id", "key", "value"]}}),
        json!({"name": "set_tag_type", "description": "Change a tag's structure type (e.g. P to H2).", "inputSchema": {"type": "object", "properties": {"id": id_prop, "type": {"type": "string"}}, "required": ["id", "type"]}}),
        json!({"name": "set_table_cell", "description": "Make a table cell a header (TH) or data cell (TD), optionally with Scope Row, Column or Both.", "inputSchema": {"type": "object", "properties": {"id": id_prop, "header": {"type": "boolean"}, "scope": {"type": "string", "enum": ["Row", "Column", "Both"]}}, "required": ["id", "header"]}}),
        json!({"name": "set_document", "description": "Set document title, language (e.g. en-US) and/or whether viewers show the title instead of the file name.", "inputSchema": {"type": "object", "properties": {"title": {"type": "string"}, "language": {"type": "string"}, "display_title": {"type": "boolean"}}}}),
        json!({"name": "reading_order", "description": "The document as a screen reader would read it, in tag order, one tag per line.", "inputSchema": {"type": "object", "properties": {"limit": {"type": "integer", "description": "Most lines (default 400)"}}}}),
        json!({"name": "list_content", "description": "The page content as a screen reader user moves through it in TagCraft's Content list: every line of text, picture, drawing (a chart or diagram, with its words), form field and blank to fill in, each with an id like \"3:12\" (page 3, item 12), its tag or 'untagged', how it looks and where it is, and for untagged content what it looks like it should be. Untagged text comes a line at a time; tagged text one entry per tag. Use the ids with tag_content, name_field and make_fields. Ids stay the same after tagging; list again after make_fields.", "inputSchema": {"type": "object", "properties": {"page": {"type": "integer", "description": "Only this page (1 = first); default every page"}, "filter": {"type": "string", "enum": ["all", "untagged", "artifacts", "fields"], "description": "fields: form fields and blanks to fill in (default all)"}, "order": {"type": "string", "enum": ["file", "columns"], "description": "file: the order the file draws the page, the reading order most programs write (default); columns: top to bottom, column by column, for pages the file draws out of order. tag_content places new tags by the order listed last."}, "shapes": {"type": "boolean", "description": "List drawn lines and shapes where they come instead of one summary entry per page (default false)"}, "offset": {"type": "integer"}, "limit": {"type": "integer", "description": "Most entries (default 300)"}}}}),
        json!({"name": "tag_content", "description": "Tag content from list_content as one new tag, placed in reading order: after the tag holding the content just before it. Several ids become one tag (the lines of one paragraph, a paragraph running onto the next page). Content already tagged moves into the new tag; artifacts become content again. One undo step. Says what is left untagged on the page and the next untagged entry.", "inputSchema": {"type": "object", "properties": {"ids": {"type": "array", "items": {"type": "string"}, "description": "Content ids from list_content, e.g. [\"1:4\", \"1:7\"]"}, "as": {"type": "string", "description": "A tag type (P, H1 to H6, Figure, Caption, Quote, Code, Formula…); \"list\": an L with one LI per line, a bullet or number set apart becoming the Lbl; \"table\": a Table with a TR for each line and a cell for each column (columns are found from the gaps running down through every row), the first row TH column headers (set_table_cell changes a cell); \"artifact\": not read (page numbers, running headers and footers, decoration); \"suggested\": what list_content says the first id looks like"}, "alt": {"type": "string", "description": "Alternative text for the new tag (a Figure needs it)"}, "all_copies": {"type": "boolean", "description": "With as \"artifact\": also every copy of a running header or footer on the other pages"}, "order": {"type": "string", "enum": ["file", "columns"], "description": "The order that decides where the tag goes (default: the order list_content used last)"}}, "required": ["ids", "as"]}}),
        json!({"name": "name_field", "description": "Give a form field the name screen readers read (TU), and put it in a Form tag after its label in reading order if it isn't in one. For a radio button this names its group, with the question. One undo step.", "inputSchema": {"type": "object", "properties": {"id": {"type": "string", "description": "The field's id from list_content"}, "name": {"type": "string", "description": "The name; default the name it has, else the one list_content offers (the form's own name for it, else the text beside it). An empty name takes it off."}, "required": {"type": "boolean", "description": "Mark the field required or not"}}, "required": ["id"]}}),
        json!({"name": "name_all_fields", "description": "Name every form field that has no name, from what the form offers or the text beside it; put every field that is in no Form tag in one, named here or before; and name radio buttons whose choices say nothing (\"Choice1\") after the text beside them. Fields of a page that share a name, also one the form came with, each get a name of their own. Lists each name given, to check. One undo step.", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "make_fields", "description": "Make form fields from blanks list_content shows (underscores, drawn lines, box characters, drawn boxes): a text field or check box in the blank's place, named from the text beside it, in a Form tag after its label. One undo step. Ids of fields and blanks change: list again afterwards.", "inputSchema": {"type": "object", "properties": {"ids": {"type": "array", "items": {"type": "string"}, "description": "Blank ids from list_content with filter fields. Check each first: lines and boxes in charts and figures can look like blanks."}, "fillable": {"type": "boolean", "description": "true: fields that can be filled in (default); false: keep it a printed form, tagging each blank as a field of a printed form (PrintField)"}, "name": {"type": "string", "description": "For one blank: its name instead of the text beside it"}, "check_box": {"type": "boolean", "description": "For one blank: make a check box (true) or a text field (false) instead of what it looks like"}}, "required": ["ids"]}}),
        json!({"name": "run_tool", "description": "Run one of TagCraft's repair tools that need no options.", "inputSchema": {"type": "object", "properties": {"tool": {"type": "string", "enum": SIMPLE_TOOLS.iter().map(|t| t.0).collect::<Vec<_>>(), "description": SIMPLE_TOOLS.iter().map(|t| format!("{}: {}", t.0, t.2)).collect::<Vec<_>>().join("; ")}}, "required": ["tool"]}}),
        json!({"name": "delete_empty_tags", "description": "Delete tags that hold no content (Figure, Formula, Form, Link, Annot and Document are kept; tags with alternative or actual text are kept).", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "insert_spaces", "description": "Add space characters between pieces of tagged text separated only by a gap or a line break (Insert Spaces, with its defaults).", "inputSchema": {"type": "object", "properties": {"missing_width": {"type": "number", "description": "Missing space width, % of height (default 25)"}, "baseline": {"type": "number", "description": "Acceptable base line displacement, % of height (default 50)"}, "truncation": {"type": "number", "description": "Max. truncation of space, % of space width (default 70)"}, "extent": {"type": "number", "description": "Max. extent of space, % of space width (default 500)"}, "force_font": {"type": "boolean", "description": "Write spaces with TagCraft's own space font (default false)"}}}}),
        json!({"name": "ocr", "description": "Read the text in pictures (scanned pages, text drawn as an image) with the Tesseract OCR program. mode 'tags' (default) writes it as invisible text over the picture, one P tag per paragraph, and makes the picture an artifact; mode 'alt' makes it the alternative text of the picture's Figure tag. One Undo step.", "inputSchema": {"type": "object", "properties": {"scope": {"type": "string", "enum": ["page", "all", "figures"], "description": "page: the pictures on one page; all: on every page (default); figures: every Figure tag"}, "page": {"type": "integer", "description": "Page number for scope page (1 = first)"}, "language": {"type": "string", "description": "Tesseract language code such as eng or deu (default: from the document language)"}, "mode": {"type": "string", "enum": ["tags", "alt"]}, "read_again": {"type": "boolean", "description": "Also read pictures that already have an untagged text layer (often a scanner's OCR); that old text becomes an artifact"}}}}),
        json!({"name": "link_table_of_contents", "description": "Link every table-of-contents entry (TOCI) to the heading whose text matches it.", "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "create_bookmarks", "description": "Create bookmarks from headings H1 to the given level (existing bookmarks are replaced).", "inputSchema": {"type": "object", "properties": {"levels": {"type": "integer", "description": "1-6, default 6"}}}}),
        json!({"name": "list_fonts", "description": "Each font the pages use, with its character codes and the Unicode text each reads as (null: no mapping).", "inputSchema": {"type": "object", "properties": {"only_unmapped": {"type": "boolean"}}}}),
        json!({"name": "set_unicode_mapping", "description": "Correct what a font's character codes read as. mappings: code in hex (as list_fonts shows) -> text.", "inputSchema": {"type": "object", "properties": {"font_id": {"type": "string"}, "mappings": {"type": "object", "additionalProperties": {"type": "string"}}}, "required": ["font_id", "mappings"]}}),
        json!({"name": "find_fonts", "description": "The fonts the pages use without embedding them (the checker's \"Font not embedded\"), each with the font on this computer that has its name (null: not installed, so the user installs it or picks one in its place) and the installed fonts that could stand in for it, best fit first: how many of the characters used they lack, and how many are a different width (a font whose widths match keeps the text where it is).", "inputSchema": {"type": "object", "properties": {"search": {"type": "string", "description": "Offer only installed fonts whose name contains this"}, "font_id": {"type": "string", "description": "Only this font"}}}}),
        json!({"name": "embed_fonts", "description": "Embed fonts the pages use from the fonts on this computer, cut down to the characters the PDF can show; the PDF's widths are kept. Without fonts: each font that is installed under its own name. fonts: font_id (from find_fonts) -> the installed font to embed, by the name find_fonts gives (its own or one in its place; \"\" leaves it). Ask the user before putting another font in a font's place. One undo step.", "inputSchema": {"type": "object", "properties": {"fonts": {"type": "object", "additionalProperties": {"type": "string"}}}}}),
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

/// The open document, its Content list (kept while nothing changes), how list_content last
/// listed it (drawn shapes listed or summed up, the file's order or column by column), and
/// whether the ids it gave still hold: None when they do, else the tool that may have changed
/// them ("" before anything was listed).
#[derive(Default)]
struct Server {
    doc: Option<PdfDoc>,
    listing: Option<crate::contentlist::Listing>,
    shapes: bool,
    by_columns: bool,
    ids_stale: Option<String>,
}

impl Server {
    fn doc(&mut self) -> Result<&mut PdfDoc, String> {
        self.doc.as_mut().ok_or_else(|| "No document is open: call open_pdf first.".to_string())
    }

    /// The document and its Content list, worked out when it isn't known yet.
    fn listing(&mut self) -> Result<(&mut PdfDoc, &crate::contentlist::Listing), String> {
        let shapes = self.shapes;
        let Server { doc, listing, .. } = self;
        let d = doc.as_mut().ok_or_else(|| "No document is open: call open_pdf first.".to_string())?;
        if listing.as_ref().map(|l| l.shapes != shapes).unwrap_or(true) {
            *listing = Some(crate::contentlist::Listing::new(d, shapes));
        }
        Ok((d, listing.as_ref().unwrap()))
    }

    fn by_columns(&self, args: &Value) -> bool {
        match args["order"].as_str() {
            Some("columns") => true,
            Some("file") => false,
            _ => self.by_columns,
        }
    }

    fn call(&mut self, name: &str, args: &Value) -> Result<String, String> {
        let r = self.call_tool(name, args);
        // a change makes the Content list out of date (the content tools see to it themselves)
        if !READ_ONLY.contains(&name) && (!CONTENT_TOOLS.contains(&name) || r.is_err()) {
            self.listing = None;
        }
        if name == "list_content" && r.is_ok() {
            self.ids_stale = None;
        } else if !KEEP_IDS.contains(&name) && self.ids_stale.is_none() {
            self.ids_stale = Some(name.to_string());
        }
        r
    }

    /// Refuses ids when the content may have been renumbered since list_content gave them.
    fn fresh_ids(&self) -> Result<(), String> {
        match self.ids_stale.as_deref() {
            None => Ok(()),
            Some("") | Some("open_pdf") => Err("Call list_content first: the ids come from it.".into()),
            Some(t) => Err(format!("{t} may have renumbered the content: call list_content again and use its new ids.")),
        }
    }

    fn list_content(&mut self, args: &Value) -> Result<String, String> {
        use crate::contentlist::{State, What};
        let filter = args["filter"].as_str().unwrap_or("all");
        if !["all", "untagged", "artifacts", "fields"].contains(&filter) {
            return Err(format!("Unknown filter {filter}: all, untagged, artifacts or fields."));
        }
        if let Some(o) = args["order"].as_str() {
            if o != "file" && o != "columns" {
                return Err(format!("Unknown order {o}: file or columns."));
            }
            self.by_columns = o == "columns";
        }
        if let Some(s) = args["shapes"].as_bool() {
            self.shapes = s;
        }
        let by_columns = self.by_columns;
        let (off, lim) = (args["offset"].as_u64().unwrap_or(0) as usize, args["limit"].as_u64().unwrap_or(300) as usize);
        let (d, l) = self.listing()?;
        let pages: Vec<usize> = match args["page"].as_u64() {
            Some(p) if p >= 1 && (p as usize) <= l.pages.len() => vec![p as usize - 1],
            Some(_) => return Err(format!("The document has {} pages.", l.pages.len())),
            None => (0..l.pages.len()).collect(),
        };
        let shown = |e: &crate::contentlist::Entry| match filter {
            "untagged" => e.state.untagged(),
            "artifacts" => e.state == State::Artifact,
            "fields" => matches!(e.what, What::Field | What::Blank),
            _ => true,
        };
        let mut out = String::new();
        let (mut n, mut last_page) = (0usize, None);
        for &p in &pages {
            let order: Vec<usize> = if by_columns { l.visual[p].clone() } else { (0..l.pages[p].len()).collect() };
            for i in order {
                let e = &l.pages[p][i];
                if !shown(e) {
                    continue;
                }
                n += 1;
                if n <= off || n > off + lim {
                    continue;
                }
                if last_page != Some(p) {
                    last_page = Some(p);
                    let es = &l.pages[p];
                    let untagged = es.iter().filter(|e| e.state.untagged()).count();
                    let warn = if l.scrambled[p] && !by_columns { " (the file draws this page out of reading order: order \"columns\" reads it top to bottom, column by column)" } else { "" };
                    out.push_str(&format!("== page {}: {} entries, {untagged} untagged{warn}\n", p + 1, es.len()));
                }
                out.push_str(&entry_line(d, l, e));
                out.push('\n');
            }
        }
        if n == 0 {
            return Ok(match filter {
                "untagged" => "Nothing is left untagged.".into(),
                "artifacts" => "There are no artifacts.".into(),
                "fields" => "There are no form fields or blanks to fill in.".into(),
                _ => "There is no content.".into(),
            });
        }
        if n > off + lim {
            out.push_str(&format!("… {} more entries (offset {})\n", n - off - lim, off + lim));
        }
        Ok(out)
    }

    fn tag_content(&mut self, args: &Value) -> Result<String, String> {
        use crate::contentlist::{quick_for, QuickTag, What};
        self.fresh_ids()?;
        let mut keys = parse_keys(&args["ids"])?;
        let as_ = args["as"].as_str().ok_or("as is required: a tag type such as P or H2, \"list\", \"artifact\" or \"suggested\".")?.trim().to_string();
        let alt = args["alt"].as_str().map(str::trim).filter(|a| !a.is_empty()).map(String::from);
        let all_copies = args["all_copies"].as_bool().unwrap_or(false);
        let by_columns = self.by_columns(args);
        let (d, l) = self.listing()?;
        let missing: Vec<String> = keys.iter().filter(|k| l.entry(**k).is_none()).map(|k| show_key(*k)).collect();
        if !missing.is_empty() {
            return Err(format!("No content with id {}: ids come from list_content (list again after make_fields).", missing.join(", ")));
        }
        let es = l.entries(&keys);
        if let Some(e) = es.iter().find(|e| matches!(e.what, What::Field | What::Blank)) {
            return Err(format!("{} is a form field or a blank, not page content: name_field names a field and puts it in a Form tag; make_fields makes a blank a field.", show_key((e.page, e.items[0]))));
        }
        let how = match as_.to_lowercase().as_str() {
            "artifact" => QuickTag::Artifact,
            "list" => QuickTag::List,
            "table" => QuickTag::Table,
            "suggested" => quick_for(l.suggest(&es[0]).0),
            _ => {
                if as_.is_empty() || as_.contains(char::is_whitespace) {
                    return Err("as must be one word: a tag type like P or H2, \"list\", \"table\", \"artifact\" or \"suggested\".".into());
                }
                QuickTag::Role(&as_)
            }
        };
        if alt.is_some() && !matches!(how, QuickTag::Role(_)) {
            return Err("alt is for a tag, not a list or an artifact.".into());
        }
        let mut pages = 1;
        if all_copies {
            if how != QuickTag::Artifact {
                return Err("all_copies marks every copy of a running header or footer as an artifact: use it with as \"artifact\".".into());
            }
            let copies: Vec<(usize, usize)> = es.iter().flat_map(|e| l.hints.repeats_of(e).iter().copied()).collect();
            if copies.is_empty() {
                return Err("This text doesn't repeat on other pages: leave out all_copies.".into());
            }
            keys.extend(copies);
            keys.sort_unstable();
            keys.dedup();
            let mut on: Vec<usize> = keys.iter().map(|k| k.0).collect();
            on.dedup();
            pages = on.len();
        }
        let r = l.tag(d, &keys, how, by_columns);
        self.listing = None;
        let t = r?;
        let mut msg = if pages > 1 { format!("Marked as an artifact on {pages} pages.") } else { t.what.clone() };
        if let Some(id) = t.id {
            msg.push_str(&format!(" New tag: {}.", show_id(id)));
            match (&alt, how) {
                (Some(a), _) => {
                    self.doc()?.set_text(id, "Alt", Some(a));
                    msg.push_str(" Alternative text set.");
                }
                (None, QuickTag::Role("Figure")) => msg.push_str(" It needs alternative text: set_tag_property with key Alt."),
                _ => {}
            }
        }
        let (d, l) = self.listing()?;
        let left = l.pages.get(t.last.0).map(|es| es.iter().filter(|e| e.state.untagged()).count()).unwrap_or(0);
        msg.push(' ');
        msg.push_str(&crate::contentlist::left_words(left));
        if let Some(e) = next_untagged(l, t.last, by_columns) {
            msg.push_str(&format!("\nNext untagged: {}", entry_line(d, l, e)));
        }
        Ok(msg)
    }

    fn name_field(&mut self, args: &Value) -> Result<String, String> {
        self.fresh_ids()?;
        let k = parse_key(&args["id"])?;
        let required = args["required"].as_bool();
        let by_columns = self.by_columns(args);
        let (d, l) = self.listing()?;
        let e = l.entry(k).ok_or(format!("No content with id {}: ids come from list_content.", show_key(k)))?;
        let f = e.field.as_ref().ok_or(format!("{} isn't a form field (make_fields makes a blank one).", show_key(k)))?;
        let name = match args["name"].as_str() {
            Some(n) => n.trim().to_string(),
            None => f.tu.clone().or_else(|| crate::forms::offer(f, e.label.as_deref())).ok_or("Nothing on the page names this field: give it a name.")?,
        };
        let tagged = l.set_field(d, k, &name, required, by_columns).unwrap_or(false);
        self.listing = None;
        let mut msg = if name.is_empty() { "Name taken off.".to_string() } else { format!("Named: {name}.") };
        if let Some(r) = required {
            msg.push_str(if r { " Marked required." } else { " Not required." });
        }
        if tagged {
            msg.push_str(" It is in a Form tag now.");
        }
        Ok(msg)
    }

    fn name_all_fields(&mut self, args: &Value) -> Result<String, String> {
        use crate::contentlist::What;
        let by_columns = self.by_columns(args);
        let (d, l) = self.listing()?;
        let fields: Vec<&crate::contentlist::Entry> = l.pages.iter().flatten().filter(|e| e.what == What::Field).collect();
        if fields.is_empty() {
            return Ok("This document has no form fields (list_content with filter fields shows blanks make_fields can turn into fields).".into());
        }
        let keys: Vec<(usize, usize)> = fields.iter().map(|e| (e.page, e.items[0])).collect();
        let no_name: Vec<String> = fields.iter().filter(|e| e.field.as_ref().is_some_and(|f| f.tu.is_none() && crate::forms::offer(f, e.label.as_deref()).is_none())).map(|e| entry_line(d, l, e)).collect();
        let r = l.name_fields(d, &keys, true, by_columns);
        self.listing = None;
        let mut out = match r.named.len() {
            0 => "No field was named.".to_string(),
            1 => "1 field named.".to_string(),
            n => format!("{n} fields named."),
        };
        if r.tagged > 0 {
            out.push_str(&format!(" {} put in Form tags.", r.tagged));
        }
        if r.renamed > 0 {
            out.push_str(&format!(" {} radio button choices named after the text beside them.", r.renamed));
        }
        if r.kept > 0 {
            out.push_str(&format!(" {} already had a name and kept it.", r.kept));
        }
        if r.placed > 0 {
            out.push_str(&format!(" {} of those were in no Form tag and are in one now.", r.placed));
        }
        if !r.named.is_empty() {
            out.push_str("\nNames given (check each; name_field corrects one):\n");
            for (e, n) in &r.named {
                out.push_str(&format!("[{}] {}\n", show_key((e.page, e.items[0])), n.trim()));
            }
        }
        if !r.apart.is_empty() {
            out.push_str("\nThese shared a name with another field of their page and got a name of their own (check each; name_field corrects one):\n");
            for (e, n) in &r.apart {
                out.push_str(&format!("[{}] {}\n", show_key((e.page, e.items[0])), n.trim()));
            }
        }
        if !r.alike.is_empty() {
            out.push_str("\nMore than one field of a page has these names; give each field a name of its own with name_field:\n");
            for (p, n) in &r.alike {
                out.push_str(&format!("page {}: {}\n", p + 1, n.trim()));
            }
        }
        if !no_name.is_empty() {
            out.push_str("\nNothing names these, give each a name with name_field:\n");
            for line in no_name {
                out.push_str(&line);
                out.push('\n');
            }
        }
        Ok(out)
    }

    fn make_fields(&mut self, args: &Value) -> Result<String, String> {
        use crate::contentlist::What;
        let fillable = args["fillable"].as_bool().unwrap_or(true);
        let by_columns = self.by_columns(args);
        self.fresh_ids()?;
        let keys = parse_keys(&args["ids"])?;
        let (d, l) = self.listing()?;
        if let Some(k) = keys.iter().find(|k| l.entry(**k).map(|e| e.what != What::Blank).unwrap_or(true)) {
            return Err(format!("{} isn't a blank to fill in: ids come from list_content with filter fields (list again after make_fields).", show_key(*k)));
        }
        let one = match (args["name"].as_str(), args["check_box"].as_bool()) {
            (None, None) => None,
            (name, check) => {
                if keys.len() != 1 {
                    return Err("name and check_box are for one blank: give one id.".into());
                }
                let e = l.entry(keys[0]).unwrap();
                let b = e.blank.as_ref().unwrap();
                Some((name.map(String::from).or_else(|| e.label.clone()).unwrap_or_default(), check.unwrap_or(b.kind == crate::forms::BlankKind::Box)))
            }
        };
        let r = l.make_fields(d, &keys, fillable, one, by_columns);
        self.listing = None;
        let mut out = if fillable { format!("Made {}.", r.kinds()) } else { format!("Tagged {} of a printed form.", r.kinds()) };
        if r.unnamed > 0 {
            out.push_str(&format!(" {} had no text beside them to name them from: name_field names each (list_content with filter fields shows them).", r.unnamed));
        }
        if r.errors > 0 {
            out.push_str(&format!(" {} couldn't be tagged.", r.errors));
        }
        out.push_str(" Ids of fields and blanks have changed: list again before using them.\n");
        for (b, n) in &r.made {
            let what = if b.kind == crate::forms::BlankKind::Box { "check box" } else { "text field" };
            out.push_str(&format!("page {}: {what} {}\n", b.page + 1, if n.trim().is_empty() { "with no name".to_string() } else { format!("\"{}\"", n.trim()) }));
        }
        Ok(out)
    }

    fn tag(&mut self, args: &Value) -> Result<(ObjectId, &mut PdfDoc), String> {
        let id = parse_id(&args["id"])?;
        let d = self.doc()?;
        if !d.tree.nodes.contains_key(&id) {
            return Err(format!("There is no tag {}.", show_id(id)));
        }
        Ok((id, d))
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Result<String, String> {
        match name {
            "open_pdf" => {
                let path = std::path::PathBuf::from(args["path"].as_str().ok_or("path is required")?);
                let bytes = std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
                let (d, msg) = if crate::word::is_word(&path) {
                    // a Word file opens as the tagged PDF made from it
                    let made = crate::word::make_at(&bytes, args["password"].as_str(), Some(&path)).map_err(|e| match e {
                        crate::word::WordError::Password => format!("{e} Give it as password."),
                        _ => e.to_string(),
                    })?;
                    // parts that are other files, which fonts were replaced, and whether lines and pages can
                    // differ from Word's
                    let said: String = [made.files_message(), made.missing_message(), made.fonts_message()].into_iter().flatten().map(|m| format!("\n\n{m}")).collect();
                    let mut d = PdfDoc::load(made.pdf, None)?;
                    d.made_from = Some(path.clone());
                    d.dirty = true;
                    let msg = format!("Made a tagged PDF from {} ({}, {}). It has no file yet: give save_pdf a path.{said}", path.display(), crate::app::counted(d.pages.len(), "page"), crate::app::counted(d.tree.nodes.len(), "tag"));
                    (d, msg)
                } else {
                    let d = PdfDoc::load(bytes, Some(path.clone()))?;
                    let msg = format!("Opened {} ({}, {}).", path.display(), crate::app::counted(d.pages.len(), "page"), crate::app::counted(d.tree.nodes.len(), "tag"));
                    (d, msg)
                };
                *self = Server { doc: Some(d), ..Default::default() };
                Ok(msg)
            }
            "list_content" => self.list_content(args),
            "tag_content" => self.tag_content(args),
            "name_field" => self.name_field(args),
            "name_all_fields" => self.name_all_fields(args),
            "make_fields" => self.make_fields(args),
            "document_info" => {
                let d = self.doc()?;
                let marked = get_dict(&d.doc, &d.catalog(), b"MarkInfo").and_then(|m| get_bool(&d.doc, m, b"Marked")).unwrap_or(false);
                let display = d.viewer_pref(b"DisplayDocTitle").map(|o| matches!(o, Object::Boolean(true))).unwrap_or(false);
                let scan = crate::ocr::scan_hints(d);
                let fields: Vec<crate::forms::Field> = crate::forms::fields(d).into_iter().flatten().collect();
                let xfa = match crate::forms::xfa_kind(d) {
                    None => "none",
                    Some(true) => "hybrid (XFA and a regular form)",
                    Some(false) => "XFA only",
                };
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
                    "form_fields": fields.len(),
                    "form_fields_without_name": fields.iter().filter(|f| f.tu.is_none()).count(),
                    "form_fields_without_tag": fields.iter().filter(|f| f.owner.is_none()).count(),
                    "xfa_form": xfa,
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
            "find_fonts" => {
                use crate::fontembed as fe;
                let d = self.doc()?;
                let faces = fe::installed();
                let only = match args.get("font_id") {
                    Some(v) if !v.is_null() => Some(parse_id(v)?),
                    _ => None,
                };
                let search = args["search"].as_str().unwrap_or("");
                let list: Vec<Value> = fe::needs(d)
                    .iter()
                    .filter(|n| only.map(|o| o == n.id).unwrap_or(true))
                    .map(|n| {
                        let own = fe::find(faces, n.plain_name());
                        let installed = own.map(|i| {
                            let f = &faces[i];
                            let fit = fe::Loaded::light(f, n.kind).map(|l| fe::fit(n, f, &l).words(n));
                            json!({"name": f.label(), "file": f.path.display().to_string(), "embedding_allowed": f.not_allowed().is_none(), "fit": fit})
                        });
                        let offered: Vec<Value> = if n.problem.is_some() {
                            vec![]
                        } else {
                            fe::suggest(n, faces, search, 8).into_iter().filter(|(i, _)| Some(*i) != own).map(|(i, f)| json!({"name": faces[i].label(), "fit": f.words(n), "exact": f.exact()})).collect()
                        };
                        let kind = match n.kind {
                            fe::Kind::Cid => "Type0",
                            fe::Kind::Simple { symbolic: true } => "symbolic",
                            fe::Kind::Simple { symbolic: false } => "simple",
                        };
                        json!({"font_id": show_id(n.id), "name": n.plain_name(), "vertical": n.vertical, "kind": kind, "characters_used": n.used.len(), "form_field_font": n.whole, "installed": installed, "cannot_embed": n.problem, "could_stand_in": offered})
                    })
                    .collect();
                Ok(if list.is_empty() { "Every font the pages use is embedded already.".into() } else { Value::Array(list).to_string() })
            }
            "embed_fonts" => {
                use crate::fontembed as fe;
                let faces = fe::installed();
                let d = self.doc()?;
                let needs = fe::needs(d);
                let mut choices = fe::default_choices(&needs, faces);
                if let Some(map) = args["fonts"].as_object() {
                    for (k, v) in map {
                        let id = parse_id(&json!(k))?;
                        if !needs.iter().any(|n| n.id == id) {
                            return Err(format!("{k} isn't a font find_fonts lists"));
                        }
                        let name = v.as_str().unwrap_or("");
                        if name.trim().is_empty() {
                            choices.insert(id, None);
                            continue;
                        }
                        let i = fe::find(faces, name).ok_or(format!("No installed font is called {name}: find_fonts lists the ones there are."))?;
                        choices.insert(id, Some(i));
                    }
                }
                Ok(fe::embed(d, &choices, faces))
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
                    "instructions": "Open a PDF with open_pdf (a Word file opens as the tagged PDF made from it), look at check and list_tags, fix it with the other tools, then save_pdf. Scanned pages (check and document_info name them) have no text until ocr reads them. To tag by hand or fix a form, list_content shows the page content with ids like \"3:12\" for tag_content, name_field and make_fields. Tag ids look like \"12 0\". Changes stay in memory until save_pdf."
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
    let mut server = Server::default();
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
    fn a_word_file_opens_as_the_tagged_pdf_made_from_it() {
        let dir = std::env::temp_dir().join(format!("tagcraft-mcp-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (input, locked, output) = (dir.join("form.docx"), dir.join("locked.docx"), dir.join("form.pdf"));
        let form = crate::word::tests::form();
        std::fs::write(&input, &form).unwrap();
        std::fs::write(&locked, wordcraft_docx::encrypt(&form, "open sesame").unwrap()).unwrap();
        let mut s = Server::default();
        let (t, err) = call(&mut s, 1, "open_pdf", json!({"path": input.to_str().unwrap()}));
        assert!(!err && t.starts_with("Made a tagged PDF from ") && t.contains("(1 page, ") && t.contains("give save_pdf a path"), "{t}");
        let (t, err) = call(&mut s, 2, "check", json!({}));
        assert!(!err && t.contains("technically accessible"), "{t}");
        // the PDF has no file yet: saving needs a path, and the Word file stays as it was
        let (t, err) = call(&mut s, 3, "save_pdf", json!({}));
        assert!(err && t.contains("give a path"), "{t}");
        let (t, err) = call(&mut s, 4, "save_pdf", json!({"path": output.to_str().unwrap()}));
        assert!(!err, "{t}");
        assert!(std::fs::read(&output).unwrap().starts_with(b"%PDF-"));
        assert_eq!(std::fs::read(&input).unwrap(), form);
        // a protected file says what it needs, and opens with it
        let (t, err) = call(&mut s, 5, "open_pdf", json!({"path": locked.to_str().unwrap()}));
        assert!(err && t.contains("protected with a password") && t.contains("password"), "{t}");
        let (t, err) = call(&mut s, 6, "open_pdf", json!({"path": locked.to_str().unwrap(), "password": "wrong"}));
        assert!(err && t.contains("does not open"), "{t}");
        let (t, err) = call(&mut s, 7, "open_pdf", json!({"path": locked.to_str().unwrap(), "password": "open sesame"}));
        assert!(!err && t.starts_with("Made a tagged PDF from "), "{t}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mcp_session_fixes_and_saves_a_pdf() {
        let dir = std::env::temp_dir().join(format!("tagcraft-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("in.pdf");
        let output = dir.join("out.pdf");
        std::fs::write(&input, crate::sample::sample_pdf()).unwrap();
        let mut s = Server::default();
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
        // fonts: whatever this computer has installed, each unembedded font is listed with an id,
        // and a font id find_fonts doesn't list is refused
        let (t, err) = call(&mut s, 40, "find_fonts", json!({}));
        assert!(!err, "{t}");
        if let Ok(Value::Array(list)) = serde_json::from_str::<Value>(&t) {
            assert!(list.iter().all(|f| f["font_id"].is_string() && f["name"].is_string() && f["could_stand_in"].is_array()), "{t}");
        } else {
            assert_eq!(t, "Every font the pages use is embedded already.");
        }
        let (t, err) = call(&mut s, 41, "embed_fonts", json!({"fonts": {"99999 0": "Arial"}}));
        assert!(err && t.contains("isn't a font find_fonts lists"), "{t}");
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

    /// The id list_content gives the entry whose line contains `text`.
    fn id_of(list: &str, text: &str) -> String {
        let line = list.lines().find(|l| l.contains(text)).unwrap_or_else(|| panic!("{text} not listed:\n{list}"));
        line[line.find('[').unwrap() + 1..line.find(']').unwrap()].to_string()
    }

    #[test]
    fn mcp_tags_a_document_from_its_content() {
        // three pages, each with a running header, a page number, a heading, two lines of one
        // paragraph and a bulleted line (the bullet a piece of its own)
        let page = |n: usize| format!(
            "BT /F1 9 Tf 50 800 Td (Annual Report 2026) Tj ET BT /F1 9 Tf 300 30 Td ({n}) Tj ET \
             BT /F1 20 Tf 50 700 Td (Chapter {n}) Tj ET BT /F1 12 Tf 50 650 Td (The year began with rain) Tj ET \
             BT /F1 12 Tf 50 636 Td (and ended with sun.) Tj ET \
             BT /F1 12 Tf 50 500 Td (\\225) Tj ET BT /F1 12 Tf 62 500 Td (A bulleted point) Tj ET");
        let pages: Vec<String> = (1..=3).map(page).collect();
        let refs: Vec<&str> = pages.iter().map(|s| s.as_str()).collect();
        let mut s = Server { doc: Some(crate::measure::build(&refs, None, Some("en-US"))), ..Default::default() };
        let (list, err) = call(&mut s, 1, "list_content", json!({"page": 1}));
        assert!(!err, "{list}");
        assert!(list.starts_with("== page 1:"), "{list}");
        assert!(list.contains("\"Chapter 1\" | untagged | large, top left | looks like heading 1 (larger text)"), "{list}");
        assert!(list.contains("\"Annual Report 2026\" | untagged | small, top left | looks like an artifact: it repeats on 3 pages (all_copies marks every copy)"), "{list}");
        // the running header on every page at once
        let (t, err) = call(&mut s, 2, "tag_content", json!({"ids": [id_of(&list, "Annual Report")], "as": "artifact", "all_copies": true}));
        assert!(!err && t.starts_with("Marked as an artifact on 3 pages."), "{t}");
        // the heading as suggested, then the paragraph's two lines as one P
        let (t, err) = call(&mut s, 3, "tag_content", json!({"ids": [id_of(&list, "Chapter 1")], "as": "suggested"}));
        assert!(!err && t.starts_with("Tagged as H1.") && t.contains("Next untagged: ["), "{t}");
        let (t, err) = call(&mut s, 4, "tag_content", json!({"ids": [id_of(&list, "The year began"), id_of(&list, "and ended")], "as": "P"}));
        assert!(!err, "{t}");
        let (t, err) = call(&mut s, 5, "tag_content", json!({"ids": [id_of(&list, "A bulleted point")], "as": "list"}));
        assert!(!err && t.starts_with("Tagged as a list of 1 items."), "{t}");
        let (t, err) = call(&mut s, 6, "tag_content", json!({"ids": [id_of(&list, "\"1\"")], "as": "artifact"}));
        assert!(!err && t.contains("Nothing left untagged on this page."), "{t}");
        let (left, _) = call(&mut s, 7, "list_content", json!({"page": 1, "filter": "untagged"}));
        assert_eq!(left, "Nothing is left untagged.");
        let (order, _) = call(&mut s, 8, "reading_order", json!({}));
        assert!(order.starts_with("H1: Chapter 1\nP: The year began with rain and ended with sun.\n"), "{order}");
        assert!(order.contains("A bulleted point") && !order.contains("Annual Report"), "{order}");
        // mistakes are tool errors that say what to do
        let (t, err) = call(&mut s, 9, "tag_content", json!({"ids": ["9:1"], "as": "P"}));
        assert!(err && t.contains("list_content"), "{t}");
        let (t, err) = call(&mut s, 10, "tag_content", json!({"ids": ["1:0"], "as": "two words"}));
        assert!(err && t.contains("one word"), "{t}");
        // undo takes one tag_content back; ids are listed again after it
        call(&mut s, 11, "undo", json!({}));
        let (t, err) = call(&mut s, 11, "tag_content", json!({"ids": ["1:1"], "as": "artifact"}));
        assert!(err && t.starts_with("undo may have renumbered"), "{t}");
        let (left, _) = call(&mut s, 12, "list_content", json!({"page": 1, "filter": "untagged"}));
        assert!(left.contains("\"1\" | untagged"), "{left}");
    }

    #[test]
    fn fields_side_by_side_with_one_name_take_their_columns_words() {
        let at = |x: i32, y: i32, t: &str| format!("BT /F1 9 Tf {x} {y} Td ({t}) Tj ET ");
        let c = [
            at(200, 700, "Dependent 1"), at(320, 700, "Dependent 2"), at(440, 700, "Dependent 3"),
            at(50, 680, "First name"), at(50, 660, "Relationship"),
            at(214, 638, "Student"), at(334, 638, "Student"), at(454, 638, "Student"),
            at(50, 608, "You:"), at(104, 608, "Yes"), at(154, 608, "No"), at(250, 608, "Spouse:"), at(314, 608, "Yes"), at(364, 608, "No"),
            at(50, 580, "Phone"), at(50, 560, "Phone"),
        ].concat();
        let mut fields: Vec<(String, &str, [f64; 4])> = vec![];
        for (row, y) in [(0, 676.0), (1, 656.0)] {
            for (col, x) in [190.0, 310.0, 430.0].into_iter().enumerate() {
                fields.push((format!("t{row}{col}"), "Tx", [x, y, x + 110.0, y + 14.0]));
            }
        }
        for (col, x) in [200.0, 320.0, 440.0].into_iter().enumerate() {
            fields.push((format!("s{col}"), "Btn", [x, 636.0, x + 10.0, 646.0]));
        }
        for (k, x) in [90.0, 140.0, 300.0, 350.0].into_iter().enumerate() {
            fields.push((format!("y{k}"), "Btn", [x, 606.0, x + 10.0, 616.0]));
        }
        fields.push(("p0".into(), "Tx", [90.0, 576.0, 200.0, 590.0]));
        fields.push(("p1".into(), "Tx", [90.0, 556.0, 200.0, 570.0]));
        let named: Vec<(&str, &str, [f64; 4])> = fields.iter().map(|(n, k, r)| (n.as_str(), *k, *r)).collect();
        let mut s = Server { doc: Some(crate::tests::form_of(&c, &named)), ..Default::default() };
        let (said, _) = call(&mut s, 1, "name_all_fields", json!({}));
        let names: Vec<&str> = said.lines().filter(|l| l.starts_with('[')).map(|l| l.split_once("] ").unwrap().1).collect();
        assert_eq!(names, [
            "Dependent 1: First name", "Dependent 2: First name", "Dependent 3: First name",
            "Dependent 1: Relationship", "Dependent 2: Relationship", "Dependent 3: Relationship",
            "Dependent 1: Student", "Dependent 2: Student", "Dependent 3: Student",
            "You: Yes", "You: No", "Spouse: Yes", "Spouse: No", "Phone (1 of 2)", "Phone (2 of 2)",
        ], "{said}");
        // (fields of one name that do not stand side by side, with the same words beside them and no field of
        // another name between them, are numbered)
        assert!(!said.contains("More than one field of a page has these names"), "{said}");
        // names a form came with: those alike get the words beside each, or the field before each
        let c = "BT /F1 10 Tf 50 700 Td (Your first name) Tj ET BT /F1 10 Tf 300 700 Td (Last name) Tj ET BT /F1 10 Tf 50 660 Td (Your partner's first name) Tj ET BT /F1 10 Tf 300 660 Td (Last name) Tj ET \
            BT /F1 10 Tf 50 620 Td (Are you working?) Tj ET BT /F1 10 Tf 50 590 Td (Are you studying?) Tj ET";
        let fields = [("a", "Tx", [50.0, 684.0, 250.0, 698.0]), ("b", "Tx", [300.0, 684.0, 500.0, 698.0]), ("c", "Tx", [50.0, 644.0, 250.0, 658.0]), ("d", "Tx", [300.0, 644.0, 500.0, 658.0]),
            ("e", "Btn", [300.0, 618.0, 310.0, 628.0]), ("f", "Btn", [300.0, 588.0, 310.0, 598.0])];
        let mut d = crate::tests::form_of(c, &fields);
        let ids: Vec<lopdf::ObjectId> = crate::forms::fields(&d)[0].iter().map(|f| f.field).collect();
        for (id, n) in ids.iter().zip(["Your first name", "Last name.", "Your partner's first name", "Last name.", "Check Yes", "Check Yes"]) {
            crate::forms::name_field(&mut d, *id, n, None);
        }
        let mut s = Server { doc: Some(d), ..Default::default() };
        let (said, _) = call(&mut s, 1, "name_all_fields", json!({}));
        let names: Vec<&str> = said.lines().filter(|l| l.starts_with('[')).map(|l| l.split_once("] ").unwrap().1).collect();
        assert_eq!(names, ["Last name, after Your first name", "Last name, after Your partner's first name", "Are you working? Check Yes", "Are you studying? Check Yes"], "{said}");
        assert!(said.starts_with("No field was named.") && said.contains("These shared a name with another field of their page and got a name of their own"), "{said}");
        let (again, _) = call(&mut s, 2, "name_all_fields", json!({}));
        assert!(!again.contains("got a name of their own") && !again.contains("More than one field"), "{again}");
    }

    #[test]
    fn a_sentence_goes_on_over_a_page_break() {
        let one = "BT /F1 12 Tf 50 700 Td (The office that keeps your papers sends each of them back to you because they) Tj ET BT /F1 9 Tf 450 30 Td (Form 12-A) Tj ET";
        let two = "BT /F1 12 Tf 50 700 Td (must stay with the person they were written for.) Tj ET BT /F1 12 Tf 50 660 Td (Another paragraph follows it.) Tj ET";
        let three = "BT /F1 12 Tf 50 700 Td (This page starts a paragraph of its own.) Tj ET";
        let mut s = Server { doc: Some(crate::measure::build(&[one, two, three], None, Some("en-US"))), ..Default::default() };
        call(&mut s, 1, "run_tool", json!({"tool": "tag_text_automatically"}));
        let (order, _) = call(&mut s, 2, "reading_order", json!({}));
        let read: Vec<&str> = order.lines().collect();
        assert_eq!(read, ["P: The office that keeps your papers sends each of them back to you because they must stay with the person they were written for.", "P: Form 12-A", "P: Another paragraph follows it.", "P: This page starts a paragraph of its own."], "{order}");
        let (check, _) = call(&mut s, 3, "check", json!({"sets": ["pdfua"]}));
        assert!(!check.contains("Structural parent tree") && !check.contains("marked content"), "{check}");
        // a heading that only says the section goes on may stand at the top of the next page
        let one = "BT /F1 18 Tf 50 740 Td (How to fill in the form) Tj ET BT /F1 12 Tf 50 700 Td (The office that keeps your papers sends each of them back to you because they) Tj ET";
        let two = "BT /F1 18 Tf 50 740 Td (How to fill in the form \\(continued\\)) Tj ET BT /F1 12 Tf 50 700 Td (must stay with the person they were written for.) Tj ET BT /F1 12 Tf 50 660 Td (Another paragraph follows it.) Tj ET";
        let mut s = Server { doc: Some(crate::measure::build(&[one, two], None, Some("en-US"))), ..Default::default() };
        call(&mut s, 4, "run_tool", json!({"tool": "tag_text_automatically"}));
        let (order, _) = call(&mut s, 5, "reading_order", json!({}));
        let read: Vec<&str> = order.lines().collect();
        assert_eq!(read, ["H1: How to fill in the form", "P: The office that keeps your papers sends each of them back to you because they must stay with the person they were written for.", "H1: How to fill in the form (continued)", "P: Another paragraph follows it."], "{order}");
    }

    #[test]
    fn mcp_fixes_forms() {
        let form_issues = |s: &mut Server| call(s, 99, "check", json!({"sets": ["pdfua"]})).0.lines().filter(|l| l.contains("Form fields") || l.contains("Widget annotations")).count();
        // a form with fields that have no names
        let mut s = Server { doc: Some(crate::tests::made_form()), ..Default::default() };
        let (info, _) = call(&mut s, 1, "document_info", json!({}));
        assert!(info.contains("\"form_fields\":3") && info.contains("\"form_fields_without_name\":3"), "{info}");
        let (list, _) = call(&mut s, 2, "list_content", json!({"filter": "fields"}));
        assert!(list.contains("Text field, no name") && list.contains("name_field would name it \"First name\""), "{list}");
        assert!(form_issues(&mut s) > 0);
        let (t, err) = call(&mut s, 3, "name_field", json!({"id": id_of(&list, "First name"), "required": true}));
        assert!(!err && t == "Named: First name. Marked required. It is in a Form tag now.", "{t}");
        let (t, err) = call(&mut s, 4, "name_all_fields", json!({}));
        assert!(!err && t.starts_with("2 fields named. 2 put in Form tags. 1 already had a name and kept it."), "{t}");
        assert!(t.contains("] Date of birth\n") && t.contains("] Send me news\n"), "{t}");
        assert_eq!(form_issues(&mut s), 0);
        let (t, err) = call(&mut s, 5, "tag_content", json!({"ids": [id_of(&list, "First name")], "as": "P"}));
        assert!(err && t.contains("name_field"), "{t}");
        // fields that have names and no Form tag are put in one, and keep their names
        let mut d = crate::tests::made_form();
        let o = crate::contentlist::owners(&d);
        let fields: Vec<lopdf::ObjectId> = crate::contentlist::all_entries(&d, &o, false)[0].iter().filter_map(|e| e.field.as_ref().map(|f| f.field)).collect();
        for (i, f) in fields.iter().enumerate() {
            crate::forms::name_field(&mut d, *f, &format!("Its own name {i}"), None);
        }
        let mut s = Server { doc: Some(d), ..Default::default() };
        assert!(form_issues(&mut s) > 0);
        let (t, err) = call(&mut s, 20, "name_all_fields", json!({}));
        assert!(!err && t == "No field was named. 3 already had a name and kept it. 3 of those were in no Form tag and are in one now.", "{t}");
        assert_eq!(form_issues(&mut s), 0);
        let (list, _) = call(&mut s, 21, "list_content", json!({"filter": "fields"}));
        assert!(list.contains("Its own name 0") && list.contains("Its own name 2"), "{list}");
        // fields go with the list item that labels them, in the order they are read; a second
        // field after the same words comes after the first
        let c = "BT /F1 12 Tf 50 700 Td (1.) Tj ET BT /F1 12 Tf 70 700 Td (Name of the person applying) Tj ET BT /F1 12 Tf 50 660 Td (2.) Tj ET BT /F1 12 Tf 70 660 Td (Home address of that person) Tj ET BT /F1 12 Tf 50 620 Td (3.) Tj ET BT /F1 12 Tf 70 620 Td (Branch of service) Tj ET BT /F1 12 Tf 50 560 Td (Signed by:) Tj ET";
        let d = crate::tests::form_of(c, &[("name", "Tx", [260.0, 695.0, 400.0, 715.0]), ("street", "Tx", [260.0, 655.0, 400.0, 675.0]), ("city", "Tx", [410.0, 655.0, 550.0, 675.0]), ("who", "Tx", [130.0, 555.0, 300.0, 575.0]), ("when", "Tx", [310.0, 555.0, 400.0, 575.0])]);
        let mut s = Server { doc: Some(d), ..Default::default() };
        call(&mut s, 30, "run_tool", json!({"tool": "tag_text_automatically"}));
        let (t, err) = call(&mut s, 32, "name_all_fields", json!({}));
        assert!(!err && t.starts_with("5 fields named. 5 put in Form tags."), "{t}");
        let (tags, _) = call(&mut s, 33, "list_tags", json!({}));
        let shape: Vec<String> = tags.lines().map(|l| format!("{}{}", " ".repeat((l.len() - l.trim_start().len()) / 2), l.trim_start().split("] ").nth(1).unwrap_or("").split(' ').next().unwrap_or(""))).collect();
        assert_eq!(shape.join("|"), "Document| L|  LI|   Lbl|   LBody|    Form|  LI|   Lbl|   LBody|    Form|    Form|  LI|   Lbl|   LBody| P| Form| Form", "{tags}");
        let (list, _) = call(&mut s, 34, "list_content", json!({"filter": "fields"}));
        let order: Vec<&str> = list.lines().filter(|l| l.contains("Text field")).map(|l| l.split("Form tag (tag ").nth(1).unwrap().split(')').next().unwrap()).collect();
        let in_tree: Vec<&str> = tags.lines().filter(|l| l.contains("] Form")).map(|l| l.trim_start().trim_start_matches('[').split(']').next().unwrap()).collect();
        assert_eq!(order, in_tree, "the Form tags stand in the order the fields are read\n{tags}\n{list}");
        // the words beside a box to tick go on under their first line, where the box stands
        // beside the second
        let c = "BT /F1 12 Tf 50 700 Td (Section 2. The employer signs below.) Tj ET BT /F1 7 Tf 469 64 Td (Check here if you used an) Tj ET BT /F1 7 Tf 469 56 Td (alternative procedure authorized) Tj ET BT /F1 7 Tf 469 48 Td (by DHS to examine documents.) Tj ET";
        let d = crate::tests::form_of(c, &[("alt", "Btn", [456.0, 54.0, 465.0, 63.0])]);
        let mut s = Server { doc: Some(d), ..Default::default() };
        call(&mut s, 40, "run_tool", json!({"tool": "tag_text_automatically"}));
        let (order, _) = call(&mut s, 41, "reading_order", json!({}));
        assert!(order.contains("P: Check here if you used an alternative procedure authorized by DHS to examine documents."), "{order}");
        // a form's name in the middle of its head and its number at the right: one block, then the other
        let c = "BT /F2 14 Tf 190 740 Td (Notice of a Change of Address) Tj ET BT /F1 10 Tf 230 727 Td (Department of Records) Tj ET BT /F1 10 Tf 240 715 Td (Office of Papers) Tj ET BT /F1 8 Tf 480 729 Td (OMB No. 1234-5678) Tj ET BT /F1 8 Tf 480 717 Td (Expires 05/31/2027) Tj ET BT /F1 10 Tf 50 660 Td (Family name:) Tj ET";
        let d = crate::tests::form_of(c, &[("family", "Tx", [130.0, 655.0, 340.0, 675.0])]);
        let mut s = Server { doc: Some(d), ..Default::default() };
        call(&mut s, 50, "run_tool", json!({"tool": "tag_text_automatically"}));
        let (order, _) = call(&mut s, 51, "reading_order", json!({}));
        let read: Vec<&str> = order.lines().map(|l| l.split(": ").nth(1).unwrap_or("")).take(4).collect();
        assert_eq!(read, ["Notice of a Change of Address", "Department of Records", "Office of Papers", "OMB No. 1234-5678 Expires 05/31/2027"], "{order}");
        // a row that ended in its number is over: the sentence under it is a paragraph of its own
        let c = "BT /F1 9 Tf 50 700 Td (26) Tj ET BT /F1 9 Tf 80 700 Td (Estimated tax payments made for the year) Tj ET BT /F1 9 Tf 300 700 Td (. . . . . . . .) Tj ET BT /F1 9 Tf 500 700 Td (26) Tj ET BT /F1 9 Tf 80 689 Td (If you made payments with another person, enter their number:) Tj ET";
        let d = crate::tests::form_of(c, &[("amount", "Tx", [520.0, 696.0, 590.0, 708.0]), ("other", "Tx", [360.0, 685.0, 460.0, 697.0])]);
        let mut s = Server { doc: Some(d), ..Default::default() };
        call(&mut s, 60, "run_tool", json!({"tool": "tag_text_automatically"}));
        let (order, _) = call(&mut s, 61, "reading_order", json!({}));
        assert_eq!(order.lines().filter(|l| l.starts_with("P: ")).count(), 2, "{order}");
        assert!(order.contains("\nP: If you made payments with another person, enter their number:"), "{order}");
        // a page that only looks like a form
        let mut s = Server { doc: Some(crate::tests::paper_form()), ..Default::default() };
        let (list, _) = call(&mut s, 6, "list_content", json!({"filter": "fields"}));
        assert_eq!(list.lines().filter(|l| l.contains("not a form field yet")).count(), 7, "{list}");
        let (t, err) = call(&mut s, 7, "make_fields", json!({"ids": [id_of(&list, "next to \"Name\"")], "name": "Full name"}));
        assert!(!err && t.starts_with("Made a text field."), "{t}");
        // the old ids are gone; the rest, listed again, all at once
        let (t, err) = call(&mut s, 8, "make_fields", json!({"ids": [id_of(&list, "next to \"Address\"")]}));
        assert!(err && t.contains("make_fields may have renumbered the content: call list_content again"), "{t}");
        let (list, _) = call(&mut s, 8, "list_content", json!({"filter": "fields"}));
        let rest: Vec<String> = list.lines().filter(|l| l.contains("not a form field yet")).map(|l| l[1..l.find(']').unwrap()].to_string()).collect();
        assert_eq!(rest.len(), 6, "{list}");
        let (t, err) = call(&mut s, 8, "make_fields", json!({"ids": rest}));
        assert!(!err && t.starts_with("Made 1 text field and 5 check boxes."), "{t}");
        let (list, _) = call(&mut s, 9, "list_content", json!({"filter": "fields"}));
        assert!(list.contains("Text field: Full name") && list.contains("Check box: Owns a car: Yes"), "{list}");
        assert!(!list.contains("not a form field yet"), "{list}");
        assert_eq!(form_issues(&mut s), 0);
    }
}
