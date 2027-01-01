//! Pattern fills: Word's 8 by 8 dot patterns, as a picture to fill a shape with.

use craft_wordmodel::props::Rgb;
use image::{ImageFormat, Rgba, RgbaImage};

/// One dot of a pattern on paper, points: Word draws them at 96 to the inch.
const DOT: f32 = 0.75;
/// Most dots across or down one picture; a larger shape has larger dots.
const MAX_DOTS: f32 = 1600.0;

/// The rows of preset pattern `name` (DrawingML's `ST_PresetPatternVal`), the left dot the highest bit.
fn rows(name: &str) -> Option<[u8; 8]> {
    if let Some(percent) = name.strip_prefix("pct").and_then(|p| p.parse::<u32>().ok()) {
        // Dots spread evenly: each place of the square has its turn, the most even order there is.
        const TURN: [[u32; 8]; 8] = [
            [0, 32, 8, 40, 2, 34, 10, 42],
            [48, 16, 56, 24, 50, 18, 58, 26],
            [12, 44, 4, 36, 14, 46, 6, 38],
            [60, 28, 52, 20, 62, 30, 54, 22],
            [3, 35, 11, 43, 1, 33, 9, 41],
            [51, 19, 59, 27, 49, 17, 57, 25],
            [15, 47, 7, 39, 13, 45, 5, 37],
            [63, 31, 55, 23, 61, 29, 53, 21],
        ];
        return Some(TURN.map(|row| row.iter().fold(0, |bits, turn| bits << 1 | u8::from(turn * 100 < percent.min(100) * 64))));
    }
    let twice = |[a, b, c, d]: [u8; 4]| [a, b, c, d, a, b, c, d];
    Some(match name {
        "horz" => [0xFF, 0, 0, 0, 0, 0, 0, 0],
        "vert" => [0x80; 8],
        "ltHorz" => twice([0xFF, 0, 0, 0]),
        "ltVert" => [0x88; 8],
        "dkHorz" => twice([0xFF, 0xFF, 0, 0]),
        "dkVert" => [0xCC; 8],
        "narHorz" => twice([0xFF, 0, 0xFF, 0]),
        "narVert" => [0xAA; 8],
        "dashHorz" => [0xF0, 0, 0, 0, 0x0F, 0, 0, 0],
        "dashVert" => [0x80, 0x80, 0x80, 0x80, 0x08, 0x08, 0x08, 0x08],
        "cross" | "lgGrid" => [0xFF, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80],
        "smGrid" => twice([0xFF, 0x88, 0x88, 0x88]),
        "dotGrid" => [0xAA, 0, 0x80, 0, 0x80, 0, 0x80, 0],
        "dnDiag" => [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01],
        "upDiag" => [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80],
        "ltDnDiag" => twice([0x88, 0x44, 0x22, 0x11]),
        "ltUpDiag" => twice([0x11, 0x22, 0x44, 0x88]),
        "dkDnDiag" => twice([0xCC, 0x66, 0x33, 0x99]),
        "dkUpDiag" => twice([0x33, 0x66, 0xCC, 0x99]),
        "wdDnDiag" => [0xC1, 0xE0, 0x70, 0x38, 0x1C, 0x0E, 0x07, 0x83],
        "wdUpDiag" => [0x83, 0x07, 0x0E, 0x1C, 0x38, 0x70, 0xE0, 0xC1],
        "dashDnDiag" => [0, 0, 0x88, 0x44, 0x22, 0x11, 0, 0],
        "dashUpDiag" => [0, 0, 0x11, 0x22, 0x44, 0x88, 0, 0],
        "diagCross" => [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
        "smCheck" => twice([0x99, 0x66, 0x66, 0x99]),
        "lgCheck" => [0xF0, 0xF0, 0xF0, 0xF0, 0x0F, 0x0F, 0x0F, 0x0F],
        "smConfetti" => [0x80, 0x08, 0x40, 0x02, 0x10, 0x01, 0x20, 0x04],
        "lgConfetti" => [0xB1, 0x30, 0x03, 0x1B, 0xD8, 0xC0, 0x0C, 0x8D],
        "horzBrick" => [0xFF, 0x80, 0x80, 0x80, 0xFF, 0x08, 0x08, 0x08],
        "diagBrick" => [0x01, 0x02, 0x04, 0x08, 0x18, 0x24, 0x42, 0x81],
        "solidDmnd" => [0x10, 0x38, 0x7C, 0xFE, 0x7C, 0x38, 0x10, 0],
        "openDmnd" => [0x82, 0x44, 0x28, 0x10, 0x28, 0x44, 0x82, 0x01],
        "dotDmnd" => [0x80, 0, 0x22, 0, 0x08, 0, 0x22, 0],
        "plaid" => [0xAA, 0x55, 0xAA, 0x55, 0xF0, 0xF0, 0xF0, 0xF0],
        "sphere" => [0xEE, 0x91, 0xF1, 0xF1, 0xEE, 0x19, 0x1F, 0x1F],
        "weave" => [0x88, 0x54, 0x22, 0x45, 0x88, 0x14, 0x22, 0x51],
        "divot" => [0, 0x10, 0x08, 0x10, 0, 0x01, 0x80, 0x01],
        "shingle" => [0x03, 0x84, 0x48, 0x30, 0x0C, 0x02, 0x01, 0x01],
        "wave" => twice([0, 0x18, 0x25, 0xC0]),
        "trellis" => twice([0xFF, 0x66, 0xFF, 0x99]),
        "zigZag" => twice([0x81, 0x42, 0x24, 0x18]),
        _ => return None,
    })
}

/// A picture of a pattern `w` × `h` points, as a PNG, and how much of its right and bottom is over.
fn drawn(rows: [u8; 8], [on, off]: [(Rgb, f32); 2], w: f32, h: f32) -> Option<(Vec<u8>, [f32; 4])> {
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let dot = DOT.max(w.max(h) / MAX_DOTS);
    let (across, down) = ((w / dot).ceil().max(1.0), (h / dot).ceil().max(1.0));
    let ink = [on, off].map(|(Rgb(r, g, b), clear)| Rgba([r, g, b, ((100.0 - clear.clamp(0.0, 100.0)) * 2.55).round() as u8]));
    let image = RgbaImage::from_fn(across as u32, down as u32, |x, y| ink[usize::from(rows[y as usize % 8] >> (7 - x % 8) & 1 == 0)]);
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    Some((png.into_inner(), [0.0, 0.0, 1.0 - w / (across * dot), 1.0 - h / (down * dot)]))
}

/// Preset pattern `name` over `w` × `h` points, its dots and the ground between them in `inks` (a colour
/// and how see-through it is, percent): a PNG and its crop.
pub fn preset(name: &str, inks: [(Rgb, f32); 2], w: f32, h: f32) -> Option<(Vec<u8>, [f32; 4])> {
    drawn(rows(name)?, inks, w, h)
}

/// The pattern in `picture` (8 by 8 dots, the dark ones the pattern), as [`preset`].
pub fn pictured(picture: &[u8], inks: [(Rgb, f32); 2], w: f32, h: f32) -> Option<(Vec<u8>, [f32; 4])> {
    let small = image::ImageReader::new(std::io::Cursor::new(picture)).with_guessed_format().ok()?;
    if small.into_dimensions().ok()? != (8, 8) {
        return None;
    }
    let dots = image::load_from_memory(picture).ok()?.to_luma8();
    let rows = std::array::from_fn(|y| (0..8).fold(0, |bits, x| bits << 1 | u8::from(dots.get_pixel(x, y as u32).0[0] < 128)));
    drawn(rows, inks, w, h)
}

/// The pattern in `picture` as [`pictured`], in a piece to lay side by side over a page.
pub fn piece(picture: &[u8], inks: [(Rgb, f32); 2]) -> Option<Vec<u8>> {
    let side = MAX_DOTS * DOT;
    pictured(picture, inks, side, side).map(|(png, _)| png)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INKS: [(Rgb, f32); 2] = [(Rgb(255, 0, 0), 0.0), (Rgb(255, 255, 255), 50.0)];

    #[test]
    fn a_pattern_covers_the_shape_in_its_two_colours() {
        let (png, crop) = preset("ltHorz", INKS, 10.0, 6.0).expect("drawn");
        let image = image::load_from_memory(&png).expect("a picture").to_rgba8();
        assert_eq!(image.dimensions(), (14, 8));
        assert_eq!((image.get_pixel(3, 4).0, image.get_pixel(3, 5).0), ([255, 0, 0, 255], [255, 255, 255, 128]));
        assert!((crop[2] - (1.0 - 10.0 / 10.5)).abs() < 1e-6 && crop[3].abs() < 1e-6);
        for (percent, dots) in [(5, 4), (50, 32), (90, 58)] {
            assert_eq!(rows(&format!("pct{percent}")).map(|r| r.iter().map(|b| b.count_ones()).sum::<u32>()), Some(dots));
        }
        assert!(preset("nothing", INKS, 10.0, 6.0).is_none());
    }

    #[test]
    fn a_pattern_given_as_a_picture_takes_the_shapes_colours() {
        let (small, _) = drawn([0x80, 0, 0, 0, 0, 0, 0, 0], [(Rgb::BLACK, 0.0), (Rgb::WHITE, 0.0)], 6.0, 6.0).expect("drawn");
        let (png, _) = pictured(&small, INKS, 12.0, 12.0).expect("a pattern");
        let image = image::load_from_memory(&png).expect("a picture").to_rgba8();
        assert_eq!((image.get_pixel(8, 8).0, image.get_pixel(9, 8).0), ([255, 0, 0, 255], [255, 255, 255, 128]));
        assert!(pictured(&png, INKS, 12.0, 12.0).is_none(), "too large to be one");
    }
}
