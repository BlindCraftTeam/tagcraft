//! Tables: the table sprms (sgc 5) carried by a row-end (TTP) mark's grpprl, and the
//! assembly of cell-ended paragraphs into [`Table`] blocks ([MS-DOC] §2.6.3, §2.4.3).

use std::sync::Arc;

use craft_wordmodel::Rgb;
use craft_wordmodel::para::{Anchor, FloatAlign, Paragraph};
use craft_wordmodel::props::{
    Align, Border, BorderStyle, Borders, CellProps, HeightRule, PropChange, RowProps, TableFloat, TableLook, TableProps, TextDirection, TextFrame, VAlign,
    VMerge,
};
use craft_wordmodel::table::{Cell, Row, Table};
use craft_wordmodel::{Block, Blocks, para_block};

use crate::fmt;
use crate::rmark::{self, PropRMark, Revisions};
use crate::sprm::{self, Prl};

// Paragraph sprms for table membership.
const P_IN_TABLE: u16 = 0x2416;
const P_TTP: u16 = 0x2417;
/// `sprmPItap`: table depth.
const P_ITAP: u16 = 0x6649;
/// TagCraft: `sprmPFInnerTableCell` and `sprmPFInnerTtp`: in a table inside another, the paragraph
/// ends a cell, and ends a row.
const P_INNER_CELL: u16 = 0x244B;
const P_INNER_TTP: u16 = 0x244C;

// Table sprms ([MS-DOC] §2.6.3).
const T_JC: u16 = 0x5400;
const T_JC_90: u16 = 0x548A;
const T_DXA_LEFT: u16 = 0x9601;
const T_DXA_GAP_HALF: u16 = 0x9602;
/// TagCraft: `sprmTWidthIndent`: how far in the table is, from Word 2000 on.
const T_WIDTH_INDENT: u16 = 0xF661;
/// TagCraft: `sprmTFBiDi` and `sprmTFBiDi90`: the table's first column is at its right.
const T_BIDI: u16 = 0x560B;
const T_BIDI_90: u16 = 0x5664;
const T_TABLE_HEADER: u16 = 0x3404;
const T_TABLE_BORDERS_80: u16 = 0xD605;
const T_ROW_HEIGHT: u16 = 0x9407;
const T_DEF_TABLE: u16 = 0xD608;
const T_DEF_TABLE_SHD_80: u16 = 0xD609;
/// `sprmTDefTableShd` / `Shd2nd` / `Shd3rd`: 10-byte `Shd`s for cells 0-21, 22-43, 44-62.
const T_DEF_TABLE_SHD: u16 = 0xD612;
const T_DEF_TABLE_SHD_2ND: u16 = 0xD616;
const T_DEF_TABLE_SHD_3RD: u16 = 0xD60C;
/// `sprmTDefTableShdRaw` / `Raw2nd` / `Raw3rd`: the same `Shd` arrays over the same cell
/// ranges, which Word 2007+ writes next to the above.
const T_DEF_TABLE_SHD_RAW: u16 = 0xD670;
const T_DEF_TABLE_SHD_RAW_2ND: u16 = 0xD671;
const T_DEF_TABLE_SHD_RAW_3RD: u16 = 0xD672;
const T_CANT_SPLIT_90: u16 = 0x3403;
const T_MERGE: u16 = 0x5624;
const T_VERT_MERGE: u16 = 0xD62B;
const T_VERT_ALIGN: u16 = 0xD62C;
const T_SET_SHD: u16 = 0xD62D;
const T_CANT_SPLIT: u16 = 0x3466;
/// `sprmTFKeepFollow`: the row is on the page of the next one.
const T_KEEP_FOLLOW: u16 = 0x3619;
const T_CELL_WIDTH: u16 = 0xD635;
// TagCraft: the rest of what a row says about its cells' borders and margins.
/// `sprmTTableBorders`: the table's borders as six 8-byte Brcs (Word 2000 and later).
const T_TABLE_BORDERS: u16 = 0xD613;
/// `sprmTBrcTopCv` and the three after it: the colour of each cell's top, left, bottom and right
/// border.
const T_BRC_TOP_CV: u16 = 0xD61A;
const T_BRC_RIGHT_CV: u16 = 0xD61D;
/// `sprmTSetBrc80` / `sprmTSetBrc`: one border for some sides of a range of cells.
const T_SET_BRC_80: u16 = 0xD620;
const T_SET_BRC: u16 = 0xD62F;
/// `sprmTCellPadding` / `sprmTCellPaddingDefault`: the margins of a range of cells, and of every
/// cell that has none of its own.
const T_CELL_PADDING: u16 = 0xD632;
/// `sprmTTextFlow`: which way the text of a range of cells runs.
const T_TEXT_FLOW: u16 = 0x7629;
const T_CELL_PADDING_DEFAULT: u16 = 0xD634;
/// `sprmTCellSpacingDefault`: the space round the row's cells.
const T_CELL_SPACING_DEFAULT: u16 = 0xD633;
/// `sprmTSetShd80`: the shading of a range of cells; and what a fast save records of a row changed
/// since: cells put in (`sprmTInsert`), taken out (`sprmTDelete`), made another width
/// (`sprmTDxaCol`) or split again (`sprmTSplit`).
const T_SET_SHD_80: u16 = 0x7627;
const T_INSERT: u16 = 0x7621;
const T_DELETE: u16 = 0x5622;
const T_DXA_COL: u16 = 0x7623;
const T_SPLIT: u16 = 0x5625;
/// `sprmTIstd` and `sprmTTlp`: the table's style, and which of the style's parts it shows.
const T_ISTD: u16 = 0x563A;
const T_TLP: u16 = 0x740A;
/// Where a table with text around it is (`sprmTPc`, `sprmTDxaAbs`, `sprmTDyaAbs`), how far the text
/// keeps from it, and whether another may lie over it.
const T_PC: u16 = 0x360D;
const T_DXA_ABS: u16 = 0x940E;
const T_DYA_ABS: u16 = 0x940F;
const T_DXA_FROM_TEXT: u16 = 0x9410;
const T_DYA_FROM_TEXT: u16 = 0x9411;
const T_DXA_FROM_TEXT_RIGHT: u16 = 0x941E;
const T_DYA_FROM_TEXT_BOTTOM: u16 = 0x941F;
const T_NO_OVERLAP: u16 = 0x3465;
/// `sprmTFCellNoWrap` and `sprmTCellFHideMark`, for a range of cells.
const T_NO_WRAP: u16 = 0xD639;
const T_HIDE_MARK: u16 = 0xD642;
const T_FIT_TEXT: u16 = 0xF636;

/// TagCraft: two cell edges this close (points) are one column edge. The choice of 0.4 points is
/// TagCraft's: rows of one table often differ by a twip or two where Word shows one line.
const SAME_EDGE: f32 = 0.4;

/// TagCraft: what a row's definition (`sprmTDefTable`) says of one cell (its TC80, [MS-DOC]
/// §2.9.310), with what the sprms after it change.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CellDef {
    /// The first cell of a set merged across, and a later cell of one.
    first_merged: bool,
    merged: bool,
    vmerge: VMerge,
    valign: Option<VAlign>,
    no_wrap: bool,
    /// Its paragraphs are made as wide as the cell.
    fit_text: bool,
    /// Which way the cell's text runs, and whether its empty last paragraph takes no room.
    flow: TextDirection,
    hide_mark: bool,
    /// Top, left, bottom, right: `None` where the cell says nothing (the table's border shows),
    /// a border with no line where it says there is none.
    sides: [Option<Border>; 4],
    /// Its lines from the top left and the top right corner to the one across.
    corners: [Option<Border>; 2],
}

/// Most grid columns we build from a `sprmTDefTable` (the model's own cap is 63; one more
/// edge is fine but merged rows can sum spans slightly over, so clamp when assembling).
const MAX_COLS: usize = 63;

/// What a paragraph mark says about its table context, from its PAPX.
#[derive(Clone, Default)]
pub(crate) struct RowInfo {
    pub(crate) in_table: bool,
    pub(crate) ttp: bool,
    /// The mark itself was 0x07 (a cell end), set by the walker.
    pub(crate) cell_mark: bool,
    /// Table depth from `sprmPItap`; 0 where the file doesn't say, as before Word 2000.
    pub(crate) depth: u32,
    /// Cell-edge positions (points) from `sprmTDefTable` — [MS-DOC] defines them per row,
    /// so each row keeps its own; ascending in well-formed rows, the first edge usually 0
    /// (the row origin). Rows without a `sprmTDefTable` keep this empty.
    pub(crate) edges: Vec<f32>,
    height: Option<f32>,
    height_rule: HeightRule,
    header: bool,
    cant_split: bool,
    keep_next: bool,
    align: Option<Align>,
    indent: Option<f32>,
    /// TagCraft: the table's first column is at its right.
    bidi: bool,
    borders: Option<Borders>,
    /// Horizontal merges: (itcFirst, itcLim) cell-index ranges.
    merges: Vec<(u8, u8)>,
    /// Per-cell overrides keyed by (pre-merge) cell index.
    vmerge: Vec<(u8, VMerge)>,
    /// Later entries win: the `Shd` arrays override the `Shd80` fallback before them, and an
    /// automatic `Shd` (`None`) clears it.
    shading: Vec<(u8, Option<Rgb>)>,
    widths: Vec<(u8, f32)>,
    width_pcts: Vec<(u8, f32)>,
    valign: Vec<(u8, VAlign)>,
    /// TagCraft: the text direction set after the cells' definitions.
    flow: Vec<(u8, TextDirection)>,
    fmt_rev: Option<u32>,
    old: Option<Box<RowInfo>>,
    /// TagCraft: each cell's definition, by (pre-merge) cell index.
    defs: Vec<CellDef>,
    /// TagCraft: half the gap between the text of neighbouring cells (`sprmTDxaGapHalf`), points:
    /// a cell's left and right margin where no padding says otherwise.
    gap_half: Option<f32>,
    /// TagCraft: the margins (top, left, bottom, right; points) of cells with none of their own,
    /// and cells' own.
    pad_default: [Option<f32>; 4],
    pads: Vec<(u8, [Option<f32>; 4])>,
    /// TagCraft: the table's style by its index, then by its id as the walker finds it, and which
    /// of its parts the table shows.
    pub(crate) istd: Option<u16>,
    pub(crate) style: Option<String>,
    pub(crate) look: Option<TableLook>,
    /// TagCraft: where the table is, if text runs around it.
    float: Option<TableFloat>,
    /// TagCraft: the space on each side of its cells, points, where they stand apart.
    spacing: Option<f32>,
}

/// Read the table context out of a paragraph mark's PAPX grpprl.
impl RowInfo {
    /// Does the mark belong to a table: inside one, ending a row, or ending a cell?
    pub(crate) fn is_table(&self) -> bool {
        self.in_table || self.ttp || self.cell_mark
    }

    /// TagCraft: what a table style's own formatting gives its tables.
    pub(crate) fn borders(&self) -> Option<Borders> {
        self.borders
    }
    pub(crate) fn indent(&self) -> Option<f32> {
        self.indent
    }
    pub(crate) fn default_margins(&self) -> Option<[f32; 4]> {
        let [top, left, bottom, right] = self.pad_default;
        self.pad_default.iter().any(Option::is_some).then(|| [top.unwrap_or(0.0), left.unwrap_or(5.4), bottom.unwrap_or(0.0), right.unwrap_or(5.4)])
    }

    /// TagCraft: the margins of the row's cells that have none of their own, if it says any.
    fn margins(&self) -> Option<[f32; 4]> {
        let [top, left, bottom, right] = self.pad_default;
        let side = self.gap_half.unwrap_or(5.4);
        let said = self.gap_half.is_some() || self.pad_default.iter().any(Option::is_some);
        said.then(|| [top.unwrap_or(0.0), left.unwrap_or(side), bottom.unwrap_or(0.0), right.unwrap_or(side)])
    }

    /// TagCraft: how deep in tables the paragraph is; 1 where the file doesn't say.
    fn level(&self) -> u32 {
        self.depth.max(1)
    }

    /// TagCraft: whether this row's table can be the one `other` is a row of ([MS-DOC] §2.4.3).
    fn same_table(&self, other: &RowInfo) -> bool {
        self.style == other.style && self.bidi == other.bidi && self.float == other.float
    }

    /// TagCraft: puts `count` cells of `width` points in before cell `first`.
    fn insert_cells(&mut self, first: usize, count: usize, width: f32) {
        let cells = self.edges.len().saturating_sub(1);
        let count = count.min(MAX_COLS.saturating_sub(cells));
        // Past the row's end the cells between are put in too.
        let first = first.min(cells);
        if self.edges.is_empty() {
            self.edges.push(0.0);
        }
        let Some(&at) = self.edges.get(first) else { return };
        for edge in self.edges.iter_mut().skip(first + 1) {
            *edge += width * count as f32;
        }
        self.edges.splice(first + 1..first + 1, (1..=count).map(|i| at + width * i as f32));
        if self.defs.len() >= first {
            self.defs.splice(first..first, std::iter::repeat_n(CellDef::default(), count));
        }
    }

    /// TagCraft: takes cells `a` up to `b` out of the row.
    fn delete_cells(&mut self, a: usize, b: usize) {
        let b = b.min(self.edges.len().saturating_sub(1));
        let (Some(from), Some(to)) = (self.edges.get(a).copied(), self.edges.get(b).copied()) else { return };
        if a >= b {
            return;
        }
        self.edges.drain(a + 1..=b);
        for edge in self.edges.iter_mut().skip(a + 1) {
            *edge -= to - from;
        }
        let defs = self.defs.len();
        self.defs.drain(a.min(defs)..b.min(defs));
    }

    /// TagCraft: makes each of cells `a` up to `b` `width` points wide; the cells after them move.
    fn size_cells(&mut self, a: usize, b: usize, width: f32) {
        for c in a..b.min(self.edges.len().saturating_sub(1)) {
            let (Some(from), Some(to)) = (self.edges.get(c).copied(), self.edges.get(c + 1).copied()) else { return };
            let moved = from + width - to;
            for edge in self.edges.iter_mut().skip(c + 1) {
                *edge += moved;
            }
        }
    }
}

/// Set cell `c`'s override to `v`, replacing an earlier one: one slot per cell, however often
/// a PAPX repeats the sprm, so a shared PAPX can't pile up copies on every paragraph mark.
fn set<T>(slots: &mut Vec<(u8, T)>, c: u8, v: T) {
    match slots.iter_mut().find(|(k, _)| *k == c) {
        Some(slot) => slot.1 = v,
        None => slots.push((c, v)),
    }
}

/// TagCraft: each paragraph right in this cell is made as wide as the cell.
fn fill_cell(blocks: &mut Blocks) {
    use word_shapes::letters::{Fit, Letters};
    for (id, block) in (0..).zip(blocks.iter_mut()) {
        let Block::Para(p) = std::sync::Arc::make_mut(block) else { continue };
        for run in &mut p.runs {
            let letters = Letters::take(&mut run.props.lang_bidi);
            run.props.lang_bidi = Letters { fit: Some(Fit { width: 0, id: Some(id) }), ..letters }.keep(run.props.lang_bidi.take());
        }
    }
}

#[cfg(test)]
mod row_change_tests {
    use super::*;

    /// A row of three 50 point cells, with what `more` says of it after.
    fn row(more: &[u8]) -> RowInfo {
        let mut papx = vec![0x08, 0xD6];
        papx.extend_from_slice(&(1u16 + 1 + 8 + 60).to_le_bytes());
        papx.push(3);
        for edge in [0i16, 1000, 2000, 3000] {
            papx.extend_from_slice(&edge.to_le_bytes());
        }
        papx.extend_from_slice(&[0; 60]);
        papx.extend_from_slice(more);
        decode(&papx)
    }

    #[test]
    fn cells_put_in_taken_out_and_sized_move_the_ones_after_them() {
        assert_eq!(row(&[]).edges, [0.0, 50.0, 100.0, 150.0]);
        // one cell of 10 points before the second
        let put_in = row(&[0x21, 0x76, 1, 1, 200, 0]);
        assert_eq!((put_in.edges, put_in.defs.len()), (vec![0.0, 50.0, 60.0, 110.0, 160.0], 4));
        let taken_out = row(&[0x22, 0x56, 0, 2]);
        assert_eq!((taken_out.edges, taken_out.defs.len()), (vec![0.0, 50.0], 1));
        assert_eq!(row(&[0x23, 0x76, 0, 2, 200, 0]).edges, [0.0, 10.0, 20.0, 70.0]);
        assert_eq!(row(&[0x22, 0x56, 2, 9]).edges, [0.0, 50.0, 100.0]);
        assert_eq!(row(&[0x22, 0x56, 9, 12]).edges.len(), 4);
    }

    #[test]
    fn a_split_undoes_the_merges_inside_it() {
        assert_eq!(row(&[0x24, 0x56, 0, 2]).merges, [(0, 2)]);
        assert!(row(&[0x24, 0x56, 0, 2, 0x25, 0x56, 0, 2]).merges.is_empty());
    }
}

#[cfg(test)]
pub(crate) fn decode(papx: &[u8]) -> RowInfo {
    decode_with_revs(papx, None)
}

pub(crate) fn decode_with_revs(papx: &[u8], revs: Option<&Revisions>) -> RowInfo {
    let mut r = RowInfo::default();
    let mut gap_half: Option<i16> = None;
    let mut width_indent = None;
    // TagCraft: a row's start given before its cells are.
    let mut start_first = false;
    let mut place = Place::default();
    let mut physical_align = false;
    let mut dxa_left: Option<i16> = None;
    let mut old_snap: Option<Box<RowInfo>> = None;
    let mut prop_rmark = PropRMark::default();
    for prl in sprm::iter(papx) {
        // The membership sprms are paragraph sprms (sgc 1); the rest here are table sprms
        // (sgc 5), so match opcodes directly.
        match prl.op {
            rmark::T_WALL => {
                old_snap = if rmark::wall_on(prl.operand) {
                    let mut snap = r.clone();
                    if let Some(l) = dxa_left {
                        let gap = gap_half.unwrap_or(0) as f32 / 20.0;
                        snap.indent = Some(((l as f32 / 20.0) - gap).clamp(-1584.0, 1584.0));
                    }
                    Some(Box::new(snap))
                } else {
                    None
                };
            }
            rmark::T_PROP_RMARK => prop_rmark.apply(prl.operand),
            P_IN_TABLE => r.in_table = prl.operand.first().copied().unwrap_or(0) != 0,
            P_TTP => r.ttp = prl.operand.first().copied().unwrap_or(0) != 0,
            P_ITAP => r.depth = i32_of(&prl).unwrap_or(0).max(0) as u32,
            T_DEF_TABLE => {
                r.edges = def_table_edges(prl.operand);
                r.defs = def_table_cells(prl.operand);
            }
            T_TABLE_BORDERS => {
                let b = |i: usize| prl.operand.get(1 + i * 8..9 + i * 8).and_then(fmt::brc_bytes);
                r.borders = Some(Borders { top: b(0), left: b(1), bottom: b(2), right: b(3), between: b(4), inside_v: b(5) });
            }
            T_SET_BRC_80 | T_SET_BRC => {
                if let [_, a, b, sides, rest @ ..] = prl.operand {
                    let border = if prl.op == T_SET_BRC { fmt::brc_bytes(rest) } else { fmt::brc80(rest) };
                    if let Some(border) = border {
                        for c in usize::from(*a)..usize::from(*b).min(MAX_COLS) {
                            let def = def_of(&mut r.defs, c);
                            for (side, slot) in def.sides.iter_mut().chain(&mut def.corners).enumerate() {
                                if sides & (1 << side) != 0 {
                                    *slot = Some(border);
                                }
                            }
                        }
                    }
                }
            }
            T_CELL_SPACING_DEFAULT => {
                // cb, itcFirst, itcLim, the sides, the unit (3: twips), the width
                if let [_, _, _, _, unit, w0, w1, ..] = prl.operand {
                    r.spacing = (*unit == 3).then(|| (f32::from(u16::from_le_bytes([*w0, *w1])) / 20.0).min(72.0));
                }
            }
            T_BRC_TOP_CV..=T_BRC_RIGHT_CV => {
                let side = usize::from(prl.op - T_BRC_TOP_CV);
                let colours = prl.operand.get(1..).unwrap_or(&[]);
                for (c, cv) in colours.as_chunks::<4>().0.iter().take(MAX_COLS).enumerate() {
                    // a border with a line takes the colour; automatic (0xFF in the last byte) is none
                    if let Some(Some(b)) = r.defs.get_mut(c).map(|d| d.sides[side].as_mut())
                        && b.style != BorderStyle::None
                    {
                        b.color = (cv[3] != 0xFF).then_some(Rgb(cv[0], cv[1], cv[2]));
                    }
                }
            }
            T_CELL_PADDING | T_CELL_PADDING_DEFAULT => {
                // cb, itcFirst, itcLim, the sides (top, left, bottom, right bits), the unit (3: twips), the width
                if let [_, a, b, sides, 3, w0, w1, ..] = prl.operand {
                    let w = (f32::from(i16::from_le_bytes([*w0, *w1])) / 20.0).clamp(0.0, 1584.0);
                    let put = |pad: &mut [Option<f32>; 4]| {
                        for (side, slot) in pad.iter_mut().enumerate() {
                            if sides & (1 << side) != 0 {
                                *slot = Some(w);
                            }
                        }
                    };
                    if prl.op == T_CELL_PADDING_DEFAULT {
                        put(&mut r.pad_default);
                    } else {
                        for c in *a..(*b).min(MAX_COLS as u8) {
                            match r.pads.iter_mut().find(|(k, _)| *k == c) {
                                Some(slot) => put(&mut slot.1),
                                None => {
                                    let mut pad = [None; 4];
                                    put(&mut pad);
                                    r.pads.push((c, pad));
                                }
                            }
                        }
                    }
                }
            }
            T_TABLE_HEADER => r.header = prl.operand.first().copied().unwrap_or(0) != 0,
            T_CANT_SPLIT | T_CANT_SPLIT_90 => r.cant_split = prl.operand.first().copied().unwrap_or(0) != 0,
            T_KEEP_FOLLOW => r.keep_next = prl.operand.first().copied().unwrap_or(0) != 0,
            T_ROW_HEIGHT => {
                if let Some(v) = s16(&prl) {
                    if v < 0 {
                        r.height_rule = HeightRule::Exact;
                        r.height = Some((-(v as f32) / 20.0).clamp(0.0, 1584.0));
                    } else {
                        r.height_rule = HeightRule::AtLeast;
                        r.height = Some((v as f32 / 20.0).clamp(0.0, 1584.0));
                    }
                }
            }
            T_JC | T_JC_90 => {
                r.align = match u16_of(&prl).unwrap_or(0) {
                    1 => Some(Align::Center),
                    2 => Some(Align::Right),
                    _ => Some(Align::Left),
                };
                physical_align = prl.op == T_JC;
            }
            T_DXA_LEFT => {
                dxa_left = s16(&prl);
                start_first = r.edges.is_empty();
                // TagCraft: it moves the row there, half the gap between cells further out.
                if let (Some(to), Some(&from)) = (dxa_left, r.edges.first()) {
                    let by = (f32::from(to) - f32::from(gap_half.unwrap_or(0))) / 20.0 - from;
                    r.edges.iter_mut().for_each(|x| *x += by);
                }
            }
            // TagCraft: 3 means twips.
            T_WIDTH_INDENT => {
                if let [3, w0, w1, ..] = prl.operand {
                    width_indent = Some(f32::from(i16::from_le_bytes([*w0, *w1])) / 20.0);
                }
            }
            T_BIDI | T_BIDI_90 => r.bidi = u16_of(&prl).unwrap_or(0) != 0,
            P_INNER_CELL => r.cell_mark |= prl.operand.first().is_some_and(|&v| v != 0),
            P_INNER_TTP => {
                if prl.operand.first().is_some_and(|&v| v != 0) {
                    (r.cell_mark, r.ttp) = (true, true);
                }
            }
            T_ISTD => r.istd = u16_of(&prl),
            T_TLP => {
                if let [_, _, a, b, ..] = prl.operand {
                    let on = |bit: u16| u16::from_le_bytes([*a, *b]) & (1 << bit) != 0;
                    r.look = Some(TableLook {
                        header_row: on(5),
                        total_row: on(6),
                        first_column: on(7),
                        last_column: on(8),
                        banded_rows: !on(9),
                        banded_columns: !on(10),
                    });
                }
            }
            T_PC | T_DXA_ABS | T_DYA_ABS | T_DXA_FROM_TEXT | T_DYA_FROM_TEXT | T_DXA_FROM_TEXT_RIGHT | T_DYA_FROM_TEXT_BOTTOM | T_NO_OVERLAP => {
                place.apply(&prl);
            }
            T_NO_WRAP | T_HIDE_MARK => {
                if let [_, a, b, on, ..] = prl.operand {
                    for c in usize::from(*a)..usize::from(*b).min(MAX_COLS) {
                        let def = def_of(&mut r.defs, c);
                        *(if prl.op == T_NO_WRAP { &mut def.no_wrap } else { &mut def.hide_mark }) = *on != 0;
                    }
                }
            }
            T_FIT_TEXT => {
                if let [a, b, on, ..] = prl.operand {
                    for c in usize::from(*a)..usize::from(*b).min(MAX_COLS) {
                        def_of(&mut r.defs, c).fit_text = *on != 0;
                    }
                }
            }
            T_DXA_GAP_HALF => gap_half = s16(&prl),
            T_TABLE_BORDERS_80 => r.borders = table_borders(prl.operand),
            T_MERGE => {
                // Rows apply only the first MAX_COLS merges.
                if let [a, b, ..] = prl.operand
                    && b > a
                    && r.merges.len() < MAX_COLS
                {
                    r.merges.push((*a, *b));
                }
            }
            T_VERT_MERGE => {
                // cb, itc, flag: 1 = continues the merge from above, 3 = restarts it.
                if let [_, itc, flag, ..] = prl.operand {
                    let m = match flag {
                        3 => VMerge::Restart,
                        1 => VMerge::Continue,
                        _ => VMerge::None,
                    };
                    // The first override for a cell wins.
                    if m != VMerge::None && !r.vmerge.iter().any(|(k, _)| k == itc) {
                        r.vmerge.push((*itc, m));
                    }
                }
            }
            T_SET_SHD => {
                if let Some(rgb) = prl.operand.get(3..).and_then(fmt::shd_rgb)
                    && let [a, b, ..] = prl.operand.get(1..3).unwrap_or(&[])
                {
                    for c in *a..(*b).min(MAX_COLS as u8) {
                        set(&mut r.shading, c, Some(rgb));
                    }
                }
            }
            T_DEF_TABLE_SHD_80 => {
                let cells = prl.operand.get(1..).unwrap_or(&[]);
                for (i, b) in cells.as_chunks::<2>().0.iter().take(MAX_COLS).enumerate() {
                    if let Some(rgb) = fmt::shd80_rgb(b) {
                        set(&mut r.shading, i as u8, Some(rgb));
                    }
                }
            }
            T_DEF_TABLE_SHD | T_DEF_TABLE_SHD_RAW | T_DEF_TABLE_SHD_2ND | T_DEF_TABLE_SHD_RAW_2ND | T_DEF_TABLE_SHD_3RD | T_DEF_TABLE_SHD_RAW_3RD => {
                // Each array covers its own cell range (0-21, 22-43, 44-62); extra entries
                // are ignored so an over-long array can't override the next range.
                let (first, lim) = match prl.op {
                    T_DEF_TABLE_SHD_2ND | T_DEF_TABLE_SHD_RAW_2ND => (22, 44),
                    T_DEF_TABLE_SHD_3RD | T_DEF_TABLE_SHD_RAW_3RD => (44, MAX_COLS),
                    _ => (0, 22),
                };
                let cells = prl.operand.get(1..).unwrap_or(&[]);
                let raw = matches!(prl.op, T_DEF_TABLE_SHD_RAW | T_DEF_TABLE_SHD_RAW_2ND | T_DEF_TABLE_SHD_RAW_3RD);
                for (i, b) in cells.as_chunks::<10>().0.iter().take(lim - first).enumerate() {
                    // In the Raw arrays a nil Shd (ipat 0xFFFF) means "as the table style
                    // shades it", so it leaves any earlier fill alone.
                    if raw && b.get(8..10) == Some(&[0xFF, 0xFF]) {
                        continue;
                    }
                    set(&mut r.shading, (first + i) as u8, fmt::shd_rgb(b));
                }
            }
            T_CELL_WIDTH => {
                // Operand: cb (1 byte), itcFirst (1 byte), itcLim (1 byte), ftsWidth (1 byte), wWidth (2 bytes).
                // [MS-DOC] §2.9.290 sprmTCellWidth (0xD635).
                // ftsWidth: 3 = twips (dxa), 2 = percentage (50ths of a percent).
                if let [_, a, b, fts, w0, w1, ..] = prl.operand {
                    if *fts == 3 {
                        let w = (i16::from_le_bytes([*w0, *w1]) as f32 / 20.0).clamp(0.0, 1584.0);
                        for c in *a..(*b).min(MAX_COLS as u8) {
                            set(&mut r.widths, c, w);
                        }
                    } else if *fts == 2 {
                        let pct = (u16::from_le_bytes([*w0, *w1]) as f32 / 50.0).clamp(0.0, 100.0);
                        for c in *a..(*b).min(MAX_COLS as u8) {
                            set(&mut r.width_pcts, c, pct);
                        }
                    }
                }
            }
            T_VERT_ALIGN => {
                if let [_, a, b, va, ..] = prl.operand {
                    let v = match va {
                        1 => VAlign::Center,
                        2 => VAlign::Bottom,
                        _ => VAlign::Top,
                    };
                    for c in *a..(*b).min(MAX_COLS as u8) {
                        set(&mut r.valign, c, v);
                    }
                }
            }
            // TagCraft
            T_SET_SHD_80 => {
                if let [a, b, shd @ ..] = prl.operand {
                    for c in *a..(*b).min(MAX_COLS as u8) {
                        set(&mut r.shading, c, fmt::shd80_rgb(shd));
                    }
                }
            }
            T_INSERT => {
                if let [first, count, w0, w1, ..] = prl.operand {
                    r.insert_cells(usize::from(*first), usize::from(*count), f32::from(u16::from_le_bytes([*w0, *w1])) / 20.0);
                }
            }
            T_DELETE => {
                if let [a, b, ..] = prl.operand {
                    r.delete_cells(usize::from(*a), usize::from(*b));
                }
            }
            T_DXA_COL => {
                if let [a, b, w0, w1, ..] = prl.operand {
                    r.size_cells(usize::from(*a), usize::from(*b), f32::from(u16::from_le_bytes([*w0, *w1])) / 20.0);
                }
            }
            T_SPLIT => {
                if let [a, b, ..] = prl.operand {
                    r.merges.retain(|(first, lim)| *first < *a || *lim > *b);
                    for def in r.defs.iter_mut().take(usize::from(*b)).skip(usize::from(*a)) {
                        (def.first_merged, def.merged) = (false, false);
                    }
                }
            }
            T_TEXT_FLOW => {
                if let [a, b, f0, f1, ..] = prl.operand {
                    let flow = text_flow(u16::from_le_bytes([*f0, *f1]));
                    for c in *a..(*b).min(MAX_COLS as u8) {
                        set(&mut r.flow, c, flow);
                    }
                }
            }
            _ => {}
        }
    }
    // The table indent is the row origin minus half the cell gap.
    if let Some(l) = dxa_left {
        let gap = gap_half.unwrap_or(0) as f32 / 20.0;
        r.indent = Some(((l as f32 / 20.0) - gap).clamp(-1584.0, 1584.0));
    }
    if let Some(l) = dxa_left.filter(|_| start_first) {
        let by = (f32::from(l) - f32::from(gap_half.unwrap_or(0))) / 20.0;
        r.edges.iter_mut().for_each(|x| *x += by);
    }
    r.float = place.float();
    // The older code names a side of the page; the model means the line's start and end.
    if r.bidi && physical_align {
        r.align = match r.align {
            Some(Align::Left) => Some(Align::Right),
            Some(Align::Right) => Some(Align::Left),
            other => other,
        };
    }
    r.indent = width_indent.map(|w| w.clamp(-1584.0, 1584.0)).or(r.indent);
    r.gap_half = gap_half.map(|g| (f32::from(g) / 20.0).clamp(0.0, 1584.0));
    if r.is_table()
        && let Some(snap) = old_snap
        && let Some(revs) = revs
        && let Some(rev) = prop_rmark.revision(revs)
    {
        r.fmt_rev = Some(rev);
        r.old = Some(snap);
    }
    r
}

/// TagCraft: what a row says of its table's place, where text runs around it.
#[derive(Default)]
struct Place {
    pc: u8,
    x: i16,
    y: i16,
    float: TableFloat,
    no_overlap: bool,
}

impl Place {
    fn apply(&mut self, prl: &Prl<'_>) {
        let v = s16(prl).unwrap_or(0);
        let distance = (f32::from(v) / 20.0).clamp(0.0, 1584.0);
        let [left, top, right, bottom] = &mut self.float.dist;
        match prl.op {
            T_PC => self.pc = prl.operand.first().copied().unwrap_or(0),
            T_DXA_ABS => self.x = v,
            T_DYA_ABS => self.y = v,
            T_DXA_FROM_TEXT => *left = distance,
            T_DYA_FROM_TEXT => *top = distance,
            T_DXA_FROM_TEXT_RIGHT => *right = distance,
            T_DYA_FROM_TEXT_BOTTOM => *bottom = distance,
            _ => self.no_overlap = prl.operand.first().is_some_and(|&v| v != 0),
        }
    }

    /// Its place, unless it is in the text. A place is a distance (stored a twip more than it is),
    /// or one of the values below zero that stand for a side or the middle.
    fn float(self) -> Option<TableFloat> {
        if self.pc >> 4 == 0 && self.x == 0 && self.y == 0 {
            return None;
        }
        let points = |v: i16| f32::from(v - i16::from(v > 0)) / 20.0;
        let h_align = match self.x {
            -4 => Some("center"),
            -8 => Some("right"),
            -12 => Some("inside"),
            -16 => Some("outside"),
            _ => None,
        };
        let v_align = match self.y {
            -4 => Some("top"),
            -8 => Some("center"),
            -12 => Some("bottom"),
            -16 => Some("inside"),
            -20 => Some("outside"),
            _ => None,
        };
        Some(TableFloat {
            h_rel: match (self.pc >> 6) & 3 {
                1 => Anchor::Margin,
                2 => Anchor::Page,
                _ => Anchor::Column,
            },
            v_rel: match (self.pc >> 4) & 3 {
                0 => Anchor::Margin,
                1 => Anchor::Page,
                _ => Anchor::Paragraph,
            },
            x: if h_align.is_none() { points(self.x) } else { 0.0 },
            y: if v_align.is_none() { points(self.y) } else { 0.0 },
            h_align: h_align.and_then(FloatAlign::from_ooxml),
            v_align: v_align.and_then(FloatAlign::from_ooxml),
            overlap: !self.no_overlap,
            ..self.float
        })
    }
}

/// TagCraft: the place of a frame, for a table in one: how Word 97 has text run around a table.
fn place_of_frame(f: &TextFrame) -> TableFloat {
    let align = |a: &Option<String>| a.as_deref().and_then(FloatAlign::from_ooxml);
    TableFloat {
        h_rel: match f.h_anchor.as_str() {
            "margin" => Anchor::Margin,
            "page" => Anchor::Page,
            _ => Anchor::Column,
        },
        v_rel: match f.v_anchor.as_str() {
            "margin" => Anchor::Margin,
            "page" => Anchor::Page,
            _ => Anchor::Paragraph,
        },
        x: f.x,
        y: f.y,
        h_align: align(&f.x_align),
        v_align: align(&f.y_align),
        dist: [f.h_space, f.v_space, f.h_space, f.v_space],
        overlap: true,
    }
}

/// TagCraft: whether two places are the same, a twip apart at most.
fn same_place(a: &TableFloat, b: &TableFloat) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 0.08;
    (a.h_rel, a.v_rel, a.h_align, a.v_align) == (b.h_rel, b.v_rel, b.h_align, b.v_align)
        && (a.h_align.is_some() || near(a.x, b.x))
        && (a.v_align.is_some() || near(a.y, b.y))
}

/// A finished paragraph plus the bookkeeping the block assembly needs.
pub(crate) struct ParaOut {
    pub(crate) para: Paragraph,
    /// CP just past the terminating mark.
    pub(crate) end_cp: u32,
    /// Table context from the mark's PAPX; `None` for a paragraph outside a table.
    pub(crate) row: Option<Box<RowInfo>>,
}

/// Group consecutive in-table paragraphs into [`Table`] blocks; the rest pass through.
/// Rows that never close degrade to paragraphs so no text is lost.
pub(crate) fn assemble(paras: Vec<ParaOut>) -> Blocks {
    assemble_at(paras, 1)
}

/// TagCraft: deeper than this a table's text goes into the cell around it.
const MAX_DEPTH: u32 = 16;

/// TagCraft: a paragraph after `blocks`, with the dropped capital before it as its first letter.
fn push_para(blocks: &mut Blocks, para: Paragraph) {
    let letter = blocks.last().and_then(|b| b.as_para()).filter(|prev| word_shapes::capital::starts(prev, &para)).cloned();
    match letter {
        Some(letter) => {
            blocks.pop();
            blocks.push(para_block(word_shapes::capital::joined(letter, para)));
        }
        None => blocks.push(para_block(para)),
    }
}

/// TagCraft: the blocks of paragraphs in tables `level` deep, with the tables inside their cells.
fn assemble_at(paras: Vec<ParaOut>, level: u32) -> Blocks {
    let mut out: Blocks = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    let mut cells: Vec<Cell> = Vec::new();
    let mut cell: Blocks = Vec::new();
    let mut grid: Vec<f32> = Vec::new();
    // TagCraft: where each row's cells start and end across the page, for [`fit_grid`].
    let mut extents: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut props = TableProps::default();
    let mut tbl_rev: Option<u32> = None;
    let mut old_borders: Option<Option<Borders>> = None;
    let mut old_align: Option<Option<Align>> = None;
    let mut old_indent: Option<Option<f32>> = None;
    let mut open = false;
    // TagCraft: the last row, to tell where one table ends and another starts right after it.
    let mut last_row: Option<Box<RowInfo>> = None;

    fn flush_cell(cells: &mut Vec<Cell>, cell: &mut Blocks) {
        let mut blocks = std::mem::take(cell);
        if blocks.is_empty() {
            blocks.push(para_block(Paragraph::new()));
        }
        cells.push(Cell { props: CellProps { span: 1, ..Default::default() }, blocks, controls: Default::default() });
    }
    fn apply_cell_props(props: &mut CellProps, i: u8, info: &RowInfo) {
        // TagCraft: what the row's definition says of the cell; the sprms below override it.
        if let Some(def) = info.defs.get(usize::from(i)) {
            props.vmerge = def.vmerge;
            props.valign = def.valign;
            props.no_wrap = def.no_wrap;
            props.text_direction = def.flow;
            props.hide_mark = def.hide_mark;
            if def.sides.iter().chain(&def.corners).any(Option::is_some) {
                let ([top, left, bottom, right], [between, inside_v]) = (def.sides, def.corners);
                // a cell has no inside borders: the layout looks there for its lines from corner to corner
                props.borders = Some(Borders { top, left, bottom, right, between, inside_v });
            }
        }
        if let Some((_, pad)) = info.pads.iter().find(|(k, _)| *k == i) {
            props.partial_margins = Some(*pad);
        }
        if let Some((_, m)) = info.vmerge.iter().find(|(k, _)| *k == i) {
            props.vmerge = *m;
        }
        // cells that stand apart are narrower than their columns, which the row's edges give
        if let Some((_, w)) = info.widths.iter().rfind(|(k, _)| *k == i).filter(|_| info.spacing.is_none() || info.edges.is_empty()) {
            props.width = Some(*w);
        }
        if let Some((_, pct)) = info.width_pcts.iter().rfind(|(k, _)| *k == i) {
            props.width_pct = Some(*pct);
        }
        if let Some((_, s)) = info.shading.iter().rfind(|(k, _)| *k == i) {
            props.shading = *s;
        }
        if let Some((_, v)) = info.valign.iter().rfind(|(k, _)| *k == i) {
            props.valign = Some(*v);
        }
        if let Some((_, flow)) = info.flow.iter().rfind(|(k, _)| *k == i) {
            props.text_direction = *flow;
        }
    }
    fn row_props_of(info: &RowInfo) -> RowProps {
        // The model has no place for the space round cells: the layout looks for it here, as the
        // space before a table that a row can't have (`wordcraft_layout::table::cell_spacing`).
        let exceptions = info.spacing.map(|_| Box::new(TableProps { space_before: info.spacing, ..Default::default() }));
        RowProps { height: info.height, height_rule: info.height_rule, header: info.header, cant_split: info.cant_split, exceptions, ..Default::default() }
    }
    fn finalize_table_change(
        props: &mut TableProps,
        tbl_rev: Option<u32>,
        old_borders: Option<Option<Borders>>,
        old_align: Option<Option<Align>>,
        old_indent: Option<Option<f32>>,
    ) {
        if let Some(rev) = tbl_rev {
            let mut old_tp = props.clone();
            old_tp.fmt_change = None;
            if let Some(b) = old_borders {
                old_tp.borders = b;
            }
            if let Some(a) = old_align {
                old_tp.align = a;
            }
            if let Some(ind) = old_indent {
                old_tp.indent = ind;
            }
            props.fmt_change = PropChange::boxed(rev, old_tp);
        }
    }
    fn edge_width(edges: &[f32], idx: u8) -> Option<f32> {
        edges.windows(2).nth(idx as usize).map(|w| (w[1] - w[0]).max(0.0))
    }
    /// TagCraft: the row, and where each of its cells starts and ends across the page (points,
    /// from the row's own cell edges; as far as the row gives edges for its cells).
    fn build_row(mut cells: Vec<Cell>, info: &RowInfo) -> (Row, Vec<(f32, f32)>) {
        // Which of the row's (pre-merge) cells each cell is made of.
        let mut made_of: Vec<(usize, usize)> = (0..cells.len()).map(|i| (i, i + 1)).collect();
        // Per-cell overrides first (sprm cell indices count pre-merge cells), then merges.
        for (i, c) in cells.iter_mut().enumerate() {
            let idx = i as u8;
            apply_cell_props(&mut c.props, idx, info);
            if info.defs.get(i).is_some_and(|d| d.fit_text) {
                fill_cell(&mut c.blocks);
            }
            if let (Some(rev), Some(old_info)) = (info.fmt_rev, info.old.as_deref()) {
                let mut old_props = CellProps { span: 1, ..Default::default() };
                apply_cell_props(&mut old_props, idx, old_info);
                if let Some(&(a, b)) = old_info.merges.iter().take(MAX_COLS).find(|&&(a, b)| a == idx && b > a) {
                    old_props.span = (u32::from(b - a)).min(63);
                }
                let mut new_compare = c.props.clone();
                if let Some(&(a, b)) = info.merges.iter().take(MAX_COLS).find(|&&(a, b)| a == idx && b > a) {
                    new_compare.span = (u32::from(b - a)).min(63);
                }
                let old_override = old_props.width.is_some();
                let new_override = new_compare.width.is_some();
                let old_resolved = old_props.width.or_else(|| edge_width(&old_info.edges, idx));
                let new_resolved = new_compare.width.or_else(|| edge_width(&info.edges, idx));
                let width_differs = old_override != new_override || old_resolved != new_resolved;
                if width_differs {
                    old_props.width = old_resolved;
                    if !old_override && !new_override {
                        new_compare.width = new_resolved;
                    }
                }
                if width_differs || old_props != new_compare {
                    c.props.fmt_change = PropChange::boxed(rev, old_props);
                }
            }
        }
        // TagCraft: merges the row's definition marks on its cells, where no sprm names any; and
        // the merges are made from the last to the first, so that one doesn't move the cells of
        // the next.
        let mut merges: Vec<(u8, u8)> = info.merges.iter().take(MAX_COLS).copied().collect();
        if merges.is_empty() {
            merges = def_merges(&info.defs, cells.len());
        }
        merges.sort_by_key(|(a, _)| std::cmp::Reverse(*a));
        merges.dedup_by_key(|(a, _)| *a);
        let mut done_from = usize::MAX;
        for &(a, b) in &merges {
            let a = a as usize;
            let b = (b as usize).min(cells.len()).min(done_from);
            if a < b && b <= cells.len() && b - a > 1 {
                let removed: Vec<Cell> = cells.drain(a + 1..b).collect();
                made_of.drain(a + 1..b);
                if let Some(range) = made_of.get_mut(a) {
                    range.1 = b;
                }
                done_from = a;
                if let Some(first) = cells.get_mut(a) {
                    first.props.span = ((b - a) as u32).min(63);
                    for c in removed {
                        first.blocks.extend(c.blocks.into_iter().filter(|x| x.as_para().is_none_or(|p| !p.is_empty())));
                    }
                    if first.blocks.len() > 1 && first.blocks.first().and_then(|x| x.as_para()).is_some_and(Paragraph::is_empty) {
                        first.blocks.remove(0);
                    }
                }
            }
        }
        let mut row_props = row_props_of(info);
        // The layout looks for it where Word does, in the row's first paragraph.
        if info.keep_next
            && let Some(Block::Para(first)) = cells.first_mut().and_then(|c| c.blocks.iter_mut().next()).map(Arc::make_mut)
        {
            first.props.keep_next = Some(true);
        }
        if let (Some(rev), Some(old_info)) = (info.fmt_rev, info.old.as_deref()) {
            let old_rp = row_props_of(old_info);
            if old_rp != row_props {
                row_props.fmt_change = PropChange::boxed(rev, old_rp);
            }
        }
        let extents: Vec<(f32, f32)> = made_of.iter().map_while(|(a, b)| Some((*info.edges.get(*a)?, *info.edges.get(*b)?))).collect();
        (Row { props: row_props, cells, controls: Default::default() }, extents)
    }
    #[allow(clippy::too_many_arguments)]
    fn flush_table(
        out: &mut Blocks,
        rows: &mut Vec<Row>,
        extents: &mut Vec<Vec<(f32, f32)>>,
        cells: &mut Vec<Cell>,
        cell: &mut Blocks,
        grid: &[f32],
        props: &TableProps,
    ) {
        let mut extents = std::mem::take(extents);
        let mut stray_row = false;
        if !cells.is_empty() || !cell.is_empty() {
            flush_cell(cells, cell);
            // A stray trailing row (no TTP of its own): size its cells from the grid.
            let (mut stray, _) = build_row(std::mem::take(cells), &RowInfo::default());
            for (i, c) in stray.cells.iter_mut().enumerate() {
                if c.props.width.is_none() && c.props.span == 1 {
                    c.props.width = grid.get(i).copied();
                }
            }
            rows.push(stray);
            extents.push(Vec::new());
            // Rows before it that say where their cells are say it for this one too ([`mend_rows`]).
            stray_row = extents.iter().all(Vec::is_empty);
        }
        if rows.is_empty() {
            return;
        }
        // TagCraft: the table's columns are the edges of all its rows' cells; each cell spans the
        // columns between its own two edges. The columns stay as the file gives them.
        let mut props = props.clone();
        if !stray_row {
            mend_rows(rows, &mut extents);
            line_up(&mut extents, props.align);
            // Where the first of the rows' edges is says where the table is, whatever else the file
            // says. The layout sets it out by the first cell's own left margin.
            let left = extents.iter().filter_map(|row| row.first()).map(|(a, _)| *a).filter(|a| a.is_finite()).min_by(f32::total_cmp);
            let first = rows.first().and_then(|row| row.cells.first());
            if let (Some(left), Some(cell)) = (left, first)
                && !props.bidi_visual
                && !matches!(props.align, Some(Align::Center | Align::Right))
            {
                let margins = props.cell_margins.unwrap_or([0.0, 5.4, 0.0, 5.4]);
                let apart = rows.first().and_then(|row| row.props.exceptions.as_ref()?.space_before).unwrap_or(0.0);
                props.indent = Some((left + 2.0 * apart + cell.props.resolved_margins(margins)[1]).clamp(-1584.0, 1584.0));
            }
        }
        let fitted = if stray_row { None } else { fit_grid(rows, &extents) };
        let grid = match &fitted {
            Some(columns) => {
                props.fixed = true;
                columns.as_slice()
            }
            None => grid,
        };
        let props = &props;
        out.push(Arc::new(Block::Table(Table { props: props.clone(), grid: grid.to_vec(), rows: std::mem::take(rows), controls: Default::default() })));
        rows.clear();
    }

    // TagCraft: the frame the table being put together is in.
    let mut framed: Option<TextFrame> = None;
    let mut paras = paras.into_iter().peekable();
    while let Some(mut p) = paras.next() {
        // TagCraft: a table inside this one's cell. Its marks are its own; the cell goes on after it.
        let deeper = |p: &ParaOut| p.row.as_ref().is_some_and(|r| r.level() > level);
        if level < MAX_DEPTH && deeper(&p) {
            let mut inner = vec![p];
            while let Some(next) = paras.next_if(&deeper) {
                inner.push(next);
            }
            open = true;
            cell.extend(assemble_at(inner, level + 1));
            continue;
        }
        let Some(info) = p.row.take() else {
            if open {
                finalize_table_change(&mut props, tbl_rev.take(), old_borders.take(), old_align.take(), old_indent.take());
                flush_table(&mut out, &mut rows, &mut extents, &mut cells, &mut cell, &grid, &props);
                grid.clear();
                // Table props are per-table (first row carrying the sprm wins within the
                // table): reset the accumulator so one table's borders, align, indent and
                // cell margins never leak into the next (the repro's first table wrote
                // Word's default 108-twip gap, and every later table — including the
                // change history with its own 40-twip gap — inherited 5.4 pt margins).
                props = TableProps::default();
                open = false;
                last_row = None;
            }
            push_para(&mut out, p.para);
            continue;
        };
        if !open {
            open = true;
        }
        // TagCraft: the frame its first cell is in: an older table says it there alone.
        let first = |blocks: &[Arc<Block>]| blocks.first().and_then(|b| b.as_para()).and_then(|p| p.props.frame.clone());
        let in_cell = if info.ttp && info.float.is_none() { cells.first().map_or_else(|| first(&cell), |c| first(&c.blocks)) } else { None };
        let in_cell = in_cell.filter(|f| *f != TextFrame::default());
        let moved = !rows.is_empty() && framed.is_some() && in_cell.is_some() && framed != in_cell;
        // TagCraft: a row of another table, right after the last row of the one before.
        if info.ttp && (moved || last_row.as_ref().is_some_and(|last| !info.same_table(last))) {
            finalize_table_change(&mut props, tbl_rev.take(), old_borders.take(), old_align.take(), old_indent.take());
            flush_table(&mut out, &mut rows, &mut extents, &mut Vec::new(), &mut Vec::new(), &grid, &props);
            grid.clear();
            props = TableProps::default();
        }
        if info.ttp {
            // TagCraft: a table in a frame, down to its rows' marks, is where the frame is; the
            // paragraphs in its cells are not in frames of their own.
            // Word writes the place of the table on them, whether or not the row has it too.
            let frame = p.para.props.frame.take().or(in_cell).or_else(|| framed.clone().filter(|_| !rows.is_empty()));
            let frame = frame.filter(|f| *f != TextFrame::default());
            if rows.is_empty() {
                framed.clone_from(&frame);
            }
            let of_table = |f: &TextFrame| frame.as_ref() == Some(f) || info.float.is_some_and(|t| same_place(&t, &place_of_frame(f)));
            let blocks = cells.iter_mut().flat_map(|c| c.blocks.iter_mut()).chain(cell.iter_mut());
            for block in blocks.filter(|b| b.as_para().and_then(|p| p.props.frame.as_ref()).is_some_and(of_table)) {
                if let Block::Para(p) = Arc::make_mut(block) {
                    p.props.frame = None;
                }
            }
            if rows.is_empty() {
                props.float = info.float.or(frame.as_ref().map(place_of_frame));
            }
            if props.style.is_none() {
                props.style = info.style.clone();
                props.look = info.look.unwrap_or(props.look);
            }
        }
        if grid.is_empty() {
            // Column widths from the table's first `sprmTDefTable`.
            grid = info.edges.windows(2).take(MAX_COLS).map(|w| (w[1] - w[0]).max(0.0)).collect();
        }
        // TagCraft: the table's cell margins are its first row's: the default padding, and on the
        // left and right half the gap between cells where there is none.
        if props.cell_margins.is_none() {
            props.cell_margins = info.margins();
        }
        props.bidi_visual |= info.bidi;
        if info.borders.is_some() && props.borders.is_none() {
            props.borders = info.borders;
            if let (Some(rev), Some(old_info)) = (info.fmt_rev, info.old.as_deref())
                && old_info.borders != info.borders
                && *tbl_rev.get_or_insert(rev) == rev
            {
                old_borders.get_or_insert(old_info.borders);
            }
        }
        if info.align.is_some() && props.align.is_none() {
            props.align = info.align;
            if let (Some(rev), Some(old_info)) = (info.fmt_rev, info.old.as_deref())
                && old_info.align != info.align
                && *tbl_rev.get_or_insert(rev) == rev
            {
                old_align.get_or_insert(old_info.align);
            }
        }
        if info.indent.is_some() && props.indent.is_none() {
            props.indent = info.indent;
            if let (Some(rev), Some(old_info)) = (info.fmt_rev, info.old.as_deref())
                && old_info.indent != info.indent
                && *tbl_rev.get_or_insert(rev) == rev
            {
                old_indent.get_or_insert(old_info.indent);
            }
        }
        if info.cell_mark {
            // A row-end (TTP) mark terminates the row. Word writes rows as N content
            // cells each ended by their own cell mark, followed by an empty row-end mark
            // that carries the row's TDefTable (the 3GPP change history: 8 content marks
            // + an empty TTP whose TDefTable defines itcMac = 8). When that mark ends no
            // content of its own and the TDefTable already has a column per flushed cell,
            // it is a pure row terminator, not the end of a phantom (N+1)th cell — such a
            // cell has no column (width None) and shifts every real cell's span one grid
            // column over. A TTP mark with content, or one short of the TDefTable's
            // columns, still ends a real cell (rows without a TDefTable keep today's
            // shape: the count is unknowable, so the mark always flushes).
            let row_end_only = info.ttp && p.para.text.is_empty() && cell.is_empty() && !info.edges.is_empty() && cells.len() + 1 >= info.edges.len();
            // ...but a row-end mark with no cells before it still makes a (one-cell) row.
            let row_end_only = row_end_only && !cells.is_empty();
            // TagCraft: the paragraph a cell's mark ends is a paragraph with nothing in it too: it
            // takes a line of its mark's size, as in Word (upstream left it out, so cells ending
            // with an empty line came out a line short, and empty cells of another height).
            if !row_end_only {
                cell.push(para_block(p.para));
                flush_cell(&mut cells, &mut cell);
            }
            if info.ttp {
                let (mut row, across) = build_row(std::mem::take(&mut cells), &info);
                // TagCraft: a row whose margins are not the table's has them on its cells.
                if let Some(own) = info.margins().filter(|own| props.cell_margins != Some(*own)) {
                    for cell in &mut row.cells {
                        let sides = cell.props.partial_margins.get_or_insert([None; 4]);
                        sides.iter_mut().zip(own).for_each(|(side, own)| *side = side.or(Some(own)));
                    }
                }
                rows.push(row);
                extents.push(across);
                last_row = Some(info);
            }
        } else {
            cell.push(para_block(p.para));
        }
    }
    if open {
        finalize_table_change(&mut props, tbl_rev, old_borders, old_align, old_indent);
        flush_table(&mut out, &mut rows, &mut extents, &mut cells, &mut cell, &grid, &props);
    }
    out
}

/// TagCraft: in a damaged file rows can lose their edges, or the marks between them. A row without
/// edges takes those of the row before it (the first rows, those of the first that has any); a row
/// of more cells than it has edges for is several rows run together, and is taken apart into rows
/// of as many cells as it has edges for. Nothing changes when no row has edges.
fn mend_rows(rows: &mut Vec<Row>, extents: &mut Vec<Vec<(f32, f32)>>) {
    let whole = |r: &Row, x: &[(f32, f32)]| !x.is_empty() && x.len() == r.cells.len();
    let Some(mut known) = extents.iter().find(|x| !x.is_empty()).cloned() else { return };
    if rows.len() != extents.len() || rows.iter().zip(extents.iter()).all(|(r, x)| whole(r, x)) {
        return;
    }
    let mut mended = Vec::with_capacity(rows.len());
    let mut across = Vec::with_capacity(rows.len());
    for (mut row, own) in rows.drain(..).zip(extents.drain(..)) {
        let edges = if own.is_empty() { known.clone() } else { own };
        let mut apart = false;
        while row.cells.len() > edges.len() {
            let rest = row.cells.split_off(edges.len());
            let next = Row { props: row.props.clone(), cells: rest, controls: Default::default() };
            mended.push(std::mem::replace(&mut row, next));
            across.push(edges.clone());
            apart = true;
        }
        let blank = row.cells.iter().all(|c| c.blocks.iter().all(|b| b.as_para().is_some_and(Paragraph::is_empty)));
        // what is left over of a row taken apart is a row only if it holds something
        if !(apart && blank) {
            across.push(edges[..row.cells.len()].to_vec());
            mended.push(row);
        }
        known = edges;
    }
    (*rows, *extents) = (mended, across);
}

/// TagCraft: each row of a table is centred between the margins, or set against the right one, by its
/// own width ([MS-DOC] `sprmTJc` is a row's property), wherever its cells' edges say it starts. Rows
/// less than a point out of place stay as they are, so that their columns are still the same.
fn line_up(extents: &mut [Vec<(f32, f32)>], align: Option<Align>) {
    let held = |row: &[(f32, f32)]| {
        let (first, last) = (row.first()?.0, row.last()?.1);
        match align? {
            Align::Center => Some((first + last) / 2.0),
            Align::Right => Some(last),
            _ => None,
        }
    };
    let width = |row: &[(f32, f32)]| row.first().zip(row.last()).map_or(0.0, |(a, b)| b.1 - a.0);
    let widest = extents.iter().max_by(|a, b| width(a).total_cmp(&width(b))).and_then(|row| held(row));
    for row in extents {
        let Some(by) = widest.zip(held(row)).map(|(to, from)| to - from).filter(|by| by.is_finite() && by.abs() >= 1.0) else { continue };
        for (a, b) in row {
            (*a, *b) = (*a + by, *b + by);
        }
    }
}

/// TagCraft: the table's columns from where every row's cells start and end (`extents`, one list
/// per row): the widths of the columns between all the edges there are. Each cell is given the
/// columns it spans and its own width, each row the columns it leaves empty before its first cell
/// and after its last. `None`, with nothing changed, when a row has no edges or there are more
/// columns than a table can have.
fn fit_grid(rows: &mut [Row], extents: &[Vec<(f32, f32)>]) -> Option<Vec<f32>> {
    if rows.len() != extents.len() || rows.iter().zip(extents).any(|(r, x)| x.is_empty() || x.len() != r.cells.len()) {
        return None;
    }
    let mut all: Vec<f32> = extents.iter().flatten().flat_map(|(a, b)| [*a, *b]).collect();
    if all.iter().any(|x| !x.is_finite()) {
        return None;
    }
    all.sort_by(f32::total_cmp);
    let mut stops: Vec<f32> = Vec::new();
    for x in all {
        if stops.last().is_none_or(|last| x - *last > SAME_EDGE) {
            stops.push(x);
        }
    }
    if stops.len() < 2 || stops.len() > MAX_COLS + 1 {
        return None;
    }
    // The column edge an edge of a cell is: the last one not after it.
    let stop_of = |x: f32| stops.partition_point(|s| *s <= x).saturating_sub(1);
    let last = stops.len() - 1;
    for (row, across) in rows.iter_mut().zip(extents) {
        for (cell, (a, b)) in row.cells.iter_mut().zip(across) {
            cell.props.span = (stop_of(*b).saturating_sub(stop_of(*a)).max(1) as u32).min(63);
            cell.props.width = Some((b - a).max(0.0));
            cell.props.width_pct = None;
        }
        let (Some((first, _)), Some((_, end))) = (across.first(), across.last()) else { continue };
        let (before, after) = (stop_of(*first), last.saturating_sub(stop_of(*end)));
        row.props.grid_before = before as u32;
        row.props.w_before = (before > 0).then(|| stops[before] - stops[0]);
        row.props.grid_after = after as u32;
        row.props.w_after = (after > 0).then(|| stops[last] - stops[last - after]);
    }
    Some(stops.windows(2).map(|w| w[1] - w[0]).collect())
}

/// TagCraft: cell `c`'s definition, made (with those before it) if the row's has none for it.
fn def_of(defs: &mut Vec<CellDef>, c: usize) -> &mut CellDef {
    if defs.len() <= c {
        defs.resize(c + 1, CellDef::default());
    }
    &mut defs[c]
}

/// TagCraft: which way text runs for a `TextFlow` value ([MS-DOC] §2.9.323): 1 and 5 are text
/// running down the page with its lines going from right to left, 3 text running up it; the
/// others are lines of text as usual.
pub(crate) fn text_flow(flow: u16) -> TextDirection {
    match flow & 7 {
        1 | 5 => TextDirection::Down,
        3 => TextDirection::Up,
        _ => TextDirection::Horizontal,
    }
}

/// TagCraft: each cell's definition from a `sprmTDefTable` operand: after the cell edges, 20 bytes
/// a cell (a TC80): its flags, its preferred width, and its top, left, bottom and right borders
/// (Brc80s). A definition cut short gives the cells it holds whole.
fn def_table_cells(operand: &[u8]) -> Vec<CellDef> {
    let itc = usize::from(operand.get(2).copied().unwrap_or(0)).min(MAX_COLS);
    let cells = operand.get(3 + (itc + 1) * 2..).unwrap_or(&[]);
    cells
        .as_chunks::<20>()
        .0
        .iter()
        .take(itc)
        .map(|tc| {
            let flags = u16::from_le_bytes([tc[0], tc[1]]);
            let side = |i: usize| -> Option<Border> {
                let b = &tc[4 + i * 4..8 + i * 4];
                // all bits set: no border; all clear: nothing said
                if b == [0xFF; 4] {
                    return Some(Border { space: word_shapes::lines::NIL, ..Border::default() });
                }
                fmt::brc80(b).filter(|line| line.style != BorderStyle::None && b != [0; 4])
            };
            CellDef {
                first_merged: flags & 0x0001 != 0,
                merged: flags & 0x0002 != 0,
                vmerge: match (flags >> 5) & 3 {
                    3 => VMerge::Restart,
                    1 => VMerge::Continue,
                    _ => VMerge::None,
                },
                valign: match (flags >> 7) & 3 {
                    1 => Some(VAlign::Center),
                    2 => Some(VAlign::Bottom),
                    _ => None,
                },
                no_wrap: flags & 0x2000 != 0,
                fit_text: flags & 0x1000 != 0,
                flow: text_flow((flags >> 2) & 7),
                hide_mark: flags & 0x4000 != 0,
                sides: [side(0), side(1), side(2), side(3)],
                corners: [None; 2],
            }
        })
        .collect()
}

/// TagCraft: the merges across that the cells' definitions mark: from each first cell of a set
/// through the cells after it that continue it, as (first cell, the cell after the last).
fn def_merges(defs: &[CellDef], cells: usize) -> Vec<(u8, u8)> {
    let mut merges = Vec::new();
    let mut start: Option<usize> = None;
    let n = defs.len().min(cells).min(MAX_COLS);
    for i in 0..=n {
        let def = defs.get(i).filter(|_| i < n);
        if def.is_some_and(|d| d.merged && !d.first_merged) {
            continue;
        }
        if let Some(a) = start.take()
            && i > a + 1
        {
            merges.push((a as u8, i as u8));
        }
        if def.is_some_and(|d| d.first_merged) {
            start = Some(i);
        }
    }
    merges
}

/// Cell-edge positions (points) from a `sprmTDefTable` operand: cb u16, itcMac u8, then
/// itcMac+1 twip boundaries followed by the TC80s (skipped). Edges are returned as stored:
/// per-row, in operand order; sorting and capping happen when the table grid is assembled.
fn def_table_edges(operand: &[u8]) -> Vec<f32> {
    let itc = operand.get(2).copied().unwrap_or(0) as usize;
    if itc == 0 {
        return Vec::new();
    }
    // itcMac is a u8, so this allocation stays tiny; the loop stops at the operand's end.
    let mut edges = Vec::with_capacity((itc + 1).min(256));
    for i in 0..=itc {
        match operand.get(3 + i * 2..3 + i * 2 + 2) {
            Some(b) => edges.push(i16::from_le_bytes([b[0], b[1]]) as f32 / 20.0),
            None => break,
        }
    }
    edges
}

/// Table borders from `sprmTTableBorders80`: cb (0x18) then six Brc80s in the order top,
/// left, bottom, right, inside-horizontal, inside-vertical, read as paragraph borders are.
fn table_borders(operand: &[u8]) -> Option<Borders> {
    let b = |i: usize| operand.get(1 + i * 4..1 + i * 4 + 4).and_then(fmt::brc80);
    Some(Borders { top: b(0), left: b(1), bottom: b(2), right: b(3), between: b(4), inside_v: b(5) })
}

fn u16_of(p: &Prl) -> Option<u16> {
    match p.operand {
        [b0, b1, ..] => Some(u16::from_le_bytes([*b0, *b1])),
        _ => None,
    }
}

fn s16(p: &Prl) -> Option<i16> {
    u16_of(p).map(|v| v as i16)
}

fn i32_of(p: &Prl) -> Option<i32> {
    match p.operand {
        [b0, b1, b2, b3, ..] => Some(i32::from_le_bytes([*b0, *b1, *b2, *b3])),
        _ => None,
    }
}

/// TagCraft: tests of what TagCraft's changes add to the table reader.
#[cfg(test)]
mod grid_tests {
    use super::*;

    fn row(cells: usize) -> Row {
        let cell = || Cell { props: CellProps { span: 1, ..Default::default() }, blocks: Vec::new(), controls: Default::default() };
        Row { props: RowProps::default(), cells: (0..cells).map(|_| cell()).collect(), controls: Default::default() }
    }

    fn spans(rows: &[Row]) -> Vec<Vec<u32>> {
        rows.iter().map(|r| r.cells.iter().map(|c| c.props.span).collect()).collect()
    }

    /// A `sprmTDefTable` operand: the cell edges in twips, then each cell's flags and four borders.
    fn def_table(edges: &[i16], cells: &[(u16, [[u8; 4]; 4])]) -> Vec<u8> {
        let mut body = vec![(edges.len() - 1) as u8];
        body.extend(edges.iter().flat_map(|e| e.to_le_bytes()));
        for (flags, sides) in cells {
            body.extend(flags.to_le_bytes());
            body.extend([0, 0]);
            body.extend(sides.iter().flatten());
        }
        let mut out = ((body.len() + 1) as u16).to_le_bytes().to_vec();
        out.extend(body);
        out
    }

    #[test]
    fn a_dropped_capital_starts_the_paragraph_after_it() {
        let para = |text: &str, set: &dyn Fn(&mut Paragraph)| {
            let mut para = Paragraph::with_text(text, Default::default());
            set(&mut para);
            ParaOut { para, end_cp: 0, row: None }
        };
        let cap = |p: &mut Paragraph| {
            p.props.drop_cap = Some(3);
            p.props.frame = Some(TextFrame { h_space: 9.0, ..TextFrame::default() });
        };
        let blocks = assemble(vec![para("O", &cap), para("nce upon a time", &|p| p.props.align = Some(Align::Justify)), para("Next", &|_| {})]);
        let paras: Vec<_> = blocks.iter().filter_map(|b| b.as_para()).collect();
        assert_eq!(paras.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["Once upon a time", "Next"]);
        let first = &paras[0].props;
        assert_eq!((first.drop_cap, first.drop_cap_distance, first.align, &first.frame), (Some(3), Some(9.0), Some(Align::Justify), &None));
    }

    #[test]
    fn the_columns_are_the_edges_of_every_rows_cells() {
        // Three rows: one cell across, two cells, and three cells whose middle edges differ from
        // the second row's; the third row's first edge is a twip off the others'.
        let mut rows = vec![row(1), row(2), row(3)];
        let extents = vec![vec![(0.0, 300.0)], vec![(0.0, 100.0), (100.0, 300.0)], vec![(0.05, 50.0), (50.0, 200.0), (200.0, 300.0)]];
        let grid = fit_grid(&mut rows, &extents).expect("a grid");
        assert_eq!(grid.len(), 4);
        for (got, want) in grid.iter().zip([50.0, 50.0, 100.0, 100.0]) {
            assert!((got - want).abs() < 0.1, "{grid:?}");
        }
        assert_eq!(spans(&rows), [vec![4], vec![2, 2], vec![1, 2, 1]]);
        assert_eq!(rows[1].cells[1].props.width, Some(200.0));
        assert_eq!(rows.iter().map(|r| (r.props.grid_before, r.props.grid_after)).collect::<Vec<_>>(), [(0, 0); 3]);
    }

    #[test]
    fn a_narrower_row_of_a_centred_table_is_centred() {
        let rows = || vec![vec![(45.0, 245.0)], vec![(0.0, 100.0), (100.0, 300.0)]];
        let mut centred = rows();
        line_up(&mut centred, Some(Align::Center));
        assert_eq!(centred, [vec![(50.0, 250.0)], vec![(0.0, 100.0), (100.0, 300.0)]]);
        let mut right = rows();
        line_up(&mut right, Some(Align::Right));
        assert_eq!(right[0], [(100.0, 300.0)]);
        let mut left = rows();
        line_up(&mut left, None);
        assert_eq!(left, rows());
    }

    #[test]
    fn a_table_is_where_its_leftmost_row_starts() {
        let table = |starts: &[f32], align| {
            let paras = starts.iter().flat_map(|&at| {
                let edges = vec![at, at + 100.0];
                let cell = RowInfo { in_table: true, cell_mark: true, depth: 1, gap_half: Some(5.0), align, ..Default::default() };
                let end = RowInfo { ttp: true, edges, ..cell.clone() };
                let para = |text: &str| Paragraph { text: text.into(), ..Paragraph::new() };
                [ParaOut { para: para("a"), end_cp: 0, row: Some(Box::new(cell)) }, ParaOut { para: para(""), end_cp: 0, row: Some(Box::new(end)) }]
            });
            match &*assemble(paras.collect())[0] {
                Block::Table(t) => (t.props.indent, t.rows.iter().map(|r| r.props.w_before).collect::<Vec<_>>()),
                Block::Para(_) => panic!("no table"),
            }
        };
        // The layout sets the edge out by the cells' margin.
        assert_eq!(table(&[-5.0], None), (Some(0.0), vec![None]));
        assert_eq!(table(&[170.0, 150.0], None), (Some(155.0), vec![Some(20.0), None]));
        assert_eq!(table(&[170.0], Some(Align::Center)).0, None);
    }

    /// The marks of a one-cell row with `text` in it, in tables `depth` deep, its end as `end` says.
    fn one_cell(text: &str, depth: u32, end: impl Fn(&mut RowInfo)) -> Vec<ParaOut> {
        let cell = RowInfo { in_table: true, cell_mark: true, depth, ..Default::default() };
        let mut last = RowInfo { ttp: true, edges: vec![0.0, 100.0], ..cell.clone() };
        end(&mut last);
        let para = |text: &str, row| ParaOut { para: Paragraph { text: text.into(), ..Paragraph::new() }, end_cp: 0, row: Some(Box::new(row)) };
        vec![para(text, cell), para("", last)]
    }

    /// What `blocks` hold, a table's cells in brackets.
    fn shape(blocks: &Blocks) -> String {
        let mut out = String::new();
        for b in blocks {
            match &**b {
                Block::Para(p) => out.push_str(&format!("{} ", p.text)),
                Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).for_each(|c| out.push_str(&format!("[{}]", shape(&c.blocks)))),
            }
        }
        out
    }

    #[test]
    fn a_table_inside_a_cell_stays_a_table() {
        let mut paras = one_cell("inner", 2, |_| {});
        paras.splice(0..0, one_cell("deepest", 3, |_| {}));
        paras.extend(one_cell("outer", 1, |_| {}));
        paras.extend(one_cell("next", 1, |_| {}));
        assert_eq!(shape(&assemble(paras)), "[[[deepest ]inner ]outer ][next ]");
    }

    #[test]
    fn rows_of_another_style_or_place_are_another_table() {
        let at = |y| move |r: &mut RowInfo| r.float = Some(TableFloat { y, ..Default::default() });
        let paras = [one_cell("a", 1, at(1.0)), one_cell("b", 1, at(1.0)), one_cell("c", 1, at(2.0)), one_cell("d", 1, |_| {})];
        let blocks = assemble(paras.into_iter().flatten().collect());
        let tables: Vec<_> = blocks
            .iter()
            .filter_map(|b| match &**b {
                Block::Table(t) => Some((t.rows.len(), t.props.float.map(|f| f.y))),
                Block::Para(_) => None,
            })
            .collect();
        assert_eq!(tables, [(2, Some(1.0)), (1, Some(2.0)), (1, None)]);
    }

    #[test]
    fn a_table_in_a_frame_is_where_the_frame_is() {
        let frame = TextFrame { x: 72.0, v_anchor: "page".into(), h_space: 9.0, ..Default::default() };
        let mut paras = one_cell("a", 1, |_| {});
        paras.iter_mut().for_each(|p| p.para.props.frame = Some(frame.clone()));
        let blocks = assemble(paras);
        let Block::Table(t) = &*blocks[0] else { panic!("a table") };
        let float = t.props.float.expect("a place");
        assert_eq!((float.x, float.v_rel, float.dist), (72.0, Anchor::Page, [9.0, 0.0, 9.0, 0.0]));
        assert!(t.rows[0].cells[0].blocks.iter().all(|b| b.as_para().is_some_and(|p| p.props.frame.is_none())));
        // the row has the table's place, the paragraphs in its cells that place or one of their own
        for (x, kept) in [(72.0, false), (100.0, true)] {
            let mut paras = one_cell("a", 1, |row| row.float = Some(TableFloat { x: 72.0, v_rel: Anchor::Page, ..Default::default() }));
            paras[0].para.props.frame = Some(TextFrame { x, v_anchor: "page".into(), h_space: 9.0, ..Default::default() });
            let blocks = assemble(paras);
            let Block::Table(t) = &*blocks[0] else { panic!("a table") };
            assert_eq!(t.rows[0].cells[0].blocks[0].as_para().is_some_and(|p| p.props.frame.is_some()), kept);
        }
    }

    #[test]
    fn a_rows_place_style_and_parts_are_read() {
        // centred on the page, 30 points below the paragraph, 9 points from the text at its left
        let g = [0x0D, 0x36, 0xA0, 0x0E, 0x94, 0xFC, 0xFF, 0x0F, 0x94, 0x59, 2, 0x10, 0x94, 180, 0, 0x65, 0x34, 1, 0x3A, 0x56, 15, 0, 0x0A, 0x74, 0, 0, 0xE0, 5];
        let row = decode(&g);
        let float = row.float.expect("a place");
        assert_eq!((float.h_rel, float.v_rel, float.y, float.dist, float.overlap), (Anchor::Page, Anchor::Paragraph, 30.0, [9.0, 0.0, 0.0, 0.0], false));
        assert_eq!(float.h_align, FloatAlign::from_ooxml("center"));
        assert_eq!(row.istd, Some(15));
        let look = row.look.expect("its parts");
        assert_eq!((look.header_row, look.total_row, look.last_column, look.banded_rows, look.banded_columns), (true, true, true, true, false));
        assert_eq!(decode(&[0x0D, 0x36, 0]).float, None);
        // the marks of a table inside another, and a row made up for newer versions alone
        let row = decode(&[0x4C, 0x24, 1, 0x01, 0x96, 200, 0, 0x21, 0x76, 0, 2, 0x68, 1, 0x23, 0x76, 1, 2, 0x90, 1]);
        assert!(row.ttp && row.cell_mark);
        assert_eq!(row.edges, [10.0, 28.0, 48.0]);
    }

    #[test]
    fn cells_that_stand_apart_and_lines_from_corner_to_corner_are_read() {
        let mut g = vec![0x33, 0xD6, 6, 0, 1, 0x0F, 3, 20, 0];
        // the second cell's line from its top left corner, black, half a point
        g.extend([0x2F, 0xD6, 11, 1, 2, 0x10, 0, 0, 0, 0, 4, 1, 0, 0]);
        let row = decode(&g);
        assert_eq!(row.spacing, Some(1.0));
        assert_eq!((row.defs[0].corners, row.defs[1].sides), ([None; 2], [None; 4]));
        assert!(row.defs[1].corners[0].is_some_and(|b| b.width == 0.5) && row.defs[1].corners[1].is_none());
        assert_eq!(decode(&[0x33, 0xD6, 6, 0, 1, 0x0F, 0, 0, 0]).spacing, None);
    }

    #[test]
    fn a_moved_row_and_a_right_to_left_table_are_read() {
        // Two cells of 50 points from 0, the gap between cells 10, moved to 20.
        let def = [0x08, 0xD6, 8, 0, 2, 0, 0, 0xE8, 3, 0xD0, 7];
        let moved = [&[0x02, 0x96, 100, 0][..], &def, &[0x01, 0x96, 0x90, 1], &[0x0B, 0x56, 1, 0]].concat();
        let row = decode(&moved);
        assert_eq!(row.edges, [15.0, 65.0, 115.0]);
        assert!(row.bidi);
        assert_eq!(decode(&[0x61, 0xF6, 3, 0x90, 1]).indent, Some(20.0));
        // the page's right is where a right-to-left table starts
        let aligned = |g: &[u8]| decode(g).align;
        assert_eq!(aligned(&[0x00, 0x54, 2, 0, 0x0B, 0x56, 1, 0]), Some(Align::Left));
        assert_eq!(aligned(&[0x8A, 0x54, 2, 0, 0x0B, 0x56, 1, 0]), Some(Align::Right));
        assert_eq!(aligned(&[0x00, 0x54, 2, 0]), Some(Align::Right));
    }

    #[test]
    fn each_row_has_the_cell_margins_it_says() {
        let mut paras = one_cell("a", 1, |row| row.gap_half = Some(5.0));
        paras.extend(one_cell("b", 1, |row| (row.gap_half, row.pad_default[1]) = (Some(5.0), Some(30.0))));
        let blocks = assemble(paras);
        let Block::Table(t) = &*blocks[0] else { panic!("a table") };
        let margins = |row: usize| t.rows[row].cells[0].props.resolved_margins(t.props.cell_margins.expect("the table's"));
        assert_eq!((margins(0), margins(1)), ([0.0, 5.0, 0.0, 5.0], [0.0, 30.0, 0.0, 5.0]));
    }

    #[test]
    fn a_row_that_starts_later_or_ends_sooner_leaves_columns_empty() {
        let mut rows = vec![row(2), row(1)];
        let extents = vec![vec![(0.0, 100.0), (100.0, 300.0)], vec![(100.0, 200.0)]];
        let grid = fit_grid(&mut rows, &extents).expect("a grid");
        assert_eq!(grid, [100.0, 100.0, 100.0]);
        assert_eq!(spans(&rows), [vec![1, 2], vec![1]]);
        assert_eq!((rows[1].props.grid_before, rows[1].props.w_before), (1, Some(100.0)));
        assert_eq!((rows[1].props.grid_after, rows[1].props.w_after), (1, Some(100.0)));
        assert_eq!((rows[0].props.grid_before, rows[0].props.w_before, rows[0].props.grid_after), (0, None, 0));
    }

    #[test]
    fn a_table_with_a_row_without_edges_keeps_its_cells_as_they_were() {
        let mut rows = vec![row(2), row(2)];
        assert_eq!(fit_grid(&mut rows, &[vec![(0.0, 100.0), (100.0, 300.0)], Vec::new()]), None);
        assert_eq!(fit_grid(&mut rows, &[vec![(0.0, 100.0), (100.0, 300.0)]]), None);
        assert_eq!(fit_grid(&mut rows, &[vec![(0.0, f32::NAN), (100.0, 300.0)], vec![(0.0, 100.0), (100.0, 300.0)]]), None);
        assert_eq!(spans(&rows), [vec![1, 1], vec![1, 1]]);
        assert!(rows.iter().all(|r| r.cells.iter().all(|c| c.props.width.is_none())));
    }

    #[test]
    fn an_empty_line_at_the_end_of_a_cell_stays_with_its_size() {
        let para = |text: &str, cell_mark, ttp| {
            let mut para = Paragraph { text: text.into(), ..Paragraph::new() };
            para.mark.size = Some(6.0);
            let edges = if ttp { vec![0.0, 50.0, 100.0] } else { Vec::new() };
            ParaOut { para, end_cp: 0, row: Some(Box::new(RowInfo { in_table: true, cell_mark, ttp, edges, ..RowInfo::default() })) }
        };
        // a cell of a line and an empty one, an empty cell, and the row's own mark
        let blocks = assemble(vec![para("Pencil", false, false), para("", true, false), para("", true, false), para("", true, true)]);
        let [table] = blocks.as_slice() else { panic!("one table") };
        let Block::Table(t) = &**table else { panic!("a table") };
        let cells: Vec<Vec<(&str, Option<f32>)>> =
            t.rows[0].cells.iter().map(|c| c.blocks.iter().filter_map(|b| b.as_para()).map(|p| (p.text.as_str(), p.mark.size)).collect()).collect();
        assert_eq!(cells, [vec![("Pencil", Some(6.0)), ("", Some(6.0))], vec![("", Some(6.0))]]);
    }

    #[test]
    fn a_damaged_tables_rows_are_mended() {
        let two = || vec![(0.0, 100.0), (100.0, 300.0)];
        let mut texts = row(5);
        for (i, c) in texts.cells.iter_mut().enumerate() {
            c.blocks.push(Arc::new(Block::Para(Paragraph { text: format!("{i}"), ..Default::default() })));
        }
        // a row without edges, a sound one, one of five cells with two edges, and a sound row of
        // one cell more that is empty
        let mut rows = vec![row(2), row(2), texts, row(3)];
        let mut extents = vec![Vec::new(), two(), two(), Vec::new()];
        mend_rows(&mut rows, &mut extents);
        assert_eq!(rows.iter().map(|r| r.cells.len()).collect::<Vec<_>>(), [2, 2, 2, 2, 1, 2]);
        assert_eq!(extents.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 2, 2, 1, 2]);
        assert_eq!(fit_grid(&mut rows, &extents), Some(vec![100.0, 200.0]));
        // sound rows, and rows with no edges at all, stay as they are
        let (mut rows, mut extents) = (vec![row(2)], vec![Vec::new()]);
        mend_rows(&mut rows, &mut extents);
        assert_eq!((rows.len(), extents), (1, vec![Vec::new()]));
    }

    #[test]
    fn a_rows_definition_gives_each_cells_merges_alignment_and_borders() {
        let line = [8, 1, 1, 0]; // a single line, 1 point wide, black
        let none = [0xFF; 4];
        let unsaid = [0; 4];
        let operand = def_table(
            &[0, 1440, 2880, 4320],
            &[
                // the first of cells merged across, restarting a merge down, centred
                (0x0001 | (3 << 5) | (1 << 7), [line, unsaid, line, unsaid]),
                // merged with the one before, continuing a merge down, at the bottom, not wrapped
                (0x0002 | (1 << 5) | (2 << 7) | 0x2000, [none, none, none, none]),
                (0, [unsaid; 4]),
            ],
        );
        let defs = def_table_cells(&operand);
        assert_eq!(defs.len(), 3);
        assert!(defs[0].first_merged && !defs[0].merged && defs[1].merged && !defs[1].first_merged);
        assert_eq!((defs[0].vmerge, defs[1].vmerge, defs[2].vmerge), (VMerge::Restart, VMerge::Continue, VMerge::None));
        assert_eq!((defs[0].valign, defs[1].valign, defs[2].valign), (Some(VAlign::Center), Some(VAlign::Bottom), None));
        assert!(defs[1].no_wrap && !defs[0].no_wrap);
        // text running up the page in one cell, down it in another, and a cell whose empty last
        // paragraph takes no room
        let turned = def_table_cells(&def_table(&[0, 1440, 2880, 4320], &[(3 << 2, [unsaid; 4]), (1 << 2, [unsaid; 4]), (0x4000, [unsaid; 4])]));
        assert_eq!((turned[0].flow, turned[1].flow, turned[2].flow), (TextDirection::Up, TextDirection::Down, TextDirection::Horizontal));
        assert!(turned[2].hide_mark && !turned[0].hide_mark);
        let filled = def_table_cells(&def_table(&[0, 1440, 2880], &[(0x1000, [unsaid; 4]), (0x2000, [unsaid; 4])]));
        assert!(filled[0].fit_text && !filled[0].no_wrap && !filled[1].fit_text);
        assert_eq!((text_flow(5), text_flow(4), text_flow(0)), (TextDirection::Down, TextDirection::Horizontal, TextDirection::Horizontal));
        // a line, nothing said, a line, nothing said
        assert!(defs[0].sides[0].is_some_and(|b| b.style == BorderStyle::Single && b.width == 1.0));
        assert_eq!((defs[0].sides[1], defs[0].sides[3]), (None, None));
        // "no border" on every side is said, and is no line
        assert!(defs[1].sides.iter().all(|s| s.is_some_and(|b| b.style == BorderStyle::None)));
        assert_eq!(defs[2].sides, [None; 4]);
        assert_eq!(def_merges(&defs, 3), [(0, 2)]);
        // a definition cut short in its second cell gives the first alone
        assert_eq!(def_table_cells(&operand[..operand.len() - 25]).len(), 1);
        assert_eq!(def_table_cells(&[]), []);
    }

    #[test]
    fn sprms_after_the_definition_change_its_cells() {
        let operand = def_table(&[0, 1440, 2880], &[(0, [[0; 4]; 4]), (0, [[0; 4]; 4])]);
        let mut papx = vec![0x08, 0xD6];
        papx.extend(&operand);
        // sprmTSetBrc80: cells 1..2, top and bottom, a single line; then sprmTBrcTopCv: red on cell 1
        papx.extend([0x20, 0xD6, 7, 1, 2, 0x05, 8, 1, 1, 0]);
        papx.extend([0x1A, 0xD6, 8, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0]);
        // sprmTCellPaddingDefault: left and right 0.1 inch; sprmTCellPadding: cell 0, top 0.05 inch
        papx.extend([0x34, 0xD6, 6, 0, 2, 0x0A, 3, 144, 0]);
        papx.extend([0x32, 0xD6, 6, 0, 1, 0x01, 3, 72, 0]);
        // sprmTDxaGapHalf: 0.075 inch
        papx.extend([0x02, 0x96, 108, 0]);
        let row = decode(&papx);
        assert_eq!(row.defs[0].sides, [None; 4]);
        let [top, left, bottom, right] = row.defs[1].sides;
        assert_eq!((left, right), (None, None));
        assert_eq!(top.map(|b| (b.style, b.color)), Some((BorderStyle::Single, Some(Rgb(255, 0, 0)))));
        assert_eq!(bottom.map(|b| b.style), Some(BorderStyle::Single));
        assert_eq!(row.pad_default, [None, Some(7.2), None, Some(7.2)]);
        assert_eq!(row.pads, [(0, [Some(3.6), None, None, None])]);
        assert_eq!(row.gap_half, Some(5.4));
    }
}
