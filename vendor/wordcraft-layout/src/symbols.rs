//! TagCraft: the letters of the symbol fonts as characters: those upstream knows
//! ([`wordcraft_doc::symbol_fonts`]), and MT Extra, the font MathType and Word's older Equation
//! Editor set the marks in that Symbol lacks (the dots of a series, a script l, minus or plus).

use wordcraft_doc::symbol_fonts;

/// The characters at the codes of MT Extra, where Unicode has them, in order of their codes. The
/// pieces its large brackets and arrows are put together from, and its logos, have none.
const MT_EXTRA: &[(u8, char)] = &[
    (0x23, '\u{0300}'),
    (0x24, '\u{0302}'),
    (0x25, '\u{0303}'),
    (0x26, '\u{0307}'),
    (0x28, '\u{2323}'),
    (0x29, '\u{2322}'),
    (0x3A, '\u{223C}'),
    (0x3B, '\u{2243}'),
    (0x3C, '\u{22B2}'),
    (0x3D, '\u{226A}'),
    (0x3E, '\u{22B3}'),
    (0x3F, '\u{226B}'),
    (0x40, '\u{225C}'),
    (0x41, '\u{2259}'),
    (0x42, '\u{2250}'),
    (0x43, '\u{2210}'),
    (0x44, '\u{019B}'),
    (0x49, '\u{2229}'),
    (0x4A, '\u{2127}'),
    (0x4B, '\u{2026}'),
    (0x4C, '\u{22EF}'),
    (0x4D, '\u{22EE}'),
    (0x4E, '\u{22F0}'),
    (0x4F, '\u{22F1}'),
    (0x50, '\u{2225}'),
    (0x51, '\u{2235}'),
    (0x52, '\u{2221}'),
    (0x53, '\u{2222}'),
    (0x55, '\u{222A}'),
    (0x56, '\u{25B3}'),
    (0x57, '\u{25A1}'),
    (0x58, '\u{25AD}'),
    (0x59, '\u{25B1}'),
    (0x5A, '\u{2197}'),
    (0x5B, '\u{2199}'),
    (0x5D, '\u{2198}'),
    (0x5E, '\u{2196}'),
    (0x60, '\u{2035}'),
    (0x61, '\u{21A6}'),
    (0x62, '\u{2195}'),
    (0x63, '\u{21D5}'),
    (0x64, '\u{25CB}'),
    (0x65, '\u{2299}'),
    (0x66, '\u{227B}'),
    (0x68, '\u{210F}'),
    (0x6C, '\u{2113}'),
    (0x6D, '\u{2213}'),
    (0x6F, '\u{2218}'),
    (0x70, '\u{227A}'),
    (0x72, '\u{20D7}'),
    (0x73, '\u{20D6}'),
    (0x74, '\u{20E1}'),
    (0x76, '\u{20D1}'),
    (0x77, '\u{20D0}'),
    (0x7B, '\u{FE38}'),
    (0x7D, '\u{FE37}'),
    (0x80, '\u{21C4}'),
    (0x83, '\u{21CC}'),
    (0x86, '\u{21C0}'),
    (0x87, '\u{21BD}'),
    (0xA1, '\u{211D}'),
    (0xA2, '\u{2124}'),
    (0xA3, '\u{2102}'),
    (0xA4, '\u{211A}'),
    (0xA5, '\u{2115}'),
    (0xA7, '\u{301A}'),
    (0xA8, '\u{301B}'),
];

fn is_mt_extra(family: &str) -> bool {
    family.trim().eq_ignore_ascii_case("MT Extra")
}

/// Whether a font has symbols at the codes of letters.
pub(crate) fn is_symbol_font(family: &str) -> bool {
    symbol_fonts::is_symbol_font(family) || is_mt_extra(family)
}

/// The character a symbol font has at the code `c` (or at `c` from U+F000 on), if it is known.
pub(crate) fn symbol_char(family: &str, c: char) -> Option<char> {
    if !is_mt_extra(family) {
        return symbol_fonts::symbol_char(family, c);
    }
    let code = match u32::from(c) {
        u @ 0xF020..=0xF0FF => u - 0xF000,
        u => u,
    };
    let code = u8::try_from(code).ok()?;
    MT_EXTRA.binary_search_by_key(&code, |(at, _)| *at).ok().and_then(|i| MT_EXTRA.get(i)).map(|(_, shown)| *shown)
}

/// `text` with the letters of a symbol font as the characters they show.
pub(crate) fn map_text(family: &str, text: &str) -> String {
    text.chars().map(|c| symbol_char(family, c).unwrap_or(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_mt_extra_are_the_marks_they_show() {
        assert!(MT_EXTRA.is_sorted_by_key(|(at, _)| *at));
        assert_eq!(map_text("MT Extra", "KLh\u{F06C}"), "\u{2026}\u{22EF}\u{210F}\u{2113}");
        // a code of no known character stays, and other fonts are read as they were
        assert_eq!(map_text("mt extra", "i"), "i");
        assert_eq!((map_text("Symbol", "a"), map_text("Arial", "L")), ("α".into(), "L".into()));
        assert!(is_symbol_font("MT Extra") && is_symbol_font("Wingdings") && !is_symbol_font("Extra"));
    }
}
