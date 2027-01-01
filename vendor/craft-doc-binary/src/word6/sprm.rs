//! TagCraft: the sprms of Word 6.0/95 files: how long each one's operand is, and the Word 97 sprms
//! they stand for. Every length was checked by framing the grpprls of real files with it.

use super::Font;
use super::numbering::SPRM_ANLD;

/// How the bytes after an opcode are counted.
enum Size {
    Fixed(usize),
    /// A count byte, then that many bytes, and `.0` more.
    Var(usize),
    /// A 2-byte count, then one byte fewer than it says (a row's cells).
    Var2,
}

fn size(op: u8, far_east: bool) -> Size {
    Size::Fixed(match op {
        0 | 52 | 83 | 163 => 0,
        4..=11 | 13 | 14 | 24 | 25 | 29 | 37 | 44 | 50 | 51 | 53..=63 | 65..=67 | 71 | 75 | 85..=92 | 94 | 98 | 100 | 102 | 104 => 1,
        117..=119 | 131 | 132 | 138 | 139 | 142 | 143 | 146 | 147 | 150..=153 | 158 | 159 | 162 | 185 | 186 => 1,
        2 | 16..=19 | 21 | 22 | 26..=28 | 30..=36 | 38..=43 | 45..=49 | 69 | 72 | 80 | 93 | 96 | 97 | 99 | 101 | 107 | 109 | 110 => 2,
        121..=124 | 140 | 141 | 144 | 145 | 148 | 149 | 154..=157 | 160 | 161 | 164..=171 | 182..=184 | 189 | 195 | 197 | 198 => 2,
        73 | 95 | 136 | 137 => 3,
        20 | 70 | 192 | 194 | 196 | 200 => 4,
        193 | 199 => 5,
        187 => 12,
        // The fonts of the text's scripts, in files of the East Asian versions.
        111..=113 if far_east => 2,
        3 => return Size::Var(3),
        188 | 190 => return Size::Var2,
        _ => return Size::Var(0),
    })
}

/// The sprms of a grpprl as (opcode, operand), an operand's own count left out. Reading stops at
/// one that runs past the end.
pub(super) fn iter(grpprl: &[u8], far_east: bool) -> impl Iterator<Item = (u8, &[u8])> {
    let mut rest = grpprl;
    std::iter::from_fn(move || {
        // A 0 byte is padding.
        while let [0, after @ ..] = rest {
            rest = after;
        }
        let (&op, after) = rest.split_first()?;
        let (skip, len) = match (size(op, far_east), after) {
            (Size::Fixed(n), _) => (0, n),
            // Changed tab stops: 255 means "work it out" from the two counts.
            (Size::Var(_), [255, del, ..]) if op == 23 => {
                let del = usize::from(*del);
                (1, 2 + 4 * del + 3 * usize::from(*after.get(2 + 4 * del)?))
            }
            (Size::Var(more), [n, ..]) => (1, usize::from(*n) + more),
            (Size::Var2, [a, b, ..]) => (2, usize::from(u16::from_le_bytes([*a, *b])).saturating_sub(1)),
            _ => return None,
        };
        let operand = after.get(skip..skip + len)?;
        rest = after.get(skip + len..).unwrap_or_default();
        Some((op, operand))
    })
}

/// The last 2-byte operand of any of `ops`: a later sprm overrides an earlier one.
pub(super) fn last_u16(grpprl: &[u8], far_east: bool, ops: &[u8]) -> Option<u16> {
    iter(grpprl, far_east).filter(|(op, _)| ops.contains(op)).filter_map(|(_, v)| Some(u16::from_le_bytes([*v.first()?, *v.get(1)?]))).last()
}

/// Append a Word 97 sprm: opcode, then operand.
pub(super) fn put(out: &mut Vec<u8>, op: u16, operand: &[u8]) {
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(operand);
}

/// [`put`] for an operand that begins with its own size.
fn put_var(out: &mut Vec<u8>, op: u16, data: &[u8]) {
    let data = data.get(..data.len().min(255)).unwrap_or_default();
    out.extend_from_slice(&op.to_le_bytes());
    out.push(data.len() as u8);
    out.extend_from_slice(data);
}

/// A border, its line's width (bits 0 to 2, in 3/4 points; 6 dotted, 7 dashed), kind (3 and 4),
/// shadow (5), colour (6 to 10) and distance (11 to 15), as Word 97's `Brc80`.
fn brc(v: &[u8]) -> [u8; 4] {
    let w = v.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let (width, kind) = ((w & 7) as u8, ((w >> 3) & 3) as u8);
    let (width, kind) = if width > 5 { (1, width) } else { (width, kind) };
    if width == 0 || kind == 0 {
        return [0; 4];
    }
    [width * 6, kind, ((w >> 6) & 0x1F) as u8, (w >> 11) as u8 | (((w >> 5) & 1) as u8) << 5]
}

/// A border as versions before Word 6.0 wrote it: a second line's width (bits 0 to 2), the space
/// between the two, the first line's width (6 to 8) and the distance (9 to 13).
fn brc10(v: &[u8]) -> [u8; 4] {
    let w = v.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    let (second, first, space) = (w & 7, (w >> 6) & 7, ((w >> 9) & 0x1F) as u8);
    match (first, second) {
        (0, 0) => [0; 4],
        (0, _) | (_, 0) => {
            let width = first.max(second) as u8;
            if width > 5 { [6, width, 0, space] } else { [width * 6, 1, 0, space] }
        }
        _ => [first.min(5) as u8 * 6, 3, 0, space],
    }
}

/// What a file's sprms are read with.
pub(super) struct Dialect<'a> {
    pub(super) far_east: bool,
    pub(super) fonts: &'a [Font],
    /// The code page of a symbol character whose font has no charset of its own.
    pub(super) code_page: u16,
}

/// A grpprl of character, paragraph or table sprms as the Word 97 sprms it stands for: the
/// paragraph's first, then the characters'. Numbering is left out ([`super::numbering`]).
pub(super) fn translate(grpprl: &[u8], d: &Dialect) -> Vec<u8> {
    let (mut para, mut chr) = (Vec::new(), Vec::new());
    for (op, v) in iter(grpprl, d.far_east) {
        match op {
            // The paragraph.
            2 => put(&mut para, 0x4600, v),
            5 => put(&mut para, 0x2403, v),
            7 => put(&mut para, 0x2405, v),
            8 => put(&mut para, 0x2406, v),
            9 => put(&mut para, 0x2407, v),
            SPRM_ANLD => {}
            14 => put(&mut para, 0x240C, v),
            15 => put_var(&mut para, 0xC60D, v),
            16 => put(&mut para, 0x840E, v),
            17 => put(&mut para, 0x840F, v),
            19 => put(&mut para, 0x8411, v),
            20 => put(&mut para, 0x6412, v),
            21 => put(&mut para, 0xA413, v),
            22 => put(&mut para, 0xA414, v),
            23 => put_var(&mut para, 0xC615, v),
            24 => put(&mut para, 0x2416, v),
            25 => put(&mut para, 0x2417, v),
            26 => put(&mut para, 0x8418, v),
            27 => put(&mut para, 0x8419, v),
            28 => put(&mut para, 0x841A, v),
            29 => put(&mut para, 0x261B, v),
            30..=34 => put(&mut para, 0x6424 + u16::from(op - 30), &brc10(v)),
            37 => put(&mut para, 0x2423, v),
            38..=42 => put(&mut para, 0x6424 + u16::from(op - 38), &brc(v)),
            44 => put(&mut para, 0x242A, v),
            45 => put(&mut para, 0x442B, v),
            46 => put(&mut para, 0x442C, v),
            47 => put(&mut para, 0x442D, v),
            48 => put(&mut para, 0x842E, v),
            36 | 49 => put(&mut para, 0x842F, v),
            50 => put(&mut para, 0x2430, v),
            51 => put(&mut para, 0x2431, v),
            // The characters.
            65 => put(&mut chr, 0x0800, v),
            66 => put(&mut chr, 0x0801, v),
            67 => put(&mut chr, 0x0802, v),
            68 => {
                if let Some(fc) = v.get(..4) {
                    put(&mut chr, 0x6A03, fc);
                }
            }
            // Who marked a change and when: one author for text put in and taken out.
            69 => {
                put(&mut chr, 0x4804, v);
                put(&mut chr, 0x4863, v);
            }
            70 => {
                put(&mut chr, 0x6805, v);
                put(&mut chr, 0x6864, v);
            }
            71 => put(&mut chr, 0x0806, v),
            74 => {
                if let [f0, f1, ch, ..] = v {
                    let c = d.symbol(u16::from_le_bytes([*f0, *f1]), *ch);
                    put(&mut chr, 0x6A09, &[*f0, *f1, c as u8, (c >> 8) as u8]);
                }
            }
            75 => put(&mut chr, 0x080A, v),
            80 => put(&mut chr, 0x4A30, v),
            // The plain text of the paragraph's style: no toggles, underline or colour.
            82 => {
                (0x0835..=0x083C).for_each(|toggle| put(&mut chr, toggle, &[0]));
                put(&mut chr, 0x2A3E, &[0]);
                put(&mut chr, 0x2A42, &[0]);
            }
            // The formatting of the style alone.
            83 => chr.clear(),
            85..=92 => put(&mut chr, 0x0835 + u16::from(op - 85), v),
            93 => {
                put(&mut chr, 0x4A4F, v);
                if !d.far_east {
                    put(&mut chr, 0x4A50, v);
                    put(&mut chr, 0x4A5E, v);
                }
            }
            94 => put(&mut chr, 0x2A3E, v),
            // Size and place at once: 0 and 128 leave them as they are.
            95 => {
                if let [size, _, place] = v {
                    if *size != 0 {
                        put(&mut chr, 0x4A43, &[*size, 0]);
                    }
                    if *place != 128 {
                        put(&mut chr, 0x4845, &i16::from(*place as i8).to_le_bytes());
                    }
                }
            }
            96 => put(&mut chr, 0x8840, v),
            97 => put(&mut chr, 0x486D, v),
            98 => put(&mut chr, 0x2A42, v),
            99 => put(&mut chr, 0x4A43, v),
            101 => put(&mut chr, 0x4845, v),
            104 => put(&mut chr, 0x2A48, v),
            107 => put(&mut chr, 0x484B, v),
            111..=113 if d.far_east => put(&mut chr, 0x4A4F + u16::from(op - 111), v),
            117 => put(&mut chr, 0x0855, v),
            118 => put(&mut chr, 0x0856, v),
            // The table row.
            182 => put(&mut para, 0x5400, v),
            183 => put(&mut para, 0x9601, v),
            184 => put(&mut para, 0x9602, v),
            185 => put(&mut para, 0x3403, v),
            186 => put(&mut para, 0x3404, v),
            187 => {
                let sides: Vec<u8> = v.as_chunks::<2>().0.iter().flat_map(|b| brc(b)).collect();
                put_var(&mut para, 0xD605, &sides);
            }
            189 => put(&mut para, 0x9407, v),
            188 | 190 => def_table(&mut para, v, op == 190),
            191 => put_var(&mut para, 0xD609, v),
            193 => {
                if let [a, b, sides, line @ ..] = v {
                    let [l0, l1, l2, l3] = brc(line);
                    put_var(&mut para, 0xD620, &[*a, *b, *sides, l0, l1, l2, l3]);
                }
            }
            194 => put(&mut para, 0x7621, v),
            195 => put(&mut para, 0x5622, v),
            196 => put(&mut para, 0x7623, v),
            197 => put(&mut para, 0x5624, v),
            198 => put(&mut para, 0x5625, v),
            200 => put(&mut para, 0x7627, v),
            _ => {}
        }
    }
    para.extend_from_slice(&chr);
    para
}

impl Dialect<'_> {
    /// The code of character `ch` of font `ftc`: in a symbol font its own private-use one.
    fn symbol(&self, ftc: u16, ch: u8) -> u16 {
        let font = self.fonts.get(usize::from(ftc));
        if font.is_some_and(Font::is_symbol) {
            return 0xF000 | u16::from(ch);
        }
        let code_page = font.and_then(Font::code_page).unwrap_or(self.code_page);
        crate::piece::bytes_text(code_page, &[ch]).chars().next().and_then(|c| u16::try_from(u32::from(c)).ok()).unwrap_or(0xFFFD)
    }
}

/// A row's cells: their count, their edges, then 10 bytes for each (its merge flags, then its
/// borders), as Word 97's definition with 20.
fn def_table(out: &mut Vec<u8>, v: &[u8], borders: bool) {
    let Some(&count) = v.first() else { return };
    let edges = 2 * (usize::from(count) + 1);
    let Some(edges) = v.get(1..1 + edges) else { return };
    let mut body = vec![count];
    body.extend_from_slice(edges);
    let cells = v.get(1 + edges.len()..).filter(|_| borders).unwrap_or_default();
    for cell in cells.as_chunks::<10>().0.iter().take(usize::from(count)) {
        let [flags, _, sides @ ..] = cell;
        body.extend_from_slice(&[flags & 3, 0, 0, 0]);
        sides.as_chunks::<2>().0.iter().for_each(|b| body.extend_from_slice(&brc(b)));
    }
    out.extend_from_slice(&0xD608u16.to_le_bytes());
    out.extend_from_slice(&(body.len() as u16 + 1).to_le_bytes());
    out.extend_from_slice(&body);
}

/// A section's grpprl as the Word 97 sprms it stands for.
pub(super) fn translate_section(grpprl: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (op, v) in iter(grpprl, false) {
        let to = match op {
            136 => 0xF203,
            137 => 0xF204,
            138 => 0x3005,
            142 => 0x3009,
            143 => 0x300A,
            144 => 0x500B,
            145 => 0x900C,
            147 => 0x300E,
            150 => 0x3011,
            152 => 0x3013,
            154 => 0x5015,
            155 => 0x9016,
            156 => 0xB017,
            157 => 0xB018,
            158 => 0x3019,
            159 => 0x301A,
            160 => 0x501B,
            161 => 0x501C,
            162 => 0x301D,
            164 => 0xB01F,
            165 => 0xB020,
            166 => 0xB021,
            167 => 0xB022,
            168 => 0x9023,
            169 => 0x9024,
            170 => 0xB025,
            _ => continue,
        };
        put(&mut out, to, v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Dialect = Dialect { far_east: false, fonts: &[], code_page: 1252 };

    #[test]
    fn a_grpprl_is_framed_by_each_sprms_own_size() {
        // bold; padding; tabs worked out from their counts; a row of one cell; a picture's place
        let g = [85, 1, 0, 23, 255, 1, 10, 0, 1, 0, 1, 20, 0, 5, 190, 6, 0, 1, 0, 0, 100, 0, 68, 4, 9, 0, 0, 0];
        let ops: Vec<(u8, usize)> = iter(&g, false).map(|(op, v)| (op, v.len())).collect();
        assert_eq!(ops, [(85, 1), (23, 9), (190, 5), (68, 4)]);
        // one that runs past the end stops the reading
        assert_eq!(iter(&[85, 1, 99, 24], false).count(), 1);
        // the same opcode in a file of an East Asian version
        assert_eq!(iter(&[111, 4, 0], true).collect::<Vec<_>>(), [(111, &[4u8, 0][..])]);
        assert_eq!(iter(&[111, 1, 0], false).collect::<Vec<_>>(), [(111, &[0u8][..])]);
    }

    #[test]
    fn borders_are_translated_with_their_width_kind_colour_and_distance() {
        // 1.5 points, single, red (6), 4 points away
        let v = (2u16 | 1 << 3 | 6 << 6 | 4 << 11).to_le_bytes();
        assert_eq!(brc(&v), [12, 1, 6, 4]);
        assert_eq!(brc(&(6u16 | 1 << 3).to_le_bytes()), [6, 6, 0, 0]);
        assert_eq!(brc(&[0, 0]), [0; 4]);
    }

    #[test]
    fn plain_text_drops_what_was_set_on_the_characters_before_it() {
        assert_eq!(translate(&[5, 1, 85, 1, 83, 86, 1], &PLAIN), [0x03, 0x24, 1, 0x36, 0x08, 1]);
    }

    #[test]
    fn a_row_keeps_its_edges_merges_and_borders() {
        let mut row = vec![190, 28, 0, 2, 0, 0, 100, 0, 200, 0];
        row.extend_from_slice(&[1, 0, 0x49, 0, 0, 0, 0, 0, 0, 0]);
        row.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let out = translate(&row, &PLAIN);
        let sprms: Vec<_> = crate::sprm::iter(&out).map(|p| (p.op, p.operand.len())).collect();
        assert_eq!(sprms, [(0xD608, 2 + 1 + 6 + 40)]);
        // the first cell: merged with the next, a black single line above it
        assert_eq!(out[11..19], [1, 0, 0, 0, 6, 1, 1, 0]);
        assert_eq!(out[31], 2);
    }
}
