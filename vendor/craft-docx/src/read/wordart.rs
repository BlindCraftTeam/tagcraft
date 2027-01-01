//! WordArt text effects in `w:rPr` ([MS-DOCX] §2.6.1: `w14:textFill`, `w14:textOutline`,
//! `w14:shadow`, `w14:glow`, `w14:reflection`). Lengths are EMUs, angles 60000ths of a degree,
//! percentages 1000ths of a percent.

use craft_wordmodel::effects::{Glow, Shadow};
use craft_wordmodel::props::Rgb;
use craft_wordmodel::fill::PathShape;
use craft_wordmodel::connector::LineCap;
use craft_wordmodel::line_dash::{LineDash, MAX_DASH_STOPS};
use craft_wordmodel::wordart::{GradStop, MAX_STOPS, Reflection, TextEffects, TextFill};
use word_shapes::edge::{Corner, Edge};
use word_shapes::framed::Compound;

use crate::units::{int, measure};
use crate::xml::El;

/// Read one `w14:` run property into `fx`; false when `e` isn't one.
pub(crate) fn read(e: &El, theme: &[Rgb], fx: &mut TextEffects) -> bool {
    match e.name.as_str() {
        "w14:textFill" => fx.fill = fill(e, theme),
        "w14:textOutline" => {
            let mut edge = edge(e);
            let color = match e.els().find(|c| matches!(c.name.as_str(), "w14:solidFill" | "w14:gradFill" | "w14:noFill")) {
                Some(f) if f.name == "w14:noFill" => None,
                Some(f) => match fill(f, theme) {
                    Some(TextFill::Solid { color, transparency }) => {
                        edge.transparency = transparency;
                        Some(color)
                    }
                    Some(t) => {
                        let color = t.main_color();
                        edge.fade = Some(t);
                        color
                    }
                    None => None,
                },
                None => Some(Rgb::BLACK),
            };
            if let Some(had) = fx.outline.and_then(|o| word_shapes::edge::of(o.transparency)) {
                (edge.raised, edge.rim) = (had.raised, had.rim);
            }
            fx.outline = Some(word_shapes::edge::outline(color, emu(e, "w14:w"), edge));
        }
        "w14:shadow" => {
            let (color, transparency) = color(e, theme).unwrap_or((Rgb::BLACK, 60.0));
            fx.shadow = Some(
                Shadow {
                    color,
                    transparency,
                    blur: emu(e, "w14:blurRad"),
                    distance: emu(e, "w14:dist"),
                    angle: angle(e, "w14:dir"),
                    rot_with_shape: false,
                }
                .sanitized(),
            );
        }
        "w14:glow" => {
            let (color, transparency) = color(e, theme).unwrap_or((Glow::default().color, 60.0));
            fx.glow = Some(Glow { color, size: emu(e, "w14:rad"), transparency }.sanitized()).filter(|g| g.size > 0.0);
        }
        "w14:reflection" => {
            // Start opacity and the end position of the fade (both 1000ths of a percent).
            let pct = |n: &str, d: f32| e.attr(n).and_then(int).map_or(d, |v| v.clamp(0, 100_000) as f32 / 1000.0);
            fx.reflection = Some(Reflection {
                transparency: 100.0 - pct("w14:stA", 50.0),
                size: pct("w14:endPos", 50.0),
                distance: emu(e, "w14:dist"),
                blur: emu(e, "w14:blurRad"),
            });
        }
        // TagCraft: letters with raised edges, and with a rim round them.
        "w14:props3d" => {
            let raised = e.child("w14:bevelT").map_or(0.0, |b| {
                let size = |n: &str| if b.attr(n).is_some() { emu(b, n) } else { 6.0 };
                size("w14:w").min(2.0 * size("w14:h"))
            });
            let wide = emu(e, "w14:contourW");
            let rim = (wide > 0.0).then(|| (wide, e.child("w14:contourClr").and_then(|c| color(c, theme)).map_or(Rgb::BLACK, |c| c.0)));
            if raised > 0.0 || rim.is_some() {
                fx.outline = Some(word_shapes::edge::raise(fx.outline, raised, rim));
            }
        }
        _ => return false,
    }
    true
}

/// TagCraft: the look of the line `e` round letters, beside its colour and width: its dashes, ends,
/// corners, and lines side by side.
fn edge(e: &El) -> Edge {
    let dash = if let Some(custom) = e.child("w14:custDash") {
        let ratio = |s: &El, n: &str| s.attr(n).and_then(super::shape_style::dash_ratio);
        let stops: Vec<_> =
            custom.children("w14:ds").take(MAX_DASH_STOPS).filter_map(|s| Some((ratio(s, "w14:d")?, ratio(s, "w14:sp")?))).collect();
        if stops.is_empty() { LineDash::Solid } else { LineDash::Custom(stops) }
    } else {
        e.child("w14:prstDash").and_then(|d| d.attr("w14:val")).map(LineDash::from_ooxml).unwrap_or_default()
    };
    let corner = if e.child("w14:bevel").is_some() {
        Corner::Bevel
    } else if let Some(m) = e.child("w14:miter") {
        Corner::Miter(m.attr("w14:lim").and_then(int).map_or(8.0, |v| v.clamp(0, 100_000_000) as f32 / 100_000.0))
    } else {
        Corner::Round
    };
    Edge {
        dash,
        cap: LineCap::from_ooxml(e.attr("w14:cap").unwrap_or("flat")),
        corner,
        compound: e.attr("w14:cmpd").and_then(Compound::named),
        ..Edge::default()
    }
}

fn emu(e: &El, n: &str) -> f32 {
    e.attr(n).and_then(|v| measure(v, 12_700.0)).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 2000.0)
}

fn angle(e: &El, n: &str) -> f32 {
    e.attr(n).and_then(int).map_or(0.0, |v| v.rem_euclid(21_600_000) as f32 / 60_000.0)
}

/// A fill element (`w14:noFill`, `w14:solidFill`, `w14:gradFill`), or the one inside `e`.
fn fill(e: &El, theme: &[Rgb]) -> Option<TextFill> {
    let f = if matches!(e.name.as_str(), "w14:noFill" | "w14:solidFill" | "w14:gradFill") {
        e
    } else {
        e.els().find(|c| matches!(c.name.as_str(), "w14:noFill" | "w14:solidFill" | "w14:gradFill"))?
    };
    match f.name.as_str() {
        "w14:noFill" => Some(TextFill::None),
        "w14:solidFill" => color(f, theme).map(|(color, transparency)| TextFill::Solid { color, transparency }),
        _ => {
            let stops: Vec<GradStop> = f
                .child("w14:gsLst")
                .into_iter()
                .flat_map(|l| l.children("w14:gs"))
                .take(MAX_STOPS)
                .filter_map(|gs| {
                    let (color, transparency) = color(gs, theme)?;
                    let pos = gs.attr("w14:pos").and_then(int).map_or(0.0, |v| v.clamp(0, 100_000) as f32 / 1000.0);
                    Some(GradStop { pos, color, transparency })
                })
                .collect();
            // TagCraft: one that runs outward, and from where.
            let angle = if let Some(p) = f.child("w14:path") {
                let shape = match p.attr("w14:path") {
                    Some("rect") => PathShape::Rect,
                    Some("shape") => PathShape::Shape,
                    _ => PathShape::Circle,
                };
                let to = p.child("w14:fillToRect");
                let side = |n: &str| to.and_then(|t| t.attr(n)).and_then(int).map_or(0.0, |v| v as f32 / 1000.0);
                word_shapes::art::outward(shape, ["w14:l", "w14:t", "w14:r", "w14:b"].map(side))
            } else {
                f.child("w14:lin").map_or(90.0, |l| angle(l, "w14:ang"))
            };
            TextFill::Gradient { stops, angle }.sanitized()
        }
    }
}

/// The colour element inside `e` (`w14:srgbClr`, `w14:schemeClr`) with its modifiers, and its
/// transparency (percent, from `w14:alpha`).
fn color(e: &El, theme: &[Rgb]) -> Option<(Rgb, f32)> {
    let c = e.els().find(|c| matches!(c.name.as_str(), "w14:srgbClr" | "w14:schemeClr"))?;
    let val = c.attr("w14:val")?;
    let mut rgb = if c.name == "w14:srgbClr" { Rgb::parse(val)? } else { super::drawing_color::scheme(val, theme)? };
    let mut transparency = 0.0;
    for m in c.els() {
        let v = m.attr("w14:val").and_then(int).map_or(0.0, |v| (v as f64 / 100_000.0).clamp(-10.0, 10.0));
        match m.name.as_str() {
            "w14:lumMod" => rgb = super::drawing_color::lum(rgb, |l| l * v),
            "w14:lumOff" => rgb = super::drawing_color::lum(rgb, |l| l + v),
            // Unlike DrawingML's `a:alpha`, `w14:alpha` is the transparency.
            "w14:alpha" => transparency = (v.clamp(0.0, 1.0) * 100.0) as f32,
            _ => {}
        }
    }
    Some((rgb, transparency))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(at: &str, kids: &str) -> craft_wordmodel::wordart::TextOutline {
        let xml = format!(r#"<w14:textOutline xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" w14:w="25400" {at}>{kids}</w14:textOutline>"#);
        let mut fx = TextEffects::default();
        assert!(read(&crate::xml::parse(xml.as_bytes()).unwrap(), &[], &mut fx));
        fx.outline.unwrap()
    }

    #[test]
    fn a_line_round_letters_keeps_its_fade_dashes_and_corners() {
        let red = r#"<w14:solidFill><w14:srgbClr w14:val="FF0000"><w14:alpha w14:val="40000"/></w14:srgbClr></w14:solidFill>"#;
        let plain = outline("", red);
        assert_eq!((plain.color, plain.width, plain.transparency), (Some(Rgb(255, 0, 0)), 2.0, 40.0));
        let dashed = outline(r#"w14:cap="rnd" w14:cmpd="dbl""#, &format!(r#"{red}<w14:prstDash w14:val="sysDot"/><w14:bevel/>"#));
        let look = word_shapes::edge::of(dashed.transparency).expect("a look");
        assert_eq!((look.transparency, look.dash, look.cap), (40.0, LineDash::SystemDot, LineCap::Round));
        assert_eq!((look.corner, look.compound), (Corner::Bevel, Some(Compound::Double)));
        let stops = r#"<w14:gs w14:pos="0"><w14:srgbClr w14:val="FF0000"/></w14:gs><w14:gs w14:pos="100000"><w14:srgbClr w14:val="0000FF"/></w14:gs>"#;
        let faded = outline("", &format!(r#"<w14:gradFill><w14:gsLst>{stops}</w14:gsLst><w14:lin w14:ang="0" w14:scaled="0"/></w14:gradFill>"#));
        assert!(matches!(word_shapes::edge::of(faded.transparency).and_then(|e| e.fade), Some(TextFill::Gradient { stops, .. }) if stops.len() == 2));
        assert_eq!(outline("", "<w14:noFill/><w14:prstDash w14:val=\"dash\"/>").color, None);
    }
}
