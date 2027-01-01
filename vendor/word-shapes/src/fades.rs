//! How the colours of an older program's gradient (`v:fill`, [MS-ODRAW] §2.3.7) lie in one of
//! DrawingML's: from the first colour to the second, folded at a focus, running up the shape.
//! LibreOffice reads them the same way.

use craft_wordmodel::props::Rgb;
use craft_wordmodel::wordart::{GradStop, MAX_STOPS};

/// Where a document keeps the gradient of its pages (JSON), which the word model has no place for.
pub const PAGE_FADE: &str = "tagcraft:page-fade";

/// Keeps `fill` as the gradient of `doc`'s pages.
pub fn keep_page_fade(doc: &mut craft_wordmodel::Document, fill: &craft_wordmodel::fill::Fill) {
    if let Ok(json) = serde_json::to_vec(fill) {
        doc.passthrough.insert(PAGE_FADE.into(), json.into());
    }
}

/// The stops from first colour (0) to second (100) put where `place` says each is, end to end.
fn laid(colors: &[GradStop], place: impl Fn(f32) -> f32) -> Vec<GradStop> {
    let mut out: Vec<GradStop> = colors.iter().map(|c| GradStop { pos: place(c.pos), ..*c }).collect();
    out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    out
}

/// The colours sorted, and few enough that a fold of them can be kept.
fn sorted(colors: &[GradStop], most: usize) -> Vec<GradStop> {
    let mut colors = laid(colors, |p| if p.is_finite() { p.clamp(0.0, 100.0) } else { 0.0 });
    colors.dedup_by(|a, b| a.pos == b.pos && a.color == b.color);
    while colors.len() > most.max(2) {
        // One from the middle: the ends count most.
        colors.remove(colors.len() / 2);
    }
    colors
}

/// All the colours of a gradient from `first` to `second`: with those `between` (place in percent,
/// colour), as clear as the two make it there; one at an end takes that end's place.
pub fn ramp(first: GradStop, between: impl IntoIterator<Item = (f32, Rgb)>, second: GradStop) -> Vec<GradStop> {
    let between = between.into_iter().take(64).filter(|(at, _)| at.is_finite()).map(|(at, color)| {
        let at = at.clamp(0.0, 100.0);
        GradStop { pos: at, color, transparency: first.transparency + (second.transparency - first.transparency) * at / 100.0 }
    });
    let mut all: Vec<GradStop> = between.collect();
    if !all.iter().any(|s| s.pos == 0.0) {
        all.push(GradStop { pos: 0.0, ..first });
    }
    if !all.iter().any(|s| s.pos == 100.0) {
        all.push(GradStop { pos: 100.0, ..second });
    }
    all
}

/// The direction of a gradient at `angle` degrees: at 0 it runs from the top to the bottom, and
/// larger angles turn it the other way round from DrawingML's.
pub fn angle(angle: f32) -> f32 {
    if angle.is_finite() { (90.0 - angle).rem_euclid(360.0) } else { 90.0 }
}

/// The stops of a gradient in a line. `focus` (percent): at 0 it runs from the second colour to the
/// first, at 100 from the first to the second, and between from the first to the second there and
/// back; below 0 the two change places. `back`: an angle below 0 turns it round.
pub fn along(colors: &[GradStop], focus: f32, back: bool) -> Vec<GradStop> {
    let at = if focus.is_finite() { focus.abs().min(100.0) } else { 0.0 };
    let mut out = if at < 0.5 {
        laid(&sorted(colors, MAX_STOPS), |p| 100.0 - p)
    } else if at > 99.5 {
        sorted(colors, MAX_STOPS)
    } else {
        let mut colors = sorted(colors, MAX_STOPS / 2);
        if focus < 0.0 {
            colors = laid(&colors, |p| 100.0 - p);
        }
        // Out to the focus, and back from there.
        let mut out = laid(&colors, |p| p * at / 100.0);
        out.extend(laid(&colors, |p| 100.0 - p * (100.0 - at) / 100.0).into_iter().skip(1));
        out
    };
    if back {
        out = laid(&out.into_iter().rev().collect::<Vec<_>>(), |p| 100.0 - p);
    }
    out
}

/// The stops of a gradient that runs outward: from the second colour to the first, or past a focus
/// of half way, from the first to the second.
pub fn outward(colors: &[GradStop], focus: f32) -> Vec<GradStop> {
    let colors = sorted(colors, MAX_STOPS);
    if focus.is_finite() && focus.abs() > 50.0 { colors } else { laid(&colors, |p| 100.0 - p) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rgb = Rgb(1, 0, 0);
    const B: Rgb = Rgb(2, 0, 0);
    const M: Rgb = Rgb(3, 0, 0);

    fn stop(pos: f32, color: Rgb) -> GradStop {
        GradStop { pos, color, transparency: 0.0 }
    }

    fn seen(stops: Vec<GradStop>) -> Vec<(f32, Rgb)> {
        stops.iter().map(|s| (s.pos, s.color)).collect()
    }

    #[test]
    fn colours_fold_at_the_focus() {
        let two = ramp(stop(0.0, A), [], stop(0.0, B));
        assert_eq!(seen(along(&ramp(stop(0.0, M), [(0.0, A), (100.0, B)], stop(0.0, M)), 100.0, false)), [(0.0, A), (100.0, B)]);
        assert_eq!(seen(along(&two, 0.0, false)), [(0.0, B), (100.0, A)]);
        assert_eq!(seen(along(&two, 100.0, false)), [(0.0, A), (100.0, B)]);
        assert_eq!(seen(along(&two, -100.0, false)), [(0.0, A), (100.0, B)]);
        assert_eq!(seen(along(&two, 50.0, false)), [(0.0, A), (50.0, B), (100.0, A)]);
        assert_eq!(seen(along(&two, -50.0, false)), [(0.0, B), (50.0, A), (100.0, B)]);
        assert_eq!(seen(along(&two, 20.0, true)), [(0.0, A), (80.0, B), (100.0, A)]);
        assert_eq!(seen(along(&two, 0.0, true)), [(0.0, A), (100.0, B)]);
        let three = [stop(0.0, A), stop(25.0, M), stop(100.0, B)];
        assert_eq!(seen(along(&three, 0.0, false)), [(0.0, B), (75.0, M), (100.0, A)]);
        assert_eq!(seen(along(&three, 50.0, false)), [(0.0, A), (12.5, M), (50.0, B), (87.5, M), (100.0, A)]);
        assert_eq!(seen(outward(&two, 0.0)), [(0.0, B), (100.0, A)]);
        assert_eq!(seen(outward(&two, 100.0)), [(0.0, A), (100.0, B)]);
        assert_eq!((angle(0.0), angle(-135.0), angle(f32::NAN)), (90.0, 225.0, 90.0));
    }

    #[test]
    fn many_colours_keep_their_ends() {
        let many: Vec<GradStop> = (0..40).map(|i| stop(if i == 7 { f32::NAN } else { i as f32 * 100.0 / 39.0 }, Rgb(i, 0, 0))).collect();
        for stops in [along(&many, 50.0, false), along(&many, 0.0, false), outward(&many, 0.0)] {
            assert!(stops.len() <= MAX_STOPS && stops[0].pos == 0.0 && stops.last().unwrap().pos == 100.0);
            assert!(stops.windows(2).all(|w| w[0].pos <= w[1].pos));
        }
    }
}
