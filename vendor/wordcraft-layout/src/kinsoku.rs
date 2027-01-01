//! Asian typography line-breaking rules (the paragraph's `kinsoku` and `word_wrap` flags), applied
//! on top of the Unicode line-break opportunities (UAX #14).
//!
//! - Kinsoku on (the default): no ordinary break opportunity falls before closing East Asian
//!   punctuation (、。，）」…), a small kana (っゃゕヶ), the prolonged sound mark (ー ｰ) or an
//!   iteration mark, and none falls after opening punctuation (（「【…). UAX #14 already forbids
//!   most of these breaks, and classes the small kana and the prolonged sound mark CJ/NS, whose
//!   break is only a tailoring choice; the lists make sure of it for the standard Japanese/Chinese
//!   sets. A line too narrow for any opportunity still takes the emergency break in
//!   `para::break_lines`, which can put one of these characters at the start of the line.
//! - Kinsoku off: a line may break between any two East Asian characters, punctuation included.
//! - Word wrap off: Latin words may break at any character.
//! - Automatic spacing (`autoSpaceDE`, `autoSpaceDN`): which neighbouring characters get room
//!   between Asian text and Latin text or digits ([`auto_space`]).
//!
//! Only East Asian characters are in the lists, and the extra breaks need letters on both sides,
//! so text with no East Asian characters breaks exactly as before unless word wrap is off.

use unicode_segmentation::UnicodeSegmentation;

/// 行頭禁則: East Asian characters a line may not start with, grouped as JIS X 4051 §4 and
/// Word's default 禁則処理 do:
/// - 小書きの仮名 (small kana): hiragana `ぁぃぅぇぉっゃゅょゎゕゖ`, katakana `ァィゥェォッャュョヮヵヶ`,
///   the katakana phonetic extensions (U+31F0…U+31FF) and the halfwidth small kana `ｧｨｩｪｫｬｭｮｯ`;
/// - 長音記号 (the prolonged sound mark): `ー` and its halfwidth form `ｰ`;
/// - 繰り返し記号 (iteration marks, with the sound marks): `゛゜ヽヾゝゞ々〻ﾞﾟ`;
/// - 閉じ括弧類 and the rest: closing brackets and quotes, the ideographic comma and full stop,
///   the fullwidth and halfwidth punctuation, the middle dot, `％` and `￠`.
const NO_START: &str = "ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿｧｨｩｪｫｬｭｮｯーｰ゛゜ヽヾゝゞ々〻ﾞﾟ、。，．・：；？！〉》」』】〕〗〙〛〞〟）］｝｠｡｣､･％￠";

/// East Asian characters a line may not end with: opening brackets and quotes, currency signs.
const NO_END: &str = "〈《「『【〔〖〘〚〝（［｛｟｢＄￡￥";

/// TagCraft: whether a full-width mark is blank in its left half, as opening brackets are.
pub(crate) fn blank_before(c: char) -> bool {
    "〈《「『【〔〖〘〚〝（［｛｟".contains(c)
}

/// TagCraft: whether a full-width mark is blank in its right half: closing brackets, and but for
/// Traditional Chinese (`centred`), which has them in the middle, the comma and the full stop.
pub(crate) fn blank_after(c: char, centred: bool) -> bool {
    "〉》」』】〕〗〙〛〞〟）］｝｠".contains(c) || (!centred && "、。，．".contains(c))
}

/// Whether `c` is East Asian text: CJK ideographs, kana, bopomofo, CJK punctuation, and
/// fullwidth/halfwidth forms (not spaces, not combining sound marks).
pub fn is_east_asian(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FFF          // radicals, ideographic description
        | 0x3001..=0x303F        // CJK symbols and punctuation (not the ideographic space)
        | 0x3040..=0x3098        // hiragana
        | 0x309B..=0x30FF        // sound marks, katakana
        | 0x3100..=0x312F        // bopomofo
        | 0x3190..=0x31FF        // kanbun, CJK strokes, katakana extensions
        | 0x3400..=0x4DBF        // CJK extension A
        | 0x4E00..=0x9FFF        // CJK unified ideographs
        | 0xF900..=0xFAFF        // compatibility ideographs
        | 0xFE30..=0xFE4F        // CJK compatibility forms
        | 0xFF01..=0xFFEF        // fullwidth and halfwidth forms
        | 0x20000..=0x3FFFF) // supplementary ideographs
}

/// Adjust the break opportunities `opps` (byte offsets into `text`: a line may start there) for
/// the paragraph's kinsoku and word-wrap settings. The result is sorted and has no duplicates.
pub fn apply(text: &str, opps: &mut Vec<usize>, kinsoku: bool, word_wrap: bool) {
    let next_char = |i: usize| text.get(i..).and_then(|t| t.chars().next());
    let prev_char = |i: usize| text.get(..i).and_then(|t| t.chars().next_back());
    if kinsoku {
        opps.retain(|&i| !next_char(i).is_some_and(|c| NO_START.contains(c)) && !prev_char(i).is_some_and(|c| NO_END.contains(c)));
    } else {
        // Between any two East Asian characters.
        for (i, c) in text.char_indices().skip(1) {
            if is_east_asian(c) && prev_char(i).is_some_and(is_east_asian) {
                opps.push(i);
            }
        }
    }
    if !word_wrap {
        // Between any two letters or digits that are not East Asian (whole graphemes, so accents
        // stay with their letters).
        let latin = |g: &str| g.chars().next().is_some_and(|c| c.is_alphanumeric() && !is_east_asian(c));
        let mut prev: Option<&str> = None;
        for (i, g) in text.grapheme_indices(true) {
            if prev.is_some_and(latin) && latin(g) {
                opps.push(i);
            }
            prev = Some(g);
        }
    }
    opps.sort_unstable();
    opps.dedup();
}

/// TagCraft: the characters of [`NO_START`] a line may start with all the same unless the file asks for
/// the strict rules: the small kana and the prolonged sound mark.
const STRICT_NO_START: &str = "ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿｧｨｩｪｫｬｭｮｯーｰ";

/// The entries of [`wordcraft_doc::Document::passthrough`] the readers set for a file that asks for the
/// strict rules, or has a list of its own: the characters no line starts with and, on a line of their
/// own, those no line ends with.
const STRICT_PASSTHROUGH: &str = "tagcraft:strict-line-ends";
const OWN_PASSTHROUGH: &str = "tagcraft:own-line-ends";

/// TagCraft: a line may start after the Ethiopic word space and the marks after it only where the file
/// says so (`w:applyBreakingRules`; Word does the opposite of what ECMA-376 says, [MS-OI29500]
/// §2.1.451). Where it doesn't, the places the Unicode rules give stay, so no word is cut.
pub fn after_ethiopic_marks(text: &str, opps: &mut Vec<usize>) {
    let mark = |c: char| matches!(u32::from(c), 0x1361..=0x1368);
    let mut prev = '\0';
    let mut added = false;
    for (i, c) in text.char_indices() {
        if mark(prev) && !c.is_whitespace() {
            opps.push(i);
            added = true;
        }
        prev = c;
    }
    if added {
        opps.sort_unstable();
        opps.dedup();
    }
}

/// TagCraft: after [`apply`] with kinsoku on, the places in `text` a line may start that the file's own
/// rules allow or forbid: Word's standard ones, the strict ones ([`apply`]'s) or a list of the file's.
pub fn as_the_file_says(text: &str, opps: &mut Vec<usize>, doc: &wordcraft_doc::Document) {
    if text.is_ascii() || !text.chars().any(is_east_asian) {
        return;
    }
    let own = doc.passthrough.get(OWN_PASSTHROUGH).map(|b| String::from_utf8_lossy(b));
    let own = own.as_deref().map(|o| o.split_once('\n').unwrap_or((o, "")));
    let own = own.or_else(|| crate::compat::other_line_ends(doc).map(|(start, end)| (start.unwrap_or(NO_START), end.unwrap_or(NO_END))));
    if own.is_none() && doc.passthrough.contains_key(STRICT_PASSTHROUGH) {
        return;
    }
    let mut prev = '\0';
    for (i, c) in text.char_indices() {
        let between = is_east_asian(prev) && is_east_asian(c);
        let allowed = match own {
            Some((no_start, no_end)) if no_start.contains(c) || no_end.contains(prev) => Some(false),
            Some(_) if between => Some(true),
            None if between && STRICT_NO_START.contains(c) && !NO_END.contains(prev) => Some(true),
            _ => None,
        };
        prev = c;
        match (allowed, opps.binary_search(&i)) {
            (Some(true), Err(at)) if i > 0 => opps.insert(at, i),
            (Some(false), Ok(at)) => {
                opps.remove(at);
            }
            _ => {}
        }
    }
}

/// Which of two adjacent characters is the Asian one, when the paragraph's automatic spacing puts
/// room between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsianSide {
    Left,
    Right,
}

/// Whether the paragraph's `autoSpaceDE` (Asian and Latin text) or `autoSpaceDN` (Asian text and
/// digits) spaces `a` from the `b` right after it, and which side is Asian. Asian text is
/// ideographs, kana and bopomofo, not their punctuation: Word leaves "5、" and "、8" alone. Hangul
/// is neither Asian nor Latin here, and Latin punctuation such as `%` or `(` is not Latin.
///
/// TagCraft: full-width letters and digits are neither, and half-width katakana are Asian; `like_95`, the
/// other way round (`w:autoSpaceLikeWord95`).
pub fn auto_space(a: char, b: char, de: bool, dn: bool, like_95: bool) -> Option<AsianSide> {
    let is_asian_text = |c: char| match u32::from(c) {
        0xFF10..=0xFF19 | 0xFF21..=0xFF3A | 0xFF41..=0xFF5A => like_95,
        0xFF66..=0xFF9F => !like_95 && is_asian_text(c),
        _ => is_asian_text(c),
    };
    let spaced = |other: char| (de && is_latin_letter(other)) || (dn && other.is_ascii_digit());
    if is_asian_text(a) && spaced(b) {
        Some(AsianSide::Left)
    } else if is_asian_text(b) && spaced(a) {
        Some(AsianSide::Right)
    } else {
        None
    }
}

fn is_asian_text(c: char) -> bool {
    is_east_asian(c) && c.is_alphanumeric() && !is_hangul(c)
}

fn is_latin_letter(c: char) -> bool {
    c.is_alphabetic() && !is_east_asian(c) && !is_hangul(c)
}

/// Hangul jamo, compatibility jamo, extended jamo, syllables and halfwidth Hangul.
fn is_hangul(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xFFA0..=0xFFDC)
}

#[cfg(test)]
mod tests {
    use super::{AsianSide, apply, auto_space};

    #[test]
    fn auto_space_pairs() {
        crate::test_fonts();
        assert_eq!(auto_space('院', '9', true, true, false), Some(AsianSide::Left));
        assert_eq!(auto_space('A', 'カ', true, true, false), Some(AsianSide::Right));
        assert_eq!(auto_space('院', '9', true, false, false), None);
        assert_eq!(auto_space('A', '字', false, true, false), None);
        for (a, b) in [('5', '、'), ('、', '8'), ('漢', '%'), ('漢', '한'), ('한', 'A'), ('a', 'b'), ('漢', '字'), ('漢', '１')] {
            assert_eq!(auto_space(a, b, true, true, false), None, "{a}{b}");
        }
        assert_eq!(auto_space('a', '１', true, true, false), None);
        assert_eq!(auto_space('a', '１', true, true, true), Some(AsianSide::Right));
        assert_eq!(auto_space('ｱ', '9', true, true, false), Some(AsianSide::Left));
        assert_eq!(auto_space('ｱ', '9', true, true, true), None);
    }

    /// Where a line may start, as the text from there to the next opportunity.
    fn breaks(text: &str, kinsoku: bool, word_wrap: bool) -> Vec<String> {
        let mut opps: Vec<usize> = unicode_linebreak::linebreaks(text).map(|(i, _)| i).filter(|&i| i < text.len()).collect();
        apply(text, &mut opps, kinsoku, word_wrap);
        opps.iter().map(|&i| text.get(i..).and_then(|t| t.chars().next()).map(String::from).unwrap_or_default()).collect()
    }

    #[test]
    fn kinsoku_and_word_wrap_break_opportunities() {
        crate::test_fonts();
        let ja = "日本語、「漢字」。テスト";
        let on = breaks(ja, true, true);
        for c in ["、", "」", "。", "漢"] {
            assert!(!on.iter().any(|s| s == c), "kinsoku: no line starts with {c}: {on:?}");
        }
        assert!(on.iter().any(|s| s == "「"), "a line may start at an opening bracket: {on:?}");
        assert!(on.iter().any(|s| s == "テ"), "{on:?}");
        let off = breaks(ja, false, true);
        for c in ["、", "」", "。", "漢"] {
            assert!(off.iter().any(|s| s == c), "kinsoku off: a line may start with {c}: {off:?}");
        }
        // Latin text: unchanged by kinsoku, broken anywhere without word wrap.
        let en = "Hello wonderful (world), 50%.";
        assert_eq!(breaks(en, true, true), breaks(en, false, true));
        assert_eq!(breaks(en, true, true), ["w", "(", "5"]);
        let any = breaks("Hello café", true, false);
        assert_eq!(any, ["e", "l", "l", "o", "c", "a", "f", "é"]);
    }

    #[test]
    fn kinsoku_no_line_starts_with_a_small_kana_or_the_prolonged_sound_mark() {
        // A break opportunity sits right before each of these (after a kanji, or after a 、);
        // JIS X 4051 §4 行頭禁則 drops it, as Word's default 禁則処理 does.
        let ja = "漢っ、ゃ漢ー漢ッ漢ャ漢ゕ漢ヶ漢ㇺ漢ｯ漢ｬ漢ｰ";
        let non_starters = ["っ", "ゃ", "ー", "ッ", "ャ", "ゕ", "ヶ", "ㇺ", "ｯ", "ｬ", "ｰ"];
        let on = breaks(ja, true, true);
        for c in non_starters {
            assert!(!on.iter().any(|s| s == c), "kinsoku: no line starts with {c}: {on:?}");
        }
        // Kinsoku off: a line may break between any two East Asian characters, these included.
        let off = breaks(ja, false, true);
        for c in non_starters {
            assert!(off.iter().any(|s| s == c), "kinsoku off: a line may start with {c}: {off:?}");
        }
        // Text with no East Asian characters breaks exactly as before either way.
        let en = "Hello wonderful (world), 50%.";
        assert_eq!(breaks(en, true, true), breaks(en, false, true));
        assert_eq!(breaks(en, true, true), ["w", "(", "5"]);
    }

    /// 行頭禁則: the small kana and the prolonged sound mark are CJ/NS in UAX #14, where the break
    /// before them is forbidden only optionally — so the list itself must hold every one of them.
    #[test]
    fn no_start_holds_every_small_kana_and_the_prolonged_sound_mark() {
        for c in "ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿｧｨｩｪｫｬｭｮｯーｰ".chars()
        {
            assert!(super::is_east_asian(c), "U+{:04X} {c} is East Asian text", c as u32);
            assert!(super::NO_START.contains(c), "NO_START (行頭禁則) must hold U+{:04X} {c}", c as u32);
        }
    }
}
