//! TagCraft: the older ways of laying out a file can ask for (`w:compat`, and the same options of a
//! `.doc`). The readers put an entry in [`Document::passthrough`] for each one that is on, under its
//! name in ECMA-376 Part 4; what each does is in the place that does it.

use wordcraft_doc::Document;

pub(crate) const WHOLE_DOT_SIZES: &str = "tagcraft:truncateFontHeightsLikeWP6";
pub(crate) const MAC_SMALL_CAPITALS: &str = "tagcraft:mwSmallCaps";
pub(crate) const LINES_FILLED_WIDER: &str = "tagcraft:wpJustification";
pub(crate) const LINES_TWO_POINTS_APART: &str = "tagcraft:suppressTopSpacingWP";
pub(crate) const SPACES_A_THIRD: &str = "tagcraft:wpSpaceWidth";
pub(crate) const HANGUL_ALL_ONE_WIDTH: &str = "tagcraft:displayHangulFixedWidth";
pub(crate) const SPACES_ONE_TO_TWO: &str = "tagcraft:balanceSingleByteDoubleByteWidth";
pub(crate) const BACKSLASH_AS_YEN: &str = "tagcraft:doNotLeaveBackslashAlone";
pub(crate) const KERN_ANSI_PAIRS: &str = "tagcraft:useAnsiKerningPairs";
pub(crate) const ROOM_FOR_UNDERLINES: &str = "tagcraft:spaceForUL";
pub(crate) const SPACING_LIKE_WORD_95: &str = "tagcraft:autoSpaceLikeWord95";
pub(crate) const LINES_LIKE_WORD_97: &str = "tagcraft:useWord97LineBreakRules";
pub(crate) const FULL_WIDTH_AT_LINE_END: &str = "tagcraft:lineWrapLikeWord6";
pub(crate) const NO_SHARED_CELLS: &str = "tagcraft:doNotUseEastAsianBreakRules";
pub(crate) const NO_MARK_PAST_THE_GRID: &str = "tagcraft:doNotWrapTextWithPunct";
pub(crate) const OTHER_LINE_ENDS: &str = "tagcraft:useAltKinsokuLineBreakRules";
pub(crate) const BREAK_AFTER_ETHIOPIC_MARKS: &str = "tagcraft:applyBreakingRules";
pub(crate) const NUMBER_TAB_PASSES_INDENT: &str = "tagcraft:doNotUseIndentAsNumberingTabStop";
pub(crate) const UNDERLINE_AFTER_NUMBER: &str = "tagcraft:underlineTabInNumList";
pub(crate) const FORGET_LAST_TAB: &str = "tagcraft:forgetLastTabAlignment";
pub(crate) const PLAIN_BORDER_RULES: &str = "tagcraft:useSingleBorderforContiguousCells";
pub(crate) const ROWS_ALIGNED_APART: &str = "tagcraft:alignTablesRowByRow";
pub(crate) const INDENT_LEFT_OUT: &str = "tagcraft:layoutRawTableWidth";
pub(crate) const ROWS_WRAP_APART: &str = "tagcraft:layoutTableRowsApart";
pub(crate) const FLOATING_TABLES_WHOLE: &str = "tagcraft:doNotBreakWrappedTables";
pub(crate) const COLUMN_TOPS_BELOW_HEADER: &str = "tagcraft:useWord2002TableStyleRules";
pub(crate) const TABLES_INTO_MARGINS: &str = "tagcraft:growAutofit";
pub(crate) const TABLES_KEEP_WIDTH: &str = "tagcraft:doNotAutofitConstrainedTables";
pub(crate) const FREE_CELLS_WIDEN: &str = "tagcraft:autofitToFirstFixedWidthCell";
pub(crate) const BREAKS_IN_FRAMES: &str = "tagcraft:showBreaksInFrames";
pub(crate) const BORDERS_STOP_AT_FRAMES: &str = "tagcraft:doNotSuppressParagraphBorders";
pub(crate) const BORDERS_PASS_FRAMES: &str = "tagcraft:doNotSuppressIndentation";
pub(crate) const NOTES_LIKE_WORD_97: &str = "tagcraft:footnoteLayoutLikeWW8";
pub(crate) const SHAPES_LIKE_WORD_97: &str = "tagcraft:shapeLayoutLikeWW8";
pub(crate) const UNEVEN_PARAGRAPHS_WHOLE: &str = "tagcraft:cachedColBalance";
pub(crate) const TEXT_BESIDE_FIRST_PART: &str = "tagcraft:allowTextAfterFloatingTableBreak";
pub(crate) const HYPHENS_AT_PAGE_END: &str = "tagcraft:allowHyphenationAtTrackBottom";
pub(crate) const HYPHENATED_WORD_MOVES: &str = "tagcraft:useWord2013TrackBottomHyphenation=0";
pub(crate) const LONG_ROWS_WHOLE: &str = "tagcraft:doNotBreakConstrainedForcedTable";
/// Not so named in the file, which says when it is off (`overrideTableStyleFontSizeAndJustification`).
pub(crate) const TABLES_OVER_NORMAL: &str = "tagcraft:tables-over-normal";
/// Beside it: the file's own defaults give a size.
pub(crate) const DEFAULT_SIZE_GIVEN: &str = "tagcraft:default-size-given";

/// Whether the file asks for `what`, one of the entries above.
pub(crate) fn asks(doc: &Document, what: &str) -> bool {
    !doc.passthrough.is_empty() && doc.passthrough.contains_key(what)
}

/// A letter's height with the part of a dot dropped. A PDF has no dots of its own; these are a 600 dpi
/// printer's, this program's choice.
pub(crate) fn whole_dots(size: f32) -> f32 {
    const DOTS: f32 = 600.0 / 72.0;
    let whole = (size * DOTS + 0.01).floor() / DOTS;
    if whole > 0.0 { whole } else { size }
}

/// The size of small capitals in Word 5 for the Mac, for text of `size` points: the next of the Mac's
/// font sizes below it, 7 at least (ECMA-376 Part 4 §14.8.3.26; sizes are whole points there, the part
/// of a point dropped here).
pub(crate) fn mac_small_capitals(size: f32) -> f32 {
    const SIZES: [f32; 12] = [7.0, 9.0, 10.0, 12.0, 14.0, 18.0, 24.0, 36.0, 48.0, 60.0, 72.0, 80.0];
    let size = size.floor();
    if size > 90.0 {
        return ((size - 1.0) / 10.0).floor() * 10.0;
    }
    SIZES.iter().rev().copied().find(|s| *s < size).unwrap_or(7.0)
}

/// How much wider than it is a justified line is filled, a share of its width (§14.8.3.56).
pub(crate) const FILLED_WIDER: f32 = 281.0 / 7200.0;

/// Whether text in `lang` (a run's language, else the document's East Asian one) is Japanese.
pub(crate) fn japanese(doc: &Document, lang: Option<&str>) -> bool {
    let is = |l: &str| l.split(',').any(|l| l.trim().get(..2).is_some_and(|l| l.eq_ignore_ascii_case("ja")));
    lang.is_some_and(is) || doc.styles.default_chr.lang_ea.as_deref().is_some_and(is)
}

/// Whether `c` is one of the characters of Windows' Western character set.
pub(crate) fn ansi(c: char) -> bool {
    matches!(u32::from(c), 0x20..=0x7E | 0xA0..=0xFF) || "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ".contains(c)
}

/// The characters no line starts with and those no line ends with under Word's other set of rules, by
/// the document's East Asian language (ECMA-376 Part 4 §14.8.3, `useAltKinsokuLineBreakRules`); `None`
/// where that set is the ordinary one.
pub(crate) fn other_line_ends(doc: &Document) -> Option<(Option<&'static str>, Option<&'static str>)> {
    if !asks(doc, OTHER_LINE_ENDS) {
        return None;
    }
    let lang = doc.styles.default_chr.lang_ea.as_deref()?.to_ascii_lowercase();
    match lang.as_str() {
        l if ["zh-tw", "zh-hk", "zh-mo", "zh-hant"].iter().any(|t| l.starts_with(t)) => {
            Some((Some("!),.:;?]}¢·–—’”•‥…‧′╴、。〉》」』】〕〞︰︱︳︴︶︸︺︼︾﹀﹂﹄﹏﹐﹑﹒﹔﹕﹖﹗﹚﹜﹞！），．：；？｜｝､"), None))
        }
        l if l.starts_with("zh") => Some((
            Some("!),.:;?]}¨·ˇˉ―‖’”…∶、。〃々〉》」』】〕〗！＂＇），．：；？］｀｜｝～￠"),
            Some("([{·‘“〈《「『【〔〖（．［｛￡￥"),
        )),
        l if l.starts_with("ko") => Some((None, Some("([\\{£¥‘“〈《「『【〔＄（［｛￦"))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standards_own_examples() {
        // 14 points are 116.67 of a printer's dots
        assert!((whole_dots(14.0) - 13.92).abs() < 0.001);
        assert_eq!(whole_dots(12.0), 12.0);
        assert!(ansi('é') && ansi('“') && !ansi('ő') && !ansi('Д'));
        let mut doc = Document::new();
        std::sync::Arc::make_mut(&mut doc.styles).default_chr.lang_ea = Some("zh-CN".into());
        assert!(other_line_ends(&doc).is_none());
        doc.passthrough.insert(OTHER_LINE_ENDS.into(), Default::default());
        let (start, end) = other_line_ends(&doc).unwrap();
        // "%…" may start a line then
        assert!(!start.unwrap().contains('％') && end.unwrap().contains('《'));
    }
}
