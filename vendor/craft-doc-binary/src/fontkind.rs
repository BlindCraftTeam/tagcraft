//! TagCraft: what the font table says of each font besides its name: the kind of its letters and
//! another name for it. Word goes by them when it draws text in a font the computer does not have.
//! The shared model has a list for the fonts with serifs alone; the others go in a note
//! (`tagcraft:font-table`), a line for each: `modern`, a tab and the font's name, or `other`, the
//! font's name and its other name.

use std::sync::Arc;

use craft_wordmodel::Document;

/// The entry of [`Document::passthrough`] with the note.
const NOTE: &str = "tagcraft:font-table";
/// Most fonts of a kind kept.
const MAX_FONTS: usize = 1024;

/// One font of the table.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FontKind {
    pub(crate) name: String,
    /// The kind of its letters, as Windows counts them: 1 with serifs, 3 of one width.
    pub(crate) family: u8,
    pub(crate) charset: u8,
    /// Another name of the font.
    pub(crate) other: String,
}

/// A font's name without a character set said twice at its end ("Arial CE CE", as programs that saved
/// a file again and again left it).
pub(crate) fn plain_name(name: &str) -> String {
    const SETS: [&str; 8] = [" cyr", " ce", " greek", " tur", " baltic", " (arabic)", " (hebrew)", " (vietnamese)"];
    let cut = |name: &str| {
        let low = name.trim_end().to_ascii_lowercase();
        SETS.iter().find(|s| low.ends_with(*s) && low.len() > s.len()).and_then(|s| name.get(..low.len() - s.len())).map(str::to_string)
    };
    let mut name = name.to_string();
    while let Some(less) = cut(&name).filter(|less| cut(less).is_some()) {
        name = less;
    }
    name
}

impl FontKind {
    /// The family in an entry's flags byte (`ffid`).
    pub(crate) fn family_of(ffid: u8) -> u8 {
        ffid >> 4 & 7
    }
}

/// Keep with `doc` what `fonts` are.
pub(crate) fn keep(fonts: &[FontKind], doc: &mut Document) {
    let named = |f: &&FontKind| !f.name.trim().is_empty() && !f.name.contains(['\t', '\n']);
    let of = |family: u8| fonts.iter().filter(named).filter(move |f| f.family == family).take(MAX_FONTS);
    doc.settings.roman_fonts = of(1).map(|f| f.name.clone()).collect();
    // The East Asian fonts of one width are drawn in the fonts of their script.
    let mut note: String = of(3).filter(|f| !matches!(f.charset, 128 | 129 | 134 | 136)).map(|f| format!("modern\t{}\n", f.name)).collect();
    for f in fonts.iter().filter(named).filter(|f| !f.other.trim().is_empty() && !f.other.contains(['\t', '\n'])).take(MAX_FONTS) {
        note.push_str(&format!("other\t{}\t{}\n", f.name, f.other));
    }
    if !note.is_empty() {
        doc.passthrough.insert(NOTE.into(), Arc::new(note.into_bytes()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_set_said_twice_is_said_once() {
        for (name, plain) in [("Arial CE CE", "Arial CE"), ("Arial CE (Arabic) ", "Arial CE"), ("Arial CE", "Arial CE"), ("Once Tur", "Once Tur"), (" CE", " CE"), ("Dance", "Dance")] {
            assert_eq!(plain_name(name), plain);
        }
    }

    #[test]
    fn the_kinds_and_other_names_of_fonts_are_kept() {
        let font = |name: &str, ffid: u8, charset: u8, other: &str| FontKind { name: name.into(), family: FontKind::family_of(ffid), charset, other: other.into() };
        let mut doc = Document::new();
        keep(&[font("Garamond", 0x16, 0, ""), font("Letter Gothic", 0x35, 0, "Courier New"), font("MS Gothic", 0x35, 128, ""), font("Futura", 0x22, 0, "")], &mut doc);
        assert_eq!(doc.settings.roman_fonts, ["Garamond"]);
        assert_eq!(doc.passthrough.get(NOTE).map(|b| String::from_utf8_lossy(b).into_owned()).as_deref(), Some("modern\tLetter Gothic\nother\tLetter Gothic\tCourier New\n"));
    }
}
