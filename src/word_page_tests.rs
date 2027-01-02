//! Where the pages of a Word file break and what stands where on them, found by comparing with what
//! Word saved in its own files: tables over several pages, breaks, headers, numbers and dates.

use super::*;

/// The settings of a file made in the Word whose layout is `mode` (15 is Word 2013's), with `more`.
fn mode(mode: u32, more: &str) -> String {
    format!(r#"<w:compat>{more}<w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="{mode}"/></w:compat>"#)
}

/// `body` on pages with room for five lines of twenty points, opened as a file of that mode.
fn small(body: &str, settings: &str) -> PdfDoc {
    let end = para_with("", &section_end("nextPage", "small", ""));
    let d = open(&docx_set(&[body, &end, &para(&run("Last page"))].concat(), "Birds", styles(), settings));
    assert_eq!(fails(&d), Vec::<String>::new());
    d
}

fn line(text: &str) -> String {
    para_with(&run(text), TWENTY)
}

fn lines(name: &str, n: usize) -> String {
    (1..=n).map(|i| line(&format!("{name}{i}."))).collect()
}

/// How many pages show `words`.
fn times(d: &PdfDoc, words: &str) -> usize {
    (0..d.content.len()).filter(|p| d.content[*p].items.iter().any(|i| i.text.contains(words))).count()
}

/// A table of `rows` (properties and paragraphs of its one cell), with `props` as its own.
fn one_column(props: &str, rows: &[(&str, String)]) -> String {
    let rows: String = rows.iter().map(|(p, inner)| format!(r#"<w:tr><w:trPr>{p}</w:trPr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{inner}</w:tc></w:tr>"#)).collect();
    format!(r#"<w:tbl><w:tblPr>{props}<w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl>"#)
}

#[test]
fn a_page_break_that_ends_the_file_starts_no_page() {
    let of = |more: &str| {
        let body = [para(&run("Wren")), para(r#"<w:r><w:br w:type="page"/></w:r>"#)].concat();
        open(&docx_set(&body, "Birds", styles(), &mode(15, more))).pages.len()
    };
    assert_eq!((of(""), of("<w:splitPgBreakAndParaMark/>")), (1, 2));
}

#[test]
fn a_placed_table_goes_on_over_the_page_and_none_of_it_is_lost() {
    let rows: Vec<(&str, String)> = (1..=8).map(|i| ("", line(&format!("Row{i}.")))).collect();
    let table = one_column(r#"<w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" w:tblpY="1"/>"#, &rows);
    let d = small(&[line("Wren"), table, line("Finch")].concat(), &mode(15, ""));
    assert_eq!(page_of(&d, "Row1."), Some(0));
    assert_eq!(page_of(&d, "Row8."), Some(1));
    assert!((1..=8).all(|i| times(&d, &format!("Row{i}.")) == 1), "{}", outline(&d));
    let order = outline(&d);
    assert!(order.find("Row1.") < order.find("Row8.") && order.matches("Table").count() >= 1, "{order}");
}

#[test]
fn a_table_placed_on_the_page_may_use_the_bottom_margin_before_word_2013() {
    // the page's text ends 172 points down, its footer goes at 208 of 244: the first row ends at 175
    let table = one_column(
        r#"<w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="page" w:horzAnchor="margin" w:tblpY="1900"/>"#,
        &[("", lines("One", 4)), ("<w:cantSplit/>", lines("Two", 4))],
    );
    let of = |m: u32| {
        let d = small(&[table.clone(), line("Finch")].concat(), &mode(m, ""));
        assert!((1..=4).all(|i| times(&d, &format!("One{i}.")) == 1 && times(&d, &format!("Two{i}.")) == 1), "{}", outline(&d));
        [page_of(&d, "One4."), page_of(&d, "Two1.")]
    };
    assert_eq!(of(14), [Some(0), Some(1)]);
    assert_eq!(of(15), [Some(1), Some(1)]);
}

#[test]
fn the_words_of_a_merged_cell_go_on_over_the_page() {
    let rows = [
        ("", vec![(r#"<w:vMerge w:val="restart"/>"#, lines("Long", 8)), ("", lines("One", 4))]),
        ("", vec![("<w:vMerge/>", line("")), ("", lines("Two", 2))]),
    ];
    let d = small(&lined_table(&rows, THIN), &mode(15, ""));
    assert!((1..=8).all(|i| times(&d, &format!("Long{i}.")) == 1), "{}", outline(&d));
    assert_eq!([page_of(&d, "Long1."), page_of(&d, "Long8.")], [Some(0), Some(1)]);
    // not one of them is in the margin
    let lowest = d.content[0].items.iter().filter(|i| i.text.contains("Long")).map(|i| i.bbox[1]).fold(f64::MAX, f64::min);
    assert!(lowest > 71.0, "{lowest}");
}

#[test]
fn heading_rows_no_page_holds_are_shown_once() {
    let head = |n: usize, text: &str| ("<w:tblHeader/>", lines(text, n));
    let of = |n: usize| {
        let d = small(&one_column("", &[head(n, "Head"), ("", lines("Row", 5)), ("", lines("End", 2))]), &mode(15, ""));
        assert_eq!(times(&d, "End2."), 1);
        times(&d, "Head1.")
    };
    assert!(of(1) > 1, "a short one is on every page");
    assert_eq!(of(7), 1);
}

#[test]
fn a_section_may_start_in_the_next_column() {
    let two = r#"<w:cols w:num="2" w:space="720"/>"#;
    let body = [para_with(&run("Wren"), &section_end("nextPage", "", two)), para_with(&run("Finch"), &section_end("nextColumn", "", two)), para(&run("Robin"))].concat();
    let d = open(&docx(&body, "Birds"));
    assert_eq!([page_of(&d, "Wren"), page_of(&d, "Finch")], [Some(0), Some(0)]);
    let (wren, finch) = (place_of(&d, 0, "Wren"), place_of(&d, 0, "Finch"));
    assert!((finch.0 - wren.0 - 252.0).abs() < 1.0 && (finch.1 - wren.1).abs() < 0.5, "{wren:?} {finch:?}");
}

/// A picture of 100 by 100 points in the text, placed as `place` says.
fn placed(attrs: &str, place: &str, wrap: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" {attrs} allowOverlap="1"><wp:simplePos x="0" y="0"/>{place}<wp:extent cx="1270000" cy="1270000"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{wrap}<wp:docPr id="7" name="Dots" descr="Four dots"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="{PICTURE}"><a:graphicData uri="{PICTURE}">{}</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#,
        picture("", 0, 100, r#"<a:prstGeom prst="rect"/>"#)
    )
}

fn at(h: (&str, i32), v: (&str, i32)) -> String {
    format!(
        r#"<wp:positionH relativeFrom="{}"><wp:posOffset>{}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="{}"><wp:posOffset>{}</wp:posOffset></wp:positionV>"#,
        h.0,
        h.1 * 12700,
        v.0,
        v.1 * 12700
    )
}

/// Where the pictures of a page are.
fn pictures(d: &PdfDoc, page: usize) -> Vec<[f32; 4]> {
    d.content[page].items.iter().filter(|i| i.kind == crate::content::Kind::Image).map(|i| i.bbox.map(|v| v as f32)).collect()
}

#[test]
fn a_picture_set_off_its_cell_stands_where_the_page_says_across() {
    let of = |inside: u32| {
        let pic = placed(&format!(r#"layoutInCell="{inside}""#), &at(("page", 10), ("paragraph", 0)), r#"<wp:wrapSquare xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" wrapText="bothSides"/>"#);
        let table = lined_table(&[("", vec![("", para(&run("Wren"))), ("", para(&[pic, run("Finch")].concat()))])], THIN);
        let d = open(&docx_set(&[table, para(&run("Robin"))].concat(), "Birds", styles(), &mode(14, "")));
        (pictures(&d, 0)[0][0], place_of(&d, 0, "Robin").1)
    };
    let (off, inside) = (of(0), of(1));
    assert!((off.0 - 10.0).abs() < 0.5, "{off:?}");
    assert!(inside.0 > 200.0, "{inside:?}");
    // the row is no taller for a picture that stands outside it
    assert!(off.1 > inside.1 + 50.0, "{off:?} {inside:?}");
}

#[test]
fn a_box_that_would_run_off_the_page_is_moved_up_onto_it() {
    let pic = placed(r#"layoutInCell="1""#, &at(("column", 200), ("paragraph", 60)), "<wp:wrapNone/>");
    let body = [lines("Bird", 4), para_with(&[pic, run("Wren")].concat(), TWENTY)].concat();
    let d = small(&body, &mode(15, ""));
    let p = pictures(&d, 0)[0];
    assert!(p[1] > -0.1 && (p[3] - p[1] - 100.0).abs() < 0.5, "{p:?}");
}

#[test]
fn letters_on_a_character_grid_stand_as_wide_as_they_are() {
    let fonts = r#"<w:rFonts w:ascii="Noto Sans CJK JP" w:hAnsi="Noto Sans CJK JP" w:eastAsia="Noto Sans CJK JP"/>"#;
    if !wordcraft_pdf::has_font("Noto Sans CJK JP") {
        return;
    }
    let wide = |size: u32, kind: &str| {
        let words = run_with("\u{6E2C}\u{8A66}\u{6587}\u{66F8}\u{6E2C}\u{8A66}\u{6587}\u{66F8}", &format!(r#"{fonts}<w:sz w:val="{size}"/>"#));
        let grid = section_end("nextPage", "", &format!(r#"<w:docGrid {kind}w:linePitch="312"/>"#));
        let d = open(&docx(&[para_with(&words, &grid), para(&run("Wren"))].concat(), "Birds"));
        let ends = |k: usize| d.content[0].items.iter().filter(|i| i.bbox[3] > 600.0 && !i.text.trim().is_empty()).map(move |i| i.bbox[k]);
        ends(2).fold(0.0, f64::max) - ends(0).fold(f64::MAX, f64::min)
    };
    // a heading half as large again as the text is not squeezed into the text's cells
    for size in [22, 28, 32] {
        let (free, held) = (wide(size, ""), wide(size, r#"w:type="linesAndChars" "#));
        assert!((free - held).abs() < 1.0, "{size}: {free} {held}");
    }
}

#[test]
fn bold_asked_for_twice_by_styles_is_not_bold() {
    let styles = styles().replace("</w:styles>", r#"<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style></w:styles>"#);
    let strong = r#"<w:rStyle w:val="Strong"/>"#;
    let body = [para(&run_with("Wren", strong)), para_with(&run_with("Finch", strong), r#"<w:pStyle w:val="Heading1"/>"#), styled("Heading1", "Robin")].concat();
    let d = open(&docx_styled(&body, "Birds", styles));
    let bold = |w: &str| d.content[0].items.iter().find(|i| i.text.contains(w)).map(|i| i.bold);
    assert_eq!([bold("Wren"), bold("Robin"), bold("Finch")], [Some(true), Some(true), Some(false)]);
}

#[test]
fn default_tabs_and_lines_below_zero_are_as_word_reads_them() {
    let across = |tab: &str| {
        let d = open(&docx_set(&para("<w:r><w:t>Wren</w:t></w:r><w:r><w:tab/><w:t>Finch</w:t></w:r>"), "Birds", styles(), &format!(r#"<w:defaultTabStop w:val="{tab}"/>"#)));
        d.content[0].items.iter().find(|i| i.text.contains("Finch")).map(|i| i.bbox[2]).unwrap()
    };
    assert!(across("0") < across("720") - 5.0, "{} {}", across("0"), across("720"));
    // a height below zero is an exact one
    let down = |spacing: &str| {
        let p = |t: &str| para_with(&run(t), &format!(r#"<w:spacing w:before="0" w:after="0" {spacing}/>"#));
        let d = open(&docx(&[p("Wren"), p("Finch")].concat(), "Birds"));
        place_of(&d, 0, "Wren").1 - place_of(&d, 0, "Finch").1
    };
    assert!((down(r#"w:line="-600""#) - down(r#"w:line="600" w:lineRule="exact""#)).abs() < 0.1);
}

#[test]
fn a_row_keeps_its_own_cell_margins() {
    let of = |own: &str| {
        let table = lined_table(&[("", vec![("", para(&run("Wren")))]), ("", vec![("", para(&run("Finch")))])], THIN);
        let table = table.replacen("<w:tr><w:trPr></w:trPr>", "<w:tr>", 1).replacen("<w:tr><w:trPr></w:trPr>", &format!("<w:tr>{own}"), 1);
        let d = open(&docx(&[table, para(&run("Robin"))].concat(), "Birds"));
        place_of(&d, 0, "Finch").0 - place_of(&d, 0, "Wren").0
    };
    assert!(of("").abs() < 0.1);
    let own = r#"<w:tblPrEx><w:tblCellMar><w:left w:w="720" w:type="dxa"/></w:tblCellMar></w:tblPrEx>"#;
    assert!((of(own) - 36.0).abs() < 0.5, "{}", of(own));
}

#[test]
fn what_tracked_changes_deleted_leaves_nothing_behind() {
    let gone = r#"<w:del w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"/>"#;
    let rows = [("", vec![("", para(&run("Wren")))]), (gone, vec![("", para(r#"<w:del w:id="2" w:author="A"><w:r><w:delText>Finch</w:delText></w:r></w:del>"#))]), ("", vec![("", para(&run("Robin")))])];
    let mark = format!("<w:rPr>{gone}</w:rPr>");
    let body = [lined_table(&rows, THIN), para_with(r#"<w:del w:id="3" w:author="A"><w:r><w:delText>Heron</w:delText></w:r></w:del>"#, &mark), para(&run("Kestrel"))].concat();
    let d = open(&docx(&body, "Birds"));
    let order = outline(&d);
    assert!(!order.contains("Finch") && !order.contains("Heron"), "{order}");
    assert_eq!(order.matches("TR:").count(), 2, "{order}");
    assert_eq!(fails(&d), Vec::<String>::new());
}

#[test]
fn numbers_of_other_scripts_are_written_in_them() {
    let of = |format: &str| {
        let numbers = numbering().replacen(r#"<w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/>"#, &format!(r#"<w:numFmt w:val="{format}"/><w:lvlText w:val="%1."/>"#), 1);
        let word = docx(&[item(2, 0, "Wren"), item(2, 0, "Finch"), item(2, 0, "Robin")].concat(), "Birds");
        let d = open(&with_numbering(&word, numbers));
        outline(&d)
    };
    assert!(of("hebrew1").contains('\u{5D2}'), "{}", of("hebrew1"));
    assert!(of("thaiNumbers").contains('\u{E53}'), "{}", of("thaiNumbers"));
    assert!(of("hindiNumbers").contains('\u{969}') || of("hindiNumbers").contains('\u{917}'), "{}", of("hindiNumbers"));
}

/// `word` again, with `numbers` as its numbering.
pub(super) fn with_numbering(word: &[u8], numbers: String) -> Vec<u8> {
    let mut parts = read_zip(word);
    for (_, body) in parts.iter_mut().filter(|(name, _)| name == "word/numbering.xml") {
        *body = numbers.clone();
    }
    zip(&parts.iter().map(|(n, b)| (n.as_str(), b.clone())).collect::<Vec<_>>())
}

/// The parts of a file [`zip`] wrote.
fn read_zip(word: &[u8]) -> Vec<(String, String)> {
    let (mut at, mut out) = (0, vec![]);
    let number = |at: usize, n: usize| (0..n).rev().fold(0usize, |v, k| v << 8 | word[at + k] as usize);
    while number(at, 4) == 0x0403_4b50 {
        let (len, name) = (number(at + 18, 4), number(at + 26, 2));
        let body = at + 30 + name + number(at + 28, 2);
        out.push((String::from_utf8_lossy(&word[at + 30..at + 30 + name]).into_owned(), String::from_utf8_lossy(&word[body..body + len]).into_owned()));
        at = body + len;
    }
    out
}

#[test]
fn runs_and_paragraphs_inside_one_another_lose_no_words() {
    let nested = format!("<w:r><w:t>Wren </w:t>{}</w:r>", run("Finch "));
    let inner = lined_table(&[("", vec![("", para(&run("Heron")))])], THIN);
    let d = open(&docx(&[format!("<w:p>{nested}{}{inner}</w:p>", run("Robin")), para(&run("Kestrel"))].concat(), "Birds"));
    let order = outline(&d);
    assert!(["Wren", "Finch", "Robin", "Heron", "Kestrel"].iter().all(|w| order.contains(w)), "{order}");
}

#[test]
fn todays_date_is_todays_and_a_kept_date_is_the_files() {
    let field = |code: &str| format!(r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {code} \@ "yyyy" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#, run("1999"));
    let d = open(&docx(&[para(&[run("Today: "), field("DATE")].concat()), para(&[run("Printed: "), field("PRINTDATE")].concat())].concat(), "Birds"));
    let order = outline(&d);
    assert_eq!(order.matches("1999").count(), 1, "{order}");
}

#[test]
fn the_files_a_master_document_is_made_of_are_named() {
    let link = r#"<Relationship Id="s1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/subDocument" Target="Parts/Chapter%20one.docx" TargetMode="External"/></Relationships>"#;
    let word = docx(&[para(&run("Wren")), r#"<w:p><w:subDoc r:id="s1"/></w:p>"#.to_string()].concat(), "Birds");
    let mut parts = read_zip(&word);
    for (_, body) in parts.iter_mut().filter(|(name, _)| name == "word/_rels/document.xml.rels") {
        *body = body.replace("</Relationships>", link);
    }
    let made = make(&zip(&parts.iter().map(|(n, b)| (n.as_str(), b.clone())).collect::<Vec<_>>()), None).unwrap();
    assert_eq!(made.other_files, ["Chapter one.docx"]);
    assert!(made.files_message().unwrap().contains("\n- Chapter one.docx\n"));
    assert!(make(&docx(&para(&run("Wren")), "Birds"), None).unwrap().files_message().is_none());
}

/// A folder for the files of the test `name`, empty.
fn folder(name: &str) -> std::path::PathBuf {
    let at = std::env::temp_dir().join(format!("tagcraft-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(at.join("Parts")).unwrap();
    at
}

/// A master document with a part at each of `places`, after and before words of its own.
fn master(places: &[&str]) -> Vec<u8> {
    let links: String = places.iter().enumerate().map(|(k, at)| format!(r#"<Relationship Id="s{k}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/subDocument" Target="{at}" TargetMode="External"/>"#)).collect();
    let marks: String = (0..places.len()).map(|k| format!(r#"<w:p><w:subDoc r:id="s{k}"/></w:p>"#)).collect();
    let mut parts = read_zip(&docx(&[para(&run("Wren")), marks, para(&run("Kestrel"))].concat(), "Birds"));
    for (_, body) in parts.iter_mut().filter(|(name, _)| name == "word/_rels/document.xml.rels") {
        *body = body.replace("</Relationships>", &(links.clone() + "</Relationships>"));
    }
    zip(&parts.iter().map(|(n, b)| (n.as_str(), b.clone())).collect::<Vec<_>>())
}

#[test]
fn a_master_document_has_its_parts_in_their_places() {
    let at = folder("master");
    // one in the folder it is said to be in, one only beside the master and in other letters, one that is
    // a master document itself and names the first as its own part, and one that is nowhere
    std::fs::write(at.join("Parts/Chapter one.docx"), docx(&para(&run("Finch")), "One")).unwrap();
    std::fs::write(at.join("TWO.docx"), docx(&para(&run("Robin")), "Two")).unwrap();
    std::fs::write(at.join("Three.docx"), master(&["Parts/Chapter%20one.docx", "Birds.docx"])).unwrap();
    let birds = master(&["Parts/Chapter%20one.docx", r"file:///C:\old\two.docx", "Three.docx", "Four.docx"]);
    let file = at.join("Birds.docx");
    std::fs::write(&file, &birds).unwrap();
    let made = super::make_at(&birds, None, Some(&file)).unwrap();
    // the one that names the master is not read into itself
    assert_eq!(made.other_files, ["Birds.docx", "Four.docx"]);
    let order = outline(&PdfDoc::load(made.pdf, None).unwrap());
    let words: Vec<&str> = order.split(|c: char| !c.is_alphabetic()).filter(|w| ["Wren", "Finch", "Robin", "Kestrel"].contains(w)).collect();
    assert_eq!(words, ["Wren", "Finch", "Robin", "Wren", "Finch", "Kestrel", "Kestrel"], "{order}");
    // without its folder it can only name them
    assert_eq!(make(&birds, None).unwrap().other_files.len(), 4);
    std::fs::remove_dir_all(at).unwrap();
}

#[test]
fn a_part_keeps_its_own_pages_and_headers_but_its_last_page_is_the_masters() {
    let at = folder("master-pages");
    let header = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr {W}>{}</w:hdr>"#, para(&run("Heron")));
    let end = para_with("", &section_end("nextPage", "", r#"<w:headerReference w:type="default" r:id="part0"/>"#));
    let part = docx_with(&[para(&run("Finch")), end, para(&run("Robin"))].concat(), "Part", styles(), &mode(15, ""), &[("word/header1.xml", "header", header)]);
    std::fs::write(at.join("Part.docx"), part).unwrap();
    let birds = master(&["Part.docx"]);
    let d = PdfDoc::load(super::make_at(&birds, None, Some(&at.join("Birds.docx"))).unwrap().pdf, None).unwrap();
    assert_eq!(d.pages.len(), 2);
    let text = |n: usize| d.content[n].items.iter().map(|i| i.text.as_str()).collect::<String>();
    assert!(text(0).contains("Heron") && text(0).contains("Finch"), "{}", text(0));
    assert!(text(1).contains("Robin") && text(1).contains("Kestrel"), "{}", text(1));
    std::fs::remove_dir_all(at).unwrap();
}

#[test]
fn rich_text_and_word_2003_xml_name_their_parts_too() {
    let at = folder("master-kinds");
    std::fs::write(at.join("Parts/one.rtf"), br"{\rtf1 Finch\par}").unwrap();
    let rtf = br"{\rtf1{\*\filetbl{\file\fid3\frelative7\fvaliddos C:\\old\\Parts\\one.rtf}}Wren\par\subdocument3\par Kestrel\par}";
    let xml = r#"<?xml version="1.0"?><?mso-application progid="Word.Document"?><w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml"><w:body><w:p><w:r><w:t>Wren</w:t></w:r></w:p><w:p><w:subDoc w:link="Parts\one.rtf"/></w:p><w:p><w:r><w:t>Kestrel</w:t></w:r></w:p></w:body></w:wordDocument>"#;
    for (name, bytes) in [("birds.rtf", &rtf[..]), ("birds.xml", xml.as_bytes())] {
        let made = super::make_at(bytes, None, Some(&at.join(name))).unwrap();
        assert!(made.other_files.is_empty(), "{name}: {:?}", made.other_files);
        let order = outline(&PdfDoc::load(made.pdf, None).unwrap());
        let places: Vec<_> = ["Wren", "Finch", "Kestrel"].iter().map(|w| order.find(w).unwrap_or_else(|| panic!("{name}: {order}"))).collect();
        assert!(places.is_sorted(), "{name}: {order}");
    }
    std::fs::remove_dir_all(at).unwrap();
}

/// `body` under a header that holds `header`, as a file of the mode given.
fn headed(header: &str, body: &str, m: u32) -> PdfDoc {
    let part = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr {W}>{header}</w:hdr>"#);
    let end = para_with("", &section_end("nextPage", "", r#"<w:headerReference w:type="default" r:id="part0"/>"#));
    open(&docx_with(&[body, &end, &para(&run("Last page"))].concat(), "Birds", styles(), &mode(m, ""), &[("word/header1.xml", "header", part)]))
}

const SQUARE: &str = r#"<wp:wrapSquare xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" wrapText="bothSides"/>"#;

#[test]
fn text_goes_round_a_picture_in_the_header_from_word_2013_on() {
    // a shape of 100 by 100 points at the left margin, over the page's first lines
    let shape = placed(r#"layoutInCell="1""#, &at(("page", 72), ("page", 60)), SQUARE)
        .replace(PICTURE, SHAPE)
        .replace(&picture("", 0, 100, r#"<a:prstGeom prst="rect"/>"#), r#"<wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="99CCFF"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp>"#);
    let of = |m: u32| place_of(&headed(&para(&shape), &para(&run("Wren")), m), 0, "Wren").0;
    let (older, newer) = (of(14), of(15));
    assert!((older - 72.0).abs() < 1.0, "{older}");
    assert!((newer - 172.0).abs() < 3.0, "{newer}");
}

#[test]
fn space_in_lines_can_be_switched_off() {
    let of = |own: &str| {
        let styles = styles().replace("</w:styles>", r#"<w:style w:type="paragraph" w:styleId="Airy"><w:name w:val="Airy"/><w:pPr><w:spacing w:beforeLines="200"/></w:pPr></w:style></w:styles>"#);
        let p = para_with(&run("Finch"), &format!(r#"<w:pStyle w:val="Airy"/>{own}"#));
        let d = open(&docx_styled(&[para(&run("Wren")), p].concat(), "Birds", styles));
        place_of(&d, 0, "Wren").1 - place_of(&d, 0, "Finch").1
    };
    assert!(of("") > of(r#"<w:spacing w:beforeLines="0"/>"#) + 10.0);
}

#[test]
fn paragraphs_of_one_style_keep_no_space_between_them_at_a_pages_top_either() {
    let of = |keep: &str| {
        let p = |t: &str, more: &str| para_with(&run(t), &format!(r#"{more}{keep}<w:spacing w:before="600" w:after="0" w:line="400" w:lineRule="exact"/>"#));
        let d = small(&[p("Wren", ""), p("Finch", "<w:pageBreakBefore/>")].concat(), &mode(14, ""));
        place_of(&d, 1, "Finch").1
    };
    assert!(of("<w:contextualSpacing/>") > of("") + 20.0, "{} {}", of("<w:contextualSpacing/>"), of(""));
}

#[test]
fn a_last_tab_with_nothing_after_it_makes_no_line_before_word_2013() {
    let of = |m: u32| {
        let p = para_with(&[run("Wren"), "<w:r><w:tab/></w:r>".to_string()].concat(), &format!(r#"<w:tabs><w:tab w:val="right" w:pos="9360"/></w:tabs>{TWENTY}<w:ind w:right="2000"/>"#));
        let d = open(&docx_set(&[p, para_with(&run("Finch"), TWENTY)].concat(), "Birds", styles(), &mode(m, "")));
        place_of(&d, 0, "Wren").1 - place_of(&d, 0, "Finch").1
    };
    assert!((of(14) - 20.0).abs() < 0.5, "{}", of(14));
}

#[test]
fn a_table_style_may_set_only_some_of_the_cell_margins() {
    let of = |own: &str| {
        let style = format!(r#"<w:style w:type="table" w:default="1" w:styleId="Plain"><w:name w:val="Normal Table"/><w:tblPr><w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="table" w:styleId="Own"><w:name w:val="Own"/><w:basedOn w:val="Plain"/><w:tblPr><w:tblCellMar>{own}</w:tblCellMar></w:tblPr></w:style></w:styles>"#);
        let table = lined_table(&[("", vec![("", para(&run("Wren"))), ("", para(&run("Finch")))])], THIN).replace("<w:tblPr>", r#"<w:tblPr><w:tblStyle w:val="Own"/>"#);
        let d = open(&docx_styled(&table, "Birds", styles().replace("</w:styles>", &style)));
        place_of(&d, 0, "Finch").0 - rules_on(&d, 0).iter().map(|r| r[0]).filter(|x| *x > 150.0 && *x < 260.0).fold(0.0, f32::max)
    };
    // the space above says nothing of the side, which is as the style under it has it
    assert!((of("") - of(r#"<w:top w:w="100" w:type="dxa"/>"#)).abs() < 0.1, "{} {}", of(""), of(r#"<w:top w:w="100" w:type="dxa"/>"#));
}

#[test]
fn a_frame_takes_from_its_style_what_it_does_not_say_itself() {
    let style = r#"<w:style w:type="paragraph" w:styleId="Side"><w:name w:val="Side"/><w:pPr><w:framePr w:w="2880" w:wrap="around" w:vAnchor="page" w:hAnchor="page" w:x="5000" w:y="6000"/></w:pPr></w:style></w:styles>"#;
    let of = |own: &str| {
        let d = open(&docx_styled(&[para_with(&run("Wren"), &format!(r#"<w:pStyle w:val="Side"/>{own}"#)), para(&run("Finch"))].concat(), "Birds", styles().replace("</w:styles>", style)));
        place_of(&d, 0, "Wren")
    };
    let (plain, moved) = (of(""), of(r#"<w:framePr w:x="7000"/>"#));
    assert!((plain.0 - 250.0).abs() < 1.0, "{plain:?}");
    assert!((moved.0 - 350.0).abs() < 1.0 && (moved.1 - plain.1).abs() < 0.5, "{moved:?} {plain:?}");
}

#[test]
fn deleted_paragraphs_of_a_list_are_not_counted() {
    let gone = item(2, 0, "Finch").replace("</w:pPr>", r#"<w:rPr><w:del w:id="1" w:author="A"/></w:rPr></w:pPr>"#).replace("<w:r>", r#"<w:del w:id="2" w:author="A"><w:r>"#).replace("</w:r>", "</w:r></w:del>").replace("w:t>", "w:delText>").replace("<w:t ", "<w:delText ");
    let d = open(&docx(&[item(2, 0, "Wren"), gone, item(2, 0, "Robin")].concat(), "Birds"));
    let order = outline(&d);
    assert!(!order.contains("Finch") && order.contains("\"2.") && !order.contains("\"3."), "{order}");
}

#[test]
fn text_after_a_tab_past_the_margin_stays_on_its_line() {
    let p = para_with(&[run("Wren"), "<w:r><w:tab/><w:t>Finch</w:t></w:r>".to_string()].concat(), r#"<w:tabs><w:tab w:val="left" w:pos="9300"/></w:tabs><w:ind w:right="720"/>"#);
    let d = open(&docx(&[p, para(&run("Robin"))].concat(), "Birds"));
    let line = |w: &str| d.content[0].items.iter().find(|i| i.text.contains(w)).map(|i| i.bbox[1]).unwrap();
    assert!((line("Wren") - line("Finch")).abs() < 0.5, "{} {}", line("Wren"), line("Finch"));
}

#[test]
fn a_box_set_not_to_wrap_keeps_its_words_on_one_line() {
    let of = |wrap: &str| {
        let inner = format!(
            r#"<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="1219200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr wrap="{wrap}"/></wps:wsp>"#,
            para(&run("Official and private birds"))
        );
        let d = open(&docx(&drawing("", SHAPE, &inner).replace(r#"cx="1828800""#, r#"cx="635000""#), "Birds"));
        let mut tops: Vec<i64> = d.content[0].items.iter().filter(|i| !i.text.trim().is_empty()).map(|i| i.bbox[1].round() as i64).collect();
        tops.sort_unstable();
        tops.dedup();
        tops.len()
    };
    assert_eq!(of("none"), 1);
    assert!(of("square") > 1);
}

#[test]
fn a_control_filled_from_the_files_data_shows_the_data() {
    let data = r#"<?xml version="1.0"?><birds xmlns="urn:birds"><name>Finch</name></birds>"#;
    let bound = control(r#"<w:dataBinding w:prefixMappings="xmlns:b='urn:birds'" w:xpath="/b:birds[1]/b:name[1]" w:storeItemID="{11111111-2222-3333-4444-555555555555}"/><w:text/>"#, &run("Wren"));
    let props = r#"<?xml version="1.0"?><ds:datastoreItem ds:itemID="{11111111-2222-3333-4444-555555555555}" xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml"><ds:schemaRefs/></ds:datastoreItem>"#;
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps" Target="itemProps1.xml"/></Relationships>"#;
    let word = docx_with(&para(&[run("Bird: "), bound].concat()), "Birds", styles(), "", &[("customXml/item1.xml", "customXml", data.into())]);
    let mut parts = read_zip(&word);
    parts.push(("customXml/itemProps1.xml".into(), props.into()));
    parts.push(("customXml/_rels/item1.xml.rels".into(), rels.into()));
    let d = open(&zip(&parts.iter().map(|(n, b)| (n.as_str(), b.clone())).collect::<Vec<_>>()));
    // A control bound to data holds the document's own words: no field to fill in.
    assert!(outline(&d).contains("\"Bird: Finch\""), "{}", outline(&d));
    assert_eq!(crate::forms::fields(&d).into_iter().flatten().count(), 0);
}

#[test]
fn a_file_of_another_program_under_a_word_name_is_refused_in_words() {
    let mut odt = zip(&[("mimetype", "application/vnd.oasis.opendocument.text".to_string())]);
    odt.extend([0u8; 60]);
    for bytes in [odt.as_slice(), b"%PDF-1.7 a PDF under another name", b""] {
        let said = to_pdf(bytes, None).unwrap_err().to_string();
        assert!(said.len() > 20 && said.ends_with('.'), "{said:?}");
    }
}

/// Where the pictures of the first page are, and how many of its tags are Figures.
fn pictured(d: &PdfDoc) -> (Vec<[f64; 4]>, Vec<String>) {
    assert_eq!(fails(d), Vec::<String>::new());
    (d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Image).map(|i| i.bbox).collect(), figures(d))
}

const BEVEL: &str = r#"<a:scene3d><a:camera prst="orthographicFront"/><a:lightRig rig="threePt" dir="t"/></a:scene3d><a:sp3d><a:bevelT w="127000" h="63500"/></a:sp3d>"#;

#[test]
fn a_pictures_soft_edges_shadow_and_depth_are_decoration_round_one_figure() {
    let of = |look: &str| pictured(&open(&docx(&drawing("A kestrel", PICTURE, &picture("", 0, 144, look)), "Birds")));
    let one = vec!["A kestrel".to_string()];
    let (plain, tags) = of("");
    assert_eq!((plain.len(), &tags), (1, &one));
    let (soft, tags) = of(r#"<a:effectLst><a:softEdge rad="127000"/></a:effectLst>"#);
    assert_eq!((soft.len(), &tags), (1, &one));
    // light and shade lie over it
    let (raised, tags) = of(BEVEL);
    assert_eq!((raised.len(), &tags), (2, &one));
    // its thickness is seen beside it, and its slanted sides make it higher
    let turned = r#"<a:scene3d><a:camera prst="isometricLeftDown"/><a:lightRig rig="threePt" dir="t"/></a:scene3d><a:sp3d extrusionH="381000"/>"#;
    let (turned, tags) = of(turned);
    assert_eq!(&tags, &one);
    let wide = |b: &[f64; 4]| b[2] - b[0];
    assert!(turned.len() == 2 && turned.iter().all(|b| b[3] - b[1] > 150.0 && (wide(b) - wide(&plain[0])).abs() < 5.0), "{turned:?} {plain:?}");
}

#[test]
fn a_cropped_picture_is_as_big_as_what_shows_of_it() {
    let whole = picture("", 0, 144, "");
    let cropped = whole.replace("<a:stretch>", r#"<a:srcRect l="50000" t="25000"/><a:stretch>"#);
    assert_ne!(whole, cropped);
    let [whole, cropped] = [whole, cropped].map(|p| pictured(&open(&docx(&drawing("A kestrel", PICTURE, &p), "Birds"))).0);
    assert_eq!((whole.len(), cropped.len()), (1, 1));
    assert!(whole[0].iter().zip(&cropped[0]).all(|(a, b)| (a - b).abs() < 0.5), "{whole:?} {cropped:?}");
}

#[test]
fn a_shape_with_raised_edges_keeps_its_words() {
    let inner = format!(
        r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="99CCFF"/></a:solidFill>{BEVEL}</wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"#,
        para(&run("Heron"))
    );
    let d = open(&docx(&drawing("", SHAPE, &inner), "Birds"));
    let (looks, tags) = pictured(&d);
    assert_eq!((looks.len(), tags.len()), (1, 0));
    assert_eq!(outline(&d).matches("Heron").count(), 1, "{}", outline(&d));
}

#[test]
fn older_shapes_and_word_art_show_their_depth() {
    let of = |depth: &str| {
        let shape = |inner: &str| {
            para(&format!(
                r##"<w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office"><v:shapetype id="_x0000_t136" o:spt="136"/>{inner}</w:pict></w:r>"##
            ))
        };
        let block = shape(&format!(r##"<v:rect style="width:144pt;height:96pt" alt="A block" fillcolor="#9cf">{depth}</v:rect>"##));
        let art = shape(&format!(r##"<v:shape type="#_x0000_t136" style="width:240pt;height:60pt" stroked="f" fillcolor="#c00000">{depth}<v:textpath style="font-family:Arial" string="WREN"/></v:shape>"##));
        open(&docx(&[block, art].concat(), "Birds"))
    };
    let (flat, deep) = (of(""), of(r#"<o:extrusion on="t"/>"#));
    assert_eq!(pictured(&flat).0.len(), 0);
    let (sides, tags) = pictured(&deep);
    assert_eq!((sides.len(), tags.len()), (1, pictured(&flat).1.len()));
    // 36 points deep, seen half as far to the right as to the back: 162 wide with its front
    assert!(sides[0][2] - sides[0][0] > 150.0, "{sides:?}");
    assert_eq!(outline(&deep).matches("WREN").count(), 1, "{}", outline(&deep));
    assert!(drawn(&deep, 0).1[0] > drawn(&flat, 0).1[0], "the sides of the letters");
}

#[test]
fn a_word_97_2003_files_shapes_show_their_depth() {
    // (the file gives itself no title)
    let d = open(include_bytes!("testdata/word/deep.doc"));
    let sides = d.content[0].items.iter().filter(|i| i.kind == crate::content::Kind::Image).count();
    assert_eq!(sides, 5);
    let words = outline(&d);
    assert!(["Thick", "Deep", "Shade"].iter().all(|w| words.contains(w)), "{words}");
}

#[test]
fn letters_with_raised_edges_are_read_once() {
    let raised = r#"<w14:props3d w14:extrusionH="57150" w14:contourW="0" w14:prstMaterial="softEdge"><w14:bevelT w14:w="25400" w14:h="38100" w14:prst="circle"/></w14:props3d>"#;
    let of = |look: &str| open(&docx(&para(&run_with("Lapwing", &format!(r#"<w:sz w:val="96"/>{look}"#))), "Birds"));
    let (flat, raised) = (of(""), of(raised));
    assert_eq!(fails(&raised), Vec::<String>::new());
    assert_eq!(outline(&raised), outline(&flat));
    assert!(drawn(&raised, 0).1[1] > drawn(&flat, 0).1[1], "light and shade on the letters");
}

#[test]
fn a_coloured_rim_round_letters_is_drawn_and_is_no_text() {
    let of = |wide: u32| {
        let look = format!(r#"<w14:props3d w14:extrusionH="0" w14:contourW="{wide}" w14:prstMaterial="warmMatte"><w14:contourClr><w14:srgbClr w14:val="92D050"/></w14:contourClr></w14:props3d>"#);
        open(&docx(&para(&run_with("Lapwing", &format!(r#"<w:sz w:val="96"/>{look}"#))), "Birds"))
    };
    let (flat, rimmed) = (of(0), of(25400));
    assert_eq!(fails(&rimmed), Vec::<String>::new());
    assert_eq!(outline(&rimmed), outline(&flat));
    assert!(drawn(&rimmed, 0).1[1] > drawn(&flat, 0).1[1], "the rim");
}

/// The width and height of each page.
fn sizes(d: &PdfDoc) -> Vec<(i32, i32)> {
    let of = |id| crate::checks::inherited_rect(d, d.doc.get_dictionary(id).expect("a page"), b"MediaBox").expect("its size");
    d.pages.iter().map(|id| of(*id)).map(|r| ((r[2] - r[0]) as i32, (r[3] - r[1]) as i32)).collect()
}

/// The numbers and bullets of the lists.
fn labels(d: &PdfDoc) -> Vec<String> {
    outline(d).lines().filter_map(|l| l.trim().strip_prefix("Lbl: ")).map(|l| l.trim_matches('"').trim().to_string()).collect()
}

#[test]
fn a_web_page_word_saved_keeps_its_pages_lists_and_heading_row() {
    let d = open(include_bytes!("testdata/word/web-page.doc"));
    assert_eq!(fails(&d), Vec::<String>::new());
    assert_eq!(sizes(&d), [(792, 612); 2]);
    assert!(drawn(&d, 1).0.contains("Page two") && !drawn(&d, 0).0.contains("Page two"));
    let bullet = labels(&d).pop().expect("a bullet");
    assert_eq!(labels(&d)[..3], ["1.", "2.", "a."]);
    assert_eq!(bullet.chars().count(), 1, "{bullet}");
    let words = outline(&d);
    assert_eq!(words.matches("TH:").count(), 2, "{words}");
    assert!(!words.contains('€') && !words.chars().any(|c| ('\u{F8E0}'..='\u{F8EF}').contains(&c)), "{words}");
}

#[test]
fn a_web_archive_word_saved_keeps_its_headers_notes_sections_and_numbers() {
    let d = open(include_bytes!("testdata/word/web-archive.doc"));
    assert_eq!(fails(&d), Vec::<String>::new());
    assert_eq!(sizes(&d), [(612, 792), (612, 792), (792, 612)]);
    let page = |n: usize| drawn(&d, n).0;
    assert!(page(0).contains("First head") && !page(0).contains("Running head") && page(0).contains("Seen in May"), "{}", page(0));
    assert!(page(1).contains("Running head") && page(1).contains("Page 2 of 3"), "{}", page(1));
    assert!(page(2).contains("Wide page owl") && page(2).contains("Page 3 of 3"), "{}", page(2));
    assert_eq!(labels(&d)[..7], ["1.", "1.1.", "1.2.", "2.", "3.", "3.1.", "1"]);
    let words = outline(&d);
    assert!(words.contains("Note") && !words.contains("Running head"), "{words}");
}

#[test]
fn lists_word_saved_as_plain_words_in_a_web_page_are_lists() {
    let d = open(include_bytes!("testdata/word/web-filtered.doc"));
    assert_eq!(fails(&d), Vec::<String>::new());
    assert_eq!(sizes(&d), [(612, 1008)]);
    assert_eq!(labels(&d)[..2], ["1.", "2."]);
    assert_eq!(labels(&d).len(), 3);
    assert!(!outline(&d).contains('€') && outline(&d).contains("Plain hanging words"));
}

#[test]
fn a_web_page_a_website_made_for_word_keeps_its_header_and_page_numbers() {
    let d = open(include_bytes!("testdata/word/web-shop.doc"));
    assert_eq!(sizes(&d), [(595, 841); 2]);
    for (n, shown) in ["Sheet 1 of 2", "Sheet 2 of 2"].iter().enumerate() {
        let words = drawn(&d, n).0;
        assert!(words.contains("Shop head") && words.contains(shown), "{words}");
    }
    assert_eq!(labels(&d), ["4.", "a.", "5."]);
}

/// Where each piece of text on a page is, from left to right and top to bottom as it is drawn.
fn pieces(d: &PdfDoc, page: usize) -> Vec<([f64; 4], String)> {
    d.content[page].items.iter().filter(|i| i.kind == crate::content::Kind::Text && !i.text.trim().is_empty()).map(|i| (i.bbox, i.text.clone())).collect()
}

#[test]
fn a_long_field_result_goes_on_over_the_lines() {
    let part = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let field = [part("begin"), r#"<w:r><w:instrText xml:space="preserve"> REF birds </w:instrText></w:r>"#.into(), part("separate"), run(&"The wren sings early. ".repeat(12)), part("end")].concat();
    let d = open(&docx(&para(&field), "Birds"));
    let all = pieces(&d, 0);
    let mut lines: Vec<i64> = all.iter().map(|(b, _)| b[1].round() as i64).collect();
    lines.dedup();
    assert!(lines.len() >= 3, "{all:?}");
    assert!(all.iter().all(|(b, _)| b[2] < 542.0), "{all:?}");
    assert_eq!(outline(&d).matches("wren").count(), 12);
}

#[test]
fn a_heading_row_is_not_left_alone_at_a_pages_foot() {
    let rows = [("<w:tblHeader/>", line("Heading.")), ("<w:cantSplit/>", lines("Tall", 3))];
    let d = small(&[lines("Above", 3), one_column("", &rows)].concat(), &mode(15, ""));
    assert_eq!((page_of(&d, "Heading."), page_of(&d, "Tall1.")), (Some(1), Some(1)), "{}", outline(&d));
}

#[test]
fn a_row_goes_on_over_the_page_where_it_may() {
    let d = small(&[lines("Above", 2), one_column("", &[("", lines("Tall", 5))])].concat(), &mode(15, ""));
    assert_eq!((page_of(&d, "Tall1."), page_of(&d, "Tall5.")), (Some(0), Some(1)), "{}", outline(&d));
    assert!((1..=5).all(|i| times(&d, &format!("Tall{i}.")) == 1));
}

#[test]
fn numbers_stand_at_their_decimal_tab_also_when_a_tab_follows() {
    let row = |n: &str| para_with(&format!("<w:r><w:tab/><w:t>{n}</w:t><w:tab/><w:t>kg</w:t></w:r>"), r#"<w:tabs><w:tab w:val="decimal" w:pos="2880"/><w:tab w:val="left" w:pos="5760"/></w:tabs>"#);
    let d = open(&docx(&[row("7.5"), row("1234.5")].concat(), "Birds"));
    // "7.5 kg" and "1234.5 kg", each a piece of its own: the points under each other put the longer
    // number's start its three more digits (6.1 points each) to the left, and the words after them alike
    let [short, long] = ["7.5 kg", "1234.5 kg"].map(|n| pieces(&d, 0).into_iter().find(|(_, t)| t.trim() == n).unwrap_or_else(|| panic!("{n}: {:?}", pieces(&d, 0))).0);
    assert!((short[0] - long[0] - 18.3).abs() < 0.6, "{short:?} {long:?}");
    assert!((short[2] - long[2]).abs() < 0.1, "{short:?} {long:?}");
}

#[test]
fn tables_placed_at_one_spot_overlap_unless_the_file_forbids_it() {
    let of = |own: &str| {
        let table = |name: &str| one_column(&format!(r#"<w:tblpPr w:leftFromText="0" w:rightFromText="0" w:vertAnchor="page" w:horzAnchor="page" w:tblpX="1440" w:tblpY="2880"/>{own}"#), &[("", para(&run(name)))]);
        let d = open(&docx(&[table("Wren"), para(&run("Between")), table("Finch"), para(&run("After"))].concat(), "Birds"));
        ["Wren", "Finch"].map(|name| pieces(&d, 0).into_iter().find(|(_, t)| t.contains(name)).unwrap_or_else(|| panic!("{name}")).0)
    };
    let [a, b] = of("");
    assert!((a[1] - b[1]).abs() < 0.1, "{a:?} {b:?}");
    let [a, b] = of(r#"<w:tblOverlap w:val="never"/>"#);
    assert!(a[1] >= b[3] || b[1] >= a[3], "{a:?} {b:?}");
}

#[test]
fn text_takes_the_width_of_each_column_it_goes_on_into() {
    let columns = r#"<w:cols w:num="2" w:equalWidth="0"><w:col w:w="2000" w:space="500"/><w:col w:w="6860"/></w:cols>"#;
    let body = para(&[run(&"wren ".repeat(30)), r#"<w:r><w:br w:type="column"/></w:r>"#.into(), run(&"finch ".repeat(60))].concat());
    let end = para_with("", &section_end("nextPage", "", columns));
    let d = open(&docx([body, end, para(&run("Last page"))].concat().as_str(), "Birds"));
    let all = pieces(&d, 0);
    let widest = |name: &str| all.iter().filter(|(_, t)| t.contains(name)).map(|(b, _)| b[2]).fold(0.0, f64::max);
    assert!(widest("wren") <= 173.0, "{all:?}");
    assert!(widest("finch") > 450.0 && widest("finch") <= 541.0, "{all:?}");
}

#[test]
fn text_runs_on_from_one_linked_box_to_the_next() {
    let shape = |id: &str, top: u32, style: &str, inner: &str| {
        format!(
            r##"<w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml"><v:shape id="{id}" style="position:absolute;margin-left:0;margin-top:{top}pt;width:200pt;height:60pt;z-index:1" path="m0,0l0,21600,21600,21600,21600,0xe" coordsize="21600,21600"><v:textbox inset="0,0,0,0" style="{style}">{inner}</v:textbox></v:shape></w:pict></w:r>"##
        )
    };
    let story = format!("<w:txbxContent>{}</w:txbxContent>", lines("Wren", 5));
    let body = para(&[shape("one", 40, "mso-next-textbox:#two", &story), shape("two", 200, "", "<w:txbxContent/>"), run("Finch")].concat());
    let d = open(&docx(&body, "Birds"));
    let at = |n: usize| place_of(&d, 0, &format!("Wren{n}.")).1;
    // three lines of twenty points in the first box, the others 160 points lower in the second
    assert!((at(1) - at(3) - 40.0).abs() < 0.5, "{} {}", at(1), at(3));
    assert!((at(1) - at(4) - 160.0).abs() < 0.5, "{} {}", at(1), at(4));
    let order = outline(&d);
    assert!((1..5).all(|n| order.find(&format!("Wren{n}.")) < order.find(&format!("Wren{}.", n + 1))), "{order}");
}

#[test]
fn footnotes_stand_below_the_endnotes_of_their_page() {
    let endnotes = footnotes().replace("footnote", "endnote").replace("Tea is served at four.", "Cake is at five.");
    let body = para(&[run("Wren"), r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#.into(), run("Finch"), r#"<w:r><w:endnoteReference w:id="1"/></w:r>"#.into()].concat());
    let d = open(&docx_with(&body, "Birds", styles(), "", &[("word/endnotes.xml", "endnotes", endnotes)]));
    let at = |words: &str| pieces(&d, 0).into_iter().find(|(_, t)| t.contains(words)).unwrap_or_else(|| panic!("{words}: {:?}", pieces(&d, 0))).0;
    let (text, end, foot) = (at("Wren"), at("Cake"), at("Tea"));
    assert!(text[1] > end[3] && end[1] > foot[3], "{text:?} {end:?} {foot:?}");
}

#[test]
fn a_picture_that_may_not_lie_over_another_goes_below_it() {
    let shape = |top: u32, own: &str, words: &str| {
        format!(
            r##"<w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w10="urn:schemas-microsoft-com:office:word"><v:shape {own} style="position:absolute;margin-left:0;margin-top:{top}pt;width:200pt;height:60pt;z-index:1" path="m0,0l0,21600,21600,21600,21600,0xe" coordsize="21600,21600"><v:textbox inset="0,0,0,0"><w:txbxContent>{}</w:txbxContent></v:textbox><w10:wrap type="square"/></v:shape></w:pict></w:r>"##,
            line(words)
        )
    };
    // the second stands twenty points below the first one's top, or right below its sixty
    let gap = |own: &str| {
        let d = open(&docx(&para(&[shape(40, "", "Wren"), shape(60, own, "Robin"), run("Finch")].concat()), "Birds"));
        place_of(&d, 0, "Wren").1 - place_of(&d, 0, "Robin").1
    };
    assert!((gap("") - 20.0).abs() < 0.5, "{}", gap(""));
    let apart = gap(r#"o:allowoverlap="f""#);
    assert!((apart - 60.0).abs() < 0.5, "{apart}");
}

#[test]
fn a_shape_filled_with_a_picture_turns_with_it_and_is_one_figure() {
    let shape = |look: &str| {
        let props = format!(r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1219200"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom><a:blipFill><a:blip r:embed="rId7"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>{look}"#);
        pictured(&open(&docx(&drawing("A kestrel", SHAPE, &format!(r#"<wps:wsp xmlns:wps="{SHAPE}"><wps:cNvSpPr/><wps:spPr>{props}</wps:spPr><wps:bodyPr/></wps:wsp>"#)), "Birds")))
    };
    let (plain, tags) = shape("");
    assert_eq!((plain.len(), tags), (1, vec!["A kestrel".to_string()]));
    let (turned, tags) = shape(r#"<a:scene3d><a:camera prst="isometricLeftDown"/><a:lightRig rig="threePt" dir="t"/></a:scene3d>"#);
    assert_eq!((turned.len(), tags), (1, vec!["A kestrel".to_string()]));
    let tall = |b: &[f64; 4]| b[3] - b[1];
    assert!(tall(&turned[0]) > tall(&plain[0]) + 20.0, "{turned:?} {plain:?}");
}

#[test]
fn a_table_styles_size_and_alignment_stand_over_normals_unless_the_file_says_otherwise() {
    let styles = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="16"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:jc w:val="left"/></w:pPr><w:rPr><w:sz w:val="24"/></w:rPr></w:style><w:style w:type="table" w:styleId="Right"><w:name w:val="Right"/><w:pPr><w:jc w:val="right"/></w:pPr></w:style>"#;
    let styles = format!("<w:styles {W}>{styles}</w:styles>");
    let table = format!(r#"<w:tbl><w:tblPr><w:tblStyle w:val="Right"/><w:tblW w:w="4000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr></w:tbl>"#, para(&run("Wren")));
    let seen = |setting: &str| {
        let d = open(&docx_set(&[table.clone(), para(&run("Finch"))].concat(), "Birds", styles.clone(), &format!("<w:compat>{setting}</w:compat>")));
        let wide = |word: &str| d.content[0].items.iter().find(|i| i.text.contains(word)).map(|i| (i.bbox[0], i.bbox[2] - i.bbox[0])).unwrap();
        (wide("Wren"), wide("Finch"))
    };
    let says = |v: u8| format!(r#"<w:compatSetting w:name="overrideTableStyleFontSizeAndJustification" w:uri="http://schemas.microsoft.com/office/word" w:val="{v}"/>"#);
    let (own, below) = seen(&says(1));
    for older in [String::new(), says(0), says(1) + &says(0)] {
        let (table, after) = seen(&older);
        assert!((table.1 * 1.5 - own.1).abs() < 0.2 && table.0 > own.0 + 100.0, "{older}: {table:?} {own:?}");
        assert_eq!(after, below);
    }
}

#[test]
fn a_picture_the_file_has_only_as_an_svg_is_drawn_from_it() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#C00000"/></svg>"##;
    let own: &[(&'static str, &str, String)] = &[("word/media/kestrel.svg", "image", svg.to_string())];
    let ext = r#"<a:blip><a:extLst><a:ext uri="{96DAC541-7B7A-43D3-8B79-37D633B846F1}"><asvg:svgBlip xmlns:asvg="http://schemas.microsoft.com/office/drawing/2016/SVG/main" r:embed="part0"/></a:ext></a:extLst></a:blip>"#;
    for blip in [ext, r#"<a:blip r:embed="part0"/>"#] {
        let pic = format!(r#"<pic:pic xmlns:pic="{PICTURE}"><pic:nvPicPr><pic:cNvPr id="1" name="p"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>"#);
        let d = open(&docx_with(&drawing("A kestrel", PICTURE, &pic), "Birds", styles(), "", own));
        let (boxes, tags) = pictured(&d);
        assert_eq!((boxes.len(), tags), (1, vec!["A kestrel".to_string()]), "{blip}");
    }
}

#[test]
fn a_newer_chart_with_nothing_beside_it_is_drawn() {
    const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
    let list = |tag: &str, kind: &str, v: [&str; 2]| format!(r#"<cx:{tag} type="{kind}"><cx:lvl ptCount="2"><cx:pt idx="0">{}</cx:pt><cx:pt idx="1">{}</cx:pt></cx:lvl></cx:{tag}>"#, v[0], v[1]);
    let chart = format!(
        r#"<cx:chartSpace xmlns:cx="{CX}"><cx:chartData><cx:data id="0">{}{}</cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="waterfall"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion><cx:axis id="0"><cx:catScaling/><cx:tickLabels/></cx:axis><cx:axis id="1"><cx:valScaling/><cx:tickLabels/></cx:axis></cx:plotArea></cx:chart></cx:chartSpace>"#,
        list("strDim", "cat", ["Wren", "Finch"]),
        list("numDim", "val", ["4", "7"])
    );
    let own: &[(&'static str, &str, String)] = &[("word/charts/chartEx1.xml", "chartEx", chart)];
    let d = open(&docx_with(&drawing("Birds seen", CX, &format!(r#"<cx:chart xmlns:cx="{CX}" r:id="part0"/>"#)), "Birds", styles(), "", own));
    assert_eq!(times(&d, "Finch"), 1, "{}", outline(&d));
    assert!(outline(&d).contains("Figure"), "{}", outline(&d));
}

#[test]
fn a_map_chart_is_drawn_as_a_map_from_the_outlines_in_the_file() {
    const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
    let outlines = r#"<cx:geoCache provider="x"><cx:clear><cx:geoDataEntityQueryResults><cx:geoDataEntityQueryResult><cx:geoDataEntityQuery entityType="CountryRegion" entityId="e1"/><cx:geoData entityName="Finch" entityId="e1" east="20" west="10" north="10" south="0"><cx:geoPolygons><cx:geoPolygon polygonId="1" numPoints="4" pcaRings="1,gy4y10m6Bgy4y10m6Bg25v30m6Bgu31z0m6B"/></cx:geoPolygons></cx:geoData></cx:geoDataEntityQueryResult></cx:geoDataEntityQueryResults></cx:clear></cx:geoCache>"#;
    for (cache, listed) in [(outlines, 0), ("", 1)] {
        let chart = format!(
            r#"<cx:chartSpace xmlns:cx="{CX}"><cx:chartData><cx:data id="0"><cx:strDim type="cat"><cx:lvl ptCount="1"><cx:pt idx="0">Finch</cx:pt></cx:lvl></cx:strDim><cx:numDim type="colorVal"><cx:lvl ptCount="1"><cx:pt idx="0">4</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="regionMap"><cx:dataId val="0"/><cx:layoutPr><cx:regionLabelLayout val="showAll"/><cx:geography cultureLanguage="en-US" cultureRegion="US" attribution="By whom">{cache}</cx:geography></cx:layoutPr></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#
        );
        let own: &[(&'static str, &str, String)] = &[("word/charts/chartEx1.xml", "chartEx", chart)];
        let d = open(&docx_with(&drawing("Where the birds are", CX, &format!(r#"<cx:chart xmlns:cx="{CX}" r:id="part0"/>"#)), "Birds", styles(), "", own));
        assert_eq!((times(&d, "Finch"), times(&d, "Map shown as a list")), (1, listed), "{}", outline(&d));
        assert!(outline(&d).contains("Figure"), "{}", outline(&d));
    }
}

#[test]
fn four_boxes_as_wide_as_the_page_move_their_paragraph_down_from_word_2013_on() {
    let one = |wrap: &str, w: u32, behind: u8| {
        format!(r#"<w:r><w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="2" behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="{w}" cy="1905000"/>{wrap}<wp:docPr id="{w}" name="b" descr="A box"/><a:graphic><a:graphicData uri="{SHAPE}"><wps:wsp xmlns:wps="{SHAPE}"><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="1905000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#)
    };
    let around = r#"<wp:wrapSquare wrapText="bothSides"/>"#;
    let none = "<wp:wrapNone/>";
    let page = |boxes: &[String], word: u32| {
        let body = [para_with(&run("Wren"), r#"<w:spacing w:before="4000"/>"#), para(&(boxes.concat() + &run("Finch")))].concat();
        page_of(&open(&docx_set(&body, "Birds", styles(), &mode(word, ""))), "Finch")
    };
    let wide = [one(none, 900001, 1), one(none, 900002, 0), one(around, 3000001, 0), one(around, 3000002, 0)];
    let narrow = [one(none, 900001, 1), one(none, 900002, 0), one(around, 900003, 0), one(around, 900004, 0)];
    assert_eq!((page(&wide, 15), page(&wide, 14), page(&narrow, 15), page(&wide[..3], 15)), (Some(1), Some(0), Some(0), Some(0)));
}

#[test]
fn small_capitals_take_the_sizes_of_word_for_the_mac_where_the_file_asks() {
    let of = |points: u32, more: &str| {
        let text = format!(r#"<w:r><w:rPr><w:smallCaps/><w:sz w:val="{}"/></w:rPr><w:t>wren</w:t></w:r>"#, points * 2);
        let d = open(&docx_set(&para(&text), "Birds", styles(), &mode(15, more)));
        d.content[0].items.iter().find(|i| i.text.contains("WREN")).map(|i| i.font_size).unwrap_or_else(|| panic!("{}", outline(&d)))
    };
    // ECMA-376 Part 4's own example is 16 points, drawn at 14
    for (points, mac) in [(6, 7.0), (9, 7.0), (10, 9.0), (12, 10.0), (16, 14.0), (18, 14.0), (80, 72.0), (100, 90.0), (105, 100.0)] {
        let size = of(points, "<w:mwSmallCaps/>");
        assert!((size - mac).abs() < 0.1, "{points} points: {size}");
    }
    assert!((of(16, "") - 13.0).abs() < 0.1);
}

#[test]
fn a_justified_line_takes_a_little_more_where_the_file_asks_for_wordperfects_way() {
    let text = "the wren sings in the old oak by the lane and the finch is in the elm ".repeat(40);
    let of = |more: &str, align: &str| {
        let d = open(&docx_set(&para_with(&run(&text), &format!(r#"<w:jc w:val="{align}"/>"#)), "Birds", styles(), &mode(12, more)));
        let mut rows: Vec<(i32, f64)> = Vec::new();
        for i in d.content[0].items.iter().filter(|i| !i.text.trim().is_empty()) {
            let (y, right) = (i.bbox[1].round() as i32, i.bbox[2] as f64);
            match rows.iter_mut().find(|r| (r.0 - y).abs() < 3) {
                Some(r) => r.1 = r.1.max(right),
                None => rows.push((y, right)),
            }
        }
        (rows.len(), rows.iter().fold(0.0, |a: f64, r| a.max(r.1)))
    };
    let (plain, edge) = of("", "both");
    let (wider, its_edge) = of("<w:wpJustification/>", "both");
    assert!(wider < plain, "{wider} lines, {plain} without");
    assert!((edge - its_edge).abs() < 4.0, "the lines still end at the margin: {its_edge}, {edge}");
    assert_eq!(of("<w:wpJustification/>", "left").0, of("", "left").0);
}

/// A file whose chart "Wren" has `member` laid over it, and "Finch" as the chart `member` may name.
fn laid_over(member: &str, inner: &str) -> Vec<u8> {
    laid_over_as(member, inner, str::to_string)
}

/// [`laid_over`], the charts and what is laid over them written as `as_saved` has them.
fn laid_over_as(member: &str, inner: &str, as_saved: fn(&str) -> String) -> Vec<u8> {
    const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let chart = |name: &str, over: &str| {
        let series = format!(r#"<c:ser><c:idx val="0"/><c:order val="0"/><c:cat><c:strLit><c:ptCount val="1"/><c:pt idx="0"><c:v>{name}</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:ptCount val="1"/><c:pt idx="0"><c:v>4</c:v></c:pt></c:numLit></c:val></c:ser>"#);
        format!(r#"<c:chartSpace xmlns:c="{C}" xmlns:r="{REL}"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/>{series}<c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart>{over}</c:chartSpace>"#)
    };
    let laid = format!(
        r#"<c:userShapes xmlns:c="{C}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{REL}" xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/chartDrawing"><d:relSizeAnchor><d:from><d:x>0.3</d:x><d:y>0.1</d:y></d:from><d:to><d:x>0.9</d:x><d:y>0.7</d:y></d:to>{member}</d:relSizeAnchor></c:userShapes>"#
    );
    let to = |kind: &str, target: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/{kind}" Target="{target}"/></Relationships>"#);
    let own: &[(&'static str, &str, String)] = &[
        ("word/charts/chart1.xml", "chart", as_saved(&chart("Wren", r#"<c:userShapes r:id="rId1"/>"#))),
        ("word/charts/_rels/chart1.xml.rels", "none", to("chartUserShapes", "../drawings/drawing1.xml")),
        ("word/drawings/drawing1.xml", "none", as_saved(&laid)),
        ("word/drawings/_rels/drawing1.xml.rels", "none", to("chart", inner)),
        ("word/charts/chart2.xml", "none", as_saved(&chart("Finch", ""))),
    ];
    docx_with(&drawing("Birds seen", &as_saved(C), &as_saved(&format!(r#"<c:chart xmlns:c="{C}" r:id="part0"/>"#))), "Birds", styles(), "", own)
}

const CHART_FRAME: &str = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rId1"/></a:graphicData></a:graphic>"#;

#[test]
fn a_chart_laid_over_a_chart_is_drawn_and_one_laid_over_itself_ends() {
    let member = format!("<d:graphicFrame>{CHART_FRAME}</d:graphicFrame>");
    let d = open(&laid_over(&member, "../charts/chart2.xml"));
    assert_eq!((times(&d, "Wren"), times(&d, "Finch")), (1, 1), "{}", outline(&d));
    // a file saved as Strict Open XML has other names for the same things
    let strict = |xml: &str| {
        xml.replace("http://schemas.openxmlformats.org/drawingml/2006/", "http://purl.oclc.org/ooxml/drawingml/")
            .replace("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "http://purl.oclc.org/ooxml/officeDocument/relationships")
    };
    let d = open(&laid_over_as(&member, "../charts/chart2.xml", strict));
    assert_eq!((times(&d, "Wren"), times(&d, "Finch")), (1, 1), "{}", outline(&d));
    let itself = open(&laid_over(&member, "../charts/chart1.xml"));
    assert_eq!(times(&itself, "Wren"), 1);
}

#[test]
fn a_font_missing_in_a_chart_or_an_equation_is_named() {
    let words = r#"<d:sp><d:spPr/><d:txBody><a:bodyPr/><a:p><a:r><a:rPr sz="1000"><a:latin typeface="Tagcraft Test Nowhere"/></a:rPr><a:t>Robin</a:t></a:r></a:p></d:txBody></d:sp>"#;
    let made = make(&laid_over(words, "../charts/chart2.xml"), None).unwrap();
    assert!(made.replaced_fonts.iter().any(|f| f.font == "Tagcraft Test Nowhere" && !f.drawn_in.is_empty()), "{:?}", made.replaced_fonts);
    let sum = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>x+1</m:t></m:r></m:oMath>"#;
    let made = make(&docx(&para(sum), "Sums"), None).unwrap();
    assert_eq!(made.replaced_fonts.iter().any(|f| f.font == "Cambria Math"), !wordcraft_pdf::has_font("Cambria Math"), "{:?}", made.replaced_fonts);
    // and is not named for the next file
    assert_eq!(make(&docx(&para(&run("Plain words.")), "Birds"), None).unwrap().replaced_fonts.iter().filter(|f| f.font.contains("Nowhere") || f.font.contains("Math")).count(), 0);
}

#[test]
fn a_chart_in_a_group_laid_over_a_chart_is_drawn() {
    let frame = format!(r#"<d:graphicFrame><d:xfrm><a:off x="100" y="0"/><a:ext cx="900" cy="1000"/></d:xfrm>{CHART_FRAME}</d:graphicFrame>"#);
    let group = |inside: &str| format!(r#"<d:grpSp><d:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="1000"/><a:chOff x="0" y="0"/><a:chExt cx="1000" cy="1000"/></a:xfrm></d:grpSpPr>{inside}</d:grpSp>"#);
    for member in [group(&frame), group(&group(&frame))] {
        let d = open(&laid_over(&member, "../charts/chart2.xml"));
        assert_eq!((times(&d, "Wren"), times(&d, "Finch")), (1, 1), "{}", outline(&d));
    }
}

#[test]
fn a_table_laid_over_a_chart_is_drawn_with_its_merged_cells_and_rows_as_tall_as_their_words() {
    let cell = |words: &str, attrs: &str| format!(r#"<a:tc {attrs}><a:txBody><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>"#);
    let long = "Linnet Linnet Linnet Linnet Linnet Linnet Linnet Linnet Linnet Linnet";
    let rows = format!(
        r#"<a:tr h="100">{}{}</a:tr><a:tr h="100">{}{}</a:tr><a:tr h="100">{}{}</a:tr>"#,
        cell("Heron", r#"gridSpan="2""#), cell("Hidden", r#"hMerge="1""#), cell(long, ""), cell("Stork", ""), cell("Crane", ""), cell("Egret", "")
    );
    let frame = format!(r#"<d:graphicFrame><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}</a:tableStyleId></a:tblPr><a:tblGrid><a:gridCol w="500"/><a:gridCol w="500"/></a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></d:graphicFrame>"#);
    let d = open(&laid_over(&frame, "../charts/chart2.xml"));
    for (word, n) in [("Wren", 1), ("Heron", 1), ("Hidden", 0), ("Linnet", 1), ("Stork", 1), ("Crane", 1), ("Egret", 1)] {
        assert_eq!(times(&d, word), n, "{word} in {}", outline(&d));
    }
    let tops = |word: &str| d.content[0].items.iter().filter(|i| i.text.contains(word)).map(|i| i.bbox[1] as f32).collect::<Vec<_>>();
    let (linnets, crane) = (tops("Linnet"), place_of(&d, 0, "Crane").1);
    let low = linnets.iter().copied().fold(f32::MAX, f32::min);
    assert!(linnets.iter().any(|y| *y > low + 10.0), "the long words go on over several lines: {linnets:?}");
    assert!(crane < low - 5.0, "the next row starts below them: {crane}, {linnets:?}");
}

#[test]
fn a_row_of_a_table_in_a_cell_moves_on_whole_when_its_least_height_has_no_room() {
    // Pages of a hundred points: the inner table's rows are at least seventy.
    let row = |word: &str| format!(r#"<w:tr><w:trPr><w:trHeight w:val="1400"/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>{}</w:tc></w:tr>"#, line(word));
    for place in ["", r#"<w:tblpPr w:vertAnchor="text" w:horzAnchor="margin" w:tblpY="1"/>"#] {
        let inner = format!(r#"<w:tbl><w:tblPr>{place}<w:tblW w:w="2000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>{}{}{}</w:tbl>"#, row("Wren"), row("Finch"), row("Robin"));
        let d = small(&one_column("", &[("", [inner, para("")].concat())]), &mode(15, ""));
        assert_eq!(["Wren", "Finch", "Robin"].map(|w| page_of(&d, w)), [Some(0), Some(1), Some(2)], "{place:?}");
    }
}

#[test]
fn a_row_whose_paragraphs_are_all_kept_with_the_next_moves_on_whole() {
    let kept = |n: usize| (1..=n).map(|i| para_with(&run(&format!("Wren{i}.")), &format!("<w:keepNext/>{TWENTY}"))).collect::<String>();
    let d = small(&[line("Finch"), one_column("", &[("", kept(7))]), line("Robin")].concat(), &mode(15, ""));
    assert_eq!([page_of(&d, "Finch"), page_of(&d, "Wren1."), page_of(&d, "Wren7.")], [Some(0), Some(1), Some(2)]);
    // The lines of one paragraph part where it doesn't ask for them to be kept together.
    let one = (1..=7).map(|i| run(&format!("Wren{i}."))).collect::<Vec<_>>().join("<w:r><w:br/></w:r>");
    for (keep, first) in [("", 0), ("<w:keepLines/>", 1)] {
        let cell = para_with(&one, &format!("<w:keepNext/>{keep}{TWENTY}"));
        let d = small(&[line("Finch"), one_column("", &[("", cell)]), line("Robin")].concat(), &mode(15, ""));
        assert_eq!([page_of(&d, "Finch"), page_of(&d, "Wren1.")], [Some(0), Some(first)], "{keep}");
    }
}

#[test]
fn footnotes_of_two_sections_share_a_page_from_word_2013_on() {
    let note = r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#;
    let of = |n: u32| {
        let body = [para(&[run("Wren"), note.into()].concat()), para_with("", &section_end("nextPage", "", "")), para(&run("Finch")), para_with("", &section_end("continuous", "", "")), para(&run("Robin"))].concat();
        let d = open(&docx_set(&body, "Birds", styles(), &mode(n, "")));
        ["Wren", "Tea is served", "Finch"].map(|w| page_of(&d, w))
    };
    assert_eq!(of(15), [Some(0), Some(0), Some(0)]);
    assert_eq!(of(14), [Some(0), Some(0), Some(1)]);
}
