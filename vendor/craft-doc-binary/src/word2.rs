//! TagCraft: Word for Windows 1.x and 2.x `.doc` files (`wIdent` 0xA59B and 0xA5DB), from before Word
//! kept its files in compound files. The file is one run of bytes laid out much as Word 6.0's
//! WordDocument stream, so it is rewritten as one and [`crate::word6`] reads it.
//!
//! No public specification describes these versions. What is here comes from the layout of real files
//! and from what LibreOffice's reader is known to do:
//!
//! - The FIB has Word 6.0's fields up to 0x58, then its pairs in the same order, but each with a 2-byte
//!   size (6 bytes in all); Word 1 has no printer settings, so two pairs fewer before the thirtieth.
//! - Paragraphs end with a carriage return and a line feed, which the walk through the text passes over.
//! - Character formatting is the start of the program's own structure, not sprms: bits, then the font,
//!   the size and so on, as far as anything differs from the style.
//! - A paragraph's formatting has the style in one byte, then 6 bytes of its measured height.
//! - Styles are three tables: the names, the characters' and the paragraphs' formatting, then for each
//!   style the one that follows it and the one it is based on. Built-in styles count down from 255.
//! - Word 1's settings hold the size and the margins of the pages, which its sections leave out.
//! - The sprms are Word 6.0's with other numbers ([`sprm`]).
//! - The font table leaves out the three fonts every such Word has.

use crate::DocbinError;
use crate::fib::pair;

const WORD_1: u16 = 0xA59B;
const WORD_2: u16 = 0xA5DB;
/// The new head's room, a whole page, which every place in the file moves on by.
const HEAD: usize = 512;
const PAGE: usize = 512;
const PAIRS: usize = 0x58;
const FC_MIN: usize = 0x18;
const LID: usize = 0x06;
const FLAGS: usize = 0x0A;
const ENCRYPTED: u16 = 0x0100;
/// Where a style is based on no other.
const NO_BASE: u8 = 222;
/// Page numbers have two bytes.
const MOST: usize = 0xFF00 * PAGE;

/// What the file says of itself.
#[derive(Default)]
pub(crate) struct Said {
    pub(crate) title: String,
    pub(crate) subject: String,
    pub(crate) keywords: String,
    pub(crate) comments: String,
    pub(crate) author: String,
}

/// Is this a file of Word for Windows 1.x or 2.x?
pub fn is_word2(bytes: &[u8]) -> bool {
    matches!(u16_at(bytes, 0), WORD_1 | WORD_2) && bytes.len() > 0x180 && matches!(u16_at(bytes, 2), 0x10..=0x3F)
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn part(b: &[u8], from: usize, len: usize) -> &[u8] {
    from.checked_add(len).and_then(|end| b.get(from..end)).unwrap_or_default()
}

struct Old<'a> {
    bytes: &'a [u8],
    first: bool,
}

impl<'a> Old<'a> {
    /// The table that pair `i` of Word 6.0's names.
    fn table(&self, i: usize) -> &'a [u8] {
        let i = match i {
            27 | 28 if self.first => return &[],
            29.. if self.first => i - 2,
            _ => i,
        };
        let at = PAIRS + 6 * i;
        part(self.bytes, u32_at(self.bytes, at) as usize, usize::from(u16_at(self.bytes, at + 4)))
    }

    /// The runs of the pages a bin table names: their ends and what is said of each.
    fn runs(&self, i: usize, paragraphs: bool) -> Vec<(u32, u32, &'a [u8])> {
        let bins = self.table(i);
        let n = bins.len().saturating_sub(4) / 6;
        let mut pages: Vec<usize> = (0..n).map(|k| usize::from(u16_at(bins, 4 * (n + 1) + 2 * k))).collect();
        // A table can name its first page alone; the others follow it, as many as the head says.
        let (first, count) = if self.first { (0, 0) } else { (318 + 2 * usize::from(paragraphs), 322 + 2 * usize::from(paragraphs)) };
        if first > 0 && usize::from(u16_at(self.bytes, count)) > n {
            pages.extend((0..usize::from(u16_at(self.bytes, count))).map(|k| usize::from(u16_at(self.bytes, first)) + k));
        }
        pages.sort_unstable();
        pages.dedup();
        let mut runs = Vec::new();
        for page in pages.into_iter().filter(|p| *p > 0).map(|p| part(self.bytes, p * PAGE, PAGE)).filter(|p| !p.is_empty()) {
            let count = usize::from(page[PAGE - 1]);
            if 5 * count + 4 >= PAGE {
                continue;
            }
            for k in 0..count {
                let at = 2 * usize::from(page[4 * (count + 1) + k]);
                let size = page.get(at).map_or(0, |c| usize::from(*c) * if paragraphs { 2 } else { 1 });
                runs.push((u32_at(page, 4 * k), u32_at(page, 4 * k + 4), if at == 0 { &[][..] } else { part(page, at + 1, size) }));
            }
        }
        runs.sort_by_key(|r| r.0);
        runs
    }

    /// Character formatting as Word 6.0's sprms.
    fn letters(&self, chp: &[u8]) -> Vec<u8> {
        let byte = |i: usize| chp.get(i).copied().unwrap_or(0);
        let mut out = Vec::new();
        let (a, b, set) = (byte(0), byte(1), if self.first { byte(1) >> 2 } else { byte(2) });
        // Bold, italic and so on turn round what the style says.
        for (bit, op) in [(0, 85), (1, 86), (3, 88), (5, 90), (6, 91), (7, 92)] {
            if a >> bit & 1 == 1 {
                out.extend([op, 0x81]);
            }
        }
        if self.first {
            if a & 4 != 0 {
                out.extend([87, 0x81]);
            }
        } else {
            if b & 4 != 0 {
                out.extend([87, 0x81]);
            }
            if a & 4 != 0 {
                out.extend([65, 1]);
            }
        }
        if a & 0x10 != 0 {
            out.extend([67, 1]);
        }
        if b & 1 != 0 {
            out.extend([66, 1]);
        }
        let colour = if self.first { (byte(7) & 0x0F, byte(7) >> 4 & 7) } else { (byte(9) & 0x1F, byte(9) >> 5) };
        let size = if self.first { u16::from(byte(4)) } else { u16_at(chp, 6) };
        let place = byte(if self.first { 5 } else { 10 }) as i8;
        if set & 1 != 0 {
            out.extend([98, colour.0]);
        }
        if set & 2 != 0 {
            out.push(93);
            out.extend((u16_at(chp, 2 + 2 * usize::from(!self.first))).to_le_bytes());
        }
        if set & 4 != 0 && size > 0 {
            out.push(99);
            out.extend(size.to_le_bytes());
        }
        if set & 8 != 0 {
            out.extend([94, colour.1]);
        }
        if set & 0x10 != 0 {
            out.push(101);
            out.extend(i16::from(place).to_le_bytes());
        }
        if set & 0x20 != 0 {
            // quarters of a point, in six bits with a sign
            let room = (byte(if self.first { 6 } else { 8 }) << 2) as i8 >> 2;
            out.push(96);
            out.extend((i16::from(room) * 5).to_le_bytes());
        }
        if !self.first && set & 0x40 != 0 {
            out.push(97);
            out.extend(u16_at(chp, 12).to_le_bytes());
        }
        // A sign of the program's own: a picture's says where it is.
        if b & 2 != 0 {
            let at = match chp.len() {
                0..=11 => None,
                12..=17 if self.first => Some(8),
                12..=17 => None,
                18..=23 => Some(14),
                _ => Some(20),
            };
            if let Some(fc) = at.map(|at| u32_at(chp, at)).filter(|fc| *fc > 0) {
                out.extend([68, 4]);
                out.extend(fc.saturating_add(HEAD as u32).to_le_bytes());
            }
            out.extend([117, 1]);
        }
        out
    }

    /// Paragraph formatting: the style's number, then its sprms as Word 6.0's.
    fn paragraph(papx: &[u8]) -> (u8, Vec<u8>) {
        let mut out = Vec::new();
        for (op, v) in sprm::iter(papx.get(7..).unwrap_or_default()) {
            sprm::put(&mut out, op, v);
        }
        (papx.first().copied().unwrap_or(0), out)
    }

    /// The style sheet as Word 6.0's.
    fn styles(&self) -> Vec<u8> {
        let table = self.table(pair::STSHF);
        let standard = u16_at(table, 0) as u8;
        let mut at = 2;
        let mut next = || {
            let size = usize::from(u16_at(table, at));
            let own = part(table, at + 2, size.saturating_sub(2));
            at += size.max(2);
            own
        };
        let (names, chpx, papx) = (strings(next(), 0), strings(next(), 0), strings(next(), 0));
        let pairs = table.get(at + 2..).unwrap_or_default();
        let count = usize::from(u16_at(table, at)).min(256).max(names.len().min(256));
        let mut slots: Vec<Vec<u8>> = vec![Vec::new(); 256 + 15];
        for i in 0..count {
            let stc = (i as u8).wrapping_sub(standard);
            let has = |t: &[Option<&[u8]>]| t.get(i).copied().flatten().is_some();
            let of = |t: &[Option<&'a [u8]>]| t.get(i).copied().flatten().unwrap_or_default();
            if stc != 0 && !has(&names) && !has(&chpx) && !has(&papx) {
                continue;
            }
            let (follows, base) = (pairs.get(2 * i).copied().unwrap_or(stc), pairs.get(2 * i + 1).copied().unwrap_or(0));
            let base = if stc == 0 || base == stc || base == NO_BASE { 0x0FFF } else { istd(base) };
            let mut std = Vec::new();
            for word in [sti(stc), 1 | base << 4, 2 | istd(follows) << 4, 0] {
                std.extend(word.to_le_bytes());
            }
            let name = of(&names);
            std.push(name.len() as u8);
            std.extend(name);
            std.push(0);
            let mut paragraph = istd(stc).to_le_bytes().to_vec();
            paragraph.extend(Self::paragraph(of(&papx)).1);
            let mut letters = self.letters(of(&chpx));
            if stc == 0 && self.first {
                letters.push(97);
                letters.extend(country(u16_at(self.bytes, LID)).to_le_bytes());
            }
            for upx in [paragraph, letters] {
                if std.len() % 2 == 1 {
                    std.push(0);
                }
                std.extend((upx.len() as u16).to_le_bytes());
                std.extend(upx);
            }
            if let Some(slot) = slots.get_mut(usize::from(istd(stc))) {
                *slot = std;
            }
        }
        while slots.last().is_some_and(Vec::is_empty) {
            slots.pop();
        }
        let mut out = Vec::new();
        for word in [14, slots.len() as u16, 8, 1, 0, 0, 0, 0] {
            out.extend(word.to_le_bytes());
        }
        for std in slots {
            let odd = std.len() % 2 == 1;
            out.extend(((std.len() + usize::from(odd)) as u16).to_le_bytes());
            out.extend(std);
            out.extend(odd.then_some(0));
        }
        out
    }

    /// The font table as Word 6.0's, with the fonts every Word of these versions has before the others.
    fn fonts(&self) -> Vec<u8> {
        let table = self.table(pair::STTBF_FFN);
        let own: Vec<(u8, &[u8])> = strings(table.get(2..).unwrap_or_default(), 0)
            .into_iter()
            .flatten()
            .map(|f| (f.first().copied().unwrap_or(0), f.get(1..).unwrap_or_default().split(|b| *b == 0).next().unwrap_or_default()))
            .collect();
        let every: [(u8, &[u8]); 3] =
            if self.first { [(0x12, b"Tms Rmn"), (0x12, b"Symbol"), (0x22, b"Helv")] } else { [(0x12, b"Times New Roman"), (0x12, b"Symbol"), (0x22, b"Arial")] };
        // Some files list them all.
        let all = own.get(1).is_some_and(|f| f.1.eq_ignore_ascii_case(b"Symbol"));
        let mut out = vec![0, 0];
        for (kind, name) in every.into_iter().filter(|_| !all).chain(own) {
            let name = name.get(..name.len().min(64)).unwrap_or(name);
            out.extend([name.len() as u8 + 6, kind, 0x90, 1, if name.eq_ignore_ascii_case(b"Symbol") { 2 } else { 0 }, 0]);
            out.extend(name);
            out.push(0);
        }
        let size = out.len() as u16;
        out[..2].copy_from_slice(&size.to_le_bytes());
        out
    }

    /// The piece table: every formatting it names becomes a list of Word 6.0's sprms.
    fn pieces(&self) -> Vec<u8> {
        let table = self.table(pair::CLX);
        let (mut lists, mut at): (Vec<Vec<u8>>, usize) = (Vec::new(), 0);
        while table.get(at) == Some(&1) {
            let size = usize::from(u16_at(table, at + 1));
            let mut own = Vec::new();
            for (op, v) in sprm::iter(part(table, at + 3, size)) {
                sprm::put(&mut own, op, v);
            }
            lists.push(own);
            at += 3 + size;
        }
        if table.get(at) != Some(&2) {
            return Vec::new();
        }
        let mut plc = part(table, at + 3, usize::from(u16_at(table, at + 1))).to_vec();
        let n = plc.len().saturating_sub(4) / 12;
        for piece in plc.get_mut(4 * (n + 1)..).unwrap_or_default().chunks_exact_mut(8) {
            let fc = u32_at(piece, 2).saturating_add(HEAD as u32);
            piece[2..6].copy_from_slice(&fc.to_le_bytes());
            let prm = u16_at(piece, 6);
            if prm != 0 && prm & 1 == 0 {
                let mut own = Vec::new();
                let op = (prm >> 1 & 0x7F) as u8;
                sprm::put(&mut own, op, &(prm >> 8).to_le_bytes()[..sprm::fixed(op).unwrap_or(1).min(2)]);
                let index = if lists.len() < 0x7FFF { (lists.len() as u16) << 1 | 1 } else { 0 };
                lists.push(own);
                piece[6..8].copy_from_slice(&index.to_le_bytes());
            }
        }
        let mut out = Vec::new();
        for list in lists {
            out.push(1);
            out.extend((list.len() as u16).to_le_bytes());
            out.extend(list);
        }
        out.push(2);
        out.extend((plc.len() as u32).to_le_bytes());
        out.extend(plc);
        out
    }

    /// The strings of the document's own properties.
    fn said(&self) -> Said {
        let strings = strings(self.table(32).get(2..).unwrap_or_default(), 0);
        let of = |i: usize| strings.get(i).copied().flatten().map(|s| crate::piece::bytes_text(1252, s)).unwrap_or_default();
        Said { title: of(2), subject: of(3), keywords: of(4), comments: of(5), author: of(6) }
    }
}

/// The strings of a table, each after its length; a length of 255 is none.
fn strings(mut rest: &[u8], more: usize) -> Vec<Option<&[u8]>> {
    let mut out = Vec::new();
    while let Some((&len, after)) = rest.split_first() {
        if len == 0xFF {
            out.push(None);
            rest = after;
            continue;
        }
        let Some(own) = after.get(..usize::from(len) + more) else { break };
        out.push(Some(own));
        rest = after.get(own.len()..).unwrap_or_default();
    }
    out
}

/// The language of a country, by its telephone number: Word 1 knows no other.
fn country(number: u16) -> u16 {
    match number {
        2 => 0x0C0C,
        7 => 0x0419,
        30 => 0x0408,
        31 => 0x0413,
        32 => 0x0813,
        33 => 0x040C,
        34 => 0x0C0A,
        36 => 0x040E,
        39 => 0x0410,
        41 => 0x0807,
        42 => 0x0405,
        43 => 0x0C07,
        44 => 0x0809,
        45 => 0x0406,
        46 => 0x041D,
        47 => 0x0414,
        48 => 0x0415,
        49 => 0x0407,
        55 => 0x0416,
        61 => 0x0C09,
        90 => 0x041F,
        351 => 0x0816,
        354 => 0x040F,
        358 => 0x040B,
        _ => 0x0409,
    }
}

/// The place of style `stc` in Word 6.0's style sheet: Normal and the headings where they always are.
fn istd(stc: u8) -> u16 {
    match stc {
        246..=254 => 255 - u16::from(stc),
        0 => 0,
        255 => 270,
        _ => 15 + u16::from(stc),
    }
}

/// Word 6.0's number of built-in style `stc`: 254 to 246 are the headings.
fn sti(stc: u8) -> u16 {
    let stc = u16::from(stc);
    match stc {
        0 => 0,
        255 => 28,
        246..=254 => 255 - stc,
        245 => 29,
        244 => 38,
        243 => 31,
        242 => 32,
        241 => 40,
        234..=240 => 10 + 240 - stc,
        226..=233 => 19 + 233 - stc,
        225 => 30,
        224 => 39,
        _ => 0x0FFE,
    }
}

/// Puts `runs` on pages of Word 6.0's kind at the end of `file` and gives their bin table.
fn pages(file: &mut Vec<u8>, runs: &[(u32, u32, Vec<u8>)], paragraphs: bool) -> Vec<u8> {
    let entry = if paragraphs { 7 } else { 1 };
    let (mut cps, mut numbers): (Vec<u32>, Vec<u16>) = (Vec::new(), Vec::new());
    let mut k = 0;
    while k < runs.len() {
        file.resize(file.len().next_multiple_of(PAGE), 0);
        let mut page = [0u8; PAGE];
        let (from, mut low) = (k, PAGE - 1);
        let mut places = Vec::new();
        while let Some((lo, _, said)) = runs.get(k) {
            let size = (said.len() + 1).next_multiple_of(2);
            let at = if said.is_empty() { low } else { low.saturating_sub(size) & !1 };
            // the ends, the entries and what is said, up to a gap between two runs
            let gap = k > from && runs[k - 1].1 != *lo;
            if 4 * (k - from + 2) + entry * (k - from + 1) > at || gap || k - from >= 100 {
                break;
            }
            if !said.is_empty() {
                page[at] = if paragraphs { (said.len() / 2) as u8 } else { said.len() as u8 };
                page[at + 1..at + 1 + said.len()].copy_from_slice(said);
                low = at;
            }
            places.push(if said.is_empty() { 0 } else { (at / 2) as u8 });
            k += 1;
        }
        if k == from {
            // more than a page holds
            k += 1;
            continue;
        }
        let count = k - from;
        for (i, run) in runs[from..k].iter().enumerate() {
            page[4 * i..4 * i + 4].copy_from_slice(&run.0.to_le_bytes());
            page[4 * i + 4..4 * i + 8].copy_from_slice(&run.1.to_le_bytes());
            page[4 * (count + 1) + entry * i] = places[i];
        }
        page[PAGE - 1] = count as u8;
        cps.push(runs[from].0);
        numbers.push(u16::try_from(file.len() / PAGE).unwrap_or(0));
        file.extend(page);
    }
    cps.push(runs.last().map_or(0, |r| r.1));
    let mut out: Vec<u8> = cps.iter().flat_map(|c| c.to_le_bytes()).collect();
    out.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
    out
}

/// The file as Word 6.0's WordDocument stream, and what it says of itself.
pub(crate) fn as_word6(bytes: &[u8]) -> Result<(Vec<u8>, Said), DocbinError> {
    if u16_at(bytes, FLAGS) & ENCRYPTED != 0 {
        return Err(DocbinError::Encryption("this file from Word 2 or earlier is protected with a password, which TagCraft can't open".into()));
    }
    if bytes.len() > MOST {
        return Err(DocbinError::Limit(format!("a file of {} bytes from Word 2 or earlier", bytes.len())));
    }
    let old = Old { bytes, first: u16_at(bytes, 0) == WORD_1 };
    let mut file = vec![0u8; HEAD];
    file.extend(bytes);
    let on = |fc: u32| fc.saturating_add(HEAD as u32);

    let letters: Vec<_> = old.runs(pair::PLCF_BTE_CHPX, false).into_iter().map(|(a, b, c)| (on(a), on(b), old.letters(c))).collect();
    let paragraphs: Vec<_> = old
        .runs(pair::PLCF_BTE_PAPX, true)
        .into_iter()
        .map(|(a, b, p)| {
            let (stc, sprms) = Old::paragraph(p);
            let mut own = istd(stc).to_le_bytes().to_vec();
            own.extend(sprms);
            own.resize(own.len().next_multiple_of(2), 0);
            (on(a), on(b), own)
        })
        .collect();
    let (letters, paragraphs) = (pages(&mut file, &letters, false), pages(&mut file, &paragraphs, true));

    // Word 1 keeps the page's size and margins with the document's settings.
    let settings = old.table(pair::DOP);
    let mut page = Vec::new();
    if old.first && settings.len() >= 26 {
        for (at, op) in [(10, 140), (12, 139), (14, 143), (16, 144), (18, 141), (20, 142), (22, 145)] {
            sprm::put(&mut page, op, part(settings, at, 2));
        }
    }
    let mut settings = settings.to_vec();
    if old.first {
        settings.truncate(10);
        settings.extend(part(old.table(pair::DOP), 24, 2));
        settings.resize(20, 0);
    }

    // The sections: 12 bytes to each instead of 6, and their sprms after a size of two bytes.
    let old_sections = old.table(pair::PLCF_SED);
    let n = old_sections.len().saturating_sub(4) / 10;
    let mut sections = part(old_sections, 0, 4 * (n + 1)).to_vec();
    for k in 0..n {
        let fc = u32_at(old_sections, 4 * (n + 1) + 6 * k + 2);
        let mut own = page.clone();
        if let Some(&size) = bytes.get(fc as usize) {
            for (op, v) in sprm::iter(part(bytes, fc as usize + 1, usize::from(size))) {
                sprm::put(&mut own, op, v);
            }
        }
        sections.extend([0, 0]);
        sections.extend(if own.is_empty() { u32::MAX } else { file.len() as u32 }.to_le_bytes());
        sections.extend([0; 6]);
        if !own.is_empty() {
            file.extend((own.len() as u16).to_le_bytes());
            file.extend(own);
            file.resize(file.len().next_multiple_of(2), 0);
        }
    }

    // The bookmarks' starts have four bytes each after the places there.
    let ends = old.table(pair::PLCF_BKL).len() / 4;
    let starts = old.table(pair::PLCF_BKF);
    let marks = ends.saturating_sub(1);
    let size = starts.len().saturating_sub(4 * ends).checked_div(marks).unwrap_or(0);
    let mut bookmarks = part(starts, 0, 4 * ends).to_vec();
    for k in 0..marks {
        let own = part(starts, 4 * ends + size * k, size.min(2));
        bookmarks.extend([own.first().copied().unwrap_or(k as u8), own.get(1).copied().unwrap_or(0), 0, 0]);
    }

    let mut head = part(bytes, 0, PAIRS).to_vec();
    head.resize(HEAD, 0);
    head[..4].copy_from_slice(&[0xDC, 0xA5, 0x65, 0]);
    let pieces = old.pieces();
    let complex = u16_at(bytes, FLAGS) & 4 != 0 && !pieces.is_empty();
    head[FLAGS..FLAGS + 2].copy_from_slice(&(if complex { 4u16 } else { 0 }).to_le_bytes());
    for at in [FC_MIN, FC_MIN + 4] {
        head[at..at + 4].copy_from_slice(&on(u32_at(bytes, at)).to_le_bytes());
    }
    if old.first {
        head[LID..LID + 2].copy_from_slice(&country(u16_at(bytes, LID)).to_le_bytes());
    }
    // Only the text, the footnotes, the headers, the macros and the comments have places of their own.
    head[0x48..PAIRS].fill(0);
    let tables: [(usize, Vec<u8>); 15] = [
        (pair::STSHF, old.styles()),
        (pair::STTBF_FFN, old.fonts()),
        (pair::PLCF_BTE_CHPX, letters),
        (pair::PLCF_BTE_PAPX, paragraphs),
        (pair::PLCF_SED, sections),
        (pair::PLCF_BKF, if marks > 0 { bookmarks } else { Vec::new() }),
        (pair::PLCF_BKL, old.table(pair::PLCF_BKL).to_vec()),
        (pair::STTBF_BKMK, old.table(pair::STTBF_BKMK).to_vec()),
        (pair::PLCF_FND_REF, old.table(pair::PLCF_FND_REF).to_vec()),
        (pair::PLCF_FND_TXT, old.table(pair::PLCF_FND_TXT).to_vec()),
        (pair::PLCF_HDD, old.table(pair::PLCF_HDD).to_vec()),
        (pair::PLCF_FLD_MOM, old.table(pair::PLCF_FLD_MOM).to_vec()),
        (pair::PLCF_FLD_HDR, old.table(pair::PLCF_FLD_HDR).to_vec()),
        (pair::PLCF_FLD_FTN, old.table(pair::PLCF_FLD_FTN).to_vec()),
        (pair::DOP, settings),
    ];
    for (i, table) in tables.into_iter().chain(complex.then_some((pair::CLX, pieces))).filter(|t| !t.1.is_empty()) {
        head[PAIRS + 8 * i..PAIRS + 8 * i + 4].copy_from_slice(&(file.len() as u32).to_le_bytes());
        head[PAIRS + 8 * i + 4..PAIRS + 8 * i + 8].copy_from_slice(&(table.len() as u32).to_le_bytes());
        file.extend(table);
        file.resize(file.len().next_multiple_of(2), 0);
    }
    file[..HEAD].copy_from_slice(&head);
    Ok((file, old.said()))
}

/// The sprms of Word 1 and 2: their sizes, and Word 6.0's for the same thing.
mod sprm {
    /// How many bytes follow `op`; `None` where the file counts them.
    pub(super) fn fixed(op: u8) -> Option<usize> {
        Some(match op {
            0 | 52 | 58 => 0,
            2 | 4..=14 | 24 | 25 | 29 | 37 | 44 | 50 | 51 | 53..=55 | 60..=67 | 69 | 73..=77 | 80 | 81 | 84..=87 | 94 => 1,
            112 | 114 | 117 | 118 | 121 | 122 | 125..=128 | 133 | 134 | 137 | 138 | 149 => 1,
            16..=22 | 26..=28 | 30..=36 | 38..=43 | 45..=49 | 68 | 71 | 72 | 82 | 83 | 96..=99 => 2,
            115 | 116 | 119 | 120 | 123 | 124 | 129..=132 | 135 | 136 | 139..=148 | 153 | 159 | 161 | 162 => 2,
            70 => 3,
            158 | 160 | 164 => 4,
            157 | 163 => 5,
            _ => return None,
        })
    }

    /// The sprms of a list, each with what follows it; a count the file gives stays in front.
    pub(super) fn iter(list: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
        let mut rest = list;
        std::iter::from_fn(move || {
            while let [0, after @ ..] = rest {
                rest = after;
            }
            let (&op, after) = rest.split_first()?;
            let size = match (fixed(op), after) {
                (Some(n), _) => n,
                // two bytes, one more than what follows them
                (None, [a, b, ..]) if matches!(op, 152 | 154) => usize::from(u16::from_le_bytes([*a, *b])) + 1,
                (None, [n, ..]) => usize::from(*n) + 1,
                (None, []) => return None,
            };
            let v = after.get(..size)?;
            rest = after.get(size..)?;
            Some((op, v))
        })
    }

    /// Adds what `op` says as Word 6.0 writes it; nothing for one it does not have.
    pub(super) fn put(out: &mut Vec<u8>, op: u8, v: &[u8]) {
        let first = v.first().copied().unwrap_or(0);
        match op {
            2 => {
                out.push(2);
                out.extend(super::istd(first).to_le_bytes());
                return;
            }
            // The room for a line: Word 6.0 also says whether it is in lines.
            20 => {
                out.push(20);
                out.extend(v);
                out.extend([0, 0]);
                return;
            }
            74 => return out.extend([99, first, 0]),
            76 => {
                out.push(101);
                return out.extend(i16::from(first as i8).to_le_bytes());
            }
            _ => {}
        }
        out.push(match op {
            4..=11 | 14..=49 | 51 => op,
            53..=55 => op + 12,
            58 => 83,
            60..=73 | 75 | 77 | 94..=99 | 115..=137 | 139..=145 => op + 25,
            146..=148 | 152..=164 => op + 36,
            _ => return,
        });
        out.extend(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprms_become_those_of_word_6() {
        // Two tab stops cleared and one set, then the space of a line, then the style.
        let list = [15, 9, 2, 0xE0, 0x10, 0xC0, 0x21, 1, 0x38, 0x13, 0, 20, 240, 0, 2, 254, 143, 0x68, 1];
        let mut out = Vec::new();
        sprm::iter(&list).for_each(|(op, v)| sprm::put(&mut out, op, v));
        assert_eq!(out, [15, 9, 2, 0xE0, 0x10, 0xC0, 0x21, 1, 0x38, 0x13, 0, 20, 240, 0, 0, 0, 2, 1, 0, 168, 0x68, 1]);
    }

    #[test]
    fn letters_say_only_what_is_set() {
        let two = Old { bytes: &[], first: false };
        assert_eq!(two.letters(&[1, 0, 0x0F, 0, 0, 0, 24, 0, 0, 0x21]), [85, 0x81, 98, 1, 93, 0, 0, 99, 24, 0, 94, 1]);
        let picture = [0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0x9F, 6, 0, 0];
        assert_eq!(two.letters(&picture), [68, 4, 0x9F, 8, 0, 0, 117, 1]);
        assert_eq!(Old { bytes: &[], first: true }.letters(&[0, 0x10, 0, 0, 24]), [99, 24, 0]);
    }

    #[test]
    fn built_in_styles_keep_their_places() {
        assert_eq!([istd(0), istd(254), istd(246), istd(1), istd(243), istd(255)], [0, 1, 9, 16, 258, 270]);
        assert_eq!([sti(254), sti(243), sti(240), sti(233), sti(5)], [1, 31, 10, 19, 0x0FFE]);
    }

    #[test]
    fn runs_come_back_from_their_pages() {
        let runs: Vec<(u32, u32, Vec<u8>)> = (0..300).map(|i| (1000 + i * 7, 1007 + i * 7, vec![i as u8; 2 + (i as usize % 5) * 2])).collect();
        let mut file = vec![0; 700];
        let bins = pages(&mut file, &runs, true);
        let n = (bins.len() - 4) / 6;
        let mut seen = 0;
        for k in 0..n {
            let page = &file[usize::from(u16_at(&bins, 4 * (n + 1) + 2 * k)) * PAGE..][..PAGE];
            let count = usize::from(page[PAGE - 1]);
            for i in 0..count {
                let at = usize::from(page[4 * (count + 1) + 7 * i]) * 2;
                let (lo, _, said) = &runs[seen];
                assert_eq!((u32_at(page, 4 * i), &page[at + 1..at + 1 + said.len()]), (*lo, &said[..]));
                seen += 1;
            }
        }
        assert_eq!(seen, runs.len());
    }
}
