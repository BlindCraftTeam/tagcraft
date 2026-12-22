//! Tests for OCR: a page that is only a picture of text, read with Tesseract.

use super::*;
use crate::checks::{self, CheckSet};

/// A picture of two lines of text, as raw RGB with its size.
fn words_picture() -> (Vec<u8>, u32, u32) {
    // draw the words with the PDF renderer, then use that picture
    let mut words = crate::measure::build(&["BT /F1 28 Tf 20 60 Td (Spring garden news) Tj ET BT /F1 28 Tf 20 20 Td (Volunteers meet on Saturday) Tj ET"], None, Some("en-US"));
    let bytes = Arc::new(words.to_bytes().unwrap());
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
    let (img, _, _) = render_area(&pdf, 0, PageGeom { cb: [0.0, 0.0, 595.0, 842.0], rot: 0 }, [0.0, 0.0, 595.0, 110.0]).unwrap();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

/// A one-page document drawn by `content`, with the words picture as /Im0, an optional tag
/// tree, page entries and extra resources.
fn page_with_picture(content: &str, tree: Option<Vec<crate::measure::E>>, page_entries: Vec<(&str, Object)>, extra: impl FnOnce(&mut PdfDoc, ObjectId, &mut Dictionary)) -> PdfDoc {
    let (raw, w, h) = words_picture();
    let mut d = crate::measure::build(&[content], tree, Some("en-US"));
    let mut st = Stream::new(
        dict(vec![
            ("Type", name_obj("XObject")),
            ("Subtype", name_obj("Image")),
            ("Width", Object::Integer(w as i64)),
            ("Height", Object::Integer(h as i64)),
            ("ColorSpace", name_obj("DeviceRGB")),
            ("BitsPerComponent", Object::Integer(8)),
        ]),
        raw,
    );
    let _ = st.compress();
    let im = d.doc.add_object(st);
    let page_id = d.pages[0];
    let mut res = crate::content::page_resources(&d.doc, page_id);
    res.set("XObject", Object::Dictionary(dict(vec![("Im0", Object::Reference(im))])));
    extra(&mut d, im, &mut res);
    let pd = d.doc.get_dictionary_mut(page_id).unwrap();
    pd.set("Resources", Object::Dictionary(res));
    for (k, v) in page_entries {
        pd.set(k, v);
    }
    PdfDoc::load(d.to_bytes().unwrap(), None).unwrap()
}

/// A page that is only a picture of text, tagged as a Figure (what a scanner makes, once
/// someone has tagged the scan as one picture).
fn scanned() -> PdfDoc {
    page_with_picture("q 420 0 0 77.6 60 600 cm /Figure <</MCID 0>> BDC /Im0 Do EMC Q", Some(vec![crate::measure::el("Document", vec![crate::measure::mc("Figure", 0, 0)])]), vec![], |_, _, _| {})
}

/// The text the page now carries, from left to right as written.
fn ocr_text(d: &PdfDoc) -> String {
    d.content[0].items.iter().filter(|i| i.kind == Kind::Text && i.render_mode == 3 && !i.in_artifact).map(|i| i.text.clone()).collect()
}

/// The OCR engine and its English are part of TagCraft, so OCR always runs.
fn ready() -> bool {
    tesseract().is_ok() && installed().iter().any(|(c, _)| c == "eng")
}

#[test]
fn languages_follow_the_document_language() {
    assert_eq!(language_for(Some("en-US")), "eng");
    assert_eq!(language_for(Some("de-DE")), "deu");
    assert_eq!(language_for(Some("nb")), "nor");
    assert_eq!(language_for(Some("zh-TW")), "chi_tra");
    assert_eq!(language_for(None), "eng");
}

#[test]
fn scanned_pages_are_named() {
    // pictures and no text: needs OCR
    assert_eq!(scan_hints(&scanned()), ScanHints { pictures_only: vec![0], hidden_layer: vec![] });
    // a scanner's hidden, untagged text over the picture
    let layer = page_with_picture("q 420 0 0 77.6 60 600 cm /Im0 Do Q BT 3 Tr /F1 20 Tf 70 640 Td (Spnng gardcn ncws) Tj ET", None, vec![], |_, _, _| {});
    assert_eq!(scan_hints(&layer), ScanHints { pictures_only: vec![], hidden_layer: vec![0] });
    // a picture beside visible text, and a page of text alone: nothing to say
    let mixed = page_with_picture("q 420 0 0 77.6 60 600 cm /Im0 Do Q BT /F1 12 Tf 60 500 Td (A caption) Tj ET", None, vec![], |_, _, _| {});
    assert_eq!(scan_hints(&mixed), ScanHints::default());
    let text = crate::measure::build(&["BT /F1 12 Tf 60 500 Td (Just text) Tj ET"], None, Some("en-US"));
    assert_eq!(scan_hints(&text), ScanHints::default());
    // after OCR the page has tagged text and is no longer named
    let mut d = scanned();
    d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, false).unwrap());
    let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
    assert_eq!(scan_hints(&d), ScanHints::default());
    assert_eq!(page_list(&[0, 1, 2, 4, 6, 7]), "1-3, 5, 7-8");
}

#[test]
fn tsv_becomes_paragraphs_in_points() {
    let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n5\t1\t1\t1\t1\t1\t0\t0\t300\t100\t96\tHello\n5\t1\t1\t1\t1\t2\t400\t0\t300\t100\t95\tthere\n5\t1\t2\t1\t1\t1\t0\t200\t300\t100\t-1\t\n5\t1\t2\t1\t1\t2\t0\t200\t300\t100\t90\tNext\n";
    let s = 72.0 / 300.0;
    let p = parse_tsv(tsv, |b| [b[0] * s, 1000.0 - b[3] * s, b[2] * s, 1000.0 - b[1] * s]);
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].text(), "Hello there");
    assert_eq!(p[1].text(), "Next");
    assert!((p[0].lines[0].words[0].bbox[2] - 72.0).abs() < 0.01);
}

#[test]
fn a_scanned_picture_becomes_tagged_text() {
    if !ready() {
        eprintln!("Tesseract with English isn't available here: OCR test skipped");
        return;
    }
    let mut d = scanned();
    let msg = d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, false).unwrap());
    assert!(msg.contains("paragraphs were added"), "{msg}");
    assert_eq!(d.undo.len(), 1, "one undo step");
    let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
    let text: String = d.content[0].items.iter().filter(|i| i.kind == Kind::Text && i.render_mode == 3).map(|i| i.text.clone()).collect();
    assert!(text.contains("Spring") && text.contains("Saturday"), "{text:?}");
    // the words sit over the picture
    for it in d.content[0].items.iter().filter(|i| i.kind == Kind::Text) {
        assert!(it.bbox[0] >= 55.0 && it.bbox[2] <= 485.0 && it.bbox[1] >= 595.0 && it.bbox[3] <= 682.0, "{:?} {:?}", it.text, it.bbox);
        assert!(it.mcid.is_some() && !it.in_artifact);
    }
    // the picture is an artifact, the Figure tag is gone, the text is in P tags
    let img = d.content[0].items.iter().find(|i| i.kind == Kind::Image).unwrap();
    assert!(img.in_artifact && img.mcid.is_none());
    let roles: Vec<&str> = d.tree.order.iter().map(|i| d.tree.nodes[i].role()).collect();
    assert!(!roles.contains(&"Figure") && roles.iter().filter(|r| **r == "P").count() >= 1, "{roles:?}");
    let all: String = d.tree.order.iter().filter(|i| d.tree.nodes[i].role() == "P").map(|i| d.full_text(*i)).collect::<Vec<_>>().join(" ");
    assert!(all.contains("garden") && all.contains("Volunteers"), "{all}");
    // the font is embedded with a Unicode map, and invisible text has no contrast to check
    let r = checks::run(&d, Default::default());
    let bad: Vec<&str> = r.issues.iter().filter(|i| i.set == CheckSet::PdfUa && (i.msg.contains("GlyphLess") || i.msg.contains("CIDToGIDMap") || i.msg.contains("Unicode") || i.msg.contains("embedded"))).map(|i| i.msg.as_str()).collect();
    assert!(bad.is_empty(), "{bad:?}");
    assert!(!r.issues.iter().any(|i| i.check.contains("ontrast")), "contrast on invisible text");
}

#[test]
fn ocr_text_can_become_alternative_text() {
    if !ready() {
        eprintln!("Tesseract with English isn't available here: OCR test skipped");
        return;
    }
    let mut d = scanned();
    let fig = *d.tree.order.iter().find(|i| d.tree.nodes[i].role() == "Figure").unwrap();
    let msg = d.one_step(|d| run(d, &Target::Elements(vec![fig]), "eng", Mode::AltText, false).unwrap());
    assert!(msg.starts_with("Alternative text set on 1 tags"), "{msg}");
    let alt = d.tree.nodes[&fig].alt.clone().unwrap_or_default();
    assert!(alt.contains("Spring") && alt.contains("Saturday"), "{alt}");
}


#[test]
fn a_turned_scan_is_read_upright() {
    // the page turns 90 degrees as shown; the picture is stored turned the other way, so it
    // shows upright (as scanners write landscape pages)
    let mut d = page_with_picture("q 0 420 -77.6 0 195 60 cm /Im0 Do Q", None, vec![("Rotate", Object::Integer(90))], |_, _, _| {});
    let msg = d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, false).unwrap());
    assert!(msg.contains("paragraphs were added"), "{msg}");
    let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
    let t = ocr_text(&d);
    assert!(t.contains("Spring") && t.contains("Saturday"), "{t:?}");
    for it in d.content[0].items.iter().filter(|i| i.kind == Kind::Text) {
        assert!(it.bbox[0] >= 112.0 && it.bbox[2] <= 200.0 && it.bbox[1] >= 55.0 && it.bbox[3] <= 485.0, "{:?} {:?}", it.text, it.bbox);
    }
    // a document without tags gets a Document tag holding the P tags
    let roles: Vec<&str> = d.tree.order.iter().map(|i| d.tree.nodes[i].role()).collect();
    assert_eq!(roles.first(), Some(&"Document"), "{roles:?}");
}

#[test]
fn a_picture_that_cannot_be_singled_out_is_read_on_the_whole_page() {
    // the picture is painted through a pattern: the page has no picture object of its own
    let mut d = page_with_picture("/Pattern cs /P0 scn 60 600 420 77.6 re f", None, vec![], |d, im, res| {
        let mut pat = Stream::new(
            dict(vec![
                ("Type", name_obj("Pattern")),
                ("PatternType", Object::Integer(1)),
                ("PaintType", Object::Integer(1)),
                ("TilingType", Object::Integer(1)),
                ("BBox", Object::Array(vec![0.into(), 0.into(), Object::Real(420.0), Object::Real(77.6)])),
                ("XStep", Object::Real(420.0)),
                ("YStep", Object::Real(77.6)),
                ("Matrix", Object::Array(vec![1.into(), 0.into(), 0.into(), 1.into(), 60.into(), 600.into()])),
                ("Resources", Object::Dictionary(dict(vec![("XObject", Object::Dictionary(dict(vec![("Im0", Object::Reference(im))])))]))),
            ]),
            b"q 420 0 0 77.6 0 0 cm /Im0 Do Q".to_vec(),
        );
        let _ = pat.compress();
        let pid = d.doc.add_object(pat);
        res.set("Pattern", Object::Dictionary(dict(vec![("P0", Object::Reference(pid))])));
    });
    assert!(!d.content[0].items.iter().any(|i| i.kind == Kind::Image));
    let msg = d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, false).unwrap());
    assert!(msg.contains("whole page was read") && msg.contains("paragraphs were added"), "{msg}");
    let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
    let t = ocr_text(&d);
    assert!(t.contains("garden") && t.contains("Volunteers"), "{t:?}");
}

#[test]
fn a_wrong_text_layer_can_be_read_again() {
    // a scanner's own hidden text over the picture, with wrong words and no tags
    let page = "q 420 0 0 77.6 60 600 cm /Im0 Do Q BT 3 Tr /F1 20 Tf 70 640 Td (Spnng gardcn ncws) Tj ET";
    let mut d = page_with_picture(page, None, vec![], |_, _, _| {});
    let msg = d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, false).unwrap());
    assert!(msg.contains("already have a text layer") && msg.contains("Read again"), "{msg}");
    let msg = d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, true).unwrap());
    assert!(msg.contains("paragraphs were added"), "{msg}");
    let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
    let old = d.content[0].items.iter().find(|i| i.text.contains("Spnng")).unwrap();
    assert!(old.in_artifact, "the old text layer is an artifact now");
    let t = ocr_text(&d);
    assert!(t.contains("Spring") && !t.contains("Spnng"), "{t:?}");
}

#[test]
fn a_picture_inside_a_form_becomes_an_artifact() {
    if !ready() {
        eprintln!("Tesseract with English isn't available here: OCR test skipped");
        return;
    }
    // the scan painted through a form XObject, untagged, with a line of real text after it
    let mut d = page_with_picture("q /Fm0 Do Q BT /F1 12 Tf 60 500 Td (Page text after the scan) Tj ET", None, vec![], |d, im, res| {
        let form = Stream::new(
            dict(vec![
                ("Type", name_obj("XObject")),
                ("Subtype", name_obj("Form")),
                ("BBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()])),
                ("Resources", Object::Dictionary(dict(vec![("XObject", Object::Dictionary(dict(vec![("Im0", Object::Reference(im))])))]))),
            ]),
            b"q 420 0 0 77.6 60 600 cm /Im0 Do Q".to_vec(),
        );
        let fid = d.doc.add_object(form);
        res.set("XObject", Object::Dictionary(dict(vec![("Fm0", Object::Reference(fid))])));
    });
    let img = d.content[0].items.iter().find(|i| i.kind == Kind::Image).unwrap();
    assert!(img.ops.is_none() && img.form.is_some(), "the picture is inside the form");
    let msg = d.one_step(|d| run(d, &Target::Page(0), "eng", Mode::TextTags, false).unwrap());
    assert!(msg.contains("paragraphs were added"), "{msg}");
    let d = PdfDoc::load(d.to_bytes().unwrap(), None).unwrap();
    let img = d.content[0].items.iter().find(|i| i.kind == Kind::Image).unwrap();
    assert!(img.in_artifact, "the picture is an artifact under the text OCR found");
    assert!(ocr_text(&d).contains("garden"));
    let after = d.content[0].items.iter().find(|i| i.text.contains("Page text after")).unwrap();
    assert!(after.mcid.is_none() && !after.in_artifact, "the page's own text is left as it was");
}
