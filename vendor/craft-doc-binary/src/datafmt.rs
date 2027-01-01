//! TagCraft: formatting kept in the Data stream. A paragraph mark whose formatting is too long for
//! its page in the WordDocument stream says where the whole of it is (`sprmPHugePapx`), and a row's
//! end says where the row's formatting for Word 2002 and later is (`sprmPTableProps`), next to the
//! same worked out for the versions before ([MS-DOC] §2.6.2, §2.9.210 PrcData).

use std::borrow::Cow;

use crate::sprm;

/// `sprmPHugePapx`, and the number Word 97 gave it first.
const P_HUGE_PAPX: [u16; 2] = [0x6646, 0x6645];
const P_TABLE_PROPS: u16 = 0x646B;
const T_DEF_TABLE: u16 = 0xD608;

/// Formatting in the Data stream can itself say it is elsewhere; followed this many times.
const MAX_STEPS: usize = 4;

/// The PrcData at `at`: a byte count, then a grpprl.
fn prc_data<'a>(data: &'a [u8], at: &[u8]) -> Option<&'a [u8]> {
    let at = u32::from_le_bytes(at.get(..4)?.try_into().ok()?) as usize;
    let len = u16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize;
    data.get(at + 2..at.checked_add(2 + len)?).filter(|g| !g.is_empty())
}

/// The formatting a paragraph mark has: its own, or the one in the Data stream it stands for.
pub(crate) fn whole<'a>(papx: &'a [u8], data: &'a [u8]) -> &'a [u8] {
    let mut papx = papx;
    for _ in 0..MAX_STEPS {
        let Some(first) = sprm::iter(papx).next().filter(|prl| P_HUGE_PAPX.contains(&prl.op)) else { break };
        let Some(there) = prc_data(data, first.operand) else { break };
        papx = there;
    }
    papx
}

/// A row end's formatting.
pub(crate) struct RowFormat<'a> {
    pub(crate) grpprl: Cow<'a, [u8]>,
    /// What Word 2002 and later read, where the row says it too: its table style and which of the
    /// style's parts it shows are only there.
    pub(crate) newer: Option<&'a [u8]>,
    /// Whether what a table style gives the cells is already worked out in `grpprl`.
    pub(crate) worked_out: bool,
}

/// The row formatting in `papx`: the one for older versions where it says where the cells are, with
/// all their borders and shading in it; else the one in the Data stream.
pub(crate) fn row<'a>(papx: &'a [u8], data: &'a [u8]) -> RowFormat<'a> {
    let newer = sprm::iter(papx).filter(|prl| prl.op == P_TABLE_PROPS).last().and_then(|prl| prc_data(data, prl.operand)).map(|g| whole(g, data));
    let worked_out = sprm::iter(papx).any(|prl| prl.op == T_DEF_TABLE);
    let grpprl = match newer {
        // Its own paragraph formatting comes first, the Data stream's after it.
        Some(newer) if !worked_out => Cow::Owned(sprm::iter(papx).filter(|prl| prl.op != P_TABLE_PROPS).chain(sprm::iter(newer)).flat_map(bytes).collect()),
        _ => Cow::Borrowed(papx),
    };
    RowFormat { grpprl, newer, worked_out }
}

/// A Prl as it is stored.
fn bytes(prl: sprm::Prl<'_>) -> impl Iterator<Item = u8> {
    prl.op.to_le_bytes().into_iter().chain(prl.operand.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Data stream with `grpprl` at 3.
    fn data(grpprl: &[u8]) -> Vec<u8> {
        [&[9, 9, 9, grpprl.len() as u8, 0][..], grpprl].concat()
    }

    #[test]
    fn long_formatting_is_read_where_it_is() {
        let centred = [0x61, 0x24, 1];
        let data = data(&centred);
        assert_eq!(whole(&[0x46, 0x66, 3, 0, 0, 0], &data), centred);
        assert_eq!(whole(&[0x45, 0x66, 3, 0, 0, 0], &data), centred);
        // nothing there, and a mark with formatting of its own
        let lost = [0x46, 0x66, 200, 0, 0, 0];
        assert_eq!(whole(&lost, &data), lost);
        assert_eq!(whole(&centred, &data), centred);
        // one that says it is where it is itself comes to an end
        let round = [3, 0, 0, 6, 0, 0x46, 0x66, 3, 0, 0, 0];
        assert_eq!(whole(&round[5..], &round).len(), 6);
    }

    #[test]
    fn a_row_is_read_from_the_data_stream_where_it_says_nothing_itself() {
        let there = [0x16, 0x24, 1, 0x3A, 0x56, 15, 0];
        let data = data(&there);
        let only = [0x6B, 0x64, 3, 0, 0, 0, 0x17, 0x24, 1];
        let r = row(&only, &data);
        assert_eq!((&*r.grpprl, r.worked_out), (&[&[0x17, 0x24, 1][..], &there].concat()[..], false));
        let both = [&only[..6], &[0x08, 0xD6, 2, 0, 0]].concat();
        let r = row(&both, &data);
        assert_eq!((&*r.grpprl, r.newer, r.worked_out), (&both[..], Some(&there[..]), true));
    }
}
