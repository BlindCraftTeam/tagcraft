//! OCR for pictures of text (scanned pages, text drawn as an image): TagCraft draws the
//! picture's area of the page at 300 dpi, reads it with Tesseract 5.5.4 (built into TagCraft
//! from third_party/ by build.rs, with the English language file inside the program), and writes
//! the words it reads back into the page as invisible text (text rendering mode 3, the way
//! scanners make "searchable" PDFs) in Tesseract's GlyphLessFont. Each paragraph becomes a P
//! tag; the picture itself becomes an artifact. Or the text becomes a Figure's alternative
//! text.

use crate::content::Kind;
use crate::model::{InsertPos, Kid, PdfDoc};
use crate::util::*;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, ObjectId, Stream, StringFormat};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Tesseract's invisible font (one blank glyph): from Tesseract 5 (`tessdata/pdf.ttf`), Apache-2.0.
const GLYPHLESS: &[u8] = include_bytes!("../assets/fonts/GlyphLessFont.ttf");
/// Resolution the picture is drawn at for Tesseract.
pub const DPI: f64 = 300.0;
/// Pictures smaller than this (points, either side) aren't read.
const MIN_SIDE: f64 = 20.0;
/// Page resource name of the OCR font.
const FONT_RES: &str = "TCOcr";

/// Languages TagCraft can download: Tesseract code, name, ISO 639-1 code of a document.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("eng", "English", "en"),
    ("deu", "German", "de"),
    ("fra", "French", "fr"),
    ("spa", "Spanish", "es"),
    ("ita", "Italian", "it"),
    ("nld", "Dutch", "nl"),
    ("por", "Portuguese", "pt"),
    ("pol", "Polish", "pl"),
    ("ces", "Czech", "cs"),
    ("slk", "Slovak", "sk"),
    ("hun", "Hungarian", "hu"),
    ("ron", "Romanian", "ro"),
    ("swe", "Swedish", "sv"),
    ("dan", "Danish", "da"),
    ("nor", "Norwegian", "no"),
    ("fin", "Finnish", "fi"),
    ("est", "Estonian", "et"),
    ("lav", "Latvian", "lv"),
    ("lit", "Lithuanian", "lt"),
    ("slv", "Slovenian", "sl"),
    ("hrv", "Croatian", "hr"),
    ("srp", "Serbian", "sr"),
    ("bul", "Bulgarian", "bg"),
    ("rus", "Russian", "ru"),
    ("ukr", "Ukrainian", "uk"),
    ("ell", "Greek", "el"),
    ("tur", "Turkish", "tr"),
    ("cat", "Catalan", "ca"),
    ("gle", "Irish", "ga"),
    ("cym", "Welsh", "cy"),
    ("afr", "Afrikaans", "af"),
    ("ara", "Arabic", "ar"),
    ("heb", "Hebrew", "he"),
    ("hin", "Hindi", "hi"),
    ("jpn", "Japanese", "ja"),
    ("kor", "Korean", "ko"),
    ("chi_sim", "Chinese (simplified)", "zh"),
    ("chi_tra", "Chinese (traditional)", "zh-TW"),
    ("vie", "Vietnamese", "vi"),
    ("tha", "Thai", "th"),
];

pub fn language_name(code: &str) -> String {
    LANGUAGES.iter().find(|l| l.0 == code).map(|l| l.1.to_string()).unwrap_or_else(|| code.to_string())
}

/// The Tesseract language for a document language tag (en-US → eng); English when unknown.
pub fn language_for(doc_lang: Option<&str>) -> &'static str {
    let l = doc_lang.unwrap_or("").to_ascii_lowercase();
    if l == "zh-tw" || l == "zh-hant" {
        return "chi_tra";
    }
    let primary = l.split(['-', '_']).next().unwrap_or("");
    let primary = if primary == "nb" || primary == "nn" { "no" } else { primary };
    LANGUAGES.iter().find(|x| x.2 == primary).map(|x| x.0).unwrap_or("eng")
}

/// Where TagCraft keeps the language files it downloads.
pub fn user_dir() -> PathBuf {
    crate::platform::data_home().join(crate::platform::DIR_NAME).join("tessdata")
}

/// Folders more Tesseract language files are looked for in, the user's own first.
fn data_dirs() -> Vec<PathBuf> {
    let mut v = vec![user_dir()];
    if let Some(p) = std::env::var_os("TESSDATA_PREFIX") {
        v.push(PathBuf::from(p));
    }
    v.extend(["/usr/share/tessdata", "/usr/share/tesseract-ocr/5/tessdata", "/usr/share/tesseract-ocr/4.00/tessdata", "/usr/local/share/tessdata", "/opt/homebrew/share/tessdata"].iter().map(PathBuf::from));
    v
}

/// English, built into TagCraft: Tesseract's "fast" English model (tessdata_fast, Apache-2.0).
const BUILTIN_ENG: &[u8] = include_bytes!("../assets/tessdata/eng.traineddata");

/// Available languages: (code, folder holding its .traineddata; empty for the built-in
/// English), without the script-detection pack.
pub fn installed() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = vec![("eng".to_string(), PathBuf::new())];
    for d in data_dirs() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut found: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".traineddata")).map(String::from))
            .filter(|c| c != "osd" && c != "equ")
            .collect();
        found.sort();
        for c in found {
            if !out.iter().any(|(x, _)| *x == c) {
                out.push((c, d.clone()));
            }
        }
    }
    out
}

/// The language file's bytes: the built-in English, or the file in `dir`.
fn language_data(code: &str, dir: &Path) -> Result<Vec<u8>, String> {
    if dir.as_os_str().is_empty() && code == "eng" {
        return Ok(BUILTIN_ENG.to_vec());
    }
    std::fs::read(dir.join(format!("{code}.traineddata"))).map_err(|e| format!("The {} language file couldn't be read: {e}", language_name(code)))
}

/// The OCR engine's name and version. It is part of TagCraft, so it is always there.
pub fn tesseract() -> Result<String, String> {
    // SAFETY: TessVersion returns a static, NUL-terminated string
    let v = unsafe { std::ffi::CStr::from_ptr(ffi::TessVersion()) }.to_string_lossy().into_owned();
    Ok(format!("Tesseract {v}, built into TagCraft"))
}

/// Downloads Tesseract's "fast" language file for `code` from the official tessdata_fast
/// repository into `user_dir()`. Returns where it went.
pub fn download(code: &str) -> Result<PathBuf, String> {
    if !LANGUAGES.iter().any(|l| l.0 == code) {
        return Err(format!("Unknown language {code}."));
    }
    let dir = user_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
    let dest = dir.join(format!("{code}.traineddata"));
    let part = dir.join(format!("{code}.traineddata.part"));
    let url = format!("https://github.com/tesseract-ocr/tessdata_fast/raw/main/{code}.traineddata");
    let failed = || format!("The {} language file couldn't be downloaded from {url}.", language_name(code));
    let mut resp = ureq::get(&url).call().map_err(|e| format!("{} ({e})", failed()))?;
    let bytes = resp.body_mut().with_config().limit(100 * 1024 * 1024).read_to_vec().map_err(|e| format!("{} ({e})", failed()))?;
    if bytes.len() < 100_000 {
        return Err(failed());
    }
    std::fs::write(&part, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Tesseract's C interface (include/tesseract/capi.h), linked statically by build.rs.
mod ffi {
    use std::os::raw::{c_char, c_int, c_uchar};
    #[repr(C)]
    pub struct TessBaseAPI {
        _private: [u8; 0],
    }
    unsafe extern "C" {
        pub fn TessVersion() -> *const c_char;
        pub fn TessBaseAPICreate() -> *mut TessBaseAPI;
        pub fn TessBaseAPIDelete(handle: *mut TessBaseAPI);
        pub fn TessBaseAPIInit5(handle: *mut TessBaseAPI, data: *const c_char, data_size: c_int, language: *const c_char, mode: c_int, configs: *mut *mut c_char, configs_size: c_int, vars_vec: *mut *mut c_char, vars_values: *mut *mut c_char, vars_vec_size: usize, set_only_non_debug_params: c_int) -> c_int;
        pub fn TessBaseAPISetPageSegMode(handle: *mut TessBaseAPI, mode: c_int);
        pub fn TessBaseAPISetImage(handle: *mut TessBaseAPI, imagedata: *const c_uchar, width: c_int, height: c_int, bytes_per_pixel: c_int, bytes_per_line: c_int);
        pub fn TessBaseAPISetSourceResolution(handle: *mut TessBaseAPI, ppi: c_int);
        pub fn TessBaseAPIGetTsvText(handle: *mut TessBaseAPI, page_number: c_int) -> *mut c_char;
        pub fn TessBaseAPIClear(handle: *mut TessBaseAPI);
        pub fn TessDeleteText(text: *const c_char);
        /// Leptonica's message level: 6 (L_SEVERITY_NONE) keeps it quiet
        pub fn setMsgSeverity(newsev: c_int) -> c_int;
    }
}

/// One Tesseract engine with a language loaded.
struct Engine(*mut ffi::TessBaseAPI);

impl Engine {
    fn new(code: &str, data: &[u8]) -> Result<Engine, String> {
        let lang = std::ffi::CString::new(code).map_err(|e| e.to_string())?;
        // SAFETY: plain C calls on a handle this function owns; `data` outlives the call
        unsafe {
            // Leptonica reports features it was built without (TIFF files) on stderr: not useful here
            ffi::setMsgSeverity(6);
            let h = ffi::TessBaseAPICreate();
            if h.is_null() {
                return Err("The OCR engine couldn't be started.".into());
            }
            // OEM 1: the LSTM engine, the only one the "fast" language files have
            let r = ffi::TessBaseAPIInit5(h, data.as_ptr() as *const _, data.len() as i32, lang.as_ptr(), 1, std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
            if r != 0 {
                ffi::TessBaseAPIDelete(h);
                return Err(format!("The {} language file couldn't be loaded.", language_name(code)));
            }
            // PSM 3: find the text blocks on the picture by itself
            ffi::TessBaseAPISetPageSegMode(h, 3);
            Ok(Engine(h))
        }
    }

    /// Tesseract's TSV for an RGB picture drawn at `DPI`.
    fn tsv(&mut self, img: &image::RgbImage) -> String {
        let (w, h) = img.dimensions();
        // SAFETY: the picture's buffer is w*h*3 bytes and lives through the call; the text
        // Tesseract returns is copied, then freed with its own function
        unsafe {
            ffi::TessBaseAPISetImage(self.0, img.as_raw().as_ptr(), w as i32, h as i32, 3, (w * 3) as i32);
            ffi::TessBaseAPISetSourceResolution(self.0, DPI as i32);
            let p = ffi::TessBaseAPIGetTsvText(self.0, 0);
            let out = if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
            if !p.is_null() {
                ffi::TessDeleteText(p);
            }
            ffi::TessBaseAPIClear(self.0);
            out
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the handle was made by TessBaseAPICreate and is deleted once
        unsafe { ffi::TessBaseAPIDelete(self.0) }
    }
}

/// One word Tesseract read: text and box in PDF points.
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub bbox: [f64; 4],
}

/// One line of words.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub words: Vec<Word>,
}

/// One paragraph of lines.
#[derive(Clone, Debug, Default)]
pub struct Para {
    pub lines: Vec<Line>,
}

impl Para {
    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" ")
    }
}

/// What to read.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The selected Figure (or other) tags: the area their content covers on each page.
    Elements(Vec<ObjectId>),
    /// Every picture on one page.
    Page(usize),
    /// Every picture on every page.
    AllPages,
}

/// What to do with the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Invisible text over the picture, one P tag per paragraph; the picture becomes an artifact.
    TextTags,
    /// The text becomes the alternative text of the picture's Figure tag.
    AltText,
}

/// One area to read.
#[derive(Clone, Debug)]
pub struct Region {
    pub page: usize,
    pub rect: [f64; 4],
    /// The tag that owns the picture (or the selected tag), if any.
    pub owner: Option<ObjectId>,
    /// The picture's marked content (MCID on the page) and its operator index when untagged.
    pub mcids: Vec<i64>,
    pub untagged_op: Option<usize>,
    /// Untagged text already over the picture, to become an artifact (reading again).
    pub old_text: Vec<usize>,
    /// An untagged picture drawn inside a form XObject: its item on the page and the page's Do
    /// that paints the form. The form goes into the page's own content first, so the picture
    /// can become an artifact.
    pub in_form: Option<(usize, usize)>,
}

/// The page's visible area (CropBox within MediaBox) and its turn.
fn page_box(d: &PdfDoc, page: usize) -> Option<PageGeom> {
    let pd = d.doc.get_dictionary(d.pages[page]).ok()?;
    let mb = crate::checks::inherited_rect(d, pd, b"MediaBox")?;
    let cb = crate::checks::inherited_rect(d, pd, b"CropBox").map(|c| [c[0].max(mb[0]), c[1].max(mb[1]), c[2].min(mb[2]), c[3].min(mb[3])]).unwrap_or(mb);
    let mut rot = get_int(&d.doc, pd, b"Rotate").unwrap_or(0);
    let mut cur = pd.get(b"Parent").ok().and_then(|p| if let Object::Reference(r) = p { Some(*r) } else { None });
    let mut guard = 0;
    while rot == 0 && guard < 32 {
        guard += 1;
        let Some(p) = cur else { break };
        let Ok(pp) = d.doc.get_dictionary(p) else { break };
        rot = get_int(&d.doc, pp, b"Rotate").unwrap_or(0);
        cur = pp.get(b"Parent").ok().and_then(|p| if let Object::Reference(r) = p { Some(*r) } else { None });
    }
    let rot = rot.rem_euclid(360);
    Some(PageGeom { cb, rot: if rot % 90 == 0 { rot } else { 0 } })
}

/// A page's visible area and turn. OCR works in "visual" points: the page as it is shown,
/// upright, origin bottom left (for an unturned page these are the page's own coordinates).
#[derive(Clone, Copy, Debug)]
pub struct PageGeom {
    pub cb: [f64; 4],
    /// /Rotate: 0, 90, 180 or 270 (clockwise, as shown)
    pub rot: i64,
}

impl PageGeom {
    fn wh(&self) -> (f64, f64) {
        (self.cb[2] - self.cb[0], self.cb[3] - self.cb[1])
    }
    /// Size of the page as shown.
    pub fn visual_size(&self) -> (f64, f64) {
        let (w, h) = self.wh();
        if self.rot == 90 || self.rot == 270 { (h, w) } else { (w, h) }
    }
    /// The matrix taking visual points to the page's own coordinates.
    pub fn matrix(&self) -> [f64; 6] {
        let [x0, y0, x1, y1] = self.cb;
        match self.rot {
            90 => [0.0, 1.0, -1.0, 0.0, x1, y0],
            180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
            270 => [0.0, -1.0, 1.0, 0.0, x0, y1],
            _ => [1.0, 0.0, 0.0, 1.0, x0, y0],
        }
    }
    /// Page coordinates to visual points.
    pub fn to_visual(&self, x: f64, y: f64) -> (f64, f64) {
        let [x0, y0, x1, y1] = self.cb;
        match self.rot {
            90 => (y - y0, x1 - x),
            180 => (x1 - x, y1 - y),
            270 => (y1 - y, x - x0),
            _ => (x - x0, y - y0),
        }
    }
    /// A page rectangle as a visual rectangle.
    pub fn rect_to_visual(&self, r: [f64; 4]) -> [f64; 4] {
        let pts = [self.to_visual(r[0], r[1]), self.to_visual(r[2], r[1]), self.to_visual(r[0], r[3]), self.to_visual(r[2], r[3])];
        let xs = pts.iter().map(|p| p.0);
        let ys = pts.iter().map(|p| p.1);
        [xs.clone().fold(f64::MAX, f64::min), ys.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max), ys.fold(f64::MIN, f64::max)]
    }
}

/// The tag owning marked content `mcid` on page `page`.
fn owner_of(d: &PdfDoc, page: usize, mcid: i64) -> Option<ObjectId> {
    let page_id = d.pages[page];
    d.tree.order.iter().copied().find(|id| {
        let n = &d.tree.nodes[id];
        n.kids.iter().any(|k| matches!(k, Kid::Mcr { mcid: m, pg, stm, .. } if *m == mcid && stm.is_none() && pg.or(n.pg) == Some(page_id)))
    })
}

/// The areas to read for a target, and notes on what was left out. With `redo`, pictures that
/// already have text over them are read too, and that old untagged text becomes an artifact.
pub fn plan(d: &PdfDoc, target: &Target, redo: bool) -> (Vec<Region>, Vec<String>) {
    let mut regions = vec![];
    let mut notes = vec![];
    let mut has_text = 0;
    let mut tagged_text = 0;
    let mut whole_pages = 0;
    // untagged text over an area: its operators (to make it an artifact when reading again)
    let old_text = |page: usize, r: &[f64; 4]| -> (Vec<usize>, bool) {
        let mut ops = vec![];
        let mut tagged = false;
        for it in &d.content[page].items {
            if it.kind != Kind::Text || it.text.trim().is_empty() || it.in_artifact {
                continue;
            }
            let (cx, cy) = ((it.bbox[0] + it.bbox[2]) / 2.0, (it.bbox[1] + it.bbox[3]) / 2.0);
            if cx >= r[0] && cx <= r[2] && cy >= r[1] && cy <= r[3] {
                match (it.mcid, it.ops) {
                    (None, Some(o)) => ops.push(o.0),
                    _ => tagged = true,
                }
            }
        }
        (ops, tagged)
    };
    match target {
        Target::Elements(ids) => {
            for id in ids {
                for (page, rect) in d.element_boxes(*id) {
                    if rect[2] - rect[0] < MIN_SIDE || rect[3] - rect[1] < MIN_SIDE {
                        continue;
                    }
                    let page_id = d.pages[page];
                    let n = &d.tree.nodes[id];
                    let mcids: Vec<i64> = n.kids.iter().filter_map(|k| match k {
                        Kid::Mcr { mcid, pg, stm: None, .. } if pg.or(n.pg) == Some(page_id) => Some(*mcid),
                        _ => None,
                    }).collect();
                    regions.push(Region { page, rect, owner: Some(*id), mcids, untagged_op: None, old_text: vec![], in_form: None });
                }
            }
        }
        Target::Page(_) | Target::AllPages => {
            let pages: Vec<usize> = match target {
                Target::Page(p) => vec![*p],
                _ => (0..d.pages.len()).collect(),
            };
            for page in pages {
                let Some(pc) = d.content.get(page) else { continue };
                let images: Vec<_> = pc.items.iter().filter(|it| it.kind == Kind::Image && it.bbox[2] - it.bbox[0] >= MIN_SIDE && it.bbox[3] - it.bbox[1] >= MIN_SIDE).collect();
                let any_text = pc.items.iter().any(|it| it.kind == Kind::Text && !it.text.trim().is_empty());
                if images.is_empty() {
                    // nothing TagCraft can point at (the picture is in an annotation, a pattern or
                    // content it can't take apart) and no text at all: read the whole page
                    if !any_text {
                        if let Some(g) = page_box(d, page) {
                            whole_pages += 1;
                            regions.push(Region { page, rect: g.cb, owner: None, mcids: vec![], untagged_op: None, old_text: vec![], in_form: None });
                        }
                    }
                    continue;
                }
                for it in images {
                    let (old, tagged) = old_text(page, &it.bbox);
                    if tagged {
                        tagged_text += 1;
                        continue;
                    }
                    if !old.is_empty() && !redo {
                        has_text += 1;
                        continue;
                    }
                    let (owner, mcids, untagged_op) = match it.mcid {
                        Some((None, m)) => (owner_of(d, page, m), vec![m], None),
                        Some(_) => (None, vec![], None),
                        None if it.in_artifact => (None, vec![], None),
                        None => (None, vec![], it.ops.map(|o| o.0)),
                    };
                    let in_form = match (it.mcid, it.in_artifact, it.ops, it.form) {
                        (None, false, None, Some(f)) => pc.items.iter().position(|x| std::ptr::eq(x, it)).map(|i| (i, f)),
                        _ => None,
                    };
                    regions.push(Region { page, rect: it.bbox, owner, mcids, untagged_op, old_text: old, in_form });
                }
            }
        }
    }
    if whole_pages > 0 {
        notes.push(format!("{whole_pages} pages had no picture TagCraft could single out and no text, so the whole page was read."));
    }
    if has_text > 0 {
        notes.push(format!("{has_text} pictures already have a text layer over them (often a scanner's own OCR) and were left out: tick \"Read again\" to replace it."));
    }
    if tagged_text > 0 {
        notes.push(format!("{tagged_text} pictures have tagged text over them and were left out."));
    }
    (regions, notes)
}

/// Pages that look scanned, for an assistant to know where OCR is needed (0-based):
/// `pictures_only` shows pictures but no text at all; `hidden_layer` shows pictures with
/// only untagged invisible text over them (usually a scanner's own OCR, which may be wrong).
#[derive(Debug, Default, PartialEq)]
pub struct ScanHints {
    pub pictures_only: Vec<usize>,
    pub hidden_layer: Vec<usize>,
}

pub fn scan_hints(d: &PdfDoc) -> ScanHints {
    let mut h = ScanHints::default();
    for (page, pc) in d.content.iter().enumerate() {
        let pictures = pc.items.iter().any(|it| it.kind == Kind::Image && it.bbox[2] - it.bbox[0] >= MIN_SIDE && it.bbox[3] - it.bbox[1] >= MIN_SIDE);
        if !pictures {
            continue;
        }
        let text: Vec<_> = pc.items.iter().filter(|it| it.kind == Kind::Text && !it.text.trim().is_empty() && !it.in_artifact).collect();
        if text.is_empty() {
            h.pictures_only.push(page);
        } else if text.iter().all(|it| it.render_mode == 3 && it.mcid.is_none()) {
            h.hidden_layer.push(page);
        }
    }
    h
}

/// Sorted 0-based pages as people count them, runs as ranges: "1-3, 5".
pub fn page_list(pages: &[usize]) -> String {
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < pages.len() {
        let mut j = i;
        while j + 1 < pages.len() && pages[j + 1] == pages[j] + 1 {
            j += 1;
        }
        out.push(if j > i { format!("{}-{}", pages[i] + 1, pages[j] + 1) } else { (pages[i] + 1).to_string() });
        i = j + 1;
    }
    out.join(", ")
}

/// Draws a page area (page coordinates) at `DPI`, upright as the page is shown, and returns it
/// as an RGB picture with the visual point at its top-left corner.
fn render_area(pdf: &hayro::hayro_syntax::Pdf, page: usize, g: PageGeom, rect: [f64; 4]) -> Result<(image::RgbImage, f64, f64), String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
    let pages = pdf.pages();
    let p = pages.get(page).ok_or("Page not found.")?;
    let s = (DPI / 72.0) as f32;
    let pix = render(p, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &PixmapSettings { x_scale: s, y_scale: s, bg_color: WHITE });
    let (w, h) = (pix.width() as i64, pix.height() as i64);
    let data = pix.data_as_u8_slice();
    let sc = DPI / 72.0;
    let (_, vh) = g.visual_size();
    let v = g.rect_to_visual(rect);
    let x0 = ((v[0] * sc).floor() as i64).clamp(0, w);
    let x1 = ((v[2] * sc).ceil() as i64).clamp(0, w);
    let y0 = (((vh - v[3]) * sc).floor() as i64).clamp(0, h);
    let y1 = (((vh - v[1]) * sc).ceil() as i64).clamp(0, h);
    if x1 - x0 < 8 || y1 - y0 < 8 {
        return Err("The picture is too small to read.".into());
    }
    let mut img = image::RgbImage::new((x1 - x0) as u32, (y1 - y0) as u32);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            img.put_pixel((x - x0) as u32, (y - y0) as u32, image::Rgb([data[i], data[i + 1], data[i + 2]]));
        }
    }
    Ok((img, x0 as f64, y0 as f64))
}

/// Reads Tesseract's TSV output into paragraphs; `to_pdf` maps a pixel box to PDF points.
pub fn parse_tsv(tsv: &str, to_pdf: impl Fn([f64; 4]) -> [f64; 4]) -> Vec<Para> {
    let mut paras: BTreeMap<(i64, i64), BTreeMap<i64, Line>> = BTreeMap::new();
    for l in tsv.lines() {
        let c: Vec<&str> = l.split('\t').collect();
        if c.len() < 12 || c[0] != "5" {
            continue;
        }
        let text = c[11].trim();
        let conf: f64 = c[10].parse().unwrap_or(-1.0);
        if text.is_empty() || conf < 0.0 {
            continue;
        }
        let num = |i: usize| c[i].parse::<i64>().unwrap_or(0);
        let (left, top, width, height) = (num(6) as f64, num(7) as f64, num(8) as f64, num(9) as f64);
        let bbox = to_pdf([left, top, left + width, top + height]);
        paras.entry((num(2), num(3))).or_default().entry(num(4)).or_default().words.push(Word { text: text.to_string(), bbox });
    }
    paras.into_values().map(|lines| Para { lines: lines.into_values().filter(|l| !l.words.is_empty()).collect() }).filter(|p: &Para| !p.lines.is_empty()).collect()
}

/// Reads every region of `bytes` (a saved copy of the document). `done` counts finished
/// regions; setting `cancel` stops after the current one.
/// Returns what each region read, and how many regions couldn't be drawn.
pub fn recognize(bytes: Arc<Vec<u8>>, d_boxes: &[Option<PageGeom>], regions: &[Region], code: &str, dir: &Path, done: &AtomicUsize, cancel: &AtomicBool) -> Result<(Vec<Vec<Para>>, usize), String> {
    let mut undrawn = 0;
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).map_err(|_| "The document couldn't be drawn for OCR.".to_string())?;
    let mut engine = Engine::new(code, &language_data(code, dir)?)?;
    let mut out = vec![];
    for (i, r) in regions.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("OCR was cancelled; nothing was changed.".into());
        }
        let g = d_boxes.get(r.page).copied().flatten().ok_or("Page size unknown.")?;
        let paras = match render_area(&pdf, r.page, g, r.rect) {
            Ok((img, x0, y0)) => {
                let tsv = engine.tsv(&img);
                let sc = DPI / 72.0;
                let (_, vh) = g.visual_size();
                // pixel box of the cropped picture -> visual points (upright page, y up)
                parse_tsv(&tsv, |b| [(b[0] + x0) / sc, vh - (b[3] + y0) / sc, (b[2] + x0) / sc, vh - (b[1] + y0) / sc])
            }
            Err(_) => {
                undrawn += 1;
                vec![]
            }
        };
        out.push(paras);
        done.store(i + 1, Ordering::Relaxed);
    }
    Ok((out, undrawn))
}

/// The page geometry `recognize` needs.
pub fn page_boxes(d: &PdfDoc) -> Vec<Option<PageGeom>> {
    (0..d.pages.len()).map(|p| page_box(d, p)).collect()
}

/// Adds Tesseract's GlyphLessFont as a Type 0 font: every code is its Unicode value (two
/// bytes, Identity-H), shown with the one blank glyph.
fn add_font(d: &mut PdfDoc) -> ObjectId {
    let mut ff = Stream::new(dict(vec![("Length1", Object::Integer(GLYPHLESS.len() as i64))]), GLYPHLESS.to_vec());
    let _ = ff.compress();
    let ff = d.doc.add_object(ff);
    let desc = d.doc.add_object(dict(vec![
        ("Type", name_obj("FontDescriptor")),
        ("FontName", name_obj("GlyphLessFont")),
        ("Flags", Object::Integer(5)),
        ("FontBBox", Object::Array(vec![0.into(), 0.into(), 500.into(), 1000.into()])),
        ("ItalicAngle", Object::Integer(0)),
        ("Ascent", Object::Integer(1000)),
        ("Descent", Object::Integer(0)),
        ("CapHeight", Object::Integer(1000)),
        ("StemV", Object::Integer(80)),
        ("FontFile2", Object::Reference(ff)),
    ]));
    let mut map = Stream::new(Dictionary::new(), [0u8, 1u8].repeat(65536));
    let _ = map.compress();
    let map = d.doc.add_object(map);
    let csi = dict(vec![("Registry", Object::string_literal("Adobe")), ("Ordering", Object::string_literal("Identity")), ("Supplement", Object::Integer(0))]);
    let cid = d.doc.add_object(dict(vec![
        ("Type", name_obj("Font")),
        ("Subtype", name_obj("CIDFontType2")),
        ("BaseFont", name_obj("GlyphLessFont")),
        ("CIDSystemInfo", Object::Dictionary(csi)),
        ("FontDescriptor", Object::Reference(desc)),
        ("DW", Object::Integer(500)),
        ("CIDToGIDMap", Object::Reference(map)),
    ]));
    let mut cmap = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    for chunk in (0u32..256).collect::<Vec<_>>().chunks(100) {
        cmap.push_str(&format!("{} beginbfrange\n", chunk.len()));
        for hi in chunk {
            cmap.push_str(&format!("<{hi:02X}00> <{hi:02X}FF> <{hi:02X}00>\n"));
        }
        cmap.push_str("endbfrange\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let mut tu = Stream::new(Dictionary::new(), cmap.into_bytes());
    let _ = tu.compress();
    let tu = d.doc.add_object(tu);
    d.doc.add_object(dict(vec![
        ("Type", name_obj("Font")),
        ("Subtype", name_obj("Type0")),
        ("BaseFont", name_obj("GlyphLessFont")),
        ("Encoding", name_obj("Identity-H")),
        ("DescendantFonts", Object::Array(vec![Object::Reference(cid)])),
        ("ToUnicode", Object::Reference(tu)),
    ]))
}

fn dict(p: Vec<(&str, Object)>) -> Dictionary {
    let mut d = Dictionary::new();
    for (k, v) in p {
        d.set(k, v);
    }
    d
}

/// Two-byte codes for the text: each character's Unicode value (outside the first plane: U+FFFD).
fn encode(text: &str) -> Vec<u8> {
    let mut b = vec![];
    for ch in text.chars() {
        let c = if (ch as u32) < 0x10000 { ch as u32 } else { 0xFFFD };
        b.push((c >> 8) as u8);
        b.push(c as u8);
    }
    b
}

/// Operators drawing one paragraph as invisible text, word by word on its own place.
fn para_ops(p: &Para) -> Vec<Operation> {
    let mut ops = vec![Operation::new("BT", vec![]), Operation::new("Tr", vec![Object::Integer(3)])];
    let nlines = p.lines.len();
    for (li, l) in p.lines.iter().enumerate() {
        let top = l.words.iter().map(|w| w.bbox[3]).fold(f64::MIN, f64::max);
        let bottom = l.words.iter().map(|w| w.bbox[1]).fold(f64::MAX, f64::min);
        // the reader's box of a text run is baseline - 0.22 size to baseline + 0.9 size
        let fs = ((top - bottom) / 1.12).max(1.0);
        let base = bottom + 0.22 * fs;
        ops.push(Operation::new("Tf", vec![name_obj(FONT_RES), Object::Real(fs as f32)]));
        let n = l.words.len();
        for (wi, w) in l.words.iter().enumerate() {
            let chars = w.text.chars().count().max(1) as f64;
            let width = (w.bbox[2] - w.bbox[0]).max(0.5);
            let tz = (width / (chars * 0.5 * fs) * 100.0).clamp(1.0, 10000.0);
            let last = wi + 1 == n && li + 1 == nlines;
            let text = if last { w.text.clone() } else { format!("{} ", w.text) };
            ops.push(Operation::new("Tz", vec![Object::Real(tz as f32)]));
            ops.push(Operation::new("Tm", vec![1.into(), 0.into(), 0.into(), 1.into(), Object::Real(w.bbox[0] as f32), Object::Real(base as f32)]));
            ops.push(Operation::new("Tj", vec![Object::String(encode(&text), StringFormat::Hexadecimal)]));
        }
    }
    ops.push(Operation::new("ET", vec![]));
    ops
}

/// Applies what Tesseract read. Returns the message for the status bar.
pub fn apply(d: &mut PdfDoc, regions: &[Region], results: &[Vec<Para>], mode: Mode, notes: &[String]) -> String {
    let words: usize = results.iter().flatten().map(|p| p.lines.iter().map(|l| l.words.len()).sum::<usize>()).sum();
    let mut msg: String;
    if words == 0 {
        msg = format!("No text was found in {} pictures; nothing was changed.", regions.len());
    } else if mode == Mode::AltText {
        let mut set = 0;
        let mut no_tag = 0;
        let mut by_owner: BTreeMap<ObjectId, Vec<String>> = BTreeMap::new();
        for (r, paras) in regions.iter().zip(results) {
            let text = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join(" ");
            if text.trim().is_empty() {
                continue;
            }
            match r.owner {
                Some(o) => by_owner.entry(o).or_default().push(text),
                None => no_tag += 1,
            }
        }
        for (o, texts) in by_owner {
            d.set_text(o, "Alt", Some(&texts.join(" ")));
            set += 1;
        }
        msg = format!("Alternative text set on {set} tags from OCR.");
        if no_tag > 0 {
            msg.push_str(&format!(" {no_tag} pictures have no tag to hold it: use \"Tag the text\" for those."));
        }
        d.touched();
    } else {
        d.snapshot();
        let font = add_font(d);
        let mut paras_total = 0;
        let mut by_page: BTreeMap<usize, Vec<(&Region, &Vec<Para>)>> = BTreeMap::new();
        for (r, p) in regions.iter().zip(results) {
            if !p.is_empty() {
                by_page.entry(r.page).or_default().push((r, p));
            }
        }
        for (page, list) in by_page {
            // pictures inside forms: the forms go into the page's own content, and every operator
            // the regions point at is found again through its content item
            let dos: HashSet<usize> = list.iter().filter_map(|(r, _)| r.in_form.map(|f| f.1)).collect();
            let mut owned: Vec<(Region, &Vec<Para>)> = list.iter().map(|(r, p)| ((*r).clone(), *p)).collect();
            if !dos.is_empty() {
                let old = d.content[page].clone();
                if crate::extra::flatten_at(d, page, &dos) > 0 {
                    let again = crate::content::analyze_page(&d.doc, d.pages[page]);
                    if again.items.len() == old.items.len() {
                        let item_of = |op: usize| old.items.iter().position(|it| it.ops.map(|o| o.0) == Some(op));
                        let new_op = |i: usize| again.items.get(i).and_then(|it| it.ops).map(|o| o.0);
                        for (r, _) in owned.iter_mut() {
                            r.untagged_op = match r.in_form {
                                Some((i, _)) => new_op(i),
                                None => r.untagged_op.and_then(item_of).and_then(new_op),
                            };
                            r.old_text = r.old_text.iter().filter_map(|o| item_of(*o).and_then(new_op)).collect();
                        }
                    }
                    d.content[page] = again;
                }
            }
            let list: Vec<(&Region, &Vec<Para>)> = owned.iter().map(|(r, p)| (r, *p)).collect();
            paras_total += write_page(d, page, &list, font);
        }
        d.rebuild_parent_tree();
        d.refresh_content();
        d.touched();
        d.content_changed = true;
        d.render_dirty = true;
        d.dirty = true;
        msg = format!("OCR read {words} words in {} pictures: {paras_total} paragraphs were added as P tags with invisible text, and the pictures were made artifacts. Check the text in Preview: OCR makes mistakes.", regions.iter().zip(results).filter(|(_, p)| !p.is_empty()).count());
    }
    for n in notes {
        msg.push(' ');
        msg.push_str(n);
    }
    msg
}

/// Writes one page: the pictures become artifacts, the paragraphs invisible tagged text.
fn write_page(d: &mut PdfDoc, page: usize, list: &[(&Region, &Vec<Para>)], font: ObjectId) -> usize {
    let page_id = d.pages[page];
    let Ok(mut ops) = Content::decode(&d.doc.get_page_content(page_id)).map(|c| c.operations) else { return 0 };
    // 1. the pictures' marked content becomes Artifact; untagged pictures are wrapped in one
    let tagged: HashSet<i64> = list.iter().flat_map(|(r, _)| r.mcids.iter().copied()).collect();
    for op in ops.iter_mut() {
        if op.operator == "BDC" {
            let m = op.operands.get(1).and_then(|o| match o {
                Object::Dictionary(p) => p.get(b"MCID").ok().and_then(|v| v.as_i64().ok()),
                _ => None,
            });
            if m.map(|m| tagged.contains(&m)).unwrap_or(false) {
                *op = Operation::new("BMC", vec![name_obj("Artifact")]);
            }
        }
    }
    // untagged pictures, and an old text layer when reading again, become artifacts
    let mut wrap: Vec<usize> = list.iter().filter_map(|(r, _)| r.untagged_op).collect();
    wrap.extend(list.iter().flat_map(|(r, _)| r.old_text.iter().copied()));
    wrap.sort();
    wrap.dedup();
    for i in wrap.into_iter().rev() {
        if i < ops.len() {
            ops.insert(i + 1, Operation::new("EMC", vec![]));
            ops.insert(i, Operation::new("BMC", vec![name_obj("Artifact")]));
        }
    }
    // 2. the paragraphs, each its own marked content
    let mut next = d.content[page].declared.iter().filter(|(s, _)| s.is_none()).map(|(_, m)| *m).max().map(|m| m + 1).unwrap_or(0);
    let mut all = vec![Operation::new("q", vec![])];
    all.extend(ops);
    all.push(Operation::new("Q", vec![]));
    // the text is laid out upright as the page is shown: a turned page gets a matrix
    let m = page_box(d, page).map(|g| g.matrix()).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    all.push(Operation::new("q", vec![]));
    all.push(Operation::new("cm", m.iter().map(|v| Object::Real(*v as f32)).collect()));
    let mut placed: Vec<(Option<ObjectId>, Vec<i64>)> = vec![];
    for (r, paras) in list {
        let mut mcids = vec![];
        for p in paras.iter() {
            let mut props = Dictionary::new();
            props.set("MCID", Object::Integer(next));
            all.push(Operation::new("BDC", vec![name_obj("P"), Object::Dictionary(props)]));
            all.extend(para_ops(p));
            all.push(Operation::new("EMC", vec![]));
            mcids.push(next);
            next += 1;
        }
        placed.push((r.owner, mcids));
    }
    all.push(Operation::new("Q", vec![]));
    let Ok(bytes) = (Content { operations: all }).encode() else { return 0 };
    let mut st = Stream::new(Dictionary::new(), bytes);
    let _ = st.compress();
    let sid = d.doc.add_object(st);
    let mut res = crate::content::page_resources(&d.doc, page_id);
    let mut fonts = get_dict(&d.doc, &res, b"Font").cloned().unwrap_or_default();
    fonts.set(FONT_RES, Object::Reference(font));
    res.set("Font", Object::Dictionary(fonts));
    if let Ok(pd) = d.doc.get_dictionary_mut(page_id) {
        pd.set("Contents", Object::Reference(sid));
        pd.set("Resources", Object::Dictionary(res));
    }
    // 3. the structure: P tags where the picture's tag was (which goes if nothing else is in
    // it), else at the end of the document's top tag
    let page_ref = Object::Reference(page_id);
    let mut count = 0;
    for (owner, mcids) in placed {
        if mcids.is_empty() {
            continue;
        }
        let (anchor, mut pos) = match owner.filter(|o| d.tree.nodes.contains_key(o)) {
            Some(o) => (Some(o), InsertPos::Before),
            None => {
                if d.tree.roots.is_empty() {
                    let doc_el = d.insert_inner(None, InsertPos::Inside, "Document");
                    d.refresh_tree();
                    (Some(doc_el), InsertPos::Inside)
                } else {
                    (d.tree.roots.first().copied(), InsertPos::Inside)
                }
            }
        };
        let mut prev = anchor;
        for m in mcids {
            let id = d.insert_inner(prev, pos, "P");
            if let Ok(e) = d.doc.get_dictionary_mut(id) {
                e.set("Pg", page_ref.clone());
                e.set("K", Object::Array(vec![Object::Integer(m)]));
            }
            d.refresh_tree();
            prev = Some(id);
            pos = InsertPos::After;
            count += 1;
        }
        // the picture's own tag loses the picture's marked content; an emptied tag goes
        if let Some(o) = owner.filter(|o| d.tree.nodes.contains_key(o)) {
            let pg = d.tree.nodes[&o].pg;
            let items = d.k_items(o);
            let taken: HashSet<i64> = list.iter().filter(|(r, _)| r.owner == Some(o)).flat_map(|(r, _)| r.mcids.iter().copied()).collect();
            let keep: Vec<Object> = items.iter().filter(|it| {
                let (m, p) = match it {
                    Object::Integer(m) => (Some(*m), pg),
                    Object::Dictionary(x) => (get_int(&d.doc, x, b"MCID"), ref_of(x, b"Pg").or(pg)),
                    _ => (None, None),
                };
                !(m.map(|m| taken.contains(&m)).unwrap_or(false) && p == Some(page_id))
            }).cloned().collect();
            if keep.len() != items.len() {
                d.set_k(o, keep.clone());
            }
            d.refresh_tree();
            if keep.is_empty() {
                d.delete_no_snapshot(o, true);
                d.refresh_tree();
            }
        }
    }
    d.refresh_content();
    count
}

/// OCR in one go (for the MCP server and tests): plan, read and apply.
pub fn run(d: &mut PdfDoc, target: &Target, code: &str, mode: Mode, redo: bool) -> Result<String, String> {
    tesseract()?;
    let dir = installed().into_iter().find(|(c, _)| c == code).map(|x| x.1).ok_or_else(|| format!("The {} OCR language isn't installed.", language_name(code)))?;
    let (regions, notes) = plan(d, target, redo);
    if regions.is_empty() {
        let mut m = String::from("No pictures to read were found.");
        for n in &notes {
            m.push(' ');
            m.push_str(n);
        }
        return Ok(m);
    }
    let bytes = Arc::new(d.to_bytes().map_err(|e| e.to_string())?);
    let boxes = page_boxes(d);
    let (results, undrawn) = recognize(bytes, &boxes, &regions, code, &dir, &AtomicUsize::new(0), &AtomicBool::new(false))?;
    let mut notes = notes;
    if undrawn > 0 {
        notes.push(format!("{undrawn} pictures couldn't be drawn for reading."));
    }
    Ok(apply(d, &regions, &results, mode, &notes))
}

#[cfg(test)]
#[path = "ocr_tests.rs"]
mod tests;
