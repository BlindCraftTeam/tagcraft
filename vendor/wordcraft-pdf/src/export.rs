use super::exporter::Exporter;
use super::metadata::metadata;
use super::options::{PdfError, PdfOptions};
use super::paint::{clamp_side, ok, rect_path};
use super::{
    DocLayout, Document, FillRule, HashMap, HashSet, KrillaError, LayoutCache, Page, PageSettings, Rect, Size, Transform, WriteError, Writer,
    imposition, krilla, layout, write,
};

/// Lay out `doc` and write it as PDF. Without markup the layout is the final text: tracked
/// deletions are left out, as in Word's "No Markup" view. With `comments` each page carries the
/// markup area with the comment balloons. Page references in the body show their bookmarks'
/// pages, as Word's export fills them in.
pub fn export(doc: &Document, opts: &PdfOptions) -> Result<Vec<u8>, PdfError> {
    export_and_layout(doc, opts).map(|(bytes, _)| bytes)
}

/// Write the PDF and return the layout used to draw it.
pub fn export_and_layout(doc: &Document, opts: &PdfOptions) -> Result<(Vec<u8>, DocLayout), PdfError> {
    write::guard(|| {
        let lay = layout(doc, &mut LayoutCache::new(), &opts.layout_options());
        let (bytes, _) = export_layout_inner(doc, &lay, opts)?;
        Ok((bytes, lay))
    })
}

/// TagCraft: a font the document's text asks for that is not on the computer, and the font its
/// text was drawn in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacedFont {
    pub font: String,
    pub drawn_in: String,
    /// The stand-in was made with the font's own widths (Carlito for Calibri), so the lines break
    /// where they do with the font itself. False for every pair the font library does not know
    /// to measure alike.
    pub same_widths: bool,
    /// Who publishes the font and the publisher's own page that offers it at no charge to
    /// everyone, where the font library lists one.
    pub offered: Option<(String, String)>,
}

/// TagCraft: the fonts the layout replaced, each pair of names once, in the order first met.
fn replaced_fonts(lay: &DocLayout) -> Vec<ReplacedFont> {
    let mut out: Vec<ReplacedFont> = Vec::new();
    for (font, face) in lay.substituted_fonts().into_iter().chain(wordcraft_layout::take_substituted_in_drawings()) {
        let same_widths = wordcraft_fonts::word::metric_compatible(&font, &face.family) || wordcraft_layout::narrowed(&font, &face.family).is_some();
        let offered = wordcraft_fonts::download::download_for(&font).filter(|d| !d.restricted).map(|d| (d.publisher.clone(), d.url.clone()));
        let one = ReplacedFont { font, drawn_in: face.family.clone(), same_widths, offered };
        // a font's regular and bold faces are one font to the reader
        if !out.iter().any(|r| r.font == one.font && r.drawn_in == one.drawn_in) {
            out.push(one);
        }
    }
    out
}

/// TagCraft: the old names of three fonts, each with the font of the same widths that took its
/// place on Windows.
pub const OLD_FONT_NAMES: [(&str, &str); 3] = [("Times", "Times New Roman"), ("Helvetica", "Arial"), ("Courier", "Courier New")];

/// TagCraft: whether the computer has a font of this name (or the document fonts given so far do).
pub fn has_font(family: &str) -> bool {
    wordcraft_fonts::FontDb::global().has_family(family)
}

/// TagCraft: Word on Windows draws text set in Times, Helvetica or Courier in Times New Roman,
/// Arial or Courier New, and so does this where the computer has the newer font and not the old
/// one: the newer font's faces answer to the old name too, from the first Word file on. (Upstream
/// looks for an open font of the same widths and then draws such text in a built-in font, so on
/// Windows a "Times" document came out in Source Serif 4, with other line and page breaks.)
fn old_font_names() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let db = wordcraft_fonts::FontDb::global();
        for (old, new) in OLD_FONT_NAMES {
            if db.has_family(old) || !db.has_family(new) {
                continue;
            }
            let mut files: Vec<(Vec<u8>, String)> = Vec::new();
            for style in ["Regular", "Bold", "Italic", "Bold Italic"] {
                let face = db.face(new, style);
                if face.named(new) && !files.iter().any(|(data, _)| data.as_slice() == face.data()) {
                    files.push((face.data().to_vec(), old.to_string()));
                }
            }
            db.add_document_fonts(files);
        }
    });
}

/// TagCraft: fonts with twins of the same widths that the font library does not know of, each
/// with its twins in the order they are looked for. Arial Narrow's letters are as wide as
/// Helvetica Narrow's, whose free twins are Liberation Sans Narrow, Nimbus Sans Narrow and TeX
/// Gyre Heros Cn (fontconfig's `30-metric-aliases.conf` lists them so).
pub const TWIN_FONTS: [(&str, &[&str]); 2] = [
    ("Arial Narrow", &["Liberation Sans Narrow", "Nimbus Sans Narrow", "TeX Gyre Heros Cn", "Helvetica Narrow"]),
    ("Helvetica Narrow", &["Nimbus Sans Narrow", "TeX Gyre Heros Cn", "Liberation Sans Narrow", "Arial Narrow"]),
];

/// TagCraft: Carlito and Caladea, whose letters are as wide as those of Calibri and Cambria, the
/// fonts Word sets new files in: each with the font it stands in for and its four faces.
const BUILT_IN_TWINS: [(&str, &str, [&[u8]; 4]); 2] = [
    (
        "Calibri",
        "Carlito",
        [
            include_bytes!("../fonts/Carlito-Regular.ttf"),
            include_bytes!("../fonts/Carlito-Bold.ttf"),
            include_bytes!("../fonts/Carlito-Italic.ttf"),
            include_bytes!("../fonts/Carlito-BoldItalic.ttf"),
        ],
    ),
    (
        "Cambria",
        "Caladea",
        [
            include_bytes!("../fonts/Caladea-Regular.ttf"),
            include_bytes!("../fonts/Caladea-Bold.ttf"),
            include_bytes!("../fonts/Caladea-Italic.ttf"),
            include_bytes!("../fonts/Caladea-BoldItalic.ttf"),
        ],
    ),
];

/// TagCraft: the computer's own upright regular face of `font`.
fn upright(font: &str) -> Option<std::sync::Arc<wordcraft_fonts::FontFace>> {
    Some(wordcraft_fonts::FontDb::global().face(font, "Regular")).filter(|f| f.named(font) && f.weight < 600.0 && !f.italic)
}

/// TagCraft: where the computer has neither Calibri's regular face nor Carlito, the built-in
/// Carlito is there to draw it in, and Caladea for Cambria. (Upstream drew Calibri in Helvetica
/// Neue on a Mac without Word and in Arial elsewhere, both wider, so lines broke in other places.)
fn built_in_twins() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let db = wordcraft_fonts::FontDb::global();
        for (font, twin, faces) in BUILT_IN_TWINS {
            if upright(font).is_none() && !db.has_family(twin) {
                db.add_document_fonts(faces.iter().map(|data| (data.to_vec(), twin.to_string())).collect());
            }
        }
    });
}

/// TagCraft: fonts of Word's own that a computer can have in part, without the upright regular face
/// most text is set in (`cambria.ttc`, a font collection, is often left behind when fonts are
/// copied): the name it goes by to the user, and the fonts to draw such text in, each with whether
/// its letters are as wide.
const PART_FONTS: [(&str, &str, &[(&str, bool)]); 2] = [
    ("Cambria", "Cambria Regular", &[("Caladea", true), ("Times New Roman", false), ("Liberation Serif", false)]),
    ("Calibri", "Calibri Regular", &[("Carlito", true), ("Arial", false), ("Liberation Sans", false)]),
];

/// TagCraft: a face that answers to a font's name for its twin.
struct Given {
    face: u32,
    font: &'static str,
    twin: &'static str,
    same_widths: bool,
}

/// TagCraft: the faces that answer to a font's name for its twin.
fn twins_given() -> &'static std::sync::Mutex<Vec<Given>> {
    static GIVEN: std::sync::Mutex<Vec<Given>> = std::sync::Mutex::new(Vec::new());
    &GIVEN
}

/// TagCraft: where a font of [`PART_FONTS`] has no upright regular face, another font's answers to
/// its name for it. (Upstream drew all such text in the bold face.)
fn part_fonts() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let db = wordcraft_fonts::FontDb::global();
        for (font, shown, others) in PART_FONTS {
            if !db.has_family(font) || upright(font).is_some() {
                continue;
            }
            let Some((twin, same_widths, face)) = others.iter().find_map(|(t, same)| Some((*t, *same, upright(t)?))) else { continue };
            db.add_document_fonts(vec![(face.data().to_vec(), font.to_string())]);
            if let Some(face) = upright(font) {
                let face = wordcraft_fonts::FaceRef::of(&face).id();
                twins_given().lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Given { face, font: shown, twin, same_widths });
            }
        }
    });
}

/// TagCraft: how far Arial Narrow's line goes above and below the letters' feet, in ems, as Liberation Sans
/// Narrow, made to match it, has it. (Nimbus Sans Narrow's own line is a twentieth taller.)
const NARROW_LINE: (f64, f64) = (1916.0 / 2048.0, 434.0 / 2048.0);

/// TagCraft: give the font file `data` the line (`up`, `down`), in ems, without leading.
fn set_line(data: &mut [u8], (up, down): (f64, f64)) -> Option<()> {
    let u16_at = |data: &[u8], at: usize| Some(u16::from_be_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?));
    let table = |data: &[u8], tag: &[u8]| {
        let count = usize::from(u16_at(data, 4)?);
        let entry = data.get(12..)?.chunks_exact(16).take(count).find(|e| e.starts_with(tag))?;
        usize::try_from(u32::from_be_bytes(entry.get(8..12)?.try_into().ok()?)).ok()
    };
    let (head, hhea, os2) = (table(data, b"head")?, table(data, b"hhea")?, table(data, b"OS/2")?);
    let em = f64::from(u16_at(data, head + 18)?);
    let (up, down) = ((up * em).round() as i16, (down * em).round() as i16);
    for (at, value) in [(hhea + 4, up), (hhea + 6, -down), (hhea + 8, 0), (os2 + 74, up), (os2 + 76, down)] {
        data.get_mut(at..at + 2)?.copy_from_slice(&value.to_be_bytes());
    }
    Some(())
}

/// TagCraft: where the computer has a twin of a font in [`TWIN_FONTS`] and not the font, the
/// twin's faces answer to the font's name, so the lines break where they do in Word. (Upstream
/// draws such text in a font of other widths: Arial Narrow in Arial, a fifth wider.)
fn twin_fonts() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let db = wordcraft_fonts::FontDb::global();
        for (font, twins) in TWIN_FONTS {
            if db.has_family(font) {
                continue;
            }
            let Some(twin) = twins.iter().copied().find(|t| db.has_family(t)) else { continue };
            let mut files: Vec<Vec<u8>> = Vec::new();
            for style in ["Regular", "Bold", "Italic", "Bold Italic"] {
                let face = db.face(twin, style);
                if face.named(twin) && !files.iter().any(|data| data.as_slice() == face.data()) {
                    files.push(face.data().to_vec());
                }
            }
            let files = files.into_iter().map(|mut data| {
                if font == "Arial Narrow" {
                    set_line(&mut data, NARROW_LINE);
                }
                (data, font.to_string())
            });
            db.add_document_fonts(files.collect());
            let mut given = twins_given().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for style in ["Regular", "Bold", "Italic", "Bold Italic"] {
                let face = db.face(font, style);
                let id = wordcraft_fonts::FaceRef::of(&face).id();
                if face.named(font) && !given.iter().any(|g| g.face == id) {
                    given.push(Given { face: id, font, twin, same_widths: true });
                }
            }
        }
    });
}

/// TagCraft: have every stand-in font in its place. Called before a file is read, as its charts'
/// words are measured while it is.
pub fn ready_fonts() {
    built_in_twins();
    old_font_names();
    twin_fonts();
    part_fonts();
}

thread_local! {
    /// TagCraft: the faces the last PDF written on this thread drew text in.
    static FACES_DRAWN: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// TagCraft: the fonts of [`TWIN_FONTS`] and [`PART_FONTS`] the last PDF drew in a twin.
fn twins_drawn() -> Vec<ReplacedFont> {
    let given = twins_given().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out: Vec<ReplacedFont> = Vec::new();
    FACES_DRAWN.with(|drawn| {
        for g in given.iter().filter(|g| drawn.borrow().contains(&g.face)) {
            if !out.iter().any(|r| r.font == g.font) {
                out.push(ReplacedFont { font: g.font.to_string(), drawn_in: g.twin.to_string(), same_widths: g.same_widths, offered: None });
            }
        }
    });
    out
}

/// TagCraft: lay out `doc` and write it as a tagged PDF whose form fields are drawn for making
/// PDF form fields of them, say where each one is (see [`crate::FormField`]), which fonts were
/// replaced, and which characters no font here has (drawn as empty boxes).
pub fn export_with_fields(doc: &Document, opts: &PdfOptions) -> Result<(Vec<u8>, Vec<crate::FormField>, Vec<ReplacedFont>, wordcraft_layout::MissingGlyphs), PdfError> {
    let opts = PdfOptions { form_fields: true, ..opts.clone() };
    ready_fonts();
    write::guard(|| {
        let lay = layout(doc, &mut LayoutCache::new(), &opts.layout_options());
        let (bytes, fields) = export_layout_inner(doc, &lay, &opts)?;
        let mut replaced = replaced_fonts(&lay);
        replaced.extend(twins_drawn());
        let mut missing = lay.missing_glyphs(doc, &opts.display_options(), None);
        if let Some(wm) = &doc.settings.watermark {
            missing.merge(wordcraft_layout::missing_watermark_glyphs(wm, crate::WATERMARK_MAX_CHARS));
        }
        Ok((bytes, fields, replaced, missing))
    })
}

/// Write an existing layout of `doc` as PDF.
pub fn export_layout(doc: &Document, lay: &DocLayout, opts: &PdfOptions) -> Result<Vec<u8>, PdfError> {
    write::guard(|| export_layout_inner(doc, lay, opts).map(|(bytes, _)| bytes))
}

/// Validate selected pages and retry embedding failures with outlined fonts.
fn export_layout_inner(doc: &Document, lay: &DocLayout, opts: &PdfOptions) -> Result<(Vec<u8>, Vec<crate::FormField>), PdfError> {
    let mut adjusted = opts.clone();
    adjusted.tagged &= adjusted.sheet_copies <= 1;
    let opts = &adjusted;
    let pages: Vec<usize> = match &opts.pages {
        Some(v) => {
            if let Some(bad) = v.iter().find(|p| **p >= lay.pages.len()) {
                return Err(PdfError::BadPage(bad.saturating_add(1)));
            }
            v.clone()
        }
        None => (0..lay.pages.len()).collect(),
    };
    if pages.is_empty() {
        return Err(PdfError::NoPages);
    }
    // krilla subsets fonts only when the document is finished, so one font it can't subset fails
    // the whole export. Draw that font's glyphs as outlines instead and write the document again.
    let mut outlined = HashSet::new();
    loop {
        match write_attempt(doc, lay, opts, &pages, &outlined)? {
            Attempt::Done(bytes, fields) => return Ok((bytes, fields)),
            Attempt::BadFont(id, msg) if outlined.len() < MAX_OUTLINED_FONTS && outlined.insert(id) => {
                log::warn!("PDF: {msg}; its text is drawn as outlines");
            }
            Attempt::BadFont(_, msg) => return Err(PdfError::Write(msg)),
        }
    }
}

/// How many unsubsettable fonts we fall back to outlines for before giving up.
const MAX_OUTLINED_FONTS: usize = 32;

/// One try at writing the PDF.
enum Attempt {
    Done(Vec<u8>, Vec<crate::FormField>),
    /// The face with this id could not be embedded (and why).
    BadFont(u32, String),
}

/// Serialize physical sheet sides while mapping link and outline destinations onto their cells.
fn write_attempt(doc: &Document, lay: &DocLayout, opts: &PdfOptions, pages: &[usize], outlined: &HashSet<u32>) -> Result<Attempt, PdfError> {
    let one_copy = opts.imposition.sheets(lay, pages, opts.paper)?;
    let copies = opts.sheet_copies.clamp(1, 999) as usize;
    if (opts.imposition != imposition::Imposition::Single || copies > 1) && one_copy.len().checked_mul(copies).is_none_or(|n| n > 5000) {
        return Err(PdfError::Write("the print job exceeds 5000 sheet sides".into()));
    }
    let sheets: Vec<_> = if opts.sheet_collate {
        (0..copies).flat_map(|_| one_copy.iter()).collect()
    } else if matches!(opts.imposition, imposition::Imposition::Booklet { .. }) {
        // A booklet's front/back pair must remain one physical sheet even without collation.
        one_copy.chunks(2).flat_map(|pair| (0..copies).flat_map(move |_| pair.iter())).collect()
    } else {
        one_copy.iter().flat_map(|s| std::iter::repeat_n(s, copies)).collect()
    };
    let mut destinations = HashMap::new();
    for (output, sheet) in sheets.iter().enumerate() {
        for slot in &sheet.slots {
            let page = lay.pages.get(slot.page).ok_or(PdfError::BadPage(slot.page.saturating_add(1)))?;
            destinations.entry(slot.page).or_insert((output, Fit::in_slot(page, *slot)));
        }
    }
    let settings = krilla::SerializeSettings { compress_content_streams: opts.compress, enable_tagging: opts.tagged, ..Default::default() };
    let language = doc.styles.default_chr.lang.clone().filter(|l| crate::exporter::names_a_language(l));
    let meta = metadata(doc, opts);
    let titled = meta.title.is_some();
    let mut writer = Writer::new_with_language(settings, meta, language);
    let pdf = writer.document_mut();

    let mut ex = Exporter {
        doc,
        lay,
        opts,
        out_index: destinations,
        fonts: HashMap::new(),
        soft_hyphen_fonts: HashMap::new(),
        font_error: None,
        outlined,
        cmaps: HashMap::new(),
        images: HashMap::new(),
        vectors: HashMap::new(),
        tags: Vec::new(),
        tag_index: HashMap::new(),
        objects: crate::exporter::ObjectLookup::new(doc),
        at: (0, 0),
        links: Vec::new(),
        last_link: None,
        picture_link_at: HashMap::new(),
        figure_links: Vec::new(),
        bookmarks: std::cell::OnceCell::new(),
        label_runs: std::collections::VecDeque::new(),
        lines_drawn: HashMap::new(),
        toc_ranges: std::cell::OnceCell::new(),
        blank_piece: false,
        fields: Vec::new(),
        field_index: HashMap::new(),
        field_tagged: HashSet::new(),
        spots: Vec::new(),
        page_h: 0.0,
        marks: Vec::new(),
        mark_last: None,
        sink: None,
    };
    if let Some(o) = ex.outline(pages) {
        pdf.set_outline(o);
    }
    for sheet in sheets {
        let size = Size::from_wh(clamp_side(sheet.width), clamp_side(sheet.height)).ok_or(PdfError::NoPages)?;
        let mut kp = pdf.start_page_with(PageSettings::new(size));
        let mut annotations = Vec::new();
        let mut surface = kp.surface();
        for slot in &sheet.slots {
            let page = lay.pages.get(slot.page).ok_or(PdfError::BadPage(slot.page.saturating_add(1)))?;
            let fit = Fit::in_slot(page, *slot);
            ex.links.clear();
            let clip = rect_path(&Rect::new(slot.x, slot.y, slot.width, slot.height));
            if let Some(clip) = &clip {
                surface.push_clip_path(clip, &FillRule::NonZero);
            }
            surface.push_transform(&Transform::from_row(fit.k, 0.0, 0.0, fit.k, fit.dx, fit.dy));
            ex.page(&mut surface, page, clamp_side(fit.page_w), clamp_side(page.h));
            surface.pop();
            if clip.is_some() {
                surface.pop();
            }
            if opts.links {
                annotations.extend(ex.annotations(fit));
            }
        }
        surface.finish();
        for (annotation, tag) in annotations {
            if opts.tagged {
                let annot_id = kp.add_tagged_annotation(annotation);
                ex.attach_link_annotation(tag, annot_id);
            } else {
                kp.add_annotation(annotation);
            }
        }
        kp.finish();
    }
    if opts.tagged {
        pdf.set_tag_tree(ex.tag_tree());
    }
    if let Some(error) = ex.font_error {
        return Err(error);
    }
    // TagCraft
    FACES_DRAWN.with(|drawn| *drawn.borrow_mut() = ex.fonts.keys().copied().collect());
    match writer.finish() {
        Ok(bytes) if titled => Ok(Attempt::Done(crate::viewer_prefs::display_doc_title(bytes), ex.fields)),
        Ok(bytes) => Ok(Attempt::Done(bytes, ex.fields)),
        Err(WriteError::Serialization(error)) => match *error {
            KrillaError::Font(font, msg) => {
                let bad = ex.fonts.iter().find(|(_, (_, f))| f.as_ref() == Some(&font));
                match bad {
                    Some((id, (face, _))) => Ok(Attempt::BadFont(*id, format!("font {} {} could not be embedded ({msg})", face.family, face.style))),
                    None => Err(PdfError::Write(format!("a font could not be embedded ({msg})"))),
                }
            }
            error => Err(PdfError::Write(format!("{error:?}"))),
        },
        Err(error) => Err(error.into()),
    }
}

/// How a layout page maps onto its PDF page: a page with a markup area (Print Markup) is scaled
/// by `k` to its paper width and centred vertically (`dy`). With [`PdfOptions::paper`] that
/// sheet is then scaled to the chosen paper and centred on it (`dx`, `dy`). Any other page is
/// drawn as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    /// The PDF page.
    paper_w: f32,
    paper_h: f32,
    /// The document page's width in layout points (without the markup area).
    page_w: f32,
    k: f32,
    dx: f32,
    dy: f32,
}

impl Fit {
    /// The physical output page dimensions, shared with the imposition planner.
    pub(crate) fn paper_size(self) -> (f32, f32) {
        (self.paper_w, self.paper_h)
    }

    /// Fit the complete logical page (including markup) within one fixed sheet cell.
    fn in_slot(page: &Page, slot: imposition::Slot) -> Self {
        let own = Self::of(page, None);
        let k = (slot.width / page.w).min(slot.height / page.h);
        Self {
            paper_w: slot.width,
            paper_h: slot.height,
            page_w: own.page_w,
            k,
            dx: slot.x + (slot.width - page.w * k) / 2.0,
            dy: slot.y + (slot.height - page.h * k) / 2.0,
        }
    }

    /// Map one document page and its markup area onto its requested paper.
    pub(crate) fn of(page: &Page, paper: Option<(f32, f32)>) -> Fit {
        let paper_w = page.w - page.markup;
        let own = if page.markup > 0.0 && ok(page.markup) && ok(page.w) && paper_w > 1.0 {
            let k = paper_w / page.w;
            Fit { paper_w, paper_h: page.h, page_w: paper_w, k, dx: 0.0, dy: page.h * (1.0 - k) / 2.0 }
        } else {
            Fit { paper_w: page.w, paper_h: page.h, page_w: page.w, k: 1.0, dx: 0.0, dy: 0.0 }
        };
        let Some((w, h)) = paper else { return own };
        let f = wordcraft_geom::fit_to_paper(own.paper_w, own.paper_h, w, h);
        Fit { paper_w: f.paper_w, paper_h: f.paper_h, page_w: own.page_w, k: own.k * f.k, dx: f.dx, dy: own.dy * f.k + f.dy }
    }

    /// A layout point on the PDF page.
    pub(crate) fn point(self, x: f32, y: f32) -> (f32, f32) {
        (x * self.k + self.dx, y * self.k + self.dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// N-up fits the whole markup page once, with the same centering as the physical-sheet preview.
    #[test]
    fn imposed_markup_pages_fit_the_slot_without_double_scaling() {
        let page = wordcraft_layout::Page { w: 732.0, h: 792.0, markup: 120.0, ..Default::default() };
        for (width, height, scale) in [(1000.0, 396.0, 0.5), (183.0, 1000.0, 0.25)] {
            let slot = imposition::Slot { page: 0, x: 17.0, y: 23.0, width, height };
            let fit = Fit::in_slot(&page, slot);
            assert!((fit.k - scale).abs() < 0.00001);
            assert!((fit.dx - (17.0 + (width - 732.0 * scale) / 2.0)).abs() < 0.00001);
            assert!((fit.dy - (23.0 + (height - 792.0 * scale) / 2.0)).abs() < 0.00001);
            assert_eq!(fit.page_w, 612.0, "the unscaled document width excludes the balloon area");
            assert_eq!((fit.paper_w, fit.paper_h), (width, height));
        }
    }
}
