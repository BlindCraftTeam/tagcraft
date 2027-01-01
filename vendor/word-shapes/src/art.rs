//! WordArt as Word made it before 2010: letters stretched over the whole of their box, with a line
//! round them, a fill and a shadow like a drawn shape's.

use craft_wordmodel::effects::Shadow;
pub use craft_wordmodel::fill::PathShape;
use craft_wordmodel::fill::{Fill, GradientKind};
use craft_wordmodel::props::Rgb;
use craft_wordmodel::connector::ShapeExtra;
use craft_wordmodel::wordart::{TextEffects, TextFill, TextWarp};

use crate::edge::{Corner, Edge, outline};
use crate::framed::Compound;

/// The adjust value that says the letters fill their box: none of Word's own has this name.
const FILLS: &str = "fillsItsBox";

/// The bend `preset` for letters that fill their box.
pub fn filling(preset: &str) -> Option<TextWarp> {
    let mut warp = TextWarp::new(preset)?;
    warp.set_adj(FILLS, 1);
    Some(warp)
}

/// Whether the letters fill the whole box, among a bend's adjust values.
pub fn fills<'a>(adjust: impl IntoIterator<Item = (&'a str, i64)>) -> bool {
    adjust.into_iter().any(|(name, _)| name == FILLS)
}

/// Letters' gradients have only an angle in the model. One this small is none a file can give (they
/// are in 60000ths of a degree): it says the gradient runs outward, and from where.
const OUTWARD: f32 = 1.0 / (1u64 << 41) as f32;
/// The steps a side of the place is kept in.
const SIDES: u32 = 20;

/// The angle that says letters' gradient runs outward along `path` from `focus` (percent from each side).
pub fn outward(path: PathShape, focus: [f32; 4]) -> f32 {
    let kind = match path {
        PathShape::Circle => 1,
        PathShape::Rect => 2,
        PathShape::Shape => 3,
    };
    let side = |v: f32| if v.is_finite() { (v.clamp(0.0, 100.0) / 100.0 * SIDES as f32).round() as u32 } else { 0 };
    focus.iter().fold(kind, |n, v| n * (SIDES + 1) + side(*v)) as f32 * OUTWARD
}

/// What [`outward`] put in an angle, if it did.
pub fn runs_outward(angle: f32) -> Option<(PathShape, [f32; 4])> {
    let n = angle / OUTWARD;
    if !(1.0..(1u32 << 24) as f32).contains(&n) {
        return None;
    }
    let mut n = n as u32;
    let mut focus = [0.0; 4];
    for v in focus.iter_mut().rev() {
        *v = (n % (SIDES + 1)) as f32 * 100.0 / SIDES as f32;
        n /= SIDES + 1;
    }
    let path = match n {
        1 => PathShape::Circle,
        2 => PathShape::Rect,
        3 => PathShape::Shape,
        _ => return None,
    };
    Some((path, focus))
}

/// How the letters look: `fill` of theirs (`None`: hollow), the colour and width of the line round them,
/// drawn like a shape's with `extra`; `block`: their depth, and the size of what holds them.
pub fn look(fill: Option<Fill>, line: Option<(Rgb, f32)>, extra: &ShapeExtra, shadow: Option<Shadow>, block: Option<(crate::relief::Block, [f32; 2])>) -> TextEffects {
    let ink = match &fill {
        Some(Fill::Solid { color, .. }) => Some(*color),
        Some(Fill::Gradient(g)) => g.stops.first().map(|s| s.color),
        None => line.map(|(c, _)| c),
    };
    let shadow = block.map(|(b, [w, h])| b.of_letters(ink.unwrap_or(Rgb::BLACK), w, h)).or(shadow);
    let letters = |fill| match fill {
        None => TextFill::None,
        Some(Fill::Solid { color, transparency }) => TextFill::Solid { color, transparency },
        Some(Fill::Gradient(g)) => {
            let angle = match g.kind {
                GradientKind::Linear { angle, .. } => angle,
                GradientKind::Path { shape, focus } => outward(shape, focus),
            };
            TextFill::Gradient { stops: g.stops.clone(), angle }
        }
    };
    let edge = Edge {
        fade: extra.outline_fill.clone().filter(|f| matches!(f, Fill::Gradient(_))).map(|f| letters(Some(f))),
        dash: extra.dash.clone(),
        cap: extra.cap,
        corner: extra.odf_geometry.as_deref().and_then(|n| Corner::of_note(n)).unwrap_or_default(),
        compound: extra.odf_geometry.as_deref().and_then(|n| Compound::of(n)),
        ..Edge::default()
    };
    let outline = line.map(|(color, width)| outline(Some(color), width, edge));
    TextEffects { fill: Some(letters(fill)), outline, shadow, ..TextEffects::default() }.sanitized()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_keep_where_their_fade_runs_from() {
        for path in [PathShape::Circle, PathShape::Rect, PathShape::Shape] {
            for focus in [[0.0; 4], [100.0; 4], [50.0, 0.0, 50.0, 100.0], [5.0, 95.0, 25.0, 75.0]] {
                let fill = TextFill::Gradient { stops: vec![craft_wordmodel::wordart::GradStop { pos: 0.0, color: Rgb::BLACK, transparency: 0.0 }], angle: outward(path, focus) };
                let Some(TextFill::Gradient { angle, .. }) = fill.sanitized() else { panic!() };
                assert_eq!(runs_outward(angle), Some((path, focus)));
            }
        }
        for angle in [0.0, 1.0 / 60_000.0, 90.0, 359.99, f32::NAN, -1.0] {
            assert_eq!(runs_outward(angle), None, "{angle}");
        }
    }

    #[test]
    fn letters_that_fill_their_box_say_so() {
        let warp = filling("textPlain").unwrap();
        assert!(fills(warp.adj.iter().map(|(n, v)| (n.as_str(), *v))));
        assert_eq!(warp.sanitized(), Some(warp));
        assert!(!fills([("adj", 1)]));
        assert!(filling("no such bend").is_none());
        let hollow = look(None, Some((Rgb::BLACK, 1.0)), &ShapeExtra::default(), None, None);
        assert_eq!((hollow.fill, hollow.outline.map(|o| o.width)), (Some(TextFill::None), Some(1.0)));
    }
}
