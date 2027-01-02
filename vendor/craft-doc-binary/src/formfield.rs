//! TagCraft: a legacy form field's data ([MS-DOC] §2.9.78, FFData): what kind of field it is (a
//! text field, a check box, a drop-down list), its name, its state and the texts that say what it
//! is for. The reader gives it to the model as the `w:ffData` element a .docx file holds for the
//! same field, which is what the model keeps for a field ([`InlineObject::Field`]'s `form`).
//!
//! In the text, a form field is a field whose instruction (`FORMTEXT`, `FORMCHECKBOX`,
//! `FORMDROPDOWN`) is followed by a picture character (U+0001) marked as field data
//! (`sprmCFData`); that character's `sprmCPicLocation` is where the data is in the Data stream,
//! as a NilPICFAndBinData (§2.9.157).
//!
//! Word 6.0 and Word 95 keep the same data, in the WordDocument stream, in an older form no public
//! specification describes ([`parse_old`]).
//!
//! [`InlineObject::Field`]: craft_wordmodel::para::InlineObject::Field

use crate::sprm;

/// `sprmCFData`: the picture character holds a field's binary data.
const C_F_DATA: u16 = 0x0806;
/// Most entries read of a drop-down list (Word allows 25).
const MAX_ENTRIES: usize = 64;
/// Most characters read of one of the data's texts (Word allows 255 for the longest).
const MAX_TEXT: usize = 1024;
/// `iRes` when the field has no result of its own and shows its default.
const NO_RESULT: u16 = 25;

/// Whether a picture character's CHPX marks it as field data.
pub(crate) fn is_field_data(chpx: &[u8]) -> bool {
    // the last one wins, as for every property
    sprm::iter(chpx).filter(|p| p.op == C_F_DATA).last().is_some_and(|p| p.operand.first().is_some_and(|v| *v != 0))
}

/// The `w:ffData` element of the form field data at `fc` in the Data stream; `None` when what is
/// there is not form field data. `old`: the file is a Word 6.0/95 one, whose texts are in this code page.
pub(crate) fn xml(data: &[u8], fc: u32, old: Option<u16>) -> Option<String> {
    let at = fc as usize;
    let head = data.get(at..at.checked_add(6)?)?;
    let lcb = i32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let cb_header = usize::from(u16::from_le_bytes([head[4], head[5]]));
    let lcb = usize::try_from(lcb).ok()?;
    if cb_header < 6 || lcb <= cb_header {
        return None;
    }
    let bin = data.get(at.checked_add(cb_header)?..at.checked_add(lcb)?)?;
    match old {
        Some(code_page) => parse_old(bin, code_page),
        None => parse(bin),
    }
}

/// What a form field's data says, whichever version wrote it.
#[derive(Default)]
struct Form {
    /// The data's first bits (FFDataBits), the same in every version.
    bits: u16,
    max_len: u16,
    half_points: u16,
    name: String,
    default_text: String,
    default_value: u16,
    format: String,
    help: String,
    status: String,
    entries: Vec<String>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u16(&mut self) -> Option<u16> {
        let b = self.bytes.get(self.at..self.at.checked_add(2)?)?;
        self.at += 2;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    /// `n` UTF-16 code units as text (unpaired surrogates and control characters left out).
    fn text(&mut self, n: usize) -> Option<String> {
        let b = self.bytes.get(self.at..self.at.checked_add(n.checked_mul(2)?)?)?;
        self.at += n * 2;
        let units = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take(MAX_TEXT);
        Some(char::decode_utf16(units).filter_map(Result::ok).filter(|c| !c.is_control()).collect())
    }

    /// A text of one-byte characters after its length in one byte.
    fn short_text(&mut self, code_page: u16) -> Option<String> {
        let n = usize::from(*self.bytes.get(self.at)?);
        let b = self.bytes.get(self.at + 1..(self.at + 1).checked_add(n)?)?;
        self.at += 1 + n;
        Some(crate::piece::bytes_text(code_page, b).chars().filter(|c| !c.is_control()).collect())
    }

    /// The same with a null after it.
    fn short_textz(&mut self, code_page: u16) -> Option<String> {
        let text = self.short_text(code_page)?;
        self.at += 1;
        Some(text)
    }

    /// An Xstz: a length, that many characters, and a null.
    fn xstz(&mut self) -> Option<String> {
        let n = usize::from(self.u16()?);
        let text = self.text(n)?;
        self.u16()?;
        Some(text)
    }
}

fn parse(bin: &[u8]) -> Option<String> {
    let mut r = Reader { bytes: bin, at: 0 };
    if (r.u16()?, r.u16()?) != (0xFFFF, 0xFFFF) {
        return None;
    }
    let mut f = Form { bits: r.u16()?, max_len: r.u16()?, half_points: r.u16()?, name: r.xstz()?, ..Form::default() };
    match f.bits & 3 {
        0 => f.default_text = r.xstz()?,
        1 | 2 => f.default_value = r.u16()?,
        _ => return None,
    }
    // The rest may be cut short in a damaged file: what is missing is empty.
    f.format = r.xstz().unwrap_or_default();
    f.help = r.xstz().unwrap_or_default();
    f.status = r.xstz().unwrap_or_default();
    if f.bits & 3 == 2 {
        // the macros run on entry and on exit, then the list's entries (an STTB)
        let _ = (r.xstz(), r.xstz());
        if r.u16() == Some(0xFFFF)
            && let (Some(count), Some(extra)) = (r.u16(), r.u16())
        {
            for _ in 0..usize::from(count).min(MAX_ENTRIES) {
                let Some(text) = r.u16().and_then(|n| r.text(usize::from(n))) else { break };
                r.at = r.at.saturating_add(usize::from(extra));
                f.entries.push(text);
            }
        }
    }
    Some(f.xml())
}

/// The data as Word 6.0 and Word 95 write it: no version before the bits, two more bytes after a
/// check box's size, and texts of one-byte characters. The layout is that of the form fields of 24
/// real files, each of whose data it reads to the last byte; that of a list's entries is from
/// LibreOffice's reader (version 3.3), for none of those files has a list.
fn parse_old(bin: &[u8], code_page: u16) -> Option<String> {
    let mut r = Reader { bytes: bin, at: 0 };
    let mut f = Form { bits: r.u16()?, max_len: r.u16()?, half_points: r.u16()?, ..Form::default() };
    r.u16()?;
    f.name = r.short_textz(code_page)?;
    match f.bits & 3 {
        0 => f.default_text = r.short_textz(code_page)?,
        1 | 2 => f.default_value = r.u16()?,
        _ => return None,
    }
    f.format = r.short_textz(code_page).unwrap_or_default();
    f.help = r.short_textz(code_page).unwrap_or_default();
    f.status = r.short_textz(code_page).unwrap_or_default();
    if f.bits & 3 == 2 {
        let _ = (r.short_textz(code_page), r.short_textz(code_page));
        // the list's size, then its count twice, 0, 10, a number for each entry, and the entries
        let _ = r.u16();
        let count = r.u16().map_or(0, usize::from);
        if r.u16().map(usize::from) == Some(count) && (r.u16(), r.u16()) == (Some(0), Some(10)) {
            r.at = r.at.saturating_add(count * 2);
            f.entries = std::iter::from_fn(|| r.short_text(code_page)).take(count.min(MAX_ENTRIES)).collect();
        }
    }
    Some(f.xml())
}

impl Form {
    /// The `w:ffData` element that says the same.
    fn xml(&self) -> String {
        let Form { bits, max_len, half_points, name, default_text, default_value, format, help, status, entries } = self;
        let (bits, max_len, half_points, default_value) = (*bits, *max_len, *half_points, *default_value);
        let (kind, result) = (bits & 3, (bits >> 2) & 0x1F);
        let (own_help, own_status, protected, exact_size) = (bits & 0x80 != 0, bits & 0x100 != 0, bits & 0x200 != 0, bits & 0x400 != 0);
        let (text_type, recalc) = ((bits >> 11) & 7, bits & 0x4000 != 0);
        let val = |element: &str, value: &str| format!("<w:{element} w:val=\"{}\"/>", escape(value));
        let said = |element: &str, text: &str, own: bool| {
            if text.is_empty() { String::new() } else { format!("<w:{element} w:type=\"{}\" w:val=\"{}\"/>", if own { "text" } else { "autoText" }, escape(text)) }
        };
        let mut out = String::from("<w:ffData>");
        out.push_str(&val("name", name));
        out.push_str(if protected { "<w:enabled w:val=\"0\"/>" } else { "<w:enabled/>" });
        out.push_str(&val("calcOnExit", if recalc { "1" } else { "0" }));
        out.push_str(&said("helpText", help, own_help));
        out.push_str(&said("statusText", status, own_status));
        match kind {
            0 => {
                out.push_str("<w:textInput>");
                let of_type = match text_type {
                    1 => "number",
                    2 => "date",
                    3 => "currentDate",
                    4 => "currentTime",
                    5 => "calculated",
                    _ => "",
                };
                if !of_type.is_empty() {
                    out.push_str(&val("type", of_type));
                }
                if !default_text.is_empty() {
                    out.push_str(&val("default", default_text));
                }
                if max_len > 0 {
                    out.push_str(&val("maxLength", &max_len.to_string()));
                }
                if !format.is_empty() {
                    out.push_str(&val("format", format));
                }
                out.push_str("</w:textInput>");
            }
            1 => {
                out.push_str("<w:checkBox>");
                if exact_size && half_points > 0 {
                    out.push_str(&val("size", &half_points.to_string()));
                } else {
                    out.push_str("<w:sizeAuto/>");
                }
                out.push_str(&val("default", if default_value != 0 { "1" } else { "0" }));
                if result != NO_RESULT {
                    out.push_str(&val("checked", if result != 0 { "1" } else { "0" }));
                }
                out.push_str("</w:checkBox>");
            }
            _ => {
                out.push_str("<w:ddList>");
                if result != NO_RESULT {
                    out.push_str(&val("result", &result.to_string()));
                }
                out.push_str(&val("default", &default_value.to_string()));
                for e in entries {
                    out.push_str(&val("listEntry", e));
                }
                out.push_str("</w:ddList>");
            }
        }
        out.push_str("</w:ffData>");
        out
    }
}

/// Text as an XML attribute value.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xstz(text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut out = (units.len() as u16).to_le_bytes().to_vec();
        out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        out.extend([0, 0]);
        out
    }

    /// Form field data as Word writes it: `bits`, the longest text allowed, a check box's size,
    /// the field's name, its default (a text field's text, else a number), then its texts.
    fn ffdata(bits: u16, max_len: u16, half_points: u16, name: &str, default_text: Option<&str>, default_value: u16, texts: [&str; 3], entries: &[&str]) -> Vec<u8> {
        let mut out = vec![0xFF; 4];
        out.extend(bits.to_le_bytes());
        out.extend(max_len.to_le_bytes());
        out.extend(half_points.to_le_bytes());
        out.extend(xstz(name));
        match default_text {
            Some(t) => out.extend(xstz(t)),
            None => out.extend(default_value.to_le_bytes()),
        }
        for t in texts {
            out.extend(xstz(t));
        }
        out.extend(xstz(""));
        out.extend(xstz(""));
        if !entries.is_empty() {
            out.extend([0xFF, 0xFF]);
            out.extend((entries.len() as u16).to_le_bytes());
            out.extend([0, 0]);
            for e in entries {
                let units: Vec<u16> = e.encode_utf16().collect();
                out.extend((units.len() as u16).to_le_bytes());
                out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            }
        }
        out
    }

    /// The data in a Data stream, after `before` other bytes, with its 68-byte header.
    fn in_stream(before: usize, bin: &[u8]) -> Vec<u8> {
        let mut out = vec![0xAB; before];
        out.extend(((68 + bin.len()) as i32).to_le_bytes());
        out.extend(68u16.to_le_bytes());
        out.extend([0; 62]);
        out.extend(bin);
        out.extend([0xCD; 9]);
        out
    }

    #[test]
    fn a_text_field_gives_its_name_texts_default_and_longest_length() {
        // fOwnHelp and fOwnStat: the texts are the author's own
        let bin = ffdata(0x0180, 40, 0, "FullName", Some("Ada & \"Co\""), 0, ["", "Help <me>", "Your full name"], &[]);
        let stream = in_stream(17, &bin);
        assert_eq!(
            xml(&stream, 17, None).as_deref(),
            Some(concat!(
                "<w:ffData><w:name w:val=\"FullName\"/><w:enabled/><w:calcOnExit w:val=\"0\"/>",
                "<w:helpText w:type=\"text\" w:val=\"Help &lt;me&gt;\"/><w:statusText w:type=\"text\" w:val=\"Your full name\"/>",
                "<w:textInput><w:default w:val=\"Ada &amp; &quot;Co&quot;\"/><w:maxLength w:val=\"40\"/></w:textInput></w:ffData>"
            ))
        );
    }

    #[test]
    fn a_check_box_gives_its_state_and_size() {
        // a check box (iType 1) that is checked (iRes 1), its size its own (iSize): 10 points
        let checked = ffdata(1 | (1 << 2) | 0x400, 0, 20, "Agree", None, 0, ["", "", ""], &[]);
        assert_eq!(
            parse(&checked).as_deref(),
            Some("<w:ffData><w:name w:val=\"Agree\"/><w:enabled/><w:calcOnExit w:val=\"0\"/><w:checkBox><w:size w:val=\"20\"/><w:default w:val=\"0\"/><w:checked w:val=\"1\"/></w:checkBox></w:ffData>")
        );
        // no result of its own (iRes 25): it shows its default, here checked; a status text that names an AutoText entry
        let by_default = ffdata(1 | (25 << 2), 0, 20, "", None, 1, ["", "", "Entry"], &[]);
        assert_eq!(
            parse(&by_default).as_deref(),
            Some("<w:ffData><w:name w:val=\"\"/><w:enabled/><w:calcOnExit w:val=\"0\"/><w:statusText w:type=\"autoText\" w:val=\"Entry\"/><w:checkBox><w:sizeAuto/><w:default w:val=\"1\"/></w:checkBox></w:ffData>")
        );
    }

    #[test]
    fn a_drop_down_list_gives_its_entries_and_the_one_chosen() {
        // a list (iType 2) showing its entry 1, protected (fProt), with a list (fHasListBox)
        let bin = ffdata(2 | (1 << 2) | 0x200 | 0x8000, 0, 0, "Colour", None, 0, ["", "", ""], &["Red", "Green", "Blue"]);
        assert_eq!(
            parse(&bin).as_deref(),
            Some(concat!(
                "<w:ffData><w:name w:val=\"Colour\"/><w:enabled w:val=\"0\"/><w:calcOnExit w:val=\"0\"/>",
                "<w:ddList><w:result w:val=\"1\"/><w:default w:val=\"0\"/><w:listEntry w:val=\"Red\"/><w:listEntry w:val=\"Green\"/><w:listEntry w:val=\"Blue\"/></w:ddList></w:ffData>"
            ))
        );
    }

    /// A text of a Word 6.0/95 form field.
    fn short(text: &[u8]) -> Vec<u8> {
        [&[text.len() as u8][..], text, &[0]].concat()
    }

    #[test]
    fn a_form_field_of_word_95_gives_the_same() {
        // as real files hold them: a check box whose default is ticked, and one ticked by hand
        let check = |bits: u16, default: u16| {
            let numbers: Vec<u8> = [bits, 0, 20, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
            [numbers, short(b"Check5"), default.to_le_bytes().to_vec(), short(b"").repeat(5)].concat()
        };
        let of = |bin: &[u8]| {
            let mut stream = in_stream(7, bin);
            // these versions' header has 58 bytes
            stream.drain(7 + 6..7 + 16);
            stream[7..13].copy_from_slice(&[(58 + bin.len()) as u8, 0, 0, 0, 58, 0]);
            xml(&stream, 7, Some(1252)).unwrap()
        };
        let by_default = of(&check(0x65, 1));
        assert!(by_default.contains("w:val=\"Check5\"") && by_default.contains("<w:default w:val=\"1\"/>") && !by_default.contains("w:checked"), "{by_default}");
        assert!(of(&check(0x65, 0)).contains("<w:default w:val=\"0\"/></w:checkBox>"));
        assert!(of(&check(0x05, 0)).contains("<w:checked w:val=\"1\"/>"));
        // a text field's texts are in the file's code page
        let text = [vec![0; 8], short(b"Text1"), short(b"Caf\xE9"), short(b"").repeat(5)].concat();
        assert!(of(&text).contains("<w:default w:val=\"Café\"/>"));
        // a list and its entries
        let list: Vec<u8> = [2u16 | 1 << 2, 0, 0, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
        let counts: Vec<u8> = [30u16, 2, 2, 0, 10, 0, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
        let list = [list, short(b"Bird"), vec![0, 0], short(b"").repeat(5), counts, b"\x04Wren\x05Finch".to_vec()].concat();
        assert!(of(&list).contains("<w:result w:val=\"1\"/><w:default w:val=\"0\"/><w:listEntry w:val=\"Wren\"/><w:listEntry w:val=\"Finch\"/>"));
        // cut short, it is refused or keeps what there is
        for end in 0..list.len() {
            let _ = parse_old(&list[..end], 1252);
        }
    }

    #[test]
    fn what_is_not_form_field_data_is_refused() {
        // a picture's header in place of the data's, a location past the stream's end, data cut short
        assert_eq!(parse(&[0x44, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]), None);
        let stream = in_stream(0, &ffdata(0, 0, 0, "A", Some(""), 0, ["", "", ""], &[]));
        assert_eq!(xml(&stream, 4000, None), None);
        assert_eq!(xml(&stream[..80], 0, None), None);
        assert_eq!(xml(&[], 0, None), None);
        // a text field whose texts after the name are missing still gives its name
        let short = ffdata(0, 0, 0, "Only", Some("x"), 0, ["", "", ""], &[]);
        let cut = &short[..short.len() - 20];
        assert!(parse(cut).is_some_and(|x| x.starts_with("<w:ffData><w:name w:val=\"Only\"/>")));
    }

    #[test]
    fn a_picture_character_is_field_data_when_its_last_mark_says_so() {
        // sprmCPicLocation, then sprmCFData on; sprmCFData on, then off
        assert!(is_field_data(&[0x03, 0x6A, 1, 0, 0, 0, 0x06, 0x08, 1]));
        assert!(!is_field_data(&[0x06, 0x08, 1, 0x06, 0x08, 0]));
        assert!(!is_field_data(&[0x03, 0x6A, 1, 0, 0, 0]));
    }
}
