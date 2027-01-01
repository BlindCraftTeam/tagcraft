//! Exercises the editing operations and repair tools on the built-in sample document.

use crate::checks::{self, CheckSet};
use crate::model::{InsertPos, PdfDoc};
use crate::tools;

pub(crate) fn sample() -> PdfDoc {
    PdfDoc::load(crate::sample::sample_pdf(), None).expect("sample loads")
}

fn reload(d: &mut PdfDoc) -> PdfDoc {
    let bytes = d.to_bytes().expect("saves");
    PdfDoc::load(bytes, None).expect("reloads")
}

fn has(d: &PdfDoc, check: &str) -> bool {
    checks::run(d, checks::Options::default()).issues.iter().any(|i| i.set == CheckSet::PdfUa && i.check == check)
}

#[test]
fn sample_has_tree_and_content() {
    let d = sample();
    assert_eq!(d.pages.len(), 2);
    assert!(d.tree.nodes.len() > 20);
    let h1 = d.tree.order.iter().find(|i| d.tree.nodes[i].s == "H1").unwrap();
    assert_eq!(d.full_text(*h1), "Spring at the Garden");
    assert!(!d.element_boxes(*h1).is_empty());
    // the parent tree written by the sample builder is consistent
    assert!(!has(&d, "Structural parent tree"), "{:?}", checks::run(&d, Default::default()).issues.iter().filter(|i| i.check == "Structural parent tree").map(|i| i.msg.clone()).collect::<Vec<_>>());
}

/// The saved cross-reference stream lists every object number from 0 up, unused ones as free, each
/// naming the next, and the file reads back the same.
#[test]
fn saved_xref_starts_at_object_0() {
    let mut d = sample();
    d.doc.reference_table.cross_reference_type = lopdf::xref::XrefType::CrossReferenceStream;
    let (unused, last) = (d.doc.max_id + 3, d.doc.max_id + 5);
    d.doc.objects.insert((last, 0), lopdf::Object::Integer(7));
    d.doc.max_id = last;
    let bytes = d.to_bytes().expect("saves");

    let at = |needle: &[u8]| bytes.windows(needle.len()).rposition(|w| w == needle).unwrap();
    let size = last as usize + 2; // the cross-reference stream itself comes last
    let index = format!("/Index[0 {size}]");
    assert!(bytes.windows(index.len()).any(|w| w == index.as_bytes()));
    let start = bytes[at(b"/Type/XRef")..].windows(7).position(|w| w == b"stream\n").unwrap() + at(b"/Type/XRef") + 7;
    let entry = |n: u32| &bytes[start + n as usize * 7..][..7];
    let free = |n: u32| (entry(n)[0], u32::from_be_bytes(entry(n)[1..5].try_into().unwrap()));
    assert_eq!(&entry(0)[5..], [255, 255]);
    assert_eq!(free(unused), (0, unused + 1));
    assert_eq!(free(unused + 1), (0, 0));
    assert_eq!(entry(last)[0], 1);
    let mut n = 0;
    loop {
        assert_eq!(free(n).0, 0, "object {n} is in the free list");
        n = free(n).1;
        if n == 0 {
            break;
        }
    }

    let back = PdfDoc::load(bytes, None).expect("reloads");
    assert_eq!(back.doc.get_object((last, 0)).unwrap().as_i64().unwrap(), 7);
    assert_eq!(back.pages.len(), d.pages.len());
    assert_eq!(back.tree.nodes.len(), d.tree.nodes.len());
}

/// Adobe's usage rights signature no longer fits a changed file and stops Reader from filling in
/// the form, so it goes; a certifying signature stays.
#[test]
fn saving_drops_usage_rights_and_keeps_certification() {
    use lopdf::{dictionary, Object};
    let mut d = sample();
    let rights = d.doc.add_object(dictionary! { "Type" => "Sig" });
    let certified = d.doc.add_object(dictionary! { "Type" => "Sig" });
    d.set_catalog_entry("Perms", Some(dictionary! { "UR3" => rights, "DocMDP" => certified }.into()));
    let back = reload(&mut d);
    let perms = back.catalog().get(b"Perms").and_then(Object::as_dict).cloned().unwrap();
    assert!(!perms.has(b"UR3"));
    assert_eq!(perms.get(b"DocMDP").unwrap().as_reference().unwrap(), certified);
    assert!(back.doc.get_object(rights).is_err() && back.doc.get_object(certified).is_ok());

    let rights = d.doc.add_object(dictionary! { "Type" => "Sig" });
    let perms = d.doc.add_object(dictionary! { "UR3" => rights });
    d.set_catalog_entry("Perms", Some(perms.into()));
    let back = reload(&mut d);
    assert!(!back.catalog().has(b"Perms"));
    assert!(back.doc.get_object(perms).is_err() && back.doc.get_object(rights).is_err());
}

#[test]
fn edit_tree_and_save() {
    let mut d = sample();
    let fig = *d.tree.order.iter().find(|i| d.tree.nodes[i].s == "Figure").unwrap();
    d.set_text(fig, "Alt", Some("A green hill"));
    let p = *d.tree.order.iter().find(|i| d.tree.nodes[i].s == "P").unwrap();
    let new = d.insert(Some(p), InsertPos::After, "Sect");
    d.reparent(p, new, usize::MAX);
    d.touched();
    d.move_sibling(new, -1);
    let lbls: Vec<_> = d.tree.order.iter().copied().filter(|i| d.tree.nodes[i].s == "Lbl").collect();
    let enc = d.enclose(&lbls, "Div", false).unwrap();
    assert_eq!(d.tree.nodes[&enc].elem_kids().count(), 2);
    d.delete(enc, true);
    d.set_attr(fig, "Layout", "BBox", Some(lopdf::Object::Array(vec![56.into(), 520.into(), 296.into(), 670.into()])));
    let mut r = reload(&mut d);
    let fig2 = *r.tree.order.iter().find(|i| r.tree.nodes[i].s == "Figure").unwrap();
    assert_eq!(r.tree.nodes[&fig2].alt.as_deref(), Some("A green hill"));
    assert!(r.bbox_attr(fig2).is_some());
    assert!(!has(&r, "Alternative text for figures"));
    assert!(!has(&r, "Structural parent tree"));
    assert!(!has(&r, "Parent keys"));
    assert!(r.undo.is_empty());
    // undo works on the edited doc
    assert!(d.undo());
    let _ = reload(&mut r);
}

#[test]
fn every_tool_runs() {
    let mut d = sample();
    let msgs = vec![
        tools::apply_standard_tags(&mut d),
        tools::rename_tags(&mut d, &[("Span".into(), "Link".into())]),
        tools::repair_parent_keys(&mut d),
        tools::remove_broken_mcrs(&mut d),
        tools::remove_corrupt_elements(&mut d),
        tools::rebuild_parent_tree(&mut d),
        tools::flag_as_tagged(&mut d),
        tools::remove_suspect_flag(&mut d),
        tools::set_tab_order(&mut d),
        tools::set_link_contents(&mut d),
        tools::add_note_ids(&mut d),
        tools::fix_placement(&mut d),
        tools::create_bookmarks(&mut d, &[tools::BookmarkLevel::default(); 6]),
        tools::create_destinations(&mut d, tools::DestKinds { headings: true, pages: true, tables: true, ..Default::default() }),
        tools::artifact_untagged_content(&mut d),
        tools::remove_property(&mut d, "Lang", tools::RemoveIn { structure: true, tagged_content: true, untagged_content: true }),
    ];
    for m in &msgs {
        println!("{m}");
    }
    d.add_pdfua_identifier();
    d.set_title("Spring newsletter");
    d.set_catalog_entry("Lang", Some(crate::util::text_obj("en-GB")));
    d.set_viewer_pref("DisplayDocTitle", Some(lopdf::Object::Boolean(true)));
    let r = reload(&mut d);
    assert_eq!(r.title().as_deref(), Some("Spring newsletter"));
    assert_eq!(r.pdfua_part(), Some(1));
    assert!(!r.tree.nodes.values().any(|n| n.s == "Heading4"), "standard tags applied");
    assert!(!has(&r, "Content tagged or artifacted"), "untagged content artifacted");
    assert!(!has(&r, "Tab order"));
    assert!(!has(&r, "Title in metadata"));
    assert!(!has(&r, "DisplayDocTitle"));
    assert!(!has(&r, "PDF/UA identifier"));
    assert!(!has(&r, "Natural language of text"));
    assert!(tools::named_dests(&r).len() >= 4);
    let outlines = crate::util::get_dict(&r.doc, &r.catalog(), b"Outlines").cloned();
    assert!(outlines.map(|o| o.has(b"First")).unwrap_or(false));
    // removing artifacts brings the untagged content back
    let mut r = r;
    tools::remove_artifacts(&mut r);
    let r2 = reload(&mut r);
    assert!(has(&r2, "Content tagged or artifacted"));
}

#[test]
fn delete_empty_and_containers() {
    let mut d = sample();
    let root_doc = d.tree.roots[0];
    let e = d.insert(Some(root_doc), InsertPos::Inside, "Div");
    let _ = e;
    let types = ["Div".to_string()].into_iter().collect();
    let m = tools::delete_empty_tags(&mut d, &types, false, true, true);
    assert!(m.starts_with('1'), "{m}");
    tools::remove_logical_structure(&mut d);
    assert!(d.tree.root.is_none());
    let r = reload(&mut d);
    assert!(r.tree.root.is_none());
}

#[test]
fn xmp_helpers() {
    let x = crate::model::new_xmp();
    let x = crate::model::xmp_set_title(&x, "A & B");
    assert_eq!(crate::model::xmp_title(&x).as_deref(), Some("A & B"));
    let x = crate::model::xmp_set_title(&x, "C");
    assert_eq!(crate::model::xmp_title(&x).as_deref(), Some("C"));
    assert!(crate::util::lang_syntax_ok("en-US"));
    assert!(!crate::util::lang_syntax_ok("en_US"));
}

#[test]
fn tag_selection_tool() {
    let mut d = sample();
    // untagged sentence on page 1 near y=400
    let (id, n) = d.tag_region(0, [50.0, 390.0, 420.0, 420.0], "P", false, None, InsertPos::Inside).unwrap();
    assert_eq!(n, 1);
    let id = id.unwrap();
    assert!(d.full_text(id).contains("Volunteers meet"));
    // retag already tagged content (the H2 on page 1) into a new H1
    let (h, _) = d.tag_region(0, [50.0, 475.0, 300.0, 500.0], "H1", false, Some(id), InsertPos::After).unwrap();
    assert!(d.full_text(h.unwrap()).contains("Planting plan"));
    // artifact the table background on page 2
    let (none, n2) = d.tag_region(1, [50.0, 685.0, 460.0, 720.0], "", true, None, InsertPos::Inside).unwrap();
    assert!(none.is_none() && n2 >= 1);
    let r = reload(&mut d);
    let issues = checks::run(&r, Default::default()).issues;
    assert!(!issues.iter().any(|i| i.check == "Content tagged or artifacted"), "{:?}", issues.iter().filter(|i| i.check == "Content tagged or artifacted").map(|i| i.msg.clone()).collect::<Vec<_>>());
    assert!(!issues.iter().any(|i| i.check == "Structural parent tree"));
    assert!(d.tag_region(0, [0.0, 0.0, 5.0, 5.0], "P", false, None, InsertPos::Inside).is_err());
}

#[test]
fn recovered_rules() {
    use crate::checks::looks_generated;
    assert!(looks_generated("C:\\images\\a.png"));
    assert!(looks_generated("  photo.jpeg "));
    assert!(looks_generated("file:///home/x"));
    assert!(looks_generated("SERVER\\\\share"));
    assert!(!looks_generated("A green hill"));
    assert!(!looks_generated("Version 1.2 notes"));
    let mut d = sample();
    let lang = |d: &PdfDoc| checks::run(d, Default::default()).issues.iter().filter(|i| i.check == "Document language" && i.set == CheckSet::PdfUa).map(|i| i.msg.clone()).collect::<Vec<_>>();
    d.set_catalog_entry("Lang", Some(crate::util::text_obj("en-US")));
    assert!(lang(&d).is_empty());
    d.set_catalog_entry("Lang", Some(crate::util::text_obj("zz-ZZ")));
    assert!(lang(&d)[0].contains("unknown"));
    d.set_catalog_entry("Lang", Some(crate::util::text_obj("x-klingon")));
    assert!(lang(&d)[0].contains("Private"));
    d.set_catalog_entry("Lang", Some(crate::util::text_obj("en_US")));
    assert!(lang(&d)[0].contains("syntax"));
}

#[test]
fn nesting_rules() {
    let mut d = sample();
    let l = *d.tree.order.iter().find(|i| d.tree.nodes[i].s == "L").unwrap();
    let li = d.tree.nodes[&l].elem_kids().next().unwrap();
    let p_in_l = d.insert(Some(l), InsertPos::Inside, "P");
    let p_in_li = d.insert(Some(li), InsertPos::Inside, "P");
    let link = *d.tree.order.iter().find(|i| d.tree.nodes[i].s == "Link").unwrap();
    let span_in_link = d.insert(Some(link), InsertPos::Inside, "Span");
    let p_in_link = d.insert(Some(link), InsertPos::Inside, "P");
    let doc_root = d.tree.roots[0];
    let sect = d.insert(Some(doc_root), InsertPos::Inside, "Sect");
    let fig_in_sect = d.insert(Some(sect), InsertPos::Inside, "Figure");
    let r = checks::run(&d, Default::default());
    let at = |r: &checks::Report, id| r.issues.iter().filter(|i| i.set == CheckSet::PdfUa && i.elem == Some(id) && i.check == "Nesting of structure elements").map(|i| i.sev).collect::<Vec<_>>();
    assert_eq!(at(&r, p_in_l), vec![checks::Sev::Fail]);
    assert!(at(&r, p_in_li).is_empty());
    // inline inside inline: fine unless it is marked Placement=Block
    assert!(at(&r, span_in_link).is_empty());
    // block inside inline: warning unless Placement=Block
    assert_eq!(at(&r, p_in_link), vec![checks::Sev::Warn]);
    // inline-type (Figure) directly in a grouping element: warning unless Placement=Block
    assert_eq!(at(&r, fig_in_sect), vec![checks::Sev::Warn]);
    d.set_attr(span_in_link, "Layout", "Placement", Some(crate::util::name_obj("Block")));
    d.set_attr(p_in_link, "Layout", "Placement", Some(crate::util::name_obj("Block")));
    // Fix Placement gives the Figure in the Sect Placement=Block
    let msg = tools::fix_placement(&mut d);
    assert!(msg.contains("on 2 elements"), "{msg}");
    let r = checks::run(&d, Default::default());
    assert_eq!(at(&r, span_in_link), vec![checks::Sev::Warn]);
    // a block element in an inline parent is reported even with Placement Block
    assert_eq!(at(&r, p_in_link), vec![checks::Sev::Warn]);
    assert!(at(&r, fig_in_sect).is_empty());
}

#[test]
fn content_tools_follow_original() {
    let mut d = sample();
    // one artifact container per run of untagged objects: page 1 has one untagged sentence,
    // page 2 one untagged rectangle
    let msg = tools::artifact_untagged_content(&mut d);
    assert!(msg.starts_with("2 "), "{msg}");
    let r = reload(&mut d);
    assert!(!checks::run(&r, Default::default()).issues.iter().any(|i| i.check == "Content tagged or artifacted" && i.msg.contains("not tagged")));
    // Remove All Containers unwraps every marked-content group: the content stays, untagged
    let mut r = r;
    let items_before: usize = r.content.iter().map(|p| p.items.len()).sum();
    tools::remove_all_containers(&mut r);
    let items_after: usize = r.content.iter().map(|p| p.items.len()).sum();
    assert_eq!(items_before, items_after);
    assert!(r.content.iter().all(|p| p.declared.is_empty() && p.items.iter().all(|i| !i.in_artifact)));
}

#[test]
fn contrast_check() {
    let d = sample();
    let low = crate::contrast::low_contrast(&d);
    // the grey untagged-sentence line on page 1 (0.7 grey on white, ratio about 2.2:1) fails;
    // black body text passes
    assert_eq!(low.iter().find(|(p, _)| *p == 0).map(|(_, n)| *n), Some(1), "{low:?}");
    assert!(low.iter().all(|(p, _)| *p != 1));
}

#[test]
fn words_of_drawn_letters_are_measured_against_what_is_round_them() {
    use crate::measure::{build, el, mc};
    // see-through words over the bars that draw their letters, on white
    let low = |grey: f64| {
        let bars: String = (0..20).map(|i| format!("{} 700 6 20 re f ", 50 + i * 12)).collect();
        let c = format!("/Artifact BMC {grey} g {bars} EMC /P <</MCID 0>> BDC q /Clear gs BT /F1 30 Tf {grey} g 50 700 Td (Drawn letters) Tj ET Q EMC");
        let mut d = build(&[&c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
        let page = d.pages[0];
        let clear = lopdf::dictionary! { "Clear" => lopdf::dictionary! { "ca" => 0 } };
        let resources = d.doc.get_dictionary(page).and_then(|p| p.get(b"Resources")).cloned().expect("resources");
        let mut own = match resources {
            lopdf::Object::Reference(id) => d.doc.get_dictionary(id).expect("resources").clone(),
            o => o.as_dict().expect("resources").clone(),
        };
        own.set("ExtGState", clear);
        d.doc.get_dictionary_mut(page).expect("the page").set("Resources", own);
        crate::contrast::low_contrast(&reload(&mut d)).len()
    };
    assert_eq!((low(0.0), low(0.8)), (0, 1));
}

#[test]
fn numbered_artifacts_are_not_untagged_content() {
    // Some producers (the IRS forms, for one) give artifacts an MCID too. An artifact is never
    // structure content, so it isn't missing from the tree; a real MCID with no tag still is.
    use crate::measure::{build, el, mc};
    let orphans = |c: &str| {
        let d = build(&[c], Some(vec![el("Document", vec![mc("P", 0, 0)])]), Some("en-US"));
        checks::run(&d, Default::default()).issues.iter().filter(|i| i.set == CheckSet::PdfUa && i.msg.starts_with("Marked content not referenced")).count()
    };
    let tagged = "/P <</MCID 0>> BDC BT /F1 12 Tf 50 700 Td (Text) Tj ET EMC";
    assert_eq!(orphans(&format!("{tagged} /Artifact <</MCID 1>> BDC 50 650 m 200 650 l S EMC")), 0);
    assert_eq!(orphans(&format!("{tagged} /Span <</MCID 1>> BDC BT /F1 12 Tf 50 680 Td (Lost) Tj ET EMC")), 1);
}

#[test]
fn tag_selection_on_untagged_document_keeps_tags_side_by_side() {
    // two boxes tagged "at the end of the document" in a PDF with no tags: two paragraphs in a
    // Document, not the second inside the first
    use crate::measure::build;
    let c = "BT /F1 12 Tf 50 700 Td (One) Tj ET BT /F1 12 Tf 50 650 Td (Two) Tj ET";
    let mut d = build(&[c], None, Some("en-US"));
    d.tag_region(0, [40.0, 690.0, 200.0, 715.0], "P", false, None, InsertPos::Inside).unwrap();
    d.tag_region(0, [40.0, 640.0, 200.0, 665.0], "P", false, None, InsertPos::Inside).unwrap();
    let d = reload(&mut d);
    let roles: Vec<(String, usize)> = d.tree.order.iter().map(|i| (d.tree.nodes[i].s.clone(), d.tree.nodes[i].depth)).collect();
    let ps: Vec<usize> = roles.iter().filter(|(s, _)| s == "P").map(|(_, dp)| *dp).collect();
    assert_eq!(ps.len(), 2, "{roles:?}");
    assert_eq!(ps[0], ps[1], "the paragraphs are siblings: {roles:?}");
}

#[test]
fn tag_lines_as_a_list() {
    use crate::measure::build;
    // two bulleted lines (the bullets are pieces of their own) and one without a bullet
    let c = "BT /F1 12 Tf 50 700 Td (\\225) Tj ET BT /F1 12 Tf 62 700 Td (Apples) Tj ET \
             BT /F1 12 Tf 50 680 Td (\\225) Tj ET BT /F1 12 Tf 62 680 Td (Pears) Tj ET \
             BT /F1 12 Tf 50 660 Td (Plums) Tj ET";
    let mut d = build(&[c], None, Some("en-US"));
    let items = &d.content[0].items;
    assert_eq!(items[0].text, "\u{2022}", "the bullet reads as a bullet");
    let lines = vec![(0, vec![0, 1]), (0, vec![2, 3]), (0, vec![4])];
    d.tag_list(&lines, None, InsertPos::Inside).unwrap();
    let d = reload(&mut d);
    let shape: Vec<String> = d.tree.order.iter().map(|i| format!("{}{}", "  ".repeat(d.tree.nodes[i].depth), d.tree.nodes[i].s)).collect();
    assert_eq!(shape.join("\n"), "Document\n  L\n    LI\n      Lbl\n      LBody\n    LI\n      Lbl\n      LBody\n    LI\n      LBody");
    let list = d.tree.order.iter().find(|i| d.tree.nodes[i].s == "L").unwrap();
    assert_eq!(d.attr(*list, "List", b"ListNumbering").and_then(|o| crate::util::name_of(&o)).as_deref(), Some("Disc"));
    assert!(crate::model::is_list_label("1.") && crate::model::is_list_label("(iv)") && crate::model::is_list_label("b)"));
    assert!(!crate::model::is_list_label("Apples") && !crate::model::is_list_label("2026."));
}

#[test]
fn one_tag_across_two_pages() {
    use crate::measure::build;
    let mut d = build(&["BT /F1 12 Tf 50 60 Td (The paragraph starts here) Tj ET", "BT /F1 12 Tf 50 740 Td (and ends on the next page.) Tj ET"], None, Some("en-US"));
    d.tag_parts(&[(0, vec![0]), (1, vec![0])], "P", false, None, InsertPos::Inside).unwrap();
    let d = reload(&mut d);
    let ps: Vec<_> = d.tree.order.iter().filter(|i| d.tree.nodes[i].s == "P").copied().collect();
    assert_eq!(ps.len(), 1);
    assert_eq!(d.full_text(ps[0]), "The paragraph starts here and ends on the next page.");
    assert_eq!(d.element_boxes(ps[0]).len(), 2, "on both pages");
    let r = checks::run(&d, Default::default());
    let bad: Vec<_> = r.issues.iter().filter(|i| i.set == CheckSet::PdfUa && (i.check == "Structural parent tree" || i.check == "Content tagged or artifacted")).map(|i| i.msg.clone()).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn tag_part_of_an_artifact() {
    // a header artifact holding two texts: tagging one takes it out; the other stays an artifact
    use crate::measure::build;
    let c = "/Artifact BMC BT /F1 12 Tf 50 750 Td (Annual Report) Tj ET BT /F1 9 Tf 400 750 Td (Page 1) Tj ET EMC BT /F1 12 Tf 50 700 Td (Body) Tj ET";
    let mut d = build(&[c], None, Some("en-US"));
    let title = d.content[0].items.iter().position(|i| i.text == "Annual Report").unwrap();
    d.tag_items(0, &[title], "H1", false, None, InsertPos::Inside).unwrap();
    let d = reload(&mut d);
    let it = |t: &str| d.content[0].items.iter().find(|i| i.text == t).unwrap().clone();
    assert!(it("Annual Report").mcid.is_some() && !it("Annual Report").in_artifact, "the title is tagged");
    assert!(it("Page 1").in_artifact, "the page number stays an artifact");
    assert!(it("Body").mcid.is_none() && !it("Body").in_artifact, "the rest is untouched");
    let r = checks::run(&d, Default::default());
    assert!(!r.issues.iter().any(|i| i.check == "Artifacts and tagged content"), "no artifact inside tagged content or the other way round");
}


/// A one-page untagged form: "First name:" and "Date of birth:" with a text field each on
/// their right, and a check box with "Send me news" on its right.
pub(crate) fn made_form() -> PdfDoc {
    let c = "BT /F1 12 Tf 50 700 Td (First name:) Tj ET BT /F1 12 Tf 50 660 Td (Date of birth:) Tj ET BT /F1 12 Tf 80 620 Td (Send me news) Tj ET";
    form_of(c, &[("first", "Tx", [140.0, 695.0, 340.0, 715.0]), ("dob", "Tx", [140.0, 655.0, 340.0, 675.0]), ("news", "Btn", [50.0, 617.0, 64.0, 631.0])])
}

/// A one-page form: the page's content and its fields (name, "Tx" or "Btn", box), with no tags.
pub(crate) fn form_of(c: &str, fields: &[(&str, &str, [f64; 4])]) -> PdfDoc {
    use crate::measure::build;
    use lopdf::{dictionary, Object};
    let mut d = build(&[c], None, Some("en-US"));
    let page = d.pages[0];
    let mut widgets = vec![];
    for (name, ft, rect) in fields.iter().copied() {
        let mut w = dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => ft, "T" => Object::string_literal(name),
            "Rect" => rect.iter().map(|v| Object::Real(*v as f32)).collect::<Vec<_>>(), "P" => page, "F" => 4,
        };
        if ft == "Btn" {
            let on = d.doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), vec![]));
            w.set("AP", dictionary! { "N" => dictionary! { "Yes" => on, "Off" => on } });
            w.set("AS", "Off");
        }
        widgets.push(Object::Reference(d.doc.add_object(w)));
    }
    if let Ok(pd) = d.doc.get_dictionary_mut(page) {
        pd.set("Annots", widgets.clone());
    }
    let af = d.doc.add_object(dictionary! { "Fields" => widgets });
    let cat = d.doc.trailer.get(b"Root").and_then(|r| r.as_reference()).unwrap();
    d.doc.get_dictionary_mut(cat).unwrap().set("AcroForm", af);
    reload(&mut d)
}

#[test]
fn form_fields_named_from_labels_and_tagged() {
    let mut d = made_form();
    let o = crate::contentlist::owners(&d);
    let es = crate::contentlist::all_entries(&d, &o, false);
    let fields: Vec<_> = es[0].iter().filter(|e| e.what == crate::contentlist::What::Field).collect();
    assert_eq!(fields.len(), 3);
    let labels: Vec<Option<String>> = fields.iter().map(|e| e.label.clone()).collect();
    assert_eq!(labels, vec![Some("First name".into()), Some("Date of birth".into()), Some("Send me news".into())]);
    // each field comes right after its label
    let texts: Vec<String> = es[0].iter().map(|e| if e.what == crate::contentlist::What::Field { "[field]".into() } else { e.text.clone() }).collect();
    assert_eq!(texts, vec!["First name:", "[field]", "Date of birth:", "[field]", "Send me news", "[field]"]);
    let before = checks::run(&d, Default::default());
    assert!(before.issues.iter().any(|i| i.check == "Form fields"));
    for e in &fields {
        let f = e.field.as_ref().unwrap();
        crate::forms::name_field(&mut d, f.field, e.label.as_deref().unwrap(), Some(f.kind == crate::forms::FieldKind::Text));
        crate::forms::tag_field(&mut d, f.annot, 0, None, InsertPos::Inside);
    }
    let d = reload(&mut d);
    let after = checks::run(&d, Default::default());
    let bad: Vec<_> = after.issues.iter().filter(|i| i.set == CheckSet::PdfUa && (i.check == "Form fields" || i.check == "Widget annotations in Form elements" || i.check == "Tab order" || i.check == "Structural parent tree")).map(|i| i.msg.clone()).collect();
    assert!(bad.is_empty(), "{bad:?}");
    let f = crate::forms::fields(&d).remove(0);
    assert_eq!(f[0].tu.as_deref(), Some("First name"));
    assert!(f[0].required && !f[2].required);
    assert!(f.iter().all(|x| x.owner.is_some()), "every widget is in a Form tag");
}


#[test]
fn radio_group_named_by_its_question() {
    use crate::measure::build;
    use lopdf::{dictionary, Object};
    // "Do you agree?" then two buttons, each with its answer on its right
    let c = "BT /F1 12 Tf 50 700 Td (Do you agree?) Tj ET BT /F1 12 Tf 180 700 Td (Yes) Tj ET BT /F1 12 Tf 250 700 Td (No) Tj ET";
    let mut d = build(&[c], None, Some("en-US"));
    let page = d.pages[0];
    let group = d.doc.add_object(dictionary! { "FT" => "Btn", "Ff" => 1i64 << 15, "T" => Object::string_literal("agree") });
    let mut kids = vec![];
    for (choice, x) in [("Choice1", 165.0), ("Choice2", 235.0)] {
        let on = d.doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), vec![]));
        let w = dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "Parent" => group, "P" => page,
            "Rect" => vec![Object::Real(x), Object::Real(697.0), Object::Real(x + 12.0), Object::Real(709.0)],
            "AP" => dictionary! { "N" => dictionary! { choice => on, "Off" => on } }, "AS" => "Off",
        };
        kids.push(Object::Reference(d.doc.add_object(w)));
    }
    d.doc.get_dictionary_mut(group).unwrap().set("Kids", kids.clone());
    d.doc.get_dictionary_mut(page).unwrap().set("Annots", kids);
    let af = d.doc.add_object(dictionary! { "Fields" => vec![Object::Reference(group)] });
    let cat = d.doc.trailer.get(b"Root").and_then(|r| r.as_reference()).unwrap();
    d.doc.get_dictionary_mut(cat).unwrap().set("AcroForm", af);
    let mut d = reload(&mut d);
    let o = crate::contentlist::owners(&d);
    let es = crate::contentlist::all_entries(&d, &o, false);
    let radios: Vec<_> = es[0].iter().filter(|e| e.what == crate::contentlist::What::Field).collect();
    assert_eq!(radios.len(), 2);
    let f = radios[0].field.as_ref().unwrap();
    assert_eq!(f.kind, crate::forms::FieldKind::Radio);
    assert_eq!(f.question.as_deref(), Some("Do you agree?"));
    assert_eq!(crate::forms::offer(f, radios[0].label.as_deref()).as_deref(), Some("Do you agree?"));
    assert_eq!(radios.iter().map(|e| e.label.clone().unwrap()).collect::<Vec<_>>(), vec!["Yes", "No"]);
    assert!(crate::forms::choice_is_blank("Choice1") && crate::forms::choice_is_blank("0") && !crate::forms::choice_is_blank("Yes"));
    for e in &radios {
        let g = e.field.as_ref().unwrap();
        crate::forms::rename_choice(&mut d, g.annot, g.field, g.choice.as_deref().unwrap(), e.label.as_deref().unwrap());
    }
    let d = reload(&mut d);
    let after: Vec<Option<String>> = crate::forms::fields(&d).remove(0).into_iter().map(|g| g.choice).collect();
    assert_eq!(after, vec![Some("Yes".into()), Some("No".into())]);
}

#[test]
fn a_radio_groups_question_is_not_the_number_before_it() {
    // "1." in a piece of its own (a list label, once the text is tagged), the question after
    // it, and the buttons under the question: the question is the words, not "1"
    let lines = vec![
        ([40.0, 700.0, 50.0, 712.0], "1.".to_string()),
        ([56.0, 700.0, 300.0, 712.0], "Is the veteran currently working?".to_string()),
        ([78.0, 680.0, 96.0, 692.0], "Yes".to_string()),
        ([138.0, 680.0, 150.0, 692.0], "No".to_string()),
    ];
    let boxes = [[62.0, 680.0, 74.0, 692.0], [122.0, 680.0, 134.0, 692.0]];
    let answers = vec!["Yes".to_string(), "No".to_string()];
    assert_eq!(crate::forms::question_for(&boxes, &answers, &lines).as_deref(), Some("Is the veteran currently working?"));
    // and a number on the left of the buttons, level with them, is no question either
    let mut level = lines.clone();
    level[0].0 = [40.0, 680.0, 50.0, 692.0];
    assert_eq!(crate::forms::question_for(&boxes, &answers, &level).as_deref(), Some("Is the veteran currently working?"));
}

/// A page that only looks like a form: underscores after "Name:", a drawn line after
/// "Address:", a drawn box before "Send me news", and a table of boxes under "Yes" and "No"
/// with a row label on the left of each row.
pub(crate) fn paper_form() -> PdfDoc {
    use crate::measure::build;
    let c = "BT /F1 12 Tf 50 740 Td (Name: ____________________) Tj ET \
             BT /F1 12 Tf 50 700 Td (Address:) Tj ET 110 698 m 400 698 l S \
             50 657 10 10 re S BT /F1 12 Tf 66 658 Td (Send me news) Tj ET \
             BT /F1 12 Tf 200 610 Td (Yes) Tj ET BT /F1 12 Tf 260 610 Td (No) Tj ET \
             BT /F1 12 Tf 50 585 Td (Owns a car) Tj ET 203 584 10 10 re S 263 584 10 10 re S \
             BT /F1 12 Tf 50 560 Td (Owns a bike) Tj ET 203 559 10 10 re S 263 559 10 10 re S";
    build(&[c], None, Some("en-US"))
}

#[test]
fn blanks_on_a_paper_form() {
    let d = paper_form();
    let o = crate::contentlist::owners(&d);
    let es = crate::contentlist::all_entries(&d, &o, false);
    let blanks: Vec<(crate::forms::BlankKind, &'static str, Option<String>)> = es[0].iter().filter_map(|e| e.blank.as_ref().map(|b| (b.kind, b.how, e.label.clone()))).collect();
    use crate::forms::BlankKind::{Box, Line};
    assert_eq!(blanks, vec![
        (Line, "underscores", Some("Name".into())),
        (Line, "a drawn line", Some("Address".into())),
        (Box, "a drawn box", Some("Send me news".into())),
        (Box, "a drawn box", Some("Owns a car: Yes".into())),
        (Box, "a drawn box", Some("Owns a car: No".into())),
        (Box, "a drawn box", Some("Owns a bike: Yes".into())),
        (Box, "a drawn box", Some("Owns a bike: No".into())),
    ]);
}

#[test]
fn blanks_become_fields_or_printed_fields() {
    use crate::contentlist::{all_entries, owners};
    let form_issues = |d: &PdfDoc| checks::run(d, Default::default()).issues.iter().filter(|i| i.set == CheckSet::PdfUa && matches!(i.check, "Form fields" | "Widget annotations in Form elements" | "Tab order" | "Structural parent tree")).map(|i| i.msg.clone()).collect::<Vec<_>>();
    // fillable fields
    let mut d = paper_form();
    let es = all_entries(&d, &owners(&d), false);
    let blanks: Vec<(crate::forms::Blank, String)> = es[0].iter().filter_map(|e| Some(((**e.blank.as_ref()?).clone(), e.label.clone()?))).collect();
    assert_eq!(blanks.len(), 7);
    for (b, l) in &blanks {
        crate::forms::make_field(&mut d, b, l, None, InsertPos::Inside);
    }
    let d2 = reload(&mut d);
    let made: Vec<(crate::forms::FieldKind, Option<String>)> = crate::forms::fields(&d2).remove(0).into_iter().map(|f| (f.kind, f.tu)).collect();
    assert_eq!(made[0], (crate::forms::FieldKind::Text, Some("Name".into())));
    assert_eq!(made[3], (crate::forms::FieldKind::Check, Some("Owns a car: Yes".into())));
    assert_eq!(made.len(), 7);
    assert!(form_issues(&d2).is_empty(), "{:?}", form_issues(&d2));
    let left = all_entries(&d2, &owners(&d2), false)[0].iter().filter(|e| e.blank.is_some()).count();
    assert_eq!(left, 0, "no blank is left once fields are there");
    // printed form fields
    let mut d = paper_form();
    for (b, l) in &blanks {
        crate::forms::print_field(&mut d, b, l, None, InsertPos::Inside).unwrap();
    }
    let d3 = reload(&mut d);
    let printed = d3.tree.order.iter().filter(|i| d3.tree.nodes[i].s == "Form").count();
    assert_eq!(printed, 7);
    assert!(form_issues(&d3).is_empty(), "{:?}", form_issues(&d3));
}

#[test]
fn hybrid_form_keeps_only_the_regular_form() {
    use lopdf::Object;
    let mut d = made_form();
    assert_eq!(crate::forms::xfa_kind(&d), None);
    let xfa = d.doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), b"<xdp:xdp/>".to_vec()));
    let cat = d.doc.trailer.get(b"Root").and_then(|r| r.as_reference()).unwrap();
    let af = d.doc.get_dictionary(cat).unwrap().get(b"AcroForm").and_then(|a| a.as_reference()).unwrap();
    d.doc.get_dictionary_mut(af).unwrap().set("XFA", Object::Reference(xfa));
    assert_eq!(crate::forms::xfa_kind(&d), Some(true));
    assert_eq!(crate::forms::remove_xfa(&mut d), Some(0));
    let d = reload(&mut d);
    assert_eq!(crate::forms::xfa_kind(&d), None);
    assert_eq!(crate::forms::fields(&d)[0].len(), 3, "the regular form's fields are kept");
}

#[test]
fn the_xfa_parts_version_check_goes_with_it_and_other_scripts_stay() {
    use lopdf::{dictionary, Object};
    let text = |s: &str| Object::String(s.as_bytes().to_vec(), lopdf::StringFormat::Literal);
    let script = |d: &mut crate::model::PdfDoc| Object::Reference(d.doc.add_object(dictionary! { "S" => "JavaScript", "JS" => text("app.alert('x');") }));
    let scripts_of = |d: &crate::model::PdfDoc| -> Option<Vec<String>> {
        let cat = d.doc.catalog().ok()?;
        let tree = crate::util::get_dict(&d.doc, crate::util::get_dict(&d.doc, cat, b"Names")?, b"JavaScript")?;
        let mut names: Vec<String> = Vec::new();
        let mut nodes = vec![tree];
        while let Some(n) = nodes.pop() {
            for pair in crate::util::get(&d.doc, n, b"Names").and_then(|o| o.as_array().ok()).into_iter().flatten().collect::<Vec<_>>().chunks(2) {
                names.push(String::from_utf8_lossy(pair[0].as_str().unwrap()).into_owned());
            }
            for kid in crate::util::get(&d.doc, n, b"Kids").and_then(|o| o.as_array().ok()).into_iter().flatten() {
                nodes.push(d.doc.get_dictionary(kid.as_reference().unwrap()).unwrap());
            }
        }
        names.sort();
        Some(names)
    };
    let with_xfa = |d: &mut crate::model::PdfDoc, tree: Object| {
        let xfa = d.doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), b"<xdp:xdp/>".to_vec()));
        let cat = d.doc.trailer.get(b"Root").and_then(|r| r.as_reference()).unwrap();
        let af = d.doc.get_dictionary(cat).unwrap().get(b"AcroForm").and_then(|a| a.as_reference()).unwrap();
        d.doc.get_dictionary_mut(af).unwrap().set("XFA", Object::Reference(xfa));
        d.doc.get_dictionary_mut(cat).unwrap().set("Names", dictionary! { "JavaScript" => tree });
    };
    // the form's own script stays, in a tree with a node below the root
    let mut d = made_form();
    let (a, b, c, own) = (script(&mut d), script(&mut d), script(&mut d), script(&mut d));
    let leaf = d.doc.add_object(dictionary! {
        "Limits" => vec![text("!ADBE::0100_VersChkStrings"), text("Totals")],
        "Names" => vec![text("!ADBE::0100_VersChkStrings"), a, text("!ADBE::0100_VersChkVars"), b, text("!ADBE::0200_VersChkCode_XFACheck"), c, text("Totals"), own],
    });
    let tree = d.doc.add_object(dictionary! { "Kids" => vec![Object::Reference(leaf)] });
    with_xfa(&mut d, Object::Reference(tree));
    assert_eq!(scripts_of(&d).unwrap().len(), 4);
    assert_eq!(crate::forms::remove_xfa(&mut d), Some(0));
    let d = reload(&mut d);
    assert_eq!(scripts_of(&d).unwrap(), ["Totals"]);
    let limits = d.doc.get_dictionary(leaf).unwrap().get(b"Limits").unwrap().as_array().unwrap();
    assert_eq!(limits.iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>(), [b"Totals", b"Totals"]);
    // a form with nothing but the version check is left with no scripts at all
    let mut d = made_form();
    let (a, b) = (script(&mut d), script(&mut d));
    with_xfa(&mut d, Object::Dictionary(dictionary! { "Names" => vec![text("!ADBE::0100_VersChkStrings"), a, text("!ADBE::0200_VersChkCode_XFACheck"), b] }));
    assert_eq!(crate::forms::remove_xfa(&mut d), Some(0));
    let d = reload(&mut d);
    assert_eq!(scripts_of(&d), None);
    // without an XFA part nothing is touched
    let mut d = made_form();
    let a = script(&mut d);
    let cat = d.doc.trailer.get(b"Root").and_then(|r| r.as_reference()).unwrap();
    d.doc.get_dictionary_mut(cat).unwrap().set("Names", dictionary! { "JavaScript" => dictionary! { "Names" => vec![text("!ADBE::0100_VersChkStrings"), a] } });
    assert_eq!(crate::forms::remove_xfa(&mut d), None);
    assert_eq!(scripts_of(&d).unwrap(), ["!ADBE::0100_VersChkStrings"]);
}

#[test]
fn a_field_without_a_name_takes_the_xfa_parts_name_when_that_part_goes() {
    use lopdf::Object;
    let mut d = made_form();
    let fs = crate::forms::fields(&d);
    crate::forms::name_field(&mut d, fs[0][1].field, "Born on", None);
    let template = b"<template><subform><field name=\"first\"><assist><speak>Your first name</speak></assist></field><field name=\"dob\"><assist><speak>Date of birth</speak></assist></field></subform></template>";
    let xfa = d.doc.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), template.to_vec()));
    let cat = d.doc.trailer.get(b"Root").and_then(|r| r.as_reference()).unwrap();
    let af = d.doc.get_dictionary(cat).unwrap().get(b"AcroForm").and_then(|a| a.as_reference()).unwrap();
    d.doc.get_dictionary_mut(af).unwrap().set("XFA", Object::Reference(xfa));
    assert_eq!(crate::forms::fields(&d)[0][0].offered.as_deref(), Some("Your first name"));
    let named = crate::forms::remove_xfa(&mut d);
    assert_eq!(crate::forms::xfa_removed(named), "The XFA part was removed; the regular form is kept. 1 field without a name took its name from the XFA part.");
    let d = reload(&mut d);
    let fs = &crate::forms::fields(&d)[0];
    // the name it had stays; the field the XFA part says nothing of stays without one
    assert_eq!(fs.iter().map(|f| f.tu.as_deref()).collect::<Vec<_>>(), [Some("Your first name"), Some("Born on"), None]);
}


#[test]
fn a_fields_label_is_not_a_far_buttons_answer_or_a_paragraph_beside_it() {
    use crate::forms::{label_for, Field, FieldKind};
    let text = |r: [f64; 4]| Field { annot: (0, 0), field: (0, 0), page: 0, rect: r, kind: FieldKind::Text, name: String::new(), tu: None, choice: None, required: false, read_only: false, checked: None, value: None, owner: None, offered: None, question: None };
    // "Yes ( ) No ( )" and then, far to the right, the line to write the next answer on
    let no = [97.0, 193.0, 106.0, 202.0];
    let lines = vec![(no, "No".to_string()), ([245.0, 208.0, 520.0, 218.0], "What is the present occupation?".to_string())];
    let f = text([245.0, 193.0, 580.0, 204.0]);
    assert_eq!(label_for(&f, &lines, &[no]).as_deref(), Some("What is the present occupation?"));
    assert_eq!(label_for(&f, &lines, &[]).as_deref(), Some("No"));
    // a box to tick with "Other:" and a line right after it: the line is named Other too
    let other = [200.0, 193.0, 238.0, 202.0];
    let lines = vec![(other, "Other:".to_string())];
    assert_eq!(label_for(&f, &lines, &[other]).as_deref(), Some("Other"));
    // a box to tick that stands in its own words: the number before it, the word after it
    let tick = |r: [f64; 4]| Field { kind: FieldKind::Check, ..text(r) };
    let lines = vec![([100.0, 500.0, 160.0, 509.0], "1 Rollover".to_string()), ([170.0, 500.0, 215.0, 509.0], "2 QCD".to_string()), ([225.0, 500.0, 230.0, 509.0], "3".to_string())];
    assert_eq!(label_for(&tick([108.0, 500.0, 116.0, 508.0]), &lines, &[]).as_deref(), Some("1 Rollover"));
    assert_eq!(label_for(&tick([178.0, 500.0, 186.0, 508.0]), &lines, &[]).as_deref(), Some("2 QCD"));
    assert_eq!(label_for(&tick([233.0, 500.0, 241.0, 508.0]), &lines, &[]).as_deref(), Some("3"));
    // words on the left that stand a little higher than the field ("Step 1:" beside a row of
    // boxes), and a caption right on the field: the caption names it
    let step = ([36.0, 693.0, 72.0, 705.0], "Step 1:".to_string());
    let lines = vec![step.clone(), ([98.0, 699.0, 199.0, 707.0], "(a) First name and middle initial".to_string()), ([278.0, 699.0, 310.0, 707.0], "Last name".to_string())];
    assert_eq!(label_for(&text([95.0, 684.0, 273.0, 698.0]), &lines, &[]).as_deref(), Some("(a) First name and middle initial"));
    assert_eq!(label_for(&text([275.0, 684.0, 474.0, 698.0]), &lines, &[]).as_deref(), Some("Last name"));
    // level with the field, the words on the left name it, whatever stands over it
    let lines = vec![([36.0, 685.0, 72.0, 697.0], "Name:".to_string()), ([98.0, 699.0, 199.0, 707.0], "Write in capital letters".to_string())];
    assert_eq!(label_for(&text([95.0, 684.0, 273.0, 698.0]), &lines, &[]).as_deref(), Some("Name"));
    // a paragraph of many lines on the left, and the field's own words just above it
    let para = ([50.0, 100.0, 200.0, 220.0], "I am aware that federal law provides for fines.".to_string());
    let lines = vec![para.clone(), ([210.0, 206.0, 300.0, 216.0], "USCIS A-Number".to_string())];
    let f = text([210.0, 185.0, 330.0, 203.0]);
    assert_eq!(label_for(&f, &lines, &[]).as_deref(), Some("USCIS A-Number"));
    assert_eq!(label_for(&f, &[para], &[]).as_deref(), Some("I am aware that federal law provides for fines"));
    // a box to tick at the end of its paragraph, whose lines run on past it
    let mut tick = text([520.0, 300.0, 530.0, 310.0]);
    tick.kind = FieldKind::Check;
    let lines = vec![([60.0, 300.0, 560.0, 335.0], "If there are only two jobs, you may check this box.".to_string())];
    assert_eq!(label_for(&tick, &lines, &[]).as_deref(), Some("If there are only two jobs, you may check this box"));
    // the last box of a row of boxes, far from the row's words
    let lines = vec![([40.0, 400.0, 100.0, 410.0], "Relationship".to_string())];
    assert_eq!(label_for(&text([480.0, 398.0, 570.0, 412.0]), &lines, &[]).as_deref(), Some("Relationship"));
    // a name set over two lines is listed on one
    let mut named = text([0.0, 0.0, 10.0, 10.0]);
    named.tu = Some("First line\nsecond line".to_string());
    assert_eq!(crate::forms::words(&named, None), "Text field: First line second line.");
}
