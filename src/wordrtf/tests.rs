//! Rich text written over as a .docx: what stands in its parts.

use super::{Reader, to_docx};

/// Part `name` of the .docx rich text `rtf` becomes; the parts are stored as they are.
fn part(rtf: &str, name: &str) -> String {
    let all = to_docx(format!(r"{{\rtf1\ansi\deff0{{\fonttbl{{\f0 Arial;}}{{\f1\fcharset2 Symbol;}}{{\f2\fcharset204 Arial Cyr;}}{{\f3\fcharset128 MS Mincho;}}}}{rtf}}}").as_bytes()).unwrap();
    let head = [b"PK\x03\x04".as_slice()].concat();
    let mut at = 0;
    while all[at..].starts_with(&head) {
        let num = |k: usize| u32::from_le_bytes(all[at + k..at + k + 4].try_into().unwrap()) as usize;
        let (size, long) = (num(18), num(26) & 0xFFFF);
        let from = at + 30 + long;
        if &all[at + 30..from] == name.as_bytes() {
            return String::from_utf8(all[from..from + size].to_vec()).unwrap();
        }
        at = from + size;
    }
    panic!("no {name}");
}

fn body(rtf: &str) -> String {
    part(rtf, "word/document.xml")
}

/// The text of the document as it is read.
fn text(rtf: &str) -> String {
    body(rtf).split("</w:p>").map(|p| p.split("<w:t ").skip(1).map(|t| t.split_once('>').unwrap().1.split('<').next().unwrap()).collect::<String>() + "|").collect()
}

#[test]
fn letters_of_every_code_page() {
    assert_eq!(text(r"caf\'e9 \u8364? \uc2\u8364ab{\uc0\u65}\par"), "café €\u{20AC}A||".replace("€\u{20AC}", "€ €"));
    assert_eq!(text(r"{\f2 \'cc\'e8\'f0}{\f3 \'93\'fa}\emdash\par"), "Мир日\u{2014}||");
    assert!(body(r"{\f1 \'b7}\par").contains(r#"<w:sym w:font="Symbol" w:char="F0B7"/>"#));
    // A pair of halves outside the first 65536, and the same words in two forms.
    assert_eq!(text(r"\u-10179?\u-8704?{\upr{no}{\*\ud{\u26085?}}}\par"), "\u{1F600}日||");
}

#[test]
fn text_not_the_documents_is_left_out() {
    assert_eq!(text(r"a{\*\unknown b}{\pntext c}{\listtext d}{\nonshppict e}{\*\annotation f}{\xe g}h\par"), "ah||");
}

#[test]
fn a_style_is_kept_and_only_differences_are_said() {
    let styles = r"{\stylesheet{\s0 Normal;}{\s1\sbasedon0\sb240\b\fs32\outlinelevel0 heading 1;}}";
    let doc = body(&format!(r"{styles}\pard\s1\sb240\outlinelevel0\b\fs32 Same\par\pard\plain\s1\sb240\outlinelevel0\fs32 Not bold\par"));
    assert!(doc.contains(r#"<w:pPr><w:pStyle w:val="P1"/><w:rPr></w:rPr></w:pPr><w:r><w:t xml:space="preserve">Same"#), "{doc}");
    assert!(doc.contains(r#"<w:rPr><w:b w:val="0"/></w:rPr><w:t xml:space="preserve">Not bold"#), "{doc}");
    let styles = part(styles, "word/styles.xml");
    assert!(styles.contains(r#"<w:name w:val="heading 1"/><w:basedOn w:val="P0"/>"#) && styles.contains(r#"<w:outlineLvl w:val="0"/>"#), "{styles}");
}

#[test]
fn lists_and_their_levels() {
    let lists = r"{\*\listtable{\list{\listlevel\levelnfc0\levelstartat3{\leveltext\'03(\'00);}{\levelnumbers\'02;}\fi-360\li720}\listid7}}{\*\listoverridetable{\listoverride\listid7\listoverridecount0\ls1}}";
    let numbering = part(lists, "word/numbering.xml");
    assert!(numbering.contains(r#"<w:start w:val="3"/>"#) && numbering.contains(r#"<w:lvlText w:val="(%1)"/>"#), "{numbering}");
    assert!(numbering.contains(r#"<w:num w:numId="1"><w:abstractNumId w:val="0"/>"#), "{numbering}");
    assert!(body(&format!(r"{lists}\pard\ls1\ilvl0\fi-360\li720 One\par")).contains(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#));
    // Word 6's own way.
    let old = body(r"\pard{\pntext 1.}{\*\pn\pnlvlbody\pndec\pnstart1{\pntxta .}}One\par\pard{\*\pn\pnlvlbody\pndec\pnstart1{\pntxta .}}Two\par");
    assert_eq!(old.matches(r#"<w:numId w:val="1000000"/>"#).count(), 2, "{old}");
}

#[test]
fn rows_with_cells_that_end_at_different_places() {
    let doc = body(r"\trowd\cellx2000\cellx4000\pard\intbl a\cell b\cell\row\trowd\cellx1000\cellx4000\pard\intbl c\cell d\cell\row\pard after\par");
    assert_eq!(doc.matches("<w:tbl>").count(), 1);
    assert_eq!(doc.matches("<w:gridCol").count(), 3);
    assert_eq!(doc.matches(r#"<w:gridSpan w:val="2"/>"#).count(), 2, "{doc}");
    let inner = body(r"\trowd\cellx4000\pard\intbl\itap2 x\nestcell{\*\nesttableprops\trowd\cellx900\nestrow}\pard\intbl y\cell\row\pard");
    assert_eq!(inner.matches("<w:tbl>").count(), 2, "{inner}");
    let said_first = body(r"\cellx1000\cellx2000\intbl a\cell b\cell\trowd\row\pard z\par");
    assert_eq!(said_first.matches("<w:tc>").count(), 2, "{said_first}");
}

#[test]
fn notes_headers_and_sections() {
    let rtf = r"\sectd\sbkpage\pgwsxn15840\lndscpsxn{\header Top\par}a{\super\chftn{\footnote{\super\chftn} Note}} b{\super *{\footnote{\super *} Own}}\sect\sectd c\par";
    let doc = body(rtf);
    assert!(doc.contains(r#"<w:footnoteReference w:id="1"/>"#) && doc.contains(r#"w:customMarkFollows="1" w:id="2"/><w:t>*</w:t>"#), "{doc}");
    assert!(doc.contains(r#"<w:pgSz w:w="15840" w:h="15840" w:orient="landscape"/>"#) && doc.matches("<w:sectPr>").count() == 2);
    assert!(part(rtf, "word/part1.xml").contains("Top"));
    assert!(part(rtf, "word/footnotes.xml").contains("Own"));
    // A section's end with nothing after it is the document's.
    assert_eq!(body(r"a\par\sect").matches("<w:sectPr>").count(), 1);
}

#[test]
fn fields_and_forms() {
    let doc = body(r#"{\field{\*\fldinst GOTOBUTTON _x {\field{\*\fldinst PAGEREF _x}{\fldrslt 3}}}}{\field{\*\fldinst FORMCHECKBOX{\*\formfield{\fftype1\ffres1{\*\ffname Yes}{\*\ffstattext Agree?}}}}{\fldrslt}}\par"#);
    assert_eq!(doc.matches(r#"w:fldCharType="begin""#).count(), 3);
    assert_eq!(doc.matches(r#"w:fldCharType="end""#).count(), 3);
    assert!(doc.contains(r#"<w:t xml:space="preserve">3</w:t>"#), "{doc}");
    assert!(doc.contains(r#"<w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="Yes"/>"#) && doc.contains(r#"<w:checked w:val="1"/>"#), "{doc}");
}

#[test]
fn pictures_and_shapes_keep_their_descriptions() {
    let dot = "89504e470d0a1a0a0000000d4948445200000001000000010806000000";
    let doc = body(&format!(r"{{\*\shppict{{\pict{{\*\picprop{{\sp{{\sn wzDescription}}{{\sv A dot & more}}}}}}\picwgoal1440\pichgoal720\pngblip {dot}}}}}\par"));
    assert!(doc.contains(r#"cx="914400" cy="457200""#) && doc.contains(r#"descr="A dot &amp; more""#), "{doc}");
    let doc = body(r"{\shp{\*\shpinst\shpleft0\shptop0\shpright2000\shpbottom1000\shpwr2{\sp{\sn shapeType}{\sv 202}}{\sp{\sn fillColor}{\sv 255}}{\sp{\sn wzDescription}{\sv Box}}{\shptxt Inside\par}}{\shprslt no}}\par");
    assert!(doc.contains(r##"o:spt="202""##) && doc.contains(r##"fillcolor="#ff0000""##) && doc.contains(r#"alt="Box""#) && doc.contains("Inside") && !doc.contains(">no<"), "{doc}");
}

#[test]
fn a_formula_is_one() {
    let doc = body(r"{\*\moMath{\mf{\mnum{\mr\msty2 a}}{\mden{\mr b}}}}\par");
    assert!(doc.contains(r#"<m:oMath><m:f><m:num><m:r><m:rPr><m:sty m:val="i"/></m:rPr><m:t xml:space="preserve">a</m:t></m:r></m:num><m:den>"#), "{doc}");
}

#[test]
fn broken_files_end() {
    let whole = r"{\rtf1{\fonttbl{\f0 A;}}\trowd\cellx9\intbl a\cell{\field{\*\fldinst X{\*\formfield{\ffname b}}}{\fldrslt{\shp{\*\shpinst{\sp{\sn pib}{\sv{\pict\pngblip 89504e47}}}{\shptxt{\footnote c}}}}}}\row\sect}";
    for n in 0..whole.len() {
        let mut r = Reader::new(&whole.as_bytes()[..n]);
        r.run();
        r.package();
    }
    let deep = format!(r"{{\rtf1 {}a", "{".repeat(100_000));
    to_docx(deep.as_bytes()).unwrap();
}

#[test]
fn a_table_is_as_wide_as_it_says_unless_it_fits_itself() {
    let table = |own: &str| body(&format!(r"\trowd{own}\cellx2000\cellx4000\pard\intbl a\cell b\cell\row\pard z\par"));
    assert!(table("").contains(r#"<w:tblLayout w:type="fixed"/>"#));
    assert!(!table(r"\trautofit1").contains("tblLayout"));
    // A row that ends early says what it leaves out.
    let doc = body(r"\trowd\cellx2000\cellx4000\pard\intbl a\cell b\cell\row\trowd\cellx2000\pard\intbl c\cell\row\pard z\par");
    assert_eq!(doc.matches(r#"<w:gridAfter w:val="1"/><w:wAfter w:w="2000" w:type="dxa"/>"#).count(), 1, "{doc}");
    // An empty cell too narrow to see is the table's edge, not a cell.
    let doc = body(r"\trowd\cellx2000\cellx2001\pard\intbl a\cell\cell\row\pard z\par");
    assert_eq!(doc.matches("<w:tc>").count(), 1, "{doc}");
}

#[test]
fn a_paragraph_between_a_rows_cells_is_in_the_table() {
    let doc = body(r"\trowd\cellx2000\cellx4000\pard\intbl a\cell\pard b\par\pard\intbl c\cell\row\pard z\par");
    assert_eq!((doc.matches("<w:tbl>").count(), doc.matches("<w:tc>").count()), (1, 2), "{doc}");
    assert!(doc.find(">b<") < doc.find("</w:tbl>"), "{doc}");
}

#[test]
fn shades_of_cells_and_what_is_not_said() {
    let cell = |own: &str| body(&format!(r"{{\colortbl;\red255\green0\blue0;\red0\green0\blue255;}}\trowd{own}\cellx2000\pard\intbl a\cell\row\pard z\par"));
    assert!(cell(r"\clcbpatraw1").contains(r#"w:fill="FF0000""#), "{}", cell(r"\clcbpatraw1"));
    assert!(cell(r"\clcbpat2\clcbpatraw1").contains(r#"w:fill="0000FF""#));
    // Letters whose size is named with no number are of 12 points.
    assert!(body(r"\fs60\fs a\par").contains(">a<") && !body(r"\fs60\fs a\par").contains(r#"<w:sz w:val="60"/>"#));
}

#[test]
fn a_box_does_not_change_the_page_it_is_on() {
    let doc = body(r"a{\shp{\*\shpinst\shpright900\shpbottom900{\sp{\sn shapeType}{\sv 202}}{\shptxt\vertalc in\par}}}\par");
    assert!(doc.contains(">in<") && !doc.contains("<w:vAlign"), "{doc}");
    assert!(body(r"\vertalc a\par").contains(r#"<w:vAlign w:val="center"/>"#));
}

#[test]
fn a_page_border_is_measured_from_the_text_unless_the_file_says_the_page() {
    let of = |own: &str| body(&format!(r"\sectd{own}\pgbrdrt\brdrs\brdrw10\brsp20 a\par"));
    assert!(!of("").contains(r#"w:offsetFrom="page""#), "{}", of(""));
    assert!(of(r"\pgbrdropt32").contains(r#"w:offsetFrom="page""#), "{}", of(r"\pgbrdropt32"));
}

#[test]
fn shapes_keep_their_order() {
    let shape = |z: &str, more: &str| format!(r"{{\shp{{\*\shpinst\shpright900\shpbottom900\shpz{z}{more}{{\sp{{\sn shapeType}}{{\sv 1}}}}}}}}");
    let order = |rtf: String| {
        let doc = body(&format!(r"{rtf}\par"));
        doc.split("z-index:").skip(1).map(|t| t.split([';', '"']).next().unwrap().trim().parse::<i64>().unwrap()).collect::<Vec<_>>()
    };
    let [front, back] = order(shape("5", "") + &shape("2", ""))[..] else { panic!() };
    assert!(front > back && back >= 0);
    assert!(order(shape("5", r"\shpfblwtxt1"))[0] < 0);
}

#[test]
fn a_pictures_own_line_is_kept() {
    let dot = "89504e470d0a1a0a0000000d4948445200000001000000010806000000";
    let of = |own: &str| body(&format!(r"{{\pict{{\*\picprop{own}}}\picwgoal1440\pichgoal720\pngblip {dot}}}\par"));
    let line = of(r"{\sp{\sn lineColor}{\sv 65535}}{\sp{\sn lineWidth}{\sv 38100}}{\sp{\sn fLine}{\sv 1}}");
    assert!(line.contains(r#"<a:ln w="38100"><a:solidFill><a:srgbClr val="ffff00"/>"#), "{line}");
    assert!(!of("").contains("<a:ln"));
}

#[test]
fn the_documents_language_is_the_one_it_says_or_says_most() {
    let of = |rtf: &str| part(rtf, "word/styles.xml").split_once(r#"<w:lang w:val=""#).map(|(_, t)| t.split('"').next().unwrap().to_string());
    assert_eq!(of(r"\deflang1031 a\par").as_deref(), Some("de-DE"));
    assert_eq!(of(r"{\lang1036 a}{\lang1036 b}{\lang1033 c}{\lang1024 d}{\lang1024 e}{\lang1024 f}\par").as_deref(), Some("fr-FR"));
    assert_eq!(of(r"a\par"), None);
}
