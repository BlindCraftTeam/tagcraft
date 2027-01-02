//! Footnotes, endnotes and bookmarks: `PlcffndRef`/`PlcffndTxt`, `PlcfendRef`/`PlcfendTxt`,
//! and `SttbfBkmk` + `Plcfbkf`/`Plcfbkl` ([MS-DOC] §2.9).

/// Cap on notes and bookmarks per document.
const MAX: usize = 10_000;

/// Parse the note reference/story PLCs. `ref_pair`/`txt_pair` are the FIB pair indices
/// (`(2, 3)` for footnotes, `(46, 47)` for endnotes); story ranges are relative to the
/// note subdocument.
///
/// The story CPs of a well-formed PLC ascend, so the stories are disjoint. A hostile table
/// that steps back would make many notes read the same text again (each one materialised
/// as its own part), so a story starting before the end of the last one kept is dropped:
/// every subdocument CP becomes at most one note.
pub(crate) fn parse_notes(table: &[u8], fib: &crate::fib::Fib, ref_pair: usize, txt_pair: usize) -> Vec<(u32, (u32, u32))> {
    let refs = fib.pair(ref_pair).and_then(|(fc, lcb)| plc_of(table, fc, lcb, 2)).unwrap_or_default();
    let txts = fib.pair(txt_pair).and_then(|(fc, lcb)| plc_of(table, fc, lcb, 0)).unwrap_or_default();
    if txts.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut kept_to = 0u32;
    // The reference PLC's aFtnIdx order matches the story order; pair them by index.
    for (i, &cp) in refs.iter().enumerate() {
        if let (Some(&a), Some(&b)) = (txts.get(i), txts.get(i + 1))
            && b > a
            && a >= kept_to
        {
            out.push((cp, (a, b)));
            kept_to = b;
        }
    }
    out
}

/// The CPs of a PLC (the trailing element is a limit and is kept so callers can pair
/// range ends) plus the data-element size check. Returns the CPs only.
fn plc_of(table: &[u8], fc: u32, lcb: u32, data_size: usize) -> Option<Vec<u32>> {
    if lcb == 0 {
        return None;
    }
    let plc = table.get(fc as usize..(fc as usize).saturating_add(lcb as usize))?;
    if plc.len() < 4 {
        return None;
    }
    // aCP has one more element than aData: len = 4 * (n + 1) + data_size * n.
    let n = (plc.len() - 4) / (4 + data_size);
    if n == 0 || n > MAX {
        return None;
    }
    let mut cps = Vec::with_capacity(n.min(MAX));
    for i in 0..=n.min(MAX) {
        match plc.get(i * 4..i * 4 + 4) {
            Some(b) => cps.push(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            None => break,
        }
    }
    Some(cps)
}

/// A bookmark boundary to insert while walking.
pub(crate) enum Mark {
    Start(String),
    End(String),
}

/// Parse `SttbfBkmk` + `Plcfbkf` + `Plcfbkl` into (cp, event) pairs sorted for a sequential
/// walk. Hidden bookmarks (leading `_`) are kept: the engine can decide.
pub(crate) fn parse_bookmarks(table: &[u8], fib: &crate::fib::Fib) -> Vec<(u32, Mark)> {
    let names = fib.pair(crate::fib::pair::STTBF_BKMK).and_then(|(fc, lcb)| sttb_strings(table, fc, lcb)).unwrap_or_default();
    bookmarks_named(table, fib, &names)
}

/// [`parse_bookmarks`] with the bookmarks' names read already.
pub(crate) fn bookmarks_named(table: &[u8], fib: &crate::fib::Fib, names: &[String]) -> Vec<(u32, Mark)> {
    let starts = fib.pair(crate::fib::pair::PLCF_BKF).and_then(|(fc, lcb)| plc_of(table, fc, lcb, 4)).unwrap_or_default();
    let ends = fib.pair(crate::fib::pair::PLCF_BKL).and_then(|(fc, lcb)| plc_of(table, fc, lcb, 0)).unwrap_or_default();
    let n = starts.len().saturating_sub(1).min(ends.len().saturating_sub(1)).min(names.len()).min(MAX);
    // TagCraft: a start's data (a BKF, [MS-DOC] §2.9.10) opens with the index of its end: ends are in
    // the order of their own places, which is not that of the starts where bookmarks overlap. Where
    // two starts name one end, the ends are taken in the order of the starts.
    let end_of: Vec<usize> = fib
        .pair(crate::fib::pair::PLCF_BKF)
        .and_then(|(fc, _)| table.get(fc as usize..)?.get(4 * starts.len()..))
        .map(|data| data.chunks_exact(4).take(starts.len().saturating_sub(1)).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]]))).collect())
        .filter(|ends: &Vec<usize>| ends.iter().collect::<std::collections::HashSet<_>>().len() == ends.len())
        .unwrap_or_default();
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (Some(&a), Some(&b)) = (starts.get(i), ends.get(end_of.get(i).copied().unwrap_or(i))) else { continue };
        if b < a {
            continue;
        }
        if let Some(name) = names.get(i) {
            if name.is_empty() {
                continue;
            }
            out.push((a, Mark::Start(name.clone())));
            out.push((b, Mark::End(name.clone())));
        }
    }
    out.sort_by_key(|(cp, m)| (*cp, matches!(m, Mark::End(_))));
    out
}

/// TagCraft: `marks` with the places of a master document's parts ([MS-DOC] §2.8.34, PlcfWKB), each a
/// bookmark that names the part's file: the string of the SttbFnm (§2.9.288) with the same FNPI, from
/// where its path begins in the folder of the document if it says so.
pub(crate) fn with_parts(mut marks: Vec<(u32, Mark)>, table: &[u8], fib: &crate::fib::Fib) -> Vec<(u32, Mark)> {
    const WKB: usize = 12;
    let of = |i: usize| fib.pair(i).and_then(|(fc, lcb)| table.get(fc as usize..(fc as usize).checked_add(lcb as usize)?)).unwrap_or_default();
    let u16_at = |b: &[u8], at: usize| b.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let plc = of(crate::fib::pair::PLCF_WKB);
    if plc.len() < 4 + 4 + WKB || (plc.len() - 4) % (4 + WKB) != 0 {
        return marks;
    }
    let names = of(crate::fib::pair::STTB_FNM);
    let mut files: Vec<(u16, String)> = Vec::new();
    if (u16_at(names, 0), u16_at(names, 4)) == (Some(0xFFFF), Some(8)) {
        let mut at = 6;
        while let Some(n) = u16_at(names, at).map(usize::from).filter(|_| files.len() < MAX) {
            let (Some(text), Some(fnif)) = (names.get(at + 2..at + 2 + 2 * n), names.get(at + 2 + 2 * n..at + 10 + 2 * n)) else { break };
            let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
            let from = if fnif[2] == 0xFF { 0 } else { usize::from(fnif[2]) };
            files.push((u16::from_le_bytes([fnif[0], fnif[1]]), String::from_utf16_lossy(units.get(from..).filter(|u| !u.is_empty()).unwrap_or(&units))));
            at += 10 + 2 * n;
        }
    }
    let n = (plc.len() - 4) / (4 + WKB);
    for i in 0..n.min(MAX) {
        let cp = plc.get(4 * i..4 * i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let fnpi = u16_at(plc, 4 * (n + 1) + WKB * i + 6);
        if let Some((_, file)) = files.iter().find(|(f, _)| Some(*f) == fnpi) {
            marks.push((cp, Mark::Start(format!("tagcraft:part:{file}"))));
        }
    }
    marks.sort_by_key(|(cp, _)| *cp);
    marks
}

/// Strings of an STTB: extended (fExtend = 0xFFFF, 2-byte length and UTF-16 chars) or not
/// (1-byte length and Windows-1252 chars). `cbExtra` bytes after each string are skipped.
/// Names are kept to 40 characters, but the reader always advances by the stored length.
fn sttb_strings(table: &[u8], fc: u32, lcb: u32) -> Option<Vec<String>> {
    sttb_strings_max(table, fc, lcb, 40)
}

/// [`sttb_strings`] keeping up to `max` characters of each string.
pub(crate) fn sttb_strings_max(table: &[u8], fc: u32, lcb: u32, max: usize) -> Option<Vec<String>> {
    let b = table.get(fc as usize..(fc as usize).saturating_add(lcb as usize))?;
    let extended = b.get(0..2)? == [0xFF, 0xFF];
    let head = if extended { 2 } else { 0 };
    let h = b.get(head..head + 4)?;
    let c_data = u16::from_le_bytes([h[0], h[1]]) as usize;
    let cb_extra = u16::from_le_bytes([h[2], h[3]]) as usize;
    if c_data > MAX {
        return None;
    }
    let mut at = head + 4;
    let mut out = Vec::with_capacity(c_data);
    for _ in 0..c_data {
        let (cch, unit) = if extended {
            match b.get(at..at + 2) {
                Some(x) => (u16::from_le_bytes([x[0], x[1]]) as usize, 2),
                None => break,
            }
        } else {
            match b.get(at) {
                Some(&x) => (x as usize, 1),
                None => break,
            }
        };
        at += unit;
        let Some(chars) = b.get(at..at + cch * unit) else { break };
        at += cch * unit;
        // The string's extra data must be there too, or the table is cut short.
        if b.get(at..at + cb_extra).is_none() {
            break;
        }
        at += cb_extra;
        let s: String = if extended {
            // UTF-16: a surrogate pair is one character; a lone surrogate becomes U+FFFD.
            char::decode_utf16(chars.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c))).take(max).map(|c| c.unwrap_or('\u{FFFD}')).collect()
        } else {
            chars.iter().take(max).map(|&c| craft_codepage::cp1252(c)).collect()
        };
        out.push(s);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::sttb_strings;

    fn ext_sttb(names: &[&str], extra: &[u8]) -> Vec<u8> {
        let mut b = vec![0xFF, 0xFF];
        b.extend_from_slice(&(names.len() as u16).to_le_bytes());
        b.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        for n in names {
            let units: Vec<u16> = n.encode_utf16().collect();
            b.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for u in units {
                b.extend_from_slice(&u.to_le_bytes());
            }
            b.extend_from_slice(extra);
        }
        b
    }

    /// The bookmarks of a file with these starts, ends and, for each start, the end it names.
    fn bookmarks(starts: &[u32], ends: &[u32], named: &[u16]) -> Vec<(u32, super::Mark)> {
        let mut table: Vec<u8> = starts.iter().flat_map(|cp| cp.to_le_bytes()).collect();
        table.extend(named.iter().flat_map(|end| [end.to_le_bytes(), [0, 0]].concat()));
        let starts_size = table.len() as u32;
        table.extend(ends.iter().flat_map(|cp| cp.to_le_bytes()));
        let mut pairs = vec![0; 2 * (crate::fib::pair::PLCF_BKL + 1)];
        let mut put = |at: usize, fc: u32, lcb: u32| pairs[2 * at..2 * at + 2].copy_from_slice(&[fc, lcb]);
        put(crate::fib::pair::PLCF_BKF, 0, starts_size);
        put(crate::fib::pair::PLCF_BKL, starts_size, table.len() as u32 - starts_size);
        let fib = crate::fib::Fib { which_tbl_stm: false, ccp: Default::default(), pairs };
        super::bookmarks_named(&table, &fib, &["a".to_string(), "b".to_string()])
    }

    fn end_of(marks: &[(u32, super::Mark)], wanted: &str) -> Option<u32> {
        marks.iter().find_map(|(cp, m)| matches!(m, super::Mark::End(name) if name == wanted).then_some(*cp))
    }

    #[test]
    fn bookmarks_that_overlap_keep_their_own_ends() {
        // "a" runs from 2 to 20 and "b", inside it, from 5 to 9: the ends are in order of place
        let marks = bookmarks(&[2, 5, 30], &[9, 20, 30], &[1, 0]);
        assert_eq!((end_of(&marks, "a"), end_of(&marks, "b")), (Some(20), Some(9)));
    }

    #[test]
    fn bookmarks_whose_data_names_one_end_twice_are_paired_in_order() {
        let marks = bookmarks(&[2, 12, 30], &[9, 20, 30], &[0, 0]);
        assert_eq!((end_of(&marks, "a"), end_of(&marks, "b")), (Some(9), Some(20)));
    }

    /// A character outside the BMP (a surrogate pair) stays one character; a lone surrogate
    /// is U+FFFD. The limit counts characters, not UTF-16 units.
    #[test]
    fn extended_strings_decode_surrogate_pairs() {
        let mut b = ext_sttb(&["Ada \u{1F600}"], &[]);
        let lone = [0x00u8, 0xD8];
        b[2] = 2;
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&lone);
        b.extend_from_slice(&u16::from(b'x').to_le_bytes());
        let got = super::sttb_strings_max(&b, 0, b.len() as u32, 5).unwrap();
        assert_eq!(got, vec!["Ada \u{1F600}".to_string(), "\u{FFFD}x".to_string()]);
    }

    #[test]
    fn long_bookmark_name_does_not_desync_table() {
        let long = "A".repeat(50);
        let b = ext_sttb(&[&long, "bm2"], &[]);
        let got = sttb_strings(&b, 0, b.len() as u32).unwrap();
        assert_eq!(got, vec!["A".repeat(40), "bm2".to_string()]);
    }

    #[test]
    fn sttb_extra_data_is_skipped() {
        let b = ext_sttb(&["first", "bm2"], &[1, 2, 3, 4]);
        let got = sttb_strings(&b, 0, b.len() as u32).unwrap();
        assert_eq!(got, vec!["first".to_string(), "bm2".to_string()]);
    }

    #[test]
    fn a_name_without_its_extra_data_is_dropped() {
        let mut b = ext_sttb(&["first", "bm2"], &[1, 2, 3, 4]);
        b.truncate(b.len() - 2);
        let got = sttb_strings(&b, 0, b.len() as u32).unwrap();
        assert_eq!(got, vec!["first".to_string()]);
    }

    #[test]
    fn non_extended_sttb_reads_byte_strings() {
        let mut b = Vec::new();
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        for n in ["one", "caf\u{e9}"] {
            let bytes: Vec<u8> = n.chars().map(|c| c as u8).collect();
            b.push(bytes.len() as u8);
            b.extend_from_slice(&bytes);
            b.extend_from_slice(&[9, 9]);
        }
        let got = sttb_strings(&b, 0, b.len() as u32).unwrap();
        assert_eq!(got, vec!["one".to_string(), "caf\u{e9}".to_string()]);
    }
}
