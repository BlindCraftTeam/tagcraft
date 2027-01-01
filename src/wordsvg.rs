//! The SVG pictures of a Word file that has no other copy of them, drawn as PNG pictures, which the
//! page layout and the PDF writer can show. Letters are drawn in the fonts Word files are.

use std::sync::{Arc, Mutex, PoisonError};
use wordcraft_fonts::{word, FaceRef, FontDb};

/// How many dots the longer side of a picture gets: 300 to the inch on a page's full width.
const DOTS: f32 = 2400.0;

/// Turns the document's SVG pictures into PNG ones, each under its name. One that can't be read stays.
pub fn draw(doc: &mut wordcraft_doc::Document) {
    for (name, data) in &mut doc.media {
        if is_svg(data) {
            match png(data) {
                Some(p) => *data = Arc::new(p),
                None => log::warn!("the SVG picture {name} can't be drawn"),
            }
        }
    }
}

/// Whether the bytes are an SVG picture, packed (`.svgz`) or not.
fn is_svg(data: &[u8]) -> bool {
    if data.starts_with(&[0x1F, 0x8B]) {
        return true;
    }
    // Other pictures don't start as text does.
    let start = &data[..data.len().min(4096)];
    let first = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start).iter().find(|b| !b.is_ascii_whitespace());
    first == Some(&b'<') && start.windows(4).any(|w| w == b"<svg" || w == b":svg")
}

fn png(data: &[u8]) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    // A picture inside the picture is shown when the file holds it. One outside is never fetched.
    let image_href = usvg::ImageHrefResolver {
        resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
        resolve_string: Box::new(|_, _, _| None),
    };
    let fonts = Fonts::default();
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &usvg::Resolvers { image_href, font: &fonts }).ok()?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let scale = DOTS / w.max(h);
    let side = |v: f32| (v * scale).round().max(1.0);
    let mut dots = tiny_skia::Pixmap::new(side(w) as u32, side(h) as u32)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(side(w) / w, side(h) / h), &mut dots.as_mut());
    dots.encode_png().ok()
}

/// The fonts of the page layout, for the letters in an SVG picture.
#[derive(Default)]
struct Fonts(Mutex<Vec<FaceRef>>);

impl Fonts {
    fn key(&self, face: FaceRef) -> resvg::usvg::FontKey {
        let mut faces = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = faces.iter().position(|f| *f == face).unwrap_or_else(|| {
            faces.push(face);
            faces.len() - 1
        });
        resvg::usvg::FontKey(at as u64)
    }
}

/// Whether the font asked for is bold, and whether it is slanted.
fn look(font: &resvg::usvg::Font) -> (bool, bool) {
    (font.weight() >= 600, font.style() != resvg::usvg::FontStyle::Normal)
}

impl resvg::usvg::FontResolver for Fonts {
    fn select_font(&self, font: &resvg::usvg::Font) -> Option<resvg::usvg::FontKey> {
        use resvg::usvg::FontFamily;
        let names: Vec<&str> = font
            .families()
            .iter()
            .map(|f| match f {
                FontFamily::Named(name) => name.as_str(),
                FontFamily::Serif => "Times New Roman",
                FontFamily::Monospace => "Courier New",
                _ => "Arial",
            })
            .collect();
        let (bold, italic) = look(font);
        let name = names.iter().find(|n| FontDb::global().has_family(n)).or(names.first())?;
        let drawn = word::resolve(name, bold, italic);
        if drawn.substituted {
            wordcraft_pdf::drawn_instead(name, drawn.face);
        }
        Some(self.key(drawn.face))
    }

    fn select_fallback(&self, c: char, font: &resvg::usvg::Font, used: &[resvg::usvg::FontKey]) -> Option<resvg::usvg::FontKey> {
        let first = *self.0.lock().unwrap_or_else(PoisonError::into_inner).get(used.first()?.0 as usize)?;
        let (bold, italic) = look(font);
        let face = FontDb::global().fallback_for_run(&[c], first.get().id(), bold, italic)?;
        Some(self.key(FaceRef::of(&face)))
    }

    fn load(&self, key: resvg::usvg::FontKey) -> Option<resvg::usvg::FontData> {
        let face = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(key.0 as usize)?.get();
        Some(resvg::usvg::FontData::new(face.data(), face.index()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dots(svg: &str) -> image::RgbaImage {
        image::load_from_memory(&png(svg.as_bytes()).unwrap()).unwrap().to_rgba8()
    }

    #[test]
    fn an_svg_is_drawn_with_its_shapes_and_its_letters() {
        let of = |inner: &str| dots(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">{inner}</svg>"#));
        let red = of(r#"<rect width="100" height="100" fill="red"/>"#);
        assert_eq!((red.width(), red.height()), (2400, 1200));
        assert_eq!((red.get_pixel(600, 600).0, red.get_pixel(1800, 600).0), ([255, 0, 0, 255], [0; 4]));
        let ink = |i: &image::RgbaImage| i.pixels().filter(|p| p.0[3] > 0).count();
        let words = |w: &str| ink(&of(&format!(r#"<text x="10" y="60" font-family="No Such Font" font-size="30">{w}</text>"#)));
        assert!(words("Wren") > 1000);
        assert!(words("鳥") > 1000);
    }

    #[test]
    fn a_picture_outside_the_file_is_not_fetched() {
        let file = std::env::temp_dir().join(format!("tagcraft-svg-{}.png", std::process::id()));
        std::fs::write(&file, png(br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#).unwrap()).unwrap();
        let shown = dots(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image href="{}" width="4" height="4"/></svg>"#, file.display()));
        std::fs::remove_file(&file).unwrap();
        assert!(shown.pixels().all(|p| p.0[3] == 0));
    }

    #[test]
    fn only_svg_pictures_are_taken_for_them() {
        assert!(is_svg(b"\xEF\xBB\xBF <?xml version=\"1.0\"?><svg>") && is_svg(b"<x:svg xmlns:x=\"\">"));
        assert!(!is_svg(b"\x89PNG <svg") && !is_svg(b"BM") && !is_svg(b""));
    }
}
