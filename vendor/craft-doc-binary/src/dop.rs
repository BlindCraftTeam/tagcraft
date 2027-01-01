//! TagCraft: the document's own properties, the `Dop` ([MS-DOC] §2.7.2 DopBase, §2.7.4 Dop97):
//! facing pages, default tab stops, hyphenation, widow control, and how footnotes and endnotes
//! are numbered and where they go. Word 6.0/95 files hold the same structure up to offset 0x54,
//! with the note number formats in it rather than at the end of the longer Word 97 one.

use craft_wordmodel::props::VAlign;
use craft_wordmodel::{Block, Blocks, Document, PartKind};
use craft_wordmodel::section::{NotePos, NoteProps, NoteRestart, NumFormat};

use crate::list::num_format;

// Bits of the first word.
const F_FACING_PAGES: u16 = 0x0001;
const F_WIDOW_CONTROL: u16 = 0x0002;
// Bits of byte 5 and byte 6.
const F_HYPH_CAPITALS: u8 = 0x08;
const F_AUTO_HYPHEN: u8 = 0x10;
const F_MIRROR_MARGINS: u8 = 0x20;
/// `copts60`: the compatibility options all the versions have.
const OFF_COPTS60: usize = 0x08;
/// A justified line that ends in a manual line break is stretched like the others (`fExpShRtn`).
const F_EXPAND_SHIFT_RETURN: u16 = 0x2000;
/// Columns are not made even before a continuous section break (`fNoColumnBalance`).
const F_NO_COLUMN_BALANCE: u16 = 0x0020;
/// No space before a paragraph after a page break (`fSuppressSpbfAfterPageBreak`), and a hanging
/// indent that is no tab stop (`fNoTabForInd`).
const F_NO_SPACE_AFTER_BREAK: u16 = 0x0004;
const F_NO_TAB_FOR_INDENT: u16 = 0x0001;
/// Raised and lowered text makes its line no higher (`fNoSpaceRaiseLower`).
const F_NO_ROOM_FOR_RAISED: u16 = 0x0002;
/// Spaces at a line's end go on to the next like letters (`fWrapTrailSpaces`); no more room over a
/// page's first line than its letters need (`fSuppressTopSpacing`); paragraphs' borders change sides on
/// odd pages (`fSwapBordersFacingPgs`).
const F_SPACES_WRAP: u16 = 0x0008;
const F_NO_TOP_SPACING: u16 = 0x0080;
const F_SWAP_BORDERS: u16 = 0x0800;
/// The second half of `copts80`, in Word 95 files and later ones: letters set apart by whole points
/// (`fTruncDxaExpand`), and the room of an exact line height below the letters (`fExactOnTop`).
const OFF_COPTS80_REST: usize = 0x56;
const F_NO_LEAST_LINE_ON_TOP: u16 = 0x0001;
const F_WHOLE_POINTS: u16 = 0x0002;
const F_NO_LEADING: u16 = 0x0008;
const F_EXACT_ON_TOP: u16 = 0x0800;
const F_NO_EXACT_LINE_BELOW: u16 = 0x1000;
/// The spaces at a line's end are not underlined (`fDntULTrlSpc`, in `copts60`).
const F_NO_LINE_UNDER_SPACES: u16 = 0x4000;
/// The pages' background is seen (`fDispBkSpSaved`, `Dop2003`); noted for the drawings' reader only.
pub(crate) const SHOWS_BACKGROUND: &str = "tagcraft:shows-background";
const OFF_DISP_BACKGROUND: usize = 598;
/// In `Dop2000.copts`: cells that floating objects stand in keep off the document's grid
/// (`fDontSnapToGridInCell`) and start at their top (`fDontVertAlignCellWithSp`), and so do old text
/// boxes (`fDontVertAlignInTxbx`).
const OFF_CELL_GRID: usize = OFF_COPTS2000 + 1;
const F_CELLS_OFF_GRID: u8 = 0x08;
const F_CELLS_FROM_TOP: u8 = 0x10;
const F_BOXES_FROM_TOP: u8 = 0x40;
/// Older ways of laying out under the names a .docx file gives them, which the layout looks for
/// (`wordcraft_layout::compat`), by their bits ([MS-DOC] §2.7.12 to §2.7.14).
/// In `copts60`.
const WAYS_60: [(u16, &str); 2] = [
    (0x100, "useSingleBorderforContiguousCells"),
    (0x400, "showBreaksInFrames"),
];
/// In `copts60`, where the bit says no.
const WAYS_60_OFF: [(u16, &str); 2] = [
    (0x1000, "doNotLeaveBackslashAlone"),
    (0x8000, "balanceSingleByteDoubleByteWidth"),
];
/// In the second half of `copts80`.
const WAYS_80: [(u16, &str); 8] = [
    (0x4, "printBodyTextBeforeHeader"),
    (0x20, "mwSmallCaps"),
    (0x40, "suppressTopSpacingWP"),
    (0x80, "truncateFontHeightsLikeWP6"),
    (0x200, "lineWrapLikeWord6"),
    (0x400, "doNotSuppressParagraphBorders"),
    (0x2000, "wpSpaceWidth"),
    (0x4000, "wpJustification"),
];
/// In `Dop2000.copts` after its `copts80`: which bit from there.
const WAYS_2000: [(usize, &str); 24] = [
    (0, "shapeLayoutLikeWW8"),
    (1, "footnoteLayoutLikeWW8"),
    (4, "forgetLastTabAlignment"),
    (5, "autoSpaceLikeWord95"),
    (6, "alignTablesRowByRow"),
    (7, "layoutRawTableWidth"),
    (8, "layoutTableRowsApart"),
    (9, "useWord97LineBreakRules"),
    (10, "doNotBreakWrappedTables"),
    (13, "applyBreakingRules"),
    (14, "doNotWrapTextWithPunct"),
    (15, "doNotUseEastAsianBreakRules"),
    (16, "useWord2002TableStyleRules"),
    (17, "growAutofit"),
    (19, "doNotUseIndentAsNumberingTabStop"),
    (20, "useAltKinsokuLineBreakRules"),
    (22, "doNotSuppressIndentation"),
    (23, "doNotAutofitConstrainedTables"),
    (24, "autofitToFirstFixedWidthCell"),
    (25, "underlineTabInNumList"),
    (26, "displayHangulFixedWidth"),
    (29, "doNotBreakConstrainedForcedTable"),
    (31, "useAnsiKerningPairs"),
    (32, "cachedColBalance"),
];
/// Underlines get no room of their own (`fDontMakeSpaceForUL`, in the second half of `copts80`).
const F_NO_ROOM_FOR_UNDERLINES: u16 = 0x0010;
const OFF_DXA_TAB: usize = 0x0A;
const OFF_DXA_HOT_Z: usize = 0x0E;
const OFF_CONSEC_HYP_LIM: usize = 0x10;
/// The gutter is at the top of the page, in the last bit of `DopBase`.
const OFF_GUTTER_POS: usize = 0x52;
const F_GUTTER_AT_TOP: u16 = 0x8000;
const OFF_RNC_EDN: usize = 0x34;
const OFF_EPC: usize = 0x36;
/// `Dop97.nfcFtnRef` and `nfcEdnRef`, the footnote and endnote number formats of Word 97 files.
const OFF_NFC_FTN: usize = 492;
const OFF_NFC_EDN: usize = 494;
/// Two pages on a sheet (`DopTypography.f2on1`), in Word 97 files and later ones.
const OFF_TYPOGRAPHY: usize = 90;
const F_TWO_ON_ONE: u8 = 0x20;
/// Which characters no Chinese or Japanese line starts or ends with (`iLevelOfKinsoku`): 1 for the
/// strict rules, 2 for the file's own two lists, each with its length.
const KINSOKU_LEVEL: u8 = 0x18;
/// Full-width marks side by side are set closer (`iJustification`, 1 or 2).
const COMPRESS: u8 = 0x06;
/// Kana too (`iJustification` 2).
const COMPRESS_KANA: u8 = 0x04;
const OFF_NO_START: usize = 96;
const OFF_NO_END: usize = 298;
/// Pages folded into a booklet (`Dop2002.fFolioPrint`).
const OFF_DOP2002_FLAGS: usize = 548;
const F_FOLIO_PRINT: u8 = 0x40;
/// The options Word 2000 added: after `copts80`, in `Dop2000.copts` ([MS-DOC] §2.7.6).
const OFF_COPTS2000: usize = 512;
/// The space between paragraphs is the sum of the two, as it always was before Word 2000, not the
/// larger (`fDontUseHTMLParagraphAutoSpacing`).
const F_SUM_SPACING: u8 = 0x04;
/// `fDontAdjustLineHeightInTable`.
const F_NO_GRID_IN_TABLE: u8 = 0x08;

/// The size of the `Dop` of Word 2007, the first Word that keeps a page break's paragraph mark with
/// the break ([MS-DOC] §2.7.10); from then on a file says it wants it on the next page, as older
/// Words had it (`fSplitPgBreakAndParaMark`, in the last byte of the options' first word).
const SIZE_WORD_2007: usize = 674;
const OFF_SPLIT_BREAK: usize = 515;
const F_SPLIT_BREAK: u8 = 0x08;
/// The entry of the document's `passthrough` the layout looks for (`wordcraft_layout::flow::marks_apart`).
const MARKS_APART: &str = "tagcraft:page-break-mark-apart";

/// Which layout a `Dop` has past the part the versions share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    Word6,
    Word97,
}

/// How often notes start over (`rncFtn`, `rncEdn`): 0 never, 1 in each section, 2 on each page.
fn restart(rnc: u16) -> Option<NoteRestart> {
    match rnc & 3 {
        1 => Some(NoteRestart::EachSect),
        2 => Some(NoteRestart::EachPage),
        _ => None,
    }
}

/// A `rnc` (2 bits) and first number (14 bits) word as note properties.
fn numbering(word: u16) -> NoteProps {
    NoteProps { num_start: Some(u32::from(word >> 2)).filter(|&n| n > 1), num_restart: restart(word), ..NoteProps::default() }
}

/// Put what the `Dop` says into the document's settings.
pub(crate) fn apply(dop: &[u8], version: Version, doc: &mut Document) {
    let u16_at = |at: usize| dop.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    // A `Dop` cut short in its shared part says nothing reliable.
    let (Some(flags), Some(ftn), Some(&b5), Some(&b6), Some(edn), Some(epc)) =
        (u16_at(0), u16_at(2), dop.get(5), dop.get(6), u16_at(OFF_RNC_EDN), u16_at(OFF_EPC))
    else {
        return;
    };
    let s = &mut doc.settings;
    s.even_odd_headers = flags & F_FACING_PAGES != 0;
    s.mirror_margins = b6 & F_MIRROR_MARGINS != 0;
    s.gutter_at_top = u16_at(OFF_GUTTER_POS).is_some_and(|v| v & F_GUTTER_AT_TOP != 0);
    s.auto_hyphenation = b5 & F_AUTO_HYPHEN != 0;
    s.hyphenate_caps = b5 & F_HYPH_CAPITALS != 0;
    if let Some(tab) = u16_at(OFF_DXA_TAB).filter(|&t| (1..=31_680).contains(&t)) {
        s.default_tab = f32::from(tab) / 20.0;
    }
    if let Some(zone) = u16_at(OFF_DXA_HOT_Z).filter(|&z| (1..=31_680).contains(&z)) {
        s.hyphenation_zone = f32::from(zone) / 20.0;
    }
    s.consecutive_hyphen_limit = u32::from(u16_at(OFF_CONSEC_HYP_LIM).filter(|&n| n <= 0x7FFF).unwrap_or(0));
    s.do_not_expand_shift_return = u16_at(OFF_COPTS60).is_some_and(|c| c & F_EXPAND_SHIFT_RETURN == 0);
    let later = dop.get(OFF_COPTS2000).filter(|_| version == Version::Word97);
    s.sum_paragraph_spacing = later.is_none_or(|c| c & F_SUM_SPACING != 0);
    s.adjust_line_height_in_table = later.is_none_or(|c| c & F_NO_GRID_IN_TABLE == 0);
    let apart = dop.len() < SIZE_WORD_2007 || version == Version::Word6 || dop.get(OFF_SPLIT_BREAK).is_some_and(|b| b & F_SPLIT_BREAK != 0);
    // Tab stops further apart than a page is wide: the file is damaged here.
    let sound = u16_at(OFF_DXA_TAB).is_some_and(|t| t <= 12_240);
    let on = |at: usize, bit: u8| version == Version::Word97 && dop.get(at).is_some_and(|b| b & bit != 0);
    let later80 = |bit: u16| sound && version == Version::Word97 && u16_at(OFF_COPTS80_REST).is_some_and(|c| c & bit != 0);
    for (entry, set) in [
        ("tagcraft:booklet", on(OFF_DOP2002_FLAGS, F_FOLIO_PRINT)),
        ("tagcraft:two-pages-a-sheet", on(OFF_TYPOGRAPHY, F_TWO_ON_ONE)),
        ("tagcraft:columns-as-they-fill", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_NO_COLUMN_BALANCE != 0)),
        ("tagcraft:no-space-after-page-break", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_NO_SPACE_AFTER_BREAK != 0)),
        ("tagcraft:no-tab-at-hanging-indent", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_NO_TAB_FOR_INDENT != 0)),
        ("tagcraft:no-room-for-raised-text", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_NO_ROOM_FOR_RAISED != 0)),
        ("tagcraft:spaces-wrap", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_SPACES_WRAP != 0)),
        ("tagcraft:page-top-no-line-spacing", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_NO_TOP_SPACING != 0)),
        ("tagcraft:borders-swap-sides", sound && u16_at(OFF_COPTS60).is_some_and(|c| c & F_SWAP_BORDERS != 0)),
        ("tagcraft:underlined-end-spaces", sound && version == Version::Word97 && u16_at(OFF_COPTS60).is_some_and(|c| c & F_NO_LINE_UNDER_SPACES == 0)),
        ("tagcraft:page-top-no-least-line", later80(F_NO_LEAST_LINE_ON_TOP)),
        ("tagcraft:whole-point-spacing", later80(F_WHOLE_POINTS)),
        ("tagcraft:no-leading", later80(F_NO_LEADING)),
        ("tagcraft:exact-lines-from-the-top", later80(F_EXACT_ON_TOP)),
        ("tagcraft:page-bottom-no-exact-line", later80(F_NO_EXACT_LINE_BELOW)),
        (SHOWS_BACKGROUND, on(OFF_DISP_BACKGROUND, 0x80)),
        (CELLS_OFF_GRID, on(OFF_CELL_GRID, F_CELLS_OFF_GRID)),
        (CELLS_FROM_TOP, on(OFF_SPLIT_BREAK, F_CELLS_FROM_TOP)),
        (BOXES_FROM_TOP, on(OFF_SPLIT_BREAK, F_BOXES_FROM_TOP)),
        ("tagcraft:compress-punctuation", on(OFF_TYPOGRAPHY, COMPRESS)),
        ("tagcraft:compress-kana", on(OFF_TYPOGRAPHY, COMPRESS_KANA)),
        ("tagcraft:strict-line-ends", dop.get(OFF_TYPOGRAPHY).is_some_and(|b| version == Version::Word97 && b & KINSOKU_LEVEL == 0x08)),
    ] {
        if set {
            doc.passthrough.insert(entry.into(), std::sync::Arc::default());
        }
    }
    let copts60 = u16_at(OFF_COPTS60).filter(|_| sound && version == Version::Word97);
    let copts80 = u16_at(OFF_COPTS80_REST).filter(|_| sound && version == Version::Word97);
    let mut ways: Vec<&str> = Vec::new();
    if let Some(c) = copts60 {
        ways.extend(WAYS_60.iter().filter(|(bit, _)| c & bit != 0).map(|(_, way)| way));
        ways.extend(WAYS_60_OFF.iter().filter(|(bit, _)| c & bit == 0).map(|(_, way)| way));
    }
    if let Some(c) = copts80 {
        ways.extend(WAYS_80.iter().filter(|(bit, _)| c & bit != 0).map(|(_, way)| way));
        ways.extend((c & F_NO_ROOM_FOR_UNDERLINES == 0).then_some("spaceForUL"));
    }
    ways.extend(WAYS_2000.iter().filter(|(bit, _)| sound && on(OFF_COPTS2000 + bit / 8, 1 << (bit % 8))).map(|(_, way)| way));
    for way in ways {
        doc.passthrough.insert(format!("tagcraft:{way}"), std::sync::Arc::default());
    }
    if version == Version::Word97 && dop.get(OFF_TYPOGRAPHY).is_some_and(|b| b & KINSOKU_LEVEL == 0x10) {
        let list = |len: usize, at: usize, most: usize| {
            let n = u16_at(len).map_or(0, usize::from).min(most);
            String::from_utf16_lossy(&(0..n).filter_map(|i| u16_at(at + 2 * i)).filter(|c| *c >= 0x20).collect::<Vec<_>>())
        };
        let own = format!("{}\n{}", list(OFF_TYPOGRAPHY + 2, OFF_NO_START, 101), list(OFF_TYPOGRAPHY + 4, OFF_NO_END, 51));
        doc.passthrough.insert("tagcraft:own-line-ends".into(), std::sync::Arc::new(own.into_bytes()));
    }
    if apart {
        doc.passthrough.insert(MARKS_APART.into(), std::sync::Arc::default());
    }
    s.footnote_pr = numbering(ftn);
    if (flags >> 5) & 3 == 2 {
        s.footnote_pr.pos = Some(NotePos::BeneathText);
    }
    s.endnote_pr = numbering(edn);
    s.endnote_pr.pos = Some(if epc & 3 == 0 { NotePos::SectEnd } else { NotePos::DocEnd });
    let formats = match version {
        // Four bits each; codes past the letters are drawn as numbers, but for the symbols.
        Version::Word6 => Some(((epc >> 2) & 0xF, (epc >> 6) & 0xF)),
        Version::Word97 => u16_at(OFF_NFC_FTN).zip(u16_at(OFF_NFC_EDN)),
    };
    if let Some((f, e)) = formats {
        let format = |nfc: u16| u8::try_from(nfc).map_or(NumFormat::Decimal, num_format);
        s.footnote_format = format(f);
        s.endnote_format = format(e);
    }
    // Widow control is on unless the document or the paragraph says otherwise. (Word 6.0/95's own
    // files hardly ever say it for a paragraph: a table of contents that Word 95 numbered matches
    // the pages only with the document's setting.)
    if flags & F_WIDOW_CONTROL == 0 {
        std::sync::Arc::make_mut(&mut doc.styles).default_para.widow_control = Some(false);
    }
}

const CELLS_OFF_GRID: &str = "tagcraft:cells-with-shapes-off-the-grid";
const CELLS_FROM_TOP: &str = "tagcraft:cells-with-shapes-from-the-top";
const BOXES_FROM_TOP: &str = "tagcraft:old-boxes-from-the-top";

/// What the options say of text boxes and of cells that floating objects stand in, done to those of the
/// whole document.
pub(crate) fn settle(doc: &mut Document) {
    let [off_grid, cells, boxes] = [CELLS_OFF_GRID, CELLS_FROM_TOP, BOXES_FROM_TOP].map(|e| doc.passthrough.contains_key(e));
    if !(off_grid || cells || boxes) {
        return;
    }
    settle_cells(&mut doc.body, (cells, off_grid), 0);
    for part in doc.parts.values_mut() {
        // (WordArt fills its box, and has effects a box of these files can't have)
        let art = part.blocks.iter().filter_map(|b| b.as_para()).any(|p| p.runs.iter().any(|r| r.props.text_effects.is_some()));
        if boxes && part.kind == PartKind::TextBox && !art {
            part.body.anchor = VAlign::Top;
        }
        settle_cells(&mut part.blocks, (cells, off_grid), 0);
    }
}

fn settle_cells(blocks: &mut Blocks, (top, off_grid): (bool, bool), depth: usize) {
    if !(top || off_grid) || depth > 32 {
        return;
    }
    for block in blocks.iter_mut() {
        if !matches!(**block, Block::Table(_)) {
            continue;
        }
        let Block::Table(table) = std::sync::Arc::make_mut(block) else { continue };
        for cell in table.rows.iter_mut().flat_map(|r| &mut r.cells) {
            settle_cells(&mut cell.blocks, (top, off_grid), depth + 1);
            if !cell.blocks.iter().filter_map(|b| b.as_para()).any(|p| p.objects.iter().any(|o| o.is_floating())) {
                continue;
            }
            if top {
                cell.props.valign = Some(VAlign::Top);
            }
            for block in cell.blocks.iter_mut().filter(|_| off_grid) {
                if let Block::Para(p) = std::sync::Arc::make_mut(block) {
                    p.props.snap_to_grid = Some(false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dop(len: usize) -> Vec<u8> {
        let mut d = vec![0u8; len];
        d[0] = 0x01 | 0x02 | 0x20; // facing pages, widow control, notes at the page's foot
        d[2..4].copy_from_slice(&((5u16 << 2) | 1).to_le_bytes()); // from 5, over again in each section
        d[5] = 0x10;
        d[6] = 0x20;
        d[OFF_DXA_TAB..OFF_DXA_TAB + 2].copy_from_slice(&567u16.to_le_bytes());
        d[OFF_RNC_EDN..OFF_RNC_EDN + 2].copy_from_slice(&(1u16 << 2).to_le_bytes());
        d[OFF_EPC..OFF_EPC + 2].copy_from_slice(&(3u16 | (4 << 2) | (1 << 6)).to_le_bytes());
        d
    }

    #[test]
    fn a_word_6_dop_holds_its_note_formats_in_its_shared_part() {
        let mut doc = Document::new();
        apply(&dop(84), Version::Word6, &mut doc);
        let s = &doc.settings;
        assert!(s.even_odd_headers && s.mirror_margins && s.auto_hyphenation && !s.hyphenate_caps);
        assert!((s.default_tab - 28.35).abs() < 0.001);
        assert_eq!((s.footnote_format, s.endnote_format), (NumFormat::LowerLetter, NumFormat::UpperRoman));
        assert_eq!((s.footnote_pr.num_start, s.footnote_pr.num_restart), (Some(5), Some(NoteRestart::EachSect)));
        assert_eq!((s.endnote_pr.num_start, s.endnote_pr.pos), (None, Some(NotePos::DocEnd)));
        assert_eq!(doc.styles.default_para.widow_control, Document::new().styles.default_para.widow_control);
        let mut off = dop(84);
        off[0] &= !0x02;
        apply(&off, Version::Word6, &mut doc);
        assert_eq!(doc.styles.default_para.widow_control, Some(false));
    }

    #[test]
    fn a_word_97_dop_holds_them_near_its_end_and_leaves_widow_control_on() {
        let mut d = dop(500);
        d[OFF_NFC_EDN] = 2;
        let mut doc = Document::new();
        apply(&d, Version::Word97, &mut doc);
        assert_eq!((doc.settings.footnote_format, doc.settings.endnote_format), (NumFormat::Decimal, NumFormat::LowerRoman));
        assert_eq!(doc.styles.default_para.widow_control, Document::new().styles.default_para.widow_control);
    }

    #[test]
    fn the_space_between_paragraphs_is_the_sum_before_word_2000_and_where_its_dop_says_so() {
        let settings = |d: &[u8], version| {
            let mut doc = Document::new();
            apply(d, version, &mut doc);
            (doc.settings.sum_paragraph_spacing, doc.settings.adjust_line_height_in_table, doc.settings.do_not_expand_shift_return)
        };
        assert_eq!(settings(&dop(84), Version::Word6), (true, true, true));
        assert_eq!(settings(&dop(500), Version::Word97), (true, true, true));
        let mut d = dop(544);
        d[OFF_COPTS60 + 1] = 0xF0;
        d[OFF_COPTS2000] = F_NO_GRID_IN_TABLE;
        assert_eq!(settings(&d, Version::Word97), (false, false, false));
        d[OFF_COPTS2000] = F_SUM_SPACING;
        assert_eq!(settings(&d, Version::Word97), (true, true, false));
    }

    #[test]
    fn a_page_breaks_mark_goes_on_the_next_page_before_word_2007_and_where_its_dop_says_so() {
        let apart = |d: &[u8], version| {
            let mut doc = Document::new();
            apply(d, version, &mut doc);
            doc.passthrough.contains_key(MARKS_APART)
        };
        assert!(apart(&dop(84), Version::Word6) && apart(&dop(616), Version::Word97));
        let mut d = dop(SIZE_WORD_2007);
        assert!(!apart(&d, Version::Word97));
        d[OFF_SPLIT_BREAK] = F_SPLIT_BREAK;
        assert!(apart(&d, Version::Word97));
    }

    #[test]
    fn a_word_97_dop_says_which_characters_start_and_end_no_line() {
        let notes = |d: &[u8], version| {
            let mut doc = Document::new();
            apply(d, version, &mut doc);
            let own = doc.passthrough.get("tagcraft:own-line-ends").map(|b| String::from_utf8_lossy(b).into_owned());
            (doc.passthrough.contains_key("tagcraft:strict-line-ends"), own)
        };
        let mut d = dop(616);
        assert_eq!(notes(&d, Version::Word97), (false, None));
        d[OFF_TYPOGRAPHY] = 0x08;
        assert_eq!((notes(&d, Version::Word97), notes(&d, Version::Word6)), ((true, None), (false, None)));
        d[OFF_TYPOGRAPHY] = 0x10;
        for (at, v) in [(OFF_TYPOGRAPHY + 2, 2u16), (OFF_TYPOGRAPHY + 4, 1), (OFF_NO_START, 0x3001), (OFF_NO_START + 2, 0x3002), (OFF_NO_END, 0x300C)] {
            d[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(notes(&d, Version::Word97), (false, Some("\u{3001}\u{3002}\n\u{300C}".to_string())));
    }

    #[test]
    fn older_ways_of_laying_out_are_kept_unless_the_dop_is_damaged() {
        let kept = |tab: u16| {
            let mut d = dop(84);
            d[OFF_COPTS60..OFF_COPTS60 + 2].copy_from_slice(&(F_NO_COLUMN_BALANCE | F_NO_SPACE_AFTER_BREAK | F_NO_TAB_FOR_INDENT).to_le_bytes());
            d[OFF_DXA_TAB..OFF_DXA_TAB + 2].copy_from_slice(&tab.to_le_bytes());
            let mut doc = Document::new();
            apply(&d, Version::Word6, &mut doc);
            ["columns-as-they-fill", "no-space-after-page-break", "no-tab-at-hanging-indent"].map(|k| doc.passthrough.contains_key(&format!("tagcraft:{k}")))
        };
        assert_eq!((kept(720), kept(25_939)), ([true; 3], [false; 3]));
    }

    #[test]
    fn the_options_for_older_ways_of_setting_a_page_are_noted_for_the_layout() {
        let notes = |at: usize, bits: u16| {
            let mut d = dop(600);
            // (spaces at a line's end not underlined, as Word usually writes)
            d[OFF_COPTS60 + 1] = 0x40;
            let both = u16::from_le_bytes([d[at], d[at + 1]]) | bits;
            d[at..at + 2].copy_from_slice(&both.to_le_bytes());
            let mut doc = Document::new();
            apply(&d, Version::Word97, &mut doc);
            doc.passthrough.keys().filter(|k| k.starts_with("tagcraft:") && *k != MARKS_APART).cloned().collect::<Vec<_>>()
        };
        // The bits of these three stand for the opposite, so a file without any asks for them.
        let mut plain = notes(OFF_COPTS60, 0);
        plain.sort();
        assert_eq!(plain, ["tagcraft:balanceSingleByteDoubleByteWidth", "tagcraft:doNotLeaveBackslashAlone", "tagcraft:spaceForUL"]);
        for (at, bits, note) in [
            (OFF_COPTS60, F_SPACES_WRAP, "spaces-wrap"),
            (OFF_COPTS60, F_NO_TOP_SPACING, "page-top-no-line-spacing"),
            (OFF_COPTS60, F_SWAP_BORDERS, "borders-swap-sides"),
            (OFF_COPTS80_REST, 1, "page-top-no-least-line"),
            (OFF_COPTS80_REST, 2, "whole-point-spacing"),
            (OFF_COPTS80_REST, 8, "no-leading"),
            (OFF_COPTS80_REST, 0x800, "exact-lines-from-the-top"),
            (OFF_COPTS80_REST, 0x1000, "page-bottom-no-exact-line"),
            (OFF_COPTS2000, 0x800, "cells-with-shapes-off-the-grid"),
            (OFF_COPTS2000 + 2, 0x1000, "cells-with-shapes-from-the-top"),
            (OFF_COPTS2000 + 2, 0x4000, "old-boxes-from-the-top"),
        ] {
            let new: Vec<_> = notes(at, bits).into_iter().filter(|n| !plain.contains(n)).collect();
            assert_eq!(new, [format!("tagcraft:{note}")]);
        }
    }

    #[test]
    fn a_dop_cut_short_changes_nothing() {
        let mut doc = Document::new();
        apply(&dop(84)[..20], Version::Word6, &mut doc);
        assert_eq!(doc.settings, Document::new().settings);
    }
}
