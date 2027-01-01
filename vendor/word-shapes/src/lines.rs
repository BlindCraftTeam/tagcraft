//! Border lines Word has and the document model has no name for, the shadow of a bordered box, and the
//! side of a table's edge its line is on.
//! The model keeps a border's distance from the text in points, and Word says it in whole ones: what
//! is left over, less than a tenth of a point, says the kind of the line, so a border carries it
//! wherever it is copied ([`mark`], [`kind`], [`shadow`]).

/// Kinds of line the model reads as the nearest one it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Raised, or sunk, lines in three tones.
    Emboss = 1,
    Engrave,
    DotDotDash,
    DoubleWave,
    /// A page border of small pictures ([`crate::borderart`]): which one is kept in its width ([`art_width`]).
    Art,
    /// A box raised from the page, or sunk into it, as web pages have: a light line and a dark one.
    Outset,
    Inset,
}

const KINDS: [LineKind; 7] =
    [LineKind::Emboss, LineKind::Engrave, LineKind::DotDotDash, LineKind::DoubleWave, LineKind::Art, LineKind::Outset, LineKind::Inset];
/// One step of the left-over part of a point: the last binary digit says shadow, the four before it the
/// kind, the two before those the side.
const STEP: f32 = 1.0 / 1024.0;

/// The distance `space`, whole points, with the line's kind and shadow kept in it.
pub fn mark(space: f32, kind: Option<LineKind>, shadow: bool) -> f32 {
    space.round() + f32::from(2 * kind.map_or(0, |k| k as u8) + u8::from(shadow)) * STEP
}

fn code(space: f32) -> usize {
    // Anything past the last code is a distance of its own.
    let n = (space - space.floor()) / STEP;
    if n.is_finite() && (n - n.round()).abs() < 0.01 && n.round() < 96.0 { n.round() as usize } else { 0 }
}

/// The line's kind, if it is one the model has no name for.
pub fn kind(space: f32) -> Option<LineKind> {
    (code(space) % 32 / 2).checked_sub(1).and_then(|k| KINDS.get(k)).copied()
}

/// Whether the box the line belongs to has a shadow.
pub fn shadow(space: f32) -> bool {
    code(space) % 2 == 1
}

/// Where a line across a table lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Down from the edge between two rows, or from the table's top: the room is the lower row's.
    Below = 32,
    /// Up from the table's bottom.
    Above = 64,
}

/// The distance `space` with the side its line is on kept in it too.
pub fn on_side(space: f32, side: Side) -> f32 {
    space.floor() + f32::from((code(space) % 32) as u8 + side as u8) * STEP
}

/// The distance `space` of a border of pictures, which says that this piece is the page's corner: no
/// line of a table is one, so the side it would be on tells it.
pub fn corner(space: f32) -> f32 {
    on_side(space, Side::Above)
}

/// Whether a piece of a border of pictures is a corner.
pub fn is_corner(space: f32) -> bool {
    code(space) / 32 == Side::Above as usize / 32
}

/// The distance kept in a table cell's border that says no line is drawn there, whatever the cell beside
/// it asks for (`nil`), where another without a line (`none`) leaves it to that cell.
pub const NIL: f32 = 30.0 * STEP;

/// Whether a border without a line is such a one.
pub fn is_nil(space: f32) -> bool {
    code(space) == 30
}

/// How far the middle of a line `width` wide is below the edge it is on.
pub fn off_edge(space: f32, width: f32) -> f32 {
    match code(space) / 32 {
        1 => width / 2.0,
        2 => -width / 2.0,
        _ => 0.0,
    }
}

/// The width of a border of pictures, whole points, with the number of its picture kept in what is left
/// over of a point.
pub fn art_width(width: f32, number: Option<u8>) -> f32 {
    width.round() + number.map_or(0.0, |n| (f32::from(n) + 1.0) * STEP)
}

/// How wide a border of pictures is, and the number of its picture.
pub fn art(width: f32) -> (f32, Option<u8>) {
    let n = ((width - width.floor()) / STEP).round();
    (width.floor(), if n.is_finite() && (1.0..=256.0).contains(&n) { Some((n - 1.0) as u8) } else { None })
}

/// The kind a border of a .docx file names (`w:val`), if the model has no name for it.
pub fn named(val: &str) -> Option<LineKind> {
    Some(match val {
        "threeDEmboss" => LineKind::Emboss,
        "threeDEngrave" => LineKind::Engrave,
        "dotDotDash" => LineKind::DotDotDash,
        "doubleWave" => LineKind::DoubleWave,
        "outset" => LineKind::Outset,
        "inset" => LineKind::Inset,
        "nil" | "none" | "single" | "thick" | "double" | "dotted" | "dashed" | "dotDash" | "triple" | "wave" | "dashSmallGap" | "dashDotStroked" => return None,
        _ if val.starts_with("thinThick") || val.starts_with("thickThin") => return None,
        _ => LineKind::Art,
    })
}

/// The kind a border of a .doc file gives by number ([MS-DOC] §2.9.17 BrcType).
pub fn numbered(brc_type: u8) -> Option<LineKind> {
    Some(match brc_type {
        0x09 => LineKind::DotDotDash,
        0x15 => LineKind::DoubleWave,
        0x18 => LineKind::Emboss,
        0x19 => LineKind::Engrave,
        0x1A => LineKind::Outset,
        0x1B => LineKind::Inset,
        0x40..=0xFE => LineKind::Art,
        _ => return None,
    })
}

/// The kind of the line across the box from one of kind `kind`: light falls on both from one side.
pub fn far(space: f32) -> f32 {
    let over = match kind(space) {
        Some(LineKind::Emboss) => LineKind::Engrave,
        Some(LineKind::Engrave) => LineKind::Emboss,
        _ => return space,
    };
    mark(space.floor(), Some(over), shadow(space))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distance_carries_the_lines_kind_and_shadow() {
        for whole in [0.0, 1.0, 24.0, 31.0] {
            assert_eq!((kind(whole), shadow(whole), off_edge(whole, 3.0)), (None, false, 0.0));
            for k in KINDS {
                for s in [false, true] {
                    let space = mark(whole, Some(k), s);
                    assert_eq!((space.floor(), kind(space), shadow(space)), (whole, Some(k), s));
                    for (side, off) in [(Side::Below, 1.5), (Side::Above, -1.5)] {
                        let space = on_side(space, side);
                        assert_eq!((space.floor(), kind(space), shadow(space), off_edge(space, 3.0)), (whole, Some(k), s, off));
                    }
                }
            }
        }
        assert_eq!([mark(24.0, Some(LineKind::Art), true)].map(|s| (is_corner(s), is_corner(corner(s)), kind(corner(s)), corner(s).floor())), [(false, true, Some(LineKind::Art), 24.0)]);
        for (w, n) in [(1.0, Some(0)), (31.0, Some(164)), (12.0, None)] {
            assert_eq!(art(art_width(w, n)), (w, n));
        }
        assert_eq!((kind(2.5), kind(0.9), shadow(0.1)), (None, None, false));
        assert_eq!([named("outset"), named("inset")], [numbered(0x1A), numbered(0x1B)]);
        assert!(is_nil(NIL) && kind(NIL).is_none() && !shadow(NIL));
        assert_eq!(kind(far(mark(4.0, named("threeDEmboss"), true))), Some(LineKind::Engrave));
        assert!(shadow(far(mark(4.0, named("threeDEmboss"), true))));
        assert_eq!((named("apples"), named("thinThickSmallGap"), named("single")), (Some(LineKind::Art), None, None));
    }
}
