//! The kinds of file Word opens as a document, told by what is in them: a `.doc` that holds rich
//! text or a web page is common, as many programs write their reports that way. WordCraft's readers
//! read them all.

use craft_mime::{Body, Part};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use wordcraft_doc::{Block, Document, InlineObject};
use crate::wordweb;
use wordcraft_formats::{html, mht, txt};

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Word 2007 and later; also one protected with a password.
    Package,
    /// Word 97-2003 and before.
    Binary,
    RichText,
    /// A Word XML document: Word 2003's, or a package in one XML file.
    Xml,
    WebPage,
    WebArchive,
    /// A document of the OpenDocument kind under a Word file's name.
    OpenDocument,
    /// Nothing Word opens as a document.
    Unknown,
}

/// The bytes after a mark of their order and white space.
fn start(bytes: &[u8]) -> &[u8] {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    b.trim_ascii_start()
}

/// What `bytes` hold.
pub fn kind(bytes: &[u8]) -> Kind {
    let wide = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        if wordcraft_docx::is_encrypted(bytes) { Kind::Package } else { Kind::Binary }
    } else if craft_doc_binary::is_word2(bytes) {
        Kind::Binary
    } else if bytes.starts_with(b"PK") {
        // The kind of such a package is its first part, as it is.
        let named = bytes.get(30..80).is_some_and(|b| b.starts_with(b"mimetypeapplication/vnd.oasis.opendocument"));
        if named { Kind::OpenDocument } else { Kind::Package }
    } else if start(bytes).starts_with(b"{\\rt") {
        Kind::RichText
    } else if (wide || start(bytes).starts_with(b"<")) && !matches!(wordcraft_docx::sniff_xml(bytes), wordcraft_docx::XmlKind::Other) {
        Kind::Xml
    } else if web_page(bytes) {
        Kind::WebPage
    } else if mht::is_mht(bytes) {
        Kind::WebArchive
    } else {
        Kind::Unknown
    }
}

/// Whether a file starts as a web page does, after an XML declaration and comments.
fn web_page(bytes: &[u8]) -> bool {
    let head = txt::decode(&bytes[..bytes.len().min(8192)]).to_ascii_lowercase();
    let mut t = head.trim_start_matches('\u{FEFF}').trim_start();
    for (from, to) in [("<?", "?>"), ("<!--", "-->"), ("<!--", "-->"), ("<!--", "-->")] {
        if t.starts_with(from) {
            t = t.find(to).map_or("", |i| &t[i + to.len()..]).trim_start();
        }
    }
    ["<!doctype html", "<html"].iter().any(|n| t.strip_prefix(n).is_some_and(|r| r.is_empty() || r.starts_with(|c: char| c.is_ascii_whitespace() || c == '>')))
}

/// Reads a rich text file, a web page or a web archive. Pictures of a web page that are other files
/// are left out: nothing is fetched.
pub fn read(kind: Kind, bytes: &[u8]) -> Result<Document, String> {
    let mut doc = match kind {
        Kind::RichText => return wordcraft_docx::read_with_password(&crate::wordrtf::to_docx(start(bytes))?, None).map_err(|e| e.to_string()),
        Kind::WebArchive => archive(bytes)?,
        Kind::OpenDocument => return Err("This is an OpenDocument file with a Word file's name. TagCraft makes PDFs from Word files.".into()),
        Kind::Unknown => return Err("This is not a Word document, or it is damaged.".into()),
        _ => web(&html::decode_as(bytes, None), &|_| None, Default::default())?,
    };
    fit_pictures(&mut doc);
    Ok(doc)
}

/// A web page, with what Word's own words in it say; `more`: headers, footers and notes it has elsewhere.
fn web(text: &str, pictures: &dyn Fn(&str) -> Option<Arc<Vec<u8>>>, more: HashMap<String, String>) -> Result<Document, String> {
    let (text, mut found) = wordweb::prepare(text);
    for (name, part) in more {
        found.parts.entry(name).or_insert(part);
    }
    let page = wordweb::first_page(&found);
    let mut doc = html::import_on(&text, pictures, &page)?;
    wordweb::finish(&mut doc, &found, &|part| html::import_on(part, pictures, &page).ok());
    Ok(doc)
}

/// A web archive: the page it starts with, the pictures beside it, and the file Word keeps the headers
/// and footers in.
fn archive(bytes: &[u8]) -> Result<Document, String> {
    let message = craft_mime::parse(bytes, &craft_mime::Limits::DEFAULT);
    fn leaves<'a>(part: &'a Part, out: &mut Vec<&'a Part>) {
        match &part.body {
            Body::Data(_) => out.push(part),
            Body::Parts(parts) => parts.iter().for_each(|p| leaves(p, out)),
        }
    }
    fn data(part: &Part) -> &[u8] {
        match &part.body {
            Body::Data(b) => b,
            Body::Parts(_) => &[],
        }
    }
    let is_page = |p: &&Part| matches!(p.declared_media_type(), Some("text/html" | "application/xhtml+xml"));
    let mut all = Vec::new();
    leaves(&message.root, &mut all);
    let Some(root) = craft_mime::start_part(&message.root).or_else(|| all.iter().copied().find(is_page)) else {
        return mht::import(bytes);
    };
    let text = |p: &Part| html::decode_as(data(p), p.content_type.get("charset")).to_string();
    let mut more = HashMap::new();
    for part in all.iter().copied().filter(is_page).filter(|p| !std::ptr::eq(*p, root)) {
        more.extend(wordweb::parts_of(&text(part)));
    }
    let resources = craft_mime::Resources::of(&message.root);
    let base = root.content_location().unwrap_or("");
    let left = Cell::new(1usize << 30);
    let loaded: RefCell<HashMap<*const Part, Arc<Vec<u8>>>> = RefCell::default();
    let pictures = |src: &str| {
        let part = resources.find(src.trim(), base)?;
        if let Some(kept) = loaded.borrow().get(&(part as *const Part)) {
            return Some(kept.clone());
        }
        left.set(left.get().checked_sub(data(part).len())?);
        let copy = Arc::new(data(part).to_vec());
        loaded.borrow_mut().insert(part, copy.clone());
        Some(copy)
    };
    web(&text(root), &pictures, more)
}

/// A part of another kind that Word puts into a document when it opens it (`w:altChunk`).
pub fn chunk(c: &wordcraft_docx::AltChunk) -> Option<Document> {
    let said = c.content_type.to_ascii_lowercase();
    let ending = c.part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let known = match kind(c.bytes) {
        Kind::Unknown if said.starts_with("text/plain") || ending == "txt" => return Some(txt::import(c.bytes)),
        // A piece of a web page need not start as one.
        Kind::Unknown if said.contains("html") || matches!(ending.as_str(), "htm" | "html" | "xhtml") => Kind::WebPage,
        Kind::Xml => return wordcraft_docx::read_xml(c.bytes).ok(),
        Kind::Binary => return wordcraft_docbin::read_with_password(c.bytes, None).ok(),
        Kind::Package | Kind::OpenDocument | Kind::Unknown => return None,
        other => other,
    };
    read(known, c.bytes).ok()
}

/// Makes the pictures in the lines that are wider than the text as wide as it is: these files give them
/// in dots, and Word makes them fit.
fn fit_pictures(doc: &mut Document) {
    let most = doc.sections().iter().map(|(_, s)| s.text_width()).fold(f32::INFINITY, f32::min).clamp(36.0, 4000.0);
    fn blocks(list: &mut [std::sync::Arc<Block>], most: f32) {
        for b in list {
            match std::sync::Arc::make_mut(b) {
                Block::Para(p) => {
                    for o in &mut p.objects {
                        match o {
                            InlineObject::Image { w, h, .. } if w.is_finite() && *w > most => (*h, *w) = ((*h * most / *w).max(1.0), most),
                            _ => {}
                        }
                    }
                }
                Block::Table(t) => {
                    for c in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        blocks(&mut c.blocks, most);
                    }
                }
            }
        }
    }
    blocks(&mut doc.body, most);
}
