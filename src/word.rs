//! Word files (.docx and .doc) made into a tagged PDF: WordCraft's readers read the file, its
//! layout sets the pages, and its PDF writer (vendor/wordcraft-pdf, with TagCraft's tagging)
//! writes them. TagCraft then finishes the PDF with its own tools: the form fields, the figures'
//! boxes, the spaces between words, the title in the window bar and the PDF/UA identifier.

use crate::model::PdfDoc;
use crate::wordkinds::{self, Kind};
use lopdf::Object;
use std::path::Path;

/// The file name endings of Word files: documents and templates, with and without macros, and
/// Word 97-2003's, rich text, and Word's XML documents.
pub const ENDINGS: [&str; 8] = ["docx", "docm", "dotx", "dotm", "doc", "dot", "rtf", "xml"];

/// Whether the file is a Word file, by its name.
pub fn is_word(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDINGS.iter().any(|w| e.eq_ignore_ascii_case(w)))
}

/// Why a Word file was not made into a PDF.
#[derive(Debug, PartialEq)]
pub enum WordError {
    /// The file opens only with a password, and none was given.
    Password,
    /// The password given does not open the file.
    WrongPassword,
    Other(String),
}

impl std::fmt::Display for WordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WordError::Password => f.write_str("The Word file is protected with a password."),
            WordError::WrongPassword => f.write_str("The password does not open the Word file."),
            WordError::Other(e) => f.write_str(e),
        }
    }
}

/// A Word 97-2003 file is a compound file (OLE); so is a .docx protected with a password, which
/// its reader opens.
fn is_binary(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) && !wordcraft_docx::is_encrypted(bytes)
}

/// Whether the Word file opens only with a password.
pub fn needs_password(bytes: &[u8]) -> bool {
    wordcraft_docx::is_encrypted(bytes) || (is_binary(bytes) && wordcraft_docbin::is_encrypted(bytes))
}

/// The Word file as it is, its own text and no more ([`read`]).
pub(crate) fn parse(bytes: &[u8], password: Option<&str>) -> Result<wordcraft_doc::Document, WordError> {
    if needs_password(bytes) && password.is_none() {
        return Err(WordError::Password);
    }
    wordcraft_pdf::ready_fonts();
    // The file's kind is told by how it begins, not by its name.
    let doc = match wordkinds::kind(bytes) {
        Kind::Binary => wordcraft_docbin::read_with_password(bytes, password).map_err(|e| e.to_string()),
        Kind::Package => {
            let options = wordcraft_docx::ReadOptions { password, chunks: Some(&wordkinds::chunk) };
            wordcraft_docx::read_with(bytes, &options).map_err(|e| e.to_string())
        }
        Kind::Xml => wordcraft_docx::read_xml(bytes).map_err(|e| e.to_string()),
        kind => wordkinds::read(kind, bytes),
    };
    // Both readers say these two things in the same words.
    doc.map_err(|e| match e.as_str() {
        wordcraft_docx::PASSWORD_REQUIRED => WordError::Password,
        wordcraft_docx::WRONG_PASSWORD => WordError::WrongPassword,
        _ => WordError::Other(e),
    })
}

/// The Word file at `path`, with the parts that are other files in their places, and the names of those
/// that could not be read.
fn read(bytes: &[u8], password: Option<&str>, path: Option<&Path>) -> Result<(wordcraft_doc::Document, Vec<String>), WordError> {
    let mut doc = parse(bytes, password)?;
    let open = path.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    let mut parts = crate::wordparts::Parts { password, open: open.into_iter().map(|p| p.canonicalize().unwrap_or(p)).collect(), read: 0, missing: Vec::new() };
    parts.bring_in(&mut doc);
    font_table(&mut doc);
    gutter_at_top(&mut doc);
    sheets_and_columns(&mut doc);
    sheets_of_another_size(&mut doc);
    crate::wordgone::leave_out(&mut doc);
    crowded_boxes(&mut doc);
    crate::wordsvg::draw(&mut doc);
    Ok((doc, parts.missing))
}

/// What the file says of its fonts besides their names, from the readers' note: the layout goes by it
/// when the computer does not have a font.
fn font_table(doc: &mut wordcraft_doc::Document) {
    let Some(note) = doc.passthrough.remove("tagcraft:font-table") else { return };
    for line in String::from_utf8_lossy(&note).lines() {
        let mut parts = line.split('\t');
        match (parts.next(), parts.next(), parts.next()) {
            (Some("modern"), Some(font), None) => doc.settings.modern_fonts.push(font.to_string()),
            (Some("other"), Some(font), Some(other)) => doc.settings.font_alt_names.push((font.to_string(), other.to_string())),
            _ => {}
        }
    }
}

/// A gutter at the top of the page is part of the margin there, and moves the header down with it: the
/// layout has gutters on the left.
fn gutter_at_top(doc: &mut wordcraft_doc::Document) {
    if !doc.settings.gutter_at_top {
        return;
    }
    each_section(doc, |s| {
        let gutter = std::mem::take(&mut s.gutter);
        s.margin_top += gutter.copysign(s.margin_top);
        s.header += gutter;
    });
}

/// Pages that are halves of a sheet, and columns that are not made even: the readers' notes of what the
/// file's settings say. A booklet's pages are the halves of a wide sheet, side by side, with their left
/// margins at the fold; "2 pages per sheet" cuts a sheet across its longer side. The PDF has the pages
/// one by one, in the order they are read.
fn sheets_and_columns(doc: &mut wordcraft_doc::Document) {
    let mut said = |entry: &str| doc.passthrough.remove(entry).is_some();
    let (booklet, two, uneven) = (said("tagcraft:booklet"), said("tagcraft:two-pages-a-sheet"), said("tagcraft:columns-as-they-fill"));
    doc.settings.mirror_margins |= booklet;
    if !(booklet || two || uneven) {
        return;
    }
    each_section(doc, |s| {
        if uneven {
            s.balance_columns = Some(false);
        }
        let wide = s.page_w > s.page_h;
        // no narrower than an inch of text
        let room = |side: f32, margins: f32| side / 2.0 - margins >= 72.0;
        if (booklet || two) && wide && room(s.page_w, s.margin_left + s.margin_right + s.gutter) {
            s.page_w /= 2.0;
            s.landscape = false;
        } else if two && !booklet && !wide && room(s.page_h, s.margin_top.abs() + s.margin_bottom.abs()) {
            s.page_h /= 2.0;
            s.landscape = s.page_w > s.page_h;
        }
    });
}

/// A sheet has one size: a section of another size or turned the other way starts a new page, also when
/// it is set to go on from the one before.
fn sheets_of_another_size(doc: &mut wordcraft_doc::Document) {
    let mut before: Option<(f32, f32)> = None;
    each_section(doc, |s| {
        let other = before.is_some_and(|(w, h)| (w - s.page_w).abs() > 0.5 || (h - s.page_h).abs() > 0.5);
        if other && s.start == wordcraft_doc::section::SectionStart::Continuous {
            s.start = wordcraft_doc::section::SectionStart::NextPage;
        }
        before = Some((s.page_w, s.page_h));
    });
}

/// From Word 2013 on, a paragraph that holds four or more floating objects, one of them behind the text,
/// starts as far down as all of them are high together when those that text goes around fill the width
/// of the page. The rule is LibreOffice's finding (its bug 115719), whose test file Word lays out on two
/// pages.
fn crowded_boxes(doc: &mut wordcraft_doc::Document) {
    use wordcraft_doc::{para::Wrap, Block};
    if doc.settings.effective_compat_mode() < 15 {
        return;
    }
    let mut width = doc.last_section.text_width();
    let mut higher: Vec<(usize, f32)> = Vec::new();
    for (i, block) in doc.body.iter().enumerate().rev() {
        let Block::Para(p) = &**block else { continue };
        if let Some(s) = p.section.as_deref() {
            width = s.text_width();
        }
        let floating: Vec<_> = p.objects.iter().filter_map(|o| o.frame()).filter(|(_, _, f)| f.wrap != Wrap::Inline).collect();
        if floating.len() < 4 || !floating.iter().any(|(_, _, f)| f.wrap == Wrap::BehindText) {
            continue;
        }
        let around = floating.iter().filter(|(_, _, f)| !matches!(f.wrap, Wrap::BehindText | Wrap::InFrontOfText));
        let taken: f32 = around.map(|(w, _, f)| w + 2.0 * f.dist).sum();
        if taken >= width {
            higher.push((i, floating.iter().map(|(_, h, _)| h).sum()));
        }
    }
    for (i, height) in higher {
        let Block::Para(p) = std::sync::Arc::make_mut(&mut doc.body[i]) else { continue };
        let own = doc.styles.resolve_para(&p.props).space_before;
        if height > own {
            p.props.space_before = Some(height);
            p.props.space_before_lines = Some(0.0);
            p.props.space_before_auto = Some(false);
        }
    }
}

/// Does `settle` to the settings of each section of the document.
fn each_section(doc: &mut wordcraft_doc::Document, mut settle: impl FnMut(&mut wordcraft_doc::section::SectionProps)) {
    for block in &mut doc.body {
        if matches!(&**block, wordcraft_doc::Block::Para(p) if p.section.is_some()) {
            if let wordcraft_doc::Block::Para(p) = std::sync::Arc::make_mut(block) {
                p.section.as_deref_mut().into_iter().for_each(&mut settle);
            }
        }
    }
    settle(&mut doc.last_section);
}

/// A document whose styles name no language is in the language most of its text is set in.
fn settle_language(doc: &mut wordcraft_doc::Document) {
    use wordcraft_doc::Block;
    fn count(styles: &wordcraft_doc::styles::StyleSheet, blocks: &[std::sync::Arc<Block>], depth: usize, found: &mut std::collections::BTreeMap<String, usize>) {
        for block in blocks {
            match &**block {
                Block::Para(p) => {
                    for r in &p.runs {
                        let said = r.props.lang.clone().or_else(|| styles.resolve_char(p.props.style.as_deref(), &r.props).lang);
                        if let Some(lang) = said.filter(|l| wordcraft_pdf::names_a_language(l)) {
                            *found.entry(lang).or_default() += r.len;
                        }
                    }
                }
                Block::Table(t) if depth < 8 => t.rows.iter().flat_map(|r| &r.cells).for_each(|c| count(styles, &c.blocks, depth + 1, found)),
                Block::Table(_) => {}
            }
        }
    }
    if doc.styles.default_chr.lang.as_deref().is_some_and(wordcraft_pdf::names_a_language) {
        return;
    }
    let mut found = std::collections::BTreeMap::new();
    count(&doc.styles, &doc.body, 0, &mut found);
    // the first of those most used, by name, so that the same file always gives the same PDF
    let most = found.values().copied().max();
    if let Some((lang, _)) = found.into_iter().find(|(_, n)| Some(*n) == most) {
        std::sync::Arc::make_mut(&mut doc.styles).default_chr.lang = Some(lang);
    }
}

/// The document's title: the one in its properties, else its paragraph in the Title style, else
/// its first heading of the first level. A document with none of them gets no title, and the
/// checker asks for one.
fn title(doc: &wordcraft_doc::Document) -> Option<String> {
    let clean = |t: &str| Some(t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty());
    if let Some(t) = clean(&doc.core.title) {
        return Some(t);
    }
    let paras = || doc.body.iter().filter_map(|b| b.as_para());
    let shown = |p: &wordcraft_doc::Paragraph| clean(&p.text.replace(wordcraft_doc::para::OBJ, " "));
    paras()
        .filter(|p| p.props.style.as_deref() == Some("Title"))
        .find_map(shown)
        .or_else(|| paras().filter(|p| doc.styles.resolve_para(&p.props).outline_level == Some(0)).find_map(shown))
}

/// A font the Word file uses that is not on this computer, and the font that stands in for it.
pub use wordcraft_pdf::ReplacedFont;

/// The tagged PDF made from a Word file, and what the user should know about how it was made.
pub struct Made {
    pub pdf: Vec<u8>,
    /// The fonts of the Word file that are not on this computer.
    pub replaced_fonts: Vec<ReplacedFont>,
    /// The characters no font of this computer has, which the page shows as empty boxes.
    pub missing: Vec<char>,
    /// The other files a master document is made of that could not be read: they are not in the PDF.
    pub other_files: Vec<String>,
}

impl Made {
    /// Whether a stand-in font may be of other widths than the font itself: lines and pages can
    /// then break in other places than they do in Word.
    pub fn lines_may_differ(&self) -> bool {
        self.replaced_fonts.iter().any(|f| !f.same_widths)
    }

    /// The replaced fonts in one sentence, or nothing when the computer has them all.
    pub fn fonts_line(&self) -> Option<String> {
        let names: Vec<String> = self
            .replaced_fonts
            .iter()
            .map(|f| format!("{} ({}{})", f.font, f.drawn_in, if f.same_widths { ", same widths" } else { "" }))
            .collect();
        (!names.is_empty()).then(|| format!("Fonts not on this computer, with the font drawn instead: {}.", names.join(", ")))
    }

    /// The parts of a master document as a message to read, one file on a line.
    pub fn files_message(&self) -> Option<String> {
        if self.other_files.is_empty() {
            return None;
        }
        let mut text = String::from("This Word file is a master document: parts of it are in other files. TagCraft could not open these, so they are not in the PDF:\n");
        for f in &self.other_files {
            text.push_str(&format!("\n- {f}"));
        }
        text.push_str("\n\nPut them in the same folder as the Word file and open it again.");
        Some(text)
    }

    /// The characters no font here has as a message to read, one script on a line.
    pub fn missing_message(&self) -> Option<String> {
        use unicode_script::{Script, UnicodeScript};
        /// How many characters of a script are written out.
        const SHOWN: usize = 12;
        if self.missing.is_empty() {
            return None;
        }
        let mut scripts: Vec<(String, Vec<char>)> = Vec::new();
        for &c in &self.missing {
            let name = match c.script() {
                Script::Common | Script::Inherited | Script::Unknown => "Signs".to_string(),
                Script::Han => "Chinese characters".to_string(),
                script => script.full_name().replace('_', " "),
            };
            match scripts.iter_mut().find(|(n, _)| *n == name) {
                Some((_, all)) => all.push(c),
                None => scripts.push((name, vec![c])),
            }
        }
        let mut text = String::from("No font on this computer has some characters of the Word file. Each of them is an empty box on the page; a screen reader still gets the character itself:\n");
        for (name, all) in scripts {
            // the code too: a character no font has shows as a box in this message as well
            let shown: Vec<String> = all.iter().take(SHOWN).map(|c| format!("{c} (U+{:04X})", u32::from(*c))).collect();
            text.push_str(&format!("\n- {name}: {}", shown.join(", ")));
            if all.len() > SHOWN {
                text.push_str(&format!(" and {} more", all.len() - SHOWN));
            }
        }
        text.push_str("\n\nTo see them on the page, install a font that has them and open the Word file again.");
        Some(text)
    }

    /// The replaced fonts as a message to read, one font on a line.
    pub fn fonts_message(&self) -> Option<String> {
        if self.replaced_fonts.is_empty() {
            return None;
        }
        let mut text = String::from("The Word file uses fonts that are not on this computer. TagCraft drew their text in other fonts:\n");
        for f in &self.replaced_fonts {
            let widths = if f.same_widths { ", which has the same widths" } else { "" };
            text.push_str(&format!("\n- {}: drawn in {}{widths}", f.font, f.drawn_in));
            if let Some((publisher, page)) = &f.offered {
                text.push_str(&format!(". {publisher} offers it at no charge: {page}"));
            }
        }
        text.push_str(if self.lines_may_differ() {
            "\n\nWhere the widths differ, lines and pages can break in other places than they do in Word. To get Word's own, install the fonts and open the Word file again."
        } else {
            "\n\nThe lines break where they do in Word. The letters can look a little different."
        });
        Some(text)
    }
}

/// The Word file's bytes as a tagged PDF.
pub fn to_pdf(bytes: &[u8], password: Option<&str>) -> Result<Vec<u8>, WordError> {
    make(bytes, password).map(|made| made.pdf)
}

/// The Word file's bytes as a tagged PDF, with the fonts that were replaced.
pub fn make(bytes: &[u8], password: Option<&str>) -> Result<Made, WordError> {
    make_at(bytes, password, None)
}

/// The same for the file at `path`: the other files it is made of are looked for from its folder.
pub fn make_at(bytes: &[u8], password: Option<&str>, path: Option<&Path>) -> Result<Made, WordError> {
    // what a file that failed half way left
    wordcraft_pdf::take_substituted_in_drawings();
    let (mut doc, other_files) = read(bytes, password, path)?;
    wordcraft_pdf::settle_letters(&mut doc);
    wordcraft_pdf::settle_side_frames(&mut doc);
    settle_language(&mut doc);
    crate::wordshown::show(&mut doc);
    crate::wordink::light_on_dark(&mut doc);
    let options = wordcraft_pdf::PdfOptions { title: title(&doc), ..Default::default() };
    let (pdf, fields, replaced_fonts, missing) = wordcraft_pdf::export_with_fields(&doc, &options).map_err(|e| WordError::Other(e.to_string()))?;
    let pdf = finish(pdf, &fields).map_err(WordError::Other)?;
    let missing = missing.chars.into_iter().map(|(c, _)| c).collect();
    Ok(Made { pdf, replaced_fonts, missing, other_files })
}

/// What the PDF writer leaves to TagCraft's own tools.
fn finish(pdf: Vec<u8>, fields: &[wordcraft_pdf::FormField]) -> Result<Vec<u8>, String> {
    let mut d = PdfDoc::load(pdf, None)?;
    // the document's form fields as PDF form fields
    crate::wordfields::place(&mut d, fields);
    // a figure's bounding box, and its place among the blocks (also a note's)
    let figures: Vec<_> = d.tree.order.iter().copied().filter(|id| d.tree.nodes[id].role() == "Figure").collect();
    d.lay_out_all(&figures);
    crate::tools::fix_placement(&mut d);
    // Words a line break or a tab apart are read apart. However wide a gap in a line is, it is a
    // tab's: Word's own spaces are written as spaces.
    crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions { extent: 1e9, ..Default::default() });
    level_headings(&mut d);
    if d.title().is_some() {
        d.set_viewer_pref("DisplayDocTitle", Some(Object::Boolean(true)));
    }
    d.add_pdfua_identifier();
    d.to_bytes()
}

/// Makes the heading levels go down one at a time from H1, as PDF/UA asks (7.4.2): a Word file
/// may start at Heading 2, or go from Heading 1 to Heading 3. Each heading takes the level of
/// how many headings it stands under, so headings that follow the rule keep their levels.
fn level_headings(d: &mut PdfDoc) -> usize {
    let level = |role: &str| role.strip_prefix('H').and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=6).contains(n));
    // the levels, as the document has them, of the headings the one being read stands under
    let mut over: Vec<usize> = vec![];
    let mut changes = vec![];
    for id in &d.tree.order {
        let Some(was) = level(d.tree.nodes[id].role()) else { continue };
        while over.last().is_some_and(|l| *l >= was) {
            over.pop();
        }
        over.push(was);
        if over.len() != was {
            changes.push((*id, format!("H{}", over.len())));
        }
    }
    for (id, s) in &changes {
        if let Ok(tag) = d.doc.get_dictionary_mut(*id) {
            tag.set("S", crate::util::name_obj(s));
        }
    }
    if !changes.is_empty() {
        d.touched();
        d.refresh_tree();
    }
    changes.len()
}

#[cfg(test)]
#[path = "word_tests.rs"]
pub(crate) mod tests;
