//! Sections and headers/footers: `PlcfSed` → `Sed` → `Sepx` (grpprls of section sprms) and
//! the `Plcfhdd` stories of the header subdocument ([MS-DOC] §2.8.25, §2.9.244).

use craft_wordmodel::props::{Border, BorderStyle, Borders, PropChange};
use craft_wordmodel::section::{
    ChapterSep, DocGrid, DocGridType, LineNumberRestart, LineNumbering, NotePos, NoteRestart, PageVAlign, SectionProps, SectionStart,
};

use crate::fib::{Fib, pair};
use crate::rmark::{self, PropRMark, Revisions};
use crate::sprm::{self, Prl};

/// Most sections we read.
const MAX_SECTIONS: usize = 1024;

// Section sprms ([MS-DOC] §2.6.4).
const S_BKC: u16 = 0x3009;
const S_TITLE_PAGE: u16 = 0x300A; // sprmSFTitlePage
const S_CCOLUMNS: u16 = 0x500B;
const S_NFC_PGN: u16 = 0x300E; // sprmSNfcPgn
const S_PGN_RESTART: u16 = 0x3011; // sprmSFPgnRestart
const S_PGN_START97: u16 = 0x501C; // sprmSPgnStart97
const S_PGN_START: u16 = 0x7044; // sprmSPgnStart
const S_ORIENTATION: u16 = 0x301D; // sprmSBOrientation
const S_HDR_TOP: u16 = 0xB017;
const S_HDR_BOTTOM: u16 = 0xB018;
const S_XA_PAGE: u16 = 0xB01F;
const S_YA_PAGE: u16 = 0xB020;
const S_DXA_LEFT: u16 = 0xB021;
const S_DXA_RIGHT: u16 = 0xB022;
const S_DYA_TOP: u16 = 0x9023;
const S_DYA_BOTTOM: u16 = 0x9024;
const S_DXA_GUTTER: u16 = 0xB025;
// TagCraft: more of a section's own properties. Columns (sprmSFEvenlySpaced, sprmSDxaColWidth,
// sprmSDxaColSpacing, sprmSDxaColumns, sprmSLBetween), vertical alignment (sprmSVjc), line
// numbers (sprmSLnc, sprmSNLnnMod, sprmSDxaLnn, sprmSLnnMin), page borders (sprmSBrcTop80 to
// sprmSBrcRight80, sprmSBrcTop to sprmSBrcRight), the text grid (sprmSClm, sprmSDyaLinePitch,
// sprmSDxtCharSpace) and the section's own note numbering.
const S_F_EVENLY_SPACED: u16 = 0x3005;
const S_DXA_COL_WIDTH: u16 = 0xF203;
const S_DXA_COL_SPACING: u16 = 0xF204;
const S_DXA_COLUMNS: u16 = 0x900C;
const S_L_BETWEEN: u16 = 0x3019;
const S_VJC: u16 = 0x301A;
const S_LNC: u16 = 0x3013;
const S_N_LNN_MOD: u16 = 0x5015;
const S_DXA_LNN: u16 = 0x9016;
const S_LNN_MIN: u16 = 0x501B;
const S_BRC_TOP80: u16 = 0x702B;
const S_BRC_LEFT80: u16 = 0x702C;
const S_BRC_BOTTOM80: u16 = 0x702D;
const S_BRC_RIGHT80: u16 = 0x702E;
const S_BRC_TOP: u16 = 0xD234;
const S_BRC_LEFT: u16 = 0xD235;
const S_BRC_BOTTOM: u16 = 0xD236;
const S_BRC_RIGHT: u16 = 0xD237;
const S_CLM: u16 = 0x5032;
const S_DYA_LINE_PITCH: u16 = 0x9031;
const S_DXT_CHAR_SPACE: u16 = 0x7030;
// Right-to-left sections, which way the text runs, endnotes held over to a later section, and the
// chapter's number before the page's (sprmSiHeadingPgn, sprmScnsPgn).
const S_BIDI: u16 = 0x3228;
const S_TEXT_FLOW: u16 = 0x5033;
const S_F_ENDNOTE: u16 = 0x3012;
const S_I_HEADING_PGN: u16 = 0x3001;
const S_CNS_PGN: u16 = 0x3000;
/// Which pages have the page borders and what they are measured from (sprmSPgbProp).
const S_PGB_PROP: u16 = 0x522F;
const S_FPC: u16 = 0x303B;
/// The gutter is on the right (sprmSFRTLGutter).
const S_RTL_GUTTER: u16 = 0x322A;
const S_RNC_FTN: u16 = 0x303C;
const S_RNC_EDN: u16 = 0x303E;
const S_N_FTN: u16 = 0x503F;
const S_NFC_FTN_REF: u16 = 0x5040;
const S_N_EDN: u16 = 0x5041;
const S_NFC_EDN_REF: u16 = 0x5042;

/// One section: covers paragraphs up to (excluding) `end_cp`, with its properties.
pub(crate) struct Section {
    pub(crate) end_cp: u32,
    pub(crate) props: SectionProps,
}

/// Parse `PlcfSed` and each section's `Sepx` grpprl.
pub(crate) fn parse(word: &[u8], table: &[u8], fib: &Fib, revs: &Revisions) -> Vec<Section> {
    parse_with(word, table, fib, revs, &SectionProps::default(), |g| std::borrow::Cow::Borrowed(g))
}

/// TagCraft: [`parse`] for sections that start from `defaults` and whose grpprls `translate` turns
/// into Word 97 sprms (Word 6.0/95 files keep them in their own form).
pub(crate) fn parse_with(
    word: &[u8],
    table: &[u8],
    fib: &Fib,
    revs: &Revisions,
    defaults: &SectionProps,
    translate: impl Fn(&[u8]) -> std::borrow::Cow<'_, [u8]>,
) -> Vec<Section> {
    let Some((fc, lcb)) = fib.pair(pair::PLCF_SED) else { return Vec::new() };
    let Some(plc) = table.get(fc as usize..(fc as usize).saturating_add(lcb as usize)) else { return Vec::new() };
    // PlcSed: aCp[n+1] u32s + aSed[n] (Sed = fn 2, fcSepx 4, fnMpr 2, fcMpr 4).
    if plc.len() < 4 || (plc.len() - 4) % 16 != 0 {
        return Vec::new();
    }
    let n = (plc.len() - 4) / 16;
    let cp_at = |i: usize| -> Option<u32> { plc.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) };
    let mut out = Vec::with_capacity(n.min(MAX_SECTIONS));
    for i in 0..n.min(MAX_SECTIONS) {
        let Some(end_cp) = cp_at(i + 1) else { break };
        let sed_at = (n + 1) * 4 + i * 12;
        let fc_sepx = plc.get(sed_at + 2..sed_at + 6).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0xFFFF_FFFF);
        let mut props = defaults.clone();
        let mut columns = GroupProps::default();
        // [MS-DOC] 2.6.4: restart and start are independent, defaulting to false and 0.
        // Resolve them after the group; a start can precede its restart flag.
        let mut restart = false;
        let mut page_num_start = 0;
        // Sepx: cb u16, then a grpprl of section sprms.
        let mut explicit_orient = false;
        let mut old_snap: Option<(SectionProps, bool, bool, u32)> = None;
        let mut prop_rmark = PropRMark::default();
        if let Some(grpprl) =
            word.get(fc_sepx as usize..).and_then(|sepx| sepx.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)).and_then(|cb| {
                let at = (fc_sepx as usize).checked_add(2)?;
                word.get(at..at.checked_add(cb)?)
            })
        {
            let grpprl = translate(grpprl);
            for prl in sprm::iter(&grpprl) {
                columns.apply(&prl);
                match prl.op {
                    rmark::S_WALL => {
                        old_snap = if rmark::wall_on(prl.operand) { Some((props.clone(), explicit_orient, restart, page_num_start)) } else { None };
                    }
                    rmark::S_PROP_RMARK | rmark::S_PROP_RMARK_90 => prop_rmark.apply(prl.operand),
                    _ => {
                        // Only a defined operand counts as explicit; anything else leaves the
                        // orientation to the page shape.
                        if prl.op == S_ORIENTATION && matches!(prl.operand.first(), Some(1 | 2)) {
                            explicit_orient = true;
                        }
                        // Property storage (2.2.5) applies records in order. Retain the last
                        // valid start, including the full-width form after its legacy form.
                        match prl.op {
                            S_PGN_RESTART => match prl.operand.first() {
                                Some(0) => restart = false,
                                Some(1) => restart = true,
                                _ => {}
                            },
                            S_PGN_START97 => {
                                if let [b0, b1, ..] = prl.operand {
                                    page_num_start = u16::from_le_bytes([*b0, *b1]) as u32;
                                }
                            }
                            S_PGN_START => {
                                if let [b0, b1, b2, b3, ..] = prl.operand {
                                    let value = u32::from_le_bytes([*b0, *b1, *b2, *b3]);
                                    if value <= 0x7FFF_FFFE {
                                        page_num_start = value;
                                    }
                                }
                            }
                            _ => apply_section(&mut props, &prl),
                        }
                    }
                }
            }
        }
        props.page_num_start = restart.then_some(page_num_start);
        columns.finish(&mut props);
        let infer_orient = |p: &mut SectionProps, explicit: bool| {
            if !explicit {
                if p.page_w < p.page_h {
                    p.landscape = false;
                } else if p.page_w > p.page_h {
                    p.landscape = true;
                }
            }
        };
        // Without an explicit orientation sprm, infer it from the page shape.
        infer_orient(&mut props, explicit_orient);
        if let Some((mut old, old_explicit, old_restart, old_page_num_start)) = old_snap
            && let Some(rev) = prop_rmark.revision(revs)
        {
            old.page_num_start = old_restart.then_some(old_page_num_start);
            infer_orient(&mut old, old_explicit);
            old.fmt_change = None;
            props.fmt_change = PropChange::boxed(rev, old);
        }
        out.push(Section { end_cp, props });
    }
    out
}

/// Apply a section sprm to the model's section properties. All the measurement sprms here
/// carry 16-bit twip operands ([MS-DOC] §2.6.4).
fn apply_section(s: &mut SectionProps, prl: &Prl) {
    let tw = |v: i32| (v as f32 / 20.0).clamp(0.0, 1584.0);
    // TagCraft: a top or bottom margin below zero is one the header or footer never moves.
    let signed = |v: i32| (v as f32 / 20.0).clamp(-1584.0, 1584.0);
    let s16 = |prl: &Prl| -> Option<i16> {
        match prl.operand {
            [b0, b1, ..] => Some(i16::from_le_bytes([*b0, *b1])),
            _ => None,
        }
    };
    match prl.op {
        S_BKC => {
            s.start = match prl.operand.first().copied().unwrap_or(2) {
                // SBkcOperand ([MS-DOC] sprmSBkc): bkcContinuous, bkcNewColumn, bkcNewPage,
                // bkcEvenPage, bkcOddPage; anything else falls back to the default (new page).
                0 => SectionStart::Continuous,
                1 => SectionStart::NextColumn,
                3 => SectionStart::EvenPage,
                4 => SectionStart::OddPage,
                _ => SectionStart::NextPage,
            };
        }
        S_TITLE_PAGE => s.title_page = prl.operand.first().is_some_and(|&v| v != 0),
        S_CCOLUMNS => {
            if let Some(c) = s16(prl) {
                s.columns.count = u32::from(c.max(0).unsigned_abs()).saturating_add(1).min(44);
            }
        }
        S_NFC_PGN => {
            if let Some(&format) = prl.operand.first() {
                s.page_num_format = crate::list::num_format(format);
            }
        }
        // SBOrientationOperand ([MS-DOC] §2.9.236): 1 portrait, 2 landscape.
        S_ORIENTATION => match prl.operand.first() {
            Some(1) => s.landscape = false,
            Some(2) => s.landscape = true,
            _ => {}
        },
        S_HDR_TOP => {
            if let Some(v) = s16(prl) {
                s.header = tw(v as i32);
            }
        }
        S_HDR_BOTTOM => {
            if let Some(v) = s16(prl) {
                s.footer = tw(v as i32);
            }
        }
        S_XA_PAGE => {
            if let Some(v) = s16(prl) {
                s.page_w = tw(v as i32).max(7.2);
            }
        }
        S_YA_PAGE => {
            if let Some(v) = s16(prl) {
                s.page_h = tw(v as i32).max(7.2);
            }
        }
        S_DXA_LEFT => {
            if let Some(v) = s16(prl) {
                s.margin_left = tw(v as i32);
            }
        }
        S_DXA_RIGHT => {
            if let Some(v) = s16(prl) {
                s.margin_right = tw(v as i32);
            }
        }
        S_DYA_TOP => {
            if let Some(v) = s16(prl) {
                s.margin_top = signed(v as i32);
            }
        }
        S_DYA_BOTTOM => {
            if let Some(v) = s16(prl) {
                s.margin_bottom = signed(v as i32);
            }
        }
        S_DXA_GUTTER => {
            if let Some(v) = s16(prl) {
                s.gutter = tw(v as i32);
            }
        }
        // TagCraft: from here on.
        S_DXA_COLUMNS => {
            if let Some(v) = s16(prl) {
                s.columns.space = tw(v as i32);
            }
        }
        S_L_BETWEEN => s.columns.separator = prl.operand.first().is_some_and(|&v| v != 0),
        S_VJC => {
            s.valign = match prl.operand.first() {
                Some(1) => PageVAlign::Center,
                Some(2) => PageVAlign::Justify,
                Some(3) => PageVAlign::Bottom,
                _ => PageVAlign::Top,
            };
        }
        // Lines are numbered when every nth is; the other sprms only say how.
        S_N_LNN_MOD => match s16(prl) {
            Some(n @ 1..=100) => s.line_numbers.get_or_insert_with(LineNumbering::default).count_by = u32::from(n.unsigned_abs()),
            Some(0) => s.line_numbers = None,
            _ => {}
        },
        S_BRC_TOP80 | S_BRC_LEFT80 | S_BRC_BOTTOM80 | S_BRC_RIGHT80 | S_BRC_TOP | S_BRC_LEFT | S_BRC_BOTTOM | S_BRC_RIGHT => {
            let border = if prl.op < 0x8000 { crate::fmt::brc80(prl.operand) } else { prl.operand.get(1..).and_then(crate::fmt::brc_bytes) };
            if let Some(b) = border {
                let all = s.page_borders.get_or_insert_with(Borders::default);
                let side = match prl.op {
                    S_BRC_TOP80 | S_BRC_TOP => &mut all.top,
                    S_BRC_LEFT80 | S_BRC_LEFT => &mut all.left,
                    S_BRC_BOTTOM80 | S_BRC_BOTTOM => &mut all.bottom,
                    _ => &mut all.right,
                };
                *side = Some(b);
            }
        }
        // sprmSClm ([MS-DOC] §2.9.239 SClmOperand): 0 no grid, 1 lines and characters, 2 lines
        // alone, 3 characters kept to it.
        S_CLM => {
            let kind = match s16(prl) {
                Some(1) => DocGridType::LinesAndChars,
                Some(2) => DocGridType::Lines,
                Some(3) => DocGridType::SnapToChars,
                _ => DocGridType::Default,
            };
            s.doc_grid.get_or_insert_with(DocGrid::default).kind = kind;
        }
        S_DYA_LINE_PITCH => {
            if let Some(v @ 1..) = s16(prl) {
                s.doc_grid.get_or_insert_with(DocGrid::default).line_pitch = tw(i32::from(v));
            }
        }
        S_DXT_CHAR_SPACE => {
            if let [a, b, c, d, ..] = prl.operand {
                let v = i32::from_le_bytes([*a, *b, *c, *d]);
                s.doc_grid.get_or_insert_with(DocGrid::default).char_space = v.clamp(-0x0063_0000, 0x0063_0000);
            }
        }
        S_BIDI => s.rtl = prl.operand.first().is_some_and(|&v| v != 0),
        S_TEXT_FLOW => {
            if let Some(v) = s16(prl) {
                s.text_direction = crate::table::text_flow(v.unsigned_abs());
            }
        }
        S_F_ENDNOTE => s.no_endnote = prl.operand.first().map(|&v| v == 0),
        S_I_HEADING_PGN => s.chapter_style = prl.operand.first().copied().filter(|v| (1..=9).contains(v)),
        S_CNS_PGN => {
            s.chapter_sep = match prl.operand.first() {
                Some(0) => Some(ChapterSep::Hyphen),
                Some(1) => Some(ChapterSep::Period),
                Some(2) => Some(ChapterSep::Colon),
                Some(3) => Some(ChapterSep::EmDash),
                Some(4) => Some(ChapterSep::EnDash),
                _ => None,
            };
        }
        S_FPC if prl.operand.first() == Some(&2) => s.footnote_pr.pos = Some(NotePos::BeneathText),
        S_RNC_FTN | S_RNC_EDN => {
            let restart = match prl.operand.first() {
                Some(1) => NoteRestart::EachSect,
                Some(2) => NoteRestart::EachPage,
                _ => NoteRestart::Continuous,
            };
            let notes = if prl.op == S_RNC_FTN { &mut s.footnote_pr } else { &mut s.endnote_pr };
            notes.num_restart = Some(restart);
        }
        S_N_FTN | S_N_EDN => {
            if let Some(n @ 1..) = s16(prl) {
                let notes = if prl.op == S_N_FTN { &mut s.footnote_pr } else { &mut s.endnote_pr };
                notes.num_start = Some(u32::from(n.unsigned_abs()));
            }
        }
        S_NFC_FTN_REF | S_NFC_EDN_REF => {
            if let Some(&nfc) = prl.operand.first() {
                let notes = if prl.op == S_NFC_FTN_REF { &mut s.footnote_pr } else { &mut s.endnote_pr };
                notes.num_fmt = Some(crate::list::num_format(nfc));
            }
        }
        _ => {}
    }
}

/// TagCraft: a section's columns when they are not all as wide, and how its lines are numbered:
/// sprms that only mean something together with others of the group, whatever their order.
struct GroupProps {
    /// sprmSFEvenlySpaced off: each column has its own width.
    uneven: bool,
    /// By column: its width and the space after it, points.
    widths: [Option<f32>; 45],
    spaces: [Option<f32>; 45],
    restart: LineNumberRestart,
    /// The first line's number, less one.
    first_line: u32,
    /// From the numbers to the text, points; 0 as Word chooses.
    line_distance: f32,
    /// Which pages have the page borders (1 the first, 2 all but the first), and whether they are
    /// measured from the page's edge.
    borders_on: u8,
    borders_from_page: bool,
    gutter_on_right: bool,
}

impl Default for GroupProps {
    fn default() -> Self {
        GroupProps {
            uneven: false,
            widths: [None; 45],
            spaces: [None; 45],
            restart: LineNumberRestart::Page,
            first_line: 0,
            line_distance: 0.0,
            borders_on: 0,
            borders_from_page: false,
            gutter_on_right: false,
        }
    }
}

impl GroupProps {
    fn apply(&mut self, prl: &Prl) {
        let word = || prl.operand.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        match prl.op {
            S_LNC => {
                self.restart = match prl.operand.first() {
                    Some(1) => LineNumberRestart::Section,
                    Some(2) => LineNumberRestart::Continuous,
                    _ => LineNumberRestart::Page,
                };
            }
            S_PGB_PROP => {
                self.borders_on = word() as u8 & 7;
                self.borders_from_page = (word() >> 5) & 7 == 1;
            }
            S_RTL_GUTTER => self.gutter_on_right = prl.operand.first().is_some_and(|&v| v != 0),
            S_LNN_MIN => self.first_line = u32::from(word()).min(0x7FFF),
            S_DXA_LNN => self.line_distance = f32::from(word().min(31_680)) / 20.0,
            S_F_EVENLY_SPACED => self.uneven = prl.operand.first() == Some(&0),
            S_DXA_COL_WIDTH | S_DXA_COL_SPACING => {
                if let [i, lo, hi] = prl.operand {
                    let of = if prl.op == S_DXA_COL_WIDTH { &mut self.widths } else { &mut self.spaces };
                    if let Some(slot) = of.get_mut(usize::from(*i)) {
                        *slot = Some(f32::from(u16::from_le_bytes([*lo, *hi])) / 20.0);
                    }
                }
            }
            _ => {}
        }
    }

    fn finish(&self, props: &mut SectionProps) {
        // A gutter on the right is part of the margin there; the model's is on the left.
        if self.gutter_on_right {
            props.margin_right += std::mem::take(&mut props.gutter);
        }
        // The model has no place for these; the layout looks for them in the two sides page borders
        // don't have (`wordcraft_layout::page::borders_from_text`).
        if let Some(b) = &mut props.page_borders {
            let note = |space| Some(Border { style: BorderStyle::None, width: 0.0, color: None, space });
            b.between = note(0.0).filter(|_| !self.borders_from_page);
            b.inside_v = note(f32::from(self.borders_on)).filter(|_| matches!(self.borders_on, 1 | 2));
        }
        if let Some(lines) = &mut props.line_numbers {
            *lines = LineNumbering { count_by: lines.count_by, start: self.first_line + 1, distance: self.line_distance, restart: self.restart };
        }
        let columns = &mut props.columns;
        let n = (columns.count as usize).min(self.widths.len());
        // Every column's width must be there: else they share the page's as even ones do.
        let widths: Option<Vec<f32>> = self.widths.iter().take(n).copied().collect();
        if self.uneven
            && n > 1
            && let Some(widths) = widths
        {
            columns.widths = widths.into_iter().zip(&self.spaces).map(|(w, s)| (w.min(1584.0), s.unwrap_or(columns.space).min(1584.0))).collect();
        }
    }
}

/// The header stories' CP ranges from `Plcfhdd` (a PLC of bare CPs): story i spans
/// `[cps[i], cps[i+1])`. Stories 0-5 are footnote/endnote separators; every section then owns
/// six stories in the order even header, odd (default) header, even footer, odd (default)
/// footer, first header, first footer. The CPs are relative to the header subdocument.
///
/// The CPs of a well-formed PLC ascend, so the stories are disjoint. A story starting before
/// the end of an earlier one (a hostile table pointing many sections at the same text, each
/// read into its own part) is left empty, like a slot linked to the previous section's:
/// every subdocument CP becomes at most one story.
pub(crate) fn header_stories(table: &[u8], fib: &Fib) -> Vec<(u32, u32)> {
    let Some((fc, lcb)) = fib.pair(pair::PLCF_HDD) else { return Vec::new() };
    let Some(plc) = table.get(fc as usize..(fc as usize).saturating_add(lcb as usize)) else { return Vec::new() };
    // Only the six separator stories and six per section (at most 1024) are ever used.
    let n = (lcb as usize / 4).min(6 + 6 * MAX_SECTIONS + 1);
    let cp_at = |i: usize| -> Option<u32> { plc.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) };
    let mut stories = Vec::with_capacity(n);
    let mut kept_to = 0u32;
    for i in 0..n.saturating_sub(1) {
        if let (Some(a), Some(b)) = (cp_at(i), cp_at(i + 1)) {
            let b = if a < kept_to { a } else { b.max(a) };
            kept_to = kept_to.max(b);
            stories.push((a, b));
        }
    }
    stories
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(grpprl: &[u8]) -> SectionProps {
        let mut props = SectionProps::default();
        let mut group = GroupProps::default();
        for prl in sprm::iter(grpprl) {
            group.apply(&prl);
            apply_section(&mut props, &prl);
        }
        group.finish(&mut props);
        props
    }

    #[test]
    fn page_borders_say_where_they_stand_and_on_which_pages() {
        let top = [0x34, 0xD2, 8, 0, 0, 0, 0, 8, 1, 4, 0];
        let notes = |more: &[u8]| {
            let b = read(&[&top, more].concat()).page_borders.expect("borders");
            (b.top.map(|b| b.space), b.between.is_some(), b.inside_v.map(|b| b.space))
        };
        assert_eq!(notes(&[]), (Some(4.0), true, None));
        assert_eq!(notes(&[0x2F, 0x52, 0x20, 0]), (Some(4.0), false, None));
        assert_eq!(notes(&[0x2F, 0x52, 2, 0]), (Some(4.0), true, Some(2.0)));
        assert!(read(&[0x2F, 0x52, 2, 0]).page_borders.is_none());
    }

    #[test]
    fn a_gutter_on_the_right_is_part_of_the_margin_there() {
        let side = |more: &[u8]| {
            let s = read(&[&[0x22, 0xB0, 0xA0, 5, 0x25, 0xB0, 0xD0, 2][..], more].concat());
            (s.margin_right, s.gutter)
        };
        assert_eq!((side(&[]), side(&[0x2A, 0x32, 1])), ((72.0, 36.0), (108.0, 0.0)));
    }

    #[test]
    fn a_sections_direction_and_chapter_numbers_are_read() {
        let s = read(&[0x28, 0x32, 1, 0x33, 0x50, 1, 0, 0x01, 0x30, 2, 0x00, 0x30, 1, 0x12, 0x30, 0]);
        assert!(s.rtl);
        assert_eq!(s.text_direction, craft_wordmodel::props::TextDirection::Down);
        assert_eq!((s.chapter_style, s.chapter_sep, s.no_endnote), (Some(2), Some(ChapterSep::Period), Some(true)));
    }
}
