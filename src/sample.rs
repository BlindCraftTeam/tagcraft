//! A small built-in tagged PDF with a few typical accessibility problems, for trying the app.

use crate::util::{name_obj, text_obj};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

fn dict(pairs: Vec<(&str, Object)>) -> Dictionary {
    let mut d = Dictionary::new();
    for (k, v) in pairs {
        d.set(k, v);
    }
    d
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)")
}

fn text(tag: &str, mcid: i64, font: &str, size: i32, x: i32, y: i32, s: &str) -> String {
    format!("/{tag} <</MCID {mcid}>> BDC BT /{font} {size} Tf {x} {y} Td ({}) Tj ET EMC\n", esc(s))
}

pub fn sample_pdf() -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let f1 = doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("Type1")), ("BaseFont", name_obj("Helvetica")), ("Encoding", name_obj("WinAnsiEncoding"))]));
    let f2 = doc.add_object(dict(vec![("Type", name_obj("Font")), ("Subtype", name_obj("Type1")), ("BaseFont", name_obj("Helvetica-Bold")), ("Encoding", name_obj("WinAnsiEncoding"))]));
    let res = dict(vec![("Font", Object::Dictionary(dict(vec![("F1", Object::Reference(f1)), ("F2", Object::Reference(f2))])))]);

    // page 1
    let mut c1 = String::new();
    c1.push_str("/Artifact BMC BT /F1 9 Tf 0.45 g 56 806 Td (Northwind Community Garden - Spring newsletter) Tj ET EMC 0 g\n");
    c1.push_str("/Artifact BMC 0.2 0.45 0.3 RG 1.5 w 56 796 m 539 796 l S EMC\n");
    c1.push_str(&text("H1", 0, "F2", 24, 56, 750, "Spring at the Garden"));
    c1.push_str(&text("P", 1, "F1", 11, 56, 718, "Our beds are dug, the compost is warm and the first seedlings are up."));
    c1.push_str(&text("P", 2, "F1", 11, 56, 702, "This issue covers the planting plan, volunteer days and the new tool shed."));
    c1.push_str("/Figure <</MCID 3>> BDC q 0.55 0.75 0.55 rg 56 520 240 150 re f 0.35 0.6 0.4 rg 56 520 m 136 610 l 216 540 l 296 600 l 296 520 l f Q EMC\n");
    c1.push_str(&text("H2", 4, "F2", 16, 56, 482, "Planting plan"));
    c1.push_str(&text("Lbl", 5, "F1", 11, 70, 456, "1."));
    c1.push_str(&text("LBody", 6, "F1", 11, 90, 456, "Peas and broad beans in the north beds"));
    c1.push_str(&text("Lbl", 7, "F1", 11, 70, 438, "2."));
    c1.push_str(&text("LBody", 8, "F1", 11, 90, 438, "Salad leaves along the path"));
    c1.push_str("BT /F1 11 Tf 0.7 g 56 400 Td (Volunteers meet every Saturday at ten.) Tj ET 0 g\n");
    c1.push_str("/Artifact BMC BT /F1 9 Tf 0.45 g 290 40 Td (1) Tj ET EMC\n");
    let s1 = doc.add_object(Stream::new(Dictionary::new(), c1.into_bytes()));
    let p1 = doc.add_object(dict(vec![
        ("Type", name_obj("Page")),
        ("Parent", Object::Reference(pages_id)),
        ("MediaBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()])),
        ("Contents", Object::Reference(s1)),
        ("Resources", Object::Dictionary(res.clone())),
    ]));

    // page 2
    let mut c2 = String::new();
    c2.push_str(&text("H4", 0, "F2", 14, 56, 770, "Volunteer days"));
    c2.push_str("q 0.85 0.92 0.85 rg 56 690 400 24 re f Q\n");
    c2.push_str(&text("TH", 1, "F2", 11, 62, 698, "Day"));
    c2.push_str(&text("TH", 2, "F2", 11, 262, 698, "Task"));
    c2.push_str(&text("TD", 3, "F1", 11, 62, 672, "Saturday"));
    c2.push_str(&text("TD", 4, "F1", 11, 262, 672, "Weeding and watering"));
    c2.push_str(&text("TD", 5, "F1", 11, 62, 652, "Sunday"));
    c2.push_str(&text("P", 6, "F1", 11, 56, 600, "Ask at the gate for gloves and a trowel."));
    c2.push_str(&text("Span", 7, "F1", 11, 56, 580, "garden@example.org"));
    let s2 = doc.add_object(Stream::new(Dictionary::new(), c2.into_bytes()));
    let p2 = doc.new_object_id();
    let link = doc.add_object(dict(vec![
        ("Type", name_obj("Annot")),
        ("Subtype", name_obj("Link")),
        ("Rect", Object::Array(vec![56.into(), 576.into(), 170.into(), 592.into()])),
        ("Border", Object::Array(vec![0.into(), 0.into(), 0.into()])),
        ("A", Object::Dictionary(dict(vec![("S", name_obj("URI")), ("URI", Object::string_literal("mailto:garden@example.org"))]))),
    ]));
    doc.objects.insert(p2, Object::Dictionary(dict(vec![
        ("Type", name_obj("Page")),
        ("Parent", Object::Reference(pages_id)),
        ("MediaBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()])),
        ("Contents", Object::Reference(s2)),
        ("Resources", Object::Dictionary(res)),
        ("Annots", Object::Array(vec![Object::Reference(link)])),
    ])));
    doc.objects.insert(pages_id, Object::Dictionary(dict(vec![
        ("Type", name_obj("Pages")),
        ("Kids", Object::Array(vec![Object::Reference(p1), Object::Reference(p2)])),
        ("Count", Object::Integer(2)),
    ])));

    // structure
    let root = doc.new_object_id();
    let document = doc.new_object_id();
    let elem = |doc: &mut Document, s: &str, parent: ObjectId, pg: ObjectId, k: Vec<Object>| -> ObjectId {
        doc.add_object(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj(s)), ("P", Object::Reference(parent)), ("Pg", Object::Reference(pg)), ("K", Object::Array(k))]))
    };
    let h1 = elem(&mut doc, "H1", document, p1, vec![0.into()]);
    let pa = elem(&mut doc, "P", document, p1, vec![1.into(), 2.into()]);
    let fig = elem(&mut doc, "Figure", document, p1, vec![3.into()]);
    let h2 = elem(&mut doc, "H2", document, p1, vec![4.into()]);
    let l = doc.new_object_id();
    let li1 = doc.new_object_id();
    let li2 = doc.new_object_id();
    let lbl1 = elem(&mut doc, "Lbl", li1, p1, vec![5.into()]);
    let lb1 = elem(&mut doc, "LBody", li1, p1, vec![6.into()]);
    let lbl2 = elem(&mut doc, "Lbl", li2, p1, vec![7.into()]);
    let lb2 = elem(&mut doc, "LBody", li2, p1, vec![8.into()]);
    for (li, a, b) in [(li1, lbl1, lb1), (li2, lbl2, lb2)] {
        doc.objects.insert(li, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("LI")), ("P", Object::Reference(l)), ("K", Object::Array(vec![Object::Reference(a), Object::Reference(b)]))])));
    }
    doc.objects.insert(l, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("L")), ("P", Object::Reference(document)), ("K", Object::Array(vec![Object::Reference(li1), Object::Reference(li2)]))])));
    let h4 = elem(&mut doc, "Heading4", document, p2, vec![0.into()]);
    let table = doc.new_object_id();
    let tr1 = doc.new_object_id();
    let tr2 = doc.new_object_id();
    let tr3 = doc.new_object_id();
    let th1 = elem(&mut doc, "TH", tr1, p2, vec![1.into()]);
    let th2 = elem(&mut doc, "TH", tr1, p2, vec![2.into()]);
    let td1 = elem(&mut doc, "TD", tr2, p2, vec![3.into()]);
    let td2 = elem(&mut doc, "TD", tr2, p2, vec![4.into()]);
    let td3 = elem(&mut doc, "TD", tr3, p2, vec![5.into()]);
    for (tr, cells) in [(tr1, vec![th1, th2]), (tr2, vec![td1, td2]), (tr3, vec![td3])] {
        doc.objects.insert(tr, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("TR")), ("P", Object::Reference(table)), ("K", Object::Array(cells.into_iter().map(Object::Reference).collect()))])));
    }
    doc.objects.insert(table, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("Table")), ("P", Object::Reference(document)), ("K", Object::Array(vec![Object::Reference(tr1), Object::Reference(tr2), Object::Reference(tr3)]))])));
    let p2e = elem(&mut doc, "P", document, p2, vec![6.into()]);
    let span = doc.new_object_id();
    let objr = dict(vec![("Type", name_obj("OBJR")), ("Obj", Object::Reference(link)), ("Pg", Object::Reference(p2))]);
    doc.objects.insert(span, Object::Dictionary(dict(vec![("Type", name_obj("StructElem")), ("S", name_obj("Link")), ("P", Object::Reference(document)), ("Pg", Object::Reference(p2)), ("K", Object::Array(vec![7.into(), Object::Dictionary(objr)]))])));
    doc.objects.insert(document, Object::Dictionary(dict(vec![
        ("Type", name_obj("StructElem")),
        ("S", name_obj("Document")),
        ("P", Object::Reference(root)),
        ("K", Object::Array([h1, pa, fig, h2, l, h4, table, p2e, span].iter().map(|r| Object::Reference(*r)).collect())),
    ])));
    let mut rm = Dictionary::new();
    rm.set("Heading4", name_obj("H4"));
    doc.objects.insert(root, Object::Dictionary(dict(vec![
        ("Type", name_obj("StructTreeRoot")),
        ("K", Object::Array(vec![Object::Reference(document)])),
        ("RoleMap", Object::Dictionary(rm)),
    ])));
    let info = doc.add_object(dict(vec![("Producer", text_obj("TagCraft sample"))]));
    let cat = doc.add_object(dict(vec![
        ("Type", name_obj("Catalog")),
        ("Pages", Object::Reference(pages_id)),
        ("StructTreeRoot", Object::Reference(root)),
        ("MarkInfo", Object::Dictionary(dict(vec![("Marked", Object::Boolean(true))]))),
    ]));
    doc.trailer.set("Root", Object::Reference(cat));
    doc.trailer.set("Info", Object::Reference(info));
    let mut buf = vec![];
    let _ = doc.save_to(&mut buf);
    // let the model add the structural parent tree
    if let Ok(mut d) = crate::model::PdfDoc::load(buf.clone(), None) {
        d.structure_changed = true;
        if let Ok(b) = d.to_bytes() {
            return b;
        }
    }
    buf
}
