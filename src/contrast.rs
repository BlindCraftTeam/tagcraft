//! WCAG 1.4.3 text contrast:
//!
//! * each page is rendered WITHOUT its text (TextRenderSettings.RenderText = false) at one pixel
//!   per point (bitmap = page width x height in points), so the samples see the background;
//! * a text object is "large" when its size is at least 18 pt, or 14 pt for bold fonts; large
//!   text needs a ratio of 3:1, other text 4.5:1;
//! * for every non-whitespace glyph, 9 background pixels are sampled on a 3x3 grid at the glyph
//!   box centre +/- a quarter of its width and height, weighted 1-2-1 / 2-3-2 / 1-2-1;
//! * the weights of samples whose contrast with the text colour reaches the required ratio are
//!   summed and divided by the number of samples taken; below 0.45 the text object fails
//!   (once per text object).
//!
//! Fully see-through text stands for letters drawn as shapes (WordArt), which the page without its
//! text still shows: samples in the text's own colour are the letters and don't count, the
//! grid reaches the edges of each letter's box, and the text object fails when less than a
//! quarter of the others reach the ratio.
//!
//! Glyph boxes: this program measures whole text runs, so a run's box is split evenly among
//! its characters.

use crate::checks::contrast;
use crate::content::Kind;
use crate::model::PdfDoc;
use crate::util::*;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Object, Stream};
use std::sync::Arc;

pub const LARGE_PT: f64 = 18.0;
pub const LARGE_BOLD_PT: f64 = 14.0;
pub const RATIO_LARGE: f64 = 3.0;
pub const RATIO_NORMAL: f64 = 4.5;
pub const MIN_COVERAGE: f64 = 0.45;
/// Below this a sample is the drawn letter itself.
const OWN: f64 = 1.1;
/// 3x3 sample grid: (dx in quarter widths, dy in quarter heights, weight).
pub const SAMPLES: [(f64, f64, u32); 9] = [(-1.0, 1.0, 1), (0.0, 1.0, 2), (1.0, 1.0, 1), (-1.0, 0.0, 2), (0.0, 0.0, 3), (1.0, 0.0, 2), (-1.0, -1.0, 1), (0.0, -1.0, 2), (1.0, -1.0, 1)];

/// Removes the text-showing operators from a content stream (line moves are kept).
fn strip_text(data: &[u8]) -> Option<Vec<u8>> {
    let c = Content::decode(data).ok()?;
    let mut out = Vec::with_capacity(c.operations.len());
    for op in c.operations {
        match op.operator.as_str() {
            "Tj" | "TJ" => {}
            "'" => out.push(Operation::new("T*", vec![])),
            "\"" => {
                if op.operands.len() == 3 {
                    out.push(Operation::new("Tw", vec![op.operands[0].clone()]));
                    out.push(Operation::new("Tc", vec![op.operands[1].clone()]));
                }
                out.push(Operation::new("T*", vec![]));
            }
            _ => out.push(op),
        }
    }
    (Content { operations: out }).encode().ok()
}

/// A copy of the document whose pages and form XObjects draw everything except text.
fn textless_bytes(d: &PdfDoc) -> Option<Vec<u8>> {
    let mut doc = d.doc.clone();
    for page in d.pages.iter() {
        let data = doc.get_page_content(*page);
        if let Some(b) = strip_text(&data) {
            let id = doc.add_object(Object::Stream(Stream::new(Dictionary::new(), b)));
            if let Ok(pd) = doc.get_dictionary_mut(*page) {
                pd.set("Contents", Object::Reference(id));
            }
        }
    }
    let forms: Vec<lopdf::ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(id, o)| match o {
            Object::Stream(s) if get_name(&d.doc, &s.dict, b"Subtype").as_deref() == Some("Form") => Some(*id),
            _ => None,
        })
        .collect();
    for id in forms {
        if let Ok(Object::Stream(s)) = doc.get_object_mut(id) {
            let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
            if let Some(b) = strip_text(&data) {
                s.dict.remove(b"Filter");
                s.dict.remove(b"DecodeParms");
                s.set_content(b);
            }
        }
    }
    let mut buf = vec![];
    doc.save_to(&mut buf).ok()?;
    Some(buf)
}

/// Returns (page index, number of text objects with insufficient contrast) for every page with failures.
pub fn low_contrast(d: &PdfDoc) -> Vec<(usize, usize)> {
    let Some(bytes) = textless_bytes(d) else { return vec![] };
    let Ok(pdf) = Pdf::new(Arc::new(bytes)) else { return vec![] };
    let pages = pdf.pages();
    let settings = InterpreterSettings::default();
    let mut out = vec![];
    for (pi, pc) in d.content.iter().enumerate() {
        let texts: Vec<_> = pc.items.iter().filter(|it| it.kind == Kind::Text && it.render_mode <= 2 && !it.in_artifact && !it.text.trim().is_empty()).collect();
        if texts.is_empty() {
            continue;
        }
        let Ok(pd) = d.doc.get_dictionary(d.pages[pi]) else { continue };
        let crop = crate::checks::inherited_rect(d, pd, b"CropBox").or_else(|| crate::checks::inherited_rect(d, pd, b"MediaBox")).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let rot = get_int(&d.doc, pd, b"Rotate").unwrap_or(0).rem_euclid(360);
        if rot != 0 {
            continue; // sampling positions are mapped for unrotated pages only
        }
        let Some(page) = pages.get(pi) else { continue };
        let cache = RenderCache::new();
        let pix = render(page, &cache, &settings, &RenderSettings::default(), &PixmapSettings { x_scale: 1.0, y_scale: 1.0, bg_color: WHITE });
        let (w, h) = (pix.width() as i64, pix.height() as i64);
        let px = pix.data_as_u8_slice();
        let bg = |x: f64, y: f64| -> Option<[f32; 3]> {
            let (ix, iy) = ((x - crop[0]).floor() as i64, (crop[3] - y).floor() as i64);
            if ix < 0 || iy < 0 || ix >= w || iy >= h {
                return None;
            }
            let o = ((iy * w + ix) * 4) as usize;
            Some([px[o] as f32 / 255.0, px[o + 1] as f32 / 255.0, px[o + 2] as f32 / 255.0])
        };
        let mut low = 0;
        for it in texts {
            let large = it.font_size >= if it.bold { LARGE_BOLD_PT } else { LARGE_PT };
            let need = if large { RATIO_LARGE } else { RATIO_NORMAL };
            let chars: Vec<char> = it.text.chars().collect();
            let n = chars.len().max(1) as f64;
            let gw = (it.bbox[2] - it.bbox[0]) / n;
            let gh = it.bbox[3] - it.bbox[1];
            let (mut seen, mut enough) = (0u32, 0u32);
            let apart = if it.clear { 2.0 } else { 4.0 };
            for (k, ch) in chars.iter().enumerate() {
                if ch.is_whitespace() {
                    continue;
                }
                let (cx, cy) = (it.bbox[0] + gw * (k as f64 + 0.5), it.bbox[1] + gh / 2.0);
                let (mut sum, mut count) = (0u32, 0u32);
                for (dx, dy, wgt) in SAMPLES {
                    if let Some(c) = bg(cx + dx * gw / apart, cy + dy * gh / apart) {
                        if it.clear {
                            let ratio = contrast(c, it.fill);
                            seen += u32::from(ratio >= OWN);
                            enough += u32::from(ratio >= need);
                            continue;
                        }
                        count += 1;
                        if contrast(c, it.fill) >= need {
                            sum += wgt;
                        }
                    }
                }
                if count > 0 && (sum as f64 / count as f64) < MIN_COVERAGE {
                    low += 1;
                    break;
                }
            }
            if it.clear && enough * 4 < seen.max(1) {
                low += 1;
            }
        }
        if low > 0 {
            out.push((pi, low));
        }
    }
    out
}
