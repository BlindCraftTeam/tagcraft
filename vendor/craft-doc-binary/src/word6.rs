//! Word 6.0 and Word 95 `.doc` files (`wIdent` 0xA5DC, and 0xA697 to 0xA699 for the East Asian
//! versions; `nFib` 0x0065 and 0x0068).
//!
//! No public specification describes this version: [MS-DOC] covers Word 97 and later. What is here
//! comes from the layout of real files checked against what Word and LibreOffice show of them, from
//! LibreOffice's own reader, and from the Word 97 structures in [MS-DOC] that these files visibly
//! share.
//!
//! Everything a Word 97 file's reader gives the document is read: the text of every story (main
//! text, headers and footers, footnotes and endnotes, text boxes) with its code pages, character,
//! paragraph, table and section formatting, styles, bullets and numbering, fields, bookmarks,
//! tracked changes, pictures, embedded objects' pictures, drawn objects, and the document's own
//! properties. The formatting is translated to Word 97 sprms ([`sprm`]), and the walk through the
//! text is the one Word 97 files get.
//!
//! The layout:
//!
//! - A compound file with a `WordDocument` stream and **no Table stream**: the structures that
//!   Word 97 keeps in `0Table`/`1Table`, and the pictures it keeps in `Data`, are in the
//!   WordDocument stream itself.
//! - The FIB is one fixed block. The flags at 0x0A have the Word 97 meaning for bit 2 (fast-saved,
//!   set exactly in the files that carry a piece table), bit 8 (encrypted) and bit 12 (fExtChar).
//!   The text starts at the u32 at 0x18; from 0x34, the length in characters of each story.
//! - From 0x58, (u32 fc, u32 lcb) pairs, in the order of Word 97's `FibRgFcLcb97`: the first 38,
//!   then, after 10 bytes that are not pairs, the rest from 0x192.
//! - Text is one byte per character, in the code page of the font of its run. The FIB's language
//!   does not choose it: files marked English hold Russian and Czech text that Word shows as such.
//!   With fExtChar it is two bytes per character: UTF-16 in a 0xA5DC file; in one of an East Asian
//!   version a lead and a trail byte of the run's East Asian code page (the lead in the high byte),
//!   or a single byte in the low one.
//! - Both bin tables hold 2-byte page numbers (Word 97: 4 bytes). The FKP pages have the Word 97
//!   layout, except that a paragraph page's entries are 7 bytes (an offset byte and 6 more; Word
//!   97: 13), and a PAPX is a count of 2-byte words followed by exactly that many words: the
//!   2-byte style index, then the grpprl (padded with one 0 byte to whole words).
//! - A bin table can list fewer pages than there are (one, usually). The FIB has the first
//!   character and the first paragraph page (2 bytes each, at 0x18A), then how many there are of
//!   each; those pages follow one another.
//! - Sprms have **1-byte opcodes** ([`sprm`]).
//! - A font table entry is a size byte (the entry's length − 1), a flags byte, a 2-byte weight, the
//!   charset byte, one more byte, then the name in 8-bit characters.
//! - The stylesheet (pair 1) has the Word 97 shape with smaller parts: a u16 header size (14),
//!   then a header of that many bytes whose first two words are the style count and the size of
//!   a style's fixed part (8, Word 97: 10);
//!   then per style a u16 size (0: an empty slot) and that many bytes: the fixed part (sti, then
//!   kind and base style, then UPX count and next style, then a size), the name (a length byte,
//!   8-bit characters, a 0), and the UPXs, each a u16 size and its bytes, padded to even. A
//!   paragraph style's first UPX is its style index and paragraph sprms, the second its character
//!   sprms; a character style has one, its character sprms.
//! - The header stories are only those there are: first the note separators the document's
//!   properties name, then each section's, as its sprm 153 names them.

mod drawing;
mod numbering;
mod sprm;

use std::borrow::Cow;

use craft_codepage::charset_code_page;
use craft_wordmodel::section::{Columns, SectionProps};

use crate::DocbinError;
use crate::fib::{Fib, SubDocs, pair};
use crate::fkp::{Bins, TranslatedRun};
use crate::fontkind::FontKind;
use crate::piece::{CodePageRun, PieceTable, SYMBOL_CODE_PAGE, Word6Store, Word6Text};
use crate::rmark::Revisions;
use crate::sections::Section;
use crate::stsh::RawStyle;

pub(crate) use drawing::anchors;
pub(crate) use numbering::Lists;
use numbering::ListFacts;

/// `wIdent` of a Word 6.0/95 file, and of one written by an East Asian version (Japanese, Korean,
/// Chinese).
const W_IDENT: u16 = 0xA5DC;
const W_IDENT_JAPANESE: u16 = 0xA697;
const W_IDENT_KOREAN: u16 = 0xA698;
const W_IDENT_CHINESE: u16 = 0xA699;
const OFF_LID: usize = 0x06;
const OFF_FLAGS: usize = 0x0A;
/// The password's verifier (u16) and key (u16), as Word 97's `lKey`.
const OFF_LKEY: usize = 0x0E;
/// Fast-saved: the text is in pieces listed by a piece table.
const F_COMPLEX: u16 = 0x0004;
/// Password-protected.
const F_ENCRYPTED: u16 = 0x0100;
/// Two bytes to each character.
const F_EXT_CHAR: u16 = 0x1000;
/// The document's character set (u16): 0 Windows, 0x0100 Macintosh (all 8-bit text is Mac Roman,
/// whatever the fonts say), 0x0002 Symbol (every byte a private-use character). Upstream says
/// Word reads the bytes above ASCII of any other value as U+FFFD.
const OFF_CHSE: usize = 0x14;
const OFF_FC_MIN: usize = 0x18;
const OFF_FC_MAC: usize = 0x1C;
/// The stories' lengths: text, footnotes, headers, macros, comments, endnotes, text boxes, headers'
/// text boxes.
const OFF_CCP: usize = 0x34;
/// The (fc, lcb) pairs: the first [`PAIRS_BEFORE`] here, the others from [`OFF_MORE_PAIRS`] to the
/// end of what is known of the FIB.
const OFF_PAIRS: usize = 0x58;
const PAIRS_BEFORE: usize = 38;
const OFF_MORE_PAIRS: usize = 0x192;
const PAIRS: usize = 62;
/// The first page of character formatting, that of paragraph formatting, then how many pages there
/// are of each.
const OFF_PAGES: usize = 0x18A;
/// The FIB must reach past the piece table's pair.
const MIN_FIB: usize = OFF_PAIRS + 34 * 8;
/// Bin table entries read, as for Word 97 (`fkp::MAX_BINS`).
const MAX_BINS: usize = 100_000;
/// FKP runs read (character or paragraph): far more than any real file's, and few enough to stay small.
const MAX_RUNS: usize = 1_000_000;
/// The font table's entries: more than any real file has.
const MAX_FONTS: usize = 0x1_0000;
/// Bookmark names and authors read of one table.
const MAX_NAMES: usize = 10_000;
/// Text boxes read of one table.
const MAX_TEXT_BOXES: usize = 10_000;
/// FKP page size in bytes.
const PAGE: usize = 512;
/// Size of a paragraph FKP entry (offset byte + 6).
const PAPX_BX: usize = 7;
/// Styles read: style indexes stop below 0x0FFF ("no style").
const MAX_STYLES: usize = 0x0FFE;
/// Base-style links followed when a style inherits a font, a language or numbering.
const MAX_STYLE_DEPTH: usize = 16;
/// The character sprms that name a run's font, its language and its charset.
const SPRM_FONT: u8 = 93;
const SPRM_FONT_WESTERN: u8 = 111;
const SPRM_FONT_EAST_ASIAN: u8 = 112;
const SPRM_LID: u8 = 97;
const SPRM_CHARSET: u8 = 73;
/// The section sprm that says which headers and footers a section has of its own.
const SPRM_HEADERS: u8 = 153;

fn ident(word: &[u8]) -> Option<u16> {
    word.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// Is this WordDocument stream a Word 6.0/95 one?
pub(crate) fn is_word6(word: &[u8]) -> bool {
    matches!(ident(word), Some(W_IDENT | W_IDENT_JAPANESE..=W_IDENT_CHINESE))
}

/// The verifier and key of a password-protected file; `None` for one that is not protected.
pub(crate) fn protection(word: &[u8]) -> Option<u32> {
    let flags = word.get(OFF_FLAGS..OFF_FLAGS + 2)?;
    let lkey = word.get(OFF_LKEY..OFF_LKEY + 4)?;
    (is_word6(word) && u16::from_le_bytes([flags[0], flags[1]]) & F_ENCRYPTED != 0).then(|| u32::from_le_bytes([lkey[0], lkey[1], lkey[2], lkey[3]]))
}

/// What the head of the file says of its text besides where its structures are.
struct Head {
    complex: bool,
    /// Text of two bytes to a character (fExtChar).
    wide: bool,
    far_east: bool,
    chse: u16,
    fc_min: u32,
    fc_mac: u32,
}

/// Read the FIB: what Word 97's would say (its pairs then point into the WordDocument stream), and
/// the rest.
fn fib(word: &[u8]) -> Result<(Fib, Head), DocbinError> {
    let u16_at = |at: usize| word.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |at: usize| word.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if word.len() < MIN_FIB {
        return Err(DocbinError::NotWord(format!("Word 6.0/95 WordDocument stream is {} bytes", word.len())));
    }
    let flags = u16_at(OFF_FLAGS);
    let head = Head {
        complex: flags & F_COMPLEX != 0,
        wide: flags & F_EXT_CHAR != 0,
        far_east: ident(word) != Some(W_IDENT),
        chse: u16_at(OFF_CHSE),
        fc_min: u32_at(OFF_FC_MIN),
        fc_mac: u32_at(OFF_FC_MAC),
    };
    // The lengths are signed, as Word 97's: one below 0 is damage.
    let ccp = |i: usize| (u32_at(OFF_CCP + 4 * i) as i32).max(0) as u32;
    let sub = SubDocs { text: ccp(0), ftn: ccp(1), hdd: ccp(2), mcr: ccp(3), atn: ccp(4), edn: ccp(5), txbx: ccp(6), hdr_txbx: ccp(7) };
    sub.total()?;
    let mut pairs = vec![0u32; 2 * PAIRS];
    // Text that starts inside the FIB's usual room leaves fewer pairs.
    let end = if head.fc_min as usize >= MIN_FIB { word.len().min(head.fc_min as usize) } else { MIN_FIB };
    for i in 0..PAIRS {
        let at = if i < PAIRS_BEFORE { OFF_PAIRS + 8 * i } else { OFF_MORE_PAIRS + 8 * (i - PAIRS_BEFORE) };
        // Word 97's drawings are not here ([`anchors`] reads the older ones).
        if at + 8 > end || matches!(i, pair::PLC_SPA_MOM | pair::PLC_SPA_HDR | pair::DGG_INFO) {
            continue;
        }
        if let Some([fc, lcb]) = pairs.get_mut(2 * i..2 * i + 2) {
            (*fc, *lcb) = (u32_at(at), u32_at(at + 4));
        }
    }
    Ok((Fib { which_tbl_stm: false, ccp: sub, pairs }, head))
}

/// Everything the walk needs from a Word 6.0/95 file besides its text stream.
pub(crate) struct Content {
    /// TagCraft: the code page of what no run's font or language gives one.
    pub(crate) code_page: u16,
    pub(crate) fib: Fib,
    pub(crate) pieces: PieceTable,
    /// Character formatting, translated to Word 97 grpprls.
    pub(crate) chpx: Bins,
    /// Paragraph formatting and table rows, translated to Word 97 grpprls.
    pub(crate) papx: Bins,
    /// Font names by index (the walk resolves translated font sprms against them).
    pub(crate) fonts: Vec<String>,
    /// The same fonts, with the kind of their letters.
    pub(crate) font_kinds: Vec<FontKind>,
    /// The styles by index, their formatting translated to Word 97 grpprls.
    pub(crate) styles: Vec<RawStyle>,
    /// The bullets and numbering the formatting names.
    pub(crate) lists: Lists,
    pub(crate) sections: Vec<Section>,
    /// Each section's own headers and footers, as Word 97 orders them (even, odd, even footer, odd
    /// footer, first, first footer): their places in the header story.
    pub(crate) headers: Vec<[Option<(u32, u32)>; 6]>,
    pub(crate) bookmarks: Vec<String>,
    pub(crate) revisions: Revisions,
    /// The embedded objects shown in the text: the numbers their storages are named by.
    pub(crate) objects: Vec<u32>,
}

/// Read what a Word 6.0/95 file's text is formatted and laid out with.
///
/// 8-bit text decodes, as Word does, in the code page of: the document's character set when it
/// is the Mac's or the symbols' ([`OFF_CHSE`]); else the font a piece's Prm names (as Word 95 writes when a fast
/// save changes a font) when its charset has a code page; else, the same for the font of the
/// character run, or the one its paragraph style (or a base of it) names; else the language of
/// the run, or of its paragraph style; else Windows-1252. A font is only one named somewhere:
/// font 0 is not a fallback, and a font with the ANSI charset leaves the choice to the language.
pub(crate) fn content(word: &[u8]) -> Result<Content, DocbinError> {
    let (fib, head) = fib(word)?;
    let far_east = head.far_east;
    let table = |i: usize| fib.pair(i).filter(|&(_, lcb)| lcb > 0);
    let fonts = table(pair::STTBF_FFN).map(|(fc, lcb)| font_table(word, fc, lcb)).unwrap_or_default();
    let chp_runs = table(pair::PLCF_BTE_CHPX).map(|(fc, lcb)| fkp_runs(word, (fc, lcb), false)).unwrap_or_default();
    let pap_runs = table(pair::PLCF_BTE_PAPX).map(|(fc, lcb)| fkp_runs(word, (fc, lcb), true)).unwrap_or_default();
    let east_asian = far_east.then(|| east_asian_code_page(word, &fonts));
    // A style's name is in the system's code page: Windows-1252, but for the East Asian versions'.
    let dialect = |code_page: u16| sprm::Dialect { far_east, fonts: &fonts, code_page };
    let (styles, facts) =
        table(pair::STSHF).map(|(fc, lcb)| stylesheet(word, fc, lcb, &dialect(1252), east_asian.unwrap_or(1252))).unwrap_or_default();
    // TagCraft: any other number is none that Word gives. One file from Word 95 has such a number,
    // and its text is Windows': its letters above ASCII are read, not lost.
    let windows = !matches!(head.chse, 0x0100 | 0x0002) || (far_east && head.chse != 0x0100);
    let default_code_page = match head.chse {
        // Text that no run covers is formatted by the Normal style.
        _ if windows => text_code_page(&fonts, &facts, 0, None, None),
        0x0100 => MAC_ROMAN,
        _ => SYMBOL_CODE_PAGE,
    };
    let dialect = dialect(default_code_page);
    let code_pages = if windows { code_page_runs(&chp_runs, &pap_runs, &facts, &fonts, far_east, default_code_page) } else { Vec::new() };
    let east_asian_pages = match east_asian {
        Some(default) if head.wide => east_asian_runs(&chp_runs, &fonts, default),
        _ => Vec::new(),
    };
    let store = match (head.wide, far_east) {
        (false, _) => Word6Store::Bytes,
        (true, false) => Word6Store::Utf16,
        (true, true) => Word6Store::Pairs,
    };
    // Text in an East Asian code page (a lead and a trail byte for most characters) is read by the
    // piece walk, a pair as one character over two CPs, or over one where each has two bytes.
    let text = Word6Text { store, default_code_page, code_pages, east_asian: east_asian.unwrap_or(0), east_asian_pages };

    // The sections, with what the numbering and the headers need of them.
    let revisions = Revisions::by(pascal_strings(word, table(pair::STTBF_RMARK)).map(|s| crate::piece::bytes_text(default_code_page, s)).collect());
    let sections = crate::sections::parse_with(word, word, &fib, &revisions, &section_defaults(word), |g| Cow::Owned(sprm::translate_section(g)));
    let own: Vec<&[u8]> = section_grpprls(word, &fib);
    let outlines = sections.iter().zip(&own).map(|(s, g)| (s.end_cp, numbering::outline_of(g))).collect();
    let lists = Lists::new(fonts.clone(), default_code_page, outlines);
    let headers = headers(word, &fib, &own);

    let translate = |g: &[u8]| sprm::translate(g, &dialect);
    // A Prc then carries Word 97 sprms, as the CHPXs and PAPXs do: the walk applies its character
    // sprms to the piece's text and its paragraph sprms to the paragraph whose mark the piece holds.
    let translate_prc = |g: &[u8]| {
        let mut out = translate(g);
        lists.name(&ListFacts::of(g, far_east), &mut out);
        out
    };
    let pieces = if head.complex {
        let (fc, lcb) = table(pair::CLX).ok_or_else(|| DocbinError::Malformed("the fast-saved file has no piece table".into()))?;
        let piece_code_page = |grpprl: &[u8]| last_font(grpprl, far_east).filter(|_| windows).and_then(|f| font_code_page(&fonts, f));
        PieceTable::parse_word6(word, fc, lcb, text, piece_code_page, translate_prc)?
    } else {
        // Word reads no more characters than the text's byte range (fcMin..fcMac) holds, one byte
        // each or two, whatever the character counts say.
        let unit = if head.wide { 2 } else { 1 };
        let total = u32::try_from(fib.ccp.total()?).unwrap_or(u32::MAX);
        PieceTable::contiguous_word6(head.fc_min, total.min(head.fc_mac.saturating_sub(head.fc_min) / unit), text)
    };
    let mut objects: Vec<u32> = Vec::new();
    let chpx = Bins::translated(
        chp_runs
            .iter()
            .map(|r| {
                let grpprl = translate(r.grpprl);
                objects.extend(crate::media::object_of(&grpprl));
                TranslatedRun { lo: r.lo, hi: r.hi, istd: 0, grpprl }
            })
            .collect(),
    );
    objects.sort_unstable();
    objects.dedup();
    let papx = Bins::translated(
        pap_runs
            .iter()
            .map(|r| {
                let mut grpprl = translate(r.grpprl);
                let facts = StyleFacts::list(&facts, r.istd, ListFacts::of(r.grpprl, far_east));
                lists.name(&facts, &mut grpprl);
                TranslatedRun { lo: r.lo, hi: r.hi, istd: r.istd, grpprl }
            })
            .collect(),
    );
    let bookmarks = pascal_strings(word, table(pair::STTBF_BKMK)).map(|s| crate::piece::bytes_text(default_code_page, s)).collect();
    Ok(Content {
        code_page: default_code_page,
        pieces,
        chpx,
        papx,
        fonts: fonts.iter().map(|f| f.name.clone()).collect(),
        font_kinds: fonts
            .iter()
            .map(|f| FontKind { name: f.name.clone(), family: f.family, charset: f.charset, other: f.other.clone() })
            .collect(),
        styles,
        lists,
        sections,
        headers,
        bookmarks,
        revisions,
        objects,
        fib,
    })
}

/// Mac OS Roman, the 8-bit text of a Macintosh Word document.
const MAC_ROMAN: u16 = craft_codepage::MAC_ROMAN_CODE_PAGE;

/// The strings of a table (`STTBF`) of these versions: its size in bytes, itself counted, then each
/// string after its own length.
fn pascal_strings(word: &[u8], pair: Option<(u32, u32)>) -> impl Iterator<Item = &[u8]> {
    let table = pair.and_then(|(fc, lcb)| word.get(fc as usize..(fc as usize).checked_add(lcb as usize)?)).unwrap_or_default();
    let size = table.get(..2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let mut rest = table.get(2..size.min(table.len())).unwrap_or_default();
    std::iter::from_fn(move || {
        let (&len, after) = rest.split_first()?;
        let string = after.get(..usize::from(len))?;
        rest = after.get(usize::from(len)..).unwrap_or_default();
        Some(string)
    })
    .take(MAX_NAMES)
}

/// A section's properties where it says nothing: those of Word's own new documents, in English and
/// in the other languages' versions.
fn section_defaults(word: &[u8]) -> SectionProps {
    let english = word.get(OFF_LID).is_none_or(|&lid| lid == 0x09 || lid == 0);
    let tw = |v: u16| f32::from(v) / 20.0;
    let (side, top, bottom, between) = if english { (1800, 1440, 1440, 720) } else { (1417, 1417, 1134, 708) };
    SectionProps {
        page_w: tw(12_240),
        page_h: tw(15_840),
        margin_left: tw(side),
        margin_right: tw(side),
        margin_top: tw(top),
        margin_bottom: tw(bottom),
        header: tw(720),
        footer: tw(720),
        columns: Columns { space: tw(between), ..Columns::default() },
        ..SectionProps::default()
    }
}

/// Each section's grpprl as stored, in order (an empty one where a section has none).
fn section_grpprls<'w>(word: &'w [u8], fib: &Fib) -> Vec<&'w [u8]> {
    let Some(plc) = fib.pair(pair::PLCF_SED).and_then(|(fc, lcb)| word.get(fc as usize..(fc as usize).checked_add(lcb as usize)?)) else {
        return Vec::new();
    };
    let n = plc.len().saturating_sub(4) / 16;
    let grpprl = |i: usize| -> Option<&'w [u8]> {
        let at = 4 * (n + 1) + 12 * i + 2;
        let fc = plc.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)?;
        let sepx = word.get(fc..)?;
        sepx.get(2..2 + usize::from(u16::from_le_bytes([*sepx.first()?, *sepx.get(1)?])))
    };
    (0..n).map(|i| grpprl(i).unwrap_or_default()).collect()
}

/// Each section's own headers and footers. The header story holds only those there are: the note
/// separators first, as many as the document's properties have bits for, then each section's in
/// the order of its sprm's bits.
fn headers(word: &[u8], fib: &Fib, sections: &[&[u8]]) -> Vec<[Option<(u32, u32)>; 6]> {
    let stories = crate::sections::header_stories(word, fib);
    let separators = fib.pair(pair::DOP).filter(|(_, lcb)| *lcb >= 2).and_then(|(fc, _)| word.get(fc as usize + 1)).copied().unwrap_or(0);
    let mut next = (separators & 0x3F).count_ones() as usize;
    sections
        .iter()
        .map(|grpprl| {
            let own = sprm::iter(grpprl, false).filter(|(op, _)| *op == SPRM_HEADERS).filter_map(|(_, v)| v.first().copied()).last().unwrap_or(0);
            std::array::from_fn(|k| {
                if own & (1 << k) == 0 {
                    return None;
                }
                next += 1;
                // One that holds a mark alone is the section before's.
                stories.get(next - 1).copied().filter(|(a, b)| b.saturating_sub(*a) >= 2)
            })
        })
        .collect()
}

/// The text box stories of a text box PLC, in the order of the boxes: places in the text boxes' own
/// text. One that starts before the end of the one before it is left empty, as Word 97's are, so no
/// text is read twice.
pub(crate) fn text_boxes(word: &[u8], pair: Option<(u32, u32)>) -> Vec<(u32, u32)> {
    let plc = pair.and_then(|(fc, lcb)| word.get(fc as usize..(fc as usize).checked_add(lcb as usize)?)).unwrap_or_default();
    let cps: Vec<u32> = plc.as_chunks::<4>().0.iter().take(MAX_TEXT_BOXES).map(|b| u32::from_le_bytes(*b)).collect();
    let mut kept_to = 0;
    cps.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            // The last mark only parts the story from the next.
            let end = if a < kept_to { a } else { b.saturating_sub(1).max(a) };
            kept_to = kept_to.max(b);
            (a, end)
        })
        .collect()
}

/// The code page of font `font`'s charset, if it has one (not for ANSI, default or symbol
/// charsets, whose text Word decodes by its language).
fn font_code_page(fonts: &[Font], font: u16) -> Option<u16> {
    fonts.get(usize::from(font)).and_then(Font::code_page)
}

/// The East Asian code page of a file of an East Asian version: that of the first font with such a
/// charset, else that of the version's own language.
fn east_asian_code_page(word: &[u8], fonts: &[Font]) -> u16 {
    fonts.iter().find_map(Font::east_asian_code_page).unwrap_or(match ident(word) {
        Some(W_IDENT_KOREAN) => 949,
        Some(W_IDENT_CHINESE) => match word.get(OFF_LID..OFF_LID + 2) {
            Some([0x04, 0x04]) => 950,
            _ => 936,
        },
        _ => 932,
    })
}

/// Windows' ANSI code page for the language `lid` (an LCID), which Word uses for 8-bit text in a
/// font without a charset of its own. Russian (1251) and English (1252) were checked against Word;
/// the rest is the standard Windows assignment.
fn lid_code_page(lid: u16) -> u16 {
    match lid & 0x03FF {
        // Serbian in Cyrillic (0x0C1A, 0x1C1A); Croatian and Serbian in Latin otherwise.
        0x1A => match lid {
            0x0C1A | 0x1C1A => 1251,
            _ => 1250,
        },
        0x02 | 0x19 | 0x22 | 0x23 | 0x2F | 0x3F | 0x40 | 0x44 | 0x50 => 1251,
        0x05 | 0x0E | 0x15 | 0x18 | 0x1B | 0x1C | 0x24 => 1250,
        0x08 => 1253,
        0x1F => 1254,
        0x0D => 1255,
        0x01 | 0x20 | 0x29 => 1256,
        0x25..=0x27 => 1257,
        0x2A => 1258,
        0x1E => 874,
        0x11 => 932,
        0x12 => 949,
        0x04 => match lid {
            0x0804 | 0x1004 => 936,
            _ => 950,
        },
        _ => 1252,
    }
}

/// A style's own font, language and numbering and its base, for inheritance.
#[derive(Clone, Debug, Default)]
struct StyleFacts {
    base: u16,
    font: Option<u16>,
    lid: Option<u16>,
    list: ListFacts,
}

impl StyleFacts {
    /// Style `istd` and the styles it is based on, nearest first.
    fn chain(facts: &[StyleFacts], istd: u16) -> impl Iterator<Item = &StyleFacts> {
        std::iter::successors(facts.get(usize::from(istd)), |f| facts.get(usize::from(f.base))).take(MAX_STYLE_DEPTH)
    }

    /// Style `istd`'s font and language, each from the style itself or the nearest base that has
    /// one.
    fn resolve(facts: &[StyleFacts], istd: u16) -> (Option<u16>, Option<u16>) {
        (Self::chain(facts, istd).find_map(|f| f.font), Self::chain(facts, istd).find_map(|f| f.lid))
    }

    /// The numbering of a paragraph of style `istd` that says `own` itself.
    fn list(facts: &[StyleFacts], istd: u16, own: ListFacts) -> ListFacts {
        Self::chain(facts, istd).filter(|f| !f.list.is_empty()).fold(own, |own, f| own.or(&f.list))
    }
}

/// The styles of the stylesheet at `word[fc..fc+lcb]`, by index (an empty slot is a default
/// style, which keeps the indexes aligned), with their formatting translated, and each style's
/// own facts. Reading stops at the first entry that runs past the table.
fn stylesheet(word: &[u8], fc: u32, lcb: u32, dialect: &sprm::Dialect, names: u16) -> (Vec<RawStyle>, Vec<StyleFacts>) {
    let Some(st) = (fc as usize).checked_add(lcb as usize).and_then(|end| word.get(fc as usize..end)) else { return Default::default() };
    let u16_at = |b: &[u8], at: usize| b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]));
    let Some(cb_header) = u16_at(st, 0).map(usize::from) else { return Default::default() };
    let (Some(cstd), Some(cb_base)) = (u16_at(st, 2), u16_at(st, 4)) else { return Default::default() };
    let cb_base = usize::from(cb_base);
    let (mut styles, mut facts) = (Vec::new(), Vec::new());
    let mut at = 2 + cb_header;
    for _ in 0..usize::from(cstd).min(MAX_STYLES) {
        let Some(cb) = u16_at(st, at).map(usize::from) else { break };
        let Some(std) = st.get(at + 2..at + 2 + cb) else { break };
        at += 2 + cb;
        let (style, fact) =
            style(std, cb_base, dialect, names).unwrap_or_else(|| (RawStyle::default(), StyleFacts { base: 0x0FFF, ..Default::default() }));
        styles.push(style);
        facts.push(fact);
    }
    crate::stsh::names_apart(&mut styles);
    (styles, facts)
}

/// One style entry (`None` for an empty slot or one too short for its fixed part and name).
fn style(std: &[u8], cb_base: usize, dialect: &sprm::Dialect, names: u16) -> Option<(RawStyle, StyleFacts)> {
    let u16_at = |at: usize| std.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]));
    if cb_base < 8 {
        return None;
    }
    let (sti, kind_base, upx_next) = (u16_at(0)? & 0x0FFF, u16_at(2)?, u16_at(4)?);
    let (stk, istd_base, cupx) = ((kind_base & 0x000F) as u8, kind_base >> 4, usize::from(upx_next & 0x000F));
    let len = usize::from(*std.get(cb_base)?);
    // A built-in style goes by its built-in name, as in Word, whatever name the file stores
    // ("Default" or "Обычный" for Normal). Other names are 8-bit, as Word shows them
    // (Windows-1252: names it couldn't store read back with '?').
    let stored = std.get(cb_base + 1..cb_base + 1 + len)?;
    let name: String = match crate::stsh::built_in_name(sti) {
        Some(built_in) => built_in.to_owned(),
        None => crate::piece::bytes_text(names, stored),
    };
    let mut upxs: Vec<&[u8]> = Vec::new();
    let mut j = cb_base + 1 + len + 1;
    for _ in 0..cupx.min(3) {
        j += j % 2;
        let Some(n) = u16_at(j).map(usize::from) else { break };
        let Some(upx) = std.get(j + 2..j + 2 + n) else { break };
        upxs.push(upx);
        j += 2 + n;
    }
    // A paragraph style: style index + paragraph sprms, then character sprms. A character style:
    // character sprms.
    let (papx, chpx) = match stk {
        1 => (upxs.first().and_then(|u| u.get(2..)).unwrap_or_default(), upxs.get(1).copied().unwrap_or_default()),
        _ => (&[][..], upxs.first().copied().unwrap_or_default()),
    };
    let far_east = dialect.far_east;
    let fact = StyleFacts { base: istd_base, font: last_font(chpx, far_east), lid: last_lid(chpx, far_east), list: ListFacts::of(papx, far_east) };
    Some((RawStyle { stk, istd_base, name, papx: sprm::translate(papx, dialect), chpx: sprm::translate(chpx, dialect), tapx: Vec::new() }, fact))
}

/// One font table entry.
#[derive(Clone, Debug, Default)]
struct Font {
    name: String,
    charset: u8,
    /// The kind of its letters ([`FontKind::family`]).
    family: u8,
    /// Another name of the font, where the table has one.
    other: String,
}

impl Font {
    fn is_symbol(&self) -> bool {
        self.charset == 2
    }

    fn code_page(&self) -> Option<u16> {
        charset_code_page(i32::from(self.charset))
    }

    fn east_asian_code_page(&self) -> Option<u16> {
        self.code_page().filter(|&cp| craft_codepage::is_multibyte_code_page(cp))
    }
}

/// The fonts of the font table at `word[fc..fc+lcb]`, by index. A truncated entry ends the table.
fn font_table(word: &[u8], fc: u32, lcb: u32) -> Vec<Font> {
    let Some(table) = (fc as usize).checked_add(lcb as usize).and_then(|end| word.get(fc as usize..end)) else { return Vec::new() };
    // The table starts with its own size, which bounds the entries along with `lcb`.
    let size = table.get(0..2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let table = table.get(..size.min(table.len())).unwrap_or_default();
    let mut fonts = Vec::new();
    let mut at = 2usize;
    while let Some(&cb_m1) = table.get(at) {
        let next = at + usize::from(cb_m1) + 1;
        // The entry must lie inside the table and hold its charset (one too short is corrupt).
        let Some(entry) = table.get(at..next) else { break };
        let (Some(&charset), Some(name)) = (entry.get(4), entry.get(6..)) else { break };
        if fonts.len() >= MAX_FONTS {
            break;
        }
        // An 8-bit name; font names are ASCII in every file seen, other bytes read as Latin-1.
        // TagCraft: the name of a font with an East Asian charset is in that charset's code page.
        let text = |name: &[u8]| -> String {
            let name = name.split(|&b| b == 0).next().unwrap_or_default();
            match charset_code_page(i32::from(charset)).filter(|&cp| craft_codepage::is_multibyte_code_page(cp)) {
                Some(code_page) => crate::piece::bytes_text(code_page, name),
                None => name.iter().map(|&b| char::from(b)).collect(),
            }
        };
        // The sixth byte says where among the characters another name starts, 0 for none.
        let other = entry.get(5).filter(|&&at| at > 0).and_then(|&at| name.get(usize::from(at)..)).map(text).unwrap_or_default();
        let family = FontKind::family_of(entry.get(1).copied().unwrap_or(0));
        fonts.push(Font { name: crate::fontkind::plain_name(&text(name)), charset, family, other });
        at = next;
    }
    fonts
}

/// One FKP run as stored: its FC range, the paragraph style (PAPX runs) and its Word 6 grpprl.
struct Run<'w> {
    lo: u32,
    hi: u32,
    istd: u16,
    grpprl: &'w [u8],
}

/// The page numbers of a bin table with `n` entries ((n+1) u32 FCs, then n u16 page numbers),
/// each once, however many entries name it: a page's runs carry their own FCs, so reading it
/// again would only repeat them. The entries read are capped as for Word 97.
fn distinct_pages(plc: &[u8], n: usize) -> Vec<usize> {
    let mut pns: Vec<usize> = (0..n.min(MAX_BINS))
        .filter_map(|i| plc.get(4 * (n + 1) + 2 * i..4 * (n + 1) + 2 * i + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]]))))
        .collect();
    pns.sort_unstable();
    pns.dedup();
    pns
}

/// The pages of character (or paragraph, `papx`) formatting the FIB counts, when they are more than
/// the `listed` ones of the bin table.
fn unlisted_pages(word: &[u8], listed: usize, papx: bool) -> std::ops::Range<usize> {
    let at = |i: usize| word.get(OFF_PAGES + 2 * i..OFF_PAGES + 2 * i + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let (first, count) = (at(usize::from(papx)), at(2 + usize::from(papx)));
    if first == 0 || count <= listed { 0..0 } else { first..first + count }
}

/// Every run of the FKP pages a bin table at `word[fc..fc+lcb]` lists, or the FIB counts where it
/// lists fewer, each page read once and at most [`MAX_RUNS`] runs in all. Unreadable pages are
/// skipped.
fn fkp_runs(word: &[u8], (fc, lcb): (u32, u32), papx: bool) -> Vec<Run<'_>> {
    let Some(plc) = (fc as usize).checked_add(lcb as usize).and_then(|end| word.get(fc as usize..end)) else { return Vec::new() };
    let Some(n) = plc.len().checked_sub(4).filter(|r| r % 6 == 0).map(|r| r / 6) else { return Vec::new() };
    let entry = if papx { PAPX_BX } else { 1 };
    let mut runs = Vec::new();
    let mut pages = distinct_pages(plc, n);
    pages.extend(unlisted_pages(word, n, papx));
    pages.sort_unstable();
    pages.dedup();
    for pn in pages {
        if runs.len() >= MAX_RUNS {
            break;
        }
        let Some(page) = pn.checked_mul(PAGE).and_then(|at| word.get(at..at.checked_add(PAGE)?)) else { continue };
        let crun = usize::from(page.get(PAGE - 1).copied().unwrap_or(0));
        // The FCs and the entries must fit before the count byte.
        if 4 * (crun + 1) + entry * crun >= PAGE {
            continue;
        }
        let fc_at = |k: usize| page.get(4 * k..4 * k + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        for k in 0..crun {
            let (Some(lo), Some(hi)) = (fc_at(k), fc_at(k + 1)) else { break };
            let off = usize::from(page.get(4 * (crun + 1) + entry * k).copied().unwrap_or(0)) * 2;
            let (istd, grpprl) = match (off, papx) {
                (0, _) => (0, &[][..]),
                // A CHPX: a byte count, then the grpprl.
                (_, false) => (0, page.get(off).and_then(|&cb| page.get(off + 1..off + 1 + usize::from(cb))).unwrap_or_default()),
                // A PAPX: a count of 2-byte words, then the style index and the grpprl.
                (_, true) => {
                    let body = page.get(off).and_then(|&cw| page.get(off + 1..off + 1 + 2 * usize::from(cw))).unwrap_or_default();
                    let istd = body.get(0..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
                    (istd, body.get(2..).unwrap_or_default())
                }
            };
            runs.push(Run { lo, hi, istd, grpprl });
        }
    }
    runs
}

/// The code page of text in paragraph style `istd` whose run names `run_font` and `run_lid`: the
/// run's font, else the style's (nearest in its base chain), when that font's charset has a code
/// page; else the run's language, else the style's; else Windows-1252.
fn text_code_page(fonts: &[Font], facts: &[StyleFacts], istd: u16, run_font: Option<u16>, run_lid: Option<u16>) -> u16 {
    let (style_font, style_lid) = StyleFacts::resolve(facts, istd);
    run_font.or(style_font).and_then(|f| font_code_page(fonts, f)).or_else(|| run_lid.or(style_lid).map(lid_code_page)).unwrap_or(1252)
}

/// The language a grpprl names, if any.
fn last_lid(grpprl: &[u8], far_east: bool) -> Option<u16> {
    sprm::last_u16(grpprl, far_east, &[SPRM_LID])
}

/// The font a CHPX or Prc grpprl names for its Western text, if any (one after a sprm that runs
/// past the end is not read).
fn last_font(grpprl: &[u8], far_east: bool) -> Option<u16> {
    let ops = if far_east { &[SPRM_FONT, SPRM_FONT_WESTERN][..] } else { &[SPRM_FONT] };
    sprm::last_u16(grpprl, far_east, ops)
}

/// The code page of the charset a run names itself, whatever its font's.
fn own_charset(grpprl: &[u8], far_east: bool) -> Option<u16> {
    let (_, v) = sprm::iter(grpprl, far_east).filter(|(op, _)| *op == SPRM_CHARSET).last()?;
    v.get(1).filter(|_| v.first() != Some(&0)).and_then(|&charset| charset_code_page(i32::from(charset)))
}

/// Adds a stretch of text in `code_page`, joined to the last one where they meet.
fn add_stretch(out: &mut Vec<CodePageRun>, lo: u32, hi: u32, code_page: u16) {
    match out.last_mut() {
        Some(last) if last.hi == lo && last.code_page == code_page => last.hi = hi,
        _ => out.push(CodePageRun { lo, hi, code_page }),
    }
}

/// The byte ranges whose East Asian text is not in `default`: the runs whose East Asian font, or
/// whose one font, has another such code page. Sorted by start and not overlapping.
fn east_asian_runs(chp: &[Run], fonts: &[Font], default: u16) -> Vec<CodePageRun> {
    let mut runs: Vec<(u32, u32, u16)> = chp
        .iter()
        .filter(|r| r.lo < r.hi)
        .filter_map(|r| {
            let named = |op: u8| sprm::last_u16(r.grpprl, true, &[op]).and_then(|f| fonts.get(usize::from(f))?.east_asian_code_page());
            let code_page = named(SPRM_FONT_EAST_ASIAN).or_else(|| named(SPRM_FONT))?;
            (code_page != default).then_some((r.lo, r.hi, code_page))
        })
        .collect();
    runs.sort_unstable();
    let mut out: Vec<CodePageRun> = Vec::new();
    for (lo, hi, code_page) in runs {
        if out.last().is_none_or(|last| lo >= last.hi) {
            add_stretch(&mut out, lo, hi, code_page);
        }
    }
    out
}

/// The byte ranges whose code page is not the document default `default`, cut at every character and
/// paragraph run boundary, each stretch in [`text_code_page`]'s. Sorted by start and not overlapping.
fn code_page_runs(chp: &[Run], pap: &[Run], facts: &[StyleFacts], fonts: &[Font], far_east: bool, default: u16) -> Vec<CodePageRun> {
    let sorted = |runs: &[Run]| -> Vec<(u32, u32, usize)> {
        let mut v: Vec<(u32, u32, usize)> = runs.iter().enumerate().filter(|(_, r)| r.lo < r.hi).map(|(i, r)| (r.lo, r.hi, i)).collect();
        v.sort_unstable();
        v
    };
    let (chp_sorted, pap_sorted) = (sorted(chp), sorted(pap));
    let covering = |v: &[(u32, u32, usize)], fc: u32| -> Option<usize> {
        let k = v.partition_point(|&(lo, _, _)| lo <= fc).checked_sub(1)?;
        v.get(k).filter(|&&(_, hi, _)| fc < hi).map(|&(_, _, i)| i)
    };
    let mut cuts: Vec<u32> = chp_sorted.iter().chain(pap_sorted.iter()).flat_map(|&(lo, hi, _)| [lo, hi]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<CodePageRun> = Vec::new();
    for w in cuts.windows(2) {
        let (&lo, &hi) = (w.first().unwrap_or(&0), w.get(1).unwrap_or(&0));
        let run = covering(&chp_sorted, lo).and_then(|i| chp.get(i));
        let para = covering(&pap_sorted, lo).and_then(|i| pap.get(i));
        if run.is_none() && para.is_none() {
            continue;
        }
        let run_font = run.and_then(|r| last_font(r.grpprl, far_east));
        let run_lid = run.and_then(|r| last_lid(r.grpprl, far_east));
        let code_page = run
            .and_then(|r| own_charset(r.grpprl, far_east))
            .unwrap_or_else(|| text_code_page(fonts, facts, para.map_or(0, |p| p.istd), run_font, run_lid));
        if code_page != default {
            add_stretch(&mut out, lo, hi, code_page);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_named_by_many_bin_entries_is_read_once() {
        // A hostile bin table: a million entries all naming page 7, and one naming page 3.
        let n = 1_000_001usize;
        let mut plc = vec![0u8; 4 * (n + 1)];
        for i in 0..n {
            plc.extend_from_slice(&(if i == 5 { 3u16 } else { 7u16 }).to_le_bytes());
        }
        assert_eq!(super::distinct_pages(&plc, n), [3, 7]);
    }

    #[test]
    fn text_of_an_unknown_character_set_is_windows_text() {
        let text = |chse: u16| -> String {
            let mut word = vec![0u8; 1024];
            let mut put = |at: usize, bytes: &[u8]| word[at..at + bytes.len()].copy_from_slice(bytes);
            put(0, &super::W_IDENT.to_le_bytes());
            put(super::OFF_CHSE, &chse.to_le_bytes());
            put(super::OFF_FC_MIN, &768u32.to_le_bytes());
            put(super::OFF_FC_MAC, &773u32.to_le_bytes());
            put(super::OFF_CCP, &5u32.to_le_bytes());
            put(768, b"Caf\xE9\r");
            let content = super::content(&word).unwrap();
            (0..4).map(|cp| content.pieces.char_at(&word, cp).unwrap().0).collect()
        };
        assert_eq!([0, 14310, 0x0100].map(text), ["Café", "Café", "CafÈ"]);
    }

    #[test]
    fn a_font_table_says_what_kind_each_font_is_and_its_other_name() {
        let entry = |ffid: u8, name: &[u8], other: u8| {
            let mut v = vec![5 + name.len() as u8, ffid, 0x90, 1, 0, other];
            v.extend_from_slice(name);
            v
        };
        let fonts = [entry(0x16, b"Garamond\0", 0), entry(0x35, b"Letter Gothic\0Courier New\0", 14)].concat();
        let table = [&(fonts.len() as u16 + 2).to_le_bytes()[..], &fonts].concat();
        let read = super::font_table(&table, 0, table.len() as u32);
        let kinds: Vec<_> = read.iter().map(|f| (f.name.as_str(), f.family, f.other.as_str())).collect();
        assert_eq!(kinds, [("Garamond", 1, ""), ("Letter Gothic", 3, "Courier New")]);
    }

    #[test]
    fn pages_the_header_counts_are_read_when_the_bin_table_lists_fewer() {
        // Pages 2, 3 and 4 each hold one run; the bin table, on page 1, lists page 2 alone.
        let mut word = vec![0u8; 5 * super::PAGE];
        for (i, v) in [2u16, 0, 3, 0].into_iter().enumerate() {
            word[super::OFF_PAGES + 2 * i..super::OFF_PAGES + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
        }
        word[super::PAGE + 8..super::PAGE + 10].copy_from_slice(&2u16.to_le_bytes());
        for k in 0..3usize {
            let page = (2 + k) * super::PAGE;
            word[page..page + 4].copy_from_slice(&(1000 + 100 * k as u32).to_le_bytes());
            word[page + 4..page + 8].copy_from_slice(&(1100 + 100 * k as u32).to_le_bytes());
            word[page + super::PAGE - 1] = 1;
        }
        let starts = |word: &[u8]| super::fkp_runs(word, (super::PAGE as u32, 10), false).iter().map(|r| r.lo).collect::<Vec<_>>();
        assert_eq!(starts(&word), [1000, 1100, 1200]);
        // A header that counts no more than the table lists changes nothing.
        word[super::OFF_PAGES + 4] = 1;
        assert_eq!(starts(&word), [1000]);
    }

    #[test]
    fn bin_entries_past_the_cap_are_not_read() {
        let n = super::MAX_BINS + 1;
        let mut plc = vec![0u8; 4 * (n + 1)];
        for i in 0..n {
            plc.extend_from_slice(&(if i == n - 1 { 9u16 } else { 7u16 }).to_le_bytes());
        }
        assert_eq!(super::distinct_pages(&plc, n), [7]);
    }
}
