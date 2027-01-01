//! TagCraft: table styles (Word 2002 and later). A table style's formatting comes in three parts, of
//! its tables, of their paragraphs and of their text ([MS-DOC] §2.9.270); each holds formatting for
//! some of the cells too, such as those of the first row (`sprmTCnf`, `sprmPCnf`, `sprmCCnf`).
//!
//! Word writes what a style gives a table's cells in every row as well, worked out for older
//! versions, but what it gives their text only in the style. So each style is kept twice: whole, for
//! rows that say nothing themselves, and as what it gives the text.

use craft_wordmodel::props::{Border, Borders, CharProps, ParaProps, VAlign};
use craft_wordmodel::styles::{PartFormat, Style, TablePart, TableStyleParts};

use crate::fmt;
use crate::sprm;
use crate::stsh::RawStyle;
use crate::table;

/// What follows a table style's id in the id of what it gives the text alone.
const TEXT: &str = " (text)";

const C_CNF: u16 = 0xCA85;
const P_CNF: u16 = 0xC666;
const T_CNF: u16 = 0xD66A;
const T_SHD_TABLE: u16 = 0xD660;
const T_CELL_SHD: u16 = 0xD687;
const T_CELL_VALIGN: u16 = 0x347C;
const T_CELL_PADDING: u16 = 0xD63E;
const T_ROW_BAND: u16 = 0x3488;
const T_COL_BAND: u16 = 0x3489;
/// `sprmTCellBrcTopStyle` to `sprmTCellBrcInsideVStyle`.
const T_BRC_TOP: u16 = 0xD47F;
const T_BRC_BOTTOM: u16 = 0xD680;
const T_BRC_LEFT: u16 = 0xD681;
const T_BRC_RIGHT: u16 = 0xD682;
const T_BRC_INSIDE_H: u16 = 0xD683;
const T_BRC_INSIDE_V: u16 = 0xD684;

/// The cells a condition ([MS-DOC] §2.9.41 cnfc) is for.
fn part_of(cnfc: u16) -> Option<TablePart> {
    Some(match cnfc {
        0x0001 => TablePart::FirstRow,
        0x0002 => TablePart::LastRow,
        0x0004 => TablePart::FirstCol,
        0x0008 => TablePart::LastCol,
        0x0010 => TablePart::Band1Vert,
        0x0020 => TablePart::Band2Vert,
        0x0040 => TablePart::Band1Horz,
        0x0080 => TablePart::Band2Horz,
        0x0100 => TablePart::NeCell,
        0x0200 => TablePart::NwCell,
        0x0400 => TablePart::SeCell,
        0x0800 => TablePart::SwCell,
        _ => return None,
    })
}

/// The formatting `grpprl` has for some of the cells, by sprm `op`: cb, the condition, a grpprl.
fn conditions(grpprl: &[u8], op: u16) -> impl Iterator<Item = (TablePart, &[u8])> {
    sprm::iter(grpprl).filter(move |prl| prl.op == op).filter_map(|prl| match prl.operand {
        [_, a, b, rest @ ..] => Some((part_of(u16::from_le_bytes([*a, *b]))?, rest)),
        _ => None,
    })
}

/// The borders, shading and vertical alignment `grpprl` gives cells.
fn cells(grpprl: &[u8]) -> PartFormat {
    let mut f = PartFormat::default();
    for prl in sprm::iter(grpprl) {
        match prl.op {
            T_BRC_TOP | T_BRC_BOTTOM..=T_BRC_INSIDE_V => {
                let Some(b) = prl.operand.get(1..).and_then(fmt::brc_bytes) else { continue };
                let all: &mut Borders = f.borders.get_or_insert_with(Borders::default);
                let side: &mut Option<Border> = match prl.op {
                    T_BRC_TOP => &mut all.top,
                    T_BRC_BOTTOM => &mut all.bottom,
                    T_BRC_LEFT => &mut all.left,
                    T_BRC_RIGHT => &mut all.right,
                    T_BRC_INSIDE_H => &mut all.between,
                    _ => &mut all.inside_v,
                };
                *side = Some(b);
            }
            T_CELL_SHD | T_SHD_TABLE => f.fill = prl.operand.get(1..).and_then(fmt::shd_rgb),
            T_CELL_VALIGN => {
                f.v_align = prl.operand.first().map(|v| match v {
                    1 => VAlign::Center,
                    2 => VAlign::Bottom,
                    _ => VAlign::Top,
                });
            }
            _ => {}
        }
    }
    f
}

/// What the style `raw` itself (not those it is based on) gives the parts of a table.
fn parts(raw: &RawStyle, fonts: &[String]) -> TableStyleParts {
    let mut t = TableStyleParts::default();
    let own = table::decode_with_revs(&raw.tapx, None);
    (t.borders, t.indent) = (own.borders(), own.indent());
    let mut margins = own.default_margins();
    for prl in sprm::iter(&raw.tapx) {
        match (prl.op, prl.operand) {
            (T_ROW_BAND, [n, ..]) => t.band_size = Some(u32::from(*n)),
            (T_COL_BAND, [n, ..]) => t.col_band_size = Some(u32::from(*n)),
            // as `sprmTCellPaddingDefault`
            (T_CELL_PADDING, [_, _, _, sides, 3, w0, w1, ..]) => {
                let width = (f32::from(i16::from_le_bytes([*w0, *w1])) / 20.0).clamp(0.0, 1584.0);
                for side in (0..4).filter(|side| sides & (1 << side) != 0) {
                    margins.get_or_insert([0.0, 5.4, 0.0, 5.4])[side] = width;
                }
            }
            _ => {}
        }
    }
    t.cell_margins = margins;
    let all = cells(&raw.tapx);
    t.fill = all.fill;
    let mut some: Vec<(TablePart, PartFormat)> = conditions(&raw.tapx, T_CNF).map(|(part, g)| (part, cells(g))).collect();
    if all.v_align.is_some() {
        some.push((TablePart::WholeTable, PartFormat { v_align: all.v_align, ..Default::default() }));
    }
    some.extend(conditions(&raw.papx, P_CNF).map(|(part, g)| {
        let mut p = ParaProps::default();
        fmt::apply_chain_para(&mut p, g);
        (part, PartFormat { align: p.align, ..Default::default() })
    }));
    some.extend(conditions(&raw.chpx, C_CNF).map(|(part, g)| {
        let mut chr = CharProps::default();
        fmt::apply_chain(&mut chr, g, fonts);
        (part, PartFormat { chr, ..Default::default() })
    }));
    for (part, f) in some {
        let mut whole = t.part(part);
        whole.overlay(&f);
        t.set_part(part, whole);
    }
    t
}

/// What of `parts` is for the text.
fn text_of(parts: &TableStyleParts) -> TableStyleParts {
    let mut text = TableStyleParts { band_size: parts.band_size, col_band_size: parts.col_band_size, ..Default::default() };
    for part in TablePart::ALL {
        let PartFormat { chr, align, .. } = parts.part(part);
        let f = PartFormat { chr, align, ..Default::default() };
        if !f.is_empty() {
            text.set_part(part, f);
        }
    }
    text
}

/// Table style `style`, read from `raw`, whole and for the text alone.
pub(crate) fn both(style: Style, raw: &RawStyle, fonts: &[String]) -> [Style; 2] {
    let parts = parts(raw, fonts);
    let named = |id: &str| format!("{id}{TEXT}");
    let text = Style {
        id: named(&style.id),
        name: named(&style.name),
        based_on: style.based_on.as_deref().map(named),
        table: Some(text_of(&parts)),
        hidden: true,
        ..style.clone()
    };
    [Style { table: Some(parts), ..style }, text]
}

/// The style a table names: `id`, or what it gives the text alone when what it gives the cells is
/// `worked_out` in the rows. `None` when the file has no such table style, or it gives nothing.
pub(crate) fn named(sheet: &craft_wordmodel::StyleSheet, id: &str, worked_out: bool) -> Option<String> {
    let id = if worked_out { format!("{id}{TEXT}") } else { id.to_owned() };
    let mut at = Some(id.clone());
    for _ in 0..16 {
        let style = sheet.get(at.as_deref()?)?;
        let parts = style.table.as_ref()?;
        let bands = TableStyleParts { band_size: parts.band_size, col_band_size: parts.col_band_size, ..Default::default() };
        if !worked_out || style.chr != CharProps::default() || style.para != ParaProps::default() || *parts != bands {
            return Some(id);
        }
        at = style.based_on.clone();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_wordmodel::props::Align;

    fn style() -> [Style; 2] {
        let brc = [8, 0, 0, 0, 0, 8, 1, 0, 0]; // cb, black, 1 point wide, single
        // two rows a band; the first row's bottom border and shading
        let first = [&[0x80, 0xD6][..], &brc, &[0x87, 0xD6, 10, 0, 0, 0, 0xFF, 0xDD, 0xEE, 0xFF, 0, 0, 0]].concat();
        let tapx = [&[0x88, 0x34, 2, 0x6A, 0xD6, first.len() as u8 + 2, 1, 0][..], &first].concat();
        let raw = RawStyle {
            stk: 3,
            name: "Band".into(),
            tapx,
            papx: vec![0x66, 0xC6, 5, 1, 0, 0x61, 0x24, 1],
            chpx: vec![0x85, 0xCA, 5, 1, 0, 0x35, 0x08, 1, 0x85, 0xCA, 5, 0, 8, 0x36, 0x08, 1],
            ..Default::default()
        };
        both(Style { id: "Band".into(), ..Default::default() }, &raw, &[])
    }

    #[test]
    fn a_table_style_formats_some_cells_their_own_way() {
        let [whole, text] = style();
        let parts = whole.table.unwrap();
        assert_eq!(parts.band_size, Some(2));
        let first = parts.part(TablePart::FirstRow);
        assert_eq!((first.chr.bold, first.align, first.fill), (Some(true), Some(Align::Center), Some(craft_wordmodel::Rgb(0xDD, 0xEE, 0xFF))));
        assert_eq!(first.borders.and_then(|b| b.bottom).map(|b| b.width), Some(1.0));
        assert_eq!(parts.part(TablePart::SwCell).chr.italic, Some(true));
        // the text alone
        let parts = text.table.unwrap();
        let first = parts.part(TablePart::FirstRow);
        assert_eq!((first.chr.bold, first.align, first.fill, first.borders), (Some(true), Some(Align::Center), None, None));
        assert_eq!(text.id, "Band (text)");
    }

    #[test]
    fn a_table_style_that_gives_the_text_nothing_is_not_named_for_it() {
        let mut sheet = craft_wordmodel::StyleSheet::empty();
        sheet.styles.extend(style());
        let plain = both(Style { id: "Plain".into(), ..Default::default() }, &RawStyle::default(), &[]);
        sheet.styles.extend(plain);
        assert_eq!(named(&sheet, "Band", true).as_deref(), Some("Band (text)"));
        assert_eq!(named(&sheet, "Band", false).as_deref(), Some("Band"));
        assert_eq!(named(&sheet, "Plain", true), None);
        assert_eq!(named(&sheet, "Gone", false), None);
    }
}
