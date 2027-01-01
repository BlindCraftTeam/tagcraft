//! The piece table ([MS-DOC] `Clx`/`Pcdt`/`PlcPcd`): where every character position lives in
//! the WordDocument stream, and how it is encoded.
//!
//! Word 6.0/95 files ([`crate::word6`]) keep the same `Clx` shape, but every piece's text is at a
//! plain byte offset: 8-bit text in the code page of its piece's or run's font (or the document's),
//! or two bytes to a character in a file with the FIB's fExtChar flag ([`Word6Store`]).

use craft_codepage::{code_page_byte, cp1252, is_byte_code_page};

use crate::DocbinError;

/// Most pieces any real file has; more means a corrupt `PlcPcd`.
const MAX_PIECES: usize = 1_000_000;

/// How a piece's characters are stored.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Text {
    /// UTF-16LE at `fc`.
    Utf16,
    /// Windows-1252, one byte per character at `fc / 2` (Word 97 FcCompressed).
    Compressed,
    /// One byte per character at `fc` itself, in the code page [`PieceTable::code_page_at`] gives
    /// that byte (Word 6.0/95).
    Bytes,
    /// Two bytes per character at `fc`, not Unicode ([`Word6Store::Pairs`]).
    Pairs,
}

/// TagCraft: how a Word 6.0/95 file stores its characters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Word6Store {
    /// One byte each.
    Bytes,
    /// UTF-16.
    Utf16,
    /// Two bytes each: in the East Asian versions, a character of an East Asian code page with its
    /// lead byte in the high one, or a single byte in the low one.
    Pairs,
}

impl Word6Store {
    fn text(self) -> Text {
        match self {
            Word6Store::Bytes => Text::Bytes,
            Word6Store::Utf16 => Text::Utf16,
            Word6Store::Pairs => Text::Pairs,
        }
    }
}

/// One piece: its text at `fc` (for Word 97, the 30-bit offset of FcCompressed).
#[derive(Clone, Copy, Debug)]
struct Pcd {
    fc: u32,
    text: Text,
    /// `Prm`: either a single sprm (Prm0) or an index into the Clx's Prc grpprls (Prm1). In a Word
    /// 6.0/95 table it is always an index, to a translated grpprl ([`PieceTable::parse_word6`]).
    prm: u16,
    /// For a Word 6.0/95 [`Text::Bytes`] piece whose Prm names a font: that font's code page,
    /// which outranks the runs' ([`PieceTable::code_page_at`]).
    code_page: Option<u16>,
}

impl Pcd {
    /// The byte offset of the character `step / 2` characters into the piece. `step` is twice
    /// the CP offset, so one formula serves all the encodings.
    fn fc_at(&self, step: u32) -> Option<u32> {
        match self.text {
            Text::Utf16 | Text::Pairs => self.fc.checked_add(step),
            Text::Compressed => self.fc.checked_add(step)?.checked_div(2),
            Text::Bytes => self.fc.checked_add(step / 2),
        }
    }
}

/// The code page of the 8-bit text in the byte range `[lo, hi)` of the WordDocument stream.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CodePageRun {
    pub(crate) lo: u32,
    pub(crate) hi: u32,
    pub(crate) code_page: u16,
}

/// How a Word 6.0/95 file's text is stored and decoded ([`crate::word6`]).
pub(crate) struct Word6Text {
    pub(crate) store: Word6Store,
    /// The code page of 8-bit text that no piece or run gives one for.
    pub(crate) default_code_page: u16,
    /// The code page of each byte range, from its run's font (sorted by `lo`, not overlapping).
    pub(crate) code_pages: Vec<CodePageRun>,
    /// TagCraft: for [`Word6Store::Pairs`], the same of the pairs' East Asian code page.
    pub(crate) east_asian: u16,
    pub(crate) east_asian_pages: Vec<CodePageRun>,
}

/// The parsed piece table plus the grpprls of the Prcs that Prm1 references.
pub(crate) struct PieceTable {
    /// n+1 character-position starts.
    cps: Vec<u32>,
    pieces: Vec<Pcd>,
    prc_grpprls: Vec<Vec<u8>>,
    /// For [`Text::Bytes`] pieces: the code page of each byte range, sorted by `lo`, not
    /// overlapping. Bytes outside every range are in `default_code_page`.
    code_pages: Vec<CodePageRun>,
    default_code_page: u16,
    /// TagCraft: the same for the East Asian characters of [`Text::Pairs`] pieces.
    east_asian_pages: Vec<CodePageRun>,
    east_asian: u16,
}

impl PieceTable {
    /// Parse the `Clx` at `table[fc .. fc+lcb]`.
    pub(crate) fn parse(table: &[u8], fc: u32, lcb: u32) -> Result<PieceTable, DocbinError> {
        Self::parse_clx(table, fc, lcb, None)
    }

    /// Parse a Word 6.0/95 `Clx` at `word[fc .. fc+lcb]`: the Word 97 shape, but every piece's text
    /// is at its plain byte offset. `piece_code_page` gives the code page a Prc's raw grpprl imposes
    /// on its piece, if any; then each Prc grpprl is replaced by `translate`'s Word 97 sprms, which
    /// the walk applies to the piece.
    ///
    /// TagCraft: a Prm0 holds an opcode of these versions and its operand: it becomes a Prc too, one
    /// for each different Prm.
    pub(crate) fn parse_word6(
        word: &[u8],
        fc: u32,
        lcb: u32,
        text: Word6Text,
        piece_code_page: impl Fn(&[u8]) -> Option<u16>,
        translate: impl Fn(&[u8]) -> Vec<u8>,
    ) -> Result<PieceTable, DocbinError> {
        let mut t = Self::parse_clx(word, fc, lcb, Some(text.store))?;
        let mut single: std::collections::HashMap<u16, u16> = std::collections::HashMap::new();
        for p in &mut t.pieces {
            if p.prm != 0 && p.prm & 1 == 0 {
                // An index has 15 bits: past them the piece keeps its runs' formatting alone.
                p.prm = *single.entry(p.prm).or_insert_with(|| match u16::try_from(t.prc_grpprls.len()) {
                    Ok(i) if i < 0x8000 => {
                        t.prc_grpprls.push(vec![((p.prm >> 1) & 0x7F) as u8, (p.prm >> 8) as u8]);
                        i << 1 | 1
                    }
                    _ => 0,
                });
            }
            if text.store == Word6Store::Bytes && p.prm & 1 != 0 {
                p.code_page = t.prc_grpprls.get(usize::from(p.prm >> 1)).and_then(|g| piece_code_page(g));
            }
        }
        t.prc_grpprls = t.prc_grpprls.iter().map(|g| translate(g)).collect();
        t.code_pages = text.code_pages;
        t.default_code_page = text.default_code_page;
        t.east_asian_pages = text.east_asian_pages;
        t.east_asian = text.east_asian;
        Ok(t)
    }

    /// One Word 6.0/95 piece: `ccp` characters from byte `fc` on. This covers a file that was not
    /// fast-saved, which has no `Clx`.
    pub(crate) fn contiguous_word6(fc: u32, ccp: u32, text: Word6Text) -> PieceTable {
        PieceTable {
            cps: vec![0, ccp],
            pieces: vec![Pcd { fc, text: text.store.text(), prm: 0, code_page: None }],
            prc_grpprls: Vec::new(),
            code_pages: text.code_pages,
            default_code_page: text.default_code_page,
            east_asian_pages: text.east_asian_pages,
            east_asian: text.east_asian,
        }
    }

    /// `word6`: `None` for Word 97 and later, how the text is stored for a Word 6.0/95 file (whose raw Prms
    /// and Prcs are kept for [`PieceTable::parse_word6`]).
    fn parse_clx(table: &[u8], fc: u32, lcb: u32, word6: Option<Word6Store>) -> Result<PieceTable, DocbinError> {
        let fc = fc as usize;
        let lcb = lcb as usize;
        if lcb == 0 {
            return Err(DocbinError::Malformed("empty Clx".into()));
        }
        let end = fc.checked_add(lcb).ok_or_else(|| DocbinError::Malformed("Clx offset overflow".into()))?;
        let clx = table.get(fc..end).ok_or_else(|| DocbinError::Malformed(format!("Clx at {fc}+{lcb} is outside the Table stream")))?;
        // A Clx is an array of Prc (clxt 0x01, each holding a grpprl that Prm1 values can
        // reference) followed by the Pcdt (clxt 0x02) that holds the piece table.
        let mut prc_grpprls = Vec::new();
        let mut i = 0usize;
        let plc = loop {
            let Some(&clxt) = clx.get(i) else {
                return Err(DocbinError::Malformed("Clx ends before the Pcdt".into()));
            };
            match clxt {
                0x01 => {
                    let cb = clx
                        .get(i + 1..i + 3)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
                        .ok_or_else(|| DocbinError::Malformed("truncated Prc".into()))?;
                    let stop = i.checked_add(3).and_then(|v| v.checked_add(cb)).ok_or_else(|| DocbinError::Malformed("Prc size overflow".into()))?;
                    if let Some(g) = clx.get(i + 3..stop)
                        && prc_grpprls.len() < MAX_PIECES
                    {
                        prc_grpprls.push(g.to_vec());
                    }
                    i = stop;
                }
                0x02 => {
                    let lcb_plc = clx
                        .get(i + 1..i + 5)
                        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
                        .ok_or_else(|| DocbinError::Malformed("truncated Pcdt".into()))?;
                    let start = i.checked_add(5).ok_or_else(|| DocbinError::Malformed("Pcdt offset overflow".into()))?;
                    let stop = start.checked_add(lcb_plc).ok_or_else(|| DocbinError::Malformed("Pcdt size overflow".into()))?;
                    break clx.get(start..stop).ok_or_else(|| DocbinError::Malformed("PlcPcd is outside the Clx".into()))?;
                }
                other => return Err(DocbinError::Malformed(format!("unexpected Clx item 0x{other:02X}"))),
            }
        };
        // PlcPcd: aCp[n+1] u32s followed by aPcd[n] Pcds (8 bytes each).
        if plc.len() < 4 || (plc.len() - 4) % 12 != 0 {
            return Err(DocbinError::Malformed(format!("PlcPcd is {} bytes", plc.len())));
        }
        let n = (plc.len() - 4) / 12;
        if n > MAX_PIECES {
            return Err(DocbinError::Limit(format!("piece table has {n} pieces")));
        }
        let mut cps = Vec::with_capacity(n + 1);
        for j in 0..=n {
            let at = j * 4;
            let Some(b) = plc.get(at..at + 4) else {
                return Err(DocbinError::Malformed("truncated aCp".into()));
            };
            // Keep the CPs non-decreasing so binary search over them is sound: an inverted
            // piece in a corrupt file becomes an empty one.
            let c = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            cps.push(c.max(cps.last().copied().unwrap_or(0)));
        }
        let mut pieces = Vec::with_capacity(n);
        for j in 0..n {
            let at = (n + 1) * 4 + j * 8 + 2;
            let Some(fc_raw) = plc.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) else {
                return Err(DocbinError::Malformed("truncated aPcd".into()));
            };
            let prm = plc.get(at + 4..at + 6).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0);
            pieces.push(match word6 {
                // A plain byte offset, with no compression bit. The raw Prm is kept for `parse_word6`.
                Some(store) => Pcd { fc: fc_raw, text: store.text(), prm, code_page: None },
                None => {
                    let text = if fc_raw & 0x4000_0000 != 0 { Text::Compressed } else { Text::Utf16 };
                    Pcd { fc: fc_raw & 0x3FFF_FFFF, text, prm, code_page: None }
                }
            });
        }
        Ok(PieceTable { cps, pieces, prc_grpprls, code_pages: Vec::new(), default_code_page: 1252, east_asian_pages: Vec::new(), east_asian: 0 })
    }

    /// The code page of the 8-bit text byte at `fc` (in [`Text::Bytes`] pieces).
    fn code_page_at(&self, fc: u32) -> u16 {
        page_at(&self.code_pages, fc).unwrap_or(self.default_code_page)
    }

    /// The Prls this piece's `Prm` adds. Bit 0 (`fComplex`) discriminates: a Prm0
    /// ([MS-DOC] §2.9.215) holds a 7-bit `isprm` in bits 1-7 and its one-byte operand in
    /// bits 8-15; a Prm1 (§2.9.216) holds a zero-based index into the Clx's Prcs in bits
    /// 1-15.
    pub(crate) fn piece_prm(&self, cp: u32) -> PrmRef<'_> {
        let Some(p) = self.piece_of(cp) else { return PrmRef::None };
        if p.prm & 1 == 0 {
            let isprm = ((p.prm >> 1) & 0x7F) as u8;
            if isprm == 0 {
                return PrmRef::None;
            }
            PrmRef::Sprm0 { isprm, val: (p.prm >> 8) as u8 }
        } else {
            let index = p.prm >> 1;
            PrmRef::Grpprl { index, grpprl: self.prc_grpprls.get(usize::from(index)).map(Vec::as_slice) }
        }
    }

    /// How many piece boundaries lie at or below `cp`, by binary search over the CPs.
    fn bounds_at_or_below(&self, cp: u32) -> usize {
        self.cps.partition_point(|&c| {
            #[cfg(test)]
            PROBED.with(|n| n.set(n.get() + 1));
            c <= cp
        })
    }

    fn piece_of(&self, cp: u32) -> Option<&Pcd> {
        let i = self.bounds_at_or_below(cp).checked_sub(1)?;
        if i >= self.pieces.len() {
            return None;
        }
        self.pieces.get(i)
    }

    /// The FC of a character position in the space the FKP bin tables use: true byte
    /// offsets into the WordDocument stream. A compressed piece stores its base `fc`
    /// doubled (`byte = fc/2`), so the doubling unwinds here; an uncompressed piece's `fc`
    /// already is its byte offset and each character covers two bytes.
    pub(crate) fn fc_of_cp(&self, cp: u32) -> Option<u32> {
        let p = self.piece_of(cp)?;
        let i = self.bounds_at_or_below(cp).checked_sub(1)?;
        let cp0 = *self.cps.get(i)?;
        p.fc_at(cp.checked_sub(cp0)?.checked_mul(2)?)
    }

    /// The piece holding `cp`, with the CP range it covers: for every CP in that range the
    /// answers of [`PieceTable::fc_of_cp`] and the piece's Prm come from this span alone,
    /// so a sequential walk searches the piece table once per piece.
    pub(crate) fn span(&self, cp: u32) -> Option<PieceSpan<'_>> {
        let i = self.bounds_at_or_below(cp).checked_sub(1)?;
        let pcd = self.pieces.get(i)?;
        let cp_lo = *self.cps.get(i)?;
        let cp_hi = *self.cps.get(i + 1)?;
        Some(PieceSpan { cp_lo, cp_hi, pcd })
    }

    /// The CP just past the last piece: no text exists at or beyond it.
    pub(crate) fn cp_end(&self) -> u32 {
        self.cps.last().copied().unwrap_or(0)
    }

    /// The character stored at `cp` (control characters included) and how many CPs it
    /// covers (2 for a surrogate pair), found by binary search over the pieces.
    /// `Err(next)` when there is no readable character at `cp` (a gap between pieces, an
    /// inverted piece, or piece bytes past the end of the stream): `next` is the CP to
    /// resume at, always greater than `cp` (`u32::MAX` past the last piece), so callers
    /// skip an unreadable range in one step instead of one CP at a time.
    pub(crate) fn char_at(&self, word: &[u8], cp: u32) -> Result<(char, u32), u32> {
        let i = self.bounds_at_or_below(cp);
        // The next piece boundary above `cp`, or the end of the CP space.
        let next = self.cps.get(i).copied().filter(|&n| n > cp).unwrap_or(u32::MAX);
        let Some(i) = i.checked_sub(1) else { return Err(next) };
        let (Some(p), Some(&cp0)) = (self.pieces.get(i), self.cps.get(i)) else { return Err(u32::MAX) };
        let Some(off) = cp.checked_sub(cp0) else { return Err(next) };
        let off = off as usize;
        match p.text {
            Text::Compressed => {
                // 8-bit, Windows-1252, one byte per character, stored at fc/2.
                let at = ((p.fc / 2) as usize).checked_add(off);
                return match at.and_then(|a| word.get(a)) {
                    Some(&b) => Ok((cp1252(b), 1)),
                    None => Err(next),
                };
            }
            Text::Bytes => {
                // 8-bit, one byte per character at fc, in its run's code page.
                let at = (p.fc as usize).checked_add(off);
                let Some((a, b)) = at.and_then(|a| Some((u32::try_from(a).ok()?, *word.get(a)?))) else { return Err(next) };
                let code_page = |a: u32| p.code_page.unwrap_or_else(|| self.code_page_at(a));
                // TagCraft: in an East Asian code page a character is one byte or a lead and a
                // trail byte, each byte a CP of its own. The pair is one character over two CPs
                // when both bytes lie in this piece and in the same code page.
                if !b.is_ascii()
                    && let Some(encoding) = multibyte(code_page(a))
                {
                    let trail = a.checked_add(1).filter(|&t| cp.saturating_add(1) < next && code_page(t) == code_page(a)).and_then(|t| word.get(t as usize));
                    if let Some(c) = trail.and_then(|&t| one_char(encoding, &[b, t])) {
                        return Ok((c, 2));
                    }
                    return Ok((one_char(encoding, &[b]).unwrap_or('\u{FFFD}'), 1));
                }
                return Ok((byte_char(code_page(a), b), 1));
            }
            Text::Pairs => {
                // TagCraft: a unit whose high byte is a lead byte is one East Asian character; any
                // other is the single byte in its low one.
                let at = (p.fc as usize).checked_add(off.saturating_mul(2));
                let Some((a, [lo, hi])) = at.and_then(|a| Some((u32::try_from(a).ok()?, word.get(a..a.checked_add(2)?)?))).map(|(a, b)| (a, [b[0], b[1]])) else {
                    return Err(next);
                };
                if hi >= 0x81 {
                    let encoding = multibyte(page_at(&self.east_asian_pages, a).unwrap_or(self.east_asian));
                    return Ok((encoding.and_then(|e| one_char(e, &[hi, lo])).unwrap_or('\u{FFFD}'), 1));
                }
                let code_page = self.code_page_at(a);
                // One the East Asian page doesn't have by itself is a Western one, as a curly quotation mark.
                let east_asian = multibyte(code_page).filter(|_| !lo.is_ascii());
                return Ok((east_asian.map_or_else(|| byte_char(code_page, lo), |e| one_char(e, &[lo]).unwrap_or_else(|| western(lo))), 1));
            }
            Text::Utf16 => {}
        }
        // UTF-16LE, one 16-bit unit per character, stored at fc.
        let unit = |k: usize| -> Option<u16> {
            let at = (p.fc as usize).checked_add(k.checked_mul(2)?)?;
            word.get(at..at.checked_add(2)?).map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let Some(u) = unit(off) else { return Err(next) };
        if (0xD800..0xDC00).contains(&u)
            && cp.saturating_add(1) < next
            && let Some(lo) = unit(off.saturating_add(1)).filter(|lo| (0xDC00..0xE000).contains(lo))
            && let Some(Ok(c)) = char::decode_utf16([u, lo]).next()
        {
            return Ok((c, 2));
        }
        Ok((char::from_u32(u as u32).unwrap_or('\u{FFFD}'), 1))
    }
}

#[cfg(test)]
thread_local! {
    /// How many piece boundaries searches of the piece table have compared on this thread, for
    /// tests that bound the reader's work.
    pub(crate) static PROBED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One piece and the CPs `[cp_lo, cp_hi)` it covers ([`PieceTable::span`]).
#[derive(Clone, Copy)]
pub(crate) struct PieceSpan<'a> {
    cp_lo: u32,
    cp_hi: u32,
    pcd: &'a Pcd,
}

impl PieceSpan<'_> {
    pub(crate) fn contains(&self, cp: u32) -> bool {
        self.cp_lo <= cp && cp < self.cp_hi
    }

    /// [`PieceTable::fc_of_cp`] for a CP inside the span.
    pub(crate) fn fc_at(&self, cp: u32) -> Option<u32> {
        self.pcd.fc_at(cp.checked_sub(self.cp_lo)?.checked_mul(2)?)
    }

    /// The raw Prm of the piece: two CPs with the same value get the same [`PrmRef`].
    pub(crate) fn prm(&self) -> u16 {
        self.pcd.prm
    }
}

/// What a piece's `Prm` refers to.
#[derive(Clone, Copy)]
pub(crate) enum PrmRef<'a> {
    None,
    /// Prm0: a short sprm index into the isprm table, with a 1-byte operand.
    Sprm0 {
        isprm: u8,
        val: u8,
    },
    /// Prm1: the Prc at `index` and its grpprl (absent if out of range).
    Grpprl {
        index: u16,
        grpprl: Option<&'a [u8]>,
    },
}

/// The code page of the range of `runs` (sorted, not overlapping) that holds byte `fc`.
fn page_at(runs: &[CodePageRun], fc: u32) -> Option<u16> {
    let i = runs.partition_point(|r| r.lo <= fc).checked_sub(1)?;
    runs.get(i).filter(|r| fc < r.hi).map(|r| r.code_page)
}

/// Windows' code page number for symbol fonts (CP_SYMBOL).
pub(crate) const SYMBOL_CODE_PAGE: u16 = 42;

/// TagCraft: the decoder of an East Asian code page (932, 936, 949, 950), `None` for any other.
pub(crate) fn multibyte(code_page: u16) -> Option<&'static encoding_rs::Encoding> {
    encoding_rs::Encoding::for_label(craft_codepage::multibyte_encoding_name(code_page)?.as_bytes())
}

/// TagCraft: the one character `bytes` are in `encoding`, if they are exactly one.
fn one_char(encoding: &'static encoding_rs::Encoding, bytes: &[u8]) -> Option<char> {
    let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

/// TagCraft: a single byte an East Asian code page has no character for: one of the last three as the
/// Macintosh's pages have them, any other as Windows has it in Western text.
fn western(b: u8) -> char {
    match b {
        0xFD => '©',
        0xFE => '™',
        0xFF => '…',
        _ => cp1252(b),
    }
}

/// TagCraft: 8-bit text in `code_page`, as a font's name is stored: decoded as a run in an East
/// Asian code page, a byte at a time in any other.
pub(crate) fn bytes_text(code_page: u16, bytes: &[u8]) -> String {
    match multibyte(code_page) {
        Some(encoding) => encoding.decode_without_bom_handling(bytes).0.into_owned(),
        None => bytes.iter().map(|&b| if is_byte_code_page(code_page) { code_page_byte(code_page, b) } else { char::from(b) }).collect(),
    }
}

/// One byte of 8-bit text in `code_page`. A byte above ASCII in an East Asian code page is read
/// in [`PieceTable::char_at`], with its trail byte; one that reaches here reads as U+FFFD rather
/// than as an unrelated Windows-1252 letter.
fn byte_char(code_page: u16, b: u8) -> char {
    if code_page == SYMBOL_CODE_PAGE {
        // Each character from the space up to its private-use code point, as Word reads a document
        // marked as Symbol; control characters (paragraph marks, fields) stay themselves.
        if b < 0x20 { char::from(b) } else { char::from_u32(0xF000 + u32::from(b)).unwrap_or('\u{FFFD}') }
    } else if is_byte_code_page(code_page) {
        code_page_byte(code_page, b)
    } else if b.is_ascii() {
        char::from(b)
    } else {
        '\u{FFFD}'
    }
}

// TagCraft: East Asian text of Word 6.0/95 files.
#[cfg(test)]
mod east_asian_tests {
    use super::*;

    /// The characters of 8-bit text and the CPs each covers, read the way the walk reads them.
    fn read(bytes: &[u8], default_code_page: u16, code_pages: Vec<CodePageRun>) -> Vec<(char, u32)> {
        let len = u32::try_from(bytes.len()).unwrap();
        let table = PieceTable::contiguous_word6(0, len, Word6Text { store: Word6Store::Bytes, default_code_page, code_pages, east_asian: 0, east_asian_pages: Vec::new() });
        let mut out = Vec::new();
        let mut cp = 0;
        while cp < len {
            let (c, units) = table.char_at(bytes, cp).unwrap();
            out.push((c, units));
            cp += units;
        }
        out
    }

    #[test]
    fn a_lead_and_a_trail_byte_are_one_character_over_two_cps() {
        let (japanese, _, _) = encoding_rs::SHIFT_JIS.encode("日本Aｶ\r");
        assert_eq!(read(&japanese, 932, Vec::new()), [('日', 2), ('本', 2), ('A', 1), ('ｶ', 1), ('\r', 1)]);
        let (chinese, _, _) = encoding_rs::GBK.encode("中文a");
        assert_eq!(read(&chinese, 936, Vec::new()), [('中', 2), ('文', 2), ('a', 1)]);
        let (korean, _, _) = encoding_rs::EUC_KR.encode("한글a");
        assert_eq!(read(&korean, 949, Vec::new()), [('한', 2), ('글', 2), ('a', 1)]);
        let (traditional, _, _) = encoding_rs::BIG5.encode("繁體a");
        assert_eq!(read(&traditional, 950, Vec::new()), [('繁', 2), ('體', 2), ('a', 1)]);
    }

    #[test]
    fn a_pair_is_not_made_across_the_end_of_the_text_or_of_its_code_page() {
        // a lead byte with nothing after it
        assert_eq!(read(&[b'a', 0x93], 932, Vec::new()), [('a', 1), ('\u{FFFD}', 1)]);
        // 0x93 0xFA is 日 in Shift-JIS; here only the first byte is Japanese, the second Windows-1252
        let first_only = vec![CodePageRun { lo: 0, hi: 1, code_page: 932 }];
        assert_eq!(read(&[0x93, 0xFA], 1252, first_only), [('\u{FFFD}', 1), ('ú', 1)]);
        // the same bytes in a Japanese run after Windows-1252 text
        let second_run = vec![CodePageRun { lo: 1, hi: 3, code_page: 932 }];
        assert_eq!(read(&[0xE9, 0x93, 0xFA], 1252, second_run), [('é', 1), ('日', 2)]);
    }

    #[test]
    fn two_byte_text_of_an_east_asian_version_is_a_pair_or_a_single_byte() {
        // 日 and A in Japanese, then 中 in a run of its own code page
        let (japanese, chinese) = (encoding_rs::SHIFT_JIS.encode("日").0, encoding_rs::GBK.encode("中").0);
        let bytes = [japanese[1], japanese[0], b'A', 0, chinese[1], chinese[0], b'\r', 0];
        let text = Word6Text {
            store: Word6Store::Pairs,
            default_code_page: 1252,
            code_pages: Vec::new(),
            east_asian: 932,
            east_asian_pages: vec![CodePageRun { lo: 4, hi: 6, code_page: 936 }],
        };
        let table = PieceTable::contiguous_word6(0, 4, text);
        let read: Vec<char> = (0..4).map(|cp| table.char_at(&bytes, cp).unwrap().0).collect();
        assert_eq!(read, ['日', 'A', '中', '\r']);
        assert_eq!(table.fc_of_cp(2), Some(4));
        // a Western quotation mark and a Macintosh copyright sign in text of an East Asian font
        let text = Word6Text { store: Word6Store::Pairs, default_code_page: 936, code_pages: Vec::new(), east_asian: 936, east_asian_pages: Vec::new() };
        let table = PieceTable::contiguous_word6(0, 2, text);
        assert_eq!([0, 1].map(|cp| table.char_at(&[0x93, 0x10, 0xFD, 0x10], cp).unwrap().0), ['“', '©']);
    }

    #[test]
    fn a_font_name_is_read_in_its_code_page() {
        let (name, _, _) = encoding_rs::SHIFT_JIS.encode("ＭＳ 明朝");
        assert_eq!(bytes_text(932, &name), "ＭＳ 明朝");
        assert_eq!(bytes_text(1252, b"Arial"), "Arial");
    }
}
