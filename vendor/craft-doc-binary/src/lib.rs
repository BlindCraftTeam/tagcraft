//! Reader and writer for the Word 97-2003 binary file format (`.doc`, [MS-DOC]), WordCraft's.
//!
//! [`read`] turns the bytes of a `.doc` file into a [`craft_wordmodel::Document`], and [`write()`]
//! turns a document into a Word 97-2003 `.doc` file (the `write` module lists what it keeps).
//! Both follow the public specification ([MS-DOC], Word (.doc) Binary File Format, Microsoft Open
//! Specifications). The reader, like the other Craft parsers, is lenient by design (unknown
//! structures are skipped, bad numbers fall back to defaults) and bounded (stream sizes, piece
//! counts and property counts are capped), so hostile input yields an error or a best-effort
//! document, never a panic.
//!
//! Word 6.0/95 files, which that specification does not cover, are read by `word6` from their
//! observed layout, and their text is then walked as a Word 97 file's is.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
// The code came from an app whose lints allow this.
#![allow(clippy::type_complexity)]

mod crypt;
mod datafmt;
mod dop;
mod drawing;
mod fib;
mod fields;
mod fkp;
mod fmt;
mod fontkind;
mod formfield;
mod freeform;
mod lang;
mod list;
mod media;
mod metadata;
mod notes;
mod officeart;
mod piece;
mod rmark;
mod sections;
mod sprm;
mod stsh;
mod table;
mod tablestyle;
mod word2;
mod word6;
mod write;

pub use word2::is_word2;
pub use write::write;

/// TagCraft: the name of the language Windows numbers `lid`, for rich text files.
pub fn language(lid: u16) -> Option<String> {
    lang::tag(lid)
}

use std::sync::Arc;

use craft_wordmodel::para::InlineObject;
use craft_wordmodel::para::NoteKind;
use craft_wordmodel::para::Paragraph;
use craft_wordmodel::para::Run;
use craft_wordmodel::props::CharProps;
use craft_wordmodel::props::NumRef;
use craft_wordmodel::section::HeaderSet;
use craft_wordmodel::styles::StyleSheet;
use craft_wordmodel::{Document, PartKind};

use fields::Fields;
use fkp::Bins;
use piece::{PieceTable, PrmRef};
use sprm::Prl;
use table::ParaOut;

/// Largest stream we materialise (bytes); the engine already caps whole files at 2 GB.
const MAX_STREAM: u64 = 1 << 30;
/// Most header/footer parts we create (matches the docx reader's cap).
const MAX_PARTS: usize = 50_000;
/// Default for [`Limits::max_chars`]: the most characters materialised across every story walk
/// of one document (body, headers, notes, text boxes) by [`read`]. The working budget is also
/// tied to the WordDocument stream (see [`Limits`]); this caps even a maximal stream. A caller
/// of [`read_with_limits`] may set a higher value.
const MAX_TOTAL_CHARS: u64 = 64 << 20;
/// Default for [`Limits::max_paragraphs`]: the most paragraph and cell marks across every story
/// walk of one document that [`read`] allows (a caller of [`read_with_limits`] may set a higher
/// value, and then the figures below grow with it). The character
/// budget does not see them: a mark is one byte of the file but about 1 KB of document, so a
/// file of nothing but marks would grow memory about a thousand times faster than its size.
/// The cap bounds a flood to about 2 GB while reading (about 4 GB at the very cap, when the
/// blocks are assembled). Past it the read fails with [`DocbinError::Limit`]. Real documents stay far below it:
/// 50 paragraphs on each of 10,000 pages is 500,000, and a 10,000-page one-column table (46
/// rows, each a cell mark plus a row mark) is about 920,000.
const MAX_PARAGRAPHS: usize = 2_000_000;
/// Bytes of repeated work per document beyond the text itself: piece Prm grpprls (Prcs, up
/// to 64 KB each) interpreted (#3692), hyperlink targets (#3708), picture alt text (#3709)
/// and floating objects (#3710) copied into every run or anchor, and bookmarks copied into
/// every walk of their story (#1818; a header is walked once per section). Past it Prms are
/// skipped, copied strings left empty and floating objects and bookmarks dropped, each kind
/// logged once a document ([`Work::log`]).
const MAX_WORK: u64 = 64 << 20;

/// What the [`MAX_WORK`] budget pays for, and leaves out once it is spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cost {
    /// A piece's Prm grpprl: past the budget the piece keeps its CHPX formatting only.
    Formatting,
    /// A hyperlink target copied into a run of its result: past it the text is kept, unlinked.
    LinkTarget,
    /// A picture's alt text copied into an anchor: past it the picture has none.
    AltText,
    /// A floating object copied into its anchor: past it the object is left out.
    FloatingObject,
    /// A bookmark's start and end copied into a story walk: past it the bookmark is left out
    /// and its text kept.
    Bookmark,
}

impl Cost {
    const ALL: [Cost; 5] = [Cost::Formatting, Cost::LinkTarget, Cost::AltText, Cost::FloatingObject, Cost::Bookmark];

    /// What is left out, for the log.
    fn left_out(self) -> &'static str {
        match self {
            Cost::Formatting => "some text keeps only part of its formatting",
            Cost::LinkTarget => "some hyperlinks' text is kept without its link",
            Cost::AltText => "some pictures are left without their alt text",
            Cost::FloatingObject => "some floating shapes and pictures are left out",
            Cost::Bookmark => "some bookmarks are left out",
        }
    }
}

/// One document's [`MAX_WORK`] budget, and what it has left out (each kind logged once when
/// the document has been read, [`Work::log`]).
struct Work {
    left: std::cell::Cell<u64>,
    dropped: std::cell::Cell<[bool; Cost::ALL.len()]>,
}

impl Work {
    fn new(budget: u64) -> Self {
        Work { left: std::cell::Cell::new(budget), dropped: std::cell::Cell::new([false; Cost::ALL.len()]) }
    }

    /// Spends `cost` bytes on `what`: false (and `what` noted as left out) when they aren't left.
    fn charge(&self, cost: u64, what: Cost) -> bool {
        match self.left.get().checked_sub(cost) {
            Some(left) => {
                self.left.set(left);
                true
            }
            None => {
                let mut dropped = self.dropped.get();
                if let Some(d) = Cost::ALL.iter().position(|c| *c == what).and_then(|i| dropped.get_mut(i)) {
                    *d = true;
                }
                self.dropped.set(dropped);
                false
            }
        }
    }

    /// The kinds of work left out so far, in [`Cost::ALL`] order.
    fn dropped(&self) -> Vec<Cost> {
        Cost::ALL.iter().zip(self.dropped.get()).filter(|(_, d)| *d).map(|(c, _)| *c).collect()
    }

    /// Logs one warning for each kind left out.
    fn log(&self) {
        let dropped = self.dropped();
        for c in &dropped {
            log::warn!(".doc: the document repeats more than WordCraft copies ({MAX_WORK} bytes): {}", c.left_out());
        }
        #[cfg(test)]
        LAST_DROPPED.with(|d| *d.borrow_mut() = dropped);
    }
}

#[cfg(test)]
thread_local! {
    /// What the last document read on this thread left out for the work budget ([`Work::log`]).
    static LAST_DROPPED: std::cell::RefCell<Vec<Cost>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// `sprmCPicLocation`: the fc of a picture in the Data stream.
const C_PIC_LOCATION: u16 = 0x6A03;
/// `sprmCSymbol`: the record font and character of a symbol character ([MS-DOC] §2.6.1); the
/// text stream holds the placeholder U+0028 at its position.
const C_SYMBOL: u16 = 0x6A09;
/// `sprmPIlvl` / `sprmPIlfo`: the paragraph's list level and list.
const P_ILVL: u16 = 0x260A;
const P_ILFO: u16 = 0x460B;

/// Errors from reading a Word 97-2003 binary file.
#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum DocbinError {
    /// The bytes are not a readable compound file (OLE2/CFB container).
    #[error("not a Word document (compound file): {0}")]
    Container(String),
    /// The compound file is readable but is not a Word 97-2003 document.
    #[error("not a Word 97-2003 document: {0}")]
    NotWord(String),
    /// The document is password-protected and no password was given.
    #[error("this document is protected with a password")]
    PasswordRequired,
    /// The password does not open the document.
    #[error("the password is incorrect")]
    WrongPassword,
    /// The document is encrypted in a way WordCraft can't read (AES, an external provider, an
    /// unknown header).
    #[error("encrypted document: {0}")]
    Encryption(String),
    /// The input exceeds a safety limit (stream size, piece count…).
    #[error("limit exceeded: {0}")]
    Limit(String),
    /// A structure is malformed beyond recovery.
    #[error("malformed document: {0}")]
    Malformed(String),
}

/// Is this `.doc` password-protected (XOR obfuscation, RC4 or RC4 CryptoAPI)? False for
/// anything that is not a readable Word 97-2003 file.
pub fn is_encrypted(bytes: &[u8]) -> bool {
    let Ok(comp) = open_container(bytes) else { return false };
    stream(&comp, "WordDocument").ok().flatten().is_some_and(|w| fib::peek_encryption(&w).is_some() || word6::protection(&w).is_some())
}

/// Open the compound file around a `.doc` with `craft-cfb`, which bounds the directory and the
/// streams it reads.
fn open_container(bytes: &[u8]) -> Result<craft_cfb::CompoundFile<'_>, DocbinError> {
    craft_cfb::CompoundFile::open_with(bytes, craft_cfb::Limits { max_stream_size: MAX_STREAM, ..craft_cfb::Limits::default() })
        .map_err(|e| DocbinError::Container(e.to_string()))
}

/// Caps on what one `.doc` read may materialise.
///
/// The character budget is also capped at twice the `WordDocument` stream size so an aliased
/// piece or story table cannot multiply a small stream past that limit either. Exceeding either
/// limit fails the read with [`DocbinError::Limit`] instead of returning truncated text.
///
/// [`Limits::default`] gives the ceilings [`read`] uses. [`read_with_limits`] takes any values,
/// so a caller may raise the caps above those defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Most characters materialised across every story walk (body, headers, notes, text boxes).
    pub max_chars: u64,
    /// Most paragraph and cell marks across every story walk.
    pub max_paragraphs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_chars: MAX_TOTAL_CHARS, max_paragraphs: MAX_PARAGRAPHS }
    }
}

/// Read a `.doc` (Word 97-2003 binary) file into a [`Document`]. A password-protected file
/// gives [`DocbinError::PasswordRequired`]; see [`read_with_password`].
pub fn read(bytes: &[u8]) -> Result<Document, DocbinError> {
    read_with_password(bytes, None)
}

/// [`read`] for a file that may be password-protected: it is checked against the file's stored
/// verifier ([`DocbinError::WrongPassword`] when it does not match) and then decrypted. The
/// password is ignored for an unprotected file.
pub fn read_with_password(bytes: &[u8], password: Option<&str>) -> Result<Document, DocbinError> {
    read_with_limits(bytes, password, Limits::default())
}

/// [`read_with_password`] with caller-chosen [`Limits`]. The caps are not clamped to the
/// defaults, so a caller may raise them above what [`read`] allows.
pub fn read_with_limits(bytes: &[u8], password: Option<&str>, limits: Limits) -> Result<Document, DocbinError> {
    // TagCraft: a file of Word for Windows 1.x or 2.x, as the Word 6.0 file it would be.
    if word2::is_word2(bytes) {
        let (word, said) = word2::as_word6(bytes)?;
        let core = craft_wordmodel::CoreProps {
            title: said.title,
            subject: said.subject,
            keywords: said.keywords,
            description: said.comments,
            creator: said.author,
            ..Default::default()
        };
        let file = write::compound(&[("WordDocument", word), ("\u{5}SummaryInformation", write::summary_stream(&core))])?;
        return read_with_limits(&file, None, limits);
    }
    let comp = open_container(bytes)?;
    let mut word = stream(&comp, "WordDocument")?.ok_or_else(|| DocbinError::NotWord("no WordDocument stream".into()))?;
    if word.len() as u64 > MAX_STREAM {
        return Err(DocbinError::Limit(format!("WordDocument stream is {} bytes", word.len())));
    }
    if word6::is_word6(&word) {
        return read_word6(&comp, word, password, limits);
    }
    let enc = fib::peek_encryption(&word);
    // The FIB names the Table stream (0Table or 1Table); fall back to whichever exists,
    // since files written by other writers sometimes carry the wrong bit.
    let which = if let Some(e) = enc { e.which_tbl_stm } else { fib::Fib::parse(&word)?.which_tbl_stm };
    let named = if which { "1Table" } else { "0Table" };
    let other = if which { "0Table" } else { "1Table" };
    let mut table = match stream(&comp, named)? {
        Some(t) => t,
        None => stream(&comp, other)?.unwrap_or_default(),
    };
    if table.len() as u64 > MAX_STREAM {
        return Err(DocbinError::Limit(format!("Table stream is {} bytes", table.len())));
    }
    let mut data = stream(&comp, "Data")?.unwrap_or_default();
    if data.len() as u64 > MAX_STREAM {
        return Err(DocbinError::Limit(format!("Data stream is {} bytes", data.len())));
    }
    if let Some(e) = enc {
        // Verify the password first; only then is anything decrypted.
        let password = password.ok_or(DocbinError::PasswordRequired)?;
        let cipher = crypt::Cipher::open(e.flags, e.lkey, &table, password)?;
        cipher.decrypt_word(&mut word);
        cipher.decrypt_table(&mut table);
        cipher.decrypt_data(&mut data);
    }
    let fib = fib::Fib::parse(&word)?;

    // The piece table locates every character in the WordDocument stream.
    let (fc_clx, lcb_clx) =
        fib.pair(fib::pair::CLX).filter(|(_, lcb)| *lcb > 0).ok_or_else(|| DocbinError::Malformed("the FIB has no piece table (Clx)".into()))?;
    let pieces = piece::PieceTable::parse(&table, fc_clx, lcb_clx)?;

    // Styles, fonts and the formatting bin tables; each is optional in broken files.
    let font_kinds = fib.pair(fib::pair::STTBF_FFN).map(|(f, l)| stsh::fonts(&table, f, l)).unwrap_or_default();
    let fonts: Vec<String> = font_kinds.iter().map(|f| f.name.clone()).collect();
    let raw_styles = match fib.pair(fib::pair::STSHF) {
        Some((f, l)) => stsh::parse(&table, f, l)?,
        None => Vec::new(),
    };
    let standard_fonts = fib.pair(fib::pair::STSHF).map(|(f, l)| stsh::standard_fonts(&table, f, l)).unwrap_or_default();
    let chpx_bins = match fib.pair(fib::pair::PLCF_BTE_CHPX) {
        Some((f, l)) => Bins::parse(&table, f, l)?,
        None => Bins::parse(&[], 0, 0)?,
    };
    let papx_bins = match fib.pair(fib::pair::PLCF_BTE_PAPX) {
        Some((f, l)) => Bins::parse(&table, f, l)?,
        None => Bins::parse(&[], 0, 0)?,
    };

    let revs = rmark::Revisions::new(&table, &fib);
    let sects = sections::parse(&word, &table, &fib, &revs);
    // Header and footer stories: six for the note separators, then six per section in the order
    // even header, odd (default) header, even footer, odd (default) footer, first header, first
    // footer. An empty one is the previous section's.
    let stories = sections::header_stories(&table, &fib);
    let headers = (0..sects.len()).map(|si| std::array::from_fn(|k| stories.get(6 + si * 6 + k).copied())).collect();
    let mut pics = media::Pictures::for_input(word.len().saturating_add(data.len()));
    pics.read_controls(&comp);
    document(
        Source {
            comp: &comp,
            word: &word,
            data: &data,
            table: &table,
            fib: &fib,
            version: dop::Version::Word97,
            pieces: &pieces,
            chpx_bins: &chpx_bins,
            papx_bins: &papx_bins,
            fonts: &fonts,
            font_kinds: &font_kinds,
            raw_styles: &raw_styles,
            standard_fonts,
            numbering: list::parse(&table, &fib, &fonts),
            lists: None,
            // Bookmark CPs are in the whole document's CP space, so every story walk gets them and
            // emits those in its own range: a header's bookmarks lie in the header subdocument.
            marks: notes::with_parts(notes::parse_bookmarks(&table, &fib), &table, &fib),
            revs,
            sects,
            headers,
            pics,
        },
        limits,
    )
}

/// TagCraft: what is read of a file before its text is walked: the same for Word 97-2003 files and
/// for Word 6.0/95 ones, whose formatting is translated.
struct Source<'a> {
    comp: &'a craft_cfb::CompoundFile<'a>,
    word: &'a [u8],
    /// The stream that holds the pictures.
    data: &'a [u8],
    /// The stream the FIB's pairs point into.
    table: &'a [u8],
    fib: &'a fib::Fib,
    version: dop::Version,
    pieces: &'a PieceTable,
    chpx_bins: &'a Bins,
    papx_bins: &'a Bins,
    fonts: &'a [String],
    font_kinds: &'a [fontkind::FontKind],
    raw_styles: &'a [stsh::RawStyle],
    standard_fonts: stsh::StandardFonts,
    numbering: craft_wordmodel::Numbering,
    /// A Word 6.0/95 file's numbering, made into lists as its paragraphs are read.
    lists: Option<&'a word6::Lists>,
    /// Bookmark boundaries.
    marks: Vec<(u32, notes::Mark)>,
    revs: rmark::Revisions,
    sects: Vec<sections::Section>,
    /// Each section's header and footer stories, in the header subdocument.
    headers: Vec<[Option<(u32, u32)>; 6]>,
    pics: media::Pictures,
}

/// TagCraft: the document `src` describes: every story walked into blocks, and the parts and
/// sections put together.
fn document(src: Source<'_>, limits: Limits) -> Result<Document, DocbinError> {
    let Source { word, data, table, fib, .. } = src;
    let word6 = src.version == dop::Version::Word6;
    let mut doc = Document::new();
    // Word opens Word 97-2003 files, and older ones, in compatibility mode 11 (Word 2003); the model's
    // default 15 would apply Word 2013+ justification and line-breaking rules to them.
    doc.settings.compat_mode = Some(11);
    if let Some(core) = metadata::read(src.comp) {
        doc.core = core;
    }
    doc.body.clear();
    doc.styles = Arc::new(file_language(fmt::stylesheet(src.raw_styles, src.fonts, src.standard_fonts), word));
    doc.numbering = Arc::new(src.numbering);
    fontkind::keep(src.font_kinds, &mut doc);
    // TagCraft: the document's own properties.
    if let Some(dop) = fib.pair(fib::pair::DOP).and_then(|(f, l)| table.get(f as usize..(f as usize).checked_add(l as usize)?)) {
        dop::apply(dop, src.version, &mut doc);
    }
    let sheet: StyleSheet = StyleSheet::clone(&doc.styles);
    let (revs, sects) = (src.revs, src.sects);
    // Subdocument layout in the CP space: main document, footnotes, headers, macros (Word 6.0/95),
    // comments, endnotes, text boxes, header text boxes.
    // Story ranges from the Table stream are hostile: each is clamped to its subdocument's
    // length here and to the last piece's CP inside `walk`.
    let ftn_base = fib.ccp.text;
    let hdd_base = fib.ccp.text.saturating_add(fib.ccp.ftn);
    let edn_base = hdd_base.saturating_add(fib.ccp.hdd).saturating_add(fib.ccp.mcr).saturating_add(fib.ccp.atn);
    let mut pics = src.pics;
    // Every materialised character comes from at least one byte of the WordDocument stream, so a
    // legitimate document's total text (body plus every header, footnote and text box, each read
    // once) cannot exceed its stream. A hostile piece or story table that aliases the same bytes
    // many times can, so the walk is held to twice the stream's size — generous for real files,
    // tight against aliasing — and never past `limits.max_chars`.
    let chars = CharBudget::new(word.len(), limits.max_chars);
    let work = Work::new(MAX_WORK);
    let paragraphs = ParaBudget::new(limits.max_paragraphs);
    let txbx_base = edn_base.saturating_add(fib.ccp.edn);
    let hdr_txbx_base = txbx_base.saturating_add(fib.ccp.txbx);
    let field_kinds = fields::kinds(
        table,
        fib,
        &[
            (fib::pair::PLCF_FLD_MOM, 0),
            (fib::pair::PLCF_FLD_HDR, hdd_base),
            (fib::pair::PLCF_FLD_FTN, ftn_base),
            (fib::pair::PLCF_FLD_EDN, edn_base),
            (fib::pair::PLCF_FLD_TXBX, txbx_base),
            (fib::pair::PLCF_FLD_HDR_TXBX, hdr_txbx_base),
        ],
    );
    let ctx = WalkCtx {
        word,
        data,
        pieces: src.pieces,
        chpx_bins: src.chpx_bins,
        papx_bins: src.papx_bins,
        fonts: src.fonts,
        raw_styles: src.raw_styles,
        sheet: &sheet,
        field_kinds: &field_kinds,
        lists: src.lists,
        notes: &[],
        marks: &src.marks,
        drawn: &[],
        sect_ends: &[],
        chars: &chars,
        paragraphs: &paragraphs,
        work: &work,
        revs: &revs,
        own_note: None,
    };

    // TagCraft: bullets that are pictures: the characters of a bookmark in the document's own text.
    if let Some((start, _)) = src.marks.iter().find(|(_, m)| matches!(m, notes::Mark::Start(name) if name == "_PictureBullets")) {
        list::picture_bullets(Arc::make_mut(&mut doc.numbering), |nth| {
            let fc = ctx.pieces.fc_of_cp(start.checked_add(nth)?)?;
            Some(pics.get(data, pic_location(ctx.chpx_bins.chpx(word, fc))?)?.key.clone())
        });
    } else {
        list::picture_bullets(Arc::make_mut(&mut doc.numbering), |_| None);
    }

    // Drawings: text box stories become parts first, then the floating shapes and pictures
    // anchored in the main document and the headers, found by their anchor CP while walking.
    let art = fib
        .pair(fib::pair::DGG_INFO)
        .and_then(|(f, l)| table.get(f as usize..(f as usize).saturating_add(l as usize)))
        .map(officeart::content)
        .unwrap_or_default();
    // TagCraft: the pages' background, where the document asks for it to be seen.
    if let Some(sp) = art.background.as_ref().filter(|_| doc.passthrough.remove(dop::SHOWS_BACKGROUND).is_some()) {
        drawing::page_background(sp, &art.bstore, word, &mut pics, &mut doc);
    }
    let mut tb_stories = std::collections::HashMap::new();
    let mut drawn: Vec<(u32, InlineObject)> = Vec::new();
    for (txt, doa, anchors_at, base, len) in [
        (fib::pair::PLCF_TXBX_TXT, fib::pair::PLCF_DOA_MOM, 0, txbx_base, fib.ccp.txbx),
        (fib::pair::PLCF_HDR_TXBX_TXT, fib::pair::PLCF_DOA_HDR, hdd_base, hdr_txbx_base, fib.ccp.hdr_txbx),
    ] {
        // TagCraft: Word 6.0/95 text boxes take their stories in turn.
        if word6 {
            let mut parts = Vec::new();
            for ab in word6::text_boxes(table, fib.pair(txt)) {
                parts.push(match story(base, len, ab).filter(|_| doc.parts.len() < MAX_PARTS) {
                    Some((a, b)) => {
                        let blocks = story_blocks(&ctx, a, b, &mut pics)?;
                        Some(doc.add_part(PartKind::TextBox, blocks))
                    }
                    None => None,
                });
            }
            let mut parts = parts.into_iter();
            let mut next_story = |margin: u16| {
                let id = parts.next().flatten()?;
                if let Some(part) = doc.parts.get_mut(&id) {
                    part.body.inset = Some([u32::from(margin) * 635; 4]);
                }
                Some(id)
            };
            drawn.extend(word6::anchors(word, fib.pair(doa), anchors_at, &mut next_story));
            continue;
        }
        for (spid, ab) in drawing::textbox_stories(table, fib.pair(txt)) {
            let Some((a, b)) = story(base, len, ab) else { continue };
            if doc.parts.len() >= MAX_PARTS || tb_stories.contains_key(&spid) {
                continue;
            }
            let blocks = story_blocks(&ctx, a, b, &mut pics)?;
            tb_stories.insert(spid, doc.add_part(PartKind::TextBox, blocks));
        }
    }
    let build = drawing::Build { bstore: &art.bstore, delay: word, stories: &tb_stories, doc: std::cell::RefCell::new(&mut doc), boxes: Default::default() };
    drawn.extend(drawing::anchors(table, fib.pair(fib::pair::PLC_SPA_MOM), 0, &art.main, &build, &mut pics));
    drawn.extend(drawing::anchors(table, fib.pair(fib::pair::PLC_SPA_HDR), hdd_base, &art.header, &build, &mut pics));
    build.link_boxes();
    drawn.sort_by_key(|(cp, _)| *cp);
    let ctx = WalkCtx { drawn: &drawn, ..ctx };

    // Header and footer parts. A section with none of its own has the previous section's.
    let mut hf_ids: Vec<(usize, usize, u32)> = Vec::new();
    for (si, own) in src.headers.iter().enumerate() {
        for (k, ab) in own.iter().enumerate() {
            let Some(ab) = *ab else { continue };
            let Some((a, b)) = story(hdd_base, fib.ccp.hdd, ab) else { continue };
            if doc.parts.len() >= MAX_PARTS {
                continue;
            }
            let kind = match k {
                0 | 1 | 4 => PartKind::Header,
                _ => PartKind::Footer,
            };
            let blocks = header_story_blocks(&ctx, a, b, &mut pics)?;
            if !blocks.is_empty() {
                let id = doc.add_part(kind, blocks);
                hf_ids.push((si, k, id));
            }
        }
    }

    // Footnote and endnote stories: each text range becomes a part; the reference CPs then
    // link to the part ids during the main walk.
    let mut note_links: Vec<(u32, NoteKind, u32)> = Vec::new();
    for (cp, ab) in notes::parse_notes(table, fib, fib::pair::PLCF_FND_REF, fib::pair::PLCF_FND_TXT) {
        let Some((a, b)) = story(ftn_base, fib.ccp.ftn, ab) else { continue };
        // TagCraft: the note's own number, in its text, refers to the note itself.
        let blocks = story_blocks(&WalkCtx { own_note: Some(NoteKind::Footnote), ..ctx }, a, b, &mut pics)?;
        if !blocks.is_empty() && doc.parts.len() < MAX_PARTS {
            let id = doc.add_part(PartKind::Footnote, blocks);
            if let Some(part) = doc.parts.get_mut(&id) {
                own_note_number(&mut part.blocks, id, 0);
            }
            note_links.push((cp, NoteKind::Footnote, id));
        }
    }
    for (cp, ab) in notes::parse_notes(table, fib, fib::pair::PLCF_END_REF, fib::pair::PLCF_END_TXT) {
        let Some((a, b)) = story(edn_base, fib.ccp.edn, ab) else { continue };
        let blocks = story_blocks(&WalkCtx { own_note: Some(NoteKind::Endnote), ..ctx }, a, b, &mut pics)?;
        if !blocks.is_empty() && doc.parts.len() < MAX_PARTS {
            let id = doc.add_part(PartKind::Endnote, blocks);
            if let Some(part) = doc.parts.get_mut(&id) {
                own_note_number(&mut part.blocks, id, 0);
            }
            note_links.push((cp, NoteKind::Endnote, id));
        }
    }
    // Sorted so the main walk finds each reference by binary search.
    note_links.sort_by_key(|(cp, _, _)| *cp);
    let mut sect_ends: Vec<u32> = sects.iter().map(|s| s.end_cp).collect();
    sect_ends.sort_unstable();
    let ctx = WalkCtx { notes: &note_links, sect_ends: &sect_ends, ..ctx };

    // Sections: each section's properties attach to the paragraph that ends it (its story of
    // header/footer parts included); the section reaching the end of the text is the final one.
    let mut paras = walk(&ctx, 0, fib.ccp.text, &mut pics);
    ctx.check_budgets()?;
    // The first paragraph ending at each CP, found once rather than by a scan per section.
    let mut ending: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for (i, p) in paras.iter().enumerate() {
        ending.entry(p.end_cp).or_insert(i);
    }
    let last = sects.last().map(|s| s.props.clone());
    for (si, sec) in sects.iter().enumerate() {
        let mut props = sec.props.clone();
        let id_of = |k: usize| hf_ids.iter().find(|(s, kk, _)| *s == si && *kk == k).map(|(_, _, id)| *id);
        props.headers = HeaderSet { even: id_of(0), default: id_of(1), first: id_of(4) };
        props.footers = HeaderSet { even: id_of(2), default: id_of(3), first: id_of(5) };
        let is_final = si + 1 == sects.len() || sec.end_cp >= fib.ccp.text;
        if is_final {
            continue; // handled below through `last`
        }
        if let Some(p) = ending.get(&sec.end_cp).and_then(|&i| paras.get_mut(i)) {
            p.para.section = Some(Box::new(props));
        }
    }
    if let Some(mut l) = last {
        let si = sects.len().saturating_sub(1);
        let id_of = |k: usize| hf_ids.iter().find(|(s, kk, _)| *s == si && *kk == k).map(|(_, _, id)| *id);
        l.headers = HeaderSet { even: id_of(0), default: id_of(1), first: id_of(4) };
        l.footers = HeaderSet { even: id_of(2), default: id_of(3), first: id_of(5) };
        doc.last_section = l;
    }

    doc.media.extend(pics.media);
    doc.parts.extend(pics.art.parts.into_iter().map(|(id, part)| (id + media::ART_PARTS, part)));
    doc.revisions = revs.take();
    doc.body = table::assemble(paras);
    if let Some(lists) = src.lists {
        doc.numbering = Arc::new(lists.numbering());
    }
    doc.ensure_nonempty();
    work.log();
    dop::settle(&mut doc);
    Ok(doc)
}

/// TagCraft: where the styles name no language for the document, it is the language of the Word
/// that wrote the file (the `lid` of the file's header, [MS-DOC] §2.5.2 FibBase).
fn file_language(mut sheet: craft_wordmodel::StyleSheet, word: &[u8]) -> craft_wordmodel::StyleSheet {
    if sheet.default_chr.lang.is_none() {
        sheet.default_chr.lang = word.get(6..8).and_then(|b| lang::tag(u16::from_le_bytes([b[0], b[1]])));
    }
    sheet
}

/// Read a Word 6.0/95 file ([`word6`]): its formatting is translated to Word 97 sprms, and its
/// stories go through the same walk as a Word 97 file's.
fn read_word6(comp: &craft_cfb::CompoundFile<'_>, mut word: Vec<u8>, password: Option<&str>, limits: Limits) -> Result<Document, DocbinError> {
    // These versions have one scheme, Word 97's XOR obfuscation.
    if let Some(lkey) = word6::protection(&word) {
        let password = password.ok_or(DocbinError::PasswordRequired)?;
        crypt::Cipher::open(crypt::F_OBFUSCATED, lkey, &[], password)?.decrypt_word6(&mut word);
    }
    let content = word6::content(&word)?;
    let mut pics = media::Pictures::for_input(word.len());
    pics.word6 = true;
    pics.code_page = content.code_page;
    for id in &content.objects {
        pics.add_object(comp, *id);
    }
    document(
        Source {
            comp,
            word: &word,
            data: &word,
            table: &word,
            fib: &content.fib,
            version: dop::Version::Word6,
            pieces: &content.pieces,
            chpx_bins: &content.chpx,
            papx_bins: &content.papx,
            fonts: &content.fonts,
            font_kinds: &content.font_kinds,
            raw_styles: &content.styles,
            standard_fonts: stsh::StandardFonts::default(),
            numbering: craft_wordmodel::Numbering::default(),
            lists: Some(&content.lists),
            marks: notes::bookmarks_named(&word, &content.fib, &content.bookmarks),
            revs: content.revisions,
            sects: content.sections,
            headers: content.headers,
            pics,
        },
        limits,
    )
}

/// Walks one story into blocks. A walk that spent a shared budget is refused before its partial
/// list is assembled, so a flood does not build blocks it will throw away.
fn story_blocks(ctx: &WalkCtx<'_>, a: u32, b: u32, pics: &mut media::Pictures) -> Result<craft_wordmodel::Blocks, DocbinError> {
    let paras = walk(ctx, a, b, pics);
    ctx.check_budgets()?;
    Ok(table::assemble(paras))
}

/// A header or footer story's blocks without its guard paragraph mark. [MS-DOC] 2.3.3: a
/// non-empty header story ends with a paragraph mark that only separates it from the next story
/// and is not part of its contents, so a one-line header is stored as `text\r\r`. Laid out, the
/// guard would add an empty paragraph to every header and footer and push the body down when
/// the header reaches past the top margin (#5922).
///
/// Only an empty last paragraph after an ordinary one is dropped: a story that is nothing but a
/// mark stays a part (an empty header, not one linked to the previous section), and a mark right
/// after a table row stays the paragraph that closes the table.
fn header_story_blocks(ctx: &WalkCtx<'_>, a: u32, b: u32, pics: &mut media::Pictures) -> Result<craft_wordmodel::Blocks, DocbinError> {
    let mut paras = walk(ctx, a, b, pics);
    ctx.check_budgets()?;
    let outside_table = |p: &table::ParaOut| p.row.as_ref().is_none_or(|r| !r.in_table && !r.ttp && !r.cell_mark);
    // Bookmark boundaries at the guard's CP sit in the guard paragraph as U+FFFC objects. They
    // do not make it content: they move to the previous paragraph, so the bookmark keeps its
    // range, and the guard goes.
    let is_mark = |o: &InlineObject| matches!(o, InlineObject::BookmarkStart { .. } | InlineObject::BookmarkEnd { .. });
    if let [.., prev, last] = paras.as_slice() {
        let only_marks = last.para.objects.iter().all(is_mark)
            && last.para.text.chars().count() == last.para.objects.len()
            && last.para.text.chars().all(|c| c == '\u{FFFC}');
        let guard = outside_table(last) && only_marks && last.para.section.is_none();
        if guard
            && outside_table(prev)
            && let Some(last) = paras.pop()
            && let Some(prev) = paras.last_mut()
        {
            for run in last.para.runs {
                match prev.para.runs.last_mut() {
                    Some(r) if r.props == run.props => r.len += run.len,
                    _ => prev.para.runs.push(run),
                }
            }
            prev.para.text.push_str(&last.para.text);
            prev.para.objects.extend(last.para.objects);
        }
    }
    Ok(table::assemble(paras))
}

/// A story's CP range `[a, b)`, relative to a subdocument starting at `base` with `len`
/// CPs, as absolute CPs clamped to that subdocument; `None` when empty.
fn story(base: u32, len: u32, (a, b): (u32, u32)) -> Option<(u32, u32)> {
    let (a, b) = (a.min(len), b.min(len));
    if b <= a {
        return None;
    }
    Some((base.checked_add(a)?, base.checked_add(b)?))
}

/// Everything the walker needs besides its CP range.
struct WalkCtx<'a> {
    word: &'a [u8],
    data: &'a [u8],
    pieces: &'a PieceTable,
    chpx_bins: &'a Bins,
    papx_bins: &'a Bins,
    fonts: &'a [String],
    raw_styles: &'a [stsh::RawStyle],
    sheet: &'a StyleSheet,
    /// TagCraft: where fields begin, sorted, and the kind each is ([`fields::kinds`]).
    field_kinds: &'a [(u32, u8)],
    /// TagCraft: a Word 6.0/95 file's bullets and numbering.
    lists: Option<&'a word6::Lists>,
    /// (reference CP in the main document, kind, part id) for notes.
    notes: &'a [(u32, NoteKind, u32)],
    /// Bookmark boundaries (CPs in the whole document, every story), sorted for a sequential walk.
    marks: &'a [(u32, notes::Mark)],
    /// Floating shapes and pictures by anchor CP (absolute), sorted.
    drawn: &'a [(u32, InlineObject)],
    /// Where sections end (main-document CPs, sorted): the section mark (0x0C) just before
    /// each ends the section's last paragraph, it isn't a page break inside it.
    sect_ends: &'a [u32],
    /// Characters still allowed across every story walk of this document. Story ranges (headers,
    /// footnotes, text boxes) are hostile and can each span a whole subdocument, so thousands of
    /// them could otherwise materialise the same text thousands of times; this bounds the total.
    chars: &'a CharBudget,
    /// Paragraph and cell marks still allowed across every story walk ([`Limits::max_paragraphs`]).
    paragraphs: &'a ParaBudget,
    /// Repeated-work bytes left ([`MAX_WORK`]), and what they left out.
    work: &'a Work,
    /// Tracked insertions and deletions met so far.
    revs: &'a rmark::Revisions,
    /// TagCraft: the kind of note whose text is being walked. The note's own number in it (the
    /// footnote reference character at the start of a note's text) is a reference to the note
    /// itself, as a .docx file's `w:footnoteRef` is; it is given [`OWN_NOTE`] as its note until
    /// the note has its id ([`own_note_number`]).
    own_note: Option<NoteKind>,
}

/// TagCraft: stands for "the note this text is in", until that note has an id.
const OWN_NOTE: u32 = u32::MAX;

/// TagCraft: gives the note references that stand for the note's own number the note's `id`.
fn own_note_number(blocks: &mut craft_wordmodel::Blocks, id: u32, depth: usize) {
    for block in blocks.iter_mut() {
        let holds = |p: &Paragraph| p.objects.iter().any(|o| matches!(o, InlineObject::NoteRef { id: OWN_NOTE, .. }));
        match &**block {
            craft_wordmodel::Block::Para(p) if !holds(p) => continue,
            craft_wordmodel::Block::Table(_) if depth >= 8 => continue,
            _ => {}
        }
        match Arc::make_mut(block) {
            craft_wordmodel::Block::Para(p) => {
                for o in &mut p.objects {
                    if let InlineObject::NoteRef { id: own @ OWN_NOTE, .. } = o {
                        *own = id;
                    }
                }
            }
            craft_wordmodel::Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    own_note_number(&mut cell.blocks, id, depth + 1);
                }
            }
        }
    }
}

/// TagCraft: the number style `istd` has since: cb, a byte, the first and the last style renumbered,
/// their new numbers (`SPPOperand`).
fn renumbered(istd: u16, operand: &[u8]) -> u16 {
    let u16_at = |at: usize| operand.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    match (u16_at(2), u16_at(4)) {
        (Some(first), Some(last)) if (first..=last).contains(&istd) => u16_at(6 + 2 * usize::from(istd - first)).unwrap_or(istd),
        _ => istd,
    }
}

/// TagCraft: the paragraph's style, `istd` in its own formatting, after what a fast save says since:
/// another style (`sprmPIstd`), the one that took its number (`sprmPIstdPermute`), or a heading of a
/// level so many deeper (`sprmPIncLvl`).
fn p_istd(istd: u16, grpprl: &[u8]) -> u16 {
    let u16_at = |v: &[u8], at: usize| v.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    sprm::iter(grpprl).fold(istd, |istd, prl| match prl.op {
        0x4600 => u16_at(prl.operand, 0).unwrap_or(istd),
        0xC601 => renumbered(istd, prl.operand),
        0x2602 if (1..=9).contains(&istd) => {
            let by = prl.operand.first().map_or(0, |v| i16::from(v.cast_signed()));
            (istd.cast_signed() + by).clamp(1, 9).cast_unsigned()
        }
        _ => istd,
    })
}

impl WalkCtx<'_> {
    /// TagCraft: the id of paragraph style `istd`.
    fn style_id(&self, istd: u16) -> Option<String> {
        self.raw_styles.get(usize::from(istd)).filter(|s| !s.name.is_empty()).map(|s| fmt::style_id(&s.name))
    }

    /// TagCraft: the style of the paragraph that holds `cp`, and the CP of the mark that ends it
    /// (or of the last character before `cp_end`). The mark says what style the paragraph has, and
    /// its text's toggles (bold and the like) are read against that style.
    fn style_ahead(&self, cp: u32, cp_end: u32) -> (Option<String>, u32) {
        let mut at = cp;
        while at < cp_end {
            match self.pieces.char_at(self.word, at) {
                Ok(('\r' | '\u{7}', _)) => break,
                Ok(('\u{C}', _)) if self.sect_ends.binary_search(&at.saturating_add(1)).is_ok() => break,
                Ok((_, units)) => at = at.saturating_add(units),
                Err(next) => at = next,
            }
        }
        if at >= cp_end {
            return (None, cp_end.saturating_sub(1));
        }
        let (mut istd, _) = self.papx_bins.papx(self.word, self.pieces.fc_of_cp(at).unwrap_or(0));
        if let PrmRef::Grpprl { grpprl: Some(g), .. } = self.pieces.piece_prm(at) {
            istd = p_istd(istd, g);
        }
        (self.style_id(istd), at)
    }

    fn check_budgets(&self) -> Result<(), DocbinError> {
        if self.paragraphs.exceeded.get() {
            return Err(self.paragraphs.limit_error());
        }
        if self.chars.exceeded.get() {
            return Err(self.chars.limit_error());
        }
        Ok(())
    }
}

/// Characters still allowed across every story walk of this document, and whether a walk ran into
/// the end of them (the read then fails with [`DocbinError::Limit`]).
struct CharBudget {
    left: std::cell::Cell<u64>,
    exceeded: std::cell::Cell<bool>,
    cap: u64,
    aliased: bool,
}

impl CharBudget {
    fn new(word_len: usize, max_chars: u64) -> Self {
        let stream_cap = (word_len as u64).saturating_mul(2);
        let aliased = stream_cap <= max_chars;
        let cap = stream_cap.min(max_chars);
        Self { left: std::cell::Cell::new(cap), exceeded: std::cell::Cell::new(false), cap, aliased }
    }

    /// Spends one character; false (and the overrun noted) when none are left.
    fn spend(&self) -> bool {
        match self.left.get().checked_sub(1) {
            Some(left) => {
                self.left.set(left);
                true
            }
            None => {
                self.exceeded.set(true);
                false
            }
        }
    }

    fn limit_error(&self) -> DocbinError {
        if self.aliased {
            DocbinError::Limit(format!("the document's text repeats more than {} characters", self.cap))
        } else {
            DocbinError::Limit(format!("the document has more than {} characters", self.cap))
        }
    }
}

/// The paragraph and cell marks still allowed in this document, and whether a walk ran into
/// the end of them (the read then fails).
struct ParaBudget {
    left: std::cell::Cell<usize>,
    exceeded: std::cell::Cell<bool>,
    cap: usize,
}

impl ParaBudget {
    fn new(max_paragraphs: usize) -> Self {
        Self { left: std::cell::Cell::new(max_paragraphs), exceeded: std::cell::Cell::new(false), cap: max_paragraphs }
    }

    /// Spends one mark; false (and the overrun noted) when none are left.
    fn spend(&self) -> bool {
        match self.left.get().checked_sub(1) {
            Some(left) => {
                self.left.set(left);
                true
            }
            None => {
                self.exceeded.set(true);
                false
            }
        }
    }

    fn limit_error(&self) -> DocbinError {
        DocbinError::Limit(format!("the document has more than {} paragraphs and table cells", self.cap))
    }
}

/// State while assembling one paragraph from per-CP formatting.
#[derive(Default)]
struct ParaBuild {
    text: String,
    runs: Vec<Run>,
    props: craft_wordmodel::props::ParaProps,
    mark: CharProps,
    /// Which resolved formatting ([`FmtState::generation`]) the last character came from, while
    /// the last run is still the one it extended: the same generation means equal properties.
    run_gen: Option<u64>,
    /// Inline objects, each anchored at a U+FFFC pushed into `text`.
    objects: Vec<InlineObject>,
}

impl ParaBuild {
    fn push(&mut self, c: char, props: CharProps) {
        self.run_gen = None;
        let len = c.len_utf8();
        match self.runs.last_mut() {
            Some(r) if r.props == props => r.len += len,
            _ => self.runs.push(Run { len, props }),
        }
        self.text.push(c);
    }

    /// [`ParaBuild::push`] for properties that are resolved once and shared by many characters:
    /// they are cloned only when a run starts, and not even compared while `generation` stays
    /// the same.
    fn push_shared(&mut self, c: char, props: &CharProps, generation: u64) {
        let len = c.len_utf8();
        match self.runs.last_mut() {
            Some(r) if self.run_gen == Some(generation) || r.props == *props => r.len += len,
            _ => self.runs.push(Run { len, props: props.clone() }),
        }
        self.run_gen = Some(generation);
        self.text.push(c);
    }

    /// TagCraft: [`ParaBuild::push`] for text of one formatting.
    fn push_str(&mut self, text: &str, props: CharProps) {
        self.run_gen = None;
        match self.runs.last_mut() {
            Some(r) if r.props == props => r.len += text.len(),
            _ if text.is_empty() => {}
            _ => self.runs.push(Run { len: text.len(), props }),
        }
        self.text.push_str(text);
    }

    /// TagCraft: an inline object, at the U+FFFC that stands for it.
    fn push_obj(&mut self, object: InlineObject, props: CharProps) {
        self.push('\u{FFFC}', props);
        self.objects.push(object);
    }
}

/// One story walk's bookmark boundaries: only those in its own range, since the CPs are in the
/// whole document's CP space and those before the range belong to earlier stories.
struct MarkWalk<'a> {
    marks: std::iter::Peekable<std::slice::Iter<'a, (u32, notes::Mark)>>,
    /// Bookmarks this walk started and has not ended, by name. A story's last CP is the next
    /// one's first, so an end found there closes a bookmark of the story before and is left out;
    /// what is still open when the walk stops is closed at its end ([`MarkWalk::close_open`]).
    open: std::collections::BTreeMap<&'a str, usize>,
    /// Pays for each bookmark copied ([`Cost::Bookmark`]).
    work: &'a Work,
}

impl<'a> MarkWalk<'a> {
    fn new(marks: &'a [(u32, notes::Mark)], cp_start: u32, work: &'a Work) -> Self {
        let first = marks.partition_point(|(mcp, _)| *mcp < cp_start);
        MarkWalk { marks: marks[first..].iter().peekable(), open: std::collections::BTreeMap::new(), work }
    }

    /// Emit the boundaries up to `cp` as inline objects. `<=` so a boundary inside a skipped
    /// stretch is still emitted (late) rather than blocking every later one.
    ///
    /// A start is charged for itself and its end together, so a start emitted always has its
    /// end paid for; a start the budget refuses is not opened, and its end is then left out too.
    fn emit_through(&mut self, cp: u32, pb: &mut ParaBuild) {
        while let Some((_, m)) = self.marks.next_if(|(mcp, _)| *mcp <= cp) {
            let obj = match m {
                notes::Mark::Start(name) => {
                    let pair = 2 * (std::mem::size_of::<InlineObject>() + name.len()) as u64;
                    if !self.work.charge(pair, Cost::Bookmark) {
                        continue;
                    }
                    *self.open.entry(name.as_str()).or_default() += 1;
                    InlineObject::BookmarkStart { name: name.clone() }
                }
                notes::Mark::End(name) => match self.open.get_mut(name.as_str()) {
                    Some(n) if *n > 0 => {
                        *n -= 1;
                        InlineObject::BookmarkEnd { name: name.clone() }
                    }
                    _ => continue,
                },
            };
            pb.push('\u{FFFC}', CharProps::default());
            pb.objects.push(obj);
        }
    }

    /// Ends every bookmark this walk started and did not end, at the end of the walk's text:
    /// in `pb` when it holds text, else in the last paragraph that is not an empty row-end
    /// mark. A walk can stop before an end: at the story's last CP (an end there is the next
    /// story's first), or early when the character budget is spent. The ends were paid for
    /// with their starts.
    ///
    /// An empty row-end (TTP) mark only terminates its row; text in it would make
    /// [`table::assemble`] read it as one more cell, so the ends go into the cell before it.
    fn close_open(self, pb: &mut ParaBuild, out: &mut [ParaOut]) {
        let ends = self.open.into_iter().flat_map(|(name, n)| std::iter::repeat_n(name, n));
        let row_end = |p: &ParaOut| p.para.text.is_empty() && p.row.as_ref().is_some_and(|r| r.ttp);
        let last = out.iter_mut().rev().find(|p| !row_end(p)).filter(|_| pb.text.is_empty());
        let (text, runs, objects) = match last {
            Some(p) => (&mut p.para.text, &mut p.para.runs, &mut p.para.objects),
            None => (&mut pb.text, &mut pb.runs, &mut pb.objects),
        };
        for name in ends {
            match runs.last_mut() {
                Some(r) if r.props == CharProps::default() => r.len += '\u{FFFC}'.len_utf8(),
                _ => runs.push(Run { len: '\u{FFFC}'.len_utf8(), props: CharProps::default() }),
            }
            text.push('\u{FFFC}');
            objects.push(InlineObject::BookmarkEnd { name: name.to_string() });
        }
    }
}

/// Walk a CP range, splitting paragraphs at 0x0D/0x07 marks, applying the direct character
/// formatting of each CP and the paragraph formatting of each mark. Works for the main
/// document and for any subdocument range (headers, footers, notes…). Field characters,
/// note references, bookmarks and inline pictures become inline objects; pictures go into
/// `pics`, which shares one media entry per Data-stream location.
///
/// The range is clamped to the last piece's CP, and unreadable stretches (gaps, truncated
/// pieces) are skipped a whole piece at a time, so the work is bounded by the text that
/// really exists, not by the CP numbers a file claims.
fn walk<'a>(ctx: &WalkCtx<'a>, cp_start: u32, cp_end: u32, pics: &mut media::Pictures) -> Vec<ParaOut> {
    let cp_end = cp_end.min(ctx.pieces.cp_end());
    let mut out = Vec::new();
    let mut pb = ParaBuild::default();
    let mut cp = cp_start;
    let mut marks = MarkWalk::new(ctx.marks, cp_start, ctx.work);
    // The fields being read: what is met goes to the innermost one until its end.
    let mut fields = Fields::default();
    let mut fmt = FmtState::default();
    // TagCraft: where the paragraph being read ends, once its style has been looked up.
    let mut styled_to = cp_start;
    while cp < cp_end {
        if cp >= styled_to {
            let (style, mark) = ctx.style_ahead(cp, cp_end);
            pb.props.style = style;
            styled_to = mark.saturating_add(1);
        }
        marks.emit_through(cp, &mut pb);
        let (c, units) = match ctx.pieces.char_at(ctx.word, cp) {
            Ok(found) => found,
            Err(next) => {
                cp = next;
                continue;
            }
        };
        // Every real character counts against the document-wide budget; once it is spent, stop
        // and fail the read rather than returning truncated text.
        if !ctx.chars.spend() {
            break;
        }
        // A section mark (0x0C) at a section's end is that section's last paragraph mark.
        let section_mark = c == '\u{C}' && ctx.sect_ends.binary_search(&cp.saturating_add(1)).is_ok();
        match c {
            '\r' | '\u{7}' | '\u{C}' if c != '\u{C}' || section_mark => {
                if !ctx.paragraphs.spend() {
                    break;
                }
                fields.spill(&mut pb);
                // Paragraph mark: its PAPX covers the FC range of the paragraph it ends, so
                // querying at the mark's own FC finds that paragraph's properties.
                let fc_mark = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
                let (istd, papx) = ctx.papx_bins.papx(ctx.word, fc_mark);
                // TagCraft: formatting too long for its page is in the Data stream.
                let papx = datafmt::whole(papx, ctx.data);
                // The Prm of the piece holding the mark adds its paragraph sprms after the PAPX's
                // ([MS-DOC] §2.4.6.1, step 5), as Word 6/95's fast saves record a paragraph change.
                let extra = prm_paragraph_sprms(ctx.pieces.piece_prm(cp), ctx.work);
                let combined;
                let papx: &[u8] = if extra.is_empty() {
                    papx
                } else {
                    // Re-framed from its Prls, so that a pad byte at its end can't swallow the
                    // first appended opcode.
                    let mut v: Vec<u8> = sprm::iter(papx).flat_map(|p| p.op.to_le_bytes().into_iter().chain(p.operand.iter().copied())).collect();
                    v.extend_from_slice(&extra);
                    combined = v;
                    &combined
                };
                // TagCraft: a fast save can change the style there too.
                let istd = p_istd(istd, &extra);
                pb.props.style = ctx.style_id(istd);
                let style_list = pb.props.style.as_deref().and_then(|id| ctx.sheet.get(id)).and_then(|st| st.para.numbering);
                let format = datafmt::row(papx, ctx.data);
                let mut row = table::decode_with_revs(&format.grpprl, Some(ctx.revs));
                row.cell_mark |= c == '\u{7}';
                // TagCraft: the table's style, which only the formatting for newer versions names.
                if row.ttp {
                    let newer = format.newer.map(|g| table::decode_with_revs(g, None)).unwrap_or_default();
                    row.look = row.look.or(newer.look);
                    row.style = row.istd.or(newer.istd).and_then(|i| ctx.style_id(i)).and_then(|id| tablestyle::named(ctx.sheet, &id, format.worked_out));
                }
                // Only table marks keep their table context; a plain paragraph would carry
                // a `RowInfo` (about 300 bytes) it never uses.
                let row = row.is_table().then(|| Box::new(row));
                // TagCraft: what the paragraph says of its frame is over what its style does.
                if sprm::iter(papx).any(|prl| fmt::is_frame(&prl)) {
                    let base = |st: &&craft_wordmodel::styles::Style| st.based_on.as_deref().and_then(|b| ctx.sheet.get(b));
                    let own = pb.props.style.as_deref().and_then(|id| ctx.sheet.get(id));
                    pb.props.frame = std::iter::successors(own, base).take(32).find_map(|st| st.para.frame.clone());
                }
                apply_para_sprms(&mut pb.props, papx, style_list, ctx.revs);
                let fc = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
                let chpx = ctx.chpx_bins.chpx(ctx.word, fc);
                pb.mark = char_props_with_revs(ctx, chpx, ctx.pieces.piece_prm(cp), &CharProps::default());
                let done = std::mem::take(&mut pb);
                out.push(ParaOut {
                    para: Paragraph {
                        text: done.text,
                        runs: done.runs,
                        props: done.props,
                        mark: done.mark,
                        objects: done.objects,
                        ..Default::default()
                    },
                    end_cp: cp.saturating_add(1),
                    row,
                });
            }
            // Field begin/separator/end ([MS-DOC] §2.9.84 Plcfld).
            '\u{13}' => {
                let kind = ctx.field_kinds.binary_search_by_key(&cp, |(at, _)| *at).ok().and_then(|i| ctx.field_kinds.get(i));
                fields.begin(field_props(&pb, ctx, cp), kind.map_or(0, |(_, kind)| *kind));
            }
            '\u{14}' => {
                // TagCraft: the mark between a control's field and its picture says which of the
                // file's objects the control is.
                let fc = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
                if let Some(id) = pic_location(ctx.chpx_bins.chpx(ctx.word, fc)) {
                    fields.control_at(id);
                }
                fields.separate(&mut pb);
            }
            '\u{15}' => {
                let flags = ctx.field_kinds.binary_search_by_key(&cp, |(at, _)| *at).ok().and_then(|i| ctx.field_kinds.get(i));
                fields.end(&mut pb, ctx.work, ctx.sheet.default_chr.lang.as_deref(), flags.is_some_and(|(_, f)| f & 0x10 != 0));
            }
            '\u{1}' => {
                // Inline picture: the CHPX of the anchor carries sprmCPicLocation.
                let fc = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
                let chpx = ctx.chpx_bins.chpx(ctx.word, fc);
                let fc_pic = pic_location(chpx);
                // TagCraft: in a field's instruction, a form field's data ([`formfield`]).
                if formfield::is_field_data(chpx)
                    && let Some(slot) = fields.form_slot()
                    && let Some(form) = fc_pic.and_then(|at| formfield::xml(ctx.data, at, pics.word6.then_some(pics.code_page)))
                {
                    *slot = form;
                    cp = cp.saturating_add(units);
                    continue;
                }
                // TagCraft: an embedded object's picture is in the object's own storage.
                let object = media::object_of(chpx).filter(|_| pics.word6);
                let pic = match object {
                    Some(id) => pics.object(id),
                    None => fc_pic.and_then(|at| pics.get(ctx.data, at)),
                };
                match pic {
                    Some(p) if !p.drawn.is_empty() => {
                        for object in &p.drawn {
                            if ctx.work.charge(object_cost(object), Cost::FloatingObject) {
                                fields.obj(&mut pb, object.clone(), anchor_props(ctx, cp));
                            }
                        }
                    }
                    Some(p) => {
                        // Every anchor of a picture gets its own copy of the alt text; the
                        // copies are charged to the work budget (#3709).
                        let alt = if ctx.work.charge(p.alt.len() as u64, Cost::AltText) { p.alt.clone() } else { String::new() };
                        let props = char_props_with_revs(ctx, chpx, ctx.pieces.piece_prm(cp), &CharProps::default());
                        let picture = InlineObject::Image {
                            media: p.key.clone(),
                            w: p.w,
                            h: p.h,
                            alt,
                            float: Default::default(),
                            crop: p.crop,
                            fx: Default::default(),
                            ole: None,
                        };
                        let mut picture = word_shapes::framed::framed(picture, p.frame.clone(), true);
                        if let Some(c) = fields.take_control().and_then(|(class, id)| pics.control(&class, id)) {
                            c.attach(&mut picture);
                        }
                        fields.obj(&mut pb, picture, props);
                    }
                    None => pics.dropped(cp),
                }
            }
            '\u{8}' => {
                // Drawn object anchor: the floating shape or picture anchored at this CP.
                let at = ctx.drawn.partition_point(|(c, _)| *c < cp);
                // Each copy (a story can be walked more than once) is charged to the work budget
                // by what a clone copies: a picture's alt text, a group with all its members (#3710).
                for (_, obj) in ctx.drawn.get(at..).unwrap_or_default().iter().take_while(|(c, _)| *c == cp) {
                    if !ctx.work.charge(object_cost(obj), Cost::FloatingObject) {
                        continue;
                    }
                    let mut obj = obj.clone();
                    if let Some(c) = fields.take_control().and_then(|(class, id)| pics.control(&class, id)) {
                        c.attach(&mut obj);
                    }
                    fields.obj(&mut pb, obj, anchor_props(ctx, cp));
                }
            }
            '\u{2}' => {
                // Footnote or endnote reference; custom symbols share the same character.
                let at = ctx.notes.partition_point(|(c, _, _)| *c < cp);
                if let Some((_, kind, id)) = ctx.notes.get(at).filter(|(c, _, _)| *c == cp) {
                    fields.obj(&mut pb, InlineObject::NoteRef { kind: *kind, id: *id, custom: String::new() }, anchor_props(ctx, cp));
                } else if let Some(kind) = ctx.own_note {
                    // TagCraft: in a note's text, the note's own number.
                    fields.obj(&mut pb, InlineObject::NoteRef { kind, id: OWN_NOTE, custom: String::new() }, anchor_props(ctx, cp));
                }
            }
            '\t' => push_formatted(&mut pb, cp, '\t', ctx, &mut fields, &mut fmt),
            '\u{B}' => push_formatted(&mut pb, cp, '\n', ctx, &mut fields, &mut fmt),
            '\u{C}' => push_formatted(&mut pb, cp, '\u{C}', ctx, &mut fields, &mut fmt),
            '\u{E}' => push_formatted(&mut pb, cp, '\u{E}', ctx, &mut fields, &mut fmt),
            '\u{1E}' => push_formatted(&mut pb, cp, '\u{2011}', ctx, &mut fields, &mut fmt),
            '\u{1F}' => push_formatted(&mut pb, cp, '\u{AD}', ctx, &mut fields, &mut fmt),
            // Object anchors, comment references and other special characters are dropped
            // (or handled by later passes).
            c if (c as u32) < 0x20 => {}
            c => {
                // TagCraft: a note whose mark is a character of the writer's own choice.
                let at = ctx.notes.partition_point(|(n, _, _)| *n < cp);
                match ctx.notes.get(at).filter(|(n, _, _)| *n == cp && fields.none_open()) {
                    Some((_, kind, id)) => {
                        let fc = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
                        let props = char_props_with_revs(ctx, ctx.chpx_bins.chpx(ctx.word, fc), ctx.pieces.piece_prm(cp), &CharProps::default());
                        pb.push_obj(InlineObject::NoteRef { kind: *kind, id: *id, custom: c.to_string() }, props);
                    }
                    None => push_formatted(&mut pb, cp, c, ctx, &mut fields, &mut fmt),
                }
            }
        }
        cp = cp.saturating_add(units);
    }
    fields.spill(&mut pb);
    marks.close_open(&mut pb, &mut out);
    if !pb.text.is_empty() {
        let done = pb;
        out.push(ParaOut {
            para: Paragraph { text: done.text, runs: done.runs, props: done.props, mark: done.mark, objects: done.objects, ..Default::default() },
            end_cp: cp_end,
            row: None,
        });
    }
    if let Some(lists) = ctx.lists {
        lists.resolve(&mut out, ctx.sheet);
    }
    out
}

/// Bytes a clone of `obj` copies: the object itself plus a picture's alt text, a group with all
/// its members (#3710).
fn object_cost(obj: &InlineObject) -> u64 {
    let shallow = std::mem::size_of::<InlineObject>() as u64;
    match obj {
        InlineObject::Image { alt, .. } => shallow.saturating_add(alt.len() as u64),
        InlineObject::Group { children, .. } => children.iter().fold(shallow, |n, c| n.saturating_add(object_cost(&c.obj))),
        _ => shallow,
    }
}

/// The properties of an object anchor at `cp`: only its revision marks, so a tracked
/// insertion or deletion of a picture, note reference or field survives.
fn anchor_props(ctx: &WalkCtx<'_>, cp: u32) -> CharProps {
    let fc = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
    let mut props = CharProps::default();
    ctx.revs.mark(&mut props, ctx.chpx_bins.chpx(ctx.word, fc), ctx.pieces.piece_prm(cp));
    props
}

/// TagCraft: the formatting of the character that begins a field at `cp`, its revision marks
/// with it. A field with no result of its own to show (a form's check box) is drawn in it.
fn field_props(pb: &ParaBuild, ctx: &WalkCtx<'_>, cp: u32) -> CharProps {
    let fc = ctx.pieces.fc_of_cp(cp).unwrap_or(0);
    let default;
    let base = match pb.props.style.as_deref().and_then(|id| ctx.sheet.get(id)) {
        Some(style) => &style.chr,
        None => {
            default = CharProps::default();
            &default
        }
    };
    char_props_with_revs(ctx, ctx.chpx_bins.chpx(ctx.word, fc), ctx.pieces.piece_prm(cp), base)
}

/// `sprmCPicLocation` from a CHPX grpprl: the fc of the picture in the Data stream.
fn pic_location(chpx: &[u8]) -> Option<u32> {
    for prl in sprm::iter(chpx) {
        if prl.op == C_PIC_LOCATION {
            return match prl.operand {
                [b0, b1, b2, b3, ..] => Some(u32::from_le_bytes([*b0, *b1, *b2, *b3])),
                _ => None,
            };
        }
    }
    None
}

/// `sprmCSymbol` from a CHPX grpprl: the font table index and the character code of a symbol
/// character ([MS-DOC] §2.6.1, CSymbolOperand).
fn symbol_operand(chpx: &[u8]) -> Option<(u16, u16)> {
    for prl in sprm::iter(chpx) {
        if prl.op == C_SYMBOL
            && let [f0, f1, c0, c1, ..] = prl.operand
        {
            return Some((u16::from_le_bytes([*f0, *f1]), u16::from_le_bytes([*c0, *c1])));
        }
    }
    None
}

/// `sprmPIlfo` operand (a signed 16-bit value, [MS-DOC] §2.6.2) → the num id, if the
/// paragraph is in a list. 0x0001-0x07FE is a 1-based LFO index; 0xF802-0xFFFF (-2046..=-1)
/// is the negation of one and keeps the paragraph's own indents, which we do by leaving the
/// level's indents out of the paragraph (they never enter `ParaProps` anyway). 0 and 0xF801
/// mean "not in a list".
fn num_of(ilfo: i32) -> Option<u32> {
    match ilfo {
        0x0001..=0x07FE | -0x07FE..=-1 => Some(ilfo.unsigned_abs()),
        _ => None,
    }
}

/// Resolve the character properties for the character at `cp`: the CHPX grpprl of its FC,
/// plus the piece's Prm, over the paragraph style's base character props. Inside a field,
/// the character is recorded into the instruction or the cached result instead of (or as
/// well as) the visible text.
fn push_formatted<'a>(pb: &mut ParaBuild, cp: u32, c: char, ctx: &WalkCtx<'a>, fields: &mut Fields, st: &mut FmtState<'a>) {
    // The piece and the CHPX run of the previous character usually cover this one too.
    let span = match st.span.filter(|s| s.contains(cp)) {
        Some(s) => Some(s),
        None => {
            st.span = ctx.pieces.span(cp);
            st.span
        }
    };
    let fc = span.and_then(|s| s.fc_at(cp)).unwrap_or(0);
    let run = match st.chpx.filter(|r| r.contains(fc)) {
        Some(r) => r,
        None => {
            let r = ctx.chpx_bins.chpx_run(ctx.word, fc);
            st.chpx = Some(r);
            r
        }
    };
    let grpprl = run.grpprl;
    let prm = span.map_or(0, |s| s.prm());
    let style = pb.props.style.as_deref();
    let contents_link = fields.in_contents_link();
    let hit = st
        .memo
        .as_ref()
        .is_some_and(|m| std::ptr::eq(m.chpx, grpprl) && m.prm == prm && m.style.as_deref() == style && m.contents_link == contents_link);
    if !hit {
        let default;
        let base = match style.and_then(|id| ctx.sheet.get(id)) {
            Some(sty) => &sty.chr,
            None => {
                default = CharProps::default();
                &default
            }
        };
        let piece_prm = ctx.pieces.piece_prm(cp);
        let props = char_props(ctx, grpprl, piece_prm, base, contents_link);
        st.memo = Some(FmtMemo { chpx: grpprl, prm, style: style.map(str::to_owned), contents_link, props });
        st.generation += 1;
    }
    let Some(m) = st.memo.as_ref() else { return };
    // A symbol character (Insert › Symbol) is stored as the placeholder U+0028 with
    // sprmCSymbol carrying the font and the character code ([MS-DOC] §2.6.1).
    let symbol = if c == '(' { symbol_operand(grpprl) } else { None };
    if symbol.is_none() && fields.is_text() {
        pb.push_shared(c, &m.props, st.generation);
        return;
    }
    let mut props = m.props.clone();
    let mut c = c;
    if let Some((ftc, xchar)) = symbol {
        if let Some(font) = ctx.fonts.get(usize::from(ftc)) {
            props.font = Some(font.clone());
        }
        if let Some(sym) = char::from_u32(u32::from(xchar)) {
            c = sym;
        }
    }
    fields.text(pb, c.encode_utf8(&mut [0; 4]), props);
}

/// What the walk carries from one character to the next while it resolves formatting: the piece
/// and the CHPX run the last character was in (so most characters need no search), and the last
/// formatting resolved.
#[derive(Default)]
struct FmtState<'a> {
    span: Option<piece::PieceSpan<'a>>,
    chpx: Option<fkp::ChpxRun<'a>>,
    memo: Option<FmtMemo<'a>>,
    /// Counts the memo's replacements, so equal values mean the same properties.
    generation: u64,
}

/// The last character formatting resolved, reused while the CHPX, the piece's Prm and the
/// paragraph style stay the same, so a Prm grpprl (up to 64 KB) is interpreted once per
/// formatting change, not once per character (#3692).
struct FmtMemo<'a> {
    /// The CHPX grpprl, compared by address: a slice of the WordDocument stream, or of a Word 6.0/95
    /// file's translated runs, both of which stay put for the walk.
    chpx: &'a [u8],
    prm: u16,
    style: Option<String>,
    /// TagCraft: the text is a link in a table of contents ([`char_props`]).
    contents_link: bool,
    props: CharProps,
}

/// The paragraph and table sprms (sgc 1 and 5) of a piece's Prm, as Prls to append to a
/// paragraph's PAPX: a Prm0's single sprm, or those of the Prm1's grpprl. A Prm1 grpprl is
/// charged to `work`, as for [`apply_prm`].
fn prm_paragraph_sprms(prm: PrmRef<'_>, work: &Work) -> Vec<u8> {
    let mut out = Vec::new();
    match prm {
        PrmRef::Sprm0 { isprm, val } => {
            if let Some(op) = sprm::from_prm0(isprm)
                && matches!(Prl { op, operand: &[] }.sgc(), 1 | 5)
            {
                out.extend_from_slice(&op.to_le_bytes());
                out.push(val);
            }
        }
        PrmRef::Grpprl { grpprl: Some(g), .. } => {
            if !work.charge(g.len() as u64, Cost::Formatting) {
                return out;
            }
            for prl in sprm::iter(g).filter(|p| matches!(p.sgc(), 1 | 5)) {
                out.extend_from_slice(&prl.op.to_le_bytes());
                out.extend_from_slice(prl.operand);
            }
        }
        PrmRef::None | PrmRef::Grpprl { grpprl: None, .. } => {}
    }
    out
}

/// Apply paragraph sprms from `papx`, including numbering and tracked formatting revisions
/// (`sprmPWall` + `sprmPPropRMark`).
///
/// TagCraft: `style_list` is the list the paragraph's style puts it in: a level with no list of its
/// own is a level of that one, and list 0 takes the paragraph out of it.
fn apply_para_sprms(props: &mut craft_wordmodel::props::ParaProps, papx: &[u8], style_list: Option<NumRef>, revs: &rmark::Revisions) {
    let mut ilvl: Option<u8> = None;
    let mut ilfo: Option<i32> = None;
    let mut old_para: Option<craft_wordmodel::props::ParaProps> = None;
    let mut para_rmark = rmark::PropRMark::default();
    let list = |ilvl: Option<u8>, ilfo: Option<i32>| match (ilfo, style_list) {
        (Some(ilfo), _) => match num_of(ilfo) {
            Some(num) => Some(NumRef { num, level: ilvl.unwrap_or(0) }),
            None => style_list.map(|_| NumRef { num: 0, level: 0 }),
        },
        (None, Some(of_style)) => ilvl.filter(|l| *l != of_style.level).map(|level| NumRef { num: of_style.num, level }),
        (None, None) => None,
    };
    // TagCraft: the newer of the two sprms that add to the left indent is the one that counts.
    let nested = sprm::iter(papx).any(|prl| prl.op == fmt::P_NEST);
    for prl in sprm::iter(papx) {
        match prl.op {
            P_ILVL => ilvl = Some(prl.operand.first().copied().unwrap_or(0).min(8)),
            P_ILFO => {
                ilfo = Some(match prl.operand {
                    [b0, b1, ..] => i32::from(i16::from_le_bytes([*b0, *b1])),
                    _ => 0,
                });
            }
            rmark::P_WALL => {
                old_para = if rmark::wall_on(prl.operand) {
                    let mut snap = props.clone();
                    if let Some(old) = list(ilvl, ilfo) {
                        snap.numbering = Some(old);
                    }
                    Some(snap)
                } else {
                    None
                };
            }
            rmark::P_PROP_RMARK | rmark::P_PROP_RMARK_90 => para_rmark.apply(prl.operand),
            _ if prl.sgc() == 1 && !(nested && prl.op == fmt::P_NEST80) => fmt::apply_para(props, &prl),
            _ => {}
        }
    }
    fmt::sides_by_direction(props, papx);
    if let Some(num) = list(ilvl, ilfo) {
        props.numbering = Some(num);
    }
    if let Some(mut prev) = old_para
        && let Some(rev) = para_rmark.revision(revs)
    {
        prev.num_change = None;
        prev.fmt_change = None;
        props.fmt_change = craft_wordmodel::props::PropChange::boxed(rev, prev);
    }
}

/// Character props from a CHPX grpprl and a piece's Prm, including tracked insertions,
/// deletions, and formatting revisions (`sprmCWall` + `sprmCPropRMark`).
///
/// TagCraft: `base` is the paragraph style's formatting, which toggles are read against; the result
/// holds only what the text sets over it, its character style's formatting with it. That style goes
/// first, whatever its place in the CHPX: the rest of the CHPX is what differs from it.
fn char_props_with_revs(ctx: &WalkCtx<'_>, grpprl: &[u8], prm: PrmRef<'_>, base: &CharProps) -> CharProps {
    char_props(ctx, grpprl, prm, base, false)
}

/// TagCraft: [`char_props_with_revs`]; `contents_link` is for the text of a link in a table of
/// contents, which Word shows without the Hyperlink style it has.
fn char_props(ctx: &WalkCtx<'_>, grpprl: &[u8], prm: PrmRef<'_>, base: &CharProps, contents_link: bool) -> CharProps {
    let WalkCtx { fonts, raw_styles, work, revs, .. } = *ctx;
    let mut p = CharProps::default();
    let mut old: Option<CharProps> = None;
    let mut prop_rmark = rmark::PropRMark::default();
    // The paragraph style's formatting with the character style's over it, once there is one.
    let mut styled: Option<CharProps> = None;
    let istd_of = |prl: &Prl<'_>| (prl.op == fmt::C_ISTD).then(|| prl.operand.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]))).flatten();
    let shown = |istd: &u16| !contents_link || raw_styles.get(usize::from(*istd)).is_none_or(|s| s.name != "Hyperlink");
    // TagCraft: `sprmCIstdPermute`, the number the style has since
    let mut istd_now = sprm::iter(grpprl).fold(None, |istd, prl| match prl.op {
        fmt::C_ISTD_PERMUTE => istd.map(|i| renumbered(i, prl.operand)),
        _ => istd_of(&prl).or(istd),
    });
    if let Some(istd) = istd_now.filter(shown) {
        fmt::character_style(&mut p, styled.get_or_insert_with(|| base.clone()), istd, raw_styles, fonts);
    }
    let mut in_prm = false;
    let mut apply = |prl: &Prl<'_>, in_prm: bool| {
        if prl.sgc() != 2 {
            return;
        }
        match prl.op {
            rmark::C_WALL => old = if rmark::wall_on(prl.operand) { Some(p.clone()) } else { None },
            rmark::C_PROP_RMARK90 | rmark::C_PROP_RMARK => prop_rmark.apply(prl.operand),
            fmt::C_ISTD | fmt::C_ISTD_PERMUTE if in_prm => {
                let istd = istd_of(prl).or_else(|| istd_now.map(|i| renumbered(i, prl.operand)).filter(|i| Some(*i) != istd_now));
                if let Some(istd) = istd {
                    istd_now = Some(istd);
                    let mut under = base.clone();
                    fmt::character_style(&mut p, &mut under, istd, raw_styles, fonts);
                    styled = Some(under);
                }
            }
            _ => fmt::apply_char(&mut p, prl, styled.as_ref().unwrap_or(base), fonts),
        }
    };
    for prl in sprm::iter(grpprl) {
        apply(&prl, in_prm);
    }
    in_prm = true;
    match prm {
        PrmRef::None | PrmRef::Grpprl { grpprl: None, .. } => {}
        PrmRef::Sprm0 { isprm, val } => {
            if let Some(op) = sprm::from_prm0(isprm) {
                let operand = [val];
                apply(&Prl { op, operand: &operand }, in_prm);
            }
        }
        PrmRef::Grpprl { grpprl: Some(g), .. } => {
            if work.charge(g.len() as u64, Cost::Formatting) {
                for prl in sprm::iter(g) {
                    apply(&prl, in_prm);
                }
            }
        }
    }
    revs.mark(&mut p, grpprl, prm);
    if let Some(mut prev) = old
        && let Some(rev) = prop_rmark.revision(revs)
    {
        prev.ins = None;
        prev.del = None;
        prev.link = None;
        prev.fmt_change = None;
        p.fmt_change = craft_wordmodel::props::PropChange::boxed(rev, prev);
    }
    p
}

/// Read a root-level stream fully; `None` if it is absent or cannot be read. A stream larger than
/// [`MAX_STREAM`] is [`DocbinError::Limit`], and nothing is allocated for it.
fn stream(comp: &craft_cfb::CompoundFile<'_>, name: &str) -> Result<Option<Vec<u8>>, DocbinError> {
    match comp.read_path_capped(name, MAX_STREAM) {
        Ok(v) => Ok(Some(v)),
        Err(craft_cfb::Error::LimitExceeded(e)) => Err(DocbinError::Limit(format!("{name} stream: {e}"))),
        Err(_) => Ok(None),
    }
}

