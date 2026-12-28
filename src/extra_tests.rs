//! Tests for the Font tools and the table-of-contents links, on small PDFs built here.

use super::*;
use crate::checks::{self, CheckSet};
use lopdf::Document;

fn dict(p: Vec<(&str, Object)>) -> Dictionary {
    let mut d = Dictionary::new();
    for (k, v) in p {
        d.set(k, v);
    }
    d
}

fn helv(doc: &mut Document) -> ObjectId {
    doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("Type1")), ("BaseFont", name_obj("Helvetica")), ("Encoding", name_obj("WinAnsiEncoding"))]))
}

type Res = Box<dyn Fn(&mut Document) -> Dictionary>;

/// Pages from content and resources; `setup` may add objects and catalog entries.
fn build(pages: Vec<(&str, Res)>, setup: impl FnOnce(&mut Document, ObjectId, &[ObjectId])) -> PdfDoc {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let (mut kids, mut ids) = (vec![], vec![]);
    for (c, res) in pages {
        let r = res(&mut doc);
        let s = doc.add_object(Stream::new(Dictionary::new(), c.as_bytes().to_vec()));
        let p = doc.add_object(dict(vec![
            ("Type", name_obj("Page")),
            ("Parent", Object::Reference(pages_id)),
            ("MediaBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()])),
            ("Contents", Object::Reference(s)),
            ("Resources", Object::Dictionary(r)),
        ]));
        kids.push(Object::Reference(p));
        ids.push(p);
    }
    doc.objects.insert(pages_id, Object::Dictionary(dict(vec![("Type", name_obj("Pages")), ("Kids", Object::Array(kids)), ("Count", Object::Integer(ids.len() as i64))])));
    let cat = doc.add_object(dict(vec![("Type", name_obj("Catalog")), ("Pages", Object::Reference(pages_id))]));
    doc.trailer.set("Root", Object::Reference(cat));
    setup(&mut doc, cat, &ids);
    let mut buf = vec![];
    doc.save_to(&mut buf).unwrap();
    PdfDoc::load(buf, None).unwrap()
}

fn reload(d: &mut PdfDoc) -> PdfDoc {
    PdfDoc::load(d.to_bytes().unwrap(), None).unwrap()
}

fn texts(d: &PdfDoc, pi: usize) -> Vec<String> {
    d.content[pi].items.iter().filter(|i| i.kind == crate::content::Kind::Text).map(|i| i.text.clone()).collect()
}

fn font_res(doc: &mut Document) -> Dictionary {
    let f = helv(doc);
    dict(vec![("Font", Object::Dictionary(dict(vec![("F1", Object::Reference(f))])))])
}

#[test]
fn insert_spaces_follows_the_original() {
    use crate::measure::{build as tagged, el, mc};
    // three tagged lines and one untagged; a space in Helvetica 12 pt is 3.336 pt
    let c = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td [(Hello) -417 (World)] TJ ET EMC\n\
             /P <</MCID 1>> BDC BT /F1 12 Tf 50 650 Td (Good) Tj 35 0 Td (Morning) Tj ET EMC\n\
             /P <</MCID 2>> BDC BT /F1 12 Tf 50 600 Td [(close) -100 (ly)] TJ ET EMC\n\
             BT /F1 12 Tf 50 550 Td (un) Tj 30 0 Td (tagged) Tj ET";
    let mut d = tagged(&[c], Some(vec![el("Document", vec![mc("P", 0, 0), mc("P", 0, 1), mc("P", 0, 2)])]), Some("en-US"));
    let msg = crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default());
    let d = reload(&mut d);
    let by = crate::dump::strings_by_mcid(&d);
    let by_mcid: Vec<String> = (0..3).map(|k| by.get(&k).cloned().unwrap_or_default().concat()).collect();
    // 1.5 spaces inside the TJ: a space; a line break after "World" and after "Morning": a space;
    // 1.7 spaces between "Good" and "Morning": a space; 0.36 spaces in "close ly": none (under 70 %)
    assert_eq!(by_mcid, vec!["Hello World ".to_string(), "Good Morning ".to_string(), "closely".to_string()], "{msg}");
    assert_eq!(msg, "4 spaces inserted on 1 pages.");
    // untagged text is left alone
    assert!(texts(&d, 0).iter().any(|t| t == "un") && texts(&d, 0).iter().any(|t| t == "tagged"));
    // the gap inside the TJ shrank by the space's width (278), so "World" stays where it was
    let ops = Content::decode(&d.doc.get_page_content(d.pages[0])).unwrap().operations;
    let tj = ops.iter().find(|o| o.operator == "TJ").unwrap();
    let Object::Array(parts) = &tj.operands[0] else { panic!() };
    assert!((num_of(&parts[1]).unwrap() + 139.0).abs() < 0.01, "{parts:?}");
    // nothing moved: every piece of text starts where it did
    let before = crate::measure::build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0), mc("P", 0, 1), mc("P", 0, 2)])]), Some("en-US"));
    let xs = |d: &PdfDoc| d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Text).map(|i| (i.bbox[0] * 10.0).round() as i64).collect::<Vec<_>>();
    assert_eq!(xs(&before), xs(&d));
}

#[test]
fn insert_spaces_with_the_built_in_space_font() {
    use crate::measure::{build as tagged, el, mc};
    let c = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Good) Tj 35 0 Td (Morning) Tj ET EMC";
    let mut d = tagged(&[c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
    let opt = crate::spaces::SpaceOptions { force_font: true, ..Default::default() };
    assert_eq!(crate::spaces::insert_spaces(&mut d, opt), "1 spaces inserted on 1 pages.");
    let d = reload(&mut d);
    assert_eq!(crate::dump::strings_by_mcid(&d).get(&0).cloned().unwrap_or_default(), vec!["Good", " ", "Morning"], "the space is its own string, in the space font");
    assert_eq!(d.content[0].text_of((None, 0)), "Good Morning");
    let ops = Content::decode(&d.doc.get_page_content(d.pages[0])).unwrap().operations;
    assert!(ops.iter().any(|o| o.operator == "Tf" && o.operands.first() == Some(&Object::Name(b"TCSpace".to_vec()))));
    // its glyph is empty and its Unicode is a space
    assert!(checks::run(&d, Default::default()).issues.iter().all(|i| !i.msg.contains("Unicode")));
}

#[test]
fn flatten_inlines_forms_but_keeps_tagged_ones() {
    let mut d = build(
        vec![(
            "q /Fm1 Do Q q /Fm2 Do Q",
            Box::new(|doc: &mut Document| {
                let f = helv(doc);
                let fr = dict(vec![("Font", Object::Dictionary(dict(vec![("F1", Object::Reference(f))])))]);
                let bbox = Object::Array(vec![0.into(), 0.into(), 200.into(), 50.into()]);
                let s1 = Stream::new(dict(vec![("Type", name_obj("XObject")), ("Subtype", name_obj("Form")), ("BBox", bbox.clone()), ("Matrix", Object::Array(vec![1.into(), 0.into(), 0.into(), 1.into(), 100.into(), 500.into()])), ("Resources", Object::Dictionary(fr.clone()))]), b"BT /F1 12 Tf 10 10 Td (Inside) Tj ET".to_vec());
                let fm1 = doc.add_object(s1);
                let s2 = Stream::new(dict(vec![("Type", name_obj("XObject")), ("Subtype", name_obj("Form")), ("BBox", bbox), ("Resources", Object::Dictionary(fr))]), b"/P <</MCID 0>> BDC BT /F1 12 Tf 10 30 Td (Tagged) Tj ET EMC".to_vec());
                let fm2 = doc.add_object(s2);
                dict(vec![("XObject", Object::Dictionary(dict(vec![("Fm1", Object::Reference(fm1)), ("Fm2", Object::Reference(fm2))])))])
            }),
        )],
        |_, _, _| {},
    );
    let msg = flatten_forms(&mut d);
    assert_eq!(msg, "1 form XObjects flattened on 1 pages. 1 were kept because they hold tagged content or a transparency group.");
    let d = reload(&mut d);
    let ops = Content::decode(&d.doc.get_page_content(d.pages[0])).unwrap().operations;
    assert_eq!(ops.iter().filter(|o| o.operator == "Do").count(), 1, "only the tagged form is still painted as a form");
    assert!(ops.iter().any(|o| o.operator == "cm"));
    let t = texts(&d, 0);
    assert!(t.contains(&"Inside".to_string()) && t.contains(&"Tagged".to_string()), "{t:?}");
    let inside = d.content[0].items.iter().find(|i| i.text == "Inside").unwrap();
    assert!(inside.ops.is_some(), "the text is now in the page's own content");
    assert!((inside.bbox[0] - 110.0).abs() < 0.5, "the form's matrix still places it: {:?}", inside.bbox);
}

#[test]
fn cid_map_and_unicode_editing() {
    let mut d = build(
        vec![(
            "BT /F0 12 Tf 50 700 Td <00010002> Tj ET",
            Box::new(|doc: &mut Document| {
                let ff = doc.add_object(Stream::new(Dictionary::new(), vec![0u8; 16]));
                let desc = doc.add_object(dict(vec![("Type", name_obj("FontDescriptor")), ("FontName", name_obj("ABCDEF+Demo")), ("Flags", Object::Integer(4)), ("FontFile2", Object::Reference(ff))]));
                let csi = dict(vec![("Registry", Object::string_literal("Adobe")), ("Ordering", Object::string_literal("Identity")), ("Supplement", Object::Integer(0))]);
                let cid = doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("CIDFontType2")), ("BaseFont", name_obj("ABCDEF+Demo")), ("CIDSystemInfo", Object::Dictionary(csi)), ("FontDescriptor", Object::Reference(desc))]));
                let f0 = doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("Type0")), ("BaseFont", name_obj("ABCDEF+Demo")), ("Encoding", name_obj("Identity-H")), ("DescendantFonts", Object::Array(vec![Object::Reference(cid)]))]));
                dict(vec![("Font", Object::Dictionary(dict(vec![("F0", Object::Reference(f0))])))])
            }),
        )],
        |_, _, _| {},
    );
    let ua = |d: &PdfDoc, check: &str, word: &str| checks::run(d, checks::Options::default()).issues.iter().any(|i| i.set == CheckSet::PdfUa && i.check == check && i.msg.contains(word));
    assert!(ua(&d, "Font encodings", "CIDToGIDMap"));
    assert_eq!(fix_cid_to_gid(&mut d), "CIDToGIDMap set to Identity in 1 Type 2 CID font.");
    let mut d = reload(&mut d);
    assert!(!ua(&d, "Font encodings", "CIDToGIDMap"));
    // Unicode: both codes start without a mapping
    assert!(ua(&d, "Unicode mapping", "Unicode"));
    let fonts = fonts_and_codes(&d);
    assert_eq!(fonts.len(), 1);
    assert_eq!(fonts[0].codes.iter().map(|c| c.0).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(fonts[0].unmapped(), 2);
    set_unicode(&mut d, fonts[0].id, &[(1, "O".into()), (2, "K".into())]);
    let d = reload(&mut d);
    assert!(!ua(&d, "Unicode mapping", "Unicode"));
    assert_eq!(texts(&d, 0), vec!["OK".to_string()]);
}

#[test]
fn toc_entries_link_to_their_headings() {
    let toci_page = "/TOCI <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Chapter One ........ 2) Tj ET EMC";
    let head_page = "/H1 <</MCID 0>> BDC BT /F1 20 Tf 50 750 Td (Chapter One) Tj ET EMC";
    let mut d = build(vec![(toci_page, Box::new(font_res)), (head_page, Box::new(font_res))], |doc, cat, pages| {
        let root = doc.new_object_id();
        let docel = doc.new_object_id();
        let toc = doc.new_object_id();
        let toci = doc.add_object(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("TOCI")), ("P", Object::Reference(toc)), ("Pg", Object::Reference(pages[0])), ("K", Object::Integer(0))]));
        let h1 = doc.add_object(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("H1")), ("P", Object::Reference(docel)), ("Pg", Object::Reference(pages[1])), ("K", Object::Integer(0))]));
        doc.objects.insert(toc, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("TOC")), ("P", Object::Reference(docel)), ("K", Object::Array(vec![Object::Reference(toci)]))])));
        doc.objects.insert(docel, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("Document")), ("P", Object::Reference(root)), ("K", Object::Array(vec![Object::Reference(toc), Object::Reference(h1)]))])));
        doc.objects.insert(root, Object::Dictionary(dict(vec![("Type", name_obj("StructTreeRoot")), ("K", Object::Reference(docel))])));
        let c = doc.get_dictionary_mut(cat).unwrap();
        c.set("StructTreeRoot", Object::Reference(root));
        c.set("MarkInfo", Object::Dictionary(dict(vec![("Marked", Object::Boolean(true))])));
    });
    d.rebuild_parent_tree();
    let quality = |d: &PdfDoc| checks::run(d, checks::Options::default()).issues.iter().filter(|i| i.set == CheckSet::Quality && i.check == "Table of contents").count();
    assert_eq!(quality(&d), 1, "an unlinked TOCI is reported");
    let (rows, heads) = toc_rows(&d);
    assert_eq!(rows.len(), 1);
    assert_eq!(heads.len(), 1);
    assert_eq!(rows[0].target, Some(heads[0].0), "matched by text, ignoring leaders and the page number");
    let msg = link_toc(&mut d, &[(rows[0].toci, heads[0].0)]);
    assert_eq!(msg, "1 table of contents entries linked to their headings.");
    let d = reload(&mut d);
    assert_eq!(quality(&d), 0);
    let toci = d.tree.order.iter().find(|i| d.tree.nodes[i].role() == "TOCI").unwrap();
    let link = d.tree.nodes[toci].elem_kids().next().unwrap();
    assert_eq!(d.tree.nodes[&link].role(), "Link");
    assert_eq!(d.full_text(link).trim(), "Chapter One ........ 2");
    let p1 = d.doc.get_dictionary(d.pages[0]).unwrap();
    let annots = as_list(&d.doc, p1.get(b"Annots").unwrap());
    assert_eq!(annots.len(), 1);
    let Object::Dictionary(a) = deref(&d.doc, &annots[0]).clone() else { panic!() };
    let dest = as_list(&d.doc, a.get(b"Dest").unwrap());
    assert_eq!(dest[0], Object::Reference(d.pages[1]), "jumps to the heading's page");
    assert!(a.has(b"StructParent"), "the annotation is in the parent tree");
    assert!(!checks::run(&d, Default::default()).issues.iter().any(|i| i.check == "Structural parent tree"));
}

#[test]
fn new_tools_keep_the_sample_intact() {
    let mut d = PdfDoc::load(crate::sample::sample_pdf(), None).unwrap();
    let tags = d.tree.nodes.len();
    let text: Vec<String> = (0..d.pages.len()).flat_map(|p| texts(&d, p)).collect();
    fix_cid_to_gid(&mut d);
    flatten_forms(&mut d);
    let msg = crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default());
    // tagged text that ends a line or sits beside the next piece with only a gap gets a space
    assert!(msg.ends_with("spaces inserted on 2 pages."), "{msg}");
    let (rows, _) = toc_rows(&d);
    assert!(rows.is_empty());
    let mut d = reload(&mut d);
    assert_eq!(d.tree.nodes.len(), tags);
    let after: Vec<String> = (0..d.pages.len()).flat_map(|p| texts(&d, p)).collect();
    // only spaces were added, at the ends of pieces; the artifacts (header, page numbers) kept theirs
    assert_eq!(after.iter().map(|t| t.trim_end()).collect::<Vec<_>>(), text.iter().map(|t| t.trim_end()).collect::<Vec<_>>());
    assert!(after.iter().any(|t| t == "1. "), "{after:?}");
    // a second run finds nothing more to do
    assert!(crate::spaces::insert_spaces(&mut d, crate::spaces::SpaceOptions::default()).starts_with("No missing spaces"));
    let f = fonts_and_codes(&d);
    assert_eq!(f.len(), 2);
    assert!(f.iter().all(|x| x.unmapped() == 0));
    let _ = reload(&mut d);
}

#[test]
fn artifact_untagged_content_enters_forms_with_tagged_content() {
    let mut d = build(
        vec![(
            "/Fm1 Do",
            Box::new(|doc: &mut Document| {
                let f = helv(doc);
                let fr = dict(vec![("Font", Object::Dictionary(dict(vec![("F1", Object::Reference(f))])))]);
                let s = Stream::new(dict(vec![("Type", name_obj("XObject")), ("Subtype", name_obj("Form")), ("BBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()])), ("Resources", Object::Dictionary(fr))]), b"/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Tagged) Tj ET EMC BT /F1 12 Tf 50 680 Td (Untagged) Tj ET".to_vec());
                let fm = doc.add_object(s);
                dict(vec![("XObject", Object::Dictionary(dict(vec![("Fm1", Object::Reference(fm))])))])
            }),
        )],
        |_, _, _| {},
    );
    let msg = crate::tools::artifact_untagged_content(&mut d);
    assert_eq!(msg, "1 runs of untagged content were marked as artifacts.");
    let d = reload(&mut d);
    // the page still paints the form directly
    let page = Content::decode(&d.doc.get_page_content(d.pages[0])).unwrap().operations;
    assert!(!page.iter().any(|o| o.operator == "BMC"), "{page:?}");
    // inside the form, only the untagged text became an artifact
    let untagged = d.content[0].items.iter().find(|i| i.text == "Untagged").unwrap();
    let tagged = d.content[0].items.iter().find(|i| i.text == "Tagged").unwrap();
    assert!(untagged.in_artifact && !tagged.in_artifact);
}

#[test]
fn reset_zooms_keeps_the_readers_zoom_on_link_destinations() {
    // four links on page 1: an explicit XYZ Dest, a GoTo action with an XYZ D, a named XYZ
    // destination written in the name tree, and an explicit Fit destination (left as it is)
    let mut d = build(vec![("BT ET", Box::new(|_: &mut Document| Dictionary::new())), ("BT ET", Box::new(|_: &mut Document| Dictionary::new()))], |doc, cat, pages| {
        let p2 = Object::Reference(pages[1]);
        let xyz = |z: f32| Object::Array(vec![p2.clone(), name_obj("XYZ"), 0.into(), 800.into(), Object::Real(z)]);
        let link = |extra: (&str, Object)| dict(vec![("Type", name_obj("Annot")), ("Subtype", name_obj("Link")), ("Rect", Object::Array(vec![0.into(), 0.into(), 10.into(), 10.into()])), extra]);
        let a1 = doc.add_object(link(("Dest", xyz(2.0))));
        let a2 = doc.add_object(link(("A", Object::Dictionary(dict(vec![("S", name_obj("GoTo")), ("D", xyz(1.5))])))));
        let a3 = doc.add_object(link(("Dest", Object::string_literal("chap1"))));
        let a4 = doc.add_object(link(("Dest", Object::Array(vec![p2.clone(), name_obj("Fit")]))));
        let tree = doc.add_object(dict(vec![("Names", Object::Array(vec![Object::string_literal("chap1"), xyz(3.0)]))]));
        let names = doc.add_object(dict(vec![("Dests", Object::Reference(tree))]));
        if let Ok(c) = doc.get_dictionary_mut(cat) {
            c.set("Names", Object::Reference(names));
        }
        if let Ok(p) = doc.get_dictionary_mut(pages[0]) {
            p.set("Annots", Object::Array([a1, a2, a3, a4].iter().map(|a| Object::Reference(*a)).collect()));
        }
    });
    let msg = d.one_step(crate::tools::reset_zooms);
    assert!(msg.contains("on 3 link destinations"), "{msg}");
    assert_eq!(d.undo.len(), 1, "one undo step");
    let d2 = reload(&mut d);
    let zooms: Vec<String> = crate::tools::named_dests(&d2).iter().map(|(_, v)| format!("{v:?}")).collect();
    assert!(zooms[0].ends_with(" 0]"), "{zooms:?}");
    // a second run finds nothing left to change, and makes no undo step
    let msg = d.one_step(crate::tools::reset_zooms);
    assert!(msg.starts_with("No link destination"), "{msg}");
    assert_eq!(d.undo.len(), 1);
}

#[test]
fn every_tool_is_one_undo_step() {
    let mut d = crate::tests::sample();
    let before = format!("{:?}", d.doc.objects);
    for f in [crate::tools::fix_placement, crate::tools::flag_as_tagged, crate::tools::remove_suspect_flag, crate::tools::set_tab_order, crate::tools::set_link_contents] {
        let n = d.undo.len();
        d.one_step(f);
        assert!(d.undo.len() <= n + 1, "at most one step");
    }
    while d.undo() {}
    assert!(format!("{:?}", d.doc.objects) == before, "undo brings the document back");
}

/// A page with a chart drawn as a form XObject (axes, a line, two labels) between two lines of
/// text, and a form holding a line of running text.
fn chart_page() -> PdfDoc {
    build(
        vec![(
            "BT /F1 12 Tf 50 750 Td (Before the chart) Tj ET q /Fm1 Do Q BT /F1 12 Tf 50 380 Td (Figure 1. A chart) Tj ET q /Fm2 Do Q",
            Box::new(|doc: &mut Document| {
                let fr = font_res(doc);
                let form = |doc: &mut Document, m: [i64; 2], bbox: [i64; 4], c: &str| {
                    let s = Stream::new(dict(vec![("Type", name_obj("XObject")), ("Subtype", name_obj("Form")), ("BBox", Object::Array(bbox.iter().map(|v| Object::Integer(*v)).collect())), ("Matrix", Object::Array(vec![1.into(), 0.into(), 0.into(), 1.into(), m[0].into(), m[1].into()])), ("Resources", Object::Dictionary(fr.clone()))]), c.as_bytes().to_vec());
                    doc.add_object(s)
                };
                let fm1 = form(doc, [100, 420], [0, -20, 300, 200], "0 0 m 300 0 l S 0 0 m 0 200 l S 20 20 m 100 120 l 200 60 l S BT /F1 8 Tf 120 -12 Td (iterations) Tj ET BT /F1 8 Tf 5 190 Td (error) Tj ET");
                let fm2 = form(doc, [50, 200], [0, 0, 500, 40], "BT /F1 12 Tf 0 10 Td (This line of running text sits in a form) Tj ET");
                dict(vec![("Font", fr.get(b"Font").unwrap().clone()), ("XObject", Object::Dictionary(dict(vec![("Fm1", Object::Reference(fm1)), ("Fm2", Object::Reference(fm2))])))])
            }),
        )],
        |_, _, _| {},
    )
}

fn page_ops_of(d: &PdfDoc) -> Vec<String> {
    Content::decode(&d.doc.get_page_content(d.pages[0])).unwrap().operations.iter().map(|o| o.operator.clone()).collect()
}

#[test]
fn a_chart_drawn_as_a_form_is_one_entry_and_can_be_tagged() {
    use crate::contentlist::{Listing, QuickTag, State, What};
    let mut d = chart_page();
    let l = Listing::new(&d, false);
    let es = &l.pages[0];
    let seen: Vec<(String, What)> = es.iter().map(|e| (e.text.clone(), e.what)).collect();
    assert_eq!(seen, vec![
        ("Before the chart".to_string(), What::Text),
        ("iterations, error".to_string(), What::Drawing(3)),
        ("Figure 1. A chart".to_string(), What::Text),
        ("This line of running text sits in a form".to_string(), What::Text),
    ], "the chart is one entry, its axis no blank to fill in; running text in a form stays text");
    let chart = (0, es[1].items[0]);
    assert_eq!(l.suggest(&es[1]).0, crate::contentlist::Suggest::Role("Figure"));

    // the whole chart as a Figure: marked once, around the page's Do
    let t = l.tag(&mut d, &[chart], QuickTag::Role("Figure"), false).unwrap();
    let fig = t.id.unwrap();
    let ops = page_ops_of(&d);
    let at = ops.iter().position(|o| o == "Do").unwrap();
    assert_eq!(&ops[at - 1..=at + 1], &["BDC", "Do", "EMC"]);
    let d2 = reload(&mut d);
    let e = Listing::new(&d2, false).pages[0][1].clone();
    assert_eq!((e.what, matches!(e.state, State::Tagged(_))), (What::Drawing(3), true), "still one entry, now tagged");
    assert_eq!(d2.full_text(d2.tree.order.iter().copied().find(|i| d2.tree.nodes[i].s == "Figure").unwrap()), d.full_text(fig));
    // with its bounding box and placed as a block, as PDF/UA's checks ask
    let b = d.bbox_attr(fig).expect("a bounding box");
    assert!((b[0] - 100.0).abs() < 1.0 && (b[2] - 400.0).abs() < 1.0, "{b:?}");
    assert_eq!(d.attr(fig, "Layout", b"Placement").and_then(|o| name_of(&o)).as_deref(), Some("Block"));
    let issues = checks::run(&d, Default::default()).issues;
    assert!(!issues.iter().any(|i| i.elem == Some(fig) && (i.msg.contains("bounding box") || i.msg.contains("use of a \"Figure\""))), "{:?}", issues.iter().filter(|i| i.elem == Some(fig)).map(|i| &i.msg).collect::<Vec<_>>());
    assert!(d.undo());
    assert!(!page_ops_of(&d).contains(&"BDC".to_string()));

    // as an artifact
    let l = Listing::new(&d, false);
    l.tag(&mut d, &[chart], QuickTag::Artifact, false).unwrap();
    let ops = page_ops_of(&d);
    let at = ops.iter().position(|o| o == "Do").unwrap();
    assert_eq!(&ops[at - 1..=at + 1], &["BMC", "Do", "EMC"]);
    assert_eq!(Listing::new(&d, false).pages[0][1].state, State::Artifact);
    assert!(d.undo());

    // the running text's entry, which is all its form draws
    let l = Listing::new(&d, false);
    let run = (0, l.pages[0][3].items[0]);
    l.tag(&mut d, &[run], QuickTag::Role("P"), false).unwrap();
    assert!(matches!(Listing::new(&d, false).pages[0][3].state, State::Tagged(_)));
    assert!(d.undo());

    // part of the chart (a drag over one label): the chart goes into the page's own content
    // first, and only the label is tagged; one undo step puts the form back
    let label = d.content[0].items.iter().position(|i| i.text == "error").unwrap();
    d.tag_items(0, &[label], "P", false, None, crate::model::InsertPos::Inside).unwrap();
    assert_eq!(page_ops_of(&d).iter().filter(|o| *o == "Do").count(), 1, "only the chart's form was flattened");
    let it = &d.content[0].items[label];
    assert!(it.text == "error" && it.mcid.is_some() && it.form.is_none());
    assert!(d.content[0].items.iter().filter(|i| i.text == "iterations").all(|i| i.mcid.is_none()));
    let d2 = reload(&mut d);
    assert_eq!(d2.content[0].items.len(), d.content[0].items.len());
    assert!(d.undo());
    assert_eq!(page_ops_of(&d).iter().filter(|o| *o == "Do").count(), 2);
}

#[test]
fn links_go_in_link_tags_inside_their_text() {
    let mut d = build(
        vec![("BT /F1 12 Tf 50 700 Td (See the site) Tj ET BT /F1 12 Tf 130 700 Td (example.org) Tj ET", Box::new(font_res))],
        |doc, _, pages| {
            let link = |doc: &mut Document, r: [i64; 4], uri: &str| {
                let a = dict(vec![("Type", name_obj("Action")), ("S", name_obj("URI")), ("URI", Object::string_literal(uri))]);
                doc.add_object(dict(vec![("Type", name_obj("Annot")), ("Subtype", name_obj("Link")), ("Rect", Object::Array(r.iter().map(|v| Object::Integer(*v)).collect())), ("A", Object::Dictionary(a))]))
            };
            let whole = link(doc, [128, 695, 200, 712], "http://example.org");
            let part = link(doc, [70, 695, 90, 712], "http://example.org/the");
            if let Ok(p) = doc.get_dictionary_mut(pages[0]) {
                p.set("Annots", Object::Array(vec![Object::Reference(whole), Object::Reference(part)]));
            }
        },
    );
    let items: Vec<usize> = (0..d.content[0].items.len()).filter(|i| d.content[0].items[*i].kind == crate::content::Kind::Text).collect();
    let (p, _) = d.tag_items(0, &items, "P", false, None, crate::model::InsertPos::Inside).unwrap();
    let p = p.unwrap();
    let msg = d.one_step(crate::tools::tag_links);
    assert_eq!(msg, "2 links put in Link tags, 1 piece of their text with them.");
    let d = reload(&mut d);
    let p = d.tree.order.iter().copied().find(|i| d.tree.nodes[i].s == "P").unwrap_or(p);
    let kids: Vec<String> = d.tree.nodes[&p].kids.iter().map(|k| match k {
        crate::model::Kid::Elem(e) => format!("{}:{}", d.tree.nodes[e].s, d.full_text(*e)),
        crate::model::Kid::Mcr { .. } => "text".into(),
        _ => "other".into(),
    }).collect();
    assert_eq!(kids, vec!["text", "Link:", "Link:example.org"], "the first link after the text it is in, the second holding its text");
    let issues = checks::run(&d, Default::default()).issues;
    assert!(!issues.iter().any(|i| i.msg.contains("Link") && i.msg.contains("annotation")), "{:?}", issues.iter().map(|i| &i.msg).collect::<Vec<_>>());
    // descriptions from the text under each link
    let contents: Vec<String> = d.doc.get_dictionary(d.pages[0]).unwrap().get(b"Annots").map(|a| as_list(&d.doc, a)).unwrap().iter()
        .filter_map(|a| if let Object::Reference(r) = a { d.doc.get_dictionary(*r).ok().and_then(|ad| get_text(&d.doc, ad, b"Contents")) } else { None }).collect();
    assert_eq!(contents[0], "example.org");
    assert!(!contents[1].trim().is_empty(), "{contents:?}");
}


#[test]
fn a_links_description_joins_pieces_that_go_straight_on() {
    // "Section 1" and its "3" shown by a second operator (in a form, in another font): one word
    let mut d = build(
        vec![("BT /F1 12 Tf 50 700 Td (See) Tj ET BT /F1 12 Tf 80 700 Td (Section 1) Tj (3) Tj ET BT /F1 12 Tf 150 700 Td (of the book) Tj ET", Box::new(font_res))],
        |doc, _, pages| {
            let a = dict(vec![("Type", name_obj("Action")), ("S", name_obj("URI")), ("URI", Object::string_literal("http://example.org/13"))]);
            let link = doc.add_object(dict(vec![("Type", name_obj("Annot")), ("Subtype", name_obj("Link")), ("Rect", Object::Array([78, 695, 140, 712].iter().map(|v| Object::Integer(*v)).collect())), ("A", Object::Dictionary(a))]));
            if let Ok(p) = doc.get_dictionary_mut(pages[0]) {
                p.set("Annots", Object::Array(vec![Object::Reference(link)]));
            }
        },
    );
    let items: Vec<usize> = (0..d.content[0].items.len()).filter(|i| d.content[0].items[*i].kind == crate::content::Kind::Text).collect();
    assert!(items.len() >= 4, "the two operators are two pieces: {}", items.len());
    d.tag_items(0, &items, "P", false, None, crate::model::InsertPos::Inside).unwrap();
    d.one_step(crate::tools::tag_links);
    let contents: Vec<String> = d.doc.get_dictionary(d.pages[0]).unwrap().get(b"Annots").map(|a| as_list(&d.doc, a)).unwrap().iter()
        .filter_map(|a| if let Object::Reference(r) = a { d.doc.get_dictionary(*r).ok().and_then(|ad| get_text(&d.doc, ad, b"Contents")) } else { None }).collect();
    assert_eq!(contents, ["Section 13"]);
}

#[test]
fn links_after_the_same_text_keep_their_order() {
    // "[22, 21]" in one piece of text, its two links listed backwards on the page
    let mut d = build(
        vec![("BT /F1 12 Tf 50 700 Td (networks [22, 21] have led) Tj ET", Box::new(font_res))],
        |doc, _, pages| {
            let link = |doc: &mut Document, x0: i64, x1: i64, n: &str| {
                let a = dict(vec![("Type", name_obj("Action")), ("S", name_obj("URI")), ("URI", Object::string_literal(format!("http://example.org/{n}")))]);
                doc.add_object(dict(vec![("Type", name_obj("Annot")), ("Subtype", name_obj("Link")), ("Rect", Object::Array(vec![x0.into(), 695.into(), x1.into(), 712.into()])), ("A", Object::Dictionary(a))]))
            };
            let first = link(doc, 105, 122, "22");
            let second = link(doc, 126, 143, "21");
            if let Ok(p) = doc.get_dictionary_mut(pages[0]) {
                p.set("Annots", Object::Array(vec![Object::Reference(second), Object::Reference(first)]));
            }
        },
    );
    let items: Vec<usize> = (0..d.content[0].items.len()).collect();
    d.tag_items(0, &items, "P", false, None, crate::model::InsertPos::Inside).unwrap();
    d.one_step(crate::tools::tag_links);
    let d = reload(&mut d);
    let p = d.tree.order.iter().copied().find(|i| d.tree.nodes[i].s == "P").unwrap();
    let uris: Vec<String> = d.tree.nodes[&p].kids.iter().filter_map(|k| match k {
        crate::model::Kid::Elem(e) => d.tree.nodes[e].kids.iter().find_map(|k| match k {
            crate::model::Kid::Objr { obj: Some(a), .. } => d.doc.get_dictionary(*a).ok().and_then(|ad| get_dict(&d.doc, ad, b"A")).and_then(|a| get_text(&d.doc, a, b"URI")),
            _ => None,
        }),
        _ => None,
    }).collect();
    assert_eq!(uris, vec!["http://example.org/22", "http://example.org/21"]);
}
