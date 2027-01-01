//! Sprms → model properties, and style-chain resolution.

use craft_wordmodel::Rgb;
use craft_wordmodel::props::{
    Align, Border, BorderStyle, Borders, BreakClear, CharProps, CombineBrackets, EastAsianLayout, EmphasisMark, Highlight, Kashida, LineSpacing, NumRef,
    ParaProps, ParagraphTextDirection, TabAlign, TabLeader, TabStop, TextAlignment, TextColor, TextFrame, Underline, VertAlign,
};
use craft_wordmodel::styles::{Style, StyleKind, StyleSheet};

use crate::sprm::{self, Prl, Toggle};

// Character sprms ([MS-DOC] §2.6.1).
const C_BOLD: u16 = 0x0835;
const C_ITALIC: u16 = 0x0836;
const C_STRIKE: u16 = 0x0837;
const C_SMALL_CAPS: u16 = 0x083A;
const C_CAPS: u16 = 0x083B;
const C_HIDDEN: u16 = 0x083C; // sprmCFVanish
const C_KUL: u16 = 0x2A3E; // underline style (Kul)
const C_ICO: u16 = 0x2A42; // palette colour
const C_CR: u16 = 0x6870; // explicit COLORREF
const C_HPS: u16 = 0x4A43; // half-points
const C_HPS_POS: u16 = 0x4845; // raised/lowered by half-points (exact position)
const C_ISS: u16 = 0x2A48; // sprmCIss: 0 baseline, 1 superscript, 2 subscript
const C_DXA_SPACE: u16 = 0x8840; // character spacing, an XAS in twips
const C_CHAR_SCALE: u16 = 0x4852; // horizontal scale, percent
const C_HPS_KERN: u16 = 0x484B; // kerning threshold, half-points; 0 = no kerning
const C_FTC0: u16 = 0x4A4F; // font index (ASCII)
const C_FTC1: u16 = 0x4A50; // East Asian font index (sprmCRgFtc1)
const C_IDCT_HINT: u16 = 0x286F; // TagCraft: which font marks of any script are in (sprmCIdctHint)
const C_FTC_BI: u16 = 0x4A5E; // complex-script font index (sprmCFtcBi)
const C_HIGHLIGHT: u16 = 0x2A0C;
// TagCraft: more of the characters' own formatting.
const C_D_STRIKE: u16 = 0x2A53;
const C_OUTLINE: u16 = 0x0838;
const C_SHADOW: u16 = 0x0839;
const C_EMBOSS: u16 = 0x0858;
const C_IMPRINT: u16 = 0x0854;
const C_SHD80: u16 = 0x4866;
const C_SHD: u16 = 0xCA71;
const C_BRC80: u16 = 0x6865;
const C_BRC: u16 = 0xCA72;
pub(crate) const C_ISTD: u16 = 0x4A30; // character style
pub(crate) const C_ISTD_PERMUTE: u16 = 0xCA31; // TagCraft: the numbers the styles have since
// TagCraft: the language of the text ([`crate::lang`]): of text that is neither East Asian nor
// right-to-left (sprmCRgLid0_80, sprmCRgLid0), of East Asian text (sprmCRgLid1_80, sprmCRgLid1)
// and of right-to-left text (sprmCLidBi).
const C_LID0_80: u16 = 0x486D;
const C_LID0: u16 = 0x4873;
const C_LID1_80: u16 = 0x486E;
const C_LID1: u16 = 0x4874;
const C_LID_BI: u16 = 0x485F;
const C_FIT_TEXT: u16 = 0xCA76; // TagCraft: the width the text is made to fill (sprmCFitText)
// TagCraft: the right-to-left and complex-script text's own formatting (sprmCFBiDi, sprmCFBoldBi,
// sprmCFItalicBi, sprmCHpsBi, sprmCFComplexScripts), the underline's colour, emphasis marks, the
// text grid, two lines in one and upright text in a vertical line (sprmCFELayout), where the text
// after a line break starts (sprmCLbcCRJ) and formatting taken off (sprmCPlain).
const C_BIDI: u16 = 0x085A;
const C_BOLD_BI: u16 = 0x085C;
const C_ITALIC_BI: u16 = 0x085D;
const C_HPS_BI: u16 = 0x4A61;
const C_COMPLEX: u16 = 0x0882;
const C_CV_UL: u16 = 0x6877;
const C_KCD: u16 = 0x2A34;
const C_USE_GRID: u16 = 0x0868;
const C_FE_LAYOUT: u16 = 0xCA78;
const C_LBC: u16 = 0x2879;
const C_PLAIN: u16 = 0x2A33;

// Paragraph sprms ([MS-DOC] §2.6.2).
const P_JC: u16 = 0x2461;
const P_JC80: u16 = 0x2403;
const P_DXA_LEFT: u16 = 0x845E;
const P_DXA_LEFT80: u16 = 0x840F;
const P_DXA_RIGHT: u16 = 0x845D;
const P_DXA_RIGHT80: u16 = 0x840E;
const P_DXA_FIRST: u16 = 0x8460; // sprmPDxaLeft1
const P_DXA_FIRST80: u16 = 0x8411; // sprmPDxaLeft1_80
// Indents in hundredths of a character (sprmPDxcRight, sprmPDxcLeft, sprmPDxcLeft1).
const P_DXC_RIGHT: u16 = 0x4455;
const P_DXC_LEFT: u16 = 0x4456;
const P_DXC_FIRST: u16 = 0x4457;
const P_DYA_BEFORE: u16 = 0xA413;
const P_DYA_AFTER: u16 = 0xA414;
const P_DYA_LINE: u16 = 0x6412;
const P_KEEP: u16 = 0x2405; // keep lines together
const P_KEEP_FOLLOW: u16 = 0x2406; // keep with next
const P_PAGE_BREAK_BEFORE: u16 = 0x2407;
const P_OUTLVL: u16 = 0x2640;
// Paragraph borders ([MS-DOC] §2.6.2). The 80 forms carry a Brc80 (palette colour), the
// newer ones a BrcOperand: cb(1) + Brc(8, with a full COLORREF).
const P_BRC_TOP80: u16 = 0x6424;
const P_BRC_LEFT80: u16 = 0x6425;
const P_BRC_BOTTOM80: u16 = 0x6426;
const P_BRC_RIGHT80: u16 = 0x6427;
const P_BRC_BETWEEN80: u16 = 0x6428;
const P_BRC_TOP: u16 = 0xC64E;
const P_BRC_LEFT: u16 = 0xC64F;
const P_BRC_BOTTOM: u16 = 0xC650;
const P_BRC_RIGHT: u16 = 0xC651;
const P_BRC_BETWEEN: u16 = 0xC652;
// TagCraft: more of a paragraph's own formatting. Shading (sprmPShd80, a Shd80; sprmPShd, a Shd),
// widow and orphan control, no hyphenation, no line numbers, the list a paragraph or a style is
// in (sprmPIlvl, sprmPIlfo), and a frame's placement (sprmPDxaAbs to sprmPDxaFromText) and a
// dropped capital (sprmPDcs).
const P_SHD80: u16 = 0x442D;
const P_SHD: u16 = 0xC64D;
const P_WIDOW_CONTROL: u16 = 0x2431;
const P_NO_AUTO_HYPH: u16 = 0x242A;
const P_NO_LINE_NUMB: u16 = 0x240C;
pub(crate) const P_ILVL: u16 = 0x260A;
pub(crate) const P_ILFO: u16 = 0x460B;
const P_PC: u16 = 0x261B;
const P_DXA_ABS: u16 = 0x8418;
const P_DYA_ABS: u16 = 0x8419;
const P_DXA_WIDTH: u16 = 0x841A;
const P_WR: u16 = 0x2423;
const P_WHEIGHT_ABS: u16 = 0x442B;
const P_DCS: u16 = 0x442C;
const P_DYA_FROM_TEXT: u16 = 0x842E;
const P_DXA_FROM_TEXT: u16 = 0x842F;
const P_LOCKED: u16 = 0x2430;
/// `sprmPFNoAllowOverlap`: the frame keeps clear of others.
const P_NO_OVERLAP: u16 = 0x2462;
/// `sprmPDylBefore` and `sprmPDylAfter`: the space round a paragraph in hundredths of a line.
const P_DYL_BEFORE: u16 = 0x4458;
const P_DYL_AFTER: u16 = 0x4459;
// TagCraft: spacing (sprmPFContextualSpacing, sprmPFDyaBeforeAuto, sprmPFDyaAfterAuto), indents
// (sprmPFMirrorIndents, sprmPFAdjustRight, sprmPNest and its older form), right-to-left paragraphs,
// the text grid, East Asian line breaking and spacing, and how a frame's text runs.
const P_CONTEXTUAL_SPACING: u16 = 0x246D;
const P_BEFORE_AUTO: u16 = 0x245B;
const P_AFTER_AUTO: u16 = 0x245C;
const P_MIRROR_INDENTS: u16 = 0x2470;
const P_ADJUST_RIGHT: u16 = 0x2448;
pub(crate) const P_NEST: u16 = 0x465F;
pub(crate) const P_NEST80: u16 = 0x4610;
const P_BIDI: u16 = 0x2441;
const P_USE_GRID: u16 = 0x2447;
const P_KINSOKU: u16 = 0x2433;
const P_WORD_WRAP: u16 = 0x2434;
const P_OVERFLOW_PUNCT: u16 = 0x2435;
const P_TOP_LINE_PUNCT: u16 = 0x2436;
const P_AUTO_SPACE_DE: u16 = 0x2437;
const P_AUTO_SPACE_DN: u16 = 0x2438;
const P_ALIGN_FONT: u16 = 0x4439;
const P_FRAME_FLOW: u16 = 0x443A;

/// Word's 16-colour `Ico` palette ([MS-DOC] §2.9.135), 0 = automatic.
const ICO: [Rgb; 17] = [
    Rgb(0, 0, 0),
    Rgb(0, 0, 0),
    Rgb(0, 0, 255),
    Rgb(0, 255, 255),
    Rgb(0, 255, 0),
    Rgb(255, 0, 255),
    Rgb(255, 0, 0),
    Rgb(255, 255, 0),
    Rgb(255, 255, 255),
    Rgb(0, 0, 128),
    Rgb(0, 128, 128),
    Rgb(0, 128, 0),
    Rgb(128, 0, 128),
    Rgb(128, 0, 0),
    Rgb(128, 128, 0),
    Rgb(128, 128, 128),
    Rgb(192, 192, 192),
];

/// Highlight colours. TagCraft: by colour index (an Ico, [MS-DOC] §2.9.119), which is what
/// `sprmCHighlight` holds: 7 is yellow.
const HL: [Highlight; 17] = [
    Highlight::None,
    Highlight::Black,
    Highlight::Blue,
    Highlight::Turquoise,
    Highlight::BrightGreen,
    Highlight::Pink,
    Highlight::Red,
    Highlight::Yellow,
    Highlight::White,
    Highlight::DarkBlue,
    Highlight::Teal,
    Highlight::Green,
    Highlight::Violet,
    Highlight::DarkRed,
    Highlight::DarkYellow,
    Highlight::Gray50,
    Highlight::Gray25,
];

/// The `Ico` palette colour (0 = automatic → `None`).
pub(crate) fn ico(i: u8) -> Option<Rgb> {
    if i == 0 {
        return None;
    }
    ICO.get(i as usize).copied()
}

/// TagCraft: how much of a shading pattern is its foreground colour, in thousandths ([MS-DOC]
/// §2.9.121 Ipat): clear 0, solid 1000, the percentages as named (2 to 13 and 35 to 62). The
/// line and cross patterns (14 to 25 and their dark forms) are drawn as an even tone, a third or
/// a half foreground.
fn pattern_share(ipat: u16) -> u16 {
    const LOW: [u16; 14] = [0, 1000, 50, 100, 200, 250, 300, 400, 500, 600, 700, 750, 800, 900];
    const HIGH: [u16; 28] =
        [25, 75, 125, 150, 175, 225, 275, 325, 350, 375, 400, 425, 450, 475, 525, 550, 575, 600, 625, 650, 675, 725, 775, 825, 850, 875, 925, 975];
    match ipat {
        0..=13 => LOW.get(usize::from(ipat)).copied().unwrap_or(0),
        14..=19 => 333,
        20..=25 => 500,
        35..=62 => HIGH.get(usize::from(ipat) - 35).copied().unwrap_or(500),
        _ => 500,
    }
}

/// TagCraft: the one colour a shading shows as: `share` thousandths of `fore` over `back`.
/// Automatic (`None`) is black for the foreground and white (no fill when nothing is over it) for
/// the background.
fn shade(fore: Option<Rgb>, back: Option<Rgb>, share: u16) -> Option<Rgb> {
    match share {
        0 => back,
        1000.. => Some(fore.unwrap_or(Rgb::BLACK)),
        _ => {
            let (f, b) = (fore.unwrap_or(Rgb::BLACK), back.unwrap_or(Rgb::WHITE));
            let mix = |f: u8, b: u8| ((u32::from(f) * u32::from(share) + u32::from(b) * u32::from(1000 - share) + 500) / 1000) as u8;
            Some(Rgb(mix(f.0, b.0), mix(f.1, b.1), mix(f.2, b.2)))
        }
    }
}

/// TagCraft: the one colour a pattern of `fore` over `back` shows as, by its `Ipat`.
pub(crate) fn pattern_rgb(fore: Option<Rgb>, back: Option<Rgb>, ipat: u16) -> Option<Rgb> {
    shade(fore, back, pattern_share(ipat))
}

/// Background colour from a 10-byte `Shd`: cvFore, cvBack (COLORREFs), ipat. A solid pattern
/// shows the foreground, clear (0) the background (Word writes a plain cell fill as clear with
/// cvBack), and a percentage the two mixed; nil (0xFFFF) is no fill.
pub(crate) fn shd_rgb(b: &[u8]) -> Option<Rgb> {
    let cv = |b: &[u8]| -> Option<Rgb> {
        match b {
            [_, _, _, 0xFF] => None, // fAuto
            [r, g, bl, _] => Some(Rgb(*r, *g, *bl)),
            _ => None,
        }
    };
    let ipat = b.get(8..10).map(|x| u16::from_le_bytes([x[0], x[1]]))?;
    if ipat == 0xFFFF {
        return None;
    }
    shade(cv(b.get(0..4)?), cv(b.get(4..8)?), pattern_share(ipat))
}

/// Background colour from a 2-byte `Shd80` (icoFore, icoBack, ipat bit-fields), read as
/// [`shd_rgb`] reads a `Shd`; ico 0 is automatic.
pub(crate) fn shd80_rgb(b: &[u8]) -> Option<Rgb> {
    let v = u16::from_le_bytes([*b.first()?, *b.get(1)?]);
    let fore = v & 0x1F;
    let back = (v >> 5) & 0x1F;
    if v == 0xFFFF {
        return None;
    }
    shade(ico(fore as u8), ico(back as u8), pattern_share(v >> 10))
}

/// After how text goes round a frame that keeps clear of others: the model has no place for that.
const APART: &str = " apart";

/// TagCraft: whether `prl` says something of the frame a paragraph is in.
pub(crate) fn is_frame(prl: &Prl) -> bool {
    matches!(prl.op, P_DXA_ABS | P_DYA_ABS | P_DXA_WIDTH | P_PC | P_WR | P_WHEIGHT_ABS | P_DYA_FROM_TEXT | P_DXA_FROM_TEXT | P_LOCKED)
}

/// TagCraft: the frame a paragraph is in, made on the first frame sprm with Word's defaults: placed
/// against the column and the paragraph, text wrapping around it.
fn frame(p: &mut ParaProps) -> &mut TextFrame {
    p.frame.get_or_insert_with(|| TextFrame { h_anchor: "text".into(), v_anchor: "text".into(), wrap: "around".into(), ..TextFrame::default() })
}

/// The model border style a `brcType` stands for ([MS-DOC] §2.9.22 BrcType; 0x02, thick, is in
/// the BRC of Microsoft's Word 97-2007 specification); 0x0B-0x13 are the thin/thick compound
/// lines. Types the model doesn't carry (3-D, inset/outset, art borders) draw as single lines.
fn brc_style(t: u8) -> BorderStyle {
    match t {
        0x00 => BorderStyle::None,
        0x02 => BorderStyle::Thick,
        0x03 => BorderStyle::Double,
        0x06 => BorderStyle::Dotted,
        0x07 | 0x16 => BorderStyle::Dashed,
        0x08 | 0x09 => BorderStyle::DotDash,
        0x0A => BorderStyle::Triple,
        0x0B => BorderStyle::ThinThickSmallGap,
        0x0C => BorderStyle::ThickThinSmallGap,
        0x0D => BorderStyle::ThinThickThinSmallGap,
        0x0E => BorderStyle::ThinThickMediumGap,
        0x0F => BorderStyle::ThickThinMediumGap,
        0x10 => BorderStyle::ThinThickThinMediumGap,
        0x11 => BorderStyle::ThinThickLargeGap,
        0x12 => BorderStyle::ThickThinLargeGap,
        0x13 => BorderStyle::ThinThickThinLargeGap,
        0x14 | 0x15 => BorderStyle::Wave,
        _ => BorderStyle::Single,
    }
}

/// The border width in points: `dptLineWidth` in 1/8-point steps from 2 to 96, as DOCX `w:sz`
/// reads (1-point steps for page borders, which never reach a paragraph property).
fn brc_width(t: u8, dpt: u8) -> f32 {
    match t.checked_sub(0x40) {
        // TagCraft: which of Word's pictures it is made of goes with it.
        Some(n) => word_shapes::lines::art_width(f32::from(dpt.min(31)), word_shapes::borderart::way(n).map(|_| n)),
        None => (f32::from(dpt.max(2)) / 8.0).min(12.0),
    }
}

/// TagCraft: a border's distance from the text, with the kinds of line the model has no name for and
/// the box's shadow kept in it.
fn brc_space(t: u8, tail: u8) -> f32 {
    word_shapes::lines::mark(f32::from(tail & 0x1F), word_shapes::lines::numbered(t), tail & 0x20 != 0)
}

/// TagCraft: a line on one side of a picture, from its Brc80; `None` for no line.
pub(crate) fn picture_side(brc: &[u8]) -> Option<word_shapes::framed::Side> {
    let border = brc80(brc).filter(Border::is_visible)?;
    Some(word_shapes::framed::Side::numbered(brc[1], border.width, border.color.unwrap_or(Rgb::BLACK)))
}

/// One border from a Brc80 operand ([MS-DOC] §2.9.18). All bits set means "no border"; a
/// truncated operand is ignored.
pub(crate) fn brc80(op: &[u8]) -> Option<Border> {
    let [dpt, ty, ico_index, tail, ..] = op else { return None };
    if [*dpt, *ty, *ico_index, *tail] == [0xFF; 4] {
        return Some(Border::default());
    }
    Some(Border { style: brc_style(*ty), width: brc_width(*ty, *dpt), color: ico(*ico_index), space: brc_space(*ty, *tail) })
}

/// One border from a `BrcOperand` ([MS-DOC] §2.9.21): cb(1, MUST be 8) + Brc(8).
fn brc(op: &[u8]) -> Option<Border> {
    if op.first() != Some(&8) {
        return None;
    }
    let b = op.get(1..9)?;
    if b.iter().all(|x| *x == 0xFF) {
        return Some(Border::default());
    }
    let color = match b.get(..4) {
        Some([0, 0, 0, 0]) => None, // automatic
        Some(px) => Some(Rgb(px[0], px[1], px[2])),
        None => None,
    };
    Some(Border { style: brc_style(b[5]), width: brc_width(b[5], b[4]), color, space: brc_space(b[5], b[6]) })
}

/// TagCraft: one border from the 8 bytes of a Brc (a table's and a cell's borders hold them bare).
pub(crate) fn brc_bytes(b: &[u8]) -> Option<Border> {
    let mut op = [8u8; 9];
    op[1..].copy_from_slice(b.get(..8)?);
    brc(&op)
}

/// Put a decoded border on the side its sprm names (`between` = the border between this
/// paragraph and the next).
fn set_border(p: &mut ParaProps, op: u16, b: Border) {
    let borders = p.borders.get_or_insert_with(Borders::default);
    let slot = match op {
        P_BRC_TOP80 | P_BRC_TOP => &mut borders.top,
        P_BRC_LEFT80 | P_BRC_LEFT => &mut borders.left,
        P_BRC_BOTTOM80 | P_BRC_BOTTOM => &mut borders.bottom,
        P_BRC_RIGHT80 | P_BRC_RIGHT => &mut borders.right,
        _ => &mut borders.between,
    };
    *slot = Some(b);
}

fn u16_of(p: &Prl) -> Option<u16> {
    match p.operand {
        [b0, b1, ..] => Some(u16::from_le_bytes([*b0, *b1])),
        _ => None,
    }
}

fn s16_of(p: &Prl) -> Option<i16> {
    u16_of(p).map(|v| v as i16)
}

fn set(props: &mut Option<bool>, t: Toggle, base: bool) {
    *props = Some(match t {
        Toggle::On => true,
        Toggle::Off => false,
        Toggle::Invert => !base,
        Toggle::Keep => return,
    });
}

/// Apply a character-property sprm. `base` carries the style-inherited values so toggle
/// operands can invert them; `fonts` maps sprmCRgFtc0 indices to names.
pub(crate) fn apply_char(p: &mut CharProps, prl: &Prl, base: &CharProps, fonts: &[String]) {
    let op = prl.op;
    match op {
        C_BOLD => set(&mut p.bold, sprm::toggle(prl), base.bold.unwrap_or(false)),
        C_ITALIC => set(&mut p.italic, sprm::toggle(prl), base.italic.unwrap_or(false)),
        C_STRIKE => set(&mut p.strike, sprm::toggle(prl), base.strike.unwrap_or(false)),
        C_SMALL_CAPS => set(&mut p.small_caps, sprm::toggle(prl), base.small_caps.unwrap_or(false)),
        C_CAPS => set(&mut p.caps, sprm::toggle(prl), base.caps.unwrap_or(false)),
        C_HIDDEN => set(&mut p.hidden, sprm::toggle(prl), base.hidden.unwrap_or(false)),
        C_KUL => {
            p.underline = match prl.operand.first().copied().unwrap_or(0) {
                0x00 => Some(Underline::None),
                0x01 => Some(Underline::Single),
                0x02 => Some(Underline::Words),
                0x03 => Some(Underline::Double),
                0x04 => Some(Underline::Dotted),
                0x06 => Some(Underline::Thick),
                0x07 => Some(Underline::Dash),
                0x09 => Some(Underline::DotDash),
                0x0A => Some(Underline::DotDotDash),
                0x0B => Some(Underline::Wave),
                0x14 => Some(Underline::Dotted),
                0x17 => Some(Underline::DashHeavy),
                0x18 => Some(Underline::Dash),
                0x19 => Some(Underline::DotDash),
                0x1A => Some(Underline::DotDotDash),
                // TagCraft: 0x1B is a heavy wave, 0x2B two of them, 0x27 and 0x37 long dashes.
                0x1B => Some(Underline::Wave),
                0x2B => Some(Underline::DoubleWave),
                0x27 => Some(Underline::Dash),
                0x37 => Some(Underline::DashHeavy),
                _ => Some(Underline::Single),
            };
        }
        C_ICO => {
            if let Some(rgb) = ICO.get(prl.operand.first().copied().unwrap_or(0) as usize) {
                p.color = Some(if rgb == &Rgb::BLACK && prl.operand.first() == Some(&0) { TextColor::Auto } else { TextColor::Rgb(*rgb) });
            }
        }
        C_CR => {
            // COLORREF 0x00BBGGRR, stored little-endian: operand bytes are R, G, B.
            // TagCraft: 0xFF in the last byte is automatic.
            match prl.operand {
                [_, _, _, 0xFF] => p.color = Some(TextColor::Auto),
                [r, g, b, ..] => p.color = Some(TextColor::Rgb(Rgb(*r, *g, *b))),
                _ => {}
            }
        }
        C_HPS => {
            if let Some(hps) = u16_of(prl) {
                p.size = Some((hps as f32 / 2.0).clamp(1.0, 1638.0));
            }
        }
        C_HPS_POS => {
            // An exact raise or lower in half-points: the run's `w:position`, not a
            // superscript — which would lose the amount (#7132). Superscript and subscript
            // come from `iss` below.
            if let Some(pos) = s16_of(prl) {
                p.position = Some((f32::from(pos) / 2.0).clamp(-1584.0, 1584.0));
            }
        }
        C_ISS => match prl.operand.first().copied() {
            Some(1) => p.vert_align = Some(VertAlign::Superscript),
            Some(2) => p.vert_align = Some(VertAlign::Subscript),
            Some(_) => p.vert_align = Some(VertAlign::Baseline),
            None => {}
        },
        C_DXA_SPACE => {
            if let Some(tw) = s16_of(prl).filter(|tw| (-31_680..=31_680).contains(tw)) {
                p.spacing = Some(tw as f32 / 20.0);
            }
        }
        C_CHAR_SCALE => {
            if let Some(pct) = u16_of(prl).filter(|pct| (1..=600).contains(pct)) {
                p.scale = Some(pct as f32);
            }
        }
        C_HPS_KERN => {
            if let Some(hps) = s16_of(prl).filter(|hps| (0..=3276).contains(hps)) {
                p.kern = Some(hps as f32 / 2.0);
            }
        }
        C_FTC0 => {
            if let Some(name) = u16_of(prl).and_then(|i| fonts.get(i as usize)) {
                p.font = Some(name.clone());
            }
        }
        C_FTC1 => {
            if let Some(name) = u16_of(prl).and_then(|i| fonts.get(i as usize)) {
                p.font_ea = Some(name.clone());
            }
        }
        C_FTC_BI => {
            if let Some(name) = u16_of(prl).and_then(|i| fonts.get(i as usize)) {
                p.font_cs = Some(name.clone());
            }
        }
        C_HIGHLIGHT => {
            if let Some(h) = HL.get(prl.operand.first().copied().unwrap_or(0) as usize) {
                p.highlight = Some(*h);
            }
        }
        C_ISTD | C_ISTD_PERMUTE => {} // `character_style` applies the style, where the styles are at hand
        // TagCraft: double strikethrough, outline, shadow, emboss and engrave, and a shading and a
        // border of the characters' own.
        C_D_STRIKE => set(&mut p.double_strike, sprm::toggle(prl), base.double_strike.unwrap_or(false)),
        C_OUTLINE => set(&mut p.outline, sprm::toggle(prl), base.outline.unwrap_or(false)),
        C_SHADOW => set(&mut p.shadow, sprm::toggle(prl), base.shadow.unwrap_or(false)),
        C_EMBOSS => set(&mut p.emboss, sprm::toggle(prl), base.emboss.unwrap_or(false)),
        C_IMPRINT => set(&mut p.engrave, sprm::toggle(prl), base.engrave.unwrap_or(false)),
        C_SHD80 => p.shading = word_shapes::shade::said(shd80_rgb(prl.operand)),
        C_SHD => p.shading = word_shapes::shade::said(prl.operand.get(1..).and_then(shd_rgb)),
        C_BRC80 => p.border = brc80(prl.operand),
        C_BRC => p.border = brc(prl.operand),
        C_LID0_80 | C_LID0 => p.lang = u16_of(prl).and_then(crate::lang::tag),
        C_LID1_80 | C_LID1 => p.lang_ea = u16_of(prl).and_then(crate::lang::tag),
        C_LID_BI => {
            let letters = word_shapes::letters::Letters::take(&mut p.lang_bidi);
            p.lang_bidi = letters.keep(u16_of(prl).and_then(crate::lang::tag));
        }
        C_IDCT_HINT => {
            let letters = word_shapes::letters::Letters::take(&mut p.lang_bidi);
            p.lang_bidi = word_shapes::letters::Letters { east_asian: prl.operand.first() == Some(&1), ..letters }.keep(p.lang_bidi.take());
        }
        C_FIT_TEXT => {
            // cb, the width in twips, the number the runs that fill it together share
            let part = |at: usize| prl.operand.get(at..at + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            let width = part(1).and_then(|w| u32::try_from(w).ok()).filter(|w| (1..=31680).contains(w));
            let letters = word_shapes::letters::Letters::take(&mut p.lang_bidi);
            let fit = width.map(|width| word_shapes::letters::Fit { width, id: part(5) });
            p.lang_bidi = word_shapes::letters::Letters { fit, ..letters }.keep(p.lang_bidi.take());
        }
        C_BIDI => set(&mut p.rtl, sprm::toggle(prl), base.rtl.unwrap_or(false)),
        C_BOLD_BI => set(&mut p.bold_cs, sprm::toggle(prl), base.bold_cs.unwrap_or(false)),
        C_ITALIC_BI => set(&mut p.italic_cs, sprm::toggle(prl), base.italic_cs.unwrap_or(false)),
        C_COMPLEX => set(&mut p.cs, sprm::toggle(prl), base.cs.unwrap_or(false)),
        C_USE_GRID => set(&mut p.snap_to_grid, sprm::toggle(prl), base.snap_to_grid.unwrap_or(true)),
        C_HPS_BI => {
            if let Some(hps) = u16_of(prl).filter(|hps| (1..=3276).contains(hps)) {
                p.size_cs = Some(f32::from(hps) / 2.0);
            }
        }
        C_CV_UL => {
            if let [r, g, b, auto, ..] = prl.operand {
                p.underline_color = (*auto != 0xFF).then_some(Rgb(*r, *g, *b));
            }
        }
        C_KCD => {
            p.emphasis = Some(match prl.operand.first() {
                Some(1) => EmphasisMark::Dot,
                Some(2) => EmphasisMark::Comma,
                Some(3) => EmphasisMark::Circle,
                Some(4) => EmphasisMark::UnderDot,
                _ => EmphasisMark::None,
            });
        }
        // [MS-DOC] FarEastLayoutOperand: cb, what is done (1 upright in a vertical line, 2 two lines
        // in one), its options (the brackets round two lines, or made to fit the line), a number.
        C_FE_LAYOUT => {
            if let [6, kind, options, id @ ..] = prl.operand
                && let [a, b, c, d] = *id
            {
                let mut layout = EastAsianLayout { id: Some(i32::from_le_bytes([a, b, c, d])), ..Default::default() };
                if kind & 1 != 0 {
                    layout.vert = Some(true);
                    layout.vert_compress = Some(*options != 0);
                }
                if kind & 2 != 0 {
                    layout.combine = Some(true);
                    layout.combine_brackets = Some(match options & 7 {
                        1 => CombineBrackets::Round,
                        2 => CombineBrackets::Square,
                        3 => CombineBrackets::Angle,
                        4 => CombineBrackets::Curly,
                        _ => CombineBrackets::None,
                    });
                }
                p.east_asian_layout = (kind & 3 != 0).then_some(layout);
            }
        }
        C_LBC => {
            p.break_clear = match prl.operand.first() {
                Some(1) => Some(BreakClear::Left),
                Some(2) => Some(BreakClear::Right),
                Some(3) => Some(BreakClear::All),
                _ => None,
            };
            // TagCraft: for the layout, whose model has no name for it.
            let below = word_shapes::letters::Below::numbered(prl.operand.first().copied().unwrap_or(0));
            let letters = word_shapes::letters::Letters::take(&mut p.lang_bidi);
            p.lang_bidi = word_shapes::letters::Letters { below, ..letters }.keep(p.lang_bidi.take());
        }
        // What came before is taken off, but for the text's direction, highlight and mark-up.
        C_PLAIN => {
            *p = CharProps {
                rtl: p.rtl,
                highlight: p.highlight,
                sym_font: p.sym_font.take(),
                ins: p.ins,
                del: p.del,
                link: p.link.take(),
                link_location: p.link_location.take(),
                ..Default::default()
            }
        }
        _ => {}
    }
}

/// Custom tab stops from `sprmPChgTabsPapx` / `sprmPChgTabs` ([MS-DOC] PChgTabsPapxOperand,
/// PChgTabsOperand): the stops removed become `Clear` stops (they hide inherited ones) and the
/// stops added carry their alignment and leader (TBD: jc in bits 0–2, tlc in bits 3–5).
fn change_tabs(p: &mut ParaProps, prl: &Prl) {
    let op = prl.operand;
    let i16_at = |i: usize| op.get(i..i + 2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 20.0);
    // Both operands start with cb; sprmPChgTabs's removals also carry a "close" distance each.
    let close = prl.op == sprm::P_CHG_TABS;
    let mut at = 1;
    let Some(&del) = op.get(at) else { return };
    let del = usize::from(del.min(64));
    at += 1;
    let mut removed = Vec::with_capacity(del);
    for k in 0..del {
        if let Some(x) = i16_at(at + 2 * k) {
            removed.push(x);
        }
    }
    at += 2 * del * if close { 2 } else { 1 };
    let Some(&add) = op.get(at) else { return };
    let add = usize::from(add.min(64));
    at += 1;
    let mut tabs = p.tabs.take().unwrap_or_default();
    // Removed within 25 twips (1.25 pt), as the format says.
    tabs.retain(|t| !removed.iter().any(|x| (t.pos - x).abs() <= 1.25));
    for x in removed {
        tabs.push(TabStop { pos: x, align: TabAlign::Clear, leader: TabLeader::None });
    }
    for k in 0..add {
        let (Some(pos), Some(&tbd)) = (i16_at(at + 2 * k), op.get(at + 2 * add + k)) else { break };
        let align = match tbd & 7 {
            1 => TabAlign::Center,
            2 => TabAlign::Right,
            3 => TabAlign::Decimal,
            4 => TabAlign::Bar,
            _ => TabAlign::Left,
        };
        let leader = match (tbd >> 3) & 7 {
            1 => TabLeader::Dot,
            2 => TabLeader::Hyphen,
            3 | 4 => TabLeader::Underscore,
            5 => TabLeader::MiddleDot,
            _ => TabLeader::None,
        };
        tabs.retain(|t| (t.pos - pos).abs() > 0.05);
        tabs.push(TabStop { pos, align, leader });
    }
    tabs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    p.tabs = Some(tabs);
}

/// TagCraft: the paragraph's side where only the older sprmPJc80 names it: that one means the
/// page's left and right, the model the start and the end of a line, which a right-to-left
/// paragraph has the other way round.
pub(crate) fn sides_by_direction(p: &mut ParaProps, grpprl: &[u8]) {
    let said = |op| sprm::iter(grpprl).any(|prl| prl.op == op);
    if p.bidi == Some(true) && said(P_JC80) && !said(P_JC) {
        p.align = match p.align {
            Some(Align::Left) => Some(Align::Right),
            Some(Align::Right) => Some(Align::Left),
            other => other,
        };
    }
}

/// TagCraft: the paragraph sprms of `grpprl`. The older of the two sprms that add to the left indent
/// is left out where the newer one is there.
pub(crate) fn para_prls(grpprl: &[u8]) -> impl Iterator<Item = Prl<'_>> {
    let nested = sprm::iter(grpprl).any(|prl| prl.op == P_NEST);
    sprm::iter(grpprl).filter(move |prl| prl.sgc() == 1 && !(nested && prl.op == P_NEST80))
}

/// TagCraft: a one-byte yes or no.
fn on(prl: &Prl) -> Option<bool> {
    prl.operand.first().map(|&v| v != 0)
}

/// Apply a paragraph-property sprm.
pub(crate) fn apply_para(p: &mut ParaProps, prl: &Prl) {
    let tw = |v: i32| (v as f32 / 20.0).clamp(-1000.0, 1000.0);
    let s16 = |prl: &Prl| -> Option<i16> { u16_of(prl).map(|v| v as i16) };
    match prl.op {
        sprm::P_CHG_TABS | sprm::P_CHG_TABS_PAPX => change_tabs(p, prl),
        P_JC | P_JC80 => {
            p.align = match prl.operand.first().copied().unwrap_or(0) {
                1 => Some(Align::Center),
                2 => Some(Align::Right),
                // TagCraft: 4 and up are other kinds of justified text: in sprmPJc80 pressed together
                // or not, in sprmPJc with long joining strokes (5, 7 and 8) or spread out (4 and 9).
                3 => Some(Align::Justify),
                4 | 5 if prl.op == P_JC80 => Some(Align::Justify),
                5 | 7 | 8 => Some(Align::Justify),
                4 | 9 => Some(Align::Distribute),
                _ => Some(Align::Left),
            };
            p.kashida = match prl.operand.first() {
                Some(5) if prl.op == P_JC => Some(Kashida::Medium),
                Some(7) if prl.op == P_JC => Some(Kashida::Long),
                Some(8) if prl.op == P_JC => Some(Kashida::Short),
                _ => None,
            };
        }
        P_DXA_LEFT | P_DXA_LEFT80 => {
            if let Some(v) = s16(prl) {
                p.indent_left = Some(tw(v as i32));
            }
        }
        P_DXA_RIGHT | P_DXA_RIGHT80 => {
            if let Some(v) = s16(prl) {
                p.indent_right = Some(tw(v as i32));
            }
        }
        // A two-byte operand, like the other indents (spra 4).
        P_DXA_FIRST | P_DXA_FIRST80 => {
            if let Some(v) = s16(prl) {
                p.indent_first = Some(tw(v as i32));
            }
        }
        P_DXC_RIGHT | P_DXC_LEFT | P_DXC_FIRST => {
            if let Some(v) = s16(prl) {
                let chars = Some(f32::from(v) / 100.0);
                match prl.op {
                    P_DXC_RIGHT => p.indent_right_chars = chars,
                    P_DXC_LEFT => p.indent_left_chars = chars,
                    _ => p.indent_first_chars = chars,
                }
            }
        }
        P_DYA_BEFORE => {
            if let Some(v) = s16(prl) {
                p.space_before = Some((v as f32 / 20.0).clamp(0.0, 3168.0));
            }
        }
        P_DYA_AFTER => {
            if let Some(v) = s16(prl) {
                p.space_after = Some((v as f32 / 20.0).clamp(0.0, 3168.0));
            }
        }
        // In lines of twelve points, as in a .docx file; the space in points that Word writes with it
        // is of the lines the document has, and goes before it.
        P_DYL_BEFORE | P_DYL_AFTER => {
            if let Some(v) = s16(prl).filter(|v| *v > 0) {
                let own = if prl.op == P_DYL_BEFORE { &mut p.space_before } else { &mut p.space_after };
                own.get_or_insert((f32::from(v) * 0.12).min(3168.0));
            }
        }
        // LSPD ([MS-DOC] §2.9.150): a signed dyaLine, then fMultLinespace. In lines (240ths) when
        // fMultLinespace is 1; else twips, at least when positive and exactly when negative.
        P_DYA_LINE => {
            if let Some(v) = s16(prl) {
                let mult = prl.operand.get(2..4).is_some_and(|b| b == [1, 0]);
                let v = f32::from(v);
                p.line_spacing = Some(if mult {
                    LineSpacing::Multiple((v.abs() / 240.0).clamp(0.06, 132.0))
                } else if v < 0.0 {
                    LineSpacing::Exactly((-v / 20.0).clamp(0.7, 1584.0))
                } else {
                    LineSpacing::AtLeast((v / 20.0).clamp(0.0, 1584.0))
                });
            }
        }
        P_KEEP => p.keep_lines = Some(matches!(sprm::toggle(prl), Toggle::On)),
        P_KEEP_FOLLOW => p.keep_next = Some(matches!(sprm::toggle(prl), Toggle::On)),
        P_PAGE_BREAK_BEFORE => p.page_break_before = Some(matches!(sprm::toggle(prl), Toggle::On)),
        P_OUTLVL => {
            if let Some(&l) = prl.operand.first() {
                p.outline_level = Some(l.min(9)); // TagCraft: 9 is body text
            }
        }
        P_BRC_TOP80 | P_BRC_LEFT80 | P_BRC_BOTTOM80 | P_BRC_RIGHT80 | P_BRC_BETWEEN80 => {
            if let Some(b) = brc80(prl.operand) {
                set_border(p, prl.op, b);
            }
        }
        P_BRC_TOP | P_BRC_LEFT | P_BRC_BOTTOM | P_BRC_RIGHT | P_BRC_BETWEEN => {
            if let Some(b) = brc(prl.operand) {
                set_border(p, prl.op, b);
            }
        }
        // TagCraft: from here on.
        P_SHD80 => p.shading = word_shapes::shade::said(shd80_rgb(prl.operand)),
        P_SHD => p.shading = word_shapes::shade::said(prl.operand.get(1..).and_then(shd_rgb)),
        P_CONTEXTUAL_SPACING => p.contextual_spacing = on(prl),
        P_BEFORE_AUTO => p.space_before_auto = on(prl),
        P_AFTER_AUTO => p.space_after_auto = on(prl),
        P_MIRROR_INDENTS => p.mirror_indents = on(prl),
        P_ADJUST_RIGHT => p.adjust_right_indent = on(prl),
        // Added to the left indent.
        P_NEST | P_NEST80 => {
            if let Some(v) = s16(prl) {
                p.indent_left = Some((p.indent_left.unwrap_or(0.0) + tw(i32::from(v))).clamp(0.0, 1000.0));
            }
        }
        P_BIDI => p.bidi = on(prl),
        P_USE_GRID => p.snap_to_grid = on(prl),
        P_KINSOKU => p.kinsoku = on(prl),
        P_WORD_WRAP => p.word_wrap = on(prl),
        P_OVERFLOW_PUNCT => p.overflow_punct = on(prl),
        P_TOP_LINE_PUNCT => p.top_line_punct = on(prl),
        P_AUTO_SPACE_DE => p.auto_space_de = on(prl),
        P_AUTO_SPACE_DN => p.auto_space_dn = on(prl),
        P_ALIGN_FONT => {
            p.text_alignment = Some(match prl.operand.first() {
                Some(0) => TextAlignment::Top,
                Some(1) => TextAlignment::Center,
                Some(2) => TextAlignment::Baseline,
                Some(3) => TextAlignment::Bottom,
                _ => TextAlignment::Auto,
            });
        }
        // [MS-DOC] FrameTextFlowOperand: down the page (bit 0), or up it (bit 1 as well), and
        // whether its letters are turned (bit 2).
        P_FRAME_FLOW => {
            p.text_direction = prl.operand.first().and_then(|v| match v & 7 {
                1 | 5 => Some(ParagraphTextDirection::TbRl),
                3 | 7 => Some(ParagraphTextDirection::BtLr),
                4 => Some(ParagraphTextDirection::LrTbV),
                _ => None,
            });
        }
        P_WIDOW_CONTROL => p.widow_control = prl.operand.first().map(|&v| v != 0),
        P_NO_AUTO_HYPH => p.suppress_hyphens = prl.operand.first().map(|&v| v != 0),
        P_NO_LINE_NUMB => p.suppress_line_numbers = prl.operand.first().map(|&v| v != 0),
        // A frame's horizontal place ([MS-DOC] §2.9.341 XAS_plusOne): 0 at the left, -4 centred,
        // -8 at the right, -12 inside, -16 outside; any other value a distance.
        P_DXA_ABS => {
            if let Some(v) = s16(prl) {
                let f = frame(p);
                f.x_align = match v {
                    0 => Some("left"),
                    -4 => Some("center"),
                    -8 => Some("right"),
                    -12 => Some("inside"),
                    -16 => Some("outside"),
                    _ => None,
                }
                .map(str::to_owned);
                // A distance is stored one twip more than it is.
                f.x = if f.x_align.is_none() { tw(i32::from(v) - i32::from(v > 0)) } else { 0.0 };
            }
        }
        // Its vertical place (§2.9.343 YAS_plusOne): 0 where the paragraph is, -4 at the top, -8
        // centred, -12 at the bottom, -16 inside, -20 outside; any other value a distance.
        P_DYA_ABS => {
            if let Some(v) = s16(prl) {
                let f = frame(p);
                f.y_align = match v {
                    -4 => Some("top"),
                    -8 => Some("center"),
                    -12 => Some("bottom"),
                    -16 => Some("inside"),
                    -20 => Some("outside"),
                    _ => None,
                }
                .map(str::to_owned);
                f.y = if f.y_align.is_none() { tw(i32::from(v) - i32::from(v > 0)) } else { 0.0 };
            }
        }
        P_DXA_WIDTH => {
            if let Some(v) = s16(prl).filter(|&v| v > 0) {
                frame(p).w = Some(tw(i32::from(v)));
            }
        }
        // What the place is measured from (§2.9.202 PositionCodeOperand): vertically (bits 4 and
        // 5) the margin, the page or the paragraph; horizontally (bits 6 and 7) the column, the
        // margin or the page.
        P_PC => {
            if let Some(&v) = prl.operand.first() {
                let f = frame(p);
                f.v_anchor = match (v >> 4) & 3 {
                    0 => "margin",
                    1 => "page",
                    _ => "text",
                }
                .into();
                f.h_anchor = match (v >> 6) & 3 {
                    1 => "margin",
                    2 => "page",
                    _ => "text",
                }
                .into();
            }
        }
        // How text goes round it (§2.9.340 sprmPWr): 0 as Word chooses, 1 not beside it, 2 around
        // it, 3 no wrapping, 4 tightly, 5 through it.
        P_NO_OVERLAP => {
            if let Some(f) = p.frame.as_mut() {
                let wrap = f.wrap.trim_end_matches(APART).to_string();
                f.wrap = if prl.operand.first() == Some(&1) { wrap + APART } else { wrap };
            }
        }
        P_WR => {
            if let Some(&v) = prl.operand.first() {
                let apart = p.frame.as_ref().is_some_and(|f| f.wrap.ends_with(APART));
                frame(p).wrap = match v {
                    0 => "auto",
                    1 => "notBeside",
                    3 => "none",
                    4 => "tight",
                    5 => "through",
                    _ => "around",
                }
                .into();
                if apart {
                    frame(p).wrap.push_str(APART);
                }
            }
        }
        // Its height (§2.9.339 WHeightAbs): bit 15 set, at least; clear, exactly.
        P_WHEIGHT_ABS => {
            if let Some(v) = u16_of(prl) {
                let f = frame(p);
                let h = v & 0x7FFF;
                f.h = (h > 0).then(|| tw(i32::from(h)));
                f.h_exact = v & 0x8000 == 0 && h > 0;
            }
        }
        P_DYA_FROM_TEXT => {
            if let Some(v) = s16(prl) {
                frame(p).v_space = tw(i32::from(v)).max(0.0);
            }
        }
        P_DXA_FROM_TEXT => {
            if let Some(v) = s16(prl) {
                frame(p).h_space = tw(i32::from(v)).max(0.0);
            }
        }
        P_LOCKED => {
            if let Some(&v) = prl.operand.first() {
                frame(p).anchor_lock = Some(v != 0);
            }
        }
        // A dropped capital (§2.9.71 DCS): its kind in bits 0 to 2 (1 in the text, 2 in the
        // margin), the lines it drops over in bits 3 to 7.
        P_DCS => {
            if let Some(v) = u16_of(prl) {
                let (kind, lines) = (v & 7, (v >> 3) & 0x1F);
                if matches!(kind, 1 | 2) {
                    p.drop_cap = Some((lines as u8).clamp(1, 10));
                    p.drop_cap_margin = (kind == 2).then_some(true);
                }
            }
        }
        _ => {}
    }
}

/// TagCraft: the list a grpprl of paragraph sprms puts its paragraph in (sprmPIlfo and
/// sprmPIlvl), as a style's own formatting can: `Some(None)` takes the paragraph out of the
/// list its base style is in, `None` says nothing.
pub(crate) fn list_of(grpprl: &[u8]) -> Option<Option<NumRef>> {
    let (mut ilvl, mut ilfo) = (0u8, None);
    for prl in sprm::iter(grpprl) {
        match prl.op {
            P_ILVL => ilvl = prl.operand.first().copied().unwrap_or(0).min(8),
            P_ILFO => ilfo = s16_of(&prl),
            _ => {}
        }
    }
    let ilfo = i32::from(ilfo?);
    Some(match ilfo {
        0x0001..=0x07FE | -0x07FE..=-1 => Some(NumRef { num: ilfo.unsigned_abs(), level: ilvl }),
        _ => None,
    })
}

/// TagCraft: puts character style `istd` on `p`, over the paragraph style's formatting in `base`
/// ([MS-DOC] §2.4.6.2): what the style and the styles it is based on set. A toggle such as bold that
/// the paragraph style has on too is switched off by it, as Word shows it. `base` becomes the two
/// styles' formatting together, which the toggles after it are read against.
pub(crate) fn character_style(p: &mut CharProps, base: &mut CharProps, istd: u16, raw: &[crate::stsh::RawStyle], fonts: &[String]) {
    // Style 10 is Default Paragraph Font: the paragraph style's formatting and nothing else.
    if raw.get(usize::from(istd)).is_none_or(|s| s.stk != 2) {
        return;
    }
    let under = base.clone();
    let mut own = CharProps::default();
    let chain = style_chain(raw, usize::from(istd));
    for style in chain.into_iter().filter_map(|i| raw.get(i)).filter(|s| s.stk == 2) {
        apply_chain(&mut own, &style.chpx, fonts);
        for prl in sprm::iter(&style.chpx).filter(|prl| prl.sgc() == 2 && !is_toggle(prl.op)) {
            apply_char(p, &prl, &under, fonts);
            apply_char(base, &prl, &under, fonts);
        }
    }
    type Toggled = fn(&mut CharProps) -> &mut Option<bool>;
    let toggles: [Toggled; 11] = [
        |c| &mut c.bold,
        |c| &mut c.italic,
        |c| &mut c.strike,
        |c| &mut c.double_strike,
        |c| &mut c.small_caps,
        |c| &mut c.caps,
        |c| &mut c.hidden,
        |c| &mut c.outline,
        |c| &mut c.shadow,
        |c| &mut c.emboss,
        |c| &mut c.engrave,
    ];
    for toggle in toggles {
        if let Some(on) = *toggle(&mut own) {
            let slot = toggle(base);
            let both = Some(slot.unwrap_or(false) != on);
            *slot = both;
            *toggle(p) = both;
        }
    }
}

/// Whether a character sprm is one of the toggles a character style and a paragraph style combine.
fn is_toggle(op: u16) -> bool {
    matches!(op, C_BOLD | C_ITALIC | C_STRIKE | C_D_STRIKE | C_SMALL_CAPS | C_CAPS | C_HIDDEN | C_OUTLINE | C_SHADOW | C_EMBOSS | C_IMPRINT)
}

/// Build the model stylesheet: resolve each raw style's chain (base → this) and the ids we
/// reference from paragraphs.
pub(crate) fn stylesheet(raw: &[crate::stsh::RawStyle], fonts: &[String], standard: crate::stsh::StandardFonts) -> StyleSheet {
    let mut sheet = StyleSheet::empty();
    // Word's base character properties: the stylesheet's standard fonts (Aptos in a Word 365
    // file, whose font table still starts with Times New Roman, #5066), else font index 0 of the
    // table; 10 pt ([MS-DOC] sprmCHps).
    let font = |i: Option<u16>| i.and_then(|i| fonts.get(usize::from(i))).cloned();
    sheet.default_chr.font = font(standard.ascii).or_else(|| fonts.first().cloned());
    sheet.default_chr.font_ea = font(standard.east_asian);
    sheet.default_chr.font_cs = font(standard.bidi);
    if sheet.default_chr.size.is_none() {
        sheet.default_chr.size = Some(10.0);
    }
    for (istd, st) in raw.iter().enumerate() {
        if st.name.is_empty() {
            continue;
        }
        let id = style_id(&st.name);
        let kind = match st.stk {
            2 => StyleKind::Character,
            3 => StyleKind::Table,
            4 => StyleKind::Numbering,
            _ => StyleKind::Paragraph,
        };
        let base = base_of(raw, istd).and_then(|i| raw.get(i)).map(|b| style_id(&b.name));
        // Inherit: properties come from the base chain, root first, then our own grpprls.
        let mut chr = CharProps::default();
        let mut para = ParaProps::default();
        for s in style_chain(raw, istd).into_iter().filter_map(|i| raw.get(i)) {
            apply_chain(&mut chr, &s.chpx, fonts);
            apply_chain_para(&mut para, &s.papx);
            // TagCraft: the list a style puts its paragraphs in.
            if let Some(list) = list_of(&s.papx) {
                // list 0 takes them out of the list a base style is in
                para.numbering = list.or(para.numbering.map(|_| NumRef { num: 0, level: 0 }));
            }
        }
        if para.outline_level.is_none() && kind == StyleKind::Paragraph {
            let h = heading_level(&st.name);
            if h > 0 {
                para.outline_level = Some(h - 1);
            }
        }
        // TagCraft: the document's language is its Normal style's (the first style), as a .docx
        // file's is its defaults'.
        if istd == 0 {
            sheet.default_chr.lang = chr.lang.clone();
            sheet.default_chr.lang_ea = chr.lang_ea.clone();
            sheet.default_chr.lang_bidi = chr.lang_bidi.clone();
        }
        let style = Style { id, name: display_name(&st.name), kind, based_on: base, chr, para, ..Default::default() };
        // TagCraft: what a table style gives its tables.
        if kind == StyleKind::Table {
            sheet.styles.extend(crate::tablestyle::both(style, st, fonts));
        } else {
            sheet.styles.push(style);
        }
    }
    sheet
}

/// Most `istdBase` links followed; a longer chain (or a cycle) in a corrupt file stops there.
const MAX_STYLE_DEPTH: usize = 16;

/// The parent of style `istd`: its zero-based `istdBase` ([MS-DOC] §2.9.260), when that names
/// another existing, named style (0x0FFF means none).
fn base_of(raw: &[crate::stsh::RawStyle], istd: usize) -> Option<usize> {
    let b = raw.get(istd)?.istd_base;
    let b = usize::from(b);
    (b != 0x0FFF && b != istd && raw.get(b).is_some_and(|s| !s.name.is_empty())).then_some(b)
}

/// Style `istd` and its ancestors, root first and `istd` last. Cycles and chains deeper than
/// [`MAX_STYLE_DEPTH`] are cut.
fn style_chain(raw: &[crate::stsh::RawStyle], istd: usize) -> Vec<usize> {
    let mut chain = vec![istd];
    let mut cur = istd;
    while chain.len() < MAX_STYLE_DEPTH {
        let Some(b) = base_of(raw, cur) else { break };
        if chain.contains(&b) {
            break;
        }
        chain.push(b);
        cur = b;
    }
    chain.reverse();
    chain
}

/// The style-id form of a stored (lower-case) built-in name, matching the docx reader's ids.
pub(crate) fn style_id(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "normal" => "Normal".into(),
        "title" => "Title".into(),
        "subtitle" => "Subtitle".into(),
        "quote" | "body text" | "body text 2" | "body text 3" | "body text indent" | "body text indent 2" | "body text indent 3" => {
            let mut c = lower.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        }
        "default paragraph font" => "Default Paragraph Font".into(),
        _ => {
            let mut out = String::with_capacity(name.len());
            let mut up = true;
            for ch in name.trim().chars() {
                if ch == ' ' {
                    up = true;
                    out.push(ch);
                } else if up {
                    out.extend(ch.to_uppercase());
                    up = false;
                } else {
                    out.push(ch);
                }
            }
            out
        }
    }
}

/// "heading 3" → 3; 0 when not a heading.
fn heading_level(name: &str) -> u8 {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_prefix("heading ").and_then(|d| d.parse().ok()).filter(|&l: &u8| (1..=9).contains(&l)).unwrap_or(0)
}

fn display_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    let h = heading_level(&lower);
    if h > 0 {
        return format!("Heading {h}");
    }
    match lower.as_str() {
        "body text" => "Body Text".into(),
        _ => style_id(name),
    }
}

/// Apply a grpprl of character sprms with a toggle base.
pub(crate) fn apply_chain(chr: &mut CharProps, grpprl: &[u8], fonts: &[String]) {
    let base = chr.clone();
    for prl in sprm::iter(grpprl) {
        if prl.sgc() == 2 {
            apply_char(chr, &prl, &base, fonts);
        }
    }
}

/// Apply a grpprl of paragraph sprms.
pub(crate) fn apply_chain_para(para: &mut ParaProps, grpprl: &[u8]) {
    for prl in para_prls(grpprl) {
        apply_para(para, &prl);
    }
    sides_by_direction(para, grpprl);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(grpprl: &[u8]) -> ParaProps {
        let mut p = ParaProps::default();
        apply_chain_para(&mut p, grpprl);
        p
    }

    fn chars(grpprl: &[u8]) -> CharProps {
        let mut p = CharProps::default();
        apply_chain(&mut p, grpprl, &[]);
        p
    }

    #[test]
    fn the_width_a_run_fills_is_kept_behind_its_language() {
        use word_shapes::letters::{Fit, Letters};
        let mut kept = chars(&[0x76, 0xCA, 8, 0x60, 0x09, 0, 0, 0xFE, 0xFF, 0xFF, 0xFF, 0x5F, 0x48, 0x0D, 0x04]).lang_bidi;
        assert_eq!(Letters::take(&mut kept).fit, Some(Fit { width: 2400, id: Some(-2) }));
        assert_eq!(kept.as_deref(), Some("he-IL"));
        assert_eq!(chars(&[0x76, 0xCA, 8, 0, 0, 0, 0, 1, 0, 0, 0]).lang_bidi, None, "no width");
    }

    #[test]
    fn a_style_can_take_its_paragraphs_out_of_the_list_of_the_one_it_is_based_on() {
        let style = |name: &str, istd_base: u16, papx: &[u8]| crate::stsh::RawStyle { stk: 1, istd_base, name: name.into(), papx: papx.to_vec(), chpx: Vec::new(), tapx: Vec::new() };
        let raw = [
            style("Normal", 0x0FFF, &[]),
            style("Numbered", 0, &[0x0A, 0x26, 1, 0x0B, 0x46, 8, 0]),
            style("Cancelled", 1, &[0x0B, 0x46, 0, 0]),
            style("Inherits it", 2, &[]),
            style("Plain", 0, &[0x0B, 0x46, 0, 0]),
        ];
        let sheet = stylesheet(&raw, &[], Default::default());
        let list = |name: &str| sheet.styles.iter().find(|s| s.id == style_id(name)).expect("the style").para.numbering;
        assert_eq!(list("Numbered"), Some(NumRef { num: 8, level: 1 }));
        assert_eq!((list("Cancelled").map(|n| n.num), list("Inherits it").map(|n| n.num)), (Some(0), Some(0)));
        assert_eq!(list("Plain"), None);
    }

    #[test]
    fn a_right_to_left_paragraph_keeps_its_side() {
        // the older sprm means the page's right, the newer the line's end
        assert_eq!(para(&[0x03, 0x24, 2, 0x41, 0x24, 1]).align, Some(Align::Left));
        assert_eq!(para(&[0x03, 0x24, 2]).align, Some(Align::Right));
        assert_eq!(para(&[0x03, 0x24, 2, 0x61, 0x24, 0, 0x41, 0x24, 1]).align, Some(Align::Left));
        assert_eq!((para(&[0x61, 0x24, 7]).align, para(&[0x61, 0x24, 7]).kashida), (Some(Align::Justify), Some(Kashida::Long)));
        assert_eq!((para(&[0x03, 0x24, 4]).align, para(&[0x61, 0x24, 4]).align), (Some(Align::Justify), Some(Align::Distribute)));
    }

    #[test]
    fn spacing_and_indents_of_newer_versions_are_read() {
        let p = para(&[0x6D, 0x24, 1, 0x5B, 0x24, 1, 0x5C, 0x24, 0, 0x0F, 0x84, 200, 0, 0x10, 0x46, 100, 0, 0x5F, 0x46, 100, 0]);
        assert_eq!((p.contextual_spacing, p.space_before_auto, p.space_after_auto), (Some(true), Some(true), Some(false)));
        assert_eq!(p.indent_left, Some(15.0), "added once");
        assert_eq!(para(&[0x40, 0x26, 9]).outline_level, Some(9));
    }

    #[test]
    fn characters_of_other_scripts_and_marks_are_read() {
        let c = chars(&[0x5A, 0x08, 1, 0x5C, 0x08, 1, 0x61, 0x4A, 28, 0, 0x77, 0x68, 255, 0, 0, 0, 0x34, 0x2A, 4, 0x78, 0xCA, 6, 2, 1, 7, 0, 0, 0]);
        assert_eq!((c.rtl, c.bold_cs, c.size_cs, c.underline_color), (Some(true), Some(true), Some(14.0), Some(Rgb(255, 0, 0))));
        assert_eq!(c.emphasis, Some(EmphasisMark::UnderDot));
        let two = c.east_asian_layout.expect("two lines in one");
        assert_eq!((two.id, two.combine, two.combine_brackets, two.vert), (Some(7), Some(true), Some(CombineBrackets::Round), None));
        // taken off again, but for the direction
        let plain = chars(&[0x5A, 0x08, 1, 0x35, 0x08, 1, 0x33, 0x2A, 0]);
        assert_eq!((plain.rtl, plain.bold), (Some(true), None));
    }

    #[test]
    fn a_frame_can_keep_clear_of_others_and_space_be_told_in_lines() {
        // a frame an inch wide with text round it, clear of others, whichever is said first
        for grpprl in [&[0x1A, 0x84, 0xA0, 0x05, 0x23, 0x24, 2, 0x62, 0x24, 1][..], &[0x1A, 0x84, 0xA0, 0x05, 0x62, 0x24, 1, 0x23, 0x24, 2]] {
            assert_eq!(para(grpprl).frame.expect("a frame").wrap, "around apart");
        }
        assert_eq!(para(&[0x62, 0x24, 1]).frame, None, "no frame");
        // a line and a half before; after, the points that stand there
        let p = para(&[0x58, 0x44, 150, 0, 0x14, 0xA4, 0x78, 0, 0x59, 0x44, 100, 0]);
        assert_eq!((p.space_before, p.space_after), (Some(18.0), Some(6.0)));
    }

    #[test]
    fn a_border_of_pictures_says_which_ones() {
        // 20 points of the first picture, apples, and of the last, dots to cut along
        let art = |t: u8| word_shapes::lines::art(brc80(&[20, t, 1, 0]).expect("a border").width);
        assert_eq!((art(0x40), art(0xE3)), ((20.0, word_shapes::borderart::number("apples")), (20.0, word_shapes::borderart::number("couponCutoutDots"))));
        assert_eq!(art(0xE8).1, None);
    }
}
